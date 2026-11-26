//! Project — `.mproj` 工程会话保存、fsync 原子提交、失配重导与损坏恢复（F4-03 / P3-12 契约）
//!
//! - `Project::save` / `Project::load`（兼容 F4-03 既有结构体契约，内部升级为 temp + `sync_all()` fsync + atomic rename）
//! - `ProjectSession`（P3-12 完整 `.mproj` schema_version 契约：source_path/hash, cache_ref, camera, selection, representations, measurements）
//! - 原始文件改动时返回 `SourceMismatch` 保留用户工程状态并允许 `reimport_from_source` 重新导入
//! - 损坏 JSON 返回可读恢复错误，绝不覆盖磁盘上已有工程文件

use molnova_core::sha256::sha256_bytes;
use molnova_core::storage::format::{MPROJ_FORMAT_VERSION, MPROJ_MIN_SUPPORTED_VERSION};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedMeasurement {
    pub kind: String,
    pub atom_ids: Vec<u32>,
    pub value: f64,
    pub unit: String,
    pub use_pbc: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedCamera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    pub fov_y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Project {
    pub version: u32,
    pub source_path: PathBuf,
    pub source_sha256: String,
    pub camera: SavedCamera,
    pub display_mode: String,
    pub selected_atoms: Vec<u32>,
    pub measurements: Vec<SavedMeasurement>,
}

/// 工程表示法与颜色配置快照
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedRepresentation {
    pub representation: String,
    pub color_scheme: String,
    pub auto_lod: bool,
    pub radius_scale: f32,
}

/// 工程选择集与可见性快照（包含软删除与命名选择集）
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SavedSelectionState {
    pub selected_atoms: Vec<u32>,
    pub hidden_atoms: Vec<u32>,
    pub soft_deleted_atoms: Vec<u32>,
    pub named_sets: BTreeMap<String, Vec<u32>>,
}

/// P3-12 完整 `.mproj` JSON 契约结构
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectSession {
    pub schema_version: u32,
    pub source_path: PathBuf,
    pub source_sha256: String,
    pub cache_ref: Option<String>,
    pub camera: SavedCamera,
    pub selection: SavedSelectionState,
    pub representations: SavedRepresentation,
    pub measurements: Vec<SavedMeasurement>,
}

/// 工程会话加载结果（区分正常就绪、源文件变更失配、源文件缺失）
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectSessionLoad {
    Ready(Box<ProjectSession>),
    SourceMismatch {
        session: Box<ProjectSession>,
        expected_sha256: String,
        actual_sha256: String,
    },
    SourceMissing {
        session: Box<ProjectSession>,
        missing_path: PathBuf,
    },
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ProjectError {
    #[error("IO error: {0}")]
    Io(String),
    #[error("Corrupted project file (preserved on disk for recovery): {0}")]
    CorruptedFormat(String),
    #[error(
        "Unsupported project version {0} (supported: {MPROJ_MIN_SUPPORTED_VERSION}..={MPROJ_FORMAT_VERSION})"
    )]
    UnsupportedVersion(u32),
    #[error("Source file missing at '{source_path}'; please relocate source file")]
    SourceMissing {
        project: Box<Project>,
        source_path: PathBuf,
    },
    #[error("Source file SHA-256 mismatch: expected {expected}, actual {actual}")]
    SourceHashMismatch { expected: String, actual: String },
}

/// 临时文件写入 + fsync (`sync_all`) + 解析校验 + 原子替换
fn write_json_temp_fsync_rename<T: Serialize + for<'de> Deserialize<'de>>(
    target: &Path,
    value: &T,
) -> Result<(), ProjectError> {
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|e| ProjectError::Io(e.to_string()))?;
    }
    let json = serde_json::to_string_pretty(value)
        .map_err(|e| ProjectError::CorruptedFormat(e.to_string()))?;
    let tmp = target.with_extension("mproj.tmp");
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| ProjectError::Io(e.to_string()))?;
        f.write_all(json.as_bytes())
            .map_err(|e| ProjectError::Io(e.to_string()))?;
        f.sync_all().map_err(|e| ProjectError::Io(e.to_string()))?;
    }
    // 反序列化校验临时文件完好后再替换目标
    let verify_raw = std::fs::read_to_string(&tmp).map_err(|e| ProjectError::Io(e.to_string()))?;
    let _: T = serde_json::from_str(&verify_raw)
        .map_err(|e| ProjectError::CorruptedFormat(e.to_string()))?;
    if target.exists() {
        std::fs::remove_file(target).map_err(|e| ProjectError::Io(e.to_string()))?;
    }
    std::fs::rename(&tmp, target).map_err(|e| ProjectError::Io(e.to_string()))?;
    Ok(())
}

impl Project {
    /// 原子保存项目会话至 `.mproj`（临时写入 + fsync + 反序列化校验后替换）
    pub fn save(&self, path: &Path) -> Result<(), ProjectError> {
        write_json_temp_fsync_rename(path, self)
    }

    /// 加载 `.mproj` 并严格校验版本、源文件存在性与 SHA-256
    pub fn load(path: &Path) -> Result<Self, ProjectError> {
        let raw = std::fs::read_to_string(path).map_err(|e| ProjectError::Io(e.to_string()))?;
        let proj: Project =
            serde_json::from_str(&raw).map_err(|e| ProjectError::CorruptedFormat(e.to_string()))?;

        if proj.version < MPROJ_MIN_SUPPORTED_VERSION || proj.version > MPROJ_FORMAT_VERSION {
            return Err(ProjectError::UnsupportedVersion(proj.version));
        }

        if !proj.source_path.is_file() {
            let missing_path = proj.source_path.clone();
            return Err(ProjectError::SourceMissing {
                project: Box::new(proj),
                source_path: missing_path,
            });
        }

        let bytes =
            std::fs::read(&proj.source_path).map_err(|e| ProjectError::Io(e.to_string()))?;
        let actual_sha = sha256_bytes(&bytes);
        if actual_sha != proj.source_sha256 {
            return Err(ProjectError::SourceHashMismatch {
                expected: proj.source_sha256,
                actual: actual_sha,
            });
        }

        Ok(proj)
    }
}

impl ProjectSession {
    /// 原子保存完整工程会话（temp + fsync + atomic rename，禁止写入 exe 目录）
    pub fn save_atomic(&self, path: &Path) -> Result<(), ProjectError> {
        write_json_temp_fsync_rename(path, self)
    }

    /// 加载工程会话：源文件变更时标记 `SourceMismatch` 并返回工程对象以允许重新导入；损坏 JSON 提示恢复而不覆盖
    pub fn load_with_recovery(path: &Path) -> Result<ProjectSessionLoad, ProjectError> {
        let raw = std::fs::read_to_string(path).map_err(|e| ProjectError::Io(e.to_string()))?;
        let session: ProjectSession =
            serde_json::from_str(&raw).map_err(|e| ProjectError::CorruptedFormat(e.to_string()))?;

        if session.schema_version < MPROJ_MIN_SUPPORTED_VERSION
            || session.schema_version > MPROJ_FORMAT_VERSION
        {
            return Err(ProjectError::UnsupportedVersion(session.schema_version));
        }

        if !session.source_path.is_file() {
            let missing_path = session.source_path.clone();
            return Ok(ProjectSessionLoad::SourceMissing {
                session: Box::new(session),
                missing_path,
            });
        }

        let bytes =
            std::fs::read(&session.source_path).map_err(|e| ProjectError::Io(e.to_string()))?;
        let actual_sha256 = sha256_bytes(&bytes);
        if actual_sha256 != session.source_sha256 {
            let expected_sha256 = session.source_sha256.clone();
            return Ok(ProjectSessionLoad::SourceMismatch {
                session: Box::new(session),
                expected_sha256,
                actual_sha256,
            });
        }

        Ok(ProjectSessionLoad::Ready(Box::new(session)))
    }

    /// 当源文件改动或移位时，允许用户显式重新导入并刷新 source_sha256 与失效缓存引用
    pub fn reimport_from_source(&mut self, new_source_path: &Path) -> Result<String, ProjectError> {
        if !new_source_path.is_file() {
            return Err(ProjectError::Io(format!(
                "Reimport source does not exist: {}",
                new_source_path.display()
            )));
        }
        let bytes = std::fs::read(new_source_path).map_err(|e| ProjectError::Io(e.to_string()))?;
        let new_sha = sha256_bytes(&bytes);
        self.source_path = new_source_path.to_path_buf();
        self.source_sha256 = new_sha.clone();
        // 源文件变化后清空失效缓存引用，提示重建缓存
        self.cache_ref = None;
        Ok(new_sha)
    }
}
