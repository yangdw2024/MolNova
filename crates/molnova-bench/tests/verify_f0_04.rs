use std::path::Path;
use std::process::Command;

#[test]
fn verify_f0_04_mnbench_cli_contract() {
    let bin = env!("CARGO_BIN_EXE_mnbench");
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let minimal_pdb = workspace_root
        .join("tests")
        .join("fixtures")
        .join("minimal.pdb");

    // 1. 正例：mnbench inspect --help
    let help = Command::new(bin)
        .args(["inspect", "--help"])
        .output()
        .unwrap();
    assert!(help.status.success());
    let help_out = String::from_utf8_lossy(&help.stdout);
    assert!(help_out.contains("--input"));
    assert!(help_out.contains("--format"));

    // 2. 正例：mnbench inspect --input minimal.pdb --format json
    let inspect = Command::new(bin)
        .args(["inspect", "--input"])
        .arg(&minimal_pdb)
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert!(inspect.status.success());
    let inspect_out = String::from_utf8_lossy(&inspect.stdout);
    assert!(
        inspect_out.contains("\"status\": \"VERIFIED_IO\"")
            || inspect_out.contains("\"status\": \"UNVERIFIED\"")
    );
    assert!(inspect_out.contains("\"source_sha256\""));
    assert!(inspect_out.contains("\"peak_private_bytes\": null"));

    // 3. 反例：未知子命令与未知参数必须退出非 0
    let bad_sub = Command::new(bin).arg("bogus_cmd").output().unwrap();
    assert!(!bad_sub.status.success());

    let bad_opt = Command::new(bin)
        .args(["inspect", "--unknown-flag"])
        .output()
        .unwrap();
    assert!(!bad_opt.status.success());

    // 4. 反例：未实现子命令绝不返回假 PASS (退出非 0)
    for sub in ["generate", "render", "memory", "stress"] {
        let out = Command::new(bin).arg(sub).output().unwrap();
        assert!(
            !out.status.success(),
            "{sub} must exit non-zero until implemented"
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("UNVERIFIED"));
    }

    // 5. 边界/反例：空文件与不存在文件输出结构化 JSON 错误且退出非 0
    let tmp = std::env::temp_dir().join("molnova_f0_04_empty.pdb");
    std::fs::write(&tmp, b"").unwrap();
    let empty_res = Command::new(bin)
        .args(["inspect", "--input"])
        .arg(&tmp)
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert!(!empty_res.status.success());
    let empty_err = String::from_utf8_lossy(&empty_res.stderr);
    assert!(empty_err.contains("\"status\": \"ERROR\""));
    let _ = std::fs::remove_file(&tmp);

    let missing_res = Command::new(bin)
        .args([
            "inspect",
            "--input",
            "nonexistent_file_12345.pdb",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert!(!missing_res.status.success());
}
