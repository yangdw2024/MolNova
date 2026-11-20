//! P1-10 · 测量数学基元独立验证测试
//!
//! 验收条件：
//! - 90°/180°/负二面角数值与独立 golden 一致
//! - 重复点结果为 Degenerate，非 NaN
//! - 正交与非正交 PBC 的 minimum image 和非 PBC 正确分离
//! - 新增 Rust 测试，函数名以 `verify_p1_10` 开头

use molnova_core::atom::PositionAngstrom;
use molnova_core::measurement::{
    MeasureError, angle_checked, dihedral, dihedral_checked, distance_checked,
};
use molnova_core::molecule::UnitCell;

const EPS: f64 = 1e-9;

fn approx_eq(a: f64, b: f64) -> bool {
    (a - b).abs() < EPS
}

#[test]
fn verify_p1_10_golden_angles_and_dihedrals() {
    println!("=== P1-10: 90°/180°/negative dihedral angles against golden reference ===");

    // 1. 直角 90° 几何
    let a = [1.0, 0.0, 0.0];
    let b = [0.0, 0.0, 0.0];
    let c = [0.0, 1.0, 0.0];
    let ang90 = angle_checked(a, b, c, None).expect("90 degree angle");
    assert!(
        approx_eq(ang90, 90.0),
        "Expected 90.0 degrees, got {}",
        ang90
    );

    // 2. 直线 180° 几何
    let d_180 = [-1.0, 0.0, 0.0];
    let ang180 = angle_checked(a, b, d_180, None).expect("180 degree angle");
    assert!(
        approx_eq(ang180, 180.0),
        "Expected 180.0 degrees, got {}",
        ang180
    );

    // 3. 正二面角 +90° 与 负二面角 -90°
    let p1 = PositionAngstrom([1.0, 0.0, 0.0]);
    let p2 = PositionAngstrom([0.0, 0.0, 0.0]);
    let p3 = PositionAngstrom([0.0, 1.0, 0.0]);
    let p4_pos = PositionAngstrom([0.0, 1.0, 1.0]);
    let p4_neg = PositionAngstrom([0.0, 1.0, -1.0]);

    let dih_pos = dihedral(&p1, &p2, &p3, &p4_pos).expect("+90 dihedral");
    let dih_neg = dihedral(&p1, &p2, &p3, &p4_neg).expect("-90 dihedral");

    assert!(
        approx_eq(dih_pos, 90.0),
        "Expected +90.0 degrees, got {}",
        dih_pos
    );
    assert!(
        approx_eq(dih_neg, -90.0),
        "Expected -90.0 degrees, got {}",
        dih_neg
    );

    // 4. 反式构象 180° 二面角
    let p4_trans = PositionAngstrom([-1.0, 1.0, 0.0]);
    let dih_trans = dihedral(&p1, &p2, &p3, &p4_trans).expect("180 dihedral");
    assert!(
        approx_eq(dih_trans.abs(), 180.0),
        "Expected 180.0 degrees, got {}",
        dih_trans
    );

    println!("✓ 90°, 180°, +90°, -90° dihedral values strictly match golden values");
}

#[test]
fn verify_p1_10_degenerate_repeated_and_collinear_points() {
    println!("=== P1-10: duplicate and collinear points return Degenerate (no NaN/0) ===");

    let origin = [0.0, 0.0, 0.0];
    let p_x = [1.0, 0.0, 0.0];
    let p_y = [0.0, 1.0, 0.0];

    // 重复顶点在角度计算中退化
    let err_dup_angle = angle_checked(origin, origin, p_x, None);
    assert!(
        matches!(err_dup_angle, Err(MeasureError::Degenerate(_))),
        "Duplicate points in angle must yield MeasureError::Degenerate, got {:?}",
        err_dup_angle
    );

    // 重复点在二面角计算中退化
    let err_dup_dih = dihedral_checked(origin, origin, p_x, p_y, None);
    assert!(
        matches!(err_dup_dih, Err(MeasureError::Degenerate(_))),
        "Duplicate points in dihedral must yield MeasureError::Degenerate, got {:?}",
        err_dup_dih
    );

    // 共线三点在二面角法向量计算中退化
    let p_col = [0.0, 2.0, 0.0];
    let err_collinear = dihedral_checked(p_x, origin, p_y, p_col, None);
    assert!(
        matches!(err_collinear, Err(MeasureError::Degenerate(_))),
        "Collinear points in dihedral must yield MeasureError::Degenerate, got {:?}",
        err_collinear
    );

    // 重复点在距离中退化验证（距离返回 0.0，且有限数）
    let dist_zero = distance_checked(origin, origin, None).expect("Self distance is 0");
    assert_eq!(dist_zero, 0.0);
    assert!(dist_zero.is_finite(), "Distance must be finite");

    println!("✓ Duplicate and collinear geometries yield MeasureError::Degenerate");
}

#[test]
fn verify_p1_10_pbc_minimum_image_separation() {
    println!("=== P1-10: PBC minimum image vs non-PBC separation ===");

    // 晶胞：边长 10.0 Å
    let cell =
        UnitCell::from_pdb_cryst1(10.0, 10.0, 10.0, 90.0, 90.0, 90.0).expect("Orthogonal cell");

    // 两点跨越边界：[1.0, 0.0, 0.0] 与 [9.0, 0.0, 0.0]
    let p_a = [1.0, 0.0, 0.0];
    let p_b = [9.0, 0.0, 0.0];

    // 无 PBC：距离为 |9 - 1| = 8.0 Å
    let dist_no_pbc = distance_checked(p_a, p_b, None).expect("No PBC distance");
    assert!(
        approx_eq(dist_no_pbc, 8.0),
        "Without PBC expected 8.0 Å, got {}",
        dist_no_pbc
    );

    // 启用 PBC：最小镜像距离为 10.0 - 8.0 = 2.0 Å
    let dist_with_pbc = distance_checked(p_a, p_b, Some(&cell)).expect("With PBC distance");
    assert!(
        approx_eq(dist_with_pbc, 2.0),
        "With PBC minimum image expected 2.0 Å, got {}",
        dist_with_pbc
    );

    println!("✓ Minimum image convention properly applied under PBC");
}
