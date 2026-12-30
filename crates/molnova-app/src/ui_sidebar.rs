//! Left tabbed studio sidebar (Scene / Style / Tools / Science) for `AppState`.

use crate::commands::Command;
use crate::state::{AppState, DisplayMode};

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_left_sidebar(
        &mut self,
        ui: &mut egui::Ui,
        zh: bool,
        dark: bool,
        accent: egui::Color32,
        muted: egui::Color32,
    ) {
        // 5. 左侧分页卡片式工作室侧栏（结构 | 渲染 | 工具 | 分析）
        if self.show_left_panel {
            let max_panel_w = crate::theme::adaptive_panel_max_width(ui.ctx());
            egui::Panel::left("left_control_panel")
                .default_size(300.0)
                .size_range(190.0..=max_panel_w)
                .resizable(true)
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    ui.add_space(4.0);
                    // 顶部分段标签栏（窄侧栏下自动换行，避免撑宽面板）
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        use crate::theme::SidebarTab;
                        for (tab, cn, en) in [
                            (SidebarTab::Structure, "结构", "Scene"),
                            (SidebarTab::Style, "渲染", "Style"),
                            (SidebarTab::Tools, "工具", "Tools"),
                            (SidebarTab::Science, "分析", "Science"),
                        ] {
                            let selected = self.sidebar_tab == tab;
                            if ui
                                .selectable_label(
                                    selected,
                                    egui::RichText::new(if zh { cn } else { en }).strong(),
                                )
                                .clicked()
                            {
                                self.sidebar_tab = tab;
                            }
                        }
                    });
                    ui.add_space(6.0);

                    let sidebar_inner_w = (ui.available_width() - 4.0).max(160.0);
                    egui::ScrollArea::vertical()
                        .id_salt("left_sidebar_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let content_w = (ui.available_width() - 8.0).clamp(150.0, sidebar_inner_w);
                            ui.set_max_width(content_w);
                            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                            ui.spacing_mut().slider_width =
                                (content_w - 120.0).clamp(56.0, 175.0);
                            match self.sidebar_tab {
                                crate::theme::SidebarTab::Structure => {
                                    // 分子概览指标卡
                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh { "分子概览" } else { "Molecule Summary" }),
                                        |ui| {
                                            if let Some(scene) = &self.active_scene {
                                                ui.label(
                                                    egui::RichText::new(self.molecule_name())
                                                        .strong()
                                                        .size(14.0),
                                                );
                                                ui.add_space(4.0);
                                                ui.columns(2, |cols| {
                                                    cols[0].label(
                                                        egui::RichText::new(if zh {
                                                            "原子总数"
                                                        } else {
                                                            "Atoms"
                                                        })
                                                        .small()
                                                        .color(muted),
                                                    );
                                                    cols[0].label(
                                                        egui::RichText::new(format!(
                                                            "{}",
                                                            scene.atom_count()
                                                        ))
                                                        .strong()
                                                        .size(15.0)
                                                        .color(accent),
                                                    );
                                                    cols[1].label(
                                                        egui::RichText::new(if zh {
                                                            "化学键"
                                                        } else {
                                                            "Bonds"
                                                        })
                                                        .small()
                                                        .color(muted),
                                                    );
                                                    cols[1].label(
                                                        egui::RichText::new(format!(
                                                            "{}",
                                                            scene.bond_count()
                                                        ))
                                                        .strong()
                                                        .size(15.0),
                                                    );
                                                });
                                                if let Some(ref cell) = scene.cell {
                                                    ui.add_space(4.0);
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "{}: {:.1} × {:.1} × {:.1} Å",
                                                            if zh { "晶胞" } else { "Box" },
                                                            cell.a,
                                                            cell.b,
                                                            cell.c
                                                        ))
                                                        .small()
                                                        .color(muted),
                                                    );
                                                }
                                            } else {
                                                ui.label(
                                                    egui::RichText::new(
                                                        self.tr("panel.no_molecule", &[]),
                                                    )
                                                    .color(muted),
                                                );
                                            }
                                        },
                                    );

                                    ui.add_space(8.0);

                                    // 多模型对比与 Kabsch 刚体叠合卡片（v4.3.7）
                                    if self.active_scene.is_some() {
                                        self.sync_active_model_into_registry();
                                        let mut set_active_id: Option<u64> = None;
                                        let mut toggle_vis_id: Option<(u64, bool)> = None;
                                        let mut remove_id: Option<u64> = None;
                                        let mut align_id: Option<u64> = None;
                                        let active_ref_id = self.models.active_model().map(|m| m.id);
                                        crate::theme::studio_card(
                                            ui,
                                            dark,
                                            Some(if zh {
                                                "多模型对比 · Kabsch 叠合"
                                            } else {
                                                "Multi-Model · Kabsch Align"
                                            }),
                                            |ui| {
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .small_button(if zh {
                                                            "+ 添加模型"
                                                        } else {
                                                            "+ Add Model"
                                                        })
                                                        .clicked()
                                                    {
                                                        self.pending_native_open_additional_model =
                                                            true;
                                                    }
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "{} {}",
                                                            self.models.len(),
                                                            if zh { "个模型" } else { "models" }
                                                        ))
                                                        .small()
                                                        .color(muted),
                                                    );
                                                });
                                                ui.add_space(4.0);
                                                for m in &self.models.models {
                                                    let is_ref = active_ref_id == Some(m.id);
                                                    ui.horizontal(|ui| {
                                                        let mut vis = m.visible;
                                                        if ui.checkbox(&mut vis, "").changed() {
                                                            toggle_vis_id = Some((m.id, vis));
                                                        }
                                                        let dot_color = match m.tint_rgb {
                                                            Some([r, g, b]) => egui::Color32::from_rgb(r, g, b),
                                                            None => egui::Color32::from_rgb(203, 213, 225),
                                                        };
                                                        let (dot_rect, _) = ui.allocate_exact_size(
                                                            egui::vec2(8.0, 8.0),
                                                            egui::Sense::hover(),
                                                        );
                                                        ui.painter().circle_filled(dot_rect.center(), 3.8, dot_color);
                                                        if ui
                                                            .selectable_label(
                                                                is_ref,
                                                                format!(
                                                                    "{} ({})",
                                                                    m.name,
                                                                    m.molecule.atom_count()
                                                                ),
                                                            )
                                                            .on_hover_text(if zh {
                                                                "设为参考模型 (Reference)"
                                                            } else {
                                                                "Set as active reference model"
                                                            })
                                                            .clicked()
                                                        {
                                                            set_active_id = Some(m.id);
                                                        }
                                                        if !is_ref
                                                            && let Some(_ref_id) = active_ref_id
                                                        {
                                                            if ui
                                                                .small_button(if zh {
                                                                    "叠合"
                                                                } else {
                                                                    "Align"
                                                                })
                                                                .on_hover_text(if zh {
                                                                    "Kabsch 刚体叠合到当前参考模型"
                                                                } else {
                                                                    "Kabsch align onto reference model"
                                                                })
                                                                .clicked()
                                                            {
                                                                align_id = Some(m.id);
                                                            }
                                                            if ui.small_button("×").clicked() {
                                                                remove_id = Some(m.id);
                                                            }
                                                        }
                                                    });
                                                }
                                            },
                                        );
                                        if let Some((id, vis)) = toggle_vis_id {
                                            self.models.set_visible(id, vis);
                                            self.pending_upload = true;
                                        }
                                        if let Some(id) = set_active_id
                                            && let Some(pos) =
                                                self.models.models.iter().position(|m| m.id == id)
                                        {
                                            self.models.active_index = Some(pos);
                                            self.active_scene = Some(std::sync::Arc::clone(
                                                &self.models.models[pos].molecule,
                                            ));
                                            self.pending_upload = true;
                                        }
                                        if let Some(id) = remove_id {
                                            self.models.remove_model(id);
                                            self.pending_upload = true;
                                        }
                                        if let Some(mob_id) = align_id
                                            && let Some(ref_id) =
                                                self.models.active_model().map(|m| m.id)
                                        {
                                            let mob_n = self.models.get(mob_id).map(|m| m.molecule.atom_count());
                                            let ref_n = self.models.get(ref_id).map(|m| m.molecule.atom_count());
                                            if let (Some(mn), Some(rn)) = (mob_n, ref_n)
                                                && mn != rn
                                            {
                                                self.status_toast = Some(if zh {
                                                    format!(
                                                        "叠合失败：原子数不一致 (mobile={mn} vs ref={rn})，请加载同原子数结构或先对齐子集"
                                                    )
                                                } else {
                                                    format!(
                                                        "Alignment failed: atom count mismatch (mobile={mn} vs ref={rn}); load matching structures."
                                                    )
                                                });
                                            } else {
                                                match self.models.superimpose_onto_reference(
                                                    mob_id, ref_id, None, None,
                                                ) {
                                                    Ok(res) => {
                                                        self.status_toast = Some(if zh {
                                                            format!(
                                                                "Kabsch 叠合完成: RMSD = {:.4} Å（已同屏叠加着色显示）",
                                                                res.rmsd_angstrom
                                                            )
                                                        } else {
                                                            format!(
                                                                "Kabsch aligned: RMSD = {:.4} Å (tinted overlay active)",
                                                                res.rmsd_angstrom
                                                            )
                                                        });
                                                        self.pending_upload = true;
                                                    }
                                                    Err(e) => {
                                                        self.status_toast = Some(if zh {
                                                            format!("叠合失败: {e}")
                                                        } else {
                                                            format!("Alignment failed: {e}")
                                                        });
                                                    }
                                                }
                                            }
                                        }
                                        ui.add_space(8.0);
                                    }

                                    // 分子类别分组显隐 / 孤立 / 分层 + VESTA 超胞（对标 VMD + VESTA）
                                    if self.active_scene.is_some() {
                                        let mol_arc_c = self.active_scene.clone();
                                        self.components
                                            .ensure_synced(mol_arc_c.as_deref(), self.load_generation);
                                        let comp_act = crate::theme::studio_card(
                                            ui,
                                            dark,
                                            Some(if zh {
                                                "分子类别显隐 · 片段 · 超胞"
                                            } else {
                                                "Molecule Classes · Fragments · Supercell"
                                            }),
                                            |ui| {
                                                self.components.ui_class_panel(
                                                    ui,
                                                    mol_arc_c.as_deref(),
                                                    &mut self.selection,
                                                    &mut self.selection_panel.hidden_atoms,
                                                    &mut self.supercell,
                                                    dark,
                                                    zh,
                                                )
                                            },
                                        );
                                        if comp_act.visibility_changed
                                            || comp_act.selection_changed
                                            || comp_act.supercell_changed
                                        {
                                            self.pending_upload = true;
                                        }
                                        if let Some(atoms) = comp_act.fit_bounds_atoms {
                                            self.fit_camera_to_atoms(&atoms);
                                        }
                                        if comp_act.apply_osc_vmd_preset {
                                            self.apply_vmd_osc_layers_preset();
                                        }
                                        if comp_act.apply_vesta_crystal_preset {
                                            self.apply_vesta_crystal_preset();
                                        }
                                        if let Some(rname) = comp_act.create_layer_for_resname {
                                            self.multi_layer_enabled = true;
                                            let expr = format!("resname {rname}");
                                            if !self.layers.iter().any(|l| l.selection_expr == expr) {
                                                self.layers.push(crate::layers::VisualLayer {
                                                    name: format!("分子类 {rname}"),
                                                    enabled: true,
                                                    selection_expr: expr,
                                                    draw_mode: crate::layers::LayerDrawMode::Licorice,
                                                    palette: molnova_render::colors::ColorPalette::StudioCpk,
                                                    use_custom_color: true,
                                                    custom_rgb: [56, 189, 248],
                                                    atom_scale: 0.9,
                                                    bond_radius: 0.16,
                                                    opacity: 1.0,
                                                });
                                            }
                                            self.sidebar_tab = crate::theme::SidebarTab::Style;
                                            self.pending_upload = true;
                                        }
                                        if let Some(msg) = comp_act.toast {
                                            self.status_toast = Some(msg);
                                        }
                                        ui.add_space(8.0);
                                    }

                                    // 结构树卡片
                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh { "分子层级树" } else { "Structure Tree" }),
                                        |ui| {
                                            let mol_arc = self.active_scene.clone();
                                            if let Some(clicked_id) = self.structure_tree.ui(
                                                ui,
                                                mol_arc.as_deref(),
                                                &mut self.selection,
                                            ) {
                                                self.select_atom(clicked_id);
                                                self.show_right_inspector = true;
                                                self.pending_upload = true;
                                            }
                                        },
                                    );
                                }
                                crate::theme::SidebarTab::Style => {
                                    // 1. 一键出图预设 & 用户自定义风格保存/复用
                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh { "出图预设 & 我的风格" } else { "Presets & Custom Styles" }),
                                        |ui| {
                                            if ui
                                                .add_sized(
                                                    [ui.available_width(), 28.0],
                                                    egui::Button::new(if zh {
                                                        "★ 顶刊 Glossy CPK + IGMH (Tachyon AO)"
                                                    } else {
                                                        "★ Journal Glossy CPK + IGMH"
                                                    }),
                                                )
                                                .on_hover_text(if zh {
                                                    "CPK 0.85 / 键半径 0.30 / 哑光柔焦 AOChalky / 正交投影 / SSAO 开启"
                                                } else {
                                                    "CPK 0.85 / Bond 0.30 / AOChalky / Orthographic / SSAO On"
                                                })
                                                .clicked()
                                            {
                                                self.use_custom_bg = false;
                                                self.apply_preset_journal_glossy_cpk_igmh();
                                            }
                                            ui.add_space(4.0);
                                            ui.columns(2, |cols| {
                                                if cols[0]
                                                    .add_sized(
                                                        [cols[0].available_width(), 26.0],
                                                        egui::Button::new(if zh { "Nature 论文白底" } else { "Nature Paper" }),
                                                    )
                                                    .on_hover_text(if zh { "白底 + Goodsell 描边 + 马卡龙 + 正交" } else { "White + Goodsell Outline + Pastel + Ortho" })
                                                    .clicked()
                                                {
                                                    self.use_custom_bg = false;
                                                    self.apply_preset_nature_paper();
                                                }
                                                if cols[1]
                                                    .add_sized(
                                                        [cols[1].available_width(), 26.0],
                                                        egui::Button::new(if zh { "ChimeraX 柔光" } else { "ChimeraX Soft" }),
                                                    )
                                                    .on_hover_text(if zh { "柔光瓷器 + 甘草棒 + 微雾" } else { "Soft Clay + Licorice + Depth Fog" })
                                                    .clicked()
                                                {
                                                    self.use_custom_bg = false;
                                                    self.apply_preset_chimerax_soft();
                                                }
                                            });
                                            ui.add_space(4.0);
                                            ui.columns(2, |cols| {
                                                if cols[0]
                                                    .add_sized(
                                                        [cols[0].available_width(), 26.0],
                                                        egui::Button::new(if zh { "高光暗夜大片" } else { "Glossy Cover" }),
                                                    )
                                                    .on_hover_text(if zh { "PyMOL 青绿碳 + 琉璃双高光 + 深空蓝" } else { "PyMOL Teal-C + Glossy Metallic" })
                                                    .clicked()
                                                {
                                                    self.use_custom_bg = false;
                                                    self.apply_preset_glossy_cover();
                                                }
                                                if cols[1]
                                                    .add_sized(
                                                        [cols[1].available_width(), 26.0],
                                                        egui::Button::new(if zh { "OSC 给受体对比" } else { "OSC Duotone" }),
                                                    )
                                                    .on_hover_text(if zh { "珊瑚橙给体 vs 电光青受体 + 范德华 + 晶胞框" } else { "Coral Donor vs Cyan Acceptor + VdW + Box" })
                                                    .clicked()
                                                {
                                                    self.use_custom_bg = false;
                                                    self.apply_preset_osc_morphology();
                                                }
                                            });

                                            // 用户自定义预设列表与保存栏
                                            if !self.user_presets.is_empty() {
                                                ui.add_space(6.0);
                                                ui.label(egui::RichText::new(if zh { "已保存的自定义风格:" } else { "Saved Custom Styles:" }).small().color(muted));
                                                let mut apply_idx: Option<usize> = None;
                                                let mut delete_idx: Option<usize> = None;
                                                ui.horizontal_wrapped(|ui| {
                                                    for (idx, up) in self.user_presets.iter().enumerate() {
                                                        if ui.small_button(&up.name).clicked() {
                                                            apply_idx = Some(idx);
                                                        }
                                                        if ui.small_button("×").on_hover_text(if zh { "删除该预设" } else { "Delete" }).clicked() {
                                                            delete_idx = Some(idx);
                                                        }
                                                    }
                                                });
                                                if let Some(i) = apply_idx {
                                                    let p = self.user_presets[i].clone();
                                                    self.apply_user_preset(&p);
                                                }
                                                if let Some(i) = delete_idx {
                                                    self.user_presets.remove(i);
                                                    let _ = crate::layers::save_user_presets(&self.user_presets);
                                                }
                                            }
                                            ui.add_space(6.0);
                                            ui.horizontal(|ui| {
                                                let w = (ui.available_width() - 62.0).max(80.0);
                                                ui.add(
                                                    egui::TextEdit::singleline(&mut self.new_preset_name)
                                                        .hint_text(if zh { "输入自定义风格名..." } else { "New preset name..." })
                                                        .desired_width(w),
                                                );
                                                if ui.button(if zh { "保存" } else { "Save" }).clicked() {
                                                    let n = self.new_preset_name.clone();
                                                    self.save_current_as_user_preset(n);
                                                    self.new_preset_name.clear();
                                                }
                                            });
                                        },
                                    );

                                    ui.add_space(8.0);

                                    // 2. VMD 风格多图层叠加绘图 (支持不同选区不同表示法+自定义色叠加!)
                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh { "多图层叠加绘图 (VMD Layers)" } else { "Multi-Layer Representations" }),
                                        |ui| {
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .checkbox(
                                                        &mut self.multi_layer_enabled,
                                                        if zh { "启用多图层模式" } else { "Enable Multi-Layer" },
                                                    )
                                                    .changed()
                                                {
                                                    self.pending_upload = true;
                                                }
                                                if ui
                                                    .checkbox(
                                                        &mut self.hide_hydrogens,
                                                        if zh { "隐藏氢 (H)" } else { "Hide H" },
                                                    )
                                                    .changed()
                                                {
                                                    self.pending_upload = true;
                                                }
                                            });

                                            if self.multi_layer_enabled {
                                                ui.add_space(4.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    if ui.small_button(if zh { "+ 新图层" } else { "+ Add Layer" }).clicked() {
                                                        let n = self.layers.len() + 1;
                                                        self.layers.push(crate::layers::VisualLayer {
                                                            name: format!("图层 {n}"),
                                                            selection_expr: "all".to_string(),
                                                            ..Default::default()
                                                        });
                                                        self.pending_upload = true;
                                                    }
                                                    if ui.small_button(if zh { "+ 高亮卤素(F/Cl)" } else { "+ Halogens" }).clicked() {
                                                        self.layers.push(crate::layers::VisualLayer {
                                                            name: "卤素高亮".to_string(),
                                                            enabled: true,
                                                            selection_expr: "element F Cl Br I".to_string(),
                                                            draw_mode: crate::layers::LayerDrawMode::Spacefill,
                                                            palette: molnova_render::colors::ColorPalette::StudioCpk,
                                                            use_custom_color: false,
                                                            custom_rgb: [56, 232, 212],
                                                            atom_scale: 0.95,
                                                            bond_radius: 0.16,
                                                            opacity: 1.0,
                                                        });
                                                        self.pending_upload = true;
                                                    }
                                                    if ui.small_button(if zh { "+ DON/ACC分层" } else { "+ DON/ACC" }).clicked() {
                                                        self.layers = vec![
                                                            crate::layers::VisualLayer {
                                                                name: "给体 Donor".to_string(),
                                                                enabled: true,
                                                                selection_expr: "resname DON DO PM6 D18".to_string(),
                                                                draw_mode: crate::layers::LayerDrawMode::Licorice,
                                                                palette: molnova_render::colors::ColorPalette::StudioCpk,
                                                                use_custom_color: true,
                                                                custom_rgb: [249, 102, 68],
                                                                atom_scale: 1.0,
                                                                bond_radius: 0.22,
                                                                opacity: 1.0,
                                                            },
                                                            crate::layers::VisualLayer {
                                                                name: "受体 Acceptor".to_string(),
                                                                enabled: true,
                                                                selection_expr: "resname ACC AC Y6 FCL".to_string(),
                                                                draw_mode: crate::layers::LayerDrawMode::Spacefill,
                                                                palette: molnova_render::colors::ColorPalette::StudioCpk,
                                                                use_custom_color: true,
                                                                custom_rgb: [34, 211, 238],
                                                                atom_scale: 0.85,
                                                                bond_radius: 0.16,
                                                                opacity: 1.0,
                                                            },
                                                        ];
                                                        self.pending_upload = true;
                                                    }
                                                });

                                                ui.add_space(4.0);
                                                let before_layers_enabled = self.multi_layer_enabled;
                                                let before_layers_snapshot = self.layers.clone();
                                                let layer_count = self.layers.len();
                                                let mut remove_layer: Option<usize> = None;
                                                let mut move_layer: Option<(usize, usize)> = None;
                                                let mut layer_changed = false;
                                                let mut layer_rects: Vec<egui::Rect> = Vec::with_capacity(layer_count);
                                                for (idx, layer) in self.layers.iter_mut().enumerate() {
                                                    ui.push_id(idx, |ui| {
                                                        let frame_resp = egui::Frame::NONE
                                                            .fill(if dark { egui::Color32::from_rgb(16, 21, 31) } else { egui::Color32::from_rgb(241, 245, 250) })
                                                            .stroke(egui::Stroke::new(
                                                                if self.dragging_layer_idx == Some(idx) { 1.6 } else { 1.0 },
                                                                if self.dragging_layer_idx == Some(idx) {
                                                                    accent
                                                                } else if dark {
                                                                    egui::Color32::from_rgb(44, 58, 82)
                                                                } else {
                                                                    egui::Color32::from_rgb(203, 213, 225)
                                                                },
                                                            ))
                                                            .corner_radius(egui::CornerRadius::same(6))
                                                            .inner_margin(egui::Margin::same(6))
                                                            .show(ui, |ui| {
                                                                ui.horizontal(|ui| {
                                                                    let handle = ui.add(
                                                                        egui::Label::new(
                                                                            egui::RichText::new("⋮⋮").monospace().color(muted),
                                                                        )
                                                                        .sense(egui::Sense::drag()),
                                                                    ).on_hover_text(if zh { "拖拽调整图层顺序" } else { "Drag to reorder layer" });
                                                                    if handle.drag_started() {
                                                                        self.dragging_layer_idx = Some(idx);
                                                                    }
                                                                    if ui.checkbox(&mut layer.enabled, "").changed() {
                                                                        layer_changed = true;
                                                                    }
                                                                    ui.add(egui::TextEdit::singleline(&mut layer.name).desired_width(92.0));
                                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                        if ui.small_button("×").clicked() {
                                                                            remove_layer = Some(idx);
                                                                        }
                                                                        if ui
                                                                            .add_enabled(idx + 1 < layer_count, egui::Button::new("↓").small())
                                                                            .on_hover_text(if zh { "下移图层" } else { "Move down" })
                                                                            .clicked()
                                                                        {
                                                                            move_layer = Some((idx, idx + 1));
                                                                        }
                                                                        if ui
                                                                            .add_enabled(idx > 0, egui::Button::new("↑").small())
                                                                            .on_hover_text(if zh { "上移图层" } else { "Move up" })
                                                                            .clicked()
                                                                        {
                                                                            move_layer = Some((idx, idx - 1));
                                                                        }
                                                                    });
                                                                });
                                                                ui.horizontal(|ui| {
                                                                    ui.label(egui::RichText::new(if zh { "选区:" } else { "Sel:" }).small().color(muted));
                                                                    if ui.add(
                                                                        egui::TextEdit::singleline(&mut layer.selection_expr)
                                                                            .hint_text("all / element F Cl / resname DON")
                                                                            .desired_width(ui.available_width()),
                                                                    ).changed() {
                                                                        layer_changed = true;
                                                                    }
                                                                });
                                                                ui.horizontal_wrapped(|ui| {
                                                                    for dm in crate::layers::LayerDrawMode::ALL {
                                                                        if ui.selectable_label(layer.draw_mode == dm, dm.label(zh)).clicked() {
                                                                            layer.draw_mode = dm;
                                                                            layer_changed = true;
                                                                        }
                                                                    }
                                                                });
                                                                ui.horizontal(|ui| {
                                                                    if ui.checkbox(&mut layer.use_custom_color, if zh { "纯色" } else { "Solid" }).changed() {
                                                                        layer_changed = true;
                                                                    }
                                                                    if layer.use_custom_color {
                                                                        if ui.color_edit_button_srgb(&mut layer.custom_rgb).changed() {
                                                                            layer_changed = true;
                                                                        }
                                                                    } else {
                                                                        egui::ComboBox::from_id_salt(("layer_pal", idx))
                                                                            .selected_text(layer.palette.label(zh))
                                                                            .width(125.0)
                                                                            .show_ui(ui, |ui| {
                                                                                for pal in molnova_render::colors::ColorPalette::ALL {
                                                                                    if ui.selectable_value(&mut layer.palette, pal, pal.label(zh)).changed() {
                                                                                        layer_changed = true;
                                                                                    }
                                                                                }
                                                                            });
                                                                    }
                                                                });
                                                                if ui.add(egui::Slider::new(&mut layer.atom_scale, 0.25..=2.0).text(if zh { "球缩放" } else { "Scale" })).changed() {
                                                                    layer_changed = true;
                                                                }
                                                                if matches!(layer.draw_mode, crate::layers::LayerDrawMode::BallStick | crate::layers::LayerDrawMode::Licorice | crate::layers::LayerDrawMode::Hyperball)
                                                                    && ui.add(egui::Slider::new(&mut layer.bond_radius, 0.06..=0.35).text(if zh { "键半径" } else { "Bond" })).changed()
                                                                {
                                                                    layer_changed = true;
                                                                }
                                                                if ui
                                                                    .add(
                                                                        egui::Slider::new(&mut layer.opacity, 0.10..=1.0)
                                                                            .text(if zh { "透明度" } else { "Opacity" }),
                                                                    )
                                                                    .changed()
                                                                {
                                                                    layer_changed = true;
                                                                }
                                                            });
                                                        layer_rects.push(frame_resp.response.rect);
                                                    });
                                                    ui.add_space(4.0);
                                                }
                                                if let Some(drag_from) = self.dragging_layer_idx
                                                    && ui.input(|i| i.pointer.any_released())
                                                {
                                                    if let Some(pos) = ui.input(|i| i.pointer.interact_pos())
                                                        && let Some(drop_to) = layer_rects.iter().position(|r| pos.y <= r.center().y)
                                                    {
                                                        move_layer = Some((drag_from, drop_to.min(layer_count.saturating_sub(1))));
                                                    } else if ui.input(|i| i.pointer.interact_pos()).is_some()
                                                        && layer_count > 1
                                                    {
                                                        move_layer = Some((drag_from, layer_count - 1));
                                                    }
                                                    self.dragging_layer_idx = None;
                                                }
                                                if let Some((from, to)) = move_layer
                                                    && crate::layers::reorder_layer(&mut self.layers, from, to)
                                                {
                                                    layer_changed = true;
                                                }
                                                if let Some(i) = remove_layer
                                                    && self.layers.len() > 1
                                                {
                                                    self.layers.remove(i);
                                                    layer_changed = true;
                                                }
                                                if layer_changed {
                                                    self.record_layers_change(before_layers_enabled, before_layers_snapshot);
                                                    self.pending_upload = true;
                                                }
                                            } else {
                                                // 单图层快捷绘图方法
                                                ui.add_space(4.0);
                                                use molnova_render::renderer::RepresentationMode;
                                                let cur = self.render_panel.representation;
                                                ui.horizontal_wrapped(|ui| {
                                                    if ui
                                                        .selectable_label(
                                                            cur == RepresentationMode::BallStick && !self.licorice_mode && self.render_panel.radius_scale >= 0.85,
                                                            if zh { "球棍模型" } else { "Ball & Stick" },
                                                        )
                                                        .clicked()
                                                    {
                                                        self.licorice_mode = false;
                                                        self.render_panel.radius_scale = 1.0;
                                                        self.bond_radius = 0.16;
                                                        self.dispatch(Command::SetDisplayMode(DisplayMode::BallAndStick));
                                                    }
                                                    if ui
                                                        .selectable_label(
                                                            cur == RepresentationMode::BallStick && self.licorice_mode,
                                                            if zh { "甘草棒 Licorice" } else { "Licorice" },
                                                        )
                                                        .clicked()
                                                    {
                                                        self.licorice_mode = true;
                                                        self.bond_radius = 0.22;
                                                        self.dispatch(Command::SetDisplayMode(DisplayMode::BallAndStick));
                                                    }
                                                    if ui
                                                        .selectable_label(
                                                            cur == RepresentationMode::BallStick && !self.licorice_mode && self.render_panel.radius_scale < 0.85,
                                                            if zh { "精细球棍" } else { "Hyperball" },
                                                        )
                                                        .clicked()
                                                    {
                                                        self.licorice_mode = false;
                                                        self.render_panel.radius_scale = 0.70;
                                                        self.bond_radius = 0.10;
                                                        self.dispatch(Command::SetDisplayMode(DisplayMode::BallAndStick));
                                                    }
                                                    if ui
                                                        .selectable_label(
                                                            cur == RepresentationMode::Vdw,
                                                            if zh { "范德华球" } else { "Spacefill VdW" },
                                                        )
                                                        .clicked()
                                                    {
                                                        self.licorice_mode = false;
                                                        self.render_panel.radius_scale = 1.0;
                                                        self.dispatch(Command::SetDisplayMode(DisplayMode::Vdw));
                                                    }
                                                    if ui
                                                        .selectable_label(
                                                            cur == RepresentationMode::Line,
                                                            if zh { "线框模型" } else { "Wireframe" },
                                                        )
                                                        .clicked()
                                                    {
                                                        self.licorice_mode = false;
                                                        self.dispatch(Command::SetDisplayMode(DisplayMode::Wireframe));
                                                    }
                                                    if ui
                                                        .selectable_label(
                                                            cur == RepresentationMode::Points,
                                                            if zh { "点云模型" } else { "Points" },
                                                        )
                                                        .clicked()
                                                    {
                                                        self.licorice_mode = false;
                                                        self.render_panel.representation = RepresentationMode::Points;
                                                        self.pending_upload = true;
                                                    }
                                                });
                                            }
                                            ui.add_space(4.0);
                                            ui.horizontal(|ui| {
                                                ui.checkbox(
                                                    &mut self.show_unit_cell,
                                                    if zh { "3D 晶胞边框" } else { "Unit Cell Box" },
                                                );
                                                if self.show_unit_cell
                                                    && ui.color_edit_button_srgb(&mut self.unit_cell_rgb).changed()
                                                {
                                                    self.pending_upload = true;
                                                }
                                            });
                                            if self
                                                .active_scene
                                                .as_ref()
                                                .is_some_and(|m| m.cell.is_some())
                                            {
                                                ui.add_space(4.0);
                                                ui.horizontal_wrapped(|ui| {
                                                    if ui
                                                        .checkbox(
                                                            &mut self.show_crystal_polyhedra,
                                                            if zh {
                                                                "配位多面体 (Polyhedra)"
                                                            } else {
                                                                "Coordination Polyhedra"
                                                            },
                                                        )
                                                        .changed()
                                                    {
                                                        self.pending_volume_rebuild = true;
                                                    }
                                                    if ui
                                                        .checkbox(
                                                            &mut self.show_miller_plane,
                                                            if zh {
                                                                "密勒晶面 (hkl)"
                                                            } else {
                                                                "Miller Plane (hkl)"
                                                            },
                                                        )
                                                        .changed()
                                                    {
                                                        self.pending_volume_rebuild = true;
                                                    }
                                                });
                                                if self.show_miller_plane {
                                                    ui.horizontal(|ui| {
                                                        ui.label("hkl:");
                                                        for val in &mut self.miller_hkl {
                                                            if ui
                                                                .add(
                                                                    egui::DragValue::new(val)
                                                                        .range(-6..=6),
                                                                )
                                                                .changed()
                                                            {
                                                                self.pending_volume_rebuild = true;
                                                            }
                                                        }
                                                        if ui
                                                            .add(
                                                                egui::Slider::new(
                                                                    &mut self.miller_offset,
                                                                    -1.0..=3.0,
                                                                )
                                                                .text("d"),
                                                            )
                                                            .changed()
                                                        {
                                                            self.pending_volume_rebuild = true;
                                                        }
                                                    });
                                                }
                                            }
                                        },
                                    );

                                    ui.add_space(8.0);

                                    // 3. GPU 渲染材质、自定义光源角度与光学微调
                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh { "材质、光源与相机光学" } else { "Shading, Lighting & Optics" }),
                                        |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                for sh in molnova_render::renderer::ShadingStyle::ALL {
                                                    if ui
                                                        .selectable_label(self.shading_style == sh, sh.label(zh))
                                                        .clicked()
                                                    {
                                                        let before_pal = self.color_palette;
                                                        let before_shd = self.shading_style;
                                                        self.shading_style = sh;
                                                        self.record_style_change(before_pal, before_shd);
                                                        if sh == molnova_render::renderer::ShadingStyle::PublicationToon
                                                            && self.outline_strength < 0.4
                                                        {
                                                            self.outline_strength = 0.72;
                                                        }
                                                    }
                                                }
                                            });
                                            ui.add_space(6.0);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.checkbox(
                                                    &mut self.ssao_enabled,
                                                    if zh {
                                                        "实时 GPU SSAO 环境光遮蔽 (ChimeraX 柔光体积感)"
                                                    } else {
                                                        "Real-Time GPU SSAO (Soft Crevice AO)"
                                                    },
                                                );
                                            });
                                            ui.add(egui::Slider::new(&mut self.outline_strength, 0.0..=1.0).text(if zh { "轮廓描边" } else { "Outline" }));
                                            ui.add(egui::Slider::new(&mut self.fog_density, 0.0..=1.0).text(if zh { "深度雾效" } else { "Depth Fog" }));
                                            ui.add(egui::Slider::new(&mut self.specular_strength, 0.0..=1.5).text(if zh { "高光光泽" } else { "Gloss" }));
                                            ui.add(egui::Slider::new(&mut self.ambient_ao, 0.10..=0.60).text(if zh { "环境柔光" } else { "Ambient" }));
                                            ui.add(egui::Slider::new(&mut self.key_light_azimuth_deg, -180.0..=180.0).text(if zh { "主光方位°" } else { "Light Az°" }));
                                            ui.add(egui::Slider::new(&mut self.key_light_elevation_deg, -85.0..=85.0).text(if zh { "主光仰角°" } else { "Light El°" }));
                                            ui.add(egui::Slider::new(&mut self.fov_deg, 15.0..=75.0).text(if zh { "镜头视野°" } else { "FOV°" }));
                                            if !self.multi_layer_enabled {
                                                ui.add(egui::Slider::new(&mut self.render_panel.radius_scale, 0.25..=2.0).text(if zh { "原子缩放" } else { "Atom Scale" }));
                                                if ui.add(egui::Slider::new(&mut self.bond_radius, 0.06..=0.35).text(if zh { "键粗细 Å" } else { "Bond Å" })).changed() {
                                                    self.pending_upload = true;
                                                }
                                            }
                                        },
                                    );

                                    ui.add_space(8.0);

                                    // 4. 12 种科学调色板 + 全 118 号元素周期表 & 专业 2D 调色器入口
                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh { "配色方案 (12 种) & 全元素调色" } else { "Palettes (12) & Periodic Table" }),
                                        |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                for pal in molnova_render::colors::ColorPalette::ALL {
                                                    if ui
                                                        .selectable_label(self.color_palette == pal, pal.label(zh))
                                                        .clicked()
                                                    {
                                                        let before_pal = self.color_palette;
                                                        let before_shd = self.shading_style;
                                                        self.color_palette = pal;
                                                        self.record_style_change(before_pal, before_shd);
                                                        self.pending_upload = true;
                                                    }
                                                }
                                            });
                                            ui.add_space(6.0);
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        egui::RichText::new(if zh {
                                                            "打开 118 号全元素周期表 & 专业 2D 调色器..."
                                                        } else {
                                                            "Open 118-Element Periodic Table & Pro Color Picker..."
                                                        })
                                                        .strong(),
                                                    )
                                                    .fill(egui::Color32::from_rgb(37, 99, 235)),
                                                )
                                                .clicked()
                                            {
                                                self.pro_color_picker.target_mode =
                                                    crate::periodic_table::ColorPickerTarget::Element;
                                                self.show_periodic_table = true;
                                            }
                                            ui.add_space(4.0);
                                            ui.horizontal_wrapped(|ui| {
                                                let ov_n = self.custom_colors.element_rgb.len();
                                                ui.label(
                                                    egui::RichText::new(if zh {
                                                        format!("已自定义 {ov_n} 种元素色")
                                                    } else {
                                                        format!("{ov_n} custom element(s)")
                                                    })
                                                    .small()
                                                    .color(muted),
                                                );
                                                if ui
                                                    .small_button(if zh { "选中高亮色..." } else { "Selection RGB..." })
                                                    .clicked()
                                                {
                                                    self.pro_color_picker.target_mode =
                                                        crate::periodic_table::ColorPickerTarget::SelectionHighlight;
                                                    self.show_periodic_table = true;
                                                }
                                                if ov_n > 0
                                                    && ui
                                                        .small_button(if zh { "重置全部" } else { "Reset All" })
                                                        .clicked()
                                                {
                                                    self.custom_colors = Default::default();
                                                    self.pending_upload = true;
                                                }
                                            });
                                        },
                                    );

                                    ui.add_space(8.0);

                                    // 5. 自定义画布背景色与 2K/4K 高清论文导出
                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh { "画布背景 & 2K/4K 高清导出" } else { "Backdrop & 2K/4K Export" }),
                                        |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                for preset in crate::theme::BackdropPreset::ALL {
                                                    if ui
                                                        .selectable_label(
                                                            !self.use_custom_bg && self.backdrop == preset,
                                                            preset.label(zh),
                                                        )
                                                        .clicked()
                                                    {
                                                        self.use_custom_bg = false;
                                                        self.backdrop = preset;
                                                        self.pending_upload = true;
                                                    }
                                                }
                                            });
                                            ui.add_space(4.0);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.checkbox(
                                                    &mut self.use_custom_bg,
                                                    if zh { "自定义任意背景色" } else { "Custom BG RGB" },
                                                );
                                                if ui
                                                    .small_button(if zh { "2D 专业选色..." } else { "Pro Picker..." })
                                                    .clicked()
                                                {
                                                    self.pro_color_picker.target_mode =
                                                        crate::periodic_table::ColorPickerTarget::CanvasBackground;
                                                    self.show_periodic_table = true;
                                                }
                                            });
                                            ui.add_space(6.0);
                                            ui.horizontal(|ui| {
                                                ui.label(egui::RichText::new(if zh { "导出倍率:" } else { "Scale:" }).small().color(muted));
                                                for (sc, lbl) in [(1u32, "1x"), (2u32, "2x (2K)"), (3u32, "3x (4K)")] {
                                                    if ui.selectable_label(self.export_png_scale == sc, lbl).clicked() {
                                                        self.export_png_scale = sc;
                                                    }
                                                }
                                            });
                                            ui.add_space(4.0);
                                            ui.horizontal_wrapped(|ui| {
                                                ui.checkbox(
                                                    &mut self.export_transparent_bg,
                                                    if zh { "透明背景 PNG (免抠图)" } else { "Transparent PNG (Alpha=0)" },
                                                );
                                                ui.checkbox(
                                                    &mut self.qc_studio.show_scale_bar,
                                                    if zh { "3D 比例尺 (Å)" } else { "Scale Bar (Å)" },
                                                );
                                            });
                                            ui.add_space(4.0);
                                            if ui
                                                .add_enabled(
                                                    self.active_scene.is_some(),
                                                    egui::Button::new(
                                                        egui::RichText::new(if zh {
                                                            "导出当前视角高清 PNG..."
                                                        } else {
                                                            "Export Hi-Res PNG..."
                                                        })
                                                        .strong()
                                                        .color(egui::Color32::WHITE),
                                                    )
                                                    .fill(accent),
                                                )
                                                .clicked()
                                            {
                                                self.pending_native_export_png = true;
                                            }
                                        },
                                    );

                                    ui.add_space(8.0);

                                    // 6. 全局界面主题与专业字体快捷切换卡
                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh { "全局界面主题 & 静态字体 (8+6套)" } else { "Global UI Theme & Fonts" }),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(format!(
                                                    "{}: {} | {}: {}",
                                                    if zh { "当前主题" } else { "Theme" },
                                                    self.ui_theme.label(zh),
                                                    if zh { "字体" } else { "Font" },
                                                    self.ui_font_preset.label(zh)
                                                ))
                                                .small()
                                                .color(muted),
                                            );
                                            ui.add_space(4.0);
                                            if ui
                                                .button(if zh {
                                                    "打开全局主题 / 字体 / 字号定制器..."
                                                } else {
                                                    "Open Theme & Typography Customizer..."
                                                })
                                                .clicked()
                                            {
                                                self.show_appearance_window = true;
                                            }
                                        },
                                    );
                                }
                                crate::theme::SidebarTab::Tools => {
                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh { "选区与可见性" } else { "Selection & Visibility" }),
                                        |ui| {
                                            let mol_arc2 = self.active_scene.clone();
                                            if self.selection_panel.ui(
                                                ui,
                                                mol_arc2.as_deref(),
                                                &mut self.selection,
                                            ) {
                                                self.pending_upload = true;
                                            }
                                        },
                                    );

                                    ui.add_space(8.0);

                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh { "几何测量 (距离 / 键角 / 二面角)" } else { "Measurements" }),
                                        |ui| {
                                            let mol_ref = self.active_scene.as_deref();
                                            let before_meas = self.measurement_panel.records.clone();
                                            self.measurement_panel.render_ui_localized(ui, mol_ref, zh);
                                            self.record_measurements_change(before_meas);
                                        },
                                    );
                                }
                                crate::theme::SidebarTab::Science => {
                                    let mol_arc = self.active_scene.clone();
                                    let sel_atom_id = self.selected_atom.as_ref().map(|s| s.atom_id);
                                    let sel_set: std::collections::BTreeSet<molnova_core::atom::AtomId> =
                                        self.selection.iter().collect();
                                    let before_iso_slot = self.qc_studio.active_slot_idx;
                                    let before_iso = self.qc_studio.isovalue;
                                    let before_cmin = self.qc_studio.color_min_au;
                                    let before_cmax = self.qc_studio.color_max_au;
                                    let before_cmap = self.qc_studio.colormap;
                                    let sa = self.analysis_studio.ui_sidebar(
                                        ui,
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
                                    let coalesce_drag = ui.input(|i| i.pointer.any_down());
                                    self.record_isosurface_change(
                                        before_iso_slot,
                                        before_iso,
                                        before_cmin,
                                        before_cmax,
                                        before_cmap,
                                        coalesce_drag,
                                    );

                                    ui.add_space(8.0);

                                    // v4.3.8 精密科学计算卡片（标准 Kabsch-Sander DSSP & 物理 Shrake-Rupley SASA）
                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh {
                                            "精密结构与界面分析 (DSSP / SASA)"
                                        } else {
                                            "Precision Analysis (DSSP / SASA)"
                                        }),
                                        |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                if ui
                                                    .add_enabled(
                                                        self.active_scene.is_some(),
                                                        egui::Button::new(if zh {
                                                            "运行 DSSP 二级结构"
                                                        } else {
                                                            "Run Kabsch-Sander DSSP"
                                                        }),
                                                    )
                                                    .clicked()
                                                    && let Some(mol) = &self.active_scene
                                                {
                                                    let rep = molnova_science::secondary_structure::assign_dssp_secondary_structure(mol);
                                                    self.last_dssp_summary = Some(if rep.has_protein {
                                                        format!(
                                                            "DSSP (is_dssp={}): H={} E={} C={} ?={} (total {})",
                                                            rep.is_dssp,
                                                            rep.helix_count,
                                                            rep.sheet_count,
                                                            rep.coil_count,
                                                            rep.unknown_count,
                                                            rep.total_residues
                                                        )
                                                    } else {
                                                        if zh {
                                                            "DSSP: 当前结构不含标准蛋白残基".to_string()
                                                        } else {
                                                            "DSSP: no standard protein residues detected".to_string()
                                                        }
                                                    });
                                                }
                                                if ui
                                                    .add_enabled(
                                                        self.active_scene.is_some(),
                                                        egui::Button::new(if zh {
                                                            "计算物理界面 SASA"
                                                        } else {
                                                            "Compute Interface SASA"
                                                        }),
                                                    )
                                                    .on_hover_text(if zh {
                                                        "基于当前选区 vs 其余原子计算 Shrake-Rupley 埋藏接触面积 (Å²)"
                                                    } else {
                                                        "Shrake-Rupley buried interface area (Å²) between selection and remaining atoms"
                                                    })
                                                    .clicked()
                                                    && let Some(mol) = &self.active_scene
                                                {
                                                    let n = mol.atoms.len();
                                                    let sel_mask: Vec<bool> = (0..n)
                                                        .map(|i| self.selection.is_selected(molnova_core::atom::AtomId(i as u32)))
                                                        .collect();
                                                    let any_sel = sel_mask.iter().any(|&v| v);
                                                    let (d_mask, a_mask): (Vec<bool>, Vec<bool>) = if any_sel {
                                                        let acc = sel_mask.iter().map(|&v| !v).collect();
                                                        (sel_mask, acc)
                                                    } else {
                                                        let half = n / 2;
                                                        (
                                                            (0..n).map(|i| i < half).collect(),
                                                            (0..n).map(|i| i >= half).collect(),
                                                        )
                                                    };
                                                    match molnova_science::osc::phase::compute_interface_sasa_angstrom2(
                                                        mol, &d_mask, &a_mask, 1.4, 92,
                                                    ) {
                                                        Ok(s) => {
                                                            self.last_sasa_summary = Some(format!(
                                                                "SASA (proxy={}): D={:.1} A={:.1} Buried={:.1} Å²",
                                                                s.is_heuristic_proxy,
                                                                s.donor_sasa_angstrom2,
                                                                s.acceptor_sasa_angstrom2,
                                                                s.buried_interface_area_angstrom2
                                                            ));
                                                        }
                                                        Err(e) => {
                                                            self.last_sasa_summary = Some(format!("SASA error: {e}"));
                                                        }
                                                    }
                                                }
                                            });
                                            if let Some(ref msg) = self.last_dssp_summary {
                                                ui.label(egui::RichText::new(msg).small().color(accent));
                                            }
                                            if let Some(ref msg) = self.last_sasa_summary {
                                                ui.label(egui::RichText::new(msg).small().color(muted));
                                            }
                                        },
                                    );

                                    ui.add_space(8.0);

                                    crate::theme::studio_card(
                                        ui,
                                        dark,
                                        Some(if zh { "高级工具窗口" } else { "Advanced Tools" }),
                                        |ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                if ui.button(if zh { "视图书签" } else { "Bookmarks" }).clicked() {
                                                    self.show_view_window = true;
                                                }
                                                if ui.button(if zh { "JSON 宏控制台" } else { "Macro Console" }).clicked() {
                                                    self.show_console_window = true;
                                                }
                                                if ui.button(if zh { "体数据网格" } else { "Volume Grid" }).clicked() {
                                                    self.show_volume_window = true;
                                                }
                                                if ui.button(if zh { "GPU 诊断" } else { "GPU Diagnostics" }).clicked() {
                                                    self.show_diagnostics_window = true;
                                                }
                                            });
                                        },
                                    );
                                }
                            }
                        });
                });
        }

    }
}
