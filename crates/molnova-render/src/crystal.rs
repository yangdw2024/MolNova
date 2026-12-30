//! Crystallographic Geometry Builders — Coordination Polyhedra & Miller Planes `(hkl)` (`v4.3.8`).
//!
//! Pure-Rust, zero-dependency geometry generators producing `CpuVolumeMesh` output compatible
//! with both the real-time WBOIT rasterizer and the WGSL `@compute` BVH path tracer.

use crate::volume::{CpuVolumeMesh, VolumeMeshVertex};
use molnova_core::molecule::{Molecule, UnitCell};

/// Configuration for building coordination polyhedra around metal/cation centers.
#[derive(Debug, Clone, PartialEq)]
pub struct PolyhedronConfig {
    /// Center element symbols (e.g. `["Mg", "Al", "Fe", "Ti", "Pb"]`). Empty = skip all.
    pub center_elements: Vec<String>,
    /// Coordinating ligand element symbols (e.g. `["O", "N", "F", "Cl", "S", "I"]`).
    pub ligand_elements: Vec<String>,
    /// Maximum center–ligand bond distance in Å (e.g. `2.6` for oxides, `3.4` for halide perovskites).
    pub max_bond_ang: f64,
    /// Minimum neighbor count required to form a closed polyhedron (default `4`).
    pub min_coordination: usize,
    /// Translucent face RGBA (linear RGB + alpha).
    pub face_color_rgba: [f32; 4],
}

impl Default for PolyhedronConfig {
    fn default() -> Self {
        Self {
            center_elements: vec!["Fe".into(), "Mg".into(), "Al".into(), "Ti".into(), "Pb".into()],
            ligand_elements: vec!["O".into(), "N".into(), "F".into(), "Cl".into(), "Br".into(), "I".into(), "S".into()],
            max_bond_ang: 2.8,
            min_coordination: 4,
            face_color_rgba: [0.22, 0.58, 0.92, 0.55],
        }
    }
}

#[inline]
fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn len3(v: [f64; 3]) -> f64 {
    dot3(v, v).sqrt()
}

/// Shift `target` to the minimum-image position nearest to `center` under `cell`.
/// Supports both orthogonal and triclinic boxes using row-vector basis `[v1, v2, v3]`.
#[inline]
fn min_image_pos(center: [f64; 3], target: [f64; 3], cell: Option<&UnitCell>) -> [f64; 3] {
    let Some(c) = cell else {
        return target;
    };
    let [v1, v2, v3] = c.matrix_angstrom;
    let dx = target[0] - center[0];
    let dy = target[1] - center[1];
    let dz = target[2] - center[2];
    let is_ortho = v1[1].abs() < 1e-6
        && v1[2].abs() < 1e-6
        && v2[0].abs() < 1e-6
        && v2[2].abs() < 1e-6
        && v3[0].abs() < 1e-6
        && v3[1].abs() < 1e-6;
    if is_ortho {
        let wx = if v1[0] > 1e-5 { dx - (dx / v1[0]).round() * v1[0] } else { dx };
        let wy = if v2[1] > 1e-5 { dy - (dy / v2[1]).round() * v2[1] } else { dy };
        let wz = if v3[2] > 1e-5 { dz - (dz / v3[2]).round() * v3[2] } else { dz };
        return [center[0] + wx, center[1] + wy, center[2] + wz];
    }
    // Columns of lattice matrix A are v1, v2, v3; solve A * f = d via scalar triple products.
    let c23 = cross3(v2, v3);
    let det = dot3(v1, c23);
    if det.abs() < 1e-9 {
        return target;
    }
    let inv_det = 1.0 / det;
    let c31 = cross3(v3, v1);
    let c12 = cross3(v1, v2);
    let d = [dx, dy, dz];
    let fu = dot3(d, c23) * inv_det;
    let fv = dot3(d, c31) * inv_det;
    let fw = dot3(d, c12) * inv_det;
    let wu = fu - fu.round();
    let wv = fv - fv.round();
    let ww = fw - fw.round();
    [
        center[0] + wu * v1[0] + wv * v2[0] + ww * v3[0],
        center[1] + wu * v1[1] + wv * v2[1] + ww * v3[1],
        center[2] + wu * v1[2] + wv * v2[2] + ww * v3[2],
    ]
}

/// Build convex coordination polyhedron triangular faces for a single center + neighbor shell.
/// Uses exact half-space verification (`O(k^4)` for small coordination shells `k <= 24`).
fn append_convex_polyhedron(
    center: [f64; 3],
    neighbors: &[[f64; 3]],
    color: [f32; 4],
    vertices: &mut Vec<VolumeMeshVertex>,
    indices: &mut Vec<u32>,
) -> usize {
    let k = neighbors.len().min(24);
    if k < 4 {
        return 0;
    }
    let eps = 1e-4;
    let mut added_faces = 0usize;

    for i in 0..k {
        for j in (i + 1)..k {
            for m in (j + 1)..k {
                let p0 = neighbors[i];
                let p1 = neighbors[j];
                let p2 = neighbors[m];
                let raw_n = cross3(sub3(p1, p0), sub3(p2, p0));
                let n_len = len3(raw_n);
                if n_len < 1e-6 {
                    continue;
                }
                let mut n = [raw_n[0] / n_len, raw_n[1] / n_len, raw_n[2] / n_len];
                // Ensure outward orientation away from the center atom.
                let mut flip = false;
                if dot3(n, sub3(p0, center)) < 0.0 {
                    n = [-n[0], -n[1], -n[2]];
                    flip = true;
                }
                // Reject interior triples: every other vertex must lie on or behind this face plane.
                let mut is_hull_face = true;
                for (q_idx, &pq) in neighbors[..k].iter().enumerate() {
                    if q_idx == i || q_idx == j || q_idx == m {
                        continue;
                    }
                    if dot3(n, sub3(pq, p0)) > eps {
                        is_hull_face = false;
                        break;
                    }
                }
                if !is_hull_face {
                    continue;
                }
                // Canonical deduplication for coplanar quads (keep triangles whose normal points outward).
                let base = vertices.len() as u32;
                let nf = [n[0] as f32, n[1] as f32, n[2] as f32];
                let (va, vb, vc) = if flip { (p0, p2, p1) } else { (p0, p1, p2) };
                for p in [va, vb, vc] {
                    vertices.push(VolumeMeshVertex {
                        position: [p[0] as f32, p[1] as f32, p[2] as f32],
                        normal: nf,
                        color,
                    });
                }
                indices.extend_from_slice(&[base, base + 1, base + 2]);
                added_faces += 1;
            }
        }
    }
    added_faces
}

/// Generate crystallographic coordination polyhedra for all matching center atoms in `mol`.
pub fn build_coordination_polyhedra(mol: &Molecule, cfg: &PolyhedronConfig) -> CpuVolumeMesh {
    let n = mol.atoms.len();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let max_d2 = cfg.max_bond_ang * cfg.max_bond_ang;

    let pos_at = |idx: usize| -> [f64; 3] {
        [
            mol.atoms.positions[idx * 3],
            mol.atoms.positions[idx * 3 + 1],
            mol.atoms.positions[idx * 3 + 2],
        ]
    };

    for i in 0..n {
        let sym = mol.atoms.elements[i].element().symbol;
        if !cfg
            .center_elements
            .iter()
            .any(|c| c.eq_ignore_ascii_case(sym))
        {
            continue;
        }
        let center = pos_at(i);
        let mut neighbors = Vec::new();
        for (j, elem) in mol.atoms.elements.iter().enumerate().take(n) {
            if j == i {
                continue;
            }
            let lsym = elem.element().symbol;
            if !cfg
                .ligand_elements
                .iter()
                .any(|l| l.eq_ignore_ascii_case(lsym))
            {
                continue;
            }
            let pj = min_image_pos(center, pos_at(j), mol.cell.as_ref());
            let d = sub3(pj, center);
            let d2 = dot3(d, d);
            if d2 > 1e-4 && d2 <= max_d2 {
                neighbors.push(pj);
            }
        }
        if neighbors.len() >= cfg.min_coordination {
            append_convex_polyhedron(center, &neighbors, cfg.face_color_rgba, &mut vertices, &mut indices);
        }
    }

    CpuVolumeMesh { vertices, indices }
}

/// Convert fractional unit-cell coordinates `(u, v, w)` to Cartesian Å using `UnitCell`.
fn fractional_to_cartesian(cell: &UnitCell, u: f64, v: f64, w: f64) -> [f64; 3] {
    let [v1, v2, v3] = cell.matrix_angstrom;
    [
        u * v1[0] + v * v2[0] + w * v3[0],
        u * v1[1] + v * v2[1] + w * v3[1],
        u * v1[2] + v * v2[2] + w * v3[2],
    ]
}

/// Build a crystallographic Miller plane `(h k l)` clipped cleanly inside the unit cell `[0, 1]^3`.
///
/// The plane satisfies `h * u + k * v + l * w = d_offset` in fractional coordinates.
/// Returns `None` if `(h, k, l) == (0, 0, 0)` or if the plane does not intersect the cell.
pub fn build_miller_plane_mesh(
    cell: &UnitCell,
    h: i32,
    k: i32,
    l: i32,
    d_offset: f64,
    color_rgba: [f32; 4],
) -> Option<CpuVolumeMesh> {
    if h == 0 && k == 0 && l == 0 {
        return None;
    }
    let hf = h as f64;
    let kf = k as f64;
    let lf = l as f64;
    let coeff = [hf, kf, lf];

    // 12 edges of the unit cube [0, 1]^3
    const CORNERS: [[f64; 3]; 8] = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [1.0, 1.0, 1.0],
        [0.0, 1.0, 1.0],
    ];
    const EDGES: [(usize, usize); 12] = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];

    let mut pts_frac: Vec<[f64; 3]> = Vec::new();
    let eps = 1e-8;
    for &(a_idx, b_idx) in &EDGES {
        let a = CORNERS[a_idx];
        let b = CORNERS[b_idx];
        let fa = dot3(coeff, a) - d_offset;
        let fb = dot3(coeff, b) - d_offset;
        let denom = fb - fa;
        if denom.abs() < eps {
            continue;
        }
        let t = -fa / denom;
        if (-eps..=(1.0 + eps)).contains(&t) {
            let tc = t.clamp(0.0, 1.0);
            let p = [
                a[0] + (b[0] - a[0]) * tc,
                a[1] + (b[1] - a[1]) * tc,
                a[2] + (b[2] - a[2]) * tc,
            ];
            if !pts_frac
                .iter()
                .any(|q| len3(sub3(*q, p)) < 1e-5)
            {
                pts_frac.push(p);
            }
        }
    }

    if pts_frac.len() < 3 {
        return None;
    }

    let pts_cart: Vec<[f64; 3]> = pts_frac
        .iter()
        .map(|p| fractional_to_cartesian(cell, p[0], p[1], p[2]))
        .collect();

    // Compute centroid and plane normal in Cartesian space
    let inv = 1.0 / pts_cart.len() as f64;
    let centroid = [
        pts_cart.iter().map(|p| p[0]).sum::<f64>() * inv,
        pts_cart.iter().map(|p| p[1]).sum::<f64>() * inv,
        pts_cart.iter().map(|p| p[2]).sum::<f64>() * inv,
    ];
    let raw_n = cross3(sub3(pts_cart[1], pts_cart[0]), sub3(pts_cart[2], pts_cart[0]));
    let n_len = len3(raw_n);
    if n_len < 1e-7 {
        return None;
    }
    let normal = [raw_n[0] / n_len, raw_n[1] / n_len, raw_n[2] / n_len];

    // Construct an orthonormal basis (u_axis, v_axis) in the plane and sort vertices radially.
    let ref_v = sub3(pts_cart[0], centroid);
    let ref_len = len3(ref_v);
    let u_axis = [ref_v[0] / ref_len, ref_v[1] / ref_len, ref_v[2] / ref_len];
    let v_axis = cross3(normal, u_axis);

    let mut ordered: Vec<([f64; 3], f64)> = pts_cart
        .into_iter()
        .map(|p| {
            let d = sub3(p, centroid);
            let angle = dot3(d, v_axis).atan2(dot3(d, u_axis));
            (p, angle)
        })
        .collect();
    ordered.sort_by(|a, b| a.1.total_cmp(&b.1));

    let nf = [normal[0] as f32, normal[1] as f32, normal[2] as f32];
    let mut vertices = Vec::with_capacity(ordered.len() * 2);
    let mut indices = Vec::new();
    for (p, _) in &ordered {
        vertices.push(VolumeMeshVertex {
            position: [p[0] as f32, p[1] as f32, p[2] as f32],
            normal: nf,
            color: color_rgba,
        });
    }
    for i in 1..(ordered.len() - 1) {
        indices.extend_from_slice(&[0u32, i as u32, (i + 1) as u32]);
    }

    Some(CpuVolumeMesh { vertices, indices })
}

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::ElementIndex;

    #[test]
    fn octahedron_coordination_polyhedron_generates_8_outward_faces() {
        let mut mol = Molecule::new();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "OCT");
        let push = |m: &mut Molecule, z: u8, name: &str, p: [f64; 3]| {
            let nm = m.atom_names.intern(name);
            m.atoms.positions.extend_from_slice(&p);
            m.atoms.elements.push(ElementIndex(z));
            m.atoms.name_indices.push(nm);
            m.atoms.residue_indices.push(rs);
            m.atoms.chain_indices.push(ch);
        };
        push(&mut mol, 26, "FE", [0.0, 0.0, 0.0]);
        for (idx, p) in [
            [2.0, 0.0, 0.0],
            [-2.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.0, -2.0, 0.0],
            [0.0, 0.0, 2.0],
            [0.0, 0.0, -2.0],
        ]
        .iter()
        .enumerate()
        {
            push(&mut mol, 8, &format!("O{idx}"), *p);
        }

        let mesh = build_coordination_polyhedra(&mol, &PolyhedronConfig::default());
        assert_eq!(mesh.indices.len() / 3, 8, "octahedron must have 8 faces");
        // Verify outward normals: dot(normal, vertex) > 0 for every face.
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v = &mesh.vertices[tri[0] as usize];
            let dot = v.position[0] * v.normal[0]
                + v.position[1] * v.normal[1]
                + v.position[2] * v.normal[2];
            assert!(dot > 0.5, "expected outward normal, got dot={dot}");
        }
    }

    #[test]
    fn miller_plane_100_and_111_clip_unit_cell_cleanly() {
        let cell = UnitCell::from_pdb_cryst1(5.0, 5.0, 5.0, 90.0, 90.0, 90.0).expect("cubic cell");
        assert!(build_miller_plane_mesh(&cell, 0, 0, 0, 0.5, [1.0, 0.0, 0.0, 0.5]).is_none());

        let m100 = build_miller_plane_mesh(&cell, 1, 0, 0, 0.5, [0.2, 0.8, 1.0, 0.5])
            .expect("(100) plane");
        assert_eq!(m100.vertices.len(), 4);
        assert_eq!(m100.indices.len(), 6);
        for v in &m100.vertices {
            assert!((v.position[0] - 2.5).abs() < 1e-4);
        }

        let m111 = build_miller_plane_mesh(&cell, 1, 1, 1, 1.0, [1.0, 0.4, 0.2, 0.5])
            .expect("(111) plane");
        assert_eq!(m111.vertices.len(), 3);
        assert_eq!(m111.indices.len(), 3);
    }

    #[test]
    fn boundary_octahedron_finds_all_6_ligands_across_pbc() {
        let mut mol = Molecule::new();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "PBC");
        mol.cell = Some(
            UnitCell::from_pdb_cryst1(10.0, 10.0, 10.0, 90.0, 90.0, 90.0).expect("cubic cell"),
        );
        let push = |m: &mut Molecule, z: u8, name: &str, p: [f64; 3]| {
            let nm = m.atom_names.intern(name);
            m.atoms.positions.extend_from_slice(&p);
            m.atoms.elements.push(ElementIndex(z));
            m.atoms.name_indices.push(nm);
            m.atoms.residue_indices.push(rs);
            m.atoms.chain_indices.push(ch);
        };
        let center = [0.1, 0.1, 0.1];
        push(&mut mol, 26, "FE", center);
        for (idx, p) in [
            [2.1, 0.1, 0.1],
            [8.1, 0.1, 0.1],
            [0.1, 2.1, 0.1],
            [0.1, 8.1, 0.1],
            [0.1, 0.1, 2.1],
            [0.1, 0.1, 8.1],
        ]
        .iter()
        .enumerate()
        {
            push(&mut mol, 8, &format!("O{idx}"), *p);
        }

        let mesh = build_coordination_polyhedra(&mol, &PolyhedronConfig::default());
        assert_eq!(
            mesh.indices.len() / 3,
            8,
            "boundary octahedron must recover all 6 PBC ligands and emit 8 faces"
        );
        for v in &mesh.vertices {
            let dx = v.position[0] as f64 - center[0];
            let dy = v.position[1] as f64 - center[1];
            let dz = v.position[2] as f64 - center[2];
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();
            assert!(
                dist < 2.05,
                "vertex must lie in minimum-image shell around center, got dist={dist}"
            );
        }
    }

    #[test]
    fn triclinic_boundary_octahedron_wraps_across_skewed_cell() {
        let mut mol = Molecule::new();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "TRI");
        let cell =
            UnitCell::from_pdb_cryst1(10.0, 10.0, 10.0, 90.0, 90.0, 120.0).expect("triclinic cell");
        let [v1, v2, v3] = cell.matrix_angstrom;
        mol.cell = Some(cell);
        let push = |m: &mut Molecule, z: u8, name: &str, p: [f64; 3]| {
            let nm = m.atom_names.intern(name);
            m.atoms.positions.extend_from_slice(&p);
            m.atoms.elements.push(ElementIndex(z));
            m.atoms.name_indices.push(nm);
            m.atoms.residue_indices.push(rs);
            m.atoms.chain_indices.push(ch);
        };
        let center = [0.1, 0.1, 0.1];
        push(&mut mol, 26, "FE", center);
        let offsets = [
            [2.0, 0.0, 0.0],
            [-2.0, 0.0, 0.0],
            [0.0, 2.0, 0.0],
            [0.0, -2.0, 0.0],
            [0.0, 0.0, 2.0],
            [0.0, 0.0, -2.0],
        ];
        let det = dot3(v1, cross3(v2, v3));
        let c23 = cross3(v2, v3);
        let c31 = cross3(v3, v1);
        let c12 = cross3(v1, v2);
        for (idx, off) in offsets.iter().enumerate() {
            let p = [center[0] + off[0], center[1] + off[1], center[2] + off[2]];
            let fu = (dot3(p, c23) / det).rem_euclid(1.0);
            let fv = (dot3(p, c31) / det).rem_euclid(1.0);
            let fw = (dot3(p, c12) / det).rem_euclid(1.0);
            let wrapped = [
                fu * v1[0] + fv * v2[0] + fw * v3[0],
                fu * v1[1] + fv * v2[1] + fw * v3[1],
                fu * v1[2] + fv * v2[2] + fw * v3[2],
            ];
            push(&mut mol, 8, &format!("O{idx}"), wrapped);
        }

        let mesh = build_coordination_polyhedra(&mol, &PolyhedronConfig::default());
        assert_eq!(mesh.indices.len() / 3, 8, "triclinic boundary octahedron must emit 8 faces");
        for v in &mesh.vertices {
            let dx = v.position[0] as f64 - center[0];
            let dy = v.position[1] as f64 - center[1];
            let dz = v.position[2] as f64 - center[2];
            let dist = (dx * dx + dy * dy + dz * dz).sqrt();
            assert!(dist < 2.05, "triclinic vertex out of shell: dist={dist}");
        }
    }
}
