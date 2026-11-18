//! Dependencies and License Manifest Locking Verification Test (P0-02)
//!
//! 满足 P0-02 规范契约：
//! - `verify_p0_02` 独立验收测试
//! - 验证 `Cargo.lock` 存在且锁定核心技术栈（wgpu=30.0.1, egui/egui-wgpu/egui-winit=0.37.0, winit=0.30.13）
//! - 验证 `docs/THIRD_PARTY.md` 存在且包含所有核心第三方依赖及许可证声明
//! - 验证 `wgpu` 在依赖树中唯一，无冲突 major 版本

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p0_02_dependency_locking_and_license_manifest() {
    println!("=== Starting P0-02 Dependency Locking & License Manifest Verification ===");
    let root = get_project_root();

    // -------------------------------------------------------------------------
    // 1. Cargo.lock 存在性与关键版本锁定核验
    // -------------------------------------------------------------------------
    let cargo_lock_path = root.join("Cargo.lock");
    assert!(
        cargo_lock_path.is_file(),
        "Cargo.lock must exist and be committed"
    );
    let cargo_lock = fs::read_to_string(&cargo_lock_path).expect("Read Cargo.lock");

    assert!(
        cargo_lock.contains("name = \"wgpu\"\nversion = \"30.0.1\""),
        "wgpu must be locked to 30.0.1 in Cargo.lock"
    );
    assert!(
        cargo_lock.contains("name = \"egui\"\nversion = \"0.37.0\""),
        "egui must be locked to 0.37.0 in Cargo.lock"
    );
    assert!(
        cargo_lock.contains("name = \"egui-wgpu\"\nversion = \"0.37.0\""),
        "egui-wgpu must be locked to 0.37.0 in Cargo.lock"
    );
    assert!(
        cargo_lock.contains("name = \"egui-winit\"\nversion = \"0.37.0\""),
        "egui-winit must be locked to 0.37.0 in Cargo.lock"
    );
    assert!(
        cargo_lock.contains("name = \"winit\"\nversion = \"0.30.13\""),
        "winit must be locked to 0.30.13 in Cargo.lock"
    );
    println!("Part 1 Cargo.lock versions verified");

    // -------------------------------------------------------------------------
    // 2. docs/THIRD_PARTY.md 完整性核验
    // -------------------------------------------------------------------------
    let third_party_doc = root.join("docs").join("THIRD_PARTY.md");
    assert!(third_party_doc.is_file(), "docs/THIRD_PARTY.md must exist");
    let doc_content = fs::read_to_string(&third_party_doc).expect("Read docs/THIRD_PARTY.md");

    assert!(doc_content.contains("wgpu"));
    assert!(doc_content.contains("30.0.1"));
    assert!(doc_content.contains("egui"));
    assert!(doc_content.contains("0.37.0"));
    assert!(doc_content.contains("winit"));
    assert!(doc_content.contains("0.30.13"));
    assert!(doc_content.contains("nalgebra"));
    assert!(doc_content.contains("rayon"));
    assert!(doc_content.contains("serde"));
    assert!(doc_content.contains("thiserror"));
    assert!(doc_content.contains("anyhow"));
    assert!(doc_content.contains("tracing"));
    assert!(doc_content.contains("License Summary"));
    println!("Part 2 docs/THIRD_PARTY.md manifest verified");

    // -------------------------------------------------------------------------
    // 3. 依赖树无冲突 wgpu major 版本检查
    // -------------------------------------------------------------------------
    let output = Command::new("cargo")
        .args(["tree", "-i", "wgpu"])
        .current_dir(&root)
        .output()
        .expect("Failed to execute cargo tree");

    assert!(
        output.status.success(),
        "cargo tree -i wgpu must succeed, stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let tree_str = String::from_utf8_lossy(&output.stdout);
    let mut found_wgpu = false;
    for line in tree_str.lines() {
        let trimmed = line.trim_start_matches(|c: char| !c.is_alphabetic());
        if trimmed.starts_with("wgpu v") {
            found_wgpu = true;
            assert!(
                trimmed.starts_with("wgpu v30.0.1"),
                "Found unexpected wgpu version in tree: {}",
                line
            );
        }
    }
    assert!(found_wgpu, "Must have found wgpu in dependency tree");

    println!("Part 3 Dependency tree clean wgpu version check passed");
    println!("=== All P0-02 Dependency and License tests passed! ===");
}
