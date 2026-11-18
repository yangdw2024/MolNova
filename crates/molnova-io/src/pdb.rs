//! PDB Parser — 固定列宽 PDB 文件解析
//!
//! PDB 格式是固定列宽格式：
//! - 列 1-6: Record name
//! - 列 7-11: Atom serial number
//! - 列 13-16: Atom name
//! - 列 17: Alternate location indicator
//! - 列 18-20: Residue name
//! - 列 22: Chain identifier
//! - 列 23-26: Residue sequence number
//! - 列 27: Code for insertion of residues
//! - 列 31-38: X coordinate
//! - 列 39-46: Y coordinate
//! - 列 47-54: Z coordinate
//! - 列 55-60: Occupancy
//! - 列 61-66: Temperature factor
//! - 列 77-78: Element symbol

use crate::error::{ParseError, ParseResult};
use crate::hybrid36;
use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};

/// 解析 PDB 文件内容
pub fn parse(content: &str) -> ParseResult<AtomBuffer> {
    let mut buffer = AtomBuffer::new(1024);

    for (line_idx, line) in content.lines().enumerate() {
        if line.len() < 6 {
            continue;
        }
        let record = line[0..6].trim();

        match record {
            "ATOM" | "HETATM" => {
                let atom = parse_atom_line(line, line_idx + 1)?;
                buffer.positions.push(atom.position.0[0]);
                buffer.positions.push(atom.position.0[1]);
                buffer.positions.push(atom.position.0[2]);
                buffer.elements.push(atom.element);
                buffer.name_indices.push(0); // TODO: name interning
                buffer.residue_indices.push(0); // TODO: residue interning
                buffer.chain_indices.push(0); // TODO: chain interning
            }
            "ENDMDL" => {
                // 多 MODEL：当前只取第一个 MODEL
                break;
            }
            _ => {
                // 其他记录暂时忽略
            }
        }
    }

    Ok(buffer)
}

/// 解析单个 ATOM/HETATM 行
fn parse_atom_line(line: &str, line_num: usize) -> ParseResult<PdbAtom> {
    // 固定列宽解析（注意 Rust 的字符串索引是字节，不是字符）
    // 为了简化，我们用字符位置切片
    let chars: Vec<char> = line.chars().collect();

    if chars.len() < 54 {
        return Err(ParseError::Malformed {
            format: "pdb",
            line: line_num,
            field: "line_length".to_string(),
            message: format!("line too short: {} chars", chars.len()),
        });
    }

    // 原子号（列 7-11，1-based → 索引 6..11）
    let serial_str: String = chars[6..11].iter().collect();
    let _serial = hybrid36::decode(5, serial_str.trim())?;

    // 原子名（列 13-16）
    let name: String = chars[12..16].iter().collect();

    // 残基名（列 18-20）
    let _residue: String = chars[17..20].iter().collect();

    // 链 ID（列 22）
    let _chain: String = chars[21..22].iter().collect();

    // 残基号（列 23-26）
    let residue_str: String = chars[22..26].iter().collect();
    let _residue_num = hybrid36::decode(4, residue_str.trim())?;

    // X 坐标（列 31-38）
    let x_str: String = chars[30..38].iter().collect();
    let x: f64 = x_str.trim().parse().map_err(|_| ParseError::Malformed {
        format: "pdb",
        line: line_num,
        field: "x".to_string(),
        message: format!("invalid x coordinate: '{}'", x_str),
    })?;

    // Y 坐标（列 39-46）
    let y_str: String = chars[38..46].iter().collect();
    let y: f64 = y_str.trim().parse().map_err(|_| ParseError::Malformed {
        format: "pdb",
        line: line_num,
        field: "y".to_string(),
        message: format!("invalid y coordinate: '{}'", y_str),
    })?;

    // Z 坐标（列 47-54）
    let z_str: String = chars[46..54].iter().collect();
    let z: f64 = z_str.trim().parse().map_err(|_| ParseError::Malformed {
        format: "pdb",
        line: line_num,
        field: "z".to_string(),
        message: format!("invalid z coordinate: '{}'", z_str),
    })?;

    // 元素符号（列 77-78，如果存在）
    let element = if chars.len() >= 78 {
        let elem_str: String = chars[76..78].iter().collect();
        ElementIndex::from_symbol(elem_str.trim())
    } else {
        // 从原子名猜测
        ElementIndex::from_symbol(name.trim())
    };

    Ok(PdbAtom {
        element,
        position: PositionAngstrom([x, y, z]),
    })
}

/// 解析后的原子数据
struct PdbAtom {
    element: ElementIndex,
    position: PositionAngstrom,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_minimal_pdb() {
        let pdb = "ATOM      1  H   HOH A   1      10.000  10.000  10.000  1.00  0.00           H\n\
                   ATOM      2  O   HOH A   1      10.000  10.000  11.000  1.00  0.00           O\n\
                   END\n";
        let buffer = parse(pdb).unwrap();
        assert_eq!(buffer.len(), 2);
    }
}
