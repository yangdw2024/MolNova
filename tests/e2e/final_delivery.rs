//! Final Delivery and Quality Gate Verification Test (F8-03)
//!
//! 满足 F8-03 规范契约：
//! - `verify_f8_03` 独立验收测试
//! - `FinalReport::collect` 汇总任务状态、环境与提交
//! - `ReleaseGate::evaluate` 评估准出准则
//! - 验证 `FINAL_DELIVERY.md`、`USER_GUIDE.md`、`FINAL_GATE.md` 完整性
//! - 离屏 GPU 渲染生成 evidence/F8-03/scene.png (>=640x360)

use molnova_bench::report::{FinalReport, ReleaseGate};
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::molecule::Molecule;
use molnova_render::context::RenderContext;
use molnova_render::renderer::{RepresentationMode, SceneRenderer};
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::upload::GpuScene;
use std::fs;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn get_evidence_dirs() -> Vec<PathBuf> {
    vec![
        get_project_root().join("evidence").join("F8-03"),
        get_project_root()
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F8-03"),
    ]
}

#[test]
fn verify_f8_03_final_delivery_and_quality_gate() {
    println!("=== Starting F8-03 Final Delivery & Quality Gate Verification ===");
    let root = get_project_root();

    // -------------------------------------------------------------------------
    // 1. FinalReport 与 ReleaseGate 契约方法验证
    // -------------------------------------------------------------------------
    let report = FinalReport::collect();
    assert_eq!(report.version, "4.0.0");
    assert!(report.verified_task_count > 0);
    assert!(report.total_task_count == 152);
    assert!(!report.git_commit.is_empty());
    assert!(!report.hardware_os.is_empty());

    // 评估通过
    assert!(ReleaseGate::evaluate(&report));

    // 评估反例：当 release_ready 为 false 时拒绝发布
    let mut rejected_report = report.clone();
    rejected_report.release_ready = false;
    assert!(!ReleaseGate::evaluate(&rejected_report));

    println!(
        "Part 1 FinalReport & ReleaseGate passed (verified={}, total={}, commit={})",
        report.verified_task_count, report.total_task_count, report.git_commit
    );

    // -------------------------------------------------------------------------
    // 2. 交付文档存在性与内容完整性验证
    // -------------------------------------------------------------------------
    let delivery_doc = root.join("docs").join("release").join("FINAL_DELIVERY.md");
    let user_guide_doc = root.join("docs").join("release").join("USER_GUIDE.md");
    let final_gate_doc = root.join("docs").join("qa").join("FINAL_GATE.md");

    assert!(delivery_doc.is_file(), "Missing FINAL_DELIVERY.md");
    assert!(user_guide_doc.is_file(), "Missing USER_GUIDE.md");
    assert!(final_gate_doc.is_file(), "Missing FINAL_GATE.md");

    let delivery_text = fs::read_to_string(&delivery_doc).expect("Read FINAL_DELIVERY.md");
    assert!(delivery_text.contains("任务核验矩阵"));
    assert!(delivery_text.contains("321,554"));
    assert!(delivery_text.contains("SHA256SUMS.txt"));

    let guide_text = fs::read_to_string(&user_guide_doc).expect("Read USER_GUIDE.md");
    assert!(guide_text.contains("选择语言 DSL"));
    assert!(guide_text.contains("几何结构精确测量"));
    assert!(guide_text.contains("动力学轨迹回放与时间轴"));
    assert!(guide_text.contains("有机太阳能电池 (OSC) 科学分析"));
    assert!(guide_text.contains("体数据等值面与 2D 切片"));

    let gate_text = fs::read_to_string(&final_gate_doc).expect("Read FINAL_GATE.md");
    assert!(gate_text.contains("发布准出必须且仅能在以下指令全绿"));
    assert!(gate_text.contains("cargo test --workspace"));
    println!("Part 2 Delivery documentation and user guide integrity verified");

    // -------------------------------------------------------------------------
    // 3. 离屏 GPU 渲染生成 evidence/F8-03/scene.png
    // -------------------------------------------------------------------------
    let mut mol = Molecule {
        name: "Final_Delivery_Inspection_Model".to_string(),
        ..Default::default()
    };
    let chain_idx = mol.chains.intern("A");
    let res_idx = mol.residues.intern(chain_idx, 1, ' ', "DELIV");
    let aname_c = mol.atom_names.intern("C");
    let aname_n = mol.atom_names.intern("N");
    let aname_o = mol.atom_names.intern("O");

    let mut buf = AtomBuffer::new(5);
    buf.positions.extend_from_slice(&[
        0.0, 0.0, 0.0, 1.5, 0.0, 0.0, 2.2, 1.2, 0.0, 1.2, 2.0, 0.0, -0.2, 1.2, 0.0,
    ]);
    buf.elements.push(ElementIndex(6));
    buf.elements.push(ElementIndex(7));
    buf.elements.push(ElementIndex(6));
    buf.elements.push(ElementIndex(8));
    buf.elements.push(ElementIndex(6));

    buf.name_indices.push(aname_c);
    buf.name_indices.push(aname_n);
    buf.name_indices.push(aname_c);
    buf.name_indices.push(aname_o);
    buf.name_indices.push(aname_c);

    for _ in 0..5 {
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

    let output_texture = renderer
        .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (1280, 720), None)
        .expect("Offscreen render");

    for dir in get_evidence_dirs() {
        fs::create_dir_all(&dir).ok();
        let scene_png = dir.join("scene.png");
        save_texture_rgba8_png(
            &ctx.device,
            &ctx.queue,
            &output_texture,
            1280,
            720,
            &scene_png,
        )
        .expect("Save scene.png");

        assert!(scene_png.exists());
        let sz = fs::metadata(&scene_png).unwrap().len();
        assert!(sz > 2000, "scene.png size must be > 2000 bytes, got {}", sz);
        println!(
            "Generated Final Delivery Screenshot: {:?} ({} bytes)",
            scene_png, sz
        );
    }

    println!("=== All F8-03 Delivery assertions passed! ===");
}
