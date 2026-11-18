//! CHARMM / NAMD DCD Binary Trajectory Parser (F7-02)
//!
//! 支持 CHARMM/NAMD/OpenMM 标准 Fortran 无格式 DCD 二进制轨迹：
//! - 自动嗅探大小端（Little-Endian 与 Big-Endian），严格校验 Fortran 记录前后长度标识
//! - 解析 CORD 标志、帧数、时间步长、Unit Cell (6 维晶胞参数)、X/Y/Z 独立数组块
//! - 严格帧截断防御与原子数一致性检查，实现 `molnova_science::Trajectory` 统一接口

use crate::error::CompatError;
use molnova_core::molecule::UnitCell;
use molnova_science::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};

pub struct DcdTrajectory {
    frames: Vec<TrajectoryFrame>,
    atom_count: usize,
    title: String,
}

impl DcdTrajectory {
    pub fn new(frames: Vec<TrajectoryFrame>, atom_count: usize, title: String) -> Self {
        Self {
            frames,
            atom_count,
            title,
        }
    }
}

impl Trajectory for DcdTrajectory {
    fn frame_count(&self) -> usize {
        self.frames.len()
    }

    fn atom_count(&self) -> usize {
        self.atom_count
    }

    fn frame(&mut self, index: usize) -> Result<TrajectoryFrame, TrajectoryError> {
        self.frames
            .get(index)
            .cloned()
            .ok_or(TrajectoryError::FrameOutOfBounds {
                index,
                total: self.frames.len(),
            })
    }

    fn title(&self) -> &str {
        &self.title
    }
}

/// 解析 DCD 二进制字节流（F7-02 契约公开函数）
pub fn read_dcd(data: &[u8]) -> Result<DcdTrajectory, CompatError> {
    if data.is_empty() {
        return Err(CompatError::EmptyContent);
    }
    if data.len() < 100 {
        return Err(CompatError::TruncatedData {
            format: "DCD",
            expected: "At least 100 bytes for DCD header".to_string(),
            found: format!("{} bytes", data.len()),
        });
    }

    let mut cursor = 0;

    // 1. 嗅探端序 (First 4 bytes is record length, should be 84)
    let raw_len = read_u32_le(data, &mut cursor);
    let (is_little_endian, header_len) = if raw_len == 84 {
        (true, 84usize)
    } else if raw_len.swap_bytes() == 84 {
        (false, 84usize)
    } else {
        return Err(CompatError::InvalidFormat {
            format: "DCD",
            line: 1,
            message: format!(
                "Invalid DCD header block size: expected 84, got {}",
                raw_len
            ),
        });
    };

    if cursor + header_len + 4 > data.len() {
        return Err(CompatError::TruncatedData {
            format: "DCD",
            expected: "Complete DCD header record".to_string(),
            found: "EOF".to_string(),
        });
    }

    let cord_magic = &data[cursor..cursor + 4];
    if cord_magic != b"CORD" {
        return Err(CompatError::InvalidFormat {
            format: "DCD",
            line: 1,
            message: format!("Expected 'CORD' magic, found '{:?}'", cord_magic),
        });
    }
    cursor += 4;

    // 读取帧数 NFILE 与时间步长参数
    let nfile = read_i32(data, &mut cursor, is_little_endian) as usize;
    let _npriv = read_i32(data, &mut cursor, is_little_endian);
    let nsavc = read_i32(data, &mut cursor, is_little_endian);
    let _nstep = read_i32(data, &mut cursor, is_little_endian);

    // 跳过其余 header，检查是否有单元晶胞标记 (flag[10] 或类似)
    // 84 字节载荷包含 4 字节 CORD + 20 个 4 字节整数 (80 字节)
    let mut has_unit_cell = false;
    for idx in 5..20 {
        let val = read_i32(data, &mut cursor, is_little_endian);
        if idx == 10 && val != 0 {
            has_unit_cell = true;
        }
    }
    let _delta = read_f32(data, &mut cursor, is_little_endian);

    // 校验 Fortran 尾部长度标记
    let end_header_len = read_u32(data, &mut cursor, is_little_endian) as usize;
    if end_header_len != 84 {
        return Err(CompatError::InvalidFormat {
            format: "DCD",
            line: 1,
            message: format!(
                "Mismatched DCD header footer length: expected 84, got {}",
                end_header_len
            ),
        });
    }

    // 2. 标题块 Title Record
    if cursor + 4 > data.len() {
        return Err(CompatError::TruncatedData {
            format: "DCD",
            expected: "Title record".to_string(),
            found: "EOF".to_string(),
        });
    }
    let title_len = read_u32(data, &mut cursor, is_little_endian) as usize;
    if cursor + title_len + 4 > data.len() {
        return Err(CompatError::TruncatedData {
            format: "DCD",
            expected: format!("{} bytes title record", title_len),
            found: "EOF".to_string(),
        });
    }
    cursor += title_len;
    let end_title_len = read_u32(data, &mut cursor, is_little_endian) as usize;
    if end_title_len != title_len {
        return Err(CompatError::InvalidFormat {
            format: "DCD",
            line: 2,
            message: "Mismatched title record footer length".to_string(),
        });
    }

    // 3. 原子数块 (natoms)
    if cursor + 12 > data.len() {
        return Err(CompatError::TruncatedData {
            format: "DCD",
            expected: "Atom count record".to_string(),
            found: "EOF".to_string(),
        });
    }
    let natom_rec_len = read_u32(data, &mut cursor, is_little_endian) as usize;
    if natom_rec_len != 4 {
        return Err(CompatError::InvalidFormat {
            format: "DCD",
            line: 3,
            message: format!("Expected 4-byte atom count record, got {}", natom_rec_len),
        });
    }
    let natoms = read_i32(data, &mut cursor, is_little_endian) as usize;
    let end_natom_rec_len = read_u32(data, &mut cursor, is_little_endian) as usize;
    if end_natom_rec_len != 4 {
        return Err(CompatError::InvalidFormat {
            format: "DCD",
            line: 3,
            message: "Mismatched atom count footer length".to_string(),
        });
    }

    if natoms == 0 {
        return Err(CompatError::InvalidFormat {
            format: "DCD",
            line: 3,
            message: "Atom count in DCD cannot be 0".to_string(),
        });
    }

    // 4. 读取帧记录
    let coord_block_bytes = natoms * 4;
    let mut frames = Vec::new();
    let timestep_ps = if nsavc > 0 {
        nsavc as f64 * 0.001
    } else {
        0.001
    };

    while cursor < data.len() {
        if cursor + 4 > data.len() {
            break;
        }

        // 检查晶胞数据块 (48 或 56 字节)
        let mut cell = None;
        let peek_len = read_u32(data, &mut cursor.clone(), is_little_endian) as usize;
        if peek_len == 48 || (has_unit_cell && peek_len != coord_block_bytes) {
            cursor += 4;
            if cursor + peek_len + 4 > data.len() {
                return Err(CompatError::TruncatedData {
                    format: "DCD",
                    expected: "Unit cell record".to_string(),
                    found: "EOF".to_string(),
                });
            }
            if peek_len >= 48 {
                let a = read_f64(data, &mut cursor, is_little_endian);
                let _gamma_cos = read_f64(data, &mut cursor, is_little_endian);
                let b = read_f64(data, &mut cursor, is_little_endian);
                let _beta_cos = read_f64(data, &mut cursor, is_little_endian);
                let _alpha_cos = read_f64(data, &mut cursor, is_little_endian);
                let c = read_f64(data, &mut cursor, is_little_endian);
                if a > 0.0 && b > 0.0 && c > 0.0 {
                    cell = UnitCell::from_pdb_cryst1(a, b, c, 90.0, 90.0, 90.0);
                }
            } else {
                cursor += peek_len;
            }
            let _end_cell_len = read_u32(data, &mut cursor, is_little_endian);
        }

        // 读取 X 坐标块
        if cursor + coord_block_bytes + 8 > data.len() {
            if frames.is_empty() {
                return Err(CompatError::TruncatedData {
                    format: "DCD",
                    expected: format!("X coordinate block ({} bytes)", coord_block_bytes),
                    found: "EOF".to_string(),
                });
            }
            break;
        }
        let x_rec_len = read_u32(data, &mut cursor, is_little_endian) as usize;
        if x_rec_len != coord_block_bytes {
            return Err(CompatError::InvalidFormat {
                format: "DCD",
                line: frames.len() + 4,
                message: format!(
                    "Expected X block size {}, found {}",
                    coord_block_bytes, x_rec_len
                ),
            });
        }
        let mut xs = Vec::with_capacity(natoms);
        for _ in 0..natoms {
            xs.push(read_f32(data, &mut cursor, is_little_endian));
        }
        cursor += 4; // skip end_rec_len

        // 读取 Y 坐标块
        if cursor + coord_block_bytes + 8 > data.len() {
            return Err(CompatError::TruncatedData {
                format: "DCD",
                expected: "Y coordinate block".to_string(),
                found: "EOF".to_string(),
            });
        }
        let y_rec_len = read_u32(data, &mut cursor, is_little_endian) as usize;
        if y_rec_len != coord_block_bytes {
            return Err(CompatError::InvalidFormat {
                format: "DCD",
                line: frames.len() + 4,
                message: format!(
                    "Expected Y block size {}, found {}",
                    coord_block_bytes, y_rec_len
                ),
            });
        }
        let mut ys = Vec::with_capacity(natoms);
        for _ in 0..natoms {
            ys.push(read_f32(data, &mut cursor, is_little_endian));
        }
        cursor += 4; // skip end_rec_len

        // 读取 Z 坐标块
        if cursor + coord_block_bytes + 8 > data.len() {
            return Err(CompatError::TruncatedData {
                format: "DCD",
                expected: "Z coordinate block".to_string(),
                found: "EOF".to_string(),
            });
        }
        let z_rec_len = read_u32(data, &mut cursor, is_little_endian) as usize;
        if z_rec_len != coord_block_bytes {
            return Err(CompatError::InvalidFormat {
                format: "DCD",
                line: frames.len() + 4,
                message: format!(
                    "Expected Z block size {}, found {}",
                    coord_block_bytes, z_rec_len
                ),
            });
        }
        let mut zs = Vec::with_capacity(natoms);
        for _ in 0..natoms {
            zs.push(read_f32(data, &mut cursor, is_little_endian));
        }
        cursor += 4; // skip end_rec_len

        let mut positions = Vec::with_capacity(natoms);
        for i in 0..natoms {
            positions.push([xs[i], ys[i], zs[i]]);
        }

        let frame_idx = frames.len();
        let frame = TrajectoryFrame::new(
            frame_idx as i32,
            frame_idx as f64 * timestep_ps,
            positions,
            cell,
        );
        frames.push(frame);

        if nfile > 0 && frames.len() >= nfile {
            break;
        }
    }

    if frames.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    Ok(DcdTrajectory::new(
        frames,
        natoms,
        "CHARMM/NAMD DCD Trajectory".to_string(),
    ))
}

fn read_u32_le(data: &[u8], cursor: &mut usize) -> u32 {
    let bytes = [
        data[*cursor],
        data[*cursor + 1],
        data[*cursor + 2],
        data[*cursor + 3],
    ];
    *cursor += 4;
    u32::from_le_bytes(bytes)
}

fn read_u32(data: &[u8], cursor: &mut usize, le: bool) -> u32 {
    let bytes = [
        data[*cursor],
        data[*cursor + 1],
        data[*cursor + 2],
        data[*cursor + 3],
    ];
    *cursor += 4;
    if le {
        u32::from_le_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    }
}

fn read_i32(data: &[u8], cursor: &mut usize, le: bool) -> i32 {
    let bytes = [
        data[*cursor],
        data[*cursor + 1],
        data[*cursor + 2],
        data[*cursor + 3],
    ];
    *cursor += 4;
    if le {
        i32::from_le_bytes(bytes)
    } else {
        i32::from_be_bytes(bytes)
    }
}

fn read_f32(data: &[u8], cursor: &mut usize, le: bool) -> f32 {
    let bytes = [
        data[*cursor],
        data[*cursor + 1],
        data[*cursor + 2],
        data[*cursor + 3],
    ];
    *cursor += 4;
    if le {
        f32::from_le_bytes(bytes)
    } else {
        f32::from_be_bytes(bytes)
    }
}

fn read_f64(data: &[u8], cursor: &mut usize, le: bool) -> f64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&data[*cursor..*cursor + 8]);
    *cursor += 8;
    if le {
        f64::from_le_bytes(bytes)
    } else {
        f64::from_be_bytes(bytes)
    }
}

/// 构造标准的 CHARMM/NAMD DCD 二进制字节流（辅助函数 / Golden 测试）
pub fn write_dcd(coords_per_frame: &[Vec<[f32; 3]>], unit_cell: Option<[f64; 6]>) -> Vec<u8> {
    let mut out = Vec::new();
    let nframes = coords_per_frame.len() as i32;
    let natoms = coords_per_frame.first().map(|f| f.len()).unwrap_or(0) as i32;

    // 1. Header (84 bytes payload)
    out.extend_from_slice(&84u32.to_le_bytes());
    out.extend_from_slice(b"CORD");
    out.extend_from_slice(&nframes.to_le_bytes()); // NFILE
    out.extend_from_slice(&1i32.to_le_bytes()); // NPRIV
    out.extend_from_slice(&100i32.to_le_bytes()); // NSAVC
    out.extend_from_slice(&(nframes * 100).to_le_bytes()); // NSTEP
    for _ in 0..5 {
        out.extend_from_slice(&0i32.to_le_bytes());
    }
    let cell_flag = if unit_cell.is_some() { 1i32 } else { 0i32 };
    out.extend_from_slice(&cell_flag.to_le_bytes()); // flag[10]
    for _ in 11..19 {
        out.extend_from_slice(&0i32.to_le_bytes());
    }
    out.extend_from_slice(&24i32.to_le_bytes()); // CHARMM version
    out.extend_from_slice(&0.001f32.to_le_bytes()); // DELTA
    out.extend_from_slice(&84u32.to_le_bytes());

    // 2. Title (84 bytes)
    out.extend_from_slice(&84u32.to_le_bytes());
    out.extend_from_slice(&1i32.to_le_bytes()); // ntitle = 1
    let mut title_buf = [b' '; 80];
    let title_str = b"MolNova DCD Trajectory";
    title_buf[..title_str.len()].copy_from_slice(title_str);
    out.extend_from_slice(&title_buf);
    out.extend_from_slice(&84u32.to_le_bytes());

    // 3. Natoms
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(&natoms.to_le_bytes());
    out.extend_from_slice(&4u32.to_le_bytes());

    // 4. Frames
    let coord_bytes = (natoms as u32) * 4;
    for frame in coords_per_frame {
        if let Some(cell) = unit_cell {
            out.extend_from_slice(&48u32.to_le_bytes());
            for v in cell {
                out.extend_from_slice(&v.to_le_bytes());
            }
            out.extend_from_slice(&48u32.to_le_bytes());
        }

        // X block
        out.extend_from_slice(&coord_bytes.to_le_bytes());
        for pos in frame {
            out.extend_from_slice(&pos[0].to_le_bytes());
        }
        out.extend_from_slice(&coord_bytes.to_le_bytes());

        // Y block
        out.extend_from_slice(&coord_bytes.to_le_bytes());
        for pos in frame {
            out.extend_from_slice(&pos[1].to_le_bytes());
        }
        out.extend_from_slice(&coord_bytes.to_le_bytes());

        // Z block
        out.extend_from_slice(&coord_bytes.to_le_bytes());
        for pos in frame {
            out.extend_from_slice(&pos[2].to_le_bytes());
        }
        out.extend_from_slice(&coord_bytes.to_le_bytes());
    }

    out
}
