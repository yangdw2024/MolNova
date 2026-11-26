//! Visibility — 视锥剔除、自适应 LOD/滞回、代理预算采样与代理点击回读细化 (F5-02 / P4-07)
//!
//! 满足 F5-02 与 P4-07 规范契约：
//! - 结合 Octree + Frustum + LodPolicy 计算可见原子与 LOD 分级
//! - 选中/测量锚点强制精细化（FullSphere）且永不被代理抽样丢弃；绝不改变 core 原子总数与选择集
//! - 100M 全景均在视锥内时按像素/实例预算确定性哈希抽样，限制实际绘制量
//! - LOD 代理点击回读时必须针对该代理覆盖的真实原子精确射线-球相交细化，绝不返回随机 atom

use crate::camera::Camera;
use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use molnova_core::spatial::lod::{ProxyDrawBudget, plan_proxy_sampling, stable_hash_should_keep};
use molnova_core::spatial::{Frustum, LodLevel, LodPolicy, Octree, VisibleNode};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Default)]
pub struct VisibilitySet {
    pub full_sphere_ids: Vec<u32>,
    pub simplified_sphere_ids: Vec<u32>,
    pub point_ids: Vec<u32>,
    /// 本帧因密度预算而被代理代表/抽样跳过的可见候选原子数（不改变 core 总数）
    pub proxy_skipped_count: usize,
    /// 本帧采用的实际代理保留率
    pub proxy_keep_rate: f64,
}

impl VisibilitySet {
    pub fn total_visible(&self) -> usize {
        self.full_sphere_ids.len() + self.simplified_sphere_ids.len() + self.point_ids.len()
    }

    /// 根据当前相机、Octree 与选中集计算可见原子与 LOD 分配（F5-02 兼容入口）
    pub fn compute(
        mol: &Molecule,
        octree: &Octree,
        camera: &Camera,
        viewport_height: f32,
        selection: &SelectionSet,
        policy: &LodPolicy,
    ) -> Self {
        Self::compute_with_budget_and_hysteresis(
            mol,
            octree,
            camera,
            viewport_height,
            selection,
            &HashSet::new(),
            policy,
            ProxyDrawBudget {
                max_drawn_instances: usize::MAX,
                viewport_pixels: 1920 * 1080,
            },
            None,
        )
    }

    /// P4-07 完整可见集构建：支持测量锚点强制精细化、15% 滞回状态跟踪与密度预算确定性哈希抽样
    #[allow(clippy::too_many_arguments)]
    pub fn compute_with_budget_and_hysteresis(
        mol: &Molecule,
        octree: &Octree,
        camera: &Camera,
        viewport_height: f32,
        selection: &SelectionSet,
        measurement_anchors: &HashSet<AtomId>,
        policy: &LodPolicy,
        budget: ProxyDrawBudget,
        mut prev_lods: Option<&mut HashMap<u32, LodLevel>>,
    ) -> Self {
        let mut vp_arr = [0.0f32; 16];
        vp_arr.copy_from_slice(camera.wgpu_view_proj_matrix().as_slice());
        let frustum = Frustum::from_view_proj(&vp_arr);
        let vis_nodes = octree.query(&frustum);
        let candidates = vis_nodes.collect_atom_ids();

        // 统计强制精细化的原子数（选中 + 测量锚点）
        let mut forced_fine_count = 0usize;
        for &id in &candidates {
            let aid = AtomId(id);
            if selection.is_selected(aid) || measurement_anchors.contains(&aid) {
                forced_fine_count += 1;
            }
        }

        let plan = plan_proxy_sampling(candidates.len() as u64, forced_fine_count, budget);
        let view = camera.view_matrix();
        let mut set = Self {
            proxy_keep_rate: plan.proxy_keep_rate,
            ..Default::default()
        };

        let non_forced_cap = plan
            .max_drawn_instances
            .saturating_sub(plan.forced_fine_count);
        let mut non_forced_drawn = 0usize;

        for id in candidates {
            let aid = AtomId(id);
            let force_fine = selection.is_selected(aid) || measurement_anchors.contains(&aid);
            if !force_fine {
                if non_forced_drawn >= non_forced_cap
                    || !stable_hash_should_keep(id as u64, plan.proxy_keep_rate)
                {
                    set.proxy_skipped_count += 1;
                    continue;
                }
                non_forced_drawn += 1;
            }

            let idx = id as usize;
            let p = idx * 3;
            let world = nalgebra::Point3::new(
                mol.atoms.positions[p] as f32,
                mol.atoms.positions[p + 1] as f32,
                mol.atoms.positions[p + 2] as f32,
            );
            let view_pos = view.transform_point(&world);
            let r_px = LodPolicy::project_radius_px(1.5, view_pos.z, camera.fov_y, viewport_height);

            let level = if let Some(prev_map) = prev_lods.as_deref_mut() {
                let lv = match prev_map.get(&id).copied() {
                    Some(prev) => policy.classify_with_hysteresis(prev, r_px, force_fine),
                    None => policy.classify(r_px, force_fine),
                };
                prev_map.insert(id, lv);
                lv
            } else {
                policy.classify(r_px, force_fine)
            };

            match level {
                LodLevel::FullSphere => set.full_sphere_ids.push(id),
                LodLevel::SimplifiedSphere => set.simplified_sphere_ids.push(id),
                LodLevel::Points => set.point_ids.push(id),
            }
        }

        set
    }
}

/// 射线-球精确细化命中结果（用于 LOD 代理点击回读）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefinedPickHit {
    pub atom_id: AtomId,
    pub ray_t: f64,
    pub hit_position: [f64; 3],
}

/// 低显存/弱显卡降级策略（P4-09 契约：仅降渲染质量/FPS，绝不降低数据数量与查询准确性）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QualityFallbackMode {
    FullInteractive,
    ReducedLodPointsProxy,
}

/// 根据可见八叉树节点与显存预算规划有序可见 tile ID 列表及降级模式
pub fn plan_visible_tile_uploads(
    visible_nodes: &molnova_core::spatial::VisibleNodes,
    vram_budget_bytes: u64,
    estimated_tile_bytes: u64,
) -> (Vec<u64>, QualityFallbackMode) {
    let mut tile_ids = Vec::new();
    let mut seen = HashSet::new();
    for node in &visible_nodes.nodes {
        for tr in &node.tile_ranges {
            let tid = tr.tile_id as u64;
            if seen.insert(tid) {
                tile_ids.push(tid);
            }
        }
    }
    let required = (tile_ids.len() as u64).saturating_mul(estimated_tile_bytes.max(1));
    let mode = if required > vram_budget_bytes {
        QualityFallbackMode::ReducedLodPointsProxy
    } else {
        QualityFallbackMode::FullInteractive
    };
    (tile_ids, mode)
}

/// P4-07 契约方法：LOD 代理点击回读细化
///
/// 当点击命中一个粗粒度 `VisibleNode` 代理时，按精确 f64 射线-球相交遍历该代理覆盖的真实原子，
/// 返回沿射线最近（最小 `t >= 0`）的精确 `AtomId`；若射线未命中任何真实原子，返回 `None`，
/// 绝不返回随机原子。
pub fn refine_proxy_pick(
    mol: &Molecule,
    proxy_node: &VisibleNode,
    ray_origin: [f64; 3],
    ray_dir_unnormalized: [f64; 3],
    radius_scale: f64,
) -> Option<RefinedPickHit> {
    let len_sq = ray_dir_unnormalized[0] * ray_dir_unnormalized[0]
        + ray_dir_unnormalized[1] * ray_dir_unnormalized[1]
        + ray_dir_unnormalized[2] * ray_dir_unnormalized[2];
    if !len_sq.is_finite() || len_sq <= 1e-18 || !radius_scale.is_finite() || radius_scale <= 0.0 {
        return None;
    }
    let inv_len = 1.0 / len_sq.sqrt();
    let dir = [
        ray_dir_unnormalized[0] * inv_len,
        ray_dir_unnormalized[1] * inv_len,
        ray_dir_unnormalized[2] * inv_len,
    ];

    let mut best: Option<RefinedPickHit> = None;
    for &raw_id in &proxy_node.atom_indices {
        let idx = raw_id as usize;
        if idx >= mol.atoms.len() {
            continue;
        }
        let p = idx * 3;
        let center = [
            mol.atoms.positions[p],
            mol.atoms.positions[p + 1],
            mol.atoms.positions[p + 2],
        ];
        let elem_idx = mol.atoms.elements[idx].0 as usize;
        let base_r = molnova_core::element::ELEMENTS
            .get(elem_idx)
            .map(|e| e.vdw_radius as f64)
            .unwrap_or(1.5);
        let radius = (base_r * radius_scale).max(0.2);

        let oc = [
            ray_origin[0] - center[0],
            ray_origin[1] - center[1],
            ray_origin[2] - center[2],
        ];
        let b = oc[0] * dir[0] + oc[1] * dir[1] + oc[2] * dir[2];
        let c = (oc[0] * oc[0] + oc[1] * oc[1] + oc[2] * oc[2]) - radius * radius;
        let disc = b * b - c;
        if disc < 0.0 {
            continue;
        }
        let sqrt_d = disc.sqrt();
        let mut t = -b - sqrt_d;
        if t < 0.0 {
            t = -b + sqrt_d;
        }
        if t < 0.0 {
            continue;
        }

        let is_closer = match best {
            None => true,
            Some(cur) => {
                t < cur.ray_t || ((t - cur.ray_t).abs() <= 1e-12 && raw_id < cur.atom_id.0)
            }
        };
        if is_closer {
            best = Some(RefinedPickHit {
                atom_id: AtomId(raw_id),
                ray_t: t,
                hit_position: [
                    ray_origin[0] + dir[0] * t,
                    ray_origin[1] + dir[1] * t,
                    ray_origin[2] + dir[2] * t,
                ],
            });
        }
    }

    best
}

#[cfg(test)]
mod p4_07_tests {
    use super::*;
    use molnova_core::atom::{ElementIndex, PositionAngstrom};
    use molnova_core::spatial::lod::{DEFAULT_HYSTERESIS_RATIO, stable_atom_hash};

    #[test]
    fn verify_p4_07_lod_thresholds_15pct_hysteresis_no_flicker_and_forced_fine() {
        let policy = LodPolicy::default();
        assert!((policy.point_threshold_px - 0.75).abs() < 1e-6);
        assert!((policy.full_threshold_px - 2.5).abs() < 1e-6);

        // 1. 精确阈值分类：<0.75 point; 0.75..2.5 simplified; >=2.5 detailed
        assert_eq!(policy.classify(0.74, false), LodLevel::Points);
        assert_eq!(policy.classify(0.75, false), LodLevel::SimplifiedSphere);
        assert_eq!(policy.classify(2.49, false), LodLevel::SimplifiedSphere);
        assert_eq!(policy.classify(2.50, false), LodLevel::FullSphere);

        // 2. 15% 滞回防抖：在 0.75px（±10%）与 2.5px（±10%）附近连续抖动 200 帧必须 0 次闪烁切换
        let mut level_near_pt = LodLevel::SimplifiedSphere;
        let mut flips_pt = 0usize;
        for step in 0..200 {
            let jitter = if step % 2 == 0 {
                0.75 * 1.10
            } else {
                0.75 * 0.90
            };
            let next = policy.classify_with_relative_hysteresis(
                level_near_pt,
                jitter,
                false,
                DEFAULT_HYSTERESIS_RATIO,
            );
            if next != level_near_pt {
                flips_pt += 1;
                level_near_pt = next;
            }
        }
        assert_eq!(
            flips_pt, 0,
            "10% jitter around 0.75px must cause 0 LOD flips"
        );

        let mut level_near_full = LodLevel::FullSphere;
        let mut flips_full = 0usize;
        for step in 0..200 {
            let jitter = if step % 2 == 0 {
                2.5 * 1.10
            } else {
                2.5 * 0.90
            };
            let next = policy.classify_with_relative_hysteresis(
                level_near_full,
                jitter,
                false,
                DEFAULT_HYSTERESIS_RATIO,
            );
            if next != level_near_full {
                flips_full += 1;
                level_near_full = next;
            }
        }
        assert_eq!(
            flips_full, 0,
            "10% jitter around 2.5px must cause 0 LOD flips"
        );

        // 超出 15% 滞回带（例如 2.5 * 0.80 = 2.0 < 2.125）正常降级
        assert_eq!(
            policy.classify_with_relative_hysteresis(
                LodLevel::FullSphere,
                2.0,
                false,
                DEFAULT_HYSTERESIS_RATIO
            ),
            LodLevel::SimplifiedSphere
        );

        // 3. 选中与测量锚点在远景强制精细化且不改变 core 总数与选择集
        let mut mol = Molecule::new();
        for i in 0..500usize {
            mol.atoms
                .push(
                    PositionAngstrom([(i % 25) as f64 * 2.0, (i / 25) as f64 * 2.0, 0.0]),
                    ElementIndex(6),
                    0,
                    0,
                    0,
                )
                .unwrap();
        }
        let octree = Octree::build(&mol, 32, 4);
        // 远景相机，使普通原子 r_px < 0.75px
        let cam = Camera {
            eye: nalgebra::Point3::new(25.0, 20.0, 2500.0),
            target: nalgebra::Point3::new(25.0, 20.0, 0.0),
            far: 5000.0,
            ..Default::default()
        };

        let mut sel = SelectionSet::new();
        sel.set(AtomId(7), true);
        let mut anchors = HashSet::new();
        anchors.insert(AtomId(42));

        let mut prev_lods = HashMap::new();
        let vis = VisibilitySet::compute_with_budget_and_hysteresis(
            &mol,
            &octree,
            &cam,
            1080.0,
            &sel,
            &anchors,
            &policy,
            ProxyDrawBudget {
                max_drawn_instances: 60,
                viewport_pixels: 1920 * 1080,
            },
            Some(&mut prev_lods),
        );

        assert!(
            vis.full_sphere_ids.contains(&7),
            "selected atom must be forced fine"
        );
        assert!(
            vis.full_sphere_ids.contains(&42),
            "measurement anchor must be forced fine"
        );
        assert!(
            vis.total_visible() <= 60,
            "drawn instances {} must respect proxy budget 60",
            vis.total_visible()
        );
        // core 总数与选择集绝对不变
        assert_eq!(mol.atom_count(), 500);
        assert_eq!(sel.len(), 1);
        assert!(sel.is_selected(AtomId(7)));
    }

    #[test]
    fn verify_p4_07_100m_panorama_budget_proxy_click_refinement_and_negative_guards() {
        // 1. 边界：100M 全景全在视锥内时必须限制实际绘制实例数，不能只靠 frustum
        let plan_100m = plan_proxy_sampling(
            100_000_000,
            128,
            ProxyDrawBudget {
                max_drawn_instances: 500_000,
                viewport_pixels: 1920 * 1080,
            },
        );
        assert_eq!(plan_100m.total_core_atoms, 100_000_000);
        assert!(plan_100m.estimated_drawn_instances <= 500_000);
        assert!(plan_100m.proxy_keep_rate > 0.0 && plan_100m.proxy_keep_rate < 0.01);
        // 稳定哈希跨次调用完全确定
        assert_eq!(stable_atom_hash(123_456), stable_atom_hash(123_456));

        // 2. LOD 代理点击回读细化：必须精确返回沿射线最近的真实原子，而非随机原子
        let mut mol = Molecule::new();
        // 3 个原子排在 Z 轴上：Atom 0 在 z=0（最远），Atom 1 在 z=10（最近相机），Atom 2 在 x=50（偏离射线）
        mol.atoms
            .push(PositionAngstrom([0.0, 0.0, 0.0]), ElementIndex(6), 0, 0, 0)
            .unwrap();
        mol.atoms
            .push(PositionAngstrom([0.0, 0.0, 10.0]), ElementIndex(6), 0, 0, 0)
            .unwrap();
        mol.atoms
            .push(PositionAngstrom([50.0, 0.0, 5.0]), ElementIndex(6), 0, 0, 0)
            .unwrap();

        let octree = Octree::build(&mol, 16, 4);
        let cam = Camera {
            eye: nalgebra::Point3::new(0.0, 0.0, 100.0),
            target: nalgebra::Point3::new(0.0, 0.0, 0.0),
            ..Default::default()
        };
        let mut vp = [0.0f32; 16];
        vp.copy_from_slice(cam.wgpu_view_proj_matrix().as_slice());
        let vis_nodes = octree.query(&Frustum::from_view_proj(&vp));
        assert_eq!(vis_nodes.nodes.len(), 1);
        let proxy = &vis_nodes.nodes[0];

        // 沿 -Z 射线命中，必须精确细化返回最近原子 AtomId(1)
        let hit_a = refine_proxy_pick(&mol, proxy, [0.0, 0.0, 100.0], [0.0, 0.0, -1.0], 1.0)
            .expect("must hit front atom");
        let hit_b = refine_proxy_pick(&mol, proxy, [0.0, 0.0, 100.0], [0.0, 0.0, -1.0], 1.0)
            .expect("must deterministically hit same front atom");
        assert_eq!(hit_a.atom_id, AtomId(1));
        assert_eq!(hit_a.atom_id, hit_b.atom_id);

        // 3. 反例：射线偏离代理内全部真实原子必须返回 None（绝不返回随机 atom）；非法输入安全无 NaN
        assert!(
            refine_proxy_pick(&mol, proxy, [20.0, 20.0, 100.0], [0.0, 0.0, -1.0], 1.0).is_none()
        );
        assert!(refine_proxy_pick(&mol, proxy, [0.0, 0.0, 100.0], [0.0, 0.0, 0.0], 1.0).is_none());
        assert_eq!(LodPolicy::project_radius_px(1.5, 0.0, 1.0, 0.0), 0.0);
        assert_eq!(
            LodPolicy::project_radius_px(f32::NAN, 10.0, 1.0, 1080.0),
            0.0
        );
        assert!(!stable_hash_should_keep(0, -1.0));
        assert!(!stable_hash_should_keep(0, f64::NAN));
    }
}
