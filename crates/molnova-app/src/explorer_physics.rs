//! Explorer Mode physics & spatial helpers: PBC wrapping, ghost bands,
//! Octree pore collision, conjugated core & feature bitmasks, micro-environment
//! cards, trajectory rider unwrapping, and fast-path bond generation.

use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::spatial::Octree;
use molnova_render::camera::Camera;
use nalgebra::{Matrix3, Point3, Vector3};

/// Convert `UnitCell::matrix_angstrom` (column vectors v1, v2, v3) into `Matrix3<f64>`.
/// Returns `None` for degenerate / zero-volume / non-finite cells.
pub fn unit_cell_matrix(cell: &UnitCell) -> Option<Matrix3<f64>> {
    let m = cell.matrix_angstrom;
    let mat = Matrix3::new(
        m[0][0], m[1][0], m[2][0], m[0][1], m[1][1], m[2][1], m[0][2], m[1][2], m[2][2],
    );
    if !mat.iter().all(|v| v.is_finite()) {
        return None;
    }
    if mat.determinant().abs() < 1e-6 {
        return None;
    }
    Some(mat)
}

/// Wrap camera `eye` and `target` synchronously into fractional coordinates `[0, 1)^3`.
/// Supports orthogonal and triclinic cells; returns `false` if the cell is degenerate.
pub fn pbc_wrap_camera(camera: &mut Camera, cell: &UnitCell) -> bool {
    let Some(mat) = unit_cell_matrix(cell) else {
        return false;
    };
    let Some(inv) = mat.try_inverse() else {
        return false;
    };
    let eye = Vector3::new(
        camera.eye.x as f64,
        camera.eye.y as f64,
        camera.eye.z as f64,
    );
    if !eye.iter().all(|v| v.is_finite()) {
        return false;
    }
    let frac = inv * eye;
    let wrapped = Vector3::new(
        frac.x - frac.x.floor(),
        frac.y - frac.y.floor(),
        frac.z - frac.z.floor(),
    );
    let shift = mat * (wrapped - frac);
    if !shift.iter().all(|v| v.is_finite()) || shift.norm_squared() < 1e-18 {
        return false;
    }
    let shift_f32 = Vector3::new(shift.x as f32, shift.y as f32, shift.z as f32);
    camera.eye = Point3::from(camera.eye.coords + shift_f32);
    camera.target = Point3::from(camera.target.coords + shift_f32);
    true
}

/// Lightweight PBC boundary ghost band: only emits periodic mirror instances for atoms
/// within `edge_thickness_ang` of any of the 6 unit cell faces (avoiding 27x blow-up).
/// Returns `(atom_index, lattice_shift, mirrored_position_ang)`.
pub fn collect_pbc_ghost_band(
    mol: &Molecule,
    cell: &UnitCell,
    edge_thickness_ang: f64,
) -> Vec<(usize, [i8; 3], [f64; 3])> {
    let mut out = Vec::new();
    if mol.atoms.is_empty() || !edge_thickness_ang.is_finite() || edge_thickness_ang <= 0.0 {
        return out;
    }
    let Some(mat) = unit_cell_matrix(cell) else {
        return out;
    };
    let Some(inv) = mat.try_inverse() else {
        return out;
    };

    // Perpendicular thickness along each fractional axis = |v_i 脳 v_j| / |det|
    let v0 = mat.column(0).into_owned();
    let v1 = mat.column(1).into_owned();
    let v2 = mat.column(2).into_owned();
    let vol = mat.determinant().abs();
    let h0 = vol / v1.cross(&v2).norm().max(1e-9);
    let h1 = vol / v2.cross(&v0).norm().max(1e-9);
    let h2 = vol / v0.cross(&v1).norm().max(1e-9);

    let f0 = (edge_thickness_ang / h0.max(1e-6)).min(0.49);
    let f1 = (edge_thickness_ang / h1.max(1e-6)).min(0.49);
    let f2 = (edge_thickness_ang / h2.max(1e-6)).min(0.49);
    let f_thresh = [f0, f1, f2];

    for idx in 0..mol.atoms.len() {
        let base = idx * 3;
        if base + 2 >= mol.atoms.positions.len() {
            break;
        }
        let p = Vector3::new(
            mol.atoms.positions[base],
            mol.atoms.positions[base + 1],
            mol.atoms.positions[base + 2],
        );
        if !p.iter().all(|v| v.is_finite()) {
            continue;
        }
        let frac = inv * p;
        let mut s_opts: [Vec<i8>; 3] = [vec![0], vec![0], vec![0]];
        for axis in 0..3 {
            let f = frac[axis] - frac[axis].floor();
            if f < f_thresh[axis] {
                s_opts[axis].push(1);
            }
            if f > 1.0 - f_thresh[axis] {
                s_opts[axis].push(-1);
            }
        }
        for &sa in &s_opts[0] {
            for &sb in &s_opts[1] {
                for &sc in &s_opts[2] {
                    if sa == 0 && sb == 0 && sc == 0 {
                        continue;
                    }
                    let shift = mat * Vector3::new(sa as f64, sb as f64, sc as f64);
                    let mp = p + shift;
                    out.push((idx, [sa, sb, sc], [mp.x, mp.y, mp.z]));
                }
            }
        }
    }
    out
}

/// Resolve camera sphere-probe collision against nearby atoms using `Octree::query_sphere`.
/// Pushes `eye` outward along contact normals and projects velocity onto the tangent plane.
pub fn resolve_pore_collision(
    eye: &mut [f64; 3],
    velocity: &mut [f32; 3],
    probe_radius: f64,
    octree: &Octree,
    mol: &Molecule,
) -> usize {
    if !probe_radius.is_finite() || probe_radius <= 0.0 || mol.atoms.is_empty() {
        return 0;
    }
    let query_r = probe_radius + 2.2;
    let candidates = octree.query_sphere(*eye, query_r);
    let mut contacts = 0usize;

    for idx in candidates {
        let i = idx as usize;
        let base = i * 3;
        if i >= mol.atoms.len() || base + 2 >= mol.atoms.positions.len() {
            continue;
        }
        let atom_r = approximate_vdw_radius(mol.atoms.elements[i].0);
        let min_dist = probe_radius + atom_r;
        let dx = eye[0] - mol.atoms.positions[base];
        let dy = eye[1] - mol.atoms.positions[base + 1];
        let dz = eye[2] - mol.atoms.positions[base + 2];
        let d2 = dx * dx + dy * dy + dz * dz;
        if d2 < min_dist * min_dist {
            contacts += 1;
            let d = d2.sqrt();
            let (nx, ny, nz) = if d > 1e-6 {
                (dx / d, dy / d, dz / d)
            } else {
                (0.0, 1.0, 0.0)
            };
            let push = min_dist - d;
            eye[0] += nx * push;
            eye[1] += ny * push;
            eye[2] += nz * push;

            let vn = velocity[0] as f64 * nx + velocity[1] as f64 * ny + velocity[2] as f64 * nz;
            if vn < 0.0 {
                velocity[0] -= (vn * nx) as f32;
                velocity[1] -= (vn * ny) as f32;
                velocity[2] -= (vn * nz) as f32;
            }
        }
    }
    contacts
}

fn approximate_vdw_radius(element: u8) -> f64 {
    match element {
        1 => 1.20,  // H
        6 => 1.70,  // C
        7 => 1.55,  // N
        8 => 1.52,  // O
        9 => 1.47,  // F
        16 => 1.80, // S
        17 => 1.75, // Cl
        35 => 1.85, // Br
        _ => 1.65,
    }
}

/// Lightweight heuristic conjugated-core vs aliphatic-sidechain tagger for raw `.gro`/`.pdb`
/// files before full `compute_osc_morphology` runs.
/// Returns `Vec<bool>` where `true` indicates a likely conjugated core atom.
pub fn compute_heuristic_conjugated_core_mask(mol: &Molecule) -> Vec<bool> {
    let n = mol.atoms.len();
    if n == 0 {
        return Vec::new();
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for bi in 0..mol.bonds.len() {
        let a = mol.bonds.atom_a[bi].0 as usize;
        let c = mol.bonds.atom_b[bi].0 as usize;
        if a < n && c < n && a != c {
            adj[a].push(c);
            adj[c].push(a);
        }
    }

    let mut is_core = vec![false; n];
    for i in 0..n {
        let elem = mol.atoms.elements[i].0;
        // Explicit heteroatoms common in OPV conjugated backbones (N, O, S, F, Cl, Br)
        // or unsaturated sp2-like carbons (degree <= 3 heavy-atom neighbors).
        if matches!(elem, 7 | 8 | 16 | 9 | 17 | 35) {
            is_core[i] = true;
            continue;
        }
        if elem != 6 {
            continue;
        }
        let h_neighbors = adj[i]
            .iter()
            .filter(|&&nb| mol.atoms.elements[nb].0 == 1)
            .count();
        let heavy_neighbors = adj[i].len().saturating_sub(h_neighbors);
        // Aliphatic -CH2- / -CH3 carbons have >= 2 hydrogens and <= 2 heavy neighbors
        if h_neighbors <= 1 && heavy_neighbors >= 2 {
            is_core[i] = true;
        }
    }

    // Mark atoms participating in 5/6-membered rings as core via bounded DFS.
    let mut ring_hit = vec![false; n];
    for start in 0..n {
        if mol.atoms.elements[start].0 == 1 || adj[start].len() < 2 {
            continue;
        }
        let mut stack: Vec<(usize, usize, usize)> = Vec::new();
        for &nb in &adj[start] {
            if mol.atoms.elements[nb].0 != 1 {
                stack.push((nb, start, 1));
            }
        }
        let mut steps = 0usize;
        while let Some((cur, prev, depth)) = stack.pop() {
            steps += 1;
            if steps > 128 || depth > 6 {
                continue;
            }
            for &nxt in &adj[cur] {
                if nxt == prev || mol.atoms.elements[nxt].0 == 1 {
                    continue;
                }
                if nxt == start && depth >= 4 {
                    ring_hit[start] = true;
                    ring_hit[cur] = true;
                    break;
                }
                if depth < 6 {
                    stack.push((nxt, cur, depth + 1));
                }
            }
            if ring_hit[start] {
                break;
            }
        }
    }

    for i in 0..n {
        if ring_hit[i] {
            is_core[i] = true;
        }
    }
    is_core
}


/// Build per-atom `molnova_render::fast_path::feature_bits` mask from a `Molecule`
/// and its heuristic conjugated-core classification (ready for `F6`–`F9` GPU shading).
pub fn build_feature_bitmask(mol: &Molecule, core_mask: &[bool]) -> Vec<u32> {
    use molnova_render::fast_path::feature_bits;
    let n = mol.atoms.len();
    let mut out = vec![0u32; n];
    for (i, slot) in out.iter_mut().enumerate().take(n) {
        let mut bits = 0u32;
        if core_mask.get(i).copied().unwrap_or(false) {
            bits |= feature_bits::CONJUGATED_CORE;
        } else {
            bits |= feature_bits::SIDECHAIN_OR_SOLVENT;
        }
        // Lightweight residue-name hints for Donor/Acceptor before full OSC morphology runs.
        if let Some(&res_idx) = mol.atoms.residue_indices.get(i)
            && res_idx >= 0
            && let Some(res_name) = mol.residues.get(res_idx).map(|r| r.res_name.as_str())
        {
            let upper = res_name.to_ascii_uppercase();
            if upper.starts_with("DON") || upper == "DO" || upper.contains("PM6") || upper.contains("D18") {
                bits |= feature_bits::DONOR;
            } else if upper.starts_with("ACC") || upper == "AC" || upper.contains("Y6") || upper.contains("ITIC") {
                bits |= feature_bits::ACCEPTOR;
            }
        }
        *slot = bits;
    }
    out
}


/// Maximum number of recent unique entries retained in the Field Scanner discovery log.
pub const DISCOVERY_LOG_CAP: usize = 24;

/// A discovered hotspot entry saved in the collapsible Field Scanner log.
#[derive(Debug, Clone)]
pub struct DiscoveryEntry {
    pub atom_id: u32,
    pub residue_name: String,
    pub role_label: &'static str,
    pub pos: [f32; 3],
    pub nearest_dimer_dist: Option<f32>,
    pub orientation_label: &'static str,
}

/// Maximum number of motion trail samples retained by Molecule Rider Cam.
pub const RIDER_TRAIL_LEN: usize = 30;

/// Live microenvironment telemetry card displayed near the bottom-right HUD on crosshair hit.
#[derive(Debug, Clone)]
pub struct MicroEnvCard {
    pub atom_id: u32,
    pub residue_name: String,
    pub role_label: &'static str,
    pub tilt_deg: Option<f32>,
    pub orientation_label: &'static str,
    pub planarity_rms: Option<f32>,
    pub nearest_dimer_dist: Option<f32>,
    pub nearest_dimer_slip: Option<f32>,
    pub speed_ang_per_frame: Option<f32>,
}

/// Molecule Rider Cam lock-on state with PBC-unwrapped tracking and 30-frame ghost trail.
#[derive(Debug, Clone, Default)]
pub struct RiderState {
    pub target_atom: Option<u32>,
    pub last_wrapped_centroid: Option<[f32; 3]>,
    pub unwrapped_centroid: [f32; 3],
    pub trail: std::collections::VecDeque<[f32; 3]>,
}

impl RiderState {
    pub fn toggle_lock(&mut self, atom_opt: Option<u32>, wrapped_centroid: Option<[f32; 3]>) -> bool {
        if self.target_atom.is_some() {
            self.target_atom = None;
            self.last_wrapped_centroid = None;
            self.trail.clear();
            false
        } else if let (Some(atom), Some(c)) = (atom_opt, wrapped_centroid) {
            self.target_atom = Some(atom);
            self.last_wrapped_centroid = Some(c);
            self.unwrapped_centroid = c;
            self.trail.clear();
            self.trail.push_back(c);
            true
        } else {
            false
        }
    }

    /// Update rider centroid using `min_image_delta` so crossing a PBC boundary never teleports camera.
    /// Returns the displacement delta `[dx, dy, dz]` to add to the camera.
    pub fn update(&mut self, wrapped_centroid: [f32; 3], cell: Option<&UnitCell>) -> [f32; 3] {
        let Some(_) = self.target_atom else {
            return [0.0, 0.0, 0.0];
        };
        let Some(prev) = self.last_wrapped_centroid else {
            self.last_wrapped_centroid = Some(wrapped_centroid);
            self.unwrapped_centroid = wrapped_centroid;
            self.trail.push_back(wrapped_centroid);
            return [0.0, 0.0, 0.0];
        };
        let delta = molnova_render::fast_path::min_image_delta(prev, wrapped_centroid, cell);
        self.last_wrapped_centroid = Some(wrapped_centroid);
        self.unwrapped_centroid[0] += delta[0];
        self.unwrapped_centroid[1] += delta[1];
        self.unwrapped_centroid[2] += delta[2];

        // Skip trail jump if raw jump exceeds half the shortest box dimension.
        let half_box = cell.and_then(|c| {
            let m = c.a.min(c.b).min(c.c);
            if m.is_finite() && m > 0.1 { Some((m * 0.5) as f32) } else { None }
        });
        let raw_dist = ((wrapped_centroid[0] - prev[0]).powi(2)
            + (wrapped_centroid[1] - prev[1]).powi(2)
            + (wrapped_centroid[2] - prev[2]).powi(2))
        .sqrt();
        if half_box.is_some_and(|hb| raw_dist > hb) {
            self.trail.clear();
        }
        if self.trail.len() >= RIDER_TRAIL_LEN {
            self.trail.pop_front();
        }
        self.trail.push_back(wrapped_centroid);
        delta
    }
}

/// Build GPU per-atom feature bitmask from real `OscLabels` / `PiStackingReport` when available,
/// otherwise fall back cleanly to the lightweight heuristic conjugated-core tagger.
/// Returns `(masks, used_real_osc_mask)`.
pub fn build_osc_or_heuristic_feature_bitmask(
    mol: &Molecule,
    core_mask: &[bool],
    osc_labels: Option<&molnova_science::osc::OscLabels>,
    pi_report: Option<&molnova_science::osc::PiStackingReport>,
) -> (Vec<u32>, bool) {
    use molnova_render::fast_path::feature_bits;
    use molnova_science::osc::OscComponentType;

    let Some(labels) = osc_labels else {
        return (build_feature_bitmask(mol, core_mask), false);
    };

    let n = mol.atoms.len();
    let mut out = vec![0u32; n];
    for (i, slot) in out.iter_mut().enumerate().take(n) {
        let mut bits = 0u32;
        if core_mask.get(i).copied().unwrap_or(false) {
            bits |= feature_bits::CONJUGATED_CORE;
        }
        match labels.atom_labels.get(i).copied().unwrap_or(OscComponentType::Unknown) {
            OscComponentType::Donor => bits |= feature_bits::DONOR,
            OscComponentType::Acceptor => bits |= feature_bits::ACCEPTOR,
            OscComponentType::Solvent => bits |= feature_bits::SIDECHAIN_OR_SOLVENT,
            OscComponentType::Unknown => {
                if !core_mask.get(i).copied().unwrap_or(false) {
                    bits |= feature_bits::SIDECHAIN_OR_SOLVENT;
                }
            }
        }
        *slot = bits;
    }

    // Mark Donor/Acceptor conjugated-core atoms within 5.0 Å of an opposite-role core atom
    // as `INTERFACE_DIMER` so `[F9]` visibly highlights real D-A interface dimer regions.
    let has_dimer_signal = pi_report.is_some_and(|p| !p.stacking_pairs.is_empty());
    let donor_cores: Vec<usize> = (0..n)
        .filter(|&i| (out[i] & feature_bits::DONOR) != 0 && (out[i] & feature_bits::CONJUGATED_CORE) != 0)
        .collect();
    let acceptor_cores: Vec<usize> = (0..n)
        .filter(|&i| (out[i] & feature_bits::ACCEPTOR) != 0 && (out[i] & feature_bits::CONJUGATED_CORE) != 0)
        .collect();
    if has_dimer_signal || (!donor_cores.is_empty() && !acceptor_cores.is_empty()) {
        let cutoff2 = 5.0f64 * 5.0f64;
        for &di in &donor_cores {
            let pd = [
                mol.atoms.positions[di * 3],
                mol.atoms.positions[di * 3 + 1],
                mol.atoms.positions[di * 3 + 2],
            ];
            for &ai in &acceptor_cores {
                let pa = [
                    mol.atoms.positions[ai * 3],
                    mol.atoms.positions[ai * 3 + 1],
                    mol.atoms.positions[ai * 3 + 2],
                ];
                let d2 = (pd[0] - pa[0]).powi(2) + (pd[1] - pa[1]).powi(2) + (pd[2] - pa[2]).powi(2);
                if d2 <= cutoff2 {
                    out[di] |= feature_bits::INTERFACE_DIMER;
                    out[ai] |= feature_bits::INTERFACE_DIMER;
                }
            }
        }
    }

    (out, true)
}

/// Compute a live microenvironment card for a ray-picked atom.
pub fn compute_micro_env_card(
    mol: &Molecule,
    atom_id: u32,
    osc_labels: Option<&molnova_science::osc::OscLabels>,
    pi_report: Option<&molnova_science::osc::PiStackingReport>,
    prev_positions: Option<&[[f32; 3]]>,
    cell: Option<&UnitCell>,
) -> MicroEnvCard {
    use molnova_science::osc::OscComponentType;

    let idx = atom_id as usize;
    let residue_name = mol
        .atoms
        .residue_indices
        .get(idx)
        .copied()
        .filter(|&r| r >= 0)
        .and_then(|r| mol.residues.get(r))
        .map(|r| r.res_name.clone())
        .unwrap_or_else(|| "UNK".to_string());

    let role_label = if let Some(labels) = osc_labels {
        match labels.atom_labels.get(idx).copied().unwrap_or(OscComponentType::Unknown) {
            OscComponentType::Donor => "Donor (OSC)",
            OscComponentType::Acceptor => "Acceptor (OSC)",
            OscComponentType::Solvent => "Solvent / Add.",
            OscComponentType::Unknown => "Unclassified",
        }
    } else {
        let upper = residue_name.to_ascii_uppercase();
        if upper.starts_with("DON") || upper == "DO" || upper.contains("PM6") || upper.contains("D18") {
            "Donor (Heuristic)"
        } else if upper.starts_with("ACC") || upper == "AC" || upper.contains("Y6") || upper.contains("ITIC") {
            "Acceptor (Heuristic)"
        } else {
            "Molecule (Heuristic)"
        }
    };

    let (tilt_deg, orientation_label, nearest_dimer_dist, nearest_dimer_slip) =
        if let Some(pi) = pi_report {
            if let Some(best) = pi
                .stacking_pairs
                .iter()
                .min_by(|a, b| a.face_distance.total_cmp(&b.face_distance))
            {
                let tilt = best.angle_degrees as f32;
                let orient = if tilt < 30.0 {
                    "Face-on"
                } else if tilt > 60.0 {
                    "Edge-on"
                } else {
                    "Tilted"
                };
                (
                    Some(tilt),
                    orient,
                    Some(best.face_distance as f32),
                    Some(best.lateral_offset as f32),
                )
            } else {
                (None, "—", None, None)
            }
        } else {
            (None, "—", None, None)
        };

    let speed_ang_per_frame = if let Some(prev) = prev_positions
        && idx < prev.len()
        && idx * 3 + 2 < mol.atoms.positions.len()
    {
        let cur = [
            mol.atoms.positions[idx * 3] as f32,
            mol.atoms.positions[idx * 3 + 1] as f32,
            mol.atoms.positions[idx * 3 + 2] as f32,
        ];
        let d = molnova_render::fast_path::min_image_delta(prev[idx], cur, cell);
        Some((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
    } else {
        None
    };

    MicroEnvCard {
        atom_id,
        residue_name,
        role_label,
        tilt_deg,
        orientation_label,
        planarity_rms: None,
        nearest_dimer_dist,
        nearest_dimer_slip,
        speed_ang_per_frame,
    }
}

/// Draw Explorer Mode HUD overlays: center crosshair, bottom-right microenvironment card,
/// top-right 3D Box Mini-Map, and projected 30-frame Molecule Rider trail.
/// Build initial `BondInstance` list and `(atom_a, atom_b, shift_a, shift_b)` pairs
/// for `DynamicFrameUploadMap` so bonds move smoothly with atoms during trajectory
/// playback, IMD streaming, and Toy Sandbox stepping (with PBC stretch guarding).
pub type FastPathBondData = (
    Vec<molnova_render::bonds::BondInstance>,
    Vec<(u32, u32, [i8; 3], [i8; 3])>,
);

pub fn build_fast_path_bonds(
    mol: &Molecule,
    bond_radius: f32,
) -> FastPathBondData {
    let m = mol.bonds.len();
    let n = mol.atoms.len();
    let mut instances = Vec::with_capacity(m);
    let mut pairs = Vec::with_capacity(m);
    for idx in 0..m {
        let a = mol.bonds.atom_a[idx].0 as usize;
        let b = mol.bonds.atom_b[idx].0 as usize;
        if a >= n || b >= n {
            continue;
        }
        let p0 = [
            mol.atoms.positions[a * 3] as f32,
            mol.atoms.positions[a * 3 + 1] as f32,
            mol.atoms.positions[a * 3 + 2] as f32,
        ];
        let p1 = [
            mol.atoms.positions[b * 3] as f32,
            mol.atoms.positions[b * 3 + 1] as f32,
            mol.atoms.positions[b * 3 + 2] as f32,
        ];
        let c0 = molnova_render::gpu_types::GpuAtom::element_color(mol.atoms.elements[a].0);
        let c1 = molnova_render::gpu_types::GpuAtom::element_color(mol.atoms.elements[b].0);
        instances.push(molnova_render::bonds::BondInstance {
            p0,
            radius: bond_radius,
            p1,
            flags: 0,
            color0: [c0[0], c0[1], c0[2], 1.0],
            color1: [c1[0], c1[1], c1[2], 1.0],
        });
        pairs.push((a as u32, b as u32, [0, 0, 0], [0, 0, 0]));
    }
    (instances, pairs)
}

pub use crate::explorer_hud::draw_explorer_hud;

