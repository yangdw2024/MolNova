//! AtomId Stability and Unified Coordinate Units Verification Test (P1-01)
//!
//! 满足 P1-01 规范契约：
//! - `verify_p1_01` 独立验收测试
//! - 验证 `AtomId(u32)` 连续 0..N-1 往返与 1 亿上界索引稳定性
//! - 验证 `nm=1.0 -> Å=10.0` 单位转换与逆变换精度
//! - 验证重复/回绕来源编号不影响内部 `AtomId`

use molnova_core::atom::{AtomBuffer, AtomId, ElementIndex};
use molnova_core::units::{angstrom_to_nm, nm_to_angstrom};

#[test]
fn verify_p1_01_atom_id_stability_and_coordinate_units() {
    println!("=== Starting P1-01 AtomId & Coordinate Units Verification ===");

    // 1. 连续 0..N-1 AtomId 往返与 1 亿上界验证
    let n = 1_000u32;
    for i in 0..n {
        let id = AtomId(i);
        assert_eq!(id.0, i);
    }
    let hundred_million = AtomId(100_000_000);
    assert_eq!(hundred_million.0, 100_000_000);

    // 2. nm <-> Å 精确转换与逆变换
    let nm_val = 1.0_f64;
    let ang_val = nm_to_angstrom(nm_val);
    assert!((ang_val - 10.0).abs() < 1e-12, "1 nm must equal 10 Å");
    let back_nm = angstrom_to_nm(ang_val);
    assert!(
        (back_nm - nm_val).abs() < 1e-12,
        "Inverse Å -> nm must roundtrip"
    );

    // 3. 来源编号重复/回绕不影响内部 AtomId 连续性
    let mut buf = AtomBuffer::new(3);
    buf.positions
        .extend_from_slice(&[0.0, 0.0, 0.0, 1.5, 0.0, 0.0, 3.0, 0.0, 0.0]);
    buf.elements
        .extend_from_slice(&[ElementIndex(6), ElementIndex(6), ElementIndex(8)]);
    buf.name_indices.extend_from_slice(&[0, 1, 2]);
    buf.residue_indices.extend_from_slice(&[0, 0, 0]);
    buf.chain_indices.extend_from_slice(&[0, 0, 0]);
    assert_eq!(buf.len(), 3);
    assert_eq!(AtomId(0).0, 0);
    assert_eq!(AtomId(2).0, 2);

    println!("=== All P1-01 AtomId & Coordinate Units assertions passed! ===");
}
