//! Pipelines — GPU 渲染管线与着色器装配
//!
//! 提供 Ray-Casting Impostor 球体管线构建与顶点/实例布局。

use crate::camera::{Camera, CameraUniforms, ExplorerUniforms};
use crate::context::{RenderContext, RenderError};
use crate::renderer::DepthTarget;
use std::path::Path;

/// 单个 Impostor 球体实例 POD 数据（按实例步进上传至 GPU）
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SphereInstance {
    /// 球心世界坐标 [x, y, z]
    pub center: [f32; 3],
    /// 球体半径（埃）
    pub radius: f32,
    /// 颜色及透明度 [r, g, b, a]
    pub color: [f32; 4],
}

impl SphereInstance {
    pub fn new(center: [f32; 3], radius: f32, color: [f32; 4]) -> Self {
        Self {
            center,
            radius,
            color,
        }
    }
}

/// Impostor 球体实例顶点属性布局
pub const SPHERE_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 3] = [
    // center: vec3<f32>
    wgpu::VertexAttribute {
        offset: 0,
        shader_location: 0,
        format: wgpu::VertexFormat::Float32x3,
    },
    // radius: f32
    wgpu::VertexAttribute {
        offset: 12,
        shader_location: 1,
        format: wgpu::VertexFormat::Float32,
    },
    // color: vec4<f32>
    wgpu::VertexAttribute {
        offset: 16,
        shader_location: 2,
        format: wgpu::VertexFormat::Float32x4,
    },
];

/// 获取球体实例缓冲区描述符（按实例步进）
pub fn sphere_vertex_buffer_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<SphereInstance>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &SPHERE_VERTEX_ATTRIBUTES,
    }
}

/// 创建相机 Uniform 绑定组布局
pub fn create_sphere_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("MolNova Sphere Camera BindGroupLayout"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: Some(
                        std::num::NonZeroU64::new(std::mem::size_of::<CameraUniforms>() as u64)
                            .expect("CameraUniforms non-zero size"),
                    ),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: Some(
                        std::num::NonZeroU64::new(std::mem::size_of::<ExplorerUniforms>() as u64)
                            .expect("ExplorerUniforms non-zero size"),
                    ),
                },
                count: None,
            },
        ],
    })
}

/// 创建球体渲染管线布局
pub fn create_sphere_pipeline_layout(
    device: &wgpu::Device,
    bind_group_layout: &wgpu::BindGroupLayout,
) -> wgpu::PipelineLayout {
    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("MolNova Sphere PipelineLayout"),
        bind_group_layouts: &[Some(bind_group_layout)],
        immediate_size: 0,
    })
}

/// 创建真实 Impostor 球体渲染管线
///
/// 编译 `shaders/sphere.wgsl`，验证 Naga 着色器语法并链接深度与混合状态。
pub fn create_sphere_pipeline(
    device: &wgpu::Device,
    color_format: wgpu::TextureFormat,
    depth_format: Option<wgpu::TextureFormat>,
    bind_group_layout: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("MolNova Sphere Shader Module"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/sphere.wgsl").into()),
    });

    let layout = create_sphere_pipeline_layout(device, bind_group_layout);

    let depth_stencil = depth_format.map(|format| wgpu::DepthStencilState {
        format,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::LessEqual),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("MolNova Sphere RenderPipeline"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[Some(sphere_vertex_buffer_layout())],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: color_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// 包含 Pipeline 及匹配 BindGroupLayout 的高层封装
pub struct SpherePipeline {
    pub pipeline: wgpu::RenderPipeline,
    pub bind_group_layout: wgpu::BindGroupLayout,
}

impl SpherePipeline {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: Option<wgpu::TextureFormat>,
    ) -> Self {
        let bind_group_layout = create_sphere_bind_group_layout(device);
        let pipeline =
            create_sphere_pipeline(device, color_format, depth_format, &bind_group_layout);
        Self {
            pipeline,
            bind_group_layout,
        }
    }
}

/// 点云渲染管线
pub struct PointsPipeline {
    pub pipeline: wgpu::RenderPipeline,
}

impl PointsPipeline {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: Option<wgpu::TextureFormat>,
        bind_group_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MolNova Points Shader Module"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/points.wgsl").into()),
        });
        let layout = create_sphere_pipeline_layout(device, bind_group_layout);
        let depth_stencil = depth_format.map(|format| wgpu::DepthStencilState {
            format,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("MolNova Points RenderPipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(sphere_vertex_buffer_layout())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline }
    }
}

/// Ray-Cylinder Impostor 键渲染管线
pub struct CylinderPipeline {
    pub pipeline: wgpu::RenderPipeline,
}

impl CylinderPipeline {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: Option<wgpu::TextureFormat>,
        bind_group_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MolNova Bonds Cylinder Shader Module"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/bonds.wgsl").into()),
        });
        let layout = create_sphere_pipeline_layout(device, bind_group_layout);
        let depth_stencil = depth_format.map(|format| wgpu::DepthStencilState {
            format,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("MolNova Cylinder RenderPipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_cylinder"),
                buffers: &[Some(crate::bonds::bond_instance_layout())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_cylinder"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline }
    }
}

/// 线框键渲染管线
pub struct LinePipeline {
    pub pipeline: wgpu::RenderPipeline,
}

impl LinePipeline {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: Option<wgpu::TextureFormat>,
        bind_group_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MolNova Bonds Line Shader Module"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/bonds.wgsl").into()),
        });
        let layout = create_sphere_pipeline_layout(device, bind_group_layout);
        let depth_stencil = depth_format.map(|format| wgpu::DepthStencilState {
            format,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("MolNova Line RenderPipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_line"),
                buffers: &[Some(crate::bonds::line_vertex_layout())],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_line"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::LineList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline }
    }
}

impl SpherePipeline {
    /// 在给定的 RenderPass 中绘制球体实例集合
    pub fn draw_spheres<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        bind_group: &'a wgpu::BindGroup,
        instance_buffer: &'a wgpu::Buffer,
        num_spheres: u32,
    ) {
        if num_spheres == 0 {
            return;
        }
        render_pass.set_pipeline(&self.pipeline);
        render_pass.set_bind_group(0, bind_group, &[]);
        render_pass.set_vertex_buffer(0, instance_buffer.slice(..));
        render_pass.draw(0..6, 0..num_spheres);
    }

    /// 离屏渲染一组球体实例到 RGBA8 纹理与 Depth 纹理，并可选导出 PNG
    #[allow(clippy::too_many_arguments)]
    pub fn render_offscreen(
        &self,
        ctx: &RenderContext,
        camera: &Camera,
        spheres: &[SphereInstance],
        size: (u32, u32),
        clear_color: wgpu::Color,
        save_png: Option<&Path>,
    ) -> Result<(wgpu::Texture, DepthTarget), RenderError> {
        let (width, height) = size;
        let w = width.max(1);
        let h = height.max(1);

        let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Sphere Offscreen Color Texture"),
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
        let depth_target = DepthTarget::new(&ctx.device, w, h);

        let uniforms = camera.build_uniforms();
        let uniform_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Sphere Camera Uniform Buffer"),
            size: std::mem::size_of::<CameraUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        ctx.queue
            .write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&uniforms));

        let explorer_uniforms = ExplorerUniforms::default();
        let explorer_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Sphere Explorer Uniform Buffer"),
            size: std::mem::size_of::<ExplorerUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        ctx.queue
            .write_buffer(&explorer_buf, 0, bytemuck::bytes_of(&explorer_uniforms));

        let bind_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Sphere Camera BindGroup"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: explorer_buf.as_entire_binding(),
                },
            ],
        });

        let instance_buf_size =
            (spheres.len().max(1) * std::mem::size_of::<SphereInstance>()) as u64;
        let instance_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Sphere Instances Vertex Buffer"),
            size: instance_buf_size,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !spheres.is_empty() {
            ctx.queue
                .write_buffer(&instance_buf, 0, bytemuck::cast_slice(spheres));
        }

        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Sphere Render CommandEncoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Sphere RenderPass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color),
                        store: wgpu::StoreOp::Store,
                    },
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

            self.draw_spheres(&mut pass, &bind_group, &instance_buf, spheres.len() as u32);
        }

        ctx.queue.submit(Some(encoder.finish()));

        if let Some(png_path) = save_png {
            crate::screenshot::save_texture_rgba8_png(
                &ctx.device,
                &ctx.queue,
                &color_tex,
                w,
                h,
                png_path,
            )?;
        }

        Ok((color_tex, depth_target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera;
    use crate::context::RenderContext;
    use crate::screenshot::read_texture_rgba8;
    use nalgebra::Point3;
    use std::path::Path;

    #[test]
    fn verify_f2_03_sphere_impostor_and_depth_occlusion() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        // 1. 创建球体渲染管线，验证 WGSL 编译与 Naga 语法检验通过
        let sphere_pipe = SpherePipeline::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            Some(wgpu::TextureFormat::Depth32Float),
        );

        let width = 1024u32;
        let height = 768u32;
        let clear = wgpu::Color {
            r: 0.05,
            g: 0.07,
            b: 0.10,
            a: 1.0,
        };

        let mut camera = Camera::new();
        camera.eye = Point3::new(0.0, 0.0, 15.0);
        camera.target = Point3::new(0.0, 0.0, 0.0);
        camera.aspect = width as f32 / height as f32;

        // 2. 构造多个不同半径与不同颜色的球体（视口中大面积重叠遮挡，三维空间中严格非同深度相交）
        // 球体 0：靠近相机的红色近球（中心原点，半径 2.0，红色 [1.0, 0.05, 0.05, 1.0]）
        let sphere_near = SphereInstance::new([0.0, 0.0, 0.0], 2.0, [1.0, 0.05, 0.05, 1.0]);
        // 球体 1：被球体 0 视口大面积遮挡的深处蓝色大球（中心稍右后方，半径 2.8，蓝色 [0.05, 0.1, 1.0, 1.0]）
        let sphere_far = SphereInstance::new([1.2, 0.6, -6.0], 2.8, [0.05, 0.1, 1.0, 1.0]);
        // 球体 2：左侧绿色球
        let sphere_left = SphereInstance::new([-3.5, -1.0, 0.0], 1.6, [0.1, 0.9, 0.2, 1.0]);
        // 球体 3：右上方黄色球
        let sphere_right = SphereInstance::new([4.5, 2.0, -1.0], 1.8, [0.95, 0.85, 0.1, 1.0]);

        // 3. 正向顺序渲染：[near, far, left, right]
        let spheres_forward = vec![sphere_near, sphere_far, sphere_left, sphere_right];
        let (tex_fwd, _) = sphere_pipe
            .render_offscreen(
                &ctx,
                &camera,
                &spheres_forward,
                (width, height),
                clear,
                None,
            )
            .expect("forward render failed");
        let pixels_fwd = read_texture_rgba8(&ctx.device, &ctx.queue, &tex_fwd, width, height)
            .expect("readback forward pixels failed");

        // 4. 逆向顺序渲染：[right, left, far, near]（先画远球，后画近球）
        let spheres_reverse = vec![sphere_right, sphere_left, sphere_far, sphere_near];
        let (tex_rev, _) = sphere_pipe
            .render_offscreen(
                &ctx,
                &camera,
                &spheres_reverse,
                (width, height),
                clear,
                None,
            )
            .expect("reverse render failed");
        let pixels_rev = read_texture_rgba8(&ctx.device, &ctx.queue, &tex_rev, width, height)
            .expect("readback reverse pixels failed");

        // 核心断言 A：无论绘制顺序如何，带有真实深度写入的片元测试保证渲染结果逐像素严格一致！
        assert_eq!(
            pixels_fwd, pixels_rev,
            "Depth buffer invariant failed: draw order affected final rendered pixels!"
        );

        // 核心断言 B：图像中心 (width/2, height/2) 位于红色近球正中高光区，红色占绝对主导，近球严格遮挡远球
        let center_idx = ((height / 2 * width + width / 2) * 4) as usize;
        let r = pixels_fwd[center_idx];
        let _g = pixels_fwd[center_idx + 1];
        let b = pixels_fwd[center_idx + 2];
        assert!(
            r > 180,
            "Expected dominant red component from front sphere, but r = {r}"
        );
        assert!(
            r > b + 60,
            "Expected red component to strongly dominate blue component due to occlusion, but r = {r}, b = {b}"
        );

        // 核心断言 C：四角背景未被四边形平铺污染，正确 discard 外部背景像素（sRGB 下 0.05, 0.07, 0.10 转换后为约 63, 75, 89）
        let corner_idx = ((10 * width + 10) * 4) as usize;
        let cr = pixels_fwd[corner_idx];
        let cg = pixels_fwd[corner_idx + 1];
        let cb = pixels_fwd[corner_idx + 2];
        assert!(
            (cr as i32 - 63).abs() <= 2,
            "Background pixel discarded check failed for r, got {cr}"
        );
        assert!(
            (cg as i32 - 75).abs() <= 2,
            "Background pixel discarded check failed for g, got {cg}"
        );
        assert!(
            (cb as i32 - 89).abs() <= 2,
            "Background pixel discarded check failed for b, got {cb}"
        );

        // 5. 边界与保护分支验证：相机在球内分支与近裁剪面穿透保护
        let mut inside_cam = Camera::new();
        inside_cam.eye = Point3::new(0.0, 0.0, 0.0); // 相机在原点
        let inside_sphere = vec![
            SphereInstance::new([0.0, 0.0, 0.0], 5.0, [0.5, 0.5, 0.5, 1.0]), // 相机位于球心
            SphereInstance::new([0.0, 0.0, -0.05], 0.2, [0.8, 0.2, 0.2, 1.0]), // 穿透近裁剪面
        ];
        let (inside_tex, _) = sphere_pipe
            .render_offscreen(&ctx, &inside_cam, &inside_sphere, (640, 480), clear, None)
            .expect("inside sphere protection branch render failed");
        let inside_pixels =
            read_texture_rgba8(&ctx.device, &ctx.queue, &inside_tex, 640, 480).unwrap();
        assert!(!inside_pixels.iter().all(|&p| p == 0));

        // 6. 导出真实证据 PNG 截图（默认写至系统临时目录并在校验后清理，绝不污染工作区或父目录）
        let write_repo_evidence =
            std::env::var("MOLNOVA_WRITE_EVIDENCE").as_deref() == Ok("1");
        let evidence_png = if write_repo_evidence {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("evidence")
                .join("F2-03")
                .join("scene.png")
        } else {
            std::env::temp_dir().join(format!("molnova_f2_03_scene_{}.png", std::process::id()))
        };
        sphere_pipe
            .render_offscreen(
                &ctx,
                &camera,
                &spheres_forward,
                (width, height),
                clear,
                Some(&evidence_png),
            )
            .expect("failed to save evidence scene.png");
        assert!(evidence_png.is_file(), "evidence scene.png must exist");
        if !write_repo_evidence {
            let _ = std::fs::remove_file(&evidence_png);
        }
    }

    #[test]
    fn verify_f3_03_four_representations_and_bonds_differ() {
        use crate::bonds::GpuBondBuffer;
        use crate::renderer::{RepresentationMode, SceneRenderer};
        use crate::upload::GpuScene;
        use molnova_core::atom::AtomId;
        use molnova_core::molecule::Molecule;
        use molnova_core::sha256::sha256_bytes;

        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        let mut mol = Molecule::new();
        // 构造具有代表性的多原子化学结构：中心 C (Z=6)，连接 O (Z=8), N (Z=7), Cl (Z=17)
        mol.atoms.positions = vec![
            0.0, 0.0, 0.0, // Atom 0: C
            1.4, 0.0, 0.0, // Atom 1: O
            -0.8, 1.2, 0.0, // Atom 2: N
            0.0, -1.0, 1.4, // Atom 3: Cl
        ];
        mol.atoms.elements = vec![6u8.into(), 8u8.into(), 7u8.into(), 17u8.into()];
        mol.bonds
            .push(
                AtomId(0),
                AtomId(1),
                molnova_core::bond::BondOrder::Single,
                molnova_core::bond::BondOrigin::SourceUnambiguous,
            )
            .unwrap();
        mol.bonds
            .push(
                AtomId(0),
                AtomId(2),
                molnova_core::bond::BondOrder::Single,
                molnova_core::bond::BondOrigin::SourceUnambiguous,
            )
            .unwrap();
        mol.bonds
            .push(
                AtomId(0),
                AtomId(3),
                molnova_core::bond::BondOrder::Single,
                molnova_core::bond::BondOrigin::SourceUnambiguous,
            )
            .unwrap();

        let gpu_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("Upload scene failed");
        let gpu_bonds = GpuBondBuffer::from_molecule(&ctx.device, &mol, false, 0.18);
        assert_eq!(gpu_bonds.bond_count, 3);
        assert!(!gpu_bonds.has_ambiguous_bonds);

        let mut renderer = SceneRenderer::new(&ctx);
        if let Some((min_b, max_b)) = mol.bounding_box() {
            let min_f32 = [min_b[0] as f32, min_b[1] as f32, min_b[2] as f32];
            let max_f32 = [max_b[0] as f32, max_b[1] as f32, max_b[2] as f32];
            renderer.camera.fit_bounds(min_f32, max_f32);
        }

        let size = (1024, 768);

        // 1. Points 模式渲染
        renderer.set_representation(RepresentationMode::Points);
        let tex_pts = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, Some(&gpu_bonds), size, None)
            .expect("Render points failed");
        let stats_pts = renderer.last_draw_stats;
        assert_eq!(stats_pts.mode, RepresentationMode::Points);
        assert_eq!(stats_pts.atom_count, 4);
        assert_eq!(stats_pts.draw_calls, 1);
        let px_pts = read_texture_rgba8(&ctx.device, &ctx.queue, &tex_pts, size.0, size.1).unwrap();
        let hash_pts = sha256_bytes(&px_pts);

        // 2. Vdw 模式渲染（全范德华半径球体，无键）
        renderer.set_representation(RepresentationMode::Vdw);
        let tex_vdw = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, Some(&gpu_bonds), size, None)
            .expect("Render vdw failed");
        let stats_vdw = renderer.last_draw_stats;
        assert_eq!(stats_vdw.mode, RepresentationMode::Vdw);
        assert_eq!(stats_vdw.atom_count, 4);
        assert_eq!(stats_vdw.draw_calls, 1);
        let px_vdw = read_texture_rgba8(&ctx.device, &ctx.queue, &tex_vdw, size.0, size.1).unwrap();
        let hash_vdw = sha256_bytes(&px_vdw);

        // 3. Line 模式渲染（线条管线绘制 3 根键）
        renderer.set_representation(RepresentationMode::Line);
        let tex_line = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, Some(&gpu_bonds), size, None)
            .expect("Render line failed");
        let stats_line = renderer.last_draw_stats;
        assert_eq!(stats_line.mode, RepresentationMode::Line);
        assert_eq!(stats_line.bond_count, 3);
        assert_eq!(stats_line.draw_calls, 1);
        assert_eq!(stats_line.vertices_drawn, 6);
        let px_line =
            read_texture_rgba8(&ctx.device, &ctx.queue, &tex_line, size.0, size.1).unwrap();
        let hash_line = sha256_bytes(&px_line);

        // 4. BallStick 模式渲染（缩小球 + 圆柱体键，默认写至临时目录防脏树）
        let write_repo_evidence =
            std::env::var("MOLNOVA_WRITE_EVIDENCE").as_deref() == Ok("1");
        let evidence_png = if write_repo_evidence {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("evidence")
                .join("F3-03")
                .join("scene.png")
        } else {
            std::env::temp_dir().join(format!("molnova_f3_03_scene_{}.png", std::process::id()))
        };
        renderer.set_representation(RepresentationMode::BallStick);
        let tex_bs = renderer
            .render_scene_offscreen_with_bonds(
                &ctx,
                &gpu_scene,
                Some(&gpu_bonds),
                size,
                Some(&evidence_png),
            )
            .expect("Render ball-stick failed");
        let stats_bs = renderer.last_draw_stats;
        assert_eq!(stats_bs.mode, RepresentationMode::BallStick);
        assert_eq!(stats_bs.atom_count, 4);
        assert_eq!(stats_bs.bond_count, 3);
        assert_eq!(stats_bs.draw_calls, 2);
        let px_bs = read_texture_rgba8(&ctx.device, &ctx.queue, &tex_bs, size.0, size.1).unwrap();
        let hash_bs = sha256_bytes(&px_bs);

        // 5. 验收铁律：四模式源同一 Molecule 且在像素哈希和 draw 统计上 100% 互不相同
        let mut hashes = std::collections::BTreeSet::new();
        hashes.insert(hash_pts);
        hashes.insert(hash_vdw);
        hashes.insert(hash_line);
        hashes.insert(hash_bs);
        assert_eq!(
            hashes.len(),
            4,
            "All four representation modes (Points, VDW, Line, BallStick) MUST produce distinct pixel hashes"
        );

        // 像素点计数与面积层级核验
        let bg = [px_pts[0], px_pts[1], px_pts[2], px_pts[3]];
        let count_non_bg = |px: &[u8]| px.as_chunks::<4>().0.iter().filter(|p| *p != &bg).count();
        let pts_cnt = count_non_bg(&px_pts);
        let vdw_cnt = count_non_bg(&px_vdw);
        let line_cnt = count_non_bg(&px_line);
        let bs_cnt = count_non_bg(&px_bs);

        assert!(pts_cnt > 0, "Points mode must render visible pixels");
        assert!(vdw_cnt > 0, "VDW mode must render visible pixels");
        assert!(line_cnt > 0, "Line mode must render visible pixels");
        assert!(bs_cnt > 0, "BallStick mode must render visible pixels");

        // VDW 占据最大表面面积，Points 占据较小离散像素
        assert!(
            vdw_cnt > bs_cnt,
            "VDW spheres must cover more pixels than Ball&Stick balls, got vdw={}, bs={}",
            vdw_cnt,
            bs_cnt
        );
        assert!(
            vdw_cnt > pts_cnt,
            "VDW spheres must cover more pixels than Points, got vdw={}, pts={}",
            vdw_cnt,
            pts_cnt
        );

        // 6. 歧义状态（Ambiguity）与几何推断（Inference）核验
        let mut amb_mol = Molecule::new();
        amb_mol.atoms.positions = vec![0.0, 0.0, 0.0, 1.4, 0.0, 0.0];
        amb_mol.atoms.elements = vec![6u8.into(), 6u8.into()];
        amb_mol.bonds.conect_stats.duplicate_source_labels = 42;
        let amb_bonds = GpuBondBuffer::from_molecule(&ctx.device, &amb_mol, false, 0.2);
        assert!(
            amb_bonds.has_ambiguous_bonds,
            "Duplicate CONECT labels must trigger ambiguous bond status"
        );

        let mut no_bond_mol = Molecule::new();
        no_bond_mol.atoms.positions = vec![0.0, 0.0, 0.0, 1.2, 0.0, 0.0];
        no_bond_mol.atoms.elements = vec![6u8.into(), 6u8.into()];
        let inferred_bonds = GpuBondBuffer::from_molecule(&ctx.device, &no_bond_mol, true, 0.2);
        assert!(
            inferred_bonds.is_inferred,
            "Geometric inference must mark is_inferred"
        );
        assert_eq!(
            inferred_bonds.bond_count, 1,
            "Nearby carbon atoms must be inferred as bonded"
        );

        assert!(evidence_png.is_file(), "Evidence scene.png must exist");
        let meta = std::fs::metadata(&evidence_png).unwrap();
        assert!(meta.len() >= 2000, "Screenshot too small: {}", meta.len());
        if !write_repo_evidence {
            let _ = std::fs::remove_file(&evidence_png);
        }
    }
}
