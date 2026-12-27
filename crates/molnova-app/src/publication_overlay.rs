//! Publication-Grade Offscreen RGBA8 Overlay Compositor (`v4.3.3`)
//!
//! 在无头 CLI (`molnova render --scene`) 与 GUI 导出中心 (`RenderPng` / `RenderTiff`) 离屏缓冲区上，
//! 使用 `egui::FontDefinitions::default()` 内置的嵌入式矢量 TTF 字体与 `ab_glyph` 进行零外部依赖光栅化：
//! - 双单位静电势色标棒 `ESP (kcal/mol | eV)` 与弱相互作用色标棒 `sign(λ₂)ρ (a.u.)`
//! - 精确物理世界尺度比例尺 `Scale Bar (Å / nm)`
//! - 严格遵循直通 (Straight) Alpha Porter-Duff `SRC_OVER` 合成，完美兼容透明底 (`Alpha=0`)、白底与暗黑底导出。

use crate::qc_studio::{QcSurfaceMode, QcVolumeStudio};
use crate::scene_contract::LoadedVolumeEntry;
use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use molnova_render::camera::{Camera, ProjectionMode};
use molnova_render::volume::SurfaceColorMap;
use std::sync::OnceLock;

/// 嵌入式矢量字体缓存（从 `egui` 内置 TTF 字节加载，无头 Linux Lavapipe / HPC 容器零系统字体依赖）
struct EmbeddedOverlayFonts {
    proportional: FontArc,
    monospace: FontArc,
}

fn try_load_system_ttf(candidates: &[std::path::PathBuf]) -> Option<FontArc> {
    for p in candidates {
        if p.is_file()
            && let Ok(bytes) = std::fs::read(p)
            && let Ok(arc) = FontArc::try_from_vec(bytes)
        {
            return Some(arc);
        }
    }
    None
}

fn embedded_fonts() -> Option<&'static EmbeddedOverlayFonts> {
    static FONTS: OnceLock<Option<EmbeddedOverlayFonts>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            // Tier 1: egui built-in font_data (when epaint_default_fonts is active)
            let defs = egui::FontDefinitions::default();
            let mut prop_opt = defs
                .font_data
                .get("Ubuntu-Light")
                .and_then(|d| FontArc::try_from_vec((*d.font).as_ref().to_vec()).ok());
            if prop_opt.is_none() {
                for d in defs.font_data.values() {
                    if let Ok(arc) = FontArc::try_from_vec((*d.font).as_ref().to_vec()) {
                        prop_opt = Some(arc);
                        break;
                    }
                }
            }
            let mut mono_opt = defs
                .font_data
                .get("Hack")
                .and_then(|d| FontArc::try_from_vec((*d.font).as_ref().to_vec()).ok());

            // Tier 2: OS standard vector TTF fonts (zero hardcoded personal paths)
            if prop_opt.is_none() || mono_opt.is_none() {
                let mut prop_cands = Vec::new();
                let mut mono_cands = Vec::new();
                #[cfg(target_os = "windows")]
                {
                    let windir =
                        std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
                    let fdir = std::path::PathBuf::from(windir).join("Fonts");
                    prop_cands.extend([
                        fdir.join("seguisb.ttf"),
                        fdir.join("segoeui.ttf"),
                        fdir.join("arial.ttf"),
                        fdir.join("calibri.ttf"),
                    ]);
                    mono_cands.extend([
                        fdir.join("consola.ttf"),
                        fdir.join("cour.ttf"),
                        fdir.join("seguisb.ttf"),
                    ]);
                }
                #[cfg(not(target_os = "windows"))]
                {
                    for p in [
                        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                        "/usr/share/fonts/dejavu/DejaVuSans.ttf",
                        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                        "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
                        "/System/Library/Fonts/Supplemental/Arial.ttf",
                        "/System/Library/Fonts/SFNS.ttf",
                    ] {
                        prop_cands.push(std::path::PathBuf::from(p));
                    }
                    for p in [
                        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
                        "/usr/share/fonts/dejavu/DejaVuSansMono.ttf",
                        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
                        "/System/Library/Fonts/Supplemental/Courier New.ttf",
                    ] {
                        mono_cands.push(std::path::PathBuf::from(p));
                    }
                }
                if prop_opt.is_none() {
                    prop_opt = try_load_system_ttf(&prop_cands);
                }
                if mono_opt.is_none() {
                    mono_opt = try_load_system_ttf(&mono_cands);
                }
            }

            let proportional = prop_opt.or_else(|| mono_opt.clone())?;
            let monospace = mono_opt.unwrap_or_else(|| proportional.clone());
            Some(EmbeddedOverlayFonts {
                proportional,
                monospace,
            })
        })
        .as_ref()
}

/// 离屏出版级色标棒参数
#[derive(Debug, Clone)]
pub struct PublicationColorbarSpec {
    pub is_esp_dual_unit: bool,
    pub colormap: SurfaceColorMap,
    pub min_au: f32,
    pub max_au: f32,
    pub unit_override: Option<String>,
}

/// 离屏出版级叠加层总配置
#[derive(Debug, Clone)]
pub struct PublicationOverlayConfig {
    pub dark_canvas: bool,
    pub colorbar: Option<PublicationColorbarSpec>,
    pub show_scale_bar: bool,
}

impl PublicationOverlayConfig {
    pub fn is_active(&self) -> bool {
        self.colorbar.is_some() || self.show_scale_bar
    }

    /// 从无头 `PreparedSceneBundle` 的 `overlays` 与已加载体积表面构造叠加配置
    pub fn from_headless_bundle(
        show_colorbar: bool,
        show_scale_bar: bool,
        colorbar_unit: Option<&str>,
        volumes: &[LoadedVolumeEntry],
        dark_canvas: bool,
    ) -> Self {
        let colorbar = if show_colorbar {
            volumes
                .iter()
                .find(|v| {
                    v.color_grid.is_some()
                        || matches!(
                            v.qc_mode,
                            QcSurfaceMode::EspMappedSurface | QcSurfaceMode::RdgWeakInteraction
                        )
                })
                .or_else(|| volumes.first())
                .map(|v| PublicationColorbarSpec {
                    is_esp_dual_unit: v.qc_mode == QcSurfaceMode::EspMappedSurface
                        || v.colormap == SurfaceColorMap::BwrEsp
                        || v.colormap == SurfaceColorMap::RwbEsp,
                    colormap: v.colormap,
                    min_au: v.range_au[0],
                    max_au: v.range_au[1],
                    unit_override: colorbar_unit.map(str::to_string),
                })
        } else {
            None
        };
        Self {
            dark_canvas,
            colorbar,
            show_scale_bar,
        }
    }

    /// 从交互式 GUI `QcVolumeStudio` 状态构造离屏导出叠加配置
    pub fn from_qc_studio(qc: &QcVolumeStudio, dark_canvas: bool) -> Self {
        Self {
            dark_canvas,
            colorbar: qc.active_publication_colorbar_spec(),
            show_scale_bar: qc.show_scale_bar,
        }
    }
}

#[inline]
fn blend_pixel_straight(rgba: &mut [u8], width: u32, height: u32, x: i32, y: i32, src: [u8; 4]) {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 || src[3] == 0 {
        return;
    }
    let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
    if src[3] == 255 || rgba[idx + 3] == 0 {
        if rgba[idx + 3] == 0 {
            rgba[idx] = src[0];
            rgba[idx + 1] = src[1];
            rgba[idx + 2] = src[2];
            rgba[idx + 3] = src[3];
            return;
        }
        if src[3] == 255 {
            rgba[idx] = src[0];
            rgba[idx + 1] = src[1];
            rgba[idx + 2] = src[2];
            rgba[idx + 3] = 255;
            return;
        }
    }
    let sa = (src[3] as f32) / 255.0;
    let da = (rgba[idx + 3] as f32) / 255.0;
    let out_a = (sa + da * (1.0 - sa)).clamp(0.0, 1.0);
    if out_a <= 1e-5 {
        return;
    }
    let w_dst = da * (1.0 - sa);
    for (c, &sc_u8) in src[..3].iter().enumerate() {
        let sc = (sc_u8 as f32) / 255.0;
        let dc = (rgba[idx + c] as f32) / 255.0;
        let oc = ((sc * sa + dc * w_dst) / out_a).clamp(0.0, 1.0);
        rgba[idx + c] = (oc * 255.0).round() as u8;
    }
    rgba[idx + 3] = (out_a * 255.0).round() as u8;
}

#[allow(clippy::too_many_arguments)]
fn fill_rounded_rect(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    radius: f32,
    fill: [u8; 4],
    border: [u8; 4],
    border_px: f32,
) {
    if w <= 0 || h <= 0 {
        return;
    }
    let r = radius.clamp(0.0, (w.min(h) as f32) * 0.5);
    let x1 = x0 + w;
    let y1 = y0 + h;
    let cx_min = x0 as f32 + r;
    let cx_max = x1 as f32 - r;
    let cy_min = y0 as f32 + r;
    let cy_max = y1 as f32 - r;

    for py in y0..y1 {
        let fy = py as f32 + 0.5;
        for px in x0..x1 {
            let fx = px as f32 + 0.5;
            let qx = if fx < cx_min {
                cx_min - fx
            } else if fx > cx_max {
                fx - cx_max
            } else {
                0.0
            };
            let qy = if fy < cy_min {
                cy_min - fy
            } else if fy > cy_max {
                fy - cy_max
            } else {
                0.0
            };
            let dist = (qx * qx + qy * qy).sqrt() - r;
            if dist <= 0.5 {
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                if fill[3] > 0 {
                    let mut c = fill;
                    c[3] = ((c[3] as f32) * cov).round() as u8;
                    blend_pixel_straight(rgba, width, height, px, py, c);
                }
                if border_px > 0.0 && border[3] > 0 && dist >= -border_px - 0.5 {
                    let bcov = if dist > -border_px + 0.5 {
                        cov
                    } else {
                        (dist + border_px + 0.5).clamp(0.0, 1.0) * cov
                    };
                    let mut bc = border;
                    bc[3] = ((bc[3] as f32) * bcov).round() as u8;
                    blend_pixel_straight(rgba, width, height, px, py, bc);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_solid_rect(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    color: [u8; 4],
) {
    for py in y0..(y0 + h) {
        for px in x0..(x0 + w) {
            blend_pixel_straight(rgba, width, height, px, py, color);
        }
    }
}

fn measure_text_width(font: &FontArc, px_size: f32, text: &str) -> f32 {
    let scaled = font.as_scaled(PxScale::from(px_size));
    let mut w = 0.0f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            w += scaled.kern(p, gid);
        }
        w += scaled.h_advance(gid);
        prev = Some(gid);
    }
    w
}

#[allow(clippy::too_many_arguments)]
fn draw_text_line(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    font: &FontArc,
    px_size: f32,
    x: f32,
    center_y: f32,
    align_center_x: bool,
    text: &str,
    color: [u8; 4],
) {
    let scaled = font.as_scaled(PxScale::from(px_size));
    let text_w = measure_text_width(font, px_size, text);
    let mut cursor_x = if align_center_x {
        x - 0.5 * text_w
    } else {
        x
    };
    let baseline_y = center_y + 0.34 * px_size;
    let mut prev = None;

    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            cursor_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(PxScale::from(px_size), point(cursor_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                if cov > 0.01 {
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    let mut c = color;
                    c[3] = ((color[3] as f32) * cov.clamp(0.0, 1.0)).round() as u8;
                    blend_pixel_straight(rgba, width, height, px, py, c);
                }
            });
        }
        cursor_x += scaled.h_advance(gid);
        prev = Some(gid);
    }
}

/// 将出版级双单位 ESP / RDG Colorbar 与世界尺度 Scale Bar 直接光栅化合成到离屏直通 sRGB RGBA8 缓冲区
pub fn composite_publication_overlays(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    camera: &Camera,
    cfg: &PublicationOverlayConfig,
) {
    if !cfg.is_active() || width < 160 || height < 160 || rgba.len() < (width as usize) * (height as usize) * 4 {
        return;
    }
    let fonts_opt = embedded_fonts();

    // 自适应画布短边缩放（640x480 保持紧凑，3900x2700 @ 600 DPI 自动平滑放大至印刷矢量精度）
    let short_edge = (width.min(height) as f32).max(160.0);
    let u = (short_edge / 540.0).clamp(0.72, 6.5);

    let fg = if cfg.dark_canvas {
        [238, 242, 250, 255]
    } else {
        [22, 26, 34, 255]
    };
    let panel_bg = if cfg.dark_canvas {
        [15, 18, 25, 224]
    } else {
        [255, 255, 255, 236]
    };
    let border = if cfg.dark_canvas {
        [78, 88, 108, 196]
    } else {
        [182, 190, 206, 230]
    };
    let border_px = (1.1 * u).clamp(1.0, 5.0);

    // 1. 垂直出版级 Colorbar（左侧居中）
    if let Some(ref cb) = cfg.colorbar {
        let title = if let Some(ref u_str) = cb.unit_override {
            match u_str.trim().to_ascii_lowercase().as_str() {
                "kcal/mol" | "kcal_mol" => "ESP (kcal/mol)",
                "ev" => "ESP (eV)",
                "au" | "a.u." => {
                    if cb.is_esp_dual_unit {
                        "ESP (a.u.)"
                    } else if fonts_opt.is_some_and(|f| {
                        f.proportional.glyph_id('λ').0 != 0 && f.proportional.glyph_id('₂').0 != 0
                    }) {
                        "sign(λ₂)ρ (a.u.)"
                    } else {
                        "sign(l2)rho (a.u.)"
                    }
                }
                _ => {
                    if cb.is_esp_dual_unit {
                        "ESP (kcal/mol | eV)"
                    } else {
                        "sign(l2)rho (a.u.)"
                    }
                }
            }
        } else if cb.is_esp_dual_unit {
            "ESP (kcal/mol | eV)"
        } else if fonts_opt.is_some_and(|f| {
            f.proportional.glyph_id('λ').0 != 0 && f.proportional.glyph_id('₂').0 != 0
        }) {
            "sign(λ₂)ρ (a.u.)"
        } else if fonts_opt.is_some_and(|f| f.proportional.glyph_id('λ').0 != 0) {
            "sign(λ2)ρ (a.u.)"
        } else {
            "sign(l2)rho (a.u.)"
        };

        let title_px = (11.5 * u).clamp(9.0, 72.0);
        let tick_px = (10.5 * u).clamp(8.5, 64.0);

        let format_tick = |val_au: f32| -> String {
            if let Some(ref u_str) = cb.unit_override {
                match u_str.trim().to_ascii_lowercase().as_str() {
                    "kcal/mol" | "kcal_mol" => return format!("{:+.1}", val_au * 627.509_46),
                    "ev" => return format!("{:+.2}", val_au * 27.211_386),
                    "au" | "a.u." => return format!("{:+.3}", val_au),
                    _ => {}
                }
            }
            if cb.is_esp_dual_unit {
                format!("{:+.1} | {:+.2}", val_au * 627.509_46, val_au * 27.211_386)
            } else {
                format!("{:+.3}", val_au)
            }
        };

        let ticks = [
            (0.0f32, format_tick(cb.max_au)),
            (0.5f32, format_tick(0.5 * (cb.min_au + cb.max_au))),
            (1.0f32, format_tick(cb.min_au)),
        ];
        let max_tick_w = if let Some(fonts) = fonts_opt {
            ticks
                .iter()
                .map(|(_, s)| measure_text_width(&fonts.monospace, tick_px, s))
                .fold(0.0f32, f32::max)
        } else {
            72.0 * u
        };
        let title_w = if let Some(fonts) = fonts_opt {
            measure_text_width(&fonts.proportional, title_px, title)
        } else {
            92.0 * u
        };

        let pad_x = (11.0 * u).round() as i32;
        let bar_w = (16.0 * u).round().max(10.0) as i32;
        let bar_h = (176.0 * u).round().max(96.0) as i32;
        let tick_gap = (7.0 * u).round() as i32;
        let inner_w = (bar_w as f32 + tick_gap as f32 + max_tick_w).max(title_w);
        let card_w = (inner_w.ceil() as i32 + pad_x * 2).min((width as i32) - 16);
        let header_h = (26.0 * u).round() as i32;
        let card_h = (header_h + bar_h + (14.0 * u).round() as i32).min((height as i32) - 16);

        let card_x = (14.0 * u).round() as i32;
        let card_y = ((height as i32) - card_h) / 2;

        fill_rounded_rect(
            rgba,
            width,
            height,
            card_x,
            card_y,
            card_w,
            card_h,
            8.0 * u,
            panel_bg,
            border,
            border_px,
        );

        if let Some(fonts) = fonts_opt {
            draw_text_line(
                rgba,
                width,
                height,
                &fonts.proportional,
                title_px,
                card_x as f32 + (card_w as f32) * 0.5,
                card_y as f32 + (13.5 * u),
                true,
                title,
                fg,
            );
        }

        let bar_x = card_x + pad_x;
        let bar_y = card_y + header_h;
        let actual_bar_h = (card_h - header_h - (12.0 * u).round() as i32).max(32);

        for row in 0..actual_bar_h {
            let t = 1.0 - (row as f32 + 0.5) / (actual_bar_h as f32);
            let rgb = cb.colormap.sample_srgb(t);
            fill_solid_rect(
                rgba,
                width,
                height,
                bar_x,
                bar_y + row,
                bar_w,
                1,
                [rgb[0], rgb[1], rgb[2], 255],
            );
        }
        // 渐变条外边框
        let b_thick = (1.0 * u).round().max(1.0) as i32;
        fill_solid_rect(rgba, width, height, bar_x, bar_y, bar_w, b_thick, border);
        fill_solid_rect(
            rgba,
            width,
            height,
            bar_x,
            bar_y + actual_bar_h - b_thick,
            bar_w,
            b_thick,
            border,
        );
        fill_solid_rect(rgba, width, height, bar_x, bar_y, b_thick, actual_bar_h, border);
        fill_solid_rect(
            rgba,
            width,
            height,
            bar_x + bar_w - b_thick,
            bar_y,
            b_thick,
            actual_bar_h,
            border,
        );

        for (frac, lbl) in &ticks {
            let ty = bar_y as f32 + frac * (actual_bar_h - 1) as f32;
            fill_solid_rect(
                rgba,
                width,
                height,
                bar_x + bar_w,
                ty.round() as i32,
                (3.5 * u).round().max(2.0) as i32,
                b_thick,
                fg,
            );
            if let Some(fonts) = fonts_opt {
                draw_text_line(
                    rgba,
                    width,
                    height,
                    &fonts.monospace,
                    tick_px,
                    (bar_x + bar_w + tick_gap) as f32,
                    ty,
                    false,
                    lbl,
                    fg,
                );
            }
        }
    }

    // 2. 右下角世界尺度比例尺 Scale Bar (Å / nm)
    if cfg.show_scale_bar {
        let dist = (camera.eye - camera.target).norm().max(0.5);
        let visible_world_h = match camera.projection {
            ProjectionMode::Perspective | ProjectionMode::Orthographic => {
                2.0 * dist * (camera.fov_y * 0.5).tan()
            }
        };
        let px_per_ang = ((height as f32) / visible_world_h.max(1e-3)).max(0.01);
        let target_px = 105.0 * u;
        let target_ang = target_px / px_per_ang;
        let nice_vals = [0.5f32, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0];
        let bar_ang = nice_vals
            .iter()
            .copied()
            .min_by(|a, b| (*a - target_ang).abs().total_cmp(&(*b - target_ang).abs()))
            .unwrap_or(5.0);
        let bar_px = (bar_ang * px_per_ang)
            .clamp(36.0 * u, (width as f32 * 0.38).max(48.0))
            .round() as i32;

        let ang_unit = if fonts_opt.is_some_and(|f| f.monospace.glyph_id('Å').0 != 0) {
            "Å"
        } else {
            "A"
        };
        let lbl = if bar_ang >= 10.0 {
            format!("{bar_ang:.0} {ang_unit} ({:.1} nm)", bar_ang * 0.1)
        } else if (bar_ang - bar_ang.round()).abs() < 1e-3 {
            format!("{bar_ang:.0} {ang_unit}")
        } else {
            format!("{bar_ang:.1} {ang_unit}")
        };

        let font_px = (11.5 * u).clamp(9.0, 68.0);
        let lbl_w = if let Some(fonts) = fonts_opt {
            measure_text_width(&fonts.monospace, font_px, &lbl).ceil() as i32
        } else {
            (48.0 * u).round() as i32
        };
        let content_w = bar_px.max(lbl_w);
        let pad_x = (12.0 * u).round() as i32;
        let pill_w = content_w + pad_x * 2;
        let pill_h = (34.0 * u).round() as i32;
        let margin = (16.0 * u).round() as i32;

        let pill_x = (width as i32 - margin - pill_w).max(8);
        let pill_y = (height as i32 - margin - pill_h).max(8);

        fill_rounded_rect(
            rgba,
            width,
            height,
            pill_x,
            pill_y,
            pill_w,
            pill_h,
            6.5 * u,
            panel_bg,
            border,
            border_px,
        );

        let line_y = pill_y + pill_h - (10.0 * u).round() as i32;
        let line_x0 = pill_x + (pill_w - bar_px) / 2;
        let line_thick = (2.4 * u).round().max(2.0) as i32;
        let cap_h = (8.0 * u).round().max(5.0) as i32;

        fill_solid_rect(
            rgba,
            width,
            height,
            line_x0,
            line_y - line_thick / 2,
            bar_px,
            line_thick,
            fg,
        );
        fill_solid_rect(
            rgba,
            width,
            height,
            line_x0,
            line_y - cap_h / 2,
            line_thick,
            cap_h,
            fg,
        );
        fill_solid_rect(
            rgba,
            width,
            height,
            line_x0 + bar_px - line_thick,
            line_y - cap_h / 2,
            line_thick,
            cap_h,
            fg,
        );

        if let Some(fonts) = fonts_opt {
            draw_text_line(
                rgba,
                width,
                height,
                &fonts.monospace,
                font_px,
                (pill_x as f32) + (pill_w as f32) * 0.5,
                (pill_y as f32) + (12.0 * u),
                true,
                &lbl,
                fg,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publication_overlay_rasterizes_colorbar_and_scalebar_on_transparent_canvas() {
        let (w, h) = (640u32, 480u32);
        let mut rgba = vec![0u8; (w * h * 4) as usize];
        let mut cam = Camera::new();
        cam.projection = ProjectionMode::Orthographic;
        cam.fit_bounds([-5.0, -5.0, -5.0], [5.0, 5.0, 5.0]);

        let cfg = PublicationOverlayConfig {
            dark_canvas: false,
            colorbar: Some(PublicationColorbarSpec {
                is_esp_dual_unit: true,
                colormap: SurfaceColorMap::BwrEsp,
                min_au: -0.03,
                max_au: 0.03,
                unit_override: None,
            }),
            show_scale_bar: true,
        };
        composite_publication_overlays(&mut rgba, w, h, &cam, &cfg);

        // Center of canvas must remain completely untouched (transparent Alpha = 0)
        let center_idx = ((h as usize / 2) * (w as usize) + (w as usize / 2)) * 4;
        assert_eq!(rgba[center_idx + 3], 0);

        // Left colorbar region and bottom-right scale bar region must have crisp opaque/translucent pixels
        let mut left_active = 0usize;
        let mut bottom_right_active = 0usize;
        for y in 120..360 {
            for x in 12..140 {
                if rgba[(y * (w as usize) + x) * 4 + 3] > 180 {
                    left_active += 1;
                }
            }
        }
        for y in 420..475 {
            for x in 460..630 {
                if rgba[(y * (w as usize) + x) * 4 + 3] > 180 {
                    bottom_right_active += 1;
                }
            }
        }
        assert!(left_active > 1500, "ESP colorbar must be rasterized (got {left_active} px)");
        assert!(
            bottom_right_active > 600,
            "Scale bar must be rasterized (got {bottom_right_active} px)"
        );
    }
}
