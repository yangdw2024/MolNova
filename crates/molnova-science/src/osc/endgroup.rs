//! OSC Endgroup Conformation and Stacking Analysis (F6-03)
//!
//! 有机非富勒烯受体分子 (如 Y6, FClFCl) 端基 (Endgroup, 如 IC-2F, INCN) 取向与堆叠分析：
//! - 端基质心位置、取向矢量与偶极/主轴倾角
//! - 受体分子间端基-端基堆积间距 (Endgroup Stacking Distance)
//! - 周期性边界条件 (PBC) 最小镜像距离计算

use super::classification::OscError;
use molnova_core::molecule::Molecule;
use serde::{Deserialize, Serialize};

/// 端基定义模板
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndgroupTemplate {
    pub name: String,
    pub atom_indices: Vec<usize>,
}

/// 两个端基间的空间相互作用对
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndgroupPairResult {
    pub group_i: usize,
    pub group_j: usize,
    /// 质心间距 (单位: Å)
    pub distance: f64,
    /// 取向主轴夹角 (单位: 度)
    pub angle_deg: f64,
    /// 是否满足端基紧密堆积判据 (间距 <= 4.8 Å, 夹角 <= 35°)
    pub is_stacked: bool,
}

/// 端基分析汇总报告
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EndgroupReport {
    pub total_endgroups: usize,
    pub pairs: Vec<EndgroupPairResult>,
    pub stacked_pair_count: usize,
    pub average_distance: f64,
    pub units: String,
    pub method: String,
    pub source_hash: String,
}

/// 执行端基构型与堆积相互作用分析（F6-03 契约公开函数）
pub fn endgroup_analysis(
    mol: &Molecule,
    endgroups: &[EndgroupTemplate],
) -> Result<EndgroupReport, OscError> {
    let count = endgroups.len();
    if count == 0 {
        return Ok(EndgroupReport {
            total_endgroups: 0,
            pairs: Vec::new(),
            stacked_pair_count: 0,
            average_distance: 0.0,
            units: "Distance: Angstrom (Å), Angle: Degrees (°)".to_string(),
            method: "endgroup_centroid_principal_axis_pbc".to_string(),
            source_hash: mol
                .source_sha256
                .clone()
                .unwrap_or_else(|| "unhashed".to_string()),
        });
    }

    struct GroupInfo {
        centroid: [f64; 3],
        axis: [f64; 3],
    }

    let mut group_infos = Vec::with_capacity(count);
    let n_atoms = mol.atoms.len();

    for g in endgroups {
        if g.atom_indices.is_empty() {
            return Err(OscError::CalculationError(format!(
                "Endgroup '{}' contains 0 atom indices",
                g.name
            )));
        }

        let mut cx = 0.0;
        let mut cy = 0.0;
        let mut cz = 0.0;
        for &idx in &g.atom_indices {
            if idx >= n_atoms {
                return Err(OscError::CalculationError(format!(
                    "Endgroup atom index {} out of range ({})",
                    idx, n_atoms
                )));
            }
            cx += mol.atoms.positions[idx * 3];
            cy += mol.atoms.positions[idx * 3 + 1];
            cz += mol.atoms.positions[idx * 3 + 2];
        }

        let inv_k = 1.0 / (g.atom_indices.len() as f64);
        let center = [cx * inv_k, cy * inv_k, cz * inv_k];

        // 估计端基主轴取向（首尾原子方向或最大方差主方向）
        let axis = if g.atom_indices.len() >= 2 {
            let first_idx = g.atom_indices[0];
            let last_idx = g.atom_indices[g.atom_indices.len() - 1];
            let dx = mol.atoms.positions[last_idx * 3] - mol.atoms.positions[first_idx * 3];
            let dy = mol.atoms.positions[last_idx * 3 + 1] - mol.atoms.positions[first_idx * 3 + 1];
            let dz = mol.atoms.positions[last_idx * 3 + 2] - mol.atoms.positions[first_idx * 3 + 2];
            let len = (dx * dx + dy * dy + dz * dz).sqrt().max(1e-4);
            [dx / len, dy / len, dz / len]
        } else {
            [0.0, 1.0, 0.0]
        };

        group_infos.push(GroupInfo {
            centroid: center,
            axis,
        });
    }

    let box_size = mol.cell.as_ref().map(|c| [c.a, c.b, c.c]);
    let mut pairs = Vec::new();
    let mut stacked_count = 0;
    let mut sum_dist = 0.0;

    for i in 0..count {
        for j in i + 1..count {
            let mut dx = group_infos[j].centroid[0] - group_infos[i].centroid[0];
            let mut dy = group_infos[j].centroid[1] - group_infos[i].centroid[1];
            let mut dz = group_infos[j].centroid[2] - group_infos[i].centroid[2];

            if let Some([lx, ly, lz]) = box_size {
                if lx > 1e-4 {
                    dx -= (dx / lx).round() * lx;
                }
                if ly > 1e-4 {
                    dy -= (dy / ly).round() * ly;
                }
                if lz > 1e-4 {
                    dz -= (dz / lz).round() * lz;
                }
            }

            let dist = (dx * dx + dy * dy + dz * dz).sqrt();

            let dot_axis = (group_infos[i].axis[0] * group_infos[j].axis[0]
                + group_infos[i].axis[1] * group_infos[j].axis[1]
                + group_infos[i].axis[2] * group_infos[j].axis[2])
                .abs()
                .clamp(0.0, 1.0);
            let angle_deg = dot_axis.acos().to_degrees();

            let is_stacked = dist <= 4.8 && angle_deg <= 35.0;
            if is_stacked {
                stacked_count += 1;
            }

            pairs.push(EndgroupPairResult {
                group_i: i,
                group_j: j,
                distance: dist,
                angle_deg,
                is_stacked,
            });

            sum_dist += dist;
        }
    }

    let avg_dist = if !pairs.is_empty() {
        sum_dist / (pairs.len() as f64)
    } else {
        0.0
    };

    Ok(EndgroupReport {
        total_endgroups: count,
        pairs,
        stacked_pair_count: stacked_count,
        average_distance: avg_dist,
        units: "Distance: Angstrom (Å), Angle: Degrees (°)".to_string(),
        method: "endgroup_centroid_principal_axis_pbc".to_string(),
        source_hash: mol
            .source_sha256
            .clone()
            .unwrap_or_else(|| "unhashed".to_string()),
    })
}
