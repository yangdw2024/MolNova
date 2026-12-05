//! File Menu — 顶部文件菜单与打开/最近文件/保存/导出/恢复工作流（P3-03 契约）

use crate::recent::{RecentFilesStore, SaveOutcome, atomic_save_bytes};
use crate::state::AppState;
use std::path::Path;

/// 渲染顶部菜单栏中的 "File / 文件" 下拉菜单及模态对话框
pub fn render_file_menu(ui: &mut egui::Ui, state: &mut AppState) {
    let zh = state.i18n.locale == crate::i18n::Locale::ZhCn;
    ui.menu_button(state.tr("menu.file", &[]), |ui| {
        if ui.button(state.tr("menu.file.open", &[])).clicked() {
            state.pending_native_open = true;
            ui.close();
        }

        if ui
            .button(if zh {
                "通过路径打开..."
            } else {
                "Open by Path..."
            })
            .clicked()
        {
            state.open_dialog_open = true;
            ui.close();
        }

        if ui
            .button(if zh {
                "加载示例分子 (咖啡因)"
            } else {
                "Load Sample (Caffeine)"
            })
            .clicked()
        {
            state.load_sample_caffeine();
            ui.close();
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
                    let missing_mark = if path.is_file() { "" } else { " [Missing]" };
                    if ui
                        .button(format!("{display_name}{missing_mark}"))
                        .on_hover_text(path.display().to_string())
                        .clicked()
                    {
                        state.open_file(path);
                        ui.close();
                    }
                }
            }
        });

        ui.separator();

        if ui
            .add_enabled(
                state.active_scene.is_some(),
                egui::Button::new(state.tr("menu.file.save_project", &[])),
            )
            .clicked()
        {
            state.pending_overwrite_path = state.last_attempted_path.clone();
            state.pending_native_save_project = true;
            ui.close();
        }

        if ui
            .button(if zh {
                "导出中心 (PNG/TIFF/SVG/PDB/GRO/GJF/OBJ/Tcl)..."
            } else {
                "Export Center (All Formats)..."
            })
            .clicked()
        {
            state.export_studio.open = true;
            ui.close();
        }

        if ui
            .add_enabled(
                state.active_scene.is_some(),
                egui::Button::new(if zh {
                    "快速导出 PNG 图像..."
                } else {
                    "Quick Export PNG..."
                }),
            )
            .clicked()
        {
            state.pending_native_export_png = true;
            ui.close();
        }

        ui.separator();

        if state.active_job.is_some() && ui.button(state.tr("menu.file.cancel", &[])).clicked() {
            state.cancel_load();
            ui.close();
        }

        if state.active_scene.is_some() && ui.button(state.tr("menu.file.close", &[])).clicked() {
            state.close_scene();
            ui.close();
        }

        ui.separator();

        if ui.button(state.tr("menu.file.exit", &[])).clicked() {
            ui.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    });

    // 模态对话框：手动输入/打开文件路径（支持中文、空格与引号路径规范化）
    if state.open_dialog_open {
        egui::Window::new(if zh {
            "打开分子文件 (PDB / GRO / XYZ / MOL2 / SDF)"
        } else {
            "Open Molecular File (PDB / GRO / XYZ / MOL2 / SDF)"
        })
        .collapsible(true)
        .resizable(true)
        .constrain_to(crate::theme::unconfined_window_rect(ui.ctx()))
        .default_pos(crate::theme::centered_window_pos(ui.ctx(), 480.0, 220.0))
        .default_width(480.0)
        .show(ui.ctx(), |ui| {
            egui::ScrollArea::both()
                .id_salt("open_file_dialog_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.label(if zh {
                        "输入分子文件路径，或点击“浏览...”选择本地文件："
                    } else {
                        "Enter molecular file path, or click Browse to pick a local file:"
                    });
                    ui.horizontal(|ui| {
                        let text_edit = egui::TextEdit::singleline(&mut state.open_path_input)
                            .hint_text("e.g. data/蛋白 结构.pdb")
                            .desired_width((ui.available_width() - 90.0).max(160.0));
                        ui.add(text_edit);
                        if ui.button(if zh { "浏览..." } else { "Browse..." }).clicked() {
                            state.open_dialog_open = false;
                            state.pending_native_open = true;
                        }
                    });

                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button(if zh { "打开" } else { "Open" }).clicked() {
                            let path = RecentFilesStore::normalize_dialog_path(&state.open_path_input);
                            state.open_file(path);
                            state.open_dialog_open = false;
                        }
                        if ui.button(if zh { "取消" } else { "Cancel" }).clicked() {
                            state.open_dialog_open = false;
                        }
                    });
                });
        });
    }

    // 模态对话框：大文件（例如 100M 原子）缓存磁盘需求提示
    if let Some(prompt) = state.pending_large_file_prompt.clone()
        && let Some(msg) = prompt.warning_message
    {
        egui::Window::new("Large Dataset Cache Notice")
            .collapsible(true)
            .resizable(true)
            .constrain_to(crate::theme::unconfined_window_rect(ui.ctx()))
            .default_pos(crate::theme::centered_window_pos(ui.ctx(), 460.0, 220.0))
            .default_width(460.0)
            .show(ui.ctx(), |ui| {
                egui::ScrollArea::both()
                    .id_salt("large_notice_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(msg).wrap());
                        ui.separator();
                        if ui.button("Acknowledge").clicked() {
                            state.pending_large_file_prompt = None;
                        }
                    });
            });
    }

    // 模态对话框：文件加载/校验失败错误提示（支持失败重试与可清除关闭）
    if let Some(err) = state.error_dialog.clone() {
        let wrapped = crate::i18n::wrap_error_preserving_path(&err, 64).join("\n");
        egui::Window::new("File Load Error")
            .collapsible(true)
            .resizable(true)
            .constrain_to(crate::theme::unconfined_window_rect(ui.ctx()))
            .default_pos(crate::theme::centered_window_pos(ui.ctx(), 460.0, 220.0))
            .default_width(460.0)
            .show(ui.ctx(), |ui| {
                egui::ScrollArea::both()
                    .id_salt("file_error_dialog_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(format!("⚠ {wrapped}"))
                                    .color(egui::Color32::RED),
                            )
                            .wrap(),
                        );
                        ui.separator();
                        ui.horizontal(|ui| {
                            if state.last_attempted_path.is_some() && ui.button("Retry").clicked() {
                                state.retry_last_open();
                            }
                            if ui.button("Dismiss").clicked() {
                                state.dismiss_error();
                            }
                        });
                    });
            });
    }
}

/// 供保存/导出菜单调用的带覆盖确认原子保存入口
pub fn save_with_overwrite_confirmation(
    target: &Path,
    payload: &[u8],
    confirmed_overwrite: bool,
) -> Result<SaveOutcome, String> {
    atomic_save_bytes(target, payload, confirmed_overwrite)
}
