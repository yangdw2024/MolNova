//! LAMMPS Custom/Dump Trajectory Parser (F7-02)
//!
//! 支持 LAMMPS dump 格式 (.lammpstrj) 完整解析：
//! - 正确解析 `ITEM: TIMESTEP`, `ITEM: NUMBER OF ATOMS`, `ITEM: BOX BOUNDS`, `ITEM: ATOMS`
//! - 支持多列格式自适应 (id, type, x, y, z / xs, ys, zs)
//! - 自动按原子全局 ID 严格排序，杜绝并行域分解导致的帧间原子乱序！
//! - 实现 `molnova_science::Trajectory` 统一接口与边界截断保护

use crate::error::CompatError;
use molnova_core::molecule::UnitCell;
use molnova_science::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};

pub struct LammpsTrajectory {
    frames: Vec<TrajectoryFrame>,
    atom_count: usize,
    title: String,
}

impl LammpsTrajectory {
    pub fn new(frames: Vec<TrajectoryFrame>, atom_count: usize, title: String) -> Self {
        Self {
            frames,
            atom_count,
            title,
        }
    }
}

impl Trajectory for LammpsTrajectory {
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

/// 解析 LAMMPS dump 轨迹文本（F7-02 契约公开函数）
pub fn read_lammpstrj(content: &str) -> Result<LammpsTrajectory, CompatError> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut lines = trimmed.lines().enumerate().peekable();
    let mut frames = Vec::new();
    let mut system_atom_count = None;

    while lines.peek().is_some() {
        // 1. ITEM: TIMESTEP
        let (_, header_line) = match lines.next() {
            Some(l) => l,
            None => break,
        };
        let t_hdr = header_line.trim();
        if !t_hdr.starts_with("ITEM: TIMESTEP") {
            return Err(CompatError::InvalidFormat {
                format: "LAMMPS",
                line: frames.len() * 10 + 1,
                message: format!("Expected 'ITEM: TIMESTEP', found '{}'", t_hdr),
            });
        }

        let (step_line_idx, step_str) = lines.next().ok_or(CompatError::TruncatedData {
            format: "LAMMPS",
            expected: "Timestep integer value".to_string(),
            found: "EOF".to_string(),
        })?;
        let step = step_str
            .trim()
            .parse::<i32>()
            .map_err(|e| CompatError::InvalidFormat {
                format: "LAMMPS",
                line: step_line_idx + 1,
                message: format!("Invalid timestep value '{}': {}", step_str, e),
            })?;

        // 2. ITEM: NUMBER OF ATOMS
        let (_, natoms_hdr) = lines.next().ok_or(CompatError::TruncatedData {
            format: "LAMMPS",
            expected: "ITEM: NUMBER OF ATOMS header".to_string(),
            found: "EOF".to_string(),
        })?;
        if !natoms_hdr.trim().starts_with("ITEM: NUMBER OF ATOMS") {
            return Err(CompatError::InvalidFormat {
                format: "LAMMPS",
                line: step_line_idx + 2,
                message: format!("Expected 'ITEM: NUMBER OF ATOMS', found '{}'", natoms_hdr),
            });
        }

        let (natom_line_idx, natom_str) = lines.next().ok_or(CompatError::TruncatedData {
            format: "LAMMPS",
            expected: "Number of atoms value".to_string(),
            found: "EOF".to_string(),
        })?;
        let natoms = natom_str
            .trim()
            .parse::<usize>()
            .map_err(|e| CompatError::InvalidFormat {
                format: "LAMMPS",
                line: natom_line_idx + 1,
                message: format!("Invalid atom count '{}': {}", natom_str, e),
            })?;

        if natoms == 0 {
            return Err(CompatError::InvalidFormat {
                format: "LAMMPS",
                line: natom_line_idx + 1,
                message: "Atom count in frame cannot be 0".to_string(),
            });
        }

        if let Some(expected_natoms) = system_atom_count {
            if natoms != expected_natoms {
                return Err(CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: natom_line_idx + 1,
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

        // 3. ITEM: BOX BOUNDS
        let (_, box_hdr) = lines.next().ok_or(CompatError::TruncatedData {
            format: "LAMMPS",
            expected: "ITEM: BOX BOUNDS header".to_string(),
            found: "EOF".to_string(),
        })?;
        if !box_hdr.trim().starts_with("ITEM: BOX BOUNDS") {
            return Err(CompatError::InvalidFormat {
                format: "LAMMPS",
                line: natom_line_idx + 2,
                message: format!("Expected 'ITEM: BOX BOUNDS', found '{}'", box_hdr),
            });
        }

        let mut box_dims = [0.0f64; 3];
        for (i, dim) in box_dims.iter_mut().enumerate() {
            let (bline_idx, bline) = lines.next().ok_or(CompatError::TruncatedData {
                format: "LAMMPS",
                expected: format!("Box bound row {}", i + 1),
                found: "EOF".to_string(),
            })?;
            let parts: Vec<&str> = bline.split_whitespace().collect();
            if parts.len() < 2 {
                return Err(CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: bline_idx + 1,
                    message: format!("Expected lo and hi bounds, found '{}'", bline),
                });
            }
            let lo = parts[0].parse::<f64>().unwrap_or(0.0);
            let hi = parts[1].parse::<f64>().unwrap_or(0.0);
            *dim = (hi - lo).abs();
        }

        let unit_cell = if box_dims[0] > 0.0 && box_dims[1] > 0.0 && box_dims[2] > 0.0 {
            UnitCell::from_pdb_cryst1(box_dims[0], box_dims[1], box_dims[2], 90.0, 90.0, 90.0)
        } else {
            None
        };

        // 4. ITEM: ATOMS
        let (_atoms_hdr_idx, atoms_hdr) = lines.next().ok_or(CompatError::TruncatedData {
            format: "LAMMPS",
            expected: "ITEM: ATOMS header".to_string(),
            found: "EOF".to_string(),
        })?;
        let col_names: Vec<&str> = atoms_hdr.split_whitespace().skip(2).collect();

        // 查找 id, x, y, z 列索引
        let id_col = col_names.iter().position(|&s| s == "id").unwrap_or(0);
        let x_col = col_names
            .iter()
            .position(|&s| s == "x" || s == "xs" || s == "xu")
            .unwrap_or(2);
        let y_col = col_names
            .iter()
            .position(|&s| s == "y" || s == "ys" || s == "yu")
            .unwrap_or(3);
        let z_col = col_names
            .iter()
            .position(|&s| s == "z" || s == "zs" || s == "zu")
            .unwrap_or(4);
        let is_fractional = col_names
            .get(x_col)
            .map(|s| s.starts_with("xs"))
            .unwrap_or(false);

        // 读取原子行并按 ID 排序
        let mut atom_entries = Vec::with_capacity(natoms);
        for i in 0..natoms {
            let (aline_idx, aline) = lines.next().ok_or(CompatError::TruncatedData {
                format: "LAMMPS",
                expected: format!("{} atom coordinate rows", natoms),
                found: format!("{} rows before EOF", i),
            })?;
            let tokens: Vec<&str> = aline.split_whitespace().collect();
            let max_needed = id_col.max(x_col).max(y_col).max(z_col);
            if tokens.len() <= max_needed {
                return Err(CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: aline_idx + 1,
                    message: format!("Atom line has insufficient tokens: '{}'", aline),
                });
            }

            let id = tokens[id_col]
                .parse::<usize>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: aline_idx + 1,
                    message: format!("Invalid atom ID '{}': {}", tokens[id_col], e),
                })?;

            let mut x = tokens[x_col]
                .parse::<f32>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: aline_idx + 1,
                    message: format!("Invalid X coord '{}': {}", tokens[x_col], e),
                })?;
            let mut y = tokens[y_col]
                .parse::<f32>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: aline_idx + 1,
                    message: format!("Invalid Y coord '{}': {}", tokens[y_col], e),
                })?;
            let mut z = tokens[z_col]
                .parse::<f32>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: aline_idx + 1,
                    message: format!("Invalid Z coord '{}': {}", tokens[z_col], e),
                })?;

            if is_fractional {
                x *= box_dims[0] as f32;
                y *= box_dims[1] as f32;
                z *= box_dims[2] as f32;
            }

            atom_entries.push((id, [x, y, z]));
        }

        // 按 ID 升序排序
        atom_entries.sort_by_key(|&(id, _)| id);
        let positions: Vec<[f32; 3]> = atom_entries.into_iter().map(|(_, pos)| pos).collect();

        let time_ps = step as f64 * 0.001;
        let frame = TrajectoryFrame::new(step, time_ps, positions, unit_cell);
        frames.push(frame);
    }

    if frames.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let atom_count = system_atom_count.unwrap_or(0);
    Ok(LammpsTrajectory::new(
        frames,
        atom_count,
        "LAMMPS Dump Trajectory".to_string(),
    ))
}
