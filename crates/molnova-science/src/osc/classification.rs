//! OSC Donor/Acceptor Classification (F6-03 / P5-10)
//!
//! 有机太阳能电池 (OSC) 给体/受体/溶剂类型分类与体积分数定义：
//! - 严禁凭化学元素自动猜测给体/受体（旧代码 detect_molecule_types 不代表可信化学分类）
//! - 支持按残基名/原子名构建用户显式规则映射 (`OscLabelMapping`) 并持久化为 JSON
//! - 支持 CSV 规则导入、冲突预览 (`OscRuleImportPreview`) 与显式冲突策略 (`RejectOnConflict | FirstWins | LastWins`)
//! - 输出 `OscLabels { donor, acceptor, solvent, unknown }`、各组原子数、原子数分数及 vdW 球体积分数定义

use molnova_core::molecule::Molecule;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use thiserror::Error;

/// vdW 体积分数估算的显式科学定义说明
pub const VDW_VOLUME_FRACTION_DEFINITION: &str = "vdW spherical atom volume proxy: sum((4/3)*pi*r_vdw^3) per group / total vdW volume (uncorrected for bond overlap); atom-count fractions reported separately";

#[derive(Debug, Error)]
pub enum OscError {
    #[error("Missing OSC classification rules: {0}")]
    MissingRules(String),
    #[error("Rule conflict detected: {0}")]
    RuleConflict(String),
    #[error("Invalid CSV rule format: {0}")]
    InvalidCsv(String),
    #[error("Persistence I/O or serialization error: {0}")]
    PersistenceError(String),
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
    /// 受体 (Acceptor，如非富勒烯受体 Y6, NFA-C, ITIC 等)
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

    pub fn parse_label(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "donor" | "d" => Some(Self::Donor),
            "acceptor" | "a" => Some(Self::Acceptor),
            "solvent" | "additive" | "s" => Some(Self::Solvent),
            "unknown" | "u" | "other" => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// 规则冲突解决策略
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OscConflictPolicy {
    /// 默认严格模式：发现同一残基/名称映射到不同组分类型时显式报错
    #[default]
    RejectOnConflict,
    /// 显式优先级：先出现的规则生效
    FirstWins,
    /// 显式优先级：后出现的规则覆盖前者
    LastWins,
}

/// 单条冲突预览记录
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OscRuleConflict {
    pub pattern: String,
    pub line: usize,
    pub existing_type: OscComponentType,
    pub incoming_type: OscComponentType,
}

/// CSV 规则导入解析与冲突预览结果
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OscRuleImportPreview {
    pub rules: Vec<OscClassificationRule>,
    pub conflicts: Vec<OscRuleConflict>,
    pub skipped_rows: usize,
}

/// OSC 组分分类规则（按残基名）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OscClassificationRule {
    /// 匹配的残基名称（大小写不敏感，支持全名或前缀匹配）
    pub residue_name: String,
    /// 对应的组分类型
    pub component_type: OscComponentType,
}

/// 按原子名匹配的补充用户规则（用于同残基不同原子命名场景，严禁按元素猜测）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OscAtomNameRule {
    pub atom_name: String,
    pub component_type: OscComponentType,
}

/// 可序列化的用户自定义 OSC 标注映射配置（P5-10 持久化契约）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OscLabelMapping {
    pub version: u32,
    pub conflict_policy: OscConflictPolicy,
    pub rules: Vec<OscClassificationRule>,
    #[serde(default)]
    pub atom_name_rules: Vec<OscAtomNameRule>,
}

impl Default for OscLabelMapping {
    fn default() -> Self {
        Self {
            version: 1,
            conflict_policy: OscConflictPolicy::RejectOnConflict,
            rules: Vec::new(),
            atom_name_rules: Vec::new(),
        }
    }
}

impl OscLabelMapping {
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty() && self.atom_name_rules.is_empty()
    }

    pub fn to_json(&self) -> Result<String, OscError> {
        serde_json::to_string_pretty(self)
            .map_err(|e| OscError::PersistenceError(format!("serialize mapping: {e}")))
    }

    pub fn from_json(json: &str) -> Result<Self, OscError> {
        serde_json::from_str(json)
            .map_err(|e| OscError::PersistenceError(format!("deserialize mapping: {e}")))
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), OscError> {
        let json = self.to_json()?;
        std::fs::write(path, json)
            .map_err(|e| OscError::PersistenceError(format!("write '{}': {e}", path.display())))
    }

    pub fn load_from_file(path: &Path) -> Result<Self, OscError> {
        let text = molnova_io::guard::read_text_file_bounded(path, 16 * 1024 * 1024)
            .map_err(|e| OscError::PersistenceError(format!("read '{}': {e}", path.display())))?;
        Self::from_json(&text)
    }
}

/// P5-10 契约：`OscLabels { donor, acceptor, solvent, unknown }` 与显式体积分数定义
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OscLabels {
    pub donor: Vec<usize>,
    pub acceptor: Vec<usize>,
    pub solvent: Vec<usize>,
    pub unknown: Vec<usize>,
    pub atom_labels: Vec<OscComponentType>,
    pub donor_vdw_volume_fraction: f64,
    pub acceptor_vdw_volume_fraction: f64,
    pub solvent_vdw_volume_fraction: f64,
    pub unknown_vdw_volume_fraction: f64,
    pub volume_fraction_definition: String,
}

impl OscLabels {
    pub fn total_atoms(&self) -> usize {
        self.atom_labels.len()
    }

    pub fn has_active_layer(&self) -> bool {
        !self.donor.is_empty() && !self.acceptor.is_empty()
    }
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
    pub donor_volume_fraction: f64,
    pub acceptor_volume_fraction: f64,
    pub solvent_volume_fraction: f64,
    pub volume_fraction_definition: String,
    pub atom_labels: Vec<OscComponentType>,
    pub is_valid_osc: bool,
    pub method: String,
    pub source_hash: String,
}

/// 解析 CSV 规则表（格式：`residue_name,component_type`）并产出完整冲突预览
pub fn preview_osc_rules_csv(csv_content: &str) -> Result<OscRuleImportPreview, OscError> {
    let mut rules = Vec::new();
    let mut seen: HashMap<String, OscComponentType> = HashMap::new();
    let mut conflicts = Vec::new();
    let mut skipped_rows = 0usize;

    for (idx, raw_line) in csv_content.lines().enumerate() {
        let line_no = idx + 1;
        let trimmed = raw_line.trim().trim_start_matches('\u{feff}');
        if trimmed.is_empty() || trimmed.starts_with('#') {
            skipped_rows += 1;
            continue;
        }
        let cols: Vec<&str> = trimmed.split(',').map(|s| s.trim()).collect();
        if cols.len() < 2 {
            return Err(OscError::InvalidCsv(format!(
                "Line {line_no}: expected 'residue_name,component_type', got '{trimmed}'"
            )));
        }

        // 跳过表头行
        let c0_lower = cols[0].to_ascii_lowercase();
        let c1_lower = cols[1].to_ascii_lowercase();
        if line_no == 1
            && (c0_lower == "residue" || c0_lower == "residue_name" || c0_lower == "pattern")
            && (c1_lower == "type" || c1_lower == "component_type" || c1_lower == "label")
        {
            skipped_rows += 1;
            continue;
        }

        if cols[0].is_empty() {
            return Err(OscError::InvalidCsv(format!(
                "Line {line_no}: empty residue/pattern name"
            )));
        }

        let comp = OscComponentType::parse_label(cols[1]).ok_or_else(|| {
            OscError::InvalidCsv(format!(
                "Line {line_no}: unknown component_type '{}' (expected Donor/Acceptor/Solvent/Unknown)",
                cols[1]
            ))
        })?;

        let key = cols[0].to_ascii_lowercase();
        if let Some(&prev) = seen.get(&key)
            && prev != comp
        {
            conflicts.push(OscRuleConflict {
                pattern: cols[0].to_string(),
                line: line_no,
                existing_type: prev,
                incoming_type: comp,
            });
        } else {
            seen.entry(key).or_insert(comp);
        }

        rules.push(OscClassificationRule {
            residue_name: cols[0].to_string(),
            component_type: comp,
        });
    }

    if rules.is_empty() {
        return Err(OscError::MissingRules(
            "CSV contained 0 valid OSC classification rules".to_string(),
        ));
    }

    Ok(OscRuleImportPreview {
        rules,
        conflicts,
        skipped_rows,
    })
}

/// 按显式策略解决规则表中的冲突（默认 `RejectOnConflict` 显式报错，严禁静默覆盖）
pub fn resolve_osc_rules(
    rules: &[OscClassificationRule],
    policy: OscConflictPolicy,
) -> Result<(Vec<OscClassificationRule>, Vec<OscRuleConflict>), OscError> {
    let mut order: Vec<String> = Vec::new();
    let mut map: HashMap<String, OscClassificationRule> = HashMap::new();
    let mut conflicts = Vec::new();

    for (idx, r) in rules.iter().enumerate() {
        let key = r.residue_name.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        if let Some(existing) = map.get(&key) {
            if existing.component_type != r.component_type {
                conflicts.push(OscRuleConflict {
                    pattern: r.residue_name.clone(),
                    line: idx + 1,
                    existing_type: existing.component_type,
                    incoming_type: r.component_type,
                });
                match policy {
                    OscConflictPolicy::RejectOnConflict => {}
                    OscConflictPolicy::FirstWins => {}
                    OscConflictPolicy::LastWins => {
                        map.insert(key, r.clone());
                    }
                }
            }
        } else {
            order.push(key.clone());
            map.insert(key, r.clone());
        }
    }

    if !conflicts.is_empty() && policy == OscConflictPolicy::RejectOnConflict {
        let desc: Vec<String> = conflicts
            .iter()
            .map(|c| {
                format!(
                    "'{}' ({} vs {} at rule #{})",
                    c.pattern,
                    c.existing_type.as_str(),
                    c.incoming_type.as_str(),
                    c.line
                )
            })
            .collect();
        return Err(OscError::RuleConflict(format!(
            "Conflicting OSC mapping rules ({}); choose FirstWins/LastWins or fix duplicates",
            desc.join("; ")
        )));
    }

    let resolved: Vec<OscClassificationRule> =
        order.into_iter().filter_map(|k| map.remove(&k)).collect();
    Ok((resolved, conflicts))
}

fn approx_vdw_radius_angstrom(atomic_num: u8) -> f64 {
    match atomic_num {
        1 => 1.20,
        6 => 1.70,
        7 => 1.55,
        8 => 1.52,
        9 => 1.47,
        14 => 2.10,
        15 => 1.80,
        16 => 1.80,
        17 => 1.75,
        35 => 1.85,
        53 => 1.98,
        _ => 1.70,
    }
}

/// 基于用户自定义映射执行 OSC 分类并同时输出 `OscLabels` 与统计报告（P5-10 契约公开函数）
pub fn classify_osc_labels(
    mol: &Molecule,
    mapping: &OscLabelMapping,
) -> Result<(OscLabels, OscClassificationReport), OscError> {
    let atom_count = mol.atoms.len();
    if atom_count == 0 {
        return Err(OscError::EmptyMolecule);
    }

    if mapping.is_empty() {
        return Err(OscError::MissingRules(
            "No user-defined OSC label rules provided; automatic element-based guessing is disabled."
                .to_string(),
        ));
    }

    let (resolved_res_rules, _conflicts) =
        resolve_osc_rules(&mapping.rules, mapping.conflict_policy)?;

    // 检查原子名规则冲突
    let mut atom_name_map: HashMap<String, OscComponentType> = HashMap::new();
    for (idx, ar) in mapping.atom_name_rules.iter().enumerate() {
        let key = ar.atom_name.trim().to_ascii_lowercase();
        if key.is_empty() {
            continue;
        }
        if let Some(&prev) = atom_name_map.get(&key)
            && prev != ar.component_type
        {
            match mapping.conflict_policy {
                OscConflictPolicy::RejectOnConflict => {
                    return Err(OscError::RuleConflict(format!(
                        "Conflicting atom-name rule '{}' ({} vs {} at #{})",
                        ar.atom_name,
                        prev.as_str(),
                        ar.component_type.as_str(),
                        idx + 1
                    )));
                }
                OscConflictPolicy::FirstWins => continue,
                OscConflictPolicy::LastWins => {}
            }
        }
        atom_name_map.insert(key, ar.component_type);
    }

    let mut rule_map = HashMap::new();
    let mut rule_ordered: Vec<(String, OscComponentType)> = Vec::new();
    for r in &resolved_res_rules {
        let k = r.residue_name.trim().to_ascii_lowercase();
        rule_map.insert(k.clone(), r.component_type);
        rule_ordered.push((k, r.component_type));
    }

    let mut donor = Vec::new();
    let mut acceptor = Vec::new();
    let mut solvent = Vec::new();
    let mut unknown = Vec::new();
    let mut atom_labels = Vec::with_capacity(atom_count);

    let mut vol_donor = 0.0f64;
    let mut vol_acceptor = 0.0f64;
    let mut vol_solvent = 0.0f64;
    let mut vol_unknown = 0.0f64;

    for i in 0..atom_count {
        let res_idx = mol.atoms.residue_indices[i];
        let res_name_lower = mol
            .residues
            .get(res_idx)
            .map(|r| r.res_name.trim().to_ascii_lowercase())
            .unwrap_or_default();

        let atom_name_lower = mol
            .atom_names
            .get(mol.atoms.name_indices[i])
            .map(|s| s.trim().to_ascii_lowercase())
            .unwrap_or_default();

        // 仅按用户显式提供的残基名/原子名规则匹配，严禁回退到化学元素猜测
        let comp = rule_map
            .get(&res_name_lower)
            .copied()
            .or_else(|| {
                rule_ordered
                    .iter()
                    .find(|(k, _)| !k.is_empty() && res_name_lower.starts_with(k.as_str()))
                    .map(|(_, v)| *v)
            })
            .or_else(|| atom_name_map.get(&atom_name_lower).copied())
            .unwrap_or(OscComponentType::Unknown);

        let r_vdw = approx_vdw_radius_angstrom(mol.atoms.elements[i].0);
        let atom_vol = (4.0 / 3.0) * std::f64::consts::PI * r_vdw.powi(3);

        match comp {
            OscComponentType::Donor => {
                donor.push(i);
                vol_donor += atom_vol;
            }
            OscComponentType::Acceptor => {
                acceptor.push(i);
                vol_acceptor += atom_vol;
            }
            OscComponentType::Solvent => {
                solvent.push(i);
                vol_solvent += atom_vol;
            }
            OscComponentType::Unknown => {
                unknown.push(i);
                vol_unknown += atom_vol;
            }
        }
        atom_labels.push(comp);
    }

    if donor.is_empty() && acceptor.is_empty() {
        return Err(OscError::MissingRules(
            "Classification matched 0 donor and 0 acceptor atoms. System lacks valid OSC active layer components."
                .to_string(),
        ));
    }

    let total = atom_count as f64;
    let total_vol = (vol_donor + vol_acceptor + vol_solvent + vol_unknown).max(1e-12);
    let donor_vol_frac = vol_donor / total_vol;
    let acceptor_vol_frac = vol_acceptor / total_vol;
    let solvent_vol_frac = vol_solvent / total_vol;
    let unknown_vol_frac = vol_unknown / total_vol;

    let source_hash = mol
        .source_sha256
        .clone()
        .unwrap_or_else(|| "unhashed".to_string());

    let labels = OscLabels {
        donor: donor.clone(),
        acceptor: acceptor.clone(),
        solvent: solvent.clone(),
        unknown: unknown.clone(),
        atom_labels: atom_labels.clone(),
        donor_vdw_volume_fraction: donor_vol_frac,
        acceptor_vdw_volume_fraction: acceptor_vol_frac,
        solvent_vdw_volume_fraction: solvent_vol_frac,
        unknown_vdw_volume_fraction: unknown_vol_frac,
        volume_fraction_definition: VDW_VOLUME_FRACTION_DEFINITION.to_string(),
    };

    let report = OscClassificationReport {
        donor_atom_count: donor.len(),
        acceptor_atom_count: acceptor.len(),
        solvent_atom_count: solvent.len(),
        unknown_atom_count: unknown.len(),
        total_atom_count: atom_count,
        donor_fraction: (donor.len() as f64) / total,
        acceptor_fraction: (acceptor.len() as f64) / total,
        solvent_fraction: (solvent.len() as f64) / total,
        donor_volume_fraction: donor_vol_frac,
        acceptor_volume_fraction: acceptor_vol_frac,
        solvent_volume_fraction: solvent_vol_frac,
        volume_fraction_definition: VDW_VOLUME_FRACTION_DEFINITION.to_string(),
        atom_labels,
        is_valid_osc: !donor.is_empty() && !acceptor.is_empty(),
        method: "user_defined_residue_and_name_rule_mapping".to_string(),
        source_hash,
    };

    Ok((labels, report))
}

/// 执行给体/受体/溶剂类型分类（F6-03 兼容公开函数，内部复用严格冲突检查）
pub fn classify_donor_acceptor(
    mol: &Molecule,
    rules: &[OscClassificationRule],
) -> Result<OscClassificationReport, OscError> {
    let mapping = OscLabelMapping {
        version: 1,
        conflict_policy: OscConflictPolicy::RejectOnConflict,
        rules: rules.to_vec(),
        atom_name_rules: Vec::new(),
    };
    let (_labels, report) = classify_osc_labels(mol, &mapping)?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::{ElementIndex, PositionAngstrom};

    fn molecule_with_atoms(atoms: &[(u8, &str, &str)]) -> Molecule {
        let mut mol = Molecule::new();
        for (index, &(element, residue, atom_name)) in atoms.iter().enumerate() {
            let residue_index = mol.residues.intern(0, index as i32, ' ', residue);
            let name_index = mol.atom_names.intern(atom_name);
            mol.atoms
                .push(
                    PositionAngstrom([index as f64, 0.0, 0.0]),
                    ElementIndex(element),
                    name_index,
                    residue_index,
                    0,
                )
                .expect("test atom is valid");
        }
        mol
    }

    fn rule(name: &str, component_type: OscComponentType) -> OscClassificationRule {
        OscClassificationRule {
            residue_name: name.to_string(),
            component_type,
        }
    }

    #[test]
    fn component_type_strings_and_aliases_are_complete() {
        assert_eq!(OscComponentType::Donor.as_str(), "Donor");
        assert_eq!(OscComponentType::Acceptor.as_str(), "Acceptor");
        assert_eq!(OscComponentType::Solvent.as_str(), "Solvent");
        assert_eq!(OscComponentType::Unknown.as_str(), "Unknown");
        assert_eq!(OscComponentType::parse_label(" DONOR "), Some(OscComponentType::Donor));
        assert_eq!(OscComponentType::parse_label("d"), Some(OscComponentType::Donor));
        assert_eq!(OscComponentType::parse_label("A"), Some(OscComponentType::Acceptor));
        assert_eq!(OscComponentType::parse_label("additive"), Some(OscComponentType::Solvent));
        assert_eq!(OscComponentType::parse_label("s"), Some(OscComponentType::Solvent));
        assert_eq!(OscComponentType::parse_label("other"), Some(OscComponentType::Unknown));
        assert_eq!(OscComponentType::parse_label("not-a-label"), None);
    }

    #[test]
    fn default_mapping_and_labels_report_basic_state() {
        let mapping = OscLabelMapping::default();
        assert_eq!(mapping.version, 1);
        assert_eq!(mapping.conflict_policy, OscConflictPolicy::RejectOnConflict);
        assert!(mapping.is_empty());

        let labels = OscLabels {
            donor: vec![0],
            acceptor: vec![1],
            solvent: Vec::new(),
            unknown: Vec::new(),
            atom_labels: vec![OscComponentType::Donor, OscComponentType::Acceptor],
            donor_vdw_volume_fraction: 0.5,
            acceptor_vdw_volume_fraction: 0.5,
            solvent_vdw_volume_fraction: 0.0,
            unknown_vdw_volume_fraction: 0.0,
            volume_fraction_definition: VDW_VOLUME_FRACTION_DEFINITION.to_string(),
        };
        assert_eq!(labels.total_atoms(), 2);
        assert!(labels.has_active_layer());
    }

    #[test]
    fn csv_preview_accepts_headers_comments_aliases_and_counts_skips() {
        let preview = preview_osc_rules_csv(
            "residue_name,component_type\n# comment\n DON , d \nY6,acceptor\nCB,additive\n",
        )
        .expect("valid CSV should parse");
        assert_eq!(preview.rules.len(), 3);
        assert_eq!(preview.rules[0], rule("DON", OscComponentType::Donor));
        assert_eq!(preview.rules[1], rule("Y6", OscComponentType::Acceptor));
        assert_eq!(preview.rules[2], rule("CB", OscComponentType::Solvent));
        assert_eq!(preview.skipped_rows, 2);
        assert!(preview.conflicts.is_empty());
    }

    #[test]
    fn csv_preview_rejects_empty_invalid_and_ruleless_input() {
        assert!(matches!(
            preview_osc_rules_csv("# only a comment\n\n"),
            Err(OscError::MissingRules(_))
        ));
        assert!(matches!(
            preview_osc_rules_csv("DON"),
            Err(OscError::InvalidCsv(message)) if message.contains("Line 1")
        ));
        assert!(matches!(
            preview_osc_rules_csv(",donor"),
            Err(OscError::InvalidCsv(message)) if message.contains("empty residue")
        ));
        assert!(matches!(
            preview_osc_rules_csv("DON,unknown-label"),
            Err(OscError::InvalidCsv(message)) if message.contains("unknown component_type")
        ));
    }

    #[test]
    fn csv_preview_reports_case_insensitive_conflicts() {
        let preview = preview_osc_rules_csv("Don,donor\ndon,acceptor").expect("CSV parses");
        assert_eq!(preview.rules.len(), 2);
        assert_eq!(preview.conflicts.len(), 1);
        assert_eq!(preview.conflicts[0].pattern, "don");
        assert_eq!(preview.conflicts[0].line, 2);
        assert_eq!(preview.conflicts[0].existing_type, OscComponentType::Donor);
        assert_eq!(preview.conflicts[0].incoming_type, OscComponentType::Acceptor);
    }

    #[test]
    fn rule_resolution_handles_empty_names_and_all_conflict_policies() {
        let rules = vec![
            rule("  ", OscComponentType::Donor),
            rule("don", OscComponentType::Donor),
            rule("DON", OscComponentType::Acceptor),
            rule("Y6", OscComponentType::Acceptor),
        ];

        assert!(matches!(
            resolve_osc_rules(&rules, OscConflictPolicy::RejectOnConflict),
            Err(OscError::RuleConflict(_))
        ));
        let (first, first_conflicts) =
            resolve_osc_rules(&rules, OscConflictPolicy::FirstWins).expect("first wins");
        assert_eq!(first_conflicts.len(), 1);
        assert_eq!(first, vec![rule("don", OscComponentType::Donor), rule("Y6", OscComponentType::Acceptor)]);

        let (last, last_conflicts) =
            resolve_osc_rules(&rules, OscConflictPolicy::LastWins).expect("last wins");
        assert_eq!(last_conflicts.len(), 1);
        assert_eq!(last, vec![rule("DON", OscComponentType::Acceptor), rule("Y6", OscComponentType::Acceptor)]);
    }

    #[test]
    fn classification_uses_exact_then_prefix_then_atom_name_then_unknown() {
        let mol = molecule_with_atoms(&[
            (6, "DONOR_CHAIN", "C1"),
            (7, "Y6", "N1"),
            (8, "CB", "O1"),
            (9, "UNMATCHED", "special"),
        ]);
        let mapping = OscLabelMapping {
            version: 1,
            conflict_policy: OscConflictPolicy::RejectOnConflict,
            rules: vec![
                rule("donor_", OscComponentType::Donor),
                rule("y6", OscComponentType::Acceptor),
                rule("cb", OscComponentType::Solvent),
            ],
            atom_name_rules: vec![OscAtomNameRule {
                atom_name: " SPECIAL ".to_string(),
                component_type: OscComponentType::Acceptor,
            }],
        };
        let (labels, report) = classify_osc_labels(&mol, &mapping).expect("classification succeeds");
        assert_eq!(labels.donor, vec![0]);
        assert_eq!(labels.acceptor, vec![1, 3]);
        assert_eq!(labels.solvent, vec![2]);
        assert!(labels.unknown.is_empty());
        assert_eq!(report.atom_labels.len(), 4);
        assert_eq!(report.donor_atom_count, 1);
        assert_eq!(report.acceptor_atom_count, 2);
        assert_eq!(report.solvent_atom_count, 1);
        assert_eq!(report.unknown_atom_count, 0);
        assert_eq!(report.source_hash, "unhashed");
        assert!(report.is_valid_osc);
        assert_eq!(report.method, "user_defined_residue_and_name_rule_mapping");
        assert!((report.donor_fraction - 0.25).abs() < f64::EPSILON);
        assert!((report.acceptor_fraction - 0.5).abs() < f64::EPSILON);
        assert!((report.solvent_fraction - 0.25).abs() < f64::EPSILON);
        assert!((report.donor_volume_fraction + report.acceptor_volume_fraction + report.solvent_volume_fraction - 1.0).abs() < 1e-12);
    }

    #[test]
    fn classification_preserves_unknown_and_source_hash_and_reports_active_layer() {
        let mut mol = molecule_with_atoms(&[(1, "DON", "H"), (53, "???", "I")]);
        mol.source_sha256 = Some("abc123".to_string());
        let (labels, report) = classify_osc_labels(
            &mol,
            &OscLabelMapping {
                rules: vec![rule("DON", OscComponentType::Donor)],
                ..OscLabelMapping::default()
            },
        )
        .expect("donor-only classification succeeds");
        assert_eq!(labels.donor, vec![0]);
        assert_eq!(labels.unknown, vec![1]);
        assert_eq!(report.source_hash, "abc123");
        assert!(!report.is_valid_osc);
        assert!(!labels.has_active_layer());
    }

    #[test]
    fn classification_rejects_empty_molecule_missing_rules_and_no_active_layer() {
        let empty = Molecule::new();
        assert!(matches!(
            classify_osc_labels(&empty, &OscLabelMapping::default()),
            Err(OscError::EmptyMolecule)
        ));
        let mol = molecule_with_atoms(&[(6, "DON", "C")]);
        assert!(matches!(
            classify_osc_labels(&mol, &OscLabelMapping::default()),
            Err(OscError::MissingRules(message)) if message.contains("automatic element-based guessing")
        ));
        assert!(matches!(
            classify_osc_labels(
                &mol,
                &OscLabelMapping { rules: vec![rule("OTHER", OscComponentType::Unknown)], ..OscLabelMapping::default() }
            ),
            Err(OscError::MissingRules(message)) if message.contains("0 donor and 0 acceptor")
        ));
    }

    #[test]
    fn atom_name_conflicts_follow_mapping_policy() {
        let mol = molecule_with_atoms(&[(6, "DON", "C")]);
        let atom_rules = vec![
            OscAtomNameRule { atom_name: "C".to_string(), component_type: OscComponentType::Donor },
            OscAtomNameRule { atom_name: " c ".to_string(), component_type: OscComponentType::Acceptor },
        ];
        let base = OscLabelMapping { rules: vec![rule("OTHER", OscComponentType::Unknown)], atom_name_rules: atom_rules.clone(), ..OscLabelMapping::default() };
        assert!(matches!(classify_osc_labels(&mol, &base), Err(OscError::RuleConflict(_))));

        let first = OscLabelMapping { conflict_policy: OscConflictPolicy::FirstWins, ..base.clone() };
        assert_eq!(classify_osc_labels(&mol, &first).expect("first wins").0.donor, vec![0]);
        let last = OscLabelMapping { conflict_policy: OscConflictPolicy::LastWins, ..base };
        assert_eq!(classify_osc_labels(&mol, &last).expect("last wins").0.acceptor, vec![0]);
    }

    #[test]
    fn invalid_dictionary_indices_are_safe_unknowns() {
        let mut mol = Molecule::new();
        mol.atoms
            .push(PositionAngstrom([0.0, 0.0, 0.0]), ElementIndex(6), u32::MAX, -1, 0)
            .expect("test atom is valid");
        let mapping = OscLabelMapping { rules: vec![rule("DON", OscComponentType::Donor)], ..OscLabelMapping::default() };
        assert!(matches!(classify_osc_labels(&mol, &mapping), Err(OscError::MissingRules(message)) if message.contains("0 donor and 0 acceptor")));
    }

    #[test]
    fn vdw_radii_cover_known_elements_and_fallback() {
        assert_eq!(approx_vdw_radius_angstrom(1), 1.20);
        assert_eq!(approx_vdw_radius_angstrom(6), 1.70);
        assert_eq!(approx_vdw_radius_angstrom(17), 1.75);
        assert_eq!(approx_vdw_radius_angstrom(53), 1.98);
        assert_eq!(approx_vdw_radius_angstrom(0), 1.70);
        assert_eq!(approx_vdw_radius_angstrom(118), 1.70);
    }

    #[test]
    fn mapping_json_round_trip_and_invalid_json_are_reported() {
        let mapping = OscLabelMapping {
            version: 7,
            conflict_policy: OscConflictPolicy::LastWins,
            rules: vec![rule("Y6", OscComponentType::Acceptor)],
            atom_name_rules: vec![OscAtomNameRule { atom_name: "N".to_string(), component_type: OscComponentType::Acceptor }],
        };
        let json = mapping.to_json().expect("mapping serializes");
        assert_eq!(OscLabelMapping::from_json(&json).expect("mapping deserializes"), mapping);
        assert!(matches!(OscLabelMapping::from_json("{"), Err(OscError::PersistenceError(_))));
    }

    #[test]
    fn donor_acceptor_compatibility_wrapper_uses_strict_rules() {
        let mol = molecule_with_atoms(&[(6, "DON", "C"), (7, "ACC", "N")]);
        let report = classify_donor_acceptor(
            &mol,
            &[rule("don", OscComponentType::Donor), rule("acc", OscComponentType::Acceptor)],
        )
        .expect("compatibility wrapper succeeds");
        assert_eq!(report.donor_atom_count, 1);
        assert_eq!(report.acceptor_atom_count, 1);
        assert!(report.is_valid_osc);
    }
}
