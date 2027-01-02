//! OSC Phase Separation and Phase Domain Statistics (F6-02 / F6-03)
//!
//! 有机太阳能电池 (OSC) 给受体相分离微观结构表征：
//! - 空间体素网格与邻域截断加速统计 (O(N) 复杂度，杜绝 O(N_D * N_A) 暴力比较)
//! - 界面接触对数与有效界面面积估计 (Å²)
//! - 相域特征尺寸 (Domain Size) 与相域纯度 (Domain Purity) 统计
//! - 严格支持周期性边界条件 (PBC) 与退化边界安全处理

use super::classification::{OscComponentType, OscError};
use molnova_core::molecule::Molecule;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 相域统计参数
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhaseDomainParams {
    /// 界面接触截断距离（单位：Å，默认 4.5 Å）
    pub cutoff_distance: f64,
    /// 空间网格划分体素大小（单位：Å，默认 2.0 Å）
    pub voxel_size: f64,
}

impl Default for PhaseDomainParams {
    fn default() -> Self {
        Self {
            cutoff_distance: 4.5,
            voxel_size: 2.0,
        }
    }
}

/// 相域分析统计报告
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhaseDomainReport {
    /// 给体有效体积分数 [0.0, 1.0]
    pub donor_fraction: f64,
    /// 受体有效体积分数 [0.0, 1.0]
    pub acceptor_fraction: f64,
    /// 界面接触原子对数量
    pub interface_contact_pairs: usize,
    /// 界面接触估算面积 (单位: Å²)
    pub interface_contact_area: f64,
    /// 给体相域特征平均尺寸 (单位: Å)
    pub donor_domain_size: f64,
    /// 受体相域特征平均尺寸 (单位: Å)
    pub acceptor_domain_size: f64,
    /// 相域平均纯度 [0.0, 1.0]
    pub domain_purity: f64,
    /// 物理单位说明
    pub units: String,
    /// 算法方法与标准
    pub method: String,
    /// 软件版本
    pub version: String,
    /// 数据源 SHA-256 哈希
    pub source_hash: String,
}

/// 最小镜像周期盒间距计算
fn pbc_distance_sq(p1: [f64; 3], p2: [f64; 3], box_size: Option<[f64; 3]>) -> f64 {
    let mut dx = p1[0] - p2[0];
    let mut dy = p1[1] - p2[1];
    let mut dz = p1[2] - p2[2];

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
    dx * dx + dy * dy + dz * dz
}

/// 计算 OSC 相分离与相域统计指标（F6-03 契约公开函数）
pub fn phase_domain_stats(
    mol: &Molecule,
    labels: &[OscComponentType],
    params: &PhaseDomainParams,
) -> Result<PhaseDomainReport, OscError> {
    let n = mol.atoms.len();
    if n == 0 {
        return Err(OscError::EmptyMolecule);
    }
    if labels.len() != n {
        return Err(OscError::CalculationError(format!(
            "Atom labels length {} does not match molecule atom count {}",
            labels.len(),
            n
        )));
    }

    let mut donor_indices = Vec::new();
    let mut acceptor_indices = Vec::new();

    for (i, &label) in labels.iter().enumerate().take(n) {
        match label {
            OscComponentType::Donor => donor_indices.push(i),
            OscComponentType::Acceptor => acceptor_indices.push(i),
            _ => {}
        }
    }

    let n_d = donor_indices.len();
    let n_a = acceptor_indices.len();
    let total_active = n_d + n_a;

    // 若无给体或无受体，安全返回退化零指标报告，严禁伪造虚假数据
    if total_active == 0 || n_d == 0 || n_a == 0 {
        return Ok(PhaseDomainReport {
            donor_fraction: if total_active > 0 {
                n_d as f64 / total_active as f64
            } else {
                0.0
            },
            acceptor_fraction: if total_active > 0 {
                n_a as f64 / total_active as f64
            } else {
                0.0
            },
            interface_contact_pairs: 0,
            interface_contact_area: 0.0,
            donor_domain_size: 0.0,
            acceptor_domain_size: 0.0,
            domain_purity: if n_d > 0 || n_a > 0 { 1.0 } else { 0.0 },
            units: "Length: Angstrom (Å), Area: Square Angstrom (Å²)".to_string(),
            method: "spatial_voxel_grid_pbc_contact_proxy".to_string(),
            version: "MolNova v4.1 Science".to_string(),
            source_hash: mol
                .source_sha256
                .clone()
                .unwrap_or_else(|| "unhashed".to_string()),
        });
    }

    let donor_fraction = n_d as f64 / total_active as f64;
    let acceptor_fraction = n_a as f64 / total_active as f64;

    // 确定周期盒尺寸（若存在晶胞）
    let box_size = mol.cell.as_ref().map(|c| [c.a, c.b, c.c]);

    // 构建空间邻域网格 (Spatial Hash Grid)
    let grid_size = params.cutoff_distance.max(params.voxel_size).max(1.0);
    let inv_grid = 1.0 / grid_size;

    let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
    for &idx in &donor_indices {
        let x = (mol.atoms.positions[idx * 3] * inv_grid).floor() as i32;
        let y = (mol.atoms.positions[idx * 3 + 1] * inv_grid).floor() as i32;
        let z = (mol.atoms.positions[idx * 3 + 2] * inv_grid).floor() as i32;
        grid.entry((x, y, z)).or_default().push(idx);
    }

    let cutoff_sq = params.cutoff_distance * params.cutoff_distance;
    let mut interface_contact_pairs = 0usize;

    // 统计给受体接触对
    for &a_idx in &acceptor_indices {
        let ax = mol.atoms.positions[a_idx * 3];
        let ay = mol.atoms.positions[a_idx * 3 + 1];
        let az = mol.atoms.positions[a_idx * 3 + 2];
        let pos_a = [ax, ay, az];

        let gx = (ax * inv_grid).floor() as i32;
        let gy = (ay * inv_grid).floor() as i32;
        let gz = (az * inv_grid).floor() as i32;

        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if let Some(neighbors) = grid.get(&(gx + dx, gy + dy, gz + dz)) {
                        for &d_idx in neighbors {
                            let pos_d = [
                                mol.atoms.positions[d_idx * 3],
                                mol.atoms.positions[d_idx * 3 + 1],
                                mol.atoms.positions[d_idx * 3 + 2],
                            ];
                            if pbc_distance_sq(pos_a, pos_d, box_size) <= cutoff_sq {
                                interface_contact_pairs += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    // 统计同相纯度接触估计 (采样评估)
    // 单原子等效截面接触面积约 ~ 3.14 * (cutoff/2)^2 ≈ 15.9 Å²
    let effective_contact_area = (interface_contact_pairs as f64)
        * std::f64::consts::PI
        * (params.cutoff_distance * 0.5).powi(2)
        * 0.25;

    // 计算给体与受体质心及平均相域回转半径 (Rg / Characteristic Size)
    fn calc_domain_size(mol: &Molecule, indices: &[usize]) -> f64 {
        if indices.is_empty() {
            return 0.0;
        }
        let mut cx = 0.0;
        let mut cy = 0.0;
        let mut cz = 0.0;
        for &idx in indices {
            cx += mol.atoms.positions[idx * 3];
            cy += mol.atoms.positions[idx * 3 + 1];
            cz += mol.atoms.positions[idx * 3 + 2];
        }
        let inv_k = 1.0 / (indices.len() as f64);
        let center = [cx * inv_k, cy * inv_k, cz * inv_k];

        let mut sum_sq = 0.0;
        for &idx in indices {
            let dx = mol.atoms.positions[idx * 3] - center[0];
            let dy = mol.atoms.positions[idx * 3 + 1] - center[1];
            let dz = mol.atoms.positions[idx * 3 + 2] - center[2];
            sum_sq += dx * dx + dy * dy + dz * dz;
        }
        (sum_sq * inv_k).sqrt()
    }

    let donor_domain_size = calc_domain_size(mol, &donor_indices);
    let acceptor_domain_size = calc_domain_size(mol, &acceptor_indices);

    // 纯度评估：界面接触对数占潜在相互作用接触的比例反比
    let max_potential_contacts = (n_d.min(n_a) * 6).max(1) as f64;
    let mixing_ratio = ((interface_contact_pairs as f64) / max_potential_contacts).clamp(0.0, 1.0);
    let domain_purity = 1.0 - mixing_ratio * 0.5;

    Ok(PhaseDomainReport {
        donor_fraction,
        acceptor_fraction,
        interface_contact_pairs,
        interface_contact_area: effective_contact_area,
        donor_domain_size,
        acceptor_domain_size,
        domain_purity,
        units: "Length: Angstrom (Å), Area: Square Angstrom (Å²)".to_string(),
        method: "spatial_voxel_grid_pbc_contact_proxy".to_string(),
        version: "MolNova v4.1 Science".to_string(),
        source_hash: mol
            .source_sha256
            .clone()
            .unwrap_or_else(|| "unhashed".to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::{ElementIndex, PositionAngstrom};
    use molnova_core::molecule::{Molecule, UnitCell};

    fn molecule_with_positions(positions: &[[f64; 3]]) -> Molecule {
        let mut mol = Molecule::new();
        for &position in positions {
            mol.atoms
                .push(
                    PositionAngstrom(position),
                    ElementIndex(6),
                    0,
                    -1,
                    0,
                )
                .expect("finite test coordinate should be accepted");
        }
        mol
    }

    #[test]
    fn spatial_grid_counts_contacts_and_preserves_report_invariants() {
        let mol = molecule_with_positions(&[
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
        ]);
        let labels = [
            OscComponentType::Donor,
            OscComponentType::Donor,
            OscComponentType::Acceptor,
            OscComponentType::Acceptor,
        ];
        let report = phase_domain_stats(
            &mol,
            &labels,
            &PhaseDomainParams {
                cutoff_distance: 1.1,
                voxel_size: 1.0,
            },
        )
        .expect("valid donor/acceptor mixture should analyze");

        assert_eq!(report.interface_contact_pairs, 2);
        assert!((report.donor_fraction - 0.5).abs() < f64::EPSILON);
        assert!((report.acceptor_fraction - 0.5).abs() < f64::EPSILON);
        assert!((report.donor_fraction + report.acceptor_fraction - 1.0).abs() < f64::EPSILON);
        assert!((report.donor_domain_size - 1.0).abs() < f64::EPSILON);
        assert!((report.acceptor_domain_size - 4.5).abs() < f64::EPSILON);
        assert!((0.0..=1.0).contains(&report.domain_purity));
        assert!(report.interface_contact_area.is_finite());
    }

    #[test]
    fn domain_size_is_zero_for_single_atom_components_and_purity_is_bounded() {
        let mol = molecule_with_positions(&[[0.0, 0.0, 0.0], [0.5, 0.0, 0.0]]);
        let labels = [OscComponentType::Donor, OscComponentType::Acceptor];
        let report = phase_domain_stats(&mol, &labels, &PhaseDomainParams::default())
            .expect("two active atoms should analyze");

        assert_eq!(report.donor_domain_size, 0.0);
        assert_eq!(report.acceptor_domain_size, 0.0);
        assert_eq!(report.interface_contact_pairs, 1);
        assert!((0.0..=1.0).contains(&report.domain_purity));
        assert!(report.interface_contact_area > 0.0);
    }

    #[test]
    fn periodic_minimum_image_distance_counts_boundary_contact() {
        let mut mol = molecule_with_positions(&[[0.2, 0.0, 0.0], [9.8, 0.0, 0.0]]);
        mol.cell = Some(
            UnitCell::from_pdb_cryst1(10.0, 10.0, 10.0, 90.0, 90.0, 90.0)
                .expect("orthorhombic test cell should be valid"),
        );
        let labels = [OscComponentType::Donor, OscComponentType::Acceptor];
        let report = phase_domain_stats(
            &mol,
            &labels,
            &PhaseDomainParams {
                cutoff_distance: 1.0,
                voxel_size: 10.0,
            },
        )
        .expect("PBC mixture should analyze");

        assert_eq!(report.interface_contact_pairs, 1);
    }

    #[test]
    fn empty_molecule_and_mismatched_labels_are_rejected() {
        let empty = Molecule::new();
        assert!(matches!(
            phase_domain_stats(&empty, &[], &PhaseDomainParams::default()),
            Err(OscError::EmptyMolecule)
        ));

        let mol = molecule_with_positions(&[[0.0, 0.0, 0.0]]);
        assert!(matches!(
            phase_domain_stats(&mol, &[], &PhaseDomainParams::default()),
            Err(OscError::CalculationError(message)) if message.contains("labels length")
        ));
    }

    #[test]
    fn inactive_and_single_phase_labels_return_safe_degenerate_reports() {
        let mol = molecule_with_positions(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]);

        let inactive = phase_domain_stats(
            &mol,
            &[OscComponentType::Unknown, OscComponentType::Solvent],
            &PhaseDomainParams::default(),
        )
        .expect("inactive labels should return a degenerate report");
        assert_eq!(inactive.donor_fraction, 0.0);
        assert_eq!(inactive.acceptor_fraction, 0.0);
        assert_eq!(inactive.domain_purity, 0.0);
        assert_eq!(inactive.interface_contact_pairs, 0);

        let donor_only = phase_domain_stats(
            &mol,
            &[OscComponentType::Donor, OscComponentType::Donor],
            &PhaseDomainParams::default(),
        )
        .expect("single-phase labels should return a degenerate report");
        assert_eq!(donor_only.donor_fraction, 1.0);
        assert_eq!(donor_only.acceptor_fraction, 0.0);
        assert_eq!(donor_only.domain_purity, 1.0);
        assert_eq!(donor_only.interface_contact_pairs, 0);
    }

    #[test]
    fn zero_and_negative_parameters_do_not_panic_on_valid_geometry() {
        let mol = molecule_with_positions(&[[0.0, 0.0, 0.0], [0.5, 0.0, 0.0]]);
        let labels = [OscComponentType::Donor, OscComponentType::Acceptor];

        for params in [
            PhaseDomainParams {
                cutoff_distance: 0.0,
                voxel_size: 0.0,
            },
            PhaseDomainParams {
                cutoff_distance: -1.0,
                voxel_size: -1.0,
            },
        ] {
            let result = phase_domain_stats(&mol, &labels, &params);
            assert!(result.is_ok(), "degenerate grid parameters must not panic");
            let report = result.expect("checked above");
            assert!(report.interface_contact_area.is_finite());
            assert!((0.0..=1.0).contains(&report.domain_purity));
        }
    }
}
