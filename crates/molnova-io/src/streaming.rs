//! Streaming IO — 分批流式解析与 Sink 契约

use crate::error::{ParseError, ParseResult};
use crate::hybrid36::SerialScheme;
use molnova_core::atom::{ElementIndex, PositionAngstrom};
use molnova_core::bond::resolve_connections;
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::storage::source::build_raw_serial_multimap;

/// AltLoc 过滤策略
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AltLocPolicy {
    /// 仅保留主构象（空格或 `'A'`），拒绝其他 altloc 构象或报错
    PrimaryOnly,
    /// 保留所有 altloc 原子
    All,
}

/// 多 MODEL 处理策略
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelPolicy {
    /// 只解析第 1 个 MODEL（遇到后续 MODEL 停止）
    FirstOnly,
    /// 解析指定 0-based MODEL 索引
    Index(usize),
    /// 遇到多个 MODEL 时报错
    ErrorOnMultiple,
}

/// 解析选项
#[derive(Debug, Clone)]
pub struct ParseOptions {
    pub serial_scheme: SerialScheme,
    pub model_policy: ModelPolicy,
    pub altloc_policy: AltLocPolicy,
    pub preserve_velocities: bool,
    pub strict: bool,
    pub batch_size: usize,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            serial_scheme: SerialScheme::AutoValidated,
            model_policy: ModelPolicy::FirstOnly,
            altloc_policy: AltLocPolicy::PrimaryOnly,
            preserve_velocities: true,
            strict: true,
            batch_size: 4096,
        }
    }
}

/// 解析过程中的单个原子记录（供流式批次推送）
#[derive(Debug, Clone)]
pub struct ParsedAtomRecord {
    pub raw_serial: [u8; 5],
    pub name: String,
    pub altloc: char,
    pub res_name: String,
    pub chain_id: String,
    pub res_seq: i32,
    pub icode: char,
    pub position: PositionAngstrom,
    pub velocity_nm_ps: Option<[f64; 3]>,
    pub element: ElementIndex,
    pub raw_element_symbol: String,
}

/// 一批原子数据
#[derive(Debug, Clone, Default)]
pub struct AtomBatch {
    pub atoms: Vec<ParsedAtomRecord>,
}

/// 源文件元数据
#[derive(Debug, Clone, Default)]
pub struct SourceMeta {
    pub path: String,
    pub source_sha256: String,
    pub cell: Option<UnitCell>,
    pub title: String,
    pub conect_lines: Vec<(usize, String)>,
}

/// 解析诊断信息
#[derive(Debug, Clone)]
pub struct ParseDiagnostic {
    pub line: usize,
    pub message: String,
}

/// 解析摘要
#[derive(Debug, Clone, Default)]
pub struct ParseSummary {
    pub atom_count: u64,
    pub resolved_bond_count: u64,
    pub ambiguous_bond_count: u64,
    pub unresolved_bond_count: u64,
    pub source_sha256: String,
    pub warnings: Vec<ParseDiagnostic>,
}

/// 流式原子接收 Sink
pub trait AtomBatchSink {
    fn push_batch(&mut self, batch: AtomBatch) -> ParseResult<()>;
    fn finish(&mut self, source: SourceMeta) -> ParseResult<ParseSummary>;
}

/// 将流式批次组装为 `Molecule` 的标准 Sink
#[derive(Debug, Default)]
pub struct MoleculeSink {
    pub molecule: Molecule,
    pub conect_lines: Vec<(usize, String)>,
    pub warnings: Vec<ParseDiagnostic>,
    atom_count: u64,
}

impl MoleculeSink {
    pub fn new() -> Self {
        Self::default()
    }
}

impl AtomBatchSink for MoleculeSink {
    fn push_batch(&mut self, batch: AtomBatch) -> ParseResult<()> {
        for rec in batch.atoms {
            let chain_idx = self.molecule.chains.intern(&rec.chain_id);
            let res_idx =
                self.molecule
                    .residues
                    .intern(chain_idx, rec.res_seq, rec.icode, &rec.res_name);
            let name_idx = self.molecule.atom_names.intern(&rec.name);
            if rec.element == ElementIndex::UNKNOWN && !rec.raw_element_symbol.trim().is_empty() {
                self.molecule
                    .unknown_elements
                    .record(&rec.raw_element_symbol);
            }
            self.molecule
                .atoms
                .push(rec.position, rec.element, name_idx, res_idx, chain_idx)
                .map_err(|e| ParseError::Malformed {
                    format: "molecule",
                    line: 0,
                    field: "atom_push".to_string(),
                    message: e.to_string(),
                })?;
            self.molecule.source_serials.push(rec.raw_serial);
            self.atom_count += 1;
        }
        Ok(())
    }

    fn finish(&mut self, source: SourceMeta) -> ParseResult<ParseSummary> {
        self.molecule.source = Some(source.path);
        self.molecule.source_sha256 = Some(source.source_sha256.clone());
        self.molecule.cell = source.cell;
        if !source.title.is_empty() {
            self.molecule.name = source.title;
        }
        self.conect_lines = source.conect_lines;
        if !self.conect_lines.is_empty() {
            let multimap = build_raw_serial_multimap(&self.molecule.source_serials);
            let mut raw_pairs = Vec::with_capacity(self.conect_lines.len() * 2);
            for (_line_num, line) in &self.conect_lines {
                let tokens = crate::pdb::parse_conect_fixed5(line);
                if tokens.len() >= 2 {
                    let src = &tokens[0];
                    for dst in &tokens[1..] {
                        raw_pairs.push((src.clone(), dst.clone()));
                    }
                }
            }
            resolve_connections(
                self.conect_lines.len(),
                &raw_pairs,
                &multimap,
                &mut self.molecule.bonds,
            );
        }
        self.molecule
            .validate()
            .map_err(|e| ParseError::Malformed {
                format: "molecule",
                line: 0,
                field: "validate".to_string(),
                message: e.to_string(),
            })?;
        Ok(ParseSummary {
            atom_count: self.atom_count,
            resolved_bond_count: self.molecule.bonds.len() as u64,
            ambiguous_bond_count: self.molecule.bonds.ambiguous.len() as u64,
            unresolved_bond_count: self.molecule.bonds.unresolved_count as u64,
            source_sha256: source.source_sha256,
            warnings: self.warnings.clone(),
        })
    }
}
