//! VASP POSCAR / CONTCAR Structure Parser (P6-04)
//!
//! 完整支持 VASP5 与 VASP4 POSCAR/CONTCAR 结构文件：
//! - 支持正缩放因子（线性倍率）与负缩放因子（目标晶胞总体积 Å³，`k = (-s / |det(A)|)^(1/3)`）语义并标注版本
//! - 完整支持非正交三斜/单斜 3×3 晶格矩阵与 `UnitCell` 精确构建（a, b, c, alpha, beta, gamma）
//! - 正确将 `Direct` 分数坐标与 `Cartesian`/`C`/`K` 笛卡尔坐标统一转换为 Å
//! - 支持可选 `Selective dynamics` 行并校验/保留每原子 `[bool; 3]` (T/F) 自由度属性
//! - 绝不通过文件扩展名猜测元素；旧版 VASP4 缺失元素符号行时返回明确映射提示与待补项数量

use crate::error::CompatError;
use molnova_core::atom::ElementIndex;
use molnova_core::molecule::{Molecule, UnitCell};

/// VASP POSCAR/CONTCAR 格式版本标注
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaspVersion {
    /// 旧版 VASP 4.x（第 6 行直接为各原子类型数量，无元素符号行）
    Vasp4,
    /// VASP 5.x+（第 6 行为元素符号行，第 7 行为各元素原子数量）
    Vasp5,
}

/// 坐标表示模式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaspCoordMode {
    Direct,
    Cartesian,
}

/// 缩放因子语义标注
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaspScaleSemantics {
    /// 正缩放因子：对 3×3 晶格基矢直接线性放大
    LinearFactor,
    /// 负缩放因子：`-scale` 代表目标晶胞总体积 (Å³)
    TargetVolumeAngstrom3,
}

/// 解析后的 VASP POSCAR/CONTCAR 完整结构数据
#[derive(Debug, Clone)]
pub struct VaspData {
    pub molecule: Molecule,
    pub version: VaspVersion,
    pub coord_mode: VaspCoordMode,
    pub raw_scale: f64,
    pub effective_linear_scale: f64,
    pub scale_semantics: VaspScaleSemantics,
    /// 缩放后的有效 3×3 晶格向量 `[a, b, c]`，单位 Å
    pub lattice_angstrom: [[f64; 3]; 3],
    pub species: Vec<String>,
    pub counts: Vec<usize>,
    /// 若文件声明了 `Selective dynamics`，按原子顺序保留 `[x_free, y_free, z_free]`
    pub selective_dynamics: Option<Vec<[bool; 3]>>,
}

/// 解析 VASP POSCAR/CONTCAR 文本（P6-04 契约公开函数）
///
/// - VASP5（含元素符号行）直接解析。
/// - 旧版 VASP4 缺少元素符号行时不会根据扩展名猜测元素，而是返回包含待补元素列表提示的明确错误；
///   调用方可通过 [`parse_vasp_with_species`] 传入用户显式指定的元素映射。
pub fn parse_vasp(content: &str) -> Result<VaspData, CompatError> {
    parse_vasp_with_species(content, None)
}

/// 解析 VASP POSCAR/CONTCAR 文本，支持为旧版 VASP4 显式提供元素符号映射
pub fn parse_vasp_with_species(
    content: &str,
    species_override: Option<&[&str]>,
) -> Result<VaspData, CompatError> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut lines = content.lines().enumerate();

    // Line 1: Comment / Title
    let (_, title_line) = lines.next().ok_or(CompatError::EmptyContent)?;
    let title = title_line.trim().to_string();

    // Line 2: Universal scaling factor (positive linear factor or negative target volume in Å³)
    let (scale_idx, scale_line) = lines.next().ok_or(CompatError::TruncatedData {
        format: "VASP",
        expected: "Line 2 scaling factor".to_string(),
        found: "EOF".to_string(),
    })?;
    let scale_tokens: Vec<&str> = scale_line.split_whitespace().collect();
    if scale_tokens.is_empty() {
        return Err(CompatError::InvalidFormat {
            format: "VASP",
            line: scale_idx + 1,
            message: "Missing universal scaling factor on line 2".to_string(),
        });
    }
    let raw_scale: f64 = scale_tokens[0]
        .parse()
        .map_err(|e| CompatError::InvalidFormat {
            format: "VASP",
            line: scale_idx + 1,
            message: format!("Invalid scaling factor '{}': {e}", scale_tokens[0]),
        })?;
    if !raw_scale.is_finite() || raw_scale == 0.0 {
        return Err(CompatError::InvalidFormat {
            format: "VASP",
            line: scale_idx + 1,
            message: format!("Scaling factor must be finite and non-zero, got {raw_scale}"),
        });
    }

    // Lines 3..=5: 3x3 raw lattice vectors (rows = a, b, c)
    let mut raw_lattice = [[0.0f64; 3]; 3];
    for (row_i, row) in raw_lattice.iter_mut().enumerate() {
        let (li_idx, li) = lines.next().ok_or(CompatError::TruncatedData {
            format: "VASP",
            expected: format!("Lattice vector row {}", row_i + 1),
            found: "EOF".to_string(),
        })?;
        let toks: Vec<&str> = li.split_whitespace().collect();
        if toks.len() < 3 {
            return Err(CompatError::InvalidFormat {
                format: "VASP",
                line: li_idx + 1,
                message: format!("Lattice row requires 3 floats, found '{}'", li.trim()),
            });
        }
        for j in 0..3 {
            let v: f64 = toks[j].parse().map_err(|e| CompatError::InvalidFormat {
                format: "VASP",
                line: li_idx + 1,
                message: format!("Invalid lattice component '{}': {e}", toks[j]),
            })?;
            if !v.is_finite() {
                return Err(CompatError::InvalidFormat {
                    format: "VASP",
                    line: li_idx + 1,
                    message: format!("Non-finite lattice component '{}'", toks[j]),
                });
            }
            row[j] = v;
        }
    }

    // Compute determinant |a · (b × c)| for scale semantics and degeneracy guard
    let raw_det = det3(raw_lattice);
    let raw_vol = raw_det.abs();
    if !raw_vol.is_finite() || raw_vol <= 1e-12 {
        return Err(CompatError::InvalidFormat {
            format: "VASP",
            line: 5,
            message: format!("Degenerate or zero-volume VASP lattice (|det| = {raw_vol})"),
        });
    }

    let (scale_semantics, effective_linear_scale) = if raw_scale > 0.0 {
        (VaspScaleSemantics::LinearFactor, raw_scale)
    } else {
        let target_vol = -raw_scale;
        let k = (target_vol / raw_vol).cbrt();
        (VaspScaleSemantics::TargetVolumeAngstrom3, k)
    };

    let mut lattice_angstrom = [[0.0f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            lattice_angstrom[i][j] = raw_lattice[i][j] * effective_linear_scale;
        }
    }
    let unit_cell = unit_cell_from_lattice_angstrom(lattice_angstrom).ok_or_else(|| {
        CompatError::InvalidFormat {
            format: "VASP",
            line: 5,
            message: "Failed to construct valid UnitCell from VASP lattice".to_string(),
        }
    })?;

    // Line 6: Species symbols (VASP5) OR Atom counts directly (VASP4)
    let (l6_idx, l6) = lines.next().ok_or(CompatError::TruncatedData {
        format: "VASP",
        expected: "Species symbols (VASP5) or atom counts (VASP4) line".to_string(),
        found: "EOF".to_string(),
    })?;
    let l6_toks: Vec<&str> = l6.split_whitespace().collect();
    if l6_toks.is_empty() {
        return Err(CompatError::InvalidFormat {
            format: "VASP",
            line: l6_idx + 1,
            message: "Empty species/counts line".to_string(),
        });
    }

    let is_vasp4 = l6_toks.iter().all(|t| t.parse::<usize>().is_ok());
    let (version, species, counts, counts_line_no) = if is_vasp4 {
        let counts = parse_counts(&l6_toks, l6_idx + 1)?;
        let mapped_species = match species_override {
            Some(ov) => {
                if ov.len() != counts.len() {
                    return Err(CompatError::InvalidFormat {
                        format: "VASP",
                        line: l6_idx + 1,
                        message: format!(
                            "VASP4 species mapping count mismatch: expected {} species for atom counts {:?}, got {}",
                            counts.len(),
                            counts,
                            ov.len()
                        ),
                    });
                }
                ov.iter().map(|s| s.trim().to_string()).collect::<Vec<_>>()
            }
            None => {
                let pending_slots: Vec<String> = counts
                    .iter()
                    .enumerate()
                    .map(|(idx, c)| format!("species[{}] ({} atoms)", idx + 1, c))
                    .collect();
                return Err(CompatError::InvalidFormat {
                    format: "VASP",
                    line: l6_idx + 1,
                    message: format!(
                        "Legacy VASP4 POSCAR lacks species symbols line; refusing to guess elements from file extension. Please supply explicit species mapping for {} slot(s): {}",
                        counts.len(),
                        pending_slots.join(", ")
                    ),
                });
            }
        };
        (VaspVersion::Vasp4, mapped_species, counts, l6_idx + 1)
    } else {
        let species: Vec<String> = match species_override {
            Some(ov) => ov.iter().map(|s| s.trim().to_string()).collect(),
            None => l6_toks.iter().map(|s| (*s).to_string()).collect(),
        };
        let (l7_idx, l7) = lines.next().ok_or(CompatError::TruncatedData {
            format: "VASP",
            expected: "VASP5 atom counts line".to_string(),
            found: "EOF".to_string(),
        })?;
        let l7_toks: Vec<&str> = l7.split_whitespace().collect();
        if l7_toks.is_empty() {
            return Err(CompatError::InvalidFormat {
                format: "VASP",
                line: l7_idx + 1,
                message: "Empty VASP5 atom counts line".to_string(),
            });
        }
        let counts = parse_counts(&l7_toks, l7_idx + 1)?;
        if species.len() != counts.len() {
            return Err(CompatError::InvalidFormat {
                format: "VASP",
                line: l7_idx + 1,
                message: format!(
                    "VASP5 species count ({}) does not match atom counts length ({})",
                    species.len(),
                    counts.len()
                ),
            });
        }
        (VaspVersion::Vasp5, species, counts, l7_idx + 1)
    };

    // Validate element symbols strictly (never silently fall back to unknown or extension)
    let mut species_elements = Vec::with_capacity(species.len());
    for sym in &species {
        let elem =
            ElementIndex::from_symbol_checked(sym).ok_or_else(|| CompatError::InvalidFormat {
                format: "VASP",
                line: counts_line_no,
                message: format!(
                    "Unrecognized chemical element symbol '{sym}' in VASP species list"
                ),
            })?;
        species_elements.push(elem);
    }

    let total_atoms: usize = counts
        .iter()
        .try_fold(0usize, |acc, &c| acc.checked_add(c))
        .ok_or_else(|| {
            CompatError::SecurityLimitExceeded("VASP atom counts overflow".to_string())
        })?;
    if total_atoms == 0 {
        return Err(CompatError::InvalidFormat {
            format: "VASP",
            line: counts_line_no,
            message: "Total atom count in VASP file cannot be 0".to_string(),
        });
    }
    if total_atoms > content.len() / 5 + 1 {
        return Err(CompatError::TruncatedData {
            format: "VASP",
            expected: format!("{total_atoms} atom coordinate lines"),
            found: format!("input buffer of {} bytes", content.len()),
        });
    }

    // Optional "Selective dynamics" line followed by Direct / Cartesian mode line
    let (mut mode_idx, mut mode_line) = lines.next().ok_or(CompatError::TruncatedData {
        format: "VASP",
        expected: "Coordinate mode (Direct/Cartesian) or Selective dynamics line".to_string(),
        found: "EOF".to_string(),
    })?;
    let mut has_selective_dynamics = false;
    if mode_line.trim_start().starts_with(['S', 's']) {
        has_selective_dynamics = true;
        let next = lines.next().ok_or(CompatError::TruncatedData {
            format: "VASP",
            expected: "Coordinate mode (Direct/Cartesian) after Selective dynamics".to_string(),
            found: "EOF".to_string(),
        })?;
        mode_idx = next.0;
        mode_line = next.1;
    }

    let mode_first = mode_line
        .trim_start()
        .chars()
        .next()
        .map(|c| c.to_ascii_lowercase());
    let coord_mode = match mode_first {
        Some('d') => VaspCoordMode::Direct,
        Some('c' | 'k') => VaspCoordMode::Cartesian,
        _ => {
            return Err(CompatError::InvalidFormat {
                format: "VASP",
                line: mode_idx + 1,
                message: format!(
                    "Expected 'Direct' or 'Cartesian'/'C'/'K' coordinate mode, found '{}'",
                    mode_line.trim()
                ),
            });
        }
    };

    // Expand per-atom species list
    let mut atom_species = Vec::with_capacity(total_atoms);
    for (s_idx, &count) in counts.iter().enumerate() {
        for _ in 0..count {
            atom_species.push((species[s_idx].as_str(), species_elements[s_idx]));
        }
    }

    // Build Molecule and optional Selective dynamics attributes
    let mut mol = Molecule::new();
    mol.name = if title.is_empty() {
        format!("VASP POSCAR ({version:?})")
    } else {
        title
    };
    mol.cell = Some(unit_cell);
    let chain_idx = mol.chains.intern("A");
    let res_idx = mol.residues.intern(chain_idx, 1, ' ', "CRY");

    let mut selective_flags = if has_selective_dynamics {
        Some(Vec::with_capacity(total_atoms))
    } else {
        None
    };

    for (atom_i, &(sym, elem)) in atom_species.iter().enumerate() {
        let (line_idx, line) = lines.next().ok_or(CompatError::TruncatedData {
            format: "VASP",
            expected: format!("{total_atoms} atom coordinate lines"),
            found: format!("{atom_i} lines before EOF"),
        })?;
        let toks: Vec<&str> = line.split_whitespace().collect();
        let min_toks = if has_selective_dynamics { 6 } else { 3 };
        if toks.len() < min_toks {
            return Err(CompatError::InvalidFormat {
                format: "VASP",
                line: line_idx + 1,
                message: format!(
                    "Atom line {} requires at least {min_toks} tokens, found '{}'",
                    atom_i + 1,
                    line.trim()
                ),
            });
        }

        let mut c = [0.0f64; 3];
        for j in 0..3 {
            let v: f64 = toks[j].parse().map_err(|e| CompatError::InvalidFormat {
                format: "VASP",
                line: line_idx + 1,
                message: format!("Invalid coordinate '{}': {e}", toks[j]),
            })?;
            if !v.is_finite() {
                return Err(CompatError::InvalidFormat {
                    format: "VASP",
                    line: line_idx + 1,
                    message: format!("Non-finite coordinate '{}'", toks[j]),
                });
            }
            c[j] = v;
        }

        let cart = match coord_mode {
            VaspCoordMode::Direct => [
                c[0] * lattice_angstrom[0][0]
                    + c[1] * lattice_angstrom[1][0]
                    + c[2] * lattice_angstrom[2][0],
                c[0] * lattice_angstrom[0][1]
                    + c[1] * lattice_angstrom[1][1]
                    + c[2] * lattice_angstrom[2][1],
                c[0] * lattice_angstrom[0][2]
                    + c[1] * lattice_angstrom[1][2]
                    + c[2] * lattice_angstrom[2][2],
            ],
            VaspCoordMode::Cartesian => [
                c[0] * effective_linear_scale,
                c[1] * effective_linear_scale,
                c[2] * effective_linear_scale,
            ],
        };

        if let Some(flags) = selective_flags.as_mut() {
            let mut tf = [false; 3];
            for j in 0..3 {
                tf[j] = match toks[3 + j].chars().next().map(|ch| ch.to_ascii_uppercase()) {
                    Some('T') => true,
                    Some('F') => false,
                    _ => {
                        return Err(CompatError::InvalidFormat {
                            format: "VASP",
                            line: line_idx + 1,
                            message: format!(
                                "Invalid Selective dynamics flag '{}' (expected T or F)",
                                toks[3 + j]
                            ),
                        });
                    }
                };
            }
            flags.push(tf);
        }

        let name_idx = mol.atom_names.intern(sym);
        mol.atoms.positions.extend_from_slice(&cart);
        mol.atoms.elements.push(elem);
        mol.atoms.name_indices.push(name_idx);
        mol.atoms.residue_indices.push(res_idx);
        mol.atoms.chain_indices.push(chain_idx);
    }

    Ok(VaspData {
        molecule: mol,
        version,
        coord_mode,
        raw_scale,
        effective_linear_scale,
        scale_semantics,
        lattice_angstrom,
        species,
        counts,
        selective_dynamics: selective_flags,
    })
}

fn parse_counts(tokens: &[&str], line_no: usize) -> Result<Vec<usize>, CompatError> {
    let mut counts = Vec::with_capacity(tokens.len());
    for tok in tokens {
        let n: usize = tok.parse().map_err(|e| CompatError::InvalidFormat {
            format: "VASP",
            line: line_no,
            message: format!("Invalid atom count '{tok}': {e}"),
        })?;
        counts.push(n);
    }
    Ok(counts)
}

fn det3(m: [[f64; 3]; 3]) -> f64 {
    let a = m[0];
    let b = m[1];
    let c = m[2];
    let cross = [
        b[1] * c[2] - b[2] * c[1],
        b[2] * c[0] - b[0] * c[2],
        b[0] * c[1] - b[1] * c[0],
    ];
    a[0] * cross[0] + a[1] * cross[1] + a[2] * cross[2]
}

/// 由 Å 单位的 3×3 晶格基矢 `[a, b, c]` 精确构造 `UnitCell`（支持任意非正交单斜/三斜晶胞）
pub fn unit_cell_from_lattice_angstrom(m: [[f64; 3]; 3]) -> Option<UnitCell> {
    let norm = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let dot = |u: [f64; 3], v: [f64; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let a = norm(m[0]);
    let b = norm(m[1]);
    let c = norm(m[2]);
    if !a.is_finite() || !b.is_finite() || !c.is_finite() || a <= 0.0 || b <= 0.0 || c <= 0.0 {
        return None;
    }
    let alpha = (dot(m[1], m[2]) / (b * c))
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees();
    let beta = (dot(m[0], m[2]) / (a * c))
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees();
    let gamma = (dot(m[0], m[1]) / (a * b))
        .clamp(-1.0, 1.0)
        .acos()
        .to_degrees();
    Some(UnitCell {
        a,
        b,
        c,
        alpha,
        beta,
        gamma,
        matrix_angstrom: m,
    })
}

#[cfg(test)]
mod verify_p6_04_tests {
    use super::*;
    use molnova_render::{
        GpuScene, RenderContext, RepresentationMode, SceneRenderer, save_texture_rgba8_png,
    };
    use std::path::PathBuf;

    fn fixture_path(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/vasp")
            .join(name)
    }

    #[test]
    fn verify_p6_04_vasp_poscar_nonorthogonal_direct_scale_and_vasp4_boundary() {
        // 1. 正例 A：非正交单斜/三斜晶胞 VASP5 + 正 scale=1.05 + Selective dynamics + Direct
        let mono_txt = std::fs::read_to_string(fixture_path("monoclinic_direct.vasp"))
            .expect("monoclinic_direct.vasp fixture must exist");
        let parsed = parse_vasp(&mono_txt).expect("valid VASP5 POSCAR must parse");

        assert_eq!(parsed.version, VaspVersion::Vasp5);
        assert_eq!(parsed.coord_mode, VaspCoordMode::Direct);
        assert_eq!(parsed.scale_semantics, VaspScaleSemantics::LinearFactor);
        assert!((parsed.effective_linear_scale - 1.05).abs() < 1e-12);
        assert_eq!(parsed.species, vec!["Si", "O"]);
        assert_eq!(parsed.counts, vec![2, 2]);
        assert_eq!(parsed.molecule.atoms.len(), 4);

        // 独立解析 oracle 核验非正交 Direct -> Cartesian (Å)
        let a = [4.9 * 1.05, 0.0, 0.0];
        let b = [1.2 * 1.05, 4.8 * 1.05, 0.0];
        let c = [0.5 * 1.05, 0.3 * 1.05, 5.4 * 1.05];
        let direct_oracle = [
            [0.0, 0.0, 0.0],
            [0.5, 0.5, 0.25],
            [0.25, 0.15, 0.5],
            [0.75, 0.85, 0.75],
        ];
        for (i, d) in direct_oracle.iter().enumerate() {
            let ex = d[0] * a[0] + d[1] * b[0] + d[2] * c[0];
            let ey = d[0] * a[1] + d[1] * b[1] + d[2] * c[1];
            let ez = d[0] * a[2] + d[1] * b[2] + d[2] * c[2];
            assert!(
                (parsed.molecule.atoms.positions[i * 3] - ex).abs() < 1e-9,
                "atom {i} X mismatch"
            );
            assert!(
                (parsed.molecule.atoms.positions[i * 3 + 1] - ey).abs() < 1e-9,
                "atom {i} Y mismatch"
            );
            assert!(
                (parsed.molecule.atoms.positions[i * 3 + 2] - ez).abs() < 1e-9,
                "atom {i} Z mismatch"
            );
        }

        // 核验非正交晶胞角度 alpha/beta/gamma 与解析值一致（gamma != 90°）
        let cell = parsed.molecule.cell.expect("unit cell must be populated");
        assert!(
            (cell.gamma - 90.0).abs() > 10.0,
            "monoclinic gamma must be non-orthogonal, got {}",
            cell.gamma
        );
        let expected_gamma = ((1.2f64) / (1.2f64.hypot(4.8))).acos().to_degrees();
        assert!((cell.gamma - expected_gamma).abs() < 1e-6);

        // 核验 Selective dynamics 完整保留
        let sd = parsed
            .selective_dynamics
            .as_ref()
            .expect("selective dynamics must be retained");
        assert_eq!(
            sd,
            &vec![
                [true, false, true],
                [false, false, false],
                [true, true, true],
                [false, true, false],
            ]
        );

        // 2. 正例 B：负缩放因子 (-125.0 Å³ 目标总体积) + Cartesian 坐标
        let neg_txt = std::fs::read_to_string(fixture_path("negative_volume_scale.vasp"))
            .expect("negative_volume_scale.vasp fixture must exist");
        let neg_parsed = parse_vasp(&neg_txt).expect("negative volume scale POSCAR must parse");
        assert_eq!(neg_parsed.version, VaspVersion::Vasp5);
        assert_eq!(neg_parsed.coord_mode, VaspCoordMode::Cartesian);
        assert_eq!(
            neg_parsed.scale_semantics,
            VaspScaleSemantics::TargetVolumeAngstrom3
        );
        // Raw det = 2.0 * 2.0 * 2.5 = 10.0 -> k = (125.0 / 10.0)^(1/3) = 12.5^(1/3)
        let expected_k = (125.0f64 / 10.0f64).cbrt();
        assert!((neg_parsed.effective_linear_scale - expected_k).abs() < 1e-9);
        assert!((det3(neg_parsed.lattice_angstrom).abs() - 125.0).abs() < 1e-8);
        assert!((neg_parsed.molecule.atoms.positions[0] - 0.2 * expected_k).abs() < 1e-9);
        assert!((neg_parsed.molecule.atoms.positions[4] - 0.8 * expected_k).abs() < 1e-9);

        // 3. 反例/边界 A：旧版 VASP4 缺失元素行 -> 绝不猜测元素，返回清晰映射提示与待补项
        let vasp4_txt = std::fs::read_to_string(fixture_path("vasp4_missing_species.poscar"))
            .expect("vasp4_missing_species.poscar fixture must exist");
        let vasp4_err = parse_vasp(&vasp4_txt)
            .expect_err("VASP4 without species mapping must fail with explicit prompt");
        let vasp4_msg = vasp4_err.to_string();
        assert!(
            vasp4_msg.contains("VASP4") && vasp4_msg.contains("species[1] (2 atoms)"),
            "unexpected VASP4 prompt: {vasp4_msg}"
        );
        // 显式提供映射后应正确解析并标注 Vasp4
        let vasp4_ok = parse_vasp_with_species(&vasp4_txt, Some(&["Si", "O"]))
            .expect("VASP4 with explicit species mapping must succeed");
        assert_eq!(vasp4_ok.version, VaspVersion::Vasp4);
        assert_eq!(vasp4_ok.molecule.atoms.len(), 4);
        assert_eq!(
            vasp4_ok.molecule.atoms.elements[0],
            ElementIndex::from_symbol_checked("Si").unwrap()
        );
        assert_eq!(
            vasp4_ok.molecule.atoms.elements[2],
            ElementIndex::from_symbol_checked("O").unwrap()
        );

        // 4. 反例/边界 B：错误映射数量、0 缩放因子、奇异晶格、非法 Selective dynamics 标志
        assert!(parse_vasp_with_species(&vasp4_txt, Some(&["Si"])).is_err());
        let zero_scale = mono_txt.replace("1.05", "0.0");
        assert!(parse_vasp(&zero_scale).is_err());
        let bad_sd = mono_txt.replace("T F T", "T X T");
        assert!(parse_vasp(&bad_sd).is_err());
        let singular = "Singular\n1.0\n1 0 0\n2 0 0\n0 0 1\nSi\n1\nDirect\n0 0 0\n";
        assert!(parse_vasp(singular).is_err());

        // 5. 真实 GPU 渲染非正交 2x2x2 超胞以产生可视验收证据 scene.png
        let mut supercell = Molecule::new();
        supercell.name = parsed.molecule.name.clone();
        supercell.cell = parsed.molecule.cell;
        let ch = supercell.chains.intern("A");
        let rs = supercell.residues.intern(ch, 1, ' ', "CRY");
        let lat = parsed.lattice_angstrom;
        for ix in 0..2 {
            for iy in 0..2 {
                for iz in 0..2 {
                    let shift = [
                        ix as f64 * lat[0][0] + iy as f64 * lat[1][0] + iz as f64 * lat[2][0],
                        ix as f64 * lat[0][1] + iy as f64 * lat[1][1] + iz as f64 * lat[2][1],
                        ix as f64 * lat[0][2] + iy as f64 * lat[1][2] + iz as f64 * lat[2][2],
                    ];
                    for i in 0..parsed.molecule.atoms.len() {
                        let p = [
                            parsed.molecule.atoms.positions[i * 3] + shift[0],
                            parsed.molecule.atoms.positions[i * 3 + 1] + shift[1],
                            parsed.molecule.atoms.positions[i * 3 + 2] + shift[2],
                        ];
                        let elem = parsed.molecule.atoms.elements[i];
                        let name = supercell.atom_names.intern(
                            parsed
                                .molecule
                                .atom_names
                                .get(parsed.molecule.atoms.name_indices[i])
                                .unwrap_or("X"),
                        );
                        supercell.atoms.positions.extend_from_slice(&p);
                        supercell.atoms.elements.push(elem);
                        supercell.atoms.name_indices.push(name);
                        supercell.atoms.residue_indices.push(rs);
                        supercell.atoms.chain_indices.push(ch);
                    }
                }
            }
        }
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, &supercell).expect("upload VASP supercell");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        renderer.camera.orbit(0.55, 0.30);
        renderer.sync_camera_uniforms(&ctx.queue);
        let tex = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (960, 540), None)
            .expect("render P6-04 GPU scene");
        let out_png = std::env::temp_dir().join("molnova_p6_04_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 960, 540, &out_png)
            .expect("save molnova_p6_04_scene.png");
        assert!(out_png.exists());
    }
}
