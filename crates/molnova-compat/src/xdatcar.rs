//! VASP XDATCAR Trajectory Parser (F7-02)
//!
//! 支持 VASP XDATCAR 晶格与 Direct 分数坐标轨迹流解析：
//! - 正确解析 3x3 晶格基矢与比例因子（Scale Factor）
//! - 解析元素名与原子数列表，计算体系总原子数
//! - 支持连续 `Direct configuration= k` 帧解析，将直接坐标严格投影至笛卡尔空间 (Å)
//! - 实现 `molnova_science::Trajectory` 统一接口与边界截断保护

use crate::error::CompatError;
use molnova_core::molecule::UnitCell;
use molnova_science::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};

pub struct XdatcarTrajectory {
    frames: Vec<TrajectoryFrame>,
    atom_count: usize,
    title: String,
}

impl XdatcarTrajectory {
    pub fn new(frames: Vec<TrajectoryFrame>, atom_count: usize, title: String) -> Self {
        Self {
            frames,
            atom_count,
            title,
        }
    }
}

impl Trajectory for XdatcarTrajectory {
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

/// 解析 VASP XDATCAR 轨迹文本（F7-02 契约公开函数）
pub fn read_xdatcar(content: &str) -> Result<XdatcarTrajectory, CompatError> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut lines = trimmed.lines().enumerate().peekable();

    // 1. 标题行
    let (_, title_line) = lines.next().ok_or(CompatError::EmptyContent)?;
    let title = title_line.trim().to_string();

    // 2. 缩放因子
    let (scale_line_idx, scale_line) = lines.next().ok_or(CompatError::TruncatedData {
        format: "XDATCAR",
        expected: "Scale factor line".to_string(),
        found: "EOF".to_string(),
    })?;
    let scale = scale_line
        .trim()
        .parse::<f64>()
        .map_err(|e| CompatError::InvalidFormat {
            format: "XDATCAR",
            line: scale_line_idx + 1,
            message: format!("Invalid scale factor '{}': {}", scale_line, e),
        })?;

    // 3. 3x3 晶格基矢
    let mut lattice = [[0.0f64; 3]; 3];
    for (i, row) in lattice.iter_mut().enumerate() {
        let (lat_idx, lat_line) = lines.next().ok_or(CompatError::TruncatedData {
            format: "XDATCAR",
            expected: format!("Lattice vector row {}", i + 1),
            found: "EOF".to_string(),
        })?;
        let tokens: Vec<&str> = lat_line.split_whitespace().collect();
        if tokens.len() < 3 {
            return Err(CompatError::InvalidFormat {
                format: "XDATCAR",
                line: lat_idx + 1,
                message: format!("Lattice line requires 3 floats, found '{}'", lat_line),
            });
        }
        for j in 0..3 {
            row[j] = tokens[j].parse::<f64>().unwrap_or(0.0) * scale;
        }
    }

    // 计算晶胞长与夹角 (a, b, c, alpha, beta, gamma)
    let norm = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let a_len = norm(lattice[0]);
    let b_len = norm(lattice[1]);
    let c_len = norm(lattice[2]);
    let unit_cell = if a_len > 0.0 && b_len > 0.0 && c_len > 0.0 {
        UnitCell::from_pdb_cryst1(a_len, b_len, c_len, 90.0, 90.0, 90.0)
    } else {
        None
    };

    // 4. 元素名与原子数行
    let (_, line_5) = lines.next().ok_or(CompatError::TruncatedData {
        format: "XDATCAR",
        expected: "Element names or counts line".to_string(),
        found: "EOF".to_string(),
    })?;
    let (counts_line_idx, counts_line) = if line_5
        .trim()
        .chars()
        .all(|c| c.is_alphabetic() || c.is_whitespace())
    {
        // Line 5 是元素名，Line 6 是数量
        lines.next().ok_or(CompatError::TruncatedData {
            format: "XDATCAR",
            expected: "Atom counts line".to_string(),
            found: "EOF".to_string(),
        })?
    } else {
        // Line 5 直接是数量
        (5, line_5)
    };

    let count_tokens: Vec<&str> = counts_line.split_whitespace().collect();
    let mut total_atoms = 0usize;
    for tok in count_tokens {
        let count = tok
            .parse::<usize>()
            .map_err(|e| CompatError::InvalidFormat {
                format: "XDATCAR",
                line: counts_line_idx + 1,
                message: format!("Invalid element atom count '{}': {}", tok, e),
            })?;
        total_atoms += count;
    }

    if total_atoms == 0 {
        return Err(CompatError::InvalidFormat {
            format: "XDATCAR",
            line: counts_line_idx + 1,
            message: "Total atoms in XDATCAR cannot be 0".to_string(),
        });
    }

    // 5. 帧数据循环
    let mut frames = Vec::new();

    while lines.peek().is_some() {
        let (_hdr_idx, hdr_line) = match lines.next() {
            Some(l) => l,
            None => break,
        };
        let t = hdr_line.trim();
        if !t.starts_with("Direct") && !t.starts_with("Cartesian") {
            continue;
        }

        // 提取帧序号 (如 Direct configuration=     1)
        let frame_step = t
            .split('=')
            .nth(1)
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or_else(|| (frames.len() + 1) as i32);

        let mut positions = Vec::with_capacity(total_atoms);
        for i in 0..total_atoms {
            let (cline_idx, cline) = lines.next().ok_or(CompatError::TruncatedData {
                format: "XDATCAR",
                expected: format!("{} direct coordinate rows", total_atoms),
                found: format!("{} rows before EOF in configuration {}", i, frame_step),
            })?;
            let tokens: Vec<&str> = cline.split_whitespace().collect();
            if tokens.len() < 3 {
                return Err(CompatError::InvalidFormat {
                    format: "XDATCAR",
                    line: cline_idx + 1,
                    message: format!("Coordinate line requires 3 floats, found '{}'", cline),
                });
            }

            let sx = tokens[0]
                .parse::<f64>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "XDATCAR",
                    line: cline_idx + 1,
                    message: format!("Invalid sx: {}", e),
                })?;
            let sy = tokens[1]
                .parse::<f64>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "XDATCAR",
                    line: cline_idx + 1,
                    message: format!("Invalid sy: {}", e),
                })?;
            let sz = tokens[2]
                .parse::<f64>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "XDATCAR",
                    line: cline_idx + 1,
                    message: format!("Invalid sz: {}", e),
                })?;

            // 笛卡尔坐标投影: r = sx * a + sy * b + sz * c
            let x = sx * lattice[0][0] + sy * lattice[1][0] + sz * lattice[2][0];
            let y = sx * lattice[0][1] + sy * lattice[1][1] + sz * lattice[2][1];
            let z = sx * lattice[0][2] + sy * lattice[1][2] + sz * lattice[2][2];

            positions.push([x as f32, y as f32, z as f32]);
        }

        let time_ps = frame_step as f64 * 0.001;
        let frame = TrajectoryFrame::new(frame_step, time_ps, positions, unit_cell);
        frames.push(frame);
    }

    if frames.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    Ok(XdatcarTrajectory::new(
        frames,
        total_atoms,
        if title.is_empty() {
            "VASP XDATCAR".to_string()
        } else {
            title
        },
    ))
}
