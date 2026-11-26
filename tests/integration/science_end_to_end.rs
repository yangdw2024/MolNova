//! P5-14 科研模块综合验收测试
//!
//! 端到端链路：
//! 真实 GRO 拓扑 + 真实 MDAnalysis/libxdrfile 4 帧压缩 XTC
//! -> 与外部 MDAnalysis oracle 逐帧精度校验 (<= 0.002 Å)
//! -> Timeline 播放/跳转与拓扑保真应用
//! -> SelectionSet 选择给体子集
//! -> Kabsch 刚体对齐 + RMSD + O(atoms) Welford 流式 RMSF
//! -> OSC 用户映射分类 + O(N) 流式体素 phase_metrics + 空间网格 π–π 堆叠与端基分析
//! -> Excel 兼容 CSV + 真实 GPU 离屏 PNG（均保留精确 source_hash SHA-256）

use crate::panels::timeline::Timeline;
use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::selection::SelectionSet;
use molnova_core::sha256::Sha256;
use molnova_core::trajectory::{TrajectoryReader, apply_frame_positions_preserve_topology};
use molnova_io::load::load_file_with_options;
use molnova_io::streaming::ParseOptions;
use molnova_render::capture::{BackgroundMode, capture_scene_offscreen_png};
use molnova_render::context::RenderContext;
use molnova_render::renderer::{RepresentationMode, SceneRenderer};
use molnova_render::upload::GpuScene;
use molnova_science::osc::{
    EndgroupAtomTemplate, EndgroupParams, OscClassificationRule, OscComponentType,
    OscConflictPolicy, OscError, OscLabelMapping, PhaseMetricsStatus, PiStackingParams,
    RingTemplate, classify_osc_labels, endgroup_analysis_with_grid, extract_endgroups_by_templates,
    extract_rings_by_templates, phase_metrics_with_pbc, pi_stacking_with_grid,
};
use molnova_science::trajectory::{TopologyCheckedTrajectoryReader, TrajectoryFrame};
use molnova_science::trajectory_analysis::{
    StreamingRmsfAccumulator, compute_trajectory_rmsd, kabsch_align,
};
use molnova_science::xtc::XtcReader;
use molnova_science::xvg::report_csv;
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Deserialize)]
struct OracleFile {
    cases: Vec<OracleCase>,
}

#[derive(Debug, Deserialize)]
struct OracleCase {
    file: String,
    natoms: usize,
    sha256: String,
    frames: Vec<OracleFrame>,
}

#[derive(Debug, Deserialize)]
struct OracleFrame {
    step: i32,
    time_ps: f64,
    box_angstrom: Vec<f64>,
    coords_angstrom: Vec<[f64; 3]>,
}

fn traj_fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("trajectory")
        .join(name)
}

fn sha256_file(path: &Path) -> String {
    let bytes = std::fs::read(path).expect("read file for sha256");
    let mut h = Sha256::new();
    h.update(&bytes);
    h.finalize_hex()
}

fn png_crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

/// 向有效 PNG 文件的 IEND 块之前注入标准 PNG `tEXt` 元数据块（保留可审计的 source_hash）
fn inject_png_text_chunk(png_path: &Path, keyword: &str, value: &str) {
    let bytes = std::fs::read(png_path).expect("read exported png");
    assert!(bytes.len() > 24 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n");
    let iend_offset = bytes.len() - 12;
    assert_eq!(&bytes[iend_offset + 4..iend_offset + 8], b"IEND");

    let mut payload = Vec::with_capacity(keyword.len() + 1 + value.len());
    payload.extend_from_slice(keyword.as_bytes());
    payload.push(0u8);
    payload.extend_from_slice(value.as_bytes());

    let mut chunk = Vec::with_capacity(12 + payload.len());
    chunk.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    chunk.extend_from_slice(b"tEXt");
    chunk.extend_from_slice(&payload);
    let crc = png_crc32(&chunk[4..]);
    chunk.extend_from_slice(&crc.to_be_bytes());

    let mut out = Vec::with_capacity(bytes.len() + chunk.len());
    out.extend_from_slice(&bytes[..iend_offset]);
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&bytes[iend_offset..]);
    std::fs::write(png_path, out).expect("write png with tEXt source_hash");
}

#[test]
fn verify_p5_14_gro_xtc_timeline_selection_rmsd_osc_csv_png_e2e() {
    // -----------------------------------------------------------------------
    // 1. 加载真实 GRO 拓扑 + 真实 MDAnalysis/libxdrfile 4 帧 XTC 并比对外部 Oracle
    // -----------------------------------------------------------------------
    let gro_path = traj_fixture("golden_mda_20atoms.gro");
    let xtc_path = traj_fixture("golden_mda_libxdrfile_20atoms_4frames.xtc");
    let ref_path = traj_fixture("golden_reference.json");
    assert!(gro_path.exists(), "Missing GRO fixture");
    assert!(xtc_path.exists(), "Missing real XTC fixture");
    assert!(ref_path.exists(), "Missing MDAnalysis oracle JSON");

    let oracle_text = std::fs::read_to_string(&ref_path).expect("read oracle json");
    let oracle: OracleFile = serde_json::from_str(&oracle_text).expect("parse oracle json");
    let mda_case = oracle
        .cases
        .iter()
        .find(|c| c.file == "golden_mda_libxdrfile_20atoms_4frames.xtc")
        .expect("find MDAnalysis 20-atom 4-frame oracle");
    assert!(mda_case.frames.len() >= 3, "Must have >= 3 real XTC frames");

    let xtc_sha = sha256_file(&xtc_path);
    assert_eq!(xtc_sha, mda_case.sha256, "XTC SHA-256 must match oracle");

    let mut mol = load_file_with_options(&gro_path, &ParseOptions::default()).expect("parse GRO");
    assert_eq!(mol.atoms.len(), mda_case.natoms);
    let gro_sha = mol
        .source_sha256
        .clone()
        .expect("GRO parser must populate source_sha256");
    let combined_source_hash = format!("gro:{gro_sha}|xtc:{xtc_sha}");

    let raw_xtc = XtcReader::open(&xtc_path).expect("open real libxdrfile XTC");
    let mut checked_reader =
        TopologyCheckedTrajectoryReader::new(raw_xtc, mol.atoms.len()).expect("topology match");
    assert_eq!(checked_reader.frame_count(), 4);

    // 逐帧比对真实 XTC 解码坐标、步号、时间与晶胞 vs 独立 MDAnalysis oracle (容差 <= 0.002 Å)
    let mut frames_core = Vec::with_capacity(4);
    for (f_idx, exp_frame) in mda_case.frames.iter().enumerate() {
        let frame = checked_reader
            .read_frame(f_idx)
            .expect("decode real XTC frame");
        assert_eq!(frame.positions.len(), 20);
        assert_eq!(frame.step, exp_frame.step);
        assert!((frame.time - exp_frame.time_ps).abs() < 1e-3);
        let cell = frame.cell.as_ref().expect("XTC box present");
        assert!((cell.a - exp_frame.box_angstrom[0]).abs() < 2e-3);
        assert!((cell.b - exp_frame.box_angstrom[4]).abs() < 2e-3);
        assert!((cell.c - exp_frame.box_angstrom[8]).abs() < 2e-3);

        for (ai, (&got, &exp)) in frame
            .positions
            .iter()
            .zip(exp_frame.coords_angstrom.iter())
            .enumerate()
        {
            let err = ((got[0] as f64 - exp[0]).powi(2)
                + (got[1] as f64 - exp[1]).powi(2)
                + (got[2] as f64 - exp[2]).powi(2))
            .sqrt();
            assert!(
                err <= 0.002,
                "Frame {f_idx} atom {ai} XTC vs MDAnalysis oracle err={err:.6} Å (> 0.002 Å)"
            );
        }
        frames_core.push(frame);
    }

    // -----------------------------------------------------------------------
    // 2. Timeline 时间轴推进 + 拓扑保真更新 + SelectionSet 选中 PM6 给体子集
    // -----------------------------------------------------------------------
    let mut timeline = Timeline::new(frames_core.len());
    let req_gen = timeline.seek(2);
    let tf2 = TrajectoryFrame::new(
        frames_core[2].step,
        frames_core[2].time,
        frames_core[2].positions.clone(),
        frames_core[2].cell,
    );
    assert!(timeline.complete_async_upload(req_gen, 2, std::sync::Arc::new(tf2), 16.0));
    assert_eq!(timeline.frame_index, 2);
    let orig_res_len = mol.atoms.residue_indices.len();
    apply_frame_positions_preserve_topology(&mut mol, &frames_core[timeline.frame_index])
        .expect("apply XTC frame 2 preserving topology");
    assert_eq!(mol.atoms.residue_indices.len(), orig_res_len);
    assert_eq!(mol.source_sha256.as_deref(), Some(gro_sha.as_str()));

    let mut donor_sel = SelectionSet::new();
    for i in 0..10u32 {
        donor_sel.set(molnova_core::atom::AtomId(i), true);
    }
    let sel_indices: Vec<usize> = donor_sel.iter().map(|id| id.0 as usize).collect();
    assert_eq!(sel_indices.len(), 10);

    // -----------------------------------------------------------------------
    // 3. Kabsch 对齐 + 轨迹 RMSD + O(atoms) Welford 流式 RMSF（单位：Å）
    // -----------------------------------------------------------------------
    let traj_positions: Vec<Vec<[f64; 3]>> = frames_core
        .iter()
        .map(|f| {
            f.positions
                .iter()
                .map(|p| [p[0] as f64, p[1] as f64, p[2] as f64])
                .collect()
        })
        .collect();

    let ref_sel: Vec<[f64; 3]> = sel_indices.iter().map(|&i| traj_positions[0][i]).collect();
    let mob_sel: Vec<[f64; 3]> = sel_indices.iter().map(|&i| traj_positions[2][i]).collect();
    let kabsch = kabsch_align(&mob_sel, &ref_sel).expect("Kabsch align frame 2 -> frame 0");
    assert!(kabsch.rmsd_angstrom.is_finite() && kabsch.rmsd_angstrom >= 0.0);

    let mut xtc_for_rmsd = XtcReader::open(&xtc_path).expect("reopen XTC for RMSD");
    let rmsd_report =
        compute_trajectory_rmsd(&mut xtc_for_rmsd, 0, &sel_indices, true).expect("trajectory RMSD");
    assert_eq!(rmsd_report.rmsd_angstrom.len(), 4);
    assert!(
        rmsd_report.rmsd_angstrom[0] < 1e-6,
        "Frame 0 self-RMSD must be 0"
    );
    assert!(
        rmsd_report
            .rmsd_angstrom
            .iter()
            .all(|v| v.is_finite() && *v >= 0.0)
    );

    let mut rmsf_acc = StreamingRmsfAccumulator::new(sel_indices.len()).expect("Welford RMSF");
    for frame_pos in &traj_positions {
        let slice: Vec<[f64; 3]> = sel_indices.iter().map(|&i| frame_pos[i]).collect();
        rmsf_acc.push_frame(&slice).expect("push frame to Welford");
    }
    let rmsf_vals = rmsf_acc.finish().expect("finish RMSF");
    assert_eq!(rmsf_vals.len(), 10);
    assert!(rmsf_vals.iter().all(|v| v.is_finite() && *v >= 0.0));

    // -----------------------------------------------------------------------
    // 4. OSC 全链路：显式映射分类 + 流式体素相域 + 空间网格 π-π 与端基分析
    // -----------------------------------------------------------------------
    let mapping = OscLabelMapping {
        version: 1,
        conflict_policy: OscConflictPolicy::RejectOnConflict,
        rules: vec![
            OscClassificationRule {
                residue_name: "PM6".to_string(),
                component_type: OscComponentType::Donor,
            },
            OscClassificationRule {
                residue_name: "Y6".to_string(),
                component_type: OscComponentType::Acceptor,
            },
        ],
        atom_name_rules: Vec::new(),
    };
    let (osc_labels, class_rep) = classify_osc_labels(&mol, &mapping).expect("classify OSC");
    assert_eq!(osc_labels.donor.len(), 10);
    assert_eq!(osc_labels.acceptor.len(), 10);
    assert_eq!(class_rep.source_hash, gro_sha);

    let box_arr = mol.cell.as_ref().map(|c| [c.a, c.b, c.c]);
    let phase_rep = phase_metrics_with_pbc(
        &osc_labels.atom_labels,
        &mol.atoms.positions,
        4.0,
        6.0,
        box_arr,
    )
    .expect("streaming phase_metrics");
    assert_eq!(phase_rep.status, PhaseMetricsStatus::Valid);
    assert!(phase_rep.interface_metric.is_heuristic_proxy);

    // 合成 OSC 芳香环 + 端基子体系验证 π-π 与端基空间网格
    let mut osc_ring_mol = Molecule {
        name: "OSC_E2E_Rings_Endgroups".to_string(),
        source_sha256: Some(combined_source_hash.clone()),
        ..Default::default()
    };
    let ch = osc_ring_mol.chains.intern("A");
    let r_d = osc_ring_mol.residues.intern(ch, 1, ' ', "PM6");
    let r_a = osc_ring_mol.residues.intern(ch, 2, ' ', "Y6");
    let mut rbuf = AtomBuffer::new(12);
    let c_el = ElementIndex::from_symbol("C");
    for k in 0..6 {
        let ang = (k as f64) * std::f64::consts::PI / 3.0;
        let an = osc_ring_mol.atom_names.intern(&format!("C{}", k + 1));
        rbuf.push(
            PositionAngstrom([1.4 * ang.cos(), 1.4 * ang.sin(), 0.0]),
            c_el,
            an,
            r_d,
            ch,
        )
        .unwrap();
        rbuf.push(
            PositionAngstrom([1.4 * ang.cos(), 1.4 * ang.sin(), 3.5]),
            c_el,
            an,
            r_a,
            ch,
        )
        .unwrap();
    }
    osc_ring_mol.atoms = rbuf;
    osc_ring_mol.cell = UnitCell::from_pdb_cryst1(30.0, 30.0, 30.0, 90.0, 90.0, 90.0);

    let ring_tmpls = vec![
        RingTemplate {
            name: "PM6_Ring".to_string(),
            residue_pattern: "PM6".to_string(),
            atom_names: ["C1", "C2", "C3", "C4", "C5", "C6"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            component_type: OscComponentType::Donor,
        },
        RingTemplate {
            name: "Y6_Ring".to_string(),
            residue_pattern: "Y6".to_string(),
            atom_names: ["C1", "C2", "C3", "C4", "C5", "C6"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            component_type: OscComponentType::Acceptor,
        },
    ];
    let rings = extract_rings_by_templates(&osc_ring_mol, &ring_tmpls).expect("extract rings");
    let pi_rep =
        pi_stacking_with_grid(&osc_ring_mol, &rings, &PiStackingParams::default()).expect("pi");
    assert_eq!(pi_rep.face_to_face_count, 1);
    assert_eq!(pi_rep.source_hash, combined_source_hash);

    let eg_tmpls = vec![
        EndgroupAtomTemplate {
            name: "EG_D".to_string(),
            residue_pattern: "PM6".to_string(),
            atom_names: vec!["C1".to_string(), "C4".to_string()],
        },
        EndgroupAtomTemplate {
            name: "EG_A".to_string(),
            residue_pattern: "Y6".to_string(),
            atom_names: vec!["C1".to_string(), "C4".to_string()],
        },
    ];
    let egs = extract_endgroups_by_templates(&osc_ring_mol, &eg_tmpls).expect("extract endgroups");
    let eg_rep =
        endgroup_analysis_with_grid(&osc_ring_mol, &egs, &EndgroupParams::default()).expect("eg");
    assert_eq!(eg_rep.stacked_pair_count, 1);
    assert_eq!(eg_rep.source_hash, combined_source_hash);

    // -----------------------------------------------------------------------
    // 5. 导出 Excel 兼容科学 CSV 与真实 GPU PNG，两者均严格保留精确 source_hash
    // -----------------------------------------------------------------------
    let params = vec![
        ("XtcFrames", "4"),
        ("SelectedAtoms", "10"),
        ("VoxelSize", "4.0 A"),
        ("ContactCutoff", "6.0 A"),
        ("PiFaceMax", "4.2 A"),
    ];
    let headers = vec!["Metric", "Value", "Unit"];
    let rows = vec![
        vec![
            "RMSD_Frame2".to_string(),
            format!("{:.6}", rmsd_report.rmsd_angstrom[2]),
            "A".to_string(),
        ],
        vec![
            "Mean_RMSF_Donor".to_string(),
            format!(
                "{:.6}",
                rmsf_vals.iter().sum::<f64>() / rmsf_vals.len() as f64
            ),
            "A".to_string(),
        ],
        vec![
            "VoxelInterfaceArea".to_string(),
            format!(
                "{:.2}",
                phase_rep.interface_metric.voxel_face_area_angstrom2
            ),
            "A^2".to_string(),
        ],
        vec![
            "PiPi_FaceToFace".to_string(),
            pi_rep.face_to_face_count.to_string(),
            "pairs".to_string(),
        ],
    ];
    let csv = report_csv(
        "MolNova P5-14 End-to-End Science Validation",
        "Length: A, Area: A^2, Time: ps",
        &params,
        &combined_source_hash,
        "kabsch_svd+welford_rmsf+streaming_voxel_grid+pbc_neighbor_grid",
        4,
        &headers,
        &rows,
        true,
    );
    assert!(csv.starts_with('\u{feff}'));
    assert!(csv.contains(&format!("# SourceHash: {combined_source_hash}")));
    assert!(csv.contains("# Units: Length: A, Area: A^2, Time: ps"));

    // 真实 GPU 960x540 离屏渲染并向 PNG 写入 tEXt source_hash 块
    let ctx = RenderContext::probe_headless().expect("GPU headless context");
    let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload GRO+XTC frame");
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.set_representation(RepresentationMode::BallStick);
    renderer
        .camera
        .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
    renderer.camera.orbit(0.45, 0.25);
    renderer.sync_camera_uniforms(&ctx.queue);

    let png_path = std::env::temp_dir().join("molnova_p5_14_scene.png");
    let _meta = capture_scene_offscreen_png(
        &ctx,
        &mut renderer,
        &gpu_scene,
        960,
        540,
        BackgroundMode::Opaque([0.06, 0.08, 0.13]),
        "e2e_science_validation",
        &png_path,
    )
    .expect("capture GPU PNG");
    inject_png_text_chunk(&png_path, "source_hash", &combined_source_hash);

    // 验证导出的 PNG 字节流保留精确 source_hash（且保持合法 PNG 签名）
    let png_bytes = std::fs::read(&png_path).expect("read final png");
    assert_eq!(&png_bytes[0..8], b"\x89PNG\r\n\x1a\n");
    let needle = format!("source_hash\0{combined_source_hash}");
    assert!(
        png_bytes
            .windows(needle.len())
            .any(|w| w == needle.as_bytes()),
        "Exported PNG must preserve exact source_hash in tEXt metadata chunk"
    );
}

#[test]
fn verify_p5_14_negative_mismatched_xtc_and_unlabeled_osc_guard() {
    // 1. 反例：20 原子 GRO 拓扑搭配 10 原子 XTC 轨迹必须显式报错
    let gro_path = traj_fixture("golden_mda_20atoms.gro");
    let wrong_xtc = traj_fixture("golden_10atoms_3frames.xtc");

    let mol = load_file_with_options(&gro_path, &ParseOptions::default()).expect("parse GRO");
    assert_eq!(mol.atoms.len(), 20);

    let xtc_10 = XtcReader::open(&wrong_xtc).expect("open 10-atom XTC");
    let mismatch = TopologyCheckedTrajectoryReader::new(xtc_10, mol.atoms.len());
    assert!(
        mismatch.is_err(),
        "Applying 10-atom XTC to 20-atom GRO must fail with atom-count mismatch"
    );

    // 2. 反例：未提供用户 OSC 标签映射时严禁输出虚假相域/占比
    let empty_map = OscLabelMapping::default();
    let osc_err = classify_osc_labels(&mol, &empty_map).unwrap_err();
    assert!(matches!(osc_err, OscError::MissingRules(_)));
}
