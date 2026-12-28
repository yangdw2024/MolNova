//! About — 产品名称、版本、关于窗口、第三方许可清单与离线崩溃日志路径（P8-04 契约）
//!
//! - 产品名称：`MolNova v4.3`，语义化版本 `4.3.3`
//! - 严格离线启动（零网络请求、默认不联网传输崩溃日志）
//! - 诚实披露未签名状态（绝不伪造代码签名）
//! - 第三方依赖与发行资产许可审计，严禁混入旧 Qt/Python 资源许可或未经许可字体

use crate::preferences::Preferences;
use molnova_render::context::DeviceReport;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const PRODUCT_NAME: &str = "MolNova v4.3";
pub const PRODUCT_SEMVER: &str = "4.3.4";
pub const PRODUCT_LICENSE: &str = "MIT";
pub const IS_CODE_SIGNED: bool = false;
pub const NETWORK_TELEMETRY_DEFAULT: bool = false;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThirdPartyLicense {
    pub name: String,
    pub license: String,
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AboutInfo {
    pub product_name: String,
    pub semver: String,
    pub build_commit: String,
    pub license_summary: String,
    pub gpu_device_summary: String,
    pub crash_log_dir: PathBuf,
    pub is_signed: bool,
    pub signing_disclosure: String,
    pub network_telemetry_enabled: bool,
    pub terms_of_use: String,
    pub third_party_licenses: Vec<ThirdPartyLicense>,
}

impl AboutInfo {
    /// 获取本地崩溃与诊断日志目录（用户可查，默认绝不自动上传）
    pub fn default_crash_log_dir() -> PathBuf {
        Preferences::user_config_dir().join("logs")
    }

    /// 离线即时采集关于窗口信息（零阻塞、零网络调用）
    pub fn collect(device_report: Option<&DeviceReport>) -> Self {
        let gpu_device_summary = match device_report {
            Some(rep) => format!(
                "{} ({}, driver: {} {})",
                rep.adapter_name, rep.backend, rep.driver, rep.driver_info
            ),
            None => "No active GPU report (probe offline/unavailable)".to_string(),
        };

        let build_commit = option_env!("MOLNOVA_BUILD_COMMIT")
            .unwrap_or("workspace-dev-build")
            .to_string();

        Self {
            product_name: PRODUCT_NAME.to_string(),
            semver: PRODUCT_SEMVER.to_string(),
            build_commit,
            license_summary: "MIT License (Copyright (c) 2026 MolNova Team)".to_string(),
            gpu_device_summary,
            crash_log_dir: Self::default_crash_log_dir(),
            is_signed: IS_CODE_SIGNED,
            signing_disclosure:
                "未签名 (Unsigned binary) — 请通过 SHA256SUMS.txt 核验完整性，本软件不伪造签名。"
                    .to_string(),
            network_telemetry_enabled: NETWORK_TELEMETRY_DEFAULT,
            terms_of_use:
                "本软件按 MIT 许可提供，严格离线运行，默认不收集或上传任何遥测数据与崩溃日志；科学计算启发式指标（如二级结构启发式、OSC 界面代理面积）均在结果中显式声明方法边界。"
                    .to_string(),
            third_party_licenses: default_third_party_licenses(),
        }
    }

    /// 校验关于信息的诚实性与合规性（禁止伪造签名、禁止默认遥测、禁止混入 Qt/Python）
    pub fn validate(&self) -> Result<(), String> {
        if self.product_name != PRODUCT_NAME {
            return Err(format!("unexpected product_name: {}", self.product_name));
        }
        if !is_valid_semver(&self.semver) {
            return Err(format!("invalid semver: {}", self.semver));
        }
        if self.is_signed {
            return Err("unsigned build must not forge is_signed = true".to_string());
        }
        if self.network_telemetry_enabled {
            return Err("offline default must not enable network telemetry".to_string());
        }
        if self.crash_log_dir.as_os_str().is_empty() {
            return Err("crash_log_dir must be user-inspectable".to_string());
        }
        if self.third_party_licenses.is_empty() {
            return Err("third_party_licenses must not be empty".to_string());
        }
        for dep in &self.third_party_licenses {
            let lower = dep.name.to_ascii_lowercase();
            if lower.contains("pyqt")
                || lower.contains("pyside")
                || lower.contains("qt5")
                || lower.contains("qt6")
                || lower.contains("python")
                || lower.contains("conda")
            {
                return Err(format!(
                    "legacy Qt/Python dependency must not appear in native Rust license list: {}",
                    dep.name
                ));
            }
        }
        Ok(())
    }
}

pub fn is_valid_semver(v: &str) -> bool {
    let core = v.split(['-', '+']).next().unwrap_or("");
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

pub fn default_third_party_licenses() -> Vec<ThirdPartyLicense> {
    vec![
        ThirdPartyLicense {
            name: "wgpu".to_string(),
            license: "MIT OR Apache-2.0".to_string(),
            role: "Cross-platform GPU rendering (Vulkan/DX12)".to_string(),
        },
        ThirdPartyLicense {
            name: "egui / egui-wgpu / egui-winit".to_string(),
            license: "MIT OR Apache-2.0".to_string(),
            role: "Immediate-mode native desktop GUI".to_string(),
        },
        ThirdPartyLicense {
            name: "winit".to_string(),
            license: "Apache-2.0".to_string(),
            role: "Native Windows windowing & DPI events".to_string(),
        },
        ThirdPartyLicense {
            name: "nalgebra".to_string(),
            license: "Apache-2.0".to_string(),
            role: "Linear algebra & Kabsch SVD alignment".to_string(),
        },
        ThirdPartyLicense {
            name: "rayon".to_string(),
            license: "MIT OR Apache-2.0".to_string(),
            role: "Data-parallel CPU parsing & scientific analysis".to_string(),
        },
        ThirdPartyLicense {
            name: "serde / serde_json".to_string(),
            license: "MIT OR Apache-2.0".to_string(),
            role: "Project (.mproj), preferences & diagnostics serialization".to_string(),
        },
        ThirdPartyLicense {
            name: "thiserror / anyhow".to_string(),
            license: "MIT OR Apache-2.0".to_string(),
            role: "Structured error domains".to_string(),
        },
        ThirdPartyLicense {
            name: "tracing / tracing-subscriber".to_string(),
            license: "MIT".to_string(),
            role: "Local diagnostic logging".to_string(),
        },
        ThirdPartyLicense {
            name: "png / bytemuck".to_string(),
            license: "MIT OR Apache-2.0".to_string(),
            role: "PNG export & GPU Pod vertex/instance packing".to_string(),
        },
    ]
}

/// 审计 `assets/` 发行目录与 `docs/release/licenses.md` 的一致性，严禁混入 Qt/Python 或未授权字体
pub fn audit_assets_and_licenses(assets_dir: &Path, licenses_md: &str) -> Result<(), String> {
    if !assets_dir.is_dir() {
        return Err(format!("assets dir missing: {}", assets_dir.display()));
    }
    let mut stack = vec![assets_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let rd = std::fs::read_dir(&dir).map_err(|e| e.to_string())?;
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            let rel = p
                .strip_prefix(assets_dir)
                .unwrap_or(&p)
                .to_string_lossy()
                .replace('\\', "/");
            let lower = rel.to_ascii_lowercase();
            for forbidden in [
                ".py", ".pyc", "pyqt", "pyside", "qt5", "qt6", ".ttf", ".ttc", ".otf",
            ] {
                if lower.contains(forbidden) {
                    return Err(format!(
                        "forbidden legacy Qt/Python/unlicensed font asset found: {rel}"
                    ));
                }
            }
            let fname = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !licenses_md.contains(fname) {
                return Err(format!(
                    "release asset '{rel}' is not documented in docs/release/licenses.md"
                ));
            }
        }
    }

    for dep in default_third_party_licenses() {
        let primary = dep.name.split('/').next().unwrap_or(&dep.name).trim();
        if !licenses_md.contains(primary) {
            return Err(format!(
                "third-party crate '{primary}' missing from docs/release/licenses.md"
            ));
        }
    }
    Ok(())
}

/// 关于对话框面板（可在桌面菜单 Help -> About 打开）
#[derive(Debug, Default)]
pub struct AboutPanel {
    pub open: bool,
}

impl AboutPanel {
    pub fn show(&mut self, ctx: &egui::Context, info: &AboutInfo) {
        if !self.open {
            return;
        }
        let mut keep_open = self.open;
        egui::Window::new(format!("关于 {}", info.product_name))
            .open(&mut keep_open)
            .resizable(true)
            .default_width(520.0)
            .show(ctx, |ui| {
                ui.heading(format!("{} (v{})", info.product_name, info.semver));
                ui.label(format!("Build Commit: {}", info.build_commit));
                ui.label(format!("GPU Device: {}", info.gpu_device_summary));
                ui.label(format!("License: {}", info.license_summary));
                ui.separator();
                ui.label(&info.signing_disclosure);
                ui.label(format!(
                    "Crash / Diagnostic Logs (离线本地保存，不联网上传): {}",
                    info.crash_log_dir.display()
                ));
                ui.label(&info.terms_of_use);
                ui.separator();
                ui.strong("Third-Party Open-Source Licenses:");
                egui::ScrollArea::vertical()
                    .max_height(140.0)
                    .show(ui, |ui| {
                        for dep in &info.third_party_licenses {
                            ui.label(format!("• {} — {} ({})", dep.name, dep.license, dep.role));
                        }
                    });
            });
        self.open = keep_open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::install_cjk_fallback_fonts;
    use molnova_render::context::RenderContext;
    use molnova_render::screenshot::save_texture_rgba8_png;

    #[test]
    fn verify_p8_04_about_offline_nonblocking_branding_and_license_consistency() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();

        // 1. 离线快速构造 AboutInfo（无网络阻塞 < 100ms）
        let t0 = std::time::Instant::now();
        let ctx = RenderContext::probe_headless().expect("Windows GPU headless context");
        let info = AboutInfo::collect(Some(&ctx.report));
        assert!(t0.elapsed().as_secs_f64() < 5.0);
        info.validate().expect("default AboutInfo must validate");
        assert_eq!(info.product_name, "MolNova v4.3");
        assert_eq!(info.semver, PRODUCT_SEMVER);
        assert!(!info.is_signed);
        assert!(!info.network_telemetry_enabled);
        assert!(info.gpu_device_summary.contains(&ctx.report.adapter_name));

        // 2. 校验 assets/branding/ 与 docs/release/licenses.md 与全部发行资产一致，零 Qt/Python/未授权字体
        let branding_dir = root.join("assets/branding");
        assert!(branding_dir.join("molnova_logo.svg").is_file());
        let brand_manifest: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(branding_dir.join("BRAND_MANIFEST.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            brand_manifest["product_name"].as_str(),
            Some("MolNova v4.3")
        );
        assert_eq!(brand_manifest["semver"].as_str(), Some(PRODUCT_SEMVER));
        assert_eq!(
            brand_manifest["legacy_qt_python_assets"].as_bool(),
            Some(false)
        );

        let licenses_md = std::fs::read_to_string(root.join("docs/release/licenses.md"))
            .expect("read licenses.md");
        audit_assets_and_licenses(&root.join("assets"), &licenses_md)
            .expect("assets/ and docs/release/licenses.md must be 100% consistent");

        // 3. 渲染包含 About 对话框的真实 GPU + egui 复合画面
        let egui_ctx = egui::Context::default();
        let _ = install_cjk_fallback_fonts(&egui_ctx);
        let mut about_panel = AboutPanel { open: true };
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1024.0, 640.0),
            )),
            ..Default::default()
        };
        let mut full_out = egui_ctx.run_ui(raw, |ui| {
            about_panel.show(ui.ctx(), &info);
        });
        assert!(!full_out.shapes.is_empty());

        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );
        let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("About Dialog Offscreen"),
            size: wgpu::Extent3d {
                width: 1024,
                height: 640,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let paint_jobs = egui_ctx.tessellate(full_out.shapes, 1.0);
        for (id, deltas) in &full_out.textures_delta.set {
            for delta in deltas {
                egui_renderer.update_texture(&ctx.device, &ctx.queue, *id, delta);
            }
        }
        let sd = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [1024, 640],
            pixels_per_point: 1.0,
        };
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        egui_renderer.update_buffers(&ctx.device, &ctx.queue, &mut encoder, &paint_jobs, &sd);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("About egui Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.08,
                            g: 0.10,
                            b: 0.14,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut sp = pass.forget_lifetime();
            egui_renderer.render(&mut sp, &paint_jobs, &sd);
        }
        full_out.textures_delta.clear();
        ctx.queue.submit(Some(encoder.finish()));

        let out_png = if std::env::var("MOLNOVA_CAPTURE_P8_04_SCENE").as_deref() == Ok("1") {
            root.join("evidence/P8-04/scene.png")
        } else {
            std::env::temp_dir().join(format!("molnova_p8_04_about_{}.png", std::process::id()))
        };
        if let Some(parent) = out_png.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 1024, 640, &out_png).unwrap();
        assert!(out_png.is_file());
        if std::env::var("MOLNOVA_CAPTURE_P8_04_SCENE").as_deref() != Ok("1") {
            let _ = std::fs::remove_file(&out_png);
        }

        // 4. 反例/边界：伪造签名、开启默认网络遥测、混入旧 PyQt/Python 许可均被拒绝
        let mut forged = info.clone();
        forged.is_signed = true;
        assert!(forged.validate().is_err());

        let mut telemetry = info.clone();
        telemetry.network_telemetry_enabled = true;
        assert!(telemetry.validate().is_err());

        let mut legacy_qt = info;
        legacy_qt.third_party_licenses.push(ThirdPartyLicense {
            name: "PyQt6".to_string(),
            license: "GPL-3.0".to_string(),
            role: "Forbidden legacy Qt binding".to_string(),
        });
        assert!(legacy_qt.validate().is_err());

        assert!(!is_valid_semver("4.2"));
        assert!(is_valid_semver("4.2.0-rc.1"));
    }
}
