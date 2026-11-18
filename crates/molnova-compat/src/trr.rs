//! GROMACS TRR Full-Precision Trajectory Parser (F7-02)
//!
//! 支持 GROMACS TRR (XDR Big-Endian) 全精度轨迹流：
//! - 完整解析 TRR 头部：Magic (1993)、版本字符串、Step、Time (ps)、Box 矩阵、坐标向量
//! - 自动处理单精度 (float32) 与双精度 (float64) 浮点数，单位规约至 Å (nm -> Å, x10)
//! - 严格帧边界与截断安全防御，实现 `molnova_science::Trajectory` 统一接口

use crate::error::CompatError;
use molnova_core::molecule::UnitCell;
use molnova_science::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};

const TRR_MAGIC: i32 = 1993;

pub struct TrrTrajectory {
    frames: Vec<TrajectoryFrame>,
    atom_count: usize,
    title: String,
}

impl TrrTrajectory {
    pub fn new(frames: Vec<TrajectoryFrame>, atom_count: usize, title: String) -> Self {
        Self {
            frames,
            atom_count,
            title,
        }
    }
}

impl Trajectory for TrrTrajectory {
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

/// 解析 TRR 二进制流（F7-02 契约公开函数）
pub fn read_trr(data: &[u8]) -> Result<TrrTrajectory, CompatError> {
    if data.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut cursor = 0;
    let mut frames = Vec::new();
    let mut system_atom_count = None;

    while cursor < data.len() {
        // 读取 Magic
        if cursor + 4 > data.len() {
            if frames.is_empty() {
                return Err(CompatError::TruncatedData {
                    format: "TRR",
                    expected: "At least 4 bytes for TRR magic".to_string(),
                    found: format!("{} bytes", data.len() - cursor),
                });
            }
            break;
        }

        let magic = read_i32_be(data, &mut cursor);
        if magic != TRR_MAGIC {
            return Err(CompatError::InvalidFormat {
                format: "TRR",
                line: frames.len() + 1,
                message: format!(
                    "Invalid TRR magic number: expected {}, got {}",
                    TRR_MAGIC, magic
                ),
            });
        }

        // 版本字符串
        if cursor + 4 > data.len() {
            return Err(CompatError::TruncatedData {
                format: "TRR",
                expected: "Version length header".to_string(),
                found: "EOF".to_string(),
            });
        }
        let ver_len = read_i32_be(data, &mut cursor) as usize;
        let ver_padded = (ver_len + 3) & !3;
        if cursor + ver_padded > data.len() {
            return Err(CompatError::TruncatedData {
                format: "TRR",
                expected: format!("{} version string bytes", ver_padded),
                found: format!("{} bytes", data.len() - cursor),
            });
        }
        cursor += ver_padded;

        // 头部字段
        if cursor + 48 > data.len() {
            return Err(CompatError::TruncatedData {
                format: "TRR",
                expected: "48 bytes TRR block sizes header".to_string(),
                found: format!("{} bytes", data.len() - cursor),
            });
        }

        let _ir_size = read_i32_be(data, &mut cursor);
        let _e_size = read_i32_be(data, &mut cursor);
        let box_size = read_i32_be(data, &mut cursor) as usize;
        let vir_size = read_i32_be(data, &mut cursor) as usize;
        let pres_size = read_i32_be(data, &mut cursor) as usize;
        let _top_size = read_i32_be(data, &mut cursor);
        let _sym_size = read_i32_be(data, &mut cursor);
        let x_size = read_i32_be(data, &mut cursor) as usize;
        let v_size = read_i32_be(data, &mut cursor) as usize;
        let f_size = read_i32_be(data, &mut cursor) as usize;
        let natoms = read_i32_be(data, &mut cursor) as usize;
        let step = read_i32_be(data, &mut cursor);
        let _nre = read_i32_be(data, &mut cursor);

        if natoms == 0 {
            return Err(CompatError::InvalidFormat {
                format: "TRR",
                line: frames.len() + 1,
                message: "TRR frame specifies 0 atoms".to_string(),
            });
        }

        if let Some(expected_natoms) = system_atom_count {
            if natoms != expected_natoms {
                return Err(CompatError::InvalidFormat {
                    format: "TRR",
                    line: frames.len() + 1,
                    message: format!(
                        "Inconsistent atom count in frame {}: expected {}, found {}",
                        frames.len(),
                        expected_natoms,
                        natoms
                    ),
                });
            }
        } else {
            system_atom_count = Some(natoms);
        }

        let is_double = if box_size > 0 {
            box_size == 72
        } else if x_size > 0 {
            x_size == natoms * 3 * 8
        } else {
            false
        };

        // 读取 time 与 lambda
        let time_ps = if is_double {
            if cursor + 16 > data.len() {
                return Err(CompatError::TruncatedData {
                    format: "TRR",
                    expected: "16 bytes double time/lambda".to_string(),
                    found: "EOF".to_string(),
                });
            }
            let t = read_f64_be(data, &mut cursor);
            let _lambda = read_f64_be(data, &mut cursor);
            t
        } else {
            if cursor + 8 > data.len() {
                return Err(CompatError::TruncatedData {
                    format: "TRR",
                    expected: "8 bytes float time/lambda".to_string(),
                    found: "EOF".to_string(),
                });
            }
            let t = read_f32_be(data, &mut cursor) as f64;
            let _lambda = read_f32_be(data, &mut cursor);
            t
        };

        // 读取 Box 矩阵 (3x3, nm -> Å)
        let mut unit_cell = None;
        if box_size > 0 {
            if cursor + box_size > data.len() {
                return Err(CompatError::TruncatedData {
                    format: "TRR",
                    expected: format!("{} box bytes", box_size),
                    found: format!("{} bytes", data.len() - cursor),
                });
            }
            let mut box_matrix = [0.0f64; 9];
            for val in &mut box_matrix {
                *val = if is_double {
                    read_f64_be(data, &mut cursor) * 10.0
                } else {
                    read_f32_be(data, &mut cursor) as f64 * 10.0
                };
            }
            // box_matrix: [v1x, v1y, v1z, v2x, v2y, v2z, v3x, v3y, v3z]
            let a = box_matrix[0];
            let b = box_matrix[4];
            let c = box_matrix[8];
            if a > 0.0 && b > 0.0 && c > 0.0 {
                unit_cell = UnitCell::from_pdb_cryst1(a, b, c, 90.0, 90.0, 90.0);
            }
        }

        // 跳过 virial 与 pressure
        if cursor + vir_size + pres_size > data.len() {
            return Err(CompatError::TruncatedData {
                format: "TRR",
                expected: format!("Virial/Pressure blocks ({} bytes)", vir_size + pres_size),
                found: "EOF".to_string(),
            });
        }
        cursor += vir_size + pres_size;

        // 读取坐标 (x_size)
        if x_size == 0 {
            return Err(CompatError::InvalidFormat {
                format: "TRR",
                line: frames.len() + 1,
                message: "TRR frame contains no coordinates (x_size == 0)".to_string(),
            });
        }
        if cursor + x_size > data.len() {
            return Err(CompatError::TruncatedData {
                format: "TRR",
                expected: format!("Coordinates block ({} bytes)", x_size),
                found: "EOF".to_string(),
            });
        }

        let mut positions = Vec::with_capacity(natoms);
        for _ in 0..natoms {
            let (x, y, z) = if is_double {
                (
                    (read_f64_be(data, &mut cursor) * 10.0) as f32,
                    (read_f64_be(data, &mut cursor) * 10.0) as f32,
                    (read_f64_be(data, &mut cursor) * 10.0) as f32,
                )
            } else {
                (
                    read_f32_be(data, &mut cursor) * 10.0,
                    read_f32_be(data, &mut cursor) * 10.0,
                    read_f32_be(data, &mut cursor) * 10.0,
                )
            };
            positions.push([x, y, z]);
        }

        // 跳过速度与力
        if cursor + v_size + f_size > data.len() {
            return Err(CompatError::TruncatedData {
                format: "TRR",
                expected: format!("Velocities/Forces blocks ({} bytes)", v_size + f_size),
                found: "EOF".to_string(),
            });
        }
        cursor += v_size + f_size;

        let frame = TrajectoryFrame::new(step, time_ps, positions, unit_cell);
        frames.push(frame);
    }

    if frames.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let atom_count = system_atom_count.unwrap_or(0);
    Ok(TrrTrajectory::new(
        frames,
        atom_count,
        "GROMACS TRR Trajectory".to_string(),
    ))
}

fn read_i32_be(data: &[u8], cursor: &mut usize) -> i32 {
    let bytes = [
        data[*cursor],
        data[*cursor + 1],
        data[*cursor + 2],
        data[*cursor + 3],
    ];
    *cursor += 4;
    i32::from_be_bytes(bytes)
}

fn read_f32_be(data: &[u8], cursor: &mut usize) -> f32 {
    let bytes = [
        data[*cursor],
        data[*cursor + 1],
        data[*cursor + 2],
        data[*cursor + 3],
    ];
    *cursor += 4;
    f32::from_be_bytes(bytes)
}

fn read_f64_be(data: &[u8], cursor: &mut usize) -> f64 {
    let bytes = [
        data[*cursor],
        data[*cursor + 1],
        data[*cursor + 2],
        data[*cursor + 3],
        data[*cursor + 4],
        data[*cursor + 5],
        data[*cursor + 6],
        data[*cursor + 7],
    ];
    *cursor += 8;
    f64::from_be_bytes(bytes)
}

/// 构造标准的 GROMACS 单精度 TRR 帧二进制流（辅助函数 / Golden 测试）
pub fn write_trr_frame(
    step: i32,
    time_ps: f32,
    box_nm: Option<[f32; 9]>,
    coords_nm: &[[f32; 3]],
) -> Vec<u8> {
    let mut out = Vec::new();
    let natoms = coords_nm.len() as i32;

    // Magic (1993)
    out.extend_from_slice(&TRR_MAGIC.to_be_bytes());

    // Version length = 0
    out.extend_from_slice(&0i32.to_be_bytes());

    let box_size = if box_nm.is_some() { 36i32 } else { 0i32 };
    let x_size = natoms * 3 * 4;

    out.extend_from_slice(&0i32.to_be_bytes()); // ir_size
    out.extend_from_slice(&0i32.to_be_bytes()); // e_size
    out.extend_from_slice(&box_size.to_be_bytes());
    out.extend_from_slice(&0i32.to_be_bytes()); // vir_size
    out.extend_from_slice(&0i32.to_be_bytes()); // pres_size
    out.extend_from_slice(&0i32.to_be_bytes()); // top_size
    out.extend_from_slice(&0i32.to_be_bytes()); // sym_size
    out.extend_from_slice(&x_size.to_be_bytes());
    out.extend_from_slice(&0i32.to_be_bytes()); // v_size
    out.extend_from_slice(&0i32.to_be_bytes()); // f_size
    out.extend_from_slice(&natoms.to_be_bytes());
    out.extend_from_slice(&step.to_be_bytes());
    out.extend_from_slice(&0i32.to_be_bytes()); // nre

    out.extend_from_slice(&time_ps.to_be_bytes());
    out.extend_from_slice(&0.0f32.to_be_bytes()); // lambda

    if let Some(b) = box_nm {
        for v in b {
            out.extend_from_slice(&v.to_be_bytes());
        }
    }

    for pos in coords_nm {
        out.extend_from_slice(&pos[0].to_be_bytes());
        out.extend_from_slice(&pos[1].to_be_bytes());
        out.extend_from_slice(&pos[2].to_be_bytes());
    }

    out
}
