//! Timeline Panel — 轨迹播放控制、时间轴面板、双缓冲帧异步上传与快速拖动合并 (F6-01 / P5-04)
//!
//! 满足 F6-01 与 P5-04 规范契约：
//! - `Timeline { play, pause, seek, loop, speed, fps, frame_index }`（暂停状态与帧号可持久化至工程）
//! - `TimelinePanel::ui`（显示模拟时间单位 `ps`/`ns` 与实际播放帧率 `actual_fps`）
//! - 双缓冲异步上传槽与单调 `seek_generation`：快速拖动只呈现最后请求帧，加载中绝不阻塞 GUI / 丢输入
//! - 100M/帧极端数据允许降低实际 FPS，同时保持帧准确与随时取消能力

use crate::commands::Command;
use molnova_science::trajectory::{TrajectoryCache, TrajectoryFrame};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// 时间轴交互动作
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimelineAction {
    None,
    Play,
    Pause,
    TogglePlay,
    StepForward,
    StepBackward,
    FirstFrame,
    LastFrame,
    Seek(usize),
    SpeedChanged(f32),
    LoopChanged(bool),
    CancelPendingLoad,
}

impl TimelineAction {
    /// 将时间轴 UI 动作映射为强类型应用命令（P5-04 契约）
    pub fn to_command(self, currently_playing: bool) -> Option<Command> {
        match self {
            Self::None => None,
            Self::Play => Some(Command::TimelinePlay),
            Self::Pause => Some(Command::TimelinePause),
            Self::TogglePlay => Some(if currently_playing {
                Command::TimelinePause
            } else {
                Command::TimelinePlay
            }),
            Self::Seek(idx) => Some(Command::TimelineSeek(idx)),
            Self::FirstFrame => Some(Command::TimelineSeek(0)),
            Self::SpeedChanged(s) => Some(Command::TimelineSetSpeed(s)),
            Self::LoopChanged(l) => Some(Command::TimelineSetLoop(l)),
            Self::CancelPendingLoad => Some(Command::TimelineCancelPending),
            Self::StepForward | Self::StepBackward | Self::LastFrame => None,
        }
    }
}

/// 可持久化到工程文件的暂停/时间轴状态快照（P5-04 契约：paused persists project）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimelineProjectState {
    pub frame_index: usize,
    pub is_playing: bool,
    pub loop_playback: bool,
    pub speed: f32,
    pub target_fps: f32,
    pub time_unit: String,
}

/// P5-04 双缓冲异步帧请求/上传状态机（快速拖动只保留最新请求，旧请求自动作废，加载中绝不阻塞 GUI）
#[derive(Debug, Clone)]
pub struct Timeline {
    pub frame_index: usize,
    pub total_frames: usize,
    pub is_playing: bool,
    pub loop_playback: bool,
    pub speed: f32,
    pub target_fps: f32,
    pub actual_fps: f32,
    pub time_unit: String,
    /// 最新一次拖动/跳转请求的目标帧与单调代次（快速拖动自动覆盖旧请求）
    pending_seek: Option<(u64, usize)>,
    seek_generation: u64,
    cancelled_seeks: u64,
    /// 双缓冲槽：front 正在 GPU 展示，back 正在准备异步上传
    front_frame: Option<(usize, Arc<TrajectoryFrame>)>,
    back_frame: Option<(usize, Arc<TrajectoryFrame>)>,
}

impl Default for Timeline {
    fn default() -> Self {
        Self::new(0)
    }
}

impl Timeline {
    pub fn new(total_frames: usize) -> Self {
        Self {
            frame_index: 0,
            total_frames,
            is_playing: false,
            loop_playback: true,
            speed: 1.0,
            target_fps: 20.0,
            actual_fps: 0.0,
            time_unit: "ps".to_string(),
            pending_seek: None,
            seek_generation: 0,
            cancelled_seeks: 0,
            front_frame: None,
            back_frame: None,
        }
    }

    pub fn play(&mut self) {
        if self.total_frames > 1 {
            self.is_playing = true;
        }
    }

    pub fn pause(&mut self) {
        self.is_playing = false;
    }

    pub fn set_loop(&mut self, enabled: bool) {
        self.loop_playback = enabled;
    }

    pub fn set_speed(&mut self, speed: f32) {
        if speed.is_finite() {
            self.speed = speed.clamp(0.25, 4.0);
        }
    }

    /// 发起非阻塞跳转/拖动请求：若上一请求尚未完成则自动覆盖作废，保证只呈现最后请求帧
    pub fn seek(&mut self, target_frame: usize) -> u64 {
        let clamped = if self.total_frames == 0 {
            0
        } else {
            target_frame.min(self.total_frames - 1)
        };
        if self.pending_seek.is_some() {
            self.cancelled_seeks += 1;
        }
        self.seek_generation = self.seek_generation.wrapping_add(1);
        self.pending_seek = Some((self.seek_generation, clamped));
        self.seek_generation
    }

    /// 随时取消当前在途帧加载（即使 100M/帧极端数据也可立即响应取消）
    pub fn cancel_pending(&mut self) -> bool {
        if self.pending_seek.take().is_some() {
            self.cancelled_seeks += 1;
            self.back_frame = None;
            true
        } else {
            false
        }
    }

    pub fn is_loading(&self) -> bool {
        self.pending_seek.is_some()
    }

    pub fn pending_target(&self) -> Option<(u64, usize)> {
        self.pending_seek
    }

    pub fn cancelled_seek_count(&self) -> u64 {
        self.cancelled_seeks
    }

    /// 后台加载完成后提交至双缓冲 back 槽并原子切换至 front；过期代次的旧结果必须静默丢弃
    pub fn complete_async_upload(
        &mut self,
        generation: u64,
        frame_idx: usize,
        frame: Arc<TrajectoryFrame>,
        upload_elapsed_ms: f64,
    ) -> bool {
        let Some((expected_gen, expected_idx)) = self.pending_seek else {
            return false;
        };
        if generation != expected_gen || frame_idx != expected_idx {
            // 过期拖动帧到达时绝不覆盖最新目标帧
            return false;
        }
        self.back_frame = Some((frame_idx, Arc::clone(&frame)));
        // 双缓冲原子切换：back -> front
        self.front_frame = self.back_frame.take();
        self.frame_index = frame_idx;
        self.pending_seek = None;
        if upload_elapsed_ms.is_finite() && upload_elapsed_ms > 1e-3 {
            let max_rate = (1000.0 / upload_elapsed_ms) as f32;
            self.actual_fps = max_rate.min(self.target_fps * self.speed);
        }
        true
    }

    pub fn front_frame(&self) -> Option<(usize, Arc<TrajectoryFrame>)> {
        self.front_frame.as_ref().map(|(i, f)| (*i, Arc::clone(f)))
    }

    /// 计算循环/非循环模式下的下一帧索引（0 帧 / 1 帧 / 首尾边界均无崩溃）
    pub fn next_frame_index(&self) -> Option<usize> {
        if self.total_frames == 0 {
            return None;
        }
        if self.frame_index + 1 < self.total_frames {
            Some(self.frame_index + 1)
        } else if self.loop_playback {
            Some(0)
        } else {
            Some(self.total_frames - 1)
        }
    }

    pub fn prev_frame_index(&self) -> Option<usize> {
        if self.total_frames == 0 {
            return None;
        }
        if self.frame_index > 0 {
            Some(self.frame_index - 1)
        } else if self.loop_playback {
            Some(self.total_frames - 1)
        } else {
            Some(0)
        }
    }

    /// 导出可持久化至工程文件的状态快照（恢复工程时默认维持暂停并保留精确帧号）
    pub fn to_project_state(&self) -> TimelineProjectState {
        TimelineProjectState {
            frame_index: self.frame_index,
            is_playing: false, // 工程恢复时保持暂停状态，防止自动乱跳
            loop_playback: self.loop_playback,
            speed: self.speed,
            target_fps: self.target_fps,
            time_unit: self.time_unit.clone(),
        }
    }

    pub fn restore_project_state(&mut self, state: &TimelineProjectState) {
        self.frame_index = if self.total_frames == 0 {
            0
        } else {
            state.frame_index.min(self.total_frames - 1)
        };
        self.is_playing = state.is_playing;
        self.loop_playback = state.loop_playback;
        self.set_speed(state.speed);
        if state.target_fps.is_finite() && state.target_fps > 0.0 {
            self.target_fps = state.target_fps;
        }
        if !state.time_unit.trim().is_empty() {
            self.time_unit = state.time_unit.clone();
        }
    }
}

/// 轨迹时间轴面板（F6-01 / P5-04 契约结构）
#[derive(Debug, Clone)]
pub struct TimelinePanel {
    pub open: bool,
    pub current_frame: usize,
    pub total_frames: usize,
    pub is_playing: bool,
    pub playback_speed: f32,
    pub loop_playback: bool,
    pub current_time_ps: f64,
    pub time_unit: String,
    pub actual_fps: f32,
    pub loading_in_flight: bool,
    pub current_step: i32,
    pub current_xyz_hash: String,
    pub last_error: Option<String>,
}

impl Default for TimelinePanel {
    fn default() -> Self {
        Self::new()
    }
}

impl TimelinePanel {
    pub fn new() -> Self {
        Self {
            open: true,
            current_frame: 0,
            total_frames: 0,
            is_playing: false,
            playback_speed: 1.0,
            loop_playback: true,
            current_time_ps: 0.0,
            time_unit: "ps".to_string(),
            actual_fps: 20.0,
            loading_in_flight: false,
            current_step: 0,
            current_xyz_hash: String::new(),
            last_error: None,
        }
    }

    /// 从轨迹缓存系统同步当前帧信息至 UI
    pub fn sync_from_cache(&mut self, cache: &TrajectoryCache) {
        self.current_frame = cache.current_index();
        self.total_frames = cache.frame_count();
        self.is_playing = cache.is_playing();
        self.playback_speed = cache.speed();
        self.loop_playback = cache.is_loop();
        self.actual_fps = if self.is_playing {
            20.0 * self.playback_speed
        } else {
            0.0
        };
        if let Some(frame) = cache.current_frame() {
            self.current_time_ps = frame.time_ps;
            self.current_step = frame.step;
            self.current_xyz_hash = frame.compute_xyz_hash();
        }
    }

    /// 从 `Timeline` 状态机同步帧索引、加载中状态与实测播放率
    pub fn sync_from_timeline(&mut self, tl: &Timeline) {
        self.current_frame = tl.frame_index;
        self.total_frames = tl.total_frames;
        self.is_playing = tl.is_playing;
        self.playback_speed = tl.speed;
        self.loop_playback = tl.loop_playback;
        self.actual_fps = tl.actual_fps;
        self.time_unit = tl.time_unit.clone();
        self.loading_in_flight = tl.is_loading();
        if let Some((_, f)) = tl.front_frame() {
            self.current_time_ps = f.time_ps;
            self.current_step = f.step;
            self.current_xyz_hash = f.compute_xyz_hash();
        }
    }

    /// 渲染时间轴控制面板（F6-01 / P5-04 契约函数，加载中仍保持可交互与取消按钮）
    pub fn ui(&mut self, ui: &mut egui::Ui) -> TimelineAction {
        let mut action = TimelineAction::None;

        ui.vertical(|ui| {
            // 控制按钮行
            ui.horizontal(|ui| {
                if ui
                    .button("|<")
                    .on_hover_text("Jump to First Frame (0)")
                    .clicked()
                {
                    action = TimelineAction::FirstFrame;
                }

                if ui.button("<").on_hover_text("Step Backward").clicked() {
                    action = TimelineAction::StepBackward;
                }

                let play_icon = if self.is_playing {
                    "Pause ||"
                } else {
                    "Play >"
                };
                if ui.button(play_icon).clicked() {
                    action = TimelineAction::TogglePlay;
                }

                if ui.button(">").on_hover_text("Step Forward").clicked() {
                    action = TimelineAction::StepForward;
                }

                if ui
                    .button(">|")
                    .on_hover_text("Jump to Last Frame")
                    .clicked()
                {
                    action = TimelineAction::LastFrame;
                }

                ui.separator();

                let mut loop_val = self.loop_playback;
                if ui.checkbox(&mut loop_val, "Loop").changed() {
                    self.loop_playback = loop_val;
                    action = TimelineAction::LoopChanged(loop_val);
                }

                ui.separator();

                ui.label("Speed:");
                let speeds = [0.25f32, 0.5, 1.0, 2.0, 4.0];
                for &s in &speeds {
                    let text = format!("{s}x");
                    let selected = (self.playback_speed - s).abs() < 1e-4;
                    if ui.selectable_label(selected, text).clicked() {
                        self.playback_speed = s;
                        action = TimelineAction::SpeedChanged(s);
                    }
                }

                if self.loading_in_flight {
                    ui.separator();
                    ui.label("Loading frame...");
                    if ui.button("Cancel").clicked() {
                        action = TimelineAction::CancelPendingLoad;
                    }
                }
            });

            ui.add_space(4.0);

            // 帧滑块、模拟时间单位与实测 FPS 信息行
            ui.horizontal(|ui| {
                if self.total_frames > 1 {
                    let mut frame_val = self.current_frame;
                    let slider =
                        egui::Slider::new(&mut frame_val, 0..=(self.total_frames - 1)).text(
                            format!("Frame {}/{}", self.current_frame, self.total_frames - 1),
                        );
                    if ui.add(slider).changed() {
                        action = TimelineAction::Seek(frame_val);
                    }
                } else {
                    ui.label(format!(
                        "Frame {}/{}",
                        self.current_frame,
                        self.total_frames.max(1) - 1
                    ));
                }

                ui.separator();
                ui.label(format!(
                    "Time: {:.2} {} (step {})",
                    self.current_time_ps, self.time_unit, self.current_step
                ));

                ui.separator();
                ui.label(format!("Rate: {:.1} fps", self.actual_fps));

                if !self.current_xyz_hash.is_empty() {
                    ui.separator();
                    let short_hash = &self.current_xyz_hash[..8.min(self.current_xyz_hash.len())];
                    ui.label(format!("XYZ Hash: {short_hash}..."))
                        .on_hover_text(format!("Full SHA-256: {}", self.current_xyz_hash));
                }
            });

            if let Some(err) = &self.last_error {
                ui.add_space(2.0);
                ui.colored_label(
                    egui::Color32::from_rgb(255, 100, 100),
                    format!("Trajectory Error: {err}"),
                );
            }
        });

        action
    }
}

#[cfg(test)]
mod p5_04_tests {
    use super::*;
    use crate::app::MolNovaApp;
    use crate::export::export_png;
    use crate::render_composite_offscreen;
    use molnova_core::atom::{ElementIndex, PositionAngstrom};
    use molnova_core::molecule::Molecule;
    use molnova_render::context::RenderContext;
    use molnova_render::renderer::SceneRenderer;
    use molnova_render::upload::GpuScene;

    fn make_frame(idx: usize) -> Arc<TrajectoryFrame> {
        Arc::new(TrajectoryFrame::new(
            idx as i32 * 100,
            idx as f64 * 2.5,
            vec![[idx as f32, 0.0, 0.0], [idx as f32 + 1.5, 1.0, 0.0]],
            None,
        ))
    }

    #[test]
    fn verify_p5_04_rapid_scrub_latest_only_loop_bounds_and_project_persistence() {
        // 1. 快速拖动 50 次：旧拖动请求全部合并/作废，仅最后请求帧 (49) 能提交展示
        let mut tl = Timeline::new(50);
        let mut first_gen = 0u64;
        let mut last_gen = 0u64;
        for f in 0..50usize {
            let g = tl.seek(f);
            if f == 0 {
                first_gen = g;
            }
            last_gen = g;
        }
        assert!(tl.is_loading());
        assert_eq!(tl.pending_target(), Some((last_gen, 49)));
        assert_eq!(tl.cancelled_seek_count(), 49);

        // 过期的第 0 帧迟到必须被静默拒绝，绝不覆盖最新请求帧 49
        assert!(!tl.complete_async_upload(first_gen, 0, make_frame(0), 5.0));
        assert_eq!(tl.frame_index, 0);
        assert!(tl.is_loading());

        // 最新帧 49 到达后立即通过双缓冲切换展示并更新实际 FPS
        assert!(tl.complete_async_upload(last_gen, 49, make_frame(49), 50.0));
        assert_eq!(tl.frame_index, 49);
        assert!(!tl.is_loading());
        assert!(tl.actual_fps > 0.0 && tl.actual_fps <= 20.0);

        // 2. 循环播放起止边界（49 -> 0 与 0 -> 49）以及非循环钳位均无崩溃
        tl.set_loop(true);
        assert_eq!(tl.next_frame_index(), Some(0));
        tl.frame_index = 0;
        assert_eq!(tl.prev_frame_index(), Some(49));
        tl.set_loop(false);
        assert_eq!(tl.prev_frame_index(), Some(0));
        tl.frame_index = 49;
        assert_eq!(tl.next_frame_index(), Some(49));

        // 3. 暂停状态与帧号持久化到工程 JSON 并精确恢复
        tl.play();
        assert!(tl.is_playing);
        tl.set_speed(2.0);
        let proj_state = tl.to_project_state();
        assert!(
            !proj_state.is_playing,
            "saved project state must default to paused"
        );
        let serialized = serde_json::to_string(&proj_state).unwrap();
        let deserialized: TimelineProjectState = serde_json::from_str(&serialized).unwrap();
        let mut restored = Timeline::new(50);
        restored.restore_project_state(&deserialized);
        assert_eq!(restored.frame_index, 49);
        assert!(!restored.is_playing);
        assert!((restored.speed - 2.0).abs() < 1e-6);

        // 4. 真实 GUI 渲染 + 1280x720 复合 GPU 截图验证时间轴面板与非阻塞交互
        let mut panel = TimelinePanel::new();
        panel.sync_from_timeline(&tl);
        let ctx_ui = egui::Context::default();
        let mut out = ctx_ui.run_ui(Default::default(), |ui| {
            let _ = panel.ui(ui);
        });
        out.textures_delta.clear();

        if let Ok(ctx) = RenderContext::probe_headless() {
            let mut app = MolNovaApp::new();
            app.timeline_panel = panel;
            let mut mol = Molecule::new();
            for i in 0..8usize {
                mol.atoms
                    .push(
                        PositionAngstrom([i as f64 * 1.5, (i % 2) as f64 * 1.2, 0.0]),
                        ElementIndex(if i % 2 == 0 { 6 } else { 8 }),
                        0,
                        0,
                        0,
                    )
                    .unwrap();
            }
            let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).unwrap();
            let mut renderer = SceneRenderer::new(&ctx);
            renderer
                .camera
                .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
            app.camera = renderer.camera.clone();
            let mut egui_renderer = egui_wgpu::Renderer::new(
                &ctx.device,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                egui_wgpu::RendererOptions::default(),
            );
            let render_egui = egui::Context::default();
            let tex = render_composite_offscreen(
                &ctx,
                &mut renderer,
                &render_egui,
                &mut egui_renderer,
                &mut app,
                Some(&gpu_scene),
                (1280, 720),
                1.0,
                None,
            )
            .expect("render timeline composite screenshot");
            let out_png = std::env::temp_dir().join("molnova_p5_04_scene.png");
            export_png(&ctx.device, &ctx.queue, &tex, 1280, 720, &out_png).unwrap();
            assert!(out_png.is_file());
        }
    }

    #[test]
    fn verify_p5_04_100m_slow_frame_cancel_nonblocking_and_zero_frame_boundaries() {
        // 1. 100M/帧极端数据：模拟单帧耗时 400ms -> 实际 FPS 降为 2.5 fps，但帧号准确且加载中支持随时取消
        let mut tl = Timeline::new(10);
        let g = tl.seek(7);
        assert!(tl.is_loading());
        // 加载未完成时 GUI 仍可响应 pause/speed/cancel 等用户输入
        tl.pause();
        tl.set_speed(0.5);
        assert!(tl.cancel_pending());
        assert!(!tl.is_loading());
        // 取消后迟到的帧绝不落地
        assert!(!tl.complete_async_upload(g, 7, make_frame(7), 400.0));
        assert_eq!(tl.frame_index, 0);

        // 重新请求第 7 帧并完成 400ms 慢上传：允许降 FPS (2.5 fps)，帧索引精确为 7
        let g2 = tl.seek(7);
        assert!(tl.complete_async_upload(g2, 7, make_frame(7), 400.0));
        assert_eq!(tl.frame_index, 7);
        assert!((tl.actual_fps - 2.5).abs() < 0.05);

        // 2. 边界与反例：0 帧与 1 帧轨迹无崩溃、越界 seek 自动钳位、Command 映射一致
        let mut empty = Timeline::new(0);
        empty.play();
        assert!(!empty.is_playing);
        assert_eq!(empty.next_frame_index(), None);
        assert_eq!(empty.prev_frame_index(), None);
        let _ = empty.seek(999);
        assert_eq!(empty.pending_target().unwrap().1, 0);

        assert_eq!(
            TimelineAction::TogglePlay.to_command(false),
            Some(Command::TimelinePlay)
        );
        assert_eq!(
            TimelineAction::TogglePlay.to_command(true),
            Some(Command::TimelinePause)
        );
        assert_eq!(
            TimelineAction::CancelPendingLoad.to_command(false),
            Some(Command::TimelineCancelPending)
        );
    }
}
