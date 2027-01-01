//! Gaussian CUBE Volumetric Data Parser, Streaming Disk Loader, and Exporter (F7-03 / P6-07)
//!
//! Standard Gaussian CUBE file format for quantum chemistry electron density,
//! molecular orbitals (HOMO/LUMO), and electrostatic potential:
//! - Explicit handling of signed `natoms` (negative => MO header line) and signed voxel counts
//!   (positive `N_i` => Bohr -> Å conversion via `BOHR_TO_ANGSTROM`; negative `N_i` => already Ångström)
//! - Supports negative step vectors and non-orthogonal basis matrices
//! - Provides [`parse_cube_streaming_to_disk`] to stream large grids to disk without copying full grid to RAM

use crate::error::CompatError;
use molnova_core::volume::{MAX_SAFE_VOXEL_COUNT, VolumeGrid, VolumeLengthUnit};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

/// Conversion factor from Bohr (atomic units) to Ångströms (CODATA 2018)
pub const BOHR_TO_ANGSTROM: f64 = 0.529177249;

/// Atom entry within a CUBE file (positions normalized to Ångströms)
#[derive(Debug, Clone, PartialEq)]
pub struct CubeAtom {
    pub atomic_number: u8,
    pub charge: f64,
    pub position: [f64; 3],
}

/// Parsed CUBE file representation
#[derive(Debug, Clone)]
pub struct CubeData {
    pub title: String,
    pub comment: String,
    pub atoms: Vec<CubeAtom>,
    pub grid: VolumeGrid,
    pub orbital_index: Option<i32>,
    pub orbital_indices: Vec<i32>,
}

struct CubeHeader {
    title: String,
    comment: String,
    dims: [usize; 3],
    origin: [f64; 3],
    axis_vectors: [[f64; 3]; 3],
    source_unit: VolumeLengthUnit,
    atoms: Vec<CubeAtom>,
    orbital_index: Option<i32>,
    orbital_indices: Vec<i32>,
    n_values_per_voxel: usize,
    total_voxels: usize,
}

fn parse_finite_f64(tok: &str, line: usize, field: &str) -> Result<f64, CompatError> {
    let v = tok.parse::<f64>().map_err(|e| CompatError::InvalidFormat {
        format: "CUBE",
        line,
        message: format!("Invalid {field} '{tok}': {e}"),
    })?;
    if !v.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "CUBE",
            line,
            message: format!("Non-finite {field} '{tok}'"),
        });
    }
    Ok(v)
}

fn parse_cube_header<F>(mut next_line: F) -> Result<CubeHeader, CompatError>
where
    F: FnMut() -> Option<(usize, String)>,
{
    let (_, title_line) = next_line().ok_or(CompatError::TruncatedData {
        format: "CUBE",
        expected: "Line 1 title".to_string(),
        found: "EOF".to_string(),
    })?;
    let (_, comment_line) = next_line().ok_or(CompatError::TruncatedData {
        format: "CUBE",
        expected: "Line 2 comment".to_string(),
        found: "EOF".to_string(),
    })?;

    // Line 3: natoms, origin_x, origin_y, origin_z [, nval]
    let (l3_idx, l3) = next_line().ok_or(CompatError::TruncatedData {
        format: "CUBE",
        expected: "Line 3 natoms and origin".to_string(),
        found: "EOF".to_string(),
    })?;
    let t3: Vec<&str> = l3.split_whitespace().collect();
    if t3.len() < 4 {
        return Err(CompatError::InvalidFormat {
            format: "CUBE",
            line: l3_idx + 1,
            message: format!(
                "Expected at least 4 tokens for natoms & origin, found '{}'",
                l3.trim()
            ),
        });
    }
    let raw_natoms: i32 = t3[0].parse().map_err(|e| CompatError::InvalidFormat {
        format: "CUBE",
        line: l3_idx + 1,
        message: format!("Invalid natoms '{}': {e}", t3[0]),
    })?;
    let natoms = raw_natoms.unsigned_abs() as usize;
    let has_mo_header = raw_natoms < 0;
    let ox = parse_finite_f64(t3[1], l3_idx + 1, "origin_x")?;
    let oy = parse_finite_f64(t3[2], l3_idx + 1, "origin_y")?;
    let oz = parse_finite_f64(t3[3], l3_idx + 1, "origin_z")?;
    let header_nval = if t3.len() >= 5 {
        t3[4].parse::<usize>().unwrap_or(1).max(1)
    } else {
        1
    };

    // Lines 4..=6: signed N_i and 3 basis vector components
    let mut dims = [0usize; 3];
    let mut raw_vectors = [[0.0f64; 3]; 3];
    let mut axis_is_angstrom = [false; 3];

    for i in 0..3 {
        let (li_idx, li) = next_line().ok_or(CompatError::TruncatedData {
            format: "CUBE",
            expected: format!("Grid axis definition line {}", i + 1),
            found: "EOF".to_string(),
        })?;
        let tokens: Vec<&str> = li.split_whitespace().collect();
        if tokens.len() < 4 {
            return Err(CompatError::InvalidFormat {
                format: "CUBE",
                line: li_idx + 1,
                message: format!("Grid axis requires N and 3 floats, found '{}'", li.trim()),
            });
        }
        let raw_n: i32 = tokens[0].parse().map_err(|e| CompatError::InvalidFormat {
            format: "CUBE",
            line: li_idx + 1,
            message: format!("Invalid grid count '{}': {e}", tokens[0]),
        })?;
        if raw_n == 0 {
            return Err(CompatError::InvalidFormat {
                format: "CUBE",
                line: li_idx + 1,
                message: format!("Grid dimension cannot be zero on axis {i}"),
            });
        }
        axis_is_angstrom[i] = raw_n < 0;
        dims[i] = raw_n.unsigned_abs() as usize;

        for j in 0..3 {
            raw_vectors[i][j] = parse_finite_f64(tokens[j + 1], li_idx + 1, "axis_vector")?;
        }
    }

    // Per Gaussian CUBE specification: negative N_i means axis is in Ångström, positive means Bohr.
    let all_angstrom = axis_is_angstrom.iter().all(|&b| b);
    let source_unit = if all_angstrom {
        VolumeLengthUnit::Angstrom
    } else {
        VolumeLengthUnit::Bohr
    };
    let origin_scale = if all_angstrom { 1.0 } else { BOHR_TO_ANGSTROM };
    let origin = [ox * origin_scale, oy * origin_scale, oz * origin_scale];

    let mut axis_vectors = [[0.0f64; 3]; 3];
    for i in 0..3 {
        let axis_scale = if axis_is_angstrom[i] {
            1.0
        } else {
            BOHR_TO_ANGSTROM
        };
        for j in 0..3 {
            axis_vectors[i][j] = raw_vectors[i][j] * axis_scale;
        }
    }

    // Atoms (cap preallocation to prevent OOM on adversarial headers)
    if natoms > 10_000_000 {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "CUBE atom count {natoms} exceeds safety limit (10,000,000)"
        )));
    }
    let mut atoms = Vec::with_capacity(natoms.min(65_536));
    for i in 0..natoms {
        let (ai_idx, ai) = next_line().ok_or(CompatError::TruncatedData {
            format: "CUBE",
            expected: format!("{natoms} atom coordinate rows"),
            found: format!("{i} rows before EOF"),
        })?;
        let tokens: Vec<&str> = ai.split_whitespace().collect();
        if tokens.len() < 5 {
            return Err(CompatError::InvalidFormat {
                format: "CUBE",
                line: ai_idx + 1,
                message: format!("Atom line requires 5 tokens, found '{}'", ai.trim()),
            });
        }
        let atomic_num = tokens[0]
            .parse::<u8>()
            .map_err(|e| CompatError::InvalidFormat {
                format: "CUBE",
                line: ai_idx + 1,
                message: format!("Invalid atomic number '{}': {e}", tokens[0]),
            })?;
        let charge = parse_finite_f64(tokens[1], ai_idx + 1, "atom_charge")?;
        let ax = parse_finite_f64(tokens[2], ai_idx + 1, "atom_x")? * origin_scale;
        let ay = parse_finite_f64(tokens[3], ai_idx + 1, "atom_y")? * origin_scale;
        let az = parse_finite_f64(tokens[4], ai_idx + 1, "atom_z")? * origin_scale;
        atoms.push(CubeAtom {
            atomic_number: atomic_num,
            charge,
            position: [ax, ay, az],
        });
    }

    // Optional MO specification line(s) when natoms < 0
    let mut orbital_indices = Vec::new();
    let mut n_values_per_voxel = header_nval;
    if has_mo_header {
        let (mo_idx, extra_line) = next_line().ok_or(CompatError::TruncatedData {
            format: "CUBE",
            expected: "Orbital header line (natoms < 0)".to_string(),
            found: "EOF".to_string(),
        })?;
        let tokens: Vec<&str> = extra_line.split_whitespace().collect();
        if tokens.is_empty() {
            return Err(CompatError::InvalidFormat {
                format: "CUBE",
                line: mo_idx + 1,
                message: "Empty orbital header line for negative natoms CUBE".to_string(),
            });
        }
        let nmo = tokens[0]
            .parse::<usize>()
            .map_err(|e| CompatError::InvalidFormat {
                format: "CUBE",
                line: mo_idx + 1,
                message: format!("Invalid NMO count '{}': {e}", tokens[0]),
            })?;
        if nmo == 0 {
            return Err(CompatError::InvalidFormat {
                format: "CUBE",
                line: mo_idx + 1,
                message: "NMO count in CUBE orbital header cannot be 0".to_string(),
            });
        }
        n_values_per_voxel = nmo;
        for &tok in &tokens[1..] {
            if let Ok(idx) = tok.parse::<i32>() {
                orbital_indices.push(idx);
            }
        }
        while orbital_indices.len() < nmo {
            let (_, cont_line) = next_line().ok_or(CompatError::TruncatedData {
                format: "CUBE",
                expected: format!("{nmo} orbital indices"),
                found: format!("{} orbital indices", orbital_indices.len()),
            })?;
            for tok in cont_line.split_whitespace() {
                if let Ok(idx) = tok.parse::<i32>() {
                    orbital_indices.push(idx);
                }
            }
        }
    }
    let orbital_index = orbital_indices.first().copied();

    let total_voxels = dims[0]
        .checked_mul(dims[1])
        .and_then(|xy| xy.checked_mul(dims[2]))
        .ok_or_else(|| CompatError::SecurityLimitExceeded(format!("Dims {dims:?} overflow")))?;

    Ok(CubeHeader {
        title: title_line.trim().to_string(),
        comment: comment_line.trim().to_string(),
        dims,
        origin,
        axis_vectors,
        source_unit,
        atoms,
        orbital_index,
        orbital_indices,
        n_values_per_voxel,
        total_voxels,
    })
}

/// Parse Gaussian CUBE format from string into an in-memory `VolumeGrid` (F7-03 / P6-07 contract)
pub fn parse_cube(content: &str) -> Result<CubeData, CompatError> {
    if content.trim().is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut lines = content.lines().enumerate();
    let hdr = parse_cube_header(|| lines.next().map(|(i, s)| (i, s.to_string())))?;

    if hdr.total_voxels > MAX_SAFE_VOXEL_COUNT {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "Total voxels {} exceeds in-memory safe limit {} (use parse_cube_streaming_to_disk for huge grids)",
            hdr.total_voxels, MAX_SAFE_VOXEL_COUNT
        )));
    }

    let expected_scalars = hdr
        .total_voxels
        .checked_mul(hdr.n_values_per_voxel)
        .ok_or_else(|| CompatError::SecurityLimitExceeded("CUBE scalar count overflow".into()))?;

    let mut data = Vec::with_capacity(hdr.total_voxels);
    let mut scalar_seen = 0usize;
    for (line_idx, line) in lines {
        for token in line.split_whitespace() {
            let val = token
                .parse::<f32>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "CUBE",
                    line: line_idx + 1,
                    message: format!("Invalid scalar float '{token}': {e}"),
                })?;
            if !val.is_finite() {
                return Err(CompatError::InvalidFormat {
                    format: "CUBE",
                    line: line_idx + 1,
                    message: format!("Non-finite scalar value '{token}' in CUBE grid"),
                });
            }
            // When multiple values per voxel (e.g. NMO > 1), retain the primary orbital slice cleanly
            if scalar_seen.is_multiple_of(hdr.n_values_per_voxel) {
                data.push(val);
            }
            scalar_seen += 1;
            if scalar_seen == expected_scalars {
                break;
            }
        }
        if scalar_seen == expected_scalars {
            break;
        }
    }

    if data.len() < hdr.total_voxels {
        return Err(CompatError::TruncatedData {
            format: "CUBE",
            expected: format!("{} volumetric scalar values", hdr.total_voxels),
            found: format!("{} values before EOF", data.len()),
        });
    }

    let grid_name = if hdr.title.is_empty() {
        "Gaussian CUBE Grid".to_string()
    } else {
        hdr.title.clone()
    };

    let grid = VolumeGrid::new_with_unit(
        hdr.dims,
        hdr.origin,
        hdr.axis_vectors,
        data,
        hdr.source_unit,
        grid_name,
    )?;

    Ok(CubeData {
        title: hdr.title,
        comment: hdr.comment,
        atoms: hdr.atoms,
        grid,
        orbital_index: hdr.orbital_index,
        orbital_indices: hdr.orbital_indices,
    })
}

/// Stream-parse a Gaussian CUBE file directly to a disk-backed `f32` LE binary file (P6-07)
///
/// Computes min/max/mean/std via O(1)-RAM Welford streaming and never holds the full grid in RAM.
pub fn parse_cube_streaming_to_disk(
    cube_path: impl AsRef<Path>,
    backing_path: impl AsRef<Path>,
) -> Result<CubeData, CompatError> {
    let file = File::open(cube_path.as_ref()).map_err(|e| CompatError::InvalidFormat {
        format: "CUBE",
        line: 0,
        message: format!("Failed to open CUBE file: {e}"),
    })?;
    let mut reader = BufReader::new(file);
    let mut line_no = 0usize;

    let hdr = parse_cube_header(|| {
        let mut buf = String::new();
        match reader.read_line(&mut buf) {
            Ok(0) => None,
            Ok(_) => {
                let idx = line_no;
                line_no += 1;
                Some((idx, buf))
            }
            Err(_) => None,
        }
    })?;

    let out_file = File::create(backing_path.as_ref()).map_err(|e| CompatError::InvalidFormat {
        format: "CUBE",
        line: 0,
        message: format!("Failed to create disk backing file: {e}"),
    })?;
    let mut writer = BufWriter::with_capacity(64 * 1024, out_file);

    let expected_scalars = hdr
        .total_voxels
        .checked_mul(hdr.n_values_per_voxel)
        .ok_or_else(|| CompatError::SecurityLimitExceeded("CUBE scalar count overflow".into()))?;

    let mut scalar_seen = 0usize;
    let mut voxels_written = 0usize;
    let mut min_v = f32::INFINITY;
    let mut max_v = f32::NEG_INFINITY;
    let mut mean = 0.0f64;
    let mut m2 = 0.0f64;
    let mut line_buf = String::new();

    while scalar_seen < expected_scalars {
        line_buf.clear();
        let n = reader
            .read_line(&mut line_buf)
            .map_err(|e| CompatError::InvalidFormat {
                format: "CUBE",
                line: line_no + 1,
                message: format!("I/O error reading CUBE scalars: {e}"),
            })?;
        if n == 0 {
            break;
        }
        line_no += 1;
        for token in line_buf.split_whitespace() {
            let val = token
                .parse::<f32>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "CUBE",
                    line: line_no,
                    message: format!("Invalid scalar float '{token}': {e}"),
                })?;
            if !val.is_finite() {
                return Err(CompatError::InvalidFormat {
                    format: "CUBE",
                    line: line_no,
                    message: format!("Non-finite scalar value '{token}' in CUBE grid"),
                });
            }
            if scalar_seen.is_multiple_of(hdr.n_values_per_voxel) {
                writer
                    .write_all(&val.to_le_bytes())
                    .map_err(|e| CompatError::InvalidFormat {
                        format: "CUBE",
                        line: line_no,
                        message: format!("Write disk backing failed: {e}"),
                    })?;
                voxels_written += 1;
                if val < min_v {
                    min_v = val;
                }
                if val > max_v {
                    max_v = val;
                }
                let x = val as f64;
                let delta = x - mean;
                mean += delta / (voxels_written as f64);
                m2 += delta * (x - mean);
            }
            scalar_seen += 1;
            if scalar_seen == expected_scalars {
                break;
            }
        }
    }

    writer.flush().map_err(|e| CompatError::InvalidFormat {
        format: "CUBE",
        line: line_no,
        message: format!("Flush disk backing failed: {e}"),
    })?;

    if voxels_written < hdr.total_voxels {
        return Err(CompatError::TruncatedData {
            format: "CUBE",
            expected: format!("{} volumetric scalar values", hdr.total_voxels),
            found: format!("{voxels_written} values before EOF"),
        });
    }

    let std_dev = (m2 / (voxels_written as f64)).sqrt() as f32;
    let grid_name = if hdr.title.is_empty() {
        "Gaussian CUBE Disk-Backed Grid".to_string()
    } else {
        hdr.title.clone()
    };

    let grid = VolumeGrid::from_disk_f32_le(
        hdr.dims,
        hdr.origin,
        hdr.axis_vectors,
        backing_path.as_ref().to_path_buf(),
        0,
        if min_v.is_infinite() { 0.0 } else { min_v },
        if max_v.is_infinite() { 0.0 } else { max_v },
        mean as f32,
        std_dev,
        hdr.source_unit,
        grid_name,
    )?;

    Ok(CubeData {
        title: hdr.title,
        comment: hdr.comment,
        atoms: hdr.atoms,
        grid,
        orbital_index: hdr.orbital_index,
        orbital_indices: hdr.orbital_indices,
    })
}

/// Export VolumeGrid and atoms to Gaussian CUBE format string (written explicitly in Bohr)
pub fn write_cube(data: &CubeData) -> String {
    let mut out = Vec::new();
    let natoms = data.atoms.len() as i32;
    let inv_scale = 1.0 / BOHR_TO_ANGSTROM;

    let _ = writeln!(out, "{}", data.title);
    let _ = writeln!(out, "{}", data.comment);
    let _ = writeln!(
        out,
        "{:5} {:12.6} {:12.6} {:12.6}",
        natoms,
        data.grid.origin[0] * inv_scale,
        data.grid.origin[1] * inv_scale,
        data.grid.origin[2] * inv_scale
    );

    for i in 0..3 {
        let _ = writeln!(
            out,
            "{:5} {:12.6} {:12.6} {:12.6}",
            data.grid.dims[i],
            data.grid.axis_vectors[i][0] * inv_scale,
            data.grid.axis_vectors[i][1] * inv_scale,
            data.grid.axis_vectors[i][2] * inv_scale
        );
    }

    for atom in &data.atoms {
        let _ = writeln!(
            out,
            "{:5} {:12.6} {:12.6} {:12.6} {:12.6}",
            atom.atomic_number,
            atom.charge,
            atom.position[0] * inv_scale,
            atom.position[1] * inv_scale,
            atom.position[2] * inv_scale
        );
    }

    let mut col = 0;
    for &v in &data.grid.data {
        let _ = write!(out, " {v:13.5E}");
        col += 1;
        if col == 6 {
            let _ = writeln!(out);
            col = 0;
        }
    }
    if col != 0 {
        let _ = writeln!(out);
    }

    String::from_utf8(out).unwrap_or_default()
}
#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_CUBE_BOHR: &str = "Water density
Created by MolNova test
    1    1.000000    2.000000    3.000000
    2    0.500000    0.000000    0.000000
    2    0.000000    0.500000    0.000000
    2    0.000000    0.000000    0.500000
    8    8.000000    0.000000    1.000000    2.000000
  1.00000E-01  2.00000E-01  3.00000E-01  4.00000E-01  5.00000E-01  6.00000E-01
  7.00000E-01  8.00000E-01
";

    #[test]
    fn parse_and_write_cube_roundtrip_bohr_and_angstrom() {
        let parsed = parse_cube(SAMPLE_CUBE_BOHR).expect("sample Bohr CUBE parses");
        assert_eq!(parsed.title, "Water density");
        assert_eq!(parsed.comment, "Created by MolNova test");
        assert_eq!(parsed.grid.dims, [2, 2, 2]);
        assert!((parsed.grid.origin[0] - BOHR_TO_ANGSTROM).abs() < 1e-6);
        assert!((parsed.grid.axis_vectors[1][1] - 0.5 * BOHR_TO_ANGSTROM).abs() < 1e-6);
        assert_eq!(parsed.atoms.len(), 1);
        assert_eq!(parsed.atoms[0].atomic_number, 8);
        assert!((parsed.atoms[0].position[2] - 2.0 * BOHR_TO_ANGSTROM).abs() < 1e-6);
        assert_eq!(parsed.grid.data.len(), 8);

        let exported = write_cube(&parsed);
        let reparsed = parse_cube(&exported).expect("exported CUBE reparses");
        assert_eq!(reparsed.grid.dims, parsed.grid.dims);
        assert_eq!(reparsed.atoms.len(), 1);
        for (a, b) in parsed.grid.data.iter().zip(reparsed.grid.data.iter()) {
            assert!((a - b).abs() < 1e-5);
        }

        // Negative grid dimensions indicate Ångström (no Bohr scaling)
        let ang_cube = "Angstrom Cube
No scaling
    1    1.0    2.0    3.0
   -2    0.5    0.0    0.0
   -2    0.0    0.5    0.0
   -2    0.0    0.0    0.5
    6    6.0    1.5    2.5    3.5
0.0 1.0 2.0 3.0 4.0 5.0 6.0 7.0
";
        let ang = parse_cube(ang_cube).expect("Angstrom CUBE parses");
        assert_eq!(ang.grid.origin, [1.0, 2.0, 3.0]);
        assert_eq!(ang.grid.axis_vectors[0], [0.5, 0.0, 0.0]);
        assert_eq!(ang.atoms[0].position, [1.5, 2.5, 3.5]);
    }

    #[test]
    fn parse_cube_handles_negative_natoms_mo_header_and_multi_line_indices() {
        let mo_cube = "MO Cube
Two orbitals
   -1    0.0    0.0    0.0
    2    1.0    0.0    0.0
    1    0.0    1.0    0.0
    2    0.0    0.0    1.0
    1    1.0    0.0    0.0    0.0
    2   12
   13
  1.0  99.0  2.0  99.0  3.0  99.0  4.0  99.0
";
        let parsed = parse_cube(mo_cube).expect("MO CUBE parses");
        assert_eq!(parsed.orbital_index, Some(12));
        assert_eq!(parsed.orbital_indices, vec![12, 13]);
        assert_eq!(parsed.grid.data, vec![1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn parse_cube_rejects_empty_truncated_and_non_finite_inputs() {
        assert!(matches!(parse_cube("   
	 "), Err(CompatError::EmptyContent)));
        assert!(matches!(parse_cube("only title"), Err(CompatError::TruncatedData { .. })));

        let zero_dim = "t
c
0 0 0 0
0 1 0 0
1 0 1 0
1 0 0 1
1.0
";
        assert!(matches!(parse_cube(zero_dim), Err(CompatError::InvalidFormat { .. })));

        let nan_val = "t
c
0 0 0 0
2 1 0 0
1 0 1 0
1 0 0 1
NaN 1.0
";
        assert!(matches!(parse_cube(nan_val), Err(CompatError::InvalidFormat { .. })));

        let short_scalars = "t
c
0 0 0 0
2 1 0 0
2 0 1 0
1 0 0 1
1.0 2.0
";
        assert!(matches!(parse_cube(short_scalars), Err(CompatError::TruncatedData { .. })));
    }

    #[test]
    fn parse_cube_enforces_atom_and_voxel_security_limits() {
        let too_many_atoms = "t
c
10000001 0 0 0
2 1 0 0
2 0 1 0
2 0 0 1
";
        assert!(matches!(
            parse_cube(too_many_atoms),
            Err(CompatError::SecurityLimitExceeded(_))
        ));

        let giant_dims = "t
c
0 0 0 0
1000 1 0 0
1000 0 1 0
1000 0 0 1
";
        assert!(matches!(
            parse_cube(giant_dims),
            Err(CompatError::SecurityLimitExceeded(_))
        ));
    }

    #[test]
    fn parse_cube_streaming_to_disk_matches_in_memory_and_cleans_up() {
        let tmp_dir = std::env::temp_dir();
        let cube_path = tmp_dir.join(format!("molnova_cube_test_{}.cub", std::process::id()));
        let bin_path = tmp_dir.join(format!("molnova_cube_test_{}.bin", std::process::id()));
        std::fs::write(&cube_path, SAMPLE_CUBE_BOHR).expect("write temp cube");

        let in_mem = parse_cube(SAMPLE_CUBE_BOHR).expect("in-memory parse");
        let streamed =
            parse_cube_streaming_to_disk(&cube_path, &bin_path).expect("streaming parse");

        assert_eq!(streamed.grid.dims, in_mem.grid.dims);
        assert!((streamed.grid.min_value - 0.1).abs() < 1e-6);
        assert!((streamed.grid.max_value - 0.8).abs() < 1e-6);
        assert!((streamed.grid.mean_value - 0.45).abs() < 1e-5);
        assert!(streamed.grid.std_dev > 0.2);

        let _ = std::fs::remove_file(&cube_path);
        let _ = std::fs::remove_file(&bin_path);
    }
}
