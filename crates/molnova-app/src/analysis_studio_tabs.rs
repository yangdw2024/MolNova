//! Secondary tabs for `AnalysisStudioState`: MD Dynamics, Non-Covalent Interactions,
//! Quantum Chemistry / Volumetric Surface Studio, and Publication Export Hub.

use crate::analysis::{AnalysisWorkbench, MdAtomScope};
use crate::analysis_studio::{AnalysisStudioState, StudioAction, eval_expr_indices};
use crate::plotting::{
    HeatmapColorScale, PlotSeries, draw_2d_heatmap_plot, draw_interactive_line_plot,
    draw_rdg_scatter_plot,
};
use crate::qc_studio::QcVolumeStudio;
use crate::theme::studio_card;
use egui::{Color32, RichText};
use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_science::advanced_analysis::{
    GeomMeasureKind, analyze_esp_surface, compute_density_profile, compute_geom_time_series,
    compute_msd_and_diffusion, compute_rdf_with_cn, compute_rg_series,
    detect_noncovalent_interactions, extract_rdg_scatter, extract_volume_slice,
};
use molnova_science::trajectory::TrajectoryCache;
use std::collections::BTreeSet;

impl AnalysisStudioState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ui_md_dynamics(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        traj: &mut Option<TrajectoryCache>,
        sel_atom: Option<usize>,
        selected_set: &BTreeSet<AtomId>,
        legacy: &mut AnalysisWorkbench,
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
                "MD 轨迹管理 · RMSD / RMSF(3D映射) / Rg / MSD 扩散系数 / 几何演化"
            } else {
                "MD Trajectory: RMSD, RMSF, Rg(t), MSD(D) & Geometry Series"
            }),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(if zh {
                            "加载轨迹 (.xtc / 多帧 .gro)..."
                        } else {
                            "Load Trajectory (.xtc / .gro)..."
                        })
                        .clicked()
                    {
                        act.legacy.request_open_trajectory = true;
                    }
                    if let Some(t) = traj.as_ref() {
                        ui.label(
                            RichText::new(format!(
                                "已加载: {} 帧 · {} 原子",
                                t.frame_count(),
                                t.atom_count()
                            ))
                            .color(Color32::from_rgb(56, 189, 248)),
                        );
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(if zh { "目标选区:" } else { "Selection:" });
                    let w = (ui.available_width() - 72.0).clamp(100.0, 220.0);
                    ui.add(egui::TextEdit::singleline(&mut self.md_atom_expr).desired_width(w));
                });

                ui.horizontal_wrapped(|ui| {
                    if ui.button("RMSD + RMSF").clicked() {
                        legacy.md_error = None;
                        if let (Some(m), Some(t)) = (mol, traj.as_mut()) {
                            match crate::analysis::run_trajectory_rmsd_rmsf(
                                m,
                                t,
                                MdAtomScope::HeavyAtoms,
                                selected_set,
                                legacy.md_ref_frame,
                                legacy.md_align_kabsch,
                                legacy.md_max_atoms_cap,
                            ) {
                                Ok((r, f)) => {
                                    legacy.rmsd_report = Some(r);
                                    legacy.rmsf_report = Some(f);
                                }
                                Err(e) => legacy.md_error = Some(e),
                            }
                        } else {
                            legacy.md_error = Some("请先加载结构与多帧轨迹".to_string());
                        }
                    }
                    if ui.button(if zh { "计算 Rg(t)" } else { "Compute Rg(t)" }).clicked() {
                        legacy.md_error = None;
                        if let (Some(m), Some(t)) = (mol, traj.as_mut()) {
                            let idx = eval_expr_indices(m, &self.md_atom_expr, selected_set);
                            match compute_rg_series(m, t, &idx) {
                                Ok(rep) => self.rg_report = Some(rep),
                                Err(e) => legacy.md_error = Some(e),
                            }
                        } else {
                            legacy.md_error = Some("请先加载结构与轨迹".to_string());
                        }
                    }
                    if ui.button(if zh { "计算 MSD & 扩散系数 D" } else { "Compute MSD & D" }).clicked() {
                        legacy.md_error = None;
                        if let (Some(m), Some(t)) = (mol, traj.as_mut()) {
                            let idx = eval_expr_indices(m, &self.md_atom_expr, selected_set);
                            match compute_msd_and_diffusion(
                                m,
                                t,
                                &idx,
                                self.msd_fit_start as f64,
                                self.msd_fit_end as f64,
                            ) {
                                Ok(rep) => self.msd_report = Some(rep),
                                Err(e) => legacy.md_error = Some(e),
                            }
                        } else {
                            legacy.md_error = Some("请先加载结构与多帧轨迹".to_string());
                        }
                    }
                    if let Some(ref rmsf) = legacy.rmsf_report
                        && ui
                            .small_button(if zh {
                                "3D 高亮高柔性原子"
                            } else {
                                "Map RMSF to 3D"
                            })
                            .clicked()
                    {
                        let pairs: Vec<(usize, f64)> = rmsf
                            .atom_indices
                            .iter()
                            .copied()
                            .zip(rmsf.rmsf_angstrom.iter().copied())
                            .collect();
                        act.map_rmsf_to_3d = Some(pairs);
                    }
                });

                // Geometry time series controls
                ui.horizontal_wrapped(|ui| {
                    ui.label(if zh { "几何演化:" } else { "Geom:" });
                    ui.selectable_value(&mut self.geom_mode, 0, if zh { "距离(2)" } else { "Dist(2)" });
                    ui.selectable_value(&mut self.geom_mode, 1, if zh { "键角(3)" } else { "Angle(3)" });
                    ui.selectable_value(&mut self.geom_mode, 2, if zh { "二面角(4)" } else { "Dihed(4)" });
                    let count = match self.geom_mode {
                        0 => 2,
                        1 => 3,
                        _ => 4,
                    };
                    for atom_id in self.geom_atoms.iter_mut().take(count) {
                        ui.add(egui::DragValue::new(atom_id).speed(1).prefix("#"));
                    }
                    if let Some(sa) = sel_atom
                        && ui.small_button(if zh { "填入选中" } else { "Use Sel" }).clicked()
                    {
                        self.geom_atoms[0] = sa;
                    }
                    if ui.small_button(if zh { "计算演化" } else { "Eval" }).clicked() {
                        legacy.md_error = None;
                        if let (Some(m), Some(t)) = (mol, traj.as_mut()) {
                            let kind = match self.geom_mode {
                                0 => GeomMeasureKind::Distance(self.geom_atoms[0], self.geom_atoms[1]),
                                1 => GeomMeasureKind::Angle(self.geom_atoms[0], self.geom_atoms[1], self.geom_atoms[2]),
                                _ => GeomMeasureKind::Dihedral(
                                    self.geom_atoms[0],
                                    self.geom_atoms[1],
                                    self.geom_atoms[2],
                                    self.geom_atoms[3],
                                ),
                            };
                            match compute_geom_time_series(m, t, kind, self.use_pbc) {
                                Ok(rep) => self.geom_report = Some(rep),
                                Err(e) => legacy.md_error = Some(e),
                            }
                        }
                    }
                });

                if let Some(ref e) = legacy.md_error {
                    ui.colored_label(Color32::from_rgb(248, 113, 113), e);
                }

                // Render interactive clickable plots (click any frame -> seek 3D!)
                let mut draw_traj_plots = |ui: &mut egui::Ui| {
                    if let Some(ref r) = legacy.rmsd_report {
                        let xs: Vec<f64> = r.frame_indices.iter().map(|&x| x as f64).collect();
                        if let Some(idx) = draw_interactive_line_plot(
                            ui,
                            dark,
                            "RMSD(t) 演化（点击任意帧点即同步跳转 3D 视口）",
                            "Frame",
                            "Å",
                            &[PlotSeries {
                                label: "RMSD",
                                color: Color32::from_rgb(56, 189, 248),
                                xs: &xs,
                                ys: &r.rmsd_angstrom,
                            }],
                            plot_h,
                        ) {
                            act.seek_traj_frame = Some(idx);
                        }
                    }
                    if let Some(ref rg) = self.rg_report {
                        ui.add_space(4.0);
                        ui.label(format!("平均回转半径 <Rg> = {:.3} Å", rg.mean_rg_ang));
                        if let Some(idx) = draw_interactive_line_plot(
                            ui,
                            dark,
                            "回转半径 Rg(t) 与分量演化",
                            "Frame",
                            "Å",
                            &[
                                PlotSeries {
                                    label: "Rg",
                                    color: Color32::from_rgb(249, 115, 22),
                                    xs: &rg.frame_indices,
                                    ys: &rg.rg_ang,
                                },
                                PlotSeries {
                                    label: "Rg_z",
                                    color: Color32::from_rgb(74, 222, 128),
                                    xs: &rg.frame_indices,
                                    ys: &rg.rg_z,
                                },
                            ],
                            plot_h,
                        ) {
                            act.seek_traj_frame = Some(idx);
                        }
                    }
                    if let Some(ref msd) = self.msd_report {
                        ui.add_space(4.0);
                        ui.label(format!(
                            "自扩散系数 D = {:.3e} cm²/s ({:.4} Å²/ps) · 拟合 R² = {:.4}",
                            msd.diffusion_cm2_per_s, msd.diffusion_a2_per_ps, msd.r_squared
                        ));
                        let xs: Vec<f64> = (0..msd.msd_ang2.len()).map(|i| i as f64).collect();
                        if let Some(idx) = draw_interactive_line_plot(
                            ui,
                            dark,
                            "PBC 解缠均方位移 MSD(t)",
                            "Frame",
                            "Å²",
                            &[PlotSeries {
                                label: "MSD",
                                color: Color32::from_rgb(192, 132, 252),
                                xs: &xs,
                                ys: &msd.msd_ang2,
                            }],
                            plot_h,
                        ) {
                            act.seek_traj_frame = Some(idx);
                        }
                    }
                    if let Some(ref g) = self.geom_report {
                        ui.add_space(4.0);
                        ui.label(format!(
                            "{}: 均值 {:.3} ± {:.3} {}",
                            g.label, g.mean, g.std_dev, g.unit
                        ));
                        let xs: Vec<f64> = (0..g.values.len()).map(|i| i as f64).collect();
                        if let Some(idx) = draw_interactive_line_plot(
                            ui,
                            dark,
                            &format!("{} 时间序列", g.label),
                            "Frame",
                            &g.unit,
                            &[PlotSeries {
                                label: &g.label,
                                color: Color32::from_rgb(250, 204, 21),
                                xs: &xs,
                                ys: &g.values,
                            }],
                            plot_h,
                        ) {
                            act.seek_traj_frame = Some(idx);
                        }
                    }
                };
                let _ = wide;
                draw_traj_plots(ui);
            },
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ui_interactions_interface(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        legacy: &mut AnalysisWorkbench,
        dark: bool,
        zh: bool,
        plot_h: f32,
        act: &mut StudioAction,
    ) {
        // 1. H-Bond / Halogen Bond / Chalcogen Lock
        studio_card(
            ui,
            dark,
            Some(if zh {
                "非共价相互作用（氢键 / C–X···Y 卤键 / S···O/F 构象锁）"
            } else {
                "Non-Covalent Bonds (H-Bond / Halogen Bond / S···O/F Lock)"
            }),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.add(egui::Slider::new(&mut self.hbond_max_da, 2.5..=4.2).text("D···A Å"));
                    ui.add(egui::Slider::new(&mut self.xbond_min_angle, 110.0..=170.0).text("C-X···Y °"));
                    ui.add(egui::Slider::new(&mut self.chalcogen_max, 2.4..=3.8).text("S···O/F Å"));
                    ui.checkbox(
                        &mut self.show_noncovalent_3d,
                        if zh { "3D 视口叠加彩色虚线" } else { "3D Dashed Overlay" },
                    );
                });
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(if zh {
                            "O(N) 空间哈希全体系扫描"
                        } else {
                            "Scan All Non-Covalent Contacts"
                        })
                        .clicked()
                        && let Some(m) = mol
                    {
                        self.noncovalent_report = Some(detect_noncovalent_interactions(
                            m,
                            self.hbond_max_da as f64,
                            self.hbond_min_angle as f64,
                            self.xbond_min_angle as f64,
                            self.chalcogen_max as f64,
                            self.use_pbc,
                            600,
                        ));
                    }
                    if let Some(ref rep) = self.noncovalent_report {
                        ui.label(
                            RichText::new(format!(
                                "氢键 {} | 卤键 {} | 硫属锁 {} ({:.1} ms)",
                                rep.hbond_count, rep.xbond_count, rep.chalcogen_count, rep.elapsed_ms
                            ))
                            .strong(),
                        );
                    }
                });
                if let Some(ref rep) = self.noncovalent_report
                    && !rep.contacts.is_empty()
                {
                    egui::ScrollArea::both()
                        .id_salt("noncovalent_list_scroll")
                        .max_height(self.noncovalent_list_height.clamp(80.0, 520.0))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for c in rep.contacts.iter().take(60) {
                                let row = format!(
                                    "[{}] {} | d={:.2} Å, ∠={:.1}°",
                                    c.kind.label(zh),
                                    c.label,
                                    c.distance_ang,
                                    c.angle_deg
                                );
                                if ui.selectable_label(false, RichText::new(row).size(11.0)).clicked() {
                                    act.isolate_with_ghost = Some((
                                        vec![c.anchor_atom, c.center_atom, c.acceptor_atom],
                                        c.label.clone(),
                                    ));
                                }
                            }
                        });
                    crate::theme::draggable_hsplitter(
                        ui,
                        "noncovalent_list_hsplit",
                        &mut self.noncovalent_list_height,
                        80.0,
                        520.0,
                        dark,
                    );
                }
            },
        );
        ui.add_space(6.0);

        // 2. Spatial-Hash RDF + Coordination Number N(r) & 1D Density Profile
        studio_card(
            ui,
            dark,
            Some(if zh {
                "径向分布函数 RDF g(r) + 配位数 N(r) & 薄膜轴向密度剖面 ρ(z)"
            } else {
                "Spatial RDF g(r) + CN N(r) & 1D Density Profile ρ(z)"
            }),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    let w = (ui.available_width() * 0.40).clamp(76.0, 140.0);
                    ui.label("A:");
                    ui.add(egui::TextEdit::singleline(&mut legacy.rdf_group_a_expr).desired_width(w));
                    ui.label("B:");
                    ui.add(egui::TextEdit::singleline(&mut legacy.rdf_group_b_expr).desired_width(w));
                    if ui.button(if zh { "高速 RDF+N(r)" } else { "Fast RDF+N(r)" }).clicked() {
                        legacy.rdf_error = None;
                        if let Some(m) = mol {
                            let ga = eval_expr_indices(m, &legacy.rdf_group_a_expr, &BTreeSet::new());
                            let gb = eval_expr_indices(m, &legacy.rdf_group_b_expr, &BTreeSet::new());
                            let lbl = format!("{} ↔ {}", legacy.rdf_group_a_expr, legacy.rdf_group_b_expr);
                            match compute_rdf_with_cn(
                                m,
                                &lbl,
                                &ga,
                                &gb,
                                legacy.rdf_rmax_ang as f64,
                                legacy.rdf_dr_ang as f64,
                                self.use_pbc,
                            ) {
                                Ok(rep) => self.rdf_cn_report = Some(rep),
                                Err(e) => legacy.rdf_error = Some(e),
                            }
                        }
                    }
                });
                if let Some(ref rep) = self.rdf_cn_report {
                    ui.label(format!(
                        "主峰 r = {:.2} Å (g = {:.2}) · 末段累计配位数 N(r_max) = {:.2} ({:.1} ms)",
                        rep.peak_r,
                        rep.peak_g,
                        rep.cn_r.last().copied().unwrap_or(0.0),
                        rep.elapsed_ms
                    ));
                    draw_interactive_line_plot(
                        ui,
                        dark,
                        &format!("RDF g(r): {}", rep.label),
                        "r (Å)",
                        "g(r) / N(r)",
                        &[
                            PlotSeries {
                                label: "g(r)",
                                color: Color32::from_rgb(56, 189, 248),
                                xs: &rep.r_angstrom,
                                ys: &rep.g_r,
                            },
                            PlotSeries {
                                label: "N(r)",
                                color: Color32::from_rgb(249, 115, 22),
                                xs: &rep.r_angstrom,
                                ys: &rep.cn_r,
                            },
                        ],
                        plot_h,
                    );
                }

                ui.add_space(6.0);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label(if zh { "轴向密度剖面:" } else { "Density Axis:" });
                    ui.selectable_value(&mut self.density_axis, 0, "X");
                    ui.selectable_value(&mut self.density_axis, 1, "Y");
                    ui.selectable_value(&mut self.density_axis, 2, "Z");
                    ui.add(egui::TextEdit::singleline(&mut self.density_group_a).desired_width(110.0));
                    ui.add(egui::TextEdit::singleline(&mut self.density_group_b).desired_width(110.0));
                    if ui.button(if zh { "计算密度分布 ρ" } else { "Compute ρ(z)" }).clicked()
                        && let Some(m) = mol
                    {
                        let ga = eval_expr_indices(m, &self.density_group_a, &BTreeSet::new());
                        let gb = eval_expr_indices(m, &self.density_group_b, &BTreeSet::new());
                        match compute_density_profile(
                            m,
                            &[(&self.density_group_a, ga), (&self.density_group_b, gb)],
                            self.density_axis,
                            self.density_bins,
                        ) {
                            Ok(rep) => self.density_report = Some(rep),
                            Err(e) => legacy.rdf_error = Some(e),
                        }
                    }
                });
                if let Some(ref dp) = self.density_report
                    && dp.groups.len() >= 2
                {
                    let axis_name = ["X (Å)", "Y (Å)", "Z (Å)"][dp.axis as usize % 3];
                    draw_interactive_line_plot(
                        ui,
                        dark,
                        "轴向质量密度分布 ρ (g/cm³)",
                        axis_name,
                        "g/cm³",
                        &[
                            PlotSeries {
                                label: &dp.groups[0].name,
                                color: Color32::from_rgb(56, 189, 248),
                                xs: &dp.coords_ang,
                                ys: &dp.groups[0].mass_density_g_cm3,
                            },
                            PlotSeries {
                                label: &dp.groups[1].name,
                                color: Color32::from_rgb(249, 115, 22),
                                xs: &dp.coords_ang,
                                ys: &dp.groups[1].mass_density_g_cm3,
                            },
                        ],
                        plot_h,
                    );
                }
                if let Some(ref e) = legacy.rdf_error {
                    ui.colored_label(Color32::from_rgb(248, 113, 113), e);
                }
            },
        );
        ui.add_space(6.0);
        let xvg_act = legacy.ui_xvg_card(ui, dark, zh);
        if xvg_act.request_open_xvg {
            act.legacy.request_open_xvg = true;
        }
        if xvg_act.export_csv_content.is_some() {
            act.legacy.export_csv_content = xvg_act.export_csv_content;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn ui_qc_volume(
        &mut self,
        ui: &mut egui::Ui,
        qc: &mut QcVolumeStudio,
        dark: bool,
        zh: bool,
        plot_h: f32,
        act: &mut StudioAction,
    ) {
        let qca = qc.ui(ui, dark, zh);
        act.qc = qca;

        ui.add_space(6.0);
        studio_card(
            ui,
            dark,
            Some(if zh {
                "量化定量分析：ESP 极值 & MPI · RDG 2D-3D 框选联动 · 2D 切片平面"
            } else {
                "Quantitative QC: ESP Extrema & MPI · RDG 2D-3D Brush · 2D Slice"
            }),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(if zh {
                            "计算 ESP 表面指标 & 3D 极值点"
                        } else {
                            "Analyze ESP Extrema & MPI"
                        })
                        .clicked()
                    {
                        self.qc_analysis_error = None;
                        if let (Some(dens), Some(esp)) = (&qc.surface_grid, &qc.color_grid) {
                            match analyze_esp_surface(dens, esp, qc.isovalue) {
                                Ok(st) => self.esp_stats = Some(st),
                                Err(e) => self.qc_analysis_error = Some(e),
                            }
                        } else {
                            self.qc_analysis_error =
                                Some("请先加载主等值面 density.cub 与映射 totesp.cub".to_string());
                        }
                    }
                    ui.checkbox(
                        &mut self.show_esp_extrema_3d,
                        if zh { "3D 标出 Vs,max/Vs,min 极值球" } else { "Show 3D ESP Extrema" },
                    );
                    if ui
                        .button(if zh {
                            "生成 RDG 2D 散点图"
                        } else {
                            "Extract RDG 2D Scatter"
                        })
                        .clicked()
                    {
                        self.qc_analysis_error = None;
                        if let (Some(rdg), Some(sign)) = (&qc.surface_grid, &qc.color_grid) {
                            match extract_rdg_scatter(sign, rdg, 2.0, 5000) {
                                Ok(pts) => self.rdg_scatter = pts,
                                Err(e) => self.qc_analysis_error = Some(e),
                            }
                        } else {
                            self.qc_analysis_error =
                                Some("请先加载 RDG.cub 与 func1.cub".to_string());
                        }
                    }
                });

                if let Some(ref e) = self.qc_analysis_error {
                    ui.colored_label(Color32::from_rgb(248, 113, 113), e);
                }

                if let Some(ref st) = self.esp_stats {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "Vs,max = {:+.2} kcal/mol | Vs,min = {:+.2} kcal/mol | MPI = {:.2} kcal/mol",
                            st.vs_max_kcal, st.vs_min_kcal, st.mpi_kcal
                        ))
                        .strong(),
                    );
                    ui.label(format!(
                        "总面积 {:.1} Å² (正区 {:.1}, 负区 {:.1}) · 正均值 {:+.2}, 负均值 {:+.2} kcal/mol · 电荷平衡 ν = {:.3}, Π = {:.2}",
                        st.area_total_a2,
                        st.area_pos_a2,
                        st.area_neg_a2,
                        st.vs_pos_avg_kcal,
                        st.vs_neg_avg_kcal,
                        st.nu_balance,
                        st.pi_avg_dev_kcal
                    ));
                }

                if !self.rdg_scatter.is_empty() {
                    ui.add_space(6.0);
                    if draw_rdg_scatter_plot(
                        ui,
                        dark,
                        &self.rdg_scatter,
                        &mut self.rdg_brush,
                        &mut self.rdg_drag_anchor,
                        plot_h,
                    ) {
                        if let Some((lo, hi)) = self.rdg_brush {
                            act.sync_rdg_color_range = Some((lo, hi));
                        } else {
                            act.sync_rdg_color_range = Some((-0.035, 0.02));
                        }
                    }
                }

                ui.add_space(6.0);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.label(if zh { "2D 截面切片:" } else { "2D Slice:" });
                    ui.selectable_value(&mut self.slice_axis, 0, "YZ (X)");
                    ui.selectable_value(&mut self.slice_axis, 1, "XZ (Y)");
                    ui.selectable_value(&mut self.slice_axis, 2, "XY (Z)");
                    ui.checkbox(&mut self.slice_source_color_cube, if zh { "切映射Cube" } else { "Color Cube" });
                    ui.add(egui::Slider::new(&mut self.slice_frac, 0.0..=1.0).text("pos"));
                    if ui.small_button(if zh { "提取切片" } else { "Slice" }).clicked() {
                        let grid_opt = if self.slice_source_color_cube {
                            qc.color_grid.as_ref().or(qc.surface_grid.as_ref())
                        } else {
                            qc.surface_grid.as_ref()
                        };
                        if let Some(g) = grid_opt {
                            match extract_volume_slice(g, self.slice_axis, self.slice_frac) {
                                Ok(sl) => self.slice_2d = Some(sl),
                                Err(e) => self.qc_analysis_error = Some(e),
                            }
                        }
                    }
                });
                if let Some(ref sl) = self.slice_2d {
                    let span_abs = sl.min_val.abs().max(sl.max_val.abs()).max(1e-5);
                    let (vmin, vmax, cs) = if sl.min_val < 0.0 && sl.max_val > 0.0 {
                        (-span_abs, span_abs, HeatmapColorScale::BwrDiverging)
                    } else {
                        (sl.min_val, sl.max_val, HeatmapColorScale::Viridis)
                    };
                    draw_2d_heatmap_plot(
                        ui,
                        dark,
                        &sl.slice_label,
                        &sl.axis_u_label,
                        &sl.axis_v_label,
                        sl.width,
                        sl.height,
                        &sl.values,
                        vmin,
                        vmax,
                        cs,
                        (0.0, 1.0),
                        (0.0, 1.0),
                        plot_h,
                    );
                }
            },
        );
    }

    pub(crate) fn ui_export_hub(
        &self,
        ui: &mut egui::Ui,
        dark: bool,
        zh: bool,
        act: &mut StudioAction,
    ) {
        studio_card(
            ui,
            dark,
            Some(if zh {
                "科研数据与出版级矢量图形导出中心 (SVG / Origin CSV / Gaussian 16)"
            } else {
                "Publication Export Hub (Vector SVG / Origin CSV / Gaussian 16)"
            }),
            |ui| {
                let eco_style = molnova_science::EcoFigStyleV1::for_preset(
                    molnova_science::EcoFigPreset::AcsBold,
                );
                if let Some(ref rep) = self.osc_report {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(if zh { "导出取向分布直方图 (.svg)..." } else { "Export Tilt SVG..." }).clicked() {
                            act.export_svg_content = Some(molnova_science::export_ecofig_histogram_svg(
                                "OSC Conjugated Core Orientation",
                                "Tilt Angle (°)",
                                "Population (%)",
                                &rep.angle_bin_centers_deg,
                                &[
                                    ("Donor", &rep.donor_angle_hist),
                                    ("Acceptor", &rep.acceptor_angle_hist),
                                ],
                                &eco_style,
                            ));
                        }
                        if ui.button(if zh { "导出 OSC 统计报告 (.csv)..." } else { "Export OSC CSV..." }).clicked() {
                            let mut csv = String::from("angle_deg,donor_pct,acceptor_pct\n");
                            for (i, &ang) in rep.angle_bin_centers_deg.iter().enumerate() {
                                csv.push_str(&format!(
                                    "{:.1},{:.4},{:.4}\n",
                                    ang,
                                    rep.donor_angle_hist.get(i).copied().unwrap_or(0.0),
                                    rep.acceptor_angle_hist.get(i).copied().unwrap_or(0.0)
                                ));
                            }
                            csv.push_str(&format!(
                                "# Herman_S_Donor={:.4},Herman_S_Acceptor={:.4},Domain_D_nm={:.3},Domain_A_nm={:.3}\n",
                                rep.donor_herman_s,
                                rep.acceptor_herman_s,
                                rep.domain.donor_domain_nm,
                                rep.domain.acceptor_domain_nm
                            ));
                            act.legacy.export_csv_content = Some(csv);
                        }
                    });
                }
                if let Some(ref rep) = self.rdf_cn_report {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(if zh { "导出 RDF g(r) 矢量图 (.svg)..." } else { "Export RDF SVG..." }).clicked() {
                            act.export_svg_content = Some(molnova_science::export_ecofig_line_svg(
                                &format!("RDF g(r): {}", rep.label),
                                "r (Å)",
                                "g(r) / N(r)",
                                &[
                                    molnova_science::EcoLineSeries {
                                        label: "g(r)",
                                        color_override: None,
                                        xs: &rep.r_angstrom,
                                        ys: &rep.g_r,
                                    },
                                    molnova_science::EcoLineSeries {
                                        label: "N(r)",
                                        color_override: None,
                                        xs: &rep.r_angstrom,
                                        ys: &rep.cn_r,
                                    },
                                ],
                                &eco_style,
                            ));
                        }
                        if ui.button(if zh { "导出 RDF+N(r) 表格 (.csv)..." } else { "Export RDF CSV..." }).clicked() {
                            let mut csv = String::from("r_angstrom,g_r,cn_r\n");
                            for i in 0..rep.r_angstrom.len() {
                                csv.push_str(&format!(
                                    "{:.4},{:.6},{:.6}\n",
                                    rep.r_angstrom[i], rep.g_r[i], rep.cn_r[i]
                                ));
                            }
                            act.legacy.export_csv_content = Some(csv);
                        }
                    });
                }
                if let Some(ref msd) = self.msd_report {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(if zh { "导出 MSD(t) 矢量图 (.svg)..." } else { "Export MSD SVG..." }).clicked() {
                            act.export_svg_content = Some(molnova_science::export_ecofig_line_svg(
                                &format!("MSD(t) | D = {:.3e} cm²/s", msd.diffusion_cm2_per_s),
                                "Time (ps)",
                                "MSD (Å²)",
                                &[molnova_science::EcoLineSeries {
                                    label: "MSD",
                                    color_override: None,
                                    xs: &msd.times_ps,
                                    ys: &msd.msd_ang2,
                                }],
                                &eco_style,
                            ));
                        }
                        if ui.button(if zh { "导出 MSD 数据 (.csv)..." } else { "Export MSD CSV..." }).clicked() {
                            let mut csv = String::from("time_ps,msd_ang2\n");
                            for i in 0..msd.times_ps.len() {
                                csv.push_str(&format!("{:.6},{:.6}\n", msd.times_ps[i], msd.msd_ang2[i]));
                            }
                            act.legacy.export_csv_content = Some(csv);
                        }
                    });
                }
                if let Some(ref dp) = self.density_report
                    && dp.groups.len() >= 2
                {
                    ui.horizontal_wrapped(|ui| {
                        if ui.button(if zh { "导出轴向密度剖面 (.svg)..." } else { "Export Density SVG..." }).clicked() {
                            act.export_svg_content = Some(molnova_science::export_ecofig_line_svg(
                                "Axial Mass Density Profile",
                                "z (Å)",
                                "ρ(z) (g/cm³)",
                                &[
                                    molnova_science::EcoLineSeries {
                                        label: &dp.groups[0].name,
                                        color_override: None,
                                        xs: &dp.coords_ang,
                                        ys: &dp.groups[0].mass_density_g_cm3,
                                    },
                                    molnova_science::EcoLineSeries {
                                        label: &dp.groups[1].name,
                                        color_override: None,
                                        xs: &dp.coords_ang,
                                        ys: &dp.groups[1].mass_density_g_cm3,
                                    },
                                ],
                                &eco_style,
                            ));
                        }
                    });
                }
                if let Some(ref st) = self.esp_stats
                    && ui.button(if zh { "导出 ESP 表面统计与极值点 (.csv)..." } else { "Export ESP Stats CSV..." }).clicked()
                {
                        let mut csv = format!(
                            "# isovalue={},area_total_a2={:.2},vs_max_kcal={:.3},vs_min_kcal={:.3},mpi_kcal={:.3},nu={:.4},pi_kcal={:.3}\ntype,x_ang,y_ang,z_ang,esp_au,esp_kcal_mol\n",
                            st.isovalue, st.area_total_a2, st.vs_max_kcal, st.vs_min_kcal, st.mpi_kcal, st.nu_balance, st.pi_avg_dev_kcal
                        );
                        for ex in &st.extrema {
                            csv.push_str(&format!(
                                "{},{:.4},{:.4},{:.4},{:.6},{:.3}\n",
                                if ex.is_max { "Vs_max" } else { "Vs_min" },
                                ex.position[0],
                                ex.position[1],
                                ex.position[2],
                                ex.value_au,
                                ex.value_kcal
                            ));
                        }
                        act.legacy.export_csv_content = Some(csv);
                    }
                if self.osc_report.as_ref().is_some_and(|r| !r.dimers.is_empty()) {
                    ui.add_space(4.0);
                    if ui
                        .button(if zh {
                            "批量生成 Gaussian 16 电子耦合 3-SP 输入包..."
                        } else {
                            "Generate G16 3-SP Coupling Bundle..."
                        })
                        .clicked()
                    {
                        act.export_g16_bundle = true;
                    }
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new(if zh {
                        "提示：所有尚未触发的数据将在对应页签点选计算后自动出现在本导出中心。"
                    } else {
                        "Tip: Compute metrics in any tab to unlock their SVG/CSV/G16 exports here."
                    })
                    .small()
                    .color(Color32::from_rgb(148, 163, 184)),
                );
            },
        );
    }
}
