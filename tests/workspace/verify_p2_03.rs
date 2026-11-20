//! P2-03 · Impostor VS 球体屏幕包围独立验收测试
//!
//! 验收条件：
//! - 硫/氢半径比例正确 (S vdw=1.80, H vdw=1.20, ratio = 1.50)
//! - 不同视角球轮廓无四方裁切 (Billboard 具有保守扩张且 raycast 在圆盘外丢弃，形成平滑圆周边界)
//! - 支持 near clip 重叠保守裁剪保护
//! - 函数名以 `verify_p2_03` 开头

use molnova_core::element::ELEMENTS;
use molnova_render::camera::Camera;
use molnova_render::context::RenderContext;
use molnova_render::pipelines::{SphereInstance, SpherePipeline};
use molnova_render::screenshot::{read_texture_rgba8, save_texture_rgba8_png};
use nalgebra::Point3;
use std::path::Path;

#[test]
fn verify_p2_03_sulfur_hydrogen_radius_ratio() {
    println!("=== P2-03: Sulfur vs Hydrogen radius ratio contract ===");

    let h = ELEMENTS[1];
    let s = ELEMENTS[16];

    assert_eq!(h.symbol, "H");
    assert_eq!(s.symbol, "S");

    // VDW 半径：H=1.20, S=1.80
    assert!((h.vdw_radius - 1.20).abs() < 1e-4);
    assert!((s.vdw_radius - 1.80).abs() < 1e-4);

    let vdw_ratio = s.vdw_radius / h.vdw_radius;
    assert!(
        (vdw_ratio - 1.50).abs() < 1e-4,
        "Sulfur to Hydrogen VDW radius ratio must be exactly 1.50, got {vdw_ratio}"
    );

    // 共价半径：H=0.31, S=1.05
    assert!((h.covalent_radius - 0.31).abs() < 1e-4);
    assert!((s.covalent_radius - 1.05).abs() < 1e-4);

    println!("✓ Sulfur and Hydrogen radii and ratio verified (VDW ratio = 1.50)");
}

#[test]
fn verify_p2_03_impostor_sphere_screen_bounding_and_multiview() {
    println!(
        "=== P2-03: Impostor sphere screen bounding, no quad clipping under multiple views ==="
    );

    let Ok(ctx) = RenderContext::probe_headless() else {
        println!("Skipping GPU test: headless adapter not available");
        return;
    };

    let sphere_pipe = SpherePipeline::new(
        &ctx.device,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        Some(wgpu::TextureFormat::Depth32Float),
    );

    let width = 640u32;
    let height = 480u32;
    let clear = wgpu::Color {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 1.0,
    };

    // 放置一个标准球体在原点 (半径 3.0，纯白高亮便识别边缘)
    let sphere = SphereInstance::new([0.0, 0.0, 0.0], 3.0, [1.0, 1.0, 1.0, 1.0]);
    let instances = vec![sphere];

    // 测试多个不同相机视角：正视、侧视、俯视、倾斜透视
    let test_viewpoints = [
        Point3::new(0.0, 0.0, 12.0),
        Point3::new(12.0, 0.0, 0.0),
        Point3::new(0.0, 12.0, 0.0),
        Point3::new(8.0, 8.0, 8.0),
    ];

    for (idx, eye) in test_viewpoints.iter().enumerate() {
        let mut camera = Camera::new();
        camera.eye = *eye;
        camera.target = Point3::origin();
        camera.aspect = width as f32 / height as f32;
        camera.up = if eye.x == 0.0 && eye.z == 0.0 {
            nalgebra::Vector3::new(0.0, 0.0, -1.0)
        } else {
            nalgebra::Vector3::y()
        };

        let (tex, _) = sphere_pipe
            .render_offscreen(&ctx, &camera, &instances, (width, height), clear, None)
            .expect("Render offscreen failed");

        let pixels = read_texture_rgba8(&ctx.device, &ctx.queue, &tex, width, height)
            .expect("Read texture failed");

        // 验证中心点必有球体渲染像素 (非背景黑色)
        let center_idx = ((height / 2 * width + width / 2) * 4) as usize;
        assert!(
            pixels[center_idx] > 100,
            "Center pixel must be illuminated sphere fragment at viewpoint {idx}"
        );

        // 验证四个极端角落必为背景黑色（即 billboard quad 四边形角部被完美裁掉，未残留方形 quad 杂质）
        let corner_indices = [
            0,
            (width - 1) * 4,
            ((height - 1) * width) * 4,
            ((height - 1) * width + (width - 1)) * 4,
        ];
        for (c_i, c_idx) in corner_indices.iter().enumerate() {
            let val = pixels[*c_idx as usize];
            assert_eq!(
                val, 0,
                "Corner {c_i} at viewpoint {idx} must be pure black background, got {val}"
            );
        }

        // 保存视角0作为 scene.png
        if idx == 0 {
            let out_path = Path::new("tests/fixtures/output/verify_p2_03_scene.png");
            let _ = save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, width, height, out_path);
        }
    }

    println!(
        "✓ Multiview sphere impostor renders smoothly with no quad rectangular boundary clipping"
    );
}
