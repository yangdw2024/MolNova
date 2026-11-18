//! PDB Parser — 固定列宽流式 PDB 文件解析

use crate::error::{ContextualParseError, ParseError, ParseResult};
use crate::hybrid36::{decode_hybrid36, decode_source_serial, to_raw_serial_5};
use crate::streaming::{
    AltLocPolicy, AtomBatch, AtomBatchSink, ModelPolicy, MoleculeSink, ParseOptions, ParseSummary,
    ParsedAtomRecord, SourceMeta,
};
use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::sha256::Sha256;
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
        format: "pdb",
        path: path.to_string(),
        line,
        column,
        field: field.to_string(),
        raw_record: raw_record.to_string(),
        message,
    }))
}

/// 严格按 5 字符固定列解析 CONECT 记录，返回非空原始 serial 标签序列（第 0 项为源原子）
pub fn parse_conect_fixed5(line: &str) -> Vec<String> {
    let bytes = line.as_bytes();
    let mut fields = Vec::with_capacity(5);
    let mut pos = 6usize;
    while pos < bytes.len() && fields.len() < 5 {
        let end = (pos + 5).min(bytes.len());
        let tok = String::from_utf8_lossy(&bytes[pos..end]).trim().to_string();
        if !tok.is_empty() {
            fields.push(tok);
        }
        pos += 5;
    }
    fields
}

/// 按字节固定列解析单行 ATOM / HETATM 记录
pub fn parse_atom_line(
    line: &str,
    line_num: usize,
    path_hint: &str,
    options: &ParseOptions,
    ordinal: usize,
) -> ParseResult<ParsedAtomRecord> {
    let bytes = line.as_bytes();
    if bytes.len() < 54 {
        return Err(make_err(
            path_hint,
            line_num,
            bytes.len() + 1,
            "record_length",
            line,
            format!(
                "ATOM/HETATM line truncated: {} bytes (need >= 54)",
                bytes.len()
            ),
        ));
    }

    let serial_slice = std::str::from_utf8(&bytes[6..11])
        .map_err(|e| make_err(path_hint, line_num, 7, "serial", line, e.to_string()))?;
    let raw_serial = to_raw_serial_5(serial_slice)
        .map_err(|e| make_err(path_hint, line_num, 7, "serial", line, e.to_string()))?;
    if options.strict {
        let _ = decode_source_serial(serial_slice, options.serial_scheme, ordinal)
            .map_err(|e| make_err(path_hint, line_num, 7, "serial", line, e.to_string()))?;
    }

    let name_slice = std::str::from_utf8(&bytes[12..16])
        .map_err(|e| make_err(path_hint, line_num, 13, "atom_name", line, e.to_string()))?;
    let altloc = bytes[16] as char;
    let res_name = std::str::from_utf8(&bytes[17..20])
        .map_err(|e| make_err(path_hint, line_num, 18, "res_name", line, e.to_string()))?
        .trim()
        .to_string();
    let chain_id = (bytes[21] as char).to_string();
    let res_seq_str = std::str::from_utf8(&bytes[22..26])
        .map_err(|e| make_err(path_hint, line_num, 23, "res_seq", line, e.to_string()))?;
    let res_seq = decode_hybrid36(4, res_seq_str)
        .map_err(|e| make_err(path_hint, line_num, 23, "res_seq", line, e.to_string()))?
        as i32;
    let icode = bytes[26] as char;

    let parse_coord = |start: usize, end: usize, field: &str| -> ParseResult<f64> {
        let s = std::str::from_utf8(&bytes[start..end])
            .map_err(|e| make_err(path_hint, line_num, start + 1, field, line, e.to_string()))?;
        let val: f64 = s.trim().parse().map_err(|_| {
            make_err(
                path_hint,
                line_num,
                start + 1,
                field,
                line,
                format!("invalid {field} coordinate: '{s}'"),
            )
        })?;
        if !val.is_finite() {
            return Err(make_err(
                path_hint,
                line_num,
                start + 1,
                field,
                line,
                format!("non-finite {field} coordinate: '{s}'"),
            ));
        }
        Ok(val)
    };

    let x = parse_coord(30, 38, "x")?;
    let y = parse_coord(38, 46, "y")?;
    let z = parse_coord(46, 54, "z")?;

    let raw_element_symbol = if bytes.len() >= 78 {
        std::str::from_utf8(&bytes[76..78])
            .unwrap_or("")
            .trim()
            .to_string()
    } else {
        String::new()
    };

    let element = if !raw_element_symbol.is_empty() {
        ElementIndex::from_symbol(&raw_element_symbol)
    } else {
        ElementIndex::from_pdb_atom_name(name_slice).unwrap_or(ElementIndex::UNKNOWN)
    };

    Ok(ParsedAtomRecord {
        raw_serial,
        name: name_slice.trim().to_string(),
        altloc,
        res_name,
        chain_id: chain_id.trim().to_string(),
        res_seq,
        icode,
        position: PositionAngstrom([x, y, z]),
        velocity_nm_ps: None,
        element,
        raw_element_symbol,
    })
}

fn parse_cryst1(line: &str, line_num: usize, path_hint: &str) -> ParseResult<Option<UnitCell>> {
    let bytes = line.as_bytes();
    if bytes.len() < 54 {
        return Err(make_err(
            path_hint,
            line_num,
            bytes.len() + 1,
            "cryst1",
            line,
            "CRYST1 line truncated (need >= 54 bytes)".to_string(),
        ));
    }
    let parse_f = |a: usize, b: usize, field: &str| -> ParseResult<f64> {
        let s = std::str::from_utf8(&bytes[a..b])
            .map_err(|e| make_err(path_hint, line_num, a + 1, field, line, e.to_string()))?;
        let v: f64 = s.trim().parse().map_err(|_| {
            make_err(
                path_hint,
                line_num,
                a + 1,
                field,
                line,
                format!("invalid CRYST1 {field}: '{s}'"),
            )
        })?;
        if !v.is_finite() {
            return Err(make_err(
                path_hint,
                line_num,
                a + 1,
                field,
                line,
                format!("non-finite CRYST1 {field}: '{s}'"),
            ));
        }
        Ok(v)
    };
    let a = parse_f(6, 15, "a")?;
    let b = parse_f(15, 24, "b")?;
    let c = parse_f(24, 33, "c")?;
    let alpha = parse_f(33, 40, "alpha")?;
    let beta = parse_f(40, 47, "beta")?;
    let gamma = parse_f(47, 54, "gamma")?;
    Ok(UnitCell::from_pdb_cryst1(a, b, c, alpha, beta, gamma))
}

/// 按块流式解析 PDB 文件（不将整文件字符串读入内存）
pub fn parse_pdb(
    path: &Path,
    options: &ParseOptions,
    sink: &mut impl AtomBatchSink,
) -> ParseResult<ParseSummary> {
    let path_str = path.display().to_string();
    let file = File::open(path)?;
    let meta_len = file.metadata()?.len();
    if meta_len == 0 {
        return Err(ParseError::EmptyFile(path_str));
    }

    let mut reader = BufReader::with_capacity(256 * 1024, file);
    let mut hasher = Sha256::new();
    let mut raw_buf = Vec::with_capacity(256);

    let batch_cap = options.batch_size.max(1);
    let mut batch = AtomBatch {
        atoms: Vec::with_capacity(batch_cap),
    };
    let mut source_meta = SourceMeta {
        path: path_str.clone(),
        ..Default::default()
    };

    let mut line_num = 0usize;
    let mut ordinal = 0usize;
    let mut model_seen = 0usize;
    let mut in_target_model = true;
    let mut saw_endmdl = false;
    let mut stop_atoms = false;

    loop {
        raw_buf.clear();
        let n = reader.read_until(b'\n', &mut raw_buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&raw_buf);
        line_num += 1;

        // 剥离行尾 \r\n
        while matches!(raw_buf.last(), Some(b'\n' | b'\r')) {
            raw_buf.pop();
        }
        if raw_buf.len() < 6 {
            continue;
        }
        let line = std::str::from_utf8(&raw_buf)
            .map_err(|e| make_err(&path_str, line_num, 1, "utf8", "<non-utf8>", e.to_string()))?;
        let record = line[0..6].trim();

        match record {
            "TITLE" if source_meta.title.is_empty() && line.len() > 10 => {
                source_meta.title = line[10..].trim().to_string();
            }
            "CRYST1" => {
                source_meta.cell = parse_cryst1(line, line_num, &path_str)?;
            }
            "MODEL" => {
                let current_model_idx = model_seen;
                model_seen += 1;
                match options.model_policy {
                    ModelPolicy::FirstOnly => {
                        if current_model_idx == 0 {
                            in_target_model = true;
                        } else {
                            in_target_model = false;
                            stop_atoms = true;
                        }
                    }
                    ModelPolicy::Index(target) => {
                        in_target_model = current_model_idx == target;
                        if current_model_idx > target {
                            stop_atoms = true;
                        }
                    }
                    ModelPolicy::ErrorOnMultiple => {
                        if current_model_idx > 0 {
                            return Err(make_err(
                                &path_str,
                                line_num,
                                1,
                                "MODEL",
                                line,
                                "multiple MODEL records rejected by ErrorOnMultiple policy"
                                    .to_string(),
                            ));
                        }
                        in_target_model = true;
                    }
                }
            }
            "ENDMDL" => {
                if in_target_model && model_seen > 0 {
                    in_target_model = false;
                    saw_endmdl = true;
                    if matches!(options.model_policy, ModelPolicy::FirstOnly) {
                        stop_atoms = true;
                    }
                } else if matches!(options.model_policy, ModelPolicy::FirstOnly) {
                    stop_atoms = true;
                }
            }
            "ATOM" | "HETATM" if in_target_model && !stop_atoms => {
                let atom = parse_atom_line(line, line_num, &path_str, options, ordinal)?;
                let keep = match options.altloc_policy {
                    AltLocPolicy::PrimaryOnly => atom.altloc == ' ' || atom.altloc == 'A',
                    AltLocPolicy::All => true,
                };
                if keep {
                    ordinal += 1;
                    batch.atoms.push(atom);
                    if batch.atoms.len() >= batch_cap {
                        sink.push_batch(std::mem::replace(
                            &mut batch,
                            AtomBatch {
                                atoms: Vec::with_capacity(batch_cap),
                            },
                        ))?;
                    }
                }
            }
            "CONECT" => {
                source_meta.conect_lines.push((line_num, line.to_string()));
            }
            _ => {}
        }
    }

    if let ModelPolicy::Index(target) = options.model_policy
        && model_seen > 0
        && target >= model_seen
    {
        return Err(make_err(
            &path_str,
            line_num,
            1,
            "MODEL",
            "",
            format!("requested MODEL index {target}, but file only contains {model_seen} models"),
        ));
    }

    if !batch.atoms.is_empty() {
        sink.push_batch(batch)?;
    }

    if ordinal == 0 && !saw_endmdl {
        return Err(make_err(
            &path_str,
            line_num,
            1,
            "atoms",
            "",
            "PDB file contains zero ATOM/HETATM records".to_string(),
        ));
    }

    source_meta.source_sha256 = hasher.finalize_hex();
    sink.finish(source_meta)
}

/// 解析指定 0-based MODEL 索引的完整 Molecule
pub fn parse_pdb_model(path: &Path, model_index: usize) -> ParseResult<Molecule> {
    let options = ParseOptions {
        model_policy: ModelPolicy::Index(model_index),
        ..Default::default()
    };
    let mut sink = MoleculeSink::new();
    let _summary = parse_pdb(path, &options, &mut sink)?;
    Ok(sink.molecule)
}

/// 兼容旧字符串接口的便捷函数（仅供轻量单元测试）
pub fn parse(content: &str) -> ParseResult<AtomBuffer> {
    if content.trim().is_empty() {
        return Err(ParseError::EmptyFile("<memory>".to_string()));
    }
    let options = ParseOptions {
        strict: false,
        ..Default::default()
    };
    let mut buffer = AtomBuffer::new(256);
    for (line_idx, line) in content.lines().enumerate() {
        if line.len() < 6 {
            continue;
        }
        let record = line[0..6].trim();
        match record {
            "ATOM" | "HETATM" => {
                let atom = parse_atom_line(line, line_idx + 1, "<memory>", &options, buffer.len())?;
                buffer
                    .push(atom.position, atom.element, 0, 0, 0)
                    .map_err(|e| ParseError::Malformed {
                        format: "pdb",
                        line: line_idx + 1,
                        field: "push".to_string(),
                        message: e.to_string(),
                    })?;
            }
            "ENDMDL" => break,
            _ => {}
        }
    }
    Ok(buffer)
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
        assert_eq!(buffer.elements[0].element().symbol, "H");
        assert_eq!(buffer.elements[1].element().symbol, "O");
    }

    #[test]
    fn verify_f1_04_pdb_fixed_columns_and_real_data() {
        let tmp_dir = std::env::temp_dir().join("molnova_f1_04_tests");
        let _ = std::fs::create_dir_all(&tmp_dir);

        // 1. 正例：altloc + iCode + CRYST1 + 多 MODEL
        let multi_pdb = tmp_dir.join("multi.pdb");
        std::fs::write(
            &multi_pdb,
            "CRYST1   10.000   10.000   10.000  90.00  90.00  90.00 P 1           1\n\
             MODEL        1\n\
             ATOM      1  CA AALA A   1A     11.000  12.000  13.000  0.50 10.00           C\n\
             ATOM      2  CA BALA A   1A     11.500  12.000  13.000  0.50 10.00           C\n\
             ENDMDL\n\
             MODEL        2\n\
             ATOM      1  CA  ALA A   1      21.000  22.000  23.000  1.00 10.00           C\n\
             ENDMDL\n",
        )
        .unwrap();

        let mol0 = parse_pdb_model(&multi_pdb, 0).unwrap();
        assert_eq!(mol0.atom_count(), 1); // AltLoc B filtered by PrimaryOnly
        assert!(mol0.cell.is_some());
        assert_eq!(mol0.residues.get(0).unwrap().icode, 'A');

        let mol1 = parse_pdb_model(&multi_pdb, 1).unwrap();
        assert_eq!(mol1.atom_count(), 1);
        assert!((mol1.atoms.positions[0] - 21.0).abs() < 1e-9);

        // 2. 反例：请求不存在的 MODEL、ErrorOnMultiple、截断行、NaN 坐标、空文件
        assert!(parse_pdb_model(&multi_pdb, 5).is_err());

        let mut sink = MoleculeSink::new();
        let err_multi = parse_pdb(
            &multi_pdb,
            &ParseOptions {
                model_policy: ModelPolicy::ErrorOnMultiple,
                ..Default::default()
            },
            &mut sink,
        );
        assert!(err_multi.is_err());

        let trunc_pdb = tmp_dir.join("trunc.pdb");
        std::fs::write(&trunc_pdb, "ATOM      1  N   ALA A   1      10.0\n").unwrap();
        assert!(parse_pdb_model(&trunc_pdb, 0).is_err());

        let nan_pdb = tmp_dir.join("nan.pdb");
        std::fs::write(
            &nan_pdb,
            "ATOM      1  N   ALA A   1         NaN  10.000  10.000  1.00  0.00           N\n",
        )
        .unwrap();
        assert!(parse_pdb_model(&nan_pdb, 0).is_err());

        let empty_pdb = tmp_dir.join("empty.pdb");
        std::fs::write(&empty_pdb, "").unwrap();
        assert!(parse_pdb_model(&empty_pdb, 0).is_err());

        let _ = std::fs::remove_dir_all(&tmp_dir);

        // 3. 真实 321,554 原子 PDB 全量流式解析与 golden xyz_milli_A_sha256 比对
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
            let mut real_sink = MoleculeSink::new();
            let summary = parse_pdb(&real_pdb, &ParseOptions::default(), &mut real_sink).unwrap();
            assert_eq!(summary.atom_count, 321_554);
            assert_eq!(real_sink.molecule.atom_count(), 321_554);
            assert_eq!(
                summary.source_sha256,
                "05aff1bb042d4d4a918c0796e9e172dc6237da383424fcf3fe46bb7d0e5ae936"
            );
            assert_eq!(
                real_sink.molecule.xyz_milli_a_sha256(),
                "b653ed63e7d62da4c3aea7970d1e568075293db4c743866fef92b6be41837034"
            );
        }
    }

    #[test]
    fn verify_f1_05_conect_disambiguation_and_real_pdb() {
        use molnova_core::bond::BondOrigin;

        let tmp_dir = std::env::temp_dir().join("molnova_f1_05_tests");
        let _ = std::fs::create_dir_all(&tmp_dir);

        // 1. 正例与反例：唯一 serial -> SourceUnambiguous；重复 serial -> ambiguous；自环/双向去重；未知 serial -> unresolved
        let test_pdb = tmp_dir.join("conect_test.pdb");
        std::fs::write(
            &test_pdb,
            "ATOM      1  C1  RES A   1       0.000   0.000   0.000  1.00  0.00           C\n\
             ATOM      2  C2  RES A   1       1.500   0.000   0.000  1.00  0.00           C\n\
             ATOM      3  C3  RES A   1       3.000   0.000   0.000  1.00  0.00           C\n\
             ATOM      3  C4  RES A   1       4.500   0.000   0.000  1.00  0.00           C\n\
             CONECT    1    2    1\n\
             CONECT    2    1    3  999\n\
             END\n",
        )
        .unwrap();

        let mut sink = MoleculeSink::new();
        let opts = ParseOptions {
            strict: false,
            ..Default::default()
        };
        let summary = parse_pdb(&test_pdb, &opts, &mut sink).unwrap();
        // 1-2 唯一消歧 (去重双向与自环)
        assert_eq!(summary.resolved_bond_count, 1);
        assert_eq!(sink.molecule.bonds.origin[0], BondOrigin::SourceUnambiguous);
        // 2-3 因 serial "3" 重复而进入 ambiguous
        assert_eq!(summary.ambiguous_bond_count, 1);
        assert_eq!(sink.molecule.bonds.ambiguous[0].candidates_b.len(), 2);
        // 2-999 不存在 serial 记为 unresolved
        assert_eq!(summary.unresolved_bond_count, 1);

        let _ = std::fs::remove_dir_all(&tmp_dir);

        // 2. 真实 321,554 原子 PDB CONECT 核对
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
            let mut real_sink = MoleculeSink::new();
            let summary = parse_pdb(&real_pdb, &ParseOptions::default(), &mut real_sink).unwrap();
            let stats = &real_sink.molecule.bonds.conect_stats;
            assert_eq!(stats.conect_records, 323_024);
            assert_eq!(stats.directed_raw_pairs, 551_000);
            assert_eq!(stats.unique_raw_pairs, 273_522);
            assert_eq!(stats.duplicate_source_labels, 31_300);
            assert_eq!(stats.unique_raw_pairs_with_ambiguous_labels, 62_443);
            assert_eq!(summary.ambiguous_bond_count, 62_443);
            assert_eq!(summary.resolved_bond_count, 273_522 - 62_443);
            assert_eq!(
                stats.bond_raw_labels_ascii_padded_sha256,
                "a595739cbcfb2aac4ab2b36bd8b6548cfc8a31a77eecaca90068dd7b67956ad4"
            );
        }
    }
}
