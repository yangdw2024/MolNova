//! E2E Export PNG, CSV & Scientific Report Verification (F4-04)
//!
//! 满足 F4-04 规范契约：
//! - `export_png`
//! - `export_selection_csv`
//! - `export_scientific_report`
//! - 0 选中与无效路径返回可读错误且绝不创建空文件

use molnova_app::export::{export_png, export_scientific_report, export_selection_csv};
use molnova_app::{MolNovaApp, render_composite_offscreen};
use molnova_core::atom::AtomId;
use molnova_core::selection::SelectionSet;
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
            .join("F4-04"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F4-04"),
    ]
}

#[test]
fn verify_f4_04_png_csv_and_scientific_report() {
    let real_pdb = get_data_dir().join("ydw-PM6-FClFCl.pdb");
    assert!(real_pdb.is_file());
    let mol = load_file(&real_pdb).expect("Load 321k PDB");

    let tmp_dir = std::env::temp_dir().join("molnova_f4_04_test");
    fs::create_dir_all(&tmp_dir).ok();

    // 1. 反例：0 选中导出 CSV 必须返回 Err 且不创建文件
    let empty_sel = SelectionSet::new();
    let empty_csv = tmp_dir.join("should_not_exist.csv");
    let _ = fs::remove_file(&empty_csv);
    assert!(export_selection_csv(&mol, &empty_sel, &empty_csv).is_err());
    assert!(!empty_csv.exists(), "Must not create empty CSV file");

    // 2. 反例：不存在目录导出 CSV 必须返回 Err
    let mut sel = SelectionSet::new();
    sel.set(AtomId(0), true);
    sel.set(AtomId(99_999), true);
    sel.set(AtomId(321_553), true);
    let bad_path = tmp_dir.join("nonexistent_dir").join("out.csv");
    assert!(export_selection_csv(&mol, &sel, &bad_path).is_err());

    // 3. 正例：导出选中原子 CSV，行数严格等于选中数 + 1 (表头)
    let ok_csv = tmp_dir.join("selected.csv");
    let written = export_selection_csv(&mol, &sel, &ok_csv).expect("Export CSV");
    assert_eq!(written, 3);
    let csv_text = fs::read_to_string(&ok_csv).unwrap();
    let lines: Vec<&str> = csv_text.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(csv_text.contains("4E812"));
    assert!(csv_text.contains("186A0"));

    // 4. 正例：导出科研报告
    let report_path = tmp_dir.join("report.md");
    export_scientific_report(&mol, &sel, &[], &report_path).expect("Export report");
    let report_text = fs::read_to_string(&report_path).unwrap();
    assert!(report_text.contains("321554"));

    // 5. 真实 GPU 渲染与 export_png 导出
    if let Ok(ctx) = RenderContext::probe_headless() {
        let mut renderer = SceneRenderer::new(&ctx);
        let egui_ctx = egui::Context::default();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );

        let mut app = MolNovaApp::new();
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("Upload 321k");
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        app.camera = renderer.camera.clone();
        app.active_scene = Some(Arc::new(mol));

        let tex = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&gpu_scene),
            (1280, 720),
            1.0,
            None,
        )
        .expect("Render composite offscreen");

        for dir in get_evidence_dirs() {
            fs::create_dir_all(&dir).ok();
            let png_path = dir.join("scene.png");
            export_png(&ctx.device, &ctx.queue, &tex, 1280, 720, &png_path).expect("export_png");
            assert!(png_path.is_file());
            assert!(fs::metadata(&png_path).unwrap().len() > 2000);
        }
    }
}
