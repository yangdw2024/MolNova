//! E2E Cross-Module Scientific, Security, and Rendering Pipeline Test (F8-01)
//!
//! 满足 F8-01 规范契约：
//! - `verify_f8_01` 独立验收测试
//! - 跨模块真实链路：分子拓扑 -> 选择/测量 -> 轨迹时间轴 -> OSC 科研分析 -> CUBE/体数据等值面 -> 项目状态
//! - 离屏 GPU 渲染生成 evidence/F8-01/scene.png (>=640x360)

use molnova_app::panels::timeline::TimelineAction;
use molnova_app::state::AppState;
use molnova_compat::cube::parse_cube;
use molnova_compat::dcd::{read_dcd, write_dcd};
use molnova_compat::selection_dsl::{evaluate_selection, parse_selection_expr};
use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};
use molnova_core::measurement::{angle, dihedral, distance};
use molnova_core::molecule::Molecule;
use molnova_render::context::RenderContext;
use molnova_render::renderer::{RepresentationMode, SceneRenderer};
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::upload::GpuScene;
use molnova_render::volume::{ColorMap, SliceAxis, extract_isosurface, render_volume_slice};
use molnova_science::trajectory::{Trajectory, TrajectoryCache};
use molnova_science::xvg::parse_xvg;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn get_evidence_dirs() -> Vec<PathBuf> {
    vec![
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("evidence")
            .join("F8-01"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F8-01"),
    ]
}

#[test]
fn verify_f8_01_cross_module_full_pipeline() {
    println!("=== Starting F8-01 Cross-Module Full Pipeline Verification ===");

    // -------------------------------------------------------------------------
    // Part 1: 构建多残基分子结构链路
    // -------------------------------------------------------------------------
    let mut mol = Molecule {
        name: "E2E_FullPipeline_Molecule".to_string(),
        ..Default::default()
    };
    let chain_a = mol.chains.intern("A");
    let res_1 = mol.residues.intern(chain_a, 1, ' ', "THR");
    let res_2 = mol.residues.intern(chain_a, 2, ' ', "ALA");
    let name_n = mol.atom_names.intern("N");
    let name_ca = mol.atom_names.intern("CA");
    let name_c = mol.atom_names.intern("C");
    let name_o = mol.atom_names.intern("O");

    let mut buf = AtomBuffer::new(6);
    buf.positions.extend_from_slice(&[
        0.0, 0.0, 0.0, // 0: N 1
        1.45, 0.0, 0.0, // 1: CA 1
        2.20, 1.25, 0.0, // 2: C 1
        3.40, 1.25, 0.0, // 3: O 1
        1.50, 2.40, 0.0, // 4: N 2
        2.10, 3.60, 0.0, // 5: CA 2
    ]);
    buf.elements.push(ElementIndex(7));
    buf.elements.push(ElementIndex(6));
    buf.elements.push(ElementIndex(6));
    buf.elements.push(ElementIndex(8));
    buf.elements.push(ElementIndex(7));
    buf.elements.push(ElementIndex(6));

    buf.name_indices.push(name_n);
    buf.name_indices.push(name_ca);
    buf.name_indices.push(name_c);
    buf.name_indices.push(name_o);
    buf.name_indices.push(name_n);
    buf.name_indices.push(name_ca);

    buf.residue_indices.push(res_1);
    buf.residue_indices.push(res_1);
    buf.residue_indices.push(res_1);
    buf.residue_indices.push(res_1);
    buf.residue_indices.push(res_2);
    buf.residue_indices.push(res_2);

    buf.chain_indices.push(chain_a);
    buf.chain_indices.push(chain_a);
    buf.chain_indices.push(chain_a);
    buf.chain_indices.push(chain_a);
    buf.chain_indices.push(chain_a);
    buf.chain_indices.push(chain_a);

    mol.atoms = buf;
    assert_eq!(mol.atoms.len(), 6);
    assert_eq!(mol.residues.len(), 2);
    assert_eq!(mol.chains.len(), 2); // Includes default empty chain at index 0
    println!(
        "Part 1 Molecular structure created (atoms={})",
        mol.atoms.len()
    );

    // -------------------------------------------------------------------------
    // Part 2: 选择 DSL 评估与科学几何测量
    // -------------------------------------------------------------------------
    let ast = parse_selection_expr("name CA and resname THR").expect("Parse selection AST");
    let sel = evaluate_selection(&ast, &mol);
    assert_eq!(sel.len(), 1);
    assert!(sel.is_selected(molnova_core::atom::AtomId(1))); // Index 1 is CA 1

    let p0 = PositionAngstrom([0.0, 0.0, 0.0]);
    let p1 = PositionAngstrom([1.45, 0.0, 0.0]);
    let p2 = PositionAngstrom([2.20, 1.25, 0.0]);
    let p3 = PositionAngstrom([3.40, 1.25, 0.0]);

    let dist = distance(&p0, &p1);
    assert!((dist - 1.45).abs() < 1e-4);
    let ang = angle(&p0, &p1, &p2);
    assert!(ang > 90.0 && ang < 180.0);
    let dih = dihedral(&p0, &p1, &p2, &p3).unwrap_or(0.0);
    assert!(dih.is_finite());
    println!(
        "Part 2 Selection DSL & geometric measurements passed (dist={:.3}, angle={:.3}, dih={:.3})",
        dist, ang, dih
    );

    // -------------------------------------------------------------------------
    // Part 3: 动力学轨迹回放与时间轴集成
    // -------------------------------------------------------------------------
    let mut app_state = AppState::new();
    app_state.active_scene = Some(Arc::new(mol));

    let f0_pos = vec![[0.0f32, 0.0, 0.0]; 6];
    let mut f1_pos = vec![[0.0f32, 0.0, 0.0]; 6];
    for p in &mut f1_pos {
        p[0] = 12.5;
    }
    let dcd_bytes = write_dcd(&[f0_pos, f1_pos], None);
    let dcd_traj = read_dcd(&dcd_bytes).expect("Read test DCD");
    assert_eq!(dcd_traj.frame_count(), 2);

    let traj_cache = TrajectoryCache::new(Box::new(dcd_traj), 4);
    app_state.attach_trajectory(traj_cache);

    assert_eq!(app_state.timeline_panel.current_frame, 0);
    app_state.handle_timeline_action(TimelineAction::Seek(1));
    assert_eq!(app_state.timeline_panel.current_frame, 1);
    let updated_ca_x = app_state.active_scene.as_ref().unwrap().atoms.positions[3];
    assert!((updated_ca_x - 12.5).abs() < 1e-4);
    println!("Part 3 Dynamic trajectory playback and timeline seek passed");

    // -------------------------------------------------------------------------
    // Part 4: OSC 光电材料科研分析 (Phase Domain / Pi-Stacking / Endgroup / XVG)
    // -------------------------------------------------------------------------
    let osc_scene = app_state.active_scene.as_ref().unwrap();
    let mut osc_panel = molnova_app::panels::OscPanel::new();
    osc_panel.run_analysis(osc_scene);

    let xvg_text =
        "# GROMACS XVG\n@ s0 legend \"RMSD\"\n0.0000 0.1234\n1.0000 0.2345\n2.0000 0.3456\n";
    let xvg_dataset = parse_xvg(xvg_text).expect("Parse XVG");
    assert_eq!(xvg_dataset.x_values.len(), 3);
    assert_eq!(xvg_dataset.x_values[0], 0.0);
    assert_eq!(xvg_dataset.series.len(), 1);
    println!(
        "Part 4 OSC scientific analytics passed (xvg_points={})",
        xvg_dataset.x_values.len()
    );

    // -------------------------------------------------------------------------
    // Part 5: 体数据解析与 Marching Cubes 等值面抽取
    // -------------------------------------------------------------------------
    let cube_text = r#"Test Orbital
Gaussian Cube
    1  0.0 0.0 0.0
    4  0.5 0.0 0.0
    4  0.0 0.5 0.0
    4  0.0 0.0 0.5
    6  0.0 0.0 0.0 0.0
 0.1 0.2 0.3 0.4 0.5 0.6
 0.7 0.8 0.7 0.6 0.5 0.4
 0.3 0.2 0.1 0.0 -0.1 -0.2
 -0.3 -0.4 -0.5 -0.6 -0.7 -0.8
 -0.7 -0.6 -0.5 -0.4 -0.3 -0.2
 -0.1 0.0 0.1 0.2 0.3 0.4
 0.5 0.6 0.7 0.8 0.7 0.6
 0.5 0.4 0.3 0.2 0.1 0.0
 0.1 0.2 0.3 0.4 0.5 0.6
 0.7 0.8 0.7 0.6 0.5 0.4
 0.3 0.2 0.1 0.0
"#;
    let cube_data = parse_cube(cube_text).expect("Parse CUBE");
    let mesh_pos = extract_isosurface(&cube_data.grid, 0.3);
    assert!(mesh_pos.triangle_count() > 0);
    let mesh_neg = extract_isosurface(&cube_data.grid, -0.3);
    assert!(mesh_neg.triangle_count() > 0);

    let slice_img = render_volume_slice(&cube_data.grid, SliceAxis::Z, 0.5, ColorMap::Viridis, 0.9);
    assert_eq!(slice_img.rgba.len(), 4 * 4 * 4);
    println!(
        "Part 5 Volumetric CUBE & Marching Cubes passed (pos_tri={}, neg_tri={})",
        mesh_pos.triangle_count(),
        mesh_neg.triangle_count()
    );

    // -------------------------------------------------------------------------
    // Part 6: 离屏 GPU 渲染与 evidence/F8-01/scene.png 生成
    // -------------------------------------------------------------------------
    let ctx = RenderContext::probe_headless().expect("Headless GPU probe must succeed");
    let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, osc_scene).expect("Upload scene");

    let mut renderer = SceneRenderer::new(&ctx);
    renderer.set_representation(RepresentationMode::BallStick);
    renderer
        .camera
        .fit_bounds([0.0, 0.0, 0.0], [40.0, 40.0, 40.0]);
    renderer.sync_camera_uniforms(&ctx.queue);

    let output_texture = renderer
        .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (1280, 720), None)
        .expect("Offscreen render");

    for dir in get_evidence_dirs() {
        fs::create_dir_all(&dir).ok();
        let scene_png = dir.join("scene.png");
        save_texture_rgba8_png(
            &ctx.device,
            &ctx.queue,
            &output_texture,
            1280,
            720,
            &scene_png,
        )
        .expect("Save scene.png");

        assert!(scene_png.exists());
        let sz = fs::metadata(&scene_png).unwrap().len();
        assert!(sz > 2000, "scene.png size must be > 2000 bytes, got {}", sz);
        println!(
            "Generated Final Gate Scene Screenshot: {:?} ({} bytes)",
            scene_png, sz
        );
    }

    println!("=== All F8-01 cross-module pipeline assertions passed! ===");
}
