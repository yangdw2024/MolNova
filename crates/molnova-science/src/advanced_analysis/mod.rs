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

use molnova_core::element::ELEMENTS;
use molnova_core::molecule::{Molecule, UnitCell};
use nalgebra::{Matrix3, Vector3};
use std::collections::BTreeMap;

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

/// Unwrap all atoms of every canonical molecule in-place using bond-graph BFS
/// so cross-box PBC bonds and chains longer than L/2 never stretch visually during
/// interactive MD trajectory playback. Disconnected fragments anchor via minimum
/// image to the molecule's root atom. Safe no-op when `cell` is absent or singular.
pub fn unwrap_frame_positions_pbc_whole(
    mol: &Molecule,
    positions: &mut [[f32; 3]],
    cell: Option<&UnitCell>,
) {
    let Some(c) = cell else {
        return;
    };
    let n = mol.atoms.len();
    if n == 0 || positions.len() != n {
        return;
    }
    let groups = group_canonical_molecules(mol);
    let mut mol_id_of_atom = vec![usize::MAX; n];
    for (g_idx, g) in groups.iter().enumerate() {
        for &idx in &g.atoms {
            if idx < n {
                mol_id_of_atom[idx] = g_idx;
            }
        }
    }

    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for i in 0..mol.bonds.len() {
        let a = mol.bonds.atom_a[i].0 as usize;
        let b = mol.bonds.atom_b[i].0 as usize;
        if a < n && b < n && a != b && mol_id_of_atom[a] != usize::MAX && mol_id_of_atom[a] == mol_id_of_atom[b] {
            adj[a].push(b);
            adj[b].push(a);
        }
    }

    let mut visited = vec![false; n];
    let mut queue = std::collections::VecDeque::new();
    for g in groups {
        if g.atoms.len() <= 1 {
            continue;
        }
        let root = g.atoms[0];
        let root_pos = [
            positions[root][0] as f64,
            positions[root][1] as f64,
            positions[root][2] as f64,
        ];
        visited[root] = true;
        queue.clear();
        queue.push_back(root);
        while let Some(u) = queue.pop_front() {
            let pu = [
                positions[u][0] as f64,
                positions[u][1] as f64,
                positions[u][2] as f64,
            ];
            for &v in &adj[u] {
                if visited[v] {
                    continue;
                }
                visited[v] = true;
                let pv = [
                    positions[v][0] as f64,
                    positions[v][1] as f64,
                    positions[v][2] as f64,
                ];
                let d = min_image_delta(pu, pv, Some(c), true);
                positions[v] = [
                    (pu[0] + d[0]) as f32,
                    (pu[1] + d[1]) as f32,
                    (pu[2] + d[2]) as f32,
                ];
                queue.push_back(v);
            }
        }
        // Fallback for disconnected fragments or molecules without explicit bonds.
        for &idx in &g.atoms[1..] {
            if visited[idx] {
                continue;
            }
            visited[idx] = true;
            let pv = [
                positions[idx][0] as f64,
                positions[idx][1] as f64,
                positions[idx][2] as f64,
            ];
            let d = min_image_delta(root_pos, pv, Some(c), true);
            positions[idx] = [
                (root_pos[0] + d[0]) as f32,
                (root_pos[1] + d[1]) as f32,
                (root_pos[2] + d[2]) as f32,
            ];
            queue.push_back(idx);
            while let Some(u) = queue.pop_front() {
                let pu = [
                    positions[u][0] as f64,
                    positions[u][1] as f64,
                    positions[u][2] as f64,
                ];
                for &v in &adj[u] {
                    if visited[v] {
                        continue;
                    }
                    visited[v] = true;
                    let pw = [
                        positions[v][0] as f64,
                        positions[v][1] as f64,
                        positions[v][2] as f64,
                    ];
                    let dv = min_image_delta(pu, pw, Some(c), true);
                    positions[v] = [
                        (pu[0] + dv[0]) as f32,
                        (pu[1] + dv[1]) as f32,
                        (pu[2] + dv[2]) as f32,
                    ];
                    queue.push_back(v);
                }
            }
        }
    }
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


mod md_metrics;
mod noncovalent;
mod osc;

pub use md_metrics::*;
pub use noncovalent::*;
pub use osc::*;
pub use crate::volumetric_analysis::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::trajectory::{Trajectory, TrajectoryCache, TrajectoryError, TrajectoryFrame};
    use molnova_core::atom::{AtomId, ElementIndex};
    use molnova_core::bond::{BondOrder, BondOrigin};
    use molnova_core::volume::VolumeGrid;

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
                TrajectoryFrame::new(k, t, pts, mol.cell)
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

    #[test]
    fn pbc_whole_unwraps_cross_box_bond_without_stretching() {
        let mut mol = Molecule::new();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "ETH");
        let cell =
            UnitCell::from_pdb_cryst1(50.0, 50.0, 50.0, 90.0, 90.0, 90.0).expect("valid box");
        mol.cell = Some(cell);
        for (name, pos) in [("C1", [0.2, 10.0, 10.0]), ("C2", [49.8, 10.0, 10.0])] {
            let nm = mol.atom_names.intern(name);
            mol.atoms.positions.extend_from_slice(&pos);
            mol.atoms.elements.push(molnova_core::atom::ElementIndex(6));
            mol.atoms.name_indices.push(nm);
            mol.atoms.residue_indices.push(rs);
            mol.atoms.chain_indices.push(ch);
        }
        let mut frame_pos = vec![[0.2f32, 10.0, 10.0], [49.8f32, 10.0, 10.0]];
        unwrap_frame_positions_pbc_whole(&mol, &mut frame_pos, mol.cell.as_ref());
        let dx = (frame_pos[1][0] - frame_pos[0][0]).abs();
        assert!(
            (dx - 0.4).abs() < 1e-3,
            "expected unwrapped delta 0.4 A, got {dx}"
        );
    }

    #[test]
    fn pbc_whole_bfs_unwraps_long_chain_over_box_length() {
        let mut mol = Molecule::new();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "POL");
        let box_l = 30.0_f64;
        let cell = UnitCell::from_pdb_cryst1(box_l, box_l, box_l, 90.0, 90.0, 90.0)
            .expect("valid orthogonal box");
        mol.cell = Some(cell);

        // 20-atom linear chain, bond length 1.5 A, span 28.5 A (> 0.7 * L = 21 A).
        let n_atoms = 20usize;
        let bond_len = 1.5_f64;
        let mut frame_pos = Vec::with_capacity(n_atoms);
        for i in 0..n_atoms {
            let x_true = 25.0 + i as f64 * bond_len;
            let x_wrap = x_true.rem_euclid(box_l);
            let nm = mol.atom_names.intern(&format!("C{i}"));
            mol.atoms.positions.extend_from_slice(&[x_wrap, 10.0, 10.0]);
            mol.atoms.elements.push(molnova_core::atom::ElementIndex(6));
            mol.atoms.name_indices.push(nm);
            mol.atoms.residue_indices.push(rs);
            mol.atoms.chain_indices.push(ch);
            frame_pos.push([x_wrap as f32, 10.0, 10.0]);
            if i > 0 {
                mol.bonds
                    .push(
                        molnova_core::atom::AtomId((i - 1) as u32),
                        molnova_core::atom::AtomId(i as u32),
                        molnova_core::bond::BondOrder::Single,
                        molnova_core::bond::BondOrigin::SourceUnambiguous,
                    )
                    .expect("valid bond");
            }
        }
        unwrap_frame_positions_pbc_whole(&mol, &mut frame_pos, mol.cell.as_ref());
        for i in 1..n_atoms {
            let dx = frame_pos[i][0] as f64 - frame_pos[i - 1][0] as f64;
            let dy = frame_pos[i][1] as f64 - frame_pos[i - 1][1] as f64;
            let dz = frame_pos[i][2] as f64 - frame_pos[i - 1][2] as f64;
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();
            assert!(
                (dist - bond_len).abs() < 1e-4,
                "bond {}-{} length error: got {dist}, expected {bond_len}",
                i - 1,
                i
            );
        }
    }

    #[test]
    fn pbc_whole_bfs_unwraps_triclinic_cell_chain() {
        let mut mol = Molecule::new();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "TRI");
        let cell = UnitCell::from_pdb_cryst1(25.0, 25.0, 25.0, 90.0, 90.0, 120.0)
            .expect("valid triclinic box");
        let m = cell.matrix_angstrom;
        mol.cell = Some(cell.clone());

        // Build a chain running along the skewed lattice direction crossing periodic faces.
        let true_coords: Vec<[f64; 3]> = (0..12)
            .map(|i| {
                let t = i as f64 * 0.08 + 0.72;
                [
                    t * (m[0][0] + 0.5 * m[1][0]),
                    t * (m[0][1] + 0.5 * m[1][1]) + 2.0,
                    t * (m[0][2] + 0.5 * m[1][2]) + 3.0,
                ]
            })
            .collect();
        let mat = nalgebra::Matrix3::new(
            m[0][0], m[1][0], m[2][0], m[0][1], m[1][1], m[2][1], m[0][2], m[1][2], m[2][2],
        );
        let inv = mat.try_inverse().expect("invertible triclinic matrix");

        let mut frame_pos = Vec::with_capacity(true_coords.len());
        for (i, tc) in true_coords.iter().enumerate() {
            let f = inv * nalgebra::Vector3::new(tc[0], tc[1], tc[2]);
            let fw = nalgebra::Vector3::new(
                f.x.rem_euclid(1.0),
                f.y.rem_euclid(1.0),
                f.z.rem_euclid(1.0),
            );
            let pw = mat * fw;
            let nm = mol.atom_names.intern(&format!("C{i}"));
            mol.atoms.positions.extend_from_slice(&[pw.x, pw.y, pw.z]);
            mol.atoms.elements.push(molnova_core::atom::ElementIndex(6));
            mol.atoms.name_indices.push(nm);
            mol.atoms.residue_indices.push(rs);
            mol.atoms.chain_indices.push(ch);
            frame_pos.push([pw.x as f32, pw.y as f32, pw.z as f32]);
            if i > 0 {
                mol.bonds
                    .push(
                        molnova_core::atom::AtomId((i - 1) as u32),
                        molnova_core::atom::AtomId(i as u32),
                        molnova_core::bond::BondOrder::Single,
                        molnova_core::bond::BondOrigin::SourceUnambiguous,
                    )
                    .expect("valid bond");
            }
        }
        unwrap_frame_positions_pbc_whole(&mol, &mut frame_pos, mol.cell.as_ref());
        for i in 1..true_coords.len() {
            let expected = (
                (true_coords[i][0] - true_coords[i - 1][0]).powi(2)
                    + (true_coords[i][1] - true_coords[i - 1][1]).powi(2)
                    + (true_coords[i][2] - true_coords[i - 1][2]).powi(2)
            )
            .sqrt();
            let got = (
                (frame_pos[i][0] as f64 - frame_pos[i - 1][0] as f64).powi(2)
                    + (frame_pos[i][1] as f64 - frame_pos[i - 1][1] as f64).powi(2)
                    + (frame_pos[i][2] as f64 - frame_pos[i - 1][2] as f64).powi(2)
            )
            .sqrt();
            assert!(
                (got - expected).abs() < 1e-4,
                "triclinic bond {}-{} length error: got {got}, expected {expected}",
                i - 1,
                i
            );
        }
    }
}
