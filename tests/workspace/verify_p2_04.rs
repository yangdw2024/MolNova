//! P2-04 · Impostor FS 光照与深度独立验收测试
//!
//! 验收条件：
//! - fs_main: ray-sphere intersection; closest positive t; @builtin(frag_depth) in [0,1]
//! - 视觉上没有 billboard 方形边框（边缘平滑，discard 逻辑严格）
//! - 前后球遮挡顺序和 picking 一致（深度测试严格遵循物理先后顺序）
//! - 函数名以 `verify_p2_04` 开头

use molnova_core::atom::AtomId;
use molnova_render::camera::Camera;
use molnova_render::context::RenderContext;
use molnova_render::gpu_types::GpuAtom;
use molnova_render::pipelines::{SphereInstance, SpherePipeline};
use molnova_render::renderer::{DepthTarget, RepresentationMode, SceneRenderer};
use molnova_render::screenshot::{read_texture_rgba8, save_texture_rgba8_png};
use molnova_render::upload::GpuScene;
use nalgebra::Point3;
use std::path::Path;

#[test]
fn verify_p2_04_fs_lighting_and_no_square_billboard_edges() {
    println!("=== P2-04: Impostor FS Lighting and smooth circular edge (no billboard border) ===");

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

    let mut camera = Camera::new();
    camera.eye = Point3::new(0.0, 0.0, 15.0);
    camera.target = Point3::origin();
    camera.aspect = width as f32 / height as f32;

    // 单个居中纯红球，半径 4.0
    let sphere = SphereInstance::new([0.0, 0.0, 0.0], 4.0, [1.0, 0.0, 0.0, 1.0]);
    let (tex, _) = sphere_pipe
        .render_offscreen(&ctx, &camera, &[sphere], (width, height), clear, None)
        .expect("render offscreen failed");

    let pixels = read_texture_rgba8(&ctx.device, &ctx.queue, &tex, width, height)
        .expect("read pixels failed");

    // 1. 验证光照梯度：球心附近有高光与漫反射，向边缘衰减
    let center_idx = ((height / 2 * width + width / 2) * 4) as usize;
    let center_r = pixels[center_idx];
    assert!(
        center_r > 150,
        "Sphere center must have strong diffuse/specular lighting, got {center_r}"
    );

    // 2. 验证 billboard 四角没有方形残留（所有 4 个角落必须为背景黑色）
    let corners = [
        0,
        (width - 1) * 4,
        ((height - 1) * width) * 4,
        ((height - 1) * width + (width - 1)) * 4,
    ];
    for (i, &idx) in corners.iter().enumerate() {
        assert_eq!(
            pixels[idx as usize], 0,
            "Billboard corner {i} must be black background (no quad leak)"
        );
    }

    // 保存 scene.png
    let out_path = Path::new("tests/fixtures/output/verify_p2_04_scene.png");
    let _ = save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, width, height, out_path);

    println!("✓ Impostor FS renders lit sphere without square billboard artifacts");
}

#[test]
fn verify_p2_04_depth_occlusion_and_picking_consistency() {
    println!("=== P2-04: Depth occlusion matches GPU picking consistency ===");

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

    // 构造双球场景：
    // atom 0 (后球)：位于远处 (z = -4.0)，半径 4.0，蓝色
    // atom 1 (前球)：位于近处 (z = 2.0)，半径 3.0，红色
    let atom_back = GpuAtom::new([0.0, 0.0, -4.0], 4.0, [0.0, 0.0, 1.0, 1.0]);
    let atom_front = GpuAtom::new([0.0, 0.0, 2.0], 3.0, [1.0, 0.0, 0.0, 1.0]);

    // 故意以先画后球再画前球上传
    let scene = GpuScene::upload_atoms(&ctx.device, &ctx.queue, &[atom_back, atom_front])
        .expect("Upload test atoms");

    // 1. 离屏渲染验证遮挡关系
    let depth_target = DepthTarget::new(&ctx.device, width, height);
    let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Test Render Color"),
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
            label: Some("Test Render Encoder"),
        });

    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Test Render Pass"),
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

    let pixels = read_texture_rgba8(&ctx.device, &ctx.queue, &color_tex, width, height)
        .expect("read pixels failed");

    // 中心点处红色前球 (atom_id=1) 严格遮挡后球 (atom_id=0)
    // 注意：高光 specular 会为所有通道增加白色成分，因此 r 处于主导高光饱和区 (255)，且 r > b
    let center_idx = ((height / 2 * width + width / 2) * 4) as usize;
    let r = pixels[center_idx];
    let g = pixels[center_idx + 1];
    let b = pixels[center_idx + 2];
    assert!(
        r > 200 && r > b + 100,
        "Front red sphere must strictly occlude back blue sphere at center, r={r}, g={g}, b={b}"
    );

    // 2. 验证 GPU picking 结果与渲染遮挡严格一致 (必须拾取到 front atom 即 atom_id=1)
    let picked = renderer.pick(&ctx, &scene, (width / 2, height / 2));
    assert_eq!(
        picked,
        Some(AtomId(1)),
        "GPU picking at center must return front sphere AtomId(1), got {picked:?}"
    );

    println!("✓ Depth occlusion and GPU picking consistently resolve to front sphere (AtomId 1)");
}
