//! Workspace and Fixed Toolchain Initialization Verification Test (P0-01)
//!
//! 满足 P0-01 规范契约：
//! - `verify_p0_01` 独立验收测试
//! - 验证 `Cargo.toml` 工作区配置（resolver="3", edition="2024", 7 个核心 crate）
//! - 验证 `rust-toolchain.toml` 锁定规范（1.99.1, rustfmt, clippy, x86_64-pc-windows-msvc）
//! - 验证 `rustfmt.toml` 与 `.gitignore` 存在且格式合规
//! - 验证 `cargo metadata --format-version 1 --no-deps` 正确性

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p0_01_workspace_and_toolchain_initialization() {
    println!("=== Starting P0-01 Workspace and Toolchain Verification ===");
    let root = get_project_root();

    // -------------------------------------------------------------------------
    // 1. Cargo.toml 验证
    // -------------------------------------------------------------------------
    let cargo_toml_path = root.join("Cargo.toml");
    assert!(cargo_toml_path.is_file(), "Cargo.toml must exist");
    let cargo_toml = fs::read_to_string(&cargo_toml_path).expect("Read Cargo.toml");

    assert!(
        cargo_toml.contains("resolver = \"3\""),
        "Workspace must specify resolver = \"3\""
    );
    assert!(
        cargo_toml.contains("edition = \"2024\""),
        "Workspace must specify edition = \"2024\""
    );

    let required_members = [
        "crates/molnova-core",
        "crates/molnova-io",
        "crates/molnova-render",
        "crates/molnova-science",
        "crates/molnova-compat",
        "crates/molnova-app",
        "crates/molnova-bench",
    ];

    for member in &required_members {
        assert!(
            cargo_toml.contains(member),
            "Workspace must include member: {}",
            member
        );
        let member_path = root.join(member).join("Cargo.toml");
        assert!(
            member_path.is_file(),
            "Member Cargo.toml must exist: {:?}",
            member_path
        );
    }
    println!("Part 1 Cargo.toml workspace configuration verified");

    // -------------------------------------------------------------------------
    // 2. rust-toolchain.toml 验证
    // -------------------------------------------------------------------------
    let toolchain_path = root.join("rust-toolchain.toml");
    assert!(toolchain_path.is_file(), "rust-toolchain.toml must exist");
    let toolchain_toml = fs::read_to_string(&toolchain_path).expect("Read rust-toolchain.toml");

    assert!(
        toolchain_toml.contains("channel = \"1.99.1\""),
        "Toolchain channel must be locked to 1.99.1"
    );
    assert!(
        toolchain_toml.contains("rustfmt"),
        "Toolchain must include rustfmt component"
    );
    assert!(
        toolchain_toml.contains("clippy"),
        "Toolchain must include clippy component"
    );
    assert!(
        toolchain_toml.contains("x86_64-pc-windows-msvc"),
        "Toolchain must target x86_64-pc-windows-msvc"
    );
    println!("Part 2 rust-toolchain.toml configuration verified");

    // -------------------------------------------------------------------------
    // 3. rustfmt.toml 与 .gitignore 验证
    // -------------------------------------------------------------------------
    let rustfmt_path = root.join("rustfmt.toml");
    assert!(rustfmt_path.is_file(), "rustfmt.toml must exist");
    let rustfmt_toml = fs::read_to_string(&rustfmt_path).expect("Read rustfmt.toml");
    assert!(
        rustfmt_toml.contains("edition = \"2024\""),
        "rustfmt.toml must target edition 2024"
    );

    let gitignore_path = root.join(".gitignore");
    assert!(gitignore_path.is_file(), ".gitignore must exist");
    let gitignore = fs::read_to_string(&gitignore_path).expect("Read .gitignore");
    assert!(
        gitignore.contains("target/"),
        ".gitignore must ignore target/"
    );
    println!("Part 3 rustfmt.toml and .gitignore verified");

    // -------------------------------------------------------------------------
    // 4. cargo metadata --format-version 1 --no-deps 命令验证
    // -------------------------------------------------------------------------
    let output = Command::new("cargo")
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(&root)
        .output()
        .expect("Failed to execute cargo metadata");

    assert!(
        output.status.success(),
        "cargo metadata must succeed, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let metadata_json: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("cargo metadata output must be valid JSON");

    let packages = metadata_json["packages"]
        .as_array()
        .expect("packages must be array");
    assert!(
        packages.len() >= 7,
        "Expected at least 7 workspace packages, found {}",
        packages.len()
    );

    let package_names: Vec<&str> = packages.iter().filter_map(|p| p["name"].as_str()).collect();

    for expected_name in &[
        "molnova-core",
        "molnova-io",
        "molnova-render",
        "molnova-science",
        "molnova-compat",
        "molnova-app",
        "molnova-bench",
    ] {
        assert!(
            package_names.contains(expected_name),
            "Package {} must be present in cargo metadata",
            expected_name
        );
    }

    println!(
        "Part 4 cargo metadata output verified (packages: {:?})",
        package_names
    );
    println!("=== All P0-01 Workspace and Toolchain tests passed! ===");
}
