//! Unified Quality Command Entry Scripts Verification Test (P0-03)
//!
//! 满足 P0-03 规范契约：
//! - `verify_p0_03` 独立验收测试
//! - 验证 `scripts/check.ps1`, `scripts/build-release.ps1`, `scripts/bench.ps1` 存在与功能完整性
//! - 验证 `check.ps1 -Level quick|full` 契约，支持错误捕获与退出码传播
//! - 验证 `powershell` 执行 `check.ps1 -Level quick` 退出码为 0
//! - 验证错误参数（如无效 Level）引发非零退出码（反例验证）

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p0_03_quality_command_entry_scripts() {
    println!("=== Starting P0-03 Quality Command Entry Scripts Verification ===");
    let root = get_project_root();

    let check_script = root.join("scripts").join("check.ps1");
    let build_script = root.join("scripts").join("build-release.ps1");
    let bench_script = root.join("scripts").join("bench.ps1");

    // -------------------------------------------------------------------------
    // 1. 脚本存在性核验
    // -------------------------------------------------------------------------
    assert!(check_script.is_file(), "scripts/check.ps1 must exist");
    assert!(
        build_script.is_file(),
        "scripts/build-release.ps1 must exist"
    );
    assert!(bench_script.is_file(), "scripts/bench.ps1 must exist");

    // -------------------------------------------------------------------------
    // 2. 脚本内容契约核验
    // -------------------------------------------------------------------------
    let check_content = fs::read_to_string(&check_script).expect("Read check.ps1");
    assert!(check_content.contains("ValidateSet(\"quick\", \"full\")"));
    assert!(check_content.contains("cargo fmt --all -- --check"));
    assert!(check_content.contains("cargo clippy --workspace --all-targets -- -D warnings"));
    assert!(check_content.contains("cargo test --workspace"));
    assert!(check_content.contains("cargo build --workspace"));
    assert!(check_content.contains("exit 1"));

    let build_content = fs::read_to_string(&build_script).expect("Read build-release.ps1");
    assert!(build_content.contains("cargo build --release --locked --workspace"));
    assert!(build_content.contains("package-portable.ps1"));
    assert!(build_content.contains("package-installer.ps1"));

    let bench_content = fs::read_to_string(&bench_script).expect("Read bench.ps1");
    assert!(bench_content.contains("cargo run --release -p molnova-bench"));
    println!("Part 1 Script file contents and parameter contracts verified");

    // -------------------------------------------------------------------------
    // 3. 运行执行核验（正例）：check.ps1 -Level quick 必须退出 0
    // -------------------------------------------------------------------------
    let quick_out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            check_script.to_str().unwrap(),
            "-Level",
            "quick",
        ])
        .current_dir(&root)
        .output()
        .expect("Failed to execute check.ps1 quick");

    assert!(
        quick_out.status.success(),
        "check.ps1 -Level quick must succeed with exit 0, stdout: {}, stderr: {}",
        String::from_utf8_lossy(&quick_out.stdout),
        String::from_utf8_lossy(&quick_out.stderr)
    );
    let stdout_quick = String::from_utf8_lossy(&quick_out.stdout);
    assert!(
        stdout_quick.contains("ALL CHECKS PASSED"),
        "check.ps1 must output ALL CHECKS PASSED"
    );
    println!("Part 2 check.ps1 -Level quick passed successfully");

    // -------------------------------------------------------------------------
    // 4. 反例与边界测试：传递非法 Level 参数必须返回非零错误码
    // -------------------------------------------------------------------------
    let bad_out = Command::new("powershell")
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            check_script.to_str().unwrap(),
            "-Level",
            "invalid_nonexistent_level",
        ])
        .current_dir(&root)
        .output()
        .expect("Failed to execute check.ps1 bad level");

    assert!(
        !bad_out.status.success(),
        "check.ps1 with invalid level must return non-zero exit code"
    );
    println!("Part 3 Invalid parameter negative test passed (exited non-zero)");

    println!("=== All P0-03 Quality Command Entry assertions passed! ===");
}
