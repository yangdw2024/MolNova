//! Volume Rendering, Bounded-Chunk Marching Cubes Isosurface, and Transparent Slice Engine (F7-03 / P6-09)
//!
//! - 分块 Marching Cubes 等值面提取，严格受显存预算 (`vram_budget_bytes`) 与可取消标志控制
//! - 支持 1000³ 等超大网格按块计划 (`plan_volume_chunks`)，绝不直接全量展开 GPU 纹理
//! - 裁剪范围 (`clip_min`/`clip_max`)、阈值 (`isovalue`)、颜色与透明传递函数 (`VolumeRenderSettings`)
//! - WGSL 真实 GPU 渲染管线 (`VolumeRenderPipeline`, `shaders/volume.wgsl`)：双面半透明等值面 + 透明 2D 切片平面
//! - 切片平面默认不干扰原子拾取，仅当用户显式开启 `VolumeTool` 时参与拾取

use molnova_core::volume::VolumeGrid;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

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


mod isosurface;
mod mesh;
mod pipeline;

pub use isosurface::*;
pub use mesh::*;
pub use pipeline::*;

#[cfg(test)]
mod verify_p6_09_tests {
    use super::*;
    use crate::renderer::DepthTarget;
    use std::sync::atomic::AtomicBool;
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
