//! Events — 输入事件分发与 UI / 场景交互隔离（P3-04 契约）
//!
//! 优先将鼠标、键盘、滚轮及触摸事件派发至 egui，
//! 仅在 egui 未消费（wants_pointer_input == false / wants_keyboard_input == false）
//! 时才转发给 3D 相机漫游、工具优先级与原子交互。

use crate::input::{
    DragMode, InputState, InputTarget, ToolMode, ViewportAction,
    evaluate_keyboard_shortcut_with_focus, normalize_scroll_delta,
};
use egui_winit::EventResponse;
use molnova_render::camera::Camera;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::keyboard::{Key, NamedKey};
use winit::window::Window;

/// 输入路由器与鼠标拖拽/工具状态跟踪器
#[derive(Debug, Default)]
pub struct InputRouter {
    pub mouse_pressed: bool,
    pub middle_pressed: bool,
    pub right_pressed: bool,
    pub last_cursor_pos: Option<(f64, f64)>,
    pub shift_pressed: bool,
    pub ctrl_pressed: bool,
    pub scene_bounds: Option<([f32; 3], [f32; 3])>,
    pub state: InputState,
    pub fullscreen_requested: bool,
    pub explorer_active: bool,
    pub pending_freefly_look: (f32, f32),
    pub pending_freefly_dolly: f32,
    pub last_pick_click: Option<(f64, f64)>,
}

impl InputRouter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_dragging(&self) -> bool {
        (self.mouse_pressed || self.middle_pressed || self.right_pressed)
            && self.last_cursor_pos.is_some()
    }

    pub fn reset(&mut self) {
        self.mouse_pressed = false;
        self.middle_pressed = false;
        self.right_pressed = false;
        self.last_cursor_pos = None;
        self.shift_pressed = false;
        self.ctrl_pressed = false;
        self.fullscreen_requested = false;
        self.last_pick_click = None;
        self.state.reset();
    }

    /// 供无头测试与窗口循环共享的快捷键分发逻辑（严格遵守文本聚焦屏蔽）
    pub fn handle_key_press(
        &mut self,
        key: &Key,
        pressed: bool,
        ui_wants_keyboard: bool,
        camera: &mut Camera,
    ) -> ViewportAction {
        if Self::route(ui_wants_keyboard, false, true) == InputTarget::UiText {
            return ViewportAction::None;
        }
        if matches!(key, Key::Named(NamedKey::Space)) {
            self.state.set_space_hand(pressed);
            return ViewportAction::None;
        }
        // Always route WASD / Q / E / Arrow keys to FreeFly state on BOTH key-down and key-up.
        if self.state.on_freefly_key(key, pressed, ui_wants_keyboard) {
            return ViewportAction::None;
        }
        if !pressed {
            return ViewportAction::None;
        }
        let action = evaluate_keyboard_shortcut_with_focus(
            key,
            self.shift_pressed,
            self.ctrl_pressed,
            ui_wants_keyboard,
        );
        match action {
            ViewportAction::FitBounds => {
                if let Some((min, max)) = self.scene_bounds {
                    camera.fit_bounds(min, max);
                }
            }
            ViewportAction::ResetView => {
                *camera = Camera::new();
            }
            ViewportAction::ToolRotate => self.state.set_tool_mode(ToolMode::Rotate),
            ViewportAction::ToolTranslate => self.state.set_tool_mode(ToolMode::Translate),
            ViewportAction::ToolScale => self.state.set_tool_mode(ToolMode::Scale),
            ViewportAction::ToolPick => self.state.set_tool_mode(ToolMode::Pick),
            ViewportAction::ToggleFullscreen => {
                self.fullscreen_requested = !self.fullscreen_requested;
            }
            ViewportAction::ToggleCameraMode => {
                let next = if camera.mode == molnova_render::camera::CameraMode::FreeFly {
                    molnova_render::camera::CameraMode::Orbit
                } else {
                    molnova_render::camera::CameraMode::FreeFly
                };
                camera.set_mode(next);
                self.state.set_camera_mode(next);
            }
            ViewportAction::OpenFile | ViewportAction::None => {}
        }
        action
    }

    /// 供无头测试与窗口循环共享的指针拖拽分发逻辑（严格遵守面板聚焦屏蔽与高 DPI 归一化）
    pub fn handle_pointer_move(
        &mut self,
        physical_pos: (f64, f64),
        ui_wants_pointer: bool,
        camera: &mut Camera,
    ) -> DragMode {
        if Self::route(false, ui_wants_pointer, false) == InputTarget::UiPanel {
            return DragMode::None;
        }
        let logical = self.state.normalize_physical_pos(physical_pos);
        self.last_cursor_pos = Some(logical);
        let Some((dx, dy)) = self.state.on_cursor_move(logical) else {
            return DragMode::None;
        };
        // Explorer / FreeFly isolation: never run Orbit/Pan/Zoom drag while Explorer is active!
        if self.explorer_active || self.state.camera_mode == molnova_render::camera::CameraMode::FreeFly {
            if self.state.right_mouse && dx.is_finite() && dy.is_finite() {
                self.pending_freefly_look.0 += dx;
                self.pending_freefly_look.1 += dy;
            }
            return DragMode::None;
        }
        let mode = self.state.current_drag_mode();
        match mode {
            DragMode::Orbit => camera.orbit(-dx * 0.008, -dy * 0.008),
            DragMode::Pan => {
                let dist = (camera.eye - camera.target).norm().max(1.0);
                let pan_scale = dist * 0.0018;
                camera.pan(-dx * pan_scale, dy * pan_scale);
            }
            DragMode::Zoom => camera.zoom(dy * 0.008),
            DragMode::BoxSelect | DragMode::None => {}
        }
        mode
    }

    /// 供无头测试与窗口循环共享的滚轮/触控板缩放逻辑
    pub fn handle_scroll(
        &mut self,
        delta: MouseScrollDelta,
        ui_wants_pointer: bool,
        camera: &mut Camera,
    ) -> bool {
        if Self::route(false, ui_wants_pointer, false) == InputTarget::UiPanel {
            return false;
        }
        let scroll = normalize_scroll_delta(delta, self.state.dpi_scale_factor);
        if self.explorer_active || self.state.camera_mode == molnova_render::camera::CameraMode::FreeFly {
            // Fixed-scale clamped dolly step (never multiplies by large Orbit target distance).
            let step = scroll.clamp(-3.0, 3.0) * 1.25;
            if step.is_finite() {
                self.pending_freefly_dolly = (self.pending_freefly_dolly + step).clamp(-6.0, 6.0);
            }
            return true;
        }
        camera.zoom(-scroll * 0.1);
        true
    }

    /// 处理来自 winit 的窗口事件：先交由 egui 处理，未消费时再派发至 3D 摄像机
    pub fn handle_window_event(
        &mut self,
        window: &Window,
        event: &WindowEvent,
        egui_state: &mut egui_winit::State,
        egui_ctx: &egui::Context,
        camera: &mut Camera,
    ) -> EventResponse {
        self.state.set_dpi_scale(window.scale_factor());
        let response = egui_state.on_window_event(window, event);

        let ui_wants_pointer = response.consumed || egui_ctx.egui_wants_pointer_input();
        let ui_wants_keyboard = response.consumed || egui_ctx.egui_wants_keyboard_input();

        // 3D 视口相机交互
        match event {
            WindowEvent::MouseInput { state, button, .. } => {
                if ui_wants_pointer {
                    return response;
                }
                let pressed = *state == ElementState::Pressed;
                match button {
                    MouseButton::Left => self.mouse_pressed = pressed,
                    MouseButton::Middle => self.middle_pressed = pressed,
                    MouseButton::Right => self.right_pressed = pressed,
                    _ => {}
                }
                if let Some(click) =
                    self.state
                        .on_mouse_button_at(*button, pressed, self.last_cursor_pos)
                {
                    self.last_pick_click = Some(click);
                }
                if !self.mouse_pressed && !self.middle_pressed && !self.right_pressed {
                    self.last_cursor_pos = None;
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let _ =
                    self.handle_pointer_move((position.x, position.y), ui_wants_pointer, camera);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let _ = self.handle_scroll(*delta, ui_wants_pointer, camera);
            }
            WindowEvent::KeyboardInput {
                event: key_event, ..
            } => {
                let pressed = key_event.state == ElementState::Pressed;
                let _ = self.handle_key_press(
                    &key_event.logical_key,
                    pressed,
                    ui_wants_keyboard,
                    camera,
                );
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.shift_pressed = modifiers.state().shift_key();
                self.ctrl_pressed = modifiers.state().control_key();
                self.state.shift_pressed = self.shift_pressed;
                self.state.ctrl_pressed = self.ctrl_pressed;
                self.state.alt_pressed = modifiers.state().alt_key();
            }
            _ => {}
        }

        response
    }
}
