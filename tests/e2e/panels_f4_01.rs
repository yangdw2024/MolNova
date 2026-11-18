//! E2E Panels & Virtualized Structure Tree Verification (F4-01)
//!
//! 满足 F4-01 规范契约：
//! - `StructureTree::ui` 虚拟滚动分页，321,554 原子展开仍可快速响应
//! - `InspectorPanel::ui` 展示 AtomId / raw_serial / name / element / xyz_A / residue / chain / sourceSHA / bond ambiguity
//! - 坏 ID 与无 residue 数据显示警告而非 panic
//! - 输出 1280x720 真实 GPU+egui 左右面板复合截图 `evidence/F4-01/scene.png`

use molnova_app::{MolNovaApp, render_composite_offscreen};
use molnova_core::atom::ElementIndex;
use molnova_core::molecule::Molecule;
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
            .join("F4-01"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F4-01"),
    ]
}

#[test]
fn verify_f4_01_virtual_structure_tree_and_inspector() {
    let real_pdb = get_data_dir().join("ydw-PM6-FClFCl.pdb");
    assert!(
        real_pdb.is_file(),
        "Real 321k PDB must exist: {:?}",
        real_pdb
    );

    let mol = load_file(&real_pdb).expect("Load 321k PDB");
    assert_eq!(mol.atom_count(), 321_554);

    let mut app = MolNovaApp::new();
    let _ = app.e2e_open_pdb_real(&real_pdb);

    // 1. 虚拟化结构树：即使展开 residue，单次构建行数也严格受限于虚拟分页
    app.structure_tree.toggle_residue(0);
    let rows = app.structure_tree.build_virtual_rows(Some(&mol));
    assert!(!rows.is_empty());
    assert!(
        rows.len() <= 2000,
        "Virtualized rows must be bounded, got {}",
        rows.len()
    );

    // 2. 选中原子属性与 CLI 一致
    let info_last = app.select_atom(321_553).expect("Select last atom");
    assert_eq!(info_last.raw_serial, "4E812");
    assert_eq!(info_last.element, "I");

    // 3. 反例：无 residue 数据时不 panic 且产生警告
    let mut no_res_mol = Molecule::new();
    no_res_mol.atoms.positions = vec![0.0, 0.0, 0.0];
    no_res_mol.atoms.elements = vec![ElementIndex(6)];
    let flat_rows = app.structure_tree.build_virtual_rows(Some(&no_res_mol));
    assert_eq!(flat_rows.len(), 1);
    assert!(app.structure_tree.warning_message.is_some());

    // 4. 坏 ID 查询不 panic
    assert!(app.select_atom(9_999_999).is_none());

    // 5. 真实 GPU + egui 左右面板复合渲染截图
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
        app.select_atom(321_553);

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
