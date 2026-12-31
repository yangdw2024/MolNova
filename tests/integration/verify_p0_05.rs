//! Device Detection and Graphics Compatibility Tier Verification Test (P0-05)
//!
//! 满足 P0-05 规范契约：
//! - `verify_p0_05` 独立验收测试
//! - 验证 `probe_adapter()` 契约方法并返回 `DeviceReport`（含 backend, limits, features, adapter_name, gpu_tier）
//! - 验证真实 Windows 设备导出包含完整驱动/GPU 信息的 JSON
//! - 验证 `DeviceDiagnosticsPanel` 在提供/缺失适配器及各种特性标志下的稳健容错性（禁用选项而不崩溃）

use molnova_app::diagnostics::Diagnostics;
use molnova_app::panels::diagnostics::DeviceDiagnosticsPanel;
use molnova_render::context::{GpuTier, probe_adapter};
use std::fs;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p0_05_device_detection_and_compatibility_tier() {
    println!("=== Starting P0-05 Device Detection & Compatibility Tier Verification ===");
    let root = get_project_root();

    // -------------------------------------------------------------------------
    // 1. probe_adapter() 契约方法验证
    // -------------------------------------------------------------------------
    let probe_res = probe_adapter();
    assert!(
        probe_res.is_ok(),
        "probe_adapter() must succeed on Windows or return explicit RenderError"
    );

    let report = probe_res.unwrap();
    assert!(
        !report.adapter_name.is_empty(),
        "Adapter name must not be empty"
    );
    assert!(!report.backend.is_empty(), "Backend must not be empty");
    assert!(
        report.backend.eq_ignore_ascii_case("Metal") || !report.driver.is_empty(),
        "Driver must not be empty on backend {}",
        report.backend
    );
    assert!(report.max_buffer_size > 0, "max_buffer_size must be > 0");
    assert!(
        report.max_storage_binding > 0,
        "max_storage_binding must be > 0"
    );
    assert!(
        report.max_texture_dimension_2d >= 2048,
        "max_texture_dimension_2d must be >= 2048"
    );

    // 兼容档位判定
    match report.gpu_tier {
        GpuTier::Discrete => {
            assert!(report.gpu_tier.supports_hundred_million());
            assert_eq!(report.gpu_tier.max_atoms_recommended(), 10_000);
        }
        GpuTier::Integrated => {
            assert!(!report.gpu_tier.supports_hundred_million());
            assert_eq!(report.gpu_tier.max_atoms_recommended(), 1_000);
        }
        GpuTier::Software => {
            assert!(!report.gpu_tier.supports_hundred_million());
            assert_eq!(report.gpu_tier.max_atoms_recommended(), 100);
        }
    }

    println!(
        "Part 1 probe_adapter() verified: adapter='{}', backend='{}', tier={:?}, max_buf={} MiB",
        report.adapter_name,
        report.backend,
        report.gpu_tier,
        report.max_buffer_size / (1024 * 1024)
    );

    // -------------------------------------------------------------------------
    // 2. 真实 Windows 设备导出 JSON 验证
    // -------------------------------------------------------------------------
    let export_dir = root.join("target").join("test_p0_05");
    let export_path = export_dir.join("device_report.json");

    DeviceDiagnosticsPanel::export_report_to_file(&report, &export_path)
        .expect("Exporting device report to JSON must succeed");
    assert!(
        export_path.is_file(),
        "Exported device report JSON file must exist"
    );

    let json_str = fs::read_to_string(&export_path).expect("Read exported JSON");
    let v: serde_json::Value = serde_json::from_str(&json_str).expect("Valid JSON");

    assert_eq!(v["adapter"].as_str().unwrap(), report.adapter_name);
    assert_eq!(v["backend"].as_str().unwrap(), report.backend);
    assert!(v["driver"].is_string());
    assert!(v["max_buffer_size"].is_number());
    assert!(v["features"].is_array());
    println!("Part 2 JSON export and field schema verified successfully");

    // -------------------------------------------------------------------------
    // 3. DeviceDiagnosticsPanel 渲染与特性降级安全验证
    // -------------------------------------------------------------------------
    let mut panel = DeviceDiagnosticsPanel::new();
    let diag = Diagnostics::new();

    // egui 虚拟测试环境
    let egui_ctx = egui::Context::default();
    let mut full_output = egui_ctx.run_ui(egui::RawInput::default(), |ui| {
        // 正例：提供真实 report
        panel.render(ui, Some(&report), &diag);

        // 边界用例：缺失 report（无 GPU 适配器无头降级），必须优雅展示警告而非崩溃
        panel.render(ui, None, &diag);

        // 模拟受限硬件 report（如缺失 timestamp 与 float32 filter 特性）
        let mut constrained_report = report.clone();
        constrained_report.features.clear();
        constrained_report.gpu_tier = GpuTier::Software;
        panel.render(ui, Some(&constrained_report), &diag);
    });
    full_output.textures_delta.clear();

    // 清理测试产物
    fs::remove_dir_all(&export_dir).ok();

    println!("Part 3 Diagnostics panel graceful feature degradation verified");
    println!("=== All P0-05 Device Detection & Compatibility Tier assertions passed! ===");
}
