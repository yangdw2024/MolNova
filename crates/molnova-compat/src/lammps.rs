//! LAMMPS Custom/Dump Trajectory Parser (F7-02 / P6-06)
//!
//! 完整支持 LAMMPS dump 格式 (.lammpstrj / .dump)：
//! - 动态依据 `ITEM: ATOMS ...` 表头解析任意列顺序（支持 `x/y/z`, `xu/yu/zu`, `xs/ys/zs`, `xsu/ysu/zsu`）
//! - 严格按全局原子 `id` 重排与跨帧一致性校验，打乱每帧行顺序仍得到完全一致轨迹
//! - 完整支持正交盒与三斜盒 (`ITEM: BOX BOUNDS xy xz yz ...`) 按官方 LAMMPS 边界公式还原 `[a, b, c]` 晶胞基矢与分数坐标投影
//! - 原子类型映射显式通过 [`LammpsTypeMap`] 提供，绝不将数值 `type` 假定为原子序数

use crate::error::CompatError;
use crate::vasp::unit_cell_from_lattice_angstrom;
use molnova_core::atom::ElementIndex;
use molnova_science::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};
use std::collections::{BTreeMap, HashMap, HashSet};

/// LAMMPS 数值 `type` 到化学元素的显式映射表（绝不把 type=1 猜成 H）
#[derive(Debug, Clone, Default)]
pub struct LammpsTypeMap {
    map: HashMap<u32, ElementIndex>,
}

impl LammpsTypeMap {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, lammps_type: u32, element: ElementIndex) -> &mut Self {
        self.map.insert(lammps_type, element);
        self
    }

    pub fn insert_symbol(
        &mut self,
        lammps_type: u32,
        symbol: &str,
    ) -> Result<&mut Self, CompatError> {
        let elem = ElementIndex::from_symbol_checked(symbol).ok_or_else(|| {
            CompatError::InvalidFormat {
                format: "LAMMPS",
                line: 0,
                message: format!("Unknown element symbol '{symbol}' for LAMMPS type {lammps_type}"),
            }
        })?;
        self.map.insert(lammps_type, elem);
        Ok(self)
    }

    pub fn get(&self, lammps_type: u32) -> Option<ElementIndex> {
        self.map.get(&lammps_type).copied()
    }
}

#[derive(Debug)]
pub struct LammpsTrajectory {
    frames: Vec<TrajectoryFrame>,
    atom_count: usize,
    title: String,
    atom_ids: Vec<usize>,
    atom_types: Option<Vec<u32>>,
}

impl LammpsTrajectory {
    pub fn new(frames: Vec<TrajectoryFrame>, atom_count: usize, title: String) -> Self {
        Self {
            frames,
            atom_count,
            title,
            atom_ids: (1..=atom_count).collect(),
            atom_types: None,
        }
    }

    /// 规范排序后的全局原子 ID 列表（与帧内 `positions` 下标一一对应）
    pub fn atom_ids(&self) -> &[usize] {
        &self.atom_ids
    }

    /// 若 dump 含 `type` 列，返回与 `atom_ids` 对应的 LAMMPS 数值类型列表
    pub fn atom_types(&self) -> Option<&[u32]> {
        self.atom_types.as_deref()
    }

    /// 使用显式 [`LammpsTypeMap`] 解析每个原子的化学元素；缺失任意类型映射时返回明确错误
    pub fn resolve_elements(
        &self,
        type_map: &LammpsTypeMap,
    ) -> Result<Vec<ElementIndex>, CompatError> {
        let types = self.atom_types.as_deref().ok_or_else(|| {
            CompatError::InvalidFormat {
                format: "LAMMPS",
                line: 0,
                message: "LAMMPS dump lacks 'type' column; cannot resolve elements without explicit topology".to_string(),
            }
        })?;
        let mut missing = BTreeMap::<u32, usize>::new();
        let mut out = Vec::with_capacity(types.len());
        for &t in types {
            if let Some(el) = type_map.get(t) {
                out.push(el);
            } else {
                *missing.entry(t).or_insert(0) += 1;
            }
        }
        if !missing.is_empty() {
            let desc: Vec<String> = missing
                .into_iter()
                .map(|(t, cnt)| format!("type {t} ({cnt} atoms)"))
                .collect();
            return Err(CompatError::InvalidFormat {
                format: "LAMMPS",
                line: 0,
                message: format!(
                    "Unmapped LAMMPS atom types (never assumed to be atomic numbers): {}",
                    desc.join(", ")
                ),
            });
        }
        Ok(out)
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

/// 解析 LAMMPS dump 轨迹文本（F7-02 / P6-06 契约公开函数）
pub fn read_lammpstrj(content: &str) -> Result<LammpsTrajectory, CompatError> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut lines = trimmed.lines().enumerate().peekable();
    let mut frames = Vec::new();
    let mut system_atom_count: Option<usize> = None;
    let mut canonical_ids: Option<Vec<usize>> = None;
    let mut canonical_types: Option<Vec<u32>> = None;

    while lines.peek().is_some() {
        // 1. ITEM: TIMESTEP
        let (hdr_idx, header_line) = match lines.next() {
            Some(l) => l,
            None => break,
        };
        let t_hdr = header_line.trim();
        if t_hdr.is_empty() {
            continue;
        }
        if !t_hdr.starts_with("ITEM: TIMESTEP") {
            return Err(CompatError::InvalidFormat {
                format: "LAMMPS",
                line: hdr_idx + 1,
                message: format!("Expected 'ITEM: TIMESTEP', found '{t_hdr}'"),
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
                message: format!("Invalid timestep value '{}': {e}", step_str.trim()),
            })?;

        // 2. ITEM: NUMBER OF ATOMS
        let (na_hdr_idx, natoms_hdr) = lines.next().ok_or(CompatError::TruncatedData {
            format: "LAMMPS",
            expected: "ITEM: NUMBER OF ATOMS header".to_string(),
            found: "EOF".to_string(),
        })?;
        if !natoms_hdr.trim().starts_with("ITEM: NUMBER OF ATOMS") {
            return Err(CompatError::InvalidFormat {
                format: "LAMMPS",
                line: na_hdr_idx + 1,
                message: format!(
                    "Expected 'ITEM: NUMBER OF ATOMS', found '{}'",
                    natoms_hdr.trim()
                ),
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
                message: format!("Invalid atom count '{}': {e}", natom_str.trim()),
            })?;

        if natoms == 0 {
            return Err(CompatError::InvalidFormat {
                format: "LAMMPS",
                line: natom_line_idx + 1,
                message: "Atom count in frame cannot be 0".to_string(),
            });
        }
        if natoms > content.len() / 5 + 1 {
            return Err(CompatError::TruncatedData {
                format: "LAMMPS",
                expected: format!("{natoms} atom rows"),
                found: format!("input buffer of {} bytes", content.len()),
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

        // 3. ITEM: BOX BOUNDS (orthogonal or triclinic xy xz yz)
        let (box_hdr_idx, box_hdr) = lines.next().ok_or(CompatError::TruncatedData {
            format: "LAMMPS",
            expected: "ITEM: BOX BOUNDS header".to_string(),
            found: "EOF".to_string(),
        })?;
        let box_hdr_trimmed = box_hdr.trim();
        if !box_hdr_trimmed.starts_with("ITEM: BOX BOUNDS") {
            return Err(CompatError::InvalidFormat {
                format: "LAMMPS",
                line: box_hdr_idx + 1,
                message: format!("Expected 'ITEM: BOX BOUNDS', found '{box_hdr_trimmed}'"),
            });
        }
        let is_triclinic = box_hdr_trimmed.contains("xy")
            && box_hdr_trimmed.contains("xz")
            && box_hdr_trimmed.contains("yz");

        let mut b_lo = [0.0f64; 3];
        let mut b_hi = [0.0f64; 3];
        let mut tilts = [0.0f64; 3]; // [xy, xz, yz]

        for i in 0..3 {
            let (bline_idx, bline) = lines.next().ok_or(CompatError::TruncatedData {
                format: "LAMMPS",
                expected: format!("Box bound row {}", i + 1),
                found: "EOF".to_string(),
            })?;
            let parts: Vec<&str> = bline.split_whitespace().collect();
            let need = if is_triclinic { 3 } else { 2 };
            if parts.len() < need {
                return Err(CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: bline_idx + 1,
                    message: format!(
                        "Expected at least {need} box bound values, found '{}'",
                        bline.trim()
                    ),
                });
            }
            b_lo[i] = parse_finite_f64(parts[0], bline_idx + 1, "box_lo")?;
            b_hi[i] = parse_finite_f64(parts[1], bline_idx + 1, "box_hi")?;
            if is_triclinic {
                tilts[i] = parse_finite_f64(parts[2], bline_idx + 1, "tilt")?;
            }
        }

        // Convert LAMMPS bounding box to true origin & triclinic lattice vectors [a, b, c]
        let (origin, lattice) = if is_triclinic {
            let (xy, xz, yz) = (tilts[0], tilts[1], tilts[2]);
            let xlo = b_lo[0] - 0.0f64.min(xy).min(xz).min(xy + xz);
            let xhi = b_hi[0] - 0.0f64.max(xy).max(xz).max(xy + xz);
            let ylo = b_lo[1] - 0.0f64.min(yz);
            let yhi = b_hi[1] - 0.0f64.max(yz);
            let zlo = b_lo[2];
            let zhi = b_hi[2];
            (
                [xlo, ylo, zlo],
                [
                    [xhi - xlo, 0.0, 0.0],
                    [xy, yhi - ylo, 0.0],
                    [xz, yz, zhi - zlo],
                ],
            )
        } else {
            (
                [b_lo[0], b_lo[1], b_lo[2]],
                [
                    [b_hi[0] - b_lo[0], 0.0, 0.0],
                    [0.0, b_hi[1] - b_lo[1], 0.0],
                    [0.0, 0.0, b_hi[2] - b_lo[2]],
                ],
            )
        };
        let unit_cell = unit_cell_from_lattice_angstrom(lattice);

        // 4. ITEM: ATOMS <dynamic columns>
        let (atoms_hdr_idx, atoms_hdr) = lines.next().ok_or(CompatError::TruncatedData {
            format: "LAMMPS",
            expected: "ITEM: ATOMS header".to_string(),
            found: "EOF".to_string(),
        })?;
        let atoms_hdr_trimmed = atoms_hdr.trim();
        if !atoms_hdr_trimmed.starts_with("ITEM: ATOMS") {
            return Err(CompatError::InvalidFormat {
                format: "LAMMPS",
                line: atoms_hdr_idx + 1,
                message: format!("Expected 'ITEM: ATOMS', found '{atoms_hdr_trimmed}'"),
            });
        }
        let col_names: Vec<&str> = atoms_hdr_trimmed.split_whitespace().skip(2).collect();

        let id_col = col_names
            .iter()
            .position(|&s| s == "id")
            .ok_or_else(|| CompatError::InvalidFormat {
                format: "LAMMPS",
                line: atoms_hdr_idx + 1,
                message: format!(
                    "ITEM: ATOMS header must contain 'id' column for frame alignment; found '{atoms_hdr_trimmed}'"
                ),
            })?;
        let type_col = col_names.iter().position(|&s| s == "type");

        let (x_col, y_col, z_col, is_scaled) = if let (Some(xc), Some(yc), Some(zc)) = (
            col_names.iter().position(|&s| s == "x" || s == "xu"),
            col_names.iter().position(|&s| s == "y" || s == "yu"),
            col_names.iter().position(|&s| s == "z" || s == "zu"),
        ) {
            (xc, yc, zc, false)
        } else if let (Some(xc), Some(yc), Some(zc)) = (
            col_names.iter().position(|&s| s == "xs" || s == "xsu"),
            col_names.iter().position(|&s| s == "ys" || s == "ysu"),
            col_names.iter().position(|&s| s == "zs" || s == "zsu"),
        ) {
            (xc, yc, zc, true)
        } else {
            return Err(CompatError::InvalidFormat {
                format: "LAMMPS",
                line: atoms_hdr_idx + 1,
                message: format!(
                    "ITEM: ATOMS header missing consistent coordinate columns (x/y/z, xu/yu/zu, xs/ys/zs, or xsu/ysu/zsu): '{atoms_hdr_trimmed}'"
                ),
            });
        };

        let max_needed = id_col
            .max(x_col)
            .max(y_col)
            .max(z_col)
            .max(type_col.unwrap_or(0));

        // 5. Read atom rows, guard against duplicate IDs, and align by ID
        let mut atom_entries: Vec<(usize, Option<u32>, [f32; 3])> = Vec::with_capacity(natoms);
        let mut seen_ids = HashSet::with_capacity(natoms);
        for i in 0..natoms {
            let (aline_idx, aline) = lines.next().ok_or(CompatError::TruncatedData {
                format: "LAMMPS",
                expected: format!("{natoms} atom coordinate rows"),
                found: format!("{i} rows before EOF"),
            })?;
            let tokens: Vec<&str> = aline.split_whitespace().collect();
            if tokens.len() <= max_needed {
                return Err(CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: aline_idx + 1,
                    message: format!("Atom line has insufficient tokens: '{}'", aline.trim()),
                });
            }

            let id = tokens[id_col]
                .parse::<usize>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: aline_idx + 1,
                    message: format!("Invalid atom ID '{}': {e}", tokens[id_col]),
                })?;
            if !seen_ids.insert(id) {
                return Err(CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: aline_idx + 1,
                    message: format!("Duplicate atom ID {id} in frame {}", frames.len()),
                });
            }

            let atom_type = if let Some(tc) = type_col {
                Some(
                    tokens[tc]
                        .parse::<u32>()
                        .map_err(|e| CompatError::InvalidFormat {
                            format: "LAMMPS",
                            line: aline_idx + 1,
                            message: format!("Invalid atom type '{}': {e}", tokens[tc]),
                        })?,
                )
            } else {
                None
            };

            let raw_x = parse_finite_f64(tokens[x_col], aline_idx + 1, "X")?;
            let raw_y = parse_finite_f64(tokens[y_col], aline_idx + 1, "Y")?;
            let raw_z = parse_finite_f64(tokens[z_col], aline_idx + 1, "Z")?;

            let pos = if is_scaled {
                let cx = origin[0]
                    + raw_x * lattice[0][0]
                    + raw_y * lattice[1][0]
                    + raw_z * lattice[2][0];
                let cy = origin[1]
                    + raw_x * lattice[0][1]
                    + raw_y * lattice[1][1]
                    + raw_z * lattice[2][1];
                let cz = origin[2]
                    + raw_x * lattice[0][2]
                    + raw_y * lattice[1][2]
                    + raw_z * lattice[2][2];
                [cx as f32, cy as f32, cz as f32]
            } else {
                [raw_x as f32, raw_y as f32, raw_z as f32]
            };

            atom_entries.push((id, atom_type, pos));
        }

        // Strict canonical alignment by atom ID (independent of row order)
        atom_entries.sort_by_key(|&(id, _, _)| id);

        let frame_ids: Vec<usize> = atom_entries.iter().map(|&(id, _, _)| id).collect();
        if let Some(ref expected_ids) = canonical_ids {
            if &frame_ids != expected_ids {
                return Err(CompatError::InvalidFormat {
                    format: "LAMMPS",
                    line: atoms_hdr_idx + 1,
                    message: format!(
                        "Frame {} atom ID set differs from frame 0; cannot safely remap trajectory",
                        frames.len()
                    ),
                });
            }
        } else {
            canonical_ids = Some(frame_ids);
            if type_col.is_some() {
                canonical_types = Some(
                    atom_entries
                        .iter()
                        .map(|&(_, ty, _)| ty.unwrap_or(0))
                        .collect(),
                );
            }
        }

        let positions: Vec<[f32; 3]> = atom_entries.into_iter().map(|(_, _, pos)| pos).collect();
        let time_ps = step as f64 * 0.001;
        frames.push(TrajectoryFrame::new(step, time_ps, positions, unit_cell));
    }

    if frames.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let atom_count = system_atom_count.unwrap_or(0);
    Ok(LammpsTrajectory {
        frames,
        atom_count,
        title: "LAMMPS Dump Trajectory".to_string(),
        atom_ids: canonical_ids.unwrap_or_default(),
        atom_types: canonical_types,
    })
}

fn parse_finite_f64(tok: &str, line: usize, field: &str) -> Result<f64, CompatError> {
    let v = tok.parse::<f64>().map_err(|e| CompatError::InvalidFormat {
        format: "LAMMPS",
        line,
        message: format!("Invalid {field} '{tok}': {e}"),
    })?;
    if !v.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "LAMMPS",
            line,
            message: format!("Non-finite {field} '{tok}'"),
        });
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_science::trajectory::Trajectory;

    const ORTHOGONAL: &str = "ITEM: TIMESTEP\n0\nITEM: NUMBER OF ATOMS\n3\nITEM: BOX BOUNDS pp pp pp\n0.0 10.0\n0.0 20.0\n0.0 30.0\nITEM: ATOMS z id type x y\n3.0 3 2 1.0 2.0\n1.0 1 1 3.0 4.0\n2.0 2 2 5.0 6.0\nITEM: TIMESTEP\n10\nITEM: NUMBER OF ATOMS\n3\nITEM: BOX BOUNDS pp pp pp\n0.0 10.0\n0.0 20.0\n0.0 30.0\nITEM: ATOMS id type xu yu zu\n1 1 7.0 8.0 9.0\n2 2 10.0 11.0 12.0\n3 2 13.0 14.0 15.0\n";

    fn assert_close(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1.0e-5, "{actual} != {expected}");
    }

    #[test]
    fn parses_dynamic_columns_and_remaps_atom_ids_across_frames() {
        let mut trajectory = read_lammpstrj(ORTHOGONAL).expect("valid orthogonal dump");
        assert_eq!(trajectory.frame_count(), 2);
        assert_eq!(trajectory.atom_count(), 3);
        assert_eq!(trajectory.atom_ids(), &[1, 2, 3]);
        assert_eq!(trajectory.atom_types(), Some(&[1, 2, 2][..]));

        let first = trajectory.frame(0).expect("first frame");
        assert_eq!(first.step, 0);
        assert_eq!(first.time_ps, 0.0);
        assert_eq!(first.positions.len(), 3);
        assert_eq!(first.positions[0], [3.0, 4.0, 1.0]);
        assert_eq!(first.positions[2], [1.0, 2.0, 3.0]);

        let second = trajectory.frame(1).expect("second frame");
        assert_eq!(second.step, 10);
        assert_eq!(second.time_ps, 0.01);
        assert_eq!(second.positions, vec![[7.0, 8.0, 9.0], [10.0, 11.0, 12.0], [13.0, 14.0, 15.0]]);
        assert!(second.cell.is_some());
    }

    #[test]
    fn converts_triclinic_tilts_and_scaled_coordinates_at_boundaries() {
        let dump = "ITEM: TIMESTEP\n4\nITEM: NUMBER OF ATOMS\n3\nITEM: BOX BOUNDS xy xz yz pp pp pp\n-2.0 13.0 -2.0\n-1.0 8.5 -0.5\n1.0 7.0 0.5\nITEM: ATOMS id type xs ys zs\n3 2 1.0 1.0 1.0\n1 1 0.0 0.0 0.0\n2 1 0.5 0.5 0.5\n";
        let mut trajectory = read_lammpstrj(dump).expect("valid triclinic dump");
        let frame = trajectory.frame(0).expect("triclinic frame");
        let cell = frame.cell.expect("triclinic cell");

        // The bounding-box correction gives origin [0.5, -1, 1] and vectors
        // a=[12.5,0,0], b=[-2,9,0], c=[-0.5,0.5,6].
        assert_close(cell.a as f32, 12.5);
        assert_close(cell.b as f32, (-2.0f64).hypot(9.0) as f32);
        assert_close(cell.c as f32, (0.5f64 * 0.5 + 0.5 * 0.5 + 36.0).sqrt() as f32);
        assert_eq!(frame.positions[0], [0.5, -1.0, 1.0]);
        assert_eq!(frame.positions[2], [10.5, 8.5, 7.0]);
        assert_eq!(frame.positions[1], [5.5, 3.75, 4.0]);
    }

    #[test]
    fn distinguishes_scaled_and_unwrapped_coordinates() {
        let scaled = "ITEM: TIMESTEP\n0\nITEM: NUMBER OF ATOMS\n1\nITEM: BOX BOUNDS pp pp pp\n-1.0 9.0\n2.0 12.0\n3.0 13.0\nITEM: ATOMS id xs ys zs\n1 0.25 0.5 0.75\n";
        let unwrapped = "ITEM: TIMESTEP\n0\nITEM: NUMBER OF ATOMS\n1\nITEM: BOX BOUNDS pp pp pp\n-1.0 9.0\n2.0 12.0\n3.0 13.0\nITEM: ATOMS id xsu ysu zsu\n1 2.25 -0.5 1.75\n";

        let mut scaled_trajectory = read_lammpstrj(scaled).expect("scaled coordinates");
        let mut unwrapped_trajectory = read_lammpstrj(unwrapped).expect("unwrapped scaled coordinates");
        assert_eq!(
            scaled_trajectory.frame(0).expect("scaled frame").positions[0],
            [1.5, 7.0, 10.5]
        );
        assert_eq!(
            unwrapped_trajectory.frame(0).expect("unwrapped frame").positions[0],
            [21.5, -3.0, 20.5]
        );
    }

    #[test]
    fn resolves_explicit_element_mapping_and_rejects_implicit_or_partial_mapping() {
        let trajectory = read_lammpstrj(ORTHOGONAL).expect("typed dump");
        let mut map = LammpsTypeMap::new();
        map.insert_symbol(1, "C").expect("carbon mapping");
        map.insert_symbol(2, "Cl").expect("chlorine mapping");
        let elements = trajectory.resolve_elements(&map).expect("complete mapping");
        assert_eq!(elements.iter().map(|element| element.atomic_number()).collect::<Vec<_>>(), vec![6, 17, 17]);

        let mut partial = LammpsTypeMap::new();
        partial.insert(1, ElementIndex::from_symbol_checked("N").expect("nitrogen"));
        let error = trajectory.resolve_elements(&partial).expect_err("partial mapping");
        assert!(error.to_string().contains("type 2"));
        assert!(LammpsTypeMap::new().insert_symbol(1, "NotAnElement").is_err());

        let no_type = ORTHOGONAL.replace("z id type x y", "z id x y");
        let no_type_trajectory = read_lammpstrj(&no_type).expect("untagged dump");
        let error = no_type_trajectory
            .resolve_elements(&map)
            .expect_err("missing type column");
        assert!(error.to_string().contains("lacks 'type' column"));
    }

    #[test]
    fn rejects_empty_malformed_truncated_and_inconsistent_input() {
        assert!(matches!(read_lammpstrj(" \n\t"), Err(CompatError::EmptyContent)));
        assert!(read_lammpstrj("ITEM: TIMESTEP\n0\n").is_err());
        assert!(read_lammpstrj(&ORTHOGONAL.replace("3\nITEM: BOX BOUNDS", "0\nITEM: BOX BOUNDS")).is_err());
        assert!(read_lammpstrj(&ORTHOGONAL.replace("3.0 3 2 1.0 2.0", "3.0 1 2 1.0 2.0")).is_err());
        assert!(read_lammpstrj(&ORTHOGONAL.replace("3.0 3 2 1.0 2.0", "3.0 3 2 NaN 2.0")).is_err());
        assert!(read_lammpstrj(&ORTHOGONAL.replace("13.0 14.0 15.0", "13.0 14.0")).is_err());
        assert!(read_lammpstrj(&ORTHOGONAL.replace("1 1 7.0 8.0 9.0", "1 1 7.0 8.0 9.0\n1 2 10.0 11.0 12.0")).is_err());
    }

    #[test]
    fn enforces_frame_boundary_invariants() {
        let mut trajectory = read_lammpstrj(ORTHOGONAL).expect("valid dump");
        assert!(matches!(trajectory.frame(2), Err(TrajectoryError::FrameOutOfBounds { index: 2, total: 2 })));

        let changed_id = ORTHOGONAL.replace("3 2 13.0 14.0 15.0", "4 2 13.0 14.0 15.0");
        let error = read_lammpstrj(&changed_id).expect_err("changed atom ID set");
        assert!(error.to_string().contains("atom ID set differs"));
    }
}
