//! P1-11 · 空间邻域驱动的可选化学键推断验证测试
//!
//! 验收条件：
//! - 跨 PBC 可正确识别一条真键
//! - 紧密堆积两分子不误生成跨分子键
//! - 默认策略下不自动推断（enabled=false 返回 0 键）
//! - 输出 provenance 标记为 Inferred

use molnova_core::atom::ElementIndex;
use molnova_core::bond::BondOrigin;
use molnova_core::molecule::UnitCell;
use molnova_io::bond_infer::{BondInferPolicy, infer_bonds};

#[test]
fn verify_p1_11_cross_pbc_bond_inference() {
    println!("=== P1-11: cross-PBC bond correctly inferred ===");

    // 10.0 Å 立方晶胞
    let cell =
        UnitCell::from_pdb_cryst1(10.0, 10.0, 10.0, 90.0, 90.0, 90.0).expect("Orthogonal cell");

    // 两个碳原子（C-C 典型键长 ~1.54 Å），分别位于晶胞相对两端：0.5 Å 与 9.5 Å
    // 最小镜像距离 = 10.0 - 9.0 = 1.0 Å < (0.76 + 0.76 + 0.4) = 1.92 Å
    let positions = vec![[0.5, 5.0, 5.0], [9.5, 5.0, 5.0]];
    let elements = vec![
        ElementIndex::from_symbol_checked("C").unwrap(),
        ElementIndex::from_symbol_checked("C").unwrap(),
    ];

    let policy = BondInferPolicy {
        enabled: true,
        ..Default::default()
    };

    let bonds = infer_bonds(&positions, &elements, Some(&cell), &policy);
    assert_eq!(
        bonds.len(),
        1,
        "Should infer exactly one cross-PBC bond between near-boundary atoms"
    );
    assert_eq!(bonds.atom_a[0].0, 0);
    assert_eq!(bonds.atom_b[0].0, 1);
    assert!(matches!(
        bonds.origin[0],
        BondOrigin::Inferred { method_id: 1 }
    ));

    println!("✓ Cross-PBC bond correctly inferred with Inferred provenance");
}

#[test]
fn verify_p1_11_tightly_packed_molecules_no_intermolecular_bonds() {
    println!("=== P1-11: tightly packed molecules do NOT form intermolecular bonds ===");

    // 两个紧密堆积的水分子，分子 1 残基 0，分子 2 残基 1
    // 即使两个原子在空间上接近，分子隔离策略亦禁止成键
    let positions = vec![
        [0.0, 0.0, 0.0], // Mol 1: O
        [0.9, 0.0, 0.0], // Mol 1: H
        [1.3, 0.0, 0.0], // Mol 2: H (与 Mol 1 的 H 距离仅 0.4 Å，但属于不同分子)
        [2.2, 0.0, 0.0], // Mol 2: O
    ];
    let elements = vec![
        ElementIndex::from_symbol_checked("O").unwrap(),
        ElementIndex::from_symbol_checked("H").unwrap(),
        ElementIndex::from_symbol_checked("H").unwrap(),
        ElementIndex::from_symbol_checked("O").unwrap(),
    ];

    let policy = BondInferPolicy {
        enabled: true,
        residue_indices: Some(vec![0, 0, 1, 1]),
        ..Default::default()
    };

    let bonds = infer_bonds(&positions, &elements, None, &policy);

    // 检查成键：只允许分子内 (0,1) 和 (2,3) 成键，绝对不允许 (1,2) 跨分子键
    assert_eq!(bonds.len(), 2, "Only 2 intra-molecular bonds allowed");
    for k in 0..bonds.len() {
        let a = bonds.atom_a[k].0;
        let b = bonds.atom_b[k].0;
        assert!(
            (a == 0 && b == 1) || (a == 2 && b == 3),
            "Unexpected bond ({a}, {b}) across distinct molecules"
        );
    }

    println!("✓ Intermolecular bonds successfully prevented under residue isolation");
}

#[test]
fn verify_p1_11_default_disabled_policy() {
    println!("=== P1-11: default policy disables bond inference ===");

    let positions = vec![[0.0, 0.0, 0.0], [1.4, 0.0, 0.0]];
    let elements = vec![
        ElementIndex::from_symbol_checked("C").unwrap(),
        ElementIndex::from_symbol_checked("C").unwrap(),
    ];

    let default_policy = BondInferPolicy::default();
    assert!(
        !default_policy.enabled,
        "Bond inference must be disabled by default"
    );

    let bonds = infer_bonds(&positions, &elements, None, &default_policy);
    assert_eq!(
        bonds.len(),
        0,
        "Disabled policy must return zero inferred bonds"
    );

    println!("✓ Default policy disabled verification passed");
}
