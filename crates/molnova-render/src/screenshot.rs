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

#[inline]
fn srgb_u8_to_linear_f32(c: u8) -> f32 {
    let s = (c as f32) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

#[inline]
fn linear_f32_to_srgb_u8(l: f32) -> u8 {
    let c = l.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// 将透明底离屏 sRGB 渲染回读缓冲区从线性预乘 Alpha 还原为 PNG/TIFF 标准直通 (Straight) sRGB，
/// 彻底消除透明底半透明轨道/抗锯齿边缘在白底论文排版中的二次变暗黑边。
pub fn unpremultiply_straight_srgb_rgba8_in_place(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a_u8 = px[3];
        if a_u8 == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a_u8 < 255 {
            let a = (a_u8 as f32) / 255.0;
            let r_lin = (srgb_u8_to_linear_f32(px[0]) / a).clamp(0.0, 1.0);
            let g_lin = (srgb_u8_to_linear_f32(px[1]) / a).clamp(0.0, 1.0);
            let b_lin = (srgb_u8_to_linear_f32(px[2]) / a).clamp(0.0, 1.0);
            px[0] = linear_f32_to_srgb_u8(r_lin);
            px[1] = linear_f32_to_srgb_u8(g_lin);
            px[2] = linear_f32_to_srgb_u8(b_lin);
        }
    }
}

/// 将 `(dst_w * 2, dst_h * 2)` 超采样 (2×2 SSAA) 离屏缓冲区在线性预乘色彩空间中下采样至 `(dst_w, dst_h)` 直通 sRGB。
/// - 当 `is_premultiplied_transparent_target == true` 时，GPU 混合器在透明清屏靶上已输出线性预乘 RGB；
/// - 当 `is_premultiplied_transparent_target == false` 时，像素为不透明 (`a = 1.0`) 线性 RGB。
pub fn downsample_2x_rgba8_to_straight_srgb(
    src_2x: &[u8],
    dst_w: u32,
    dst_h: u32,
    is_premultiplied_transparent_target: bool,
) -> Vec<u8> {
    let w = dst_w.max(1) as usize;
    let h = dst_h.max(1) as usize;
    let src_w = w * 2;
    let mut out = vec![0u8; w * h * 4];

    for y in 0..h {
        let sy0 = y * 2;
        let sy1 = sy0 + 1;
        for x in 0..w {
            let sx0 = x * 2;
            let sx1 = sx0 + 1;
            let coords = [
                (sy0 * src_w + sx0) * 4,
                (sy0 * src_w + sx1) * 4,
                (sy1 * src_w + sx0) * 4,
                (sy1 * src_w + sx1) * 4,
            ];

            let mut sum_r = 0.0f32;
            let mut sum_g = 0.0f32;
            let mut sum_b = 0.0f32;
            let mut sum_a = 0.0f32;

            for &idx in &coords {
                let a = (src_2x[idx + 3] as f32) / 255.0;
                if a > 0.0 {
                    let rl = srgb_u8_to_linear_f32(src_2x[idx]);
                    let gl = srgb_u8_to_linear_f32(src_2x[idx + 1]);
                    let bl = srgb_u8_to_linear_f32(src_2x[idx + 2]);
                    if is_premultiplied_transparent_target {
                        // GPU ALPHA_BLENDING onto transparent Clear(0,0,0,0) already stores premultiplied linear RGB
                        sum_r += rl;
                        sum_g += gl;
                        sum_b += bl;
                    } else {
                        sum_r += rl * a;
                        sum_g += gl * a;
                        sum_b += bl * a;
                    }
                    sum_a += a;
                }
            }

            let dst_idx = (y * w + x) * 4;
            let avg_a = (sum_a * 0.25).clamp(0.0, 1.0);
            let a_u8 = (avg_a * 255.0).round() as u8;
            if a_u8 == 0 || avg_a < 1e-4 {
                out[dst_idx] = 0;
                out[dst_idx + 1] = 0;
                out[dst_idx + 2] = 0;
                out[dst_idx + 3] = 0;
            } else {
                let inv_a = 1.0 / avg_a;
                let r_straight = ((sum_r * 0.25) * inv_a).clamp(0.0, 1.0);
                let g_straight = ((sum_g * 0.25) * inv_a).clamp(0.0, 1.0);
                let b_straight = ((sum_b * 0.25) * inv_a).clamp(0.0, 1.0);
                out[dst_idx] = linear_f32_to_srgb_u8(r_straight);
                out[dst_idx + 1] = linear_f32_to_srgb_u8(g_straight);
                out[dst_idx + 2] = linear_f32_to_srgb_u8(b_straight);
                out[dst_idx + 3] = a_u8;
            }
        }
    }
    out
}
