//! Camera — 相机与投影矩阵
//!
//! 支持轨道相机（orbit）和漫游相机（walk），
//! 用于分子可视化的 3D 视图变换。

use nalgebra::{Matrix4, Point3, Vector3};

/// 相机模式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraMode {
    /// 轨道相机（围绕目标旋转）
    Orbit,
    /// 漫游相机（自由飞行）
    Walk,
}

/// 轨道相机状态
#[derive(Debug, Clone)]
pub struct Camera {
    /// 相机位置
    pub eye: Point3<f32>,
    /// 观察目标
    pub target: Point3<f32>,
    /// 上方向
    pub up: Vector3<f32>,
    /// 视野角（弧度）
    pub fov_y: f32,
    /// 近裁剪面
    pub near: f32,
    /// 远裁剪面
    pub far: f32,
    /// 宽高比
    pub aspect: f32,
    /// 相机模式
    pub mode: CameraMode,
}

impl Camera {
    /// 创建默认轨道相机
    pub fn new() -> Self {
        Self {
            eye: Point3::new(0.0, 0.0, 30.0),
            target: Point3::origin(),
            up: Vector3::y(),
            fov_y: 45.0_f32.to_radians(),
            near: 0.1,
            far: 1000.0,
            aspect: 16.0 / 9.0,
            mode: CameraMode::Orbit,
        }
    }

    /// 计算视图矩阵
    pub fn view_matrix(&self) -> Matrix4<f32> {
        Matrix4::look_at_rh(&self.eye, &self.target, &self.up)
    }

    /// 计算透视投影矩阵
    pub fn projection_matrix(&self) -> Matrix4<f32> {
        Matrix4::new_perspective(self.aspect, self.fov_y, self.near, self.far)
    }

    /// 计算视图 * 投影矩阵
    pub fn view_proj_matrix(&self) -> Matrix4<f32> {
        self.projection_matrix() * self.view_matrix()
    }

    /// 轨道旋转（水平和垂直角度，弧度）
    pub fn orbit(&mut self, delta_yaw: f32, delta_pitch: f32) {
        // 简化：围绕目标旋转
        let offset = self.eye - self.target;
        let distance = offset.norm();

        // 当前球坐标
        let yaw = offset.z.atan2(offset.x);
        let pitch = (offset.y / distance).asin();

        let new_yaw = yaw + delta_yaw;
        let new_pitch = (pitch + delta_pitch).clamp(-1.5, 1.5); // 限制俯仰角

        // 新的偏移
        let new_offset = Vector3::new(
            distance * new_pitch.cos() * new_yaw.cos(),
            distance * new_pitch.sin(),
            distance * new_pitch.cos() * new_yaw.sin(),
        );

        self.eye = self.target + new_offset;
    }

    /// 缩放（改变距离）
    pub fn zoom(&mut self, delta: f32) {
        let offset = self.eye - self.target;
        let distance = offset.norm();
        let new_distance = (distance * (1.0 + delta)).clamp(1.0, 1000.0);

        self.eye = self.target + offset.normalize() * new_distance;
    }

    /// 平移（移动目标和相机）
    pub fn pan(&mut self, delta_x: f32, delta_y: f32) {
        // 简化：在相机平面内平移
        let forward = (self.target - self.eye).normalize();
        let right = forward.cross(&self.up).normalize();
        let up = right.cross(&forward).normalize();

        let delta = right * delta_x + up * delta_y;
        self.target += delta;
        self.eye += delta;
    }
}

impl Default for Camera {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_camera_default() {
        let cam = Camera::new();
        assert_eq!(cam.mode, CameraMode::Orbit);
        assert!(cam.fov_y > 0.0);
    }

    #[test]
    fn test_view_proj_matrix() {
        let cam = Camera::new();
        let vp = cam.view_proj_matrix();
        // 矩阵应该是有效的（不全是 0）
        assert!(vp[(0, 0)].abs() > 0.0);
    }
}
