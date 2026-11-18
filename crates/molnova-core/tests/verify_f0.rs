//! F0 阶段基线验证测试

use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("molnova-core should live under <workspace>/crates/molnova-core")
        .to_path_buf()
}

fn validate_workspace_manifest(manifest_path: &Path) -> Result<Vec<String>, String> {
    let text = std::fs::read_to_string(manifest_path)
        .map_err(|e| format!("failed to read {}: {e}", manifest_path.display()))?;
    if !text.contains("[workspace]") {
        return Err("missing [workspace] section".to_string());
    }
    let expected_members = [
        "crates/molnova-core",
        "crates/molnova-io",
        "crates/molnova-render",
        "crates/molnova-app",
        "crates/molnova-bench",
    ];
    let mut found = Vec::new();
    for member in expected_members {
        if !text.contains(member) {
            return Err(format!("missing workspace member: {member}"));
        }
        found.push(member.to_string());
    }
    Ok(found)
}

#[test]
fn verify_f0_01_clean_windows_workspace_and_toolchain() {
    let root = workspace_root();

    // 正例：5 个核心 crate 存在且 manifest 完整
    let members = validate_workspace_manifest(&root.join("Cargo.toml"))
        .expect("workspace Cargo.toml must list all 5 crates");
    assert_eq!(members.len(), 5);

    // 正例：锁定文件与工具链配置存在
    assert!(root.join("Cargo.lock").is_file(), "Cargo.lock must exist");
    let toolchain = std::fs::read_to_string(root.join("rust-toolchain.toml"))
        .expect("rust-toolchain.toml must exist");
    assert!(
        toolchain.contains("1.99.1"),
        "rust-toolchain.toml must pin 1.99.1"
    );

    // 正例：.gitignore 忽略 target/ 与构建产物
    let gitignore =
        std::fs::read_to_string(root.join(".gitignore")).expect(".gitignore must exist");
    assert!(gitignore.contains("target/"));

    // 正例：scripts/check.ps1 不掩盖 warnings，且不强制覆盖外部 RUSTUP_HOME/CARGO_HOME
    let check_ps1 =
        std::fs::read_to_string(root.join("scripts").join("check.ps1")).expect("check.ps1 exists");
    assert!(
        !check_ps1.contains("-A dead_code"),
        "check.ps1 must not suppress dead_code warnings"
    );
    assert!(
        check_ps1.contains("-D warnings"),
        "check.ps1 must enforce -D warnings"
    );
    assert!(
        check_ps1.contains("if (-not $env:RUSTUP_HOME)"),
        "check.ps1 must allow overriding RUSTUP_HOME"
    );

    // 反例 & 边界：缺失路径与空 manifest 必须返回 Err 而非 panic
    let missing_err = validate_workspace_manifest(&root.join("nonexistent_Cargo.toml"));
    assert!(missing_err.is_err());
    let temp_dir = std::env::temp_dir().join("molnova_f0_01_bad_manifest");
    let _ = std::fs::create_dir_all(&temp_dir);
    let bad_manifest = temp_dir.join("Cargo.toml");
    std::fs::write(&bad_manifest, "[package]\nname = \"bad\"\n").unwrap();
    let bad_err = validate_workspace_manifest(&bad_manifest);
    assert!(bad_err.is_err());
    let _ = std::fs::remove_file(&bad_manifest);
    let _ = std::fs::remove_dir(&temp_dir);
}
