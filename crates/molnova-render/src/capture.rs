//! Capture — 真实 Viewport 像素捕获与 PNG 导出
//!
//! 满足 F4-04 规范契约

use crate::context::RenderError;
use crate::screenshot::save_texture_rgba8_png;
use std::path::Path;

/// 将指定 GPU 纹理保存为真实 PNG 文件（禁止创建空文件）
pub fn capture_viewport_png(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    out_path: &Path,
) -> Result<(), RenderError> {
    if width == 0 || height == 0 {
        return Err(RenderError::Pipeline(
            "Cannot capture zero-sized viewport".to_string(),
        ));
    }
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
