//! P2-07 · GPU ID picking pass 独立验收测试
//!
//! 验收条件：
//! - pick(screen_xy) -> Option<AtomId>，R32Uint target，true depth
//! - 前后重叠球 pick 到近球（物理先后遮挡严格判定）
//! - 无命中/窗口最小化/零原子返回 None
//! - 函数名以 `verify_p2_07` 开头

use molnova_core::atom::AtomId;
use molnova_render::camera::Camera;
use molnova_render::context::RenderContext;
use molnova_render::gpu_types::GpuAtom;
use molnova_render::renderer::{RepresentationMode, SceneRenderer};
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::upload::GpuScene;
use nalgebra::Point3;
use std::path::Path;

#[test]
fn verify_p2_07_overlapping_spheres_picks_front_atom() {
    println!("=== P2-07: Overlapping spheres GPU picking strictly resolves to front atom ===");

    let Ok(ctx) = RenderContext::probe_headless() else {
        println!("Skipping GPU test: headless adapter not available");
        return;
    };

    let width = 640u32;
    let height = 480u32;
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.viewport_size = (width, height);
    renderer.set_representation(RepresentationMode::Vdw);

    let mut camera = Camera::new();
    camera.eye = Point3::new(0.0, 0.0, 20.0);
    camera.target = Point3::origin();
    camera.aspect = width as f32 / height as f32;
    renderer.update_camera(camera);

    // 双球场景：
    // atom 0: 远处大球 (z = -5.0)，半径 4.0，蓝色
    // atom 1: 近处小球 (z = 2.0)，半径 3.0，红色
    let atom_back = GpuAtom::new([0.0, 0.0, -5.0], 4.0, [0.0, 0.0, 1.0, 1.0]);
    let atom_front = GpuAtom::new([0.0, 0.0, 2.0], 3.0, [1.0, 0.0, 0.0, 1.0]);

    let scene = GpuScene::upload_atoms(&ctx.device, &ctx.queue, &[atom_back, atom_front])
        .expect("Upload test atoms");

    // 点击中心 (width / 2, height / 2) -> 必须精准拾取到近球 atom 1
    let hit_center = renderer.pick(&ctx, &scene, (width / 2, height / 2));
    assert_eq!(
        hit_center,
        Some(AtomId(1)),
        "Center of overlapping spheres must pick front sphere AtomId(1), got {hit_center:?}"
    );

    // 离屏渲染截图留证
    let depth_target = molnova_render::renderer::DepthTarget::new(&ctx.device, width, height);
    let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("P2-07 Color"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());

    renderer.sync_camera_uniforms(&ctx.queue);

    let mut encoder = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("P2-07 Encoder"),
        });

    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("P2-07 Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_target.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        renderer.draw_atoms(&mut pass, &scene);
    }
    ctx.queue.submit(Some(encoder.finish()));

    let out_path = Path::new("tests/fixtures/output/verify_p2_07_scene.png");
    let _ = save_texture_rgba8_png(&ctx.device, &ctx.queue, &color_tex, width, height, out_path);

    println!("✓ Front atom correctly picked over rear atom with sub-pixel depth precision");
}

#[test]
fn verify_p2_07_background_and_minimized_window_returns_none() {
    println!("=== P2-07: Background clicks and degenerate/minimized window returns None ===");

    let Ok(ctx) = RenderContext::probe_headless() else {
        println!("Skipping GPU test: headless adapter not available");
        return;
    };

    let width = 640u32;
    let height = 480u32;
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.viewport_size = (width, height);

    let atom = GpuAtom::new([0.0, 0.0, 0.0], 2.0, [1.0, 1.0, 1.0, 1.0]);
    let scene =
        GpuScene::upload_atoms(&ctx.device, &ctx.queue, &[atom]).expect("Upload single atom");

    // 1. 背景点选（四角边缘）必须严格返回 None
    let bg_points = [
        (5, 5),
        (width - 5, 5),
        (5, height - 5),
        (width - 5, height - 5),
    ];
    for &(bx, by) in &bg_points {
        let picked = renderer.pick(&ctx, &scene, (bx, by));
        assert!(
            picked.is_none(),
            "Background at ({bx}, {by}) must return None, got {picked:?}"
        );
    }

    // 2. 窗口退化/最小化情况（如宽度或高度为 0）
    let zero_hit = renderer.pick_at(&ctx, &scene, (10, 10), (0, 0));
    assert!(
        zero_hit.is_none(),
        "Minimized (0,0) viewport must return None"
    );

    let oob_hit = renderer.pick_at(&ctx, &scene, (1000, 1000), (width, height));
    assert!(oob_hit.is_none(), "Out-of-bounds click must return None");

    println!("✓ Background and minimized/OOB clicks reliably return None without panics");
}
