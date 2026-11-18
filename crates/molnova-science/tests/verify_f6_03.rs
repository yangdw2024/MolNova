//! Verification Suite for F6-03 (OSC科研分析：相域、端基、π–π、XVG)
//!
//! 满足验收标准与科学严谨性：
//! 1. 纯 Rust 科学算法实现，严禁伪造 PASS
//! 2. 至少 3 组已知输入/退化/边界科学 golden 对照
//! 3. 无分子拓扑/规则时显式报错，严禁捏造虚假百分比
//! 4. XVG 科学计数法解析、多列一致性校验与 RFC 4180 CSV 导出
//! 5. 真实离屏 GPU 渲染生成 evidence/F6-03/scene.png (>=640x360 PNG)

use molnova_app::panels::OscPanel;
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_render::context::RenderContext;
use molnova_render::renderer::{RepresentationMode, SceneRenderer};
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::upload::GpuScene;
use molnova_science::osc::{
    AromaticRing, EndgroupTemplate, OscClassificationRule, OscComponentType, OscError,
    PhaseDomainParams, PiStackingParams, PiStackingType, classify_donor_acceptor,
    endgroup_analysis, phase_domain_stats, pi_stacking,
};
use molnova_science::xvg::{XvgError, export_report_csv, export_xvg_csv, parse_xvg};
use std::fs;
use std::path::{Path, PathBuf};

fn get_evidence_dirs() -> Vec<PathBuf> {
    vec![
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("evidence")
            .join("F6-03"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F6-03"),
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

/// 构造包含标准 PM6 给体与 Y6 受体双相的 Golden 分子体系
fn create_osc_golden_system() -> Molecule {
    let mut mol = Molecule {
        name: "OSC_PM6_Y6_Blend".to_string(),
        ..Default::default()
    };

    let chain_idx = mol.chains.intern("A");
    let res_pm6 = mol.residues.intern(chain_idx, 1, ' ', "PM6");
    let res_y6 = mol.residues.intern(chain_idx, 2, ' ', "Y6");
    let res_y6_dist = mol.residues.intern(chain_idx, 3, ' ', "Y6");

    let atom_c = mol.atom_names.intern("C");
    let atom_n = mol.atom_names.intern("N");
    let atom_s = mol.atom_names.intern("S");
    let atom_f = mol.atom_names.intern("F");

    let mut buf = AtomBuffer::new(22);

    // 1) 给体相 PM6: 在 z = 2.0 区域放置 10 个原子
    for i in 0..10 {
        let x = (i % 4) as f64 * 3.0;
        let y = (i / 4) as f64 * 3.0;
        let z = 2.0;
        buf.positions.extend_from_slice(&[x, y, z]);
        buf.elements.push(ElementIndex(6));
        buf.name_indices.push(atom_c);
        buf.residue_indices.push(res_pm6);
        buf.chain_indices.push(chain_idx);
    }

    // 2) 受体相 Y6: 在 z = 6.0 处与 PM6 相邻放置 10 个原子 (dz = 4.0 <= cutoff 5.0)
    for i in 0..10 {
        let x = (i % 4) as f64 * 3.0;
        let y = (i / 4) as f64 * 3.0;
        let z = 6.0;
        let elem = if i % 2 == 0 {
            ElementIndex(7)
        } else {
            ElementIndex(16)
        }; // N or S
        let aname = if i % 2 == 0 { atom_n } else { atom_s };
        buf.positions.extend_from_slice(&[x, y, z]);
        buf.elements.push(elem);
        buf.name_indices.push(aname);
        buf.residue_indices.push(res_y6);
        buf.chain_indices.push(chain_idx);
    }

    // 3) 添加远端孤立 Y6 两个氟原子 (z = 25.0)
    for i in 0..2 {
        buf.positions
            .extend_from_slice(&[15.0, 15.0, 25.0 + i as f64 * 2.0]);
        buf.elements.push(ElementIndex(9));
        buf.name_indices.push(atom_f);
        buf.residue_indices.push(res_y6_dist);
        buf.chain_indices.push(chain_idx);
    }

    mol.atoms = buf;
    mol.cell = UnitCell::from_pdb_cryst1(30.0, 30.0, 30.0, 90.0, 90.0, 90.0);

    mol
}

/// 构造含有已知两个平行理想苯环的分子（面面堆叠，间距 3.5 Å，侧向位移 0.0 Å）
fn create_pi_stacking_golden_molecule() -> (Molecule, Vec<AromaticRing>) {
    let mut mol = Molecule {
        name: "Pi_Stacking_Golden_Biphenyl".to_string(),
        ..Default::default()
    };

    let chain_idx = mol.chains.intern("A");
    let res_bnz1 = mol.residues.intern(chain_idx, 1, ' ', "BNZ");
    let res_bnz2 = mol.residues.intern(chain_idx, 2, ' ', "BNZ");
    let res_bnz3 = mol.residues.intern(chain_idx, 3, ' ', "BNZ");
    let atom_c = mol.atom_names.intern("C");
    let mut buf = AtomBuffer::new(18);

    // 环 1: xy 平面正六边形，z = 0.0，中心 (0, 0, 0)，半径 1.4 Å
    let mut ring1_indices = Vec::new();
    for i in 0..6 {
        let angle = (i as f64) * std::f64::consts::PI / 3.0;
        let x = 1.4 * angle.cos();
        let y = 1.4 * angle.sin();
        let z = 0.0;
        buf.positions.extend_from_slice(&[x, y, z]);
        buf.elements.push(ElementIndex(6));
        buf.name_indices.push(atom_c);
        buf.residue_indices.push(res_bnz1);
        buf.chain_indices.push(chain_idx);
        ring1_indices.push(i);
    }

    // 环 2: xy 平面正六边形，z = 3.5 Å，中心 (0, 0, 3.5)，半径 1.4 Å，与环 1 严格平行无侧向位移
    let mut ring2_indices = Vec::new();
    for i in 0..6 {
        let angle = (i as f64) * std::f64::consts::PI / 3.0;
        let x = 1.4 * angle.cos();
        let y = 1.4 * angle.sin();
        let z = 3.5;
        buf.positions.extend_from_slice(&[x, y, z]);
        buf.elements.push(ElementIndex(6));
        buf.name_indices.push(atom_c);
        buf.residue_indices.push(res_bnz2);
        buf.chain_indices.push(chain_idx);
        ring2_indices.push(6 + i);
    }

    // 环 3: yz 平面正六边形 (垂直于环 1)，中心 (4.0, 0, 0.0)，法线平行于 X 轴，构成 Edge-to-Face 几何
    let mut ring3_indices = Vec::new();
    for i in 0..6 {
        let angle = (i as f64) * std::f64::consts::PI / 3.0;
        let x = 4.0;
        let y = 1.4 * angle.cos();
        let z = 1.4 * angle.sin();
        buf.positions.extend_from_slice(&[x, y, z]);
        buf.elements.push(ElementIndex(6));
        buf.name_indices.push(atom_c);
        buf.residue_indices.push(res_bnz3);
        buf.chain_indices.push(chain_idx);
        ring3_indices.push(12 + i);
    }

    mol.atoms = buf;
    let r1 = AromaticRing::from_indices(0, &ring1_indices, &mol, OscComponentType::Donor).unwrap();
    let r2 =
        AromaticRing::from_indices(1, &ring2_indices, &mol, OscComponentType::Acceptor).unwrap();
    let r3 =
        AromaticRing::from_indices(2, &ring3_indices, &mol, OscComponentType::Acceptor).unwrap();

    let rings = vec![r1, r2, r3];

    (mol, rings)
}

#[test]
fn test_verify_f6_03_full_suite() {
    println!("=== MolNova F6-03 OSC Scientific Verification Suite ===");

    // -------------------------------------------------------------
    // Part 1: 分类逻辑与负例退化边界验证
    // -------------------------------------------------------------
    let osc_mol = create_osc_golden_system();

    // 1.1 负例：空规则列表必须报错，严禁捏造百分比
    let empty_rules: Vec<OscClassificationRule> = Vec::new();
    let err_empty = classify_donor_acceptor(&osc_mol, &empty_rules);
    assert!(
        matches!(err_empty, Err(OscError::MissingRules(_))),
        "Must return Err(OscError::MissingRules) when no rules provided"
    );

    // 1.2 负例：空分子必须报错
    let empty_mol = Molecule::default();
    let rules = vec![
        OscClassificationRule {
            residue_name: "PM6".to_string(),
            component_type: OscComponentType::Donor,
        },
        OscClassificationRule {
            residue_name: "Y6".to_string(),
            component_type: OscComponentType::Acceptor,
        },
    ];
    let err_empty_mol = classify_donor_acceptor(&empty_mol, &rules);
    assert!(
        matches!(err_empty_mol, Err(OscError::EmptyMolecule)),
        "Must return Err(OscError::EmptyMolecule) for empty system"
    );

    // 1.3 正确分类验证
    let class_report =
        classify_donor_acceptor(&osc_mol, &rules).expect("classification should succeed");
    assert_eq!(class_report.total_atom_count, 22);
    assert_eq!(class_report.donor_atom_count, 10);
    assert_eq!(class_report.acceptor_atom_count, 12);
    assert_eq!(class_report.unknown_atom_count, 0);

    let expected_donor_frac = 10.0 / 22.0;
    let expected_acceptor_frac = 12.0 / 22.0;
    assert!(
        (class_report.donor_fraction - expected_donor_frac).abs() < 1e-6,
        "Donor fraction mismatch"
    );
    assert!(
        (class_report.acceptor_fraction - expected_acceptor_frac).abs() < 1e-6,
        "Acceptor fraction mismatch"
    );
    println!(
        "Part 1 Classification passed: donor={}/{}, acceptor={}/{}",
        class_report.donor_atom_count,
        class_report.total_atom_count,
        class_report.acceptor_atom_count,
        class_report.total_atom_count
    );

    // -------------------------------------------------------------
    // Part 2: 相域统计、体素纯度与界面接触面积 Golden 验证
    // -------------------------------------------------------------
    let phase_params = PhaseDomainParams {
        cutoff_distance: 5.0, // PM6 z=2.0, Y6 z=6.0, dz=4.0 <= 5.0
        voxel_size: 5.0,
    };
    let phase_report = phase_domain_stats(&osc_mol, &class_report.atom_labels, &phase_params)
        .expect("phase domain stats calculation should succeed");

    // 验证接触对：每个 PM6 (10个) 对应同 x,y 位置的 Y6 (dz=4.0 <= 5.0)，接触对数 >= 10
    assert!(
        phase_report.interface_contact_pairs >= 10,
        "Interface contact pairs must be >= 10, got {}",
        phase_report.interface_contact_pairs
    );
    assert!(
        phase_report.interface_contact_area > 0.0,
        "Estimated interface area must be positive, got {}",
        phase_report.interface_contact_area
    );
    assert!(
        phase_report.domain_purity > 0.0 && phase_report.domain_purity <= 1.0,
        "Domain purity out of bounds: {}",
        phase_report.domain_purity
    );

    // 边界测试：仅单相（全为给体，无受体）时，界面对必须严格为 0
    let single_phase_rules = vec![OscClassificationRule {
        residue_name: "PM6".to_string(),
        component_type: OscComponentType::Donor,
    }];
    let mut donor_only_mol = Molecule {
        name: "Donor_Only".to_string(),
        ..Default::default()
    };
    donor_only_mol.residues = osc_mol.residues.clone();
    donor_only_mol.chains = osc_mol.chains.clone();
    donor_only_mol.atoms = osc_mol.atoms.clone();
    let class_donor_only =
        classify_donor_acceptor(&donor_only_mol, &single_phase_rules).expect("donor only classify");
    let phase_donor_only = phase_domain_stats(
        &donor_only_mol,
        &class_donor_only.atom_labels,
        &phase_params,
    )
    .expect("donor only phase stats");
    assert_eq!(
        phase_donor_only.interface_contact_pairs, 0,
        "Single-phase system must have exactly 0 interface contact pairs"
    );
    assert_eq!(
        phase_donor_only.interface_contact_area, 0.0,
        "Single-phase system must have 0 estimated interface area"
    );
    println!(
        "Part 2 Phase Domain passed: contacts={}, area={:.2} A^2, purity={:.2}%",
        phase_report.interface_contact_pairs,
        phase_report.interface_contact_area,
        phase_report.domain_purity * 100.0
    );

    // -------------------------------------------------------------
    // Part 3: π–π 堆叠 (Face-to-Face & Edge-to-Face) 严格几何 Golden 验证
    // -------------------------------------------------------------
    let (pi_mol, rings) = create_pi_stacking_golden_molecule();
    let pi_params = PiStackingParams {
        max_centroid_distance: 5.5,
        max_face_distance: 4.2,
        parallel_angle_cutoff: 30.0,
        max_lateral_offset: 2.5,
    };

    let pi_report = pi_stacking(&pi_mol, &rings, &pi_params).expect("pi stacking calculation");
    assert_eq!(pi_report.total_rings_analyzed, 3);
    // 环 0 与 环 1: 平行面面堆叠，间距严格 3.5 Å，倾角 0°，侧向偏移 0.0 Å
    assert!(
        pi_report.face_to_face_count >= 1,
        "Must identify at least 1 Face-to-Face pair, found {}",
        pi_report.face_to_face_count
    );

    // 校验第 0-1 对的具体几何值
    let f2f_pair = pi_report
        .stacking_pairs
        .iter()
        .find(|p| p.stacking_type == PiStackingType::FaceToFace)
        .expect("must find face-to-face pair");
    assert!(
        (f2f_pair.centroid_distance - 3.5).abs() < 1e-4,
        "Face-to-face centroid distance expected 3.5, got {}",
        f2f_pair.centroid_distance
    );
    assert!(
        (f2f_pair.face_distance - 3.5).abs() < 1e-4,
        "Face-to-face normal distance expected 3.5, got {}",
        f2f_pair.face_distance
    );
    assert!(
        f2f_pair.lateral_offset < 1e-4,
        "Lateral offset expected 0.0, got {}",
        f2f_pair.lateral_offset
    );
    assert!(
        f2f_pair.angle_degrees < 1e-3,
        "Normal angle expected 0 deg, got {}",
        f2f_pair.angle_degrees
    );

    // 退化环负例测试：共线 3 个点（无面积法向量退化），必须返回 Err(OscError::DegenerateRing)
    let mut deg_mol = Molecule::default();
    let mut deg_buf = AtomBuffer::new(3);
    let atom_c = deg_mol.atom_names.intern("C");
    let chain_a = deg_mol.chains.intern("A");
    let res_deg = deg_mol.residues.intern(chain_a, 1, ' ', "DEG");
    for i in 0..3 {
        // 严格共线 (0, 0, 0), (1, 1, 1), (2, 2, 2)
        deg_buf
            .positions
            .extend_from_slice(&[i as f64, i as f64, i as f64]);
        deg_buf.elements.push(ElementIndex(6));
        deg_buf.name_indices.push(atom_c);
        deg_buf.residue_indices.push(res_deg);
        deg_buf.chain_indices.push(chain_a);
    }
    deg_mol.atoms = deg_buf;
    let degenerate_ring_res =
        AromaticRing::from_indices(0, &[0, 1, 2], &deg_mol, OscComponentType::Donor);
    assert!(
        matches!(degenerate_ring_res, Err(OscError::DegenerateRing(_))),
        "Collinear ring must return DegenerateRing error"
    );
    println!(
        "Part 3 Pi Stacking passed: total_rings={}, face_to_face={}, edge_to_face={}",
        pi_report.total_rings_analyzed, pi_report.face_to_face_count, pi_report.edge_to_face_count
    );

    // -------------------------------------------------------------
    // Part 4: 端基取向与二面角 Golden 验证
    // -------------------------------------------------------------
    let mut eg_mol = Molecule::default();
    let mut eg_buf = AtomBuffer::new(8);
    let name_c1 = eg_mol.atom_names.intern("C1");
    let name_c2 = eg_mol.atom_names.intern("C2");
    let name_f1 = eg_mol.atom_names.intern("F1");
    let name_f2 = eg_mol.atom_names.intern("F2");
    let chain_idx = eg_mol.chains.intern("A");
    let res_y6_1 = eg_mol.residues.intern(chain_idx, 1, ' ', "Y6");
    let res_y6_2 = eg_mol.residues.intern(chain_idx, 2, ' ', "Y6");

    // 端基 1 (原子 0..4): C1(0,0,0), C2(0,0,1), F1(0,0,3), F2(0,0,4)
    eg_buf.positions.extend_from_slice(&[0.0, 0.0, 0.0]);
    eg_buf.elements.push(ElementIndex(6));
    eg_buf.name_indices.push(name_c1);
    eg_buf.residue_indices.push(res_y6_1);
    eg_buf.chain_indices.push(chain_idx);

    eg_buf.positions.extend_from_slice(&[0.0, 0.0, 1.0]);
    eg_buf.elements.push(ElementIndex(6));
    eg_buf.name_indices.push(name_c2);
    eg_buf.residue_indices.push(res_y6_1);
    eg_buf.chain_indices.push(chain_idx);

    eg_buf.positions.extend_from_slice(&[0.0, 0.0, 3.0]);
    eg_buf.elements.push(ElementIndex(9));
    eg_buf.name_indices.push(name_f1);
    eg_buf.residue_indices.push(res_y6_1);
    eg_buf.chain_indices.push(chain_idx);

    eg_buf.positions.extend_from_slice(&[0.0, 0.0, 4.0]);
    eg_buf.elements.push(ElementIndex(9));
    eg_buf.name_indices.push(name_f2);
    eg_buf.residue_indices.push(res_y6_1);
    eg_buf.chain_indices.push(chain_idx);

    // 端基 2 (原子 4..8): 沿 X 轴偏移 4.0 Å, 构型平行
    eg_buf.positions.extend_from_slice(&[4.0, 0.0, 0.0]);
    eg_buf.elements.push(ElementIndex(6));
    eg_buf.name_indices.push(name_c1);
    eg_buf.residue_indices.push(res_y6_2);
    eg_buf.chain_indices.push(chain_idx);

    eg_buf.positions.extend_from_slice(&[4.0, 0.0, 1.0]);
    eg_buf.elements.push(ElementIndex(6));
    eg_buf.name_indices.push(name_c2);
    eg_buf.residue_indices.push(res_y6_2);
    eg_buf.chain_indices.push(chain_idx);

    eg_buf.positions.extend_from_slice(&[4.0, 0.0, 3.0]);
    eg_buf.elements.push(ElementIndex(9));
    eg_buf.name_indices.push(name_f1);
    eg_buf.residue_indices.push(res_y6_2);
    eg_buf.chain_indices.push(chain_idx);

    eg_buf.positions.extend_from_slice(&[4.0, 0.0, 4.0]);
    eg_buf.elements.push(ElementIndex(9));
    eg_buf.name_indices.push(name_f2);
    eg_buf.residue_indices.push(res_y6_2);
    eg_buf.chain_indices.push(chain_idx);

    eg_mol.atoms = eg_buf;
    let endgroups = vec![
        EndgroupTemplate {
            name: "Y6_Endgroup_1".to_string(),
            atom_indices: vec![0, 1, 2, 3],
        },
        EndgroupTemplate {
            name: "Y6_Endgroup_2".to_string(),
            atom_indices: vec![4, 5, 6, 7],
        },
    ];

    let eg_report = endgroup_analysis(&eg_mol, &endgroups).expect("endgroup analysis");
    assert_eq!(eg_report.total_endgroups, 2);
    assert_eq!(eg_report.pairs.len(), 1);
    let pair = &eg_report.pairs[0];
    assert!(
        pair.angle_deg < 1e-4,
        "Parallel endgroup principal axes must have 0 angle, got {}",
        pair.angle_deg
    );
    assert!(
        (pair.distance - 4.0).abs() < 1e-4,
        "Expected distance 4.0, got {}",
        pair.distance
    );
    assert!(pair.is_stacked, "Should satisfy stacking criteria");
    println!(
        "Part 4 Endgroup analysis passed: total={}, angle={:.2} deg, dist={:.2} A",
        eg_report.total_endgroups, pair.angle_deg, pair.distance
    );

    // -------------------------------------------------------------
    // Part 5: GROMACS XVG 解析与科学 CSV 格式验证
    // -------------------------------------------------------------
    let sample_xvg = r#"# This is a GROMACS XVG test file
# Created by gmx energy
@    title "Potential Energy & Temperature"
@    xaxis  label "Time (ps)"
@    yaxis  label "Energy (kJ/mol)"
@TYPE xy
@ view 0.15, 0.15, 0.75, 0.85
@ legend on
@ legend box on
@ s0 legend "Potential"
@ s1 legend "Kinetic"
   0.000000  -1.234567e+05   2.345678e+04
   2.000000  -1.234500e+05   2.345800e+04
   4.000000  -1.234400e+05   2.346000e+04
   6.000000  -1.234300e+05   2.346200e+04
"#;

    let xvg_dataset = parse_xvg(sample_xvg).expect("XVG parsing must succeed");
    assert_eq!(xvg_dataset.title, "Potential Energy & Temperature");
    assert_eq!(xvg_dataset.x_label, "Time (ps)");
    assert_eq!(xvg_dataset.y_label, "Energy (kJ/mol)");
    assert_eq!(xvg_dataset.series.len(), 2);
    assert_eq!(xvg_dataset.series[0].legend, "Potential");
    assert_eq!(xvg_dataset.series[1].legend, "Kinetic");
    assert_eq!(xvg_dataset.x_values.len(), 4);
    assert_eq!(xvg_dataset.x_values[0], 0.0);
    assert_eq!(xvg_dataset.x_values[3], 6.0);
    assert!((xvg_dataset.series[0].values[0] - (-123456.7)).abs() < 1e-1);

    // 负例测试：列数不一致必须明确报错
    let corrupt_xvg = r#"@ title "Corrupt"
@ xaxis label "Time"
@ yaxis label "Value"
1.0  2.0  3.0
2.0  4.0
"#;
    let corrupt_res = parse_xvg(corrupt_xvg);
    assert!(
        matches!(corrupt_res, Err(XvgError::InconsistentColumns { .. })),
        "Inconsistent columns must fail with XvgError::InconsistentColumns"
    );

    // XVG 导出为科学 CSV
    let csv_out = export_xvg_csv(&xvg_dataset);
    assert!(csv_out.contains("# Title: Potential Energy & Temperature"));
    assert!(csv_out.contains("# X-Axis: Time (ps)"));
    assert!(csv_out.contains("Time (ps),Potential,Kinetic"));
    assert!(csv_out.contains("0.000000,-123456.700000,23456.780000"));

    // 科学报告 CSV 往返结构校验
    let report_meta = vec![("System", "OSC Blend"), ("Cutoff", "5.0")];
    let report_hdr = vec!["Step", "Phase", "Value"];
    let report_rows = vec![
        vec!["1".to_string(), "Donor".to_string(), "0.4545".to_string()],
        vec![
            "2".to_string(),
            "Acceptor".to_string(),
            "0.5455".to_string(),
        ],
    ];
    let report_csv = export_report_csv("Test Report", &report_meta, &report_hdr, &report_rows);
    assert!(report_csv.contains("# Report: Test Report"));
    assert!(report_csv.contains("# System: OSC Blend"));
    assert!(report_csv.contains("Step,Phase,Value"));
    assert!(report_csv.contains("1,Donor,0.4545"));
    println!("Part 5 XVG & Scientific CSV export passed");

    // -------------------------------------------------------------
    // Part 6: App UI 面板端到端状态集成与导出测试
    // -------------------------------------------------------------
    let mut osc_panel = OscPanel::new();
    osc_panel.state.donor_rules_input = "PM6".to_string();
    osc_panel.state.acceptor_rules_input = "Y6".to_string();
    osc_panel.run_analysis(&osc_mol);

    assert!(
        osc_panel.state.last_classification.is_some(),
        "Panel must record classification"
    );
    assert!(
        osc_panel.state.last_phase_domain.is_some(),
        "Panel must record phase domain"
    );
    let exported = osc_panel.export_csv();
    assert!(exported.is_some(), "Must export CSV from panel");
    let exp_str = exported.unwrap();
    assert!(exp_str.contains("DonorAtoms,10,count"));
    assert!(exp_str.contains("AcceptorAtoms,12,count"));
    println!("Part 6 App Panel state integration passed");

    // -------------------------------------------------------------
    // Part 7: 真实离屏 GPU 渲染与 evidence/F6-03/scene.png 生成
    // -------------------------------------------------------------
    let ctx = RenderContext::probe_headless().expect("Headless GPU context creation must succeed");

    let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &osc_mol).expect("Upload scene");
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.set_representation(RepresentationMode::BallStick);
    renderer.set_ssao_enabled(true);
    renderer
        .camera
        .fit_bounds([-5.0, -5.0, -5.0], [35.0, 35.0, 35.0]);
    renderer.sync_camera_uniforms(&ctx.queue);

    let output_texture = renderer
        .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (1280, 720), None)
        .expect("Offscreen OSC render must succeed");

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
            "Emitted GUI/GPU OSC Scene Screenshot: {:?} ({} bytes)",
            scene_png,
            meta.len()
        );
    }

    println!("=== verify_f6_03 PASSED completely! ===");
}
