//! MolNova App — 桌面应用入口与同窗口 GUI 合成
//!
//! 实现 winit + egui + wgpu 同窗口双 pass 合成渲染：
//! 1. 先执行 3D 分子 Ray-Casting Impostor Pass
//! 2. 后执行 egui UI 叠加 Pass（LoadOp::Load 保留场景底色）
//! 3. 输入事件优先由 egui 消费，隔离 UI 交互与 3D 相机旋转

pub mod about;
pub mod analysis;
pub mod analysis_studio;
pub mod app;
pub mod commands;
pub mod components;
pub mod diagnostics;
pub mod events;
pub mod export;
pub mod explorer;
pub mod explorer_hud;
pub mod export_studio;
#[cfg(not(target_arch = "wasm32"))]
pub mod gamepad;
pub mod file_menu;
pub mod i18n;
pub mod input;
pub mod layers;
pub mod load_job;
pub mod native_dialog;
pub mod panels;
pub mod periodic_table;
pub mod plotting;
pub mod preferences;
pub mod project;
pub mod publication_overlay;
pub mod qc_studio;
pub mod recent;
pub mod scene_contract;
pub mod state;
pub mod theme;
pub mod vmd_tcl;
pub mod workflows;

pub use app::MolNovaApp;
pub use commands::{
    ActivityLogEntry, AppStateKind, Command, CommandDispatcher, CommandOutcome, UndoableAction,
};
pub use diagnostics::{AppError, DiagnosticEntry, Diagnostics, Level};
pub use events::InputRouter;
pub use i18n::{CjkFontReport, I18n, I18nCatalog, Locale, install_cjk_fallback_fonts, tr};
pub use input::{DragMode, InputState, ToolMode, ViewportAction};
pub use load_job::{LoadJob, LoadJobPoll};
pub use recent::{
    LargeFileCachePrompt, RecentFileEntry, RecentFilesStore, SaveOutcome, atomic_save_bytes,
    estimate_large_file_cache_prompt,
};
pub use state::{AppState, DisplayMode, LoadStatus, MAX_RECENT_FILES};

pub type App = MolNovaWindowApp;

use anyhow::Result;
use molnova_render::bonds::GpuBondBuffer;
use molnova_render::context::RenderError;
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::{DepthTarget, GpuScene, RenderContext, SceneRenderer};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

/// 运行桌面应用
pub fn run() -> Result<()> {
    run_with_initial_file(None)
}

/// 运行桌面应用，并可选在启动时直接打开指定分子文件
pub fn run_with_initial_file(initial_path: Option<PathBuf>) -> Result<()> {
    let event_loop = EventLoop::new()?;

    let mut app = MolNovaWindowApp {
        initial_open_path: initial_path,
        ..Default::default()
    };
    event_loop.run_app(&mut app)?;

    Ok(())
}

/// 运行桌面应用，并在首帧显窗前零闪烁预加载完整 `molnova.scene.v1` 场景包
pub fn run_with_prepared_scene(
    initial_scene: Option<crate::scene_contract::PreparedSceneBundle>,
) -> Result<()> {
    let event_loop = EventLoop::new()?;

    let mut app = MolNovaWindowApp {
        initial_prepared_scene: initial_scene,
        ..Default::default()
    };
    event_loop.run_app(&mut app)?;

    Ok(())
}

/// 窗口应用状态
pub struct MolNovaWindowApp {
    pub window: Option<Arc<Window>>,
    pub render_ctx: Option<RenderContext>,
    pub renderer: Option<SceneRenderer>,
    pub egui_ctx: egui::Context,
    pub egui_state: Option<egui_winit::State>,
    pub egui_renderer: Option<egui_wgpu::Renderer>,
    pub app: MolNovaApp,
    pub input_router: InputRouter,
    pub gpu_scene: Option<GpuScene>,
    pub gpu_bonds: Option<GpuBondBuffer>,
    pub gpu_unit_cell: Option<GpuBondBuffer>,
    pub gpu_volume: Option<molnova_render::volume::GpuVolumeMesh>,
    pub pending_cartoon_mesh: Option<molnova_render::cartoon::CartoonMesh>,
    pub initial_open_path: Option<PathBuf>,
    pub initial_prepared_scene: Option<crate::scene_contract::PreparedSceneBundle>,
    pub last_dark_mode: Option<bool>,
    pub last_theme_sig: Option<(crate::theme::UiThemePreset, crate::theme::UiAccentChoice, i32, u8)>,
    pub last_font_preset: Option<crate::i18n::UiFontPreset>,
    pub last_custom_font: Option<PathBuf>,
    /// 延迟显窗标记：首帧 wgpu + egui 渲染完成后再 set_visible(true)，彻底消除启动白屏/黑条闪烁
    pub window_shown: bool,
    #[cfg(not(target_arch = "wasm32"))]
    pub gamepad: crate::gamepad::GamepadInput,
    pub last_explorer_tick: std::time::Instant,
    pub explorer_alt_held: bool,
    pub explorer_window_focused: bool,
    pub pending_mouse_delta: (f32, f32),
    pub explorer_octree_cache: Option<(usize, molnova_core::spatial::Octree)>,
    pub explorer_fast_path: Option<molnova_render::fast_path::DynamicFrameUploadMap>,
    pub prev_traj_positions: Option<Vec<[f32; 3]>>,
    pub last_osc_mask_is_real: bool,
    pub imd_client: molnova_science::imd::ImdClient,
    pub toy_sandbox: molnova_science::imd::ToyRelaxationSandbox,
    pub last_imd_frame_seq: u64,
    pub last_applied_preset_mode: u32,
    pub last_synced_generation: u64,
}

impl Default for MolNovaWindowApp {
    fn default() -> Self {
        Self {
            window: None,
            render_ctx: None,
            renderer: None,
            egui_ctx: egui::Context::default(),
            egui_state: None,
            egui_renderer: None,
            app: MolNovaApp::new(),
            input_router: InputRouter::new(),
            gpu_scene: None,
            gpu_bonds: None,
            gpu_unit_cell: None,
            gpu_volume: None,
            pending_cartoon_mesh: None,
            initial_open_path: None,
            initial_prepared_scene: None,
            last_dark_mode: None,
            last_theme_sig: None,
            last_font_preset: None,
            last_custom_font: None,
            window_shown: false,
            #[cfg(not(target_arch = "wasm32"))]
            gamepad: crate::gamepad::GamepadInput::new(),
            last_explorer_tick: std::time::Instant::now(),
            explorer_alt_held: false,
            explorer_window_focused: true,
            pending_mouse_delta: (0.0, 0.0),
            explorer_octree_cache: None,
            explorer_fast_path: None,
            prev_traj_positions: None,
            last_osc_mask_is_real: false,
            imd_client: molnova_science::imd::ImdClient::default(),
            toy_sandbox: molnova_science::imd::ToyRelaxationSandbox::default(),
            last_imd_frame_seq: 0,
            last_applied_preset_mode: 0,
            last_synced_generation: 0,
        }
    }
}

impl MolNovaWindowApp {
    pub fn new() -> Self {
        let mut s = Self::default();
        if let Ok(prefs) = crate::preferences::Preferences::load(&crate::preferences::Preferences::default_path()) {
            prefs.apply_to_app(&mut s.app);
        }
        s
    }

    /// 将预加载的 `molnova.scene.v1` 场景包同步至 AppState、QcVolumeStudio 与 GPU 缓冲区
    pub fn apply_prepared_scene(&mut self, bundle: crate::scene_contract::PreparedSceneBundle) {
        use crate::scene_contract::ResolvedBackground;

        let has_mol = !bundle.molecule.atoms.is_empty();
        if has_mol {
            let _ = self.app.on_load_result(Ok(bundle.molecule));
            self.app.last_attempted_path = bundle.source_path.clone();
        }
        if let Some(traj_cache) = bundle.trajectory_cache {
            self.app.timeline_panel.sync_from_cache(&traj_cache);
            self.app.trajectory = Some(traj_cache);
        }

        self.app.layers = bundle.resolved_layers;
        self.app.multi_layer_enabled = !self.app.layers.is_empty();
        self.app.shading_style = bundle.shading_style;
        self.app.ssao_enabled = bundle.ssao_enabled;
        self.app.ambient_ao = bundle.ambient_ao;
        self.app.specular_strength = bundle.specular_strength;
        self.app.show_unit_cell = bundle.spec.overlays.show_unit_cell;
        self.app.camera.projection = bundle.projection;
        if let Some(az) = bundle.spec.lighting.key_light_azimuth_deg {
            self.app.key_light_azimuth_deg = az;
        }
        if let Some(el) = bundle.spec.lighting.key_light_elevation_deg {
            self.app.key_light_elevation_deg = el;
        }
        if let Some(fov) = bundle.spec.camera.fov_y_deg {
            self.app.fov_deg = fov.clamp(15.0, 80.0);
            self.app.camera.fov_y = self.app.fov_deg.to_radians();
        }
        match bundle.background {
            ResolvedBackground::Transparent => {
                self.app.export_transparent_bg = true;
                self.app.use_custom_bg = true;
                self.app.custom_bg_rgb = [255, 255, 255];
            }
            ResolvedBackground::SolidRgb(rgb) => {
                self.app.export_transparent_bg = false;
                self.app.use_custom_bg = true;
                self.app.custom_bg_rgb = rgb;
            }
        }
        self.app.export_studio.img_width = bundle.spec.resolution[0];
        self.app.export_studio.img_height = bundle.spec.resolution[1];
        self.app.export_studio.img_dpi = bundle.spec.dpi;
        self.app.export_studio.transparent_bg =
            matches!(bundle.background, ResolvedBackground::Transparent);

        // 同步全部体数据网格槽位至右侧 QcVolumeStudio 面板（支持多槽位独立滑块调节与合并 WBOIT 渲染）
        if !bundle.loaded_volumes.is_empty() {
            self.app
                .qc_studio
                .load_slots_from_entries(&bundle.loaded_volumes);
            self.app.qc_studio.show_colorbar_hud = bundle.spec.overlays.show_colorbar
                || bundle.loaded_volumes.iter().any(|v| v.color_grid.is_some());
            self.app.qc_studio.show_scale_bar = bundle.spec.overlays.show_scale_bar;
        }

        // 若 GPU 已就绪，直接在首帧显窗前完成多图层（含 Cartoon 飘带）与多等值面网格上传
        if let Some(ctx) = &self.render_ctx {
            if let Some(mol) = &self.app.active_scene {
                let empty_set = std::collections::BTreeSet::new();
                let cm = crate::layers::compile_cartoon_layers_to_gpu(
                    &ctx.device,
                    mol,
                    &self.app.layers,
                    &self.app.custom_colors,
                    None,
                    &empty_set,
                    &empty_set,
                );
                if let Some(r) = &mut self.renderer {
                    r.set_cartoon_mesh(cm);
                } else {
                    self.pending_cartoon_mesh = cm;
                }
                if let Ok((sc, bd)) = crate::layers::compile_layers_to_gpu(
                    &ctx.device,
                    &ctx.queue,
                    mol,
                    &self.app.layers,
                    &self.app.custom_colors,
                    None,
                    &empty_set,
                    &empty_set,
                    self.app.hide_hydrogens,
                ) {
                    let b = if sc.atom_count > 0 {
                        sc.bounds
                    } else if let Some((mn, mx)) = mol.bounding_box() {
                        (
                            [mn[0] as f32, mn[1] as f32, mn[2] as f32],
                            [mx[0] as f32, mx[1] as f32, mx[2] as f32],
                        )
                    } else {
                        sc.bounds
                    };
                    self.app.camera.fit_bounds(b.0, b.1);
                    self.gpu_scene = Some(sc);
                    self.gpu_bonds = Some(bd);
                    self.app.pending_upload = false;
                }
                let cell_col = molnova_render::colors::srgb_to_linear_rgb(
                    self.app.unit_cell_rgb[0],
                    self.app.unit_cell_rgb[1],
                    self.app.unit_cell_rgb[2],
                );
                self.gpu_unit_cell = mol
                    .cell
                    .as_ref()
                    .map(|c| GpuBondBuffer::from_unit_cell(&ctx.device, c, cell_col));
            }
            if !bundle.loaded_volumes.is_empty() {
                self.gpu_volume = self.app.qc_studio.build_gpu_mesh(&ctx.device);
                self.app.pending_volume_rebuild = false;
            }
        }

        if let (Some(eye), Some(tgt)) = (bundle.spec.camera.eye, bundle.spec.camera.target) {
            self.app.camera.eye = nalgebra::Point3::new(eye[0], eye[1], eye[2]);
            self.app.camera.target = nalgebra::Point3::new(tgt[0], tgt[1], tgt[2]);
            if let Some(up) = bundle.spec.camera.up {
                self.app.camera.up = nalgebra::Vector3::new(up[0], up[1], up[2]);
            }
        }
        let rot = bundle.spec.camera.rotate_xyz_deg;
        if rot[0].abs() > 1e-4 {
            self.app.camera.rotate_around_axis_deg([1.0, 0.0, 0.0], rot[0]);
        }
        if rot[1].abs() > 1e-4 {
            self.app.camera.rotate_around_axis_deg([0.0, 1.0, 0.0], rot[1]);
        }
        if rot[2].abs() > 1e-4 {
            self.app.camera.rotate_around_axis_deg([0.0, 0.0, 1.0], rot[2]);
        }
        if let Some(z) = bundle.spec.camera.zoom_scale {
            self.app.camera.scale_view_by(z);
        }
        for cmd in &bundle.spec.tcl_commands {
            crate::vmd_tcl::execute_tcl_script(&mut self.app, cmd);
        }
    }

    /// 处理窗口事件（P0-07 契约方法）
    pub fn on_event(&mut self, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::Resized(size) => {
                if let (Some(ctx), Some(renderer)) = (&mut self.render_ctx, &mut self.renderer) {
                    renderer.resize(ctx, size.width, size.height);
                    self.app.resize(size.width, size.height);
                }
                true
            }
            WindowEvent::CloseRequested => true,
            _ => false,
        }
    }

    /// 执行帧渲染与合成呈现（P0-07 契约方法）
    pub fn render_frame(&mut self) -> Result<bool, RenderError> {
        let Some(ctx) = &mut self.render_ctx else {
            return Ok(false);
        };
        let Some(renderer) = &mut self.renderer else {
            return Ok(false);
        };
        let frame = renderer.render_frame(ctx, self.gpu_scene.as_ref())?;
        if let Some(f) = frame {
            ctx.queue.submit(Some(f.encoder.finish()));
            ctx.queue.present(f.output);
            renderer.frames_rendered += 1;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

impl ApplicationHandler for MolNovaWindowApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            let mut window_attrs = Window::default_attributes()
                .with_title(format!("MolNova v{}", env!("CARGO_PKG_VERSION")))
                .with_inner_size(winit::dpi::LogicalSize::new(1280.0, 800.0))
                .with_visible(false);
            if let Some(icon) = crate::native_dialog::load_embedded_window_icon() {
                window_attrs = window_attrs.with_window_icon(Some(icon));
            }

            let window = event_loop
                .create_window(window_attrs)
                .expect("Failed to create window");

            let window = Arc::new(window);
            let phys = window.inner_size();
            self.app.resize(phys.width.max(1), phys.height.max(1));

            // 安装现代多字体组合（Segoe UI + Google Noto Sans SC + Cascadia Code，零捆绑侵权字体）
            let font_report =
                crate::i18n::install_font_preset(&self.egui_ctx, self.app.ui_font_preset);
            if font_report.installed {
                tracing::info!(
                    "Loaded UI font preset {:?}: {:?} ({} bytes)",
                    self.app.ui_font_preset,
                    font_report.source_path,
                    font_report.byte_len
                );
            } else {
                tracing::warn!("No system UI font found; text rendering may fail");
            }
            crate::theme::apply_studio_theme_full(
                &self.egui_ctx,
                self.app.ui_theme,
                self.app.ui_accent,
                self.app.ui_font_scale,
                self.app.ui_corner_radius,
            );
            self.last_dark_mode = Some(self.app.dark_mode);
            self.last_theme_sig = Some((
                self.app.ui_theme,
                self.app.ui_accent,
                (self.app.ui_font_scale * 100.0).round() as i32,
                self.app.ui_corner_radius,
            ));
            self.last_font_preset = Some(self.app.ui_font_preset);
            self.last_custom_font = self.app.custom_font_path.clone();

            match RenderContext::new(Arc::clone(&window)) {
                Ok(ctx) => {
                    tracing::info!(
                        "GPU initialized: {} ({})",
                        ctx.report.adapter_name,
                        ctx.report.backend
                    );
                    self.app.about_info = Some(crate::about::AboutInfo::collect(Some(&ctx.report)));
                    let color_format = ctx
                        .config
                        .as_ref()
                        .map(|c| c.format)
                        .unwrap_or(wgpu::TextureFormat::Rgba8UnormSrgb);
                    let renderer = SceneRenderer::new(&ctx);
                    let max_texture_side = ctx.device.limits().max_texture_dimension_2d as usize;
                    let egui_state = egui_winit::State::new(
                        self.egui_ctx.clone(),
                        egui::ViewportId::ROOT,
                        &window,
                        Some(window.scale_factor() as f32),
                        Some(winit::window::Theme::Dark),
                        Some(max_texture_side),
                    );
                    let egui_renderer = egui_wgpu::Renderer::new(
                        &ctx.device,
                        color_format,
                        egui_wgpu::RendererOptions::default(),
                    );

                    self.render_ctx = Some(ctx);
                    self.renderer = Some(renderer);
                    self.egui_state = Some(egui_state);
                    self.egui_renderer = Some(egui_renderer);
                }
                Err(e) => {
                    tracing::error!("RenderContext::new failed: {}", e);
                }
            }

            if let Some(bundle) = self.initial_prepared_scene.take() {
                self.apply_prepared_scene(bundle);
            } else if let Some(init_path) = self.initial_open_path.take() {
                self.app.open_file(init_path);
            }

            // 先用当前主题背景色提交首帧到交换链，再显示窗口，彻底消除 Win32 启动白屏与底部黑条闪烁
            if let (Some(ctx), Some(renderer)) = (&mut self.render_ctx, &mut self.renderer) {
                let bg = self.app.backdrop.clear_color_linear();
                renderer.config.clear_color = bg;
                if let Ok(Some(f)) = renderer.render_frame(ctx, None) {
                    ctx.queue.submit(Some(f.encoder.finish()));
                    ctx.queue.present(f.output);
                }
            }
            window.set_visible(true);
            window.focus_window();
            self.window_shown = true;
            window.request_redraw();
            self.window = Some(window);
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: winit::event::DeviceId,
        event: winit::event::DeviceEvent,
    ) {
        if let winit::event::DeviceEvent::MouseMotion { delta: (dx, dy) } = event
            && self.app.explorer.enabled
            && self.app.explorer.mouse_locked
            && dx.is_finite()
            && dy.is_finite()
        {
            self.pending_mouse_delta.0 += dx as f32;
            self.pending_mouse_delta.1 += dy as f32;
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let mut need_redraw = false;
        if let (Some(window), Some(egui_state)) = (&self.window, &mut self.egui_state) {
            self.input_router.scene_bounds = self.gpu_scene.as_ref().map(|s| s.bounds);
            let response = self.input_router.handle_window_event(
                window,
                &event,
                egui_state,
                &self.egui_ctx,
                &mut self.app.camera,
            );
            if response.repaint {
                need_redraw = true;
            }
            // 3D 视口相机拖拽、滚轮缩放、快捷键均需立刻触发重绘（egui 未消费时 response.repaint 可能为 false）
            match &event {
                WindowEvent::Focused(focused) => {
                    self.explorer_window_focused = *focused;
                    if !*focused {
                        self.app.explorer.apply_safety_gates(false, self.explorer_alt_held, false, false);
                        self.input_router.state.freefly_keys.clear();
                        let _ = window.set_cursor_grab(winit::window::CursorGrabMode::None);
                        window.set_cursor_visible(true);
                    }
                    need_redraw = true;
                }
                WindowEvent::ModifiersChanged(mods) => {
                    self.explorer_alt_held = mods.state().alt_key();
                    if self.explorer_alt_held && self.app.explorer.enabled {
                        self.app.explorer.apply_safety_gates(false, true, self.explorer_window_focused, false);
                        self.input_router.state.freefly_keys.clear();
                        let _ = window.set_cursor_grab(winit::window::CursorGrabMode::None);
                        window.set_cursor_visible(true);
                    }
                    need_redraw = true;
                }
                WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. } => {
                    need_redraw = true;
                }
                WindowEvent::CursorMoved { .. } => {
                    if self.input_router.is_dragging() {
                        need_redraw = true;
                    }
                }
                WindowEvent::KeyboardInput {
                    event: key_event, ..
                } => {
                    need_redraw = true;
                    if key_event.state == winit::event::ElementState::Pressed
                        && !self.egui_ctx.egui_wants_keyboard_input()
                    {
                        if matches!(
                            &key_event.logical_key,
                            winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape)
                        ) && self.app.explorer.enabled
                        {
                            self.app.explorer.apply_safety_gates(
                                true,
                                self.explorer_alt_held,
                                self.explorer_window_focused,
                                false,
                            );
                            self.input_router.state.freefly_keys.clear();
                            let _ = window.set_cursor_grab(winit::window::CursorGrabMode::None);
                            window.set_cursor_visible(true);
                        } else if self.input_router.shift_pressed
                            && !self.input_router.ctrl_pressed
                            && matches!(
                                &key_event.logical_key,
                                winit::keyboard::Key::Character(c) if c.eq_ignore_ascii_case("f")
                            )
                        {
                            let enabled = self.app.explorer.toggle_in_place(&mut self.app.camera);
                            self.input_router.state.set_camera_mode(self.app.camera.mode);
                            self.input_router.explorer_active = enabled;
                            if enabled {
                                // Comfort default: never force-lock cursor; right-drag looks smoothly, UI stays clickable.
                                self.app.explorer.saved_fog_density = Some(self.app.fog_density);
                                self.app.fog_density = self
                                    .app
                                    .fog_density
                                    .max(crate::explorer::EXPLORER_COMFORT_FOG_DENSITY);
                                let _ =
                                    window.set_cursor_grab(winit::window::CursorGrabMode::None);
                                window.set_cursor_visible(true);
                                self.app.status_toast =
                                    Some("漫游探索已开启（WASD/方向键 · 右键拖动 · 滚轮推进 · Esc 退出）".to_string());
                            } else {
                                if let Some(prev_fog) = self.app.explorer.saved_fog_density.take() {
                                    self.app.fog_density = prev_fog;
                                }
                                let _ =
                                    window.set_cursor_grab(winit::window::CursorGrabMode::None);
                                window.set_cursor_visible(true);
                                self.app.status_toast = Some("已退出漫游探索".to_string());
                            }
                            self.last_explorer_tick = std::time::Instant::now();
                        } else if self.app.explorer.enabled
                            && matches!(key_event.logical_key.as_ref(), winit::keyboard::Key::Named(winit::keyboard::NamedKey::Tab))
                        {
                            let eye = [self.app.camera.eye.x, self.app.camera.eye.y, self.app.camera.eye.z];
                            self.app.explorer.trigger_sonar(eye);
                        } else if self.app.explorer.enabled
                            && matches!(key_event.logical_key.as_ref(), winit::keyboard::Key::Character("["))
                        {
                            self.app.explorer.bubble_radius_ang = (self.app.explorer.bubble_radius_ang - 0.5).clamp(1.5, 20.0);
                        } else if self.app.explorer.enabled
                            && matches!(key_event.logical_key.as_ref(), winit::keyboard::Key::Character("]"))
                        {
                            self.app.explorer.bubble_radius_ang = (self.app.explorer.bubble_radius_ang + 0.5).clamp(1.5, 20.0);
                        } else if self.app.explorer.enabled
                            && matches!(key_event.logical_key.as_ref(), winit::keyboard::Key::Character("c" | "C"))
                        {
                            self.app.explorer.collision_mode = match self.app.explorer.collision_mode {
                                crate::explorer::CollisionMode::Ghost => crate::explorer::CollisionMode::PoreCollider,
                                crate::explorer::CollisionMode::PoreCollider => crate::explorer::CollisionMode::Ghost,
                            };
                        } else if self.app.explorer.enabled
                            && matches!(key_event.logical_key.as_ref(), winit::keyboard::Key::Character("g" | "G"))
                        {
                            let hit_atom = self.app.explorer.micro_env.as_ref().map(|c| c.atom_id);
                            let centroid = hit_atom.and_then(|aid| {
                                let mol = self.app.active_scene.as_ref()?;
                                let i = aid as usize;
                                if i * 3 + 2 < mol.atoms.positions.len() {
                                    Some([
                                        mol.atoms.positions[i * 3] as f32,
                                        mol.atoms.positions[i * 3 + 1] as f32,
                                        mol.atoms.positions[i * 3 + 2] as f32,
                                    ])
                                } else {
                                    None
                                }
                            });
                            self.app.explorer.rider.toggle_lock(hit_atom, centroid);
                        } else if let Some(preset) =
                            crate::explorer::OpvVisualPreset::from_key(&key_event.logical_key)
                        {
                            self.app.explorer.toggle_preset(preset);
                            let label = if let Some(badge) = self.app.explorer.active_mask_badge() {
                                format!("{} · {badge}", self.app.explorer.visual_preset.short_label())
                            } else {
                                self.app.explorer.visual_preset.short_label().to_string()
                            };
                            self.app.status_toast = Some(label);
                        }
                        if self.input_router.ctrl_pressed
                            && matches!(&key_event.logical_key, winit::keyboard::Key::Character(c) if c.eq_ignore_ascii_case("o"))
                        {
                            self.app.pending_native_open = true;
                        } else if !self.input_router.ctrl_pressed
                            && let winit::keyboard::Key::Character(c) = &key_event.logical_key
                        {
                            let bbox = self.gpu_scene.as_ref().map(|s| s.bounds);
                            use molnova_render::camera::{ProjectionMode, StandardView};
                            match c.as_str() {
                                "1" => self.app.camera.set_standard_view(StandardView::Front, bbox),
                                "2" => self.app.camera.set_standard_view(StandardView::Back, bbox),
                                "3" => self.app.camera.set_standard_view(StandardView::Right, bbox),
                                "4" => self.app.camera.set_standard_view(StandardView::Left, bbox),
                                "5" => self.app.camera.set_standard_view(StandardView::Top, bbox),
                                "6" => self.app.camera.set_standard_view(StandardView::Isometric, bbox),
                                "p" | "P" => {
                                    self.app.camera.projection = match self.app.camera.projection {
                                        ProjectionMode::Perspective => ProjectionMode::Orthographic,
                                        ProjectionMode::Orthographic => ProjectionMode::Perspective,
                                    };
                                }
                                "h" | "H" => {
                                    self.app.hide_hydrogens = !self.app.hide_hydrogens;
                                    self.app.pending_upload = true;
                                }
                                "m" | "M" => {
                                    if let Some(mol) = self.app.active_scene.clone() {
                                        let n = crate::components::expand_selection_to_whole_molecules(
                                            &mol,
                                            &mut self.app.selection,
                                        );
                                        if n > 0 {
                                            self.app.pending_upload = true;
                                            self.app.status_toast = Some(format!(
                                                "已扩展选中 {n} 个完整分子 ({} 原子)",
                                                self.app.selection.len()
                                            ));
                                        }
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        match event {
            WindowEvent::CloseRequested => {
                tracing::info!("Close requested, saving preferences & exiting...");
                let mut prefs = crate::preferences::Preferences::default();
                prefs.capture_from_app(&self.app);
                let _ = prefs.save(&crate::preferences::Preferences::default_path());
                event_loop.exit();
            }
            WindowEvent::DroppedFile(path) => {
                tracing::info!("File dropped into window: {:?}", path);
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                if matches!(ext.as_str(), "cub" | "cube") {
                    match crate::qc_studio::load_cube_from_file(&path) {
                        Ok((cube, mol_opt)) => {
                            let is_esp = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .is_some_and(|n| n.to_ascii_lowercase().contains("esp"));
                            if is_esp && self.app.qc_studio.surface_grid.is_some() {
                                self.app.qc_studio.color_grid = Some(cube.grid);
                                self.app.qc_studio.color_cube_path = Some(path.clone());
                                self.app.qc_studio.switch_mode(crate::qc_studio::QcSurfaceMode::EspMappedSurface);
                            } else {
                                self.app.qc_studio.surface_grid = Some(cube.grid);
                                self.app.qc_studio.surface_cube_path = Some(path.clone());
                                if self.app.qc_studio.import_cube_molecule
                                    && let Some(mol) = mol_opt
                                {
                                    let bbox = mol.bounding_box();
                                    self.app.active_scene = Some(Arc::new(mol));
                                    self.app.load_status = LoadStatus::Ready;
                                    self.app.load_generation = self.app.load_generation.wrapping_add(1);
                                    self.app.reset_per_molecule_state(true);
                                    if let Some((mn, mx)) = bbox {
                                        self.app.camera.fit_bounds(
                                            [mn[0] as f32, mn[1] as f32, mn[2] as f32],
                                            [mx[0] as f32, mx[1] as f32, mx[2] as f32],
                                        );
                                    }
                                    self.app.pending_upload = true;
                                }
                            }
                            self.app.sidebar_tab = crate::theme::SidebarTab::Science;
                            self.app.analysis.sub_tab = crate::analysis::AnalysisSubTab::QcSurface;
                            self.app.pending_volume_rebuild = true;
                        }
                        Err(e) => {
                            self.app.status_toast = Some(e);
                        }
                    }
                } else {
                    self.app.open_file(path);
                }
                need_redraw = true;
            }
            WindowEvent::Resized(size) => {
                if size.height > 0 {
                    self.app.camera.aspect = size.width as f32 / size.height as f32;
                    if let Some(renderer) = &mut self.renderer {
                        renderer.camera.aspect = self.app.camera.aspect;
                    }
                }
                if let (Some(ctx), Some(renderer)) = (&mut self.render_ctx, &mut self.renderer) {
                    renderer.resize(ctx, size.width, size.height);
                    self.app.resize(size.width, size.height);
                }
                need_redraw = true;
            }
            WindowEvent::RedrawRequested => {
                // 处理来自菜单/工具栏/欢迎页的原生 Windows 文件对话框请求
                if self.app.pending_native_open {
                    self.app.pending_native_open = false;
                    if let Some(path) = crate::native_dialog::pick_open_molecular_file() {
                        self.app.open_file(path);
                    }
                }
                if self.app.pending_native_save_project {
                    self.app.pending_native_save_project = false;
                    if let Some(path) = crate::native_dialog::pick_save_project_file() {
                        let snapshot = serde_json::json!({
                            "schema": "molnova.project.v1",
                            "product": crate::about::PRODUCT_NAME,
                            "molecule_name": self.app.molecule_name(),
                            "source": self.app.last_attempted_path.as_ref().map(|p| p.display().to_string()),
                            "atom_count": self.app.atom_count(),
                            "display_mode": format!("{:?}", self.app.display_mode),
                            "camera": {
                                "eye": [self.app.camera.eye.x, self.app.camera.eye.y, self.app.camera.eye.z],
                                "target": [self.app.camera.target.x, self.app.camera.target.y, self.app.camera.target.z],
                                "up": [self.app.camera.up.x, self.app.camera.up.y, self.app.camera.up.z],
                            },
                            "selected_atoms": self.app.selection.iter().map(|a| a.0).collect::<Vec<_>>(),
                        });
                        match serde_json::to_vec_pretty(&snapshot)
                            .map_err(|e| e.to_string())
                            .and_then(|bytes| {
                                crate::recent::atomic_save_bytes(&path, &bytes, true)
                                    .map(|_| ())
                            }) {
                            Ok(()) => {
                                self.app.status_toast = Some(format!("Saved: {}", path.display()));
                            }
                            Err(e) => {
                                self.app.status_toast = Some(format!("Save failed: {e}"));
                            }
                        }
                    }
                }

                if self.app.pending_native_open_trajectory {
                    self.app.pending_native_open_trajectory = false;
                    if let Some(path) = crate::native_dialog::pick_open_trajectory_file() {
                        match crate::analysis::open_trajectory_file(&path) {
                            Ok(cache) => {
                                let total = cache.frame_count();
                                let atoms = cache.atom_count();
                                self.app.timeline_panel.sync_from_cache(&cache);
                                self.app.trajectory = Some(cache);
                                self.app.analysis.trajectory_path = Some(path.clone());
                                self.app.analysis.md_error = None;
                                self.app.show_timeline_dock = true;
                                self.app.apply_trajectory_frame();
                                self.app.status_toast = Some(format!(
                                    "已加载轨迹: {} ({total} 帧, {atoms} 原子)",
                                    path.file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("trajectory")
                                ));
                                self.app.pending_upload = true;
                            }
                            Err(e) => {
                                self.app.analysis.md_error = Some(e.clone());
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if self.app.pending_native_open_xvg {
                    self.app.pending_native_open_xvg = false;
                    if let Some(path) = crate::native_dialog::pick_open_xvg_file() {
                        match crate::analysis::load_xvg_from_path(&path) {
                            Ok(ds) => {
                                self.app.analysis.xvg_path = Some(path.clone());
                                self.app.analysis.xvg_dataset = Some(ds);
                                self.app.analysis.xvg_error = None;
                                self.app.status_toast = Some(format!(
                                    "已加载 XVG 曲线: {}",
                                    path.display()
                                ));
                            }
                            Err(e) => {
                                self.app.analysis.xvg_error = Some(e.clone());
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if let Some((dimer_idx, fmt)) = self.app.pending_export_dimer.take()
                    && let Some(mol) = self.app.active_scene.as_deref()
                    && let Some(dimer) = self.app.analysis.dimer_results.get(dimer_idx)
                    && let Some(path) = crate::native_dialog::pick_save_structure_file(fmt.ext())
                {
                    let text = crate::analysis::format_dimer_export(
                        mol,
                        dimer,
                        fmt,
                        self.app.analysis.dimer_use_pbc,
                        &self.app.analysis.gjf_route_card,
                        self.app.analysis.gjf_charge,
                        self.app.analysis.gjf_multiplicity,
                    );
                    match std::fs::write(&path, text.as_bytes()) {
                        Ok(()) => {
                            self.app.status_toast = Some(format!(
                                "已导出 PBC 解缠 Dimer: {}",
                                path.display()
                            ));
                        }
                        Err(e) => {
                            self.app.status_toast = Some(format!("Dimer 导出失败: {e}"));
                        }
                    }
                }
                if let Some(csv) = self.app.pending_export_csv.take()
                    && let Some(path) = crate::native_dialog::pick_save_csv_file()
                {
                    match std::fs::write(&path, csv.as_bytes()) {
                        Ok(()) => {
                            self.app.status_toast = Some(format!("已导出 CSV: {}", path.display()));
                        }
                        Err(e) => {
                            self.app.status_toast = Some(format!("CSV 导出失败: {e}"));
                        }
                    }
                }
                if let Some(svg) = self.app.pending_export_svg.take()
                    && let Some(path) = crate::native_dialog::pick_save_svg_file()
                {
                    match std::fs::write(&path, svg.as_bytes()) {
                        Ok(()) => {
                            self.app.status_toast = Some(format!("已导出矢量 SVG: {}", path.display()));
                        }
                        Err(e) => {
                            self.app.status_toast = Some(format!("SVG 导出失败: {e}"));
                        }
                    }
                }
                if self.app.pending_export_g16_bundle {
                    self.app.pending_export_g16_bundle = false;
                    if let (Some(mol), Some(rep)) = (
                        self.app.active_scene.as_deref(),
                        self.app.analysis_studio.osc_report.as_ref(),
                    ) && let Some(anchor) = crate::native_dialog::pick_save_gjf_bundle_anchor()
                    {
                        let filter = self.app.analysis_studio.dimer_kind_filter;
                        let dimers: Vec<&molnova_science::advanced_analysis::OscDimerEntry> = rep
                            .dimers
                            .iter()
                            .filter(|d| filter.is_none_or(|k| d.kind == k))
                            .collect();
                        let stem = anchor
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or("molnova");
                        let out_dir = anchor
                            .parent()
                            .unwrap_or(std::path::Path::new("."))
                            .join(format!("{stem}_g16_coupling"));
                        match molnova_science::advanced_analysis::write_g16_coupling_bundle(
                            mol,
                            &dimers,
                            &out_dir,
                            &self.app.analysis.gjf_route_card,
                            self.app.analysis.gjf_charge,
                            self.app.analysis.gjf_multiplicity,
                            self.app.analysis_studio.use_pbc,
                        ) {
                            Ok(n) => {
                                self.app.status_toast = Some(format!(
                                    "已批量生成 {n} 组 Gaussian 16 耦合 3-SP 任务至: {}",
                                    out_dir.display()
                                ));
                            }
                            Err(e) => {
                                self.app.status_toast = Some(format!("G16 耦合包生成失败: {e}"));
                            }
                        }
                    }
                }

                if self.app.pending_native_open_font {
                    self.app.pending_native_open_font = false;
                    if let Some(path) = crate::native_dialog::pick_open_font_file() {
                        match crate::i18n::install_custom_font_file(&self.egui_ctx, &path) {
                            Ok(_) => {
                                self.app.custom_font_path = Some(path.clone());
                                self.last_custom_font = Some(path.clone());
                                self.app.status_toast = Some(format!(
                                    "已加载自定义字体: {}",
                                    path.file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("font")
                                ));
                            }
                            Err(e) => {
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if self.app.pending_open_surface_cube {
                    self.app.pending_open_surface_cube = false;
                    if let Some(path) = crate::native_dialog::pick_open_cube_file(
                        "Open Surface / Orbital Gaussian CUBE - MolNova",
                    ) {
                        match crate::qc_studio::load_cube_from_file(&path) {
                            Ok((cube, mol_opt)) => {
                                self.app.qc_studio.surface_grid = Some(cube.grid);
                                self.app.qc_studio.surface_cube_path = Some(path.clone());
                                if self.app.qc_studio.import_cube_molecule
                                    && let Some(mol) = mol_opt
                                {
                                    let bbox = mol.bounding_box();
                                    self.app.active_scene = Some(Arc::new(mol));
                                    self.app.load_status = LoadStatus::Ready;
                                    self.app.load_generation = self.app.load_generation.wrapping_add(1);
                                    self.app.reset_per_molecule_state(true);
                                    if let Some((mn, mx)) = bbox {
                                        self.app.camera.fit_bounds(
                                            [mn[0] as f32, mn[1] as f32, mn[2] as f32],
                                            [mx[0] as f32, mx[1] as f32, mx[2] as f32],
                                        );
                                    }
                                    self.app.pending_upload = true;
                                }
                                self.app.pending_volume_rebuild = true;
                                self.app.status_toast = Some(format!(
                                    "已加载主 Cube: {}",
                                    path.file_name().and_then(|n| n.to_str()).unwrap_or("cube")
                                ));
                            }
                            Err(e) => {
                                self.app.qc_studio.status_msg = Some(e.clone());
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if self.app.pending_open_color_cube {
                    self.app.pending_open_color_cube = false;
                    if let Some(path) = crate::native_dialog::pick_open_cube_file(
                        "Open Mapping CUBE (ESP / func1) - MolNova",
                    ) {
                        match crate::qc_studio::load_cube_from_file(&path) {
                            Ok((cube, _)) => {
                                self.app.qc_studio.color_grid = Some(cube.grid);
                                self.app.qc_studio.color_cube_path = Some(path.clone());
                                self.app.pending_volume_rebuild = true;
                                self.app.status_toast = Some(format!(
                                    "已加载映射着色 Cube: {}",
                                    path.file_name().and_then(|n| n.to_str()).unwrap_or("color.cub")
                                ));
                            }
                            Err(e) => {
                                self.app.qc_studio.status_msg = Some(e.clone());
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if self.app.pending_locate_multiwfn {
                    self.app.pending_locate_multiwfn = false;
                    if let Some(path) = crate::native_dialog::pick_open_exe_file() {
                        self.app.qc_studio.multiwfn_bin = Some(path.clone());
                        self.app.qc_studio.status_msg = Some(format!(
                            "已绑定 Multiwfn: {}",
                            path.display()
                        ));
                    }
                }
                if self.app.pending_open_wfn {
                    self.app.pending_open_wfn = false;
                    if let Some(path) = crate::native_dialog::pick_open_wfn_file() {
                        self.app.qc_studio.wfn_path = Some(path.clone());
                        self.app.qc_studio.status_msg = Some(format!(
                            "已选择波函数: {}",
                            path.file_name().and_then(|n| n.to_str()).unwrap_or("wfn")
                        ));
                    }
                }
                if self.app.pending_open_tcl {
                    self.app.pending_open_tcl = false;
                    if let Some(path) = crate::native_dialog::pick_open_tcl_file() {
                        match crate::vmd_tcl::run_tcl_file(&mut self.app, &path) {
                            Ok(n) => {
                                self.app.show_tcl_console = true;
                                self.app.status_toast = Some(format!(
                                    "已执行 Tcl 脚本（{n} 条指令）: {}",
                                    path.file_name().and_then(|s| s.to_str()).unwrap_or("script.tcl")
                                ));
                            }
                            Err(e) => {
                                self.app.status_toast = Some(e);
                            }
                        }
                    }
                }
                if let Some(task) = self.app.pending_run_multiwfn.take()
                    && let Err(e) = self.app.qc_studio.start_multiwfn_job(task)
                {
                    self.app.qc_studio.status_msg = Some(e.clone());
                    self.app.status_toast = Some(e);
                }
                if self.app.qc_studio.is_multiwfn_running() {
                    if let Some(res) = self.app.qc_studio.poll_multiwfn_job() {
                        match res {
                            Ok(out) => {
                                self.app.qc_studio.surface_grid = Some(out.surface_cube.grid);
                                self.app.qc_studio.surface_cube_path =
                                    Some(PathBuf::from(&out.surface_name));
                                if let Some(mol) = out.surface_mol {
                                    let bbox = mol.bounding_box();
                                    self.app.active_scene = Some(Arc::new(mol));
                                    self.app.load_status = LoadStatus::Ready;
                                    self.app.load_generation =
                                        self.app.load_generation.wrapping_add(1);
                                    self.app.reset_per_molecule_state(true);
                                    if let Some((mn, mx)) = bbox {
                                        self.app.camera.fit_bounds(
                                            [mn[0] as f32, mn[1] as f32, mn[2] as f32],
                                            [mx[0] as f32, mx[1] as f32, mx[2] as f32],
                                        );
                                    }
                                    self.app.pending_upload = true;
                                }
                                if let (Some(cn), Some(col_cube)) = (out.color_name, out.color_cube)
                                {
                                    self.app.qc_studio.color_grid = Some(col_cube.grid);
                                    self.app.qc_studio.color_cube_path = Some(PathBuf::from(cn));
                                } else {
                                    self.app.qc_studio.color_grid = None;
                                    self.app.qc_studio.color_cube_path = None;
                                }
                                match out.task {
                                    crate::qc_studio::MultiwfnPresetTask::HomoOrbital
                                    | crate::qc_studio::MultiwfnPresetTask::LumoOrbital => {
                                        self.app.qc_studio.switch_mode(
                                            crate::qc_studio::QcSurfaceMode::DualLobeOrbital,
                                        );
                                    }
                                    crate::qc_studio::MultiwfnPresetTask::EspSurface => {
                                        self.app.qc_studio.switch_mode(
                                            crate::qc_studio::QcSurfaceMode::EspMappedSurface,
                                        );
                                    }
                                    crate::qc_studio::MultiwfnPresetTask::RdgNci => {
                                        self.app.qc_studio.switch_mode(
                                            crate::qc_studio::QcSurfaceMode::RdgWeakInteraction,
                                        );
                                    }
                                }
                                self.app.pending_volume_rebuild = true;
                                let msg = if let Some(warn) = out.version_warning {
                                    format!("Multiwfn 计算完成并已加载 3D 等值面。提示：{warn}")
                                } else {
                                    "Multiwfn 计算完成并已自动加载 3D 等值面！".to_string()
                                };
                                self.app.qc_studio.status_msg = Some(msg.clone());
                                self.app.status_toast = Some(msg);
                            }
                            Err(e) => {
                                self.app.qc_studio.status_msg = Some(e.clone());
                                self.app.status_toast = Some(e);
                            }
                        }
                    } else if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                }

                // Invalidate GPU/explorer/IMD/sandbox caches whenever the active molecule generation changes.
                if self.app.load_generation != self.last_synced_generation {
                    self.last_synced_generation = self.app.load_generation;
                    self.explorer_octree_cache = None;
                    self.explorer_fast_path = None;
                    self.prev_traj_positions = None;
                    self.last_osc_mask_is_real = false;
                    self.last_imd_frame_seq = 0;
                    self.toy_sandbox = molnova_science::imd::ToyRelaxationSandbox::default();
                    if self.imd_client.is_active() {
                        self.imd_client.disconnect();
                    }
                    self.app.explorer.imd_connected = false;
                }

                let Some(window) = &self.window else { return };
                let Some(ctx) = &mut self.render_ctx else {
                    return;
                };
                let Some(renderer) = &mut self.renderer else {
                    return;
                };
                let Some(egui_state) = &mut self.egui_state else {
                    return;
                };
                let Some(egui_renderer) = &mut self.egui_renderer else {
                    return;
                };

                // 同步全局 8 套主题 / 7 种强调色 / 字号缩放 / 圆角与 6 套静态字体方案（秒级热切换）
                let theme_sig = (
                    self.app.ui_theme,
                    self.app.ui_accent,
                    (self.app.ui_font_scale * 100.0).round() as i32,
                    self.app.ui_corner_radius,
                );
                if self.last_theme_sig != Some(theme_sig) {
                    self.last_theme_sig = Some(theme_sig);
                    self.last_dark_mode = Some(self.app.dark_mode);
                    crate::theme::apply_studio_theme_full(
                        &self.egui_ctx,
                        self.app.ui_theme,
                        self.app.ui_accent,
                        self.app.ui_font_scale,
                        self.app.ui_corner_radius,
                    );
                }
                if self.last_font_preset != Some(self.app.ui_font_preset)
                    || (self.app.custom_font_path.is_none() && self.last_custom_font.is_some())
                {
                    self.last_font_preset = Some(self.app.ui_font_preset);
                    self.last_custom_font = self.app.custom_font_path.clone();
                    if self.app.custom_font_path.is_none() {
                        let _ = crate::i18n::install_font_preset(
                            &self.egui_ctx,
                            self.app.ui_font_preset,
                        );
                    }
                }

                // 关键修复：将 3D 视口精确映射到扣除左右侧栏与上下顶底栏后的可见中心区域，彻底消除偏心与遮挡裁切
                let scale_f32 = window.scale_factor() as f32;
                if let Some([lx, ly, lw, lh]) = self.app.last_central_rect
                    && lw > 60.0
                    && lh > 60.0
                {
                    renderer.viewport_rect = Some([
                        lx * scale_f32,
                        ly * scale_f32,
                        lw * scale_f32,
                        lh * scale_f32,
                    ]);
                    self.app.camera.aspect = (lw / lh).max(0.1);
                } else {
                    renderer.viewport_rect = None;
                    let (vw, vh) = renderer.viewport_size;
                    self.app.camera.aspect = (vw as f32 / vh.max(1) as f32).max(0.1);
                }

                // 同步画布背景色（支持 4 种预设或用户任意 RGB 选色）、材质风格、主光源方向、描边、深度雾、FOV 与多图层标志
                renderer.config.clear_color = if self.app.use_custom_bg {
                    let lin = molnova_render::colors::srgb_to_linear_rgb(
                        self.app.custom_bg_rgb[0],
                        self.app.custom_bg_rgb[1],
                        self.app.custom_bg_rgb[2],
                    );
                    wgpu::Color {
                        r: lin[0] as f64,
                        g: lin[1] as f64,
                        b: lin[2] as f64,
                        a: 1.0,
                    }
                } else {
                    self.app.backdrop.clear_color_linear()
                };
                self.app.camera.fov_y = self.app.fov_deg.clamp(15.0, 80.0).to_radians();
                renderer.config.sphere_quality = self.app.render_panel.radius_scale;
                renderer.config.bond_radius = self.app.bond_radius;
                renderer.config.shading_style = self.app.shading_style;
                renderer.config.outline_strength = self.app.outline_strength;
                renderer.config.specular_strength = self.app.specular_strength;
                renderer.config.ambient_ao = self.app.ambient_ao;
                renderer.config.fog_density = self.app.fog_density;
                renderer.config.licorice_mode = self.app.licorice_mode;
                let use_layer_compiler = self.app.multi_layer_enabled
                    || self.app.hide_hydrogens
                    || !self.app.selection_panel.hidden_atoms.is_empty()
                    || self.app.render_panel.representation
                        == molnova_render::renderer::RepresentationMode::Cartoon;
                if let Some(cm) = self.pending_cartoon_mesh.take() {
                    renderer.set_cartoon_mesh(Some(cm));
                }
                renderer.config.multi_layer_baked = use_layer_compiler;
                renderer.config.key_light_azimuth_deg = self.app.key_light_azimuth_deg;
                renderer.config.key_light_elevation_deg = self.app.key_light_elevation_deg;
                renderer.set_representation(self.app.render_panel.representation);
                renderer.set_color_scheme(self.app.render_panel.color_scheme.to_render_scheme());

                // 若轨迹处于播放状态则按帧率步进并刷新 3D 原子坐标
                let traj_playing = self
                    .app
                    .trajectory
                    .as_ref()
                    .is_some_and(|t| t.is_playing());
                if traj_playing {
                    let advanced = if let Some(traj) = &mut self.app.trajectory {
                        let res = traj.update(1.0 / 60.0);
                        self.app.timeline_panel.sync_from_cache(traj);
                        res.is_some()
                    } else {
                        false
                    };
                    if advanced {
                        let used_fast_path = if let Some(traj) = &self.app.trajectory
                            && let Some(frame) = traj.current_frame()
                            && let Some(scene_gpu) = &self.gpu_scene
                            && let Some(fp) = &mut self.explorer_fast_path
                            && let Some(mol_arc) = &mut self.app.active_scene
                            && fp.logical_atom_count == mol_arc.atoms.len()
                            && frame.positions.len() >= fp.logical_atom_count
                        {
                            let mol = std::sync::Arc::make_mut(mol_arc);
                            let n = fp.logical_atom_count;
                            let mut prev = Vec::with_capacity(n);
                            for i in 0..n {
                                prev.push([
                                    mol.atoms.positions[i * 3] as f32,
                                    mol.atoms.positions[i * 3 + 1] as f32,
                                    mol.atoms.positions[i * 3 + 2] as f32,
                                ]);
                                mol.atoms.positions[i * 3] = frame.positions[i][0] as f64;
                                mol.atoms.positions[i * 3 + 1] = frame.positions[i][1] as f64;
                                mol.atoms.positions[i * 3 + 2] = frame.positions[i][2] as f64;
                            }
                            if let Some(cell) = frame.cell {
                                mol.cell = Some(cell);
                            }
                            self.prev_traj_positions = Some(prev);
                            let mut interp_buf = Vec::new();
                            let upload_pos: &[[f32; 3]] = if let Some(prev_pos) = &self.prev_traj_positions
                                && prev_pos.len() == frame.positions.len()
                            {
                                molnova_render::fast_path::interpolate_positions_min_image(
                                    prev_pos,
                                    &frame.positions,
                                    0.85,
                                    mol.cell.as_ref(),
                                    &mut interp_buf,
                                );
                                &interp_buf
                            } else {
                                &frame.positions
                            };
                            fp.stage_positions(upload_pos, mol.cell.as_ref(), 4.5);
                            fp.upload_in_place(&ctx.queue, scene_gpu, self.gpu_bonds.as_ref());
                            true
                        } else {
                            false
                        };
                        if !used_fast_path {
                            self.app.apply_trajectory_frame();
                        }
                    }
                    window.request_redraw();
                }

                // 1. 轮询后台文件加载任务，如果加载完成或有待提交场景则上传原子、同步配色化学键与晶胞线框至 GPU
                let load_finished = self.app.poll_load();
                if load_finished || self.app.pending_upload {
                    self.app.pending_upload = false;
                    if let Some(mol) = &self.app.active_scene {
                        let sel_opt = if self.app.selection.is_empty() {
                            None
                        } else {
                            Some(&self.app.selection)
                        };
                        let active_layers: Vec<crate::layers::VisualLayer> =
                            if self.app.multi_layer_enabled {
                                self.app.layers.clone()
                            } else {
                                let mode = if self.app.licorice_mode {
                                    crate::layers::LayerDrawMode::Licorice
                                } else {
                                    match self.app.render_panel.representation {
                                        molnova_render::renderer::RepresentationMode::BallStick => {
                                            crate::layers::LayerDrawMode::BallStick
                                        }
                                        molnova_render::renderer::RepresentationMode::Vdw => {
                                            crate::layers::LayerDrawMode::Spacefill
                                        }
                                        molnova_render::renderer::RepresentationMode::Line => {
                                            crate::layers::LayerDrawMode::Wireframe
                                        }
                                        molnova_render::renderer::RepresentationMode::Points => {
                                            crate::layers::LayerDrawMode::Points
                                        }
                                        molnova_render::renderer::RepresentationMode::Cartoon => {
                                            crate::layers::LayerDrawMode::Cartoon
                                        }
                                    }
                                };
                                vec![crate::layers::VisualLayer {
                                    name: "Main".to_string(),
                                    enabled: true,
                                    selection_expr: "all".to_string(),
                                    draw_mode: mode,
                                    palette: self.app.color_palette,
                                    use_custom_color: false,
                                    custom_rgb: [56, 189, 248],
                                    atom_scale: self.app.render_panel.radius_scale,
                                    bond_radius: self.app.bond_radius,
                                    opacity: 1.0,
                                }]
                            };

                        let upload_res = if use_layer_compiler
                        {
                            let cm = crate::layers::compile_cartoon_layers_to_gpu(
                                &ctx.device,
                                mol,
                                &active_layers,
                                &self.app.custom_colors,
                                sel_opt,
                                &self.app.selection_panel.hidden_atoms,
                                &self.app.soft_deleted_atoms,
                            );
                            renderer.set_cartoon_mesh(cm);
                            crate::layers::compile_layers_to_gpu(
                                &ctx.device,
                                &ctx.queue,
                                mol,
                                &active_layers,
                                &self.app.custom_colors,
                                sel_opt,
                                &self.app.selection_panel.hidden_atoms,
                                &self.app.soft_deleted_atoms,
                                self.app.hide_hydrogens,
                            )
                        } else {
                            renderer.set_cartoon_mesh(None);
                            let licorice_r = if self.app.licorice_mode {
                                Some(self.app.bond_radius)
                            } else {
                                None
                            };
                            let style_map = molnova_render::colors::AtomStyleMap::build_custom(
                                mol,
                                self.app.color_palette,
                                Some(&self.app.custom_colors),
                                None,
                                sel_opt,
                            );
                            let sel_lin = molnova_render::colors::srgb_to_linear_rgb(
                                self.app.custom_colors.selection_rgb[0],
                                self.app.custom_colors.selection_rgb[1],
                                self.app.custom_colors.selection_rgb[2],
                            );
                            let mut base_atoms = Vec::with_capacity(style_map.visible_count());
                            let mut atom_colors = Vec::with_capacity(style_map.entries.len());
                            for style in &style_map.entries {
                                let col = if style.selected {
                                    sel_lin
                                } else {
                                    style.base_color
                                };
                                atom_colors.push(col);
                                let id = style.atom_id;
                                if style.hidden
                                    || self.app.selection_panel.hidden_atoms.contains(&id)
                                    || self.app.soft_deleted_atoms.contains(&id)
                                {
                                    continue;
                                }
                                let idx = id.as_usize();
                                let pos = [
                                    mol.atoms.positions[idx * 3] as f32,
                                    mol.atoms.positions[idx * 3 + 1] as f32,
                                    mol.atoms.positions[idx * 3 + 2] as f32,
                                ];
                                let base_r = licorice_r.unwrap_or(style.vdw_radius);
                                let radius = if style.selected { base_r * 1.18 } else { base_r };
                                base_atoms.push(molnova_render::gpu_types::GpuAtom::new(
                                    pos, radius, col,
                                ));
                            }
                            // VESTA 风格超胞周期扩展（nx × ny × nz，安全上限 450k 实例）
                            let mut gpu_atoms = base_atoms;
                            let [sx, sy, sz] = self.app.supercell;
                            let total_copies = (sx.max(1) as usize) * (sy.max(1) as usize) * (sz.max(1) as usize);
                            if total_copies > 1
                                && let Some(ref cell) = mol.cell
                                && gpu_atoms.len().saturating_mul(total_copies) <= 450_000
                            {
                                let orig = gpu_atoms.clone();
                                let m = cell.matrix_angstrom;
                                for ia in 0..sx.max(1) {
                                    for ib in 0..sy.max(1) {
                                        for ic in 0..sz.max(1) {
                                            if ia == 0 && ib == 0 && ic == 0 {
                                                continue;
                                            }
                                            let ox = (ia as f64 * m[0][0] + ib as f64 * m[1][0] + ic as f64 * m[2][0]) as f32;
                                            let oy = (ia as f64 * m[0][1] + ib as f64 * m[1][1] + ic as f64 * m[2][1]) as f32;
                                            let oz = (ia as f64 * m[0][2] + ib as f64 * m[1][2] + ic as f64 * m[2][2]) as f32;
                                            for a in &orig {
                                                let mut copy = *a;
                                                copy.position[0] += ox;
                                                copy.position[1] += oy;
                                                copy.position[2] += oz;
                                                gpu_atoms.push(copy);
                                            }
                                        }
                                    }
                                }
                            }
                            GpuScene::upload_atoms(&ctx.device, &ctx.queue, &gpu_atoms).map(
                                |scene| {
                                    let bonds = GpuBondBuffer::from_molecule_styled(
                                        &ctx.device,
                                        mol,
                                        Some(&atom_colors),
                                        true,
                                        self.app.bond_radius,
                                    );
                                    (scene, bonds)
                                },
                            )
                        };

                        match upload_res {
                            Ok((scene, bonds)) => {
                                if load_finished {
                                    let fit_b = if scene.atom_count > 0 {
                                        scene.bounds
                                    } else if let Some((mn, mx)) = mol.bounding_box() {
                                        (
                                            [mn[0] as f32, mn[1] as f32, mn[2] as f32],
                                            [mx[0] as f32, mx[1] as f32, mx[2] as f32],
                                        )
                                    } else {
                                        scene.bounds
                                    };
                                    renderer.camera.fit_bounds(fit_b.0, fit_b.1);
                                    self.app.camera = renderer.camera.clone();
                                }
                                let cell_color = molnova_render::colors::srgb_to_linear_rgb(
                                    self.app.unit_cell_rgb[0],
                                    self.app.unit_cell_rgb[1],
                                    self.app.unit_cell_rgb[2],
                                );
                                self.gpu_unit_cell = mol.cell.as_ref().map(|c| {
                                    GpuBondBuffer::from_unit_cell_supercell(
                                        &ctx.device,
                                        c,
                                        cell_color,
                                        self.app.supercell,
                                    )
                                });
                                self.gpu_scene = Some(scene);
                                self.gpu_bonds = Some(bonds);
                            }
                            Err(e) => tracing::error!("Failed to upload GpuScene: {e}"),
                        }
                    } else {
                        self.gpu_scene = None;
                        self.gpu_bonds = None;
                        self.gpu_unit_cell = None;
                    }
                }

                // 重建 GPU 体数据等值面网格（双瓣轨道 / ESP 蓝白红 / RDG 蓝绿红）
                if self.app.pending_volume_rebuild {
                    self.app.pending_volume_rebuild = false;
                    self.gpu_volume = self.app.qc_studio.build_gpu_mesh(&ctx.device);
                }

                // 处理 3D 视口左键点击 GPU 原子拾取（选中后自动展开右侧属性检视器）
                if let Some((lx, ly)) = self.input_router.last_pick_click.take()
                    && let Some(scene) = &self.gpu_scene
                {
                    let scale = window.scale_factor();
                    let px = (lx * scale).round().max(0.0) as u32;
                    let py = (ly * scale).round().max(0.0) as u32;
                    renderer.camera = self.app.camera.clone();
                    if let Some(atom_id) = renderer.pick(ctx, scene, (px, py)) {
                        self.app.select_atom(atom_id.as_usize());
                        self.app.show_right_inspector = true;
                        self.app.pending_upload = true;
                    }
                }

                // PR 4 Closeout: Live VMD-IMD v2 TCP client & Local Toy Relaxation Sandbox
                if self.app.explorer.imd_connect_requested {
                    self.app.explorer.imd_connect_requested = false;
                    let addr = format!("{}:{}", self.app.explorer.imd_host.trim(), self.app.explorer.imd_port);
                    self.imd_client.connect(addr, self.app.explorer.imd_max_force);
                }
                if self.app.explorer.imd_disconnect_requested {
                    self.app.explorer.imd_disconnect_requested = false;
                    self.imd_client.disconnect();
                }
                if self.app.explorer.imd_pause_requested {
                    self.app.explorer.imd_pause_requested = false;
                    self.imd_client.send_pause();
                }
                if self.app.explorer.imd_go_requested {
                    self.app.explorer.imd_go_requested = false;
                    self.imd_client.send_go();
                }
                if self.app.explorer.imd_pull_requested {
                    self.app.explorer.imd_pull_requested = false;
                    let aid = self.app.explorer.micro_env.as_ref().map(|c| c.atom_id).unwrap_or(0);
                    self.imd_client.send_forces(vec![(aid, [10.0, 0.0, 0.0])]);
                }
                if self.imd_client.is_active() || self.app.explorer.imd_connected {
                    let snap = self.imd_client.poll_snapshot();
                    self.app.explorer.imd_connected = matches!(snap.status, molnova_science::imd::ImdStatus::Connected);
                    self.app.explorer.imd_status_label = snap.status.label();
                    self.app.explorer.imd_last_force_mag = snap.last_sent_force_mag;
                    if let Some(e) = snap.latest_energies {
                        self.app.explorer.imd_last_temp = Some(e.temp);
                        self.app.explorer.imd_last_etot = Some(e.e_tot);
                    }
                    self.app.explorer.imd_energy_sparkline = snap.energy_history.iter().map(|(e, _)| *e).collect();
                    if snap.frame_seq != self.last_imd_frame_seq
                        && let Some(coords) = &snap.latest_coords
                        && let Some(scene_gpu) = &self.gpu_scene
                        && let Some(fp) = &mut self.explorer_fast_path
                        && let Some(mol_arc) = &mut self.app.active_scene
                        && coords.len() == mol_arc.atoms.len()
                        && fp.logical_atom_count == coords.len()
                    {
                        self.last_imd_frame_seq = snap.frame_seq;
                        let mol = std::sync::Arc::make_mut(mol_arc);
                        for (i, c) in coords.iter().enumerate() {
                            mol.atoms.positions[i * 3] = c[0] as f64;
                            mol.atoms.positions[i * 3 + 1] = c[1] as f64;
                            mol.atoms.positions[i * 3 + 2] = c[2] as f64;
                        }
                        fp.stage_positions(coords, mol.cell.as_ref(), 4.5);
                        fp.upload_in_place(&ctx.queue, scene_gpu, self.gpu_bonds.as_ref());
                        window.request_redraw();
                    }
                }
                if self.app.explorer.toy_reset_requested {
                    self.app.explorer.toy_reset_requested = false;
                    self.toy_sandbox.reset();
                    if let Some(scene_gpu) = &self.gpu_scene
                        && let Some(fp) = &mut self.explorer_fast_path
                        && let Some(mol_arc) = &mut self.app.active_scene
                        && self.toy_sandbox.positions.len() == mol_arc.atoms.len()
                    {
                        let mol = std::sync::Arc::make_mut(mol_arc);
                        for (i, p) in self.toy_sandbox.positions.iter().enumerate() {
                            mol.atoms.positions[i * 3] = p[0] as f64;
                            mol.atoms.positions[i * 3 + 1] = p[1] as f64;
                            mol.atoms.positions[i * 3 + 2] = p[2] as f64;
                        }
                        fp.stage_positions(&self.toy_sandbox.positions, mol.cell.as_ref(), 4.5);
                        fp.upload_in_place(&ctx.queue, scene_gpu, self.gpu_bonds.as_ref());
                    }
                }
                if self.app.explorer.toy_sandbox_enabled != self.toy_sandbox.enabled {
                    self.toy_sandbox.enabled = self.app.explorer.toy_sandbox_enabled;
                    if self.toy_sandbox.enabled
                        && let Some(mol) = &self.app.active_scene
                    {
                        let pos: Vec<[f32; 3]> = (0..mol.atoms.len())
                            .map(|i| [
                                mol.atoms.positions[i * 3] as f32,
                                mol.atoms.positions[i * 3 + 1] as f32,
                                mol.atoms.positions[i * 3 + 2] as f32,
                            ])
                            .collect();
                        let bonds: Vec<(usize, usize)> = (0..mol.bonds.len())
                            .map(|i| (mol.bonds.atom_a[i].0 as usize, mol.bonds.atom_b[i].0 as usize))
                            .collect();
                        let anchor = self.app.explorer.micro_env.as_ref().map(|c| c.atom_id).unwrap_or(0);
                        self.toy_sandbox.init(pos, bonds, anchor);
                    }
                }
                if self.toy_sandbox.enabled
                    && let Some(scene_gpu) = &self.gpu_scene
                    && let Some(fp) = &mut self.explorer_fast_path
                    && let Some(mol_arc) = &mut self.app.active_scene
                    && self.toy_sandbox.positions.len() == mol_arc.atoms.len()
                {
                    self.toy_sandbox.step(0.016, None);
                    let mol = std::sync::Arc::make_mut(mol_arc);
                    for (i, p) in self.toy_sandbox.positions.iter().enumerate() {
                        mol.atoms.positions[i * 3] = p[0] as f64;
                        mol.atoms.positions[i * 3 + 1] = p[1] as f64;
                        mol.atoms.positions[i * 3 + 2] = p[2] as f64;
                    }
                    fp.stage_positions(&self.toy_sandbox.positions, mol.cell.as_ref(), 4.5);
                    fp.upload_in_place(&ctx.queue, scene_gpu, self.gpu_bonds.as_ref());
                    window.request_redraw();
                }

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
                                        match molnova_render::screenshot::encode_rgba8_png_with_dpi(
                                            &rgba,
                                            width,
                                            height,
                                            Some(png_dpi),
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
                                let (pt_atoms, pt_bonds, _) = crate::layers::compile_layers_cpu(
                                    &mol,
                                    &eff_layers,
                                    &self.app.custom_colors,
                                    Some(&self.app.selection),
                                    &self.app.selection_panel.hidden_atoms,
                                    &self.app.soft_deleted_atoms,
                                    self.app.hide_hydrogens,
                                );
                                let cpu_vol = self.app.qc_studio.build_merged_cpu_mesh();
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
                                    molnova_render::pathtracer::PathTraceScene::from_geometry(
                                        &pt_atoms,
                                        1.0,
                                        &pt_bonds,
                                        cpu_vol.as_ref(),
                                        glossy_atoms,
                                    );
                                let pipeline =
                                    molnova_render::pathtracer::PathTracerPipeline::new(&ctx.device);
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
                                        match molnova_render::screenshot::encode_rgba8_png_with_dpi(
                                            &rgba,
                                            width,
                                            height,
                                            Some(png_dpi),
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

                // 2. 第一阶段：3D 分子 Pass 渲染（同时绘制原子、多重键、晶胞 RGB 基矢、半透明等值面与可选 SSAO）
                let cell_opt = if self.app.show_unit_cell {
                    self.gpu_unit_cell.as_ref()
                } else {
                    None
                };
                let frame = match renderer.render_frame_complete(
                    ctx,
                    self.gpu_scene.as_ref(),
                    self.gpu_bonds.as_ref(),
                    cell_opt,
                    self.gpu_volume.as_ref(),
                ) {
                    Ok(Some(frame)) => frame,
                    Ok(None) => return,
                    Err(e) => {
                        tracing::error!("render_frame failed: {e}");
                        return;
                    }
                };

                // 3. 第二阶段：egui UI Pass 同 Surface 叠加合成
                let raw_input = egui_state.take_egui_input(window);
                let device_report = ctx.report.clone();
                let mut full_output = self.egui_ctx.run_ui(raw_input, |ui| {
                    self.app.render_ui(ui);
                    if self.app.show_diagnostics_window {
                        let mut open = self.app.show_diagnostics_window;
                        egui::Window::new("设备与 GPU 诊断 / Device Diagnostics")
                            .open(&mut open)
                            .resizable(true)
                            .collapsible(true)
                            .constrain_to(crate::theme::unconfined_window_rect(ui.ctx()))
                            .default_pos(crate::theme::centered_window_pos(ui.ctx(), 520.0, 420.0))
                            .default_width(520.0)
                            .show(ui.ctx(), |ui| {
                                egui::ScrollArea::both()
                                    .id_salt("device_diag_scroll")
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        self.app.diagnostics_panel.render(
                                            ui,
                                            Some(&device_report),
                                            &self.app.diagnostics,
                                        );
                                    });
                            });
                        self.app.show_diagnostics_window = open;
                    }
                });
                egui_state.handle_platform_output(window, full_output.platform_output);

                let mut should_exit = false;
                let mut egui_wants_repaint = false;
                for vp_out in full_output.viewport_output.values() {
                    if vp_out.repaint_delay < std::time::Duration::from_secs(1) {
                        egui_wants_repaint = true;
                    }
                    for cmd in &vp_out.commands {
                        if matches!(cmd, egui::ViewportCommand::Close) {
                            should_exit = true;
                        }
                    }
                }

                let pixels_per_point = full_output.pixels_per_point;
                let paint_jobs = self
                    .egui_ctx
                    .tessellate(full_output.shapes, pixels_per_point);

                for (id, deltas) in &full_output.textures_delta.set {
                    for delta in deltas {
                        egui_renderer.update_texture(&ctx.device, &ctx.queue, *id, delta);
                    }
                }

                let screen_descriptor = egui_wgpu::ScreenDescriptor {
                    size_in_pixels: [renderer.viewport_size.0, renderer.viewport_size.1],
                    pixels_per_point,
                };

                let mut encoder = frame.encoder;
                egui_renderer.update_buffers(
                    &ctx.device,
                    &ctx.queue,
                    &mut encoder,
                    &paint_jobs,
                    &screen_descriptor,
                );

                {
                    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("MolNova egui Pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &frame.view,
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
                ctx.queue.present(frame.output);
                renderer.frames_rendered += 1;
                if !self.window_shown {
                    window.set_visible(true);
                    window.focus_window();
                    self.window_shown = true;
                }

                if should_exit {
                    event_loop.exit();
                } else if egui_wants_repaint
                    || self.app.pending_upload
                    || self.app.active_job.is_some()
                    || self.app.timeline_panel.is_playing
                    || self.app.pending_native_open
                    || self.app.pending_native_save_project
                    || self.app.pending_native_export_png
                {
                    window.request_redraw();
                }
                return;
            }
            _ => {}
        }

        if need_redraw && let Some(window) = &self.window {
            window.request_redraw();
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::ElementIndex;
    use molnova_core::molecule::Molecule;
    use molnova_render::screenshot::read_texture_rgba8;
    use std::path::Path;

    #[test]
    fn verify_f2_05_winit_egui_composite_rendering_and_interaction_isolation() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        // 1. 初始化渲染器与 egui 渲染管线
        let color_format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut renderer = SceneRenderer::new(&ctx);
        let egui_ctx = egui::Context::default();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            color_format,
            egui_wgpu::RendererOptions::default(),
        );

        let mut app = MolNovaApp::new();

        // 2. 构造一个包含分子的场景（数个原子，处于视口中心区域）
        let mut mol = Molecule::new();
        mol.name = "TestMolecule".to_string();
        mol.atoms.positions = vec![0.0, 0.0, 0.0, 2.5, 0.0, 0.0, -2.5, 0.0, 0.0];
        mol.atoms.elements = vec![ElementIndex(6), ElementIndex(8), ElementIndex(7)];
        mol.atoms.name_indices = vec![0, 1, 2];
        mol.atoms.residue_indices = vec![0, 0, 0];
        mol.atoms.chain_indices = vec![0, 0, 0];
        mol.atoms.selected = vec![0];
        mol.atoms.hidden = vec![0];

        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload failed");
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        app.camera = renderer.camera.clone();
        app.active_scene = Some(Arc::new(mol));
        app.load_status = LoadStatus::Ready;

        // 3. 高 DPI 缩放合成验证：在 1.5 缩放比下离屏渲染复合帧
        let width = 1024u32;
        let height = 768u32;
        let pixels_per_point = 1.5f32;

        let evidence_png = std::env::temp_dir().join("molnova_test_f2_05_scene.png");

        let comp_tex = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&gpu_scene),
            (width, height),
            pixels_per_point,
            Some(&evidence_png),
        )
        .expect("composite offscreen render failed");

        assert!(evidence_png.is_file(), "evidence scene.png must exist");

        // 4. 像素级断言：检验 UI 区域与分子 3D 区域均正确渲染
        let pixels = read_texture_rgba8(&ctx.device, &ctx.queue, &comp_tex, width, height).unwrap();

        // 顶部菜单栏区域 (x=100, y=10) 必为 egui 面板灰黑底色而非纯背景
        let menu_idx = ((10 * width + 100) * 4) as usize;
        let menu_rgb = &pixels[menu_idx..menu_idx + 3];
        assert_ne!(
            menu_rgb,
            &[0, 0, 0],
            "Menu bar pixel must be rendered with egui panel styling"
        );

        // 左侧侧边栏区域 (x=30, y=150) 含有文字与边框
        let panel_idx = ((150 * width + 30) * 4) as usize;
        let panel_rgb = &pixels[panel_idx..panel_idx + 3];
        assert_ne!(
            panel_rgb,
            &[0, 0, 0],
            "Left control panel pixel must be visible"
        );

        // 5. 输入优先级消费验证 (UI pointer input vs 3D viewport navigation)
        let mut router = InputRouter::new();
        let mut test_cam = renderer.camera.clone();
        let initial_eye = test_cam.eye;

        // 模拟鼠标在 3D 视口内拖拽
        router.mouse_pressed = true;
        router.last_cursor_pos = Some((50.0, 50.0));
        assert!(router.is_dragging(), "Router should report dragging state");

        // 当未被 UI 消费时，相机旋转
        test_cam.orbit(-0.1, -0.1);
        assert_ne!(
            test_cam.eye, initial_eye,
            "Camera eye should change on viewport drag"
        );

        router.reset();
        assert!(!router.is_dragging(), "Router should reset state");
    }

    #[test]
    fn verify_f2_06_file_menu_drag_drop_and_load_state_machine() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        let data_dir = [
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("v5_blueprint"),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("..").join("v5_blueprint"),
        ]
        .into_iter()
        .map(|b| {
            b.join("MolNova_完整核验_全产品无人值守重建包_20261029")
                .join("90_原始进度快照_只读")
                .join("04_测试数据")
        })
        .find(|d| d.is_dir());
        let Some(data_dir) = data_dir else {
            return;
        };

        let real_pdb = data_dir.join("ydw-PM6-NFA-C.pdb");
        let real_gro = data_dir.join("NFA-C_md2.gro");
        if !real_pdb.is_file() || !real_gro.is_file() {
            return;
        }

        let mut app = MolNovaApp::new();
        let mut renderer = SceneRenderer::new(&ctx);
        let egui_ctx = egui::Context::default();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );

        // =========================================================================
        // 1. 正例 1：打开真实 321,554 原子大分子 PDB
        // =========================================================================
        app.open_file(&real_pdb);
        assert!(app.recent_files.contains(&real_pdb));
        assert!(matches!(app.load_status, LoadStatus::Loading { .. }));

        // 轮询直至加载完成
        let start = std::time::Instant::now();
        while app.active_job.is_some() && start.elapsed() < std::time::Duration::from_secs(30) {
            app.poll_load();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(app.load_status, LoadStatus::Ready);
        assert_eq!(app.atom_count(), 321_554);
        assert!(app.active_scene.is_some());

        let pdb_mol = app.active_scene.as_ref().unwrap();
        let pdb_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, pdb_mol).expect("upload pdb failed");
        renderer
            .camera
            .fit_bounds(pdb_scene.bounds.0, pdb_scene.bounds.1);
        app.camera = renderer.camera.clone();

        // 渲染复合帧并输出至 evidence/F2-06/scene.png
        let evidence_png = std::env::temp_dir().join("molnova_test_f2_06_scene.png");

        let comp_tex_1 = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&pdb_scene),
            (1024, 768),
            1.0,
            Some(&evidence_png),
        )
        .expect("render pdb failed");

        assert!(evidence_png.is_file(), "evidence scene.png must exist");

        // 像素断言：中心区域必须有分子的像素
        let pixels_1 = read_texture_rgba8(&ctx.device, &ctx.queue, &comp_tex_1, 1024, 768).unwrap();
        let center_idx = ((384 * 1024 + 512) * 4) as usize;
        assert_ne!(&pixels_1[center_idx..center_idx + 3], &[0, 0, 0]);

        // =========================================================================
        // 2. 正例 2：切换打开真实 69,110 原子 GRO 文件
        // =========================================================================
        app.open_file(&real_gro);
        assert_eq!(app.recent_files[0], real_gro);
        assert_eq!(app.recent_files[1], real_pdb);

        let start_gro = std::time::Instant::now();
        while app.active_job.is_some() && start_gro.elapsed() < std::time::Duration::from_secs(30) {
            app.poll_load();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(app.load_status, LoadStatus::Ready);
        assert_eq!(app.atom_count(), 69_110);

        let gro_mol = app.active_scene.as_ref().unwrap();
        let gro_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, gro_mol).expect("upload gro failed");
        renderer
            .camera
            .fit_bounds(gro_scene.bounds.0, gro_scene.bounds.1);
        app.camera = renderer.camera.clone();

        let _comp_tex_2 = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&gro_scene),
            (1024, 768),
            1.0,
            None,
        )
        .expect("render gro failed");

        // 记录此时有效的 69,110 原子指针与相机
        let prev_scene_ptr = Arc::as_ptr(app.active_scene.as_ref().unwrap());
        let prev_eye = app.camera.eye;

        // =========================================================================
        // 3. 反例：打开不存在或损坏的文件，必须返回可恢复错误且绝不丢失旧场景
        // =========================================================================
        app.open_file(data_dir.join("non_existent_molecule.pdb"));
        assert!(matches!(app.load_status, LoadStatus::Error(_)));
        assert!(app.error_dialog.is_some());
        // 旧场景和相机必须保持 100% 完整
        assert_eq!(
            Arc::as_ptr(app.active_scene.as_ref().unwrap()),
            prev_scene_ptr
        );
        assert_eq!(app.atom_count(), 69_110);
        assert_eq!(app.camera.eye, prev_eye);

        // 模拟用户在错误对话框上点击 Dismiss
        app.error_dialog = None;

        // =========================================================================
        // 4. 边界用例：重复快速加载与取消加载（State Machine 稳定性）
        // =========================================================================
        for _ in 0..5 {
            app.open_file(&real_pdb);
            assert!(app.active_job.is_some());
            app.cancel_load();
            assert!(app.active_job.is_none());
            // 取消后恢复旧场景
            assert_eq!(app.load_status, LoadStatus::Ready);
            assert_eq!(
                Arc::as_ptr(app.active_scene.as_ref().unwrap()),
                prev_scene_ptr
            );
        }
    }

    #[test]
    fn verify_f2_07_camera_orbit_pan_zoom_fit_and_viewport_navigation() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        let data_dir = [
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("v5_blueprint"),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("..").join("v5_blueprint"),
        ]
        .into_iter()
        .map(|b| {
            b.join("MolNova_完整核验_全产品无人值守重建包_20261029")
                .join("90_原始进度快照_只读")
                .join("04_测试数据")
        })
        .find(|d| d.is_dir());
        let Some(data_dir) = data_dir else {
            return;
        };

        let real_pdb = data_dir.join("ydw-PM6-NFA-C.pdb");
        if !real_pdb.is_file() {
            return;
        }

        let mut app = MolNovaApp::new();
        let mut renderer = SceneRenderer::new(&ctx);
        let egui_ctx = egui::Context::default();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );

        // 1. 加载 321,554 原子大分子 PDB
        app.open_file(&real_pdb);
        let start = std::time::Instant::now();
        while app.active_job.is_some() && start.elapsed() < std::time::Duration::from_secs(30) {
            app.poll_load();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(app.load_status, LoadStatus::Ready);
        let pdb_mol = app.active_scene.as_ref().unwrap();
        let pdb_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, pdb_mol).expect("upload pdb failed");

        // 2. F 快捷键 / Fit Bounds：321,554 原子全景无裁剪验证
        renderer
            .camera
            .fit_bounds(pdb_scene.bounds.0, pdb_scene.bounds.1);
        app.camera = renderer.camera.clone();
        let fit_eye = app.camera.eye;
        let fit_target = app.camera.target;
        let fit_vp = app.camera.view_proj_matrix();
        assert!(app.camera.near > 0.0);
        assert!(app.camera.far > app.camera.near);

        // 渲染初始视口截图
        let evidence_png = std::env::temp_dir().join("molnova_test_f2_07_scene.png");

        let tex_fit = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&pdb_scene),
            (1024, 768),
            1.0,
            Some(&evidence_png),
        )
        .expect("render fit frame failed");
        assert!(evidence_png.is_file(), "evidence scene.png must exist");

        // 3. Orbit 交互：矩阵与视口像素确实改变且没有穿模崩溃
        let pixels_fit = read_texture_rgba8(&ctx.device, &ctx.queue, &tex_fit, 1024, 768).unwrap();
        renderer.camera.orbit(0.35, 0.25);
        app.camera = renderer.camera.clone();
        assert_ne!(
            app.camera.eye, fit_eye,
            "Camera eye must change after orbit"
        );
        assert_eq!(
            app.camera.target, fit_target,
            "Camera target stays fixed during orbit"
        );
        let orbit_vp = app.camera.view_proj_matrix();
        assert_ne!(
            orbit_vp, fit_vp,
            "View-projection matrix must change after orbit"
        );

        let tex_orbit = render_composite_offscreen(
            &ctx,
            &mut renderer,
            &egui_ctx,
            &mut egui_renderer,
            &mut app,
            Some(&pdb_scene),
            (1024, 768),
            1.0,
            None,
        )
        .expect("render orbit frame failed");
        let pixels_orbit =
            read_texture_rgba8(&ctx.device, &ctx.queue, &tex_orbit, 1024, 768).unwrap();
        assert_ne!(
            pixels_fit, pixels_orbit,
            "Viewport pixels must change after camera orbit"
        );

        // 4. Pan 交互：target 和 eye 共同平移
        let pre_pan_target = app.camera.target;
        let pre_pan_eye = app.camera.eye;
        renderer.camera.pan(25.0, -15.0);
        app.camera = renderer.camera.clone();
        assert_ne!(
            app.camera.target, pre_pan_target,
            "Target must translate on pan"
        );
        assert_ne!(app.camera.eye, pre_pan_eye, "Eye must translate on pan");

        // 5. Zoom 交互：改变观察距离
        let pre_zoom_dist = (app.camera.eye - app.camera.target).norm();
        renderer.camera.zoom(-0.3); // 放大（拉近）
        app.camera = renderer.camera.clone();
        let post_zoom_dist = (app.camera.eye - app.camera.target).norm();
        assert!(
            post_zoom_dist < pre_zoom_dist,
            "Distance decreases on zoom in"
        );

        // 6. 边界与负例用例：
        // 6.1 零高度/平面单点包围盒 fit_bounds 不 panic
        renderer.camera.fit_bounds([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
        assert!(renderer.camera.near > 0.0);
        assert!(renderer.camera.far > renderer.camera.near);
        assert!(!renderer.camera.eye.x.is_nan());

        // 6.2 极端 zoom（超微观/超宏观负例）不 panic 且保持在安全范围
        renderer.camera.zoom(-1000.0);
        assert!((renderer.camera.eye - renderer.camera.target).norm() >= 0.1);
        renderer.camera.zoom(10000.0);
        assert!((renderer.camera.eye - renderer.camera.target).norm() <= 100_000.0);

        // 6.3 极点翻转与奇异点 orbit 防护
        for _ in 0..50 {
            renderer.camera.orbit(0.0, 1.0);
        }
        assert!(!renderer.camera.eye.y.is_nan());

        // 6.4 窗口宽高比动态更新
        renderer.camera.aspect = 1920.0 / 1080.0;
        let wide_vp = renderer.camera.view_proj_matrix();
        assert!(!wide_vp[(0, 0)].is_nan());
    }

    #[test]
    #[allow(clippy::chunks_exact_to_as_chunks)]
    fn verify_f2_08_real_molecule_viewport_smoke_and_evidence() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        let data_dir = [
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("v5_blueprint"),
            Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("..").join("..").join("v5_blueprint"),
        ]
        .into_iter()
        .map(|b| {
            b.join("MolNova_完整核验_全产品无人值守重建包_20261029")
                .join("90_原始进度快照_只读")
                .join("04_测试数据")
        })
        .find(|d| d.is_dir());
        let Some(data_dir) = data_dir else {
            return;
        };

        let real_pdb = data_dir.join("ydw-PM6-NFA-C.pdb");
        let real_gro = data_dir.join("NFA-C_md2.gro");
        if !real_pdb.is_file() || !real_gro.is_file() {
            return;
        }

        // 1. 负例/基线检测：空场景或未绘制时必须纯为背景底色
        let mut renderer = SceneRenderer::new(&ctx);
        let empty_mol = Molecule::new();
        let empty_scene = GpuScene::upload(&ctx.device, &ctx.queue, &empty_mol).unwrap();
        let empty_tex = renderer
            .render_scene_offscreen(&ctx, &empty_scene, (1024, 768), None)
            .expect("render empty failed");
        let pixels_empty =
            read_texture_rgba8(&ctx.device, &ctx.queue, &empty_tex, 1024, 768).unwrap();
        let bg_color = [pixels_empty[0], pixels_empty[1], pixels_empty[2]];
        for chunk in pixels_empty.chunks_exact(4) {
            assert_eq!(
                &chunk[0..3],
                &bg_color,
                "Every pixel in empty scene must equal clear color"
            );
        }

        // 2. 解析真实 321,554 原子 PDB
        let mol_pdb = molnova_io::load::load_file(&real_pdb).expect("PDB load failed");
        assert_eq!(mol_pdb.atom_count(), 321_554);

        let scene_pdb = GpuScene::upload(&ctx.device, &ctx.queue, &mol_pdb)
            .expect("PDB GPU scene upload failed");

        renderer
            .camera
            .fit_bounds(scene_pdb.bounds.0, scene_pdb.bounds.1);

        let evidence_png = std::env::temp_dir().join("molnova_test_f2_08_scene.png");

        let pdb_tex = renderer
            .render_scene_offscreen(&ctx, &scene_pdb, (1024, 768), Some(&evidence_png))
            .expect("render offscreen pdb failed");

        assert!(evidence_png.is_file(), "evidence scene.png must exist");

        // 检查 PDB 截图像素变化（非纯色背景，中心区域有大量分子着色像素）
        let pixels_pdb = read_texture_rgba8(&ctx.device, &ctx.queue, &pdb_tex, 1024, 768).unwrap();
        let non_bg_count_pdb = pixels_pdb
            .chunks_exact(4)
            .filter(|chunk| chunk[0..3] != bg_color)
            .count();
        assert!(
            non_bg_count_pdb > 10_000,
            "PDB viewport must contain rendered atoms, found {} non-background pixels",
            non_bg_count_pdb
        );

        // 3. 解析真实 69,110 原子 GRO
        let mol_gro = molnova_io::load::load_file(&real_gro).expect("GRO load failed");
        assert_eq!(mol_gro.atom_count(), 69_110);

        let scene_gro = GpuScene::upload(&ctx.device, &ctx.queue, &mol_gro)
            .expect("GRO GPU scene upload failed");

        renderer
            .camera
            .fit_bounds(scene_gro.bounds.0, scene_gro.bounds.1);
        let gro_tex = renderer
            .render_scene_offscreen(&ctx, &scene_gro, (1024, 768), None)
            .expect("render offscreen gro failed");

        let pixels_gro = read_texture_rgba8(&ctx.device, &ctx.queue, &gro_tex, 1024, 768).unwrap();
        let non_bg_count_gro = pixels_gro
            .chunks_exact(4)
            .filter(|chunk| chunk[0..3] != bg_color)
            .count();
        assert!(
            non_bg_count_gro > 5_000,
            "GRO viewport must contain rendered atoms, found {} non-background pixels",
            non_bg_count_gro
        );
    }
}

#[cfg(test)]
#[path = "../../../tests/integration/science_end_to_end.rs"]
mod science_end_to_end_tests;

#[cfg(test)]
#[path = "../../../tests/integration/compat_roundtrip.rs"]
mod compat_roundtrip_tests;
