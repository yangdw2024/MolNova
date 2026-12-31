//! LOD — 基于屏幕像素半径的自适应多级细节策略、15% 滞回与稳定哈希代理抽样 (F5-02 / P4-07)
//!
//! 满足 F5-02 与 P4-07 规范契约：
//! - `LodPolicy::project_radius_px` / `LodPolicy::classify`
//! - `< 0.75px` -> `Points`, `0.75..2.5px` -> `SimplifiedSphere`, `>= 2.5px` -> `FullSphere`
//! - 15% 相对滞回防抖（避免临界距离相机微抖闪烁）
//! - 稳定哈希代理抽样与 100M 全景绘制预算封顶（选中/测量锚点强制精细化且永不丢弃）

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LodLevel {
    Points,
    SimplifiedSphere,
    FullSphere,
}

/// P4-07 默认 15% 相对滞回比例
pub const DEFAULT_HYSTERESIS_RATIO: f32 = 0.15;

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
            hysteresis_px: DEFAULT_HYSTERESIS_RATIO,
        }
    }
}

/// 屏幕空间像素密度预算（用于 100M 全景均在视锥内时限制实际绘制实例数）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProxyDrawBudget {
    /// 单帧允许绘制的实例总数上限（含精细 + 简化 + 代理点）
    pub max_drawn_instances: usize,
    /// 目标屏幕像素预算（例如 1920*1080）
    pub viewport_pixels: usize,
}

impl Default for ProxyDrawBudget {
    fn default() -> Self {
        Self {
            max_drawn_instances: 500_000,
            viewport_pixels: 1920 * 1080,
        }
    }
}

/// 稳定确定性 64 位原子哈希（用于无闪烁代理抽样，同一 AtomId 跨帧恒定）
#[inline]
pub fn stable_atom_hash(atom_id: u64) -> u64 {
    let mut x = atom_id.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// 按稳定哈希判断是否保留该原子参与代理绘制（`keep_rate` 自动钳位至 `[0.0, 1.0]`）
#[inline]
pub fn stable_hash_should_keep(atom_id: u64, keep_rate: f64) -> bool {
    if !keep_rate.is_finite() || keep_rate <= 0.0 {
        return false;
    }
    if keep_rate >= 1.0 {
        return true;
    }
    let threshold = (keep_rate * (u64::MAX as f64)) as u64;
    stable_atom_hash(atom_id) <= threshold
}

/// 计算全景/密集视口下的代理抽样保留率与实际绘制上界（绝不改变 core 原子总数）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProxySamplingPlan {
    pub total_core_atoms: u64,
    pub forced_fine_count: usize,
    pub max_drawn_instances: usize,
    pub proxy_keep_rate: f64,
    pub estimated_drawn_instances: usize,
}

pub fn plan_proxy_sampling(
    total_visible_atoms: u64,
    forced_fine_count: usize,
    budget: ProxyDrawBudget,
) -> ProxySamplingPlan {
    let cap = budget.max_drawn_instances.max(forced_fine_count);
    if total_visible_atoms <= cap as u64 {
        return ProxySamplingPlan {
            total_core_atoms: total_visible_atoms,
            forced_fine_count,
            max_drawn_instances: cap,
            proxy_keep_rate: 1.0,
            estimated_drawn_instances: total_visible_atoms as usize,
        };
    }

    let remaining_slots = cap.saturating_sub(forced_fine_count);
    let remaining_atoms = total_visible_atoms.saturating_sub(forced_fine_count as u64);
    let keep_rate = if remaining_atoms == 0 || remaining_slots == 0 {
        0.0
    } else {
        (remaining_slots as f64 / remaining_atoms as f64).clamp(0.0, 1.0)
    };
    let estimated = forced_fine_count + remaining_slots;
    ProxySamplingPlan {
        total_core_atoms: total_visible_atoms,
        forced_fine_count,
        max_drawn_instances: cap,
        proxy_keep_rate: keep_rate,
        estimated_drawn_instances: estimated.min(cap),
    }
}

impl LodPolicy {
    /// 计算原子在屏幕上的投影像素半径 r_px（零/负深度或非法输入安全保护，绝不产生 NaN）
    pub fn project_radius_px(
        world_radius: f32,
        view_depth_z: f32,
        fov_y_rad: f32,
        viewport_height: f32,
    ) -> f32 {
        if !world_radius.is_finite()
            || !view_depth_z.is_finite()
            || !fov_y_rad.is_finite()
            || !viewport_height.is_finite()
            || world_radius <= 0.0
            || viewport_height <= 0.0
            || fov_y_rad <= 0.0
        {
            return 0.0;
        }
        let z = view_depth_z.abs().max(1e-4);
        let half_h = z * (fov_y_rad * 0.5).tan().max(1e-4);
        (world_radius / half_h) * (viewport_height * 0.5)
    }

    /// 根据像素半径与强制精细化标志分类 LOD（F5-02 / P4-07 契约方法）
    pub fn classify(&self, r_px: f32, force_fine: bool) -> LodLevel {
        if force_fine {
            return LodLevel::FullSphere;
        }
        if !r_px.is_finite() || r_px < self.point_threshold_px {
            LodLevel::Points
        } else if r_px >= self.full_threshold_px {
            LodLevel::FullSphere
        } else {
            LodLevel::SimplifiedSphere
        }
    }

    /// 带 15% 相对滞回区间的 LOD 分类（P4-07 契约方法：阈值 ± `ratio * threshold`）
    ///
    /// - 0.75px 门槛的 15% 滞回带为 `[0.6375, 0.8625]`
    /// - 2.50px 门槛的 15% 滞回带为 `[2.1250, 2.8750]`
    /// - `force_fine == true`（选中原子与测量锚点）始终强制 `FullSphere`
    pub fn classify_with_relative_hysteresis(
        &self,
        prev: LodLevel,
        r_px: f32,
        force_fine: bool,
        hysteresis_ratio: f32,
    ) -> LodLevel {
        if force_fine {
            return LodLevel::FullSphere;
        }
        if !r_px.is_finite() {
            return prev;
        }
        let ratio = if hysteresis_ratio.is_finite() {
            hysteresis_ratio.clamp(0.0, 0.45)
        } else {
            DEFAULT_HYSTERESIS_RATIO
        };
        let pt_hi = self.point_threshold_px * (1.0 + ratio);
        let pt_lo = self.point_threshold_px * (1.0 - ratio);
        let full_hi = self.full_threshold_px * (1.0 + ratio);
        let full_lo = self.full_threshold_px * (1.0 - ratio);

        match prev {
            LodLevel::Points => {
                if r_px >= full_hi {
                    LodLevel::FullSphere
                } else if r_px >= pt_hi {
                    LodLevel::SimplifiedSphere
                } else {
                    LodLevel::Points
                }
            }
            LodLevel::SimplifiedSphere => {
                if r_px >= full_hi {
                    LodLevel::FullSphere
                } else if r_px < pt_lo {
                    LodLevel::Points
                } else {
                    LodLevel::SimplifiedSphere
                }
            }
            LodLevel::FullSphere => {
                if r_px < pt_lo {
                    LodLevel::Points
                } else if r_px < full_lo {
                    LodLevel::SimplifiedSphere
                } else {
                    LodLevel::FullSphere
                }
            }
        }
    }

    /// 带滞回区间的 LOD 分类，默认使用 `self.hysteresis_px` 作为相对比例（默认 0.15 = 15%）
    pub fn classify_with_hysteresis(
        &self,
        prev: LodLevel,
        r_px: f32,
        force_fine: bool,
    ) -> LodLevel {
        self.classify_with_relative_hysteresis(prev, r_px, force_fine, self.hysteresis_px)
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_hash_sampling_and_proxy_budget_contracts() {
        assert_eq!(stable_atom_hash(42), stable_atom_hash(42));
        assert_ne!(stable_atom_hash(42), stable_atom_hash(43));

        assert!(!stable_hash_should_keep(1, 0.0));
        assert!(!stable_hash_should_keep(1, -0.5));
        assert!(!stable_hash_should_keep(1, f64::NAN));
        assert!(stable_hash_should_keep(1, 1.0));
        assert!(stable_hash_should_keep(1, 1.5));

        let kept = (0..1000u64)
            .filter(|&id| stable_hash_should_keep(id, 0.5))
            .count();
        assert!((420..=580).contains(&kept), "expected ~500 kept, got {kept}");

        // Under budget keeps everything
        let small = plan_proxy_sampling(100, 10, ProxyDrawBudget {
            max_drawn_instances: 500,
            viewport_pixels: 1920 * 1080,
        });
        assert_eq!(small.proxy_keep_rate, 1.0);
        assert_eq!(small.estimated_drawn_instances, 100);

        // Over budget caps total drawn instances while reserving forced anchors
        let big = plan_proxy_sampling(1_000_000, 1_000, ProxyDrawBudget {
            max_drawn_instances: 50_000,
            viewport_pixels: 1920 * 1080,
        });
        assert_eq!(big.total_core_atoms, 1_000_000);
        assert_eq!(big.estimated_drawn_instances, 50_000);
        assert!(big.proxy_keep_rate > 0.0 && big.proxy_keep_rate < 0.1);

        // When forced anchors exceed max_drawn_instances, cap expands so none are dropped
        let forced = plan_proxy_sampling(10_000, 600, ProxyDrawBudget {
            max_drawn_instances: 500,
            viewport_pixels: 1920 * 1080,
        });
        assert_eq!(forced.max_drawn_instances, 600);
        assert_eq!(forced.proxy_keep_rate, 0.0);
        assert_eq!(forced.estimated_drawn_instances, 600);
    }

    #[test]
    fn project_radius_px_and_hysteresis_bands() {
        // fov = 90 deg => tan(fov/2) = 1.0 => half_h = z = 10.0 => (1 / 10) * 500 = 50 px
        let r = LodPolicy::project_radius_px(1.0, 10.0, std::f32::consts::FRAC_PI_2, 1000.0);
        assert!((r - 50.0).abs() < 1e-4);

        // Invalid / non-positive inputs safely return 0.0
        assert_eq!(LodPolicy::project_radius_px(0.0, 10.0, 1.0, 1000.0), 0.0);
        assert_eq!(LodPolicy::project_radius_px(1.0, f32::NAN, 1.0, 1000.0), 0.0);
        assert_eq!(LodPolicy::project_radius_px(1.0, 10.0, -0.5, 1000.0), 0.0);
        assert_eq!(LodPolicy::project_radius_px(1.0, 10.0, 1.0, 0.0), 0.0);

        let policy = LodPolicy::default();
        assert_eq!(policy.classify(0.5, false), LodLevel::Points);
        assert_eq!(policy.classify(1.0, false), LodLevel::SimplifiedSphere);
        assert_eq!(policy.classify(2.5, false), LodLevel::FullSphere);
        assert_eq!(policy.classify(f32::NAN, false), LodLevel::Points);
        assert_eq!(policy.classify(0.1, true), LodLevel::FullSphere);

        // 15% hysteresis around 0.75px => [0.6375, 0.8625]
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::Points, 0.80, false),
            LodLevel::Points
        );
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::Points, 0.87, false),
            LodLevel::SimplifiedSphere
        );
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::SimplifiedSphere, 0.70, false),
            LodLevel::SimplifiedSphere
        );
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::SimplifiedSphere, 0.63, false),
            LodLevel::Points
        );

        // 15% hysteresis around 2.50px => [2.125, 2.875]
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::SimplifiedSphere, 2.80, false),
            LodLevel::SimplifiedSphere
        );
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::SimplifiedSphere, 2.90, false),
            LodLevel::FullSphere
        );
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::FullSphere, 2.20, false),
            LodLevel::FullSphere
        );
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::FullSphere, 2.10, false),
            LodLevel::SimplifiedSphere
        );

        // Direct jumps, NaN preserves prev, and force_fine override
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::Points, 3.0, false),
            LodLevel::FullSphere
        );
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::FullSphere, 0.5, false),
            LodLevel::Points
        );
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::SimplifiedSphere, f32::NAN, false),
            LodLevel::SimplifiedSphere
        );
        assert_eq!(
            policy.classify_with_hysteresis(LodLevel::Points, 0.1, true),
            LodLevel::FullSphere
        );
    }
}
