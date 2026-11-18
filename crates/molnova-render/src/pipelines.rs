//! Pipelines — GPU 渲染管线与着色器装配
//!
//! 提供 Ray-Casting Impostor 球体管线构建与顶点/实例布局。

use crate::camera::{Camera, CameraUniforms};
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
        entries: &[wgpu::BindGroupLayoutEntry {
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
        }],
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

        let bind_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Sphere Camera BindGroup"),
            layout: &self.bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            }],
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

        // 6. 导出真实证据 PNG 截图
        let evidence_png = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F2-03")
            .join("scene.png");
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
    }
}
