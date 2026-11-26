//! P2-11 · 渲染截图和可复现基准独立验收测试
//!
//! 验收条件：
//! - `render-bench --fixture --camera-json --resolution --preset --output-json` 契约可用
//! - 建立 3 套固定相机姿态及像素容差（含边界相机 / 隐藏 / 颜色独立 reference）
//! - 静态基准输出字段齐全（P50/P95、visible_atom_count、gpu/adapter info 等）且可复现
//! - 截图对比允许 GPU 漂移容差但严格禁止黑屏
//! - 函数名以 `verify_p2_11` 开头，覆盖正例、反例、边界

use molnova_bench::render::{
    RenderBenchArgs, compare_rgba_images, load_camera_pose, parse_resolution,
    run_reproducible_render_bench,
};
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[test]
fn verify_p2_11_static_benchmark_report_fields_and_reproducibility() {
    let root = repo_root();
    let fixture = root.join("tests/fixtures/minimal.pdb");
    let camera_json = root.join("tests/golden/render/camera_presets.json");
    let out_json = std::env::temp_dir().join("molnova_verify_p2_11_report.json");
    let out_png = std::env::temp_dir().join("molnova_verify_p2_11_scene.png");

    let args = RenderBenchArgs {
        fixture: fixture.to_string_lossy().into_owned(),
        camera_json: Some(camera_json.to_string_lossy().into_owned()),
        width: 320,
        height: 240,
        preset: "front_default".to_string(),
        output_json: Some(out_json.to_string_lossy().into_owned()),
        screenshot: Some(out_png.to_string_lossy().into_owned()),
        frames: 5,
    };

    let (report1, pixels1) =
        run_reproducible_render_bench(&args).expect("First render-bench run should succeed");
    let (report2, pixels2) =
        run_reproducible_render_bench(&args).expect("Second render-bench run should succeed");

    // 1. 输出字段齐全检查
    assert_eq!(report1.resolution, [320, 240]);
    assert_eq!(report1.width, 320);
    assert_eq!(report1.height, 240);
    assert_eq!(report1.preset, "front_default");
    assert_eq!(report1.sample_frames, 5);
    assert!(report1.p50_ms.is_finite() && report1.p50_ms >= 0.0);
    assert!(report1.p95_ms.is_finite() && report1.p95_ms >= report1.p50_ms);
    assert!(report1.fps.is_finite() && report1.fps > 0.0);
    assert!(report1.visible_atom_count > 0);
    assert!(!report1.gpu_adapter.is_empty());
    assert!(!report1.gpu_backend.is_empty());
    assert!(!report1.fixture_sha256.is_empty());
    assert!(!report1.is_black_screen);
    assert!(report1.non_background_pixels >= 16);
    assert!(report1.screenshot_sha256.is_some());

    // 2. JSON 落盘可反序列化且字段齐全
    let saved = std::fs::read_to_string(&out_json).expect("Output JSON must be written");
    let parsed: serde_json::Value =
        serde_json::from_str(&saved).expect("Output JSON must be valid");
    for required_key in [
        "fixture_sha256",
        "preset",
        "camera_pose",
        "resolution",
        "p50_ms",
        "p95_ms",
        "visible_atom_count",
        "gpu_adapter",
        "gpu_backend",
        "non_background_pixels",
        "is_black_screen",
    ] {
        assert!(
            parsed.get(required_key).is_some(),
            "missing required benchmark field '{required_key}'"
        );
    }

    // 3. 同一静态相机与固定输入两次渲染严格可复现
    assert_eq!(report1.fixture_sha256, report2.fixture_sha256);
    assert_eq!(report1.visible_atom_count, report2.visible_atom_count);
    let diff = compare_rgba_images(&pixels1, &pixels2, 320, 240, 12, 0.03, 16)
        .expect("Image diff should succeed");
    assert!(diff.passed, "Repeated static render should match reference");
    assert_eq!(diff.exceeding_pixels, 0);

    let _ = std::fs::remove_file(&out_json);
    let _ = std::fs::remove_file(&out_png);
}

#[test]
fn verify_p2_11_three_fixed_poses_hidden_color_and_drift_vs_black_screen() {
    let root = repo_root();
    let fixture = root.join("tests/fixtures/minimal.pdb");
    let camera_json = root.join("tests/golden/render/camera_presets.json");
    let manifest_path = root.join("tests/golden/render/reference_manifest.json");
    let doc_path = root.join("docs/qa/render_reference.md");

    assert!(
        manifest_path.is_file(),
        "reference_manifest.json must exist"
    );
    assert!(doc_path.is_file(), "docs/qa/render_reference.md must exist");

    let manifest: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(&manifest_path).expect("read reference_manifest.json"),
    )
    .expect("valid manifest json");
    let refs = manifest["references"].as_array().expect("references array");
    assert_eq!(refs.len(), 3, "Must define 3 fixed camera pose references");

    let mut rendered_hashes = Vec::new();
    let mut front_pixels: Option<Vec<u8>> = None;

    for r in refs {
        let preset_name = r["preset"].as_str().unwrap();
        let pose = load_camera_pose(&camera_json, preset_name).expect("load pose");
        let args = RenderBenchArgs {
            fixture: fixture.to_string_lossy().into_owned(),
            camera_json: Some(camera_json.to_string_lossy().into_owned()),
            width: 320,
            height: 240,
            preset: preset_name.to_string(),
            output_json: None,
            screenshot: None,
            frames: 3,
        };

        let (report, pixels) = run_reproducible_render_bench(&args)
            .unwrap_or_else(|e| panic!("Preset {preset_name} failed: {e}"));

        assert!(
            !report.is_black_screen,
            "Preset {preset_name} must not be blank"
        );
        assert_eq!(
            report.hidden_atom_count as usize,
            pose.hidden_atom_indices.len()
        );
        assert_eq!(
            report.visible_atom_count + report.hidden_atom_count,
            report.total_atom_count
        );
        if preset_name == "front_default" {
            front_pixels = Some(pixels);
        }
        rendered_hashes.push(report.pixel_rgba_sha256);
    }

    // 三套姿态/表示/颜色/隐藏配置渲染输出应当互不相同
    assert_ne!(rendered_hashes[0], rendered_hashes[1]);
    assert_ne!(rendered_hashes[1], rendered_hashes[2]);

    // 正例：允许轻微 GPU 漂移容差（每通道 ±4 在 tol=12 以内）
    let base = front_pixels.expect("front_default pixels");
    let drifted: Vec<u8> = base
        .iter()
        .enumerate()
        .map(
            |(idx, &v)| {
                if idx % 4 == 3 { v } else { v.saturating_add(4) }
            },
        )
        .collect();
    let drift_ok =
        compare_rgba_images(&drifted, &base, 320, 240, 12, 0.03, 16).expect("drift comparison");
    assert!(
        drift_ok.passed,
        "Small GPU channel drift (+4 <= 12) must pass"
    );

    // 反例 1：超出容差的大面积漂移必须失败
    let bad_drift: Vec<u8> = base
        .iter()
        .enumerate()
        .map(|(idx, &v)| if idx % 4 == 3 { v } else { 255 - v })
        .collect();
    let drift_fail = compare_rgba_images(&bad_drift, &base, 320, 240, 12, 0.03, 16)
        .expect("bad drift comparison");
    assert!(!drift_fail.passed, "Large pixel inversion must fail");

    // 反例 2：全黑屏即使与全黑参考对比也必须严格拒绝（禁止黑屏通过）
    let all_black = vec![0u8; 320 * 240 * 4];
    let black_check = compare_rgba_images(&all_black, &all_black, 320, 240, 12, 0.03, 16)
        .expect("black screen comparison");
    assert!(black_check.actual_is_black_screen);
    assert!(
        !black_check.passed,
        "Black screen must NEVER pass comparison"
    );
}

#[test]
fn verify_p2_11_cli_contract_and_negative_boundaries() {
    // 正例：完整 CLI 参数契约解析
    let raw: Vec<String> = [
        "--fixture",
        "tests/fixtures/minimal.pdb",
        "--camera-json",
        "tests/golden/render/camera_presets.json",
        "--resolution",
        "1280x720",
        "--preset",
        "side_vdw_chain",
        "--output-json",
        "out.json",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let parsed = RenderBenchArgs::parse(&raw).expect("valid CLI args");
    assert_eq!(parsed.fixture, "tests/fixtures/minimal.pdb");
    assert_eq!(
        parsed.camera_json.as_deref(),
        Some("tests/golden/render/camera_presets.json")
    );
    assert_eq!((parsed.width, parsed.height), (1280, 720));
    assert_eq!(parsed.preset, "side_vdw_chain");
    assert_eq!(parsed.output_json.as_deref(), Some("out.json"));

    // 反例与边界：非法分辨率、缺少 --fixture、未知预设、非法帧数
    assert!(parse_resolution("0x720").is_err());
    assert!(parse_resolution("1920x0").is_err());
    assert!(parse_resolution("invalid").is_err());
    assert!(RenderBenchArgs::parse(&[]).is_err());
    assert!(
        RenderBenchArgs::parse(&[
            "--fixture".into(),
            "a.pdb".into(),
            "--frames".into(),
            "0".into()
        ])
        .is_err()
    );
}
