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

        // 1. 顶部菜单栏（左侧菜单 + 右侧侧栏折叠与投影/主题指示）
        egui::Panel::top("top_menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.label(
                    egui::RichText::new("MolNova")
                        .strong()
                        .size(14.0)
                        .color(accent),
                );
                ui.separator();

                crate::panels::render_file_menu(ui, self);

                ui.menu_button(self.tr("menu.edit", &[]), |ui| {
                    if ui.button(self.tr("menu.edit.undo", &[])).clicked() {
                        self.dispatch(Command::Undo);
                        ui.close();
                    }
                    if ui.button(self.tr("menu.edit.redo", &[])).clicked() {
                        self.dispatch(Command::Redo);
                        ui.close();
                    }
                    if ui
                        .button(self.tr("menu.edit.undo_selection", &[]))
                        .clicked()
                        && self.selection_panel.undo(&mut self.selection)
                    {
                        self.pending_upload = true;
                        ui.close();
                    }
                });

                ui.menu_button(self.tr("menu.view", &[]), |ui| {
                    if ui.button(self.tr("menu.view.fit", &[])).clicked() {
                        self.dispatch(Command::FitBounds);
                        ui.close();
                    }
                    if ui.button(self.tr("menu.view.reset", &[])).clicked() {
                        self.dispatch(Command::ResetView);
                        ui.close();
                    }
                    ui.separator();
                    ui.menu_button(if zh { "标准视角" } else { "Standard Views" }, |ui| {
                        use molnova_render::camera::StandardView;
                        for (sv, cn, en) in [
                            (StandardView::Front, "正视图 (+Z)", "Front (+Z)"),
                            (StandardView::Back, "后视图 (-Z)", "Back (-Z)"),
                            (StandardView::Right, "右视图 (+X)", "Right (+X)"),
                            (StandardView::Left, "左视图 (-X)", "Left (-X)"),
                            (StandardView::Top, "俯视图 (+Y)", "Top (+Y)"),
                            (StandardView::Bottom, "仰视图 (-Y)", "Bottom (-Y)"),
                            (StandardView::Isometric, "等轴测视图", "Isometric"),
                        ] {
                            if ui.button(if zh { cn } else { en }).clicked() {
                                self.camera.set_standard_view(sv, current_bbox);
                                ui.close();
                            }
                        }
                    });
                    ui.menu_button(if zh { "投影模式" } else { "Projection" }, |ui| {
                        use molnova_render::camera::ProjectionMode;
                        if ui
                            .selectable_label(
                                self.camera.projection == ProjectionMode::Perspective,
                                if zh { "透视投影 (Perspective)" } else { "Perspective" },
                            )
                            .clicked()
                        {
                            self.camera.projection = ProjectionMode::Perspective;
                            ui.close();
                        }
                        if ui
                            .selectable_label(
                                self.camera.projection == ProjectionMode::Orthographic,
                                if zh { "正交投影 (Orthographic)" } else { "Orthographic" },
                            )
                            .clicked()
                        {
                            self.camera.projection = ProjectionMode::Orthographic;
                            ui.close();
                        }
                    });
                    ui.menu_button(if zh { "画布背景" } else { "Canvas Backdrop" }, |ui| {
                        for preset in crate::theme::BackdropPreset::ALL {
                            if ui
                                .selectable_label(self.backdrop == preset, preset.label(zh))
                                .clicked()
                            {
                                self.backdrop = preset;
                                ui.close();
                            }
                        }
                    });
                    ui.separator();
                    ui.menu_button(if zh { "全局界面主题 (8套)" } else { "UI Theme (8)" }, |ui| {
                        for th in crate::theme::UiThemePreset::ALL {
                            if ui
                                .selectable_label(self.ui_theme == th, th.label(zh))
                                .clicked()
                            {
                                self.set_ui_theme(th);
                                ui.close();
                            }
                        }
                    });
                    ui.menu_button(if zh { "全局字体方案 (6套)" } else { "Font Scheme (6)" }, |ui| {
                        for fp in crate::i18n::UiFontPreset::ALL {
                            if ui
                                .selectable_label(
                                    self.custom_font_path.is_none() && self.ui_font_preset == fp,
                                    fp.label(zh),
                                )
                                .clicked()
                            {
                                self.custom_font_path = None;
                                self.ui_font_preset = fp;
                                ui.close();
                            }
                        }
                        ui.separator();
                        if ui
                            .button(if zh { "导入本机字体 (.ttf/.ttc/.otf)..." } else { "Import Local Font..." })
                            .clicked()
                        {
                            self.pending_native_open_font = true;
                            ui.close();
                        }
                    });
                    if ui
                        .button(if zh { "全局外观与字体定制窗口..." } else { "Appearance & Fonts..." })
                        .clicked()
                    {
                        self.show_appearance_window = true;
                        ui.close();
                    }
                    if ui
                        .button(if zh { "全 118 号元素周期表 & 专业调色器..." } else { "118-Element Periodic Table & Color Picker..." })
                        .clicked()
                    {
                        self.show_periodic_table = true;
                        ui.close();
                    }
                    ui.menu_button(self.tr("menu.view.language", &[]), |ui| {
                        if ui
                            .selectable_label(
                                self.i18n.locale == crate::i18n::Locale::ZhCn,
                                crate::i18n::Locale::ZhCn.display_name(),
                            )
                            .clicked()
                        {
                            self.set_locale(crate::i18n::Locale::ZhCn);
                            ui.close();
                        }
                        if ui
                            .selectable_label(
                                self.i18n.locale == crate::i18n::Locale::EnUs,
                                crate::i18n::Locale::EnUs.display_name(),
                            )
                            .clicked()
                        {
                            self.set_locale(crate::i18n::Locale::EnUs);
                            ui.close();
                        }
                    });
                    ui.separator();
                    ui.checkbox(&mut self.show_3d_labels, if zh { "3D 视口原子/测量标签" } else { "3D Floating Labels" });
                    ui.checkbox(&mut self.show_left_panel, if zh { "左侧控制面板" } else { "Left Panel" });
                    ui.checkbox(&mut self.show_right_inspector, if zh { "右侧原子检视器" } else { "Right Inspector" });
                    ui.checkbox(&mut self.show_timeline_dock, if zh { "轨迹时间轴" } else { "Trajectory Timeline" });
                    ui.checkbox(&mut self.show_view_window, if zh { "视图书签窗口" } else { "View Bookmarks" });
                    ui.checkbox(&mut self.show_console_window, if zh { "JSON 宏控制台" } else { "Macro Console" });
                    ui.checkbox(&mut self.show_volume_window, if zh { "体数据网格面板" } else { "Volume Grid" });
                });

                ui.menu_button(self.tr("menu.representation", &[]), |ui| {
                    use molnova_render::renderer::RepresentationMode;
                    if ui
                        .selectable_label(
                            self.render_panel.representation == RepresentationMode::BallStick,
                            self.tr("menu.representation.ball_stick", &[]),
                        )
                        .clicked()
                    {
                        self.dispatch(Command::SetDisplayMode(DisplayMode::BallAndStick));
                        ui.close();
                    }
                    if ui
                        .selectable_label(
                            self.render_panel.representation == RepresentationMode::Vdw,
                            self.tr("menu.representation.vdw", &[]),
                        )
                        .clicked()
                    {
                        self.dispatch(Command::SetDisplayMode(DisplayMode::Vdw));
                        ui.close();
                    }
                    if ui
                        .selectable_label(
                            self.render_panel.representation == RepresentationMode::Line,
                            self.tr("menu.representation.line", &[]),
                        )
                        .clicked()
                    {
                        self.dispatch(Command::SetDisplayMode(DisplayMode::Wireframe));
                        ui.close();
                    }
                    if ui
                        .selectable_label(
                            self.render_panel.representation == RepresentationMode::Points,
                            self.tr("menu.representation.points", &[]),
                        )
                        .clicked()
                    {
                        self.render_panel.representation = RepresentationMode::Points;
                        self.pending_upload = true;
                        ui.close();
                    }
                });

                ui.menu_button(self.tr("menu.selection", &[]), |ui| {
                    if ui.button(self.tr("menu.selection.clear", &[])).clicked() {
                        self.dispatch(Command::ClearSelection);
                        ui.close();
                    }
                    if ui.button(if zh { "隐藏选中原子" } else { "Hide Selected" }).clicked() {
                        self.dispatch(Command::HideSelected);
                        ui.close();
                    }
                    if ui.button(if zh { "孤立选中原子" } else { "Isolate Selected" }).clicked() {
                        self.dispatch(Command::IsolateSelected);
                        ui.close();
                    }
                    if ui.button(if zh { "显示全部原子" } else { "Unhide All" }).clicked() {
                        self.dispatch(Command::UnhideAll);
                        ui.close();
                    }
                });

                ui.menu_button(self.tr("menu.measure", &[]), |ui| {
                    if ui.button(self.tr("menu.measure.tools", &[])).clicked() {
                        self.show_left_panel = true;
                        self.sidebar_tab = crate::theme::SidebarTab::Tools;
                        ui.close();
                    }
                });

                ui.menu_button(self.tr("menu.trajectory", &[]), |ui| {
                    if ui
                        .button(if zh {
                            "加载 MD 轨迹 (.xtc / .gro)..."
                        } else {
                            "Load Trajectory (.xtc / .gro)..."
                        })
                        .clicked()
                    {
                        self.pending_native_open_trajectory = true;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(self.tr("menu.trajectory.play_pause", &[])).clicked() {
                        self.show_timeline_dock = true;
                        self.handle_timeline_action(
                            crate::panels::timeline::TimelineAction::TogglePlay,
                        );
                        ui.close();
                    }
                    if ui.button(self.tr("menu.trajectory.next", &[])).clicked() {
                        self.handle_timeline_action(
                            crate::panels::timeline::TimelineAction::StepForward,
                        );
                        ui.close();
                    }
                    if ui.button(self.tr("menu.trajectory.prev", &[])).clicked() {
                        self.handle_timeline_action(
                            crate::panels::timeline::TimelineAction::StepBackward,
                        );
                        ui.close();
                    }
                    if ui.button(self.tr("menu.trajectory.first", &[])).clicked() {
                        self.handle_timeline_action(
                            crate::panels::timeline::TimelineAction::FirstFrame,
                        );
                        ui.close();
                    }
                    if ui.button(self.tr("menu.trajectory.last", &[])).clicked() {
                        self.handle_timeline_action(
                            crate::panels::timeline::TimelineAction::LastFrame,
                        );
                        ui.close();
                    }
                });

                ui.menu_button(self.tr("menu.analysis", &[]), |ui| {
                    if ui.button(if zh { "轨道 / ESP / RDG 等值面 (Multiwfn)" } else { "Orbitals / ESP / RDG Isosurfaces" }).clicked() {
                        self.show_left_panel = true;
                        self.sidebar_tab = crate::theme::SidebarTab::Science;
                        self.analysis.sub_tab = crate::analysis::AnalysisSubTab::QcSurface;
                        ui.close();
                    }
                    if ui.button(if zh { "Dimer / 近邻团簇提取与导出" } else { "Dimer / Cluster Extractor" }).clicked() {
                        self.show_left_panel = true;
                        self.sidebar_tab = crate::theme::SidebarTab::Science;
                        self.analysis.sub_tab = crate::analysis::AnalysisSubTab::Dimer;
                        ui.close();
                    }
                    if ui.button(if zh { "MD 轨迹 RMSD / RMSF 分析" } else { "MD RMSD / RMSF" }).clicked() {
                        self.show_left_panel = true;
                        self.sidebar_tab = crate::theme::SidebarTab::Science;
                        self.analysis.sub_tab = crate::analysis::AnalysisSubTab::Trajectory;
                        ui.close();
                    }
                    if ui.button(if zh { "径向分布函数 RDF g(r) & XVG" } else { "RDF g(r) & XVG" }).clicked() {
                        self.show_left_panel = true;
                        self.sidebar_tab = crate::theme::SidebarTab::Science;
                        self.analysis.sub_tab = crate::analysis::AnalysisSubTab::RdfXvg;
                        ui.close();
                    }
                    if ui.button(if zh { "OSC 形态科学分析" } else { "OSC Morphology" }).clicked() {
                        self.show_left_panel = true;
                        self.sidebar_tab = crate::theme::SidebarTab::Science;
                        self.analysis.sub_tab = crate::analysis::AnalysisSubTab::Osc;
                        ui.close();
                    }
                    ui.separator();
                    if ui.button(if zh { "设备与 GPU 诊断" } else { "GPU Diagnostics" }).clicked() {
                        self.show_diagnostics_window = true;
                        ui.close();
                    }
                    if ui.button(self.tr("menu.analysis.metadata", &[])).clicked() {
                        self.show_about_dialog = true;
                        ui.close();
                    }
                });

                ui.menu_button(self.tr("menu.help", &[]), |ui| {
                    if ui.button(self.tr("menu.help.about", &[])).clicked() {
                        self.show_about_dialog = true;
                        ui.close();
                    }
                });

                // 右侧快捷功能胶囊（元素周期表 · 主题字体 · 明暗 · 语言 · 侧栏/检视器，菜单栏右侧空间充裕绝不重叠）
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.toggle_value(
                        &mut self.show_right_inspector,
                        if zh { "检视器" } else { "Inspector" },
                    );
                    ui.toggle_value(
                        &mut self.show_left_panel,
                        if zh { "侧栏" } else { "Sidebar" },
                    );
                    ui.separator();
                    if ui.button(self.i18n.locale.display_name()).clicked() {
                        self.i18n.toggle_locale();
                    }
                    if ui
                        .button(if self.dark_mode {
                            if zh { "暗色" } else { "Dark" }
                        } else if zh {
                            "亮色"
                        } else {
                            "Light"
                        })
                        .clicked()
                    {
                        let next_theme = if self.dark_mode {
                            crate::theme::UiThemePreset::AppleLight
                        } else {
                            crate::theme::UiThemePreset::LinearCharcoal
                        };
                        self.set_ui_theme(next_theme);
                        self.backdrop = if self.dark_mode {
                            crate::theme::BackdropPreset::Obsidian
                        } else {
                            crate::theme::BackdropPreset::PaperWhite
                        };
                    }
                    if ui
                        .selectable_label(
                            self.show_appearance_window,
                            if zh { "主题字体" } else { "Theme/Font" },
                        )
                        .on_hover_text(if zh {
                            "切换 5 套全局主题、5 套专业字体、全局字号与圆角风格"
                        } else {
                            "Customize global UI themes, font schemes, scale & corners"
                        })
                        .clicked()
                    {
                        self.show_appearance_window = !self.show_appearance_window;
                    }
                    if ui
                        .selectable_label(
                            self.show_periodic_table,
                            if zh { "元素周期表" } else { "Periodic Table" },
                        )
                        .on_hover_text(if zh {
                            "打开全 118 号元素周期表 & 专业 2D 色图调色器"
                        } else {
                            "Open Full 118-Element Periodic Table & Pro 2D Color Picker"
                        })
                        .clicked()
                    {
                        self.show_periodic_table = !self.show_periodic_table;
                    }
                    if ui
                        .selectable_label(
                            self.show_tcl_console,
                            if zh { "Tcl 控制台" } else { "Tcl Console" },
                        )
                        .on_hover_text(if zh {
                            "打开内置 VMD-Tcl 兼容命令控制台（支持 rotate / mol addrep / 导入 .tcl 脚本）"
                        } else {
                            "Open Built-in VMD-Tcl Command Console & Script Runner"
                        })
                        .clicked()
                    {
                        self.show_tcl_console = !self.show_tcl_console;
                    }
                    if ui
                        .selectable_label(
                            self.analysis_studio.detached_window_open,
                            if zh { "分析工作台" } else { "Analysis Studio" },
                        )
                        .on_hover_text(if zh {
                            "展开独立宽屏科研分析工作室（OPV形貌/渗流 · Dimer/G16 · MD动力学 · 非共价 · 量化ESP/RDG · SVG导出）"
                        } else {
                            "Open Wide Scientific Analysis Studio"
                        })
                        .clicked()
                    {
                        self.analysis_studio.detached_window_open =
                            !self.analysis_studio.detached_window_open;
                    }
                });
            });
        });

        // 2. 顶部快捷工具栏（文件 · 表示法 · 投影/视角 · 撤销重做 · 主题与语言）
        egui::Panel::top("top_toolbar").show(ui, |ui| {
            ui.add_space(2.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if ui.button(if zh { "打开文件" } else { "Open" }).clicked() {
                    self.pending_native_open = true;
                }
                if ui.button(if zh { "示例分子" } else { "Sample" }).clicked() {
                    self.load_sample_caffeine();
                }
                if ui
                    .selectable_label(
                        self.export_studio.open,
                        if zh { "导出中心" } else { "Export" },
                    )
                    .on_hover_text(if zh {
                        "统一导出中心：PNG/TIFF/SVG、PDB/GRO/XYZ/MOL/GJF/ORCA、OBJ/STL 3D网格、CSV/JSON/LaTeX、VMD-Tcl 脚本"
                    } else {
                        "Unified Export Center: Images, Structures/QC, 3D Meshes, Data/SI, VMD-Tcl"
                    })
                    .clicked()
                {
                    self.export_studio.open = !self.export_studio.open;
                }
                if ui
                    .selectable_label(
                        self.workflow_studio.open,
                        if zh { "白盒配方" } else { "Recipes" },
                    )
                    .on_hover_text(if zh {
                        "透明可调工作流配方：逐步勾选、自由改参、查看变更流水并一键转为 VMD-Tcl 脚本"
                    } else {
                        "Transparent step-by-step editable workflow recipes"
                    })
                    .clicked()
                {
                    self.workflow_studio.open = !self.workflow_studio.open;
                }

                ui.separator();

                use molnova_render::renderer::RepresentationMode;
                let cur_rep = self.render_panel.representation;
                if ui
                    .selectable_label(
                        cur_rep == RepresentationMode::BallStick && !self.licorice_mode,
                        self.tr("menu.representation.ball_stick", &[]),
                    )
                    .clicked()
                {
                    self.licorice_mode = false;
                    self.dispatch(Command::SetDisplayMode(DisplayMode::BallAndStick));
                }
                if ui
                    .selectable_label(
                        cur_rep == RepresentationMode::BallStick && self.licorice_mode,
                        if zh { "甘草棒" } else { "Licorice" },
                    )
                    .clicked()
                {
                    self.licorice_mode = true;
                    self.bond_radius = self.bond_radius.max(0.20);
                    self.dispatch(Command::SetDisplayMode(DisplayMode::BallAndStick));
                }
                if ui
                    .selectable_label(
                        cur_rep == RepresentationMode::Vdw,
                        self.tr("menu.representation.vdw", &[]),
                    )
                    .clicked()
                {
                    self.licorice_mode = false;
                    self.dispatch(Command::SetDisplayMode(DisplayMode::Vdw));
                }
                if ui
                    .selectable_label(
                        cur_rep == RepresentationMode::Line,
                        self.tr("menu.representation.line", &[]),
                    )
                    .clicked()
                {
                    self.licorice_mode = false;
                    self.dispatch(Command::SetDisplayMode(DisplayMode::Wireframe));
                }
                if ui
                    .selectable_label(
                        cur_rep == RepresentationMode::Points,
                        self.tr("menu.representation.points", &[]),
                    )
                    .clicked()
                {
                    self.licorice_mode = false;
                    self.render_panel.representation = RepresentationMode::Points;
                    self.pending_upload = true;
                }

                ui.separator();

                if ui
                    .selectable_label(self.hide_hydrogens, if zh { "隐藏 H" } else { "Hide H" })
                    .on_hover_text(if zh { "快捷键 H：一键隐藏/显示所有氢原子" } else { "Shortcut H: Toggle hydrogen atoms" })
                    .clicked()
                {
                    self.hide_hydrogens = !self.hide_hydrogens;
                    self.pending_upload = true;
                }
                if ui
                    .selectable_label(self.multi_layer_enabled, if zh { "多图层" } else { "Layers" })
                    .on_hover_text(if zh { "开启 VMD 风格多图层叠加绘图" } else { "Enable VMD-style multi-layer representations" })
                    .clicked()
                {
                    self.multi_layer_enabled = !self.multi_layer_enabled;
                    if self.multi_layer_enabled {
                        self.show_left_panel = true;
                        self.sidebar_tab = crate::theme::SidebarTab::Style;
                    }
                    self.pending_upload = true;
                }

                ui.separator();

                // 透视 / 正交投影一键切换
                use molnova_render::camera::ProjectionMode;
                if ui
                    .selectable_label(
                        self.camera.projection == ProjectionMode::Perspective,
                        if zh { "透视" } else { "Persp" },
                    )
                    .clicked()
                {
                    self.camera.projection = ProjectionMode::Perspective;
                }
                if ui
                    .selectable_label(
                        self.camera.projection == ProjectionMode::Orthographic,
                        if zh { "正交" } else { "Ortho" },
                    )
                    .clicked()
                {
                    self.camera.projection = ProjectionMode::Orthographic;
                }

                ui.separator();

                if ui.button(self.tr("toolbar.fit", &[])).clicked() {
                    self.dispatch(Command::FitBounds);
                }
                if ui.button(self.tr("toolbar.reset", &[])).clicked() {
                    self.dispatch(Command::ResetView);
                }

                ui.separator();

                if ui
                    .add_enabled(
                        self.commands.can_undo(),
                        egui::Button::new(self.tr("toolbar.undo", &[])),
                    )
                    .clicked()
                {
                    self.dispatch(Command::Undo);
                }
                if ui
                    .add_enabled(
                        self.commands.can_redo(),
                        egui::Button::new(self.tr("toolbar.redo", &[])),
                    )
                    .clicked()
                {
                    self.dispatch(Command::Redo);
                }
            });
            ui.add_space(2.0);
        });

        // 3. 底部时间轴（仅在加载了轨迹或用户主动打开时显示，静态分子不再白占底部空间）
        if self.trajectory.is_some() || self.show_timeline_dock {
            egui::Panel::bottom("timeline_dock").show(ui, |ui| {
                let action = self.timeline_panel.ui(ui);
                self.handle_timeline_action(action);
            });
        }

        // 4. 底部状态栏（精炼优雅）
        egui::Panel::bottom("bottom_status_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                match &self.load_status {
                    LoadStatus::Empty => {
                        ui.label(
                            egui::RichText::new(self.tr("status.empty", &[])).color(muted),
                        );
                    }
                    LoadStatus::Loading { loaded_atoms, path } => {
                        ui.spinner();
                        let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
                        let atoms_s = loaded_atoms.to_string();
                        ui.label(self.tr(
                            "status.loading",
                            &[("file", fname), ("atoms", &atoms_s)],
                        ));
                        if ui.button(if zh { "取消" } else { "Cancel" }).clicked() {
                            self.cancel_load();
                        }
                    }
                    LoadStatus::Ready => {
                        let count = self.atom_count().to_string();
                        ui.label(
                            egui::RichText::new(self.tr("status.ready", &[("atoms", &count)]))
                                .color(accent),
                        );
                    }
                    LoadStatus::Error(err) => {
                        let full = self.tr("status.error", &[("message", err)]);
                        let wrapped = crate::i18n::wrap_error_preserving_path(&full, 72).join("\n");
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(wrapped)
                                    .color(egui::Color32::from_rgb(248, 113, 113)),
                            )
                            .wrap(),
                        );
                    }
                }
                if let Some(ref toast) = self.status_toast {
                    ui.separator();
                    ui.colored_label(accent, toast);
                }
                ui.separator();
                let exp_btn_label = if self.explorer.enabled {
                    if zh { "漫游中 (Shift+F)" } else { "Explorer ON (Shift+F)" }
                } else if zh {
                    "漫游探索 (Shift+F)"
                } else {
                    "Explorer (Shift+F)"
                };
                if ui.small_button(exp_btn_label).clicked() {
                    let entering = self.explorer.toggle_in_place(&mut self.camera);
                    if entering {
                        self.explorer.saved_fog_density = Some(self.fog_density);
                        self.fog_density = self.fog_density.max(crate::explorer::EXPLORER_COMFORT_FOG_DENSITY);
                    } else if let Some(prev_fog) = self.explorer.saved_fog_density.take() {
                        self.fog_density = prev_fog;
                    }
                }
                if self.explorer.enabled {
                    let adv_label = if self.explorer.show_advanced_controls {
                        if zh { "高级/IMD（开）" } else { "Advanced/IMD ON" }
                    } else if zh {
                        "高级/IMD"
                    } else {
                        "Advanced/IMD"
                    };
                    if ui.small_button(adv_label).clicked() {
                        self.explorer.show_advanced_controls = !self.explorer.show_advanced_controls;
                    }
                }
                if let Some(badge) = self.explorer.active_mask_badge_localized(zh) {
                    ui.colored_label(egui::Color32::from_rgb(56, 189, 248), badge);
                } else if self.explorer.visual_preset != crate::explorer::OpvVisualPreset::None {
                    ui.label(
                        egui::RichText::new(self.explorer.visual_preset.short_label_localized(zh))
                            .color(muted),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let w = self.window_size.0.to_string();
                    let h = self.window_size.1.to_string();
                    ui.label(
                        egui::RichText::new(
                            self.tr("status.viewport", &[("width", &w), ("height", &h)]),
                        )
                        .color(muted),
                    );
                    ui.separator();
                    let proj_txt = match (self.camera.projection, zh) {
                        (molnova_render::camera::ProjectionMode::Perspective, true) => {
                            "360° 轨迹球 · 透视"
                        }
                        (molnova_render::camera::ProjectionMode::Orthographic, true) => {
                            "360° 轨迹球 · 正交"
                        }
                        (molnova_render::camera::ProjectionMode::Perspective, false) => {
                            "360° Trackball · Persp"
                        }
                        (molnova_render::camera::ProjectionMode::Orthographic, false) => {
                            "360° Trackball · Ortho"
                        }
                    };
                    ui.label(egui::RichText::new(proj_txt).color(muted));
                });
            });
        });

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
                                                let mut remove_layer: Option<usize> = None;
                                                let mut layer_changed = false;
                                                for (idx, layer) in self.layers.iter_mut().enumerate() {
                                                    ui.push_id(idx, |ui| {
                                                        egui::Frame::NONE
                                                            .fill(if dark { egui::Color32::from_rgb(16, 21, 31) } else { egui::Color32::from_rgb(241, 245, 250) })
                                                            .stroke(egui::Stroke::new(1.0, if dark { egui::Color32::from_rgb(44, 58, 82) } else { egui::Color32::from_rgb(203, 213, 225) }))
                                                            .corner_radius(egui::CornerRadius::same(6))
                                                            .inner_margin(egui::Margin::same(6))
                                                            .show(ui, |ui| {
                                                                ui.horizontal(|ui| {
                                                                    if ui.checkbox(&mut layer.enabled, "").changed() {
                                                                        layer_changed = true;
                                                                    }
                                                                    ui.add(egui::TextEdit::singleline(&mut layer.name).desired_width(110.0));
                                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                                        if ui.small_button("×").clicked() {
                                                                            remove_layer = Some(idx);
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
                                                    });
                                                    ui.add_space(4.0);
                                                }
                                                if let Some(i) = remove_layer
                                                    && self.layers.len() > 1
                                                {
                                                    self.layers.remove(i);
                                                    layer_changed = true;
                                                }
                                                if layer_changed {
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
                                                        self.shading_style = sh;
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
                                                        self.color_palette = pal;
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
                                            self.measurement_panel.render_ui_localized(ui, mol_ref, zh);
                                        },
                                    );
                                }
                                crate::theme::SidebarTab::Science => {
                                    let mol_arc = self.active_scene.clone();
                                    let sel_atom_id = self.selected_atom.as_ref().map(|s| s.atom_id);
                                    let sel_set: std::collections::BTreeSet<molnova_core::atom::AtomId> =
                                        self.selection.iter().collect();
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

        // 6.5 3D 视口浮动原子/测量标签叠加（精准投影到 central_rect，零偏移）
        if self.show_3d_labels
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
            if let Some(sel) = &self.selected_atom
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

            // 几何测量连线与中点读数徽章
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
                        painter.line_segment(
                            [w[0], w[1]],
                            egui::Stroke::new(1.8, egui::Color32::from_rgb(250, 204, 21)),
                        );
                    }
                    let mid = egui::Pos2::new(
                        pts.iter().map(|p| p.x).sum::<f32>() / pts.len() as f32,
                        pts.iter().map(|p| p.y).sum::<f32>() / pts.len() as f32,
                    );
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
            if self.analysis_studio.show_noncovalent_3d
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
