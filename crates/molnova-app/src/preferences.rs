//! Preferences — 用户偏好与最近文件持久化（F4-03 / P3-05 / P3-12 契约）
//!
//! - `Preferences::save` / `Preferences::load`
//! - 原子写临时文件校验后替换，记住最近文件、窗口布局、主题、语言、表示法、配色方案与自动 LOD 策略
//! - 全部新增字段提供向后兼容 `#[serde(default)]`，旧版偏好 JSON 无缝加载

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

fn default_representation() -> String {
    "BallStick".to_string()
}

fn default_color_scheme() -> String {
    "Cpk".to_string()
}

fn default_auto_lod() -> bool {
    true
}

fn default_radius_scale_milli() -> u32 {
    1000
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Preferences {
    pub recent_files: Vec<PathBuf>,
    pub window_width: u32,
    pub window_height: u32,
    pub theme: String,
    pub language: String,
    #[serde(default = "default_representation")]
    pub representation: String,
    #[serde(default = "default_color_scheme")]
    pub color_scheme: String,
    #[serde(default = "default_auto_lod")]
    pub auto_lod: bool,
    /// 半径缩放系数（以千分比整数存储以保持 Eq 精确序列化，1000 = 1.000x Å）
    #[serde(default = "default_radius_scale_milli")]
    pub radius_scale_milli: u32,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            recent_files: Vec::new(),
            window_width: 1280,
            window_height: 720,
            theme: "Dark".to_string(),
            language: "zh-CN".to_string(),
            representation: default_representation(),
            color_scheme: default_color_scheme(),
            auto_lod: default_auto_lod(),
            radius_scale_milli: default_radius_scale_milli(),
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

    pub fn radius_scale(&self) -> f32 {
        (self.radius_scale_milli as f32 / 1000.0).clamp(0.1, 3.0)
    }

    pub fn set_radius_scale(&mut self, scale: f32) {
        let clamped = scale.clamp(0.1, 3.0);
        self.radius_scale_milli = (clamped * 1000.0).round() as u32;
    }

    /// 获取操作系统用户配置目录（绝不写入可执行文件安装目录）
    pub fn user_config_dir() -> PathBuf {
        if let Ok(appdata) = std::env::var("APPDATA")
            && !appdata.trim().is_empty()
        {
            return PathBuf::from(appdata).join("MolNova");
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA")
            && !local.trim().is_empty()
        {
            return PathBuf::from(local).join("MolNova");
        }
        if let Ok(home) = std::env::var("HOME")
            && !home.trim().is_empty()
        {
            return PathBuf::from(home).join(".config").join("molnova");
        }
        std::env::temp_dir().join("MolNovaConfig")
    }

    /// 校验目标保存路径不位于可执行文件目录内（防止权限错误与污染安装目录）
    pub fn is_outside_exe_dir(target: &Path, exe_dir: &Path) -> bool {
        !target.starts_with(exe_dir)
    }

    /// 原子保存偏好设置到指定路径（先写临时文件 + fsync 再原子替换）
    pub fn save(&self, path: &Path) -> Result<(), String> {
        use std::io::Write;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create preferences dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize preferences: {e}"))?;
        let tmp = path.with_extension("json.tmp");
        {
            let mut f = std::fs::File::create(&tmp)
                .map_err(|e| format!("Failed to create temp preferences: {e}"))?;
            f.write_all(json.as_bytes())
                .map_err(|e| format!("Failed to write temp preferences: {e}"))?;
            f.sync_all()
                .map_err(|e| format!("Failed to fsync temp preferences: {e}"))?;
        }
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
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
