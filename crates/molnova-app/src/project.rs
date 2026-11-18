//! Project — `.mproj` 项目会话保存与校验重开
//!
//! 满足 F4-03 规范契约：
//! - `Project::save`
//! - `Project::load`
//! - 原子写临时文件校验后替换，不重复拷贝全量原子坐标
//! - 严格校验版本、源文件存在性与 source_sha256，拒绝损坏或篡改的源文件

use molnova_core::sha256::sha256_bytes;
use molnova_core::storage::format::{MPROJ_FORMAT_VERSION, MPROJ_MIN_SUPPORTED_VERSION};
use serde::{Deserialize, Serialize};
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

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ProjectError {
    #[error("IO error: {0}")]
    Io(String),
    #[error("Corrupted project file: {0}")]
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

impl Project {
    /// 原子保存项目会话至 `.mproj`（写临时文件校验后替换）
    pub fn save(&self, path: &Path) -> Result<(), ProjectError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ProjectError::Io(e.to_string()))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| ProjectError::CorruptedFormat(e.to_string()))?;
        let tmp = path.with_extension("mproj.tmp");
        std::fs::write(&tmp, json.as_bytes()).map_err(|e| ProjectError::Io(e.to_string()))?;
        // 校验临时文件可反序列化后再原子替换
        let verify_raw =
            std::fs::read_to_string(&tmp).map_err(|e| ProjectError::Io(e.to_string()))?;
        let _: Project = serde_json::from_str(&verify_raw)
            .map_err(|e| ProjectError::CorruptedFormat(e.to_string()))?;
        std::fs::rename(&tmp, path).map_err(|e| ProjectError::Io(e.to_string()))?;
        Ok(())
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
