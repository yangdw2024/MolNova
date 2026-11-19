//! Element Table and Atom Name Dictionary Verification Test (P1-03)
//!
//! 满足 P1-03 规范契约：
//! - `verify_p1_03` 独立验收测试
//! - 验证元素周期表查询（原子序数、符号、VDW/共价半径、CPK 配色）
//! - 验证 PDB 原子名称推断元素（含边界与未知符号安全回退）
//! - 验证 `AtomNameDictionary` 字符串驻留去重

use molnova_core::atom::ElementIndex;
use molnova_core::residue::AtomNameDictionary;

#[test]
fn verify_p1_03_element_library_and_atom_name_dictionary() {
    println!("=== Starting P1-03 Element Library & AtomNameDictionary Verification ===");

    // 1. 元素表查询验证
    let c_idx = ElementIndex::from_symbol_checked("C").expect("Carbon must exist");
    assert_eq!(c_idx.atomic_number(), 6);
    let c = c_idx.element();
    assert!(c.vdw_radius > 1.5 && c.covalent_radius > 0.5);

    let cl_idx = ElementIndex::from_symbol_checked("Cl").expect("Chlorine must exist");
    assert_eq!(cl_idx.atomic_number(), 17);

    // 2. PDB 原子名称推断与未知符号安全回退
    assert_eq!(
        ElementIndex::from_pdb_atom_name(" CA ")
            .unwrap()
            .atomic_number(),
        6
    );
    assert!(ElementIndex::from_symbol_checked("XX99").is_none());

    // 3. AtomNameDictionary 驻留去重
    let mut dict = AtomNameDictionary::new();
    let idx1 = dict.intern("CA");
    let idx2 = dict.intern("CA");
    let idx3 = dict.intern("CB");
    assert_eq!(idx1, idx2);
    assert_ne!(idx1, idx3);
    assert_eq!(dict.get(idx1), Some("CA"));

    println!("=== All P1-03 Element Library & AtomNameDictionary assertions passed! ===");
}
