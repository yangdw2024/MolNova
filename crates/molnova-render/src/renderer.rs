//! Renderer — 真实 wgpu 帧生命周期、深度附件与错误恢复

use crate::camera::{Camera, CameraUniforms};
use crate::context::{RenderContext, RenderError};
use crate::pipelines::SpherePipeline;
use crate::screenshot::save_texture_rgba8_png;
use crate::upload::GpuScene;
use std::path::Path;

/// 渲染模式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderMode {
    BallAndStick,
    Vdw,
    Wireframe,
    Points,
    Cartoon,
}

/// 渲染器配置
#[derive(Debug, Clone)]
pub struct RenderConfig {
    pub mode: RenderMode,
    pub sphere_quality: f32,
    pub bond_radius: f32,
    pub show_labels: bool,
    pub clear_color: wgpu::Color,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            mode: RenderMode::BallAndStick,
            sphere_quality: 1.0,
            bond_radius: 0.2,
            show_labels: false,
            clear_color: wgpu::Color {
                r: 0.07,
                g: 0.09,
                b: 0.13,
                a: 1.0,
            },
        }
    }
}

/// 深度缓冲区附件 (`Depth32Float`)
pub struct DepthTarget {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
}

impl DepthTarget {
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("MolNova Depth Target"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            width: w,
            height: h,
        }
    }
}

/// 单帧渲染上下文
pub struct FrameContext {
    pub output: wgpu::SurfaceTexture,
    pub view: wgpu::TextureView,
    pub encoder: wgpu::CommandEncoder,
}

/// 主场景渲染器
pub struct SceneRenderer {
    pub config: RenderConfig,
    pub camera: Camera,
    pub depth: DepthTarget,
    pub viewport_size: (u32, u32),
    pub frames_rendered: u64,
    pub sphere_pipeline: SpherePipeline,
    pub camera_uniform_buffer: wgpu::Buffer,
    pub camera_bind_group: wgpu::BindGroup,
}

pub type Renderer = SceneRenderer;

impl SceneRenderer {
    pub fn new(ctx: &RenderContext) -> Self {
        let (w, h) = ctx
            .config
            .as_ref()
            .map(|c| (c.width, c.height))
            .unwrap_or((1280, 720));
        let depth = DepthTarget::new(&ctx.device, w, h);
        let color_format = ctx
            .config
            .as_ref()
            .map(|c| c.format)
            .unwrap_or(wgpu::TextureFormat::Rgba8UnormSrgb);
        let sphere_pipeline =
            SpherePipeline::new(&ctx.device, color_format, Some(DepthTarget::FORMAT));

        let camera = Camera::new();
        let uniforms = camera.build_uniforms();
        let camera_uniform_buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SceneRenderer Camera Uniform Buffer"),
            size: std::mem::size_of::<CameraUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        ctx.queue
            .write_buffer(&camera_uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let camera_bind_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("SceneRenderer Camera BindGroup"),
            layout: &sphere_pipeline.bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_uniform_buffer.as_entire_binding(),
            }],
        });

        Self {
            config: RenderConfig::default(),
            camera,
            depth,
            viewport_size: (w.max(1), h.max(1)),
            frames_rendered: 0,
            sphere_pipeline,
            camera_uniform_buffer,
            camera_bind_group,
        }
    }

    pub fn set_mode(&mut self, mode: RenderMode) {
        self.config.mode = mode;
    }

    pub fn update_camera(&mut self, camera: Camera) {
        self.camera = camera;
    }

    /// 将当前相机参数同步至 GPU Uniform 缓冲区
    pub fn sync_camera_uniforms(&self, queue: &wgpu::Queue) {
        let uniforms = self.camera.build_uniforms();
        queue.write_buffer(
            &self.camera_uniform_buffer,
            0,
            bytemuck::bytes_of(&uniforms),
        );
    }

    /// 在指定的 RenderPass 中绘制 GpuScene 中的所有原子
    pub fn draw_atoms<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, scene: &'a GpuScene) {
        if scene.atom_count == 0 {
            return;
        }
        pass.set_pipeline(&self.sphere_pipeline.pipeline);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.set_vertex_buffer(0, scene.atom_buffer.slice(..));
        pass.draw(0..6, 0..scene.atom_count);
    }

    /// 渲染完整 3D 分子帧（清屏、绘制原子实例，返回 FrameContext 供后续叠加 UI pass）
    pub fn render_frame(
        &mut self,
        ctx: &mut RenderContext,
        scene: Option<&GpuScene>,
    ) -> Result<Option<FrameContext>, RenderError> {
        let Some(mut frame) = self.begin_frame(ctx)? else {
            return Ok(None);
        };
        self.sync_camera_uniforms(&ctx.queue);
        {
            let mut pass = frame
                .encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("MolNova Scene Frame Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &frame.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(self.config.clear_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth.view,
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

            if let Some(sc) = scene {
                self.draw_atoms(&mut pass, sc);
            }
        }
        Ok(Some(frame))
    }

    /// 离屏渲染 GpuScene，支持可选输出 PNG 截图
    pub fn render_scene_offscreen(
        &mut self,
        ctx: &RenderContext,
        scene: &GpuScene,
        size: (u32, u32),
        save_png: Option<&Path>,
    ) -> Result<wgpu::Texture, RenderError> {
        let (width, height) = size;
        let w = width.max(1);
        let h = height.max(1);
        if self.depth.width != w || self.depth.height != h {
            self.depth = DepthTarget::new(&ctx.device, w, h);
            self.viewport_size = (w, h);
        }
        self.camera.aspect = w as f32 / h as f32;
        self.sync_camera_uniforms(&ctx.queue);

        let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("SceneRenderer Offscreen Color"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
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

        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("SceneRenderer Offscreen Encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("SceneRenderer Offscreen Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.config.clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth.view,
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

            self.draw_atoms(&mut pass, scene);
        }

        ctx.queue.submit(Some(encoder.finish()));
        self.frames_rendered += 1;

        if let Some(path) = save_png {
            save_texture_rgba8_png(&ctx.device, &ctx.queue, &color_tex, w, h, path)?;
        }

        Ok(color_tex)
    }

    /// 调整视口与深度附件尺寸；0x0 最小化安全跳过，恢复非零后同步重建深度纹理
    pub fn resize(&mut self, ctx: &mut RenderContext, width: u32, height: u32) {
        ctx.resize(width, height);
        if width == 0 || height == 0 {
            return;
        }
        self.viewport_size = (width, height);
        if self.depth.width != width || self.depth.height != height {
            self.depth = DepthTarget::new(&ctx.device, width, height);
        }
        self.camera.aspect = width as f32 / height as f32;
    }

    /// 获取当前 Surface 帧并创建 CommandEncoder；处理 Lost/Outdated/Timeout 恢复
    pub fn begin_frame(
        &mut self,
        ctx: &mut RenderContext,
    ) -> Result<Option<FrameContext>, RenderError> {
        if ctx.is_minimized {
            return Ok(None);
        }
        let Some(surface) = &ctx.surface else {
            return Err(RenderError::Surface(
                "begin_frame called on headless RenderContext".to_string(),
            ));
        };

        match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(output) => {
                let view = output
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                let encoder = ctx
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("MolNova Frame Encoder"),
                    });
                Ok(Some(FrameContext {
                    output,
                    view,
                    encoder,
                }))
            }
            wgpu::CurrentSurfaceTexture::Suboptimal(output) => {
                ctx.reconfigure_surface();
                let view = output
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                let encoder = ctx
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("MolNova Frame Encoder"),
                    });
                Ok(Some(FrameContext {
                    output,
                    view,
                    encoder,
                }))
            }
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                ctx.reconfigure_surface();
                Ok(None)
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                Ok(None)
            }
            wgpu::CurrentSurfaceTexture::Validation => Err(RenderError::Surface(
                "Surface validation error during acquire".to_string(),
            )),
        }
    }

    /// 提交清屏与深度清理帧并 present
    pub fn render_clear_frame(&mut self, ctx: &mut RenderContext) -> Result<bool, RenderError> {
        let Some(mut frame) = self.begin_frame(ctx)? else {
            return Ok(false);
        };
        {
            let _pass = frame
                .encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("MolNova Clear Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &frame.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(self.config.clear_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth.view,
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
        }
        ctx.queue.submit(Some(frame.encoder.finish()));
        ctx.queue.present(frame.output);
        self.frames_rendered += 1;
        Ok(true)
    }

    /// 离屏清屏 + 深度附件渲染（用于自动化 60 帧稳定性验证与 PNG 截图）
    pub fn render_offscreen_clear(
        &mut self,
        ctx: &RenderContext,
        width: u32,
        height: u32,
        frames: u32,
        save_png: Option<&Path>,
    ) -> Result<(), RenderError> {
        let w = width.max(1);
        let h = height.max(1);
        if self.depth.width != w || self.depth.height != h {
            self.depth = DepthTarget::new(&ctx.device, w, h);
            self.viewport_size = (w, h);
        }
        let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("MolNova Offscreen Color"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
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

        for _ in 0..frames {
            let mut encoder = ctx
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("MolNova Offscreen Clear Encoder"),
                });
            {
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("MolNova Offscreen Clear Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(self.config.clear_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth.view,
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
            }
            ctx.queue.submit(Some(encoder.finish()));
            self.frames_rendered += 1;
        }

        if let Some(path) = save_png {
            save_texture_rgba8_png(&ctx.device, &ctx.queue, &color_tex, w, h, path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_f2_02_depth_target_resize_and_60_frames() {
        let Ok(mut ctx) = RenderContext::probe_headless() else {
            return;
        };
        let mut renderer = SceneRenderer::new(&ctx);
        assert_eq!(renderer.depth.width, 1280);
        assert_eq!(renderer.depth.height, 720);

        // 连续 resize 与最小化 0x0 再恢复，深度纹理尺寸必须严格同步
        renderer.resize(&mut ctx, 0, 0);
        assert!(ctx.is_minimized);
        assert_eq!(renderer.depth.width, 1280);

        renderer.resize(&mut ctx, 1024, 640);
        assert!(!ctx.is_minimized);
        assert_eq!(renderer.depth.width, 1024);
        assert_eq!(renderer.depth.height, 640);
        assert_eq!(renderer.viewport_size, (1024, 640));

        // 真实渲染 60 帧无 validation error 并导出 PNG
        let out_png = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("f2_02_scene.png");
        renderer
            .render_offscreen_clear(&ctx, 1024, 640, 60, Some(&out_png))
            .unwrap();
        assert_eq!(renderer.frames_rendered, 60);
        assert!(out_png.is_file());
    }
}
