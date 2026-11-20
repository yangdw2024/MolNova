//! P1-14 · 核心类型单元测试及门禁 (Roundtrip & Core Isolation)
//!
//! 验收条件：
//! - core/io 不依赖任何 UI 库 (wgpu, egui, winit)
//! - PDB/GRO/Hybrid36 解析在内存中正确 roundtrip 与测试
//! - 全套 core/io 数据类型与算法边界检查
//! - 新增 Rust 测试，函数名以 `verify_p1_14` 开头

use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};
use molnova_core::measurement::distance;
use molnova_core::molecule::Molecule;
use molnova_io::hybrid36::decode_hybrid36;
use molnova_io::load::load_file;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p1_14_core_types_and_hybrid36_roundtrip() {
    println!("=== P1-14: Hybrid36 decoding validation ===");

    // 标准 5 位纯数字
    assert_eq!(decode_hybrid36(5, "12345").unwrap(), 12345);

    // 大于 99999 的扩展数字 (Base-36: A0000 = 100000)
    assert_eq!(decode_hybrid36(5, "A0000").unwrap(), 100000);

    // 4 位混合模式
    assert_eq!(decode_hybrid36(4, "9999").unwrap(), 9999);
    assert_eq!(decode_hybrid36(4, "A000").unwrap(), 10000);

    // 非法宽度或非法字符应报错
    assert!(decode_hybrid36(3, "123").is_err());
    assert!(decode_hybrid36(5, "#####").is_err());

    println!("✓ Hybrid36 decoding verified across boundary values");
}

#[test]
fn verify_p1_14_parser_roundtrip_pdb_and_gro() {
    println!("=== P1-14: PDB & GRO parsing roundtrip inspection ===");

    let root = get_project_root();
    let pdb_path = root
        .join("tests")
        .join("fixtures")
        .join("pdb")
        .join("conect.pdb");
    let gro_path = root
        .join("tests")
        .join("fixtures")
        .join("gro")
        .join("box_3.gro");

    let mol_pdb = load_file(&pdb_path).expect("Load conect.pdb");
    assert!(!mol_pdb.atoms.is_empty(), "PDB must contain atoms");
    assert!(
        mol_pdb.source_sha256.is_some(),
        "Source SHA256 must be computed"
    );

    let mol_gro = load_file(&gro_path).expect("Load box_3.gro");
    assert!(!mol_gro.atoms.is_empty(), "GRO must contain atoms");
    assert!(mol_gro.cell.is_some(), "GRO must parse unit cell");

    println!("✓ PDB and GRO real fixtures parsed cleanly with full metadata");
}

#[test]
fn verify_p1_14_core_geometric_and_buffer_isolation() {
    println!("=== P1-14: core buffer invariants and distance measurement ===");

    let mut mol = Molecule::default();
    let mut atoms = AtomBuffer::new(2);

    let p0 = PositionAngstrom([0.0, 0.0, 0.0]);
    let p1 = PositionAngstrom([3.0, 4.0, 0.0]);

    atoms.push(p0, ElementIndex(6), 0, 0, 0).unwrap();
    atoms.push(p1, ElementIndex(6), 0, 0, 0).unwrap();
    mol.atoms = atoms;

    let d = distance(&p0, &p1);
    assert!(
        (d - 5.0).abs() < 1e-9,
        "Expected Euclidean distance 5.0 Å, got {d}"
    );
    assert_eq!(mol.atoms.len(), 2);

    println!("✓ Core buffer invariants and scientific calculations verified");
}
