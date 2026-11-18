//! Diagnostics — 诊断与错误报告

/// 诊断信息收集器
#[derive(Debug, Default)]
pub struct Diagnostics {
    pub errors: Vec<DiagnosticEntry>,
    pub warnings: Vec<DiagnosticEntry>,
}

#[derive(Debug, Clone)]
pub struct DiagnosticEntry {
    pub level: Level,
    pub message: String,
    pub context: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warning,
    Error,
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
        });
    }

    pub fn warning(&mut self, msg: impl Into<String>, ctx: Option<String>) {
        self.warnings.push(DiagnosticEntry {
            level: Level::Warning,
            message: msg.into(),
            context: ctx,
        });
    }
}
