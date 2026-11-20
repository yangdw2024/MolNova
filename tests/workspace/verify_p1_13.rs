//! P1-13 · 原始来源与精确侧车数据验证测试
//!
//! 验收条件：
//! - 两个不同来源序号映射同一 global atom id 情况被诊断
//! - 从 cold payload 恢复坐标误差在格式解析范围内（f64 完全零误差/机器精度一致）
//! - source_sha256 与 5 字节原始 serial 完整保留与恢复
//! - 新增 Rust 测试，函数名以 `verify_p1_13` 开头

use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};
use molnova_core::molecule::Molecule;
use molnova_core::storage::reader::read_mnov_v1;
use molnova_core::storage::source::{build_raw_serial_multimap, count_duplicate_labels};
use molnova_core::storage::writer::write_mnov_v1;
use std::env::temp_dir;
use std::time::{SystemTime, UNIX_EPOCH};

#[test]
fn verify_p1_13_duplicate_source_serials_diagnosed() {
    println!("=== P1-13: duplicate source serials diagnosed into multimap ===");

    // 来源序号标签数组：包含重复的 "    1" 以及唯一的 "    2", "    3"
    let raw_serials = vec![
        *b"    1", // Atom 0
        *b"    2", // Atom 1
        *b"    1", // Atom 2 (与 Atom 0 重复标签 "1")
        *b"    3", // Atom 3
    ];

    let multimap = build_raw_serial_multimap(&raw_serials);
    let dup_count = count_duplicate_labels(&multimap);

    assert_eq!(
        dup_count, 1,
        "There must be exactly 1 duplicate serial label diagnosed"
    );
    let candidates = multimap.get("1").expect("Label '1' must exist in multimap");
    assert_eq!(
        candidates.len(),
        2,
        "Label '1' must map to 2 distinct atom IDs"
    );
    assert_eq!(candidates[0].0, 0);
    assert_eq!(candidates[1].0, 2);

    println!(
        "✓ Multiple atoms with identical source serial correctly diagnosed without dropping atoms"
    );
}

#[test]
fn verify_p1_13_cold_payload_f64_precision_recovery() {
    println!("=== P1-13: cold payload f64 precision preserved and recovered exactly ===");

    let mut mol = Molecule::default();
    let mut atoms = AtomBuffer::new(3);

    // 精确的 f64 坐标，包含小数精度
    let p0 = [12.345678901234, -45.678901234567, 89.012345678901];
    let p1 = [0.123456789, 0.987654321, -1.234567890];
    let p2 = [100.0, 200.0, 300.0];

    atoms
        .push(PositionAngstrom(p0), ElementIndex(6), 0, 0, 0)
        .unwrap();
    atoms
        .push(PositionAngstrom(p1), ElementIndex(7), 0, 0, 0)
        .unwrap();
    atoms
        .push(PositionAngstrom(p2), ElementIndex(8), 0, 0, 0)
        .unwrap();
    mol.atoms = atoms;

    mol.source_sha256 =
        Some("a1b2c3d4e5f67890123456789abcdef0123456789abcdef0123456789abcdef0".to_string());
    mol.source_serials = vec![*b"    1", *b"    2", *b"    3"];

    let now_nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let mnov_path = temp_dir().join(format!("molnova_p1_13_precision_{now_nanos}.mnov"));

    write_mnov_v1(&mol, &mnov_path).expect("write .mnov v1");

    let restored = read_mnov_v1(&mnov_path).expect("read .mnov v1");

    assert_eq!(restored.atoms.len(), 3);
    for i in 0..3 {
        let p_orig = i * 3;
        assert_eq!(
            mol.atoms.positions[p_orig], restored.atoms.positions[p_orig],
            "X coordinate exact f64 match at atom {i}"
        );
        assert_eq!(
            mol.atoms.positions[p_orig + 1],
            restored.atoms.positions[p_orig + 1],
            "Y coordinate exact f64 match at atom {i}"
        );
        assert_eq!(
            mol.atoms.positions[p_orig + 2],
            restored.atoms.positions[p_orig + 2],
            "Z coordinate exact f64 match at atom {i}"
        );
    }

    assert_eq!(restored.source_sha256, mol.source_sha256);
    assert_eq!(restored.source_serials, mol.source_serials);

    let _ = std::fs::remove_file(&mnov_path);

    println!("✓ Cold payload accurately preserved full f64 precision and provenance data");
}
