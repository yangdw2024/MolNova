//! Tile Directory — 稳定 AtomId 映射、可变长 Tile 目录与 Resident/Paged 二分索引 (P4-03)
//!
//! 满足 P4-03 规范契约：
//! - `AtomId = tile.first_atom_id + local_index`
//! - `tile_id` 为完整 `u32`，支持 > 65,536 个可变长 tile 无碰撞
//! - 支持 `Resident`（全量常驻）与 `Paged`（分页按需解码 + 有界页缓存）两种目录后端
//! - 缓存重建导致布局变化时，必须显式迁移命名选择集，绝不默默替换 AtomId

use crate::atom::{AtomId, AtomLocation, TileId};
use crate::error::{CoreError, Result};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Mutex;

/// 单条 Tile 目录记录（显式小端 32 字节编码）
pub const TILE_RECORD_WIRE_BYTES: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileRecord {
    pub tile_id: TileId,
    pub first_atom_id: u64,
    pub atom_count: u32,
    pub byte_offset: u64,
    pub byte_len: u32,
    pub crc32: u32,
}

impl TileRecord {
    pub fn end_atom_id(&self) -> Result<u64> {
        self.first_atom_id
            .checked_add(self.atom_count as u64)
            .ok_or_else(|| CoreError::Validation("tile atom range u64 overflow".to_string()))
    }

    pub fn to_bytes(&self) -> [u8; TILE_RECORD_WIRE_BYTES] {
        let mut out = [0u8; TILE_RECORD_WIRE_BYTES];
        out[0..4].copy_from_slice(&self.tile_id.0.to_le_bytes());
        out[4..12].copy_from_slice(&self.first_atom_id.to_le_bytes());
        out[12..16].copy_from_slice(&self.atom_count.to_le_bytes());
        out[16..24].copy_from_slice(&self.byte_offset.to_le_bytes());
        out[24..28].copy_from_slice(&self.byte_len.to_le_bytes());
        out[28..32].copy_from_slice(&self.crc32.to_le_bytes());
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < TILE_RECORD_WIRE_BYTES {
            return Err(CoreError::Validation(format!(
                "truncated TileRecord: expected {TILE_RECORD_WIRE_BYTES}, got {}",
                bytes.len()
            )));
        }
        Ok(Self {
            tile_id: TileId(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
            first_atom_id: u64::from_le_bytes([
                bytes[4], bytes[5], bytes[6], bytes[7], bytes[8], bytes[9], bytes[10], bytes[11],
            ]),
            atom_count: u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]),
            byte_offset: u64::from_le_bytes([
                bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22],
                bytes[23],
            ]),
            byte_len: u32::from_le_bytes([bytes[24], bytes[25], bytes[26], bytes[27]]),
            crc32: u32::from_le_bytes([bytes[28], bytes[29], bytes[30], bytes[31]]),
        })
    }
}

#[derive(Debug)]
struct PageCacheState {
    pages: HashMap<usize, Vec<TileRecord>>,
    lru: VecDeque<usize>,
    hits: u64,
    misses: u64,
}

/// 分页目录后端：仅在内存保留每页起始 `first_atom_id` 索引与有界页缓存
#[derive(Debug)]
pub struct PagedTileDirectory {
    page_size: usize,
    max_cached_pages: usize,
    tile_count: u32,
    /// 每页首条记录的 `first_atom_id`，用于 O(log P) 定位页号
    page_first_atom_ids: Vec<u64>,
    /// 序列化后的分页原始字节流（模拟/映射磁盘目录区）
    backing_bytes: Vec<u8>,
    cache: Mutex<PageCacheState>,
}

impl PagedTileDirectory {
    fn from_validated_records(
        records: &[TileRecord],
        page_size: usize,
        max_cached_pages: usize,
    ) -> Result<Self> {
        let page_size = page_size.max(1);
        let max_cached_pages = max_cached_pages.max(1);
        let tile_count = u32::try_from(records.len())
            .map_err(|_| CoreError::Validation("tile count exceeds u32::MAX".to_string()))?;

        let mut page_first_atom_ids = Vec::with_capacity(records.len().div_ceil(page_size));
        let mut backing_bytes = Vec::with_capacity(records.len() * TILE_RECORD_WIRE_BYTES);
        for (idx, rec) in records.iter().enumerate() {
            if idx % page_size == 0 {
                page_first_atom_ids.push(rec.first_atom_id);
            }
            backing_bytes.extend_from_slice(&rec.to_bytes());
        }

        Ok(Self {
            page_size,
            max_cached_pages,
            tile_count,
            page_first_atom_ids,
            backing_bytes,
            cache: Mutex::new(PageCacheState {
                pages: HashMap::new(),
                lru: VecDeque::new(),
                hits: 0,
                misses: 0,
            }),
        })
    }

    fn load_page(&self, page_idx: usize) -> Option<Vec<TileRecord>> {
        if page_idx >= self.page_first_atom_ids.len() {
            return None;
        }
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cloned) = guard.pages.get(&page_idx).cloned() {
            guard.hits += 1;
            guard.lru.retain(|&p| p != page_idx);
            guard.lru.push_back(page_idx);
            return Some(cloned);
        }

        guard.misses += 1;
        let start_tile = page_idx * self.page_size;
        let end_tile = (start_tile + self.page_size).min(self.tile_count as usize);
        let mut page = Vec::with_capacity(end_tile - start_tile);
        for t in start_tile..end_tile {
            let byte_pos = t * TILE_RECORD_WIRE_BYTES;
            let rec = TileRecord::from_bytes(
                &self.backing_bytes[byte_pos..byte_pos + TILE_RECORD_WIRE_BYTES],
            )
            .ok()?;
            page.push(rec);
        }

        while guard.pages.len() >= self.max_cached_pages {
            if let Some(evict) = guard.lru.pop_front() {
                guard.pages.remove(&evict);
            } else {
                break;
            }
        }
        guard.lru.push_back(page_idx);
        guard.pages.insert(page_idx, page.clone());
        Some(page)
    }

    pub fn cached_page_count(&self) -> usize {
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).pages.len()
    }

    pub fn cache_hits_misses(&self) -> (u64, u64) {
        let g = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        (g.hits, g.misses)
    }
}

#[derive(Debug)]
enum DirectoryBackend {
    Resident(Vec<TileRecord>),
    Paged(PagedTileDirectory),
}

/// 全局 Tile 目录（支持 Resident / Paged 模式与 O(log T) 二分索引）
#[derive(Debug)]
pub struct TileDirectory {
    total_atoms: u64,
    tile_count: u32,
    layout_fingerprint: u64,
    backend: DirectoryBackend,
}

impl TileDirectory {
    /// 按确定性顺序从可变长 tile 原子数量序列构建常驻目录（绝不采用 `tile_id << 16`）
    pub fn from_tile_counts_resident(tile_atom_counts: &[u32]) -> Result<Self> {
        let records = Self::build_deterministic_records(tile_atom_counts)?;
        Self::from_records_resident(records)
    }

    /// 按确定性顺序从可变长 tile 原子数量序列构建分页目录
    pub fn from_tile_counts_paged(
        tile_atom_counts: &[u32],
        page_size: usize,
        max_cached_pages: usize,
    ) -> Result<Self> {
        let records = Self::build_deterministic_records(tile_atom_counts)?;
        Self::from_records_paged(&records, page_size, max_cached_pages)
    }

    fn build_deterministic_records(tile_atom_counts: &[u32]) -> Result<Vec<TileRecord>> {
        if u32::try_from(tile_atom_counts.len()).is_err() {
            return Err(CoreError::Validation(
                "tile count exceeds u32::MAX".to_string(),
            ));
        }
        let mut records = Vec::with_capacity(tile_atom_counts.len());
        let mut cursor_atom: u64 = 0;
        let mut cursor_offset: u64 = 256;
        for (idx, &count) in tile_atom_counts.iter().enumerate() {
            if count == 0 {
                return Err(CoreError::Validation(format!(
                    "tile {idx} has zero atoms; empty tiles are forbidden in deterministic directory"
                )));
            }
            let byte_len = count
                .checked_mul(8)
                .ok_or_else(|| CoreError::Validation(format!("tile {idx} byte length overflow")))?;
            records.push(TileRecord {
                tile_id: TileId(idx as u32),
                first_atom_id: cursor_atom,
                atom_count: count,
                byte_offset: cursor_offset,
                byte_len,
                crc32: 0,
            });
            cursor_atom = cursor_atom
                .checked_add(count as u64)
                .ok_or_else(|| CoreError::Validation("total atom count overflow".to_string()))?;
            cursor_offset = cursor_offset
                .checked_add(byte_len as u64)
                .ok_or_else(|| CoreError::Validation("tile byte offset overflow".to_string()))?;
        }
        Ok(records)
    }

    fn validate_and_fingerprint(records: &[TileRecord]) -> Result<(u64, u64)> {
        if u32::try_from(records.len()).is_err() {
            return Err(CoreError::Validation(
                "tile count exceeds u32::MAX".to_string(),
            ));
        }
        let mut expected_first: u64 = 0;
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        for (idx, rec) in records.iter().enumerate() {
            if rec.tile_id.0 as usize != idx {
                return Err(CoreError::Validation(format!(
                    "non-deterministic tile_id {} at index {idx}",
                    rec.tile_id.0
                )));
            }
            if rec.atom_count == 0 {
                return Err(CoreError::Validation(format!(
                    "tile {} has atom_count == 0",
                    rec.tile_id.0
                )));
            }
            if rec.first_atom_id != expected_first {
                return Err(CoreError::Validation(format!(
                    "tile {} first_atom_id {} != expected contiguous {expected_first}",
                    rec.tile_id.0, rec.first_atom_id
                )));
            }
            expected_first = rec.end_atom_id()?;
            // FNV-1a 64-bit layout fingerprint
            for b in rec.tile_id.0.to_le_bytes() {
                fp ^= b as u64;
                fp = fp.wrapping_mul(0x0000_0100_0000_01b3);
            }
            for b in rec.first_atom_id.to_le_bytes() {
                fp ^= b as u64;
                fp = fp.wrapping_mul(0x0000_0100_0000_01b3);
            }
            for b in rec.atom_count.to_le_bytes() {
                fp ^= b as u64;
                fp = fp.wrapping_mul(0x0000_0100_0000_01b3);
            }
        }
        Ok((expected_first, fp))
    }

    pub fn from_records_resident(records: Vec<TileRecord>) -> Result<Self> {
        let (total_atoms, fp) = Self::validate_and_fingerprint(&records)?;
        let tile_count = records.len() as u32;
        Ok(Self {
            total_atoms,
            tile_count,
            layout_fingerprint: fp,
            backend: DirectoryBackend::Resident(records),
        })
    }

    pub fn from_records_paged(
        records: &[TileRecord],
        page_size: usize,
        max_cached_pages: usize,
    ) -> Result<Self> {
        let (total_atoms, fp) = Self::validate_and_fingerprint(records)?;
        let tile_count = records.len() as u32;
        let paged =
            PagedTileDirectory::from_validated_records(records, page_size, max_cached_pages)?;
        Ok(Self {
            total_atoms,
            tile_count,
            layout_fingerprint: fp,
            backend: DirectoryBackend::Paged(paged),
        })
    }

    pub fn total_atoms(&self) -> u64 {
        self.total_atoms
    }

    pub fn tile_count(&self) -> u32 {
        self.tile_count
    }

    pub fn layout_fingerprint(&self) -> u64 {
        self.layout_fingerprint
    }

    pub fn is_paged(&self) -> bool {
        matches!(self.backend, DirectoryBackend::Paged(_))
    }

    pub fn paged_stats(&self) -> Option<(usize, u64, u64)> {
        match &self.backend {
            DirectoryBackend::Resident(_) => None,
            DirectoryBackend::Paged(p) => {
                let (h, m) = p.cache_hits_misses();
                Some((p.cached_page_count(), h, m))
            }
        }
    }

    /// 按 `TileId` 读取目录记录
    pub fn get_tile(&self, tile_id: TileId) -> Option<TileRecord> {
        if tile_id.0 >= self.tile_count {
            return None;
        }
        match &self.backend {
            DirectoryBackend::Resident(recs) => recs.get(tile_id.0 as usize).copied(),
            DirectoryBackend::Paged(paged) => {
                let page_idx = (tile_id.0 as usize) / paged.page_size;
                let offset = (tile_id.0 as usize) % paged.page_size;
                paged
                    .load_page(page_idx)
                    .and_then(|p| p.get(offset).copied())
            }
        }
    }

    /// O(log T) 二分索引：将全局 `AtomId` 映射到 `(TileId, local_index)`
    pub fn locate(&self, id: AtomId) -> Option<AtomLocation> {
        self.locate_u64(id.0 as u64)
    }

    /// 支持超过 u32 范围的全局 64 位原子 ID 二分定位
    pub fn locate_u64(&self, global_id: u64) -> Option<AtomLocation> {
        if global_id >= self.total_atoms || self.tile_count == 0 {
            return None;
        }
        match &self.backend {
            DirectoryBackend::Resident(recs) => {
                let idx = recs.partition_point(|r| r.first_atom_id <= global_id);
                let rec = recs.get(idx.checked_sub(1)?)?;
                let local = global_id.checked_sub(rec.first_atom_id)?;
                if local < rec.atom_count as u64 {
                    Some(AtomLocation {
                        tile_id: rec.tile_id,
                        local_index: local as u32,
                    })
                } else {
                    None
                }
            }
            DirectoryBackend::Paged(paged) => {
                let page_idx = paged
                    .page_first_atom_ids
                    .partition_point(|&first| first <= global_id)
                    .checked_sub(1)?;
                let page = paged.load_page(page_idx)?;
                let idx = page.partition_point(|r| r.first_atom_id <= global_id);
                let rec = page.get(idx.checked_sub(1)?)?;
                let local = global_id.checked_sub(rec.first_atom_id)?;
                if local < rec.atom_count as u64 {
                    Some(AtomLocation {
                        tile_id: rec.tile_id,
                        local_index: local as u32,
                    })
                } else {
                    None
                }
            }
        }
    }

    /// 反向映射：`AtomId = tile.first_atom_id + local_index`（带严格边界检查）
    pub fn atom_id_for(&self, loc: AtomLocation) -> Result<AtomId> {
        let rec = self.get_tile(loc.tile_id).ok_or_else(|| {
            CoreError::Validation(format!("tile_id {} out of directory range", loc.tile_id.0))
        })?;
        if loc.local_index >= rec.atom_count {
            return Err(CoreError::IndexOutOfBounds(loc.local_index as u64));
        }
        AtomId::from_tile_local(rec.first_atom_id, loc.local_index)
    }
}

/// 缓存重建后的命名选择集显式迁移结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigratedNamedSelections {
    pub sets: BTreeMap<String, Vec<AtomId>>,
    pub migrated_atom_refs: usize,
    pub layout_changed: bool,
}

/// P4-03 风险防护：重建缓存时必须显式迁移命名选择集，绝不默默替换 AtomId
pub fn migrate_named_selections(
    old_dir: &TileDirectory,
    new_dir: &TileDirectory,
    named_sets: &BTreeMap<String, Vec<AtomId>>,
    explicit_remap: Option<&HashMap<AtomId, AtomId>>,
) -> Result<MigratedNamedSelections> {
    let layout_changed = old_dir.layout_fingerprint() != new_dir.layout_fingerprint()
        || old_dir.total_atoms() != new_dir.total_atoms();

    if layout_changed && explicit_remap.is_none() && !named_sets.is_empty() {
        return Err(CoreError::Validation(
            "cache directory rebuilt with changed layout; explicit AtomId migration map required (refusing silent ID substitution)".to_string(),
        ));
    }

    let mut migrated = BTreeMap::new();
    let mut migrated_refs = 0usize;

    for (name, ids) in named_sets {
        let mut out_ids = Vec::with_capacity(ids.len());
        for &old_id in ids {
            let target_id = if let Some(remap) = explicit_remap {
                *remap.get(&old_id).ok_or_else(|| {
                    CoreError::Validation(format!(
                        "named selection '{name}' contains unmapped AtomId({}) during cache rebuild",
                        old_id.0
                    ))
                })?
            } else {
                old_id
            };

            if (target_id.0 as u64) >= new_dir.total_atoms() {
                return Err(CoreError::InvalidAtomId(target_id.0));
            }
            out_ids.push(target_id);
            migrated_refs += 1;
        }
        out_ids.sort_unstable();
        out_ids.dedup();
        migrated.insert(name.clone(), out_ids);
    }

    Ok(MigratedNamedSelections {
        sets: migrated,
        migrated_atom_refs: migrated_refs,
        layout_changed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_record_wire_roundtrip_end_atom_id_overflow_and_truncation() {
        let rec = TileRecord {
            tile_id: TileId(70_001),
            first_atom_id: 1_234_567_890,
            atom_count: 42,
            byte_offset: 9_876_543_210,
            byte_len: 336,
            crc32: 0xDEAD_BEEF,
        };
        let bytes = rec.to_bytes();
        assert_eq!(bytes.len(), TILE_RECORD_WIRE_BYTES);
        assert_eq!(TileRecord::from_bytes(&bytes).unwrap(), rec);
        assert_eq!(rec.end_atom_id().unwrap(), 1_234_567_932);

        assert!(TileRecord::from_bytes(&bytes[..TILE_RECORD_WIRE_BYTES - 1]).is_err());

        let overflow = TileRecord {
            first_atom_id: u64::MAX,
            atom_count: 1,
            ..rec
        };
        assert!(overflow.end_atom_id().is_err());
    }

    #[test]
    fn resident_and_paged_directory_locate_and_reverse_map_match() {
        let counts = [3u32, 7, 1, 5, 4, 2, 6, 8];
        let resident = TileDirectory::from_tile_counts_resident(&counts).unwrap();
        let paged = TileDirectory::from_tile_counts_paged(&counts, 2, 2).unwrap();

        assert!(!resident.is_paged());
        assert!(paged.is_paged());
        assert_eq!(resident.paged_stats(), None);
        assert_eq!(resident.total_atoms(), 36);
        assert_eq!(paged.total_atoms(), resident.total_atoms());
        assert_eq!(paged.tile_count(), resident.tile_count());
        assert_eq!(paged.layout_fingerprint(), resident.layout_fingerprint());

        for g in 0..resident.total_atoms() {
            let loc_r = resident.locate_u64(g).unwrap();
            let loc_p = paged.locate_u64(g).unwrap();
            assert_eq!(loc_r, loc_p);
            assert_eq!(resident.locate(AtomId(g as u32)), Some(loc_r));
            assert_eq!(paged.locate(AtomId(g as u32)), Some(loc_p));
            assert_eq!(resident.atom_id_for(loc_r).unwrap(), AtomId(g as u32));
            assert_eq!(paged.atom_id_for(loc_p).unwrap(), AtomId(g as u32));
        }

        // Trigger repeated hit on page 0 and verify LRU stays bounded to max_cached_pages = 2
        assert_eq!(paged.get_tile(TileId(0)), resident.get_tile(TileId(0)));
        assert_eq!(paged.get_tile(TileId(0)), resident.get_tile(TileId(0)));
        let (cached_pages, hits, misses) = paged.paged_stats().unwrap();
        assert!(cached_pages <= 2);
        assert!(hits > 0);
        assert!(misses >= 4);

        // Out-of-bounds checks
        assert_eq!(resident.locate_u64(36), None);
        assert_eq!(paged.locate_u64(36), None);
        assert_eq!(resident.get_tile(TileId(8)), None);
        assert_eq!(paged.get_tile(TileId(8)), None);
        assert!(resident
            .atom_id_for(AtomLocation {
                tile_id: TileId(8),
                local_index: 0,
            })
            .is_err());
        assert!(paged
            .atom_id_for(AtomLocation {
                tile_id: TileId(0),
                local_index: 3,
            })
            .is_err());
    }

    #[test]
    fn directory_validation_rejects_empty_tile_non_contiguous_and_bad_id() {
        assert!(TileDirectory::from_tile_counts_resident(&[2, 0, 3]).is_err());
        assert!(TileDirectory::from_tile_counts_paged(&[0], 1, 1).is_err());

        let bad_id = vec![TileRecord {
            tile_id: TileId(1),
            first_atom_id: 0,
            atom_count: 3,
            byte_offset: 256,
            byte_len: 24,
            crc32: 0,
        }];
        assert!(TileDirectory::from_records_resident(bad_id).is_err());

        let zero_atoms = vec![TileRecord {
            tile_id: TileId(0),
            first_atom_id: 0,
            atom_count: 0,
            byte_offset: 256,
            byte_len: 0,
            crc32: 0,
        }];
        assert!(TileDirectory::from_records_resident(zero_atoms).is_err());

        let gap = vec![
            TileRecord {
                tile_id: TileId(0),
                first_atom_id: 0,
                atom_count: 3,
                byte_offset: 256,
                byte_len: 24,
                crc32: 0,
            },
            TileRecord {
                tile_id: TileId(1),
                first_atom_id: 5,
                atom_count: 2,
                byte_offset: 280,
                byte_len: 16,
                crc32: 0,
            },
        ];
        assert!(TileDirectory::from_records_resident(gap).is_err());
    }

    #[test]
    fn migrate_named_selections_enforces_explicit_remap_and_dedups() {
        let old_dir = TileDirectory::from_tile_counts_resident(&[3, 4]).unwrap();
        let same_dir = TileDirectory::from_tile_counts_paged(&[3, 4], 1, 1).unwrap();
        let new_dir = TileDirectory::from_tile_counts_resident(&[4, 3]).unwrap();

        let mut named = BTreeMap::new();
        named.insert(
            "backbone".to_string(),
            vec![AtomId(4), AtomId(1), AtomId(4), AtomId(0)],
        );

        let unchanged = migrate_named_selections(&old_dir, &same_dir, &named, None).unwrap();
        assert!(!unchanged.layout_changed);
        assert_eq!(unchanged.migrated_atom_refs, 4);
        assert_eq!(
            unchanged.sets.get("backbone").unwrap(),
            &vec![AtomId(0), AtomId(1), AtomId(4)]
        );

        // Changed layout without explicit remap must fail for non-empty sets
        assert!(migrate_named_selections(&old_dir, &new_dir, &named, None).is_err());

        // Changed layout with empty sets passes
        let empty = BTreeMap::new();
        let empty_res = migrate_named_selections(&old_dir, &new_dir, &empty, None).unwrap();
        assert!(empty_res.layout_changed);
        assert_eq!(empty_res.migrated_atom_refs, 0);

        // Incomplete remap fails
        let mut partial_remap = HashMap::new();
        partial_remap.insert(AtomId(0), AtomId(6));
        assert!(migrate_named_selections(&old_dir, &new_dir, &named, Some(&partial_remap)).is_err());

        // Out-of-bounds target ID fails
        let mut oob_remap = HashMap::new();
        oob_remap.insert(AtomId(0), AtomId(7));
        oob_remap.insert(AtomId(1), AtomId(5));
        oob_remap.insert(AtomId(4), AtomId(2));
        assert!(migrate_named_selections(&old_dir, &new_dir, &named, Some(&oob_remap)).is_err());

        // Valid remap succeeds, sorts, and dedups
        let mut valid_remap = HashMap::new();
        valid_remap.insert(AtomId(0), AtomId(6));
        valid_remap.insert(AtomId(1), AtomId(2));
        valid_remap.insert(AtomId(4), AtomId(2));
        let migrated =
            migrate_named_selections(&old_dir, &new_dir, &named, Some(&valid_remap)).unwrap();
        assert!(migrated.layout_changed);
        assert_eq!(migrated.migrated_atom_refs, 4);
        assert_eq!(
            migrated.sets.get("backbone").unwrap(),
            &vec![AtomId(2), AtomId(6)]
        );
    }
}
