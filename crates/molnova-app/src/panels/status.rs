//! Status Bar Panel — 状态栏、分阶段加载进度、LOD 代理声明与硬件/数据告警（P3-10 契约）
//!
//! - 展示 `atoms / visible / selected / bonds / frame_time_ms / backend / load_progress / lod_mode / alerts`
//! - Loading 期间输出带字节数与阶段的百分比估算
//! - 性能降级时明确标注“代理视图 (Proxy View)”，绝不伪装为全原子精细渲染
//! - 无显卡、内存不足、无权威键等边界场景提供清晰可读提示
//! - 错误消息展示严格脱敏本地绝对隐私路径

use crate::diagnostics::Diagnostics;
use molnova_render::colors::LARGE_SYSTEM_LOD_THRESHOLD;
use std::path::Path;

/// 内存不足告警阈值（512 MiB）
pub const LOW_MEMORY_THRESHOLD_BYTES: u64 = 512 * 1024 * 1024;

/// 后台加载阶段
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadStage {
    Opening,
    ReadingBytes,
    ParsingRecords,
    BuildingTopology,
    UploadingGpu,
}

impl LoadStage {
    pub const fn label(self) -> &'static str {
        match self {
            LoadStage::Opening => "Opening",
            LoadStage::ReadingBytes => "Reading",
            LoadStage::ParsingRecords => "Parsing",
            LoadStage::BuildingTopology => "Topology",
            LoadStage::UploadingGpu => "GPU Upload",
        }
    }
}

/// 分阶段加载进度（含已读字节、总字节与原子数）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadProgress {
    pub stage: LoadStage,
    pub bytes_read: u64,
    pub total_bytes: u64,
    pub loaded_atoms: u64,
}

impl LoadProgress {
    pub fn percent(&self) -> f32 {
        if self.total_bytes == 0 {
            return 0.0;
        }
        ((self.bytes_read as f64 / self.total_bytes as f64) * 100.0).clamp(0.0, 100.0) as f32
    }

    pub fn summary(&self) -> String {
        let read_mib = self.bytes_read as f64 / (1024.0 * 1024.0);
        let total_mib = self.total_bytes as f64 / (1024.0 * 1024.0);
        format!(
            "[{}] {:.1}% ({:.2}/{:.2} MiB, {} atoms)",
            self.stage.label(),
            self.percent(),
            read_mib,
            total_mib,
            self.loaded_atoms
        )
    }
}

/// 状态栏告警类别
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusAlertKind {
    NoGpu,
    LowMemory,
    NoBonds,
    ProxyViewLod,
}

/// 状态栏结构化告警条目（同时含文本前缀与级别，不单靠色相区分）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusAlert {
    pub kind: StatusAlertKind,
    pub code: &'static str,
    pub message: String,
}

/// 状态栏完整只读快照（P3-10 规范契约字段全覆盖）
#[derive(Debug, Clone, PartialEq)]
pub struct StatusSnapshot {
    pub atoms: u64,
    pub visible: u64,
    pub selected: u64,
    pub bonds: u64,
    pub frame_time_ms: f64,
    pub backend: String,
    pub load_progress: Option<LoadProgress>,
    pub lod_mode: String,
    pub alerts: Vec<StatusAlert>,
}

impl StatusSnapshot {
    /// 根据当前硬件、内存、分子拓扑与 LOD 代理状态生成明确提示列表
    pub fn collect_alerts(
        gpu_available: bool,
        available_memory_bytes: u64,
        atoms: u64,
        bonds: u64,
        is_proxy_view: bool,
    ) -> Vec<StatusAlert> {
        let mut alerts = Vec::new();
        if !gpu_available {
            alerts.push(StatusAlert {
                kind: StatusAlertKind::NoGpu,
                code: "NO_GPU",
                message:
                    "No active GPU adapter detected; falling back to software/headless diagnostics."
                        .to_string(),
            });
        }
        if available_memory_bytes < LOW_MEMORY_THRESHOLD_BYTES {
            let mib = available_memory_bytes as f64 / (1024.0 * 1024.0);
            alerts.push(StatusAlert {
                kind: StatusAlertKind::LowMemory,
                code: "LOW_MEM",
                message: format!(
                    "Low available memory ({mib:.0} MiB < 512 MiB); streaming proxy cache recommended."
                ),
            });
        }
        if atoms > 0 && bonds == 0 {
            alerts.push(StatusAlert {
                kind: StatusAlertKind::NoBonds,
                code: "NO_BONDS",
                message:
                    "No authoritative bonds present; displaying atoms without fabricated bonds."
                        .to_string(),
            });
        }
        if is_proxy_view || atoms as usize > LARGE_SYSTEM_LOD_THRESHOLD {
            alerts.push(StatusAlert {
                kind: StatusAlertKind::ProxyViewLod,
                code: "PROXY_VIEW",
                message: "代理视图 (Proxy View LOD): rendering aggregated LOD proxy rather than all full-detail atoms."
                    .to_string(),
            });
        }
        alerts
    }

    /// 脱敏用户错误文本中可能泄露隐私的本地绝对路径（如 `C:\Users\Alice\...` 或 `/home/bob/...`）
    pub fn redact_error_message(raw: &str) -> String {
        let mut out = Vec::new();
        for token in raw.split_whitespace() {
            let clean = token.trim_matches(|c| matches!(c, '\'' | '"' | '(' | ')' | ',' | ';'));
            let looks_like_private_path = clean.contains(":\\Users\\")
                || clean.contains(":/Users/")
                || clean.starts_with("/home/")
                || clean.starts_with("/Users/");
            if looks_like_private_path {
                let sanitized = Diagnostics::sanitize_path(Path::new(clean));
                out.push(token.replace(clean, &sanitized));
            } else {
                out.push(token.to_string());
            }
        }
        out.join(" ")
    }
}

/// 状态栏 UI 组件
#[derive(Debug, Default)]
pub struct StatusBarPanel {
    pub last_snapshot: Option<StatusSnapshot>,
}

impl StatusBarPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// 渲染底部状态栏（加载中始终非阻塞，并明确呈现指标、进度与告警）
    pub fn ui(&mut self, ui: &mut egui::Ui, snapshot: &StatusSnapshot) {
        self.last_snapshot = Some(snapshot.clone());
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "Atoms: {} | Visible: {} | Selected: {} | Bonds: {}",
                snapshot.atoms, snapshot.visible, snapshot.selected, snapshot.bonds
            ));
            ui.separator();
            ui.label(format!("Frame: {:.2} ms", snapshot.frame_time_ms));
            ui.separator();
            ui.label(format!("Backend: {}", snapshot.backend));
            ui.separator();
            ui.label(format!("LOD: {}", snapshot.lod_mode));

            if let Some(ref prog) = snapshot.load_progress {
                ui.separator();
                ui.spinner();
                ui.label(prog.summary());
            }

            for alert in &snapshot.alerts {
                ui.separator();
                let color = match alert.kind {
                    StatusAlertKind::NoGpu | StatusAlertKind::LowMemory => egui::Color32::RED,
                    StatusAlertKind::NoBonds | StatusAlertKind::ProxyViewLod => {
                        egui::Color32::from_rgb(235, 185, 65)
                    }
                };
                ui.colored_label(color, format!("[{}] {}", alert.code, alert.message));
            }
        });
    }
}
