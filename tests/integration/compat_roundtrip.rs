//! P6-12 Full Format Compatibility Matrix, Roundtrip & Malformed Verification Suite
//!
//! 验证范围：
//! 1. 核验 `FormatRegistry::registered_formats()` 暴露的全部 UI 支持格式均处于 `Supported` 状态，
//!    且每一扩展名均在 `docs/qa/format_compat_matrix.md` 中具备明确状态、黄金对照与可读报错说明；
//! 2. 逐个格式执行小样本黄金解析/往返验证与畸形/不支持变体可读报错验证（XYZ, MOL/SDF V2000 vs V3000,
//!    MOL2, PQR, PSF, VASP5 vs VASP4, TRR, DCD, LAMMPS, XDATCAR, CUBE, DX, MRC, PHI, XSF/AXSF,
//!    Selection DSL 与 JSON Whitelist Macros）；
//! 3. 真实 GPU 960x540 离屏渲染输出 `scene.png`。

use molnova_compat::{
    FormatRegistry, FormatSupportStatus, IndexedDcdReader, IndexedTrrReader, LammpsTypeMap,
    MACRO_SCHEMA_VERSION, MacroError, MacroExecutionPolicy, SdfRecordPolicy, SupportedFormat,
    XyzFramePolicy, apply_psf_topology_to_structure, evaluate_selection_bitset,
    execute_macro_script, load_psf_standalone, parse_cube, parse_dx, parse_macro_script, parse_mol,
    parse_mol2_detailed, parse_mrc_detailed, parse_phi, parse_pqr, parse_psf_topology,
    parse_sdf_with_policy, parse_selection_expr, parse_vasp, parse_vasp_with_species, parse_xsf,
    parse_xyz_frames, read_dcd, read_lammpstrj, read_trr, read_xdatcar, write_cube,
    write_delphi_phi, write_dx, write_mrc_with_options,
};
use molnova_core::volume::VolumeGrid;
use molnova_render::{
    GpuScene, RenderContext, RepresentationMode, SceneRenderer, save_texture_rgba8_png,
};
use molnova_science::trajectory::Trajectory;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn verify_p6_12_full_compat_matrix_roundtrip_malformed_and_ui_policy() {
    // -------------------------------------------------------------------------
    // 1. 矩阵文档与 UI 注册表一致性审查：UI 仅暴露 PASS 的 Supported，绝不伪造完全兼容
    // -------------------------------------------------------------------------
    let matrix_md = std::fs::read_to_string(repo_root().join("docs/qa/format_compat_matrix.md"))
        .expect("docs/qa/format_compat_matrix.md must exist");

    let registered = FormatRegistry::registered_formats();
    assert!(
        registered.len() >= 18,
        "expected full P6 registered format table, got {}",
        registered.len()
    );
    for desc in &registered {
        assert_eq!(
            desc.support_status,
            FormatSupportStatus::Supported,
            "UI-exposed format {:?} must be verified Supported",
            desc.id
        );
        for &ext in desc.extensions {
            assert!(
                matrix_md.to_ascii_lowercase().contains(ext),
                "format_compat_matrix.md missing registered extension '.{ext}'"
            );
        }
    }
    // v4.3.3 原生支持 .cif / .mmcif 晶体与生物大分子结构；不支持格式（如 .nc / .prmtop / 任意 .py）不得出现在 UI Supported 注册表中
    assert_eq!(
        FormatRegistry::detect_with_magic(Some("cif"), b"data_1abc\n_atom_site_label", None),
        SupportedFormat::Cif
    );
    assert_eq!(
        FormatRegistry::detect_with_magic(Some("prmtop"), b"%VERSION  VERSION_STAMP", None),
        SupportedFormat::Unknown
    );
    assert_eq!(
        FormatRegistry::detect_with_magic(Some("nc"), b"CDF\x01\x00\x00", None),
        SupportedFormat::Unknown
    );
    assert!(matrix_md.contains("Unsupported"));
    assert!(matrix_md.contains("Release Notes"));

    // -------------------------------------------------------------------------
    // 2. 逐个格式：黄金小样本 + 往返一致性 + 畸形/不支持变体可读报错
    // -------------------------------------------------------------------------
    // 2.1 XYZ
    let xyz_ok =
        "2\nframe1\nC 0.0 0.0 0.0\nO 1.2 0.0 0.0\n2\nframe2\nC 0.1 0.0 0.0\nO 1.3 0.0 0.0\n";
    let xyz_frames = parse_xyz_frames(xyz_ok, XyzFramePolicy::AllFrames).expect("XYZ golden");
    assert_eq!(xyz_frames.len(), 2);
    assert!(parse_xyz_frames("2\nbad\nZz 0 0 0\nO 1 0 0\n", XyzFramePolicy::AllFrames).is_err());

    // 2.2 MOL / SDF (V2000 golden + V3000 explicit UnsupportedFormat)
    let mol_v2000 = "\
TouchNeg
  MolNova

  2  1  0  0  0  0  0  0  0  0999 V2000
 -100.1234 -200.5678 -300.9012 C   0  0  0  0  0  0  0  0  0  0  0  0
 -101.6234 -200.5678 -300.9012 O   0  0  0  0  0  0  0  0  0  0  0  0
  1  2  2  0
M  END
";
    let mol_parsed = parse_mol(mol_v2000).expect("MOL V2000 golden");
    assert_eq!(mol_parsed.atoms.len(), 2);
    assert_eq!(mol_parsed.bonds.len(), 1);
    let sdf_two = format!("{mol_v2000}$$$$\n{mol_v2000}$$$$\n");
    assert_eq!(
        parse_sdf_with_policy(&sdf_two, SdfRecordPolicy::All)
            .unwrap()
            .len(),
        2
    );
    let mol_v3000 =
        "V3000\n\n\n  0  0  0     0  0            999 V3000\nM  V30 BEGIN CTAB\nM  END\n";
    let v3_err = parse_mol(mol_v3000).expect_err("V3000 must report UnsupportedFormat");
    assert!(v3_err.to_string().contains("V3000"));

    // 2.3 MOL2 + PQR + PSF
    let mol2_ok = "\
@<TRIPOS>MOLECULE
Benzene
3 2 1 0 0
SMALL
USER_CHARGES
@<TRIPOS>ATOM
  1 C1 0.0 0.0 0.0 C.ar 1 BNZ -0.15
  2 C2 1.4 0.0 0.0 C.ar 1 BNZ 0.05
  3 O1 2.1 1.2 0.0 O.2  1 BNZ -0.40
@<TRIPOS>BOND
  1 1 2 ar
  2 2 3 2
";
    let mol2 = parse_mol2_detailed(mol2_ok).expect("MOL2 golden");
    assert_eq!(mol2.molecule.atoms.len(), 3);
    assert_eq!(mol2.partial_charges.len(), 3);
    assert!(
        parse_mol2_detailed(
            "@<TRIPOS>MOLECULE\nbad\n1 1\n@<TRIPOS>ATOM\n1 C 0 0 0 C\n@<TRIPOS>BOND\n1 1 99 1\n"
        )
        .is_err()
    );

    let pqr_ok =
        "ATOM 1 N ALA A 1 0.0 0.0 0.0 -0.47 1.85\nATOM 2 CA ALA A 1 1.45 0.0 0.0 0.07 2.00\n";
    let pqr = parse_pqr(pqr_ok).expect("PQR golden");
    assert_eq!(pqr.charges.len(), 2);
    assert!(parse_pqr("ATOM 1 N ALA A 1 0.0 0.0 0.0 -0.47 -1.0\n").is_err());

    let psf_ok = "PSF\n\n 1 !NTITLE\n REM\n\n 2 !NATOM\n 1 A 1 ALA N NH1 -0.47 14.0 0\n 2 A 1 ALA CA CT1 0.07 12.0 0\n\n 1 !NBOND\n 1 2\n";
    assert!(load_psf_standalone(psf_ok).is_err());
    let psf = parse_psf_topology(psf_ok).expect("PSF golden");
    let paired = apply_psf_topology_to_structure(&psf, &pqr.molecule).expect("PSF+PQR pair");
    assert_eq!(paired.bonds.len(), 1);
    assert!(apply_psf_topology_to_structure(&psf, &mol2.molecule).is_err());

    // 2.4 VASP5 vs VASP4
    let vasp5 =
        std::fs::read_to_string(repo_root().join("tests/fixtures/vasp/monoclinic_direct.vasp"))
            .expect("VASP5 fixture");
    assert_eq!(
        parse_vasp(&vasp5)
            .expect("VASP5 golden")
            .molecule
            .atoms
            .len(),
        4
    );
    let vasp4 = std::fs::read_to_string(
        repo_root().join("tests/fixtures/vasp/vasp4_missing_species.poscar"),
    )
    .expect("VASP4 fixture");
    assert!(parse_vasp(&vasp4).is_err());
    assert_eq!(
        parse_vasp_with_species(&vasp4, Some(&["Si", "O"]))
            .expect("VASP4 mapped")
            .molecule
            .atoms
            .len(),
        4
    );

    // 2.5 TRR & DCD (MDAnalysis 3-frame golden)
    let mut trr = IndexedTrrReader::open(
        repo_root().join("tests/fixtures/trajectory/golden_mda_3frames.trr"),
    )
    .expect("TRR golden");
    assert_eq!(trr.frame_count(), 3);
    assert!(trr.frame(2).is_ok());
    assert!(read_trr(b"corrupt").is_err());

    let mut dcd = IndexedDcdReader::open(
        repo_root().join("tests/fixtures/trajectory/golden_mda_3frames.dcd"),
    )
    .expect("DCD golden");
    assert_eq!(dcd.frame_count(), 3);
    assert!(dcd.frame(2).is_ok());
    assert!(read_dcd(b"corrupt").is_err());

    // 2.6 LAMMPS & XDATCAR
    let lmp_ok = "ITEM: TIMESTEP\n0\nITEM: NUMBER OF ATOMS\n2\nITEM: BOX BOUNDS pp pp pp\n0 10\n0 10\n0 10\nITEM: ATOMS id type x y z\n2 2 5 5 5\n1 1 1 1 1\n";
    let lmp = read_lammpstrj(lmp_ok).expect("LAMMPS golden");
    let mut tmap = LammpsTypeMap::new();
    tmap.insert_symbol(1, "C").unwrap();
    assert!(lmp.resolve_elements(&tmap).is_err());
    tmap.insert_symbol(2, "O").unwrap();
    assert_eq!(lmp.resolve_elements(&tmap).unwrap().len(), 2);

    let xdat_ok = "XDAT\n1.0\n5 0 0\n0 5 0\n0 0 5\nSi\n1\nDirect configuration= 1\n0.5 0.5 0.5\n";
    assert_eq!(
        read_xdatcar(xdat_ok).expect("XDATCAR golden").frame_count(),
        1
    );
    assert!(
        read_xdatcar("XDAT\n0.0\n1 0 0\n0 1 0\n0 0 1\nSi\n1\nDirect configuration= 1\n0 0 0\n")
            .is_err()
    );

    // 2.7 Volumetric roundtrips: CUBE, DX, MRC, PHI, XSF
    let g_base = VolumeGrid::new(
        [2, 2, 2],
        [0.0, 0.0, 0.0],
        [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        vec![0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
        "RoundtripGrid",
    )
    .unwrap();
    let dx_rt = parse_dx(&write_dx(&g_base)).expect("DX roundtrip");
    assert_eq!(dx_rt.data, g_base.data);
    assert!(parse_dx("bad dx").is_err());

    let cube_src = "T\nC\n1 0 0 0\n2 1 0 0\n2 0 1 0\n2 0 0 1\n6 6 0 0 0\n0 1 2 3 4 5 6 7\n";
    let cube_d = parse_cube(cube_src).expect("CUBE golden");
    let cube_rt = parse_cube(&write_cube(&cube_d)).expect("CUBE roundtrip");
    assert_eq!(cube_rt.grid.dims, [2, 2, 2]);
    assert!(
        parse_cube("T\nC\n1 0 0 0\n2 1 0 0\n2 0 1 0\n2 0 0 1\n6 6 0 0 0\nNaN 1 2 3 4 5 6 7\n")
            .is_err()
    );

    let mrc_rt = parse_mrc_detailed(&write_mrc_with_options(&g_base, false, [3, 1, 2]))
        .expect("MRC BE permuted roundtrip");
    assert_eq!(mrc_rt.grid.data, g_base.data);

    let phi_rt = parse_phi(&write_delphi_phi(&g_base, false).unwrap()).expect("PHI BE roundtrip");
    assert_eq!(phi_rt.grid.data, g_base.data);
    assert!(parse_phi(&vec![0x55u8; 256]).is_err());

    let xsf_ok = "ATOMS\nC 0 0 0\nO 1.2 0 0\n";
    assert_eq!(parse_xsf(xsf_ok).expect("XSF golden").frames.len(), 1);
    assert!(parse_xsf("ATOMS\nZz 0 0 0\n").is_err());

    // 2.8 Selection DSL & Whitelist Macro roundtrip + injection rejection
    let ast = parse_selection_expr("element C or element O").expect("DSL golden");
    assert_eq!(
        evaluate_selection_bitset(&ast, &mol2.molecule).count_ones(),
        3
    );
    assert!(parse_selection_expr("$(whoami)").is_err());

    let macro_ok = format!(
        r#"{{"schema_version":"{MACRO_SCHEMA_VERSION}","name":"rt","commands":[{{"op":"select","query":"element C"}},{{"op":"view","preset":"Front"}}]}}"#
    );
    let sandbox = std::env::temp_dir();
    let policy = MacroExecutionPolicy {
        sandbox_root: sandbox,
        allow_side_effects_confirmed: false,
    };
    let (tr, _, _) = execute_macro_script(&macro_ok, Some(&mol2.molecule), &policy)
        .expect("read-only macro requires no side-effect confirm");
    assert_eq!(tr.final_selected_count, 2);
    assert!(matches!(
        parse_macro_script(&format!(
            r#"{{"schema_version":"{MACRO_SCHEMA_VERSION}","name":"bad","commands":[{{"op":"python","code":"1+1"}}]}}"#
        )),
        Err(MacroError::SchemaInvalid(_))
    ));

    // -------------------------------------------------------------------------
    // 3. 真实 GPU 960x540 离屏渲染输出 scene.png
    // -------------------------------------------------------------------------
    let ctx = RenderContext::probe_headless().expect("GPU headless context");
    let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol2.molecule)
        .expect("upload compat roundtrip scene");
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.set_representation(RepresentationMode::BallStick);
    renderer
        .camera
        .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
    renderer.camera.orbit(0.5, 0.3);
    renderer.sync_camera_uniforms(&ctx.queue);
    let tex = renderer
        .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (960, 540), None)
        .expect("render P6-12 GPU scene");
    let out_png = std::env::temp_dir().join("molnova_p6_12_scene.png");
    save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 960, 540, &out_png)
        .expect("save molnova_p6_12_scene.png");
    assert!(out_png.exists());
}
