//! File Menu — 顶部文件菜单与打开/最近文件/取消加载交互

use crate::state::AppState;

/// 渲染顶部菜单栏中的 "File" 下拉菜单及模态对话框
pub fn render_file_menu(ui: &mut egui::Ui, state: &mut AppState) {
    ui.menu_button(state.tr("menu.file", &[]), |ui| {
        if ui.button(state.tr("menu.file.open", &[])).clicked() {
            state.open_dialog_open = true;
        }

        ui.menu_button(state.tr("menu.file.recent", &[]), |ui| {
            if state.recent_files.is_empty() {
                ui.label(state.tr("menu.file.recent.empty", &[]));
            } else {
                let recents = state.recent_files.clone();
                for path in recents {
                    let display_name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("unknown");
                    if ui
                        .button(display_name)
                        .on_hover_text(path.display().to_string())
                        .clicked()
                    {
                        state.open_file(path);
                    }
                }
            }
        });

        ui.separator();

        if state.active_job.is_some() && ui.button(state.tr("menu.file.cancel", &[])).clicked() {
            state.cancel_load();
        }

        if state.active_scene.is_some() && ui.button(state.tr("menu.file.close", &[])).clicked() {
            state.close_scene();
        }

        ui.separator();

        if ui.button(state.tr("menu.file.exit", &[])).clicked() {
            ui.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    });

    // 模态对话框：手动输入/打开文件路径
    if state.open_dialog_open {
        egui::Window::new("Open Molecular File (PDB / GRO)")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                ui.label("Enter absolute or relative path to .pdb or .gro file:");
                let text_edit = egui::TextEdit::singleline(&mut state.open_path_input)
                    .hint_text("e.g. data/protein.pdb")
                    .desired_width(360.0);
                ui.add(text_edit);

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Open").clicked() {
                        let path = std::path::PathBuf::from(state.open_path_input.trim());
                        state.open_file(path);
                        state.open_dialog_open = false;
                    }
                    if ui.button("Cancel").clicked() {
                        state.open_dialog_open = false;
                    }
                });
            });
    }

    // 模态对话框：文件加载/校验失败错误提示
    if let Some(err) = state.error_dialog.clone() {
        egui::Window::new("File Load Error")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                ui.colored_label(egui::Color32::RED, format!("⚠️ {err}"));
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Dismiss").clicked() {
                        state.error_dialog = None;
                    }
                });
            });
    }
}
