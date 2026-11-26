//! Prefetch — 可见范围与距离驱动的 Tile 调度器及 P4-08 异步预取/动态焦点有界队列 (F5-03 / P4-08)
//!
//! 满足 F5-03 与 P4-08 规范契约：
//! - `TileScheduler::prioritize`（F5-03 兼容方法）
//! - `PrefetchPriority { CurrentRoi, Selected, Visible, NextCamera }`
//! - `PrefetchQueue`：有界队列、同 tile 去重与优先级提升、过期相机帧取消、磁盘吞吐限速与慢盘代理状态提示

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TileRequest {
    pub tile_id: u64,
    pub distance_sq: f32,
    pub in_frustum: bool,
}

#[derive(Debug, Default)]
pub struct TileScheduler;

impl TileScheduler {
    /// 按视锥可见性优先、相机距离升序排列 Tile 请求（F5-03 契约方法）
    pub fn prioritize(requests: &mut [TileRequest]) {
        requests.sort_by(|a, b| {
            b.in_frustum.cmp(&a.in_frustum).then_with(|| {
                a.distance_sq
                    .partial_cmp(&b.distance_sq)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
        });
    }
}

/// P4-08 契约优先级：CurrentRoi > Selected > Visible > NextCamera
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PrefetchPriority {
    NextCamera = 0,
    Visible = 1,
    Selected = 2,
    CurrentRoi = 3,
}

/// 单条预取请求
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrefetchRequest {
    pub tile_id: u64,
    pub priority: PrefetchPriority,
    pub distance_sq: f32,
    pub epoch: u64,
    pub estimated_bytes: usize,
}

/// 慢盘 / 预取中状态提示（SSD 慢或限速时先呈现代理并提示“精细数据加载中”）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefetchStatus {
    Ready,
    LoadingFineData,
}

impl PrefetchStatus {
    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Ready => "就绪",
            Self::LoadingFineData => "精细数据加载中",
        }
    }
}

/// P4-08 契约结构：有界、自动去重、支持过期取消与吞吐限速的预取请求队列
#[derive(Debug)]
pub struct PrefetchQueue {
    pub max_pending: usize,
    pub max_bytes_per_tick: usize,
    pub current_epoch: u64,
    pub deduplicated_count: u64,
    pub cancelled_stale_count: u64,
    pub dropped_overflow_count: u64,
    pub dispatched_count: u64,
    pub dispatched_bytes: u64,
    pending: HashMap<u64, PrefetchRequest>,
}

impl PrefetchQueue {
    pub fn new(max_pending: usize, max_bytes_per_tick: usize) -> Self {
        Self {
            max_pending: max_pending.max(1),
            max_bytes_per_tick: max_bytes_per_tick.max(1),
            current_epoch: 0,
            deduplicated_count: 0,
            cancelled_stale_count: 0,
            dropped_overflow_count: 0,
            dispatched_count: 0,
            dispatched_bytes: 0,
            pending: HashMap::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn clear(&mut self) {
        self.pending.clear();
    }

    /// 推进相机运动帧号，自动取消过期的 `Visible`/`NextCamera` 请求（保留 `CurrentRoi`/`Selected`）
    pub fn advance_camera_epoch(&mut self, max_stale_age: u64) -> usize {
        self.current_epoch = self.current_epoch.saturating_add(1);
        let cur = self.current_epoch;
        let before = self.pending.len();
        self.pending.retain(|_, req| {
            if req.priority >= PrefetchPriority::Selected {
                return true;
            }
            cur.saturating_sub(req.epoch) <= max_stale_age
        });
        let cancelled = before.saturating_sub(self.pending.len());
        self.cancelled_stale_count += cancelled as u64;
        cancelled
    }

    fn compare_priority(a: &PrefetchRequest, b: &PrefetchRequest) -> std::cmp::Ordering {
        // 较高 priority 排前；同 priority 时距离近排前；距离相同按 epoch 新优先、tile_id 升序稳定
        b.priority
            .cmp(&a.priority)
            .then_with(|| {
                let da = if a.distance_sq.is_finite() {
                    a.distance_sq
                } else {
                    f32::INFINITY
                };
                let db = if b.distance_sq.is_finite() {
                    b.distance_sq
                } else {
                    f32::INFINITY
                };
                da.total_cmp(&db)
            })
            .then_with(|| b.epoch.cmp(&a.epoch))
            .then_with(|| a.tile_id.cmp(&b.tile_id))
    }

    /// 入队单条预取请求：同 `tile_id` 自动去重并只升不降优先级；队列满时淘汰最低优先级/最远项，绝不无限排队
    pub fn enqueue(&mut self, mut req: PrefetchRequest) -> bool {
        req.epoch = self.current_epoch;
        if !req.distance_sq.is_finite() || req.distance_sq < 0.0 {
            req.distance_sq = f32::MAX;
        }

        if let Some(existing) = self.pending.get_mut(&req.tile_id) {
            self.deduplicated_count += 1;
            if req.priority > existing.priority {
                existing.priority = req.priority;
                existing.distance_sq = req.distance_sq;
                existing.estimated_bytes = req.estimated_bytes;
            } else if req.priority == existing.priority && req.distance_sq < existing.distance_sq {
                existing.distance_sq = req.distance_sq;
            }
            existing.epoch = self.current_epoch;
            return true;
        }

        if self.pending.len() >= self.max_pending {
            // 找到当前队列中优先级最低/最远的受害者
            let worst_key = self
                .pending
                .values()
                .max_by(|a, b| Self::compare_priority(a, b))
                .map(|r| r.tile_id);

            if let Some(wk) = worst_key {
                let worst = self.pending[&wk];
                if Self::compare_priority(&req, &worst) == std::cmp::Ordering::Less {
                    self.pending.remove(&wk);
                    self.dropped_overflow_count += 1;
                } else {
                    self.dropped_overflow_count += 1;
                    return false;
                }
            }
        }

        self.pending.insert(req.tile_id, req);
        true
    }

    /// 动态焦点抢占：点击未加载原子时以最高优先级 `CurrentRoi` 插入其精确 tile
    pub fn request_focus_tile(&mut self, tile_id: u64, estimated_bytes: usize) {
        self.enqueue(PrefetchRequest {
            tile_id,
            priority: PrefetchPriority::CurrentRoi,
            distance_sq: 0.0,
            epoch: self.current_epoch,
            estimated_bytes: estimated_bytes.max(1),
        });
    }

    /// 按优先级与每帧磁盘吞吐限速弹出本帧要执行的预取批次（保证 UI 非阻塞；`CurrentRoi` 永不饿死）
    pub fn drain_throttled_batch(&mut self) -> Vec<PrefetchRequest> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        let mut ordered: Vec<PrefetchRequest> = self.pending.values().copied().collect();
        ordered.sort_by(Self::compare_priority);

        let mut selected = Vec::new();
        let mut used_bytes = 0usize;
        for req in ordered {
            let sz = req.estimated_bytes.max(1);
            let fits = used_bytes.saturating_add(sz) <= self.max_bytes_per_tick;
            // 至少允许单条最高优先级 CurrentRoi 请求穿透限速，防止点击焦点饿死
            let allow_focus_override =
                selected.is_empty() && req.priority == PrefetchPriority::CurrentRoi;
            if fits || allow_focus_override {
                used_bytes = used_bytes.saturating_add(sz);
                self.pending.remove(&req.tile_id);
                self.dispatched_count += 1;
                self.dispatched_bytes += sz as u64;
                selected.push(req);
            } else if used_bytes >= self.max_bytes_per_tick {
                break;
            }
        }
        selected
    }

    /// 当前预取状态：仍有待加载高优先级/可见块时提示“精细数据加载中”
    pub fn status(&self) -> PrefetchStatus {
        if self.pending.is_empty() {
            PrefetchStatus::Ready
        } else {
            PrefetchStatus::LoadingFineData
        }
    }
}
