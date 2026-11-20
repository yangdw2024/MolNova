//! P2-06 · 键的圆柱体实例化独立验收测试
//!
//! 验收条件：
//! - BondInstance { a, b, radius, order/flags, ... }
//! - 近景 cylinder 远景 line
//! - 三维旋转下键始终连接原子球面
//! - 0 长度键被安全跳过并记录（discard / 零长度不崩溃）
//! - 函数名以 `verify_p2_06` 开头

use molnova_render::bonds::{BondInstance, GpuBondBuffer};
use molnova_render::camera::Camera;
use molnova_render::context::RenderContext;
use molnova_render::gpu_types::GpuAtom;
use molnova_render::renderer::{DepthTarget, RepresentationMode, SceneRenderer};
use molnova_render::screenshot::{read_texture_rgba8, save_texture_rgba8_png};
use molnova_render::upload::GpuScene;
use nalgebra::Point3;
use std::path::Path;

#[test]
fn verify_p2_06_zero_length_bond_safely_skipped() {
    println!("=== P2-06: Zero length bond safely skipped without panic or artifact ===");

    let Ok(ctx) = RenderContext::probe_headless() else {
        println!("Skipping GPU test: headless adapter not available");
        return;
    };

    let width = 640u32;
    let height = 480u32;
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.viewport_size = (width, height);
    renderer.set_representation(RepresentationMode::BallStick);

    let mut camera = Camera::new();
    camera.eye = Point3::new(0.0, 0.0, 15.0);
    camera.target = Point3::origin();
    camera.aspect = width as f32 / height as f32;
    renderer.update_camera(camera);

    // 两个原子位于完全相同的坐标 [0.0, 0.0, 0.0] -> 长度为 0 的退化键
    let degenerate_bond = BondInstance {
        p0: [0.0, 0.0, 0.0],
        radius: 0.2,
        p1: [0.0, 0.0, 0.0],
        flags: 0,
        color0: [1.0, 1.0, 0.0, 1.0],
        color1: [1.0, 1.0, 0.0, 1.0],
    };

    use wgpu::util::DeviceExt;
    let cylinder_buffer = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Degenerate Cylinder Buffer"),
            contents: bytemuck::cast_slice(&[degenerate_bond]),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });

    let bond_buffer = GpuBondBuffer {
        cylinder_buffer: Some(cylinder_buffer),
        line_buffer: None,
        bond_count: 1,
        has_ambiguous_bonds: false,
        is_inferred: false,
    };

    let depth_target = DepthTarget::new(&ctx.device, width, height);
    let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Zero Bond Color"),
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
            label: Some("Zero Bond Encoder"),
        });

    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Zero Bond Render Pass"),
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

        renderer.draw_bonds(&mut pass, &bond_buffer);
    }
    ctx.queue.submit(Some(encoder.finish()));

    let pixels = read_texture_rgba8(&ctx.device, &ctx.queue, &color_tex, width, height)
        .expect("read pixels failed");

    // 零长度键在着色器中安全 discard，全屏保持黑色背景
    let center_idx = ((height / 2 * width + width / 2) * 4) as usize;
    assert_eq!(
        pixels[center_idx], 0,
        "Zero-length bond must be safely discarded without corrupt pixels"
    );

    println!("✓ Zero-length bond safely discarded and rendered without errors");
}

#[test]
fn verify_p2_06_cylinder_instance_connects_atoms_under_rotation() {
    println!("=== P2-06: Cylinder bond instance connects atoms under 3D camera rotation ===");

    let Ok(ctx) = RenderContext::probe_headless() else {
        println!("Skipping GPU test: headless adapter not available");
        return;
    };

    let width = 640u32;
    let height = 480u32;
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.viewport_size = (width, height);
    renderer.set_representation(RepresentationMode::BallStick);

    // 两个原子位于 (-3, 0, 0) 与 (3, 0, 0)，中间连接圆柱键
    let atom_l = GpuAtom::new([-3.0, 0.0, 0.0], 1.2, [1.0, 0.0, 0.0, 1.0]);
    let atom_r = GpuAtom::new([3.0, 0.0, 0.0], 1.2, [0.0, 0.0, 1.0, 1.0]);
    let scene =
        GpuScene::upload_atoms(&ctx.device, &ctx.queue, &[atom_l, atom_r]).expect("Upload atoms");

    let bond = BondInstance {
        p0: [-3.0, 0.0, 0.0],
        radius: 0.35,
        p1: [3.0, 0.0, 0.0],
        flags: 0,
        color0: [1.0, 0.0, 0.0, 1.0],
        color1: [0.0, 0.0, 1.0, 1.0],
    };

    use wgpu::util::DeviceExt;
    let cylinder_buffer = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Test Cylinder Buffer"),
            contents: bytemuck::cast_slice(&[bond]),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
    let bond_buffer = GpuBondBuffer {
        cylinder_buffer: Some(cylinder_buffer),
        line_buffer: None,
        bond_count: 1,
        has_ambiguous_bonds: false,
        is_inferred: false,
    };

    // 在三个不同旋转角度下渲染并验证中间连接处必被照亮
    let view_angles = [
        0.0f32,
        std::f32::consts::FRAC_PI_4,
        std::f32::consts::FRAC_PI_2 - 0.2,
    ];

    for (step, &yaw) in view_angles.iter().enumerate() {
        let mut camera = Camera::new();
        camera.eye = Point3::new(15.0 * yaw.sin(), 5.0, 15.0 * yaw.cos());
        camera.target = Point3::origin();
        camera.aspect = width as f32 / height as f32;
        renderer.update_camera(camera);

        let depth_target = DepthTarget::new(&ctx.device, width, height);
        let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Rotate Bond Color"),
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
                label: Some("Rotate Bond Encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Rotate Bond Pass"),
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
            renderer.draw_bonds(&mut pass, &bond_buffer);
        }
        ctx.queue.submit(Some(encoder.finish()));

        let pixels = read_texture_rgba8(&ctx.device, &ctx.queue, &color_tex, width, height)
            .expect("read pixels failed");

        // 中间坐标处连接键必须有可见光照像素 (非背景纯黑)
        let center_idx = ((height / 2 * width + width / 2) * 4) as usize;
        let r = pixels[center_idx];
        let _g = pixels[center_idx + 1];
        let b = pixels[center_idx + 2];
        assert!(
            r > 30 || b > 30,
            "Cylinder bond midpoint at yaw step {step} must be visible (r={r}, b={b})"
        );

        if step == 0 {
            let out_path = Path::new("tests/fixtures/output/verify_p2_06_scene.png");
            let _ = save_texture_rgba8_png(
                &ctx.device,
                &ctx.queue,
                &color_tex,
                width,
                height,
                out_path,
            );
        }
    }

    println!("✓ Cylinder bond reliably connects atom spheres across 3D viewpoints");
}
