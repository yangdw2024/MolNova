//! Render Context — 真实 wgpu 30 GPU 设备探测、Surface 与设备生命周期管理

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
use thiserror::Error;
use winit::window::Window;

/// 渲染错误
#[derive(Error, Debug)]
pub enum RenderError {
    #[error("No suitable GPU adapter found")]
    NoAdapter,

    #[error("Device request failed: {0}")]
    DeviceRequest(String),

    #[error("Surface creation failed: {0}")]
    Surface(String),

    #[error("Surface lost or outdated: {0}")]
    SurfaceNeedsReconfigure(String),

    #[error("Pipeline error: {0}")]
    Pipeline(String),
}

/// 零依赖阻塞 Future 执行器（用于同步初始化 wgpu adapter/device）
pub(crate) fn block_on<F: Future>(mut fut: F) -> F::Output {
    unsafe fn clone(_: *const ()) -> RawWaker {
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    unsafe fn wake(_: *const ()) {}
    unsafe fn wake_by_ref(_: *const ()) {}
    unsafe fn drop(_: *const ()) {}
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, wake, wake_by_ref, drop);

    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut cx = Context::from_waker(&waker);
    let mut fut = unsafe { Pin::new_unchecked(&mut fut) };
    loop {
        match fut.as_mut().poll(&mut cx) {
            Poll::Ready(val) => return val,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

/// GPU 层级
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuTier {
    Discrete,
    Integrated,
    Software,
}

impl GpuTier {
    pub fn supports_hundred_million(&self) -> bool {
        matches!(self, GpuTier::Discrete)
    }

    pub fn max_atoms_recommended(&self) -> u64 {
        match self {
            GpuTier::Discrete => 10_000,
            GpuTier::Integrated => 1_000,
            GpuTier::Software => 100,
        }
    }
}

/// 真实 GPU 设备能力报告
#[derive(Debug, Clone)]
pub struct DeviceReport {
    pub adapter_name: String,
    pub backend: String,
    pub device_type: String,
    pub driver: String,
    pub driver_info: String,
    pub vendor: u32,
    pub device_id: u32,
    pub max_buffer_size: u64,
    pub max_storage_binding: u64,
    pub max_texture_dimension_2d: u32,
    pub gpu_tier: GpuTier,
    pub features: Vec<String>,
    pub limits_summary: String,
}

impl DeviceReport {
    /// 从真实 `wgpu::Adapter` 枚举能力与限制（绝不伪造 Unknown/u64::MAX）
    pub fn from_adapter(adapter: &wgpu::Adapter) -> Self {
        let info = adapter.get_info();
        let limits = adapter.limits();
        let adapter_features = adapter.features();

        let gpu_tier = match info.device_type {
            wgpu::DeviceType::DiscreteGpu => GpuTier::Discrete,
            wgpu::DeviceType::IntegratedGpu => GpuTier::Integrated,
            _ => GpuTier::Software,
        };

        let mut features = Vec::new();
        for (flag, name) in [
            (wgpu::Features::IMMEDIATES, "IMMEDIATES"),
            (
                wgpu::Features::MULTI_DRAW_INDIRECT_COUNT,
                "MULTI_DRAW_INDIRECT_COUNT",
            ),
            (wgpu::Features::TIMESTAMP_QUERY, "TIMESTAMP_QUERY"),
            (wgpu::Features::FLOAT32_FILTERABLE, "FLOAT32_FILTERABLE"),
            (wgpu::Features::BGRA8UNORM_STORAGE, "BGRA8UNORM_STORAGE"),
        ] {
            if adapter_features.contains(flag) {
                features.push(name.to_string());
            }
        }

        let limits_summary = format!(
            "max_buffer={}MiB, max_storage_binding={}MiB, max_tex_2d={}",
            limits.max_buffer_size / (1024 * 1024),
            limits.max_storage_buffer_binding_size / (1024 * 1024),
            limits.max_texture_dimension_2d
        );

        Self {
            adapter_name: info.name,
            backend: format!("{:?}", info.backend),
            device_type: format!("{:?}", info.device_type),
            driver: info.driver,
            driver_info: info.driver_info,
            vendor: info.vendor,
            device_id: info.device,
            max_buffer_size: limits.max_buffer_size,
            max_storage_binding: limits.max_storage_buffer_binding_size,
            max_texture_dimension_2d: limits.max_texture_dimension_2d,
            gpu_tier,
            features,
            limits_summary,
        }
    }

    pub fn to_json_value(&self) -> serde_json::Value {
        serde_json::json!({
            "adapter": self.adapter_name,
            "backend": self.backend,
            "device_type": self.device_type,
            "driver": self.driver,
            "driver_info": self.driver_info,
            "vendor": self.vendor,
            "device_id": self.device_id,
            "gpu_tier": format!("{:?}", self.gpu_tier),
            "max_buffer_size": self.max_buffer_size,
            "max_storage_binding": self.max_storage_binding,
            "max_texture_dimension_2d": self.max_texture_dimension_2d,
            "features": self.features,
            "limits": self.limits_summary,
        })
    }

    pub fn to_json(&self) -> String {
        self.to_json_value().to_string()
    }
}

/// 探测系统默认图形适配器并返回结构化设备能力报告（P0-05 契约方法）
pub fn probe_adapter() -> Result<DeviceReport, RenderError> {
    let ctx = RenderContext::probe_headless()?;
    Ok(ctx.report)
}

/// 真实 wgpu 渲染上下文（持有 Window 生命期、Surface、Adapter、Device、Queue）
pub struct RenderContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: Option<wgpu::Surface<'static>>,
    pub config: Option<wgpu::SurfaceConfiguration>,
    pub window: Option<Arc<Window>>,
    pub report: DeviceReport,
    pub is_minimized: bool,
}

impl RenderContext {
    /// 真实窗口表面初始化（wgpu::Instance -> Surface -> Adapter -> Device/Queue -> SurfaceConfiguration）
    pub fn new(window: Arc<Window>) -> Result<Self, RenderError> {
        let backends = wgpu::Backends::DX12 | wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        let surface = instance
            .create_surface(Arc::clone(&window))
            .map_err(|e| RenderError::Surface(e.to_string()))?;

        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|_| RenderError::NoAdapter)?;

        let report = DeviceReport::from_adapter(&adapter);
        let adapter_limits = adapter.limits();

        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("MolNova Main Device"),
            required_features: wgpu::Features::empty(),
            required_limits: adapter_limits,
            memory_hints: wgpu::MemoryHints::Performance,
            ..Default::default()
        }))
        .map_err(|e| RenderError::DeviceRequest(e.to_string()))?;

        let caps = surface.get_capabilities(&adapter);
        if caps.formats.is_empty() {
            return Err(RenderError::Surface(
                "adapter surface returned zero supported formats".to_string(),
            ));
        }

        let size = window.inner_size();
        let is_minimized = size.width == 0 || size.height == 0;
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or_else(|| RenderError::Surface("no default surface config".to_string()))?;
        config.format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        config.present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            wgpu::PresentMode::Fifo
        } else {
            caps.present_modes[0]
        };
        config.alpha_mode = caps.alpha_modes[0];

        if !is_minimized {
            surface.configure(&device, &config);
        }

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            surface: Some(surface),
            config: Some(config),
            window: Some(window),
            report,
            is_minimized,
        })
    }

    /// 无窗口探测真实 GPU Adapter 与 Device（用于 CLI `--diagnose-json` 与无头渲染）
    pub fn probe_headless() -> Result<Self, RenderError> {
        let backends = wgpu::Backends::DX12 | wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|_| RenderError::NoAdapter)?;

        let report = DeviceReport::from_adapter(&adapter);
        let adapter_limits = adapter.limits();

        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("MolNova Headless Device"),
            required_features: wgpu::Features::empty(),
            required_limits: adapter_limits,
            memory_hints: wgpu::MemoryHints::Performance,
            ..Default::default()
        }))
        .map_err(|e| RenderError::DeviceRequest(e.to_string()))?;

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            surface: None,
            config: None,
            window: None,
            report,
            is_minimized: false,
        })
    }

    /// 兼容旧名：真实探测（无适配器则返回 `Err(RenderError::NoAdapter)`）
    pub fn probe() -> Result<Self, RenderError> {
        Self::probe_headless()
    }

    /// 处理窗口大小变更（0x0 最小化安全跳过 configure，恢复非零后重建）
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            self.is_minimized = true;
            return;
        }
        self.is_minimized = false;
        if let (Some(surface), Some(config)) = (&self.surface, &mut self.config) {
            config.width = width;
            config.height = height;
            surface.configure(&self.device, config);
        }
    }

    /// 重新配置 Surface（用于 Surface::Lost / Outdated 恢复）
    pub fn reconfigure_surface(&self) {
        if self.is_minimized {
            return;
        }
        if let (Some(surface), Some(config)) = (&self.surface, &self.config) {
            surface.configure(&self.device, config);
        }
    }

    pub fn surface_format(&self) -> wgpu::TextureFormat {
        self.config
            .as_ref()
            .map(|c| c.format)
            .unwrap_or(wgpu::TextureFormat::Bgra8UnormSrgb)
    }

    pub fn supports(&self, feature: &str) -> bool {
        self.report.features.iter().any(|f| f == feature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_f2_01_real_gpu_probe_and_no_fake_unknown() {
        match RenderContext::probe_headless() {
            Ok(mut ctx) => {
                assert_ne!(ctx.report.backend, "Unknown");
                assert!(!ctx.report.adapter_name.contains("Unknown"));
                assert_ne!(ctx.report.max_buffer_size, u64::MAX);
                assert!(ctx.report.max_buffer_size > 0);
                assert!(ctx.report.max_storage_binding > 0);

                // resize(0, 0) 与恢复边界不得 panic
                ctx.resize(0, 0);
                assert!(ctx.is_minimized);
                ctx.resize(1280, 720);
                assert!(!ctx.is_minimized);

                // 真实 GPU 离屏 ClearPass 验证
                let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("F2-01 Probe Texture"),
                    size: wgpu::Extent3d {
                        width: 800,
                        height: 600,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                });
                let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
                let mut encoder = ctx
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
                {
                    let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("F2-01 Clear Pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color {
                                    r: 0.08,
                                    g: 0.12,
                                    b: 0.18,
                                    a: 1.0,
                                }),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                }
                ctx.queue.submit(Some(encoder.finish()));
                let out_png = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join("..")
                    .join("target")
                    .join("f2_01_scene.png");
                crate::screenshot::save_texture_rgba8_png(
                    &ctx.device,
                    &ctx.queue,
                    &tex,
                    800,
                    600,
                    &out_png,
                )
                .unwrap();
                assert!(out_png.is_file());
            }
            Err(RenderError::NoAdapter) => {
                // 若环境无 GPU，必须返回结构化 NoAdapter，而不是伪造成功
            }
            Err(other) => {
                panic!("unexpected error variant: {other}");
            }
        }
    }
}
