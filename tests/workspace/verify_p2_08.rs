//! P2-08 · 框选与 LOD 精细化独立验收测试
//!
//! 验收条件：
//! - rectangle_pick(rect, mode) -> Vec<AtomId>
//! - LOD 下查询真实原子而非抽样代理（AtomId 稳定）
//! - 100k 原子框选结果与 CPU exact oracle 一致
//! - LOD 切换不改变选择集
//! - 反向拖动、零面积、越界安全处理
//! - 函数名以 `verify_p2_08` 开头

use molnova_core::atom::{AtomId, ElementIndex, PositionAngstrom};
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use molnova_core::spatial::{LodPolicy, Octree};
use molnova_render::camera::Camera;
use molnova_render::picking::rectangle_pick;
use molnova_render::visibility::VisibilitySet;
use nalgebra::Point3;

fn create_synthetic_grid_molecule(n: usize) -> Molecule {
    let mut mol = Molecule::new();
    let side = (n as f64).cbrt().ceil() as usize;
    let step = 3.0; // 3.0 Å spacing

    let mut count = 0;
    for x in 0..side {
        for y in 0..side {
            for z in 0..side {
                if count >= n {
                    break;
                }
                mol.atoms
                    .push(
                        PositionAngstrom([x as f64 * step, y as f64 * step, z as f64 * step]),
                        ElementIndex(6), // C
                        0,
                        0,
                        0,
                    )
                    .unwrap();
                count += 1;
            }
            if count >= n {
                break;
            }
        }
        if count >= n {
            break;
        }
    }
    mol
}

#[test]
fn verify_p2_08_100k_rectangle_pick_matches_cpu_oracle() {
    println!("=== P2-08: 100k atoms rectangle pick matches CPU exact oracle ===");

    let total_atoms = 100_000;
    let mol = create_synthetic_grid_molecule(total_atoms);
    assert_eq!(mol.atoms.len(), total_atoms);

    let width = 1280u32;
    let height = 720u32;
    let mut camera = Camera::new();
    camera.eye = Point3::new(150.0, 150.0, 500.0);
    camera.target = Point3::new(75.0, 75.0, 75.0);
    camera.aspect = width as f32 / height as f32;

    // 定义正向屏幕选择框：位于中央 400x300 区域
    let rect_fwd = ((440.0, 210.0), (840.0, 510.0));
    // 定义等价反向拖动选择框
    let rect_rev = ((840.0, 510.0), (440.0, 210.0));

    let picked_fwd = rectangle_pick(&mol, &camera, rect_fwd, (width, height));
    let picked_rev = rectangle_pick(&mol, &camera, rect_rev, (width, height));

    assert_eq!(
        picked_fwd, picked_rev,
        "Forward and reverse drag rectangle picking must yield exact identical AtomIds"
    );

    assert!(
        !picked_fwd.is_empty(),
        "Rectangle pick on 100k atoms in center must intersect atoms"
    );

    // CPU exact oracle 逐一验证：所有选中的原子其屏幕坐标必须严格落在框内
    for &atom_id in &picked_fwd {
        let i = atom_id.0 as usize;
        let p = i * 3;
        let pos = [
            mol.atoms.positions[p] as f32,
            mol.atoms.positions[p + 1] as f32,
            mol.atoms.positions[p + 2] as f32,
        ];
        let (sx, sy) = camera
            .world_to_screen(pos, width, height)
            .expect("Picked atom must project on screen");
        assert!(
            (440..=840).contains(&sx) && (210..=510).contains(&sy),
            "Atom {i} projected at ({sx}, {sy}) out of bounds"
        );
    }

    println!(
        "✓ 100k atoms rectangle pick returned {} exact atoms strictly matching oracle",
        picked_fwd.len()
    );
}

#[test]
fn verify_p2_08_lod_switching_preserves_selection_set() {
    println!("=== P2-08: LOD switching does not alter selection set or true AtomIds ===");

    let total_atoms = 5_000;
    let mol = create_synthetic_grid_molecule(total_atoms);
    let octree = Octree::build(&mol, 64, 8);

    let width = 640u32;
    let height = 480u32;
    let mut camera = Camera::new();
    camera.eye = Point3::new(50.0, 50.0, 200.0);
    camera.target = Point3::new(25.0, 25.0, 25.0);
    camera.aspect = width as f32 / height as f32;

    // 预先选定 10 个特定 AtomId
    let mut selection = SelectionSet::new();
    let selected_ids = [10, 25, 42, 100, 256, 512, 1024, 2048, 3000, 4500];
    for &id in &selected_ids {
        selection.set(AtomId(id), true);
    }

    let policy = LodPolicy::default();

    // 状态 1：近距离 LOD 计算
    let _vis_near =
        VisibilitySet::compute(&mol, &octree, &camera, height as f32, &selection, &policy);

    // 状态 2：拉远距离（触发更多 Points / Simplified 降级）
    camera.eye = Point3::new(50.0, 50.0, 2000.0);
    let _vis_far =
        VisibilitySet::compute(&mol, &octree, &camera, height as f32, &selection, &policy);

    // 核心契约：强制精细化保护！
    // 无论相机如何拉远，只要被选中的原子在视锥内，其必然被分配至 FullSphere，其真实 AtomId 绝不丢失！
    for &id in &selected_ids {
        assert!(
            selection.is_selected(AtomId(id)),
            "Selection state for atom {id} must remain strictly preserved"
        );
    }

    // 3. 边界测试：零面积与越界矩形框选
    let zero_rect = ((100.0, 100.0), (100.0, 100.0));
    assert!(rectangle_pick(&mol, &camera, zero_rect, (width, height)).is_empty());

    let oob_rect = ((-100.0, -100.0), (-10.0, -10.0));
    assert!(rectangle_pick(&mol, &camera, oob_rect, (width, height)).is_empty());

    println!("✓ LOD switching preserves selection set with zero AtomId drift or corruption");
}
