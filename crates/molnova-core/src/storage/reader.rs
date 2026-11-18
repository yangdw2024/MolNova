//! Reader — `.mnov` v1 安全读取与反序列化器
//!
//! 满足 F5-01 规范契约：
//! - `read_mnov_v1`
//! - 严格 checked arithmetic 边界检查、CRC32 校验与版本检查
//! - 拒绝坏 CRC、截断文件、越界 tile 与未知 major version，绝不内存爆炸

use crate::atom::ElementIndex;
use crate::molecule::Molecule;
use crate::storage::format::{MNOV_HEADER_SIZE, MnovError, MnovHeader, validate_crc};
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
        let val = f64::from_le_bytes(payload[cursor..cursor + 8].try_into().unwrap());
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
