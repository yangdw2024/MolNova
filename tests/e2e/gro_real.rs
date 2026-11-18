//! E2E Real GRO Verification (F3-02)
//!
//! 验证 69,110 真实单帧 GRO 端到端闭环：
//! 1. load_file 从用户原 GRO 加载，首原子坐标严格等于 [38.0, 38.51, 31.59] Å (nm 转换自 [3.800, 3.851, 3.159])
//! 2. 验证 3D 盒三轴 (nm 来源 [9.26929, 9.26975, 9.26975] -> Å 视图 [92.6929, 92.6975, 92.6975])，UnitCell::from_gro_box 正确构造且适应负坐标
//! 3. 属性栏残基名/原子名/序号跨 5 位边界 (9999 -> 10000) 互不混入，末尾 69109 负坐标准确
//! 4. AppState::e2e_open_gro_real 状态机闭环与 egui 界面属性/晶胞面板渲染
//! 5. 真实 GPU 复合渲染首帧生成 1024x768 PNG 截图证据

use molnova_app::state::{AppState, LoadStatus};
use molnova_core::molecule::UnitCell;
use molnova_io::load::load_file;
use molnova_render::context::RenderContext;
use molnova_render::renderer::SceneRenderer;
use molnova_render::screenshot::read_texture_rgba8;
use molnova_render::upload::GpuScene;
use std::path::{Path, PathBuf};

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

fn get_evidence_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("..")
        .join("v5_blueprint")
        .join("MolNova_完整核验_全产品无人值守重建包_20261029")
        .join("state")
        .join("evidence")
        .join("F3-02")
}

#[test]
fn verify_f3_02_real_gro_e2e_and_box_closure() {
    let data_dir = get_data_dir();
    let real_gro_path = data_dir.join("FClFCl_md2.gro");
    assert!(
        real_gro_path.is_file(),
        "Real GRO file must exist: {:?}",
        real_gro_path
    );

    // 1. 同步加载真实 GRO 并核验基础属性
    let mol = load_file(&real_gro_path).expect("Failed to load real 69k GRO");
    assert_eq!(
        mol.atom_count(),
        69_110,
        "Atom count must be exactly 69,110"
    );
    assert_eq!(
        mol.source_sha256.as_deref(),
        Some("9197da8bc3290c7f33f2d29ea886d9c56367c000eeae4a584ddb91fbf0c0742c"),
        "Source SHA-256 must match golden reference"
    );

    let xyz_sha = mol.xyz_milli_a_sha256();
    assert_eq!(
        xyz_sha, "bbaba9e025c7ae434cb25beeba62f502209b9114b6be3d37aba577e882b045ce",
        "Milli-Angstrom XYZ SHA-256 must match oracle golden hash"
    );

    // 2. 晶胞与 3D 盒向量核验 (UnitCell::from_gro_box 契约函数测试)
    let box_nm = [9.26929, 9.26975, 9.26975];
    let cell_from_fn = UnitCell::from_gro_box(&box_nm).expect("UnitCell::from_gro_box failed");
    assert!((cell_from_fn.a - 92.6929).abs() < 1e-4);
    assert!((cell_from_fn.b - 92.6975).abs() < 1e-4);
    assert!((cell_from_fn.c - 92.6975).abs() < 1e-4);
    assert!((cell_from_fn.alpha - 90.0).abs() < 1e-3);
    assert!((cell_from_fn.beta - 90.0).abs() < 1e-3);
    assert!((cell_from_fn.gamma - 90.0).abs() < 1e-3);

    let mol_cell = mol.cell.expect("Molecule must have UnitCell from GRO");
    assert!((mol_cell.a - 92.6929).abs() < 1e-4);
    assert!((mol_cell.b - 92.6975).abs() < 1e-4);
    assert!((mol_cell.c - 92.6975).abs() < 1e-4);

    // 负坐标包围盒自适应验证
    let (min_b, max_b) = mol.bounding_box().expect("Bounding box must be present");
    assert!(
        (min_b[0] - (-51.21)).abs() < 1e-2,
        "Min X must be negative (-51.21), got {}",
        min_b[0]
    );
    assert!(
        (min_b[1] - (-39.84)).abs() < 1e-2,
        "Min Y must be negative (-39.84), got {}",
        min_b[1]
    );
    assert!(
        (min_b[2] - (-18.86)).abs() < 1e-2,
        "Min Z must be negative (-18.86), got {}",
        min_b[2]
    );
    assert!(
        (max_b[0] - 131.09).abs() < 1e-2,
        "Max X must be 131.09, got {}",
        max_b[0]
    );

    // 3. AppState 端到端加载与状态机闭环 (e2e_open_gro_real 契约测试)
    let mut app = AppState::new();
    app.e2e_open_gro_real(&real_gro_path)
        .expect("e2e_open_gro_real must succeed");
    assert_eq!(app.load_status, LoadStatus::Ready);
    assert_eq!(app.atom_count(), 69_110);

    // 4. 首原子与跨 5 位边界原子点选验证 (0, 9998, 9999, 69109)
    // 首原子坐标严格等于 [38.0, 38.51, 31.59] Å
    let s0 = app.select_atom(0).expect("Atom 0 must be selectable");
    assert_eq!(s0.atom_id, 0);
    assert_eq!(s0.raw_serial.trim(), "1");
    assert_eq!(s0.res_seq, 1);
    assert_eq!(s0.residue_name, "PT1");
    assert_eq!(s0.atom_name, "C1");
    assert_eq!(s0.element, "C");
    assert!((s0.position[0] - 38.000).abs() < 1e-3);
    assert!((s0.position[1] - 38.510).abs() < 1e-3);
    assert!((s0.position[2] - 31.590).abs() < 1e-3);

    // 9998 号原子 (serial 9999)
    let s9998 = app
        .select_atom(9_998)
        .expect("Atom 9998 must be selectable");
    assert_eq!(s9998.raw_serial.trim(), "9999");
    assert_eq!(s9998.res_seq, 8);
    assert_eq!(s9998.residue_name, "PD4");
    assert_eq!(s9998.atom_name, "H289");
    assert_eq!(s9998.element, "H");
    assert!((s9998.position[0] - 31.950).abs() < 1e-3);
    assert!((s9998.position[1] - 86.110).abs() < 1e-3);
    assert!((s9998.position[2] - 34.740).abs() < 1e-3);

    // 9999 号原子跨 5 位字段边界 (serial 10000，不与原子名混淆)
    let s9999 = app
        .select_atom(9_999)
        .expect("Atom 9999 must be selectable");
    assert_eq!(s9999.raw_serial.trim(), "10000");
    assert_eq!(s9999.res_seq, 8);
    assert_eq!(s9999.residue_name, "PD4");
    assert_eq!(s9999.atom_name, "H290");
    assert_eq!(s9999.element, "H");
    assert!((s9999.position[0] - 33.560).abs() < 1e-3);
    assert!((s9999.position[1] - 86.800).abs() < 1e-3);
    assert!((s9999.position[2] - 34.170).abs() < 1e-3);

    // 末尾 69109 号原子（负坐标 [80.8, -5.97, -10.34] Å）
    let s_last = app
        .select_atom(69_109)
        .expect("Last atom 69109 must be selectable");
    assert_eq!(s_last.atom_id, 69_109);
    assert_eq!(s_last.raw_serial.trim(), "69110");
    assert_eq!(s_last.res_seq, 3);
    assert_eq!(s_last.residue_name, "IC2");
    assert_eq!(s_last.atom_name, "F2");
    assert_eq!(s_last.element, "F");
    assert!((s_last.position[0] - 80.800).abs() < 1e-3);
    assert!((s_last.position[1] - (-5.970)).abs() < 1e-3);
    assert!((s_last.position[2] - (-10.340)).abs() < 1e-3);

    // 负例与清除
    assert!(app.select_atom(69_110).is_none());
    assert!(app.selected_atom.is_none());
    assert!(app.select_atom(1_000_000).is_none());

    // 选回末尾原子用于 UI 渲染展示
    app.select_atom(69_109);

    // 5. 模拟 egui UI 渲染验证（包含 Unit Cell / Box 与 Atom Properties 显示）
    let egui_ctx = egui::Context::default();
    let mut full_output = egui_ctx.run_ui(Default::default(), |ui| {
        app.render_ui(ui);
    });
    full_output.textures_delta.clear();

    // 6. 真实 GPU 复合渲染首帧并生成证据截图
    let ctx = match RenderContext::probe_headless() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Skipping offscreen GPU render (headless probe returned: {e})");
            return;
        }
    };

    let gpu_scene =
        GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("GPU atom upload failed");
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.camera.fit_bounds(
        [min_b[0] as f32, min_b[1] as f32, min_b[2] as f32],
        [max_b[0] as f32, max_b[1] as f32, max_b[2] as f32],
    );

    let evidence_dir = get_evidence_dir();
    std::fs::create_dir_all(&evidence_dir).expect("Failed to create evidence dir");
    let screenshot_path = evidence_dir.join("scene.png");

    let (w, h) = (1024, 768);
    let tex = renderer
        .render_scene_offscreen(&ctx, &gpu_scene, (w, h), Some(&screenshot_path))
        .expect("Headless render failed");

    assert!(screenshot_path.is_file(), "Evidence scene.png must exist");
    let meta = std::fs::metadata(&screenshot_path).expect("Failed to stat screenshot");
    assert!(meta.len() >= 2000, "Screenshot too small: {}", meta.len());

    let pixels =
        read_texture_rgba8(&ctx.device, &ctx.queue, &tex, w, h).expect("Read texture failed");
    let bg = [pixels[0], pixels[1], pixels[2], pixels[3]];
    let non_bg = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| *p != &bg)
        .count();
    assert!(
        non_bg > 5_000,
        "Molecule must occupy significant pixels in viewport, got {}",
        non_bg
    );
}
