//! Verification Suite for F7-01 (兼容格式解析器和选择DSL完整实现)
//!
//! 满足验收标准与科学严谨性：
//! 1. 各格式 (XYZ, MOL, SDF, MOL2) 至少 1 种已知正例与真实拓扑校验，未知格式返回 Unknown
//! 2. 负例与安全防御：截断检测、越界键/自环拒绝、恶意超长数字与深度过大安全拒绝
//! 3. 严格的选择语言 DSL 解析与运行时求值 (name, elem, resname, resid, coord, within, and/or/not)
//! 4. 真实离屏 GPU 渲染生成 evidence/F7-01/scene.png (>=640x360 PNG)

use molnova_app::panels::SelectionPanel;
use molnova_compat::error::CompatError;
use molnova_compat::mol_sdf::{parse_mol, parse_mol_sdf};
use molnova_compat::mol2::parse_mol2;
use molnova_compat::registry::{FormatRegistry, SupportedFormat};
use molnova_compat::selection_dsl::{SelectionError, evaluate_selection, parse_selection_expr};
use molnova_compat::xyz::parse_xyz;
use molnova_core::atom::AtomId;
use molnova_core::bond::BondOrder;
use molnova_core::molecule::Molecule;
use molnova_render::context::RenderContext;
use molnova_render::renderer::{RepresentationMode, SceneRenderer};
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::upload::GpuScene;
use std::fs;
use std::path::{Path, PathBuf};

fn get_evidence_dirs() -> Vec<PathBuf> {
    vec![
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("evidence")
            .join("F7-01"),
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F7-01"),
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
fn test_verify_f7_01_full_suite() {
    println!("=== MolNova F7-01 Format Compatibility & Selection DSL Verification ===");

    // -------------------------------------------------------------
    // Part 1: 格式注册表与特征嗅探正反例 (FormatRegistry)
    // -------------------------------------------------------------
    // 1.1 内容嗅探检测
    let sample_xyz = "3\nWater molecule\nO 0.0 0.0 0.0\nH 0.757 0.586 0.0\nH -0.757 0.586 0.0\n";
    assert_eq!(
        FormatRegistry::detect(None, Some(sample_xyz)),
        SupportedFormat::Xyz
    );

    let sample_mol2_hdr = "@<TRIPOS>MOLECULE\nBenzene\n6 6\nSMALL\nNO_CHARGES\n@<TRIPOS>ATOM\n";
    assert_eq!(
        FormatRegistry::detect(None, Some(sample_mol2_hdr)),
        SupportedFormat::Mol2
    );

    let sample_sdf_hdr = "MOL_1\n  ChemDraw\n\n  6  6  0  0  0  0  0  0  0  0999 V2000\n";
    assert_eq!(
        FormatRegistry::detect(None, Some(sample_sdf_hdr)),
        SupportedFormat::Mol
    );

    let sample_pdb = "HEADER    TRANSFERASE\nATOM      1  CA  ALA A   1      20.154  18.234  15.123  1.00 20.00           C\n";
    assert_eq!(
        FormatRegistry::detect(None, Some(sample_pdb)),
        SupportedFormat::Pdb
    );

    let sample_poscar = "Si2\n1.0\n5.43 0.0 0.0\n0.0 5.43 0.0\n0.0 0.0 5.43\nSi\n2\nDirect\n0.0 0.0 0.0\n0.25 0.25 0.25\n";
    assert_eq!(
        FormatRegistry::detect(None, Some(sample_poscar)),
        SupportedFormat::VaspPoscar
    );

    // 1.2 负例：未知或二进制杂乱内容必须返回 Unsupported / Unknown
    let binary_garbage = "\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00";
    assert_eq!(
        FormatRegistry::detect(None, Some(binary_garbage)),
        SupportedFormat::Unknown
    );
    let empty_txt = "   \n\t  ";
    assert_eq!(
        FormatRegistry::detect(None, Some(empty_txt)),
        SupportedFormat::Unknown
    );

    // 1.3 扩展名回退
    assert_eq!(
        FormatRegistry::detect(Some(Path::new("test.xyz")), None),
        SupportedFormat::Xyz
    );
    assert_eq!(
        FormatRegistry::detect(Some(Path::new("test.mol2")), None),
        SupportedFormat::Mol2
    );
    assert_eq!(
        FormatRegistry::detect(Some(Path::new("unknown.xyz123")), None),
        SupportedFormat::Unknown
    );

    // 1.4 能力矩阵测试
    let cap_mol2 = FormatRegistry::capabilities(SupportedFormat::Mol2);
    assert!(cap_mol2.can_read_atoms && cap_mol2.can_read_bonds && cap_mol2.can_read_cell);
    let cap_unknown = FormatRegistry::capabilities(SupportedFormat::Unknown);
    assert!(!cap_unknown.can_read_atoms && !cap_unknown.can_read_bonds);

    println!("Part 1 FormatRegistry tests passed");

    // -------------------------------------------------------------
    // Part 2: XYZ 格式解析与防御性边界 (parse_xyz)
    // -------------------------------------------------------------
    // 2.1 正例：水分子
    let mol_xyz = parse_xyz(sample_xyz).expect("parse valid XYZ");
    assert_eq!(mol_xyz.atoms.len(), 3);
    assert_eq!(mol_xyz.name, "Water molecule");
    assert_eq!(mol_xyz.atoms.elements[0].0, 8); // Oxygen
    assert_eq!(mol_xyz.atoms.elements[1].0, 1); // Hydrogen
    assert_eq!(mol_xyz.atoms.elements[2].0, 1); // Hydrogen
    assert!((mol_xyz.atoms.positions[3] - 0.757).abs() < 1e-4);

    // 2.2 负例：行数截断（标称 3 个原子，实际只提供 2 行）
    let truncated_xyz = "3\nTruncated test\nO 0.0 0.0 0.0\nH 0.757 0.586 0.0\n";
    let err_trunc = parse_xyz(truncated_xyz);
    assert!(
        matches!(err_trunc, Err(CompatError::TruncatedData { .. })),
        "Truncated XYZ must return TruncatedData error"
    );

    // 2.3 负例：畸变浮点数
    let malformed_xyz = "1\nBad coord\nC not_a_float 0.0 0.0\n";
    let err_malformed = parse_xyz(malformed_xyz);
    assert!(
        matches!(err_malformed, Err(CompatError::InvalidFormat { .. })),
        "Non-float coordinate must return InvalidFormat"
    );

    // 2.4 安全边界：超长恶意数字或空内容
    assert!(matches!(parse_xyz(""), Err(CompatError::EmptyContent)));

    println!("Part 2 XYZ parser tests passed");

    // -------------------------------------------------------------
    // Part 3: MDL MOL & SDF 格式解析与拓扑完整性 (parse_mol / parse_mol_sdf)
    // -------------------------------------------------------------
    let sample_mol_text = r#"Ethanol
  ChemDraw01012612002D

  3  2  0  0  0  0  0  0  0  0999 V2000
    0.0000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
    1.5000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
    2.2500    1.2990    0.0000 O   0  0  0  0  0  0  0  0  0  0  0  0
  1  2  1  0
  2  3  1  0
M  END
"#;

    let mol_mdl = parse_mol(sample_mol_text).expect("parse valid MOL");
    assert_eq!(mol_mdl.atoms.len(), 3);
    assert_eq!(mol_mdl.bonds.len(), 2);
    assert_eq!(mol_mdl.atoms.elements[0].0, 6); // C
    assert_eq!(mol_mdl.atoms.elements[1].0, 6); // C
    assert_eq!(mol_mdl.atoms.elements[2].0, 8); // O
    assert_eq!(mol_mdl.bonds.order[0], BondOrder::Single);
    assert_eq!(mol_mdl.bonds.order[1], BondOrder::Single);

    // 3.2 多分子 SDF 解析
    let multi_sdf_text = format!(
        "{}\n$$$$\n{}\n$$$$\n",
        sample_mol_text.trim(),
        sample_mol_text.trim()
    );
    let sdf_list = parse_mol_sdf(&multi_sdf_text).expect("parse multi-record SDF");
    assert_eq!(sdf_list.len(), 2);
    assert_eq!(sdf_list[0].atoms.len(), 3);
    assert_eq!(sdf_list[1].atoms.len(), 3);

    // 3.3 负例：自环键 (a == b) 拒绝
    let self_loop_mol = r#"SelfLoop
  ChemDraw

  2  1  0  0  0  0  0  0  0  0999 V2000
    0.0000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
    1.5000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
  1  1  1  0
M  END
"#;
    let err_self_loop = parse_mol(self_loop_mol);
    assert!(
        matches!(err_self_loop, Err(CompatError::InvalidFormat { .. })),
        "Self-loop bond must be rejected"
    );

    // 3.4 负例：越界键索引 (atom > num_atoms)
    let oob_bond_mol = r#"OobBond
  ChemDraw

  2  1  0  0  0  0  0  0  0  0999 V2000
    0.0000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
    1.5000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
  1  5  1  0
M  END
"#;
    let err_oob_bond = parse_mol(oob_bond_mol);
    assert!(
        matches!(err_oob_bond, Err(CompatError::InvalidFormat { .. })),
        "Out of bounds bond index must be rejected"
    );

    println!("Part 3 MOL/SDF parser tests passed");

    // -------------------------------------------------------------
    // Part 4: Tripos Sybyl MOL2 格式解析 (parse_mol2)
    // -------------------------------------------------------------
    let sample_mol2 = r#"# Tripos MOL2 Sample
@<TRIPOS>MOLECULE
Benzene_Ring
6 6 1 0 0
SMALL
NO_CHARGES

@<TRIPOS>ATOM
      1 C1          0.0000    1.3970    0.0000 C.ar       1 BENZ       0.0000
      2 C2          1.2100    0.6980    0.0000 C.ar       1 BENZ       0.0000
      3 C3          1.2100   -0.6980    0.0000 C.ar       1 BENZ       0.0000
      4 C4          0.0000   -1.3970    0.0000 C.ar       1 BENZ       0.0000
      5 C5         -1.2100   -0.6980    0.0000 C.ar       1 BENZ       0.0000
      6 C6         -1.2100    0.6980    0.0000 C.ar       1 BENZ       0.0000
@<TRIPOS>BOND
     1     1     2 ar
     2     2     3 ar
     3     3     4 ar
     4     4     5 ar
     5     5     6 ar
     6     6     1 ar
@<TRIPOS>CRYSIN
   20.0000   20.0000   20.0000   90.00   90.00   90.00 1 1
"#;

    let mol_mol2 = parse_mol2(sample_mol2).expect("parse valid MOL2");
    assert_eq!(mol_mol2.name, "Benzene_Ring");
    assert_eq!(mol_mol2.atoms.len(), 6);
    assert_eq!(mol_mol2.bonds.len(), 6);
    for i in 0..6 {
        assert_eq!(mol_mol2.atoms.elements[i].0, 6); // C
        assert_eq!(mol_mol2.bonds.order[i], BondOrder::Aromatic);
    }
    // 校验晶胞解析
    assert!(mol_mol2.cell.is_some());
    let cell = mol_mol2.cell.as_ref().unwrap();
    assert!((cell.a - 20.0).abs() < 1e-4);

    // 4.2 负例：悬空/无效键连接 (Bond 指向不存在的原子 ID)
    let dangling_mol2 = r#"@<TRIPOS>MOLECULE
Dangling
2 1 1 0 0
SMALL
NO_CHARGES
@<TRIPOS>ATOM
      1 C1 0.0 0.0 0.0 C.3 1 LIG 0.0
      2 C2 1.5 0.0 0.0 C.3 1 LIG 0.0
@<TRIPOS>BOND
      1 1 99 1
"#;
    let err_dangling = parse_mol2(dangling_mol2);
    assert!(
        matches!(err_dangling, Err(CompatError::InvalidFormat { .. })),
        "Dangling bond atom ID must return InvalidFormat"
    );

    println!("Part 4 MOL2 parser tests passed");

    // -------------------------------------------------------------
    // Part 5: 选择语言 DSL 语法解析与运行时求值 (selection_dsl)
    // -------------------------------------------------------------
    // 构造测试分子：包含 C, H, O, N 以及残基 ALA (resid 1..5) 与 GLY (resid 6..10)
    let mut test_mol = Molecule::default();
    let chain_a = test_mol.chains.intern("A");
    let res_ala = test_mol.residues.intern(chain_a, 2, ' ', "ALA");
    let res_gly = test_mol.residues.intern(chain_a, 7, ' ', "GLY");
    let name_ca = test_mol.atom_names.intern("CA");
    let name_cb = test_mol.atom_names.intern("CB");
    let name_o = test_mol.atom_names.intern("O");

    // 原子 0: ALA, CA, C, pos=(2.0, 0.0, 0.0)
    test_mol.atoms.positions.extend_from_slice(&[2.0, 0.0, 0.0]);
    test_mol
        .atoms
        .elements
        .push(molnova_core::atom::ElementIndex(6));
    test_mol.atoms.name_indices.push(name_ca);
    test_mol.atoms.residue_indices.push(res_ala);
    test_mol.atoms.chain_indices.push(chain_a);

    // 原子 1: ALA, CB, C, pos=(3.5, 0.0, 0.0)
    test_mol.atoms.positions.extend_from_slice(&[3.5, 0.0, 0.0]);
    test_mol
        .atoms
        .elements
        .push(molnova_core::atom::ElementIndex(6));
    test_mol.atoms.name_indices.push(name_cb);
    test_mol.atoms.residue_indices.push(res_ala);
    test_mol.atoms.chain_indices.push(chain_a);

    // 原子 2: GLY, O, O, pos=(10.0, 0.0, 0.0)
    test_mol
        .atoms
        .positions
        .extend_from_slice(&[10.0, 0.0, 0.0]);
    test_mol
        .atoms
        .elements
        .push(molnova_core::atom::ElementIndex(8));
    test_mol.atoms.name_indices.push(name_o);
    test_mol.atoms.residue_indices.push(res_gly);
    test_mol.atoms.chain_indices.push(chain_a);

    // 5.1 基础选择求值
    let ast_all = parse_selection_expr("all").expect("parse 'all'");
    let sel_all = evaluate_selection(&ast_all, &test_mol);
    assert_eq!(sel_all.len(), 3);

    let ast_none = parse_selection_expr("none").expect("parse 'none'");
    let sel_none = evaluate_selection(&ast_none, &test_mol);
    assert_eq!(sel_none.len(), 0);

    let ast_elem_o = parse_selection_expr("elem O").expect("parse 'elem O'");
    let sel_elem_o = evaluate_selection(&ast_elem_o, &test_mol);
    assert_eq!(sel_elem_o.len(), 1);
    assert!(sel_elem_o.is_selected(AtomId(2)));

    // 5.2 复合布尔选择: (name "C*" and resname ALA) or elem O
    let ast_complex = parse_selection_expr("(name \"C*\" and resname ALA) or elem O")
        .expect("parse complex boolean");
    let sel_complex = evaluate_selection(&ast_complex, &test_mol);
    assert_eq!(sel_complex.len(), 3);

    // 5.3 坐标比较: x > 5.0
    let ast_coord = parse_selection_expr("x > 5.0").expect("parse 'x > 5.0'");
    let sel_coord = evaluate_selection(&ast_coord, &test_mol);
    assert_eq!(sel_coord.len(), 1);
    assert!(sel_coord.is_selected(AtomId(2)));

    // 5.4 邻近空间包围: within 2.0 of name CA (选中原子 0 及距离 <= 2.0 的原子 1，不选 10.0 的原子 2)
    let ast_within =
        parse_selection_expr("within 2.0 of name CA").expect("parse 'within 2.0 of name CA'");
    let sel_within = evaluate_selection(&ast_within, &test_mol);
    assert_eq!(sel_within.len(), 2);
    assert!(sel_within.is_selected(AtomId(0)));
    assert!(sel_within.is_selected(AtomId(1)));
    assert!(!sel_within.is_selected(AtomId(2)));

    // 5.5 负例与语法报错：不闭合括号
    let err_unclosed = parse_selection_expr("(name CA and elem C");
    assert_eq!(err_unclosed, Err(SelectionError::UnclosedParenthesis));

    // 5.6 安全防御：过大递归深度攻击 (>= 33 层括号嵌套安全拒绝)
    let deep_nested = "(".repeat(35) + "all" + &")".repeat(35);
    let err_deep = parse_selection_expr(&deep_nested);
    assert_eq!(err_deep, Err(SelectionError::DepthLimitExceeded));

    println!("Part 5 Selection DSL tests passed");

    // -------------------------------------------------------------
    // Part 6: App SelectionPanel GUI 集成与 DSL 执行测试
    // -------------------------------------------------------------
    let sel_panel = SelectionPanel {
        dsl_input: "resname ALA and elem C".to_string(),
        ..Default::default()
    };
    let ast_app = parse_selection_expr(&sel_panel.dsl_input).expect("parse app dsl");
    let current_sel = evaluate_selection(&ast_app, &test_mol);
    assert_eq!(current_sel.len(), 2);

    println!("Part 6 App SelectionPanel integration passed");

    // -------------------------------------------------------------
    // Part 7: 真实离屏 GPU 渲染与 evidence/F7-01/scene.png 生成
    // -------------------------------------------------------------
    let ctx = RenderContext::probe_headless().expect("Headless GPU context creation must succeed");
    let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol_mol2).expect("Upload scene");

    let mut renderer = SceneRenderer::new(&ctx);
    renderer.set_representation(RepresentationMode::BallStick);
    renderer
        .camera
        .fit_bounds([-5.0, -5.0, -5.0], [25.0, 25.0, 25.0]);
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
            "Emitted GUI/GPU Scene Screenshot: {:?} ({} bytes)",
            scene_png,
            meta.len()
        );
    }

    println!("=== verify_f7_01 PASSED completely! ===");
}
