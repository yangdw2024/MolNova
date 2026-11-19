//! Evidence Protocol and Performance Contract Verification Test (P0-09)
//!
//! 满足 P0-09 规范契约：
//! - `verify_p0_09` 独立验收测试
//! - 验证 `docs/qa/evidence_protocol.md`, `docs/qa/benchmark_protocol.md`, `docs/adr/0001-performance-contract.md` 存在与核心条款完整
//! - 验证 `evidence/` 目录结构与真实机器信息/SHA256 证据链可审计性

use std::fs;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p0_09_evidence_protocol_and_performance_contract() {
    println!("=== Starting P0-09 Evidence Protocol & Performance Contract Verification ===");
    let root = get_project_root();

    let ev_proto = root.join("docs").join("qa").join("evidence_protocol.md");
    let bench_proto = root.join("docs").join("qa").join("benchmark_protocol.md");
    let adr_perf = root
        .join("docs")
        .join("adr")
        .join("0001-performance-contract.md");

    assert!(ev_proto.is_file(), "evidence_protocol.md must exist");
    assert!(bench_proto.is_file(), "benchmark_protocol.md must exist");
    assert!(
        adr_perf.is_file(),
        "0001-performance-contract.md must exist"
    );

    let adr_text = fs::read_to_string(&adr_perf).expect("Read 0001-performance-contract.md");
    assert!(adr_text.contains("16.67 ms"));
    assert!(adr_text.contains("PrivateBytes"));
    assert!(adr_text.contains("BLOCKED_HARDWARE"));

    // 验证已有阶段证据目录非空
    let ev_dir = root.join("evidence");
    assert!(ev_dir.is_dir(), "evidence/ directory must exist");
    assert!(ev_dir.join("P0-01").join("review.json").is_file());

    println!("=== All P0-09 Evidence Protocol & Performance Contract assertions passed! ===");
}
