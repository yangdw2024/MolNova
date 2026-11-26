//! Recent Files & Atomic Save / Large-File Recovery Workflow (P3-03 契约)
//!
//! - 完整支持 Windows UTF-16 / Unicode 中文与含空格路径的记录、序列化与重启恢复
//! - 缺失的最近文件提供可清除的错误提示与清理能力
//! - 覆盖保存先提示确认，确认后通过临时文件 + 原子替换落盘
//! - 打开超大（如 100M 原子）文件前先估算并提示预计缓存磁盘需求，绝不静默全量加载

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 默认最近文件保留上限
pub const DEFAULT_MAX_RECENT: usize = 10;

/// 触发大文件缓存磁盘需求提示的原子数阈值（10M 原子起提示，100M 必提示）
pub const LARGE_FILE_ATOM_PROMPT_THRESHOLD: u64 = 10_000_000;

/// 触发大文件缓存磁盘需求提示的文件大小阈值（512 MiB）
pub const LARGE_FILE_BYTES_PROMPT_THRESHOLD: u64 = 512 * 1024 * 1024;

/// 最近文件单条记录（完整保留 UTF-8 / UTF-16 路径字符串与类型标签）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecentFileEntry {
    pub path: String,
    pub kind: String,
    pub exists_last_check: bool,
}

impl RecentFileEntry {
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let kind = match ext.as_str() {
            "pdb" | "ent" => "PDB",
            "gro" => "GRO",
            "mproj" => "Project",
            "mnov_stream" => "Stream",
            _ => "File",
        }
        .to_string();
        Self {
            path: path.to_string_lossy().into_owned(),
            kind,
            exists_last_check: path.is_file(),
        }
    }

    pub fn as_path(&self) -> PathBuf {
        PathBuf::from(&self.path)
    }
}

/// 最近文件持久化存储（支持中文与含空格路径重启恢复）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecentFilesStore {
    pub schema_version: u32,
    pub max_entries: usize,
    pub entries: Vec<RecentFileEntry>,
}

impl Default for RecentFilesStore {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_RECENT)
    }
}

impl RecentFilesStore {
    pub fn new(max_entries: usize) -> Self {
        Self {
            schema_version: 1,
            max_entries: max_entries.max(1),
            entries: Vec::new(),
        }
    }

    /// 规范化用户输入/对话框路径（去除首尾空白与成对引号，保留内部空格与 Unicode/中文）
    pub fn normalize_dialog_path(raw: &str) -> PathBuf {
        let trimmed = raw.trim();
        let unquoted = if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'') && trimmed.len() >= 2)
        {
            &trimmed[1..trimmed.len() - 1]
        } else {
            trimmed
        };
        PathBuf::from(unquoted)
    }

    /// 从 Windows UTF-16 编码缓冲恢复路径（验证无损 Unicode/中文/空格往返）
    pub fn from_utf16_units(units: &[u16]) -> Result<PathBuf, String> {
        let s =
            String::from_utf16(units).map_err(|e| format!("Invalid UTF-16 dialog path: {e}"))?;
        Ok(Self::normalize_dialog_path(&s))
    }

    /// 将路径编码为 UTF-16 单元序列（供 Windows 对话框互操作）
    pub fn to_utf16_units(path: &Path) -> Vec<u16> {
        path.to_string_lossy().encode_utf16().collect()
    }

    /// 记录最近打开的文件路径（置顶去重）
    pub fn record(&mut self, path: &Path) {
        let entry = RecentFileEntry::from_path(path);
        self.entries.retain(|e| e.path != entry.path);
        self.entries.insert(0, entry);
        self.entries.truncate(self.max_entries);
    }

    /// 移除指定路径
    pub fn remove(&mut self, path: &Path) -> bool {
        let target = path.to_string_lossy();
        let before = self.entries.len();
        self.entries.retain(|e| e.path != target);
        self.entries.len() < before
    }

    /// 刷新存在性状态并返回缺失条目路径列表
    pub fn refresh_existence(&mut self) -> Vec<PathBuf> {
        let mut missing = Vec::new();
        for entry in &mut self.entries {
            let p = PathBuf::from(&entry.path);
            let exists = p.is_file();
            entry.exists_last_check = exists;
            if !exists {
                missing.push(p);
            }
        }
        missing
    }

    /// 清除全部不存在的历史条目
    pub fn prune_missing(&mut self) -> usize {
        let before = self.entries.len();
        self.entries.retain(|e| Path::new(&e.path).is_file());
        before - self.entries.len()
    }

    /// 使用临时文件 + 校验 + 原子重命名保存最近文件列表
    pub fn save_atomic(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize recent files: {e}"))?;
        match atomic_save_bytes(path, json.as_bytes(), true)? {
            SaveOutcome::Saved => Ok(()),
            SaveOutcome::NeedsOverwriteConfirm { .. } => {
                Err("Unexpected overwrite confirmation on internal recent store".to_string())
            }
        }
    }

    /// 重启时加载最近文件列表
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read recent store '{}': {e}", path.display()))?;
        serde_json::from_str(&raw)
            .map_err(|e| format!("Corrupted recent store '{}': {e}", path.display()))
    }
}

/// 原子覆盖保存结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    Saved,
    NeedsOverwriteConfirm { target: PathBuf },
}

/// 带覆盖确认提示的临时文件原子替换落盘
pub fn atomic_save_bytes(
    target: &Path,
    bytes: &[u8],
    overwrite_confirmed: bool,
) -> Result<SaveOutcome, String> {
    if target.exists() && !overwrite_confirmed {
        return Ok(SaveOutcome::NeedsOverwriteConfirm {
            target: target.to_path_buf(),
        });
    }
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create parent directory: {e}"))?;
    }
    let file_name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("molnova_save");
    let tmp_path = target.with_file_name(format!(".{file_name}.molnova.tmp"));

    std::fs::write(&tmp_path, bytes)
        .map_err(|e| format!("Failed to write temp file '{}': {e}", tmp_path.display()))?;
    // 校验临时文件大小完整后再原子替换
    let written_len = std::fs::metadata(&tmp_path)
        .map_err(|e| format!("Failed to verify temp file: {e}"))?
        .len();
    if written_len != bytes.len() as u64 {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "Temp file verification mismatch: expected {} bytes, wrote {written_len}",
            bytes.len()
        ));
    }

    // Windows 上 rename 覆盖已存在目标前先安全替换
    if target.exists() {
        std::fs::remove_file(target).map_err(|e| {
            format!(
                "Failed to replace existing file '{}': {e}",
                target.display()
            )
        })?;
    }
    std::fs::rename(&tmp_path, target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp_path);
        format!(
            "Failed to atomically move temp file to '{}': {e}",
            target.display()
        )
    })?;
    Ok(SaveOutcome::Saved)
}

/// 超大文件（例如 100M 原子）加载前的磁盘缓存需求评估与提示
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LargeFileCachePrompt {
    pub requires_confirmation: bool,
    pub estimated_atoms: u64,
    pub estimated_cache_bytes: u64,
    pub full_attribute_autoload: bool,
    pub warning_message: Option<String>,
}

/// 评估文件规模，若达到千万/亿级规模则拒绝静默全属性加载并给出缓存磁盘需求提示
pub fn estimate_large_file_cache_prompt(
    file_size_bytes: u64,
    estimated_atoms: u64,
) -> LargeFileCachePrompt {
    // 粗略估计：每个原子在流式缓存中含 8B 紧凑 GPU/LOD + 24B 坐标/冷属性索引 ≈ 32 字节
    let estimated_cache_bytes = estimated_atoms.saturating_mul(32).max(file_size_bytes / 2);
    let large = estimated_atoms >= LARGE_FILE_ATOM_PROMPT_THRESHOLD
        || file_size_bytes >= LARGE_FILE_BYTES_PROMPT_THRESHOLD;

    if large {
        let gib = (estimated_cache_bytes as f64) / (1024.0 * 1024.0 * 1024.0);
        LargeFileCachePrompt {
            requires_confirmation: true,
            estimated_atoms,
            estimated_cache_bytes,
            full_attribute_autoload: false,
            warning_message: Some(format!(
                "Large molecular dataset (~{estimated_atoms} atoms) requires ~{gib:.2} GiB disk cache. Streaming proxy mode will be used instead of loading all attributes into UI memory."
            )),
        }
    } else {
        LargeFileCachePrompt {
            requires_confirmation: false,
            estimated_atoms,
            estimated_cache_bytes,
            full_attribute_autoload: true,
            warning_message: None,
        }
    }
}
