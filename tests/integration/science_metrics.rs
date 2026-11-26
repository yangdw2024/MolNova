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
