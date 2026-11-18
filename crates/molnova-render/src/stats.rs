//! Stats — GPU 帧耗时统计与基准报告结构
//!
//! 满足 F3-06 规范契约：
//! - `GpuFrameStats::from_query`
//! - 真实记录 p50/p95 帧耗时、FPS、可见原子数与分辨率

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
