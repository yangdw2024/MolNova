//! Publication image encoders (lossless 300/600 DPI TIFF), vector SVG,
//! molecular/QC formatters (PDB/GRO/XYZ/MOL/GJF/ORCA), 3D meshes (OBJ/STL),
//! SI tables, and self-contained offline 3D HTML export.

use crate::export_studio::ExportStudioState;
use molnova_core::molecule::Molecule;
use molnova_render::camera::Camera;
use molnova_render::colors::element_color_and_vdw_radius;
use std::collections::BTreeMap;
use std::path::Path;

pub(crate) fn sanitize_stem(name: &str) -> String {
    let base = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("molnova_export");
    let clean: String = base
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "molnova_export".to_string()
    } else {
        clean
    }
}

/// 纯 Rust 无损 Baseline TIFF 6.0 编码器（写入精确 XResolution/YResolution 300/600 DPI 标签，兼容所有出版与期刊系统）
pub fn encode_rgba8_tiff(rgba: &[u8], width: u32, height: u32, dpi: u32) -> Result<Vec<u8>, String> {
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| "TIFF image dimensions overflow".to_string())?;
    if rgba.len() != expected {
        return Err(format!(
            "TIFF buffer size mismatch: got {}, expected {expected}",
            rgba.len()
        ));
    }

    let dpi = dpi.max(72);
    // Header (8) + IFD count (2) + 13 entries * 12 (156) + next IFD (4) = 170
    // Extra values: BitsPerSample (8 bytes @ 170), XRes (8 bytes @ 178), YRes (8 bytes @ 186) => Pixel data starts @ 194
    let bps_offset = 170u32;
    let xres_offset = 178u32;
    let yres_offset = 186u32;
    let pixel_offset = 194u32;

    let mut out = Vec::with_capacity(pixel_offset as usize + rgba.len());
    // Little-endian TIFF header ("II", 42, IFD offset = 8)
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    out.extend_from_slice(&8u32.to_le_bytes());

    let push_entry = |buf: &mut Vec<u8>, tag: u16, ty: u16, count: u32, val: u32| {
        buf.extend_from_slice(&tag.to_le_bytes());
        buf.extend_from_slice(&ty.to_le_bytes());
        buf.extend_from_slice(&count.to_le_bytes());
        buf.extend_from_slice(&val.to_le_bytes());
    };

    out.extend_from_slice(&13u16.to_le_bytes());
    push_entry(&mut out, 256, 4, 1, width); // ImageWidth
    push_entry(&mut out, 257, 4, 1, height); // ImageLength
    push_entry(&mut out, 258, 3, 4, bps_offset); // BitsPerSample = [8,8,8,8]
    push_entry(&mut out, 259, 3, 1, 1); // Compression = None
    push_entry(&mut out, 262, 3, 1, 2); // PhotometricInterpretation = RGB
    push_entry(&mut out, 273, 4, 1, pixel_offset); // StripOffsets
    push_entry(&mut out, 277, 3, 1, 4); // SamplesPerPixel = 4 (RGBA)
    push_entry(&mut out, 278, 4, 1, height); // RowsPerStrip
    push_entry(&mut out, 279, 4, 1, rgba.len() as u32); // StripByteCounts
    push_entry(&mut out, 282, 5, 1, xres_offset); // XResolution
    push_entry(&mut out, 283, 5, 1, yres_offset); // YResolution
    push_entry(&mut out, 296, 3, 1, 2); // ResolutionUnit = Inch
    push_entry(&mut out, 338, 3, 1, 2); // ExtraSamples = Unassociated Alpha
    out.extend_from_slice(&0u32.to_le_bytes()); // Next IFD = 0

    // BitsPerSample [8, 8, 8, 8]
    for _ in 0..4 {
        out.extend_from_slice(&8u16.to_le_bytes());
    }
    // XResolution & YResolution (RATIONAL: dpi / 1)
    out.extend_from_slice(&dpi.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    out.extend_from_slice(&dpi.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());

    out.extend_from_slice(rgba);
    Ok(out)
}

/// 导出当前视角的 2D 矢量 SVG 图
pub fn format_molecule_svg(
    mol: &Molecule,
    indices: &[usize],
    camera: &Camera,
    width: u32,
    height: u32,
    transparent_bg: bool,
) -> String {
    let w = width.max(320) as f32;
    let h = height.max(240) as f32;
    let cap = indices.len().min(6000);
    let view = camera.view_matrix();

    let mut projected: Vec<(usize, f32, f32, f32, f32, [u8; 3])> = Vec::with_capacity(cap);
    let (mut min_x, mut max_x, mut min_y, mut max_y) =
        (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
    for &idx in indices.iter().take(cap) {
        let x = mol.atoms.positions[idx * 3] as f32;
        let y = mol.atoms.positions[idx * 3 + 1] as f32;
        let z = mol.atoms.positions[idx * 3 + 2] as f32;
        let vx = view[(0, 0)] * x + view[(0, 1)] * y + view[(0, 2)] * z + view[(0, 3)];
        let vy = view[(1, 0)] * x + view[(1, 1)] * y + view[(1, 2)] * z + view[(1, 3)];
        let vz = view[(2, 0)] * x + view[(2, 1)] * y + view[(2, 2)] * z + view[(2, 3)];
        min_x = min_x.min(vx);
        max_x = max_x.max(vx);
        min_y = min_y.min(vy);
        max_y = max_y.max(vy);
        let (col, r) = element_color_and_vdw_radius(mol.atoms.elements[idx].0);
        let rgb = [
            (col[0].clamp(0.0, 1.0) * 255.0) as u8,
            (col[1].clamp(0.0, 1.0) * 255.0) as u8,
            (col[2].clamp(0.0, 1.0) * 255.0) as u8,
        ];
        projected.push((idx, vx, vy, vz, r, rgb));
    }

    let span_x = (max_x - min_x).max(1.0);
    let span_y = (max_y - min_y).max(1.0);
    let scale = ((w * 0.84) / span_x).min((h * 0.84) / span_y);
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let to_svg = |vx: f32, vy: f32| -> (f32, f32) { (w * 0.5 + (vx - cx) * scale, h * 0.5 - (vy - cy) * scale) };

    let mut pos_map = std::collections::HashMap::with_capacity(projected.len());
    for &(idx, vx, vy, vz, _, _) in &projected {
        let (sx, sy) = to_svg(vx, vy);
        pos_map.insert(idx, (sx, sy, vz));
    }

    // Painter's algorithm: sort back-to-front by vz
    projected.sort_by(|a, b| a.3.partial_cmp(&b.3).unwrap_or(std::cmp::Ordering::Equal));

    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">\n",
        width, height, width, height
    );
    if !transparent_bg {
        out.push_str(&format!(
            "  <rect width=\"{}\" height=\"{}\" fill=\"#FFFFFF\"/>\n",
            width, height
        ));
    }
    // Bonds
    out.push_str("  <g stroke=\"#475569\" stroke-width=\"2.2\" stroke-linecap=\"round\">\n");
    for bi in 0..mol.bonds.len() {
        let a = mol.bonds.atom_a[bi].0 as usize;
        let b = mol.bonds.atom_b[bi].0 as usize;
        if let (Some(&(x1, y1, _)), Some(&(x2, y2, _))) = (pos_map.get(&a), pos_map.get(&b)) {
            out.push_str(&format!(
                "    <line x1=\"{x1:.2}\" y1=\"{y1:.2}\" x2=\"{x2:.2}\" y2=\"{y2:.2}\"/>\n"
            ));
        }
    }
    out.push_str("  </g>\n  <g stroke=\"#0F172A\" stroke-width=\"0.9\">\n");
    for &(_, vx, vy, _, vdw, rgb) in &projected {
        let (sx, sy) = to_svg(vx, vy);
        let r = (vdw * scale * 0.28).clamp(2.4, 22.0);
        out.push_str(&format!(
            "    <circle cx=\"{sx:.2}\" cy=\"{sy:.2}\" r=\"{r:.2}\" fill=\"#{:02X}{:02X}{:02X}\"/>\n",
            rgb[0], rgb[1], rgb[2]
        ));
    }
    out.push_str("  </g>\n</svg>\n");
    out
}

pub fn format_pdb(mol: &Molecule, indices: &[usize]) -> String {
    let mut out = String::new();
    out.push_str("REMARK   1 Exported by MolNova v4.2 Export Center\n");
    if let Some(ref cell) = mol.cell {
        out.push_str(&format!(
            "CRYST1{:9.3}{:9.3}{:9.3}{:7.2}{:7.2}{:7.2} P 1           1\n",
            cell.a, cell.b, cell.c, cell.alpha, cell.beta, cell.gamma
        ));
    }
    let mut old_to_new = std::collections::HashMap::with_capacity(indices.len());
    for (new_i, &old_i) in indices.iter().enumerate() {
        let serial = (new_i + 1) % 100000;
        old_to_new.insert(old_i, serial);
        let sym = mol.atoms.elements[old_i].element().symbol;
        let aname = mol
            .atoms
            .name_indices
            .get(old_i)
            .and_then(|&ni| mol.atom_names.get(ni))
            .filter(|s| !s.is_empty())
            .unwrap_or(sym);
        let ri = mol.atoms.residue_indices.get(old_i).copied().unwrap_or(-1);
        let (rname, rseq) = mol
            .residues
            .get(ri)
            .map(|r| (r.res_name.as_str(), r.res_seq.clamp(1, 9999)))
            .unwrap_or(("MOL", 1));
        let x = mol.atoms.positions[old_i * 3];
        let y = mol.atoms.positions[old_i * 3 + 1];
        let z = mol.atoms.positions[old_i * 3 + 2];
        out.push_str(&format!(
            "ATOM  {:5} {:<4} {:<3} A{:4}    {:8.3}{:8.3}{:8.3}  1.00  0.00          {:>2}\n",
            serial,
            &aname[..aname.len().min(4)],
            &rname[..rname.len().min(3)],
            rseq,
            x,
            y,
            z,
            sym
        ));
    }
    if indices.len() <= 99999 {
        let mut adj: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for bi in 0..mol.bonds.len() {
            let a = mol.bonds.atom_a[bi].0 as usize;
            let b = mol.bonds.atom_b[bi].0 as usize;
            if let (Some(&na), Some(&nb)) = (old_to_new.get(&a), old_to_new.get(&b)) {
                adj.entry(na).or_default().push(nb);
                adj.entry(nb).or_default().push(na);
            }
        }
        for (na, nbs) in adj {
            for chunk in nbs.chunks(4) {
                out.push_str(&format!("CONECT{:5}", na));
                for &nb in chunk {
                    out.push_str(&format!("{:5}", nb));
                }
                out.push('\n');
            }
        }
    }
    out.push_str("END\n");
    out
}

pub fn format_gro(mol: &Molecule, indices: &[usize], title: &str) -> String {
    let mut out = format!("{title} (MolNova v4.2)\n{:5}\n", indices.len());
    for (new_i, &old_i) in indices.iter().enumerate() {
        let sym = mol.atoms.elements[old_i].element().symbol;
        let aname = mol
            .atoms
            .name_indices
            .get(old_i)
            .and_then(|&ni| mol.atom_names.get(ni))
            .filter(|s| !s.is_empty())
            .unwrap_or(sym);
        let ri = mol.atoms.residue_indices.get(old_i).copied().unwrap_or(-1);
        let (rname, rseq) = mol
            .residues
            .get(ri)
            .map(|r| (r.res_name.as_str(), (r.res_seq.max(1)) % 100000))
            .unwrap_or(("MOL", 1));
        let x = mol.atoms.positions[old_i * 3] * 0.1;
        let y = mol.atoms.positions[old_i * 3 + 1] * 0.1;
        let z = mol.atoms.positions[old_i * 3 + 2] * 0.1;
        out.push_str(&format!(
            "{:5}{:<5}{:>5}{:5}{:8.3}{:8.3}{:8.3}\n",
            rseq,
            &rname[..rname.len().min(5)],
            &aname[..aname.len().min(5)],
            (new_i + 1) % 100000,
            x,
            y,
            z
        ));
    }
    if let Some(ref c) = mol.cell {
        out.push_str(&format!(
            "  {:10.5} {:10.5} {:10.5}\n",
            c.a * 0.1,
            c.b * 0.1,
            c.c * 0.1
        ));
    } else {
        out.push_str("  10.00000 10.00000 10.00000\n");
    }
    out
}

pub fn format_xyz(mol: &Molecule, indices: &[usize], extended: bool) -> String {
    let mut out = format!("{}\n", indices.len());
    if extended {
        if let Some(ref c) = mol.cell {
            out.push_str(&format!(
                "Lattice=\"{:.6} 0.0 0.0 0.0 {:.6} 0.0 0.0 0.0 {:.6}\" Properties=species:S:1:pos:R:3\n",
                c.a, c.b, c.c
            ));
        } else {
            out.push_str("Properties=species:S:1:pos:R:3\n");
        }
    } else {
        out.push_str("Exported by MolNova v4.2\n");
    }
    for &i in indices {
        let sym = mol.atoms.elements[i].element().symbol;
        out.push_str(&format!(
            "{:<3} {:14.8} {:14.8} {:14.8}\n",
            sym,
            mol.atoms.positions[i * 3],
            mol.atoms.positions[i * 3 + 1],
            mol.atoms.positions[i * 3 + 2]
        ));
    }
    out
}

pub fn format_mol_v2000(mol: &Molecule, indices: &[usize], title: &str) -> String {
    let cap = indices.len().min(999);
    let mut old_to_new = std::collections::HashMap::with_capacity(cap);
    for (ni, &oi) in indices.iter().take(cap).enumerate() {
        old_to_new.insert(oi, ni + 1);
    }
    let mut bonds = Vec::new();
    for bi in 0..mol.bonds.len() {
        let a = mol.bonds.atom_a[bi].0 as usize;
        let b = mol.bonds.atom_b[bi].0 as usize;
        if let (Some(&na), Some(&nb)) = (old_to_new.get(&a), old_to_new.get(&b)) {
            bonds.push((na, nb, 1u8));
            if bonds.len() >= 999 {
                break;
            }
        }
    }
    let mut out = format!(
        "{title}\n  MolNova v4.2\n\n{:3}{:3}  0  0  0  0  0  0  0  0999 V2000\n",
        cap,
        bonds.len()
    );
    for &oi in indices.iter().take(cap) {
        let sym = mol.atoms.elements[oi].element().symbol;
        out.push_str(&format!(
            "{:10.4}{:10.4}{:10.4} {:<3} 0  0  0  0  0  0  0  0  0  0  0  0\n",
            mol.atoms.positions[oi * 3],
            mol.atoms.positions[oi * 3 + 1],
            mol.atoms.positions[oi * 3 + 2],
            sym
        ));
    }
    for (na, nb, ord) in bonds {
        out.push_str(&format!("{:3}{:3}{:3}  0  0  0  0\n", na, nb, ord));
    }
    out.push_str("M  END\n");
    out
}

pub fn format_gaussian_gjf(
    mol: &Molecule,
    indices: &[usize],
    state: &ExportStudioState,
    title: &str,
) -> String {
    let mut out = format!(
        "%nprocshared={}\n%mem={}GB\n{}\n\n{title} (MolNova v4.2)\n\n{} {}\n",
        state.qc_nproc, state.qc_mem_gb, state.qc_route, state.qc_charge, state.qc_mult
    );
    for &i in indices {
        let sym = mol.atoms.elements[i].element().symbol;
        out.push_str(&format!(
            " {:<3} {:14.8} {:14.8} {:14.8}\n",
            sym,
            mol.atoms.positions[i * 3],
            mol.atoms.positions[i * 3 + 1],
            mol.atoms.positions[i * 3 + 2]
        ));
    }
    out.push('\n');
    out
}

pub fn format_orca_inp(mol: &Molecule, indices: &[usize], state: &ExportStudioState) -> String {
    let mut out = format!(
        "{}\n%pal nprocs {} end\n%maxcore {}\n* xyz {} {}\n",
        state.orca_header,
        state.qc_nproc,
        (state.qc_mem_gb * 1024 / state.qc_nproc.max(1)).max(512),
        state.qc_charge,
        state.qc_mult
    );
    for &i in indices {
        let sym = mol.atoms.elements[i].element().symbol;
        out.push_str(&format!(
            "  {:<3} {:14.8} {:14.8} {:14.8}\n",
            sym,
            mol.atoms.positions[i * 3],
            mol.atoms.positions[i * 3 + 1],
            mol.atoms.positions[i * 3 + 2]
        ));
    }
    out.push_str("*\n");
    out
}

fn octa_sphere_mesh(center: [f32; 3], radius: f32, subdiv: u8) -> (Vec<[f32; 3]>, Vec<[usize; 3]>) {
    let mut verts = vec![
        [1.0f32, 0.0, 0.0],
        [-1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, -1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 0.0, -1.0],
    ];
    let mut faces = vec![
        [0, 2, 4],
        [2, 1, 4],
        [1, 3, 4],
        [3, 0, 4],
        [2, 0, 5],
        [1, 2, 5],
        [3, 1, 5],
        [0, 3, 5],
    ];
    if subdiv >= 1 {
        let mut new_faces = Vec::with_capacity(faces.len() * 4);
        for [a, b, c] in faces {
            let mid = |u: [f32; 3], v: [f32; 3]| -> [f32; 3] {
                let m = [u[0] + v[0], u[1] + v[1], u[2] + v[2]];
                let l = (m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt().max(1e-6);
                [m[0] / l, m[1] / l, m[2] / l]
            };
            let ab = verts.len();
            verts.push(mid(verts[a], verts[b]));
            let bc = verts.len();
            verts.push(mid(verts[b], verts[c]));
            let ca = verts.len();
            verts.push(mid(verts[c], verts[a]));
            new_faces.push([a, ab, ca]);
            new_faces.push([b, bc, ab]);
            new_faces.push([c, ca, bc]);
            new_faces.push([ab, bc, ca]);
        }
        faces = new_faces;
    }
    for v in &mut verts {
        v[0] = center[0] + v[0] * radius;
        v[1] = center[1] + v[1] * radius;
        v[2] = center[2] + v[2] * radius;
    }
    (verts, faces)
}

fn bond_cylinder_mesh(a: [f32; 3], b: [f32; 3], radius: f32) -> (Vec<[f32; 3]>, Vec<[usize; 3]>) {
    let dir = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
    if len < 1e-4 {
        return (Vec::new(), Vec::new());
    }
    let uz = [dir[0] / len, dir[1] / len, dir[2] / len];
    let up = if uz[1].abs() < 0.9 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let ux = [
        up[1] * uz[2] - up[2] * uz[1],
        up[2] * uz[0] - up[0] * uz[2],
        up[0] * uz[1] - up[1] * uz[0],
    ];
    let uxl = (ux[0] * ux[0] + ux[1] * ux[1] + ux[2] * ux[2]).sqrt().max(1e-6);
    let ux = [ux[0] / uxl, ux[1] / uxl, ux[2] / uxl];
    let uy = [
        uz[1] * ux[2] - uz[2] * ux[1],
        uz[2] * ux[0] - uz[0] * ux[2],
        uz[0] * ux[1] - uz[1] * ux[0],
    ];
    let segs = 8usize;
    let mut verts = Vec::with_capacity(segs * 2);
    for k in 0..segs {
        let th = (k as f32) * std::f32::consts::TAU / (segs as f32);
        let (c, s) = (th.cos() * radius, th.sin() * radius);
        let ox = ux[0] * c + uy[0] * s;
        let oy = ux[1] * c + uy[1] * s;
        let oz = ux[2] * c + uy[2] * s;
        verts.push([a[0] + ox, a[1] + oy, a[2] + oz]);
        verts.push([b[0] + ox, b[1] + oy, b[2] + oz]);
    }
    let mut faces = Vec::with_capacity(segs * 2);
    for k in 0..segs {
        let kn = (k + 1) % segs;
        let a0 = k * 2;
        let b0 = k * 2 + 1;
        let a1 = kn * 2;
        let b1 = kn * 2 + 1;
        faces.push([a0, b0, b1]);
        faces.push([a0, b1, a1]);
    }
    (verts, faces)
}

pub fn format_mesh_obj(mol: &Molecule, indices: &[usize], subdiv: u8, include_bonds: bool) -> String {
    let mut out = String::from("# MolNova v4.2 3D Wavefront OBJ Mesh\n");
    let cap = indices.len().min(2500);
    let idx_set: std::collections::HashSet<usize> = indices.iter().take(cap).copied().collect();
    let mut v_offset = 1usize;
    for &i in indices.iter().take(cap) {
        let pos = [
            mol.atoms.positions[i * 3] as f32,
            mol.atoms.positions[i * 3 + 1] as f32,
            mol.atoms.positions[i * 3 + 2] as f32,
        ];
        let (_, r) = element_color_and_vdw_radius(mol.atoms.elements[i].0);
        let (vs, fs) = octa_sphere_mesh(pos, (r * 0.28).max(0.24), subdiv);
        out.push_str(&format!("g elem_{}\n", mol.atoms.elements[i].element().symbol));
        for v in &vs {
            out.push_str(&format!("v {:.4} {:.4} {:.4}\n", v[0], v[1], v[2]));
        }
        for f in &fs {
            out.push_str(&format!(
                "f {} {} {}\n",
                f[0] + v_offset,
                f[1] + v_offset,
                f[2] + v_offset
            ));
        }
        v_offset += vs.len();
    }
    if include_bonds {
        out.push_str("g bonds\n");
        for bi in 0..mol.bonds.len() {
            let a = mol.bonds.atom_a[bi].0 as usize;
            let b = mol.bonds.atom_b[bi].0 as usize;
            if idx_set.contains(&a) && idx_set.contains(&b) {
                let pa = [
                    mol.atoms.positions[a * 3] as f32,
                    mol.atoms.positions[a * 3 + 1] as f32,
                    mol.atoms.positions[a * 3 + 2] as f32,
                ];
                let pb = [
                    mol.atoms.positions[b * 3] as f32,
                    mol.atoms.positions[b * 3 + 1] as f32,
                    mol.atoms.positions[b * 3 + 2] as f32,
                ];
                let (vs, fs) = bond_cylinder_mesh(pa, pb, 0.14);
                for v in &vs {
                    out.push_str(&format!("v {:.4} {:.4} {:.4}\n", v[0], v[1], v[2]));
                }
                for f in &fs {
                    out.push_str(&format!(
                        "f {} {} {}\n",
                        f[0] + v_offset,
                        f[1] + v_offset,
                        f[2] + v_offset
                    ));
                }
                v_offset += vs.len();
            }
        }
    }
    out
}

pub fn format_mesh_stl(mol: &Molecule, indices: &[usize], subdiv: u8, include_bonds: bool) -> String {
    let mut out = String::from("solid MolNovaMesh\n");
    let cap = indices.len().min(2500);
    let idx_set: std::collections::HashSet<usize> = indices.iter().take(cap).copied().collect();
    let mut push_tris = |vs: &[[f32; 3]], fs: &[[usize; 3]]| {
        for &[i0, i1, i2] in fs {
            let (a, b, c) = (vs[i0], vs[i1], vs[i2]);
            out.push_str(&format!(
                "  facet normal 0 0 1\n    outer loop\n      vertex {:.4} {:.4} {:.4}\n      vertex {:.4} {:.4} {:.4}\n      vertex {:.4} {:.4} {:.4}\n    endloop\n  endfacet\n",
                a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]
            ));
        }
    };
    for &i in indices.iter().take(cap) {
        let pos = [
            mol.atoms.positions[i * 3] as f32,
            mol.atoms.positions[i * 3 + 1] as f32,
            mol.atoms.positions[i * 3 + 2] as f32,
        ];
        let (_, r) = element_color_and_vdw_radius(mol.atoms.elements[i].0);
        let (vs, fs) = octa_sphere_mesh(pos, (r * 0.28).max(0.24), subdiv);
        push_tris(&vs, &fs);
    }
    if include_bonds {
        for bi in 0..mol.bonds.len() {
            let a = mol.bonds.atom_a[bi].0 as usize;
            let b = mol.bonds.atom_b[bi].0 as usize;
            if idx_set.contains(&a) && idx_set.contains(&b) {
                let pa = [
                    mol.atoms.positions[a * 3] as f32,
                    mol.atoms.positions[a * 3 + 1] as f32,
                    mol.atoms.positions[a * 3 + 2] as f32,
                ];
                let pb = [
                    mol.atoms.positions[b * 3] as f32,
                    mol.atoms.positions[b * 3 + 1] as f32,
                    mol.atoms.positions[b * 3 + 2] as f32,
                ];
                let (vs, fs) = bond_cylinder_mesh(pa, pb, 0.14);
                push_tris(&vs, &fs);
            }
        }
    }
    out.push_str("endsolid MolNovaMesh\n");
    out
}

fn element_histogram(mol: &Molecule, indices: &[usize]) -> BTreeMap<&'static str, usize> {
    let mut map = BTreeMap::new();
    for &i in indices {
        *map.entry(mol.atoms.elements[i].element().symbol).or_insert(0) += 1;
    }
    map
}

pub fn format_summary_csv(mol: &Molecule, indices: &[usize], title: &str) -> String {
    let hist = element_histogram(mol, indices);
    let mut out = format!(
        "\u{feff}# MolNova v4.2 System Composition Summary\n# Molecule: {title}\n# ExportedAtoms: {}\nElement,Count,FractionPercent\n",
        indices.len()
    );
    let tot = indices.len().max(1) as f64;
    for (el, cnt) in hist {
        out.push_str(&format!("{el},{cnt},{:.3}\n", (cnt as f64 / tot) * 100.0));
    }
    out
}

pub fn format_summary_json(mol: &Molecule, indices: &[usize], title: &str) -> String {
    let hist = element_histogram(mol, indices);
    let payload = serde_json::json!({
        "generator": "MolNova v4.2 Export Center",
        "molecule": title,
        "exported_atoms": indices.len(),
        "total_bonds": mol.bonds.len(),
        "elements": hist,
    });
    serde_json::to_string_pretty(&payload).unwrap_or_default()
}

pub fn format_summary_latex(mol: &Molecule, indices: &[usize], title: &str) -> String {
    let hist = element_histogram(mol, indices);
    let tot = indices.len().max(1) as f64;
    let mut out = format!(
        "\\begin{{table}}[h]\n\\centering\n\\caption{{Composition summary of {title} ({} atoms)}}\n\\begin{{tabular}}{{lrr}}\n\\hline\nElement & Count & Fraction (\\%) \\\\\n\\hline\n",
        indices.len()
    );
    for (el, cnt) in hist {
        out.push_str(&format!("{el} & {cnt} & {:.2} \\\\\n", (cnt as f64 / tot) * 100.0));
    }
    out.push_str("\\hline\n\\end{tabular}\n\\end{table}\n");
    out
}

pub fn format_summary_markdown(mol: &Molecule, indices: &[usize], title: &str) -> String {
    let hist = element_histogram(mol, indices);
    let tot = indices.len().max(1) as f64;
    let mut out = format!(
        "# {title} — System Summary (MolNova v4.2)\n\n- **Exported Atoms**: {}\n- **Total Bonds**: {}\n\n| Element | Count | Fraction (%) |\n| :--- | ---: | ---: |\n",
        indices.len(),
        mol.bonds.len()
    );
    for (el, cnt) in hist {
        out.push_str(&format!("| {el} | {cnt} | {:.2}% |\n", (cnt as f64 / tot) * 100.0));
    }
    out
}

/// Export a self-contained, zero-external-URL, XSS-safe interactive 3D HTML viewer.
///
/// Security contract (Playbook §3.2.7):
/// - 0 external `http(s)://` links;
/// - Strict CSP: `default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'`;
/// - Molecule titles / labels are written strictly via `textContent` (never `innerHTML`).
pub fn format_offline_3d_html(mol: &Molecule, indices: &[usize], title: &str) -> String {
    let cap = indices.len().min(12_000);
    let mut atoms_json = Vec::with_capacity(cap);
    let mut idx_map = std::collections::HashMap::with_capacity(cap);
    let (mut cx, mut cy, mut cz) = (0.0f64, 0.0f64, 0.0f64);
    for (k, &i) in indices.iter().take(cap).enumerate() {
        idx_map.insert(i, k);
        cx += mol.atoms.positions[i * 3];
        cy += mol.atoms.positions[i * 3 + 1];
        cz += mol.atoms.positions[i * 3 + 2];
    }
    if cap > 0 {
        cx /= cap as f64;
        cy /= cap as f64;
        cz /= cap as f64;
    }
    let mut max_r = 1.0f64;
    for &i in indices.iter().take(cap) {
        let x = mol.atoms.positions[i * 3] - cx;
        let y = mol.atoms.positions[i * 3 + 1] - cy;
        let z = mol.atoms.positions[i * 3 + 2] - cz;
        max_r = max_r.max((x * x + y * y + z * z).sqrt());
        let (rgb, vdw) = element_color_and_vdw_radius(mol.atoms.elements[i].0);
        let hex = format!(
            "#{:02x}{:02x}{:02x}",
            (rgb[0].clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgb[1].clamp(0.0, 1.0) * 255.0).round() as u8,
            (rgb[2].clamp(0.0, 1.0) * 255.0).round() as u8
        );
        atoms_json.push(serde_json::json!([
            (x * 1000.0).round() / 1000.0,
            (y * 1000.0).round() / 1000.0,
            (z * 1000.0).round() / 1000.0,
            (vdw as f64 * 0.30).max(0.22),
            hex,
            mol.atoms.elements[i].element().symbol
        ]));
    }
    let mut bonds_json = Vec::new();
    for bi in 0..mol.bonds.len() {
        let a = mol.bonds.atom_a[bi].0 as usize;
        let b = mol.bonds.atom_b[bi].0 as usize;
        if let (Some(&ka), Some(&kb)) = (idx_map.get(&a), idx_map.get(&b)) {
            bonds_json.push([ka, kb]);
        }
    }
    let payload = serde_json::json!({
        "title": title,
        "radius": max_r,
        "atoms": atoms_json,
        "bonds": bonds_json,
    });
    // Escape '<' so malicious titles can never break out of <script> tags.
    let payload_safe = serde_json::to_string(&payload)
        .unwrap_or_else(|_| "{}".to_string())
        .replace('<', "\\u003c")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");

    format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'"/>
<title>MolNova Offline 3D Viewer</title>
<style>
html,body{{margin:0;height:100%;background:#0b1120;color:#e2e8f0;font-family:system-ui,sans-serif;overflow:hidden}}
#hud{{position:fixed;top:12px;left:12px;padding:8px 12px;background:rgba(15,23,42,.82);border:1px solid rgba(148,163,184,.28);border-radius:8px;font-size:12px}}
#title{{font-weight:700;font-size:13px;margin-bottom:2px}}
canvas{{display:block;width:100vw;height:100vh;cursor:grab}}
</style>
</head>
<body>
<canvas id="c"></canvas>
<div id="hud"><div id="title"></div><div id="meta"></div><div>Drag: rotate · Wheel: zoom · R: reset</div></div>
<script>
const DATA = {payload_safe};
document.getElementById("title").textContent = String(DATA.title || "MolNova Scene");
document.getElementById("meta").textContent = DATA.atoms.length + " atoms · " + DATA.bonds.length + " bonds (offline)";
const cv = document.getElementById("c"), ctx = cv.getContext("2d");
let rx = 0.35, ry = -0.55, zoom = 1.0, drag = false, lx = 0, ly = 0;
function resize(){{cv.width=window.innerWidth*devicePixelRatio;cv.height=window.innerHeight*devicePixelRatio;draw();}}
function rot(p){{
  const cy=Math.cos(ry),sy=Math.sin(ry),cx=Math.cos(rx),sx=Math.sin(rx);
  const x1=p[0]*cy+p[2]*sy, z1=-p[0]*sy+p[2]*cy;
  const y2=p[1]*cx-z1*sx, z2=p[1]*sx+z1*cx;
  return [x1,y2,z2];
}}
function draw(){{
  const W=cv.width,H=cv.height,cx=W/2,cy=H/2;
  ctx.fillStyle="#0b1120";ctx.fillRect(0,0,W,H);
  const scale=(Math.min(W,H)*0.40/Math.max(DATA.radius,1))*zoom;
  const dist=Math.max(DATA.radius,1)*4.0;
  const proj=DATA.atoms.map(a=>{{const q=rot(a);const s=scale*(dist/(dist-q[2]));return [cx+q[0]*s,cy-q[1]*s,q[2],a[3]*s,a[4]];}});
  ctx.strokeStyle="rgba(203,213,225,0.68)";ctx.lineWidth=Math.max(1.2,1.6*devicePixelRatio);
  for(const [i,j] of DATA.bonds){{const a=proj[i],b=proj[j];ctx.beginPath();ctx.moveTo(a[0],a[1]);ctx.lineTo(b[0],b[1]);ctx.stroke();}}
  const order=proj.map((_,i)=>i).sort((i,j)=>proj[i][2]-proj[j][2]);
  for(const i of order){{const p=proj[i];ctx.beginPath();ctx.arc(p[0],p[1],Math.max(1.5,p[3]),0,6.2832);ctx.fillStyle=p[4];ctx.fill();}}
}}
cv.onpointerdown=e=>{{drag=true;lx=e.clientX;ly=e.clientY;cv.setPointerCapture(e.pointerId);}};
cv.onpointerup=()=>drag=false;
cv.onpointermove=e=>{{if(!drag)return;ry+=(e.clientX-lx)*0.008;rx+=(e.clientY-ly)*0.008;lx=e.clientX;ly=e.clientY;draw();}};
cv.onwheel=e=>{{e.preventDefault();zoom=Math.max(0.2,Math.min(8,zoom*(e.deltaY>0?0.9:1.11)));draw();}};
window.onkeydown=e=>{{if(e.key==="r"||e.key==="R"){{rx=0.35;ry=-0.55;zoom=1.0;draw();}}}};
window.onresize=resize;resize();
</script>
</body>
</html>
"##
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::AtomId;
    use molnova_core::atom::{ElementIndex, PositionAngstrom};
    use molnova_core::bond::{BondOrder, BondOrigin};

    fn sample_water() -> Molecule {
        let mut m = Molecule::new();
        let o_idx = m.atom_names.intern("O1");
        let h1_idx = m.atom_names.intern("H1");
        let h2_idx = m.atom_names.intern("H2");
        let _ = m.atoms.push(PositionAngstrom([0.0, 0.0, 0.0]), ElementIndex(8), o_idx, 0, 0);
        let _ = m.atoms.push(PositionAngstrom([0.96, 0.0, 0.0]), ElementIndex(1), h1_idx, 0, 0);
        let _ = m.atoms.push(PositionAngstrom([-0.24, 0.93, 0.0]), ElementIndex(1), h2_idx, 0, 0);
        let _ = m.bonds.push(AtomId(0), AtomId(1), BondOrder::Single, BondOrigin::SourceUnambiguous);
        let _ = m.bonds.push(AtomId(0), AtomId(2), BondOrder::Single, BondOrigin::SourceUnambiguous);
        m
    }

    #[test]
    fn tiff_300dpi_and_all_text_exporters_are_valid() {
        let m = sample_water();
        let idx = vec![0, 1, 2];
        let st = ExportStudioState::default();
        let cam = Camera::default();

        // 1. TIFF 300 DPI
        let rgba = vec![255u8; 4 * 4 * 4];
        let tiff = encode_rgba8_tiff(&rgba, 4, 4, 300).expect("tiff");
        assert_eq!(&tiff[0..2], b"II");
        assert_eq!(u16::from_le_bytes([tiff[2], tiff[3]]), 42);
        assert!(tiff.len() == 194 + rgba.len());

        // 2. Vector SVG
        let svg = format_molecule_svg(&m, &idx, &cam, 800, 600, false);
        assert!(svg.contains("<svg ") && svg.contains("<circle ") && svg.contains("<line "));

        // 3. Structures & QC inputs
        assert!(format_pdb(&m, &idx).contains("CONECT    1    2    3"));
        assert!(format_gro(&m, &idx, "water").contains("    3"));
        assert!(format_xyz(&m, &idx, true).contains("Properties=species:S:1:pos:R:3"));
        assert!(format_mol_v2000(&m, &idx, "water").contains("V2000"));
        assert!(format_gaussian_gjf(&m, &idx, &st, "water").contains("%nprocshared=16"));
        assert!(format_orca_inp(&m, &idx, &st).contains("* xyz 0 1"));

        // 4. 3D Meshes
        assert!(format_mesh_obj(&m, &idx, 0, true).contains("g bonds"));
        assert!(format_mesh_stl(&m, &idx, 0, true).contains("endsolid MolNovaMesh"));

        // 5. Data & SI tables
        assert!(format_summary_csv(&m, &idx, "water").contains("O,1,"));
        assert!(format_summary_latex(&m, &idx, "water").contains("\\begin{tabular}"));
        assert!(format_summary_markdown(&m, &idx, "water").contains("| H | 2 |"));

        // 6. Offline self-contained 3D HTML (0 external URLs, strict CSP, XSS-safe)
        let evil_title = "water</script><script>alert(1)</script>";
        let html = format_offline_3d_html(&m, &idx, evil_title);
        assert!(html.contains("default-src 'none'"));
        assert!(!html.contains("http://") && !html.contains("https://"));
        assert!(!html.contains("<script>alert(1)</script>"));
        assert!(html.contains("textContent"));
        assert!(html.contains("\\u003c/script>"));
    }
}
