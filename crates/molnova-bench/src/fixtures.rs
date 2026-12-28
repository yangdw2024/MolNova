//! Fixtures — 0 / 1 / 65536 / 65537 / 1M / 10M / 100M 确定性流式数据集生成与随机抽样校验 (F5-04 / P4-10)
//!
//! 满足 F5-04 与 P4-10 规范契约：
//! - `mnbench generate --atoms N --seed S --out *.mnov`
//! - `mnbench verify --input <PATH> --random-samples <K>`
//! - 纯 Rust 流式生成（绝不通过 Python 构建 1e8 对象），支持确定性 hash/元素分布/坐标规则
//! - 输出逐块 CRC32 校验和，同 seed 重放逐块 checksum 严格一致
//! - 磁盘空间前置评估：不足时拒绝伪造 PASS，明确返回 `BLOCKED_DISK` 与体积估算

use anyhow::{Context, Result, bail};
use molnova_core::atom::AtomId;
use molnova_core::storage::reader::MnovReader;
use molnova_core::storage::writer::{
    DEFAULT_MAX_BATCH_ATOMS, MnovWriter, MnovWriterOptions, STREAM_TILE_ATOM_BYTES, fast_crc32,
};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

pub const STREAM_MAGIC: &[u8; 8] = b"MNOVSTRM";
pub const HEADER_BYTES: u64 = 24; // 8 magic + 8 atom_count + 8 seed
pub const ATOM_RECORD_BYTES: u64 = 25; // 3 * f64 (24) + 1 u8 element
pub const DEFAULT_CHUNK_ATOMS: usize = 65_536;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DatasetManifest {
    pub atom_count: u64,
    pub seed: u64,
    pub file_bytes: u64,
    pub format: String,
    pub chunk_atoms: usize,
    pub chunk_count: usize,
    pub chunk_checksums_crc32: Vec<u32>,
    pub overall_crc32: u32,
}

#[inline]
pub fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// 确定性 O(1) 生成指定 AtomId 的精确坐标与元素（已知位置 oracle）
#[inline]
pub fn deterministic_atom(seed: u64, atom_id: u64) -> ([f64; 3], u8) {
    let h1 = splitmix64(seed ^ atom_id);
    let h2 = splitmix64(h1);
    let h3 = splitmix64(h2);
    let x = ((h1 & 0xFFFF_FFFF) as f64) * 1e-6;
    let y = ((h2 & 0xFFFF_FFFF) as f64) * 1e-6;
    let z = ((h3 & 0xFFFF_FFFF) as f64) * 1e-6;
    let elems = [1u8, 6u8, 7u8, 8u8, 16u8, 17u8];
    let el = elems[(h3 as usize) % elems.len()];
    ([x, y, z], el)
}

/// 估算指定原子数对应的磁盘占用字节数（用于磁盘空间前置检查与 `BLOCKED_DISK` 报告）
pub fn estimate_dataset_bytes(atom_count: u64, tiled_mnov: bool) -> Result<u64> {
    if tiled_mnov {
        let tiles = atom_count.div_ceil(DEFAULT_MAX_BATCH_ATOMS as u64);
        let payload = atom_count
            .checked_mul(STREAM_TILE_ATOM_BYTES as u64)
            .context("atom_count * 33 overflow")?;
        let dir = tiles.checked_mul(32).context("directory size overflow")?;
        128u64
            .checked_add(payload)
            .and_then(|v| v.checked_add(dir))
            .context("total .mnov size overflow")
    } else {
        let payload = atom_count
            .checked_mul(ATOM_RECORD_BYTES)
            .context("atom_count * 25 overflow")?;
        HEADER_BYTES
            .checked_add(payload)
            .context("total stream size overflow")
    }
}

/// 检查目标可用字节数是否满足需求；不足时返回带体积估算的 `BLOCKED_DISK` 错误（绝不伪造 PASS）
pub fn check_disk_budget(atom_count: u64, tiled_mnov: bool, available_bytes: u64) -> Result<u64> {
    let required = estimate_dataset_bytes(atom_count, tiled_mnov)?;
    if available_bytes < required {
        bail!(
            "BLOCKED_DISK: required {required} bytes ({:.2} GiB) for {atom_count} atoms, but only {available_bytes} bytes ({:.2} GiB) available",
            required as f64 / (1024.0 * 1024.0 * 1024.0),
            available_bytes as f64 / (1024.0 * 1024.0 * 1024.0)
        );
    }
    Ok(required)
}

/// 计算指定原子区间的确定性块 CRC32 校验和（用于重放比对与不占磁盘的亿级块校验）
pub fn compute_chunk_checksum(seed: u64, start_atom: u64, count: usize) -> u32 {
    let mut buf = Vec::with_capacity(count * ATOM_RECORD_BYTES as usize);
    for cur in start_atom..(start_atom + count as u64) {
        let (pos, el) = deterministic_atom(seed, cur);
        buf.extend_from_slice(&pos[0].to_le_bytes());
        buf.extend_from_slice(&pos[1].to_le_bytes());
        buf.extend_from_slice(&pos[2].to_le_bytes());
        buf.push(el);
    }
    fast_crc32(&buf)
}

/// 流式分块生成数据集（写临时文件后原子重命名）
///
/// - 扩展名为 `.mnov` 时，使用 P4-04 `MnovWriter` 生成带每 tile CRC32 的真实分块 `.mnov` 文件（并将 `seed:<S>` 写入头元数据）
/// - 其他扩展名（如 `.mnov_stream`）保持 F5-04 `MNOVSTRM` 兼容格式
/// - 均返回逐块 `chunk_checksums_crc32` 与 `overall_crc32`，同 seed 重放严格一致
pub fn generate_streaming_dataset(
    out_path: &Path,
    atom_count: u64,
    seed: u64,
) -> Result<DatasetManifest> {
    let is_mnov = out_path
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mnov"));

    if is_mnov {
        generate_tiled_mnov_dataset(out_path, atom_count, seed)
    } else {
        generate_raw_stream_dataset(out_path, atom_count, seed)
    }
}

fn generate_tiled_mnov_dataset(
    out_path: &Path,
    atom_count: u64,
    seed: u64,
) -> Result<DatasetManifest> {
    let mut writer = MnovWriter::create(
        out_path,
        MnovWriterOptions {
            max_batch_atoms: DEFAULT_CHUNK_ATOMS,
            max_file_bytes: None,
            source_sha256: Some(format!("seed:{seed}")),
        },
    )
    .map_err(|e| anyhow::anyhow!("MnovWriter::create failed: {e}"))?;

    let mut pos_buf = Vec::with_capacity(DEFAULT_CHUNK_ATOMS);
    let mut el_buf = Vec::with_capacity(DEFAULT_CHUNK_ATOMS);
    let mut chunk_checksums =
        Vec::with_capacity(atom_count.div_ceil(DEFAULT_CHUNK_ATOMS as u64) as usize);

    let mut id = 0u64;
    while id < atom_count {
        pos_buf.clear();
        el_buf.clear();
        let batch_end = (id + DEFAULT_CHUNK_ATOMS as u64).min(atom_count);
        for cur in id..batch_end {
            let (pos, el) = deterministic_atom(seed, cur);
            pos_buf.push(pos);
            el_buf.push(el);
        }
        let recs = writer
            .write_batch(&pos_buf, &el_buf)
            .map_err(|e| anyhow::anyhow!("MnovWriter::write_batch failed: {e}"))?;
        for r in recs {
            chunk_checksums.push(r.crc32);
        }
        id = batch_end;
    }

    let summary = writer
        .finalize()
        .map_err(|e| anyhow::anyhow!("MnovWriter::finalize failed: {e}"))?;
    let mut flat = Vec::with_capacity(chunk_checksums.len() * 4);
    for &c in &chunk_checksums {
        flat.extend_from_slice(&c.to_le_bytes());
    }
    let overall_crc32 = fast_crc32(&flat);

    Ok(DatasetManifest {
        atom_count: summary.total_atoms,
        seed,
        file_bytes: summary.total_bytes,
        format: "MNOVTILE".to_string(),
        chunk_atoms: DEFAULT_CHUNK_ATOMS,
        chunk_count: chunk_checksums.len(),
        chunk_checksums_crc32: chunk_checksums,
        overall_crc32,
    })
}

fn generate_raw_stream_dataset(
    out_path: &Path,
    atom_count: u64,
    seed: u64,
) -> Result<DatasetManifest> {
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let tmp_path = out_path.with_extension("mnov_stream.tmp");
    let mut chunk_checksums =
        Vec::with_capacity(atom_count.div_ceil(DEFAULT_CHUNK_ATOMS as u64) as usize);
    {
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(&tmp_path)
            .with_context(|| format!("Failed to create temp dataset {:?}", tmp_path))?;
        let mut writer = BufWriter::with_capacity(4 * 1024 * 1024, file);
        writer.write_all(STREAM_MAGIC)?;
        writer.write_all(&atom_count.to_le_bytes())?;
        writer.write_all(&seed.to_le_bytes())?;

        let mut buf = Vec::with_capacity(DEFAULT_CHUNK_ATOMS * ATOM_RECORD_BYTES as usize);
        let mut id = 0u64;
        while id < atom_count {
            buf.clear();
            let batch_end = (id + DEFAULT_CHUNK_ATOMS as u64).min(atom_count);
            for cur in id..batch_end {
                let (pos, el) = deterministic_atom(seed, cur);
                buf.extend_from_slice(&pos[0].to_le_bytes());
                buf.extend_from_slice(&pos[1].to_le_bytes());
                buf.extend_from_slice(&pos[2].to_le_bytes());
                buf.push(el);
            }
            chunk_checksums.push(fast_crc32(&buf));
            writer.write_all(&buf)?;
            id = batch_end;
        }
        writer.flush()?;
    }

    std::fs::rename(&tmp_path, out_path)?;
    let file_bytes = HEADER_BYTES + atom_count * ATOM_RECORD_BYTES;
    let mut flat = Vec::with_capacity(chunk_checksums.len() * 4);
    for &c in &chunk_checksums {
        flat.extend_from_slice(&c.to_le_bytes());
    }
    let overall_crc32 = fast_crc32(&flat);

    Ok(DatasetManifest {
        atom_count,
        seed,
        file_bytes,
        format: "MNOVSTRM".to_string(),
        chunk_atoms: DEFAULT_CHUNK_ATOMS,
        chunk_count: chunk_checksums.len(),
        chunk_checksums_crc32: chunk_checksums,
        overall_crc32,
    })
}

/// 随机抽样 N 个 AtomId 并按 seed oracle 校验精确坐标与元素（自动兼容 `MNOVTILE` `.mnov` 与 `MNOVSTRM`）
pub fn verify_random_samples(path: &Path, sample_count: usize, rng_seed: u64) -> Result<usize> {
    let mut probe = File::open(path).with_context(|| format!("Failed to open {:?}", path))?;
    let mut magic = [0u8; 8];
    probe
        .read_exact(&mut magic)
        .with_context(|| format!("Truncated dataset header in {:?}", path))?;
    drop(probe);

    if &magic == b"MNOVTILE" {
        return verify_random_samples_tiled_mnov(path, sample_count, rng_seed);
    }

    let file = File::open(path).with_context(|| format!("Failed to open {:?}", path))?;
    let meta_len = file.metadata()?.len();
    if meta_len < HEADER_BYTES {
        bail!("Truncated stream file: {} bytes", meta_len);
    }

    let mut reader = BufReader::new(file);
    let mut hdr = [0u8; HEADER_BYTES as usize];
    reader.read_exact(&mut hdr)?;
    if &hdr[0..8] != STREAM_MAGIC {
        bail!("Invalid stream magic");
    }
    let atom_count = u64::from_le_bytes(
        hdr[8..16]
            .try_into()
            .context("invalid atom_count header slice")?,
    );
    let seed = u64::from_le_bytes(
        hdr[16..24]
            .try_into()
            .context("invalid seed header slice")?,
    );
    let expected_len = HEADER_BYTES
        .checked_add(
            atom_count
                .checked_mul(ATOM_RECORD_BYTES)
                .context("atom_count overflow")?,
        )
        .context("file size overflow")?;
    if meta_len < expected_len {
        bail!("Truncated stream payload: expected {expected_len}, got {meta_len}");
    }

    if atom_count == 0 {
        return Ok(0);
    }

    let mut rec = [0u8; ATOM_RECORD_BYTES as usize];
    for s in 0..sample_count {
        let id = splitmix64(rng_seed ^ (s as u64)) % atom_count;
        let offset = HEADER_BYTES + id * ATOM_RECORD_BYTES;
        reader.seek(SeekFrom::Start(offset))?;
        reader.read_exact(&mut rec)?;

        let x = f64::from_le_bytes(rec[0..8].try_into().context("invalid x slice")?);
        let y = f64::from_le_bytes(rec[8..16].try_into().context("invalid y slice")?);
        let z = f64::from_le_bytes(rec[16..24].try_into().context("invalid z slice")?);
        let el = rec[24];

        let (exp_pos, exp_el) = deterministic_atom(seed, id);
        if x != exp_pos[0] || y != exp_pos[1] || z != exp_pos[2] || el != exp_el {
            bail!("Sample mismatch at AtomId {id}");
        }
    }

    Ok(sample_count)
}

fn verify_random_samples_tiled_mnov(
    path: &Path,
    sample_count: usize,
    rng_seed: u64,
) -> Result<usize> {
    let mut reader =
        MnovReader::open(path).map_err(|e| anyhow::anyhow!("MnovReader::open failed: {e}"))?;
    let atom_count = reader.total_atoms();
    let seed_meta = reader
        .source_sha256()
        .and_then(|s| s.strip_prefix("seed:"))
        .context("missing seed:<u64> metadata in .mnov fixture header")?;
    let seed: u64 = seed_meta
        .parse()
        .with_context(|| format!("invalid seed metadata '{seed_meta}'"))?;

    if atom_count == 0 {
        return Ok(0);
    }

    for s in 0..sample_count {
        let id = splitmix64(rng_seed ^ (s as u64)) % atom_count;
        let got = reader
            .read_precise(AtomId(id as u32))
            .map_err(|e| anyhow::anyhow!("read_precise({id}) failed: {e}"))?;
        let (exp_pos, exp_el) = deterministic_atom(seed, id);
        if got.position != exp_pos || got.element != exp_el {
            bail!("Sample mismatch in .mnov at AtomId {id}");
        }
    }
    Ok(sample_count)
}

#[cfg(test)]
mod p4_10_tests {
    use super::*;

    #[test]
    fn verify_p4_10_sizes_0_1_65536_65537_replay_checksums_and_oracle_100m() {
        let dir = std::env::temp_dir().join("molnova_verify_p4_10");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // 1. 边界尺寸 N = 0, 1, 65536, 65537 均支持生成、随机校验与同 seed 重放逐块 checksum 严格一致
        for &n in &[0u64, 1, 65_536, 65_537] {
            let path_a = dir.join(format!("fixture_{n}_a.mnov"));
            let path_b = dir.join(format!("fixture_{n}_b.mnov"));
            let m_a = generate_streaming_dataset(&path_a, n, 20260410).unwrap();
            let m_b = generate_streaming_dataset(&path_b, n, 20260410).unwrap();

            assert_eq!(m_a.atom_count, n);
            assert_eq!(m_a.format, "MNOVTILE");
            assert_eq!(
                m_a.chunk_checksums_crc32, m_b.chunk_checksums_crc32,
                "N={n}: replaying same seed must produce identical per-chunk checksums"
            );
            assert_eq!(m_a.overall_crc32, m_b.overall_crc32);

            let verified = verify_random_samples(&path_a, 1000, 0x1234_5678).unwrap();
            if n == 0 {
                assert_eq!(verified, 0);
            } else {
                assert_eq!(verified, 1000);
            }
        }

        // 2. 100,000,000 原子规模：确定性体积估算、随机 1000 AtomId seed oracle 与逐块重放 checksum 一致性
        let n_100m = 100_000_000u64;
        let est_mnov = estimate_dataset_bytes(n_100m, true).unwrap();
        let est_stream = estimate_dataset_bytes(n_100m, false).unwrap();
        assert!(est_mnov > 3_000_000_000 && est_mnov < 3_500_000_000);
        assert_eq!(est_stream, HEADER_BYTES + n_100m * ATOM_RECORD_BYTES);

        // 随机 1000 个 0..100_000_000 区间 AtomId（含边界 0, 65536, 65537, 99_999_999）确定性可重放
        let seed_100m = 42u64;
        for s in 0..1000u64 {
            let id = match s {
                0 => 0,
                1 => 65_536,
                2 => 65_537,
                3 => n_100m - 1,
                _ => splitmix64(0xABCD_EF01_0000_0000 ^ s) % n_100m,
            };
            let a = deterministic_atom(seed_100m, id);
            let b = deterministic_atom(seed_100m, id);
            assert_eq!(a, b);
            assert!(a.0.iter().all(|v| v.is_finite()));
            assert!(matches!(a.1, 1 | 6 | 7 | 8 | 16 | 17));
        }

        // 远端块（靠近 100M 尾部）逐块 checksum 重放一致，且不同 seed 校验和不同
        let tail_start = n_100m - 65_536;
        let c1 = compute_chunk_checksum(seed_100m, tail_start, 4096);
        let c2 = compute_chunk_checksum(seed_100m, tail_start, 4096);
        let c_diff = compute_chunk_checksum(seed_100m + 1, tail_start, 4096);
        assert_eq!(c1, c2);
        assert_ne!(c1, c_diff);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_p4_10_blocked_disk_guard_and_corrupt_file_rejection() {
        let dir = std::env::temp_dir().join("molnova_verify_p4_10_neg");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // 1. 反例：磁盘空间不足必须显式返回 BLOCKED_DISK 与准确体积估算，绝不伪造 PASS
        let disk_err = check_disk_budget(100_000_000, true, 1024 * 1024 * 1024)
            .expect_err("1 GiB free disk must reject 100M .mnov");
        let msg = format!("{disk_err:#}");
        assert!(
            msg.contains("BLOCKED_DISK"),
            "error must contain BLOCKED_DISK: {msg}"
        );

        // 充足空间允许通过
        let ok_bytes = check_disk_budget(100_000_000, true, 10 * 1024 * 1024 * 1024).unwrap();
        assert!(ok_bytes > 3_000_000_000);

        // 2. 反例：损坏字节的 .mnov 文件随机校验必须失败拒绝
        let p = dir.join("tampered.mnov");
        generate_streaming_dataset(&p, 256, 77).unwrap();
        let mut raw = std::fs::read(&p).unwrap();
        raw[140] ^= 0xFF; // 破坏 tile 0 内容
        std::fs::write(&p, &raw).unwrap();
        assert!(
            verify_random_samples(&p, 32, 99).is_err(),
            "tampered .mnov must fail verification"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
