use std::path::Path;
use std::process::Command;

#[test]
fn verify_f1_08_real_data_inspection() {
    let bin = env!("CARGO_BIN_EXE_mnbench");
    let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let reference = workspace_root
        .join("tests")
        .join("golden")
        .join("reference.json");
    let bp_data = workspace_root
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("v5_blueprint")
        .join("MolNova_完整核验_全产品无人值守重建包_20261029")
        .join("90_原始进度快照_只读")
        .join("04_测试数据");

    let real_pdb = bp_data.join("ydw-PM6-FClFCl.pdb");
    let real_gro = bp_data.join("FClFCl_md2.gro");

    if real_pdb.is_file() {
        let out = Command::new(bin)
            .args(["verify", "--input"])
            .arg(&real_pdb)
            .args(["--reference"])
            .arg(&reference)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "PDB verify failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("atoms=321554"));
    }

    if real_gro.is_file() {
        let out = Command::new(bin)
            .args(["verify", "--input"])
            .arg(&real_gro)
            .args(["--reference"])
            .arg(&reference)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "GRO verify failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("atoms=69110"));
    }

    // 反例：1 字节变更、删除尾行、错误期望值必须全部返回非 0
    let tmp_dir = std::env::temp_dir().join("molnova_f1_08_neg");
    let _ = std::fs::create_dir_all(&tmp_dir);

    let minimal_gro = workspace_root
        .join("tests")
        .join("fixtures")
        .join("minimal.gro");
    let mut gro_bytes = std::fs::read(&minimal_gro).unwrap();
    gro_bytes[0] ^= 0x01; // 1 字节变更
    let tampered_gro = tmp_dir.join("tampered.gro");
    std::fs::write(&tampered_gro, &gro_bytes).unwrap();
    let res1 = Command::new(bin)
        .args(["verify", "--input"])
        .arg(&tampered_gro)
        .args(["--reference"])
        .arg(&reference)
        .output()
        .unwrap();
    assert!(
        !res1.status.success(),
        "1-byte tampered GRO must fail verify"
    );

    // 删除尾行（box 缺失）
    let min_text = std::fs::read_to_string(&minimal_gro).unwrap();
    let mut lines: Vec<&str> = min_text.lines().collect();
    lines.pop();
    let trunc_gro = tmp_dir.join("trunc.gro");
    std::fs::write(&trunc_gro, lines.join("\n")).unwrap();
    let res2 = Command::new(bin)
        .args(["inspect", "--input"])
        .arg(&trunc_gro)
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert!(
        !res2.status.success(),
        "truncated GRO without box must fail inspect"
    );

    // 修改 reference.json 中的期望值必须失败
    let bad_ref = tmp_dir.join("bad_ref.json");
    let ref_text = std::fs::read_to_string(&reference).unwrap();
    std::fs::write(&bad_ref, ref_text.replace("321554", "321555")).unwrap();
    if real_pdb.is_file() {
        let res3 = Command::new(bin)
            .args(["verify", "--input"])
            .arg(&real_pdb)
            .args(["--reference"])
            .arg(&bad_ref)
            .output()
            .unwrap();
        assert!(
            !res3.status.success(),
            "wrong expected atom count must fail verify"
        );
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
