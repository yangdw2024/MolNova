//! SSAO (Screen Space Ambient Occlusion) Post-Processing Pass (F6-02)
//!
//! 屏幕空间环境光遮蔽：
//! - 基于 G-Buffer 深度重建观察空间坐标与表面法线
//! - 半球空间采样（16 个采样核心向量，含距离衰减与边缘平滑）
//! - 可通过 `enabled` 参数动态开启/关闭或低端 GPU 自动降级（关闭时原样透传色彩，开销极小）
//! - 后处理不修改任何 3D 世界几何与顶点，不影响原子拾取与几何测量

use crate::camera::Camera;
use bytemuck::{Pod, Zeroable};
use nalgebra::Matrix4;
use wgpu::util::DeviceExt;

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
    pub _pad: [f32; 2],
}

/// 伪随机或低差异半球采样核（16 个采样向量）
fn generate_ssao_kernel() -> [[f32; 4]; 16] {
    let mut kernel = [[0.0f32; 4]; 16];
    for (i, item) in kernel.iter_mut().enumerate() {
        // 使用黄金分割与半球螺旋分布
        let fi = i as f32;
        let theta = (fi * 2.3999632) % (std::f32::consts::PI * 2.0); // 黄金角
        let z = 0.1 + 0.9 * (fi / 16.0); // 半球 z > 0
        let r = (1.0 - z * z).max(0.0).sqrt();
        let x = r * theta.cos();
        let y = r * theta.sin();

        // 缩放：朝核心中心集中
        let scale = 0.1 + 0.9 * ((fi / 16.0) * (fi / 16.0));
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
                // 0: SsaoUniforms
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
                // 1: Color texture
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
                // 2: Depth texture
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
                // 3: Sampler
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
                    blend: None, // 直接写入覆盖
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
            _pad: [0.0, 0.0],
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
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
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
        }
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
            _pad: [0.0, 0.0],
        };

        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::cast_slice(&[uniforms]));
    }
}

/// 执行 SSAO 屏幕空间环境光遮蔽处理（F6-02 契约公开函数）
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
    rpass.draw(0..3, 0..1); // 绘制全屏大三角形
}
