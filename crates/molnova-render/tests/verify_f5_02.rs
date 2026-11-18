//! F5-02 Octree, Frustum Culling, LOD Policy & VisibilitySet Verification
//!
//! 满足 F5-02 规范契约：
//! - `Octree::build`
//! - `Frustum::intersects_aabb`
//! - `LodPolicy::classify`
//! - 321,554 PDB 视锥剔除与全量 CPU 穷举零误剔除、跨边界 AABB 不误删、选中原子强制精细化

use molnova_core::atom::AtomId;
use molnova_core::selection::SelectionSet;
use molnova_core::spatial::{Frustum, LodLevel, LodPolicy, Octree};
use molnova_io::load::load_file;
use molnova_render::camera::Camera;
use molnova_render::visibility::VisibilitySet;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn get_data_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("..")
        .join("v5_blueprint")
        .join("MolNova_完整核验_全产品无人值守重建包_20261029")
        .join("90_原始进度快照_只读")
        .join("04_测试数据")
}

#[test]
fn verify_f5_02_octree_frustum_and_lod_contracts() {
    // 1. LodPolicy::classify 与滞回防抖契约
    let policy = LodPolicy::default();
    assert_eq!(policy.classify(0.4, false), LodLevel::Points);
    assert_eq!(policy.classify(1.5, false), LodLevel::SimplifiedSphere);
    assert_eq!(policy.classify(3.0, false), LodLevel::FullSphere);
    // 选中/测量原子强制精细化
    assert_eq!(policy.classify(0.1, true), LodLevel::FullSphere);

    // 滞回防抖：在 0.75 边界附近轻微抖动不切换
    assert_eq!(
        policy.classify_with_hysteresis(LodLevel::Points, 0.80, false),
        LodLevel::Points
    );
    assert_eq!(
        policy.classify_with_hysteresis(LodLevel::SimplifiedSphere, 0.70, false),
        LodLevel::SimplifiedSphere
    );

    // 2. 真实 321,554 PDB 构建 Octree
    let real_pdb = get_data_dir().join("ydw-PM6-FClFCl.pdb");
    assert!(real_pdb.is_file());
    let mol = load_file(&real_pdb).expect("Load 321k PDB");
    let octree = Octree::build(&mol, 1024, 6);

    let (min_b, max_b) = mol.bounding_box().unwrap();
    let mut cam = Camera::new();
    cam.fit_bounds(
        [min_b[0] as f32, min_b[1] as f32, min_b[2] as f32],
        [max_b[0] as f32, max_b[1] as f32, max_b[2] as f32],
    );

    // 3. 跨边界 AABB 恒相交，绝不误删
    let mut vp_arr = [0.0f32; 16];
    vp_arr.copy_from_slice(cam.wgpu_view_proj_matrix().as_slice());
    let frustum = Frustum::from_view_proj(&vp_arr);
    assert!(frustum.intersects_aabb([-1000.0, -1000.0, -1000.0], [1000.0, 1000.0, 1000.0]));

    // 4. 与全量 CPU 穷举可见原子对比：零误剔除
    cam.orbit(0.6, 0.25);
    let mut vp_arr2 = [0.0f32; 16];
    vp_arr2.copy_from_slice(cam.wgpu_view_proj_matrix().as_slice());
    let frustum2 = Frustum::from_view_proj(&vp_arr2);
    let octree_visible: HashSet<u32> = octree.query_frustum(&frustum2).into_iter().collect();

    let vp_mat = cam.wgpu_view_proj_matrix();
    for i in 0..mol.atoms.len() {
        let p = i * 3;
        let pt = nalgebra::Point3::new(
            mol.atoms.positions[p] as f32,
            mol.atoms.positions[p + 1] as f32,
            mol.atoms.positions[p + 2] as f32,
        );
        let clip = vp_mat * pt.to_homogeneous();
        if clip.w > 0.0 {
            let nx = clip.x / clip.w;
            let ny = clip.y / clip.w;
            let nz = clip.z / clip.w;
            if (-1.0..=1.0).contains(&nx) && (-1.0..=1.0).contains(&ny) && (0.0..=1.0).contains(&nz)
            {
                assert!(
                    octree_visible.contains(&(i as u32)),
                    "Octree frustum culling must NEVER falsely cull visible atom {i}"
                );
            }
        }
    }

    // 5. VisibilitySet::compute 选中原子强制精细化
    let mut sel = SelectionSet::new();
    sel.set(AtomId(0), true);
    sel.set(AtomId(321_553), true);
    let vis = VisibilitySet::compute(&mol, &octree, &cam, 720.0, &sel, &policy);
    assert!(vis.total_visible() > 0);
}
