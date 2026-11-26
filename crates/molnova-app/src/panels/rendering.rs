//! Render Panel — 表示法和颜色工具栏、LOD 指示器与偏好持久化（F4-02 / P3-05 契约）
//!
//! - `Representation` 下拉菜单（BallStick / Vdw / Line / Points）
//! - `ColorScheme` 下拉菜单（Element/CPK / Chain / Residue / Uniform）
//! - `LOD` 指示器与 Auto / Manual 切换
//! - 半径缩放严格保持埃 (Å) 数据单位
//! - 在无权威键的 GRO 等结构上使用 BallStick/Line 时明确提示不可用键，绝不静默伪造键

use crate::preferences::Preferences;
use molnova_core::molecule::Molecule;
use molnova_render::colors::{
    AtomStyleMap, ColorScheme as RenderColorScheme, LARGE_SYSTEM_LOD_THRESHOLD, Representation,
};
use molnova_render::renderer::RepresentationMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorScheme {
    #[default]
    Cpk,
    Chain,
    Residue,
    Uniform,
}

impl ColorScheme {
    pub const fn as_str(self) -> &'static str {
        match self {
            ColorScheme::Cpk => "Cpk",
            ColorScheme::Chain => "Chain",
            ColorScheme::Residue => "Residue",
            ColorScheme::Uniform => "Uniform",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "chain" => ColorScheme::Chain,
            "residue" | "res" => ColorScheme::Residue,
            "uniform" => ColorScheme::Uniform,
            _ => ColorScheme::Cpk,
        }
    }

    /// 映射到 `molnova-render` 统一着色方案
    pub const fn to_render_scheme(self) -> RenderColorScheme {
        match self {
            ColorScheme::Cpk | ColorScheme::Uniform => RenderColorScheme::Element,
            ColorScheme::Chain => RenderColorScheme::Chain,
            ColorScheme::Residue => RenderColorScheme::Residue,
        }
    }
}

#[derive(Debug, Clone)]
pub struct RenderPanel {
    pub representation: RepresentationMode,
    pub color_scheme: ColorScheme,
    /// 半径缩放系数（单位：无量纲乘数，作用于 Å 范德华半径）
    pub radius_scale: f32,
    /// 自动 LOD 模式开关（true = Auto，false = Manual）
    pub auto_lod: bool,
    /// 当前帧显示的 LOD 状态标签
    pub lod_indicator: String,
    /// 当前无键结构警告文案（例如无 bonds 的 GRO 切到 BallStick 时）
    pub bond_notice: Option<String>,
}

impl Default for RenderPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderPanel {
    pub fn new() -> Self {
        Self {
            representation: RepresentationMode::BallStick,
            color_scheme: ColorScheme::Cpk,
            radius_scale: 1.0,
            auto_lod: true,
            lod_indicator: "LOD: Auto (Full)".to_string(),
            bond_notice: None,
        }
    }

    /// 将当前表示法映射为序列化字符串
    pub const fn representation_name(mode: RepresentationMode) -> &'static str {
        match mode {
            RepresentationMode::BallStick => "BallStick",
            RepresentationMode::Vdw => "Vdw",
            RepresentationMode::Line => "Line",
            RepresentationMode::Points => "Points",
            RepresentationMode::Cartoon => "Cartoon",
        }
    }

    /// 从序列化字符串恢复表示法
    pub fn parse_representation(name: &str) -> RepresentationMode {
        match name.trim().to_ascii_lowercase().as_str() {
            "vdw" => RepresentationMode::Vdw,
            "line" | "wireframe" => RepresentationMode::Line,
            "points" => RepresentationMode::Points,
            "cartoon" => RepresentationMode::Cartoon,
            _ => RepresentationMode::BallStick,
        }
    }

    /// 计算保持埃 (Å) 单位的最终渲染半径
    pub fn effective_radius_angstrom(&self, vdw_radius_angstrom: f32) -> f32 {
        let rep = Representation::from_mode(self.representation);
        vdw_radius_angstrom.max(0.0) * rep.radius_scale() * self.radius_scale.clamp(0.1, 3.0)
    }

    /// 根据分子规模与自动/手动模式更新 LOD 指示器，并返回有效表示法
    pub fn resolve_effective_representation(&mut self, atom_count: usize) -> Representation {
        let requested = Representation::from_mode(self.representation);
        if self.auto_lod {
            let decision = AtomStyleMap::resolve_representation_lod(requested, atom_count);
            if let Some(badge) = decision.ui_aggregation_badge {
                self.lod_indicator = badge;
            } else {
                self.lod_indicator =
                    format!("LOD: Auto (Full, {atom_count} <= {LARGE_SYSTEM_LOD_THRESHOLD})");
            }
            decision.effective
        } else {
            self.lod_indicator = format!("LOD: Manual ({requested:?})");
            requested
        }
    }

    /// 检查无权威键的分子（例如 GRO）在需要键的表示法下的提示，绝不静默伪造键
    pub fn evaluate_bond_notice(&mut self, mol: Option<&Molecule>) -> Option<String> {
        let needs_bonds = matches!(
            self.representation,
            RepresentationMode::BallStick | RepresentationMode::Line
        );
        let notice = match mol {
            Some(m) if needs_bonds && m.bonds.is_empty() && !m.atoms.is_empty() => Some(
                "No authoritative bonds available (e.g. GRO structure); displaying atoms without fabricating bonds."
                    .to_string(),
            ),
            _ => None,
        };
        self.bond_notice = notice.clone();
        notice
    }

    /// 将当前工具栏设置同步写入用户偏好
    pub fn save_to_preferences(&self, prefs: &mut Preferences) {
        prefs.representation = Self::representation_name(self.representation).to_string();
        prefs.color_scheme = self.color_scheme.as_str().to_string();
        prefs.auto_lod = self.auto_lod;
        prefs.set_radius_scale(self.radius_scale);
    }

    /// 从用户偏好恢复表示法、配色方案、自动 LOD 与半径缩放
    pub fn load_from_preferences(&mut self, prefs: &Preferences) {
        self.representation = Self::parse_representation(&prefs.representation);
        self.color_scheme = ColorScheme::from_str_lossy(&prefs.color_scheme);
        self.auto_lod = prefs.auto_lod;
        self.radius_scale = prefs.radius_scale();
    }

    /// 渲染绘图模式、颜色 Scheme 下拉菜单、LOD 指示器与 Auto/Manual 开关（F4-02 / P3-05 契约）
    ///
    /// 若参数发生变化，返回 `true` 以通知主循环同步更新 GPU 缓冲区与 Uniforms
    pub fn ui(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        ui.collapsing("Representation & Color", |ui| {
            let prev_rep = self.representation;
            egui::ComboBox::from_label("Representation")
                .selected_text(Self::representation_name(self.representation))
                .show_ui(ui, |ui| {
                    ui.selectable_value(
                        &mut self.representation,
                        RepresentationMode::BallStick,
                        "Ball & Stick",
                    );
                    ui.selectable_value(&mut self.representation, RepresentationMode::Vdw, "VDW");
                    ui.selectable_value(&mut self.representation, RepresentationMode::Line, "Line");
                    ui.selectable_value(
                        &mut self.representation,
                        RepresentationMode::Points,
                        "Points",
                    );
                });
            if self.representation != prev_rep {
                changed = true;
            }

            let prev_col = self.color_scheme;
            egui::ComboBox::from_label("Color Scheme")
                .selected_text(self.color_scheme.as_str())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.color_scheme, ColorScheme::Cpk, "CPK (Element)");
                    ui.selectable_value(&mut self.color_scheme, ColorScheme::Chain, "By Chain");
                    ui.selectable_value(&mut self.color_scheme, ColorScheme::Residue, "By Residue");
                    ui.selectable_value(&mut self.color_scheme, ColorScheme::Uniform, "Uniform");
                });
            if self.color_scheme != prev_col {
                changed = true;
            }

            let prev_scale = self.radius_scale;
            ui.add(egui::Slider::new(&mut self.radius_scale, 0.25..=2.5).text("Radius Scale (×Å)"));
            if (self.radius_scale - prev_scale).abs() > 1e-4 {
                changed = true;
            }

            ui.separator();
            let prev_lod = self.auto_lod;
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.auto_lod, "Auto LOD");
                ui.label(&self.lod_indicator);
            });
            if self.auto_lod != prev_lod {
                changed = true;
            }

            if let Some(ref notice) = self.bond_notice {
                ui.colored_label(egui::Color32::from_rgb(230, 180, 60), notice);
            }
        });
        changed
    }
}
