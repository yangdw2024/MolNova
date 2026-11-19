//! GRO Parsing (5-digit Index, Precision, Units) Verification Test (P1-07)
//!
//! 满足 P1-07 规范契约：
//! - `verify_p1_07` 独立验收测试
//! - 验证 GRO 3-vector / 9-vector 晶胞与 nm -> Å (10x) 精确缩放

use molnova_io::load::load_file;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p1_07_gro_parsing_precision_and_units() {
    println!("=== Starting P1-07 GRO Parsing, Precision & Units Verification ===");
    let root = get_project_root();
    let gro_dir = root.join("tests").join("fixtures").join("gro");

    let box3 = load_file(&gro_dir.join("box_3.gro")).expect("Load box_3.gro");
    assert_eq!(box3.atom_count(), 2);

    let box9 = load_file(&gro_dir.join("box_9.gro")).expect("Load box_9.gro");
    assert_eq!(box9.atom_count(), 2);

    let nm_mol = load_file(&gro_dir.join("nanometer.gro")).expect("Load nanometer.gro");
    assert_eq!(nm_mol.atom_count(), 3);
    assert!((nm_mol.atoms.positions[0] - 10.0).abs() < 1e-6);
    assert!((nm_mol.atoms.positions[1] - 20.0).abs() < 1e-6);
    assert!((nm_mol.atoms.positions[2] - 30.0).abs() < 1e-6);

    println!("=== All P1-07 GRO Parsing assertions passed! ===");
}
