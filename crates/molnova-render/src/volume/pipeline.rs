//! WGSL WBOIT translucent volume and 2D slice rendering pipeline.

use super::*;
use crate::renderer::DepthTarget;
use bytemuck::{Pod, Zeroable};
use molnova_core::volume::VolumeGrid;
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct VolumeSliceVertex {
    pub position: [f32; 3],
    pub uv: [f32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct SliceUniforms {
    alpha_scale: f32,
    clip_min_val: f32,
    clip_max_val: f32,
    _pad: f32,
}

/// Weighted Blended OIT 离屏累积与透射率纹理对 (`Rgba16Float` + `Rgba8Unorm`)
pub struct WboitTargets {
    pub accum_tex: wgpu::Texture,
    pub accum_view: wgpu::TextureView,
    pub reveal_tex: wgpu::Texture,
    pub reveal_view: wgpu::TextureView,
    pub bind_group: wgpu::BindGroup,
    pub width: u32,
    pub height: u32,
}

/// GPU 等值面与透明切片渲染管线（支持 Weighted Blended OIT 多层半透明无序合成 + 传统 2-Pass 兼容）
pub struct VolumeRenderPipeline {
    /// Pass 1 (legacy): 仅写深度锁最近外表面（无颜色输出）
    pub iso_depth_pipeline: wgpu::RenderPipeline,
    /// Pass 2 (legacy): 关闭深度写入并按 LessEqual 绘制着色面
    pub iso_pipeline: wgpu::RenderPipeline,
    /// WBOIT Pass A: 只读不透明深度测试 + 双靶加权颜色累积/乘性透射率
    pub wboit_accum_pipeline: wgpu::RenderPipeline,
    /// WBOIT Pass B: 全屏合成到交互视口或离屏透明/实心背景纹理
    pub wboit_compose_pipeline: wgpu::RenderPipeline,
    pub wboit_compose_bind_group_layout: wgpu::BindGroupLayout,
    pub slice_pipeline: wgpu::RenderPipeline,
    pub slice_bind_group_layout: wgpu::BindGroupLayout,
}

impl VolumeRenderPipeline {
    pub fn new(
        device: &wgpu::Device,
        camera_bind_group_layout: &wgpu::BindGroupLayout,
        color_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MolNova Volume Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/volume.wgsl").into()),
        });

        let iso_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("MolNova Volume Iso PipelineLayout"),
            bind_group_layouts: &[Some(camera_bind_group_layout)],
            immediate_size: 0,
        });

        let iso_vertex_buf_layout = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<VolumeMeshVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        })];

        // Pass 1: depth-only prepass to lock the closest outer isosurface layer.
        let iso_depth_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("MolNova Volume Isosurface Depth Prepass"),
            layout: Some(&iso_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_iso"),
                buffers: &iso_vertex_buf_layout,
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_iso"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::empty(),
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DepthTarget::FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        // Pass 2: shaded alpha-blended pass against locked outer depth (no double-layer bleed).
        let iso_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("MolNova Volume Isosurface Pipeline"),
            layout: Some(&iso_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_iso"),
                buffers: &iso_vertex_buf_layout,
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_iso"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DepthTarget::FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let slice_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("MolNova Volume Slice BindGroupLayout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });

        let slice_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("MolNova Volume Slice PipelineLayout"),
            bind_group_layouts: &[
                Some(camera_bind_group_layout),
                Some(&slice_bind_group_layout),
            ],
            immediate_size: 0,
        });

        let slice_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("MolNova Volume Slice Pipeline"),
            layout: Some(&slice_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_slice"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<VolumeSliceVertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            offset: 0,
                            shader_location: 0,
                            format: wgpu::VertexFormat::Float32x3,
                        },
                        wgpu::VertexAttribute {
                            offset: 12,
                            shader_location: 1,
                            format: wgpu::VertexFormat::Float32x2,
                        },
                    ],
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_slice"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DepthTarget::FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let wboit_accum_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("MolNova Volume WBOIT Accum Pipeline"),
            layout: Some(&iso_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_iso"),
                buffers: &iso_vertex_buf_layout,
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_iso_wboit"),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba16Float,
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::One,
                                operation: wgpu::BlendOperation::Add,
                            },
                            alpha: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::One,
                                operation: wgpu::BlendOperation::Add,
                            },
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::Zero,
                                dst_factor: wgpu::BlendFactor::OneMinusSrc,
                                operation: wgpu::BlendOperation::Add,
                            },
                            alpha: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::Zero,
                                dst_factor: wgpu::BlendFactor::OneMinusSrc,
                                operation: wgpu::BlendOperation::Add,
                            },
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                ],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DepthTarget::FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let wboit_compose_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MolNova WBOIT Compose Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/wboit_compose.wgsl").into()),
        });
        let wboit_compose_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("MolNova WBOIT Compose BindGroupLayout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
        let wboit_compose_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("MolNova WBOIT Compose PipelineLayout"),
            bind_group_layouts: &[Some(&wboit_compose_bind_group_layout)],
            immediate_size: 0,
        });
        let wboit_compose_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("MolNova WBOIT Compose Pipeline"),
                layout: Some(&wboit_compose_layout),
                vertex: wgpu::VertexState {
                    module: &wboit_compose_shader,
                    entry_point: Some("vs_wboit_compose"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &wboit_compose_shader,
                    entry_point: Some("fs_wboit_compose"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: color_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });

        Self {
            iso_depth_pipeline,
            iso_pipeline,
            wboit_accum_pipeline,
            wboit_compose_pipeline,
            wboit_compose_bind_group_layout,
            slice_pipeline,
            slice_bind_group_layout,
        }
    }

    /// 创建指定像素尺寸的 WBOIT 中间累积/透射率纹理对
    pub fn create_wboit_targets(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> WboitTargets {
        let w = width.max(1);
        let h = height.max(1);
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let accum_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("MolNova WBOIT Accum Texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let accum_view = accum_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let reveal_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("MolNova WBOIT Reveal Texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let reveal_view = reveal_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("MolNova WBOIT Compose BindGroup"),
            layout: &self.wboit_compose_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&accum_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&reveal_view),
                },
            ],
        });

        WboitTargets {
            accum_tex,
            accum_view,
            reveal_tex,
            reveal_view,
            bind_group,
            width: w,
            height: h,
        }
    }

    /// 使用 Weighted Blended OIT 绘制半透明体数据等值面（解决前后轨道瓣/多层等值面互相深度剔除的硬伤）
    #[allow(clippy::too_many_arguments)]
    pub fn render_mesh_wboit(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        targets: &WboitTargets,
        color_view: &wgpu::TextureView,
        opaque_depth_view: &wgpu::TextureView,
        camera_bind_group: &wgpu::BindGroup,
        mesh: &GpuVolumeMesh,
        viewport_opt: Option<(f32, f32, f32, f32)>,
    ) {
        if mesh.index_count == 0 {
            return;
        }
        {
            let mut accum_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("MolNova WBOIT Accum Pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &targets.accum_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &targets.reveal_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                            store: wgpu::StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: opaque_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some((x, y, w, h)) = viewport_opt {
                accum_pass.set_viewport(x, y, w, h, 0.0, 1.0);
                accum_pass.set_scissor_rect(x as u32, y as u32, w as u32, h as u32);
            }
            accum_pass.set_pipeline(&self.wboit_accum_pipeline);
            accum_pass.set_bind_group(0, camera_bind_group, &[]);
            accum_pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
            accum_pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            accum_pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        }
        {
            let mut compose_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("MolNova WBOIT Compose Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some((x, y, w, h)) = viewport_opt {
                compose_pass.set_viewport(x, y, w, h, 0.0, 1.0);
                compose_pass.set_scissor_rect(x as u32, y as u32, w as u32, h as u32);
            }
            compose_pass.set_pipeline(&self.wboit_compose_pipeline);
            compose_pass.set_bind_group(0, &targets.bind_group, &[]);
            compose_pass.draw(0..3, 0..1);
        }
    }

    /// 上传等值面网格 + 透明切片纹理并在指定 color/depth 靶上完成真实 GPU 绘制
    #[allow(clippy::too_many_arguments)]
    pub fn draw_iso_and_slice(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        camera_bind_group: &wgpu::BindGroup,
        mesh: &IsosurfaceMesh,
        grid: &VolumeGrid,
        slice: &VolumeSliceImage,
        settings: &VolumeRenderSettings,
    ) {
        let iso_verts: Vec<VolumeMeshVertex> = mesh
            .vertices
            .iter()
            .zip(mesh.normals.iter())
            .map(|(&p, &n)| VolumeMeshVertex {
                position: p,
                normal: n,
                color: settings.iso_color,
            })
            .collect();

        let iso_vb = if !iso_verts.is_empty() {
            Some(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Volume Iso VB"),
                    contents: bytemuck::cast_slice(&iso_verts),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
            )
        } else {
            None
        };
        let iso_ib = if !mesh.indices.is_empty() {
            Some(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Volume Iso IB"),
                    contents: bytemuck::cast_slice(&mesh.indices),
                    usage: wgpu::BufferUsages::INDEX,
                }),
            )
        } else {
            None
        };

        // Upload 2D slice RGBA8 texture
        let tex_size = wgpu::Extent3d {
            width: slice.width.max(1),
            height: slice.height.max(1),
            depth_or_array_layers: 1,
        };
        let slice_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Volume Slice Texture"),
            size: tex_size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &slice_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &slice.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(slice.width * 4),
                rows_per_image: Some(slice.height),
            },
            tex_size,
        );
        let slice_view = slice_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let slice_uniform = SliceUniforms {
            alpha_scale: settings.slice_alpha.clamp(0.0, 1.0),
            clip_min_val: slice.min_val,
            clip_max_val: slice.max_val,
            _pad: 0.0,
        };
        let slice_ub = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Volume Slice Uniform"),
            contents: bytemuck::bytes_of(&slice_uniform),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let slice_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Volume Slice BindGroup"),
            layout: &self.slice_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&slice_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: slice_ub.as_entire_binding(),
                },
            ],
        });

        let quad = build_slice_quad(grid, settings.slice_axis, settings.slice_coord);
        let slice_vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Volume Slice Quad VB"),
            contents: bytemuck::cast_slice(&quad),
            usage: wgpu::BufferUsages::VERTEX,
        });

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("MolNova Volume Iso & Slice Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        if let (Some(vb), Some(ib)) = (&iso_vb, &iso_ib) {
            pass.set_bind_group(0, camera_bind_group, &[]);
            pass.set_vertex_buffer(0, vb.slice(..));
            pass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_pipeline(&self.iso_depth_pipeline);
            pass.draw_indexed(0..mesh.indices.len() as u32, 0, 0..1);
            pass.set_pipeline(&self.iso_pipeline);
            pass.draw_indexed(0..mesh.indices.len() as u32, 0, 0..1);
        }

        pass.set_pipeline(&self.slice_pipeline);
        pass.set_bind_group(0, camera_bind_group, &[]);
        pass.set_bind_group(1, &slice_bg, &[]);
        pass.set_vertex_buffer(0, slice_vb.slice(..));
        pass.draw(0..6, 0..1);
    }
}

fn build_slice_quad(grid: &VolumeGrid, axis: SliceAxis, coord_norm: f32) -> [VolumeSliceVertex; 6] {
    let t = coord_norm.clamp(0.0, 1.0) as f64;
    let [nx, ny, nz] = [
        grid.dims[0].saturating_sub(1) as f64,
        grid.dims[1].saturating_sub(1) as f64,
        grid.dims[2].saturating_sub(1) as f64,
    ];
    let pt = |fx: f64, fy: f64, fz: f64| -> [f32; 3] {
        [
            (grid.origin[0]
                + fx * grid.axis_vectors[0][0]
                + fy * grid.axis_vectors[1][0]
                + fz * grid.axis_vectors[2][0]) as f32,
            (grid.origin[1]
                + fx * grid.axis_vectors[0][1]
                + fy * grid.axis_vectors[1][1]
                + fz * grid.axis_vectors[2][1]) as f32,
            (grid.origin[2]
                + fx * grid.axis_vectors[0][2]
                + fy * grid.axis_vectors[1][2]
                + fz * grid.axis_vectors[2][2]) as f32,
        ]
    };

    let (p00, p10, p11, p01) = match axis {
        SliceAxis::X => {
            let x = t * nx;
            (
                pt(x, 0.0, 0.0),
                pt(x, ny, 0.0),
                pt(x, ny, nz),
                pt(x, 0.0, nz),
            )
        }
        SliceAxis::Y => {
            let y = t * ny;
            (
                pt(0.0, y, 0.0),
                pt(nx, y, 0.0),
                pt(nx, y, nz),
                pt(0.0, y, nz),
            )
        }
        SliceAxis::Z => {
            let z = t * nz;
            (
                pt(0.0, 0.0, z),
                pt(nx, 0.0, z),
                pt(nx, ny, z),
                pt(0.0, ny, z),
            )
        }
    };

    [
        VolumeSliceVertex {
            position: p00,
            uv: [0.0, 0.0],
        },
        VolumeSliceVertex {
            position: p10,
            uv: [1.0, 0.0],
        },
        VolumeSliceVertex {
            position: p11,
            uv: [1.0, 1.0],
        },
        VolumeSliceVertex {
            position: p00,
            uv: [0.0, 0.0],
        },
        VolumeSliceVertex {
            position: p11,
            uv: [1.0, 1.0],
        },
        VolumeSliceVertex {
            position: p01,
            uv: [0.0, 1.0],
        },
    ]
}
#[cfg(test)]
mod tests {
    use super::*;

    fn make_grid(dims: [usize; 3], origin: [f64; 3], axes: [[f64; 3]; 3]) -> VolumeGrid {
        let count = dims[0] * dims[1] * dims[2];
        VolumeGrid::new(dims, origin, axes, vec![0.0; count], "slice_quad_test").unwrap()
    }

    #[test]
    fn slice_vertex_and_uniform_layouts_match_shader_contract() {
        assert_eq!(std::mem::size_of::<VolumeSliceVertex>(), 20);
        assert_eq!(std::mem::size_of::<SliceUniforms>(), 16);
        assert_eq!(std::mem::align_of::<SliceUniforms>(), 4);
    }

    #[test]
    fn build_slice_quad_handles_axes_clamping_and_uvs() {
        let grid = make_grid(
            [5, 4, 3],
            [1.0, 2.0, 3.0],
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        );
        let expected_uvs = [
            [0.0, 0.0],
            [1.0, 0.0],
            [1.0, 1.0],
            [0.0, 0.0],
            [1.0, 1.0],
            [0.0, 1.0],
        ];

        // X slice at 0.5 -> x = 1.0 + 0.5 * 4.0 = 3.0
        let qx = build_slice_quad(&grid, SliceAxis::X, 0.5);
        for (v, uv) in qx.iter().zip(expected_uvs) {
            assert!((v.position[0] - 3.0).abs() < 1e-6);
            assert_eq!(v.uv, uv);
        }
        assert_eq!(qx[0].position, [3.0, 2.0, 3.0]);
        assert_eq!(qx[2].position, [3.0, 5.0, 5.0]);

        // Y slice at 0.5 -> y = 2.0 + 0.5 * 3.0 = 3.5
        let qy = build_slice_quad(&grid, SliceAxis::Y, 0.5);
        for v in &qy {
            assert!((v.position[1] - 3.5).abs() < 1e-6);
        }
        assert_eq!(qy[0].position, [1.0, 3.5, 3.0]);
        assert_eq!(qy[2].position, [5.0, 3.5, 5.0]);

        // Z slice clamped at < 0.0 and > 1.0
        let qz_low = build_slice_quad(&grid, SliceAxis::Z, -2.0);
        assert_eq!(qz_low[0].position, [1.0, 2.0, 3.0]);
        assert_eq!(qz_low[2].position, [5.0, 5.0, 3.0]);

        let qz_high = build_slice_quad(&grid, SliceAxis::Z, 5.0);
        assert_eq!(qz_high[0].position, [1.0, 2.0, 5.0]);
        assert_eq!(qz_high[2].position, [5.0, 5.0, 5.0]);
    }

    #[test]
    fn build_slice_quad_supports_triclinic_basis_vectors() {
        let grid = make_grid(
            [3, 3, 3],
            [0.0, 0.0, 0.0],
            [[2.0, 0.0, 0.0], [1.0, 2.0, 0.0], [0.0, 0.5, 3.0]],
        );
        // Z slice at 1.0 -> fz = 2.0, offset = (0.0, 1.0, 6.0)
        let qz = build_slice_quad(&grid, SliceAxis::Z, 1.0);
        assert_eq!(qz[0].position, [0.0, 1.0, 6.0]); // (0, 0, 2)
        assert_eq!(qz[1].position, [4.0, 1.0, 6.0]); // (2, 0, 2)
        assert_eq!(qz[2].position, [6.0, 5.0, 6.0]); // (2, 2, 2)
        assert_eq!(qz[5].position, [2.0, 5.0, 6.0]); // (0, 2, 2)
    }
}
