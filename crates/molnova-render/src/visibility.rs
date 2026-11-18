//! Visibility — 视锥剔除与自适应 LOD 可见集构建
//!
//! 满足 F5-02 规范契约：
//! - 结合 Octree + Frustum + LodPolicy 计算可见原子与 LOD 分级
//! - 选中/测量原子强制精细化（FullSphere），AtomId 绝对不变

use crate::camera::Camera;
use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use molnova_core::spatial::{Frustum, LodLevel, LodPolicy, Octree};

#[derive(Debug, Default)]
pub struct VisibilitySet {
    pub full_sphere_ids: Vec<u32>,
    pub simplified_sphere_ids: Vec<u32>,
    pub point_ids: Vec<u32>,
}

impl VisibilitySet {
    pub fn total_visible(&self) -> usize {
        self.full_sphere_ids.len() + self.simplified_sphere_ids.len() + self.point_ids.len()
    }

    /// 根据当前相机、Octree 与选中集计算可见原子与 LOD 分配
    pub fn compute(
        mol: &Molecule,
        octree: &Octree,
        camera: &Camera,
        viewport_height: f32,
        selection: &SelectionSet,
        policy: &LodPolicy,
    ) -> Self {
        let mut vp_arr = [0.0f32; 16];
        vp_arr.copy_from_slice(camera.wgpu_view_proj_matrix().as_slice());
        let frustum = Frustum::from_view_proj(&vp_arr);
        let candidates = octree.query_frustum(&frustum);

        let view = camera.view_matrix();
        let mut set = Self::default();

        for id in candidates {
            let idx = id as usize;
            let p = idx * 3;
            let world = nalgebra::Point3::new(
                mol.atoms.positions[p] as f32,
                mol.atoms.positions[p + 1] as f32,
                mol.atoms.positions[p + 2] as f32,
            );
            let view_pos = view.transform_point(&world);
            let r_px = LodPolicy::project_radius_px(1.5, view_pos.z, camera.fov_y, viewport_height);
            let force_fine = selection.is_selected(AtomId(id));
            match policy.classify(r_px, force_fine) {
                LodLevel::FullSphere => set.full_sphere_ids.push(id),
                LodLevel::SimplifiedSphere => set.simplified_sphere_ids.push(id),
                LodLevel::Points => set.point_ids.push(id),
            }
        }

        set
    }
}
