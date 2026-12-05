//! OSC Endgroup Analysis with User-Configurable Templates & Spatial Grid (P5-12)
//!
//! 非富勒烯受体端基 (如 Y6 IC-2F / INCN) 构型与堆叠分析：
//! - 支持按残基名与原子名模板提取端基 (`EndgroupAtomTemplate`)
//! - 采用空间邻域网格（支持 PBC 最小镜像）替代 O(N²) 两两扫描
//! - 堆叠距离与取向倾角阈值均由用户参数配置并记录进输出报告 (`applied_params`)

use super::classification::OscError;
use super::endgroup::{EndgroupPairResult, EndgroupTemplate};
use molnova_core::molecule::Molecule;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 用户可配置的端基提取模板（按残基名与端基原子名集合）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndgroupAtomTemplate {
    pub name: String,
    pub residue_pattern: String,
    pub atom_names: Vec<String>,
}

/// 端基堆叠判定阈值参数（可由 UI 调整并完整记入输出报告）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndgroupParams {
    /// 空间邻域搜索最大质心距离 (Å)
    pub search_cutoff_angstrom: f64,
    /// 判定端基紧密堆叠的最大质心距离 (Å)
    pub max_stack_distance_angstrom: f64,
    /// 判定端基紧密堆叠的最大取向轴无符号夹角 (°，范围 [0, 90])
    pub max_stack_angle_deg: f64,
}

impl Default for EndgroupParams {
    fn default() -> Self {
        Self {
            search_cutoff_angstrom: 6.5,
            max_stack_distance_angstrom: 4.8,
            max_stack_angle_deg: 35.0,
        }
    }
}

/// 带参数溯源与空间网格统计的端基分析报告（P5-12 契约）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndgroupGridReport {
    pub total_endgroups: usize,
    pub pairs: Vec<EndgroupPairResult>,
    pub stacked_pair_count: usize,
    pub average_distance: f64,
    pub applied_params: EndgroupParams,
    pub spatial_grid_cells_used: usize,
    pub candidate_pairs_checked: usize,
    pub units: String,
    pub method: String,
    pub source_hash: String,
}

/// 按用户配置的残基/原子名模板提取端基实例
pub fn extract_endgroups_by_templates(
    mol: &Molecule,
    templates: &[EndgroupAtomTemplate],
) -> Result<Vec<EndgroupTemplate>, OscError> {
    if mol.atoms.is_empty() {
        return Err(OscError::EmptyMolecule);
    }
    if templates.is_empty() {
        return Err(OscError::MissingRules(
            "No user-configured EndgroupAtomTemplate definitions provided".to_string(),
        ));
    }

    let mut residue_atoms: HashMap<i32, Vec<usize>> = HashMap::new();
    let mut residue_order: Vec<i32> = Vec::new();
    for (i, &r_idx) in mol
        .atoms
        .residue_indices
        .iter()
        .enumerate()
        .take(mol.atoms.len())
    {
        if !residue_atoms.contains_key(&r_idx) {
            residue_order.push(r_idx);
        }
        residue_atoms.entry(r_idx).or_default().push(i);
    }

    let mut out = Vec::new();
    for r_idx in residue_order {
        let Some(res_key) = mol.residues.get(r_idx) else {
            continue;
        };
        let res_lower = res_key.res_name.trim().to_ascii_lowercase();
        let atoms_in_res = &residue_atoms[&r_idx];

        for tmpl in templates {
            let pat = tmpl.residue_pattern.trim().to_ascii_lowercase();
            if pat.is_empty() || !(res_lower == pat || res_lower.starts_with(&pat)) {
                continue;
            }
            if tmpl.atom_names.len() < 2 {
                return Err(OscError::DegenerateRing(format!(
                    "EndgroupAtomTemplate '{}' requires at least 2 atoms to define orientation axis",
                    tmpl.name
                )));
            }
            let mut matched = Vec::with_capacity(tmpl.atom_names.len());
            for wanted in &tmpl.atom_names {
                let w_low = wanted.trim().to_ascii_lowercase();
                if let Some(&ai) = atoms_in_res.iter().find(|&&i| {
                    mol.atom_names
                        .get(mol.atoms.name_indices[i])
                        .map(|n| n.trim().to_ascii_lowercase() == w_low)
                        .unwrap_or(false)
                }) {
                    matched.push(ai);
                }
            }
            if matched.len() == tmpl.atom_names.len() {
                out.push(EndgroupTemplate {
                    name: format!("{}_{}", tmpl.name, res_key.res_seq),
                    atom_indices: matched,
                });
            }
        }
    }
    Ok(out)
}

#[inline]
fn wrap_coord(v: f64, l: f64) -> f64 {
    let m = v % l;
    if m < 0.0 { m + l } else { m }
}

/// 基于空间邻域网格与 PBC 最小镜像的端基堆叠分析（P5-12 契约）
pub fn endgroup_analysis_with_grid(
    mol: &Molecule,
    endgroups: &[EndgroupTemplate],
    params: &EndgroupParams,
) -> Result<EndgroupGridReport, OscError> {
    if !params.search_cutoff_angstrom.is_finite()
        || params.search_cutoff_angstrom <= 0.0
        || !params.max_stack_distance_angstrom.is_finite()
        || params.max_stack_distance_angstrom <= 0.0
        || !params.max_stack_angle_deg.is_finite()
        || !(0.0..=90.0).contains(&params.max_stack_angle_deg)
    {
        return Err(OscError::CalculationError(
            "Invalid EndgroupParams cutoff values".to_string(),
        ));
    }

    let source_hash = mol
        .source_sha256
        .clone()
        .unwrap_or_else(|| "unhashed".to_string());
    let count = endgroups.len();
    if count == 0 {
        return Ok(EndgroupGridReport {
            total_endgroups: 0,
            pairs: Vec::new(),
            stacked_pair_count: 0,
            average_distance: 0.0,
            applied_params: params.clone(),
            spatial_grid_cells_used: 0,
            candidate_pairs_checked: 0,
            units: "Distance: Angstrom (Å), Angle: Degrees (°)".to_string(),
            method: "spatial_neighbor_grid_endgroup_pbc".to_string(),
            source_hash,
        });
    }

    struct GroupGeom {
        centroid: [f64; 3],
        axis: [f64; 3],
    }

    let n_atoms = mol.atoms.len();
    let mut geoms = Vec::with_capacity(count);
    for g in endgroups {
        if g.atom_indices.len() < 2 {
            return Err(OscError::DegenerateRing(format!(
                "Endgroup '{}' must contain at least 2 atoms",
                g.name
            )));
        }
        let mut cx = 0.0;
        let mut cy = 0.0;
        let mut cz = 0.0;
        for &idx in &g.atom_indices {
            if idx >= n_atoms {
                return Err(OscError::CalculationError(format!(
                    "Endgroup '{}' atom index {} out of range ({})",
                    g.name, idx, n_atoms
                )));
            }
            let p = [
                mol.atoms.positions[idx * 3],
                mol.atoms.positions[idx * 3 + 1],
                mol.atoms.positions[idx * 3 + 2],
            ];
            if !p.iter().all(|v| v.is_finite()) {
                return Err(OscError::DegenerateRing(format!(
                    "Endgroup '{}' has non-finite atom coordinates",
                    g.name
                )));
            }
            cx += p[0];
            cy += p[1];
            cz += p[2];
        }
        let inv_k = 1.0 / (g.atom_indices.len() as f64);
        let centroid = [cx * inv_k, cy * inv_k, cz * inv_k];

        let first = g.atom_indices[0];
        let last = g.atom_indices[g.atom_indices.len() - 1];
        let ax = mol.atoms.positions[last * 3] - mol.atoms.positions[first * 3];
        let ay = mol.atoms.positions[last * 3 + 1] - mol.atoms.positions[first * 3 + 1];
        let az = mol.atoms.positions[last * 3 + 2] - mol.atoms.positions[first * 3 + 2];
        let axis_len = (ax * ax + ay * ay + az * az).sqrt();
        if axis_len < 1e-6 {
            return Err(OscError::DegenerateRing(format!(
                "Endgroup '{}' has degenerate zero-length orientation axis",
                g.name
            )));
        }
        geoms.push(GroupGeom {
            centroid,
            axis: [ax / axis_len, ay / axis_len, az / axis_len],
        });
    }

    let box_size = mol
        .cell
        .as_ref()
        .filter(|c| c.a > 1e-4 && c.b > 1e-4 && c.c > 1e-4)
        .map(|c| [c.a, c.b, c.c]);
    let cell_size = params
        .search_cutoff_angstrom
        .max(params.max_stack_distance_angstrom)
        .max(1.0);
    let pbc_dims = box_size.map(|[lx, ly, lz]| {
        [
            ((lx / cell_size).floor() as i32).max(1),
            ((ly / cell_size).floor() as i32).max(1),
            ((lz / cell_size).floor() as i32).max(1),
        ]
    });

    let cell_key = |c: [f64; 3]| -> (i32, i32, i32) {
        if let (Some([lx, ly, lz]), Some([nx, ny, nz])) = (box_size, pbc_dims) {
            let cx = ((wrap_coord(c[0], lx) / lx) * (nx as f64)).floor() as i32;
            let cy = ((wrap_coord(c[1], ly) / ly) * (ny as f64)).floor() as i32;
            let cz = ((wrap_coord(c[2], lz) / lz) * (nz as f64)).floor() as i32;
            (cx.rem_euclid(nx), cy.rem_euclid(ny), cz.rem_euclid(nz))
        } else {
            (
                (c[0] / cell_size).floor() as i32,
                (c[1] / cell_size).floor() as i32,
                (c[2] / cell_size).floor() as i32,
            )
        }
    };

    let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
    let mut group_cells = Vec::with_capacity(count);
    for (i, g) in geoms.iter().enumerate() {
        let k = cell_key(g.centroid);
        grid.entry(k).or_default().push(i);
        group_cells.push(k);
    }

    let mut pairs = Vec::new();
    let mut stacked_pair_count = 0usize;
    let mut sum_dist = 0.0f64;
    let mut candidate_pairs_checked = 0usize;

    for i in 0..count {
        let (gx, gy, gz) = group_cells[i];
        let mut visited: Vec<(i32, i32, i32)> = Vec::with_capacity(27);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let nk = if let Some([nx, ny, nz]) = pbc_dims {
                        (
                            (gx + dx).rem_euclid(nx),
                            (gy + dy).rem_euclid(ny),
                            (gz + dz).rem_euclid(nz),
                        )
                    } else {
                        (gx + dx, gy + dy, gz + dz)
                    };
                    if !visited.contains(&nk) {
                        visited.push(nk);
                    }
                }
            }
        }

        for nk in visited {
            let Some(bucket) = grid.get(&nk) else {
                continue;
            };
            for &j in bucket {
                if j <= i {
                    continue;
                }
                candidate_pairs_checked += 1;

                let mut dx = geoms[j].centroid[0] - geoms[i].centroid[0];
                let mut dy = geoms[j].centroid[1] - geoms[i].centroid[1];
                let mut dz = geoms[j].centroid[2] - geoms[i].centroid[2];
                if let Some([lx, ly, lz]) = box_size {
                    dx -= (dx / lx).round() * lx;
                    dy -= (dy / ly).round() * ly;
                    dz -= (dz / lz).round() * lz;
                }

                let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                if dist > params.search_cutoff_angstrom {
                    continue;
                }

                let dot_abs = (geoms[i].axis[0] * geoms[j].axis[0]
                    + geoms[i].axis[1] * geoms[j].axis[1]
                    + geoms[i].axis[2] * geoms[j].axis[2])
                    .abs()
                    .clamp(0.0, 1.0);
                let angle_deg = dot_abs.acos().to_degrees();

                let is_stacked = dist <= params.max_stack_distance_angstrom
                    && angle_deg <= params.max_stack_angle_deg;
                if is_stacked {
                    stacked_pair_count += 1;
                }
                sum_dist += dist;
                pairs.push(EndgroupPairResult {
                    group_i: i,
                    group_j: j,
                    distance: dist,
                    angle_deg,
                    is_stacked,
                });
            }
        }
    }

    let average_distance = if !pairs.is_empty() {
        sum_dist / (pairs.len() as f64)
    } else {
        0.0
    };

    Ok(EndgroupGridReport {
        total_endgroups: count,
        pairs,
        stacked_pair_count,
        average_distance,
        applied_params: params.clone(),
        spatial_grid_cells_used: grid.len(),
        candidate_pairs_checked,
        units: "Distance: Angstrom (Å), Angle: Degrees (°)".to_string(),
        method: "spatial_neighbor_grid_endgroup_pbc".to_string(),
        source_hash,
    })
}

#[cfg(test)]
mod verify_p5_12_endgroup_tests {
    use super::*;
    use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};
    use molnova_core::molecule::UnitCell;

    #[test]
    fn verify_p5_12_endgroup_templates_pbc_grid_and_custom_cutoffs() {
        let mut mol = Molecule {
            name: "Y6_Endgroups_PBC".to_string(),
            source_sha256: Some("sha256_p5_12_endgroups".to_string()),
            ..Default::default()
        };
        let ch = mol.chains.intern("A");
        let r1 = mol.residues.intern(ch, 1, ' ', "Y6");
        let r2 = mol.residues.intern(ch, 2, ' ', "Y6");
        let r3 = mol.residues.intern(ch, 3, ' ', "Y6");

        let mut buf = AtomBuffer::new(9);
        let c = ElementIndex::from_symbol("C");
        let f = ElementIndex::from_symbol("F");
        let n1 = mol.atom_names.intern("EG1");
        let n2 = mol.atom_names.intern("EG2");
        let n3 = mol.atom_names.intern("F1");

        // Endgroup 1 at z = 1.0, axis along +X
        buf.push(PositionAngstrom([0.0, 0.0, 1.0]), c, n1, r1, ch)
            .unwrap();
        buf.push(PositionAngstrom([2.0, 0.0, 1.0]), c, n2, r1, ch)
            .unwrap();
        buf.push(PositionAngstrom([4.0, 0.0, 1.0]), f, n3, r1, ch)
            .unwrap();

        // Endgroup 2 at z = 27.5 (PBC distance = 3.5 Å in 30 Å box), anti-parallel axis along -X -> unsigned angle = 0 deg
        buf.push(PositionAngstrom([4.0, 0.0, 27.5]), c, n1, r2, ch)
            .unwrap();
        buf.push(PositionAngstrom([2.0, 0.0, 27.5]), c, n2, r2, ch)
            .unwrap();
        buf.push(PositionAngstrom([0.0, 0.0, 27.5]), f, n3, r2, ch)
            .unwrap();

        // Endgroup 3 far away at (15, 15, 15)
        buf.push(PositionAngstrom([15.0, 15.0, 15.0]), c, n1, r3, ch)
            .unwrap();
        buf.push(PositionAngstrom([15.0, 17.0, 15.0]), c, n2, r3, ch)
            .unwrap();
        buf.push(PositionAngstrom([15.0, 19.0, 15.0]), f, n3, r3, ch)
            .unwrap();

        mol.atoms = buf;
        mol.cell = UnitCell::from_pdb_cryst1(30.0, 30.0, 30.0, 90.0, 90.0, 90.0);

        let tmpls = vec![EndgroupAtomTemplate {
            name: "IC2F".to_string(),
            residue_pattern: "Y6".to_string(),
            atom_names: vec!["EG1".to_string(), "EG2".to_string(), "F1".to_string()],
        }];
        let groups = extract_endgroups_by_templates(&mol, &tmpls).expect("extract endgroups");
        assert_eq!(groups.len(), 3);

        let params = EndgroupParams {
            search_cutoff_angstrom: 6.0,
            max_stack_distance_angstrom: 4.5,
            max_stack_angle_deg: 20.0,
        };
        let rep = endgroup_analysis_with_grid(&mol, &groups, &params).expect("endgroup grid");
        assert_eq!(rep.total_endgroups, 3);
        assert_eq!(rep.stacked_pair_count, 1);
        assert_eq!(rep.applied_params, params);
        assert!((rep.pairs[0].distance - 3.5).abs() < 1e-6);
        assert!(rep.pairs[0].angle_deg < 1e-4);

        // 退化端基（首尾原子重合）显式报错
        let deg_group = vec![EndgroupTemplate {
            name: "Degenerate".to_string(),
            atom_indices: vec![0, 0],
        }];
        let err = endgroup_analysis_with_grid(&mol, &deg_group, &params);
        assert!(matches!(err, Err(OscError::DegenerateRing(_))));
    }
}
