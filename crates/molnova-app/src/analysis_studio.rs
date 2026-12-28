//! Unified Scientific Analysis Studio (Phases A + B + C + D)
//!
//! Combines all 6 professional analysis engines into both the Left Sidebar `分析` tab
//! AND a full-featured, resizable Detached Wide-Screen Studio Window with 2D-to-3D linkage:
//! 1. OPV / OSC 形貌与渗流 (PCA core orientation, Herman S, 2D pi-pi heatmap, domain size, 3D percolation)
//! 2. Dimer & Gaussian 16 电子耦合 (D-A / D-D / A-A scan, ghost context view, batch 3-SP export)
//! 3. MD 动力学轨迹 (Kabsch RMSD/RMSF + 3D mobility coloring, Rg(t), MSD(t)+D, geometry time series)
//! 4. 非共价相互作用与界面 (O(N) H-bond / Halogen-bond / S···O locks + 3D dashed lines, Density rho(z), RDF+N(r)+XVG)
//! 5. 量化与 Multiwfn 体数据 (ESP 7 descriptors + 3D extrema dots, RDG 2D-3D brush, 2D slice plane, Multiwfn runner)
//! 6. 出版与数据导出中心 (SVG / CSV / PNG / G16 summary)

use crate::analysis::{AnalysisAction, AnalysisWorkbench};
use crate::plotting::{HeatmapColorScale, draw_2d_heatmap_plot, draw_histogram_plot};
use crate::qc_studio::{QcStudioAction, QcVolumeStudio};
use crate::theme::studio_card;
use egui::{Color32, RichText};
use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_science::advanced_analysis::{
    DensityProfileReport, DimerKind, EspSurfaceStats, GeomTimeSeriesReport, MsdReport,
    NonCovalentReport, OscDimerEntry, OscMorphologyReport, RdfCnReport, RdgScatterPoint,
    RgSeriesReport, VolumeSlice2D, compute_osc_morphology,
};
use molnova_science::trajectory::TrajectoryCache;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StudioTab {
    #[default]
    OscMorphology,
    DimerG16,
    MdDynamics,
    InteractionsInterface,
    QcVolume,
    ExportHub,
}

impl StudioTab {
    pub const ALL: [Self; 6] = [
        Self::OscMorphology,
        Self::DimerG16,
        Self::MdDynamics,
        Self::InteractionsInterface,
        Self::QcVolume,
        Self::ExportHub,
    ];

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::OscMorphology, true) => "OSC 形貌/渗流",
            (Self::OscMorphology, false) => "OSC Morphology",
            (Self::DimerG16, true) => "Dimer / G16",
            (Self::DimerG16, false) => "Dimer / G16",
            (Self::MdDynamics, true) => "MD 动力学",
            (Self::MdDynamics, false) => "MD Dynamics",
            (Self::InteractionsInterface, true) => "相互作用/界面",
            (Self::InteractionsInterface, false) => "H-Bond/RDF/ρ(z)",
            (Self::QcVolume, true) => "量化/ESP/RDG",
            (Self::QcVolume, false) => "QC / Volume",
            (Self::ExportHub, true) => "出版导出",
            (Self::ExportHub, false) => "Export Hub",
        }
    }
}

#[derive(Debug, Default)]
pub struct StudioAction {
    pub legacy: AnalysisAction,
    pub qc: QcStudioAction,
    pub isolate_with_ghost: Option<(Vec<usize>, String)>,
    pub isolate_plain: Option<(Vec<usize>, String)>,
    pub seek_traj_frame: Option<usize>,
    pub map_rmsf_to_3d: Option<Vec<(usize, f64)>>,
    pub export_svg_content: Option<String>,
    pub export_g16_bundle: bool,
    pub sync_rdg_color_range: Option<(f32, f32)>,
}

#[derive(Debug, Clone)]
pub struct AnalysisStudioState {
    pub active_tab: StudioTab,
    pub detached_window_open: bool,

    // --- Phase A: OSC Morphology & Dimer ---
    pub donor_expr: String,
    pub acceptor_expr: String,
    pub pi_cutoff_ang: f32,
    pub voxel_size_ang: f32,
    pub use_pbc: bool,
    pub max_dimers: usize,
    pub dimer_kind_filter: Option<DimerKind>,
    pub dimer_ghost_context: bool,
    pub osc_report: Option<OscMorphologyReport>,
    pub active_osc_dimer_idx: Option<usize>,
    pub osc_error: Option<String>,

    // --- Phase B: MD Dynamics ---
    pub md_atom_expr: String,
    pub msd_fit_start: f32,
    pub msd_fit_end: f32,
    pub rg_report: Option<RgSeriesReport>,
    pub msd_report: Option<MsdReport>,
    pub geom_mode: u8, // 0=Dist, 1=Angle, 2=Dihedral
    pub geom_atoms: [usize; 4],
    pub geom_report: Option<GeomTimeSeriesReport>,

    // --- Phase B: Interactions, Density Profile & Spatial RDF ---
    pub hbond_max_da: f32,
    pub hbond_min_angle: f32,
    pub xbond_min_angle: f32,
    pub chalcogen_max: f32,
    pub show_noncovalent_3d: bool,
    pub noncovalent_report: Option<NonCovalentReport>,
    pub density_axis: u8, // 0=X, 1=Y, 2=Z
    pub density_bins: usize,
    pub density_group_a: String,
    pub density_group_b: String,
    pub density_report: Option<DensityProfileReport>,
    pub rdf_cn_report: Option<RdfCnReport>,

    // --- Phase C: QC ESP Extrema, RDG 2D-3D Brush & 2D Slice ---
    pub esp_stats: Option<EspSurfaceStats>,
    pub show_esp_extrema_3d: bool,
    pub rdg_scatter: Vec<RdgScatterPoint>,
    pub rdg_brush: Option<(f32, f32)>,
    pub rdg_drag_anchor: Option<f32>,
    pub slice_axis: u8,
    pub slice_frac: f32,
    pub slice_source_color_cube: bool,
    pub slice_2d: Option<VolumeSlice2D>,
    pub qc_analysis_error: Option<String>,
    /// 宽屏图表面板可拖拽左右分割宽度 (px)
    pub plot_split_width: f32,
    /// Dimer 列表可拖拽高度 (px)
    pub dimer_list_height: f32,
    /// 非共价作用列表可拖拽高度 (px)
    pub noncovalent_list_height: f32,
    /// 触发分析工作室独立浮窗居中复位
    pub reset_window_pos: bool,
}

impl Default for AnalysisStudioState {
    fn default() -> Self {
        Self {
            active_tab: StudioTab::OscMorphology,
            detached_window_open: false,
            donor_expr: "DON DO PM6 D18".to_string(),
            acceptor_expr: "ACC AC Y6 FCL".to_string(),
            pi_cutoff_ang: 4.2,
            voxel_size_ang: 3.0,
            use_pbc: true,
            max_dimers: 40,
            dimer_kind_filter: None,
            dimer_ghost_context: true,
            osc_report: None,
            active_osc_dimer_idx: None,
            osc_error: None,
            md_atom_expr: "resname DON ACC".to_string(),
            msd_fit_start: 0.2,
            msd_fit_end: 0.9,
            rg_report: None,
            msd_report: None,
            geom_mode: 0,
            geom_atoms: [0, 1, 2, 3],
            geom_report: None,
            hbond_max_da: 3.4,
            hbond_min_angle: 135.0,
            xbond_min_angle: 140.0,
            chalcogen_max: 3.2,
            show_noncovalent_3d: true,
            noncovalent_report: None,
            density_axis: 2,
            density_bins: 48,
            density_group_a: "resname DON DO".to_string(),
            density_group_b: "resname ACC AC".to_string(),
            density_report: None,
            rdf_cn_report: None,
            esp_stats: None,
            show_esp_extrema_3d: true,
            rdg_scatter: Vec::new(),
            rdg_brush: None,
            rdg_drag_anchor: None,
            slice_axis: 2,
            slice_frac: 0.5,
            slice_source_color_cube: false,
            slice_2d: None,
            qc_analysis_error: None,
            plot_split_width: 440.0,
            dimer_list_height: 220.0,
            noncovalent_list_height: 160.0,
            reset_window_pos: false,
        }
    }
}

pub(crate) fn eval_expr_indices(mol: &Molecule, expr: &str, selected: &BTreeSet<AtomId>) -> Vec<usize> {
    let mut sel_set = molnova_core::selection::SelectionSet::new();
    for id in selected {
        sel_set.set(*id, true);
    }
    let mask = crate::layers::evaluate_layer_mask(mol, expr, &sel_set, false);
    mask.iter()
        .enumerate()
        .filter_map(|(i, &m)| m.then_some(i))
        .collect()
}

impl AnalysisStudioState {
    #[allow(clippy::too_many_arguments)]
    pub fn ui_sidebar(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        traj: &mut Option<TrajectoryCache>,
        sel_atom: Option<usize>,
        selected_set: &BTreeSet<AtomId>,
        legacy: &mut AnalysisWorkbench,
        qc: &mut QcVolumeStudio,
        osc_panel: &mut crate::panels::OscPanel,
        dark: bool,
        zh: bool,
    ) -> StudioAction {
        let mut act = StudioAction::default();
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if zh {
                    "展开宽屏科研分析台 ↗"
                } else {
                    "Open Wide Studio ↗"
                })
                .on_hover_text(if zh {
                    "打开独立大尺寸分析窗口（大尺寸交互图表 + 左右分栏，可任意调节宽高）"
                } else {
                    "Open resizable wide-screen analysis workspace"
                })
                .clicked()
            {
                self.detached_window_open = true;
            }
        });
        ui.add_space(4.0);
        self.ui_tab_bar(ui, zh);
        ui.add_space(6.0);
        self.ui_body(
            ui,
            mol,
            traj,
            sel_atom,
            selected_set,
            legacy,
            qc,
            osc_panel,
            dark,
            zh,
            false,
            &mut act,
        );
        act
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ui_detached_window(
        &mut self,
        ctx: &egui::Context,
        mol: Option<&Molecule>,
        traj: &mut Option<TrajectoryCache>,
        sel_atom: Option<usize>,
        selected_set: &BTreeSet<AtomId>,
        legacy: &mut AnalysisWorkbench,
        qc: &mut QcVolumeStudio,
        osc_panel: &mut crate::panels::OscPanel,
        dark: bool,
        zh: bool,
    ) -> StudioAction {
        let mut act = StudioAction::default();
        if !self.detached_window_open {
            return act;
        }
        let mut open = self.detached_window_open;
        let default_sz = crate::theme::adaptive_window_size(ctx, 920.0, 620.0, 340.0, 260.0);
        let mut win = egui::Window::new(if zh {
            "MolNova 科研分析工作室（OPV 形貌 · MD 动力学 · 相互作用 · 量化体积）"
        } else {
            "MolNova Scientific Analysis Studio"
        })
        .id(egui::Id::from(egui::ViewportId::from_hash_of(
            "molnova_detached_analysis_studio_win",
        )))
        .open(&mut open)
        .default_pos(crate::theme::centered_window_pos(ctx, default_sz.x, default_sz.y))
        .default_size(default_sz)
        .min_size([340.0, 260.0])
        .constrain_to(crate::theme::unconfined_window_rect(ctx))
        .resizable(true)
        .collapsible(true);

        if self.reset_window_pos {
            let sc = ctx.content_rect();
            let w = (sc.width() * 0.80).clamp(440.0, 960.0);
            let h = (sc.height() * 0.80).clamp(360.0, 660.0);
            win = win.current_pos(egui::pos2(
                (sc.center().x - w * 0.5).max(8.0),
                (sc.center().y - h * 0.5).max(8.0),
            ));
            self.reset_window_pos = false;
        }

        win.show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                self.ui_tab_bar(ui, zh);
                if ui
                    .small_button(if zh { "居中复位" } else { "Reset Pos" })
                    .on_hover_text(if zh {
                        "窗口可拖出侧栏范围；点击可将窗口位置与分割线重置"
                    } else {
                        "Reset window position and splitters"
                    })
                    .clicked()
                {
                    self.reset_window_pos = true;
                    self.plot_split_width = 440.0;
                    self.dimer_list_height = 220.0;
                    self.noncovalent_list_height = 160.0;
                }
            });
            ui.separator();
            egui::ScrollArea::both()
                .id_salt("wide_analysis_studio_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    self.ui_body(
                        ui,
                        mol,
                        traj,
                        sel_atom,
                        selected_set,
                        legacy,
                        qc,
                        osc_panel,
                        dark,
                        zh,
                        true,
                        &mut act,
                    );
                });
        });
        self.detached_window_open = open;
        act
    }

    fn ui_tab_bar(&mut self, ui: &mut egui::Ui, zh: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
            for tab in StudioTab::ALL {
                if ui
                    .selectable_label(self.active_tab == tab, tab.label(zh))
                    .clicked()
                {
                    self.active_tab = tab;
                }
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn ui_body(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        traj: &mut Option<TrajectoryCache>,
        sel_atom: Option<usize>,
        selected_set: &BTreeSet<AtomId>,
        legacy: &mut AnalysisWorkbench,
        qc: &mut QcVolumeStudio,
        osc_panel: &mut crate::panels::OscPanel,
        dark: bool,
        zh: bool,
        wide: bool,
        act: &mut StudioAction,
    ) {
        let plot_h = if wide { 235.0 } else { 155.0 };
        match self.active_tab {
            StudioTab::OscMorphology => {
                self.ui_osc_morphology(ui, mol, osc_panel, dark, zh, wide, plot_h, act);
            }
            StudioTab::DimerG16 => {
                self.ui_dimer_g16(ui, mol, legacy, dark, zh, wide, act);
            }
            StudioTab::MdDynamics => {
                self.ui_md_dynamics(ui, mol, traj, sel_atom, selected_set, legacy, dark, zh, wide, plot_h, act);
            }
            StudioTab::InteractionsInterface => {
                self.ui_interactions_interface(ui, mol, legacy, dark, zh, plot_h, act);
            }
            StudioTab::QcVolume => {
                self.ui_qc_volume(ui, qc, dark, zh, plot_h, act);
            }
            StudioTab::ExportHub => {
                self.ui_export_hub(ui, dark, zh, act);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ui_osc_morphology(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        osc_panel: &mut crate::panels::OscPanel,
        dark: bool,
        zh: bool,
        wide: bool,
        plot_h: f32,
        act: &mut StudioAction,
    ) {
        studio_card(
            ui,
            dark,
            Some(if zh {
                "OSC 薄膜形貌、分子取向 (Herman S) 与 3D 渗流网络"
            } else {
                "OSC Morphology, Herman Orientation & 3D Percolation"
            }),
            |ui| {
                if wide {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(if zh { "给体残基:" } else { "Donor:" });
                        ui.add(egui::TextEdit::singleline(&mut self.donor_expr).desired_width(150.0));
                        ui.label(if zh { "受体:" } else { "Acceptor:" });
                        ui.add(egui::TextEdit::singleline(&mut self.acceptor_expr).desired_width(150.0));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::Slider::new(&mut self.pi_cutoff_ang, 2.8..=6.5)
                                .text(if zh { "π–π 截断 Å" } else { "π-π Cutoff" }),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.voxel_size_ang, 1.5..=8.0)
                                .text(if zh { "相区体素 Å" } else { "Voxel Å" }),
                        );
                        ui.checkbox(&mut self.use_pbc, if zh { "PBC 最小镜像" } else { "PBC MIC" });
                    });
                } else {
                    let input_w = (ui.available_width() - 4.0).max(100.0);
                    ui.label(if zh { "给体残基:" } else { "Donor:" });
                    ui.add(egui::TextEdit::singleline(&mut self.donor_expr).desired_width(input_w));
                    ui.label(if zh { "受体残基:" } else { "Acceptor:" });
                    ui.add(egui::TextEdit::singleline(&mut self.acceptor_expr).desired_width(input_w));
                    ui.add_space(2.0);
                    ui.spacing_mut().slider_width = (ui.available_width() - 125.0).clamp(56.0, 175.0);
                    ui.add(
                        egui::Slider::new(&mut self.pi_cutoff_ang, 2.8..=6.5)
                            .text(if zh { "π–π 截断 Å" } else { "π-π Cutoff" }),
                    );
                    ui.add(
                        egui::Slider::new(&mut self.voxel_size_ang, 1.5..=8.0)
                            .text(if zh { "相区体素 Å" } else { "Voxel Å" }),
                    );
                    ui.checkbox(&mut self.use_pbc, if zh { "PBC 最小镜像" } else { "PBC MIC" });
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(if zh {
                            "运行 OPV 形貌 + 取向 + 渗流分析"
                        } else {
                            "Run OSC Morphology Analysis"
                        })
                        .clicked()
                    {
                        self.osc_error = None;
                        if let Some(m) = mol {
                            match compute_osc_morphology(
                                m,
                                &self.donor_expr,
                                &self.acceptor_expr,
                                self.pi_cutoff_ang as f64,
                                self.voxel_size_ang as f64,
                                self.use_pbc,
                                self.max_dimers,
                            ) {
                                Ok(rep) => {
                                    self.osc_report = Some(rep);
                                }
                                Err(e) => {
                                    self.osc_error = Some(e);
                                }
                            }
                        } else {
                            self.osc_error = Some("请先打开分子结构（PDB/GRO）".to_string());
                        }
                    }
                    if let Some(ref rep) = self.osc_report {
                        ui.label(
                            RichText::new(format!("耗时 {:.1} ms", rep.elapsed_ms))
                                .small()
                                .color(Color32::from_rgb(74, 222, 128)),
                        );
                    }
                });
                if let Some(ref e) = self.osc_error {
                    ui.colored_label(Color32::from_rgb(248, 113, 113), e);
                }

                if let Some(ref rep) = self.osc_report {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "给体 {} 分子 | 受体 {} 分子 · D-A 对: {} | D-D 对: {} | A-A 对: {}",
                            rep.donor_mol_count,
                            rep.acceptor_mol_count,
                            rep.da_dimer_count,
                            rep.dd_dimer_count,
                            rep.aa_dimer_count
                        ))
                        .strong(),
                    );
                    ui.label(format!(
                        "给体 Herman S = {:.3} (Face-on {:.1}%, Edge-on {:.1}%) | 受体 S = {:.3} (Face-on {:.1}%, Edge-on {:.1}%)",
                        rep.donor_herman_s,
                        rep.donor_face_on_pct,
                        rep.donor_edge_on_pct,
                        rep.acceptor_herman_s,
                        rep.acceptor_face_on_pct,
                        rep.acceptor_edge_on_pct
                    ));
                    ui.label(format!(
                        "相区尺寸 (弦长): D {:.2} nm (纯度 {:.1}%, Z贯通: {}) | A {:.2} nm (纯度 {:.1}%, Z贯通: {})",
                        rep.domain.donor_domain_nm,
                        rep.domain.donor_purity * 100.0,
                        if rep.domain.donor_percolates_z { "是" } else { "否" },
                        rep.domain.acceptor_domain_nm,
                        rep.domain.acceptor_purity * 100.0,
                        if rep.domain.acceptor_percolates_z { "是" } else { "否" }
                    ));

                    ui.horizontal_wrapped(|ui| {
                        if !rep.domain.largest_donor_cluster_atoms.is_empty()
                            && ui
                                .small_button(if zh {
                                    "3D 高亮最大给体渗流通道"
                                } else {
                                    "3D Donor Percolation"
                                })
                                .clicked()
                        {
                            act.isolate_with_ghost = Some((
                                rep.domain.largest_donor_cluster_atoms.clone(),
                                "给体最大渗流网络".to_string(),
                            ));
                        }
                        if !rep.domain.largest_acceptor_cluster_atoms.is_empty()
                            && ui
                                .small_button(if zh {
                                    "3D 高亮最大受体渗流通道"
                                } else {
                                    "3D Acceptor Percolation"
                                })
                                .clicked()
                        {
                            act.isolate_with_ghost = Some((
                                rep.domain.largest_acceptor_cluster_atoms.clone(),
                                "受体最大渗流网络".to_string(),
                            ));
                        }
                        if ui.small_button(if zh { "恢复全貌" } else { "Reset 3D" }).clicked() {
                            act.legacy.restore_all_visibility = true;
                        }
                    });

                    ui.add_space(6.0);
                    let d_hist = rep.donor_angle_hist.as_slice();
                    let a_hist = rep.acceptor_angle_hist.as_slice();
                    if wide {
                        let avail_w = ui.available_width().max(320.0);
                        let left_w = self
                            .plot_split_width
                            .clamp(160.0, (avail_w - 180.0).max(180.0));
                        let right_w = (avail_w - left_w - 14.0).max(160.0);
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui_with_layout(
                                egui::vec2(left_w, plot_h + 44.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    draw_histogram_plot(
                                        ui,
                                        dark,
                                        "核心共轭平面取向角分布 (0°=Face-on, 90°=Edge-on)",
                                        "Tilt Angle (°)",
                                        "%",
                                        &rep.angle_bin_centers_deg,
                                        &[
                                            ("Donor", Color32::from_rgb(56, 189, 248), d_hist),
                                            ("Acceptor", Color32::from_rgb(249, 115, 22), a_hist),
                                        ],
                                        plot_h,
                                    );
                                },
                            );
                            crate::theme::draggable_vsplitter(
                                ui,
                                "osc_plots_vsplit",
                                &mut self.plot_split_width,
                                160.0,
                                (avail_w - 180.0).max(180.0),
                                dark,
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(right_w, plot_h + 44.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    let vmax = rep.heatmap_counts.iter().copied().fold(1.0f32, f32::max);
                                    draw_2d_heatmap_plot(
                                        ui,
                                        dark,
                                        "π–π 堆积联合分布热力图 (间距 vs 平面夹角)",
                                        "d_min (Å)",
                                        "Angle (°)",
                                        rep.heatmap_nx,
                                        rep.heatmap_ny,
                                        &rep.heatmap_counts,
                                        0.0,
                                        vmax,
                                        HeatmapColorScale::ThermalOrange,
                                        (2.5, 6.1),
                                        (0.0, 90.0),
                                        plot_h,
                                    );
                                },
                            );
                        });
                    } else {
                        draw_histogram_plot(
                            ui,
                            dark,
                            "取向角分布 (0°=Face-on, 90°=Edge-on)",
                            "Tilt Angle (°)",
                            "%",
                            &rep.angle_bin_centers_deg,
                            &[
                                ("Donor", Color32::from_rgb(56, 189, 248), d_hist),
                                ("Acceptor", Color32::from_rgb(249, 115, 22), a_hist),
                            ],
                            plot_h,
                        );
                        ui.add_space(4.0);
                        let vmax = rep.heatmap_counts.iter().copied().fold(1.0f32, f32::max);
                        draw_2d_heatmap_plot(
                            ui,
                            dark,
                            "π–π 距离 vs 夹角 2D 热力图",
                            "d_min (Å)",
                            "Angle (°)",
                            rep.heatmap_nx,
                            rep.heatmap_ny,
                            &rep.heatmap_counts,
                            0.0,
                            vmax,
                            HeatmapColorScale::ThermalOrange,
                            (2.5, 6.1),
                            (0.0, 90.0),
                            plot_h,
                        );
                    }
                }
            },
        );
        ui.add_space(6.0);
        studio_card(
            ui,
            dark,
            Some(if zh {
                "OSC 经典体相/规则统计面板"
            } else {
                "Classic OSC Component Stats"
            }),
            |ui| {
                osc_panel.ui(ui, mol);
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn ui_dimer_g16(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        legacy: &mut AnalysisWorkbench,
        dark: bool,
        zh: bool,
        wide: bool,
        act: &mut StudioAction,
    ) {
        studio_card(
            ui,
            dark,
            Some(if zh {
                "智能 Dimer 分类扫描（D-A / D-D / A-A）+ 半透明环境联动 + G16 批量 3-SP"
            } else {
                "Smart Dimer Classification & Gaussian 16 3-SP Coupling Pack"
            }),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(
                        &mut self.dimer_ghost_context,
                        if zh {
                            "选中 Dimer 时保留 15% 半透明周围分子衬托"
                        } else {
                            "Show 15% Ghost Context"
                        },
                    );
                    if ui.small_button(if zh { "恢复全部显示" } else { "Restore All" }).clicked() {
                        act.legacy.restore_all_visibility = true;
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    let all = self.dimer_kind_filter.is_none();
                    if ui.selectable_label(all, if zh { "全部类型" } else { "All" }).clicked() {
                        self.dimer_kind_filter = None;
                    }
                    for k in [DimerKind::DonorAcceptor, DimerKind::DonorDonor, DimerKind::AcceptorAcceptor] {
                        if ui
                            .selectable_label(self.dimer_kind_filter == Some(k), k.label())
                            .clicked()
                        {
                            self.dimer_kind_filter = Some(k);
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(if zh { "G16 泛函:" } else { "Route:" });
                    let w = (ui.available_width() - 68.0).clamp(110.0, if wide { 380.0 } else { 220.0 });
                    ui.add(egui::TextEdit::singleline(&mut legacy.gjf_route_card).desired_width(w));
                });

                if self.osc_report.is_none() {
                    ui.add_space(4.0);
                    if ui
                        .button(if zh {
                            "立即扫描全体系 D-A / D-D / A-A Dimer"
                        } else {
                            "Scan Whole System Dimers"
                        })
                        .clicked()
                        && let Some(m) = mol
                    {
                        match compute_osc_morphology(
                            m,
                            &self.donor_expr,
                            &self.acceptor_expr,
                            self.pi_cutoff_ang as f64,
                            self.voxel_size_ang as f64,
                            self.use_pbc,
                            self.max_dimers,
                        ) {
                            Ok(rep) => self.osc_report = Some(rep),
                            Err(e) => self.osc_error = Some(e),
                        }
                    }
                }

                if let Some(ref rep) = self.osc_report {
                    let filtered: Vec<(usize, &OscDimerEntry)> = rep
                        .dimers
                        .iter()
                        .enumerate()
                        .filter(|(_, d)| self.dimer_kind_filter.is_none_or(|k| d.kind == k))
                        .collect();

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!("匹配 Dimer: {} 对（点击行直接在 3D 视口居中聚焦）", filtered.len()))
                                .small()
                                .color(Color32::from_rgb(148, 163, 184)),
                        );
                        if !filtered.is_empty()
                            && ui
                                .button(if zh {
                                    "批量导出当前列表为 Gaussian 16 耦合 3-SP 包 (.gjf + Slurm)..."
                                } else {
                                    "Batch Export G16 3-SP Coupling Bundle..."
                                })
                                .clicked()
                        {
                            act.export_g16_bundle = true;
                        }
                    });

                    egui::ScrollArea::both()
                        .id_salt("osc_dimer_list_scroll")
                        .max_height(self.dimer_list_height.clamp(90.0, 560.0))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (orig_idx, d) in filtered {
                                let selected = self.active_osc_dimer_idx == Some(orig_idx);
                                let row = format!(
                                    "[{}] {} ↔ {} | d_min {:.2} Å · d_π {:.2} Å · 夹角 {:.1}° · 滑移 {:.2} Å",
                                    d.kind.label(),
                                    d.label_a,
                                    d.label_b,
                                    d.d_min_ang,
                                    d.d_pi_plane_ang,
                                    d.plane_angle_deg,
                                    d.slip_ang
                                );
                                if ui.selectable_label(selected, RichText::new(row).size(11.5)).clicked() {
                                    self.active_osc_dimer_idx = Some(orig_idx);
                                    let mut atoms = d.atoms_a.clone();
                                    atoms.extend_from_slice(&d.atoms_b);
                                    let lbl = format!("{} ↔ {}", d.label_a, d.label_b);
                                    if self.dimer_ghost_context {
                                        act.isolate_with_ghost = Some((atoms, lbl));
                                    } else {
                                        act.isolate_plain = Some((atoms, lbl));
                                    }
                                }
                            }
                        });
                    crate::theme::draggable_hsplitter(
                        ui,
                        "osc_dimer_list_hsplit",
                        &mut self.dimer_list_height,
                        90.0,
                        560.0,
                        dark,
                    );
                }
            },
        );
        ui.add_space(6.0);
        // Also retain single-seed residue Dimer quick extractor
        if let Some(m) = mol {
            let sub = legacy.ui_dimer_section(ui, m, dark, zh);
            if let Some(a) = sub.focus_dimer_atoms {
                if self.dimer_ghost_context {
                    act.isolate_with_ghost = Some((a, "Dimer".to_string()));
                } else {
                    act.isolate_plain = Some((a, "Dimer".to_string()));
                }
            }
            if sub.restore_all_visibility {
                act.legacy.restore_all_visibility = true;
            }
            if sub.export_dimer.is_some() {
                act.legacy.export_dimer = sub.export_dimer;
            }
        }
    }

}
