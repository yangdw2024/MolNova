//! MD trajectory analytics: Rg(t), PBC-unwrapped MSD(t), geometry series, density profile & RDF.

use super::*;
use crate::trajectory::TrajectoryCache;
use molnova_core::molecule::Molecule;
use nalgebra::Vector3;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RgSeriesReport {
    pub frame_indices: Vec<f64>,
    pub times_ps: Vec<f64>,
    pub rg_ang: Vec<f64>,
    pub rg_x: Vec<f64>,
    pub rg_y: Vec<f64>,
    pub rg_z: Vec<f64>,
    pub mean_rg_ang: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MsdReport {
    pub times_ps: Vec<f64>,
    pub msd_ang2: Vec<f64>,
    pub diffusion_a2_per_ps: f64,
    pub diffusion_cm2_per_s: f64,
    pub r_squared: f64,
    pub fit_start_ps: f64,
    pub fit_end_ps: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GeomMeasureKind {
    Distance(usize, usize),
    Angle(usize, usize, usize),
    Dihedral(usize, usize, usize, usize),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeomTimeSeriesReport {
    pub times_ps: Vec<f64>,
    pub values: Vec<f64>,
    pub unit: String,
    pub label: String,
    pub mean: f64,
    pub std_dev: f64,
    pub hist_centers: Vec<f64>,
    pub hist_counts: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DensityProfileGroup {
    pub name: String,
    pub mass_density_g_cm3: Vec<f64>,
    pub number_density_nm3: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DensityProfileReport {
    pub axis: u8,
    pub coords_ang: Vec<f64>,
    pub groups: Vec<DensityProfileGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RdfCnReport {
    pub label: String,
    pub r_angstrom: Vec<f64>,
    pub g_r: Vec<f64>,
    pub cn_r: Vec<f64>,
    pub peak_r: f64,
    pub peak_g: f64,
    pub used_pbc: bool,
    pub elapsed_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NonCovalentKind {
    HydrogenBond,
    HalogenBond,
    ChalcogenLock,
}

impl NonCovalentKind {
    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::HydrogenBond, true) => "氢键 (H-Bond)",
            (Self::HydrogenBond, false) => "H-Bond",
            (Self::HalogenBond, true) => "卤键 (C-X···Y)",
            (Self::HalogenBond, false) => "Halogen Bond",
            (Self::ChalcogenLock, true) => "硫属构象锁 (S···O/F/N)",
            (Self::ChalcogenLock, false) => "S···O/F/N Lock",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NonCovalentContact {
    pub kind: NonCovalentKind,
    pub anchor_atom: usize,
    pub center_atom: usize,
    pub acceptor_atom: usize,
    pub label: String,
    pub distance_ang: f64,
    pub angle_deg: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NonCovalentReport {
    pub hbond_count: usize,
    pub xbond_count: usize,
    pub chalcogen_count: usize,
    pub contacts: Vec<NonCovalentContact>,
    pub elapsed_ms: f64,
}

pub fn compute_rg_series(
    mol: &Molecule,
    traj: &mut TrajectoryCache,
    atom_indices: &[usize],
) -> Result<RgSeriesReport, String> {
    let total_frames = traj.frame_count();
    if total_frames == 0 {
        return Err("轨迹帧数为 0".to_string());
    }
    if atom_indices.is_empty() {
        return Err("计算 Rg 的原子集合为空".to_string());
    }
    let n_common = traj.atom_count().min(mol.atoms.len());
    let valid: Vec<(usize, f64)> = atom_indices
        .iter()
        .copied()
        .filter(|&i| i < n_common)
        .map(|i| (i, atomic_mass(mol.atoms.elements[i].0)))
        .collect();
    if valid.is_empty() {
        return Err("所选原子索引超出轨迹原子范围".to_string());
    }
    let total_mass: f64 = valid.iter().map(|(_, m)| *m).sum::<f64>().max(1e-6);

    let orig = traj.current_index();
    let mut frame_indices = Vec::with_capacity(total_frames);
    let mut times_ps = Vec::with_capacity(total_frames);
    let mut rg_ang = Vec::with_capacity(total_frames);
    let mut rg_x = Vec::with_capacity(total_frames);
    let mut rg_y = Vec::with_capacity(total_frames);
    let mut rg_z = Vec::with_capacity(total_frames);

    for f in 0..total_frames {
        let fr = traj.seek(f).map_err(|e| format!("读取第 {f} 帧失败: {e}"))?;
        let mut com = [0.0f64; 3];
        for &(i, m) in &valid {
            let p = fr.positions[i];
            com[0] += p[0] as f64 * m;
            com[1] += p[1] as f64 * m;
            com[2] += p[2] as f64 * m;
        }
        com = [com[0] / total_mass, com[1] / total_mass, com[2] / total_mass];

        let mut ixx = 0.0f64;
        let mut iyy = 0.0f64;
        let mut izz = 0.0f64;
        for &(i, m) in &valid {
            let p = fr.positions[i];
            let dx = p[0] as f64 - com[0];
            let dy = p[1] as f64 - com[1];
            let dz = p[2] as f64 - com[2];
            ixx += m * dx * dx;
            iyy += m * dy * dy;
            izz += m * dz * dz;
        }
        let vx = ixx / total_mass;
        let vy = iyy / total_mass;
        let vz = izz / total_mass;
        frame_indices.push(f as f64);
        times_ps.push(fr.time_ps);
        rg_x.push(vx.sqrt());
        rg_y.push(vy.sqrt());
        rg_z.push(vz.sqrt());
        rg_ang.push((vx + vy + vz).sqrt());
    }
    let _ = traj.seek(orig);
    let mean_rg_ang = rg_ang.iter().sum::<f64>() / (rg_ang.len().max(1) as f64);
    Ok(RgSeriesReport {
        frame_indices,
        times_ps,
        rg_ang,
        rg_x,
        rg_y,
        rg_z,
        mean_rg_ang,
    })
}

pub fn compute_msd_and_diffusion(
    mol: &Molecule,
    traj: &mut TrajectoryCache,
    atom_indices: &[usize],
    fit_start_frac: f64,
    fit_end_frac: f64,
) -> Result<MsdReport, String> {
    let total_frames = traj.frame_count();
    if total_frames < 2 {
        return Err("计算 MSD 至少需要 2 帧轨迹".to_string());
    }
    let n_common = traj.atom_count().min(mol.atoms.len());
    let valid: Vec<usize> = atom_indices
        .iter()
        .copied()
        .filter(|&i| i < n_common)
        .collect();
    if valid.is_empty() {
        return Err("MSD 原子选区为空".to_string());
    }

    let orig = traj.current_index();
    let f0 = traj.seek(0).map_err(|e| format!("读取第 0 帧失败: {e}"))?;
    let mut unwrapped: Vec<[f64; 3]> = valid
        .iter()
        .map(|&i| {
            let p = f0.positions[i];
            [p[0] as f64, p[1] as f64, p[2] as f64]
        })
        .collect();
    let ref_pos = unwrapped.clone();
    let mut prev_raw = unwrapped.clone();

    let mut times_ps = Vec::with_capacity(total_frames);
    let mut msd_ang2 = Vec::with_capacity(total_frames);
    times_ps.push(f0.time_ps);
    msd_ang2.push(0.0);

    for f in 1..total_frames {
        let fr = traj.seek(f).map_err(|e| format!("读取第 {f} 帧失败: {e}"))?;
        let cell = fr.cell.as_ref().or(mol.cell.as_ref());
        let mut sum_sq = 0.0f64;
        for (k, &i) in valid.iter().enumerate() {
            let p = fr.positions[i];
            let cur = [p[0] as f64, p[1] as f64, p[2] as f64];
            let step_d = min_image_delta(prev_raw[k], cur, cell, true);
            unwrapped[k][0] += step_d[0];
            unwrapped[k][1] += step_d[1];
            unwrapped[k][2] += step_d[2];
            prev_raw[k] = cur;
            let dx = unwrapped[k][0] - ref_pos[k][0];
            let dy = unwrapped[k][1] - ref_pos[k][1];
            let dz = unwrapped[k][2] - ref_pos[k][2];
            sum_sq += dx * dx + dy * dy + dz * dz;
        }
        times_ps.push(fr.time_ps);
        msd_ang2.push(sum_sq / (valid.len() as f64));
    }
    let _ = traj.seek(orig);

    // Linear fit over [fit_start_frac..fit_end_frac] using t_rel = t - t[0]
    let i0 = ((total_frames as f64 * fit_start_frac.clamp(0.0, 0.8)).floor() as usize)
        .min(total_frames - 2);
    let i1 = ((total_frames as f64 * fit_end_frac.clamp(0.2, 1.0)).ceil() as usize)
        .clamp(i0 + 2, total_frames);
    let t_base = times_ps[0];
    let xs: Vec<f64> = times_ps[i0..i1]
        .iter()
        .enumerate()
        .map(|(k, &t)| if t > t_base || k == 0 { t - t_base } else { (i0 + k) as f64 })
        .collect();
    let ys = &msd_ang2[i0..i1];
    let m = xs.len() as f64;
    let mx = xs.iter().sum::<f64>() / m;
    let my = ys.iter().sum::<f64>() / m;
    let mut num = 0.0f64;
    let mut den = 0.0f64;
    for (&x, &y) in xs.iter().zip(ys.iter()) {
        num += (x - mx) * (y - my);
        den += (x - mx) * (x - mx);
    }
    let slope = if den > 1e-12 { num / den } else { 0.0 };
    let intercept = my - slope * mx;
    let mut ss_res = 0.0f64;
    let mut ss_tot = 0.0f64;
    for (&x, &y) in xs.iter().zip(ys.iter()) {
        let pred = slope * x + intercept;
        ss_res += (y - pred).powi(2);
        ss_tot += (y - my).powi(2);
    }
    let r_squared = if ss_tot > 1e-12 {
        (1.0 - ss_res / ss_tot).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let diffusion_a2_per_ps = (slope / 6.0).max(0.0);
    // 1 Å^2 / ps = 1e-16 m^2 / 1e-12 s = 1e-4 m^2/s = 1e-4 cm^2/s? Wait:
    // 1 Å = 1e-8 cm => 1 Å^2 = 1e-16 cm^2; 1 ps = 1e-12 s => 1 Å^2/ps = 1e-4 cm^2/s.
    let diffusion_cm2_per_s = diffusion_a2_per_ps * 1e-4;

    let fit_start_ps = times_ps[i0];
    let fit_end_ps = times_ps[i1 - 1];
    Ok(MsdReport {
        times_ps,
        msd_ang2,
        diffusion_a2_per_ps,
        diffusion_cm2_per_s,
        r_squared,
        fit_start_ps,
        fit_end_ps,
    })
}

pub fn compute_geom_time_series(
    mol: &Molecule,
    traj: &mut TrajectoryCache,
    kind: GeomMeasureKind,
    use_pbc: bool,
) -> Result<GeomTimeSeriesReport, String> {
    let total_frames = traj.frame_count();
    if total_frames == 0 {
        return Err("轨迹帧数为 0".to_string());
    }
    let n_common = traj.atom_count().min(mol.atoms.len());
    let needed: Vec<usize> = match kind {
        GeomMeasureKind::Distance(a, b) => vec![a, b],
        GeomMeasureKind::Angle(a, b, c) => vec![a, b, c],
        GeomMeasureKind::Dihedral(a, b, c, d) => vec![a, b, c, d],
    };
    if needed.iter().any(|&i| i >= n_common) {
        return Err(format!("原子索引超出轨迹原子数 (0..{n_common})"));
    }

    let orig = traj.current_index();
    let mut times_ps = Vec::with_capacity(total_frames);
    let mut values = Vec::with_capacity(total_frames);
    for f in 0..total_frames {
        let fr = traj.seek(f).map_err(|e| format!("读取第 {f} 帧失败: {e}"))?;
        let cell = fr.cell.as_ref().or(mol.cell.as_ref());
        let p_of = |idx: usize| -> [f64; 3] {
            let p = fr.positions[idx];
            [p[0] as f64, p[1] as f64, p[2] as f64]
        };
        let v = match kind {
            GeomMeasureKind::Distance(a, b) => {
                let d = min_image_delta(p_of(a), p_of(b), cell, use_pbc);
                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
            }
            GeomMeasureKind::Angle(a, b, c) => {
                let pb = p_of(b);
                let u = min_image_delta(pb, p_of(a), cell, use_pbc);
                let w = min_image_delta(pb, p_of(c), cell, use_pbc);
                let vu = Vector3::new(u[0], u[1], u[2]);
                let vw = Vector3::new(w[0], w[1], w[2]);
                let den = (vu.norm() * vw.norm()).max(1e-9);
                (vu.dot(&vw) / den).clamp(-1.0, 1.0).acos().to_degrees()
            }
            GeomMeasureKind::Dihedral(a, b, c, d) => {
                let pb = p_of(b);
                let b1_v = min_image_delta(p_of(a), pb, cell, use_pbc);
                let b2_v = min_image_delta(pb, p_of(c), cell, use_pbc);
                let b3_v = min_image_delta(p_of(c), p_of(d), cell, use_pbc);
                let b1 = Vector3::new(b1_v[0], b1_v[1], b1_v[2]);
                let b2 = Vector3::new(b2_v[0], b2_v[1], b2_v[2]);
                let b3 = Vector3::new(b3_v[0], b3_v[1], b3_v[2]);
                let b2_u = b2 / b2.norm().max(1e-9);
                let n1 = b1.cross(&b2);
                let n2 = b2.cross(&b3);
                let m1 = n1.cross(&b2_u);
                let x = n1.dot(&n2);
                let y = m1.dot(&n2);
                y.atan2(x).to_degrees()
            }
        };
        times_ps.push(fr.time_ps);
        values.push(v);
    }
    let _ = traj.seek(orig);

    let m = values.len().max(1) as f64;
    let mean = values.iter().sum::<f64>() / m;
    let var = values.iter().map(|&v| (v - mean).powi(2)).sum::<f64>() / m;
    let vmin = values.iter().copied().fold(f64::INFINITY, f64::min);
    let vmax = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let n_bins = 24usize;
    let span = (vmax - vmin).max(1e-4);
    let step = span / n_bins as f64;
    let mut hist_counts = vec![0.0f64; n_bins];
    let hist_centers: Vec<f64> = (0..n_bins).map(|b| vmin + (b as f64 + 0.5) * step).collect();
    for &v in &values {
        let b = (((v - vmin) / step).floor() as usize).min(n_bins - 1);
        hist_counts[b] += 1.0;
    }

    let (unit, label) = match kind {
        GeomMeasureKind::Distance(a, b) => ("Å".to_string(), format!("d({a}-{b})")),
        GeomMeasureKind::Angle(a, b, c) => ("deg".to_string(), format!("∠({a}-{b}-{c})")),
        GeomMeasureKind::Dihedral(a, b, c, d) => {
            ("deg".to_string(), format!("φ({a}-{b}-{c}-{d})"))
        }
    };

    Ok(GeomTimeSeriesReport {
        times_ps,
        values,
        unit,
        label,
        mean,
        std_dev: var.sqrt(),
        hist_centers,
        hist_counts,
    })
}

pub fn compute_density_profile(
    mol: &Molecule,
    named_groups: &[(&str, Vec<usize>)],
    axis: u8,
    n_bins: usize,
) -> Result<DensityProfileReport, String> {
    let n = mol.atoms.len();
    if n == 0 {
        return Err("当前未加载分子体系".to_string());
    }
    let bins = n_bins.clamp(8, 300);
    let axis_i = (axis as usize).min(2);
    let (lo, hi, box_vol_a3) = if let Some(c) = &mol.cell {
        let len = match axis_i {
            0 => c.a,
            1 => c.b,
            _ => c.c,
        };
        (0.0, len.max(1.0), cell_volume_ang3(c).max(1.0))
    } else if let Some((mn, mx)) = mol.bounding_box() {
        let v = (mx[0] - mn[0]).max(1.0) * (mx[1] - mn[1]).max(1.0) * (mx[2] - mn[2]).max(1.0);
        (mn[axis_i], mx[axis_i].max(mn[axis_i] + 1.0), v)
    } else {
        return Err("无法确定坐标范围".to_string());
    };
    let span = (hi - lo).max(1e-3);
    let dz = span / bins as f64;
    let slice_vol_a3 = box_vol_a3 / bins as f64;
    // 1 amu / Å^3 = 1.660539 g/cm^3; 1 / Å^3 = 1000 / nm^3
    const AMU_PER_A3_TO_G_CM3: f64 = 1.6605390666;
    let coords_ang: Vec<f64> = (0..bins).map(|b| lo + (b as f64 + 0.5) * dz).collect();

    let mut groups_out = Vec::new();
    for (name, indices) in named_groups {
        let mut mass_b = vec![0.0f64; bins];
        let mut cnt_b = vec![0.0f64; bins];
        for &i in indices {
            if i >= n {
                continue;
            }
            let raw_c = mol.atoms.positions[i * 3 + axis_i];
            let frac = if mol.cell.is_some() {
                ((raw_c - lo) / span).rem_euclid(1.0)
            } else {
                ((raw_c - lo) / span).clamp(0.0, 0.999999)
            };
            let b = ((frac * bins as f64).floor() as usize).min(bins - 1);
            mass_b[b] += atomic_mass(mol.atoms.elements[i].0);
            cnt_b[b] += 1.0;
        }
        let mass_density_g_cm3 = mass_b
            .iter()
            .map(|&m| (m / slice_vol_a3) * AMU_PER_A3_TO_G_CM3)
            .collect();
        let number_density_nm3 = cnt_b
            .iter()
            .map(|&c| (c / slice_vol_a3) * 1000.0)
            .collect();
        groups_out.push(DensityProfileGroup {
            name: (*name).to_string(),
            mass_density_g_cm3,
            number_density_nm3,
        });
    }

    Ok(DensityProfileReport {
        axis: axis_i as u8,
        coords_ang,
        groups: groups_out,
    })
}

/// O(N) 3D spatial-hash Radial Distribution Function g(r) + running coordination number N(r).
pub fn compute_rdf_with_cn(
    mol: &Molecule,
    label: &str,
    group_a: &[usize],
    group_b: &[usize],
    r_max: f64,
    dr: f64,
    use_pbc: bool,
) -> Result<RdfCnReport, String> {
    if group_a.is_empty() || group_b.is_empty() {
        return Err(format!(
            "RDF 选区为空 (A={}, B={})",
            group_a.len(),
            group_b.len()
        ));
    }
    let t0 = std::time::Instant::now();
    let rmax = r_max.clamp(2.0, 40.0);
    let dr_val = dr.clamp(0.05, 2.0);
    let n_bins = ((rmax / dr_val).ceil() as usize).clamp(4, 1000);
    let cell = mol.cell.as_ref();
    let actually_pbc = use_pbc && cell.is_some();

    let volume = if let Some(c) = cell {
        cell_volume_ang3(c).max(1.0)
    } else if let Some((mn, mx)) = mol.bounding_box() {
        ((mx[0] - mn[0]).max(4.0) * (mx[1] - mn[1]).max(4.0) * (mx[2] - mn[2]).max(4.0)).max(64.0)
    } else {
        1000.0
    };

    // Subsample huge reference group_a only if > 60k atoms so UI completes in < 100 ms
    let stride_a = if group_a.len() > 60_000 {
        group_a.len().div_ceil(60_000)
    } else {
        1
    };
    let sample_a: Vec<usize> = group_a.iter().copied().step_by(stride_a).collect();

    let cell_size = rmax.max(2.0);
    let inv_cell = 1.0 / cell_size;
    let box_len = cell.map(|c| [c.a, c.b, c.c]);
    let wrap_coord = |v: f64, len: f64| -> f64 {
        if actually_pbc && len > 1e-3 {
            v.rem_euclid(len)
        } else {
            v
        }
    };
    let wrap_ix = |ix: i32, len: f64| -> i32 {
        if actually_pbc && len > 1e-3 {
            let nc = (len / cell_size).floor() as i32;
            if nc >= 3 {
                return ix.rem_euclid(nc);
            }
        }
        ix
    };

    // Index all group_b atoms in spatial hash grid
    let mut b_grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::with_capacity(group_b.len() / 2 + 1);
    for &ib in group_b {
        let p = atom_pos(mol, ib);
        let px = wrap_coord(p[0], box_len.map_or(0.0, |b| b[0]));
        let py = wrap_coord(p[1], box_len.map_or(0.0, |b| b[1]));
        let pz = wrap_coord(p[2], box_len.map_or(0.0, |b| b[2]));
        let key = (
            (px * inv_cell).floor() as i32,
            (py * inv_cell).floor() as i32,
            (pz * inv_cell).floor() as i32,
        );
        b_grid.entry(key).or_default().push(ib);
    }

    let rmax_sq = rmax * rmax;
    let mut counts = vec![0.0f64; n_bins];
    for &ia in &sample_a {
        let pa = atom_pos(mol, ia);
        let px = wrap_coord(pa[0], box_len.map_or(0.0, |b| b[0]));
        let py = wrap_coord(pa[1], box_len.map_or(0.0, |b| b[1]));
        let pz = wrap_coord(pa[2], box_len.map_or(0.0, |b| b[2]));
        let cx = (px * inv_cell).floor() as i32;
        let cy = (py * inv_cell).floor() as i32;
        let cz = (pz * inv_cell).floor() as i32;

        // If box is smaller than 3*cell_size under PBC, search whole grid safely
        let small_pbc_box = actually_pbc
            && box_len.is_some_and(|bl| bl[0] < 3.0 * cell_size || bl[1] < 3.0 * cell_size || bl[2] < 3.0 * cell_size);
        if small_pbc_box {
            for bucket in b_grid.values() {
                for &ib in bucket {
                    if ia == ib {
                        continue;
                    }
                    let d = min_image_delta(pa, atom_pos(mol, ib), cell, actually_pbc);
                    let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                    if d2 > 1e-6 && d2 < rmax_sq {
                        let bin = ((d2.sqrt() / dr_val).floor() as usize).min(n_bins - 1);
                        counts[bin] += 1.0;
                    }
                }
            }
        } else {
            for dx in -1..=1 {
                for dy in -1..=1 {
                    for dz in -1..=1 {
                        let kx = wrap_ix(cx + dx, box_len.map_or(0.0, |b| b[0]));
                        let ky = wrap_ix(cy + dy, box_len.map_or(0.0, |b| b[1]));
                        let kz = wrap_ix(cz + dz, box_len.map_or(0.0, |b| b[2]));
                        let Some(bucket) = b_grid.get(&(kx, ky, kz)) else {
                            continue;
                        };
                        for &ib in bucket {
                            if ia == ib {
                                continue;
                            }
                            let d = min_image_delta(pa, atom_pos(mol, ib), cell, actually_pbc);
                            let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                            if d2 > 1e-6 && d2 < rmax_sq {
                                let bin = ((d2.sqrt() / dr_val).floor() as usize).min(n_bins - 1);
                                counts[bin] += 1.0;
                            }
                        }
                    }
                }
            }
        }
    }

    let rho_b = (group_b.len() as f64) / volume;
    let norm_a = sample_a.len().max(1) as f64;
    let mut r_angstrom = Vec::with_capacity(n_bins);
    let mut g_r = Vec::with_capacity(n_bins);
    let mut cn_r = Vec::with_capacity(n_bins);
    let mut running_cn = 0.0f64;
    let mut peak_r = 0.0f64;
    let mut peak_g = 0.0f64;

    for (b, &cnt) in counts.iter().enumerate() {
        let r0 = b as f64 * dr_val;
        let r1 = r0 + dr_val;
        let r_mid = 0.5 * (r0 + r1);
        let shell_vol = (4.0 / 3.0) * std::f64::consts::PI * (r1.powi(3) - r0.powi(3));
        let ideal = norm_a * rho_b * shell_vol;
        let g = if ideal > 1e-12 { cnt / ideal } else { 0.0 };
        running_cn += cnt / norm_a;
        if g > peak_g {
            peak_g = g;
            peak_r = r_mid;
        }
        r_angstrom.push(r_mid);
        g_r.push(g);
        cn_r.push(running_cn);
    }

    Ok(RdfCnReport {
        label: label.to_string(),
        r_angstrom,
        g_r,
        cn_r,
        peak_r,
        peak_g,
        used_pbc: actually_pbc,
        elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
    })
}

