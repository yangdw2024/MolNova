//! Volumetric Scalar Grid Data Structure (F7-03 / P6-07)
//!
//! Provides SOA-compatible 3D scalar field representation for quantum chemical orbitals (CUBE),
//! electrostatic potentials (OpenDX), and cryo-EM density maps (CCP4/MRC):
//! - Explicit `origin`, `basis` (= `axis_vectors`), `dims`, `source_unit`, and `value_source`
//! - Supports both in-memory grids (`VolumeValueSource::InMemory`) and streaming disk-backed grids
//!   (`VolumeValueSource::DiskBacked`) so large grids never need full RAM duplication

use crate::error::CoreError;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

/// Maximum allowable total voxels for in-memory loading (approx 256 MB buffer)
pub const MAX_SAFE_VOXEL_COUNT: usize = 64_000_000;

/// Explicit source length unit prior to canonical Ångström normalization
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VolumeLengthUnit {
    Angstrom,
    Bohr,
}

/// Backing storage for volumetric scalar values
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum VolumeValueSource {
    /// Values stored contiguously in `VolumeGrid::data`
    InMemory,
    /// Values streamed on disk as contiguous little-endian `f32` values (`(ix * ny + iy) * nz + iz`)
    DiskBacked {
        path: PathBuf,
        byte_offset: u64,
        voxel_count: usize,
    },
}

/// 3D Scalar Field / Volume Grid
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumeGrid {
    /// Number of voxels along [nx, ny, nz]
    pub dims: [usize; 3],
    /// Origin coordinates in Angstroms [ox, oy, oz]
    pub origin: [f64; 3],
    /// Axis step vectors in Angstroms: 3 basis vectors [dx, dy, dz]
    pub axis_vectors: [[f64; 3]; 3],
    /// Explicit basis alias (identical to `axis_vectors`, in Angstroms)
    pub basis: [[f64; 3]; 3],
    /// Original file length unit before normalization to Angstroms
    pub source_unit: VolumeLengthUnit,
    /// Value storage source (in-memory or streaming disk-backed)
    pub value_source: VolumeValueSource,
    /// 1D contiguous scalar array for in-memory grids (`(ix * ny + iy) * nz + iz`); empty for disk-backed grids
    pub data: Vec<f32>,
    /// Minimum scalar value
    pub min_value: f32,
    /// Maximum scalar value
    pub max_value: f32,
    /// Mean scalar value
    pub mean_value: f32,
    /// Standard deviation
    pub std_dev: f32,
    /// Human-readable dataset name or source descriptor
    pub name: String,
}

impl VolumeGrid {
    /// Construct a new in-memory `VolumeGrid` with validation and automatic statistics computation
    pub fn new(
        dims: [usize; 3],
        origin: [f64; 3],
        axis_vectors: [[f64; 3]; 3],
        data: Vec<f32>,
        name: impl Into<String>,
    ) -> Result<Self, CoreError> {
        Self::new_with_unit(
            dims,
            origin,
            axis_vectors,
            data,
            VolumeLengthUnit::Angstrom,
            name,
        )
    }

    /// Construct a new in-memory `VolumeGrid` recording its explicit source length unit
    pub fn new_with_unit(
        dims: [usize; 3],
        origin: [f64; 3],
        axis_vectors: [[f64; 3]; 3],
        data: Vec<f32>,
        source_unit: VolumeLengthUnit,
        name: impl Into<String>,
    ) -> Result<Self, CoreError> {
        let (nx, ny, nz) = (dims[0], dims[1], dims[2]);
        if nx == 0 || ny == 0 || nz == 0 {
            return Err(CoreError::Validation(format!(
                "Non-zero dims [nx, ny, nz] required, got {dims:?}"
            )));
        }

        let total_voxels = nx
            .checked_mul(ny)
            .and_then(|xy| xy.checked_mul(nz))
            .ok_or_else(|| {
                CoreError::Validation(format!("Volume dimensions {dims:?} overflow integer range"))
            })?;

        if total_voxels > MAX_SAFE_VOXEL_COUNT {
            return Err(CoreError::Validation(format!(
                "Requested in-memory volume size {total_voxels} exceeds safe limit {MAX_SAFE_VOXEL_COUNT}"
            )));
        }

        if data.len() != total_voxels {
            return Err(CoreError::Validation(format!(
                "Data length mismatch: expected {total_voxels} voxels, got {}",
                data.len()
            )));
        }

        let mut min_val = f32::INFINITY;
        let mut max_val = f32::NEG_INFINITY;
        let mut sum = 0.0f64;
        let mut finite_count = 0usize;

        for &v in &data {
            if !v.is_finite() {
                continue;
            }
            if v < min_val {
                min_val = v;
            }
            if v > max_val {
                max_val = v;
            }
            sum += v as f64;
            finite_count += 1;
        }

        let mean_val = if finite_count > 0 {
            (sum / (finite_count as f64)) as f32
        } else {
            0.0
        };

        let mut var_sum = 0.0f64;
        for &v in &data {
            if !v.is_finite() {
                continue;
            }
            let diff = (v as f64) - (mean_val as f64);
            var_sum += diff * diff;
        }
        let std_dev = if finite_count > 0 {
            (var_sum / (finite_count as f64)).sqrt() as f32
        } else {
            0.0
        };

        Ok(Self {
            dims,
            origin,
            axis_vectors,
            basis: axis_vectors,
            source_unit,
            value_source: VolumeValueSource::InMemory,
            data,
            min_value: if min_val.is_infinite() { 0.0 } else { min_val },
            max_value: if max_val.is_infinite() { 0.0 } else { max_val },
            mean_value: mean_val,
            std_dev,
            name: name.into(),
        })
    }

    /// Construct a disk-backed `VolumeGrid` without copying voxel data into RAM
    #[allow(clippy::too_many_arguments)]
    pub fn from_disk_f32_le(
        dims: [usize; 3],
        origin: [f64; 3],
        basis: [[f64; 3]; 3],
        path: PathBuf,
        byte_offset: u64,
        min_value: f32,
        max_value: f32,
        mean_value: f32,
        std_dev: f32,
        source_unit: VolumeLengthUnit,
        name: impl Into<String>,
    ) -> Result<Self, CoreError> {
        let (nx, ny, nz) = (dims[0], dims[1], dims[2]);
        if nx == 0 || ny == 0 || nz == 0 {
            return Err(CoreError::Validation(format!(
                "Non-zero dims [nx, ny, nz] required, got {dims:?}"
            )));
        }
        let total_voxels = nx
            .checked_mul(ny)
            .and_then(|xy| xy.checked_mul(nz))
            .ok_or_else(|| {
                CoreError::Validation(format!("Volume dimensions {dims:?} overflow integer range"))
            })?;

        Ok(Self {
            dims,
            origin,
            axis_vectors: basis,
            basis,
            source_unit,
            value_source: VolumeValueSource::DiskBacked {
                path,
                byte_offset,
                voxel_count: total_voxels,
            },
            data: Vec::new(),
            min_value,
            max_value,
            mean_value,
            std_dev,
            name: name.into(),
        })
    }

    /// Total voxel count (`nx * ny * nz`)
    pub fn total_voxels(&self) -> usize {
        self.dims[0]
            .saturating_mul(self.dims[1])
            .saturating_mul(self.dims[2])
    }

    /// Linear index from 3D grid coordinate `(ix, iy, iz)`
    #[inline(always)]
    pub fn index_of(&self, ix: usize, iy: usize, iz: usize) -> Option<usize> {
        if ix < self.dims[0] && iy < self.dims[1] && iz < self.dims[2] {
            Some((ix * self.dims[1] + iy) * self.dims[2] + iz)
        } else {
            None
        }
    }

    /// Safe scalar lookup (works transparently for both InMemory and DiskBacked grids)
    #[inline]
    pub fn get(&self, ix: usize, iy: usize, iz: usize) -> Option<f32> {
        let idx = self.index_of(ix, iy, iz)?;
        match &self.value_source {
            VolumeValueSource::InMemory => self.data.get(idx).copied(),
            VolumeValueSource::DiskBacked {
                path, byte_offset, ..
            } => {
                let mut file = File::open(path).ok()?;
                let pos = byte_offset.checked_add((idx as u64).checked_mul(4)?)?;
                file.seek(SeekFrom::Start(pos)).ok()?;
                let mut buf = [0u8; 4];
                file.read_exact(&mut buf).ok()?;
                Some(f32::from_le_bytes(buf))
            }
        }
    }

    /// Read an entire `X = ix` slab (`ny * nz` values) efficiently for chunked/streaming consumers
    pub fn read_slab_x(&self, ix: usize) -> Result<Vec<f32>, CoreError> {
        if ix >= self.dims[0] {
            return Err(CoreError::Validation(format!(
                "Slab index ix={ix} out of bounds (nx={})",
                self.dims[0]
            )));
        }
        let slab_len = self.dims[1] * self.dims[2];
        let start_idx = ix * slab_len;
        match &self.value_source {
            VolumeValueSource::InMemory => Ok(self.data[start_idx..start_idx + slab_len].to_vec()),
            VolumeValueSource::DiskBacked {
                path, byte_offset, ..
            } => {
                let mut file = File::open(path)
                    .map_err(|e| CoreError::Validation(format!("Open disk volume failed: {e}")))?;
                let pos = byte_offset + (start_idx as u64) * 4;
                file.seek(SeekFrom::Start(pos))
                    .map_err(|e| CoreError::Validation(format!("Seek disk volume failed: {e}")))?;
                let mut raw = vec![0u8; slab_len * 4];
                file.read_exact(&mut raw)
                    .map_err(|e| CoreError::Validation(format!("Read disk slab failed: {e}")))?;
                let mut vals = Vec::with_capacity(slab_len);
                for chunk in raw.as_chunks::<4>().0 {
                    vals.push(f32::from_le_bytes(*chunk));
                }
                Ok(vals)
            }
        }
    }

    /// Fast unchecked scalar lookup (in-memory hot path; falls back to `get` if disk-backed)
    #[inline(always)]
    pub fn get_unchecked(&self, ix: usize, iy: usize, iz: usize) -> f32 {
        if !self.data.is_empty() {
            self.data[(ix * self.dims[1] + iy) * self.dims[2] + iz]
        } else {
            self.get(ix, iy, iz).unwrap_or(0.0)
        }
    }

    /// Compute world/physical position (in Angstroms) for voxel `(ix, iy, iz)`
    #[inline]
    pub fn voxel_coord(&self, ix: usize, iy: usize, iz: usize) -> [f64; 3] {
        let fx = ix as f64;
        let fy = iy as f64;
        let fz = iz as f64;
        [
            self.origin[0]
                + fx * self.axis_vectors[0][0]
                + fy * self.axis_vectors[1][0]
                + fz * self.axis_vectors[2][0],
            self.origin[1]
                + fx * self.axis_vectors[0][1]
                + fy * self.axis_vectors[1][1]
                + fz * self.axis_vectors[2][1],
            self.origin[2]
                + fx * self.axis_vectors[0][2]
                + fy * self.axis_vectors[1][2]
                + fz * self.axis_vectors[2][2],
        ]
    }

    /// Physical bounds `[min_x, min_y, min_z], [max_x, max_y, max_z]` across all 8 grid corners
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let (nx, ny, nz) = (
            self.dims[0].saturating_sub(1),
            self.dims[1].saturating_sub(1),
            self.dims[2].saturating_sub(1),
        );
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for &ix in &[0usize, nx] {
            for &iy in &[0usize, ny] {
                for &iz in &[0usize, nz] {
                    let c = self.voxel_coord(ix, iy, iz);
                    for i in 0..3 {
                        if c[i] < min[i] {
                            min[i] = c[i];
                        }
                        if c[i] > max[i] {
                            max[i] = c[i];
                        }
                    }
                }
            }
        }
        (min, max)
    }

    /// Trilinear interpolation sample at continuous fractional grid coordinate `(fx, fy, fz)`
    pub fn sample_fractional(&self, fx: f64, fy: f64, fz: f64) -> f32 {
        let nx = self.dims[0];
        let ny = self.dims[1];
        let nz = self.dims[2];

        if fx < 0.0
            || fy < 0.0
            || fz < 0.0
            || fx > (nx - 1) as f64
            || fy > (ny - 1) as f64
            || fz > (nz - 1) as f64
        {
            return 0.0;
        }

        let x0 = (fx.floor() as usize).min(nx - 1);
        let y0 = (fy.floor() as usize).min(ny - 1);
        let z0 = (fz.floor() as usize).min(nz - 1);
        let x1 = (x0 + 1).min(nx - 1);
        let y1 = (y0 + 1).min(ny - 1);
        let z1 = (z0 + 1).min(nz - 1);

        let tx = (fx - x0 as f64) as f32;
        let ty = (fy - y0 as f64) as f32;
        let tz = (fz - z0 as f64) as f32;

        let c000 = self.get_unchecked(x0, y0, z0);
        let c100 = self.get_unchecked(x1, y0, z0);
        let c010 = self.get_unchecked(x0, y1, z0);
        let c110 = self.get_unchecked(x1, y1, z0);
        let c001 = self.get_unchecked(x0, y0, z1);
        let c101 = self.get_unchecked(x1, y0, z1);
        let c011 = self.get_unchecked(x0, y1, z1);
        let c111 = self.get_unchecked(x1, y1, z1);

        let c00 = c000 * (1.0 - tx) + c100 * tx;
        let c10 = c010 * (1.0 - tx) + c110 * tx;
        let c01 = c001 * (1.0 - tx) + c101 * tx;
        let c11 = c011 * (1.0 - tx) + c111 * tx;

        let c0 = c00 * (1.0 - ty) + c10 * ty;
        let c1 = c01 * (1.0 - ty) + c11 * ty;

        c0 * (1.0 - tz) + c1 * tz
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_grid_validation_and_non_finite_stats_guards() {
        let id_basis = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        assert!(VolumeGrid::new([0, 2, 2], [0.0; 3], id_basis, vec![], "z").is_err());
        assert!(VolumeGrid::new([usize::MAX, 2, 2], [0.0; 3], id_basis, vec![], "ovf").is_err());
        assert!(VolumeGrid::new([500, 500, 500], [0.0; 3], id_basis, vec![], "huge").is_err());
        assert!(VolumeGrid::new([2, 2, 2], [0.0; 3], id_basis, vec![1.0; 7], "len").is_err());

        let g = VolumeGrid::new_with_unit(
            [2, 2, 1],
            [0.0; 3],
            id_basis,
            vec![1.0, f32::NAN, 3.0, f32::INFINITY],
            VolumeLengthUnit::Bohr,
            "mixed",
        )
        .expect("mixed finite/non-finite grid must succeed");
        assert_eq!(g.source_unit, VolumeLengthUnit::Bohr);
        assert_eq!(g.total_voxels(), 4);
        assert_eq!(g.min_value, 1.0);
        assert_eq!(g.max_value, 3.0);
        assert!((g.mean_value - 2.0).abs() < 1e-6);
        assert!((g.std_dev - 1.0).abs() < 1e-6);

        let all_nan = VolumeGrid::new([1, 1, 2], [0.0; 3], id_basis, vec![f32::NAN, f32::NEG_INFINITY], "nan")
            .expect("all non-finite grid must fallback to 0 stats");
        assert_eq!(all_nan.min_value, 0.0);
        assert_eq!(all_nan.max_value, 0.0);
        assert_eq!(all_nan.mean_value, 0.0);
        assert_eq!(all_nan.std_dev, 0.0);
    }

    #[test]
    fn volume_grid_coords_skewed_bounds_slabs_and_trilinear_interpolation() {
        let basis = [[1.0, 0.0, 0.0], [0.5, 1.0, 0.0], [0.0, 0.0, 2.0]];
        let mut data = Vec::with_capacity(8);
        for ix in 0..2 {
            for iy in 0..2 {
                for iz in 0..2 {
                    data.push((ix as f32) + 2.0 * (iy as f32) + 4.0 * (iz as f32));
                }
            }
        }
        let g = VolumeGrid::new([2, 2, 2], [1.0, 2.0, 3.0], basis, data, "ramp").unwrap();
        assert_eq!(g.index_of(1, 0, 1), Some(5));
        assert_eq!(g.index_of(2, 0, 0), None);
        assert_eq!(g.get(1, 1, 0), Some(3.0));
        assert_eq!(g.get(0, 2, 0), None);
        assert_eq!(g.get_unchecked(1, 1, 1), 7.0);
        assert_eq!(g.read_slab_x(1).unwrap(), vec![1.0, 5.0, 3.0, 7.0]);
        assert!(g.read_slab_x(2).is_err());

        let (min_b, max_b) = g.bounds();
        assert!((min_b[0] - 1.0).abs() < 1e-12 && (max_b[0] - 2.5).abs() < 1e-12);
        assert!((min_b[1] - 2.0).abs() < 1e-12 && (max_b[1] - 3.0).abs() < 1e-12);
        assert!((min_b[2] - 3.0).abs() < 1e-12 && (max_b[2] - 5.0).abs() < 1e-12);

        assert!((g.sample_fractional(0.5, 0.5, 0.5) - 3.5).abs() < 1e-6);
        assert!((g.sample_fractional(1.0, 1.0, 1.0) - 7.0).abs() < 1e-6);
        assert_eq!(g.sample_fractional(-0.01, 0.5, 0.5), 0.0);
        assert_eq!(g.sample_fractional(0.5, 1.01, 0.5), 0.0);
    }

    #[test]
    fn volume_grid_disk_backed_roundtrip_and_missing_file_errors() {
        let dir = std::env::temp_dir().join(format!("molnova_vol_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("grid.bin");

        let offset = 12u64;
        let vals: Vec<f32> = (0..8).map(|i| i as f32 * 1.5).collect();
        let mut bytes = vec![0xAAu8; offset as usize];
        for &v in &vals {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        std::fs::write(&path, &bytes).expect("write disk volume");

        let basis = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let g = VolumeGrid::from_disk_f32_le(
            [2, 2, 2],
            [0.0; 3],
            basis,
            path.clone(),
            offset,
            0.0,
            10.5,
            5.25,
            3.0,
            VolumeLengthUnit::Angstrom,
            "disk",
        )
        .expect("disk volume must construct");

        assert!(g.data.is_empty());
        assert_eq!(g.get(1, 0, 1), Some(7.5));
        assert_eq!(g.get_unchecked(0, 1, 1), 4.5);
        assert_eq!(g.read_slab_x(0).unwrap(), vec![0.0, 1.5, 3.0, 4.5]);
        assert!((g.sample_fractional(0.5, 0.5, 0.5) - 5.25).abs() < 1e-5);

        let missing = VolumeGrid::from_disk_f32_le(
            [2, 2, 2],
            [0.0; 3],
            basis,
            dir.join("missing.bin"),
            0,
            0.0,
            0.0,
            0.0,
            0.0,
            VolumeLengthUnit::Angstrom,
            "missing",
        )
        .unwrap();
        assert_eq!(missing.get(0, 0, 0), None);
        assert!(missing.read_slab_x(0).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
