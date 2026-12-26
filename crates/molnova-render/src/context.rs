//! Render Context — 真实 wgpu 30 GPU 设备探测、Surface 与设备生命周期管理

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
use thiserror::Error;
use winit::window::Window;

/// 进程级 GPU 实例/设备初始化互斥锁，防止多线程并发探测在 Linux Mesa Lavapipe / Vulkan ICD 中触发竞态崩溃，
/// 并供进程级内存预算测试在采样窗口内阻塞并发 GPU 驱动分配抖动。
static GPU_INIT_LOCK: Mutex<()> = Mutex::new(());

/// 获取进程级 GPU 初始化互斥锁守卫
pub fn lock_gpu_init() -> std::sync::MutexGuard<'static, ()> {
    GPU_INIT_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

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

/// GPU 设备与表面健康状态（P7-03 Device Lost 与降级恢复契约）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceHealth {
    Healthy,
    SurfaceOutdated,
    DeviceLost { reason: String },
    FallbackDegraded { reason: String },
}

/// GPU 窗口与设备生命周期事件日志（记录驱动错误、resize、最小化、DPI 切换与恢复计数）
#[derive(Debug, Clone, Default)]
pub struct GpuLifecycleLog {
    pub resize_events: u64,
    pub minimize_events: u64,
    pub dpi_changes: u64,
    pub surface_reconfigures: u64,
    pub device_lost_recoveries: u64,
    pub driver_errors: Vec<String>,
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
    pub dpi_scale: f32,
    pub health: DeviceHealth,
    pub lifecycle_log: GpuLifecycleLog,
}

impl RenderContext {
    /// 真实窗口表面初始化（wgpu::Instance -> Surface -> Adapter -> Device/Queue -> SurfaceConfiguration）
    pub fn new(window: Arc<Window>) -> Result<Self, RenderError> {
        let _init_guard = GPU_INIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let backends = wgpu::Backends::DX12 | wgpu::Backends::VULKAN | wgpu::Backends::METAL;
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
            dpi_scale: 1.0,
            health: DeviceHealth::Healthy,
            lifecycle_log: GpuLifecycleLog::default(),
        })
    }

    /// 无窗口探测真实 GPU Adapter 与 Device（用于 CLI `--diagnose-json` 与无头渲染）
    pub fn probe_headless() -> Result<Self, RenderError> {
        let _init_guard = GPU_INIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let backends = wgpu::Backends::DX12 | wgpu::Backends::VULKAN | wgpu::Backends::METAL;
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
            dpi_scale: 1.0,
            health: DeviceHealth::Healthy,
            lifecycle_log: GpuLifecycleLog::default(),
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
            self.lifecycle_log.minimize_events += 1;
            return;
        }
        self.is_minimized = false;
        self.lifecycle_log.resize_events += 1;
        if let (Some(surface), Some(config)) = (&self.surface, &mut self.config) {
            config.width = width;
            config.height = height;
            surface.configure(&self.device, config);
            self.lifecycle_log.surface_reconfigures += 1;
        }
    }

    /// 响应 Windows 多屏/DPI 缩放切换（100% / 125% / 200%），夹紧非法值防止 NaN/0 除
    pub fn set_dpi_scale(&mut self, scale: f32) -> f32 {
        let clamped = if scale.is_finite() {
            scale.clamp(0.5, 4.0)
        } else {
            1.0
        };
        if (clamped - self.dpi_scale).abs() > 1e-4 {
            self.dpi_scale = clamped;
            self.lifecycle_log.dpi_changes += 1;
        }
        self.dpi_scale
    }

    /// 显式释放 Surface（保证窗口关闭或设备丢失前绝无悬空 Surface 句柄）
    pub fn release_surface(&mut self) {
        self.surface = None;
        self.config = None;
    }

    /// 处理 Surface 错误（Outdated/Lost 尝试重配，OOM/DeviceLost 触发设备丢失降级）
    pub fn handle_surface_error(&mut self, err_msg: &str) -> DeviceHealth {
        self.lifecycle_log
            .driver_errors
            .push(format!("surface_error: {err_msg}"));
        let lower = err_msg.to_ascii_lowercase();
        if lower.contains("lost") || lower.contains("outdated") {
            self.health = DeviceHealth::SurfaceOutdated;
            self.reconfigure_surface();
            if self.surface.is_some() {
                self.health = DeviceHealth::Healthy;
            }
        } else {
            self.health = DeviceHealth::DeviceLost {
                reason: err_msg.to_string(),
            };
        }
        self.health.clone()
    }

    /// 处理 GPU Device Lost (如 Windows TDR / 驱动重置)：清理悬空 Surface、记录驱动日志并安全重建或降级
    pub fn handle_device_lost(
        &mut self,
        reason: impl Into<String>,
    ) -> Result<DeviceHealth, RenderError> {
        let reason_str = reason.into();
        self.lifecycle_log
            .driver_errors
            .push(format!("device_lost: {reason_str}"));
        self.release_surface();
        self.health = DeviceHealth::DeviceLost {
            reason: reason_str.clone(),
        };

        // 尝试重新探测并重建安全设备上下文以返回可用 GUI 或降级状态
        match Self::probe_headless() {
            Ok(fresh) => {
                self.instance = fresh.instance;
                self.adapter = fresh.adapter;
                self.device = fresh.device;
                self.queue = fresh.queue;
                self.report = fresh.report;
                self.lifecycle_log.device_lost_recoveries += 1;
                self.health = DeviceHealth::FallbackDegraded {
                    reason: format!("Recovered after device lost ({reason_str})"),
                };
                Ok(self.health.clone())
            }
            Err(e) => {
                self.lifecycle_log
                    .driver_errors
                    .push(format!("device_lost_recovery_failed: {e}"));
                Err(e)
            }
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

    #[test]
    fn verify_p7_03_100x_resize_minimize_dpi_switch_and_device_lost_recovery() {
        use crate::{GpuScene, RepresentationMode, SceneRenderer};
        use molnova_core::atom::ElementIndex;
        use molnova_core::molecule::Molecule;

        let mut ctx = RenderContext::probe_headless().expect("Windows GPU headless context");
        let mut renderer = SceneRenderer::new(&ctx);

        // 构造轻量场景用于高频表示切换与离屏渲染压力回归
        let mut mol = Molecule::new();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "STR");
        let nm = mol.atom_names.intern("C");
        for i in 0..128usize {
            mol.atoms.positions.extend_from_slice(&[
                (i % 16) as f64 * 1.6,
                (i / 16) as f64 * 1.6,
                0.0,
            ]);
            mol.atoms.elements.push(ElementIndex(6));
            mol.atoms.name_indices.push(nm);
            mol.atoms.residue_indices.push(rs);
            mol.atoms.chain_indices.push(ch);
        }
        let gpu_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload stress scene");
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);

        let sizes = [
            (1024u32, 768u32),
            (1280, 720),
            (1440, 900),
            (1920, 1080),
            (0, 0), // minimize
            (1600, 900),
        ];
        let dpis = [1.0f32, 1.25, 1.5, 2.0];
        let reps = [
            RepresentationMode::BallStick,
            RepresentationMode::Vdw,
            RepresentationMode::Line,
            RepresentationMode::Points,
        ];

        // 1. 120 次高频 resize / minimize / DPI 切换 / 表示切换循环，零崩溃且资源尺寸始终一致
        for cycle in 0..120usize {
            let (w, h) = sizes[cycle % sizes.len()];
            let dpi = dpis[cycle % dpis.len()];
            let rep = reps[cycle % reps.len()];

            ctx.set_dpi_scale(dpi);
            renderer.resize(&mut ctx, w, h);
            renderer.set_representation(rep);

            if w > 0 && h > 0 && cycle % 15 == 0 {
                renderer.sync_camera_uniforms(&ctx.queue);
                let _tex = renderer
                    .render_scene_offscreen(&ctx, &gpu_scene, (w.min(640), h.min(360)), None)
                    .expect("offscreen render during 120x stress cycle");
            }
        }
        // 最终恢复到 1280x720
        renderer.resize(&mut ctx, 1280, 720);
        assert!(!ctx.is_minimized);
        assert_eq!(renderer.viewport_size, (1280, 720));
        assert!(ctx.lifecycle_log.resize_events >= 100);
        assert!(ctx.lifecycle_log.minimize_events >= 20);
        assert!(ctx.lifecycle_log.dpi_changes >= 20);
        assert!(ctx.lifecycle_log.driver_errors.is_empty());

        // 2. 边界：非法 DPI（NaN / 负值 / 超大值）安全夹紧不 panic
        assert_eq!(ctx.set_dpi_scale(f32::NAN), 1.0);
        assert_eq!(ctx.set_dpi_scale(-3.0), 0.5);
        assert_eq!(ctx.set_dpi_scale(50.0), 4.0);

        // 3. 反例/故障注入：模拟 GPU Device Lost (TDR) -> 无悬空 surface、记录驱动日志并安全降级恢复
        let recovered = ctx
            .handle_device_lost("Simulated VK_ERROR_DEVICE_LOST (Windows TDR)")
            .expect("Device Lost must degrade/recover cleanly");
        assert!(matches!(recovered, DeviceHealth::FallbackDegraded { .. }));
        assert!(
            ctx.surface.is_none(),
            "surface must not dangle after device lost"
        );
        assert_eq!(ctx.lifecycle_log.device_lost_recoveries, 1);
        assert!(!ctx.lifecycle_log.driver_errors.is_empty());

        // 验证恢复后的设备可继续安全执行真实离屏渲染
        let mut recovered_renderer = SceneRenderer::new(&ctx);
        let recovered_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol)
            .expect("re-upload scene on recovered GPU device");
        recovered_renderer
            .camera
            .fit_bounds(recovered_scene.bounds.0, recovered_scene.bounds.1);
        recovered_renderer.sync_camera_uniforms(&ctx.queue);
        let _tex = recovered_renderer
            .render_scene_offscreen(&ctx, &recovered_scene, (640, 360), None)
            .expect("render must succeed on recovered device");
    }
}
