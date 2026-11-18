//! Camera — 相机与投影矩阵
//!
//! 支持轨道相机（orbit）和漫游相机（walk），
//! 用于分子可视化的 3D 视图变换。

use nalgebra::{Matrix4, Point3, Vector3};

/// WebGPU 坐标系适配矩阵（将 OpenGL [-1, 1] 深度映射至 WebGPU [0, 1] 深度）
#[rustfmt::skip]
pub const OPENGL_TO_WGPU_MATRIX: Matrix4<f32> = Matrix4::new(
    1.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 0.5, 0.5,
    0.0, 0.0, 0.0, 1.0,
);

/// 相机 Uniform 缓冲区数据（与 WGSL `CameraUniforms` 内存布局严格 1:1 对齐）
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CameraUniforms {
    /// 视图投影组合矩阵（投影已映射至 WebGPU [0, 1] 深度）
    pub view_proj: [f32; 16],
    /// 视图矩阵
    pub view: [f32; 16],
    /// WebGPU 投影矩阵
    pub proj: [f32; 16],
    /// 相机观察点世界坐标
    pub camera_pos: [f32; 3],
    /// 近裁剪面
    pub near: f32,
    /// 远裁剪面
    pub far: f32,
    pub _pad0: f32,
    pub _pad1: [f32; 2],
}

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

    /// 计算符合 WebGPU [0, 1] 深度约定的投影矩阵
    pub fn wgpu_projection_matrix(&self) -> Matrix4<f32> {
        OPENGL_TO_WGPU_MATRIX * self.projection_matrix()
    }

    /// 计算符合 WebGPU 规范的视图投影组合矩阵
    pub fn wgpu_view_proj_matrix(&self) -> Matrix4<f32> {
        self.wgpu_projection_matrix() * self.view_matrix()
    }

    /// 构建 Uniform 缓冲对象
    pub fn build_uniforms(&self) -> CameraUniforms {
        let view = self.view_matrix();
        let proj = self.wgpu_projection_matrix();
        let view_proj = proj * view;
        let mut vp_arr = [0.0f32; 16];
        vp_arr.copy_from_slice(view_proj.as_slice());
        let mut v_arr = [0.0f32; 16];
        v_arr.copy_from_slice(view.as_slice());
        let mut p_arr = [0.0f32; 16];
        p_arr.copy_from_slice(proj.as_slice());
        CameraUniforms {
            view_proj: vp_arr,
            view: v_arr,
            proj: p_arr,
            camera_pos: [self.eye.x, self.eye.y, self.eye.z],
            near: self.near,
            far: self.far,
            _pad0: 0.0,
            _pad1: [0.0, 0.0],
        }
    }

    /// 自动调整相机位置与目标点，使包围盒 min..max 完整居中并填充视野
    pub fn fit_bounds(&mut self, min: [f32; 3], max: [f32; 3]) {
        let center = Point3::new(
            (min[0] + max[0]) * 0.5,
            (min[1] + max[1]) * 0.5,
            (min[2] + max[2]) * 0.5,
        );
        let dx = (max[0] - min[0]).abs();
        let dy = (max[1] - min[1]).abs();
        let dz = (max[2] - min[2]).abs();
        let radius = (0.5 * (dx * dx + dy * dy + dz * dz).sqrt()).max(1.0);

        let half_fov = (self.fov_y * 0.5).max(0.1);
        let distance = (radius / half_fov.sin()) * 1.25;

        self.target = center;
        self.eye = center + Vector3::new(0.0, 0.0, distance);
        self.near = (distance - radius * 2.0).max(0.1);
        self.far = distance + radius * 3.0;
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
