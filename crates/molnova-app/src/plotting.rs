//! Interactive 2D Scientific Plotting & Publication Vector SVG Exporter (Phase D)
//!
//! Supports:
//! - Multi-series interactive line plots (with hover crosshair, readout pill & click-to-seek index)
//! - Grouped bar histograms (orientation angle P(theta), dihedral distributions)
//! - 2D heatmaps (pi-pi distance vs plane angle, 2D Cube slice planes) with BWR / Viridis / BGR colormaps
//! - RDG vs sign(lambda2)*rho scatter with live horizontal drag-brush selection for 3D isosurface sync
//! - Clean publication-ready SVG exports for lines, histograms & heatmaps

use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use molnova_science::advanced_analysis::RdgScatterPoint;

/// Single curve series for line plots & SVG export
#[derive(Clone, Copy)]
pub struct PlotSeries<'a> {
    pub label: &'a str,
    pub color: Color32,
    pub xs: &'a [f64],
    pub ys: &'a [f64],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeatmapColorScale {
    Viridis,
    BwrDiverging,
    ThermalOrange,
}

impl HeatmapColorScale {
    pub fn sample(self, t: f32) -> Color32 {
        let u = t.clamp(0.0, 1.0);
        match self {
            Self::Viridis => {
                // Dark Indigo -> Teal -> Green -> Bright Yellow
                let stops: [(f32, [u8; 3]); 5] = [
                    (0.00, [30, 27, 75]),
                    (0.25, [59, 82, 139]),
                    (0.50, [33, 145, 140]),
                    (0.75, [94, 201, 98]),
                    (1.00, [253, 231, 37]),
                ];
                lerp_stops(&stops, u)
            }
            Self::BwrDiverging => {
                let stops: [(f32, [u8; 3]); 3] = [
                    (0.0, [37, 99, 235]),
                    (0.5, [248, 250, 252]),
                    (1.0, [220, 38, 38]),
                ];
                lerp_stops(&stops, u)
            }
            Self::ThermalOrange => {
                let stops: [(f32, [u8; 3]); 4] = [
                    (0.00, [15, 23, 42]),
                    (0.35, [30, 64, 175]),
                    (0.70, [249, 115, 22]),
                    (1.00, [254, 240, 138]),
                ];
                lerp_stops(&stops, u)
            }
        }
    }
}

fn lerp_stops(stops: &[(f32, [u8; 3])], u: f32) -> Color32 {
    for w in stops.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if u <= t1 {
            let f = ((u - t0) / (t1 - t0).max(1e-5)).clamp(0.0, 1.0);
            let ch = |a: u8, b: u8| -> u8 { ((a as f32) * (1.0 - f) + (b as f32) * f).round() as u8 };
            return Color32::from_rgb(ch(c0[0], c1[0]), ch(c0[1], c1[1]), ch(c0[2], c1[2]));
        }
    }
    let c = stops.last().map(|x| x.1).unwrap_or([255, 255, 255]);
    Color32::from_rgb(c[0], c[1], c[2])
}

/// Interactive multi-series line plot with crosshair & click-to-index callback (e.g. click RMSD -> seek frame)
pub fn draw_interactive_line_plot(
    ui: &mut egui::Ui,
    dark_mode: bool,
    title: &str,
    x_label: &str,
    y_label: &str,
    series: &[PlotSeries<'_>],
    height: f32,
) -> Option<usize> {
    let w = ui.available_width().max(240.0);
    let h = height.max(120.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    let bg = if dark_mode {
        Color32::from_rgb(13, 18, 28)
    } else {
        Color32::from_rgb(248, 250, 252)
    };
    let border = if dark_mode {
        Color32::from_rgb(44, 58, 82)
    } else {
        Color32::from_rgb(203, 213, 225)
    };
    let grid_col = if dark_mode {
        Color32::from_rgb(30, 41, 59)
    } else {
        Color32::from_rgb(226, 232, 240)
    };
    let text_col = if dark_mode {
        Color32::from_rgb(226, 232, 240)
    } else {
        Color32::from_rgb(30, 41, 59)
    };
    let muted_col = if dark_mode {
        Color32::from_rgb(148, 163, 184)
    } else {
        Color32::from_rgb(100, 116, 139)
    };

    painter.rect(rect, CornerRadius::same(6), bg, Stroke::new(1.0, border), egui::StrokeKind::Middle);

    let plot_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + 54.0, rect.min.y + 26.0),
        Pos2::new(rect.max.x - 14.0, rect.max.y - 26.0),
    );
    painter.text(
        Pos2::new(rect.min.x + 10.0, rect.min.y + 7.0),
        egui::Align2::LEFT_TOP,
        title,
        FontId::proportional(12.0),
        text_col,
    );

    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    for s in series {
        for (&x, &y) in s.xs.iter().zip(s.ys.iter()) {
            if x.is_finite() && y.is_finite() {
                x_min = x_min.min(x);
                x_max = x_max.max(x);
                y_min = y_min.min(y);
                y_max = y_max.max(y);
            }
        }
    }
    if !x_min.is_finite() || !y_min.is_finite() {
        painter.text(
            plot_rect.center(),
            egui::Align2::CENTER_CENTER,
            "暂无有效数据",
            FontId::proportional(11.5),
            muted_col,
        );
        return None;
    }
    if (x_max - x_min).abs() < 1e-9 {
        x_max = x_min + 1.0;
    }
    if (y_max - y_min).abs() < 1e-9 {
        y_max = y_min + 1.0;
    }
    let y_pad = (y_max - y_min) * 0.08;
    y_min -= y_pad;
    y_max += y_pad;

    // Grid & ticks
    for k in 0..=4 {
        let f = k as f32 / 4.0;
        let py = plot_rect.max.y - f * plot_rect.height();
        painter.line_segment(
            [Pos2::new(plot_rect.min.x, py), Pos2::new(plot_rect.max.x, py)],
            Stroke::new(1.0, grid_col),
        );
        let yv = y_min + (y_max - y_min) * (f as f64);
        painter.text(
            Pos2::new(plot_rect.min.x - 5.0, py),
            egui::Align2::RIGHT_CENTER,
            format_axis_num(yv),
            FontId::monospace(9.5),
            muted_col,
        );

        let px = plot_rect.min.x + f * plot_rect.width();
        painter.line_segment(
            [Pos2::new(px, plot_rect.min.y), Pos2::new(px, plot_rect.max.y)],
            Stroke::new(1.0, grid_col),
        );
        if k == 0 || k == 2 || k == 4 {
            let xv = x_min + (x_max - x_min) * (f as f64);
            painter.text(
                Pos2::new(px, plot_rect.max.y + 3.0),
                egui::Align2::CENTER_TOP,
                format_axis_num(xv),
                FontId::monospace(9.5),
                muted_col,
            );
        }
    }

    painter.text(
        Pos2::new(plot_rect.center().x, rect.max.y - 4.0),
        egui::Align2::CENTER_BOTTOM,
        x_label,
        FontId::proportional(10.0),
        muted_col,
    );
    painter.text(
        Pos2::new(rect.min.x + 8.0, plot_rect.center().y),
        egui::Align2::LEFT_CENTER,
        y_label,
        FontId::proportional(10.0),
        muted_col,
    );

    // Curves + Legend
    let mut lx = rect.max.x - 10.0;
    for s in series.iter().rev() {
        let mut pts = Vec::new();
        let step = (s.xs.len() / 600).max(1);
        for (&x, &y) in s.xs.iter().zip(s.ys.iter()).step_by(step) {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let fx = ((x - x_min) / (x_max - x_min)) as f32;
            let fy = ((y - y_min) / (y_max - y_min)) as f32;
            pts.push(Pos2::new(
                plot_rect.min.x + fx * plot_rect.width(),
                plot_rect.max.y - fy * plot_rect.height(),
            ));
        }
        if pts.len() >= 2 {
            painter.add(egui::Shape::line(pts, Stroke::new(1.9, s.color)));
        }
        if !s.label.is_empty() {
            let galley = painter.layout_no_wrap(s.label.to_string(), FontId::proportional(10.0), text_col);
            let tw = galley.size().x;
            lx -= tw + 16.0;
            painter.line_segment(
                [Pos2::new(lx - 10.0, rect.min.y + 13.0), Pos2::new(lx - 2.0, rect.min.y + 13.0)],
                Stroke::new(2.2, s.color),
            );
            painter.galley(Pos2::new(lx, rect.min.y + 7.0), galley, text_col);
        }
    }

    // Hover crosshair + click nearest sample index
    let mut clicked_idx = None;
    if let Some(pointer) = resp.hover_pos()
        && plot_rect.contains(pointer)
        && let Some(first) = series.first()
        && !first.xs.is_empty()
    {
        let frac = ((pointer.x - plot_rect.min.x) / plot_rect.width().max(1.0)) as f64;
        let target_x = x_min + frac * (x_max - x_min);
        let mut best_i = 0usize;
        let mut best_d = f64::INFINITY;
        for (i, &x) in first.xs.iter().enumerate() {
            let d = (x - target_x).abs();
            if d < best_d {
                best_d = d;
                best_i = i;
            }
        }
        let vx = plot_rect.min.x
            + (((first.xs[best_i] - x_min) / (x_max - x_min)) as f32) * plot_rect.width();
        painter.line_segment(
            [Pos2::new(vx, plot_rect.min.y), Pos2::new(vx, plot_rect.max.y)],
            Stroke::new(1.0, Color32::from_rgb(148, 163, 184)),
        );
        let yv = first.ys.get(best_i).copied().unwrap_or(0.0);
        let tip = format!("{} = {:.3}, {} = {:.3}", x_label, first.xs[best_i], y_label, yv);
        painter.text(
            Pos2::new(plot_rect.min.x + 6.0, plot_rect.min.y + 4.0),
            egui::Align2::LEFT_TOP,
            tip,
            FontId::monospace(10.0),
            Color32::from_rgb(56, 189, 248),
        );
        if resp.clicked() {
            clicked_idx = Some(best_i);
        }
    }
    clicked_idx
}

/// Multi-series grouped histogram bar plot
#[allow(clippy::too_many_arguments)]
pub fn draw_histogram_plot(
    ui: &mut egui::Ui,
    dark_mode: bool,
    title: &str,
    x_label: &str,
    y_label: &str,
    bin_centers: &[f64],
    series: &[(&str, Color32, &[f64])],
    height: f32,
) {
    let w = ui.available_width().max(240.0);
    let h = height.max(120.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let painter = ui.painter_at(rect);

    let bg = if dark_mode {
        Color32::from_rgb(13, 18, 28)
    } else {
        Color32::from_rgb(248, 250, 252)
    };
    let border = if dark_mode {
        Color32::from_rgb(44, 58, 82)
    } else {
        Color32::from_rgb(203, 213, 225)
    };
    let text_col = if dark_mode {
        Color32::from_rgb(226, 232, 240)
    } else {
        Color32::from_rgb(30, 41, 59)
    };
    let muted_col = if dark_mode {
        Color32::from_rgb(148, 163, 184)
    } else {
        Color32::from_rgb(100, 116, 139)
    };

    painter.rect(rect, CornerRadius::same(6), bg, Stroke::new(1.0, border), egui::StrokeKind::Middle);
    painter.text(
        Pos2::new(rect.min.x + 10.0, rect.min.y + 7.0),
        egui::Align2::LEFT_TOP,
        title,
        FontId::proportional(12.0),
        text_col,
    );

    let n_bins = bin_centers.len();
    if n_bins == 0 || series.is_empty() {
        return;
    }
    let y_max = series
        .iter()
        .flat_map(|(_, _, ys)| ys.iter().copied())
        .fold(0.0f64, f64::max)
        .max(1.0)
        * 1.1;

    let plot_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + 48.0, rect.min.y + 26.0),
        Pos2::new(rect.max.x - 14.0, rect.max.y - 26.0),
    );
    let bin_w = plot_rect.width() / n_bins as f32;
    let m_ser = series.len().max(1);
    let bar_w = ((bin_w - 2.0) / m_ser as f32).max(2.0);

    for (b, &bin_c) in bin_centers.iter().enumerate().take(n_bins) {
        let bx0 = plot_rect.min.x + b as f32 * bin_w + 1.0;
        for (si, (_, col, vals)) in series.iter().enumerate() {
            let v = vals.get(b).copied().unwrap_or(0.0).max(0.0);
            let frac = (v / y_max).clamp(0.0, 1.0) as f32;
            let bh = frac * plot_rect.height();
            let bar = Rect::from_min_max(
                Pos2::new(bx0 + si as f32 * bar_w, plot_rect.max.y - bh),
                Pos2::new(bx0 + (si + 1) as f32 * bar_w - 0.5, plot_rect.max.y),
            );
            painter.rect_filled(bar, CornerRadius::same(2), *col);
        }
        if b == 0 || b == n_bins / 2 || b == n_bins - 1 {
            painter.text(
                Pos2::new(bx0 + bin_w * 0.5, plot_rect.max.y + 3.0),
                egui::Align2::CENTER_TOP,
                format!("{bin_c:.0}"),
                FontId::monospace(9.5),
                muted_col,
            );
        }
    }

    painter.text(
        Pos2::new(plot_rect.min.x - 4.0, plot_rect.min.y),
        egui::Align2::RIGHT_TOP,
        format!("{:.1}", y_max),
        FontId::monospace(9.5),
        muted_col,
    );
    painter.text(
        Pos2::new(plot_rect.center().x, rect.max.y - 4.0),
        egui::Align2::CENTER_BOTTOM,
        x_label,
        FontId::proportional(10.0),
        muted_col,
    );
    painter.text(
        Pos2::new(rect.min.x + 8.0, plot_rect.center().y),
        egui::Align2::LEFT_CENTER,
        y_label,
        FontId::proportional(10.0),
        muted_col,
    );

    let mut lx = rect.max.x - 10.0;
    for (lbl, col, _) in series.iter().rev() {
        let galley = painter.layout_no_wrap((*lbl).to_string(), FontId::proportional(10.0), text_col);
        lx -= galley.size().x + 14.0;
        painter.rect_filled(
            Rect::from_min_size(Pos2::new(lx - 10.0, rect.min.y + 9.0), Vec2::splat(7.0)),
            CornerRadius::same(2),
            *col,
        );
        painter.galley(Pos2::new(lx, rect.min.y + 7.0), galley, text_col);
    }

    if let Some(p) = resp.hover_pos()
        && plot_rect.contains(p)
    {
        let b = (((p.x - plot_rect.min.x) / bin_w).floor() as usize).min(n_bins - 1);
        let summary: Vec<String> = series
            .iter()
            .map(|(lbl, _, vals)| format!("{lbl}: {:.1}", vals.get(b).copied().unwrap_or(0.0)))
            .collect();
        painter.text(
            Pos2::new(plot_rect.min.x + 6.0, plot_rect.min.y + 4.0),
            egui::Align2::LEFT_TOP,
            format!("{x_label}={:.1} -> {}", bin_centers[b], summary.join(" | ")),
            FontId::monospace(10.0),
            Color32::from_rgb(56, 189, 248),
        );
    }
}

/// Interactive 2D Heatmap plot (pi-pi distance vs angle, or 2D Cube slice plane)
#[allow(clippy::too_many_arguments)]
pub fn draw_2d_heatmap_plot(
    ui: &mut egui::Ui,
    dark_mode: bool,
    title: &str,
    x_label: &str,
    y_label: &str,
    nx: usize,
    ny: usize,
    values: &[f32],
    vmin: f32,
    vmax: f32,
    scale: HeatmapColorScale,
    x_range: (f64, f64),
    y_range: (f64, f64),
    height: f32,
) {
    let w = ui.available_width().max(240.0);
    let h = height.max(140.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let painter = ui.painter_at(rect);

    let bg = if dark_mode {
        Color32::from_rgb(13, 18, 28)
    } else {
        Color32::from_rgb(248, 250, 252)
    };
    let border = if dark_mode {
        Color32::from_rgb(44, 58, 82)
    } else {
        Color32::from_rgb(203, 213, 225)
    };
    let text_col = if dark_mode {
        Color32::from_rgb(226, 232, 240)
    } else {
        Color32::from_rgb(30, 41, 59)
    };
    let muted_col = if dark_mode {
        Color32::from_rgb(148, 163, 184)
    } else {
        Color32::from_rgb(100, 116, 139)
    };

    painter.rect(rect, CornerRadius::same(6), bg, Stroke::new(1.0, border), egui::StrokeKind::Middle);
    painter.text(
        Pos2::new(rect.min.x + 10.0, rect.min.y + 6.0),
        egui::Align2::LEFT_TOP,
        title,
        FontId::proportional(12.0),
        text_col,
    );

    if nx == 0 || ny == 0 || values.len() < nx * ny {
        return;
    }
    let plot_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + 48.0, rect.min.y + 24.0),
        Pos2::new(rect.max.x - 42.0, rect.max.y - 24.0),
    );
    let cw = plot_rect.width() / nx as f32;
    let ch = plot_rect.height() / ny as f32;
    let span = (vmax - vmin).max(1e-7);

    for iy in 0..ny {
        for ix in 0..nx {
            let v = values[iy * nx + ix];
            let t = ((v - vmin) / span).clamp(0.0, 1.0);
            let cell = Rect::from_min_max(
                Pos2::new(plot_rect.min.x + ix as f32 * cw, plot_rect.max.y - (iy + 1) as f32 * ch),
                Pos2::new(plot_rect.min.x + (ix + 1) as f32 * cw + 0.4, plot_rect.max.y - iy as f32 * ch + 0.4),
            );
            painter.rect_filled(cell, CornerRadius::ZERO, scale.sample(t));
        }
    }

    // Mini vertical colorbar on right
    let cb_rect = Rect::from_min_max(
        Pos2::new(plot_rect.max.x + 8.0, plot_rect.min.y),
        Pos2::new(plot_rect.max.x + 18.0, plot_rect.max.y),
    );
    for k in 0..24 {
        let t0 = k as f32 / 24.0;
        let t1 = (k + 1) as f32 / 24.0;
        let strip = Rect::from_min_max(
            Pos2::new(cb_rect.min.x, cb_rect.max.y - t1 * cb_rect.height()),
            Pos2::new(cb_rect.max.x, cb_rect.max.y - t0 * cb_rect.height()),
        );
        painter.rect_filled(strip, CornerRadius::ZERO, scale.sample((t0 + t1) * 0.5));
    }
    painter.text(
        Pos2::new(cb_rect.max.x + 2.0, cb_rect.min.y),
        egui::Align2::LEFT_TOP,
        format_axis_num(vmax as f64),
        FontId::monospace(9.0),
        muted_col,
    );
    painter.text(
        Pos2::new(cb_rect.max.x + 2.0, cb_rect.max.y),
        egui::Align2::LEFT_BOTTOM,
        format_axis_num(vmin as f64),
        FontId::monospace(9.0),
        muted_col,
    );

    // Axis ticks
    painter.text(
        Pos2::new(plot_rect.min.x, plot_rect.max.y + 3.0),
        egui::Align2::LEFT_TOP,
        format_axis_num(x_range.0),
        FontId::monospace(9.5),
        muted_col,
    );
    painter.text(
        Pos2::new(plot_rect.max.x, plot_rect.max.y + 3.0),
        egui::Align2::RIGHT_TOP,
        format_axis_num(x_range.1),
        FontId::monospace(9.5),
        muted_col,
    );
    painter.text(
        Pos2::new(plot_rect.center().x, rect.max.y - 4.0),
        egui::Align2::CENTER_BOTTOM,
        x_label,
        FontId::proportional(10.0),
        muted_col,
    );
    painter.text(
        Pos2::new(rect.min.x + 6.0, plot_rect.center().y),
        egui::Align2::LEFT_CENTER,
        y_label,
        FontId::proportional(10.0),
        muted_col,
    );

    if let Some(p) = resp.hover_pos()
        && plot_rect.contains(p)
    {
        let ix = (((p.x - plot_rect.min.x) / cw).floor() as usize).min(nx - 1);
        let iy = (((plot_rect.max.y - p.y) / ch).floor() as usize).min(ny - 1);
        let v = values[iy * nx + ix];
        let xv = x_range.0 + (ix as f64 + 0.5) / nx as f64 * (x_range.1 - x_range.0);
        let yv = y_range.0 + (iy as f64 + 0.5) / ny as f64 * (y_range.1 - y_range.0);
        painter.text(
            Pos2::new(plot_rect.min.x + 6.0, plot_rect.min.y + 4.0),
            egui::Align2::LEFT_TOP,
            format!("({:.2}, {:.2}) = {:.4}", xv, yv, v),
            FontId::monospace(10.0),
            Color32::WHITE,
        );
    }
}

/// Interactive RDG vs sign(lambda2)*rho scatter with drag-brush window to filter 3D RDG isosurface live.
/// Returns `true` when `brush_range` changed via user interaction.
pub fn draw_rdg_scatter_plot(
    ui: &mut egui::Ui,
    dark_mode: bool,
    points: &[RdgScatterPoint],
    brush_range: &mut Option<(f32, f32)>,
    drag_anchor: &mut Option<f32>,
    height: f32,
) -> bool {
    let w = ui.available_width().max(240.0);
    let h = height.max(150.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    let bg = if dark_mode {
        Color32::from_rgb(13, 18, 28)
    } else {
        Color32::from_rgb(248, 250, 252)
    };
    let border = if dark_mode {
        Color32::from_rgb(44, 58, 82)
    } else {
        Color32::from_rgb(203, 213, 225)
    };
    let text_col = if dark_mode {
        Color32::from_rgb(226, 232, 240)
    } else {
        Color32::from_rgb(30, 41, 59)
    };
    let muted_col = if dark_mode {
        Color32::from_rgb(148, 163, 184)
    } else {
        Color32::from_rgb(100, 116, 139)
    };

    painter.rect(rect, CornerRadius::same(6), bg, Stroke::new(1.0, border), egui::StrokeKind::Middle);
    painter.text(
        Pos2::new(rect.min.x + 10.0, rect.min.y + 6.0),
        egui::Align2::LEFT_TOP,
        "RDG vs sign(λ₂)ρ（横向拖拽框选即联动 3D RDG 色阶）",
        FontId::proportional(11.5),
        text_col,
    );

    let plot_rect = Rect::from_min_max(
        Pos2::new(rect.min.x + 42.0, rect.min.y + 24.0),
        Pos2::new(rect.max.x - 14.0, rect.max.y - 22.0),
    );
    let s_min = -0.05f32;
    let s_max = 0.05f32;
    let r_max = 2.0f32;

    // Zero reference line
    let zero_x = plot_rect.min.x + 0.5 * plot_rect.width();
    painter.line_segment(
        [Pos2::new(zero_x, plot_rect.min.y), Pos2::new(zero_x, plot_rect.max.y)],
        Stroke::new(1.0, Color32::from_rgb(71, 85, 105)),
    );

    for p in points.iter().take(6000) {
        if p.sign_lambda2_rho < s_min || p.sign_lambda2_rho > s_max || p.rdg > r_max {
            continue;
        }
        let fx = (p.sign_lambda2_rho - s_min) / (s_max - s_min);
        let fy = (p.rdg / r_max).clamp(0.0, 1.0);
        let pos = Pos2::new(
            plot_rect.min.x + fx * plot_rect.width(),
            plot_rect.max.y - fy * plot_rect.height(),
        );
        let col = if p.sign_lambda2_rho < -0.01 {
            Color32::from_rgb(59, 130, 246)
        } else if p.sign_lambda2_rho > 0.01 {
            Color32::from_rgb(239, 68, 68)
        } else {
            Color32::from_rgb(34, 197, 94)
        };
        painter.circle_filled(pos, 1.4, col);
    }

    let mut changed = false;
    let to_s = |px: f32| -> f32 {
        let f = ((px - plot_rect.min.x) / plot_rect.width().max(1.0)).clamp(0.0, 1.0);
        s_min + f * (s_max - s_min)
    };
    if resp.drag_started()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        *drag_anchor = Some(to_s(pos.x));
    }
    if resp.dragged()
        && let (Some(a), Some(pos)) = (*drag_anchor, resp.interact_pointer_pos())
    {
        let b = to_s(pos.x);
        let lo = a.min(b);
        let hi = a.max(b).max(lo + 0.002);
        *brush_range = Some((lo, hi));
        changed = true;
    }
    if resp.drag_stopped() {
        *drag_anchor = None;
    }
    if resp.double_clicked() {
        *brush_range = None;
        changed = true;
    }

    if let Some((lo, hi)) = *brush_range {
        let x0 = plot_rect.min.x + ((lo - s_min) / (s_max - s_min)).clamp(0.0, 1.0) * plot_rect.width();
        let x1 = plot_rect.min.x + ((hi - s_min) / (s_max - s_min)).clamp(0.0, 1.0) * plot_rect.width();
        let sel = Rect::from_min_max(Pos2::new(x0, plot_rect.min.y), Pos2::new(x1, plot_rect.max.y));
        painter.rect(
            sel,
            CornerRadius::ZERO,
            Color32::from_rgba_unmultiplied(56, 189, 248, 42),
            Stroke::new(1.3, Color32::from_rgb(56, 189, 248)),
            egui::StrokeKind::Middle,
        );
    }

    painter.text(
        Pos2::new(plot_rect.min.x, plot_rect.max.y + 3.0),
        egui::Align2::LEFT_TOP,
        "-0.05 (强吸引)",
        FontId::monospace(9.0),
        muted_col,
    );
    painter.text(
        Pos2::new(plot_rect.max.x, plot_rect.max.y + 3.0),
        egui::Align2::RIGHT_TOP,
        "+0.05 (空间位阻)",
        FontId::monospace(9.0),
        muted_col,
    );
    changed
}

fn format_axis_num(v: f64) -> String {
    if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 1.0 || v == 0.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.3}")
    }
}

/// Publication-grade 2D figure theme (strictly decoupled from dark/light UI theme).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlotExportTheme {
    /// ACS / JACS bold: pure white bg, Arial bold, boxed 4-side axis frame.
    #[default]
    AcsBold,
    /// Nature minimal: pure white bg, semi-bold sans, clean open frame (no grid).
    NatureMinimal,
    /// Transparent background with bold dark ink (ready for PPT / Illustrator).
    TransparentInk,
    /// Dark presentation slide style.
    DarkSlide,
}

impl PlotExportTheme {
    pub const ALL: [Self; 4] = [
        Self::AcsBold,
        Self::NatureMinimal,
        Self::TransparentInk,
        Self::DarkSlide,
    ];

    pub const fn bg_rect(self) -> &'static str {
        match self {
            Self::AcsBold | Self::NatureMinimal => "<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>\n",
            Self::TransparentInk => "",
            Self::DarkSlide => "<rect width=\"100%\" height=\"100%\" fill=\"#0b1120\"/>\n",
        }
    }

    pub const fn ink_color(self) -> &'static str {
        match self {
            Self::DarkSlide => "#f1f5f9",
            _ => "#0f172a",
        }
    }

    pub const fn tick_color(self) -> &'static str {
        match self {
            Self::DarkSlide => "#cbd5e1",
            _ => "#1e293b",
        }
    }

    pub const fn show_grid(self) -> bool {
        matches!(self, Self::AcsBold | Self::DarkSlide)
    }

    pub const fn font_weight(self) -> &'static str {
        match self {
            Self::AcsBold | Self::TransparentInk => "700",
            Self::NatureMinimal | Self::DarkSlide => "600",
        }
    }

    pub const fn grid_color(self) -> &'static str {
        match self {
            Self::DarkSlide => "#1e293b",
            _ => "#e2e8f0",
        }
    }
}

/// Okabe-Ito colorblind-safe publication palette (aligned with ecosystem playbook).
pub const OKABE_ITO_HEX: [&str; 6] = [
    "#0072B2", // Nature blue
    "#D55E00", // Vermilion orange
    "#009E73", // Bluish green
    "#CC79A7", // Reddish purple
    "#E69F00", // Amber
    "#56B4E9", // Sky blue
];

/// Export options decoupled from UI appearance, including paired X/Y axis inversion.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlotSvgOptions {
    pub theme: PlotExportTheme,
    pub invert_x: bool,
    pub invert_y: bool,
    pub allow_negative_y: bool,
}

/// Export multi-series line figure as publication-grade clean vector SVG with explicit theme & axis options.
pub fn export_line_plot_svg_themed(
    title: &str,
    x_label: &str,
    y_label: &str,
    series: &[(&str, &str, &[f64], &[f64])],
    opts: PlotSvgOptions,
) -> String {
    let w = 720.0f64;
    let h = 440.0f64;
    let (pl, pt, pr, pb) = (82.0, 52.0, 688.0, 380.0);
    let mut xmin = f64::INFINITY;
    let mut xmax = f64::NEG_INFINITY;
    let mut ymin = f64::INFINITY;
    let mut ymax = f64::NEG_INFINITY;
    for (_, _, xs, ys) in series {
        for (&x, &y) in xs.iter().zip(ys.iter()) {
            if x.is_finite() && y.is_finite() {
                xmin = xmin.min(x);
                xmax = xmax.max(x);
                ymin = ymin.min(y);
                ymax = ymax.max(y);
            }
        }
    }
    if !xmin.is_finite() {
        xmin = 0.0;
        xmax = 1.0;
        ymin = 0.0;
        ymax = 1.0;
    }
    if !opts.allow_negative_y && ymin > 0.0 && ymin < ymax * 0.25 {
        ymin = 0.0;
    }
    if (xmax - xmin).abs() < 1e-9 {
        xmax = xmin + 1.0;
    }
    if (ymax - ymin).abs() < 1e-9 {
        ymax = ymin + 1.0;
    }

    let ink = opts.theme.ink_color();
    let tick = opts.theme.tick_color();
    let fw = opts.theme.font_weight();
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n{}",
        opts.theme.bg_rect()
    );
    svg.push_str(&format!(
        "<text x=\"{}\" y=\"30\" text-anchor=\"middle\" font-family=\"Arial, Helvetica, sans-serif\" font-size=\"17\" font-weight=\"{fw}\" fill=\"{ink}\">{}</text>\n",
        w * 0.5,
        escape_xml(title)
    ));
    svg.push_str(&format!(
        "<defs><clipPath id=\"plotClip\"><rect x=\"{pl}\" y=\"{pt}\" width=\"{}\" height=\"{}\"/></clipPath></defs>\n",
        pr - pl,
        pb - pt
    ));
    svg.push_str(&format!(
        "<rect x=\"{pl}\" y=\"{pt}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"{ink}\" stroke-width=\"1.8\"/>\n",
        pr - pl,
        pb - pt
    ));
    for k in 0..=4 {
        let f = k as f64 / 4.0;
        let py = pb - f * (pb - pt);
        let yv = if opts.invert_y {
            ymax - f * (ymax - ymin)
        } else {
            ymin + f * (ymax - ymin)
        };
        if opts.theme.show_grid() && k > 0 && k < 4 {
            svg.push_str(&format!(
                "<line x1=\"{pl}\" y1=\"{py:.1}\" x2=\"{pr}\" y2=\"{py:.1}\" stroke=\"{}\" stroke-width=\"1\"/>\n",
                opts.theme.grid_color()
            ));
        }
        svg.push_str(&format!(
            "<text x=\"{}\" y=\"{py:.1}\" text-anchor=\"end\" dominant-baseline=\"middle\" font-family=\"Arial, Helvetica, sans-serif\" font-size=\"12\" font-weight=\"{fw}\" fill=\"{tick}\">{}</text>\n",
            pl - 8.0,
            format_axis_num(yv)
        ));
        let px = pl + f * (pr - pl);
        let xv = if opts.invert_x {
            xmax - f * (xmax - xmin)
        } else {
            xmin + f * (xmax - xmin)
        };
        svg.push_str(&format!(
            "<text x=\"{px:.1}\" y=\"{}\" text-anchor=\"middle\" font-family=\"Arial, Helvetica, sans-serif\" font-size=\"12\" font-weight=\"{fw}\" fill=\"{tick}\">{}</text>\n",
            pb + 19.0,
            format_axis_num(xv)
        ));
    }
    // Note: never apply CSS uppercase to scientific labels (preserves sign(λ₂)ρ, cm⁻¹, etc.)
    svg.push_str(&format!(
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"Arial, Helvetica, sans-serif\" font-size=\"14\" font-weight=\"{fw}\" fill=\"{ink}\">{}</text>\n",
        (pl + pr) * 0.5,
        h - 14.0,
        escape_xml(x_label)
    ));
    svg.push_str(&format!(
        "<text x=\"22\" y=\"{}\" text-anchor=\"middle\" transform=\"rotate(-90 22 {})\" font-family=\"Arial, Helvetica, sans-serif\" font-size=\"14\" font-weight=\"{fw}\" fill=\"{ink}\">{}</text>\n",
        (pt + pb) * 0.5,
        (pt + pb) * 0.5,
        escape_xml(y_label)
    ));

    svg.push_str("<g clip-path=\"url(#plotClip)\">\n");
    for (idx, (lbl, hex, xs, ys)) in series.iter().enumerate() {
        let mut d = String::new();
        for (k, (&x, &y)) in xs.iter().zip(ys.iter()).enumerate() {
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let fx = (x - xmin) / (xmax - xmin);
            let fy = (y - ymin) / (ymax - ymin);
            let fx = if opts.invert_x { 1.0 - fx } else { fx };
            let fy = if opts.invert_y { 1.0 - fy } else { fy };
            let px = pl + fx * (pr - pl);
            let py = pb - fy * (pb - pt);
            d.push_str(&format!("{}{px:.2},{py:.2} ", if k == 0 { "M" } else { "L" }));
        }
        svg.push_str(&format!(
            "<path d=\"{d}\" fill=\"none\" stroke=\"{hex}\" stroke-width=\"2.4\"/>\n"
        ));
        let ly = pt + 18.0 + (idx as f64) * 20.0;
        let _ = (lbl, ly);
    }
    svg.push_str("</g>\n");
    for (idx, (lbl, hex, _, _)) in series.iter().enumerate() {
        let ly = pt + 18.0 + (idx as f64) * 20.0;
        svg.push_str(&format!(
            "<line x1=\"{}\" y1=\"{ly}\" x2=\"{}\" y2=\"{ly}\" stroke=\"{hex}\" stroke-width=\"2.8\"/>\n<text x=\"{}\" y=\"{ly}\" dominant-baseline=\"middle\" font-family=\"Arial, Helvetica, sans-serif\" font-size=\"12\" font-weight=\"{fw}\" fill=\"{ink}\">{}</text>\n",
            pr - 156.0,
            pr - 130.0,
            pr - 122.0,
            escape_xml(lbl)
        ));
    }
    svg.push_str("</svg>\n");
    svg
}

/// Export multi-series line figure as publication-grade clean vector SVG (ACS bold white default).
pub fn export_line_plot_svg(
    title: &str,
    x_label: &str,
    y_label: &str,
    series: &[(&str, &str, &[f64], &[f64])], // (label, hex color, xs, ys)
) -> String {
    export_line_plot_svg_themed(title, x_label, y_label, series, PlotSvgOptions::default())
}

/// Export multi-series histogram as vector SVG.
pub fn export_histogram_svg(
    title: &str,
    x_label: &str,
    y_label: &str,
    bins: &[f64],
    series: &[(&str, &str, &[f64])],
) -> String {
    let w = 720.0f64;
    let h = 440.0f64;
    let (pl, pt, pr, pb) = (80.0, 52.0, 690.0, 382.0);
    let ymax = series
        .iter()
        .flat_map(|(_, _, ys)| ys.iter().copied())
        .fold(0.0f64, f64::max)
        .max(1.0)
        * 1.1;
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" viewBox=\"0 0 {w} {h}\">\n<rect width=\"100%\" height=\"100%\" fill=\"#ffffff\"/>\n"
    );
    svg.push_str(&format!(
        "<text x=\"{}\" y=\"30\" text-anchor=\"middle\" font-family=\"Arial\" font-size=\"16\" font-weight=\"bold\" fill=\"#0f172a\">{}</text>\n",
        w * 0.5,
        escape_xml(title)
    ));
    svg.push_str(&format!(
        "<rect x=\"{pl}\" y=\"{pt}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"#1e293b\" stroke-width=\"1.5\"/>\n",
        pr - pl,
        pb - pt
    ));
    let nb = bins.len().max(1);
    let bw = (pr - pl) / nb as f64;
    let sub_w = (bw - 4.0) / (series.len().max(1) as f64);
    for (b, &xc) in bins.iter().enumerate() {
        let bx = pl + b as f64 * bw + 2.0;
        for (si, (_, hex, vals)) in series.iter().enumerate() {
            let v = vals.get(b).copied().unwrap_or(0.0).max(0.0);
            let bh = (v / ymax).clamp(0.0, 1.0) * (pb - pt);
            svg.push_str(&format!(
                "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"{hex}\" opacity=\"0.88\"/>\n",
                bx + si as f64 * sub_w,
                pb - bh,
                (sub_w - 1.0).max(2.0),
                bh
            ));
        }
        if b % 3 == 0 || b == nb - 1 {
            svg.push_str(&format!(
                "<text x=\"{:.1}\" y=\"{}\" text-anchor=\"middle\" font-family=\"Arial\" font-size=\"10\" fill=\"#334155\">{:.0}</text>\n",
                bx + bw * 0.5,
                pb + 16.0,
                xc
            ));
        }
    }
    svg.push_str(&format!(
        "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-family=\"Arial\" font-size=\"13\" fill=\"#0f172a\">{}</text>\n",
        (pl + pr) * 0.5,
        h - 16.0,
        escape_xml(x_label)
    ));
    svg.push_str(&format!(
        "<text x=\"22\" y=\"{}\" text-anchor=\"middle\" transform=\"rotate(-90 22 {})\" font-family=\"Arial\" font-size=\"13\" fill=\"#0f172a\">{}</text>\n",
        (pt + pb) * 0.5,
        (pt + pb) * 0.5,
        escape_xml(y_label)
    ));
    svg.push_str("</svg>\n");
    svg
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_exporters_emit_valid_vector_markup() {
        let xs = [0.0, 1.0, 2.0];
        let ys = [1.0, 2.5, 1.8];
        let svg = export_line_plot_svg("RMSD Curve", "Time (ps)", "RMSD (A)", &[("DON", "#2563eb", &xs, &ys)]);
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("<path d=\"M"));
        assert!(svg.ends_with("</svg>\n"));

        let hsvg = export_histogram_svg("Tilt", "deg", "%", &[15.0, 45.0, 75.0], &[("DON", "#2563eb", &[40.0, 30.0, 30.0])]);
        assert!(hsvg.contains("<rect x="));
        assert!(hsvg.ends_with("</svg>\n"));

        // Verify decoupled publication themes, negative Y preservation, and paired axis inversion
        let neg_ys = [-2.0, 0.5, 3.0];
        let trans_svg = export_line_plot_svg_themed(
            "ECD",
            "Wavenumber (cm^-1)",
            "sign(λ₂)ρ",
            &[("S1", OKABE_ITO_HEX[0], &xs, &neg_ys)],
            PlotSvgOptions {
                theme: PlotExportTheme::TransparentInk,
                invert_x: true,
                invert_y: true,
                allow_negative_y: true,
            },
        );
        assert!(!trans_svg.contains("fill=\"#ffffff\""));
        assert!(trans_svg.contains("sign(λ₂)ρ"));
        assert!(trans_svg.contains("clip-path=\"url(#plotClip)\""));
        assert!(trans_svg.contains("-2"));
    }
}
