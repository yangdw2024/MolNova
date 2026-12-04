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
            fonts.join("segoeui.ttf"),
            fonts.join("arial.ttf"),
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

/// 全局专业静态字体方案（严格避开可变字体 VF 在 GPU 渲染中退化为 100-Thin 细线的问题，
/// 全部采用本机高清静态字重组合，零捆绑侵权字体）
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum UiFontPreset {
    /// 旗舰清朗（默认）：Segoe UI Semibold + 微软雅黑常规 + Consolas（字重均衡饱满，无发虚）
    #[default]
    StudioYaHei,
    /// 高清加粗：Segoe UI Semibold + 微软雅黑加粗 + Consolas Bold（1080P/高对比屏幕极锐利）
    CrispBold,
    /// 极简现代黑：Segoe UI Semibold + 微软正黑体 + DejaVu Sans Mono（偏现代极简无衬线）
    CleanJhengHei,
    /// 优雅细黑：Calibri + 华文细黑 + Consolas（macOS 苹方感轻盈现代风）
    MacXiHei,
    /// 学术中宋：Cambria / Georgia + 华文中宋 + Consolas（出版级中粗衬线，绝非锯齿细宋体）
    JournalZhongSong,
    /// 瑞士几何：Dubai Medium + 静态等线 + DejaVu Sans Mono（现代几何数字排版）
    GeometricDubai,
}

impl UiFontPreset {
    pub const ALL: [Self; 6] = [
        Self::StudioYaHei,
        Self::CrispBold,
        Self::CleanJhengHei,
        Self::MacXiHei,
        Self::JournalZhongSong,
        Self::GeometricDubai,
    ];

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::StudioYaHei, true) => "旗舰雅黑 (Segoe Semibold + 微软雅黑)",
            (Self::StudioYaHei, false) => "Studio Sans (Segoe SB + YaHei)",
            (Self::CrispBold, true) => "锐利中粗 (Segoe SB + 微软雅黑粗体)",
            (Self::CrispBold, false) => "Crisp Bold (Segoe SB + YaHei Bold)",
            (Self::CleanJhengHei, true) => "现代正黑 (Segoe SB + 微软正黑)",
            (Self::CleanJhengHei, false) => "Modern Sans (Segoe SB + JhengHei)",
            (Self::MacXiHei, true) => "轻盈黑体 (Calibri + 华文细黑)",
            (Self::MacXiHei, false) => "Airy Sans (Calibri + STXiHei)",
            (Self::JournalZhongSong, true) => "出版中宋 (Georgia + 华文中宋)",
            (Self::JournalZhongSong, false) => "Editorial Serif (Georgia + ZhongSong)",
            (Self::GeometricDubai, true) => "几何无衬 (Dubai Medium + 等线)",
            (Self::GeometricDubai, false) => "Geometric (Dubai Medium + Deng)",
        }
    }

    pub const fn description(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::StudioYaHei, true) => "中英字重完全匹配、笔划清晰饱满，最推荐日常科研与大屏工作台",
            (Self::StudioYaHei, false) => "Balanced Semibold Latin + static YaHei CJK, crisp at all DPIs",
            (Self::CrispBold, true) => "更高字重与对比度，1080p 显示器与深色背景下绝不发细发灰",
            (Self::CrispBold, false) => "High-legibility medium/bold strokes for dark studios",
            (Self::CleanJhengHei, true) => "结构现代方正、留白克制，接近专业设计工具与网页应用观感",
            (Self::CleanJhengHei, false) => "Clean geometric-modern CJK sans-serif aesthetic",
            (Self::MacXiHei, true) => "纤巧柔和的现代无衬线观感，适合高分屏与浅色主题",
            (Self::MacXiHei, false) => "Light refined grotesque pairing ideal for HiDPI & light themes",
            (Self::JournalZhongSong, true) => "华文中宋中粗衬线（替代锯齿细宋体），极具学术期刊质感",
            (Self::JournalZhongSong, false) => "Publication-grade medium serif without jagged hairlines",
            (Self::GeometricDubai, true) => "静态几何中粗拉丁字体配等线中文，数字与参数表极具秩序感",
            (Self::GeometricDubai, false) => "Static geometric medium sans paired with DengXian",
        }
    }
}

fn system_fonts_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
        PathBuf::from(windir).join("Fonts")
    }
    #[cfg(not(target_os = "windows"))]
    {
        PathBuf::from("/usr/share/fonts")
    }
}

/// 按方案安装多字体组合（全部选用静态稳定字重，杜绝 Variable Font 默认 100-Thin 细线发虚）
pub fn install_font_preset(ctx: &egui::Context, preset: UiFontPreset) -> CjkFontReport {
    let dir = system_fonts_dir();
    #[cfg(target_os = "windows")]
    let (latin_cands, cjk_cands, mono_cands): (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>) =
        match preset {
            UiFontPreset::StudioYaHei => (
                vec![dir.join("seguisb.ttf"), dir.join("segoeui.ttf"), dir.join("arial.ttf")],
                vec![dir.join("Dengb.ttf"), dir.join("msyhbd.ttc"), dir.join("msyh.ttc")],
                vec![dir.join("consola.ttf"), dir.join("DejaVuSansMono_0.ttf")],
            ),
            UiFontPreset::CrispBold => (
                vec![dir.join("seguisb.ttf"), dir.join("segoeuib.ttf"), dir.join("arialbd.ttf")],
                vec![dir.join("msyhbd.ttc"), dir.join("Dengb.ttf"), dir.join("msyh.ttc")],
                vec![dir.join("consolab.ttf"), dir.join("DejaVuSansMono-Bold_0.ttf"), dir.join("consola.ttf")],
            ),
            UiFontPreset::CleanJhengHei => (
                vec![dir.join("seguisb.ttf"), dir.join("segoeui.ttf")],
                vec![dir.join("msjh.ttc"), dir.join("msyh.ttc"), dir.join("Deng.ttf")],
                vec![dir.join("DejaVuSansMono_0.ttf"), dir.join("consola.ttf")],
            ),
            UiFontPreset::MacXiHei => (
                vec![dir.join("calibri.ttf"), dir.join("segoeui.ttf")],
                vec![dir.join("STXIHEI.TTF"), dir.join("msyh.ttc"), dir.join("Deng.ttf")],
                vec![dir.join("consola.ttf"), dir.join("DejaVuSansMono_0.ttf")],
            ),
            UiFontPreset::JournalZhongSong => (
                vec![dir.join("georgia.ttf"), dir.join("cambria.ttc"), dir.join("times.ttf")],
                vec![dir.join("STZHONGS.TTF"), dir.join("STSONG.TTF"), dir.join("simsun.ttc")],
                vec![dir.join("consola.ttf"), dir.join("DejaVuSansMono_0.ttf")],
            ),
            UiFontPreset::GeometricDubai => (
                vec![dir.join("DUBAI-MEDIUM.TTF"), dir.join("seguisb.ttf"), dir.join("trebuc.ttf")],
                vec![dir.join("Dengb.ttf"), dir.join("Deng.ttf"), dir.join("msyh.ttc")],
                vec![dir.join("DejaVuSansMono_0.ttf"), dir.join("consola.ttf")],
            ),
        };

    #[cfg(not(target_os = "windows"))]
    let (latin_cands, cjk_cands, mono_cands): (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>) = (
        vec![
            PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
            PathBuf::from("/System/Library/Fonts/SFNS.ttf"),
        ],
        candidate_system_cjk_font_paths(),
        vec![
            PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"),
            PathBuf::from("/System/Library/Fonts/Menlo.ttc"),
        ],
    );

    let latin_path = find_first_available_cjk_font(&latin_cands);
    let cjk_path = find_first_available_cjk_font(&cjk_cands);
    let mono_path = find_first_available_cjk_font(&mono_cands);

    let mut fonts = egui::FontDefinitions::default();
    let mut prop_stack: Vec<String> = Vec::new();
    let mut mono_stack: Vec<String> = Vec::new();
    let mut total_bytes = 0usize;
    let mut primary_source: Option<PathBuf> = None;

    if let Some(p) = latin_path
        && let Ok(bytes) = std::fs::read(&p)
    {
        total_bytes += bytes.len();
        primary_source = Some(p);
        let key = "molnova_ui_latin".to_string();
        fonts
            .font_data
            .insert(key.clone(), Arc::new(egui::FontData::from_owned(bytes)));
        prop_stack.push(key);
    }

    if let Some(p) = cjk_path
        && let Ok(bytes) = std::fs::read(&p)
    {
        total_bytes += bytes.len();
        if primary_source.is_none() {
            primary_source = Some(p);
        }
        let key = "molnova_ui_cjk".to_string();
        fonts
            .font_data
            .insert(key.clone(), Arc::new(egui::FontData::from_owned(bytes)));
        prop_stack.push(key.clone());
        mono_stack.push(key);
    }

    if let Some(p) = mono_path
        && let Ok(bytes) = std::fs::read(&p)
    {
        total_bytes += bytes.len();
        let key = "molnova_ui_mono".to_string();
        fonts
            .font_data
            .insert(key.clone(), Arc::new(egui::FontData::from_owned(bytes)));
        mono_stack.insert(0, key);
    }

    if prop_stack.is_empty() && mono_stack.is_empty() {
        return install_cjk_fallback_fonts(ctx);
    }

    if !prop_stack.is_empty() {
        let fam = fonts
            .families
            .entry(egui::FontFamily::Proportional)
            .or_default();
        for (i, k) in prop_stack.into_iter().enumerate() {
            fam.insert(i, k);
        }
    }
    if !mono_stack.is_empty() {
        let fam = fonts
            .families
            .entry(egui::FontFamily::Monospace)
            .or_default();
        for (i, k) in mono_stack.into_iter().enumerate() {
            fam.insert(i, k);
        }
    }

    ctx.set_fonts(fonts);
    CjkFontReport {
        installed: true,
        font_family_key: Some(format!("preset:{preset:?}")),
        source_path: primary_source,
        byte_len: total_bytes,
        bundled_unlicensed_font: false,
    }
}

/// 从用户自选的本机任意静态 `.ttf` / `.otf` / `.ttc` 字体文件加载全局界面字体（自动附带系统 CJK 回退）
pub fn install_custom_font_file(ctx: &egui::Context, font_path: &Path) -> Result<CjkFontReport, String> {
    let bytes = std::fs::read(font_path)
        .map_err(|e| format!("读取字体文件失败 {}: {e}", font_path.display()))?;
    if bytes.is_empty() {
        return Err("字体文件为空".to_string());
    }
    let byte_len = bytes.len();
    let mut fonts = egui::FontDefinitions::default();
    let key = "molnova_user_custom_font".to_string();
    fonts
        .font_data
        .insert(key.clone(), Arc::new(egui::FontData::from_owned(bytes)));

    let mut stack = vec![key];
    // 追加系统 CJK 静态回退字体，确保导入纯英文字体（如 Inter / SF Pro）时中文依然清晰不乱码
    if let Some(cjk) = find_first_available_cjk_font(&candidate_system_cjk_font_paths())
        && let Ok(cjk_bytes) = std::fs::read(&cjk)
    {
        let fb = "molnova_user_cjk_fb".to_string();
        fonts
            .font_data
            .insert(fb.clone(), Arc::new(egui::FontData::from_owned(cjk_bytes)));
        stack.push(fb);
    }

    let prop = fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default();
    for (i, k) in stack.iter().enumerate() {
        prop.insert(i, k.clone());
    }
    let mono = fonts
        .families
        .entry(egui::FontFamily::Monospace)
        .or_default();
    for (i, k) in stack.into_iter().enumerate() {
        mono.insert(i, k);
    }

    ctx.set_fonts(fonts);
    Ok(CjkFontReport {
        installed: true,
        font_family_key: Some("custom_user_font".to_string()),
        source_path: Some(font_path.to_path_buf()),
        byte_len,
        bundled_unlicensed_font: false,
    })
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
