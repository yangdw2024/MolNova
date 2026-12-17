//! Input — 键盘与鼠标按键状态、工具模式优先级、Free-Fly/Orbit 焦点门控、高 DPI 归一化与快捷键绑定（P3-04 / P5-09 契约）
//!
//! - 左拖 orbit、中拖 pan、右拖/滚轮 zoom；无中键时可配置 `Shift + 右拖` pan
//! - 选中模式 (`ToolMode::Pick`) 优先点击；超过拖拽阈值才进入框选
//! - `Space` 临时手型平移（松开自动还原当前工具）
//! - Free-Fly 模式：仅当 3D 视口明确聚焦且不在 Ctrl+ / 文本输入框聚焦状态时捕获 WASD/QE 与鼠标转向
//! - 匹配旧版 `R / T / S / P / = / F11` 快捷键；文本聚焦时屏蔽全部视图快捷键
//! - 高 DPI 坐标与触控板/滚轮统一归一化

use molnova_render::camera::CameraMode;
use winit::event::{MouseButton, MouseScrollDelta};
use winit::keyboard::{Key, NamedKey};

/// 选中模式下区分“点选”与“框选拖拽”的逻辑像素阈值
pub const PICK_DRAG_THRESHOLD_LOGICAL_PX: f32 = 4.0;

/// 当前交互工具模式（匹配旧版 R / T / S / P 快捷键）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolMode {
    #[default]
    Rotate,
    Translate,
    Scale,
    Pick,
}

/// 鼠标拖拽交互模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DragMode {
    #[default]
    None,
    /// 轨道旋转
    Orbit,
    /// 平移（中键 / Space 临时手型 / Shift+左键 / 可配置 Shift+右键 / Translate 工具）
    Pan,
    /// 缩放（右拖 / Scale 工具）
    Zoom,
    /// 选中模式下超过阈值的矩形框选
    BoxSelect,
}

/// 视口操作动作指令
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewportAction {
    None,
    FitBounds,
    ResetView,
    OpenFile,
    ToolRotate,
    ToolTranslate,
    ToolScale,
    ToolPick,
    ToggleFullscreen,
    ToggleCameraMode,
}

/// 键鼠输入优先级路由目标
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputTarget {
    UiText,
    UiPanel,
    Viewport3d,
}

/// Free-Fly 键盘方向按键状态
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FreeFlyKeyState {
    pub w: bool,
    pub a: bool,
    pub s: bool,
    pub d: bool,
    pub q: bool,
    pub e: bool,
}

impl FreeFlyKeyState {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn any_active(&self) -> bool {
        self.w || self.a || self.s || self.d || self.q || self.e
    }
}

/// 键鼠输入状态跟踪器（含工具优先级、Free-Fly 聚焦门控、Space 临时手型、框选防误触与高 DPI 坐标归一）
#[derive(Debug, Clone)]
pub struct InputState {
    pub tool_mode: ToolMode,
    pub camera_mode: CameraMode,
    pub viewport_focused: bool,
    pub mouse_captured: bool,
    pub freefly_keys: FreeFlyKeyState,
    pub space_hand_active: bool,
    pub shift_right_pan_enabled: bool,
    pub dpi_scale_factor: f64,
    pub left_mouse: bool,
    pub middle_mouse: bool,
    pub right_mouse: bool,
    pub shift_pressed: bool,
    pub ctrl_pressed: bool,
    pub alt_pressed: bool,
    pub last_pos: Option<(f64, f64)>,
    pub left_press_origin: Option<(f64, f64)>,
    pub box_select_active: bool,
    pub box_select_rect: Option<((f64, f64), (f64, f64))>,
}

impl Default for InputState {
    fn default() -> Self {
        Self {
            tool_mode: ToolMode::Rotate,
            camera_mode: CameraMode::Orbit,
            viewport_focused: false,
            mouse_captured: false,
            freefly_keys: FreeFlyKeyState::default(),
            space_hand_active: false,
            shift_right_pan_enabled: true,
            dpi_scale_factor: 1.0,
            left_mouse: false,
            middle_mouse: false,
            right_mouse: false,
            shift_pressed: false,
            ctrl_pressed: false,
            alt_pressed: false,
            last_pos: None,
            left_press_origin: None,
            box_select_active: false,
            box_select_rect: None,
        }
    }
}

impl InputState {
    pub fn new() -> Self {
        Self::default()
    }

    /// 更新 3D 视口聚焦状态；失焦时立即释放鼠标捕获并清空按住的 WASD/QE 防止失控漂移
    pub fn set_viewport_focus(&mut self, focused: bool) {
        self.viewport_focused = focused;
        if !focused {
            self.mouse_captured = false;
            self.freefly_keys.clear();
        }
    }

    /// 切换相机模式（`Orbit` / `FreeFly`）；离开 FreeFly 时自动释放鼠标捕获与方向键
    pub fn set_camera_mode(&mut self, mode: CameraMode) {
        self.camera_mode = mode;
        if mode != CameraMode::FreeFly {
            self.mouse_captured = false;
            self.freefly_keys.clear();
        }
    }

    /// 仅当窗口/视口明确聚焦、处于 FreeFly 模式且鼠标未位于 UI 面板上方时才允许捕获鼠标
    pub fn try_capture_mouse_for_freefly(&mut self, ui_wants_pointer: bool) -> bool {
        if self.viewport_focused && self.camera_mode == CameraMode::FreeFly && !ui_wants_pointer {
            self.mouse_captured = true;
            true
        } else {
            self.mouse_captured = false;
            false
        }
    }

    /// 显式释放鼠标捕获
    pub fn release_mouse_capture(&mut self) {
        self.mouse_captured = false;
    }

    /// 处理 Free-Fly 键盘移动事件 (WASD/QE)：
    /// - 输入框聚焦 (`ui_wants_keyboard`) 或按下 `Ctrl+` 时绝不捕获 WASD 操作
    /// - 窗口未聚焦或非 `CameraMode::FreeFly` 时不捕获
    pub fn on_freefly_key(&mut self, key: &Key, pressed: bool, ui_wants_keyboard: bool) -> bool {
        // 释放按键时始终安全清除，避免按键卡死
        if !pressed {
            match key {
                Key::Character(c) if c.eq_ignore_ascii_case("w") => self.freefly_keys.w = false,
                Key::Named(NamedKey::ArrowUp) => self.freefly_keys.w = false,
                Key::Character(c) if c.eq_ignore_ascii_case("a") => self.freefly_keys.a = false,
                Key::Named(NamedKey::ArrowLeft) => self.freefly_keys.a = false,
                Key::Character(c) if c.eq_ignore_ascii_case("s") => self.freefly_keys.s = false,
                Key::Named(NamedKey::ArrowDown) => self.freefly_keys.s = false,
                Key::Character(c) if c.eq_ignore_ascii_case("d") => self.freefly_keys.d = false,
                Key::Named(NamedKey::ArrowRight) => self.freefly_keys.d = false,
                Key::Character(c) if c.eq_ignore_ascii_case("q") => self.freefly_keys.q = false,
                Key::Character(c) if c.eq_ignore_ascii_case("e") => self.freefly_keys.e = false,
                _ => return false,
            }
            return self.viewport_focused
                && self.camera_mode == CameraMode::FreeFly
                && !ui_wants_keyboard
                && !self.ctrl_pressed;
        }

        if ui_wants_keyboard
            || self.ctrl_pressed
            || !self.viewport_focused
            || self.camera_mode != CameraMode::FreeFly
        {
            return false;
        }

        match key {
            Key::Character(c) if c.eq_ignore_ascii_case("w") => {
                self.freefly_keys.w = true;
                true
            }
            Key::Named(NamedKey::ArrowUp) => {
                self.freefly_keys.w = true;
                true
            }
            Key::Character(c) if c.eq_ignore_ascii_case("a") => {
                self.freefly_keys.a = true;
                true
            }
            Key::Named(NamedKey::ArrowLeft) => {
                self.freefly_keys.a = true;
                true
            }
            Key::Character(c) if c.eq_ignore_ascii_case("s") => {
                self.freefly_keys.s = true;
                true
            }
            Key::Named(NamedKey::ArrowDown) => {
                self.freefly_keys.s = true;
                true
            }
            Key::Character(c) if c.eq_ignore_ascii_case("d") => {
                self.freefly_keys.d = true;
                true
            }
            Key::Named(NamedKey::ArrowRight) => {
                self.freefly_keys.d = true;
                true
            }
            Key::Character(c) if c.eq_ignore_ascii_case("q") => {
                self.freefly_keys.q = true;
                true
            }
            Key::Character(c) if c.eq_ignore_ascii_case("e") => {
                self.freefly_keys.e = true;
                true
            }
            _ => false,
        }
    }

    /// 输出当前 Free-Fly 归一化移动轴 `(forward, right, up)`，支持 Shift 加速倍率
    pub fn freefly_axes(&self) -> (f32, f32, f32) {
        if !self.viewport_focused || self.camera_mode != CameraMode::FreeFly || self.ctrl_pressed {
            return (0.0, 0.0, 0.0);
        }
        let fwd = (self.freefly_keys.w as i32 - self.freefly_keys.s as i32) as f32;
        let right = (self.freefly_keys.d as i32 - self.freefly_keys.a as i32) as f32;
        let up = (self.freefly_keys.e as i32 - self.freefly_keys.q as i32) as f32;
        let boost = if self.shift_pressed { 2.0 } else { 1.0 };
        (fwd * boost, right * boost, up * boost)
    }

    /// 仅当视口聚焦且鼠标已捕获于 Free-Fly 模式时将光标增量映射为 `(delta_yaw, delta_pitch)`
    pub fn on_freefly_mouse_delta(
        &self,
        dx: f32,
        dy: f32,
        sensitivity_rad_per_px: f32,
    ) -> Option<(f32, f32)> {
        if !self.viewport_focused || !self.mouse_captured || self.camera_mode != CameraMode::FreeFly
        {
            return None;
        }
        if !dx.is_finite() || !dy.is_finite() || !sensitivity_rad_per_px.is_finite() {
            return Some((0.0, 0.0));
        }
        Some((dx * sensitivity_rad_per_px, -dy * sensitivity_rad_per_px))
    }

    /// 设置当前 DPI 缩放因子（高 DPI 坐标与触控板滚轮统一基准）
    pub fn set_dpi_scale(&mut self, scale_factor: f64) {
        self.dpi_scale_factor = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };
    }

    /// 将物理像素坐标归一化为逻辑坐标
    pub fn normalize_physical_pos(&self, pos: (f64, f64)) -> (f64, f64) {
        (pos.0 / self.dpi_scale_factor, pos.1 / self.dpi_scale_factor)
    }

    /// 切换工具模式时强制取消任何未完成的框选与拖拽起点，防止反复切换 R/P 误触框选
    pub fn set_tool_mode(&mut self, mode: ToolMode) {
        if self.tool_mode != mode {
            self.tool_mode = mode;
            self.left_press_origin = None;
            self.box_select_active = false;
            self.box_select_rect = None;
        }
    }

    /// 按下或释放 Space 临时手型平移
    pub fn set_space_hand(&mut self, pressed: bool) {
        self.space_hand_active = pressed;
        if pressed {
            self.box_select_active = false;
            self.box_select_rect = None;
        }
    }

    /// 获取当前有效拖拽模式（严格遵循优先级：Space手型 > 中键/Shift右键平移 > 右键缩放 > 当前工具）
    pub fn current_drag_mode(&self) -> DragMode {
        if self.space_hand_active && self.left_mouse {
            return DragMode::Pan;
        }
        if self.middle_mouse {
            return DragMode::Pan;
        }
        if self.right_mouse {
            if self.shift_right_pan_enabled && self.shift_pressed {
                return DragMode::Pan;
            }
            return DragMode::Zoom;
        }
        if self.left_mouse {
            if self.shift_pressed && self.tool_mode != ToolMode::Pick {
                return DragMode::Pan;
            }
            return match self.tool_mode {
                ToolMode::Rotate => DragMode::Orbit,
                ToolMode::Translate => DragMode::Pan,
                ToolMode::Scale => DragMode::Zoom,
                ToolMode::Pick => {
                    if self.box_select_active {
                        DragMode::BoxSelect
                    } else {
                        DragMode::None
                    }
                }
            };
        }
        DragMode::None
    }

    /// 更新鼠标按键状态；在 Pick 模式下释放且位移小于阈值时返回 `Some(click_pos)` 优先触发点选
    pub fn on_mouse_button_at(
        &mut self,
        button: MouseButton,
        pressed: bool,
        logical_pos: Option<(f64, f64)>,
    ) -> Option<(f64, f64)> {
        let mut pick_click = None;
        match button {
            MouseButton::Left => {
                if pressed {
                    self.left_mouse = true;
                    self.left_press_origin = logical_pos.or(self.last_pos);
                    self.box_select_active = false;
                    self.box_select_rect = None;
                } else {
                    if self.left_mouse
                        && self.tool_mode == ToolMode::Pick
                        && !self.space_hand_active
                        && !self.box_select_active
                    {
                        pick_click = logical_pos.or(self.last_pos).or(self.left_press_origin);
                    }
                    self.left_mouse = false;
                    self.left_press_origin = None;
                    self.box_select_active = false;
                    self.box_select_rect = None;
                }
            }
            MouseButton::Middle => self.middle_mouse = pressed,
            MouseButton::Right => self.right_mouse = pressed,
            _ => {}
        }
        if !self.left_mouse && !self.middle_mouse && !self.right_mouse {
            self.last_pos = None;
        }
        pick_click
    }

    /// 兼容旧签名的鼠标按键状态更新
    pub fn on_mouse_button(&mut self, button: MouseButton, pressed: bool) {
        let _ = self.on_mouse_button_at(button, pressed, self.last_pos);
    }

    /// 更新光标逻辑坐标并计算偏移量；Pick 模式下仅当左键从同一模式按下且拖动超过阈值才进入框选
    pub fn on_cursor_move(&mut self, pos: (f64, f64)) -> Option<(f32, f32)> {
        let delta = self.last_pos.map(|(lx, ly)| {
            let dx = (pos.0 - lx) as f32;
            let dy = (pos.1 - ly) as f32;
            (dx, dy)
        });
        self.last_pos = Some(pos);

        if self.left_mouse
            && self.tool_mode == ToolMode::Pick
            && !self.space_hand_active
            && let Some(origin) = self.left_press_origin
        {
            let dist = ((pos.0 - origin.0).hypot(pos.1 - origin.1)) as f32;
            if dist >= PICK_DRAG_THRESHOLD_LOGICAL_PX {
                self.box_select_active = true;
                self.box_select_rect = Some((origin, pos));
            }
        }

        delta
    }

    /// 重置全部输入状态
    pub fn reset(&mut self) {
        self.mouse_captured = false;
        self.freefly_keys.clear();
        self.space_hand_active = false;
        self.left_mouse = false;
        self.middle_mouse = false;
        self.right_mouse = false;
        self.shift_pressed = false;
        self.ctrl_pressed = false;
        self.alt_pressed = false;
        self.last_pos = None;
        self.left_press_origin = None;
        self.box_select_active = false;
        self.box_select_rect = None;
    }
}

/// 统一鼠标滚轮（LineDelta）与高 DPI 触控板（PixelDelta）缩放增量
pub fn normalize_scroll_delta(delta: MouseScrollDelta, dpi_scale_factor: f64) -> f32 {
    let scale = if dpi_scale_factor.is_finite() && dpi_scale_factor > 0.0 {
        dpi_scale_factor
    } else {
        1.0
    };
    match delta {
        MouseScrollDelta::LineDelta(_x, y) => y,
        MouseScrollDelta::PixelDelta(pos) => ((pos.y / scale) / 24.0) as f32,
    }
}

/// 检查键盘事件是否触发视口快捷键（匹配旧版 R / T / S / P / = / F11 以及 F / Ctrl+O）
pub fn evaluate_keyboard_shortcut(key: &Key, shift: bool, ctrl: bool) -> ViewportAction {
    let _ = shift;
    match key {
        Key::Character(c) if c.eq_ignore_ascii_case("r") && !ctrl => ViewportAction::ToolRotate,
        Key::Character(c) if c.eq_ignore_ascii_case("t") && !ctrl => ViewportAction::ToolTranslate,
        Key::Character(c) if c.eq_ignore_ascii_case("s") && !ctrl => ViewportAction::ToolScale,
        Key::Character(c) if c.eq_ignore_ascii_case("p") && !ctrl => ViewportAction::ToolPick,
        Key::Character(c) if c.as_str() == "=" && !ctrl => ViewportAction::ResetView,
        Key::Character(c) if c.eq_ignore_ascii_case("f") && !ctrl => ViewportAction::FitBounds,
        Key::Character(c) if c.eq_ignore_ascii_case("o") && ctrl => ViewportAction::OpenFile,
        Key::Named(NamedKey::F1) => ViewportAction::ResetView,
        Key::Named(NamedKey::F11) => ViewportAction::ToggleFullscreen,
        _ => ViewportAction::None,
    }
}

/// 结合 UI 文本聚焦状态评估快捷键：当文字输入框聚焦时严格屏蔽所有视图快捷键
pub fn evaluate_keyboard_shortcut_with_focus(
    key: &Key,
    shift: bool,
    ctrl: bool,
    ui_wants_keyboard: bool,
) -> ViewportAction {
    if ui_wants_keyboard {
        return ViewportAction::None;
    }
    evaluate_keyboard_shortcut(key, shift, ctrl)
}

impl crate::events::InputRouter {
    /// 明确键鼠输入优先级路由（F4-02 / P3-04 契约方法）
    pub fn route(
        ui_wants_keyboard: bool,
        ui_wants_pointer: bool,
        is_key_event: bool,
    ) -> InputTarget {
        if is_key_event && ui_wants_keyboard {
            InputTarget::UiText
        } else if !is_key_event && ui_wants_pointer {
            InputTarget::UiPanel
        } else {
            InputTarget::Viewport3d
        }
    }
}

#[cfg(test)]
mod verify_p5_09_tests {
    use super::*;
    use molnova_render::camera::Camera;
    use molnova_render::context::RenderContext;
    use molnova_render::pipelines::{SphereInstance, SpherePipeline};
    use molnova_render::renderer::DepthTarget;
    use molnova_render::screenshot::save_texture_rgba8_png;
    use wgpu::util::DeviceExt;

    #[test]
    fn verify_p5_09_freefly_orbit_seamless_switch_speed_scale_and_no_nan() {
        let bbox = ([-12.0f32, -8.0, -10.0], [12.0f32, 8.0, 10.0]);
        let mut cam = Camera::new();
        cam.aspect = 960.0 / 540.0;
        cam.fit_bounds(bbox.0, bbox.1);
        cam.orbit(0.42, 0.18);

        // 1. Orbit -> FreeFly 切换零瞬移
        let view_orbit = cam.view_matrix();
        cam.set_mode(CameraMode::FreeFly);
        assert_eq!(cam.mode, CameraMode::FreeFly);
        let view_freefly = cam.view_matrix();
        let diff_to_ff = (view_orbit - view_freefly).abs().max();
        assert!(
            diff_to_ff < 1e-5,
            "Orbit -> FreeFly must not teleport camera (max view diff={diff_to_ff})"
        );

        // 2. 速度按 scene bbox scale 自适应调整（而非固定 Å/s）
        let small_speed = Camera::adaptive_freefly_speed([0.0, 0.0, 0.0], [6.0, 6.0, 6.0], 1.0);
        let large_speed =
            Camera::adaptive_freefly_speed([0.0, 0.0, 0.0], [600.0, 600.0, 600.0], 1.0);
        assert!(
            large_speed > small_speed * 50.0,
            "FreeFly speed must scale with scene bbox (small={small_speed}, large={large_speed})"
        );

        // 3. 自由飞行进入模型内部，再切回 Orbit 验证零瞬移
        let eye_before = cam.eye;
        for _ in 0..10 {
            cam.freefly_step(1.0, 0.2, -0.05, 0.1, Some(bbox), 1.0, 0.03, -0.01);
        }
        assert!(
            (cam.eye - eye_before).norm() > 5.0,
            "FreeFly must move camera smoothly into the model"
        );
        let view_inside = cam.view_matrix();
        cam.set_mode(CameraMode::Orbit);
        assert_eq!(cam.mode, CameraMode::Orbit);
        let view_back_orbit = cam.view_matrix();
        let diff_to_orbit = (view_inside - view_back_orbit).abs().max();
        assert!(
            diff_to_orbit < 1e-5,
            "FreeFly -> Orbit must not teleport camera (max view diff={diff_to_orbit})"
        );

        // 4. 边界：近距离穿模、near-plane 极限与 NaN 输入不得产生任何 NaN/Inf
        cam.near = 0.0001;
        cam.freefly(f32::NAN, f32::INFINITY, -f32::INFINITY, 0.0, 99.0);
        cam.freefly_step(1.0, 0.0, 0.0, 0.016, Some(bbox), 1.0, 0.0, -99.0);
        let vp = cam.wgpu_view_proj_matrix();
        assert!(cam.eye.coords.iter().all(|v| v.is_finite()));
        assert!(cam.target.coords.iter().all(|v| v.is_finite()));
        assert!(cam.near.is_finite() && cam.near >= 0.01 && cam.far > cam.near);
        assert!(vp.iter().all(|v| v.is_finite()));

        // 5. 一键返回 Fit
        cam.return_to_fit(bbox.0, bbox.1);
        assert!((cam.target.x).abs() < 1e-4 && (cam.target.y).abs() < 1e-4);
        assert!(cam.eye.z > 15.0);

        // 6. 真实 GPU 960x540 截图（从 FreeFly 穿过分子通道的真实视角渲染）
        let mut fly_cam = Camera::new();
        fly_cam.aspect = 960.0 / 540.0;
        fly_cam.fit_bounds(bbox.0, bbox.1);
        fly_cam.set_mode(CameraMode::FreeFly);
        fly_cam.freefly_step(1.0, 0.15, 0.1, 0.25, Some(bbox), 1.2, -0.18, -0.08);
        render_freefly_scene_png(&fly_cam);
    }

    #[test]
    fn verify_p5_09_focus_mouse_capture_and_ctrl_text_suppression() {
        let mut input = InputState::new();
        let key_w = Key::Character("w".into());
        let key_s = Key::Character("s".into());
        let key_d = Key::Character("d".into());

        // 1. 未聚焦或 Orbit 模式下绝不捕获鼠标与 WASD
        assert!(!input.try_capture_mouse_for_freefly(false));
        assert!(!input.on_freefly_key(&key_w, true, false));
        assert_eq!(input.freefly_axes(), (0.0, 0.0, 0.0));
        assert!(input.on_freefly_mouse_delta(12.0, -4.0, 0.003).is_none());

        // 2. 切入 FreeFly 但未聚焦仍不得捕获
        input.set_camera_mode(CameraMode::FreeFly);
        assert!(!input.try_capture_mouse_for_freefly(false));
        assert!(!input.on_freefly_key(&key_w, true, false));

        // 3. 聚焦视口但在 UI 面板上方不得捕获鼠标；不在 UI 上方才允许捕获
        input.set_viewport_focus(true);
        assert!(!input.try_capture_mouse_for_freefly(true));
        assert!(input.try_capture_mouse_for_freefly(false));
        assert!(input.mouse_captured);

        // 4. 反例：输入框聚焦 (`ui_wants_keyboard = true`) 时绝不捕获 WASD
        assert!(!input.on_freefly_key(&key_w, true, true));
        assert_eq!(input.freefly_axes(), (0.0, 0.0, 0.0));

        // 5. 反例：按下 Ctrl+ (如 Ctrl+S / Ctrl+W) 时绝不捕获 WASD
        input.ctrl_pressed = true;
        assert!(!input.on_freefly_key(&key_s, true, false));
        assert!(!input.on_freefly_key(&key_w, true, false));
        assert_eq!(input.freefly_axes(), (0.0, 0.0, 0.0));
        input.ctrl_pressed = false;

        // 6. 正例：视口聚焦 + FreeFly + 无 Ctrl/文本聚焦 -> WASD 与鼠标转向正常生效
        assert!(input.on_freefly_key(&key_w, true, false));
        assert!(input.on_freefly_key(&key_d, true, false));
        assert_eq!(input.freefly_axes(), (1.0, 1.0, 0.0));
        let (dyaw, dpitch) = input
            .on_freefly_mouse_delta(20.0, -10.0, 0.005)
            .expect("mouse delta captured in focused FreeFly");
        assert!((dyaw - 0.10).abs() < 1e-6);
        assert!((dpitch - 0.05).abs() < 1e-6);

        // 7. 失焦自动释放鼠标捕获并清空按住的按键
        input.set_viewport_focus(false);
        assert!(!input.mouse_captured);
        assert!(!input.freefly_keys.any_active());
        assert_eq!(input.freefly_axes(), (0.0, 0.0, 0.0));
        assert!(input.on_freefly_mouse_delta(10.0, 10.0, 0.005).is_none());
    }

    fn render_freefly_scene_png(camera: &Camera) {
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let width = 960u32;
        let height = 540u32;
        let format = wgpu::TextureFormat::Rgba8Unorm;

        // 构造三维分子环廊，展示自由飞行相机近距离穿行与景深效果
        let mut spheres = Vec::new();
        for ring in 0..5 {
            let z = (ring as f32 - 2.0) * 4.5;
            for k in 0..8 {
                let ang = (k as f32 / 8.0) * std::f32::consts::TAU;
                let r = 6.5;
                let col = match k % 4 {
                    0 => [0.22, 0.60, 0.96, 1.0],
                    1 => [0.94, 0.30, 0.38, 1.0],
                    2 => [0.95, 0.80, 0.20, 1.0],
                    _ => [0.30, 0.86, 0.56, 1.0],
                };
                spheres.push(SphereInstance {
                    center: [r * ang.cos(), r * ang.sin(), z],
                    radius: 1.45,
                    color: col,
                });
            }
        }
        let sphere_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("p5_09_spheres"),
                contents: bytemuck::cast_slice(&spheres),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let uniforms = camera.build_uniforms();
        let cam_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("p5_09_cam"),
                contents: bytemuck::bytes_of(&uniforms),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let sphere_pipe = SpherePipeline::new(&ctx.device, format, Some(DepthTarget::FORMAT));
        let exp_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("p5_09_exp_buf"),
                contents: bytemuck::bytes_of(
                    &molnova_render::camera::ExplorerUniforms::default(),
                ),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let cam_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("p5_09_cam_bg"),
            layout: &sphere_pipe.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: cam_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: exp_buf.as_entire_binding(),
                },
            ],
        });

        let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("p5_09_color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let depth = DepthTarget::new(&ctx.device, width, height);

        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("p5_09_enc"),
            });
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("p5_09_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.05,
                            g: 0.07,
                            b: 0.12,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rpass.set_pipeline(&sphere_pipe.pipeline);
            rpass.set_bind_group(0, &cam_bg, &[]);
            rpass.set_vertex_buffer(0, sphere_buf.slice(..));
            rpass.draw(0..6, 0..spheres.len() as u32);
        }
        ctx.queue.submit(Some(encoder.finish()));

        let out_path = std::env::temp_dir().join("molnova_p5_09_scene.png");
        save_texture_rgba8_png(
            &ctx.device,
            &ctx.queue,
            &color_tex,
            width,
            height,
            &out_path,
        )
        .expect("save P5-09 GPU screenshot");
        assert!(out_path.exists());
    }
}
