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
    gpu_info: Option<String>,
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
            tracing::info!("Window created: {}x{}", 1024, 720);

            // P0-08: 初始化 wgpu GPU 探测
            match probe_gpu() {
                Ok(info) => {
                    tracing::info!("GPU detected: {}", info);
                    self.gpu_info = Some(info);
                }
                Err(e) => {
                    tracing::warn!("GPU probe failed: {}", e);
                    self.gpu_info = Some(format!("GPU probe failed: {}", e));
                }
            }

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
                tracing::debug!("Window resized: {}x{}", size.width, size.height);
            }
            WindowEvent::RedrawRequested => {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            _ => {}
        }
    }
}

/// P0-08/F2-01: 真实探测 GPU 设备
fn probe_gpu() -> Result<String> {
    let ctx = molnova_render::RenderContext::probe_headless()
        .map_err(|e| anyhow::anyhow!("GPU probe failed: {e}"))?;
    Ok(ctx.report.to_json())
}
