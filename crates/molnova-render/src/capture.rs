//! Capture — 真实 Viewport 像素捕获与独立离屏场景 PNG 导出（F4-04 / P3-13 契约）
//!
//! - 独立离屏 target 渲染导出（绝不截取桌面）
//! - 支持透明 (`alpha=0`) 与不透明背景设置
//! - 导出元数据记录分辨率与 LOD 模式
//! - 超出 GPU `max_texture_dimension_2d` 限制时拒绝分配并明确提示分块导出或降低分辨率

use crate::context::{RenderContext, RenderError};
use crate::renderer::SceneRenderer;
use crate::screenshot::save_texture_rgba8_png;
use crate::upload::GpuScene;
use serde::{Deserialize, Serialize};
use std::path::Path;

/// 离屏导出背景模式
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BackgroundMode {
    Opaque([f64; 3]),
    Transparent,
}

/// 离屏导出元数据（记录实际分辨率、背景透明性与 LOD 模式）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OffscreenExportMetadata {
    pub width: u32,
    pub height: u32,
    pub transparent_bg: bool,
    pub lod_mode: String,
}

/// 校验导出纹理尺寸是否超过当前 GPU 硬件上限；超限时给出分块导出或降分辨率建议
pub fn validate_export_dimensions(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> Result<(), RenderError> {
    if width == 0 || height == 0 {
        return Err(RenderError::Pipeline(
            "Cannot export zero-sized image (width and height must be > 0)".to_string(),
        ));
    }
    let max_dim = device.limits().max_texture_dimension_2d;
    if width > max_dim || height > max_dim {
        let tiles_x = width.div_ceil(max_dim);
        let tiles_y = height.div_ceil(max_dim);
        return Err(RenderError::Pipeline(format!(
            "Requested export resolution {width}x{height} exceeds GPU max_texture_dimension_2d ({max_dim}). \
             Use tiled export ({tiles_x}x{tiles_y} tiles) or reduce resolution to <= {max_dim}x{max_dim}."
        )));
    }
    Ok(())
}

/// 将指定 GPU 纹理保存为真实 PNG 文件（F4-04 契约，禁止创建空文件）
pub fn capture_viewport_png(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    out_path: &Path,
) -> Result<(), RenderError> {
    validate_export_dimensions(device, width, height)?;
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.exists()
    {
        return Err(RenderError::Pipeline(format!(
            "Target directory does not exist: {}",
            parent.display()
        )));
    }
    save_texture_rgba8_png(device, queue, texture, width, height, out_path)
}

/// 将 3D 场景直接渲染至独立离屏 Target 并导出为可解码 PNG（P3-13 契约）
///
/// 支持透明与不透明背景，并恢复原渲染器清屏色避免状态污染。
#[allow(clippy::too_many_arguments)]
pub fn capture_scene_offscreen_png(
    ctx: &RenderContext,
    renderer: &mut SceneRenderer,
    scene: &GpuScene,
    width: u32,
    height: u32,
    background: BackgroundMode,
    lod_mode: &str,
    out_path: &Path,
) -> Result<OffscreenExportMetadata, RenderError> {
    validate_export_dimensions(&ctx.device, width, height)?;
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.exists()
    {
        return Err(RenderError::Pipeline(format!(
            "Target directory does not exist: {}",
            parent.display()
        )));
    }

    let prev_clear = renderer.config.clear_color;
    let transparent_bg = match background {
        BackgroundMode::Opaque([r, g, b]) => {
            renderer.config.clear_color = wgpu::Color { r, g, b, a: 1.0 };
            false
        }
        BackgroundMode::Transparent => {
            renderer.config.clear_color = wgpu::Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            };
            true
        }
    };

    let render_res = renderer.render_scene_offscreen(ctx, scene, (width, height), Some(out_path));
    renderer.config.clear_color = prev_clear;
    let _tex = render_res?;

    Ok(OffscreenExportMetadata {
        width,
        height,
        transparent_bg,
        lod_mode: lod_mode.to_string(),
    })
}
