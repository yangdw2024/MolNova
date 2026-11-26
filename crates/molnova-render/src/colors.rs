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
