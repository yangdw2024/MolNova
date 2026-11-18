//! Frustum — 6 平面视锥体提取与保守 AABB 相交测试
//!
//! 满足 F5-02 规范契约：
//! - `Frustum::intersects_aabb`
//! - 使用 Gribb-Hartmann 平面提取 + p-vertex 最远角点测试，绝不误剔除跨边界 AABB

#[derive(Debug, Clone, Copy)]
pub struct Plane {
    pub normal: [f32; 3],
    pub d: f32,
}

impl Plane {
    pub fn normalize(mut self) -> Self {
        let len = (self.normal[0] * self.normal[0]
            + self.normal[1] * self.normal[1]
            + self.normal[2] * self.normal[2])
            .sqrt();
        if len > 1e-8 {
            self.normal[0] /= len;
            self.normal[1] /= len;
            self.normal[2] /= len;
            self.d /= len;
        }
        self
    }

    #[inline]
    pub fn distance_to_point(&self, p: [f32; 3]) -> f32 {
        self.normal[0] * p[0] + self.normal[1] * p[1] + self.normal[2] * p[2] + self.d
    }
}

/// 6 平面视锥体（Left, Right, Bottom, Top, Near, Far）
#[derive(Debug, Clone, Copy)]
pub struct Frustum {
    pub planes: [Plane; 6],
}

impl Frustum {
    /// 从列主序 4x4 view_proj 矩阵（WebGPU [0, 1] 深度）提取 6 个视锥平面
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

    /// 保守 AABB 相交测试（F5-02 契约方法）
    ///
    /// 对每个平面取 AABB 的最远正角点（p-vertex）测试，若 p-vertex 在平面外侧则完全不可见；
    /// 跨边界 AABB 恒返回 true，绝不误剔除。
    pub fn intersects_aabb(&self, min: [f32; 3], max: [f32; 3]) -> bool {
        for p in &self.planes {
            let px = if p.normal[0] >= 0.0 { max[0] } else { min[0] };
            let py = if p.normal[1] >= 0.0 { max[1] } else { min[1] };
            let pz = if p.normal[2] >= 0.0 { max[2] } else { min[2] };
            if p.distance_to_point([px, py, pz]) < -1e-4 {
                return false;
            }
        }
        true
    }
}
