//! Export Center, PNG/TIFF/PathTrace offscreen rendering, explorer preset sync,
//! and composite offscreen rendering for `MolNovaWindowApp`.

use crate::{MolNovaApp, MolNovaWindowApp};
use molnova_render::DepthTarget;
use molnova_render::context::{RenderContext, RenderError};
use molnova_render::renderer::SceneRenderer;
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::upload::GpuScene;
use std::path::Path;

impl MolNovaWindowApp {
    pub(crate) fn process_pending_exports_and_presets(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        let Some(ctx) = &mut self.render_ctx else {
            return;
        };
        let Some(renderer) = &mut self.renderer else {
            return;
        };
                // 处理统一「导出中心」触发的全格式导出动作（PNG / 无损 300-600 DPI TIFF / 文本结构与脚本）
                if let Some(exp_act) = self.app.pending_export_action.take() {
                    match exp_act {
                        crate::export_studio::ExportAction::SaveTextFile {
                            title,
                            default_name: _,
                            filter_label,
                            extension,
                            content,
                        } => {
                            if let Some(path) = crate::native_dialog::pick_save_file_with_ext(
                                &title,
                                &filter_label,
                                &extension,
                            ) {
                                match std::fs::write(&path, content.as_bytes()) {
                                    Ok(()) => {
                                        let msg = format!("已导出: {}", path.display());
                                        self.app.export_studio.last_status = Some(msg.clone());
                                        self.app.status_toast = Some(msg);
                                    }
                                    Err(e) => {
                                        let msg = format!("导出失败: {e}");
                                        self.app.export_studio.last_status = Some(msg.clone());
                                        self.app.status_toast = Some(msg);
                                    }
                                }
                            }
                        }
                        crate::export_studio::ExportAction::RenderPng {
                            width,
                            height,
                            transparent_bg,
                        } => {
                            if let (Some(scene), Some(path)) = (
                                self.gpu_scene.as_ref(),
                                crate::native_dialog::pick_save_png_file(),
                            ) {
                                renderer.camera = self.app.camera.clone();
                                renderer.ssao_enabled = self.app.ssao_enabled;
                                let cell_exp = if self.app.show_unit_cell {
                                    self.gpu_unit_cell.as_ref()
                                } else {
                                    None
                                };
                                let png_dpi = self.app.export_studio.img_dpi.clamp(72, 2400);
                                let dark_export = !transparent_bg
                                    && if self.app.use_custom_bg {
                                        (self.app.custom_bg_rgb[0] as u32
                                            + self.app.custom_bg_rgb[1] as u32
                                            + self.app.custom_bg_rgb[2] as u32)
                                            < 360
                                    } else {
                                        self.app.dark_mode
                                    };
                                match renderer.render_scene_offscreen_rgba8_with_dpi(
                                    ctx,
                                    scene,
                                    self.gpu_bonds.as_ref(),
                                    cell_exp,
                                    self.gpu_volume.as_ref(),
                                    (width, height),
                                    transparent_bg,
                                    Some(png_dpi),
                                    None,
                                ) {
                                    Ok(mut rgba) => {
                                        let ov = crate::publication_overlay::PublicationOverlayConfig::from_qc_studio(
                                            &self.app.qc_studio,
                                            dark_export,
                                        );
                                        if ov.is_active() {
                                            crate::publication_overlay::composite_publication_overlays(
                                                &mut rgba,
                                                width,
                                                height,
                                                &renderer.camera,
                                                &ov,
                                            );
                                        }
                                        match crate::render_job::encode_rgba8_to_path(
                                            &rgba,
                                            width,
                                            height,
                                            png_dpi,
                                            &path,
                                        ) {
                                            Ok(()) => {
                                                let msg = format!(
                                                    "已导出 {png_dpi} DPI PNG ({width}×{height}): {}",
                                                    path.display()
                                                );
                                                self.app.export_studio.last_status = Some(msg.clone());
                                                self.app.status_toast = Some(msg);
                                            }
                                            Err(e) => {
                                                let msg = format!("PNG 编码失败: {e}");
                                                self.app.export_studio.last_status = Some(msg.clone());
                                                self.app.status_toast = Some(msg);
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        let msg = format!("PNG 导出失败: {e}");
                                        self.app.export_studio.last_status = Some(msg.clone());
                                        self.app.status_toast = Some(msg);
                                    }
                                }
                            }
                        }
                        crate::export_studio::ExportAction::RenderTiff {
                            width,
                            height,
                            dpi,
                            transparent_bg,
                        } => {
                            if let (Some(scene), Some(path)) = (
                                self.gpu_scene.as_ref(),
                                crate::native_dialog::pick_save_file_with_ext(
                                    "导出无损出版级 TIFF - MolNova",
                                    "TIFF Image",
                                    "tif",
                                ),
                            ) {
                                renderer.camera = self.app.camera.clone();
                                renderer.ssao_enabled = self.app.ssao_enabled;
                                let cell_exp = if self.app.show_unit_cell {
                                    self.gpu_unit_cell.as_ref()
                                } else {
                                    None
                                };
                                let dark_export = !transparent_bg
                                    && if self.app.use_custom_bg {
                                        (self.app.custom_bg_rgb[0] as u32
                                            + self.app.custom_bg_rgb[1] as u32
                                            + self.app.custom_bg_rgb[2] as u32)
                                            < 360
                                    } else {
                                        self.app.dark_mode
                                    };
                                match renderer.render_scene_offscreen_rgba8_with_dpi(
                                    ctx,
                                    scene,
                                    self.gpu_bonds.as_ref(),
                                    cell_exp,
                                    self.gpu_volume.as_ref(),
                                    (width, height),
                                    transparent_bg,
                                    Some(dpi),
                                    None,
                                ) {
                                    Ok(mut rgba) => {
                                        let ov = crate::publication_overlay::PublicationOverlayConfig::from_qc_studio(
                                            &self.app.qc_studio,
                                            dark_export,
                                        );
                                        if ov.is_active() {
                                            crate::publication_overlay::composite_publication_overlays(
                                                &mut rgba,
                                                width,
                                                height,
                                                &renderer.camera,
                                                &ov,
                                            );
                                        }
                                        match crate::export_studio::encode_rgba8_tiff(
                                            &rgba, width, height, dpi,
                                        ) {
                                            Ok(bytes) => match std::fs::write(&path, bytes) {
                                                Ok(()) => {
                                                    let msg = format!(
                                                        "已导出无损 {dpi} DPI TIFF ({width}×{height}): {}",
                                                        path.display()
                                                    );
                                                    self.app.export_studio.last_status =
                                                        Some(msg.clone());
                                                    self.app.status_toast = Some(msg);
                                                }
                                                Err(e) => {
                                                    let msg = format!("TIFF 写入失败: {e}");
                                                    self.app.export_studio.last_status =
                                                        Some(msg.clone());
                                                    self.app.status_toast = Some(msg);
                                                }
                                            },
                                            Err(e) => {
                                                self.app.export_studio.last_status =
                                                    Some(e.clone());
                                                self.app.status_toast = Some(e);
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        let msg = format!("TIFF 离屏渲染失败: {e}");
                                        self.app.export_studio.last_status = Some(msg.clone());
                                        self.app.status_toast = Some(msg);
                                    }
                                }
                            }
                        }
                        crate::export_studio::ExportAction::RenderPathTracePng {
                            width,
                            height,
                            dpi,
                            spp,
                            bounces,
                            dof_aperture,
                            transparent_bg,
                        } => {
                            if let (Some(mol), Some(path)) = (
                                self.app.active_scene.clone(),
                                crate::native_dialog::pick_save_png_file(),
                            ) {
                                renderer.camera = self.app.camera.clone();
                                renderer.camera.aspect = width as f32 / height as f32;
                                let eff_layers: Vec<crate::layers::VisualLayer> =
                                    if self.app.multi_layer_enabled && !self.app.layers.is_empty() {
                                        self.app.layers.clone()
                                    } else {
                                        let draw_mode = if self.app.licorice_mode {
                                            crate::layers::LayerDrawMode::Licorice
                                        } else {
                                            match self.app.display_mode {
                                                crate::state::DisplayMode::Vdw => {
                                                    crate::layers::LayerDrawMode::Spacefill
                                                }
                                                crate::state::DisplayMode::Wireframe => {
                                                    crate::layers::LayerDrawMode::Wireframe
                                                }
                                                crate::state::DisplayMode::Cartoon => {
                                                    crate::layers::LayerDrawMode::Cartoon
                                                }
                                                crate::state::DisplayMode::BallAndStick => {
                                                    crate::layers::LayerDrawMode::BallStick
                                                }
                                            }
                                        };
                                        vec![crate::layers::VisualLayer {
                                            name: "Active".to_string(),
                                            enabled: true,
                                            selection_expr: "all".to_string(),
                                            draw_mode,
                                            palette: self.app.color_palette,
                                            use_custom_color: false,
                                            custom_rgb: [56, 189, 248],
                                            atom_scale: 0.85,
                                            bond_radius: self.app.bond_radius,
                                            opacity: 1.0,
                                        }]
                                    };
                                let (pt_atoms, mut pt_bonds, _) = crate::layers::compile_layers_cpu(
                                    &mol,
                                    &eff_layers,
                                    &self.app.custom_colors,
                                    Some(&self.app.selection),
                                    &self.app.selection_panel.hidden_atoms,
                                    &self.app.soft_deleted_atoms,
                                    self.app.hide_hydrogens,
                                );
                                if self.app.show_unit_cell
                                    && let Some(ref cell) = mol.cell
                                {
                                    let scene_radius = mol
                                        .bounding_box()
                                        .map(|(lo, hi)| {
                                            let dx = (hi[0] - lo[0]) as f32;
                                            let dy = (hi[1] - lo[1]) as f32;
                                            let dz = (hi[2] - lo[2]) as f32;
                                            0.5 * (dx * dx + dy * dy + dz * dz).sqrt()
                                        })
                                        .unwrap_or(10.0)
                                        .max(1.0);
                                    pt_bonds.extend(
                                        crate::render_job::build_pathtrace_unit_cell_bonds(
                                            cell,
                                            scene_radius,
                                        ),
                                    );
                                }
                                let cpu_vol = crate::window_export::build_overlay_cpu_mesh(
                                    &mut self.app,
                                    Some(&mol),
                                );
                                let glossy_atoms = matches!(
                                    self.app.shading_style,
                                    molnova_render::renderer::ShadingStyle::GlossyMetallic
                                        | molnova_render::renderer::ShadingStyle::StudioPbr
                                );
                                let bg_lin = if self.app.use_custom_bg {
                                    let l = molnova_render::colors::srgb_to_linear_rgb(
                                        self.app.custom_bg_rgb[0],
                                        self.app.custom_bg_rgb[1],
                                        self.app.custom_bg_rgb[2],
                                    );
                                    [l[0], l[1], l[2]]
                                } else {
                                    let c = self.app.backdrop.clear_color_linear();
                                    [c.r as f32, c.g as f32, c.b as f32]
                                };
                                let pt_cfg = molnova_render::pathtracer::PathTraceConfig {
                                    spp: spp.clamp(1, 256),
                                    bounces: bounces.clamp(1, 4),
                                    dof_aperture: dof_aperture.max(0.0),
                                    key_light_azimuth_deg: self.app.key_light_azimuth_deg,
                                    key_light_elevation_deg: self.app.key_light_elevation_deg,
                                    ambient_intensity: (self.app.ambient_ao * 1.65)
                                        .clamp(0.25, 1.15),
                                    direct_intensity: (self.app.specular_strength * 1.15)
                                        .clamp(0.30, 1.40),
                                    specular_strength: if glossy_atoms { 0.80 } else { 0.42 },
                                    glossy_atoms,
                                    transparent_bg,
                                    background_linear_rgb: bg_lin,
                                    ..Default::default()
                                };
                                let pt_scene =
                                    molnova_render::pathtracer::PathTraceScene::from_geometry_with_cartoon(
                                        &pt_atoms,
                                        1.0,
                                        &pt_bonds,
                                        cpu_vol.as_ref(),
                                        renderer.cartoon_mesh.as_ref(),
                                        glossy_atoms,
                                    );
                                let pipeline = self.pathtracer_pipeline.get_or_insert_with(|| {
                                    molnova_render::pathtracer::PathTracerPipeline::new(&ctx.device)
                                });
                                let dark_export = !transparent_bg
                                    && if self.app.use_custom_bg {
                                        (self.app.custom_bg_rgb[0] as u32
                                            + self.app.custom_bg_rgb[1] as u32
                                            + self.app.custom_bg_rgb[2] as u32)
                                            < 360
                                    } else {
                                        self.app.dark_mode
                                    };
                                match pipeline.render_rgba8(
                                    ctx,
                                    &pt_scene,
                                    &renderer.camera,
                                    width,
                                    height,
                                    &pt_cfg,
                                ) {
                                    Ok(mut rgba) => {
                                        let ov = crate::publication_overlay::PublicationOverlayConfig::from_qc_studio(
                                            &self.app.qc_studio,
                                            dark_export,
                                        );
                                        if ov.is_active() {
                                            crate::publication_overlay::composite_publication_overlays(
                                                &mut rgba,
                                                width,
                                                height,
                                                &renderer.camera,
                                                &ov,
                                            );
                                        }
                                        let png_dpi = dpi.clamp(72, 2400);
                                        match crate::render_job::encode_rgba8_to_path(
                                            &rgba,
                                            width,
                                            height,
                                            png_dpi,
                                            &path,
                                        ) {
                                            Ok(()) => {
                                                let msg = format!(
                                                    "已完成 WGSL 光追导出 ({spp} SPP, {png_dpi} DPI, {width}×{height}): {}",
                                                    path.display()
                                                );
                                                self.app.export_studio.last_status =
                                                    Some(msg.clone());
                                                self.app.status_toast = Some(msg);
                                            }
                                            Err(e) => {
                                                let msg = format!("光追 PNG 编码失败: {e}");
                                                self.app.export_studio.last_status =
                                                    Some(msg.clone());
                                                self.app.status_toast = Some(msg);
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        let msg = format!("WGSL 路径追踪失败: {e}");
                                        self.app.export_studio.last_status = Some(msg.clone());
                                        self.app.status_toast = Some(msg);
                                    }
                                }
                            }
                        }
                    }
                }

                // 处理导出高清 PNG 请求（支持 1x/2x/3x 超清、透明底 Alpha=0、晶胞框、ESP/轨道等值面与 SSAO）
                if self.app.pending_export_gif || self.app.pending_export_mp4 {
                    let export_mp4 = self.app.pending_export_mp4;
                    self.app.pending_export_gif = false;
                    self.app.pending_export_mp4 = false;
                    let dialog_res = if export_mp4 {
                        crate::native_dialog::pick_save_file_with_ext(
                            "导出轨迹 MP4 动画 - MolNova",
                            "MP4 Video",
                            "mp4",
                        )
                    } else {
                        crate::native_dialog::pick_save_file_with_ext(
                            "导出轨迹 GIF 动画 - MolNova",
                            "GIF Animation",
                            "gif",
                        )
                    };
                    if let (Some(path), Some(total_frames)) = (
                        dialog_res,
                        self.app.trajectory.as_ref().map(|t| t.frame_count()),
                    )
                        && total_frames > 1
                    {
                        let orig_idx = self.app.timeline_panel.current_frame;
                        let max_frames = 120usize;
                        let step = total_frames.div_ceil(max_frames).max(1);
                        let (out_w, out_h) = if export_mp4 { (960u32, 540u32) } else { (640u32, 360u32) };
                        let mut frames_rgba: Vec<Vec<u8>> = Vec::new();
                        renderer.camera = self.app.camera.clone();
                        renderer.camera.aspect = out_w as f32 / out_h as f32;
                        renderer.ssao_enabled = self.app.ssao_enabled;
                        let cell_exp = if self.app.show_unit_cell {
                            self.gpu_unit_cell.as_ref()
                        } else {
                            None
                        };
                        let mut fi = 0usize;
                        while fi < total_frames {
                            if let Some(traj) = &mut self.app.trajectory
                                && traj.seek(fi).is_err()
                            {
                                fi += step;
                                continue;
                            }
                            self.app.apply_trajectory_frame();
                            if let Some(mol) = &self.app.active_scene {
                                let (pt_atoms, pt_bonds, _) = crate::layers::compile_layers_cpu(
                                    mol,
                                    &[crate::layers::VisualLayer {
                                        name: "Anim".to_string(),
                                        enabled: true,
                                        selection_expr: "all".to_string(),
                                        draw_mode: crate::layers::LayerDrawMode::BallStick,
                                        palette: self.app.color_palette,
                                        use_custom_color: false,
                                        custom_rgb: [56, 189, 248],
                                        atom_scale: 0.9,
                                        bond_radius: self.app.bond_radius,
                                        opacity: 1.0,
                                    }],
                                    &self.app.custom_colors,
                                    Some(&self.app.selection),
                                    &self.app.selection_panel.hidden_atoms,
                                    &self.app.soft_deleted_atoms,
                                    self.app.hide_hydrogens,
                                );
                                if let Ok(frame_scene) =
                                    GpuScene::upload_atoms(&ctx.device, &ctx.queue, &pt_atoms)
                                {
                                    let frame_bonds =
                                        molnova_render::bonds::GpuBondBuffer::from_raw_parts(
                                            &ctx.device,
                                            &pt_bonds,
                                            &[],
                                        );
                                    if let Ok(rgba) = renderer.render_scene_offscreen_rgba8_with_dpi(
                                        ctx,
                                        &frame_scene,
                                        Some(&frame_bonds),
                                        cell_exp,
                                        self.gpu_volume.as_ref(),
                                        (out_w, out_h),
                                        false,
                                        None,
                                        None,
                                    ) {
                                        frames_rgba.push(rgba);
                                    }
                                }
                            }
                            fi += step;
                        }
                        if let Some(traj) = &mut self.app.trajectory {
                            let _ = traj.seek(orig_idx);
                        }
                        self.app.apply_trajectory_frame();
                        self.app.pending_upload = true;

                        let fps = (self.app.timeline_panel.playback_speed * 12.0).clamp(4.0, 30.0);
                        let res = if export_mp4 {
                            crate::video_export::export_mp4_via_ffmpeg(
                                &frames_rgba,
                                out_w,
                                out_h,
                                fps,
                                &path,
                            )
                            .map(|()| format!("已导出 MP4 ({} 帧): {}", frames_rgba.len(), path.display()))
                        } else {
                            crate::video_export::export_gif89a_file(
                                &frames_rgba,
                                out_w as u16,
                                out_h as u16,
                                fps,
                                &path,
                            )
                            .map(|bytes| {
                                format!(
                                    "已导出 GIF ({} 帧, {:.1} KB): {}",
                                    frames_rgba.len(),
                                    bytes as f64 / 1024.0,
                                    path.display()
                                )
                            })
                        };
                        match res {
                            Ok(msg) => self.app.status_toast = Some(msg),
                            Err(e) => self.app.status_toast = Some(format!("动画导出失败: {e}")),
                        }
                    }
                }

                if self.app.pending_native_export_png {
                    self.app.pending_native_export_png = false;
                    if let (Some(scene), Some(path)) = (
                        self.gpu_scene.as_ref(),
                        crate::native_dialog::pick_save_png_file(),
                    ) {
                        renderer.camera = self.app.camera.clone();
                        renderer.ssao_enabled = self.app.ssao_enabled;
                        let scale = self.app.export_png_scale.clamp(1, 3);
                        let (vw, vh) = renderer.viewport_size;
                        let out_w = (vw.max(640) * scale).min(3840);
                        let out_h = (vh.max(360) * scale).min(2160);
                        let cell_exp = if self.app.show_unit_cell {
                            self.gpu_unit_cell.as_ref()
                        } else {
                            None
                        };
                        match renderer.render_scene_offscreen_complete(
                            ctx,
                            scene,
                            self.gpu_bonds.as_ref(),
                            cell_exp,
                            self.gpu_volume.as_ref(),
                            (out_w, out_h),
                            self.app.export_transparent_bg,
                            Some(&path),
                        ) {
                            Ok(_) => {
                                self.app.status_toast = Some(format!(
                                    "已导出高清出版图 ({out_w}x{out_h}{}): {}",
                                    if self.app.export_transparent_bg { ", 透明底" } else { "" },
                                    path.display()
                                ));
                            }
                            Err(e) => {
                                self.app.status_toast = Some(format!("Export failed: {e}"));
                            }
                        }
                    }
                }

                // 同步相机与实时 SSAO 环境光遮蔽开关
                                // Explorer / Game Mode per-frame dt step, gamepad poll, safety gates & GPU uniform sync
                let now_tick = std::time::Instant::now();
                let dt_raw = now_tick.duration_since(self.last_explorer_tick).as_secs_f32();
                self.last_explorer_tick = now_tick;
                self.input_router.explorer_active = self.app.explorer.enabled;
                if self.app.explorer.enabled {
                    // Ensure camera mode & fog stay synced even when toggled via bottom-bar button.
                    if self.app.explorer.saved_fog_density.is_none() {
                        self.app.explorer.saved_fog_density = Some(self.app.fog_density);
                        self.app.fog_density = self
                            .app
                            .fog_density
                            .max(crate::explorer::EXPLORER_COMFORT_FOG_DENSITY);
                    }
                    if self.app.explorer.lock_mouse_toggle_requested {
                        self.app.explorer.lock_mouse_toggle_requested = false;
                        self.app.explorer.mouse_locked = !self.app.explorer.mouse_locked;
                        if self.app.explorer.mouse_locked {
                            let ok = window
                                .set_cursor_grab(winit::window::CursorGrabMode::Locked)
                                .or_else(|_| {
                                    window.set_cursor_grab(winit::window::CursorGrabMode::Confined)
                                })
                                .is_ok();
                            self.app.explorer.last_cursor_grab_ok = ok;
                            window.set_cursor_visible(!ok);
                        } else {
                            let _ = window.set_cursor_grab(winit::window::CursorGrabMode::None);
                            window.set_cursor_visible(true);
                        }
                    }
                    let egui_kb = self.egui_ctx.egui_wants_keyboard_input();
                    self.app.explorer.apply_safety_gates(
                        false,
                        self.explorer_alt_held,
                        self.explorer_window_focused,
                        egui_kb,
                    );
                    if !self.app.explorer.mouse_locked {
                        let _ = window.set_cursor_grab(winit::window::CursorGrabMode::None);
                        window.set_cursor_visible(true);
                    }
                    self.app.explorer.sprint = self.input_router.shift_pressed;
                    let mut move_axes = self.input_router.state.freefly_axes();
                    let raw_locked_delta = std::mem::take(&mut self.pending_mouse_delta);
                    let drag_delta = std::mem::take(&mut self.input_router.pending_freefly_look);
                    let mut look_delta = (
                        if self.app.explorer.mouse_locked { raw_locked_delta.0 } else { 0.0 } + drag_delta.0,
                        if self.app.explorer.mouse_locked { raw_locked_delta.1 } else { 0.0 } + drag_delta.1,
                    );
                    let dolly = std::mem::take(&mut self.input_router.pending_freefly_dolly);
                    if dolly.abs() > 1e-4 {
                        self.app.explorer.fly_to = None;
                        let mut fwd = self.app.camera.target - self.app.camera.eye;
                        if fwd.norm_squared() > 1e-8 {
                            fwd.normalize_mut();
                            let d = fwd * dolly;
                            self.app.camera.eye += d;
                            self.app.camera.target += d;
                        }
                        window.request_redraw();
                    }
                    if self.app.explorer.fly_to_hotspot_requested {
                        self.app.explorer.fly_to_hotspot_requested = false;
                        if let Some(mol) = &self.app.active_scene
                            && !mol.atoms.is_empty()
                        {
                            let n = mol.atoms.len();
                            let core_mask = crate::explorer::compute_heuristic_conjugated_core_mask(mol);
                            let mut picked_idx: Option<usize> = None;
                            let start = (self.app.explorer.hotspot_cursor * 137) % n;
                            for off in 0..n.min(4000) {
                                let idx = (start + off) % n;
                                if core_mask.get(idx).copied().unwrap_or(false) {
                                    picked_idx = Some(idx);
                                    break;
                                }
                            }
                            let idx = picked_idx.unwrap_or(start);
                            self.app.explorer.hotspot_cursor = self.app.explorer.hotspot_cursor.wrapping_add(1);
                            let p = [
                                mol.atoms.positions[idx * 3] as f32,
                                mol.atoms.positions[idx * 3 + 1] as f32,
                                mol.atoms.positions[idx * 3 + 2] as f32,
                            ];
                            let res = mol.atoms.residue_indices.get(idx).and_then(|ri| mol.residues.get(*ri)).map(|r| r.res_name.clone()).unwrap_or_else(|| format!("#{idx}"));
                            self.app.explorer.start_fly_to(&self.app.camera, p, 9.0, res, 0.9);
                        }
                    }
                    if let Some(idx) = self.app.explorer.fly_to_discovery_requested.take()
                        && let Some(entry) = self.app.explorer.discovery_log.get(idx).cloned()
                    {
                        self.app.explorer.start_fly_to(
                            &self.app.camera,
                            entry.pos,
                            9.0,
                            entry.residue_name,
                            0.9,
                        );
                    }
                    if move_axes != (0.0, 0.0, 0.0) || look_delta != (0.0, 0.0) {
                        self.app.explorer.fly_to = None;
                    }
                    if self.app.explorer.step_fly_to(dt_raw, &mut self.app.camera) {
                        window.request_redraw();
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        let gp = self.gamepad.poll();
                        if gp.connected_count > 0 {
                            move_axes.0 = (move_axes.0 + gp.move_axes.0).clamp(-1.0, 1.0);
                            move_axes.1 = (move_axes.1 + gp.move_axes.1).clamp(-1.0, 1.0);
                            move_axes.2 = (move_axes.2 + gp.move_axes.2).clamp(-1.0, 1.0);
                            look_delta.0 += gp.look_axes.0 * 14.0;
                            look_delta.1 += gp.look_axes.1 * 14.0;
                            self.app.explorer.sprint = self.app.explorer.sprint || gp.sprint;
                            if gp.sonar_pulse {
                                let eye = [
                                    self.app.camera.eye.x,
                                    self.app.camera.eye.y,
                                    self.app.camera.eye.z,
                                ];
                                self.app.explorer.trigger_sonar(eye);
                            }
                            if gp.reset_or_unlock {
                                self.app.explorer.force_unlock();
                            }
                            if gp.rt_trigger > 0.05 || gp.lt_trigger > 0.05 {
                                let delta_r = (gp.rt_trigger - gp.lt_trigger) * 12.0 * dt_raw.clamp(0.001, 0.05);
                                self.app.explorer.bubble_radius_ang =
                                    (self.app.explorer.bubble_radius_ang + delta_r).clamp(0.0, 18.0);
                            }
                        }
                    }
                    let cell_opt = self
                        .app
                        .active_scene
                        .as_ref()
                        .and_then(|m| m.cell.as_ref());
                    // Always keep Octree cache warm while Explorer Mode is active so crosshair
                    // ray-pick and `G` Rider Cam work in default `Ghost` mode as well.
                    if let Some(mol) = &self.app.active_scene {
                        let atom_len = mol.atoms.len();
                        if self
                            .explorer_octree_cache
                            .as_ref()
                            .is_none_or(|(n, _)| *n != atom_len)
                        {
                            let tree = molnova_core::spatial::Octree::build(mol, 32, 8);
                            self.explorer_octree_cache = Some((atom_len, tree));
                        }
                        if self.app.explorer.pbc_wrap_walk
                            && let Some(cell) = &mol.cell
                        {
                            let ghosts = crate::explorer::collect_pbc_ghost_band(mol, cell, 6.0);
                            self.app.explorer.pbc_ghost_count = ghosts.len();
                        } else {
                            self.app.explorer.pbc_ghost_count = 0;
                        }
                    }
                    let collider_opt = if self.app.explorer.collision_mode
                        == crate::explorer::CollisionMode::PoreCollider
                    {
                        self.app.active_scene.as_ref().and_then(|mol| {
                            self.explorer_octree_cache
                                .as_ref()
                                .map(|(_, tree)| (tree, mol.as_ref()))
                        })
                    } else {
                        None
                    };
                    self.app.explorer.step_movement(
                        dt_raw,
                        move_axes,
                        look_delta,
                        &mut self.app.camera,
                        cell_opt,
                        collider_opt,
                    );
                    if self.app.explorer.sonar_active
                        || move_axes != (0.0, 0.0, 0.0)
                        || self.app.explorer.velocity.iter().any(|v| v.abs() > 1e-3)
                    {
                        window.request_redraw();
                    }
                }
                let exp_uniforms = self.app.explorer.to_uniforms(&self.app.camera);
                renderer.set_explorer_uniforms(&ctx.queue, exp_uniforms);
                if self.app.explorer.enabled
                    && let Some(mol) = &self.app.active_scene
                {
                    let origin = [
                        self.app.camera.eye.x as f64,
                        self.app.camera.eye.y as f64,
                        self.app.camera.eye.z as f64,
                    ];
                    let fwd = (self.app.camera.target - self.app.camera.eye).normalize();
                    let dir = [fwd.x as f64, fwd.y as f64, fwd.z as f64];
                    if let Some((_, ref tree)) = self.explorer_octree_cache {
                        let hit = tree.ray_pick_closest(
                            origin,
                            dir,
                            80.0,
                            2.2,
                            &mol.atoms.positions,
                            None,
                        );
                        let card_opt = hit.map(|(atom_id, _)| {
                            crate::explorer::compute_micro_env_card(
                                mol,
                                atom_id,
                                self.app.osc_panel.state.last_labels.as_ref(),
                                self.app.osc_panel.state.last_pi_stacking.as_ref(),
                                self.prev_traj_positions.as_deref(),
                                mol.cell.as_ref(),
                            )
                        });
                        if let Some(ref c) = card_opt {
                            let ai = c.atom_id as usize;
                            let pos = if ai * 3 + 2 < mol.atoms.positions.len() {
                                [
                                    mol.atoms.positions[ai * 3] as f32,
                                    mol.atoms.positions[ai * 3 + 1] as f32,
                                    mol.atoms.positions[ai * 3 + 2] as f32,
                                ]
                            } else {
                                [0.0, 0.0, 0.0]
                            };
                            self.app.explorer.record_discovery(c, pos);
                        }
                        self.app.explorer.micro_env = card_opt;
                    }
                    if let Some(target_atom) = self.app.explorer.rider.target_atom {
                        let ti = target_atom as usize;
                        if ti * 3 + 2 < mol.atoms.positions.len() {
                            let c = [
                                mol.atoms.positions[ti * 3] as f32,
                                mol.atoms.positions[ti * 3 + 1] as f32,
                                mol.atoms.positions[ti * 3 + 2] as f32,
                            ];
                            let d = self.app.explorer.rider.update(c, mol.cell.as_ref());
                            let dv = nalgebra::Vector3::new(d[0], d[1], d[2]);
                            self.app.camera.eye += dv;
                            self.app.camera.target += dv;
                        }
                    }
                }
                let preset_mode = self.app.explorer.visual_preset.gpu_preset_mode();
                let has_real_osc = self.app.osc_panel.state.last_labels.is_some();
                if (preset_mode != self.last_applied_preset_mode || has_real_osc != self.last_osc_mask_is_real)
                    && let Some(scene) = &self.gpu_scene
                    && let Some(mol) = &self.app.active_scene
                {
                    if self.explorer_fast_path.as_ref().is_none_or(|m| m.logical_atom_count != mol.atoms.len())
                        || has_real_osc != self.last_osc_mask_is_real
                    {
                        let core_mask = crate::explorer::compute_heuristic_conjugated_core_mask(mol);
                        let (feat_masks, used_real) =
                            crate::explorer::build_osc_or_heuristic_feature_bitmask(
                                mol,
                                &core_mask,
                                self.app.osc_panel.state.last_labels.as_ref(),
                                self.app.osc_panel.state.last_pi_stacking.as_ref(),
                            );
                        self.app.explorer.using_real_osc_mask = used_real;
                        self.last_osc_mask_is_real = used_real;
                        let mut base_atoms = Vec::with_capacity(mol.atoms.len());
                        for i in 0..mol.atoms.len() {
                            if let Ok(a) = molnova_render::gpu_types::GpuAtom::from_molecule_atom_scaled(
                                mol,
                                i,
                                renderer.config.sphere_quality,
                            ) {
                                base_atoms.push(a);
                            }
                        }
                        let (base_bonds, bond_pairs) =
                            crate::explorer::build_fast_path_bonds(mol, 0.14);
                        self.explorer_fast_path = Some(
                            molnova_render::fast_path::DynamicFrameUploadMap::new(
                                mol.atoms.len(),
                                base_atoms,
                                base_bonds,
                                bond_pairs,
                                feat_masks,
                            ),
                        );
                    }
                    if let Some(fp) = &mut self.explorer_fast_path {
                        fp.apply_preset_in_place(preset_mode, self.app.explorer.xray_ghost_alpha);
                        fp.upload_in_place(&ctx.queue, scene, self.gpu_bonds.as_ref());
                        self.last_applied_preset_mode = preset_mode;
                    }
                }
                renderer.camera = self.app.camera.clone();
                renderer.ssao_enabled = self.app.ssao_enabled;

    }
}

/// 离屏渲染分子场景与 egui UI 复合帧（供无头测试与自动化证据采集）
#[allow(clippy::too_many_arguments)]
pub fn render_composite_offscreen(
    ctx: &RenderContext,
    renderer: &mut SceneRenderer,
    egui_ctx: &egui::Context,
    egui_renderer: &mut egui_wgpu::Renderer,
    app: &mut MolNovaApp,
    scene: Option<&GpuScene>,
    size: (u32, u32),
    pixels_per_point: f32,
    save_png: Option<&Path>,
) -> Result<wgpu::Texture, RenderError> {
    let (width, height) = size;
    let w = width.max(1);
    let h = height.max(1);

    if renderer.depth.width != w || renderer.depth.height != h {
        renderer.depth = DepthTarget::new(&ctx.device, w, h);
        renderer.viewport_size = (w, h);
    }
    renderer.camera.aspect = w as f32 / h as f32;
    renderer.sync_camera_uniforms(&ctx.queue);

    let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Composite Offscreen Color"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let mut encoder = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Composite Offscreen Encoder"),
        });

    // 1. 分子 3D Pass
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Offscreen 3D Scene Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(renderer.config.clear_color),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &renderer.depth.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        if let Some(sc) = scene {
            renderer.draw_atoms(&mut pass, sc);
        }
    }

    // 2. egui UI Pass（使用 LoadOp::Load 叠加在 3D 场景之上）
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(w as f32 / pixels_per_point, h as f32 / pixels_per_point),
        )),
        ..Default::default()
    };

    let mut full_output = egui_ctx.run_ui(raw_input, |ui| {
        app.render_ui(ui);
    });

    let paint_jobs = egui_ctx.tessellate(full_output.shapes, pixels_per_point);

    for (id, deltas) in &full_output.textures_delta.set {
        for delta in deltas {
            egui_renderer.update_texture(&ctx.device, &ctx.queue, *id, delta);
        }
    }

    let screen_descriptor = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [w, h],
        pixels_per_point,
    };

    egui_renderer.update_buffers(
        &ctx.device,
        &ctx.queue,
        &mut encoder,
        &paint_jobs,
        &screen_descriptor,
    );

    {
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Offscreen egui Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let mut static_pass = pass.forget_lifetime();
        egui_renderer.render(&mut static_pass, &paint_jobs, &screen_descriptor);
    }

    for id in &full_output.textures_delta.free {
        egui_renderer.free_texture(id);
    }
    full_output.textures_delta.clear();

    ctx.queue.submit(Some(encoder.finish()));
    renderer.frames_rendered += 1;

    if let Some(path) = save_png {
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &color_tex, w, h, path)?;
    }

    Ok(color_tex)
}


/// Merge QC isosurfaces with optional crystallographic coordination polyhedra and Miller planes
/// so both the live WBOIT raster viewport and offline path-tracer export display identical geometry.
pub(crate) fn build_overlay_cpu_mesh(
    app: &mut crate::state::AppState,
    mol_override: Option<&molnova_core::molecule::Molecule>,
) -> Option<molnova_render::volume::CpuVolumeMesh> {
    let mut extra_meshes: Vec<molnova_render::volume::CpuVolumeMesh> = Vec::new();
    if let Some(vm) = app.qc_studio.build_merged_cpu_mesh() {
        extra_meshes.push(vm);
    }
    let mol_ref = mol_override.or(app.active_scene.as_deref());
    if let Some(mol) = mol_ref {
        if app.show_crystal_polyhedra && mol.cell.is_some() {
            let poly = molnova_render::crystal::build_coordination_polyhedra(
                mol,
                &molnova_render::crystal::PolyhedronConfig::default(),
            );
            if !poly.indices.is_empty() {
                extra_meshes.push(poly);
            }
        }
        if app.show_miller_plane
            && let Some(ref cell) = mol.cell
            && let Some(plane) = molnova_render::crystal::build_miller_plane_mesh(
                cell,
                app.miller_hkl[0],
                app.miller_hkl[1],
                app.miller_hkl[2],
                app.miller_offset as f64,
                [0.98, 0.72, 0.18, 0.45],
            )
        {
            extra_meshes.push(plane);
        }
    }
    molnova_render::volume::CpuVolumeMesh::merge(&extra_meshes)
}
#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::ElementIndex;
    use molnova_core::molecule::{Molecule, UnitCell};

    fn make_boundary_octahedron() -> Molecule {
        let mut mol = Molecule::new();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "PBC");
        mol.cell = Some(
            UnitCell::from_pdb_cryst1(10.0, 10.0, 10.0, 90.0, 90.0, 90.0).expect("cubic cell"),
        );
        let push = |m: &mut Molecule, z: u8, name: &str, p: [f64; 3]| {
            let nm = m.atom_names.intern(name);
            m.atoms.positions.extend_from_slice(&p);
            m.atoms.elements.push(ElementIndex(z));
            m.atoms.name_indices.push(nm);
            m.atoms.residue_indices.push(rs);
            m.atoms.chain_indices.push(ch);
        };
        push(&mut mol, 26, "FE", [0.1, 0.1, 0.1]);
        for (idx, p) in [
            [2.1, 0.1, 0.1],
            [8.1, 0.1, 0.1],
            [0.1, 2.1, 0.1],
            [0.1, 8.1, 0.1],
            [0.1, 0.1, 2.1],
            [0.1, 0.1, 8.1],
        ]
        .iter()
        .enumerate()
        {
            push(&mut mol, 8, &format!("O{idx}"), *p);
        }
        mol
    }

    #[test]
    fn build_overlay_cpu_mesh_returns_none_when_disabled_or_missing_cell() {
        let mut app = crate::state::AppState::new();
        let mol = make_boundary_octahedron();
        assert!(build_overlay_cpu_mesh(&mut app, Some(&mol)).is_none());

        let mut no_cell = Molecule::new();
        no_cell.cell = None;
        app.show_crystal_polyhedra = true;
        app.show_miller_plane = true;
        assert!(build_overlay_cpu_mesh(&mut app, Some(&no_cell)).is_none());
    }

    #[test]
    fn build_overlay_cpu_mesh_merges_polyhedra_and_miller_plane_via_override() {
        let mut app = crate::state::AppState::new();
        assert!(app.active_scene.is_none());
        let mol = make_boundary_octahedron();

        app.show_miller_plane = true;
        app.miller_hkl = [1, 0, 0];
        app.miller_offset = 0.5;
        let plane_only = build_overlay_cpu_mesh(&mut app, Some(&mol))
            .expect("miller plane overlay must be emitted");
        assert!(!plane_only.indices.is_empty());

        app.show_crystal_polyhedra = true;
        let merged = build_overlay_cpu_mesh(&mut app, Some(&mol))
            .expect("merged polyhedra + miller plane overlay must be emitted");
        assert!(
            merged.indices.len() > plane_only.indices.len(),
            "merged mesh must include polyhedron faces alongside miller plane"
        );
        assert!(
            merged.vertices.len() > plane_only.vertices.len(),
            "merged mesh must include polyhedron vertices alongside miller plane"
        );
        let n_verts = merged.vertices.len() as u32;
        assert!(merged.indices.iter().all(|&i| i < n_verts));
    }
}
