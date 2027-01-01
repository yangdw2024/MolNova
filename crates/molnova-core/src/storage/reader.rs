//! Reader — `.mnov` v1 安全读取器与 P4-04 流式分块读取器 (`MnovReader`)
//!
//! 满足 F5-01 与 P4-04 规范契约：
//! - `read_mnov_v1`（F5-01 全量读取）
//! - `MnovReader::open` / `MnovReader::read_tile` / `MnovReader::read_precise`
//! - 严格 checked arithmetic 边界检查、文件头/目录/每 tile CRC32 校验与版本检查

use crate::atom::{AtomId, ElementIndex, TileId};
use crate::molecule::Molecule;
use crate::storage::directory::{TILE_RECORD_WIRE_BYTES, TileDirectory, TileRecord};
use crate::storage::format::{
    MNOV_ENDIAN_LITTLE, MNOV_HEADER_SIZE, MNOV_MAJOR_VERSION, MnovError, MnovHeader, validate_crc,
};
use crate::storage::tile::HotAtom8B;
use crate::storage::writer::{
    MNOV_STREAM_HEADER_SIZE, MNOV_STREAM_MAGIC, STREAM_COLD_ATOM_BYTES, STREAM_HOT_ATOM_BYTES,
    STREAM_TILE_ATOM_BYTES, fast_crc32,
};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// 从 `.mnov` v1 文件读取并恢复完整精确 Molecule（F5-01 契约函数）
pub fn read_mnov_v1(path: &Path) -> Result<Molecule, MnovError> {
    let bytes = std::fs::read(path).map_err(|e| MnovError::Io(e.to_string()))?;
    if bytes.len() < MNOV_HEADER_SIZE {
        return Err(MnovError::Truncated {
            expected: MNOV_HEADER_SIZE,
            actual: bytes.len(),
        });
    }

    let header = MnovHeader::from_bytes(&bytes[..MNOV_HEADER_SIZE])?;
    let payload = &bytes[MNOV_HEADER_SIZE..];

    // 1. CRC32 完整性校验
    validate_crc(payload, header.payload_crc32)?;

    // 2. Checked arithmetic 边界检查，防止恶意 atom_count 引发 OOM 或溢出
    let n_u64 = header.atom_count;
    let hot_bytes = n_u64
        .checked_mul(8)
        .ok_or_else(|| MnovError::BoundsOverflow("atom_count * 8 overflow".to_string()))?;
    let expected_cold_offset = header
        .hot_offset
        .checked_add(hot_bytes)
        .ok_or_else(|| MnovError::BoundsOverflow("cold_offset overflow".to_string()))?;
    if header.hot_offset != MNOV_HEADER_SIZE as u64 || header.cold_offset != expected_cold_offset {
        return Err(MnovError::BoundsOverflow(
            "Invalid hot_offset or cold_offset in header".to_string(),
        ));
    }

    let pos_bytes = n_u64
        .checked_mul(24)
        .ok_or_else(|| MnovError::BoundsOverflow("positions size overflow".to_string()))?;
    let min_cold_bytes = pos_bytes
        .checked_add(n_u64)
        .and_then(|v| v.checked_add(1))
        .ok_or_else(|| MnovError::BoundsOverflow("cold section size overflow".to_string()))?;
    let total_min_bytes = header
        .cold_offset
        .checked_add(min_cold_bytes)
        .ok_or_else(|| MnovError::BoundsOverflow("total size overflow".to_string()))?;

    if (bytes.len() as u64) < total_min_bytes {
        return Err(MnovError::Truncated {
            expected: total_min_bytes as usize,
            actual: bytes.len(),
        });
    }

    let n = n_u64 as usize;
    let mut cursor = (header.cold_offset as usize) - MNOV_HEADER_SIZE;

    let mut positions = Vec::with_capacity(n * 3);
    for _ in 0..(n * 3) {
        let val = f64::from_le_bytes([
            payload[cursor],
            payload[cursor + 1],
            payload[cursor + 2],
            payload[cursor + 3],
            payload[cursor + 4],
            payload[cursor + 5],
            payload[cursor + 6],
            payload[cursor + 7],
        ]);
        positions.push(val);
        cursor += 8;
    }

    let mut elements = Vec::with_capacity(n);
    for _ in 0..n {
        elements.push(ElementIndex(payload[cursor]));
        cursor += 1;
    }

    let has_serials = payload[cursor];
    cursor += 1;
    let mut source_serials = Vec::new();
    if has_serials == 1 {
        let needed = n
            .checked_mul(5)
            .ok_or_else(|| MnovError::BoundsOverflow("serials overflow".to_string()))?;
        if cursor + needed > payload.len() {
            return Err(MnovError::Truncated {
                expected: MNOV_HEADER_SIZE + cursor + needed,
                actual: bytes.len(),
            });
        }
        source_serials.reserve(n);
        for _ in 0..n {
            let mut s = [0u8; 5];
            s.copy_from_slice(&payload[cursor..cursor + 5]);
            source_serials.push(s);
            cursor += 5;
        }
    }

    let mut mol = Molecule::new();
    mol.atoms.positions = positions;
    mol.atoms.elements = elements;
    mol.source_serials = source_serials;

    let sha_str = String::from_utf8_lossy(&header.source_sha256)
        .trim_end_matches('\0')
        .to_string();
    if !sha_str.is_empty() {
        mol.source_sha256 = Some(sha_str);
    }

    Ok(mol)
}

/// 单个精确原子的按需回读结果
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreciseAtom {
    pub atom_id: AtomId,
    pub position: [f64; 3],
    pub element: u8,
}

/// 单个流式 Tile 的解码结果（经每 tile CRC32 校验）
#[derive(Debug, Clone)]
pub struct DecodedTile {
    pub record: TileRecord,
    pub hot: Vec<HotAtom8B>,
    pub positions: Vec<[f64; 3]>,
    pub elements: Vec<u8>,
}

/// P4-04 契约结构：流式分块 `.mnov` 只读访问器（支持 `read_tile` 与按需 `read_precise`）
pub struct MnovReader {
    file: File,
    directory: TileDirectory,
    source_sha256: Option<String>,
    verified_tile_crcs: Vec<bool>,
}

impl MnovReader {
    /// 打开并校验流式 `.mnov` 文件头、目录 CRC32、目录连续性与每 tile 边界
    pub fn open(path: &Path) -> Result<Self, MnovError> {
        let mut file = File::open(path).map_err(|e| MnovError::Io(e.to_string()))?;
        let file_len = file
            .metadata()
            .map_err(|e| MnovError::Io(e.to_string()))?
            .len();
        if file_len < MNOV_STREAM_HEADER_SIZE as u64 {
            return Err(MnovError::Truncated {
                expected: MNOV_STREAM_HEADER_SIZE,
                actual: file_len as usize,
            });
        }

        let mut header = [0u8; MNOV_STREAM_HEADER_SIZE];
        file.read_exact(&mut header)
            .map_err(|e| MnovError::Io(e.to_string()))?;

        if header[0..8] != MNOV_STREAM_MAGIC {
            return Err(MnovError::InvalidMagic);
        }
        let major = u16::from_le_bytes([header[8], header[9]]);
        if major != MNOV_MAJOR_VERSION {
            return Err(MnovError::UnsupportedVersion(major));
        }
        let endian = u32::from_le_bytes([header[12], header[13], header[14], header[15]]);
        if endian != MNOV_ENDIAN_LITTLE as u32 {
            return Err(MnovError::UnsupportedEndian(endian as u8));
        }

        let header_crc_expected =
            u32::from_le_bytes([header[52], header[53], header[54], header[55]]);
        let header_crc_actual = fast_crc32(&header[0..52]);
        if header_crc_actual != header_crc_expected {
            return Err(MnovError::CrcMismatch {
                expected: header_crc_expected,
                actual: header_crc_actual,
            });
        }

        let total_atoms = u64::from_le_bytes([
            header[16], header[17], header[18], header[19], header[20], header[21], header[22],
            header[23],
        ]);
        let tile_count = u32::from_le_bytes([header[24], header[25], header[26], header[27]]);
        let directory_offset = u64::from_le_bytes([
            header[32], header[33], header[34], header[35], header[36], header[37], header[38],
            header[39],
        ]);
        let directory_bytes = u64::from_le_bytes([
            header[40], header[41], header[42], header[43], header[44], header[45], header[46],
            header[47],
        ]);
        let directory_crc32 = u32::from_le_bytes([header[48], header[49], header[50], header[51]]);

        let expected_dir_bytes = (tile_count as u64)
            .checked_mul(TILE_RECORD_WIRE_BYTES as u64)
            .ok_or_else(|| MnovError::BoundsOverflow("directory size overflow".to_string()))?;
        if directory_bytes != expected_dir_bytes {
            return Err(MnovError::BoundsOverflow(format!(
                "directory_bytes {directory_bytes} != tile_count * 32 ({expected_dir_bytes})"
            )));
        }
        let dir_end = directory_offset
            .checked_add(directory_bytes)
            .ok_or_else(|| MnovError::BoundsOverflow("directory end overflow".to_string()))?;
        if directory_offset < MNOV_STREAM_HEADER_SIZE as u64 || dir_end > file_len {
            return Err(MnovError::Truncated {
                expected: dir_end as usize,
                actual: file_len as usize,
            });
        }

        file.seek(SeekFrom::Start(directory_offset))
            .map_err(|e| MnovError::Io(e.to_string()))?;
        let mut dir_buf = vec![0u8; directory_bytes as usize];
        file.read_exact(&mut dir_buf)
            .map_err(|e| MnovError::Io(e.to_string()))?;
        let dir_crc_actual = fast_crc32(&dir_buf);
        if dir_crc_actual != directory_crc32 {
            return Err(MnovError::CrcMismatch {
                expected: directory_crc32,
                actual: dir_crc_actual,
            });
        }

        let mut records = Vec::with_capacity(tile_count as usize);
        let mut cursor_end = MNOV_STREAM_HEADER_SIZE as u64;
        for idx in 0..(tile_count as usize) {
            let off = idx * TILE_RECORD_WIRE_BYTES;
            let rec = TileRecord::from_bytes(&dir_buf[off..off + TILE_RECORD_WIRE_BYTES])
                .map_err(|e| MnovError::BoundsOverflow(e.to_string()))?;
            let expected_len = (rec.atom_count as u64)
                .checked_mul(STREAM_TILE_ATOM_BYTES as u64)
                .ok_or_else(|| MnovError::BoundsOverflow("tile atom_count overflow".to_string()))?;
            if rec.byte_len as u64 != expected_len {
                return Err(MnovError::BoundsOverflow(format!(
                    "tile {} byte_len {} != atom_count * 33 ({expected_len})",
                    rec.tile_id.0, rec.byte_len
                )));
            }
            if rec.byte_offset < cursor_end {
                return Err(MnovError::UnorderedOffset(format!(
                    "tile {} offset {} < previous end {cursor_end}",
                    rec.tile_id.0, rec.byte_offset
                )));
            }
            let rec_end = rec
                .byte_offset
                .checked_add(rec.byte_len as u64)
                .ok_or_else(|| MnovError::BoundsOverflow("tile end overflow".to_string()))?;
            if rec_end > directory_offset {
                return Err(MnovError::BoundsOverflow(format!(
                    "tile {} end {rec_end} exceeds directory_offset {directory_offset}",
                    rec.tile_id.0
                )));
            }
            cursor_end = rec_end;
            records.push(rec);
        }

        let directory = TileDirectory::from_records_resident(records)
            .map_err(|e| MnovError::BoundsOverflow(e.to_string()))?;
        if directory.total_atoms() != total_atoms {
            return Err(MnovError::BoundsOverflow(format!(
                "header total_atoms {total_atoms} != directory sum {}",
                directory.total_atoms()
            )));
        }

        let sha_str = String::from_utf8_lossy(&header[56..120])
            .trim_end_matches('\0')
            .to_string();
        let source_sha256 = if sha_str.is_empty() {
            None
        } else {
            Some(sha_str)
        };

        Ok(Self {
            file,
            verified_tile_crcs: vec![false; tile_count as usize],
            directory,
            source_sha256,
        })
    }

    pub fn total_atoms(&self) -> u64 {
        self.directory.total_atoms()
    }

    pub fn tile_count(&self) -> u32 {
        self.directory.tile_count()
    }

    pub fn directory(&self) -> &TileDirectory {
        &self.directory
    }

    pub fn source_sha256(&self) -> Option<&str> {
        self.source_sha256.as_deref()
    }

    fn verify_tile_crc_from_disk(&mut self, rec: TileRecord) -> Result<Vec<u8>, MnovError> {
        let mut raw = vec![0u8; rec.byte_len as usize];
        self.file
            .seek(SeekFrom::Start(rec.byte_offset))
            .map_err(|e| MnovError::Io(e.to_string()))?;
        self.file
            .read_exact(&mut raw)
            .map_err(|e| MnovError::Io(e.to_string()))?;
        let actual_crc = fast_crc32(&raw);
        if actual_crc != rec.crc32 {
            return Err(MnovError::CrcMismatch {
                expected: rec.crc32,
                actual: actual_crc,
            });
        }
        if let Some(slot) = self.verified_tile_crcs.get_mut(rec.tile_id.0 as usize) {
            *slot = true;
        }
        Ok(raw)
    }

    /// 读取并强制校验整个 Tile 的每块 CRC32，返回热区与精确冷区数据（P4-04 契约方法）
    pub fn read_tile(&mut self, tile_id: TileId) -> Result<DecodedTile, MnovError> {
        let rec = self.directory.get_tile(tile_id).ok_or_else(|| {
            MnovError::BoundsOverflow(format!("tile_id {} out of range", tile_id.0))
        })?;
        let raw = self.verify_tile_crc_from_disk(rec)?;

        let n = rec.atom_count as usize;
        let hot_len = n * STREAM_HOT_ATOM_BYTES;
        let mut hot = Vec::with_capacity(n);
        for i in 0..n {
            let off = i * STREAM_HOT_ATOM_BYTES;
            let arr = [
                raw[off],
                raw[off + 1],
                raw[off + 2],
                raw[off + 3],
                raw[off + 4],
                raw[off + 5],
                raw[off + 6],
                raw[off + 7],
            ];
            hot.push(HotAtom8B::from_bytes(&arr));
        }

        let mut positions = Vec::with_capacity(n);
        let mut elements = Vec::with_capacity(n);
        for i in 0..n {
            let off = hot_len + i * STREAM_COLD_ATOM_BYTES;
            let x = f64::from_le_bytes([
                raw[off],
                raw[off + 1],
                raw[off + 2],
                raw[off + 3],
                raw[off + 4],
                raw[off + 5],
                raw[off + 6],
                raw[off + 7],
            ]);
            let y = f64::from_le_bytes([
                raw[off + 8],
                raw[off + 9],
                raw[off + 10],
                raw[off + 11],
                raw[off + 12],
                raw[off + 13],
                raw[off + 14],
                raw[off + 15],
            ]);
            let z = f64::from_le_bytes([
                raw[off + 16],
                raw[off + 17],
                raw[off + 18],
                raw[off + 19],
                raw[off + 20],
                raw[off + 21],
                raw[off + 22],
                raw[off + 23],
            ]);
            let el = raw[off + 24];
            positions.push([x, y, z]);
            elements.push(el);
        }

        Ok(DecodedTile {
            record: rec,
            hot,
            positions,
            elements,
        })
    }

    /// 按全局 `AtomId` 精确回读单个原子的 f64 坐标与元素（首次访问该 tile 时自动校验其 CRC32）（P4-04 契约方法）
    pub fn read_precise(&mut self, atom_id: AtomId) -> Result<PreciseAtom, MnovError> {
        let loc = self.directory.locate(atom_id).ok_or_else(|| {
            MnovError::BoundsOverflow(format!("AtomId({}) out of range", atom_id.0))
        })?;
        let rec = self.directory.get_tile(loc.tile_id).ok_or_else(|| {
            MnovError::BoundsOverflow(format!("tile_id {} missing", loc.tile_id.0))
        })?;

        if !self.verified_tile_crcs[rec.tile_id.0 as usize] {
            let _ = self.verify_tile_crc_from_disk(rec)?;
        }

        let cold_base = rec.byte_offset + (rec.atom_count as u64) * (STREAM_HOT_ATOM_BYTES as u64);
        let atom_off = cold_base + (loc.local_index as u64) * (STREAM_COLD_ATOM_BYTES as u64);
        self.file
            .seek(SeekFrom::Start(atom_off))
            .map_err(|e| MnovError::Io(e.to_string()))?;
        let mut buf = [0u8; STREAM_COLD_ATOM_BYTES];
        self.file
            .read_exact(&mut buf)
            .map_err(|e| MnovError::Io(e.to_string()))?;

        let x = f64::from_le_bytes([
            buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
        ]);
        let y = f64::from_le_bytes([
            buf[8], buf[9], buf[10], buf[11], buf[12], buf[13], buf[14], buf[15],
        ]);
        let z = f64::from_le_bytes([
            buf[16], buf[17], buf[18], buf[19], buf[20], buf[21], buf[22], buf[23],
        ]);
        let el = buf[24];
        Ok(PreciseAtom {
            atom_id,
            position: [x, y, z],
            element: el,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::writer::{MnovWriter, MnovWriterOptions, write_mnov_v1};
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "molnova_reader_test_{label}_{}_{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_sample_stream(path: &Path, sha: Option<&str>) -> (Vec<[f64; 3]>, Vec<u8>) {
        let positions = vec![
            [0.125, -1.5, 2.75],
            [3.0, 0.25, -4.125],
            [-2.5, 5.5, 0.0],
            [10.25, -3.75, 1.5],
            [0.0, 0.0, 0.0],
            [-7.125, 2.25, 8.5],
            [4.5, -6.25, 3.125],
        ];
        let elements = vec![6u8, 7, 8, 16, 1, 1, 6];
        let mut writer = MnovWriter::create(
            path,
            MnovWriterOptions {
                max_batch_atoms: 3,
                max_file_bytes: None,
                source_sha256: sha.map(|s| s.to_string()),
            },
        )
        .unwrap();
        writer.write_batch(&positions, &elements).unwrap();
        writer.finalize().unwrap();
        (positions, elements)
    }

    #[test]
    fn mnov_v1_roundtrip_preserves_coords_elements_serials_and_sha() {
        let dir = unique_temp_dir("v1_roundtrip");
        let path = dir.join("mol.mnov");

        let mut mol = Molecule::new();
        mol.atoms.positions = vec![0.125, -1.5, 2.75, 3.0, 0.25, -4.125, -2.5, 5.5, 0.0];
        mol.atoms.elements = vec![ElementIndex(6), ElementIndex(7), ElementIndex(8)];
        mol.source_serials = vec![*b"    1", *b"    2", *b"    3"];
        mol.source_sha256 = Some("0123456789abcdef".to_string());

        write_mnov_v1(&mol, &path).unwrap();
        let restored = read_mnov_v1(&path).unwrap();
        assert_eq!(restored.atoms.positions, mol.atoms.positions);
        assert_eq!(restored.atoms.elements, mol.atoms.elements);
        assert_eq!(restored.source_serials, mol.source_serials);
        assert_eq!(restored.source_sha256, mol.source_sha256);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_mnov_v1_rejects_truncation_crc_mismatch_and_bad_offsets() {
        let dir = unique_temp_dir("v1_errors");
        let path = dir.join("bad.mnov");

        std::fs::write(&path, [0u8; 16]).unwrap();
        assert!(matches!(
            read_mnov_v1(&path),
            Err(MnovError::Truncated { .. })
        ));

        let mut mol = Molecule::new();
        mol.atoms.positions = vec![1.0, 2.0, 3.0];
        mol.atoms.elements = vec![ElementIndex(6)];
        write_mnov_v1(&mol, &path).unwrap();
        let valid_bytes = std::fs::read(&path).unwrap();

        // Corrupt payload byte -> CRC mismatch
        let mut bad_crc = valid_bytes.clone();
        bad_crc[MNOV_HEADER_SIZE] ^= 0xFF;
        std::fs::write(&path, &bad_crc).unwrap();
        assert!(matches!(
            read_mnov_v1(&path),
            Err(MnovError::CrcMismatch { .. })
        ));

        // Corrupt cold_offset in header -> BoundsOverflow
        let mut bad_off = valid_bytes;
        let bad_cold = (MNOV_HEADER_SIZE as u64) + 999;
        // MnovHeader: magic(8)+major(2)+minor(2)+endian(2)+reserved(2)+tile_size(4)+atom_count(8)+tile_count(8)+payload_crc32(4)+hot_offset(8)+cold_offset(8)
        bad_off[48..56].copy_from_slice(&bad_cold.to_le_bytes());
        std::fs::write(&path, &bad_off).unwrap();
        assert!(matches!(
            read_mnov_v1(&path),
            Err(MnovError::BoundsOverflow(_))
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mnov_reader_roundtrips_tiles_and_precise_atoms_and_checks_bounds() {
        let dir = unique_temp_dir("stream_roundtrip");
        let path = dir.join("scene.mnov");
        let sha = "cafebabe01234567";
        let (positions, elements) = write_sample_stream(&path, Some(sha));

        let mut reader = MnovReader::open(&path).unwrap();
        assert_eq!(reader.total_atoms(), 7);
        assert_eq!(reader.tile_count(), 3);
        assert_eq!(reader.directory().total_atoms(), 7);
        assert_eq!(reader.source_sha256(), Some(sha));

        let mut seen_pos = Vec::new();
        let mut seen_el = Vec::new();
        for tid in 0..3 {
            let tile = reader.read_tile(TileId(tid)).unwrap();
            assert_eq!(tile.hot.len(), tile.positions.len());
            assert_eq!(tile.elements.len(), tile.positions.len());
            seen_pos.extend(tile.positions);
            seen_el.extend(tile.elements);
        }
        assert_eq!(seen_pos, positions);
        assert_eq!(seen_el, elements);

        for (idx, (&pos, &el)) in positions.iter().zip(elements.iter()).enumerate() {
            let atom = reader.read_precise(AtomId(idx as u32)).unwrap();
            assert_eq!(atom.atom_id, AtomId(idx as u32));
            assert_eq!(atom.position, pos);
            assert_eq!(atom.element, el);
        }

        assert!(reader.read_tile(TileId(3)).is_err());
        assert!(reader.read_precise(AtomId(7)).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mnov_reader_open_and_read_reject_corrupt_header_dir_and_tile_crc() {
        let dir = unique_temp_dir("stream_errors");
        let path = dir.join("corrupt.mnov");
        let _ = write_sample_stream(&path, None);
        let valid = std::fs::read(&path).unwrap();

        // Truncated header
        std::fs::write(&path, &valid[..16]).unwrap();
        assert!(matches!(
            MnovReader::open(&path),
            Err(MnovError::Truncated { .. })
        ));

        // Invalid magic
        let mut bad_magic = valid.clone();
        bad_magic[0] = b'X';
        std::fs::write(&path, &bad_magic).unwrap();
        assert!(matches!(
            MnovReader::open(&path),
            Err(MnovError::InvalidMagic)
        ));

        // Unsupported version (with valid header CRC)
        let mut bad_ver = valid.clone();
        bad_ver[8..10].copy_from_slice(&99u16.to_le_bytes());
        let ver_crc = fast_crc32(&bad_ver[0..52]);
        bad_ver[52..56].copy_from_slice(&ver_crc.to_le_bytes());
        std::fs::write(&path, &bad_ver).unwrap();
        assert!(matches!(
            MnovReader::open(&path),
            Err(MnovError::UnsupportedVersion(99))
        ));

        // Bad header CRC
        let mut bad_hcrc = valid.clone();
        bad_hcrc[52] ^= 0xAA;
        std::fs::write(&path, &bad_hcrc).unwrap();
        assert!(matches!(
            MnovReader::open(&path),
            Err(MnovError::CrcMismatch { .. })
        ));

        // Bad directory CRC
        let mut bad_dcrc = valid.clone();
        let last = bad_dcrc.len() - 1;
        bad_dcrc[last] ^= 0x0F;
        std::fs::write(&path, &bad_dcrc).unwrap();
        assert!(matches!(
            MnovReader::open(&path),
            Err(MnovError::CrcMismatch { .. })
        ));

        // Bad tile payload CRC detected on both read_tile and read_precise
        let mut bad_tcrc = valid;
        bad_tcrc[MNOV_STREAM_HEADER_SIZE] ^= 0x55;
        std::fs::write(&path, &bad_tcrc).unwrap();
        let mut r1 = MnovReader::open(&path).unwrap();
        assert!(matches!(
            r1.read_tile(TileId(0)),
            Err(MnovError::CrcMismatch { .. })
        ));
        let mut r2 = MnovReader::open(&path).unwrap();
        assert!(matches!(
            r2.read_precise(AtomId(0)),
            Err(MnovError::CrcMismatch { .. })
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
