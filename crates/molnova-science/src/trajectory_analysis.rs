//! Trajectory Analysis — Kabsch 刚体对齐、RMSD 与 O(N) 流式 RMSF 计算 (P5-05)
//!
//! 满足 P5-05 规范契约：
//! - `kabsch_align`、`rmsd`、`rmsf`、`StreamingRmsfAccumulator`
//! - 全部输出单位严格为埃（Å）
//! - 显式处理空选择集、不足 3 点、共线/重合退化几何与非有限坐标错误
//! - 流式 Welford 累计 RMSF，内存复杂度 O(atoms)（绝不分配 frames × atoms 全量矩阵）

use crate::trajectory::Trajectory;
use nalgebra::{Matrix3, Vector3};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// 轨迹分析错误类型（显式报告空选区、退化几何与维度不匹配）
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TrajectoryAnalysisError {
    #[error("selection is empty; at least one atom is required")]
    EmptySelection,

    #[error("selection index {index} out of bounds for atom count {atom_count}")]
    SelectionOutOfBounds { index: usize, atom_count: usize },

    #[error("position array length mismatch: mobile={mobile}, reference={reference}")]
    LengthMismatch { mobile: usize, reference: usize },

    #[error("non-finite coordinate detected at atom {atom_index}")]
    NonFiniteCoordinate { atom_index: usize },

    #[error("degenerate geometry for Kabsch alignment: {reason}")]
    DegenerateGeometry { reason: String },

    #[error("trajectory has zero frames")]
    EmptyTrajectory,

    #[error("trajectory read error: {0}")]
    TrajectoryIo(String),
}

/// Kabsch 刚体最优叠加结果（单位：Å）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KabschAlignment {
    /// 3x3 严格右手正交旋转矩阵（行主序，`det(R) = +1`）
    pub rotation: [[f64; 3]; 3],
    /// 平移向量 `t = ref_centroid - R * mobile_centroid`（Å）
    pub translation: [f64; 3],
    /// 对齐后的原子坐标（Å）
    pub aligned_positions: Vec<[f64; 3]>,
    /// 对齐后的 RMSD（Å）
    pub rmsd_angstrom: f64,
    pub unit: String,
}

/// RMSD 时间序列报告（单位：Å）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RmsdSeriesReport {
    pub frame_indices: Vec<usize>,
    pub times_ps: Vec<f64>,
    pub rmsd_angstrom: Vec<f64>,
    pub aligned: bool,
    pub unit: String,
}

/// 流式 RMSF 报告（单位：Å）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RmsfReport {
    pub atom_indices: Vec<usize>,
    pub rmsf_angstrom: Vec<f64>,
    pub frame_count: usize,
    pub aligned: bool,
    pub unit: String,
}

fn validate_coords(coords: &[[f64; 3]]) -> Result<(), TrajectoryAnalysisError> {
    for (i, p) in coords.iter().enumerate() {
        if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
            return Err(TrajectoryAnalysisError::NonFiniteCoordinate { atom_index: i });
        }
    }
    Ok(())
}

fn centroid(coords: &[[f64; 3]]) -> Vector3<f64> {
    let n = coords.len() as f64;
    let mut sum = Vector3::zeros();
    for p in coords {
        sum.x += p[0];
        sum.y += p[1];
        sum.z += p[2];
    }
    sum / n
}

/// 校验点集是否共线/重合退化：至少 3 个点且协方差矩阵第二大奇异值 > 1e-10（非共线）
fn check_non_degenerate_for_kabsch(
    coords: &[[f64; 3]],
    label: &str,
) -> Result<(), TrajectoryAnalysisError> {
    if coords.is_empty() {
        return Err(TrajectoryAnalysisError::EmptySelection);
    }
    if coords.len() < 3 {
        return Err(TrajectoryAnalysisError::DegenerateGeometry {
            reason: format!(
                "{label} has only {} atom(s); Kabsch 3D rotation requires at least 3 non-collinear atoms",
                coords.len()
            ),
        });
    }
    let c = centroid(coords);
    let mut gram = Matrix3::<f64>::zeros();
    for p in coords {
        let d = Vector3::new(p[0], p[1], p[2]) - c;
        gram += d * d.transpose();
    }
    let svd = gram.svd(false, false);
    let mut s = [
        svd.singular_values[0],
        svd.singular_values[1],
        svd.singular_values[2],
    ];
    s.sort_by(|a, b| b.total_cmp(a));
    if s[0] <= 1e-12 {
        return Err(TrajectoryAnalysisError::DegenerateGeometry {
            reason: format!("{label} atoms are coincident (zero spatial variance)"),
        });
    }
    if s[1] <= 1e-10 * s[0].max(1.0) {
        return Err(TrajectoryAnalysisError::DegenerateGeometry {
            reason: format!(
                "{label} atoms are collinear (rank < 2); 3D Kabsch rotation is underdetermined"
            ),
        });
    }
    Ok(())
}

/// Kabsch 算法计算将 `mobile` 最优刚体叠加到 `reference` 的右手旋转与平移（单位：Å）
pub fn kabsch_align(
    mobile: &[[f64; 3]],
    reference: &[[f64; 3]],
) -> Result<KabschAlignment, TrajectoryAnalysisError> {
    if mobile.is_empty() || reference.is_empty() {
        return Err(TrajectoryAnalysisError::EmptySelection);
    }
    if mobile.len() != reference.len() {
        return Err(TrajectoryAnalysisError::LengthMismatch {
            mobile: mobile.len(),
            reference: reference.len(),
        });
    }
    validate_coords(mobile)?;
    validate_coords(reference)?;
    check_non_degenerate_for_kabsch(mobile, "mobile")?;
    check_non_degenerate_for_kabsch(reference, "reference")?;

    let cm = centroid(mobile);
    let cr = centroid(reference);

    // 协方差矩阵 H = sum_i (p_i - cm) * (q_i - cr)^T
    let mut h = Matrix3::<f64>::zeros();
    for (p, q) in mobile.iter().zip(reference.iter()) {
        let pm = Vector3::new(p[0], p[1], p[2]) - cm;
        let qr = Vector3::new(q[0], q[1], q[2]) - cr;
        h += pm * qr.transpose();
    }

    let svd = h.svd(true, true);
    let u = svd
        .u
        .ok_or_else(|| TrajectoryAnalysisError::DegenerateGeometry {
            reason: "SVD failed to produce U".to_string(),
        })?;
    let v_t = svd
        .v_t
        .ok_or_else(|| TrajectoryAnalysisError::DegenerateGeometry {
            reason: "SVD failed to produce V^T".to_string(),
        })?;
    let v = v_t.transpose();

    let det = (v * u.transpose()).determinant();
    let sign = if det < 0.0 { -1.0 } else { 1.0 };
    let corr = Matrix3::from_diagonal(&Vector3::new(1.0, 1.0, sign));
    let rot = v * corr * u.transpose();
    let trans = cr - rot * cm;

    let mut aligned = Vec::with_capacity(mobile.len());
    let mut sq_err_sum = 0.0f64;
    for (p, q) in mobile.iter().zip(reference.iter()) {
        let pv = Vector3::new(p[0], p[1], p[2]);
        let ap = rot * pv + trans;
        let qv = Vector3::new(q[0], q[1], q[2]);
        sq_err_sum += (ap - qv).norm_squared();
        aligned.push([ap.x, ap.y, ap.z]);
    }
    let rmsd_val = (sq_err_sum / mobile.len() as f64).sqrt();

    Ok(KabschAlignment {
        rotation: [
            [rot[(0, 0)], rot[(0, 1)], rot[(0, 2)]],
            [rot[(1, 0)], rot[(1, 1)], rot[(1, 2)]],
            [rot[(2, 0)], rot[(2, 1)], rot[(2, 2)]],
        ],
        translation: [trans.x, trans.y, trans.z],
        aligned_positions: aligned,
        rmsd_angstrom: rmsd_val,
        unit: "Angstrom".to_string(),
    })
}

/// 计算两组坐标之间的 RMSD（单位：Å），可选是否先执行 Kabsch 刚体对齐
pub fn rmsd(
    mobile: &[[f64; 3]],
    reference: &[[f64; 3]],
    align: bool,
) -> Result<f64, TrajectoryAnalysisError> {
    if mobile.is_empty() || reference.is_empty() {
        return Err(TrajectoryAnalysisError::EmptySelection);
    }
    if mobile.len() != reference.len() {
        return Err(TrajectoryAnalysisError::LengthMismatch {
            mobile: mobile.len(),
            reference: reference.len(),
        });
    }
    validate_coords(mobile)?;
    validate_coords(reference)?;

    if align {
        return Ok(kabsch_align(mobile, reference)?.rmsd_angstrom);
    }

    let mut sq_sum = 0.0f64;
    for (p, q) in mobile.iter().zip(reference.iter()) {
        let dx = p[0] - q[0];
        let dy = p[1] - q[1];
        let dz = p[2] - q[2];
        sq_sum += dx * dx + dy * dy + dz * dz;
    }
    Ok((sq_sum / mobile.len() as f64).sqrt())
}

/// O(atoms) 流式 Welford RMSF 累加器（绝不在内存中保存 frames × atoms 矩阵）
#[derive(Debug, Clone)]
pub struct StreamingRmsfAccumulator {
    mean: Vec<[f64; 3]>,
    m2_sq_dist: Vec<f64>,
    frame_count: usize,
}

impl StreamingRmsfAccumulator {
    pub fn new(selected_atom_count: usize) -> Result<Self, TrajectoryAnalysisError> {
        if selected_atom_count == 0 {
            return Err(TrajectoryAnalysisError::EmptySelection);
        }
        Ok(Self {
            mean: vec![[0.0; 3]; selected_atom_count],
            m2_sq_dist: vec![0.0; selected_atom_count],
            frame_count: 0,
        })
    }

    /// 流式喂入一帧选区坐标（Å），仅占 O(atoms) 内存
    pub fn push_frame(&mut self, positions: &[[f64; 3]]) -> Result<(), TrajectoryAnalysisError> {
        if positions.len() != self.mean.len() {
            return Err(TrajectoryAnalysisError::LengthMismatch {
                mobile: positions.len(),
                reference: self.mean.len(),
            });
        }
        validate_coords(positions)?;
        self.frame_count += 1;
        let inv_n = 1.0 / (self.frame_count as f64);

        for (i, p) in positions.iter().enumerate() {
            let mu = &mut self.mean[i];
            let dx1 = p[0] - mu[0];
            let dy1 = p[1] - mu[1];
            let dz1 = p[2] - mu[2];
            mu[0] += dx1 * inv_n;
            mu[1] += dy1 * inv_n;
            mu[2] += dz1 * inv_n;
            let dx2 = p[0] - mu[0];
            let dy2 = p[1] - mu[1];
            let dz2 = p[2] - mu[2];
            self.m2_sq_dist[i] += dx1 * dx2 + dy1 * dy2 + dz1 * dz2;
        }
        Ok(())
    }

    pub fn frame_count(&self) -> usize {
        self.frame_count
    }

    /// 输出逐原子 RMSF（单位：Å），定义为 `sqrt(mean_t ||r_i(t) - mean_r_i||^2)`
    pub fn finish(&self) -> Result<Vec<f64>, TrajectoryAnalysisError> {
        if self.frame_count == 0 {
            return Err(TrajectoryAnalysisError::EmptyTrajectory);
        }
        let inv_f = 1.0 / (self.frame_count as f64);
        Ok(self
            .m2_sq_dist
            .iter()
            .map(|&m2| (m2.max(0.0) * inv_f).sqrt())
            .collect())
    }
}

fn extract_selected_coords(
    frame_positions: &[[f32; 3]],
    selection: &[usize],
) -> Result<Vec<[f64; 3]>, TrajectoryAnalysisError> {
    if selection.is_empty() {
        return Err(TrajectoryAnalysisError::EmptySelection);
    }
    let total = frame_positions.len();
    let mut out = Vec::with_capacity(selection.len());
    for &idx in selection {
        if idx >= total {
            return Err(TrajectoryAnalysisError::SelectionOutOfBounds {
                index: idx,
                atom_count: total,
            });
        }
        let p = frame_positions[idx];
        out.push([p[0] as f64, p[1] as f64, p[2] as f64]);
    }
    Ok(out)
}

/// 对整个轨迹流式计算相对于指定参考帧的 RMSD 时间序列（单位：Å）
pub fn compute_trajectory_rmsd(
    traj: &mut dyn Trajectory,
    reference_frame_idx: usize,
    selection: &[usize],
    align: bool,
) -> Result<RmsdSeriesReport, TrajectoryAnalysisError> {
    let total_frames = traj.frame_count();
    if total_frames == 0 {
        return Err(TrajectoryAnalysisError::EmptyTrajectory);
    }
    let ref_frame = traj
        .frame(reference_frame_idx)
        .map_err(|e| TrajectoryAnalysisError::TrajectoryIo(e.to_string()))?;
    let ref_coords = extract_selected_coords(&ref_frame.positions, selection)?;

    let mut frame_indices = Vec::with_capacity(total_frames);
    let mut times_ps = Vec::with_capacity(total_frames);
    let mut rmsd_angstrom = Vec::with_capacity(total_frames);

    for f in 0..total_frames {
        let frame = traj
            .frame(f)
            .map_err(|e| TrajectoryAnalysisError::TrajectoryIo(e.to_string()))?;
        let coords = extract_selected_coords(&frame.positions, selection)?;
        let val = rmsd(&coords, &ref_coords, align)?;
        frame_indices.push(f);
        times_ps.push(frame.time_ps);
        rmsd_angstrom.push(val);
    }

    Ok(RmsdSeriesReport {
        frame_indices,
        times_ps,
        rmsd_angstrom,
        aligned: align,
        unit: "Angstrom".to_string(),
    })
}

/// 对整个轨迹执行 O(atoms) 流式 RMSF 计算（可选 Kabsch 对齐至参考帧，单位：Å）
pub fn rmsf(
    traj: &mut dyn Trajectory,
    reference_frame_idx: usize,
    selection: &[usize],
    align: bool,
) -> Result<RmsfReport, TrajectoryAnalysisError> {
    let total_frames = traj.frame_count();
    if total_frames == 0 {
        return Err(TrajectoryAnalysisError::EmptyTrajectory);
    }
    let ref_frame = traj
        .frame(reference_frame_idx)
        .map_err(|e| TrajectoryAnalysisError::TrajectoryIo(e.to_string()))?;
    let ref_coords = extract_selected_coords(&ref_frame.positions, selection)?;
    let mut acc = StreamingRmsfAccumulator::new(selection.len())?;

    for f in 0..total_frames {
        let frame = traj
            .frame(f)
            .map_err(|e| TrajectoryAnalysisError::TrajectoryIo(e.to_string()))?;
        let coords = extract_selected_coords(&frame.positions, selection)?;
        if align {
            let aligned = kabsch_align(&coords, &ref_coords)?;
            acc.push_frame(&aligned.aligned_positions)?;
        } else {
            acc.push_frame(&coords)?;
        }
    }

    Ok(RmsfReport {
        atom_indices: selection.to_vec(),
        rmsf_angstrom: acc.finish()?,
        frame_count: acc.frame_count(),
        aligned: align,
        unit: "Angstrom".to_string(),
    })
}

#[cfg(test)]
#[path = "../../../tests/integration/science_metrics.rs"]
mod science_metrics_tests;
