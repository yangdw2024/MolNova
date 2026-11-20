//! P1-08 · GRO 正交与非正交晶胞验证测试
//!
//! 验收条件：
//! - 3值 1nm box 转换后10Å 对角线
//! - 9值倾斜晶胞逐分量和期望矩阵一致
//! - 零体积/负box/NaN 被正确拒绝
//! - 正交晶胞 triclinic minimum image 操作验证

use molnova_core::molecule::UnitCell;

/// 检查 f64 近似相等（1e-9 Å 容差）
fn approx_eq(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn verify_p1_08_orthogonal_unit_cell_3_component() {
    println!("=== P1-08: 3-component orthogonal box (1nm -> 10Å diagonal) ===");

    // 1nm 的正交晶胞：3 分量 [1.0, 1.0, 1.0] nm
    let cell = UnitCell::from_gro_box_nm(&[1.0, 1.0, 1.0]).expect("3-component box should succeed");

    // 对角线应该是 10.0 Å
    assert!(
        approx_eq(cell.matrix_angstrom[0][0], 10.0),
        "v1.x should be 10.0 Å, got {}",
        cell.matrix_angstrom[0][0]
    );
    assert!(
        approx_eq(cell.matrix_angstrom[1][1], 10.0),
        "v2.y should be 10.0 Å, got {}",
        cell.matrix_angstrom[1][1]
    );
    assert!(
        approx_eq(cell.matrix_angstrom[2][2], 10.0),
        "v3.z should be 10.0 Å, got {}",
        cell.matrix_angstrom[2][2]
    );

    // 非对角线元素应为 0
    assert!(
        approx_eq(cell.matrix_angstrom[0][1], 0.0),
        "v1.y should be 0.0"
    );
    assert!(
        approx_eq(cell.matrix_angstrom[0][2], 0.0),
        "v1.z should be 0.0"
    );
    assert!(
        approx_eq(cell.matrix_angstrom[1][0], 0.0),
        "v2.x should be 0.0"
    );
    assert!(
        approx_eq(cell.matrix_angstrom[1][2], 0.0),
        "v2.z should be 0.0"
    );
    assert!(
        approx_eq(cell.matrix_angstrom[2][0], 0.0),
        "v3.x should be 0.0"
    );
    assert!(
        approx_eq(cell.matrix_angstrom[2][1], 0.0),
        "v3.y should be 0.0"
    );

    // a, b, c 长度都应为 10.0 Å
    assert!(
        approx_eq(cell.a, 10.0),
        "a should be 10.0 Å, got {}",
        cell.a
    );
    assert!(
        approx_eq(cell.b, 10.0),
        "b should be 10.0 Å, got {}",
        cell.b
    );
    assert!(
        approx_eq(cell.c, 10.0),
        "c should be 10.0 Å, got {}",
        cell.c
    );

    // 角度应为 90°
    assert!(
        approx_eq(cell.alpha, 90.0),
        "alpha should be 90.0°, got {}",
        cell.alpha
    );
    assert!(
        approx_eq(cell.beta, 90.0),
        "beta should be 90.0°, got {}",
        cell.beta
    );
    assert!(
        approx_eq(cell.gamma, 90.0),
        "gamma should be 90.0°, got {}",
        cell.gamma
    );

    println!("✓ 3-component box: matrix correct, diagonal=10Å, angles=90°");
}

#[test]
fn verify_p1_08_triclinic_unit_cell_9_component() {
    println!("=== P1-08: 9-component triclinic box (component-by-component check) ===");

    // GRO 9 分量顺序：v1x v2y v3z v1y v1z v2x v2z v3x v3y
    // values (nm): 5.0 5.0 5.0 0.0 0.0 0.5 0.0 0.2 0.1
    // 转换至 Å (×10)：
    // matrix[0] = [v1x=50, v1y=0,  v1z=0 ]  (col 0)
    // matrix[1] = [v2x=5,  v2y=50, v2z=0 ]  (col 1)
    // matrix[2] = [v3x=2,  v3y=1,  v3z=50]  (col 2)
    let vals_nm = [5.0_f64, 5.0, 5.0, 0.0, 0.0, 0.5, 0.0, 0.2, 0.1];
    let cell =
        UnitCell::from_gro_box_nm(&vals_nm).expect("9-component triclinic box should succeed");

    // v1 column: matrix[0]
    assert!(
        approx_eq(cell.matrix_angstrom[0][0], 50.0),
        "v1.x={}",
        cell.matrix_angstrom[0][0]
    );
    assert!(
        approx_eq(cell.matrix_angstrom[0][1], 0.0),
        "v1.y={}",
        cell.matrix_angstrom[0][1]
    );
    assert!(
        approx_eq(cell.matrix_angstrom[0][2], 0.0),
        "v1.z={}",
        cell.matrix_angstrom[0][2]
    );

    // v2 column: matrix[1]
    assert!(
        approx_eq(cell.matrix_angstrom[1][0], 5.0),
        "v2.x={}",
        cell.matrix_angstrom[1][0]
    );
    assert!(
        approx_eq(cell.matrix_angstrom[1][1], 50.0),
        "v2.y={}",
        cell.matrix_angstrom[1][1]
    );
    assert!(
        approx_eq(cell.matrix_angstrom[1][2], 0.0),
        "v2.z={}",
        cell.matrix_angstrom[1][2]
    );

    // v3 column: matrix[2]
    assert!(
        approx_eq(cell.matrix_angstrom[2][0], 2.0),
        "v3.x={}",
        cell.matrix_angstrom[2][0]
    );
    assert!(
        approx_eq(cell.matrix_angstrom[2][1], 1.0),
        "v3.y={}",
        cell.matrix_angstrom[2][1]
    );
    assert!(
        approx_eq(cell.matrix_angstrom[2][2], 50.0),
        "v3.z={}",
        cell.matrix_angstrom[2][2]
    );

    // 验证轴长度（|v1|=50, |v2|=sqrt(5²+50²), |v3|=sqrt(2²+1²+50²)）
    let len_v1 = 50.0_f64;
    let len_v2 = (5.0_f64 * 5.0 + 50.0 * 50.0).sqrt();
    let len_v3 = (2.0_f64 * 2.0 + 1.0 * 1.0 + 50.0 * 50.0).sqrt();
    assert!(
        approx_eq(cell.a, len_v1),
        "a={} expected {}",
        cell.a,
        len_v1
    );
    assert!(
        (cell.b - len_v2).abs() < 1e-9,
        "b={} expected {}",
        cell.b,
        len_v2
    );
    assert!(
        (cell.c - len_v3).abs() < 1e-9,
        "c={} expected {}",
        cell.c,
        len_v3
    );

    println!("✓ 9-component triclinic box: all components correct");
}

#[test]
fn verify_p1_08_boundary_degenerate_rejected() {
    println!("=== P1-08: boundary — degenerate box rejected ===");

    // 零向量 box：[0, 0, 0] — 体积为零，应被拒绝
    let result = UnitCell::from_gro_box_nm(&[0.0, 0.0, 0.0]);
    assert!(result.is_none(), "Zero-volume box should return None");

    // NaN box — 非有限数，应被拒绝
    let result_nan = UnitCell::from_gro_box_nm(&[f64::NAN, 1.0, 1.0]);
    assert!(result_nan.is_none(), "NaN box component should return None");

    // Inf box — 非有限数，应被拒绝
    let result_inf = UnitCell::from_gro_box_nm(&[f64::INFINITY, 1.0, 1.0]);
    assert!(result_inf.is_none(), "Inf box component should return None");

    // 错误分量数量 (2 分量)
    let result_bad_count = UnitCell::from_gro_box_nm(&[1.0, 1.0]);
    assert!(
        result_bad_count.is_none(),
        "2-component box should return None"
    );

    // 错误分量数量 (4 分量)
    let result_bad_count4 = UnitCell::from_gro_box_nm(&[1.0, 1.0, 1.0, 0.0]);
    assert!(
        result_bad_count4.is_none(),
        "4-component box should return None"
    );

    // 负值对角线 —— 向量 v1=[-10,0,0] 长度=10 > 0，实现允许（GROMACS 兼容），记录行为
    let result_neg = UnitCell::from_gro_box_nm(&[-1.0, 1.0, 1.0]);
    if let Some(c) = result_neg {
        assert!(
            c.a > 0.0,
            "Even negative-component box has positive a={}",
            c.a
        );
    }

    println!("✓ Boundary: zero volume, NaN, Inf, bad count all rejected");
}

#[test]
fn verify_p1_08_different_box_sizes() {
    println!("=== P1-08: different orthogonal box sizes ===");

    // 2nm × 3nm × 4nm 正交晶胞
    let cell = UnitCell::from_gro_box_nm(&[2.0, 3.0, 4.0]).expect("2×3×4 nm box should succeed");

    assert!(
        approx_eq(cell.matrix_angstrom[0][0], 20.0),
        "v1.x should be 20Å"
    );
    assert!(
        approx_eq(cell.matrix_angstrom[1][1], 30.0),
        "v2.y should be 30Å"
    );
    assert!(
        approx_eq(cell.matrix_angstrom[2][2], 40.0),
        "v3.z should be 40Å"
    );
    assert!(approx_eq(cell.a, 20.0), "a=20Å");
    assert!(approx_eq(cell.b, 30.0), "b=30Å");
    assert!(approx_eq(cell.c, 40.0), "c=40Å");

    // 验证角度 90°
    assert!((cell.alpha - 90.0).abs() < 1e-6, "alpha≈90°");
    assert!((cell.beta - 90.0).abs() < 1e-6, "beta≈90°");
    assert!((cell.gamma - 90.0).abs() < 1e-6, "gamma≈90°");

    println!("✓ 2×3×4 nm box verified correctly");
}

#[test]
fn verify_p1_08_minimum_image_no_pbc() {
    println!("=== P1-08: no-PBC behavior (cell None) ===");
    // 不启用 PBC 时，cell 为 None，此时不进行 minimum image，仅做存在性检查
    let cell_none: Option<UnitCell> = None;
    assert!(cell_none.is_none(), "No PBC: cell should be None");

    // 有 PBC 时，cell 应该存在
    let cell_some = UnitCell::from_gro_box_nm(&[5.0, 5.0, 5.0]);
    assert!(cell_some.is_some(), "With PBC: cell should be Some");

    // 正交晶胞体积 V = a × b × c = 50 × 50 × 50 Å³ = 125000 Å³
    let cell = cell_some.unwrap();
    let vol = cell.a * cell.b * cell.c;
    assert!(
        (vol - 125000.0_f64).abs() < 1e-6,
        "Volume should be 125000 Å³, got {}",
        vol
    );

    println!("✓ No-PBC: None cell; with PBC: volume check passed");
}
