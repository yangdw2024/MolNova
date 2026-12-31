//! Frustum — 6 平面视锥体提取与保守 AABB plane-radius 相交测试 (F5-02 / P4-06)
//!
//! 满足 F5-02 与 P4-06 规范契约：
//! - `Frustum::from_view_proj`（Gribb-Hartmann 提取，WebGPU `[0, 1]` 深度范围）
//! - `Frustum::classify_aabb_f64` / `Frustum::intersects_aabb`
//! - AABB plane-radius 测试：`dist + sum(|n_i| * e_i) < 0` 视为完全不可见，
//!   跨平面大节点、近/远裁剪面、相机位于 bbox 内部、零跨度 `extents=0` 绝不误剔除

/// 视锥体对 AABB 的保守分类结果
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrustumContainment {
    /// 完全在至少一个裁剪平面外侧（安全剔除）
    Outside,
    /// 跨越至少一个裁剪平面（保守保留，不得误剔）
    Intersecting,
    /// 完全位于全部 6 个裁剪平面内侧
    Inside,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    pub normal: [f32; 3],
    pub d: f32,
}

impl Plane {
    pub fn normalize(mut self) -> Self {
        let len = ((self.normal[0] as f64).powi(2)
            + (self.normal[1] as f64).powi(2)
            + (self.normal[2] as f64).powi(2))
        .sqrt();
        if len > 1e-12 {
            self.normal[0] = (self.normal[0] as f64 / len) as f32;
            self.normal[1] = (self.normal[1] as f64 / len) as f32;
            self.normal[2] = (self.normal[2] as f64 / len) as f32;
            self.d = (self.d as f64 / len) as f32;
        }
        self
    }

    #[inline]
    pub fn distance_to_point(&self, p: [f32; 3]) -> f32 {
        self.normal[0] * p[0] + self.normal[1] * p[1] + self.normal[2] * p[2] + self.d
    }

    #[inline]
    pub fn distance_to_point_f64(&self, p: [f64; 3]) -> f64 {
        (self.normal[0] as f64) * p[0]
            + (self.normal[1] as f64) * p[1]
            + (self.normal[2] as f64) * p[2]
            + (self.d as f64)
    }

    #[inline]
    pub fn is_valid(&self) -> bool {
        self.normal.iter().all(|v| v.is_finite())
            && self.d.is_finite()
            && (self.normal[0] * self.normal[0]
                + self.normal[1] * self.normal[1]
                + self.normal[2] * self.normal[2])
                > 1e-12
    }
}

/// 6 平面视锥体（Left, Right, Bottom, Top, Near, Far）
#[derive(Debug, Clone, Copy)]
pub struct Frustum {
    pub planes: [Plane; 6],
}

impl Frustum {
    /// 从列主序 4x4 view_proj 矩阵（WebGPU `[0, 1]` 深度）提取 6 个视锥平面
    pub fn from_view_proj(m: &[f32; 16]) -> Self {
        // 列主序索引：row r, col c => m[c * 4 + r]
        let row = |r: usize| [m[r], m[4 + r], m[8 + r], m[12 + r]];
        let r0 = row(0);
        let r1 = row(1);
        let r2 = row(2);
        let r3 = row(3);

        let make = |a: [f32; 4], b: [f32; 4], add: bool| {
            let s = if add { 1.0 } else { -1.0 };
            Plane {
                normal: [a[0] + s * b[0], a[1] + s * b[1], a[2] + s * b[2]],
                d: a[3] + s * b[3],
            }
            .normalize()
        };

        Self {
            planes: [
                make(r3, r0, true),  // Left:   r3 + r0 >= 0
                make(r3, r0, false), // Right:  r3 - r0 >= 0
                make(r3, r1, true),  // Bottom: r3 + r1 >= 0
                make(r3, r1, false), // Top:    r3 - r1 >= 0
                Plane {
                    normal: [r2[0], r2[1], r2[2]],
                    d: r2[3],
                }
                .normalize(), // Near (WebGPU z >= 0): r2 >= 0
                make(r3, r2, false), // Far:    r3 - r2 >= 0
            ],
        }
    }

    /// 检查 6 个平面是否均有限且非退化
    pub fn is_valid(&self) -> bool {
        self.planes.iter().all(Plane::is_valid)
    }

    /// 精确点（或带球半径）视锥测试，用于逐原子 brute-force 参照校验
    pub fn contains_sphere_f64(&self, center: [f64; 3], radius: f64) -> bool {
        if !center.iter().all(|v| v.is_finite()) || !radius.is_finite() {
            return false;
        }
        let r = radius.max(0.0);
        for p in &self.planes {
            if !p.is_valid() {
                return true;
            }
            if p.distance_to_point_f64(center) + r < -1e-6 {
                return false;
            }
        }
        true
    }

    /// P4-06 契约算法：AABB plane-radius 保守测试（f64 精度）
    ///
    /// 令中心 `c = (min + max) * 0.5`，半边长 `e = (max - min) * 0.5`（支持 `e == 0` 退化点）：
    /// - 投影半径 `r = |n_x| * e_x + |n_y| * e_y + |n_z| * e_z`
    /// - 若 `dist(c) + r < -eps` 则 AABB 完全在平面外侧 -> `Outside`
    /// - 若 `dist(c) - r < 0` 则跨平面 -> `Intersecting`
    /// - 若 6 个平面均满足 `dist(c) - r >= 0` -> `Inside`
    pub fn classify_aabb_f64(&self, min: [f64; 3], max: [f64; 3]) -> FrustumContainment {
        for k in 0..3 {
            if !min[k].is_finite() || !max[k].is_finite() || min[k] > max[k] {
                return FrustumContainment::Outside;
            }
        }
        let center = [
            0.5 * (min[0] + max[0]),
            0.5 * (min[1] + max[1]),
            0.5 * (min[2] + max[2]),
        ];
        let extents = [
            0.5 * (max[0] - min[0]),
            0.5 * (max[1] - min[1]),
            0.5 * (max[2] - min[2]),
        ];

        let mut all_inside = true;
        for p in &self.planes {
            if !p.is_valid() {
                all_inside = false;
                continue;
            }
            let dist = p.distance_to_point_f64(center);
            let radius = (p.normal[0] as f64).abs() * extents[0]
                + (p.normal[1] as f64).abs() * extents[1]
                + (p.normal[2] as f64).abs() * extents[2];
            // 保守容差 1e-4 防止浮点舍入误剔除贴近裁剪面的节点
            if dist + radius < -1e-4 {
                return FrustumContainment::Outside;
            }
            if dist - radius < 0.0 {
                all_inside = false;
            }
        }

        if all_inside {
            FrustumContainment::Inside
        } else {
            FrustumContainment::Intersecting
        }
    }

    /// 保守 AABB 相交测试（F5-02 / P4-06 契约方法）
    pub fn intersects_aabb(&self, min: [f32; 3], max: [f32; 3]) -> bool {
        self.classify_aabb_f64(
            [min[0] as f64, min[1] as f64, min[2] as f64],
            [max[0] as f64, max[1] as f64, max[2] as f64],
        ) != FrustumContainment::Outside
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    fn identity_col_major() -> [f32; 16] {
        [
            1.0, 0.0, 0.0, 0.0,
            0.0, 1.0, 0.0, 0.0,
            0.0, 0.0, 1.0, 0.0,
            0.0, 0.0, 0.0, 1.0,
        ]
    }

    #[test]
    fn webgpu_ndc_frustum_classifies_inside_outside_and_intersecting() {
        let frustum = Frustum::from_view_proj(&identity_col_major());
        assert!(frustum.is_valid());
        for plane in &frustum.planes {
            let nlen = (plane.normal[0].powi(2)
                + plane.normal[1].powi(2)
                + plane.normal[2].powi(2))
            .sqrt();
            assert!((nlen - 1.0).abs() < 1e-5);
        }

        // Strictly inside WebGPU [x,y in -1..1, z in 0..1]
        assert_eq!(
            frustum.classify_aabb_f64([-0.5, -0.5, 0.2], [0.5, 0.5, 0.8]),
            FrustumContainment::Inside
        );
        assert!(frustum.intersects_aabb([-0.5, -0.5, 0.2], [0.5, 0.5, 0.8]));

        // Outside each of the 6 clip planes (including WebGPU near z < 0)
        for (mn, mx) in [
            ([-2.0, -0.5, 0.2], [-1.1, 0.5, 0.8]), // left
            ([1.1, -0.5, 0.2], [2.0, 0.5, 0.8]),   // right
            ([-0.5, -2.0, 0.2], [0.5, -1.1, 0.8]), // bottom
            ([-0.5, 1.1, 0.2], [0.5, 2.0, 0.8]),   // top
            ([-0.5, -0.5, -1.0], [0.5, 0.5, -0.1]), // near (z < 0)
            ([-0.5, -0.5, 1.1], [0.5, 0.5, 2.0]),  // far (z > 1)
        ] {
            assert_eq!(frustum.classify_aabb_f64(mn, mx), FrustumContainment::Outside);
            assert!(!frustum.intersects_aabb(
                [mn[0] as f32, mn[1] as f32, mn[2] as f32],
                [mx[0] as f32, mx[1] as f32, mx[2] as f32],
            ));
        }

        // Straddling the near plane and encompassing the entire frustum
        assert_eq!(
            frustum.classify_aabb_f64([-0.5, -0.5, -0.5], [0.5, 0.5, 0.5]),
            FrustumContainment::Intersecting
        );
        assert_eq!(
            frustum.classify_aabb_f64([-5.0, -5.0, -5.0], [5.0, 5.0, 5.0]),
            FrustumContainment::Intersecting
        );
    }

    #[test]
    fn degenerate_boxes_spheres_and_zero_matrix_behave_conservatively() {
        let frustum = Frustum::from_view_proj(&identity_col_major());

        // Zero-extent point AABBs
        assert_eq!(
            frustum.classify_aabb_f64([0.0, 0.0, 0.5], [0.0, 0.0, 0.5]),
            FrustumContainment::Inside
        );
        assert_eq!(
            frustum.classify_aabb_f64([2.0, 0.0, 0.5], [2.0, 0.0, 0.5]),
            FrustumContainment::Outside
        );

        // Inverted and non-finite AABBs rejected as Outside
        assert_eq!(
            frustum.classify_aabb_f64([0.5, 0.0, 0.2], [-0.5, 0.0, 0.8]),
            FrustumContainment::Outside
        );
        assert_eq!(
            frustum.classify_aabb_f64([f64::NAN, 0.0, 0.2], [0.5, 0.5, 0.8]),
            FrustumContainment::Outside
        );

        // Sphere tests including non-finite and negative-radius clamp
        assert!(frustum.contains_sphere_f64([0.0, 0.0, 0.5], -1.0));
        assert!(frustum.contains_sphere_f64([1.2, 0.0, 0.5], 0.25));
        assert!(!frustum.contains_sphere_f64([1.5, 0.0, 0.5], 0.25));
        assert!(!frustum.contains_sphere_f64([f64::INFINITY, 0.0, 0.5], 0.1));
        assert!(!frustum.contains_sphere_f64([0.0, 0.0, 0.5], f64::NAN));

        // Zero/degenerate matrix never falsely culls finite boxes
        let invalid = Frustum::from_view_proj(&[0.0; 16]);
        assert!(!invalid.is_valid());
        assert_eq!(
            invalid.classify_aabb_f64([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]),
            FrustumContainment::Intersecting
        );
        assert!(invalid.contains_sphere_f64([100.0, 0.0, 0.0], 0.0));
    }
}
