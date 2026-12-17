//! SSAO (Screen Space Ambient Occlusion) Post-Processing Pass (F6-02 / P5-08)
//!
//! 屏幕空间环境光遮蔽：
//! - 与 sphere/cylinder/cartoon 共用真实 `@builtin(frag_depth)` 深度 G-Buffer（严禁使用平面 impostor quad 深度）
//! - 半球空间采样（可配置 1..=16 采样核，含逐像素切空间旋转、背景排除与深度跳变衰减）
//! - GPU 层级自动门控：Discrete 默认开启，Integrated / Software 默认关闭，并支持 UI 手动覆写开关
//! - 中间渲染目标 (`SsaoIntermediateTargets`) 随 viewport 尺寸变化自动重建，支持设备丢失重建
//! - 后处理不修改任何 3D 几何与深度，SSAO On/Off 绝不影响 picking 深度结果

use crate::camera::Camera;
use crate::context::GpuTier;
use crate::renderer::DepthTarget;
use bytemuck::{Pod, Zeroable};
use nalgebra::Matrix4;
use wgpu::util::DeviceExt;

/// SSAO 最大半球采样核数量
pub const SSAO_MAX_SAMPLES: u32 = 16;

/// GPU 层级默认 SSAO 开关门控：低端集成显卡与软件光栅化默认关闭
pub fn default_ssao_enabled_for_tier(tier: GpuTier) -> bool {
    matches!(tier, GpuTier::Discrete)
}

/// SSAO 运行时配置（支持 GPU 层级自动降级与 UI 手动覆写）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SsaoConfig {
    pub radius: f32,
    pub bias: f32,
    pub intensity: f32,
    pub sample_count: u32,
    /// `None` 表示按 GPU 层级门控自动决定；`Some(bool)` 表示用户在 UI 中显式开关
    pub manual_override: Option<bool>,
}

impl Default for SsaoConfig {
    fn default() -> Self {
        Self {
            radius: 1.5,
            bias: 0.05,
            intensity: 1.2,
            sample_count: SSAO_MAX_SAMPLES,
            manual_override: None,
        }
    }
}

impl SsaoConfig {
    /// 计算在指定 GPU 层级下 SSAO 的实际生效开关状态
    pub fn is_enabled_for_tier(&self, tier: GpuTier) -> bool {
        self.manual_override
            .unwrap_or_else(|| default_ssao_enabled_for_tier(tier))
    }

    /// 有效采样核数量（严格限制在 1..=16）
    pub fn clamped_sample_count(&self) -> u32 {
        self.sample_count.clamp(1, SSAO_MAX_SAMPLES)
    }
}

/// SSAO 中间离屏缓冲目标（随 viewport 尺寸变化与设备重建自动更新）
pub struct SsaoIntermediateTargets {
    pub scene_color: wgpu::Texture,
    pub scene_color_view: wgpu::TextureView,
    pub output_color: wgpu::Texture,
    pub output_color_view: wgpu::TextureView,
    pub depth: DepthTarget,
    pub width: u32,
    pub height: u32,
    pub format: wgpu::TextureFormat,
}

impl SsaoIntermediateTargets {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let (scene_color, scene_color_view) =
            Self::create_color_target(device, "ssao_scene_color", format, w, h);
        let (output_color, output_color_view) =
            Self::create_color_target(device, "ssao_output_color", format, w, h);
        let depth = DepthTarget::new(device, w, h);

        Self {
            scene_color,
            scene_color_view,
            output_color,
            output_color_view,
            depth,
            width: w,
            height: h,
            format,
        }
    }

    fn create_color_target(
        device: &wgpu::Device,
        label: &str,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        (tex, view)
    }

    /// 当视口宽高发生变化时自动重建中间纹理；尺寸未变则无额外分配
    pub fn ensure_size(&mut self, device: &wgpu::Device, width: u32, height: u32) -> bool {
        let w = width.max(1);
        let h = height.max(1);
        if self.width == w && self.height == h {
            return false;
        }
        *self = Self::new(device, self.format, w, h);
        true
    }

    /// 设备重建后强制在新的 `wgpu::Device` 上按当前 viewport 重建全部中间纹理
    pub fn rebuild_for_device(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        width: u32,
        height: u32,
    ) {
        *self = Self::new(device, format, width, height);
    }
}

/// SSAO Uniform 数据结构（与 WGSL `SsaoUniforms` 内存布局严格一致）
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct SsaoUniforms {
    pub proj: [f32; 16],
    pub inv_proj: [f32; 16],
    pub kernel: [[f32; 4]; 16],
    pub radius: f32,
    pub bias: f32,
    pub intensity: f32,
    pub enabled: f32,
    pub screen_size: [f32; 2],
    pub sample_count: u32,
    pub _pad: u32,
}

/// 低差异半球采样核（16 个切空间采样向量，z > 0）
fn generate_ssao_kernel() -> [[f32; 4]; 16] {
    let mut kernel = [[0.0f32; 4]; 16];
    for (i, item) in kernel.iter_mut().enumerate() {
        let fi = i as f32;
        let theta = (fi * 2.3999632) % (std::f32::consts::PI * 2.0);
        let z = 0.15 + 0.85 * ((fi + 0.5) / 16.0);
        let r = (1.0 - z * z).max(0.0).sqrt();
        let x = r * theta.cos();
        let y = r * theta.sin();

        let scale = 0.15 + 0.85 * ((fi / 16.0) * (fi / 16.0));
        *item = [x * scale, y * scale, z * scale, 0.0];
    }
    kernel
}

/// SSAO 后处理渲染通道
pub struct SsaoPass {
    pub pipeline: wgpu::RenderPipeline,
    pub bind_group_layout: wgpu::BindGroupLayout,
    pub uniform_buffer: wgpu::Buffer,
    pub sampler: wgpu::Sampler,
    pub kernel: [[f32; 4]; 16],
    pub radius: f32,
    pub bias: f32,
    pub intensity: f32,
    pub sample_count: u32,
}

impl SsaoPass {
    pub fn new(device: &wgpu::Device, output_format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ssao_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/ssao.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ssao_bind_group_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<SsaoUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ssao_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("ssao_render_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: output_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let kernel = generate_ssao_kernel();

        let initial_uniforms = SsaoUniforms {
            proj: [0.0; 16],
            inv_proj: [0.0; 16],
            kernel,
            radius: 1.5,
            bias: 0.05,
            intensity: 1.2,
            enabled: 1.0,
            screen_size: [1280.0, 720.0],
            sample_count: SSAO_MAX_SAMPLES,
            _pad: 0,
        };

        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("ssao_uniform_buffer"),
            contents: bytemuck::bytes_of(&initial_uniforms),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ssao_linear_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        Self {
            pipeline,
            bind_group_layout,
            uniform_buffer,
            sampler,
            kernel,
            radius: 1.5,
            bias: 0.05,
            intensity: 1.2,
            sample_count: SSAO_MAX_SAMPLES,
        }
    }

    /// 设置采样核数量（严格限制在 1..=16）
    pub fn set_sample_count(&mut self, samples: u32) {
        self.sample_count = samples.clamp(1, SSAO_MAX_SAMPLES);
    }

    /// 应用 `SsaoConfig` 参数
    pub fn apply_config(&mut self, cfg: &SsaoConfig) {
        self.radius = cfg.radius.clamp(0.1, 20.0);
        self.bias = cfg.bias.clamp(0.001, 1.0);
        self.intensity = cfg.intensity.clamp(0.0, 3.0);
        self.set_sample_count(cfg.sample_count);
    }

    /// 更新 SSAO Uniforms
    pub fn update_uniforms(
        &self,
        queue: &wgpu::Queue,
        camera: &Camera,
        width: u32,
        height: u32,
        enabled: bool,
    ) {
        let proj = camera.wgpu_projection_matrix();
        let inv_proj = proj.try_inverse().unwrap_or(Matrix4::identity());

        let mut proj_arr = [0.0f32; 16];
        proj_arr.copy_from_slice(proj.as_slice());
        let mut inv_proj_arr = [0.0f32; 16];
        inv_proj_arr.copy_from_slice(inv_proj.as_slice());

        let uniforms = SsaoUniforms {
            proj: proj_arr,
            inv_proj: inv_proj_arr,
            kernel: self.kernel,
            radius: self.radius,
            bias: self.bias,
            intensity: self.intensity,
            enabled: if enabled { 1.0 } else { 0.0 },
            screen_size: [width as f32, height as f32],
            sample_count: self.sample_count.clamp(1, SSAO_MAX_SAMPLES),
            _pad: 0,
        };

        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::cast_slice(&[uniforms]));
    }
}

/// 执行 SSAO 屏幕空间环境光遮蔽处理（F6-02 / P5-08 契约公开函数）
#[allow(clippy::too_many_arguments)]
pub fn apply_ssao(
    pass: &SsaoPass,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    color_view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
    target_view: &wgpu::TextureView,
    camera: &Camera,
    width: u32,
    height: u32,
    enabled: bool,
) {
    pass.update_uniforms(queue, camera, width, height, enabled);

    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ssao_bind_group"),
        layout: &pass.bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: pass.uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(color_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(depth_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(&pass.sampler),
            },
        ],
    });

    let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("ssao_render_pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: target_view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });

    rpass.set_pipeline(&pass.pipeline);
    rpass.set_bind_group(0, &bind_group, &[]);
    rpass.draw(0..3, 0..1);
}

#[cfg(test)]
mod verify_p5_08_tests {
    use super::*;
    use crate::context::RenderContext;
    use crate::picking::{PickingPipeline, PickingResources};
    use crate::pipelines::{SphereInstance, SpherePipeline};
    use crate::screenshot::{read_texture_rgba8, save_texture_rgba8_png};

    #[test]
    fn verify_p5_08_tier_gate_sample_clamp_and_viewport_resize_rebuild() {
        // 1. 低端 GPU 默认关闭，独立显卡默认开启，UI 允许手动覆写禁用或开启
        assert!(default_ssao_enabled_for_tier(GpuTier::Discrete));
        assert!(!default_ssao_enabled_for_tier(GpuTier::Integrated));
        assert!(!default_ssao_enabled_for_tier(GpuTier::Software));

        let mut cfg = SsaoConfig::default();
        assert!(cfg.is_enabled_for_tier(GpuTier::Discrete));
        assert!(!cfg.is_enabled_for_tier(GpuTier::Integrated));
        assert!(!cfg.is_enabled_for_tier(GpuTier::Software));

        cfg.manual_override = Some(false);
        assert!(
            !cfg.is_enabled_for_tier(GpuTier::Discrete),
            "Manual UI disable must override Discrete GPU default"
        );
        cfg.manual_override = Some(true);
        assert!(cfg.is_enabled_for_tier(GpuTier::Integrated));

        // 2. 采样核上限 16、下限 1 夹紧验证
        let ctx1 = RenderContext::probe_headless().expect("GPU context 1");
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let mut ssao = SsaoPass::new(&ctx1.device, format);
        ssao.set_sample_count(0);
        assert_eq!(ssao.sample_count, 1);
        ssao.set_sample_count(64);
        assert_eq!(ssao.sample_count, SSAO_MAX_SAMPLES);
        ssao.set_sample_count(12);
        assert_eq!(ssao.sample_count, 12);

        // 3. 中间纹理随 viewport 变化自动重建 + 设备重建后恢复
        let mut targets = SsaoIntermediateTargets::new(&ctx1.device, format, 640, 360);
        assert_eq!((targets.width, targets.height), (640, 360));
        assert!(!targets.ensure_size(&ctx1.device, 640, 360));
        assert!(targets.ensure_size(&ctx1.device, 960, 540));
        assert_eq!((targets.width, targets.height), (960, 540));
        assert_eq!((targets.depth.width, targets.depth.height), (960, 540));

        // 模拟设备丢失后的全新 Device 重建
        let ctx2 = RenderContext::probe_headless().expect("GPU context 2 rebuild");
        targets.rebuild_for_device(&ctx2.device, format, 1280, 720);
        assert_eq!((targets.width, targets.height), (1280, 720));
        assert_eq!((targets.depth.width, targets.depth.height), (1280, 720));
    }

    fn build_cluster_spheres() -> Vec<SphereInstance> {
        let mut s = Vec::new();
        // 紧密堆积的 3x3x2 分子团簇，构造真实球体缝隙与深槽接触阴影
        let palette = [
            [0.85, 0.88, 0.92, 1.0],
            [0.88, 0.30, 0.30, 1.0],
            [0.28, 0.56, 0.92, 1.0],
            [0.92, 0.78, 0.25, 1.0],
        ];
        let mut idx = 0usize;
        for iz in 0..2 {
            for iy in 0..3 {
                for ix in 0..3 {
                    s.push(SphereInstance {
                        center: [
                            (ix as f32 - 1.0) * 2.5,
                            (iy as f32 - 1.0) * 2.5,
                            (iz as f32 - 0.5) * 2.4,
                        ],
                        radius: 1.55,
                        color: palette[idx % palette.len()],
                    });
                    idx += 1;
                }
            }
        }
        s
    }

    #[allow(clippy::too_many_arguments)]
    fn run_gpu_pick_at(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        picking_pipe: &PickingPipeline,
        picking_res: &PickingResources,
        cam_bg: &wgpu::BindGroup,
        sphere_buf: &wgpu::Buffer,
        sphere_count: u32,
        px: u32,
        py: u32,
    ) -> u32 {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("p5_08_pick_enc"),
        });
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("p5_08_pick_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &picking_res.id_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &picking_res.depth_view,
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
            rpass.set_pipeline(&picking_pipe.pipeline);
            rpass.set_bind_group(0, cam_bg, &[]);
            rpass.set_vertex_buffer(0, sphere_buf.slice(..));
            rpass.draw(0..6, 0..sphere_count);
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &picking_res.id_texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: px, y: py, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &picking_res.staging_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));

        let slice = picking_res.staging_buffer.slice(0..4);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().unwrap().unwrap();
        let data = slice.get_mapped_range().unwrap();
        let id = u32::from_ne_bytes([data[0], data[1], data[2], data[3]]);
        drop(data);
        picking_res.staging_buffer.unmap();
        id
    }

    #[test]
    fn verify_p5_08_gpu_impostor_depth_ssao_picking_invariance_and_rotation() {
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let width = 960u32;
        let height = 540u32;
        let format = wgpu::TextureFormat::Rgba8Unorm;

        let spheres = build_cluster_spheres();
        let sphere_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("p5_08_spheres"),
                contents: bytemuck::cast_slice(&spheres),
                usage: wgpu::BufferUsages::VERTEX,
            });

        let sphere_pipe = SpherePipeline::new(&ctx.device, format, Some(DepthTarget::FORMAT));
        let picking_pipe = PickingPipeline::new(&ctx.device, &sphere_pipe.bind_group_layout);
        let picking_res = PickingResources::new(&ctx.device, width, height);
        let mut ssao_pass = SsaoPass::new(&ctx.device, format);
        ssao_pass.apply_config(&SsaoConfig {
            radius: 2.2,
            bias: 0.04,
            intensity: 1.5,
            sample_count: 16,
            manual_override: Some(true),
        });
        let targets = SsaoIntermediateTargets::new(&ctx.device, format, width, height);

        let bg_clear = wgpu::Color {
            r: 0.06,
            g: 0.08,
            b: 0.13,
            a: 1.0,
        };

        let render_with_ssao = |camera: &Camera, enabled: bool| -> Vec<u8> {
            let uniforms = camera.build_uniforms();
            let cam_buf = ctx
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("p5_08_cam"),
                    contents: bytemuck::bytes_of(&uniforms),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let exp_buf = ctx
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("p5_08_exp_buf"),
                    contents: bytemuck::bytes_of(&crate::camera::ExplorerUniforms::default()),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let cam_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("p5_08_cam_bg"),
                layout: &sphere_pipe.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: cam_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: exp_buf.as_entire_binding(),
                    },
                ],
            });

            let mut encoder = ctx
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("p5_08_enc"),
                });
            // Pass 1: 写入真实 Ray-Sphere Impostor 颜色与真实球面深度 G-Buffer
            {
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("p5_08_scene_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &targets.scene_color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(bg_clear),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &targets.depth.view,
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
                rpass.set_pipeline(&sphere_pipe.pipeline);
                rpass.set_bind_group(0, &cam_bg, &[]);
                rpass.set_vertex_buffer(0, sphere_buf.slice(..));
                rpass.draw(0..6, 0..spheres.len() as u32);
            }
            // Pass 2: SSAO 后处理（共享真实球面深度）
            apply_ssao(
                &ssao_pass,
                &ctx.device,
                &ctx.queue,
                &mut encoder,
                &targets.scene_color_view,
                &targets.depth.view,
                &targets.output_color_view,
                camera,
                width,
                height,
                enabled,
            );
            ctx.queue.submit(Some(encoder.finish()));
            read_texture_rgba8(
                &ctx.device,
                &ctx.queue,
                &targets.output_color,
                width,
                height,
            )
            .expect("readback ssao output")
        };

        // 1. 验证相机多角度旋转下 SSAO 稳定、无拖影、无背景黑圈
        let mut saved = false;
        for (idx, (yaw, pitch)) in [(0.35f32, 0.25f32), (0.95, 0.15), (1.55, -0.20)]
            .into_iter()
            .enumerate()
        {
            let mut cam = Camera::new();
            cam.aspect = width as f32 / height as f32;
            cam.fit_bounds([-4.5, -4.5, -3.0], [4.5, 4.5, 3.0]);
            cam.orbit(yaw, pitch);
            cam.zoom_factor(1.25);

            let img_off = render_with_ssao(&cam, false);
            let img_on = render_with_ssao(&cam, true);

            // 背景角点像素必须完全一致（零黑圈/背景污染）
            for &(bx, by) in &[(4u32, 4u32), (width - 5, 4), (4, height - 5)] {
                let off_i = ((by * width + bx) * 4) as usize;
                assert_eq!(
                    &img_on[off_i..off_i + 4],
                    &img_off[off_i..off_i + 4],
                    "SSAO must not darken background pixel ({bx},{by}) at angle {idx}"
                );
            }

            // 前景球体接触缝隙处应产生真实且柔和的遮蔽变暗，无全黑异常
            let mut fg_sum_off = 0u64;
            let mut fg_sum_on = 0u64;
            let mut fg_pixels = 0u64;
            let mut darkened_pixels = 0u64;
            let px_off = img_off.as_chunks::<4>().0;
            let px_on = img_on.as_chunks::<4>().0;
            for (a, b) in px_off.iter().zip(px_on.iter()) {
                let l_off = a[0] as u64 + a[1] as u64 + a[2] as u64;
                let l_on = b[0] as u64 + b[1] as u64 + b[2] as u64;
                if l_off > 95 {
                    fg_pixels += 1;
                    fg_sum_off += l_off;
                    fg_sum_on += l_on;
                    if l_on < l_off {
                        darkened_pixels += 1;
                    }
                    // SSAO 只能衰减亮度，绝不能产生过曝或反转伪影
                    assert!(l_on <= l_off + 2);
                }
            }
            assert!(
                fg_pixels > 5_000,
                "Scene must have visible foreground spheres"
            );
            let ratio = fg_sum_on as f64 / fg_sum_off as f64;
            assert!(
                ratio < 0.995 && ratio > 0.50 && darkened_pixels > 500,
                "Angle {idx}: expected realistic SSAO contact darkening (ratio={ratio:.4}, darkened={darkened_pixels})"
            );

            // 2. 在首视角验证 SSAO On/Off 绝不影响 GPU Picking 深度与命中结果，并保存真实 GPU 截图
            if !saved {
                let uniforms = cam.build_uniforms();
                let cam_buf = ctx
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("p5_08_pick_cam"),
                        contents: bytemuck::bytes_of(&uniforms),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                let exp_buf = ctx
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("p5_08_pick_exp_buf"),
                        contents: bytemuck::bytes_of(&crate::camera::ExplorerUniforms::default()),
                        usage: wgpu::BufferUsages::UNIFORM,
                    });
                let cam_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("p5_08_pick_cam_bg"),
                    layout: &sphere_pipe.bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: cam_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: exp_buf.as_entire_binding(),
                        },
                    ],
                });

                let probe_pts = [
                    (width / 2, height / 2),
                    (width / 2 - 40, height / 2 - 30),
                    (width / 2 + 45, height / 2 + 25),
                    (8, 8),
                ];
                let picks_after_on: Vec<u32> = probe_pts
                    .iter()
                    .map(|&(x, y)| {
                        run_gpu_pick_at(
                            &ctx.device,
                            &ctx.queue,
                            &picking_pipe,
                            &picking_res,
                            &cam_bg,
                            &sphere_buf,
                            spheres.len() as u32,
                            x,
                            y,
                        )
                    })
                    .collect();

                // 再次以 SSAO Off 渲染后执行 Picking
                let _ = render_with_ssao(&cam, false);
                let picks_after_off: Vec<u32> = probe_pts
                    .iter()
                    .map(|&(x, y)| {
                        run_gpu_pick_at(
                            &ctx.device,
                            &ctx.queue,
                            &picking_pipe,
                            &picking_res,
                            &cam_bg,
                            &sphere_buf,
                            spheres.len() as u32,
                            x,
                            y,
                        )
                    })
                    .collect();

                assert_eq!(
                    picks_after_on, picks_after_off,
                    "SSAO On/Off must NOT alter GPU picking depth results"
                );
                assert!(
                    picks_after_on[0] > 0 && picks_after_on[3] == 0,
                    "Center must pick a sphere and corner must pick background (0)"
                );

                // 重新渲染 SSAO On 并保存真实 960x540 GPU 截图
                let _ = render_with_ssao(&cam, true);
                let out_path = std::env::temp_dir().join("molnova_p5_08_scene.png");
                save_texture_rgba8_png(
                    &ctx.device,
                    &ctx.queue,
                    &targets.output_color,
                    width,
                    height,
                    &out_path,
                )
                .expect("save P5-08 GPU screenshot");
                assert!(out_path.exists());
                saved = true;
            }
        }
    }
}
