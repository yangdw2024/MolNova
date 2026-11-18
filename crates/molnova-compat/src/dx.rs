//! OpenDX Volumetric Scalar Field Parser and Exporter (F7-03)
//!
//! Standard OpenDX format for electrostatic potential (APBS) and continuum solvent grids.

use crate::error::CompatError;
use molnova_core::volume::{MAX_SAFE_VOXEL_COUNT, VolumeGrid};
use std::io::Write;

/// Parse OpenDX scalar field from string
pub fn parse_dx(content: &str) -> Result<VolumeGrid, CompatError> {
    if content.trim().is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut dims = [0usize; 3];
    let mut origin = [0.0f64; 3];
    let mut axis_vectors = [[0.0f64; 3]; 3];
    let mut expected_items = 0usize;
    let mut delta_row = 0;
    let mut reading_data = false;
    let mut data = Vec::new();
    let mut comment_lines = Vec::new();

    for (line_idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Comment line
        if trimmed.starts_with('#') {
            comment_lines.push(trimmed.trim_start_matches('#').trim().to_string());
            continue;
        }

        if reading_data {
            // Check if we hit an attribute or object line indicating end of array
            if (trimmed.starts_with("attribute")
                || trimmed.starts_with("object")
                || trimmed.starts_with("component"))
                && data.len() == expected_items
            {
                break;
            }

            for tok in trimmed.split_whitespace() {
                if data.len() == expected_items {
                    break;
                }
                let val = tok.parse::<f32>().map_err(|e| CompatError::InvalidFormat {
                    format: "OpenDX",
                    line: line_idx + 1,
                    message: format!("Invalid scalar value '{}': {}", tok, e),
                })?;
                data.push(val);
            }

            if data.len() == expected_items {
                break;
            }
            continue;
        }

        let tokens: Vec<&str> = trimmed.split_whitespace().collect();

        // 1. object 1 class gridpositions counts nx ny nz
        if tokens.len() >= 8
            && tokens[0] == "object"
            && tokens[2] == "class"
            && tokens[3] == "gridpositions"
            && tokens[4] == "counts"
        {
            dims[0] = tokens[5].parse().map_err(|e| CompatError::InvalidFormat {
                format: "OpenDX",
                line: line_idx + 1,
                message: format!("Invalid nx '{}': {}", tokens[5], e),
            })?;
            dims[1] = tokens[6].parse().map_err(|e| CompatError::InvalidFormat {
                format: "OpenDX",
                line: line_idx + 1,
                message: format!("Invalid ny '{}': {}", tokens[6], e),
            })?;
            dims[2] = tokens[7].parse().map_err(|e| CompatError::InvalidFormat {
                format: "OpenDX",
                line: line_idx + 1,
                message: format!("Invalid nz '{}': {}", tokens[7], e),
            })?;
            continue;
        }

        // 2. origin ox oy oz
        if tokens.len() >= 4 && tokens[0] == "origin" {
            origin[0] = tokens[1].parse().unwrap_or(0.0);
            origin[1] = tokens[2].parse().unwrap_or(0.0);
            origin[2] = tokens[3].parse().unwrap_or(0.0);
            continue;
        }

        // 3. delta dx dy dz (3 successive lines)
        if tokens.len() >= 4 && tokens[0] == "delta" && delta_row < 3 {
            axis_vectors[delta_row][0] = tokens[1].parse().unwrap_or(0.0);
            axis_vectors[delta_row][1] = tokens[2].parse().unwrap_or(0.0);
            axis_vectors[delta_row][2] = tokens[3].parse().unwrap_or(0.0);
            delta_row += 1;
            continue;
        }

        // 4. object 3 class array type double rank 0 items N data follows
        if tokens.len() >= 7
            && tokens[0] == "object"
            && tokens.contains(&"items")
            && tokens.contains(&"follows")
        {
            let items_idx = tokens.iter().position(|&s| s == "items").unwrap();
            if items_idx + 1 < tokens.len() {
                expected_items =
                    tokens[items_idx + 1]
                        .parse()
                        .map_err(|e| CompatError::InvalidFormat {
                            format: "OpenDX",
                            line: line_idx + 1,
                            message: format!(
                                "Invalid items count '{}': {}",
                                tokens[items_idx + 1],
                                e
                            ),
                        })?;
            }

            let total_voxels = dims[0]
                .checked_mul(dims[1])
                .and_then(|xy| xy.checked_mul(dims[2]))
                .ok_or_else(|| {
                    CompatError::SecurityLimitExceeded(format!("Dims {:?} overflow", dims))
                })?;

            if expected_items != total_voxels {
                return Err(CompatError::InvalidFormat {
                    format: "OpenDX",
                    line: line_idx + 1,
                    message: format!(
                        "Mismatch between items count {} and grid dims product {}",
                        expected_items, total_voxels
                    ),
                });
            }

            if total_voxels > MAX_SAFE_VOXEL_COUNT {
                return Err(CompatError::SecurityLimitExceeded(format!(
                    "Total voxels {} exceeds safe limit {}",
                    total_voxels, MAX_SAFE_VOXEL_COUNT
                )));
            }

            data.reserve(expected_items);
            reading_data = true;

            // In case data follows on the same line after 'follows'
            let follows_idx = tokens.iter().position(|&s| s == "follows").unwrap();
            for &tok in &tokens[follows_idx + 1..] {
                let val = tok.parse::<f32>().map_err(|e| CompatError::InvalidFormat {
                    format: "OpenDX",
                    line: line_idx + 1,
                    message: format!("Invalid scalar float '{}': {}", tok, e),
                })?;
                data.push(val);
            }
        }
    }

    if dims[0] == 0 || dims[1] == 0 || dims[2] == 0 {
        return Err(CompatError::InvalidFormat {
            format: "OpenDX",
            line: 0,
            message: "Missing or invalid gridpositions counts in OpenDX file".to_string(),
        });
    }

    if data.len() < expected_items {
        return Err(CompatError::TruncatedData {
            format: "OpenDX",
            expected: format!("{} scalar items", expected_items),
            found: format!("{} items before EOF", data.len()),
        });
    }

    let name = if comment_lines.is_empty() {
        "OpenDX Scalar Field".to_string()
    } else {
        comment_lines.join("; ")
    };

    let grid = VolumeGrid::new(dims, origin, axis_vectors, data, name)?;
    Ok(grid)
}

/// Export VolumeGrid to OpenDX format string
pub fn write_dx(grid: &VolumeGrid) -> String {
    let mut out = Vec::new();
    writeln!(out, "# OpenDX grid exported by MolNova").unwrap();
    writeln!(out, "# Name: {}", grid.name).unwrap();
    writeln!(
        out,
        "object 1 class gridpositions counts {} {} {}",
        grid.dims[0], grid.dims[1], grid.dims[2]
    )
    .unwrap();
    writeln!(
        out,
        "origin {:12.6E} {:12.6E} {:12.6E}",
        grid.origin[0], grid.origin[1], grid.origin[2]
    )
    .unwrap();
    for i in 0..3 {
        writeln!(
            out,
            "delta {:12.6E} {:12.6E} {:12.6E}",
            grid.axis_vectors[i][0], grid.axis_vectors[i][1], grid.axis_vectors[i][2]
        )
        .unwrap();
    }
    writeln!(
        out,
        "object 2 class gridconnections counts {} {} {}",
        grid.dims[0], grid.dims[1], grid.dims[2]
    )
    .unwrap();
    writeln!(
        out,
        "object 3 class array type float rank 0 items {} data follows",
        grid.data.len()
    )
    .unwrap();

    let mut col = 0;
    for &v in &grid.data {
        write!(out, " {:12.5E}", v).unwrap();
        col += 1;
        if col == 3 {
            writeln!(out).unwrap();
            col = 0;
        }
    }
    if col != 0 {
        writeln!(out).unwrap();
    }

    writeln!(out, "attribute \"dep\" string \"positions\"").unwrap();
    writeln!(
        out,
        "object \"regular positions regular connections\" class field"
    )
    .unwrap();
    writeln!(out, "component \"positions\" value 1").unwrap();
    writeln!(out, "component \"connections\" value 2").unwrap();
    writeln!(out, "component \"data\" value 3").unwrap();

    String::from_utf8(out).unwrap_or_default()
}
