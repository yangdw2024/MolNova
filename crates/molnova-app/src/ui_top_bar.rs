//! Top menu bar, quick toolbar, welcome banner, and bottom status bar for `AppState`.

use crate::commands::Command;
use crate::state::{AppState, DisplayMode, LoadStatus};

impl AppState {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_top_bars_and_status(
        &mut self,
        ui: &mut egui::Ui,
        zh: bool,
        _dark: bool,
        accent: egui::Color32,
        muted: egui::Color32,
        current_bbox: Option<([f32; 3], [f32; 3])>,
    ) {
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
                ui.horizontal(|ui| {
                    if ui
                        .checkbox(
                            &mut self.pbc_unwrap_playback,
                            if zh {
                                "实时 PBC 整分子去跨盒 (Whole)"
                            } else {
                                "Live PBC Unwrap (Whole)"
                            },
                        )
                        .on_hover_text(if zh {
                            "播放 GROMACS/XTC 轨迹时自动修复跨周期性边界的化学键拉丝"
                        } else {
                            "Keep molecules whole across periodic box boundaries during playback"
                        })
                        .changed()
                    {
                        self.apply_trajectory_frame();
                        self.pending_upload = true;
                    }
                    ui.separator();
                    let has_traj = self
                        .trajectory
                        .as_ref()
                        .is_some_and(|t| t.frame_count() > 1);
                    if ui
                        .add_enabled(
                            has_traj,
                            egui::Button::new(if zh { "导出 GIF" } else { "Export GIF" }).small(),
                        )
                        .on_hover_text(if zh {
                            "使用内置纯 Rust GIF89a 编码器导出轨迹动画（零外部依赖）"
                        } else {
                            "Export trajectory animation with built-in pure-Rust GIF89a encoder"
                        })
                        .clicked()
                    {
                        self.pending_export_gif = true;
                    }
                    let has_ffmpeg = crate::video_export::ffmpeg_available();
                    if ui
                        .add_enabled(
                            has_traj && has_ffmpeg,
                            egui::Button::new(if zh { "导出 MP4" } else { "Export MP4" }).small(),
                        )
                        .on_hover_text(if has_ffmpeg {
                            if zh {
                                "调用系统 ffmpeg 导出 H.264 MP4 动画"
                            } else {
                                "Export H.264 MP4 animation via system ffmpeg"
                            }
                        } else if zh {
                            "未检测到系统 ffmpeg，请先安装或使用 GIF 导出"
                        } else {
                            "ffmpeg not detected on PATH; use GIF export or install ffmpeg"
                        })
                        .clicked()
                    {
                        self.pending_export_mp4 = true;
                    }
                });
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

    }
}
