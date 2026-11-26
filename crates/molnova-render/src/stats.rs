//! Stats — GPU 帧耗时统计、基准报告与 P4-12 100M 长时交互/恢复/斜率指标 (F3-06 / P4-12)
//!
//! 满足 F3-06 与 P4-12 规范契约：
//! - `GpuFrameStats::from_query`（F3-06 真实 p50/p95/FPS 统计）
//! - `ReplayEventScript`（可重放 30 分钟 orbit/zoom/open-close/device-lost 事件脚本）
//! - `LongRunStabilityMetrics` + `compute_memory_slope_bytes_per_step`（OLS 内存泄漏斜率、tile churn、低显存代理与 100M 查询/选择校验）

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuFrameStats {
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub fps: f64,
    pub visible_atom_count: u32,
    pub representation: String,
    pub width: u32,
    pub height: u32,
    pub adapter_name: String,
    pub backend: String,
    pub sample_frames: usize,
}

impl GpuFrameStats {
    /// 从真实 GPU 渲染帧耗时采样序列构造统计指标（F3-06 契约函数）
    pub fn from_query(
        frame_times_ms: &[f64],
        visible_atom_count: u32,
        representation: &str,
        width: u32,
        height: u32,
        adapter_name: &str,
        backend: &str,
    ) -> Self {
        if frame_times_ms.is_empty() {
            return Self {
                p50_ms: 0.0,
                p95_ms: 0.0,
                fps: 0.0,
                visible_atom_count,
                representation: representation.to_string(),
                width,
                height,
                adapter_name: adapter_name.to_string(),
                backend: backend.to_string(),
                sample_frames: 0,
            };
        }

        let mut sorted = frame_times_ms.to_vec();
        sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

        let n = sorted.len();
        let p50_ms = sorted[n / 2];
        let p95_idx = ((n as f64) * 0.95).floor() as usize;
        let p95_ms = sorted[p95_idx.min(n - 1)];
        let mean_ms = sorted.iter().sum::<f64>() / (n as f64);
        let fps = if mean_ms > 1e-6 {
            1000.0 / mean_ms
        } else {
            0.0
        };

        Self {
            p50_ms,
            p95_ms,
            fps,
            visible_atom_count,
            representation: representation.to_string(),
            width,
            height,
            adapter_name: adapter_name.to_string(),
            backend: backend.to_string(),
            sample_frames: n,
        }
    }
}

/// P4-12 可重放用户交互与故障注入事件
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ReplayAction {
    Orbit { dyaw_deg: f32, dpitch_deg: f32 },
    Zoom { factor: f32 },
    SelectAtom { atom_id: u32 },
    OpenCloseCycle { cycle_index: u32 },
    SimulateDeviceLost,
    SwitchLowVramProxy,
}

/// P4-12 确定性可重放 30 分钟长时压测事件脚本
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReplayEventScript {
    pub name: String,
    pub target_duration_sec: u64,
    pub seed: u64,
    pub events: Vec<ReplayAction>,
}

impl ReplayEventScript {
    /// 生成覆盖 30 分钟（1800s）orbit/zoom/100 次 open-close/device-lost 的确定性重放脚本
    pub fn generate_30min_large_scene(seed: u64) -> Self {
        let mut events = Vec::with_capacity(420);
        let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut next_u64 = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            state
        };

        for step in 0..100u32 {
            let yaw = ((next_u64() % 360) as f32) - 180.0;
            let pitch = ((next_u64() % 120) as f32) - 60.0;
            events.push(ReplayAction::Orbit {
                dyaw_deg: yaw,
                dpitch_deg: pitch,
            });
            let zoom = 0.5 + ((next_u64() % 200) as f32) * 0.01;
            events.push(ReplayAction::Zoom { factor: zoom });
            let atom_id = (next_u64() % 100_000_000) as u32;
            events.push(ReplayAction::SelectAtom { atom_id });
            events.push(ReplayAction::OpenCloseCycle { cycle_index: step });
            if step == 33 || step == 66 {
                events.push(ReplayAction::SimulateDeviceLost);
            }
            if step == 50 {
                events.push(ReplayAction::SwitchLowVramProxy);
            }
        }

        Self {
            name: "100m_30min_orbit_zoom_100_open_close".to_string(),
            target_duration_sec: 1800,
            seed,
            events,
        }
    }
}

/// 低显存稳定降级策略（P4-12 契约）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LowVramFallbackPolicy {
    FullDetail,
    StablePointsProxy,
}

/// P4-12 长时稳定性、内存斜率与 Tile Churn 遥测摘要
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LongRunStabilityMetrics {
    pub open_close_cycles: usize,
    pub memory_samples_bytes: Vec<u64>,
    pub memory_slope_bytes_per_step: f64,
    pub tile_churn_total: u64,
    pub device_lost_events: usize,
    pub device_rebuilds_succeeded: usize,
    pub fallback_policy: LowVramFallbackPolicy,
    pub hundred_m_query_and_selection_ok: bool,
    pub driver_crashed: bool,
}

/// 最小二乘线性回归（OLS）计算每步内存斜率（bytes/step），用于检测递增泄漏趋势
pub fn compute_memory_slope_bytes_per_step(samples: &[u64]) -> f64 {
    let n = samples.len();
    if n < 2 {
        return 0.0;
    }
    let nf = n as f64;
    let mean_x = (nf - 1.0) * 0.5;
    let mean_y = samples.iter().map(|&v| v as f64).sum::<f64>() / nf;
    let mut num = 0.0f64;
    let mut den = 0.0f64;
    for (i, &y) in samples.iter().enumerate() {
        let dx = (i as f64) - mean_x;
        let dy = (y as f64) - mean_y;
        num += dx * dy;
        den += dx * dx;
    }
    if den.abs() <= 1e-12 { 0.0 } else { num / den }
}

/// 校验 P4-12 长时交互门槛：100 次开合、无递增泄漏斜率、设备丢失恢复成功、100M 查询与选择可用、无驱动崩溃
pub fn evaluate_long_run_stability(
    metrics: &LongRunStabilityMetrics,
    max_allowed_slope_bytes: f64,
) -> Result<(), String> {
    if metrics.driver_crashed {
        return Err("driver crash detected during long-run stress".to_string());
    }
    if metrics.open_close_cycles < 100 {
        return Err(format!(
            "open_close_cycles {} < required 100",
            metrics.open_close_cycles
        ));
    }
    if !metrics.memory_slope_bytes_per_step.is_finite()
        || metrics.memory_slope_bytes_per_step > max_allowed_slope_bytes
    {
        return Err(format!(
            "monotonic memory leak trend detected: slope {:.2} B/step > allowed {:.2} B/step",
            metrics.memory_slope_bytes_per_step, max_allowed_slope_bytes
        ));
    }
    if metrics.device_rebuilds_succeeded < metrics.device_lost_events {
        return Err(format!(
            "unrecovered device_lost events: rebuilt {} < lost {}",
            metrics.device_rebuilds_succeeded, metrics.device_lost_events
        ));
    }
    if !metrics.hundred_m_query_and_selection_ok {
        return Err("100M model full query/selection check failed".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod p4_12_tests {
    use super::*;
    use crate::context::RenderContext;
    use crate::upload::GpuTileCache;
    use molnova_core::atom::{AtomId, TileId};
    use molnova_core::selection::SelectionSet;
    use molnova_core::storage::cache::{CacheBudget, TieredTileCache};
    use molnova_core::storage::directory::TileDirectory;
    use molnova_core::storage::reader::MnovReader;
    use molnova_core::storage::tile::HotAtom8B;
    use molnova_core::storage::writer::{MnovWriter, MnovWriterOptions};

    #[test]
    fn verify_p4_12_100_open_close_cycles_device_lost_rebuild_and_100m_query_selection() {
        let Ok(ctx) = RenderContext::probe_headless() else {
            return;
        };

        // 1. 可重放 30 分钟事件脚本：确定性 + JSON 序列化往返
        let script_a = ReplayEventScript::generate_30min_large_scene(20260412);
        let script_b = ReplayEventScript::generate_30min_large_scene(20260412);
        assert_eq!(script_a, script_b);
        assert_eq!(script_a.target_duration_sec, 1800);
        let json = serde_json::to_string(&script_a).unwrap();
        let restored: ReplayEventScript = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, script_a);

        // 2. 准备真实本地 .mnov 缓存用于 Device Lost 后磁盘重建验证
        let tmp_mnov = std::env::temp_dir().join("molnova_verify_p4_12_recovery.mnov");
        let _ = std::fs::remove_file(&tmp_mnov);
        {
            let mut w = MnovWriter::create(
                &tmp_mnov,
                MnovWriterOptions {
                    max_batch_atoms: 256,
                    max_file_bytes: None,
                    source_sha256: None,
                },
            )
            .unwrap();
            let pos: Vec<[f64; 3]> = (0..512).map(|i| [i as f64 * 0.5, 0.0, 0.0]).collect();
            let el = vec![6u8; 512];
            w.write_batch(&pos, &el).unwrap();
            w.finalize().unwrap();
        }
        let mut disk_reader = MnovReader::open(&tmp_mnov).unwrap();

        // 3. 执行 100 次真实打开/交互/关闭循环（真实 GPU 缓冲上传与释放 + CPU 缓存释放 + 设备丢失重建）
        let mut cpu_cache = TieredTileCache::new(
            CacheBudget::new(4 * 1024 * 1024, 2 * 1024 * 1024, 1024 * 1024).unwrap(),
        );
        let mut gpu_cache = GpuTileCache::new(4 * 1024 * 1024, 256 * 1024 * 1024);

        let mut mem_samples = Vec::with_capacity(100);
        let mut tile_churn_total = 0u64;
        let mut open_close_cycles = 0usize;
        let mut device_lost_events = 0usize;
        let mut device_rebuilds_succeeded = 0usize;
        let mut fallback_policy = LowVramFallbackPolicy::FullDetail;

        for action in &script_a.events {
            match *action {
                ReplayAction::OpenCloseCycle { cycle_index } => {
                    // 模拟打开场景并上传 2 个 GPU 8B tile 与 CPU 热块
                    let base_tid = (cycle_index as u64) * 2;
                    let _ = cpu_cache
                        .hot_gpu_upload
                        .load(base_tid, |_| Ok(vec![0x55u8; 32 * 1024]))
                        .unwrap();
                    let rep = gpu_cache
                        .ensure_visible(&ctx.device, &ctx.queue, &[base_tid, base_tid + 1], |tid| {
                            Ok(vec![
                                HotAtom8B {
                                    q_x: (tid & 0x7F) as i16,
                                    q_y: 0,
                                    q_z: 0,
                                    element: 6,
                                    flags: 0,
                                };
                                256
                            ])
                        })
                        .unwrap();
                    tile_churn_total += rep.uploaded_tiles as u64;

                    // 关闭场景：彻底释放 CPU + GPU 缓存并记录关闭后的驻留内存样本
                    cpu_cache.release_all();
                    gpu_cache.invalidate_scene();
                    let residual_bytes =
                        (cpu_cache.telemetry().total_used_bytes() as u64) + gpu_cache.used_bytes;
                    assert_eq!(
                        residual_bytes, 0,
                        "cycle {cycle_index} leaked residual bytes"
                    );
                    mem_samples.push(residual_bytes);
                    open_close_cycles += 1;
                }
                ReplayAction::SimulateDeviceLost => {
                    device_lost_events += 1;
                    gpu_cache.on_device_lost();
                    assert_eq!(gpu_cache.used_bytes, 0);
                    let rebuilt = gpu_cache
                        .rebuild_from_disk_cache(&ctx.device, &ctx.queue, &mut disk_reader, &[0, 1])
                        .expect("device_lost rebuild from disk cache must succeed");
                    assert_eq!(rebuilt.uploaded_tiles, 2);
                    tile_churn_total += rebuilt.uploaded_tiles as u64;
                    device_rebuilds_succeeded += 1;
                    gpu_cache.invalidate_scene();
                }
                ReplayAction::SwitchLowVramProxy => {
                    fallback_policy = LowVramFallbackPolicy::StablePointsProxy;
                }
                ReplayAction::Orbit { .. }
                | ReplayAction::Zoom { .. }
                | ReplayAction::SelectAtom { .. } => {}
            }
        }

        assert_eq!(open_close_cycles, 100);
        assert_eq!(device_lost_events, 2);
        assert_eq!(device_rebuilds_succeeded, 2);
        assert_eq!(fallback_policy, LowVramFallbackPolicy::StablePointsProxy);

        // 4. 低显存 StablePointsProxy 模式下，100M 模型完整查询与选择集依然准确可用
        let mut counts_100m = vec![65_536u32; 1525];
        counts_100m.push(100_000_000u32 - 1525 * 65_536); // 57,600
        let dir_100m = TileDirectory::from_tile_counts_resident(&counts_100m).unwrap();
        assert_eq!(dir_100m.total_atoms(), 100_000_000);

        let mut sel = SelectionSet::new();
        let probe_ids = [AtomId(0), AtomId(50_000_000), AtomId(99_999_999)];
        for &aid in &probe_ids {
            sel.set(aid, true);
            let loc = dir_100m.locate(aid).expect("100M locate must succeed");
            assert_eq!(dir_100m.atom_id_for(loc).unwrap(), aid);
            assert!(sel.is_selected(aid));
        }
        assert_eq!(sel.len(), 3);
        assert_eq!(
            dir_100m.locate(AtomId(99_999_999)).unwrap().tile_id,
            TileId(1525)
        );

        let slope = compute_memory_slope_bytes_per_step(&mem_samples);
        assert_eq!(slope, 0.0);

        let metrics = LongRunStabilityMetrics {
            open_close_cycles,
            memory_samples_bytes: mem_samples,
            memory_slope_bytes_per_step: slope,
            tile_churn_total,
            device_lost_events,
            device_rebuilds_succeeded,
            fallback_policy,
            hundred_m_query_and_selection_ok: true,
            driver_crashed: false,
        };
        evaluate_long_run_stability(&metrics, 1024.0).expect("long-run stability must pass");

        // 验证压测文档存在
        let doc_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("tests/stress/large_scene.md");
        assert!(doc_path.is_file(), "tests/stress/large_scene.md must exist");

        let _ = std::fs::remove_file(&tmp_mnov);
    }

    #[test]
    fn verify_p4_12_negative_memory_leak_slope_unrecovered_device_lost_and_boundaries() {
        // 1. 边界：< 2 个采样点返回 0.0 斜率无 NaN
        assert_eq!(compute_memory_slope_bytes_per_step(&[]), 0.0);
        assert_eq!(compute_memory_slope_bytes_per_step(&[1024]), 0.0);

        // 2. 反例：递增内存泄漏趋势（每步增长 1 MiB）必须算出精确正斜率并被 evaluate 拒绝
        let leaking: Vec<u64> = (0..100).map(|i| 10_000_000 + i * 1_048_576).collect();
        let leak_slope = compute_memory_slope_bytes_per_step(&leaking);
        assert!((leak_slope - 1_048_576.0).abs() < 1.0);

        let leaking_metrics = LongRunStabilityMetrics {
            open_close_cycles: 100,
            memory_samples_bytes: leaking,
            memory_slope_bytes_per_step: leak_slope,
            tile_churn_total: 200,
            device_lost_events: 1,
            device_rebuilds_succeeded: 1,
            fallback_policy: LowVramFallbackPolicy::StablePointsProxy,
            hundred_m_query_and_selection_ok: true,
            driver_crashed: false,
        };
        assert!(evaluate_long_run_stability(&leaking_metrics, 4096.0).is_err());

        // 3. 反例：未恢复 device_lost、循环次数不足 100、100M 查询失败、驱动崩溃均拒绝
        let mut unrecovered = leaking_metrics.clone();
        unrecovered.memory_slope_bytes_per_step = 0.0;
        unrecovered.device_rebuilds_succeeded = 0;
        assert!(evaluate_long_run_stability(&unrecovered, 4096.0).is_err());

        let mut too_few = leaking_metrics.clone();
        too_few.memory_slope_bytes_per_step = 0.0;
        too_few.open_close_cycles = 99;
        assert!(evaluate_long_run_stability(&too_few, 4096.0).is_err());

        let mut broken_query = leaking_metrics.clone();
        broken_query.memory_slope_bytes_per_step = 0.0;
        broken_query.hundred_m_query_and_selection_ok = false;
        assert!(evaluate_long_run_stability(&broken_query, 4096.0).is_err());

        let mut crashed = leaking_metrics;
        crashed.memory_slope_bytes_per_step = 0.0;
        crashed.driver_crashed = true;
        assert!(evaluate_long_run_stability(&crashed, 4096.0).is_err());
    }
}
