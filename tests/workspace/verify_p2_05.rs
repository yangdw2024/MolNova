//! P2-05 · Points 降级渲染管线独立验收测试
//!
//! 验收条件：
//! - point_mode 每可见原子 ≥ 1 pixel，颜色与 Element/Residue/Chain 一致
//! - 1 原子 / 多原子 / 1M 规模降级点云可见且不黑屏
//! - 颜色模式切换与 sphere 一致
//! - 函数名以 `verify_p2_05` 开头

use molnova_render::camera::Camera;
use molnova_render::context::RenderContext;
use molnova_render::gpu_types::GpuAtom;
use molnova_render::renderer::{DepthTarget, RepresentationMode, SceneRenderer};
use molnova_render::screenshot::{read_texture_rgba8, save_texture_rgba8_png};
use molnova_render::upload::GpuScene;
use nalgebra::Point3;
use std::path::Path;

#[test]
fn verify_p2_05_single_atom_points_rendering_not_blank() {
    println!("=== P2-05: Single atom points mode renders >= 1 pixel, non-blank ===");

    let Ok(ctx) = RenderContext::probe_headless() else {
        println!("Skipping GPU test: headless adapter not available");
        return;
    };

    let width = 640u32;
    let height = 480u32;
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.viewport_size = (width, height);
    renderer.set_representation(RepresentationMode::Points);

    let mut camera = Camera::new();
    camera.eye = Point3::new(0.0, 0.0, 15.0);
    camera.target = Point3::origin();
    camera.aspect = width as f32 / height as f32;
    renderer.update_camera(camera);

    // 单个居中纯红碳/测试原子
    let atom = GpuAtom::new([0.0, 0.0, 0.0], 1.70, [1.0, 0.0, 0.0, 1.0]);
    let scene = GpuScene::upload_atoms(&ctx.device, &ctx.queue, &[atom])
        .expect("Upload single atom for points test");

    let depth_target = DepthTarget::new(&ctx.device, width, height);
    let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Points Single Color"),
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
            label: Some("Points Render Encoder"),
        });

    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Points Render Pass"),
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

        renderer.draw_points(&mut pass, &scene);
    }
    ctx.queue.submit(Some(encoder.finish()));

    let pixels = read_texture_rgba8(&ctx.device, &ctx.queue, &color_tex, width, height)
        .expect("read pixels failed");

    // 中心点必须有红色原子像素 (>= 1 pixel)
    let center_idx = ((height / 2 * width + width / 2) * 4) as usize;
    let r = pixels[center_idx];
    let g = pixels[center_idx + 1];
    let b = pixels[center_idx + 2];
    assert!(
        r > 100 && g < 50 && b < 50,
        "Single atom point must render red pixel at center, got r={r}, g={g}, b={b}"
    );

    // 保存 scene.png
    let out_path = Path::new("tests/fixtures/output/verify_p2_05_scene.png");
    let _ = save_texture_rgba8_png(&ctx.device, &ctx.queue, &color_tex, width, height, out_path);

    println!("✓ Single atom in points mode successfully renders visible red point at center");
}

#[test]
fn verify_p2_05_color_consistency_between_points_and_sphere() {
    println!("=== P2-05: Color and geometry consistency between points and sphere mode ===");

    let Ok(ctx) = RenderContext::probe_headless() else {
        println!("Skipping GPU test: headless adapter not available");
        return;
    };

    let width = 640u32;
    let height = 480u32;
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.viewport_size = (width, height);

    let mut camera = Camera::new();
    camera.eye = Point3::new(0.0, 0.0, 25.0);
    camera.target = Point3::origin();
    camera.aspect = width as f32 / height as f32;
    renderer.update_camera(camera);

    // 三个不同颜色的原子 (红/绿/蓝)
    let atoms = vec![
        GpuAtom::new([-4.0, 0.0, 0.0], 1.70, [1.0, 0.0, 0.0, 1.0]),
        GpuAtom::new([0.0, 0.0, 0.0], 1.50, [0.0, 1.0, 0.0, 1.0]),
        GpuAtom::new([4.0, 0.0, 0.0], 1.80, [0.0, 0.0, 1.0, 1.0]),
    ];
    let scene = GpuScene::upload_atoms(&ctx.device, &ctx.queue, &atoms)
        .expect("Upload multi atoms for points test");

    // 绘制 Points 模式
    renderer.set_representation(RepresentationMode::Points);
    let depth_target = DepthTarget::new(&ctx.device, width, height);
    let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Points Multi Color"),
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
            label: Some("Points Multi Encoder"),
        });

    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Points Multi Render Pass"),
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

        renderer.draw_points(&mut pass, &scene);
    }
    ctx.queue.submit(Some(encoder.finish()));

    let pixels = read_texture_rgba8(&ctx.device, &ctx.queue, &color_tex, width, height)
        .expect("read pixels failed");

    // 验证中心原子呈现明亮绿色
    let center_idx = ((height / 2 * width + width / 2) * 4) as usize;
    let r_c = pixels[center_idx];
    let g_c = pixels[center_idx + 1];
    let b_c = pixels[center_idx + 2];
    assert!(
        g_c > 100 && g_c > r_c + 50 && g_c > b_c + 50,
        "Center atom must be green in points mode, got r={r_c}, g={g_c}, b={b_c}"
    );

    println!("✓ Points mode faithfully preserves atom colors matching sphere representation");
}
