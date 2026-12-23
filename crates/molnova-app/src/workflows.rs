//! Transparent White-Box Workflow Recipes (白盒可调工作流配方)
//!
//! 告别“黑盒一键宏”：把 OSC 分层、VESTA 晶体风、主客体半透明对比等复合操作拆解为
//! 每一步可见、可单独勾选开关、可实时改参、可一键翻译为 VMD-Tcl 脚本的透明工作流。

use crate::layers::{LayerDrawMode, VisualLayer};
use crate::theme::{studio_card, unconfined_window_rect};
use egui::{Color32, RichText, Vec2};
use molnova_render::colors::ColorPalette;
use molnova_render::renderer::ShadingStyle;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RecipeKind {
    #[default]
    OscBlend,
    VestaCrystal,
    HostGuestContrast,
}

impl RecipeKind {
    pub const ALL: [Self; 3] = [Self::OscBlend, Self::VestaCrystal, Self::HostGuestContrast];

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::OscBlend, true) => "OSC 给受体分层配方",
            (Self::OscBlend, false) => "OSC Blend Recipe",
            (Self::VestaCrystal, true) => "VESTA 晶体风配方",
            (Self::VestaCrystal, false) => "VESTA Crystal Recipe",
            (Self::HostGuestContrast, true) => "主客体半透明对比配方",
            (Self::HostGuestContrast, false) => "Host-Guest Contrast",
        }
    }
}

/// 白盒工作流可调状态（全部参数公开透明可编辑）
#[derive(Debug, Clone)]
pub struct WorkflowStudioState {
    pub open: bool,
    pub active_recipe: RecipeKind,
    // OSC Blend 步骤开关与参数
    pub osc_step_hide_h: bool,
    pub osc_step_donor: bool,
    pub osc_donor_expr: String,
    pub osc_donor_rgb: [u8; 3],
    pub osc_donor_opacity: f32,
    pub osc_step_acceptor: bool,
    pub osc_acceptor_expr: String,
    pub osc_acceptor_rgb: [u8; 3],
    pub osc_acceptor_opacity: f32,
    pub osc_step_solvent: bool,
    pub osc_solvent_expr: String,
    pub osc_solvent_rgb: [u8; 3],
    pub osc_solvent_opacity: f32,
    pub osc_step_camera_bg: bool,
    pub osc_white_bg: bool,
    pub osc_ortho: bool,
    pub osc_show_box: bool,
    // VESTA 晶体风步骤开关与参数
    pub vesta_step_palette: bool,
    pub vesta_step_white_ortho: bool,
    pub vesta_step_box: bool,
    pub vesta_step_supercell: bool,
    pub vesta_supercell: [u8; 3],
    // 主客体对比步骤开关与参数
    pub hg_step_focus: bool,
    pub hg_focus_expr: String,
    pub hg_focus_rgb: [u8; 3],
    pub hg_step_ghost_env: bool,
    pub hg_ghost_opacity: f32,
    pub hg_step_clay_fit: bool,
    // 最近执行流水（让人一眼看清刚才到底改了哪些状态）
    pub action_log: Vec<String>,
}

impl Default for WorkflowStudioState {
    fn default() -> Self {
        Self {
            open: false,
            active_recipe: RecipeKind::OscBlend,
            osc_step_hide_h: true,
            osc_step_donor: true,
            osc_donor_expr: "resname DON DO PM6 D18".to_string(),
            osc_donor_rgb: [37, 99, 235],
            osc_donor_opacity: 1.0,
            osc_step_acceptor: true,
            osc_acceptor_expr: "resname ACC AC Y6 FCL".to_string(),
            osc_acceptor_rgb: [249, 115, 22],
            osc_acceptor_opacity: 1.0,
            osc_step_solvent: true,
            osc_solvent_expr: "resname CF CLF DIO SOL HOH".to_string(),
            osc_solvent_rgb: [148, 163, 184],
            osc_solvent_opacity: 0.28,
            osc_step_camera_bg: true,
            osc_white_bg: true,
            osc_ortho: true,
            osc_show_box: true,
            vesta_step_palette: true,
            vesta_step_white_ortho: true,
            vesta_step_box: true,
            vesta_step_supercell: false,
            vesta_supercell: [2, 2, 1],
            hg_step_focus: true,
            hg_focus_expr: "resname DON".to_string(),
            hg_focus_rgb: [14, 165, 233],
            hg_step_ghost_env: true,
            hg_ghost_opacity: 0.22,
            hg_step_clay_fit: true,
            action_log: Vec::new(),
        }
    }
}

/// 工作流执行结果动作
#[derive(Debug, Clone)]
pub enum WorkflowAction {
    RunActiveRecipe,
    SendTclToConsole(String),
}

impl WorkflowStudioState {
    pub fn push_log(&mut self, msg: impl Into<String>) {
        self.action_log.push(msg.into());
        if self.action_log.len() > 40 {
            let drain = self.action_log.len() - 40;
            self.action_log.drain(0..drain);
        }
    }

    /// 把当前激活配方的所有勾选步骤 100% 透明翻译为可读可改的 VMD-Tcl 脚本
    pub fn compile_to_tcl(&self) -> String {
        let mut out = String::new();
        match self.active_recipe {
            RecipeKind::OscBlend => {
                out.push_str("# === MolNova 白盒配方导出：OSC 给受体分层渲染 ===\n");
                if self.osc_step_hide_h {
                    out.push_str("# Step 1: 隐藏氢原子\nhide element H\n\n");
                }
                if self.osc_step_donor || self.osc_step_acceptor || self.osc_step_solvent {
                    out.push_str("mol delrep all top\n");
                }
                if self.osc_step_donor {
                    out.push_str(&format!(
                        "# Step 2: 给体图层 ({})\nmol representation Licorice 0.22\nmol selection {}\nmol color ColorID 0\nmol material Transparent {:.2}\nmol addrep top\n\n",
                        self.osc_donor_expr, self.osc_donor_expr, self.osc_donor_opacity
                    ));
                }
                if self.osc_step_acceptor {
                    out.push_str(&format!(
                        "# Step 3: 受体图层 ({})\nmol representation Licorice 0.22\nmol selection {}\nmol color ColorID 3\nmol material Transparent {:.2}\nmol addrep top\n\n",
                        self.osc_acceptor_expr, self.osc_acceptor_expr, self.osc_acceptor_opacity
                    ));
                }
                if self.osc_step_solvent {
                    out.push_str(&format!(
                        "# Step 4: 溶剂/添加剂背景图层\nmol representation Lines 1.0\nmol selection {}\nmol color ColorID 6\nmol material Transparent {:.2}\nmol addrep top\n\n",
                        self.osc_solvent_expr, self.osc_solvent_opacity
                    ));
                }
                if self.osc_step_camera_bg {
                    out.push_str("# Step 5: 画布与投影\n");
                    if self.osc_white_bg {
                        out.push_str("color Display Background white\n");
                    }
                    if self.osc_ortho {
                        out.push_str("display projection Orthographic\n");
                    }
                    if self.osc_show_box {
                        out.push_str("pbc box -color blue\n");
                    }
                }
            }
            RecipeKind::VestaCrystal => {
                out.push_str("# === MolNova 白盒配方导出：VESTA 晶体风格 ===\n");
                if self.vesta_step_palette {
                    out.push_str("# Step 1: 经典球棍与 VESTA 元素色\nstyle studio\n");
                }
                if self.vesta_step_white_ortho {
                    out.push_str("# Step 2: 论文纯白 + 正交投影\ncolor Display Background white\ndisplay projection Orthographic\n");
                }
                if self.vesta_step_box {
                    out.push_str("# Step 3: 显示晶胞框\npbc box -color blue\n");
                }
            }
            RecipeKind::HostGuestContrast => {
                out.push_str("# === MolNova 白盒配方导出：主客体半透明对比 ===\n");
                out.push_str("mol delrep all top\n");
                if self.hg_step_focus {
                    out.push_str(&format!(
                        "# Step 1: 核心高亮主体\nmol representation Licorice 0.24\nmol selection {}\nmol color ColorID 10\nmol material Transparent 1.00\nmol addrep top\n\n",
                        self.hg_focus_expr
                    ));
                }
                if self.hg_step_ghost_env {
                    out.push_str(&format!(
                        "# Step 2: 其余环境基质半透明化\nmol representation Lines 1.0\nmol selection not ({})\nmol color ColorID 6\nmol material Transparent {:.2}\nmol addrep top\n\n",
                        self.hg_focus_expr, self.hg_ghost_opacity
                    ));
                }
                if self.hg_step_clay_fit {
                    out.push_str("# Step 3: 柔光黏土材质 + 适配视角\nstyle clay\n");
                }
            }
        }
        out
    }

    /// 构造 OSC 配方对应的图层数组（仅包含用户勾选的步骤）
    pub fn build_osc_layers(&self) -> Vec<VisualLayer> {
        let mut layers = Vec::new();
        if self.osc_step_donor {
            layers.push(VisualLayer {
                name: "给体 Donor".to_string(),
                enabled: true,
                selection_expr: self.osc_donor_expr.clone(),
                draw_mode: LayerDrawMode::Licorice,
                use_custom_color: true,
                custom_rgb: self.osc_donor_rgb,
                atom_scale: 0.42,
                bond_radius: 0.20,
                opacity: self.osc_donor_opacity,
                ..VisualLayer::default()
            });
        }
        if self.osc_step_acceptor {
            layers.push(VisualLayer {
                name: "受体 Acceptor".to_string(),
                enabled: true,
                selection_expr: self.osc_acceptor_expr.clone(),
                draw_mode: LayerDrawMode::Licorice,
                use_custom_color: true,
                custom_rgb: self.osc_acceptor_rgb,
                atom_scale: 0.42,
                bond_radius: 0.20,
                opacity: self.osc_acceptor_opacity,
                ..VisualLayer::default()
            });
        }
        if self.osc_step_solvent {
            layers.push(VisualLayer {
                name: "溶剂/添加剂".to_string(),
                enabled: true,
                selection_expr: self.osc_solvent_expr.clone(),
                draw_mode: LayerDrawMode::Wireframe,
                use_custom_color: true,
                custom_rgb: self.osc_solvent_rgb,
                atom_scale: 0.30,
                bond_radius: 0.12,
                opacity: self.osc_solvent_opacity,
                ..VisualLayer::default()
            });
        }
        layers
    }

    /// 构造主客体半透明对比图层数组
    pub fn build_host_guest_layers(&self) -> Vec<VisualLayer> {
        let mut layers = Vec::new();
        if self.hg_step_focus {
            layers.push(VisualLayer {
                name: "核心关注分子".to_string(),
                enabled: true,
                selection_expr: self.hg_focus_expr.clone(),
                draw_mode: LayerDrawMode::Licorice,
                use_custom_color: true,
                custom_rgb: self.hg_focus_rgb,
                atom_scale: 0.44,
                bond_radius: 0.22,
                opacity: 1.0,
                ..VisualLayer::default()
            });
        }
        if self.hg_step_ghost_env {
            layers.push(VisualLayer {
                name: "半透明环境基质".to_string(),
                enabled: true,
                selection_expr: format!("not ({})", self.hg_focus_expr),
                draw_mode: LayerDrawMode::Wireframe,
                use_custom_color: true,
                custom_rgb: [156, 163, 175],
                atom_scale: 0.28,
                bond_radius: 0.11,
                opacity: self.hg_ghost_opacity,
                ..VisualLayer::default()
            });
        }
        layers
    }
}

/// 渲染「白盒可调工作流配方」浮动工作室窗口
pub fn ui_workflow_studio_window(
    ctx: &egui::Context,
    state: &mut WorkflowStudioState,
    available_resnames: &[String],
    dark: bool,
    zh: bool,
) -> Option<WorkflowAction> {
    if !state.open {
        return None;
    }

    let mut action: Option<WorkflowAction> = None;
    let mut is_open = state.open;

    let default_sz = crate::theme::adaptive_window_size(ctx, 620.0, 540.0, 340.0, 260.0);
    egui::Window::new(if zh {
        "透明白盒工作流配方 · 每一步可见 / 可勾选 / 可改参 / 可转脚本"
    } else {
        "Transparent Workflow Recipes · Editable Step-by-Step Pipeline"
    })
    .id(egui::Id::from(egui::ViewportId::from_hash_of(
        "molnova_whitebox_workflow_win",
    )))
    .open(&mut is_open)
    .resizable(true)
    .collapsible(true)
    .constrain_to(unconfined_window_rect(ctx))
    .default_pos(crate::theme::centered_window_pos(ctx, default_sz.x, default_sz.y))
    .default_size(default_sz)
    .min_size(Vec2::new(340.0, 260.0))
    .show(ctx, |ui| {
        ui.horizontal_wrapped(|ui| {
            for rk in RecipeKind::ALL {
                if ui
                    .selectable_label(state.active_recipe == rk, RichText::new(rk.label(zh)).strong())
                    .clicked()
                {
                    state.active_recipe = rk;
                }
            }
        });
        ui.separator();

        egui::ScrollArea::vertical()
            .id_salt("whitebox_workflow_body_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                match state.active_recipe {
                    RecipeKind::OscBlend => {
                        studio_card(
                            ui,
                            dark,
                            Some(if zh {
                                "步骤清单（勾选决定是否执行，所有颜色/残基/透明度均可自由修改）"
                            } else {
                                "Step Checklist (toggle steps & customize every parameter)"
                            }),
                            |ui| {
                                ui.checkbox(
                                    &mut state.osc_step_hide_h,
                                    if zh { "Step 1 · 隐藏所有氢原子 (H)" } else { "Step 1 · Hide Hydrogen Atoms" },
                                );
                                ui.separator();

                                ui.horizontal_wrapped(|ui| {
                                    ui.checkbox(
                                        &mut state.osc_step_donor,
                                        if zh { "Step 2 · 给体图层" } else { "Step 2 · Donor Layer" },
                                    );
                                    ui.color_edit_button_srgb(&mut state.osc_donor_rgb);
                                    ui.add(
                                        egui::Slider::new(&mut state.osc_donor_opacity, 0.1..=1.0)
                                            .text(if zh { "不透明度" } else { "Opacity" }),
                                    );
                                });
                                if state.osc_step_donor {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(if zh { "选区表达式:" } else { "Selection:" });
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.osc_donor_expr)
                                                .desired_width((ui.available_width() - 120.0).clamp(130.0, 280.0)),
                                        );
                                        if !available_resnames.is_empty() {
                                            egui::ComboBox::from_id_salt("wf_donor_res_pick")
                                                .selected_text(if zh { "+快选残基" } else { "+Residue" })
                                                .width(86.0)
                                                .show_ui(ui, |ui| {
                                                    for r in available_resnames {
                                                        if ui.selectable_label(false, r).clicked() {
                                                            state.osc_donor_expr = format!("resname {r}");
                                                        }
                                                    }
                                                });
                                        }
                                    });
                                }
                                ui.separator();

                                ui.horizontal_wrapped(|ui| {
                                    ui.checkbox(
                                        &mut state.osc_step_acceptor,
                                        if zh { "Step 3 · 受体图层" } else { "Step 3 · Acceptor Layer" },
                                    );
                                    ui.color_edit_button_srgb(&mut state.osc_acceptor_rgb);
                                    ui.add(
                                        egui::Slider::new(&mut state.osc_acceptor_opacity, 0.1..=1.0)
                                            .text(if zh { "不透明度" } else { "Opacity" }),
                                    );
                                });
                                if state.osc_step_acceptor {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(if zh { "选区表达式:" } else { "Selection:" });
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.osc_acceptor_expr)
                                                .desired_width((ui.available_width() - 120.0).clamp(130.0, 280.0)),
                                        );
                                        if !available_resnames.is_empty() {
                                            egui::ComboBox::from_id_salt("wf_acc_res_pick")
                                                .selected_text(if zh { "+快选残基" } else { "+Residue" })
                                                .width(86.0)
                                                .show_ui(ui, |ui| {
                                                    for r in available_resnames {
                                                        if ui.selectable_label(false, r).clicked() {
                                                            state.osc_acceptor_expr = format!("resname {r}");
                                                        }
                                                    }
                                                });
                                        }
                                    });
                                }
                                ui.separator();

                                ui.horizontal_wrapped(|ui| {
                                    ui.checkbox(
                                        &mut state.osc_step_solvent,
                                        if zh { "Step 4 · 溶剂/添加剂图层" } else { "Step 4 · Solvent Layer" },
                                    );
                                    ui.color_edit_button_srgb(&mut state.osc_solvent_rgb);
                                    ui.add(
                                        egui::Slider::new(&mut state.osc_solvent_opacity, 0.05..=1.0)
                                            .text(if zh { "不透明度" } else { "Opacity" }),
                                    );
                                });
                                if state.osc_step_solvent {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(if zh { "选区表达式:" } else { "Selection:" });
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.osc_solvent_expr)
                                                .desired_width((ui.available_width() - 90.0).clamp(140.0, 320.0)),
                                        );
                                    });
                                }
                                ui.separator();

                                ui.checkbox(
                                    &mut state.osc_step_camera_bg,
                                    if zh { "Step 5 · 调整画布背景、投影与晶胞框" } else { "Step 5 · Backdrop, Projection & Box" },
                                );
                                if state.osc_step_camera_bg {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.checkbox(&mut state.osc_white_bg, if zh { "论文纯白背景" } else { "White Backdrop" });
                                        ui.checkbox(&mut state.osc_ortho, if zh { "正交投影" } else { "Orthographic" });
                                        ui.checkbox(&mut state.osc_show_box, if zh { "显示晶胞边框" } else { "Show Unit Cell" });
                                    });
                                }
                            },
                        );
                    }

                    RecipeKind::VestaCrystal => {
                        studio_card(
                            ui,
                            dark,
                            Some(if zh {
                                "VESTA 晶体风步骤清单（按需勾选，不再强制改写全部设置）"
                            } else {
                                "VESTA Crystal Style Steps"
                            }),
                            |ui| {
                                ui.checkbox(
                                    &mut state.vesta_step_palette,
                                    if zh { "Step 1 · 切为 VESTA 经典元素配色 + 球棍模型" } else { "Step 1 · VESTA Palette + Ball & Stick" },
                                );
                                ui.checkbox(
                                    &mut state.vesta_step_white_ortho,
                                    if zh { "Step 2 · 切换论文纯白画布 + 正交投影" } else { "Step 2 · Paper White + Orthographic" },
                                );
                                ui.checkbox(
                                    &mut state.vesta_step_box,
                                    if zh { "Step 3 · 显示 3D 晶胞边框与 a/b/c 轴" } else { "Step 3 · Show Unit Cell Box" },
                                );
                                ui.horizontal_wrapped(|ui| {
                                    ui.checkbox(
                                        &mut state.vesta_step_supercell,
                                        if zh { "Step 4 · 晶胞扩胞:" } else { "Step 4 · Supercell:" },
                                    );
                                    for (idx, lbl) in [(0usize, "a"), (1, "b"), (2, "c")] {
                                        ui.label(lbl);
                                        ui.add(
                                            egui::DragValue::new(&mut state.vesta_supercell[idx])
                                                .range(1..=4),
                                        );
                                    }
                                });
                            },
                        );
                    }

                    RecipeKind::HostGuestContrast => {
                        studio_card(
                            ui,
                            dark,
                            Some(if zh {
                                "主客体半透明对比步骤清单（聚焦核心分子 + 柔化周边基质）"
                            } else {
                                "Host-Guest Contrast Steps"
                            }),
                            |ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.checkbox(
                                        &mut state.hg_step_focus,
                                        if zh { "Step 1 · 核心高亮分子:" } else { "Step 1 · Focus Group:" },
                                    );
                                    ui.color_edit_button_srgb(&mut state.hg_focus_rgb);
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut state.hg_focus_expr)
                                            .desired_width((ui.available_width() - 110.0).clamp(140.0, 290.0)),
                                    );
                                    if !available_resnames.is_empty() {
                                        egui::ComboBox::from_id_salt("wf_hg_res_pick")
                                            .selected_text(if zh { "+快选残基" } else { "+Residue" })
                                            .width(86.0)
                                            .show_ui(ui, |ui| {
                                                for r in available_resnames {
                                                    if ui.selectable_label(false, r).clicked() {
                                                        state.hg_focus_expr = format!("resname {r}");
                                                    }
                                                }
                                            });
                                    }
                                });
                                ui.separator();
                                ui.horizontal_wrapped(|ui| {
                                    ui.checkbox(
                                        &mut state.hg_step_ghost_env,
                                        if zh { "Step 2 · 周边环境半透明化" } else { "Step 2 · Ghost Context" },
                                    );
                                    ui.add(
                                        egui::Slider::new(&mut state.hg_ghost_opacity, 0.05..=0.65)
                                            .text(if zh { "环境透明度" } else { "Opacity" }),
                                    );
                                });
                                ui.checkbox(
                                    &mut state.hg_step_clay_fit,
                                    if zh { "Step 3 · 启用柔光黏土材质并居中适配" } else { "Step 3 · Soft Clay Shading + Fit" },
                                );
                            },
                        );
                    }
                }

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(
                            RichText::new(if zh { "▶ 运行已勾选步骤" } else { "▶ Run Checked Steps" })
                                .strong(),
                        )
                        .clicked()
                    {
                        action = Some(WorkflowAction::RunActiveRecipe);
                    }
                    if ui
                        .button(if zh {
                            "📜 翻译为 VMD-Tcl 脚本到控制台编辑"
                        } else {
                            "📜 Open as VMD-Tcl Script"
                        })
                        .clicked()
                    {
                        action = Some(WorkflowAction::SendTclToConsole(state.compile_to_tcl()));
                    }
                    if ui.small_button(if zh { "恢复默认参数" } else { "Reset Defaults" }).clicked() {
                        let open_keep = state.open;
                        let rk = state.active_recipe;
                        let logs = state.action_log.clone();
                        *state = WorkflowStudioState::default();
                        state.open = open_keep;
                        state.active_recipe = rk;
                        state.action_log = logs;
                    }
                });

                if !state.action_log.is_empty() {
                    ui.add_space(8.0);
                    studio_card(
                        ui,
                        dark,
                        Some(if zh {
                            "最近执行变更流水（透明记录每次生效的参数变化）"
                        } else {
                            "Live Action Log"
                        }),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("workflow_action_log_scroll")
                                .max_height(130.0)
                                .show(ui, |ui| {
                                    for line in state.action_log.iter().rev() {
                                        ui.label(
                                            RichText::new(format!("• {line}"))
                                                .small()
                                                .color(Color32::from_rgb(148, 163, 184)),
                                        );
                                    }
                                });
                        },
                    );
                }
            });
    });

    state.open = is_open;
    action
}

/// VESTA 配色/材质辅助常量供 AppState 统一应用
pub const VESTA_DEFAULT_PALETTE: ColorPalette = ColorPalette::ClassicJmol;
pub const VESTA_DEFAULT_SHADING: ShadingStyle = ShadingStyle::StudioPbr;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitebox_recipe_respects_step_toggles_and_generates_tcl() {
        let wf = WorkflowStudioState {
            osc_step_solvent: false,
            ..Default::default()
        };
        let layers = wf.build_osc_layers();
        assert_eq!(layers.len(), 2, "unchecked solvent step must not be emitted");

        let tcl = wf.compile_to_tcl();
        assert!(tcl.contains("hide element H"));
        assert!(tcl.contains("resname DON"));
        assert!(!tcl.contains("resname CF"));
    }
}
