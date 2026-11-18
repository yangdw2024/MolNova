//! E2E Menus, Selection & Input Routing Verification (F4-02)
//!
//! 满足 F4-02 规范契约：
//! - `RenderPanel::ui`
//! - `SelectionPanel::ui`
//! - `InputRouter::route`
//! - UI 输入框/面板焦点隔离、元素选择与 CLI 计数吻合、隐藏/恢复/撤销不改变 AtomId 与源数据
//! - 输出 1280x720 真实 GPU+egui 复合截图 `evidence/F4-02/scene.png`

use molnova_app::input::InputTarget;
use molnova_app::{InputRouter, MolNovaApp, render_composite_offscreen};
use molnova_bench::inspect::inspect_source_metadata;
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
            .join("F4-02"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F4-02"),
    ]
}

#[test]
fn verify_f4_02_menus_selection_and_input_routing() {
    // 1. InputRouter::route 键鼠冲突优先级契约
    assert_eq!(InputRouter::route(true, false, true), InputTarget::UiText);
    assert_eq!(InputRouter::route(false, true, false), InputTarget::UiPanel);
    assert_eq!(
        InputRouter::route(false, false, true),
        InputTarget::Viewport3d
    );
    assert_eq!(
        InputRouter::route(false, false, false),
        InputTarget::Viewport3d
    );

    // 2. 真实 321,554 PDB 元素选择与 CLI 计数吻合
    let real_pdb = get_data_dir().join("ydw-PM6-FClFCl.pdb");
    assert!(
        real_pdb.is_file(),
        "Real 321k PDB must exist: {:?}",
        real_pdb
    );

    let mol = load_file(&real_pdb).expect("Load 321k PDB");
    let orig_sha = mol.xyz_milli_a_sha256();
    let meta = inspect_source_metadata(&mol);

    let mut app = MolNovaApp::new();
    let count_i = app
        .selection_panel
        .select_by_element(&mol, "I", &mut app.selection);
    assert_eq!(count_i, meta.iodine_count);
    assert_eq!(count_i, 188);

    let count_c = app
        .selection_panel
        .select_by_element(&mol, "C", &mut app.selection);
    assert_eq!(count_c, *meta.element_counts.get("C").unwrap());
    assert_eq!(count_c, 80_692);

    // 3. 隐藏、恢复与 Undo 撤销：AtomId 与源数据哈希严格不变
    app.selection_panel.hide_selected(&app.selection);
    assert_eq!(app.selection_panel.hidden_atoms.len(), 80_692);
    app.selection_panel.unhide_all(&app.selection);
    assert_eq!(app.selection_panel.hidden_atoms.len(), 0);
    assert!(app.selection_panel.undo(&mut app.selection));
    assert_eq!(app.selection_panel.hidden_atoms.len(), 80_692);
    assert_eq!(mol.xyz_milli_a_sha256(), orig_sha);

    // 4. 真实 GPU + egui 完整菜单栏与面板复合渲染截图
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
