//! `ecofig.style.v1` Publication-Grade 2D Plotting & Three-Line Table Exporter
//!
//! Strictly aligned with WaveCraft's `ecofig.style.v1` ecosystem specification:
//! - Decoupled from dark UI shell (forced pure `#FFFFFF` or Alpha transparent canvas)
//! - 4 presets: `acs-bold`, `nature-clean`, `transparent-pub`, `cn-thesis`
//! - Colorblind-safe palettes: `okabe-ito` (default) & `classic-br` (no Matplotlib `tab10`)
//! - Bold Arial/Helvetica (Chinese thesis: Times New Roman + SimSun/Microsoft YaHei)
//! - Zero CSS `uppercase` transform (preserves `sign(λ₂)ρ`, `R_g`, `ρ(z)`, `cm⁻¹`)
//! - 1:1 physical print sizing (`3.20 × 2.40 in` single-column, `6.50 in` full-width @ 600 DPI)
//! - True vector SVG, Origin-ready CSV, LaTeX `booktabs` three-line table, and Word HTML table
//! - Built-in pure-Rust plot helper for RMSD, RMSF, Rg, RDF g(r), rho(z), Face-on/Edge-on,
//!   RDG scatter, and ESP histograms — zero Python or Electron runtime dependencies.

use serde::{Deserialize, Serialize};

/// Schema identifier for cross-repo 2D publication styling.
pub const ECOFIG_SCHEMA_V1: &str = "ecofig.style.v1";

/// Default Okabe-Ito colorblind-safe publication palette.
pub const OKABE_ITO_PALETTE: [&str; 7] = [
    "#0072B2", // Blue
    "#D55E00", // Vermilion
    "#009E73", // Bluish green
    "#CC79A7", // Reddish purple
    "#E69F00", // Amber
    "#56B4E9", // Sky blue
    "#334155", // Slate charcoal
];

/// Classic Blue-Red-Green high-contrast OPV palette.
pub const CLASSIC_BR_PALETTE: [&str; 6] = [
    "#0284C7", "#E11D48", "#10B981", "#F59E0B", "#6366F1", "#334155",
];

/// 4 ecosystem 2D publication presets (`ecofig.style.v1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EcoFigPreset {
    #[default]
    AcsBold,
    NatureClean,
    TransparentPub,
    CnThesis,
}

impl EcoFigPreset {
    pub const ALL: [Self; 4] = [
        Self::AcsBold,
        Self::NatureClean,
        Self::TransparentPub,
        Self::CnThesis,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::AcsBold => "acs-bold",
            Self::NatureClean => "nature-clean",
            Self::TransparentPub => "transparent-pub",
            Self::CnThesis => "cn-thesis",
        }
    }

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::AcsBold, true) => "ACS Bold (白底黑框粗体)",
            (Self::AcsBold, false) => "ACS Bold",
            (Self::NatureClean, true) => "Nature Clean (极简 L 轴)",
            (Self::NatureClean, false) => "Nature Clean",
            (Self::TransparentPub, true) => "Transparent Pub (透明底组图)",
            (Self::TransparentPub, false) => "Transparent Pub",
            (Self::CnThesis, true) => "CN Thesis (中文学位论文)",
            (Self::CnThesis, false) => "CN Thesis",
        }
    }

    pub const fn font_family(self) -> &'static str {
        match self {
            Self::CnThesis => "Times New Roman, SimSun, Microsoft YaHei, serif",
            _ => "Arial, Helvetica, sans-serif",
        }
    }

    pub const fn font_weight(self) -> &'static str {
        match self {
            Self::NatureClean => "600",
            _ => "700",
        }
    }

    pub const fn axis_line_pt(self) -> f64 {
        match self {
            Self::NatureClean => 1.1,
            _ => 1.25,
        }
    }

    pub const fn box_frame(self) -> bool {
        !matches!(self, Self::NatureClean)
    }

    pub const fn transparent_bg(self) -> bool {
        matches!(self, Self::TransparentPub)
    }
}

/// Supported ecosystem colorblind-safe palettes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EcoFigPalette {
    #[default]
    OkabeIto,
    ClassicBr,
}

impl EcoFigPalette {
    pub fn colors(self) -> &'static [&'static str] {
        match self {
            Self::OkabeIto => &OKABE_ITO_PALETTE,
            Self::ClassicBr => &CLASSIC_BR_PALETTE,
        }
    }

    pub fn color(self, index: usize) -> &'static str {
        let cols = self.colors();
        cols[index % cols.len()]
    }
}

/// Serializable `ecofig.style.v1` style manifest (interoperable with WaveCraft / DynaMol / GROMACS-Studio).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EcoFigStyleV1 {
    pub schema: String,
    pub preset: EcoFigPreset,
    pub palette: EcoFigPalette,
    /// Physical print width in inches (e.g., 3.20 single column, 6.50 full text width).
    pub width_in: f64,
    /// Physical print height in inches (e.g., 2.40 single column, 4.00 wide).
    pub height_in: f64,
    /// Target print DPI (default 600).
    pub dpi: u32,
    pub show_grid: bool,
    pub inward_ticks: bool,
    pub invert_x: bool,
    pub invert_y: bool,
}

impl Default for EcoFigStyleV1 {
    fn default() -> Self {
        Self::for_preset(EcoFigPreset::AcsBold)
    }
}

impl EcoFigStyleV1 {
    pub fn for_preset(preset: EcoFigPreset) -> Self {
        Self {
            schema: ECOFIG_SCHEMA_V1.to_string(),
            preset,
            palette: EcoFigPalette::OkabeIto,
            width_in: 3.35,
            height_in: 2.45,
            dpi: 600,
            show_grid: false,
            inward_ticks: true,
            invert_x: false,
            invert_y: false,
        }
    }

    /// Full text width (6.50 in) preset matching ACS / JPCL column standard.
    pub fn full_width(preset: EcoFigPreset) -> Self {
        let mut s = Self::for_preset(preset);
        s.width_in = 6.50;
        s.height_in = 3.25;
        s
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    pub fn from_json(raw: &str) -> Result<Self, String> {
        let parsed: Self = serde_json::from_str(raw).map_err(|e| format!("invalid ecofig JSON: {e}"))?;
        if parsed.schema != ECOFIG_SCHEMA_V1 {
            return Err(format!(
                "unsupported ecofig schema '{}': expected '{ECOFIG_SCHEMA_V1}'",
                parsed.schema
            ));
        }
        if !parsed.width_in.is_finite()
            || !parsed.height_in.is_finite()
            || parsed.width_in <= 0.5
            || parsed.height_in <= 0.5
        {
            return Err("ecofig physical dimensions must be finite and > 0.5 in".into());
        }
        Ok(parsed)
    }
}

/// Series data for line plots (RMSD, RMSF, Rg, RDF g(r), rho(z), etc.).
#[derive(Clone, Copy)]
pub struct EcoLineSeries<'a> {
    pub label: &'a str,
    pub color_override: Option<&'a str>,
    pub xs: &'a [f64],
    pub ys: &'a [f64],
}

/// Export multi-series line plot as true 1:1 physical-dimension vector SVG (`ecofig.style.v1`).
pub fn export_ecofig_line_svg(
    title: &str,
    x_label: &str,
    y_label: &str,
    series: &[EcoLineSeries<'_>],
    style: &EcoFigStyleV1,
) -> String {
    let px_per_in = 96.0;
    let w = (style.width_in * px_per_in).round().max(320.0);
    let h = (style.height_in * px_per_in).round().max(220.0);
    let pl = 58.0;
    let pr = w - 18.0;
    let pt = if title.trim().is_empty() { 16.0 } else { 32.0 };
    let pb = h - 44.0;
    let pw = (pr - pl).max(40.0);
    let ph = (pb - pt).max(40.0);

    let (mut xmin, mut xmax, mut ymin, mut ymax) =
        (f64::INFINITY, f64::NEG_INFINITY, f64::INFINITY, f64::NEG_INFINITY);
    for s in series {
        for (&x, &y) in s.xs.iter().zip(s.ys.iter()) {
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
    if (xmax - xmin).abs() < 1e-12 {
        xmax = xmin + 1.0;
    }
    if (ymax - ymin).abs() < 1e-12 {
        ymax = ymin + 1.0;
    } else {
        let pad = (ymax - ymin) * 0.06;
        ymin -= pad;
        ymax += pad;
    }

    let fw = style.preset.font_weight();
    let ff = style.preset.font_family();
    let stroke_w = style.preset.axis_line_pt() * 1.333; // pt -> SVG px @ 96 dpi
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{:.2}in\" height=\"{:.2}in\" viewBox=\"0 0 {w:.1} {h:.1}\">\n",
        style.width_in, style.height_in
    );
    if !style.preset.transparent_bg() {
        svg.push_str("<rect width=\"100%\" height=\"100%\" fill=\"#FFFFFF\"/>\n");
    }
    svg.push_str(&format!(
        "<defs><clipPath id=\"ecoClip\"><rect x=\"{pl:.1}\" y=\"{pt:.1}\" width=\"{pw:.1}\" height=\"{ph:.1}\"/></clipPath></defs>\n"
    ));

    if !title.trim().is_empty() {
        svg.push_str(&format!(
            "<text x=\"{:.1}\" y=\"20\" text-anchor=\"middle\" font-family=\"{ff}\" font-size=\"12\" font-weight=\"{fw}\" fill=\"#000000\">{}</text>\n",
            (pl + pr) * 0.5,
            escape_xml(title)
        ));
    }

    // Optional faint grid (off by default per ACS Bold / Nature Clean)
    if style.show_grid {
        for k in 1..4 {
            let f = k as f64 / 4.0;
            let py = pb - f * ph;
            svg.push_str(&format!(
                "<line x1=\"{pl:.1}\" y1=\"{py:.1}\" x2=\"{pr:.1}\" y2=\"{py:.1}\" stroke=\"#E2E8F0\" stroke-width=\"0.8\"/>\n"
            ));
        }
    }

    // Curves
    svg.push_str("<g clip-path=\"url(#ecoClip)\">\n");
    for (idx, s) in series.iter().enumerate() {
        let hex = s.color_override.unwrap_or_else(|| style.palette.color(idx));
        let mut d = String::new();
        let mut first = true;
        for (&x, &y) in s.xs.iter().zip(s.ys.iter()) {
            if !x.is_finite() || !y.is_finite() {
                first = true;
                continue;
            }
            let fx = (x - xmin) / (xmax - xmin);
            let fy = (y - ymin) / (ymax - ymin);
            let fx = if style.invert_x { 1.0 - fx } else { fx };
            let fy = if style.invert_y { 1.0 - fy } else { fy };
            let px = pl + fx * pw;
            let py = pb - fy * ph;
            d.push_str(&format!("{}{px:.2},{py:.2} ", if first { "M" } else { "L" }));
            first = false;
        }
        if !d.is_empty() {
            svg.push_str(&format!(
                "<path d=\"{d}\" fill=\"none\" stroke=\"{hex}\" stroke-width=\"2.0\" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>\n"
            ));
        }
    }
    svg.push_str("</g>\n");

    // Frame: 4-side box (ACS Bold) or clean L-axis (Nature Clean)
    if style.preset.box_frame() {
        svg.push_str(&format!(
            "<rect x=\"{pl:.1}\" y=\"{pt:.1}\" width=\"{pw:.1}\" height=\"{ph:.1}\" fill=\"none\" stroke=\"#000000\" stroke-width=\"{stroke_w:.2}\"/>\n"
        ));
    } else {
        svg.push_str(&format!(
            "<line x1=\"{pl:.1}\" y1=\"{pt:.1}\" x2=\"{pl:.1}\" y2=\"{pb:.1}\" stroke=\"#000000\" stroke-width=\"{stroke_w:.2}\"/>\n"
        ));
        svg.push_str(&format!(
            "<line x1=\"{pl:.1}\" y1=\"{pb:.1}\" x2=\"{pr:.1}\" y2=\"{pb:.1}\" stroke=\"#000000\" stroke-width=\"{stroke_w:.2}\"/>\n"
        ));
    }

    // Inward major ticks & labels
    let tick_len = 4.5;
    for k in 0..=4 {
        let f = k as f64 / 4.0;
        let py = pb - f * ph;
        let yv = if style.invert_y {
            ymax - f * (ymax - ymin)
        } else {
            ymin + f * (ymax - ymin)
        };
        let tx_end = if style.inward_ticks { pl + tick_len } else { pl - tick_len };
        svg.push_str(&format!(
            "<line x1=\"{pl:.1}\" y1=\"{py:.1}\" x2=\"{tx_end:.1}\" y2=\"{py:.1}\" stroke=\"#000000\" stroke-width=\"{stroke_w:.2}\"/>\n"
        ));
        if style.preset.box_frame() && style.inward_ticks {
            svg.push_str(&format!(
                "<line x1=\"{pr:.1}\" y1=\"{py:.1}\" x2=\"{:.1}\" y2=\"{py:.1}\" stroke=\"#000000\" stroke-width=\"{stroke_w:.2}\"/>\n",
                pr - tick_len
            ));
        }
        svg.push_str(&format!(
            "<text x=\"{:.1}\" y=\"{py:.1}\" text-anchor=\"end\" dominant-baseline=\"middle\" font-family=\"{ff}\" font-size=\"9.5\" font-weight=\"{fw}\" fill=\"#000000\">{}</text>\n",
            pl - 6.0,
            format_tick(yv)
        ));

        let px = pl + f * pw;
        let xv = if style.invert_x {
            xmax - f * (xmax - xmin)
        } else {
            xmin + f * (xmax - xmin)
        };
        let ty_end = if style.inward_ticks { pb - tick_len } else { pb + tick_len };
        svg.push_str(&format!(
            "<line x1=\"{px:.1}\" y1=\"{pb:.1}\" x2=\"{px:.1}\" y2=\"{ty_end:.1}\" stroke=\"#000000\" stroke-width=\"{stroke_w:.2}\"/>\n"
        ));
        if style.preset.box_frame() && style.inward_ticks {
            svg.push_str(&format!(
                "<line x1=\"{px:.1}\" y1=\"{pt:.1}\" x2=\"{px:.1}\" y2=\"{:.1}\" stroke=\"#000000\" stroke-width=\"{stroke_w:.2}\"/>\n",
                pt + tick_len
            ));
        }
        svg.push_str(&format!(
            "<text x=\"{px:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"{ff}\" font-size=\"9.5\" font-weight=\"{fw}\" fill=\"#000000\">{}</text>\n",
            pb + 14.0,
            format_tick(xv)
        ));
    }

    // Axis titles (never apply CSS uppercase)
    svg.push_str(&format!(
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"{ff}\" font-size=\"11\" font-weight=\"{fw}\" fill=\"#000000\">{}</text>\n",
        (pl + pr) * 0.5,
        h - 10.0,
        escape_xml(x_label)
    ));
    svg.push_str(&format!(
        "<text x=\"14\" y=\"{:.1}\" text-anchor=\"middle\" transform=\"rotate(-90 14 {:.1})\" font-family=\"{ff}\" font-size=\"11\" font-weight=\"{fw}\" fill=\"#000000\">{}</text>\n",
        (pt + pb) * 0.5,
        (pt + pb) * 0.5,
        escape_xml(y_label)
    ));

    // Legend (top-right inside plot)
    for (idx, s) in series.iter().enumerate() {
        if s.label.is_empty() {
            continue;
        }
        let hex = s.color_override.unwrap_or_else(|| style.palette.color(idx));
        let ly = pt + 12.0 + (idx as f64) * 14.0;
        svg.push_str(&format!(
            "<line x1=\"{:.1}\" y1=\"{ly:.1}\" x2=\"{:.1}\" y2=\"{ly:.1}\" stroke=\"{hex}\" stroke-width=\"2.2\"/>\n",
            pr - 88.0,
            pr - 70.0
        ));
        svg.push_str(&format!(
            "<text x=\"{:.1}\" y=\"{ly:.1}\" dominant-baseline=\"middle\" font-family=\"{ff}\" font-size=\"9\" font-weight=\"{fw}\" fill=\"#000000\">{}</text>\n",
            pr - 66.0,
            escape_xml(s.label)
        ));
    }

    svg.push_str("</svg>\n");
    svg
}

/// Export multi-series histogram (e.g., Face-on/Edge-on tilt distribution, ESP area histogram) as SVG.
pub fn export_ecofig_histogram_svg(
    title: &str,
    x_label: &str,
    y_label: &str,
    bin_centers: &[f64],
    series: &[(&str, &[f64])],
    style: &EcoFigStyleV1,
) -> String {
    let px_per_in = 96.0;
    let w = (style.width_in * px_per_in).round().max(320.0);
    let h = (style.height_in * px_per_in).round().max(220.0);
    let (pl, pr, pt, pb) = (58.0, w - 18.0, if title.trim().is_empty() { 16.0 } else { 32.0 }, h - 44.0);
    let pw = (pr - pl).max(40.0);
    let ph = (pb - pt).max(40.0);
    let fw = style.preset.font_weight();
    let ff = style.preset.font_family();
    let stroke_w = style.preset.axis_line_pt() * 1.333;

    let ymax = series
        .iter()
        .flat_map(|(_, ys)| ys.iter().copied())
        .filter(|v| v.is_finite())
        .fold(0.0f64, f64::max)
        .max(1.0)
        * 1.12;

    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{:.2}in\" height=\"{:.2}in\" viewBox=\"0 0 {w:.1} {h:.1}\">\n",
        style.width_in, style.height_in
    );
    if !style.preset.transparent_bg() {
        svg.push_str("<rect width=\"100%\" height=\"100%\" fill=\"#FFFFFF\"/>\n");
    }
    if !title.trim().is_empty() {
        svg.push_str(&format!(
            "<text x=\"{:.1}\" y=\"20\" text-anchor=\"middle\" font-family=\"{ff}\" font-size=\"12\" font-weight=\"{fw}\" fill=\"#000000\">{}</text>\n",
            (pl + pr) * 0.5,
            escape_xml(title)
        ));
    }

    let nb = bin_centers.len().max(1);
    let bw = pw / nb as f64;
    let ns = series.len().max(1) as f64;
    let sub_w = ((bw - 2.0) / ns).max(1.5);
    for (b, &xc) in bin_centers.iter().enumerate() {
        let bx = pl + b as f64 * bw + 1.0;
        for (si, (_, vals)) in series.iter().enumerate() {
            let v = vals.get(b).copied().unwrap_or(0.0).max(0.0);
            let bh = (v / ymax).clamp(0.0, 1.0) * ph;
            let hex = style.palette.color(si);
            svg.push_str(&format!(
                "<rect x=\"{:.2}\" y=\"{:.2}\" width=\"{:.2}\" height=\"{:.2}\" fill=\"{hex}\" opacity=\"0.90\"/>\n",
                bx + si as f64 * sub_w,
                pb - bh,
                (sub_w - 0.6).max(1.0),
                bh
            ));
        }
        if b == 0 || b == nb / 2 || b == nb - 1 {
            svg.push_str(&format!(
                "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"{ff}\" font-size=\"9.5\" font-weight=\"{fw}\" fill=\"#000000\">{:.0}</text>\n",
                bx + bw * 0.5,
                pb + 14.0,
                xc
            ));
        }
    }

    if style.preset.box_frame() {
        svg.push_str(&format!(
            "<rect x=\"{pl:.1}\" y=\"{pt:.1}\" width=\"{pw:.1}\" height=\"{ph:.1}\" fill=\"none\" stroke=\"#000000\" stroke-width=\"{stroke_w:.2}\"/>\n"
        ));
    } else {
        svg.push_str(&format!(
            "<line x1=\"{pl:.1}\" y1=\"{pt:.1}\" x2=\"{pl:.1}\" y2=\"{pb:.1}\" stroke=\"#000000\" stroke-width=\"{stroke_w:.2}\"/>\n\
             <line x1=\"{pl:.1}\" y1=\"{pb:.1}\" x2=\"{pr:.1}\" y2=\"{pb:.1}\" stroke=\"#000000\" stroke-width=\"{stroke_w:.2}\"/>\n"
        ));
    }
    svg.push_str(&format!(
        "<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"{ff}\" font-size=\"11\" font-weight=\"{fw}\" fill=\"#000000\">{}</text>\n\
         <text x=\"14\" y=\"{:.1}\" text-anchor=\"middle\" transform=\"rotate(-90 14 {:.1})\" font-family=\"{ff}\" font-size=\"11\" font-weight=\"{fw}\" fill=\"#000000\">{}</text>\n",
        (pl + pr) * 0.5,
        h - 10.0,
        escape_xml(x_label),
        (pt + pb) * 0.5,
        (pt + pb) * 0.5,
        escape_xml(y_label)
    ));
    svg.push_str("</svg>\n");
    svg
}

/// Export RDG vs sign(λ₂)ρ scatter plot as crisp BGR-colored publication SVG (`ecofig.style.v1`).
pub fn export_ecofig_rdg_scatter_svg(
    title: &str,
    points: &[(f32, f32)], // (sign_lambda2_rho, rdg)
    style: &EcoFigStyleV1,
) -> String {
    let px_per_in = 96.0;
    let w = (style.width_in * px_per_in).round().max(320.0);
    let h = (style.height_in * px_per_in).round().max(220.0);
    let (pl, pr, pt, pb) = (56.0, w - 18.0, 28.0, h - 42.0);
    let pw = (pr - pl).max(40.0);
    let ph = (pb - pt).max(40.0);
    let fw = style.preset.font_weight();
    let ff = style.preset.font_family();
    let stroke_w = style.preset.axis_line_pt() * 1.333;

    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{:.2}in\" height=\"{:.2}in\" viewBox=\"0 0 {w:.1} {h:.1}\">\n",
        style.width_in, style.height_in
    );
    if !style.preset.transparent_bg() {
        svg.push_str("<rect width=\"100%\" height=\"100%\" fill=\"#FFFFFF\"/>\n");
    }
    svg.push_str(&format!(
        "<text x=\"{:.1}\" y=\"18\" text-anchor=\"middle\" font-family=\"{ff}\" font-size=\"12\" font-weight=\"{fw}\" fill=\"#000000\">{}</text>\n",
        (pl + pr) * 0.5,
        escape_xml(title)
    ));
    let zero_x = pl + 0.5 * pw;
    svg.push_str(&format!(
        "<line x1=\"{zero_x:.1}\" y1=\"{pt:.1}\" x2=\"{zero_x:.1}\" y2=\"{pb:.1}\" stroke=\"#94A3B8\" stroke-width=\"0.9\" stroke-dasharray=\"3,3\"/>\n"
    ));

    let stride = (points.len() / 8000).max(1);
    for &(sl2r, rdg) in points.iter().step_by(stride) {
        if !sl2r.is_finite() || !rdg.is_finite() || !(-0.05..=0.05).contains(&sl2r) || !(0.0..=2.0).contains(&rdg) {
            continue;
        }
        let px = pl + ((sl2r + 0.05) / 0.10) as f64 * pw;
        let py = pb - (rdg / 2.0) as f64 * ph;
        let hex = if sl2r < -0.01 {
            "#0C44E8"
        } else if sl2r > 0.01 {
            "#E22424"
        } else {
            "#26D058"
        };
        svg.push_str(&format!(
            "<circle cx=\"{px:.2}\" cy=\"{py:.2}\" r=\"1.1\" fill=\"{hex}\" opacity=\"0.78\"/>\n"
        ));
    }

    svg.push_str(&format!(
        "<rect x=\"{pl:.1}\" y=\"{pt:.1}\" width=\"{pw:.1}\" height=\"{ph:.1}\" fill=\"none\" stroke=\"#000000\" stroke-width=\"{stroke_w:.2}\"/>\n\
         <text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-family=\"{ff}\" font-size=\"11\" font-weight=\"{fw}\" fill=\"#000000\">sign(λ₂)ρ (a.u.)</text>\n\
         <text x=\"14\" y=\"{:.1}\" text-anchor=\"middle\" transform=\"rotate(-90 14 {:.1})\" font-family=\"{ff}\" font-size=\"11\" font-weight=\"{fw}\" fill=\"#000000\">RDG</text>\n\
         </svg>\n",
        (pl + pr) * 0.5,
        h - 10.0,
        (pt + pb) * 0.5,
        (pt + pb) * 0.5
    ));
    svg
}

/// Export LaTeX `booktabs` publication three-line table.
pub fn export_booktabs_latex_table(
    caption: &str,
    label: &str,
    headers: &[&str],
    rows: &[Vec<String>],
) -> String {
    let col_spec = if headers.is_empty() {
        String::new()
    } else {
        let mut s = String::from("l");
        for _ in 1..headers.len() {
            s.push('c');
        }
        s
    };
    let mut out = format!(
        "\\begin{{table}}[htbp]\n\\centering\n\\caption{{{caption}}}\n\\label{{{label}}}\n\\begin{{tabular}}{{{col_spec}}}\n\\toprule\n"
    );
    out.push_str(&headers.join(" & "));
    out.push_str(" \\\\\n\\midrule\n");
    for row in rows {
        out.push_str(&row.join(" & "));
        out.push_str(" \\\\\n");
    }
    out.push_str("\\bottomrule\n\\end{tabular}\n\\end{table}\n");
    out
}

/// Export Word-compatible HTML three-line table (`.doc`/`.html`, opens cleanly in MS Word).
pub fn export_word_threeline_html(
    caption: &str,
    headers: &[&str],
    rows: &[Vec<String>],
) -> String {
    let mut out = String::from(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\">\
         <style>body{font-family:Arial,'Times New Roman',SimSun,sans-serif;font-size:10.5pt;color:#000;}\
         table{border-collapse:collapse;border-top:1.5pt solid #000;border-bottom:1.5pt solid #000;}\
         th{border-bottom:0.75pt solid #000;padding:4pt 10pt;font-weight:700;text-align:center;}\
         td{padding:3.5pt 10pt;text-align:center;}th:first-child,td:first-child{text-align:left;}\
         caption{caption-side:top;font-weight:700;margin-bottom:4pt;text-align:left;}</style></head><body>\n",
    );
    out.push_str(&format!(
        "<table><caption>{}</caption><thead><tr>",
        escape_xml(caption)
    ));
    for h in headers {
        out.push_str(&format!("<th>{}</th>", escape_xml(h)));
    }
    out.push_str("</tr></thead><tbody>\n");
    for row in rows {
        out.push_str("<tr>");
        for cell in row {
            out.push_str(&format!("<td>{}</td>", escape_xml(cell)));
        }
        out.push_str("</tr>\n");
    }
    out.push_str("</tbody></table></body></html>\n");
    out
}

/// Export clean Origin / DoubaoPlot compatible CSV with UTF-8 headers.
pub fn export_origin_csv(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut out = headers.join(",");
    out.push('\n');
    for row in rows {
        out.push_str(&row.join(","));
        out.push('\n');
    }
    out
}

fn format_tick(v: f64) -> String {
    if v.abs() >= 100.0 {
        format!("{v:.0}")
    } else if v.abs() >= 1.0 || v == 0.0 {
        format!("{v:.2}")
    } else {
        format!("{v:.3}")
    }
}

fn escape_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ecofig_style_v1_roundtrip_and_presets() {
        let style = EcoFigStyleV1::full_width(EcoFigPreset::AcsBold);
        let json = style.to_json().expect("serialize");
        let parsed = EcoFigStyleV1::from_json(&json).expect("deserialize");
        assert_eq!(parsed.schema, ECOFIG_SCHEMA_V1);
        assert_eq!(parsed.dpi, 600);
        assert!((parsed.width_in - 6.50).abs() < 1e-6);
        assert_eq!(parsed.palette.color(0), "#0072B2");

        assert!(EcoFigStyleV1::from_json(r#"{"schema":"wrong.v0"}"#).is_err());
    }

    #[test]
    fn ecofig_svg_and_threeline_tables_meet_spec() {
        let xs = [0.0, 1.0, 2.0, 3.0];
        let ys = [0.1, 0.8, 1.2, 0.9];
        let acs = EcoFigStyleV1::for_preset(EcoFigPreset::AcsBold);
        let svg = export_ecofig_line_svg(
            "RMSD Trajectory",
            "Time (ns)",
            "RMSD (Å)",
            &[EcoLineSeries {
                label: "Backbone",
                color_override: None,
                xs: &xs,
                ys: &ys,
            }],
            &acs,
        );
        assert!(svg.contains("fill=\"#FFFFFF\""));
        assert!(svg.contains("#0072B2"));
        assert!(svg.contains("width=\"3.35in\""));
        assert!(svg.contains("clip-path=\"url(#ecoClip)\""));

        let trans = EcoFigStyleV1::for_preset(EcoFigPreset::TransparentPub);
        let t_svg = export_ecofig_histogram_svg(
            "Face-on / Edge-on",
            "Tilt Angle (°)",
            "Population (%)",
            &[15.0, 45.0, 75.0],
            &[("PM6", &[52.0, 28.0, 20.0]), ("BTP", &[61.0, 25.0, 14.0])],
            &trans,
        );
        assert!(!t_svg.contains("fill=\"#FFFFFF\""));
        assert!(t_svg.contains("#D55E00"));

        let rdg_svg = export_ecofig_rdg_scatter_svg(
            "IGMH Scatter",
            &[(-0.03, 0.4), (0.0, 0.15), (0.03, 0.8)],
            &acs,
        );
        assert!(rdg_svg.contains("sign(λ₂)ρ"));
        assert!(rdg_svg.contains("#0C44E8"));
        assert!(rdg_svg.contains("#26D058"));
        assert!(rdg_svg.contains("#E22424"));

        let tex = export_booktabs_latex_table(
            "Morphology Summary",
            "tab:morph",
            &["System", "$S_{\\mathrm{Herman}}$", "$d_{\\pi\\text{-}\\pi}$ (\\AA)"],
            &[vec!["PM6:BTP".into(), "0.42".into(), "3.58".into()]],
        );
        assert!(tex.contains("\\toprule"));
        assert!(tex.contains("\\midrule"));
        assert!(tex.contains("\\bottomrule"));

        let html = export_word_threeline_html(
            "Morphology Summary",
            &["System", "S_Herman"],
            &[vec!["PM6:BTP".into(), "0.42".into()]],
        );
        assert!(html.contains("border-top:1.5pt solid #000"));
        assert!(html.contains("border-bottom:1.5pt solid #000"));
    }
}
