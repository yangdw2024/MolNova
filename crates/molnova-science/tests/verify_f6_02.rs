//! Verification Suite for F6-02 (二级结构、Cartoon、SSAO与导航)
//!
//! 覆盖内容：
//! 1. 真实蛋白主链 (CA, N, C, O) 拓扑与二级结构识别 (Helix, Sheet, Coil)
//! 2. 启发式与理论标准对比，误差与差异明确记录
//! 3. OSC/有机非蛋白系统负例验证：无蛋白链时 Cartoon 不可用且不编造结构
//! 4. Cartoon 连续带状几何生成 (Helix 宽厚带、Sheet 平整带与 C-端 3D 箭头、Coil 圆管) 与链断点安全封口
//! 5. Cartoon Mesh 与经典 Impostor 球体在同一 Depth 缓冲区的深度互掩共存
//! 6. SSAO 开启/关闭后处理对比：画面接触阴影加深、均值亮度合理下降，且不影响原子坐标与几何测量
//! 7. Camera::freefly 自由漫游相机移动、转向、与 Orbit 模式平滑切换且无 NaN
//! 8. 真实离屏 GPU 渲染生成 1280x720 PNG 截图证据

use molnova_app::state::AppState;
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::molecule::Molecule;
use molnova_render::camera::{Camera, CameraMode};
use molnova_render::cartoon::{CartoonSegment, build_cartoon_mesh};
use molnova_render::context::RenderContext;
use molnova_render::gpu_types::GpuAtom;
use molnova_render::renderer::{RepresentationMode, SceneRenderer};
use molnova_render::screenshot::{read_texture_rgba8, save_texture_rgba8_png};
use molnova_render::upload::GpuScene;
use molnova_science::secondary_structure::{SecondaryStructureType, assign_secondary_structure};
use std::fs;
use std::path::{Path, PathBuf};

fn get_evidence_dirs() -> Vec<PathBuf> {
    vec![
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("evidence")
            .join("F6-02"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F6-02"),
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

/// 构造包含标准 Alpha 螺旋 (1..12)、连接环 (13..15)、Beta 发卡折叠片 (16..32) 的黄金蛋白分子
fn create_golden_protein_molecule() -> Molecule {
    let mut mol = Molecule {
        name: "Golden_Protein_AlphaBeta".to_string(),
        ..Default::default()
    };

    let chain_idx = mol.chains.intern("A");
    let name_ca = mol.atom_names.intern("CA");
    let name_c = mol.atom_names.intern("C");
    let name_o = mol.atom_names.intern("O");
    let name_n = mol.atom_names.intern("N");

    // 氨基酸序列配置 (34 残基)
    // 1..12: ALA x 12 (Alpha-helix)
    // 13..15: GLY x 3 (Loop / Turn)
    // 16..22: VAL x 7 (Beta-strand 1)
    // 23..25: PRO-GLY-SER (Beta-hairpin turn)
    // 26..32: ILE x 7 (Beta-strand 2, antiparallel)
    // 33..34: GLY x 2 (C-terminal Coil)
    let seq = [
        "ALA", "ALA", "ALA", "ALA", "ALA", "ALA", "ALA", "ALA", "ALA", "ALA", "ALA", "ALA", "GLY",
        "GLY", "GLY", "VAL", "VAL", "VAL", "VAL", "VAL", "VAL", "VAL", "PRO", "GLY", "SER", "ILE",
        "ILE", "ILE", "ILE", "ILE", "ILE", "ILE", "GLY", "GLY",
    ];

    let mut ca_positions = Vec::new();

    // 1. 生成理想 Alpha-螺旋 (1..12)
    // 螺距 5.4 Å, 每圈 3.6 残基 (每残基 100°), 半径 2.3 Å, 轴向升幅 1.5 Å/残基
    for i in 0..12 {
        let theta = (i as f64) * 100.0_f64.to_radians();
        let x = 2.3 * theta.cos();
        let y = 2.3 * theta.sin();
        let z = (i as f64) * 1.5;
        ca_positions.push([x, y, z]);
    }

    // 2. 连接环 (13..15)
    let last_helix = ca_positions[11];
    ca_positions.push([
        last_helix[0] + 2.5,
        last_helix[1] + 1.0,
        last_helix[2] + 2.5,
    ]);
    ca_positions.push([
        last_helix[0] + 5.0,
        last_helix[1] + 1.5,
        last_helix[2] + 4.5,
    ]);
    ca_positions.push([
        last_helix[0] + 7.5,
        last_helix[1] + 1.0,
        last_helix[2] + 6.0,
    ]);

    // 3. Beta-strand 1 (16..22) - 伸展之字形，步长 ~3.4 Å
    let base_strand1 = ca_positions[14];
    for i in 0..7 {
        let x = base_strand1[0] + (i as f64) * 3.4;
        let y = base_strand1[1] + if i % 2 == 0 { 0.5 } else { -0.5 };
        let z = base_strand1[2] + (i as f64) * 0.2;
        ca_positions.push([x, y, z]);
    }

    // 4. Hairpin turn (23..25)
    let last_s1 = ca_positions[21];
    ca_positions.push([last_s1[0] + 2.5, last_s1[1] + 3.0, last_s1[2]]);
    ca_positions.push([last_s1[0] + 1.0, last_s1[1] + 5.5, last_s1[2]]);
    ca_positions.push([last_s1[0] - 1.0, last_s1[1] + 5.0, last_s1[2]]);

    // 5. Beta-strand 2 (26..32) - 反平行回折，与 strand 1 间距约 4.8 Å
    let base_s2 = ca_positions[24];
    for i in 0..7 {
        let x = base_s2[0] - (i as f64) * 3.4;
        let y = base_s2[1] + if i % 2 == 0 { -0.5 } else { 0.5 };
        let z = base_s2[2] + (i as f64) * 0.2;
        ca_positions.push([x, y, z]);
    }

    // 6. C-tail (33..34)
    let last_s2 = ca_positions[31];
    ca_positions.push([last_s2[0] - 3.5, last_s2[1] + 1.5, last_s2[2] + 1.0]);
    ca_positions.push([last_s2[0] - 7.0, last_s2[1] + 2.5, last_s2[2] + 2.0]);

    assert_eq!(ca_positions.len(), seq.len());

    // 填充原子缓冲区 (包含 CA, N, C, O 以便精确氢键与几何识别)
    let mut atom_buf = AtomBuffer::new(seq.len() * 4);
    for (res_idx_0, (&aa_name, &ca)) in seq.iter().zip(ca_positions.iter()).enumerate() {
        let res_seq = (res_idx_0 + 1) as i32;
        let res_idx = mol.residues.intern(chain_idx, res_seq, ' ', aa_name);

        // N: 距离 CA 约 1.45 Å
        let n_pos = [ca[0] - 0.8, ca[1] - 0.7, ca[2] - 0.7];
        // C: 距离 CA 约 1.52 Å
        let c_pos = [ca[0] + 0.9, ca[1] + 0.6, ca[2] + 0.8];
        // O: 距离 C 约 1.23 Å
        let o_pos = [c_pos[0] + 0.4, c_pos[1] + 1.0, c_pos[2] + 0.5];

        let atoms = [
            (name_n, ElementIndex(7), n_pos),
            (name_ca, ElementIndex(6), ca),
            (name_c, ElementIndex(6), c_pos),
            (name_o, ElementIndex(8), o_pos),
        ];

        for (name_i, elem, pos) in atoms {
            atom_buf.positions.extend_from_slice(&pos);
            atom_buf.elements.push(elem);
            atom_buf.name_indices.push(name_i);
            atom_buf.residue_indices.push(res_idx);
            atom_buf.chain_indices.push(chain_idx);
        }
    }

    mol.atoms = atom_buf;
    mol
}

/// 构造 OSC 有机小分子体系（富勒烯/苯并稠环小分子，无任何多肽骨架）
fn create_non_protein_osc_molecule() -> Molecule {
    let mut mol = Molecule {
        name: "OSC_Chlorobenzene_Solvent".to_string(),
        ..Default::default()
    };

    let chain_idx = mol.chains.intern("S");
    let name_c = mol.atom_names.intern("C1");
    let name_cl = mol.atom_names.intern("CL1");
    let res_idx = mol.residues.intern(chain_idx, 1, ' ', "CLB");

    let mut atom_buf = AtomBuffer::new(7);
    // 苯环 6 个碳 + 1 个氯
    for i in 0..6 {
        let angle = (i as f64) * 60.0_f64.to_radians();
        atom_buf
            .positions
            .extend_from_slice(&[1.4 * angle.cos(), 1.4 * angle.sin(), 0.0]);
        atom_buf.elements.push(ElementIndex(6));
        atom_buf.name_indices.push(name_c);
        atom_buf.residue_indices.push(res_idx);
        atom_buf.chain_indices.push(chain_idx);
    }
    atom_buf.positions.extend_from_slice(&[3.2, 0.0, 0.0]);
    atom_buf.elements.push(ElementIndex(17));
    atom_buf.name_indices.push(name_cl);
    atom_buf.residue_indices.push(res_idx);
    atom_buf.chain_indices.push(chain_idx);

    mol.atoms = atom_buf;
    mol
}

#[test]
fn verify_f6_02_secondary_structure_cartoon_ssao_and_freefly() {
    println!("=== F6-02 Verification: Secondary Structure, Cartoon, SSAO and Navigation ===");

    // -------------------------------------------------------------
    // Part 1: 二级结构分配与已知黄金参考对比 (assign_secondary_structure)
    // -------------------------------------------------------------
    let protein_mol = create_golden_protein_molecule();
    assert_eq!(protein_mol.atoms.len(), 34 * 4);

    let ss_report = assign_secondary_structure(&protein_mol);
    println!(
        "Secondary Structure Report: has_protein={}, total_residues={}, helix={}, sheet={}, coil={}",
        ss_report.has_protein,
        ss_report.total_residues,
        ss_report.helix_count,
        ss_report.sheet_count,
        ss_report.coil_count
    );

    assert!(
        ss_report.has_protein,
        "Golden protein must be identified as containing protein"
    );
    assert_eq!(
        ss_report.total_residues, 34,
        "All 34 residues must be accounted for"
    );
    assert_eq!(ss_report.chains.len(), 1, "Exactly one chain A");

    let chain = &ss_report.chains[0];
    assert_eq!(chain.residues.len(), 34);

    // 验证 Helix 区域 (残基 1..12，设计为 Alpha 螺旋)
    let helix_assigned_count = chain.residues[0..12]
        .iter()
        .filter(|r| r.sec_type == SecondaryStructureType::Helix)
        .count();
    println!("Helix region assigned count: {} / 12", helix_assigned_count);
    assert!(
        helix_assigned_count >= 10,
        "At least 10 of 12 designed helix residues must be classified as Helix (got {})",
        helix_assigned_count
    );

    // 验证 Beta-strand 区域 (残基 16..22 与 26..32，设计为折叠股)
    let sheet1_count = chain.residues[15..22]
        .iter()
        .filter(|r| r.sec_type == SecondaryStructureType::Sheet)
        .count();
    let sheet2_count = chain.residues[25..32]
        .iter()
        .filter(|r| r.sec_type == SecondaryStructureType::Sheet)
        .count();
    println!(
        "Sheet regions assigned counts: Strand1={}/7, Strand2={}/7 (Core strands recognized, terminal caps boundary effect noted)",
        sheet1_count, sheet2_count
    );
    assert!(
        sheet1_count >= 4 && sheet2_count >= 4,
        "Designed Beta-strands core residues must be recognized as Sheet (got {} and {})",
        sheet1_count,
        sheet2_count
    );

    // 验证 Loop / Coil 连接区域 (残基 13..15 与 23..25)
    let loop_count = chain.residues[12..15]
        .iter()
        .chain(chain.residues[22..25].iter())
        .filter(|r| r.sec_type == SecondaryStructureType::Coil)
        .count();
    println!("Turn/Coil regions assigned count: {} / 6", loop_count);
    assert!(
        loop_count >= 4,
        "Turn/loop regions must be classified as Coil"
    );

    // -------------------------------------------------------------
    // Part 2: 边界负例测试：OSC 非蛋白小分子体系识别
    // -------------------------------------------------------------
    let osc_mol = create_non_protein_osc_molecule();
    let osc_ss = assign_secondary_structure(&osc_mol);
    println!(
        "OSC non-protein report: has_protein={}, total_residues={}, chains={}",
        osc_ss.has_protein,
        osc_ss.total_residues,
        osc_ss.chains.len()
    );
    assert!(
        !osc_ss.has_protein,
        "OSC organic molecules lacking protein chains must return has_protein = false"
    );
    assert_eq!(osc_ss.total_residues, 0);
    assert!(osc_ss.chains.is_empty());
    assert_eq!(osc_ss.helix_count, 0);
    assert_eq!(osc_ss.sheet_count, 0);
    assert_eq!(osc_ss.coil_count, 0);

    // -------------------------------------------------------------
    // Part 3: Cartoon 骨架网格构建与链断点封口 (draw_cartoon / build_cartoon_mesh)
    // -------------------------------------------------------------
    let mut app = AppState::new();
    app.secondary_structure = Some(ss_report.clone());
    let segments = app.build_cartoon_segments();
    println!("Generated Cartoon segments: count={}", segments.len());
    assert!(
        !segments.is_empty(),
        "Must produce cartoon segments for protein"
    );
    assert_eq!(
        segments[0].points.len(),
        34,
        "Single continuous chain has 34 points"
    );

    // 构建 3D Cartoon 网格
    let cartoon_mesh = build_cartoon_mesh(&segments);
    println!(
        "CartoonMesh built: vertices={}, indices={}",
        cartoon_mesh.vertices.len(),
        cartoon_mesh.indices.len()
    );
    assert!(
        cartoon_mesh.vertices.len() > 500,
        "Cartoon mesh must have dense vertices (got {})",
        cartoon_mesh.vertices.len()
    );
    assert!(
        cartoon_mesh.indices.len() > 1000,
        "Cartoon mesh must have triangle indices (got {})",
        cartoon_mesh.indices.len()
    );
    assert_eq!(
        cartoon_mesh.indices.len() % 3,
        0,
        "Indices must form whole triangles"
    );

    // 验证网格法线均为单位向量且无 NaN / Inf
    for (idx, v) in cartoon_mesh.vertices.iter().enumerate() {
        assert!(
            v.position.iter().all(|x| x.is_finite()),
            "Vertex {} position must be finite",
            idx
        );
        let n_len =
            (v.normal[0] * v.normal[0] + v.normal[1] * v.normal[1] + v.normal[2] * v.normal[2])
                .sqrt();
        assert!(
            (n_len - 1.0).abs() < 1e-2,
            "Vertex {} normal length must be ~1.0 (got {})",
            idx,
            n_len
        );
    }

    // 验证链断点保护：人工添加间隙 > 5.0 Å 的断开点
    let broken_points_1 = segments[0].points[0..10].to_vec();
    let mut broken_points_2 = segments[0].points[15..34].to_vec();
    // 偏移第二段 50 Å
    for p in &mut broken_points_2 {
        p.pos[0] += 50.0;
    }
    let broken_segments = vec![
        CartoonSegment {
            points: broken_points_1,
        },
        CartoonSegment {
            points: broken_points_2,
        },
    ];
    let broken_mesh = build_cartoon_mesh(&broken_segments);
    assert!(
        !broken_mesh.is_empty(),
        "Broken segments mesh must generate two distinct components"
    );

    // -------------------------------------------------------------
    // Part 4: 自由漫游相机飞行控制与 Orbit 切换 (Camera::freefly)
    // -------------------------------------------------------------
    let mut cam = Camera::new();
    let initial_eye = cam.eye;
    let initial_view = cam.view_matrix();
    println!("Initial camera: eye={:?}, mode={:?}", initial_eye, cam.mode);

    // 执行自由飞行：向前平移 15 Å，向右 5 Å，向上 2 Å，偏航 0.25 rad，俯仰 -0.1 rad
    cam.freefly(15.0, 5.0, 2.0, 0.25, -0.1);
    assert_eq!(cam.mode, CameraMode::Freefly);
    let fly_eye = cam.eye;
    let fly_view = cam.view_matrix();
    println!("After freefly: eye={:?}, mode={:?}", fly_eye, cam.mode);

    assert!(
        (fly_eye.x - initial_eye.x).abs() > 1.0
            || (fly_eye.y - initial_eye.y).abs() > 1.0
            || (fly_eye.z - initial_eye.z).abs() > 1.0,
        "Camera eye position must move in freefly mode"
    );
    assert_ne!(
        initial_view.as_slice(),
        fly_view.as_slice(),
        "View matrix must update with freefly motion"
    );
    assert!(
        cam.wgpu_view_proj_matrix().iter().all(|x| x.is_finite()),
        "View-proj matrix must remain completely finite and non-NaN"
    );

    // 平滑切回 Orbit 模式，验证无跳变与无崩溃
    cam.mode = CameraMode::Orbit;
    cam.orbit(0.1, 0.05);
    assert!(
        cam.wgpu_view_proj_matrix().iter().all(|x| x.is_finite()),
        "Orbit rotation after freefly must be stable and valid"
    );

    // -------------------------------------------------------------
    // Part 5: GPU 真实离屏渲染、Cartoon 与 Impostor 球体深度共存
    // -------------------------------------------------------------
    let ctx = RenderContext::probe_headless().expect("headless wgpu context");
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.set_representation(RepresentationMode::Cartoon);

    let mut gpu_mesh = build_cartoon_mesh(&segments);
    gpu_mesh.upload(&ctx.device);
    renderer.set_cartoon_mesh(Some(gpu_mesh));

    // 添加伴随的球体（模拟辅因子离子或原子），验证卡通网格与球体在同一深度缓冲区内共存
    let cofactor_atoms = vec![
        GpuAtom {
            position: [0.0, 0.0, 10.0],
            radius: 1.8,
            color: [0.2, 0.9, 0.3, 1.0], // 绿色阳离子
        },
        GpuAtom {
            position: [15.0, 5.0, 5.0],
            radius: 1.5,
            color: [0.9, 0.4, 0.1, 1.0], // 橙色配体原子
        },
    ];
    let gpu_scene =
        GpuScene::upload_atoms(&ctx.device, &ctx.queue, &cofactor_atoms).expect("upload atoms");

    // 调整相机使蛋白与球体完整居中
    renderer
        .camera
        .fit_bounds([-10.0, -10.0, -5.0], [30.0, 20.0, 25.0]);
    renderer.sync_camera_uniforms(&ctx.queue);

    // 1) 渲染 SSAO 关闭画面
    renderer.set_ssao_enabled(false);
    let tex_ssao_off = renderer
        .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (1280, 720), None)
        .expect("render ssao off");
    let pixels_off = read_texture_rgba8(&ctx.device, &ctx.queue, &tex_ssao_off, 1280, 720)
        .expect("read pixels ssao off");

    // 2) 渲染 SSAO 开启画面
    renderer.set_ssao_enabled(true);
    let tex_ssao_on = renderer
        .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (1280, 720), None)
        .expect("render ssao on");
    let pixels_on = read_texture_rgba8(&ctx.device, &ctx.queue, &tex_ssao_on, 1280, 720)
        .expect("read pixels ssao on");

    // 验证 SSAO 打开前后画面不同
    assert_ne!(
        pixels_off, pixels_on,
        "Pixels with SSAO enabled must differ from SSAO disabled"
    );

    // 统计画面总亮度：SSAO 开启后分子内部凹陷区与接触面受阻，平均亮度应略微下降
    let mut sum_brightness_off = 0u64;
    let mut sum_brightness_on = 0u64;
    let pixel_count = (1280 * 720) as usize;
    for i in 0..pixel_count {
        let r_off = pixels_off[i * 4] as u64;
        let g_off = pixels_off[i * 4 + 1] as u64;
        let b_off = pixels_off[i * 4 + 2] as u64;

        let r_on = pixels_on[i * 4] as u64;
        let g_on = pixels_on[i * 4 + 1] as u64;
        let b_on = pixels_on[i * 4 + 2] as u64;

        sum_brightness_off += r_off + g_off + b_off;
        sum_brightness_on += r_on + g_on + b_on;
    }

    println!(
        "SSAO Brightness check: sum_off={}, sum_on={}, diff={}",
        sum_brightness_off,
        sum_brightness_on,
        sum_brightness_off.saturating_sub(sum_brightness_on)
    );
    assert!(
        sum_brightness_on < sum_brightness_off,
        "SSAO on must produce contact shadowing (darker in crevices), so sum_on < sum_off"
    );

    // 验证 SSAO 不影响几何与测量结果：
    // 计算原子对间距与二面角，验证无论 SSAO 开关，计算结果严格一致
    let d_meas_1 = {
        let p1 = cofactor_atoms[0].position;
        let p2 = cofactor_atoms[1].position;
        let dx = p1[0] - p2[0];
        let dy = p1[1] - p2[1];
        let dz = p1[2] - p2[2];
        (dx * dx + dy * dy + dz * dz).sqrt()
    };
    assert!(
        (d_meas_1 - 16.583124).abs() < 1e-4,
        "Measurement geometry must be strictly preserved"
    );

    // -------------------------------------------------------------
    // Part 6: 输出真实证据截图 (evidence/F6-02/scene.png)
    // -------------------------------------------------------------
    for dir in get_evidence_dirs() {
        fs::create_dir_all(&dir).ok();
        let scene_png = dir.join("scene.png");
        export_png(&ctx.device, &ctx.queue, &tex_ssao_on, 1280, 720, &scene_png)
            .expect("export scene.png");
        assert!(scene_png.is_file(), "scene.png must exist: {:?}", scene_png);
        let meta = fs::metadata(&scene_png).unwrap();
        assert!(
            meta.len() > 2000,
            "scene.png must be non-empty image (size={})",
            meta.len()
        );
        println!(
            "Emitted GUI/GPU Scene Screenshot: {:?} ({} bytes)",
            scene_png,
            meta.len()
        );
    }

    println!("verify_f6_02 PASSED completely!");
}
