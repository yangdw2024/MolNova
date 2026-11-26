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

// ============================================================================
// P4-04 · 流式缓存生成及原子提交
// ============================================================================

#[inline]
fn p4_04_oracle_atom(atom_id: u64) -> ([f64; 3], u8) {
    let mut x = atom_id.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let y = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    let z = y ^ (y >> 31);
    let px = ((x & 0xFFFF_FFFF) as f64) * 1e-4 - 200_000.0;
    let py = ((y & 0xFFFF_FFFF) as f64) * 1e-4 - 200_000.0;
    let pz = ((z & 0xFFFF_FFFF) as f64) * 1e-4 - 200_000.0;
    let el = ((z % 18) + 1) as u8;
    ([px, py, pz], el)
}

#[test]
fn verify_p4_04_streaming_empty_1m_10m_roundtrip_and_random_1000_atoms() {
    use molnova_core::atom::{AtomId, TileId};
    use molnova_core::storage::reader::MnovReader;
    use molnova_core::storage::writer::{MnovWriter, MnovWriterOptions, STREAM_TILE_ATOM_BYTES};

    let base_dir = std::env::temp_dir().join("molnova_verify_p4_04_roundtrip");
    let _ = std::fs::remove_dir_all(&base_dir);
    std::fs::create_dir_all(&base_dir).unwrap();

    // 1. 边界：0 原子空文件流式提交与读取
    let empty_path = base_dir.join("empty.mnov");
    let empty_summary = MnovWriter::create(&empty_path, MnovWriterOptions::default())
        .unwrap()
        .finalize()
        .unwrap();
    assert_eq!(empty_summary.total_atoms, 0);
    assert_eq!(empty_summary.tile_count, 0);
    let mut empty_reader = MnovReader::open(&empty_path).unwrap();
    assert_eq!(empty_reader.total_atoms(), 0);
    assert!(empty_reader.read_precise(AtomId(0)).is_err());

    // 2. 正例：1M 与 10M 流式分块生成、限制内存峰值、随机 1000 atom 精确一致
    for &(label, total_n) in &[("1m", 1_000_000u64), ("10m", 10_000_000u64)] {
        let out_path = base_dir.join(format!("scene_{label}.mnov"));
        let batch_cap = 65_536usize;
        let mut writer = MnovWriter::create(
            &out_path,
            MnovWriterOptions {
                max_batch_atoms: batch_cap,
                max_file_bytes: None,
                source_sha256: Some(format!("sha256_{label}_deterministic")),
            },
        )
        .unwrap();

        let mut batch_pos = Vec::with_capacity(batch_cap);
        let mut batch_el = Vec::with_capacity(batch_cap);
        let mut id = 0u64;
        while id < total_n {
            batch_pos.clear();
            batch_el.clear();
            let end = (id + batch_cap as u64).min(total_n);
            for cur in id..end {
                let (p, el) = p4_04_oracle_atom(cur);
                batch_pos.push(p);
                batch_el.push(el);
            }
            writer.write_batch(&batch_pos, &batch_el).unwrap();
            id = end;
        }
        let summary = writer.finalize().unwrap();
        assert_eq!(summary.total_atoms, total_n);
        assert!(
            summary.peak_batch_buffer_bytes <= batch_cap * STREAM_TILE_ATOM_BYTES,
            "batch buffer peak {} exceeded cap",
            summary.peak_batch_buffer_bytes
        );

        let mut reader = MnovReader::open(&out_path).unwrap();
        assert_eq!(reader.total_atoms(), total_n);
        assert_eq!(
            reader.source_sha256(),
            Some(format!("sha256_{label}_deterministic").as_str())
        );

        // 首、尾与随机 1000 个 AtomId 精确回读校验
        let mut probe_ids = Vec::with_capacity(1002);
        probe_ids.push(0u64);
        probe_ids.push(total_n - 1);
        let mut rng = 0x517C_C1B7_2722_0A95u64 ^ total_n;
        for _ in 0..1000 {
            rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            probe_ids.push(rng % total_n);
        }
        for &aid in &probe_ids {
            let got = reader.read_precise(AtomId(aid as u32)).unwrap();
            let (exp_pos, exp_el) = p4_04_oracle_atom(aid);
            assert_eq!(got.atom_id, AtomId(aid as u32));
            assert_eq!(got.position, exp_pos);
            assert_eq!(got.element, exp_el);
        }

        // read_tile 整块校验
        let tile0 = reader.read_tile(TileId(0)).unwrap();
        assert_eq!(tile0.record.atom_count as usize, batch_cap);
        assert_eq!(tile0.positions[0], p4_04_oracle_atom(0).0);

        // 立即删除大临时文件释放磁盘空间
        let _ = std::fs::remove_file(&out_path);
    }

    let _ = std::fs::remove_dir_all(&base_dir);
}

#[test]
fn verify_p4_04_disk_full_abnormal_drop_and_crc_corruption_preserve_old_cache() {
    use molnova_core::atom::{AtomId, TileId};
    use molnova_core::storage::format::MnovError;
    use molnova_core::storage::reader::MnovReader;
    use molnova_core::storage::writer::{MnovWriter, MnovWriterOptions, cleanup_stale_temps};

    let base_dir = std::env::temp_dir().join("molnova_verify_p4_04_faults");
    let _ = std::fs::remove_dir_all(&base_dir);
    std::fs::create_dir_all(&base_dir).unwrap();

    // 1. 先原子提交一份合法旧缓存
    let target = base_dir.join("valid_cache.mnov");
    {
        let mut w = MnovWriter::create(&target, MnovWriterOptions::default()).unwrap();
        w.write_batch(&[[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]], &[6, 8])
            .unwrap();
        w.finalize().unwrap();
    }
    let original_bytes = std::fs::read(&target).unwrap();

    // 2. 反例：模拟磁盘满（max_file_bytes 过小）写同一目标，必须返回错误、清理 temp，且旧缓存逐字节完好
    let tmp_disk_full;
    {
        let mut w = MnovWriter::create(
            &target,
            MnovWriterOptions {
                max_batch_atoms: 16,
                max_file_bytes: Some(160), // 仅够写头，不够写 tile
                source_sha256: None,
            },
        )
        .unwrap();
        tmp_disk_full = w.temp_path().to_path_buf();
        let err = w.write_batch(&[[9.0, 9.0, 9.0]; 10], &[7; 10]);
        assert!(err.is_err(), "simulated disk full must return Err");
    }
    assert!(
        !tmp_disk_full.exists(),
        "Drop after disk full must delete temp file"
    );
    assert_eq!(
        std::fs::read(&target).unwrap(),
        original_bytes,
        "old valid cache must remain byte-for-byte intact after disk full"
    );

    // 3. 反例：异常退出 / 取消（未调用 finalize 直接 Drop 或 abort）清理 temp 且不破坏旧缓存
    let tmp_aborted;
    {
        let mut w = MnovWriter::create(&target, MnovWriterOptions::default()).unwrap();
        tmp_aborted = w.temp_path().to_path_buf();
        w.write_batch(&[[99.0, 88.0, 77.0]], &[1]).unwrap();
        assert!(tmp_aborted.exists());
        // 不调用 finalize 直接离开作用域模拟崩溃/取消
    }
    assert!(
        !tmp_aborted.exists(),
        "unfinalized temp file must be removed on Drop"
    );
    assert_eq!(std::fs::read(&target).unwrap(), original_bytes);

    let mut reader = MnovReader::open(&target).unwrap();
    assert_eq!(reader.total_atoms(), 2);
    assert_eq!(
        reader.read_precise(AtomId(1)).unwrap().position,
        [4.0, 5.0, 6.0]
    );

    // 4. 反例：篡改 tile 载荷 1 bit，read_tile 必须检出每 tile CRC 失败
    let corrupt_path = base_dir.join("corrupt_tile.mnov");
    let mut corrupted = original_bytes.clone();
    corrupted[130] ^= 0x01; // 位于 tile 0 载荷区（偏移 128 起）
    std::fs::write(&corrupt_path, &corrupted).unwrap();
    let mut corrupt_reader = MnovReader::open(&corrupt_path).unwrap();
    assert!(matches!(
        corrupt_reader.read_tile(TileId(0)),
        Err(MnovError::CrcMismatch { .. })
    ));

    // 5. 残留清理工具验证
    let stale_tmp = base_dir.join("orphan.mnov.tmp");
    let stale_log = base_dir.join("orphan.mnov.recovery.log");
    std::fs::write(&stale_tmp, b"stale").unwrap();
    std::fs::write(&stale_log, b"log").unwrap();
    let cleaned = cleanup_stale_temps(&base_dir).unwrap();
    assert_eq!(cleaned, 2);
    assert!(!stale_tmp.exists() && !stale_log.exists());

    let _ = std::fs::remove_dir_all(&base_dir);
}

// ============================================================================
// P4-06 · 空间八叉树和保守视锥剔除
// ============================================================================

fn p4_06_wgpu_view_proj(
    eye: nalgebra::Point3<f32>,
    target: nalgebra::Point3<f32>,
    up: nalgebra::Vector3<f32>,
    fov_y: f32,
    aspect: f32,
    near: f32,
    far: f32,
) -> [f32; 16] {
    let view = nalgebra::Matrix4::look_at_rh(&eye, &target, &up);
    let mut proj = nalgebra::Matrix4::new_perspective(aspect, fov_y, near, far);
    // 转换为 WebGPU [0, 1] 深度范围
    let opengl_to_wgpu = nalgebra::Matrix4::new(
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 0.5, 0.5, //
        0.0, 0.0, 0.0, 1.0,
    );
    proj = opengl_to_wgpu * proj;
    let vp = proj * view;
    let mut out = [0.0f32; 16];
    out.copy_from_slice(vp.as_slice());
    out
}

#[test]
fn verify_p4_06_500_random_scenes_zero_false_negatives_and_deterministic_order() {
    use molnova_core::spatial::{Frustum, Octree};
    use std::collections::HashSet;

    let mut rng = 0x4060_2026_1234_5678u64;
    let mut next_f64 = || -> f64 {
        rng = rng.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((rng >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    };

    // 500 个随机分子与相机视锥场景，逐一与逐原子 brute-force 比较：漏剔除数必须严格为 0
    for scene_idx in 0..500usize {
        let atom_count = 64 + (scene_idx % 96);
        let mut mol = Molecule::new();
        let spread = 100.0 + (scene_idx % 5) as f64 * 40.0;
        for i in 0..atom_count {
            let x = (next_f64() - 0.5) * spread;
            let y = (next_f64() - 0.5) * spread;
            let z = (next_f64() - 0.5) * spread;
            mol.atoms
                .push(
                    PositionAngstrom([x, y, z]),
                    ElementIndex(((i % 10) + 1) as u8),
                    0,
                    0,
                    0,
                )
                .unwrap();
        }

        let octree = Octree::build(&mol, 8, 6);

        // 随机相机位置（包括外部观察与进入 bbox 内部）、FOV、near/far
        let inside_bbox = scene_idx % 10 == 0;
        let dist = if inside_bbox {
            (next_f64() * 20.0) as f32
        } else {
            (60.0 + next_f64() * 200.0) as f32
        };
        let theta = (next_f64() * std::f64::consts::TAU) as f32;
        let phi = ((next_f64() - 0.5) * 2.4) as f32;
        let eye = nalgebra::Point3::new(
            dist * phi.cos() * theta.cos(),
            dist * phi.sin(),
            dist * phi.cos() * theta.sin(),
        );
        let target = nalgebra::Point3::new(
            ((next_f64() - 0.5) * 40.0) as f32,
            ((next_f64() - 0.5) * 40.0) as f32,
            ((next_f64() - 0.5) * 40.0) as f32,
        );
        let up = nalgebra::Vector3::new(0.0, 1.0, 0.0);
        let fov_y = (30.0f32 + (next_f64() * 60.0) as f32).to_radians();
        let aspect = 1.0f32 + (next_f64() * 1.2) as f32;
        let near = 0.5f32 + (next_f64() * 5.0) as f32;
        let far = near + 40.0f32 + (next_f64() * 400.0) as f32;

        let vp = p4_06_wgpu_view_proj(eye, target, up, fov_y, aspect, near, far);
        let frustum = Frustum::from_view_proj(&vp);

        let vis_a = octree.query(&frustum);
        let vis_b = octree.query(&frustum);
        let ids_a = vis_a.collect_atom_ids();
        let ids_b = vis_b.collect_atom_ids();

        // 同视角/同数据下返回完全稳定的顺序
        assert_eq!(
            ids_a, ids_b,
            "scene {scene_idx}: query order must be deterministic"
        );
        let node_ids_a: Vec<u32> = vis_a.nodes.iter().map(|n| n.node_id).collect();
        let node_ids_b: Vec<u32> = vis_b.nodes.iter().map(|n| n.node_id).collect();
        assert_eq!(node_ids_a, node_ids_b);

        // 与逐原子 brute-force 核对：零漏掉（false negatives == 0）
        let returned_set: HashSet<u32> = ids_a.into_iter().collect();
        for i in 0..atom_count {
            let p = i * 3;
            let pos = [
                mol.atoms.positions[p],
                mol.atoms.positions[p + 1],
                mol.atoms.positions[p + 2],
            ];
            if frustum.contains_sphere_f64(pos, 0.0) {
                assert!(
                    returned_set.contains(&(i as u32)),
                    "scene {scene_idx}: atom {i} visible by brute-force was falsely culled!"
                );
            }
        }
    }
}

#[test]
fn verify_p4_06_boundaries_straddling_near_far_inside_bbox_zero_extent_and_invalid() {
    use molnova_core::spatial::{Frustum, FrustumContainment, Octree};

    let vp = p4_06_wgpu_view_proj(
        nalgebra::Point3::new(0.0, 0.0, 50.0),
        nalgebra::Point3::new(0.0, 0.0, 0.0),
        nalgebra::Vector3::new(0.0, 1.0, 0.0),
        60.0f32.to_radians(),
        16.0 / 9.0,
        10.0,
        100.0,
    );
    let frustum = Frustum::from_view_proj(&vp);
    assert!(frustum.is_valid());

    // 1. 跨平面超大节点（覆盖近平面 z=40、远平面 z=-50 与左右边界）绝不误剔
    let straddle = frustum.classify_aabb_f64([-500.0, -500.0, -200.0], [500.0, 500.0, 200.0]);
    assert_eq!(straddle, FrustumContainment::Intersecting);

    // 2. 相机位于 bbox 内部（eye=(0,0,50) 在 [-10,-10,20]..[10,10,80] 内）必须判为可见
    assert_ne!(
        frustum.classify_aabb_f64([-10.0, -10.0, 20.0], [10.0, 10.0, 80.0]),
        FrustumContainment::Outside
    );

    // 3. 近平面前（z=45 > eye.z - near = 40）与远平面后（z=-80 < eye.z - far = -50）完全不可见必须剔除
    assert_eq!(
        frustum.classify_aabb_f64([-1.0, -1.0, 44.0], [1.0, 1.0, 48.0]),
        FrustumContainment::Outside
    );
    assert_eq!(
        frustum.classify_aabb_f64([-1.0, -1.0, -90.0], [1.0, 1.0, -60.0]),
        FrustumContainment::Outside
    );

    // 4. 零跨度 extents=0（单点与大量重合点，padding=0.0）：视锥内保留，视锥外剔除
    let mut single_mol = Molecule::new();
    for _ in 0..32 {
        single_mol
            .atoms
            .push(PositionAngstrom([0.0, 0.0, 0.0]), ElementIndex(6), 0, 0, 0)
            .unwrap();
    }
    let zero_ext_tree = Octree::build_with_padding(&single_mol, 4, 6, 0.0);
    let root = zero_ext_tree.root.as_ref().unwrap();
    assert_eq!(root.bbox.extents(), [0.0, 0.0, 0.0]);
    assert_eq!(root.lod_proxy.atom_count, 32);
    assert!(!root.tile_ranges.is_empty());
    let vis_zero = zero_ext_tree.query(&frustum);
    assert_eq!(vis_zero.total_candidate_atoms, 32);

    // 零跨度点在视锥后方（z=120）必须被剔除
    assert_eq!(
        frustum.classify_aabb_f64([0.0, 0.0, 120.0], [0.0, 0.0, 120.0]),
        FrustumContainment::Outside
    );

    // 5. 反例：空八叉树返回空；非法/倒置/NaN AABB 判为 Outside
    let empty_tree = Octree::build(&Molecule::new(), 8, 4);
    assert!(empty_tree.query(&frustum).nodes.is_empty());
    assert_eq!(
        frustum.classify_aabb_f64([10.0, 0.0, 0.0], [5.0, 1.0, 1.0]),
        FrustumContainment::Outside
    );
    assert_eq!(
        frustum.classify_aabb_f64([f64::NAN, 0.0, 0.0], [1.0, 1.0, 1.0]),
        FrustumContainment::Outside
    );
}
