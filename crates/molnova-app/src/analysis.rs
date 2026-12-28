//! VMD-Grade Scientific Analysis Workbench — MD 轨迹分析 (RMSD/RMSF)、Dimer/团簇提取与 PBC 解缠导出 (XYZ/PDB/GJF)、
//! 径向分布函数 RDF g(r) 与 GROMACS XVG 曲线绘图工作台

use egui::{Color32, CornerRadius, RichText, Stroke, Vec2};
use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_science::trajectory::TrajectoryCache;
use molnova_science::trajectory_analysis::{RmsdSeriesReport, RmsfReport};
use molnova_science::xvg::XvgDataset;
use std::collections::BTreeSet;
use std::path::PathBuf;

/// 分析工作台子标签页
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnalysisSubTab {
    #[default]
    Dimer,
    QcSurface,
    Trajectory,
    RdfXvg,
    Osc,
}

/// RMSD/RMSF 原子子集选择策略
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MdAtomScope {
    #[default]
    HeavyAtoms,
    AllAtoms,
    SelectedAtoms,
}

/// Dimer 提取结果条目
#[derive(Debug, Clone)]
pub struct DimerCandidate {
    pub seed_res_idx: u32,
    pub seed_label: String,
    pub partner_res_idx: u32,
    pub partner_label: String,
    /// 最小原子间距离（Å，含 PBC 最小镜像）
    pub min_distance_ang: f64,
    /// 质心/几何中心距离（Å，含 PBC 最小镜像）
    pub com_distance_ang: f64,
    /// 截断距离内的近接触原子对数
    pub contact_pairs: usize,
    /// 合并后 Dimer 总原子数
    pub total_atoms: usize,
    /// 种子分子原始原子索引
    pub seed_atoms: Vec<usize>,
    /// 邻居分子原始原子索引
    pub partner_atoms: Vec<usize>,
    /// 将邻居分子平移到相对种子分子的最小镜像位移向量（Å）
    pub partner_pbc_shift: [f64; 3],
}

/// 径向分布函数 RDF g(r) 结果
#[derive(Debug, Clone)]
pub struct RdfReport {
    pub r_angstrom: Vec<f64>,
    pub g_r: Vec<f64>,
    pub group_a_count: usize,
    pub group_b_count: usize,
    pub peak_r: f64,
    pub peak_g: f64,
    pub used_pbc: bool,
    pub volume_ang3: f64,
}

/// Dimer 导出格式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DimerExportFormat {
    Xyz,
    Pdb,
    GaussianGjf,
}

impl DimerExportFormat {
    pub const fn ext(self) -> &'static str {
        match self {
            Self::Xyz => "xyz",
            Self::Pdb => "pdb",
            Self::GaussianGjf => "gjf",
        }
    }
}

/// 分析面板向外发出的交互动作（由 AppState/WindowApp 统一执行）
#[derive(Debug, Default)]
pub struct AnalysisAction {
    pub request_open_trajectory: bool,
    pub request_open_xvg: bool,
    pub focus_dimer_atoms: Option<Vec<usize>>,
    pub restore_all_visibility: bool,
    pub export_dimer: Option<(usize, DimerExportFormat)>,
    pub export_csv_content: Option<String>,
    pub status_message: Option<String>,
}

/// 科学分析工作台完整状态
#[derive(Debug, Clone)]
pub struct AnalysisWorkbench {
    pub sub_tab: AnalysisSubTab,

    // --- 1. MD 轨迹 & RMSD/RMSF ---
    pub trajectory_path: Option<PathBuf>,
    pub md_scope: MdAtomScope,
    pub md_align_kabsch: bool,
    pub md_ref_frame: usize,
    pub md_max_atoms_cap: usize,
    pub rmsd_report: Option<RmsdSeriesReport>,
    pub rmsf_report: Option<RmsfReport>,
    pub md_error: Option<String>,

    // --- 2. Dimer / 邻居团簇提取 ---
    pub dimer_seed_res_idx: usize,
    pub dimer_partner_filter: String,
    pub dimer_cutoff_ang: f32,
    pub dimer_use_pbc: bool,
    pub dimer_heavy_only_dist: bool,
    pub dimer_max_results: usize,
    pub dimer_results: Vec<DimerCandidate>,
    pub active_dimer_index: Option<usize>,
    pub gjf_route_card: String,
    pub gjf_charge: i32,
    pub gjf_multiplicity: i32,
    pub dimer_status: Option<String>,

    // --- 3. RDF g(r) & XVG 曲线 ---
    pub rdf_group_a_expr: String,
    pub rdf_group_b_expr: String,
    pub rdf_rmax_ang: f32,
    pub rdf_dr_ang: f32,
    pub rdf_use_pbc: bool,
    pub rdf_report: Option<RdfReport>,
    pub rdf_error: Option<String>,
    pub xvg_path: Option<PathBuf>,
    pub xvg_dataset: Option<XvgDataset>,
    pub xvg_error: Option<String>,
}

impl Default for AnalysisWorkbench {
    fn default() -> Self {
        Self {
            sub_tab: AnalysisSubTab::Dimer,
            trajectory_path: None,
            md_scope: MdAtomScope::HeavyAtoms,
            md_align_kabsch: true,
            md_ref_frame: 0,
            md_max_atoms_cap: 4000,
            rmsd_report: None,
            rmsf_report: None,
            md_error: None,
            dimer_seed_res_idx: 0,
            dimer_partner_filter: String::new(),
            dimer_cutoff_ang: 4.5,
            dimer_use_pbc: true,
            dimer_heavy_only_dist: true,
            dimer_max_results: 30,
            dimer_results: Vec::new(),
            active_dimer_index: None,
            gjf_route_card: "#p wB97XD/6-31G(d,p) EmpiricalDispersion=GD3BJ".to_string(),
            gjf_charge: 0,
            gjf_multiplicity: 1,
            dimer_status: None,
            rdf_group_a_expr: "element S".to_string(),
            rdf_group_b_expr: "element F Cl".to_string(),
            rdf_rmax_ang: 12.0,
            rdf_dr_ang: 0.2,
            rdf_use_pbc: true,
            rdf_report: None,
            rdf_error: None,
            xvg_path: None,
            xvg_dataset: None,
            xvg_error: None,
        }
    }
}

pub use crate::analysis_compute::*;

impl AnalysisWorkbench {
    /// 可复用的 Dimer 扫描与 PBC 解缠导出卡片
    pub fn ui_dimer_section(
        &mut self,
        ui: &mut egui::Ui,
        mol: &Molecule,
        dark_mode: bool,
        zh: bool,
    ) -> AnalysisAction {
        let mut action = AnalysisAction::default();
        let accent = if dark_mode {
            Color32::from_rgb(56, 189, 248)
        } else {
            Color32::from_rgb(37, 99, 235)
        };
        let muted = if dark_mode {
            Color32::from_rgb(138, 154, 180)
        } else {
            Color32::from_rgb(100, 116, 139)
        };
        crate::theme::studio_card(
            ui,
            dark_mode,
            Some(if zh {
                "单分子种子 Dimer 提取 (XYZ / PDB / GJF)"
            } else {
                "Single-Seed Dimer Extractor"
            }),
            |ui| {
                if mol.residues.is_empty() {
                    ui.label(RichText::new("当前结构缺少残基信息").color(muted));
                    return;
                }
                let max_res = mol.residues.len().saturating_sub(1);
                self.dimer_seed_res_idx = self.dimer_seed_res_idx.min(max_res);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if zh { "种子残基:" } else { "Seed:" }).small());
                    ui.add(egui::DragValue::new(&mut self.dimer_seed_res_idx).range(0..=max_res));
                    ui.label(RichText::new(if zh { "邻居:" } else { "Filter:" }).small());
                    ui.add(
                        egui::TextEdit::singleline(&mut self.dimer_partner_filter)
                            .hint_text("ACC / DON / 留空")
                            .desired_width(90.0),
                    );
                });
                ui.add(
                    egui::Slider::new(&mut self.dimer_cutoff_ang, 2.0..=12.0)
                        .text(if zh { "截断 Å" } else { "Cutoff Å" }),
                );
                if ui.button(if zh { "扫描当前种子 Dimer" } else { "Scan Seed Dimers" }).clicked() {
                    match scan_dimers(
                        mol,
                        self.dimer_seed_res_idx as u32,
                        self.dimer_cutoff_ang as f64,
                        &self.dimer_partner_filter,
                        self.dimer_use_pbc,
                        self.dimer_heavy_only_dist,
                        self.dimer_max_results,
                    ) {
                        Ok(list) => {
                            self.dimer_status = Some(format!("找到 {} 组近邻 Dimer", list.len()));
                            self.dimer_results = list;
                            self.active_dimer_index = None;
                        }
                        Err(e) => self.dimer_status = Some(e),
                    }
                }
                if let Some(ref st) = self.dimer_status {
                    ui.label(RichText::new(st).small().color(accent));
                }
                if !self.dimer_results.is_empty() {
                    egui::ScrollArea::vertical()
                        .id_salt("reusable_dimer_results_scroll")
                        .max_height(180.0)
                        .show(ui, |ui| {
                            for (idx, d) in self.dimer_results.iter().enumerate() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "#{:02} {}↔{} d={:.2}Å",
                                            idx + 1,
                                            d.seed_label,
                                            d.partner_label,
                                            d.min_distance_ang
                                        ))
                                        .small(),
                                    );
                                    if ui.small_button(if zh { "聚焦" } else { "Focus" }).clicked() {
                                        let mut all = d.seed_atoms.clone();
                                        all.extend_from_slice(&d.partner_atoms);
                                        action.focus_dimer_atoms = Some(all);
                                        self.active_dimer_index = Some(idx);
                                    }
                                    if ui.small_button("XYZ").clicked() {
                                        action.export_dimer = Some((idx, DimerExportFormat::Xyz));
                                    }
                                    if ui.small_button("GJF").clicked() {
                                        action.export_dimer = Some((idx, DimerExportFormat::GaussianGjf));
                                    }
                                });
                            }
                        });
                }
            },
        );
        action
    }

    /// 可复用的 GROMACS .xvg 曲线卡片
    pub fn ui_xvg_card(
        &mut self,
        ui: &mut egui::Ui,
        dark_mode: bool,
        zh: bool,
    ) -> AnalysisAction {
        let mut action = AnalysisAction::default();
        let muted = if dark_mode {
            Color32::from_rgb(138, 154, 180)
        } else {
            Color32::from_rgb(100, 116, 139)
        };
        crate::theme::studio_card(
            ui,
            dark_mode,
            Some(if zh {
                "GROMACS .xvg 曲线分析与导出"
            } else {
                "GROMACS .xvg Curve Viewer"
            }),
            |ui| {
                if ui
                    .button(if zh { "打开 .xvg 文件..." } else { "Open .xvg File..." })
                    .clicked()
                {
                    action.request_open_xvg = true;
                }
                if let Some(ref e) = self.xvg_error {
                    ui.colored_label(Color32::from_rgb(248, 113, 113), e);
                }
                if let Some(ref ds) = self.xvg_dataset {
                    let palette = [
                        Color32::from_rgb(56, 189, 248),
                        Color32::from_rgb(249, 115, 22),
                        Color32::from_rgb(74, 222, 128),
                        Color32::from_rgb(192, 132, 252),
                    ];
                    let plot_series: Vec<(&str, Color32, &[f64], &[f64])> = ds
                        .series
                        .iter()
                        .enumerate()
                        .take(4)
                        .map(|(i, s)| {
                            (
                                s.legend.as_str(),
                                palette[i % palette.len()],
                                ds.x_values.as_slice(),
                                s.values.as_slice(),
                            )
                        })
                        .collect();
                    let title = if ds.title.is_empty() {
                        "XVG Curve"
                    } else {
                        ds.title.as_str()
                    };
                    draw_2d_curve_plot(
                        ui,
                        dark_mode,
                        title,
                        &ds.x_label,
                        &ds.y_label,
                        &plot_series,
                        140.0,
                    );
                    for st in ds.series_stats().iter().take(4) {
                        ui.label(
                            RichText::new(format!(
                                "{}: 均值 {:.3} ± {:.3} (N={})",
                                st.legend, st.mean, st.std_dev, st.sample_count
                            ))
                            .monospace()
                            .size(10.5)
                            .color(muted),
                        );
                    }
                    if ui
                        .small_button(if zh { "导出 XVG CSV..." } else { "Export XVG CSV..." })
                        .clicked()
                    {
                        let mut csv = String::from("x");
                        for s in &ds.series {
                            csv.push(',');
                            csv.push_str(&s.legend.replace(',', "_"));
                        }
                        csv.push('\n');
                        for row in 0..ds.x_values.len() {
                            csv.push_str(&format!("{:.6}", ds.x_values[row]));
                            for s in &ds.series {
                                csv.push_str(&format!(",{:.6}", s.values[row]));
                            }
                            csv.push('\n');
                        }
                        action.export_csv_content = Some(csv);
                    }
                }
            },
        );
        action
    }

    /// 渲染左侧「分析」标签页下的完整 VMD 级科学分析界面
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        trajectory: &mut Option<TrajectoryCache>,
        selected_atom_id: Option<usize>,
        selection_set: &BTreeSet<AtomId>,
        osc_panel: &mut crate::panels::OscPanel,
        dark_mode: bool,
        zh: bool,
    ) -> AnalysisAction {
        let mut action = AnalysisAction::default();
        let accent = if dark_mode {
            Color32::from_rgb(56, 189, 248)
        } else {
            Color32::from_rgb(37, 99, 235)
        };
        let muted = if dark_mode {
            Color32::from_rgb(138, 154, 180)
        } else {
            Color32::from_rgb(100, 116, 139)
        };

        // 顶部分析子模块切换条
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for (tab, cn, en) in [
                (AnalysisSubTab::Dimer, "Dimer 提取", "Dimer"),
                (AnalysisSubTab::QcSurface, "轨道/ESP/RDG", "QC Cube"),
                (AnalysisSubTab::Trajectory, "MD 轨迹", "MD Traj"),
                (AnalysisSubTab::RdfXvg, "RDF / XVG", "RDF/XVG"),
                (AnalysisSubTab::Osc, "OSC 形态", "OSC"),
            ] {
                if ui
                    .selectable_label(
                        self.sub_tab == tab,
                        RichText::new(if zh { cn } else { en }).strong().small(),
                    )
                    .clicked()
                {
                    self.sub_tab = tab;
                }
            }
        });
        ui.add_space(6.0);

        match self.sub_tab {
            AnalysisSubTab::QcSurface => {
                // 由 AppState 在外层渲染 QcVolumeStudio（避免循环借用）
            }
            AnalysisSubTab::Dimer => {
                crate::theme::studio_card(
                    ui,
                    dark_mode,
                    Some(if zh {
                        "Dimer / 近邻团簇提取 (PBC 解缠导出)"
                    } else {
                        "Dimer / Neighbor Cluster Extractor"
                    }),
                    |ui| {
                        let Some(m) = mol else {
                            ui.label(
                                RichText::new(if zh {
                                    "请先打开分子或 MD 体系文件（如 .pdb / .gro）。"
                                } else {
                                    "Open a molecular structure (.pdb/.gro) first."
                                })
                                .color(muted),
                            );
                            return;
                        };
                        let res_count = m.residues.len();
                        ui.label(
                            RichText::new(format!(
                                "{}: {} | {}: {}",
                                if zh { "总分子/残基数" } else { "Residues" },
                                res_count,
                                if zh { "周期盒" } else { "PBC Box" },
                                if m.cell.is_some() {
                                    if zh { "已检测" } else { "Present" }
                                } else if zh {
                                    "无"
                                } else {
                                    "None"
                                }
                            ))
                            .small()
                            .color(muted),
                        );
                        ui.add_space(4.0);

                        // 一键拾取当前选中原子所属分子作为 Seed
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(if zh {
                                    "采用当前选中原子所在分子"
                                } else {
                                    "Use Picked Atom's Molecule"
                                })
                                .clicked()
                            {
                                let pick_idx = selected_atom_id
                                    .or_else(|| selection_set.iter().next().map(|a| a.as_usize()));
                                if let Some(ai) = pick_idx
                                    && ai < m.atoms.len()
                                {
                                    let r = m.atoms.residue_indices[ai];
                                    if r >= 0 {
                                        self.dimer_seed_res_idx = r as usize;
                                        self.dimer_status = Some(format!(
                                            "已锁定种子分子索引 #{}",
                                            self.dimer_seed_res_idx
                                        ));
                                    }
                                } else {
                                    self.dimer_status = Some(
                                        "请先在 3D 视口左键点击任意原子，或在下方直接输入残基编号"
                                            .to_string(),
                                    );
                                }
                            }
                            if ui
                                .small_button(if zh { "恢复显示全体系" } else { "Show All" })
                                .clicked()
                            {
                                action.restore_all_visibility = true;
                                self.active_dimer_index = None;
                            }
                        });

                        ui.add_space(4.0);
                        let max_res = res_count.saturating_sub(1);
                        self.dimer_seed_res_idx = self.dimer_seed_res_idx.min(max_res);
                        let seed_preview = m
                            .residues
                            .get(self.dimer_seed_res_idx as i32)
                            .map(|r| format!("{} #{}", r.res_name.trim(), r.res_seq))
                            .unwrap_or_else(|| "-".to_string());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(if zh { "种子残基:" } else { "Seed:" }).small());
                            ui.add(
                                egui::DragValue::new(&mut self.dimer_seed_res_idx)
                                    .range(0..=max_res),
                            );
                            ui.label(RichText::new(seed_preview).small().strong().color(accent));
                        });

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(if zh { "邻居筛选:" } else { "Partner:" }).small(),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut self.dimer_partner_filter)
                                    .hint_text("留空=全部, 或 ACC / DON / Y6")
                                    .desired_width((ui.available_width() - 8.0).max(80.0)),
                            );
                        });

                        ui.add(
                            egui::Slider::new(&mut self.dimer_cutoff_ang, 2.0..=12.0)
                                .text(if zh { "截断距离 Å" } else { "Cutoff Å" }),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(
                                &mut self.dimer_use_pbc,
                                if zh { "PBC 最小镜像" } else { "PBC Min-Image" },
                            );
                            ui.checkbox(
                                &mut self.dimer_heavy_only_dist,
                                if zh { "仅按重原子测距" } else { "Heavy Atoms Only" },
                            );
                        });

                        ui.add_space(4.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(if zh {
                                        "扫描近邻 Dimer 对"
                                    } else {
                                        "Scan Neighbor Dimers"
                                    })
                                    .strong(),
                                )
                                .fill(Color32::from_rgb(37, 99, 235)),
                            )
                            .clicked()
                        {
                            match scan_dimers(
                                m,
                                self.dimer_seed_res_idx as u32,
                                self.dimer_cutoff_ang as f64,
                                &self.dimer_partner_filter,
                                self.dimer_use_pbc,
                                self.dimer_heavy_only_dist,
                                self.dimer_max_results,
                            ) {
                                Ok(list) => {
                                    self.dimer_status = Some(format!(
                                        "在 {:.1} Å 内找到 {} 组近邻 Dimer（按 d_min 排序）",
                                        self.dimer_cutoff_ang,
                                        list.len()
                                    ));
                                    self.dimer_results = list;
                                    self.active_dimer_index = None;
                                }
                                Err(e) => {
                                    self.dimer_status = Some(e);
                                }
                            }
                        }

                        if let Some(ref st) = self.dimer_status {
                            ui.add_space(3.0);
                            ui.label(RichText::new(st).small().color(accent));
                        }

                        // Gaussian .gjf 头部配置折叠项
                        ui.add_space(4.0);
                        ui.collapsing(
                            if zh {
                                "Gaussian .gjf 导出模板设置"
                            } else {
                                "Gaussian .gjf Template"
                            },
                            |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.gjf_route_card)
                                        .desired_width(ui.available_width()),
                                );
                                ui.horizontal(|ui| {
                                    ui.label(if zh { "电荷:" } else { "Chg:" });
                                    ui.add(egui::DragValue::new(&mut self.gjf_charge).range(-8..=8));
                                    ui.label(if zh { "多重度:" } else { "Mult:" });
                                    ui.add(
                                        egui::DragValue::new(&mut self.gjf_multiplicity)
                                            .range(1..=9),
                                    );
                                });
                            },
                        );

                        // 结果列表（支持一键 3D 孤立聚焦 + 导出 XYZ / PDB / GJF）
                        if !self.dimer_results.is_empty() {
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical()
                                .id_salt("dimer_results_scroll")
                                .max_height(260.0)
                                .show(ui, |ui| {
                                    for (idx, d) in self.dimer_results.iter().enumerate() {
                                        let is_active = self.active_dimer_index == Some(idx);
                                        egui::Frame::NONE
                                            .fill(if is_active {
                                                Color32::from_rgba_unmultiplied(37, 99, 235, 45)
                                            } else if dark_mode {
                                                Color32::from_rgb(16, 21, 31)
                                            } else {
                                                Color32::from_rgb(241, 245, 250)
                                            })
                                            .stroke(Stroke::new(
                                                1.0,
                                                if is_active {
                                                    accent
                                                } else if dark_mode {
                                                    Color32::from_rgb(44, 58, 82)
                                                } else {
                                                    Color32::from_rgb(203, 213, 225)
                                                },
                                            ))
                                            .corner_radius(CornerRadius::same(6))
                                            .inner_margin(egui::Margin::same(6))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "#{:02}  {} ↔ {}",
                                                        idx + 1,
                                                        d.seed_label,
                                                        d.partner_label
                                                    ))
                                                    .strong()
                                                    .small(),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "d_min = {:.2} Å | d_COM = {:.2} Å | 接触 {} | {} 原子",
                                                        d.min_distance_ang,
                                                        d.com_distance_ang,
                                                        d.contact_pairs,
                                                        d.total_atoms
                                                    ))
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(muted),
                                                );
                                                ui.horizontal_wrapped(|ui| {
                                                    if ui
                                                        .small_button(if zh {
                                                            "3D 孤立聚焦"
                                                        } else {
                                                            "Isolate 3D"
                                                        })
                                                        .clicked()
                                                    {
                                                        let mut all = d.seed_atoms.clone();
                                                        all.extend_from_slice(&d.partner_atoms);
                                                        action.focus_dimer_atoms = Some(all);
                                                        self.active_dimer_index = Some(idx);
                                                    }
                                                    if ui.small_button("XYZ").clicked() {
                                                        action.export_dimer =
                                                            Some((idx, DimerExportFormat::Xyz));
                                                    }
                                                    if ui.small_button("PDB").clicked() {
                                                        action.export_dimer =
                                                            Some((idx, DimerExportFormat::Pdb));
                                                    }
                                                    if ui.small_button("Gaussian .gjf").clicked() {
                                                        action.export_dimer = Some((
                                                            idx,
                                                            DimerExportFormat::GaussianGjf,
                                                        ));
                                                    }
                                                });
                                            });
                                        ui.add_space(4.0);
                                    }
                                });
                        }
                    },
                );
            }

            AnalysisSubTab::Trajectory => {
                crate::theme::studio_card(
                    ui,
                    dark_mode,
                    Some(if zh {
                        "分子动力学轨迹加载与 RMSD / RMSF 分析"
                    } else {
                        "MD Trajectory & RMSD / RMSF"
                    }),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(if zh {
                                            "加载轨迹 (.xtc / .gro)..."
                                        } else {
                                            "Load Trajectory..."
                                        })
                                        .strong(),
                                    )
                                    .fill(Color32::from_rgb(37, 99, 235)),
                                )
                                .clicked()
                            {
                                action.request_open_trajectory = true;
                            }
                        });

                        if let Some(traj) = trajectory.as_mut() {
                            ui.add_space(4.0);
                            let fname = self
                                .trajectory_path
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .and_then(|n| n.to_str())
                                .unwrap_or("Trajectory");
                            ui.label(
                                RichText::new(format!(
                                    "{fname} · {} 帧 · {} 原子",
                                    traj.frame_count(),
                                    traj.atom_count()
                                ))
                                .small()
                                .color(accent),
                            );
                            ui.separator();

                            ui.horizontal_wrapped(|ui| {
                                for (sc, cn, en) in [
                                    (MdAtomScope::HeavyAtoms, "重原子", "Heavy"),
                                    (MdAtomScope::AllAtoms, "全部原子", "All"),
                                    (MdAtomScope::SelectedAtoms, "当前选区", "Selected"),
                                ] {
                                    if ui
                                        .selectable_label(self.md_scope == sc, if zh { cn } else { en })
                                        .clicked()
                                    {
                                        self.md_scope = sc;
                                    }
                                }
                            });

                            ui.horizontal(|ui| {
                                ui.checkbox(
                                    &mut self.md_align_kabsch,
                                    if zh { "Kabsch 刚体对齐" } else { "Kabsch Align" },
                                );
                                ui.label(RichText::new(if zh { "参考帧:" } else { "Ref:" }).small());
                                let max_f = traj.frame_count().saturating_sub(1);
                                self.md_ref_frame = self.md_ref_frame.min(max_f);
                                ui.add(egui::DragValue::new(&mut self.md_ref_frame).range(0..=max_f));
                            });

                            ui.add_space(4.0);
                            if ui
                                .button(if zh {
                                    "计算全轨迹 RMSD(t) & RMSF"
                                } else {
                                    "Compute RMSD & RMSF"
                                })
                                .clicked()
                            {
                                if let Some(m) = mol {
                                    match run_trajectory_rmsd_rmsf(
                                        m,
                                        traj,
                                        self.md_scope,
                                        selection_set,
                                        self.md_ref_frame,
                                        self.md_align_kabsch,
                                        self.md_max_atoms_cap,
                                    ) {
                                        Ok((rmsd_rep, rmsf_rep)) => {
                                            self.rmsd_report = Some(rmsd_rep);
                                            self.rmsf_report = Some(rmsf_rep);
                                            self.md_error = None;
                                        }
                                        Err(e) => {
                                            self.md_error = Some(e);
                                        }
                                    }
                                } else {
                                    self.md_error = Some("请先加载对应的拓扑结构文件（.gro / .pdb）".to_string());
                                }
                            }
                        } else {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(if zh {
                                    "工作流：① 先打开拓扑结构 (.gro / .pdb) → ② 点击上方加载 GROMACS .xtc 或多帧 .gro 轨迹 → ③ 底部时间轴实时播放 + 计算 Kabsch RMSD / Welford RMSF 曲线。"
                                } else {
                                    "Workflow: Open topology (.gro/.pdb) -> Load .xtc / multi-frame .gro trajectory -> Play timeline & run Kabsch RMSD/RMSF."
                                })
                                .small()
                                .color(muted),
                            );
                        }

                        if let Some(ref err) = self.md_error {
                            ui.colored_label(Color32::from_rgb(248, 113, 113), err);
                        }

                        if let Some(ref rep) = self.rmsd_report {
                            ui.add_space(6.0);
                            let mean = rep.rmsd_angstrom.iter().sum::<f64>()
                                / (rep.rmsd_angstrom.len().max(1) as f64);
                            let max_v = rep
                                .rmsd_angstrom
                                .iter()
                                .copied()
                                .fold(0.0f64, f64::max);
                            ui.label(
                                RichText::new(format!(
                                    "RMSD 均值: {mean:.3} Å | 峰值: {max_v:.3} Å ({} 帧)",
                                    rep.frame_indices.len()
                                ))
                                .small()
                                .color(accent),
                            );
                            draw_2d_curve_plot(
                                ui,
                                dark_mode,
                                "RMSD(t)",
                                "ps",
                                "Å",
                                &[("RMSD", Color32::from_rgb(56, 189, 248), &rep.times_ps, &rep.rmsd_angstrom)],
                                135.0,
                            );
                            if ui
                                .small_button(if zh { "导出 RMSD CSV..." } else { "Export RMSD CSV..." })
                                .clicked()
                            {
                                let mut csv = String::from("frame,time_ps,rmsd_angstrom\n");
                                for i in 0..rep.frame_indices.len() {
                                    csv.push_str(&format!(
                                        "{},{:.6},{:.6}\n",
                                        rep.frame_indices[i],
                                        rep.times_ps[i],
                                        rep.rmsd_angstrom[i]
                                    ));
                                }
                                action.export_csv_content = Some(csv);
                            }
                        }

                        if let Some(ref rf) = self.rmsf_report {
                            ui.add_space(6.0);
                            let xs: Vec<f64> = rf.atom_indices.iter().map(|&i| i as f64).collect();
                            draw_2d_curve_plot(
                                ui,
                                dark_mode,
                                "RMSF (Per Atom)",
                                "atom",
                                "Å",
                                &[("RMSF", Color32::from_rgb(249, 115, 22), &xs, &rf.rmsf_angstrom)],
                                125.0,
                            );
                            if ui
                                .small_button(if zh { "导出 RMSF CSV..." } else { "Export RMSF CSV..." })
                                .clicked()
                            {
                                let mut csv = String::from("atom_index,rmsf_angstrom\n");
                                for i in 0..rf.atom_indices.len() {
                                    csv.push_str(&format!(
                                        "{},{:.6}\n",
                                        rf.atom_indices[i], rf.rmsf_angstrom[i]
                                    ));
                                }
                                action.export_csv_content = Some(csv);
                            }
                        }
                    },
                );
            }

            AnalysisSubTab::RdfXvg => {
                // 1. 径向分布函数 RDF g(r)
                crate::theme::studio_card(
                    ui,
                    dark_mode,
                    Some(if zh {
                        "径向分布函数 RDF g(r)"
                    } else {
                        "Radial Distribution Function g(r)"
                    }),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("组 A:").small());
                            ui.add(
                                egui::TextEdit::singleline(&mut self.rdf_group_a_expr)
                                    .hint_text("element S / resname DON")
                                    .desired_width((ui.available_width() - 8.0).max(80.0)),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("组 B:").small());
                            ui.add(
                                egui::TextEdit::singleline(&mut self.rdf_group_b_expr)
                                    .hint_text("element F Cl / resname ACC")
                                    .desired_width((ui.available_width() - 8.0).max(80.0)),
                            );
                        });
                        ui.add(
                            egui::Slider::new(&mut self.rdf_rmax_ang, 4.0..=20.0)
                                .text(if zh { "最大半径 r_max Å" } else { "r_max Å" }),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.rdf_dr_ang, 0.05..=0.5)
                                .text(if zh { "步长 dr Å" } else { "dr Å" }),
                        );
                        ui.horizontal(|ui| {
                            ui.checkbox(
                                &mut self.rdf_use_pbc,
                                if zh { "使用 PBC 周期盒" } else { "Use PBC" },
                            );
                            if ui
                                .add_enabled(
                                    mol.is_some(),
                                    egui::Button::new(if zh { "计算 g(r)" } else { "Compute g(r)" }),
                                )
                                .clicked()
                                && let Some(m) = mol
                            {
                                match compute_rdf(
                                    m,
                                    &self.rdf_group_a_expr,
                                    &self.rdf_group_b_expr,
                                    self.rdf_rmax_ang as f64,
                                    self.rdf_dr_ang as f64,
                                    self.rdf_use_pbc,
                                ) {
                                    Ok(rep) => {
                                        self.rdf_report = Some(rep);
                                        self.rdf_error = None;
                                    }
                                    Err(e) => {
                                        self.rdf_error = Some(e);
                                    }
                                }
                            }
                        });

                        if let Some(ref e) = self.rdf_error {
                            ui.colored_label(Color32::from_rgb(248, 113, 113), e);
                        }
                        if let Some(ref r) = self.rdf_report {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "首峰 r = {:.2} Å (g = {:.2}) | A={} B={}",
                                    r.peak_r, r.peak_g, r.group_a_count, r.group_b_count
                                ))
                                .small()
                                .color(accent),
                            );
                            draw_2d_curve_plot(
                                ui,
                                dark_mode,
                                "RDF g(r)",
                                "Å",
                                "g(r)",
                                &[("g(r)", Color32::from_rgb(34, 211, 238), &r.r_angstrom, &r.g_r)],
                                135.0,
                            );
                            if ui
                                .small_button(if zh { "导出 RDF CSV..." } else { "Export RDF CSV..." })
                                .clicked()
                            {
                                let mut csv = String::from("r_angstrom,g_r\n");
                                for i in 0..r.r_angstrom.len() {
                                    csv.push_str(&format!(
                                        "{:.4},{:.6}\n",
                                        r.r_angstrom[i], r.g_r[i]
                                    ));
                                }
                                action.export_csv_content = Some(csv);
                            }
                        }
                    },
                );

                ui.add_space(8.0);

                // 2. GROMACS XVG 曲线绘图器
                crate::theme::studio_card(
                    ui,
                    dark_mode,
                    Some(if zh {
                        "GROMACS .xvg 曲线分析与导出"
                    } else {
                        "GROMACS .xvg Curve Viewer"
                    }),
                    |ui| {
                        if ui
                            .button(if zh { "打开 .xvg 文件..." } else { "Open .xvg File..." })
                            .clicked()
                        {
                            action.request_open_xvg = true;
                        }
                        if let Some(ref e) = self.xvg_error {
                            ui.colored_label(Color32::from_rgb(248, 113, 113), e);
                        }
                        if let Some(ref ds) = self.xvg_dataset {
                            let palette = [
                                Color32::from_rgb(56, 189, 248),
                                Color32::from_rgb(249, 115, 22),
                                Color32::from_rgb(74, 222, 128),
                                Color32::from_rgb(192, 132, 252),
                            ];
                            let plot_series: Vec<(&str, Color32, &[f64], &[f64])> = ds
                                .series
                                .iter()
                                .enumerate()
                                .take(4)
                                .map(|(i, s)| {
                                    (
                                        s.legend.as_str(),
                                        palette[i % palette.len()],
                                        ds.x_values.as_slice(),
                                        s.values.as_slice(),
                                    )
                                })
                                .collect();
                            let title = if ds.title.is_empty() {
                                "XVG Curve"
                            } else {
                                ds.title.as_str()
                            };
                            draw_2d_curve_plot(
                                ui,
                                dark_mode,
                                title,
                                &ds.x_label,
                                &ds.y_label,
                                &plot_series,
                                140.0,
                            );
                            for st in ds.series_stats().iter().take(4) {
                                ui.label(
                                    RichText::new(format!(
                                        "{}: 均值 {:.3} ± {:.3} (N={})",
                                        st.legend, st.mean, st.std_dev, st.sample_count
                                    ))
                                    .monospace()
                                    .size(10.5)
                                    .color(muted),
                                );
                            }
                            if ui
                                .small_button(if zh { "导出 XVG CSV..." } else { "Export XVG CSV..." })
                                .clicked()
                            {
                                let mut csv = String::from("x");
                                for s in &ds.series {
                                    csv.push(',');
                                    csv.push_str(&s.legend.replace(',', "_"));
                                }
                                csv.push('\n');
                                for row in 0..ds.x_values.len() {
                                    csv.push_str(&format!("{:.6}", ds.x_values[row]));
                                    for s in &ds.series {
                                        csv.push_str(&format!(",{:.6}", s.values[row]));
                                    }
                                    csv.push('\n');
                                }
                                action.export_csv_content = Some(csv);
                            }
                        }
                    },
                );
            }

            AnalysisSubTab::Osc => {
                crate::theme::studio_card(
                    ui,
                    dark_mode,
                    Some(if zh {
                        "OSC 有机光电形态分析"
                    } else {
                        "OSC Scientific Analysis"
                    }),
                    |ui| {
                        osc_panel.ui_localized(ui, mol, zh);
                    },
                );
            }
        }

        action
    }
}

