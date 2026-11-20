//! Bond Inference — 空间邻域驱动的可选化学键推断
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

/// 执行化学键推断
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
    for i in 0..n {
        for j in (i + 1)..n {
            // 分子/残基隔离检查：若提供了残基数组且属于不同残基，则不产生跨分子键
            if let Some(ref res_idx) = policy.residue_indices {
                let diff_res = i < res_idx.len() && j < res_idx.len() && res_idx[i] != res_idx[j];
                if diff_res {
                    continue;
                }
            }

            let diff = sub_pbc(positions[i], positions[j], cell);
            let dist = (diff[0] * diff[0] + diff[1] * diff[1] + diff[2] * diff[2]).sqrt();

            if dist < policy.min_distance {
                continue;
            }

            let r_sum = covalent_radius(elements[i]) + covalent_radius(elements[j]);
            let max_bond_dist = r_sum + policy.tolerance_angstrom;

            if dist <= max_bond_dist {
                let _ = buffer.push(
                    AtomId(i as u32),
                    AtomId(j as u32),
                    BondOrder::Single,
                    BondOrigin::Inferred { method_id: 1 },
                );
            }
        }
    }

    buffer
}
