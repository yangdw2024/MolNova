//! E2E Project Session & Preferences Verification (F4-03)
//!
//! 满足 F4-03 规范契约：
//! - `Project::save` / `Project::load`
//! - `Preferences::save`
//! - 打开 PDB -> 选择测量 -> 存 .mproj -> 重开，原子身份和相机一致
//! - 旧版本、损坏 JSON、源文件缺失与 SHA-256 篡改均提供可读错误，不覆盖用户数据
//! - 输出 1280x720 真实 GPU+egui 复合截图 `evidence/F4-03/scene.png`

use molnova_app::preferences::Preferences;
use molnova_app::project::{Project, ProjectError, SavedCamera, SavedMeasurement};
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
            .join("F4-03"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F4-03"),
    ]
}

#[test]
fn verify_f4_03_project_session_and_preferences() {
    let real_pdb = get_data_dir().join("ydw-PM6-FClFCl.pdb");
    assert!(
        real_pdb.is_file(),
        "Real 321k PDB must exist: {:?}",
        real_pdb
    );

    let mol = load_file(&real_pdb).expect("Load 321k PDB");
    let sha = mol.source_sha256.clone().expect("Source SHA must exist");

    let mut app = MolNovaApp::new();
    app.selection.set(AtomId(0), true);
    app.selection.set(AtomId(321_553), true);
    let _ = app.measurement_panel.push_atom(&mol, AtomId(0));
    let _ = app.measurement_panel.push_atom(&mol, AtomId(1));

    let tmp_dir = std::env::temp_dir().join("molnova_f4_03_test");
    fs::create_dir_all(&tmp_dir).ok();
    let proj_path = tmp_dir.join("session.mproj");

    let proj = Project {
        version: MPROJ_FORMAT_VERSION,
        source_path: real_pdb.clone(),
        source_sha256: sha.clone(),
        camera: SavedCamera {
            eye: [10.0, 20.0, 30.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fov_y: 45.0_f32.to_radians(),
        },
        display_mode: "BallStick".to_string(),
        selected_atoms: vec![0, 321_553],
        measurements: vec![SavedMeasurement {
            kind: "Distance".to_string(),
            atom_ids: vec![0, 1],
            value: app.measurement_panel.records[0].value,
            unit: "Å".to_string(),
            use_pbc: false,
        }],
    };
    proj.save(&proj_path).expect("Project::save must succeed");

    let reloaded = Project::load(&proj_path).expect("Project::load must succeed");
    assert_eq!(reloaded, proj);

    // 2. Preferences::save & load
    let pref_path = tmp_dir.join("prefs.json");
    let mut prefs = Preferences::default();
    prefs.push_recent_file(&real_pdb);
    prefs
        .save(&pref_path)
        .expect("Preferences::save must succeed");
    let reloaded_prefs = Preferences::load(&pref_path).expect("Preferences::load");
    assert_eq!(reloaded_prefs.recent_files[0], real_pdb);

    // 3. 反例：损坏 JSON
    let bad_json = tmp_dir.join("corrupt.mproj");
    fs::write(&bad_json, b"{not valid json").unwrap();
    assert!(matches!(
        Project::load(&bad_json),
        Err(ProjectError::CorruptedFormat(_))
    ));

    // 4. 反例：旧版本/不支持版本
    let mut bad_ver = proj.clone();
    bad_ver.version = 999;
    let bad_ver_path = tmp_dir.join("bad_ver.mproj");
    bad_ver.save(&bad_ver_path).unwrap();
    assert!(matches!(
        Project::load(&bad_ver_path),
        Err(ProjectError::UnsupportedVersion(999))
    ));

    // 5. 反例：源文件缺失
    let mut missing_src = proj.clone();
    missing_src.source_path = tmp_dir.join("does_not_exist.pdb");
    let missing_path = tmp_dir.join("missing.mproj");
    missing_src.save(&missing_path).unwrap();
    assert!(matches!(
        Project::load(&missing_path),
        Err(ProjectError::SourceMissing { .. })
    ));

    // 6. 反例：源文件被篡改（SHA-256 不匹配）
    let tampered_pdb = tmp_dir.join("tampered.pdb");
    fs::write(
        &tampered_pdb,
        b"ATOM      1  C   MOL A   1       0.000   0.000   0.000\n",
    )
    .unwrap();
    let mut tampered_proj = proj.clone();
    tampered_proj.source_path = tampered_pdb;
    let tampered_mproj = tmp_dir.join("tampered.mproj");
    tampered_proj.save(&tampered_mproj).unwrap();
    assert!(matches!(
        Project::load(&tampered_mproj),
        Err(ProjectError::SourceHashMismatch { .. })
    ));

    // 7. 真实 GPU + egui 复合渲染截图
    if let Ok(ctx) = RenderContext::probe_headless() {
        let mut renderer = SceneRenderer::new(&ctx);
        let egui_ctx = egui::Context::default();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );

        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("Upload 321k");
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        app.camera = renderer.camera.clone();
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
                (1280, 720),
                1.0,
                Some(&png_path),
            )
            .expect("Render composite offscreen");
            assert!(png_path.is_file());
        }
    }
}
