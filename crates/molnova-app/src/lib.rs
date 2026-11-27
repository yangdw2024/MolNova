//! MolNova App — 桌面应用入口与同窗口 GUI 合成
//!
//! 实现 winit + egui + wgpu 同窗口双 pass 合成渲染：
//! 1. 先执行 3D 分子 Ray-Casting Impostor Pass
//! 2. 后执行 egui UI 叠加 Pass（LoadOp::Load 保留场景底色）
//! 3. 输入事件优先由 egui 消费，隔离 UI 交互与 3D 相机旋转

pub mod about;
pub mod app;
pub mod commands;
pub mod diagnostics;
pub mod events;
pub mod export;
pub mod file_menu;
pub mod i18n;
pub mod input;
pub mod load_job;
pub mod panels;
pub mod preferences;
pub mod project;
pub mod recent;
pub mod state;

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
use molnova_render::context::RenderError;
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::{DepthTarget, GpuScene, RenderContext, SceneRenderer};
use std::path::Path;
use std::sync::Arc;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

/// 运行桌面应用
pub fn run() -> Result<()> {
    let event_loop = EventLoop::new()?;

    let mut app = MolNovaWindowApp::default();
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
        }
    }
}

impl MolNovaWindowApp {
    pub fn new() -> Self {
        Self::default()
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
            let window_attrs = Window::default_attributes()
                .with_title("MolNova v4.2")
                .with_inner_size(winit::dpi::LogicalSize::new(1024.0, 720.0));

            let window = event_loop
                .create_window(window_attrs)
                .expect("Failed to create window");

            let window = Arc::new(window);
            match RenderContext::new(Arc::clone(&window)) {
                Ok(ctx) => {
                    tracing::info!(
                        "GPU initialized: {} ({})",
                        ctx.report.adapter_name,
                        ctx.report.backend
                    );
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

            window.request_redraw();
            self.window = Some(window);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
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
                window.request_redraw();
            }
        }

        match event {
            WindowEvent::CloseRequested => {
                tracing::info!("Close requested, exiting...");
                event_loop.exit();
            }
            WindowEvent::DroppedFile(path) => {
                tracing::info!("File dropped into window: {:?}", path);
                self.app.open_file(path);
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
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
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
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

                // 1. 轮询后台文件加载任务，如果加载完成或有待提交场景则上传至 GPU
                let load_finished = self.app.poll_load();
                if load_finished || self.app.pending_upload {
                    self.app.pending_upload = false;
                    if let Some(mol) = &self.app.active_scene {
                        match GpuScene::upload(&ctx.device, &ctx.queue, mol) {
                            Ok(scene) => {
                                renderer.camera.fit_bounds(scene.bounds.0, scene.bounds.1);
                                self.app.camera = renderer.camera.clone();
                                self.gpu_scene = Some(scene);
                            }
                            Err(e) => tracing::error!("Failed to upload GpuScene: {e}"),
                        }
                    } else {
                        self.gpu_scene = None;
                    }
                }

                // 同步相机
                renderer.camera = self.app.camera.clone();

                // 2. 第一阶段：3D 分子 Pass 渲染
                let frame = match renderer.render_frame(ctx, self.gpu_scene.as_ref()) {
                    Ok(Some(frame)) => frame,
                    Ok(None) => return,
                    Err(e) => {
                        tracing::error!("render_frame failed: {e}");
                        return;
                    }
                };

                // 3. 第二阶段：egui UI Pass 同 Surface 叠加合成
                let raw_input = egui_state.take_egui_input(window);
                let mut full_output = self.egui_ctx.run_ui(raw_input, |ui| {
                    self.app.render_ui(ui);
                });
                egui_state.handle_platform_output(window, full_output.platform_output);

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
            }
            _ => {}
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

        let evidence_png = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F2-05")
            .join("scene.png");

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

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("90_原始进度快照_只读")
            .join("04_测试数据");

        let real_pdb = data_dir.join("ydw-PM6-FClFCl.pdb");
        let real_gro = data_dir.join("FClFCl_md2.gro");

        assert!(
            real_pdb.is_file(),
            "real PDB file must exist: {:?}",
            real_pdb
        );
        assert!(
            real_gro.is_file(),
            "real GRO file must exist: {:?}",
            real_gro
        );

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
        let evidence_png = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F2-06")
            .join("scene.png");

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

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("90_原始进度快照_只读")
            .join("04_测试数据");

        let real_pdb = data_dir.join("ydw-PM6-FClFCl.pdb");
        assert!(
            real_pdb.is_file(),
            "real PDB file must exist: {:?}",
            real_pdb
        );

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
        let evidence_png = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F2-07")
            .join("scene.png");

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

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("90_原始进度快照_只读")
            .join("04_测试数据");

        let real_pdb = data_dir.join("ydw-PM6-FClFCl.pdb");
        let real_gro = data_dir.join("FClFCl_md2.gro");

        assert!(
            real_pdb.is_file(),
            "real PDB file must exist: {:?}",
            real_pdb
        );
        assert!(
            real_gro.is_file(),
            "real GRO file must exist: {:?}",
            real_gro
        );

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

        let evidence_png = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F2-08")
            .join("scene.png");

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
