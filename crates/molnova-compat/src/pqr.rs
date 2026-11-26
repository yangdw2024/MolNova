//! PQR (Position, Charge, Radius) File Parser (P6-03)
//!
//! 兼容 APBS / PDB2PQR 逐列宽容空白分隔格式（同时支持含链 ID 的 11 列与无链 ID 的 10 列记录）：
//! - 完整保真每原子三维坐标 (Å)、部分电荷 (`charges`, e) 与原子半径 (`radii`, Å)
//! - 严格拒绝无效/非有限坐标、无效电荷及负值或非有限半径，并报告精确行号

use crate::error::CompatError;
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::sha256::Sha256;

/// PQR 解析结果：规范 `Molecule` + 逐原子电荷 (e) 与半径 (Å)
#[derive(Debug, Clone)]
pub struct PqrData {
    pub molecule: Molecule,
    pub charges: Vec<f64>,
    pub radii: Vec<f64>,
}

/// 解析 PQR 文本（支持宽容空白分隔与可选链 ID 列，严格拒绝畸变坐标/负半径）
pub fn parse_pqr(content: &str) -> Result<PqrData, CompatError> {
    if content.trim().is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    let sha = hasher.finalize_hex();

    let mut mol = Molecule {
        name: "PQR_Structure".to_string(),
        source: Some("PQR".to_string()),
        source_sha256: Some(sha),
        ..Default::default()
    };

    let mut atom_buf = AtomBuffer::new(128);
    let mut charges = Vec::new();
    let mut radii = Vec::new();

    for (idx, raw_line) in content.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.trim().trim_start_matches('\u{feff}');
        if line.is_empty()
            || line.starts_with("REMARK")
            || line.starts_with("TITLE")
            || line.starts_with("HEADER")
            || line.starts_with("TER")
            || line.starts_with("END")
            || line.starts_with('#')
        {
            continue;
        }

        if line.starts_with("CRYST1") {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 7
                && let (Ok(a), Ok(b), Ok(c), Ok(al), Ok(be), Ok(ga)) = (
                    parts[1].parse::<f64>(),
                    parts[2].parse::<f64>(),
                    parts[3].parse::<f64>(),
                    parts[4].parse::<f64>(),
                    parts[5].parse::<f64>(),
                    parts[6].parse::<f64>(),
                )
            {
                mol.cell = UnitCell::from_pdb_cryst1(a, b, c, al, be, ga);
            }
            continue;
        }

        if !(line.starts_with("ATOM") || line.starts_with("HETATM")) {
            continue;
        }

        let tokens: Vec<&str> = line.split_whitespace().collect();
        // 支持两种标准 PQR 列布局：
        // - 10 列 (无 chainID): Field Serial Name ResName ResSeq X Y Z Charge Radius
        // - 11+ 列 (含 chainID): Field Serial Name ResName ChainID ResSeq X Y Z Charge Radius
        if tokens.len() < 10 {
            return Err(CompatError::InvalidFormat {
                format: "PQR",
                line: line_no,
                message: format!(
                    "PQR ATOM/HETATM line requires at least 10 whitespace-delimited fields, found {}",
                    tokens.len()
                ),
            });
        }

        let atom_name = tokens[2];
        let res_name = tokens[3];

        // 末尾 5 列固定为 X, Y, Z, Charge, Radius（容忍可选 chainID 与扩展尾列）
        let (chain_str, res_seq_tok, x_tok, y_tok, z_tok, q_tok, r_tok) = if tokens.len() == 10 {
            (
                "A", tokens[4], tokens[5], tokens[6], tokens[7], tokens[8], tokens[9],
            )
        } else {
            // 判断 tokens[4] 是 chainID 还是 resSeq
            if tokens[4].parse::<i32>().is_ok()
                && tokens[5].parse::<f64>().is_ok()
                && tokens.len() == 10
            {
                (
                    "A", tokens[4], tokens[5], tokens[6], tokens[7], tokens[8], tokens[9],
                )
            } else {
                (
                    tokens[4], tokens[5], tokens[6], tokens[7], tokens[8], tokens[9], tokens[10],
                )
            }
        };

        let res_seq: i32 = res_seq_tok
            .parse()
            .map_err(|_| CompatError::InvalidFormat {
                format: "PQR",
                line: line_no,
                message: format!("Invalid residue sequence number '{res_seq_tok}'"),
            })?;

        let x = parse_finite_f64(x_tok, line_no, "X")?;
        let y = parse_finite_f64(y_tok, line_no, "Y")?;
        let z = parse_finite_f64(z_tok, line_no, "Z")?;
        let charge = parse_finite_f64(q_tok, line_no, "charge")?;
        let radius = parse_finite_f64(r_tok, line_no, "radius")?;
        if radius < 0.0 {
            return Err(CompatError::InvalidFormat {
                format: "PQR",
                line: line_no,
                message: format!("Negative atomic radius {radius} rejected"),
            });
        }

        let elem = ElementIndex::from_pdb_atom_name(atom_name).unwrap_or(ElementIndex::UNKNOWN);
        let chain_idx = mol.chains.intern(chain_str);
        let res_idx = mol.residues.intern(chain_idx, res_seq, ' ', res_name);
        let name_idx = mol.atom_names.intern(atom_name);

        atom_buf.positions.extend_from_slice(&[x, y, z]);
        atom_buf.elements.push(elem);
        atom_buf.name_indices.push(name_idx);
        atom_buf.residue_indices.push(res_idx);
        atom_buf.chain_indices.push(chain_idx);
        charges.push(charge);
        radii.push(radius);
    }

    if atom_buf.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    mol.atoms = atom_buf;
    Ok(PqrData {
        molecule: mol,
        charges,
        radii,
    })
}

fn parse_finite_f64(token: &str, line: usize, field: &str) -> Result<f64, CompatError> {
    let v = token
        .parse::<f64>()
        .map_err(|e| CompatError::InvalidFormat {
            format: "PQR",
            line,
            message: format!("Invalid {field} '{token}': {e}"),
        })?;
    if !v.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "PQR",
            line,
            message: format!("Non-finite {field} '{token}'"),
        });
    }
    Ok(v)
}
