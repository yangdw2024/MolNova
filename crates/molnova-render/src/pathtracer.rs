//! Pure WGSL `@compute` Analytical BVH Offline Path Tracer (`v4.3.4`)
//!
//! Surpasses traditional rasterized SSAO for 600 DPI publication figures without requiring
//! vendor-specific hardware ray tracing (RTX/OptiX):
//! - Runs on any DX12, Vulkan, Apple Metal, or software Lavapipe/WARP GPU via WebGPU `@compute`
//! - Exact analytical Ray-Sphere and Ray-Cylinder intersections (zero sphere tessellation bloat)
//!   plus Möller–Trumbore translucent volumetric isosurface triangles (ESP / IGMH / Orbitals)
//! - Flat 32-byte binary BVH built in parallel via `rayon`
//! - Soft area-light cast shadows, 2-bounce cosine-weighted diffuse GI/AO, optional thin-lens DoF,
//!   R2 sub-pixel anti-aliasing, and exact straight-alpha transparent background preservation
//! - Chunked 8-SPP batch submission to avoid Windows TDR GPU timeouts at 4K/600 DPI

use crate::bonds::BondInstance;
use crate::camera::{Camera, ProjectionMode};
use crate::context::{RenderContext, RenderError};
use crate::gpu_types::GpuAtom;
use crate::volume::CpuVolumeMesh;
use bytemuck::{Pod, Zeroable};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use wgpu::util::DeviceExt;

const PRIM_SPHERE: u32 = 0;
const PRIM_CYLINDER: u32 = 1;
const PRIM_TRIANGLE: u32 = 2;

const MAT_AO_CHALKY: u32 = 0;
const MAT_GLOSSY: u32 = 1;
const MAT_EDGY_GLASS: u32 = 2;

/// Configuration for offline compute path tracing.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PathTraceConfig {
    /// Total samples per pixel (clamped to `1..=256`; default `64`).
    pub spp: u32,
    /// Diffuse GI bounce depth (`1..=4`; default `2`).
    pub bounces: u32,
    /// Soft area-light angular spread in radians (`0.02..=0.65`; default `0.24`).
    pub light_softness: f32,
    /// Direct key light intensity (default `0.78`).
    pub direct_intensity: f32,
    /// Hemisphere softbox dome intensity (default `0.62`).
    pub ambient_intensity: f32,
    /// Specular strength multiplier (default `0.55`).
    pub specular_strength: f32,
    /// Thin-lens Depth-of-Field aperture radius in Å (`0.0` = sharp pinhole/ortho).
    pub dof_aperture: f32,
    /// Key light azimuth (deg) & elevation (deg) relative to camera view space.
    pub key_light_azimuth_deg: f32,
    pub key_light_elevation_deg: f32,
    /// Use glossy metallic material on opaque atoms instead of matte `AOChalky`.
    pub glossy_atoms: bool,
    /// Transparent background (`Alpha = 0.0` with exact straight-alpha edges).
    pub transparent_bg: bool,
    /// Linear clear RGB used when `transparent_bg == false`.
    pub background_linear_rgb: [f32; 3],
}

impl Default for PathTraceConfig {
    fn default() -> Self {
        Self {
            spp: 64,
            bounces: 2,
            light_softness: 0.24,
            direct_intensity: 0.78,
            ambient_intensity: 0.62,
            specular_strength: 0.55,
            dof_aperture: 0.0,
            key_light_azimuth_deg: 28.0,
            key_light_elevation_deg: 38.0,
            glossy_atoms: false,
            transparent_bg: true,
            background_linear_rgb: [1.0, 1.0, 1.0],
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct PtUniforms {
    cam_origin: [f32; 4],
    cam_forward: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    light_dir: [f32; 4],
    bg_color: [f32; 4],
    env_params: [f32; 4],
    dims_and_seed: [u32; 4],
    counts: [u32; 4],
}

/// Compact 32-byte binary BVH node matching WGSL `BvhNode`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct BvhNode {
    pub aabb_min: [f32; 3],
    pub data0: u32,
    pub aabb_max: [f32; 3],
    pub data1: u32,
}

/// Compact 96-byte per-triangle smooth normal & color attribute table matching WGSL `PtTriAttrib`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct PtTriAttrib {
    pub n0: [f32; 4],
    pub n1: [f32; 4],
    pub n2: [f32; 4],
    pub c0: [f32; 4],
    pub c1: [f32; 4],
    pub c2: [f32; 4],
}

/// Unified 96-byte analytical primitive matching WGSL `PtPrimitive`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct PtPrimitive {
    pub a: [f32; 4],
    pub b: [f32; 4],
    pub c: [f32; 4],
    pub color0: [f32; 4],
    pub color1: [f32; 4],
    pub meta: [u32; 4],
}

impl PtPrimitive {
    pub fn sphere(center: [f32; 3], radius: f32, color_linear: [f32; 4], glossy: bool) -> Self {
        Self {
            a: [center[0], center[1], center[2], radius.max(1e-4)],
            b: [0.0; 4],
            c: [0.0; 4],
            color0: color_linear,
            color1: [0.0; 4],
            meta: [
                PRIM_SPHERE,
                if glossy { MAT_GLOSSY } else { MAT_AO_CHALKY },
                0,
                0,
            ],
        }
    }

    pub fn cylinder(
        p0: [f32; 3],
        p1: [f32; 3],
        radius: f32,
        color0_linear: [f32; 4],
        color1_linear: [f32; 4],
        glossy: bool,
    ) -> Self {
        Self {
            a: [p0[0], p0[1], p0[2], radius.max(1e-4)],
            b: [p1[0], p1[1], p1[2], 0.0],
            c: [0.0; 4],
            color0: color0_linear,
            color1: color1_linear,
            meta: [
                PRIM_CYLINDER,
                if glossy { MAT_GLOSSY } else { MAT_AO_CHALKY },
                0,
                0,
            ],
        }
    }

    pub fn triangle(
        v0: [f32; 3],
        v1: [f32; 3],
        v2: [f32; 3],
        normal: [f32; 3],
        color_linear: [f32; 4],
    ) -> Self {
        Self {
            a: [v0[0], v0[1], v0[2], 0.0],
            b: [v1[0], v1[1], v1[2], 0.0],
            c: [v2[0], v2[1], v2[2], 0.0],
            color0: color_linear,
            color1: [normal[0], normal[1], normal[2], color_linear[3]],
            meta: [PRIM_TRIANGLE, MAT_EDGY_GLASS, 0, 0],
        }
    }

    pub fn triangle_smooth(
        v0: [f32; 3],
        v1: [f32; 3],
        v2: [f32; 3],
        avg_normal: [f32; 3],
        avg_color_linear: [f32; 4],
        attrib_idx: u32,
    ) -> Self {
        Self {
            a: [v0[0], v0[1], v0[2], 0.0],
            b: [v1[0], v1[1], v1[2], 0.0],
            c: [v2[0], v2[1], v2[2], 0.0],
            color0: avg_color_linear,
            color1: [avg_normal[0], avg_normal[1], avg_normal[2], avg_color_linear[3]],
            meta: [PRIM_TRIANGLE, MAT_EDGY_GLASS, attrib_idx, 1],
        }
    }

    pub fn triangle_opaque_smooth(
        v0: [f32; 3],
        v1: [f32; 3],
        v2: [f32; 3],
        avg_normal: [f32; 3],
        avg_color_linear: [f32; 4],
        attrib_idx: u32,
        glossy: bool,
    ) -> Self {
        Self {
            a: [v0[0], v0[1], v0[2], 0.0],
            b: [v1[0], v1[1], v1[2], 0.0],
            c: [v2[0], v2[1], v2[2], 0.0],
            color0: avg_color_linear,
            color1: [avg_normal[0], avg_normal[1], avg_normal[2], avg_color_linear[3]],
            meta: [
                PRIM_TRIANGLE,
                if glossy { MAT_GLOSSY } else { MAT_AO_CHALKY },
                attrib_idx,
                1,
            ],
        }
    }

    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        match self.meta[0] {
            PRIM_SPHERE => {
                let r = self.a[3];
                (
                    [self.a[0] - r, self.a[1] - r, self.a[2] - r],
                    [self.a[0] + r, self.a[1] + r, self.a[2] + r],
                )
            }
            PRIM_CYLINDER => {
                let r = self.a[3];
                (
                    [
                        self.a[0].min(self.b[0]) - r,
                        self.a[1].min(self.b[1]) - r,
                        self.a[2].min(self.b[2]) - r,
                    ],
                    [
                        self.a[0].max(self.b[0]) + r,
                        self.a[1].max(self.b[1]) + r,
                        self.a[2].max(self.b[2]) + r,
                    ],
                )
            }
            _ => (
                [
                    self.a[0].min(self.b[0]).min(self.c[0]) - 1e-4,
                    self.a[1].min(self.b[1]).min(self.c[1]) - 1e-4,
                    self.a[2].min(self.b[2]).min(self.c[2]) - 1e-4,
                ],
                [
                    self.a[0].max(self.b[0]).max(self.c[0]) + 1e-4,
                    self.a[1].max(self.b[1]).max(self.c[1]) + 1e-4,
                    self.a[2].max(self.b[2]).max(self.c[2]) + 1e-4,
                ],
            ),
        }
    }
}

/// CPU-built flat BVH scene ready for GPU compute path tracing.
pub struct PathTraceScene {
    pub nodes: Vec<BvhNode>,
    pub primitives: Vec<PtPrimitive>,
    pub tri_attribs: Vec<PtTriAttrib>,
}

impl PathTraceScene {
    /// Build a BVH directly from rendered atom instances, bond instances, and optional volumetric triangles.
    pub fn from_geometry(
        atoms: &[GpuAtom],
        radius_scale: f32,
        bonds: &[BondInstance],
        volume_mesh: Option<&CpuVolumeMesh>,
        glossy_atoms: bool,
    ) -> Self {
        Self::from_geometry_with_cartoon(atoms, radius_scale, bonds, volume_mesh, None, glossy_atoms)
    }

    /// Build a BVH from atoms, bonds, optional translucent volumetric surface, and optional opaque `CartoonMesh` ribbons.
    pub fn from_geometry_with_cartoon(
        atoms: &[GpuAtom],
        radius_scale: f32,
        bonds: &[BondInstance],
        volume_mesh: Option<&CpuVolumeMesh>,
        cartoon_mesh: Option<&crate::cartoon::CartoonMesh>,
        glossy_atoms: bool,
    ) -> Self {
        let r_scale = radius_scale.max(0.05);
        let vol_tris = volume_mesh.map(|m| m.indices.len() / 3).unwrap_or(0);
        let cart_tris = cartoon_mesh.map(|m| m.indices.len() / 3).unwrap_or(0);
        let mut primitives = Vec::with_capacity(atoms.len() + bonds.len() + vol_tris + cart_tris);
        let mut tri_attribs = Vec::with_capacity(vol_tris + cart_tris);

        for a in atoms {
            if a.radius > 1e-4 && a.color[3] > 0.01 {
                primitives.push(PtPrimitive::sphere(
                    a.position,
                    a.radius * r_scale,
                    a.color,
                    glossy_atoms,
                ));
            }
        }
        for b in bonds {
            if b.radius > 1e-4 && (b.color0[3] > 0.01 || b.color1[3] > 0.01) {
                primitives.push(PtPrimitive::cylinder(
                    b.p0,
                    b.p1,
                    b.radius,
                    b.color0,
                    b.color1,
                    glossy_atoms,
                ));
            }
        }
        if let Some(vm) = volume_mesh {
            for tri in vm.indices.as_chunks::<3>().0 {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if i0 < vm.vertices.len() && i1 < vm.vertices.len() && i2 < vm.vertices.len() {
                    let v0 = vm.vertices[i0];
                    let v1 = vm.vertices[i1];
                    let v2 = vm.vertices[i2];
                    let n = [
                        (v0.normal[0] + v1.normal[0] + v2.normal[0]) / 3.0,
                        (v0.normal[1] + v1.normal[1] + v2.normal[1]) / 3.0,
                        (v0.normal[2] + v1.normal[2] + v2.normal[2]) / 3.0,
                    ];
                    let col = [
                        (v0.color[0] + v1.color[0] + v2.color[0]) / 3.0,
                        (v0.color[1] + v1.color[1] + v2.color[1]) / 3.0,
                        (v0.color[2] + v1.color[2] + v2.color[2]) / 3.0,
                        (v0.color[3] + v1.color[3] + v2.color[3]) / 3.0,
                    ];
                    let attrib_idx = tri_attribs.len() as u32;
                    tri_attribs.push(PtTriAttrib {
                        n0: [v0.normal[0], v0.normal[1], v0.normal[2], 0.0],
                        n1: [v1.normal[0], v1.normal[1], v1.normal[2], 0.0],
                        n2: [v2.normal[0], v2.normal[1], v2.normal[2], 0.0],
                        c0: v0.color,
                        c1: v1.color,
                        c2: v2.color,
                    });
                    primitives.push(PtPrimitive::triangle_smooth(
                        v0.position,
                        v1.position,
                        v2.position,
                        n,
                        col,
                        attrib_idx,
                    ));
                }
            }
        }
        if let Some(cm) = cartoon_mesh {
            for tri in cm.indices.as_chunks::<3>().0 {
                let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                if i0 < cm.vertices.len() && i1 < cm.vertices.len() && i2 < cm.vertices.len() {
                    let v0 = cm.vertices[i0];
                    let v1 = cm.vertices[i1];
                    let v2 = cm.vertices[i2];
                    let n = [
                        (v0.normal[0] + v1.normal[0] + v2.normal[0]) / 3.0,
                        (v0.normal[1] + v1.normal[1] + v2.normal[1]) / 3.0,
                        (v0.normal[2] + v1.normal[2] + v2.normal[2]) / 3.0,
                    ];
                    let col = [
                        (v0.color[0] + v1.color[0] + v2.color[0]) / 3.0,
                        (v0.color[1] + v1.color[1] + v2.color[1]) / 3.0,
                        (v0.color[2] + v1.color[2] + v2.color[2]) / 3.0,
                        1.0,
                    ];
                    let attrib_idx = tri_attribs.len() as u32;
                    tri_attribs.push(PtTriAttrib {
                        n0: [v0.normal[0], v0.normal[1], v0.normal[2], 0.0],
                        n1: [v1.normal[0], v1.normal[1], v1.normal[2], 0.0],
                        n2: [v2.normal[0], v2.normal[1], v2.normal[2], 0.0],
                        c0: [v0.color[0], v0.color[1], v0.color[2], 1.0],
                        c1: [v1.color[0], v1.color[1], v1.color[2], 1.0],
                        c2: [v2.color[0], v2.color[1], v2.color[2], 1.0],
                    });
                    primitives.push(PtPrimitive::triangle_opaque_smooth(
                        v0.position,
                        v1.position,
                        v2.position,
                        n,
                        col,
                        attrib_idx,
                        glossy_atoms,
                    ));
                }
            }
        }

        Self::build_with_attribs(primitives, tri_attribs)
    }

    /// Build flat binary BVH over arbitrary primitives using parallel bounds + recursive median/midpoint splits.
    pub fn build(primitives: Vec<PtPrimitive>) -> Self {
        Self::build_with_attribs(primitives, Vec::new())
    }

    fn build_with_attribs(primitives: Vec<PtPrimitive>, tri_attribs: Vec<PtTriAttrib>) -> Self {
        if primitives.is_empty() {
            return Self {
                nodes: Vec::new(),
                primitives,
                tri_attribs,
            };
        }
        let n = primitives.len();
        let meta: Vec<([f32; 3], [f32; 3], [f32; 3])> = primitives
            .par_iter()
            .map(|p| {
                let (mn, mx) = p.bounds();
                let c = [
                    0.5 * (mn[0] + mx[0]),
                    0.5 * (mn[1] + mx[1]),
                    0.5 * (mn[2] + mx[2]),
                ];
                (mn, mx, c)
            })
            .collect();
        let mut order: Vec<usize> = (0..n).collect();
        let mut nodes = Vec::with_capacity(n * 2);
        build_bvh_recursive(&meta, &mut order, 0, n, 0, &mut nodes);

        let reordered: Vec<PtPrimitive> = order.into_iter().map(|i| primitives[i]).collect();
        Self {
            nodes,
            primitives: reordered,
            tri_attribs,
        }
    }
}

fn build_bvh_recursive(
    meta: &[([f32; 3], [f32; 3], [f32; 3])],
    order: &mut [usize],
    start: usize,
    end: usize,
    depth: usize,
    nodes: &mut Vec<BvhNode>,
) -> u32 {
    let mut bmin = [f32::INFINITY; 3];
    let mut bmax = [f32::NEG_INFINITY; 3];
    let mut cmin = [f32::INFINITY; 3];
    let mut cmax = [f32::NEG_INFINITY; 3];

    for &idx in &order[start..end] {
        let (mn, mx, c) = meta[idx];
        for a in 0..3 {
            bmin[a] = bmin[a].min(mn[a]);
            bmax[a] = bmax[a].max(mx[a]);
            cmin[a] = cmin[a].min(c[a]);
            cmax[a] = cmax[a].max(c[a]);
        }
    }

    let count = end - start;
    let node_idx = nodes.len() as u32;
    if count <= 4 || depth >= 44 {
        nodes.push(BvhNode {
            aabb_min: bmin,
            data0: start as u32,
            aabb_max: bmax,
            data1: count as u32,
        });
        return node_idx;
    }

    let ext = [cmax[0] - cmin[0], cmax[1] - cmin[1], cmax[2] - cmin[2]];
    let axis = if ext[0] >= ext[1] && ext[0] >= ext[2] {
        0
    } else if ext[1] >= ext[2] {
        1
    } else {
        2
    };

    if ext[axis] < 1e-6 {
        let mid = start + count / 2;
        nodes.push(BvhNode {
            aabb_min: bmin,
            data0: 0,
            aabb_max: bmax,
            data1: 0,
        });
        let _left = build_bvh_recursive(meta, order, start, mid, depth + 1, nodes);
        let right = build_bvh_recursive(meta, order, mid, end, depth + 1, nodes);
        nodes[node_idx as usize].data0 = right;
        return node_idx;
    }

    let split_val = 0.5 * (cmin[axis] + cmax[axis]);
    let mut i = start;
    let mut j = end;
    while i < j {
        if meta[order[i]].2[axis] < split_val {
            i += 1;
        } else {
            j -= 1;
            order.swap(i, j);
        }
    }
    let mid = if i == start || i == end {
        start + count / 2
    } else {
        i
    };

    nodes.push(BvhNode {
        aabb_min: bmin,
        data0: 0,
        aabb_max: bmax,
        data1: 0,
    });
    let _left = build_bvh_recursive(meta, order, start, mid, depth + 1, nodes);
    let right = build_bvh_recursive(meta, order, mid, end, depth + 1, nodes);
    nodes[node_idx as usize].data0 = right;
    node_idx
}

/// GPU `@compute` pipeline wrapper for offline path-traced rendering.
pub struct PathTracerPipeline {
    pipeline: wgpu::ComputePipeline,
    bind_group_layout: wgpu::BindGroupLayout,
}

impl PathTracerPipeline {
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("MolNova Compute Path Tracer WGSL"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/pathtrace.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("pathtrace_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(
                            std::mem::size_of::<PtUniforms>() as u64,
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pathtrace_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("pathtrace_compute_pipeline"),
            layout: Some(&layout),
            module: &shader,
            entry_point: Some("cs_pathtrace"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self {
            pipeline,
            bind_group_layout,
        }
    }

    /// Render a `PathTraceScene` to an sRGB straight-alpha RGBA8 buffer (`width * height * 4`).
    ///
    /// Submits in 8-SPP chunks so Windows TDR never triggers on high-res 600 DPI renders.
    pub fn render_rgba8(
        &self,
        ctx: &RenderContext,
        scene: &PathTraceScene,
        camera: &Camera,
        width: u32,
        height: u32,
        cfg: &PathTraceConfig,
    ) -> Result<Vec<u8>, RenderError> {
        let w = width.max(1);
        let h = height.max(1);
        let pixel_count = (w as usize)
            .checked_mul(h as usize)
            .ok_or_else(|| RenderError::Pipeline("Path tracer dimensions overflow".to_string()))?;
        let accum_bytes = (pixel_count as u64)
            .checked_mul(16)
            .ok_or_else(|| RenderError::Pipeline("Path tracer buffer overflow".to_string()))?;
        let max_bind = ctx.device.limits().max_storage_buffer_binding_size;
        if accum_bytes > max_bind {
            return Err(RenderError::Pipeline(format!(
                "Path tracer accumulation buffer ({accum_bytes} B) exceeds GPU storage binding limit ({max_bind} B); reduce resolution."
            )));
        }

        let dummy_node = BvhNode::zeroed();
        let dummy_prim = PtPrimitive::zeroed();
        let dummy_attrib = PtTriAttrib::zeroed();
        let node_slice = if scene.nodes.is_empty() {
            std::slice::from_ref(&dummy_node)
        } else {
            &scene.nodes
        };
        let prim_slice = if scene.primitives.is_empty() {
            std::slice::from_ref(&dummy_prim)
        } else {
            &scene.primitives
        };
        let attrib_slice = if scene.tri_attribs.is_empty() {
            std::slice::from_ref(&dummy_attrib)
        } else {
            &scene.tri_attribs
        };
        let prim_bytes = std::mem::size_of_val(prim_slice) as u64;
        if prim_bytes > max_bind {
            return Err(RenderError::Pipeline(format!(
                "Path tracer primitive buffer ({prim_bytes} B) exceeds GPU storage binding limit ({max_bind} B)."
            )));
        }
        let attrib_bytes = std::mem::size_of_val(attrib_slice) as u64;
        if attrib_bytes > max_bind {
            return Err(RenderError::Pipeline(format!(
                "Path tracer triangle attribute buffer ({attrib_bytes} B) exceeds GPU storage binding limit ({max_bind} B)."
            )));
        }

        let node_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("pathtrace_bvh_nodes"),
                contents: bytemuck::cast_slice(node_slice),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let prim_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("pathtrace_primitives"),
                contents: bytemuck::cast_slice(prim_slice),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let attrib_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("pathtrace_tri_attribs"),
                contents: bytemuck::cast_slice(attrib_slice),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let accum_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pathtrace_accum_rgba32f"),
            size: accum_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback_buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("pathtrace_readback"),
            size: accum_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut cam = camera.clone();
        cam.aspect = w as f32 / h as f32;
        let forward_v = (cam.target - cam.eye).normalize();
        let focal_dist = (cam.target - cam.eye).norm().max(1.0);
        let right_unit = forward_v.cross(&cam.up).normalize();
        let up_unit = right_unit.cross(&forward_v).normalize();
        let is_ortho = matches!(cam.projection, ProjectionMode::Orthographic);

        let (half_w, half_h) = if is_ortho {
            let hh = (focal_dist * (cam.fov_y * 0.5).tan()).max(1e-3);
            (hh * cam.aspect, hh)
        } else {
            let hh = (cam.fov_y * 0.5).tan().max(1e-3);
            (hh * cam.aspect, hh)
        };

        // Transform camera-space light direction into world space
        let az = cfg.key_light_azimuth_deg.to_radians();
        let el = cfg.key_light_elevation_deg.to_radians();
        let lx = el.cos() * az.sin();
        let ly = el.sin();
        let lz = el.cos() * az.cos();
        let world_light = (right_unit * lx + up_unit * ly - forward_v * lz).normalize();

        let total_spp = cfg.spp.clamp(1, 256);
        let max_bounces = cfg.bounces.clamp(1, 4);
        let batch_size = 8u32;

        let mut base_uniforms = PtUniforms {
            cam_origin: [
                cam.eye.x,
                cam.eye.y,
                cam.eye.z,
                if is_ortho { 1.0 } else { 0.0 },
            ],
            cam_forward: [forward_v.x, forward_v.y, forward_v.z, focal_dist],
            cam_right: [
                right_unit.x * half_w,
                right_unit.y * half_w,
                right_unit.z * half_w,
                cfg.dof_aperture.max(0.0),
            ],
            cam_up: [
                up_unit.x * half_h,
                up_unit.y * half_h,
                up_unit.z * half_h,
                cfg.light_softness.clamp(0.01, 0.75),
            ],
            light_dir: [
                world_light.x,
                world_light.y,
                world_light.z,
                cfg.direct_intensity.clamp(0.05, 3.0),
            ],
            bg_color: [
                cfg.background_linear_rgb[0],
                cfg.background_linear_rgb[1],
                cfg.background_linear_rgb[2],
                if cfg.transparent_bg { 1.0 } else { 0.0 },
            ],
            env_params: [
                cfg.ambient_intensity.clamp(0.05, 2.0),
                0.0,
                cfg.specular_strength.clamp(0.0, 2.0),
                0.0,
            ],
            dims_and_seed: [w, h, 0, batch_size],
            counts: [
                scene.nodes.len() as u32,
                scene.primitives.len() as u32,
                max_bounces,
                total_spp,
            ],
        };

        let uniform_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("pathtrace_uniforms"),
                contents: bytemuck::bytes_of(&base_uniforms),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });

        let bind_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pathtrace_bg"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: node_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: prim_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: accum_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: attrib_buf.as_entire_binding(),
                },
            ],
        });

        let wg_x = w.div_ceil(8);
        let wg_y = h.div_ceil(8);
        let mut done_spp = 0u32;
        while done_spp < total_spp {
            let cur_batch = (total_spp - done_spp).min(batch_size);
            base_uniforms.dims_and_seed[2] = done_spp;
            base_uniforms.dims_and_seed[3] = cur_batch;
            ctx.queue
                .write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&base_uniforms));

            let mut encoder =
                ctx.device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("pathtrace_batch_encoder"),
                    });
            {
                let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("pathtrace_compute_pass"),
                    timestamp_writes: None,
                });
                cpass.set_pipeline(&self.pipeline);
                cpass.set_bind_group(0, &bind_group, &[]);
                cpass.dispatch_workgroups(wg_x, wg_y, 1);
            }
            if done_spp + cur_batch >= total_spp {
                encoder.copy_buffer_to_buffer(&accum_buf, 0, &readback_buf, 0, accum_bytes);
            }
            ctx.queue.submit(Some(encoder.finish()));
            done_spp += cur_batch;
        }

        let slice = readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = ctx.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv()
            .map_err(|e| RenderError::Pipeline(format!("pathtrace map channel error: {e}")))?
            .map_err(|e| RenderError::Pipeline(format!("pathtrace buffer map failed: {e}")))?;

        let mapped = slice
            .get_mapped_range()
            .map_err(|e| RenderError::Pipeline(format!("pathtrace get_mapped_range failed: {e}")))?;
        let floats: &[[f32; 4]] = bytemuck::cast_slice(&mapped);

        let inv_spp = 1.0 / (total_spp as f32);
        let mut rgba = vec![0u8; pixel_count * 4];
        rgba.par_chunks_exact_mut(4)
            .zip(floats.par_iter())
            .for_each(|(dst, &[sr, sg, sb, sa])| {
                if cfg.transparent_bg {
                    if sa <= 1e-6 {
                        dst[0] = 0;
                        dst[1] = 0;
                        dst[2] = 0;
                        dst[3] = 0;
                    } else {
                        // Straight-alpha unpremultiplication prevents dark fringe on transparent edges
                        let inv_a = 1.0 / sa;
                        dst[0] = linear_to_srgb_u8(sr * inv_a);
                        dst[1] = linear_to_srgb_u8(sg * inv_a);
                        dst[2] = linear_to_srgb_u8(sb * inv_a);
                        dst[3] = ((sa * inv_spp).clamp(0.0, 1.0) * 255.0).round() as u8;
                    }
                } else {
                    dst[0] = linear_to_srgb_u8(sr * inv_spp);
                    dst[1] = linear_to_srgb_u8(sg * inv_spp);
                    dst[2] = linear_to_srgb_u8(sb * inv_spp);
                    dst[3] = 255;
                }
            });

        drop(mapped);
        readback_buf.unmap();
        Ok(rgba)
    }
}

#[inline]
fn linear_to_srgb_u8(v: f32) -> u8 {
    let x = v.clamp(0.0, 1.0);
    let s = if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// CPU analytical ray-sphere reference oracle (used to verify BVH bounds & intersection tolerances).
pub fn cpu_ray_sphere_hit(ro: [f32; 3], rd: [f32; 3], center: [f32; 3], radius: f32) -> Option<f32> {
    let oc = [ro[0] - center[0], ro[1] - center[1], ro[2] - center[2]];
    let b = oc[0] * rd[0] + oc[1] * rd[1] + oc[2] * rd[2];
    let c = oc[0] * oc[0] + oc[1] * oc[1] + oc[2] * oc[2] - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let sd = disc.sqrt();
    let t0 = -b - sd;
    if t0 > 1e-4 {
        Some(t0)
    } else {
        let t1 = -b + sd;
        (t1 > 1e-4).then_some(t1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colors::srgb_to_linear_rgb;

    #[test]
    fn bvh_build_and_analytical_oracle_accuracy() {
        let prims = vec![
            PtPrimitive::sphere([0.0, 0.0, 0.0], 1.5, srgb_to_linear_rgb(120, 130, 145), false),
            PtPrimitive::sphere([3.0, 0.0, 0.0], 1.5, srgb_to_linear_rgb(220, 60, 60), false),
            PtPrimitive::cylinder(
                [0.0, 0.0, 0.0],
                [3.0, 0.0, 0.0],
                0.3,
                srgb_to_linear_rgb(120, 130, 145),
                srgb_to_linear_rgb(220, 60, 60),
                false,
            ),
        ];
        let scene = PathTraceScene::build(prims);
        assert!(!scene.nodes.is_empty());
        assert_eq!(scene.primitives.len(), 3);

        let t = cpu_ray_sphere_hit([0.0, 0.0, 10.0], [0.0, 0.0, -1.0], [0.0, 0.0, 0.0], 1.5)
            .expect("analytical hit");
        assert!((t - 8.5).abs() < 1e-6);
    }

    #[test]
    fn gpu_compute_pathtracer_transparent_bg_and_soft_crevice_shadow() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };
        let pt = PathTracerPipeline::new(&ctx.device);

        // Two close spheres + bond cylinder -> crevice shadow at center vs bright exposed outer side
        let atoms = vec![
            GpuAtom::new([-1.35, 0.0, 0.0], 1.30, srgb_to_linear_rgb(185, 190, 200)),
            GpuAtom::new([1.35, 0.0, 0.0], 1.30, srgb_to_linear_rgb(185, 190, 200)),
            GpuAtom::new([0.0, 1.85, 0.85], 1.10, srgb_to_linear_rgb(235, 78, 78)),
        ];
        let bonds = vec![BondInstance {
            p0: [-1.35, 0.0, 0.0],
            radius: 0.30,
            p1: [1.35, 0.0, 0.0],
            flags: 0,
            color0: srgb_to_linear_rgb(185, 190, 200),
            color1: srgb_to_linear_rgb(185, 190, 200),
        }];
        let scene = PathTraceScene::from_geometry(&atoms, 1.0, &bonds, None, false);

        let mut cam = Camera::new();
        cam.projection = ProjectionMode::Orthographic;
        cam.aspect = 320.0 / 240.0;
        cam.fit_bounds([-3.0, -2.0, -2.0], [3.0, 3.2, 2.2]);

        let cfg = PathTraceConfig {
            spp: 32,
            bounces: 2,
            transparent_bg: true,
            ..Default::default()
        };
        let rgba = pt
            .render_rgba8(&ctx, &scene, &cam, 320, 240, &cfg)
            .expect("GPU compute pathtrace render");
        assert_eq!(rgba.len(), 320 * 240 * 4);

        // 1. All 4 background corners must be strictly transparent [0, 0, 0, 0]
        for &(x, y) in &[(2usize, 2usize), (317, 2), (2, 237), (317, 237)] {
            let idx = (y * 320 + x) * 4;
            assert_eq!(
                &rgba[idx..idx + 4],
                &[0, 0, 0, 0],
                "transparent corner ({x},{y}) must stay strictly alpha=0"
            );
        }

        // 2. Foreground must have rich tonal variation (bright lit faces + soft occluded crevices)
        let mut fg_lums: Vec<u16> = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] >= 240)
            .map(|p| p[0] as u16 + p[1] as u16 + p[2] as u16)
            .collect();
        assert!(fg_lums.len() > 2_000, "expected substantial visible molecule pixels");
        fg_lums.sort_unstable();
        let p10 = fg_lums[fg_lums.len() / 10];
        let p90 = fg_lums[(fg_lums.len() * 9) / 10];
        assert!(
            p90 > p10 + 90,
            "expected strong soft shadow + GI contrast across molecule (p10={p10}, p90={p90})"
        );
    }

    #[test]
    fn cartoon_triangles_are_indexed_in_bvh_with_finite_bounds() {
        let cm = crate::cartoon::CartoonMesh {
            vertices: vec![
                crate::cartoon::CartoonVertex {
                    position: [0.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    color: [0.2, 0.7, 0.9, 1.0],
                },
                crate::cartoon::CartoonVertex {
                    position: [2.0, 0.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    color: [0.2, 0.7, 0.9, 1.0],
                },
                crate::cartoon::CartoonVertex {
                    position: [0.0, 2.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    color: [0.2, 0.7, 0.9, 1.0],
                },
            ],
            indices: vec![0, 1, 2],
            vertex_buffer: None,
            index_buffer: None,
            index_count: 3,
        };
        let scene = PathTraceScene::from_geometry_with_cartoon(&[], 1.0, &[], None, Some(&cm), false);
        assert_eq!(scene.primitives.len(), 1);
        assert_eq!(scene.tri_attribs.len(), 1);
        assert_eq!(scene.primitives[0].meta[0], PRIM_TRIANGLE);
        assert_eq!(scene.primitives[0].meta[1], MAT_AO_CHALKY);
        let (mn, mx) = scene.primitives[0].bounds();
        assert!(mn.iter().chain(mx.iter()).all(|v| v.is_finite()));
    }
}
