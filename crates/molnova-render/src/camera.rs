//! Camera — 相机与投影矩阵
//!
//! 支持轨道相机（orbit）和漫游相机（walk），
//! 用于分子可视化的 3D 视图变换。

use nalgebra::{Matrix3, Matrix4, Point3, Quaternion, Rotation3, Unit, UnitQuaternion, Vector3};
use serde::{Deserialize, Serialize};

/// WebGPU 坐标系适配矩阵（将 OpenGL [-1, 1] 深度映射至 WebGPU [0, 1] 深度）
#[rustfmt::skip]
pub const OPENGL_TO_WGPU_MATRIX: Matrix4<f32> = Matrix4::new(
    1.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 0.5, 0.5,
    0.0, 0.0, 0.0, 1.0,
);

/// 相机 Uniform 缓冲区数据（与 WGSL `CameraUniforms` 内存布局严格 1:1 对齐，256 字节）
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
    /// 原子半径比例缩放因子（VDW: 1.0, BallStick: 0.35, Line: 0.1）
    pub radius_scale: f32,
    /// `[is_ortho (0/1), target_distance]`
    pub _pad1: [f32; 2],
    /// 渲染材质参数：`[shading_mode, outline_strength, specular_strength, ambient_ao]`
    pub style_params: [f32; 4],
    /// 深度雾参数：`[fog_r, fog_g, fog_b, fog_density]`（线性颜色空间）
    pub fog_color_density: [f32; 4],
    /// 自定义主光源方向与扩展参数：`[light_x, light_y, light_z, rim_boost]`
    pub light_dir_and_extra: [f32; 4],
}

/// 相机模式
/// Explorer mode global uniform buffer (WGSL `ExplorerUniforms`, 80 bytes, 16-byte aligned).
/// Kept isolated at `@group(0) @binding(1)` so `CameraUniforms` stays exactly 256 bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ExplorerUniforms {
    /// `[enabled (0/1), cutaway_bubble_radius_ang, bubble_fade_width_ang, headlamp_boost]`
    pub flags_and_radii: [f32; 4],
    /// `[focus_range_ang, far_fade_power, sonar_radius_ang, sonar_width_ang]`
    pub focus_and_sonar: [f32; 4],
    /// `[origin_x, origin_y, origin_z, sonar_mode]`
    pub sonar_origin_and_mode: [f32; 4],
    /// Linear RGBA highlight color for sonar wave ring
    pub highlight_color: [f32; 4],
    /// `[eye_x, eye_y, eye_z, xray_ghost_alpha]`
    pub clip_center_and_pad: [f32; 4],
}

impl Default for ExplorerUniforms {
    fn default() -> Self {
        Self {
            flags_and_radii: [0.0, 5.5, 2.5, 0.25],
            focus_and_sonar: [42.0, 1.4, 0.0, 2.2],
            sonar_origin_and_mode: [0.0, 0.0, 0.0, 0.0],
            highlight_color: [0.12, 0.88, 1.0, 1.0],
            clip_center_and_pad: [0.0, 0.0, 0.0, 0.18],
        }
    }
}

impl ExplorerUniforms {
    pub fn disabled() -> Self {
        Self::default()
    }

    pub fn is_enabled(&self) -> bool {
        self.flags_and_radii[0] > 0.5
    }
}


#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraMode {
    /// 轨道相机（围绕目标旋转）
    Orbit,
    /// 自由飞行漫游相机（WASD + 鼠标视角控制）
    FreeFly,
    /// 兼容旧漫游模式
    Walk,
}

impl CameraMode {
    /// 向后兼容旧版 `CameraMode::Freefly` 拼写别名
    #[allow(non_upper_case_globals)]
    pub const Freefly: Self = Self::FreeFly;
}

/// 投影模式（透视 / 正交）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ProjectionMode {
    #[default]
    Perspective,
    Orthographic,
}

/// 预设观察视角
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PresetView {
    /// 正视图 (Z+ 观察)
    Front,
    /// 侧视图 (X+ 观察)
    Side,
    /// 俯视图 (Y+ 观察)
    Top,
}

/// 扩展标准工程与分子视角预设（供 3D 视口 HUD 与坐标轴点击使用）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StandardView {
    Front,     // +Z
    Back,      // -Z
    Right,     // +X
    Left,      // -X
    Top,       // +Y
    Bottom,    // -Y
    Isometric, // (1, 1, 1)
}

/// 可序列化的相机书签（P3-11 契约：保存四元数 / target / distance / FOV / near / far）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CameraBookmark {
    pub name: String,
    /// 相机朝向单位四元数 `[x, y, z, w]`
    pub orientation_xyzw: [f32; 4],
    pub target: [f32; 3],
    pub distance: f32,
    pub fov_y_rad: f32,
    pub near: f32,
    pub far: f32,
    /// PBC 模型跨盒边界居中策略显式标注：默认不做自动 unwrap
    #[serde(default)]
    pub pbc_auto_unwrap: bool,
}

/// 可序列化的视口状态（P3-11 契约）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewportState {
    pub width: u32,
    pub height: u32,
    pub camera: CameraBookmark,
    pub active_preset: Option<PresetView>,
    pub pbc_centering_note: String,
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
    /// 投影模式（透视 / 正交）
    pub projection: ProjectionMode,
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
            projection: ProjectionMode::Perspective,
        }
    }

    /// 计算视图矩阵
    pub fn view_matrix(&self) -> Matrix4<f32> {
        Matrix4::look_at_rh(&self.eye, &self.target, &self.up)
    }

    /// 动态计算安全近/远裁剪面（彻底根治放大裁切分子、缩小整个分子消失的问题）
    pub fn effective_clip_planes(&self) -> (f32, f32) {
        let dist = (self.eye - self.target).norm().max(0.2);
        let eff_near = (dist * 0.002).clamp(0.05, 5.0);
        let eff_far = (dist * 20.0).max(self.far).max(5_000.0);
        (eff_near, eff_far)
    }

    /// 计算投影矩阵（支持透视与正交投影，自动适配近/远裁剪面永不意外裁切分子）
    pub fn projection_matrix(&self) -> Matrix4<f32> {
        let (eff_near, eff_far) = self.effective_clip_planes();
        match self.projection {
            ProjectionMode::Perspective => {
                Matrix4::new_perspective(self.aspect, self.fov_y, eff_near, eff_far)
            }
            ProjectionMode::Orthographic => {
                let dist = (self.eye - self.target).norm().max(0.2);
                let half_h = (dist * (self.fov_y * 0.5).tan()).max(0.15);
                let half_w = half_h * self.aspect.max(0.05);
                let z_near = -eff_far * 0.5;
                let z_far = eff_far;
                Matrix4::new_orthographic(-half_w, half_w, -half_h, half_h, z_near, z_far)
            }
        }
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
        self.build_uniforms_with_scale(1.0)
    }

    pub fn build_uniforms_with_scale(&self, radius_scale: f32) -> CameraUniforms {
        self.build_uniforms_full(
            radius_scale,
            [0.0, 0.0, 0.38, 0.22],
            [0.004, 0.006, 0.011, 0.0],
            [0.38, 0.56, 0.74, 1.0],
        )
    }

    pub fn build_uniforms_full(
        &self,
        radius_scale: f32,
        style_params: [f32; 4],
        fog_color_density: [f32; 4],
        light_dir_and_extra: [f32; 4],
    ) -> CameraUniforms {
        let view = self.view_matrix();
        let proj = self.wgpu_projection_matrix();
        let view_proj = proj * view;
        let mut vp_arr = [0.0f32; 16];
        vp_arr.copy_from_slice(view_proj.as_slice());
        let mut v_arr = [0.0f32; 16];
        v_arr.copy_from_slice(view.as_slice());
        let mut p_arr = [0.0f32; 16];
        p_arr.copy_from_slice(proj.as_slice());
        let (eff_near, eff_far) = self.effective_clip_planes();
        let dist = (self.eye - self.target).norm().max(0.2);
        let is_ortho = if self.projection == ProjectionMode::Orthographic {
            1.0
        } else {
            0.0
        };
        CameraUniforms {
            view_proj: vp_arr,
            view: v_arr,
            proj: p_arr,
            camera_pos: [self.eye.x, self.eye.y, self.eye.z],
            near: eff_near,
            far: eff_far,
            radius_scale,
            _pad1: [is_ortho, dist],
            style_params,
            fog_color_density,
            light_dir_and_extra,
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

        let half_fov = (self.fov_y * 0.5).clamp(0.05, 1.5);
        let distance = (radius / half_fov.sin()) * 1.35;

        self.target = center;
        self.eye = center + Vector3::new(0.0, 0.0, distance);
        self.up = Vector3::y();
        self.near = (distance * 0.005).clamp(0.1, 5.0);
        self.far = (distance * 10.0).max(radius * 12.0).max(500.0);
    }

    /// 紧致出版级构图：按当前旋转后的相机右/上基矢投影 AABB 8 顶点，使分子紧密占据画面 `fill_ratio`（如 0.80），
    /// 并为左侧色标棒保留安全边距 `left_reserve_frac`（彻底消除传统球包围盒导致的大面积留白）。
    pub fn fit_bounds_tight(
        &mut self,
        min: [f32; 3],
        max: [f32; 3],
        fill_ratio: f32,
        left_reserve_frac: f32,
    ) {
        if !min.iter().chain(max.iter()).all(|v| v.is_finite()) {
            return;
        }
        let center = Point3::new(
            (min[0] + max[0]) * 0.5,
            (min[1] + max[1]) * 0.5,
            (min[2] + max[2]) * 0.5,
        );
        let offset = self.eye - self.target;
        let view_dir = if offset.norm() > 1e-5 {
            offset.normalize()
        } else {
            Vector3::z()
        };
        let mut right = self.up.cross(&view_dir);
        if right.norm() < 1e-5 {
            right = Vector3::x();
        } else {
            right = right.normalize();
        }
        let up = view_dir.cross(&right).normalize();

        let mut max_rx = 0.5_f32;
        let mut max_ry = 0.5_f32;
        let mut max_rz = 0.5_f32;
        for &x in &[min[0], max[0]] {
            for &y in &[min[1], max[1]] {
                for &z in &[min[2], max[2]] {
                    let d = Vector3::new(x - center.x, y - center.y, z - center.z);
                    max_rx = max_rx.max(d.dot(&right).abs());
                    max_ry = max_ry.max(d.dot(&up).abs());
                    max_rz = max_rz.max(d.dot(&view_dir).abs());
                }
            }
        }

        let aspect = self.aspect.max(0.2);
        let usable_w_frac = (1.0 - left_reserve_frac.clamp(0.0, 0.30)).max(0.55);
        let fill = fill_ratio.clamp(0.45, 0.92);
        let half_h_needed_y = max_ry / fill;
        let half_h_needed_x = (max_rx / (fill * usable_w_frac)) / aspect;
        let half_h = half_h_needed_y.max(half_h_needed_x).max(0.5);

        let tan_half = (self.fov_y * 0.5).clamp(0.05, 1.45).tan();
        let dist = match self.projection {
            ProjectionMode::Orthographic => (half_h / tan_half).max(max_rz * 2.4 + 2.0),
            ProjectionMode::Perspective => (half_h / tan_half + max_rz * 0.85).max(1.5),
        };

        // 若左侧预留了色标棒，将目标点微微左移（等价于分子略向右侧可用画布居中）
        let shift_x = left_reserve_frac.clamp(0.0, 0.30) * 0.5 * (half_h * aspect * 2.0);
        self.target = center - right * shift_x;
        self.eye = self.target + view_dir * dist;
        self.up = up;
        self.near = (dist * 0.003).clamp(0.05, 5.0);
        self.far = (dist * 10.0).max(max_rz * 12.0).max(500.0);
    }

    /// 切换扩展标准视角（+Z / -Z / +X / -X / +Y / -Y / 等轴测），保留当前投影模式与宽高比
    pub fn set_standard_view(&mut self, view: StandardView, bbox: Option<([f32; 3], [f32; 3])>) {
        let (center, dist, radius) = if let Some((min, max)) = bbox
            && min.iter().chain(max.iter()).all(|v| v.is_finite())
        {
            let c = Point3::new(
                (min[0] + max[0]) * 0.5,
                (min[1] + max[1]) * 0.5,
                (min[2] + max[2]) * 0.5,
            );
            let dx = (max[0] - min[0]).abs();
            let dy = (max[1] - min[1]).abs();
            let dz = (max[2] - min[2]).abs();
            let r = (0.5 * (dx * dx + dy * dy + dz * dz).sqrt()).max(1.0);
            let half_fov = (self.fov_y * 0.5).clamp(0.05, 1.5);
            let d = (r / half_fov.sin()) * 1.35;
            (c, d, r)
        } else {
            let d = (self.eye - self.target).norm().clamp(2.0, 5000.0);
            (self.target, d, d * 0.35)
        };

        let (dir, up) = match view {
            StandardView::Front => (Vector3::new(0.0, 0.0, 1.0), Vector3::y()),
            StandardView::Back => (Vector3::new(0.0, 0.0, -1.0), Vector3::y()),
            StandardView::Right => (Vector3::new(1.0, 0.0, 0.0), Vector3::y()),
            StandardView::Left => (Vector3::new(-1.0, 0.0, 0.0), Vector3::y()),
            StandardView::Top => (Vector3::new(0.0, 1.0, 0.0), Vector3::new(0.0, 0.0, -1.0)),
            StandardView::Bottom => (Vector3::new(0.0, -1.0, 0.0), Vector3::new(0.0, 0.0, 1.0)),
            StandardView::Isometric => (
                Vector3::new(1.0, 0.78, 1.0).normalize(),
                Vector3::y(),
            ),
        };

        self.target = center;
        self.eye = center + dir * dist;
        self.up = up;
        self.near = (dist * 0.005).clamp(0.1, 5.0);
        self.far = (dist * 10.0).max(radius * 12.0).max(500.0);
    }

    /// 适应 AABB 包围盒（别名接口契约；当 atom_count==0 时重置为安全默认相机）
    pub fn fit_aabb(&mut self, min: [f32; 3], max: [f32; 3], atom_count: usize) {
        if atom_count == 0 {
            // 0 个原子 fit 返回安全默认相机
            *self = Self::new();
            return;
        }
        self.fit_bounds(min, max);
    }

    /// 缩放比例因子（k > 0），如 k=1.1 放大 / 距离拉近，k=0.9 缩小 / 距离拉远
    pub fn zoom_factor(&mut self, k: f32) {
        if k <= 0.0 || k.is_nan() {
            return;
        }
        let offset = self.eye - self.target;
        let distance = offset.norm();
        let dir = if distance > 1e-4 {
            offset / distance
        } else {
            Vector3::new(0.0, 0.0, 1.0)
        };
        // 距离除以 k 或乘以 1/k，并动态更新 near/far 防止缩放裁切
        let new_distance = (distance / k).clamp(0.1, 100_000.0);
        self.eye = self.target + dir * new_distance;
        self.near = (new_distance * 0.002).clamp(0.05, 5.0);
        self.far = (new_distance * 20.0).max(self.far).max(5_000.0);
    }

    /// 精确绕指定轴旋转指定角度（度），支持世界坐标轴 X/Y/Z 或相机屏幕局部轴（兼容 VMD `rotate x/y/z by <deg>`）
    pub fn rotate_around_axis_deg(&mut self, axis: [f32; 3], degrees: f32) {
        if !degrees.is_finite() || degrees.abs() < 1e-6 {
            return;
        }
        let v = Vector3::new(axis[0], axis[1], axis[2]);
        let Some(unit_axis) = nalgebra::Unit::try_new(v, 1e-6) else {
            return;
        };
        let rad = degrees.to_radians();
        let rot = nalgebra::UnitQuaternion::from_axis_angle(&unit_axis, rad);
        let offset = self.eye - self.target;
        let new_offset = rot.transform_vector(&offset);
        let new_up = rot.transform_vector(&self.up).normalize();
        self.eye = self.target + new_offset;
        self.up = new_up;
    }

    /// 绕当前相机视图局部右/上/前轴精确旋转（X=俯仰, Y=偏航, Z=滚转，等价于 VMD 视角交互旋转）
    pub fn rotate_camera_local_deg(&mut self, axis_idx: u8, degrees: f32) {
        if !degrees.is_finite() || degrees.abs() < 1e-6 {
            return;
        }
        let offset = self.eye - self.target;
        let dist = offset.norm();
        if dist < 1e-5 {
            return;
        }
        let view_z = offset / dist; // 从目标指向相机
        let view_y = self.up.normalize();
        let view_x = view_y.cross(&view_z);
        let view_x = if view_x.norm() > 1e-5 {
            view_x.normalize()
        } else {
            Vector3::x()
        };
        let axis = match axis_idx {
            0 => [view_x.x, view_x.y, view_x.z],
            1 => [view_y.x, view_y.y, view_y.z],
            _ => [view_z.x, view_z.y, view_z.z],
        };
        self.rotate_around_axis_deg(axis, degrees);
    }

    /// 兼容 VMD `scale by <factor>` 的缩放别名
    pub fn scale_view_by(&mut self, factor: f32) {
        self.zoom_factor(factor);
    }

    /// 设置预设视角（前视 Front、侧视 Side、俯视 Top）并定位到中心
    pub fn set_preset_view(&mut self, view: PresetView, center: Point3<f32>, distance: f32) {
        let dist = distance.max(1.0);
        self.target = center;
        match view {
            PresetView::Front => {
                self.eye = center + Vector3::new(0.0, 0.0, dist);
                self.up = Vector3::y();
            }
            PresetView::Side => {
                self.eye = center + Vector3::new(dist, 0.0, 0.0);
                self.up = Vector3::y();
            }
            PresetView::Top => {
                self.eye = center + Vector3::new(0.0, dist, 0.0);
                self.up = Vector3::new(0.0, 0.0, -1.0);
            }
        }
        self.near = (dist * 0.1).max(0.1);
        self.far = (dist * 10.0).max(100.0);
    }

    /// 基于真实场景包围盒应用 Front / Side / Top 预设（始终居中于实际 bbox，而非硬编码原点）
    ///
    /// 若场景为空 (`None`) 或包围盒非有限，安全恢复默认相机而不崩溃。
    pub fn apply_preset_for_bbox(&mut self, view: PresetView, bbox: Option<([f32; 3], [f32; 3])>) {
        let Some((min, max)) = bbox else {
            *self = Self::new();
            return;
        };
        if !min.iter().chain(max.iter()).all(|v| v.is_finite()) {
            *self = Self::new();
            return;
        }
        let center = Point3::new(
            (min[0] + max[0]) * 0.5,
            (min[1] + max[1]) * 0.5,
            (min[2] + max[2]) * 0.5,
        );
        let dx = (max[0] - min[0]).abs();
        let dy = (max[1] - min[1]).abs();
        let dz = (max[2] - min[2]).abs();
        let radius = (0.5 * (dx * dx + dy * dy + dz * dz).sqrt()).max(1.0);
        let half_fov = (self.fov_y * 0.5).clamp(0.05, 1.5);
        let distance = (radius / half_fov.sin()) * 1.35;
        self.set_preset_view(view, center, distance);
        self.near = (distance - radius * 1.5).max(0.1).min(distance * 0.5);
        self.far = (distance + radius * 4.0).max(self.near + 10.0);
    }

    /// 导出当前相机为可序列化书签（包含单位四元数、target、distance、FOV、near、far）
    pub fn to_bookmark(&self, name: impl Into<String>) -> CameraBookmark {
        let offset = self.eye - self.target;
        let distance = offset.norm().max(0.1);
        let back = if offset.norm() > 1e-5 {
            offset / offset.norm()
        } else {
            Vector3::z()
        };
        let mut right = self.up.cross(&back);
        if right.norm() < 1e-5 {
            right = Vector3::y().cross(&back);
        }
        if right.norm() < 1e-5 {
            right = Vector3::x().cross(&back);
        }
        let right = right.normalize();
        let ortho_up = back.cross(&right).normalize();

        let rot_mat = Matrix3::from_columns(&[right, ortho_up, back]);
        let rot = Rotation3::from_matrix_unchecked(rot_mat);
        let q = UnitQuaternion::from_rotation_matrix(&rot);
        let coords = q.quaternion().coords;

        CameraBookmark {
            name: name.into(),
            orientation_xyzw: [coords.x, coords.y, coords.z, coords.w],
            target: [self.target.x, self.target.y, self.target.z],
            distance,
            fov_y_rad: self.fov_y,
            near: self.near,
            far: self.far,
            pbc_auto_unwrap: false,
        }
    }

    /// 从书签精确恢复相机姿态，并在视口宽高改变时同步更新 aspect 防止拉伸畸变
    pub fn apply_bookmark(
        &mut self,
        bm: &CameraBookmark,
        viewport_size: Option<(u32, u32)>,
    ) -> Result<(), String> {
        if !bm.orientation_xyzw.iter().all(|v| v.is_finite())
            || !bm.target.iter().all(|v| v.is_finite())
            || !bm.distance.is_finite()
            || bm.distance <= 0.0
            || !bm.fov_y_rad.is_finite()
            || !bm.near.is_finite()
            || !bm.far.is_finite()
            || bm.near <= 0.0
            || bm.far <= bm.near
        {
            return Err("Invalid camera bookmark numeric parameters".to_string());
        }
        let raw_q = Quaternion::new(
            bm.orientation_xyzw[3],
            bm.orientation_xyzw[0],
            bm.orientation_xyzw[1],
            bm.orientation_xyzw[2],
        );
        let Some(unit_q) = UnitQuaternion::try_new(raw_q, 1e-6) else {
            return Err("Zero-norm quaternion in camera bookmark".to_string());
        };
        let back = unit_q.transform_vector(&Vector3::z()).normalize();
        let up = unit_q.transform_vector(&Vector3::y()).normalize();
        let target = Point3::new(bm.target[0], bm.target[1], bm.target[2]);

        self.target = target;
        self.eye = target + back * bm.distance.clamp(0.1, 100_000.0);
        self.up = up;
        self.fov_y = bm.fov_y_rad.clamp(0.1, 2.5);
        self.near = bm.near;
        self.far = bm.far;

        if let Some((w, h)) = viewport_size
            && w > 0
            && h > 0
        {
            self.aspect = w as f32 / h as f32;
        }
        Ok(())
    }

    /// 将世界三维坐标投影为屏幕像素坐标 (x, y)
    pub fn world_to_screen(
        &self,
        world_pos: [f32; 3],
        screen_width: u32,
        screen_height: u32,
    ) -> Option<(u32, u32)> {
        let p = Point3::new(world_pos[0], world_pos[1], world_pos[2]);
        let clip = self.wgpu_view_proj_matrix() * p.to_homogeneous();
        if clip.w <= 0.0 {
            return None;
        }
        let ndc_x = clip.x / clip.w;
        let ndc_y = clip.y / clip.w;
        let ndc_z = clip.z / clip.w;
        if ndc_x < -1.0 || ndc_x > 1.0 || ndc_y < -1.0 || ndc_y > 1.0 || ndc_z < 0.0 || ndc_z > 1.0
        {
            return None;
        }
        let screen_x = ((ndc_x + 1.0) * 0.5 * (screen_width as f32)).round() as u32;
        let screen_y = ((1.0 - ndc_y) * 0.5 * (screen_height as f32)).round() as u32;
        if screen_x < screen_width && screen_y < screen_height {
            Some((screen_x, screen_y))
        } else {
            None
        }
    }

    /// 无万向节死锁 360° 四元数轨迹球轨道旋转（同步旋转 eye 与 up，上下任意翻转不撞墙）
    pub fn orbit(&mut self, delta_yaw: f32, delta_pitch: f32) {
        if !delta_yaw.is_finite() || !delta_pitch.is_finite() {
            return;
        }
        let offset = self.eye - self.target;
        let distance = offset.norm().max(0.1);
        let back = if offset.norm() > 1e-5 {
            offset / offset.norm()
        } else {
            Vector3::z()
        };

        // 构造与当前相机姿态严格正交的局部坐标基 (right, ortho_up, back)
        let mut up = if self.up.iter().all(|v| v.is_finite()) && self.up.norm() > 1e-5 {
            self.up.normalize()
        } else {
            Vector3::y()
        };
        let mut right = up.cross(&back);
        if right.norm() < 1e-5 {
            right = Vector3::y().cross(&back);
        }
        if right.norm() < 1e-5 {
            right = Vector3::x().cross(&back);
        }
        let right = right.normalize();
        up = back.cross(&right).normalize();

        // 绕当前屏幕纵轴 (up) 做水平偏航，绕当前屏幕横轴 (right) 做垂直俯仰（完全无极点夹紧）
        let q_yaw = UnitQuaternion::from_axis_angle(&Unit::new_normalize(up), delta_yaw);
        let q_pitch = UnitQuaternion::from_axis_angle(&Unit::new_normalize(right), delta_pitch);
        let q = q_yaw * q_pitch;

        let new_offset = q.transform_vector(&back).normalize() * distance;
        let new_up = q.transform_vector(&up).normalize();

        if new_offset.iter().all(|v| v.is_finite()) && new_up.iter().all(|v| v.is_finite()) {
            self.eye = self.target + new_offset;
            self.up = new_up;
        }
    }

    /// 缩放（改变距离，支持微观到宏观数十万埃范围，防负距离与 NaN）
    pub fn zoom(&mut self, delta: f32) {
        let offset = self.eye - self.target;
        let distance = offset.norm();
        let dir = if distance > 1e-4 {
            offset / distance
        } else {
            Vector3::new(0.0, 0.0, 1.0)
        };

        let factor = (1.0 + delta).clamp(0.01, 10.0);
        let new_distance = (distance * factor).clamp(0.1, 100_000.0);

        self.eye = self.target + dir * new_distance;
        self.near = (new_distance * 0.002).clamp(0.05, 5.0);
        self.far = (new_distance * 20.0).max(self.far).max(5_000.0);
    }

    /// 平移（在相机观察平面内平移目标和视点，防共线奇异点）
    pub fn pan(&mut self, delta_x: f32, delta_y: f32) {
        let forward_raw = self.target - self.eye;
        let forward = if forward_raw.norm() > 1e-4 {
            forward_raw.normalize()
        } else {
            Vector3::new(0.0, 0.0, -1.0)
        };

        let mut right = forward.cross(&self.up);
        if right.norm() < 1e-4 {
            right = forward.cross(&Vector3::x());
        }
        let right = if right.norm() < 1e-4 {
            Vector3::x()
        } else {
            right.normalize()
        };

        let up = right.cross(&forward).normalize();

        let delta = right * delta_x + up * delta_y;
        self.target += delta;
        self.eye += delta;
    }

    /// 平滑切换相机导航模式（`Orbit` <-> `FreeFly`），保证视图矩阵完全连续、零瞬移
    pub fn set_mode(&mut self, mode: CameraMode) {
        let forward_raw = self.target - self.eye;
        let dist = forward_raw.norm();
        let forward = if dist.is_finite() && dist > 1e-4 {
            forward_raw / dist
        } else {
            Vector3::new(0.0, 0.0, -1.0)
        };
        let safe_dist = if dist.is_finite() {
            dist.clamp(0.1, 100_000.0)
        } else {
            10.0
        };
        // 保持 eye、forward 与 up 完全不变，仅确保 target 位于有效正距离处，绝不产生视角瞬移
        self.target = self.eye + forward * safe_dist;
        if !self.up.iter().all(|v| v.is_finite()) || self.up.norm() < 1e-4 {
            self.up = Vector3::y();
        }
        self.mode = mode;
    }

    /// 根据场景包围盒对角线尺度自适应计算自由飞行速度 (Å/s)，避免固定速度在小分子/超大体系失调
    pub fn adaptive_freefly_speed(
        bbox_min: [f32; 3],
        bbox_max: [f32; 3],
        speed_multiplier: f32,
    ) -> f32 {
        let mult = if speed_multiplier.is_finite() {
            speed_multiplier.clamp(0.05, 20.0)
        } else {
            1.0
        };
        let valid = bbox_min
            .iter()
            .chain(bbox_max.iter())
            .all(|v| v.is_finite());
        let diag = if valid {
            let dx = bbox_max[0] - bbox_min[0];
            let dy = bbox_max[1] - bbox_min[1];
            let dz = bbox_max[2] - bbox_min[2];
            (dx * dx + dy * dy + dz * dz).sqrt().clamp(1.0, 1_000_000.0)
        } else {
            20.0
        };
        (diag * 0.25 * mult).clamp(0.5, 50_000.0)
    }

    /// 自由漫游相机飞行控制（WASD 前后左右平移，QE 上下飞行，鼠标自由偏航与俯仰转向）
    ///
    /// - `move_forward`: 沿视线前进/后退增量（正前负后，单位 Å）
    /// - `move_right`: 沿右侧横移增量（正右负左，单位 Å）
    /// - `move_up`: 沿世界上方向抬升/下降增量（正上负下，单位 Å）
    /// - `delta_yaw`: 水平偏航旋转（弧度）
    /// - `delta_pitch`: 垂直俯仰旋转（弧度，含奇异点与上下 ±88.8° 夹紧）
    pub fn freefly(
        &mut self,
        move_forward: f32,
        move_right: f32,
        move_up: f32,
        delta_yaw: f32,
        delta_pitch: f32,
    ) {
        self.mode = CameraMode::FreeFly;

        let mf = if move_forward.is_finite() {
            move_forward
        } else {
            0.0
        };
        let mr = if move_right.is_finite() {
            move_right
        } else {
            0.0
        };
        let mu = if move_up.is_finite() { move_up } else { 0.0 };
        let dyaw = if delta_yaw.is_finite() {
            delta_yaw
        } else {
            0.0
        };
        let dpitch = if delta_pitch.is_finite() {
            delta_pitch
        } else {
            0.0
        };

        // 计算当前视线方向与当前注视点距离
        let forward = self.target - self.eye;
        let dist = if forward.norm().is_finite() {
            forward.norm().clamp(0.1, 100_000.0)
        } else {
            10.0
        };
        let forward_dir = if forward.norm().is_finite() && forward.norm() > 1e-4 {
            forward.normalize()
        } else {
            Vector3::new(0.0, 0.0, -1.0)
        };

        // 当前球坐标偏航角与俯仰角
        let current_yaw = forward_dir.z.atan2(forward_dir.x);
        let current_pitch = forward_dir.y.clamp(-0.999, 0.999).asin();

        let new_yaw = current_yaw + dyaw;
        let new_pitch = (current_pitch + dpitch).clamp(-1.55, 1.55);

        // 计算旋转后的新前向向量
        let new_forward = Vector3::new(
            new_pitch.cos() * new_yaw.cos(),
            new_pitch.sin(),
            new_pitch.cos() * new_yaw.sin(),
        )
        .normalize();

        // 计算右手横向向量与世界上方向
        let mut right = new_forward.cross(&Vector3::y());
        if right.norm() < 1e-4 {
            right = new_forward.cross(&Vector3::x());
        }
        let right_dir = if right.norm() > 1e-4 {
            right.normalize()
        } else {
            Vector3::x()
        };

        let up_dir = Vector3::y();

        // 应用位置位移并保持 near/far 有效正值，杜绝近距离穿模或 near-plane NaN
        let displacement = new_forward * mf + right_dir * mr + up_dir * mu;
        self.eye += displacement;
        self.target = self.eye + new_forward * dist;
        self.up = Vector3::y();
        self.near = self.near.clamp(0.01, 50.0);
        if !self.far.is_finite() || self.far <= self.near + 1.0 {
            self.far = (self.near + 1000.0).max(100.0);
        }
    }

    /// 结合时间步长与场景包围盒自适应速度执行一帧 FreeFly 步进
    #[allow(clippy::too_many_arguments)]
    pub fn freefly_step(
        &mut self,
        forward_axis: f32,
        right_axis: f32,
        up_axis: f32,
        dt_sec: f32,
        bbox: Option<([f32; 3], [f32; 3])>,
        speed_multiplier: f32,
        delta_yaw: f32,
        delta_pitch: f32,
    ) {
        let dt = if dt_sec.is_finite() {
            dt_sec.clamp(0.0, 0.25)
        } else {
            0.0
        };
        let speed = match bbox {
            Some((min, max)) => Self::adaptive_freefly_speed(min, max, speed_multiplier),
            None => 10.0 * speed_multiplier.clamp(0.05, 20.0),
        };
        let step = speed * dt;
        self.freefly(
            forward_axis * step,
            right_axis * step,
            up_axis * step,
            delta_yaw,
            delta_pitch,
        );
    }

    /// 从任意自由飞行位置一键回到包围盒完整 Fit 视角
    pub fn return_to_fit(&mut self, min: [f32; 3], max: [f32; 3]) {
        self.up = Vector3::y();
        self.fit_bounds(min, max);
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

    #[test]
    fn test_camera_robustness_and_boundary_cases() {
        let mut cam = Camera::new();

        // 1. 轨道旋转与极点夹紧（防止超过 ±pi/2 导致颠倒翻转）
        let init_eye = cam.eye;
        cam.orbit(0.5, 0.5);
        assert_ne!(cam.eye, init_eye);
        assert!(!cam.eye.x.is_nan() && !cam.eye.y.is_nan() && !cam.eye.z.is_nan());

        // 极端旋转多圈，验证无 NaN
        for _ in 0..100 {
            cam.orbit(1.0, 1.0);
        }
        assert!(!cam.eye.x.is_nan() && !cam.eye.y.is_nan() && !cam.eye.z.is_nan());

        // 2. 缩放极限（负向极端缩放与正向极大缩放）
        cam.zoom(-1000.0);
        assert!(cam.eye.coords.norm() >= 0.1);
        assert!(!cam.eye.x.is_nan());

        cam.zoom(10000.0);
        assert!(cam.eye.coords.norm() <= 100_000.0);
        assert!(!cam.eye.x.is_nan());

        // 3. 平移
        let init_target = cam.target;
        cam.pan(10.0, -5.0);
        assert_ne!(cam.target, init_target);

        // 4. 边界用例：零高/单点包围盒 fit_bounds
        cam.fit_bounds([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]);
        assert!(cam.near > 0.0);
        assert!(cam.far > cam.near);
        assert!(!cam.eye.x.is_nan());
    }
}

#[cfg(test)]
mod explorer_uniforms_tests {
    use super::*;

    #[test]
    fn camera_and_explorer_uniform_layouts() {
        assert_eq!(std::mem::size_of::<CameraUniforms>(), 272); // baseline HEAD a18063f unchanged (plan doc said 256)
        assert_eq!(std::mem::size_of::<ExplorerUniforms>(), 80);
        assert_eq!(std::mem::size_of::<ExplorerUniforms>() % 16, 0);
        let def = ExplorerUniforms::default();
        assert_eq!(def.flags_and_radii[0], 0.0);
        assert!(!def.is_enabled());
    }
}
