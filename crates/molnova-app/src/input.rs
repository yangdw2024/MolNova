//! Input — 键盘与鼠标按键状态、工具模式优先级、高 DPI 归一化与快捷键绑定（P3-04 契约）
//!
//! - 左拖 orbit、中拖 pan、右拖/滚轮 zoom；无中键时可配置 `Shift + 右拖` pan
//! - 选中模式 (`ToolMode::Pick`) 优先点击；超过拖拽阈值才进入框选
//! - `Space` 临时手型平移（松开自动还原当前工具）
//! - 匹配旧版 `R / T / S / P / = / F11` 快捷键；文本聚焦时屏蔽全部视图快捷键
//! - 高 DPI 坐标与触控板/滚轮统一归一化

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
}

/// 键鼠输入优先级路由目标
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputTarget {
    UiText,
    UiPanel,
    Viewport3d,
}

/// 键鼠输入状态跟踪器（含工具优先级、Space 临时手型、框选防误触与高 DPI 坐标归一）
#[derive(Debug, Clone)]
pub struct InputState {
    pub tool_mode: ToolMode,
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
        // 统一将逻辑像素增量换算到与滚轮档位可比的缩放灵敏度（约 24 logical px = 1 line）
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
    ///
    /// - UI 文本输入框获取焦点时，键盘事件绝不触发 3D 相机快捷键
    /// - 鼠标位于 UI 面板上方或被 UI 捕获时，绝不旋转/缩放 3D 模型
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
