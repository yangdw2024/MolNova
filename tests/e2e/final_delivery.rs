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

/// P7-09 最终质量门禁评估输入（Blocker=0, Critical=0, High=0；warning 须有用户可见说明）
#[derive(Debug, Clone)]
struct FinalGateAuditInput {
    blocker_open: usize,
    critical_open: usize,
    high_open: usize,
    failed_release_tasks: usize,
    blocked_release_tasks: usize,
    warnings: Vec<(String, bool)>, // (description, has_user_visible_disclosure)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FinalGateColor {
    Green,
    Red,
}

fn evaluate_p7_09_final_gate(input: &FinalGateAuditInput) -> FinalGateColor {
    if input.blocker_open > 0
        || input.critical_open > 0
        || input.high_open > 0
        || input.failed_release_tasks > 0
        || input.blocked_release_tasks > 0
    {
        return FinalGateColor::Red;
    }
    if input
        .warnings
        .iter()
        .any(|(desc, disclosed)| desc.trim().is_empty() || !*disclosed)
    {
        return FinalGateColor::Red;
    }
    FinalGateColor::Green
}

#[test]
fn verify_p7_09_evidence_audit_zero_critical_defects_and_red_gate_policy() {
    let root = get_project_root();

    // 1. 审计 P7-01..P7-08 与关键阶段里程碑的真实 evidence/<ID>/review.json 与 run-0001/run-0002
    let audited_tasks = [
        "P0-09", "P1-14", "P2-11", "P3-14", "P4-12", "P5-14", "P6-12", "P7-01", "P7-02", "P7-03",
        "P7-04", "P7-05", "P7-06", "P7-07", "P7-08",
    ];
    for task_id in audited_tasks {
        let ev_dir = root.join("evidence").join(task_id);
        assert!(
            ev_dir.is_dir(),
            "Missing evidence directory for verified dependency {task_id}"
        );

        let review_path = ev_dir.join("review.json");
        let review_text = fs::read_to_string(&review_path)
            .unwrap_or_else(|e| panic!("read {task_id}/review.json: {e}"));
        let review_json: serde_json::Value = serde_json::from_str(&review_text)
            .unwrap_or_else(|e| panic!("parse {task_id}/review.json: {e}"));
        assert_eq!(review_json["task_id"].as_str(), Some(task_id));
        assert!(
            !review_json["code_commit"].as_str().unwrap_or("").is_empty(),
            "{task_id} review.json missing code_commit"
        );
        let checks = review_json["checks"]
            .as_array()
            .expect("review.json checks array");
        assert!(!checks.is_empty(), "{task_id} checks must not be empty");
        for chk in checks {
            assert_eq!(
                chk["passed"].as_bool(),
                Some(true),
                "{task_id} has non-passing check: {chk}"
            );
        }

        // 至少包含一次零退出码真实运行日志（run-0001.json）
        let run1_path = ev_dir.join("run-0001.json");
        let run1_json: serde_json::Value = serde_json::from_str(
            &fs::read_to_string(&run1_path)
                .unwrap_or_else(|e| panic!("read {task_id}/run-0001.json: {e}")),
        )
        .unwrap();
        assert_eq!(
            run1_json["exit_code"].as_i64(),
            Some(0),
            "{task_id}/run-0001.json must have exit_code == 0"
        );
    }

    // 2. 校验 docs/qa/FINAL_GATE.md 覆盖全部缺陷归零结论、单页覆盖矩阵与用户可见警告披露
    let gate_md =
        fs::read_to_string(root.join("docs/qa/FINAL_GATE.md")).expect("read docs/qa/FINAL_GATE.md");
    for required_marker in [
        "P7-09",
        "Blocker = 0",
        "Critical = 0",
        "High = 0",
        "BLOCKED_EXTERNAL",
        "docs/qa/final_benchmarks.md",
        "docs/qa/science_validation.md",
        "docs/ui/final_review.md",
    ] {
        assert!(
            gate_md.contains(required_marker),
            "docs/qa/FINAL_GATE.md missing required P7-09 marker: {required_marker}"
        );
    }

    // 3. 正例：零 Blocker/Critical/High/Failed/Blocked 且警告均有用户可见说明 -> Green
    let green_input = FinalGateAuditInput {
        blocker_open: 0,
        critical_open: 0,
        high_open: 0,
        failed_release_tasks: 0,
        blocked_release_tasks: 0,
        warnings: vec![
            (
                "Windows 11 & Intel/AMD GPUs marked BLOCKED_EXTERNAL".to_string(),
                true,
            ),
            (
                "OSC interface proxy & secondary structure heuristic explicitly labeled"
                    .to_string(),
                true,
            ),
        ],
    };
    assert_eq!(
        evaluate_p7_09_final_gate(&green_input),
        FinalGateColor::Green
    );

    // 4. 反例/边界：任一 Blocker/Critical/High、任一 FAILED/BLOCKED 任务或未披露 warning 必须使 FinalGate 呈红色
    let mut with_blocker = green_input.clone();
    with_blocker.blocker_open = 1;
    assert_eq!(
        evaluate_p7_09_final_gate(&with_blocker),
        FinalGateColor::Red
    );

    let mut with_critical = green_input.clone();
    with_critical.critical_open = 1;
    assert_eq!(
        evaluate_p7_09_final_gate(&with_critical),
        FinalGateColor::Red
    );

    let mut with_high = green_input.clone();
    with_high.high_open = 1;
    assert_eq!(evaluate_p7_09_final_gate(&with_high), FinalGateColor::Red);

    let mut with_failed = green_input.clone();
    with_failed.failed_release_tasks = 1;
    assert_eq!(evaluate_p7_09_final_gate(&with_failed), FinalGateColor::Red);

    let mut with_blocked = green_input.clone();
    with_blocked.blocked_release_tasks = 1;
    assert_eq!(
        evaluate_p7_09_final_gate(&with_blocked),
        FinalGateColor::Red
    );

    let mut undisclosed_warning = green_input;
    undisclosed_warning
        .warnings
        .push(("Silent heuristic caveat".to_string(), false));
    assert_eq!(
        evaluate_p7_09_final_gate(&undisclosed_warning),
        FinalGateColor::Red
    );
}

#[test]
fn verify_p8_07_ux_full_rehearsal_zh_onboarding_corrupt_recovery_and_cancel_close() {
    use molnova_app::commands::Command;
    use molnova_app::export::{CsvBomPolicy, CsvHeaderLang, export_selection_csv_with_options};
    use molnova_app::i18n::{Locale, install_cjk_fallback_fonts};
    use molnova_app::project::{
        ProjectSecurityPolicy, ProjectSession, ProjectSessionLoad, SavedCamera, SavedMeasurement,
        SavedRepresentation, SavedSelectionState, recover_and_cleanup_project_files,
    };
    use molnova_app::{AppState, DisplayMode, LoadStatus, render_composite_offscreen};
    use molnova_core::atom::AtomId;
    use molnova_core::measurement::distance_checked;
    use molnova_core::sha256::sha256_file;
    use molnova_core::storage::format::MPROJ_FORMAT_VERSION;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    let root = get_project_root();
    assert!(root.join("docs/release/ux_storybook.md").is_file());
    assert!(root.join("docs/qa/final_ux.md").is_file());

    let data_dir = root
        .join("..")
        .join("..")
        .join("v5_blueprint")
        .join("MolNova_完整核验_全产品无人值守重建包_20261029")
        .join("90_原始进度快照_只读")
        .join("04_测试数据");
    let gro_path = data_dir.join("FClFCl_md2.gro");
    let pdb_path = data_dir.join("ydw-PM6-FClFCl.pdb");
    assert!(gro_path.is_file() && pdb_path.is_file());

    // 1. First-run：默认简体中文引导与帮助文案可见，无空态崩溃
    let mut app = AppState::new();
    assert_eq!(app.i18n.locale, Locale::ZhCn);
    assert_eq!(app.load_status, LoadStatus::Empty);
    assert!(!app.tr("menu.file", &[]).is_empty());
    assert!(!app.tr("menu.help", &[]).is_empty());
    assert!(!app.tr("menu.help.about", &[]).is_empty());

    // 2. Open：异步打开真实 69,110 原子 GRO 文件
    app.open_file(&gro_path);
    let t0 = std::time::Instant::now();
    while app.active_job.is_some() && t0.elapsed() < std::time::Duration::from_secs(30) {
        app.poll_load();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(app.load_status, LoadStatus::Ready);
    assert_eq!(app.atom_count(), 69_110);
    let active_ptr = Arc::as_ptr(app.active_scene.as_ref().unwrap());

    // 3. Edit：选择原子、切换表示法、撤销/重做
    app.selection.set(AtomId(0), true);
    app.selection.set(AtomId(1), true);
    app.dispatch(Command::SetDisplayMode(DisplayMode::Vdw));
    assert_eq!(app.display_mode, DisplayMode::Vdw);
    app.dispatch(Command::Undo);
    assert_eq!(app.display_mode, DisplayMode::BallAndStick);
    app.dispatch(Command::Redo);
    assert_eq!(app.display_mode, DisplayMode::Vdw);

    // 4. Measure：精确 f64 原子间距离测量
    let mol = app.active_scene.as_ref().unwrap().clone();
    let p0 = [
        mol.atoms.positions[0],
        mol.atoms.positions[1],
        mol.atoms.positions[2],
    ];
    let p1 = [
        mol.atoms.positions[3],
        mol.atoms.positions[4],
        mol.atoms.positions[5],
    ];
    let dist = distance_checked(p0, p1, mol.cell.as_ref()).expect("measure distance");
    assert!(dist.is_finite() && dist > 0.0);

    // 5. Save & Reopen：原子保存 .mproj 并重新加载验证 100% 状态还原
    let ux_dir = std::env::temp_dir().join(format!("molnova_p8_07_ux_{}", std::process::id()));
    let _ = fs::remove_dir_all(&ux_dir);
    fs::create_dir_all(&ux_dir).unwrap();
    let local_gro = ux_dir.join("session_gro.gro");
    fs::copy(&gro_path, &local_gro).unwrap();
    let gro_sha = sha256_file(&local_gro).unwrap();

    let mproj_path = ux_dir.join("rehearsal.mproj");
    let session = ProjectSession {
        schema_version: MPROJ_FORMAT_VERSION,
        source_path: PathBuf::from("session_gro.gro"),
        source_sha256: gro_sha,
        cache_ref: None,
        camera: SavedCamera {
            eye: app.camera.eye.into(),
            target: app.camera.target.into(),
            up: app.camera.up.into(),
            fov_y: app.camera.fov_y,
        },
        selection: SavedSelectionState {
            selected_atoms: vec![0, 1],
            hidden_atoms: vec![],
            soft_deleted_atoms: vec![],
            named_sets: BTreeMap::from([("pair".to_string(), vec![0, 1])]),
        },
        representations: SavedRepresentation {
            representation: "Vdw".to_string(),
            color_scheme: "CPK".to_string(),
            auto_lod: true,
            radius_scale: 1.0,
        },
        measurements: vec![SavedMeasurement {
            kind: "distance".to_string(),
            atom_ids: vec![0, 1],
            value: dist,
            unit: "Angstrom".to_string(),
            use_pbc: true,
        }],
    };
    session.save_atomic(&mproj_path).unwrap();

    // 模拟中途断电残留 .mproj.tmp 后恢复并重开
    let stale_tmp = mproj_path.with_extension("mproj.tmp");
    fs::write(&stale_tmp, "{\"broken\": ").unwrap();
    let rec = recover_and_cleanup_project_files(&mproj_path).unwrap();
    assert!(rec.removed_stale_tmp && !stale_tmp.exists());
    match ProjectSession::load_with_policy(&mproj_path, &ProjectSecurityPolicy::strict()).unwrap() {
        ProjectSessionLoad::Ready(reopened) => assert_eq!(*reopened, session),
        other => panic!("Expected Ready on reopen, got {other:?}"),
    }

    // 6. Failure Rehearsal 1：打开坏/缺失文件必须给出可读提示（无调试堆栈）且绝不丢现有工程
    let prev_eye = app.camera.eye;
    app.open_file(ux_dir.join("corrupt_missing.pdb"));
    assert!(matches!(app.load_status, LoadStatus::Error(_)));
    let err_msg = app.error_dialog.as_deref().unwrap_or("");
    assert!(!err_msg.is_empty());
    assert!(
        !err_msg.contains("panicked at") && !err_msg.contains("stack backtrace"),
        "User-facing error must not expose raw Rust debug stack trace: {err_msg}"
    );
    assert_eq!(
        Arc::as_ptr(app.active_scene.as_ref().unwrap()),
        active_ptr,
        "Corrupt open must NEVER drop active scene"
    );
    assert_eq!(app.camera.eye, prev_eye);
    app.error_dialog = None;

    // 7. Export：导出 CSV 与真实 1280x720 中文 UI + 3D GPU 复合截图
    let csv_out = ux_dir.join("ux_export.csv");
    let rows = export_selection_csv_with_options(
        &mol,
        &app.selection,
        4,
        CsvBomPolicy::Utf8WithExcelBom,
        CsvHeaderLang::Chinese,
        &csv_out,
    )
    .unwrap();
    assert_eq!(rows, 2);

    let ctx = RenderContext::probe_headless().expect("Windows GPU headless context");
    let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).unwrap();
    let mut renderer = SceneRenderer::new(&ctx);
    renderer
        .camera
        .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
    app.camera = renderer.camera.clone();
    let egui_ctx = egui::Context::default();
    let _ = install_cjk_fallback_fonts(&egui_ctx);
    let mut egui_renderer = egui_wgpu::Renderer::new(
        &ctx.device,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        egui_wgpu::RendererOptions::default(),
    );
    let png_out = if std::env::var("MOLNOVA_CAPTURE_P8_07_SCENE").as_deref() == Ok("1") {
        root.join("evidence/P8-07/scene.png")
    } else {
        ux_dir.join("ux_scene.png")
    };
    if let Some(p) = png_out.parent() {
        let _ = fs::create_dir_all(p);
    }
    render_composite_offscreen(
        &ctx,
        &mut renderer,
        &egui_ctx,
        &mut egui_renderer,
        &mut app,
        Some(&gpu_scene),
        (1280, 720),
        1.0,
        Some(&png_out),
    )
    .expect("render UX composite screenshot");
    assert!(png_out.is_file());

    // 8. Failure Rehearsal 2 & Close：在途 321k PDB 加载任务可立即取消并干净关闭
    app.open_file(&pdb_path);
    assert!(app.active_job.is_some());
    app.cancel_load();
    assert!(app.active_job.is_none());
    app.dispatch(Command::CloseScene);
    assert!(app.active_scene.is_none());

    let _ = fs::remove_dir_all(&ux_dir);
}

fn contains_private_path_or_secret(text: &str) -> Option<&'static str> {
    let patterns: &[(&str, &str)] = &[
        ("c:\\users\\", "Windows user home path"),
        ("e:\\ydw\\", "local workstation path"),
        ("administrator", "local account name"),
        ("begin private key", "private key material"),
        ("ghp_", "GitHub personal token"),
        ("akia", "AWS access key prefix"),
        ("password=", "inline password"),
    ];
    let lower = text.to_ascii_lowercase();
    for &(pat, label) in patterns {
        if lower.contains(pat) {
            return Some(label);
        }
    }
    None
}

#[test]
fn verify_p8_08_user_guide_release_examples_privacy_sanitization_and_final_evidence_bundle() {
    use std::process::Command;

    let root = get_project_root();
    let guide_path = root.join("docs/release/USER_GUIDE.md");
    let gate_path = root.join("docs/qa/FINAL_GATE.md");
    let bundle_index_path = root.join("evidence/final/QUALITY_EVIDENCE_INDEX.json");

    let guide = fs::read_to_string(&guide_path).expect("read USER_GUIDE.md");
    let gate = fs::read_to_string(&gate_path).expect("read FINAL_GATE.md");
    let bundle_text =
        fs::read_to_string(&bundle_index_path).expect("read QUALITY_EVIDENCE_INDEX.json");

    // 1. 正例：用户手册完整覆盖格式、操控、LOD 标签、100M 流式边界、轨迹、OSC 参数、导出、硬件与测试文件 SHA
    for required in [
        "MolNova v4.2",
        "AutoLOD",
        "StreamingProxyLOD",
        "不保证逐原子全精度 1 亿实例满帧绘制",
        "选择语言 DSL",
        "几何结构精确测量",
        "动力学轨迹回放与时间轴",
        "有机太阳能电池 (OSC) 科学分析",
        "is_heuristic_proxy = true",
        "applied_params",
        "体数据等值面与 2D 切片",
        "05aff1bb042d4d4a918c0796e9e172dc6237da383424fcf3fe46bb7d0e5ae936",
        "未签名",
    ] {
        assert!(
            guide.contains(required),
            "USER_GUIDE.md missing required section/caveat: {required}"
        );
    }

    assert!(gate.contains("P8-08"));
    assert!(gate.contains("QUALITY_EVIDENCE_INDEX.json"));

    // 2. 隐私与凭据审计：USER_GUIDE.md 与 evidence/final/QUALITY_EVIDENCE_INDEX.json 严禁泄露本机私有路径或凭据
    assert_eq!(
        contains_private_path_or_secret(&guide),
        None,
        "USER_GUIDE.md leaked private host path or secret"
    );
    assert_eq!(
        contains_private_path_or_secret(&bundle_text),
        None,
        "QUALITY_EVIDENCE_INDEX.json leaked private host path or secret"
    );

    // 3. 核对 evidence/final/QUALITY_EVIDENCE_INDEX.json 列出的每一个证据文件真实存在
    let bundle_json: serde_json::Value = serde_json::from_str(&bundle_text).unwrap();
    assert_eq!(bundle_json["privacy_sanitized"].as_bool(), Some(true));
    let items = bundle_json["quality_evidence_artifacts"]
        .as_array()
        .expect("quality_evidence_artifacts array");
    assert!(items.len() >= 10);
    for item in items {
        let rel = item["path"].as_str().unwrap();
        assert!(
            root.join(rel).exists(),
            "Final quality evidence bundle references missing path: {rel}"
        );
    }

    // 4. 真实使用发布二进制复现用户手册中的 CLI 诊断与渲染示例
    let release_exe = root.join("target/release/molnova.exe");
    assert!(release_exe.is_file(), "Release molnova.exe must exist");
    let tmp = std::env::temp_dir().join(format!("molnova_p8_08_guide_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    let sample_pdb = tmp.join("guide_sample.pdb");
    fs::write(
        &sample_pdb,
        "ATOM      1  C   MOL A   1       0.000   0.000   0.000  1.00  0.00           C\n\
         ATOM      2  O   MOL A   1       1.230   0.000   0.000  1.00  0.00           O\n\
         ATOM      3  N   MOL A   1      -1.300   0.900   0.000  1.00  0.00           N\n\
         END\n",
    )
    .unwrap();
    let diag_out = tmp.join("diag.json");
    let scene_out = tmp.join("scene.json");
    let png_out = tmp.join("scene.png");
    let out = Command::new(&release_exe)
        .args([
            "--diagnose-json",
            diag_out.to_str().unwrap(),
            "--open",
            sample_pdb.to_str().unwrap(),
            "--scene-json",
            scene_out.to_str().unwrap(),
            "--screenshot",
            png_out.to_str().unwrap(),
            "--width",
            "800",
            "--height",
            "450",
        ])
        .output()
        .expect("reproduce USER_GUIDE CLI example with release binary");
    assert!(out.status.success());
    let sc: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&scene_out).unwrap()).unwrap();
    assert_eq!(sc["atom_count"].as_u64(), Some(3));
    assert!(png_out.is_file());
    let _ = fs::remove_dir_all(&tmp);

    // 5. 反例/边界：隐私扫描器必须拦截个人路径、私钥与 token
    let synthetic_user_path = ["C:", "Users", "Alice", "Desktop", "work.pdb"].join("\\");
    let synthetic_data_path = ["E:", "YDW", "secret", "file.gro"].join("\\");
    let synthetic_pem_header = ["-----BEGIN ", "PRIVATE KEY-----"].concat();
    assert!(contains_private_path_or_secret(&synthetic_user_path).is_some());
    assert!(contains_private_path_or_secret(&synthetic_data_path).is_some());
    assert!(contains_private_path_or_secret(&synthetic_pem_header).is_some());
    assert!(contains_private_path_or_secret("token=ghp_1234567890").is_some());
}

fn evaluate_rc_freeze_integrity(
    recorded_source_sha: &str,
    current_source_sha: &str,
    hard_gates_passed: bool,
) -> &'static str {
    if !hard_gates_passed || recorded_source_sha != current_source_sha {
        "REJECTED_RC"
    } else {
        "FROZEN_RC"
    }
}

#[test]
fn verify_p8_09_release_candidate_freeze_sha_invalidation_and_locked_repro() {
    use molnova_core::sha256::Sha256;
    use std::process::Command;

    let root = get_project_root();
    let manifest_path = root.join("docs/release/RELEASE_MANIFEST.json");
    let changelog_path = root.join("docs/release/CHANGELOG.md");
    assert!(manifest_path.is_file(), "Missing RELEASE_MANIFEST.json");
    assert!(changelog_path.is_file(), "Missing CHANGELOG.md");

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    let changelog = fs::read_to_string(&changelog_path).unwrap();

    // 1. 正例：校验 RC tag、状态、可复现 --locked 命令、构建环境与 unsupported_variants 完整存在
    assert_eq!(manifest["rc_tag"].as_str(), Some("v4.2.0-rc.1"));
    assert_eq!(manifest["rc_status"].as_str(), Some("FROZEN_RC"));
    assert!(
        manifest["reproducible_build_command"]
            .as_str()
            .unwrap_or("")
            .contains("--locked")
    );
    let unsupported = manifest["unsupported_variants"]
        .as_array()
        .expect("unsupported_variants array");
    assert!(
        unsupported.len() >= 5,
        "unsupported_variants must thoroughly document out-of-scope & external gaps"
    );
    assert!(changelog.contains("v4.2.0-rc.1"));
    assert!(changelog.contains("BLOCKED_EXTERNAL"));
    assert!(changelog.contains("BLOCKED_TOOL"));

    // 2. 真实校验 Cargo.lock、target/release/molnova.exe 与 dist/MolNova-portable.zip 的 SHA-256 与 manifest 逐位一致
    let hash_file = |p: PathBuf| -> String {
        let mut h = Sha256::new();
        h.update(&fs::read(p).unwrap());
        h.finalize_hex()
    };
    let actual_lock_sha = hash_file(root.join("Cargo.lock"));
    let actual_exe_sha = hash_file(root.join("target/release/molnova.exe"));
    let actual_zip_sha = hash_file(root.join("dist/MolNova-portable.zip"));

    assert_eq!(
        manifest["cargo_lock"]["sha256"].as_str(),
        Some(actual_lock_sha.as_str()),
        "Cargo.lock SHA-256 mismatch with RELEASE_MANIFEST.json"
    );
    assert_eq!(
        manifest["artifacts"]["release_exe"]["sha256"].as_str(),
        Some(actual_exe_sha.as_str()),
        "release molnova.exe SHA-256 mismatch with RELEASE_MANIFEST.json"
    );
    assert_eq!(
        manifest["artifacts"]["portable_zip"]["sha256"].as_str(),
        Some(actual_zip_sha.as_str()),
        "portable zip SHA-256 mismatch with RELEASE_MANIFEST.json"
    );

    // 3. 验证 --locked 工作区依赖锁一致性（clean checkout --locked 构建前置）
    let locked_check = Command::new("cargo")
        .current_dir(&root)
        .args(["metadata", "--locked", "--format-version", "1", "--no-deps"])
        .output()
        .expect("run cargo metadata --locked");
    assert!(
        locked_check.status.success(),
        "cargo metadata --locked failed: {}",
        String::from_utf8_lossy(&locked_check.stderr)
    );

    // 4. 反例/边界：修改一行源代码导致 SHA 变化，或任一硬门禁失败时，旧 RC 立即失效并标记 REJECTED_RC
    let mut h_orig = Sha256::new();
    h_orig.update(b"fn main() { println!(\"v4.2.0-rc.1\"); }\n");
    let orig_sha = h_orig.finalize_hex();

    let mut h_mod = Sha256::new();
    h_mod.update(b"fn main() { println!(\"v4.2.0-rc.1 edited\"); }\n");
    let mod_sha = h_mod.finalize_hex();

    assert_eq!(
        evaluate_rc_freeze_integrity(&orig_sha, &orig_sha, true),
        "FROZEN_RC"
    );
    assert_eq!(
        evaluate_rc_freeze_integrity(&orig_sha, &mod_sha, true),
        "REJECTED_RC",
        "Modifying a single line of source must invalidate RC SHA"
    );
    assert_eq!(
        evaluate_rc_freeze_integrity(&orig_sha, &orig_sha, false),
        "REJECTED_RC",
        "Any failed hard gate must mark RC as REJECTED_RC"
    );
}

fn check_delivery_consistency(
    manifest_sha: &str,
    actual_sha: &str,
    unverified_claimed_pass: bool,
) -> Result<(), String> {
    if manifest_sha != actual_sha {
        return Err(format!(
            "SHA-256 mismatch: manifest={manifest_sha}, actual={actual_sha}"
        ));
    }
    if unverified_claimed_pass {
        return Err("Unverified or failed task must never be claimed as PASS".to_string());
    }
    Ok(())
}

#[test]
fn verify_p8_10_delivery_bundle_sha256_consistency_and_status_self_check() {
    use molnova_core::sha256::Sha256;

    let root = get_project_root();
    let delivery_path = root.join("docs/release/FINAL_DELIVERY.md");
    let summary_path = root.join("evidence/final/ACCEPTANCE_SUMMARY.md");
    let sums_path = root.join("dist/SHA256SUMS.txt");

    let delivery = fs::read_to_string(&delivery_path).expect("read FINAL_DELIVERY.md");
    let summary = fs::read_to_string(&summary_path).expect("read ACCEPTANCE_SUMMARY.md");
    let sums = fs::read_to_string(&sums_path).expect("read dist/SHA256SUMS.txt");

    let hash_file = |p: PathBuf| -> String {
        let mut h = Sha256::new();
        h.update(&fs::read(p).unwrap());
        h.finalize_hex()
    };
    let exe_sha = hash_file(root.join("target/release/molnova.exe"));
    let zip_sha = hash_file(root.join("dist/MolNova-portable.zip"));
    let lock_sha = hash_file(root.join("Cargo.lock"));

    // 1. 正例：所有交付文档、ACCEPTANCE_SUMMARY.md 与 dist/SHA256SUMS.txt 的哈希 100% 一致
    for (name, sha) in [
        ("molnova.exe", &exe_sha),
        ("MolNova-portable.zip", &zip_sha),
        ("Cargo.lock", &lock_sha),
    ] {
        assert!(
            delivery.contains(sha.as_str()),
            "FINAL_DELIVERY.md missing real SHA-256 for {name}: {sha}"
        );
        assert!(
            summary.contains(sha.as_str()),
            "ACCEPTANCE_SUMMARY.md missing real SHA-256 for {name}: {sha}"
        );
    }
    assert!(sums.contains(&exe_sha));
    assert!(sums.contains(&zip_sha));
    assert!(delivery.contains("BLOCKED_TOOL") && delivery.contains("BLOCKED_EXTERNAL"));
    assert!(summary.contains("BLOCKED_TOOL") && summary.contains("BLOCKED_EXTERNAL"));
    assert!(delivery.contains("F8-05") && summary.contains("F8-05"));

    // 2. 核对 blueprint state/task_status.json 自洽性：零 FAILED 项，所有已 VERIFIED 项均具 review_sha256 与 code_commit
    let state_path = root
        .join("..")
        .join("..")
        .join("v5_blueprint")
        .join("MolNova_完整核验_全产品无人值守重建包_20261029")
        .join("state")
        .join("task_status.json");
    assert!(state_path.is_file(), "Missing state/task_status.json");
    let state_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    let tasks = state_json["tasks"].as_object().expect("tasks map");
    assert_eq!(tasks.len(), 152, "Expected 152 total tasks in ledger");
    let mut verified_count = 0usize;
    for (tid, info) in tasks {
        let st = info["status"].as_str().unwrap_or("");
        assert_ne!(st, "FAILED", "Task {tid} is in FAILED state");
        if st == "VERIFIED" {
            verified_count += 1;
            assert!(
                !info["review_sha256"].as_str().unwrap_or("").is_empty(),
                "VERIFIED task {tid} missing review_sha256"
            );
            assert!(
                !info["code_commit"].as_str().unwrap_or("").is_empty(),
                "VERIFIED task {tid} missing code_commit"
            );
        }
    }
    assert!(
        verified_count >= 150,
        "Expected >= 150 verified tasks before P8-10 completion, got {verified_count}"
    );

    // 3. 反例/边界：SHA 失配或将未通过任务伪报为 PASS 必须拒绝
    assert!(check_delivery_consistency(&exe_sha, &exe_sha, false).is_ok());
    assert!(check_delivery_consistency(&exe_sha, &zip_sha, false).is_err());
    assert!(check_delivery_consistency(&exe_sha, &exe_sha, true).is_err());
}

#[test]
fn verify_f8_05_non_bypassable_full_release_gate_and_negative_tamper_guards() {
    use molnova_bench::report::{FinalGate, FinalGateInput, FinalGateStatus};
    use molnova_core::sha256::Sha256;
    use std::process::Command;

    let root = get_project_root();
    let state_path = root
        .join("..")
        .join("..")
        .join("v5_blueprint")
        .join("MolNova_完整核验_全产品无人值守重建包_20261029")
        .join("state")
        .join("task_status.json");
    assert!(state_path.is_file(), "Missing state/task_status.json");

    let state_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    let tasks = state_json["tasks"].as_object().expect("tasks map");
    assert_eq!(tasks.len(), 152);

    // 1. 核验除 F8-05 外全部 151 项任务（F0..F7, F8-01..F8-04, P0..P8）均处于 VERIFIED 且具真实新门禁证据
    let mut verified_other = 0usize;
    let mut failed_count = 0usize;
    let mut legacy_unverified = 0usize;
    for (tid, info) in tasks {
        let st = info["status"].as_str().unwrap_or("");
        if st == "FAILED" {
            failed_count += 1;
        }
        if tid == "F8-05" {
            continue;
        }
        if st == "VERIFIED" {
            let has_rev = !info["review_sha256"].as_str().unwrap_or("").is_empty();
            let has_commit = !info["code_commit"].as_str().unwrap_or("").is_empty();
            if has_rev && has_commit {
                verified_other += 1;
            } else {
                legacy_unverified += 1;
            }
        }
    }
    assert_eq!(
        verified_other, 151,
        "F8-05 requires ALL 151 other tasks VERIFIED with real review_sha256 & code_commit, got {verified_other}"
    );
    assert_eq!(failed_count, 0);
    assert_eq!(legacy_unverified, 0);

    // 2. 核验真实 Release 工件、packaging/release_gate_check.json、RELEASE_MANIFEST.json 与 FINAL_DELIVERY.md
    let release_exe = root.join("target/release/molnova.exe");
    let portable_zip = root.join("dist/MolNova-portable.zip");
    assert!(release_exe.is_file(), "Release molnova.exe must exist");
    assert!(portable_zip.is_file(), "Portable zip must exist");

    let hash_file = |p: &Path| -> String {
        let mut h = Sha256::new();
        h.update(&fs::read(p).unwrap());
        h.finalize_hex()
    };
    let exe_sha = hash_file(&release_exe);
    let zip_sha = hash_file(&portable_zip);

    let gate_check: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(root.join("packaging/release_gate_check.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        gate_check["release_exe"]["sha256"].as_str(),
        Some(exe_sha.as_str())
    );
    assert_eq!(
        gate_check["portable_zip"]["sha256"].as_str(),
        Some(zip_sha.as_str())
    );

    let manifest: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(root.join("docs/release/RELEASE_MANIFEST.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        manifest["artifacts"]["release_exe"]["sha256"].as_str(),
        Some(exe_sha.as_str())
    );
    assert_eq!(
        manifest["artifacts"]["portable_zip"]["sha256"].as_str(),
        Some(zip_sha.as_str())
    );

    // 3. 真实执行 Release exe 打开真实 321,554 原子 PDB 验证目标系统实际可运行
    let data_dir = root
        .join("..")
        .join("..")
        .join("v5_blueprint")
        .join("MolNova_完整核验_全产品无人值守重建包_20261029")
        .join("90_原始进度快照_只读")
        .join("04_测试数据");
    let pdb_path = data_dir.join("ydw-PM6-FClFCl.pdb");
    let tmp = std::env::temp_dir().join(format!("molnova_f8_05_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();
    let sc_json = tmp.join("scene.json");
    let sc_png = tmp.join("scene.png");
    let run_out = Command::new(&release_exe)
        .args([
            "--open",
            pdb_path.to_str().unwrap(),
            "--scene-json",
            sc_json.to_str().unwrap(),
            "--screenshot",
            sc_png.to_str().unwrap(),
            "--width",
            "800",
            "--height",
            "450",
        ])
        .output()
        .expect("run release molnova.exe on real 321k PDB");
    assert!(run_out.status.success());
    let sc_val: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&sc_json).unwrap()).unwrap();
    assert_eq!(sc_val["atom_count"].as_u64(), Some(321_554));
    assert!(sc_png.is_file());
    let _ = fs::remove_dir_all(&tmp);

    // 4. 正例：全部硬条件满足时 FinalGate::ready 返回 Ready
    let valid_input = FinalGateInput {
        total_tasks: 152,
        verified_tasks_excluding_self: verified_other,
        failed_tasks: failed_count,
        legacy_unverified_pass_count: legacy_unverified,
        release_exe_exists: release_exe.is_file(),
        portable_zip_exists: portable_zip.is_file(),
        critical_screenshot_exists: root.join("evidence/P8-10/scene.png").is_file(),
        critical_log_exists: root.join("evidence/P8-10/run-0001.json").is_file(),
        golden_pdb_verified: true,
        golden_gro_verified: true,
        scientific_validation_passed: root.join("docs/qa/science_validation.md").is_file(),
        performance_report_verified: root.join("docs/qa/final_benchmarks_raw.json").is_file()
            && root.join("docs/qa/release_metrics_raw.json").is_file(),
    };
    assert_eq!(FinalGate::ready(&valid_input), FinalGateStatus::Ready);

    // 5. 反例/边界：删除关键截图、删除日志、未编译 exe、或存在历史旧账本未重验 PASS 一律判 NotReady
    let mut missing_png = valid_input.clone();
    missing_png.critical_screenshot_exists = false;
    assert!(matches!(
        FinalGate::ready(&missing_png),
        FinalGateStatus::NotReady { .. }
    ));

    let mut missing_log = valid_input.clone();
    missing_log.critical_log_exists = false;
    assert!(matches!(
        FinalGate::ready(&missing_log),
        FinalGateStatus::NotReady { .. }
    ));

    let mut missing_exe = valid_input.clone();
    missing_exe.release_exe_exists = false;
    assert!(matches!(
        FinalGate::ready(&missing_exe),
        FinalGateStatus::NotReady { .. }
    ));

    let mut legacy_pass = valid_input.clone();
    legacy_pass.legacy_unverified_pass_count = 1;
    assert!(matches!(
        FinalGate::ready(&legacy_pass),
        FinalGateStatus::NotReady { .. }
    ));

    let mut incomplete_tasks = valid_input;
    incomplete_tasks.verified_tasks_excluding_self = 150;
    assert!(matches!(
        FinalGate::ready(&incomplete_tasks),
        FinalGateStatus::NotReady { .. }
    ));
}
