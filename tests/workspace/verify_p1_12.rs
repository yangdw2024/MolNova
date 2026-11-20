//! P1-12 · 可取消的流式解析任务验证测试
//!
//! 验收条件：
//! - 任务取消在有限时间结束（不卡死）
//! - 非法路径/不存在文件返回 Failed 而非 panic，系统保持交互
//! - 加载任务可以正常完成并返回 Molecule (Ready)
//! - 新增 Rust 测试，函数名以 `verify_p1_12` 开头

use molnova_app::load_job::{LoadJob, LoadJobPoll};
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p1_12_cancellable_load_job() {
    println!("=== P1-12: cancellable streaming load job finishes within finite time ===");

    let root = get_project_root();
    let pdb_path = root
        .join("tests")
        .join("fixtures")
        .join("pdb")
        .join("conect.pdb");

    assert!(pdb_path.exists(), "PDB fixture must exist");

    let mut job = LoadJob::start(pdb_path);

    // 立即发起取消
    job.cancel();
    assert!(job.is_cancelled(), "Cancel flag must be true");

    // 轮询直至取消被确认或任务结束（超时设定为 3 秒）
    let start = Instant::now();
    let mut finished = false;
    while start.elapsed() < Duration::from_secs(3) {
        match job.poll() {
            LoadJobPoll::Cancelled | LoadJobPoll::Ready(_) | LoadJobPoll::Failed(_) => {
                finished = true;
                break;
            }
            LoadJobPoll::Pending { .. } => {
                sleep(Duration::from_millis(10));
            }
        }
    }

    assert!(
        finished,
        "Cancellable job must finish/exit in finite time (< 3s)"
    );
    println!("✓ Job cancelled and terminated in finite time");
}

#[test]
fn verify_p1_12_nonexistent_and_invalid_path_handled_gracefully() {
    println!("=== P1-12: non-existent path handled gracefully without panic ===");

    let invalid_path = PathBuf::from("E:\\non_existent_folder_xyz_123\\missing.pdb");
    let mut job = LoadJob::start(invalid_path);

    let start = Instant::now();
    let mut failed = false;
    while start.elapsed() < Duration::from_secs(3) {
        match job.poll() {
            LoadJobPoll::Failed(msg) => {
                println!("✓ Gracefully reported failure: {msg}");
                failed = true;
                break;
            }
            LoadJobPoll::Pending { .. } => {
                sleep(Duration::from_millis(10));
            }
            other => panic!("Unexpected poll result for missing file: {:?}", other),
        }
    }

    assert!(failed, "Missing file must transition to Failed state");
    println!("✓ Invalid path handled cleanly without panic");
}

#[test]
fn verify_p1_12_normal_load_job_completion() {
    println!("=== P1-12: normal load job successfully produces ready molecule ===");

    let root = get_project_root();
    let pdb_path = root
        .join("tests")
        .join("fixtures")
        .join("pdb")
        .join("conect.pdb");

    let mut job = LoadJob::start(pdb_path);

    let start = Instant::now();
    let mut ready = false;
    while start.elapsed() < Duration::from_secs(5) {
        match job.poll() {
            LoadJobPoll::Ready(mol) => {
                assert!(!mol.atoms.is_empty(), "Molecule must have atoms");
                ready = true;
                break;
            }
            LoadJobPoll::Pending { loaded_atoms } => {
                println!("Loading in progress, loaded atoms: {loaded_atoms}");
                sleep(Duration::from_millis(20));
            }
            LoadJobPoll::Failed(err) => panic!("Load job unexpectedly failed: {err}"),
            LoadJobPoll::Cancelled => panic!("Load job unexpectedly cancelled"),
        }
    }

    assert!(ready, "Load job must successfully reach Ready status");
    println!("✓ Normal load job produced valid ready molecule");
}
