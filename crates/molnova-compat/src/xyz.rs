//! XYZ Cartesian Coordinate File Parser (F7-01)
//!
//! 满足严谨科学规范与防御性安全边界：
//! - 正确解析标准 XYZ 格式（第 1 行原子数 N，第 2 行注释，后续 N 行为 元素名 X Y Z）
//! - 防御超长字符、格式混淆、非法指数及 NaN/Inf 坐标攻击
//! - 数据截断或原子数不匹配时明确抛出 TruncatedData 错误，严禁静默补零

use crate::error::CompatError;
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::Molecule;
use molnova_core::sha256::Sha256;

/// 解析 XYZ 格式文本为 Molecule（F7-01 契约公开函数）
pub fn parse_xyz(content: &str) -> Result<Molecule, CompatError> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut lines = trimmed.lines().enumerate();

    // 1. 读取原子总数
    let (line_0_idx, first_line) = lines.next().ok_or(CompatError::EmptyContent)?;
    let count_token = first_line.trim();
    if count_token.len() > 16 {
        return Err(CompatError::SecurityLimitExceeded(
            "Atom count string excessively long in XYZ header".to_string(),
        ));
    }
    let expected_atoms = count_token
        .parse::<usize>()
        .map_err(|e| CompatError::InvalidFormat {
            format: "XYZ",
            line: line_0_idx + 1,
            message: format!(
                "Expected integer atom count on line 1, found '{}': {}",
                count_token, e
            ),
        })?;

    if expected_atoms == 0 {
        return Err(CompatError::InvalidFormat {
            format: "XYZ",
            line: line_0_idx + 1,
            message: "Atom count must be greater than 0".to_string(),
        });
    }

    if expected_atoms > 10_000_000 {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "Atom count {} exceeds safety limit (10,000,000)",
            expected_atoms
        )));
    }

    // 2. 读取注释/标题行
    let comment_line = lines
        .next()
        .map(|(_, l)| l.trim().to_string())
        .unwrap_or_default();

    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());

    let mut mol = Molecule {
        name: if comment_line.is_empty() {
            "XYZ_Molecule".to_string()
        } else {
            comment_line
        },
        source: Some("XYZ".to_string()),
        source_sha256: Some(hasher.finalize_hex()),
        ..Default::default()
    };

    let chain_idx = mol.chains.intern("A");
    let res_idx = mol.residues.intern(chain_idx, 1, ' ', "MOL");
    let mut atom_buf = AtomBuffer::new(expected_atoms);

    let mut parsed_atoms = 0;

    for (line_idx, line) in lines {
        let trimmed_line = line.trim();
        if trimmed_line.is_empty() {
            continue;
        }

        if parsed_atoms >= expected_atoms {
            // 已达指定帧大小，若是多帧只读取首帧
            break;
        }

        if trimmed_line.len() > 1024 {
            return Err(CompatError::SecurityLimitExceeded(format!(
                "Line {} exceeds maximum length 1024",
                line_idx + 1
            )));
        }

        let tokens: Vec<&str> = trimmed_line.split_whitespace().collect();
        if tokens.len() < 4 {
            return Err(CompatError::InvalidFormat {
                format: "XYZ",
                line: line_idx + 1,
                message: format!(
                    "Expected at least 4 tokens (<Element> <X> <Y> <Z>), found {}: '{}'",
                    tokens.len(),
                    trimmed_line
                ),
            });
        }

        let sym = tokens[0];
        let elem_idx = match_element_symbol(sym);

        let x = parse_safe_f64(tokens[1], line_idx + 1, "X")?;
        let y = parse_safe_f64(tokens[2], line_idx + 1, "Y")?;
        let z = parse_safe_f64(tokens[3], line_idx + 1, "Z")?;

        let name_idx = mol.atom_names.intern(sym);

        atom_buf.positions.extend_from_slice(&[x, y, z]);
        atom_buf.elements.push(elem_idx);
        atom_buf.name_indices.push(name_idx);
        atom_buf.residue_indices.push(res_idx);
        atom_buf.chain_indices.push(chain_idx);

        parsed_atoms += 1;
    }

    if parsed_atoms < expected_atoms {
        return Err(CompatError::TruncatedData {
            format: "XYZ",
            expected: format!("{} atom coordinate rows", expected_atoms),
            found: format!("{} rows before EOF", parsed_atoms),
        });
    }

    mol.atoms = atom_buf;
    Ok(mol)
}

fn parse_safe_f64(token: &str, line: usize, coord_name: &str) -> Result<f64, CompatError> {
    if token.len() > 64 {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "Number token '{}' on line {} too long",
            token, line
        )));
    }
    let val = token
        .parse::<f64>()
        .map_err(|e| CompatError::InvalidFormat {
            format: "XYZ",
            line,
            message: format!(
                "Failed to parse {} coordinate '{}': {}",
                coord_name, token, e
            ),
        })?;

    if !val.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "XYZ",
            line,
            message: format!(
                "Non-finite {} coordinate '{}' (NaN or Inf)",
                coord_name, token
            ),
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
