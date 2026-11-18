//! Events — 输入事件分发与 UI / 场景交互隔离
//!
//! 优先将鼠标、键盘、滚轮及触摸事件派发至 egui，
//! 仅在 egui 未消费（wants_pointer_input == false / wants_keyboard_input == false）
//! 时才转发给 3D 相机漫游与原子交互。

use crate::input::{ViewportAction, evaluate_keyboard_shortcut};
use egui_winit::EventResponse;
use molnova_render::camera::Camera;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::window::Window;

/// 输入路由器与鼠标拖拽跟踪器
#[derive(Debug, Default)]
pub struct InputRouter {
    pub mouse_pressed: bool,
    pub middle_pressed: bool,
    pub last_cursor_pos: Option<(f64, f64)>,
    pub shift_pressed: bool,
    pub ctrl_pressed: bool,
    pub scene_bounds: Option<([f32; 3], [f32; 3])>,
}

impl InputRouter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_dragging(&self) -> bool {
        (self.mouse_pressed || self.middle_pressed) && self.last_cursor_pos.is_some()
    }

    pub fn reset(&mut self) {
        self.mouse_pressed = false;
        self.middle_pressed = false;
        self.last_cursor_pos = None;
        self.shift_pressed = false;
        self.ctrl_pressed = false;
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
        let response = egui_state.on_window_event(window, event);

        // 如果 egui 消费了该事件（如点击了按钮、正在聚焦文本输入框或拖拽侧边栏），阻止 3D 相机响应
        if response.consumed
            || egui_ctx.egui_wants_pointer_input()
            || egui_ctx.egui_wants_keyboard_input()
        {
            return response;
        }

        // 3D 视口相机交互
        match event {
            WindowEvent::MouseInput { state, button, .. } => match button {
                MouseButton::Left => {
                    self.mouse_pressed = *state == ElementState::Pressed;
                    if !self.mouse_pressed && !self.middle_pressed {
                        self.last_cursor_pos = None;
                    }
                }
                MouseButton::Middle => {
                    self.middle_pressed = *state == ElementState::Pressed;
                    if !self.mouse_pressed && !self.middle_pressed {
                        self.last_cursor_pos = None;
                    }
                }
                _ => {}
            },
            WindowEvent::CursorMoved { position, .. } => {
                if self.mouse_pressed || self.middle_pressed {
                    if let Some((last_x, last_y)) = self.last_cursor_pos {
                        let dx = (position.x - last_x) as f32;
                        let dy = (position.y - last_y) as f32;
                        if self.middle_pressed || self.shift_pressed {
                            // 平移视口 (Pan)
                            camera.pan(-dx * 0.05, dy * 0.05);
                        } else if self.mouse_pressed {
                            // 轨道旋转 (Orbit)
                            camera.orbit(-dx * 0.01, -dy * 0.01);
                        }
                    }
                    self.last_cursor_pos = Some((position.x, position.y));
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scroll = match delta {
                    MouseScrollDelta::LineDelta(_x, y) => *y,
                    MouseScrollDelta::PixelDelta(pos) => (pos.y as f32) * 0.05,
                };
                camera.zoom(-scroll * 0.1);
            }
            WindowEvent::KeyboardInput {
                event: key_event, ..
            } => {
                if key_event.state == ElementState::Pressed {
                    let action = evaluate_keyboard_shortcut(
                        &key_event.logical_key,
                        self.shift_pressed,
                        self.ctrl_pressed,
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
                        _ => {}
                    }
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.shift_pressed = modifiers.state().shift_key();
                self.ctrl_pressed = modifiers.state().control_key();
            }
            _ => {}
        }

        response
    }
}
