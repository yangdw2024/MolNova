//! Volumetric Scalar Grid Data Structure (F7-03)
//!
//! Provides SOA-compatible 3D scalar field representation for quantum chemical orbitals (CUBE),
//! electrostatic potentials (OpenDX), and cryo-EM density maps (CCP4/MRC).

use crate::error::CoreError;
use serde::{Deserialize, Serialize};

/// Maximum allowable total voxels to prevent Out-Of-Memory (OOM) denial-of-service (approx 256 MB buffer)
pub const MAX_SAFE_VOXEL_COUNT: usize = 64_000_000;

/// 3D Scalar Field / Volume Grid
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumeGrid {
    /// Number of voxels along [nx, ny, nz]
    pub dims: [usize; 3],
    /// Origin coordinates in Angstroms [ox, oy, oz]
    pub origin: [f64; 3],
    /// Axis step vectors in Angstroms: 3 basis vectors [dx, dy, dz]
    pub axis_vectors: [[f64; 3]; 3],
    /// 1D contiguous scalar array. Storage convention: index = (ix * ny + iy) * nz + iz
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
    /// Construct a new VolumeGrid with validation and automatic statistics computation
    pub fn new(
        dims: [usize; 3],
        origin: [f64; 3],
        axis_vectors: [[f64; 3]; 3],
        data: Vec<f32>,
        name: impl Into<String>,
    ) -> Result<Self, CoreError> {
        let (nx, ny, nz) = (dims[0], dims[1], dims[2]);
        if nx == 0 || ny == 0 || nz == 0 {
            return Err(CoreError::Validation(format!(
                "Non-zero dims [nx, ny, nz] required, got {:?}",
                dims
            )));
        }

        // Checked multiplication to prevent integer overflow
        let total_voxels = nx
            .checked_mul(ny)
            .and_then(|xy| xy.checked_mul(nz))
            .ok_or_else(|| {
                CoreError::Validation(format!(
                    "Volume dimensions {:?} overflow integer range",
                    dims
                ))
            })?;

        if total_voxels > MAX_SAFE_VOXEL_COUNT {
            return Err(CoreError::Validation(format!(
                "Requested volume size {} exceeds safe limit {}",
                total_voxels, MAX_SAFE_VOXEL_COUNT
            )));
        }

        if data.len() != total_voxels {
            return Err(CoreError::Validation(format!(
                "Data length mismatch: expected {} voxels, got {}",
                total_voxels,
                data.len()
            )));
        }

        // Compute statistics
        let mut min_val = f32::INFINITY;
        let mut max_val = f32::NEG_INFINITY;
        let mut sum = 0.0f64;

        for &v in &data {
            if v < min_val {
                min_val = v;
            }
            if v > max_val {
                max_val = v;
            }
            sum += v as f64;
        }

        let mean_val = (sum / (total_voxels as f64)) as f32;

        let mut var_sum = 0.0f64;
        for &v in &data {
            let diff = (v as f64) - (mean_val as f64);
            var_sum += diff * diff;
        }
        let std_dev = (var_sum / (total_voxels as f64)).sqrt() as f32;

        Ok(Self {
            dims,
            origin,
            axis_vectors,
            data,
            min_value: if min_val.is_infinite() { 0.0 } else { min_val },
            max_value: if max_val.is_infinite() { 0.0 } else { max_val },
            mean_value: mean_val,
            std_dev,
            name: name.into(),
        })
    }

    /// Linear index from 3D grid coordinate (ix, iy, iz)
    #[inline(always)]
    pub fn index_of(&self, ix: usize, iy: usize, iz: usize) -> Option<usize> {
        if ix < self.dims[0] && iy < self.dims[1] && iz < self.dims[2] {
            Some((ix * self.dims[1] + iy) * self.dims[2] + iz)
        } else {
            None
        }
    }

    /// Safe scalar lookup
    #[inline(always)]
    pub fn get(&self, ix: usize, iy: usize, iz: usize) -> Option<f32> {
        self.index_of(ix, iy, iz).map(|idx| self.data[idx])
    }

    /// Fast unchecked scalar lookup
    #[inline(always)]
    pub fn get_unchecked(&self, ix: usize, iy: usize, iz: usize) -> f32 {
        self.data[(ix * self.dims[1] + iy) * self.dims[2] + iz]
    }

    /// Compute world/physical position (in Angstroms) for voxel (ix, iy, iz)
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

    /// Physical bounds [min_x, min_y, min_z], [max_x, max_y, max_z]
    pub fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        let (nx, ny, nz) = (
            self.dims[0].saturating_sub(1),
            self.dims[1].saturating_sub(1),
            self.dims[2].saturating_sub(1),
        );
        let c000 = self.voxel_coord(0, 0, 0);
        let c111 = self.voxel_coord(nx, ny, nz);

        let mut min = c000;
        let mut max = c000;
        for c in &[c000, c111] {
            for i in 0..3 {
                if c[i] < min[i] {
                    min[i] = c[i];
                }
                if c[i] > max[i] {
                    max[i] = c[i];
                }
            }
        }
        (min, max)
    }

    /// Trilinear interpolation sample at continuous fractional grid coordinate (fx, fy, fz)
    pub fn sample_fractional(&self, fx: f64, fy: f64, fz: f64) -> f32 {
        let nx = self.dims[0];
        let ny = self.dims[1];
        let nz = self.dims[2];

        if fx < 0.0
            || fy < 0.0
            || fz < 0.0
            || fx >= (nx - 1) as f64
            || fy >= (ny - 1) as f64
            || fz >= (nz - 1) as f64
        {
            return 0.0;
        }

        let x0 = fx.floor() as usize;
        let y0 = fy.floor() as usize;
        let z0 = fz.floor() as usize;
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
