//! Fixtures — 1M/10M/100M 确定性流式数据集生成与随机抽样校验
//!
//! 满足 F5-04 规范契约：
//! - `mnbench generate --atoms`
//! - `mnbench verify --random-samples`

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;

const STREAM_MAGIC: &[u8; 8] = b"MNOVSTRM";
const HEADER_BYTES: u64 = 24; // 8 magic + 8 atom_count + 8 seed
const ATOM_RECORD_BYTES: u64 = 25; // 3 * f64 (24) + 1 u8 element

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatasetManifest {
    pub atom_count: u64,
    pub seed: u64,
    pub file_bytes: u64,
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// 确定性 O(1) 生成指定 AtomId 的精确坐标与元素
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

/// 流式分块生成 1M/10M/100M 数据集（写临时文件后原子重命名）
pub fn generate_streaming_dataset(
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

        let mut buf = Vec::with_capacity(65_536 * ATOM_RECORD_BYTES as usize);
        let mut id = 0u64;
        while id < atom_count {
            buf.clear();
            let batch_end = (id + 65_536).min(atom_count);
            for cur in id..batch_end {
                let (pos, el) = deterministic_atom(seed, cur);
                buf.extend_from_slice(&pos[0].to_le_bytes());
                buf.extend_from_slice(&pos[1].to_le_bytes());
                buf.extend_from_slice(&pos[2].to_le_bytes());
                buf.push(el);
            }
            writer.write_all(&buf)?;
            id = batch_end;
        }
        writer.flush()?;
    }

    std::fs::rename(&tmp_path, out_path)?;
    let file_bytes = HEADER_BYTES + atom_count * ATOM_RECORD_BYTES;
    Ok(DatasetManifest {
        atom_count,
        seed,
        file_bytes,
    })
}

/// 随机抽样 N 个 AtomId 并校验精确坐标与元素
pub fn verify_random_samples(path: &Path, sample_count: usize, rng_seed: u64) -> Result<usize> {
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
    let atom_count = u64::from_le_bytes(hdr[8..16].try_into().unwrap());
    let seed = u64::from_le_bytes(hdr[16..24].try_into().unwrap());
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

        let x = f64::from_le_bytes(rec[0..8].try_into().unwrap());
        let y = f64::from_le_bytes(rec[8..16].try_into().unwrap());
        let z = f64::from_le_bytes(rec[16..24].try_into().unwrap());
        let el = rec[24];

        let (exp_pos, exp_el) = deterministic_atom(seed, id);
        if x != exp_pos[0] || y != exp_pos[1] || z != exp_pos[2] || el != exp_el {
            bail!("Sample mismatch at AtomId {id}");
        }
    }

    Ok(sample_count)
}
