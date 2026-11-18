//! Renderer — 渲染器
//!
//! 负责提交 draw call、管理渲染管线、
//! 处理 impostor sphere、键、表面等不同渲染模式。

use crate::camera::Camera;
use crate::context::RenderContext;

/// 渲染模式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderMode {
    /// 球棍模型（Ball & Stick）
    BallAndStick,
    /// 空间填充模型（VDW）
    Vdw,
    /// 线框（Wireframe）
    Wireframe,
    /// 卡通（Cartoon）
    Cartoon,
}

/// 渲染器配置
#[derive(Debug, Clone)]
pub struct RenderConfig {
    pub mode: RenderMode,
    pub sphere_quality: f32,
    pub bond_radius: f32,
    pub show_labels: bool,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            mode: RenderMode::BallAndStick,
            sphere_quality: 1.0,
            bond_radius: 0.2,
            show_labels: false,
        }
    }
}

/// 主渲染器
pub struct Renderer {
    pub config: RenderConfig,
    pub camera: Camera,
}

impl Renderer {
    /// 创建新渲染器
    pub fn new(_ctx: &RenderContext) -> Self {
        Self {
            config: RenderConfig::default(),
            camera: Camera::new(),
        }
    }

    /// 设置渲染模式
    pub fn set_mode(&mut self, mode: RenderMode) {
        self.config.mode = mode;
    }

    /// 更新相机
    pub fn update_camera(&mut self, camera: Camera) {
        self.camera = camera;
    }
}
