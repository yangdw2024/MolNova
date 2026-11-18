//! Diagnostics — 诊断与错误报告 (P0-04)
//!
//! 满足 P0-04 规范契约：
//! - `AppError` 错误枚举，保留完整的 `source()` 错误因果链
//! - `Diagnostics` 收集器，提供非模态诊断记录与文件导出
//! - 路径脱敏与设备/IO 异常容错诊断报告输出，杜绝空白窗口或无提示崩溃

use std::error::Error;
use std::fmt;
use std::path::Path;
use thiserror::Error;

/// 应用程序顶层结构化错误（保留 source 链）
#[derive(Error, Debug)]
pub enum AppError {
    #[error("Core engine error: {0}")]
    Core(#[from] molnova_core::error::CoreError),

    #[error("File parse/IO error: {0}")]
    Io(#[from] molnova_io::ParseError),

    #[error("GPU render error: {0}")]
    Render(#[from] molnova_render::context::RenderError),

    #[error("Hardware/Device failure: {message}")]
    Device {
        message: String,
        #[source]
        source: Option<Box<dyn Error + Send + Sync>>,
    },

    #[error("Filesystem operation error on '{path}': {message}")]
    Filesystem {
        path: String,
        message: String,
        #[source]
        source: Option<std::io::Error>,
    },
}

/// 诊断信息收集器
#[derive(Debug, Default, Clone)]
pub struct Diagnostics {
    pub errors: Vec<DiagnosticEntry>,
    pub warnings: Vec<DiagnosticEntry>,
    pub info: Vec<DiagnosticEntry>,
}

#[derive(Debug, Clone)]
pub struct DiagnosticEntry {
    pub level: Level,
    pub message: String,
    pub context: Option<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Level::Info => write!(f, "INFO"),
            Level::Warning => write!(f, "WARNING"),
            Level::Error => write!(f, "ERROR"),
        }
    }
}

impl Diagnostics {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn error(&mut self, msg: impl Into<String>, ctx: Option<String>) {
        self.errors.push(DiagnosticEntry {
            level: Level::Error,
            message: msg.into(),
            context: ctx,
            timestamp: chrono_now(),
        });
    }

    pub fn warning(&mut self, msg: impl Into<String>, ctx: Option<String>) {
        self.warnings.push(DiagnosticEntry {
            level: Level::Warning,
            message: msg.into(),
            context: ctx,
            timestamp: chrono_now(),
        });
    }

    pub fn info(&mut self, msg: impl Into<String>, ctx: Option<String>) {
        self.info.push(DiagnosticEntry {
            level: Level::Info,
            message: msg.into(),
            context: ctx,
            timestamp: chrono_now(),
        });
    }

    /// 记录结构化 AppError 并提取完整的 source 因果链
    pub fn record_app_error(&mut self, err: &AppError, context: Option<String>) {
        let mut chain = Vec::new();
        let mut cur: Option<&(dyn Error + 'static)> = err.source();
        while let Some(e) = cur {
            chain.push(e.to_string());
            cur = e.source();
        }

        let full_context = if chain.is_empty() {
            context
        } else {
            let chain_str = format!("Caused by: {}", chain.join(" -> "));
            Some(match context {
                Some(ctx) => format!("{}\n{}", ctx, chain_str),
                None => chain_str,
            })
        };

        self.error(err.to_string(), full_context);
    }

    /// 路径展示适当脱敏（保留文件名，隐藏绝对前缀路径中的用户私有目录）
    pub fn sanitize_path(path: &Path) -> String {
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown");
        if let Some(parent) = path.parent() {
            let parent_str = parent.to_string_lossy();
            if parent_str.contains("Users") || parent_str.contains("home") {
                return format!("<user_dir>/{}", filename);
            }
        }
        path.to_string_lossy().to_string()
    }

    /// 人为触发设备错误或重大异常时生成诊断文件，杜绝空白窗口无头绪状态
    pub fn dump_to_file(&self, output_file: &Path) -> std::io::Result<()> {
        if let Some(parent) = output_file.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let mut report = String::new();
        report.push_str("================ MolNova Diagnostics Report ================\n");
        report.push_str(&format!("Generated: {}\n", chrono_now()));
        report.push_str(&format!("Total Errors: {}\n", self.errors.len()));
        report.push_str(&format!("Total Warnings: {}\n", self.warnings.len()));
        report.push_str("============================================================\n\n");

        for (idx, entry) in self.errors.iter().enumerate() {
            report.push_str(&format!(
                "[ERROR #{}] [{}] {}\n",
                idx + 1,
                entry.timestamp,
                entry.message
            ));
            if let Some(ref ctx) = entry.context {
                report.push_str(&format!("  Context: {}\n", ctx));
            }
        }

        for (idx, entry) in self.warnings.iter().enumerate() {
            report.push_str(&format!(
                "[WARN #{}] [{}] {}\n",
                idx + 1,
                entry.timestamp,
                entry.message
            ));
            if let Some(ref ctx) = entry.context {
                report.push_str(&format!("  Context: {}\n", ctx));
            }
        }

        std::fs::write(output_file, report)
    }
}

fn chrono_now() -> String {
    // 简单轻量的时间戳生成，避免庞大第三方依赖
    format!("{:?}", std::time::SystemTime::now())
}
