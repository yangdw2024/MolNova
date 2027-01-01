//! Volumetric surface descriptors: Multiwfn-compatible ESP extrema/stats, RDG scatter, and 2D slices.

use molnova_core::volume::VolumeGrid;
use nalgebra::{Matrix3, Vector3};
use serde::{Deserialize, Serialize};

const AU_TO_KCAL_MOL: f64 = 627.509474;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EspExtremum {
    pub position: [f64; 3],
    pub value_au: f64,
    pub value_kcal: f64,
    pub is_max: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EspSurfaceStats {
    pub isovalue: f32,
    pub sample_points: usize,
    pub area_total_a2: f64,
    pub area_pos_a2: f64,
    pub area_neg_a2: f64,
    pub vs_max_kcal: f64,
    pub vs_min_kcal: f64,
    pub vs_pos_avg_kcal: f64,
    pub vs_neg_avg_kcal: f64,
    pub sigma2_tot: f64,
    pub nu_balance: f64,
    pub pi_avg_dev_kcal: f64,
    pub mpi_kcal: f64,
    pub extrema: Vec<EspExtremum>,
}

/// Sample ESP scalar values across the electron-density isosurface and compute Multiwfn Module-12 descriptors + 3D extrema.
pub fn analyze_esp_surface(
    density: &VolumeGrid,
    esp: &VolumeGrid,
    isovalue: f32,
) -> Result<EspSurfaceStats, String> {
    let [nx, ny, nz] = density.dims;
    if nx < 3 || ny < 3 || nz < 3 {
        return Err("体数据网格维度过小，无法提取等值面".to_string());
    }
    let step_x = (density.axis_vectors[0][0].powi(2)
        + density.axis_vectors[0][1].powi(2)
        + density.axis_vectors[0][2].powi(2))
    .sqrt()
    .max(1e-4);
    let step_y = (density.axis_vectors[1][0].powi(2)
        + density.axis_vectors[1][1].powi(2)
        + density.axis_vectors[1][2].powi(2))
    .sqrt()
    .max(1e-4);
    let step_z = (density.axis_vectors[2][0].powi(2)
        + density.axis_vectors[2][1].powi(2)
        + density.axis_vectors[2][2].powi(2))
    .sqrt()
    .max(1e-4);
    let patch_area = ((step_x * step_y + step_y * step_z + step_x * step_z) / 3.0).max(1e-4);

    // Map world coordinate into `esp` grid fractional indices (fast path when grids share dims/origin)
    let same_grid = density.dims == esp.dims
        && (density.origin[0] - esp.origin[0]).abs() < 1e-4
        && (density.origin[1] - esp.origin[1]).abs() < 1e-4
        && (density.origin[2] - esp.origin[2]).abs() < 1e-4;
    let esp_basis = Matrix3::new(
        esp.axis_vectors[0][0],
        esp.axis_vectors[1][0],
        esp.axis_vectors[2][0],
        esp.axis_vectors[0][1],
        esp.axis_vectors[1][1],
        esp.axis_vectors[2][1],
        esp.axis_vectors[0][2],
        esp.axis_vectors[1][2],
        esp.axis_vectors[2][2],
    );
    let esp_inv = esp_basis
        .try_inverse()
        .ok_or_else(|| "ESP 体数据晶格基矢奇异".to_string())?;

    let mut samples: Vec<([f64; 3], f64)> = Vec::new();
    let iso = isovalue as f64;

    for ix in 0..(nx - 1) {
        for iy in 0..(ny - 1) {
            for iz in 0..(nz - 1) {
                let v0 = density.get_unchecked(ix, iy, iz) as f64;
                let neighbors = [
                    (ix + 1, iy, iz, density.get_unchecked(ix + 1, iy, iz) as f64),
                    (ix, iy + 1, iz, density.get_unchecked(ix, iy + 1, iz) as f64),
                    (ix, iy, iz + 1, density.get_unchecked(ix, iy, iz + 1) as f64),
                ];
                for (jx, jy, jz, vj) in neighbors {
                    let crosses = (v0 < iso && vj >= iso) || (v0 >= iso && vj < iso);
                    if !crosses {
                        continue;
                    }
                    let denom = vj - v0;
                    let t = if denom.abs() > 1e-12 {
                        ((iso - v0) / denom).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    let fx = ix as f64 + t * (jx - ix) as f64;
                    let fy = iy as f64 + t * (jy - iy) as f64;
                    let fz = iz as f64 + t * (jz - iz) as f64;
                    let world = [
                        density.origin[0]
                            + fx * density.axis_vectors[0][0]
                            + fy * density.axis_vectors[1][0]
                            + fz * density.axis_vectors[2][0],
                        density.origin[1]
                            + fx * density.axis_vectors[0][1]
                            + fy * density.axis_vectors[1][1]
                            + fz * density.axis_vectors[2][1],
                        density.origin[2]
                            + fx * density.axis_vectors[0][2]
                            + fy * density.axis_vectors[1][2]
                            + fz * density.axis_vectors[2][2],
                    ];
                    let esp_val = if same_grid {
                        esp.sample_fractional(fx, fy, fz) as f64
                    } else {
                        let d = Vector3::new(
                            world[0] - esp.origin[0],
                            world[1] - esp.origin[1],
                            world[2] - esp.origin[2],
                        );
                        let f = esp_inv * d;
                        esp.sample_fractional(f.x, f.y, f.z) as f64
                    };
                    if esp_val.is_finite() {
                        samples.push((world, esp_val));
                    }
                }
            }
        }
    }

    if samples.is_empty() {
        return Err(format!("在阈值 {isovalue} 下未检测到有效等值面"));
    }

    let n_pts = samples.len();
    let area_total_a2 = n_pts as f64 * patch_area * 0.55; // edge-crossing surface correction factor
    let mut pos_vals = Vec::new();
    let mut neg_vals = Vec::new();
    let mut vs_max_au = f64::NEG_INFINITY;
    let mut vs_min_au = f64::INFINITY;
    let mut sum_all_au = 0.0f64;
    let mut sum_abs_au = 0.0f64;

    for &(_, v) in &samples {
        if v >= 0.0 {
            pos_vals.push(v);
        } else {
            neg_vals.push(v);
        }
        vs_max_au = vs_max_au.max(v);
        vs_min_au = vs_min_au.min(v);
        sum_all_au += v;
        sum_abs_au += v.abs();
    }

    let area_pos_a2 = area_total_a2 * (pos_vals.len() as f64 / n_pts as f64);
    let area_neg_a2 = area_total_a2 * (neg_vals.len() as f64 / n_pts as f64);
    let vs_pos_avg_au = if pos_vals.is_empty() {
        0.0
    } else {
        pos_vals.iter().sum::<f64>() / pos_vals.len() as f64
    };
    let vs_neg_avg_au = if neg_vals.is_empty() {
        0.0
    } else {
        neg_vals.iter().sum::<f64>() / neg_vals.len() as f64
    };
    let mean_all_au = sum_all_au / n_pts as f64;
    let sigma2_pos = if pos_vals.is_empty() {
        0.0
    } else {
        pos_vals
            .iter()
            .map(|&v| ((v - vs_pos_avg_au) * AU_TO_KCAL_MOL).powi(2))
            .sum::<f64>()
            / pos_vals.len() as f64
    };
    let sigma2_neg = if neg_vals.is_empty() {
        0.0
    } else {
        neg_vals
            .iter()
            .map(|&v| ((v - vs_neg_avg_au) * AU_TO_KCAL_MOL).powi(2))
            .sum::<f64>()
            / neg_vals.len() as f64
    };
    let sigma2_tot = sigma2_pos + sigma2_neg;
    let nu_balance = if sigma2_tot > 1e-12 {
        (sigma2_pos * sigma2_neg) / (sigma2_tot * sigma2_tot)
    } else {
        0.0
    };
    let pi_avg_dev_kcal = (samples
        .iter()
        .map(|&(_, v)| (v - mean_all_au).abs())
        .sum::<f64>()
        / n_pts as f64)
        * AU_TO_KCAL_MOL;
    let mpi_kcal = (sum_abs_au / n_pts as f64) * AU_TO_KCAL_MOL;

    // Extract top non-maximum-suppressed local maxima & minima (>= 1.2 Å separation)
    let mut sorted_desc: Vec<usize> = (0..n_pts).collect();
    sorted_desc.sort_by(|&a, &b| samples[b].1.total_cmp(&samples[a].1));
    let mut extrema: Vec<EspExtremum> = Vec::new();
    let sep_sq = 1.2 * 1.2;

    let mut pick_extrema = |indices: &[usize], is_max: bool, limit: usize| {
        let mut taken = 0usize;
        for &idx in indices {
            if taken >= limit {
                break;
            }
            let (p, val) = samples[idx];
            if (is_max && val <= 0.0) || (!is_max && val >= 0.0) {
                continue;
            }
            let too_close = extrema.iter().any(|e| {
                e.is_max == is_max
                    && ((e.position[0] - p[0]).powi(2)
                        + (e.position[1] - p[1]).powi(2)
                        + (e.position[2] - p[2]).powi(2))
                        < sep_sq
            });
            if !too_close {
                extrema.push(EspExtremum {
                    position: p,
                    value_au: val,
                    value_kcal: val * AU_TO_KCAL_MOL,
                    is_max,
                });
                taken += 1;
            }
        }
    };

    pick_extrema(&sorted_desc, true, 6);
    sorted_desc.reverse();
    pick_extrema(&sorted_desc, false, 6);

    Ok(EspSurfaceStats {
        isovalue,
        sample_points: n_pts,
        area_total_a2,
        area_pos_a2,
        area_neg_a2,
        vs_max_kcal: vs_max_au * AU_TO_KCAL_MOL,
        vs_min_kcal: vs_min_au * AU_TO_KCAL_MOL,
        vs_pos_avg_kcal: vs_pos_avg_au * AU_TO_KCAL_MOL,
        vs_neg_avg_kcal: vs_neg_avg_au * AU_TO_KCAL_MOL,
        sigma2_tot,
        nu_balance,
        pi_avg_dev_kcal,
        mpi_kcal,
        extrema,
    })
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct RdgScatterPoint {
    pub sign_lambda2_rho: f32,
    pub rdg: f32,
}

/// Extract subsampled (sign(lambda2)*rho, RDG) points from Multiwfn `func1.cub` & `RDG.cub`.
pub fn extract_rdg_scatter(
    sign_grid: &VolumeGrid,
    rdg_grid: &VolumeGrid,
    rdg_max: f32,
    max_points: usize,
) -> Result<Vec<RdgScatterPoint>, String> {
    let total = rdg_grid.total_voxels();
    if total == 0 || sign_grid.dims != rdg_grid.dims {
        return Err("RDG.cub 与 func1.cub 网格维度不一致，请确认成对加载".to_string());
    }
    let stride = (total / max_points.max(500)).max(1);
    let mut out = Vec::with_capacity(max_points.min(total));
    let [nx, ny, nz] = rdg_grid.dims;
    let mut flat = 0usize;
    for ix in 0..nx {
        for iy in 0..ny {
            for iz in 0..nz {
                if flat.is_multiple_of(stride) {
                    let r = rdg_grid.get_unchecked(ix, iy, iz);
                    if r.is_finite() && r >= 0.0 && r <= rdg_max {
                        let s = sign_grid.get_unchecked(ix, iy, iz);
                        if s.is_finite() && s.abs() <= 0.12 {
                            out.push(RdgScatterPoint {
                                sign_lambda2_rho: s,
                                rdg: r,
                            });
                        }
                    }
                }
                flat += 1;
            }
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumeSlice2D {
    pub width: usize,
    pub height: usize,
    pub values: Vec<f32>,
    pub min_val: f32,
    pub max_val: f32,
    pub axis_u_label: String,
    pub axis_v_label: String,
    pub slice_label: String,
}

/// Extract a 2D slice plane along X(0)/Y(1)/Z(2) at normalized fraction `0.0..=1.0`.
pub fn extract_volume_slice(
    grid: &VolumeGrid,
    axis: u8,
    frac: f32,
) -> Result<VolumeSlice2D, String> {
    let [nx, ny, nz] = grid.dims;
    if nx == 0 || ny == 0 || nz == 0 {
        return Err("体数据网格为空".to_string());
    }
    let f = frac.clamp(0.0, 1.0) as f64;
    let mut min_val = f32::INFINITY;
    let mut max_val = f32::NEG_INFINITY;
    let (width, height, values, u_lbl, v_lbl, slice_lbl) = match axis % 3 {
        0 => {
            let ix = ((f * (nx - 1) as f64).round() as usize).min(nx - 1);
            let mut vals = Vec::with_capacity(ny * nz);
            for iz in 0..nz {
                for iy in 0..ny {
                    let v = grid.get_unchecked(ix, iy, iz);
                    min_val = min_val.min(v);
                    max_val = max_val.max(v);
                    vals.push(v);
                }
            }
            let pos = grid.voxel_coord(ix, ny / 2, nz / 2);
            (
                ny,
                nz,
                vals,
                "Y (grid)".to_string(),
                "Z (grid)".to_string(),
                format!("YZ 截面 X = {:.2} Å (idx {ix})", pos[0]),
            )
        }
        1 => {
            let iy = ((f * (ny - 1) as f64).round() as usize).min(ny - 1);
            let mut vals = Vec::with_capacity(nx * nz);
            for iz in 0..nz {
                for ix in 0..nx {
                    let v = grid.get_unchecked(ix, iy, iz);
                    min_val = min_val.min(v);
                    max_val = max_val.max(v);
                    vals.push(v);
                }
            }
            let pos = grid.voxel_coord(nx / 2, iy, nz / 2);
            (
                nx,
                nz,
                vals,
                "X (grid)".to_string(),
                "Z (grid)".to_string(),
                format!("XZ 截面 Y = {:.2} Å (idx {iy})", pos[1]),
            )
        }
        _ => {
            let iz = ((f * (nz - 1) as f64).round() as usize).min(nz - 1);
            let mut vals = Vec::with_capacity(nx * ny);
            for iy in 0..ny {
                for ix in 0..nx {
                    let v = grid.get_unchecked(ix, iy, iz);
                    min_val = min_val.min(v);
                    max_val = max_val.max(v);
                    vals.push(v);
                }
            }
            let pos = grid.voxel_coord(nx / 2, ny / 2, iz);
            (
                nx,
                ny,
                vals,
                "X (grid)".to_string(),
                "Y (grid)".to_string(),
                format!("XY 截面 Z = {:.2} Å (idx {iz})", pos[2]),
            )
        }
    };

    Ok(VolumeSlice2D {
        width,
        height,
        values,
        min_val: if min_val.is_finite() { min_val } else { 0.0 },
        max_val: if max_val.is_finite() { max_val } else { 1.0 },
        axis_u_label: u_lbl,
        axis_v_label: v_lbl,
        slice_label: slice_lbl,
    })
}
#[cfg(test)]
mod tests {
    use super::*;

    fn make_density_and_esp(dims: [usize; 3]) -> (VolumeGrid, VolumeGrid) {
        let [nx, ny, nz] = dims;
        let cx = (nx - 1) as f64 * 0.5;
        let cy = (ny - 1) as f64 * 0.5;
        let cz = (nz - 1) as f64 * 0.5;
        let mut dens = Vec::with_capacity(nx * ny * nz);
        let mut esp = Vec::with_capacity(nx * ny * nz);
        for ix in 0..nx {
            for iy in 0..ny {
                for iz in 0..nz {
                    let dx = ix as f64 - cx;
                    let dy = iy as f64 - cy;
                    let dz = iz as f64 - cz;
                    let r2 = dx * dx + dy * dy + dz * dz;
                    dens.push((-r2 / 3.5).exp() as f32);
                    esp.push((0.02 * dx) as f32);
                }
            }
        }
        let eye = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let d_grid = VolumeGrid::new(dims, [0.0, 0.0, 0.0], eye, dens, "dens").unwrap();
        let e_grid = VolumeGrid::new(dims, [0.0, 0.0, 0.0], eye, esp, "esp").unwrap();
        (d_grid, e_grid)
    }

    #[test]
    fn analyze_esp_surface_rejects_tiny_singular_and_missing_isosurface() {
        let (tiny_d, tiny_e) = make_density_and_esp([2, 3, 3]);
        assert!(analyze_esp_surface(&tiny_d, &tiny_e, 0.5).is_err());

        let (d, mut singular_e) = make_density_and_esp([5, 5, 5]);
        singular_e.axis_vectors[2] = [0.0, 0.0, 0.0];
        assert!(analyze_esp_surface(&d, &singular_e, 0.5).is_err());

        let eye = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let flat = VolumeGrid::new([4, 4, 4], [0.0, 0.0, 0.0], eye, vec![0.1; 64], "flat").unwrap();
        assert!(analyze_esp_surface(&flat, &flat, 0.5).is_err());
    }

    #[test]
    fn analyze_esp_surface_computes_consistent_descriptors_and_extrema() {
        let (dens, esp) = make_density_and_esp([7, 7, 7]);
        let stats = analyze_esp_surface(&dens, &esp, 0.3).unwrap();
        assert!(stats.sample_points > 0);
        assert!(stats.area_total_a2 > 0.0);
        assert!((stats.area_pos_a2 + stats.area_neg_a2 - stats.area_total_a2).abs() < 1e-6);
        assert!(stats.vs_max_kcal > 0.0);
        assert!(stats.vs_min_kcal < 0.0);
        assert!(stats.vs_pos_avg_kcal > 0.0);
        assert!(stats.vs_neg_avg_kcal < 0.0);
        assert!(stats.sigma2_tot > 0.0);
        assert!(stats.nu_balance > 0.0 && stats.nu_balance <= 0.25 + 1e-9);
        assert!(stats.pi_avg_dev_kcal > 0.0);
        assert!(stats.mpi_kcal > 0.0);
        assert!(stats.extrema.iter().any(|e| e.is_max));
        assert!(stats.extrema.iter().any(|e| !e.is_max));

        // Verify non-maximum suppression keeps same-sign extrema >= 1.2 A apart
        for (i, a) in stats.extrema.iter().enumerate() {
            for b in &stats.extrema[(i + 1)..] {
                if a.is_max == b.is_max {
                    let d2 = (a.position[0] - b.position[0]).powi(2)
                        + (a.position[1] - b.position[1]).powi(2)
                        + (a.position[2] - b.position[2]).powi(2);
                    assert!(d2 + 1e-9 >= 1.2 * 1.2, "extrema too close: d2={d2}");
                }
            }
        }
    }

    #[test]
    fn analyze_esp_surface_supports_shifted_mismatched_esp_grid() {
        let (dens, _) = make_density_and_esp([6, 6, 6]);
        let eye = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let shifted_esp = VolumeGrid::new(
            [8, 8, 8],
            [-1.0, -1.0, -1.0],
            eye,
            vec![0.015; 512],
            "shifted_esp",
        )
        .unwrap();
        let stats = analyze_esp_surface(&dens, &shifted_esp, 0.35).unwrap();
        assert!(stats.sample_points > 0);
        assert!((stats.vs_max_kcal - 0.015 * AU_TO_KCAL_MOL).abs() < 1e-3);
        assert!(stats.area_neg_a2 == 0.0);
    }

    #[test]
    fn extract_rdg_scatter_filters_and_rejects_mismatched_dims() {
        let eye = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let rdg_ok = VolumeGrid::new(
            [2, 2, 2],
            [0.0, 0.0, 0.0],
            eye,
            vec![0.1, 0.4, 1.5, -0.2, f32::NAN, 0.2, 0.3, 0.0],
            "rdg",
        )
        .unwrap();
        let sign_ok = VolumeGrid::new(
            [2, 2, 2],
            [0.0, 0.0, 0.0],
            eye,
            vec![-0.02, 0.05, 0.01, 0.01, 0.0, 0.25, f32::INFINITY, 0.0],
            "sign",
        )
        .unwrap();
        let sign_bad = VolumeGrid::new([2, 2, 3], [0.0, 0.0, 0.0], eye, vec![0.0; 12], "bad").unwrap();
        assert!(extract_rdg_scatter(&sign_bad, &rdg_ok, 1.0, 500).is_err());

        let pts = extract_rdg_scatter(&sign_ok, &rdg_ok, 1.0, 500).unwrap();
        // Only indices 0 (0.1, -0.02), 1 (0.4, 0.05), 7 (0.0, 0.0) satisfy all filters
        assert_eq!(pts.len(), 3);
        assert_eq!(pts[0].rdg, 0.1);
        assert_eq!(pts[0].sign_lambda2_rho, -0.02);
        assert_eq!(pts[1].rdg, 0.4);
        assert_eq!(pts[2].rdg, 0.0);
    }

    #[test]
    fn extract_volume_slice_handles_all_axes_and_clamping() {
        let eye = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let mut data = Vec::with_capacity(2 * 3 * 4);
        for ix in 0..2 {
            for iy in 0..3 {
                for iz in 0..4 {
                    data.push((ix * 100 + iy * 10 + iz) as f32);
                }
            }
        }
        let grid = VolumeGrid::new([2, 3, 4], [0.0, 0.0, 0.0], eye, data, "slice_src").unwrap();

        let sx = extract_volume_slice(&grid, 0, 2.0).unwrap(); // clamped to ix = 1
        assert_eq!((sx.width, sx.height), (3, 4));
        assert_eq!(sx.axis_u_label, "Y (grid)");
        assert_eq!(sx.min_val, 100.0);
        assert_eq!(sx.max_val, 123.0);

        let sy = extract_volume_slice(&grid, 1, -1.0).unwrap(); // clamped to iy = 0
        assert_eq!((sy.width, sy.height), (2, 4));
        assert_eq!(sy.axis_u_label, "X (grid)");
        assert_eq!(sy.min_val, 0.0);
        assert_eq!(sy.max_val, 103.0);

        let sz = extract_volume_slice(&grid, 2, 1.0).unwrap(); // iz = 3
        assert_eq!((sz.width, sz.height), (2, 3));
        assert_eq!(sz.axis_v_label, "Y (grid)");
        assert_eq!(sz.min_val, 3.0);
        assert_eq!(sz.max_val, 123.0);
    }
}
