//! OpenDX Volumetric Scalar Field Parser, Streaming Disk Loader, and Exporter (F7-03 / P6-07)
//!
//! Standard OpenDX format for electrostatic potential (APBS) and continuum solvent grids:
//! - Strictly parses `counts`, `origin`, 3 `delta` vectors (including negative steps & skewed axes), and `array`
//! - Rejects NaN/Inf values, missing `delta` rows, and item count mismatches with line numbers
//! - Provides [`parse_dx_streaming_to_disk`] to stream large grids to disk without copying full grid to RAM

use crate::error::CompatError;
use molnova_core::volume::{MAX_SAFE_VOXEL_COUNT, VolumeGrid, VolumeLengthUnit};
use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::Path;

fn parse_finite_f64(tok: &str, line: usize, field: &str) -> Result<f64, CompatError> {
    let v = tok.parse::<f64>().map_err(|e| CompatError::InvalidFormat {
        format: "OpenDX",
        line,
        message: format!("Invalid {field} '{tok}': {e}"),
    })?;
    if !v.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "OpenDX",
            line,
            message: format!("Non-finite {field} '{tok}'"),
        });
    }
    Ok(v)
}

/// Parse OpenDX scalar field from string into an in-memory `VolumeGrid`
pub fn parse_dx(content: &str) -> Result<VolumeGrid, CompatError> {
    if content.trim().is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut dims = [0usize; 3];
    let mut origin = [0.0f64; 3];
    let mut has_origin = false;
    let mut axis_vectors = [[0.0f64; 3]; 3];
    let mut expected_items = 0usize;
    let mut delta_row = 0usize;
    let mut reading_data = false;
    let mut data = Vec::new();
    let mut comment_lines = Vec::new();

    for (line_idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed.starts_with('#') {
            comment_lines.push(trimmed.trim_start_matches('#').trim().to_string());
            continue;
        }

        if reading_data {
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
                    message: format!("Invalid scalar value '{tok}': {e}"),
                })?;
                if !val.is_finite() {
                    return Err(CompatError::InvalidFormat {
                        format: "OpenDX",
                        line: line_idx + 1,
                        message: format!("Non-finite scalar value '{tok}' in OpenDX array"),
                    });
                }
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
            for i in 0..3 {
                dims[i] = tokens[5 + i]
                    .parse()
                    .map_err(|e| CompatError::InvalidFormat {
                        format: "OpenDX",
                        line: line_idx + 1,
                        message: format!("Invalid grid count '{}': {e}", tokens[5 + i]),
                    })?;
            }
            continue;
        }

        // 2. origin ox oy oz
        if tokens.len() >= 4 && tokens[0] == "origin" {
            for i in 0..3 {
                origin[i] = parse_finite_f64(tokens[1 + i], line_idx + 1, "origin")?;
            }
            has_origin = true;
            continue;
        }

        // 3. delta dx dy dz (3 successive lines)
        if tokens.len() >= 4 && tokens[0] == "delta" && delta_row < 3 {
            for i in 0..3 {
                axis_vectors[delta_row][i] =
                    parse_finite_f64(tokens[1 + i], line_idx + 1, "delta")?;
            }
            delta_row += 1;
            continue;
        }

        // 4. object 3 class array type double rank 0 items N data follows
        if tokens.len() >= 7
            && tokens[0] == "object"
            && tokens.contains(&"items")
            && tokens.contains(&"follows")
        {
            let Some(items_idx) = tokens.iter().position(|&s| s == "items") else {
                continue;
            };
            if items_idx + 1 < tokens.len() {
                expected_items =
                    tokens[items_idx + 1]
                        .parse()
                        .map_err(|e| CompatError::InvalidFormat {
                            format: "OpenDX",
                            line: line_idx + 1,
                            message: format!(
                                "Invalid items count '{}': {e}",
                                tokens[items_idx + 1]
                            ),
                        })?;
            }

            let total_voxels = dims[0]
                .checked_mul(dims[1])
                .and_then(|xy| xy.checked_mul(dims[2]))
                .ok_or_else(|| {
                    CompatError::SecurityLimitExceeded(format!("Dims {dims:?} overflow"))
                })?;

            if expected_items != total_voxels {
                return Err(CompatError::InvalidFormat {
                    format: "OpenDX",
                    line: line_idx + 1,
                    message: format!(
                        "Mismatch between items count {expected_items} and grid dims product {total_voxels}"
                    ),
                });
            }

            if total_voxels > MAX_SAFE_VOXEL_COUNT {
                return Err(CompatError::SecurityLimitExceeded(format!(
                    "Total voxels {total_voxels} exceeds safe limit {MAX_SAFE_VOXEL_COUNT}"
                )));
            }

            data.reserve(expected_items);
            reading_data = true;

            let Some(follows_idx) = tokens.iter().position(|&s| s == "follows") else {
                continue;
            };
            for &tok in &tokens[follows_idx + 1..] {
                let val = tok.parse::<f32>().map_err(|e| CompatError::InvalidFormat {
                    format: "OpenDX",
                    line: line_idx + 1,
                    message: format!("Invalid scalar float '{tok}': {e}"),
                })?;
                if !val.is_finite() {
                    return Err(CompatError::InvalidFormat {
                        format: "OpenDX",
                        line: line_idx + 1,
                        message: format!("Non-finite scalar float '{tok}'"),
                    });
                }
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
    if !has_origin || delta_row < 3 {
        return Err(CompatError::InvalidFormat {
            format: "OpenDX",
            line: 0,
            message: format!(
                "Incomplete OpenDX grid definition: has_origin={has_origin}, delta_rows={delta_row} (expected 3)"
            ),
        });
    }
    if data.len() < expected_items {
        return Err(CompatError::TruncatedData {
            format: "OpenDX",
            expected: format!("{expected_items} scalar items"),
            found: format!("{} items before EOF", data.len()),
        });
    }

    let name = if comment_lines.is_empty() {
        "OpenDX Scalar Field".to_string()
    } else {
        comment_lines.join("; ")
    };

    let grid = VolumeGrid::new_with_unit(
        dims,
        origin,
        axis_vectors,
        data,
        VolumeLengthUnit::Angstrom,
        name,
    )?;
    Ok(grid)
}

/// Stream-parse an OpenDX file directly to a disk-backed `f32` LE file (P6-07)
///
/// Computes min/max/mean/std via Welford streaming in O(1) RAM without copying all voxels into RAM.
pub fn parse_dx_streaming_to_disk(
    dx_path: impl AsRef<Path>,
    backing_path: impl AsRef<Path>,
) -> Result<VolumeGrid, CompatError> {
    let file = File::open(dx_path.as_ref()).map_err(|e| CompatError::InvalidFormat {
        format: "OpenDX",
        line: 0,
        message: format!("Failed to open OpenDX file: {e}"),
    })?;
    let mut reader = BufReader::new(file);
    let out_file = File::create(backing_path.as_ref()).map_err(|e| CompatError::InvalidFormat {
        format: "OpenDX",
        line: 0,
        message: format!("Failed to create disk backing file: {e}"),
    })?;
    let mut stream = DxDiskStream::new(BufWriter::with_capacity(64 * 1024, out_file));

    let mut dims = [0usize; 3];
    let mut origin = [0.0f64; 3];
    let mut has_origin = false;
    let mut axis_vectors = [[0.0f64; 3]; 3];
    let mut expected_items = 0usize;
    let mut delta_row = 0usize;
    let mut reading_data = false;
    let mut comment_lines = Vec::new();

    let mut line_buf = String::new();
    let mut line_no = 0usize;

    loop {
        line_buf.clear();
        let n = reader
            .read_line(&mut line_buf)
            .map_err(|e| CompatError::InvalidFormat {
                format: "OpenDX",
                line: line_no + 1,
                message: format!("I/O error reading OpenDX: {e}"),
            })?;
        if n == 0 {
            break;
        }
        line_no += 1;
        let trimmed = line_buf.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') {
            comment_lines.push(trimmed.trim_start_matches('#').trim().to_string());
            continue;
        }

        if reading_data {
            if (trimmed.starts_with("attribute")
                || trimmed.starts_with("object")
                || trimmed.starts_with("component"))
                && stream.written == expected_items
            {
                break;
            }
            for tok in trimmed.split_whitespace() {
                if stream.written == expected_items {
                    break;
                }
                stream.push_scalar(tok, line_no)?;
            }
            if stream.written == expected_items {
                break;
            }
            continue;
        }

        let tokens: Vec<&str> = trimmed.split_whitespace().collect();
        if tokens.len() >= 8
            && tokens[0] == "object"
            && tokens[2] == "class"
            && tokens[3] == "gridpositions"
            && tokens[4] == "counts"
        {
            for i in 0..3 {
                dims[i] = tokens[5 + i]
                    .parse()
                    .map_err(|e| CompatError::InvalidFormat {
                        format: "OpenDX",
                        line: line_no,
                        message: format!("Invalid grid count '{}': {e}", tokens[5 + i]),
                    })?;
            }
            continue;
        }
        if tokens.len() >= 4 && tokens[0] == "origin" {
            for i in 0..3 {
                origin[i] = parse_finite_f64(tokens[1 + i], line_no, "origin")?;
            }
            has_origin = true;
            continue;
        }
        if tokens.len() >= 4 && tokens[0] == "delta" && delta_row < 3 {
            for i in 0..3 {
                axis_vectors[delta_row][i] = parse_finite_f64(tokens[1 + i], line_no, "delta")?;
            }
            delta_row += 1;
            continue;
        }
        if tokens.len() >= 7
            && tokens[0] == "object"
            && tokens.contains(&"items")
            && tokens.contains(&"follows")
        {
            let Some(items_idx) = tokens.iter().position(|&s| s == "items") else {
                continue;
            };
            expected_items =
                tokens[items_idx + 1]
                    .parse()
                    .map_err(|e| CompatError::InvalidFormat {
                        format: "OpenDX",
                        line: line_no,
                        message: format!("Invalid items count '{}': {e}", tokens[items_idx + 1]),
                    })?;
            let total_voxels = dims[0]
                .checked_mul(dims[1])
                .and_then(|xy| xy.checked_mul(dims[2]))
                .ok_or_else(|| {
                    CompatError::SecurityLimitExceeded(format!("Dims {dims:?} overflow"))
                })?;
            if expected_items != total_voxels {
                return Err(CompatError::InvalidFormat {
                    format: "OpenDX",
                    line: line_no,
                    message: format!(
                        "Mismatch between items count {expected_items} and grid dims product {total_voxels}"
                    ),
                });
            }
            reading_data = true;
            let Some(follows_idx) = tokens.iter().position(|&s| s == "follows") else {
                continue;
            };
            for &tok in &tokens[follows_idx + 1..] {
                if stream.written < expected_items {
                    stream.push_scalar(tok, line_no)?;
                }
            }
        }
    }

    stream.flush(line_no)?;

    if dims[0] == 0 || dims[1] == 0 || dims[2] == 0 || !has_origin || delta_row < 3 {
        return Err(CompatError::InvalidFormat {
            format: "OpenDX",
            line: 0,
            message: "Incomplete OpenDX header".to_string(),
        });
    }
    if stream.written < expected_items {
        return Err(CompatError::TruncatedData {
            format: "OpenDX",
            expected: format!("{expected_items} scalar items"),
            found: format!("{} items before EOF", stream.written),
        });
    }

    let std_dev = (stream.m2 / (stream.written as f64)).sqrt() as f32;
    let name = if comment_lines.is_empty() {
        "OpenDX Disk-Backed Scalar Field".to_string()
    } else {
        comment_lines.join("; ")
    };

    let grid = VolumeGrid::from_disk_f32_le(
        dims,
        origin,
        axis_vectors,
        backing_path.as_ref().to_path_buf(),
        0,
        if stream.min_v.is_infinite() {
            0.0
        } else {
            stream.min_v
        },
        if stream.max_v.is_infinite() {
            0.0
        } else {
            stream.max_v
        },
        stream.mean as f32,
        std_dev,
        VolumeLengthUnit::Angstrom,
        name,
    )?;
    Ok(grid)
}

struct DxDiskStream<W: Write> {
    writer: W,
    written: usize,
    min_v: f32,
    max_v: f32,
    mean: f64,
    m2: f64,
}

impl<W: Write> DxDiskStream<W> {
    fn new(writer: W) -> Self {
        Self {
            writer,
            written: 0,
            min_v: f32::INFINITY,
            max_v: f32::NEG_INFINITY,
            mean: 0.0,
            m2: 0.0,
        }
    }

    fn push_scalar(&mut self, tok: &str, lno: usize) -> Result<(), CompatError> {
        let val = tok.parse::<f32>().map_err(|e| CompatError::InvalidFormat {
            format: "OpenDX",
            line: lno,
            message: format!("Invalid scalar value '{tok}': {e}"),
        })?;
        if !val.is_finite() {
            return Err(CompatError::InvalidFormat {
                format: "OpenDX",
                line: lno,
                message: format!("Non-finite scalar value '{tok}'"),
            });
        }
        self.writer
            .write_all(&val.to_le_bytes())
            .map_err(|e| CompatError::InvalidFormat {
                format: "OpenDX",
                line: lno,
                message: format!("Write disk backing failed: {e}"),
            })?;
        self.written += 1;
        if val < self.min_v {
            self.min_v = val;
        }
        if val > self.max_v {
            self.max_v = val;
        }
        let x = val as f64;
        let d = x - self.mean;
        self.mean += d / (self.written as f64);
        self.m2 += d * (x - self.mean);
        Ok(())
    }

    fn flush(&mut self, lno: usize) -> Result<(), CompatError> {
        self.writer.flush().map_err(|e| CompatError::InvalidFormat {
            format: "OpenDX",
            line: lno,
            message: format!("Flush disk backing failed: {e}"),
        })
    }
}

/// Export VolumeGrid to OpenDX format string
pub fn write_dx(grid: &VolumeGrid) -> String {
    let mut out = Vec::new();
    let _ = writeln!(out, "# OpenDX grid exported by MolNova");
    let _ = writeln!(out, "# Name: {}", grid.name);
    let _ = writeln!(
        out,
        "object 1 class gridpositions counts {} {} {}",
        grid.dims[0], grid.dims[1], grid.dims[2]
    );
    let _ = writeln!(
        out,
        "origin {:12.6E} {:12.6E} {:12.6E}",
        grid.origin[0], grid.origin[1], grid.origin[2]
    );
    for axis in &grid.axis_vectors {
        let _ = writeln!(
            out,
            "delta {:12.6E} {:12.6E} {:12.6E}",
            axis[0], axis[1], axis[2]
        );
    }
    let _ = writeln!(
        out,
        "object 2 class gridconnections counts {} {} {}",
        grid.dims[0], grid.dims[1], grid.dims[2]
    );
    let _ = writeln!(
        out,
        "object 3 class array type float rank 0 items {} data follows",
        grid.data.len()
    );

    let mut col = 0;
    for &v in &grid.data {
        let _ = write!(out, " {v:12.5E}");
        col += 1;
        if col == 3 {
            let _ = writeln!(out);
            col = 0;
        }
    }
    if col != 0 {
        let _ = writeln!(out);
    }

    let _ = writeln!(out, "attribute \"dep\" string \"positions\"");
    let _ = writeln!(
        out,
        "object \"regular positions regular connections\" class field"
    );
    let _ = writeln!(out, "component \"positions\" value 1");
    let _ = writeln!(out, "component \"connections\" value 2");
    let _ = writeln!(out, "component \"data\" value 3");

    String::from_utf8(out).unwrap_or_default()
}

#[cfg(test)]
mod verify_p6_07_tests {
    use super::*;
    use crate::cube::{BOHR_TO_ANGSTROM, parse_cube, parse_cube_streaming_to_disk};
    use molnova_core::atom::ElementIndex;
    use molnova_core::molecule::Molecule;
    use molnova_core::volume::VolumeValueSource;
    use molnova_render::{
        GpuScene, RenderContext, RepresentationMode, SceneRenderer, save_texture_rgba8_png,
    };

    #[test]
    fn verify_p6_07_cube_dx_sampling_units_negative_step_and_disk_streaming() {
        // 1. 正例 A：2x2x2 Gaussian CUBE (Bohr 单位 + 负 natoms=-2 MO 轨道头 + X 轴负步长)
        let cube_bohr = "\
2x2x2 Bohr MO CUBE with Negative X Step
Signed natoms=-2 orbital 5
   -2   1.000000   2.000000   3.000000
    2  -0.500000   0.000000   0.000000
    2   0.000000   0.500000   0.000000
    2   0.000000   0.000000   0.500000
    8   8.000000   0.000000   0.000000   0.000000
    1   1.000000   1.000000   0.000000   0.000000
    1    5
  0.0  1.0  2.0  3.0  4.0  5.0
  6.0  7.0
";
        let c_bohr = parse_cube(cube_bohr).expect("parse Bohr 2x2x2 CUBE");
        assert_eq!(c_bohr.atoms.len(), 2);
        assert_eq!(c_bohr.orbital_index, Some(5));
        assert_eq!(c_bohr.grid.source_unit, VolumeLengthUnit::Bohr);
        assert_eq!(c_bohr.grid.dims, [2, 2, 2]);
        assert!((c_bohr.grid.origin[0] - 1.0 * BOHR_TO_ANGSTROM).abs() < 1e-9);
        assert!((c_bohr.grid.basis[0][0] - (-0.5 * BOHR_TO_ANGSTROM)).abs() < 1e-9);
        assert!((c_bohr.atoms[1].position[0] - 1.0 * BOHR_TO_ANGSTROM).abs() < 1e-9);
        // 2x2x2 已知采样点顺序校验: index = (ix * 2 + iy) * 2 + iz
        for ix in 0..2 {
            for iy in 0..2 {
                for iz in 0..2 {
                    let expected = (ix * 4 + iy * 2 + iz) as f32;
                    assert_eq!(c_bohr.grid.get(ix, iy, iz), Some(expected));
                }
            }
        }
        // 负步长坐标与包围盒校验
        let p100 = c_bohr.grid.voxel_coord(1, 0, 0);
        assert!(p100[0] < c_bohr.grid.origin[0]);
        let (bmin, bmax) = c_bohr.grid.bounds();
        assert!((bmin[0] - 0.5 * BOHR_TO_ANGSTROM).abs() < 1e-9);
        assert!((bmax[0] - 1.0 * BOHR_TO_ANGSTROM).abs() < 1e-9);

        // 2. 正例 B：2x2x2 Gaussian CUBE (负 voxel 计数 N=-2 => 显式 Ångström 单位，不乘 Bohr 系数)
        let cube_ang = "\
2x2x2 Angstrom CUBE
Negative N means Angstrom
    1   1.0   2.0   3.0
   -2   0.5   0.0   0.0
   -2   0.0   0.5   0.0
   -2   0.0   0.0   0.5
    6   6.0   1.0   2.0   3.0
  10.0 11.0 12.0 13.0 14.0 15.0 16.0 17.0
";
        let c_ang = parse_cube(cube_ang).expect("parse Angstrom 2x2x2 CUBE");
        assert_eq!(c_ang.grid.source_unit, VolumeLengthUnit::Angstrom);
        assert!((c_ang.grid.origin[0] - 1.0).abs() < 1e-9);
        assert!((c_ang.grid.basis[0][0] - 0.5).abs() < 1e-9);
        assert_eq!(c_ang.grid.get(1, 1, 1), Some(17.0));

        // 3. 正例 C：2x2x2 OpenDX 含负 Z 步长 (delta 0 0 -1.25) 与已知采样点
        let dx_2x2x2 = "\
# OpenDX 2x2x2 negative Z step
object 1 class gridpositions counts 2 2 2
origin 0.0 0.0 5.0
delta 1.0 0.0 0.0
delta 0.0 2.0 0.0
delta 0.0 0.0 -1.25
object 2 class gridconnections counts 2 2 2
object 3 class array type double rank 0 items 8 data follows
  1.0 2.0 3.0
  4.0 5.0 6.0
  7.0 8.0
";
        let dx_grid = parse_dx(dx_2x2x2).expect("parse 2x2x2 OpenDX");
        assert_eq!(dx_grid.dims, [2, 2, 2]);
        assert_eq!(dx_grid.get(0, 0, 0), Some(1.0));
        assert_eq!(dx_grid.get(0, 0, 1), Some(2.0));
        assert_eq!(dx_grid.get(0, 1, 0), Some(3.0));
        assert_eq!(dx_grid.get(1, 1, 1), Some(8.0));
        assert!((dx_grid.voxel_coord(0, 0, 1)[2] - 3.75).abs() < 1e-9);
        let (dx_min, dx_max) = dx_grid.bounds();
        assert!((dx_min[2] - 3.75).abs() < 1e-9);
        assert!((dx_max[2] - 5.0).abs() < 1e-9);

        // 4. 正例 D：大网格流式磁盘存储 (不复制全部体素到内存 data Vec)
        let tmp = tempfile::tempdir().expect("tempdir");
        let cube_path = tmp.path().join("stream_test.cube");
        let cube_bin = tmp.path().join("stream_cube.f32");
        std::fs::write(&cube_path, cube_bohr).unwrap();
        let disk_cube =
            parse_cube_streaming_to_disk(&cube_path, &cube_bin).expect("stream CUBE to disk");
        assert!(
            disk_cube.grid.data.is_empty(),
            "Disk-backed VolumeGrid must not duplicate full voxel array into RAM"
        );
        assert!(matches!(
            disk_cube.grid.value_source,
            VolumeValueSource::DiskBacked { voxel_count: 8, .. }
        ));
        for ix in 0..2 {
            for iy in 0..2 {
                for iz in 0..2 {
                    assert_eq!(disk_cube.grid.get(ix, iy, iz), c_bohr.grid.get(ix, iy, iz));
                }
            }
        }
        assert_eq!(
            disk_cube.grid.read_slab_x(1).unwrap(),
            vec![4.0, 5.0, 6.0, 7.0]
        );

        let dx_path = tmp.path().join("stream_test.dx");
        let dx_bin = tmp.path().join("stream_dx.f32");
        std::fs::write(&dx_path, dx_2x2x2).unwrap();
        let disk_dx = parse_dx_streaming_to_disk(&dx_path, &dx_bin).expect("stream DX to disk");
        assert!(disk_dx.grid_is_disk_backed_and_empty());
        assert_eq!(disk_dx.get(1, 1, 1), Some(8.0));
        assert!((disk_dx.mean_value - dx_grid.mean_value).abs() < 1e-5);

        // 5. 反例/边界：NaN 标量值、缺失 delta 行、items 错配、截断数据均明确拒绝
        let nan_cube = cube_bohr.replace("7.0", "NaN");
        assert!(parse_cube(&nan_cube).is_err());
        let bad_dx_items = dx_2x2x2.replace("items 8", "items 9");
        assert!(parse_dx(&bad_dx_items).is_err());
        let missing_delta = dx_2x2x2.replace("delta 0.0 0.0 -1.25\n", "");
        assert!(parse_dx(&missing_delta).is_err());

        // 6. 真实 GPU 960x540 渲染 CUBE 分子 + 体网格角点标识 -> scene.png
        let mut mol = Molecule::new();
        mol.name = c_bohr.title.clone();
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "CUB");
        for (i, a) in c_bohr.atoms.iter().enumerate() {
            let nm = mol.atom_names.intern(&format!("A{}", i + 1));
            mol.atoms.positions.extend_from_slice(&a.position);
            mol.atoms.elements.push(ElementIndex(a.atomic_number));
            mol.atoms.name_indices.push(nm);
            mol.atoms.residue_indices.push(rs);
            mol.atoms.chain_indices.push(ch);
        }
        // 同时将 2x2x2 采样网格点作为轻量视觉参考点渲染以展示负步长网格空间
        for ix in 0..2 {
            for iy in 0..2 {
                for iz in 0..2 {
                    let p = c_bohr.grid.voxel_coord(ix, iy, iz);
                    let nm = mol.atom_names.intern("G");
                    mol.atoms.positions.extend_from_slice(&p);
                    mol.atoms.elements.push(ElementIndex(2)); // He cyan grid markers
                    mol.atoms.name_indices.push(nm);
                    mol.atoms.residue_indices.push(rs);
                    mol.atoms.chain_indices.push(ch);
                }
            }
        }
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload CUBE scene");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        renderer.camera.orbit(0.45, 0.3);
        renderer.sync_camera_uniforms(&ctx.queue);
        let tex = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (960, 540), None)
            .expect("render P6-07 GPU scene");
        let out_png = std::env::temp_dir().join("molnova_p6_07_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 960, 540, &out_png)
            .expect("save molnova_p6_07_scene.png");
        assert!(out_png.exists());
    }

    trait DiskCheckExt {
        fn grid_is_disk_backed_and_empty(&self) -> bool;
    }
    impl DiskCheckExt for VolumeGrid {
        fn grid_is_disk_backed_and_empty(&self) -> bool {
            self.data.is_empty()
                && matches!(self.value_source, VolumeValueSource::DiskBacked { .. })
        }
    }
}
