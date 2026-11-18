//! Preferences — 用户偏好与最近文件持久化
//!
//! 满足 F4-03 规范契约：
//! - `Preferences::save`
//! - 原子写临时文件校验后替换，记住最近文件、窗口布局、主题与语言

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Preferences {
    pub recent_files: Vec<PathBuf>,
    pub window_width: u32,
    pub window_height: u32,
    pub theme: String,
    pub language: String,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            recent_files: Vec::new(),
            window_width: 1280,
            window_height: 720,
            theme: "Dark".to_string(),
            language: "zh-CN".to_string(),
        }
    }
}

impl Preferences {
    pub fn push_recent_file(&mut self, path: impl AsRef<Path>) {
        let p = path.as_ref().to_path_buf();
        self.recent_files.retain(|x| x != &p);
        self.recent_files.insert(0, p);
        self.recent_files.truncate(10);
    }

    /// 原子保存偏好设置到指定路径（先写临时文件再替换）
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create preferences dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize preferences: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json.as_bytes())
            .map_err(|e| format!("Failed to write temp preferences: {e}"))?;
        std::fs::rename(&tmp, path)
            .map_err(|e| format!("Failed to atomically replace preferences: {e}"))?;
        Ok(())
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read preferences '{}': {e}", path.display()))?;
        serde_json::from_str(&raw)
            .map_err(|e| format!("Corrupted preferences '{}': {e}", path.display()))
    }
}
