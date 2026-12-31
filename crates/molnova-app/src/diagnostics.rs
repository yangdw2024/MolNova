//! Diagnostics — 诊断与错误报告 (P0-04)
//!
//! 满足 P0-04 规范契约：
//! - `AppError` 错误枚举，保留完整的 `source()` 错误因果链
//! - `Diagnostics` 收集器，提供非模态诊断记录与文件导出
//! - 路径脱敏与设备/IO 异常容错诊断报告输出，杜绝空白窗口或无提示崩溃

use std::error::Error;
use std::fmt;
use std::path::Path;
use thiserror::Error;

/// 应用程序顶层结构化错误（保留 source 链）
#[derive(Error, Debug)]
pub enum AppError {
    #[error("Core engine error: {0}")]
    Core(#[from] molnova_core::error::CoreError),

    #[error("File parse/IO error: {0}")]
    Io(#[from] molnova_io::ParseError),

    #[error("GPU render error: {0}")]
    Render(#[from] molnova_render::context::RenderError),

    #[error("Hardware/Device failure: {message}")]
    Device {
        message: String,
        #[source]
        source: Option<Box<dyn Error + Send + Sync>>,
    },

    #[error("Filesystem operation error on '{path}': {message}")]
    Filesystem {
        path: String,
        message: String,
        #[source]
        source: Option<std::io::Error>,
    },
}

/// 诊断信息收集器
#[derive(Debug, Default, Clone)]
pub struct Diagnostics {
    pub errors: Vec<DiagnosticEntry>,
    pub warnings: Vec<DiagnosticEntry>,
    pub info: Vec<DiagnosticEntry>,
}

#[derive(Debug, Clone)]
pub struct DiagnosticEntry {
    pub level: Level,
    pub message: String,
    pub context: Option<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Level::Info => write!(f, "INFO"),
            Level::Warning => write!(f, "WARNING"),
            Level::Error => write!(f, "ERROR"),
        }
    }
}

impl Diagnostics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn error(&mut self, msg: impl Into<String>, ctx: Option<String>) {
        self.errors.push(DiagnosticEntry {
            level: Level::Error,
            message: msg.into(),
            context: ctx,
            timestamp: chrono_now(),
        });
    }

    pub fn warning(&mut self, msg: impl Into<String>, ctx: Option<String>) {
        self.warnings.push(DiagnosticEntry {
            level: Level::Warning,
            message: msg.into(),
            context: ctx,
            timestamp: chrono_now(),
        });
    }

    pub fn info(&mut self, msg: impl Into<String>, ctx: Option<String>) {
        self.info.push(DiagnosticEntry {
            level: Level::Info,
            message: msg.into(),
            context: ctx,
            timestamp: chrono_now(),
        });
    }

    /// 记录结构化 AppError 并提取完整的 source 因果链
    pub fn record_app_error(&mut self, err: &AppError, context: Option<String>) {
        let mut chain = Vec::new();
        let mut cur: Option<&(dyn Error + 'static)> = err.source();
        while let Some(e) = cur {
            chain.push(e.to_string());
            cur = e.source();
        }

        let full_context = if chain.is_empty() {
            context
        } else {
            let chain_str = format!("Caused by: {}", chain.join(" -> "));
            Some(match context {
                Some(ctx) => format!("{}\n{}", ctx, chain_str),
                None => chain_str,
            })
        };

        self.error(err.to_string(), full_context);
    }

    /// 路径展示适当脱敏（保留文件名，隐藏绝对前缀路径中的用户私有目录）
    pub fn sanitize_path(path: &Path) -> String {
        let raw = path.to_string_lossy();
        let (parent, filename) = match raw.rsplit_once(['/', '\\']) {
            Some((p, f)) if !f.is_empty() => (Some(p), f),
            Some((p, _)) => (Some(p), "unknown"),
            None => (None, raw.as_ref()),
        };
        if let Some(parent_str) = parent {
            if parent_str.contains("Users") || parent_str.contains("home") {
                return format!("<user_dir>/{}", filename);
            }
        }
        raw.into_owned()
    }

    /// 人为触发设备错误或重大异常时生成诊断文件，杜绝空白窗口无头绪状态
    pub fn dump_to_file(&self, output_file: &Path) -> std::io::Result<()> {
        if let Some(parent) = output_file.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let mut report = String::new();
        report.push_str("================ MolNova Diagnostics Report ================\n");
        report.push_str(&format!("Generated: {}\n", chrono_now()));
        report.push_str(&format!("Total Errors: {}\n", self.errors.len()));
        report.push_str(&format!("Total Warnings: {}\n", self.warnings.len()));
        report.push_str("============================================================\n\n");

        for (idx, entry) in self.errors.iter().enumerate() {
            report.push_str(&format!(
                "[ERROR #{}] [{}] {}\n",
                idx + 1,
                entry.timestamp,
                entry.message
            ));
            if let Some(ref ctx) = entry.context {
                report.push_str(&format!("  Context: {}\n", ctx));
            }
        }

        for (idx, entry) in self.warnings.iter().enumerate() {
            report.push_str(&format!(
                "[WARN #{}] [{}] {}\n",
                idx + 1,
                entry.timestamp,
                entry.message
            ));
            if let Some(ref ctx) = entry.context {
                report.push_str(&format!("  Context: {}\n", ctx));
            }
        }

        std::fs::write(output_file, report)
    }

    /// 记录 P4-05 内存预算与缓存遥测快照（严格区分 Windows Private Bytes、Working Set 与 VRAM）
    pub fn record_memory_budget_snapshot(&mut self, snap: &MemoryBudgetSnapshot) {
        let msg = format!(
            "MemorySnapshot[{}] private_bytes={} MiB (limit<2048MiB: {}), working_set={} MiB, vram={} MiB, cache_used={} MiB, pinned={} MiB, hits={}, misses={}, evictions={}",
            snap.label,
            snap.private_bytes / (1024 * 1024),
            snap.is_private_bytes_within_2gb(),
            snap.working_set_bytes / (1024 * 1024),
            snap.vram_bytes / (1024 * 1024),
            snap.cache.total_used_bytes() / (1024 * 1024),
            snap.cache.total_pinned_bytes() / (1024 * 1024),
            snap.cache.hot_gpu_upload.hits + snap.cache.precise_roi.hits + snap.cache.index.hits,
            snap.cache.hot_gpu_upload.misses
                + snap.cache.precise_roi.misses
                + snap.cache.index.misses,
            snap.cache.total_evictions(),
        );
        if snap.is_private_bytes_within_2gb() {
            self.info(msg, None);
        } else {
            self.warning(
                msg,
                Some("Windows Private Bytes exceeded 2 GiB target budget".to_string()),
            );
        }
    }
}

/// P4-05 内存与缓存诊断快照（严格区分 Private Bytes / Working Set / VRAM）
#[derive(Debug, Clone)]
pub struct MemoryBudgetSnapshot {
    pub label: String,
    pub private_bytes: u64,
    pub working_set_bytes: u64,
    pub vram_bytes: u64,
    pub cache: molnova_core::storage::cache::TieredCacheTelemetry,
}

impl MemoryBudgetSnapshot {
    pub fn is_private_bytes_within_2gb(&self) -> bool {
        self.private_bytes < molnova_core::storage::cache::PRIVATE_BYTES_2GB_LIMIT
    }
}

/// 采集当前进程真实 Windows Private Bytes 与 Working Set（单独记录，不混淆口径）
pub fn sample_process_memory_bytes() -> (u64, u64) {
    #[cfg(target_os = "windows")]
    {
        let pid = std::process::id();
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
            let mut parts = s.trim().split(',');
            if let (Some(a), Some(b)) = (parts.next(), parts.next())
                && let (Ok(priv_b), Ok(ws_b)) = (a.parse::<u64>(), b.parse::<u64>())
            {
                return (priv_b, ws_b);
            }
        }
    }
    (0, 0)
}

fn chrono_now() -> String {
    // 简单轻量的时间戳生成，避免庞大第三方依赖
    format!("{:?}", std::time::SystemTime::now())
}

#[cfg(test)]
mod p4_05_tests {
    use super::*;
    use molnova_core::storage::cache::{
        CacheBudget, CpuTileCache, DEFAULT_HOT_GPU_UPLOAD_BUDGET, DEFAULT_PRECISE_ROI_BUDGET,
        TieredTileCache,
    };

    #[test]
    fn verify_p4_05_budget_defaults_pinned_roi_and_1m_to_10m_bounded_pressure() {
        // 1. 正例：默认预算 512MiB hot / 256MiB precise ROI，且支持配置缩减
        let default_budget = CacheBudget::default();
        assert_eq!(default_budget.hot_gpu_upload, DEFAULT_HOT_GPU_UPLOAD_BUDGET);
        assert_eq!(default_budget.precise_roi, DEFAULT_PRECISE_ROI_BUDGET);
        let shrunk = default_budget.scaled(0.25).unwrap();
        assert_eq!(shrunk.hot_gpu_upload, DEFAULT_HOT_GPU_UPLOAD_BUDGET / 4);
        assert_eq!(shrunk.precise_roi, DEFAULT_PRECISE_ROI_BUDGET / 4);

        // 2. 1M -> 10M 流式 tile 访问压力测试（模拟 153 个 65k-atom tile × 512 KiB 热块，预算收紧到 8 MiB hot / 4 MiB precise）
        let test_budget = CacheBudget::new(8 * 1024 * 1024, 4 * 1024 * 1024, 1024 * 1024).unwrap();
        let mut cache = TieredTileCache::new(test_budget);

        // 固定选区 ROI tile 0 & 1（共 1 MiB），后续 10M 全量扫描绝不得逐出
        cache
            .precise_roi
            .load_pinned(0, |_| Ok(vec![0xAAu8; 512 * 1024]))
            .unwrap();
        cache
            .precise_roi
            .load_pinned(1, |_| Ok(vec![0xBBu8; 512 * 1024]))
            .unwrap();
        assert_eq!(cache.precise_roi.pinned_bytes, 1024 * 1024);

        // 锁定进程级 GPU 初始化互斥锁，防止并发单测线程在采样窗口内创建 wgpu::Device 造成 ~190 MiB 驱动内存跃迁假阳性
        let _gpu_mem_guard = molnova_render::context::lock_gpu_init();
        let (priv_before, ws_before) = sample_process_memory_bytes();

        // 模拟 1M (16 tiles) -> 10M (160 tiles) 流式滑窗访问（不将冷数据复制到常驻 Vec）
        for round in 0..3u64 {
            for tile_id in 0..160u64 {
                let hot_id = round * 1000 + tile_id;
                let _ = cache
                    .hot_gpu_upload
                    .load(hot_id, |_| Ok(vec![(tile_id & 0xFF) as u8; 512 * 1024]))
                    .unwrap();
                assert!(
                    cache.hot_gpu_upload.used_bytes <= test_budget.hot_gpu_upload,
                    "hot cache exceeded budget: {} > {}",
                    cache.hot_gpu_upload.used_bytes,
                    test_budget.hot_gpu_upload
                );

                // 同时轮询精确 ROI 缓存（跳过 pinned 0/1），并重复命中已固定的选区 ROI tile 0
                let roi_id = 2 + (tile_id % 40);
                let _ = cache
                    .precise_roi
                    .load(roi_id, |_| Ok(vec![0xCCu8; 512 * 1024]))
                    .unwrap();
                let _ = cache
                    .precise_roi
                    .load(0, |_| {
                        Err("pinned tile 0 must hit cache without reload".into())
                    })
                    .unwrap();
                assert!(cache.precise_roi.used_bytes <= test_budget.precise_roi);
                assert!(
                    cache.precise_roi.contains(0) && cache.precise_roi.contains(1),
                    "pinned selection ROI tiles must never be evicted"
                );
            }
        }

        let tel = cache.telemetry();
        assert!(tel.hot_gpu_upload.evictions > 400);
        assert!(tel.precise_roi.evictions > 100);
        assert!(tel.precise_roi.hits > 0);
        assert_eq!(tel.total_pinned_bytes(), 1024 * 1024);

        let (priv_after, ws_after) = sample_process_memory_bytes();
        let mut diag = Diagnostics::new();
        let snap = MemoryBudgetSnapshot {
            label: "p4_05_10m_streaming".to_string(),
            private_bytes: priv_after,
            working_set_bytes: ws_after,
            vram_bytes: 0,
            cache: tel,
        };
        diag.record_memory_budget_snapshot(&snap);
        assert!(
            snap.is_private_bytes_within_2gb(),
            "Private Bytes {} must be < 2 GiB",
            priv_after
        );
        // 压测期间 Private Bytes 增量受严格预算封顶（< 128 MiB 抖动容差，绝不随 10M 扫描爬升）
        if priv_before > 0 && priv_after > priv_before {
            assert!(
                priv_after - priv_before < 128 * 1024 * 1024,
                "Private Bytes climbed unexpectedly: before={priv_before}, after={priv_after}, ws_before={ws_before}, ws_after={ws_after}"
            );
        }
        assert_eq!(diag.info.len(), 1);
    }

    #[test]
    fn verify_p4_05_cancel_reopen_release_and_negative_budget_guards() {
        // 1. 取消与反复打开释放缓存（10 次循环均归零无泄漏）
        let budget = CacheBudget::new(4 * 1024 * 1024, 2 * 1024 * 1024, 512 * 1024).unwrap();
        let mut cache = TieredTileCache::new(budget);
        for cycle in 0..10u64 {
            for t in 0..8u64 {
                cache
                    .hot_gpu_upload
                    .load(cycle * 100 + t, |_| Ok(vec![1u8; 256 * 1024]))
                    .unwrap();
            }
            cache
                .precise_roi
                .load_pinned(cycle, |_| Ok(vec![2u8; 512 * 1024]))
                .unwrap();
            assert!(cache.telemetry().total_used_bytes() > 0);
            assert!(cache.telemetry().total_pinned_bytes() == 512 * 1024);

            // 模拟取消或关闭重开
            cache.release_all();
            let after = cache.telemetry();
            assert_eq!(after.total_used_bytes(), 0);
            assert_eq!(after.total_pinned_bytes(), 0);
            assert_eq!(after.hot_gpu_upload.resident_tiles, 0);
            assert_eq!(after.precise_roi.resident_tiles, 0);
        }

        // 2. 动态缩减预算立即驱逐
        let mut shrink_cache = TieredTileCache::new(budget);
        for t in 0..6u64 {
            shrink_cache
                .hot_gpu_upload
                .load(t, |_| Ok(vec![3u8; 512 * 1024]))
                .unwrap();
        }
        assert_eq!(shrink_cache.hot_gpu_upload.used_bytes, 3 * 1024 * 1024);
        let tighter = CacheBudget::new(1024 * 1024, 1024 * 1024, 256 * 1024).unwrap();
        shrink_cache.reconfigure_budget(tighter);
        assert!(shrink_cache.hot_gpu_upload.used_bytes <= 1024 * 1024);

        // 3. 反例：0 字节预算、非法缩放因子、固定未驻留 tile、pinned 占满后拒绝超预算加载
        assert!(CacheBudget::new(0, 1024, 1024).is_err());
        assert!(budget.scaled(0.0).is_err());
        assert!(budget.scaled(1.5).is_err());
        assert!(budget.scaled(f64::NAN).is_err());
        assert!(shrink_cache.precise_roi.pin_tile(999_999).is_err());

        let mut tiny = CpuTileCache::new(2048);
        tiny.load_pinned(1, |_| Ok(vec![0u8; 1536])).unwrap();
        assert!(
            tiny.load(2, |_| Ok(vec![0u8; 1024])).is_err(),
            "must refuse load when pinned ROI leaves insufficient budget"
        );
        tiny.unpin_tile(1);
        assert_eq!(tiny.pinned_bytes, 0);
        assert!(tiny.load(2, |_| Ok(vec![0u8; 1024])).is_ok());

        // 4. 诊断对 Private Bytes >= 2GiB 必须记录 warning 而非 info
        let mut diag = Diagnostics::new();
        let over_2gb = MemoryBudgetSnapshot {
            label: "over_limit".to_string(),
            private_bytes: molnova_core::storage::cache::PRIVATE_BYTES_2GB_LIMIT,
            working_set_bytes: 512 * 1024 * 1024,
            vram_bytes: 256 * 1024 * 1024,
            cache: shrink_cache.telemetry(),
        };
        assert!(!over_2gb.is_private_bytes_within_2gb());
        diag.record_memory_budget_snapshot(&over_2gb);
        assert_eq!(diag.warnings.len(), 1);
    }
}
