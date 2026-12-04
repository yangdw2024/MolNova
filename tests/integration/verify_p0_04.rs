//! Unified Diagnostics and Error Domains Verification Test (P0-04)
//!
//! 满足 P0-04 规范契约：
//! - `verify_p0_04` 独立验收测试
//! - 验证 `CoreError`, `ParseError`, `AppError` 结构化错误类型及 `source()` 因果链保留
//! - 验证损坏/坏文件精准定位并展示具体字段 (field) 与行号 (line)
//! - 验证模拟硬件/设备异常进入 `Diagnostics` 并导出诊断文件，杜绝空白窗口崩溃
//! - 验证 Windows 中文路径、空文件与不存在路径的边界容错性与路径脱敏

use molnova_app::diagnostics::{AppError, Diagnostics, Level};
use molnova_core::error::CoreError;
use molnova_io::error::ParseError;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p0_04_unified_diagnostics_and_error_domains() {
    println!("=== Starting P0-04 Diagnostics & Error Domains Verification ===");
    let root = get_project_root();

    // -------------------------------------------------------------------------
    // 1. AppError source() 因果链保留验证
    // -------------------------------------------------------------------------
    let io_sub_err = std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "Access denied to hardware device",
    );
    let dev_err = AppError::Device {
        message: "GPU swapchain creation failed on secondary monitor".to_string(),
        source: Some(Box::new(io_sub_err)),
    };

    assert!(
        dev_err.source().is_some(),
        "AppError must retain its error source chain"
    );
    let source_str = dev_err.source().unwrap().to_string();
    assert!(
        source_str.contains("Access denied"),
        "Source error text must match cause, got: {}",
        source_str
    );

    // CoreError 转换集成验证
    let core_err: AppError = CoreError::IndexOutOfBounds(4294967295).into();
    assert!(core_err.to_string().contains("Index out of bounds"));

    println!("Part 1 AppError source() cause-chain verification passed");

    // -------------------------------------------------------------------------
    // 2. 坏文件精准行号与字段错误定位验证
    // -------------------------------------------------------------------------
    let parse_err = ParseError::contextual(
        "PDB",
        "fixtures/structures/sample_bad.pdb",
        42,
        31,
        "x_coord",
        "ATOM      1  N   ALA A   1      **INVALID**   0.000   0.000",
        "Failed to parse floating-point coordinate",
    );

    let err_str = parse_err.to_string();
    assert!(err_str.contains("42"), "Error must contain line number 42");
    assert!(
        err_str.contains("x_coord"),
        "Error must contain field name x_coord"
    );
    assert!(err_str.contains("PDB"), "Error must state format PDB");

    // 经典结构化 Malformed 错误
    let malformed_err =
        ParseError::malformed("GRO", 15, "velocity_z", "Invalid exponential notation");
    let mal_str = malformed_err.to_string();
    assert!(mal_str.contains("line 15"));
    assert!(mal_str.contains("velocity_z"));
    println!("Part 2 Malformed file line number & field error reporting verified");

    // -------------------------------------------------------------------------
    // 3. 设备/硬件错误生成非模态诊断文件（防空白窗口）
    // -------------------------------------------------------------------------
    let mut diag = Diagnostics::new();
    diag.warning(
        "Display adapter running on fallback driver",
        Some("Vulkan software WARP".into()),
    );
    diag.record_app_error(
        &dev_err,
        Some("Viewport initialization context: 1920x1080 fullscreen".into()),
    );

    assert_eq!(diag.errors.len(), 1);
    assert_eq!(diag.warnings.len(), 1);
    assert_eq!(diag.errors[0].level, Level::Error);

    let temp_diag_file = root.join("target").join("test_diagnostics_dump.txt");
    diag.dump_to_file(&temp_diag_file)
        .expect("Dump diagnostics to file must succeed");
    assert!(temp_diag_file.is_file(), "Diagnostics dump file must exist");

    let dump_content = fs::read_to_string(&temp_diag_file).expect("Read diagnostics dump");
    assert!(dump_content.contains("MolNova Diagnostics Report"));
    assert!(dump_content.contains("GPU swapchain creation failed"));
    assert!(dump_content.contains("Caused by: Access denied to hardware device"));
    assert!(dump_content.contains("Display adapter running on fallback driver"));

    // 清理临时诊断文件
    fs::remove_file(&temp_diag_file).ok();
    println!("Part 3 Device error diagnostic report generation verified");

    // -------------------------------------------------------------------------
    // 4. Windows 中文路径、空文件与路径脱敏边界验证
    // -------------------------------------------------------------------------
    // 路径脱敏
    let synthetic_user_path = ["C:", "Users", "ResearcherAdmin", "Documents", "Project", "test.pdb"].join("\\");
    let user_path = Path::new(&synthetic_user_path);
    let sanitized = Diagnostics::sanitize_path(user_path);
    assert_eq!(sanitized, "<user_dir>/test.pdb");

    // Windows 中文路径与空文件
    let test_dir = root.join("target").join("测试中文目录");
    fs::create_dir_all(&test_dir).expect("Create test Chinese directory");
    let empty_file = test_dir.join("空分子_empty.pdb");
    fs::write(&empty_file, b"").expect("Write empty file");

    let read_result = molnova_io::load::load_file(&empty_file);
    assert!(
        read_result.is_err(),
        "Empty file must return an Err, never panic"
    );
    let empty_err = read_result.err().unwrap().to_string();
    assert!(
        empty_err.contains("Empty")
            || empty_err.contains("empty")
            || empty_err.contains("Malformed"),
        "Empty file error must be descriptive, got: {}",
        empty_err
    );

    // 不存在路径
    let nonexistent_file = test_dir.join("不存在_nonexistent.pdb");
    let missing_result = molnova_io::load::load_file(&nonexistent_file);
    assert!(
        missing_result.is_err(),
        "Missing file must return Err, never panic"
    );

    // 清理测试临时目录
    fs::remove_dir_all(&test_dir).ok();

    println!("Part 4 Windows Chinese path, empty file, and path sanitization verified");
    println!("=== All P0-04 Diagnostics & Error Domain assertions passed! ===");
}
