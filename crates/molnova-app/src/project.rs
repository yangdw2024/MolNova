//! Project — `.mproj` 工程会话保存、fsync 原子提交、失配重导与损坏恢复（F4-03 / P3-12 契约）
//!
//! - `Project::save` / `Project::load`（兼容 F4-03 既有结构体契约，内部升级为 temp + `sync_all()` fsync + atomic rename）
//! - `ProjectSession`（P3-12 完整 `.mproj` schema_version 契约：source_path/hash, cache_ref, camera, selection, representations, measurements）
//! - 原始文件改动时返回 `SourceMismatch` 保留用户工程状态并允许 `reimport_from_source` 重新导入
//! - 损坏 JSON 返回可读恢复错误，绝不覆盖磁盘上已有工程文件

use molnova_core::sha256::sha256_bytes;
use molnova_core::storage::format::{
    MNOV_HEADER_SIZE, MNOV_MAGIC, MPROJ_FORMAT_VERSION, MPROJ_MIN_SUPPORTED_VERSION,
};
use molnova_core::storage::reader::{MnovReader, read_mnov_v1};
use molnova_core::storage::writer::{MNOV_STREAM_HEADER_SIZE, MNOV_STREAM_MAGIC};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

/// P7-05 安全上限常量（防止超大工程文件/集合引发内存耗尽或 DoS）
pub const MAX_PROJECT_FILE_BYTES: u64 = 16 * 1024 * 1024; // 16 MiB
pub const MAX_NAMED_SETS: usize = 1_024;
pub const MAX_NAMED_SET_NAME_LEN: usize = 128;
pub const MAX_MEASUREMENTS_PER_PROJECT: usize = 10_000;
pub const MAX_PROJECT_PATH_LEN: usize = 4_096;

/// P7-05 工程路径与安全加载策略
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSecurityPolicy {
    /// 是否已获得用户显式许可访问工程目录外的外部路径
    pub allow_external_source_approved: bool,
    /// 可选工程根目录；为空时默认使用 `.mproj` 所在父目录
    pub project_root: Option<PathBuf>,
    /// 单工程文件最大字节数上限
    pub max_project_bytes: u64,
}

impl ProjectSecurityPolicy {
    /// 严格默认策略：禁止任何路径逃逸，工程外路径必须用户显式许可
    pub fn strict() -> Self {
        Self {
            allow_external_source_approved: false,
            project_root: None,
            max_project_bytes: MAX_PROJECT_FILE_BYTES,
        }
    }

    /// 用户已显式确认许可加载工程目录外的绝对源文件（仍严格禁止 `..` 遍历、UNC 路径与命令/凭据注入）
    pub fn with_external_approval(project_root: Option<PathBuf>) -> Self {
        Self {
            allow_external_source_approved: true,
            project_root,
            max_project_bytes: MAX_PROJECT_FILE_BYTES,
        }
    }
}

/// P7-05 异常回滚与临时文件清理报告
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectRecoveryReport {
    pub removed_stale_tmp: bool,
    pub restored_from_backup: bool,
    pub removed_stale_backup: bool,
}

/// P7-05 `.mnov` 缓存文件边界/偏移/CRC 预校验报告
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MnovSecurityAudit {
    pub format_kind: String,
    pub file_bytes: u64,
    pub atom_count: u64,
    pub tile_count: u32,
}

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
    #[error("Security policy rejected path traversal or unsafe path '{path}': {reason}")]
    PathTraversal { path: String, reason: String },
    #[error(
        "External path '{path}' escapes project directory '{project_root}' and requires explicit user approval"
    )]
    ExternalPathRequiresApproval { path: String, project_root: String },
    #[error("Security limit exceeded: {0}")]
    LimitExceeded(String),
    #[error("Unsafe command or credential reference rejected in '{field}': {reason}")]
    UnsafeContent { field: String, reason: String },
}

fn temp_path_for(target: &Path) -> PathBuf {
    target.with_extension("mproj.tmp")
}

fn backup_path_for(target: &Path) -> PathBuf {
    target.with_extension("mproj.bak")
}

/// 校验字符串中绝不包含 Shell 命令注入或敏感凭据路径引用
pub fn validate_untrusted_identifier(field: &str, value: &str) -> Result<(), ProjectError> {
    if value.len() > MAX_PROJECT_PATH_LEN {
        return Err(ProjectError::LimitExceeded(format!(
            "{field} length {} exceeds max {MAX_PROJECT_PATH_LEN}",
            value.len()
        )));
    }
    if value.contains('\0') {
        return Err(ProjectError::UnsafeContent {
            field: field.to_string(),
            reason: "NUL byte is forbidden".to_string(),
        });
    }
    let lower = value.to_ascii_lowercase();
    const FORBIDDEN_TOKENS: &[&str] = &[
        "$(",
        "`",
        "|",
        ";",
        "&&",
        "||",
        "powershell",
        "cmd.exe",
        "/bin/sh",
        "/bin/bash",
        ".ssh",
        "id_rsa",
        "id_ed25519",
        ".aws\\credentials",
        ".aws/credentials",
        ".netrc",
        ".gnupg",
        "%appdata%",
        "microsoft\\credentials",
        "microsoft/credentials",
        "/etc/shadow",
        "/etc/passwd",
        "ntuser.dat",
    ];
    for token in FORBIDDEN_TOKENS {
        if lower.contains(token) {
            return Err(ProjectError::UnsafeContent {
                field: field.to_string(),
                reason: format!("forbidden command/credential pattern '{token}'"),
            });
        }
    }
    Ok(())
}

fn strip_win_verbatim(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

/// 校验工程中引用的路径（`source_path` / `cache_ref`）无 `..` 路径穿越、无 UNC/设备前缀，
/// 并在严格策略下限制任何逃逸工程目录的路径必须经用户显式许可。
pub fn validate_project_path(
    project_file: &Path,
    candidate: &Path,
    policy: &ProjectSecurityPolicy,
) -> Result<PathBuf, ProjectError> {
    let raw = candidate.to_string_lossy();
    if raw.is_empty() {
        return Err(ProjectError::PathTraversal {
            path: raw.into_owned(),
            reason: "empty path".to_string(),
        });
    }
    if raw.len() > MAX_PROJECT_PATH_LEN {
        return Err(ProjectError::LimitExceeded(format!(
            "path length {} exceeds max {MAX_PROJECT_PATH_LEN}",
            raw.len()
        )));
    }
    if raw.contains('\0') {
        return Err(ProjectError::PathTraversal {
            path: raw.into_owned(),
            reason: "NUL byte in path".to_string(),
        });
    }
    if raw.starts_with(r"\\") || raw.starts_with("//") {
        return Err(ProjectError::PathTraversal {
            path: raw.into_owned(),
            reason: "UNC or Windows device prefix paths are forbidden".to_string(),
        });
    }
    validate_untrusted_identifier("path", &raw)?;

    let has_parent_dir = candidate
        .components()
        .any(|c| matches!(c, Component::ParentDir))
        || raw.split(['/', '\\']).any(|seg| seg == "..");
    if has_parent_dir && (candidate.is_relative() || !policy.allow_external_source_approved) {
        return Err(ProjectError::PathTraversal {
            path: raw.into_owned(),
            reason: "parent directory traversal ('..') is forbidden".to_string(),
        });
    }

    let project_root = policy
        .project_root
        .clone()
        .or_else(|| project_file.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."));
    let resolved = if candidate.is_relative() {
        project_root.join(candidate)
    } else {
        candidate.to_path_buf()
    };

    let norm_root = strip_win_verbatim(
        &project_root
            .canonicalize()
            .unwrap_or_else(|_| project_root.clone()),
    );
    let norm_resolved =
        strip_win_verbatim(&resolved.canonicalize().unwrap_or_else(|_| resolved.clone()));

    if !norm_resolved.starts_with(&norm_root) {
        if candidate.is_relative() {
            return Err(ProjectError::PathTraversal {
                path: raw.into_owned(),
                reason: "relative path escapes project root".to_string(),
            });
        }
        if !policy.allow_external_source_approved {
            return Err(ProjectError::ExternalPathRequiresApproval {
                path: raw.into_owned(),
                project_root: norm_root.display().to_string(),
            });
        }
    }

    Ok(resolved)
}

/// 校验工程会话的集合规模、命名选择集键名与缓存引用安全性
fn validate_session_security(
    project_file: &Path,
    session: &ProjectSession,
    policy: &ProjectSecurityPolicy,
) -> Result<PathBuf, ProjectError> {
    if session.selection.named_sets.len() > MAX_NAMED_SETS {
        return Err(ProjectError::LimitExceeded(format!(
            "named_sets count {} exceeds max {MAX_NAMED_SETS}",
            session.selection.named_sets.len()
        )));
    }
    if session.measurements.len() > MAX_MEASUREMENTS_PER_PROJECT {
        return Err(ProjectError::LimitExceeded(format!(
            "measurements count {} exceeds max {MAX_MEASUREMENTS_PER_PROJECT}",
            session.measurements.len()
        )));
    }
    for key in session.selection.named_sets.keys() {
        if key.len() > MAX_NAMED_SET_NAME_LEN {
            return Err(ProjectError::LimitExceeded(format!(
                "named_set '{key}' length exceeds max {MAX_NAMED_SET_NAME_LEN}"
            )));
        }
        validate_untrusted_identifier("selection.named_sets", key)?;
    }
    if let Some(ref cache_ref) = session.cache_ref {
        validate_untrusted_identifier("cache_ref", cache_ref)?;
        let _ = validate_project_path(project_file, Path::new(cache_ref), policy)?;
    }
    validate_project_path(project_file, &session.source_path, policy)
}

/// P7-05：在读取 `.mnov` 缓存的 offsets / CRC 前执行严格边界与溢出预校验
pub fn validate_mnov_cache_file(
    path: &Path,
    policy: &ProjectSecurityPolicy,
) -> Result<MnovSecurityAudit, ProjectError> {
    let resolved = validate_project_path(path, path, policy)?;
    let meta = std::fs::metadata(&resolved).map_err(|e| ProjectError::Io(e.to_string()))?;
    let file_bytes = meta.len();
    if file_bytes < MNOV_STREAM_HEADER_SIZE.min(MNOV_HEADER_SIZE) as u64 {
        return Err(ProjectError::CorruptedFormat(format!(
            "mnov file too short: {file_bytes} bytes"
        )));
    }
    let mut magic = [0u8; 8];
    {
        use std::io::Read;
        let mut f = std::fs::File::open(&resolved).map_err(|e| ProjectError::Io(e.to_string()))?;
        f.read_exact(&mut magic)
            .map_err(|e| ProjectError::Io(e.to_string()))?;
    }

    if magic == MNOV_STREAM_MAGIC {
        let reader = MnovReader::open(&resolved)
            .map_err(|e| ProjectError::CorruptedFormat(format!("streaming mnov rejected: {e}")))?;
        Ok(MnovSecurityAudit {
            format_kind: "mnov-stream".to_string(),
            file_bytes,
            atom_count: reader.total_atoms(),
            tile_count: reader.tile_count(),
        })
    } else if magic == MNOV_MAGIC {
        if file_bytes > 512 * 1024 * 1024 {
            return Err(ProjectError::LimitExceeded(format!(
                "v1 mnov file size {file_bytes} exceeds 512 MiB cap"
            )));
        }
        let mol = read_mnov_v1(&resolved)
            .map_err(|e| ProjectError::CorruptedFormat(format!("v1 mnov rejected: {e}")))?;
        Ok(MnovSecurityAudit {
            format_kind: "mnov-v1".to_string(),
            file_bytes,
            atom_count: mol.atom_count() as u64,
            tile_count: 1,
        })
    } else {
        Err(ProjectError::CorruptedFormat(format!(
            "invalid .mnov magic header: {magic:02x?}"
        )))
    }
}

/// P7-05：异常回滚与陈旧临时文件清理（电源中断后自动清理残缺 `.mproj.tmp` 或从 `.mproj.bak` 恢复旧工程）
pub fn recover_and_cleanup_project_files(
    target: &Path,
) -> Result<ProjectRecoveryReport, ProjectError> {
    let tmp = temp_path_for(target);
    let bak = backup_path_for(target);
    let mut report = ProjectRecoveryReport::default();

    // 1. 清理写入中断残留的 `.mproj.tmp`
    if tmp.exists() {
        std::fs::remove_file(&tmp).map_err(|e| ProjectError::Io(e.to_string()))?;
        report.removed_stale_tmp = true;
    }

    // 2. 若目标工程在旋转替换窗口丢失但备份完整，则自动回滚恢复旧工程
    if !target.exists() && bak.exists() {
        let bak_raw = std::fs::read_to_string(&bak).map_err(|e| ProjectError::Io(e.to_string()))?;
        let _: serde_json::Value = serde_json::from_str(&bak_raw)
            .map_err(|e| ProjectError::CorruptedFormat(format!("backup invalid JSON: {e}")))?;
        std::fs::rename(&bak, target).map_err(|e| ProjectError::Io(e.to_string()))?;
        report.restored_from_backup = true;
    } else if target.exists() && bak.exists() {
        // 目标工程存在且有效时清理陈旧 `.mproj.bak`
        if let Ok(raw) = std::fs::read_to_string(target)
            && serde_json::from_str::<serde_json::Value>(&raw).is_ok()
        {
            std::fs::remove_file(&bak).map_err(|e| ProjectError::Io(e.to_string()))?;
            report.removed_stale_backup = true;
        }
    }

    Ok(report)
}

/// 临时文件写入 + fsync (`sync_all`) + 解析校验 + 备份保护原子替换（防止断电丢失旧工程）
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
    if json.len() as u64 > MAX_PROJECT_FILE_BYTES {
        return Err(ProjectError::LimitExceeded(format!(
            "serialized project size {} exceeds cap {MAX_PROJECT_FILE_BYTES}",
            json.len()
        )));
    }

    let tmp = temp_path_for(target);
    let bak = backup_path_for(target);
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| ProjectError::Io(e.to_string()))?;
        f.write_all(json.as_bytes())
            .map_err(|e| ProjectError::Io(e.to_string()))?;
        f.sync_all().map_err(|e| ProjectError::Io(e.to_string()))?;
    }
    // 反序列化校验临时文件完好后再替换目标
    let verify_raw = std::fs::read_to_string(&tmp).map_err(|e| ProjectError::Io(e.to_string()))?;
    let _: T = serde_json::from_str(&verify_raw).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        ProjectError::CorruptedFormat(e.to_string())
    })?;

    if target.exists() {
        if bak.exists() {
            let _ = std::fs::remove_file(&bak);
        }
        std::fs::rename(target, &bak).map_err(|e| ProjectError::Io(e.to_string()))?;
    }
    if let Err(err) = std::fs::rename(&tmp, target) {
        // 替换失败时立即将旧工程从备份回滚
        if !target.exists() && bak.exists() {
            let _ = std::fs::rename(&bak, target);
        }
        let _ = std::fs::remove_file(&tmp);
        return Err(ProjectError::Io(err.to_string()));
    }
    if bak.exists() {
        let _ = std::fs::remove_file(&bak);
    }
    Ok(())
}

fn read_project_file_bounded(path: &Path, max_bytes: u64) -> Result<String, ProjectError> {
    let meta = std::fs::metadata(path).map_err(|e| ProjectError::Io(e.to_string()))?;
    if meta.len() > max_bytes {
        return Err(ProjectError::LimitExceeded(format!(
            "project file '{}' is {} bytes, exceeding cap {} bytes",
            path.display(),
            meta.len(),
            max_bytes
        )));
    }
    std::fs::read_to_string(path).map_err(|e| ProjectError::Io(e.to_string()))
}

impl Project {
    /// 原子保存项目会话至 `.mproj`（临时写入 + fsync + 反序列化校验后替换）
    pub fn save(&self, path: &Path) -> Result<(), ProjectError> {
        write_json_temp_fsync_rename(path, self)
    }

    /// 加载 `.mproj` 并严格校验大小上限、路径安全、版本、源文件存在性与 SHA-256
    pub fn load(path: &Path) -> Result<Self, ProjectError> {
        let _ = recover_and_cleanup_project_files(path);
        let raw = read_project_file_bounded(path, MAX_PROJECT_FILE_BYTES)?;
        let proj: Project =
            serde_json::from_str(&raw).map_err(|e| ProjectError::CorruptedFormat(e.to_string()))?;

        if proj.version < MPROJ_MIN_SUPPORTED_VERSION || proj.version > MPROJ_FORMAT_VERSION {
            return Err(ProjectError::UnsupportedVersion(proj.version));
        }

        // 兼容既有合法外部绝对路径的同时严格拦截 `..` 穿越与 UNC/命令注入
        let compat_policy = ProjectSecurityPolicy::with_external_approval(None);
        let resolved_source = validate_project_path(path, &proj.source_path, &compat_policy)?;

        if !resolved_source.is_file() {
            let missing_path = proj.source_path.clone();
            return Err(ProjectError::SourceMissing {
                project: Box::new(proj),
                source_path: missing_path,
            });
        }

        let bytes = std::fs::read(&resolved_source).map_err(|e| ProjectError::Io(e.to_string()))?;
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

    /// 加载工程会话（使用兼容外部绝对路径但拦截路径穿越与注入的默认策略）
    pub fn load_with_recovery(path: &Path) -> Result<ProjectSessionLoad, ProjectError> {
        Self::load_with_policy(path, &ProjectSecurityPolicy::with_external_approval(None))
    }

    /// P7-05 完整安全加载接口：支持严格工程目录沙箱（未获用户显式许可则拒绝外部路径）与断电回滚清理
    pub fn load_with_policy(
        path: &Path,
        policy: &ProjectSecurityPolicy,
    ) -> Result<ProjectSessionLoad, ProjectError> {
        let _ = recover_and_cleanup_project_files(path);
        let raw = read_project_file_bounded(path, policy.max_project_bytes)?;
        let session: ProjectSession =
            serde_json::from_str(&raw).map_err(|e| ProjectError::CorruptedFormat(e.to_string()))?;

        if session.schema_version < MPROJ_MIN_SUPPORTED_VERSION
            || session.schema_version > MPROJ_FORMAT_VERSION
        {
            return Err(ProjectError::UnsupportedVersion(session.schema_version));
        }

        let resolved_source = validate_session_security(path, &session, policy)?;

        if !resolved_source.is_file() {
            let missing_path = session.source_path.clone();
            return Ok(ProjectSessionLoad::SourceMissing {
                session: Box::new(session),
                missing_path,
            });
        }

        let bytes = std::fs::read(&resolved_source).map_err(|e| ProjectError::Io(e.to_string()))?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::{ElementIndex, PositionAngstrom};
    use molnova_core::molecule::Molecule;
    use molnova_core::storage::writer::{MnovWriter, MnovWriterOptions, write_mnov_v1};

    fn unique_temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "molnova_p7_05_{tag}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_session(source_path: PathBuf, source_sha256: String) -> ProjectSession {
        ProjectSession {
            schema_version: MPROJ_FORMAT_VERSION,
            source_path,
            source_sha256,
            cache_ref: None,
            camera: SavedCamera {
                eye: [0.0, 0.0, 20.0],
                target: [0.0, 0.0, 0.0],
                up: [0.0, 1.0, 0.0],
                fov_y: 45.0,
            },
            selection: SavedSelectionState {
                selected_atoms: vec![0, 1],
                hidden_atoms: vec![],
                soft_deleted_atoms: vec![],
                named_sets: BTreeMap::from([("backbone".to_string(), vec![0, 1])]),
            },
            representations: SavedRepresentation {
                representation: "BallStick".to_string(),
                color_scheme: "CPK".to_string(),
                auto_lod: true,
                radius_scale: 1.0,
            },
            measurements: vec![SavedMeasurement {
                kind: "distance".to_string(),
                atom_ids: vec![0, 1],
                value: 1.54,
                unit: "Angstrom".to_string(),
                use_pbc: false,
            }],
        }
    }

    #[test]
    fn verify_p7_05_mnov_bounds_overflow_and_crc_validation() {
        let dir = unique_temp_dir("mnov");
        let policy = ProjectSecurityPolicy::with_external_approval(Some(dir.clone()));

        let mut mol = Molecule::new();
        mol.atoms
            .push(PositionAngstrom([0.0, 0.0, 0.0]), ElementIndex(6), 0, 0, 0)
            .unwrap();
        mol.atoms
            .push(PositionAngstrom([1.54, 0.0, 0.0]), ElementIndex(8), 0, 0, 0)
            .unwrap();

        // 1. 正例：合法 v1 与流式 `.mnov` 通过边界与 CRC 审计
        let v1_path = dir.join("valid_v1.mnov");
        write_mnov_v1(&mol, &v1_path).unwrap();
        let v1_audit = validate_mnov_cache_file(&v1_path, &policy).unwrap();
        assert_eq!(v1_audit.format_kind, "mnov-v1");
        assert_eq!(v1_audit.atom_count, 2);

        let stream_path = dir.join("valid_stream.mnov");
        let mut writer = MnovWriter::create(&stream_path, MnovWriterOptions::default()).unwrap();
        writer
            .write_batch(&[[0.0, 0.0, 0.0], [1.54, 0.0, 0.0]], &[6, 8])
            .unwrap();
        writer.finalize().unwrap();
        let stream_audit = validate_mnov_cache_file(&stream_path, &policy).unwrap();
        assert_eq!(stream_audit.format_kind, "mnov-stream");
        assert_eq!(stream_audit.atom_count, 2);

        // 2. 反例：篡改 `.mnov` 载荷位触发 CRC 校验拒绝
        let bad_crc_path = dir.join("bad_crc.mnov");
        let mut raw_v1 = std::fs::read(&v1_path).unwrap();
        let last = raw_v1.len() - 1;
        raw_v1[last] ^= 0xFF;
        std::fs::write(&bad_crc_path, &raw_v1).unwrap();
        assert!(matches!(
            validate_mnov_cache_file(&bad_crc_path, &policy),
            Err(ProjectError::CorruptedFormat(_))
        ));

        // 3. 反例：恶意构造流式 `.mnov` 超大 directory_offset / u64::MAX 溢出，无 panic/OOM
        let overflow_path = dir.join("overflow_stream.mnov");
        let mut bad_stream = std::fs::read(&stream_path).unwrap();
        bad_stream[16..24].copy_from_slice(&u64::MAX.to_le_bytes()); // total_atoms = u64::MAX
        bad_stream[24..28].copy_from_slice(&u32::MAX.to_le_bytes()); // tile_count = u32::MAX
        bad_stream[32..40].copy_from_slice(&(u64::MAX - 8).to_le_bytes()); // directory_offset overflow
        let new_hdr_crc = molnova_core::storage::writer::fast_crc32(&bad_stream[0..52]);
        bad_stream[52..56].copy_from_slice(&new_hdr_crc.to_le_bytes());
        std::fs::write(&overflow_path, &bad_stream).unwrap();
        assert!(matches!(
            validate_mnov_cache_file(&overflow_path, &policy),
            Err(ProjectError::CorruptedFormat(_))
        ));

        // 4. 边界：截断文件与伪造魔数必须安全拒绝
        let trunc_path = dir.join("trunc.mnov");
        std::fs::write(&trunc_path, b"MNOV").unwrap();
        assert!(matches!(
            validate_mnov_cache_file(&trunc_path, &policy),
            Err(ProjectError::CorruptedFormat(_))
        ));

        let bad_magic = dir.join("bad_magic.mnov");
        std::fs::write(&bad_magic, vec![0x42u8; 128]).unwrap();
        assert!(matches!(
            validate_mnov_cache_file(&bad_magic, &policy),
            Err(ProjectError::CorruptedFormat(_))
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn verify_p7_05_project_path_traversal_external_approval_and_injection_guards() {
        let root = unique_temp_dir("proj_root");
        let external_dir = unique_temp_dir("external");
        let in_project_pdb = root.join("in_project.pdb");
        let external_pdb = external_dir.join("outside.pdb");
        std::fs::write(
            &in_project_pdb,
            "ATOM      1  C   MOL A   1       0.000   0.000   0.000\nEND\n",
        )
        .unwrap();
        std::fs::write(
            &external_pdb,
            "ATOM      1  O   MOL A   1       1.000   0.000   0.000\nEND\n",
        )
        .unwrap();

        let in_sha = sha256_bytes(&std::fs::read(&in_project_pdb).unwrap());
        let ext_sha = sha256_bytes(&std::fs::read(&external_pdb).unwrap());

        // 1. 正例：工程目录内相对路径在严格策略下直接加载成功
        let mproj_in = root.join("local.mproj");
        let sess_in = sample_session(PathBuf::from("in_project.pdb"), in_sha.clone());
        sess_in.save_atomic(&mproj_in).unwrap();
        let loaded =
            ProjectSession::load_with_policy(&mproj_in, &ProjectSecurityPolicy::strict()).unwrap();
        assert!(matches!(loaded, ProjectSessionLoad::Ready(_)));

        // 2. 反例：工程目录外绝对路径未获用户显式许可时被严格策略拒绝；显式许可后通过
        let mproj_ext = root.join("external.mproj");
        let sess_ext = sample_session(external_pdb.clone(), ext_sha);
        sess_ext.save_atomic(&mproj_ext).unwrap();
        assert!(matches!(
            ProjectSession::load_with_policy(&mproj_ext, &ProjectSecurityPolicy::strict()),
            Err(ProjectError::ExternalPathRequiresApproval { .. })
        ));
        let approved = ProjectSession::load_with_policy(
            &mproj_ext,
            &ProjectSecurityPolicy::with_external_approval(Some(root.clone())),
        )
        .unwrap();
        assert!(matches!(approved, ProjectSessionLoad::Ready(_)));

        // 3. 反例：相对路径穿越 `../` 与 UNC 网络路径一律拒绝（即便开启外部许可也绝不放行）
        let mproj_trav = root.join("traversal.mproj");
        let sess_trav = sample_session(
            PathBuf::from("../../Windows/System32/drivers/etc/hosts"),
            in_sha.clone(),
        );
        sess_trav.save_atomic(&mproj_trav).unwrap();
        assert!(matches!(
            ProjectSession::load_with_policy(
                &mproj_trav,
                &ProjectSecurityPolicy::with_external_approval(Some(root.clone()))
            ),
            Err(ProjectError::PathTraversal { .. })
        ));

        let mproj_unc = root.join("unc.mproj");
        let sess_unc = sample_session(
            PathBuf::from(r"\\attacker-host\share\leak.pdb"),
            in_sha.clone(),
        );
        sess_unc.save_atomic(&mproj_unc).unwrap();
        assert!(matches!(
            ProjectSession::load_with_policy(&mproj_unc, &ProjectSecurityPolicy::strict()),
            Err(ProjectError::PathTraversal { .. })
        ));

        // 4. 反例：命名选择集中植入命令或隐藏用户凭据路径，必须拒绝
        let mproj_cmd = root.join("cmd_inject.mproj");
        let mut sess_cmd = sample_session(PathBuf::from("in_project.pdb"), in_sha.clone());
        sess_cmd
            .selection
            .named_sets
            .insert("$(powershell -c whoami)".to_string(), vec![0]);
        sess_cmd.save_atomic(&mproj_cmd).unwrap();
        assert!(matches!(
            ProjectSession::load_with_policy(&mproj_cmd, &ProjectSecurityPolicy::strict()),
            Err(ProjectError::UnsafeContent { .. })
        ));

        let mproj_cred = root.join("cred_leak.mproj");
        let mut sess_cred = sample_session(PathBuf::from("in_project.pdb"), in_sha);
        sess_cred.cache_ref = Some("~/.ssh/id_rsa".to_string());
        sess_cred.save_atomic(&mproj_cred).unwrap();
        assert!(matches!(
            ProjectSession::load_with_policy(&mproj_cred, &ProjectSecurityPolicy::strict()),
            Err(ProjectError::UnsafeContent { .. })
        ));

        // 5. 边界：超出 max_project_bytes 的超大工程文件必须拒绝
        let mut tiny_policy = ProjectSecurityPolicy::strict();
        tiny_policy.max_project_bytes = 32;
        assert!(matches!(
            ProjectSession::load_with_policy(&mproj_in, &tiny_policy),
            Err(ProjectError::LimitExceeded(_))
        ));

        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&external_dir);
    }

    #[test]
    fn verify_p7_05_power_loss_rollback_and_temp_file_cleanup() {
        let dir = unique_temp_dir("power_loss");
        let pdb = dir.join("sample.pdb");
        std::fs::write(
            &pdb,
            "ATOM      1  C   MOL A   1       0.000   0.000   0.000\nEND\n",
        )
        .unwrap();
        let sha = sha256_bytes(&std::fs::read(&pdb).unwrap());

        let mproj = dir.join("work.mproj");
        let v1 = sample_session(PathBuf::from("sample.pdb"), sha);
        v1.save_atomic(&mproj).unwrap();

        // 场景 A：模拟保存新版本中途断电，残留半截损坏 `.mproj.tmp`
        let tmp = temp_path_for(&mproj);
        std::fs::write(&tmp, "{\"schema_version\": 1, \"camera\": {\"eye\": [0.0").unwrap();
        assert!(tmp.exists());

        let report_a = recover_and_cleanup_project_files(&mproj).unwrap();
        assert!(report_a.removed_stale_tmp);
        assert!(!report_a.restored_from_backup);
        assert!(!tmp.exists(), "stale .mproj.tmp must be cleaned up");

        // 旧工程文件仍 100% 完整可加载
        let loaded_a =
            ProjectSession::load_with_policy(&mproj, &ProjectSecurityPolicy::strict()).unwrap();
        match loaded_a {
            ProjectSessionLoad::Ready(s) => assert_eq!(*s, v1),
            other => panic!("expected Ready after mid-write power loss, got {other:?}"),
        }

        // 场景 B：模拟替换窗口断电（旧工程已被移至 `.mproj.bak`，新 `.mproj` 尚未就位，且 `.mproj.tmp` 损坏）
        let bak = backup_path_for(&mproj);
        std::fs::rename(&mproj, &bak).unwrap();
        std::fs::write(&tmp, "CORRUPTED_PARTIAL_WRITE").unwrap();
        assert!(!mproj.exists() && bak.exists());

        let report_b = recover_and_cleanup_project_files(&mproj).unwrap();
        assert!(report_b.removed_stale_tmp);
        assert!(report_b.restored_from_backup);
        assert!(mproj.exists() && !bak.exists() && !tmp.exists());

        let loaded_b =
            ProjectSession::load_with_policy(&mproj, &ProjectSecurityPolicy::strict()).unwrap();
        match loaded_b {
            ProjectSessionLoad::Ready(s) => assert_eq!(*s, v1),
            other => panic!("expected Ready after backup rollback, got {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
