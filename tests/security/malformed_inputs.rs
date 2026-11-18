//! Security & Fuzz Defensive Tests for MolNova (F8-01)
//!
//! 验证所有解析器与存储层在面对畸形、超长、越界、溢出、非有限数值及恶意构造的数据时，
//! 严禁 Panic，必须安全拒绝并返回结构化错误。

use molnova_compat::cube::parse_cube;
use molnova_compat::dx::parse_dx;
use molnova_compat::mol_sdf::parse_mol_sdf;
use molnova_compat::mrc::parse_mrc;
use molnova_compat::selection_dsl::parse_selection_expr;
use molnova_compat::xyz::parse_xyz;
use molnova_core::storage::format::{MnovError, validate_crc};

#[test]
fn test_security_ultra_long_lines_xyz() {
    // 构造超长单行 (100,000 字符)
    let attack_line =
        "1\nUltra long comment ".to_string() + &"A".repeat(100_000) + "\nC 0.0 0.0 0.0\n";
    let res = parse_xyz(&attack_line);
    // 必须安全解析或拒绝，严禁 panic
    assert!(res.is_ok() || res.is_err());
}

#[test]
fn test_security_non_finite_coordinates_xyz() {
    let nan_xyz = "2\nTitle with NaN\nC NaN Inf -Inf\nO 1.0 2.0 3.0\n";
    let res = parse_xyz(nan_xyz);
    // 必须安全解析或结构化拒绝，严禁 panic
    assert!(res.is_ok() || res.is_err());
}

#[test]
fn test_security_giant_volume_dimensions() {
    // 恶意构造的超大 CUBE 网格 (避免 OOM 攻击)
    let giant_cube = r#"Giant Denial of Service Cube
Comment
    0   0.0 0.0 0.0
 100000 1.0 0.0 0.0
 100000 0.0 1.0 0.0
 100000 0.0 0.0 1.0
"#;
    let res = parse_cube(giant_cube);
    assert!(res.is_err(), "Must reject >64M voxels");

    // 恶意构造的超大 OpenDX 网格
    let giant_dx = r#"object 1 class gridpositions counts 5000 5000 5000
origin 0 0 0
delta 1 0 0
delta 0 1 0
delta 0 0 1
object 2 class gridconnections counts 5000 5000 5000
object 3 class array type float rank 0 items 125000000000 data follows
"#;
    let dx_res = parse_dx(giant_dx);
    assert!(dx_res.is_err(), "Must reject >64M voxels");

    // 恶意构造的超大 MRC 头
    let mut bad_mrc = vec![0u8; 1024];
    bad_mrc[0..4].copy_from_slice(&50000i32.to_le_bytes());
    bad_mrc[4..8].copy_from_slice(&50000i32.to_le_bytes());
    bad_mrc[8..12].copy_from_slice(&50000i32.to_le_bytes());
    bad_mrc[12..16].copy_from_slice(&2i32.to_le_bytes());
    let mrc_res = parse_mrc(&bad_mrc);
    assert!(mrc_res.is_err(), "Must reject huge MRC");
}

#[test]
fn test_security_self_loop_bonds_and_oob_bonds() {
    // MOL 文件中的自环键与越界原子索引
    let bad_mol = r#"Bad Bonds Mol
  MolNova
Invalid Bond Indices Test
  2  2  0  0  0  0  0  0  0  0999 V2000
    0.0000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
    1.5000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
  1  1  1  0
  1 99  1  0
M  END
$$$$
"#;
    let res = parse_mol_sdf(bad_mol);
    if let Ok(records) = res {
        for mol in records {
            for i in 0..mol.bonds.len() {
                let a1 = mol.bonds.atom_a[i];
                let a2 = mol.bonds.atom_b[i];
                assert_ne!(a1, a2, "Self-loop bond must not exist");
                assert!((a1.0 as usize) < mol.atoms.len(), "Bond a1 out of bounds");
                assert!((a2.0 as usize) < mol.atoms.len(), "Bond a2 out of bounds");
            }
        }
    }
}

#[test]
fn test_security_deep_selection_dsl_recursion() {
    // 构造 64 层深度嵌套括号表达式，攻击语法树调用栈
    let mut deep_expr = "name C".to_string();
    for _ in 0..64 {
        deep_expr = format!("({})", deep_expr);
    }

    let parsed = parse_selection_expr(&deep_expr);
    // 深度防御：必须安全拦截，返回错误，严禁 stack overflow crash
    assert!(
        parsed.is_err(),
        "Must reject recursion depth > 32 to prevent stack overflow"
    );
}

#[test]
fn test_security_corrupted_crc_storage() {
    let dummy_payload = b"Hello MolNova Storage Protocol";
    let wrong_crc = 0xDEADBEEF;
    let res = validate_crc(dummy_payload, wrong_crc);
    assert!(matches!(res, Err(MnovError::CrcMismatch { .. })));
}
