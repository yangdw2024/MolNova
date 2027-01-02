//! DelPhi / GRASP Electrostatic Potential Binary PHI Parser (P6-08)
//!
//! 明确支持并严格校验标准 DelPhi/GRASP Fortran 无格式 32-bit 二进制 PHI 变体：
//! - Record 1: 20 bytes `uplbl`
//! - Record 2: 70 bytes `nxtlbl` (10) + `toplbl` (60)
//! - Record 3: `4 * N^3` bytes float32 立方静电势网格（Fortran 列主序 `ix` 最快）
//! - Record 4: 16 bytes `botlbl`
//! - Record 5: 16 bytes `scale (f32)` + `oldmid [f32; 3]`（`step = 1/scale`, `origin = oldmid - (N-1)/(2*scale)`）
//!
//! 自动嗅探 Little-Endian 与 Big-Endian；对无法确认的 PHI 变体（例如未知 Fortran 头长度、
//! 64-bit 记录标记、UHBD 或损坏格式）明确返回 `CompatError::UnsupportedFormat`，绝不假读入全零。

use crate::error::CompatError;
use molnova_core::volume::{MAX_SAFE_VOXEL_COUNT, VolumeGrid, VolumeLengthUnit};

/// 显式声明支持的 PHI 格式变体
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhiVariant {
    DelphiFortran32,
}

#[derive(Debug, Clone)]
pub struct PhiData {
    pub grid: VolumeGrid,
    pub variant: PhiVariant,
    pub is_little_endian: bool,
    pub label: String,
    pub sanitized_non_finite_count: usize,
}

/// 解析 DelPhi/GRASP 二进制 PHI 文件；未知变体显式返回 `UnsupportedFormat`（绝不填零）
pub fn parse_phi(bytes: &[u8]) -> Result<PhiData, CompatError> {
    if bytes.is_empty() {
        return Err(CompatError::EmptyContent);
    }
    if bytes.len() < 152 {
        return Err(CompatError::UnsupportedFormat(format!(
            "Unsupported or truncated PHI variant ({} bytes; expected DelPhi Fortran 32-bit record layout)",
            bytes.len()
        )));
    }

    // Record 1 must be 20 bytes in either LE or BE
    let rec1_le = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let rec1_be = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let is_little_endian = if rec1_le == 20 {
        true
    } else if rec1_be == 20 {
        false
    } else {
        return Err(CompatError::UnsupportedFormat(format!(
            "Unsupported PHI variant: expected DelPhi Fortran 32-bit record-1 length 20, got LE={rec1_le}/BE={rec1_be}. \
             Non-DelPhi variants (e.g., UHBD or 64-bit Fortran markers) are explicitly unsupported and will not be zero-filled."
        )));
    };

    let read_u32 = |off: usize| -> Result<u32, CompatError> {
        if off + 4 > bytes.len() {
            return Err(CompatError::TruncatedData {
                format: "PHI",
                expected: "4-byte Fortran record marker".to_string(),
                found: "EOF".to_string(),
            });
        }
        let b = [bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]];
        Ok(if is_little_endian {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let read_f32 = |off: usize| -> Result<f32, CompatError> {
        if off + 4 > bytes.len() {
            return Err(CompatError::TruncatedData {
                format: "PHI",
                expected: "4-byte float32".to_string(),
                found: "EOF".to_string(),
            });
        }
        let b = [bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]];
        Ok(if is_little_endian {
            f32::from_le_bytes(b)
        } else {
            f32::from_be_bytes(b)
        })
    };

    let read_record = |cursor: &mut usize,
                       expected_len: Option<usize>|
     -> Result<&[u8], CompatError> {
        let start_len = read_u32(*cursor)? as usize;
        *cursor += 4;
        if let Some(exp) = expected_len
            && start_len != exp
        {
            return Err(CompatError::UnsupportedFormat(format!(
                "Unsupported PHI variant: expected Fortran record length {exp}, got {start_len}"
            )));
        }
        if *cursor + start_len + 4 > bytes.len() {
            return Err(CompatError::TruncatedData {
                format: "PHI",
                expected: format!("{start_len} bytes Fortran record + footer"),
                found: format!("{} bytes remaining", bytes.len().saturating_sub(*cursor)),
            });
        }
        let payload = &bytes[*cursor..*cursor + start_len];
        *cursor += start_len;
        let end_len = read_u32(*cursor)? as usize;
        *cursor += 4;
        if end_len != start_len {
            return Err(CompatError::InvalidFormat {
                format: "PHI",
                line: 0,
                message: format!(
                    "Mismatched PHI Fortran record footer length: header={start_len}, footer={end_len}"
                ),
            });
        }
        Ok(payload)
    };

    let mut cur = 0usize;
    let uplbl = read_record(&mut cur, Some(20))?;
    let midlbl = read_record(&mut cur, Some(70))?;
    let phi_payload = read_record(&mut cur, None)?;
    let _botlbl = read_record(&mut cur, Some(16))?;
    let footer = read_record(&mut cur, Some(16))?;

    if !phi_payload.len().is_multiple_of(4) {
        return Err(CompatError::UnsupportedFormat(format!(
            "Unsupported PHI payload byte length {} (not divisible by 4)",
            phi_payload.len()
        )));
    }
    let total_voxels = phi_payload.len() / 4;
    if total_voxels == 0 || total_voxels > MAX_SAFE_VOXEL_COUNT {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "PHI voxel count {total_voxels} out of safe bounds (1..={MAX_SAFE_VOXEL_COUNT})"
        )));
    }

    // DelPhi grids are cubic N x N x N
    let n = (total_voxels as f64).cbrt().round() as usize;
    if n == 0 || n * n * n != total_voxels {
        return Err(CompatError::UnsupportedFormat(format!(
            "Unsupported non-cubic PHI grid ({total_voxels} voxels; DelPhi requires N^3)"
        )));
    }

    let footer_off = cur - 20; // start of 16-byte footer payload
    let _ = footer;
    let scale = read_f32(footer_off)? as f64;
    let oldmid = [
        read_f32(footer_off + 4)? as f64,
        read_f32(footer_off + 8)? as f64,
        read_f32(footer_off + 12)? as f64,
    ];
    if !scale.is_finite() || scale <= 0.0 || !oldmid.iter().all(|v| v.is_finite()) {
        return Err(CompatError::InvalidFormat {
            format: "PHI",
            line: 0,
            message: format!("Invalid DelPhi scale ({scale}) or oldmid ({oldmid:?})"),
        });
    }

    let step = 1.0 / scale;
    let half_span = ((n.saturating_sub(1)) as f64) * 0.5 * step;
    let origin = [
        oldmid[0] - half_span,
        oldmid[1] - half_span,
        oldmid[2] - half_span,
    ];
    let basis = [[step, 0.0, 0.0], [0.0, step, 0.0], [0.0, 0.0, step]];

    // DelPhi stores Fortran column-major: ix fastest, iy middle, iz slowest
    let mut data = vec![0.0f32; total_voxels];
    let mut sanitized_non_finite_count = 0usize;
    let mut p = 0usize;
    for iz in 0..n {
        for iy in 0..n {
            for ix in 0..n {
                let b = [
                    phi_payload[p],
                    phi_payload[p + 1],
                    phi_payload[p + 2],
                    phi_payload[p + 3],
                ];
                p += 4;
                let mut val = if is_little_endian {
                    f32::from_le_bytes(b)
                } else {
                    f32::from_be_bytes(b)
                };
                if !val.is_finite() {
                    sanitized_non_finite_count += 1;
                    val = 0.0;
                }
                data[(ix * n + iy) * n + iz] = val;
            }
        }
    }

    let label = format!(
        "{} {}",
        String::from_utf8_lossy(uplbl).trim(),
        String::from_utf8_lossy(midlbl).trim()
    )
    .trim()
    .to_string();
    let name = if label.is_empty() {
        "DelPhi PHI Electrostatic Potential".to_string()
    } else {
        label.clone()
    };

    let grid = VolumeGrid::new_with_unit(
        [n, n, n],
        origin,
        basis,
        data,
        VolumeLengthUnit::Angstrom,
        name,
    )?;

    Ok(PhiData {
        grid,
        variant: PhiVariant::DelphiFortran32,
        is_little_endian,
        label,
        sanitized_non_finite_count,
    })
}

/// 写出标准 DelPhi Fortran 32-bit 立方 PHI 二进制字节流（支持 Little/Big Endian）
pub fn write_delphi_phi(grid: &VolumeGrid, little_endian: bool) -> Result<Vec<u8>, CompatError> {
    let n = grid.dims[0];
    if grid.dims[1] != n || grid.dims[2] != n || n == 0 {
        return Err(CompatError::InvalidFormat {
            format: "PHI",
            line: 0,
            message: format!(
                "DelPhi PHI requires non-empty cubic N×N×N grid, got {:?}",
                grid.dims
            ),
        });
    }
    let step = grid.axis_vectors[0][0];
    if !step.is_finite() || step <= 0.0 {
        return Err(CompatError::InvalidFormat {
            format: "PHI",
            line: 0,
            message: format!("DelPhi PHI requires positive grid spacing, got {step}"),
        });
    }
    let scale = (1.0 / step) as f32;
    let half_span = ((n.saturating_sub(1)) as f64) * 0.5 * step;
    let oldmid = [
        (grid.origin[0] + half_span) as f32,
        (grid.origin[1] + half_span) as f32,
        (grid.origin[2] + half_span) as f32,
    ];

    let mut out = Vec::new();
    let push_rec = |buf: &mut Vec<u8>, payload: &[u8]| {
        let len = payload.len() as u32;
        let m = if little_endian {
            len.to_le_bytes()
        } else {
            len.to_be_bytes()
        };
        buf.extend_from_slice(&m);
        buf.extend_from_slice(payload);
        buf.extend_from_slice(&m);
    };

    let mut uplbl = [b' '; 20];
    uplbl[..14].copy_from_slice(b"MolNova DelPhi");
    push_rec(&mut out, &uplbl);

    let mut midlbl = [b' '; 70];
    midlbl[..16].copy_from_slice(b"ElectrostaticPHI");
    push_rec(&mut out, &midlbl);

    let mut phi_bytes = Vec::with_capacity(n * n * n * 4);
    for iz in 0..n {
        for iy in 0..n {
            for ix in 0..n {
                let v = grid.get(ix, iy, iz).unwrap_or(0.0);
                if little_endian {
                    phi_bytes.extend_from_slice(&v.to_le_bytes());
                } else {
                    phi_bytes.extend_from_slice(&v.to_be_bytes());
                }
            }
        }
    }
    push_rec(&mut out, &phi_bytes);

    let mut botlbl = [b' '; 16];
    botlbl[..11].copy_from_slice(b"end of phi ");
    push_rec(&mut out, &botlbl);

    let mut footer = Vec::with_capacity(16);
    for v in [scale, oldmid[0], oldmid[1], oldmid[2]] {
        if little_endian {
            footer.extend_from_slice(&v.to_le_bytes());
        } else {
            footer.extend_from_slice(&v.to_be_bytes());
        }
    }
    push_rec(&mut out, &footer);

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_record(out: &mut Vec<u8>, payload: &[u8], little_endian: bool) {
        let len = payload.len() as u32;
        let marker = if little_endian {
            len.to_le_bytes()
        } else {
            len.to_be_bytes()
        };
        out.extend_from_slice(&marker);
        out.extend_from_slice(payload);
        out.extend_from_slice(&marker);
    }

    fn variable_grid_phi_bytes(
        dims: [usize; 3],
        little_endian: bool,
        scale: f32,
        oldmid: [f32; 3],
    ) -> Vec<u8> {
        let mut out = Vec::new();
        push_record(&mut out, &[b' '; 20], little_endian);
        push_record(&mut out, &[b' '; 70], little_endian);
        let mut values = Vec::with_capacity(dims[0] * dims[1] * dims[2] * 4);
        for value in 0..dims[0] * dims[1] * dims[2] {
            let bytes = (value as f32).to_le_bytes();
            if little_endian {
                values.extend_from_slice(&bytes);
            } else {
                values.extend_from_slice(&(value as f32).to_be_bytes());
            }
        }
        push_record(&mut out, &values, little_endian);
        push_record(&mut out, &[b' '; 16], little_endian);
        let mut footer = Vec::with_capacity(16);
        for value in [scale, oldmid[0], oldmid[1], oldmid[2]] {
            if little_endian {
                footer.extend_from_slice(&value.to_le_bytes());
            } else {
                footer.extend_from_slice(&value.to_be_bytes());
            }
        }
        push_record(&mut out, &footer, little_endian);
        out
    }

    fn phi_payload_start() -> usize {
        (4 + 20 + 4) + (4 + 70 + 4) + 4
    }

    #[test]
    fn parses_65_cubed_delphi_grid_in_both_endiannesses() {
        let n = 65usize;
        let data = (0..n * n * n)
            .map(|index| (index as f32) * 0.001 - 17.0)
            .collect();
        let source = VolumeGrid::new(
            [n, n, n],
            [-16.0, -15.0, -14.0],
            [[0.5, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, 0.5]],
            data,
            "65 cubed DelPhi",
        )
        .expect("65 cubed source grid must be valid");

        for &little_endian in &[true, false] {
            let bytes = write_delphi_phi(&source, little_endian).expect("write PHI");
            let parsed = parse_phi(&bytes).expect("parse PHI");
            assert_eq!(parsed.variant, PhiVariant::DelphiFortran32);
            assert_eq!(parsed.is_little_endian, little_endian);
            assert_eq!(parsed.grid.dims, [n, n, n]);
            assert_eq!(parsed.sanitized_non_finite_count, 0);
            for &(ix, iy, iz) in &[(0, 0, 0), (1, 2, 3), (32, 31, 30), (64, 64, 64)] {
                assert_eq!(parsed.grid.get(ix, iy, iz), source.get(ix, iy, iz));
            }
        }
    }

    #[test]
    fn converts_scale_origin_and_center_coordinates() {
        let source = VolumeGrid::new(
            [3, 3, 3],
            [-2.0, -1.0, 4.0],
            [[0.5, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, 0.5]],
            vec![0.0; 27],
            "coordinate conversion",
        )
        .expect("source grid must be valid");
        let parsed = parse_phi(&write_delphi_phi(&source, true).expect("write PHI"))
            .expect("parse PHI");

        assert_eq!(parsed.grid.origin, source.origin);
        assert_eq!(parsed.grid.axis_vectors, source.axis_vectors);
        assert_eq!(parsed.grid.voxel_coord(1, 1, 1), [-1.5, -0.5, 4.5]);
        assert_eq!(parsed.grid.voxel_coord(2, 2, 2), [-1.0, 0.0, 5.0]);
    }

    #[test]
    fn sanitizes_non_finite_voxels_and_counts_them() {
        let source = VolumeGrid::new(
            [2, 2, 2],
            [0.0; 3],
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            vec![1.0; 8],
            "non-finite values",
        )
        .expect("source grid must be valid");
        let mut bytes = write_delphi_phi(&source, true).expect("write PHI");
        let payload = phi_payload_start();
        bytes[payload..payload + 4].copy_from_slice(&f32::NAN.to_le_bytes());
        bytes[payload + 4..payload + 8].copy_from_slice(&f32::INFINITY.to_le_bytes());

        let parsed = parse_phi(&bytes).expect("non-finite voxels should be sanitized");
        assert_eq!(parsed.sanitized_non_finite_count, 2);
        assert_eq!(parsed.grid.get(0, 0, 0), Some(0.0));
        assert_eq!(parsed.grid.get(1, 0, 0), Some(0.0));
        assert!(parsed.grid.data.iter().all(|value| value.is_finite()));
    }

    #[test]
    fn rejects_uhbd_grasp_and_variable_grid_variants() {
        let uhbd = vec![0x55u8; 256];
        assert!(matches!(
            parse_phi(&uhbd),
            Err(CompatError::UnsupportedFormat(_))
        ));

        let mut grasp = vec![0u8; 256];
        grasp[..8].copy_from_slice(&20u64.to_le_bytes());
        assert!(parse_phi(&grasp).is_err());

        let variable = variable_grid_phi_bytes([2, 3, 4], true, 2.0, [0.0; 3]);
        let error = parse_phi(&variable).expect_err("non-cubic grids must be rejected");
        assert!(matches!(error, CompatError::UnsupportedFormat(message) if message.contains("non-cubic")));
    }

    #[test]
    fn rejects_truncated_and_invalid_fortran_records() {
        let source = VolumeGrid::new(
            [2, 2, 2],
            [0.0; 3],
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            vec![0.0; 8],
            "record guards",
        )
        .expect("source grid must be valid");
        let bytes = write_delphi_phi(&source, true).expect("write PHI");
        assert!(matches!(
            parse_phi(&bytes[..bytes.len() - 3]),
            Err(CompatError::TruncatedData { .. })
        ));

        let mut mismatched_footer = bytes.clone();
        let footer_marker = mismatched_footer.len() - 20;
        mismatched_footer[footer_marker + 16..footer_marker + 20]
            .copy_from_slice(&12u32.to_le_bytes());
        assert!(matches!(
            parse_phi(&mismatched_footer),
            Err(CompatError::InvalidFormat { .. })
        ));

        let mut invalid_record_length = bytes;
        invalid_record_length[..4].copy_from_slice(&24u32.to_le_bytes());
        assert!(matches!(
            parse_phi(&invalid_record_length),
            Err(CompatError::UnsupportedFormat(_))
        ));
    }

    #[test]
    fn rejects_oversized_grid_before_constructing_volume() {
        let voxel_count = MAX_SAFE_VOXEL_COUNT + 1;
        let mut bytes = Vec::with_capacity(110 + voxel_count * 4 + 4 + 4 + 16 + 8);
        push_record(&mut bytes, &[b' '; 20], true);
        push_record(&mut bytes, &[b' '; 70], true);
        bytes.extend_from_slice(&((voxel_count * 4) as u32).to_le_bytes());
        bytes.resize(bytes.len() + voxel_count * 4, 0);
        bytes.extend_from_slice(&((voxel_count * 4) as u32).to_le_bytes());
        push_record(&mut bytes, &[b' '; 16], true);
        let mut footer = Vec::with_capacity(16);
        for value in [1.0f32, 0.0, 0.0, 0.0] {
            footer.extend_from_slice(&value.to_le_bytes());
        }
        push_record(&mut bytes, &footer, true);

        assert!(matches!(
            parse_phi(&bytes),
            Err(CompatError::SecurityLimitExceeded(message)) if message.contains("voxel count")
        ));
    }
}
