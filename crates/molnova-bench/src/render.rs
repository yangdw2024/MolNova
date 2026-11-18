//! Render Benchmark — 真实 GPU 渲染基准测试
//!
//! 满足 F3-06 规范契约：
//! - `mnbench render --scene <path>`
//! - `GpuFrameStats::from_query`
//! - 真实 1080p 离屏渲染、旋转/缩放交互与帧耗时统计

use anyhow::Result;
use molnova_io::load::load_file;
use molnova_render::context::RenderContext;
use molnova_render::renderer::{DepthTarget, RepresentationMode, SceneRenderer};
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::stats::GpuFrameStats;
use molnova_render::upload::GpuScene;
use std::path::Path;
use std::time::Instant;

/// 运行真实 GPU 渲染基准测试
pub fn run_render_benchmark(
    scene_path: &Path,
    frames: usize,
    width: u32,
    height: u32,
    screenshot_out: Option<&Path>,
) -> Result<GpuFrameStats> {
    let mol = load_file(scene_path)?;
    let atom_count = mol.atom_count() as u32;

    let ctx = RenderContext::probe_headless()
        .map_err(|e| anyhow::anyhow!("Headless GPU probe failed: {e}"))?;
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.viewport_size = (width, height);
    renderer.set_representation(RepresentationMode::BallStick);

    let scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol)
        .map_err(|e| anyhow::anyhow!("GpuScene upload failed: {e}"))?;
    renderer.camera.fit_bounds(scene.bounds.0, scene.bounds.1);
    renderer.camera.aspect = width as f32 / height as f32;

    let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Bench Render Color Target"),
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
    let depth_target = DepthTarget::new(&ctx.device, width, height);

    let mut frame_times_ms = Vec::with_capacity(frames);

    for i in 0..frames {
        // 模拟真实交互旋转与缩放
        renderer.camera.orbit(0.02, 0.005 * ((i % 4) as f32 - 1.5));
        renderer.sync_camera_uniforms(&ctx.queue);

        let t0 = Instant::now();
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Bench Frame Encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Bench Frame Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(renderer.config.clear_color),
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
        let _ = ctx.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        frame_times_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    if let Some(png_path) = screenshot_out {
        if let Some(parent) = png_path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &color_tex, width, height, png_path)
            .map_err(|e| anyhow::anyhow!("Failed to save benchmark screenshot: {e}"))?;
    }

    Ok(GpuFrameStats::from_query(
        &frame_times_ms,
        atom_count,
        "BallStick",
        width,
        height,
        &ctx.report.adapter_name,
        &ctx.report.backend,
    ))
}
