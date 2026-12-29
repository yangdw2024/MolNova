//! Bounded-chunk parallel Marching Cubes isosurface extraction.

use super::*;
use molnova_core::volume::VolumeGrid;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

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
include!("../marching_cubes_tables.rs");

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

