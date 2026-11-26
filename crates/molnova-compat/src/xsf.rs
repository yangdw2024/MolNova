//! XCrySDen Structure Format (XSF / AXSF) Structure, Multi-Frame, and 3D Datagrid Parser (P6-08)
//!
//! 支持 XCrySDen `.xsf` 与动画 `.axsf`：
//! - 结构帧解析：`CRYSTAL` + `PRIMVEC` (3×3 晶胞矩阵 Å) + `PRIMCOORD` / `ATOMS`（兼容元素符号与原子序数）
//! - 动画轨迹解析：`ANIMSTEPS N` + 多帧 `PRIMCOORD k` / `ATOMS k`
//! - 3D 体数据块解析：`BEGIN_BLOCK_DATAGRID_3D` / `BEGIN_DATAGRID_3D_*` -> `VolumeGrid`
//!   （按 XCrySDen 规范将 Fortran 列主序 `ix` 最快转换为规范 `(ix * ny + iy) * nz + iz`，并对非有限值安全清洗）

use crate::error::CompatError;
use crate::vasp::unit_cell_from_lattice_angstrom;
use molnova_core::atom::ElementIndex;
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::volume::{MAX_SAFE_VOXEL_COUNT, VolumeGrid, VolumeLengthUnit};

/// 解析后的 XSF / AXSF 结构、多帧与三维体数据集合
#[derive(Debug, Clone)]
pub struct XsfData {
    pub frames: Vec<Molecule>,
    pub grids: Vec<VolumeGrid>,
    pub sanitized_non_finite_count: usize,
}

/// 解析 XCrySDen `.xsf` 或 `.axsf` 文本（P6-08 契约）
pub fn parse_xsf(content: &str) -> Result<XsfData, CompatError> {
    if content.trim().is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let lines: Vec<&str> = content.lines().collect();
    let mut i = 0usize;
    let mut current_cell: Option<UnitCell> = None;
    let mut frames: Vec<Molecule> = Vec::new();
    let mut grids: Vec<VolumeGrid> = Vec::new();
    let mut sanitized_non_finite_count = 0usize;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            i += 1;
            continue;
        }
        let upper = trimmed.to_ascii_uppercase();

        if upper.starts_with("ANIMSTEPS")
            || upper == "CRYSTAL"
            || upper == "MOLECULE"
            || upper == "SLAB"
            || upper == "POLYMER"
        {
            i += 1;
            continue;
        }

        if upper.starts_with("PRIMVEC") {
            i += 1;
            let mut lat = [[0.0f64; 3]; 3];
            for row in &mut lat {
                while i < lines.len()
                    && (lines[i].trim().is_empty() || lines[i].trim().starts_with('#'))
                {
                    i += 1;
                }
                if i >= lines.len() {
                    return Err(CompatError::TruncatedData {
                        format: "XSF",
                        expected: "3 PRIMVEC lattice rows".to_string(),
                        found: "EOF".to_string(),
                    });
                }
                let toks: Vec<&str> = lines[i].split_whitespace().collect();
                if toks.len() < 3 {
                    return Err(CompatError::InvalidFormat {
                        format: "XSF",
                        line: i + 1,
                        message: format!(
                            "PRIMVEC row requires 3 floats, found '{}'",
                            lines[i].trim()
                        ),
                    });
                }
                for j in 0..3 {
                    row[j] = parse_finite_f64(toks[j], i + 1, "PRIMVEC")?;
                }
                i += 1;
            }
            current_cell = unit_cell_from_lattice_angstrom(lat);
            continue;
        }

        if upper.starts_with("PRIMCOORD") {
            let frame_label = trimmed.to_string();
            i += 1;
            while i < lines.len()
                && (lines[i].trim().is_empty() || lines[i].trim().starts_with('#'))
            {
                i += 1;
            }
            if i >= lines.len() {
                return Err(CompatError::TruncatedData {
                    format: "XSF",
                    expected: "PRIMCOORD atom count line".to_string(),
                    found: "EOF".to_string(),
                });
            }
            let hdr_toks: Vec<&str> = lines[i].split_whitespace().collect();
            let natoms: usize = hdr_toks
                .first()
                .ok_or_else(|| CompatError::InvalidFormat {
                    format: "XSF",
                    line: i + 1,
                    message: "Missing PRIMCOORD atom count".to_string(),
                })?
                .parse()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "XSF",
                    line: i + 1,
                    message: format!("Invalid PRIMCOORD atom count: {e}"),
                })?;
            i += 1;

            let mut mol = Molecule::new();
            mol.name = format!("XSF {frame_label}");
            mol.cell = current_cell;
            let ch = mol.chains.intern("A");
            let rs = mol.residues.intern(ch, 1, ' ', "XSF");

            for atom_i in 0..natoms {
                while i < lines.len()
                    && (lines[i].trim().is_empty() || lines[i].trim().starts_with('#'))
                {
                    i += 1;
                }
                if i >= lines.len() {
                    return Err(CompatError::TruncatedData {
                        format: "XSF",
                        expected: format!("{natoms} PRIMCOORD atom rows"),
                        found: format!("{atom_i} rows before EOF"),
                    });
                }
                push_xsf_atom_line(&mut mol, lines[i], i + 1, ch, rs)?;
                i += 1;
            }
            frames.push(mol);
            continue;
        }

        if upper.starts_with("ATOMS") {
            let frame_label = trimmed.to_string();
            i += 1;
            let mut mol = Molecule::new();
            mol.name = format!("XSF {frame_label}");
            mol.cell = current_cell;
            let ch = mol.chains.intern("A");
            let rs = mol.residues.intern(ch, 1, ' ', "XSF");

            while i < lines.len() {
                let lt = lines[i].trim();
                if lt.is_empty() || lt.starts_with('#') {
                    i += 1;
                    continue;
                }
                let u = lt.to_ascii_uppercase();
                if u.starts_with("ATOMS")
                    || u.starts_with("PRIMVEC")
                    || u.starts_with("PRIMCOORD")
                    || u.starts_with("BEGIN_")
                    || u.starts_with("END_")
                {
                    break;
                }
                push_xsf_atom_line(&mut mol, lt, i + 1, ch, rs)?;
                i += 1;
            }
            if !mol.atoms.is_empty() {
                frames.push(mol);
            }
            continue;
        }

        if upper.starts_with("BEGIN_DATAGRID_3D") || upper.starts_with("DATAGRID_3D") {
            let grid_name = trimmed.to_string();
            i += 1;
            // Read dims: nx ny nz
            let dims_line_idx =
                next_non_empty(&lines, &mut i).ok_or(CompatError::TruncatedData {
                    format: "XSF",
                    expected: "DATAGRID_3D dims line".to_string(),
                    found: "EOF".to_string(),
                })?;
            let dt: Vec<&str> = lines[dims_line_idx].split_whitespace().collect();
            if dt.len() < 3 {
                return Err(CompatError::InvalidFormat {
                    format: "XSF",
                    line: dims_line_idx + 1,
                    message: format!("Invalid DATAGRID_3D dims '{}'", lines[dims_line_idx].trim()),
                });
            }
            let nx: usize = dt[0].parse().map_err(|e| CompatError::InvalidFormat {
                format: "XSF",
                line: dims_line_idx + 1,
                message: format!("Invalid nx: {e}"),
            })?;
            let ny: usize = dt[1].parse().map_err(|e| CompatError::InvalidFormat {
                format: "XSF",
                line: dims_line_idx + 1,
                message: format!("Invalid ny: {e}"),
            })?;
            let nz: usize = dt[2].parse().map_err(|e| CompatError::InvalidFormat {
                format: "XSF",
                line: dims_line_idx + 1,
                message: format!("Invalid nz: {e}"),
            })?;
            if nx == 0 || ny == 0 || nz == 0 {
                return Err(CompatError::InvalidFormat {
                    format: "XSF",
                    line: dims_line_idx + 1,
                    message: format!("Non-zero DATAGRID_3D dims required, got [{nx}, {ny}, {nz}]"),
                });
            }
            let total_voxels = nx
                .checked_mul(ny)
                .and_then(|xy| xy.checked_mul(nz))
                .ok_or_else(|| {
                    CompatError::SecurityLimitExceeded("XSF grid dims overflow".into())
                })?;
            if total_voxels > MAX_SAFE_VOXEL_COUNT {
                return Err(CompatError::SecurityLimitExceeded(format!(
                    "XSF grid voxel count {total_voxels} exceeds limit {MAX_SAFE_VOXEL_COUNT}"
                )));
            }

            // Origin
            let orig_idx = next_non_empty(&lines, &mut i).ok_or(CompatError::TruncatedData {
                format: "XSF",
                expected: "DATAGRID_3D origin line".to_string(),
                found: "EOF".to_string(),
            })?;
            let ot: Vec<&str> = lines[orig_idx].split_whitespace().collect();
            if ot.len() < 3 {
                return Err(CompatError::InvalidFormat {
                    format: "XSF",
                    line: orig_idx + 1,
                    message: "DATAGRID_3D origin requires 3 floats".to_string(),
                });
            }
            let origin = [
                parse_finite_f64(ot[0], orig_idx + 1, "origin_x")?,
                parse_finite_f64(ot[1], orig_idx + 1, "origin_y")?,
                parse_finite_f64(ot[2], orig_idx + 1, "origin_z")?,
            ];

            // 3 spanning vectors -> step basis vectors (general grid divides by n_i - 1 when n_i > 1)
            let mut basis = [[0.0f64; 3]; 3];
            let dims = [nx, ny, nz];
            for ax in 0..3 {
                let v_idx = next_non_empty(&lines, &mut i).ok_or(CompatError::TruncatedData {
                    format: "XSF",
                    expected: format!("DATAGRID_3D spanning vector {}", ax + 1),
                    found: "EOF".to_string(),
                })?;
                let vt: Vec<&str> = lines[v_idx].split_whitespace().collect();
                if vt.len() < 3 {
                    return Err(CompatError::InvalidFormat {
                        format: "XSF",
                        line: v_idx + 1,
                        message: "DATAGRID_3D spanning vector requires 3 floats".to_string(),
                    });
                }
                let denom = if dims[ax] > 1 {
                    (dims[ax] - 1) as f64
                } else {
                    1.0
                };
                for j in 0..3 {
                    basis[ax][j] = parse_finite_f64(vt[j], v_idx + 1, "spanning_vec")? / denom;
                }
            }

            // Read scalar values in Fortran column-major order (ix fastest, iz slowest)
            let mut raw_vals = Vec::with_capacity(total_voxels);
            while i < lines.len() && raw_vals.len() < total_voxels {
                let lt = lines[i].trim();
                let u = lt.to_ascii_uppercase();
                if u.starts_with("END_DATAGRID_3D") || u.starts_with("END_BLOCK_DATAGRID_3D") {
                    break;
                }
                if !lt.is_empty() && !lt.starts_with('#') {
                    for tok in lt.split_whitespace() {
                        if raw_vals.len() == total_voxels {
                            break;
                        }
                        let mut val =
                            tok.parse::<f32>().map_err(|e| CompatError::InvalidFormat {
                                format: "XSF",
                                line: i + 1,
                                message: format!("Invalid DATAGRID_3D scalar '{tok}': {e}"),
                            })?;
                        if !val.is_finite() {
                            sanitized_non_finite_count += 1;
                            val = 0.0;
                        }
                        raw_vals.push(val);
                    }
                }
                i += 1;
            }
            if raw_vals.len() < total_voxels {
                return Err(CompatError::TruncatedData {
                    format: "XSF",
                    expected: format!("{total_voxels} DATAGRID_3D values"),
                    found: format!("{} values", raw_vals.len()),
                });
            }

            let mut data = vec![0.0f32; total_voxels];
            let mut p = 0usize;
            for iz in 0..nz {
                for iy in 0..ny {
                    for ix in 0..nx {
                        data[(ix * ny + iy) * nz + iz] = raw_vals[p];
                        p += 1;
                    }
                }
            }

            let grid = VolumeGrid::new_with_unit(
                [nx, ny, nz],
                origin,
                basis,
                data,
                VolumeLengthUnit::Angstrom,
                grid_name,
            )?;
            grids.push(grid);
            continue;
        }

        i += 1;
    }

    if frames.is_empty() && grids.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    Ok(XsfData {
        frames,
        grids,
        sanitized_non_finite_count,
    })
}

fn next_non_empty(lines: &[&str], idx: &mut usize) -> Option<usize> {
    while *idx < lines.len() {
        let t = lines[*idx].trim();
        if !t.is_empty() && !t.starts_with('#') {
            let found = *idx;
            *idx += 1;
            return Some(found);
        }
        *idx += 1;
    }
    None
}

fn push_xsf_atom_line(
    mol: &mut Molecule,
    line: &str,
    line_no: usize,
    chain_idx: i8,
    res_idx: i32,
) -> Result<(), CompatError> {
    let toks: Vec<&str> = line.split_whitespace().collect();
    if toks.len() < 4 {
        return Err(CompatError::InvalidFormat {
            format: "XSF",
            line: line_no,
            message: format!(
                "Atom line requires element + 3 coords, found '{}'",
                line.trim()
            ),
        });
    }
    let elem = if let Ok(z) = toks[0].parse::<u8>() {
        if z == 0 || z > 118 {
            return Err(CompatError::InvalidFormat {
                format: "XSF",
                line: line_no,
                message: format!("Atomic number {z} out of range 1..=118"),
            });
        }
        ElementIndex(z)
    } else {
        ElementIndex::from_symbol_checked(toks[0]).ok_or_else(|| CompatError::InvalidFormat {
            format: "XSF",
            line: line_no,
            message: format!("Unrecognized element '{}' in XSF", toks[0]),
        })?
    };
    let x = parse_finite_f64(toks[1], line_no, "X")?;
    let y = parse_finite_f64(toks[2], line_no, "Y")?;
    let z = parse_finite_f64(toks[3], line_no, "Z")?;
    let nm = mol.atom_names.intern(elem.element().symbol);
    mol.atoms.positions.extend_from_slice(&[x, y, z]);
    mol.atoms.elements.push(elem);
    mol.atoms.name_indices.push(nm);
    mol.atoms.residue_indices.push(res_idx);
    mol.atoms.chain_indices.push(chain_idx);
    Ok(())
}

fn parse_finite_f64(tok: &str, line: usize, field: &str) -> Result<f64, CompatError> {
    let v = tok.parse::<f64>().map_err(|e| CompatError::InvalidFormat {
        format: "XSF",
        line,
        message: format!("Invalid {field} '{tok}': {e}"),
    })?;
    if !v.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "XSF",
            line,
            message: format!("Non-finite {field} '{tok}'"),
        });
    }
    Ok(v)
}

#[cfg(test)]
mod verify_p6_08_tests {
    use super::*;
    use crate::mrc::{parse_mrc_detailed, write_mrc_with_options};
    use crate::phi::{PhiVariant, parse_phi, write_delphi_phi};
    use molnova_render::{
        GpuScene, RenderContext, RepresentationMode, SceneRenderer, save_texture_rgba8_png,
    };

    #[test]
    fn verify_p6_08_mrc_endian_axis_perm_phi_variants_and_xsf_axsf() {
        // 1. 正例 A：非立方 2x3x4 Golden 体数据，在 LE/BE 与不同轴置换 (1,2,3)/(3,1,2)/(2,3,1) 下均完全一致
        let mut golden_vals = Vec::with_capacity(24);
        for ix in 0..2 {
            for iy in 0..3 {
                for iz in 0..4 {
                    golden_vals.push((ix * 100 + iy * 10 + iz) as f32 + 0.25);
                }
            }
        }
        let golden_grid = VolumeGrid::new(
            [2, 3, 4],
            [-1.0, 2.0, -3.0],
            [[0.5, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.5]],
            golden_vals,
            "Golden_2x3x4",
        )
        .unwrap();

        for &(le, axes) in &[
            (true, [1, 2, 3]),
            (false, [1, 2, 3]),
            (true, [3, 1, 2]),
            (false, [2, 3, 1]),
        ] {
            let bytes = write_mrc_with_options(&golden_grid, le, axes);
            let parsed = parse_mrc_detailed(&bytes).expect("parse MRC variant");
            assert_eq!(parsed.is_little_endian, le);
            assert_eq!(parsed.map_axes, axes);
            assert_eq!(parsed.grid.dims, [2, 3, 4]);
            assert_eq!(parsed.sanitized_non_finite_count, 0);
            for ix in 0..2 {
                for iy in 0..3 {
                    for iz in 0..4 {
                        assert_eq!(
                            parsed.grid.get(ix, iy, iz),
                            golden_grid.get(ix, iy, iz),
                            "MRC mismatch for le={le} axes={axes:?} at ({ix},{iy},{iz})"
                        );
                    }
                }
            }
        }

        // 2. 边界/抗崩溃：MRC 含 +Inf / -Inf / NaN 损坏体素时不崩溃且统计量保持有限
        let mut corrupt_mrc = write_mrc_with_options(&golden_grid, true, [1, 2, 3]);
        corrupt_mrc[1024..1028].copy_from_slice(&f32::INFINITY.to_le_bytes());
        corrupt_mrc[1028..1032].copy_from_slice(&f32::NEG_INFINITY.to_le_bytes());
        corrupt_mrc[1032..1036].copy_from_slice(&f32::NAN.to_le_bytes());
        let resilient =
            parse_mrc_detailed(&corrupt_mrc).expect("corrupt Inf/NaN MRC must not crash");
        assert_eq!(resilient.sanitized_non_finite_count, 3);
        assert!(resilient.grid.min_value.is_finite());
        assert!(resilient.grid.max_value.is_finite());
        assert!(resilient.grid.mean_value.is_finite());

        // 3. 正例 B：DelPhi PHI 支持 LE/BE 双端序往返，且未知变体明确报 UnsupportedFormat（绝不填零）
        let phi_vals: Vec<f32> = (0..27).map(|k| (k as f32) * 0.5 - 6.0).collect();
        let phi_grid = VolumeGrid::new(
            [3, 3, 3],
            [-2.0, -2.0, -2.0],
            [[2.0, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 2.0]],
            phi_vals,
            "DelphiCubic",
        )
        .unwrap();
        for &le in &[true, false] {
            let phi_bytes = write_delphi_phi(&phi_grid, le).expect("write DelPhi PHI");
            let parsed_phi = parse_phi(&phi_bytes).expect("parse DelPhi PHI");
            assert_eq!(parsed_phi.variant, PhiVariant::DelphiFortran32);
            assert_eq!(parsed_phi.is_little_endian, le);
            assert_eq!(parsed_phi.grid.dims, [3, 3, 3]);
            for ix in 0..3 {
                for iy in 0..3 {
                    for iz in 0..3 {
                        assert_eq!(parsed_phi.grid.get(ix, iy, iz), phi_grid.get(ix, iy, iz));
                    }
                }
            }
        }
        // 反例：未知/UHBD 变体必须报错 UnsupportedFormat，不得静默全零
        let unknown_phi = vec![0x77u8; 256];
        let phi_err = parse_phi(&unknown_phi).expect_err("unknown PHI variant must be rejected");
        assert!(
            matches!(phi_err, CompatError::UnsupportedFormat(_)),
            "expected UnsupportedFormat, got {phi_err:?}"
        );

        // 4. 正例 C：XSF 结构 + 3D DATAGRID (Fortran 列主序转规范 C 序) + AXSF 多帧
        let xsf_text = "\
CRYSTAL
PRIMVEC
  5.0  0.0  0.0
  0.0  5.0  0.0
  0.0  0.0  5.0
PRIMCOORD
  2 1
  Si  0.0  0.0  0.0
  8   2.5  2.5  2.5
BEGIN_BLOCK_DATAGRID_3D
  electron_density
  BEGIN_DATAGRID_3D_RHO
    2 2 2
    0.0 0.0 0.0
    2.0 0.0 0.0
    0.0 4.0 0.0
    0.0 0.0 6.0
    0.0 100.0
    10.0 110.0
    1.0 101.0
    11.0 111.0
  END_DATAGRID_3D
END_BLOCK_DATAGRID_3D
";
        let xsf = parse_xsf(xsf_text).expect("parse XSF with structure + DATAGRID_3D");
        assert_eq!(xsf.frames.len(), 1);
        assert_eq!(xsf.frames[0].atoms.len(), 2);
        assert_eq!(xsf.frames[0].atoms.elements[0].atomic_number(), 14); // Si
        assert_eq!(xsf.frames[0].atoms.elements[1].atomic_number(), 8); // O
        assert_eq!(xsf.grids.len(), 1);
        let g = &xsf.grids[0];
        assert_eq!(g.dims, [2, 2, 2]);
        assert!((g.basis[0][0] - 2.0).abs() < 1e-9);
        assert!((g.basis[1][1] - 4.0).abs() < 1e-9);
        assert!((g.basis[2][2] - 6.0).abs() < 1e-9);
        // Fortran order input => g(ix, iy, iz) == ix*100 + iy*10 + iz
        for ix in 0..2 {
            for iy in 0..2 {
                for iz in 0..2 {
                    assert_eq!(g.get(ix, iy, iz), Some((ix * 100 + iy * 10 + iz) as f32));
                }
            }
        }

        let axsf_text = "\
ANIMSTEPS 3
ATOMS 1
C 0.0 0.0 0.0
O 1.2 0.0 0.0
ATOMS 2
C 0.1 0.0 0.0
O 1.3 0.0 0.0
ATOMS 3
C 0.2 0.0 0.0
O 1.4 0.0 0.0
";
        let axsf = parse_xsf(axsf_text).expect("parse AXSF 3-frame trajectory");
        assert_eq!(axsf.frames.len(), 3);
        assert!((axsf.frames[2].atoms.positions[3] - 1.4).abs() < 1e-9);

        // 5. 真实 GPU 960x540 渲染 XSF 晶体结构 -> scene.png
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, &xsf.frames[0]).expect("upload XSF crystal");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        renderer.camera.orbit(0.45, 0.25);
        renderer.sync_camera_uniforms(&ctx.queue);
        let tex = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (960, 540), None)
            .expect("render P6-08 GPU scene");
        let out_png = std::env::temp_dir().join("molnova_p6_08_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 960, 540, &out_png)
            .expect("save molnova_p6_08_scene.png");
        assert!(out_png.exists());
    }
}
