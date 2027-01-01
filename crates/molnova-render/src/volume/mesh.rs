//! Volumetric surface vertex formats, colormaps, Taubin smoothing, and dual-Cube overlap guards.

use super::*;
use bytemuck::{Pod, Zeroable};
use molnova_core::volume::VolumeGrid;
use serde::{Deserialize, Serialize};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct VolumeMeshVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 4],
}

/// 出版级等值面标量映射色带（对标 Multiwfn / VMD ESP 与 RDG/NCI/IRI）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SurfaceColorMap {
    /// ESP 经典蓝-白-红（负电势蓝 -> 中性白 -> 正电势红，对标 VMD BWR）
    #[default]
    BwrEsp,
    /// ESP 反向红-白-蓝（部分化学文献习惯：负电势红 -> 中性白 -> 正电势蓝）
    RwbEsp,
    /// RDG / NCI / IRI / IGMH 经典蓝-绿-红（强吸引蓝 -> 范德华绿 -> 位阻红）
    BgrRdg,
    /// Viridis 感知均匀科学渐变
    Viridis,
}

impl SurfaceColorMap {
    pub const ALL: [Self; 4] = [Self::BwrEsp, Self::RwbEsp, Self::BgrRdg, Self::Viridis];

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::BwrEsp, true) => "BWR 蓝-白-红 (VMD ESP)",
            (Self::BwrEsp, false) => "BWR Blue-White-Red (ESP)",
            (Self::RwbEsp, true) => "RWB 红-白-蓝 (反向 ESP)",
            (Self::RwbEsp, false) => "RWB Red-White-Blue",
            (Self::BgrRdg, true) => "BGR 蓝-绿-红 (RDG/NCI)",
            (Self::BgrRdg, false) => "BGR Blue-Green-Red (RDG)",
            (Self::Viridis, true) => "Viridis 科学渐变",
            (Self::Viridis, false) => "Viridis",
        }
    }

    /// 计算归一化标量 `t ∈ [0, 1]` 对应的 sRGB `[u8; 3]`
    pub fn sample_srgb(self, t: f32) -> [u8; 3] {
        let t = t.clamp(0.0, 1.0);
        let interp = |stops: &[[u8; 3]]| -> [u8; 3] {
            let x = t * (stops.len() - 1) as f32;
            let i = (x.floor() as usize).min(stops.len() - 2);
            let f = x - i as f32;
            let a = stops[i];
            let b = stops[i + 1];
            [
                (a[0] as f32 + (b[0] as f32 - a[0] as f32) * f).round() as u8,
                (a[1] as f32 + (b[1] as f32 - a[1] as f32) * f).round() as u8,
                (a[2] as f32 + (b[2] as f32 - a[2] as f32) * f).round() as u8,
            ]
        };
        match self {
            Self::BwrEsp => interp(&[
                [18, 62, 214],
                [88, 148, 245],
                [248, 250, 252],
                [244, 118, 102],
                [210, 24, 34],
            ]),
            Self::RwbEsp => interp(&[
                [210, 24, 34],
                [244, 118, 102],
                [248, 250, 252],
                [88, 148, 245],
                [18, 62, 214],
            ]),
            Self::BgrRdg => interp(&[
                [12, 68, 232],
                [26, 178, 224],
                [38, 208, 88],
                [242, 206, 36],
                [226, 36, 36],
            ]),
            Self::Viridis => interp(&[
                [68, 1, 84],
                [59, 82, 139],
                [33, 145, 140],
                [94, 201, 98],
                [253, 231, 37],
            ]),
        }
    }
}

/// 在任意世界坐标 `pos`（Å）处对标量场 `grid` 执行三线性插值（支持正交与非正交晶胞基矢）
pub fn sample_grid_world(grid: &VolumeGrid, pos: [f32; 3]) -> f32 {
    let dx = pos[0] as f64 - grid.origin[0];
    let dy = pos[1] as f64 - grid.origin[1];
    let dz = pos[2] as f64 - grid.origin[2];
    let m = grid.axis_vectors;
    // 列向量矩阵 M = [v0, v1, v2]，求解 M * f = d
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[1][0] * (m[0][1] * m[2][2] - m[0][2] * m[2][1])
        + m[2][0] * (m[0][1] * m[1][2] - m[0][2] * m[1][1]);
    if det.abs() < 1e-18 {
        return 0.0;
    }
    let inv_det = 1.0 / det;
    let fx = (dx * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[1][0] * (dy * m[2][2] - dz * m[2][1])
        + m[2][0] * (dy * m[1][2] - dz * m[1][1]))
        * inv_det;
    let fy = (m[0][0] * (dy * m[2][2] - dz * m[2][1])
        - dx * (m[0][1] * m[2][2] - m[0][2] * m[2][1])
        + m[2][0] * (m[0][1] * dz - m[0][2] * dy))
        * inv_det;
    let fz = (m[0][0] * (m[1][1] * dz - m[1][2] * dy)
        - m[1][0] * (m[0][1] * dz - m[0][2] * dy)
        + dx * (m[0][1] * m[1][2] - m[0][2] * m[1][1]))
        * inv_det;
    let [nx, ny, nz] = grid.dims;
    grid.sample_fractional(
        fx.clamp(0.0, (nx - 1) as f64),
        fy.clamp(0.0, (ny - 1) as f64),
        fz.clamp(0.0, (nz - 1) as f64),
    )
}

/// 计算体数据网格在世界坐标系（Å）下的轴对齐包围盒 `(min_xyz, max_xyz)` 并校验无退化
pub fn grid_world_aabb(grid: &VolumeGrid) -> Result<([f64; 3], [f64; 3]), String> {
    let [nx, ny, nz] = grid.dims;
    if nx < 2 || ny < 2 || nz < 2 {
        return Err(format!("Volume grid dims {nx}x{ny}x{nz} too small (require >= 2 per axis)"));
    }
    let sx = (nx - 1) as f64;
    let sy = (ny - 1) as f64;
    let sz = (nz - 1) as f64;
    let v0 = grid.axis_vectors[0];
    let v1 = grid.axis_vectors[1];
    let v2 = grid.axis_vectors[2];

    let mut min_p = [f64::INFINITY; 3];
    let mut max_p = [f64::NEG_INFINITY; 3];
    for ix in [0.0, sx] {
        for iy in [0.0, sy] {
            for iz in [0.0, sz] {
                let p = [
                    grid.origin[0] + ix * v0[0] + iy * v1[0] + iz * v2[0],
                    grid.origin[1] + ix * v0[1] + iy * v1[1] + iz * v2[1],
                    grid.origin[2] + ix * v0[2] + iy * v1[2] + iz * v2[2],
                ];
                if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
                    return Err("Volume grid contains non-finite origin or basis vector".to_string());
                }
                for a in 0..3 {
                    min_p[a] = min_p[a].min(p[a]);
                    max_p[a] = max_p[a].max(p[a]);
                }
            }
        }
    }
    let vol = (max_p[0] - min_p[0]) * (max_p[1] - min_p[1]) * (max_p[2] - min_p[2]);
    if !vol.is_finite() || vol <= 1e-9 {
        return Err("Volume grid world bounding box is degenerate (zero volume)".to_string());
    }
    Ok((min_p, max_p))
}

/// 校验双 Cube 标量映射（如 `density.cub` + `ESP.cub` 或 `dg_inter.cub` + `sl2r.cub`）的世界包围盒重叠度
pub fn verify_dual_cube_overlap(
    surface_grid: &VolumeGrid,
    color_grid: &VolumeGrid,
    min_overlap_ratio: f64,
) -> Result<f64, String> {
    let (s_min, s_max) = grid_world_aabb(surface_grid)?;
    let (c_min, c_max) = grid_world_aabb(color_grid)?;
    let s_vol = (s_max[0] - s_min[0]) * (s_max[1] - s_min[1]) * (s_max[2] - s_min[2]);
    let ix = (s_max[0].min(c_max[0]) - s_min[0].max(c_min[0])).max(0.0);
    let iy = (s_max[1].min(c_max[1]) - s_min[1].max(c_min[1])).max(0.0);
    let iz = (s_max[2].min(c_max[2]) - s_min[2].max(c_min[2])).max(0.0);
    let inter_vol = ix * iy * iz;
    let ratio = (inter_vol / s_vol).clamp(0.0, 1.0);
    let req = min_overlap_ratio.clamp(0.01, 1.0);
    if ratio < req {
        return Err(format!(
            "surface cube AABB ({s_min:.2?}..{s_max:.2?} Å) and color_cube AABB ({c_min:.2?}..{c_max:.2?} Å) overlap ratio {ratio:.3} < required {req:.2}"
        ));
    }
    Ok(ratio)
}

/// CPU 侧已提取并完成线性色彩映射的等值面网格（支持多等值面合并后再单次上传 GPU）
#[derive(Debug, Clone, Default)]
pub struct CpuVolumeMesh {
    pub vertices: Vec<VolumeMeshVertex>,
    pub indices: Vec<u32>,
}

impl CpuVolumeMesh {
    pub fn from_dual_lobe_orbitals(
        grid: &VolumeGrid,
        isovalue: f32,
        pos_srgb: [u8; 3],
        neg_srgb: [u8; 3],
        opacity: f32,
    ) -> Option<Self> {
        let iso = isovalue.abs().max(1e-5);
        let alpha = opacity.clamp(0.08, 1.0);
        let mut pos_lin = crate::colors::srgb_to_linear_rgb(pos_srgb[0], pos_srgb[1], pos_srgb[2]);
        pos_lin[3] = alpha;
        let mut neg_lin = crate::colors::srgb_to_linear_rgb(neg_srgb[0], neg_srgb[1], neg_srgb[2]);
        neg_lin[3] = alpha;

        let mut all_verts = Vec::new();
        let mut all_indices = Vec::new();

        for (val, col) in [(iso, pos_lin), (-iso, neg_lin)] {
            let settings = VolumeRenderSettings {
                isovalue: val,
                ..Default::default()
            };
            let res = extract_isosurface_chunked(
                grid,
                &settings,
                DEFAULT_VOLUME_CHUNK_EDGE,
                DEFAULT_VOLUME_VRAM_BUDGET_BYTES / 2,
                None,
            );
            for (_, mesh) in res.chunks {
                let base = all_verts.len() as u32;
                for (p, n) in mesh.vertices.iter().zip(mesh.normals.iter()) {
                    let nn = if val < 0.0 { [-n[0], -n[1], -n[2]] } else { *n };
                    all_verts.push(VolumeMeshVertex {
                        position: *p,
                        normal: nn,
                        color: col,
                    });
                }
                for idx in mesh.indices {
                    all_indices.push(base + idx);
                }
            }
        }
        if all_verts.is_empty() || all_indices.is_empty() {
            None
        } else {
            let mut out = Self {
                vertices: all_verts,
                indices: all_indices,
            };
            out.smooth_taubin(2, None);
            Some(out)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_mapped_surface(
        surface_grid: &VolumeGrid,
        color_grid: Option<&VolumeGrid>,
        isovalue: f32,
        cmin: f32,
        cmax: f32,
        colormap: SurfaceColorMap,
        solid_srgb: [u8; 3],
        opacity: f32,
    ) -> Option<Self> {
        let alpha = opacity.clamp(0.08, 1.0);
        let settings = VolumeRenderSettings {
            isovalue,
            ..Default::default()
        };
        let res = extract_isosurface_chunked(
            surface_grid,
            &settings,
            DEFAULT_VOLUME_CHUNK_EDGE,
            DEFAULT_VOLUME_VRAM_BUDGET_BYTES,
            None,
        );
        let mut all_verts = Vec::new();
        let mut all_indices = Vec::new();
        let span = (cmax - cmin).abs().max(1e-6);
        let mut solid_lin =
            crate::colors::srgb_to_linear_rgb(solid_srgb[0], solid_srgb[1], solid_srgb[2]);
        solid_lin[3] = alpha;

        for (_, mesh) in res.chunks {
            let base = all_verts.len() as u32;
            for (p, n) in mesh.vertices.iter().zip(mesh.normals.iter()) {
                let col = if let Some(cg) = color_grid {
                    let sv = sample_grid_world(cg, *p);
                    let t = ((sv - cmin) / span).clamp(0.0, 1.0);
                    let rgb = colormap.sample_srgb(t);
                    let mut lin = crate::colors::srgb_to_linear_rgb(rgb[0], rgb[1], rgb[2]);
                    lin[3] = alpha;
                    lin
                } else {
                    solid_lin
                };
                all_verts.push(VolumeMeshVertex {
                    position: *p,
                    normal: *n,
                    color: col,
                });
            }
            for idx in mesh.indices {
                all_indices.push(base + idx);
            }
        }
        if all_verts.is_empty() || all_indices.is_empty() {
            None
        } else {
            let mut out = Self {
                vertices: all_verts,
                indices: all_indices,
            };
            out.smooth_taubin(2, color_grid.map(|cg| (cg, cmin, span, colormap, alpha)));
            Some(out)
        }
    }

    /// Weld coincident Marching Cubes vertices into an indexed mesh, run volume-preserving
    /// Taubin smoothing (`lambda = 0.48, mu = -0.50`, zero shrinkage), recompute smooth
    /// area-weighted vertex normals, and optionally re-sample mapped scalar colors.
    pub fn smooth_taubin(
        &mut self,
        iterations: usize,
        remap_color: Option<(&VolumeGrid, f32, f32, SurfaceColorMap, f32)>,
    ) {
        if self.vertices.is_empty() || self.indices.len() < 3 || iterations == 0 {
            return;
        }
        // Quantized spatial weld key (1e-4 Å precision)
        let mut key_to_id: std::collections::HashMap<(i64, i64, i64), u32> =
            std::collections::HashMap::with_capacity(self.vertices.len() / 2);
        let mut unique_pos: Vec<[f32; 3]> = Vec::with_capacity(self.vertices.len() / 2);
        let mut unique_col: Vec<[f32; 4]> = Vec::with_capacity(self.vertices.len() / 2);
        let mut old_to_new: Vec<u32> = Vec::with_capacity(self.vertices.len());

        for v in &self.vertices {
            let key = (
                (v.position[0] * 10_000.0).round() as i64,
                (v.position[1] * 10_000.0).round() as i64,
                (v.position[2] * 10_000.0).round() as i64,
            );
            let id = match key_to_id.entry(key) {
                std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let nid = unique_pos.len() as u32;
                    unique_pos.push(v.position);
                    unique_col.push(v.color);
                    e.insert(nid);
                    nid
                }
            };
            old_to_new.push(id);
        }

        let nv = unique_pos.len();
        if nv < 4 {
            return;
        }

        let mut new_indices: Vec<u32> = Vec::with_capacity(self.indices.len());
        let mut sum_pos = vec![[0.0f32; 3]; nv];
        let mut deg = vec![0u32; nv];
        for tri in self.indices.as_chunks::<3>().0 {
            let a = old_to_new[tri[0] as usize];
            let b = old_to_new[tri[1] as usize];
            let c = old_to_new[tri[2] as usize];
            if a == b || b == c || a == c {
                continue;
            }
            new_indices.push(a);
            new_indices.push(b);
            new_indices.push(c);
        }
        if new_indices.len() < 3 {
            return;
        }

        // Volume-preserving Taubin smoothing (two-step shrink/inflate pass per iteration)
        let mut tmp_pos = vec![[0.0f32; 3]; nv];
        for _ in 0..iterations {
            for factor in [0.48f32, -0.50f32] {
                sum_pos.fill([0.0; 3]);
                deg.fill(0);
                for tri in new_indices.as_chunks::<3>().0 {
                    let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                    let pa = unique_pos[a];
                    let pb = unique_pos[b];
                    let pc = unique_pos[c];
                    for k in 0..3 {
                        sum_pos[a][k] += pb[k] + pc[k];
                        sum_pos[b][k] += pa[k] + pc[k];
                        sum_pos[c][k] += pa[k] + pb[k];
                    }
                    deg[a] += 2;
                    deg[b] += 2;
                    deg[c] += 2;
                }
                for i in 0..nv {
                    let d = deg[i];
                    if d > 0 {
                        let inv_d = 1.0 / (d as f32);
                        let avg = [
                            sum_pos[i][0] * inv_d,
                            sum_pos[i][1] * inv_d,
                            sum_pos[i][2] * inv_d,
                        ];
                        tmp_pos[i] = [
                            unique_pos[i][0] + factor * (avg[0] - unique_pos[i][0]),
                            unique_pos[i][1] + factor * (avg[1] - unique_pos[i][1]),
                            unique_pos[i][2] + factor * (avg[2] - unique_pos[i][2]),
                        ];
                    } else {
                        tmp_pos[i] = unique_pos[i];
                    }
                }
                std::mem::swap(&mut unique_pos, &mut tmp_pos);
            }
        }

        // Recompute smooth area-weighted vertex normals
        let mut norms = vec![[0.0f32; 3]; nv];
        for tri in new_indices.as_chunks::<3>().0 {
            let (a, b, c) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            let pa = unique_pos[a];
            let pb = unique_pos[b];
            let pc = unique_pos[c];
            let e1 = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
            let e2 = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
            let fn_v = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            for idx in [a, b, c] {
                norms[idx][0] += fn_v[0];
                norms[idx][1] += fn_v[1];
                norms[idx][2] += fn_v[2];
            }
        }

        let smoothed_verts: Vec<VolumeMeshVertex> = (0..nv)
            .into_par_iter()
            .map(|i| {
                let p = unique_pos[i];
                let n = norms[i];
                let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                let unit_n = if len > 1e-8 {
                    [n[0] / len, n[1] / len, n[2] / len]
                } else {
                    [0.0, 0.0, 1.0]
                };
                let col = if let Some((cg, cmin, span, cmap, alpha)) = remap_color {
                    let sv = sample_grid_world(cg, p);
                    let t = ((sv - cmin) / span).clamp(0.0, 1.0);
                    let rgb = cmap.sample_srgb(t);
                    let mut lin = crate::colors::srgb_to_linear_rgb(rgb[0], rgb[1], rgb[2]);
                    lin[3] = alpha;
                    lin
                } else {
                    unique_col[i]
                };
                VolumeMeshVertex {
                    position: p,
                    normal: unit_n,
                    color: col,
                }
            })
            .collect();

        self.vertices = smoothed_verts;
        self.indices = new_indices;
    }

    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        if self.vertices.is_empty() {
            return None;
        }
        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for v in &self.vertices {
            for k in 0..3 {
                mn[k] = mn[k].min(v.position[k]);
                mx[k] = mx[k].max(v.position[k]);
            }
        }
        Some((mn, mx))
    }

    pub fn merge(meshes: &[Self]) -> Option<Self> {
        let total_v: usize = meshes.iter().map(|m| m.vertices.len()).sum();
        let total_i: usize = meshes.iter().map(|m| m.indices.len()).sum();
        if total_v == 0 || total_i == 0 || total_v > u32::MAX as usize {
            return None;
        }
        let mut vertices = Vec::with_capacity(total_v);
        let mut indices = Vec::with_capacity(total_i);
        for m in meshes {
            let base = vertices.len() as u32;
            vertices.extend_from_slice(&m.vertices);
            for &idx in &m.indices {
                indices.push(base.saturating_add(idx));
            }
        }
        Some(Self { vertices, indices })
    }
}

/// 上传到 GPU 的可绘制等值面网格缓冲区（供 `SceneRenderer` 实时半透明渲染）
pub struct GpuVolumeMesh {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub index_count: u32,
    pub triangle_count: usize,
}

impl GpuVolumeMesh {
    pub fn from_cpu_mesh(device: &wgpu::Device, mesh: &CpuVolumeMesh) -> Option<Self> {
        Self::from_vertices(device, &mesh.vertices, &mesh.indices)
    }

    fn from_vertices(device: &wgpu::Device, verts: &[VolumeMeshVertex], indices: &[u32]) -> Option<Self> {
        if verts.is_empty() || indices.is_empty() {
            return None;
        }
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("MolNova GPU Volume Vertices"),
            contents: bytemuck::cast_slice(verts),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("MolNova GPU Volume Indices"),
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Some(Self {
            vertex_buffer,
            index_buffer,
            index_count: indices.len() as u32,
            triangle_count: indices.len() / 3,
        })
    }

    /// 双瓣正负等值面（HOMO / LUMO / 电子-空穴 / 自旋密度，对标 Multiwfn `showorb.vmd`）
    pub fn from_dual_lobe_orbitals(
        device: &wgpu::Device,
        grid: &VolumeGrid,
        isovalue: f32,
        pos_srgb: [u8; 3],
        neg_srgb: [u8; 3],
        opacity: f32,
    ) -> Option<Self> {
        let cpu = CpuVolumeMesh::from_dual_lobe_orbitals(grid, isovalue, pos_srgb, neg_srgb, opacity)?;
        Self::from_cpu_mesh(device, &cpu)
    }

    /// 双 Cube 标量映射等值面（对标 `ESPiso.vmd`：表面 `density.cub` + 映射 `ESP.cub`；或 RDG/NCI/IRI：`RDG.cub` + `func1.cub`）
    #[allow(clippy::too_many_arguments)]
    pub fn from_mapped_surface(
        device: &wgpu::Device,
        surface_grid: &VolumeGrid,
        color_grid: Option<&VolumeGrid>,
        isovalue: f32,
        cmin: f32,
        cmax: f32,
        colormap: SurfaceColorMap,
        solid_srgb: [u8; 3],
        opacity: f32,
    ) -> Option<Self> {
        let cpu = CpuVolumeMesh::from_mapped_surface(
            surface_grid,
            color_grid,
            isovalue,
            cmin,
            cmax,
            colormap,
            solid_srgb,
            opacity,
        )?;
        Self::from_cpu_mesh(device, &cpu)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn make_ramp_grid(dims: [usize; 3], origin: [f64; 3], axes: [[f64; 3]; 3]) -> VolumeGrid {
        let [nx, ny, nz] = dims;
        let mut data = Vec::with_capacity(nx * ny * nz);
        for ix in 0..nx {
            for iy in 0..ny {
                for iz in 0..nz {
                    data.push((ix as f32) + 2.0 * (iy as f32) + 3.0 * (iz as f32));
                }
            }
        }
        VolumeGrid::new(dims, origin, axes, data, "ramp_test").unwrap()
    }

    #[test]
    fn surface_colormap_labels_clamping_and_esp_symmetry() {
        assert_eq!(std::mem::size_of::<VolumeMeshVertex>(), 40);
        for map in SurfaceColorMap::ALL {
            assert!(!map.label(true).is_empty());
            assert!(!map.label(false).is_empty());
            assert_eq!(map.sample_srgb(-5.0), map.sample_srgb(0.0));
            assert_eq!(map.sample_srgb(5.0), map.sample_srgb(1.0));
        }
        for t in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            assert_eq!(
                SurfaceColorMap::BwrEsp.sample_srgb(t),
                SurfaceColorMap::RwbEsp.sample_srgb(1.0 - t)
            );
        }
        assert_eq!(SurfaceColorMap::BwrEsp.sample_srgb(0.0), [18, 62, 214]);
        assert_eq!(SurfaceColorMap::BwrEsp.sample_srgb(1.0), [210, 24, 34]);
        assert_eq!(SurfaceColorMap::Viridis.sample_srgb(0.0), [68, 1, 84]);
    }

    #[test]
    fn sample_grid_world_interpolates_orthogonal_and_rejects_singular_basis() {
        let grid = make_ramp_grid(
            [4, 4, 4],
            [1.0, 2.0, 3.0],
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        );
        // Fractional (1.5, 1.0, 2.0) -> 1.5 + 2.0 + 6.0 = 9.5
        let val = sample_grid_world(&grid, [2.5, 3.0, 5.0]);
        assert!((val - 9.5).abs() < 1e-4, "expected 9.5, got {val}");

        // Outside lower/upper bounds clamps to corners
        assert!((sample_grid_world(&grid, [-10.0, -10.0, -10.0]) - 0.0).abs() < 1e-4);
        assert!((sample_grid_world(&grid, [50.0, 50.0, 50.0]) - 18.0).abs() < 1e-4);

        // Singular basis returns 0.0 instead of NaN/panic
        let mut singular = grid;
        singular.axis_vectors[2] = [0.0, 0.0, 0.0];
        assert_eq!(sample_grid_world(&singular, [2.5, 3.0, 5.0]), 0.0);
    }

    #[test]
    fn grid_world_aabb_and_dual_cube_overlap_guards() {
        let eye = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let g0 = make_ramp_grid([3, 3, 3], [0.0, 0.0, 0.0], eye);
        let (mn, mx) = grid_world_aabb(&g0).unwrap();
        assert_eq!(mn, [0.0, 0.0, 0.0]);
        assert_eq!(mx, [2.0, 2.0, 2.0]);

        let thin = make_ramp_grid([1, 3, 3], [0.0, 0.0, 0.0], eye);
        assert!(grid_world_aabb(&thin).is_err());

        let mut bad_origin = g0.clone();
        bad_origin.origin[0] = f64::NAN;
        assert!(grid_world_aabb(&bad_origin).is_err());

        let mut flat = g0.clone();
        flat.axis_vectors[2] = [0.0, 0.0, 0.0];
        assert!(grid_world_aabb(&flat).is_err());

        // Identical cubes -> overlap 1.0
        let full = verify_dual_cube_overlap(&g0, &g0, 0.99).unwrap();
        assert!((full - 1.0).abs() < 1e-9);

        // Shifted +1.0 along X -> half overlap (0.5)
        let g_half = make_ramp_grid([3, 3, 3], [1.0, 0.0, 0.0], eye);
        let half = verify_dual_cube_overlap(&g0, &g_half, 0.45).unwrap();
        assert!((half - 0.5).abs() < 1e-9);
        assert!(verify_dual_cube_overlap(&g0, &g_half, 0.8).is_err());

        // Disjoint cubes -> rejected
        let g_far = make_ramp_grid([3, 3, 3], [10.0, 0.0, 0.0], eye);
        assert!(verify_dual_cube_overlap(&g0, &g_far, 0.1).is_err());
    }

    #[test]
    fn cpu_volume_mesh_bounds_merge_and_taubin_smoothing() {
        assert!(CpuVolumeMesh::default().bounds().is_none());
        assert!(CpuVolumeMesh::merge(&[]).is_none());

        let v = |p: [f32; 3]| VolumeMeshVertex {
            position: p,
            normal: [0.0, 0.0, 1.0],
            color: [1.0, 1.0, 1.0, 1.0],
        };
        let m1 = CpuVolumeMesh {
            vertices: vec![v([0.0, 0.0, 0.0]), v([1.0, 0.0, 0.0]), v([0.0, 1.0, 0.0])],
            indices: vec![0, 1, 2],
        };
        let m2 = CpuVolumeMesh {
            vertices: vec![v([0.0, 0.0, 1.0]), v([1.0, 0.0, 1.0]), v([0.0, 1.0, 1.0])],
            indices: vec![0, 1, 2],
        };
        let merged = CpuVolumeMesh::merge(&[m1, m2]).unwrap();
        assert_eq!(merged.vertices.len(), 6);
        assert_eq!(merged.indices, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(merged.bounds(), Some(([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])));

        // Tetrahedron with one duplicated vertex and one degenerate triangle
        let mut tet = CpuVolumeMesh {
            vertices: vec![
                v([0.0, 0.0, 0.0]),
                v([1.0, 0.0, 0.0]),
                v([0.0, 1.0, 0.0]),
                v([0.0, 0.0, 1.0]),
                v([0.0, 0.0, 0.0]), // duplicate of vertex 0 -> should weld
            ],
            indices: vec![
                0, 2, 1, // base
                0, 1, 3,
                1, 2, 3,
                2, 0, 3,
                0, 4, 1, // degenerate after welding 4 -> 0
            ],
        };
        let before = tet.vertices.clone();
        tet.smooth_taubin(0, None);
        assert_eq!(tet.vertices.len(), before.len());

        let cmap_grid = make_ramp_grid(
            [4, 4, 4],
            [0.0, 0.0, 0.0],
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        );
        tet.smooth_taubin(2, Some((&cmap_grid, 0.0, 10.0, SurfaceColorMap::BwrEsp, 0.75)));
        assert_eq!(tet.vertices.len(), 4);
        assert_eq!(tet.indices.len(), 12);
        for vert in &tet.vertices {
            let nlen = (vert.normal[0].powi(2) + vert.normal[1].powi(2) + vert.normal[2].powi(2)).sqrt();
            assert!((nlen - 1.0).abs() < 1e-4, "expected unit normal, got {nlen}");
            assert!((vert.color[3] - 0.75).abs() < 1e-6);
            assert!(vert.position.iter().all(|c| c.is_finite()));
        }
    }
}
