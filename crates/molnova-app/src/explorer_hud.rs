//! Explorer Mode HUD overlay (crosshair, scanner pill, mini-map, micro-env & IMD/sandbox cards).

use crate::explorer::{CollisionMode, ExplorerState, unit_cell_matrix};
use molnova_core::molecule::UnitCell;
use molnova_render::camera::Camera;
use nalgebra::Vector3;

pub fn draw_explorer_hud(
    ctx: &egui::Context,
    camera: &Camera,
    cell: Option<&UnitCell>,
    explorer: &mut ExplorerState,
    zh: bool,
) {
    let screen = ctx.content_rect();
    let center = screen.center();

    // 1. Subtle center crosshair
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("explorer_crosshair"),
    ));
    let ch_col = egui::Color32::from_rgba_unmultiplied(226, 232, 240, 175);
    let r = 6.0;
    painter.line_segment([egui::pos2(center.x - r, center.y), egui::pos2(center.x - 2.0, center.y)], egui::Stroke::new(1.2, ch_col));
    painter.line_segment([egui::pos2(center.x + 2.0, center.y), egui::pos2(center.x + r, center.y)], egui::Stroke::new(1.2, ch_col));
    painter.line_segment([egui::pos2(center.x, center.y - r), egui::pos2(center.x, center.y - 2.0)], egui::Stroke::new(1.2, ch_col));
    painter.line_segment([egui::pos2(center.x, center.y + 2.0), egui::pos2(center.x, center.y + r)], egui::Stroke::new(1.2, ch_col));

    // 2. Compact top-center Field Scanner status & Fly-to-Hotspot pill
    egui::Area::new(egui::Id::unique("explorer_top_pill"))
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 58.0))
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(egui::Color32::from_rgba_unmultiplied(15, 23, 42, 205))
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(100, 116, 139, 130)))
                .corner_radius(14.0)
                .inner_margin(egui::Margin::symmetric(12, 5))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        let scan_txt = if zh {
                            format!(
                                "扫描 {} · 给体 {} / 受体 {} / 共轭 {} / 二聚体 {}",
                                explorer.discovered_atoms.len(),
                                explorer.discovered_donors,
                                explorer.discovered_acceptors,
                                explorer.discovered_cores,
                                explorer.discovered_dimers
                            )
                        } else {
                            format!(
                                "Scanned {} · D {} / A {} / Core {} / Dimer {}",
                                explorer.discovered_atoms.len(),
                                explorer.discovered_donors,
                                explorer.discovered_acceptors,
                                explorer.discovered_cores,
                                explorer.discovered_dimers
                            )
                        };
                        ui.label(egui::RichText::new(scan_txt).color(egui::Color32::from_rgb(203, 213, 225)).size(11.0));
                        if let Some(ft) = &explorer.fly_to {
                            let lbl = if zh {
                                format!("飞往: {} · 取消", ft.label)
                            } else {
                                format!("Flying: {} · Cancel", ft.label)
                            };
                            if ui.small_button(lbl).clicked() {
                                explorer.fly_to = None;
                            }
                        } else {
                            let btn = if zh { "飞往热点" } else { "Fly to Hotspot" };
                            if ui.small_button(btn).clicked() {
                                explorer.fly_to_hotspot_requested = true;
                            }
                        }
                        let log_lbl = match (zh, explorer.show_discovery_log) {
                            (true, true) => "图鉴 ▾",
                            (true, false) => "图鉴 ▸",
                            (false, true) => "Log ▾",
                            (false, false) => "Log ▸",
                        };
                        if ui.small_button(log_lbl).clicked() {
                            explorer.show_discovery_log = !explorer.show_discovery_log;
                        }
                    });
                });
        });

    // 2b. Collapsible Field Scanner discovery log (closed by default, zero clutter)
    if explorer.show_discovery_log {
        egui::Area::new(egui::Id::unique("explorer_discovery_log"))
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 92.0))
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(15, 23, 42, 220))
                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(100, 116, 139, 135)))
                    .corner_radius(10.0)
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_max_width(360.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(if zh { "微观发现图鉴" } else { "Discovery Log" })
                                    .strong()
                                    .color(egui::Color32::WHITE)
                                    .size(11.5),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if !explorer.discovery_log.is_empty()
                                    && ui.small_button(if zh { "清空" } else { "Clear" }).clicked()
                                {
                                    explorer.clear_discoveries();
                                }
                            });
                        });
                        if explorer.discovery_log.is_empty() {
                            ui.label(
                                egui::RichText::new(if zh {
                                    "准星对准分子即可自动收录至图鉴。"
                                } else {
                                    "Aim the crosshair at a molecule to record entries."
                                })
                                .color(egui::Color32::LIGHT_GRAY)
                                .size(11.0),
                            );
                        } else {
                            egui::ScrollArea::vertical()
                                .max_height(180.0)
                                .show(ui, |ui| {
                                    for (idx, entry) in explorer.discovery_log.iter().enumerate() {
                                        ui.horizontal(|ui| {
                                            let dimer_txt = entry
                                                .nearest_dimer_dist
                                                .map(|d| format!(" · π-π {d:.1}Å"))
                                                .unwrap_or_default();
                                            let row_txt = format!(
                                                "{} (#{} · {}{dimer_txt})",
                                                entry.residue_name, entry.atom_id, entry.role_label
                                            );
                                            ui.label(
                                                egui::RichText::new(row_txt)
                                                    .color(egui::Color32::from_rgb(226, 232, 240))
                                                    .size(11.0),
                                            );
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui.small_button(if zh { "飞往" } else { "Go" }).clicked() {
                                                    explorer.fly_to_discovery_requested = Some(idx);
                                                }
                                            });
                                        });
                                    }
                                });
                        }
                    });
            });
    }

    // 3. Lightweight 3D unit cell minimap (top-right, offset below gizmo)
    if let Some(uc) = cell
        && let Some(mat) = unit_cell_matrix(uc)
        && let Some(inv) = mat.try_inverse()
    {
        egui::Area::new(egui::Id::unique("explorer_minimap"))
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, 260.0))
            .interactable(false)
            .show(ctx, |ui| {
                let size = egui::vec2(84.0, 84.0);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                let p = ui.painter();
                p.rect_filled(rect, 6.0, egui::Color32::from_rgba_unmultiplied(15, 23, 42, 165));
                p.rect_stroke(rect, 6.0, egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(100, 116, 139, 120)), egui::StrokeKind::Inside);
                let eye = Vector3::new(camera.eye.x as f64, camera.eye.y as f64, camera.eye.z as f64);
                let frac = inv * eye;
                let fx = frac.x.rem_euclid(1.0) as f32;
                let fz = frac.z.rem_euclid(1.0) as f32;
                let dot = egui::pos2(rect.left() + 8.0 + fx * (size.x - 16.0), rect.top() + 8.0 + fz * (size.y - 16.0));
                p.circle_filled(dot, 3.5, egui::Color32::from_rgb(56, 189, 248));
            });
    }

    // 4. Right-bottom microenvironment readout card
    if let Some(card) = &explorer.micro_env {
        egui::Area::new(egui::Id::unique("explorer_micro_env_card"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-14.0, -34.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(15, 23, 42, 212))
                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(56, 189, 248, 150)))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        let role_zh = if zh {
                            match card.role_label {
                                "Donor" => "给体",
                                "Acceptor" => "受体",
                                "Solvent" => "溶剂",
                                "Conjugated Core" => "共轭核",
                                "Aliphatic / Sidechain" => "烷基/侧链",
                                other => other,
                            }
                        } else {
                            card.role_label
                        };
                        ui.label(
                            egui::RichText::new(format!("{role_zh} · #{} ({})", card.atom_id, card.residue_name))
                                .color(egui::Color32::from_rgb(56, 189, 248))
                                .strong()
                                .size(11.5),
                        );
                        if let Some(tilt) = card.tilt_deg {
                            let orient = if zh {
                                match card.orientation_label {
                                    "Face-on" => "面朝向",
                                    "Edge-on" => "边朝向",
                                    "Tilted" => "倾斜",
                                    other => other,
                                }
                            } else {
                                card.orientation_label
                            };
                            let lbl = if zh {
                                format!("倾角：{tilt:.1}°（{orient}）")
                            } else {
                                format!("Tilt: {tilt:.1}° ({orient})")
                            };
                            ui.label(egui::RichText::new(lbl).color(egui::Color32::LIGHT_GRAY).size(11.0));
                        }
                        if let (Some(d), Some(s)) = (card.nearest_dimer_dist, card.nearest_dimer_slip) {
                            let lbl = if zh {
                                format!("最近二聚体：d={d:.2} Å，滑移={s:.2} Å")
                            } else {
                                format!("Dimer: d={d:.2} Å, slip={s:.2} Å")
                            };
                            ui.label(egui::RichText::new(lbl).color(egui::Color32::LIGHT_GRAY).size(11.0));
                        }
                        if let Some(spd) = card.speed_ang_per_frame {
                            let lbl = if zh {
                                format!("速度：{spd:.3} Å/帧")
                            } else {
                                format!("Speed: {spd:.3} Å/frame")
                            };
                            ui.label(egui::RichText::new(lbl).color(egui::Color32::LIGHT_GRAY).size(11.0));
                        }
                        if explorer.rider.target_atom.is_some() {
                            let lbl = if zh { "跟随视角已开启（按 G 解锁）" } else { "Rider Cam ON (G to unlock)" };
                            ui.label(egui::RichText::new(lbl).color(egui::Color32::from_rgb(250, 204, 21)).size(10.5));
                        }
                    });
            });
    }

    // 5. Honest Toy Sandbox badge whenever active (off by default)
    if explorer.toy_sandbox_enabled {
        egui::Area::new(egui::Id::unique("explorer_toy_sandbox_badge"))
            .anchor(egui::Align2::LEFT_TOP, egui::vec2(14.0, 44.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(120, 53, 15, 215))
                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(251, 191, 36)))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(if zh { "沙盒模式 · 启发式局部松弛" } else { molnova_science::imd::SANDBOX_MODE_BADGE })
                                .color(egui::Color32::from_rgb(253, 224, 71))
                                .strong()
                                .size(11.0),
                        );
                        ui.label(
                            egui::RichText::new(if zh { "非力场简化物理（仅用于交互演示）" } else { molnova_science::imd::TOY_PHYSICS_BADGE })
                                .color(egui::Color32::WHITE)
                                .size(10.0),
                        );
                    });
            });
    }

    // 6. Clean left-bottom Explorer card (essential controls only; advanced IMD/debug collapsed by default)
    egui::Area::new(egui::Id::unique("explorer_imd_status_card"))
        .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(14.0, -34.0))
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(egui::Color32::from_rgba_unmultiplied(15, 23, 42, 212))
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(100, 116, 139, 140)))
                .corner_radius(6.0)
                .inner_margin(egui::Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(if zh {
                            "WASD/方向键 移动 · 右键拖动 视角 · 滚轮 推进 · Esc 退出"
                        } else {
                            "WASD/Arrows move · Right-drag look · Wheel dolly · Esc exit"
                        })
                        .color(egui::Color32::from_rgb(148, 163, 184))
                        .size(10.0),
                    );
                    ui.horizontal(|ui| {
                        let coll_lbl = match explorer.collision_mode {
                            CollisionMode::Ghost => if zh { "穿模模式 (C)" } else { "Ghost (C)" },
                            CollisionMode::PoreCollider => if zh { "碰撞模式 (C)" } else { "Collider (C)" },
                        };
                        if ui.small_button(coll_lbl).clicked() {
                            explorer.collision_mode = match explorer.collision_mode {
                                CollisionMode::Ghost => CollisionMode::PoreCollider,
                                CollisionMode::PoreCollider => CollisionMode::Ghost,
                            };
                        }
                        if ui.small_button(if zh { "声呐 (Tab)" } else { "Sonar (Tab)" }).clicked() {
                            let eye = [camera.eye.x, camera.eye.y, camera.eye.z];
                            explorer.trigger_sonar(eye);
                        }
                        let adv_lbl = if explorer.show_advanced_controls {
                            if zh { "高级 / IMD ▾" } else { "Advanced / IMD ▾" }
                        } else if zh {
                            "高级 / IMD ▸"
                        } else {
                            "Advanced / IMD ▸"
                        };
                        if ui.small_button(adv_lbl).clicked() {
                            explorer.show_advanced_controls = !explorer.show_advanced_controls;
                        }
                    });
                    ui.add(
                        egui::Slider::new(&mut explorer.bubble_radius_ang, 1.5..=20.0)
                            .text(if zh { "防挡视线气泡 Å ([/])" } else { "Bubble Å ([/])" }),
                    );
                    if explorer.show_advanced_controls || explorer.imd_connected || explorer.toy_sandbox_enabled {
                        ui.separator();
                        ui.add(
                            egui::Slider::new(&mut explorer.base_speed_ang_per_s, 1.0..=20.0)
                                .text(if zh { "漫游速度 Å/s" } else { "Speed Å/s" }),
                        );
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut explorer.pbc_wrap_walk, if zh { "边界循环" } else { "PBC Wrap" });
                            let lock_lbl = if explorer.mouse_locked {
                                if zh { "解锁鼠标" } else { "Unlock Mouse" }
                            } else if zh {
                                "锁定鼠标"
                            } else {
                                "Lock Mouse"
                            };
                            if ui.small_button(lock_lbl).clicked() {
                                explorer.lock_mouse_toggle_requested = true;
                            }
                        });
                        let status_col = if explorer.imd_connected {
                            egui::Color32::from_rgb(52, 211, 153)
                        } else {
                            egui::Color32::LIGHT_GRAY
                        };
                        let status_zh = if zh {
                            match explorer.imd_status_label.as_str() {
                                "Disconnected" => "未连接",
                                "Connected" => "已连接",
                                "Paused" => "已暂停",
                                "Running" => "运行中",
                                other => other,
                            }
                        } else {
                            explorer.imd_status_label.as_str()
                        };
                        ui.label(
                            egui::RichText::new(format!(
                                "IMD {}:{} · {status_zh}",
                                explorer.imd_host, explorer.imd_port
                            ))
                            .color(status_col)
                            .strong()
                            .size(10.5),
                        );
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut explorer.imd_host)
                                    .desired_width(88.0)
                                    .hint_text("127.0.0.1"),
                            );
                            ui.add(egui::DragValue::new(&mut explorer.imd_port).range(1..=65535).prefix(":"));
                            if explorer.imd_connected {
                                if ui.small_button(if zh { "断开" } else { "Disconnect" }).clicked() {
                                    explorer.imd_disconnect_requested = true;
                                }
                            } else if ui.small_button(if zh { "连接" } else { "Connect" }).clicked() {
                                explorer.imd_connect_requested = true;
                            }
                        });
                        if explorer.imd_connected {
                            ui.horizontal(|ui| {
                                if ui.small_button(if zh { "继续" } else { "Go" }).clicked() {
                                    explorer.imd_go_requested = true;
                                }
                                if ui.small_button(if zh { "暂停" } else { "Pause" }).clicked() {
                                    explorer.imd_pause_requested = true;
                                }
                                if ui.small_button(if zh { "拉动 +X" } else { "Pull +X" }).clicked() {
                                    explorer.imd_pull_requested = true;
                                }
                            });
                        }
                        if let Some(temp) = explorer.imd_last_temp {
                            let etot = explorer.imd_last_etot.unwrap_or(0.0);
                            ui.label(
                                egui::RichText::new(format!(
                                    "T={temp:.1} K  E={etot:.1}  F={:.2}",
                                    explorer.imd_last_force_mag
                                ))
                                .color(egui::Color32::LIGHT_GRAY)
                                .size(10.0),
                            );
                        }
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut explorer.toy_sandbox_enabled, if zh { "局部松弛沙盒" } else { "Toy Sandbox" });
                            if ui.small_button(if zh { "重置沙盒" } else { "Reset" }).clicked() {
                                explorer.toy_reset_requested = true;
                            }
                        });
                        if explorer.pbc_ghost_count > 0 {
                            ui.label(
                                egui::RichText::new(if zh {
                                    format!("边界镜像原子：{}", explorer.pbc_ghost_count)
                                } else {
                                    format!("PBC Ghosts: {}", explorer.pbc_ghost_count)
                                })
                                .color(egui::Color32::from_rgb(148, 163, 184))
                                .size(9.5),
                            );
                        }
                        ui.label(
                            egui::RichText::new(molnova_science::imd::gromacs_imd_command(explorer.imd_port))
                                .color(egui::Color32::from_rgb(148, 163, 184))
                                .size(9.0),
                        );
                    }
                });
        });
}

