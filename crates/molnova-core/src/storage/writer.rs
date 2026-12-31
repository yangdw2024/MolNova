//! Writer — `.mnov` v1 原子写入器与 P4-04 流式分块写入器
//!
//! 满足 F5-01 与 P4-04 规范契约：
//! - `write_mnov_v1`（F5-01 全量分子原子写入）
//! - `MnovWriter::write_batch` / `MnovWriter::finalize` / `MnovWriter::abort`
//! - 逐批流式落盘限制内存峰值 + 每 tile CRC32 + `sync_all()` + 原子重命名
//! - 异常/取消自动删除 temp 文件且绝不破坏已有合法缓存；Windows 占用兜底恢复日志与清理工具

use crate::atom::TileId;
use crate::molecule::Molecule;
use crate::storage::directory::TileRecord;
use crate::storage::format::{
    MNOV_DEFAULT_TILE_SIZE, MNOV_ENDIAN_LITTLE, MNOV_HEADER_SIZE, MNOV_MAGIC, MNOV_MAJOR_VERSION,
    MNOV_MINOR_VERSION, MnovError, MnovHeader, compute_crc32,
};
use crate::storage::tile::HotAtom8B;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// P4-04 流式分块 `.mnov` 文件头魔数
pub const MNOV_STREAM_MAGIC: [u8; 8] = *b"MNOVTILE";

/// P4-04 流式分块 `.mnov` 文件头固定大小（128 字节，显式小端）
pub const MNOV_STREAM_HEADER_SIZE: usize = 128;

/// 每原子热区字节数（`HotAtom8B` = 8B）
pub const STREAM_HOT_ATOM_BYTES: usize = 8;

/// 每原子精确冷区字节数（3 × f64 + 1B element = 25B）
pub const STREAM_COLD_ATOM_BYTES: usize = 25;

/// 每原子总载荷字节数（8 + 25 = 33B）
pub const STREAM_TILE_ATOM_BYTES: usize = STREAM_HOT_ATOM_BYTES + STREAM_COLD_ATOM_BYTES;

/// 默认单批流式写入最大原子数（65,536 原子 ≈ 2.16 MB 临时缓冲，严格封顶内存峰值）
pub const DEFAULT_MAX_BATCH_ATOMS: usize = 65_536;

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

/// 编译期生成的 IEEE 802.3 CRC32 查找表（与 `format::compute_crc32` 逐位一致，速度提升 ~16x）
const CRC32_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0usize;
    while i < 256 {
        let mut c = i as u32;
        let mut k = 0;
        while k < 8 {
            if (c & 1) != 0 {
                c = 0xEDB8_8320 ^ (c >> 1);
            } else {
                c >>= 1;
            }
            k += 1;
        }
        table[i] = c;
        i += 1;
    }
    table
};

/// 查表法计算 IEEE 802.3 CRC32（与 `compute_crc32` 完全等价）
#[inline]
pub fn fast_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        let idx = ((crc ^ (b as u32)) & 0xFF) as usize;
        crc = (crc >> 8) ^ CRC32_TABLE[idx];
    }
    !crc
}

/// 将 Molecule 原子写入 `.mnov` v1 文件（F5-01 契约函数）
pub fn write_mnov_v1(mol: &Molecule, out_path: &Path) -> Result<(), MnovError> {
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| MnovError::Io(e.to_string()))?;
    }

    let n = mol.atoms.len();
    let tile_size = MNOV_DEFAULT_TILE_SIZE;
    let tile_count = if n == 0 {
        0
    } else {
        (n as u64).div_ceil(tile_size as u64)
    };

    let mut payload = Vec::with_capacity(n * 8 + n * 24 + 1024);

    // 1. 热区：每个原子 8 字节紧凑量化坐标 + 元素
    let hot_offset = MNOV_HEADER_SIZE as u64;
    for i in 0..n {
        let p = i * 3;
        let qx = (mol.atoms.positions[p] * 10.0).clamp(-32767.0, 32767.0) as i16;
        let qy = (mol.atoms.positions[p + 1] * 10.0).clamp(-32767.0, 32767.0) as i16;
        let qz = (mol.atoms.positions[p + 2] * 10.0).clamp(-32767.0, 32767.0) as i16;
        let hot = HotAtom8B {
            q_x: qx,
            q_y: qy,
            q_z: qz,
            element: mol.atoms.elements[i].0,
            flags: 0,
        };
        payload.extend_from_slice(&hot.to_bytes());
    }

    // 2. 冷区：精确 f64 坐标、元素与原始 source_serials
    let cold_offset =
        hot_offset
            .checked_add((n as u64).checked_mul(8).ok_or_else(|| {
                MnovError::BoundsOverflow("hot section size overflow".to_string())
            })?)
            .ok_or_else(|| MnovError::BoundsOverflow("cold_offset overflow".to_string()))?;

    for &coord in &mol.atoms.positions {
        payload.extend_from_slice(&coord.to_le_bytes());
    }
    for &el in &mol.atoms.elements {
        payload.push(el.0);
    }
    let has_serials: u8 = if mol.source_serials.len() == n { 1 } else { 0 };
    payload.push(has_serials);
    if has_serials == 1 {
        for s in &mol.source_serials {
            payload.extend_from_slice(s);
        }
    }

    let payload_crc32 = compute_crc32(&payload);
    let mut sha_bytes = [0u8; 64];
    if let Some(sha) = &mol.source_sha256 {
        let raw = sha.as_bytes();
        let copy_len = raw.len().min(64);
        sha_bytes[..copy_len].copy_from_slice(&raw[..copy_len]);
    }

    let header = MnovHeader {
        magic: MNOV_MAGIC,
        major_version: MNOV_MAJOR_VERSION,
        minor_version: MNOV_MINOR_VERSION,
        tile_size,
        atom_count: n as u64,
        tile_count,
        payload_crc32,
        hot_offset,
        cold_offset,
        source_sha256: sha_bytes,
    };

    let tmp_path = out_path.with_extension("mnov.tmp");
    let mut file_bytes = Vec::with_capacity(MNOV_HEADER_SIZE + payload.len());
    file_bytes.extend_from_slice(&header.to_bytes());
    file_bytes.extend_from_slice(&payload);

    std::fs::write(&tmp_path, &file_bytes).map_err(|e| MnovError::Io(e.to_string()))?;
    std::fs::rename(&tmp_path, out_path).map_err(|e| MnovError::Io(e.to_string()))?;
    Ok(())
}

/// P4-04 流式写入器配置
#[derive(Debug, Clone)]
pub struct MnovWriterOptions {
    /// 单 tile / 单批最大原子数，用于严格限制内存峰值
    pub max_batch_atoms: usize,
    /// 可选磁盘写入字节上限（用于确定性磁盘满注入测试与空间配额保护）
    pub max_file_bytes: Option<u64>,
    /// 可选源数据 SHA-256 字符串
    pub source_sha256: Option<String>,
}

impl Default for MnovWriterOptions {
    fn default() -> Self {
        Self {
            max_batch_atoms: DEFAULT_MAX_BATCH_ATOMS,
            max_file_bytes: None,
            source_sha256: None,
        }
    }
}

/// 流式写入完成后的提交摘要
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MnovWriteSummary {
    pub path: PathBuf,
    pub total_atoms: u64,
    pub tile_count: u32,
    pub total_bytes: u64,
    pub directory_crc32: u32,
    pub peak_batch_buffer_bytes: usize,
}

/// P4-04 契约结构：流式分块 `.mnov` 写入器（temp + fsync + atomic rename）
pub struct MnovWriter {
    final_path: PathBuf,
    tmp_path: PathBuf,
    writer: Option<BufWriter<File>>,
    options: MnovWriterOptions,
    records: Vec<TileRecord>,
    total_atoms: u64,
    current_offset: u64,
    scratch: Vec<u8>,
    peak_batch_buffer_bytes: usize,
    finalized: bool,
}

impl MnovWriter {
    /// 创建绑定到目标路径的流式写入器，实际落盘至同目录独立临时文件
    pub fn create(final_path: &Path, options: MnovWriterOptions) -> Result<Self, MnovError> {
        if let Some(parent) = final_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| MnovError::Io(e.to_string()))?;
        }
        let max_batch_atoms = options.max_batch_atoms.max(1);
        let opts = MnovWriterOptions {
            max_batch_atoms,
            ..options
        };

        if let Some(limit) = opts.max_file_bytes
            && limit < MNOV_STREAM_HEADER_SIZE as u64
        {
            return Err(MnovError::Io(format!(
                "simulated disk full: limit {limit} < header size {MNOV_STREAM_HEADER_SIZE}"
            )));
        }

        let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let file_name = final_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("cache");
        let tmp_name = format!(".{file_name}.{pid}.{seq}.mnov.tmp");
        let tmp_path = final_path.with_file_name(tmp_name);

        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp_path)
            .map_err(|e| MnovError::Io(format!("failed to create temp file: {e}")))?;

        let mut writer = BufWriter::with_capacity(2 * 1024 * 1024, file);
        let placeholder_header = [0u8; MNOV_STREAM_HEADER_SIZE];
        writer
            .write_all(&placeholder_header)
            .map_err(|e| MnovError::Io(format!("failed to write header placeholder: {e}")))?;

        Ok(Self {
            final_path: final_path.to_path_buf(),
            tmp_path,
            writer: Some(writer),
            options: opts,
            records: Vec::new(),
            total_atoms: 0,
            current_offset: MNOV_STREAM_HEADER_SIZE as u64,
            scratch: Vec::new(),
            peak_batch_buffer_bytes: 0,
            finalized: false,
        })
    }

    pub fn temp_path(&self) -> &Path {
        &self.tmp_path
    }

    pub fn peak_batch_buffer_bytes(&self) -> usize {
        self.peak_batch_buffer_bytes
    }

    /// 逐批写入原子坐标与元素，自动按 `max_batch_atoms` 切分以封顶内存峰值，并计算每 tile CRC32
    pub fn write_batch(
        &mut self,
        positions: &[[f64; 3]],
        elements: &[u8],
    ) -> Result<Vec<TileRecord>, MnovError> {
        if self.finalized {
            return Err(MnovError::Io("writer already finalized".to_string()));
        }
        if positions.len() != elements.len() {
            return Err(MnovError::BoundsOverflow(format!(
                "batch positions length {} != elements length {}",
                positions.len(),
                elements.len()
            )));
        }
        if positions.is_empty() {
            return Ok(Vec::new());
        }

        let mut added = Vec::new();
        let max_batch = self.options.max_batch_atoms;
        let mut start = 0usize;
        while start < positions.len() {
            let end = (start + max_batch).min(positions.len());
            let sub_pos = &positions[start..end];
            let sub_el = &elements[start..end];
            let rec = self.write_single_tile(sub_pos, sub_el)?;
            added.push(rec);
            start = end;
        }
        Ok(added)
    }

    fn write_single_tile(
        &mut self,
        positions: &[[f64; 3]],
        elements: &[u8],
    ) -> Result<TileRecord, MnovError> {
        let count = positions.len();
        let count_u32 = u32::try_from(count)
            .map_err(|_| MnovError::BoundsOverflow("tile atom_count exceeds u32".to_string()))?;
        let tile_id_u32 = u32::try_from(self.records.len())
            .map_err(|_| MnovError::BoundsOverflow("tile_count exceeds u32".to_string()))?;
        let byte_len = count.checked_mul(STREAM_TILE_ATOM_BYTES).ok_or_else(|| {
            MnovError::BoundsOverflow("tile payload byte_len overflow".to_string())
        })?;
        let byte_len_u32 = u32::try_from(byte_len)
            .map_err(|_| MnovError::BoundsOverflow("tile payload exceeds u32 bytes".to_string()))?;

        let next_offset = self
            .current_offset
            .checked_add(byte_len as u64)
            .ok_or_else(|| MnovError::BoundsOverflow("file offset overflow".to_string()))?;
        if let Some(limit) = self.options.max_file_bytes
            && next_offset > limit
        {
            return Err(MnovError::Io(format!(
                "simulated disk full: write of {byte_len} bytes at offset {} exceeds limit {limit}",
                self.current_offset
            )));
        }

        self.scratch.clear();
        if self.scratch.capacity() < byte_len {
            self.scratch.reserve(byte_len - self.scratch.capacity());
        }

        // 1. 热区：8B/原子
        for (i, pos) in positions.iter().enumerate() {
            if !pos[0].is_finite() || !pos[1].is_finite() || !pos[2].is_finite() {
                return Err(MnovError::BoundsOverflow(format!(
                    "non-finite coordinate in write_batch at local index {i}: {pos:?}"
                )));
            }
            let hot = HotAtom8B {
                q_x: (pos[0] * 10.0).clamp(-32767.0, 32767.0) as i16,
                q_y: (pos[1] * 10.0).clamp(-32767.0, 32767.0) as i16,
                q_z: (pos[2] * 10.0).clamp(-32767.0, 32767.0) as i16,
                element: elements[i],
                flags: 0,
            };
            self.scratch.extend_from_slice(&hot.to_bytes());
        }

        // 2. 冷区：25B/原子 (3 * f64 LE + 1B element)
        for (i, pos) in positions.iter().enumerate() {
            self.scratch.extend_from_slice(&pos[0].to_le_bytes());
            self.scratch.extend_from_slice(&pos[1].to_le_bytes());
            self.scratch.extend_from_slice(&pos[2].to_le_bytes());
            self.scratch.push(elements[i]);
        }

        self.peak_batch_buffer_bytes = self.peak_batch_buffer_bytes.max(self.scratch.len());
        let crc32 = fast_crc32(&self.scratch);

        let writer = self
            .writer
            .as_mut()
            .ok_or_else(|| MnovError::Io("writer handle already closed".to_string()))?;
        writer
            .write_all(&self.scratch)
            .map_err(|e| MnovError::Io(format!("failed writing tile payload: {e}")))?;

        let record = TileRecord {
            tile_id: TileId(tile_id_u32),
            first_atom_id: self.total_atoms,
            atom_count: count_u32,
            byte_offset: self.current_offset,
            byte_len: byte_len_u32,
            crc32,
        };

        self.total_atoms = self
            .total_atoms
            .checked_add(count as u64)
            .ok_or_else(|| MnovError::BoundsOverflow("total_atoms overflow".to_string()))?;
        self.current_offset = next_offset;
        self.records.push(record);
        Ok(record)
    }

    /// 显式取消并清理临时文件，已有目标缓存绝不受影响
    pub fn abort(mut self) -> Result<(), MnovError> {
        self.cleanup_temp_internal();
        self.finalized = true;
        Ok(())
    }

    /// 写入目录 + 文件头 CRC + `sync_all()` + 原子重命名提交
    pub fn finalize(mut self) -> Result<MnovWriteSummary, MnovError> {
        if self.finalized {
            return Err(MnovError::Io("writer already finalized".to_string()));
        }

        let directory_offset = self.current_offset;
        let mut dir_bytes = Vec::with_capacity(
            self.records.len() * crate::storage::directory::TILE_RECORD_WIRE_BYTES,
        );
        for rec in &self.records {
            dir_bytes.extend_from_slice(&rec.to_bytes());
        }
        let directory_bytes = dir_bytes.len() as u64;
        let total_bytes = directory_offset
            .checked_add(directory_bytes)
            .ok_or_else(|| MnovError::BoundsOverflow("total_bytes overflow".to_string()))?;

        if let Some(limit) = self.options.max_file_bytes
            && total_bytes > limit
        {
            self.cleanup_temp_internal();
            self.finalized = true;
            return Err(MnovError::Io(format!(
                "simulated disk full during finalize: total {total_bytes} > limit {limit}"
            )));
        }

        let directory_crc32 = fast_crc32(&dir_bytes);
        let tile_count = self.records.len() as u32;

        let mut header = [0u8; MNOV_STREAM_HEADER_SIZE];
        header[0..8].copy_from_slice(&MNOV_STREAM_MAGIC);
        header[8..10].copy_from_slice(&MNOV_MAJOR_VERSION.to_le_bytes());
        header[10..12].copy_from_slice(&MNOV_MINOR_VERSION.to_le_bytes());
        header[12..16].copy_from_slice(&(MNOV_ENDIAN_LITTLE as u32).to_le_bytes());
        header[16..24].copy_from_slice(&self.total_atoms.to_le_bytes());
        header[24..28].copy_from_slice(&tile_count.to_le_bytes());
        header[28..32].copy_from_slice(&0u32.to_le_bytes());
        header[32..40].copy_from_slice(&directory_offset.to_le_bytes());
        header[40..48].copy_from_slice(&directory_bytes.to_le_bytes());
        header[48..52].copy_from_slice(&directory_crc32.to_le_bytes());
        let header_crc32 = fast_crc32(&header[0..52]);
        header[52..56].copy_from_slice(&header_crc32.to_le_bytes());
        if let Some(sha) = &self.options.source_sha256 {
            let raw = sha.as_bytes();
            let copy_len = raw.len().min(64);
            header[56..56 + copy_len].copy_from_slice(&raw[..copy_len]);
        }

        let mut writer = self
            .writer
            .take()
            .ok_or_else(|| MnovError::Io("writer handle missing".to_string()))?;

        let write_res = (|| -> std::io::Result<()> {
            writer.write_all(&dir_bytes)?;
            writer.flush()?;
            let mut file = writer.into_inner().map_err(|e| e.into_error())?;
            file.seek(SeekFrom::Start(0))?;
            file.write_all(&header)?;
            file.sync_all()?;
            Ok(())
        })();

        if let Err(e) = write_res {
            self.cleanup_temp_internal();
            self.finalized = true;
            return Err(MnovError::Io(format!("failed finalizing temp file: {e}")));
        }

        if let Err(e) = std::fs::rename(&self.tmp_path, &self.final_path) {
            write_recovery_log(
                &self.final_path,
                &self.tmp_path,
                &format!("atomic rename failed (possible Windows file lock): {e}"),
            );
            self.cleanup_temp_internal();
            self.finalized = true;
            return Err(MnovError::Io(format!(
                "atomic rename {:?} -> {:?} failed: {e}",
                self.tmp_path, self.final_path
            )));
        }

        self.finalized = true;
        Ok(MnovWriteSummary {
            path: self.final_path.clone(),
            total_atoms: self.total_atoms,
            tile_count,
            total_bytes,
            directory_crc32,
            peak_batch_buffer_bytes: self.peak_batch_buffer_bytes,
        })
    }

    fn cleanup_temp_internal(&mut self) {
        // 先释放文件句柄再删除，避免 Windows 句柄占用导致删除失败
        let _ = self.writer.take();
        if self.tmp_path.exists()
            && let Err(e) = std::fs::remove_file(&self.tmp_path)
        {
            write_recovery_log(
                &self.final_path,
                &self.tmp_path,
                &format!("temp cleanup failed: {e}"),
            );
        }
    }
}

impl Drop for MnovWriter {
    fn drop(&mut self) {
        if !self.finalized {
            self.cleanup_temp_internal();
        }
    }
}

fn write_recovery_log(final_path: &Path, tmp_path: &Path, reason: &str) {
    let log_path = final_path.with_extension("mnov.recovery.log");
    let msg = format!(
        "target={}\ntemp={}\nreason={}\n",
        final_path.display(),
        tmp_path.display(),
        reason
    );
    let _ = std::fs::write(log_path, msg);
}

/// 清理指定目录下残留的 `.mnov.tmp` 临时文件与 `.mnov.recovery.log` 恢复日志
pub fn cleanup_stale_temps(dir: &Path) -> Result<usize, MnovError> {
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut removed = 0usize;
    let entries = std::fs::read_dir(dir).map_err(|e| MnovError::Io(e.to_string()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if let Some(name) = p.file_name().and_then(|s| s.to_str())
            && (name.ends_with(".mnov.tmp") || name.ends_with(".mnov.recovery.log"))
            && std::fs::remove_file(&p).is_ok()
        {
            removed += 1;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::directory::TILE_RECORD_WIRE_BYTES;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "molnova_writer_test_{label}_{}_{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn fast_crc32_matches_compute_crc32_and_ieee_vector() {
        assert_eq!(fast_crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(fast_crc32(b""), compute_crc32(b""));
        assert_eq!(fast_crc32(b"x"), compute_crc32(b"x"));
        let data: Vec<u8> = (0u32..4096).map(|i| ((i * 31 + 17) & 0xFF) as u8).collect();
        assert_eq!(fast_crc32(&data), compute_crc32(&data));
    }

    #[test]
    fn mnov_writer_streams_batches_caps_peak_buffer_and_writes_valid_header() {
        let dir = unique_temp_dir("stream");
        let final_path = dir.join("scene.mnov");
        let sha = "deadbeef0123456789abcdef";

        let mut writer = MnovWriter::create(
            &final_path,
            MnovWriterOptions {
                max_batch_atoms: 3,
                max_file_bytes: None,
                source_sha256: Some(sha.to_string()),
            },
        )
        .unwrap();
        let tmp_path = writer.temp_path().to_path_buf();
        assert!(tmp_path.exists());

        // Empty batch is a clean no-op
        assert!(writer.write_batch(&[], &[]).unwrap().is_empty());

        let positions: Vec<[f64; 3]> = (0..7)
            .map(|i| [i as f64 * 1.25, -(i as f64) * 0.5, i as f64 * 0.25])
            .collect();
        let elements = [6u8, 6, 7, 8, 1, 1, 16];
        let tiles = writer.write_batch(&positions, &elements).unwrap();

        assert_eq!(tiles.len(), 3);
        assert_eq!(tiles[0].atom_count, 3);
        assert_eq!(tiles[1].atom_count, 3);
        assert_eq!(tiles[2].atom_count, 1);
        assert_eq!(tiles[0].first_atom_id, 0);
        assert_eq!(tiles[1].first_atom_id, 3);
        assert_eq!(tiles[2].first_atom_id, 6);
        assert_eq!(writer.peak_batch_buffer_bytes(), 3 * STREAM_TILE_ATOM_BYTES);

        let summary = writer.finalize().unwrap();
        assert!(!tmp_path.exists());
        assert!(final_path.exists());
        assert_eq!(summary.total_atoms, 7);
        assert_eq!(summary.tile_count, 3);
        assert_eq!(summary.peak_batch_buffer_bytes, 3 * STREAM_TILE_ATOM_BYTES);
        let expected_dir_off = (MNOV_STREAM_HEADER_SIZE + 7 * STREAM_TILE_ATOM_BYTES) as u64;
        let expected_dir_bytes = (3 * TILE_RECORD_WIRE_BYTES) as u64;
        assert_eq!(summary.total_bytes, expected_dir_off + expected_dir_bytes);

        let raw = std::fs::read(&final_path).unwrap();
        assert_eq!(raw.len() as u64, summary.total_bytes);
        assert_eq!(&raw[0..8], &MNOV_STREAM_MAGIC);
        let stored_header_crc = u32::from_le_bytes(raw[52..56].try_into().unwrap());
        assert_eq!(stored_header_crc, fast_crc32(&raw[0..52]));
        let stored_dir_crc = u32::from_le_bytes(raw[48..52].try_into().unwrap());
        assert_eq!(stored_dir_crc, summary.directory_crc32);
        assert_eq!(
            stored_dir_crc,
            fast_crc32(&raw[expected_dir_off as usize..])
        );
        assert_eq!(&raw[56..56 + sha.len()], sha.as_bytes());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mnov_writer_rejects_mismatched_non_finite_and_disk_full_preserving_existing() {
        let dir = unique_temp_dir("guards");
        let final_path = dir.join("existing.mnov");
        let sentinel = b"VALID_EXISTING_CACHE";
        std::fs::write(&final_path, sentinel).unwrap();

        // Limit smaller than header fails immediately
        assert!(MnovWriter::create(
            &final_path,
            MnovWriterOptions {
                max_batch_atoms: 4,
                max_file_bytes: Some((MNOV_STREAM_HEADER_SIZE - 1) as u64),
                source_sha256: None,
            },
        )
        .is_err());

        // Mismatched lengths and non-finite coordinates fail without clobbering existing file
        let mut writer = MnovWriter::create(
            &final_path,
            MnovWriterOptions {
                max_batch_atoms: 4,
                max_file_bytes: Some(
                    (MNOV_STREAM_HEADER_SIZE + 2 * STREAM_TILE_ATOM_BYTES) as u64,
                ),
                source_sha256: None,
            },
        )
        .unwrap();
        let tmp_path = writer.temp_path().to_path_buf();
        assert!(writer.write_batch(&[[0.0, 0.0, 0.0]], &[]).is_err());
        assert!(writer.write_batch(&[[f64::NAN, 0.0, 0.0]], &[6]).is_err());
        assert!(writer
            .write_batch(&[[0.0, f64::INFINITY, 0.0]], &[6])
            .is_err());
        assert!(writer
            .write_batch(&[[0.0; 3]; 3], &[6, 6, 6])
            .is_err());
        writer.abort().unwrap();
        assert!(!tmp_path.exists());
        assert_eq!(std::fs::read(&final_path).unwrap(), sentinel);

        // Disk full during finalize (payload fits, directory pushes over limit)
        let mut writer2 = MnovWriter::create(
            &final_path,
            MnovWriterOptions {
                max_batch_atoms: 4,
                max_file_bytes: Some((MNOV_STREAM_HEADER_SIZE + STREAM_TILE_ATOM_BYTES) as u64),
                source_sha256: None,
            },
        )
        .unwrap();
        let tmp_path2 = writer2.temp_path().to_path_buf();
        writer2.write_batch(&[[1.0, 2.0, 3.0]], &[6]).unwrap();
        assert!(writer2.finalize().is_err());
        assert!(!tmp_path2.exists());
        assert_eq!(std::fs::read(&final_path).unwrap(), sentinel);

        // Implicit drop cleans up temp file
        let tmp_path3 = {
            let w3 = MnovWriter::create(&final_path, MnovWriterOptions::default()).unwrap();
            let p = w3.temp_path().to_path_buf();
            assert!(p.exists());
            p
        };
        assert!(!tmp_path3.exists());
        assert_eq!(std::fs::read(&final_path).unwrap(), sentinel);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_stale_temps_removes_only_tmp_and_recovery_logs() {
        let dir = unique_temp_dir("cleanup");
        let missing = dir.join("does_not_exist");
        assert_eq!(cleanup_stale_temps(&missing).unwrap(), 0);

        let tmp = dir.join("old.mnov.tmp");
        let log = dir.join("old.mnov.recovery.log");
        let keep = dir.join("keep.mnov");
        std::fs::write(&tmp, b"tmp").unwrap();
        std::fs::write(&log, b"log").unwrap();
        std::fs::write(&keep, b"keep").unwrap();

        assert_eq!(cleanup_stale_temps(&dir).unwrap(), 2);
        assert!(!tmp.exists());
        assert!(!log.exists());
        assert!(keep.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
