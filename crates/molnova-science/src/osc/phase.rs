//! OSC Phase Separation & Domain Metrics (P5-11)
//!
//! 严格 O(N) 空间网格与分块流式统计：
//! - 禁止任何 O(N_donor * N_acceptor) 全量两两扫描
//! - 明确区分体素几何界面面积 (`voxel_face_area_angstrom2`, 含 ±1 体素离散误差说明)
//!   与启发式接触代理 (`contact_area_proxy_angstrom2`, `is_heuristic_proxy = true`, 严禁冒充真实物理界面面积)
//! - 无给体或无受体时显式返回 `PhaseMetricsStatus::EmptyPhase` 与 0 指标

use super::classification::{OscComponentType, OscError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 流式分块处理的每块原子数上限
pub const STREAMING_BLOCK_ATOMS: usize = 4096;

/// 相分离计算状态
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhaseMetricsStatus {
    /// 给体与受体均非空，相分离指标有效
    Valid,
    /// 缺少给体或受体（或二者均为空），返回显式 EmptyPhase 与 0 值
    EmptyPhase { missing: String },
}

/// 相域尺寸与体素统计（单位：Å）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhaseDomainSizes {
    /// 给体相域特征厚度 / 尺寸 (V_donor / S_interface，单位：Å)
    pub donor_angstrom: f64,
    /// 受体相域特征厚度 / 尺寸 (V_acceptor / S_interface，单位：Å)
    pub acceptor_angstrom: f64,
    pub donor_voxel_count: usize,
    pub acceptor_voxel_count: usize,
    pub mixed_voxel_count: usize,
    pub voxel_size_angstrom: f64,
}

/// 界面指标：同时给出体素邻接几何面积与接触数启发式代理，严禁混淆二者
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InterfaceMetric {
    /// 基于 6-邻接给受体体素共面的几何界面面积估计 (单位：Å²)
    pub voxel_face_area_angstrom2: f64,
    /// 体素邻接给-受体共面数量
    pub interface_voxel_faces: usize,
    /// 空间邻域网格截断内的给-受体原子接触对数量
    pub contact_pair_count: usize,
    /// 启发式接触面积代理（严禁冒充真实物理界面面积）
    pub contact_area_proxy_angstrom2: f64,
    /// 显式标记接触代理为启发式估计
    pub is_heuristic_proxy: bool,
    /// 体素离散误差与方法边界说明
    pub discretization_error_note: String,
}

/// P5-11 契约报告：`Report { domain_sizes, interface_metric, units, method }`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PhaseMetricsReport {
    pub status: PhaseMetricsStatus,
    pub domain_sizes: PhaseDomainSizes,
    pub interface_metric: InterfaceMetric,
    pub units: String,
    pub method: String,
    pub algorithm_complexity: String,
    pub streaming_blocks_processed: usize,
}

fn empty_phase_report(missing: &str, voxel: f64, blocks: usize) -> PhaseMetricsReport {
    PhaseMetricsReport {
        status: PhaseMetricsStatus::EmptyPhase {
            missing: missing.to_string(),
        },
        domain_sizes: PhaseDomainSizes {
            donor_angstrom: 0.0,
            acceptor_angstrom: 0.0,
            donor_voxel_count: 0,
            acceptor_voxel_count: 0,
            mixed_voxel_count: 0,
            voxel_size_angstrom: voxel,
        },
        interface_metric: InterfaceMetric {
            voxel_face_area_angstrom2: 0.0,
            interface_voxel_faces: 0,
            contact_pair_count: 0,
            contact_area_proxy_angstrom2: 0.0,
            is_heuristic_proxy: true,
            discretization_error_note: format!(
                "EmptyPhase ({missing}): interface and domain sizes explicitly defined as 0"
            ),
        },
        units: "Length: Angstrom (Å), Area: Square Angstrom (Å²)".to_string(),
        method: "streaming_voxel_grid_6neighbor_and_spatial_hash_contact_proxy".to_string(),
        algorithm_complexity: "O(N) block-streamed spatial grid (no O(N_donor * N_acceptor) scan)"
            .to_string(),
        streaming_blocks_processed: blocks,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VoxelPhase {
    Donor,
    Acceptor,
    Mixed,
}

fn pbc_dist_sq(a: [f64; 3], b: [f64; 3], box_size: Option<[f64; 3]>) -> f64 {
    let mut dx = a[0] - b[0];
    let mut dy = a[1] - b[1];
    let mut dz = a[2] - b[2];
    if let Some([lx, ly, lz]) = box_size {
        if lx > 1e-6 {
            dx -= (dx / lx).round() * lx;
        }
        if ly > 1e-6 {
            dy -= (dy / ly).round() * ly;
        }
        if lz > 1e-6 {
            dz -= (dz / lz).round() * lz;
        }
    }
    dx * dx + dy * dy + dz * dz
}

/// P5-11 契约主入口：`phase_metrics(labels, positions, voxel, cutoff) -> Report`
///
/// - `labels`: 每个原子的 `OscComponentType`
/// - `positions`: 扁平 `[x0, y0, z0, x1, y1, z1, ...]` 坐标数组（单位：Å）
/// - `voxel`: 体素网格边长（单位：Å，必须 > 0）
/// - `cutoff`: 接触对空间截断半径（单位：Å，必须 > 0）
pub fn phase_metrics(
    labels: &[OscComponentType],
    positions: &[f64],
    voxel: f64,
    cutoff: f64,
) -> Result<PhaseMetricsReport, OscError> {
    phase_metrics_with_pbc(labels, positions, voxel, cutoff, None)
}

/// 支持可选周期盒尺寸 (Å) 的分块流式相分离指标计算
pub fn phase_metrics_with_pbc(
    labels: &[OscComponentType],
    positions: &[f64],
    voxel: f64,
    cutoff: f64,
    box_size: Option<[f64; 3]>,
) -> Result<PhaseMetricsReport, OscError> {
    if !voxel.is_finite() || voxel <= 0.0 {
        return Err(OscError::CalculationError(format!(
            "voxel size must be finite and > 0, got {voxel}"
        )));
    }
    if !cutoff.is_finite() || cutoff <= 0.0 {
        return Err(OscError::CalculationError(format!(
            "cutoff must be finite and > 0, got {cutoff}"
        )));
    }
    let n = labels.len();
    if positions.len() != n * 3 {
        return Err(OscError::CalculationError(format!(
            "positions length {} does not match labels.len()*3 ({})",
            positions.len(),
            n * 3
        )));
    }
    if n == 0 {
        return Ok(empty_phase_report("donor_and_acceptor", voxel, 0));
    }

    let inv_voxel = 1.0 / voxel;
    let cell_size = cutoff.max(0.5);
    let inv_cell = 1.0 / cell_size;
    let pbc_box = box_size.filter(|b| b[0] > 1e-6 && b[1] > 1e-6 && b[2] > 1e-6);
    let pbc_dims = pbc_box.map(|[lx, ly, lz]| {
        [
            ((lx / cell_size).floor() as i32).max(1),
            ((ly / cell_size).floor() as i32).max(1),
            ((lz / cell_size).floor() as i32).max(1),
        ]
    });
    let contact_cell_key = |p: [f64; 3]| -> (i32, i32, i32) {
        if let (Some([lx, ly, lz]), Some([nx, ny, nz])) = (pbc_box, pbc_dims) {
            let wrap = |v: f64, l: f64| {
                let m = v % l;
                if m < 0.0 { m + l } else { m }
            };
            let cx = ((wrap(p[0], lx) / lx) * (nx as f64)).floor() as i32;
            let cy = ((wrap(p[1], ly) / ly) * (ny as f64)).floor() as i32;
            let cz = ((wrap(p[2], lz) / lz) * (nz as f64)).floor() as i32;
            (cx.rem_euclid(nx), cy.rem_euclid(ny), cz.rem_euclid(nz))
        } else {
            (
                (p[0] * inv_cell).floor() as i32,
                (p[1] * inv_cell).floor() as i32,
                (p[2] * inv_cell).floor() as i32,
            )
        }
    };

    // 1. 分块流式构建稀疏体素表与给体空间哈希网格（单次 O(N) 扫描）
    let mut voxel_votes: HashMap<(i32, i32, i32), (u32, u32)> = HashMap::new();
    let mut donor_grid: HashMap<(i32, i32, i32), Vec<[f64; 3]>> = HashMap::new();
    let mut donor_count = 0usize;
    let mut acceptor_count = 0usize;
    let mut blocks = 0usize;

    for block_start in (0..n).step_by(STREAMING_BLOCK_ATOMS) {
        let block_end = (block_start + STREAMING_BLOCK_ATOMS).min(n);
        blocks += 1;

        for (local_i, &label) in labels[block_start..block_end].iter().enumerate() {
            let idx = block_start + local_i;
            let p = [
                positions[idx * 3],
                positions[idx * 3 + 1],
                positions[idx * 3 + 2],
            ];
            if !p.iter().all(|v| v.is_finite()) {
                return Err(OscError::CalculationError(format!(
                    "Non-finite atom position at index {idx}"
                )));
            }

            match label {
                OscComponentType::Donor => {
                    donor_count += 1;
                    let vk = (
                        (p[0] * inv_voxel).floor() as i32,
                        (p[1] * inv_voxel).floor() as i32,
                        (p[2] * inv_voxel).floor() as i32,
                    );
                    voxel_votes.entry(vk).or_insert((0, 0)).0 += 1;

                    let ck = contact_cell_key(p);
                    donor_grid.entry(ck).or_default().push(p);
                }
                OscComponentType::Acceptor => {
                    acceptor_count += 1;
                    let vk = (
                        (p[0] * inv_voxel).floor() as i32,
                        (p[1] * inv_voxel).floor() as i32,
                        (p[2] * inv_voxel).floor() as i32,
                    );
                    voxel_votes.entry(vk).or_insert((0, 0)).1 += 1;
                }
                OscComponentType::Solvent | OscComponentType::Unknown => {}
            }
        }
    }

    if donor_count == 0 && acceptor_count == 0 {
        return Ok(empty_phase_report("donor_and_acceptor", voxel, blocks));
    }
    if donor_count == 0 {
        return Ok(empty_phase_report("donor", voxel, blocks));
    }
    if acceptor_count == 0 {
        return Ok(empty_phase_report("acceptor", voxel, blocks));
    }

    // 2. 分类体素并执行 O(V) 6-邻接界面共面统计
    let mut voxel_phase: HashMap<(i32, i32, i32), VoxelPhase> =
        HashMap::with_capacity(voxel_votes.len());
    let mut donor_voxels = 0usize;
    let mut acceptor_voxels = 0usize;
    let mut mixed_voxels = 0usize;

    for (k, (d_votes, a_votes)) in voxel_votes {
        let phase = if d_votes > a_votes {
            donor_voxels += 1;
            VoxelPhase::Donor
        } else if a_votes > d_votes {
            acceptor_voxels += 1;
            VoxelPhase::Acceptor
        } else {
            mixed_voxels += 1;
            VoxelPhase::Mixed
        };
        voxel_phase.insert(k, phase);
    }

    // 仅检查 +X/+Y/+Z 三个正向邻接避免重复计面
    let mut interface_faces = 0usize;
    for (&(vx, vy, vz), &p1) in &voxel_phase {
        for (dx, dy, dz) in [(1, 0, 0), (0, 1, 0), (0, 0, 1)] {
            if let Some(&p2) = voxel_phase.get(&(vx + dx, vy + dy, vz + dz)) {
                let crosses_interface = matches!(
                    (p1, p2),
                    (VoxelPhase::Donor, VoxelPhase::Acceptor)
                        | (VoxelPhase::Acceptor, VoxelPhase::Donor)
                );
                if crosses_interface {
                    interface_faces += 1;
                }
            }
        }
    }

    // 混合体素自身也表征微尺度界面（按单面等效面积折算）
    let face_area = voxel * voxel;
    let voxel_face_area_angstrom2 = (interface_faces as f64 + mixed_voxels as f64) * face_area;

    // 3. 分块流式查询受体原子的 27-邻域空间网格接触对（严格避免 O(N_d * N_a)）
    let cutoff_sq = cutoff * cutoff;
    let mut contact_pairs = 0usize;
    for block_start in (0..n).step_by(STREAMING_BLOCK_ATOMS) {
        let block_end = (block_start + STREAMING_BLOCK_ATOMS).min(n);
        for (local_i, &label) in labels[block_start..block_end].iter().enumerate() {
            if label != OscComponentType::Acceptor {
                continue;
            }
            let idx = block_start + local_i;
            let pa = [
                positions[idx * 3],
                positions[idx * 3 + 1],
                positions[idx * 3 + 2],
            ];
            let (cx, cy, cz) = contact_cell_key(pa);

            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let neighbor_key = if let Some([nx, ny, nz]) = pbc_dims {
                            // 当网格维度 <= 2 时避免重复访问同一单元格
                            if (nx == 1 && dx != 0)
                                || (nx == 2 && dx == 1)
                                || (ny == 1 && dy != 0)
                                || (ny == 2 && dy == 1)
                                || (nz == 1 && dz != 0)
                                || (nz == 2 && dz == 1)
                            {
                                continue;
                            }
                            (
                                (cx + dx).rem_euclid(nx),
                                (cy + dy).rem_euclid(ny),
                                (cz + dz).rem_euclid(nz),
                            )
                        } else {
                            (cx + dx, cy + dy, cz + dz)
                        };
                        if let Some(donors) = donor_grid.get(&neighbor_key) {
                            for &pd in donors {
                                if pbc_dist_sq(pa, pd, box_size) <= cutoff_sq {
                                    contact_pairs += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 显式区分启发式接触代理与体素几何界面面积
    let contact_area_proxy_angstrom2 =
        (contact_pairs as f64) * std::f64::consts::PI * (cutoff * 0.5).powi(2) * 0.25;

    // 相域特征厚度：V_phase / S_voxel_interface（单位：Å；若两相完全分离无界面，则退化为体素体积立方根 V^(1/3)）
    let voxel_vol = voxel * voxel * voxel;
    let donor_vol = (donor_voxels as f64) * voxel_vol;
    let acceptor_vol = (acceptor_voxels as f64) * voxel_vol;

    let donor_angstrom = if voxel_face_area_angstrom2 > 1e-9 {
        donor_vol / voxel_face_area_angstrom2
    } else {
        donor_vol.cbrt()
    };
    let acceptor_angstrom = if voxel_face_area_angstrom2 > 1e-9 {
        acceptor_vol / voxel_face_area_angstrom2
    } else {
        acceptor_vol.cbrt()
    };

    Ok(PhaseMetricsReport {
        status: PhaseMetricsStatus::Valid,
        domain_sizes: PhaseDomainSizes {
            donor_angstrom,
            acceptor_angstrom,
            donor_voxel_count: donor_voxels,
            acceptor_voxel_count: acceptor_voxels,
            mixed_voxel_count: mixed_voxels,
            voxel_size_angstrom: voxel,
        },
        interface_metric: InterfaceMetric {
            voxel_face_area_angstrom2,
            interface_voxel_faces: interface_faces,
            contact_pair_count: contact_pairs,
            contact_area_proxy_angstrom2,
            is_heuristic_proxy: true,
            discretization_error_note: format!(
                "Voxel interface area has +/-1 voxel (+/-{:.2} Å) boundary discretization error; contact_area_proxy_angstrom2 is a heuristic contact proxy and must NOT be reported as exact physical surface area.",
                voxel
            ),
        },
        units: "Length: Angstrom (Å), Area: Square Angstrom (Å²)".to_string(),
        method: "streaming_voxel_grid_6neighbor_and_spatial_hash_contact_proxy".to_string(),
        algorithm_complexity: "O(N) block-streamed spatial grid (no O(N_donor * N_acceptor) scan)"
            .to_string(),
        streaming_blocks_processed: blocks,
    })
}

/// Physical buried interface contact area measured via deterministic Shrake-Rupley SASA quadrature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InterfaceSasaReport {
    /// Solvent-accessible surface area of the isolated donor phase (Å²).
    pub donor_sasa_angstrom2: f64,
    /// Solvent-accessible surface area of the isolated acceptor phase (Å²).
    pub acceptor_sasa_angstrom2: f64,
    /// Solvent-accessible surface area of the combined donor+acceptor complex (Å²).
    pub complex_sasa_angstrom2: f64,
    /// Buried physical interface contact area: `0.5 * (SASA_D + SASA_A - SASA_DA)` (Å²).
    pub buried_interface_area_angstrom2: f64,
    /// Probe radius used in Å (standard water/solvent probe = 1.4 Å).
    pub probe_radius_angstrom: f64,
    /// Number of Fibonacci sphere quadrature points per atom.
    pub sphere_points: usize,
    /// Always `false` because this is a physical Shrake-Rupley SASA calculation, not a voxel proxy.
    pub is_heuristic_proxy: bool,
    pub method: String,
}

/// Generate evenly distributed unit vectors on `S^2` using a Golden-Spiral Fibonacci lattice.
fn fibonacci_sphere_points(n_points: usize) -> Vec<[f64; 3]> {
    let n = n_points.max(12);
    let golden_angle = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
    let mut pts = Vec::with_capacity(n);
    for i in 0..n {
        let y = 1.0 - (i as f64 / (n - 1).max(1) as f64) * 2.0;
        let r = (1.0 - y * y).max(0.0).sqrt();
        let theta = golden_angle * i as f64;
        pts.push([theta.cos() * r, y, theta.sin() * r]);
    }
    pts
}

/// Compute Shrake-Rupley solvent-accessible surface area for a subset of atoms in Å².
/// When `cell` is provided, minimum-image distances are applied for both neighbor
/// lookup and sphere-point occlusion so interfaces crossing periodic boundaries remain exact.
fn shrake_rupley_sasa(
    positions: &[[f64; 3]],
    radii: &[f64],
    subset: &[usize],
    sphere_pts: &[[f64; 3]],
    cell: Option<&molnova_core::molecule::UnitCell>,
) -> f64 {
    if subset.is_empty() {
        return 0.0;
    }
    let inv_n = 1.0 / sphere_pts.len() as f64;
    let four_pi = 4.0 * std::f64::consts::PI;

    let max_r = subset.iter().fold(1.5_f64, |acc, &i| acc.max(radii[i]));
    let min_cell_size = (2.0 * max_r).max(1.0);

    // Determine whether we can use a periodic orthogonal spatial hash grid (fast path).
    // For triclinic or very small boxes (L < 2 * min_cell_size), fall back to direct
    // minimum-image scanning so no periodic neighbor across a skewed face is missed.
    let ortho_pbc = cell.and_then(|c| {
        let m = c.matrix_angstrom;
        let is_ortho = m[0][1].abs() < 1e-6
            && m[0][2].abs() < 1e-6
            && m[1][0].abs() < 1e-6
            && m[1][2].abs() < 1e-6
            && m[2][0].abs() < 1e-6
            && m[2][1].abs() < 1e-6;
        if is_ortho
            && m[0][0] >= 2.0 * min_cell_size
            && m[1][1] >= 2.0 * min_cell_size
            && m[2][2] >= 2.0 * min_cell_size
        {
            let nx = (m[0][0] / min_cell_size).floor().max(1.0) as i32;
            let ny = (m[1][1] / min_cell_size).floor().max(1.0) as i32;
            let nz = (m[2][2] / min_cell_size).floor().max(1.0) as i32;
            Some((
                [m[0][0], m[1][1], m[2][2]],
                [nx, ny, nz],
                [m[0][0] / nx as f64, m[1][1] / ny as f64, m[2][2] / nz as f64],
            ))
        } else {
            None
        }
    });
    let use_direct_pbc = cell.is_some() && ortho_pbc.is_none();

    let mut grid: std::collections::HashMap<(i32, i32, i32), Vec<usize>> =
        std::collections::HashMap::new();
    if !use_direct_pbc {
        for &i in subset {
            let p = positions[i];
            let key = if let Some((lens, nbins, cs)) = ortho_pbc {
                (
                    ((p[0].rem_euclid(lens[0])) / cs[0]).floor().clamp(0.0, (nbins[0] - 1) as f64) as i32,
                    ((p[1].rem_euclid(lens[1])) / cs[1]).floor().clamp(0.0, (nbins[1] - 1) as f64) as i32,
                    ((p[2].rem_euclid(lens[2])) / cs[2]).floor().clamp(0.0, (nbins[2] - 1) as f64) as i32,
                )
            } else {
                (
                    (p[0] / min_cell_size).floor() as i32,
                    (p[1] / min_cell_size).floor() as i32,
                    (p[2] / min_cell_size).floor() as i32,
                )
            };
            grid.entry(key).or_default().push(i);
        }
    }

    let mut total_area = 0.0_f64;
    let mut neighbors: Vec<([f64; 3], f64)> = Vec::new();
    for &i in subset {
        let pi = positions[i];
        let ri = radii[i];
        neighbors.clear();
        if use_direct_pbc {
            for &j in subset {
                if j == i {
                    continue;
                }
                let rel = crate::advanced_analysis::min_image_delta(pi, positions[j], cell, true);
                let rsum = ri + radii[j];
                if rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2] < rsum * rsum {
                    neighbors.push((rel, radii[j] * radii[j]));
                }
            }
        } else {
            let (cx, cy, cz) = if let Some((lens, nbins, cs)) = ortho_pbc {
                (
                    ((pi[0].rem_euclid(lens[0])) / cs[0]).floor().clamp(0.0, (nbins[0] - 1) as f64) as i32,
                    ((pi[1].rem_euclid(lens[1])) / cs[1]).floor().clamp(0.0, (nbins[1] - 1) as f64) as i32,
                    ((pi[2].rem_euclid(lens[2])) / cs[2]).floor().clamp(0.0, (nbins[2] - 1) as f64) as i32,
                )
            } else {
                (
                    (pi[0] / min_cell_size).floor() as i32,
                    (pi[1] / min_cell_size).floor() as i32,
                    (pi[2] / min_cell_size).floor() as i32,
                )
            };
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let key = if let Some((_, nbins, _)) = ortho_pbc {
                            (
                                (cx + dx).rem_euclid(nbins[0]),
                                (cy + dy).rem_euclid(nbins[1]),
                                (cz + dz).rem_euclid(nbins[2]),
                            )
                        } else {
                            (cx + dx, cy + dy, cz + dz)
                        };
                        if let Some(bucket) = grid.get(&key) {
                            for &j in bucket {
                                if j == i {
                                    continue;
                                }
                                let rel = crate::advanced_analysis::min_image_delta(
                                    pi,
                                    positions[j],
                                    cell,
                                    cell.is_some(),
                                );
                                let rsum = ri + radii[j];
                                if rel[0] * rel[0] + rel[1] * rel[1] + rel[2] * rel[2] < rsum * rsum {
                                    neighbors.push((rel, radii[j] * radii[j]));
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut exposed = 0usize;
        for &sp in sphere_pts {
            let sx = sp[0] * ri;
            let sy = sp[1] * ri;
            let sz = sp[2] * ri;
            let mut occluded = false;
            for &(rel, rj2) in &neighbors {
                let ddx = sx - rel[0];
                let ddy = sy - rel[1];
                let ddz = sz - rel[2];
                if ddx * ddx + ddy * ddy + ddz * ddz < rj2 {
                    occluded = true;
                    break;
                }
            }
            if !occluded {
                exposed += 1;
            }
        }
        total_area += four_pi * ri * ri * (exposed as f64 * inv_n);
    }
    total_area
}

/// Compute exact physical buried interface contact area (Å²) between donor and acceptor masks
/// using deterministic Shrake-Rupley SASA quadrature (independent of voxel discretization).
pub fn compute_interface_sasa_angstrom2(
    mol: &molnova_core::molecule::Molecule,
    donor_mask: &[bool],
    acceptor_mask: &[bool],
    probe_radius_ang: f64,
    sphere_points: usize,
) -> Result<InterfaceSasaReport, String> {
    let n = mol.atoms.len();
    if donor_mask.len() != n || acceptor_mask.len() != n {
        return Err(format!(
            "Mask length mismatch: molecule has {n} atoms, donor={}, acceptor={}",
            donor_mask.len(),
            acceptor_mask.len()
        ));
    }
    let probe = if probe_radius_ang.is_finite() && probe_radius_ang >= 0.0 {
        probe_radius_ang
    } else {
        1.4
    };
    let n_pts = sphere_points.clamp(24, 512);
    let sphere_pts = fibonacci_sphere_points(n_pts);

    let mut positions = Vec::with_capacity(n);
    let mut radii = Vec::with_capacity(n);
    let mut donor_idx = Vec::new();
    let mut acceptor_idx = Vec::new();
    let mut complex_idx = Vec::new();

    for i in 0..n {
        positions.push([
            mol.atoms.positions[i * 3],
            mol.atoms.positions[i * 3 + 1],
            mol.atoms.positions[i * 3 + 2],
        ]);
        let vdw = mol.atoms.elements[i].element().vdw_radius as f64;
        radii.push(vdw.max(1.0) + probe);
        if donor_mask[i] {
            donor_idx.push(i);
            complex_idx.push(i);
        } else if acceptor_mask[i] {
            acceptor_idx.push(i);
            complex_idx.push(i);
        }
    }

    let cell = mol.cell.as_ref();
    let donor_sasa = shrake_rupley_sasa(&positions, &radii, &donor_idx, &sphere_pts, cell);
    let acceptor_sasa = shrake_rupley_sasa(&positions, &radii, &acceptor_idx, &sphere_pts, cell);
    let complex_sasa = shrake_rupley_sasa(&positions, &radii, &complex_idx, &sphere_pts, cell);
    let buried = (0.5 * (donor_sasa + acceptor_sasa - complex_sasa)).max(0.0);

    Ok(InterfaceSasaReport {
        donor_sasa_angstrom2: donor_sasa,
        acceptor_sasa_angstrom2: acceptor_sasa,
        complex_sasa_angstrom2: complex_sasa,
        buried_interface_area_angstrom2: buried,
        probe_radius_angstrom: probe,
        sphere_points: n_pts,
        is_heuristic_proxy: false,
        method: "shrake_rupley_fibonacci_sasa".to_string(),
    })
}

#[cfg(test)]
mod sasa_unit_tests {
    use super::*;
    use molnova_core::atom::ElementIndex;
    use molnova_core::molecule::Molecule;

    #[test]
    fn shrake_rupley_sasa_matches_analytical_sphere_and_buried_area() {
        let mut mol = Molecule::new();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "TST");
        let push = |m: &mut Molecule, pos: [f64; 3]| {
            let nm = m.atom_names.intern("C");
            m.atoms.positions.extend_from_slice(&pos);
            m.atoms.elements.push(ElementIndex(6)); // C vdw = 1.70 A
            m.atoms.name_indices.push(nm);
            m.atoms.residue_indices.push(rs);
            m.atoms.chain_indices.push(ch);
        };
        // Two carbons 3.0 A apart (overlapping expanded spheres of R = 1.70 + 1.40 = 3.10 A).
        push(&mut mol, [0.0, 0.0, 0.0]);
        push(&mut mol, [3.0, 0.0, 0.0]);
        let r_tot = mol.atoms.elements[0].element().vdw_radius as f64 + 1.4;
        let exact_sphere = 4.0 * std::f64::consts::PI * r_tot * r_tot;

        let rep = compute_interface_sasa_angstrom2(&mol, &[true, false], &[false, true], 1.4, 196)
            .expect("SASA succeeds");
        assert!(!rep.is_heuristic_proxy);
        assert!(
            (rep.donor_sasa_angstrom2 - exact_sphere).abs() / exact_sphere < 0.01,
            "isolated sphere error too large: got {}, exact {}",
            rep.donor_sasa_angstrom2,
            exact_sphere
        );
        assert!(
            rep.buried_interface_area_angstrom2 > 1.0,
            "overlapping donor/acceptor spheres must have positive buried area"
        );
    }

    #[test]
    fn shrake_rupley_sasa_pbc_cross_box_matches_non_wrapping_pair() {
        let make_pair = |p0: [f64; 3], p1: [f64; 3]| {
            let mut mol = Molecule::new();
            let ch = mol.chains.intern("A");
            let rs = mol.residues.intern(ch, 1, ' ', "TST");
            mol.cell = Some(
                molnova_core::molecule::UnitCell::from_pdb_cryst1(50.0, 50.0, 50.0, 90.0, 90.0, 90.0)
                    .expect("valid box"),
            );
            for pos in [p0, p1] {
                let nm = mol.atom_names.intern("C");
                mol.atoms.positions.extend_from_slice(&pos);
                mol.atoms.elements.push(ElementIndex(6));
                mol.atoms.name_indices.push(nm);
                mol.atoms.residue_indices.push(rs);
                mol.atoms.chain_indices.push(ch);
            }
            mol
        };
        let inside = make_pair([10.0, 10.0, 10.0], [13.0, 10.0, 10.0]);
        let across = make_pair([48.5, 10.0, 10.0], [1.5, 10.0, 10.0]);
        let r_in = compute_interface_sasa_angstrom2(&inside, &[true, false], &[false, true], 1.4, 256)
            .expect("inside SASA succeeds");
        let r_ac = compute_interface_sasa_angstrom2(&across, &[true, false], &[false, true], 1.4, 256)
            .expect("cross-PBC SASA succeeds");
        let rel_err = (r_ac.buried_interface_area_angstrom2 - r_in.buried_interface_area_angstrom2).abs()
            / r_in.buried_interface_area_angstrom2.max(1e-6);
        assert!(
            rel_err < 0.01,
            "cross-PBC buried area mismatch: inside={}, across={}, rel_err={}",
            r_in.buried_interface_area_angstrom2,
            r_ac.buried_interface_area_angstrom2,
            rel_err
        );
    }
}

#[cfg(test)]
#[path = "../../../../tests/integration/osc_phase.rs"]
mod osc_phase_tests;
