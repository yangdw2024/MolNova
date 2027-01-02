//! Tripos Sybyl MOL2 File Parser (F7-01 / P6-03)
//!
//! 支持完整的 Tripos 记录块解析与键级/部分电荷保真：
//! - `@<TRIPOS>MOLECULE`: 分子名、原子数、键数、电荷模式
//! - `@<TRIPOS>ATOM`: 坐标 (Å)、Sybyl 原子类型 (如 C.3, C.ar, O.2)、残基子结构、部分电荷 (`partial_charges`)
//! - `@<TRIPOS>BOND`: 键连接与键型 (1, 2, 3, ar, am)，无向去重
//! - `@<TRIPOS>CRYSIN`: 晶胞尺寸与夹角 (a, b, c, α, β, γ)
//! - 严格防止自环键、悬空键、无效原子 ID、非有限部分电荷与畸变浮点数

use crate::error::CompatError;
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::bond::{BondBuffer, BondOrder, BondOrigin};
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::sha256::Sha256;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// 完整 MOL2 解析结果（含逐原子部分电荷与 Sybyl 类型保真）
#[derive(Debug, Clone)]
pub struct Mol2Data {
    pub molecule: Molecule,
    pub partial_charges: Vec<Option<f64>>,
    pub sybyl_types: Vec<String>,
    pub bond_orders: Vec<Mol2BondOrder>,
}

/// MOL2 原始键级枚举（区分单/双/三/芳香/酰胺键）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mol2BondOrder {
    Single,
    Double,
    Triple,
    Aromatic,
    Amide,
    Unknown,
}

/// 解析 Tripos MOL2 文本为 Molecule（F7-01 兼容契约公开函数）
pub fn parse_mol2(content: &str) -> Result<Molecule, CompatError> {
    parse_mol2_detailed(content).map(|d| d.molecule)
}

/// 解析 Tripos MOL2 文本为完整 `Mol2Data`（P6-03 契约：保真 bond order 与部分电荷）
pub fn parse_mol2_detailed(content: &str) -> Result<Mol2Data, CompatError> {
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

    for (line_idx, line) in content.lines().enumerate() {
        let t = line.trim().trim_start_matches('\u{feff}');
        if t.is_empty() || t.starts_with('#') {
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
            expected: format!("{na} atoms as specified in MOLECULE header"),
            found: format!("{atom_count} atom records in ATOM block"),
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
    let mut partial_charges = Vec::with_capacity(atom_count);
    let mut sybyl_types = Vec::with_capacity(atom_count);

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

        // 第 9 列（索引 8）为可选部分电荷，出现时必须为有限实数
        let charge = if tokens.len() >= 9 {
            Some(parse_f64_token(tokens[8], line_num, "charge")?)
        } else {
            None
        };

        let res_idx = mol.residues.intern(chain_idx, subst_id, ' ', subst_name);
        let name_idx = mol.atom_names.intern(atom_name);

        let elem_sym = atom_type.split('.').next().unwrap_or(atom_type);
        let elem_idx = match_element_symbol(elem_sym);

        atom_buf.positions.extend_from_slice(&[x, y, z]);
        atom_buf.elements.push(elem_idx);
        atom_buf.name_indices.push(name_idx);
        atom_buf.residue_indices.push(res_idx);
        atom_buf.chain_indices.push(chain_idx);

        partial_charges.push(charge);
        sybyl_types.push(atom_type.to_string());
        id_to_idx.insert(raw_id, soa_idx);
    }
    mol.atoms = atom_buf;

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
    let mut bond_orders = Vec::with_capacity(bond_count);
    let mut seen_bonds: HashSet<(usize, usize)> = HashSet::with_capacity(bond_count);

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
                message: format!("Self-loop bond rejected for atom ID {origin_id}"),
            });
        }

        let &soa_a = id_to_idx
            .get(&origin_id)
            .ok_or_else(|| CompatError::InvalidFormat {
                format: "MOL2",
                line: line_num,
                message: format!("Bond references non-existent origin atom ID {origin_id}"),
            })?;
        let &soa_b = id_to_idx
            .get(&target_id)
            .ok_or_else(|| CompatError::InvalidFormat {
                format: "MOL2",
                line: line_num,
                message: format!("Bond references non-existent target atom ID {target_id}"),
            })?;

        let canonical = if soa_a < soa_b {
            (soa_a, soa_b)
        } else {
            (soa_b, soa_a)
        };
        if !seen_bonds.insert(canonical) {
            continue;
        }

        let btype = tokens[3].to_ascii_lowercase();
        let (order, mol2_order) = match btype.as_str() {
            "1" => (BondOrder::Single, Mol2BondOrder::Single),
            "am" => (BondOrder::Single, Mol2BondOrder::Amide),
            "2" => (BondOrder::Double, Mol2BondOrder::Double),
            "3" => (BondOrder::Triple, Mol2BondOrder::Triple),
            "ar" => (BondOrder::Aromatic, Mol2BondOrder::Aromatic),
            _ => (BondOrder::Unknown, Mol2BondOrder::Unknown),
        };

        let id_a = molnova_core::atom::AtomId::from_index(soa_a)?;
        let id_b = molnova_core::atom::AtomId::from_index(soa_b)?;

        bond_buf.push(id_a, id_b, order, BondOrigin::SourceUnambiguous)?;
        bond_orders.push(mol2_order);
    }
    mol.bonds = bond_buf;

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

    Ok(Mol2Data {
        molecule: mol,
        partial_charges,
        sybyl_types,
        bond_orders,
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
            format: "MOL2",
            line,
            message: format!("Failed to parse {name} '{token}': {e}"),
        })?;
    if !val.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "MOL2",
            line,
            message: format!("Non-finite {name} '{token}'"),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn element_symbol(index: ElementIndex) -> &'static str {
        ELEMENTS[index.0 as usize].symbol
    }

    #[test]
    fn parses_mol2_sections_orders_substructure_and_crysin() {
        let source = "\
@<TRIPOS>MOLECULE
Mixed_Sections
5 5 1 0 1
SMALL
USER_CHARGES

@<TRIPOS>ATOM
10 C1  0.0 0.0 0.0 C.ar 7 RING -0.15
42 N1  1.4 0.0 0.0 N.am 7 RING 0.42
99 O1  2.1 1.0 0.0 O.2  7 RING -0.51
120 Cl1 3.0 1.0 0.0 Cl  7 RING
250 H1  3.0 2.0 0.0 H   7 RING 0.24
@<TRIPOS>BOND
1 99 10 1
2 10 42 2
3 42 99 3
4 99 120 ar
5 120 250 am
@<TRIPOS>SUBSTRUCTURE
7 RING 1 TEMP 0 **** 0 ROOT
@<TRIPOS>CRYSIN
10.0 20.0 30.0 90.0 90.0 120.0 1 1
";

        let data = parse_mol2_detailed(source).expect("complete MOL2 should parse");

        assert_eq!(data.molecule.name, "Mixed_Sections");
        assert_eq!(data.molecule.atoms.len(), 5);
        assert_eq!(data.molecule.bonds.len(), 5);
        assert_eq!(data.sybyl_types, ["C.ar", "N.am", "O.2", "Cl", "H"]);
        assert_eq!(data.partial_charges, [Some(-0.15), Some(0.42), Some(-0.51), None, Some(0.24)]);
        assert_eq!(
            data.bond_orders,
            [
                Mol2BondOrder::Single,
                Mol2BondOrder::Double,
                Mol2BondOrder::Triple,
                Mol2BondOrder::Aromatic,
                Mol2BondOrder::Amide,
            ]
        );

        assert_eq!(data.molecule.bonds.atom_a.iter().map(|id| id.0).collect::<Vec<_>>(), [0, 0, 1, 2, 3]);
        assert_eq!(data.molecule.bonds.atom_b.iter().map(|id| id.0).collect::<Vec<_>>(), [2, 1, 2, 3, 4]);
        assert_eq!(data.molecule.bonds.order[4], BondOrder::Single);
        assert_eq!(
            data.molecule.atoms.elements.iter().map(|&e| element_symbol(e)).collect::<Vec<_>>(),
            ["C", "N", "O", "Cl", "H"]
        );

        let residue = data.molecule.residues.get(data.molecule.atoms.residue_indices[0]);
        assert_eq!(residue.map(|r| (r.res_seq, r.res_name.as_str())), Some((7, "RING")));
        let cell = data.molecule.cell.expect("CRYSIN should populate the unit cell");
        assert_eq!((cell.a, cell.b, cell.c), (10.0, 20.0, 30.0));
        assert_eq!((cell.alpha, cell.beta, cell.gamma), (90.0, 90.0, 120.0));
    }

    #[test]
    fn parse_mol2_delegating_api_returns_molecule() {
        let source = "\
@<TRIPOS>MOLECULE
One
1 0
SMALL
NO_CHARGES
@<TRIPOS>ATOM
1 C 0.0 0.0 0.0 C.3
";

        let molecule = parse_mol2(source).expect("simple MOL2 should parse");
        assert_eq!(molecule.atoms.len(), 1);
        assert!(molecule.bonds.is_empty());
    }

    #[test]
    fn rejects_empty_and_missing_mandatory_sections() {
        assert!(matches!(parse_mol2_detailed("  \n\t"), Err(CompatError::EmptyContent)));
        assert!(matches!(
            parse_mol2_detailed("@<TRIPOS>ATOM\n1 C 0 0 0 C.3\n"),
            Err(CompatError::InvalidFormat { format: "MOL2", .. })
        ));
        assert!(matches!(
            parse_mol2_detailed("@<TRIPOS>MOLECULE\nM\n1 0\nSMALL\n"),
            Err(CompatError::InvalidFormat { format: "MOL2", .. })
        ));
    }

    #[test]
    fn rejects_malformed_and_truncated_records() {
        let short_atom = "@<TRIPOS>MOLECULE\nM\n1 0\n@<TRIPOS>ATOM\n1 C 0 0 0\n";
        assert!(matches!(
            parse_mol2_detailed(short_atom),
            Err(CompatError::InvalidFormat { format: "MOL2", .. })
        ));

        let short_bond = "@<TRIPOS>MOLECULE\nM\n2 1\n@<TRIPOS>ATOM\n1 C 0 0 0 C.3\n2 C 1 0 0 C.3\n@<TRIPOS>BOND\n1 1 2\n";
        assert!(matches!(
            parse_mol2_detailed(short_bond),
            Err(CompatError::InvalidFormat { format: "MOL2", .. })
        ));

        let truncated = "@<TRIPOS>MOLECULE\nM\n2 0\n@<TRIPOS>ATOM\n1 C 0 0 0 C.3\n";
        assert!(matches!(
            parse_mol2_detailed(truncated),
            Err(CompatError::TruncatedData { format: "MOL2", .. })
        ));
    }

    #[test]
    fn rejects_invalid_bond_references_and_nonfinite_charge() {
        let missing_atom = "@<TRIPOS>MOLECULE\nM\n2 1\n@<TRIPOS>ATOM\n10 C 0 0 0 C.3\n20 C 1 0 0 C.3\n@<TRIPOS>BOND\n1 10 99 1\n";
        assert!(matches!(
            parse_mol2_detailed(missing_atom),
            Err(CompatError::InvalidFormat { format: "MOL2", .. })
        ));

        let nonfinite_charge = "@<TRIPOS>MOLECULE\nM\n1 0\n@<TRIPOS>ATOM\n1 C 0 0 0 C.3 1 MOL NaN\n";
        assert!(matches!(
            parse_mol2_detailed(nonfinite_charge),
            Err(CompatError::InvalidFormat { format: "MOL2", .. })
        ));
    }
}
