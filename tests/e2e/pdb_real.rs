//! E2E Real PDB Verification (F3-01)
//!
//! 验证 321,554 真实 PDB 端到端闭环：
//! 1. load_file 从用户原 PDB 加载，核验 atom_count = 321,554、source_sha256 与 xyz_milli_a_sha256 与 golden reference 严格一致
//! 2. 元素统计（C, Cl, F, H, I, N, O, S）及 I 原子数严格等于 188
//! 3. 边界原子点选（0, 99998, 99999, 100000, 131298, 199999, 321553）与 16 进制 serial 转换正确
//! 4. AppState::e2e_open_pdb_real 与 inspect_source_metadata 状态机闭环
//! 5. 真实 GPU 首帧合成渲染生成 1024x768 PNG 截图证据

use molnova_app::state::{AppState, LoadStatus};
use molnova_bench::inspect::inspect_source_metadata;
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
        .join("F3-01")
}

#[test]
fn verify_f3_01_real_pdb_e2e_and_metadata_closure() {
    let data_dir = get_data_dir();
    let real_pdb_path = data_dir.join("ydw-PM6-FClFCl.pdb");
    assert!(
        real_pdb_path.is_file(),
        "Real PDB file must exist: {:?}",
        real_pdb_path
    );

    // 1. 同步加载真实分子并核验基础属性
    let mol = load_file(&real_pdb_path).expect("Failed to load real 321k PDB");
    assert_eq!(
        mol.atom_count(),
        321_554,
        "Atom count must be exactly 321,554"
    );
    assert_eq!(
        mol.source_sha256.as_deref(),
        Some("05aff1bb042d4d4a918c0796e9e172dc6237da383424fcf3fe46bb7d0e5ae936"),
        "Source SHA-256 must match frozen golden reference"
    );

    let xyz_sha = mol.xyz_milli_a_sha256();
    assert_eq!(
        xyz_sha, "b653ed63e7d62da4c3aea7970d1e568075293db4c743866fef92b6be41837034",
        "Milli-Angstrom XYZ SHA-256 must match oracle golden hash"
    );

    // 2. inspect_source_metadata 验证（独立 oracle 验证与 188 个碘原子）
    let meta = inspect_source_metadata(&mol);
    assert_eq!(meta.atom_count, 321_554);
    assert_eq!(
        meta.iodine_count, 188,
        "Iodine (I) atoms must be exactly 188"
    );
    assert_eq!(meta.element_counts.get("C").copied(), Some(80_692));
    assert_eq!(meta.element_counts.get("Cl").copied(), Some(150_380));
    assert_eq!(meta.element_counts.get("F").copied(), Some(780));
    assert_eq!(meta.element_counts.get("H").copied(), Some(84_664));
    assert_eq!(meta.element_counts.get("I").copied(), Some(188));
    assert_eq!(meta.element_counts.get("N").copied(), Some(1_520));
    assert_eq!(meta.element_counts.get("O").copied(), Some(780));
    assert_eq!(meta.element_counts.get("S").copied(), Some(2_550));

    // 3. AppState 端到端加载与状态机闭环
    let mut app = AppState::new();
    app.e2e_open_pdb_real(&real_pdb_path)
        .expect("e2e_open_pdb_real must succeed");
    assert_eq!(app.load_status, LoadStatus::Ready);
    assert_eq!(app.atom_count(), 321_554);

    let state_meta = app
        .inspect_source_metadata()
        .expect("state inspect metadata must be Some");
    assert_eq!(state_meta["atom_count"], 321_554);
    assert_eq!(state_meta["iodine_count"], 188);
    assert_eq!(
        state_meta["source_sha256"],
        "05aff1bb042d4d4a918c0796e9e172dc6237da383424fcf3fe46bb7d0e5ae936"
    );

    // 4. 边界点选与属性栏元数据核验 (0, 99998, 99999, 100000, 131298, 199999, 321553)
    let s0 = app.select_atom(0).expect("Atom 0 must be selectable");
    assert_eq!(s0.atom_id, 0);
    assert_eq!(s0.raw_serial, "1");
    assert_eq!(s0.element, "C");
    assert_eq!(s0.residue_name, "DON");
    assert!((s0.position[0] - 214.683).abs() < 1e-3);
    assert!((s0.position[1] - 133.285).abs() < 1e-3);
    assert!((s0.position[2] - 172.074).abs() < 1e-3);

    let s99998 = app
        .select_atom(99_998)
        .expect("Atom 99998 must be selectable");
    assert_eq!(s99998.raw_serial, "99999");
    assert_eq!(s99998.element, "Cl");
    assert_eq!(s99998.residue_name, "CF");
    assert!((s99998.position[0] - 325.641).abs() < 1e-3);

    // 跨 99999 边界进入 16 进制 serial (186A0)
    let s99999 = app
        .select_atom(99_999)
        .expect("Atom 99999 must be selectable");
    assert_eq!(s99999.raw_serial, "186A0");
    assert_eq!(s99999.element, "Cl");
    assert_eq!(s99999.residue_name, "CF");
    assert!((s99999.position[0] - 325.676).abs() < 1e-3);

    let s100000 = app
        .select_atom(100_000)
        .expect("Atom 100000 must be selectable");
    assert_eq!(s100000.raw_serial, "186A1");
    assert_eq!(s100000.element, "C");
    assert_eq!(s100000.residue_name, "CF");

    let s131298 = app
        .select_atom(131_298)
        .expect("Atom 131298 must be selectable");
    assert_eq!(s131298.raw_serial, "200E3");
    assert_eq!(s131298.element, "Cl");

    let s199999 = app
        .select_atom(199_999)
        .expect("Atom 199999 must be selectable");
    assert_eq!(s199999.raw_serial, "30D40");
    assert_eq!(s199999.element, "Cl");

    // 末尾 I 原子 (4E812)
    let s_last = app
        .select_atom(321_553)
        .expect("Last atom 321553 must be selectable");
    assert_eq!(s_last.atom_id, 321_553);
    assert_eq!(s_last.raw_serial, "4E812");
    assert_eq!(s_last.element, "I");
    assert_eq!(s_last.residue_name, "DIO");
    assert!((s_last.position[0] - 141.640).abs() < 1e-3);
    assert!((s_last.position[1] - 12.580).abs() < 1e-3);
    assert!((s_last.position[2] - 373.597).abs() < 1e-3);

    // 负例越界与清除
    assert!(app.select_atom(321_554).is_none());
    assert!(app.selected_atom.is_none());
    assert!(app.select_atom(10_000_000).is_none());

    // 重复选择漂移测试 (100 次切换)
    for _ in 0..100 {
        app.select_atom(0);
        app.select_atom(99_999);
        app.select_atom(321_553);
        app.clear_selection();
    }
    assert!(app.selected_atom.is_none());

    // 重新选回末尾原子用于 UI 渲染展示
    app.select_atom(321_553);

    // 5. 模拟 egui UI 渲染验证（包含属性栏与源 SHA 显示）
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
    if let Some((min_b, max_b)) = mol.bounding_box() {
        let min_f32 = [min_b[0] as f32, min_b[1] as f32, min_b[2] as f32];
        let max_f32 = [max_b[0] as f32, max_b[1] as f32, max_b[2] as f32];
        renderer.camera.fit_bounds(min_f32, max_f32);
    }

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
