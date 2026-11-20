//! P2-02 · 相机 orbit/pan/zoom 数学独立验收测试
//!
//! 验收条件：
//! - Camera::orbit(delta), pan(delta), zoom_factor(k), fit_aabb()
//! - near/far 自动适配
//! - 0 个原子 fit 返回安全默认相机
//! - 旋转 360° 回到几何等价姿态
//! - 函数名以 `verify_p2_02` 开头

use molnova_render::camera::{Camera, PresetView};
use nalgebra::Point3;

#[test]
fn verify_p2_02_zero_atoms_fit_safe_default() {
    println!("=== P2-02: 0 atoms fit returns safe default camera ===");

    let mut cam = Camera::new();
    // 故意打乱相机状态
    cam.orbit(1.2, 0.4);
    cam.pan(50.0, -25.0);
    cam.zoom_factor(0.5);

    // 0 个原子进行 fit_aabb 调用
    cam.fit_aabb([0.0, 0.0, 0.0], [0.0, 0.0, 0.0], 0);

    let default_cam = Camera::new();
    assert_eq!(
        cam.eye, default_cam.eye,
        "Eye must reset to safe default on 0 atoms"
    );
    assert_eq!(
        cam.target, default_cam.target,
        "Target must reset to safe default on 0 atoms"
    );
    assert_eq!(
        cam.up, default_cam.up,
        "Up must reset to safe default on 0 atoms"
    );
    assert_eq!(cam.fov_y, default_cam.fov_y);
    assert_eq!(cam.near, default_cam.near);
    assert_eq!(cam.far, default_cam.far);

    println!("✓ 0 atoms fit safely resets to default camera");
}

#[test]
fn verify_p2_02_orbit_360_degrees_geometric_equivalence() {
    println!("=== P2-02: 360 degree rotation returns to geometrically equivalent pose ===");

    let mut cam = Camera::new();
    let initial_eye = cam.eye;
    let initial_target = cam.target;

    // 水平偏航完整旋转 360 度 (2 * PI)
    let full_circle = std::f32::consts::TAU;
    cam.orbit(full_circle, 0.0);

    let dist_diff = (cam.eye - initial_eye).norm();
    assert!(
        dist_diff < 1e-4,
        "Eye after 360 deg orbit must be equivalent within 1e-4, diff was {dist_diff}"
    );
    assert_eq!(cam.target, initial_target, "Target must remain unchanged");

    // 分步 4 次 90 度旋转回到原点
    for _ in 0..4 {
        cam.orbit(std::f32::consts::FRAC_PI_2, 0.0);
    }
    let step_diff = (cam.eye - initial_eye).norm();
    assert!(
        step_diff < 1e-3,
        "Eye after 4x90 deg orbit must return to start, diff was {step_diff}"
    );

    println!("✓ 360 degree rotation returns to geometrically equivalent pose (diff < 1e-4)");
}

#[test]
fn verify_p2_02_pan_zoom_factor_and_preset_views() {
    println!("=== P2-02: pan, zoom_factor, and preset views contracts ===");

    let mut cam = Camera::new();

    // 1. pan 测试
    let start_eye = cam.eye;
    let start_target = cam.target;
    cam.pan(5.0, 10.0);
    assert_eq!(
        cam.eye - start_eye,
        cam.target - start_target,
        "Pan must displace eye and target by identical amount"
    );

    // 2. zoom_factor 测试
    let dist_before = (cam.eye - cam.target).norm();
    cam.zoom_factor(2.0); // 放大 2 倍 -> 距离减半
    let dist_after = (cam.eye - cam.target).norm();
    assert!(
        (dist_after - dist_before / 2.0).abs() < 1e-3,
        "zoom_factor(2.0) must halve distance to target"
    );

    // 3. Preset views 测试
    let center = Point3::new(10.0, 20.0, 30.0);
    let dist = 50.0;

    cam.set_preset_view(PresetView::Front, center, dist);
    assert_eq!(cam.target, center);
    assert!((cam.eye.z - (center.z + dist)).abs() < 1e-4);
    assert!(cam.near > 0.0 && cam.far > cam.near);

    cam.set_preset_view(PresetView::Side, center, dist);
    assert_eq!(cam.target, center);
    assert!((cam.eye.x - (center.x + dist)).abs() < 1e-4);

    cam.set_preset_view(PresetView::Top, center, dist);
    assert_eq!(cam.target, center);
    assert!((cam.eye.y - (center.y + dist)).abs() < 1e-4);

    // 4. near/far 自动适配包围盒
    cam.fit_aabb([-10.0, -10.0, -10.0], [10.0, 10.0, 10.0], 100);
    assert!(cam.near >= 0.1, "Near clip must be positive and safe");
    assert!(
        cam.far > cam.near * 2.0,
        "Far clip must comfortably enclose bounds"
    );

    println!("✓ pan, zoom_factor, presets, and near/far bounds adaptation verified");
}
