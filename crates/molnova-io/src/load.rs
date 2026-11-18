//! Load — 文件加载入口

use molnova_core::molecule::Molecule;
use std::path::Path;

use crate::error::ParseResult;

/// 根据扩展名自动选择解析器
pub fn load_file(path: &Path) -> ParseResult<Molecule> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "pdb" => load_pdb(path),
        "gro" => load_gro(path),
        _ => Err(crate::error::ParseError::Unsupported(format!(".{ext}"))),
    }
}

/// 加载 PDB 文件
pub fn load_pdb(path: &Path) -> ParseResult<Molecule> {
    let mut sink = crate::streaming::MoleculeSink::new();
    let _summary =
        crate::pdb::parse_pdb(path, &crate::streaming::ParseOptions::default(), &mut sink)?;
    Ok(sink.molecule)
}

/// 加载 GRO 文件
pub fn load_gro(path: &Path) -> ParseResult<Molecule> {
    let mut sink = crate::streaming::MoleculeSink::new();
    let _summary =
        crate::gro::parse_gro(path, &crate::streaming::ParseOptions::default(), &mut sink)?;
    Ok(sink.molecule)
}
