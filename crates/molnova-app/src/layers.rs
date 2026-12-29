//! Multi-Layer Visual Representation Stack (VMD / ChimeraX style)
//! & User-Customizable Style Preset Persistence (`%APPDATA%\MolNova\user_presets.json`).

use crate::preferences::Preferences;
use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use molnova_render::bonds::{
    BondInstance, GpuBondBuffer, LineVertex, infer_bonds_geometric,
    infer_missing_bonds_per_residue,
};
use molnova_render::colors::{
    AtomStyleMap, ColorPalette, CustomColorOverrides, srgb_to_linear_rgb,
};
use molnova_render::context::RenderError;
use molnova_render::gpu_types::GpuAtom;
use molnova_render::renderer::ShadingStyle;
use molnova_render::upload::GpuScene;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// 单图层绘图模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LayerDrawMode {
    #[default]
    BallStick,
    Licorice,
    Hyperball,
    Spacefill,
    Wireframe,
    Points,
    Cartoon,
}

impl LayerDrawMode {
    pub const ALL: [Self; 7] = [
        Self::BallStick,
        Self::Licorice,
        Self::Hyperball,
        Self::Spacefill,
        Self::Wireframe,
        Self::Points,
        Self::Cartoon,
    ];

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::BallStick, true) => "球棍",
            (Self::BallStick, false) => "Ball & Stick",
            (Self::Licorice, true) => "甘草棒",
            (Self::Licorice, false) => "Licorice",
            (Self::Hyperball, true) => "精细球棍",
            (Self::Hyperball, false) => "Hyperball",
            (Self::Spacefill, true) => "范德华球",
            (Self::Spacefill, false) => "Spacefill",
            (Self::Wireframe, true) => "线框",
            (Self::Wireframe, false) => "Wireframe",
            (Self::Points, true) => "点云",
            (Self::Points, false) => "Points",
            (Self::Cartoon, true) => "蛋白飘带",
            (Self::Cartoon, false) => "Cartoon",
        }
    }
}

fn default_layer_opacity() -> f32 {
    1.0
}

/// 单个可视化叠加图层（类似 VMD Graphical Representations）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualLayer {
    pub name: String,
    pub enabled: bool,
    pub selection_expr: String,
    pub draw_mode: LayerDrawMode,
    pub palette: ColorPalette,
    pub use_custom_color: bool,
    pub custom_rgb: [u8; 3],
    pub atom_scale: f32,
    pub bond_radius: f32,
    #[serde(default = "default_layer_opacity")]
    pub opacity: f32,
}

impl Default for VisualLayer {
    fn default() -> Self {
        Self {
            name: "主结构".to_string(),
            enabled: true,
            selection_expr: "all".to_string(),
            draw_mode: LayerDrawMode::BallStick,
            palette: ColorPalette::StudioCpk,
            use_custom_color: false,
            custom_rgb: [56, 189, 248],
            atom_scale: 1.0,
            bond_radius: 0.16,
            opacity: 1.0,
        }
    }
}

/// 可保存/复用的用户自定义完整视觉预设
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserStylePreset {
    pub name: String,
    pub dark_mode: bool,
    pub use_custom_bg: bool,
    pub custom_bg_rgb: [u8; 3],
    pub shading_style: ShadingStyle,
    pub color_palette: ColorPalette,
    pub outline_strength: f32,
    pub fog_density: f32,
    pub specular_strength: f32,
    pub ambient_ao: f32,
    pub key_light_azimuth_deg: f32,
    pub key_light_elevation_deg: f32,
    pub fov_deg: f32,
    pub show_unit_cell: bool,
    pub unit_cell_rgb: [u8; 3],
    pub hide_hydrogens: bool,
    pub custom_colors: CustomColorOverrides,
    pub multi_layer_enabled: bool,
    pub layers: Vec<VisualLayer>,
}

pub fn user_presets_path() -> PathBuf {
    Preferences::user_config_dir().join("user_presets.json")
}

pub fn load_user_presets() -> Vec<UserStylePreset> {
    let p = user_presets_path();
    let Ok(raw) = std::fs::read_to_string(&p) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_user_presets(presets: &[UserStylePreset]) -> Result<(), String> {
    let p = user_presets_path();
    if let Some(parent) = p.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(presets).map_err(|e| e.to_string())?;
    std::fs::write(&p, json).map_err(|e| e.to_string())
}

/// 快速求值图层选区表达式（支持 `all`, `heavy`, `selected`, `not ...`, `protein`, `backbone`, `water`, `element C N O`, `resname DON DO`, `chain A`）
pub fn evaluate_layer_mask(
    mol: &Molecule,
    expr: &str,
    selection: &SelectionSet,
    hide_hydrogens: bool,
) -> Vec<bool> {
    let n = mol.atoms.len();
    let trimmed = expr.trim();
    let mut mask = if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
        vec![true; n]
    } else {
        eval_expr_clause(mol, trimmed, selection)
    };

    if hide_hydrogens {
        for (i, m) in mask.iter_mut().enumerate() {
            if *m && mol.atoms.elements[i].0 == 1 {
                *m = false;
            }
        }
    }
    mask
}

fn is_standard_protein_resname(rn: &str) -> bool {
    matches!(
        rn,
        "ALA"
            | "ARG"
            | "ASN"
            | "ASP"
            | "CYS"
            | "CYX"
            | "GLN"
            | "GLU"
            | "GLY"
            | "HIS"
            | "HID"
            | "HIE"
            | "HIP"
            | "HSD"
            | "HSE"
            | "HSP"
            | "ILE"
            | "LEU"
            | "LYS"
            | "MET"
            | "MSE"
            | "PHE"
            | "PRO"
            | "SER"
            | "THR"
            | "TRP"
            | "TYR"
            | "VAL"
            | "ACE"
            | "NME"
    )
}

fn eval_expr_clause(mol: &Molecule, expr: &str, selection: &SelectionSet) -> Vec<bool> {
    let n = mol.atoms.len();
    let lower = expr.trim().to_ascii_lowercase();

    // 支持 `or` 拆分（低优先级）
    if let Some((lhs, rhs)) = split_keyword(&lower, expr.trim(), " or ") {
        let a = eval_expr_clause(mol, lhs, selection);
        let b = eval_expr_clause(mol, rhs, selection);
        return a.into_iter().zip(b).map(|(x, y)| x || y).collect();
    }
    // 支持 `and` 拆分
    if let Some((lhs, rhs)) = split_keyword(&lower, expr.trim(), " and ") {
        let a = eval_expr_clause(mol, lhs, selection);
        let b = eval_expr_clause(mol, rhs, selection);
        return a.into_iter().zip(b).map(|(x, y)| x && y).collect();
    }
    // 支持 `not ...`
    if let Some(rest) = lower.strip_prefix("not ") {
        let sub = eval_expr_clause(mol, rest, selection);
        return sub.into_iter().map(|v| !v).collect();
    }

    let tokens: Vec<&str> = expr.split_whitespace().collect();
    if tokens.is_empty() {
        return vec![true; n];
    }

    match tokens[0].to_ascii_lowercase().as_str() {
        "all" => vec![true; n],
        "none" => vec![false; n],
        "heavy" => (0..n).map(|i| mol.atoms.elements[i].0 != 1).collect(),
        "protein" => (0..n)
            .map(|i| {
                mol.atoms
                    .residue_indices
                    .get(i)
                    .and_then(|&ri| mol.residues.get(ri))
                    .is_some_and(|r| is_standard_protein_resname(r.res_name.trim().to_ascii_uppercase().as_str()))
            })
            .collect(),
        "water" | "waters" | "solvent" => (0..n)
            .map(|i| {
                mol.atoms
                    .residue_indices
                    .get(i)
                    .and_then(|&ri| mol.residues.get(ri))
                    .is_some_and(|r| {
                        matches!(
                            r.res_name.trim().to_ascii_uppercase().as_str(),
                            "HOH" | "WAT" | "SOL" | "TIP3" | "TIP4" | "SPC"
                        )
                    })
            })
            .collect(),
        "ligand" | "hetero" => (0..n)
            .map(|i| {
                mol.atoms
                    .residue_indices
                    .get(i)
                    .and_then(|&ri| mol.residues.get(ri))
                    .is_some_and(|r| {
                        let rn = r.res_name.trim().to_ascii_uppercase();
                        !is_standard_protein_resname(&rn)
                            && !matches!(rn.as_str(), "HOH" | "WAT" | "SOL" | "TIP3" | "TIP4" | "SPC")
                    })
            })
            .collect(),
        "selected" => (0..n)
            .map(|i| selection.is_selected(AtomId(i as u32)))
            .collect(),
        "element" | "elem" => {
            let syms: Vec<String> = tokens[1..]
                .iter()
                .map(|s| s.trim_matches(',').to_ascii_uppercase())
                .collect();
            (0..n)
                .map(|i| {
                    let sym = mol.atoms.elements[i].element().symbol.to_ascii_uppercase();
                    syms.iter().any(|target| target == &sym)
                })
                .collect()
        }
        "resname" | "res" => {
            let names: Vec<String> = tokens[1..]
                .iter()
                .map(|s| s.trim_matches(',').to_ascii_uppercase())
                .collect();
            (0..n)
                .map(|i| {
                    mol.atoms
                        .residue_indices
                        .get(i)
                        .and_then(|&ri| mol.residues.get(ri))
                        .map(|r| {
                            let rn = r.res_name.trim().to_ascii_uppercase();
                            names.iter().any(|t| rn == *t || rn.starts_with(t))
                        })
                        .unwrap_or(false)
                })
                .collect()
        }
        "chain" => {
            let chains: Vec<String> = tokens[1..]
                .iter()
                .map(|s| s.trim_matches(',').to_ascii_uppercase())
                .collect();
            (0..n)
                .map(|i| {
                    mol.atoms
                        .chain_indices
                        .get(i)
                        .and_then(|&ci| mol.chains.get(ci))
                        .map(|c| {
                            let cn = c.trim().to_ascii_uppercase();
                            chains.contains(&cn)
                        })
                        .unwrap_or(false)
                })
                .collect()
        }
        _ => vec![true; n],
    }
}

fn split_keyword<'a>(lower: &str, orig: &'a str, kw: &str) -> Option<(&'a str, &'a str)> {
    let idx = lower.find(kw)?;
    Some((&orig[..idx], &orig[idx + kw.len()..]))
}

/// 将所有启用的可视化图层编译合并为 CPU 几何（供 GPU 栅格化与 WGSL Compute BVH 路径追踪共享，100% 保持多图层/隐氢/蒸发帧一致）
#[allow(clippy::too_many_arguments)]
pub fn compile_layers_cpu(
    mol: &Molecule,
    layers: &[VisualLayer],
    overrides: &CustomColorOverrides,
    selection: Option<&SelectionSet>,
    hidden_atoms: &std::collections::BTreeSet<AtomId>,
    soft_deleted: &std::collections::BTreeSet<AtomId>,
    hide_hydrogens: bool,
) -> (Vec<GpuAtom>, Vec<BondInstance>, Vec<LineVertex>) {
    let n = mol.atoms.len();
    let empty_sel = SelectionSet::new();
    let sel_ref = selection.unwrap_or(&empty_sel);
    let sel_lin = srgb_to_linear_rgb(
        overrides.selection_rgb[0],
        overrides.selection_rgb[1],
        overrides.selection_rgb[2],
    );

    // 预提取键对（权威键 + 大体系 >99,999 CONECT 溢出分子内自动补键，彻底杜绝半边甘草棒半边浮球！）
    let mut bonded_degree = vec![0u8; n];
    let mut bond_pairs: Vec<(usize, usize)> = if !mol.bonds.is_empty() {
        let mut pairs = Vec::with_capacity(mol.bonds.len());
        for i in 0..mol.bonds.len() {
            let a = mol.bonds.atom_a[i].as_usize();
            let b = mol.bonds.atom_b[i].as_usize();
            if a < n && b < n {
                bonded_degree[a] = bonded_degree[a].saturating_add(1);
                bonded_degree[b] = bonded_degree[b].saturating_add(1);
                pairs.push((a, b));
            }
        }
        let extra = infer_missing_bonds_per_residue(mol, &bonded_degree);
        if !extra.is_empty() {
            pairs.extend(extra);
        }
        pairs
    } else if n <= 100_000 {
        infer_bonds_geometric(mol, 1.95)
    } else {
        infer_missing_bonds_per_residue(mol, &bonded_degree)
    };
    let _ = &mut bond_pairs;

    let mut gpu_atoms: Vec<GpuAtom> = Vec::with_capacity(n);
    let mut cyl_instances: Vec<BondInstance> = Vec::new();
    let mut line_vertices: Vec<LineVertex> = Vec::new();

    // 不透明图层先绘制、半透明图层后绘制，保证 Alpha Blending 视觉层次自然
    let mut ordered_layers: Vec<&VisualLayer> = layers.iter().filter(|l| l.enabled).collect();
    ordered_layers.sort_by_key(|l| if l.opacity < 0.99 { 1u8 } else { 0u8 });

    for layer in ordered_layers {
        let alpha = layer.opacity.clamp(0.08, 1.0);
        let mask = evaluate_layer_mask(mol, &layer.selection_expr, sel_ref, hide_hydrogens);
        let solid = if layer.use_custom_color {
            Some(layer.custom_rgb)
        } else {
            None
        };
        let style_map =
            AtomStyleMap::build_custom(mol, layer.palette, Some(overrides), solid, selection);

        let color_of = |i: usize| -> [f32; 4] {
            let st = &style_map.entries[i];
            let mut c = if st.selected { sel_lin } else { st.base_color };
            c[3] *= alpha;
            c
        };

        // 1. 发射该图层可见原子（将图层半径直接烘焙进 GpuAtom.radius，实现单 Pass 多表示叠加！）
        if !matches!(
            layer.draw_mode,
            LayerDrawMode::Wireframe | LayerDrawMode::Cartoon
        ) {
            for (i, &in_layer) in mask.iter().enumerate() {
                if !in_layer {
                    continue;
                }
                let id = AtomId(i as u32);
                if hidden_atoms.contains(&id)
                    || soft_deleted.contains(&id)
                    || style_map.entries[i].hidden
                {
                    continue;
                }
                let vdw = style_map.entries[i].vdw_radius;
                let base_r = match layer.draw_mode {
                    LayerDrawMode::BallStick => vdw * 0.35 * layer.atom_scale.clamp(0.2, 2.5),
                    LayerDrawMode::Licorice => layer.bond_radius.clamp(0.06, 0.45),
                    LayerDrawMode::Hyperball => vdw * 0.24 * layer.atom_scale.clamp(0.2, 2.5),
                    LayerDrawMode::Spacefill => vdw * 1.0 * layer.atom_scale.clamp(0.2, 2.5),
                    LayerDrawMode::Points => vdw * 0.18 * layer.atom_scale.clamp(0.2, 2.5),
                    LayerDrawMode::Wireframe | LayerDrawMode::Cartoon => 0.0,
                };
                let radius = if style_map.entries[i].selected {
                    base_r * 1.16
                } else {
                    base_r
                };
                let pos = [
                    mol.atoms.positions[i * 3] as f32,
                    mol.atoms.positions[i * 3 + 1] as f32,
                    mol.atoms.positions[i * 3 + 2] as f32,
                ];
                gpu_atoms.push(GpuAtom::new(pos, radius, color_of(i)));
            }
        }

        // 2. 发射该图层化学键（球棍/甘草棒/精细球棍 -> 圆柱体；线框 -> 彩色线段）
        let emits_cyl = matches!(
            layer.draw_mode,
            LayerDrawMode::BallStick | LayerDrawMode::Licorice | LayerDrawMode::Hyperball
        );
        let emits_line = layer.draw_mode == LayerDrawMode::Wireframe;
        if emits_cyl || emits_line {
            let br = if layer.draw_mode == LayerDrawMode::Hyperball {
                (layer.bond_radius * 0.65).clamp(0.05, 0.25)
            } else {
                layer.bond_radius.clamp(0.05, 0.45)
            };
            for &(a, b) in &bond_pairs {
                if !mask[a] || !mask[b] {
                    continue;
                }
                let ida = AtomId(a as u32);
                let idb = AtomId(b as u32);
                if hidden_atoms.contains(&ida)
                    || hidden_atoms.contains(&idb)
                    || soft_deleted.contains(&ida)
                    || soft_deleted.contains(&idb)
                {
                    continue;
                }
                let pa = [
                    mol.atoms.positions[a * 3] as f32,
                    mol.atoms.positions[a * 3 + 1] as f32,
                    mol.atoms.positions[a * 3 + 2] as f32,
                ];
                let pb = [
                    mol.atoms.positions[b * 3] as f32,
                    mol.atoms.positions[b * 3 + 1] as f32,
                    mol.atoms.positions[b * 3 + 2] as f32,
                ];
                let ca = color_of(a);
                let cb = color_of(b);
                if emits_cyl {
                    cyl_instances.push(BondInstance {
                        p0: pa,
                        radius: br,
                        p1: pb,
                        flags: 0,
                        color0: ca,
                        color1: cb,
                    });
                }
                if emits_line {
                    line_vertices.push(LineVertex {
                        position: pa,
                        color: ca,
                    });
                    line_vertices.push(LineVertex {
                        position: pb,
                        color: cb,
                    });
                }
            }
        }
    }

    (gpu_atoms, cyl_instances, line_vertices)
}

/// 将所有启用的可视化图层编译合并为单次超高速 GPU 渲染场景（逐原子独立半径 + 逐图层化学键/颜色）
#[allow(clippy::too_many_arguments)]
pub fn compile_layers_to_gpu(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mol: &Molecule,
    layers: &[VisualLayer],
    overrides: &CustomColorOverrides,
    selection: Option<&SelectionSet>,
    hidden_atoms: &std::collections::BTreeSet<AtomId>,
    soft_deleted: &std::collections::BTreeSet<AtomId>,
    hide_hydrogens: bool,
) -> Result<(GpuScene, GpuBondBuffer), RenderError> {
    let (gpu_atoms, cyl_instances, line_vertices) = compile_layers_cpu(
        mol,
        layers,
        overrides,
        selection,
        hidden_atoms,
        soft_deleted,
        hide_hydrogens,
    );
    let scene = GpuScene::upload_atoms(device, queue, &gpu_atoms)?;
    let bonds = GpuBondBuffer::from_raw_parts(device, &cyl_instances, &line_vertices);
    Ok((scene, bonds))
}

/// 将所有启用了 `LayerDrawMode::Cartoon` 的可视化图层编译为蛋白二级结构飘带网格 (`CartoonMesh`)，
/// 与 `compile_layers_to_gpu` 产出的配体球棍 / 离子范德华球 / 晶胞框共享深度缓冲区同屏共绘！
#[allow(clippy::too_many_arguments)]
pub fn compile_cartoon_layers_to_gpu(
    device: &wgpu::Device,
    mol: &Molecule,
    layers: &[VisualLayer],
    overrides: &CustomColorOverrides,
    selection: Option<&SelectionSet>,
    hidden_atoms: &std::collections::BTreeSet<AtomId>,
    soft_deleted: &std::collections::BTreeSet<AtomId>,
) -> Option<molnova_render::cartoon::CartoonMesh> {
    let cartoon_layers: Vec<&VisualLayer> = layers
        .iter()
        .filter(|l| l.enabled && l.draw_mode == LayerDrawMode::Cartoon)
        .collect();
    if cartoon_layers.is_empty()
        || mol.atoms.is_empty()
        || mol.atoms.len() > molnova_render::cartoon::LARGE_SCENE_CARTOON_ROI_ATOM_LIMIT
    {
        return None;
    }

    let ss = molnova_science::secondary_structure::assign_secondary_structure(mol);
    if !ss.has_protein || ss.chains.is_empty() {
        return None;
    }

    let empty_sel = SelectionSet::new();
    let sel_ref = selection.unwrap_or(&empty_sel);
    let sel_lin = srgb_to_linear_rgb(
        overrides.selection_rgb[0],
        overrides.selection_rgb[1],
        overrides.selection_rgb[2],
    );

    let res_total = mol.residues.len();
    let mut all_segments = Vec::new();

    for layer in cartoon_layers {
        let alpha = layer.opacity.clamp(0.08, 1.0);
        let mask = evaluate_layer_mask(mol, &layer.selection_expr, sel_ref, false);

        let mut res_visible = vec![false; res_total];
        let mut res_selected = vec![false; res_total];
        for (atom_idx, &in_mask) in mask.iter().enumerate() {
            if !in_mask {
                continue;
            }
            let aid = AtomId(atom_idx as u32);
            if hidden_atoms.contains(&aid) || soft_deleted.contains(&aid) {
                continue;
            }
            if let Some(&ri) = mol.atoms.residue_indices.get(atom_idx)
                && ri >= 0
                && (ri as usize) < res_total
            {
                res_visible[ri as usize] = true;
                if sel_ref.is_selected(aid) {
                    res_selected[ri as usize] = true;
                }
            }
        }

        let custom_lin = if layer.use_custom_color {
            Some(srgb_to_linear_rgb(
                layer.custom_rgb[0],
                layer.custom_rgb[1],
                layer.custom_rgb[2],
            ))
        } else {
            None
        };

        for chain in &ss.chains {
            let mut curr_points = Vec::new();
            let n = chain.residues.len();
            for i in 0..n {
                let res = &chain.residues[i];
                let r_ok = res.residue_index >= 0
                    && (res.residue_index as usize) < res_total
                    && res_visible[res.residue_index as usize];
                if !r_ok {
                    if curr_points.len() >= 2 {
                        all_segments.push(molnova_render::cartoon::CartoonSegment {
                            points: std::mem::take(&mut curr_points),
                        });
                    } else {
                        curr_points.clear();
                    }
                    continue;
                }

                let next_visible = (i + 1 < n)
                    && chain.residues[i + 1].residue_index >= 0
                    && (chain.residues[i + 1].residue_index as usize) < res_total
                    && res_visible[chain.residues[i + 1].residue_index as usize];

                let is_sheet_end = res.sec_type == molnova_science::SecondaryStructureType::Sheet
                    && (i + 1 == n
                        || !next_visible
                        || chain.residues[i + 1].sec_type
                            != molnova_science::SecondaryStructureType::Sheet
                        || res.break_to_next);

                let (ss_col, structure) = match res.sec_type {
                    molnova_science::SecondaryStructureType::Helix => (
                        [0.92, 0.25, 0.45, alpha],
                        molnova_render::cartoon::CartoonStructureType::Helix,
                    ),
                    molnova_science::SecondaryStructureType::Sheet => (
                        [0.95, 0.82, 0.15, alpha],
                        molnova_render::cartoon::CartoonStructureType::Sheet,
                    ),
                    _ => (
                        [0.25, 0.75, 0.65, alpha],
                        molnova_render::cartoon::CartoonStructureType::Coil,
                    ),
                };

                let mut base_col = if let Some(c) = custom_lin {
                    [c[0], c[1], c[2], alpha]
                } else if layer.palette == ColorPalette::Chain {
                    let cc = molnova_render::colors::chain_color(
                        res.chain_index,
                        Some(res.chain_id.as_str()),
                    );
                    [cc[0], cc[1], cc[2], alpha]
                } else {
                    ss_col
                };

                if res_selected[res.residue_index as usize] {
                    base_col = [
                        base_col[0] * 0.3 + sel_lin[0] * 0.7,
                        base_col[1] * 0.3 + sel_lin[1] * 0.7,
                        base_col[2] * 0.3 + sel_lin[2] * 0.7,
                        1.0,
                    ];
                }

                curr_points.push(molnova_render::cartoon::CartoonPoint {
                    pos: [
                        res.ca_pos[0] as f32,
                        res.ca_pos[1] as f32,
                        res.ca_pos[2] as f32,
                    ],
                    structure,
                    is_sheet_end,
                    color: base_col,
                });

                if res.break_to_next || i + 1 == n {
                    if curr_points.len() >= 2 {
                        all_segments.push(molnova_render::cartoon::CartoonSegment {
                            points: std::mem::take(&mut curr_points),
                        });
                    } else {
                        curr_points.clear();
                    }
                }
            }
        }
    }

    if all_segments.is_empty() {
        return None;
    }
    let mut mesh = molnova_render::cartoon::build_cartoon_mesh(&all_segments);
    if mesh.is_empty() {
        None
    } else {
        mesh.upload(device);
        Some(mesh)
    }
}

/// Reorder a visual layer from `from` index to `to` index safely (for drag-and-drop and ↑/↓ controls).
pub fn reorder_layer(layers: &mut Vec<VisualLayer>, from: usize, to: usize) -> bool {
    if from == to || from >= layers.len() || to >= layers.len() {
        return false;
    }
    let item = layers.remove(from);
    layers.insert(to, item);
    true
}

#[cfg(test)]
mod layer_reorder_tests {
    use super::*;

    #[test]
    fn reorder_layer_moves_elements_and_guards_bounds() {
        let mut layers = vec![
            VisualLayer { name: "A".into(), ..Default::default() },
            VisualLayer { name: "B".into(), ..Default::default() },
            VisualLayer { name: "C".into(), ..Default::default() },
        ];
        assert!(reorder_layer(&mut layers, 0, 2));
        let names: Vec<&str> = layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, vec!["B", "C", "A"]);

        assert!(reorder_layer(&mut layers, 2, 0));
        let names2: Vec<&str> = layers.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names2, vec!["A", "B", "C"]);

        assert!(!reorder_layer(&mut layers, 1, 1));
        assert!(!reorder_layer(&mut layers, 5, 0));
        assert!(!reorder_layer(&mut layers, 0, 5));
    }
}
