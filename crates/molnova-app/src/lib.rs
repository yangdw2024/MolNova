//! MolNova App — 桌面应用入口与同窗口 GUI 合成
//!
//! 实现 winit + egui + wgpu 同窗口双 pass 合成渲染：
//! 1. 先执行 3D 分子 Ray-Casting Impostor Pass
//! 2. 后执行 egui UI 叠加 Pass（LoadOp::Load 保留场景底色）
//! 3. 输入事件优先由 egui 消费，隔离 UI 交互与 3D 相机旋转

pub mod about;
pub mod analysis;
pub mod analysis_compute;
pub mod analysis_studio;
pub mod app;
pub mod commands;
pub mod components;
pub mod diagnostics;
pub mod events;
pub mod export;
pub mod export_formats;
pub mod explorer;
pub mod explorer_hud;
pub mod explorer_physics;
pub mod export_studio;
#[cfg(not(target_arch = "wasm32"))]
pub mod gamepad;
pub mod file_menu;
pub mod i18n;
pub mod input;
pub mod layers;
pub mod load_job;
pub mod mcp;
pub mod models;
pub mod molviewspec;
pub mod native_dialog;
pub mod panels;
pub mod periodic_table;
pub mod plotting;
pub mod preferences;
pub mod project;
pub mod publication_overlay;
pub mod qc_multiwfn;
pub mod qc_studio;
pub mod recent;
pub mod render_job;
pub mod scene_contract;
pub mod state;
pub mod theme;
pub mod video_export;
pub mod vmd_tcl;
pub mod vmd_tcl_flow;
pub mod workflows;
pub mod analysis_studio_tabs;
pub mod state_presets;
pub mod ui_sidebar;
pub mod ui_top_bar;
pub mod window_dialogs;
pub mod window_export;
#[cfg(test)]
mod window_tests;
pub use window_export::render_composite_offscreen;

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
use molnova_render::{GpuScene, RenderContext, SceneRenderer};
use std::path::PathBuf;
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
    /// Cached WGSL compute path-tracer pipeline (avoids shader recompilation on repeat GUI exports).
    pub pathtracer_pipeline: Option<molnova_render::pathtracer::PathTracerPipeline>,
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
            pathtracer_pipeline: None,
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
                self.process_pending_file_dialogs();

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
                let has_multi_models = self.app.models.models.len() > 1;
                renderer.config.multi_layer_baked = use_layer_compiler || has_multi_models;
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

                        let upload_res = if has_multi_models {
                            renderer.set_cartoon_mesh(None);
                            let (gpu_atoms, cyl_instances, line_vertices) =
                                self.app.models.compile_visible_models_cpu(
                                    &active_layers,
                                    &self.app.custom_colors,
                                    sel_opt,
                                    &self.app.selection_panel.hidden_atoms,
                                    &self.app.soft_deleted_atoms,
                                    self.app.hide_hydrogens,
                                );
                            GpuScene::upload_atoms(&ctx.device, &ctx.queue, &gpu_atoms).map(
                                |scene| {
                                    let bonds = GpuBondBuffer::from_raw_parts(
                                        &ctx.device,
                                        &cyl_instances,
                                        &line_vertices,
                                    );
                                    (scene, bonds)
                                },
                            )
                        } else if use_layer_compiler {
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
                    if self.app.show_crystal_polyhedra || self.app.show_miller_plane {
                        self.app.pending_volume_rebuild = true;
                    }
                }

                // 重建 GPU 体数据等值面与晶体学叠加网格（轨道/ESP/RDG + 配位多面体 + 密勒晶面）
                if self.app.pending_volume_rebuild {
                    self.app.pending_volume_rebuild = false;
                    self.gpu_volume = crate::window_export::build_overlay_cpu_mesh(&mut self.app, None)
                        .and_then(|m| molnova_render::volume::GpuVolumeMesh::from_cpu_mesh(&ctx.device, &m));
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

                // Drop mutable sub-field borrows, process pending exports & explorer presets, then re-borrow for frame pass
                let _ = (window, ctx, renderer, egui_state, egui_renderer);
                self.process_pending_exports_and_presets();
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

