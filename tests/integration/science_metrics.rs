//! P5-05 独立验收测试：Kabsch 刚体对齐、RMSD 与流式 Welford RMSF（单位：Å）

use super::*;
use crate::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};
use molnova_core::atom::{ElementIndex, PositionAngstrom};
use molnova_core::molecule::Molecule;

struct VecTrajectory {
    frames: Vec<TrajectoryFrame>,
    atoms: usize,
}

impl Trajectory for VecTrajectory {
    fn frame_count(&self) -> usize {
        self.frames.len()
    }

    fn atom_count(&self) -> usize {
        self.atoms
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
}

#[test]
fn verify_p5_05_kabsch_rigid_transform_zero_rmsd_and_two_frame_rmsf_golden() {
    // 1. 正例：非共面分子经过任意 3D 刚体旋转 + 大平移后，Kabsch 对齐 RMSD 必须 ~0 Å
    let reference: Vec<[f64; 3]> = vec![
        [0.0, 0.0, 0.0],
        [1.54, 0.0, 0.0],
        [2.05, 1.45, 0.0],
        [1.20, 2.30, 1.15],
        [-0.40, 1.80, 1.90],
        [-1.10, 0.35, 0.95],
    ];

    // 构造精确右手正交旋转矩阵（绕任意轴 (1,2,3) 旋转 73 度）+ 平移 (+125.5, -42.25, +88.0) Å
    let axis = nalgebra::Unit::new_normalize(nalgebra::Vector3::new(1.0f64, 2.0, 3.0));
    let rot = nalgebra::Rotation3::from_axis_angle(&axis, 73.0f64.to_radians());
    let shift = nalgebra::Vector3::new(125.5, -42.25, 88.0);
    let mobile: Vec<[f64; 3]> = reference
        .iter()
        .map(|p| {
            let v = rot * nalgebra::Vector3::new(p[0], p[1], p[2]) + shift;
            [v.x, v.y, v.z]
        })
        .collect();

    // 未对齐 RMSD 巨大，对齐后 RMSD ~ 0（< 1e-10 Å），且可完全复现
    let unaligned_rmsd = rmsd(&mobile, &reference, false).unwrap();
    assert!(unaligned_rmsd > 100.0);
    let aligned_a = kabsch_align(&mobile, &reference).unwrap();
    let aligned_b = kabsch_align(&mobile, &reference).unwrap();
    assert_eq!(aligned_a.unit, "Angstrom");
    assert!(
        aligned_a.rmsd_angstrom < 1e-10,
        "rigid body Kabsch RMSD must be ~0, got {}",
        aligned_a.rmsd_angstrom
    );
    assert_eq!(aligned_a.aligned_positions, aligned_b.aligned_positions);
    // 验证旋转矩阵为严格右手正交矩阵 det(R) = +1
    let r = nalgebra::Matrix3::from_rows(&[
        nalgebra::RowVector3::from_row_slice(&aligned_a.rotation[0]),
        nalgebra::RowVector3::from_row_slice(&aligned_a.rotation[1]),
        nalgebra::RowVector3::from_row_slice(&aligned_a.rotation[2]),
    ]);
    assert!((r.determinant() - 1.0).abs() < 1e-10);

    // 2. 两帧已知坐标 RMSF 解析 golden 校验（align=false）：
    // Atom 0: [0,0,0] -> [2,0,0] => mean=[1,0,0], dev=±1 => RMSF = 1.0 Å
    // Atom 1: [1,2,3] -> [1,2,3] => static => RMSF = 0.0 Å
    // Atom 2: [0,0,0] -> [0,6,8] => mean=[0,3,4], |dev|=5 => RMSF = 5.0 Å
    // Atom 3: [1,0,0] -> [1,0,4] => mean=[1,0,2], |dev|=2 => RMSF = 2.0 Å
    let f0 = TrajectoryFrame::new(
        0,
        0.0,
        vec![
            [0.0, 0.0, 0.0],
            [1.0, 2.0, 3.0],
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
        ],
        None,
    );
    let f1 = TrajectoryFrame::new(
        1,
        10.0,
        vec![
            [2.0, 0.0, 0.0],
            [1.0, 2.0, 3.0],
            [0.0, 6.0, 8.0],
            [1.0, 0.0, 4.0],
        ],
        None,
    );
    let mut traj = VecTrajectory {
        frames: vec![f0, f1],
        atoms: 4,
    };
    let sel = [0usize, 1, 2, 3];
    let rep_no_align = rmsf(&mut traj, 0, &sel, false).unwrap();
    assert_eq!(rep_no_align.unit, "Angstrom");
    assert_eq!(rep_no_align.frame_count, 2);
    assert!((rep_no_align.rmsf_angstrom[0] - 1.0).abs() < 1e-6);
    assert!((rep_no_align.rmsf_angstrom[1] - 0.0).abs() < 1e-6);
    assert!((rep_no_align.rmsf_angstrom[2] - 5.0).abs() < 1e-6);
    assert!((rep_no_align.rmsf_angstrom[3] - 2.0).abs() < 1e-6);

    // 轨迹 RMSD 序列校验（对齐开启/关闭均可复现）
    let rmsd_series = compute_trajectory_rmsd(&mut traj, 0, &sel, false).unwrap();
    assert_eq!(rmsd_series.rmsd_angstrom.len(), 2);
    assert!(rmsd_series.rmsd_angstrom[0].abs() < 1e-9);
    // Frame 1 sq_dists: 4 + 0 + 100 + 16 = 120 => sqrt(120/4) = sqrt(30)
    assert!((rmsd_series.rmsd_angstrom[1] - 30.0f64.sqrt()).abs() < 1e-5);

    // 真实 GPU 渲染对齐前后叠加结构（960x540）用于 P5-05 视觉证据
    if let Ok(ctx) = molnova_render::context::RenderContext::probe_headless() {
        let mut mol = Molecule::new();
        for (i, p) in aligned_a.aligned_positions.iter().enumerate() {
            mol.atoms
                .push(
                    PositionAngstrom(*p),
                    ElementIndex(if i == 0 { 8 } else { 6 }),
                    0,
                    0,
                    0,
                )
                .unwrap();
        }
        let scene = molnova_render::upload::GpuScene::upload(&ctx.device, &ctx.queue, &mol)
            .expect("upload Kabsch aligned molecule");
        let mut renderer = molnova_render::renderer::SceneRenderer::new(&ctx);
        renderer.camera.fit_bounds(scene.bounds.0, scene.bounds.1);
        let out_png = std::env::temp_dir().join("molnova_p5_05_scene.png");
        let _ = renderer
            .render_scene_offscreen(&ctx, &scene, (960, 540), Some(&out_png))
            .expect("render aligned molecule offscreen");
        assert!(out_png.is_file());
    }
}

#[test]
fn verify_p5_05_empty_selection_collinear_degenerate_and_negative_guards() {
    // 1. 反例：空选择集报错
    assert!(matches!(
        kabsch_align(&[], &[]),
        Err(TrajectoryAnalysisError::EmptySelection)
    ));
    assert!(matches!(
        rmsd(&[], &[], false),
        Err(TrajectoryAnalysisError::EmptySelection)
    ));
    assert!(matches!(
        StreamingRmsfAccumulator::new(0),
        Err(TrajectoryAnalysisError::EmptySelection)
    ));

    // 2. 边界/反例：不足 3 点 Kabsch 退化明确报错
    let two_pts = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]];
    assert!(matches!(
        kabsch_align(&two_pts, &two_pts),
        Err(TrajectoryAnalysisError::DegenerateGeometry { .. })
    ));

    // 3. 边界/反例：共线 4 点 Kabsch 退化明确报错（绝不静默返回任意奇异旋转）
    let collinear = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [3.0, 0.0, 0.0],
    ];
    assert!(matches!(
        kabsch_align(&collinear, &collinear),
        Err(TrajectoryAnalysisError::DegenerateGeometry { .. })
    ));

    // 4. 反例：重合点、长度不匹配、NaN 坐标、空轨迹均明确报错
    let coincident = [[5.0, 5.0, 5.0]; 4];
    assert!(matches!(
        kabsch_align(&coincident, &coincident),
        Err(TrajectoryAnalysisError::DegenerateGeometry { .. })
    ));
    assert!(matches!(
        rmsd(&two_pts, &collinear, false),
        Err(TrajectoryAnalysisError::LengthMismatch { .. })
    ));
    let nan_pts = [[f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    assert!(matches!(
        rmsd(&nan_pts, &nan_pts, false),
        Err(TrajectoryAnalysisError::NonFiniteCoordinate { atom_index: 0 })
    ));

    let mut empty_traj = VecTrajectory {
        frames: Vec::new(),
        atoms: 3,
    };
    assert!(matches!(
        rmsf(&mut empty_traj, 0, &[0, 1, 2], false),
        Err(TrajectoryAnalysisError::EmptyTrajectory)
    ));
}

#[test]
fn verify_p7_07_pbc_cross_boundary_rmsd_dihedral_stacking_and_interface_proxy_oracle() {
    use crate::osc::{
        OscComponentType, PhaseMetricsStatus, PiStackingParams, PiStackingType, build_ring_checked,
        phase_metrics_with_pbc, pi_stacking_with_grid,
    };
    use molnova_core::measurement::{
        MeasureError, angle_checked, dihedral_checked, distance_checked,
    };
    use molnova_core::molecule::UnitCell;

    // 1. 两分子跨周期性边界（PBC box = 20 x 20 x 20 Å）：距离、夹角、二面角与解析 oracle 逐项对照
    let cell = UnitCell::from_pdb_cryst1(20.0, 20.0, 20.0, 90.0, 90.0, 90.0).unwrap();
    // 分子 A 在 x=0.8 Å，分子 B 在 x=19.2 Å -> 最小镜像距离必须为 1.6 Å（非 PBC 为 18.4 Å）
    let p_a = [0.8, 10.0, 10.0];
    let p_b = [19.2, 10.0, 10.0];
    let d_raw = distance_checked(p_a, p_b, None).unwrap();
    let d_pbc = distance_checked(p_a, p_b, Some(&cell)).unwrap();
    assert!((d_raw - 18.4).abs() < 1e-12);
    assert!(
        (d_pbc - 1.6).abs() < 1e-12,
        "cross-PBC minimum-image distance oracle expected 1.6 Å, got {d_pbc}"
    );

    // 跨周期边界的 90° 夹角与 ±90° / 180° 二面角解析 oracle
    // 原子序列跨 x = 20/0 边界：A(19.0, 1.0, 0.0) - B(19.0, 0.0, 0.0) - C(0.0, 0.0, 0.0) - D(0.0, 0.0, 1.0)
    // 最小镜像下：b1 = B-A = (0,-1,0), b2 = C-B = (+1,0,0), b3 = D-C = (0,0,+1)
    let a = [19.0, 1.0, 0.0];
    let b = [19.0, 0.0, 0.0];
    let c = [0.0, 0.0, 0.0];
    let d_pos = [0.0, 0.0, 1.0];
    let d_neg = [0.0, 0.0, -1.0];
    let d_trans = [0.0, -1.0, 0.0];
    let ang_pbc = angle_checked(a, b, c, Some(&cell)).unwrap();
    assert!(
        (ang_pbc - 90.0).abs() < 1e-10,
        "cross-PBC angle expected 90°, got {ang_pbc}"
    );
    let dih_pos = dihedral_checked(a, b, c, d_pos, Some(&cell)).unwrap();
    let dih_neg = dihedral_checked(a, b, c, d_neg, Some(&cell)).unwrap();
    let dih_trans = dihedral_checked(a, b, c, d_trans, Some(&cell)).unwrap();
    assert!(
        (dih_pos.abs() - 90.0).abs() < 1e-10 && (dih_pos + dih_neg).abs() < 1e-10,
        "cross-PBC signed dihedral symmetry failed: pos={dih_pos}, neg={dih_neg}"
    );
    assert!(
        (dih_trans.abs() - 180.0).abs() < 1e-10,
        "cross-PBC trans dihedral expected ±180°, got {dih_trans}"
    );

    // 2. 相同固定 seed 的 Kabsch RMSD 稳定性与精确扰动 oracle（单位：Å）
    let mut rng_state = 0x5EED_7070_1234_5678u64;
    let mut next_u = || -> f64 {
        rng_state = rng_state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((rng_state >> 33) as f64) / ((1u64 << 31) as f64)
    };
    let mut ref_pts = Vec::with_capacity(24);
    for _ in 0..24 {
        ref_pts.push([next_u() * 10.0, next_u() * 10.0, next_u() * 10.0]);
    }
    let axis = nalgebra::Unit::new_normalize(nalgebra::Vector3::new(0.3, -0.7, 0.6));
    let rot = nalgebra::Rotation3::from_axis_angle(&axis, 118.0f64.to_radians());
    let shift = nalgebra::Vector3::new(-40.0, 25.0, 12.0);
    // 施加正负交替常量位移 ±0.25 Å（净质心偏移为 0），刚体旋转后理论 RMSD <= 0.25 Å 且确定可复现
    let mobile_pts: Vec<[f64; 3]> = ref_pts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
            let perturbed = nalgebra::Vector3::new(p[0] + sign * 0.25, p[1], p[2]);
            let v = rot * perturbed + shift;
            [v.x, v.y, v.z]
        })
        .collect();
    let k1 = kabsch_align(&mobile_pts, &ref_pts).unwrap();
    let k2 = kabsch_align(&mobile_pts, &ref_pts).unwrap();
    assert_eq!(k1.unit, "Angstrom");
    assert_eq!(k1.rmsd_angstrom.to_bits(), k2.rmsd_angstrom.to_bits());
    assert_eq!(k1.rotation, k2.rotation);
    assert!(k1.rmsd_angstrom > 0.0 && k1.rmsd_angstrom <= 0.25 + 1e-12);

    // 3. OSC π-π 堆叠跨周期性边界（两苯环分居 z=0.5 Å 与 z=17.0 Å，20 Å 周期盒下最小镜像面距 = 3.5 Å）
    let mut mol = Molecule::new();
    mol.cell = Some(cell);
    mol.source_sha256 = Some("audit_p7_07_pbc_rings".to_string());
    let ring_xy = [
        [1.40, 0.0],
        [0.70, 1.212435565],
        [-0.70, 1.212435565],
        [-1.40, 0.0],
        [-0.70, -1.212435565],
        [0.70, -1.212435565],
    ];
    for &[x, y] in &ring_xy {
        mol.atoms
            .push(
                PositionAngstrom([10.0 + x, 10.0 + y, 0.5]),
                ElementIndex(6),
                0,
                0,
                0,
            )
            .unwrap();
    }
    for &[x, y] in &ring_xy {
        mol.atoms
            .push(
                PositionAngstrom([10.0 + x, 10.0 + y, 17.0]),
                ElementIndex(6),
                0,
                1,
                0,
            )
            .unwrap();
    }
    let ring_donor =
        build_ring_checked(0, &[0, 1, 2, 3, 4, 5], &mol, OscComponentType::Donor).unwrap();
    let ring_acc =
        build_ring_checked(1, &[6, 7, 8, 9, 10, 11], &mol, OscComponentType::Acceptor).unwrap();
    let params = PiStackingParams {
        max_centroid_distance: 4.5,
        max_face_distance: 4.0,
        max_lateral_offset: 2.0,
        parallel_angle_cutoff: 20.0,
    };
    let stack_a =
        pi_stacking_with_grid(&mol, &[ring_donor.clone(), ring_acc.clone()], &params).unwrap();
    let stack_b = pi_stacking_with_grid(&mol, &[ring_donor, ring_acc], &params).unwrap();
    assert_eq!(stack_a, stack_b, "π-stacking must be bit-reproducible");
    assert_eq!(
        stack_a.face_to_face_count, 1,
        "cross-PBC face-to-face π-stack must be detected"
    );
    assert_eq!(
        stack_a.applied_params, params,
        "OSC thresholds must be traceable in report"
    );
    let pair = &stack_a.stacking_pairs[0];
    assert_eq!(pair.stacking_type, PiStackingType::FaceToFace);
    assert!((pair.centroid_distance - 3.5).abs() < 1e-6);
    assert!((pair.face_distance - 3.5).abs() < 1e-6);
    assert!(pair.angle_degrees.abs() < 1e-6);

    // 4. OSC 相界面估计跨周期性边界接触检测 + 必须显式标为 proxy 而非物理绝对面积
    let labels = vec![
        OscComponentType::Donor,
        OscComponentType::Donor,
        OscComponentType::Acceptor,
        OscComponentType::Acceptor,
    ];
    // 给体在 x=0.6 Å，受体在 x=19.4 Å（20 Å 盒周期距离 = 1.2 Å <= cutoff 3.0 Å）
    let pos_flat = vec![
        0.6, 10.0, 10.0, 0.6, 11.0, 10.0, 19.4, 10.0, 10.0, 19.4, 11.0, 10.0,
    ];
    let phase_pbc_1 =
        phase_metrics_with_pbc(&labels, &pos_flat, 2.0, 3.0, Some([20.0, 20.0, 20.0])).unwrap();
    let phase_pbc_2 =
        phase_metrics_with_pbc(&labels, &pos_flat, 2.0, 3.0, Some([20.0, 20.0, 20.0])).unwrap();
    let phase_no_pbc = phase_metrics_with_pbc(&labels, &pos_flat, 2.0, 3.0, None).unwrap();
    assert_eq!(phase_pbc_1, phase_pbc_2);
    assert_eq!(phase_pbc_1.status, PhaseMetricsStatus::Valid);
    assert!(
        phase_pbc_1.interface_metric.contact_pair_count > 0,
        "cross-PBC donor/acceptor contacts must be detected under PBC"
    );
    assert_eq!(
        phase_no_pbc.interface_metric.contact_pair_count, 0,
        "without PBC, 18.8 Å separation must produce 0 contacts"
    );
    assert!(
        phase_pbc_1.interface_metric.is_heuristic_proxy,
        "contact_area_proxy_angstrom2 MUST be explicitly marked as heuristic proxy"
    );
    assert!(
        phase_pbc_1
            .interface_metric
            .discretization_error_note
            .contains("NOT be reported as exact physical surface area")
    );
    assert!(phase_pbc_1.units.contains("Angstrom"));

    // 5. 反例/边界：退化几何与空选区零假阳性检验
    let collinear_err = dihedral_checked(
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [3.0, 0.0, 0.0],
        Some(&cell),
    );
    assert!(matches!(collinear_err, Err(MeasureError::Degenerate(_))));

    let empty_phase = phase_metrics_with_pbc(&[], &[], 2.0, 3.0, Some([20.0, 20.0, 20.0])).unwrap();
    assert!(matches!(
        empty_phase.status,
        PhaseMetricsStatus::EmptyPhase { .. }
    ));
    assert_eq!(empty_phase.interface_metric.contact_pair_count, 0);
    assert_eq!(
        empty_phase.interface_metric.contact_area_proxy_angstrom2,
        0.0
    );

    let donor_only = phase_metrics_with_pbc(
        &[OscComponentType::Donor, OscComponentType::Donor],
        &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        2.0,
        3.0,
        None,
    )
    .unwrap();
    assert!(matches!(
        donor_only.status,
        PhaseMetricsStatus::EmptyPhase { .. }
    ));
    assert_eq!(donor_only.interface_metric.contact_pair_count, 0);

    // 退化共线环不得产出假阳性 π-π 堆叠
    let mut deg_mol = Molecule::new();
    for x in [0.0, 1.0, 2.0] {
        deg_mol
            .atoms
            .push(PositionAngstrom([x, 0.0, 0.0]), ElementIndex(6), 0, 0, 0)
            .unwrap();
    }
    assert!(build_ring_checked(0, &[0, 1, 2], &deg_mol, OscComponentType::Donor).is_err());
}
