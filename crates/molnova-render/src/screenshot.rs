//! Screenshot — 真实 GPU 纹理回读与 PNG 编码

use crate::context::RenderError;
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

/// 从 GPU 渲染纹理中回读 RGBA8 紧凑像素数组
pub fn read_texture_rgba8(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
) -> Result<Vec<u8>, RenderError> {
    let bytes_per_pixel = 4u32;
    let unpadded_bytes_per_row = width * bytes_per_pixel;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let padded_bytes_per_row = unpadded_bytes_per_row.div_ceil(align) * align;

    let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Screenshot Readback Buffer"),
        size: (padded_bytes_per_row as u64) * (height as u64),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("Screenshot Copy Encoder"),
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback_buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bytes_per_row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit(Some(encoder.finish()));

    let slice = readback_buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    rx.recv()
        .map_err(|e| RenderError::Pipeline(format!("map channel error: {e}")))?
        .map_err(|e| RenderError::Pipeline(format!("buffer map failed: {e}")))?;

    let mapped = slice
        .get_mapped_range()
        .map_err(|e| RenderError::Pipeline(format!("get_mapped_range failed: {e}")))?;
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    for row in 0..height as usize {
        let src_start = row * padded_bytes_per_row as usize;
        let dst_start = row * unpadded_bytes_per_row as usize;
        rgba[dst_start..dst_start + unpadded_bytes_per_row as usize]
            .copy_from_slice(&mapped[src_start..src_start + unpadded_bytes_per_row as usize]);
    }
    drop(mapped);
    readback_buf.unmap();
    Ok(rgba)
}

/// 将 GPU 渲染纹理中的 RGBA8 数据回读并编码为标准 PNG 文件
pub fn save_texture_rgba8_png(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    out_path: &Path,
) -> Result<(), RenderError> {
    save_texture_rgba8_png_with_dpi(device, queue, texture, width, height, None, out_path)
}

/// 将 GPU 渲染纹理中的 RGBA8 数据回读并编码为带可选物理 DPI (`pHYs` chunk) 的 PNG 文件
pub fn save_texture_rgba8_png_with_dpi(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    dpi: Option<u32>,
    out_path: &Path,
) -> Result<(), RenderError> {
    let rgba = read_texture_rgba8(device, queue, texture, width, height)?;
    encode_rgba8_png_with_dpi(&rgba, width, height, dpi, out_path)
}

/// 将内存中的 RGBA8 像素缓冲区编码为带可选物理 DPI (`pHYs` chunk) 的 PNG 文件
pub fn encode_rgba8_png_with_dpi(
    rgba: &[u8],
    width: u32,
    height: u32,
    dpi: Option<u32>,
    out_path: &Path,
) -> Result<(), RenderError> {
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| RenderError::Pipeline(e.to_string()))?;
    }
    let file = File::create(out_path).map_err(|e| RenderError::Pipeline(e.to_string()))?;
    let w = BufWriter::new(file);
    let mut encoder = png::Encoder::new(w, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    if let Some(d) = dpi {
        let clamped = d.clamp(72, 2400) as f64;
        let ppm = (clamped * 39.370_078_740_157_48).round() as u32;
        encoder.set_pixel_dims(Some(png::PixelDimensions {
            xppu: ppm,
            yppu: ppm,
            unit: png::Unit::Meter,
        }));
    }
    let mut writer = encoder
        .write_header()
        .map_err(|e| RenderError::Pipeline(e.to_string()))?;
    writer
        .write_image_data(rgba)
        .map_err(|e| RenderError::Pipeline(e.to_string()))?;

    Ok(())
}
