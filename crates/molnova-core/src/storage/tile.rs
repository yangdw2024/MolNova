//! Tile — 8 字节/原子热数据分块与 P4-02 分块量化编码
//!
//! 满足 F5-01 与 P4-02 规范契约：
//! - `HotAtom8B`：F5-01 8 字节热数据原子记录
//! - `PackedTile`：局部 `u16` 量化坐标 + `origin: [f64; 3]` + `scale: [f64; 3]`，单轴 extent ≤ 64 Å
//! - 超出 64 Å 自动拆分为多个确定性 tile；重合点/单点 extent=0 使用安全 scale fallback，绝无除零

use std::collections::BTreeMap;

/// 单个量化 tile 允许的最大单轴跨度（Å）
pub const MAX_TILE_EXTENT_ANGSTROM: f64 = 64.0;

/// 16-bit 无符号量化步数（0..=65535）
pub const U16_QUANT_STEPS: f64 = 65_535.0;

/// 64 Å 单轴跨度下的理论最大量化重建误差上界：64 / (2 * 65535) Å
pub const MAX_QUANTIZATION_ERROR_64A: f64 = MAX_TILE_EXTENT_ANGSTROM / (2.0 * U16_QUANT_STEPS);

/// 当 tile 内单轴 extent == 0（单点或完全重合点）时的安全 scale fallback，避免除零
pub const MIN_TILE_SCALE_FALLBACK: f64 = 1e-6;

/// 每个原子的 8 字节紧凑热数据（用于 GPU/高速剔除与粗略定位，F5-01 契约）
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HotAtom8B {
    pub q_x: i16,
    pub q_y: i16,
    pub q_z: i16,
    pub element: u8,
    pub flags: u8,
}

impl HotAtom8B {
    pub fn to_bytes(&self) -> [u8; 8] {
        let mut b = [0u8; 8];
        b[0..2].copy_from_slice(&self.q_x.to_le_bytes());
        b[2..4].copy_from_slice(&self.q_y.to_le_bytes());
        b[4..6].copy_from_slice(&self.q_z.to_le_bytes());
        b[6] = self.element;
        b[7] = self.flags;
        b
    }

    pub fn from_bytes(b: &[u8; 8]) -> Self {
        Self {
            q_x: i16::from_le_bytes([b[0], b[1]]),
            q_y: i16::from_le_bytes([b[2], b[3]]),
            q_z: i16::from_le_bytes([b[4], b[5]]),
            element: b[6],
            flags: b[7],
        }
    }
}

/// P4-02：8 字节局部 u16 量化原子记录
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackedAtomU16 {
    pub x: u16,
    pub y: u16,
    pub z: u16,
    pub element: u8,
    pub flags: u8,
}

impl PackedAtomU16 {
    pub fn to_bytes(&self) -> [u8; 8] {
        let mut b = [0u8; 8];
        b[0..2].copy_from_slice(&self.x.to_le_bytes());
        b[2..4].copy_from_slice(&self.y.to_le_bytes());
        b[4..6].copy_from_slice(&self.z.to_le_bytes());
        b[6] = self.element;
        b[7] = self.flags;
        b
    }

    pub fn from_bytes(b: &[u8; 8]) -> Self {
        Self {
            x: u16::from_le_bytes([b[0], b[1]]),
            y: u16::from_le_bytes([b[2], b[3]]),
            z: u16::from_le_bytes([b[4], b[5]]),
            element: b[6],
            flags: b[7],
        }
    }
}

/// 将单轴世界坐标量化到 `[0, 65535]`（round-to-nearest + clamp），`extent <= 0` 或 `scale <= 0` 返回 0 无除零
#[inline]
pub fn quantize_u16_clamped(coord: f64, origin: f64, extent: f64, scale: f64) -> u16 {
    if !coord.is_finite()
        || !origin.is_finite()
        || extent <= 0.0
        || !scale.is_finite()
        || scale <= 0.0
    {
        return 0;
    }
    let normalized = ((coord - origin) / scale).round();
    if !normalized.is_finite() {
        return 0;
    }
    normalized.clamp(0.0, U16_QUANT_STEPS) as u16
}

/// P4-02 契约结构：局部 u16 量化分块（单轴 extent ≤ 64 Å，`origin`/`scale` 为 f64）
#[derive(Debug, Clone, PartialEq)]
pub struct PackedTile {
    /// 世界坐标原点（bbox min，f64 吸收大坐标与负平移）
    pub origin: [f64; 3],
    /// 各轴量化步长（Å / u16 step；extent==0 时为 `MIN_TILE_SCALE_FALLBACK`）
    pub scale: [f64; 3],
    /// 各轴实际跨度（guaranteed ≤ `MAX_TILE_EXTENT_ANGSTROM`）
    pub extent: [f64; 3],
    /// 对应原始全局原子索引（用于校验无丢失与确定性映射）
    pub atom_indices: Vec<u32>,
    /// 局部 u16 量化热数据
    pub atoms: Vec<PackedAtomU16>,
}

impl PackedTile {
    /// 将一组单轴跨度均不超过 `max_extent`（且 ≤ 64 Å）的原子编码为单个 `PackedTile`
    pub fn encode_single_tile(
        positions: &[[f64; 3]],
        elements: &[u8],
        atom_indices: &[u32],
        max_extent: f64,
    ) -> Result<Self, String> {
        if positions.is_empty() {
            return Err("cannot encode empty PackedTile".to_string());
        }
        if positions.len() != elements.len() || positions.len() != atom_indices.len() {
            return Err(format!(
                "length mismatch: positions={}, elements={}, atom_indices={}",
                positions.len(),
                elements.len(),
                atom_indices.len()
            ));
        }
        if !max_extent.is_finite() || max_extent <= 0.0 || max_extent > MAX_TILE_EXTENT_ANGSTROM {
            return Err(format!(
                "invalid max_extent {max_extent}: must be in (0, {MAX_TILE_EXTENT_ANGSTROM}]"
            ));
        }

        let mut min_b = [f64::INFINITY; 3];
        let mut max_b = [f64::NEG_INFINITY; 3];
        for (i, pos) in positions.iter().enumerate() {
            for k in 0..3 {
                if !pos[k].is_finite() {
                    return Err(format!(
                        "non-finite coordinate at local index {i} axis {k}: {}",
                        pos[k]
                    ));
                }
                if pos[k] < min_b[k] {
                    min_b[k] = pos[k];
                }
                if pos[k] > max_b[k] {
                    max_b[k] = pos[k];
                }
            }
        }

        let mut extent = [0.0f64; 3];
        let mut scale = [MIN_TILE_SCALE_FALLBACK; 3];
        for k in 0..3 {
            let ext = max_b[k] - min_b[k];
            if !ext.is_finite() || ext > max_extent {
                return Err(format!(
                    "axis {k} extent {ext:.6} Å exceeds limit {max_extent:.6} Å; use pack_tiles_auto_split"
                ));
            }
            extent[k] = ext;
            scale[k] = if ext > 0.0 {
                ext / U16_QUANT_STEPS
            } else {
                MIN_TILE_SCALE_FALLBACK
            };
        }

        let mut atoms = Vec::with_capacity(positions.len());
        for (i, pos) in positions.iter().enumerate() {
            atoms.push(PackedAtomU16 {
                x: quantize_u16_clamped(pos[0], min_b[0], extent[0], scale[0]),
                y: quantize_u16_clamped(pos[1], min_b[1], extent[1], scale[1]),
                z: quantize_u16_clamped(pos[2], min_b[2], extent[2], scale[2]),
                element: elements[i],
                flags: 0,
            });
        }

        Ok(Self {
            origin: min_b,
            scale,
            extent,
            atom_indices: atom_indices.to_vec(),
            atoms,
        })
    }

    /// 自动按空间网格切分并在必要时二分，保证每个输出 `PackedTile` 的单轴 extent ≤ `max_extent`（≤ 64 Å）
    pub fn pack_tiles_auto_split(
        positions: &[[f64; 3]],
        elements: &[u8],
        max_extent: f64,
    ) -> Result<Vec<Self>, String> {
        if positions.len() != elements.len() {
            return Err(format!(
                "positions length {} != elements length {}",
                positions.len(),
                elements.len()
            ));
        }
        if !max_extent.is_finite() || max_extent <= 0.0 || max_extent > MAX_TILE_EXTENT_ANGSTROM {
            return Err(format!(
                "invalid max_extent {max_extent}: must be in (0, {MAX_TILE_EXTENT_ANGSTROM}]"
            ));
        }
        if positions.is_empty() {
            return Ok(Vec::new());
        }
        if u32::try_from(positions.len()).is_err() {
            return Err("atom count exceeds u32::MAX".to_string());
        }

        for (i, p) in positions.iter().enumerate() {
            if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
                return Err(format!("non-finite coordinate at atom {i}: {p:?}"));
            }
        }

        // 先按稍小于 max_extent 的确定性网格分桶，避免浮点边界恰好超界
        let cell_step = (max_extent * (1.0 - 1e-9)).max(f64::MIN_POSITIVE);
        let mut buckets: BTreeMap<(i64, i64, i64), Vec<u32>> = BTreeMap::new();
        for (i, p) in positions.iter().enumerate() {
            let cx = (p[0] / cell_step).floor();
            let cy = (p[1] / cell_step).floor();
            let cz = (p[2] / cell_step).floor();
            if cx.abs() > (i64::MAX as f64) * 0.5
                || cy.abs() > (i64::MAX as f64) * 0.5
                || cz.abs() > (i64::MAX as f64) * 0.5
            {
                return Err(format!(
                    "coordinate magnitude at atom {i} exceeds safe spatial grid range"
                ));
            }
            buckets
                .entry((cx as i64, cy as i64, cz as i64))
                .or_default()
                .push(i as u32);
        }

        let mut tiles = Vec::with_capacity(buckets.len());
        for (_cell, bucket) in buckets {
            Self::split_and_encode_recursive(positions, elements, bucket, max_extent, &mut tiles)?;
        }
        Ok(tiles)
    }

    fn split_and_encode_recursive(
        positions: &[[f64; 3]],
        elements: &[u8],
        indices: Vec<u32>,
        max_extent: f64,
        out: &mut Vec<Self>,
    ) -> Result<(), String> {
        if indices.is_empty() {
            return Ok(());
        }
        let mut min_b = [f64::INFINITY; 3];
        let mut max_b = [f64::NEG_INFINITY; 3];
        for &idx in &indices {
            let p = positions[idx as usize];
            for k in 0..3 {
                if p[k] < min_b[k] {
                    min_b[k] = p[k];
                }
                if p[k] > max_b[k] {
                    max_b[k] = p[k];
                }
            }
        }
        let extents = [
            max_b[0] - min_b[0],
            max_b[1] - min_b[1],
            max_b[2] - min_b[2],
        ];
        let (worst_axis, worst_ext) = extents
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(idx, &v)| (idx, v))
            .unwrap_or((0, 0.0));

        if worst_ext > max_extent && indices.len() > 1 {
            let mid = min_b[worst_axis] + worst_ext * 0.5;
            let mut left = Vec::with_capacity(indices.len() / 2);
            let mut right = Vec::with_capacity(indices.len() / 2);
            for &idx in &indices {
                if positions[idx as usize][worst_axis] <= mid {
                    left.push(idx);
                } else {
                    right.push(idx);
                }
            }
            // 防止极端数值下全落同一侧导致无限递归
            if left.is_empty() || right.is_empty() {
                let half = indices.len() / 2;
                let (l_slice, r_slice) = indices.split_at(half);
                Self::split_and_encode_recursive(
                    positions,
                    elements,
                    l_slice.to_vec(),
                    max_extent,
                    out,
                )?;
                Self::split_and_encode_recursive(
                    positions,
                    elements,
                    r_slice.to_vec(),
                    max_extent,
                    out,
                )?;
                return Ok(());
            }
            Self::split_and_encode_recursive(positions, elements, left, max_extent, out)?;
            Self::split_and_encode_recursive(positions, elements, right, max_extent, out)?;
            return Ok(());
        }

        let sub_pos: Vec<[f64; 3]> = indices.iter().map(|&idx| positions[idx as usize]).collect();
        let sub_el: Vec<u8> = indices.iter().map(|&idx| elements[idx as usize]).collect();
        out.push(Self::encode_single_tile(
            &sub_pos, &sub_el, &indices, max_extent,
        )?);
        Ok(())
    }

    /// 由局部 `u16` 与 `origin/scale` 重建世界坐标（f64 Å）
    #[inline]
    pub fn decode_position(&self, local_index: usize) -> Option<[f64; 3]> {
        let a = self.atoms.get(local_index)?;
        Some([
            self.origin[0] + (a.x as f64) * self.scale[0],
            self.origin[1] + (a.y as f64) * self.scale[1],
            self.origin[2] + (a.z as f64) * self.scale[2],
        ])
    }

    /// 当前 tile 各轴理论最大重建误差上界（`0.5 * extent / 65535`）
    #[inline]
    pub fn max_theoretical_axis_error(&self) -> [f64; 3] {
        [
            0.5 * self.extent[0] / U16_QUANT_STEPS,
            0.5 * self.extent[1] / U16_QUANT_STEPS,
            0.5 * self.extent[2] / U16_QUANT_STEPS,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hot_atom_and_packed_atom_8byte_codecs_roundtrip() {
        assert_eq!(std::mem::size_of::<HotAtom8B>(), 8);
        assert_eq!(std::mem::size_of::<PackedAtomU16>(), 8);

        let hot = HotAtom8B {
            q_x: -1234,
            q_y: 0,
            q_z: 32767,
            element: 6,
            flags: 0xA5,
        };
        assert_eq!(HotAtom8B::from_bytes(&hot.to_bytes()), hot);

        let packed = PackedAtomU16 {
            x: 0,
            y: 32768,
            z: 65535,
            element: 8,
            flags: 0x0F,
        };
        assert_eq!(PackedAtomU16::from_bytes(&packed.to_bytes()), packed);
    }

    #[test]
    fn quantize_u16_clamped_guards_non_finite_and_zero_scale() {
        assert_eq!(quantize_u16_clamped(f64::NAN, 0.0, 10.0, 1.0), 0);
        assert_eq!(quantize_u16_clamped(1.0, f64::INFINITY, 10.0, 1.0), 0);
        assert_eq!(quantize_u16_clamped(1.0, 0.0, 0.0, 1.0), 0);
        assert_eq!(quantize_u16_clamped(1.0, 0.0, 10.0, 0.0), 0);
        assert_eq!(quantize_u16_clamped(-5.0, 0.0, 10.0, 10.0 / U16_QUANT_STEPS), 0);
        assert_eq!(
            quantize_u16_clamped(15.0, 0.0, 10.0, 10.0 / U16_QUANT_STEPS),
            65_535
        );
    }

    #[test]
    fn encode_single_tile_validates_bounds_and_handles_zero_extent() {
        assert!(PackedTile::encode_single_tile(&[], &[], &[], 64.0).is_err());
        assert!(PackedTile::encode_single_tile(&[[0.0; 3]], &[], &[0], 64.0).is_err());
        assert!(PackedTile::encode_single_tile(&[[0.0; 3]], &[6], &[0], 0.0).is_err());
        assert!(PackedTile::encode_single_tile(&[[0.0; 3]], &[6], &[0], 65.0).is_err());
        assert!(PackedTile::encode_single_tile(&[[f64::NAN, 0.0, 0.0]], &[6], &[0], 64.0).is_err());
        assert!(
            PackedTile::encode_single_tile(
                &[[0.0, 0.0, 0.0], [65.0, 0.0, 0.0]],
                &[6, 6],
                &[0, 1],
                64.0
            )
            .is_err()
        );

        let coin = PackedTile::encode_single_tile(
            &[[10.0, -2.0, 3.0], [10.0, -2.0, 3.0]],
            &[6, 8],
            &[4, 9],
            64.0,
        )
        .expect("coincident atoms must encode without div-by-zero");
        assert_eq!(coin.scale, [MIN_TILE_SCALE_FALLBACK; 3]);
        assert_eq!(coin.extent, [0.0; 3]);
        assert_eq!(coin.decode_position(0), Some([10.0, -2.0, 3.0]));
        assert_eq!(coin.decode_position(1), Some([10.0, -2.0, 3.0]));
        assert_eq!(coin.decode_position(2), None);
        assert_eq!(coin.max_theoretical_axis_error(), [0.0; 3]);
    }

    #[test]
    fn pack_tiles_auto_split_preserves_all_atoms_and_error_bounds() {
        assert!(PackedTile::pack_tiles_auto_split(&[], &[], 64.0).unwrap().is_empty());
        assert!(PackedTile::pack_tiles_auto_split(&[[0.0; 3]], &[], 64.0).is_err());
        assert!(PackedTile::pack_tiles_auto_split(&[[0.0; 3]], &[6], 64.1).is_err());
        assert!(PackedTile::pack_tiles_auto_split(&[[f64::INFINITY, 0.0, 0.0]], &[6], 64.0).is_err());
        assert!(PackedTile::pack_tiles_auto_split(&[[1e25, 0.0, 0.0]], &[6], 64.0).is_err());

        let positions = vec![
            [-120.5, 1_000_000.0, 12.25],
            [-60.0, 1_000_005.5, 13.0],
            [0.0, 1_000_010.0, 14.75],
            [63.9, 1_000_070.0, 80.5],
            [150.25, 1_000_140.1, 150.0],
        ];
        let elements = vec![6, 7, 8, 16, 1];
        let tiles = PackedTile::pack_tiles_auto_split(&positions, &elements, MAX_TILE_EXTENT_ANGSTROM)
            .expect("auto split must succeed");
        assert!(tiles.len() >= 3);

        let mut seen = vec![false; positions.len()];
        for tile in &tiles {
            for k in 0..3 {
                assert!(tile.extent[k] <= MAX_TILE_EXTENT_ANGSTROM);
            }
            let err_bound = tile.max_theoretical_axis_error();
            for (local_i, &global_i) in tile.atom_indices.iter().enumerate() {
                let gi = global_i as usize;
                assert!(!seen[gi], "duplicate atom index {gi}");
                seen[gi] = true;
                assert_eq!(tile.atoms[local_i].element, elements[gi]);
                let rec = tile.decode_position(local_i).unwrap();
                for k in 0..3 {
                    let err = (rec[k] - positions[gi][k]).abs();
                    assert!(err <= err_bound[k] + 1e-9);
                    assert!(err <= MAX_QUANTIZATION_ERROR_64A + 1e-9);
                }
            }
        }
        assert!(seen.iter().all(|&v| v), "missing atom index after auto split");
    }
}
