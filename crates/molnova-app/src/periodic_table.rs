//! 完整 118 号元素周期表（Google Material 现代卡片风）+ 专业级 HSV/RGB/Hex 色图拾色器
//!
//! - 完整覆盖 Z = 1 (H 氢) ..= 118 (Og 鿫)，严格 18 族 × 7 周期 + 镧系 (57–71) / 锕系 (89–103) 标准排布
//! - 10 大化学家族分类配色与筛选高亮，实时标记当前已加载分子中包含的元素及原子数量
//! - 内置专业级自定义拾色器：48 基础色块 + 16 用户常用色 + 2D Hue-Saturation 实时色图 + 亮度条 + Hue/Sat/Val + R/G/B + #HTML 十六进制输入

use egui::{Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::Molecule;
use molnova_render::colors::{ColorPalette, CustomColorOverrides};

/// 化学元素家族分类（Google Periodic Table 风格分区配色）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementFamily {
    AlkaliMetal,
    AlkalineEarth,
    TransitionMetal,
    PostTransition,
    Metalloid,
    ReactiveNonmetal,
    Halogen,
    NobleGas,
    Lanthanide,
    Actinide,
}

impl ElementFamily {
    pub const ALL: [Self; 10] = [
        Self::AlkaliMetal,
        Self::AlkalineEarth,
        Self::TransitionMetal,
        Self::PostTransition,
        Self::Metalloid,
        Self::ReactiveNonmetal,
        Self::Halogen,
        Self::NobleGas,
        Self::Lanthanide,
        Self::Actinide,
    ];

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::AlkaliMetal, true) => "碱金属",
            (Self::AlkaliMetal, false) => "Alkali",
            (Self::AlkalineEarth, true) => "碱土金属",
            (Self::AlkalineEarth, false) => "Alkaline Earth",
            (Self::TransitionMetal, true) => "过渡金属",
            (Self::TransitionMetal, false) => "Transition",
            (Self::PostTransition, true) => "后过渡金属",
            (Self::PostTransition, false) => "Post-Trans.",
            (Self::Metalloid, true) => "类金属",
            (Self::Metalloid, false) => "Metalloid",
            (Self::ReactiveNonmetal, true) => "活性非金属",
            (Self::ReactiveNonmetal, false) => "Nonmetal",
            (Self::Halogen, true) => "卤素",
            (Self::Halogen, false) => "Halogen",
            (Self::NobleGas, true) => "稀有气体",
            (Self::NobleGas, false) => "Noble Gas",
            (Self::Lanthanide, true) => "镧系",
            (Self::Lanthanide, false) => "Lanthanide",
            (Self::Actinide, true) => "锕系",
            (Self::Actinide, false) => "Actinide",
        }
    }

    /// Google Material 风格柔和且高区分度的家族主题色
    pub const fn accent_color(self) -> Color32 {
        match self {
            Self::AlkaliMetal => Color32::from_rgb(239, 83, 80),     // Material Red 400
            Self::AlkalineEarth => Color32::from_rgb(255, 167, 38),  // Material Orange 400
            Self::TransitionMetal => Color32::from_rgb(66, 165, 245),// Material Blue 400
            Self::PostTransition => Color32::from_rgb(38, 198, 218), // Material Cyan 400
            Self::Metalloid => Color32::from_rgb(38, 166, 154),      // Material Teal 400
            Self::ReactiveNonmetal => Color32::from_rgb(102, 187, 106), // Material Green 400
            Self::Halogen => Color32::from_rgb(171, 71, 188),        // Material Purple 400
            Self::NobleGas => Color32::from_rgb(126, 87, 194),       // Material Deep Purple 400
            Self::Lanthanide => Color32::from_rgb(236, 64, 122),     // Material Pink 400
            Self::Actinide => Color32::from_rgb(255, 112, 67),       // Material Deep Orange 400
        }
    }
}

/// 1..=118 号元素完整中文名称（索引 0 占位）
const ZH_NAMES: [&str; 119] = [
    "未知",
    "氢", "氦", "锂", "铍", "硼", "碳", "氮", "氧", "氟", "氖",
    "钠", "镁", "铝", "硅", "磷", "硫", "氯", "氩", "钾", "钙",
    "钪", "钛", "钒", "铬", "锰", "铁", "钴", "镍", "铜", "锌",
    "镓", "锗", "砷", "硒", "溴", "氪", "铷", "锶", "钇", "锆",
    "铌", "钼", "锝", "钌", "铑", "钯", "银", "镉", "铟", "锡",
    "锑", "碲", "碘", "氙", "铯", "钡", "镧", "铈", "镨", "钕",
    "钷", "钐", "铕", "钆", "铽", "镝", "钬", "铒", "铥", "镱",
    "镥", "铪", "钽", "钨", "铼", "锇", "铱", "铂", "金", "汞",
    "铊", "铅", "铋", "钋", "砹", "氡", "钫", "镭", "锕", "钍",
    "镤", "铀", "镎", "钚", "镅", "锔", "锫", "锎", "锿", "镄",
    "钔", "锘", "铹", "𬬻", "𬭊", "𬭳", "𬭛", "𬭶", "鿏", "𫟼",
    "𬬭", "鿔", "鿭", "𫓧", "镆", "𫟷", "鿬", "鿫",
];

/// 获取元素 Z 的化学家族
pub fn element_family(z: u8) -> ElementFamily {
    match z {
        3 | 11 | 19 | 37 | 55 | 87 => ElementFamily::AlkaliMetal,
        4 | 12 | 20 | 38 | 56 | 88 => ElementFamily::AlkalineEarth,
        57..=71 => ElementFamily::Lanthanide,
        89..=103 => ElementFamily::Actinide,
        21..=30 | 39..=48 | 72..=80 | 104..=112 => ElementFamily::TransitionMetal,
        13 | 31 | 49 | 50 | 81..=84 | 113..=116 => ElementFamily::PostTransition,
        5 | 14 | 32 | 33 | 51 | 52 => ElementFamily::Metalloid,
        9 | 17 | 35 | 53 | 85 | 117 => ElementFamily::Halogen,
        2 | 10 | 18 | 36 | 54 | 86 | 118 => ElementFamily::NobleGas,
        _ => ElementFamily::ReactiveNonmetal,
    }
}

/// 获取元素 Z 在周期表网格中的 `(row, col)`（0-based：主表 0..7 行 × 0..18 列，镧系第 8 行，锕系第 9 行）
pub fn element_grid_pos(z: u8) -> (usize, usize) {
    match z {
        1 => (0, 0),
        2 => (0, 17),
        3..=4 => (1, (z - 3) as usize),
        5..=10 => (1, (z - 5 + 12) as usize),
        11..=12 => (2, (z - 11) as usize),
        13..=18 => (2, (z - 13 + 12) as usize),
        19..=36 => (3, (z - 19) as usize),
        37..=54 => (4, (z - 37) as usize),
        55..=56 => (5, (z - 55) as usize),
        57..=71 => (8, (z - 57 + 2) as usize), // 镧系
        72..=86 => (5, (z - 72 + 3) as usize),
        87..=88 => (6, (z - 87) as usize),
        89..=103 => (9, (z - 89 + 2) as usize), // 锕系
        104..=118 => (6, (z - 104 + 3) as usize),
        _ => (0, 0),
    }
}

/// 获取元素 Z 当前的默认渲染 sRGB 颜色（与 Studio CPK 一致）
pub fn default_element_srgb(z: u8) -> [u8; 3] {
    match z {
        1 => [240, 244, 248],
        6 => [92, 102, 118],
        7 => [68, 122, 242],
        8 => [235, 68, 68],
        9 => [72, 214, 232],
        15 => [245, 142, 42],
        16 => [242, 200, 56],
        17 => [52, 198, 114],
        35 => [185, 68, 52],
        53 => [156, 78, 218],
        _ => {
            let e = ELEMENTS.get(z as usize).unwrap_or(&ELEMENTS[0]);
            [
                (e.color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
                (e.color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
                (e.color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
            ]
        }
    }
}

/// 48 种专业预设基础色板（与标准桌面拾色器对齐）
const BASIC_COLORS_48: [[u8; 3]; 48] = [
    [13, 17, 26], [153, 27, 27], [22, 101, 52], [146, 64, 14], [22, 163, 74], [132, 204, 22], [34, 197, 94], [163, 230, 53],
    [30, 58, 138], [157, 23, 77], [14, 116, 144], [131, 24, 67], [15, 118, 110], [100, 116, 139], [16, 185, 129], [134, 239, 172],
    [29, 78, 216], [147, 51, 234], [37, 99, 235], [168, 85, 247], [14, 165, 233], [147, 197, 253], [6, 182, 212], [165, 243, 252],
    [127, 29, 29], [239, 68, 68], [113, 63, 18], [249, 115, 22], [101, 163, 13], [245, 158, 11], [234, 179, 8], [250, 204, 21],
    [88, 28, 135], [236, 72, 153], [71, 85, 105], [244, 63, 94], [52, 211, 153], [251, 146, 60], [74, 222, 128], [254, 240, 138],
    [124, 58, 237], [217, 70, 239], [99, 102, 241], [232, 121, 249], [56, 189, 248], [249, 168, 212], [103, 232, 249], [255, 255, 255],
];

/// RGB <-> HSV 数学转换（h: 0..360, s: 0..1, v: 0..1）
pub fn rgb_to_hsv(rgb: [u8; 3]) -> (f32, f32, f32) {
    let r = rgb[0] as f32 / 255.0;
    let g = rgb[1] as f32 / 255.0;
    let b = rgb[2] as f32 / 255.0;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d < 1e-6 {
        0.0
    } else if (max - r).abs() < 1e-6 {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if (max - g).abs() < 1e-6 {
        60.0 * (((b - r) / d) + 2.0)
    } else {
        60.0 * (((r - g) / d) + 4.0)
    };
    let s = if max < 1e-6 { 0.0 } else { d / max };
    (h, s, max)
}

pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [u8; 3] {
    let h = h.rem_euclid(360.0);
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let c = v * s;
    let x = c * (1.0 - ((h / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = v - c;
    let (r1, g1, b1) = match h as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    [
        ((r1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((g1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((b1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

/// 专业自定义拾色器持久状态（含 16 槽常用色与 HTML Hex 编辑缓冲）
#[derive(Debug, Clone)]
pub struct ProColorPickerState {
    pub selected_z: u8,
    pub filter_family: Option<ElementFamily>,
    pub only_present_highlight: bool,
    pub custom_swatches: [[u8; 3]; 16],
    pub next_swatch_slot: usize,
    pub hex_input: String,
    pub last_hex_rgb: [u8; 3],
    pub target_mode: ColorPickerTarget,
    /// 可拖拽调节的周期表网格区高度 (px)
    pub table_height: f32,
    /// 可拖拽调节的底部左侧信息栏宽度 (px)
    pub info_col_width: f32,
    /// 元素卡片缩放比例 (0.78..=1.25)
    pub tile_scale: f32,
    /// 是否折叠上半部周期表以专注拾色器
    pub collapse_table: bool,
    /// 触发一次窗口居中复位
    pub reset_window_pos: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorPickerTarget {
    #[default]
    Element,
    CanvasBackground,
    UnitCellBox,
    SelectionHighlight,
}

impl Default for ProColorPickerState {
    fn default() -> Self {
        Self {
            selected_z: 6, // 默认选中碳 (C)
            filter_family: None,
            only_present_highlight: false,
            custom_swatches: [[255, 255, 255]; 16],
            next_swatch_slot: 0,
            hex_input: "#5C6676".to_string(),
            last_hex_rgb: [92, 102, 118],
            target_mode: ColorPickerTarget::Element,
            table_height: 390.0,
            info_col_width: 245.0,
            tile_scale: 0.94,
            collapse_table: false,
            reset_window_pos: false,
        }
    }
}

/// 渲染专业级 2D 色图 + 亮度条 + 48 基础色 + 16 常用色 + HSV/RGB/#HTML 拾色器
/// 返回 `true` 表示 `rgb` 已变更
pub fn pro_color_picker_ui(
    ui: &mut egui::Ui,
    rgb: &mut [u8; 3],
    state: &mut ProColorPickerState,
    zh: bool,
) -> bool {
    let mut changed = false;
    let (mut h, mut s, mut v) = rgb_to_hsv(*rgb);

    if state.last_hex_rgb != *rgb {
        state.hex_input = format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]);
        state.last_hex_rgb = *rgb;
    }

    ui.horizontal(|ui| {
        // 左侧：48 基础色块 + 16 自定义常用色
        ui.vertical(|ui| {
            ui.label(RichText::new(if zh { "基础色板" } else { "Basic Colors" }).small().strong());
            ui.add_space(2.0);
            for row in 0..6 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(3.0);
                    for col in 0..8 {
                        let c = BASIC_COLORS_48[row * 8 + col];
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(20.0, 16.0), Sense::click());
                        let is_sel = *rgb == c;
                        ui.painter().rect(
                            rect,
                            CornerRadius::same(2),
                            Color32::from_rgb(c[0], c[1], c[2]),
                            Stroke::new(
                                if is_sel { 2.0 } else { 1.0 },
                                if is_sel { Color32::WHITE } else { Color32::from_rgb(70, 82, 104) },
                            ),
                            egui::StrokeKind::Inside,
                        );
                        if resp.clicked() {
                            *rgb = c;
                            changed = true;
                        }
                    }
                });
            }

            ui.add_space(8.0);
            ui.label(RichText::new(if zh { "自定义常用色" } else { "Custom Colors" }).small().strong());
            ui.add_space(2.0);
            for row in 0..2 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(3.0);
                    for col in 0..8 {
                        let c = state.custom_swatches[row * 8 + col];
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(20.0, 16.0), Sense::click());
                        ui.painter().rect(
                            rect,
                            CornerRadius::same(2),
                            Color32::from_rgb(c[0], c[1], c[2]),
                            Stroke::new(1.0, Color32::from_rgb(70, 82, 104)),
                            egui::StrokeKind::Inside,
                        );
                        if resp.clicked() {
                            *rgb = c;
                            changed = true;
                        }
                    }
                });
            }
            ui.add_space(4.0);
            if ui
                .button(if zh { "+ 加入自定义常用色" } else { "+ Add to Custom Colors" })
                .clicked()
            {
                let slot = state.next_swatch_slot % 16;
                state.custom_swatches[slot] = *rgb;
                state.next_swatch_slot = (slot + 1) % 16;
            }
        });

        ui.add_space(10.0);

        // 右侧：2D 色相-饱和度色图 + 垂直亮度条 + HSV / RGB / HTML Hex
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                // 2D Hue x Saturation 连续色图（24x16 单元格网格高速平滑绘制）
                let map_w = 216.0_f32;
                let map_h = 156.0_f32;
                let (map_rect, map_resp) =
                    ui.allocate_exact_size(Vec2::new(map_w, map_h), Sense::click_and_drag());
                let painter = ui.painter_at(map_rect);
                let cols = 36usize;
                let rows = 20usize;
                let cw = map_w / cols as f32;
                let ch = map_h / rows as f32;
                let v_disp = v.max(0.25);
                for r in 0..rows {
                    let sat = 1.0 - (r as f32 + 0.5) / rows as f32;
                    for c in 0..cols {
                        let hue = (c as f32 + 0.5) / cols as f32 * 360.0;
                        let col = hsv_to_rgb(hue, sat, v_disp);
                        let cell = Rect::from_min_size(
                            Pos2::new(map_rect.left() + c as f32 * cw, map_rect.top() + r as f32 * ch),
                            Vec2::new(cw + 0.6, ch + 0.6),
                        );
                        painter.rect_filled(cell, 0.0, Color32::from_rgb(col[0], col[1], col[2]));
                    }
                }
                painter.rect_stroke(
                    map_rect,
                    CornerRadius::same(3),
                    Stroke::new(1.0, Color32::from_rgb(90, 108, 138)),
                    egui::StrokeKind::Inside,
                );

                if (map_resp.clicked() || map_resp.dragged())
                    && let Some(pos) = map_resp.interact_pointer_pos()
                {
                    let nx = ((pos.x - map_rect.left()) / map_w).clamp(0.0, 1.0);
                    let ny = ((pos.y - map_rect.top()) / map_h).clamp(0.0, 1.0);
                    h = nx * 359.0;
                    s = 1.0 - ny;
                    *rgb = hsv_to_rgb(h, s, v.max(0.05));
                    changed = true;
                }

                // 绘制十字瞄准星
                let cx = map_rect.left() + (h / 360.0).clamp(0.0, 1.0) * map_w;
                let cy = map_rect.top() + (1.0 - s.clamp(0.0, 1.0)) * map_h;
                painter.line_segment(
                    [Pos2::new(cx - 7.0, cy), Pos2::new(cx + 7.0, cy)],
                    Stroke::new(2.0, Color32::BLACK),
                );
                painter.line_segment(
                    [Pos2::new(cx, cy - 7.0), Pos2::new(cx, cy + 7.0)],
                    Stroke::new(2.0, Color32::BLACK),
                );
                painter.circle_stroke(Pos2::new(cx, cy), 4.0, Stroke::new(1.2, Color32::WHITE));

                ui.add_space(6.0);

                // 垂直明度 (Value) 滑条
                let bar_w = 18.0_f32;
                let (bar_rect, bar_resp) =
                    ui.allocate_exact_size(Vec2::new(bar_w, map_h), Sense::click_and_drag());
                let bp = ui.painter_at(bar_rect);
                let steps = 28usize;
                let sh = map_h / steps as f32;
                for i in 0..steps {
                    let vv = 1.0 - (i as f32 + 0.5) / steps as f32;
                    let col = hsv_to_rgb(h, s, vv);
                    let seg = Rect::from_min_size(
                        Pos2::new(bar_rect.left(), bar_rect.top() + i as f32 * sh),
                        Vec2::new(bar_w, sh + 0.6),
                    );
                    bp.rect_filled(seg, 0.0, Color32::from_rgb(col[0], col[1], col[2]));
                }
                bp.rect_stroke(
                    bar_rect,
                    CornerRadius::same(3),
                    Stroke::new(1.0, Color32::from_rgb(90, 108, 138)),
                    egui::StrokeKind::Inside,
                );
                if (bar_resp.clicked() || bar_resp.dragged())
                    && let Some(pos) = bar_resp.interact_pointer_pos()
                {
                    let ny = ((pos.y - bar_rect.top()) / map_h).clamp(0.0, 1.0);
                    v = 1.0 - ny;
                    *rgb = hsv_to_rgb(h, s, v);
                    changed = true;
                }
                let vy = bar_rect.top() + (1.0 - v.clamp(0.0, 1.0)) * map_h;
                bp.line_segment(
                    [Pos2::new(bar_rect.left() - 2.0, vy), Pos2::new(bar_rect.right() + 2.0, vy)],
                    Stroke::new(2.5, Color32::WHITE),
                );
            });

            ui.add_space(8.0);

            // 底部：实时大色块预览 + Hue/Sat/Val + Red/Green/Blue + HTML #Hex
            ui.horizontal(|ui| {
                let (prev_rect, _) = ui.allocate_exact_size(Vec2::new(48.0, 88.0), Sense::hover());
                ui.painter().rect(
                    prev_rect,
                    CornerRadius::same(5),
                    Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                    Stroke::new(1.2, Color32::from_rgb(130, 148, 178)),
                    egui::StrokeKind::Inside,
                );

                ui.vertical(|ui| {
                    let mut h_i = h.round() as i32;
                    let mut s_i = (s * 255.0).round() as i32;
                    let mut v_i = (v * 255.0).round() as i32;
                    let mut r_i = rgb[0] as i32;
                    let mut g_i = rgb[1] as i32;
                    let mut b_i = rgb[2] as i32;

                    ui.horizontal(|ui| {
                        ui.label("Hue:");
                        if ui.add(egui::DragValue::new(&mut h_i).range(0..=359)).changed() {
                            *rgb = hsv_to_rgb(h_i as f32, s, v);
                            changed = true;
                        }
                        ui.label("R:");
                        if ui.add(egui::DragValue::new(&mut r_i).range(0..=255)).changed() {
                            rgb[0] = r_i as u8;
                            changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Sat:");
                        if ui.add(egui::DragValue::new(&mut s_i).range(0..=255)).changed() {
                            *rgb = hsv_to_rgb(h, s_i as f32 / 255.0, v);
                            changed = true;
                        }
                        ui.label("G:");
                        if ui.add(egui::DragValue::new(&mut g_i).range(0..=255)).changed() {
                            rgb[1] = g_i as u8;
                            changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Val:");
                        if ui.add(egui::DragValue::new(&mut v_i).range(0..=255)).changed() {
                            *rgb = hsv_to_rgb(h, s, v_i as f32 / 255.0);
                            changed = true;
                        }
                        ui.label("B:");
                        if ui.add(egui::DragValue::new(&mut b_i).range(0..=255)).changed() {
                            rgb[2] = b_i as u8;
                            changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("HTML:");
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut state.hex_input).desired_width(82.0),
                        );
                        if resp.changed() {
                            let hex = state.hex_input.trim().trim_start_matches('#');
                            if hex.len() == 6
                                && let (Ok(r), Ok(g), Ok(b)) = (
                                    u8::from_str_radix(&hex[0..2], 16),
                                    u8::from_str_radix(&hex[2..4], 16),
                                    u8::from_str_radix(&hex[4..6], 16),
                                )
                            {
                                *rgb = [r, g, b];
                                state.last_hex_rgb = *rgb;
                                changed = true;
                            }
                        }
                    });
                });
            });
        });
    });

    changed
}

/// 渲染完整 118 号 Google 风格全元素周期表 + 专业自定义调色窗口
/// 返回 `true` 表示颜色配置已变更需要刷新 GPU
#[allow(clippy::too_many_arguments)]
pub fn render_periodic_table_window(
    ctx: &egui::Context,
    open: &mut bool,
    mol: Option<&Molecule>,
    palette: &mut ColorPalette,
    overrides: &mut CustomColorOverrides,
    use_custom_bg: &mut bool,
    custom_bg_rgb: &mut [u8; 3],
    unit_cell_rgb: &mut [u8; 3],
    picker_state: &mut ProColorPickerState,
    dark_mode: bool,
    zh: bool,
) -> bool {
    if !*open {
        return false;
    }
    let mut changed = false;

    // 统计当前分子中各元素的出现次数，在周期表上点亮标记
    let mut present_counts = [0usize; 119];
    if let Some(m) = mol {
        for &el in &m.atoms.elements {
            let z = el.0 as usize;
            if z < present_counts.len() {
                present_counts[z] += 1;
            }
        }
    }

    let mut is_open = *open;
    let default_sz = crate::theme::adaptive_window_size(ctx, 980.0, 680.0, 340.0, 260.0);
    let mut win = egui::Window::new(if zh {
        "全 118 号元素周期表 & 专业色彩定制工作室"
    } else {
        "Full 118-Element Periodic Table & Pro Color Studio"
    })
    .id(egui::Id::from(egui::ViewportId::from_hash_of(
        "pro_periodic_color_studio_win",
    )))
    .open(&mut is_open)
    .resizable(true)
    .collapsible(true)
    .constrain_to(crate::theme::unconfined_window_rect(ctx))
    .default_pos(crate::theme::centered_window_pos(ctx, default_sz.x, default_sz.y))
    .min_size(Vec2::new(340.0, 260.0))
    .default_size(default_sz);

    if picker_state.reset_window_pos {
        let sc = ctx.content_rect();
        let w = (sc.width() * 0.84).clamp(480.0, 1020.0);
        let h = (sc.height() * 0.84).clamp(380.0, 720.0);
        win = win.current_pos(Pos2::new(
            (sc.center().x - w * 0.5).max(8.0),
            (sc.center().y - h * 0.5).max(8.0),
        ));
        picker_state.reset_window_pos = false;
    }

    win.show(ctx, |ui| {
        // 顶部栏：编辑目标切换 + 缩放 + 折叠 + 窗口居中复位
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(if zh { "调色目标:" } else { "Target:" }).strong());
            for (t, cn, en) in [
                (ColorPickerTarget::Element, "全周期表元素色", "Element (1-118)"),
                (ColorPickerTarget::CanvasBackground, "3D 画布背景色", "3D Background"),
                (ColorPickerTarget::UnitCellBox, "3D 晶胞边框色", "Unit Cell Box"),
                (ColorPickerTarget::SelectionHighlight, "选中高亮色", "Selection"),
            ] {
                if ui
                    .selectable_label(picker_state.target_mode == t, if zh { cn } else { en })
                    .clicked()
                {
                    picker_state.target_mode = t;
                }
            }
            ui.separator();
            ui.checkbox(
                &mut picker_state.only_present_highlight,
                if zh { "高亮当前分子所含元素" } else { "Highlight Active Elements" },
            );
            ui.separator();
            ui.label(RichText::new(if zh { "卡片:" } else { "Scale:" }).small());
            for (lbl, sc) in [("S", 0.82f32), ("M", 0.94), ("L", 1.10)] {
                if ui
                    .selectable_label((picker_state.tile_scale - sc).abs() < 0.03, lbl)
                    .clicked()
                {
                    picker_state.tile_scale = sc;
                }
            }
            if ui
                .small_button(if picker_state.collapse_table {
                    if zh { "展开周期表" } else { "Show Table" }
                } else if zh {
                    "仅看调色盘"
                } else {
                    "Hide Table"
                })
                .clicked()
            {
                picker_state.collapse_table = !picker_state.collapse_table;
            }
            if ui
                .small_button(if zh { "居中复位" } else { "Reset Pos" })
                .on_hover_text(if zh {
                    "窗口可自由拖出画布与侧栏范围；点击可将窗口与分割线恢复默认居中位置"
                } else {
                    "Window can be dragged freely beyond sidebars; click to center/reset"
                })
                .clicked()
            {
                picker_state.reset_window_pos = true;
                picker_state.table_height = 390.0;
                picker_state.info_col_width = 245.0;
                picker_state.collapse_table = false;
            }
        });

        ui.add_space(4.0);

        // Google 周期表风格 10 大化学家族彩色图例条
        if !picker_state.collapse_table {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(picker_state.filter_family.is_none(), if zh { "全部家族" } else { "All Families" })
                    .clicked()
                {
                    picker_state.filter_family = None;
                }
                for fam in ElementFamily::ALL {
                    let active = picker_state.filter_family == Some(fam);
                    let dot = fam.accent_color();
                    let txt = RichText::new(format!("● {}", fam.label(zh))).small().color(if active {
                        Color32::WHITE
                    } else {
                        dot
                    });
                    if ui.selectable_label(active, txt).clicked() {
                        picker_state.filter_family = if active { None } else { Some(fam) };
                    }
                }
            });

            ui.separator();

            // 主体上方：完整 18 列 × 10 行元素周期表卡片网格（双向可滚动 + 高度由可拖拽分割线控制）
            let max_top_h = (ui.available_height() - 120.0).max(120.0);
            let grid_pane_h = picker_state.table_height.clamp(110.0, max_top_h);
            egui::ScrollArea::both()
                .id_salt("periodic_table_grid_scroll")
                .max_height(grid_pane_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let k = picker_state.tile_scale.clamp(0.75, 1.30);
                    let tile_w = (54.0 * k).round();
                    let tile_h = (46.0 * k).round();
                    let gap = 3.0_f32;
                    let total_w = 18.0 * (tile_w + gap);
                    let total_h = 10.0 * (tile_h + gap) + 10.0;
                    let (grid_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, total_h), Sense::hover());

                    for z in 1u8..=118u8 {
                        let (row, col) = element_grid_pos(z);
                        let extra_y = if row >= 8 { 10.0 } else { 0.0 };
                        let x = grid_rect.left() + col as f32 * (tile_w + gap);
                        let y = grid_rect.top() + row as f32 * (tile_h + gap) + extra_y;
                        let tile_rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(tile_w, tile_h));

                        let fam = element_family(z);
                        let fam_col = fam.accent_color();
                        let count = present_counts[z as usize];
                        let dimmed = picker_state.filter_family.is_some_and(|f| f != fam)
                            || (picker_state.only_present_highlight && count == 0);
                        let selected =
                            picker_state.target_mode == ColorPickerTarget::Element && picker_state.selected_z == z;

                        let cur_rgb = overrides
                            .element_rgb
                            .get(&z)
                            .copied()
                            .unwrap_or_else(|| default_element_srgb(z));
                        let cur_col = Color32::from_rgb(cur_rgb[0], cur_rgb[1], cur_rgb[2]);
                        let is_overridden = overrides.element_rgb.contains_key(&z);

                        let bg = if dimmed {
                            if dark_mode {
                                Color32::from_rgba_unmultiplied(18, 22, 30, 110)
                            } else {
                                Color32::from_rgba_unmultiplied(235, 238, 244, 130)
                            }
                        } else if dark_mode {
                            Color32::from_rgb(
                                (20 + (fam_col.r() as u16) / 10) as u8,
                                (24 + (fam_col.g() as u16) / 10) as u8,
                                (34 + (fam_col.b() as u16) / 10) as u8,
                            )
                        } else {
                            Color32::from_rgb(
                                (236 + (fam_col.r() as u16) / 14).min(255) as u8,
                                (238 + (fam_col.g() as u16) / 14).min(255) as u8,
                                (244 + (fam_col.b() as u16) / 14).min(255) as u8,
                            )
                        };

                        let stroke = if selected {
                            Stroke::new(2.2, if dark_mode { Color32::WHITE } else { fam_col })
                        } else if count > 0 {
                            Stroke::new(1.5, fam_col)
                        } else {
                            Stroke::new(
                                1.0,
                                Color32::from_rgba_unmultiplied(
                                    fam_col.r(),
                                    fam_col.g(),
                                    fam_col.b(),
                                    if dimmed { 45 } else { 140 },
                                ),
                            )
                        };

                        let resp = ui.interact(tile_rect, ui.scope_id().with(("pt_el", z)), Sense::click());
                        let painter = ui.painter();
                        painter.rect(tile_rect, CornerRadius::same(5), bg, stroke, egui::StrokeKind::Inside);

                        let bar = Rect::from_min_size(tile_rect.min, Vec2::new(tile_w, 3.0));
                        painter.rect_filled(
                            bar,
                            CornerRadius { nw: 5, ne: 5, sw: 0, se: 0 },
                            Color32::from_rgba_unmultiplied(fam_col.r(), fam_col.g(), fam_col.b(), if dimmed { 60 } else { 230 }),
                        );

                        let text_alpha = if dimmed { 70 } else { 255 };
                        let primary_txt = if dark_mode {
                            Color32::from_rgba_unmultiplied(238, 244, 252, text_alpha)
                        } else {
                            Color32::from_rgba_unmultiplied(20, 28, 42, text_alpha)
                        };
                        let sub_txt = if dark_mode {
                            Color32::from_rgba_unmultiplied(156, 172, 198, text_alpha)
                        } else {
                            Color32::from_rgba_unmultiplied(84, 98, 122, text_alpha)
                        };

                        painter.text(
                            Pos2::new(tile_rect.left() + 4.0, tile_rect.top() + 5.0),
                            egui::Align2::LEFT_TOP,
                            format!("{z}"),
                            FontId::new(9.5 * k, FontFamily::Proportional),
                            sub_txt,
                        );

                        let dot_center = Pos2::new(tile_rect.right() - 8.5 * k, tile_rect.top() + 10.5 * k);
                        painter.circle(
                            dot_center,
                            4.3 * k,
                            cur_col,
                            Stroke::new(
                                if is_overridden { 1.4 } else { 0.7 },
                                if is_overridden { Color32::WHITE } else { Color32::from_rgb(40, 48, 64) },
                            ),
                        );

                        let el = &ELEMENTS[z as usize];
                        painter.text(
                            Pos2::new(tile_rect.center().x, tile_rect.center().y - 1.0),
                            egui::Align2::CENTER_CENTER,
                            el.symbol,
                            FontId::new(15.0 * k, FontFamily::Proportional),
                            primary_txt,
                        );

                        let bottom_lbl = if count > 0 {
                            format!("{}·{}", ZH_NAMES[z as usize], count)
                        } else if zh {
                            ZH_NAMES[z as usize].to_string()
                        } else {
                            el.name.chars().take(6).collect()
                        };
                        painter.text(
                            Pos2::new(tile_rect.center().x, tile_rect.bottom() - 3.0),
                            egui::Align2::CENTER_BOTTOM,
                            bottom_lbl,
                            FontId::new(9.2 * k, FontFamily::Proportional),
                            if count > 0 { fam_col } else { sub_txt },
                        );

                        if resp
                            .on_hover_text(format!(
                                "{z} {} ({} / {})\nVdW: {:.2} Å | Cov: {:.2} Å\nRGB: #{:02X}{:02X}{:02X}{}",
                                el.symbol,
                                ZH_NAMES[z as usize],
                                el.name,
                                el.vdw_radius,
                                el.covalent_radius,
                                cur_rgb[0],
                                cur_rgb[1],
                                cur_rgb[2],
                                if count > 0 { format!("\n当前分子含 {count} 个原子") } else { String::new() }
                            ))
                            .clicked()
                        {
                            picker_state.target_mode = ColorPickerTarget::Element;
                            picker_state.selected_z = z;
                        }
                    }

                    let p = ui.painter();
                    let lbl_col = Color32::from_rgb(140, 156, 182);
                    p.text(
                        Pos2::new(grid_rect.left() + 4.0, grid_rect.top() + 8.0 * (tile_h + gap) + 28.0 * k),
                        egui::Align2::LEFT_CENTER,
                        if zh { "57-71 镧系" } else { "57-71 La-Lu" },
                        FontId::new(11.0 * k, FontFamily::Proportional),
                        lbl_col,
                    );
                    p.text(
                        Pos2::new(grid_rect.left() + 4.0, grid_rect.top() + 9.0 * (tile_h + gap) + 28.0 * k),
                        egui::Align2::LEFT_CENTER,
                        if zh { "89-103 锕系" } else { "89-103 Ac-Lr" },
                        FontId::new(11.0 * k, FontFamily::Proportional),
                        lbl_col,
                    );
                });

            // 中间可自由拖拽调节上下比例的水平分割线！
            crate::theme::draggable_hsplitter(
                ui,
                "pt_horiz_split",
                &mut picker_state.table_height,
                110.0,
                720.0,
                dark_mode,
            );
        }

        // 下方整区支持垂直+水平滚动，左右两栏中间带可拖拽垂直分割线！
        egui::ScrollArea::both()
            .id_salt("pt_bottom_studio_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let total_avail_w = ui.available_width().max(320.0);
                let left_w = picker_state.info_col_width.clamp(140.0, (total_avail_w - 180.0).max(160.0));
                let right_w = (total_avail_w - left_w - 18.0).max(200.0);
                let row_h = ui.available_height().max(230.0);

                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, row_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("pt_info_left_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| match picker_state.target_mode {
                                    ColorPickerTarget::Element => {
                                        let z = picker_state.selected_z.clamp(1, 118);
                                        let el = &ELEMENTS[z as usize];
                                        let fam = element_family(z);
                                        ui.label(
                                            RichText::new(format!(
                                                "{} · {} ({})",
                                                el.symbol, ZH_NAMES[z as usize], el.name
                                            ))
                                            .strong()
                                            .size(16.0)
                                            .color(fam.accent_color()),
                                        );
                                        ui.label(format!("Z = {z}  |  {}", fam.label(zh)));
                                        ui.label(format!(
                                            "VdW: {:.2} Å  |  Cov: {:.2} Å",
                                            el.vdw_radius, el.covalent_radius
                                        ));
                                        if present_counts[z as usize] > 0 {
                                            ui.colored_label(
                                                Color32::from_rgb(56, 189, 248),
                                                format!(
                                                    "当前分子包含 {} 个 {} 原子",
                                                    present_counts[z as usize], el.symbol
                                                ),
                                            );
                                        }
                                        ui.add_space(8.0);
                                        if ui
                                            .button(if zh {
                                                "重置当前元素为默认色"
                                            } else {
                                                "Reset Element Color"
                                            })
                                            .clicked()
                                        {
                                            overrides.element_rgb.remove(&z);
                                            changed = true;
                                        }
                                        if ui
                                            .button(if zh {
                                                "重置全部 118 号元素"
                                            } else {
                                                "Reset All 118 Elements"
                                            })
                                            .clicked()
                                        {
                                            overrides.element_rgb.clear();
                                            changed = true;
                                        }
                                        ui.add_space(6.0);
                                        ui.label(
                                            RichText::new(if zh {
                                                "注：修改元素色自动切至 CPK 模式生效"
                                            } else {
                                                "Custom element colors apply in CPK palettes"
                                            })
                                            .small()
                                            .weak(),
                                        );
                                    }
                                    ColorPickerTarget::CanvasBackground => {
                                        ui.label(
                                            RichText::new(if zh {
                                                "3D 视口背景颜色"
                                            } else {
                                                "3D Canvas Background"
                                            })
                                            .strong()
                                            .size(15.0),
                                        );
                                        ui.label(if zh {
                                            "实时修改 3D 画布背景色，适合论文白底、封面深空蓝或任意自定义色。"
                                        } else {
                                            "Pick any exact RGB backdrop for the 3D scene."
                                        });
                                    }
                                    ColorPickerTarget::UnitCellBox => {
                                        ui.label(
                                            RichText::new(if zh {
                                                "3D 晶胞边框颜色"
                                            } else {
                                                "3D Unit Cell Box Color"
                                            })
                                            .strong()
                                            .size(15.0),
                                        );
                                    }
                                    ColorPickerTarget::SelectionHighlight => {
                                        ui.label(
                                            RichText::new(if zh {
                                                "选中原子高亮颜色"
                                            } else {
                                                "Selection Highlight Color"
                                            })
                                            .strong()
                                            .size(15.0),
                                        );
                                    }
                                });
                        },
                    );

                    // 左右信息栏与拾色器之间的可拖拽垂直分割线！
                    crate::theme::draggable_vsplitter(
                        ui,
                        "pt_vert_split",
                        &mut picker_state.info_col_width,
                        140.0,
                        (total_avail_w - 200.0).max(160.0),
                        dark_mode,
                    );

                    ui.allocate_ui_with_layout(
                        Vec2::new(right_w, row_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::both()
                                .id_salt("pt_picker_right_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| match picker_state.target_mode {
                                    ColorPickerTarget::Element => {
                                        let z = picker_state.selected_z.clamp(1, 118);
                                        let mut rgb = overrides
                                            .element_rgb
                                            .get(&z)
                                            .copied()
                                            .unwrap_or_else(|| default_element_srgb(z));
                                        if pro_color_picker_ui(ui, &mut rgb, picker_state, zh) {
                                            overrides.element_rgb.insert(z, rgb);
                                            if !matches!(
                                                *palette,
                                                ColorPalette::StudioCpk
                                                    | ColorPalette::ClassicJmol
                                                    | ColorPalette::PastelGoodsell
                                                    | ColorPalette::PymolTeal
                                            ) {
                                                *palette = ColorPalette::StudioCpk;
                                            }
                                            changed = true;
                                        }
                                    }
                                    ColorPickerTarget::CanvasBackground => {
                                        if pro_color_picker_ui(ui, custom_bg_rgb, picker_state, zh)
                                        {
                                            *use_custom_bg = true;
                                            changed = true;
                                        }
                                    }
                                    ColorPickerTarget::UnitCellBox => {
                                        if pro_color_picker_ui(ui, unit_cell_rgb, picker_state, zh)
                                        {
                                            changed = true;
                                        }
                                    }
                                    ColorPickerTarget::SelectionHighlight => {
                                        if pro_color_picker_ui(
                                            ui,
                                            &mut overrides.selection_rgb,
                                            picker_state,
                                            zh,
                                        ) {
                                            changed = true;
                                        }
                                    }
                                });
                        },
                    );
                });
            });
    });

    *open = is_open;
    changed
}
