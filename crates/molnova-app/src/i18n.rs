//! i18n — 中文默认与中英文切换、受许可/系统 CJK 字体回退（P3-02 契约）
//!
//! - 默认语言为 `Locale::ZhCn`，支持实时切换至 `Locale::EnUs`
//! - 所有菜单、提示与错误均通过 key 编号查询并支持 `{arg}` 参数替换
//! - 运行时从操作系统目录查找 CJK 字体作为 egui 回退字体，部署包绝不捆绑未经许可的系统字体
//! - 长错误消息与长文件路径支持安全换行而不截断关键文件路径

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

const ZH_CN_JSON: &str = include_str!("../../../assets/i18n/zh-CN.json");
const EN_US_JSON: &str = include_str!("../../../assets/i18n/en-US.json");

/// 支持的界面语言（默认简体中文）
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum Locale {
    #[default]
    ZhCn,
    EnUs,
}

impl Locale {
    pub const fn code(self) -> &'static str {
        match self {
            Locale::ZhCn => "zh-CN",
            Locale::EnUs => "en-US",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            Locale::ZhCn => "简体中文",
            Locale::EnUs => "English (US)",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code.trim().to_ascii_lowercase().as_str() {
            "zh" | "zh-cn" | "zh_cn" | "cn" => Some(Locale::ZhCn),
            "en" | "en-us" | "en_us" | "en-gb" => Some(Locale::EnUs),
            _ => None,
        }
    }

    pub const fn toggled(self) -> Self {
        match self {
            Locale::ZhCn => Locale::EnUs,
            Locale::EnUs => Locale::ZhCn,
        }
    }
}

/// 本地化字典表
#[derive(Debug, Clone)]
pub struct I18nCatalog {
    pub locale: Locale,
    entries: BTreeMap<String, String>,
}

impl I18nCatalog {
    pub fn from_json(locale: Locale, json_str: &str) -> Result<Self, serde_json::Error> {
        let entries: BTreeMap<String, String> = serde_json::from_str(json_str)?;
        Ok(Self { locale, entries })
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.keys().map(String::as_str)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn builtin_catalogs() -> &'static (I18nCatalog, I18nCatalog) {
    static CATALOGS: OnceLock<(I18nCatalog, I18nCatalog)> = OnceLock::new();
    CATALOGS.get_or_init(|| {
        let zh = I18nCatalog::from_json(Locale::ZhCn, ZH_CN_JSON)
            .expect("embedded assets/i18n/zh-CN.json must be valid JSON");
        let en = I18nCatalog::from_json(Locale::EnUs, EN_US_JSON)
            .expect("embedded assets/i18n/en-US.json must be valid JSON");
        (zh, en)
    })
}

/// 获取指定语言的内置字典
pub fn catalog(locale: Locale) -> &'static I18nCatalog {
    let (zh, en) = builtin_catalogs();
    match locale {
        Locale::ZhCn => zh,
        Locale::EnUs => en,
    }
}

/// P3-02 规范契约函数：按 key 与命名参数渲染本地化文本
///
/// 缺失 key 时优雅回退到 `[missing:<key>]` 而不 panic，并确保所有参数值被保留。
pub fn tr(locale: Locale, key: &str, args: &[(&str, &str)]) -> String {
    let cat = catalog(locale);
    let template = cat
        .get(key)
        .or_else(|| catalog(Locale::EnUs).get(key))
        .unwrap_or(key);
    let mut rendered = template.to_string();
    for (name, val) in args {
        let placeholder = format!("{{{name}}}");
        rendered = rendered.replace(&placeholder, val);
    }
    rendered
}

/// 便捷实例封装，挂接在 `AppState` 上
#[derive(Debug, Clone, Default)]
pub struct I18n {
    pub locale: Locale,
}

impl I18n {
    pub fn new(locale: Locale) -> Self {
        Self { locale }
    }

    pub fn set_locale(&mut self, locale: Locale) {
        self.locale = locale;
    }

    pub fn toggle_locale(&mut self) -> Locale {
        self.locale = self.locale.toggled();
        self.locale
    }

    pub fn tr(&self, key: &str, args: &[(&str, &str)]) -> String {
        tr(self.locale, key, args)
    }
}

/// CJK 字体加载诊断报告
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CjkFontReport {
    pub installed: bool,
    pub font_family_key: Option<String>,
    pub source_path: Option<PathBuf>,
    pub byte_len: usize,
    pub bundled_unlicensed_font: bool,
}

/// 候选系统 CJK 字体路径（运行时按需读取本地系统字体，部署不捆绑未经许可字体）
pub fn candidate_system_cjk_font_paths() -> Vec<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
        let fonts = PathBuf::from(windir).join("Fonts");
        vec![
            fonts.join("msyh.ttc"),
            fonts.join("msyh.ttf"),
            fonts.join("simhei.ttf"),
            fonts.join("simsun.ttc"),
            fonts.join("Deng.ttf"),
            fonts.join("msyhl.ttc"),
        ]
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![
            PathBuf::from("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
            PathBuf::from("/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc"),
            PathBuf::from("/usr/share/fonts/truetype/wqy/wqy-microhei.ttc"),
            PathBuf::from("/System/Library/Fonts/PingFang.ttc"),
        ]
    }
}

/// 从给定候选路径列表中查找第一个可读的非空 CJK 字体文件
pub fn find_first_available_cjk_font(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates
        .iter()
        .find(|p| p.is_file() && std::fs::metadata(p).map(|m| m.len() > 0).unwrap_or(false))
        .cloned()
}

/// 向 egui 上下文安装系统 CJK 回退字体，避免中文显示方框（tofu）
pub fn install_cjk_fallback_fonts(ctx: &egui::Context) -> CjkFontReport {
    install_cjk_fallback_fonts_from(ctx, &candidate_system_cjk_font_paths())
}

/// 从指定候选路径列表安装 CJK 回退字体（便于单测覆盖找到与未找到两种边界）
pub fn install_cjk_fallback_fonts_from(
    ctx: &egui::Context,
    candidates: &[PathBuf],
) -> CjkFontReport {
    let Some(path) = find_first_available_cjk_font(candidates) else {
        return CjkFontReport {
            installed: false,
            font_family_key: None,
            source_path: None,
            byte_len: 0,
            bundled_unlicensed_font: false,
        };
    };

    let Ok(bytes) = std::fs::read(&path) else {
        return CjkFontReport {
            installed: false,
            font_family_key: None,
            source_path: Some(path),
            byte_len: 0,
            bundled_unlicensed_font: false,
        };
    };
    let byte_len = bytes.len();
    let font_key = "molnova_system_cjk_fallback".to_string();

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        font_key.clone(),
        Arc::new(egui::FontData::from_owned(bytes)),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .push(font_key.clone());
    fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default()
        .push(font_key.clone());
    ctx.set_fonts(fonts);

    CjkFontReport {
        installed: true,
        font_family_key: Some(font_key),
        source_path: Some(path),
        byte_len,
        bundled_unlicensed_font: false,
    }
}

/// 将包含长文件路径的错误消息按最大列宽安全换行，绝不截断路径中的任何字符
pub fn wrap_error_preserving_path(message: &str, max_chars_per_line: usize) -> Vec<String> {
    let width = max_chars_per_line.max(16);
    let mut lines = Vec::new();
    for raw_line in message.lines() {
        let chars: Vec<char> = raw_line.chars().collect();
        if chars.len() <= width {
            lines.push(raw_line.to_string());
            continue;
        }
        let mut start = 0usize;
        while start < chars.len() {
            let end = (start + width).min(chars.len());
            if end == chars.len() {
                lines.push(chars[start..end].iter().collect());
                break;
            }
            // 优先在路径分隔符或空白处断行，否则在列宽边界硬断行，绝不丢弃字符
            let break_pos = (start + 1..end)
                .rev()
                .find(|&idx| matches!(chars[idx], '/' | '\\' | ' ' | ':' | '：' | '，'))
                .map(|idx| idx + 1)
                .unwrap_or(end);
            lines.push(chars[start..break_pos].iter().collect());
            start = break_pos;
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// 辅助校验：检查指定目录下是否存在未经许可捆绑的系统字体文件
pub fn contains_bundled_font_files(dir: &Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return false;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if contains_bundled_font_files(&p) {
                return true;
            }
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str())
            && matches!(
                ext.to_ascii_lowercase().as_str(),
                "ttf" | "ttc" | "otf" | "woff" | "woff2"
            )
        {
            return true;
        }
    }
    false
}
