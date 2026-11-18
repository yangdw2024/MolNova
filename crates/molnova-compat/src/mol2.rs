//! Tripos Sybyl MOL2 File Parser (F7-01)
//!
//! 支持完整的 Tripos 记录块解析：
//! - `@<TRIPOS>MOLECULE`: 分子名、原子数、键数、电荷模式
//! - `@<TRIPOS>ATOM`: 坐标 (Å)、Sybyl 原子类型 (如 C.3, C.ar, O.2)、残基子结构 (Substructure)、部分电荷
//! - `@<TRIPOS>BOND`: 键连接与键型 (1, 2, 3, ar, am)
//! - `@<TRIPOS>CRYSIN`: 晶胞尺寸与夹角 (a, b, c, α, β, γ)
//! - 严格防止自环键、悬空键、无效原子 ID 与畸变浮点数

use crate::error::CompatError;
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::bond::{BondBuffer, BondOrder, BondOrigin};
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::sha256::Sha256;
use std::collections::HashMap;

/// 解析 Tripos MOL2 文本为 Molecule（F7-01 契约公开函数）
pub fn parse_mol2(content: &str) -> Result<Molecule, CompatError> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    if !trimmed.contains("@<TRIPOS>MOLECULE") || !trimmed.contains("@<TRIPOS>ATOM") {
        return Err(CompatError::InvalidFormat {
            format: "MOL2",
            line: 1,
            message: "Missing mandatory @<TRIPOS>MOLECULE or @<TRIPOS>ATOM record".to_string(),
        });
    }

    let mut current_section = "";
    let mut mol_name = "MOL2_Molecule".to_string();
    let mut num_atoms_header = None;
    let mut num_bonds_header = None;
    let mut mol_lines_read = 0;

    let mut atom_lines = Vec::new();
    let mut bond_lines = Vec::new();
    let mut crysin_line = None;

    for (line_idx, line) in trimmed.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }

        if t.starts_with("@<TRIPOS>") {
            current_section = t;
            mol_lines_read = 0;
            continue;
        }

        match current_section {
            "@<TRIPOS>MOLECULE" => {
                if mol_lines_read == 0 {
                    mol_name = t.to_string();
                } else if mol_lines_read == 1 {
                    let parts: Vec<&str> = t.split_whitespace().collect();
                    if let Some(na) = parts.first().and_then(|s| s.parse::<usize>().ok()) {
                        num_atoms_header = Some(na);
                    }
                    if let Some(nb) = parts.get(1).and_then(|s| s.parse::<usize>().ok()) {
                        num_bonds_header = Some(nb);
                    }
                }
                mol_lines_read += 1;
            }
            "@<TRIPOS>ATOM" => {
                atom_lines.push((line_idx + 1, t));
            }
            "@<TRIPOS>BOND" => {
                bond_lines.push((line_idx + 1, t));
            }
            "@<TRIPOS>CRYSIN" if crysin_line.is_none() => {
                crysin_line = Some((line_idx + 1, t));
            }
            _ => {}
        }
    }

    let atom_count = atom_lines.len();
    if atom_count == 0 {
        return Err(CompatError::InvalidFormat {
            format: "MOL2",
            line: 1,
            message: "No atoms found in @<TRIPOS>ATOM section".to_string(),
        });
    }

    if let Some(na) = num_atoms_header
        && na != atom_count
    {
        return Err(CompatError::TruncatedData {
            format: "MOL2",
            expected: format!("{} atoms as specified in MOLECULE header", na),
            found: format!("{} atom records in ATOM block", atom_count),
        });
    }

    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());

    let mut mol = Molecule {
        name: mol_name,
        source: Some("MOL2".to_string()),
        source_sha256: Some(hasher.finalize_hex()),
        ..Default::default()
    };

    let chain_idx = mol.chains.intern("A");
    let mut atom_buf = AtomBuffer::new(atom_count);

    // 记录 atom_id (1-based 或任意整数) 到 SOA 0-based 连续索引的映射
    let mut id_to_idx = HashMap::new();

    for (soa_idx, &(line_num, line)) in atom_lines.iter().enumerate() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 6 {
            return Err(CompatError::InvalidFormat {
                format: "MOL2",
                line: line_num,
                message: format!(
                    "ATOM line requires at least id, name, x, y, z, and type; found {}: '{}'",
                    tokens.len(),
                    line
                ),
            });
        }

        let raw_id: i64 = tokens[0].parse().map_err(|_| CompatError::InvalidFormat {
            format: "MOL2",
            line: line_num,
            message: format!("Invalid atom ID token: '{}'", tokens[0]),
        })?;

        let atom_name = tokens[1];
        let x = parse_f64_token(tokens[2], line_num, "X")?;
        let y = parse_f64_token(tokens[3], line_num, "Y")?;
        let z = parse_f64_token(tokens[4], line_num, "Z")?;
        let atom_type = tokens[5];

        let subst_name = if tokens.len() >= 8 { tokens[7] } else { "MOL" };
        let subst_id = if tokens.len() >= 7 {
            tokens[6].parse::<i32>().unwrap_or(1)
        } else {
            1
        };

        let res_idx = mol.residues.intern(chain_idx, subst_id, ' ', subst_name);
        let name_idx = mol.atom_names.intern(atom_name);

        // 提取 Sybyl 元素符号 (如 C.3 -> C, Fe -> Fe, N.am -> N)
        let elem_sym = atom_type.split('.').next().unwrap_or(atom_type);
        let elem_idx = match_element_symbol(elem_sym);

        atom_buf.positions.extend_from_slice(&[x, y, z]);
        atom_buf.elements.push(elem_idx);
        atom_buf.name_indices.push(name_idx);
        atom_buf.residue_indices.push(res_idx);
        atom_buf.chain_indices.push(chain_idx);

        id_to_idx.insert(raw_id, soa_idx);
    }
    mol.atoms = atom_buf;

    // 解析键块
    let bond_count = bond_lines.len();
    if let Some(nb) = num_bonds_header
        && nb != bond_count
    {
        tracing::warn!(
            "MOL2 header specified {} bonds, but found {}",
            nb,
            bond_count
        );
    }

    let mut bond_buf = BondBuffer::new(bond_count);
    for &(line_num, line) in &bond_lines {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 4 {
            return Err(CompatError::InvalidFormat {
                format: "MOL2",
                line: line_num,
                message: format!(
                    "BOND line requires bond_id, origin, target, and type; found '{}'",
                    line
                ),
            });
        }

        let origin_id: i64 = tokens[1].parse().map_err(|_| CompatError::InvalidFormat {
            format: "MOL2",
            line: line_num,
            message: format!("Invalid origin atom id: '{}'", tokens[1]),
        })?;
        let target_id: i64 = tokens[2].parse().map_err(|_| CompatError::InvalidFormat {
            format: "MOL2",
            line: line_num,
            message: format!("Invalid target atom id: '{}'", tokens[2]),
        })?;

        if origin_id == target_id {
            return Err(CompatError::InvalidFormat {
                format: "MOL2",
                line: line_num,
                message: format!("Self-loop bond rejected for atom ID {}", origin_id),
            });
        }

        let &soa_a = id_to_idx
            .get(&origin_id)
            .ok_or_else(|| CompatError::InvalidFormat {
                format: "MOL2",
                line: line_num,
                message: format!("Bond references non-existent origin atom ID {}", origin_id),
            })?;
        let &soa_b = id_to_idx
            .get(&target_id)
            .ok_or_else(|| CompatError::InvalidFormat {
                format: "MOL2",
                line: line_num,
                message: format!("Bond references non-existent target atom ID {}", target_id),
            })?;

        let btype = tokens[3].to_ascii_lowercase();
        let order = match btype.as_str() {
            "1" | "am" => BondOrder::Single,
            "2" => BondOrder::Double,
            "3" => BondOrder::Triple,
            "ar" => BondOrder::Aromatic,
            _ => BondOrder::Unknown,
        };

        let id_a = molnova_core::atom::AtomId::from_index(soa_a)?;
        let id_b = molnova_core::atom::AtomId::from_index(soa_b)?;

        bond_buf.push(id_a, id_b, order, BondOrigin::SourceUnambiguous)?;
    }
    mol.bonds = bond_buf;

    // 解析晶胞
    if let Some((line_num, line)) = crysin_line {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 6
            && let (Ok(a), Ok(b), Ok(c), Ok(alpha), Ok(beta), Ok(gamma)) = (
                parts[0].parse::<f64>(),
                parts[1].parse::<f64>(),
                parts[2].parse::<f64>(),
                parts[3].parse::<f64>(),
                parts[4].parse::<f64>(),
                parts[5].parse::<f64>(),
            )
        {
            mol.cell = UnitCell::from_pdb_cryst1(a, b, c, alpha, beta, gamma);
        } else {
            tracing::warn!("Failed to parse CRYSIN record on line {}", line_num);
        }
    }

    Ok(mol)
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
            format: "MOL2",
            line,
            message: format!("Failed to parse {} coordinate '{}': {}", name, token, e),
        })?;
    if !val.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "MOL2",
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
