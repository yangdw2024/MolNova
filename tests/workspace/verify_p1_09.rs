//! P1-09 · 残基和链字典与稳定映射验证测试
//!
//! 验收条件：
//! - 不同链同 resid 不合并
//! - 插入码 A/B 不合并成相同残基
//! - 外部 residue number 和内部 id 不混用
//! - 边界情况测试：空白链/残基名修剪、无效插入码、不存在的索引查询等

use molnova_core::residue::{ChainDictionary, ResidueDictionary};

#[test]
fn verify_p1_09_different_chains_same_resid_not_merged() {
    println!("=== P1-09: different chains with same resid are kept distinct ===");

    let mut chains = ChainDictionary::new();
    let mut residues = ResidueDictionary::new();

    let chain_a = chains.intern("A");
    let chain_b = chains.intern("B");
    assert_ne!(
        chain_a, chain_b,
        "Chain A and Chain B must have distinct indices"
    );

    // 相同 resid (100)、相同残基名 (ALA)，但链不同
    let res_id_a = residues.intern(chain_a, 100, ' ', "ALA");
    let res_id_b = residues.intern(chain_b, 100, ' ', "ALA");

    assert_ne!(
        res_id_a, res_id_b,
        "Same resid in different chains must NOT be merged into the same residue index"
    );

    // 验证内部查询与解构
    let key_a = residues.get(res_id_a).expect("Lookup residue in chain A");
    let key_b = residues.get(res_id_b).expect("Lookup residue in chain B");

    assert_eq!(key_a.chain_idx, chain_a);
    assert_eq!(key_b.chain_idx, chain_b);
    assert_eq!(key_a.res_seq, 100);
    assert_eq!(key_b.res_seq, 100);
    assert_eq!(key_a.res_name, "ALA");
    assert_eq!(key_b.res_name, "ALA");

    println!("✓ Different chains with same resid successfully kept distinct");
}

#[test]
fn verify_p1_09_insertion_codes_not_merged() {
    println!("=== P1-09: insertion codes (A vs B vs space) are kept distinct ===");

    let mut chains = ChainDictionary::new();
    let mut residues = ResidueDictionary::new();

    let chain = chains.intern("A");

    // 相同链、相同 resid (50)，但插入码分别为 ' ', 'A', 'B'
    let res_blank = residues.intern(chain, 50, ' ', "HIS");
    let res_icode_a = residues.intern(chain, 50, 'A', "HIS");
    let res_icode_b = residues.intern(chain, 50, 'B', "HIS");

    assert_ne!(
        res_blank, res_icode_a,
        "Blank insertion code and 'A' must not be merged"
    );
    assert_ne!(
        res_blank, res_icode_b,
        "Blank insertion code and 'B' must not be merged"
    );
    assert_ne!(
        res_icode_a, res_icode_b,
        "Insertion code 'A' and 'B' must not be merged"
    );

    let key_a = residues.get(res_icode_a).unwrap();
    let key_b = residues.get(res_icode_b).unwrap();
    assert_eq!(key_a.icode, 'A');
    assert_eq!(key_b.icode, 'B');

    println!("✓ Insertion codes A and B properly distinguished");
}

#[test]
fn verify_p1_09_stable_mapping_idempotence() {
    println!("=== P1-09: stable interning idempotence ===");

    let mut chains = ChainDictionary::new();
    let mut residues = ResidueDictionary::new();

    let ch1 = chains.intern("CHAIN1");
    let ch2 = chains.intern("CHAIN1");
    assert_eq!(
        ch1, ch2,
        "Interning the same chain name must return identical index"
    );

    let r1 = residues.intern(ch1, 42, ' ', "GLY");
    let r2 = residues.intern(ch1, 42, ' ', "GLY");
    assert_eq!(
        r1, r2,
        "Interning the exact same residue must return identical index"
    );

    // 前后空格自动 trim
    let r_trimmed = residues.intern(ch1, 42, ' ', " GLY ");
    assert_eq!(r1, r_trimmed, "Residue name whitespace must be normalized");

    println!("✓ Stable interning is strictly idempotent");
}

#[test]
fn verify_p1_09_boundary_and_negative_lookups() {
    println!("=== P1-09: boundary cases and negative indices ===");

    let residues = ResidueDictionary::new();
    let chains = ChainDictionary::new();

    assert_eq!(
        residues.get(-1),
        None,
        "Negative residue index must return None"
    );
    assert_eq!(
        residues.get(9999),
        None,
        "Out-of-range residue index must return None"
    );

    assert_eq!(
        chains.get(-1),
        None,
        "Negative chain index must return None"
    );
    assert_eq!(
        chains.get(120),
        None,
        "Out-of-range chain index must return None"
    );

    println!("✓ Boundary and invalid index queries handled safely");
}
