//! LOD — 基于屏幕像素半径的自适应多级细节策略
//!
//! 满足 F5-02 规范契约：
//! - `LodPolicy::classify`
//! - `< 0.75px` -> Points, `0.75-2.5px` -> SimplifiedSphere, `>= 2.5px` -> FullSphere
//! - 滞回防抖与选中/测量原子强制精细化

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LodLevel {
    Points,
    SimplifiedSphere,
    FullSphere,
}

#[derive(Debug, Clone, Copy)]
pub struct LodPolicy {
    pub point_threshold_px: f32,
    pub full_threshold_px: f32,
    pub hysteresis_px: f32,
}

impl Default for LodPolicy {
    fn default() -> Self {
        Self {
            point_threshold_px: 0.75,
            full_threshold_px: 2.5,
            hysteresis_px: 0.15,
        }
    }
}

impl LodPolicy {
    /// 计算原子在屏幕上的投影像素半径 r_px
    pub fn project_radius_px(
        world_radius: f32,
        view_depth_z: f32,
        fov_y_rad: f32,
        viewport_height: f32,
    ) -> f32 {
        let z = view_depth_z.abs().max(1e-4);
        let half_h = z * (fov_y_rad * 0.5).tan().max(1e-4);
        (world_radius / half_h) * (viewport_height * 0.5)
    }

    /// 根据像素半径与强制精细化标志分类 LOD（F5-02 契约方法）
    pub fn classify(&self, r_px: f32, force_fine: bool) -> LodLevel {
        if force_fine || r_px >= self.full_threshold_px {
            LodLevel::FullSphere
        } else if r_px >= self.point_threshold_px {
            LodLevel::SimplifiedSphere
        } else {
            LodLevel::Points
        }
    }

    /// 带滞回区间的 LOD 分类，防止临界距离缩放抖动
    pub fn classify_with_hysteresis(
        &self,
        prev: LodLevel,
        r_px: f32,
        force_fine: bool,
    ) -> LodLevel {
        if force_fine {
            return LodLevel::FullSphere;
        }
        let h = self.hysteresis_px;
        match prev {
            LodLevel::Points => {
                if r_px >= self.full_threshold_px + h {
                    LodLevel::FullSphere
                } else if r_px >= self.point_threshold_px + h {
                    LodLevel::SimplifiedSphere
                } else {
                    LodLevel::Points
                }
            }
            LodLevel::SimplifiedSphere => {
                if r_px >= self.full_threshold_px + h {
                    LodLevel::FullSphere
                } else if r_px < self.point_threshold_px - h {
                    LodLevel::Points
                } else {
                    LodLevel::SimplifiedSphere
                }
            }
            LodLevel::FullSphere => {
                if r_px < self.point_threshold_px - h {
                    LodLevel::Points
                } else if r_px < self.full_threshold_px - h {
                    LodLevel::SimplifiedSphere
                } else {
                    LodLevel::FullSphere
                }
            }
        }
    }
}
