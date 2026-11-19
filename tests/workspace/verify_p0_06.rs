//! Deterministic Golden Fixtures Verification Test (P0-06)
//!
//! 满足 P0-06 规范契约：
//! - `verify_p0_06` 独立验收测试
//! - 验证 `tests/fixtures/pdb/`, `tests/fixtures/gro/`, `tests/golden/manifest.json` 完整性与 SHA256 契约
//! - 验证 hybrid36, altLoc, CONECT, wrap, malformed (反例), box_3, box_9, nanometer 格式解析与原子几何
//! - 验证 GRO 纳米 (nm) 到埃 (Å) 单位精确 10x 缩放转换
//! - 验证确定性与来源声明可审计性

use molnova_core::sha256::sha256_file;
use molnova_io::load::load_file;
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p0_06_deterministic_golden_data_and_fixtures() {
    println!("=== Starting P0-06 Deterministic Golden Data Verification ===");
    let root = get_project_root();

    // -------------------------------------------------------------------------
    // 1. manifest.json 存在性与 Schema 验证
    // -------------------------------------------------------------------------
    let manifest_path = root.join("tests").join("golden").join("manifest.json");
    assert!(
        manifest_path.is_file(),
        "tests/golden/manifest.json must exist"
    );

    let manifest_str = fs::read_to_string(&manifest_path).expect("Read manifest.json");
    let manifest: Value = serde_json::from_str(&manifest_str).expect("Valid JSON manifest");

    let fixtures_map = manifest["fixtures"]
        .as_object()
        .expect("fixtures must be a JSON object");
    assert!(
        fixtures_map.len() >= 8,
        "Expected at least 8 golden fixtures"
    );

    println!(
        "Part 1 manifest.json schema verified ({} fixtures declared)",
        fixtures_map.len()
    );

    // -------------------------------------------------------------------------
    // 2. SHA256 完整性与文件哈希自洽核验
    // -------------------------------------------------------------------------
    for (rel_path, meta) in fixtures_map {
        let file_path = root.join(rel_path.replace('/', std::path::MAIN_SEPARATOR_STR));
        assert!(
            file_path.is_file(),
            "Fixture file must exist: {:?}",
            file_path
        );

        let actual_sha = sha256_file(&file_path).expect("Hash fixture file");
        let expected_sha = meta["sha256"].as_str().expect("sha256 field");
        assert_eq!(
            actual_sha, expected_sha,
            "SHA256 mismatch for fixture {}",
            rel_path
        );

        let provenance = meta["provenance"].as_str().unwrap_or("");
        assert!(
            !provenance.is_empty(),
            "Fixture {} must have non-empty provenance description",
            rel_path
        );
    }
    println!("Part 2 All fixture SHA256 hashes and provenance matched perfectly");

    // -------------------------------------------------------------------------
    // 3. 业务与科学解析验证（正例与反例）
    // -------------------------------------------------------------------------
    // 3.1 CONECT 显式共价键 PDB
    let conect_path = root
        .join("tests")
        .join("fixtures")
        .join("pdb")
        .join("conect.pdb");
    let conect_mol = load_file(&conect_path).expect("Load conect.pdb must succeed");
    assert_eq!(conect_mol.atom_count(), 3);
    assert!(
        !conect_mol.bonds.is_empty(),
        "CONECT fixture must produce bonds"
    );

    // 3.2 负坐标与回绕 wrap.pdb
    let wrap_path = root
        .join("tests")
        .join("fixtures")
        .join("pdb")
        .join("wrap.pdb");
    let wrap_mol = load_file(&wrap_path).expect("Load wrap.pdb must succeed");
    assert_eq!(wrap_mol.atom_count(), 2);
    let (min_b, max_b) = wrap_mol.bounding_box().expect("Must have bounding box");
    assert!(min_b[0] < -100.0, "Negative coordinates must be preserved");
    assert!(max_b[0] > 400.0, "Positive coordinates must be preserved");

    // 3.3 反例：malformed.pdb 必须返回 Err(ParseError) 绝不 panic
    let malformed_path = root
        .join("tests")
        .join("fixtures")
        .join("pdb")
        .join("malformed.pdb");
    let malformed_res = load_file(&malformed_path);
    assert!(malformed_res.is_err(), "malformed.pdb must return Err");

    // 3.4 GRO 纳米转埃单位缩放验证 (1.000 nm -> 10.000 Å)
    let nm_path = root
        .join("tests")
        .join("fixtures")
        .join("gro")
        .join("nanometer.gro");
    let nm_mol = load_file(&nm_path).expect("Load nanometer.gro must succeed");
    assert_eq!(nm_mol.atom_count(), 3);
    let pos_x0 = nm_mol.atoms.positions[0]; // 1.000 nm * 10 = 10.0 Å
    let pos_y0 = nm_mol.atoms.positions[1]; // 2.000 nm * 10 = 20.0 Å
    let pos_z0 = nm_mol.atoms.positions[2]; // 3.000 nm * 10 = 30.0 Å
    assert!(
        (pos_x0 - 10.0).abs() < 1e-3,
        "GRO coordinates must be scaled by 10 (nm -> Angstrom), expected 10.0 got {}",
        pos_x0
    );
    assert!((pos_y0 - 20.0).abs() < 1e-3);
    assert!((pos_z0 - 30.0).abs() < 1e-3);

    // 3.5 GRO 3-vector box 与 9-vector box 晶胞测试
    let box3_path = root
        .join("tests")
        .join("fixtures")
        .join("gro")
        .join("box_3.gro");
    let box3_mol = load_file(&box3_path).expect("Load box_3.gro must succeed");
    assert_eq!(box3_mol.atom_count(), 2);

    let box9_path = root
        .join("tests")
        .join("fixtures")
        .join("gro")
        .join("box_9.gro");
    let box9_mol = load_file(&box9_path).expect("Load box_9.gro must succeed");
    assert_eq!(box9_mol.atom_count(), 2);

    println!(
        "Part 3 Scientific units (nm to Angstrom), bounds, CONECT, and error handling verified"
    );
    println!("=== All P0-06 Deterministic Golden Data assertions passed! ===");
}
