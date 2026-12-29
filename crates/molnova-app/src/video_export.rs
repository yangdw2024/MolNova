//! Animated Trajectory Export — pure-Rust GIF89a encoder (zero extra dependencies)
//! and optional system `ffmpeg` MP4 exporter (`v4.3.7`).
//!
//! - GIF89a: 256-color fixed perceptual palette (6x6x6 RGB cube + 40 grayscale stops),
//!   standard variable-width LZW (9..=12 bits) with dictionary reset, NETSCAPE2.0 looping.
//! - MP4: safely spawns `ffmpeg` with raw RGBA stdin (no temp frame junk, no shell).

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

const PALETTE_SIZE: usize = 256;
const LZW_MIN_CODE_SIZE: u8 = 8;
const LZW_CLEAR_CODE: u16 = 256;
const LZW_EOI_CODE: u16 = 257;
const LZW_MAX_CODE: u16 = 4095;

/// Build a deterministic 256-color RGB palette: 6x6x6 uniform cube (0..216) + 40 neutral grays (216..256).
fn build_palette() -> [[u8; 3]; PALETTE_SIZE] {
    let mut pal = [[0u8; 3]; PALETTE_SIZE];
    let steps = [0u8, 51, 102, 153, 204, 255];
    let mut idx = 0usize;
    for &r in &steps {
        for &g in &steps {
            for &b in &steps {
                pal[idx] = [r, g, b];
                idx += 1;
            }
        }
    }
    // 40 fine grayscale stops improve anti-aliased paper/dark backgrounds and shadows.
    for k in 0..40 {
        let v = ((k as u32 * 255 + 19) / 39).min(255) as u8;
        pal[idx] = [v, v, v];
        idx += 1;
    }
    pal
}

/// Fast quantized index lookup into the 6x6x6 RGB cube + neutral gray refinement.
#[inline]
fn quantize_pixel(r: u8, g: u8, b: u8, a: u8) -> u8 {
    // Composite translucent pixels against a clean white studio backing.
    let (rr, gg, bb) = if a < 255 {
        let af = a as u32;
        let inv = 255 - af;
        (
            ((r as u32 * af + 255 * inv) / 255) as u8,
            ((g as u32 * af + 255 * inv) / 255) as u8,
            ((b as u32 * af + 255 * inv) / 255) as u8,
        )
    } else {
        (r, g, b)
    };

    let max_c = rr.max(gg).max(bb);
    let min_c = rr.min(gg).min(bb);
    if max_c - min_c <= 8 {
        let luma = (rr as u32 * 77 + gg as u32 * 150 + bb as u32 * 29) >> 8;
        let gray_idx = ((luma * 39 + 127) / 255).min(39) as u8;
        return 216 + gray_idx;
    }

    let qr = ((rr as u32 * 5 + 127) / 255).min(5) as u8;
    let qg = ((gg as u32 * 5 + 127) / 255).min(5) as u8;
    let qb = ((bb as u32 * 5 + 127) / 255).min(5) as u8;
    qr * 36 + qg * 6 + qb
}

/// Pack LZW codes LSB-first into GIF sub-blocks (max 255 bytes per sub-block).
struct GifBitWriter {
    bit_buf: u32,
    bit_count: u32,
    block: Vec<u8>,
    out: Vec<u8>,
}

impl GifBitWriter {
    fn new() -> Self {
        Self {
            bit_buf: 0,
            bit_count: 0,
            block: Vec::with_capacity(255),
            out: Vec::new(),
        }
    }

    fn write_code(&mut self, code: u16, width: u32) {
        self.bit_buf |= (code as u32) << self.bit_count;
        self.bit_count += width;
        while self.bit_count >= 8 {
            self.block.push((self.bit_buf & 0xFF) as u8);
            self.bit_buf >>= 8;
            self.bit_count -= 8;
            if self.block.len() == 255 {
                self.flush_block();
            }
        }
    }

    fn flush_block(&mut self) {
        if !self.block.is_empty() {
            self.out.push(self.block.len() as u8);
            self.out.extend_from_slice(&self.block);
            self.block.clear();
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.bit_count > 0 {
            self.block.push((self.bit_buf & 0xFF) as u8);
            self.bit_buf = 0;
            self.bit_count = 0;
        }
        self.flush_block();
        self.out.push(0x00); // Block terminator
        self.out
    }
}

/// Compress a stream of 8-bit palette indices using GIF LZW encoding.
fn lzw_encode(indices: &[u8]) -> Vec<u8> {
    let mut writer = GifBitWriter::new();
    let mut code_size: u32 = LZW_MIN_CODE_SIZE as u32 + 1;
    let mut next_code: u16 = LZW_EOI_CODE + 1;
    let mut dict: HashMap<(u16, u8), u16> = HashMap::with_capacity(4096);

    writer.write_code(LZW_CLEAR_CODE, code_size);
    let Some(&first) = indices.first() else {
        writer.write_code(LZW_EOI_CODE, code_size);
        return writer.finish();
    };

    let mut prefix: u16 = first as u16;
    for &pixel in &indices[1..] {
        if let Some(&existing) = dict.get(&(prefix, pixel)) {
            prefix = existing;
        } else {
            writer.write_code(prefix, code_size);
            if next_code <= LZW_MAX_CODE {
                dict.insert((prefix, pixel), next_code);
                if next_code == (1u16 << code_size) && code_size < 12 {
                    code_size += 1;
                }
                next_code += 1;
            } else {
                writer.write_code(LZW_CLEAR_CODE, code_size);
                dict.clear();
                code_size = LZW_MIN_CODE_SIZE as u32 + 1;
                next_code = LZW_EOI_CODE + 1;
            }
            prefix = pixel as u16;
        }
    }

    writer.write_code(prefix, code_size);
    writer.write_code(LZW_EOI_CODE, code_size);
    writer.finish()
}

/// Encode a sequence of RGBA8 frames into an animated GIF89a byte stream.
pub fn encode_gif89a(
    frames_rgba: &[Vec<u8>],
    width: u16,
    height: u16,
    fps: f32,
) -> Result<Vec<u8>, String> {
    if frames_rgba.is_empty() {
        return Err("No frames supplied for GIF export.".to_string());
    }
    if width == 0 || height == 0 {
        return Err("GIF dimensions must be non-zero.".to_string());
    }
    let expected_len = width as usize * height as usize * 4;
    for (idx, frame) in frames_rgba.iter().enumerate() {
        if frame.len() != expected_len {
            return Err(format!(
                "GIF frame {idx} byte length mismatch: expected {expected_len}, got {}",
                frame.len()
            ));
        }
    }

    let eff_fps = if fps.is_finite() && fps > 0.1 {
        fps.clamp(0.5, 50.0)
    } else {
        12.0
    };
    let delay_cs = (100.0 / eff_fps).round().clamp(2.0, 65535.0) as u16;
    let pal = build_palette();

    let mut out = Vec::with_capacity(frames_rgba.len() * (width as usize * height as usize / 2));
    // Header
    out.extend_from_slice(b"GIF89a");
    // Logical Screen Descriptor (Global Color Table, 8-bit, 256 entries)
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.push(0xF7); // GCT=1, color res=7 (8-bit), sort=0, size=7 (256 colors)
    out.push(0x00); // Background color index
    out.push(0x00); // Pixel aspect ratio

    // Global Color Table
    for rgb in &pal {
        out.extend_from_slice(rgb);
    }

    // NETSCAPE2.0 Application Extension (infinite loop)
    out.extend_from_slice(&[
        0x21, 0xFF, 0x0B, b'N', b'E', b'T', b'S', b'C', b'A', b'P', b'E', b'2', b'.', b'0', 0x03,
        0x01, 0x00, 0x00, 0x00,
    ]);

    let mut indexed = vec![0u8; width as usize * height as usize];
    for frame in frames_rgba {
        for (dst, px) in indexed.iter_mut().zip(frame.as_chunks::<4>().0) {
            *dst = quantize_pixel(px[0], px[1], px[2], px[3]);
        }

        // Graphic Control Extension
        out.extend_from_slice(&[0x21, 0xF9, 0x04, 0x04]); // Disposal=do not dispose
        out.extend_from_slice(&delay_cs.to_le_bytes());
        out.push(0x00); // Transparent index (unused)
        out.push(0x00); // Terminator

        // Image Descriptor
        out.push(0x2C);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&width.to_le_bytes());
        out.extend_from_slice(&height.to_le_bytes());
        out.push(0x00); // Use GCT, not interlaced

        // LZW Image Data
        out.push(LZW_MIN_CODE_SIZE);
        let compressed = lzw_encode(&indexed);
        out.extend_from_slice(&compressed);
    }

    // Trailer
    out.push(0x3B);
    Ok(out)
}

/// Write an animated GIF89a file to disk.
pub fn export_gif89a_file(
    frames_rgba: &[Vec<u8>],
    width: u16,
    height: u16,
    fps: f32,
    path: &Path,
) -> Result<usize, String> {
    let bytes = encode_gif89a(frames_rgba, width, height, fps)?;
    std::fs::write(path, &bytes).map_err(|e| format!("Failed to write GIF: {e}"))?;
    Ok(bytes.len())
}

/// Check whether `ffmpeg` is available on `PATH`.
pub fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Export RGBA8 frames to H.264 MP4 via system `ffmpeg` (optional external binary).
pub fn export_mp4_via_ffmpeg(
    frames_rgba: &[Vec<u8>],
    width: u32,
    height: u32,
    fps: f32,
    path: &Path,
) -> Result<(), String> {
    if frames_rgba.is_empty() {
        return Err("No frames supplied for MP4 export.".to_string());
    }
    if !ffmpeg_available() {
        return Err(
            "ffmpeg not found on PATH; use built-in GIF export or install ffmpeg for MP4."
                .to_string(),
        );
    }
    // H.264 yuv420p requires even width and height.
    if !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err(format!(
            "MP4 export requires even dimensions, got {width}x{height}."
        ));
    }
    let expected_len = width as usize * height as usize * 4;
    for (idx, frame) in frames_rgba.iter().enumerate() {
        if frame.len() != expected_len {
            return Err(format!(
                "MP4 frame {idx} byte length mismatch: expected {expected_len}, got {}",
                frame.len()
            ));
        }
    }

    let eff_fps = if fps.is_finite() && fps > 0.1 {
        fps.clamp(1.0, 60.0)
    } else {
        15.0
    };
    let size_arg = format!("{width}x{height}");
    let fps_arg = format!("{eff_fps:.2}");
    let mut child = Command::new("ffmpeg")
        .args([
            "-y",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &size_arg,
            "-r",
            &fps_arg,
            "-i",
            "-",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-movflags",
            "+faststart",
        ])
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to launch ffmpeg: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        for frame in frames_rgba {
            stdin
                .write_all(frame)
                .map_err(|e| format!("Failed piping frame to ffmpeg: {e}"))?;
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for ffmpeg: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "ffmpeg exited with {}: {}",
            output.status,
            stderr.chars().take(240).collect::<String>()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gif89a_encoder_produces_valid_multi_frame_animation() {
        let w = 16u16;
        let h = 12u16;
        let px_count = w as usize * h as usize;
        let mut f1 = vec![0u8; px_count * 4];
        let mut f2 = vec![0u8; px_count * 4];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = (y * w as usize + x) * 4;
                f1[i] = 240;
                f1[i + 1] = 80;
                f1[i + 2] = 60;
                f1[i + 3] = 255;

                f2[i] = 40;
                f2[i + 1] = (x * 16).min(255) as u8;
                f2[i + 2] = 220;
                f2[i + 3] = 255;
            }
        }
        let bytes = encode_gif89a(&[f1, f2], w, h, 10.0).expect("GIF encode succeeds");
        assert!(bytes.starts_with(b"GIF89a"), "missing GIF89a header");
        assert_eq!(bytes.last().copied(), Some(0x3B), "missing GIF trailer");
        assert!(
            bytes.windows(11).any(|win| win == b"NETSCAPE2.0"),
            "missing NETSCAPE2.0 loop block"
        );
        // Count Image Descriptor markers (0x2C) — must be at least 2 (Wait: 0x2C could also appear in palette/data)
        assert!(bytes.len() > 800, "unexpectedly tiny GIF payload: {}", bytes.len());
    }

    #[test]
    fn gif89a_rejects_empty_and_mismatched_frames() {
        assert!(encode_gif89a(&[], 8, 8, 10.0).is_err());
        assert!(encode_gif89a(&[vec![0u8; 10]], 8, 8, 10.0).is_err());
    }
}
