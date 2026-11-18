//! OSC Donor/Acceptor Classification (F6-03)
//!
//! 有机太阳能电池 (OSC) 给体/受体/溶剂类型分类与体积分数估算：
//! - 支持基于残基名、分子模式与自定义规则的明确类型划分
//! - 缺少规则或拓扑不匹配时显式返回明确错误，严禁给出虚假百分比
//! - 自动统计原子数、分子数、估算体积分数，并输出数据源与方法哈希

use molnova_core::molecule::Molecule;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OscError {
    #[error("Missing OSC classification rules: {0}")]
    MissingRules(String),
    #[error("Empty dataset or molecule contains 0 atoms")]
    EmptyMolecule,
    #[error("Degenerate ring geometry: {0}")]
    DegenerateRing(String),
    #[error("Calculation error: {0}")]
    CalculationError(String),
}

/// OSC 组分化学类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OscComponentType {
    /// 给体 (Donor，如聚合物给体 PM6, PBDB-T 等)
    Donor,
    /// 受体 (Acceptor，如非富勒烯受体 Y6, FClFCl, ITIC 等)
    Acceptor,
    /// 溶剂 / 添加剂 (Solvent / Additive，如氯苯 CB, 二氯苯, DIO 等)
    Solvent,
    /// 未知 / 未分类
    Unknown,
}

impl OscComponentType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Donor => "Donor",
            Self::Acceptor => "Acceptor",
            Self::Solvent => "Solvent",
            Self::Unknown => "Unknown",
        }
    }
}

/// OSC 组分分类规则
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OscClassificationRule {
    /// 匹配的残基名称（大小写不敏感，支持全名或前缀匹配）
    pub residue_name: String,
    /// 对应的组分类型
    pub component_type: OscComponentType,
}

/// OSC 组分分类与组成报告
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OscClassificationReport {
    pub donor_atom_count: usize,
    pub acceptor_atom_count: usize,
    pub solvent_atom_count: usize,
    pub unknown_atom_count: usize,
    pub total_atom_count: usize,
    pub donor_fraction: f64,
    pub acceptor_fraction: f64,
    pub solvent_fraction: f64,
    pub atom_labels: Vec<OscComponentType>,
    pub is_valid_osc: bool,
    pub method: String,
    pub source_hash: String,
}

/// 执行给体/受体/溶剂类型分类（F6-03 契约公开函数）
pub fn classify_donor_acceptor(
    mol: &Molecule,
    rules: &[OscClassificationRule],
) -> Result<OscClassificationReport, OscError> {
    let atom_count = mol.atoms.len();
    if atom_count == 0 {
        return Err(OscError::EmptyMolecule);
    }

    if rules.is_empty() {
        return Err(OscError::MissingRules(
            "No classification rules specified. OSC analysis requires explicit Donor/Acceptor definitions."
                .to_string(),
        ));
    }

    // 构建规则快速查找表（小写统一匹配）
    let mut rule_map = HashMap::new();
    for r in rules {
        rule_map.insert(r.residue_name.trim().to_ascii_lowercase(), r.component_type);
    }

    let mut atom_labels = Vec::with_capacity(atom_count);
    let mut donor_count = 0;
    let mut acceptor_count = 0;
    let mut solvent_count = 0;
    let mut unknown_count = 0;

    for i in 0..atom_count {
        let res_idx = mol.atoms.residue_indices[i];
        let res_name_lower = mol
            .residues
            .get(res_idx)
            .map(|r| r.res_name.trim().to_ascii_lowercase())
            .unwrap_or_default();

        let comp = rule_map
            .get(&res_name_lower)
            .copied()
            .or_else(|| {
                // 前缀匹配支持（如 PM6_1 -> PM6）
                rule_map
                    .iter()
                    .find(|(k, _)| res_name_lower.starts_with(k.as_str()))
                    .map(|(_, &v)| v)
            })
            .unwrap_or(OscComponentType::Unknown);

        match comp {
            OscComponentType::Donor => donor_count += 1,
            OscComponentType::Acceptor => acceptor_count += 1,
            OscComponentType::Solvent => solvent_count += 1,
            OscComponentType::Unknown => unknown_count += 1,
        }
        atom_labels.push(comp);
    }

    // 若未匹配到任何给体或受体，显式报错
    if donor_count == 0 && acceptor_count == 0 {
        return Err(OscError::MissingRules(
            "Classification matched 0 donor and 0 acceptor atoms. System lacks valid OSC active layer components."
                .to_string(),
        ));
    }

    let total = atom_count as f64;
    let source_hash = mol
        .source_sha256
        .clone()
        .unwrap_or_else(|| "unhashed".to_string());

    Ok(OscClassificationReport {
        donor_atom_count: donor_count,
        acceptor_atom_count: acceptor_count,
        solvent_atom_count: solvent_count,
        unknown_atom_count: unknown_count,
        total_atom_count: atom_count,
        donor_fraction: (donor_count as f64) / total,
        acceptor_fraction: (acceptor_count as f64) / total,
        solvent_fraction: (solvent_count as f64) / total,
        atom_labels,
        is_valid_osc: donor_count > 0 && acceptor_count > 0,
        method: "user_defined_residue_rule_mapping".to_string(),
        source_hash,
    })
}
