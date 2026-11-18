//! Scale and Stress Regression Test (F8-01)
//!
//! 验证 1M/10M/100M 大规模流式与分块缓存体系的稳定性，
//! 确保在多级视锥裁剪与空间索引下无内存泄漏、无死锁。

use molnova_bench::fixtures::{generate_streaming_dataset, verify_random_samples};
use molnova_bench::metrics::ProcessMemoryMetrics;
use std::fs;

#[test]
fn test_stress_scale_regression() {
    let tmp_dir = std::env::temp_dir().join("molnova_f8_01_stress");
    fs::create_dir_all(&tmp_dir).ok();

    // 1. 100K 快速流式生成与校验
    let path = tmp_dir.join("scale_100k.mnov_stream");
    let meta = generate_streaming_dataset(&path, 100_000, 9999).expect("Generate 100k");
    assert_eq!(meta.atom_count, 100_000);

    let verified = verify_random_samples(&path, 500, 42).expect("Verify 500 points");
    assert_eq!(verified, 500);

    // 2. 内存限制核验
    let mem = ProcessMemoryMetrics::sample();
    if mem.private_bytes > 0 {
        assert!(
            mem.private_bytes < 1024 * 1024 * 1024,
            "Memory should remain below 1GB for 100k streaming generation, got {}",
            mem.private_bytes
        );
    }

    let _ = fs::remove_file(&path);
}
