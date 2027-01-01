//! OPV/OSC conjugated-core PCA orientation, dimer scan, domain percolation & G16 3-SP export.

use super::*;
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::Molecule;
use nalgebra::{Matrix3, SymmetricEigen, Vector3};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OscRole {
    Donor,
    Acceptor,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DimerKind {
    DonorAcceptor,
    DonorDonor,
    AcceptorAcceptor,
    Other,
}

impl DimerKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::DonorAcceptor => "D-A",
            Self::DonorDonor => "D-D",
            Self::AcceptorAcceptor => "A-A",
            Self::Other => "Other",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MoleculeCoreInfo {
    pub mol_idx: usize,
    pub label: String,
    pub role: OscRole,
    pub com: [f64; 3],
    pub radius: f64,
    pub normal: [f64; 3],
    pub long_axis: [f64; 3],
    pub planarity_ratio: f64,
    pub tilt_deg: f64,
    pub atoms: Vec<usize>,
    pub heavy_unwrapped: Vec<[f64; 3]>,
}

#[derive(Debug, Clone)]
pub struct OscDimerEntry {
    pub mol_a_idx: usize,
    pub mol_b_idx: usize,
    pub label_a: String,
    pub label_b: String,
    pub kind: DimerKind,
    pub d_min_ang: f64,
    pub d_com_ang: f64,
    pub d_pi_plane_ang: f64,
    pub plane_angle_deg: f64,
    pub slip_ang: f64,
    pub contact_pairs: usize,
    pub total_atoms: usize,
    pub atoms_a: Vec<usize>,
    pub atoms_b: Vec<usize>,
    pub shift_b: [f64; 3],
}

#[derive(Debug, Clone)]
pub struct DomainPercolationReport {
    pub grid_dims: [usize; 3],
    pub voxel_size_ang: f64,
    pub donor_vol_frac: f64,
    pub acceptor_vol_frac: f64,
    pub donor_purity: f64,
    pub acceptor_purity: f64,
    pub donor_domain_nm: f64,
    pub acceptor_domain_nm: f64,
    pub donor_percolates_z: bool,
    pub acceptor_percolates_z: bool,
    pub largest_donor_cluster_atoms: Vec<usize>,
    pub largest_acceptor_cluster_atoms: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct OscMorphologyReport {
    pub donor_mol_count: usize,
    pub acceptor_mol_count: usize,
    /// Orientation angle bin centers in degrees (2.5, 7.5, ..., 87.5)
    pub angle_bin_centers_deg: Vec<f64>,
    pub donor_angle_hist: Vec<f64>,
    pub acceptor_angle_hist: Vec<f64>,
    pub donor_herman_s: f64,
    pub acceptor_herman_s: f64,
    pub donor_face_on_pct: f64,
    pub donor_edge_on_pct: f64,
    pub acceptor_face_on_pct: f64,
    pub acceptor_edge_on_pct: f64,
    /// 2D heatmap of (pi-pi distance 2.5..6.1 Å [12 bins] × plane angle 0..90° [9 bins])
    pub heatmap_nx: usize,
    pub heatmap_ny: usize,
    pub heatmap_counts: Vec<f32>,
    pub da_dimer_count: usize,
    pub dd_dimer_count: usize,
    pub aa_dimer_count: usize,
    pub dimers: Vec<OscDimerEntry>,
    pub domain: DomainPercolationReport,
    pub elapsed_ms: f64,
}

fn match_role(res_name: &str, donor_tokens: &[String], acceptor_tokens: &[String]) -> OscRole {
    let upper = res_name.trim().to_ascii_uppercase();
    if donor_tokens.iter().any(|t| upper == *t || upper.starts_with(t)) {
        OscRole::Donor
    } else if acceptor_tokens
        .iter()
        .any(|t| upper == *t || upper.starts_with(t))
    {
        OscRole::Acceptor
    } else {
        OscRole::Other
    }
}

fn compute_molecule_cores(
    mol: &Molecule,
    canon: &[CanonicalMolecule],
    donor_tokens: &[String],
    acceptor_tokens: &[String],
    use_pbc: bool,
) -> Vec<MoleculeCoreInfo> {
    let cell = mol.cell.as_ref();
    let mut cores = Vec::new();
    for cm in canon {
        let role = match_role(&cm.res_name, donor_tokens, acceptor_tokens);
        if role == OscRole::Other || cm.heavy_atoms.len() < 6 {
            continue;
        }
        let heavy_unwrapped = unwrap_molecule_atoms(mol, &cm.heavy_atoms, cell, use_pbc);
        let m = heavy_unwrapped.len() as f64;
        let mut com = [0.0f64; 3];
        for p in &heavy_unwrapped {
            com[0] += p[0];
            com[1] += p[1];
            com[2] += p[2];
        }
        com = [com[0] / m, com[1] / m, com[2] / m];

        let mut radius = 0.0f64;
        let mut cov = Matrix3::<f64>::zeros();
        for p in &heavy_unwrapped {
            let v = Vector3::new(p[0] - com[0], p[1] - com[1], p[2] - com[2]);
            radius = radius.max(v.norm());
            cov += v * v.transpose();
        }
        cov /= m;

        // 3x3 symmetric eigendecomposition -> eigenvalues in ascending order or arbitrary order
        let eig = SymmetricEigen::new(cov);
        let mut order = [0usize, 1, 2];
        order.sort_by(|&a, &b| {
            eig.eigenvalues[a]
                .partial_cmp(&eig.eigenvalues[b])
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let n_col = eig.eigenvectors.column(order[0]).normalize();
        let l_col = eig.eigenvectors.column(order[2]).normalize();
        let l_min = eig.eigenvalues[order[0]].max(0.0);
        let l_max = eig.eigenvalues[order[2]].max(1e-9);
        // Plane normal tilt relative to substrate normal (Z axis): 0° = Face-on, 90° = Edge-on
        let cos_tilt = n_col.z.abs().clamp(0.0, 1.0);
        let tilt_deg = cos_tilt.acos().to_degrees();

        cores.push(MoleculeCoreInfo {
            mol_idx: cm.mol_idx,
            label: format!("{} #{}", cm.res_name, cm.res_seq),
            role,
            com,
            radius,
            normal: [n_col.x, n_col.y, n_col.z],
            long_axis: [l_col.x, l_col.y, l_col.z],
            planarity_ratio: l_min / l_max,
            tilt_deg,
            atoms: cm.atoms.clone(),
            heavy_unwrapped,
        });
    }
    cores
}

fn compute_herman_and_hist(tilts: &[f64]) -> (f64, Vec<f64>, f64, f64) {
    let mut bins = vec![0.0f64; 18];
    if tilts.is_empty() {
        return (0.0, bins, 0.0, 0.0);
    }
    let mut s_sum = 0.0f64;
    let mut face_cnt = 0usize;
    let mut edge_cnt = 0usize;
    for &deg in tilts {
        let cos_t = deg.to_radians().cos();
        s_sum += 0.5 * (3.0 * cos_t * cos_t - 1.0);
        if deg <= 30.0 {
            face_cnt += 1;
        } else if deg >= 60.0 {
            edge_cnt += 1;
        }
        let b = ((deg / 5.0).floor() as usize).min(17);
        bins[b] += 1.0;
    }
    let n = tilts.len() as f64;
    for v in &mut bins {
        *v = (*v / n) * 100.0;
    }
    (
        s_sum / n,
        bins,
        (face_cnt as f64 / n) * 100.0,
        (edge_cnt as f64 / n) * 100.0,
    )
}

fn analyze_domains_and_percolation(
    mol: &Molecule,
    cores: &[MoleculeCoreInfo],
    requested_voxel: f64,
) -> DomainPercolationReport {
    let (mn, mx) = if let Some(c) = &mol.cell {
        ([0.0, 0.0, 0.0], [c.a.max(1.0), c.b.max(1.0), c.c.max(1.0)])
    } else if let Some((bmin, bmax)) = mol.bounding_box() {
        (bmin, bmax)
    } else {
        ([0.0; 3], [10.0; 3])
    };
    let span = [
        (mx[0] - mn[0]).max(1.0),
        (mx[1] - mn[1]).max(1.0),
        (mx[2] - mn[2]).max(1.0),
    ];
    let max_span = span[0].max(span[1]).max(span[2]);
    let voxel = requested_voxel.clamp(1.2, 12.0).max(max_span / 120.0);
    let nx = ((span[0] / voxel).ceil() as usize).clamp(4, 120);
    let ny = ((span[1] / voxel).ceil() as usize).clamp(4, 120);
    let nz = ((span[2] / voxel).ceil() as usize).clamp(4, 120);
    let total = nx * ny * nz;

    let mut d_counts = vec![0u16; total];
    let mut a_counts = vec![0u16; total];
    // Track molecule indices per voxel for fast cluster-atom collection
    let mut voxel_mols: HashMap<usize, Vec<usize>> = HashMap::new();

    for (ci, core) in cores.iter().enumerate() {
        for &atom_idx in &core.atoms {
            if mol.atoms.elements[atom_idx].0 == 1 {
                continue;
            }
            let p = atom_pos(mol, atom_idx);
            let fx = ((p[0] - mn[0]) / span[0]).rem_euclid(1.0);
            let fy = ((p[1] - mn[1]) / span[1]).rem_euclid(1.0);
            let fz = ((p[2] - mn[2]) / span[2]).rem_euclid(1.0);
            let ix = ((fx * nx as f64).floor() as usize).min(nx - 1);
            let iy = ((fy * ny as f64).floor() as usize).min(ny - 1);
            let iz = ((fz * nz as f64).floor() as usize).min(nz - 1);
            let vid = (ix * ny + iy) * nz + iz;
            match core.role {
                OscRole::Donor => d_counts[vid] = d_counts[vid].saturating_add(1),
                OscRole::Acceptor => a_counts[vid] = a_counts[vid].saturating_add(1),
                OscRole::Other => {}
            }
            voxel_mols.entry(vid).or_default().push(ci);
        }
    }

    let mut d_occ = vec![false; total];
    let mut a_occ = vec![false; total];
    let mut d_voxels = 0usize;
    let mut a_voxels = 0usize;
    let mut d_purity_sum = 0.0f64;
    let mut a_purity_sum = 0.0f64;

    for vid in 0..total {
        let dc = d_counts[vid] as f64;
        let ac = a_counts[vid] as f64;
        let sum = dc + ac;
        if sum <= 0.0 {
            continue;
        }
        if dc >= ac && dc > 0.0 {
            d_occ[vid] = true;
            d_voxels += 1;
            d_purity_sum += dc / sum;
        }
        if ac > dc && ac > 0.0 {
            a_occ[vid] = true;
            a_voxels += 1;
            a_purity_sum += ac / sum;
        }
    }

    let occ_total = (d_voxels + a_voxels).max(1) as f64;
    let chord_mean_nm = |occ: &[bool]| -> f64 {
        let mut chord_sum = 0.0f64;
        let mut chord_cnt = 0usize;
        // X, Y, Z chords
        for iy in 0..ny {
            for iz in 0..nz {
                let mut run = 0usize;
                for ix in 0..nx {
                    if occ[(ix * ny + iy) * nz + iz] {
                        run += 1;
                    } else if run > 0 {
                        chord_sum += run as f64 * voxel;
                        chord_cnt += 1;
                        run = 0;
                    }
                }
                if run > 0 {
                    chord_sum += run as f64 * voxel;
                    chord_cnt += 1;
                }
            }
        }
        for ix in 0..nx {
            for iz in 0..nz {
                let mut run = 0usize;
                for iy in 0..ny {
                    if occ[(ix * ny + iy) * nz + iz] {
                        run += 1;
                    } else if run > 0 {
                        chord_sum += run as f64 * voxel;
                        chord_cnt += 1;
                        run = 0;
                    }
                }
                if run > 0 {
                    chord_sum += run as f64 * voxel;
                    chord_cnt += 1;
                }
            }
        }
        for ix in 0..nx {
            for iy in 0..ny {
                let mut run = 0usize;
                for iz in 0..nz {
                    if occ[(ix * ny + iy) * nz + iz] {
                        run += 1;
                    } else if run > 0 {
                        chord_sum += run as f64 * voxel;
                        chord_cnt += 1;
                        run = 0;
                    }
                }
                if run > 0 {
                    chord_sum += run as f64 * voxel;
                    chord_cnt += 1;
                }
            }
        }
        if chord_cnt > 0 {
            (chord_sum / chord_cnt as f64) * 0.1
        } else {
            0.0
        }
    };

    let bfs_percolation = |occ: &[bool], target_role: OscRole| -> (bool, Vec<usize>) {
        let mut visited = vec![false; total];
        let mut best_comp: Vec<usize> = Vec::new();
        let mut any_perc_z = false;
        let mut q = VecDeque::new();

        for start in 0..total {
            if !occ[start] || visited[start] {
                continue;
            }
            visited[start] = true;
            q.push_back(start);
            let mut comp = Vec::new();
            let mut min_z = usize::MAX;
            let mut max_z = 0usize;
            while let Some(vid) = q.pop_front() {
                comp.push(vid);
                let iz = vid % nz;
                let rem = vid / nz;
                let iy = rem % ny;
                let ix = rem / ny;
                min_z = min_z.min(iz);
                max_z = max_z.max(iz);

                let neigh = [
                    if ix + 1 < nx { Some(((ix + 1) * ny + iy) * nz + iz) } else { None },
                    if ix > 0 { Some(((ix - 1) * ny + iy) * nz + iz) } else { None },
                    if iy + 1 < ny { Some((ix * ny + (iy + 1)) * nz + iz) } else { None },
                    if iy > 0 { Some((ix * ny + (iy - 1)) * nz + iz) } else { None },
                    if iz + 1 < nz { Some((ix * ny + iy) * nz + (iz + 1)) } else { None },
                    if iz > 0 { Some((ix * ny + iy) * nz + (iz - 1)) } else { None },
                ];
                for n_opt in neigh.into_iter().flatten() {
                    if occ[n_opt] && !visited[n_opt] {
                        visited[n_opt] = true;
                        q.push_back(n_opt);
                    }
                }
            }
            if min_z == 0 && max_z == nz - 1 {
                any_perc_z = true;
            }
            if comp.len() > best_comp.len() {
                best_comp = comp;
            }
        }

        let mut mol_set = std::collections::BTreeSet::new();
        for vid in best_comp {
            if let Some(mids) = voxel_mols.get(&vid) {
                for &ci in mids {
                    if cores[ci].role == target_role {
                        mol_set.insert(ci);
                    }
                }
            }
        }
        let mut atoms = Vec::new();
        for ci in mol_set {
            atoms.extend_from_slice(&cores[ci].atoms);
        }
        (any_perc_z, atoms)
    };

    let (donor_percolates_z, largest_donor_cluster_atoms) = bfs_percolation(&d_occ, OscRole::Donor);
    let (acceptor_percolates_z, largest_acceptor_cluster_atoms) =
        bfs_percolation(&a_occ, OscRole::Acceptor);

    DomainPercolationReport {
        grid_dims: [nx, ny, nz],
        voxel_size_ang: voxel,
        donor_vol_frac: d_voxels as f64 / occ_total,
        acceptor_vol_frac: a_voxels as f64 / occ_total,
        donor_purity: if d_voxels > 0 { d_purity_sum / d_voxels as f64 } else { 0.0 },
        acceptor_purity: if a_voxels > 0 { a_purity_sum / a_voxels as f64 } else { 0.0 },
        donor_domain_nm: chord_mean_nm(&d_occ),
        acceptor_domain_nm: chord_mean_nm(&a_occ),
        donor_percolates_z,
        acceptor_percolates_z,
        largest_donor_cluster_atoms,
        largest_acceptor_cluster_atoms,
    }
}

/// Run full Phase A OPV/OSC Morphology + Spatial-Hash Dimer + Percolation computation.
pub fn compute_osc_morphology(
    mol: &Molecule,
    donor_expr: &str,
    acceptor_expr: &str,
    pi_cutoff_ang: f64,
    voxel_size_ang: f64,
    use_pbc: bool,
    max_dimers: usize,
) -> Result<OscMorphologyReport, String> {
    if mol.atoms.is_empty() {
        return Err("当前未加载分子体系".to_string());
    }
    let t0 = std::time::Instant::now();
    let parse_tokens = |s: &str| -> Vec<String> {
        s.split(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .filter(|x| !x.is_empty())
            .map(|x| x.to_ascii_uppercase())
            .collect()
    };
    let donor_tokens = parse_tokens(donor_expr);
    let acceptor_tokens = parse_tokens(acceptor_expr);
    if donor_tokens.is_empty() && acceptor_tokens.is_empty() {
        return Err("请至少填写给体或受体的残基名关键字（如 DON, ACC）".to_string());
    }

    let canon = group_canonical_molecules(mol);
    let cores = compute_molecule_cores(mol, &canon, &donor_tokens, &acceptor_tokens, use_pbc);
    if cores.is_empty() {
        return Err(format!(
            "未匹配到符合条件（重原子数 >= 6）的给体 `{donor_expr}` 或受体 `{acceptor_expr}` 分子"
        ));
    }

    let mut d_tilts = Vec::new();
    let mut a_tilts = Vec::new();
    for c in &cores {
        match c.role {
            OscRole::Donor => d_tilts.push(c.tilt_deg),
            OscRole::Acceptor => a_tilts.push(c.tilt_deg),
            OscRole::Other => {}
        }
    }
    let (donor_herman_s, donor_angle_hist, donor_face_on_pct, donor_edge_on_pct) =
        compute_herman_and_hist(&d_tilts);
    let (acceptor_herman_s, acceptor_angle_hist, acceptor_face_on_pct, acceptor_edge_on_pct) =
        compute_herman_and_hist(&a_tilts);
    let angle_bin_centers_deg: Vec<f64> = (0..18).map(|i| i as f64 * 5.0 + 2.5).collect();

    // Spatial hash over molecule COMs for O(N) pair candidate discovery
    let max_rad = cores.iter().map(|c| c.radius).fold(0.0f64, f64::max);
    let cell_size = (2.0 * max_rad + pi_cutoff_ang + 1.0).clamp(8.0, 120.0);
    let inv_cell = 1.0 / cell_size;
    let box_len = mol.cell.as_ref().map(|c| [c.a, c.b, c.c]);

    let wrap_cell_idx = |ix: i32, span_len: f64| -> i32 {
        if use_pbc && span_len > 1e-3 {
            let n_cells = (span_len / cell_size).floor() as i32;
            if n_cells >= 3 {
                return ix.rem_euclid(n_cells);
            }
        }
        ix
    };

    let mut mol_grid: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
    for (ci, c) in cores.iter().enumerate() {
        let px = if use_pbc && let Some(bl) = box_len && bl[0] > 1e-3 {
            c.com[0].rem_euclid(bl[0])
        } else {
            c.com[0]
        };
        let py = if use_pbc && let Some(bl) = box_len && bl[1] > 1e-3 {
            c.com[1].rem_euclid(bl[1])
        } else {
            c.com[1]
        };
        let pz = if use_pbc && let Some(bl) = box_len && bl[2] > 1e-3 {
            c.com[2].rem_euclid(bl[2])
        } else {
            c.com[2]
        };
        let key = (
            (px * inv_cell).floor() as i32,
            (py * inv_cell).floor() as i32,
            (pz * inv_cell).floor() as i32,
        );
        mol_grid.entry(key).or_default().push(ci);
    }

    let cutoff_sq = pi_cutoff_ang * pi_cutoff_ang;
    let h_nx = 12usize; // d_min: 2.5..6.1 Å (0.3 Å step)
    let h_ny = 9usize; // plane_angle: 0..90° (10° step)
    let mut heatmap_counts = vec![0.0f32; h_nx * h_ny];
    let mut da_dimer_count = 0usize;
    let mut dd_dimer_count = 0usize;
    let mut aa_dimer_count = 0usize;
    let mut dimers: Vec<OscDimerEntry> = Vec::new();
    let pbc_cell = mol.cell.as_ref();

    let mut seen_pairs = std::collections::HashSet::new();
    for (ia, ca) in cores.iter().enumerate() {
        let px = if use_pbc && let Some(bl) = box_len && bl[0] > 1e-3 {
            ca.com[0].rem_euclid(bl[0])
        } else {
            ca.com[0]
        };
        let py = if use_pbc && let Some(bl) = box_len && bl[1] > 1e-3 {
            ca.com[1].rem_euclid(bl[1])
        } else {
            ca.com[1]
        };
        let pz = if use_pbc && let Some(bl) = box_len && bl[2] > 1e-3 {
            ca.com[2].rem_euclid(bl[2])
        } else {
            ca.com[2]
        };
        let cx = (px * inv_cell).floor() as i32;
        let cy = (py * inv_cell).floor() as i32;
        let cz = (pz * inv_cell).floor() as i32;

        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let kx = wrap_cell_idx(cx + dx, box_len.map_or(0.0, |b| b[0]));
                    let ky = wrap_cell_idx(cy + dy, box_len.map_or(0.0, |b| b[1]));
                    let kz = wrap_cell_idx(cz + dz, box_len.map_or(0.0, |b| b[2]));
                    let Some(bucket) = mol_grid.get(&(kx, ky, kz)) else {
                        continue;
                    };
                    for &ib in bucket {
                        if ib <= ia || !seen_pairs.insert((ia, ib)) {
                            continue;
                        }
                        let cb = &cores[ib];
                        let d_com_vec = min_image_delta(ca.com, cb.com, pbc_cell, use_pbc);
                        let d_com_ang = (d_com_vec[0] * d_com_vec[0]
                            + d_com_vec[1] * d_com_vec[1]
                            + d_com_vec[2] * d_com_vec[2])
                            .sqrt();
                        if d_com_ang > ca.radius + cb.radius + pi_cutoff_ang + 0.5 {
                            continue;
                        }
                        let shift_b = [
                            ca.com[0] + d_com_vec[0] - cb.com[0],
                            ca.com[1] + d_com_vec[1] - cb.com[1],
                            ca.com[2] + d_com_vec[2] - cb.com[2],
                        ];
                        let mut min_sq = f64::INFINITY;
                        let mut contacts = 0usize;
                        for pa in &ca.heavy_unwrapped {
                            for pb in &cb.heavy_unwrapped {
                                let ddx = pa[0] - (pb[0] + shift_b[0]);
                                let ddy = pa[1] - (pb[1] + shift_b[1]);
                                let ddz = pa[2] - (pb[2] + shift_b[2]);
                                let d2 = ddx * ddx + ddy * ddy + ddz * ddz;
                                if d2 < min_sq {
                                    min_sq = d2;
                                }
                                if d2 <= cutoff_sq {
                                    contacts += 1;
                                }
                            }
                        }
                        if contacts == 0 || min_sq > cutoff_sq {
                            continue;
                        }
                        let d_min_ang = min_sq.sqrt();
                        let dot_n = (ca.normal[0] * cb.normal[0]
                            + ca.normal[1] * cb.normal[1]
                            + ca.normal[2] * cb.normal[2])
                            .abs()
                            .clamp(0.0, 1.0);
                        let plane_angle_deg = dot_n.acos().to_degrees();
                        let d_pi_plane_ang = (d_com_vec[0] * ca.normal[0]
                            + d_com_vec[1] * ca.normal[1]
                            + d_com_vec[2] * ca.normal[2])
                            .abs();
                        let slip_ang = (d_com_ang * d_com_ang - d_pi_plane_ang * d_pi_plane_ang)
                            .max(0.0)
                            .sqrt();

                        let kind = match (ca.role, cb.role) {
                            (OscRole::Donor, OscRole::Acceptor)
                            | (OscRole::Acceptor, OscRole::Donor) => {
                                da_dimer_count += 1;
                                DimerKind::DonorAcceptor
                            }
                            (OscRole::Donor, OscRole::Donor) => {
                                dd_dimer_count += 1;
                                DimerKind::DonorDonor
                            }
                            (OscRole::Acceptor, OscRole::Acceptor) => {
                                aa_dimer_count += 1;
                                DimerKind::AcceptorAcceptor
                            }
                            _ => DimerKind::Other,
                        };

                        let bx = (((d_min_ang - 2.5) / 0.3).floor() as isize).clamp(0, (h_nx - 1) as isize) as usize;
                        let by = ((plane_angle_deg / 10.0).floor() as isize).clamp(0, (h_ny - 1) as isize) as usize;
                        heatmap_counts[by * h_nx + bx] += 1.0;

                        dimers.push(OscDimerEntry {
                            mol_a_idx: ca.mol_idx,
                            mol_b_idx: cb.mol_idx,
                            label_a: ca.label.clone(),
                            label_b: cb.label.clone(),
                            kind,
                            d_min_ang,
                            d_com_ang,
                            d_pi_plane_ang,
                            plane_angle_deg,
                            slip_ang,
                            contact_pairs: contacts,
                            total_atoms: ca.atoms.len() + cb.atoms.len(),
                            atoms_a: ca.atoms.clone(),
                            atoms_b: cb.atoms.clone(),
                            shift_b,
                        });
                    }
                }
            }
        }
    }

    dimers.sort_by(|a, b| a.d_min_ang.total_cmp(&b.d_min_ang));
    dimers.truncate(max_dimers.max(1));

    let domain = analyze_domains_and_percolation(mol, &cores, voxel_size_ang);
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

    Ok(OscMorphologyReport {
        donor_mol_count: d_tilts.len(),
        acceptor_mol_count: a_tilts.len(),
        angle_bin_centers_deg,
        donor_angle_hist,
        acceptor_angle_hist,
        donor_herman_s,
        acceptor_herman_s,
        donor_face_on_pct,
        donor_edge_on_pct,
        acceptor_face_on_pct,
        acceptor_edge_on_pct,
        heatmap_nx: h_nx,
        heatmap_ny: h_ny,
        heatmap_counts,
        da_dimer_count,
        dd_dimer_count,
        aa_dimer_count,
        dimers,
        domain,
        elapsed_ms,
    })
}

/// Export batch Gaussian 16 3-single-point electronic coupling (V_DA) jobs + generic Slurm script.
pub fn write_g16_coupling_bundle(
    mol: &Molecule,
    dimers: &[&OscDimerEntry],
    out_dir: &Path,
    route_card: &str,
    charge: i32,
    mult: i32,
    use_pbc: bool,
) -> Result<usize, String> {
    if dimers.is_empty() {
        return Err("没有可导出的 Dimer 列表".to_string());
    }
    std::fs::create_dir_all(out_dir)
        .map_err(|e| format!("创建目录 {} 失败: {e}", out_dir.display()))?;
    let cell = mol.cell.as_ref();
    let route = if route_card.trim().is_empty() {
        "#p wB97XD/6-31G(d,p) pop=full iop(3/33=1,3/36=-1)"
    } else {
        route_card.trim()
    };

    let format_gjf = |chk: &str, title: &str, atoms_pos: &[(u8, [f64; 3])]| -> String {
        let mut s = format!("%nprocshared=16\n%mem=32GB\n%chk={chk}\n{route}\n\n{title}\n\n{charge} {mult}\n");
        for (z, p) in atoms_pos {
            let sym = ELEMENTS.get(*z as usize).map(|e| e.symbol).unwrap_or("X");
            s.push_str(&format!(" {:<4} {:12.6} {:12.6} {:12.6}\n", sym, p[0], p[1], p[2]));
        }
        s.push('\n');
        s
    };

    let mut written = 0usize;
    for (idx, d) in dimers.iter().enumerate() {
        let tag = format!("pair_{:03}_{}", idx + 1, d.kind.label());
        let pos_a = unwrap_molecule_atoms(mol, &d.atoms_a, cell, use_pbc);
        let pos_b_raw = unwrap_molecule_atoms(mol, &d.atoms_b, cell, use_pbc);
        let pos_b: Vec<[f64; 3]> = pos_b_raw
            .into_iter()
            .map(|p| [p[0] + d.shift_b[0], p[1] + d.shift_b[1], p[2] + d.shift_b[2]])
            .collect();

        // Center by dimer COM
        let total = (pos_a.len() + pos_b.len()).max(1) as f64;
        let mut com = [0.0f64; 3];
        for p in pos_a.iter().chain(pos_b.iter()) {
            com[0] += p[0];
            com[1] += p[1];
            com[2] += p[2];
        }
        com = [com[0] / total, com[1] / total, com[2] / total];

        let list_a: Vec<(u8, [f64; 3])> = d
            .atoms_a
            .iter()
            .zip(pos_a.iter())
            .map(|(&ai, p)| (mol.atoms.elements[ai].0, [p[0] - com[0], p[1] - com[1], p[2] - com[2]]))
            .collect();
        let list_b: Vec<(u8, [f64; 3])> = d
            .atoms_b
            .iter()
            .zip(pos_b.iter())
            .map(|(&bi, p)| (mol.atoms.elements[bi].0, [p[0] - com[0], p[1] - com[1], p[2] - com[2]]))
            .collect();
        let mut list_both = list_a.clone();
        list_both.extend(list_b.iter().copied());

        let pair_dir = out_dir.join(&tag);
        std::fs::create_dir_all(&pair_dir)
            .map_err(|e| format!("创建子目录 {} 失败: {e}", pair_dir.display()))?;

        let title = format!(
            "{} <-> {} ({}) d_min={:.3}A d_pi={:.3}A ang={:.1}deg",
            d.label_a, d.label_b, d.kind.label(), d.d_min_ang, d.d_pi_plane_ang, d.plane_angle_deg
        );
        std::fs::write(
            pair_dir.join("dimer.gjf"),
            format_gjf("dimer.chk", &title, &list_both),
        )
        .map_err(|e| format!("写入 dimer.gjf 失败: {e}"))?;
        std::fs::write(
            pair_dir.join("mon1.gjf"),
            format_gjf("mon1.chk", &format!("Monomer 1: {}", d.label_a), &list_a),
        )
        .map_err(|e| format!("写入 mon1.gjf 失败: {e}"))?;
        std::fs::write(
            pair_dir.join("mon2.gjf"),
            format_gjf("mon2.chk", &format!("Monomer 2: {}", d.label_b), &list_b),
        )
        .map_err(|e| format!("写入 mon2.gjf 失败: {e}"))?;
        written += 1;
    }

    // Generic cluster-agnostic Slurm submission helper (no hardcoded machine paths)
    let slurm = "#!/bin/bash\n#SBATCH --job-name=molnova_coupling\n#SBATCH --nodes=1\n#SBATCH --ntasks=16\n#SBATCH --mem=36G\n#SBATCH --time=24:00:00\n\nfor d in pair_*; do\n  echo \"=== Running $d ===\"\n  (cd \"$d\" && g16 < mon1.gjf > mon1.log && g16 < mon2.gjf > mon2.log && g16 < dimer.gjf > dimer.log)\ndone\n";
    let _ = std::fs::write(out_dir.join("run_coupling.slurm"), slurm);

    Ok(written)
}

// ============================================================================
// Phase B: MD Dynamics (Rg, MSD+D, Geometry Time Series), Density, Spatial RDF,
//          H-Bond / Halogen-Bond / Chalcogen-Lock Detection
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::ElementIndex;
    use molnova_core::molecule::UnitCell;

    fn add_ring(mol: &mut Molecule, chain: i8, res_seq: i32, res_name: &str, center: [f64; 3]) {
        let ri = mol.residues.intern(chain, res_seq, ' ', res_name);
        let ni = mol.atom_names.intern("C");
        for k in 0..6 {
            let angle = k as f64 * std::f64::consts::PI / 3.0;
            mol.atoms.positions.extend_from_slice(&[
                center[0] + 1.4 * angle.cos(),
                center[1] + 1.4 * angle.sin(),
                center[2],
            ]);
            mol.atoms.elements.push(ElementIndex(6));
            mol.atoms.name_indices.push(ni);
            mol.atoms.residue_indices.push(ri);
            mol.atoms.chain_indices.push(chain);
        }
    }

    #[test]
    fn role_and_dimer_labels_are_case_insensitive_and_complete() {
        let donors = vec!["DON".to_string()];
        let acceptors = vec!["ACC".to_string()];
        assert_eq!(match_role(" don_chain ", &donors, &acceptors), OscRole::Donor);
        assert_eq!(match_role("ACC_tail", &donors, &acceptors), OscRole::Acceptor);
        assert_eq!(match_role("unknown", &donors, &acceptors), OscRole::Other);
        assert_eq!(match_role("DON", &donors, &["DON".to_string()]), OscRole::Donor);
        assert_eq!(DimerKind::DonorAcceptor.label(), "D-A");
        assert_eq!(DimerKind::DonorDonor.label(), "D-D");
        assert_eq!(DimerKind::AcceptorAcceptor.label(), "A-A");
        assert_eq!(DimerKind::Other.label(), "Other");
    }

    #[test]
    fn herman_histogram_handles_empty_and_classification_boundaries() {
        let (s, bins, face, edge) = compute_herman_and_hist(&[]);
        assert_eq!(s, 0.0);
        assert_eq!(bins.len(), 18);
        assert!(bins.iter().all(|v| *v == 0.0));
        assert_eq!(face, 0.0);
        assert_eq!(edge, 0.0);

        let (s, bins, face, edge) = compute_herman_and_hist(&[0.0, 30.0, 60.0, 90.0]);
        assert!((s - 0.25).abs() < 1e-12);
        assert!((bins.iter().sum::<f64>() - 100.0).abs() < 1e-12);
        assert_eq!(bins[0], 25.0);
        assert_eq!(bins[6], 25.0);
        assert_eq!(bins[12], 25.0);
        assert_eq!(bins[17], 25.0);
        assert_eq!(face, 50.0);
        assert_eq!(edge, 50.0);
    }

    #[test]
    fn molecule_core_extraction_filters_small_and_other_components() {
        let mut mol = Molecule::new();
        add_ring(&mut mol, 0, 1, "DON", [1.0, 2.0, 3.0]);
        let small_start = mol.atoms.len();
        let ri = mol.residues.intern(0, 2, ' ', "DON");
        let ni = mol.atom_names.intern("C");
        for k in 0..5 {
            mol.atoms.positions.extend_from_slice(&[10.0 + k as f64, 0.0, 0.0]);
            mol.atoms.elements.push(ElementIndex(6));
            mol.atoms.name_indices.push(ni);
            mol.atoms.residue_indices.push(ri);
            mol.atoms.chain_indices.push(0);
        }
        let canon = vec![
            CanonicalMolecule {
                mol_idx: 7,
                res_name: "DON".to_string(),
                res_seq: 1,
                chain_idx: 0,
                atoms: (0..6).collect(),
                heavy_atoms: (0..6).collect(),
            },
            CanonicalMolecule {
                mol_idx: 8,
                res_name: "DON".to_string(),
                res_seq: 2,
                chain_idx: 0,
                atoms: (small_start..small_start + 5).collect(),
                heavy_atoms: (small_start..small_start + 5).collect(),
            },
        ];
        let cores = compute_molecule_cores(
            &mol,
            &canon,
            &["DON".to_string()],
            &[],
            false,
        );
        assert_eq!(cores.len(), 1);
        assert_eq!(cores[0].mol_idx, 7);
        assert_eq!(cores[0].label, "DON #1");
        assert!((cores[0].com[0] - 1.0).abs() < 1e-12);
        assert!((cores[0].com[1] - 2.0).abs() < 1e-12);
        assert!((cores[0].com[2] - 3.0).abs() < 1e-12);
        assert!((cores[0].radius - 1.4).abs() < 1e-12);
        assert!(cores[0].planarity_ratio.abs() < 1e-8);
        assert!(cores[0].tilt_deg.abs() < 1e-8);
    }

    #[test]
    fn domain_analysis_clamps_voxel_and_preserves_fraction_invariants() {
        let empty = Molecule::new();
        let report = analyze_domains_and_percolation(&empty, &[], 0.0);
        assert_eq!(report.grid_dims, [9, 9, 9]);
        assert_eq!(report.voxel_size_ang, 1.2);
        assert_eq!(report.donor_vol_frac, 0.0);
        assert_eq!(report.acceptor_vol_frac, 0.0);
        assert!(report.largest_donor_cluster_atoms.is_empty());
        assert!(report.largest_acceptor_cluster_atoms.is_empty());

        let mut mol = Molecule::new();
        mol.cell = UnitCell::from_gro_box_nm(&[2.0, 2.0, 2.0]);
        add_ring(&mut mol, 0, 1, "DON", [2.0, 2.0, 2.0]);
        add_ring(&mut mol, 0, 2, "ACC", [18.0, 18.0, 18.0]);
        let cores = vec![
            MoleculeCoreInfo {
                mol_idx: 0,
                label: "DON #1".to_string(),
                role: OscRole::Donor,
                com: [2.0, 2.0, 2.0],
                radius: 1.4,
                normal: [0.0, 0.0, 1.0],
                long_axis: [1.0, 0.0, 0.0],
                planarity_ratio: 0.0,
                tilt_deg: 0.0,
                atoms: (0..6).collect(),
                heavy_unwrapped: Vec::new(),
            },
            MoleculeCoreInfo {
                mol_idx: 1,
                label: "ACC #2".to_string(),
                role: OscRole::Acceptor,
                com: [18.0, 18.0, 18.0],
                radius: 1.4,
                normal: [0.0, 0.0, 1.0],
                long_axis: [1.0, 0.0, 0.0],
                planarity_ratio: 0.0,
                tilt_deg: 0.0,
                atoms: (6..12).collect(),
                heavy_unwrapped: Vec::new(),
            },
        ];
        let report = analyze_domains_and_percolation(&mol, &cores, 0.0);
        assert!((1.2..=12.0).contains(&report.voxel_size_ang));
        assert!(report.donor_vol_frac > 0.0 && report.acceptor_vol_frac > 0.0);
        assert!(report.donor_vol_frac + report.acceptor_vol_frac <= 1.0);
        assert_eq!(report.donor_purity, 1.0);
        assert_eq!(report.acceptor_purity, 1.0);
        assert!(report.donor_domain_nm > 0.0 && report.acceptor_domain_nm > 0.0);
    }

    #[test]
    fn morphology_guards_reject_empty_invalid_and_unmatched_inputs() {
        let empty = Molecule::new();
        assert!(compute_osc_morphology(&empty, "DON", "ACC", 4.5, 4.0, false, 1).is_err());

        let mut mol = Molecule::new();
        add_ring(&mut mol, 0, 1, "OTHER", [0.0, 0.0, 0.0]);
        let err = compute_osc_morphology(&mol, " ; , ", "\t", 4.5, 4.0, false, 1)
            .expect_err("empty token lists must be rejected");
        assert!(err.contains("至少填写"));
        let err = compute_osc_morphology(&mol, "DON", "ACC", 4.5, 4.0, false, 1)
            .expect_err("unmatched roles must be rejected");
        assert!(err.contains("未匹配到"));
    }

    #[test]
    fn morphology_end_to_end_reports_dimer_and_finite_normalized_outputs() {
        let mut mol = Molecule::new();
        add_ring(&mut mol, 0, 1, "DON", [5.0, 5.0, 5.0]);
        add_ring(&mut mol, 0, 2, "ACC", [5.0, 5.0, 8.0]);
        let report = compute_osc_morphology(&mol, "don", "acc", 4.5, 0.0, false, 0)
            .expect("two nearby six-heavy-atom components should analyze");
        assert_eq!(report.donor_mol_count, 1);
        assert_eq!(report.acceptor_mol_count, 1);
        assert_eq!(report.angle_bin_centers_deg.len(), 18);
        assert_eq!(report.donor_angle_hist.len(), 18);
        assert_eq!(report.acceptor_angle_hist.len(), 18);
        assert!((report.donor_angle_hist.iter().sum::<f64>() - 100.0).abs() < 1e-12);
        assert!((report.acceptor_angle_hist.iter().sum::<f64>() - 100.0).abs() < 1e-12);
        assert_eq!(report.da_dimer_count, 1);
        assert_eq!(report.dd_dimer_count, 0);
        assert_eq!(report.aa_dimer_count, 0);
        assert_eq!(report.dimers.len(), 1);
        assert_eq!(report.heatmap_counts.iter().sum::<f32>(), 1.0);
        let dimer = &report.dimers[0];
        assert_eq!(dimer.kind, DimerKind::DonorAcceptor);
        assert!(dimer.d_min_ang <= 4.5);
        assert!(dimer.contact_pairs > 0);
        assert!(dimer.slip_ang.is_finite());
        assert!(report.domain.voxel_size_ang.is_finite());
        assert!(report.elapsed_ms.is_finite());
    }
}

