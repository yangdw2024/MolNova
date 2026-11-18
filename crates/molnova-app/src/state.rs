//! AppState — 核心应用状态机与加载状态管理
//!
//! 满足 F2-06 规范契约：
//! - `AppState::open_file`
//! - `AppState::on_load_result`
//! - `AppState::cancel_load`

use crate::load_job::{LoadJob, LoadJobPoll};
use molnova_core::molecule::Molecule;
use molnova_render::camera::Camera;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MAX_RECENT_FILES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    Empty,
    Loading { loaded_atoms: u64, path: PathBuf },
    Ready,
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayMode {
    #[default]
    BallAndStick,
    Vdw,
    Wireframe,
}

/// MolNova 主应用状态机（唯一权威 Scene 所有权）
pub struct AppState {
    pub camera: Camera,
    pub active_scene: Option<Arc<Molecule>>,
    pub active_job: Option<LoadJob>,
    pub load_status: LoadStatus,
    pub window_size: (u32, u32),
    pub display_mode: DisplayMode,
    pub recent_files: VecDeque<PathBuf>,
    pub error_dialog: Option<String>,
    pub open_dialog_open: bool,
    pub open_path_input: String,
    pub pending_upload: bool,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    pub fn new() -> Self {
        Self {
            camera: Camera::new(),
            active_scene: None,
            active_job: None,
            load_status: LoadStatus::Empty,
            window_size: (1024, 720),
            display_mode: DisplayMode::default(),
            recent_files: VecDeque::with_capacity(MAX_RECENT_FILES),
            error_dialog: None,
            open_dialog_open: false,
            open_path_input: String::new(),
            pending_upload: false,
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.window_size = (width, height);
    }

    /// 打开指定文件（PDB / GRO）：非阻塞启动后台加载线程，旧场景保持完好
    pub fn open_file(&mut self, path: impl AsRef<Path>) {
        let path = path.as_ref();
        let path_buf = path.to_path_buf();

        if !path.is_file() {
            let msg = format!("File not found: {}", path.display());
            self.load_status = LoadStatus::Error(msg.clone());
            self.error_dialog = Some(msg);
            return;
        }

        // 维护最近文件列表（去重并保留最多 MAX_RECENT_FILES 条）
        self.recent_files.retain(|p| p != &path_buf);
        self.recent_files.push_front(path_buf.clone());
        if self.recent_files.len() > MAX_RECENT_FILES {
            self.recent_files.truncate(MAX_RECENT_FILES);
        }

        // 若已有后台加载任务，先请求取消旧任务
        if let Some(old) = self.active_job.take() {
            old.cancel();
        }

        self.load_status = LoadStatus::Loading {
            loaded_atoms: 0,
            path: path_buf.clone(),
        };
        self.error_dialog = None;
        self.active_job = Some(LoadJob::start(path_buf));
    }

    /// 取消当前后台加载任务，保留上一个有效场景
    pub fn cancel_load(&mut self) {
        if let Some(job) = self.active_job.take() {
            job.cancel();
        }
        self.load_status = if self.active_scene.is_some() {
            LoadStatus::Ready
        } else {
            LoadStatus::Empty
        };
    }

    /// 处理后台加载返回的结果（用于状态机闭环与单元测试模拟）
    pub fn on_load_result(&mut self, result: Result<Molecule, String>) -> bool {
        self.active_job = None;
        match result {
            Ok(mol) => match mol.validate() {
                Ok(()) => {
                    self.active_scene = Some(Arc::new(mol));
                    self.load_status = LoadStatus::Ready;
                    self.pending_upload = true;
                    self.error_dialog = None;
                    true
                }
                Err(e) => {
                    let msg = format!("Validation failed: {e}");
                    self.load_status = LoadStatus::Error(msg.clone());
                    self.error_dialog = Some(msg);
                    false
                }
            },
            Err(e) => {
                self.load_status = LoadStatus::Error(e.clone());
                self.error_dialog = Some(e);
                false
            }
        }
    }

    /// 非阻塞轮询后台加载结果；仅当加载且校验成功时返回 true
    pub fn poll_load(&mut self) -> bool {
        let Some(job) = self.active_job.as_mut() else {
            return false;
        };
        match job.poll() {
            LoadJobPoll::Pending { loaded_atoms } => {
                self.load_status = LoadStatus::Loading {
                    loaded_atoms,
                    path: job.path.clone(),
                };
                false
            }
            LoadJobPoll::Ready(mol) => self.on_load_result(Ok(*mol)),
            LoadJobPoll::Failed(err) => {
                self.on_load_result(Err(err));
                false
            }
            LoadJobPoll::Cancelled => {
                self.active_job = None;
                self.load_status = if self.active_scene.is_some() {
                    LoadStatus::Ready
                } else {
                    LoadStatus::Empty
                };
                false
            }
        }
    }

    /// 获取当前加载分子的真实原子数量
    pub fn atom_count(&self) -> u64 {
        self.active_scene
            .as_ref()
            .map(|m| m.atom_count())
            .unwrap_or(0)
    }

    /// 获取当前分子的名称
    pub fn molecule_name(&self) -> &str {
        self.active_scene
            .as_ref()
            .map(|m| {
                if m.name.is_empty() {
                    "Untitled"
                } else {
                    m.name.as_str()
                }
            })
            .unwrap_or("No molecule loaded")
    }
}
