use std::path::Path;
use std::process::Command;

#[test]
fn verify_f0_04_molnova_diagnose_cli() {
    let bin = env!("CARGO_BIN_EXE_molnova");
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let minimal_pdb = workspace_root
        .join("tests")
        .join("fixtures")
        .join("minimal.pdb");

    // 正例：--open + --diagnose-json -
    let out = Command::new(bin)
        .arg("--open")
        .arg(&minimal_pdb)
        .args(["--diagnose-json", "-"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("\"status\": \"GPU_PROBED\"")
            || stdout.contains("\"status\": \"UNVERIFIED\"")
    );
    assert!(stdout.contains("\"source_sha256\""));
    assert!(stdout.contains("\"gpu\":"));

    // 反例：未知参数必须退出非 0
    let bad = Command::new(bin).arg("--bad-arg").output().unwrap();
    assert!(!bad.status.success());
}
