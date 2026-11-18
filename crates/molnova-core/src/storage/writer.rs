//! Writer — `.mnov` v1 原子写入器
//!
//! 满足 F5-01 规范契约：
//! - `write_mnov_v1`
//! - 8B 热数据 + f64 精确冷侧车 + CRC32 + 临时文件原子提交

use crate::molecule::Molecule;
use crate::storage::format::{
    MNOV_DEFAULT_TILE_SIZE, MNOV_HEADER_SIZE, MNOV_MAGIC, MNOV_MAJOR_VERSION, MNOV_MINOR_VERSION,
    MnovError, MnovHeader, compute_crc32,
};
use crate::storage::tile::HotAtom8B;
use std::path::Path;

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
