//! Device Diagnostics Panel (P0-05)
//!
//! 满足 P0-05 规范契约：
//! - 桌面图形设备探测与兼容档位展示
//! - 驱动/系统/GPU/Limits 完整信息呈现
//! - 缺失关键 feature 时安全禁用选项而非崩溃
//! - 支持导出真实设备 JSON 报告

use crate::diagnostics::Diagnostics;
use egui::Ui;
use molnova_render::context::{DeviceReport, GpuTier};
use std::path::Path;

#[derive(Debug, Default)]
pub struct DeviceDiagnosticsPanel {
    pub is_open: bool,
    pub export_status: Option<String>,
}

impl DeviceDiagnosticsPanel {
    pub fn new() -> Self {
        Self {
            is_open: true,
            export_status: None,
        }
    }

    /// 渲染设备检测与兼容档位面板
    pub fn render(&mut self, ui: &mut Ui, report: Option<&DeviceReport>, diag: &Diagnostics) {
        ui.heading("设备检测与图形兼容档位 (Device Diagnostics)");
        ui.separator();

        if let Some(rep) = report {
            ui.horizontal(|ui| {
                ui.label("GPU 适配器:");
                ui.strong(&rep.adapter_name);
            });

            ui.horizontal(|ui| {
                ui.label("图形后端 / 架构:");
                ui.label(format!("{} ({})", rep.backend, rep.device_type));
            });

            ui.horizontal(|ui| {
                ui.label("驱动版本与信息:");
                ui.label(format!("{} — {}", rep.driver, rep.driver_info));
            });

            ui.horizontal(|ui| {
                ui.label("PCIe 厂商/设备 ID:");
                ui.monospace(format!(
                    "Vendor: 0x{:04X}, Device: 0x{:04X}",
                    rep.vendor, rep.device_id
                ));
            });

            ui.horizontal(|ui| {
                ui.label("兼容性能档位:");
                match rep.gpu_tier {
                    GpuTier::Discrete => {
                        ui.colored_label(
                            egui::Color32::from_rgb(50, 205, 50),
                            "TIER 1 (独立高性能显卡)",
                        );
                    }
                    GpuTier::Integrated => {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 165, 0),
                            "TIER 2 (核显/集显兼容模式)",
                        );
                    }
                    GpuTier::Software => {
                        ui.colored_label(
                            egui::Color32::from_rgb(255, 69, 0),
                            "TIER 3 (软件光栅化 WARP)",
                        );
                    }
                }
            });

            ui.add_space(8.0);
            ui.label(egui::RichText::new("硬件缓冲区与显存限制 (Hardware Limits):").strong());
            ui.monospace(&rep.limits_summary);

            ui.add_space(8.0);
            ui.label(egui::RichText::new("特性支持与降级防御 (Feature Availability):").strong());
            let timestamp_supported = rep.features.iter().any(|f| f == "TIMESTAMP_QUERY");
            let f32_filter_supported = rep.features.iter().any(|f| f == "FLOAT32_FILTERABLE");

            ui.horizontal(|ui| {
                ui.label("高精微秒级时间戳查询 (Timestamp Query):");
                if timestamp_supported {
                    ui.label("已启用 (Supported)");
                } else {
                    ui.colored_label(
                        egui::Color32::GRAY,
                        "不支持 (Disabled - 优雅降级为 CPU 计时)",
                    );
                }
            });

            ui.horizontal(|ui| {
                ui.label("32位浮点纹理线性插值 (Float32 Filterable):");
                if f32_filter_supported {
                    ui.label("已启用 (Supported)");
                } else {
                    ui.colored_label(egui::Color32::GRAY, "不支持 (Disabled - 降级为最近邻采样)");
                }
            });

            ui.add_space(8.0);
            if ui
                .button("导出设备诊断 JSON (Export Device Report)")
                .clicked()
            {
                let dump_path = Path::new("target").join("device_report.json");
                if let Err(e) = std::fs::write(&dump_path, rep.to_json()) {
                    self.export_status = Some(format!("导出失败: {}", e));
                } else {
                    self.export_status = Some(format!("已成功导出至 {:?}", dump_path));
                }
            }

            if let Some(ref status) = self.export_status {
                ui.small(status);
            }
        } else {
            ui.colored_label(
                egui::Color32::RED,
                "未检测到活跃图形适配器 (Headless or No Adapter)",
            );
        }

        ui.add_space(10.0);
        ui.collapsing("诊断日志事件 (Diagnostic Events)", |ui| {
            for err in &diag.errors {
                ui.colored_label(egui::Color32::RED, format!("[ERROR] {}", err.message));
                if let Some(ref ctx) = err.context {
                    ui.small(format!("  {}", ctx));
                }
            }
            for warn in &diag.warnings {
                ui.colored_label(egui::Color32::YELLOW, format!("[WARN] {}", warn.message));
                if let Some(ref ctx) = warn.context {
                    ui.small(format!("  {}", ctx));
                }
            }
        });
    }

    /// 导出设备报告为 JSON 文件（供独立测试与自动化验收调用）
    pub fn export_report_to_file(report: &DeviceReport, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, report.to_json())
    }

    /// 导出完整诊断上下文包（含应用版本、GPU adapter 信息、脱敏后的异常与警告上下文，P3-10 契约）
    pub fn export_diagnostic_bundle(
        app_version: &str,
        report: Option<&DeviceReport>,
        diag: &Diagnostics,
        path: &Path,
    ) -> std::io::Result<serde_json::Value> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let errors: Vec<serde_json::Value> = diag
            .errors
            .iter()
            .map(|e| {
                serde_json::json!({
                    "level": e.level.to_string(),
                    "message": crate::panels::status::StatusSnapshot::redact_error_message(&e.message),
                    "context": e.context.as_deref().map(crate::panels::status::StatusSnapshot::redact_error_message),
                    "timestamp": e.timestamp,
                })
            })
            .collect();
        let warnings: Vec<serde_json::Value> = diag
            .warnings
            .iter()
            .map(|w| {
                serde_json::json!({
                    "level": w.level.to_string(),
                    "message": crate::panels::status::StatusSnapshot::redact_error_message(&w.message),
                    "context": w.context.as_deref().map(crate::panels::status::StatusSnapshot::redact_error_message),
                    "timestamp": w.timestamp,
                })
            })
            .collect();
        let adapter_json = match report {
            Some(r) => serde_json::json!({
                "adapter_name": r.adapter_name,
                "backend": r.backend,
                "device_type": r.device_type,
                "driver": r.driver,
                "driver_info": r.driver_info,
                "gpu_tier": format!("{:?}", r.gpu_tier),
                "limits_summary": r.limits_summary,
            }),
            None => serde_json::json!({
                "adapter_name": "NONE",
                "backend": "Unavailable",
                "status": "NO_GPU_ADAPTER"
            }),
        };
        let bundle = serde_json::json!({
            "app_version": app_version,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "adapter": adapter_json,
            "error_count": errors.len(),
            "warning_count": warnings.len(),
            "errors": errors,
            "warnings": warnings,
        });
        let text = serde_json::to_string_pretty(&bundle).unwrap_or_default();
        std::fs::write(path, text)?;
        Ok(bundle)
    }
}
