//! Load — 统一文件加载与格式路由入口

use crate::error::{ParseError, ParseResult};
use crate::gro::parse_gro;
use crate::pdb::parse_pdb;
use crate::streaming::{
    AtomBatch, AtomBatchSink, MoleculeSink, ParseOptions, ParseSummary, SourceMeta,
};
use molnova_core::molecule::Molecule;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectedFormat {
    Pdb,
    Gro,
}

/// 根据扩展名与文件头魔术特征明确选择解析器
pub fn detect_format(path: &Path) -> ParseResult<DetectedFormat> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "pdb" | "ent" => return Ok(DetectedFormat::Pdb),
        "gro" => return Ok(DetectedFormat::Gro),
        "" => {}
        other => return Err(ParseError::Unsupported(format!(".{other}"))),
    }

    // 无扩展名时尝试通过前几行内容判定
    let file = File::open(path)?;
    if file.metadata()?.len() == 0 {
        return Err(ParseError::EmptyFile(path.display().to_string()));
    }
    let mut reader = BufReader::new(file);
    let mut line1 = String::new();
    let mut line2 = String::new();
    let _ = reader.read_line(&mut line1)?;
    let _ = reader.read_line(&mut line2)?;

    if line1.starts_with("HEADER")
        || line1.starts_with("TITLE ")
        || line1.starts_with("ATOM  ")
        || line1.starts_with("HETATM")
        || line1.starts_with("CRYST1")
        || line1.starts_with("MODEL ")
        || line2.starts_with("ATOM  ")
        || line2.starts_with("HETATM")
    {
        return Ok(DetectedFormat::Pdb);
    }

    if !line2.trim().is_empty() && line2.trim().parse::<usize>().is_ok() {
        let mut line3 = String::new();
        let _ = reader.read_line(&mut line3)?;
        if line3.len() >= 44 {
            return Ok(DetectedFormat::Gro);
        }
    }

    Err(ParseError::Unsupported(path.display().to_string()))
}

struct CancellableSink<'a> {
    inner: MoleculeSink,
    cancel: &'a AtomicBool,
    on_progress: &'a mut dyn FnMut(u64),
    total: u64,
}

impl AtomBatchSink for CancellableSink<'_> {
    fn push_batch(&mut self, batch: AtomBatch) -> ParseResult<()> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(ParseError::Malformed {
                format: "load",
                line: 0,
                field: "cancelled".to_string(),
                message: "load job cancelled".to_string(),
            });
        }
        let n = batch.atoms.len() as u64;
        self.inner.push_batch(batch)?;
        self.total += n;
        (self.on_progress)(self.total);
        Ok(())
    }

    fn finish(&mut self, source: SourceMeta) -> ParseResult<ParseSummary> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(ParseError::Malformed {
                format: "load",
                line: 0,
                field: "cancelled".to_string(),
                message: "load job cancelled".to_string(),
            });
        }
        self.inner.finish(source)
    }
}

/// 支持取消和进度回调的流式文件加载
pub fn load_file_cancellable(
    path: &Path,
    options: &ParseOptions,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(u64),
) -> ParseResult<Molecule> {
    let format = detect_format(path)?;
    let mut sink = CancellableSink {
        inner: MoleculeSink::new(),
        cancel,
        on_progress,
        total: 0,
    };
    match format {
        DetectedFormat::Pdb => {
            parse_pdb(path, options, &mut sink)?;
        }
        DetectedFormat::Gro => {
            parse_gro(path, options, &mut sink)?;
        }
    }
    sink.inner
        .molecule
        .validate()
        .map_err(|e| ParseError::Malformed {
            format: "molecule",
            line: 0,
            field: "validate".to_string(),
            message: e.to_string(),
        })?;
    Ok(sink.inner.molecule)
}

/// 使用指定选项加载分子文件
pub fn load_file_with_options(path: &Path, options: &ParseOptions) -> ParseResult<Molecule> {
    let cancel = AtomicBool::new(false);
    let mut noop = |_n: u64| {};
    load_file_cancellable(path, options, &cancel, &mut noop)
}

/// 默认选项加载分子文件
pub fn load_file(path: &Path) -> ParseResult<Molecule> {
    load_file_with_options(path, &ParseOptions::default())
}

/// 加载 PDB 文件
pub fn load_pdb(path: &Path) -> ParseResult<Molecule> {
    let mut sink = MoleculeSink::new();
    parse_pdb(path, &ParseOptions::default(), &mut sink)?;
    Ok(sink.molecule)
}

/// 加载 GRO 文件
pub fn load_gro(path: &Path) -> ParseResult<Molecule> {
    let mut sink = MoleculeSink::new();
    parse_gro(path, &ParseOptions::default(), &mut sink)?;
    Ok(sink.molecule)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_real_formats() {
        let bp_data = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("90_原始进度快照_只读")
            .join("04_测试数据");

        let real_pdb = bp_data.join("ydw-PM6-FClFCl.pdb");
        if real_pdb.is_file() {
            let mol = load_file(&real_pdb).expect("load real PDB");
            assert_eq!(mol.atom_count(), 321_554);
        }

        let real_gro = bp_data.join("FClFCl_md2.gro");
        if real_gro.is_file() {
            let mol = load_file(&real_gro).expect("load real GRO");
            assert_eq!(mol.atom_count(), 69_110);
        }

        // 不支持扩展名与不存在文件必须返回 Err
        assert!(load_file(Path::new("bad_file.xyz_unsupported")).is_err());
        assert!(load_file(Path::new("nonexistent_12345.pdb")).is_err());
    }
}
