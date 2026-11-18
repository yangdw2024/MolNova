//! GRO Parser — GROMACS GRO 文件解析
//!
//! GRO 格式：
//! - 第 1 行：标题
//! - 第 2 行：原子数
//! - 每个原子行：
//!   列 1-5: 残基号
//!   列 6-10: 残基名
//!   列 11-15: 原子名
//!   列 16-20: 原子号
//!   列 21-28: X (nm)
//!   列 29-36: Y (nm)
//!   列 37-44: Z (nm)
//!   列 45-52: Vx (可选)
//!   列 53-60: Vy (可选)
//!   列 61-68: Vz (可选)
//! - 最后一行：盒向量

use crate::error::{ParseError, ParseResult};
use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};

/// 解析 GRO 文件内容
pub fn parse(content: &str) -> ParseResult<AtomBuffer> {
    let lines: Vec<&str> = content.lines().collect();

    if lines.len() < 3 {
        return Err(ParseError::Malformed {
            format: "gro",
            line: 0,
            field: "header".to_string(),
            message: "file too short, need at least 3 lines".to_string(),
        });
    }

    // 第 2 行：原子数
    let atom_count: usize = lines[1].trim().parse().map_err(|_| ParseError::Malformed {
        format: "gro",
        line: 2,
        field: "count".to_string(),
        message: format!("invalid atom count: '{}'", lines[1]),
    })?;

    let mut buffer = AtomBuffer::new(atom_count);

    // 原子行（第 3 行到第 2+atom_count 行）
    for i in 0..atom_count {
        let line_idx = 2 + i;
        if line_idx >= lines.len() {
            return Err(ParseError::Malformed {
                format: "gro",
                line: line_idx + 1,
                field: "truncated".to_string(),
                message: format!("expected {} atoms, file truncated", atom_count),
            });
        }

        let line = lines[line_idx];
        let atom = parse_gro_atom_line(line, line_idx + 1)?;

        buffer.positions.push(atom.0.0[0]);
        buffer.positions.push(atom.0.0[1]);
        buffer.positions.push(atom.0.0[2]);
        buffer.elements.push(atom.1);
        buffer.name_indices.push(0);
        buffer.residue_indices.push(0);
        buffer.chain_indices.push(0);
    }

    Ok(buffer)
}

/// 解析单个原子行，返回 (position_angstrom, element)
/// 用空白分隔解析，适应不同格式变体
fn parse_gro_atom_line(
    line: &str,
    line_num: usize,
) -> ParseResult<(PositionAngstrom, ElementIndex)> {
    let parts: Vec<&str> = line.split_whitespace().collect();

    if parts.len() < 5 {
        return Err(ParseError::Malformed {
            format: "gro",
            line: line_num,
            field: "fields".to_string(),
            message: format!("expected at least 5 fields, got {}", parts.len()),
        });
    }

    // 字段顺序：残基号 残基名 原子名 原子号 X Y Z [Vx Vy Vz]
    let atom_name = parts[2];
    let element = ElementIndex::from_symbol(atom_name);

    // X Y Z 是第 4,5,6 个字段（索引 4,5,6）
    let x_str = parts[4];
    let y_str = parts[5];
    let z_str = parts[6];

    let x_nm: f64 = x_str.parse().map_err(|_| ParseError::Malformed {
        format: "gro",
        line: line_num,
        field: "x".to_string(),
        message: format!("invalid x: '{}'", x_str),
    })?;

    let y_nm: f64 = y_str.parse().map_err(|_| ParseError::Malformed {
        format: "gro",
        line: line_num,
        field: "y".to_string(),
        message: format!("invalid y: '{}'", y_str),
    })?;

    let z_nm: f64 = z_str.parse().map_err(|_| ParseError::Malformed {
        format: "gro",
        line: line_num,
        field: "z".to_string(),
        message: format!("invalid z: '{}'", z_str),
    })?;

    // nm → Å 转换（1 nm = 10 Å）
    Ok((
        PositionAngstrom([x_nm * 10.0, y_nm * 10.0, z_nm * 10.0]),
        element,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_minimal_gro() {
        let gro = "Test molecule\n\
2\n\
1 HOH H1 1 0.0 0.0 0.0\n\
1 HOH O2 2 1.0 0.0 0.0\n\
1.0 1.0 1.0\n";
        let buffer = parse(gro).unwrap();
        assert_eq!(buffer.len(), 2);
    }

    #[test]
    fn test_nm_to_angstrom() {
        let gro = "Test\n\
1\n\
1 SOL OW1 1 0.1 0.2 0.3\n\
1.0 1.0 1.0\n";
        let buffer = parse(gro).unwrap();
        // 0.1 nm = 1.0 Å
        assert!(
            (buffer.positions[0] - 1.0).abs() < 1e-6,
            "x = {}",
            buffer.positions[0]
        );
        assert!(
            (buffer.positions[1] - 2.0).abs() < 1e-6,
            "y = {}",
            buffer.positions[1]
        );
        assert!(
            (buffer.positions[2] - 3.0).abs() < 1e-6,
            "z = {}",
            buffer.positions[2]
        );
    }
}
