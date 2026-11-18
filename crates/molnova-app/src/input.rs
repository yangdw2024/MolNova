//! Input — 键盘与鼠标按键状态、视口交互快捷键与操作绑定

use winit::event::MouseButton;
use winit::keyboard::{Key, NamedKey};

/// 鼠标拖拽交互模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DragMode {
    #[default]
    None,
    /// 左键轨道旋转
    Orbit,
    /// Shift+左键 或 中键平移
    Pan,
}

/// 键鼠输入状态跟踪器
#[derive(Debug, Default)]
pub struct InputState {
    pub left_mouse: bool,
    pub middle_mouse: bool,
    pub right_mouse: bool,
    pub shift_pressed: bool,
    pub ctrl_pressed: bool,
    pub alt_pressed: bool,
    pub last_pos: Option<(f64, f64)>,
}

impl InputState {
    pub fn new() -> Self {
        Self::default()
    }

    /// 获取当前拖拽模式
    pub fn current_drag_mode(&self) -> DragMode {
        if self.middle_mouse || (self.left_mouse && self.shift_pressed) {
            DragMode::Pan
        } else if self.left_mouse {
            DragMode::Orbit
        } else {
            DragMode::None
        }
    }

    /// 更新鼠标按键状态
    pub fn on_mouse_button(&mut self, button: MouseButton, pressed: bool) {
        match button {
            MouseButton::Left => self.left_mouse = pressed,
            MouseButton::Middle => self.middle_mouse = pressed,
            MouseButton::Right => self.right_mouse = pressed,
            _ => {}
        }
        if !self.left_mouse && !self.middle_mouse {
            self.last_pos = None;
        }
    }

    /// 更新光标坐标并计算偏移量
    pub fn on_cursor_move(&mut self, pos: (f64, f64)) -> Option<(f32, f32)> {
        let delta = self.last_pos.map(|(lx, ly)| {
            let dx = (pos.0 - lx) as f32;
            let dy = (pos.1 - ly) as f32;
            (dx, dy)
        });
        self.last_pos = Some(pos);
        delta
    }

    /// 重置状态
    pub fn reset(&mut self) {
        self.left_mouse = false;
        self.middle_mouse = false;
        self.right_mouse = false;
        self.shift_pressed = false;
        self.ctrl_pressed = false;
        self.alt_pressed = false;
        self.last_pos = None;
    }
}

/// 视口操作动作指令
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewportAction {
    None,
    FitBounds,
    ResetView,
    OpenFile,
}

/// 检查键盘事件是否触发视口快捷键（如 F 聚焦全景，Ctrl+O 打开）
pub fn evaluate_keyboard_shortcut(key: &Key, shift: bool, ctrl: bool) -> ViewportAction {
    let _ = shift;
    match key {
        Key::Character(c) if c.eq_ignore_ascii_case("f") && !ctrl => ViewportAction::FitBounds,
        Key::Character(c) if c.eq_ignore_ascii_case("r") && !ctrl => ViewportAction::ResetView,
        Key::Character(c) if c.eq_ignore_ascii_case("o") && ctrl => ViewportAction::OpenFile,
        Key::Named(NamedKey::F1) => ViewportAction::ResetView,
        _ => ViewportAction::None,
    }
}
