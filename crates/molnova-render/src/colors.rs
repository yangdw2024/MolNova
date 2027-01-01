//! Colors & Representation Style Policy — 统一着色方案与原子样式映射
//!
//! 满足 P2-10 规范契约：
//! - `ColorScheme::{Element, Residue, Chain}`
//! - `Representation::{BallStick, Vdw, Line, Points}`
//! - 共享渲染侧只读样式表 `AtomStyleMap`，绝不复写 `molnova_core::Molecule` 原始元素数据
//! - 缺失 chain/residue 索引或未知名称时使用确定性 fallback 调色板
//! - 所有表示法严格保持一致的选中（selected）与隐藏（hidden）语义
//! - 超大体系切换自动应用性能 LOD 策略并返回 UI 聚合提示标记

use crate::gpu_types::GpuAtom;
use crate::renderer::RepresentationMode;
use molnova_core::atom::AtomId;
use molnova_core::element::{ELEMENTS, UNKNOWN};
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;

/// 顶级出版级扩展配色方案（12 种科学调色板，支持用户自定义元素色覆盖与纯色覆盖）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ColorPalette {
    /// 现代科研工作室 CPK（深炭灰碳 + 高对比杂原子）
    #[default]
    StudioCpk,
    /// 经典 Jmol 元素标准配色
    ClassicJmol,
    /// 马卡龙论文柔和配色（Goodsell / Nature 期刊白底极佳）
    PastelGoodsell,
    /// PyMOL 标志性青绿碳配色
    PymolTeal,
    /// VESTA 经典晶体明快配色（对标 VESTA elements.ini，白底论文极佳）
    VestaClassic,
    /// 按链 ID 配色（色盲友好 12 色）
    Chain,
    /// 按残基名称配色
    Residue,
    /// 序列彩虹渐变（Turbo/Spectral N→C）
    Rainbow,
    /// 空间 Z 高度热图（Viridis 科学渐变）
    SpatialViridis,
    /// 空间 Z 高度火焰热图（Plasma 高对比渐变）
    SpatialPlasma,
    /// 径向核心距离渐变（由中心向外渐变，极适合展示纳米团簇/核壳）
    RadialDepth,
    /// OSC 给体/受体高对比双色（珊瑚橙 Donor vs 电光青 Acceptor）
    OscDonorAcceptor,
    /// 典雅冰蓝银单色
    Monochrome,
}

impl ColorPalette {
    pub const ALL: [Self; 13] = [
        Self::StudioCpk,
        Self::ClassicJmol,
        Self::PastelGoodsell,
        Self::PymolTeal,
        Self::VestaClassic,
        Self::Chain,
        Self::Residue,
        Self::Rainbow,
        Self::SpatialViridis,
        Self::SpatialPlasma,
        Self::RadialDepth,
        Self::OscDonorAcceptor,
        Self::Monochrome,
    ];

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::StudioCpk, true) => "现代 CPK",
            (Self::StudioCpk, false) => "Studio CPK",
            (Self::ClassicJmol, true) => "经典 Jmol",
            (Self::ClassicJmol, false) => "Classic Jmol",
            (Self::PastelGoodsell, true) => "马卡龙论文",
            (Self::PastelGoodsell, false) => "Pastel Goodsell",
            (Self::PymolTeal, true) => "PyMOL 青绿碳",
            (Self::PymolTeal, false) => "PyMOL Teal-C",
            (Self::VestaClassic, true) => "VESTA 经典",
            (Self::VestaClassic, false) => "VESTA Classic",
            (Self::Chain, true) => "按链配色",
            (Self::Chain, false) => "By Chain",
            (Self::Residue, true) => "按残基配色",
            (Self::Residue, false) => "By Residue",
            (Self::Rainbow, true) => "序列彩虹 N→C",
            (Self::Rainbow, false) => "Rainbow N→C",
            (Self::SpatialViridis, true) => "空间 Viridis",
            (Self::SpatialViridis, false) => "Spatial Viridis",
            (Self::SpatialPlasma, true) => "火焰 Plasma",
            (Self::SpatialPlasma, false) => "Spatial Plasma",
            (Self::RadialDepth, true) => "径向核壳渐变",
            (Self::RadialDepth, false) => "Radial Depth",
            (Self::OscDonorAcceptor, true) => "OSC 给受体双色",
            (Self::OscDonorAcceptor, false) => "OSC Donor/Acceptor",
            (Self::Monochrome, true) => "典雅单色",
            (Self::Monochrome, false) => "Monochrome",
        }
    }
}

/// 用户自定义逐元素颜色与选中高亮覆盖表
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CustomColorOverrides {
    /// 原子序数 Z -> sRGB [r, g, b]
    pub element_rgb: std::collections::BTreeMap<u8, [u8; 3]>,
    /// 选中原子高亮颜色 sRGB [r, g, b]
    pub selection_rgb: [u8; 3],
}

impl Default for CustomColorOverrides {
    fn default() -> Self {
        Self {
            element_rgb: std::collections::BTreeMap::new(),
            selection_rgb: [255, 217, 38],
        }
    }
}

/// sRGB (0..255) 精确转换至 GPU 线性 RGBA
pub fn srgb_to_linear_rgb(r: u8, g: u8, b: u8) -> [f32; 4] {
    let f = |c: u8| {
        let s = c as f32 / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    [f(r), f(g), f(b), 1.0]
}

fn sample_plasma(t: f32) -> [f32; 4] {
    const STOPS: [[u8; 3]; 6] = [
        [13, 8, 135],
        [106, 0, 168],
        [177, 42, 144],
        [225, 100, 98],
        [252, 166, 54],
        [240, 249, 33],
    ];
    let x = t.clamp(0.0, 1.0) * (STOPS.len() - 1) as f32;
    let i = (x.floor() as usize).min(STOPS.len() - 2);
    let f = x - i as f32;
    let a = STOPS[i];
    let b = STOPS[i + 1];
    srgb_to_linear_rgb(
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * f) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * f) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * f) as u8,
    )
}

fn studio_cpk_color(z: u8) -> [f32; 4] {
    match z {
        1 => srgb_to_linear_rgb(240, 244, 248),  // H 柔白
        6 => srgb_to_linear_rgb(92, 102, 118),   // C 现代炭灰
        7 => srgb_to_linear_rgb(68, 122, 242),   // N 钴蓝
        8 => srgb_to_linear_rgb(235, 68, 68),    // O 珊瑚红
        9 => srgb_to_linear_rgb(72, 214, 232),   // F 冰青
        15 => srgb_to_linear_rgb(245, 142, 42),  // P 暖橙
        16 => srgb_to_linear_rgb(242, 200, 56),  // S 金黄
        17 => srgb_to_linear_rgb(52, 198, 114),  // Cl 翠绿
        35 => srgb_to_linear_rgb(185, 68, 52),   // Br 棕红
        53 => srgb_to_linear_rgb(156, 78, 218),  // I 紫晶
        _ => element_color_and_vdw_radius(z).0,
    }
}

fn pastel_goodsell_color(z: u8) -> [f32; 4] {
    match z {
        1 => srgb_to_linear_rgb(245, 247, 250),  // H
        6 => srgb_to_linear_rgb(168, 180, 196),  // C 柔和蓝灰
        7 => srgb_to_linear_rgb(122, 168, 245),  // N 天蓝
        8 => srgb_to_linear_rgb(245, 126, 126),  // O 珊瑚粉红
        9 => srgb_to_linear_rgb(126, 224, 208),  // F 薄荷青
        15 => srgb_to_linear_rgb(248, 178, 112), // P 杏橙
        16 => srgb_to_linear_rgb(245, 222, 124), // S 鹅黄
        17 => srgb_to_linear_rgb(128, 216, 152), // Cl 浅翠绿
        _ => srgb_to_linear_rgb(196, 160, 232),
    }
}

fn pymol_teal_color(z: u8) -> [f32; 4] {
    match z {
        6 => srgb_to_linear_rgb(46, 204, 154),   // C PyMOL 标志青绿
        _ => studio_cpk_color(z),
    }
}

fn sample_viridis(t: f32) -> [f32; 4] {
    const STOPS: [[u8; 3]; 6] = [
        [68, 1, 84],
        [65, 68, 135],
        [42, 120, 142],
        [34, 168, 132],
        [122, 209, 81],
        [253, 231, 37],
    ];
    let x = t.clamp(0.0, 1.0) * (STOPS.len() - 1) as f32;
    let i = (x.floor() as usize).min(STOPS.len() - 2);
    let f = x - i as f32;
    let a = STOPS[i];
    let b = STOPS[i + 1];
    srgb_to_linear_rgb(
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * f) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * f) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * f) as u8,
    )
}

fn sample_rainbow(t: f32) -> [f32; 4] {
    const STOPS: [[u8; 3]; 6] = [
        [56, 120, 245],
        [34, 211, 238],
        [52, 211, 153],
        [250, 204, 21],
        [251, 146, 60],
        [244, 63, 94],
    ];
    let x = t.clamp(0.0, 1.0) * (STOPS.len() - 1) as f32;
    let i = (x.floor() as usize).min(STOPS.len() - 2);
    let f = x - i as f32;
    let a = STOPS[i];
    let b = STOPS[i + 1];
    srgb_to_linear_rgb(
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * f) as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * f) as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * f) as u8,
    )
}

fn vesta_classic_color(z: u8) -> [f32; 4] {
    let rgb = match z {
        1 => [255, 210, 210],  // H 柔粉白（VESTA 标志色）
        5 => [32, 162, 15],    // B
        6 => [129, 73, 41],    // C 暖棕（VESTA 标志色）
        7 => [176, 186, 230],  // N 淡天蓝
        8 => [255, 13, 13],    // O 鲜红
        9 => [176, 214, 240],  // F 淡冰蓝
        11 => [250, 221, 60],  // Na
        12 => [252, 124, 21],  // Mg
        13 => [129, 179, 214], // Al
        14 => [27, 59, 250],   // Si 宝石蓝
        15 => [193, 156, 195], // P 淡紫
        16 => [255, 250, 0],   // S 亮柠檬黄
        17 => [50, 252, 3],    // Cl 鲜亮绿
        19 => [161, 34, 247],  // K
        20 => [91, 150, 190],  // Ca
        22 => [120, 202, 255], // Ti
        26 => [181, 114, 0],   // Fe 金属棕金
        29 => [34, 71, 220],   // Cu
        30 => [143, 144, 129], // Zn
        34 => [154, 239, 16],  // Se
        35 => [127, 49, 3],    // Br
        53 => [146, 24, 186],  // I
        79 => [245, 200, 42],  // Au
        _ => return studio_cpk_color(z),
    };
    srgb_to_linear_rgb(rgb[0], rgb[1], rgb[2])
}

fn osc_donor_acceptor_color(res_name: Option<&str>, z: u8) -> [f32; 4] {
    if let Some(raw) = res_name {
        let up = raw.trim().to_ascii_uppercase();
        if up.starts_with("DON") || up == "DO" || up.contains("PM6") || up.contains("D18") || up.contains("PTB") {
            return if z == 1 {
                srgb_to_linear_rgb(252, 186, 162)
            } else {
                srgb_to_linear_rgb(249, 102, 68) // 珊瑚橙 Donor
            };
        }
        if up.starts_with("ACC") || up == "AC" || up.contains("Y6") || up.contains("ITIC") || up.contains("FCL") {
            return if z == 1 {
                srgb_to_linear_rgb(165, 243, 252)
            } else {
                srgb_to_linear_rgb(34, 211, 238) // 电光青 Acceptor
            };
        }
    }
    studio_cpk_color(z)
}

/// 统一着色方案（P2-10 规范契约）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ColorScheme {
    /// 按化学元素 CPK 标准配色
    #[default]
    Element,
    /// 按残基类型配色（缺失残基使用稳定 fallback 调色板）
    Residue,
    /// 按链 ID 配色（缺失链使用稳定 fallback 调色板）
    Chain,
}

/// 统一分子表示策略（P2-10 规范契约）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Representation {
    #[default]
    BallStick,
    Vdw,
    Line,
    Points,
}

impl Representation {
    /// 该表示法下的标准原子球半径缩放系数
    pub const fn radius_scale(self) -> f32 {
        match self {
            Representation::BallStick => 0.35,
            Representation::Vdw => 1.0,
            Representation::Line => 0.10,
            Representation::Points => 0.22,
        }
    }

    /// 转换为底层管线 `RepresentationMode`
    pub const fn to_mode(self) -> RepresentationMode {
        match self {
            Representation::BallStick => RepresentationMode::BallStick,
            Representation::Vdw => RepresentationMode::Vdw,
            Representation::Line => RepresentationMode::Line,
            Representation::Points => RepresentationMode::Points,
        }
    }

    /// 从底层 `RepresentationMode` 转换（Cartoon 映射回 BallStick 默认样式）
    pub const fn from_mode(mode: RepresentationMode) -> Self {
        match mode {
            RepresentationMode::BallStick | RepresentationMode::Cartoon => {
                Representation::BallStick
            }
            RepresentationMode::Vdw => Representation::Vdw,
            RepresentationMode::Line => Representation::Line,
            RepresentationMode::Points => Representation::Points,
        }
    }
}

impl From<Representation> for RepresentationMode {
    fn from(rep: Representation) -> Self {
        rep.to_mode()
    }
}

/// 选中原子统一高亮颜色（明亮琥珀金，跨全部表示一致）
pub const SELECTION_HIGHLIGHT_COLOR: [f32; 4] = [1.0, 0.85, 0.15, 1.0];

/// 缺失残基时的稳定 fallback 颜色（中性蓝灰）
pub const FALLBACK_RESIDUE_COLOR: [f32; 4] = [0.62, 0.66, 0.72, 1.0];

/// 缺失链时的稳定 fallback 颜色（中性青灰）
pub const FALLBACK_CHAIN_COLOR: [f32; 4] = [0.55, 0.68, 0.70, 1.0];

/// 大体系自动性能 LOD 阈值（原子数超过该阈值时建议降级至 Points 并通知 UI 标记聚合）
pub const LARGE_SYSTEM_LOD_THRESHOLD: usize = 100_000;

/// 链调色板（高对比度色盲友好 12 色循环）
const CHAIN_PALETTE: [[f32; 4]; 12] = [
    [0.26, 0.58, 0.96, 1.0], // A - 蔚蓝
    [0.95, 0.45, 0.24, 1.0], // B - 暖橙
    [0.24, 0.78, 0.48, 1.0], // C - 翠绿
    [0.82, 0.36, 0.85, 1.0], // D - 紫罗兰
    [0.96, 0.78, 0.18, 1.0], // E - 明黄
    [0.18, 0.76, 0.82, 1.0], // F - 青色
    [0.92, 0.32, 0.48, 1.0], // G - 玫红
    [0.58, 0.82, 0.24, 1.0], // H - 黄绿
    [0.52, 0.44, 0.94, 1.0], // I - 靛蓝
    [0.92, 0.60, 0.42, 1.0], // J - 杏橙
    [0.42, 0.72, 0.66, 1.0], // K - 海绿
    [0.84, 0.54, 0.72, 1.0], // L - 浅紫红
];

/// 未知残基名称稳定哈希调色板（8 色）
const RESIDUE_FALLBACK_PALETTE: [[f32; 4]; 8] = [
    [0.56, 0.68, 0.82, 1.0],
    [0.72, 0.62, 0.80, 1.0],
    [0.58, 0.76, 0.68, 1.0],
    [0.80, 0.70, 0.56, 1.0],
    [0.76, 0.58, 0.64, 1.0],
    [0.54, 0.74, 0.78, 1.0],
    [0.74, 0.76, 0.56, 1.0],
    [0.64, 0.64, 0.78, 1.0],
];

/// 获取标准残基名称对应颜色（Shapely / RasMol 生物化学语义配色）
pub fn residue_color(res_name: Option<&str>) -> [f32; 4] {
    let Some(raw) = res_name else {
        return FALLBACK_RESIDUE_COLOR;
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return FALLBACK_RESIDUE_COLOR;
    }
    match trimmed.to_ascii_uppercase().as_str() {
        // 酸性残基 - 亮红
        "ASP" | "GLU" => [0.90, 0.18, 0.18, 1.0],
        // 碱性残基 - 深蓝
        "LYS" | "ARG" => [0.16, 0.36, 0.94, 1.0],
        "HIS" => [0.46, 0.56, 0.95, 1.0],
        // 疏水脂肪族 - 绿/青
        "ALA" => [0.55, 0.80, 0.55, 1.0],
        "VAL" | "LEU" | "ILE" => [0.18, 0.66, 0.24, 1.0],
        "GLY" => [0.85, 0.85, 0.85, 1.0],
        "PRO" => [0.86, 0.60, 0.52, 1.0],
        // 芳香族 - 蓝紫/青
        "PHE" | "TYR" => [0.22, 0.24, 0.68, 1.0],
        "TRP" => [0.68, 0.32, 0.76, 1.0],
        // 含硫 - 明黄
        "CYS" | "MET" => [0.94, 0.86, 0.16, 1.0],
        // 极性不带电 - 橙/青绿
        "SER" | "THR" => [0.95, 0.56, 0.18, 1.0],
        "ASN" | "GLN" => [0.16, 0.82, 0.82, 1.0],
        // 核酸与水/溶剂
        "DA" | "A" | "ADE" => [0.62, 0.62, 0.96, 1.0],
        "DT" | "T" | "THY" | "U" | "URA" => [0.62, 0.92, 0.62, 1.0],
        "DG" | "G" | "GUA" => [0.96, 0.62, 0.62, 1.0],
        "DC" | "C" | "CYT" => [0.96, 0.86, 0.52, 1.0],
        "HOH" | "WAT" | "SOL" => [0.42, 0.72, 0.98, 1.0],
        other => {
            // 确定性 FNV-1a 哈希映射到稳定 fallback palette
            let mut h: u32 = 2_166_136_261;
            for b in other.as_bytes() {
                h ^= *b as u32;
                h = h.wrapping_mul(16_777_619);
            }
            RESIDUE_FALLBACK_PALETTE[(h as usize) % RESIDUE_FALLBACK_PALETTE.len()]
        }
    }
}

/// 获取链标识符对应颜色（缺失或空链名返回稳定 fallback 颜色）
pub fn chain_color(chain_idx: i8, chain_label: Option<&str>) -> [f32; 4] {
    if chain_idx < 0 {
        return FALLBACK_CHAIN_COLOR;
    }
    let Some(label) = chain_label else {
        return FALLBACK_CHAIN_COLOR;
    };
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return FALLBACK_CHAIN_COLOR;
    }
    // 对单字母链名 (A-Z) 给出与 ASCII 位置对应的稳定映射；其他字符串用确定性哈希
    let slot = if trimmed.len() == 1 {
        let b = trimmed.as_bytes()[0].to_ascii_uppercase();
        if b.is_ascii_uppercase() {
            (b - b'A') as usize
        } else {
            b as usize
        }
    } else {
        let mut h: u32 = 2_166_136_261;
        for b in trimmed.as_bytes() {
            h ^= *b as u32;
            h = h.wrapping_mul(16_777_619);
        }
        h as usize
    };
    CHAIN_PALETTE[slot % CHAIN_PALETTE.len()]
}

/// 获取元素 CPK 颜色与范德华半径（只读查表，绝不修改 core 数据）
pub fn element_color_and_vdw_radius(atomic_number: u8) -> ([f32; 4], f32) {
    let z = atomic_number as usize;
    let elem = if z < ELEMENTS.len() {
        &ELEMENTS[z]
    } else {
        &UNKNOWN
    };
    (
        [elem.color[0], elem.color[1], elem.color[2], 1.0],
        elem.vdw_radius,
    )
}

/// 单个原子的渲染样式（共享于全部表示策略，不复写 `Molecule` 原始数据）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AtomStyle {
    pub atom_id: AtomId,
    pub base_color: [f32; 4],
    pub vdw_radius: f32,
    pub selected: bool,
    pub hidden: bool,
}

impl AtomStyle {
    /// 结合选中语义解析最终显示颜色
    pub fn effective_color(&self) -> [f32; 4] {
        if self.selected {
            SELECTION_HIGHLIGHT_COLOR
        } else {
            self.base_color
        }
    }

    /// 结合表示法与选中语义解析最终渲染半径
    pub fn effective_radius(&self, rep: Representation) -> f32 {
        if self.hidden {
            return 0.0;
        }
        let base = self.vdw_radius * rep.radius_scale();
        if self.selected { base * 1.15 } else { base }
    }
}

/// 渲染侧共享原子样式表（跨表示切换复用，只读访问 `Molecule`）
#[derive(Debug, Clone)]
pub struct AtomStyleMap {
    pub scheme: ColorScheme,
    pub entries: Vec<AtomStyle>,
}

/// 大体系切换时的 LOD 决策结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepresentationLodDecision {
    pub requested: Representation,
    pub effective: Representation,
    /// 若触发大体系性能 LOD 降级，返回供 UI 展示的聚合标记文案
    pub ui_aggregation_badge: Option<String>,
}

impl AtomStyleMap {
    /// 从 `Molecule` 只读构建统一原子样式表（绝不修改 `mol` 内部元素或属性）
    pub fn build(mol: &Molecule, scheme: ColorScheme, selection: Option<&SelectionSet>) -> Self {
        let n = mol.atoms.len();
        let mut entries = Vec::with_capacity(n);

        for i in 0..n {
            let atom_id = AtomId(i as u32);
            let elem_z = mol.atoms.elements[i].0;
            let (elem_color, vdw_radius) = element_color_and_vdw_radius(elem_z);

            let base_color = match scheme {
                ColorScheme::Element => elem_color,
                ColorScheme::Residue => {
                    let res_idx = mol.atoms.residue_indices[i];
                    let res_name = mol.residues.get(res_idx).map(|r| r.res_name.as_str());
                    residue_color(res_name)
                }
                ColorScheme::Chain => {
                    let chain_idx = mol.atoms.chain_indices[i];
                    let chain_label = mol.chains.get(chain_idx);
                    chain_color(chain_idx, chain_label)
                }
            };

            let core_selected = mol.atoms.is_selected(atom_id).unwrap_or(false);
            let ext_selected = selection.is_some_and(|s| s.is_selected(atom_id));
            let selected = core_selected || ext_selected;
            let hidden = mol.atoms.is_hidden(atom_id).unwrap_or(false);

            entries.push(AtomStyle {
                atom_id,
                base_color,
                vdw_radius,
                selected,
                hidden,
            });
        }

        Self { scheme, entries }
    }

    /// 使用 12 种出版级扩展调色板构建只读 `AtomStyleMap`
    pub fn build_with_palette(
        mol: &Molecule,
        palette: ColorPalette,
        selection: Option<&SelectionSet>,
    ) -> Self {
        Self::build_custom(mol, palette, None, None, selection)
    }

    /// 使用扩展调色板 + 用户逐元素 RGB 覆盖 + 可选自定义纯色构建 `AtomStyleMap`
    pub fn build_custom(
        mol: &Molecule,
        palette: ColorPalette,
        overrides: Option<&CustomColorOverrides>,
        custom_solid_rgb: Option<[u8; 3]>,
        selection: Option<&SelectionSet>,
    ) -> Self {
        let n = mol.atoms.len();
        let mut entries = Vec::with_capacity(n);

        // 仅在空间热图/径向渐变模式计算包围盒参数
        let needs_z = matches!(
            palette,
            ColorPalette::SpatialViridis | ColorPalette::SpatialPlasma
        );
        let (z_min, z_span) = if needs_z && n > 0 {
            let mut mn = f64::INFINITY;
            let mut mx = f64::NEG_INFINITY;
            for i in 0..n {
                let z = mol.atoms.positions[i * 3 + 2];
                if z < mn { mn = z; }
                if z > mx { mx = z; }
            }
            (mn, (mx - mn).max(1e-3))
        } else {
            (0.0, 1.0)
        };

        let (center, max_r) = if palette == ColorPalette::RadialDepth && n > 0 {
            let mut cx = 0.0_f64;
            let mut cy = 0.0_f64;
            let mut cz = 0.0_f64;
            for i in 0..n {
                cx += mol.atoms.positions[i * 3];
                cy += mol.atoms.positions[i * 3 + 1];
                cz += mol.atoms.positions[i * 3 + 2];
            }
            let inv = 1.0 / (n as f64);
            cx *= inv;
            cy *= inv;
            cz *= inv;
            let mut mr = 1e-3_f64;
            for i in 0..n {
                let dx = mol.atoms.positions[i * 3] - cx;
                let dy = mol.atoms.positions[i * 3 + 1] - cy;
                let dz = mol.atoms.positions[i * 3 + 2] - cz;
                let d = (dx * dx + dy * dy + dz * dz).sqrt();
                if d > mr { mr = d; }
            }
            ([cx, cy, cz], mr)
        } else {
            ([0.0, 0.0, 0.0], 1.0)
        };

        let solid_lin = custom_solid_rgb.map(|c| srgb_to_linear_rgb(c[0], c[1], c[2]));
        let denom = n.saturating_sub(1).max(1) as f32;
        for i in 0..n {
            let atom_id = AtomId(i as u32);
            let atomic_num = mol.atoms.elements[i].0;
            let (_, vdw_radius) = element_color_and_vdw_radius(atomic_num);
            let res_name = mol
                .atoms
                .residue_indices
                .get(i)
                .and_then(|&ri| mol.residues.get(ri))
                .map(|r| r.res_name.as_str());

            let base_color = if let Some(solid) = solid_lin {
                solid
            } else if let Some(ov) = overrides
                && let Some(&rgb) = ov.element_rgb.get(&atomic_num)
                && matches!(
                    palette,
                    ColorPalette::StudioCpk
                        | ColorPalette::ClassicJmol
                        | ColorPalette::PastelGoodsell
                        | ColorPalette::PymolTeal
                        | ColorPalette::VestaClassic
                )
            {
                srgb_to_linear_rgb(rgb[0], rgb[1], rgb[2])
            } else {
                match palette {
                    ColorPalette::StudioCpk => studio_cpk_color(atomic_num),
                    ColorPalette::ClassicJmol => element_color_and_vdw_radius(atomic_num).0,
                    ColorPalette::PastelGoodsell => pastel_goodsell_color(atomic_num),
                    ColorPalette::PymolTeal => pymol_teal_color(atomic_num),
                    ColorPalette::VestaClassic => vesta_classic_color(atomic_num),
                    ColorPalette::Residue => residue_color(res_name),
                    ColorPalette::Chain => {
                        let chain_idx = mol.atoms.chain_indices.get(i).copied().unwrap_or(-1);
                        let chain_label = mol.chains.get(chain_idx);
                        chain_color(chain_idx, chain_label)
                    }
                    ColorPalette::Rainbow => sample_rainbow(i as f32 / denom),
                    ColorPalette::SpatialViridis => {
                        let t = ((mol.atoms.positions[i * 3 + 2] - z_min) / z_span) as f32;
                        sample_viridis(t)
                    }
                    ColorPalette::SpatialPlasma => {
                        let t = ((mol.atoms.positions[i * 3 + 2] - z_min) / z_span) as f32;
                        sample_plasma(t)
                    }
                    ColorPalette::RadialDepth => {
                        let dx = mol.atoms.positions[i * 3] - center[0];
                        let dy = mol.atoms.positions[i * 3 + 1] - center[1];
                        let dz = mol.atoms.positions[i * 3 + 2] - center[2];
                        let t = ((dx * dx + dy * dy + dz * dz).sqrt() / max_r) as f32;
                        sample_plasma(1.0 - t)
                    }
                    ColorPalette::OscDonorAcceptor => {
                        osc_donor_acceptor_color(res_name, atomic_num)
                    }
                    ColorPalette::Monochrome => srgb_to_linear_rgb(168, 198, 228),
                }
            };

            let selected = selection.map(|s| s.is_selected(atom_id)).unwrap_or(false)
                || mol.atoms.is_selected(atom_id).unwrap_or(false);
            let hidden = mol.atoms.is_hidden(atom_id).unwrap_or(false);

            entries.push(AtomStyle {
                atom_id,
                base_color,
                vdw_radius,
                selected,
                hidden,
            });
        }

        let scheme = match palette {
            ColorPalette::Chain => ColorScheme::Chain,
            ColorPalette::Residue | ColorPalette::OscDonorAcceptor => ColorScheme::Residue,
            _ => ColorScheme::Element,
        };
        Self { scheme, entries }
    }

    /// 切换着色方案并重新计算样式表，不污染原分子数据
    pub fn rebuild_scheme(
        &mut self,
        mol: &Molecule,
        scheme: ColorScheme,
        selection: Option<&SelectionSet>,
    ) {
        *self = Self::build(mol, scheme, selection);
    }

    /// 返回可见原子计数（所有表示共享一致的隐藏语义）
    pub fn visible_count(&self) -> usize {
        self.entries.iter().filter(|e| !e.hidden).count()
    }

    /// 返回选中且可见的原子计数
    pub fn visible_selected_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| !e.hidden && e.selected)
            .count()
    }

    /// 按指定表示法导出可见 `GpuAtom` 数组（自动过滤隐藏原子、应用统一高亮与半径缩放）
    pub fn to_gpu_atoms(&self, mol: &Molecule, rep: Representation) -> Vec<GpuAtom> {
        let mut out = Vec::with_capacity(self.visible_count());
        for style in &self.entries {
            if style.hidden {
                continue;
            }
            let idx = style.atom_id.as_usize();
            if idx >= mol.atoms.len() {
                continue;
            }
            let pos = [
                mol.atoms.positions[idx * 3] as f32,
                mol.atoms.positions[idx * 3 + 1] as f32,
                mol.atoms.positions[idx * 3 + 2] as f32,
            ];
            out.push(GpuAtom::new(
                pos,
                style.effective_radius(rep),
                style.effective_color(),
            ));
        }
        out
    }

    /// 评估大体系表示法切换的性能 LOD 策略，超过阈值时自动降级并生成 UI 聚合标记
    pub fn resolve_representation_lod(
        requested: Representation,
        atom_count: usize,
    ) -> RepresentationLodDecision {
        if atom_count > LARGE_SYSTEM_LOD_THRESHOLD && requested != Representation::Points {
            RepresentationLodDecision {
                requested,
                effective: Representation::Points,
                ui_aggregation_badge: Some(format!(
                    "LOD Aggregated ({atom_count} atoms > {LARGE_SYSTEM_LOD_THRESHOLD}): {requested:?} -> Points"
                )),
            }
        } else {
            RepresentationLodDecision {
                requested,
                effective: requested,
                ui_aggregation_badge: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::{ElementIndex, PositionAngstrom};

    fn make_sample_mol() -> Molecule {
        let mut mol = Molecule::new();
        let a0 = mol
            .atoms
            .push(PositionAngstrom([0.0, 0.0, 0.0]), ElementIndex(6), 0, -1, -1)
            .unwrap();
        let a1 = mol
            .atoms
            .push(PositionAngstrom([1.5, 0.0, 2.0]), ElementIndex(7), 0, -1, -1)
            .unwrap();
        let a2 = mol
            .atoms
            .push(PositionAngstrom([3.0, 1.0, 4.0]), ElementIndex(8), 0, -1, -1)
            .unwrap();
        let _ = a0;
        mol.atoms.set_selected(a1, true).unwrap();
        mol.atoms.set_hidden(a2, true).unwrap();
        mol
    }

    #[test]
    fn srgb_conversion_palettes_and_representation_roundtrip() {
        assert_eq!(srgb_to_linear_rgb(0, 0, 0), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(srgb_to_linear_rgb(255, 255, 255), [1.0, 1.0, 1.0, 1.0]);
        let toe = srgb_to_linear_rgb(10, 10, 10);
        let expected_toe = (10.0_f32 / 255.0) / 12.92;
        assert!((toe[0] - expected_toe).abs() < 1e-6);

        assert_eq!(ColorPalette::ALL.len(), 13);
        for p in ColorPalette::ALL {
            assert!(!p.label(true).is_empty());
            assert!(!p.label(false).is_empty());
        }

        for rep in [
            Representation::BallStick,
            Representation::Vdw,
            Representation::Line,
            Representation::Points,
        ] {
            assert_eq!(Representation::from_mode(rep.to_mode()), rep);
            assert_eq!(RepresentationMode::from(rep), rep.to_mode());
        }
        assert_eq!(
            Representation::from_mode(RepresentationMode::Cartoon),
            Representation::BallStick
        );
        assert!(Representation::Line.radius_scale() < Representation::Points.radius_scale());
        assert!(Representation::Points.radius_scale() < Representation::BallStick.radius_scale());
        assert!(Representation::BallStick.radius_scale() < Representation::Vdw.radius_scale());
    }

    #[test]
    fn residue_chain_and_element_fallbacks_are_deterministic() {
        assert_eq!(residue_color(None), FALLBACK_RESIDUE_COLOR);
        assert_eq!(residue_color(Some("   ")), FALLBACK_RESIDUE_COLOR);
        assert_eq!(residue_color(Some("asp")), residue_color(Some("ASP")));
        assert_ne!(residue_color(Some("ASP")), residue_color(Some("LYS")));
        let unknown_a = residue_color(Some("UNX1"));
        let unknown_b = residue_color(Some("UNX1"));
        assert_eq!(unknown_a, unknown_b);
        assert!(RESIDUE_FALLBACK_PALETTE.contains(&unknown_a));

        assert_eq!(chain_color(-1, Some("A")), FALLBACK_CHAIN_COLOR);
        assert_eq!(chain_color(0, None), FALLBACK_CHAIN_COLOR);
        assert_eq!(chain_color(0, Some("  ")), FALLBACK_CHAIN_COLOR);
        assert_eq!(chain_color(0, Some("A")), chain_color(0, Some("a")));
        assert_eq!(chain_color(0, Some("AB")), chain_color(0, Some("AB")));
        assert!(CHAIN_PALETTE.contains(&chain_color(0, Some("AB"))));

        let (unk_color, unk_r) = element_color_and_vdw_radius(255);
        assert_eq!(unk_color, [UNKNOWN.color[0], UNKNOWN.color[1], UNKNOWN.color[2], 1.0]);
        assert_eq!(unk_r, UNKNOWN.vdw_radius);
    }

    #[test]
    fn atom_style_map_selection_hidden_overrides_and_gpu_export() {
        let mol = make_sample_mol();
        let map = AtomStyleMap::build(&mol, ColorScheme::Element, None);
        assert_eq!(map.visible_count(), 2);
        assert_eq!(map.visible_selected_count(), 1);
        assert_eq!(map.entries[0].effective_color(), map.entries[0].base_color);
        assert_eq!(map.entries[1].effective_color(), SELECTION_HIGHLIGHT_COLOR);
        assert_eq!(map.entries[2].effective_radius(Representation::Vdw), 0.0);

        let gpu = map.to_gpu_atoms(&mol, Representation::BallStick);
        assert_eq!(gpu.len(), 2);
        assert_eq!(gpu[1].color, SELECTION_HIGHLIGHT_COLOR);
        let expected_sel_r =
            map.entries[1].vdw_radius * Representation::BallStick.radius_scale() * 1.15;
        assert!((gpu[1].radius - expected_sel_r).abs() < 1e-5);

        let mut overrides = CustomColorOverrides::default();
        overrides.element_rgb.insert(6, [20, 40, 200]);
        let ov_map = AtomStyleMap::build_custom(&mol, ColorPalette::StudioCpk, Some(&overrides), None, None);
        assert_eq!(ov_map.entries[0].base_color, srgb_to_linear_rgb(20, 40, 200));

        let solid_map =
            AtomStyleMap::build_custom(&mol, ColorPalette::StudioCpk, Some(&overrides), Some([10, 200, 30]), None);
        assert_eq!(solid_map.entries[0].base_color, srgb_to_linear_rgb(10, 200, 30));

        for p in ColorPalette::ALL {
            let pm = AtomStyleMap::build_with_palette(&mol, p, None);
            assert_eq!(pm.entries.len(), 3);
            for e in &pm.entries {
                assert!(e.base_color.iter().all(|c| c.is_finite()));
                assert_eq!(e.base_color[3], 1.0);
            }
        }
    }

    #[test]
    fn resolve_representation_lod_downgrades_large_systems_only() {
        let at_limit = AtomStyleMap::resolve_representation_lod(
            Representation::BallStick,
            LARGE_SYSTEM_LOD_THRESHOLD,
        );
        assert_eq!(at_limit.effective, Representation::BallStick);
        assert!(at_limit.ui_aggregation_badge.is_none());

        let over_limit = AtomStyleMap::resolve_representation_lod(
            Representation::BallStick,
            LARGE_SYSTEM_LOD_THRESHOLD + 1,
        );
        assert_eq!(over_limit.effective, Representation::Points);
        assert!(over_limit.ui_aggregation_badge.is_some());

        let already_points = AtomStyleMap::resolve_representation_lod(
            Representation::Points,
            LARGE_SYSTEM_LOD_THRESHOLD + 100,
        );
        assert_eq!(already_points.effective, Representation::Points);
        assert!(already_points.ui_aggregation_badge.is_none());
    }
}
