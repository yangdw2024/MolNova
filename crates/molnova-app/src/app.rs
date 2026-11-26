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

    /// 渲染主桌面 egui 界面（顶部菜单栏、左侧工具与属性面板、底部状态栏、模态框）
    pub fn render_ui(&mut self, ui: &mut egui::Ui) {
        // 顶部菜单栏（所有菜单与操作文案均通过 i18n key 驱动）
        egui::Panel::top("top_menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                crate::panels::render_file_menu(ui, self);
                ui.menu_button(self.tr("menu.edit", &[]), |ui| {
                    if ui.button(self.tr("menu.edit.undo", &[])).clicked() {
                        self.dispatch(Command::Undo);
                    }
                    if ui.button(self.tr("menu.edit.redo", &[])).clicked() {
                        self.dispatch(Command::Redo);
                    }
                    if ui
                        .button(self.tr("menu.edit.undo_selection", &[]))
                        .clicked()
                        && self.selection_panel.undo(&mut self.selection)
                    {
                        self.pending_upload = true;
                    }
                });
                ui.menu_button(self.tr("menu.view", &[]), |ui| {
                    if ui.button(self.tr("menu.view.reset", &[])).clicked() {
                        self.dispatch(Command::ResetView);
                    }
                    if ui.button(self.tr("menu.view.fit", &[])).clicked() {
                        self.dispatch(Command::FitBounds);
                    }
                    if ui.button(self.tr("menu.view.close", &[])).clicked() {
                        self.dispatch(Command::CloseScene);
                    }
                    ui.separator();
                    ui.menu_button(self.tr("menu.view.language", &[]), |ui| {
                        if ui
                            .button(crate::i18n::Locale::ZhCn.display_name())
                            .clicked()
                        {
                            self.set_locale(crate::i18n::Locale::ZhCn);
                        }
                        if ui
                            .button(crate::i18n::Locale::EnUs.display_name())
                            .clicked()
                        {
                            self.set_locale(crate::i18n::Locale::EnUs);
                        }
                    });
                });
                ui.menu_button(self.tr("menu.representation", &[]), |ui| {
                    if ui
                        .button(self.tr("menu.representation.ball_stick", &[]))
                        .clicked()
                    {
                        self.dispatch(Command::SetDisplayMode(DisplayMode::BallAndStick));
                    }
                    if ui.button(self.tr("menu.representation.vdw", &[])).clicked() {
                        self.dispatch(Command::SetDisplayMode(DisplayMode::Vdw));
                    }
                    if ui
                        .button(self.tr("menu.representation.line", &[]))
                        .clicked()
                    {
                        self.dispatch(Command::SetDisplayMode(DisplayMode::Wireframe));
                    }
                });
                ui.menu_button(self.tr("menu.selection", &[]), |ui| {
                    if ui.button(self.tr("menu.selection.clear", &[])).clicked() {
                        self.dispatch(Command::ClearSelection);
                    }
                });
                ui.menu_button(self.tr("menu.measure", &[]), |ui| {
                    let _ = ui.button(self.tr("menu.measure.tools", &[]));
                });
                ui.menu_button(self.tr("menu.trajectory", &[]), |ui| {
                    if ui
                        .button(self.tr("menu.trajectory.play_pause", &[]))
                        .clicked()
                    {
                        self.handle_timeline_action(
                            crate::panels::timeline::TimelineAction::TogglePlay,
                        );
                    }
                    if ui.button(self.tr("menu.trajectory.next", &[])).clicked() {
                        self.handle_timeline_action(
                            crate::panels::timeline::TimelineAction::StepForward,
                        );
                    }
                    if ui.button(self.tr("menu.trajectory.prev", &[])).clicked() {
                        self.handle_timeline_action(
                            crate::panels::timeline::TimelineAction::StepBackward,
                        );
                    }
                    if ui.button(self.tr("menu.trajectory.first", &[])).clicked() {
                        self.handle_timeline_action(
                            crate::panels::timeline::TimelineAction::FirstFrame,
                        );
                    }
                    if ui.button(self.tr("menu.trajectory.last", &[])).clicked() {
                        self.handle_timeline_action(
                            crate::panels::timeline::TimelineAction::LastFrame,
                        );
                    }
                });
                ui.menu_button(self.tr("menu.analysis", &[]), |ui| {
                    let _ = ui.button(self.tr("menu.analysis.metadata", &[]));
                });
                ui.menu_button(self.tr("menu.help", &[]), |ui| {
                    let _ = ui.button(self.tr("menu.help.about", &[]));
                });
            });
        });

        // 顶部快捷工具栏（统一经 Command 分发 + 语言切换按钮）
        egui::Panel::top("top_toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui.button(self.tr("toolbar.reset", &[])).clicked() {
                    self.dispatch(Command::ResetView);
                }
                if ui.button(self.tr("toolbar.fit", &[])).clicked() {
                    self.dispatch(Command::FitBounds);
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
                ui.separator();
                if ui.button(self.i18n.locale.display_name()).clicked() {
                    self.i18n.toggle_locale();
                }
                ui.separator();
                let st = format!("{:?}", self.lifecycle_state());
                ui.label(self.tr("toolbar.state", &[("state", &st)]));
            });
        });

        // 底部时间轴控制面板（F6-01 契约集成）
        if self.trajectory.is_some() || self.timeline_panel.open {
            egui::Panel::bottom("timeline_dock").show(ui, |ui| {
                let action = self.timeline_panel.ui(ui);
                self.handle_timeline_action(action);
            });
        }

        // 底部状态栏
        egui::Panel::bottom("bottom_status_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                match &self.load_status {
                    LoadStatus::Empty => {
                        ui.label("Status: Ready (No molecule loaded)");
                    }
                    LoadStatus::Loading { loaded_atoms, path } => {
                        ui.spinner();
                        let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
                        ui.label(format!("Loading {fname}... {loaded_atoms} atoms"));
                        if ui.button("Cancel").clicked() {
                            self.cancel_load();
                        }
                    }
                    LoadStatus::Ready => {
                        let count = self.atom_count();
                        ui.label(format!("Status: Ready | Atoms: {count}"));
                    }
                    LoadStatus::Error(err) => {
                        let full = self.tr("status.error", &[("message", err)]);
                        let wrapped = crate::i18n::wrap_error_preserving_path(&full, 72).join("\n");
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(wrapped).color(egui::Color32::RED),
                            )
                            .wrap(),
                        );
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(format!(
                        "Viewport: {}x{}",
                        self.window_size.0, self.window_size.1
                    ));
                });
            });
        });

        // 左侧控制侧边栏
        egui::Panel::left("left_control_panel")
            .default_size(220.0)
            .show(ui, |ui| {
                ui.heading("MolNova Control");
                ui.separator();

                ui.collapsing("Molecule Info", |ui| {
                    if let Some(scene) = &self.active_scene {
                        ui.label(format!("Name: {}", self.molecule_name()));
                        ui.label(format!("Atoms: {}", scene.atom_count()));
                        ui.label(format!("Bonds: {}", scene.bond_count()));
                        if let Some(ref sha) = scene.source_sha256 {
                            let short_sha = if sha.len() >= 12 { &sha[..12] } else { sha };
                            ui.label(format!("Source SHA: {short_sha}..."));
                        }
                    } else {
                        ui.label("No molecule loaded");
                    }
                });

                ui.separator();
                if let Some(scene) = &self.active_scene
                    && let Some(ref cell) = scene.cell
                {
                    ui.collapsing("Unit Cell / Box", |ui| {
                        ui.label(format!("a: {:.3} Å ({:.3} nm)", cell.a, cell.a / 10.0));
                        ui.label(format!("b: {:.3} Å ({:.3} nm)", cell.b, cell.b / 10.0));
                        ui.label(format!("c: {:.3} Å ({:.3} nm)", cell.c, cell.c / 10.0));
                        ui.label(format!(
                            "Angles: α={:.1}°, β={:.1}°, γ={:.1}°",
                            cell.alpha, cell.beta, cell.gamma
                        ));
                    });
                    ui.separator();
                }

                ui.collapsing("Atom Properties", |ui| {
                    if let Some(info) = &self.selected_atom {
                        ui.label(format!("AtomId: {}", info.atom_id));
                        ui.label(format!("Raw Serial: {}", info.raw_serial));
                        ui.label(format!("Element: {}", info.element));
                        ui.label(format!(
                            "Residue: {} (seq: {})",
                            info.residue_name, info.res_seq
                        ));
                        ui.label(format!("Atom Name: {}", info.atom_name));
                        ui.label(format!(
                            "Coord: [{:.3}, {:.3}, {:.3}] Å",
                            info.position[0], info.position[1], info.position[2]
                        ));
                    } else {
                        ui.label("No atom selected");
                    }
                });

                ui.separator();
                let mol_arc = self.active_scene.clone();
                if let Some(clicked_id) =
                    self.structure_tree
                        .ui(ui, mol_arc.as_deref(), &mut self.selection)
                {
                    self.select_atom(clicked_id);
                }

                ui.separator();
                let mol_ref = self.active_scene.as_deref();
                self.measurement_panel.render_ui(ui, mol_ref);

                ui.separator();
                let mol_arc2 = self.active_scene.clone();
                if self
                    .selection_panel
                    .ui(ui, mol_arc2.as_deref(), &mut self.selection)
                {
                    self.pending_upload = true;
                }

                ui.separator();
                if self.render_panel.ui(ui) {
                    self.pending_upload = true;
                }

                ui.separator();
                ui.collapsing("Rendering Settings", |ui| {
                    ui.label("Representation:");
                    ui.radio_value(
                        &mut self.display_mode,
                        DisplayMode::BallAndStick,
                        "Ball & Stick",
                    );
                    ui.radio_value(&mut self.display_mode, DisplayMode::Vdw, "Van der Waals");
                    ui.radio_value(&mut self.display_mode, DisplayMode::Wireframe, "Wireframe");
                });

                ui.separator();
                self.osc_panel.ui(ui, self.active_scene.as_deref());
            });

        egui::Panel::right("inspector_panel")
            .default_size(250.0)
            .resizable(true)
            .show(ui, |ui| {
                let mol_arc = self.active_scene.clone();
                let sel_clone = self.selected_atom.clone();
                if let Some(jump_id) =
                    self.inspector_panel
                        .ui(ui, mol_arc.as_deref(), sel_clone.as_ref())
                {
                    self.select_atom(jump_id);
                }
            });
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
