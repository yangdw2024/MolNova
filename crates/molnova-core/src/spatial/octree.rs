//! Octree — 保守包围盒八叉树空间索引 (F5-02 / P4-06)
//!
//! 满足 F5-02 与 P4-06 规范契约：
//! - `OctreeNode { bbox, atom_count, children, tile_ranges, lod_proxy }`（同时保留 `min/max/atom_indices` 向后兼容）
//! - `Octree::build` & `Octree::query(&frustum) -> VisibleNodes`
//! - 同视角/同数据下查询结果顺序完全确定；支持零跨度、近/远平面与相机进入 bbox 场景

use crate::molecule::Molecule;
use crate::spatial::frustum::{Frustum, FrustumContainment};

/// 世界坐标三维包围盒（f64 精度）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb3 {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb3 {
    pub fn new(min: [f64; 3], max: [f64; 3]) -> Self {
        Self { min, max }
    }

    pub fn center(&self) -> [f64; 3] {
        [
            0.5 * (self.min[0] + self.max[0]),
            0.5 * (self.min[1] + self.max[1]),
            0.5 * (self.min[2] + self.max[2]),
        ]
    }

    pub fn extents(&self) -> [f64; 3] {
        [
            0.5 * (self.max[0] - self.min[0]),
            0.5 * (self.max[1] - self.min[1]),
            0.5 * (self.max[2] - self.min[2]),
        ]
    }

    pub fn contains_point(&self, p: [f64; 3]) -> bool {
        p[0] >= self.min[0]
            && p[0] <= self.max[0]
            && p[1] >= self.min[1]
            && p[1] <= self.max[1]
            && p[2] >= self.min[2]
            && p[2] <= self.max[2]
    }

    pub fn is_valid(&self) -> bool {
        (0..3).all(|k| {
            self.min[k].is_finite() && self.max[k].is_finite() && self.min[k] <= self.max[k]
        })
    }
}

/// 叶节点关联的连续 Tile / Atom 范围描述（P4-06 契约字段）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileRange {
    pub tile_id: u32,
    pub first_atom_id: u32,
    pub atom_count: u32,
}

/// 节点粗略 LOD 代理描述（用于全景/远景预算绘制与代理抽样）
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LodProxy {
    pub centroid: [f64; 3],
    pub bounding_radius: f64,
    pub representative_element: u8,
    pub atom_count: usize,
}

#[derive(Debug, Clone)]
pub struct OctreeNode {
    pub node_id: u32,
    pub bbox: Aabb3,
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub atom_count: usize,
    pub atom_indices: Vec<u32>,
    pub tile_ranges: Vec<TileRange>,
    pub lod_proxy: LodProxy,
    pub children: Vec<OctreeNode>,
}

/// 视锥查询返回的可见叶节点条目（顺序完全确定）
#[derive(Debug, Clone)]
pub struct VisibleNode {
    pub node_id: u32,
    pub bbox: Aabb3,
    pub atom_count: usize,
    pub containment: FrustumContainment,
    pub tile_ranges: Vec<TileRange>,
    pub atom_indices: Vec<u32>,
    pub lod_proxy: LodProxy,
}

/// P4-06 契约返回类型：`query(frustum) -> VisibleNodes`
#[derive(Debug, Clone, Default)]
pub struct VisibleNodes {
    pub nodes: Vec<VisibleNode>,
    pub total_candidate_atoms: usize,
    pub culled_subtrees: usize,
}

impl VisibleNodes {
    pub fn collect_atom_ids(&self) -> Vec<u32> {
        let mut ids = Vec::with_capacity(self.total_candidate_atoms);
        for n in &self.nodes {
            ids.extend_from_slice(&n.atom_indices);
        }
        ids
    }
}

#[derive(Debug, Clone)]
pub struct Octree {
    pub root: Option<OctreeNode>,
    pub max_leaf_atoms: usize,
    pub max_depth: usize,
}

impl Octree {
    /// 从真实 Molecule 构建八叉树空间索引（F5-02 / P4-06 契约方法，默认保守扩展 2.5 Å 覆盖 VDW 半径）
    pub fn build(mol: &Molecule, max_leaf_atoms: usize, max_depth: usize) -> Self {
        Self::build_with_padding(mol, max_leaf_atoms, max_depth, 2.5)
    }

    /// 支持自定义包围盒扩展容差（例如 `padding = 0.0` 测试零跨度 `extents = 0` 边界）
    pub fn build_with_padding(
        mol: &Molecule,
        max_leaf_atoms: usize,
        max_depth: usize,
        padding_angstrom: f64,
    ) -> Self {
        let n = mol.atoms.len();
        if n == 0 {
            return Self {
                root: None,
                max_leaf_atoms,
                max_depth,
            };
        }

        let pad = padding_angstrom.max(0.0);
        let indices: Vec<u32> = (0..n as u32).collect();
        let elements: Vec<u8> = mol.atoms.elements.iter().map(|e| e.0).collect();
        let mut next_node_id = 0u32;
        let root = Self::build_node(
            &mol.atoms.positions,
            &elements,
            indices,
            0,
            max_leaf_atoms.max(1),
            max_depth,
            pad,
            &mut next_node_id,
        );

        Self {
            root: Some(root),
            max_leaf_atoms,
            max_depth,
        }
    }

    fn compute_tight_bbox_and_proxy(
        positions: &[f64],
        elements: &[u8],
        indices: &[u32],
        pad: f64,
    ) -> (Aabb3, LodProxy) {
        let mut min_b = [f64::INFINITY; 3];
        let mut max_b = [f64::NEG_INFINITY; 3];
        let mut sum = [0.0f64; 3];
        for &id in indices {
            let p = (id as usize) * 3;
            let x = positions[p];
            let y = positions[p + 1];
            let z = positions[p + 2];
            min_b[0] = min_b[0].min(x);
            min_b[1] = min_b[1].min(y);
            min_b[2] = min_b[2].min(z);
            max_b[0] = max_b[0].max(x);
            max_b[1] = max_b[1].max(y);
            max_b[2] = max_b[2].max(z);
            sum[0] += x;
            sum[1] += y;
            sum[2] += z;
        }
        let n = indices.len().max(1) as f64;
        let centroid = [sum[0] / n, sum[1] / n, sum[2] / n];
        let padded_min = [min_b[0] - pad, min_b[1] - pad, min_b[2] - pad];
        let padded_max = [max_b[0] + pad, max_b[1] + pad, max_b[2] + pad];
        let bbox = Aabb3::new(padded_min, padded_max);
        let ext = bbox.extents();
        let bounding_radius = (ext[0] * ext[0] + ext[1] * ext[1] + ext[2] * ext[2]).sqrt();
        let representative_element = indices
            .first()
            .and_then(|&id| elements.get(id as usize).copied())
            .unwrap_or(6);

        let proxy = LodProxy {
            centroid,
            bounding_radius,
            representative_element,
            atom_count: indices.len(),
        };
        (bbox, proxy)
    }

    fn compress_tile_ranges(indices: &[u32], tile_size: u32) -> Vec<TileRange> {
        if indices.is_empty() {
            return Vec::new();
        }
        let ts = tile_size.max(1);
        let mut ranges: Vec<TileRange> = Vec::new();
        for &id in indices {
            let tile_id = id / ts;
            if let Some(last) = ranges.last_mut()
                && last.tile_id == tile_id
                && last.first_atom_id + last.atom_count == id
            {
                last.atom_count += 1;
                continue;
            }
            ranges.push(TileRange {
                tile_id,
                first_atom_id: id,
                atom_count: 1,
            });
        }
        ranges
    }

    #[allow(clippy::too_many_arguments)]
    fn build_node(
        positions: &[f64],
        elements: &[u8],
        indices: Vec<u32>,
        depth: usize,
        max_leaf: usize,
        max_depth: usize,
        pad: f64,
        next_node_id: &mut u32,
    ) -> OctreeNode {
        let node_id = *next_node_id;
        *next_node_id = next_node_id.wrapping_add(1);

        let count = indices.len();
        let (bbox, lod_proxy) =
            Self::compute_tight_bbox_and_proxy(positions, elements, &indices, pad);
        let min_f32 = [bbox.min[0] as f32, bbox.min[1] as f32, bbox.min[2] as f32];
        let max_f32 = [bbox.max[0] as f32, bbox.max[1] as f32, bbox.max[2] as f32];

        // 零跨度（所有点完全重合）或达到叶容量/深度限制时直接封叶
        let is_zero_extent = (bbox.max[0] - bbox.min[0]).abs() <= 1e-12
            && (bbox.max[1] - bbox.min[1]).abs() <= 1e-12
            && (bbox.max[2] - bbox.min[2]).abs() <= 1e-12;

        if count <= max_leaf || depth >= max_depth || is_zero_extent {
            let tile_ranges = Self::compress_tile_ranges(&indices, 4096);
            return OctreeNode {
                node_id,
                bbox,
                min: min_f32,
                max: max_f32,
                atom_count: count,
                atom_indices: indices,
                tile_ranges,
                lod_proxy,
                children: Vec::new(),
            };
        }

        let mid = bbox.center();
        let mut buckets: [Vec<u32>; 8] = Default::default();
        for id in &indices {
            let p = (*id as usize) * 3;
            let x = positions[p];
            let y = positions[p + 1];
            let z = positions[p + 2];
            let oct = ((x >= mid[0]) as usize)
                | (((y >= mid[1]) as usize) << 1)
                | (((z >= mid[2]) as usize) << 2);
            buckets[oct].push(*id);
        }

        // 若全部原子落入同一个子象限（例如大量重合点 + pad>0），避免无意义退化递归，直接作为叶节点
        let non_empty_buckets = buckets.iter().filter(|b| !b.is_empty()).count();
        if non_empty_buckets <= 1 {
            let tile_ranges = Self::compress_tile_ranges(&indices, 4096);
            return OctreeNode {
                node_id,
                bbox,
                min: min_f32,
                max: max_f32,
                atom_count: count,
                atom_indices: indices,
                tile_ranges,
                lod_proxy,
                children: Vec::new(),
            };
        }

        let mut children = Vec::with_capacity(non_empty_buckets);
        for bucket in buckets {
            if bucket.is_empty() {
                continue;
            }
            children.push(Self::build_node(
                positions,
                elements,
                bucket,
                depth + 1,
                max_leaf,
                max_depth,
                pad,
                next_node_id,
            ));
        }

        OctreeNode {
            node_id,
            bbox,
            min: min_f32,
            max: max_f32,
            atom_count: count,
            atom_indices: Vec::new(),
            tile_ranges: Vec::new(),
            lod_proxy,
            children,
        }
    }

    /// P4-06 契约方法：保守视锥剔除查询，按确定性前序返回所有可见叶节点
    pub fn query(&self, frustum: &Frustum) -> VisibleNodes {
        let mut result = VisibleNodes::default();
        if let Some(root) = &self.root {
            Self::query_visible_nodes(root, frustum, false, &mut result);
        }
        result
    }

    fn query_visible_nodes(
        node: &OctreeNode,
        frustum: &Frustum,
        parent_inside: bool,
        out: &mut VisibleNodes,
    ) {
        let containment = if parent_inside {
            FrustumContainment::Inside
        } else {
            frustum.classify_aabb_f64(node.bbox.min, node.bbox.max)
        };

        if containment == FrustumContainment::Outside {
            out.culled_subtrees += 1;
            return;
        }

        if node.children.is_empty() {
            out.total_candidate_atoms += node.atom_count;
            out.nodes.push(VisibleNode {
                node_id: node.node_id,
                bbox: node.bbox,
                atom_count: node.atom_count,
                containment,
                tile_ranges: node.tile_ranges.clone(),
                atom_indices: node.atom_indices.clone(),
                lod_proxy: node.lod_proxy,
            });
        } else {
            let now_inside = containment == FrustumContainment::Inside;
            for ch in &node.children {
                Self::query_visible_nodes(ch, frustum, now_inside, out);
            }
        }
    }

    /// 视锥剔除查询：返回所有可能可见的 AtomId（F5-02 契约兼容方法）
    /// Query candidate atom indices whose leaf AABBs intersect a sphere `(center, radius)`.
    pub fn query_sphere(&self, center: [f64; 3], radius: f64) -> Vec<u32> {
        let mut out = Vec::new();
        if !radius.is_finite() || radius <= 0.0 || !center.iter().all(|v| v.is_finite()) {
            return out;
        }
        let Some(root) = &self.root else {
            return out;
        };
        let r2 = radius * radius;
        fn recurse(node: &OctreeNode, center: [f64; 3], r2: f64, out: &mut Vec<u32>) {
            let mut d2 = 0.0f64;
            for (i, &c) in center.iter().enumerate() {
                let mn = node.bbox.min[i];
                let mx = node.bbox.max[i];
                if c < mn {
                    let d = mn - c;
                    d2 += d * d;
                } else if c > mx {
                    let d = c - mx;
                    d2 += d * d;
                }
            }
            if d2 > r2 {
                return;
            }
            if node.children.is_empty() {
                out.extend_from_slice(&node.atom_indices);
            } else {
                for ch in &node.children {
                    recurse(ch, center, r2, out);
                }
            }
        }
        recurse(root, center, r2, &mut out);
        out
    }

    /// Pick the closest atom hit along ray `origin + t * dir` (`t in [0, max_dist]`)
    /// treating each atom as a sphere of radius `hit_radius`.
    /// Uses slab ray-AABB pruning on internal octree nodes and honors `filter_mask` when provided.
    pub fn ray_pick_closest(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        max_dist: f64,
        hit_radius: f64,
        positions: &[f64],
        filter_mask: Option<&[bool]>,
    ) -> Option<(u32, f64)> {
        if !max_dist.is_finite()
            || max_dist <= 0.0
            || !hit_radius.is_finite()
            || hit_radius <= 0.0
            || !origin.iter().all(|v| v.is_finite())
            || !dir.iter().all(|v| v.is_finite())
        {
            return None;
        }
        let dir_len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
        if dir_len <= 1e-12 {
            return None;
        }
        let d = [dir[0] / dir_len, dir[1] / dir_len, dir[2] / dir_len];
        let inv = [
            if d[0].abs() > 1e-12 { 1.0 / d[0] } else { f64::INFINITY },
            if d[1].abs() > 1e-12 { 1.0 / d[1] } else { f64::INFINITY },
            if d[2].abs() > 1e-12 { 1.0 / d[2] } else { f64::INFINITY },
        ];
        let Some(root) = &self.root else {
            return None;
        };

        fn ray_aabb_hit(
            origin: [f64; 3],
            inv: [f64; 3],
            d: [f64; 3],
            bbox: &Aabb3,
            pad: f64,
            t_max: f64,
        ) -> bool {
            let mut tmin = 0.0f64;
            let mut tmax = t_max;
            for i in 0..3 {
                let mn = bbox.min[i] - pad;
                let mx = bbox.max[i] + pad;
                if d[i].abs() <= 1e-12 {
                    if origin[i] < mn || origin[i] > mx {
                        return false;
                    }
                    continue;
                }
                let mut t0 = (mn - origin[i]) * inv[i];
                let mut t1 = (mx - origin[i]) * inv[i];
                if t0 > t1 {
                    std::mem::swap(&mut t0, &mut t1);
                }
                tmin = tmin.max(t0);
                tmax = tmax.min(t1);
                if tmin > tmax {
                    return false;
                }
            }
            true
        }

        struct RayCtx<'a> {
            origin: [f64; 3],
            dir: [f64; 3],
            inv: [f64; 3],
            hit_radius: f64,
            r2: f64,
            positions: &'a [f64],
            filter_mask: Option<&'a [bool]>,
            best: Option<(u32, f64)>,
            best_t: f64,
        }

        fn recurse(node: &OctreeNode, ctx: &mut RayCtx<'_>) {
            if !ray_aabb_hit(ctx.origin, ctx.inv, ctx.dir, &node.bbox, ctx.hit_radius, ctx.best_t) {
                return;
            }
            if node.children.is_empty() {
                for &idx in &node.atom_indices {
                    let i = idx as usize;
                    if let Some(mask) = ctx.filter_mask
                        && !mask.get(i).copied().unwrap_or(false)
                    {
                        continue;
                    }
                    let base = i * 3;
                    if base + 2 >= ctx.positions.len() {
                        continue;
                    }
                    let oc = [
                        ctx.positions[base] - ctx.origin[0],
                        ctx.positions[base + 1] - ctx.origin[1],
                        ctx.positions[base + 2] - ctx.origin[2],
                    ];
                    let proj = oc[0] * ctx.dir[0] + oc[1] * ctx.dir[1] + oc[2] * ctx.dir[2];
                    if proj < -ctx.hit_radius || proj > ctx.best_t + ctx.hit_radius {
                        continue;
                    }
                    let oc2 = oc[0] * oc[0] + oc[1] * oc[1] + oc[2] * oc[2];
                    let perp2 = oc2 - proj * proj;
                    if perp2 <= ctx.r2 {
                        let thc = (ctx.r2 - perp2).max(0.0).sqrt();
                        let t_hit = if proj - thc >= 0.0 {
                            proj - thc
                        } else if proj + thc >= 0.0 {
                            0.0
                        } else {
                            continue;
                        };
                        if t_hit <= ctx.best_t
                            && (ctx.best.is_none_or(|(bi, bt)| t_hit < bt || (t_hit == bt && idx < bi)))
                        {
                            ctx.best_t = t_hit;
                            ctx.best = Some((idx, t_hit));
                        }
                    }
                }
            } else {
                for ch in &node.children {
                    recurse(ch, ctx);
                }
            }
        }

        let mut ctx = RayCtx {
            origin,
            dir: d,
            inv,
            hit_radius,
            r2: hit_radius * hit_radius,
            positions,
            filter_mask,
            best: None,
            best_t: max_dist,
        };
        recurse(root, &mut ctx);
        ctx.best
    }

    pub fn query_frustum(&self, frustum: &Frustum) -> Vec<u32> {
        self.query(frustum).collect_atom_ids()
    }
}

#[cfg(test)]
mod ray_pick_tests {
    use super::*;

    #[test]
    fn ray_pick_closest_matches_bruteforce_and_respects_filter_mask() {
        let mut mol = Molecule::new();
        let pts = [
            [0.0, 0.0, 5.0],
            [0.4, 0.0, 12.0],
            [0.0, 0.0, 20.0],
            [8.0, 8.0, 8.0],
            [-0.2, 0.2, 8.0],
        ];
        for p in pts {
            let _ = mol.atoms.push(
                crate::atom::PositionAngstrom([p[0], p[1], p[2]]),
                crate::atom::ElementIndex(6),
                0,
                0,
                0,
            );
        }
        let tree = Octree::build(&mol, 2, 6);
        let origin = [0.0, 0.0, 0.0];
        let dir = [0.0, 0.0, 1.0];
        let r = 1.5;

        // Without filter: atom 0 at z=5 is closest hit (t = 3.5)
        let hit = tree.ray_pick_closest(origin, dir, 50.0, r, &mol.atoms.positions, None);
        assert!(hit.is_some());
        let (idx, t) = hit.unwrap();
        assert_eq!(idx, 0);
        assert!((t - 3.5).abs() < 1e-6);

        // With filter excluding atom 0: atom 4 at (-0.2, 0.2, 8.0) wins over atom 1 at z=12
        let mask = [false, true, true, true, true];
        let hit_f = tree.ray_pick_closest(origin, dir, 50.0, r, &mol.atoms.positions, Some(&mask));
        let (idx_f, _) = hit_f.unwrap();
        assert_eq!(idx_f, 4);

        // Brute-force comparison on off-axis ray
        let rdir: [f64; 3] = [0.03, -0.02, 1.0];
        let len = (rdir[0] * rdir[0] + rdir[1] * rdir[1] + rdir[2] * rdir[2]).sqrt();
        let d = [rdir[0] / len, rdir[1] / len, rdir[2] / len];
        let mut bf: Option<(u32, f64)> = None;
        for (i, p) in pts.iter().enumerate() {
            let oc = [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
            let proj = oc[0] * d[0] + oc[1] * d[1] + oc[2] * d[2];
            let oc2 = oc[0] * oc[0] + oc[1] * oc[1] + oc[2] * oc[2];
            let perp2 = oc2 - proj * proj;
            if perp2 <= r * r {
                let thc = (r * r - perp2).max(0.0).sqrt();
                let t_hit = (proj - thc).max(0.0);
                if bf.is_none_or(|(_, bt)| t_hit < bt) {
                    bf = Some((i as u32, t_hit));
                }
            }
        }
        let oct_hit = tree.ray_pick_closest(origin, rdir, 50.0, r, &mol.atoms.positions, None);
        assert_eq!(oct_hit.map(|(i, _)| i), bf.map(|(i, _)| i));
        assert!((oct_hit.unwrap().1 - bf.unwrap().1).abs() < 1e-6);
    }


}
