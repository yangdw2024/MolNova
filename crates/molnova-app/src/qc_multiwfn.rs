//! Isolated Multiwfn 3.8 sandbox subprocess runner (RAII process/temp-dir guard,
//! executable filename whitelist, 2026+ banner warning) & 3D viewport publication overlays.

use crate::qc_studio::{MultiwfnPresetTask, QcSurfaceMode, QcVolumeStudio, load_cube_from_file};
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Stroke, Vec2};
use molnova_compat::cube::CubeData;
use molnova_core::molecule::Molecule;
use molnova_render::camera::{Camera, ProjectionMode};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// RAII process + temp-directory guard: guarantees no orphan Multiwfn process or temp dir leaks.
struct ActiveProcessGuard {
    child: Option<Child>,
    work_dir: PathBuf,
}

impl ActiveProcessGuard {
    fn new(child: Child, work_dir: PathBuf) -> Self {
        Self {
            child: Some(child),
            work_dir,
        }
    }

    fn take_child(&mut self) -> Option<Child> {
        self.child.take()
    }
}

impl Drop for ActiveProcessGuard {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        let _ = std::fs::remove_dir_all(&self.work_dir);
    }
}

/// Validate Multiwfn executable path (filename whitelist + disallow temp directory).
pub fn validate_multiwfn_executable(exe: &Path) -> Result<(), String> {
    if !exe.is_file() {
        return Err(format!("找不到 Multiwfn 程序: {}", exe.display()));
    }
    let name = exe
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let allowed = matches!(
        name.as_str(),
        "multiwfn.exe" | "multiwfn_nogui.exe" | "multiwfn" | "multiwfn_nogui"
    );
    if !allowed {
        return Err(format!(
            "安全限制：仅允许 Multiwfn 可执行文件名 (Multiwfn / Multiwfn_noGUI)，收到: {name}"
        ));
    }
    if let (Ok(canon_exe), Ok(canon_tmp)) = (
        std::fs::canonicalize(exe),
        std::fs::canonicalize(std::env::temp_dir()),
    ) && canon_exe.starts_with(&canon_tmp)
    {
        return Err("安全限制：禁止运行位于系统临时目录内的 Multiwfn 可执行文件".to_string());
    }
    Ok(())
}

/// Inspect Multiwfn banner stdout and warn when a 2026+ build is detected (menu contract drift).
pub fn detect_multiwfn_version_warning(stdout: &str) -> Option<String> {
    for line in stdout.lines().take(40) {
        let lower = line.to_ascii_lowercase();
        if lower.contains("multiwfn") && (line.contains("2026.") || line.contains("2027.")) {
            return Some(format!(
                "检测到新版 Multiwfn（{}），请核对 Menu 5/20 生成结果是否与 3.8 契约一致。",
                line.trim()
            ));
        }
    }
    None
}

/// Completed in-memory output of a background Multiwfn preset run (temp dir already cleaned).
pub struct MultiwfnJobOutput {
    pub task: MultiwfnPresetTask,
    pub surface_name: String,
    pub surface_cube: CubeData,
    pub surface_mol: Option<Molecule>,
    pub color_name: Option<String>,
    pub color_cube: Option<CubeData>,
    pub version_warning: Option<String>,
}

/// Poll state of an async Multiwfn job.
pub enum MultiwfnJobPoll {
    Running { stage: String, elapsed_secs: f32 },
    Done(Box<Result<MultiwfnJobOutput, String>>),
    Cancelled,
}

/// Handle for a background Multiwfn job (never blocks UI thread).
pub struct MultiwfnJobHandle {
    pub task: MultiwfnPresetTask,
    pub started_at: Instant,
    pub cancel_flag: Arc<AtomicBool>,
    pub stage: Arc<std::sync::Mutex<String>>,
    pub(crate) rx: Receiver<Result<MultiwfnJobOutput, String>>,
}

impl std::fmt::Debug for MultiwfnJobHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MultiwfnJobHandle")
            .field("task", &self.task)
            .field("elapsed_secs", &self.started_at.elapsed().as_secs_f32())
            .finish()
    }
}

impl MultiwfnJobHandle {
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn elapsed_secs(&self) -> f32 {
        self.started_at.elapsed().as_secs_f32()
    }

    pub fn stage_text(&self) -> String {
        self.stage
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| "运行中".to_string())
    }

    pub fn poll(&self) -> MultiwfnJobPoll {
        match self.rx.try_recv() {
            Ok(res) => {
                if self.cancel_flag.load(Ordering::Relaxed) {
                    MultiwfnJobPoll::Cancelled
                } else {
                    MultiwfnJobPoll::Done(Box::new(res))
                }
            }
            Err(TryRecvError::Empty) => {
                if self.cancel_flag.load(Ordering::Relaxed) {
                    MultiwfnJobPoll::Cancelled
                } else {
                    MultiwfnJobPoll::Running {
                        stage: self.stage_text(),
                        elapsed_secs: self.elapsed_secs(),
                    }
                }
            }
            Err(TryRecvError::Disconnected) => {
                MultiwfnJobPoll::Done(Box::new(Err("Multiwfn 后台线程意外中断".to_string())))
            }
        }
    }
}

impl Drop for MultiwfnJobHandle {
    fn drop(&mut self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }
}


fn set_stage(stage: &std::sync::Mutex<String>, msg: &str) {
    if let Ok(mut g) = stage.lock() {
        *g = msg.to_string();
    }
}

pub(crate) fn run_multiwfn_sandboxed(
    exe: &Path,
    wfn: &Path,
    task: MultiwfnPresetTask,
    cancel: &AtomicBool,
    stage: &std::sync::Mutex<String>,
) -> Result<MultiwfnJobOutput, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let work_dir = std::env::temp_dir().join(format!("molnova_mwfn_{}_{stamp}", std::process::id()));
    std::fs::create_dir_all(&work_dir)
        .map_err(|e| format!("创建隔离临时目录失败: {e}"))?;

    // Copy sibling settings.ini if present to avoid dual-version config drift.
    let mut cmd = Command::new(exe);
    if let Some(exe_dir) = exe.parent() {
        cmd.env("Multiwfnpath", exe_dir);
        let settings_src = exe_dir.join("settings.ini");
        if settings_src.is_file() {
            let _ = std::fs::copy(&settings_src, work_dir.join("settings.ini"));
        }
    }

    let script: &str = match task {
        MultiwfnPresetTask::HomoOrbital => "5\n4\nh\n2\n2\n0\nq\n",
        MultiwfnPresetTask::LumoOrbital => "5\n4\nl\n2\n2\n0\nq\n",
        MultiwfnPresetTask::EspSurface => "5\n1\n2\n2\n0\n5\n12\n2\n2\n0\nq\n",
        MultiwfnPresetTask::RdgNci => "20\n1\n2\n2\n0\nq\n",
    };

    set_stage(stage, "正在启动 Multiwfn...");
    let child = cmd
        .arg(wfn)
        .current_dir(&work_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| {
            let _ = std::fs::remove_dir_all(&work_dir);
            format!("启动 Multiwfn 失败: {e}")
        })?;

    let mut guard = ActiveProcessGuard::new(child, work_dir.clone());
    if let Some(child_ref) = guard.child.as_mut()
        && let Some(mut stdin) = child_ref.stdin.take()
    {
        use std::io::Write;
        let _ = stdin.write_all(script.as_bytes());
    }

    set_stage(stage, "Multiwfn 计算体数据网格中...");
    loop {
        if cancel.load(Ordering::Relaxed) {
            // Dropping `guard` kills child and deletes `work_dir`.
            return Err("任务已由用户取消".to_string());
        }
        let exited = match guard.child.as_mut() {
            Some(c) => c
                .try_wait()
                .map_err(|e| format!("检查 Multiwfn 状态失败: {e}"))?,
            None => None,
        };
        if exited.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
    }

    let child = guard
        .take_child()
        .ok_or_else(|| "Multiwfn 进程句柄丢失".to_string())?;
    let output = child
        .wait_with_output()
        .map_err(|e| format!("读取 Multiwfn 输出失败: {e}"))?;
    let stdout_text = String::from_utf8_lossy(&output.stdout);
    let version_warning = detect_multiwfn_version_warning(&stdout_text);

    if !output.status.success() {
        let err_tail = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Multiwfn 执行异常 (exit {:?}): {}",
            output.status.code(),
            err_tail.chars().take(200).collect::<String>()
        ));
    }

    set_stage(stage, "正在解析生成 Cube 网格...");
    let (surf_name, col_name_opt) = match task {
        MultiwfnPresetTask::HomoOrbital | MultiwfnPresetTask::LumoOrbital => ("MOvalue.cub", None),
        MultiwfnPresetTask::EspSurface => ("density.cub", Some("totesp.cub")),
        MultiwfnPresetTask::RdgNci => ("RDG.cub", Some("func1.cub")),
    };
    let surf_path = work_dir.join(surf_name);
    if !surf_path.is_file() {
        return Err(format!("Multiwfn 未生成 {surf_name}（请检查波函数是否含对应数据）"));
    }
    let (surface_cube, surface_mol) = load_cube_from_file(&surf_path)?;

    let (color_name, color_cube) = if let Some(cn) = col_name_opt {
        let cp = work_dir.join(cn);
        if !cp.is_file() {
            return Err(format!("Multiwfn 未完整生成 {surf_name} / {cn}"));
        }
        let (cc, _) = load_cube_from_file(&cp)?;
        (Some(cn.to_string()), Some(cc))
    } else {
        (None, None)
    };

    // `guard` drops here, automatically removing `work_dir` and any leftover `fort.*` files.
    Ok(MultiwfnJobOutput {
        task,
        surface_name: surf_name.to_string(),
        surface_cube,
        surface_mol,
        color_name,
        color_cube,
        version_warning,
    })
}

/// 在 3D 视口内绘制出版级双单位 ESP/RDG Colorbar 与动态比例尺 Scale Bar (Å)
pub fn draw_publication_viewport_overlays(
    ctx: &egui::Context,
    central_rect: Rect,
    qc: &QcVolumeStudio,
    camera: &Camera,
    dark_canvas: bool,
) {
    if central_rect.width() < 160.0 || central_rect.height() < 160.0 {
        return;
    }
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::from(egui::ViewportId::from_hash_of("molnova_pub_overlays")),
    ));
    let fg = if dark_canvas {
        Color32::from_rgb(236, 240, 248)
    } else {
        Color32::from_rgb(24, 28, 36)
    };
    let panel_bg = if dark_canvas {
        Color32::from_rgba_unmultiplied(15, 18, 24, 210)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 224)
    };
    let border = if dark_canvas {
        Color32::from_rgba_unmultiplied(70, 78, 96, 170)
    } else {
        Color32::from_rgba_unmultiplied(190, 198, 212, 220)
    };

    // 1. 双单位 ESP / RDG 垂直 Colorbar HUD（仅在双 Cube 映射表面激活时显示）
    if qc.enabled
        && qc.show_colorbar_hud
        && qc.color_grid.is_some()
        && matches!(
            qc.mode,
            QcSurfaceMode::EspMappedSurface | QcSurfaceMode::RdgWeakInteraction
        )
    {
        let card = Rect::from_min_size(
            Pos2::new(central_rect.min.x + 14.0, central_rect.center().y - 110.0),
            Vec2::new(112.0, 220.0),
        );
        painter.rect(
            card,
            CornerRadius::same(8),
            panel_bg,
            Stroke::new(1.0, border),
            egui::StrokeKind::Middle,
        );
        let title = if qc.mode == QcSurfaceMode::EspMappedSurface {
            "ESP (kcal/mol | eV)"
        } else {
            "sign(λ₂)ρ (a.u.)"
        };
        painter.text(
            Pos2::new(card.center().x, card.min.y + 12.0),
            egui::Align2::CENTER_CENTER,
            title,
            FontId::proportional(10.0),
            fg,
        );

        let bar = Rect::from_min_size(
            Pos2::new(card.min.x + 12.0, card.min.y + 26.0),
            Vec2::new(16.0, 178.0),
        );
        let steps = 36usize;
        let dh = bar.height() / steps as f32;
        for i in 0..steps {
            let t = 1.0 - (i as f32 + 0.5) / steps as f32;
            let rgb = qc.colormap.sample_srgb(t);
            let seg = Rect::from_min_size(
                Pos2::new(bar.min.x, bar.min.y + i as f32 * dh),
                Vec2::new(bar.width(), dh + 0.6),
            );
            painter.rect_filled(seg, CornerRadius::ZERO, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
        }
        painter.rect_stroke(bar, CornerRadius::same(2), Stroke::new(1.0, border), egui::StrokeKind::Middle);

        for (frac, val_au) in [
            (0.0f32, qc.color_max_au),
            (0.5f32, 0.5 * (qc.color_min_au + qc.color_max_au)),
            (1.0f32, qc.color_min_au),
        ] {
            let y = bar.min.y + frac * bar.height();
            let txt = if qc.mode == QcSurfaceMode::EspMappedSurface {
                format!("{:+.1} | {:+.2}", val_au * 627.509, val_au * 27.2114)
            } else {
                format!("{:+.3}", val_au)
            };
            painter.text(
                Pos2::new(bar.max.x + 6.0, y),
                egui::Align2::LEFT_CENTER,
                txt,
                FontId::monospace(9.5),
                fg,
            );
        }
    }

    // 2. 动态世界尺度比例尺 Scale Bar (Å / nm)
    if qc.show_scale_bar {
        let dist = (camera.eye - camera.target).norm().max(0.5);
        let visible_world_h = match camera.projection {
            ProjectionMode::Perspective => 2.0 * dist * (camera.fov_y * 0.5).tan(),
            ProjectionMode::Orthographic => 2.0 * dist * (camera.fov_y * 0.5).tan(),
        };
        let px_per_ang = (central_rect.height() / visible_world_h.max(1e-3)).max(0.01);
        // 选择一个最接近 ~100px 的整洁刻度（1, 2, 5, 10, 20, 50, 100 Å）
        let target_ang = 100.0 / px_per_ang;
        let nice_vals = [0.5f32, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0, 100.0, 200.0];
        let bar_ang = nice_vals
            .iter()
            .copied()
            .min_by(|a, b| (*a - target_ang).abs().total_cmp(&(*b - target_ang).abs()))
            .unwrap_or(5.0);
        let bar_px = (bar_ang * px_per_ang).clamp(32.0, 200.0);

        let origin = Pos2::new(central_rect.max.x - 24.0 - bar_px, central_rect.max.y - 26.0);
        let end = Pos2::new(origin.x + bar_px, origin.y);
        let bg_pill = Rect::from_min_max(
            Pos2::new(origin.x - 10.0, origin.y - 22.0),
            Pos2::new(end.x + 10.0, origin.y + 8.0),
        );
        painter.rect(
            bg_pill,
            CornerRadius::same(6),
            panel_bg,
            Stroke::new(1.0, border),
            egui::StrokeKind::Middle,
        );
        painter.line_segment([origin, end], Stroke::new(2.5, fg));
        painter.line_segment(
            [Pos2::new(origin.x, origin.y - 4.0), Pos2::new(origin.x, origin.y + 4.0)],
            Stroke::new(2.0, fg),
        );
        painter.line_segment(
            [Pos2::new(end.x, end.y - 4.0), Pos2::new(end.x, end.y + 4.0)],
            Stroke::new(2.0, fg),
        );
        let lbl = if bar_ang >= 10.0 {
            format!("{:.0} Å ({:.1} nm)", bar_ang, bar_ang * 0.1)
        } else {
            format!("{bar_ang:.1} Å")
        };
        painter.text(
            Pos2::new(0.5 * (origin.x + end.x), origin.y - 12.0),
            egui::Align2::CENTER_CENTER,
            lbl,
            FontId::monospace(10.5),
            fg,
        );
    }
}

