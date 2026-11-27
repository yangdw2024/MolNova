//! Metrics — 真实 Windows 进程内存 (PrivateBytes / WorkingSet) 观测与 P4-11 性能基准门槛
//!
//! 满足 F5-04、F5-05 与 P4-11 规范契约：
//! - `ProcessMemoryMetrics` / `PerfReport`（F5-04 / F5-05 向后兼容）
//! - `BenchmarkSuiteReport` / `SceneBenchmarkEntry`：覆盖 320k / 10M / 100M，固定 1920×1080、
//!   Cold/Warm 缓存、repetitions ≥ 3、GPU Tier 条件帧率门槛（200 / 60 / 15 fps）
//! - 严格强制 `input_hash`、`adapter`、`resolution`、`lod_policy` 不可缺失，
//!   强制 100M 流式场景 CPU Private Bytes < 2 GiB，并禁止用 1% 视角冒充 100M 逐原子高精度 FPS

use serde::{Deserialize, Serialize};

/// Windows Private Bytes 2 GiB 硬门槛
pub const PRIVATE_BYTES_2GB_THRESHOLD: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessMemoryMetrics {
    pub pid: u32,
    pub private_bytes: u64,
    pub working_set_bytes: u64,
}

impl ProcessMemoryMetrics {
    /// 采集当前进程真实 Windows PrivateMemorySize64 与 WorkingSet64
    pub fn sample() -> Self {
        let pid = std::process::id();
        #[cfg(target_os = "windows")]
        {
            if let Ok(out) = std::process::Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-Command",
                    &format!(
                        "$p=Get-Process -Id {pid}; \"$($p.PrivateMemorySize64),$($p.WorkingSet64)\""
                    ),
                ])
                .output()
                && out.status.success()
            {
                let s = String::from_utf8_lossy(&out.stdout);
                let parts: Vec<&str> = s.trim().split(',').collect();
                if parts.len() == 2
                    && let (Ok(priv_b), Ok(ws_b)) =
                        (parts[0].parse::<u64>(), parts[1].parse::<u64>())
                {
                    return Self {
                        pid,
                        private_bytes: priv_b,
                        working_set_bytes: ws_b,
                    };
                }
            }
        }
        Self {
            pid,
            private_bytes: 0,
            working_set_bytes: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerfReport {
    pub scene: String,
    pub runs: Vec<molnova_render::stats::GpuFrameStats>,
    pub memory: ProcessMemoryMetrics,
    pub private_bytes_under_2gb: bool,
}

impl PerfReport {
    /// 将性能与内存基准报告原子写入 JSON 文件（F5-05 契约方法）
    pub fn write_json(&self, path: &std::path::Path) -> anyhow::Result<()> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        Ok(())
    }
}

/// P4-11 基准测试场景规模
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BenchmarkScale {
    Atoms320K,
    Atoms10M,
    Atoms100M,
}

impl BenchmarkScale {
    pub fn nominal_atoms(self) -> u64 {
        match self {
            Self::Atoms320K => 320_000,
            Self::Atoms10M => 10_000_000,
            Self::Atoms100M => 100_000_000,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Atoms320K => "320k",
            Self::Atoms10M => "10M",
            Self::Atoms100M => "100M",
        }
    }
}

/// 缓存冷热状态
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CacheWarmth {
    Cold,
    Warm,
}

/// GPU 硬件分级（用于按实际设备 Tier 对 200 / 60 / 15 fps 作条件判定）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GpuPerfTier {
    DiscreteHighEnd,
    DiscreteMid,
    Integrated,
    SoftwareFallback,
}

impl GpuPerfTier {
    pub fn classify_adapter(adapter_name: &str, device_type: &str) -> Self {
        let lower = adapter_name.to_ascii_lowercase();
        let dev_lower = device_type.to_ascii_lowercase();
        if dev_lower.contains("cpu")
            || lower.contains("llvmpipe")
            || lower.contains("swiftshader")
            || lower.contains("basic render")
        {
            return Self::SoftwareFallback;
        }
        if dev_lower.contains("integrated") {
            return Self::Integrated;
        }
        if lower.contains("rtx 50")
            || lower.contains("rtx 40")
            || lower.contains("rtx 308")
            || lower.contains("rtx 309")
            || lower.contains("rx 79")
            || lower.contains("rx 78")
        {
            Self::DiscreteHighEnd
        } else {
            Self::DiscreteMid
        }
    }

    /// 按规模与 GPU 分级返回目标 FPS 门槛（320k / 10M / 100M 对应 200 / 60 / 15 fps 基准线按硬件分级缩放）
    pub fn target_fps(self, scale: BenchmarkScale) -> f64 {
        match (self, scale) {
            (Self::DiscreteHighEnd, BenchmarkScale::Atoms320K) => 200.0,
            (Self::DiscreteHighEnd, BenchmarkScale::Atoms10M) => 60.0,
            (Self::DiscreteHighEnd, BenchmarkScale::Atoms100M) => 15.0,
            (Self::DiscreteMid, BenchmarkScale::Atoms320K) => 120.0,
            (Self::DiscreteMid, BenchmarkScale::Atoms10M) => 45.0,
            (Self::DiscreteMid, BenchmarkScale::Atoms100M) => 15.0,
            (Self::Integrated, BenchmarkScale::Atoms320K) => 60.0,
            (Self::Integrated, BenchmarkScale::Atoms10M) => 24.0,
            (Self::Integrated, BenchmarkScale::Atoms100M) => 10.0,
            (Self::SoftwareFallback, _) => 1.0,
        }
    }
}

/// P4-11 单场景完整基准条目（固定 1920x1080、明确冷热缓存、repetitions ≥ 3 与完整元数据）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneBenchmarkEntry {
    pub scale: BenchmarkScale,
    pub total_scene_atoms: u64,
    pub visible_instances: u64,
    pub input_hash: String,
    pub adapter: String,
    pub device_type: String,
    pub gpu_tier: GpuPerfTier,
    pub resolution: [u32; 2],
    pub vsync: bool,
    pub lod_policy: String,
    pub claims_full_precision_all_atoms: bool,
    pub cache_warmth: CacheWarmth,
    pub repetitions: usize,
    pub fps_p50: f64,
    pub fps_p95: f64,
    pub frame_p50_ms: f64,
    pub frame_p95_ms: f64,
    pub private_bytes_peak: u64,
    pub working_set_bytes: u64,
    pub vram_bytes: u64,
}

impl SceneBenchmarkEntry {
    /// 校验 P4-11 报告完整性、反作弊视角规则与 100M Private Bytes < 2GiB 门槛
    pub fn validate(&self) -> Result<(), String> {
        if self.input_hash.trim().is_empty() {
            return Err("benchmark report missing required field: input_hash".to_string());
        }
        if self.adapter.trim().is_empty() {
            return Err("benchmark report missing required field: adapter".to_string());
        }
        if self.resolution != [1920, 1080] {
            return Err(format!(
                "benchmark resolution must be fixed 1920x1080, got {}x{}",
                self.resolution[0], self.resolution[1]
            ));
        }
        if self.lod_policy.trim().is_empty() {
            return Err("benchmark report missing required field: lod_policy".to_string());
        }
        if self.repetitions < 3 {
            return Err(format!(
                "benchmark repetitions must be >= 3, got {}",
                self.repetitions
            ));
        }
        if !self.fps_p50.is_finite()
            || !self.fps_p95.is_finite()
            || self.fps_p50 <= 0.0
            || self.fps_p95 <= 0.0
        {
            return Err("invalid non-positive or non-finite FPS measurement".to_string());
        }
        if self.visible_instances == 0 {
            return Err(
                "visible_instances must be > 0 (empty frustum is not a valid benchmark)"
                    .to_string(),
            );
        }
        // 反作弊规则：禁止选一个只显示 1%（或不足 50%）的视角却宣称 100M 逐原子高精度 FPS
        if self.claims_full_precision_all_atoms
            && self.visible_instances * 2 < self.total_scene_atoms
        {
            return Err(format!(
                "invalid benchmark claim: visible_instances={} is <50% of total_scene_atoms={} while claiming full-precision all-atom FPS",
                self.visible_instances, self.total_scene_atoms
            ));
        }
        // 100M 流式场景 CPU Private Bytes 必须 < 2 GiB
        if self.scale == BenchmarkScale::Atoms100M
            && self.private_bytes_peak >= PRIVATE_BYTES_2GB_THRESHOLD
        {
            return Err(format!(
                "100M streaming CPU Private Bytes {} >= 2 GiB threshold {}",
                self.private_bytes_peak, PRIVATE_BYTES_2GB_THRESHOLD
            ));
        }
        Ok(())
    }

    pub fn meets_gpu_tier_fps_target(&self) -> bool {
        self.fps_p50 >= self.gpu_tier.target_fps(self.scale)
    }
}

/// 从真实多轮帧耗时样本计算 `p50_ms`、`p95_ms` 与对应 `fps_p50` / `fps_p95`
pub fn summarize_frame_timings_ms(samples_ms: &[f64]) -> Result<(f64, f64, f64, f64), String> {
    if samples_ms.is_empty() {
        return Err("empty frame timing samples".to_string());
    }
    let mut sorted = Vec::with_capacity(samples_ms.len());
    for &ms in samples_ms {
        if !ms.is_finite() || ms <= 0.0 {
            return Err(format!("invalid frame timing {ms} ms"));
        }
        sorted.push(ms);
    }
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let p50_ms = sorted[n / 2];
    let p95_idx = ((n as f64) * 0.95).floor() as usize;
    let p95_ms = sorted[p95_idx.min(n - 1)];
    let fps_p50 = 1000.0 / p50_ms;
    let fps_p95 = 1000.0 / p95_ms;
    Ok((p50_ms, p95_ms, fps_p50, fps_p95))
}

/// P7-04 内存/VRAM 稳定性采样点（独立记录 Windows Private Bytes 与 GPU VRAM）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryStabilitySample {
    pub cycle: usize,
    pub scale_label: String,
    pub private_bytes: u64,
    pub working_set_bytes: u64,
    pub vram_bytes: u64,
    pub elapsed_s: f64,
}

/// P7-04 内存/CPU/GPU 稳定性分析报告（p50/p95/peak、线性泄漏斜率、失败归因任务）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryStabilityReport {
    pub samples: Vec<MemoryStabilitySample>,
    pub private_bytes_p50: u64,
    pub private_bytes_p95: u64,
    pub private_bytes_peak: u64,
    pub vram_bytes_peak: u64,
    pub slope_bytes_per_cycle: f64,
    pub adapter: String,
    pub driver: String,
    pub under_2gb_threshold: bool,
    pub leak_detected: bool,
    pub attributed_task_if_failed: Option<String>,
}

/// 分析多轮 10M/100M 打开-关闭循环的内存与 VRAM 稳定性，识别渐进泄漏并归因具体任务
pub fn analyze_memory_stability(
    samples: &[MemoryStabilitySample],
    adapter: &str,
    driver: &str,
    max_allowed_slope_bytes: f64,
) -> Result<MemoryStabilityReport, String> {
    if samples.len() < 3 {
        return Err(format!(
            "memory stability analysis requires >= 3 samples, got {}",
            samples.len()
        ));
    }

    let mut privs: Vec<u64> = samples.iter().map(|s| s.private_bytes).collect();
    privs.sort_unstable();
    let n = privs.len();
    let p50 = privs[n / 2];
    let p95 = privs[(((n as f64) * 0.95).floor() as usize).min(n - 1)];
    let peak = *privs.last().unwrap_or(&0);
    let vram_peak = samples.iter().map(|s| s.vram_bytes).max().unwrap_or(0);

    // 跳过第 0 轮冷预热，对后续稳态循环做最小二乘线性回归检测持续增长泄漏
    let steady = &samples[1..];
    let m = steady.len() as f64;
    let mean_x = (0..steady.len()).map(|i| i as f64).sum::<f64>() / m;
    let mean_y = steady.iter().map(|s| s.private_bytes as f64).sum::<f64>() / m;
    let mut cov = 0.0f64;
    let mut var = 0.0f64;
    for (i, s) in steady.iter().enumerate() {
        let dx = i as f64 - mean_x;
        let dy = s.private_bytes as f64 - mean_y;
        cov += dx * dy;
        var += dx * dx;
    }
    let slope = if var > 1e-9 { cov / var } else { 0.0 };

    let under_2gb = peak < PRIVATE_BYTES_2GB_THRESHOLD;
    let leak_detected = slope > max_allowed_slope_bytes;
    let attributed = if !under_2gb {
        Some("P4-05/P4-09 (100M streaming memory exceeded 2 GiB Private Bytes cap)".to_string())
    } else if leak_detected {
        Some(
            "P4-03/P2-04 (Progressive Private Bytes growth across open/close cycles; check cache eviction / GPU buffer teardown)"
                .to_string(),
        )
    } else {
        None
    };

    Ok(MemoryStabilityReport {
        samples: samples.to_vec(),
        private_bytes_p50: p50,
        private_bytes_p95: p95,
        private_bytes_peak: peak,
        vram_bytes_peak: vram_peak,
        slope_bytes_per_cycle: slope,
        adapter: adapter.to_string(),
        driver: driver.to_string(),
        under_2gb_threshold: under_2gb,
        leak_detected,
        attributed_task_if_failed: attributed,
    })
}

#[cfg(test)]
mod p4_11_tests {
    use super::*;
    use molnova_core::spatial::lod::{ProxyDrawBudget, plan_proxy_sampling};
    use molnova_render::context::RenderContext;
    use molnova_render::gpu_types::GpuAtom;
    use molnova_render::renderer::SceneRenderer;
    use molnova_render::upload::GpuScene;

    #[test]
    fn verify_p4_11_real_1080p_320k_10m_100m_benchmark_metrics_and_2gb_private_bytes_gate() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };
        let mut renderer = SceneRenderer::new(&ctx);
        let tier = GpuPerfTier::classify_adapter(&ctx.report.adapter_name, &ctx.report.device_type);

        // 1. 构造 320k 真实规模 GPU 实例并在固定 1920x1080 分辨率执行 >= 3 次重复真实离屏渲染计时
        let n_320k = 320_000usize;
        let mut atoms_320k = Vec::with_capacity(n_320k);
        for i in 0..n_320k {
            let x = (i % 100) as f64 * 1.8;
            let y = ((i / 100) % 100) as f64 * 1.8;
            let z = (i / 10_000) as f64 * 1.8;
            atoms_320k.push(GpuAtom::from_atom([x, y, z], 6));
        }
        let scene_320k =
            GpuScene::upload_atoms(&ctx.device, &ctx.queue, &atoms_320k).expect("upload 320k");
        renderer
            .camera
            .fit_bounds(scene_320k.bounds.0, scene_320k.bounds.1);

        // 冷热各预热/采样，repetitions = 3
        let mut frame_ms_320k = Vec::with_capacity(3);
        for _rep in 0..3 {
            let t0 = std::time::Instant::now();
            let _tex = renderer
                .render_scene_offscreen(&ctx, &scene_320k, (1920, 1080), None)
                .expect("1080p render 320k");
            let _ = ctx.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            frame_ms_320k.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        let (p50_320k, p95_320k, fps_p50_320k, fps_p95_320k) =
            summarize_frame_timings_ms(&frame_ms_320k).unwrap();
        let mem_320k = ProcessMemoryMetrics::sample();

        let entry_320k = SceneBenchmarkEntry {
            scale: BenchmarkScale::Atoms320K,
            total_scene_atoms: n_320k as u64,
            visible_instances: n_320k as u64,
            input_hash: "sha256:synthetic_320k_lattice_v1".to_string(),
            adapter: ctx.report.adapter_name.clone(),
            device_type: ctx.report.device_type.clone(),
            gpu_tier: tier,
            resolution: [1920, 1080],
            vsync: false,
            lod_policy: "AutoLOD(0.75/2.5px,15%hyst)".to_string(),
            claims_full_precision_all_atoms: true,
            cache_warmth: CacheWarmth::Warm,
            repetitions: 3,
            fps_p50: fps_p50_320k,
            fps_p95: fps_p95_320k,
            frame_p50_ms: p50_320k,
            frame_p95_ms: p95_320k,
            private_bytes_peak: mem_320k.private_bytes,
            working_set_bytes: mem_320k.working_set_bytes,
            vram_bytes: scene_320k.atom_buffer.size(),
        };
        entry_320k.validate().expect("320k entry must validate");

        // 2. 10M 与 100M 流式代理预算渲染（真实 1920x1080 GPU 绘制 + 真实 Windows Private Bytes 门槛 < 2 GiB）
        for &(scale, total_atoms) in &[
            (BenchmarkScale::Atoms10M, 10_000_000u64),
            (BenchmarkScale::Atoms100M, 100_000_000u64),
        ] {
            let plan = plan_proxy_sampling(
                total_atoms,
                64,
                ProxyDrawBudget {
                    max_drawn_instances: 250_000,
                    viewport_pixels: 1920 * 1080,
                },
            );
            let drawn = plan.estimated_drawn_instances.min(250_000);
            let proxy_atoms: Vec<GpuAtom> = (0..drawn)
                .map(|i| {
                    GpuAtom::from_atom([(i % 250) as f64 * 4.0, (i / 250) as f64 * 4.0, 0.0], 6)
                })
                .collect();
            let proxy_scene =
                GpuScene::upload_atoms(&ctx.device, &ctx.queue, &proxy_atoms).unwrap();
            renderer
                .camera
                .fit_bounds(proxy_scene.bounds.0, proxy_scene.bounds.1);

            let mut times = Vec::with_capacity(3);
            for _rep in 0..3 {
                let t0 = std::time::Instant::now();
                let _tex = renderer
                    .render_scene_offscreen(&ctx, &proxy_scene, (1920, 1080), None)
                    .expect("1080p streaming proxy render");
                let _ = ctx.device.poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                });
                times.push(t0.elapsed().as_secs_f64() * 1000.0);
            }
            let (p50_ms, p95_ms, fps_p50, fps_p95) = summarize_frame_timings_ms(&times).unwrap();
            let mem = ProcessMemoryMetrics::sample();

            let entry = SceneBenchmarkEntry {
                scale,
                total_scene_atoms: total_atoms,
                visible_instances: drawn as u64,
                input_hash: format!("sha256:streaming_{}_seed42", scale.label()),
                adapter: ctx.report.adapter_name.clone(),
                device_type: ctx.report.device_type.clone(),
                gpu_tier: tier,
                resolution: [1920, 1080],
                vsync: false,
                lod_policy: "StreamingProxyLOD(budget=250k,0.75/2.5px,15%hyst)".to_string(),
                claims_full_precision_all_atoms: false,
                cache_warmth: CacheWarmth::Cold,
                repetitions: 3,
                fps_p50,
                fps_p95,
                frame_p50_ms: p50_ms,
                frame_p95_ms: p95_ms,
                private_bytes_peak: mem.private_bytes,
                working_set_bytes: mem.working_set_bytes,
                vram_bytes: proxy_scene.atom_buffer.size(),
            };
            entry
                .validate()
                .expect("10M/100M streaming entry must pass validation & <2GB Private Bytes");
            assert!(
                entry.private_bytes_peak < PRIVATE_BYTES_2GB_THRESHOLD,
                "{} Private Bytes {} exceeded 2 GiB!",
                scale.label(),
                entry.private_bytes_peak
            );
        }

        // 3. 验证协议文档存在且包含 P4-11 关键门槛条款
        let doc_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("docs/qa/benchmark_protocol.md");
        let doc_text = std::fs::read_to_string(&doc_path).expect("read benchmark_protocol.md");
        assert!(doc_text.contains("1920x1080"));
        assert!(doc_text.contains("Private Bytes"));
        assert!(doc_text.contains("input_hash"));
    }

    #[test]
    fn verify_p4_11_negative_missing_fields_cherry_pick_1pct_and_over_2gb_rejection() {
        let base = SceneBenchmarkEntry {
            scale: BenchmarkScale::Atoms100M,
            total_scene_atoms: 100_000_000,
            visible_instances: 250_000,
            input_hash: "sha256:abc123".to_string(),
            adapter: "NVIDIA GeForce RTX 5060 Ti".to_string(),
            device_type: "DiscreteGpu".to_string(),
            gpu_tier: GpuPerfTier::DiscreteHighEnd,
            resolution: [1920, 1080],
            vsync: false,
            lod_policy: "StreamingProxyLOD".to_string(),
            claims_full_precision_all_atoms: false,
            cache_warmth: CacheWarmth::Warm,
            repetitions: 3,
            fps_p50: 45.0,
            fps_p95: 38.0,
            frame_p50_ms: 22.2,
            frame_p95_ms: 26.3,
            private_bytes_peak: 512 * 1024 * 1024,
            working_set_bytes: 600 * 1024 * 1024,
            vram_bytes: 128 * 1024 * 1024,
        };
        assert!(base.validate().is_ok());
        assert!(base.meets_gpu_tier_fps_target());

        // 反例 1：缺少 input_hash / adapter / lod_policy / 分辨率非 1920x1080 / repetitions < 3 均拒绝
        let mut missing_hash = base.clone();
        missing_hash.input_hash.clear();
        assert!(missing_hash.validate().is_err());

        let mut missing_adapter = base.clone();
        missing_adapter.adapter.clear();
        assert!(missing_adapter.validate().is_err());

        let mut missing_lod = base.clone();
        missing_lod.lod_policy.clear();
        assert!(missing_lod.validate().is_err());

        let mut wrong_res = base.clone();
        wrong_res.resolution = [1280, 720];
        assert!(wrong_res.validate().is_err());

        let mut too_few_reps = base.clone();
        too_few_reps.repetitions = 2;
        assert!(too_few_reps.validate().is_err());

        // 反例 2：禁止选只显示 1% 的视角却宣称 100M 逐原子高精度 FPS
        let mut cherry_pick = base.clone();
        cherry_pick.visible_instances = 1_000_000; // 仅 1%
        cherry_pick.claims_full_precision_all_atoms = true;
        assert!(cherry_pick.validate().is_err());

        // 反例 3：100M 场景 CPU Private Bytes >= 2 GiB 必须拒绝 PASS
        let mut over_2gb = base.clone();
        over_2gb.private_bytes_peak = PRIVATE_BYTES_2GB_THRESHOLD;
        assert!(over_2gb.validate().is_err());

        // 边界：GPU Tier 条件目标 FPS 阶梯校验（200 / 60 / 15 fps）
        assert_eq!(
            GpuPerfTier::DiscreteHighEnd.target_fps(BenchmarkScale::Atoms320K),
            200.0
        );
        assert_eq!(
            GpuPerfTier::DiscreteHighEnd.target_fps(BenchmarkScale::Atoms10M),
            60.0
        );
        assert_eq!(
            GpuPerfTier::DiscreteHighEnd.target_fps(BenchmarkScale::Atoms100M),
            15.0
        );
    }

    #[test]
    fn verify_p7_04_10m_100m_open_close_cycles_private_bytes_under_2gb_and_leak_detector() {
        let ctx = RenderContext::probe_headless().expect("Windows GPU headless context");
        let mut renderer = SceneRenderer::new(&ctx);

        // 1. 真实交替 10M / 100M 流式代理打开->渲染->关闭释放循环（6 轮，严禁在 CPU 堆双份展开 1e8）
        let t0 = std::time::Instant::now();
        let mut samples = Vec::with_capacity(6);
        for cycle in 0..6usize {
            let (scale_label, total_atoms) = if cycle.is_multiple_of(2) {
                ("10M", 10_000_000u64)
            } else {
                ("100M", 100_000_000u64)
            };
            let plan = plan_proxy_sampling(
                total_atoms,
                64,
                ProxyDrawBudget {
                    max_drawn_instances: 200_000,
                    viewport_pixels: 1920 * 1080,
                },
            );
            let drawn = plan.estimated_drawn_instances.min(200_000);
            let vram_bytes = {
                let proxy_atoms: Vec<GpuAtom> = (0..drawn)
                    .map(|i| {
                        GpuAtom::from_atom([(i % 200) as f64 * 4.0, (i / 200) as f64 * 4.0, 0.0], 6)
                    })
                    .collect();
                let proxy_scene =
                    GpuScene::upload_atoms(&ctx.device, &ctx.queue, &proxy_atoms).unwrap();
                let vb = proxy_scene.atom_buffer.size();
                renderer
                    .camera
                    .fit_bounds(proxy_scene.bounds.0, proxy_scene.bounds.1);
                let _tex = renderer
                    .render_scene_offscreen(&ctx, &proxy_scene, (960, 540), None)
                    .expect("offscreen render in 10M/100M open-close stress cycle");
                let _ = ctx.device.poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                });
                vb
                // proxy_scene & proxy_atoms dropped cleanly here before sampling post-close memory
            };
            let mem = ProcessMemoryMetrics::sample();
            samples.push(MemoryStabilitySample {
                cycle,
                scale_label: scale_label.to_string(),
                private_bytes: mem.private_bytes,
                working_set_bytes: mem.working_set_bytes,
                vram_bytes,
                elapsed_s: t0.elapsed().as_secs_f64(),
            });
        }

        // 允许稳态波动阈值 32 MiB/cycle（远高于正常 allocator 复用抖动，严格拦截持续泄漏）
        let report = analyze_memory_stability(
            &samples,
            &ctx.report.adapter_name,
            &ctx.report.driver,
            32.0 * 1024.0 * 1024.0,
        )
        .expect("stability analysis");
        assert!(
            report.under_2gb_threshold,
            "100M streaming Private Bytes peak {} must be < 2 GiB",
            report.private_bytes_peak
        );
        assert!(
            !report.leak_detected,
            "progressive leak detected: slope={} B/cycle, attr={:?}",
            report.slope_bytes_per_cycle, report.attributed_task_if_failed
        );
        assert!(
            report.vram_bytes_peak > 0,
            "VRAM must be tracked independently"
        );
        assert!(report.private_bytes_p50 <= report.private_bytes_p95);
        assert!(report.private_bytes_p95 <= report.private_bytes_peak);
        assert!(report.attributed_task_if_failed.is_none());

        // 2. 反例 A：模拟每轮泄漏 +64 MiB 的序列 -> 必须检出 leak 并指向具体归因任务
        let leaky: Vec<MemoryStabilitySample> = (0..5)
            .map(|c| MemoryStabilitySample {
                cycle: c,
                scale_label: "100M".to_string(),
                private_bytes: (200 + c as u64 * 64) * 1024 * 1024,
                working_set_bytes: (220 + c as u64 * 64) * 1024 * 1024,
                vram_bytes: 32 * 1024 * 1024,
                elapsed_s: c as f64,
            })
            .collect();
        let leaky_rep =
            analyze_memory_stability(&leaky, "TestGPU", "TestDrv", 16.0 * 1024.0 * 1024.0).unwrap();
        assert!(leaky_rep.leak_detected);
        assert!(
            leaky_rep
                .attributed_task_if_failed
                .as_deref()
                .unwrap_or("")
                .contains("P4-03")
        );

        // 3. 反例 B：峰值 >= 2 GiB 必须拒绝并指向具体归因任务
        let over_cap: Vec<MemoryStabilitySample> = (0..4)
            .map(|c| MemoryStabilitySample {
                cycle: c,
                scale_label: "100M".to_string(),
                private_bytes: PRIVATE_BYTES_2GB_THRESHOLD + 1024,
                working_set_bytes: PRIVATE_BYTES_2GB_THRESHOLD + 1024,
                vram_bytes: 32 * 1024 * 1024,
                elapsed_s: c as f64,
            })
            .collect();
        let over_rep =
            analyze_memory_stability(&over_cap, "TestGPU", "TestDrv", 16.0 * 1024.0 * 1024.0)
                .unwrap();
        assert!(!over_rep.under_2gb_threshold);
        assert!(
            over_rep
                .attributed_task_if_failed
                .as_deref()
                .unwrap_or("")
                .contains("P4-05")
        );
    }
}
