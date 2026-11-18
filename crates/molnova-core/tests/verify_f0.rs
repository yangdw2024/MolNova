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

#[test]
fn verify_f0_02_golden_reference_and_sha256() {
    use molnova_core::sha256::{sha256_bytes, sha256_file};

    let root = workspace_root();
    let golden_path = root.join("tests").join("golden").join("reference.json");
    assert!(
        golden_path.is_file(),
        "frozen golden reference.json must exist"
    );

    let golden_text =
        std::fs::read_to_string(&golden_path).expect("reference.json must be readable");
    // 正例：检查 321554/69110/273522/关键哈希是否冻结在 reference.json
    assert!(golden_text.contains("\"atoms\": 321554"));
    assert!(golden_text.contains("\"atoms\": 69110"));
    assert!(golden_text.contains("\"unique_undirected_raw_label_pairs\": 273522"));
    assert!(
        golden_text.contains("05aff1bb042d4d4a918c0796e9e172dc6237da383424fcf3fe46bb7d0e5ae936")
    );
    assert!(
        golden_text.contains("9197da8bc3290c7f33f2d29ea886d9c56367c000eeae4a584ddb91fbf0c0742c")
    );

    // 正例：fixtures 存在且非空
    let min_pdb = root.join("tests").join("fixtures").join("minimal.pdb");
    let min_gro = root.join("tests").join("fixtures").join("minimal.gro");
    assert!(min_pdb.is_file());
    assert!(min_gro.is_file());

    // 正例：SHA-256 与 NIST 向量一致
    assert_eq!(
        sha256_bytes(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    // 反例/边界：篡改 1 字节必须改变 SHA-256，不存在文件必须返回 Err
    let orig_bytes = std::fs::read(&min_pdb).unwrap();
    let orig_hash = sha256_file(&min_pdb).unwrap();
    let mut tampered = orig_bytes.clone();
    tampered[0] ^= 0x01;
    assert_ne!(orig_hash, sha256_bytes(&tampered));
    assert!(sha256_file(&root.join("tests").join("fixtures").join("missing.pdb")).is_err());
}

#[test]
fn verify_f0_03_strict_gate_and_evidence_protocol() {
    let root = workspace_root();

    // 正例：严格门禁脚本、新证据制度文档与状态文件存在
    let qa_gate = root.join("scripts").join("qa-gate.ps1");
    assert!(qa_gate.is_file(), "scripts/qa-gate.ps1 must exist");
    let protocol =
        std::fs::read_to_string(root.join("docs").join("qa").join("evidence_protocol.md"))
            .expect("evidence_protocol.md must exist");
    assert!(protocol.contains("gate_v2.py"));
    assert!(protocol.contains("scene.png"));

    let task_status_path = root.join("state").join("task_status.json");
    assert!(
        task_status_path.is_file(),
        "state/task_status.json must exist"
    );
    let task_status = std::fs::read_to_string(&task_status_path).unwrap();
    // 历史 P0-P8 不得继承旧 PASS
    assert!(task_status.contains("\"P0-01\""));
    assert!(
        !task_status.contains("\"P8-10\": {\n      \"status\": \"VERIFIED\""),
        "legacy P8-10 must not be pre-verified"
    );

    // 真实调用 gate_v2.py 验证未完成阶段 F8 返回非 0
    let bp_root = root
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace parent")
        .join("v5_blueprint")
        .join("MolNova_完整核验_全产品无人值守重建包_20261029");
    let gate_py = bp_root.join("50_QA_工具").join("gate_v2.py");
    if gate_py.is_file() {
        let phase_out = std::process::Command::new("python")
            .arg(&gate_py)
            .arg("phase")
            .arg("F8")
            .output()
            .expect("python gate_v2.py should execute");
        assert!(
            !phase_out.status.success(),
            "unverified phase F8 must return non-zero"
        );

        // 反例：尝试 verify 一个依赖未满足或没有证据的任务 F8-05，必须被拒绝
        let bad_verify = std::process::Command::new("python")
            .arg(&gate_py)
            .arg("verify")
            .arg("F8-05")
            .output()
            .expect("python gate_v2.py should execute");
        assert!(
            !bad_verify.status.success(),
            "gate_v2.py verify must reject missing dependencies/evidence"
        );
    }
}
