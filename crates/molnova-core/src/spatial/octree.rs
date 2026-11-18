//! Octree — 保守包围盒八叉树空间索引
//!
//! 满足 F5-02 规范契约：
//! - `Octree::build`
//! - 支持任意规模分子构建，叶节点保存真实 AtomId 索引，绝不丢失原子

use crate::molecule::Molecule;
use crate::spatial::frustum::Frustum;

#[derive(Debug, Clone)]
pub struct OctreeNode {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub atom_count: usize,
    pub atom_indices: Vec<u32>,
    pub children: Vec<OctreeNode>,
}

#[derive(Debug, Clone)]
pub struct Octree {
    pub root: Option<OctreeNode>,
    pub max_leaf_atoms: usize,
    pub max_depth: usize,
}

impl Octree {
    /// 从真实 Molecule 构建八叉树空间索引（F5-02 契约方法）
    pub fn build(mol: &Molecule, max_leaf_atoms: usize, max_depth: usize) -> Self {
        let n = mol.atoms.len();
        if n == 0 {
            return Self {
                root: None,
                max_leaf_atoms,
                max_depth,
            };
        }

        let mut min_b = [f32::INFINITY; 3];
        let mut max_b = [-f32::INFINITY; 3];
        let mut indices = Vec::with_capacity(n);
        for i in 0..n {
            let p = i * 3;
            let x = mol.atoms.positions[p] as f32;
            let y = mol.atoms.positions[p + 1] as f32;
            let z = mol.atoms.positions[p + 2] as f32;
            min_b[0] = min_b[0].min(x);
            min_b[1] = min_b[1].min(y);
            min_b[2] = min_b[2].min(z);
            max_b[0] = max_b[0].max(x);
            max_b[1] = max_b[1].max(y);
            max_b[2] = max_b[2].max(z);
            indices.push(i as u32);
        }

        // 保守扩展 2.5 Å 容差，覆盖最大 VDW 球体半径
        for k in 0..3 {
            min_b[k] -= 2.5;
            max_b[k] += 2.5;
        }

        let root = Self::build_node(
            &mol.atoms.positions,
            indices,
            min_b,
            max_b,
            0,
            max_leaf_atoms.max(1),
            max_depth,
        );

        Self {
            root: Some(root),
            max_leaf_atoms,
            max_depth,
        }
    }

    fn build_node(
        positions: &[f64],
        indices: Vec<u32>,
        min: [f32; 3],
        max: [f32; 3],
        depth: usize,
        max_leaf: usize,
        max_depth: usize,
    ) -> OctreeNode {
        let count = indices.len();
        if count <= max_leaf || depth >= max_depth {
            return OctreeNode {
                min,
                max,
                atom_count: count,
                atom_indices: indices,
                children: Vec::new(),
            };
        }

        let mid = [
            (min[0] + max[0]) * 0.5,
            (min[1] + max[1]) * 0.5,
            (min[2] + max[2]) * 0.5,
        ];
        let mut buckets: [Vec<u32>; 8] = Default::default();
        for id in indices {
            let p = (id as usize) * 3;
            let x = positions[p] as f32;
            let y = positions[p + 1] as f32;
            let z = positions[p + 2] as f32;
            let oct = ((x >= mid[0]) as usize)
                | (((y >= mid[1]) as usize) << 1)
                | (((z >= mid[2]) as usize) << 2);
            buckets[oct].push(id);
        }

        let mut children = Vec::new();
        for (oct, bucket) in buckets.into_iter().enumerate() {
            if bucket.is_empty() {
                continue;
            }
            let c_min = [
                if (oct & 1) != 0 { mid[0] } else { min[0] },
                if (oct & 2) != 0 { mid[1] } else { min[1] },
                if (oct & 4) != 0 { mid[2] } else { min[2] },
            ];
            let c_max = [
                if (oct & 1) != 0 { max[0] } else { mid[0] },
                if (oct & 2) != 0 { max[1] } else { mid[1] },
                if (oct & 4) != 0 { max[2] } else { mid[2] },
            ];
            children.push(Self::build_node(
                positions,
                bucket,
                c_min,
                c_max,
                depth + 1,
                max_leaf,
                max_depth,
            ));
        }

        OctreeNode {
            min,
            max,
            atom_count: count,
            atom_indices: Vec::new(),
            children,
        }
    }

    /// 视锥剔除查询：返回所有可能可见的 AtomId
    pub fn query_frustum(&self, frustum: &Frustum) -> Vec<u32> {
        let mut out = Vec::new();
        if let Some(root) = &self.root {
            Self::query_node(root, frustum, &mut out);
        }
        out
    }

    fn query_node(node: &OctreeNode, frustum: &Frustum, out: &mut Vec<u32>) {
        if !frustum.intersects_aabb(node.min, node.max) {
            return;
        }
        if node.children.is_empty() {
            out.extend_from_slice(&node.atom_indices);
        } else {
            for ch in &node.children {
                Self::query_node(ch, frustum, out);
            }
        }
    }
}
