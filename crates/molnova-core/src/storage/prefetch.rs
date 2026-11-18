//! Prefetch — 可见范围与距离驱动的 Tile 调度器
//!
//! 满足 F5-03 规范契约：
//! - `TileScheduler::prioritize`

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
