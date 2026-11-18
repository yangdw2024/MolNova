//! Volume Rendering and Isosurface Extraction Engine (F7-03)
//!
//! Provides Marching Cubes isosurface extraction with analytical gradient normals,
//! orthographic 2D volume slicing across X/Y/Z axes, and scientific colormaps
//! (Viridis, Cool-Warm, Grayscale, Jet, Turbo).

use molnova_core::volume::VolumeGrid;
use serde::{Deserialize, Serialize};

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
    /// Evaluate RGB color in range [0.0, 1.0] for scalar t in [0.0, 1.0]
    pub fn evaluate(&self, t: f32) -> [u8; 3] {
        let t = t.clamp(0.0, 1.0);
        match self {
            Self::Grayscale => {
                let v = (t * 255.0).round() as u8;
                [v, v, v]
            }
            Self::CoolWarm => {
                // Blue (-1) to Red (+1) through White (0)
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
                // Polynomial approximation of Viridis colormap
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
            .map_err(|e| format!("PNG header error: {}", e))?;
        writer
            .write_image_data(&self.rgba)
            .map_err(|e| format!("PNG write data error: {}", e))?;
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
    let t_norm = coord_norm.clamp(0.0, 1.0);
    let alpha_u8 = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;

    let (width, height, get_sample) = match axis {
        SliceAxis::X => {
            let nx = grid.dims[0];
            let ix = ((t_norm * ((nx.saturating_sub(1)) as f32)).round() as usize).min(nx - 1);
            let ny = grid.dims[1];
            let nz = grid.dims[2];
            let w = ny as u32;
            let h = nz as u32;
            (
                w,
                h,
                Box::new(move |iy: usize, iz: usize| grid.get_unchecked(ix, iy, iz))
                    as Box<dyn Fn(usize, usize) -> f32>,
            )
        }
        SliceAxis::Y => {
            let ny = grid.dims[1];
            let iy = ((t_norm * ((ny.saturating_sub(1)) as f32)).round() as usize).min(ny - 1);
            let nx = grid.dims[0];
            let nz = grid.dims[2];
            let w = nx as u32;
            let h = nz as u32;
            (
                w,
                h,
                Box::new(move |ix: usize, iz: usize| grid.get_unchecked(ix, iy, iz))
                    as Box<dyn Fn(usize, usize) -> f32>,
            )
        }
        SliceAxis::Z => {
            let nz = grid.dims[2];
            let iz = ((t_norm * ((nz.saturating_sub(1)) as f32)).round() as usize).min(nz - 1);
            let nx = grid.dims[0];
            let ny = grid.dims[1];
            let w = nx as u32;
            let h = ny as u32;
            (
                w,
                h,
                Box::new(move |ix: usize, iy: usize| grid.get_unchecked(ix, iy, iz))
                    as Box<dyn Fn(usize, usize) -> f32>,
            )
        }
    };

    let total_pixels = (width * height) as usize;
    let mut rgba = Vec::with_capacity(total_pixels * 4);

    let val_range = (grid.max_value - grid.min_value).max(1e-8);

    for row in 0..height as usize {
        for col in 0..width as usize {
            let val = get_sample(col, row);
            let norm_val = ((val - grid.min_value) / val_range).clamp(0.0, 1.0);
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
        min_val: grid.min_value,
        max_val: grid.max_value,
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
}

// -------------------------------------------------------------------------------------------------
// Marching Cubes Tables
// -------------------------------------------------------------------------------------------------
include!("marching_cubes_tables.rs");

/// Extract 3D Isosurface from a VolumeGrid using Marching Cubes (F7-03 contract function)
pub fn extract_isosurface(grid: &VolumeGrid, isovalue: f32) -> IsosurfaceMesh {
    let nx = grid.dims[0];
    let ny = grid.dims[1];
    let nz = grid.dims[2];

    if nx < 2 || ny < 2 || nz < 2 {
        return IsosurfaceMesh {
            vertices: Vec::new(),
            normals: Vec::new(),
            indices: Vec::new(),
            isovalue,
        };
    }

    let mut vertices = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();

    // Cube corner relative offsets
    const CORNER_OFFSETS: [[usize; 3]; 8] = [
        [0, 0, 0], // 0
        [1, 0, 0], // 1
        [1, 1, 0], // 2
        [0, 1, 0], // 3
        [0, 0, 1], // 4
        [1, 0, 1], // 5
        [1, 1, 1], // 6
        [0, 1, 1], // 7
    ];

    // Edge corner index pairs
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

    for ix in 0..nx - 1 {
        for iy in 0..ny - 1 {
            for iz in 0..nz - 1 {
                // 1. Gather corner values and positions
                let mut vals = [0.0f32; 8];
                let mut coords = [[0.0f64; 3]; 8];

                for c in 0..8 {
                    let cx = ix + CORNER_OFFSETS[c][0];
                    let cy = iy + CORNER_OFFSETS[c][1];
                    let cz = iz + CORNER_OFFSETS[c][2];
                    vals[c] = grid.get_unchecked(cx, cy, cz);
                    coords[c] = grid.voxel_coord(cx, cy, cz);
                }

                // 2. Classify cube index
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

                // 3. Interpolate vertices along active edges
                let mut edge_verts = [[0.0f32; 3]; 12];
                for edge in 0..12 {
                    if (edge_flags & (1 << edge)) != 0 {
                        let c1 = EDGE_PAIRS[edge][0];
                        let c2 = EDGE_PAIRS[edge][1];
                        let v1 = vals[c1];
                        let v2 = vals[c2];
                        let p1 = coords[c1];
                        let p2 = coords[c2];

                        let t = if (v2 - v1).abs() < 1e-12 {
                            0.5
                        } else {
                            ((isovalue - v1) / (v2 - v1)).clamp(0.0, 1.0) as f64
                        };

                        edge_verts[edge] = [
                            (p1[0] + t * (p2[0] - p1[0])) as f32,
                            (p1[1] + t * (p2[1] - p1[1])) as f32,
                            (p1[2] + t * (p2[2] - p1[2])) as f32,
                        ];
                    }
                }

                // 4. Form triangles from TRI_TABLE
                let tri_edges = &TRI_TABLE[cube_index];
                let mut tri_idx = 0;
                while tri_idx < 16 && tri_edges[tri_idx] != -1 {
                    let e0 = tri_edges[tri_idx] as usize;
                    let e1 = tri_edges[tri_idx + 1] as usize;
                    let e2 = tri_edges[tri_idx + 2] as usize;

                    let base_idx = vertices.len() as u32;

                    for &e in &[e0, e1, e2] {
                        let pos = edge_verts[e];
                        // Compute surface normal via trilinear gradient central differences
                        let norm = compute_gradient_normal(grid, pos);
                        vertices.push(pos);
                        normals.push(norm);
                    }

                    indices.push(base_idx);
                    indices.push(base_idx + 1);
                    indices.push(base_idx + 2);

                    tri_idx += 3;
                }
            }
        }
    }

    IsosurfaceMesh {
        vertices,
        normals,
        indices,
        isovalue,
    }
}

/// Compute surface normal via finite-difference gradient
fn compute_gradient_normal(grid: &VolumeGrid, pos: [f32; 3]) -> [f32; 3] {
    let p = [pos[0] as f64, pos[1] as f64, pos[2] as f64];
    let eps = 0.1; // 0.1 Å step

    let gx = grid.sample_fractional(p[0] + eps, p[1], p[2])
        - grid.sample_fractional(p[0] - eps, p[1], p[2]);
    let gy = grid.sample_fractional(p[0], p[1] + eps, p[2])
        - grid.sample_fractional(p[0], p[1] - eps, p[2]);
    let gz = grid.sample_fractional(p[0], p[1], p[2] + eps)
        - grid.sample_fractional(p[0], p[1], p[2] - eps);

    let len = (gx * gx + gy * gy + gz * gz).sqrt();
    if len > 1e-8 {
        [-gx / len, -gy / len, -gz / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}
