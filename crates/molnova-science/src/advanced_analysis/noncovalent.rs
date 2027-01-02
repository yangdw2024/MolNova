//! O(N) 3D spatial-hash detector for H-bonds, halogen bonds, and chalcogen locks.

use super::*;
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::Molecule;
use nalgebra::Vector3;
use std::collections::HashMap;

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
                            let Some(donor) = donor_opt else {
                                continue;
                            };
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
                            let Some(c_atom) = donor_opt else {
                                continue;
                            };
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

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::{ElementIndex, PositionAngstrom};
    use molnova_core::bond::{BondOrder, BondOrigin};
    use molnova_core::molecule::UnitCell;

    fn molecule(atoms: &[(u8, [f64; 3])]) -> Molecule {
        let mut mol = Molecule::new();
        for &(element, position) in atoms {
            mol.atoms
                .push(PositionAngstrom(position), ElementIndex(element), 0, -1, -1)
                .expect("test atom must be valid");
        }
        mol
    }

    fn bond(mol: &mut Molecule, a: usize, b: usize) {
        mol.bonds
            .push(
                molnova_core::atom::AtomId(a as u32),
                molnova_core::atom::AtomId(b as u32),
                BondOrder::Single,
                BondOrigin::SourceUnambiguous,
            )
            .expect("test bond must be valid");
    }

    fn hbond_fixture(acceptor: [f64; 3]) -> Molecule {
        let mut mol = molecule(&[
            (8, [0.0, 0.0, 0.0]),
            (1, [1.0, 0.0, 0.0]),
            (7, acceptor),
        ]);
        bond(&mut mol, 0, 1);
        mol
    }

    #[test]
    fn empty_and_degenerate_inputs_return_empty_reports() {
        let empty = Molecule::new();
        let report = detect_noncovalent_interactions(&empty, 3.5, 130.0, 140.0, 3.5, true, 10);
        assert_eq!(report.hbond_count, 0);
        assert_eq!(report.xbond_count, 0);
        assert_eq!(report.chalcogen_count, 0);
        assert!(report.contacts.is_empty());

        let one = molecule(&[(8, [0.0, 0.0, 0.0])]);
        assert!(detect_noncovalent_interactions(&one, 3.5, 130.0, 140.0, 3.5, false, 10)
            .contacts
            .is_empty());

        let mut coincident = molecule(&[
            (8, [0.0, 0.0, 0.0]),
            (1, [0.0, 0.0, 0.0]),
            (7, [0.0, 0.0, 0.0]),
        ]);
        bond(&mut coincident, 0, 1);
        let report = detect_noncovalent_interactions(
            &coincident,
            3.5,
            0.0,
            0.0,
            3.5,
            false,
            10,
        );
        assert_eq!(report.hbond_count, 0);
        assert!(report.contacts.is_empty());
    }

    #[test]
    fn hydrogen_bond_accepts_inclusive_cutoffs_and_rejects_exceeding_distance_or_angle() {
        let at_distance_cutoff = hbond_fixture([2.8, 0.0, 0.0]);
        let accepted = detect_noncovalent_interactions(
            &at_distance_cutoff,
            2.8,
            180.0,
            140.0,
            3.5,
            false,
            10,
        );
        assert_eq!(accepted.hbond_count, 1);
        assert_eq!(accepted.contacts[0].kind, NonCovalentKind::HydrogenBond);
        assert!((accepted.contacts[0].distance_ang - 2.8).abs() < 1e-12);
        assert!((accepted.contacts[0].angle_deg - 180.0).abs() < 1e-12);

        let beyond_distance = hbond_fixture([2.800_001, 0.0, 0.0]);
        assert_eq!(
            detect_noncovalent_interactions(
                &beyond_distance,
                2.8,
                180.0,
                140.0,
                3.5,
                false,
                10,
            )
            .hbond_count,
            0
        );

        let below_angle = hbond_fixture([2.0, 2.0, 0.0]);
        assert_eq!(
            detect_noncovalent_interactions(
                &below_angle,
                3.5,
                135.0,
                140.0,
                3.5,
                false,
                10,
            )
            .hbond_count,
            0
        );
    }

    #[test]
    fn halogen_and_chalcogen_interactions_use_their_distance_and_angle_cutoffs() {
        let mut halogen = molecule(&[
            (6, [0.0, 0.0, 0.0]),
            (17, [2.0, 0.0, 0.0]),
            (8, [4.7, 0.0, 0.0]),
        ]);
        bond(&mut halogen, 0, 1);
        let xbond = detect_noncovalent_interactions(&halogen, 3.5, 130.0, 180.0, 3.5, false, 10);
        assert_eq!(xbond.xbond_count, 1);
        assert_eq!(xbond.contacts[0].kind, NonCovalentKind::HalogenBond);
        assert!((xbond.contacts[0].angle_deg - 180.0).abs() < 1e-12);

        let mut chalcogen = molecule(&[(16, [0.0, 0.0, 0.0]), (8, [2.25, 0.0, 0.0])]);
        let lock = detect_noncovalent_interactions(&chalcogen, 3.5, 130.0, 140.0, 2.25, false, 10);
        assert_eq!(lock.chalcogen_count, 1);
        assert_eq!(lock.contacts[0].kind, NonCovalentKind::ChalcogenLock);

        chalcogen.atoms.positions[3] = 2.250_001;
        let outside = detect_noncovalent_interactions(&chalcogen, 3.5, 130.0, 140.0, 2.25, false, 10);
        assert_eq!(outside.chalcogen_count, 0);
    }

    #[test]
    fn hydrogen_bond_uses_minimum_image_across_an_orthogonal_pbc_box() {
        let mut mol = molecule(&[
            (8, [18.0, 5.0, 5.0]),
            (1, [19.0, 5.0, 5.0]),
            (7, [0.2, 5.0, 5.0]),
        ]);
        bond(&mut mol, 0, 1);
        mol.cell = UnitCell::from_pdb_cryst1(20.0, 20.0, 20.0, 90.0, 90.0, 90.0);

        let with_pbc = detect_noncovalent_interactions(&mol, 3.5, 180.0, 140.0, 3.5, true, 10);
        assert_eq!(with_pbc.hbond_count, 1);
        assert!((with_pbc.contacts[0].distance_ang - 2.2).abs() < 1e-12);

        let without_pbc = detect_noncovalent_interactions(&mol, 3.5, 180.0, 140.0, 3.5, false, 10);
        assert_eq!(without_pbc.hbond_count, 0);
    }
}


