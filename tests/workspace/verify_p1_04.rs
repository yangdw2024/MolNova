//! Hybrid36 Decoding and Encoding Boundary Verification Test (P1-04)
//!
//! 满足 P1-04 规范契约：
//! - `verify_p1_04` 独立验收测试
//! - 验证 `decode_hybrid36` 十进制边界 (`99999`) 与 Hybrid36 进位 (`A0000` = `100000`)
//! - 验证非法/越界字符返回 `Err(ParseError)` 绝不 panic
//! - 验证 `tests/fixtures/pdb/hybrid36.pdb` 真实加载

use molnova_io::hybrid36::decode_hybrid36;
use molnova_io::load::load_file;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p1_04_hybrid36_decode_and_boundaries() {
    println!("=== Starting P1-04 Hybrid36 Verification ===");
    let root = get_project_root();

    // 1. 正例与边界
    assert_eq!(decode_hybrid36(5, "    1").unwrap(), 1);
    assert_eq!(decode_hybrid36(5, "99999").unwrap(), 99_999);
    assert_eq!(decode_hybrid36(5, "A0000").unwrap(), 100_000);
    assert_eq!(decode_hybrid36(5, "A0001").unwrap(), 100_001);

    // 2. 反例：非法字符与空串
    assert!(decode_hybrid36(5, "?????").is_err());
    assert!(decode_hybrid36(5, "").is_err());

    // 3. hybrid36.pdb 真实加载
    let pdb_path = root
        .join("tests")
        .join("fixtures")
        .join("pdb")
        .join("hybrid36.pdb");
    let mol = load_file(&pdb_path).expect("Load hybrid36.pdb must succeed");
    assert_eq!(mol.atom_count(), 2);

    println!("=== All P1-04 Hybrid36 assertions passed! ===");
}
