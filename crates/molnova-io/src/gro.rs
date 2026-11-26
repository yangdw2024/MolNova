//! GRO Parser — GROMACS GRO 固定列宽与可变精度流式解析
//!
//! 规范：
//! - 第 1 行：标题
//! - 第 2 行：原子数 N
//! - 第 3..2+N 行：
//!   - 0..5: 残基号 (5位整数，>99999 会回绕)
//!   - 5..10: 残基名
//!   - 10..15: 原子名
//!   - 15..20: 原子号 (5位整数，>99999 会回绕)
//!   - 20..: X, Y, Z (nm) 及可选 Vx, Vy, Vz (nm/ps)，由小数点间距推算精确列宽
//! - 原子行之后：box 向量（3 或 9 个浮点数，nm）

use crate::error::{ContextualParseError, ParseError, ParseResult};
use crate::streaming::{
    AtomBatch, AtomBatchSink, ParseOptions, ParseSummary, ParsedAtomRecord, SourceMeta,
};
use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};
use molnova_core::molecule::UnitCell;
use molnova_core::sha256::Sha256;
use molnova_core::units::nm_to_angstrom;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

fn make_err(
    path: &str,
    line: usize,
    column: usize,
    field: &str,
    raw_record: &str,
    message: String,
) -> ParseError {
    ParseError::from(Box::new(ContextualParseError {
        format: "gro",
        path: path.to_string(),
        line,
        column,
        field: field.to_string(),
        raw_record: raw_record.to_string(),
        message,
    }))
}

/// 解析 GRO 标题行中显式标注的模拟时间 `t=<ps>` 与步号 `step=<n>`（绝不猜测未提供的字段）
pub fn parse_gro_title_metadata(title: &str) -> (Option<f64>, Option<i32>) {
    let mut time_ps = None;
    let mut step = None;

    let tokens: Vec<&str> = title
        .split([' ', '\t', ',', '\r', '\n'])
        .filter(|s| !s.is_empty())
        .collect();
    let mut i = 0usize;
    while i < tokens.len() {
        let tok = tokens[i];
        if let Some(rest) = tok.strip_prefix("t=") {
            if !rest.is_empty() {
                if let Ok(v) = rest.parse::<f64>()
                    && v.is_finite()
                {
                    time_ps = Some(v);
                }
            } else if i + 1 < tokens.len()
                && let Ok(v) = tokens[i + 1].parse::<f64>()
                && v.is_finite()
            {
                time_ps = Some(v);
                i += 1;
            }
        } else if tok == "t" && i + 2 < tokens.len() && tokens[i + 1] == "=" {
            if let Ok(v) = tokens[i + 2].parse::<f64>()
                && v.is_finite()
            {
                time_ps = Some(v);
                i += 2;
            }
        } else if let Some(rest) = tok.strip_prefix("step=") {
            if !rest.is_empty() {
                if let Ok(v) = rest.parse::<i32>() {
                    step = Some(v);
                }
            } else if i + 1 < tokens.len()
                && let Ok(v) = tokens[i + 1].parse::<i32>()
            {
                step = Some(v);
                i += 1;
            }
        } else if tok == "step"
            && i + 2 < tokens.len()
            && tokens[i + 1] == "="
            && let Ok(v) = tokens[i + 2].parse::<i32>()
        {
            step = Some(v);
            i += 2;
        }
        i += 1;
    }

    (time_ps, step)
}

/// 解析单个 GRO 原子行（前 20 列固定 5/5/5/5，坐标按小数点间距推算列宽）
pub fn parse_gro_atom(
    line: &str,
    line_num: usize,
    path_hint: &str,
    preserve_velocities: bool,
) -> ParseResult<ParsedAtomRecord> {
    let bytes = line.as_bytes();
    if bytes.len() < 26 {
        return Err(make_err(
            path_hint,
            line_num,
            bytes.len() + 1,
            "line_length",
            line,
            format!("GRO atom line too short: {} bytes", bytes.len()),
        ));
    }

    let res_seq_str = std::str::from_utf8(&bytes[0..5])
        .map_err(|e| make_err(path_hint, line_num, 1, "res_seq", line, e.to_string()))?;
    let res_seq: i32 = res_seq_str.trim().parse().map_err(|_| {
        make_err(
            path_hint,
            line_num,
            1,
            "res_seq",
            line,
            format!("invalid GRO residue number: '{res_seq_str}'"),
        )
    })?;

    let res_name = std::str::from_utf8(&bytes[5..10])
        .map_err(|e| make_err(path_hint, line_num, 6, "res_name", line, e.to_string()))?
        .trim()
        .to_string();

    let atom_name_raw = std::str::from_utf8(&bytes[10..15])
        .map_err(|e| make_err(path_hint, line_num, 11, "atom_name", line, e.to_string()))?;
    let atom_name = atom_name_raw.trim().to_string();

    let serial_slice = std::str::from_utf8(&bytes[15..20])
        .map_err(|e| make_err(path_hint, line_num, 16, "atom_serial", line, e.to_string()))?;
    let mut raw_serial = [b' '; 5];
    raw_serial.copy_from_slice(serial_slice.as_bytes());

    let rest = std::str::from_utf8(&bytes[20..])
        .map_err(|e| make_err(path_hint, line_num, 21, "coords", line, e.to_string()))?;

    // 通过第 1 与第 2 个小数点间距推算坐标列宽（适配 8.3、9.4、无空格负号等任意精度）
    let mut dots = rest.match_indices('.').map(|(idx, _)| idx);
    let dot1 = dots.next().ok_or_else(|| {
        make_err(
            path_hint,
            line_num,
            21,
            "coords",
            line,
            "missing decimal point in GRO coordinates".to_string(),
        )
    })?;
    let dot2 = dots.next().ok_or_else(|| {
        make_err(
            path_hint,
            line_num,
            21,
            "coords",
            line,
            "missing second decimal point in GRO coordinates".to_string(),
        )
    })?;
    let coord_width = dot2 - dot1;
    if coord_width < 4 || rest.len() < coord_width * 3 {
        return Err(make_err(
            path_hint,
            line_num,
            21,
            "coords",
            line,
            format!(
                "GRO coordinate section too short: len={}, inferred width={coord_width}",
                rest.len()
            ),
        ));
    }

    let parse_f = |slice: &str, col: usize, field: &str| -> ParseResult<f64> {
        let v: f64 = slice.trim().parse().map_err(|_| {
            make_err(
                path_hint,
                line_num,
                col,
                field,
                line,
                format!("invalid GRO {field}: '{slice}'"),
            )
        })?;
        if !v.is_finite() {
            return Err(make_err(
                path_hint,
                line_num,
                col,
                field,
                line,
                format!("non-finite GRO {field}: '{slice}'"),
            ));
        }
        Ok(v)
    };

    let x_nm = parse_f(&rest[0..coord_width], 21, "x")?;
    let y_nm = parse_f(&rest[coord_width..coord_width * 2], 21 + coord_width, "y")?;
    let z_nm = parse_f(
        &rest[coord_width * 2..coord_width * 3],
        21 + coord_width * 2,
        "z",
    )?;

    let velocity_nm_ps = if preserve_velocities && rest.len() > coord_width * 3 {
        let vel_rest = &rest[coord_width * 3..];
        let mut vdots = vel_rest.match_indices('.').map(|(idx, _)| idx);
        if let (Some(vd1), Some(vd2)) = (vdots.next(), vdots.next()) {
            let vw = vd2 - vd1;
            if vw >= 4 && vel_rest.len() >= vw * 3 {
                let vx = parse_f(&vel_rest[0..vw], 21 + coord_width * 3, "vx")?;
                let vy = parse_f(&vel_rest[vw..vw * 2], 21 + coord_width * 3 + vw, "vy")?;
                let vz = parse_f(
                    &vel_rest[vw * 2..vw * 3],
                    21 + coord_width * 3 + vw * 2,
                    "vz",
                )?;
                Some([vx, vy, vz])
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let element = ElementIndex::from_pdb_atom_name(atom_name_raw)
        .or_else(|| {
            let first = atom_name.chars().next()?.to_string();
            ElementIndex::from_symbol_checked(&first)
        })
        .unwrap_or(ElementIndex::UNKNOWN);

    Ok(ParsedAtomRecord {
        raw_serial,
        name: atom_name.clone(),
        altloc: ' ',
        res_name,
        chain_id: String::new(),
        res_seq,
        icode: ' ',
        position: PositionAngstrom([
            nm_to_angstrom(x_nm),
            nm_to_angstrom(y_nm),
            nm_to_angstrom(z_nm),
        ]),
        velocity_nm_ps,
        element,
        raw_element_symbol: atom_name,
    })
}

/// 解析 GRO 末尾 box 向量行（严格支持 3 或 9 个 nm 分量）
pub fn parse_box(line: &str, line_num: usize, path_hint: &str) -> ParseResult<UnitCell> {
    let mut vals = Vec::with_capacity(9);
    for tok in line.split_whitespace() {
        let v: f64 = tok.parse().map_err(|_| {
            make_err(
                path_hint,
                line_num,
                1,
                "box",
                line,
                format!("invalid GRO box value: '{tok}'"),
            )
        })?;
        if !v.is_finite() {
            return Err(make_err(
                path_hint,
                line_num,
                1,
                "box",
                line,
                format!("non-finite GRO box value: '{tok}'"),
            ));
        }
        vals.push(v);
    }

    if vals.len() != 3 && vals.len() != 9 {
        return Err(make_err(
            path_hint,
            line_num,
            1,
            "box",
            line,
            format!("GRO box must have 3 or 9 components, got {}", vals.len()),
        ));
    }

    UnitCell::from_gro_box_nm(&vals).ok_or_else(|| {
        make_err(
            path_hint,
            line_num,
            1,
            "box",
            line,
            "degenerate GRO box vectors".to_string(),
        )
    })
}

/// 流式解析单帧 GRO 文件
pub fn parse_gro(
    path: &Path,
    options: &ParseOptions,
    sink: &mut impl AtomBatchSink,
) -> ParseResult<ParseSummary> {
    let path_str = path.display().to_string();
    let file = File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Err(ParseError::EmptyFile(path_str));
    }

    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut hasher = Sha256::new();
    let mut buf = Vec::with_capacity(256);

    let read_line = |reader: &mut BufReader<File>,
                     hasher: &mut Sha256,
                     buf: &mut Vec<u8>|
     -> ParseResult<Option<String>> {
        buf.clear();
        let n = reader.read_until(b'\n', buf)?;
        if n == 0 {
            return Ok(None);
        }
        hasher.update(buf);
        while matches!(buf.last(), Some(b'\n' | b'\r')) {
            buf.pop();
        }
        let s = String::from_utf8(buf.clone()).map_err(|e| ParseError::Malformed {
            format: "gro",
            line: 0,
            field: "utf8".to_string(),
            message: e.to_string(),
        })?;
        Ok(Some(s))
    };

    let title = read_line(&mut reader, &mut hasher, &mut buf)?
        .ok_or_else(|| ParseError::EmptyFile(path_str.clone()))?;

    let count_line = read_line(&mut reader, &mut hasher, &mut buf)?.ok_or_else(|| {
        make_err(
            &path_str,
            2,
            1,
            "atom_count",
            "",
            "missing GRO atom count line".to_string(),
        )
    })?;
    let declared_atoms: usize = count_line.trim().parse().map_err(|_| {
        make_err(
            &path_str,
            2,
            1,
            "atom_count",
            &count_line,
            format!("invalid GRO atom count: '{count_line}'"),
        )
    })?;
    if declared_atoms == 0 {
        return Err(make_err(
            &path_str,
            2,
            1,
            "atom_count",
            &count_line,
            "GRO declared 0 atoms".to_string(),
        ));
    }

    let batch_cap = options.batch_size.max(1);
    let mut batch = AtomBatch {
        atoms: Vec::with_capacity(batch_cap),
    };

    for i in 0..declared_atoms {
        let line_num = 3 + i;
        let line = read_line(&mut reader, &mut hasher, &mut buf)?.ok_or_else(|| {
            make_err(
                &path_str,
                line_num,
                1,
                "truncated",
                "",
                format!("expected {declared_atoms} atoms, truncated at {i}"),
            )
        })?;
        let rec = parse_gro_atom(&line, line_num, &path_str, options.preserve_velocities)?;
        batch.atoms.push(rec);
        if batch.atoms.len() >= batch_cap {
            sink.push_batch(std::mem::replace(
                &mut batch,
                AtomBatch {
                    atoms: Vec::with_capacity(batch_cap),
                },
            ))?;
        }
    }

    if !batch.atoms.is_empty() {
        sink.push_batch(batch)?;
    }

    let box_line_num = 3 + declared_atoms;
    let box_line = read_line(&mut reader, &mut hasher, &mut buf)?.ok_or_else(|| {
        make_err(
            &path_str,
            box_line_num,
            1,
            "box",
            "",
            "missing GRO box vector line".to_string(),
        )
    })?;
    let cell = parse_box(&box_line, box_line_num, &path_str)?;

    // 单帧校验：不得静默忽略多余非空原子/帧数据，先继续hash完剩余空白字节再拒绝非空多余行
    let mut extra_line_num = box_line_num + 1;
    while let Some(extra) = read_line(&mut reader, &mut hasher, &mut buf)? {
        if !extra.trim().is_empty() {
            return Err(make_err(
                &path_str,
                extra_line_num,
                1,
                "extra_data",
                &extra,
                format!(
                    "unexpected non-empty line after declared {declared_atoms} atoms and box line"
                ),
            ));
        }
        extra_line_num += 1;
    }

    let source_meta = SourceMeta {
        path: path_str,
        source_sha256: hasher.finalize_hex(),
        cell: Some(cell),
        title: title.trim().to_string(),
        conect_lines: Vec::new(),
    };
    sink.finish(source_meta)
}

/// 兼容旧字符串接口的便捷函数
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
    let atom_count: usize = lines[1].trim().parse().map_err(|_| ParseError::Malformed {
        format: "gro",
        line: 2,
        field: "count".to_string(),
        message: format!("invalid atom count: '{}'", lines[1]),
    })?;
    let mut buffer = AtomBuffer::new(atom_count);
    for i in 0..atom_count {
        let line_idx = 2 + i;
        if line_idx >= lines.len() {
            return Err(ParseError::Malformed {
                format: "gro",
                line: line_idx + 1,
                field: "truncated".to_string(),
                message: format!("expected {atom_count} atoms, file truncated"),
            });
        }
        let rec = parse_gro_atom(lines[line_idx], line_idx + 1, "<memory>", true)?;
        buffer
            .push(rec.position, rec.element, 0, 0, 0)
            .map_err(|e| ParseError::Malformed {
                format: "gro",
                line: line_idx + 1,
                field: "push".to_string(),
                message: e.to_string(),
            })?;
    }
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::streaming::MoleculeSink;

    #[test]
    fn test_parse_minimal_gro() {
        let gro = concat!(
            "Test molecule\n",
            "2\n",
            "    1HOH     H1    1   0.00000   0.00000   0.00000\n",
            "    1HOH     O2    2   1.00000   0.00000   0.00000\n",
            "    1.00000   1.00000   1.00000\n",
        );
        let buffer = parse(gro).unwrap();
        assert_eq!(buffer.len(), 2);
    }

    #[test]
    fn test_nm_to_angstrom() {
        let gro = concat!(
            "Test\n",
            "1\n",
            "    1SOL     OW    1   0.10000   0.20000   0.30000\n",
            "    1.00000   1.00000   1.00000\n",
        );
        let buffer = parse(gro).unwrap();
        assert!((buffer.positions[0] - 1.0).abs() < 1e-6);
        assert!((buffer.positions[1] - 2.0).abs() < 1e-6);
        assert!((buffer.positions[2] - 3.0).abs() < 1e-6);
    }

    #[test]
    fn verify_f1_06_gro_fixed_columns_box_and_real_data() {
        // 1. 正例：相邻无空格 + 负坐标 + 可变精度 + 9 分量三斜盒
        let tmp_dir = std::env::temp_dir().join("molnova_f1_06_tests");
        let _ = std::fs::create_dir_all(&tmp_dir);
        let triclinic_gro = tmp_dir.join("triclinic.gro");
        std::fs::write(
            &triclinic_gro,
            concat!(
                "Triclinic test\n",
                "2\n",
                "99999SOL  OW   00000 -1.2345 -2.3456 -3.4567  0.1000  0.2000  0.3000\n",
                "    1SOL  HW1      1 10.0000-11.0000 12.0000  0.0000  0.0000  0.0000\n",
                "  2.0 2.0 2.0 0.0 0.0 0.5 0.0 0.0 0.0\n",
            ),
        )
        .unwrap();

        let mut sink = MoleculeSink::new();
        let summary = parse_gro(&triclinic_gro, &ParseOptions::default(), &mut sink).unwrap();
        assert_eq!(summary.atom_count, 2);
        assert!((sink.molecule.atoms.positions[0] - (-12.345)).abs() < 1e-9);
        assert!((sink.molecule.atoms.positions[3] - 100.0).abs() < 1e-9);
        assert!((sink.molecule.atoms.positions[4] - (-110.0)).abs() < 1e-9);
        assert!(sink.molecule.cell.is_some());

        // 2. 反例：声明原子数不一致（多读/少读）、非法 box 分量数
        let bad_count = tmp_dir.join("bad_count.gro");
        std::fs::write(
            &bad_count,
            "Bad\n3\n    1SOL     OW    1   0.100   0.200   0.300\n   1.0 1.0 1.0\n",
        )
        .unwrap();
        assert!(
            parse_gro(
                &bad_count,
                &ParseOptions::default(),
                &mut MoleculeSink::new()
            )
            .is_err()
        );

        let bad_box = tmp_dir.join("bad_box.gro");
        std::fs::write(
            &bad_box,
            "Bad box\n1\n    1SOL     OW    1   0.100   0.200   0.300\n   1.0 1.0\n",
        )
        .unwrap();
        assert!(parse_gro(&bad_box, &ParseOptions::default(), &mut MoleculeSink::new()).is_err());

        let _ = std::fs::remove_dir_all(&tmp_dir);

        // 3. 真实 69,110 原子 GRO 核对 golden（首原子 [38.0, 38.51, 31.59] Å + SHA-256）
        let real_gro = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("90_原始进度快照_只读")
            .join("04_测试数据")
            .join("FClFCl_md2.gro");
        if real_gro.is_file() {
            let mut real_sink = MoleculeSink::new();
            let summary = parse_gro(&real_gro, &ParseOptions::default(), &mut real_sink).unwrap();
            assert_eq!(summary.atom_count, 69_110);
            assert!((real_sink.molecule.atoms.positions[0] - 38.0).abs() < 1e-9);
            assert!((real_sink.molecule.atoms.positions[1] - 38.51).abs() < 1e-9);
            assert!((real_sink.molecule.atoms.positions[2] - 31.59).abs() < 1e-9);
            assert_eq!(
                summary.source_sha256,
                "9197da8bc3290c7f33f2d29ea886d9c56367c000eeae4a584ddb91fbf0c0742c"
            );
            assert_eq!(
                real_sink.molecule.xyz_milli_a_sha256(),
                "bbaba9e025c7ae434cb25beeba62f502209b9114b6be3d37aba577e882b045ce"
            );
        }
    }
}
