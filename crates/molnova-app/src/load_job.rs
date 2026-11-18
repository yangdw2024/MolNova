//! LoadJob — 后台线程流式加载分子，支持取消与进度轮询

use molnova_core::molecule::Molecule;
use molnova_io::load::load_file_cancellable;
use molnova_io::streaming::ParseOptions;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::JoinHandle;

/// 后台加载轮询结果
#[derive(Debug)]
pub enum LoadJobPoll {
    Pending { loaded_atoms: u64 },
    Ready(Box<Molecule>),
    Failed(String),
    Cancelled,
}

/// 异步后台加载任务
pub struct LoadJob {
    pub path: PathBuf,
    cancel_flag: Arc<AtomicBool>,
    progress_atoms: Arc<AtomicU64>,
    receiver: Receiver<Result<Molecule, String>>,
    handle: Option<JoinHandle<()>>,
}

impl LoadJob {
    /// 启动后台线程加载指定文件（不阻塞 UI 主线程）
    pub fn start(path: PathBuf) -> Self {
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let progress_atoms = Arc::new(AtomicU64::new(0));
        let (tx, rx) = mpsc::channel();

        let job_path = path.clone();
        let job_cancel = Arc::clone(&cancel_flag);
        let job_progress = Arc::clone(&progress_atoms);

        let handle = std::thread::Builder::new()
            .name("molnova-load".to_string())
            .spawn(move || {
                let mut update_progress = |count: u64| {
                    job_progress.store(count, Ordering::Relaxed);
                };
                let res = load_file_cancellable(
                    &job_path,
                    &ParseOptions::default(),
                    &job_cancel,
                    &mut update_progress,
                )
                .map_err(|e| e.to_string());
                let _ = tx.send(res);
            })
            .ok();

        Self {
            path,
            cancel_flag,
            progress_atoms,
            receiver: rx,
            handle,
        }
    }

    /// 请求取消后台加载
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel_flag.load(Ordering::Relaxed)
    }

    pub fn loaded_atoms(&self) -> u64 {
        self.progress_atoms.load(Ordering::Relaxed)
    }

    /// 非阻塞轮询任务状态
    pub fn poll(&mut self) -> LoadJobPoll {
        match self.receiver.try_recv() {
            Ok(Ok(mol)) => {
                if self.is_cancelled() {
                    LoadJobPoll::Cancelled
                } else {
                    LoadJobPoll::Ready(Box::new(mol))
                }
            }
            Ok(Err(err)) => {
                if self.is_cancelled() {
                    LoadJobPoll::Cancelled
                } else {
                    LoadJobPoll::Failed(err)
                }
            }
            Err(TryRecvError::Empty) => LoadJobPoll::Pending {
                loaded_atoms: self.loaded_atoms(),
            },
            Err(TryRecvError::Disconnected) => {
                if self.is_cancelled() {
                    LoadJobPoll::Cancelled
                } else {
                    LoadJobPoll::Failed("background loader thread disconnected".to_string())
                }
            }
        }
    }
}

impl Drop for LoadJob {
    fn drop(&mut self) {
        self.cancel();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}
