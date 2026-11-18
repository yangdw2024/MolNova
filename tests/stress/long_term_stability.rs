//! Long-Term Stability and Visual UI Review Verification Test (F8-04)
//!
//! 满足 F8-04 规范契约：
//! - `verify_f8_04` 独立验收测试
//! - `StressRunner::run` 长期连续运行与内存稳定性评估
//! - `UiReview::capture` 真实离屏 GPU 视口抓取
//! - 验证 `docs/ui/final_review.md` 与 `docs/qa/windows_matrix.md` 完整性
//! - 离屏 GPU 渲染生成 evidence/F8-04/scene.png (>=640x360)

use molnova_bench::stress::StressRunner;
use molnova_bench::ui_review::UiReview;
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::molecule::Molecule;
use molnova_render::context::RenderContext;
use molnova_render::renderer::{RepresentationMode, SceneRenderer};
use molnova_render::upload::GpuScene;
use std::fs;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn get_evidence_dirs() -> Vec<PathBuf> {
    vec![
        get_project_root().join("evidence").join("F8-04"),
        get_project_root()
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F8-04"),
    ]
}

#[test]
fn verify_f8_04_long_term_stability_and_ui_review() {
    println!("=== Starting F8-04 Long-Term Stability & UI Review Verification ===");
    let root = get_project_root();

    // -------------------------------------------------------------------------
    // 1. StressRunner 契约方法验证（正例、反例与边界）
    // -------------------------------------------------------------------------
    // 反例：0 迭代必须失败
    let zero_res = StressRunner::run(0);
    assert!(zero_res.is_err(), "Iterations=0 must return Err");

    // 正例：执行 200 次高频空间几何旋转与内存分配/回收循环
    let stress_res = StressRunner::run(200);
    assert!(stress_res.is_ok(), "StressRunner::run(200) must succeed");
    let report = stress_res.unwrap();
    assert_eq!(report.iterations, 200);
    assert!(report.stable, "Memory must remain stable during stress run");
    assert!(report.final_bytes > 0);
    println!(
        "StressRunner passed: iterations={}, initial={} B, peak={} B, final={} B, elapsed={} ms, stable={}",
        report.iterations,
        report.initial_bytes,
        report.peak_bytes,
        report.final_bytes,
        report.elapsed_ms,
        report.stable
    );

    // -------------------------------------------------------------------------
    // 2. 交付文档存在性与内容完整性验证
    // -------------------------------------------------------------------------
    let review_doc = root.join("docs").join("ui").join("final_review.md");
    let matrix_doc = root.join("docs").join("qa").join("windows_matrix.md");

    assert!(review_doc.is_file(), "Missing docs/ui/final_review.md");
    assert!(matrix_doc.is_file(), "Missing docs/qa/windows_matrix.md");

    let review_text = fs::read_to_string(&review_doc).expect("Read final_review.md");
    assert!(review_text.contains("审查标准与环境基线"));
    assert!(review_text.contains("顶部菜单栏 (File Menu)"));
    assert!(review_text.contains("左侧结构树 (Structure Tree)"));
    assert!(review_text.contains("着色与表现 (Rendering Panel)"));
    assert!(review_text.contains("高级选择语言 (Selection Panel)"));
    assert!(review_text.contains("几何测量面板 (Measurement)"));
    assert!(review_text.contains("时间轴控制面板 (Timeline)"));
    assert!(review_text.contains("OSC 材料分析 (OSC Panel)"));
    assert!(review_text.contains("体数据面板 (Volume Panel)"));
    assert!(review_text.contains("PASS"));

    let matrix_text = fs::read_to_string(&matrix_doc).expect("Read windows_matrix.md");
    assert!(matrix_text.contains("Windows 11 24H2"));
    assert!(matrix_text.contains("Windows 10 22H2"));
    assert!(matrix_text.contains("NVIDIA"));
    assert!(matrix_text.contains("AMD"));
    assert!(matrix_text.contains("Intel"));
    assert!(matrix_text.contains("WARP"));
    println!("Part 2 UI review & Windows compatibility documentation verified");

    // -------------------------------------------------------------------------
    // 3. UiReview::capture 真实离屏 GPU 视口截图生成
    // -------------------------------------------------------------------------
    let mut mol = Molecule {
        name: "UI_Review_Stability_Scene".to_string(),
        ..Default::default()
    };
    let chain_idx = mol.chains.intern("A");
    let res_idx = mol.residues.intern(chain_idx, 1, ' ', "STABL");
    let aname_c = mol.atom_names.intern("C");
    let aname_n = mol.atom_names.intern("N");
    let aname_o = mol.atom_names.intern("O");
    let aname_s = mol.atom_names.intern("S");

    let mut buf = AtomBuffer::new(6);
    buf.positions.extend_from_slice(&[
        0.0, 0.0, 0.0, 1.5, 0.0, 0.0, 2.2, 1.2, 0.0, 1.2, 2.2, 0.0, -0.2, 1.5, 0.0, 0.5, 3.2, 0.0,
    ]);
    buf.elements.push(ElementIndex(6)); // C
    buf.elements.push(ElementIndex(7)); // N
    buf.elements.push(ElementIndex(6)); // C
    buf.elements.push(ElementIndex(8)); // O
    buf.elements.push(ElementIndex(6)); // C
    buf.elements.push(ElementIndex(16)); // S

    buf.name_indices.push(aname_c);
    buf.name_indices.push(aname_n);
    buf.name_indices.push(aname_c);
    buf.name_indices.push(aname_o);
    buf.name_indices.push(aname_c);
    buf.name_indices.push(aname_s);

    for _ in 0..6 {
        buf.residue_indices.push(res_idx);
        buf.chain_indices.push(chain_idx);
    }
    mol.atoms = buf;

    let ctx = RenderContext::probe_headless().expect("Headless GPU probe must succeed");
    let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("Upload scene");

    let mut renderer = SceneRenderer::new(&ctx);
    renderer.set_representation(RepresentationMode::BallStick);
    renderer
        .camera
        .fit_bounds([-5.0, -5.0, -5.0], [5.0, 5.0, 5.0]);
    renderer.sync_camera_uniforms(&ctx.queue);

    for dir in get_evidence_dirs() {
        fs::create_dir_all(&dir).ok();
        let scene_png = dir.join("scene.png");
        let captured = UiReview::capture(&ctx, &mut renderer, &gpu_scene, &scene_png)
            .expect("UiReview::capture must succeed");

        assert!(captured.exists());
        let sz = fs::metadata(&captured).unwrap().len();
        assert!(sz > 2000, "scene.png size must be > 2000 bytes, got {}", sz);
        println!("Captured UI Review Scene: {:?} ({} bytes)", captured, sz);
    }

    println!("=== All F8-04 Long-Term Stability & UI Review assertions passed! ===");
}
