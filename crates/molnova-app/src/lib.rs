//! MolNova App — 桌面应用入口
//!
//! P0-07: 最小 Windows 窗口
//! P0-08: wgpu 初始化和 GPU 探测

pub mod app;
pub mod diagnostics;
pub mod load_job;

pub use app::{LoadStatus, MolNovaApp};
pub use diagnostics::{DiagnosticEntry, Diagnostics, Level};
pub use load_job::{LoadJob, LoadJobPoll};

use anyhow::Result;
use molnova_render::{RenderContext, SceneRenderer};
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
#[derive(Default)]
struct MolNovaWindowApp {
    window: Option<Arc<Window>>,
    render_ctx: Option<RenderContext>,
    renderer: Option<SceneRenderer>,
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
                    let renderer = SceneRenderer::new(&ctx);
                    self.render_ctx = Some(ctx);
                    self.renderer = Some(renderer);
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
        match event {
            WindowEvent::CloseRequested => {
                tracing::info!("Close requested, exiting...");
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let (Some(ctx), Some(renderer)) = (&mut self.render_ctx, &mut self.renderer) {
                    renderer.resize(ctx, size.width, size.height);
                }
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested => {
                if let (Some(ctx), Some(renderer)) = (&mut self.render_ctx, &mut self.renderer)
                    && let Err(e) = renderer.render_clear_frame(ctx)
                {
                    tracing::error!("Render error: {}", e);
                }
            }
            _ => {}
        }
    }
}
