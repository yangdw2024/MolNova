//! Phase P4 独立验收测试套件（通过 `verify_p4_XX` 测试名前缀独立门控）

#[path = "../integration/tile_quantization.rs"]
mod tile_quantization;

use molnova_core::atom::{ElementIndex, PositionAngstrom};
use molnova_core::molecule::Molecule;
use molnova_core::storage::format::{
    AttributeSidecarDescriptor, MNOV_ENDIAN_LITTLE, MNOV_HEADER_SIZE, MNOV_MAGIC,
    MNOV_MAJOR_VERSION, MnovError, MnovHeader, SidecarKind, TileDirectoryEntry, compute_crc32,
    validate_crc, validate_directory_layout,
};
use molnova_core::storage::reader::read_mnov_v1;
use molnova_core::storage::writer::write_mnov_v1;

// ============================================================================
// P4-01 · 定义 .mnov v1 文件格式和兼容策略
// ============================================================================

#[test]
fn verify_p4_01_header_directory_sidecar_roundtrip_and_atom_hash_match() {
    let mut mol = Molecule::new();
    mol.source_sha256 =
        Some("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_string());
    for i in 0..10usize {
        mol.atoms
            .push(
                PositionAngstrom([i as f64 * 1.25, -0.5, 2.0]),
                ElementIndex(6),
                0,
                -1,
                -1,
            )
            .unwrap();
    }

    let tmp_path = std::env::temp_dir().join("molnova_verify_p4_01.mnov");
    let _ = std::fs::remove_file(&tmp_path);

    // 1. 正例：写入再读取，atom_count、source_sha256 与坐标完全一致，且显式小端标记写入 byte 36
    write_mnov_v1(&mol, &tmp_path).expect("write .mnov v1");
    let raw = std::fs::read(&tmp_path).expect("read raw bytes");
    assert_eq!(raw[36], MNOV_ENDIAN_LITTLE, "default endian must be LE=1");

    let restored = read_mnov_v1(&tmp_path).expect("read .mnov v1");
    assert_eq!(restored.atom_count(), mol.atom_count());
    assert_eq!(restored.source_sha256, mol.source_sha256);
    assert_eq!(restored.xyz_milli_a_sha256(), mol.xyz_milli_a_sha256());

    // 2. TileDirectoryEntry 与 AttributeSidecarDescriptor 显式小端序列化往返与布局校验
    let tile0 = TileDirectoryEntry {
        tile_id: 0,
        atom_count: 4,
        first_atom_id: 0,
        hot_offset: MNOV_HEADER_SIZE as u64,
        hot_size: 32,
        cold_offset: 512,
        cold_size: 128,
        crc32: compute_crc32(b"tile0"),
    };
    let tile1 = TileDirectoryEntry {
        tile_id: 1,
        atom_count: 6,
        first_atom_id: 4,
        hot_offset: MNOV_HEADER_SIZE as u64 + 32,
        hot_size: 48,
        cold_offset: 640,
        cold_size: 192,
        crc32: compute_crc32(b"tile1"),
    };
    assert_eq!(
        TileDirectoryEntry::from_bytes(&tile0.to_bytes()).unwrap(),
        tile0
    );
    let sidecar = AttributeSidecarDescriptor {
        kind: SidecarKind::ColdPreciseAttributes,
        crc32: compute_crc32(b"cold_attr"),
        offset: 832,
        size: 64,
    };
    assert_eq!(
        AttributeSidecarDescriptor::from_bytes(&sidecar.to_bytes()).unwrap(),
        sidecar
    );
    validate_directory_layout(1024, 10, &[tile0, tile1], &[sidecar])
        .expect("valid monotonic directory layout must pass");

    // 3. 边界：0 原子空分子合法往返
    let empty_mol = Molecule::new();
    let empty_path = std::env::temp_dir().join("molnova_verify_p4_01_empty.mnov");
    write_mnov_v1(&empty_mol, &empty_path).expect("write empty .mnov");
    let empty_restored = read_mnov_v1(&empty_path).expect("read empty .mnov");
    assert_eq!(empty_restored.atom_count(), 0);

    // 4. 架构规范文档存在
    let doc_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("docs/architecture/format_mnov_v1.md");
    assert!(
        doc_path.is_file(),
        "docs/architecture/format_mnov_v1.md must exist"
    );

    let _ = std::fs::remove_file(&tmp_path);
    let _ = std::fs::remove_file(&empty_path);
}

#[test]
fn verify_p4_01_reject_truncated_bad_crc_unordered_offset_version_and_endian() {
    let mut header_bytes = MnovHeader {
        magic: MNOV_MAGIC,
        major_version: MNOV_MAJOR_VERSION,
        minor_version: 0,
        tile_size: 4096,
        atom_count: 1,
        tile_count: 1,
        payload_crc32: 0,
        hot_offset: MNOV_HEADER_SIZE as u64,
        cold_offset: MNOV_HEADER_SIZE as u64 + 8,
        source_sha256: [0u8; 64],
    }
    .to_bytes();

    // 1. 反例：截断文件拒绝
    assert!(matches!(
        MnovHeader::from_bytes(&header_bytes[..32]),
        Err(MnovError::Truncated { .. })
    ));

    // 2. 反例：坏魔数拒绝
    let mut bad_magic = header_bytes;
    bad_magic[0] = b'X';
    assert!(matches!(
        MnovHeader::from_bytes(&bad_magic),
        Err(MnovError::InvalidMagic)
    ));

    // 3. 反例：未知主版本拒绝（保留迁移路径）
    let mut bad_ver = header_bytes;
    bad_ver[8..10].copy_from_slice(&99u16.to_le_bytes());
    assert!(matches!(
        MnovHeader::from_bytes(&bad_ver),
        Err(MnovError::UnsupportedVersion(99))
    ));

    // 4. 反例：不支持的大端/未知字节序拒绝
    header_bytes[36] = 2;
    assert!(matches!(
        MnovHeader::from_bytes(&header_bytes),
        Err(MnovError::UnsupportedEndian(2))
    ));

    // 5. 反例：坏 CRC32 拒绝
    let payload = b"molnova_payload_check";
    let crc = compute_crc32(payload);
    assert!(validate_crc(payload, crc).is_ok());
    assert!(matches!(
        validate_crc(payload, crc ^ 1),
        Err(MnovError::CrcMismatch { .. })
    ));

    // 6. 反例：乱序 offset 与 u64 溢出均拒绝
    let t_a = TileDirectoryEntry {
        tile_id: 0,
        atom_count: 5,
        first_atom_id: 0,
        hot_offset: 300,
        hot_size: 40,
        cold_offset: 600,
        cold_size: 120,
        crc32: 0,
    };
    let t_b_unordered = TileDirectoryEntry {
        tile_id: 1,
        atom_count: 5,
        first_atom_id: 5,
        hot_offset: 320, // 与 tile 0 [300..340] 重叠乱序
        hot_size: 40,
        cold_offset: 720,
        cold_size: 120,
        crc32: 0,
    };
    assert!(matches!(
        validate_directory_layout(2048, 10, &[t_a, t_b_unordered], &[]),
        Err(MnovError::UnorderedOffset(_))
    ));

    let t_overflow = TileDirectoryEntry {
        tile_id: 0,
        atom_count: 1,
        first_atom_id: 0,
        hot_offset: u64::MAX - 4,
        hot_size: 32,
        cold_offset: 200,
        cold_size: 32,
        crc32: 0,
    };
    assert!(matches!(
        validate_directory_layout(2048, 1, &[t_overflow], &[]),
        Err(MnovError::BoundsOverflow(_))
    ));
}

// ============================================================================
// P4-03 · 稳定 ID 与 tile directory
// ============================================================================

#[test]
fn verify_p4_03_variable_tiles_over_65536_resident_and_paged_binary_search() {
    use molnova_core::atom::{AtomId, AtomLocation, TileId};
    use molnova_core::storage::directory::TileDirectory;

    // 1. 正例 + 边界：70,000 个可变长 tile（超过 65,536 门槛，彻底证明无 tile_id<<16 碰撞）
    let tile_count = 70_000usize;
    let mut counts = Vec::with_capacity(tile_count);
    for t in 0..tile_count {
        // 可变长度 1..=17 周期分布，含长度 1 与较大 tile（第 100 号放 70_000 个原子 > u16::MAX）
        let c = if t == 100 {
            70_000u32
        } else {
            ((t % 17) + 1) as u32
        };
        counts.push(c);
    }

    let dir_res = TileDirectory::from_tile_counts_resident(&counts).expect("resident directory");
    let dir_paged =
        TileDirectory::from_tile_counts_paged(&counts, 256, 8).expect("paged directory");

    assert_eq!(dir_res.tile_count(), 70_000);
    assert_eq!(dir_paged.tile_count(), 70_000);
    assert_eq!(dir_res.total_atoms(), dir_paged.total_atoms());
    assert_eq!(dir_res.layout_fingerprint(), dir_paged.layout_fingerprint());
    assert!(!dir_res.is_paged());
    assert!(dir_paged.is_paged());

    let n = dir_res.total_atoms();
    assert!(n > 600_000);

    // 边界：AtomId(0) 与 AtomId(N-1)
    let loc_first = dir_res.locate(AtomId(0)).expect("locate AtomId(0)");
    assert_eq!(
        loc_first,
        AtomLocation {
            tile_id: TileId(0),
            local_index: 0
        }
    );
    assert_eq!(dir_res.atom_id_for(loc_first).unwrap(), AtomId(0));
    assert_eq!(dir_paged.locate(AtomId(0)), Some(loc_first));

    let last_id = AtomId((n - 1) as u32);
    let loc_last = dir_res.locate(last_id).expect("locate AtomId(N-1)");
    assert_eq!(loc_last.tile_id, TileId(69_999));
    assert_eq!(loc_last.local_index, counts[69_999] - 1);
    assert_eq!(dir_res.atom_id_for(loc_last).unwrap(), last_id);
    assert_eq!(dir_paged.locate(last_id), Some(loc_last));

    // 验证跨 65,536 tile 边界（tile 65535, 65536, 65537）与超大单 tile（tile 100 local_index = 69999）
    for &probe_tile in &[0u32, 100, 65_535, 65_536, 65_537, 69_999] {
        let rec = dir_res.get_tile(TileId(probe_tile)).unwrap();
        assert_eq!(rec.tile_id, TileId(probe_tile));
        assert_eq!(dir_paged.get_tile(TileId(probe_tile)), Some(rec));

        // 首原子与末原子往返一致
        let first_global = AtomId::from_tile_local(rec.first_atom_id, 0).unwrap();
        let last_global = AtomId::from_tile_local(rec.first_atom_id, rec.atom_count - 1).unwrap();
        assert_eq!(
            dir_res.locate(first_global),
            Some(AtomLocation {
                tile_id: TileId(probe_tile),
                local_index: 0
            })
        );
        assert_eq!(
            dir_paged.locate(last_global),
            Some(AtomLocation {
                tile_id: TileId(probe_tile),
                local_index: rec.atom_count - 1
            })
        );
    }

    // 分页目录缓存页数严格受 max_cached_pages=8 约束
    let (cached_pages, _hits, misses) = dir_paged.paged_stats().unwrap();
    assert!(
        cached_pages <= 8,
        "paged cache exceeded bound: {cached_pages}"
    );
    assert!(misses >= 1);
}

#[test]
fn verify_p4_03_negative_bounds_and_selection_migration_on_cache_rebuild() {
    use molnova_core::atom::{AtomId, AtomLocation, TileId};
    use molnova_core::storage::directory::{TileDirectory, TileRecord, migrate_named_selections};
    use std::collections::{BTreeMap, HashMap};

    // 1. 边界：空目录
    let empty = TileDirectory::from_tile_counts_resident(&[]).expect("empty dir");
    assert_eq!(empty.total_atoms(), 0);
    assert_eq!(empty.locate(AtomId(0)), None);

    // 2. 反例：越界 AtomId、非法 local_index、非连续目录记录、0 原子 tile 全部拒绝
    let old_dir = TileDirectory::from_tile_counts_resident(&[10, 20, 30]).unwrap();
    assert_eq!(old_dir.locate(AtomId(60)), None);
    assert_eq!(old_dir.locate(AtomId(u32::MAX)), None);
    assert!(
        old_dir
            .atom_id_for(AtomLocation {
                tile_id: TileId(0),
                local_index: 10
            })
            .is_err()
    );
    assert!(
        old_dir
            .atom_id_for(AtomLocation {
                tile_id: TileId(99),
                local_index: 0
            })
            .is_err()
    );
    assert!(TileDirectory::from_tile_counts_resident(&[5, 0, 5]).is_err());

    let bad_gap = vec![
        TileRecord {
            tile_id: TileId(0),
            first_atom_id: 0,
            atom_count: 4,
            byte_offset: 256,
            byte_len: 32,
            crc32: 0,
        },
        TileRecord {
            tile_id: TileId(1),
            first_atom_id: 5, // 故意跳过 AtomId(4)
            atom_count: 4,
            byte_offset: 288,
            byte_len: 32,
            crc32: 0,
        },
    ];
    assert!(TileDirectory::from_records_resident(bad_gap).is_err());

    // 3. 缓存重建：命名选择集必须显式迁移，无显式 remap 绝不默默替换 ID
    let new_dir = TileDirectory::from_tile_counts_resident(&[15, 15, 30]).unwrap();
    assert_ne!(old_dir.layout_fingerprint(), new_dir.layout_fingerprint());

    let mut named_sets = BTreeMap::new();
    named_sets.insert("active_site".to_string(), vec![AtomId(2), AtomId(25)]);
    named_sets.insert("ligand".to_string(), vec![AtomId(59)]);

    // 反例：无显式映射必须拒绝
    assert!(migrate_named_selections(&old_dir, &new_dir, &named_sets, None).is_err());

    // 反例：不完整映射（漏掉 AtomId(59)）或映射到越界 ID 必须拒绝
    let mut incomplete_remap = HashMap::new();
    incomplete_remap.insert(AtomId(2), AtomId(12));
    incomplete_remap.insert(AtomId(25), AtomId(35));
    assert!(
        migrate_named_selections(&old_dir, &new_dir, &named_sets, Some(&incomplete_remap)).is_err()
    );

    let mut oob_remap = incomplete_remap.clone();
    oob_remap.insert(AtomId(59), AtomId(60));
    assert!(migrate_named_selections(&old_dir, &new_dir, &named_sets, Some(&oob_remap)).is_err());

    // 正例：完整显式迁移保留名称与精确新 ID
    let mut valid_remap = incomplete_remap;
    valid_remap.insert(AtomId(59), AtomId(0));
    let migrated =
        migrate_named_selections(&old_dir, &new_dir, &named_sets, Some(&valid_remap)).unwrap();
    assert!(migrated.layout_changed);
    assert_eq!(migrated.migrated_atom_refs, 3);
    assert_eq!(
        migrated.sets.get("active_site").unwrap(),
        &vec![AtomId(12), AtomId(35)]
    );
    assert_eq!(migrated.sets.get("ligand").unwrap(), &vec![AtomId(0)]);

    // 同布局无重建时直接通过
    let same = migrate_named_selections(&old_dir, &old_dir, &named_sets, None).unwrap();
    assert!(!same.layout_changed);
    assert_eq!(same.sets, named_sets);
}
