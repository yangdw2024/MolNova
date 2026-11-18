//! Cartoon / Ribbon Backbone Rendering Pipeline (F6-02)
//!
//! 蛋白骨架带状、折叠片箭头与管状模型生成与渲染：
//! - Alpha 螺旋：平滑椭圆/双曲线厚带状 (Helix Ribbon)
//! - Beta 折叠：宽平整带状，并在 C-端以立体 3D 箭头收尾 (Sheet Ribbon with Arrow)
//! - 卷曲/转折：平滑连续三维圆管 (Coil / Loop Tube)
//! - 链断裂边界：断开处自动封口，绝不产生跨链或跨间隙虚假连面
//! - 与球形原子/键共用同一个 DepthTarget，实现正确深度互掩

use crate::camera::CameraUniforms;
use bytemuck::{Pod, Zeroable};
use std::f32::consts::PI;
use wgpu::util::DeviceExt;

/// Cartoon Mesh 顶点格式
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct CartoonVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 4],
}

impl CartoonVertex {
    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<CartoonVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                // position
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x3,
                },
                // normal
                wgpu::VertexAttribute {
                    offset: 12,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x3,
                },
                // color
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        }
    }
}

/// 二级结构视觉类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CartoonStructureType {
    Helix,
    Sheet,
    Coil,
}

/// 骨架导向点
#[derive(Debug, Clone)]
pub struct CartoonPoint {
    pub pos: [f32; 3],
    pub structure: CartoonStructureType,
    pub is_sheet_end: bool,
    pub color: [f32; 4],
}

/// 连续骨架片段
#[derive(Debug, Clone, Default)]
pub struct CartoonSegment {
    pub points: Vec<CartoonPoint>,
}

/// 生成的 Cartoon 三维三角网格数据
#[derive(Debug, Default)]
pub struct CartoonMesh {
    pub vertices: Vec<CartoonVertex>,
    pub indices: Vec<u32>,
    pub vertex_buffer: Option<wgpu::Buffer>,
    pub index_buffer: Option<wgpu::Buffer>,
    pub index_count: u32,
}

impl CartoonMesh {
    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() || self.indices.is_empty()
    }

    /// 上传至 GPU 缓冲区
    pub fn upload(&mut self, device: &wgpu::Device) {
        if self.is_empty() {
            self.vertex_buffer = None;
            self.index_buffer = None;
            self.index_count = 0;
            return;
        }

        self.vertex_buffer = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cartoon_vertex_buffer"),
                contents: bytemuck::cast_slice(&self.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            }),
        );

        self.index_buffer = Some(
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("cartoon_index_buffer"),
                contents: bytemuck::cast_slice(&self.indices),
                usage: wgpu::BufferUsages::INDEX,
            }),
        );

        self.index_count = self.indices.len() as u32;
    }
}

// 向量辅助函数
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn length(a: [f32; 3]) -> f32 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

fn normalize(a: [f32; 3]) -> [f32; 3] {
    let len = length(a);
    if len > 1e-6 {
        [a[0] / len, a[1] / len, a[2] / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Catmull-Rom 样条插值
fn catmull_rom(p0: [f32; 3], p1: [f32; 3], p2: [f32; 3], p3: [f32; 3], t: f32) -> [f32; 3] {
    let t2 = t * t;
    let t3 = t2 * t;

    let _v0 = scale(add(scale(p1, 2.0), sub(p2, p0)), 0.5);
    let v1 = scale(sub(p2, p0), 0.5);
    let v2 = scale(
        add(sub(scale(p0, 2.0), scale(p1, 5.0)), sub(scale(p2, 4.0), p3)),
        0.5,
    );
    let v3 = scale(add(sub(scale(p1, 3.0), p0), sub(p3, scale(p2, 3.0))), 0.5);

    add(
        add(add(scale(p1, 1.0), scale(v1, t)), scale(v2, t2)),
        scale(v3, t3),
    )
}

/// 从连续骨架片段构建 3D Cartoon 网格模型
pub fn build_cartoon_mesh(segments: &[CartoonSegment]) -> CartoonMesh {
    let mut mesh = CartoonMesh::default();
    const SUBDIVISIONS: usize = 6;
    const RADIAL_SEGS: usize = 8;

    for seg in segments {
        let pts = &seg.points;
        if pts.len() < 2 {
            continue;
        }

        let n = pts.len();
        // 构造样条曲线控制点 (前后各镜像一个虚拟点)
        let mut ctrl_pts = Vec::with_capacity(n + 2);
        let p_start_ghost = add(pts[0].pos, sub(pts[0].pos, pts[1].pos));
        ctrl_pts.push(p_start_ghost);
        for p in pts {
            ctrl_pts.push(p.pos);
        }
        let p_end_ghost = add(pts[n - 1].pos, sub(pts[n - 1].pos, pts[n - 2].pos));
        ctrl_pts.push(p_end_ghost);

        // 生成高密度采样点与切线、标架
        struct SampleRing {
            center: [f32; 3],
            tangent: [f32; 3],
            normal: [f32; 3],
            binormal: [f32; 3],
            _structure: CartoonStructureType,
            width: f32,
            thickness: f32,
            color: [f32; 4],
        }

        let mut rings: Vec<SampleRing> = Vec::new();
        let mut prev_normal = [0.0f32, 1.0, 0.0];

        for i in 0..n - 1 {
            let p0 = ctrl_pts[i];
            let p1 = ctrl_pts[i + 1];
            let p2 = ctrl_pts[i + 2];
            let p3 = ctrl_pts[i + 3];

            let pt_curr = &pts[i];
            let pt_next = &pts[i + 1];

            let steps = if i == n - 2 {
                SUBDIVISIONS + 1
            } else {
                SUBDIVISIONS
            };

            for step in 0..steps {
                let t = (step as f32) / (SUBDIVISIONS as f32);
                let pos = catmull_rom(p0, p1, p2, p3, t);

                // 估计切线
                let dt = 0.01f32;
                let pos_next = catmull_rom(p0, p1, p2, p3, (t + dt).min(1.0));
                let tangent = normalize(sub(pos_next, pos));

                // Bishop 标架并行传输，消除扭转
                let mut norm = cross(tangent, prev_normal);
                if length(norm) < 1e-4 {
                    norm = cross(tangent, [1.0, 0.0, 0.0]);
                }
                let binormal = normalize(norm);
                let normal = normalize(cross(binormal, tangent));
                prev_normal = normal;

                let st = if t < 0.5 {
                    pt_curr.structure
                } else {
                    pt_next.structure
                };

                // 几何尺寸计算：
                // Helix: width=2.2, thickness=0.45
                // Sheet: width=2.0 (末端箭头扩展至 3.0 并逐渐汇聚至 0.2), thickness=0.35
                // Coil: width=0.4, thickness=0.4 (圆形管)
                let (width, thickness) = match st {
                    CartoonStructureType::Helix => (2.2, 0.45),
                    CartoonStructureType::Sheet => {
                        if pt_curr.is_sheet_end || (pt_next.is_sheet_end && t > 0.4) {
                            // 箭头锥形过渡
                            let progress = if pt_curr.is_sheet_end {
                                t
                            } else {
                                (t - 0.4) / 0.6
                            };
                            let w = 2.8 * (1.0 - progress).max(0.1);
                            (w, 0.35)
                        } else {
                            (2.0, 0.35)
                        }
                    }
                    CartoonStructureType::Coil => (0.4, 0.4),
                };

                let col = [
                    pt_curr.color[0] * (1.0 - t) + pt_next.color[0] * t,
                    pt_curr.color[1] * (1.0 - t) + pt_next.color[1] * t,
                    pt_curr.color[2] * (1.0 - t) + pt_next.color[2] * t,
                    1.0,
                ];

                rings.push(SampleRing {
                    center: pos,
                    tangent,
                    normal,
                    binormal,
                    _structure: st,
                    width,
                    thickness,
                    color: col,
                });
            }
        }

        if rings.len() < 2 {
            continue;
        }

        // 生成截面圆周环并缝合三角面
        let ring_count = rings.len();
        let ring_start_vidx = mesh.vertices.len() as u32;

        for ring in &rings {
            let hw = ring.width * 0.5;
            let ht = ring.thickness * 0.5;

            for r in 0..RADIAL_SEGS {
                let theta = (r as f32 / RADIAL_SEGS as f32) * 2.0 * PI;
                let cos_t = theta.cos();
                let sin_t = theta.sin();

                // 沿 normal 与 binormal 构建带状/管状轮廓
                let offset = add(
                    scale(ring.binormal, cos_t * hw),
                    scale(ring.normal, sin_t * ht),
                );
                let vpos = add(ring.center, offset);
                let vnorm = normalize(add(scale(ring.binormal, cos_t), scale(ring.normal, sin_t)));

                mesh.vertices.push(CartoonVertex {
                    position: vpos,
                    normal: vnorm,
                    color: ring.color,
                });
            }
        }

        // 缝合环之间的侧面四边形
        for i in 0..ring_count - 1 {
            let r1 = ring_start_vidx + (i * RADIAL_SEGS) as u32;
            let r2 = ring_start_vidx + ((i + 1) * RADIAL_SEGS) as u32;

            for r in 0..RADIAL_SEGS {
                let next_r = ((r + 1) % RADIAL_SEGS) as u32;

                let v0 = r1 + r as u32;
                let v1 = r1 + next_r;
                let v2 = r2 + next_r;
                let v3 = r2 + r as u32;

                mesh.indices.extend_from_slice(&[v0, v1, v2, v0, v2, v3]);
            }
        }

        // 缝合两端端盖 (Cap)
        let first_center_idx = mesh.vertices.len() as u32;
        mesh.vertices.push(CartoonVertex {
            position: rings[0].center,
            normal: scale(rings[0].tangent, -1.0),
            color: rings[0].color,
        });
        for r in 0..RADIAL_SEGS {
            let next_r = (r + 1) % RADIAL_SEGS;
            let v1 = ring_start_vidx + r as u32;
            let v2 = ring_start_vidx + next_r as u32;
            mesh.indices.extend_from_slice(&[first_center_idx, v2, v1]);
        }

        let last_ring_vidx = ring_start_vidx + ((ring_count - 1) * RADIAL_SEGS) as u32;
        let last_center_idx = mesh.vertices.len() as u32;
        mesh.vertices.push(CartoonVertex {
            position: rings[ring_count - 1].center,
            normal: rings[ring_count - 1].tangent,
            color: rings[ring_count - 1].color,
        });
        for r in 0..RADIAL_SEGS {
            let next_r = (r + 1) % RADIAL_SEGS;
            let v1 = last_ring_vidx + r as u32;
            let v2 = last_ring_vidx + next_r as u32;
            mesh.indices.extend_from_slice(&[last_center_idx, v1, v2]);
        }
    }

    mesh
}

/// Cartoon 渲染管线
pub struct CartoonPipeline {
    pub pipeline: wgpu::RenderPipeline,
    pub bind_group_layout: wgpu::BindGroupLayout,
}

impl CartoonPipeline {
    pub fn new(
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cartoon_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/cartoon.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cartoon_camera_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<CameraUniforms>() as u64
                    ),
                },
                count: None,
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cartoon_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("cartoon_render_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(CartoonVertex::desc())],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None, // 双面渲染以确保带状侧面与翻转面正确
                polygon_mode: wgpu::PolygonMode::Fill,
                unclipped_depth: false,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: depth_format,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Self {
            pipeline,
            bind_group_layout,
        }
    }
}

/// 执行 Cartoon 绘制（F6-02 契约公开函数）
pub fn draw_cartoon<'a>(
    pipeline: &'a CartoonPipeline,
    render_pass: &mut wgpu::RenderPass<'a>,
    mesh: &'a CartoonMesh,
    camera_bind_group: &'a wgpu::BindGroup,
) {
    if mesh.is_empty() || mesh.vertex_buffer.is_none() || mesh.index_buffer.is_none() {
        return;
    }

    render_pass.set_pipeline(&pipeline.pipeline);
    render_pass.set_bind_group(0, camera_bind_group, &[]);
    render_pass.set_vertex_buffer(0, mesh.vertex_buffer.as_ref().unwrap().slice(..));
    render_pass.set_index_buffer(
        mesh.index_buffer.as_ref().unwrap().slice(..),
        wgpu::IndexFormat::Uint32,
    );
    render_pass.draw_indexed(0..mesh.index_count, 0, 0..1);
}
