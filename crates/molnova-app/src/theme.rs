//! Studio Design System — 现代科研级暗色/浅色主题、卡片容器、画布背景预设与 3D 视口交互轴 Gizmo

use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Pos2, RichText, Sense, Stroke, TextStyle, Vec2};
use molnova_render::camera::{Camera, ProjectionMode, StandardView};

/// 左侧工作区标签页
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTab {
    #[default]
    Structure,
    Style,
    Tools,
    Science,
}

/// 3D 视口画布背景预设（严格 sRGB -> 线性色彩空间校准）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BackdropPreset {
    #[default]
    Obsidian,
    Midnight,
    Graphite,
    PaperWhite,
}

impl BackdropPreset {
    pub const ALL: [Self; 4] = [
        Self::Obsidian,
        Self::Midnight,
        Self::Graphite,
        Self::PaperWhite,
    ];

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Obsidian, true) => "黑曜石",
            (Self::Obsidian, false) => "Obsidian",
            (Self::Midnight, true) => "深空蓝",
            (Self::Midnight, false) => "Midnight",
            (Self::Graphite, true) => "石墨灰",
            (Self::Graphite, false) => "Graphite",
            (Self::PaperWhite, true) => "论文纯白",
            (Self::PaperWhite, false) => "Paper White",
        }
    }

    pub const fn swatch_srgb(self) -> Color32 {
        match self {
            Self::Obsidian => Color32::from_rgb(13, 17, 26),
            Self::Midnight => Color32::from_rgb(18, 28, 45),
            Self::Graphite => Color32::from_rgb(36, 42, 54),
            Self::PaperWhite => Color32::from_rgb(248, 250, 252),
        }
    }

    /// 供 sRGB Swapchain (`Bgra8UnormSrgb`) 使用的精确线性清屏色
    pub const fn clear_color_linear(self) -> wgpu::Color {
        match self {
            Self::Obsidian => wgpu::Color { r: 0.004, g: 0.006, b: 0.011, a: 1.0 },
            Self::Midnight => wgpu::Color { r: 0.006, g: 0.012, b: 0.028, a: 1.0 },
            Self::Graphite => wgpu::Color { r: 0.018, g: 0.024, b: 0.038, a: 1.0 },
            Self::PaperWhite => wgpu::Color { r: 0.96, g: 0.97, b: 0.99, a: 1.0 },
        }
    }
}

/// 8 套设计师级全局界面主题（严格校准中性灰阶、1px 细腻描边与 WCAG AAA 高对比文字）
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum UiThemePreset {
    /// Linear 极简深炭（中性炭黑 + 克制靛蓝，现代专业工具首选）
    #[default]
    LinearCharcoal,
    /// Apple 极简浅灰白（macOS #F5F5F7 底 + 纯白卡片 + 墨黑文字）
    AppleLight,
    /// Catppuccin 柔雅摩卡（柔和紫灰暗色 + 薰衣草蓝，久看零疲劳）
    CatppuccinMocha,
    /// GitHub 柔暗石板（低对比护眼深灰蓝）
    GitHubDimmed,
    /// Vercel 极客纯黑（极简纯黑 + 祖母绿点缀）
    VercelNoir,
    /// Tokyo Night 深邃夜蓝（经典代码级蓝紫暗色）
    TokyoNight,
    /// Notion 纯净白纸（极简纯白 + 暖灰边界，适合论文截图）
    NotionClean,
    /// 暖玉象牙护眼（低蓝光暖米纸底 + 陶土琥珀）
    WarmIvory,
}

/// 主题色板结构体（统一驱动全局面板、卡片、按钮与文字对比度）
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub panel_bg: Color32,
    pub card_bg: Color32,
    pub control_bg: Color32,
    pub control_hover: Color32,
    pub input_bg: Color32,
    pub border: Color32,
    pub border_hover: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
}

/// 可叠加在任意主题上的 7 种精致强调色（默认跟随主题 / 靛蓝 / 苹果蓝 / 祖母绿 / 玫瑰红 / 琥珀金 / 石墨银）
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum UiAccentChoice {
    #[default]
    ThemeDefault,
    Indigo,
    OceanBlue,
    Emerald,
    Rose,
    Amber,
    Violet,
}

impl UiAccentChoice {
    pub const ALL: [Self; 7] = [
        Self::ThemeDefault,
        Self::Indigo,
        Self::OceanBlue,
        Self::Emerald,
        Self::Rose,
        Self::Amber,
        Self::Violet,
    ];

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::ThemeDefault, true) => "主题默认",
            (Self::ThemeDefault, false) => "Default",
            (Self::Indigo, true) => "靛蓝",
            (Self::Indigo, false) => "Indigo",
            (Self::OceanBlue, true) => "深海蓝",
            (Self::OceanBlue, false) => "Ocean",
            (Self::Emerald, true) => "祖母绿",
            (Self::Emerald, false) => "Emerald",
            (Self::Rose, true) => "绯红",
            (Self::Rose, false) => "Rose",
            (Self::Amber, true) => "琥珀",
            (Self::Amber, false) => "Amber",
            (Self::Violet, true) => "紫罗兰",
            (Self::Violet, false) => "Violet",
        }
    }

    pub const fn resolve(self, theme_default: Color32) -> Color32 {
        match self {
            Self::ThemeDefault => theme_default,
            Self::Indigo => Color32::from_rgb(94, 106, 210),
            Self::OceanBlue => Color32::from_rgb(14, 116, 224),
            Self::Emerald => Color32::from_rgb(16, 163, 127),
            Self::Rose => Color32::from_rgb(225, 29, 72),
            Self::Amber => Color32::from_rgb(217, 119, 6),
            Self::Violet => Color32::from_rgb(139, 92, 246),
        }
    }
}

impl UiThemePreset {
    pub const ALL: [Self; 8] = [
        Self::LinearCharcoal,
        Self::AppleLight,
        Self::CatppuccinMocha,
        Self::GitHubDimmed,
        Self::VercelNoir,
        Self::TokyoNight,
        Self::NotionClean,
        Self::WarmIvory,
    ];

    pub const fn is_dark(self) -> bool {
        self.palette().is_dark
    }

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::LinearCharcoal, true) => "Linear 极简深炭",
            (Self::LinearCharcoal, false) => "Linear Charcoal",
            (Self::AppleLight, true) => "Apple 极简浅白",
            (Self::AppleLight, false) => "Apple Light",
            (Self::CatppuccinMocha, true) => "Catppuccin 摩卡",
            (Self::CatppuccinMocha, false) => "Catppuccin Mocha",
            (Self::GitHubDimmed, true) => "GitHub 柔暗灰",
            (Self::GitHubDimmed, false) => "GitHub Dimmed",
            (Self::VercelNoir, true) => "Vercel 极客纯黑",
            (Self::VercelNoir, false) => "Vercel Noir",
            (Self::TokyoNight, true) => "Tokyo Night 夜蓝",
            (Self::TokyoNight, false) => "Tokyo Night",
            (Self::NotionClean, true) => "Notion 纯净白纸",
            (Self::NotionClean, false) => "Notion Clean",
            (Self::WarmIvory, true) => "暖玉象牙护眼",
            (Self::WarmIvory, false) => "Warm Ivory",
        }
    }

    pub const fn palette(self) -> ThemePalette {
        match self {
            Self::LinearCharcoal => ThemePalette {
                is_dark: true,
                panel_bg: Color32::from_rgb(17, 18, 21),
                card_bg: Color32::from_rgb(23, 25, 30),
                control_bg: Color32::from_rgb(31, 34, 42),
                control_hover: Color32::from_rgb(42, 46, 57),
                input_bg: Color32::from_rgb(13, 14, 17),
                border: Color32::from_rgb(44, 48, 58),
                border_hover: Color32::from_rgb(74, 82, 102),
                text_primary: Color32::from_rgb(238, 240, 244),
                text_muted: Color32::from_rgb(142, 149, 165),
                accent: Color32::from_rgb(94, 106, 210),
                accent_text: Color32::WHITE,
            },
            Self::AppleLight => ThemePalette {
                is_dark: false,
                panel_bg: Color32::from_rgb(245, 245, 247),
                card_bg: Color32::from_rgb(255, 255, 255),
                control_bg: Color32::from_rgb(235, 237, 242),
                control_hover: Color32::from_rgb(224, 228, 236),
                input_bg: Color32::from_rgb(255, 255, 255),
                border: Color32::from_rgb(214, 218, 226),
                border_hover: Color32::from_rgb(160, 170, 186),
                text_primary: Color32::from_rgb(29, 29, 31),
                text_muted: Color32::from_rgb(106, 110, 120),
                accent: Color32::from_rgb(0, 113, 227),
                accent_text: Color32::WHITE,
            },
            Self::CatppuccinMocha => ThemePalette {
                is_dark: true,
                panel_bg: Color32::from_rgb(24, 24, 37),
                card_bg: Color32::from_rgb(30, 30, 46),
                control_bg: Color32::from_rgb(45, 47, 66),
                control_hover: Color32::from_rgb(59, 62, 86),
                input_bg: Color32::from_rgb(17, 17, 27),
                border: Color32::from_rgb(66, 69, 92),
                border_hover: Color32::from_rgb(116, 127, 166),
                text_primary: Color32::from_rgb(205, 214, 244),
                text_muted: Color32::from_rgb(147, 153, 178),
                accent: Color32::from_rgb(114, 135, 253),
                accent_text: Color32::WHITE,
            },
            Self::GitHubDimmed => ThemePalette {
                is_dark: true,
                panel_bg: Color32::from_rgb(28, 33, 40),
                card_bg: Color32::from_rgb(34, 39, 46),
                control_bg: Color32::from_rgb(45, 51, 59),
                control_hover: Color32::from_rgb(58, 66, 76),
                input_bg: Color32::from_rgb(22, 27, 34),
                border: Color32::from_rgb(64, 72, 83),
                border_hover: Color32::from_rgb(99, 110, 123),
                text_primary: Color32::from_rgb(212, 222, 232),
                text_muted: Color32::from_rgb(132, 144, 158),
                accent: Color32::from_rgb(65, 132, 228),
                accent_text: Color32::WHITE,
            },
            Self::VercelNoir => ThemePalette {
                is_dark: true,
                panel_bg: Color32::from_rgb(10, 10, 11),
                card_bg: Color32::from_rgb(18, 18, 20),
                control_bg: Color32::from_rgb(28, 28, 31),
                control_hover: Color32::from_rgb(40, 40, 45),
                input_bg: Color32::from_rgb(6, 6, 7),
                border: Color32::from_rgb(42, 42, 46),
                border_hover: Color32::from_rgb(76, 76, 84),
                text_primary: Color32::from_rgb(242, 242, 242),
                text_muted: Color32::from_rgb(142, 142, 147),
                accent: Color32::from_rgb(16, 163, 127),
                accent_text: Color32::WHITE,
            },
            Self::TokyoNight => ThemePalette {
                is_dark: true,
                panel_bg: Color32::from_rgb(22, 24, 35),
                card_bg: Color32::from_rgb(29, 32, 48),
                control_bg: Color32::from_rgb(40, 45, 66),
                control_hover: Color32::from_rgb(53, 60, 88),
                input_bg: Color32::from_rgb(17, 19, 28),
                border: Color32::from_rgb(56, 64, 94),
                border_hover: Color32::from_rgb(96, 114, 168),
                text_primary: Color32::from_rgb(206, 215, 245),
                text_muted: Color32::from_rgb(129, 139, 178),
                accent: Color32::from_rgb(97, 140, 238),
                accent_text: Color32::WHITE,
            },
            Self::NotionClean => ThemePalette {
                is_dark: false,
                panel_bg: Color32::from_rgb(250, 250, 249),
                card_bg: Color32::from_rgb(255, 255, 255),
                control_bg: Color32::from_rgb(240, 239, 236),
                control_hover: Color32::from_rgb(229, 228, 224),
                input_bg: Color32::from_rgb(255, 255, 255),
                border: Color32::from_rgb(222, 220, 215),
                border_hover: Color32::from_rgb(178, 175, 168),
                text_primary: Color32::from_rgb(45, 49, 52),
                text_muted: Color32::from_rgb(118, 117, 112),
                accent: Color32::from_rgb(35, 131, 226),
                accent_text: Color32::WHITE,
            },
            Self::WarmIvory => ThemePalette {
                is_dark: false,
                panel_bg: Color32::from_rgb(246, 242, 234),
                card_bg: Color32::from_rgb(253, 251, 247),
                control_bg: Color32::from_rgb(237, 231, 220),
                control_hover: Color32::from_rgb(227, 219, 205),
                input_bg: Color32::from_rgb(255, 253, 250),
                border: Color32::from_rgb(218, 208, 192),
                border_hover: Color32::from_rgb(184, 152, 114),
                text_primary: Color32::from_rgb(42, 35, 28),
                text_muted: Color32::from_rgb(118, 106, 90),
                accent: Color32::from_rgb(180, 83, 9),
                accent_text: Color32::WHITE,
            },
        }
    }

    pub const fn accent_color(self) -> Color32 {
        self.palette().accent
    }

    pub const fn swatch_bg(self) -> Color32 {
        self.palette().panel_bg
    }
}

/// 应用 MolNova 现代科研工作室主题（兼容旧调用）
pub fn apply_studio_theme(ctx: &egui::Context, dark_mode: bool) {
    let preset = if dark_mode {
        UiThemePreset::LinearCharcoal
    } else {
        UiThemePreset::AppleLight
    };
    apply_studio_theme_full(ctx, preset, UiAccentChoice::ThemeDefault, 1.0, 6);
}

fn blend_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 { ((x as f32) * (1.0 - t) + (y as f32) * t).round() as u8 };
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// 应用完整可定制全局界面主题（8 套设计师主题 × 7 种强调色 × 字体缩放 × 圆角半径）
pub fn apply_studio_theme_full(
    ctx: &egui::Context,
    preset: UiThemePreset,
    accent_choice: UiAccentChoice,
    font_scale: f32,
    corner_radius: u8,
) {
    // 1080p 像素网格对齐：杜绝亚像素偏移引起的中文笔画发虚
    ctx.tessellation_options_mut(|opts| {
        opts.round_text_to_pixels = true;
        opts.round_line_segments_to_pixels = true;
        opts.round_rects_to_pixels = true;
    });

    let mut style = (*ctx.global_style()).clone();
    let s = font_scale.clamp(0.85, 1.35);
    let r = corner_radius.clamp(2, 12);
    let wr = r.saturating_add(3).min(14);
    let p = preset.palette();
    let accent = accent_choice.resolve(p.accent);

    // 整数像素步进字号，确保 100% DPI 1920×1080 下中英文笔画实心锐利
    let snap = |base: f32| -> f32 { (base * s).round().max(10.0) };
    style.text_styles = [
        (TextStyle::Heading, FontId::new(snap(16.0), FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(snap(14.0), FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(snap(13.5), FontFamily::Proportional)),
        (TextStyle::Small, FontId::new(snap(12.0), FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(snap(13.0), FontFamily::Monospace)),
    ]
    .into();

    style.spacing.item_spacing = Vec2::new(7.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.window_margin = Margin::same(14);
    style.spacing.indent = 16.0;
    style.spacing.slider_width = 148.0;
    style.spacing.interact_size = Vec2::new(34.0, 24.0 * s.max(1.0));

    let mut v = if p.is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    v.panel_fill = p.panel_bg;
    v.window_fill = p.card_bg;
    v.faint_bg_color = p.control_bg;
    v.extreme_bg_color = p.input_bg;
    v.code_bg_color = p.input_bg;
    // 不强制 override_text_color，让选中胶囊文字色 (selection.stroke) 与正文字色 (widgets.*.fg_stroke) 各自独立高对比
    v.override_text_color = None;
    v.window_stroke = Stroke::new(1.0, p.border);

    // Apple / Linear 现代选中胶囊配色：浅色用柔蓝浅底 + 深蓝锐字；深色用饱和主色底 + 纯白锐字
    if p.is_dark {
        v.selection.bg_fill = blend_color(p.card_bg, accent, 0.42);
        v.selection.stroke = Stroke::new(1.2, Color32::WHITE);
    } else {
        v.selection.bg_fill = blend_color(Color32::WHITE, accent, 0.18);
        v.selection.stroke = Stroke::new(1.3, blend_color(accent, Color32::BLACK, 0.25));
    }

    v.widgets.noninteractive.bg_fill = p.card_bg;
    v.widgets.noninteractive.weak_bg_fill = p.card_bg;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_primary);

    v.widgets.inactive.bg_fill = p.control_bg;
    v.widgets.inactive.weak_bg_fill = p.control_bg;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);

    v.widgets.hovered.bg_fill = p.control_hover;
    v.widgets.hovered.weak_bg_fill = p.control_hover;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border_hover);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text_primary);

    // 关键修复：egui 0.37 的 RichText::strong() 读取 widgets.active.fg_stroke.color，保持最高对比主文字色
    v.widgets.active.bg_fill = p.control_hover;
    v.widgets.active.weak_bg_fill = p.control_hover;
    v.widgets.active.bg_stroke = Stroke::new(1.2, accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0, p.text_primary);

    v.widgets.open.bg_fill = p.control_hover;
    v.widgets.open.weak_bg_fill = p.control_hover;
    v.widgets.open.bg_stroke = Stroke::new(1.0, accent);
    v.widgets.open.fg_stroke = Stroke::new(1.0, p.text_primary);

    v.window_corner_radius = CornerRadius::same(wr);
    v.menu_corner_radius = CornerRadius::same(r.saturating_add(1));
    v.popup_shadow = egui::Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 1,
        color: Color32::from_black_alpha(if p.is_dark { 150 } else { 42 }),
    };
    v.window_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 20,
        spread: 1,
        color: Color32::from_black_alpha(if p.is_dark { 170 } else { 48 }),
    };
    v.widgets.noninteractive.corner_radius = CornerRadius::same(r);
    v.widgets.inactive.corner_radius = CornerRadius::same(r);
    v.widgets.hovered.corner_radius = CornerRadius::same(r);
    v.widgets.active.corner_radius = CornerRadius::same(r);
    v.widgets.open.corner_radius = CornerRadius::same(r);
    v.striped = true;

    style.visuals = v;
    ctx.set_global_style(style);
}

/// 现代圆角卡片容器（自动继承当前激活主题的卡片底色、细腻边界与强调色）
pub fn studio_card<R>(
    ui: &mut egui::Ui,
    _dark_mode: bool,
    title: Option<&str>,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let vis = ui.visuals();
    let fill = vis.window_fill;
    let border = vis.window_stroke.color;
    let accent = vis.widgets.active.bg_stroke.color;
    let title_color = if vis.dark_mode {
        Color32::from_rgb(
            accent.r().saturating_add(52),
            accent.g().saturating_add(52),
            accent.b().saturating_add(52),
        )
    } else {
        blend_color(accent, Color32::BLACK, 0.18)
    };
    egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(vis.widgets.noninteractive.corner_radius)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width().max(120.0));
            if let Some(t) = title {
                ui.add(egui::Label::new(RichText::new(t).strong().size(13.0).color(title_color)).wrap());
                ui.add_space(4.0);
            }
            add_contents(ui)
        })
        .inner
}

/// 可折叠现代圆角卡片容器（带折叠箭头 + 可选「弹出独立窗 ↗」按钮，彻底消灭死面板）
pub fn collapsible_studio_card<R: Default>(
    ui: &mut egui::Ui,
    id_salt: &str,
    title: &str,
    default_open: bool,
    help_tip: Option<&str>,
    on_popout: Option<&mut bool>,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let vis = ui.visuals();
    let fill = vis.window_fill;
    let border = vis.window_stroke.color;
    let accent = vis.widgets.active.bg_stroke.color;
    let title_color = if vis.dark_mode {
        Color32::from_rgb(
            accent.r().saturating_add(52),
            accent.g().saturating_add(52),
            accent.b().saturating_add(52),
        )
    } else {
        blend_color(accent, Color32::BLACK, 0.18)
    };

    let state_id = ui.make_persistent_id(id_salt);
    let mut is_open = ui.data_mut(|d| *d.get_temp_mut_or(state_id, default_open));
    let mut ret = R::default();

    egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(vis.widgets.noninteractive.corner_radius)
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_max_width(ui.available_width().max(120.0));
            ui.horizontal_wrapped(|ui| {
                let arrow = if is_open { "▾" } else { "▸" };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{arrow} {title}"))
                                .strong()
                                .size(13.0)
                                .color(title_color),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    is_open = !is_open;
                }
                if let Some(tip) = help_tip {
                    help_badge(ui, tip);
                }
                if let Some(pop) = on_popout
                    && ui
                        .small_button("↗")
                        .on_hover_text("弹出为独立可缩放窗口 / Pop out to floating window")
                        .clicked()
                    {
                        *pop = true;
                    }
            });
            if is_open {
                ui.add_space(4.0);
                ret = add_contents(ui);
            }
        });

    ui.data_mut(|d| d.insert_temp(state_id, is_open));
    ret
}

/// 极简「?」交互提示徽章，悬停显示算法说明或操作步骤
pub fn help_badge(ui: &mut egui::Ui, tip: &str) {
    let vis = ui.visuals();
    let badge_col = if vis.dark_mode {
        Color32::from_rgb(148, 163, 184)
    } else {
        Color32::from_rgb(71, 85, 105)
    };
    ui.add(
        egui::Label::new(RichText::new("ⓘ").size(12.0).color(badge_col))
            .sense(Sense::hover()),
    )
    .on_hover_text(tip);
}

/// 视口浮动 HUD 交互返回动作
#[derive(Debug, Default)]
pub struct ViewportHudAction {
    pub standard_view: Option<StandardView>,
    pub fit_bounds: bool,
    pub toggle_projection: bool,
    pub backdrop: Option<BackdropPreset>,
    /// 绕指定视角局部轴（0=X, 1=Y, 2=Z）精确旋转指定角度（度）
    pub rotate_local_deg: Option<(u8, f32)>,
    /// 缩放倍率（如 1.15 / 0.85）
    pub zoom_factor: Option<f32>,
}

/// 绘制 3D 视口右上角浮动交互式坐标轴 Gizmo + 精确旋转 + 视角/投影/背景快捷胶囊
#[allow(clippy::too_many_arguments)]
pub fn draw_viewport_hud(
    ctx: &egui::Context,
    camera: &Camera,
    _dark_mode: bool,
    backdrop: BackdropPreset,
    right_panel_width: f32,
    rot_axis: &mut u8,
    rot_step_deg: &mut f32,
    zh: bool,
) -> ViewportHudAction {
    let mut action = ViewportHudAction::default();
    let offset_x = -(right_panel_width + 14.0);

    egui::Area::new(egui::Id::from(egui::ViewportId::from_hash_of(
        "viewport_camera_hud",
    )))
    .anchor(egui::Align2::RIGHT_TOP, Vec2::new(offset_x, 78.0))
    .order(egui::Order::Middle)
    .show(ctx, |ui| {
        let wf = ui.visuals().window_fill;
        let wb = ui.visuals().window_stroke.color;
        let ex = ui.visuals().extreme_bg_color;
        let glass_fill = Color32::from_rgba_unmultiplied(wf.r(), wf.g(), wf.b(), 232);
        let glass_border = Color32::from_rgba_unmultiplied(wb.r(), wb.g(), wb.b(), 215);

        egui::Frame::NONE
            .fill(glass_fill)
            .stroke(Stroke::new(1.0, glass_border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    // 1. 实时 3D 旋转坐标轴 Gizmo (点击轴端点可快速对齐视角)
                    let gizmo_size = Vec2::splat(92.0);
                    let (rect, response) = ui.allocate_exact_size(gizmo_size, Sense::click());
                    let painter = ui.painter_at(rect);
                    let center = rect.center();
                    let radius = 34.0_f32;

                    painter.circle(
                        center,
                        42.0,
                        Color32::from_rgba_unmultiplied(ex.r(), ex.g(), ex.b(), 215),
                        Stroke::new(1.0, glass_border),
                    );

                    // 从相机视图矩阵提取旋转分量（view * world_axis）
                    let view = camera.view_matrix();
                    let project_axis = |ax: [f32; 3]| -> (f32, f32, f32) {
                        let vx = view[(0, 0)] * ax[0] + view[(0, 1)] * ax[1] + view[(0, 2)] * ax[2];
                        let vy = view[(1, 0)] * ax[0] + view[(1, 1)] * ax[1] + view[(1, 2)] * ax[2];
                        let vz = view[(2, 0)] * ax[0] + view[(2, 1)] * ax[1] + view[(2, 2)] * ax[2];
                        (vx, -vy, vz)
                    };

                    let mut axes = [
                        ("X", [1.0, 0.0, 0.0], Color32::from_rgb(248, 113, 113), StandardView::Right),
                        ("Y", [0.0, 1.0, 0.0], Color32::from_rgb(74, 222, 128), StandardView::Top),
                        ("Z", [0.0, 0.0, 1.0], Color32::from_rgb(56, 189, 248), StandardView::Front),
                    ]
                    .map(|(label, vec, color, sv)| {
                        let (sx, sy, sz) = project_axis(vec);
                        (label, sx, sy, sz, color, sv)
                    });

                    // 按深度从远到近排序绘制，避免前后遮挡错乱
                    axes.sort_by(|a, b| a.3.partial_cmp(&b.3).unwrap_or(std::cmp::Ordering::Equal));

                    let click_pos = if response.clicked() {
                        response.interact_pointer_pos()
                    } else {
                        None
                    };

                    for (label, sx, sy, sz, color, sv) in axes {
                        let end = Pos2::new(center.x + sx * radius, center.y + sy * radius);
                        let neg = Pos2::new(center.x - sx * (radius * 0.55), center.y - sy * (radius * 0.55));
                        let dim = Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 85);
                        painter.line_segment([center, neg], Stroke::new(1.2, dim));
                        painter.line_segment(
                            [center, end],
                            Stroke::new(if sz >= 0.0 { 2.4 } else { 1.6 }, color),
                        );
                        painter.circle_filled(end, 8.5, color);
                        painter.text(
                            end,
                            egui::Align2::CENTER_CENTER,
                            label,
                            FontId::new(10.5, FontFamily::Proportional),
                            Color32::from_rgb(12, 16, 24),
                        );
                        if let Some(cp) = click_pos
                            && cp.distance(end) <= 11.0
                        {
                            action.standard_view = Some(sv);
                        }
                    }

                    ui.add_space(6.0);

                    // 2. 快捷标准视角两行胶囊
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.spacing_mut().button_padding = Vec2::new(6.0, 3.0);
                        if ui.small_button("+X").on_hover_text(if zh { "右视图 (+X)" } else { "Right (+X)" }).clicked() {
                            action.standard_view = Some(StandardView::Right);
                        }
                        if ui.small_button("+Y").on_hover_text(if zh { "俯视图 (+Y)" } else { "Top (+Y)" }).clicked() {
                            action.standard_view = Some(StandardView::Top);
                        }
                        if ui.small_button("+Z").on_hover_text(if zh { "正视图 (+Z)" } else { "Front (+Z)" }).clicked() {
                            action.standard_view = Some(StandardView::Front);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.spacing_mut().button_padding = Vec2::new(6.0, 3.0);
                        if ui.small_button("-X").on_hover_text(if zh { "左视图 (-X)" } else { "Left (-X)" }).clicked() {
                            action.standard_view = Some(StandardView::Left);
                        }
                        if ui.small_button("-Y").on_hover_text(if zh { "仰视图 (-Y)" } else { "Bottom (-Y)" }).clicked() {
                            action.standard_view = Some(StandardView::Bottom);
                        }
                        if ui.small_button("-Z").on_hover_text(if zh { "后视图 (-Z)" } else { "Back (-Z)" }).clicked() {
                            action.standard_view = Some(StandardView::Back);
                        }
                    });

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.spacing_mut().button_padding = Vec2::new(6.0, 3.0);
                        if ui.small_button(if zh { "等轴" } else { "Iso" }).clicked() {
                            action.standard_view = Some(StandardView::Isometric);
                        }
                        if ui.small_button(if zh { "适配" } else { "Fit" }).clicked() {
                            action.fit_bounds = true;
                        }
                    });

                    ui.add_space(4.0);

                    // 3. 透视 / 正交投影一键切换胶囊
                    let is_ortho = camera.projection == ProjectionMode::Orthographic;
                    let proj_label = match (is_ortho, zh) {
                        (false, true) => "投影: 透视",
                        (true, true) => "投影: 正交",
                        (false, false) => "Proj: Persp",
                        (true, false) => "Proj: Ortho",
                    };
                    if ui
                        .selectable_label(is_ortho, RichText::new(proj_label).size(11.5))
                        .on_hover_text(if zh { "点击切换透视 / 正交投影" } else { "Toggle Perspective / Orthographic" })
                        .clicked()
                    {
                        action.toggle_projection = true;
                    }

                    ui.add_space(4.0);

                    // 4. 精确自定义轴旋转 & 缩放控制（对标 VMD rotate x/y/z & VESTA 视角步进）
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        ui.spacing_mut().button_padding = Vec2::new(5.0, 2.0);
                        for (idx, lbl) in [(0u8, "X"), (1u8, "Y"), (2u8, "Z")] {
                            if ui.selectable_label(*rot_axis == idx, RichText::new(lbl).size(11.0)).clicked() {
                                *rot_axis = idx;
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        ui.spacing_mut().button_padding = Vec2::new(4.0, 2.0);
                        if ui
                            .small_button("−")
                            .on_hover_text(if zh { "反向旋转指定角度" } else { "Rotate −Δ°" })
                            .clicked()
                        {
                            action.rotate_local_deg = Some((*rot_axis, -(*rot_step_deg)));
                        }
                        ui.add(
                            egui::DragValue::new(rot_step_deg)
                                .range(1.0..=180.0)
                                .speed(1.0)
                                .suffix("°")
                                .max_decimals(0),
                        );
                        if ui
                            .small_button("+")
                            .on_hover_text(if zh { "正向旋转指定角度" } else { "Rotate +Δ°" })
                            .clicked()
                        {
                            action.rotate_local_deg = Some((*rot_axis, *rot_step_deg));
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        ui.spacing_mut().button_padding = Vec2::new(4.0, 2.0);
                        if ui.small_button("15°").clicked() {
                            *rot_step_deg = 15.0;
                        }
                        if ui.small_button("45°").clicked() {
                            *rot_step_deg = 45.0;
                        }
                        if ui.small_button("90°").clicked() {
                            *rot_step_deg = 90.0;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.spacing_mut().button_padding = Vec2::new(6.0, 2.0);
                        if ui
                            .small_button(if zh { "缩小" } else { "−Zoom" })
                            .clicked()
                        {
                            action.zoom_factor = Some(0.85);
                        }
                        if ui
                            .small_button(if zh { "放大" } else { "+Zoom" })
                            .clicked()
                        {
                            action.zoom_factor = Some(1.18);
                        }
                    });

                    ui.add_space(4.0);

                    // 5. 画布背景色快速圆点
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for preset in BackdropPreset::ALL {
                            let (dot_rect, dot_resp) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::click());
                            let active = preset == backdrop;
                            let stroke = if active {
                                Stroke::new(2.0, Color32::from_rgb(56, 189, 248))
                            } else {
                                Stroke::new(1.0, Color32::from_rgb(120, 136, 160))
                            };
                            ui.painter().circle(dot_rect.center(), 6.5, preset.swatch_srgb(), stroke);
                            if dot_resp.on_hover_text(preset.label(zh)).clicked() {
                                action.backdrop = Some(preset);
                            }
                        }
                    });
                });
            });
    });

    action
}

/// Return an expansive drag boundary covering the full application viewport + generous overflow
/// so floating studio windows are never boxed in by sidebars, toolbars, or canvas HUDs.
pub fn unconfined_window_rect(ctx: &egui::Context) -> egui::Rect {
    let screen = ctx.content_rect();
    egui::Rect::from_min_max(
        egui::pos2(screen.min.x - 240.0, screen.min.y),
        egui::pos2(screen.max.x + 240.0, screen.max.y + 240.0),
    )
}

/// Compute an adaptive default window size clamped inside the current viewport so no floating
/// studio window ever overflows smaller laptop/split-screen displays.
pub fn adaptive_window_size(
    ctx: &egui::Context,
    preferred_w: f32,
    preferred_h: f32,
    min_w: f32,
    min_h: f32,
) -> Vec2 {
    let sc = ctx.content_rect();
    let max_w = (sc.width() * 0.90).max(min_w);
    let max_h = (sc.height() * 0.86).max(min_h);
    Vec2::new(
        preferred_w.clamp(min_w, max_w),
        preferred_h.clamp(min_h, max_h),
    )
}

/// Dynamic upper bound for resizable docked side panels (never hardcoded to a fixed pixel cap).
pub fn adaptive_panel_max_width(ctx: &egui::Context) -> f32 {
    (ctx.content_rect().width() * 0.65).max(320.0)
}

/// Compute a guaranteed-visible centered initial position for floating windows.
pub fn centered_window_pos(ctx: &egui::Context, default_w: f32, default_h: f32) -> Pos2 {
    let sc = ctx.content_rect();
    let sz = adaptive_window_size(ctx, default_w, default_h, 240.0, 180.0);
    Pos2::new(
        (sc.center().x - sz.x * 0.5).clamp(sc.min.x + 12.0, (sc.max.x - 160.0).max(sc.min.x + 12.0)),
        (sc.center().y - sz.y * 0.5).clamp(sc.min.y + 64.0, (sc.max.y - 120.0).max(sc.min.y + 64.0)),
    )
}

/// Interactive horizontal splitter bar (drag up/down) with resize cursor and grip indicator.
pub fn draggable_hsplitter(
    ui: &mut egui::Ui,
    id_salt: &str,
    height_px: &mut f32,
    min_h: f32,
    max_h: f32,
    dark: bool,
) -> bool {
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        let avail_w = ui.available_width().max(48.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(avail_w, 9.0), Sense::click_and_drag());
        let hovered = resp.hovered() || resp.dragged();
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        let line_col = if resp.dragged() {
            Color32::from_rgb(56, 189, 248)
        } else if hovered {
            if dark {
                Color32::from_rgb(110, 155, 220)
            } else {
                Color32::from_rgb(37, 99, 235)
            }
        } else if dark {
            Color32::from_rgba_unmultiplied(120, 134, 158, 95)
        } else {
            Color32::from_rgba_unmultiplied(135, 148, 172, 125)
        };
        let y = rect.center().y;
        let p = ui.painter();
        p.line_segment(
            [Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(1.0, line_col),
        );
        let pill = egui::Rect::from_center_size(rect.center(), Vec2::new(44.0, 4.0));
        p.rect_filled(pill, CornerRadius::same(2), line_col);

        if resp.dragged() {
            let max_clamped = max_h.max(min_h);
            *height_px = (*height_px + resp.drag_delta().y).clamp(min_h, max_clamped);
            changed = true;
        }
    });
    changed
}

/// Interactive vertical splitter bar (drag left/right) with resize cursor and grip indicator.
pub fn draggable_vsplitter(
    ui: &mut egui::Ui,
    id_salt: &str,
    left_width_px: &mut f32,
    min_w: f32,
    max_w: f32,
    dark: bool,
) -> bool {
    let mut changed = false;
    ui.push_id(id_salt, |ui| {
        let avail_h = ui.available_height().max(48.0);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(9.0, avail_h), Sense::click_and_drag());
        let hovered = resp.hovered() || resp.dragged();
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        let line_col = if resp.dragged() {
            Color32::from_rgb(56, 189, 248)
        } else if hovered {
            if dark {
                Color32::from_rgb(110, 155, 220)
            } else {
                Color32::from_rgb(37, 99, 235)
            }
        } else if dark {
            Color32::from_rgba_unmultiplied(120, 134, 158, 95)
        } else {
            Color32::from_rgba_unmultiplied(135, 148, 172, 125)
        };
        let x = rect.center().x;
        let p = ui.painter();
        p.line_segment(
            [Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())],
            Stroke::new(1.0, line_col),
        );
        let pill = egui::Rect::from_center_size(rect.center(), Vec2::new(4.0, 40.0));
        p.rect_filled(pill, CornerRadius::same(2), line_col);

        if resp.dragged() {
            let max_clamped = max_w.max(min_w);
            *left_width_px = (*left_width_px + resp.drag_delta().x).clamp(min_w, max_clamped);
            changed = true;
        }
    });
    changed
}
