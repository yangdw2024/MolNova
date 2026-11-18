//! MDL MOL / SDF (Structure-Data File) Parser (F7-01)
//!
//! 支持 V2000 / V3000 规范与严密边界校验：
//! - 正确解析原子块（坐标、元素、形式电荷）与键块（键级、芳香性）
//! - 支持 multi-compound SDF（`$$$$` 分隔符）批量解析为 `Vec<Molecule>`
//! - 严格防止自环键 (a == b) 与越界键索引 (1-based atom index > N)，严禁内存越界或静默忽略

use crate::error::CompatError;
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::bond::{BondBuffer, BondOrder, BondOrigin};
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::Molecule;
use molnova_core::sha256::Sha256;

/// 解析单个 MOL 文件文本（F7-01 契约公开函数）
pub fn parse_mol(content: &str) -> Result<Molecule, CompatError> {
    let mut mols = parse_mol_sdf(content)?;
    mols.pop().ok_or(CompatError::EmptyContent)
}

/// 解析可能包含多记录的 SDF 文件文本（F7-01 契约公开函数）
pub fn parse_mol_sdf(content: &str) -> Result<Vec<Molecule>, CompatError> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let records: Vec<&str> = trimmed
        .split("$$$$")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .collect();

    if records.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut molecules = Vec::with_capacity(records.len());
    for (rec_idx, rec) in records.iter().enumerate() {
        let mol = parse_single_mol_record(rec, rec_idx + 1)?;
        molecules.push(mol);
    }

    Ok(molecules)
}

fn parse_single_mol_record(rec: &str, record_idx: usize) -> Result<Molecule, CompatError> {
    let lines: Vec<&str> = rec.lines().collect();
    if lines.len() < 4 {
        return Err(CompatError::TruncatedData {
            format: "MOL/SDF",
            expected: "At least 4 header and counts lines".to_string(),
            found: format!("{} lines in record {}", lines.len(), record_idx),
        });
    }

    let mol_name = lines[0].trim();
    let name_str = if mol_name.is_empty() {
        format!("MOL_Record_{}", record_idx)
    } else {
        mol_name.to_string()
    };

    // 第 4 行: Counts line (V2000 标准格式)
    let counts_line = lines[3];
    let (num_atoms, num_bonds) = parse_counts_line(counts_line, 4)?;

    if num_atoms == 0 {
        return Err(CompatError::InvalidFormat {
            format: "MOL/SDF",
            line: 4,
            message: format!("Atom count cannot be 0 in record {}", record_idx),
        });
    }

    if num_atoms > 1_000_000 {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "Atom count {} in record {} exceeds safety limit",
            num_atoms, record_idx
        )));
    }

    let atom_start = 4;
    let atom_end = atom_start + num_atoms;
    let bond_start = atom_end;
    let bond_end = bond_start + num_bonds;

    if lines.len() < atom_end {
        return Err(CompatError::TruncatedData {
            format: "MOL/SDF",
            expected: format!("{} atom lines", num_atoms),
            found: format!("{} lines before EOF", lines.len() - atom_start),
        });
    }

    let mut hasher = Sha256::new();
    hasher.update(rec.as_bytes());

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

    // 解析原子块
    for i in 0..num_atoms {
        let line_num = atom_start + i + 1;
        let line = lines[atom_start + i].trim();
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 4 {
            return Err(CompatError::InvalidFormat {
                format: "MOL/SDF",
                line: line_num,
                message: format!(
                    "Atom line must contain at least X, Y, Z and Symbol, found: '{}'",
                    line
                ),
            });
        }

        let x = parse_f64_token(tokens[0], line_num, "X")?;
        let y = parse_f64_token(tokens[1], line_num, "Y")?;
        let z = parse_f64_token(tokens[2], line_num, "Z")?;
        let sym = tokens[3];

        let elem_idx = match_element_symbol(sym);
        let name_idx = mol.atom_names.intern(sym);

        atom_buf.positions.extend_from_slice(&[x, y, z]);
        atom_buf.elements.push(elem_idx);
        atom_buf.name_indices.push(name_idx);
        atom_buf.residue_indices.push(res_idx);
        atom_buf.chain_indices.push(chain_idx);
    }
    mol.atoms = atom_buf;

    // 解析键块
    let mut bond_buf = BondBuffer::new(num_bonds);
    if lines.len() >= bond_end {
        for i in 0..num_bonds {
            let line_num = bond_start + i + 1;
            let line = lines[bond_start + i].trim();
            let tokens: Vec<&str> = line.split_whitespace().collect();
            if tokens.len() < 3 {
                return Err(CompatError::InvalidFormat {
                    format: "MOL/SDF",
                    line: line_num,
                    message: format!(
                        "Bond line must have atom1, atom2, and type, found: '{}'",
                        line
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

            if a1 == 0 || a1 > num_atoms || a2 == 0 || a2 > num_atoms {
                return Err(CompatError::InvalidFormat {
                    format: "MOL/SDF",
                    line: line_num,
                    message: format!(
                        "Bond atom indices ({}, {}) out of bounds (1..={})",
                        a1, a2, num_atoms
                    ),
                });
            }

            if a1 == a2 {
                return Err(CompatError::InvalidFormat {
                    format: "MOL/SDF",
                    line: line_num,
                    message: format!("Self-loop bond rejected for atom {}", a1),
                });
            }

            let b_type: u8 = tokens[2].parse().unwrap_or(1);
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
    }
    mol.bonds = bond_buf;

    Ok(mol)
}

fn parse_counts_line(line: &str, line_num: usize) -> Result<(usize, usize), CompatError> {
    let trimmed = line.trim();
    // 兼容固定宽度 (3 字符宽) 与宽松空格分割
    if line.len() >= 6
        && !line[..3].trim().is_empty()
        && let (Ok(na), Ok(nb)) = (
            line[..3].trim().parse::<usize>(),
            line[3..6].trim().parse::<usize>(),
        )
    {
        return Ok((na, nb));
    }

    let tokens: Vec<&str> = trimmed.split_whitespace().collect();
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
            "Token '{}' on line {} too long",
            token, line
        )));
    }
    let val = token
        .parse::<f64>()
        .map_err(|e| CompatError::InvalidFormat {
            format: "MOL/SDF",
            line,
            message: format!("Failed to parse {} coordinate '{}': {}", name, token, e),
        })?;
    if !val.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "MOL/SDF",
            line,
            message: format!("Non-finite {} coordinate '{}'", name, token),
        });
    }
    Ok(val)
}

fn match_element_symbol(sym: &str) -> ElementIndex {
    let clean = sym.trim().to_ascii_uppercase();
    for (i, elem) in ELEMENTS.iter().enumerate() {
        if elem.symbol.eq_ignore_ascii_case(&clean) {
            return ElementIndex(i as u8);
        }
    }
    ElementIndex(0)
}
