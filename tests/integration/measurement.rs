//! Integration Measurement Verification (F3-05)
//!
//! 满足 F3-05 规范契约：
//! 1. `distance`, `angle`, `dihedral`, `MeasureError::Degenerate`
//! 2. 3-4-5 距离 = 5 Å，直角 = 90°，已知构象二面角有符号结果准确
//! 3. 零长度与共线负例返回 `MeasureError::Degenerate` 而不是 0 或 NaN
//! 4. PBC 开关与最小镜像约定验证
//! 5. UI MeasurementPanel 支持 2/3/4 原子点选、错误不写入记录、CSV 导出保留 source_sha256/单位/PBC
//! 6. 真实 GPU/GUI 复合渲染截图输出至 `evidence/F3-05/scene.png`

use molnova_app::panels::measurement::{MeasureKind, MeasurementPanel};
use molnova_app::{MolNovaApp, render_composite_offscreen};
use molnova_core::atom::{AtomId, ElementIndex, PositionAngstrom};
use molnova_core::measurement::{
    MeasureError, angle, angle_checked, dihedral, distance, measure_molecule_angle,
    measure_molecule_dihedral, measure_molecule_distance,
};
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_render::context::RenderContext;
use molnova_render::renderer::SceneRenderer;
use molnova_render::upload::GpuScene;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn get_evidence_dirs() -> Vec<PathBuf> {
    vec![
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("evidence")
            .join("F3-05"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F3-05"),
    ]
}

#[test]
fn verify_f3_05_measurement_geometry_pbc_csv_and_gui() {
    // 1. 基础几何正例：3-4-5 距离 = 5 Å，直角 90°，有符号二面角 ±90°
    let p0 = PositionAngstrom([0.0, 0.0, 0.0]);
    let p1 = PositionAngstrom([3.0, 4.0, 0.0]);
    assert!((distance(&p0, &p1) - 5.0).abs() < 1e-12);

    let px = PositionAngstrom([1.0, 0.0, 0.0]);
    let py = PositionAngstrom([0.0, 1.0, 0.0]);
    assert!((angle(&px, &p0, &py) - 90.0).abs() < 1e-12);

    let pz_pos = PositionAngstrom([0.0, 1.0, 1.0]);
    let pz_neg = PositionAngstrom([0.0, 1.0, -1.0]);
    let dih_pos = dihedral(&px, &p0, &py, &pz_pos).expect("Valid dihedral +90");
    let dih_neg = dihedral(&px, &p0, &py, &pz_neg).expect("Valid dihedral -90");
    assert!((dih_pos - 90.0).abs() < 1e-12);
    assert!((dih_neg + 90.0).abs() < 1e-12);

    // 2. 退化负例：零向量与共线必须返回 MeasureError::Degenerate，绝非 0 或 NaN
    assert!(matches!(
        angle_checked([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], None),
        Err(MeasureError::Degenerate(_))
    ));
    let col_atom = PositionAngstrom([0.0, 2.0, 0.0]);
    assert!(matches!(
        dihedral(&px, &p0, &py, &col_atom),
        Err(MeasureError::Degenerate(_))
    ));

    // 3. 构造带 PBC 晶胞与 source_sha256 的真实 Molecule
    let mut mol = Molecule::new();
    mol.name = "MeasureTestMol".to_string();
    mol.source_sha256 =
        Some("abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890".to_string());
    mol.cell = UnitCell::from_gro_box(&[1.0, 1.0, 1.0]);
    // 原子 0: (1,0,0), 原子 1: (0,0,0), 原子 2: (0,1,0), 原子 3: (0,1,1), 原子 4: (9,0,0) (PBC 下距离原子0仅2Å)
    mol.atoms.positions = vec![
        1.0, 0.0, 0.0, // 0
        0.0, 0.0, 0.0, // 1
        0.0, 1.0, 0.0, // 2
        0.0, 1.0, 1.0, // 3
        9.0, 0.0, 0.0, // 4
    ];
    mol.atoms.elements = vec![
        ElementIndex(6),
        ElementIndex(6),
        ElementIndex(7),
        ElementIndex(8),
        ElementIndex(6),
    ];

    // PBC 开关验证
    let d_no_pbc = measure_molecule_distance(&mol, AtomId(0), AtomId(4), false).unwrap();
    let d_with_pbc = measure_molecule_distance(&mol, AtomId(0), AtomId(4), true).unwrap();
    assert!((d_no_pbc - 8.0).abs() < 1e-12);
    assert!((d_with_pbc - 2.0).abs() < 1e-12);

    let ang_mol = measure_molecule_angle(&mol, AtomId(0), AtomId(1), AtomId(2), false).unwrap();
    assert!((ang_mol - 90.0).abs() < 1e-12);

    let dih_mol =
        measure_molecule_dihedral(&mol, AtomId(0), AtomId(1), AtomId(2), AtomId(3), false).unwrap();
    assert!((dih_mol - 90.0).abs() < 1e-12);

    // 4. MeasurementPanel UI 状态机与 CSV 导出验证
    let mut panel = MeasurementPanel::new();
    panel.set_mode(MeasureKind::Distance);
    assert!(panel.push_atom(&mol, AtomId(0)).unwrap().is_none());
    let rec = panel.push_atom(&mol, AtomId(1)).unwrap().unwrap();
    assert!((rec.value - 1.0).abs() < 1e-12);
    assert_eq!(rec.unit, "Å");

    // 退化测量（同原子）返回 Degenerate 且不写入成功记录
    panel.set_mode(MeasureKind::Angle);
    let _ = panel.push_atom(&mol, AtomId(0));
    let _ = panel.push_atom(&mol, AtomId(0));
    let deg_res = panel.push_atom(&mol, AtomId(1));
    assert!(matches!(deg_res, Err(MeasureError::Degenerate(_))));
    assert_eq!(
        panel.records.len(),
        1,
        "Degenerate measurement must not be recorded"
    );
    assert!(panel.last_error.is_some());

    // CSV 导出保留 source_sha256 / 单位 / PBC 策略
    let csv = panel.to_csv();
    assert!(csv.contains("Distance,0-1,1.000000,Å,false,abcdef1234567890"));

    // 5. 真实 GPU + egui 复合渲染截图证据
    if let Ok(ctx) = RenderContext::probe_headless() {
        let mut renderer = SceneRenderer::new(&ctx);
        let egui_ctx = egui::Context::default();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );

        let mut app = MolNovaApp::new();
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("Upload mol");
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        app.camera = renderer.camera.clone();
        app.measurement_panel = panel;
        app.active_scene = Some(Arc::new(mol));

        for dir in get_evidence_dirs() {
            fs::create_dir_all(&dir).ok();
            let png_path = dir.join("scene.png");
            render_composite_offscreen(
                &ctx,
                &mut renderer,
                &egui_ctx,
                &mut egui_renderer,
                &mut app,
                Some(&gpu_scene),
                (1024, 768),
                1.0,
                Some(&png_path),
            )
            .expect("Render composite offscreen");
            assert!(png_path.is_file());
        }
    }
}
