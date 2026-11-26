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
