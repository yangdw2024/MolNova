//! P4-02 独立验收测试：分块量化编码、自动拆 tile 与重建误差上界证明

use molnova_core::storage::tile::{
    MAX_QUANTIZATION_ERROR_64A, MAX_TILE_EXTENT_ANGSTROM, MIN_TILE_SCALE_FALLBACK, PackedAtomU16,
    PackedTile, quantize_u16_clamped,
};

struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_unit(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / ((1u64 << 53) as f64))
    }
}

#[test]
fn verify_p4_02_64a_error_bound_and_auto_split_extremes() {
    // 1. 正例：恰好 64 Å 跨度（含极值端点 + 10,000 个随机点），逐轴最大重建误差 ≤ 64/(2*65535) Å
    let mut rng = SplitMix64(0x2026_0402_0001);
    let mut positions = Vec::with_capacity(10_002);
    let mut elements = Vec::with_capacity(10_002);
    positions.push([0.0, 0.0, 0.0]);
    elements.push(6);
    positions.push([64.0, 64.0, 64.0]);
    elements.push(8);
    for i in 0..10_000usize {
        positions.push([
            rng.next_unit() * 64.0,
            rng.next_unit() * 64.0,
            rng.next_unit() * 64.0,
        ]);
        elements.push(((i % 10) + 1) as u8);
    }
    let indices: Vec<u32> = (0..positions.len() as u32).collect();
    let tile =
        PackedTile::encode_single_tile(&positions, &elements, &indices, MAX_TILE_EXTENT_ANGSTROM)
            .expect("exact 64Å tile must encode cleanly");

    assert_eq!(tile.extent, [64.0, 64.0, 64.0]);
    let mut max_observed_err = 0.0f64;
    for (i, orig) in positions.iter().enumerate() {
        let dec = tile.decode_position(i).expect("decoded position");
        for k in 0..3 {
            let err = (dec[k] - orig[k]).abs();
            max_observed_err = max_observed_err.max(err);
            assert!(
                err <= MAX_QUANTIZATION_ERROR_64A + 1e-12,
                "atom {i} axis {k} error {err} exceeded 64/(2*65535)={MAX_QUANTIZATION_ERROR_64A}"
            );
        }
    }
    assert!(
        max_observed_err <= MAX_QUANTIZATION_ERROR_64A + 1e-12,
        "observed max error {max_observed_err} must satisfy theoretical bound"
    );

    // 2. 自动拆 tile：320 Å × 180 Å × 140 Å 大场景必须自动拆分且无原子遗漏、每 tile extent ≤ 64 Å
    let mut wide_pos = Vec::with_capacity(2048);
    let mut wide_el = Vec::with_capacity(2048);
    for i in 0..2048usize {
        wide_pos.push([
            rng.next_unit() * 320.0 - 100.0,
            rng.next_unit() * 180.0 - 90.0,
            rng.next_unit() * 140.0 - 70.0,
        ]);
        wide_el.push(((i % 16) + 1) as u8);
    }
    let tiles = PackedTile::pack_tiles_auto_split(&wide_pos, &wide_el, MAX_TILE_EXTENT_ANGSTROM)
        .expect("auto split wide scene");
    assert!(
        tiles.len() > 1,
        "wide 320Å scene must split into multiple tiles"
    );

    let mut seen = vec![false; wide_pos.len()];
    for t in &tiles {
        for k in 0..3 {
            assert!(
                t.extent[k] <= MAX_TILE_EXTENT_ANGSTROM,
                "tile extent[{}]={} > 64 Å",
                k,
                t.extent[k]
            );
            assert!(t.scale[k] > 0.0 && t.scale[k].is_finite());
        }
        for (local_i, &global_idx) in t.atom_indices.iter().enumerate() {
            let gi = global_idx as usize;
            assert!(!seen[gi], "duplicate atom index {gi} across tiles");
            seen[gi] = true;
            let dec = t.decode_position(local_i).unwrap();
            for k in 0..3 {
                let err = (dec[k] - wide_pos[gi][k]).abs();
                assert!(
                    err <= MAX_QUANTIZATION_ERROR_64A + 1e-12,
                    "split tile atom {gi} axis {k} err={err} > bound"
                );
            }
        }
    }
    assert!(
        seen.into_iter().all(|v| v),
        "every atom must appear in exactly one tile"
    );

    // 3. PackedAtomU16 8B 小端字节往返
    let rec = PackedAtomU16 {
        x: 65535,
        y: 32768,
        z: 1,
        element: 6,
        flags: 0x5A,
    };
    assert_eq!(PackedAtomU16::from_bytes(&rec.to_bytes()), rec);
}

#[test]
fn verify_p4_02_negative_large_translation_zero_extent_and_negative_guards() {
    // 1. 负大坐标/平移场景：平移 (-1_000_000.0, -500_000.5, +2_500_000.25) 下重建误差仍严格满足界
    let mut rng = SplitMix64(0xDEAD_BEEF_0402);
    let shift = [-1_000_000.0_f64, -500_000.5_f64, 2_500_000.25_f64];
    let mut shifted_pos = Vec::with_capacity(2000);
    let mut shifted_el = Vec::with_capacity(2000);
    for _ in 0..2000 {
        shifted_pos.push([
            shift[0] + rng.next_unit() * 150.0,
            shift[1] + rng.next_unit() * 150.0,
            shift[2] + rng.next_unit() * 150.0,
        ]);
        shifted_el.push(7);
    }
    let tiles =
        PackedTile::pack_tiles_auto_split(&shifted_pos, &shifted_el, MAX_TILE_EXTENT_ANGSTROM)
            .expect("large negative/positive translated scene must pack");
    assert!(tiles.len() >= 8);
    for t in &tiles {
        for (local_i, &gi) in t.atom_indices.iter().enumerate() {
            let dec = t.decode_position(local_i).unwrap();
            let orig = shifted_pos[gi as usize];
            for k in 0..3 {
                let err = (dec[k] - orig[k]).abs();
                assert!(
                    err <= MAX_QUANTIZATION_ERROR_64A + 1e-9,
                    "translated scene err={err} > bound at axis {k}"
                );
            }
        }
    }

    // 2. 边界：单点 & 大量完全重合点（extent == 0）必须使用安全 scale fallback 且无除零/NaN
    let single = PackedTile::pack_tiles_auto_split(&[[-42.125, 13.5, 0.0]], &[1], 64.0)
        .expect("single point must succeed");
    assert_eq!(single.len(), 1);
    assert_eq!(single[0].extent, [0.0, 0.0, 0.0]);
    assert_eq!(single[0].scale, [MIN_TILE_SCALE_FALLBACK; 3]);
    assert_eq!(single[0].decode_position(0).unwrap(), [-42.125, 13.5, 0.0]);

    let coincident_pos = vec![[123.456, -789.012, 345.678]; 256];
    let coincident_el = vec![6u8; 256];
    let coincident_tiles = PackedTile::pack_tiles_auto_split(&coincident_pos, &coincident_el, 64.0)
        .expect("coincident points must not divide by zero");
    assert_eq!(coincident_tiles.len(), 1);
    assert_eq!(coincident_tiles[0].scale, [MIN_TILE_SCALE_FALLBACK; 3]);
    for i in 0..256 {
        assert_eq!(
            coincident_tiles[0].decode_position(i).unwrap(),
            [123.456, -789.012, 345.678]
        );
    }

    // 3. 边界：空输入返回空 tile 列表；clamp 保护极值不溢出 u16
    assert!(
        PackedTile::pack_tiles_auto_split(&[], &[], 64.0)
            .unwrap()
            .is_empty()
    );
    assert_eq!(quantize_u16_clamped(-100.0, 0.0, 64.0, 64.0 / 65535.0), 0);
    assert_eq!(
        quantize_u16_clamped(200.0, 0.0, 64.0, 64.0 / 65535.0),
        65535
    );
    assert_eq!(quantize_u16_clamped(5.0, 5.0, 0.0, 0.0), 0);

    // 4. 反例：单 tile 超 64 Å 拒绝、NaN/Inf 坐标拒绝、长度不匹配拒绝、超界 max_extent 拒绝
    assert!(
        PackedTile::encode_single_tile(
            &[[0.0, 0.0, 0.0], [64.1, 0.0, 0.0]],
            &[6, 6],
            &[0, 1],
            64.0
        )
        .is_err()
    );
    assert!(PackedTile::pack_tiles_auto_split(&[[f64::NAN, 0.0, 0.0]], &[6], 64.0).is_err());
    assert!(PackedTile::pack_tiles_auto_split(&[[f64::INFINITY, 0.0, 0.0]], &[6], 64.0).is_err());
    assert!(PackedTile::pack_tiles_auto_split(&[[0.0, 0.0, 0.0]], &[6, 6], 64.0).is_err());
    assert!(PackedTile::pack_tiles_auto_split(&[[0.0, 0.0, 0.0]], &[6], 65.0).is_err());
}
