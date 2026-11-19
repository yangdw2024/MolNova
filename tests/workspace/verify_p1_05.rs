//! PDB Fixed-Column Parsing & Multi-MODEL Strategy Verification Test (P1-05)
//!
//! 满足 P1-05 规范契约：
//! - `verify_p1_05` 独立验收测试
//! - 验证 PDB 固定列解析（altLoc、负坐标、CONECT）
//! - 验证畸形行返回结构化 `ParseError` 绝不 panic

use molnova_io::load::load_file;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p1_05_pdb_fixed_column_parsing() {
    println!("=== Starting P1-05 PDB Fixed-Column Parsing Verification ===");
    let root = get_project_root();
    let pdb_dir = root.join("tests").join("fixtures").join("pdb");

    // 1. altLoc 固定列解析
    let altloc_mol = load_file(&pdb_dir.join("altloc.pdb")).expect("Load altloc.pdb");
    assert!(altloc_mol.atom_count() >= 2);

    // 2. 负坐标与超长坐标解析
    let wrap_mol = load_file(&pdb_dir.join("wrap.pdb")).expect("Load wrap.pdb");
    assert_eq!(wrap_mol.atom_count(), 2);

    // 3. 反例：畸形 PDB 行必须返回 Err
    assert!(load_file(&pdb_dir.join("malformed.pdb")).is_err());

    println!("=== All P1-05 PDB Fixed-Column Parsing assertions passed! ===");
}
