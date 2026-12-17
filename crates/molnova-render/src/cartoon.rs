//! Cartoon / Ribbon & Trace Backbone Rendering Pipeline (F6-02 / P5-07)
//!
//! 蛋白骨架带状、折叠片箭头、管状与 CA Trace 路径生成与渲染：
//! - Alpha 螺旋：平滑椭圆厚带状 (Helix Ribbon)
//! - Beta 折叠：宽平整带状，并在 C-端以立体 3D 箭头收尾 (Sheet Ribbon with Arrow)
//! - 卷曲/转折：平滑连续三维圆管 (Coil / Loop Tube)
//! - Trace 路径：沿 CA 骨架的均匀连续圆柱样条管 (`build_trace_mesh`)
//! - 链/iCode 断点隔离：单残基、不同链、非连续残基号或 CA-CA > 5.0 Å 自动断开并封口，绝不生成跨链三角面
//! - 亿级体系 ROI 守卫：大体系仅对蛋白 ROI 重建局部 mesh，禁止全局每帧重建
//! - 与球形原子/键共用同一个 DepthTarget，实现正确深度互掩

use crate::camera::{CameraUniforms, ExplorerUniforms};
use crate::colors::{SELECTION_HIGHLIGHT_COLOR, chain_color};
use bytemuck::{Pod, Zeroable};
use std::f32::consts::PI;
use wgpu::util::DeviceExt;

/// 超过该原子规模的超大体系禁止无 ROI 的全局 CPU Cartoon 重建
pub const LARGE_SCENE_CARTOON_ROI_ATOM_LIMIT: usize = 500_000;

/// 默认最大连续 CA-CA 距离阈值 (Å)
pub const DEFAULT_MAX_CA_GAP_ANGSTROM: f32 = 5.0;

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

/// CPU 细分 LOD 档位（按视角/距离重建局部 mesh）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CartoonLod {
    #[default]
    High,
    Medium,
    Low,
}

impl CartoonLod {
    pub fn tessellation_params(self) -> (usize, usize) {
        match self {
            Self::High => (6, 8),
            Self::Medium => (4, 6),
            Self::Low => (2, 5),
        }
    }

    /// 根据相机到 ROI 中心的距离自动选择 LOD 档位
    pub fn from_camera_distance(distance_angstrom: f32) -> Self {
        if distance_angstrom < 80.0 {
            Self::High
        } else if distance_angstrom < 250.0 {
            Self::Medium
        } else {
            Self::Low
        }
    }
}

/// 蛋白 ROI 三维包围盒（用于亿级体系局部 Cartoon 细分）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CartoonRoiBounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl CartoonRoiBounds {
    pub fn new(min: [f32; 3], max: [f32; 3]) -> Self {
        Self {
            min: [min[0].min(max[0]), min[1].min(max[1]), min[2].min(max[2])],
            max: [min[0].max(max[0]), min[1].max(max[1]), min[2].max(max[2])],
        }
    }

    pub fn contains(&self, p: [f32; 3]) -> bool {
        p[0] >= self.min[0]
            && p[0] <= self.max[0]
            && p[1] >= self.min[1]
            && p[1] <= self.max[1]
            && p[2] >= self.min[2]
            && p[2] <= self.max[2]
    }
}

/// 带链 ID、残基号、iCode 与选中状态的主链导向节点（用于精确断点切分）
#[derive(Debug, Clone, PartialEq)]
pub struct CartoonBackboneNode {
    pub chain_id: String,
    pub chain_index: usize,
    pub res_seq: i32,
    pub icode: char,
    pub pos: [f32; 3],
    pub structure: CartoonStructureType,
    pub is_sheet_end: bool,
    pub color: Option<[f32; 4]>,
    pub selected: bool,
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

/// 生成的 Cartoon / Trace 三维三角网格数据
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

    let v1 = scale(sub(p2, p0), 0.5);
    let v2 = scale(
        add(sub(scale(p0, 2.0), scale(p1, 5.0)), sub(scale(p2, 4.0), p3)),
        0.5,
    );
    let v3 = scale(add(sub(scale(p1, 3.0), p0), sub(p3, scale(p2, 3.0))), 0.5);

    add(add(add(p1, scale(v1, t)), scale(v2, t2)), scale(v3, t3))
}

fn is_icode_continuous(prev_seq: i32, prev_icode: char, curr_seq: i32, curr_icode: char) -> bool {
    if curr_seq == prev_seq + 1 {
        return true;
    }
    if curr_seq == prev_seq && prev_icode != curr_icode {
        // 允许插入码推进：' ' -> 'A' -> 'B' -> ...
        return (prev_icode == ' ' && curr_icode.is_ascii_alphabetic())
            || (prev_icode.is_ascii_alphabetic()
                && curr_icode.is_ascii_alphabetic()
                && (curr_icode as u8) == (prev_icode as u8).saturating_add(1));
    }
    false
}

/// 按链 ID、iCode 连续性与 CA-CA 距离阈值切分连续骨架片段；
/// 单残基片段直接丢弃，严禁跨链或跨断点生成三角面；同时应用链配色与选中高亮。
pub fn segment_backbone_nodes(
    nodes: &[CartoonBackboneNode],
    max_ca_gap_angstrom: f32,
) -> Vec<CartoonSegment> {
    let gap_limit = if max_ca_gap_angstrom.is_finite() && max_ca_gap_angstrom > 0.0 {
        max_ca_gap_angstrom
    } else {
        DEFAULT_MAX_CA_GAP_ANGSTROM
    };

    let mut segments = Vec::new();
    let mut current: Vec<CartoonPoint> = Vec::new();
    let mut prev: Option<&CartoonBackboneNode> = None;

    for node in nodes {
        if !node.pos.iter().all(|v| v.is_finite()) {
            if current.len() >= 2 {
                segments.push(CartoonSegment {
                    points: std::mem::take(&mut current),
                });
            } else {
                current.clear();
            }
            prev = None;
            continue;
        }

        let should_break = match prev {
            None => false,
            Some(p) => {
                p.chain_id != node.chain_id
                    || p.chain_index != node.chain_index
                    || !is_icode_continuous(p.res_seq, p.icode, node.res_seq, node.icode)
                    || length(sub(node.pos, p.pos)) > gap_limit
            }
        };

        if should_break {
            if current.len() >= 2 {
                segments.push(CartoonSegment {
                    points: std::mem::take(&mut current),
                });
            } else {
                current.clear();
            }
        }

        let base_color = node
            .color
            .unwrap_or_else(|| chain_color(node.chain_index as i8, Some(node.chain_id.as_str())));
        let final_color = if node.selected {
            [
                base_color[0] * 0.25 + SELECTION_HIGHLIGHT_COLOR[0] * 0.75,
                base_color[1] * 0.25 + SELECTION_HIGHLIGHT_COLOR[1] * 0.75,
                base_color[2] * 0.25 + SELECTION_HIGHLIGHT_COLOR[2] * 0.75,
                1.0,
            ]
        } else {
            base_color
        };

        current.push(CartoonPoint {
            pos: node.pos,
            structure: node.structure,
            is_sheet_end: node.is_sheet_end,
            color: final_color,
        });
        prev = Some(node);
    }

    if current.len() >= 2 {
        segments.push(CartoonSegment { points: current });
    }

    segments
}

/// 从连续骨架片段构建 3D Cartoon 网格模型（默认 High LOD，向后兼容 F6-02）
pub fn build_cartoon_mesh(segments: &[CartoonSegment]) -> CartoonMesh {
    build_cartoon_mesh_lod(segments, CartoonLod::High)
}

/// 按指定 LOD 档位构建 3D Cartoon 网格（Helix 带状、Sheet 箭头、Coil 圆管）
pub fn build_cartoon_mesh_lod(segments: &[CartoonSegment], lod: CartoonLod) -> CartoonMesh {
    build_extruded_backbone_mesh(segments, lod, None)
}

/// 构建 CA Trace 路径 3D 管状网格（均匀圆形截面，平滑样条穿过主链，跨链不连面）
pub fn build_trace_mesh(segments: &[CartoonSegment], radius: f32, lod: CartoonLod) -> CartoonMesh {
    let r = if radius.is_finite() && radius > 0.05 {
        radius
    } else {
        0.30
    };
    build_extruded_backbone_mesh(segments, lod, Some(r))
}

/// 面向全场景（含亿级体系）的 Cartoon / Trace 局部构建入口：
/// - 超过 `LARGE_SCENE_CARTOON_ROI_ATOM_LIMIT` 时必须提供蛋白 ROI，严禁全局每帧 CPU 重建；
/// - 提供 ROI 时仅对落入 ROI 的连续片段做局部细分，穿出 ROI 时自动断口封盖，避免跨区虚假连面。
pub fn build_cartoon_mesh_for_scene(
    segments: &[CartoonSegment],
    total_scene_atoms: usize,
    roi: Option<CartoonRoiBounds>,
    lod: CartoonLod,
    trace_mode: bool,
) -> Result<CartoonMesh, String> {
    if total_scene_atoms > LARGE_SCENE_CARTOON_ROI_ATOM_LIMIT && roi.is_none() {
        return Err(format!(
            "Refusing global CPU cartoon rebuild for {} atoms (limit {}); provide a protein ROI",
            total_scene_atoms, LARGE_SCENE_CARTOON_ROI_ATOM_LIMIT
        ));
    }

    let clipped: Vec<CartoonSegment>;
    let target_segments: &[CartoonSegment] = if let Some(bounds) = roi {
        clipped = clip_segments_to_roi(segments, bounds);
        &clipped
    } else {
        segments
    };

    if trace_mode {
        Ok(build_trace_mesh(target_segments, 0.30, lod))
    } else {
        Ok(build_cartoon_mesh_lod(target_segments, lod))
    }
}

fn clip_segments_to_roi(
    segments: &[CartoonSegment],
    bounds: CartoonRoiBounds,
) -> Vec<CartoonSegment> {
    let mut out = Vec::new();
    for seg in segments {
        let mut run = Vec::new();
        for pt in &seg.points {
            if bounds.contains(pt.pos) {
                run.push(pt.clone());
            } else {
                if run.len() >= 2 {
                    out.push(CartoonSegment {
                        points: std::mem::take(&mut run),
                    });
                } else {
                    run.clear();
                }
            }
        }
        if run.len() >= 2 {
            out.push(CartoonSegment { points: run });
        }
    }
    out
}

fn build_extruded_backbone_mesh(
    segments: &[CartoonSegment],
    lod: CartoonLod,
    trace_radius: Option<f32>,
) -> CartoonMesh {
    let mut mesh = CartoonMesh::default();
    let (subdivisions, radial_segs) = lod.tessellation_params();

    for seg in segments {
        let pts = &seg.points;
        if pts.len() < 2 {
            continue;
        }

        let n = pts.len();
        let mut ctrl_pts = Vec::with_capacity(n + 2);
        let p_start_ghost = add(pts[0].pos, sub(pts[0].pos, pts[1].pos));
        ctrl_pts.push(p_start_ghost);
        for p in pts {
            ctrl_pts.push(p.pos);
        }
        let p_end_ghost = add(pts[n - 1].pos, sub(pts[n - 1].pos, pts[n - 2].pos));
        ctrl_pts.push(p_end_ghost);

        struct SampleRing {
            center: [f32; 3],
            tangent: [f32; 3],
            normal: [f32; 3],
            binormal: [f32; 3],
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
                subdivisions + 1
            } else {
                subdivisions
            };

            for step in 0..steps {
                let t = (step as f32) / (subdivisions as f32);
                let pos = catmull_rom(p0, p1, p2, p3, t);

                let dt = 0.01f32;
                let pos_next = catmull_rom(p0, p1, p2, p3, (t + dt).min(1.0));
                let pos_prev = catmull_rom(p0, p1, p2, p3, (t - dt).max(0.0));
                let tangent = normalize(sub(pos_next, pos_prev));

                let mut norm = cross(tangent, prev_normal);
                if length(norm) < 1e-4 {
                    norm = cross(tangent, [1.0, 0.0, 0.0]);
                }
                if length(norm) < 1e-4 {
                    norm = cross(tangent, [0.0, 0.0, 1.0]);
                }
                let binormal = normalize(norm);
                let normal = normalize(cross(binormal, tangent));
                prev_normal = normal;

                let (width, thickness) = if let Some(r) = trace_radius {
                    (r * 2.0, r * 2.0)
                } else {
                    let st = if t < 0.5 {
                        pt_curr.structure
                    } else {
                        pt_next.structure
                    };
                    match st {
                        CartoonStructureType::Helix => (2.2, 0.45),
                        CartoonStructureType::Sheet => {
                            if pt_curr.is_sheet_end || (pt_next.is_sheet_end && t > 0.4) {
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
                    }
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
                    width,
                    thickness,
                    color: col,
                });
            }
        }

        if rings.len() < 2 {
            continue;
        }

        let ring_count = rings.len();
        let ring_start_vidx = mesh.vertices.len() as u32;

        for ring in &rings {
            let hw = ring.width * 0.5;
            let ht = ring.thickness * 0.5;

            for r in 0..radial_segs {
                let theta = (r as f32 / radial_segs as f32) * 2.0 * PI;
                let cos_t = theta.cos();
                let sin_t = theta.sin();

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

        for i in 0..ring_count - 1 {
            let r1 = ring_start_vidx + (i * radial_segs) as u32;
            let r2 = ring_start_vidx + ((i + 1) * radial_segs) as u32;

            for r in 0..radial_segs {
                let next_r = ((r + 1) % radial_segs) as u32;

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
        for r in 0..radial_segs {
            let next_r = (r + 1) % radial_segs;
            let v1 = ring_start_vidx + r as u32;
            let v2 = ring_start_vidx + next_r as u32;
            mesh.indices.extend_from_slice(&[first_center_idx, v2, v1]);
        }

        let last_ring_vidx = ring_start_vidx + ((ring_count - 1) * radial_segs) as u32;
        let last_center_idx = mesh.vertices.len() as u32;
        mesh.vertices.push(CartoonVertex {
            position: rings[ring_count - 1].center,
            normal: rings[ring_count - 1].tangent,
            color: rings[ring_count - 1].color,
        });
        for r in 0..radial_segs {
            let next_r = (r + 1) % radial_segs;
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
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<ExplorerUniforms>() as u64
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
                cull_mode: None,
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

/// 执行 Cartoon / Trace 绘制（F6-02 / P5-07 契约公开函数）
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

#[cfg(test)]
mod verify_p5_07_tests {
    use super::*;
    use crate::camera::Camera;
    use crate::context::RenderContext;
    use crate::pipelines::{SphereInstance, SpherePipeline};
    use crate::renderer::DepthTarget;
    use crate::screenshot::{read_texture_rgba8, save_texture_rgba8_png};

    fn build_two_chain_test_nodes() -> Vec<CartoonBackboneNode> {
        let mut nodes = Vec::new();
        // Chain A: Helix (res 1..8) + iCode insertion 8A, 8B + Sheet (res 9..13)
        for i in 0..8 {
            let ang = (i as f32 * 100.0).to_radians();
            nodes.push(CartoonBackboneNode {
                chain_id: "A".to_string(),
                chain_index: 0,
                res_seq: i + 1,
                icode: ' ',
                pos: [2.3 * ang.cos(), 2.3 * ang.sin(), i as f32 * 1.5],
                structure: CartoonStructureType::Helix,
                is_sheet_end: false,
                color: Some([0.92, 0.24, 0.48, 1.0]),
                selected: i == 3 || i == 4,
            });
        }
        // iCode 连续插入 8A, 8B (Coil)
        nodes.push(CartoonBackboneNode {
            chain_id: "A".to_string(),
            chain_index: 0,
            res_seq: 8,
            icode: 'A',
            pos: [3.4, 1.8, 12.2],
            structure: CartoonStructureType::Coil,
            is_sheet_end: false,
            color: Some([0.22, 0.78, 0.72, 1.0]),
            selected: false,
        });
        nodes.push(CartoonBackboneNode {
            chain_id: "A".to_string(),
            chain_index: 0,
            res_seq: 8,
            icode: 'B',
            pos: [5.4, 1.2, 14.5],
            structure: CartoonStructureType::Coil,
            is_sheet_end: false,
            color: Some([0.22, 0.78, 0.72, 1.0]),
            selected: false,
        });
        // Beta-strand res 9..13
        for k in 0..5 {
            let zig = if k % 2 == 0 { 0.8 } else { -0.8 };
            nodes.push(CartoonBackboneNode {
                chain_id: "A".to_string(),
                chain_index: 0,
                res_seq: 9 + k,
                icode: ' ',
                pos: [7.6, zig, 16.5 + k as f32 * 3.3],
                structure: CartoonStructureType::Sheet,
                is_sheet_end: k == 4,
                color: Some([0.95, 0.80, 0.16, 1.0]),
                selected: false,
            });
        }

        // Single-residue Chain S (边界：单残基不得产生任何三角面)
        nodes.push(CartoonBackboneNode {
            chain_id: "S".to_string(),
            chain_index: 1,
            res_seq: 1,
            icode: ' ',
            pos: [22.0, 0.0, 10.0],
            structure: CartoonStructureType::Coil,
            is_sheet_end: false,
            color: None,
            selected: false,
        });

        // Chain B: 远端另一条链 (X >= 35 Å)，验证绝不生成跨链三角面
        for k in 0..6 {
            let zig = if k % 2 == 0 { 0.7 } else { -0.7 };
            nodes.push(CartoonBackboneNode {
                chain_id: "B".to_string(),
                chain_index: 2,
                res_seq: 1 + k,
                icode: ' ',
                pos: [35.0, zig, 4.0 + k as f32 * 3.3],
                structure: CartoonStructureType::Sheet,
                is_sheet_end: k == 5,
                color: None, // 使用 chain_color("B")
                selected: false,
            });
        }

        nodes
    }

    #[test]
    fn verify_p5_07_chain_icode_breaks_single_residue_and_roi_guard() {
        let nodes = build_two_chain_test_nodes();
        let segments = segment_backbone_nodes(&nodes, DEFAULT_MAX_CA_GAP_ANGSTROM);
        // Chain A 完整 1 段 (8 + 2 iCode + 5 = 15 点), Chain S 单残基被过滤, Chain B 完整 1 段 (6 点)
        assert_eq!(
            segments.len(),
            2,
            "Must produce exactly Chain A and Chain B"
        );
        assert_eq!(segments[0].points.len(), 15);
        assert_eq!(segments[1].points.len(), 6);

        // 1. 单残基链必须输出空网格
        let single_seg = segment_backbone_nodes(&nodes[15..16], DEFAULT_MAX_CA_GAP_ANGSTROM);
        assert!(single_seg.is_empty());
        let single_mesh = build_cartoon_mesh(&single_seg);
        assert!(single_mesh.is_empty());

        // 2. 验证不存在任何跨链三角面（Chain A x < 15, Chain B x > 30）
        let high_mesh = build_cartoon_mesh_lod(&segments, CartoonLod::High);
        let med_mesh = build_cartoon_mesh_lod(&segments, CartoonLod::Medium);
        let low_mesh = build_cartoon_mesh_lod(&segments, CartoonLod::Low);
        assert!(high_mesh.indices.len() > med_mesh.indices.len());
        assert!(med_mesh.indices.len() > low_mesh.indices.len());

        for tri in high_mesh.indices.as_chunks::<3>().0 {
            let p0 = high_mesh.vertices[tri[0] as usize].position;
            let p1 = high_mesh.vertices[tri[1] as usize].position;
            let p2 = high_mesh.vertices[tri[2] as usize].position;
            let max_edge = length(sub(p0, p1))
                .max(length(sub(p1, p2)))
                .max(length(sub(p2, p0)));
            assert!(
                max_edge < 6.0,
                "Found cross-chain/cross-gap stretched triangle edge={max_edge:.2} Å"
            );
        }

        // 3. 验证 Trace 路径模式正常产出非空平滑管网格且同样无跨链三角面
        let trace_mesh = build_trace_mesh(&segments, 0.32, CartoonLod::Medium);
        assert!(!trace_mesh.is_empty());
        for tri in trace_mesh.indices.as_chunks::<3>().0 {
            let p0 = trace_mesh.vertices[tri[0] as usize].position;
            let p1 = trace_mesh.vertices[tri[1] as usize].position;
            assert!(length(sub(p0, p1)) < 5.0);
        }

        // 4. 边界：100M 亿级场景禁止无 ROI 的全局重建，提供蛋白 ROI 时仅细分局部区域
        let global_err =
            build_cartoon_mesh_for_scene(&segments, 100_000_000, None, CartoonLod::Medium, false);
        assert!(
            global_err.is_err(),
            "100M scene without ROI must refuse global CPU cartoon rebuild"
        );

        let chain_a_roi = CartoonRoiBounds::new([-10.0, -10.0, -5.0], [15.0, 10.0, 35.0]);
        let roi_mesh = build_cartoon_mesh_for_scene(
            &segments,
            100_000_000,
            Some(chain_a_roi),
            CartoonLod::Medium,
            false,
        )
        .expect("ROI cartoon rebuild for 100M scene must succeed");
        assert!(!roi_mesh.is_empty());
        // 确认 Chain B (x=35) 未被纳入 ROI 网格
        assert!(
            roi_mesh.vertices.iter().all(|v| v.position[0] < 20.0),
            "ROI cartoon must exclude distant Chain B"
        );
    }

    #[test]
    fn verify_p5_07_gpu_cartoon_and_spheres_shared_depth_coexistence() {
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let width = 960u32;
        let height = 540u32;
        let format = wgpu::TextureFormat::Rgba8Unorm;

        // 构造单链蛋白 Cartoon (Helix + Coil + Sheet Arrow) + 共存的元素球 (金属/配体原子)
        let nodes = build_two_chain_test_nodes();
        let segments = segment_backbone_nodes(&nodes[0..15], DEFAULT_MAX_CA_GAP_ANGSTROM);
        let mut cartoon_mesh = build_cartoon_mesh_lod(&segments, CartoonLod::High);
        cartoon_mesh.upload(&ctx.device);

        // 在蛋白骨架周围放置元素球（验证与 Cartoon 共用 DepthTarget 互掩共存）
        let spheres = vec![
            SphereInstance {
                center: [0.0, 0.0, 6.0],
                radius: 1.5,
                color: [0.18, 0.55, 0.98, 1.0],
            },
            SphereInstance {
                center: [5.0, 1.5, 16.0],
                radius: 1.4,
                color: [0.95, 0.30, 0.20, 1.0],
            },
            SphereInstance {
                center: [9.5, 0.0, 24.0],
                radius: 1.6,
                color: [0.25, 0.90, 0.35, 1.0],
            },
        ];
        let sphere_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("p5_07_spheres"),
                contents: bytemuck::cast_slice(&spheres),
                usage: wgpu::BufferUsages::VERTEX,
            });

        let mut camera = Camera::new();
        camera.aspect = width as f32 / height as f32;
        camera.fit_bounds([-4.0, -4.0, -1.0], [12.0, 5.0, 32.0]);
        camera.orbit(0.55, 0.30);
        camera.zoom_factor(1.45);
        let uniforms = camera.build_uniforms();
        let cam_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("p5_07_cam"),
                contents: bytemuck::bytes_of(&uniforms),
                usage: wgpu::BufferUsages::UNIFORM,
            });

        let cartoon_pipe = CartoonPipeline::new(&ctx.device, format, DepthTarget::FORMAT);
        let sphere_pipe = SpherePipeline::new(&ctx.device, format, Some(DepthTarget::FORMAT));

        let exp_buf = ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("p5_07_exp_buf"),
            contents: bytemuck::bytes_of(&ExplorerUniforms::default()),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let cartoon_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("p5_07_cartoon_bg"),
            layout: &cartoon_pipe.bind_group_layout,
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
        let sphere_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("p5_07_sphere_bg"),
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

        let render_once = || -> (wgpu::Texture, Vec<u8>) {
            let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("p5_07_color"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
            let depth = DepthTarget::new(&ctx.device, width, height);

            let mut encoder = ctx
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("p5_07_enc"),
                });
            {
                let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("p5_07_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: 0.06,
                                g: 0.08,
                                b: 0.13,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth.view,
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
                draw_cartoon(&cartoon_pipe, &mut rpass, &cartoon_mesh, &cartoon_bg);
                rpass.set_pipeline(&sphere_pipe.pipeline);
                rpass.set_bind_group(0, &sphere_bg, &[]);
                rpass.set_vertex_buffer(0, sphere_buf.slice(..));
                rpass.draw(0..6, 0..spheres.len() as u32);
            }
            ctx.queue.submit(Some(encoder.finish()));
            let rgba = read_texture_rgba8(&ctx.device, &ctx.queue, &color_tex, width, height)
                .expect("readback P5-07 rgba");
            (color_tex, rgba)
        };

        let (tex1, img1) = render_once();
        let (_tex2, img2) = render_once();

        // 稳定性验证：固定视角连续两帧输出完全一致
        assert_eq!(
            img1, img2,
            "Cartoon + spheres rendering must be deterministic"
        );

        // 统计非背景像素，并分别确认 Cartoon 暖色丝带与蓝色元素球共存可见
        let pixels = img1.as_chunks::<4>().0;
        let non_bg = pixels
            .iter()
            .filter(|px| px[0] > 35 || px[1] > 35 || px[2] > 50)
            .count();
        let warm_cartoon_px = pixels
            .iter()
            .filter(|px| px[0] > 120 && px[0] > px[2])
            .count();
        let blue_sphere_px = pixels
            .iter()
            .filter(|px| px[2] > 120 && px[2] > px[0].saturating_add(40))
            .count();
        assert!(
            non_bg > 4_000 && warm_cartoon_px > 1_000 && blue_sphere_px > 200,
            "Expected substantial cartoon + sphere pixels: non_bg={non_bg}, warm_cartoon={warm_cartoon_px}, blue_sphere={blue_sphere_px}"
        );

        let out_path = std::env::temp_dir().join("molnova_p5_07_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex1, width, height, &out_path)
            .expect("save P5-07 GPU screenshot");
        assert!(out_path.exists());
    }
}
