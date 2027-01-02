//! OSC Pi-Pi Stacking Analysis (F6-03)
//!
//! 共轭分子芳香环 π-π 堆叠几何识别与统计：
//! - 计算环质心、Newell 鲁棒法线向量与退化几何防护
//! - 计算质心间距、面面垂直间距 (Face Distance)、侧向滑移偏移 (Lateral Offset)
//! - 分类：面面平行堆叠 (Face-to-Face) 与 边缘对表面 T-型堆叠 (Edge-to-Face)
//! - 周期性边界条件 (PBC) 最小镜像校正

use super::classification::{OscComponentType, OscError};
use molnova_core::molecule::Molecule;
use serde::{Deserialize, Serialize};

/// 芳香环几何定义
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AromaticRing {
    pub ring_id: usize,
    /// 组成环的原子索引 (至少 3 个点，典型为 5 元环或 6 元环)
    pub atom_indices: Vec<usize>,
    /// 环几何质心
    pub centroid: [f64; 3],
    /// 环法线单位向量
    pub normal: [f64; 3],
    /// 环所属组分类型 (给体/受体)
    pub component_type: OscComponentType,
}

impl AromaticRing {
    /// 从分子坐标与原子索引集合构造芳香环几何
    pub fn from_indices(
        ring_id: usize,
        atom_indices: &[usize],
        mol: &Molecule,
        component_type: OscComponentType,
    ) -> Result<Self, OscError> {
        if atom_indices.len() < 3 {
            return Err(OscError::DegenerateRing(format!(
                "Ring {} has fewer than 3 atoms ({})",
                ring_id,
                atom_indices.len()
            )));
        }

        let n = atom_indices.len();
        let mut cx = 0.0;
        let mut cy = 0.0;
        let mut cz = 0.0;

        let mut points = Vec::with_capacity(n);
        for &idx in atom_indices {
            if idx >= mol.atoms.len() {
                return Err(OscError::CalculationError(format!(
                    "Ring atom index {} out of bounds ({})",
                    idx,
                    mol.atoms.len()
                )));
            }
            let p = [
                mol.atoms.positions[idx * 3],
                mol.atoms.positions[idx * 3 + 1],
                mol.atoms.positions[idx * 3 + 2],
            ];
            cx += p[0];
            cy += p[1];
            cz += p[2];
            points.push(p);
        }

        let inv_n = 1.0 / (n as f64);
        let centroid = [cx * inv_n, cy * inv_n, cz * inv_n];

        // Newell 算法计算多边形拟合平面法线
        let mut nx = 0.0;
        let mut ny = 0.0;
        let mut nz = 0.0;

        for i in 0..n {
            let curr = points[i];
            let next = points[(i + 1) % n];

            nx += (curr[1] - next[1]) * (curr[2] + next[2]);
            ny += (curr[2] - next[2]) * (curr[0] + next[0]);
            nz += (curr[0] - next[0]) * (curr[1] + next[1]);
        }

        let len = (nx * nx + ny * ny + nz * nz).sqrt();
        if len < 1e-6 {
            return Err(OscError::DegenerateRing(format!(
                "Ring {} vertices are collinear or degenerate; normal length < 1e-6",
                ring_id
            )));
        }

        let normal = [nx / len, ny / len, nz / len];

        Ok(Self {
            ring_id,
            atom_indices: atom_indices.to_vec(),
            centroid,
            normal,
            component_type,
        })
    }
}

/// π-π 堆叠类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PiStackingType {
    /// 平行/错位面面堆叠 (Face-to-Face / Parallel Displaced)
    FaceToFace,
    /// 垂直/T-型边面堆叠 (Edge-to-Face / T-shaped)
    EdgeToFace,
}

/// 检出的 π-π 堆叠对几何参数
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PiStackingPair {
    pub ring_i: usize,
    pub ring_j: usize,
    /// 质心间距 (单位: Å)
    pub centroid_distance: f64,
    /// 面面垂直距离 (单位: Å)
    pub face_distance: f64,
    /// 侧向横向滑移偏移量 (单位: Å)
    pub lateral_offset: f64,
    /// 两平面法线夹角 (单位: 度，范围 [0.0, 90.0])
    pub angle_degrees: f64,
    /// 堆叠分类
    pub stacking_type: PiStackingType,
}

/// π-π 堆叠识别几何阈值参数
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PiStackingParams {
    /// 质心最大截断距离（单位：Å，默认 5.5 Å）
    pub max_centroid_distance: f64,
    /// 面面垂直最大间距（单位：Å，默认 4.2 Å）
    pub max_face_distance: f64,
    /// 侧向滑移最大偏移（单位：Å，默认 2.5 Å）
    pub max_lateral_offset: f64,
    /// 平行堆叠最大法向夹角阈值（单位：度，默认 30.0°）
    pub parallel_angle_cutoff: f64,
}

impl Default for PiStackingParams {
    fn default() -> Self {
        Self {
            max_centroid_distance: 5.5,
            max_face_distance: 4.2,
            max_lateral_offset: 2.5,
            parallel_angle_cutoff: 30.0,
        }
    }
}

/// π-π 堆叠分析报告
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PiStackingReport {
    pub total_rings_analyzed: usize,
    pub stacking_pairs: Vec<PiStackingPair>,
    pub face_to_face_count: usize,
    pub edge_to_face_count: usize,
    pub average_face_distance: f64,
    pub units: String,
    pub method: String,
    pub source_hash: String,
}

/// 识别与分析分子体系中的 π-π 堆叠几何（F6-03 契约公开函数）
pub fn pi_stacking(
    mol: &Molecule,
    rings: &[AromaticRing],
    params: &PiStackingParams,
) -> Result<PiStackingReport, OscError> {
    let ring_count = rings.len();
    if ring_count < 2 {
        return Ok(PiStackingReport {
            total_rings_analyzed: ring_count,
            stacking_pairs: Vec::new(),
            face_to_face_count: 0,
            edge_to_face_count: 0,
            average_face_distance: 0.0,
            units: "Distance: Angstrom (Å), Angle: Degrees (°)".to_string(),
            method: "centroid_normal_vector_geometry".to_string(),
            source_hash: mol
                .source_sha256
                .clone()
                .unwrap_or_else(|| "unhashed".to_string()),
        });
    }

    let box_size = mol.cell.as_ref().map(|c| [c.a, c.b, c.c]);
    let mut pairs = Vec::new();
    let mut face_to_face_count = 0;
    let mut edge_to_face_count = 0;
    let mut sum_face_dist = 0.0;

    for i in 0..ring_count {
        let r1 = &rings[i];
        for r2 in rings.iter().take(ring_count).skip(i + 1) {
            // 质心差向量并应用 PBC 最小镜像
            let mut dx = r2.centroid[0] - r1.centroid[0];
            let mut dy = r2.centroid[1] - r1.centroid[1];
            let mut dz = r2.centroid[2] - r1.centroid[2];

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

            let d_cen = (dx * dx + dy * dy + dz * dz).sqrt();
            if d_cen > params.max_centroid_distance || d_cen < 0.1 {
                continue;
            }

            // 计算两环法线夹角（取锐角 [0, 90]）
            let dot_norm = (r1.normal[0] * r2.normal[0]
                + r1.normal[1] * r2.normal[1]
                + r1.normal[2] * r2.normal[2])
                .abs()
                .clamp(0.0, 1.0);
            let angle_deg = dot_norm.acos().to_degrees();

            // 面面垂直距离 (取在两个法向投影的均值)
            let proj1 = (dx * r1.normal[0] + dy * r1.normal[1] + dz * r1.normal[2]).abs();
            let proj2 = (dx * r2.normal[0] + dy * r2.normal[1] + dz * r2.normal[2]).abs();
            let d_face = (proj1 + proj2) * 0.5;

            // 侧向位移偏移量
            let d_offset = (d_cen * d_cen - d_face * d_face).max(0.0).sqrt();

            if angle_deg <= params.parallel_angle_cutoff
                && d_face <= params.max_face_distance
                && d_offset <= params.max_lateral_offset
            {
                pairs.push(PiStackingPair {
                    ring_i: r1.ring_id,
                    ring_j: r2.ring_id,
                    centroid_distance: d_cen,
                    face_distance: d_face,
                    lateral_offset: d_offset,
                    angle_degrees: angle_deg,
                    stacking_type: PiStackingType::FaceToFace,
                });
                face_to_face_count += 1;
                sum_face_dist += d_face;
            } else if (60.0..=90.0).contains(&angle_deg) && d_cen <= params.max_centroid_distance {
                pairs.push(PiStackingPair {
                    ring_i: r1.ring_id,
                    ring_j: r2.ring_id,
                    centroid_distance: d_cen,
                    face_distance: d_face,
                    lateral_offset: d_offset,
                    angle_degrees: angle_deg,
                    stacking_type: PiStackingType::EdgeToFace,
                });
                edge_to_face_count += 1;
            }
        }
    }

    let avg_face_dist = if face_to_face_count > 0 {
        sum_face_dist / (face_to_face_count as f64)
    } else {
        0.0
    };

    Ok(PiStackingReport {
        total_rings_analyzed: ring_count,
        stacking_pairs: pairs,
        face_to_face_count,
        edge_to_face_count,
        average_face_distance: avg_face_dist,
        units: "Distance: Angstrom (Å), Angle: Degrees (°)".to_string(),
        method: "centroid_normal_vector_geometry".to_string(),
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
    use molnova_core::molecule::UnitCell;

    fn molecule_from_points(points: &[[f64; 3]], cell: Option<UnitCell>) -> Molecule {
        let mut mol = Molecule::new();
        for &point in points {
            mol.atoms
                .push(PositionAngstrom(point), ElementIndex(6), 0, 0, 0)
                .expect("test coordinates are finite");
        }
        mol.cell = cell;
        mol
    }

    fn hexagon(center: [f64; 3], z_tilt_degrees: f64) -> Vec<[f64; 3]> {
        let tilt = z_tilt_degrees.to_radians();
        (0..6)
            .map(|i| {
                let theta = (i as f64) * std::f64::consts::PI / 3.0;
                let x = 1.4 * theta.cos();
                let y = 1.4 * theta.sin();
                [center[0] + x * tilt.cos(), center[1] + y, center[2] - x * tilt.sin()]
            })
            .collect()
    }

    fn ring(
        ring_id: usize,
        atom_offset: usize,
        mol: &Molecule,
        component_type: OscComponentType,
    ) -> AromaticRing {
        AromaticRing::from_indices(
            ring_id,
            &(atom_offset..atom_offset + 6).collect::<Vec<_>>(),
            mol,
            component_type,
        )
        .expect("regular hexagon should define a plane")
    }

    fn default_params() -> PiStackingParams {
        PiStackingParams::default()
    }

    #[test]
    fn extracts_conjugated_ring_plane_and_rejects_invalid_geometry() {
        let points = hexagon([1.0, -2.0, 3.0], 0.0);
        let mol = molecule_from_points(&points, None);
        let extracted = AromaticRing::from_indices(
            7,
            &[0, 1, 2, 3, 4, 5],
            &mol,
            OscComponentType::Donor,
        )
        .expect("planar conjugated ring should be extracted");

        assert!((extracted.centroid[0] - 1.0).abs() < 1e-12);
        assert!((extracted.centroid[1] + 2.0).abs() < 1e-12);
        assert!((extracted.centroid[2] - 3.0).abs() < 1e-12);
        assert!((extracted.normal[0]).abs() < 1e-12);
        assert!((extracted.normal[1]).abs() < 1e-12);
        assert!((extracted.normal[2].abs() - 1.0).abs() < 1e-12);

        assert!(matches!(
            AromaticRing::from_indices(0, &[0, 1], &mol, OscComponentType::Donor),
            Err(OscError::DegenerateRing(_))
        ));
        assert!(matches!(
            AromaticRing::from_indices(0, &[0, 1, 99], &mol, OscComponentType::Donor),
            Err(OscError::CalculationError(_))
        ));

        let collinear = molecule_from_points(
            &[[0.0, 0.0, 0.0], [1.0, 1.0, 1.0], [2.0, 2.0, 2.0]],
            None,
        );
        assert!(matches!(
            AromaticRing::from_indices(0, &[0, 1, 2], &collinear, OscComponentType::Donor),
            Err(OscError::DegenerateRing(_))
        ));
    }

    #[test]
    fn classifies_parallel_slipped_and_t_shaped_pairs_with_geometry() {
        let mut points = hexagon([0.0, 0.0, 0.0], 0.0);
        points.extend(hexagon([1.0, 0.0, 3.5], 0.0));
        let mol = molecule_from_points(&points, None);
        let report = pi_stacking(
            &mol,
            &[
                ring(0, 0, &mol, OscComponentType::Donor),
                ring(1, 6, &mol, OscComponentType::Acceptor),
            ],
            &default_params(),
        )
        .expect("parallel displaced pair should analyze");
        let pair = &report.stacking_pairs[0];
        assert_eq!(pair.stacking_type, PiStackingType::FaceToFace);
        assert!((pair.centroid_distance - (3.5_f64.powi(2) + 1.0).sqrt()).abs() < 1e-12);
        assert!((pair.face_distance - 3.5).abs() < 1e-12);
        assert!((pair.lateral_offset - 1.0).abs() < 1e-12);
        assert!(pair.angle_degrees.abs() < 1e-12);

        let mut t_points = hexagon([0.0, 0.0, 0.0], 0.0);
        t_points.extend((0..6).map(|i| {
            let theta = (i as f64) * std::f64::consts::PI / 3.0;
            [4.0, 1.4 * theta.cos(), 1.4 * theta.sin()]
        }));
        let t_mol = molecule_from_points(&t_points, None);
        let t_report = pi_stacking(
            &t_mol,
            &[
                ring(0, 0, &t_mol, OscComponentType::Donor),
                ring(1, 6, &t_mol, OscComponentType::Acceptor),
            ],
            &default_params(),
        )
        .expect("T-shaped pair should analyze");
        assert_eq!(t_report.stacking_pairs[0].stacking_type, PiStackingType::EdgeToFace);
        assert!((t_report.stacking_pairs[0].angle_degrees - 90.0).abs() < 1e-12);
    }

    #[test]
    fn accepts_inclusive_distance_slip_and_normal_angle_cutoffs() {
        let mut points = hexagon([0.0, 0.0, 0.0], 0.0);
        points.extend(hexagon([1.0, 0.0, 1.0], 0.0));
        let mol = molecule_from_points(&points, None);
        let boundary_params = PiStackingParams {
            max_face_distance: 1.0,
            max_lateral_offset: 1.0,
            ..default_params()
        };
        let report = pi_stacking(
            &mol,
            &[
                ring(0, 0, &mol, OscComponentType::Donor),
                ring(1, 6, &mol, OscComponentType::Acceptor),
            ],
            &boundary_params,
        )
        .expect("cutoff-boundary pair should analyze");
        assert_eq!(report.face_to_face_count, 1);
        assert!((report.stacking_pairs[0].face_distance - 1.0).abs() < 1e-12);
        assert!((report.stacking_pairs[0].lateral_offset - 1.0).abs() < 1e-12);

        let mut tilted_points = hexagon([0.0, 0.0, 0.0], 0.0);
        tilted_points.extend(hexagon([0.0, 0.0, 3.5], 30.0));
        let tilted_mol = molecule_from_points(&tilted_points, None);
        let angle_boundary_params = PiStackingParams {
            parallel_angle_cutoff: 30.0000001,
            ..default_params()
        };
        let tilted_report = pi_stacking(
            &tilted_mol,
            &[
                ring(0, 0, &tilted_mol, OscComponentType::Donor),
                ring(1, 6, &tilted_mol, OscComponentType::Acceptor),
            ],
            &angle_boundary_params,
        )
        .expect("angle-boundary pair should analyze");
        assert_eq!(tilted_report.face_to_face_count, 1);
        assert!((tilted_report.stacking_pairs[0].angle_degrees - 30.0).abs() < 1e-10);

        let mut beyond_points = hexagon([0.0, 0.0, 0.0], 0.0);
        beyond_points.extend(hexagon([0.0, 0.0, 3.5], 30.0001));
        let beyond_mol = molecule_from_points(&beyond_points, None);
        let beyond_report = pi_stacking(
            &beyond_mol,
            &[
                ring(0, 0, &beyond_mol, OscComponentType::Donor),
                ring(1, 6, &beyond_mol, OscComponentType::Acceptor),
            ],
            &default_params(),
        )
        .expect("just-outside angle pair should analyze");
        assert!(beyond_report.stacking_pairs.is_empty());
    }

    #[test]
    fn applies_orthorhombic_minimum_image_and_handles_empty_or_non_aromatic_inputs() {
        let cell = UnitCell::from_pdb_cryst1(10.0, 10.0, 10.0, 90.0, 90.0, 90.0)
            .expect("orthorhombic test cell should be valid");
        let mut points = hexagon([0.0, 0.0, 0.0], 0.0);
        points.extend(hexagon([9.0, 0.0, 3.5], 0.0));
        let mol = molecule_from_points(&points, Some(cell));
        let report = pi_stacking(
            &mol,
            &[
                ring(0, 0, &mol, OscComponentType::Donor),
                ring(1, 6, &mol, OscComponentType::Acceptor),
            ],
            &default_params(),
        )
        .expect("PBC pair should analyze");
        assert_eq!(report.face_to_face_count, 1);
        assert!((report.stacking_pairs[0].centroid_distance - (3.5_f64.powi(2) + 1.0).sqrt()).abs() < 1e-12);

        let empty = Molecule::new();
        let empty_report = pi_stacking(&empty, &[], &default_params()).expect("empty input is valid");
        assert_eq!(empty_report.total_rings_analyzed, 0);
        assert!(empty_report.stacking_pairs.is_empty());

        let non_aromatic = molecule_from_points(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            None,
        );
        let non_aromatic_ring = AromaticRing::from_indices(
            0,
            &[0, 1, 2],
            &non_aromatic,
            OscComponentType::Unknown,
        )
        .expect("geometry-only API accepts a non-aromatic point set");
        assert_eq!(non_aromatic_ring.atom_indices, vec![0, 1, 2]);
    }
}
