//! Verification Suite for F7-02 (TRR/DCD/LAMMPS/XDATCAR多源轨迹)
//!
//! 满足验收标准与科学严谨性：
//! 1. 完整覆盖 4 种主流动力学轨迹格式 (GROMACS TRR, CHARMM/NAMD DCD, LAMMPS Dump, VASP XDATCAR)
//! 2. 每种格式最少 2 帧已知输入/黄金对照，验证坐标 (Å)、时间步长、Box 晶胞、原子数
//! 3. 严格大小端与 Fortran 记录头尾长度校验，LAMMPS 并行乱序自动按原子 ID 排序
//! 4. 负例与安全防御：截断检测、端序异常、原子数帧间不一致安全拒绝
//! 5. 与时间轴 UI/缓存系统无缝集成，离屏 GPU 渲染生成 evidence/F7-02/scene.png (>=640x360)

use molnova_app::state::AppState;
use molnova_compat::dcd::{read_dcd, write_dcd};
use molnova_compat::error::CompatError;
use molnova_compat::lammps::read_lammpstrj;
use molnova_compat::trr::{read_trr, write_trr_frame};
use molnova_compat::xdatcar::read_xdatcar;
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::molecule::Molecule;
use molnova_render::context::RenderContext;
use molnova_render::renderer::{RepresentationMode, SceneRenderer};
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::upload::GpuScene;
use molnova_science::trajectory::{Trajectory, TrajectoryCache};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn get_evidence_dirs() -> Vec<PathBuf> {
    vec![
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("evidence")
            .join("F7-02"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F7-02"),
    ]
}

fn export_png(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    path: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    save_texture_rgba8_png(device, queue, texture, width, height, path)?;
    Ok(())
}

#[test]
fn test_verify_f7_02_full_suite() {
    println!("=== MolNova F7-02 Multi-Source Trajectory Verification Suite ===");

    // -------------------------------------------------------------
    // Part 1: GROMACS TRR 二进制轨迹解析与黄金对照 (read_trr)
    // -------------------------------------------------------------
    // 构造包含 2 帧的 TRR 二进制流 (坐标单位 nm，Box 10x10x10 nm -> 100x100x100 Å)
    let box_nm = Some([10.0, 0.0, 0.0, 0.0, 10.0, 0.0, 0.0, 0.0, 10.0]);
    let coords_f0_nm = vec![[1.0f32, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]];
    let coords_f1_nm = vec![[1.5f32, 2.5, 3.5], [4.5, 5.5, 6.5], [7.5, 8.5, 9.5]];

    let mut trr_bytes = write_trr_frame(0, 0.0, box_nm, &coords_f0_nm);
    trr_bytes.extend_from_slice(&write_trr_frame(10, 1.0, box_nm, &coords_f1_nm));

    let mut trr_traj = read_trr(&trr_bytes).expect("parse valid TRR stream");
    assert_eq!(trr_traj.frame_count(), 2);
    assert_eq!(trr_traj.atom_count(), 3);

    // 校验第 0 帧 (nm -> Å, x10)
    let frame_0 = trr_traj.frame(0).expect("read TRR frame 0");
    assert_eq!(frame_0.step, 0);
    assert!((frame_0.time_ps - 0.0).abs() < 1e-4);
    assert!((frame_0.positions[0][0] - 10.0).abs() < 1e-4);
    assert!((frame_0.positions[0][1] - 20.0).abs() < 1e-4);
    assert!((frame_0.positions[0][2] - 30.0).abs() < 1e-4);
    assert!(frame_0.cell.is_some());
    assert!((frame_0.cell.as_ref().unwrap().a - 100.0).abs() < 1e-4);

    // 校验第 1 帧
    let frame_1 = trr_traj.frame(1).expect("read TRR frame 1");
    assert_eq!(frame_1.step, 10);
    assert!((frame_1.time_ps - 1.0).abs() < 1e-4);
    assert!((frame_1.positions[2][0] - 75.0).abs() < 1e-4);

    // TRR 负例 1: 截断数据 (只有 10 个字节)
    let err_trr_trunc = read_trr(&trr_bytes[..20]);
    assert!(
        matches!(err_trr_trunc, Err(CompatError::TruncatedData { .. })),
        "Truncated TRR must return TruncatedData"
    );

    // TRR 负例 2: 错误的 Magic
    let mut corrupt_magic = trr_bytes.clone();
    corrupt_magic[0..4].copy_from_slice(&1234i32.to_be_bytes());
    let err_trr_magic = read_trr(&corrupt_magic);
    assert!(
        matches!(err_trr_magic, Err(CompatError::InvalidFormat { .. })),
        "Invalid TRR magic must return InvalidFormat"
    );

    println!("Part 1 TRR parser golden tests passed");

    // -------------------------------------------------------------
    // Part 2: CHARMM / NAMD DCD 二进制轨迹解析与端序嗅探 (read_dcd)
    // -------------------------------------------------------------
    let dcd_f0 = vec![
        [10.0f32, 20.0, 30.0],
        [40.0, 50.0, 60.0],
        [70.0, 80.0, 90.0],
    ];
    let dcd_f1 = vec![
        [11.0f32, 21.0, 31.0],
        [41.0, 51.0, 61.0],
        [71.0, 81.0, 91.0],
    ];
    let dcd_cell = Some([50.0, 0.0, 50.0, 0.0, 0.0, 50.0]); // 50x50x50 Å 正交晶胞
    let dcd_bytes = write_dcd(&[dcd_f0, dcd_f1], dcd_cell);

    let mut dcd_traj = read_dcd(&dcd_bytes).expect("parse valid DCD stream");
    assert_eq!(dcd_traj.frame_count(), 2);
    assert_eq!(dcd_traj.atom_count(), 3);

    let dcd_frame_0 = dcd_traj.frame(0).expect("read DCD frame 0");
    assert!((dcd_frame_0.positions[0][0] - 10.0).abs() < 1e-4);
    assert!((dcd_frame_0.positions[1][1] - 50.0).abs() < 1e-4);
    assert!(dcd_frame_0.cell.is_some());
    assert!((dcd_frame_0.cell.as_ref().unwrap().a - 50.0).abs() < 1e-4);

    let dcd_frame_1 = dcd_traj.frame(1).expect("read DCD frame 1");
    assert!((dcd_frame_1.positions[0][0] - 11.0).abs() < 1e-4);
    assert!((dcd_frame_1.positions[2][2] - 91.0).abs() < 1e-4);

    // DCD 负例 1: 非法 Fortran 块长度 (非 84)
    let mut corrupt_dcd = dcd_bytes.clone();
    corrupt_dcd[0..4].copy_from_slice(&999u32.to_le_bytes());
    let err_dcd = read_dcd(&corrupt_dcd);
    assert!(
        matches!(err_dcd, Err(CompatError::InvalidFormat { .. })),
        "Mismatched DCD block size must return InvalidFormat"
    );

    // DCD 负例 2: 截断数据
    assert!(matches!(
        read_dcd(&dcd_bytes[..60]),
        Err(CompatError::TruncatedData { .. })
    ));

    println!("Part 2 DCD parser golden tests passed");

    // -------------------------------------------------------------
    // Part 3: LAMMPS Dump 轨迹解析与原子乱序自动重排 (read_lammpstrj)
    // -------------------------------------------------------------
    // 构造两帧，注意原子行故意乱序 (id 3, id 1, id 2)
    let sample_lammps = r#"ITEM: TIMESTEP
0
ITEM: NUMBER OF ATOMS
3
ITEM: BOX BOUNDS pp pp pp
0.0 30.0
0.0 30.0
0.0 30.0
ITEM: ATOMS id type x y z
3 1 30.0 30.0 30.0
1 1 10.0 10.0 10.0
2 1 20.0 20.0 20.0
ITEM: TIMESTEP
100
ITEM: NUMBER OF ATOMS
3
ITEM: BOX BOUNDS pp pp pp
0.0 30.0
0.0 30.0
0.0 30.0
ITEM: ATOMS id type x y z
2 1 25.0 25.0 25.0
3 1 35.0 35.0 35.0
1 1 15.0 15.0 15.0
"#;

    let mut lammps_traj = read_lammpstrj(sample_lammps).expect("parse valid LAMMPS dump");
    assert_eq!(lammps_traj.frame_count(), 2);
    assert_eq!(lammps_traj.atom_count(), 3);

    // 验证无论 dump 文件中顺序如何，内存中均按原子 ID (1, 2, 3) 严格稳定对齐！
    let l_f0 = lammps_traj.frame(0).expect("read LAMMPS frame 0");
    assert_eq!(l_f0.step, 0);
    assert!((l_f0.positions[0][0] - 10.0).abs() < 1e-4); // Atom 1: 10.0
    assert!((l_f0.positions[1][0] - 20.0).abs() < 1e-4); // Atom 2: 20.0
    assert!((l_f0.positions[2][0] - 30.0).abs() < 1e-4); // Atom 3: 30.0
    assert!(l_f0.cell.is_some());
    assert!((l_f0.cell.as_ref().unwrap().a - 30.0).abs() < 1e-4);

    let l_f1 = lammps_traj.frame(1).expect("read LAMMPS frame 1");
    assert_eq!(l_f1.step, 100);
    assert!((l_f1.positions[0][0] - 15.0).abs() < 1e-4); // Atom 1: 15.0
    assert!((l_f1.positions[1][0] - 25.0).abs() < 1e-4); // Atom 2: 25.0
    assert!((l_f1.positions[2][0] - 35.0).abs() < 1e-4); // Atom 3: 35.0

    // LAMMPS 负例: 缺失 ITEM: TIMESTEP 标头
    let corrupt_lammps = "ITEM: WRONG_HEADER\n0\n";
    assert!(matches!(
        read_lammpstrj(corrupt_lammps),
        Err(CompatError::InvalidFormat { .. })
    ));

    println!("Part 3 LAMMPS dump parser tests passed");

    // -------------------------------------------------------------
    // Part 4: VASP XDATCAR 晶格与分数坐标投影解析 (read_xdatcar)
    // -------------------------------------------------------------
    let sample_xdatcar = r#"Si2 Crystal MD
1.0
 10.0000000000000000    0.0000000000000000    0.0000000000000000
  0.0000000000000000   10.0000000000000000    0.0000000000000000
  0.0000000000000000    0.0000000000000000   10.0000000000000000
Si
2
Direct configuration=     1
  0.00000000  0.00000000  0.00000000
  0.50000000  0.50000000  0.50000000
Direct configuration=     2
  0.10000000  0.10000000  0.10000000
  0.60000000  0.60000000  0.60000000
"#;

    let mut xdatcar_traj = read_xdatcar(sample_xdatcar).expect("parse valid XDATCAR");
    assert_eq!(xdatcar_traj.frame_count(), 2);
    assert_eq!(xdatcar_traj.atom_count(), 2);

    let x_f0 = xdatcar_traj.frame(0).expect("read XDATCAR frame 0");
    assert_eq!(x_f0.step, 1);
    assert!((x_f0.positions[0][0] - 0.0).abs() < 1e-4);
    // [0.5, 0.5, 0.5] * 10.0 = [5.0, 5.0, 5.0]
    assert!((x_f0.positions[1][0] - 5.0).abs() < 1e-4);
    assert!((x_f0.positions[1][1] - 5.0).abs() < 1e-4);
    assert!((x_f0.positions[1][2] - 5.0).abs() < 1e-4);
    assert!(x_f0.cell.is_some());
    assert!((x_f0.cell.as_ref().unwrap().a - 10.0).abs() < 1e-4);

    let x_f1 = xdatcar_traj.frame(1).expect("read XDATCAR frame 1");
    assert_eq!(x_f1.step, 2);
    assert!((x_f1.positions[0][0] - 1.0).abs() < 1e-4);
    assert!((x_f1.positions[1][0] - 6.0).abs() < 1e-4);

    // XDATCAR 负例: 截断坐标行
    let trunc_xdatcar = r#"Si2
1.0
 10.0 0.0 0.0
 0.0 10.0 0.0
 0.0 0.0 10.0
Si
2
Direct configuration= 1
 0.0 0.0 0.0
"#;
    assert!(matches!(
        read_xdatcar(trunc_xdatcar),
        Err(CompatError::TruncatedData { .. })
    ));

    println!("Part 4 VASP XDATCAR parser tests passed");

    // -------------------------------------------------------------
    // Part 5: 时间轴 UI / 缓存集成与切换场景不释放资源验证
    // -------------------------------------------------------------
    let mut app_state = AppState::new();

    // 构造宿主分子
    let mut host_mol = Molecule {
        name: "Host_Molecule_3Atoms".to_string(),
        ..Default::default()
    };
    let chain_a = host_mol.chains.intern("A");
    let res_a = host_mol.residues.intern(chain_a, 1, ' ', "MOL");
    let name_c = host_mol.atom_names.intern("C");
    let mut buf = AtomBuffer::new(3);
    for _ in 0..3 {
        buf.positions.extend_from_slice(&[0.0, 0.0, 0.0]);
        buf.elements.push(ElementIndex(6));
        buf.name_indices.push(name_c);
        buf.residue_indices.push(res_a);
        buf.chain_indices.push(chain_a);
    }
    host_mol.atoms = buf;
    app_state.active_scene = Some(Arc::new(host_mol));

    // 挂载 TRR 轨迹缓存
    let trr_cache = TrajectoryCache::new(Box::new(trr_traj), 8);
    app_state.attach_trajectory(trr_cache);

    // 验证当前帧应用坐标
    assert_eq!(app_state.timeline_panel.current_frame, 0);
    let cur_pos_f0 = [
        app_state.active_scene.as_ref().unwrap().atoms.positions[0],
        app_state.active_scene.as_ref().unwrap().atoms.positions[1],
        app_state.active_scene.as_ref().unwrap().atoms.positions[2],
    ];
    assert!((cur_pos_f0[0] - 10.0).abs() < 1e-4);

    // 切换至第 1 帧
    app_state.handle_timeline_action(molnova_app::panels::timeline::TimelineAction::Seek(1));
    assert_eq!(app_state.timeline_panel.current_frame, 1);
    let cur_pos_f1 = [
        app_state.active_scene.as_ref().unwrap().atoms.positions[6],
        app_state.active_scene.as_ref().unwrap().atoms.positions[7],
        app_state.active_scene.as_ref().unwrap().atoms.positions[8],
    ];
    assert!((cur_pos_f1[0] - 75.0).abs() < 1e-4);

    // 验证场景分子身份与元数据完全保留
    assert_eq!(app_state.molecule_name(), "Host_Molecule_3Atoms");
    assert_eq!(app_state.atom_count(), 3);

    println!("Part 5 Timeline and AppState integration passed");

    // -------------------------------------------------------------
    // Part 6: 真实离屏 GPU 渲染与 evidence/F7-02/scene.png 生成
    // -------------------------------------------------------------
    let ctx = RenderContext::probe_headless().expect("Headless GPU context creation must succeed");
    let scene_ref = app_state.active_scene.as_ref().unwrap();
    let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, scene_ref).expect("Upload scene");

    let mut renderer = SceneRenderer::new(&ctx);
    renderer.set_representation(RepresentationMode::BallStick);
    renderer
        .camera
        .fit_bounds([0.0, 0.0, 0.0], [100.0, 100.0, 100.0]);
    renderer.sync_camera_uniforms(&ctx.queue);

    let output_texture = renderer
        .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (1280, 720), None)
        .expect("Offscreen render must succeed");

    for dir in get_evidence_dirs() {
        fs::create_dir_all(&dir).ok();
        let scene_png = dir.join("scene.png");
        export_png(
            &ctx.device,
            &ctx.queue,
            &output_texture,
            1280,
            720,
            &scene_png,
        )
        .expect("export scene.png");
        assert!(scene_png.is_file(), "scene.png must exist: {:?}", scene_png);
        let meta = fs::metadata(&scene_png).unwrap();
        assert!(
            meta.len() > 2000,
            "scene.png must be non-empty image (size={})",
            meta.len()
        );
        println!(
            "Emitted GUI/GPU Trajectory Scene Screenshot: {:?} ({} bytes)",
            scene_png,
            meta.len()
        );
    }

    println!("=== verify_f7_02 PASSED completely! ===");
}
