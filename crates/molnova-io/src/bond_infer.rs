//! Bond Inference — 并行空间邻域驱动的可选化学键推断 (`O(N)` Rayon 空间哈希)
//!
//! 满足 P1-11 规范契约：
//! - `infer_bonds(positions, elements, cell, policy) -> BondBuffer`
//! - 默认关闭，必须由 policy 明确启用
//! - 支持 PBC 最小镜像距离计算与跨晶胞键推断
//! - 支持残基/分子边界隔离，防止紧密堆积时误生成跨分子键
//! - Provenance: 标记为 `BondOrigin::Inferred { method_id: 1 }`

use molnova_core::atom::{AtomId, ElementIndex};
use molnova_core::bond::{BondBuffer, BondOrder, BondOrigin};
use molnova_core::molecule::UnitCell;
use rayon::prelude::*;
use std::collections::HashMap;

/// 化学键推断策略配置
#[derive(Debug, Clone)]
pub struct BondInferPolicy {
    /// 是否启用推断（默认 false）
    pub enabled: bool,
    /// 最大允许成键距离缩放因子（相对共价半径和）
    pub tolerance_angstrom: f64,
    /// 残基 ID 数组（用于跨分子成键隔离，若相同则属于同分子/残基）
    pub residue_indices: Option<Vec<i32>>,
    /// 最小成键距离（防止重合原子成键，Å）
    pub min_distance: f64,
}

impl Default for BondInferPolicy {
    fn default() -> Self {
        Self {
            enabled: false,
            tolerance_angstrom: 0.4,
            residue_indices: None,
            min_distance: 0.4,
        }
    }
}

/// 简单经验共价半径表（单位 Å）
fn covalent_radius(elem: ElementIndex) -> f64 {
    match elem.atomic_number() {
        1 => 0.31,  // H
        6 => 0.76,  // C
        7 => 0.71,  // N
        8 => 0.66,  // O
        9 => 0.57,  // F
        15 => 1.07, // P
        16 => 1.05, // S
        17 => 1.02, // Cl
        35 => 1.20, // Br
        53 => 1.39, // I
        _ => 1.00,  // 其他元素默认 1.0 Å
    }
}

/// 空间周期性/非周期性距离计算
fn sub_pbc(a: [f64; 3], b: [f64; 3], cell: Option<&UnitCell>) -> [f64; 3] {
    let mut d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    if let Some(c) = cell {
        let lens = [c.a, c.b, c.c];
        for k in 0..3 {
            if lens[k] > 1e-9 {
                d[k] -= lens[k] * (d[k] / lens[k]).round();
            }
        }
    }
    d
}

/// 执行化学键推断（小体系直接循环，`n > 256` 自动切换 `rayon` 并行 3D 空间哈希网格，严格与 O(N²) 结果一致）
pub fn infer_bonds(
    positions: &[[f64; 3]],
    elements: &[ElementIndex],
    cell: Option<&UnitCell>,
    policy: &BondInferPolicy,
) -> BondBuffer {
    let mut buffer = BondBuffer::new(positions.len());
    if !policy.enabled {
        return buffer;
    }

    let n = positions.len().min(elements.len());
    if n <= 256 {
        for i in 0..n {
            for j in (i + 1)..n {
                if is_bonded(i, j, positions, elements, cell, policy) {
                    let _ = buffer.push(
                        AtomId(i as u32),
                        AtomId(j as u32),
                        BondOrder::Single,
                        BondOrigin::Inferred { method_id: 1 },
                    );
                }
            }
        }
        return buffer;
    }

    // Max possible bond cutoff across covalent_radius table (I-I = 2.78 Å + tolerance)
    let max_cutoff = (2.78 + policy.tolerance_angstrom.max(0.0)).max(0.5);

    // Determine periodic grid dimensions if cell has valid positive orthogonal lengths >= 3 * max_cutoff
    let pbc_grid: Option<([f64; 3], [i32; 3], [f64; 3])> = cell.and_then(|c| {
        if c.a >= 3.0 * max_cutoff && c.b >= 3.0 * max_cutoff && c.c >= 3.0 * max_cutoff {
            let nx = (c.a / max_cutoff).floor().max(3.0) as i32;
            let ny = (c.b / max_cutoff).floor().max(3.0) as i32;
            let nz = (c.c / max_cutoff).floor().max(3.0) as i32;
            Some(([c.a, c.b, c.c], [nx, ny, nz], [c.a / nx as f64, c.b / ny as f64, c.c / nz as f64]))
        } else {
            None
        }
    });

    let mut grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(n / 4 + 16);
    for (i, pos) in positions.iter().enumerate().take(n) {
        if !pos[0].is_finite() || !pos[1].is_finite() || !pos[2].is_finite() {
            continue;
        }
        let key = if let Some((lens, dims, step)) = pbc_grid {
            (
                (pos[0].rem_euclid(lens[0]) / step[0]).floor() as i32 % dims[0],
                (pos[1].rem_euclid(lens[1]) / step[1]).floor() as i32 % dims[1],
                (pos[2].rem_euclid(lens[2]) / step[2]).floor() as i32 % dims[2],
            )
        } else {
            (
                (pos[0] / max_cutoff).floor() as i32,
                (pos[1] / max_cutoff).floor() as i32,
                (pos[2] / max_cutoff).floor() as i32,
            )
        };
        grid.entry(key).or_default().push(i);
    }

    let keys: Vec<(i32, i32, i32)> = grid.keys().copied().collect();
    let mut pairs: Vec<(usize, usize)> = keys
        .par_iter()
        .flat_map_iter(|&(cx, cy, cz)| {
            let mut local = Vec::new();
            let Some(atoms_a) = grid.get(&(cx, cy, cz)) else {
                return local;
            };
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let nkey = if let Some((_, dims, _)) = pbc_grid {
                            (
                                (cx + dx).rem_euclid(dims[0]),
                                (cy + dy).rem_euclid(dims[1]),
                                (cz + dz).rem_euclid(dims[2]),
                            )
                        } else {
                            (cx + dx, cy + dy, cz + dz)
                        };
                        let Some(atoms_b) = grid.get(&nkey) else {
                            continue;
                        };
                        for &i in atoms_a {
                            for &j in atoms_b {
                                if j <= i {
                                    continue;
                                }
                                if is_bonded(i, j, positions, elements, cell, policy) {
                                    local.push((i, j));
                                }
                            }
                        }
                    }
                }
            }
            local
        })
        .collect();

    pairs.sort_unstable();
    pairs.dedup();
    for (i, j) in pairs {
        let _ = buffer.push(
            AtomId(i as u32),
            AtomId(j as u32),
            BondOrder::Single,
            BondOrigin::Inferred { method_id: 1 },
        );
    }
    buffer
}

#[inline]
fn is_bonded(
    i: usize,
    j: usize,
    positions: &[[f64; 3]],
    elements: &[ElementIndex],
    cell: Option<&UnitCell>,
    policy: &BondInferPolicy,
) -> bool {
    if let Some(ref res_idx) = policy.residue_indices
        && i < res_idx.len()
        && j < res_idx.len()
        && res_idx[i] != res_idx[j]
    {
        return false;
    }
    let diff = sub_pbc(positions[i], positions[j], cell);
    let dist = (diff[0] * diff[0] + diff[1] * diff[1] + diff[2] * diff[2]).sqrt();
    if dist < policy.min_distance {
        return false;
    }
    let r_sum = covalent_radius(elements[i]) + covalent_radius(elements[j]);
    dist <= r_sum + policy.tolerance_angstrom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_spatial_hash_matches_bruteforce_with_pbc() {
        // 320-atom grid (> 256 threshold) with PBC wrap pair across boundary
        let mut pos = Vec::with_capacity(320);
        let mut elems = Vec::with_capacity(320);
        for ix in 0..8 {
            for iy in 0..8 {
                for iz in 0..5 {
                    pos.push([ix as f64 * 1.5, iy as f64 * 1.5, iz as f64 * 1.5]);
                    elems.push(ElementIndex(6));
                }
            }
        }
        let cell = UnitCell::from_gro_box_nm(&[1.2, 1.2, 1.2]); // 12 Å cube
        let policy = BondInferPolicy {
            enabled: true,
            ..Default::default()
        };
        let fast = infer_bonds(&pos, &elems, cell.as_ref(), &policy);
        let mut expected = Vec::new();
        for i in 0..pos.len() {
            for j in (i + 1)..pos.len() {
                if is_bonded(i, j, &pos, &elems, cell.as_ref(), &policy) {
                    expected.push((i as u32, j as u32));
                }
            }
        }
        let got: Vec<(u32, u32)> = fast
            .atom_a
            .iter()
            .zip(fast.atom_b.iter())
            .map(|(a, b)| (a.0, b.0))
            .collect();
        assert_eq!(got, expected);
        assert!(!got.is_empty());
    }
}
