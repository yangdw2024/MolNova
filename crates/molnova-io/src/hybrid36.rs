//! Hybrid36 & Source Serial — PDB 编号解码（十进制 / 标准 hybrid-36 / Packmol 十六进制）

use crate::error::{ParseError, ParseResult};

/// PDB 源 serial 编码策略
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SerialScheme {
    Decimal,
    Hybrid36,
    PackmolDecimalThenHex,
    AutoValidated,
}

/// 解码后的源 serial 结果，始终保留原始 5 字节标签（不作为唯一 AtomId）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedSerial {
    pub raw_bytes: [u8; 5],
    pub value: i64,
    pub used_scheme: SerialScheme,
}

/// 兼容旧签名
pub fn decode(width: usize, text: &str) -> ParseResult<i64> {
    decode_hybrid36(width, text)
}

/// 标准 cctbx/PDB hybrid-36 解码
///
/// - width = 5:
///   - `-9999 ..= 99999`: 十进制
///   - `A0000 ..= ZZZZZ`: `100_000 ..= 43_770_015`
///   - `a0000 ..= zzzzz`: `43_770_016 ..= 87_440_031`
/// - width = 4:
///   - `-999 ..= 9999`: 十进制
///   - `A000 ..= ZZZZ`: `10_000 ..= 1_223_055`
///   - `a000 ..= zzzz`: `1_223_056 ..= 2_436_111`
pub fn decode_hybrid36(width: usize, token: &str) -> ParseResult<i64> {
    if width != 4 && width != 5 {
        return Err(ParseError::Hybrid36(format!(
            "unsupported hybrid36 width {width}, expected 4 or 5"
        )));
    }
    if token.len() > width {
        return Err(ParseError::Hybrid36(format!(
            "token '{token}' length {} exceeds width {width}",
            token.len()
        )));
    }

    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err(ParseError::Hybrid36("empty serial token".to_string()));
    }

    // 纯十进制（允许前导负号）
    let is_decimal = if let Some(rest) = trimmed.strip_prefix('-') {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
    } else {
        trimmed.bytes().all(|b| b.is_ascii_digit())
    };
    if is_decimal {
        return trimmed
            .parse::<i64>()
            .map_err(|e| ParseError::Hybrid36(format!("invalid decimal '{trimmed}': {e}")));
    }

    // 混合 36 进制必须恰好占满 width 字符，且首字符为字母
    if trimmed.len() != width {
        return Err(ParseError::Hybrid36(format!(
            "hybrid36 alphanumeric token '{trimmed}' must have exact width {width}"
        )));
    }

    let bytes = trimmed.as_bytes();
    let first = bytes[0];
    let is_upper = first.is_ascii_uppercase();
    let is_lower = first.is_ascii_lowercase();
    if !is_upper && !is_lower {
        return Err(ParseError::Hybrid36(format!(
            "hybrid36 token '{trimmed}' must start with A-Z or a-z"
        )));
    }

    let mut base36_val: i64 = 0;
    for &b in bytes {
        let digit = if b.is_ascii_digit() {
            (b - b'0') as i64
        } else if is_upper && b.is_ascii_uppercase() {
            (b - b'A') as i64 + 10
        } else if is_lower && b.is_ascii_lowercase() {
            (b - b'a') as i64 + 10
        } else {
            return Err(ParseError::Hybrid36(format!(
                "invalid or mixed-case character in hybrid36 token '{trimmed}'"
            )));
        };
        base36_val = base36_val * 36 + digit;
    }

    let pow = 36_i64.pow((width - 1) as u32);
    let min_base36 = 10 * pow;
    let dec_cap = 10_i64.pow(width as u32);
    let upper_span = 26 * pow;

    let value = if is_upper {
        base36_val - min_base36 + dec_cap
    } else {
        base36_val - min_base36 + dec_cap + upper_span
    };

    Ok(value)
}

/// 将不超过 5 字节的切片转为定长 `[u8; 5]`（右对齐左侧补空格，或原样截取）
pub fn to_raw_serial_5(token: &str) -> ParseResult<[u8; 5]> {
    let b = token.as_bytes();
    if b.len() > 5 {
        return Err(ParseError::Hybrid36(format!(
            "raw serial '{token}' exceeds 5 bytes"
        )));
    }
    let mut out = [b' '; 5];
    let start = 5 - b.len();
    out[start..].copy_from_slice(b);
    Ok(out)
}

/// 按显式编码策略与 0-based 记录序号 `ordinal` 解码 PDB 5 字节源 serial
pub fn decode_source_serial(
    token: &str,
    scheme: SerialScheme,
    ordinal: usize,
) -> ParseResult<DecodedSerial> {
    let raw_bytes = to_raw_serial_5(token)?;
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err(ParseError::Hybrid36("empty source serial".to_string()));
    }

    match scheme {
        SerialScheme::Decimal => {
            if !trimmed.bytes().all(|b| b.is_ascii_digit()) {
                return Err(ParseError::Hybrid36(format!(
                    "expected decimal serial at ordinal {ordinal}, got '{trimmed}'"
                )));
            }
            let value = trimmed
                .parse::<i64>()
                .map_err(|e| ParseError::Hybrid36(format!("invalid decimal '{trimmed}': {e}")))?;
            Ok(DecodedSerial {
                raw_bytes,
                value,
                used_scheme: SerialScheme::Decimal,
            })
        }
        SerialScheme::Hybrid36 => {
            let value = decode_hybrid36(5, trimmed)?;
            Ok(DecodedSerial {
                raw_bytes,
                value,
                used_scheme: SerialScheme::Hybrid36,
            })
        }
        SerialScheme::PackmolDecimalThenHex => {
            let value = if ordinal < 99_999 {
                if !trimmed.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(ParseError::SerialSequence {
                        line: ordinal + 1,
                        ordinal,
                        raw: trimmed.to_string(),
                        message: format!(
                            "Packmol ordinal {ordinal} (<99999) requires decimal serial"
                        ),
                    });
                }
                let v = trimmed.parse::<i64>().map_err(|e| {
                    ParseError::Hybrid36(format!("invalid decimal '{trimmed}': {e}"))
                })?;
                if v != (ordinal as i64) + 1 {
                    return Err(ParseError::SerialSequence {
                        line: ordinal + 1,
                        ordinal,
                        raw: trimmed.to_string(),
                        message: format!("expected serial {}, got {v}", ordinal + 1),
                    });
                }
                v
            } else {
                if trimmed.len() != 5 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(ParseError::SerialSequence {
                        line: ordinal + 1,
                        ordinal,
                        raw: trimmed.to_string(),
                        message: format!(
                            "Packmol ordinal {ordinal} (>=99999) requires 5-digit hex serial"
                        ),
                    });
                }
                let v = i64::from_str_radix(trimmed, 16)
                    .map_err(|e| ParseError::Hybrid36(format!("invalid hex '{trimmed}': {e}")))?;
                if v != (ordinal as i64) + 1 {
                    return Err(ParseError::SerialSequence {
                        line: ordinal + 1,
                        ordinal,
                        raw: trimmed.to_string(),
                        message: format!(
                            "expected hex serial 0x{:X} ({}), got 0x{trimmed} ({v})",
                            ordinal + 1,
                            ordinal + 1
                        ),
                    });
                }
                v
            };
            Ok(DecodedSerial {
                raw_bytes,
                value,
                used_scheme: SerialScheme::PackmolDecimalThenHex,
            })
        }
        SerialScheme::AutoValidated => {
            if trimmed.bytes().all(|b| b.is_ascii_digit()) {
                let v = trimmed.parse::<i64>().map_err(|e| {
                    ParseError::Hybrid36(format!("invalid decimal '{trimmed}': {e}"))
                })?;
                // 仅当 ordinal < 99999 时才是常规十进制；超过 99999 且全数字则可能是 hex
                if ordinal >= 99_999
                    && trimmed.len() == 5
                    && let Ok(hex_v) = i64::from_str_radix(trimmed, 16)
                    && hex_v == (ordinal as i64) + 1
                {
                    return Ok(DecodedSerial {
                        raw_bytes,
                        value: hex_v,
                        used_scheme: SerialScheme::PackmolDecimalThenHex,
                    });
                }
                return Ok(DecodedSerial {
                    raw_bytes,
                    value: v,
                    used_scheme: SerialScheme::Decimal,
                });
            }

            // 若包含非十六进制字母（G-Z / g-z），只可能是 hybrid36
            if trimmed
                .bytes()
                .any(|b| matches!(b, b'G'..=b'Z' | b'g'..=b'z'))
            {
                let v = decode_hybrid36(5, trimmed)?;
                return Ok(DecodedSerial {
                    raw_bytes,
                    value: v,
                    used_scheme: SerialScheme::Hybrid36,
                });
            }

            // 全部是十六进制字符（含 A-F / a-f）：仅当严格匹配 ordinal + 1 时判定为 Packmol hex，不静默猜测
            if ordinal >= 99_999
                && trimmed.len() == 5
                && let Ok(hex_v) = i64::from_str_radix(trimmed, 16)
                && hex_v == (ordinal as i64) + 1
            {
                return Ok(DecodedSerial {
                    raw_bytes,
                    value: hex_v,
                    used_scheme: SerialScheme::PackmolDecimalThenHex,
                });
            }

            let v = decode_hybrid36(5, trimmed)?;
            Ok(DecodedSerial {
                raw_bytes,
                value: v,
                used_scheme: SerialScheme::Hybrid36,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn hybrid36_boundary() {
        assert_eq!(decode_hybrid36(5, "00001").unwrap(), 1);
        assert_eq!(decode_hybrid36(5, "99999").unwrap(), 99_999);
        assert_eq!(decode_hybrid36(5, "A0000").unwrap(), 100_000);
        assert_eq!(decode_hybrid36(5, "ZZZZZ").unwrap(), 43_770_015);
        assert_eq!(decode_hybrid36(5, "a0000").unwrap(), 43_770_016);
        assert_eq!(decode_hybrid36(4, "9999").unwrap(), 9_999);
        assert_eq!(decode_hybrid36(4, "A000").unwrap(), 10_000);
        assert_eq!(decode_hybrid36(4, "a000").unwrap(), 1_223_056);
    }

    #[test]
    fn test_decimal() {
        assert_eq!(decode(5, "00001").unwrap(), 1);
        assert_eq!(decode(5, "99999").unwrap(), 99_999);
        assert_eq!(decode(4, "0001").unwrap(), 1);
    }

    #[test]
    fn test_hybrid36_upper() {
        assert_eq!(decode(5, "A0000").unwrap(), 100_000);
    }

    #[test]
    fn test_mixed_case_error() {
        assert!(decode_hybrid36(5, "aB000").is_err());
        assert!(decode_hybrid36(5, "Ab000").is_err());
    }

    #[test]
    fn test_invalid_char() {
        assert!(decode_hybrid36(5, "A-000").is_err());
        assert!(decode_hybrid36(5, "1A000").is_err());
        assert!(decode_hybrid36(5, "123456").is_err());
    }

    #[test]
    fn verify_f1_01_serial_schemes_and_real_pdb() {
        // 1. Packmol 边界正例：99999 -> 186A0 (100000) -> 4E812 (321554)
        let d99999 =
            decode_source_serial("99999", SerialScheme::PackmolDecimalThenHex, 99_998).unwrap();
        assert_eq!(d99999.value, 99_999);
        assert_eq!(d99999.raw_bytes, *b"99999");

        let d100k =
            decode_source_serial("186A0", SerialScheme::PackmolDecimalThenHex, 99_999).unwrap();
        assert_eq!(d100k.value, 100_000);
        assert_eq!(d100k.raw_bytes, *b"186A0");

        let d_last =
            decode_source_serial("4E812", SerialScheme::PackmolDecimalThenHex, 321_553).unwrap();
        assert_eq!(d_last.value, 321_554);

        // 2. 反例：Packmol 序列不匹配、混合大小写、超宽、空串必须报错
        assert!(
            decode_source_serial("186A1", SerialScheme::PackmolDecimalThenHex, 99_999).is_err()
        );
        assert!(decode_hybrid36(5, "aB000").is_err());
        assert!(decode_hybrid36(5, "123456").is_err());
        assert!(decode_hybrid36(5, "     ").is_err());

        // 3. 若本地存在真实 PDB 文件，验证全部 321,554 个 serial 单调序列
        let real_pdb = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("90_原始进度快照_只读")
            .join("04_测试数据")
            .join("ydw-PM6-FClFCl.pdb");
        if real_pdb.is_file() {
            let content = std::fs::read_to_string(&real_pdb).unwrap();
            let mut ordinal = 0usize;
            for line in content.lines() {
                if line.starts_with("ATOM  ") || line.starts_with("HETATM") {
                    let serial_tok = &line[6..11];
                    let decoded = decode_source_serial(
                        serial_tok,
                        SerialScheme::PackmolDecimalThenHex,
                        ordinal,
                    )
                    .unwrap_or_else(|e| panic!("failed at ordinal {ordinal}: {e}"));
                    assert_eq!(decoded.value, (ordinal as i64) + 1);
                    ordinal += 1;
                }
            }
            assert_eq!(ordinal, 321_554);
        }
    }
}
