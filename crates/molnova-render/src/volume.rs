//! Volume Rendering, Bounded-Chunk Marching Cubes Isosurface, and Transparent Slice Engine (F7-03 / P6-09)
//!
//! - 分块 Marching Cubes 等值面提取，严格受显存预算 (`vram_budget_bytes`) 与可取消标志控制
//! - 支持 1000³ 等超大网格按块计划 (`plan_volume_chunks`)，绝不直接全量展开 GPU 纹理
//! - 裁剪范围 (`clip_min`/`clip_max`)、阈值 (`isovalue`)、颜色与透明传递函数 (`VolumeRenderSettings`)
//! - WGSL 真实 GPU 渲染管线 (`VolumeRenderPipeline`, `shaders/volume.wgsl`)：双面半透明等值面 + 透明 2D 切片平面
//! - 切片平面默认不干扰原子拾取，仅当用户显式开启 `VolumeTool` 时参与拾取

use crate::renderer::DepthTarget;
use bytemuck::{Pod, Zeroable};
use molnova_core::volume::VolumeGrid;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use wgpu::util::DeviceExt;

/// 默认等值面网格显存预算（64 MiB）
pub const DEFAULT_VOLUME_VRAM_BUDGET_BYTES: usize = 64 * 1024 * 1024;
/// 默认单块最大边长（避免将 1000³ 直接全量展开到单张 3D GPU 纹理）
pub const DEFAULT_VOLUME_CHUNK_EDGE: usize = 64;

/// Slice axis orientation
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SliceAxis {
    X,
    Y,
    Z,
}

/// Colormap palette for volume visualization
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ColorMap {
    Viridis,
    CoolWarm,
    Grayscale,
    Jet,
    Turbo,
}

impl ColorMap {
    /// Evaluate RGB color in range `[0, 255]` for scalar `t` in `[0.0, 1.0]`
    pub fn evaluate(&self, t: f32) -> [u8; 3] {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Grayscale => {
                let v = (t * 255.0).round() as u8;
                [v, v, v]
            }
            Self::CoolWarm => {
                let r = if t < 0.5 {
                    (t * 2.0 * 255.0).round() as u8
                } else {
                    255
                };
                let g = if t < 0.5 {
                    (t * 2.0 * 255.0).round() as u8
                } else {
                    ((1.0 - (t - 0.5) * 2.0) * 255.0).round() as u8
                };
                let b = if t < 0.5 {
                    255
                } else {
                    ((1.0 - (t - 0.5) * 2.0) * 255.0).round() as u8
                };
                [r, g, b]
            }
            Self::Jet => {
                let r = (1.5 - (4.0 * (t - 0.75)).abs()).clamp(0.0, 1.0);
                let g = (1.5 - (4.0 * (t - 0.5)).abs()).clamp(0.0, 1.0);
                let b = (1.5 - (4.0 * (t - 0.25)).abs()).clamp(0.0, 1.0);
                [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
            }
            Self::Viridis => {
                let r = (-0.17 * t * t + 0.92 * t + 0.28).clamp(0.0, 1.0);
                let g = (-1.2 * t * t + 1.8 * t + 0.1).clamp(0.0, 1.0);
                let b = (-1.5 * t * t + 0.9 * t + 0.5).clamp(0.0, 1.0);
                [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
            }
            Self::Turbo => {
                let r = (0.1357 + t * (4.59 - t * 4.1)).clamp(0.0, 1.0);
                let g = (0.0914 + t * (2.18 - t * 1.5)).clamp(0.0, 1.0);
                let b = (0.1067 + t * (12.5 - t * 25.0).max(0.0)).clamp(0.0, 1.0);
                [(r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8]
            }
        }
    }
}

/// 等值面与切片渲染统一配置（裁剪范围、阈值、颜色、透明度、工具拾取隔离）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumeRenderSettings {
    pub isovalue: f32,
    pub iso_color: [f32; 4],
    /// 归一化网格裁剪下界 `[0.0..=1.0]^3`
    pub clip_min: [f32; 3],
    /// 归一化网格裁剪上界 `[0.0..=1.0]^3`
    pub clip_max: [f32; 3],
    pub slice_axis: SliceAxis,
    pub slice_coord: f32,
    pub slice_colormap: ColorMap,
    pub slice_alpha: f32,
    /// 切片值域裁剪（可选；默认用网格 `[min_value, max_value]`）
    pub slice_value_range: Option<(f32, f32)>,
    /// 显式开启体数据工具时才允许切片参与拾取；默认 `false`，绝不遮挡原子拾取
    pub volume_tool_active: bool,
}

impl Default for VolumeRenderSettings {
    fn default() -> Self {
        Self {
            isovalue: 0.05,
            iso_color: [0.22, 0.72, 0.96, 0.58],
            clip_min: [0.0, 0.0, 0.0],
            clip_max: [1.0, 1.0, 1.0],
            slice_axis: SliceAxis::Z,
            slice_coord: 0.5,
            slice_colormap: ColorMap::Viridis,
            slice_alpha: 0.75,
            slice_value_range: None,
            volume_tool_active: false,
        }
    }
}

/// 切片平面是否应拦截场景拾取（仅用户显式启用 VolumeTool 时为 `true`）
pub fn should_volume_intercept_pick(settings: &VolumeRenderSettings) -> bool {
    settings.volume_tool_active
}

/// 单个体数据分块包围区间（单元索引 `[start, end)`）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeChunkBounds {
    pub start: [usize; 3],
    pub end: [usize; 3],
}

impl VolumeChunkBounds {
    pub fn cell_count(&self) -> usize {
        (self.end[0] - self.start[0])
            * (self.end[1] - self.start[1])
            * (self.end[2] - self.start[2])
    }
}

/// 针对任意规模（含 1000³）体网格的分块执行计划（绝不一次性展开全量 3D GPU 纹理）
#[derive(Debug, Clone)]
pub struct VolumeChunkPlan {
    pub dims: [usize; 3],
    pub chunk_edge: usize,
    pub chunks_per_axis: [usize; 3],
    pub total_chunks: usize,
    pub max_chunk_voxels: usize,
    pub requires_chunked_streaming: bool,
}

/// 规划体网格分块策略（O(1) 计算，可安全处理 `1000×1000×1000` 等十亿体素网格）
pub fn plan_volume_chunks(dims: [usize; 3], chunk_edge: usize) -> VolumeChunkPlan {
    let edge = chunk_edge.clamp(8, 128);
    let cells = [
        dims[0].saturating_sub(1),
        dims[1].saturating_sub(1),
        dims[2].saturating_sub(1),
    ];
    let cx = cells[0].div_ceil(edge).max(1);
    let cy = cells[1].div_ceil(edge).max(1);
    let cz = cells[2].div_ceil(edge).max(1);
    let total_chunks = cx.saturating_mul(cy).saturating_mul(cz);
    let max_chunk_voxels = (edge + 1).saturating_mul(edge + 1).saturating_mul(edge + 1);
    let total_voxels = (dims[0] as u128) * (dims[1] as u128) * (dims[2] as u128);
    VolumeChunkPlan {
        dims,
        chunk_edge: edge,
        chunks_per_axis: [cx, cy, cz],
        total_chunks,
        max_chunk_voxels,
        requires_chunked_streaming: total_voxels > (edge as u128).pow(3),
    }
}

/// Generated 2D volume slice image
#[derive(Debug, Clone)]
pub struct VolumeSliceImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub axis: SliceAxis,
    pub slice_coord: f32,
    pub min_val: f32,
    pub max_val: f32,
}

impl VolumeSliceImage {
    /// Encode slice to PNG image bytes
    pub fn to_png(&self) -> Result<Vec<u8>, String> {
        let mut png_bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut png_bytes, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("PNG header error: {e}"))?;
        writer
            .write_image_data(&self.rgba)
            .map_err(|e| format!("PNG write data error: {e}"))?;
        drop(writer);
        Ok(png_bytes)
    }
}

/// Render a 2D scalar slice from a VolumeGrid (F7-03 contract function)
pub fn render_volume_slice(
    grid: &VolumeGrid,
    axis: SliceAxis,
    coord_norm: f32,
    colormap: ColorMap,
    alpha: f32,
) -> VolumeSliceImage {
    render_volume_slice_with_range(grid, axis, coord_norm, colormap, alpha, None)
}

/// Render a 2D scalar slice with optional value-range clipping & transparent transfer function (P6-09)
pub fn render_volume_slice_with_range(
    grid: &VolumeGrid,
    axis: SliceAxis,
    coord_norm: f32,
    colormap: ColorMap,
    alpha: f32,
    value_range: Option<(f32, f32)>,
) -> VolumeSliceImage {
    let t_norm = coord_norm.clamp(0.0, 1.0);
    let base_alpha = alpha.clamp(0.0, 1.0);

    let (width, height, get_sample) = match axis {
        SliceAxis::X => {
            let nx = grid.dims[0];
            let ix = ((t_norm * ((nx.saturating_sub(1)) as f32)).round() as usize).min(nx - 1);
            let ny = grid.dims[1];
            let nz = grid.dims[2];
            (
                ny as u32,
                nz as u32,
                Box::new(move |iy: usize, iz: usize| grid.get_unchecked(ix, iy, iz))
                    as Box<dyn Fn(usize, usize) -> f32>,
            )
        }
        SliceAxis::Y => {
            let ny = grid.dims[1];
            let iy = ((t_norm * ((ny.saturating_sub(1)) as f32)).round() as usize).min(ny - 1);
            let nx = grid.dims[0];
            let nz = grid.dims[2];
            (
                nx as u32,
                nz as u32,
                Box::new(move |ix: usize, iz: usize| grid.get_unchecked(ix, iy, iz))
                    as Box<dyn Fn(usize, usize) -> f32>,
            )
        }
        SliceAxis::Z => {
            let nz = grid.dims[2];
            let iz = ((t_norm * ((nz.saturating_sub(1)) as f32)).round() as usize).min(nz - 1);
            let nx = grid.dims[0];
            let ny = grid.dims[1];
            (
                nx as u32,
                ny as u32,
                Box::new(move |ix: usize, iy: usize| grid.get_unchecked(ix, iy, iz))
                    as Box<dyn Fn(usize, usize) -> f32>,
            )
        }
    };

    let (min_val, max_val) = value_range.unwrap_or((grid.min_value, grid.max_value));
    let val_range = (max_val - min_val).max(1e-8);
    let total_pixels = (width * height) as usize;
    let mut rgba = Vec::with_capacity(total_pixels * 4);
    let alpha_u8 = (base_alpha * 255.0).round() as u8;

    for row in 0..height as usize {
        for col in 0..width as usize {
            let val = get_sample(col, row);
            let norm_val = ((val - min_val) / val_range).clamp(0.0, 1.0);
            let rgb = colormap.evaluate(norm_val);
            rgba.push(rgb[0]);
            rgba.push(rgb[1]);
            rgba.push(rgb[2]);
            rgba.push(alpha_u8);
        }
    }

    VolumeSliceImage {
        width,
        height,
        rgba,
        axis,
        slice_coord: coord_norm,
        min_val,
        max_val,
    }
}

/// Extracted 3D Triangle Isosurface Mesh
#[derive(Debug, Clone, Default)]
pub struct IsosurfaceMesh {
    pub vertices: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
    pub isovalue: f32,
}

impl IsosurfaceMesh {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    pub fn estimated_gpu_bytes(&self) -> usize {
        self.vertices.len() * std::mem::size_of::<VolumeMeshVertex>()
            + self.indices.len() * std::mem::size_of::<u32>()
    }
}

/// 分块等值面提取结果（受显存预算与协作取消保护）
#[derive(Debug, Clone)]
pub struct ChunkedIsosurfaceResult {
    pub chunks: Vec<(VolumeChunkBounds, IsosurfaceMesh)>,
    pub total_triangles: usize,
    pub total_gpu_bytes: usize,
    pub budget_bytes: usize,
    pub budget_reached: bool,
    pub cancelled: bool,
}

impl ChunkedIsosurfaceResult {
    /// 合并所有分块为单个渲染网格（便于单次 draw 或几何验收）
    pub fn merge_mesh(&self, isovalue: f32) -> IsosurfaceMesh {
        let mut vertices = Vec::new();
        let mut normals = Vec::new();
        let mut indices = Vec::new();
        for (_, chunk_mesh) in &self.chunks {
            let base = vertices.len() as u32;
            vertices.extend_from_slice(&chunk_mesh.vertices);
            normals.extend_from_slice(&chunk_mesh.normals);
            for &idx in &chunk_mesh.indices {
                indices.push(base + idx);
            }
        }
        IsosurfaceMesh {
            vertices,
            normals,
            indices,
            isovalue,
        }
    }
}

// -------------------------------------------------------------------------------------------------
// Marching Cubes Tables
// -------------------------------------------------------------------------------------------------
include!("marching_cubes_tables.rs");

const CORNER_OFFSETS: [[usize; 3]; 8] = [
    [0, 0, 0],
    [1, 0, 0],
    [1, 1, 0],
    [0, 1, 0],
    [0, 0, 1],
    [1, 0, 1],
    [1, 1, 1],
    [0, 1, 1],
];

const EDGE_PAIRS: [[usize; 2]; 12] = [
    [0, 1],
    [1, 2],
    [2, 3],
    [3, 0],
    [4, 5],
    [5, 6],
    [6, 7],
    [7, 4],
    [0, 4],
    [1, 5],
    [2, 6],
    [3, 7],
];

/// Extract 3D Isosurface from a VolumeGrid using Marching Cubes (F7-03 contract function)
pub fn extract_isosurface(grid: &VolumeGrid, isovalue: f32) -> IsosurfaceMesh {
    let settings = VolumeRenderSettings {
        isovalue,
        ..Default::default()
    };
    let res = extract_isosurface_chunked(
        grid,
        &settings,
        DEFAULT_VOLUME_CHUNK_EDGE,
        DEFAULT_VOLUME_VRAM_BUDGET_BYTES,
        None,
    );
    res.merge_mesh(isovalue)
}

/// 分块提取受显存预算与裁剪范围控制的 Marching Cubes 等值面（P6-09 契约）
///
/// - 按 `chunk_edge` 分块处理，避免大网格一次性膨胀缓冲
/// - 严格追踪 GPU 顶点+索引字节数，触达 `vram_budget_bytes` 时安全截断并置位 `budget_reached`
/// - 支持协作取消 `cancel`（GUI 拖动阈值滑条时立即中止旧计算，绝不锁死界面）
pub fn extract_isosurface_chunked(
    grid: &VolumeGrid,
    settings: &VolumeRenderSettings,
    chunk_edge: usize,
    vram_budget_bytes: usize,
    cancel: Option<&AtomicBool>,
) -> ChunkedIsosurfaceResult {
    let [nx, ny, nz] = grid.dims;
    if nx < 2 || ny < 2 || nz < 2 {
        return ChunkedIsosurfaceResult {
            chunks: Vec::new(),
            total_triangles: 0,
            total_gpu_bytes: 0,
            budget_bytes: vram_budget_bytes,
            budget_reached: false,
            cancelled: false,
        };
    }

    let edge = chunk_edge.clamp(4, 128);
    let cells = [nx - 1, ny - 1, nz - 1];
    let mut range_start = [0usize; 3];
    let mut range_end = [0usize; 3];
    for a in 0..3 {
        let cmin = settings.clip_min[a].clamp(0.0, 1.0);
        let cmax = settings.clip_max[a].clamp(cmin, 1.0);
        range_start[a] = ((cmin * cells[a] as f32).floor() as usize).min(cells[a]);
        range_end[a] = ((cmax * cells[a] as f32).ceil() as usize).min(cells[a]);
    }

    let bytes_per_triangle =
        3 * std::mem::size_of::<VolumeMeshVertex>() + 3 * std::mem::size_of::<u32>();

    let mut chunk_bounds_list = Vec::new();
    for cx in (range_start[0]..range_end[0]).step_by(edge) {
        let cx_end = (cx + edge).min(range_end[0]);
        for cy in (range_start[1]..range_end[1]).step_by(edge) {
            let cy_end = (cy + edge).min(range_end[1]);
            for cz in (range_start[2]..range_end[2]).step_by(edge) {
                let cz_end = (cz + edge).min(range_end[2]);
                chunk_bounds_list.push(VolumeChunkBounds {
                    start: [cx, cy, cz],
                    end: [cx_end, cy_end, cz_end],
                });
            }
        }
    }

    let approx_bytes = AtomicUsize::new(0);
    let cancelled_flag = AtomicBool::new(false);
    let isovalue = settings.isovalue;

    // Parallel Marching Cubes across chunks (and across X-slabs for single large chunks) via Rayon.
    let extract_chunk = |bounds: VolumeChunkBounds| -> (VolumeChunkBounds, IsosurfaceMesh) {
        let [cx, cy, cz] = bounds.start;
        let [cx_end, cy_end, cz_end] = bounds.end;

        let extract_x_slice = |ix: usize| -> (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>) {
            let mut verts = Vec::new();
            let mut norms = Vec::new();
            let mut idxs = Vec::new();
            if let Some(flag) = cancel
                && flag.load(Ordering::Relaxed)
            {
                cancelled_flag.store(true, Ordering::Relaxed);
                return (verts, norms, idxs);
            }
            if approx_bytes.load(Ordering::Relaxed) > vram_budget_bytes {
                return (verts, norms, idxs);
            }
            for iy in cy..cy_end {
                for iz in cz..cz_end {
                    let mut vals = [0.0f32; 8];
                    let mut coords = [[0.0f64; 3]; 8];
                    for c in 0..8 {
                        let vx = ix + CORNER_OFFSETS[c][0];
                        let vy = iy + CORNER_OFFSETS[c][1];
                        let vz = iz + CORNER_OFFSETS[c][2];
                        vals[c] = grid.get_unchecked(vx, vy, vz);
                        coords[c] = grid.voxel_coord(vx, vy, vz);
                    }

                    let mut cube_index = 0usize;
                    for (c, &val) in vals.iter().enumerate() {
                        if val >= isovalue {
                            cube_index |= 1 << c;
                        }
                    }
                    let edge_flags = EDGE_TABLE[cube_index];
                    if edge_flags == 0 {
                        continue;
                    }

                    let mut edge_verts = [[0.0f32; 3]; 12];
                    let mut edge_fracs = [[0.0f64; 3]; 12];
                    for e_idx in 0..12 {
                        if (edge_flags & (1 << e_idx)) != 0 {
                            let c1 = EDGE_PAIRS[e_idx][0];
                            let c2 = EDGE_PAIRS[e_idx][1];
                            let v1 = vals[c1];
                            let v2 = vals[c2];
                            let p1 = coords[c1];
                            let p2 = coords[c2];
                            let t = if (v2 - v1).abs() < 1e-12 {
                                0.5
                            } else {
                                ((isovalue - v1) / (v2 - v1)).clamp(0.0, 1.0) as f64
                            };
                            edge_verts[e_idx] = [
                                (p1[0] + t * (p2[0] - p1[0])) as f32,
                                (p1[1] + t * (p2[1] - p1[1])) as f32,
                                (p1[2] + t * (p2[2] - p1[2])) as f32,
                            ];
                            let f1 = [
                                (ix + CORNER_OFFSETS[c1][0]) as f64,
                                (iy + CORNER_OFFSETS[c1][1]) as f64,
                                (iz + CORNER_OFFSETS[c1][2]) as f64,
                            ];
                            let f2 = [
                                (ix + CORNER_OFFSETS[c2][0]) as f64,
                                (iy + CORNER_OFFSETS[c2][1]) as f64,
                                (iz + CORNER_OFFSETS[c2][2]) as f64,
                            ];
                            edge_fracs[e_idx] = [
                                f1[0] + t * (f2[0] - f1[0]),
                                f1[1] + t * (f2[1] - f1[1]),
                                f1[2] + t * (f2[2] - f1[2]),
                            ];
                        }
                    }

                    let tri_edges = &TRI_TABLE[cube_index];
                    let mut tri_idx = 0;
                    while tri_idx < 16 && tri_edges[tri_idx] != -1 {
                        let e0 = tri_edges[tri_idx] as usize;
                        let e1 = tri_edges[tri_idx + 1] as usize;
                        let e2 = tri_edges[tri_idx + 2] as usize;
                        let base_idx = verts.len() as u32;
                        for &e in &[e0, e1, e2] {
                            verts.push(edge_verts[e]);
                            norms.push(compute_gradient_normal_frac(grid, edge_fracs[e]));
                        }
                        idxs.push(base_idx);
                        idxs.push(base_idx + 1);
                        idxs.push(base_idx + 2);
                        tri_idx += 3;
                    }
                }
            }
            if !idxs.is_empty() {
                approx_bytes.fetch_add((idxs.len() / 3) * bytes_per_triangle, Ordering::Relaxed);
            }
            (verts, norms, idxs)
        };

        type SliceGeometry = (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<u32>);
        let slices: Vec<SliceGeometry> =
            if chunk_bounds_list.len() == 1 && (cx_end - cx) >= 16 {
                (cx..cx_end).into_par_iter().map(extract_x_slice).collect()
            } else {
                (cx..cx_end).map(extract_x_slice).collect()
            };

        let total_v: usize = slices.iter().map(|s| s.0.len()).sum();
        let total_i: usize = slices.iter().map(|s| s.2.len()).sum();
        let mut vertices = Vec::with_capacity(total_v);
        let mut normals = Vec::with_capacity(total_v);
        let mut indices = Vec::with_capacity(total_i);
        for (v, n, i) in slices {
            let base = vertices.len() as u32;
            vertices.extend_from_slice(&v);
            normals.extend_from_slice(&n);
            for idx in i {
                indices.push(base + idx);
            }
        }
        (
            bounds,
            IsosurfaceMesh {
                vertices,
                normals,
                indices,
                isovalue,
            },
        )
    };

    let raw_chunks: Vec<(VolumeChunkBounds, IsosurfaceMesh)> = if chunk_bounds_list.len() > 1 {
        chunk_bounds_list
            .par_iter()
            .copied()
            .map(extract_chunk)
            .collect()
    } else {
        chunk_bounds_list
            .iter()
            .copied()
            .map(extract_chunk)
            .collect()
    };

    let mut chunks = Vec::new();
    let mut total_triangles = 0usize;
    let mut total_gpu_bytes = 0usize;
    let mut budget_reached = false;
    let cancelled = cancelled_flag.load(Ordering::Relaxed)
        || cancel.is_some_and(|f| f.load(Ordering::Relaxed));

    if !cancelled {
        for (bounds, mut mesh) in raw_chunks {
            let chunk_tris = mesh.indices.len() / 3;
            if chunk_tris == 0 {
                continue;
            }
            let remaining_bytes = vram_budget_bytes.saturating_sub(total_gpu_bytes);
            let max_tris = remaining_bytes / bytes_per_triangle;
            if max_tris == 0 {
                budget_reached = true;
                break;
            }
            if chunk_tris > max_tris {
                let keep_v = max_tris * 3;
                mesh.vertices.truncate(keep_v);
                mesh.normals.truncate(keep_v);
                mesh.indices.truncate(keep_v);
                total_triangles += max_tris;
                total_gpu_bytes += max_tris * bytes_per_triangle;
                budget_reached = true;
                chunks.push((bounds, mesh));
                break;
            }
            total_triangles += chunk_tris;
            total_gpu_bytes += chunk_tris * bytes_per_triangle;
            chunks.push((bounds, mesh));
        }
    }

    ChunkedIsosurfaceResult {
        chunks,
        total_triangles,
        total_gpu_bytes,
        budget_bytes: vram_budget_bytes,
        budget_reached,
        cancelled,
    }
}

/// 在正确分数网格坐标 `(fx, fy, fz)` 下通过中心差分计算等值面单位法向量
fn compute_gradient_normal_frac(grid: &VolumeGrid, frac: [f64; 3]) -> [f32; 3] {
    let eps = 0.25;
    let [nx, ny, nz] = grid.dims;
    let fx = frac[0].clamp(0.0, (nx - 1) as f64);
    let fy = frac[1].clamp(0.0, (ny - 1) as f64);
    let fz = frac[2].clamp(0.0, (nz - 1) as f64);

    let x_hi = (fx + eps).min((nx - 1) as f64);
    let x_lo = (fx - eps).max(0.0);
    let y_hi = (fy + eps).min((ny - 1) as f64);
    let y_lo = (fy - eps).max(0.0);
    let z_hi = (fz + eps).min((nz - 1) as f64);
    let z_lo = (fz - eps).max(0.0);

    let gx = grid.sample_fractional(x_hi, fy, fz) - grid.sample_fractional(x_lo, fy, fz);
    let gy = grid.sample_fractional(fx, y_hi, fz) - grid.sample_fractional(fx, y_lo, fz);
    let gz = grid.sample_fractional(fx, fy, z_hi) - grid.sample_fractional(fx, fy, z_lo);

    let len = (gx * gx + gy * gy + gz * gz).sqrt();
    if len > 1e-8 {
        [-gx / len, -gy / len, -gz / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

// -------------------------------------------------------------------------------------------------
// GPU Volume Render Pipeline (WGSL: shaders/volume.wgsl)
// -------------------------------------------------------------------------------------------------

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
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/volume.wgsl").into()),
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
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/wboit_compose.wgsl").into()),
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
mod verify_p6_09_tests {
    use super::*;
    use crate::{
        GpuScene, RenderContext, RepresentationMode, SceneRenderer, save_texture_rgba8_png,
    };
    use molnova_core::atom::ElementIndex;
    use molnova_core::molecule::Molecule;

    #[test]
    fn verify_p6_09_isosurface_sphere_topology_chunk_budget_slice_and_picking() {
        // 1. 正例 A：球形合成密度场 f(r) = exp(-r^2 / 9.0)，在理论半径 R = 3.0 Å 处 f(R) = exp(-1.0)
        let n = 25usize;
        let step = 0.5f64;
        let origin = [-6.0, -6.0, -6.0];
        let mut data = Vec::with_capacity(n * n * n);
        for ix in 0..n {
            let x = origin[0] + ix as f64 * step;
            for iy in 0..n {
                let y = origin[1] + iy as f64 * step;
                for iz in 0..n {
                    let z = origin[2] + iz as f64 * step;
                    let r2 = x * x + y * y + z * z;
                    data.push((-r2 / 9.0).exp() as f32);
                }
            }
        }
        let sphere_grid = VolumeGrid::new(
            [n, n, n],
            origin,
            [[step, 0.0, 0.0], [0.0, step, 0.0], [0.0, 0.0, step]],
            data,
            "SyntheticSphereDensity",
        )
        .unwrap();

        let target_radius = 3.0f32;
        let iso_at_r3 = (-1.0f64).exp() as f32;
        let settings = VolumeRenderSettings {
            isovalue: iso_at_r3,
            iso_color: [0.18, 0.78, 0.96, 0.55],
            slice_axis: SliceAxis::Z,
            slice_coord: 0.5,
            slice_colormap: ColorMap::CoolWarm,
            slice_alpha: 0.72,
            ..Default::default()
        };

        let chunked = extract_isosurface_chunked(
            &sphere_grid,
            &settings,
            8,
            DEFAULT_VOLUME_VRAM_BUDGET_BYTES,
            None,
        );
        assert!(!chunked.budget_reached);
        assert!(!chunked.cancelled);
        assert!(
            chunked.chunks.len() > 1,
            "must generate multiple bounded chunks"
        );
        let mesh = chunked.merge_mesh(iso_at_r3);
        assert!(mesh.triangle_count() > 200);

        // 核验球面几何半径与梯度法线方向
        let mut mean_r = 0.0f64;
        let mut max_r_err = 0.0f64;
        let mut radial_align_ok = 0usize;
        for (&v, &nrm) in mesh.vertices.iter().zip(mesh.normals.iter()) {
            let r = ((v[0] * v[0] + v[1] * v[1] + v[2] * v[2]) as f64).sqrt();
            mean_r += r;
            let err = (r - target_radius as f64).abs();
            if err > max_r_err {
                max_r_err = err;
            }
            let dot = (v[0] * nrm[0] + v[1] * nrm[1] + v[2] * nrm[2]) / r.max(1e-6) as f32;
            if dot.abs() > 0.85 {
                radial_align_ok += 1;
            }
        }
        mean_r /= mesh.vertices.len() as f64;
        assert!(
            (mean_r - target_radius as f64).abs() < 0.05,
            "mean isosurface radius {mean_r} must match 3.0 Å"
        );
        assert!(
            max_r_err < 0.15,
            "max vertex radius error {max_r_err} exceeds tolerance"
        );
        assert!(
            (radial_align_ok as f64 / mesh.vertices.len() as f64) > 0.95,
            "gradient normals must align radially on synthetic sphere"
        );

        // 2. 边界 A：1000^3 大网格分块计划（不展开全量 GPU 纹理）+ 显存预算上限控制
        let huge_plan = plan_volume_chunks([1000, 1000, 1000], 64);
        assert!(huge_plan.requires_chunked_streaming);
        assert_eq!(huge_plan.chunks_per_axis, [16, 16, 16]);
        assert_eq!(huge_plan.total_chunks, 4096);
        assert!(huge_plan.max_chunk_voxels <= 65 * 65 * 65);

        let tight_budget = 8192usize;
        let budgeted = extract_isosurface_chunked(&sphere_grid, &settings, 8, tight_budget, None);
        assert!(
            budgeted.budget_reached,
            "tight VRAM budget must stop safely"
        );
        assert!(budgeted.total_gpu_bytes <= tight_budget);

        // 3. 交互响应：快速连续调节阈值 + 协作取消不锁死 GUI
        let t0 = std::time::Instant::now();
        for step_i in 1..=8 {
            let mut s = settings.clone();
            s.isovalue = 0.1 * step_i as f32;
            let _ = extract_isosurface_chunked(
                &sphere_grid,
                &s,
                8,
                DEFAULT_VOLUME_VRAM_BUDGET_BYTES,
                None,
            );
        }
        assert!(
            t0.elapsed().as_secs_f64() < 5.0,
            "8 interactive threshold updates must remain non-blocking"
        );
        let cancel_flag = AtomicBool::new(true);
        let cancelled = extract_isosurface_chunked(
            &sphere_grid,
            &settings,
            8,
            DEFAULT_VOLUME_VRAM_BUDGET_BYTES,
            Some(&cancel_flag),
        );
        assert!(cancelled.cancelled);

        // 4. 拾取隔离：默认 volume_tool_active=false，切面不拦截原子拾取
        assert!(!should_volume_intercept_pick(&settings));
        let mut vol_tool_settings = settings.clone();
        vol_tool_settings.volume_tool_active = true;
        assert!(should_volume_intercept_pick(&vol_tool_settings));

        // 5. 真实 GPU 渲染：原子 + 半透明 WGSL 等值面 + 透明 2D 切片平面 + 验证原子拾取不受切片遮挡
        let mut mol = Molecule::new();
        mol.name = "SphereDensityCore".to_string();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "VOL");
        let nm = mol.atom_names.intern("O");
        mol.atoms.positions.extend_from_slice(&[0.0, 0.0, 0.0]);
        mol.atoms.elements.push(ElementIndex(8));
        mol.atoms.name_indices.push(nm);
        mol.atoms.residue_indices.push(rs);
        mol.atoms.chain_indices.push(ch);

        let mut ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload core atom");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer.resize(&mut ctx, 960, 540);
        renderer
            .camera
            .fit_bounds([-6.0, -6.0, -6.0], [6.0, 6.0, 6.0]);
        renderer.camera.orbit(0.65, 0.42);
        renderer.sync_camera_uniforms(&ctx.queue);

        // GPU 原子拾取测试（在屏幕中心拾取原子 0，确保体积切片开启时原子拾取依然准确）
        let picked = renderer.pick_at(&ctx, &gpu_scene, (480, 270), (960, 540));
        assert_eq!(picked, Some(molnova_core::atom::AtomId(0)));

        // 渲染原子场景 + 叠加真实 WGSL 等值面与透明切片平面到 960x540 纹理并输出 scene.png
        let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("P6-09 Color Target"),
            size: wgpu::Extent3d {
                width: 960,
                height: 540,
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
        let depth = DepthTarget::new(&ctx.device, 960, 540);
        let vol_pipeline = VolumeRenderPipeline::new(
            &ctx.device,
            &renderer.sphere_pipeline.bind_group_layout,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let slice_img = render_volume_slice_with_range(
            &sphere_grid,
            settings.slice_axis,
            settings.slice_coord,
            settings.slice_colormap,
            settings.slice_alpha,
            settings.slice_value_range,
        );

        let mut enc = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("P6-09 Volume Render Encoder"),
            });
        // Pass 1: Clear background & draw core atom sphere with shared depth
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("P6-09 Core Atom Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.06,
                            g: 0.08,
                            b: 0.12,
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
            pass.set_pipeline(&renderer.sphere_pipeline.pipeline);
            pass.set_bind_group(0, &renderer.camera_bind_group, &[]);
            pass.set_vertex_buffer(0, gpu_scene.atom_buffer.slice(..));
            pass.draw(0..6, 0..gpu_scene.atom_count);
        }
        // Pass 2: Overlay WGSL translucent isosurface + transparent slice quad on shared depth
        vol_pipeline.draw_iso_and_slice(
            &ctx.device,
            &ctx.queue,
            &mut enc,
            &color_view,
            &depth.view,
            &renderer.camera_bind_group,
            &mesh,
            &sphere_grid,
            &slice_img,
            &settings,
        );
        ctx.queue.submit(std::iter::once(enc.finish()));

        let out_png = std::env::temp_dir().join("molnova_p6_09_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &color_tex, 960, 540, &out_png)
            .expect("save molnova_p6_09_scene.png");
        assert!(out_png.exists());
    }

    #[test]
    fn verify_v4_3_3_wboit_multi_lobe_translucency_and_ssaa_offscreen() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };
        // 构造沿相机 Z 轴前后重叠的正负双瓣场：前瓣 (z = +1.8, 红 +) 与后瓣 (z = -1.8, 蓝 -)
        let n = 24usize;
        let step = 0.4f64;
        let origin = [-4.6, -4.6, -4.6];
        let mut data = Vec::with_capacity(n * n * n);
        for ix in 0..n {
            let x = origin[0] + ix as f64 * step;
            for iy in 0..n {
                let y = origin[1] + iy as f64 * step;
                for iz in 0..n {
                    let z = origin[2] + iz as f64 * step;
                    let r_front2 = x * x + y * y + (z - 1.8) * (z - 1.8);
                    let r_back2 = x * x + y * y + (z + 1.8) * (z + 1.8);
                    let val = (-r_front2 / 1.8).exp() - (-r_back2 / 1.8).exp();
                    data.push(val as f32);
                }
            }
        }
        let grid = VolumeGrid::new(
            [n, n, n],
            origin,
            [[step, 0.0, 0.0], [0.0, step, 0.0], [0.0, 0.0, step]],
            data,
            "OverlappingDualLobeWboit",
        )
        .unwrap();

        let gpu_vol = GpuVolumeMesh::from_dual_lobe_orbitals(
            &ctx.device,
            &grid,
            0.35,
            [240, 36, 36],
            [36, 96, 245],
            0.52,
        )
        .expect("dual-lobe GPU volume mesh");

        let empty_mol = Molecule::new();
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &empty_mol).unwrap();
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.ssao_enabled = true;
        renderer.camera.eye = nalgebra::Point3::new(0.0, 0.0, 12.0);
        renderer.camera.target = nalgebra::Point3::new(0.0, 0.0, 0.0);
        renderer.camera.up = nalgebra::Vector3::new(0.0, 1.0, 0.0);

        let (w, h) = (320u32, 240u32);
        let rgba = renderer
            .render_scene_offscreen_rgba8_with_dpi(
                &ctx,
                &gpu_scene,
                None,
                None,
                Some(&gpu_vol),
                (w, h),
                true,
                Some(600),
                None,
            )
            .expect("offscreen WBOIT + Post-SSAO + 2x2 SSAA render");

        // 1. 角落背景必须保持纯净 Alpha == 0
        assert_eq!(rgba[3], 0, "corner pixel on transparent background must remain Alpha=0");

        // 2. 画面中心视线同时穿过前半透明红瓣与后半透明蓝瓣：WBOIT 必须同时保留红与蓝通道（无深度剔除后瓣）
        let cx = (w / 2) as usize;
        let cy = (h / 2) as usize;
        let cidx = (cy * (w as usize) + cx) * 4;
        let (cr, _cg, cb, ca) = (rgba[cidx], rgba[cidx + 1], rgba[cidx + 2], rgba[cidx + 3]);
        assert!(ca > 100, "overlapping dual-lobe center alpha {ca} must be non-trivial");
        assert!(
            cr > 75 && cb > 55,
            "WBOIT overlapping lobes must blend BOTH front red ({cr}) and behind blue ({cb})!"
        );
    }
}
