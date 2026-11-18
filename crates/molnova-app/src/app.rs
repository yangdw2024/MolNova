//! App — 应用状态与窗口逻辑
//!
//! P0-07: 最小窗口骨架
//! P3: 完整桌面 UI

use molnova_render::camera::Camera;

/// MolNova 主应用
pub struct MolNovaApp {
    pub camera: Camera,
    pub molecule_loaded: bool,
    pub window_size: (u32, u32),
}

impl MolNovaApp {
    pub fn new() -> Self {
        Self {
            camera: Camera::new(),
            molecule_loaded: false,
            window_size: (1024, 720),
        }
    }

    /// 调整窗口大小
    pub fn resize(&mut self, width: u32, height: u32) {
        self.window_size = (width, height);
    }
}

impl Default for MolNovaApp {
    fn default() -> Self {
        Self::new()
    }
}
