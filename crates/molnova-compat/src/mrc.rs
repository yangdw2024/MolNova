//! CCP4 / MRC / MAP Cryo-EM and Electron Density Binary Map Parser and Exporter (F7-03)
//!
//! Handles 1024-byte CCP4/MRC headers, machine stamp endianness detection,
//! symmetry tables, modes 0/1/2, and cell grid axis mapping.

use crate::error::CompatError;
use molnova_core::volume::{MAX_SAFE_VOXEL_COUNT, VolumeGrid};

const MRC_HEADER_SIZE: usize = 1024;

/// Parse CCP4 / MRC / MAP format from raw binary bytes
pub fn parse_mrc(bytes: &[u8]) -> Result<VolumeGrid, CompatError> {
    if bytes.len() < MRC_HEADER_SIZE {
        return Err(CompatError::TruncatedData {
            format: "MRC",
            expected: format!("At least {} header bytes", MRC_HEADER_SIZE),
            found: format!("{} bytes", bytes.len()),
        });
    }

    // Determine endianness: check machine stamp at byte 212 or mode range
    let raw_mode_le = i32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let is_little_endian = if bytes[212] == 0x44 && bytes[213] == 0x44 {
        true
    } else if bytes[212] == 0x11 && bytes[213] == 0x11 {
        false
    } else {
        // Fallback: check if raw_mode_le is in valid mode set (0, 1, 2)
        matches!(raw_mode_le, 0..=4)
    };

    let read_i32 = |offset: usize| -> i32 {
        let b: [u8; 4] = bytes[offset..offset + 4].try_into().unwrap();
        if is_little_endian {
            i32::from_le_bytes(b)
        } else {
            i32::from_be_bytes(b)
        }
    };

    let read_f32 = |offset: usize| -> f32 {
        let b: [u8; 4] = bytes[offset..offset + 4].try_into().unwrap();
        if is_little_endian {
            f32::from_le_bytes(b)
        } else {
            f32::from_be_bytes(b)
        }
    };

    let nx = read_i32(0);
    let ny = read_i32(4);
    let nz = read_i32(8);
    let mode = read_i32(12);

    if nx <= 0 || ny <= 0 || nz <= 0 {
        return Err(CompatError::InvalidFormat {
            format: "MRC",
            line: 0,
            message: format!("Invalid non-positive dimensions: [{}, {}, {}]", nx, ny, nz),
        });
    }

    if !(0..=2).contains(&mode) {
        return Err(CompatError::UnsupportedFormat(format!(
            "Unsupported MRC mode {}. Only mode 0 (int8), mode 1 (int16), mode 2 (float32) supported",
            mode
        )));
    }

    let nxstart = read_i32(16);
    let nystart = read_i32(20);
    let nzstart = read_i32(24);

    let mx = read_i32(28);
    let my = read_i32(32);
    let mz = read_i32(36);

    let xlen = read_f32(40) as f64;
    let ylen = read_f32(44) as f64;
    let zlen = read_f32(48) as f64;

    let nsymbt = read_i32(92) as usize;

    let total_voxels = (nx as usize)
        .checked_mul(ny as usize)
        .and_then(|xy| xy.checked_mul(nz as usize))
        .ok_or_else(|| CompatError::SecurityLimitExceeded("MRC dimensions overflow".to_string()))?;

    if total_voxels > MAX_SAFE_VOXEL_COUNT {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "Total voxels {} exceeds safe limit {}",
            total_voxels, MAX_SAFE_VOXEL_COUNT
        )));
    }

    let data_offset = MRC_HEADER_SIZE + nsymbt;
    let bytes_per_elem = match mode {
        0 => 1,
        1 => 2,
        2 => 4,
        _ => unreachable!(),
    };

    let required_bytes = data_offset + total_voxels * bytes_per_elem;
    if bytes.len() < required_bytes {
        return Err(CompatError::TruncatedData {
            format: "MRC",
            expected: format!("{} bytes for data payload", required_bytes),
            found: format!("{} bytes", bytes.len()),
        });
    }

    let mut data = Vec::with_capacity(total_voxels);
    let mut cur = data_offset;

    for _ in 0..total_voxels {
        let val = match mode {
            0 => {
                let v = bytes[cur] as i8 as f32;
                cur += 1;
                v
            }
            1 => {
                let b = [bytes[cur], bytes[cur + 1]];
                let raw = if is_little_endian {
                    i16::from_le_bytes(b)
                } else {
                    i16::from_be_bytes(b)
                };
                cur += 2;
                raw as f32
            }
            2 => {
                let b = [bytes[cur], bytes[cur + 1], bytes[cur + 2], bytes[cur + 3]];
                let raw = if is_little_endian {
                    f32::from_le_bytes(b)
                } else {
                    f32::from_be_bytes(b)
                };
                cur += 4;
                raw
            }
            _ => unreachable!(),
        };
        data.push(val);
    }

    // Grid spacing
    let dx = if mx > 0 && xlen > 0.0 {
        xlen / (mx as f64)
    } else {
        1.0
    };
    let dy = if my > 0 && ylen > 0.0 {
        ylen / (my as f64)
    } else {
        1.0
    };
    let dz = if mz > 0 && zlen > 0.0 {
        zlen / (mz as f64)
    } else {
        1.0
    };

    let origin = [
        (nxstart as f64) * dx,
        (nystart as f64) * dy,
        (nzstart as f64) * dz,
    ];

    let axis_vectors = [[dx, 0.0, 0.0], [0.0, dy, 0.0], [0.0, 0.0, dz]];

    let dims = [nx as usize, ny as usize, nz as usize];
    let grid = VolumeGrid::new(dims, origin, axis_vectors, data, "MRC Cryo-EM Density Map")?;
    Ok(grid)
}

/// Write VolumeGrid to standard CCP4 / MRC mode 2 (float32) binary bytes
pub fn write_mrc(grid: &VolumeGrid) -> Vec<u8> {
    let mut bytes = vec![0u8; MRC_HEADER_SIZE];

    let nx = grid.dims[0] as i32;
    let ny = grid.dims[1] as i32;
    let nz = grid.dims[2] as i32;
    let mode = 2i32; // 32-bit float

    bytes[0..4].copy_from_slice(&nx.to_le_bytes());
    bytes[4..8].copy_from_slice(&ny.to_le_bytes());
    bytes[8..12].copy_from_slice(&nz.to_le_bytes());
    bytes[12..16].copy_from_slice(&mode.to_le_bytes());

    // nxstart, nystart, nzstart
    let dx = grid.axis_vectors[0][0];
    let dy = grid.axis_vectors[1][1];
    let dz = grid.axis_vectors[2][2];

    let nxstart = if dx.abs() > 1e-6 {
        (grid.origin[0] / dx).round() as i32
    } else {
        0
    };
    let nystart = if dy.abs() > 1e-6 {
        (grid.origin[1] / dy).round() as i32
    } else {
        0
    };
    let nzstart = if dz.abs() > 1e-6 {
        (grid.origin[2] / dz).round() as i32
    } else {
        0
    };

    bytes[16..20].copy_from_slice(&nxstart.to_le_bytes());
    bytes[20..24].copy_from_slice(&nystart.to_le_bytes());
    bytes[24..28].copy_from_slice(&nzstart.to_le_bytes());

    // mx, my, mz
    bytes[28..32].copy_from_slice(&nx.to_le_bytes());
    bytes[32..36].copy_from_slice(&ny.to_le_bytes());
    bytes[36..40].copy_from_slice(&nz.to_le_bytes());

    // cell dimensions
    let xlen = (nx as f64 * dx) as f32;
    let ylen = (ny as f64 * dy) as f32;
    let zlen = (nz as f64 * dz) as f32;

    bytes[40..44].copy_from_slice(&xlen.to_le_bytes());
    bytes[44..48].copy_from_slice(&ylen.to_le_bytes());
    bytes[48..52].copy_from_slice(&zlen.to_le_bytes());

    // angles: 90, 90, 90
    let angle = 90.0f32;
    bytes[52..56].copy_from_slice(&angle.to_le_bytes());
    bytes[56..60].copy_from_slice(&angle.to_le_bytes());
    bytes[60..64].copy_from_slice(&angle.to_le_bytes());

    // mapc=1, mapr=2, maps=3
    bytes[64..68].copy_from_slice(&1i32.to_le_bytes());
    bytes[68..72].copy_from_slice(&2i32.to_le_bytes());
    bytes[72..76].copy_from_slice(&3i32.to_le_bytes());

    // dmin, dmax, dmean
    bytes[76..80].copy_from_slice(&grid.min_value.to_le_bytes());
    bytes[80..84].copy_from_slice(&grid.max_value.to_le_bytes());
    bytes[84..88].copy_from_slice(&grid.mean_value.to_le_bytes());

    // "MAP " signature at word 52 (bytes 208..212)
    bytes[208..212].copy_from_slice(b"MAP ");

    // Machine stamp: 0x44 0x44 0x00 0x00 (little endian)
    bytes[212..216].copy_from_slice(&[0x44, 0x44, 0x00, 0x00]);

    // Data payload
    for &val in &grid.data {
        bytes.extend_from_slice(&val.to_le_bytes());
    }

    bytes
}
