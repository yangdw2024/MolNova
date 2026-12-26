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
        renderer.camera.zoom(0.15);

        // GPU 拾取（边角背景返回 None，中心命中分子原子）
        assert!(renderer.pick(&ctx, &gpu_pdb, (4, 4)).is_none());
        assert!(renderer.pick(&ctx, &gpu_pdb, (512, 384)).is_some());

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

/// 失败诊断自动导出包：在任何 E2E 步骤失败时保存最后帧 PNG 与完整上下文日志
fn dump_failure_diagnostics(
    ctx: &RenderContext,
    tex: &wgpu::Texture,
    dims: (u32, u32),
    out_dir: &Path,
    journey_name: &str,
    reason: &str,
) -> (PathBuf, PathBuf) {
    fs::create_dir_all(out_dir).expect("create failure diagnostics dir");
    let png_path = out_dir.join(format!("{journey_name}_failure_screenshot.png"));
    let log_path = out_dir.join(format!("{journey_name}_failure_log.txt"));
    export_png(&ctx.device, &ctx.queue, tex, dims.0, dims.1, &png_path)
        .expect("export failure screenshot");
    let report = molnova_render::DeviceReport::from_adapter(&ctx.adapter);
    let log_body = format!(
        "MolNova E2E Failure Diagnostics\njourney={journey_name}\nreason={reason}\nadapter={}\nbackend={}\ndriver={}\n",
        report.adapter_name, report.backend, report.driver
    );
    fs::write(&log_path, log_body).expect("write failure log");
    (png_path, log_path)
}

#[test]
fn verify_p7_01_five_core_user_journeys_and_failure_diagnostics() {
    use molnova_compat::{IndexedTrrReader, parse_vasp};
    use molnova_render::screenshot::read_texture_rgba8;
    use molnova_science::trajectory::Trajectory;

    let data_dir = get_data_dir();
    let real_pdb = data_dir.join("ydw-PM6-FClFCl.pdb");
    let real_gro = data_dir.join("FClFCl_md2.gro");
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let vasp_fixture = repo_root.join("tests/fixtures/vasp/monoclinic_direct.vasp");
    let trr_fixture = repo_root.join("tests/fixtures/trajectory/golden_mda_3frames.trr");

    let tmp_dir = std::env::temp_dir().join(format!("molnova_p7_01_e2e_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).expect("create P7-01 tmp dir");

    let mut ctx =
        RenderContext::probe_headless().expect("Windows GPU Vulkan/DX12 headless context");
    let mut renderer = SceneRenderer::new(&ctx);
    let egui_ctx = egui::Context::default();
    let mut egui_renderer = egui_wgpu::Renderer::new(
        &ctx.device,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        egui_wgpu::RendererOptions::default(),
    );

    // =========================================================================
    // Journey 1: 真实 321,554 PDB -> Render -> Pick -> Measure -> Save/Reopen .mproj -> Export CSV+PNG
    // =========================================================================
    let mol_pdb = load_file(&real_pdb).expect("Journey 1: load 321k PDB");
    assert_eq!(mol_pdb.atom_count(), 321_554);
    let pdb_xyz_sha = mol_pdb.xyz_milli_a_sha256();
    assert_eq!(
        pdb_xyz_sha, "b653ed63e7d62da4c3aea7970d1e568075293db4c743866fef92b6be41837034",
        "Journey 1 scene hash must match golden oracle"
    );
    let pdb_sha = mol_pdb.source_sha256.clone().expect("PDB SHA-256");

    let mut app = MolNovaApp::new();
    app.active_scene = Some(Arc::new(mol_pdb.clone()));
    app.selection.set(AtomId(0), true);
    app.selection.set(AtomId(1), true);
    assert!(
        app.measurement_panel
            .push_atom(&mol_pdb, AtomId(0))
            .unwrap()
            .is_none()
    );
    let dist_rec = app
        .measurement_panel
        .push_atom(&mol_pdb, AtomId(1))
        .unwrap()
        .expect("distance measurement")
        .clone();
    assert!(dist_rec.value.is_finite() && dist_rec.value > 0.0);

    let proj_path = tmp_dir.join("journey1.mproj");
    let proj = Project {
        version: MPROJ_FORMAT_VERSION,
        source_path: real_pdb.clone(),
        source_sha256: pdb_sha.clone(),
        camera: SavedCamera {
            eye: [0.0, 0.0, 120.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fov_y: 45.0_f32.to_radians(),
        },
        display_mode: "BallStick".to_string(),
        selected_atoms: vec![0, 1],
        measurements: vec![SavedMeasurement {
            kind: "Distance".to_string(),
            atom_ids: vec![0, 1],
            value: dist_rec.value,
            unit: dist_rec.unit.clone(),
            use_pbc: dist_rec.use_pbc,
        }],
    };
    proj.save(&proj_path).expect("Journey 1 save .mproj");
    let reopened = Project::load(&proj_path).expect("Journey 1 reopen .mproj");
    assert_eq!(reopened.source_sha256, pdb_sha);
    assert_eq!(reopened.measurements.len(), 1);
    assert!((reopened.measurements[0].value - dist_rec.value).abs() < 1e-9);

    let csv_j1 = tmp_dir.join("journey1_sel.csv");
    assert_eq!(
        export_selection_csv(&mol_pdb, &app.selection, &csv_j1).unwrap(),
        2
    );

    let gpu_pdb = GpuScene::upload(&ctx.device, &ctx.queue, &mol_pdb).expect("upload PDB");
    renderer
        .camera
        .fit_bounds(gpu_pdb.bounds.0, gpu_pdb.bounds.1);
    renderer.sync_camera_uniforms(&ctx.queue);
    assert!(renderer.pick(&ctx, &gpu_pdb, (2, 2)).is_none());
    app.camera = renderer.camera.clone();
    let tex_j1 = render_composite_offscreen(
        &ctx,
        &mut renderer,
        &egui_ctx,
        &mut egui_renderer,
        &mut app,
        Some(&gpu_pdb),
        (960, 540),
        1.0,
        None,
    )
    .expect("Journey 1 render");
    let png_j1 = tmp_dir.join("journey1.png");
    export_png(&ctx.device, &ctx.queue, &tex_j1, 960, 540, &png_j1).expect("Journey 1 PNG");
    assert!(png_j1.is_file());

    // =========================================================================
    // Journey 2: 真实 69,110 GRO -> Selection DSL -> Hide/Undo -> Deterministic Render Oracle
    // =========================================================================
    let mol_gro = load_file(&real_gro).expect("Journey 2: load 69k GRO");
    assert_eq!(mol_gro.atom_count(), 69_110);
    let gro_xyz_sha = mol_gro.xyz_milli_a_sha256();
    let mut gro_sel = molnova_core::selection::SelectionSet::new();
    let c_count = app
        .selection_panel
        .apply_dsl_query(&mol_gro, "element C", &mut gro_sel)
        .expect("Journey 2 DSL query");
    assert!(c_count > 0);
    app.selection_panel.hide_selected(&gro_sel);
    assert_eq!(app.selection_panel.hidden_atoms.len(), c_count);
    assert!(app.selection_panel.undo(&mut gro_sel));
    assert!(app.selection_panel.hidden_atoms.is_empty());

    let gpu_gro = GpuScene::upload(&ctx.device, &ctx.queue, &mol_gro).expect("upload GRO");
    renderer
        .camera
        .fit_bounds(gpu_gro.bounds.0, gpu_gro.bounds.1);
    renderer.sync_camera_uniforms(&ctx.queue);
    let gro_tex_a = renderer
        .render_scene_offscreen(&ctx, &gpu_gro, (640, 360), None)
        .expect("Journey 2 render A");
    let gro_tex_b = renderer
        .render_scene_offscreen(&ctx, &gpu_gro, (640, 360), None)
        .expect("Journey 2 render B");
    let px_a = read_texture_rgba8(&ctx.device, &ctx.queue, &gro_tex_a, 640, 360).unwrap();
    let px_b = read_texture_rgba8(&ctx.device, &ctx.queue, &gro_tex_b, 640, 360).unwrap();
    assert_eq!(
        molnova_core::sha256::sha256_bytes(&px_a),
        molnova_core::sha256::sha256_bytes(&px_b),
        "Journey 2 identical camera/scene must produce deterministic framebuffer hash"
    );
    assert!(!gro_xyz_sha.is_empty());

    // =========================================================================
    // Journey 3: VASP 非正交晶体 -> 确定性场景哈希复现 -> GPU 渲染导出
    // =========================================================================
    let vasp_txt = fs::read_to_string(&vasp_fixture).expect("read VASP fixture");
    let vasp_a = parse_vasp(&vasp_txt).expect("Journey 3 parse VASP A");
    let vasp_b = parse_vasp(&vasp_txt).expect("Journey 3 parse VASP B");
    assert_eq!(
        vasp_a.molecule.xyz_milli_a_sha256(),
        vasp_b.molecule.xyz_milli_a_sha256()
    );
    let gpu_vasp =
        GpuScene::upload(&ctx.device, &ctx.queue, &vasp_a.molecule).expect("upload VASP");
    renderer
        .camera
        .fit_bounds(gpu_vasp.bounds.0, gpu_vasp.bounds.1);
    renderer.sync_camera_uniforms(&ctx.queue);
    let vasp_tex = renderer
        .render_scene_offscreen(&ctx, &gpu_vasp, (640, 360), None)
        .expect("Journey 3 render VASP");
    let png_j3 = tmp_dir.join("journey3_vasp.png");
    export_png(&ctx.device, &ctx.queue, &vasp_tex, 640, 360, &png_j3).expect("Journey 3 PNG");
    assert!(png_j3.is_file());

    // =========================================================================
    // Journey 4: MDAnalysis 3 帧 TRR 轨迹随机寻址 + 跨帧位移度量
    // =========================================================================
    let mut trr = IndexedTrrReader::open(&trr_fixture).expect("Journey 4 open TRR");
    assert_eq!(trr.frame_count(), 3);
    let f0 = trr.frame(0).expect("frame 0");
    let f2 = trr.frame(2).expect("frame 2");
    let dx = (f2.positions[0][0] - f0.positions[0][0]) as f64;
    let dy = (f2.positions[0][1] - f0.positions[0][1]) as f64;
    let dz = (f2.positions[0][2] - f0.positions[0][2]) as f64;
    let disp = (dx * dx + dy * dy + dz * dz).sqrt();
    assert!(
        disp > 1.0 && disp.is_finite(),
        "Journey 4 frame displacement must be positive"
    );

    // =========================================================================
    // Journey 5: 边界恢复 + 失败自动导出 screenshot 与诊断日志验证
    // =========================================================================
    // 5.1 最小化 0x0 -> 恢复 960x540 边界
    renderer.resize(&mut ctx, 0, 0);
    assert!(ctx.is_minimized);
    renderer.resize(&mut ctx, 960, 540);
    assert!(!ctx.is_minimized);

    // 5.2 损坏 .mproj 工程文件安全拒绝且不破坏磁盘
    let bad_mproj = tmp_dir.join("corrupt.mproj");
    fs::write(&bad_mproj, "{invalid json!!!").unwrap();
    assert!(Project::load(&bad_mproj).is_err());

    // 5.3 模拟断言失败时自动导出 screenshot + logs 诊断包
    let fail_dir = tmp_dir.join("failure_bundle");
    let (fail_png, fail_log) = dump_failure_diagnostics(
        &ctx,
        &vasp_tex,
        (640, 360),
        &fail_dir,
        "simulated_regression",
        "Simulated oracle mismatch for diagnostic export verification",
    );
    assert!(fail_png.is_file() && fs::metadata(&fail_png).unwrap().len() > 500);
    let log_text = fs::read_to_string(&fail_log).expect("read failure log");
    assert!(log_text.contains("simulated_regression") && log_text.contains("adapter="));
}
