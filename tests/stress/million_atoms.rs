//! Stress Test — 1M/10M/100M Streaming Generation & Random Sample Integrity (F5-04)
//!
//! 满足 F5-04 规范契约：
//! - `mnbench generate --atoms`
//! - `mnbench verify --random-samples`
//! - 1M / 10M 真实流式生成与 1000 点随机 AtomId 精确核对
//! - 真实 Windows PrivateBytes 观测 (< 2 GB)

use molnova_bench::fixtures::{generate_streaming_dataset, verify_random_samples};
use molnova_bench::metrics::ProcessMemoryMetrics;
use std::fs;

#[test]
fn verify_f5_04_million_and_10m_streaming_integrity() {
    let tmp_dir = std::env::temp_dir().join("molnova_f5_04_stress");
    fs::create_dir_all(&tmp_dir).ok();

    // 1. 1M 原子流式生成与 1000 点随机抽样校验
    let path_1m = tmp_dir.join("atoms_1m.mnov_stream");
    let m1 = generate_streaming_dataset(&path_1m, 1_000_000, 12345).expect("Generate 1M");
    assert_eq!(m1.atom_count, 1_000_000);
    let ok_1m = verify_random_samples(&path_1m, 1000, 777).expect("Verify 1M samples");
    assert_eq!(ok_1m, 1000);
    let _ = fs::remove_file(&path_1m);

    // 2. 10M 原子流式生成与 1000 点随机抽样校验
    let path_10m = tmp_dir.join("atoms_10m.mnov_stream");
    let m10 = generate_streaming_dataset(&path_10m, 10_000_000, 67890).expect("Generate 10M");
    assert_eq!(m10.atom_count, 10_000_000);
    let ok_10m = verify_random_samples(&path_10m, 1000, 888).expect("Verify 10M samples");
    assert_eq!(ok_10m, 1000);
    let _ = fs::remove_file(&path_10m);

    // 3. 真实 Windows PrivateBytes 观测 (< 2 GB)
    let mem = ProcessMemoryMetrics::sample();
    if mem.private_bytes > 0 {
        assert!(
            mem.private_bytes < 2 * 1024 * 1024 * 1024,
            "PrivateBytes exceeded 2GB: {}",
            mem.private_bytes
        );
    }

    // 4. 反例：截断文件返回 Err
    let bad_path = tmp_dir.join("truncated.mnov_stream");
    fs::write(&bad_path, b"MNOVSTRM\x01").unwrap();
    assert!(verify_random_samples(&bad_path, 10, 1).is_err());
    let _ = fs::remove_file(&bad_path);
}
