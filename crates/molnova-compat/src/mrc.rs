//! CCP4 / MRC / MAP Cryo-EM and Electron Density Binary Map Parser and Exporter (F7-03 / P6-08)
//!
//! 完整支持 CCP4/MRC/MAP 二进制密度图：
//! - 1024 字节头与 Little-Endian / Big-Endian 自动端序探测（machine stamp + mode 回退）
//! - 完整支持 `MAPC / MAPR / MAPS` 任意三维轴置换（如 `(1,2,3)`, `(3,1,2)`, `(2,3,1)`），统一重排为规范 `(X, Y, Z)` 布局
//! - 支持 Mode 0 (i8), Mode 1 (i16), Mode 2 (f32), Mode 6 (u16)，拒绝未知 Mode
//! - 对 NaN / ±Inf 等异常浮点值安全清洗并记录计数，绝不崩溃或污染统计量

use crate::error::CompatError;
use molnova_core::volume::{MAX_SAFE_VOXEL_COUNT, VolumeGrid, VolumeLengthUnit};

const MRC_HEADER_SIZE: usize = 1024;

/// MRC 详细解析报告（附带端序、轴映射与清洗后的非有限值计数）
#[derive(Debug, Clone)]
pub struct MrcData {
    pub grid: VolumeGrid,
    pub is_little_endian: bool,
    pub mode: i32,
    pub map_axes: [i32; 3],
    pub sanitized_non_finite_count: usize,
}

/// 解析 CCP4 / MRC / MAP 二进制字节流，返回规范 `VolumeGrid`（兼容 F7-03 契约）
pub fn parse_mrc(bytes: &[u8]) -> Result<VolumeGrid, CompatError> {
    parse_mrc_detailed(bytes).map(|d| d.grid)
}

/// 解析 CCP4 / MRC / MAP 并返回完整元数据（含端序、轴置换与非有限值清洗报告）
pub fn parse_mrc_detailed(bytes: &[u8]) -> Result<MrcData, CompatError> {
    if bytes.len() < MRC_HEADER_SIZE {
        return Err(CompatError::TruncatedData {
            format: "MRC",
            expected: format!("At least {MRC_HEADER_SIZE} header bytes"),
            found: format!("{} bytes", bytes.len()),
        });
    }

    let map_sig = &bytes[208..212];
    if map_sig != b"MAP " && map_sig != [0, 0, 0, 0] {
        return Err(CompatError::InvalidFormat {
            format: "MRC",
            line: 0,
            message: format!("Invalid MRC/CCP4 MAP signature bytes: {map_sig:?}"),
        });
    }

    // 1. 端序探测：优先 machine stamp (bytes 212..216)，回退校验 mode 字段
    let raw_mode_le = i32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let raw_mode_be = i32::from_be_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    let is_little_endian = if bytes[212] == 0x44 && (bytes[213] == 0x44 || bytes[213] == 0x41) {
        true
    } else if bytes[212] == 0x11 && bytes[213] == 0x11 {
        false
    } else if matches!(raw_mode_le, 0..=6) && !matches!(raw_mode_be, 0..=6) {
        true
    } else if matches!(raw_mode_be, 0..=6) && !matches!(raw_mode_le, 0..=6) {
        false
    } else {
        matches!(raw_mode_le, 0..=6)
    };

    let read_i32 = |offset: usize| -> i32 {
        let b = [
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ];
        if is_little_endian {
            i32::from_le_bytes(b)
        } else {
            i32::from_be_bytes(b)
        }
    };
    let read_f32 = |offset: usize| -> f32 {
        let b = [
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ];
        if is_little_endian {
            f32::from_le_bytes(b)
        } else {
            f32::from_be_bytes(b)
        }
    };

    let nc = read_i32(0);
    let nr = read_i32(4);
    let ns = read_i32(8);
    let mode = read_i32(12);

    if nc <= 0 || nr <= 0 || ns <= 0 {
        return Err(CompatError::InvalidFormat {
            format: "MRC",
            line: 0,
            message: format!("Invalid non-positive MRC dimensions: [{nc}, {nr}, {ns}]"),
        });
    }

    if !matches!(mode, 0 | 1 | 2 | 6) {
        return Err(CompatError::UnsupportedFormat(format!(
            "Unsupported MRC mode {mode}. Supported modes: 0 (int8), 1 (int16), 2 (float32), 6 (uint16)"
        )));
    }

    let ncstart = read_i32(16);
    let nrstart = read_i32(20);
    let nsstart = read_i32(24);

    let mx = read_i32(28);
    let my = read_i32(32);
    let mz = read_i32(36);

    let xlen = read_f32(40) as f64;
    let ylen = read_f32(44) as f64;
    let zlen = read_f32(48) as f64;

    let raw_mapc = read_i32(64);
    let raw_mapr = read_i32(68);
    let raw_maps = read_i32(72);
    let (mapc, mapr, maps) = if raw_mapc == 0 && raw_mapr == 0 && raw_maps == 0 {
        (1, 2, 3)
    } else {
        (raw_mapc, raw_mapr, raw_maps)
    };
    let mut axis_seen = [false; 3];
    for &ax in &[mapc, mapr, maps] {
        if !(1..=3).contains(&ax) || axis_seen[(ax - 1) as usize] {
            return Err(CompatError::InvalidFormat {
                format: "MRC",
                line: 0,
                message: format!(
                    "Invalid MRC axis permutation MAPC={mapc}, MAPR={mapr}, MAPS={maps} (must be a permutation of 1, 2, 3)"
                ),
            });
        }
        axis_seen[(ax - 1) as usize] = true;
    }

    let raw_nsymbt = read_i32(92);
    if raw_nsymbt < 0 {
        return Err(CompatError::InvalidFormat {
            format: "MRC",
            line: 0,
            message: format!("Negative MRC extended header size nsymbt={raw_nsymbt}"),
        });
    }
    let nsymbt = raw_nsymbt as usize;

    let orig_x = read_f32(196) as f64;
    let orig_y = read_f32(200) as f64;
    let orig_z = read_f32(204) as f64;

    let nc_u = nc as usize;
    let nr_u = nr as usize;
    let ns_u = ns as usize;
    let total_voxels = nc_u
        .checked_mul(nr_u)
        .and_then(|xy| xy.checked_mul(ns_u))
        .ok_or_else(|| CompatError::SecurityLimitExceeded("MRC dimensions overflow".to_string()))?;

    if total_voxels > MAX_SAFE_VOXEL_COUNT {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "Total voxels {total_voxels} exceeds safe limit {MAX_SAFE_VOXEL_COUNT}"
        )));
    }

    let data_offset = MRC_HEADER_SIZE
        .checked_add(nsymbt)
        .ok_or_else(|| CompatError::SecurityLimitExceeded("MRC header offset overflow".into()))?;
    let bytes_per_elem = match mode {
        0 => 1usize,
        1 | 6 => 2usize,
        2 => 4usize,
        _ => unreachable!(),
    };
    let payload_bytes = total_voxels
        .checked_mul(bytes_per_elem)
        .ok_or_else(|| CompatError::SecurityLimitExceeded("MRC payload size overflow".into()))?;
    let required_bytes = data_offset
        .checked_add(payload_bytes)
        .ok_or_else(|| CompatError::SecurityLimitExceeded("MRC file size overflow".into()))?;

    if bytes.len() < required_bytes {
        return Err(CompatError::TruncatedData {
            format: "MRC",
            expected: format!("{required_bytes} bytes for data payload"),
            found: format!("{} bytes", bytes.len()),
        });
    }

    // 2. 确定重排后的规范 (X, Y, Z) 维度与起点
    let mut dims_xyz = [0usize; 3];
    let mut start_xyz = [0i32; 3];
    dims_xyz[(mapc - 1) as usize] = nc_u;
    dims_xyz[(mapr - 1) as usize] = nr_u;
    dims_xyz[(maps - 1) as usize] = ns_u;
    start_xyz[(mapc - 1) as usize] = ncstart;
    start_xyz[(mapr - 1) as usize] = nrstart;
    start_xyz[(maps - 1) as usize] = nsstart;

    let [nx, ny, nz] = dims_xyz;
    let mut data = vec![0.0f32; total_voxels];
    let mut cur = data_offset;
    let mut sanitized_non_finite_count = 0usize;

    // 文件存储顺序：col (mapc) 最快，row (mapr) 次之，sec (maps) 最慢
    let mut xyz = [0usize; 3];
    for is in 0..ns_u {
        xyz[(maps - 1) as usize] = is;
        for ir in 0..nr_u {
            xyz[(mapr - 1) as usize] = ir;
            for ic in 0..nc_u {
                xyz[(mapc - 1) as usize] = ic;
                let mut val = match mode {
                    0 => {
                        let v = bytes[cur] as i8 as f32;
                        cur += 1;
                        v
                    }
                    1 => {
                        let b = [bytes[cur], bytes[cur + 1]];
                        cur += 2;
                        let raw = if is_little_endian {
                            i16::from_le_bytes(b)
                        } else {
                            i16::from_be_bytes(b)
                        };
                        raw as f32
                    }
                    6 => {
                        let b = [bytes[cur], bytes[cur + 1]];
                        cur += 2;
                        let raw = if is_little_endian {
                            u16::from_le_bytes(b)
                        } else {
                            u16::from_be_bytes(b)
                        };
                        raw as f32
                    }
                    2 => {
                        let b = [bytes[cur], bytes[cur + 1], bytes[cur + 2], bytes[cur + 3]];
                        cur += 4;
                        if is_little_endian {
                            f32::from_le_bytes(b)
                        } else {
                            f32::from_be_bytes(b)
                        }
                    }
                    _ => unreachable!(),
                };
                if !val.is_finite() {
                    sanitized_non_finite_count += 1;
                    val = 0.0;
                }
                let out_idx = (xyz[0] * ny + xyz[1]) * nz + xyz[2];
                data[out_idx] = val;
            }
        }
    }

    let dx = if mx > 0 && xlen.is_finite() && xlen > 0.0 {
        xlen / (mx as f64)
    } else {
        1.0
    };
    let dy = if my > 0 && ylen.is_finite() && ylen > 0.0 {
        ylen / (my as f64)
    } else {
        1.0
    };
    let dz = if mz > 0 && zlen.is_finite() && zlen > 0.0 {
        zlen / (mz as f64)
    } else {
        1.0
    };

    let has_explicit_origin = orig_x.is_finite()
        && orig_y.is_finite()
        && orig_z.is_finite()
        && (orig_x != 0.0 || orig_y != 0.0 || orig_z != 0.0);
    let origin = if has_explicit_origin {
        [orig_x, orig_y, orig_z]
    } else {
        [
            (start_xyz[0] as f64) * dx,
            (start_xyz[1] as f64) * dy,
            (start_xyz[2] as f64) * dz,
        ]
    };

    let axis_vectors = [[dx, 0.0, 0.0], [0.0, dy, 0.0], [0.0, 0.0, dz]];
    let grid = VolumeGrid::new_with_unit(
        [nx, ny, nz],
        origin,
        axis_vectors,
        data,
        VolumeLengthUnit::Angstrom,
        "MRC Cryo-EM Density Map",
    )?;

    Ok(MrcData {
        grid,
        is_little_endian,
        mode,
        map_axes: [mapc, mapr, maps],
        sanitized_non_finite_count,
    })
}

/// Write VolumeGrid to standard CCP4 / MRC mode 2 (float32, Little-Endian, MAPC/R/S=1/2/3)
pub fn write_mrc(grid: &VolumeGrid) -> Vec<u8> {
    write_mrc_with_options(grid, true, [1, 2, 3])
}

/// Write VolumeGrid to CCP4 / MRC mode 2 with configurable endianness and axis permutation `[mapc, mapr, maps]`
pub fn write_mrc_with_options(
    grid: &VolumeGrid,
    little_endian: bool,
    map_axes: [i32; 3],
) -> Vec<u8> {
    let mut bytes = vec![0u8; MRC_HEADER_SIZE];
    let put_i32 = |buf: &mut [u8], off: usize, v: i32| {
        let b = if little_endian {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        };
        buf[off..off + 4].copy_from_slice(&b);
    };
    let put_f32 = |buf: &mut [u8], off: usize, v: f32| {
        let b = if little_endian {
            v.to_le_bytes()
        } else {
            v.to_be_bytes()
        };
        buf[off..off + 4].copy_from_slice(&b);
    };

    let [mapc, mapr, maps] = map_axes;
    let nc = grid.dims[(mapc - 1) as usize] as i32;
    let nr = grid.dims[(mapr - 1) as usize] as i32;
    let ns = grid.dims[(maps - 1) as usize] as i32;

    put_i32(&mut bytes, 0, nc);
    put_i32(&mut bytes, 4, nr);
    put_i32(&mut bytes, 8, ns);
    put_i32(&mut bytes, 12, 2); // mode 2: float32

    let dx = grid.axis_vectors[0][0];
    let dy = grid.axis_vectors[1][1];
    let dz = grid.axis_vectors[2][2];

    let start_xyz = [
        if dx.abs() > 1e-6 {
            (grid.origin[0] / dx).round() as i32
        } else {
            0
        },
        if dy.abs() > 1e-6 {
            (grid.origin[1] / dy).round() as i32
        } else {
            0
        },
        if dz.abs() > 1e-6 {
            (grid.origin[2] / dz).round() as i32
        } else {
            0
        },
    ];
    put_i32(&mut bytes, 16, start_xyz[(mapc - 1) as usize]);
    put_i32(&mut bytes, 20, start_xyz[(mapr - 1) as usize]);
    put_i32(&mut bytes, 24, start_xyz[(maps - 1) as usize]);

    put_i32(&mut bytes, 28, grid.dims[0] as i32);
    put_i32(&mut bytes, 32, grid.dims[1] as i32);
    put_i32(&mut bytes, 36, grid.dims[2] as i32);

    put_f32(&mut bytes, 40, (grid.dims[0] as f64 * dx) as f32);
    put_f32(&mut bytes, 44, (grid.dims[1] as f64 * dy) as f32);
    put_f32(&mut bytes, 48, (grid.dims[2] as f64 * dz) as f32);

    put_f32(&mut bytes, 52, 90.0);
    put_f32(&mut bytes, 56, 90.0);
    put_f32(&mut bytes, 60, 90.0);

    put_i32(&mut bytes, 64, mapc);
    put_i32(&mut bytes, 68, mapr);
    put_i32(&mut bytes, 72, maps);

    put_f32(&mut bytes, 76, grid.min_value);
    put_f32(&mut bytes, 80, grid.max_value);
    put_f32(&mut bytes, 84, grid.mean_value);

    // Explicit origin (words 49..51)
    put_f32(&mut bytes, 196, grid.origin[0] as f32);
    put_f32(&mut bytes, 200, grid.origin[1] as f32);
    put_f32(&mut bytes, 204, grid.origin[2] as f32);

    bytes[208..212].copy_from_slice(b"MAP ");
    if little_endian {
        bytes[212..216].copy_from_slice(&[0x44, 0x44, 0x00, 0x00]);
    } else {
        bytes[212..216].copy_from_slice(&[0x11, 0x11, 0x00, 0x00]);
    }

    // Standard CCP4 Fortran order: col (mapc) fastest, row (mapr) middle, sec (maps) slowest
    let mut xyz = [0usize; 3];
    for is in 0..(ns as usize) {
        xyz[(maps - 1) as usize] = is;
        for ir in 0..(nr as usize) {
            xyz[(mapr - 1) as usize] = ir;
            for ic in 0..(nc as usize) {
                xyz[(mapc - 1) as usize] = ic;
                let v = grid.get(xyz[0], xyz[1], xyz[2]).unwrap_or(0.0);
                if little_endian {
                    bytes.extend_from_slice(&v.to_le_bytes());
                } else {
                    bytes.extend_from_slice(&v.to_be_bytes());
                }
            }
        }
    }

    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_i32(bytes: &mut [u8], offset: usize, value: i32, little_endian: bool) {
        let encoded = if little_endian {
            value.to_le_bytes()
        } else {
            value.to_be_bytes()
        };
        bytes[offset..offset + 4].copy_from_slice(&encoded);
    }

    fn put_f32(bytes: &mut [u8], offset: usize, value: f32, little_endian: bool) {
        let encoded = if little_endian {
            value.to_le_bytes()
        } else {
            value.to_be_bytes()
        };
        bytes[offset..offset + 4].copy_from_slice(&encoded);
    }

    #[allow(clippy::too_many_arguments)]
    fn fixture(
        little_endian: bool,
        file_dims: [i32; 3],
        mode: i32,
        map_axes: [i32; 3],
        starts: [i32; 3],
        cell_lengths: [f32; 3],
        origin: [f32; 3],
        payload: &[u8],
    ) -> Vec<u8> {
        let mut bytes = vec![0u8; MRC_HEADER_SIZE];
        for (offset, value) in file_dims.into_iter().enumerate() {
            put_i32(&mut bytes, offset * 4, value, little_endian);
        }
        put_i32(&mut bytes, 12, mode, little_endian);
        for (offset, value) in starts.into_iter().enumerate() {
            put_i32(&mut bytes, 16 + offset * 4, value, little_endian);
        }
        for (offset, value) in file_dims.into_iter().enumerate() {
            put_i32(&mut bytes, 28 + offset * 4, value, little_endian);
        }
        for (offset, value) in cell_lengths.into_iter().enumerate() {
            put_f32(&mut bytes, 40 + offset * 4, value, little_endian);
        }
        for (offset, value) in map_axes.into_iter().enumerate() {
            put_i32(&mut bytes, 64 + offset * 4, value, little_endian);
        }
        for (offset, value) in origin.into_iter().enumerate() {
            put_f32(&mut bytes, 196 + offset * 4, value, little_endian);
        }
        bytes[208..212].copy_from_slice(b"MAP ");
        if little_endian {
            bytes[212..216].copy_from_slice(&[0x44, 0x44, 0x00, 0x00]);
        } else {
            bytes[212..216].copy_from_slice(&[0x11, 0x11, 0x00, 0x00]);
        }
        bytes.extend_from_slice(payload);
        bytes
    }

    fn mode_payload(mode: i32, little_endian: bool) -> Vec<u8> {
        match mode {
            0 => vec![0xfa],
            1 => {
                let value = -1234i16;
                if little_endian {
                    value.to_le_bytes().to_vec()
                } else {
                    value.to_be_bytes().to_vec()
                }
            }
            2 => {
                let value = 12.5f32;
                if little_endian {
                    value.to_le_bytes().to_vec()
                } else {
                    value.to_be_bytes().to_vec()
                }
            }
            6 => {
                let value = 54321u16;
                if little_endian {
                    value.to_le_bytes().to_vec()
                } else {
                    value.to_be_bytes().to_vec()
                }
            }
            _ => unreachable!(),
        }
    }

    #[test]
    fn parses_supported_modes_and_signedness() {
        for mode in [0, 1, 2, 6] {
            let bytes = fixture(
                true,
                [1, 1, 1],
                mode,
                [1, 2, 3],
                [0, 0, 0],
                [2.0, 3.0, 4.0],
                [0.0, 0.0, 0.0],
                &mode_payload(mode, true),
            );
            let parsed = parse_mrc_detailed(&bytes).expect("supported mode must parse");
            let expected = match mode {
                0 => -6.0,
                1 => -1234.0,
                2 => 12.5,
                6 => 54321.0,
                _ => unreachable!(),
            };
            assert_eq!(parsed.mode, mode);
            assert_eq!(parsed.grid.data, vec![expected]);
        }
    }

    #[test]
    fn detects_little_and_big_endian_headers_and_payloads() {
        for little_endian in [true, false] {
            let bytes = fixture(
                little_endian,
                [1, 1, 1],
                2,
                [1, 2, 3],
                [0, 0, 0],
                [2.0, 3.0, 4.0],
                [0.0, 0.0, 0.0],
                &mode_payload(2, little_endian),
            );
            let parsed = parse_mrc_detailed(&bytes).expect("valid endian fixture must parse");
            assert_eq!(parsed.is_little_endian, little_endian);
            assert_eq!(parsed.grid.data, vec![12.5]);
        }
    }

    #[test]
    fn permutes_axes_and_converts_origin_and_cell_spacing() {
        let grid = VolumeGrid::new_with_unit(
            [2, 3, 1],
            [10.0, 20.0, 30.0],
            [[1.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 3.0]],
            vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
            VolumeLengthUnit::Angstrom,
            "axis fixture",
        )
        .expect("fixture grid must construct");
        let bytes = write_mrc_with_options(&grid, true, [3, 1, 2]);
        let parsed = parse_mrc_detailed(&bytes).expect("permuted MRC must parse");

        assert_eq!(parsed.map_axes, [3, 1, 2]);
        assert_eq!(parsed.grid.dims, [2, 3, 1]);
        assert_eq!(parsed.grid.data, grid.data);
        assert_eq!(parsed.grid.origin, grid.origin);
        assert_eq!(parsed.grid.axis_vectors, grid.axis_vectors);
    }

    #[test]
    fn rejects_truncated_header_and_payload() {
        assert!(matches!(
            parse_mrc(&[0u8; MRC_HEADER_SIZE - 1]),
            Err(CompatError::TruncatedData { .. })
        ));
        let bytes = fixture(
            true,
            [2, 1, 1],
            2,
            [1, 2, 3],
            [0, 0, 0],
            [1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0],
            &12.5f32.to_le_bytes(),
        );
        assert!(matches!(parse_mrc(&bytes), Err(CompatError::TruncatedData { .. })));
    }

    #[test]
    fn rejects_unsupported_mode_and_invalid_axis_permutation() {
        let unsupported = fixture(
            true,
            [1, 1, 1],
            3,
            [1, 2, 3],
            [0, 0, 0],
            [1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0],
            &[],
        );
        assert!(matches!(
            parse_mrc(&unsupported),
            Err(CompatError::UnsupportedFormat(_))
        ));

        let invalid_axes = fixture(
            true,
            [1, 1, 1],
            2,
            [1, 1, 3],
            [0, 0, 0],
            [1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0],
            &[],
        );
        assert!(matches!(
            parse_mrc(&invalid_axes),
            Err(CompatError::InvalidFormat { .. })
        ));
    }

    #[test]
    fn rejects_oversized_grid_before_allocating_payload() {
        let oversized = fixture(
            true,
            [(MAX_SAFE_VOXEL_COUNT + 1) as i32, 1, 1],
            2,
            [1, 2, 3],
            [0, 0, 0],
            [1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0],
            &[],
        );
        assert!(matches!(
            parse_mrc(&oversized),
            Err(CompatError::SecurityLimitExceeded(_))
        ));
    }

    #[test]
    fn invalid_signature_is_rejected() {
        let mut bytes = fixture(
            true,
            [1, 1, 1],
            2,
            [1, 2, 3],
            [0, 0, 0],
            [1.0, 1.0, 1.0],
            [0.0, 0.0, 0.0],
            &0.0f32.to_le_bytes(),
        );
        bytes[208..212].copy_from_slice(b"NOPE");
        assert!(matches!(
            parse_mrc(&bytes),
            Err(CompatError::InvalidFormat { .. })
        ));
    }
}
