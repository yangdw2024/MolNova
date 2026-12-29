//! Desktop-only non-blocking gamepad input powered by `gilrs` (pure Rust).
//! Zero overhead and zero errors when no gamepad is connected or on hot-unplug.

#[cfg(all(not(target_arch = "wasm32"), feature = "gamepad"))]
use gilrs::{Axis, Button, EventType, Gilrs};

/// Default analog stick deadzone.
pub const DEFAULT_DEADZONE: f32 = 0.12;

/// Apply radial deadzone and quadratic response curve to an analog axis in `[-1, 1]`.
pub fn apply_deadzone_quadratic(raw: f32, deadzone: f32) -> f32 {
    if !raw.is_finite() {
        return 0.0;
    }
    let dz = deadzone.clamp(0.0, 0.95);
    let abs = raw.abs().min(1.0);
    if abs <= dz {
        return 0.0;
    }
    let norm = ((abs - dz) / (1.0 - dz)).clamp(0.0, 1.0);
    (norm * norm).copysign(raw)
}

/// Snapshot of gamepad inputs polled for the current frame.
#[derive(Debug, Clone, Default)]
pub struct GamepadSnapshot {
    /// `(forward, right, up)` normalized move axes.
    pub move_axes: (f32, f32, f32),
    /// `(yaw_delta, pitch_delta)` normalized right-stick look axes.
    pub look_axes: (f32, f32),
    /// `L3` sprint multiplier (`3x`).
    pub sprint: bool,
    /// `LT` analog trigger `[0, 1]`.
    pub lt_trigger: f32,
    /// `RT` analog trigger `[0, 1]`.
    pub rt_trigger: f32,
    /// Edge-triggered `Y` button: fire feature sonar pulse.
    pub sonar_pulse: bool,
    /// Edge-triggered `A` button: lock / ride molecule hook.
    pub lock_toggle: bool,
    /// Edge-triggered `B` button: unlock / reset view hook.
    pub reset_or_unlock: bool,
    /// Edge-triggered D-Pad directions.
    pub dpad_left: bool,
    pub dpad_right: bool,
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub connected_count: usize,
    pub active_name: Option<String>,
}

/// Non-blocking desktop gamepad poller wrapping `gilrs::Gilrs` (enabled via `--features gamepad`).
#[cfg(all(not(target_arch = "wasm32"), feature = "gamepad"))]
pub struct GamepadInput {
    gilrs: Option<Gilrs>,
    active_id: Option<gilrs::GamepadId>,
    deadzone: f32,
}

/// Zero-cost no-op gamepad poller when built without the optional `gamepad` feature.
#[cfg(any(target_arch = "wasm32", not(feature = "gamepad")))]
#[derive(Debug, Clone, Default)]
pub struct GamepadInput;

#[cfg(any(target_arch = "wasm32", not(feature = "gamepad")))]
impl GamepadInput {
    pub fn new() -> Self {
        Self
    }

    pub fn is_available(&self) -> bool {
        false
    }

    pub fn poll(&mut self) -> GamepadSnapshot {
        GamepadSnapshot::default()
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "gamepad"))]
impl Default for GamepadInput {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(all(not(target_arch = "wasm32"), feature = "gamepad"))]
impl GamepadInput {
    pub fn new() -> Self {
        let gilrs = match Gilrs::new() {
            Ok(g) => Some(g),
            Err(err) => {
                tracing::debug!("Gamepad backend unavailable (no-op): {err}");
                None
            }
        };
        Self {
            gilrs,
            active_id: None,
            deadzone: DEFAULT_DEADZONE,
        }
    }

    pub fn is_available(&self) -> bool {
        self.gilrs.is_some()
    }

    /// Poll pending events without blocking. Safe when disconnected or no device exists.
    pub fn poll(&mut self) -> GamepadSnapshot {
        let mut snap = GamepadSnapshot::default();
        let Some(gilrs) = self.gilrs.as_mut() else {
            return snap;
        };

        while let Some(ev) = gilrs.next_event() {
            match ev.event {
                EventType::Connected => {
                    self.active_id = Some(ev.id);
                }
                EventType::Disconnected => {
                    if self.active_id == Some(ev.id) {
                        self.active_id = None;
                    }
                }
                EventType::ButtonPressed(btn, _) => {
                    self.active_id = Some(ev.id);
                    match btn {
                        Button::North => snap.sonar_pulse = true,       // Y / Triangle
                        Button::South => snap.lock_toggle = true,       // A / Cross
                        Button::East => snap.reset_or_unlock = true,    // B / Circle
                        Button::DPadLeft => snap.dpad_left = true,
                        Button::DPadRight => snap.dpad_right = true,
                        Button::DPadUp => snap.dpad_up = true,
                        Button::DPadDown => snap.dpad_down = true,
                        _ => {}
                    }
                }
                _ => {}
            }
        }

        let connected: Vec<_> = gilrs
            .gamepads()
            .filter(|(_, gp)| gp.is_connected())
            .map(|(id, gp)| (id, gp.name().to_string()))
            .collect();
        snap.connected_count = connected.len();
        if connected.is_empty() {
            self.active_id = None;
            return snap;
        }
        let chosen = self
            .active_id
            .filter(|id| connected.iter().any(|(cid, _)| cid == id))
            .unwrap_or(connected[0].0);
        self.active_id = Some(chosen);
        let gp = gilrs.gamepad(chosen);
        snap.active_name = Some(gp.name().to_string());

        let lx = apply_deadzone_quadratic(gp.value(Axis::LeftStickX), self.deadzone);
        let ly = apply_deadzone_quadratic(gp.value(Axis::LeftStickY), self.deadzone);
        let rx = apply_deadzone_quadratic(gp.value(Axis::RightStickX), self.deadzone);
        let ry = apply_deadzone_quadratic(gp.value(Axis::RightStickY), self.deadzone);

        let down = if gp.is_pressed(Button::LeftTrigger) { 1.0 } else { 0.0 };
        let up = if gp.is_pressed(Button::RightTrigger) { 1.0 } else { 0.0 };
        snap.move_axes = (ly, lx, up - down);
        snap.look_axes = (rx, -ry);
        snap.sprint = gp.is_pressed(Button::LeftThumb);
        snap.lt_trigger = gp.button_data(Button::LeftTrigger2).map(|d| d.value()).unwrap_or(0.0).clamp(0.0, 1.0);
        snap.rt_trigger = gp.button_data(Button::RightTrigger2).map(|d| d.value()).unwrap_or(0.0).clamp(0.0, 1.0);
        snap
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadzone_quadratic_curve_handles_bounds_and_nan() {
        assert_eq!(apply_deadzone_quadratic(0.0, 0.12), 0.0);
        assert_eq!(apply_deadzone_quadratic(0.10, 0.12), 0.0);
        assert_eq!(apply_deadzone_quadratic(-0.12, 0.12), 0.0);
        assert_eq!(apply_deadzone_quadratic(f32::NAN, 0.12), 0.0);
        assert_eq!(apply_deadzone_quadratic(f32::INFINITY, 0.12), 0.0);
        let mid = apply_deadzone_quadratic(0.56, 0.12);
        assert!((mid - 0.25).abs() < 1e-4);
        assert!((apply_deadzone_quadratic(1.0, 0.12) - 1.0).abs() < 1e-5);
        assert!((apply_deadzone_quadratic(-1.0, 0.12) + 1.0).abs() < 1e-5);
    }
}
