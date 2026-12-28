//! Unified Export Center (导出中心) — 5 大类全格式科研导出工作台
//!
//! 覆盖：
//! 1. 出版级图像：PNG (含透明背景/自定义分辨率 1080p/2K/4K)、无损 300/600 DPI TIFF、SVG 矢量投影图
//! 2. 分子结构与量化输入：PDB (CRYST1+CONECT)、GRO、XYZ / ExtXYZ、MOL (V2000)、Gaussian .gjf、ORCA .inp
//! 3. 3D 网格与封面建模：Wavefront OBJ (+ 材质分组)、STL（兼容 Blender / C4D / PowerPoint 3D）
//! 4. 科学数据与论文 SI 报表：Excel CSV (UTF-8 BOM)、JSON 元数据、LaTeX / Markdown 统计汇总表
//! 5. 可复现场景脚本：VMD-Tcl 复现脚本 (.tcl)

use crate::theme::{studio_card, unconfined_window_rect};
use egui::{Color32, RichText, Vec2};
use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use molnova_render::camera::Camera;
use std::collections::BTreeSet;

pub use crate::export_formats::*;

/// 导出中心五大分类标签
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportCategory {
    #[default]
    Image,
    Structure,
    Mesh3D,
    DataReport,
    Script,
}

impl ExportCategory {
    pub const ALL: [Self; 5] = [
        Self::Image,
        Self::Structure,
        Self::Mesh3D,
        Self::DataReport,
        Self::Script,
    ];

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::Image, true) => "出版级图像",
            (Self::Image, false) => "Images",
            (Self::Structure, true) => "结构 / 量化输入",
            (Self::Structure, false) => "Structures / QC",
            (Self::Mesh3D, true) => "3D 网格 (Blender)",
            (Self::Mesh3D, false) => "3D Mesh",
            (Self::DataReport, true) => "数据 / 论文 SI",
            (Self::DataReport, false) => "Data / SI",
            (Self::Script, true) => "复现脚本 (Tcl)",
            (Self::Script, false) => "Scripts (Tcl)",
        }
    }
}

/// 导出原子范围过滤
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportAtomScope {
    #[default]
    VisibleOnly,
    AllAtoms,
    SelectedOnly,
}

impl ExportAtomScope {
    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::VisibleOnly, true) => "仅当前可见原子",
            (Self::VisibleOnly, false) => "Visible Atoms",
            (Self::AllAtoms, true) => "全部原子",
            (Self::AllAtoms, false) => "All Atoms",
            (Self::SelectedOnly, true) => "仅当前选中原子",
            (Self::SelectedOnly, false) => "Selected Atoms",
        }
    }
}

/// 导出中心窗口状态
#[derive(Debug, Clone)]
pub struct ExportStudioState {
    pub open: bool,
    pub category: ExportCategory,
    pub scope: ExportAtomScope,
    // 图像参数
    pub img_width: u32,
    pub img_height: u32,
    pub img_dpi: u32,
    pub transparent_bg: bool,
    // 离线路径追踪参数 (WGSL Compute BVH)
    pub pt_spp: u32,
    pub pt_bounces: u32,
    pub pt_dof: f32,
    // 量化输入参数
    pub qc_route: String,
    pub qc_nproc: u32,
    pub qc_mem_gb: u32,
    pub qc_charge: i32,
    pub qc_mult: u32,
    pub orca_header: String,
    // 3D 网格参数
    pub mesh_subdiv: u8,
    pub mesh_include_bonds: bool,
    // 状态消息
    pub last_status: Option<String>,
}

impl Default for ExportStudioState {
    fn default() -> Self {
        Self {
            open: false,
            category: ExportCategory::Image,
            scope: ExportAtomScope::VisibleOnly,
            img_width: 1920,
            img_height: 1080,
            img_dpi: 300,
            transparent_bg: false,
            pt_spp: 64,
            pt_bounces: 2,
            pt_dof: 0.0,
            qc_route: "#p B3LYP/6-31G(d,p) em=gd3bj".to_string(),
            qc_nproc: 16,
            qc_mem_gb: 32,
            qc_charge: 0,
            qc_mult: 1,
            orca_header: "! B3LYP D3BJ def2-SVP TightSCF".to_string(),
            mesh_subdiv: 1,
            mesh_include_bonds: true,
            last_status: None,
        }
    }
}

/// 导出中心触发的动作（交由 AppState / lib.rs 执行文件对话框或 GPU 离屏渲染）
#[derive(Debug, Clone)]
pub enum ExportAction {
    /// 触发 GPU 离屏渲染并保存 PNG
    RenderPng {
        width: u32,
        height: u32,
        transparent_bg: bool,
    },
    /// 触发 GPU 离屏渲染并保存无损 300/600 DPI TIFF
    RenderTiff {
        width: u32,
        height: u32,
        dpi: u32,
        transparent_bg: bool,
    },
    /// 触发纯 WGSL `@compute` BVH 离线路径追踪并保存 300/600 DPI PNG
    RenderPathTracePng {
        width: u32,
        height: u32,
        dpi: u32,
        spp: u32,
        bounces: u32,
        dof_aperture: f32,
        transparent_bg: bool,
    },
    /// 直接通过原生保存对话框写入文本内容
    SaveTextFile {
        title: String,
        default_name: String,
        filter_label: String,
        extension: String,
        content: String,
    },
}

/// 根据用户选择的范围提取原子索引列表
pub fn collect_export_indices(
    mol: &Molecule,
    scope: ExportAtomScope,
    selection: &SelectionSet,
    hidden_atoms: &BTreeSet<AtomId>,
) -> Vec<usize> {
    let n = mol.atoms.len();
    match scope {
        ExportAtomScope::AllAtoms => (0..n).collect(),
        ExportAtomScope::VisibleOnly => (0..n)
            .filter(|&i| !hidden_atoms.contains(&AtomId(i as u32)))
            .collect(),
        ExportAtomScope::SelectedOnly => (0..n)
            .filter(|&i| selection.is_selected(AtomId(i as u32)))
            .collect(),
    }
}

/// 渲染统一「导出中心」浮动工作台窗口
#[allow(clippy::too_many_arguments)]
pub fn ui_export_studio_window(
    ctx: &egui::Context,
    state: &mut ExportStudioState,
    mol: Option<&Molecule>,
    mol_name: &str,
    camera: &Camera,
    selection: &SelectionSet,
    hidden_atoms: &BTreeSet<AtomId>,
    tcl_snapshot: &str,
    scene_v1_snapshot: &str,
    dark: bool,
    zh: bool,
) -> Option<ExportAction> {
    if !state.open {
        return None;
    }

    let mut action: Option<ExportAction> = None;
    let mut is_open = state.open;

    let default_sz = crate::theme::adaptive_window_size(ctx, 660.0, 520.0, 360.0, 280.0);
    egui::Window::new(if zh {
        "MolNova 统一导出中心 · 图像 / 结构 / 量化 / 3D网格 / 数据 / 脚本"
    } else {
        "MolNova Export Center · Images / Structures / QC / 3D Mesh / Data / Tcl"
    })
    .id(egui::Id::from(egui::ViewportId::from_hash_of(
        "molnova_export_center_win",
    )))
    .open(&mut is_open)
    .resizable(true)
    .collapsible(true)
    .constrain_to(unconfined_window_rect(ctx))
    .default_pos(crate::theme::centered_window_pos(ctx, default_sz.x, default_sz.y))
    .default_size(default_sz)
    .min_size(Vec2::new(360.0, 280.0))
    .show(ctx, |ui| {
        // 顶部分类标签栏
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
            for cat in ExportCategory::ALL {
                let active = state.category == cat;
                if ui
                    .selectable_label(active, RichText::new(cat.label(zh)).strong())
                    .clicked()
                {
                    state.category = cat;
                }
            }
        });
        ui.separator();

        // 范围提示条
        let indices = mol
            .map(|m| collect_export_indices(m, state.scope, selection, hidden_atoms))
            .unwrap_or_default();
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(if zh { "导出范围:" } else { "Scope:" }).strong());
            for sc in [
                ExportAtomScope::VisibleOnly,
                ExportAtomScope::AllAtoms,
                ExportAtomScope::SelectedOnly,
            ] {
                if ui
                    .selectable_label(state.scope == sc, sc.label(zh))
                    .clicked()
                {
                    state.scope = sc;
                }
            }
            ui.label(
                RichText::new(if zh {
                    format!("（当前匹配 {} 个原子）", indices.len())
                } else {
                    format!("({} atoms)", indices.len())
                })
                .small()
                .color(Color32::from_rgb(56, 189, 248)),
            );
        });
        ui.add_space(6.0);

        egui::ScrollArea::vertical()
            .id_salt("export_center_body_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| match state.category {
                ExportCategory::Image => {
                    studio_card(
                        ui,
                        dark,
                        Some(if zh {
                            "1. 高分辨率出版级光栅图 (PNG / 无损 300–600 DPI TIFF)"
                        } else {
                            "1. Publication Raster Images (PNG / 300–600 DPI TIFF)"
                        }),
                        |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(if zh { "预设分辨率:" } else { "Presets:" });
                                for (lbl, w, h) in [
                                    ("1080p (1920×1080)", 1920, 1080),
                                    ("2K (2560×1440)", 2560, 1440),
                                    ("4K (3840×2160)", 3840, 2160),
                                    ("方形封面 (2048×2048)", 2048, 2048),
                                ] {
                                    if ui.small_button(lbl).clicked() {
                                        state.img_width = w;
                                        state.img_height = h;
                                    }
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label(if zh { "宽:" } else { "W:" });
                                ui.add(
                                    egui::DragValue::new(&mut state.img_width)
                                        .range(320..=7680)
                                        .speed(16),
                                );
                                ui.label(if zh { "高:" } else { "H:" });
                                ui.add(
                                    egui::DragValue::new(&mut state.img_height)
                                        .range(240..=4320)
                                        .speed(16),
                                );
                                ui.label("DPI:");
                                for d in [150u32, 300, 600] {
                                    if ui
                                        .selectable_label(state.img_dpi == d, format!("{d}"))
                                        .clicked()
                                    {
                                        state.img_dpi = d;
                                    }
                                }
                                ui.checkbox(
                                    &mut state.transparent_bg,
                                    if zh { "透明背景 (Alpha)" } else { "Transparent Alpha" },
                                );
                            });
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .button(if zh { "导出高清 PNG..." } else { "Export PNG..." })
                                    .clicked()
                                {
                                    action = Some(ExportAction::RenderPng {
                                        width: state.img_width,
                                        height: state.img_height,
                                        transparent_bg: state.transparent_bg,
                                    });
                                }
                                if ui
                                    .button(if zh {
                                        format!("导出无损 {} DPI TIFF (期刊投稿)...", state.img_dpi)
                                    } else {
                                        format!("Export {} DPI TIFF...", state.img_dpi)
                                    })
                                    .clicked()
                                {
                                    action = Some(ExportAction::RenderTiff {
                                        width: state.img_width,
                                        height: state.img_height,
                                        dpi: state.img_dpi,
                                        transparent_bg: state.transparent_bg,
                                    });
                                }
                            });
                            ui.separator();
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(if zh {
                                        "WGSL Compute BVH 离线光追 (柔和投影 + 2-Bounce GI):"
                                    } else {
                                        "WGSL Compute BVH Path Tracer (Soft Shadows + GI):"
                                    })
                                    .small()
                                    .strong(),
                                );
                                ui.label("SPP:");
                                for spp in [32u32, 64, 128] {
                                    if ui
                                        .selectable_label(state.pt_spp == spp, format!("{spp}"))
                                        .clicked()
                                    {
                                        state.pt_spp = spp;
                                    }
                                }
                                ui.label(if zh { "景深:" } else { "DoF:" });
                                ui.add(
                                    egui::DragValue::new(&mut state.pt_dof)
                                        .range(0.0..=2.0)
                                        .speed(0.02)
                                        .suffix(" Å"),
                                );
                                if ui
                                    .button(if zh {
                                        format!("★ 路径追踪导出 PNG ({} SPP)...", state.pt_spp)
                                    } else {
                                        format!("★ Path Trace PNG ({} SPP)...", state.pt_spp)
                                    })
                                    .clicked()
                                {
                                    action = Some(ExportAction::RenderPathTracePng {
                                        width: state.img_width,
                                        height: state.img_height,
                                        dpi: state.img_dpi,
                                        spp: state.pt_spp,
                                        bounces: state.pt_bounces,
                                        dof_aperture: state.pt_dof,
                                        transparent_bg: state.transparent_bg,
                                    });
                                }
                            });
                        },
                    );
                    ui.add_space(8.0);
                    studio_card(
                        ui,
                        dark,
                        Some(if zh {
                            "2. 矢量 2D 投影图 (SVG — 可导入 Illustrator / Inkscape 无损缩放)"
                        } else {
                            "2. Vector 2D Projection (SVG)"
                        }),
                        |ui| {
                            ui.label(
                                RichText::new(if zh {
                                    "按当前 3D 相机视角将原子与化学键投影为干净的矢量 SVG（大体系自动限制前 6,000 个可见原子以保持轻量化）。"
                                } else {
                                    "Projects current camera view to crisp vector SVG (capped at 6,000 visible atoms)."
                                })
                                .small(),
                            );
                            if ui
                                .add_enabled(
                                    mol.is_some() && !indices.is_empty(),
                                    egui::Button::new(if zh {
                                        "导出矢量 SVG..."
                                    } else {
                                        "Export Vector SVG..."
                                    }),
                                )
                                .clicked()
                                && let Some(m) = mol
                            {
                                let svg = format_molecule_svg(
                                    m,
                                    &indices,
                                    camera,
                                    state.img_width.min(1920),
                                    state.img_height.min(1440),
                                    state.transparent_bg,
                                );
                                action = Some(ExportAction::SaveTextFile {
                                    title: "导出矢量 SVG".to_string(),
                                    default_name: format!("{}_view.svg", sanitize_stem(mol_name)),
                                    filter_label: "SVG Vector".to_string(),
                                    extension: "svg".to_string(),
                                    content: svg,
                                });
                            }
                        },
                    );
                }

                ExportCategory::Structure => {
                    studio_card(
                        ui,
                        dark,
                        Some(if zh {
                            "1. 通用分子结构与拓扑格式 (PDB / GRO / XYZ / ExtXYZ / MOL V2000)"
                        } else {
                            "1. Molecular Structure Formats (PDB / GRO / XYZ / ExtXYZ / MOL)"
                        }),
                        |ui| {
                            let enabled = mol.is_some() && !indices.is_empty();
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 PDB (.pdb)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 PDB 结构".to_string(),
                                        default_name: format!("{}.pdb", sanitize_stem(mol_name)),
                                        filter_label: "PDB Structure".to_string(),
                                        extension: "pdb".to_string(),
                                        content: format_pdb(m, &indices),
                                    });
                                }
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 GROMACS (.gro)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 GRO 结构".to_string(),
                                        default_name: format!("{}.gro", sanitize_stem(mol_name)),
                                        filter_label: "GROMACS GRO".to_string(),
                                        extension: "gro".to_string(),
                                        content: format_gro(m, &indices, mol_name),
                                    });
                                }
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 XYZ (.xyz)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 XYZ 结构".to_string(),
                                        default_name: format!("{}.xyz", sanitize_stem(mol_name)),
                                        filter_label: "XYZ Coordinates".to_string(),
                                        extension: "xyz".to_string(),
                                        content: format_xyz(m, &indices, false),
                                    });
                                }
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 ExtXYZ (.extxyz)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 ExtXYZ 结构".to_string(),
                                        default_name: format!("{}.extxyz", sanitize_stem(mol_name)),
                                        filter_label: "Extended XYZ".to_string(),
                                        extension: "extxyz".to_string(),
                                        content: format_xyz(m, &indices, true),
                                    });
                                }
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 MOL/SDF (.mol)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 MOL V2000".to_string(),
                                        default_name: format!("{}.mol", sanitize_stem(mol_name)),
                                        filter_label: "MDL MOL V2000".to_string(),
                                        extension: "mol".to_string(),
                                        content: format_mol_v2000(m, &indices, mol_name),
                                    });
                                }
                            });
                        },
                    );
                    ui.add_space(8.0);
                    studio_card(
                        ui,
                        dark,
                        Some(if zh {
                            "2. 量子化学计算输入文件 (Gaussian 16 .gjf / ORCA .inp)"
                        } else {
                            "2. Quantum Chemistry Input Files (Gaussian .gjf / ORCA .inp)"
                        }),
                        |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label("G16 Route:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.qc_route)
                                        .desired_width((ui.available_width() - 80.0).clamp(160.0, 380.0)),
                                );
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label("ORCA:");
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.orca_header)
                                        .desired_width((ui.available_width() - 80.0).clamp(160.0, 380.0)),
                                );
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.label(if zh { "核数:" } else { "Cores:" });
                                ui.add(egui::DragValue::new(&mut state.qc_nproc).range(1..=256));
                                ui.label(if zh { "内存(GB):" } else { "Mem(GB):" });
                                ui.add(egui::DragValue::new(&mut state.qc_mem_gb).range(1..=512));
                                ui.label(if zh { "电荷:" } else { "Charge:" });
                                ui.add(egui::DragValue::new(&mut state.qc_charge).range(-10..=10));
                                ui.label(if zh { "多重度:" } else { "Mult:" });
                                ui.add(egui::DragValue::new(&mut state.qc_mult).range(1..=11));
                            });
                            ui.add_space(4.0);
                            let enabled = mol.is_some() && !indices.is_empty();
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 Gaussian (.gjf)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 Gaussian 16 输入文件".to_string(),
                                        default_name: format!("{}.gjf", sanitize_stem(mol_name)),
                                        filter_label: "Gaussian Input".to_string(),
                                        extension: "gjf".to_string(),
                                        content: format_gaussian_gjf(m, &indices, state, mol_name),
                                    });
                                }
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 ORCA (.inp)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 ORCA 输入文件".to_string(),
                                        default_name: format!("{}.inp", sanitize_stem(mol_name)),
                                        filter_label: "ORCA Input".to_string(),
                                        extension: "inp".to_string(),
                                        content: format_orca_inp(m, &indices, state),
                                    });
                                }
                            });
                        },
                    );
                }

                ExportCategory::Mesh3D => {
                    studio_card(
                        ui,
                        dark,
                        Some(if zh {
                            "3D 几何网格导出 (Wavefront OBJ / STL — 用于 Blender / C4D / PPT 3D 封面)"
                        } else {
                            "3D Geometry Mesh Export (OBJ / STL for Blender / C4D / 3D Print)"
                        }),
                        |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(if zh { "球体细分层级:" } else { "Sphere Detail:" });
                                for (lbl, lv) in [("低 (快)", 0u8), ("中 (推荐)", 1u8)] {
                                    if ui
                                        .selectable_label(state.mesh_subdiv == lv, lbl)
                                        .clicked()
                                    {
                                        state.mesh_subdiv = lv;
                                    }
                                }
                                ui.checkbox(
                                    &mut state.mesh_include_bonds,
                                    if zh { "包含化学键圆柱" } else { "Include Bond Cylinders" },
                                );
                            });
                            ui.label(
                                RichText::new(if zh {
                                    "提示：导出前可通过「仅当前选中原子」筛选目标分子或 Dimer，避免单文件网格过大（上限 2,500 原子）。"
                                } else {
                                    "Tip: Use 'Selected Atoms' scope for crisp single-molecule or dimer Blender meshes (capped at 2,500 atoms)."
                                })
                                .small()
                                .weak(),
                            );
                            ui.add_space(4.0);
                            let enabled = mol.is_some() && !indices.is_empty();
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 Wavefront OBJ (.obj)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 3D OBJ 网格".to_string(),
                                        default_name: format!("{}_mesh.obj", sanitize_stem(mol_name)),
                                        filter_label: "Wavefront OBJ".to_string(),
                                        extension: "obj".to_string(),
                                        content: format_mesh_obj(
                                            m,
                                            &indices,
                                            state.mesh_subdiv,
                                            state.mesh_include_bonds,
                                        ),
                                    });
                                }
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 ASCII STL (.stl)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 3D STL 网格".to_string(),
                                        default_name: format!("{}_mesh.stl", sanitize_stem(mol_name)),
                                        filter_label: "STL 3D Mesh".to_string(),
                                        extension: "stl".to_string(),
                                        content: format_mesh_stl(
                                            m,
                                            &indices,
                                            state.mesh_subdiv,
                                            state.mesh_include_bonds,
                                        ),
                                    });
                                }
                            });
                        },
                    );
                }

                ExportCategory::DataReport => {
                    studio_card(
                        ui,
                        dark,
                        Some(if zh {
                            "体系组分统计与论文 SI 报表 (Excel CSV / JSON / LaTeX / Markdown)"
                        } else {
                            "System Summary & Paper SI Tables (CSV / JSON / LaTeX / Markdown)"
                        }),
                        |ui| {
                            let enabled = mol.is_some() && !indices.is_empty();
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 Excel CSV (.csv)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出体系元素与残基统计 CSV".to_string(),
                                        default_name: format!("{}_summary.csv", sanitize_stem(mol_name)),
                                        filter_label: "CSV Spreadsheet".to_string(),
                                        extension: "csv".to_string(),
                                        content: format_summary_csv(m, &indices, mol_name),
                                    });
                                }
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 JSON (.json)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出结构统计 JSON".to_string(),
                                        default_name: format!("{}_summary.json", sanitize_stem(mol_name)),
                                        filter_label: "JSON".to_string(),
                                        extension: "json".to_string(),
                                        content: format_summary_json(m, &indices, mol_name),
                                    });
                                }
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 LaTeX 论文表 (.tex)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 LaTeX SI 汇总表".to_string(),
                                        default_name: format!("{}_table.tex", sanitize_stem(mol_name)),
                                        filter_label: "LaTeX Table".to_string(),
                                        extension: "tex".to_string(),
                                        content: format_summary_latex(m, &indices, mol_name),
                                    });
                                }
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出离线交互 3D HTML (.html)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出离线交互式 3D HTML".to_string(),
                                        default_name: format!("{}_interactive_3d.html", sanitize_stem(mol_name)),
                                        filter_label: "Interactive 3D HTML".to_string(),
                                        extension: "html".to_string(),
                                        content: format_offline_3d_html(m, &indices, mol_name),
                                    });
                                }
                                if ui
                                    .add_enabled(enabled, egui::Button::new("导出 Markdown (.md)..."))
                                    .clicked()
                                    && let Some(m) = mol
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 Markdown 报告".to_string(),
                                        default_name: format!("{}_summary.md", sanitize_stem(mol_name)),
                                        filter_label: "Markdown".to_string(),
                                        extension: "md".to_string(),
                                        content: format_summary_markdown(m, &indices, mol_name),
                                    });
                                }
                            });
                        },
                    );
                }

                ExportCategory::Script => {
                    studio_card(
                        ui,
                        dark,
                        Some(if zh {
                            "当前场景完整 VMD-Tcl 可复现脚本预览与导出 (.tcl)"
                        } else {
                            "Reproducible Scene VMD-Tcl Script Export (.tcl)"
                        }),
                        |ui| {
                            ui.label(
                                RichText::new(if zh {
                                    "以下脚本忠实记录了当前渲染样式、隐藏氢原子、投影方式、图层颜色与透明度，可在 MolNova 控制台或 VMD 中一键复现与手工微调："
                                } else {
                                    "Faithfully captures current style, layers, colors, opacity, and projection for reproducible editing:"
                                })
                                .small(),
                            );
                            let mut preview = tcl_snapshot.to_string();
                            egui::ScrollArea::vertical()
                                .id_salt("export_tcl_preview_scroll")
                                .max_height(210.0)
                                .show(ui, |ui| {
                                    ui.add_sized(
                                        [ui.available_width(), 200.0],
                                        egui::TextEdit::multiline(&mut preview)
                                            .font(egui::TextStyle::Monospace)
                                            .interactive(false),
                                    );
                                });
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .button(if zh {
                                        "保存为 VMD-Tcl 复现脚本 (.tcl)..."
                                    } else {
                                        "Save VMD-Tcl Script (.tcl)..."
                                    })
                                    .clicked()
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 VMD-Tcl 复现脚本".to_string(),
                                        default_name: format!("{}_scene.tcl", sanitize_stem(mol_name)),
                                        filter_label: "VMD-Tcl Script".to_string(),
                                        extension: "tcl".to_string(),
                                        content: tcl_snapshot.to_string(),
                                    });
                                }
                                if ui
                                    .button(if zh {
                                        "导出生态场景契约 (molnova.scene.v1 .json)..."
                                    } else {
                                        "Export Ecosystem Scene (molnova.scene.v1 .json)..."
                                    })
                                    .clicked()
                                {
                                    action = Some(ExportAction::SaveTextFile {
                                        title: "导出 molnova.scene.v1 场景清单".to_string(),
                                        default_name: format!("{}_molnova_scene.json", sanitize_stem(mol_name)),
                                        filter_label: "MolNova Scene v1 JSON".to_string(),
                                        extension: "json".to_string(),
                                        content: scene_v1_snapshot.to_string(),
                                    });
                                }
                            });
                        },
                    );
                }
            });

        if let Some(ref st) = state.last_status {
            ui.add_space(6.0);
            ui.colored_label(Color32::from_rgb(74, 222, 128), st);
        }
    });

    state.open = is_open;
    action
}

