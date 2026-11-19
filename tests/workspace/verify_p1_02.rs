//! SOA Attribute Column Invariants Verification Test (P1-02)
//!
//! 满足 P1-02 规范契约：
//! - `verify_p1_02` 独立验收测试
//! - 验证 `Molecule::validate()` 对 SOA 属性列长度一致性的正例与反例校验

use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::molecule::Molecule;

#[test]
fn verify_p1_02_soa_attribute_column_invariants() {
    println!("=== Starting P1-02 SOA Attribute Column Invariants Verification ===");

    let mut mol = Molecule::new();
    let chain = mol.chains.intern("A");
    let res = mol.residues.intern(chain, 1, ' ', "ALA");
    let aname = mol.atom_names.intern("CA");

    let mut buf = AtomBuffer::new(2);
    buf.positions
        .extend_from_slice(&[0.0, 0.0, 0.0, 1.5, 0.0, 0.0]);
    buf.elements
        .extend_from_slice(&[ElementIndex(6), ElementIndex(7)]);
    buf.name_indices.extend_from_slice(&[aname, aname]);
    buf.residue_indices.extend_from_slice(&[res, res]);
    buf.chain_indices.extend_from_slice(&[chain, chain]);
    buf.selected.resize(1, 0);
    buf.hidden.resize(1, 0);
    mol.atoms = buf;

    // 正例：所有 SOA 列长度一致
    let val_res = mol.validate();
    assert!(
        val_res.is_ok(),
        "Valid SOA layout must pass validate(): {:?}",
        val_res
    );

    // 反例：人为破坏 elements 列长度
    mol.atoms.elements.pop();
    assert!(
        mol.validate().is_err(),
        "Mismatched SOA column length must return Err, never panic"
    );

    println!("=== All P1-02 SOA Attribute Column Invariants assertions passed! ===");
}
