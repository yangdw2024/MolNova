//! Gaussian CUBE Volumetric Data Parser and Exporter (F7-03)
//!
//! Standard Gaussian CUBE file format for quantum chemistry electron density,
//! molecular orbitals (HOMO/LUMO), and electrostatic potential.

use crate::error::CompatError;
use molnova_core::volume::{MAX_SAFE_VOXEL_COUNT, VolumeGrid};
use std::io::Write;

/// Conversion factor from Bohr (atomic units) to Ångströms
pub const BOHR_TO_ANGSTROM: f64 = 0.529177249;

/// Atom entry within a CUBE file
#[derive(Debug, Clone, PartialEq)]
pub struct CubeAtom {
    pub atomic_number: u8,
    pub charge: f64,
    pub position: [f64; 3], // In Ångströms
}

/// Parsed CUBE file representation
#[derive(Debug, Clone)]
pub struct CubeData {
    pub title: String,
    pub comment: String,
    pub atoms: Vec<CubeAtom>,
    pub grid: VolumeGrid,
    pub orbital_index: Option<i32>,
}

/// Parse Gaussian CUBE format from string
pub fn parse_cube(content: &str) -> Result<CubeData, CompatError> {
    if content.trim().is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut lines = content.lines().enumerate();

    // 1. Title and Comment lines
    let (_, title_line) = lines.next().ok_or(CompatError::TruncatedData {
        format: "CUBE",
        expected: "Line 1 title".to_string(),
        found: "EOF".to_string(),
    })?;
    let (_, comment_line) = lines.next().ok_or(CompatError::TruncatedData {
        format: "CUBE",
        expected: "Line 2 comment".to_string(),
        found: "EOF".to_string(),
    })?;

    // 2. Natoms and Origin
    let (l3_idx, l3) = lines.next().ok_or(CompatError::TruncatedData {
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
                l3
            ),
        });
    }

    let raw_natoms: i32 = t3[0].parse().map_err(|e| CompatError::InvalidFormat {
        format: "CUBE",
        line: l3_idx + 1,
        message: format!("Invalid natoms '{}': {}", t3[0], e),
    })?;
    let natoms = raw_natoms.unsigned_abs() as usize;
    let has_extra_header = raw_natoms < 0;

    let ox: f64 = t3[1].parse().unwrap_or(0.0);
    let oy: f64 = t3[2].parse().unwrap_or(0.0);
    let oz: f64 = t3[3].parse().unwrap_or(0.0);

    // 3. Grid vectors (nx, ny, nz and basis vectors)
    let mut dims = [0usize; 3];
    let mut raw_vectors = [[0.0f64; 3]; 3];
    let mut is_angstrom = false;

    for i in 0..3 {
        let (li_idx, li) = lines.next().ok_or(CompatError::TruncatedData {
            format: "CUBE",
            expected: format!("Grid axis definition line {}", i + 1),
            found: "EOF".to_string(),
        })?;
        let tokens: Vec<&str> = li.split_whitespace().collect();
        if tokens.len() < 4 {
            return Err(CompatError::InvalidFormat {
                format: "CUBE",
                line: li_idx + 1,
                message: format!("Grid axis requires N and 3 floats, found '{}'", li),
            });
        }
        let raw_n: i32 = tokens[0].parse().map_err(|e| CompatError::InvalidFormat {
            format: "CUBE",
            line: li_idx + 1,
            message: format!("Invalid grid count '{}': {}", tokens[0], e),
        })?;

        if raw_n < 0 {
            // Negative N indicates grid vectors are already in Ångströms
            is_angstrom = true;
            dims[i] = raw_n.unsigned_abs() as usize;
        } else {
            dims[i] = raw_n as usize;
        }

        if dims[i] == 0 {
            return Err(CompatError::InvalidFormat {
                format: "CUBE",
                line: li_idx + 1,
                message: format!("Grid dimension cannot be zero on axis {}", i),
            });
        }

        for j in 0..3 {
            raw_vectors[i][j] = tokens[j + 1].parse::<f64>().unwrap_or(0.0);
        }
    }

    let unit_scale = if is_angstrom { 1.0 } else { BOHR_TO_ANGSTROM };
    let origin = [ox * unit_scale, oy * unit_scale, oz * unit_scale];
    let mut axis_vectors = [[0.0f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            axis_vectors[i][j] = raw_vectors[i][j] * unit_scale;
        }
    }

    // 4. Atoms
    let mut atoms = Vec::with_capacity(natoms);
    for i in 0..natoms {
        let (ai_idx, ai) = lines.next().ok_or(CompatError::TruncatedData {
            format: "CUBE",
            expected: format!("{} atom coordinate rows", natoms),
            found: format!("{} rows before EOF", i),
        })?;
        let tokens: Vec<&str> = ai.split_whitespace().collect();
        if tokens.len() < 5 {
            return Err(CompatError::InvalidFormat {
                format: "CUBE",
                line: ai_idx + 1,
                message: format!("Atom line requires 5 tokens, found '{}'", ai),
            });
        }
        let atomic_num = tokens[0].parse::<u8>().unwrap_or(0);
        let charge = tokens[1].parse::<f64>().unwrap_or(0.0);
        let ax = tokens[2].parse::<f64>().unwrap_or(0.0) * unit_scale;
        let ay = tokens[3].parse::<f64>().unwrap_or(0.0) * unit_scale;
        let az = tokens[4].parse::<f64>().unwrap_or(0.0) * unit_scale;

        atoms.push(CubeAtom {
            atomic_number: atomic_num,
            charge,
            position: [ax, ay, az],
        });
    }

    // 5. Optional extra line if natoms < 0 (orbital specification)
    let mut orbital_index = None;
    if has_extra_header {
        let (_, extra_line) = lines.next().ok_or(CompatError::TruncatedData {
            format: "CUBE",
            expected: "Orbital header line".to_string(),
            found: "EOF".to_string(),
        })?;
        let tokens: Vec<&str> = extra_line.split_whitespace().collect();
        if tokens.len() >= 2 {
            orbital_index = tokens[1].parse::<i32>().ok();
        } else if !tokens.is_empty() {
            orbital_index = tokens[0].parse::<i32>().ok();
        }
    }

    // 6. Volumetric Scalar Grid Values
    let total_voxels = dims[0]
        .checked_mul(dims[1])
        .and_then(|xy| xy.checked_mul(dims[2]))
        .ok_or_else(|| CompatError::SecurityLimitExceeded(format!("Dims {:?} overflow", dims)))?;

    if total_voxels > MAX_SAFE_VOXEL_COUNT {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "Total voxels {} exceeds safe limit {}",
            total_voxels, MAX_SAFE_VOXEL_COUNT
        )));
    }

    let mut data = Vec::with_capacity(total_voxels);
    for (line_idx, line) in lines {
        for token in line.split_whitespace() {
            let val = token
                .parse::<f32>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "CUBE",
                    line: line_idx + 1,
                    message: format!("Invalid scalar float '{}': {}", token, e),
                })?;
            data.push(val);
            if data.len() == total_voxels {
                break;
            }
        }
        if data.len() == total_voxels {
            break;
        }
    }

    if data.len() < total_voxels {
        return Err(CompatError::TruncatedData {
            format: "CUBE",
            expected: format!("{} volumetric scalar values", total_voxels),
            found: format!("{} values before EOF", data.len()),
        });
    }

    let title_name = title_line.trim();
    let grid_name = if title_name.is_empty() {
        "Gaussian CUBE Grid".to_string()
    } else {
        title_name.to_string()
    };

    let grid = VolumeGrid::new(dims, origin, axis_vectors, data, grid_name)?;

    Ok(CubeData {
        title: title_line.trim().to_string(),
        comment: comment_line.trim().to_string(),
        atoms,
        grid,
        orbital_index,
    })
}

/// Export VolumeGrid and atoms to Gaussian CUBE format string
pub fn write_cube(data: &CubeData) -> String {
    let mut out = Vec::new();
    let natoms = data.atoms.len() as i32;
    let inv_scale = 1.0 / BOHR_TO_ANGSTROM;

    writeln!(out, "{}", data.title).unwrap();
    writeln!(out, "{}", data.comment).unwrap();
    writeln!(
        out,
        "{:5} {:12.6} {:12.6} {:12.6}",
        natoms,
        data.grid.origin[0] * inv_scale,
        data.grid.origin[1] * inv_scale,
        data.grid.origin[2] * inv_scale
    )
    .unwrap();

    for i in 0..3 {
        writeln!(
            out,
            "{:5} {:12.6} {:12.6} {:12.6}",
            data.grid.dims[i],
            data.grid.axis_vectors[i][0] * inv_scale,
            data.grid.axis_vectors[i][1] * inv_scale,
            data.grid.axis_vectors[i][2] * inv_scale
        )
        .unwrap();
    }

    for atom in &data.atoms {
        writeln!(
            out,
            "{:5} {:12.6} {:12.6} {:12.6} {:12.6}",
            atom.atomic_number,
            atom.charge,
            atom.position[0] * inv_scale,
            atom.position[1] * inv_scale,
            atom.position[2] * inv_scale
        )
        .unwrap();
    }

    // Grid values: 6 floats per line
    let mut col = 0;
    for &v in &data.grid.data {
        write!(out, " {:13.5E}", v).unwrap();
        col += 1;
        if col == 6 {
            writeln!(out).unwrap();
            col = 0;
        }
    }
    if col != 0 {
        writeln!(out).unwrap();
    }

    String::from_utf8(out).unwrap_or_default()
}
