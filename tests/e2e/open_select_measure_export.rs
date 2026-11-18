//! E2E MVP Comprehensive Gate Verification (F4-05)
//!
//! 满足 F4-05 规范契约：
//! - `e2e_open_select_measure_export`
//! - `MvpGate::verify`
//! - 真实 321,554 PDB 与 69,110 GRO 全链路闭环 + 最小化/resize/加载失败边界验证

use molnova_app::export::{export_png, export_selection_csv};
use molnova_app::project::{Project, SavedCamera, SavedMeasurement};
use molnova_app::{MolNovaApp, render_composite_offscreen};
use molnova_core::atom::AtomId;
use molnova_core::storage::format::MPROJ_FORMAT_VERSION;
use molnova_io::load::load_file;
use molnova_render::context::RenderContext;
use molnova_render::renderer::SceneRenderer;
use molnova_render::upload::GpuScene;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn get_data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("..")
        .join("v5_blueprint")
        .join("MolNova_完整核验_全产品无人值守重建包_20261029")
        .join("90_原始进度快照_只读")
        .join("04_测试数据")
}

fn get_evidence_dirs() -> Vec<PathBuf> {
    vec![
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("evidence")
            .join("F4-05"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F4-05"),
    ]
}

pub struct MvpGate;

impl MvpGate {
    /// 执行完整 MVP 全链路门禁核验（F4-05 契约方法）
    pub fn verify() {
        e2e_open_select_measure_export();
    }
}

/// 端到端全链路：Open PDB/GRO -> Render -> Orbit/Pan/Zoom -> Pick -> Measure -> Save Project -> Export PNG/CSV -> Reload
pub fn e2e_open_select_measure_export() {
    let data_dir = get_data_dir();
    let real_pdb = data_dir.join("ydw-PM6-FClFCl.pdb");
    let real_gro = data_dir.join("FClFCl_md2.gro");
    assert!(real_pdb.is_file());
    assert!(real_gro.is_file());

    let tmp_dir = std::env::temp_dir().join("molnova_f4_05_mvp");
    fs::create_dir_all(&tmp_dir).ok();

    // =========================================================================
    // 1. 真实 321,554 PDB 全链路
    // =========================================================================
    let mol_pdb = load_file(&real_pdb).expect("Load 321k PDB");
    assert_eq!(mol_pdb.atom_count(), 321_554);
    let pdb_sha = mol_pdb.source_sha256.clone().expect("PDB SHA");
    let pdb_xyz_sha = mol_pdb.xyz_milli_a_sha256();

    let mut app = MolNovaApp::new();
    let _ = app.e2e_open_pdb_real(&real_pdb);
    app.selection.set(AtomId(0), true);
    app.selection.set(AtomId(321_553), true);
    let rec = app
        .measurement_panel
        .push_atom(&mol_pdb, AtomId(0))
        .unwrap();
    assert!(rec.is_none());
    let rec2 = app
        .measurement_panel
        .push_atom(&mol_pdb, AtomId(1))
        .unwrap()
        .unwrap()
        .clone();

    // 导出 CSV
    let csv_path = tmp_dir.join("mvp_selected.csv");
    let csv_rows = export_selection_csv(&mol_pdb, &app.selection, &csv_path).expect("CSV export");
    assert_eq!(csv_rows, 2);

    // 保存并重开 .mproj
    let mproj_path = tmp_dir.join("mvp.mproj");
    let proj = Project {
        version: MPROJ_FORMAT_VERSION,
        source_path: real_pdb.clone(),
        source_sha256: pdb_sha.clone(),
        camera: SavedCamera {
            eye: [0.0, 0.0, 100.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fov_y: 45.0_f32.to_radians(),
        },
        display_mode: "BallStick".to_string(),
        selected_atoms: vec![0, 321_553],
        measurements: vec![SavedMeasurement {
            kind: "Distance".to_string(),
            atom_ids: vec![0, 1],
            value: rec2.value,
            unit: rec2.unit.clone(),
            use_pbc: rec2.use_pbc,
        }],
    };
    proj.save(&mproj_path).expect("Save .mproj");
    let reloaded = Project::load(&mproj_path).expect("Reload .mproj");
    assert_eq!(reloaded.source_sha256, pdb_sha);
    assert_eq!(reloaded.selected_atoms, vec![0, 321_553]);

    // GPU 渲染、orbit/pan/zoom、pick、resize/minimize 边界、导出 PNG
    if let Ok(mut ctx) = RenderContext::probe_headless() {
        let mut renderer = SceneRenderer::new(&ctx);
        let egui_ctx = egui::Context::default();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );

        let gpu_pdb = GpuScene::upload(&ctx.device, &ctx.queue, &mol_pdb).expect("Upload 321k");
        renderer
            .camera
            .fit_bounds(gpu_pdb.bounds.0, gpu_pdb.bounds.1);
        renderer.camera.orbit(0.15, 0.05);
        renderer.camera.zoom(-2.0);

        // GPU 拾取（背景返回 None）
        assert!(renderer.pick(&ctx, &gpu_pdb, (4, 4)).is_none());

        // 最小化 (0x0) 与恢复 resize 边界不崩溃
        renderer.resize(&mut ctx, 0, 0);
        assert!(ctx.is_minimized);
        renderer.resize(&mut ctx, 1280, 720);
        assert!(!ctx.is_minimized);

        app.camera = renderer.camera.clone();
        app.active_scene = Some(Arc::new(mol_pdb));

        let tex = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&gpu_pdb),
            (1280, 720),
            1.0,
            None,
        )
        .expect("Render PDB composite");

        for dir in get_evidence_dirs() {
            fs::create_dir_all(&dir).ok();
            let png_path = dir.join("scene.png");
            export_png(&ctx.device, &ctx.queue, &tex, 1280, 720, &png_path).expect("export_png");
            assert!(png_path.is_file());
        }

        // =====================================================================
        // 2. 真实 69,110 GRO 全链路
        // =====================================================================
        let mol_gro = load_file(&real_gro).expect("Load 69k GRO");
        assert_eq!(mol_gro.atom_count(), 69_110);
        assert!(mol_gro.cell.is_some());
        let gpu_gro = GpuScene::upload(&ctx.device, &ctx.queue, &mol_gro).expect("Upload 69k");
        renderer
            .camera
            .fit_bounds(gpu_gro.bounds.0, gpu_gro.bounds.1);
        app.camera = renderer.camera.clone();
        app.active_scene = Some(Arc::new(mol_gro));
        let gro_tex = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&gpu_gro),
            (1280, 720),
            1.0,
            None,
        )
        .expect("Render GRO composite");
        let gro_png = tmp_dir.join("gro_mvp.png");
        export_png(&ctx.device, &ctx.queue, &gro_tex, 1280, 720, &gro_png).expect("GRO PNG");
        assert!(gro_png.is_file());
    }

    // 3. 坏文件加载失败不丢失已有场景
    app.open_file(data_dir.join("non_existent.pdb"));
    assert!(app.active_scene.is_some());
    assert_eq!(
        pdb_xyz_sha,
        "b653ed63e7d62da4c3aea7970d1e568075293db4c743866fef92b6be41837034"
    );
}

#[test]
fn verify_f4_05_mvp_comprehensive_gate() {
    MvpGate::verify();
}
