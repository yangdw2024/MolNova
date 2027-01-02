//! XYZ Cartesian Coordinate File Parser (F7-01 / P6-02)
//!
//! 满足严谨科学规范与防御性安全边界：
//! - 正确解析标准与多帧 XYZ 格式（第 1 行原子数 N，第 2 行注释，后续 N 行为 元素名 X Y Z）
//! - 明确多帧读取策略 (`XyzFramePolicy::FirstFrameOnly` 默认读第一帧，`AllFrames` 读全帧)
//! - 支持通过 `AtomBatchSink` 馈入规范 `Molecule`
//! - 负坐标、无效元素符号、非有限值及截断数据均返回精确行号，严禁静默补零或吞掉未知元素

use crate::error::CompatError;
use crate::registry::feed_molecule_to_sink;
use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::element::ELEMENTS;
use molnova_core::molecule::Molecule;
use molnova_core::sha256::Sha256;
use molnova_io::streaming::{AtomBatchSink, ParseSummary};
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// 多帧 XYZ 解析策略
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum XyzFramePolicy {
    /// 默认策略：仅读取第一帧
    #[default]
    FirstFrameOnly,
    /// 读取文件内全部连续帧
    AllFrames,
}

/// 解析 XYZ 格式文本为单帧 Molecule（F7-01 / P6-02 契约：多帧默认第一帧）
pub fn parse_xyz(content: &str) -> Result<Molecule, CompatError> {
    let mut frames = parse_xyz_frames(content, XyzFramePolicy::FirstFrameOnly)?;
    frames.drain(..1).next().ok_or(CompatError::EmptyContent)
}

/// 按明确策略解析单帧或多帧 XYZ 文本
pub fn parse_xyz_frames(
    content: &str,
    policy: XyzFramePolicy,
) -> Result<Vec<Molecule>, CompatError> {
    if content.trim().is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    let file_sha = hasher.finalize_hex();

    let all_lines: Vec<&str> = content.lines().collect();
    let mut cursor = 0usize;
    let mut frames = Vec::new();

    while cursor < all_lines.len() {
        // 跳过帧间空行
        while cursor < all_lines.len() && all_lines[cursor].trim().is_empty() {
            cursor += 1;
        }
        if cursor >= all_lines.len() {
            break;
        }

        let header_line_no = cursor + 1;
        let count_token = all_lines[cursor].trim().trim_start_matches('\u{feff}');
        if count_token.len() > 16 {
            return Err(CompatError::SecurityLimitExceeded(format!(
                "Atom count string excessively long on line {header_line_no}"
            )));
        }
        let expected_atoms =
            count_token
                .parse::<usize>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "XYZ",
                    line: header_line_no,
                    message: format!(
                        "Expected integer atom count on line {header_line_no}, found '{count_token}': {e}"
                    ),
                })?;

        if expected_atoms == 0 {
            return Err(CompatError::InvalidFormat {
                format: "XYZ",
                line: header_line_no,
                message: "Atom count must be greater than 0".to_string(),
            });
        }
        if expected_atoms > 10_000_000 {
            return Err(CompatError::SecurityLimitExceeded(format!(
                "Atom count {expected_atoms} exceeds safety limit (10,000,000)"
            )));
        }
        cursor += 1;

        if cursor >= all_lines.len() {
            return Err(CompatError::TruncatedData {
                format: "XYZ",
                expected: format!("comment line and {expected_atoms} atom rows"),
                found: "EOF after atom count".to_string(),
            });
        }
        let comment_line = all_lines[cursor].trim().to_string();
        cursor += 1;

        let mut mol = Molecule {
            name: if comment_line.is_empty() {
                format!("XYZ_Frame_{}", frames.len() + 1)
            } else {
                comment_line
            },
            source: Some("XYZ".to_string()),
            source_sha256: Some(file_sha.clone()),
            ..Default::default()
        };

        let chain_idx = mol.chains.intern("A");
        let res_idx = mol.residues.intern(chain_idx, 1, ' ', "MOL");
        let remaining_lines = all_lines.len().saturating_sub(cursor);
        if expected_atoms > remaining_lines {
            return Err(CompatError::TruncatedData {
                format: "XYZ",
                expected: format!("{expected_atoms} atom rows"),
                found: format!("{remaining_lines} lines remaining"),
            });
        }
        let mut atom_buf = AtomBuffer::new(expected_atoms.min(65_536));
        let mut parsed_atoms = 0usize;

        while cursor < all_lines.len() && parsed_atoms < expected_atoms {
            let line_no = cursor + 1;
            let trimmed_line = all_lines[cursor].trim();
            cursor += 1;

            if trimmed_line.is_empty() {
                continue;
            }
            if trimmed_line.len() > 1024 {
                return Err(CompatError::SecurityLimitExceeded(format!(
                    "Line {line_no} exceeds maximum length 1024"
                )));
            }

            let tokens: Vec<&str> = trimmed_line.split_whitespace().collect();
            if tokens.len() < 4 {
                return Err(CompatError::InvalidFormat {
                    format: "XYZ",
                    line: line_no,
                    message: format!(
                        "Expected at least 4 tokens (<Element> <X> <Y> <Z>), found {}: '{}'",
                        tokens.len(),
                        trimmed_line
                    ),
                });
            }

            let sym = tokens[0];
            let elem_idx = parse_element_strict(sym, line_no)?;
            let x = parse_safe_f64(tokens[1], line_no, "X")?;
            let y = parse_safe_f64(tokens[2], line_no, "Y")?;
            let z = parse_safe_f64(tokens[3], line_no, "Z")?;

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
                expected: format!("{expected_atoms} atom coordinate rows"),
                found: format!("{parsed_atoms} rows before EOF"),
            });
        }

        mol.atoms = atom_buf;
        frames.push(mol);

        if policy == XyzFramePolicy::FirstFrameOnly {
            break;
        }
    }

    if frames.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    Ok(frames)
}

/// 将 XYZ 文本通过 `AtomBatchSink` 流式导入规范 `Molecule`（P6-02 契约）
pub fn parse_xyz_to_sink(
    content: &str,
    path_hint: &Path,
    sink: &mut dyn AtomBatchSink,
) -> Result<ParseSummary, CompatError> {
    let mol = parse_xyz(content)?;
    let sha = mol.source_sha256.clone().unwrap_or_default();
    let cancel = AtomicBool::new(false);
    let mut noop = |_n: u64| {};
    feed_molecule_to_sink(&mol, path_hint, sha, sink, &cancel, &mut noop).map_err(|e| {
        CompatError::InvalidFormat {
            format: "XYZ",
            line: 0,
            message: e.to_string(),
        }
    })
}

fn parse_safe_f64(token: &str, line: usize, coord_name: &str) -> Result<f64, CompatError> {
    if token.len() > 64 {
        return Err(CompatError::SecurityLimitExceeded(format!(
            "Number token '{token}' on line {line} too long"
        )));
    }
    let val = token
        .parse::<f64>()
        .map_err(|e| CompatError::InvalidFormat {
            format: "XYZ",
            line,
            message: format!("Failed to parse {coord_name} coordinate '{token}': {e}"),
        })?;

    if !val.is_finite() {
        return Err(CompatError::InvalidFormat {
            format: "XYZ",
            line,
            message: format!("Non-finite {coord_name} coordinate '{token}' (NaN or Inf)"),
        });
    }

    Ok(val)
}

fn parse_element_strict(sym: &str, line: usize) -> Result<ElementIndex, CompatError> {
    let clean = sym.trim();
    if clean.is_empty() {
        return Err(CompatError::InvalidFormat {
            format: "XYZ",
            line,
            message: "Empty element symbol".to_string(),
        });
    }
    // 支持标准元素符号与原子序数（1..=118），未知符号必须带行号报错
    if let Ok(z) = clean.parse::<u8>()
        && (1..=118).contains(&z)
    {
        return Ok(ElementIndex(z));
    }
    for (i, elem) in ELEMENTS.iter().enumerate() {
        if i > 0 && elem.symbol.eq_ignore_ascii_case(clean) {
            return Ok(ElementIndex(i as u8));
        }
    }
    Err(CompatError::InvalidFormat {
        format: "XYZ",
        line,
        message: format!("Invalid element symbol '{clean}'"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_frame_symbols_atomic_numbers_and_coordinates() {
        let content = "3\nWater molecule\nO 0.0 0.0 0.0\n1 0.757 0.586 0.0\nh -0.757 0.586 0.0\n";
        let molecule = parse_xyz(content).expect("single-frame XYZ should parse");

        assert_eq!(molecule.name, "Water molecule");
        assert_eq!(molecule.atoms.len(), 3);
        assert_eq!(molecule.atoms.elements[0].0, 8);
        assert_eq!(molecule.atoms.elements[1].0, 1);
        assert_eq!(molecule.atoms.elements[2].0, 1);
        assert_eq!(molecule.atoms.positions, [0.0, 0.0, 0.0, 0.757, 0.586, 0.0, -0.757, 0.586, 0.0]);
    }

    #[test]
    fn parses_all_frames_and_default_parser_keeps_first_frame_only() {
        let content = "1\nfirst\nC 1 2 3\n\n1\nsecond\n8 4 5 6\n";

        let first = parse_xyz(content).expect("default XYZ parser should parse first frame");
        assert_eq!(first.name, "first");
        assert_eq!(first.atoms.elements[0].0, 6);

        let frames = parse_xyz_frames(content, XyzFramePolicy::AllFrames)
            .expect("all-frame XYZ parser should parse both frames");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].name, "first");
        assert_eq!(frames[1].name, "second");
        assert_eq!(frames[1].atoms.elements[0].0, 8);
    }

    #[test]
    fn accepts_whitespace_and_crlf_and_preserves_extended_comment() {
        let content = "  1  \r\nLattice=\"10 0 0 0 10 0 0 0 10\" Properties=species:S:1:pos:R:3\r\n  si\t-1.0\t2.0\t3.0  \r\n";
        let molecule = parse_xyz(content).expect("whitespace and CRLF should be accepted");

        assert_eq!(molecule.name, "Lattice=\"10 0 0 0 10 0 0 0 10\" Properties=species:S:1:pos:R:3");
        assert_eq!(molecule.atoms.elements[0].0, 14);
        assert_eq!(molecule.atoms.positions, [-1.0, 2.0, 3.0]);
    }

    #[test]
    fn rejects_non_finite_coordinates() {
        for coordinate in ["NaN", "inf", "-Inf"] {
            let content = format!("1\nbad coordinate\nC {coordinate} 0.0 0.0\n");
            assert!(
                matches!(parse_xyz(&content), Err(CompatError::InvalidFormat { message, .. }) if message.contains("Non-finite")),
                "coordinate {coordinate} should be rejected"
            );
        }
    }

    #[test]
    fn rejects_mismatched_atom_counts_and_truncated_headers() {
        let mismatched = "3\nmissing row\nC 0 0 0\nH 1 0 0\n";
        assert!(matches!(
            parse_xyz(mismatched),
            Err(CompatError::TruncatedData { .. })
        ));

        assert!(matches!(
            parse_xyz("1\n"),
            Err(CompatError::TruncatedData { .. })
        ));
        assert!(matches!(
            parse_xyz("1\ncomment\n"),
            Err(CompatError::TruncatedData { .. })
        ));
    }

    #[test]
    fn rejects_empty_zero_and_oversized_inputs() {
        assert!(matches!(parse_xyz("\r\n \t"), Err(CompatError::EmptyContent)));
        assert!(matches!(
            parse_xyz("0\nempty\n"),
            Err(CompatError::InvalidFormat { message, .. }) if message.contains("greater than 0")
        ));
        assert!(matches!(
            parse_xyz("10000001\nlarge\n"),
            Err(CompatError::SecurityLimitExceeded(_))
        ));

        let oversized_line = format!("1\nlong line\nC 0 0 0 {}\n", "x".repeat(1020));
        assert!(matches!(
            parse_xyz(&oversized_line),
            Err(CompatError::SecurityLimitExceeded(message)) if message.contains("maximum length")
        ));
    }

    #[test]
    fn rejects_invalid_element_and_malformed_coordinate_tokens() {
        assert!(matches!(
            parse_xyz("1\nunknown\nXx 0 0 0\n"),
            Err(CompatError::InvalidFormat { message, .. }) if message.contains("Invalid element symbol")
        ));
        assert!(matches!(
            parse_xyz("1\nmalformed\nC not-a-number 0 0\n"),
            Err(CompatError::InvalidFormat { message, .. }) if message.contains("Failed to parse X")
        ));
        assert!(matches!(
            parse_xyz("1\nshort\nC 0 0\n"),
            Err(CompatError::InvalidFormat { message, .. }) if message.contains("at least 4 tokens")
        ));
    }
}
