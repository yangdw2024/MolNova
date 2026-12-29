//! App — 应用状态与后台加载状态机

pub use crate::commands::{AppStateKind, Command, CommandOutcome, UndoableAction};
pub use crate::state::{AppState, DisplayMode, LoadStatus, MAX_RECENT_FILES};
use std::path::PathBuf;

pub type MolNovaApp = AppState;

impl AppState {
    /// 兼容接口：发起后台异步加载（转发至 open_file）
    pub fn start_load(&mut self, path: PathBuf) {
        self.open_file(path);
    }

    /// 渲染主桌面 egui 界面（科研工作室风格：顶部菜单与快捷栏、分页卡片式左侧工作区、3D 视口坐标轴 HUD、可折叠右侧检视器、底部状态栏）
    pub fn render_ui(&mut self, ui: &mut egui::Ui) {
        let zh = self.i18n.locale == crate::i18n::Locale::ZhCn;
        let dark = self.dark_mode;
        let active_pal = self.ui_theme.palette();
        let accent = self.ui_accent.resolve(active_pal.accent);
        let muted = active_pal.text_muted;

        // O(1) 缓存包围盒：仅当 load_generation 变化时才计算一次 bounding_box，杜绝每帧 O(N) 遍历数十万原子
        let current_bbox: Option<([f32; 3], [f32; 3])> = if self.active_scene.is_none() {
            self.cached_bbox = None;
            None
        } else if let Some((bbox_gen, bb)) = self.cached_bbox
            && bbox_gen == self.load_generation
        {
            Some(bb)
        } else {
            let computed = self.active_scene.as_ref().and_then(|m| m.bounding_box()).map(|(mn, mx)| {
                (
                    [mn[0] as f32, mn[1] as f32, mn[2] as f32],
                    [mx[0] as f32, mx[1] as f32, mx[2] as f32],
                )
            });
            self.cached_bbox = computed.map(|bb| (self.load_generation, bb));
            computed
        };

        self.render_top_bars_and_status(ui, zh, dark, accent, muted, current_bbox);
        self.render_left_sidebar(ui, zh, dark, accent, muted);

        // 6. 可折叠右侧原子属性检视器（选中原子或点击顶栏「检视器」时展开，释放宽屏 3D 画布）
        let mut right_panel_width = 0.0_f32;
        if self.show_right_inspector {
            let max_inspector_w = crate::theme::adaptive_panel_max_width(ui.ctx());
            let resp = egui::Panel::right("inspector_panel")
                .default_size(275.0)
                .size_range(190.0..=max_inspector_w)
                .resizable(true)
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(if zh { "原子与拓扑检视" } else { "Inspector" })
                                .strong()
                                .size(15.0)
                                .color(accent),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("×").clicked() {
                                self.show_right_inspector = false;
                            }
                        });
                    });
                    ui.separator();
                    egui::ScrollArea::vertical()
                        .id_salt("right_inspector_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let mol_arc = self.active_scene.clone();
                            let sel_clone = self.selected_atom.clone();
                            if let Some(jump_id) = self.inspector_panel.ui(
                                ui,
                                mol_arc.as_deref(),
                                sel_clone.as_ref(),
                            ) {
                                self.select_atom(jump_id);
                                self.pending_upload = true;
                            }
                        });
                });
            right_panel_width = resp.response.rect.width();
        }

        // 记录上下左右停靠面板扣除后的真实 3D 视口中心矩形，彻底消除侧栏遮挡与分子偏心裁切
        let central_rect = ui.available_rect_before_wrap();
        if central_rect.width() > 60.0 && central_rect.height() > 60.0 {
            self.last_central_rect = Some([
                central_rect.min.x,
                central_rect.min.y,
                central_rect.width(),
                central_rect.height(),
            ]);
        }

        // 6.5 3D 视口浮动原子/持久化测量虚线叠加（测量虚线与数值铭牌在有记录时始终可见）
        if (self.show_3d_labels || !self.measurement_panel.records.is_empty())
            && central_rect.width() > 80.0
            && central_rect.height() > 80.0
            && let Some(mol) = &self.active_scene
        {
            let vp = self.camera.wgpu_projection_matrix() * self.camera.view_matrix();
            let project_3d = |pos: [f64; 3]| -> Option<egui::Pos2> {
                let x = pos[0] as f32;
                let y = pos[1] as f32;
                let z = pos[2] as f32;
                let cx = vp[(0, 0)] * x + vp[(0, 1)] * y + vp[(0, 2)] * z + vp[(0, 3)];
                let cy = vp[(1, 0)] * x + vp[(1, 1)] * y + vp[(1, 2)] * z + vp[(1, 3)];
                let cz = vp[(2, 0)] * x + vp[(2, 1)] * y + vp[(2, 2)] * z + vp[(2, 3)];
                let cw = vp[(3, 0)] * x + vp[(3, 1)] * y + vp[(3, 2)] * z + vp[(3, 3)];
                if cw <= 1e-4 {
                    return None;
                }
                let ndc_x = cx / cw;
                let ndc_y = cy / cw;
                let ndc_z = cz / cw;
                if !(0.0..=1.0).contains(&ndc_z) {
                    return None;
                }
                let sx = central_rect.min.x + (ndc_x * 0.5 + 0.5) * central_rect.width();
                let sy = central_rect.min.y + (0.5 - ndc_y * 0.5) * central_rect.height();
                let p = egui::Pos2::new(sx, sy);
                central_rect.contains(p).then_some(p)
            };

            let painter = ui.ctx().layer_painter(egui::LayerId::new(
                egui::Order::Middle,
                egui::Id::from(egui::ViewportId::from_hash_of("molnova_3d_overlay_labels")),
            ));

            // 选中原子浮动铭牌
            if self.show_3d_labels
                && let Some(sel) = &self.selected_atom
                && let Some(sp) = project_3d(sel.position)
            {
                let label_text = format!(
                    "{} ({}) · {} #{} [ID {}]",
                    sel.atom_name, sel.element, sel.residue_name, sel.res_seq, sel.atom_id
                );
                let pill_pos = egui::Pos2::new(sp.x + 12.0, sp.y - 18.0);
                let galley = painter.layout_no_wrap(
                    label_text,
                    egui::FontId::proportional(11.5),
                    egui::Color32::WHITE,
                );
                let rect = egui::Rect::from_min_size(
                    pill_pos - egui::vec2(6.0, 3.0),
                    galley.size() + egui::vec2(12.0, 6.0),
                );
                painter.line_segment(
                    [sp, egui::Pos2::new(rect.min.x, rect.center().y)],
                    egui::Stroke::new(1.2, egui::Color32::from_rgb(56, 189, 248)),
                );
                painter.circle_stroke(
                    sp,
                    5.5,
                    egui::Stroke::new(1.6, egui::Color32::from_rgb(250, 204, 21)),
                );
                painter.rect(
                    rect,
                    egui::CornerRadius::same(5),
                    egui::Color32::from_rgba_unmultiplied(15, 23, 42, 220),
                    egui::Stroke::new(1.0, egui::Color32::from_rgb(56, 189, 248)),
                    egui::StrokeKind::Middle,
                );
                painter.galley(pill_pos, galley, egui::Color32::WHITE);
            }

            // 持久化几何测量虚线与中点读数徽章（距离/键角/二面角）
            for item in &self.measurement_panel.records {
                let label_val = format!("{:.2} {}", item.value, item.unit);
                let mut pts = Vec::new();
                for &ai_u32 in &item.atom_ids {
                    let ai = ai_u32 as usize;
                    if ai < mol.atoms.len() {
                        let p = [
                            mol.atoms.positions[ai * 3],
                            mol.atoms.positions[ai * 3 + 1],
                            mol.atoms.positions[ai * 3 + 2],
                        ];
                        if let Some(sp) = project_3d(p) {
                            pts.push(sp);
                        }
                    }
                }
                if pts.len() >= 2 {
                    for w in pts.windows(2) {
                        painter.add(egui::Shape::dashed_line(
                            &[w[0], w[1]],
                            egui::Stroke::new(2.0, egui::Color32::from_rgb(250, 204, 21)),
                            6.0,
                            4.0,
                        ));
                    }
                    for &pt in &pts {
                        painter.circle_filled(pt, 3.0, egui::Color32::from_rgb(250, 204, 21));
                    }
                    let mid = if pts.len() == 3 {
                        pts[1]
                    } else {
                        egui::Pos2::new(
                            pts.iter().map(|p| p.x).sum::<f32>() / pts.len() as f32,
                            pts.iter().map(|p| p.y).sum::<f32>() / pts.len() as f32,
                        )
                    };
                    let galley = painter.layout_no_wrap(
                        label_val,
                        egui::FontId::monospace(11.0),
                        egui::Color32::from_rgb(15, 23, 42),
                    );
                    let rect = egui::Rect::from_center_size(mid, galley.size() + egui::vec2(10.0, 4.0));
                    painter.rect(
                        rect,
                        egui::CornerRadius::same(4),
                        egui::Color32::from_rgb(250, 204, 21),
                        egui::Stroke::NONE,
                        egui::StrokeKind::Middle,
                    );
                    painter.galley(
                        rect.min + egui::vec2(5.0, 2.0),
                        galley,
                        egui::Color32::from_rgb(15, 23, 42),
                    );
                }
            }

            // 非共价作用（氢键/卤键/硫属锁）3D 彩色虚线叠加
            if self.show_3d_labels
                && self.analysis_studio.show_noncovalent_3d
                && let Some(ref rep) = self.analysis_studio.noncovalent_report
            {
                use molnova_science::advanced_analysis::NonCovalentKind;
                let n = mol.atoms.len();
                let mut drawn = 0usize;
                for c in &rep.contacts {
                    if drawn >= 160 {
                        break;
                    }
                    if c.center_atom >= n || c.acceptor_atom >= n {
                        continue;
                    }
                    let pa = [
                        mol.atoms.positions[c.center_atom * 3],
                        mol.atoms.positions[c.center_atom * 3 + 1],
                        mol.atoms.positions[c.center_atom * 3 + 2],
                    ];
                    let pb = [
                        mol.atoms.positions[c.acceptor_atom * 3],
                        mol.atoms.positions[c.acceptor_atom * 3 + 1],
                        mol.atoms.positions[c.acceptor_atom * 3 + 2],
                    ];
                    // Skip wrapping lines across PBC box
                    let d2 = (pa[0] - pb[0]).powi(2) + (pa[1] - pb[1]).powi(2) + (pa[2] - pb[2]).powi(2);
                    if d2 > 36.0 {
                        continue;
                    }
                    if let (Some(sa), Some(sb)) = (project_3d(pa), project_3d(pb)) {
                        let col = match c.kind {
                            NonCovalentKind::HydrogenBond => egui::Color32::from_rgb(34, 211, 238),
                            NonCovalentKind::HalogenBond => egui::Color32::from_rgb(232, 121, 249),
                            NonCovalentKind::ChalcogenLock => egui::Color32::from_rgb(250, 204, 21),
                        };
                        painter.add(egui::Shape::dashed_line(
                            &[sa, sb],
                            egui::Stroke::new(1.8, col),
                            5.0,
                            4.0,
                        ));
                        drawn += 1;
                    }
                }
            }

            // ESP 分子表面局部极大/极小值点 3D 标注球 + kcal/mol 标签
            if self.analysis_studio.show_esp_extrema_3d
                && let Some(ref st) = self.analysis_studio.esp_stats
            {
                for ex in &st.extrema {
                    if let Some(sp) = project_3d(ex.position) {
                        let dot_col = if ex.is_max {
                            egui::Color32::from_rgb(250, 204, 21)
                        } else {
                            egui::Color32::from_rgb(56, 189, 248)
                        };
                        painter.circle_filled(sp, 5.0, dot_col);
                        painter.circle_stroke(sp, 5.5, egui::Stroke::new(1.2, egui::Color32::BLACK));
                        let lbl = format!("{:+.1}", ex.value_kcal);
                        let galley = painter.layout_no_wrap(
                            lbl,
                            egui::FontId::monospace(10.5),
                            egui::Color32::WHITE,
                        );
                        let box_r = egui::Rect::from_min_size(
                            sp + egui::vec2(7.0, -9.0),
                            galley.size() + egui::vec2(8.0, 4.0),
                        );
                        painter.rect(
                            box_r,
                            egui::CornerRadius::same(4),
                            egui::Color32::from_rgba_unmultiplied(15, 23, 42, 215),
                            egui::Stroke::new(1.0, dot_col),
                            egui::StrokeKind::Middle,
                        );
                        painter.galley(box_r.min + egui::vec2(4.0, 2.0), galley, egui::Color32::WHITE);
                    }
                }
            }
        }

        // 6.6 3D 视口底部浮动「选中片段快捷操作条」+ 出版级 ESP Colorbar / 动态比例尺 Scale Bar
        if central_rect.width() > 160.0 && central_rect.height() > 160.0 {
            let canvas_is_dark = if self.use_custom_bg {
                (self.custom_bg_rgb[0] as u32 + self.custom_bg_rgb[1] as u32 + self.custom_bg_rgb[2] as u32) < 380
            } else {
                !matches!(self.backdrop, crate::theme::BackdropPreset::PaperWhite)
            };
            crate::qc_studio::draw_publication_viewport_overlays(
                ui.ctx(),
                central_rect,
                &self.qc_studio,
                &self.camera,
                canvas_is_dark,
            );
            if let Some(mol_arc) = self.active_scene.clone() {
                let bar_act = crate::components::draw_selection_action_bar(
                    ui.ctx(),
                    central_rect,
                    &mol_arc,
                    &mut self.selection,
                    &mut self.selection_panel.hidden_atoms,
                    &mut self.components,
                    zh,
                );
                if bar_act.visibility_changed || bar_act.selection_changed {
                    self.pending_upload = true;
                }
                if let Some(atoms) = bar_act.fit_bounds_atoms {
                    self.fit_camera_to_atoms(&atoms);
                }
                if let Some(ri) = bar_act.trigger_dimer_scan_res {
                    self.show_left_panel = true;
                    self.sidebar_tab = crate::theme::SidebarTab::Science;
                    self.analysis.sub_tab = crate::analysis::AnalysisSubTab::Dimer;
                    self.analysis.dimer_seed_res_idx = ri;
                    if let Ok(list) = crate::analysis::scan_dimers(
                        &mol_arc,
                        ri as u32,
                        self.analysis.dimer_cutoff_ang as f64,
                        &self.analysis.dimer_partner_filter,
                        self.analysis.dimer_use_pbc,
                        self.analysis.dimer_heavy_only_dist,
                        self.analysis.dimer_max_results,
                    ) {
                        self.analysis.dimer_status = Some(format!(
                            "已自动扫描种子残基 #{ri}：找到 {} 组近邻 Dimer",
                            list.len()
                        ));
                        self.analysis.dimer_results = list;
                    }
                }
                if let Some(msg) = bar_act.toast {
                    self.status_toast = Some(msg);
                }
            }
        }

        // 7. 3D 视口右上角浮动坐标轴 Gizmo + 精确旋转 + 视角/投影/背景色快捷控制胶囊
        let hud_action = crate::theme::draw_viewport_hud(
            ui.ctx(),
            &self.camera,
            dark,
            self.backdrop,
            right_panel_width,
            &mut self.hud_rot_axis,
            &mut self.hud_rot_step_deg,
            zh,
        );
        if let Some(sv) = hud_action.standard_view {
            self.camera.set_standard_view(sv, current_bbox);
        }
        if let Some((axis_idx, deg)) = hud_action.rotate_local_deg {
            self.camera.rotate_camera_local_deg(axis_idx, deg);
        }
        if let Some(zoom_k) = hud_action.zoom_factor {
            self.camera.scale_view_by(zoom_k);
        }
        if hud_action.fit_bounds {
            self.dispatch(Command::FitBounds);
        }
        if hud_action.toggle_projection {
            self.camera.projection = match self.camera.projection {
                molnova_render::camera::ProjectionMode::Perspective => {
                    molnova_render::camera::ProjectionMode::Orthographic
                }
                molnova_render::camera::ProjectionMode::Orthographic => {
                    molnova_render::camera::ProjectionMode::Perspective
                }
            };
        }
        if let Some(bp) = hud_action.backdrop {
            self.use_custom_bg = false;
            self.backdrop = bp;
            self.pending_upload = true;
        }

        // 8. 空场景欢迎引导浮层（精美科研卡片）
        if self.active_scene.is_none()
            && !matches!(self.load_status, LoadStatus::Loading { .. })
            && !self.open_dialog_open
        {
            egui::Area::new(egui::Id::from(egui::ViewportId::from_hash_of(
                "welcome_overlay",
            )))
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::window(ui.style())
                    .inner_margin(egui::Margin::same(28))
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                egui::RichText::new(format!("MolNova v{}", env!("CARGO_PKG_VERSION")))
                                    .size(26.0)
                                    .strong()
                                    .color(accent),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(if zh {
                                    "原生 Rust · GPU 加速分子与体数据桌面工作台"
                                } else {
                                    "Native Rust · GPU-Accelerated Molecular Studio"
                                })
                                .size(14.0)
                                .color(muted),
                            );
                            ui.add_space(18.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new(if zh {
                                                "  打开分子文件...  "
                                            } else {
                                                "  Open Molecular File...  "
                                            })
                                            .size(14.5)
                                            .strong(),
                                        )
                                        .fill(egui::Color32::from_rgb(37, 99, 235)),
                                    )
                                    .clicked()
                                {
                                    self.pending_native_open = true;
                                }
                                ui.add_space(10.0);
                                if ui
                                    .button(
                                        egui::RichText::new(if zh {
                                            "  加载示例分子 (咖啡因)  "
                                        } else {
                                            "  Load Sample (Caffeine)  "
                                        })
                                        .size(14.5),
                                    )
                                    .clicked()
                                {
                                    self.load_sample_caffeine();
                                }
                            });
                            ui.add_space(16.0);
                            ui.label(
                                egui::RichText::new(if zh {
                                    "支持直接拖入 .pdb / .gro / .xyz / .mol2 / .sdf / .poscar / .cube 等结构文件"
                                } else {
                                    "Drag & drop .pdb / .gro / .xyz / .mol2 / .sdf / .poscar / .cube files here"
                                })
                                .small()
                                .color(muted),
                            );
                            ui.label(
                                egui::RichText::new(if zh {
                                    "左键 360° 自由轨迹球旋转 · 右键/中键平移 · 滚轮缩放 · 点击拾取原子 · F 适配视野"
                                } else {
                                    "Left-drag 360° trackball · Right/Mid pan · Scroll zoom · Click pick · F fit"
                                })
                                .small()
                                .color(muted),
                            );
                        });
                    });
            });
        }

        // 9. 浮动功能窗口：关于 MolNova
        if self.show_about_dialog {
            let mut open = self.show_about_dialog;
            let info = self
                .about_info
                .clone()
                .unwrap_or_else(|| crate::about::AboutInfo::collect(None));
            egui::Window::new(self.tr("menu.help.about", &[]))
                .open(&mut open)
                .resizable(true)
                .collapsible(true)
                .constrain_to(crate::theme::unconfined_window_rect(ui.ctx()))
                .default_pos(crate::theme::centered_window_pos(ui.ctx(), 480.0, 420.0))
                .default_width(480.0)
                .show(ui.ctx(), |ui| {
                    egui::ScrollArea::both()
                        .id_salt("about_dialog_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.heading(format!("{} ({})", info.product_name, info.semver));
                            ui.label(&info.license_summary);
                            ui.separator();
                            ui.label(format!("GPU: {}", info.gpu_device_summary));
                            ui.label(format!(
                                "{}: {}",
                                if zh { "日志目录" } else { "Log Dir" },
                                info.crash_log_dir.display()
                            ));
                            ui.add_space(4.0);
                            ui.colored_label(
                                egui::Color32::from_rgb(240, 190, 80),
                                &info.signing_disclosure,
                            );
                            ui.add_space(4.0);
                            ui.label(&info.terms_of_use);
                            ui.separator();
                            ui.collapsing(
                                if zh { "第三方开源许可" } else { "Third-Party Licenses" },
                                |ui| {
                                    for dep in &info.third_party_licenses {
                                        ui.label(format!(
                                            "• {} ({}) — {}",
                                            dep.name, dep.license, dep.role
                                        ));
                                    }
                                },
                            );
                        });
                });
            self.show_about_dialog = open;
        }

        // 浮动窗口：视图预设与书签
        if self.show_view_window {
            let mut open = self.show_view_window;
            egui::Window::new(if zh { "视图预设与书签" } else { "View Presets & Bookmarks" })
                .open(&mut open)
                .resizable(true)
                .collapsible(true)
                .constrain_to(crate::theme::unconfined_window_rect(ui.ctx()))
                .show(ui.ctx(), |ui| {
                    egui::ScrollArea::both()
                        .id_salt("view_presets_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let mol_ref = self.active_scene.as_deref();
                            let _ = self
                                .view_panel
                                .ui(ui, &mut self.camera, self.window_size, mol_ref);
                        });
                });
            self.show_view_window = open;
        }

        // 浮动窗口：受限 JSON 宏控制台
        if self.show_console_window {
            let mut open = self.show_console_window;
            let sandbox = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            let mol_ref = self.active_scene.as_deref();
            egui::Window::new(if zh { "JSON 宏控制台" } else { "Macro Console" })
                .open(&mut open)
                .resizable(true)
                .collapsible(true)
                .constrain_to(crate::theme::unconfined_window_rect(ui.ctx()))
                .default_pos(crate::theme::centered_window_pos(ui.ctx(), 460.0, 380.0))
                .default_width(460.0)
                .show(ui.ctx(), |ui| {
                    egui::ScrollArea::both()
                        .id_salt("json_macro_console_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let _ = self.console_panel.ui(ui, &sandbox, mol_ref);
                        });
                });
            self.show_console_window = open;
        }

        // 浮动窗口：体数据网格面板
        if self.show_volume_window {
            let mut open = self.show_volume_window;
            egui::Window::new(if zh { "体数据网格面板" } else { "Volume Grid Panel" })
                .open(&mut open)
                .resizable(true)
                .collapsible(true)
                .constrain_to(crate::theme::unconfined_window_rect(ui.ctx()))
                .show(ui.ctx(), |ui| {
                    egui::ScrollArea::both()
                        .id_salt("volume_grid_panel_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let _ = self.volume_panel.ui(ui, None);
                        });
                });
            self.show_volume_window = open;
        }

        // 浮动窗口：全 118 号 Google 风格元素周期表 + 专业 2D HSV/RGB/Hex 调色器
        if self.show_periodic_table {
            let mut open = self.show_periodic_table;
            let mol_ref = self.active_scene.as_deref();
            let changed = crate::periodic_table::render_periodic_table_window(
                ui.ctx(),
                &mut open,
                mol_ref,
                &mut self.color_palette,
                &mut self.custom_colors,
                &mut self.use_custom_bg,
                &mut self.custom_bg_rgb,
                &mut self.unit_cell_rgb,
                &mut self.pro_color_picker,
                dark,
                zh,
            );
            if changed {
                self.pending_upload = true;
            }
            self.show_periodic_table = open;
        }

        // 浮动窗口：全局界面主题（8套预览卡 + 7色强调色）& 6套静态专业字体 + 本机字体导入
        if self.show_appearance_window {
            let mut open = self.show_appearance_window;
            egui::Window::new(if zh {
                "全局外观 · 8套设计师主题 & 6套静态字体"
            } else {
                "Global Appearance · Themes & Typography"
            })
            .open(&mut open)
            .resizable(true)
            .collapsible(true)
            .constrain_to(crate::theme::unconfined_window_rect(ui.ctx()))
            .default_pos(egui::pos2(330.0, 96.0))
            .default_width(560.0)
            .default_height(620.0)
            .show(ui.ctx(), |ui| {
                egui::ScrollArea::both()
                    .id_salt("appearance_studio_outer_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                let pal_now = self.ui_theme.palette();
                let accent_now = self.ui_accent.resolve(pal_now.accent);
                let title_tint = if pal_now.is_dark {
                    egui::Color32::from_rgb(
                        accent_now.r().saturating_add(55),
                        accent_now.g().saturating_add(55),
                        accent_now.b().saturating_add(55),
                    )
                } else {
                    accent_now
                };

                // 1. 8 套主题可视化预览卡（每张卡严格展示该主题真实底色/卡片/强调色，文字始终使用当前主题高对比主色，杜绝白底白字）
                ui.label(
                    egui::RichText::new(if zh {
                        "1. 全局界面配色主题（点击即切换）"
                    } else {
                        "1. Global UI Themes"
                    })
                    .strong()
                    .color(title_tint),
                );
                ui.add_space(6.0);

                egui::Grid::new("theme_preview_grid")
                    .num_columns(2)
                    .spacing([8.0, 8.0])
                    .show(ui, |ui| {
                        for (idx, th) in crate::theme::UiThemePreset::ALL.iter().copied().enumerate() {
                            let tp = th.palette();
                            let active = self.ui_theme == th;
                            let card_w = 252.0;
                            let card_h = 44.0;
                            let (rect, resp) = ui.allocate_exact_size(
                                egui::vec2(card_w, card_h),
                                egui::Sense::click(),
                            );
                            let painter = ui.painter_at(rect);

                            // 外卡背景用当前主题的控件底色，文字绝对高对比可读
                            let outer_bg = if active {
                                if pal_now.is_dark {
                                    egui::Color32::from_rgba_unmultiplied(
                                        accent_now.r(),
                                        accent_now.g(),
                                        accent_now.b(),
                                        34,
                                    )
                                } else {
                                    egui::Color32::from_rgba_unmultiplied(
                                        accent_now.r(),
                                        accent_now.g(),
                                        accent_now.b(),
                                        24,
                                    )
                                }
                            } else if resp.hovered() {
                                pal_now.control_hover
                            } else {
                                pal_now.control_bg
                            };
                            let outer_stroke = if active {
                                egui::Stroke::new(1.8, accent_now)
                            } else if resp.hovered() {
                                egui::Stroke::new(1.0, pal_now.border_hover)
                            } else {
                                egui::Stroke::new(1.0, pal_now.border)
                            };
                            painter.rect(
                                rect,
                                egui::CornerRadius::same(7),
                                outer_bg,
                                outer_stroke,
                                egui::StrokeKind::Middle,
                            );

                            // 左侧迷你三色预览条（主底色 + 卡片色 + 强调圆点）
                            let sw_rect = egui::Rect::from_min_size(
                                egui::pos2(rect.min.x + 8.0, rect.min.y + 8.0),
                                egui::vec2(44.0, 28.0),
                            );
                            painter.rect(
                                sw_rect,
                                egui::CornerRadius::same(5),
                                tp.panel_bg,
                                egui::Stroke::new(1.0, tp.border),
                                egui::StrokeKind::Middle,
                            );
                            let mini_card = egui::Rect::from_min_max(
                                egui::pos2(sw_rect.min.x + 14.0, sw_rect.min.y + 4.0),
                                egui::pos2(sw_rect.max.x - 4.0, sw_rect.max.y - 4.0),
                            );
                            painter.rect_filled(mini_card, egui::CornerRadius::same(3), tp.card_bg);
                            painter.circle_filled(
                                egui::pos2(mini_card.center().x, mini_card.center().y),
                                4.5,
                                tp.accent,
                            );

                            // 右侧主题名称与明暗标签（严格使用 pal_now.text_primary，绝无低对比）
                            painter.text(
                                egui::pos2(sw_rect.max.x + 10.0, rect.min.y + 13.0),
                                egui::Align2::LEFT_CENTER,
                                th.label(zh),
                                egui::FontId::proportional(12.8),
                                pal_now.text_primary,
                            );
                            let sub = match (tp.is_dark, active, zh) {
                                (_, true, true) => "当前使用中",
                                (_, true, false) => "Active",
                                (true, false, true) => "暗色系",
                                (true, false, false) => "Dark",
                                (false, false, true) => "浅色系",
                                (false, false, false) => "Light",
                            };
                            painter.text(
                                egui::pos2(sw_rect.max.x + 10.0, rect.min.y + 30.0),
                                egui::Align2::LEFT_CENTER,
                                sub,
                                egui::FontId::proportional(10.8),
                                if active { title_tint } else { pal_now.text_muted },
                            );

                            if resp.clicked() {
                                self.set_ui_theme(th);
                                self.backdrop = if tp.is_dark {
                                    crate::theme::BackdropPreset::Obsidian
                                } else {
                                    crate::theme::BackdropPreset::PaperWhite
                                };
                            }
                            if idx % 2 == 1 {
                                ui.end_row();
                            }
                        }
                    });

                // 1.5 强调色自由搭配条
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(if zh { "强调色:" } else { "Accent:" })
                            .small()
                            .color(pal_now.text_muted),
                    );
                    for ac in crate::theme::UiAccentChoice::ALL {
                        let col = ac.resolve(pal_now.accent);
                        let active = self.ui_accent == ac;
                        let (r, resp) = ui.allocate_exact_size(
                            egui::vec2(62.0, 24.0),
                            egui::Sense::click(),
                        );
                        let p = ui.painter_at(r);
                        p.rect(
                            r,
                            egui::CornerRadius::same(12),
                            if active { pal_now.control_hover } else { pal_now.control_bg },
                            egui::Stroke::new(if active { 1.6 } else { 1.0 }, if active { col } else { pal_now.border }),
                            egui::StrokeKind::Middle,
                        );
                        p.circle_filled(egui::pos2(r.min.x + 11.0, r.center().y), 5.0, col);
                        p.text(
                            egui::pos2(r.min.x + 21.0, r.center().y),
                            egui::Align2::LEFT_CENTER,
                            ac.label(zh),
                            egui::FontId::proportional(11.0),
                            pal_now.text_primary,
                        );
                        if resp.clicked() {
                            self.ui_accent = ac;
                        }
                    }
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                // 2. 6 套静态清晰字体方案 + 本机任意字体文件导入
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(if zh {
                            "2. 全局高清静态字体方案（已彻底剔除发细可变字体）"
                        } else {
                            "2. Crisp Static Typography Schemes"
                        })
                        .strong()
                        .color(title_tint),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button(if zh {
                                "导入本机字体 (.ttf/.otf)..."
                            } else {
                                "Import Font File..."
                            })
                            .clicked()
                        {
                            self.pending_native_open_font = true;
                        }
                    });
                });
                if let Some(ref cf) = self.custom_font_path {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}: {}",
                            if zh { "当前已导入自定义字体" } else { "Custom font active" },
                            cf.file_name().and_then(|n| n.to_str()).unwrap_or("")
                        ))
                        .small()
                        .color(title_tint),
                    );
                }
                ui.add_space(4.0);

                egui::ScrollArea::vertical()
                    .id_salt("appearance_fonts_scroll")
                    .max_height(225.0)
                    .show(ui, |ui| {
                        for fp in crate::i18n::UiFontPreset::ALL {
                            let active =
                                self.custom_font_path.is_none() && self.ui_font_preset == fp;
                            egui::Frame::NONE
                                .fill(if active {
                                    if pal_now.is_dark {
                                        egui::Color32::from_rgba_unmultiplied(
                                            accent_now.r(),
                                            accent_now.g(),
                                            accent_now.b(),
                                            30,
                                        )
                                    } else {
                                        egui::Color32::from_rgba_unmultiplied(
                                            accent_now.r(),
                                            accent_now.g(),
                                            accent_now.b(),
                                            20,
                                        )
                                    }
                                } else {
                                    pal_now.control_bg
                                })
                                .stroke(egui::Stroke::new(
                                    if active { 1.5 } else { 1.0 },
                                    if active { accent_now } else { pal_now.border },
                                ))
                                .corner_radius(egui::CornerRadius::same(6))
                                .inner_margin(egui::Margin::same(7))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    if ui
                                        .radio(active, egui::RichText::new(fp.label(zh)).strong())
                                        .clicked()
                                    {
                                        self.custom_font_path = None;
                                        self.ui_font_preset = fp;
                                    }
                                    ui.label(
                                        egui::RichText::new(fp.description(zh))
                                            .small()
                                            .color(pal_now.text_muted),
                                    );
                                });
                            ui.add_space(4.0);
                        }
                    });

                ui.add_space(6.0);
                ui.separator();
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(if zh { "3. 排版比例与圆角" } else { "3. Scale & Radius" })
                            .strong()
                            .color(title_tint),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button(if zh { "恢复默认" } else { "Reset Defaults" })
                            .clicked()
                        {
                            self.ui_font_scale = 1.0;
                            self.ui_corner_radius = 6;
                            self.ui_accent = crate::theme::UiAccentChoice::ThemeDefault;
                            self.custom_font_path = None;
                            self.ui_font_preset = crate::i18n::UiFontPreset::StudioYaHei;
                            self.set_ui_theme(crate::theme::UiThemePreset::LinearCharcoal);
                        }
                    });
                });
                ui.add(
                    egui::Slider::new(&mut self.ui_font_scale, 0.85..=1.35)
                        .text(if zh { "全局字号倍率" } else { "Font Scale" }),
                );
                ui.add(
                    egui::Slider::new(&mut self.ui_corner_radius, 2..=12)
                        .text(if zh { "卡片圆角 px" } else { "Corner Radius" }),
                );
                    });
            });
            self.show_appearance_window = open;
        }

        // 13. 内置 VMD-Tcl 兼容命令控制台 & 脚本运行器浮动窗口
        crate::vmd_tcl::ui_tcl_console_window(self, ui.ctx());

        // 14. 独立宽屏科研分析工作室窗口（大尺寸交互图表 + 2D↔3D 实时联动）
        if self.analysis_studio.detached_window_open {
            let mol_arc = self.active_scene.clone();
            let sel_atom_id = self.selected_atom.as_ref().map(|s| s.atom_id);
            let sel_set: std::collections::BTreeSet<molnova_core::atom::AtomId> =
                self.selection.iter().collect();
            let sa = self.analysis_studio.ui_detached_window(
                ui.ctx(),
                mol_arc.as_deref(),
                &mut self.trajectory,
                sel_atom_id,
                &sel_set,
                &mut self.analysis,
                &mut self.qc_studio,
                &mut self.osc_panel,
                dark,
                zh,
            );
            self.apply_studio_action(sa, zh);
        }

        // 15. 统一「导出中心」浮动窗口（PNG/TIFF/SVG · PDB/GRO/XYZ/MOL/GJF/ORCA · OBJ/STL · CSV/LaTeX · Tcl）
        if self.export_studio.open {
            let mol_arc = self.active_scene.clone();
            let mol_name = self.molecule_name().to_string();
            let tcl_snap = self.generate_scene_tcl_snapshot();
            let scene_v1_snap = self.generate_scene_v1_json();
            if let Some(exp_act) = crate::export_studio::ui_export_studio_window(
                ui.ctx(),
                &mut self.export_studio,
                mol_arc.as_deref(),
                &mol_name,
                &self.camera,
                &self.selection,
                &self.selection_panel.hidden_atoms,
                &tcl_snap,
                &scene_v1_snap,
                dark,
                zh,
            ) {
                self.pending_export_action = Some(exp_act);
            }
        }

        // 16. 透明「白盒可调工作流配方」浮动窗口
        if self.workflow_studio.open {
            let resnames: Vec<String> = self
                .components
                .classes
                .iter()
                .map(|c| c.res_name.clone())
                .collect();
            if let Some(wf_act) = crate::workflows::ui_workflow_studio_window(
                ui.ctx(),
                &mut self.workflow_studio,
                &resnames,
                dark,
                zh,
            ) {
                match wf_act {
                    crate::workflows::WorkflowAction::SendTclToConsole(tcl) => {
                        self.tcl_console.script_buffer = tcl;
                        self.show_tcl_console = true;
                        self.workflow_studio
                            .push_log("已将当前勾选配方翻译为 VMD-Tcl 脚本并送入控制台");
                    }
                    crate::workflows::WorkflowAction::RunActiveRecipe => {
                        use crate::workflows::RecipeKind;
                        let mut summary = Vec::new();
                        match self.workflow_studio.active_recipe {
                            RecipeKind::OscBlend => {
                                if self.workflow_studio.osc_step_hide_h {
                                    self.hide_hydrogens = true;
                                    summary.push("隐藏H".to_string());
                                }
                                let layers = self.workflow_studio.build_osc_layers();
                                if !layers.is_empty() {
                                    summary.push(format!("生成{}个图层", layers.len()));
                                    self.layers = layers;
                                    self.multi_layer_enabled = true;
                                }
                                if self.workflow_studio.osc_step_camera_bg {
                                    if self.workflow_studio.osc_white_bg {
                                        self.use_custom_bg = false;
                                        self.backdrop = crate::theme::BackdropPreset::PaperWhite;
                                        summary.push("论文白底".to_string());
                                    }
                                    if self.workflow_studio.osc_ortho {
                                        self.camera.projection =
                                            molnova_render::camera::ProjectionMode::Orthographic;
                                        summary.push("正交投影".to_string());
                                    }
                                    self.show_unit_cell = self.workflow_studio.osc_show_box;
                                }
                            }
                            RecipeKind::VestaCrystal => {
                                if self.workflow_studio.vesta_step_palette {
                                    self.multi_layer_enabled = false;
                                    self.licorice_mode = false;
                                    self.color_palette = crate::workflows::VESTA_DEFAULT_PALETTE;
                                    self.shading_style = crate::workflows::VESTA_DEFAULT_SHADING;
                                    summary.push("VESTA配色+球棍".to_string());
                                }
                                if self.workflow_studio.vesta_step_white_ortho {
                                    self.use_custom_bg = false;
                                    self.backdrop = crate::theme::BackdropPreset::PaperWhite;
                                    self.camera.projection =
                                        molnova_render::camera::ProjectionMode::Orthographic;
                                    summary.push("白底+正交".to_string());
                                }
                                if self.workflow_studio.vesta_step_box {
                                    self.show_unit_cell = true;
                                    summary.push("晶胞框".to_string());
                                }
                                if self.workflow_studio.vesta_step_supercell {
                                    self.supercell = self.workflow_studio.vesta_supercell;
                                    summary.push(format!(
                                        "扩胞{}x{}x{}",
                                        self.supercell[0], self.supercell[1], self.supercell[2]
                                    ));
                                }
                            }
                            RecipeKind::HostGuestContrast => {
                                let layers = self.workflow_studio.build_host_guest_layers();
                                if !layers.is_empty() {
                                    summary.push(format!("主客体{}图层", layers.len()));
                                    self.layers = layers;
                                    self.multi_layer_enabled = true;
                                }
                                if self.workflow_studio.hg_step_clay_fit {
                                    self.shading_style =
                                        molnova_render::renderer::ShadingStyle::SoftClay;
                                    self.dispatch(Command::FitBounds);
                                    summary.push("柔光黏土+适配".to_string());
                                }
                            }
                        }
                        self.pending_upload = true;
                        let log_line = if summary.is_empty() {
                            "未勾选任何步骤（场景未变更）".to_string()
                        } else {
                            format!("已执行: {}", summary.join(" · "))
                        };
                        self.workflow_studio.push_log(log_line.clone());
                        self.status_toast = Some(log_line);
                    }
                }
            }
        }

        // PR 3: Explorer Mode HUD (crosshair, 3D box mini-map, rider trail, microenvironment card)
        if self.explorer.enabled {
            let cell_opt = self.active_scene.as_ref().and_then(|m| m.cell.as_ref());
            crate::explorer::draw_explorer_hud(ui.ctx(), &self.camera, cell_opt, &mut self.explorer, zh);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn wait_for_load(app: &mut MolNovaApp) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.active_job.is_some() && Instant::now() < deadline {
            app.poll_load();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(app.active_job.is_none(), "load job timed out");
    }

    #[test]
    fn verify_f1_07_load_job_and_scene_preservation() {
        let workspace_root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        let minimal_pdb = workspace_root
            .join("tests")
            .join("fixtures")
            .join("minimal.pdb");

        let mut app = MolNovaApp::new();
        // 1. 正例：异步加载成功并提交有效 Molecule
        app.start_load(minimal_pdb);
        wait_for_load(&mut app);
        assert_eq!(app.load_status, LoadStatus::Ready);
        assert_eq!(app.active_scene.as_ref().unwrap().atom_count(), 2);

        // 记录当前场景指针与相机状态
        let prev_ptr = Arc::as_ptr(app.active_scene.as_ref().unwrap());
        let prev_camera_eye = app.camera.eye;

        // 2. 反例：加载不存在/坏文件失败时，必须保留上一个有效场景和相机
        app.start_load(
            workspace_root
                .join("tests")
                .join("fixtures")
                .join("missing.pdb"),
        );
        wait_for_load(&mut app);
        assert!(matches!(app.load_status, LoadStatus::Error(_)));
        assert_eq!(
            Arc::as_ptr(app.active_scene.as_ref().unwrap()),
            prev_ptr,
            "failed load must preserve previous scene"
        );
        assert_eq!(app.camera.eye, prev_camera_eye);

        // 3. 反例/边界：取消加载同样保留旧场景，且含中文/空格路径可正常触发错误而不 panic
        app.start_load(PathBuf::from("不存在的路径 测试/bad.gro"));
        app.cancel_load();
        assert_eq!(app.load_status, LoadStatus::Ready);
        assert_eq!(Arc::as_ptr(app.active_scene.as_ref().unwrap()), prev_ptr);
    }
}
