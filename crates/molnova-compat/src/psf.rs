//! CHARMM / X-PLOR PSF (Protein Structure File) Topology Parser (P6-03)
//!
//! 严谨科学边界：
//! - PSF 是纯拓扑文件（不含三维原子坐标），绝不凭空生成 `(0, 0, 0)` 虚假坐标
//! - 独立打开 PSF 时显式要求配对结构/坐标文件 (`load_psf_standalone` 返回清晰提示错误)
//! - 解析 `!NATOM`（原子号、链段、残基号、残基名、原子名、力场类型、电荷、质量）与 `!NBOND`（显式键表）
//! - 通过 `apply_psf_topology_to_structure` 将 PSF 拓扑显式映射至匹配的三维结构，
//!   拓扑原子数不匹配时向用户给出清晰说明

use crate::error::CompatError;
use molnova_core::atom::AtomId;
use molnova_core::bond::{BondBuffer, BondOrder, BondOrigin};
use molnova_core::molecule::Molecule;
use molnova_core::sha256::Sha256;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// PSF 单条原子拓扑记录
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PsfAtomRecord {
    pub atom_id: usize,
    pub segment: String,
    pub res_seq: i32,
    pub res_name: String,
    pub atom_name: String,
    pub atom_type: String,
    pub charge: f64,
    pub mass: f64,
}

/// 解析后的 PSF 拓扑数据（严格不含虚假三维坐标）
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PsfTopology {
    pub title: String,
    pub atoms: Vec<PsfAtomRecord>,
    /// 0-based 无向去重键对列表
    pub bonds: Vec<(usize, usize)>,
    pub source_sha256: String,
}

/// 明确拒绝将 PSF 单独作为坐标结构打开（P6-03 边界：绝不凭空生成 0,0,0 坐标）
pub fn load_psf_standalone(content: &str) -> Result<Molecule, CompatError> {
    let topo = parse_psf_topology(content)?;
    Err(CompatError::InvalidFormat {
        format: "PSF",
        line: 1,
        message: format!(
            "PSF file ('{}', {} atoms, {} bonds) is a topology-only file without 3D coordinates; \
             MolNova will NOT fabricate (0,0,0) coordinates. Please pair it with a matching coordinate file (PDB/GRO/PQR/DCD).",
            topo.title,
            topo.atoms.len(),
            topo.bonds.len()
        ),
    })
}

/// 解析 CHARMM / X-PLOR PSF 拓扑文件（`!NTITLE`, `!NATOM`, `!NBOND`）
pub fn parse_psf_topology(content: &str) -> Result<PsfTopology, CompatError> {
    if content.trim().is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    let source_sha256 = hasher.finalize_hex();

    let lines: Vec<&str> = content.lines().collect();
    let first_non_empty = lines
        .iter()
        .enumerate()
        .find(|(_, l)| !l.trim().is_empty())
        .ok_or(CompatError::EmptyContent)?;
    if !first_non_empty
        .1
        .trim_start()
        .trim_start_matches('\u{feff}')
        .starts_with("PSF")
    {
        return Err(CompatError::InvalidFormat {
            format: "PSF",
            line: first_non_empty.0 + 1,
            message: "Missing mandatory 'PSF' header signature".to_string(),
        });
    }

    let mut title_parts = Vec::new();
    let mut atoms = Vec::new();
    let mut bonds_raw: Vec<(usize, usize)> = Vec::new();
    let mut declared_atoms: Option<usize> = None;
    let mut declared_bonds: Option<usize> = None;

    let mut i = first_non_empty.0 + 1;
    while i < lines.len() {
        let line_no = i + 1;
        let line = lines[i].trim();
        i += 1;

        if line.is_empty() {
            continue;
        }

        if line.contains("!NTITLE") {
            let count = parse_section_count(line, line_no, "!NTITLE")?;
            let remaining = lines.len().saturating_sub(i);
            if count > remaining {
                return Err(CompatError::TruncatedData {
                    format: "PSF",
                    expected: format!("{count} !NTITLE lines"),
                    found: format!("{remaining} lines remaining"),
                });
            }
            for _ in 0..count {
                let t = lines[i].trim().trim_start_matches("REMARKS").trim();
                if !t.is_empty() {
                    title_parts.push(t.to_string());
                }
                i += 1;
            }
        } else if line.contains("!NATOM") {
            let count = parse_section_count(line, line_no, "!NATOM")?;
            let remaining = lines.len().saturating_sub(i);
            if count > remaining {
                return Err(CompatError::TruncatedData {
                    format: "PSF",
                    expected: format!("{count} !NATOM records"),
                    found: format!("{remaining} lines remaining"),
                });
            }
            declared_atoms = Some(count);
            atoms.reserve(count.min(65_536));
            let mut read = 0usize;
            while read < count {
                if i >= lines.len() {
                    return Err(CompatError::TruncatedData {
                        format: "PSF",
                        expected: format!("{count} !NATOM records"),
                        found: format!("{read} records before EOF"),
                    });
                }
                let rec_line_no = i + 1;
                let rec_line = lines[i].trim();
                i += 1;
                if rec_line.is_empty() {
                    continue;
                }
                let toks: Vec<&str> = rec_line.split_whitespace().collect();
                if toks.len() < 8 {
                    return Err(CompatError::InvalidFormat {
                        format: "PSF",
                        line: rec_line_no,
                        message: format!(
                            "PSF !NATOM record requires >= 8 columns, found {}: '{}'",
                            toks.len(),
                            rec_line
                        ),
                    });
                }
                let atom_id: usize = toks[0].parse().map_err(|_| CompatError::InvalidFormat {
                    format: "PSF",
                    line: rec_line_no,
                    message: format!("Invalid PSF atom id '{}'", toks[0]),
                })?;
                let segment = toks[1].to_string();
                let res_seq: i32 = toks[2].parse().map_err(|_| CompatError::InvalidFormat {
                    format: "PSF",
                    line: rec_line_no,
                    message: format!("Invalid PSF residue id '{}'", toks[2]),
                })?;
                let res_name = toks[3].to_string();
                let atom_name = toks[4].to_string();
                let atom_type = toks[5].to_string();
                let charge: f64 = toks[6].parse().map_err(|_| CompatError::InvalidFormat {
                    format: "PSF",
                    line: rec_line_no,
                    message: format!("Invalid PSF charge '{}'", toks[6]),
                })?;
                let mass: f64 = toks[7].parse().map_err(|_| CompatError::InvalidFormat {
                    format: "PSF",
                    line: rec_line_no,
                    message: format!("Invalid PSF mass '{}'", toks[7]),
                })?;
                if !charge.is_finite() || !mass.is_finite() || mass < 0.0 {
                    return Err(CompatError::InvalidFormat {
                        format: "PSF",
                        line: rec_line_no,
                        message: format!("Invalid charge ({charge}) or mass ({mass}) in !NATOM"),
                    });
                }

                atoms.push(PsfAtomRecord {
                    atom_id,
                    segment,
                    res_seq,
                    res_name,
                    atom_name,
                    atom_type,
                    charge,
                    mass,
                });
                read += 1;
            }
        } else if line.contains("!NBOND") {
            let count = parse_section_count(line, line_no, "!NBOND")?;
            let needed = count
                .checked_mul(2)
                .ok_or_else(|| CompatError::SecurityLimitExceeded("PSF !NBOND overflow".into()))?;
            if needed > content.len() {
                return Err(CompatError::TruncatedData {
                    format: "PSF",
                    expected: format!("{needed} bond atom indices ({count} bonds)"),
                    found: format!("input buffer of {} bytes", content.len()),
                });
            }
            declared_bonds = Some(count);
            let mut nums = Vec::with_capacity(needed.min(65_536));
            while nums.len() < needed {
                if i >= lines.len() {
                    return Err(CompatError::TruncatedData {
                        format: "PSF",
                        expected: format!("{} bond atom indices ({} bonds)", count * 2, count),
                        found: format!("{} indices before EOF", nums.len()),
                    });
                }
                let bline_no = i + 1;
                let bline = lines[i].trim();
                i += 1;
                if bline.is_empty() {
                    continue;
                }
                for tok in bline.split_whitespace() {
                    let v: usize = tok.parse().map_err(|_| CompatError::InvalidFormat {
                        format: "PSF",
                        line: bline_no,
                        message: format!("Invalid integer '{}' in !NBOND section", tok),
                    })?;
                    nums.push(v);
                }
            }
            for pair in nums.as_chunks::<2>().0 {
                bonds_raw.push((pair[0], pair[1]));
            }
        }
    }

    let Some(natoms) = declared_atoms else {
        return Err(CompatError::InvalidFormat {
            format: "PSF",
            line: 1,
            message: "Missing mandatory !NATOM section in PSF file".to_string(),
        });
    };
    if natoms == 0 {
        return Err(CompatError::InvalidFormat {
            format: "PSF",
            line: 1,
            message: "PSF !NATOM count must be > 0".to_string(),
        });
    }

    // 校验并去重全部键索引（1-based -> 0-based）
    let mut seen = HashSet::new();
    let mut bonds = Vec::with_capacity(declared_bonds.unwrap_or(bonds_raw.len()));
    for (a1, a2) in bonds_raw {
        if a1 == 0 || a1 > natoms || a2 == 0 || a2 > natoms {
            return Err(CompatError::InvalidFormat {
                format: "PSF",
                line: 1,
                message: format!("PSF bond indices ({a1}, {a2}) out of bounds (1..={natoms})"),
            });
        }
        if a1 == a2 {
            return Err(CompatError::InvalidFormat {
                format: "PSF",
                line: 1,
                message: format!("PSF self-loop bond rejected for atom {a1}"),
            });
        }
        let u = a1 - 1;
        let v = a2 - 1;
        let canon = if u < v { (u, v) } else { (v, u) };
        if seen.insert(canon) {
            bonds.push(canon);
        }
    }

    Ok(PsfTopology {
        title: if title_parts.is_empty() {
            "PSF_Topology".to_string()
        } else {
            title_parts.join(" | ")
        },
        atoms,
        bonds,
        source_sha256,
    })
}

/// 将 PSF 拓扑显式映射至已加载的坐标结构（原子数错配时向用户返回明确诊断说明）
pub fn apply_psf_topology_to_structure(
    psf: &PsfTopology,
    structure: &Molecule,
) -> Result<Molecule, CompatError> {
    let psf_n = psf.atoms.len();
    let struct_n = structure.atoms.len();
    if psf_n != struct_n {
        return Err(CompatError::InvalidFormat {
            format: "PSF",
            line: 1,
            message: format!(
                "PSF topology mismatch: PSF '{}' declares {} atoms, but coordinate structure '{}' contains {} atoms. \
                 Please load a coordinate file matching the PSF atom count.",
                psf.title, psf_n, structure.name, struct_n
            ),
        });
    }

    let mut out = structure.clone();
    let mut bond_buf = BondBuffer::new(psf.bonds.len());
    for &(u, v) in &psf.bonds {
        let id_a = AtomId::from_index(u)?;
        let id_b = AtomId::from_index(v)?;
        bond_buf.push(id_a, id_b, BondOrder::Single, BondOrigin::SourceUnambiguous)?;
    }
    out.bonds = bond_buf;
    Ok(out)
}

fn parse_section_count(line: &str, line_no: usize, label: &str) -> Result<usize, CompatError> {
    let first = line
        .split_whitespace()
        .next()
        .ok_or_else(|| CompatError::InvalidFormat {
            format: "PSF",
            line: line_no,
            message: format!("Missing integer count before {label}"),
        })?;
    first
        .parse::<usize>()
        .map_err(|_| CompatError::InvalidFormat {
            format: "PSF",
            line: line_no,
            message: format!("Invalid integer count '{first}' before {label}"),
        })
}

#[cfg(test)]
mod verify_p6_03_tests {
    use super::*;
    use crate::mol2::{Mol2BondOrder, parse_mol2_detailed};
    use crate::pqr::parse_pqr;
    use molnova_render::context::RenderContext;
    use molnova_render::renderer::{RepresentationMode, SceneRenderer};
    use molnova_render::screenshot::save_texture_rgba8_png;
    use molnova_render::upload::GpuScene;

    #[test]
    fn verify_p6_03_mol2_pqr_psf_positive_and_mismatch_boundaries() {
        // 1. MOL2 正例：原子数、键数、键级（含芳香/双键/酰胺）与部分电荷完整保真
        let mol2_src = "\
@<TRIPOS>MOLECULE
Benzamide_Test
 4 4 1 0 0
SMALL
USER_CHARGES

@<TRIPOS>ATOM
 1 C1   0.0000   0.0000   0.0000 C.ar 1 BZM -0.1500
 2 C2   1.3900   0.0000   0.0000 C.ar 1 BZM  0.4200
 3 O1   2.1000   1.0200   0.0000 O.2  1 BZM -0.5100
 4 N1   2.0500  -1.1800   0.0000 N.am 1 BZM  0.2400
@<TRIPOS>BOND
 1 1 2 ar
 2 2 3 2
 3 2 4 am
 4 1 2 ar
";
        let mol2 = parse_mol2_detailed(mol2_src).expect("parse detailed MOL2");
        assert_eq!(mol2.molecule.atoms.len(), 4);
        assert_eq!(
            mol2.molecule.bonds.len(),
            3,
            "Duplicate bond 1-2 deduplicated"
        );
        assert_eq!(
            mol2.bond_orders,
            vec![
                Mol2BondOrder::Aromatic,
                Mol2BondOrder::Double,
                Mol2BondOrder::Amide
            ]
        );
        assert!((mol2.partial_charges[0].unwrap() - (-0.15)).abs() < 1e-9);
        assert!((mol2.partial_charges[1].unwrap() - 0.42).abs() < 1e-9);
        assert!((mol2.partial_charges[2].unwrap() - (-0.51)).abs() < 1e-9);
        assert!((mol2.partial_charges[3].unwrap() - 0.24).abs() < 1e-9);

        // 2. PQR 正例：宽容空白分隔（支持超大负坐标与无链 ID 列）+ 电荷/半径保真
        let pqr_src = "\
REMARK APBS PQR test
ATOM      1  N   ALA A   1    -102.3450  25.1200  -8.4400 -0.4700 1.8500
ATOM      2  CA  ALA A   1    -101.0000  25.5000  -8.1000  0.0700 2.0000
ATOM      3  C   ALA     1    -100.2000  24.4000  -7.5000  0.5100 1.7000
ATOM      4  O   ALA     1    -100.7000  23.2500  -7.3500 -0.5100 1.5200
END
";
        let pqr = parse_pqr(pqr_src).expect("parse PQR");
        assert_eq!(pqr.molecule.atoms.len(), 4);
        assert!((pqr.molecule.atoms.positions[0] - (-102.345)).abs() < 1e-6);
        assert!((pqr.charges[0] - (-0.47)).abs() < 1e-9);
        assert!((pqr.radii[0] - 1.85).abs() < 1e-9);
        assert!((pqr.radii[3] - 1.52).abs() < 1e-9);

        // PQR 反例：负半径与非有限坐标报错带行号
        let bad_pqr_coord = "ATOM 1 N ALA A 1 NaN 0.0 0.0 0.0 1.5\n";
        assert!(matches!(
            parse_pqr(bad_pqr_coord),
            Err(CompatError::InvalidFormat {
                format: "PQR",
                line: 1,
                ..
            })
        ));
        let bad_pqr_rad = "ATOM 1 N ALA A 1 0.0 0.0 0.0 0.0 -1.2\n";
        assert!(matches!(
            parse_pqr(bad_pqr_rad),
            Err(CompatError::InvalidFormat {
                format: "PQR",
                line: 1,
                ..
            })
        ));

        // 3. PSF 正例 + 独立加载禁止生成 0,0,0 坐标 + 拓扑错配清晰提示
        let psf_src = "\
PSF EXT CMAP

       1 !NTITLE
 REMARKS MolNova P6-03 Alanine Backbone Topology

       4 !NATOM
       1 PROT 1    ALA  N    NH1   -0.470000       14.0070           0
       2 PROT 1    ALA  CA   CT1    0.070000       12.0110           0
       3 PROT 1    ALA  C    C      0.510000       12.0110           0
       4 PROT 1    ALA  O    O     -0.510000       15.9990           0

       3 !NBOND: bonds
       1       2       2       3       3       4
";
        // 严禁凭空生成 (0,0,0) 坐标
        let standalone_err = load_psf_standalone(psf_src).unwrap_err();
        assert!(
            standalone_err
                .to_string()
                .contains("without 3D coordinates"),
            "Standalone PSF must explain missing 3D coordinates: {standalone_err}"
        );

        let psf_topo = parse_psf_topology(psf_src).expect("parse PSF topology");
        assert_eq!(psf_topo.atoms.len(), 4);
        assert_eq!(psf_topo.bonds, vec![(0, 1), (1, 2), (2, 3)]);

        // 与匹配的 4 原子 PQR 坐标结合成功
        let paired = apply_psf_topology_to_structure(&psf_topo, &pqr.molecule)
            .expect("pair PSF with 4-atom PQR");
        assert_eq!(paired.atoms.len(), 4);
        assert_eq!(paired.bonds.len(), 3);
        assert!((paired.atoms.positions[0] - (-102.345)).abs() < 1e-6);

        // 反例：PSF (4 原子) 配对错配结构 (2 原子) 必须向用户给出明确说明
        let small_pqr = parse_pqr(
            "ATOM 1 N ALA A 1 0.0 0.0 0.0 -0.47 1.85\nATOM 2 CA ALA A 1 1.4 0.0 0.0 0.07 2.00\n",
        )
        .unwrap();
        let mismatch_err =
            apply_psf_topology_to_structure(&psf_topo, &small_pqr.molecule).unwrap_err();
        assert!(
            mismatch_err.to_string().contains("PSF topology mismatch")
                && mismatch_err.to_string().contains("4 atoms")
                && mismatch_err.to_string().contains("2 atoms"),
            "Mismatch must clearly explain counts to user: {mismatch_err}"
        );

        // 4. 真实 GPU 960x540 渲染配对后的 PQR+PSF 分子截图
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &paired).expect("upload paired");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        renderer.camera.orbit(0.45, 0.25);
        renderer.sync_camera_uniforms(&ctx.queue);
        let tex = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (960, 540), None)
            .expect("render P6-03 GPU scene");
        let out_path = std::env::temp_dir().join("molnova_p6_03_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 960, 540, &out_path)
            .expect("save P6-03 GPU screenshot");
        assert!(out_path.exists());
    }
}
