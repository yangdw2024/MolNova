//! MDL MOL / SDF (Structure-Data File) Parser (F7-01 / P6-02)
//!
//! 严格遵循 MDL V2000 固定列宽规范并显式诊断 V3000 未实现变体：
//! - V2000 Counts 行 (0..3 natoms, 3..6 nbonds)、Atom 块 (0..10 X, 10..20 Y, 20..30 Z, 31..34 Element)
//!   与 Bond 块 (0..3 a1, 3..6 a2, 6..9 type) 优先固定列解析，兼容紧贴负坐标与 >=100 原子编号
//! - 遇到 V3000 变体显式返回 `CompatError::UnsupportedFormat` 诊断信息
//! - 自动按无向规范对 `(min(a,b), max(a,b))` 对键去重，拒绝自环键与越界键索引并精确报告行号
//! - 明确多分子 SDF 策略 (`SdfRecordPolicy::FirstOnly | All | Index(usize)`) 并提供 `AtomBatchSink` 适配

use crate::error::CompatError;
use crate::registry::feed_molecule_to_sink;
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::bond::{BondBuffer, BondOrder, BondOrigin};
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::Molecule;
use molnova_core::sha256::Sha256;
use molnova_io::streaming::{AtomBatchSink, ParseSummary};
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// 多分子 SDF 读取策略
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SdfRecordPolicy {
    /// 仅读取首个分子记录
    #[default]
    FirstOnly,
    /// 读取全部 `$$$$` 分隔记录
    All,
    /// 读取指定 0-based 索引记录
    Index(usize),
}

/// 解析单个 MOL 文件文本（F7-01 / P6-02 契约：多记录时明确取第一条记录）
pub fn parse_mol(content: &str) -> Result<Molecule, CompatError> {
    let mut mols = parse_sdf_with_policy(content, SdfRecordPolicy::FirstOnly)?;
    mols.drain(..1).next().ok_or(CompatError::EmptyContent)
}

/// 解析可能包含多记录的 SDF 文件文本（F7-01 兼容契约：返回全部记录）
pub fn parse_mol_sdf(content: &str) -> Result<Vec<Molecule>, CompatError> {
    parse_sdf_with_policy(content, SdfRecordPolicy::All)
}

/// 按明确策略解析 MOL / SDF 文本，并保留全局精确行号
pub fn parse_sdf_with_policy(
    content: &str,
    policy: SdfRecordPolicy,
) -> Result<Vec<Molecule>, CompatError> {
    if content.trim().is_empty() {
        return Err(CompatError::EmptyContent);
    }

    // 切分记录同时保留每个记录在原文件中的 1-based 起始行号
    let all_lines: Vec<&str> = content.lines().collect();
    let mut raw_records: Vec<(usize, Vec<&str>)> = Vec::new();
    let mut cur_lines: Vec<&str> = Vec::new();
    let mut cur_start_line: usize = 1;

    for (idx, &line) in all_lines.iter().enumerate() {
        let line_no = idx + 1;
        if line.trim() == "$$$$" {
            if cur_lines.iter().any(|l| !l.trim().is_empty()) {
                raw_records.push((cur_start_line, std::mem::take(&mut cur_lines)));
            } else {
                cur_lines.clear();
            }
            cur_start_line = line_no + 1;
        } else {
            if cur_lines.is_empty() && line.trim().is_empty() {
                // 记录开头的纯空白行跳过；注意 MOL 标题行本身可以为空，但若整个块仅空白会跳过
                // 仅当还未收集任何记录且处于连续记录分隔后跳过前导空行
                if !raw_records.is_empty() {
                    cur_start_line = line_no + 1;
                    continue;
                }
            }
            cur_lines.push(line);
        }
    }
    if cur_lines.iter().any(|l| !l.trim().is_empty()) {
        raw_records.push((cur_start_line, cur_lines));
    }

    if raw_records.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    match policy {
        SdfRecordPolicy::FirstOnly => {
            let (start_line, rec_lines) = &raw_records[0];
            Ok(vec![parse_single_mol_lines(rec_lines, *start_line, 1)?])
        }
        SdfRecordPolicy::Index(idx) => {
            let (start_line, rec_lines) =
                raw_records
                    .get(idx)
                    .ok_or_else(|| CompatError::InvalidFormat {
                        format: "MOL/SDF",
                        line: 1,
                        message: format!(
                            "Requested SDF record index {idx} out of bounds (total {})",
                            raw_records.len()
                        ),
                    })?;
            Ok(vec![parse_single_mol_lines(
                rec_lines,
                *start_line,
                idx + 1,
            )?])
        }
        SdfRecordPolicy::All => {
            let mut molecules = Vec::with_capacity(raw_records.len());
            for (rec_i, (start_line, rec_lines)) in raw_records.iter().enumerate() {
                molecules.push(parse_single_mol_lines(rec_lines, *start_line, rec_i + 1)?);
            }
            Ok(molecules)
        }
    }
}

/// 将 MOL / SDF 通过 `AtomBatchSink` 流式导入规范 `Molecule` 并返回去重后的 `BondBuffer`（P6-02 契约）
pub fn parse_mol_sdf_to_sink(
    content: &str,
    path_hint: &Path,
    policy: SdfRecordPolicy,
    sink: &mut dyn AtomBatchSink,
) -> Result<(ParseSummary, BondBuffer), CompatError> {
    let mut mols = parse_sdf_with_policy(content, policy)?;
    let mol = mols.drain(..1).next().ok_or(CompatError::EmptyContent)?;
    let sha = mol.source_sha256.clone().unwrap_or_default();
    let bonds = mol.bonds.clone();
    let cancel = AtomicBool::new(false);
    let mut noop = |_n: u64| {};
    let summary =
        feed_molecule_to_sink(&mol, path_hint, sha, sink, &cancel, &mut noop).map_err(|e| {
            CompatError::InvalidFormat {
                format: "MOL/SDF",
                line: 0,
                message: e.to_string(),
            }
        })?;
    Ok((summary, bonds))
}

fn parse_single_mol_lines(
    lines: &[&str],
    start_line: usize,
    record_idx: usize,
) -> Result<Molecule, CompatError> {
    if lines.len() < 4 {
        return Err(CompatError::TruncatedData {
            format: "MOL/SDF",
            expected: "At least 4 header and counts lines".to_string(),
            found: format!("{} lines in record {}", lines.len(), record_idx),
        });
    }

    let counts_line_no = start_line + 3;
    let counts_line = lines[3];

    // 显式诊断未实现的 MDL V3000 变体（P6-02 契约）
    if counts_line.to_ascii_uppercase().contains("V3000")
        || lines
            .iter()
            .take(12)
            .any(|l| l.trim_start().starts_with("M  V30"))
    {
        return Err(CompatError::UnsupportedFormat(format!(
            "Unsupported variant MDL V3000 at line {counts_line_no} (record {record_idx}); only MDL V2000 is supported"
        )));
    }

    let mol_name = lines[0].trim().trim_start_matches('\u{feff}');
    let name_str = if mol_name.is_empty() {
        format!("MOL_Record_{record_idx}")
    } else {
        mol_name.to_string()
    };

    let (num_atoms, num_bonds) = parse_counts_line(counts_line, counts_line_no)?;

    if num_atoms == 0 {
        return Err(CompatError::InvalidFormat {
            format: "MOL/SDF",
            line: counts_line_no,
            message: format!("Atom count cannot be 0 in record {record_idx}"),
        });
    }
    if num_atoms > 1_000_000 {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "Atom count {num_atoms} in record {record_idx} exceeds safety limit"
        )));
    }

    let atom_start = 4;
    let atom_end = atom_start + num_atoms;
    let bond_start = atom_end;
    let bond_end = bond_start + num_bonds;

    if lines.len() < atom_end {
        return Err(CompatError::TruncatedData {
            format: "MOL/SDF",
            expected: format!("{num_atoms} atom lines"),
            found: format!("{} lines before EOF", lines.len() - atom_start),
        });
    }

    let mut hasher = Sha256::new();
    for l in lines {
        hasher.update(l.as_bytes());
        hasher.update(b"\n");
    }

    let mut mol = Molecule {
        name: name_str,
        source: Some("MOL/SDF".to_string()),
        source_sha256: Some(hasher.finalize_hex()),
        ..Default::default()
    };

    let chain_idx = mol.chains.intern("A");
    let res_idx = mol
        .residues
        .intern(chain_idx, record_idx as i32, ' ', "LIG");

    let mut atom_buf = AtomBuffer::new(num_atoms);

    // 解析原子块（优先 MDL V2000 固定列宽：0..10 X, 10..20 Y, 20..30 Z, 31..34 Element）
    for i in 0..num_atoms {
        let line_num = start_line + atom_start + i;
        let raw_line = lines[atom_start + i];
        let (x, y, z, sym) = parse_v2000_atom_line(raw_line, line_num)?;
        let elem_idx = parse_element_strict(&sym, line_num)?;
        let name_idx = mol.atom_names.intern(&sym);

        atom_buf.positions.extend_from_slice(&[x, y, z]);
        atom_buf.elements.push(elem_idx);
        atom_buf.name_indices.push(name_idx);
        atom_buf.residue_indices.push(res_idx);
        atom_buf.chain_indices.push(chain_idx);
    }
    mol.atoms = atom_buf;

    // 解析键块（优先 V2000 固定列 0..3 a1, 3..6 a2, 6..9 type；并对无向重复键去重）
    if num_bonds > 0 && lines.len() < bond_end {
        return Err(CompatError::TruncatedData {
            format: "MOL/SDF",
            expected: format!("{num_bonds} bond lines"),
            found: format!(
                "{} bond lines before EOF",
                lines.len().saturating_sub(bond_start)
            ),
        });
    }

    let mut bond_buf = BondBuffer::new(num_bonds);
    let mut seen_bonds: HashSet<(usize, usize)> = HashSet::with_capacity(num_bonds);

    for i in 0..num_bonds {
        let line_num = start_line + bond_start + i;
        let raw_line = lines[bond_start + i];
        let (a1, a2, b_type) = parse_v2000_bond_line(raw_line, line_num)?;

        if a1 == 0 || a1 > num_atoms || a2 == 0 || a2 > num_atoms {
            return Err(CompatError::InvalidFormat {
                format: "MOL/SDF",
                line: line_num,
                message: format!("Bond atom indices ({a1}, {a2}) out of bounds (1..={num_atoms})"),
            });
        }
        if a1 == a2 {
            return Err(CompatError::InvalidFormat {
                format: "MOL/SDF",
                line: line_num,
                message: format!("Self-loop bond rejected for atom {a1}"),
            });
        }

        // 无向键规范去重
        let canonical = if a1 < a2 { (a1, a2) } else { (a2, a1) };
        if !seen_bonds.insert(canonical) {
            continue;
        }

        let order = match b_type {
            1 => BondOrder::Single,
            2 => BondOrder::Double,
            3 => BondOrder::Triple,
            4 => BondOrder::Aromatic,
            _ => BondOrder::Unknown,
        };

        let id_a = molnova_core::atom::AtomId::from_index(a1 - 1)?;
        let id_b = molnova_core::atom::AtomId::from_index(a2 - 1)?;
        bond_buf.push(id_a, id_b, order, BondOrigin::SourceUnambiguous)?;
    }
    mol.bonds = bond_buf;

    Ok(mol)
}

fn parse_v2000_atom_line(
    line: &str,
    line_num: usize,
) -> Result<(f64, f64, f64, String), CompatError> {
    let bytes = line.as_bytes();
    // 若满足 V2000 固定列宽长度，按 10+10+10+1+3 精确切分（支持紧贴负坐标如 -10.1234-20.5678）
    if bytes.len() >= 32
        && let (Ok(sx), Ok(sy), Ok(sz)) = (
            std::str::from_utf8(&bytes[0..10]),
            std::str::from_utf8(&bytes[10..20]),
            std::str::from_utf8(&bytes[20..30]),
        )
        && let (Ok(x), Ok(y), Ok(z)) = (
            sx.trim().parse::<f64>(),
            sy.trim().parse::<f64>(),
            sz.trim().parse::<f64>(),
        )
    {
        if !x.is_finite() || !y.is_finite() || !z.is_finite() {
            return Err(CompatError::InvalidFormat {
                format: "MOL/SDF",
                line: line_num,
                message: "Non-finite coordinate in V2000 atom line".to_string(),
            });
        }
        let sym_end = bytes.len().min(34);
        let sym_raw = std::str::from_utf8(&bytes[30..sym_end])
            .unwrap_or("")
            .trim();
        let sym = sym_raw.split_whitespace().next().unwrap_or("");
        if !sym.is_empty() {
            return Ok((x, y, z, sym.to_string()));
        }
    }

    // 回退至空白分隔格式（兼容简写测试夹具）
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 4 {
        return Err(CompatError::InvalidFormat {
            format: "MOL/SDF",
            line: line_num,
            message: format!(
                "Atom line must contain X, Y, Z and Element Symbol, found: '{}'",
                line.trim()
            ),
        });
    }
    let x = parse_f64_token(tokens[0], line_num, "X")?;
    let y = parse_f64_token(tokens[1], line_num, "Y")?;
    let z = parse_f64_token(tokens[2], line_num, "Z")?;
    Ok((x, y, z, tokens[3].to_string()))
}

fn parse_v2000_bond_line(line: &str, line_num: usize) -> Result<(usize, usize, u8), CompatError> {
    let bytes = line.as_bytes();
    if bytes.len() >= 9
        && let (Ok(s1), Ok(s2), Ok(st)) = (
            std::str::from_utf8(&bytes[0..3]),
            std::str::from_utf8(&bytes[3..6]),
            std::str::from_utf8(&bytes[6..9]),
        )
        && let (Ok(a1), Ok(a2), Ok(bt)) = (
            s1.trim().parse::<usize>(),
            s2.trim().parse::<usize>(),
            st.trim().parse::<u8>(),
        )
    {
        return Ok((a1, a2, bt));
    }

    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 3 {
        return Err(CompatError::InvalidFormat {
            format: "MOL/SDF",
            line: line_num,
            message: format!(
                "Bond line must have atom1, atom2, and bond type, found: '{}'",
                line.trim()
            ),
        });
    }

    let a1: usize = tokens[0].parse().map_err(|_| CompatError::InvalidFormat {
        format: "MOL/SDF",
        line: line_num,
        message: format!("Invalid bond atom 1 index: '{}'", tokens[0]),
    })?;
    let a2: usize = tokens[1].parse().map_err(|_| CompatError::InvalidFormat {
        format: "MOL/SDF",
        line: line_num,
        message: format!("Invalid bond atom 2 index: '{}'", tokens[1]),
    })?;
    let b_type: u8 = tokens[2].parse().map_err(|_| CompatError::InvalidFormat {
        format: "MOL/SDF",
        line: line_num,
        message: format!("Invalid bond type: '{}'", tokens[2]),
    })?;
    Ok((a1, a2, b_type))
}

fn parse_counts_line(line: &str, line_num: usize) -> Result<(usize, usize), CompatError> {
    let bytes = line.as_bytes();
    if bytes.len() >= 6
        && let (Ok(s1), Ok(s2)) = (
            std::str::from_utf8(&bytes[0..3]),
            std::str::from_utf8(&bytes[3..6]),
        )
        && !s1.trim().is_empty()
        && let (Ok(na), Ok(nb)) = (s1.trim().parse::<usize>(), s2.trim().parse::<usize>())
    {
        return Ok((na, nb));
    }

    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() >= 2
        && let Ok(na) = tokens[0].parse::<usize>()
        && let Ok(nb) = tokens[1].parse::<usize>()
    {
        return Ok((na, nb));
    }

    Err(CompatError::InvalidFormat {
        format: "MOL/SDF",
        line: line_num,
        message: format!("Failed to parse counts line: '{}'", line),
    })
}

fn parse_f64_token(token: &str, line: usize, name: &str) -> Result<f64, CompatError> {
    if token.len() > 64 {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "Token '{token}' on line {line} too long"
        )));
    }
    let val = token
        .parse::<f64>()
        .map_err(|e| CompatError::InvalidFormat {
            format: "MOL/SDF",
            line,
            message: format!("Failed to parse {name} coordinate '{token}': {e}"),
        })?;
    if !val.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "MOL/SDF",
            line,
            message: format!("Non-finite {name} coordinate '{token}'"),
        });
    }
    Ok(val)
}

fn parse_element_strict(sym: &str, line: usize) -> Result<ElementIndex, CompatError> {
    let clean = sym.trim();
    if clean.is_empty() {
        return Err(CompatError::InvalidFormat {
            format: "MOL/SDF",
            line,
            message: "Empty element symbol".to_string(),
        });
    }
    for (i, elem) in ELEMENTS.iter().enumerate() {
        if i > 0 && elem.symbol.eq_ignore_ascii_case(clean) {
            return Ok(ElementIndex(i as u8));
        }
    }
    Err(CompatError::InvalidFormat {
        format: "MOL/SDF",
        line,
        message: format!("Invalid element symbol '{clean}'"),
    })
}

#[cfg(test)]
mod verify_p6_02_tests {
    use super::*;
    use crate::xyz::{XyzFramePolicy, parse_xyz, parse_xyz_frames, parse_xyz_to_sink};
    use molnova_io::streaming::MoleculeSink;
    use molnova_render::context::RenderContext;
    use molnova_render::renderer::{RepresentationMode, SceneRenderer};
    use molnova_render::screenshot::save_texture_rgba8_png;
    use molnova_render::upload::GpuScene;

    #[test]
    fn verify_p6_02_xyz_2frame_policy_mol_v2000_fixed_cols_bond_dedup_and_sink() {
        // 1. XYZ 2 帧：默认第一帧，AllFrames 读两帧，支持负坐标与 AtomBatchSink
        let xyz_2frame = "\
3
Frame1_Water
O  -1.2500  -2.5000  -0.5000
H  -0.4930  -1.9140  -0.5000
H  -2.0070  -1.9140  -0.5000
3
Frame2_Water_Shifted
O  10.0000  20.0000  30.0000
H  10.7570  20.5860  30.0000
H   9.2430  20.5860  30.0000
";
        let first = parse_xyz(xyz_2frame).expect("default XYZ first frame");
        assert_eq!(first.name, "Frame1_Water");
        assert_eq!(first.atoms.len(), 3);
        assert!((first.atoms.positions[0] - (-1.25)).abs() < 1e-6);

        let all = parse_xyz_frames(xyz_2frame, XyzFramePolicy::AllFrames).expect("all XYZ frames");
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].name, "Frame2_Water_Shifted");
        assert!((all[1].atoms.positions[0] - 10.0).abs() < 1e-6);

        let mut xyz_sink = MoleculeSink::new();
        let _ = parse_xyz_to_sink(xyz_2frame, Path::new("water.xyz"), &mut xyz_sink)
            .expect("XYZ -> AtomBatchSink");
        assert_eq!(xyz_sink.molecule.atoms.len(), 3);

        // 2. V2000 固定列宽紧贴负坐标 + 重复/反向键去重 + 2 分子 SDF 策略
        let sdf_2mol = "\
Ethanol_Dedup
  MolNova

  3  4  0  0  0  0  0  0  0  0999 V2000
-10.123400-20.567800-30.000000 C   0  0  0  0  0  0  0  0  0  0  0  0
 -8.623400-20.567800-30.000000 C   0  0  0  0  0  0  0  0  0  0  0  0
 -8.023400-19.267800-30.000000 O   0  0  0  0  0  0  0  0  0  0  0  0
  1  2  1  0  0  0  0
  2  1  1  0  0  0  0
  2  3  1  0  0  0  0
  3  2  1  0  0  0  0
M  END
$$$$
Second_Molecule_Methane
  MolNova

  2  1  0  0  0  0  0  0  0  0999 V2000
    0.0000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
    1.0900    0.0000    0.0000 H   0  0  0  0  0  0  0  0  0  0  0  0
  1  2  1  0  0  0  0
M  END
$$$$
";
        // 默认 FirstOnly 返回第一个分子（且解析紧贴负坐标 + 4 条含重复键去重为 2 条）
        let mol_first = parse_mol(sdf_2mol).expect("first SDF mol");
        assert_eq!(mol_first.name, "Ethanol_Dedup");
        assert_eq!(mol_first.atoms.len(), 3);
        assert!((mol_first.atoms.positions[0] - (-10.1234)).abs() < 1e-5);
        assert!((mol_first.atoms.positions[1] - (-20.5678)).abs() < 1e-5);
        assert!((mol_first.atoms.positions[2] - (-30.0)).abs() < 1e-5);
        assert_eq!(
            mol_first.bonds.len(),
            2,
            "Duplicate reversed bonds (1-2/2-1, 2-3/3-2) must be deduplicated to 2 golden bonds"
        );

        let mols_all = parse_sdf_with_policy(sdf_2mol, SdfRecordPolicy::All).expect("all SDF mols");
        assert_eq!(mols_all.len(), 2);
        assert_eq!(mols_all[1].name, "Second_Molecule_Methane");
        assert_eq!(mols_all[1].bonds.len(), 1);

        let mol_second =
            parse_sdf_with_policy(sdf_2mol, SdfRecordPolicy::Index(1)).expect("index 1 SDF mol");
        assert_eq!(mol_second[0].name, "Second_Molecule_Methane");

        // 通过 AtomBatchSink 馈入规范 Molecule + Bonds
        let mut mol_sink = MoleculeSink::new();
        let (_summary, bonds) = parse_mol_sdf_to_sink(
            sdf_2mol,
            Path::new("ethanol.sdf"),
            SdfRecordPolicy::FirstOnly,
            &mut mol_sink,
        )
        .expect("MOL/SDF -> AtomBatchSink");
        assert_eq!(mol_sink.molecule.atoms.len(), 3);
        assert_eq!(bonds.len(), 2);

        // 真实 GPU 960x540 渲染导入的含键分子截图
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol_first).expect("upload mol");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        renderer.camera.orbit(0.4, 0.25);
        renderer.sync_camera_uniforms(&ctx.queue);
        let tex = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (960, 540), None)
            .expect("render MOL GPU scene");
        let out_path = std::env::temp_dir().join("molnova_p6_02_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 960, 540, &out_path)
            .expect("save P6-02 GPU screenshot");
        assert!(out_path.exists());
    }

    #[test]
    fn verify_p6_02_v3000_unsupported_invalid_element_and_bond_index_line_numbers() {
        // 1. V3000 显式诊断 unsupported variant
        let v3000_mol = "\
V3000_Test
  MolNova

  0  0  0     0  0            999 V3000
M  V30 BEGIN CTAB
M  V30 COUNTS 1 0 0 0 0
M  V30 END CTAB
M  END
";
        let err_v3 = parse_mol(v3000_mol).unwrap_err();
        assert!(
            matches!(err_v3, CompatError::UnsupportedFormat(ref msg) if msg.contains("V3000")),
            "V3000 must return explicit UnsupportedFormat diagnostic, got {err_v3:?}"
        );

        // 2. XYZ 无效元素符号必须返回精确行号（第 4 行）
        let bad_xyz = "2\nBadElem\nC 0.0 0.0 0.0\nQx 1.0 0.0 0.0\n";
        let err_xyz = parse_xyz(bad_xyz).unwrap_err();
        assert!(
            matches!(err_xyz, CompatError::InvalidFormat { line: 4, .. }),
            "Invalid XYZ element must report line 4, got {err_xyz:?}"
        );

        // 3. MOL 无效元素符号返回精确行号（第 6 行）
        let bad_mol_elem = "\
BadElem
  MolNova

  2  0  0  0  0  0  0  0  0  0999 V2000
    0.0000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
    1.0000    0.0000    0.0000 Zz  0  0  0  0  0  0  0  0  0  0  0  0
M  END
";
        let err_elem = parse_mol(bad_mol_elem).unwrap_err();
        assert!(
            matches!(err_elem, CompatError::InvalidFormat { line: 6, .. }),
            "Invalid MOL element must report line 6, got {err_elem:?}"
        );

        // 4. MOL 非法越界键索引返回精确行号（第 7 行）
        let bad_mol_bond = "\
BadBond
  MolNova

  2  1  0  0  0  0  0  0  0  0999 V2000
    0.0000    0.0000    0.0000 C   0  0  0  0  0  0  0  0  0  0  0  0
    1.0000    0.0000    0.0000 O   0  0  0  0  0  0  0  0  0  0  0  0
  1  9  1  0  0  0  0
M  END
";
        let err_bond = parse_mol(bad_mol_bond).unwrap_err();
        assert!(
            matches!(err_bond, CompatError::InvalidFormat { line: 7, .. }),
            "Out-of-bounds bond index must report line 7, got {err_bond:?}"
        );
    }
}
