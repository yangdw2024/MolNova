//! Advanced Scientific Analysis Engine (Phases A / B / C)
//!
//! Covers:
//! - Phase A: OPV/OSC Morphology (conjugated core PCA normals, Face-on/Edge-on & Herman S,
//!   O(N) spatial-hash D-A/D-D/A-A Dimer scanner with slip & pi-pi distance, 3D voxel domain
//!   purity/chord-length & Z-percolation, Gaussian 16 3-SP electronic coupling bundle export)
//! - Phase B: MD Trajectory & Interface Engine (mass-weighted Rg(t), PBC-unwrapped MSD(t) +
//!   Einstein diffusion D, PBC geometry time series d(t)/angle(t)/dihedral(t), 1D density profile,
//!   O(N) spatial-hash multi-group RDF g(r) + N(r), H-bond / Halogen-bond / Chalcogen-lock detector)
//! - Phase C: Quantum Volumetric Analysis (Multiwfn-style ESP extrema search + 7 surface descriptors,
//!   RDG vs sign(lambda2)rho 2D scatter sampling, 2D slice plane extraction)

use crate::trajectory::TrajectoryCache;
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::volume::VolumeGrid;
use nalgebra::{Matrix3, SymmetricEigen, Vector3};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::Path;

/// Atomic mass table (amu) for Z = 0..=118 (common elements accurate, fallback ~2*Z)
fn atomic_mass(z: u8) -> f64 {
    match z {
        0 => 12.0,
        1 => 1.00794,
        2 => 4.0026,
        3 => 6.941,
        4 => 9.01218,
        5 => 10.811,
        6 => 12.0107,
        7 => 14.0067,
        8 => 15.9994,
        9 => 18.9984,
        11 => 22.9898,
        12 => 24.305,
        13 => 26.9815,
        14 => 28.0855,
        15 => 30.9738,
        16 => 32.065,
        17 => 35.453,
        19 => 39.0983,
        20 => 40.078,
        22 => 47.867,
        26 => 55.845,
        27 => 58.933,
        28 => 58.693,
        29 => 63.546,
        30 => 65.38,
        34 => 78.96,
        35 => 79.904,
        53 => 126.904,
        78 => 195.084,
        79 => 196.967,
        82 => 207.2,
        _ => (z as f64) * 2.1,
    }
}

/// Covalent-bond / H-bond / Halogen-bond VdW radius helper (Å)
#[inline]
fn vdw_radius_ang(z: u8) -> f64 {
    ELEMENTS
        .get(z as usize)
        .map(|e| e.vdw_radius as f64)
        .unwrap_or(1.7)
}

#[inline]
fn atom_pos(mol: &Molecule, idx: usize) -> [f64; 3] {
    [
        mol.atoms.positions[idx * 3],
        mol.atoms.positions[idx * 3 + 1],
        mol.atoms.positions[idx * 3 + 2],
    ]
}

/// Exact PBC minimum-image displacement `b - a` supporting both orthogonal and triclinic boxes.
#[inline]
pub fn min_image_delta(
    a: [f64; 3],
    b: [f64; 3],
    cell: Option<&UnitCell>,
    use_pbc: bool,
) -> [f64; 3] {
    let mut dx = b[0] - a[0];
    let mut dy = b[1] - a[1];
    let mut dz = b[2] - a[2];
    if !use_pbc {
        return [dx, dy, dz];
    }
    let Some(c) = cell else {
        return [dx, dy, dz];
    };
    let m = c.matrix_angstrom;
    let is_ortho = m[0][1].abs() < 1e-6
        && m[0][2].abs() < 1e-6
        && m[1][0].abs() < 1e-6
        && m[1][2].abs() < 1e-6
        && m[2][0].abs() < 1e-6
        && m[2][1].abs() < 1e-6;
    if is_ortho {
        if m[0][0] > 1e-5 {
            dx -= (dx / m[0][0]).round() * m[0][0];
        }
        if m[1][1] > 1e-5 {
            dy -= (dy / m[1][1]).round() * m[1][1];
        }
        if m[2][2] > 1e-5 {
            dz -= (dz / m[2][2]).round() * m[2][2];
        }
        return [dx, dy, dz];
    }
    let mat = Matrix3::new(
        m[0][0], m[1][0], m[2][0], m[0][1], m[1][1], m[2][1], m[0][2], m[1][2], m[2][2],
    );
    if let Some(inv) = mat.try_inverse() {
        let frac = inv * Vector3::new(dx, dy, dz);
        let wrapped = Vector3::new(
            frac.x - frac.x.round(),
            frac.y - frac.y.round(),
            frac.z - frac.z.round(),
        );
        let cart = mat * wrapped;
        return [cart.x, cart.y, cart.z];
    }
    [dx, dy, dz]
}

#[inline]
fn cell_volume_ang3(cell: &UnitCell) -> f64 {
    let m = cell.matrix_angstrom;
    let mat = Matrix3::new(
        m[0][0], m[1][0], m[2][0], m[0][1], m[1][1], m[2][1], m[0][2], m[1][2], m[2][2],
    );
    mat.determinant().abs()
}

/// Unwrap all atoms in one molecule around atom[0] using PBC minimum-image.
pub fn unwrap_molecule_atoms(
    mol: &Molecule,
    atoms: &[usize],
    cell: Option<&UnitCell>,
    use_pbc: bool,
) -> Vec<[f64; 3]> {
    if atoms.is_empty() {
        return Vec::new();
    }
    let anchor = atom_pos(mol, atoms[0]);
    atoms
        .iter()
        .map(|&idx| {
            let p = atom_pos(mol, idx);
            let d = min_image_delta(anchor, p, cell, use_pbc);
            [anchor[0] + d[0], anchor[1] + d[1], anchor[2] + d[2]]
        })
        .collect()
}

// ============================================================================
// Canonical Molecule Grouping (Merges Packmol split tail residues like DON+DO)
// ============================================================================

#[derive(Debug, Clone)]
pub struct CanonicalMolecule {
    pub mol_idx: usize,
    pub res_name: String,
    pub res_seq: i32,
    pub chain_idx: i8,
    pub atoms: Vec<usize>,
    pub heavy_atoms: Vec<usize>,
}

/// Group atoms into whole molecules in O(N), keeping consecutive atoms with matching
/// `(chain_idx, res_seq)` merged (automatically unifying Packmol split residues such as
/// `DON`+`DO` and `ACC`+`AC`) while remaining immune to >9999 `res_seq` wraparound collisions.
pub fn group_canonical_molecules(mol: &Molecule) -> Vec<CanonicalMolecule> {
    let n = mol.atoms.len();
    if n == 0 {
        return Vec::new();
    }

    let mut result: Vec<CanonicalMolecule> = Vec::new();
    let mut current_atoms: Vec<usize> = Vec::new();
    let mut name_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut prev_key: Option<(i8, i32)> = None;
    let mut prev_ri: i32 = i32::MIN;

    let flush = |atoms: &mut Vec<usize>,
                 counts: &mut BTreeMap<String, usize>,
                 key: (i8, i32),
                 out: &mut Vec<CanonicalMolecule>| {
        if atoms.is_empty() {
            return;
        }
        let dominant_name = counts
            .iter()
            .max_by_key(|(_, c)| *c)
            .map(|(k, _)| k.clone())
            .unwrap_or_else(|| "MOL".to_string());
        let heavy_atoms: Vec<usize> = atoms
            .iter()
            .copied()
            .filter(|&i| mol.atoms.elements[i].0 != 1)
            .collect();
        out.push(CanonicalMolecule {
            mol_idx: out.len(),
            res_name: dominant_name,
            res_seq: key.1,
            chain_idx: key.0,
            atoms: std::mem::take(atoms),
            heavy_atoms,
        });
        counts.clear();
    };

    for i in 0..n {
        let ri = mol.atoms.residue_indices.get(i).copied().unwrap_or(-1);
        let (key, rname) = if let Some(res) = mol.residues.get(ri) {
            let rn = res.res_name.trim().to_string();
            let k = if res.res_seq > 0 {
                (res.chain_idx, res.res_seq)
            } else {
                (res.chain_idx, -1 - ri)
            };
            (k, if rn.is_empty() { "MOL".to_string() } else { rn })
        } else {
            ((-1i8, -1), "MOL".to_string())
        };

        let same_mol = match prev_key {
            Some(pk) if pk == key => {
                // If res_seq <= 0, split whenever residue_index changes too
                key.1 > 0 || ri == prev_ri
            }
            _ => false,
        };

        if !same_mol && let Some(pk) = prev_key {
            flush(&mut current_atoms, &mut name_counts, pk, &mut result);
        }
        prev_key = Some(key);
        prev_ri = ri;
        current_atoms.push(i);
        *name_counts.entry(rname).or_insert(0) += 1;
    }

    if let Some(pk) = prev_key {
        flush(&mut current_atoms, &mut name_counts, pk, &mut result);
    }
    result
}

// ============================================================================
// Phase A: OPV / OSC Morphology, Core PCA Orientation, Dimer & Percolation
// ============================================================================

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

/// O(N) 3D spatial-hash detector for H-bonds, Halogen bonds (C-X···Y), and S···O/F/N locks.
pub fn detect_noncovalent_interactions(
    mol: &Molecule,
    hbond_max_da_ang: f64,
    hbond_min_angle_deg: f64,
    xbond_min_angle_deg: f64,
    chalcogen_max_ang: f64,
    use_pbc: bool,
    max_results: usize,
) -> NonCovalentReport {
    let n = mol.atoms.len();
    if n < 2 {
        return NonCovalentReport::default();
    }
    let t0 = std::time::Instant::now();
    let cell = mol.cell.as_ref();
    let actually_pbc = use_pbc && cell.is_some();

    // Build adjacency list from explicit bonds + quick spatial H-bond / C-X donor partner lookup
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..mol.bonds.len() {
        let a = mol.bonds.atom_a[i].as_usize();
        let b = mol.bonds.atom_b[i].as_usize();
        if a < n && b < n {
            adj[a].push(b);
            adj[b].push(a);
        }
    }

    let cutoff = hbond_max_da_ang.max(chalcogen_max_ang).max(4.0);
    let cell_size = cutoff;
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

    // Index potential acceptors (N=7, O=8, F=9, S=16) and also fill missing H/C covalent partners if CONECT wrapped
    let mut grid_all: HashMap<(i32, i32, i32), Vec<usize>> = HashMap::new();
    for i in 0..n {
        let z = mol.atoms.elements[i].0;
        if !matches!(z, 1 | 6 | 7 | 8 | 9 | 16 | 17 | 35 | 53) {
            continue;
        }
        let p = atom_pos(mol, i);
        let key = (
            (wrap_coord(p[0], box_len.map_or(0.0, |b| b[0])) * inv_cell).floor() as i32,
            (wrap_coord(p[1], box_len.map_or(0.0, |b| b[1])) * inv_cell).floor() as i32,
            (wrap_coord(p[2], box_len.map_or(0.0, |b| b[2])) * inv_cell).floor() as i32,
        );
        grid_all.entry(key).or_default().push(i);
    }

    // Helper: find nearest bonded heavy neighbor (explicit bond or <= 2.05 Å fallback)
    let find_bonded_neighbor = |idx: usize, want_c_only: bool| -> Option<usize> {
        if let Some(&nb) = adj[idx].iter().find(|&&nb| !want_c_only || mol.atoms.elements[nb].0 == 6) {
            return Some(nb);
        }
        let p = atom_pos(mol, idx);
        let cx = (wrap_coord(p[0], box_len.map_or(0.0, |b| b[0])) * inv_cell).floor() as i32;
        let cy = (wrap_coord(p[1], box_len.map_or(0.0, |b| b[1])) * inv_cell).floor() as i32;
        let cz = (wrap_coord(p[2], box_len.map_or(0.0, |b| b[2])) * inv_cell).floor() as i32;
        let mut best: Option<(usize, f64)> = None;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let kx = wrap_ix(cx + dx, box_len.map_or(0.0, |b| b[0]));
                    let ky = wrap_ix(cy + dy, box_len.map_or(0.0, |b| b[1]));
                    let kz = wrap_ix(cz + dz, box_len.map_or(0.0, |b| b[2]));
                    let Some(bucket) = grid_all.get(&(kx, ky, kz)) else {
                        continue;
                    };
                    for &cand in bucket {
                        if cand == idx {
                            continue;
                        }
                        let zc = mol.atoms.elements[cand].0;
                        if zc == 1 || (want_c_only && zc != 6) {
                            continue;
                        }
                        let d = min_image_delta(p, atom_pos(mol, cand), cell, actually_pbc);
                        let dist2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                        if dist2 > 0.3
                            && dist2 <= 2.05 * 2.05
                            && best.is_none_or(|(_, bd)| dist2 < bd)
                        {
                            best = Some((cand, dist2));
                        }
                    }
                }
            }
        }
        best.map(|(i, _)| i)
    };

    let same_residue = |a: usize, b: usize| -> bool {
        let ra = mol.atoms.residue_indices.get(a).copied().unwrap_or(-1);
        let rb = mol.atoms.residue_indices.get(b).copied().unwrap_or(-1);
        if ra < 0 || rb < 0 {
            return false;
        }
        if ra == rb {
            return true;
        }
        if let (Some(ka), Some(kb)) = (mol.residues.get(ra), mol.residues.get(rb)) {
            return ka.chain_idx == kb.chain_idx && ka.res_seq > 0 && ka.res_seq == kb.res_seq;
        }
        false
    };

    let atom_tag = |i: usize| -> String {
        let sym = ELEMENTS
            .get(mol.atoms.elements[i].0 as usize)
            .map(|e| e.symbol)
            .unwrap_or("X");
        let ri = mol.atoms.residue_indices.get(i).copied().unwrap_or(-1);
        let rlabel = mol
            .residues
            .get(ri)
            .map(|r| format!("{}#{}", r.res_name.trim(), r.res_seq))
            .unwrap_or_else(|| "MOL".to_string());
        format!("{rlabel}:{sym}{i}")
    };

    let mut contacts = Vec::new();
    let mut hbond_count = 0usize;
    let mut xbond_count = 0usize;
    let mut chalcogen_count = 0usize;

    for (i, adj_i) in adj.iter().enumerate().take(n) {
        let zi = mol.atoms.elements[i].0;
        let is_h = zi == 1;
        let is_halogen = matches!(zi, 9 | 17 | 35 | 53);
        let is_sulfur = zi == 16;
        if !is_h && !is_halogen && !is_sulfur {
            continue;
        }
        let pi = atom_pos(mol, i);
        let cx = (wrap_coord(pi[0], box_len.map_or(0.0, |b| b[0])) * inv_cell).floor() as i32;
        let cy = (wrap_coord(pi[1], box_len.map_or(0.0, |b| b[1])) * inv_cell).floor() as i32;
        let cz = (wrap_coord(pi[2], box_len.map_or(0.0, |b| b[2])) * inv_cell).floor() as i32;

        // Lazily resolve donor heavy atom for H or Carbon for Halogen
        let donor_opt = if is_h {
            find_bonded_neighbor(i, false)
                .filter(|&d| matches!(mol.atoms.elements[d].0, 7 | 8 | 9 | 16))
        } else if is_halogen {
            find_bonded_neighbor(i, true)
        } else {
            None
        };
        if (is_h || is_halogen) && donor_opt.is_none() {
            continue;
        }

        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let kx = wrap_ix(cx + dx, box_len.map_or(0.0, |b| b[0]));
                    let ky = wrap_ix(cy + dy, box_len.map_or(0.0, |b| b[1]));
                    let kz = wrap_ix(cz + dz, box_len.map_or(0.0, |b| b[2]));
                    let Some(bucket) = grid_all.get(&(kx, ky, kz)) else {
                        continue;
                    };
                    for &j in bucket {
                        if j == i {
                            continue;
                        }
                        let zj = mol.atoms.elements[j].0;
                        if is_h {
                            if !matches!(zj, 7 | 8 | 9 | 16) {
                                continue;
                            }
                            let donor = donor_opt.unwrap();
                            if j == donor || same_residue(donor, j) {
                                continue;
                            }
                            let d_da_v = min_image_delta(atom_pos(mol, donor), atom_pos(mol, j), cell, actually_pbc);
                            let d_da = (d_da_v[0] * d_da_v[0] + d_da_v[1] * d_da_v[1] + d_da_v[2] * d_da_v[2]).sqrt();
                            if d_da > hbond_max_da_ang || d_da < 1.8 {
                                continue;
                            }
                            let u_v = min_image_delta(pi, atom_pos(mol, donor), cell, actually_pbc);
                            let w_v = min_image_delta(pi, atom_pos(mol, j), cell, actually_pbc);
                            let vu = Vector3::new(u_v[0], u_v[1], u_v[2]);
                            let vw = Vector3::new(w_v[0], w_v[1], w_v[2]);
                            let ha = vw.norm();
                            if ha > 2.8 {
                                continue;
                            }
                            let ang = (vu.dot(&vw) / (vu.norm() * ha).max(1e-9))
                                .clamp(-1.0, 1.0)
                                .acos()
                                .to_degrees();
                            if ang >= hbond_min_angle_deg {
                                hbond_count += 1;
                                if contacts.len() < max_results {
                                    contacts.push(NonCovalentContact {
                                        kind: NonCovalentKind::HydrogenBond,
                                        anchor_atom: donor,
                                        center_atom: i,
                                        acceptor_atom: j,
                                        label: format!("{} ··· {}", atom_tag(donor), atom_tag(j)),
                                        distance_ang: d_da,
                                        angle_deg: ang,
                                    });
                                }
                            }
                        } else if is_halogen {
                            if !matches!(zj, 7 | 8 | 16) {
                                continue;
                            }
                            let c_atom = donor_opt.unwrap();
                            if j == c_atom || same_residue(i, j) {
                                continue;
                            }
                            let r_sum = vdw_radius_ang(zi) + vdw_radius_ang(zj) + 0.10;
                            let d_xy_v = min_image_delta(pi, atom_pos(mol, j), cell, actually_pbc);
                            let d_xy = (d_xy_v[0] * d_xy_v[0] + d_xy_v[1] * d_xy_v[1] + d_xy_v[2] * d_xy_v[2]).sqrt();
                            if d_xy > r_sum || d_xy < 1.9 {
                                continue;
                            }
                            let u_v = min_image_delta(pi, atom_pos(mol, c_atom), cell, actually_pbc);
                            let vu = Vector3::new(u_v[0], u_v[1], u_v[2]);
                            let vw = Vector3::new(d_xy_v[0], d_xy_v[1], d_xy_v[2]);
                            let ang = (vu.dot(&vw) / (vu.norm() * vw.norm()).max(1e-9))
                                .clamp(-1.0, 1.0)
                                .acos()
                                .to_degrees();
                            if ang >= xbond_min_angle_deg {
                                xbond_count += 1;
                                if contacts.len() < max_results {
                                    contacts.push(NonCovalentContact {
                                        kind: NonCovalentKind::HalogenBond,
                                        anchor_atom: c_atom,
                                        center_atom: i,
                                        acceptor_atom: j,
                                        label: format!("{} ··· {}", atom_tag(i), atom_tag(j)),
                                        distance_ang: d_xy,
                                        angle_deg: ang,
                                    });
                                }
                            }
                        } else if is_sulfur && matches!(zj, 7..=9) {
                            // S···O / S···F / S···N intramolecular or intermolecular conformational lock
                            let d_v = min_image_delta(pi, atom_pos(mol, j), cell, actually_pbc);
                            let d = (d_v[0] * d_v[0] + d_v[1] * d_v[1] + d_v[2] * d_v[2]).sqrt();
                            if d >= 2.25 && d <= chalcogen_max_ang && !adj_i.contains(&j) {
                                chalcogen_count += 1;
                                if contacts.len() < max_results {
                                    contacts.push(NonCovalentContact {
                                        kind: NonCovalentKind::ChalcogenLock,
                                        anchor_atom: i,
                                        center_atom: i,
                                        acceptor_atom: j,
                                        label: format!("{} ··· {}", atom_tag(i), atom_tag(j)),
                                        distance_ang: d,
                                        angle_deg: 180.0,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    contacts.sort_by(|a, b| a.distance_ang.total_cmp(&b.distance_ang));
    NonCovalentReport {
        hbond_count,
        xbond_count,
        chalcogen_count,
        contacts,
        elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
    }
}

// ============================================================================
// Phase C: Quantum Volumetric Analysis (Multiwfn ESP Extrema, RDG Scatter, Slice)
// ============================================================================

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
    use crate::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};
    use molnova_core::atom::{AtomId, ElementIndex};
    use molnova_core::bond::{BondOrder, BondOrigin};

    struct VecTrajectory {
        frames: Vec<TrajectoryFrame>,
    }

    impl Trajectory for VecTrajectory {
        fn frame_count(&self) -> usize {
            self.frames.len()
        }
        fn atom_count(&self) -> usize {
            self.frames.first().map(|f| f.positions.len()).unwrap_or(0)
        }
        fn frame(&mut self, index: usize) -> Result<TrajectoryFrame, TrajectoryError> {
            self.frames
                .get(index)
                .cloned()
                .ok_or(TrajectoryError::FrameOutOfBounds {
                    index,
                    total: self.frames.len(),
                })
        }
    }

    fn make_ring_mol(
        mol: &mut Molecule,
        chain: i8,
        res_seq: i32,
        res_name: &str,
        center: [f64; 3],
        vertical_xz: bool,
    ) {
        let ri = mol.residues.intern(chain, res_seq, ' ', res_name);
        // 6-membered conjugated hexagon (radius 1.4 Å) either in XY plane (face-on) or XZ plane (edge-on)
        for k in 0..6 {
            let ang = (k as f64) * std::f64::consts::PI / 3.0;
            let p = if vertical_xz {
                [
                    center[0] + 1.4 * ang.cos(),
                    center[1],
                    center[2] + 1.4 * ang.sin(),
                ]
            } else {
                [
                    center[0] + 1.4 * ang.cos(),
                    center[1] + 1.4 * ang.sin(),
                    center[2],
                ]
            };
            mol.atoms.positions.extend_from_slice(&p);
            mol.atoms.elements.push(ElementIndex(6));
            let ni = mol.atom_names.intern("C");
            mol.atoms.name_indices.push(ni);
            mol.atoms.residue_indices.push(ri);
            mol.atoms.chain_indices.push(chain);
        }
    }

    #[test]
    fn phase_a_osc_orientation_percolation_and_g16_bundle() {
        let mut mol = Molecule::new();
        mol.cell = UnitCell::from_gro_box_nm(&[2.0, 2.0, 2.0]); // 20 x 20 x 20 Å box
        let chain = mol.chains.intern("A");
        // Continuous face-on Donor column spanning Z = 1, 4.5, 8, 11.5, 15, 18.5 Å -> percolates Z!
        for (i, z) in [1.0, 4.5, 8.0, 11.5, 15.0, 18.5].iter().enumerate() {
            make_ring_mol(&mut mol, chain, (i + 1) as i32, "DON", [5.0, 5.0, *z], false);
        }
        // Packmol tail split check: attach 2 H atoms named DO on res_seq = 1
        let r_do = mol.residues.intern(chain, 1, ' ', "DO");
        mol.atoms.positions.extend_from_slice(&[5.0, 7.2, 1.0]);
        mol.atoms.elements.push(ElementIndex(1));
        let nh = mol.atom_names.intern("H");
        mol.atoms.name_indices.push(nh);
        mol.atoms.residue_indices.push(r_do);
        mol.atoms.chain_indices.push(chain);

        // Edge-on Acceptor pair at (5.0, 5.0, 3.6) -> close D-A contact to Donor #1
        make_ring_mol(&mut mol, chain, 10, "ACC", [5.0, 5.0, 3.6], true);
        let words = mol.atoms.len().div_ceil(64);
        mol.atoms.selected = vec![0u64; words];
        mol.atoms.hidden = vec![0u64; words];

        let rep = compute_osc_morphology(&mol, "DON DO", "ACC AC", 4.5, 4.0, true, 20).unwrap();
        assert_eq!(rep.donor_mol_count, 6);
        assert_eq!(rep.acceptor_mol_count, 1);
        assert!((rep.donor_herman_s - 1.0).abs() < 1e-3);
        assert!((rep.acceptor_herman_s - (-0.5)).abs() < 1e-3);
        assert!(rep.da_dimer_count >= 1);
        assert!(rep.domain.donor_percolates_z);

        let tmp = tempfile::tempdir().unwrap();
        let refs: Vec<&OscDimerEntry> = rep.dimers.iter().take(1).collect();
        let written = write_g16_coupling_bundle(&mol, &refs, tmp.path(), "", 0, 1, true).unwrap();
        assert_eq!(written, 1);
        assert!(tmp.path().join("run_coupling.slurm").is_file());
    }

    #[test]
    fn phase_b_rg_msd_density_rdf_and_noncovalent() {
        let mut mol = Molecule::new();
        mol.cell = UnitCell::from_gro_box_nm(&[2.0, 2.0, 2.0]);
        let ch = mol.chains.intern("A");
        let r0 = mol.residues.intern(ch, 1, ' ', "LIG");
        let r1 = mol.residues.intern(ch, 2, ' ', "ACC");
        // O-H···N linear H-bond (O at 0, H at 1.0, N at 2.8) + C-Cl···O halogen bond
        let spec: &[(&str, u8, i32, [f64; 3])] = &[
            ("O1", 8, r0, [2.0, 2.0, 2.0]),
            ("H1", 1, r0, [3.0, 2.0, 2.0]),
            ("C1", 6, r0, [2.0, 5.0, 2.0]),
            ("CL1", 17, r0, [3.7, 5.0, 2.0]),
            ("N1", 7, r1, [4.8, 2.0, 2.0]),
            ("O2", 8, r1, [6.6, 5.0, 2.0]),
        ];
        for (nm, z, ri, p) in spec {
            mol.atoms.positions.extend_from_slice(p);
            mol.atoms.elements.push(ElementIndex(*z));
            let ni = mol.atom_names.intern(nm);
            mol.atoms.name_indices.push(ni);
            mol.atoms.residue_indices.push(*ri);
            mol.atoms.chain_indices.push(ch);
        }
        mol.bonds.atom_a.push(AtomId(0));
        mol.bonds.atom_b.push(AtomId(1));
        mol.bonds.order.push(BondOrder::Single);
        mol.bonds.origin.push(BondOrigin::SourceUnambiguous);
        mol.bonds.atom_a.push(AtomId(2));
        mol.bonds.atom_b.push(AtomId(3));
        mol.bonds.order.push(BondOrder::Single);
        mol.bonds.origin.push(BondOrigin::SourceUnambiguous);
        mol.atoms.selected = vec![0u64; 1];
        mol.atoms.hidden = vec![0u64; 1];

        let nc = detect_noncovalent_interactions(&mol, 3.5, 130.0, 140.0, 3.5, true, 50);
        assert!(nc.hbond_count >= 1);
        assert!(nc.xbond_count >= 1);

        let rdf = compute_rdf_with_cn(&mol, "O-N", &[0], &[4], 10.0, 0.25, true).unwrap();
        assert!((rdf.peak_r - 2.8).abs() < 0.3);
        assert!((*rdf.cn_r.last().unwrap() - 1.0).abs() < 1e-6);

        let dp = compute_density_profile(&mol, &[("LIG", vec![0, 1, 2, 3])], 2, 10).unwrap();
        assert_eq!(dp.groups.len(), 1);
        assert!(dp.groups[0].mass_density_g_cm3[1] > 0.0);

        // Analytical Einstein MSD test: dr/dt = (1, 0, 0) Å/ps => MSD(t) = t^2; linear test uses sqrt(6*D*t)
        let d_true = 0.5f64;
        let frames: Vec<TrajectoryFrame> = (0..=10)
            .map(|k| {
                let t = k as f64;
                let disp = (6.0 * d_true * t).sqrt() as f32;
                let pts = (0..6)
                    .map(|idx| [spec[idx].3[0] as f32 + disp, spec[idx].3[1] as f32, spec[idx].3[2] as f32])
                    .collect();
                TrajectoryFrame::new(k as i32, t, pts, mol.cell)
            })
            .collect();
        let mut cache = TrajectoryCache::new(Box::new(VecTrajectory { frames }), 16);
        let msd = compute_msd_and_diffusion(&mol, &mut cache, &[0, 2, 4], 0.0, 1.0).unwrap();
        assert!((msd.diffusion_a2_per_ps - d_true).abs() < 0.05);
        assert!(msd.r_squared > 0.99);

        let rg = compute_rg_series(&mol, &mut cache, &[0, 2, 4, 5]).unwrap();
        assert_eq!(rg.rg_ang.len(), 11);
        assert!(rg.mean_rg_ang > 1.0);
    }

    #[test]
    fn phase_c_esp_extrema_and_slice_extraction() {
        let dims = [11, 11, 11];
        let origin = [-2.5, -2.5, -2.5];
        let basis = [[0.5, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, 0.5]];
        let mut dens = Vec::with_capacity(11 * 11 * 11);
        let mut esp = Vec::with_capacity(11 * 11 * 11);
        for ix in 0..11 {
            for iy in 0..11 {
                for iz in 0..11 {
                    let x = origin[0] + ix as f64 * 0.5;
                    let y = origin[1] + iy as f64 * 0.5;
                    let z = origin[2] + iz as f64 * 0.5;
                    let r2 = x * x + y * y + z * z;
                    dens.push((-0.5 * r2).exp() as f32);
                    esp.push((0.02 * x) as f32);
                }
            }
        }
        let g_d = VolumeGrid::new(dims, origin, basis, dens, "dens").unwrap();
        let g_e = VolumeGrid::new(dims, origin, basis, esp, "esp").unwrap();
        let stats = analyze_esp_surface(&g_d, &g_e, 0.3).unwrap();
        assert!(stats.vs_max_kcal > 10.0);
        assert!(stats.vs_min_kcal < -10.0);
        assert!(stats.mpi_kcal > 1.0);
        assert!(stats.extrema.len() >= 2);

        let sl = extract_volume_slice(&g_e, 2, 0.5).unwrap();
        assert_eq!(sl.width, 11);
        assert_eq!(sl.height, 11);
        assert!((sl.max_val - 0.05).abs() < 1e-4);
    }

    #[test]
    fn env_bench_real_large_pdb_osc_and_noncovalent() {
        let Ok(pdb_path) = std::env::var("MOLNOVA_BENCH_PDB") else {
            return;
        };
        let mol = molnova_io::load::load_file(std::path::Path::new(&pdb_path)).unwrap();
        let t_osc = std::time::Instant::now();
        let osc = compute_osc_morphology(&mol, "DON DO", "ACC AC", 4.2, 3.0, true, 30).unwrap();
        let osc_ms = t_osc.elapsed().as_secs_f64() * 1000.0;
        let nc = detect_noncovalent_interactions(&mol, 3.4, 135.0, 140.0, 3.2, true, 500);
        let ga: Vec<usize> = (0..mol.atoms.len())
            .filter(|&i| mol.atoms.elements[i].0 == 16)
            .collect();
        let gb: Vec<usize> = (0..mol.atoms.len())
            .filter(|&i| matches!(mol.atoms.elements[i].0, 9 | 17))
            .collect();
        let rdf = compute_rdf_with_cn(&mol, "S-(F,Cl)", &ga, &gb, 12.0, 0.25, true).unwrap();
        println!(
            "REAL_321K_BENCH atoms={} don={} acc={} da={} dd={} aa={} herman_d={:.3} herman_a={:.3} dom_d={:.2}nm dom_a={:.2}nm osc_ms={:.1} nc_ms={:.1} hbond={} xbond={} chalc={} rdf_ms={:.1} rdf_peak={:.2}A",
            mol.atoms.len(),
            osc.donor_mol_count,
            osc.acceptor_mol_count,
            osc.da_dimer_count,
            osc.dd_dimer_count,
            osc.aa_dimer_count,
            osc.donor_herman_s,
            osc.acceptor_herman_s,
            osc.domain.donor_domain_nm,
            osc.domain.acceptor_domain_nm,
            osc_ms,
            nc.elapsed_ms,
            nc.hbond_count,
            nc.xbond_count,
            nc.chalcogen_count,
            rdf.elapsed_ms,
            rdf.peak_r
        );
        assert!(osc_ms < 3000.0);
        assert!(nc.elapsed_ms < 3000.0);
        assert!(rdf.elapsed_ms < 3000.0);
    }
}
