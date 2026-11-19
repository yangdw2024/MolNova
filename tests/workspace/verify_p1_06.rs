//! PDB CONECT Bond Construction and Topology Deduplication Verification Test (P1-06)
//!
//! 满足 P1-06 规范契约：
//! - `verify_p1_06` 独立验收测试
//! - 验证双向 CONECT 记录 (`1->2`, `2->1 3`, `3->2`) 自动去重为 2 条无向共价键
//! - 验证无自环、无越界索引

use molnova_io::load::load_file;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p1_06_pdb_conect_and_bond_deduplication() {
    println!("=== Starting P1-06 PDB CONECT & Bond Deduplication Verification ===");
    let root = get_project_root();
    let conect_path = root
        .join("tests")
        .join("fixtures")
        .join("pdb")
        .join("conect.pdb");

    let mol = load_file(&conect_path).expect("Load conect.pdb must succeed");
    assert_eq!(mol.atom_count(), 3);
    assert_eq!(
        mol.bond_count(),
        2,
        "Bidirectional CONECT (1-2, 2-1, 2-3, 3-2) must deduplicate to 2 undirected bonds"
    );

    for (&a, &b) in mol.bonds.atom_a.iter().zip(mol.bonds.atom_b.iter()) {
        assert_ne!(a, b, "Self-loop bonds must not exist");
        assert!((a.0 as u64) < mol.atom_count());
        assert!((b.0 as u64) < mol.atom_count());
    }

    println!("=== All P1-06 PDB CONECT & Bond Deduplication assertions passed! ===");
}
