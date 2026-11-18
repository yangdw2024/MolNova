//! Timeline Panel — 轨迹播放控制与时间轴面板
//!
//! 满足 F6-01 规范契约：
//! - `TimelinePanel::ui`
//! - 支持播放/暂停/逐帧步进/循环/速率控制/帧滑块/时间与 XYZ 哈希指示

use molnova_science::trajectory::TrajectoryCache;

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
}

/// 轨迹时间轴面板（F6-01 契约结构）
#[derive(Debug, Clone)]
pub struct TimelinePanel {
    pub open: bool,
    pub current_frame: usize,
    pub total_frames: usize,
    pub is_playing: bool,
    pub playback_speed: f32,
    pub loop_playback: bool,
    pub current_time_ps: f64,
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
        if let Some(frame) = cache.current_frame() {
            self.current_time_ps = frame.time_ps;
            self.current_step = frame.step;
            self.current_xyz_hash = frame.compute_xyz_hash();
        }
    }

    /// 渲染时间轴控制面板（F6-01 契约函数）
    pub fn ui(&mut self, ui: &mut egui::Ui) -> TimelineAction {
        let mut action = TimelineAction::None;

        ui.vertical(|ui| {
            // 控制按钮行
            ui.horizontal(|ui| {
                // 第一帧按钮
                if ui
                    .button("|<")
                    .on_hover_text("Jump to First Frame (0)")
                    .clicked()
                {
                    action = TimelineAction::FirstFrame;
                }

                // 上一帧按钮
                if ui.button("<").on_hover_text("Step Backward").clicked() {
                    action = TimelineAction::StepBackward;
                }

                // 播放 / 暂停切换
                let play_icon = if self.is_playing {
                    "Pause ||"
                } else {
                    "Play >"
                };
                if ui.button(play_icon).clicked() {
                    action = TimelineAction::TogglePlay;
                }

                // 下一帧按钮
                if ui.button(">").on_hover_text("Step Forward").clicked() {
                    action = TimelineAction::StepForward;
                }

                // 最后一帧按钮
                if ui
                    .button(">|")
                    .on_hover_text("Jump to Last Frame")
                    .clicked()
                {
                    action = TimelineAction::LastFrame;
                }

                ui.separator();

                // 循环播放
                let mut loop_val = self.loop_playback;
                if ui.checkbox(&mut loop_val, "Loop").changed() {
                    self.loop_playback = loop_val;
                    action = TimelineAction::LoopChanged(loop_val);
                }

                ui.separator();

                // 播放速度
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
            });

            ui.add_space(4.0);

            // 帧滑块与状态信息行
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
                    "Time: {:.2} ps (step {})",
                    self.current_time_ps, self.current_step
                ));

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
