//! Preferences — 用户偏好与最近文件持久化（F4-03 / P3-05 / P3-12 契约 + v4.3 布局/外观全量记忆）
//!
//! - `Preferences::save` / `Preferences::load`
//! - 原子写临时文件校验后替换，记住最近文件、窗口布局、主题、强调色、字体/字号、侧边栏宽度与导出偏好
//! - 全部新增字段提供向后兼容 `#[serde(default)]`，旧版偏好 JSON 无缝加载

use crate::i18n::UiFontPreset;
use crate::state::AppState;
use crate::theme::{BackdropPreset, UiAccentChoice, UiThemePreset};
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

fn default_font_scale() -> f32 {
    1.0
}

fn default_corner_radius() -> u8 {
    6
}

fn default_backdrop_name() -> String {
    "Obsidian".to_string()
}

fn default_sidebar_width() -> f32 {
    280.0
}

fn default_inspector_width() -> f32 {
    270.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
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
    /// 半径缩放系数（以千分比整数存储，1000 = 1.000x Å）
    #[serde(default = "default_radius_scale_milli")]
    pub radius_scale_milli: u32,
    // --- v4.3 Appearance & Layout Persistence ---
    #[serde(default)]
    pub ui_theme: UiThemePreset,
    #[serde(default)]
    pub ui_accent: UiAccentChoice,
    #[serde(default)]
    pub ui_font_preset: UiFontPreset,
    #[serde(default = "default_font_scale")]
    pub ui_font_scale: f32,
    #[serde(default = "default_corner_radius")]
    pub ui_corner_radius: u8,
    #[serde(default = "default_backdrop_name")]
    pub backdrop_name: String,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
    #[serde(default = "default_inspector_width")]
    pub inspector_width: f32,
    #[serde(default)]
    pub export_transparent_bg: bool,
    #[serde(default)]
    pub show_3d_labels: bool,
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
            ui_theme: UiThemePreset::default(),
            ui_accent: UiAccentChoice::default(),
            ui_font_preset: UiFontPreset::default(),
            ui_font_scale: default_font_scale(),
            ui_corner_radius: default_corner_radius(),
            backdrop_name: default_backdrop_name(),
            sidebar_width: default_sidebar_width(),
            inspector_width: default_inspector_width(),
            export_transparent_bg: false,
            show_3d_labels: false,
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

    /// Capture current runtime appearance/layout settings from `AppState`.
    pub fn capture_from_app(&mut self, app: &AppState) {
        self.ui_theme = app.ui_theme;
        self.ui_accent = app.ui_accent;
        self.ui_font_preset = app.ui_font_preset;
        self.ui_font_scale = app.ui_font_scale.clamp(0.75, 1.8);
        self.ui_corner_radius = app.ui_corner_radius.min(16);
        self.theme = if app.dark_mode { "Dark" } else { "Light" }.to_string();
        self.backdrop_name = match app.backdrop {
            BackdropPreset::Obsidian => "Obsidian",
            BackdropPreset::Midnight => "Midnight",
            BackdropPreset::Graphite => "Graphite",
            BackdropPreset::PaperWhite => "PaperWhite",
        }
        .to_string();
        self.export_transparent_bg = app.export_transparent_bg;
        self.show_3d_labels = app.show_3d_labels;
        self.window_width = app.window_size.0.max(640);
        self.window_height = app.window_size.1.max(480);
        self.recent_files = app.recent_files.iter().take(10).cloned().collect();
    }

    /// Apply stored appearance/layout preferences into `AppState`.
    pub fn apply_to_app(&self, app: &mut AppState) {
        app.ui_theme = self.ui_theme;
        app.ui_accent = self.ui_accent;
        app.ui_font_preset = self.ui_font_preset;
        app.ui_font_scale = self.ui_font_scale.clamp(0.75, 1.8);
        app.ui_corner_radius = self.ui_corner_radius.min(16);
        app.dark_mode = !self.theme.eq_ignore_ascii_case("light");
        app.backdrop = match self.backdrop_name.as_str() {
            "Midnight" => BackdropPreset::Midnight,
            "Graphite" => BackdropPreset::Graphite,
            "PaperWhite" => BackdropPreset::PaperWhite,
            _ => BackdropPreset::Obsidian,
        };
        app.export_transparent_bg = self.export_transparent_bg;
        app.show_3d_labels = self.show_3d_labels;
    }

    /// Default `preferences.json` path inside the OS user-config directory.
    pub fn default_path() -> PathBuf {
        Self::user_config_dir().join("preferences.json")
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
        let raw = molnova_io::guard::read_text_file_bounded(path, 1024 * 1024)
            .map_err(|e| format!("Failed to read preferences '{}': {e}", path.display()))?;
        serde_json::from_str(&raw)
            .map_err(|e| format!("Corrupted preferences '{}': {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferences_roundtrip_and_backward_compat() {
        let dir = std::env::temp_dir().join(format!("molnova_prefs_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("preferences.json");

        // Legacy v4.2 JSON without new fields must still parse cleanly.
        let legacy = r#"{"recent_files":[],"window_width":1280,"window_height":720,"theme":"Dark","language":"zh-CN"}"#;
        std::fs::write(&p, legacy).expect("write legacy");
        let parsed = Preferences::load(&p).expect("load legacy");
        assert!((parsed.ui_font_scale - 1.0).abs() < 1e-6);

        let mut prefs = parsed;
        prefs.ui_font_scale = 1.25;
        prefs.export_transparent_bg = true;
        prefs.backdrop_name = "PaperWhite".to_string();
        prefs.save(&p).expect("save prefs");
        let loaded = Preferences::load(&p).expect("reload prefs");
        assert!((loaded.ui_font_scale - 1.25).abs() < 1e-6);
        assert!(loaded.export_transparent_bg);
        assert_eq!(loaded.backdrop_name, "PaperWhite");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
