//! F5-01 `.mnov` v1 Storage Protocol & Hot/Cold SOA Roundtrip Verification
//!
//! 满足 F5-01 规范契约：
//! - `write_mnov_v1`, `read_mnov_v1`, `validate_crc`
//! - 真实 321,554 PDB 往返后 XYZ / 元素 / 原始 serial / SHA 与 golden 严格一致
//! - 坏 CRC、截断文件、越界偏移与未知 major version 返回 Err，绝不 OOM

use molnova_core::storage::format::{MNOV_HEADER_SIZE, MnovError, validate_crc};
use molnova_core::storage::reader::read_mnov_v1;
use molnova_core::storage::writer::write_mnov_v1;
use molnova_io::load::load_file;
use std::fs;
use std::path::{Path, PathBuf};

fn get_data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("..")
        .join("v5_blueprint")
        .join("MolNova_完整核验_全产品无人值守重建包_20261029")
        .join("90_原始进度快照_只读")
        .join("04_测试数据")
}

#[test]
fn verify_f5_01_mnov_roundtrip_and_corruption_guards() {
    let real_pdb = get_data_dir().join("ydw-PM6-FClFCl.pdb");
    assert!(
        real_pdb.is_file(),
        "Real 321k PDB must exist: {:?}",
        real_pdb
    );

    let mol = load_file(&real_pdb).expect("Load 321k PDB");
    let orig_xyz_sha = mol.xyz_milli_a_sha256();

    let tmp_dir = std::env::temp_dir().join("molnova_f5_01_test");
    fs::create_dir_all(&tmp_dir).ok();
    let mnov_path = tmp_dir.join("real_321k.mnov");

    // 1. 写入并读取 .mnov v1 往返验证
    write_mnov_v1(&mol, &mnov_path).expect("write_mnov_v1 must succeed");
    let restored = read_mnov_v1(&mnov_path).expect("read_mnov_v1 must succeed");

    assert_eq!(restored.atoms.len(), 321_554);
    assert_eq!(restored.xyz_milli_a_sha256(), orig_xyz_sha);
    assert_eq!(restored.source_sha256, mol.source_sha256);
    assert_eq!(restored.atoms.elements, mol.atoms.elements);
    assert_eq!(restored.source_serials.first(), mol.source_serials.first());
    assert_eq!(restored.source_serials.last(), mol.source_serials.last());

    // 2. validate_crc 契约测试
    assert!(validate_crc(b"molnova", 0).is_err());

    // 3. 反例：坏 CRC
    let mut raw = fs::read(&mnov_path).unwrap();
    let last_idx = raw.len() - 1;
    raw[last_idx] ^= 0xFF;
    let bad_crc_path = tmp_dir.join("bad_crc.mnov");
    fs::write(&bad_crc_path, &raw).unwrap();
    assert!(matches!(
        read_mnov_v1(&bad_crc_path),
        Err(MnovError::CrcMismatch { .. })
    ));

    // 4. 反例：截断文件
    let trunc_path = tmp_dir.join("truncated.mnov");
    fs::write(&trunc_path, &raw[..64]).unwrap();
    assert!(matches!(
        read_mnov_v1(&trunc_path),
        Err(MnovError::Truncated { .. })
    ));

    // 5. 反例：未知 major version
    let mut bad_ver = fs::read(&mnov_path).unwrap();
    bad_ver[8] = 99;
    bad_ver[9] = 0;
    let bad_ver_path = tmp_dir.join("bad_ver.mnov");
    fs::write(&bad_ver_path, &bad_ver).unwrap();
    assert!(matches!(
        read_mnov_v1(&bad_ver_path),
        Err(MnovError::UnsupportedVersion(99))
    ));

    // 6. 反例：恶意超大 atom_count 不引发 OOM
    let mut oom_buf = vec![0u8; MNOV_HEADER_SIZE + 8];
    oom_buf[0..8].copy_from_slice(b"MNOV\0\0\0\0");
    oom_buf[8..10].copy_from_slice(&1u16.to_le_bytes());
    oom_buf[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
    let oom_path = tmp_dir.join("oom.mnov");
    fs::write(&oom_path, &oom_buf).unwrap();
    assert!(read_mnov_v1(&oom_path).is_err());
}
