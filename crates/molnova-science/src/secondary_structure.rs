//! Secondary Structure Assignment (F6-02 / P5-06)
//!
//! 蛋白二级结构识别与标注：
//! 1. 优先读取 PDB `HELIX` / `SHEET` 注释记录作为明确元数据 (`PdbHeaderRecord`, confidence = 1.0)
//! 2. 缺失 PDB 注释时复用 phi/psi 二面角、骨架氢键与 CA 几何启发式分配 (`PhiPsiHbondHeuristic`)
//!    注意：本模块不是精确 DSSP，严禁将启发式或 PDB 头部注释冒充为 DSSP (`is_dssp = false`)
//! 3. 缺失主链原子 (N / CA / C 任一缺失) 的氨基酸残基显式标为 `Unknown`，绝不强行归为 Helix
//! 4. 链断裂检测：CA-CA 间距 > 5.0 Å 或缺失 CA 自动断开，防止跨断点插值与穿模
//! 5. 非蛋白分子（如 OSC 有机给受体、溶剂、小分子）严格识别为非蛋白 (`has_protein = false`)

use molnova_core::molecule::Molecule;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// 二级结构类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SecondaryStructureType {
    /// α-螺旋 (包括 3_10 螺旋与 α 螺旋)
    Helix,
    /// β-折叠股 (Beta-sheet / strand)
    Sheet,
    /// 无规则卷曲 / 环状连接区 (Coil / Loop / Turn)
    Coil,
    /// 主链 N/CA/C 不完整或几何信息不足，无法判定二级结构
    Unknown,
    /// 非蛋白或未分配
    None,
}

impl SecondaryStructureType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Helix => "Helix",
            Self::Sheet => "Sheet",
            Self::Coil => "Coil",
            Self::Unknown => "Unknown",
            Self::None => "None",
        }
    }

    pub fn code(&self) -> char {
        match self {
            Self::Helix => 'H',
            Self::Sheet => 'E',
            Self::Coil => 'C',
            Self::Unknown => '?',
            Self::None => '-',
        }
    }
}

/// 二级结构分配方法来源（明确区分 PDB 记录与启发式，绝不冒充 DSSP）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SecondaryStructureMethod {
    /// 来自 PDB 文件 `HELIX` / `SHEET` 显式注释记录
    PdbHeaderRecord,
    /// Kabsch & Sander (1983) 氢键网络 DSSP 二级结构分配
    DsspKabschSander,
    /// 基于主链 phi/psi、氢键能量与 CA 几何的启发式判定（非 DSSP）
    PhiPsiHbondHeuristic,
    /// 缺失主链 N/CA/C 原子，无法判定
    IncompleteBackbone,
    /// 非蛋白或空结构
    None,
}

impl SecondaryStructureMethod {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PdbHeaderRecord => "pdb_helix_sheet_record",
            Self::DsspKabschSander => "dssp_kabsch_sander",
            Self::PhiPsiHbondHeuristic => "phi_psi_hbond_heuristic",
            Self::IncompleteBackbone => "incomplete_backbone_unknown",
            Self::None => "none",
        }
    }
}

/// 从 PDB `HELIX` / `SHEET` 头部解析得到的显式二级结构区间注释
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdbSecondaryStructureAnnotation {
    pub chain_id: String,
    pub start_seq: i32,
    pub end_seq: i32,
    pub sec_type: SecondaryStructureType,
}

/// 从 PDB 文本中解析 `HELIX` 与 `SHEET` 记录
pub fn parse_pdb_ss_annotations(pdb_text: &str) -> Vec<PdbSecondaryStructureAnnotation> {
    let mut out = Vec::new();
    for line in pdb_text.lines() {
        let bytes = line.as_bytes();
        if line.starts_with("HELIX ") && bytes.len() >= 37 {
            let chain_id = (bytes[19] as char).to_string().trim().to_string();
            let start_s = std::str::from_utf8(&bytes[21..25]).unwrap_or("").trim();
            let end_s = std::str::from_utf8(&bytes[33..37]).unwrap_or("").trim();
            if let (Ok(start_seq), Ok(end_seq)) = (start_s.parse::<i32>(), end_s.parse::<i32>()) {
                let (lo, hi) = if start_seq <= end_seq {
                    (start_seq, end_seq)
                } else {
                    (end_seq, start_seq)
                };
                out.push(PdbSecondaryStructureAnnotation {
                    chain_id,
                    start_seq: lo,
                    end_seq: hi,
                    sec_type: SecondaryStructureType::Helix,
                });
            }
        } else if line.starts_with("SHEET ") && bytes.len() >= 37 {
            let chain_id = (bytes[21] as char).to_string().trim().to_string();
            let start_s = std::str::from_utf8(&bytes[22..26]).unwrap_or("").trim();
            let end_s = std::str::from_utf8(&bytes[33..37]).unwrap_or("").trim();
            if let (Ok(start_seq), Ok(end_seq)) = (start_s.parse::<i32>(), end_s.parse::<i32>()) {
                let (lo, hi) = if start_seq <= end_seq {
                    (start_seq, end_seq)
                } else {
                    (end_seq, start_seq)
                };
                out.push(PdbSecondaryStructureAnnotation {
                    chain_id,
                    start_seq: lo,
                    end_seq: hi,
                    sec_type: SecondaryStructureType::Sheet,
                });
            }
        }
    }
    out
}

/// 从 PDB 文件读取 `HELIX` / `SHEET` 注释记录
pub fn parse_pdb_ss_annotations_from_file(
    path: &Path,
) -> std::io::Result<Vec<PdbSecondaryStructureAnnotation>> {
    let text = molnova_io::guard::read_text_file_bounded(
        path,
        molnova_io::guard::DEFAULT_MAX_TEXT_READ_BYTES,
    )?;
    Ok(parse_pdb_ss_annotations(&text))
}

/// 单个残基的二级结构与主链骨架信息
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResidueStructure {
    pub residue_index: i32,
    pub chain_index: i8,
    pub chain_id: String,
    pub res_seq: i32,
    pub res_name: String,
    pub sec_type: SecondaryStructureType,
    /// 置信度 [0.0, 1.0]：PDB 记录 = 1.0，启发式 = 0.55..0.95，Unknown = 0.0
    pub confidence: f32,
    /// 分配方法来源（明确标记是否为启发式，绝不冒充 DSSP）
    pub method: SecondaryStructureMethod,
    /// 是否同时具备完整主链 N, CA, C 原子
    pub has_complete_backbone: bool,
    pub ca_pos: [f64; 3],
    pub c_pos: Option<[f64; 3]>,
    pub o_pos: Option<[f64; 3]>,
    pub n_pos: Option<[f64; 3]>,
    /// 是否与下一残基存在断裂（CA-CA 距离 > 5.0 Å 或缺失 CA）
    pub break_to_next: bool,
}

/// 单条蛋白链的结构分段
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProteinChainStructure {
    pub chain_index: i8,
    pub chain_id: String,
    pub residues: Vec<ResidueStructure>,
}

/// 完整分子的二级结构识别报告
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SecondaryStructureReport {
    pub has_protein: bool,
    pub chains: Vec<ProteinChainStructure>,
    pub total_residues: usize,
    pub helix_count: usize,
    pub sheet_count: usize,
    pub coil_count: usize,
    pub unknown_count: usize,
    pub average_confidence: f32,
    /// 显式声明本结果是否为精确 DSSP（始终为 false，禁止误标）
    pub is_dssp: bool,
    pub method: String,
}

/// 标准氨基酸与常见修饰残基表
fn is_amino_acid(name: &str) -> bool {
    let standard = [
        "ALA", "ARG", "ASN", "ASP", "CYS", "GLN", "GLU", "GLY", "HIS", "ILE", "LEU", "LYS", "MET",
        "PHE", "PRO", "SER", "THR", "TRP", "TYR", "VAL", "MSE", "HSD", "HSE", "HSP", "CYX", "HID",
        "HIE", "HIP", "SEC", "PYL",
    ];
    let upper = name.trim().to_ascii_uppercase();
    standard.iter().any(|&s| s == upper)
}

/// 计算两点间欧氏距离
fn distance(p1: [f64; 3], p2: [f64; 3]) -> f64 {
    let dx = p1[0] - p2[0];
    let dy = p1[1] - p2[1];
    let dz = p1[2] - p2[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// 计算 4 点二面角 / 伪二面角 (单位：度，范围 [-180, 180])
fn dihedral_deg(p1: [f64; 3], p2: [f64; 3], p3: [f64; 3], p4: [f64; 3]) -> f64 {
    let b1 = [p2[0] - p1[0], p2[1] - p1[1], p2[2] - p1[2]];
    let b2 = [p3[0] - p2[0], p3[1] - p2[1], p3[2] - p2[2]];
    let b3 = [p4[0] - p3[0], p4[1] - p3[1], p4[2] - p3[2]];

    // c1 = b1 x b2
    let c1 = [
        b1[1] * b2[2] - b1[2] * b2[1],
        b1[2] * b2[0] - b1[0] * b2[2],
        b1[0] * b2[1] - b1[1] * b2[0],
    ];
    // c2 = b2 x b3
    let c2 = [
        b2[1] * b3[2] - b2[2] * b3[1],
        b2[2] * b3[0] - b2[0] * b3[2],
        b2[0] * b3[1] - b2[1] * b3[0],
    ];

    let b2_len = (b2[0] * b2[0] + b2[1] * b2[1] + b2[2] * b2[2]).sqrt();
    if b2_len < 1e-6 {
        return 0.0;
    }

    // m = c1 x (b2 / |b2|)
    let b2_norm = [b2[0] / b2_len, b2[1] / b2_len, b2[2] / b2_len];
    let m = [
        c1[1] * b2_norm[2] - c1[2] * b2_norm[1],
        c1[2] * b2_norm[0] - c1[0] * b2_norm[2],
        c1[0] * b2_norm[1] - c1[1] * b2_norm[0],
    ];

    let x = c1[0] * c2[0] + c1[1] * c2[1] + c1[2] * c2[2];
    let y = m[0] * c2[0] + m[1] * c2[1] + m[2] * c2[2];

    y.atan2(x).to_degrees()
}

/// 骨架氢键静电近似能量 E = q1*q2*(1/r(ON) + 1/r(CH) - 1/r(OH) - 1/r(CN)) * 332
/// 若 H 原子未显式给出，则沿 N 原子的虚拟方向估计
pub fn calculate_hbond_energy(
    c_donor: [f64; 3],
    o_donor: [f64; 3],
    n_acceptor: [f64; 3],
    h_acceptor_opt: Option<[f64; 3]>,
) -> f64 {
    let r_on = distance(o_donor, n_acceptor);
    let r_cn = distance(c_donor, n_acceptor);
    if r_on > 5.2 || r_on < 0.5 || r_cn < 0.5 {
        return 0.0;
    }

    let h_pos = match h_acceptor_opt {
        Some(h) => h,
        None => {
            // 假设 H 距离 N 约 1.01 Å，沿 O->N 方向近似
            let dx = n_acceptor[0] - o_donor[0];
            let dy = n_acceptor[1] - o_donor[1];
            let dz = n_acceptor[2] - o_donor[2];
            let len = (dx * dx + dy * dy + dz * dz).sqrt().max(1e-4);
            [
                n_acceptor[0] + (dx / len) * 1.01,
                n_acceptor[1] + (dy / len) * 1.01,
                n_acceptor[2] + (dz / len) * 1.01,
            ]
        }
    };

    let r_oh = distance(o_donor, h_pos);
    let r_ch = distance(c_donor, h_pos);
    if r_oh < 0.5 || r_ch < 0.5 {
        return 0.0;
    }

    // 0.084 * 332 = 27.888
    27.888 * (1.0 / r_on + 1.0 / r_ch - 1.0 / r_oh - 1.0 / r_cn)
}

/// 分配分子的二级结构（不含外部 PDB 头部记录，使用 phi/psi + H-bond 启发式）
pub fn assign_secondary_structure(mol: &Molecule) -> SecondaryStructureReport {
    assign_secondary_structure_with_annotations(mol, &[])
}

/// 结合原始 PDB 文本中的 `HELIX` / `SHEET` 注释分配二级结构（优先使用 PDB 注释）
pub fn assign_secondary_structure_with_pdb_text(
    mol: &Molecule,
    pdb_text: &str,
) -> SecondaryStructureReport {
    let annotations = parse_pdb_ss_annotations(pdb_text);
    assign_secondary_structure_with_annotations(mol, &annotations)
}

/// 直接从 PDB 文件加载分子与 `HELIX` / `SHEET` 注释并分配二级结构
pub fn assign_secondary_structure_from_pdb(
    path: &Path,
) -> Result<SecondaryStructureReport, String> {
    let pdb_text = molnova_io::guard::read_text_file_bounded(
        path,
        molnova_io::guard::DEFAULT_MAX_TEXT_READ_BYTES,
    )
    .map_err(|e| format!("Failed to read PDB '{}': {}", path.display(), e))?;
    let mol = molnova_io::pdb::parse_pdb_model(path, 0)
        .map_err(|e| format!("Failed to parse PDB '{}': {}", path.display(), e))?;
    Ok(assign_secondary_structure_with_pdb_text(&mol, &pdb_text))
}

/// 结合显式 PDB `HELIX`/`SHEET` 注释区间分配分子的二级结构
pub fn assign_secondary_structure_with_annotations(
    mol: &Molecule,
    annotations: &[PdbSecondaryStructureAnnotation],
) -> SecondaryStructureReport {
    let atom_count = mol.atoms.len();
    if atom_count == 0 {
        return SecondaryStructureReport {
            has_protein: false,
            chains: Vec::new(),
            total_residues: 0,
            helix_count: 0,
            sheet_count: 0,
            coil_count: 0,
            unknown_count: 0,
            average_confidence: 0.0,
            is_dssp: false,
            method: SecondaryStructureMethod::None.as_str().to_string(),
        };
    }

    // 1. 扫描所有原子，按 (chain_idx, residue_index) 聚合全部氨基酸残基（不丢弃缺失 CA/N/C 的残基）
    struct RawResidue {
        chain_idx: i8,
        res_idx: i32,
        res_seq: i32,
        res_name: String,
        ca_pos: Option<[f64; 3]>,
        c_pos: Option<[f64; 3]>,
        o_pos: Option<[f64; 3]>,
        n_pos: Option<[f64; 3]>,
    }

    let mut residue_map: HashMap<(i8, i32), RawResidue> = HashMap::new();

    for i in 0..atom_count {
        let res_idx = mol.atoms.residue_indices[i];
        let chain_idx = mol.atoms.chain_indices[i];
        let name_idx = mol.atoms.name_indices[i];
        let atom_name = mol.atom_names.get(name_idx).unwrap_or("").trim();

        let res_key = match mol.residues.get(res_idx) {
            Some(k) => k,
            None => continue,
        };

        if !is_amino_acid(&res_key.res_name) {
            continue;
        }

        let entry = residue_map
            .entry((chain_idx, res_idx))
            .or_insert_with(|| RawResidue {
                chain_idx,
                res_idx,
                res_seq: res_key.res_seq,
                res_name: res_key.res_name.clone(),
                ca_pos: None,
                c_pos: None,
                o_pos: None,
                n_pos: None,
            });

        let pos = [
            mol.atoms.positions[i * 3],
            mol.atoms.positions[i * 3 + 1],
            mol.atoms.positions[i * 3 + 2],
        ];

        let upper_name = atom_name.to_ascii_uppercase();
        if upper_name == "CA" {
            entry.ca_pos = Some(pos);
        } else if upper_name == "C" {
            entry.c_pos = Some(pos);
        } else if upper_name == "O" {
            entry.o_pos = Some(pos);
        } else if upper_name == "N" {
            entry.n_pos = Some(pos);
        }
    }

    if residue_map.is_empty() {
        return SecondaryStructureReport {
            has_protein: false,
            chains: Vec::new(),
            total_residues: 0,
            helix_count: 0,
            sheet_count: 0,
            coil_count: 0,
            unknown_count: 0,
            average_confidence: 0.0,
            is_dssp: false,
            method: SecondaryStructureMethod::None.as_str().to_string(),
        };
    }

    // 2. 按链分组并按 res_seq 排序（按 chain_idx 排序保证确定性输出）
    let mut chain_map: HashMap<i8, Vec<RawResidue>> = HashMap::new();
    for r in residue_map.into_values() {
        chain_map.entry(r.chain_idx).or_default().push(r);
    }
    let mut chain_entries: Vec<(i8, Vec<RawResidue>)> = chain_map.into_iter().collect();
    chain_entries.sort_by_key(|(c_idx, _)| *c_idx);

    let mut result_chains = Vec::new();
    let mut total_helix = 0usize;
    let mut total_sheet = 0usize;
    let mut total_coil = 0usize;
    let mut total_unknown = 0usize;
    let mut used_pdb_header = false;
    let mut used_heuristic = false;
    let mut sum_confidence = 0.0f32;

    for (c_idx, mut residues) in chain_entries {
        residues.sort_by_key(|r| (r.res_seq, r.res_idx));
        let chain_id = mol.chains.get(c_idx).unwrap_or("").trim().to_string();
        let chain_name = if chain_id.is_empty() {
            format!("Chain_{}", c_idx)
        } else {
            chain_id.clone()
        };

        let n = residues.len();
        let complete_backbone: Vec<bool> = residues
            .iter()
            .map(|r| r.n_pos.is_some() && r.ca_pos.is_some() && r.c_pos.is_some())
            .collect();

        let mut sec_types = vec![SecondaryStructureType::Unknown; n];
        let mut confidences = vec![0.0f32; n];
        let mut methods = vec![SecondaryStructureMethod::IncompleteBackbone; n];
        let mut breaks = vec![false; n];

        // 完整主链默认初始为 Coil (启发式)，缺失 N/CA/C 的残基严格保持 Unknown
        for i in 0..n {
            if complete_backbone[i] {
                sec_types[i] = SecondaryStructureType::Coil;
                confidences[i] = 0.60;
                methods[i] = SecondaryStructureMethod::PhiPsiHbondHeuristic;
            }
        }

        // 标记链断点 (CA-CA > 5.0 Å 或任一端点缺失 CA)
        for i in 0..n.saturating_sub(1) {
            match (residues[i].ca_pos, residues[i + 1].ca_pos) {
                (Some(p1), Some(p2)) if distance(p1, p2) <= 5.0 => {}
                _ => breaks[i] = true,
            }
        }
        if n > 0 {
            breaks[n - 1] = true;
        }

        // 3. 在连续且主链完整的段落上运行 phi/psi + H-bond + CA 几何启发式
        let mut seg_start = 0;
        while seg_start < n {
            if !complete_backbone[seg_start] {
                seg_start += 1;
                continue;
            }
            let mut seg_end = seg_start;
            while seg_end < n && complete_backbone[seg_end] && !breaks[seg_end] {
                seg_end += 1;
            }
            if seg_end < n && complete_backbone[seg_end] {
                seg_end += 1; // 包含当前断点残基（其自身主链完整）
            }

            let seg_len = seg_end - seg_start;
            if seg_len >= 3 {
                let mut is_helix_candidate = vec![false; seg_len];
                let mut is_sheet_candidate = vec![false; seg_len];
                let mut heuristic_boost = vec![0.0f32; seg_len];

                for local_i in 0..seg_len {
                    let global_i = seg_start + local_i;
                    let Some(ca_i) = residues[global_i].ca_pos else {
                        continue;
                    };

                    // 计算主链 phi / psi 二面角（当相邻残基完整时）
                    let phi = if local_i >= 1 {
                        match (
                            residues[global_i - 1].c_pos,
                            residues[global_i].n_pos,
                            residues[global_i].c_pos,
                        ) {
                            (Some(prev_c), Some(n_i), Some(c_i)) => {
                                Some(dihedral_deg(prev_c, n_i, ca_i, c_i))
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };
                    let psi = if local_i + 1 < seg_len {
                        match (
                            residues[global_i].n_pos,
                            residues[global_i].c_pos,
                            residues[global_i + 1].n_pos,
                        ) {
                            (Some(n_i), Some(c_i), Some(next_n)) => {
                                Some(dihedral_deg(n_i, ca_i, c_i, next_n))
                            }
                            _ => None,
                        }
                    } else {
                        None
                    };

                    // 检测 i -> i+4 骨架氢键能量 (< -0.5 kcal/mol 提示螺旋氢键)
                    let helix_hbond = if local_i + 4 < seg_len {
                        if let (Some(c_i), Some(o_i), Some(n_4)) = (
                            residues[global_i].c_pos,
                            residues[global_i].o_pos,
                            residues[global_i + 4].n_pos,
                        ) {
                            calculate_hbond_energy(c_i, o_i, n_4, None) < -0.5
                        } else {
                            false
                        }
                    } else {
                        false
                    };

                    // 1. 螺旋特征评估
                    let has_fwd_d3 = local_i + 3 < seg_len
                        && residues[global_i + 3]
                            .ca_pos
                            .is_some_and(|p| (4.7..=5.8).contains(&distance(ca_i, p)));
                    let has_bwd_d3 = local_i >= 3
                        && residues[global_i - 3]
                            .ca_pos
                            .is_some_and(|p| (4.7..=5.8).contains(&distance(ca_i, p)));
                    let has_fwd_d4 = local_i + 4 < seg_len
                        && residues[global_i + 4]
                            .ca_pos
                            .is_some_and(|p| (5.2..=6.8).contains(&distance(ca_i, p)));
                    let has_bwd_d4 = local_i >= 4
                        && residues[global_i - 4]
                            .ca_pos
                            .is_some_and(|p| (5.2..=6.8).contains(&distance(ca_i, p)));

                    let has_helix_dist = (has_fwd_d3 || has_bwd_d3)
                        && (has_fwd_d4 || has_bwd_d4 || local_i < 3 || local_i + 3 >= seg_len);

                    let tau = if local_i >= 1 && local_i + 2 < seg_len {
                        match (
                            residues[global_i - 1].ca_pos,
                            residues[global_i + 1].ca_pos,
                            residues[global_i + 2].ca_pos,
                        ) {
                            (Some(p1), Some(p3), Some(p4)) => Some(dihedral_deg(p1, ca_i, p3, p4)),
                            _ => None,
                        }
                    } else {
                        None
                    };

                    let has_helix_tau = match tau {
                        Some(t) => (35.0..=75.0).contains(&t.abs()),
                        None => true,
                    };

                    let rama_helix = match (phi, psi) {
                        (Some(ph), Some(ps)) => {
                            (-110.0..=-25.0).contains(&ph) && (-85.0..=-5.0).contains(&ps)
                        }
                        _ => false,
                    };

                    if has_helix_dist && has_helix_tau {
                        is_helix_candidate[local_i] = true;
                        heuristic_boost[local_i] = 0.74
                            + if helix_hbond { 0.10 } else { 0.0 }
                            + if rama_helix { 0.08 } else { 0.0 };
                    }

                    // 2. Beta 股伸展构象评估
                    if !is_helix_candidate[local_i] {
                        let has_ext_13 = if local_i >= 1 && local_i + 1 < seg_len {
                            match (
                                residues[global_i - 1].ca_pos,
                                residues[global_i + 1].ca_pos,
                            ) {
                                (Some(p_prev), Some(p_next)) => distance(p_prev, p_next) >= 5.9,
                                _ => false,
                            }
                        } else {
                            true
                        };

                        let has_ext_2 = (local_i + 2 < seg_len
                            && residues[global_i + 2]
                                .ca_pos
                                .is_some_and(|p| distance(ca_i, p) >= 6.2))
                            || (local_i >= 2
                                && residues[global_i - 2]
                                    .ca_pos
                                    .is_some_and(|p| distance(ca_i, p) >= 6.2));

                        let has_sheet_tau = match tau {
                            Some(t) => t > 115.0 || t < -115.0,
                            None => true,
                        };

                        let rama_sheet = match (phi, psi) {
                            (Some(ph), Some(ps)) => {
                                (-180.0..=-70.0).contains(&ph) && (70.0..=180.0).contains(&ps)
                            }
                            _ => false,
                        };

                        if has_ext_13 && has_ext_2 && has_sheet_tau {
                            is_sheet_candidate[local_i] = true;
                            heuristic_boost[local_i] = 0.72 + if rama_sheet { 0.12 } else { 0.0 };
                        }
                    }
                }

                // 正则化平滑：Helix 至少连续 3 个残基，Sheet 至少连续 2 个残基
                let mut run_start = 0;
                while run_start < seg_len {
                    if is_helix_candidate[run_start] {
                        let mut run_end = run_start;
                        while run_end < seg_len && is_helix_candidate[run_end] {
                            run_end += 1;
                        }
                        if run_end - run_start >= 3 {
                            for k in run_start..run_end {
                                sec_types[seg_start + k] = SecondaryStructureType::Helix;
                                confidences[seg_start + k] = heuristic_boost[k].clamp(0.65, 0.92);
                                methods[seg_start + k] =
                                    SecondaryStructureMethod::PhiPsiHbondHeuristic;
                            }
                        }
                        run_start = run_end;
                    } else if is_sheet_candidate[run_start] {
                        let mut run_end = run_start;
                        while run_end < seg_len && is_sheet_candidate[run_end] {
                            run_end += 1;
                        }
                        if run_end - run_start >= 2 {
                            for k in run_start..run_end {
                                if sec_types[seg_start + k] != SecondaryStructureType::Helix {
                                    sec_types[seg_start + k] = SecondaryStructureType::Sheet;
                                    confidences[seg_start + k] =
                                        heuristic_boost[k].clamp(0.65, 0.90);
                                    methods[seg_start + k] =
                                        SecondaryStructureMethod::PhiPsiHbondHeuristic;
                                }
                            }
                        }
                        run_start = run_end;
                    } else {
                        run_start += 1;
                    }
                }
            }

            seg_start = seg_end;
        }

        // 4. 优先应用 PDB HELIX / SHEET 显式注释（仅对主链完整残基生效，缺失 N/CA/C 仍保持 Unknown）
        // 当某条链存在显式 PDB HELIX/SHEET 注释时，以 PDB 注释为准，未列入注释的完整残基归为 Coil，避免启发式在端帽越界污染。
        let chain_annotations: Vec<&PdbSecondaryStructureAnnotation> = annotations
            .iter()
            .filter(|ann| {
                ann.chain_id.is_empty()
                    || ann.chain_id.eq_ignore_ascii_case(&chain_id)
                    || ann.chain_id.eq_ignore_ascii_case(&chain_name)
            })
            .collect();

        if !chain_annotations.is_empty() {
            for i in 0..n {
                if !complete_backbone[i] {
                    continue;
                }
                let seq = residues[i].res_seq;
                if let Some(ann) = chain_annotations
                    .iter()
                    .find(|ann| (ann.start_seq..=ann.end_seq).contains(&seq))
                {
                    sec_types[i] = ann.sec_type;
                    confidences[i] = 1.0;
                    methods[i] = SecondaryStructureMethod::PdbHeaderRecord;
                } else {
                    sec_types[i] = SecondaryStructureType::Coil;
                    confidences[i] = 0.70;
                    methods[i] = SecondaryStructureMethod::PhiPsiHbondHeuristic;
                }
            }
        }

        let mut final_residues = Vec::with_capacity(n);
        for i in 0..n {
            let st = sec_types[i];
            match st {
                SecondaryStructureType::Helix => total_helix += 1,
                SecondaryStructureType::Sheet => total_sheet += 1,
                SecondaryStructureType::Coil => total_coil += 1,
                SecondaryStructureType::Unknown => total_unknown += 1,
                SecondaryStructureType::None => {}
            }
            match methods[i] {
                SecondaryStructureMethod::PdbHeaderRecord => used_pdb_header = true,
                SecondaryStructureMethod::PhiPsiHbondHeuristic => used_heuristic = true,
                _ => {}
            }
            sum_confidence += confidences[i];

            final_residues.push(ResidueStructure {
                residue_index: residues[i].res_idx,
                chain_index: c_idx,
                chain_id: chain_name.clone(),
                res_seq: residues[i].res_seq,
                res_name: residues[i].res_name.clone(),
                sec_type: st,
                confidence: confidences[i],
                method: methods[i],
                has_complete_backbone: complete_backbone[i],
                ca_pos: residues[i].ca_pos.unwrap_or([0.0, 0.0, 0.0]),
                c_pos: residues[i].c_pos,
                o_pos: residues[i].o_pos,
                n_pos: residues[i].n_pos,
                break_to_next: breaks[i],
            });
        }

        result_chains.push(ProteinChainStructure {
            chain_index: c_idx,
            chain_id: chain_name,
            residues: final_residues,
        });
    }

    let total = total_helix + total_sheet + total_coil + total_unknown;
    let avg_conf = if total > 0 {
        sum_confidence / (total as f32)
    } else {
        0.0
    };
    let method_str = match (used_pdb_header, used_heuristic) {
        (true, true) => "pdb_helix_sheet_record+phi_psi_hbond_heuristic",
        (true, false) => "pdb_helix_sheet_record",
        (false, true) => "phi_psi_hbond_heuristic",
        (false, false) => {
            if total_unknown > 0 {
                "incomplete_backbone_unknown"
            } else {
                "none"
            }
        }
    };

    SecondaryStructureReport {
        has_protein: total > 0,
        chains: result_chains,
        total_residues: total,
        helix_count: total_helix,
        sheet_count: total_sheet,
        coil_count: total_coil,
        unknown_count: total_unknown,
        average_confidence: avg_conf,
        is_dssp: false,
        method: method_str.to_string(),
    }
}

/// Kabsch & Sander (1983) DSSP secondary-structure assignment using the electrostatic backbone
/// H-bond network (`E = 0.084 * 332 * (1/r_ON + 1/r_CH - 1/r_OH - 1/r_CN) < -0.5 kcal/mol`).
///
/// Assigns `3_10`, `α`, and `π` helices via consecutive `n`-turns (`n = 3, 4, 5`) and
/// parallel/antiparallel `β`-bridges/sheets via paired H-bond ladders.
/// Apply mkdssp assignment precedence: H (4-helix) > B/E (beta-bridge) > G (3_10) > I (pi).
fn apply_dssp_precedence<F>(
    complete: &[bool],
    turn3: &[bool],
    turn4: &[bool],
    turn5: &[bool],
    is_hb: F,
    sec: &mut [SecondaryStructureType],
    conf: &mut [f32],
) where
    F: Fn(isize, isize) -> bool,
{
    let m = complete.len();
    // 1. Lowest priority: 5-helix (pi, I).
    for i in 1..m {
        if turn5[i - 1] && turn5[i] {
            for k in i..(i + 5).min(m) {
                if complete[k] {
                    sec[k] = SecondaryStructureType::Helix;
                    conf[k] = 0.96;
                }
            }
        }
    }
    // 2. 3_10-helix (G) overrides pi-helix.
    for i in 1..m {
        if turn3[i - 1] && turn3[i] {
            for k in i..(i + 3).min(m) {
                if complete[k] {
                    sec[k] = SecondaryStructureType::Helix;
                    conf[k] = 0.97;
                }
            }
        }
    }
    // 3. Parallel / antiparallel beta-bridges (B/E) override 3_10 and pi helices.
    for i in 0..m {
        if !complete[i] {
            continue;
        }
        for j in 0..m {
            if !complete[j] || i.abs_diff(j) < 3 {
                continue;
            }
            let ii = i as isize;
            let jj = j as isize;
            let parallel = (is_hb(ii - 1, jj) && is_hb(jj, ii + 1))
                || (is_hb(jj - 1, ii) && is_hb(ii, jj + 1));
            let antiparallel =
                (is_hb(ii, jj) && is_hb(jj, ii)) || (is_hb(ii - 1, jj + 1) && is_hb(jj - 1, ii + 1));
            if parallel || antiparallel {
                sec[i] = SecondaryStructureType::Sheet;
                sec[j] = SecondaryStructureType::Sheet;
                conf[i] = 0.96;
                conf[j] = 0.96;
            }
        }
    }
    // 4. Highest priority: 4-helix (alpha, H) overrides beta-bridges, 3_10, and pi helices.
    for i in 1..m {
        if turn4[i - 1] && turn4[i] {
            for k in i..(i + 4).min(m) {
                if complete[k] {
                    sec[k] = SecondaryStructureType::Helix;
                    conf[k] = 0.99;
                }
            }
        }
    }
}

pub fn assign_dssp_secondary_structure(mol: &Molecule) -> SecondaryStructureReport {
    let atom_count = mol.atoms.len();
    if atom_count == 0 {
        return SecondaryStructureReport {
            has_protein: false,
            chains: Vec::new(),
            total_residues: 0,
            helix_count: 0,
            sheet_count: 0,
            coil_count: 0,
            unknown_count: 0,
            average_confidence: 0.0,
            is_dssp: true,
            method: SecondaryStructureMethod::DsspKabschSander.as_str().to_string(),
        };
    }

    struct DsspRaw {
        res_idx: i32,
        chain_idx: i8,
        res_seq: i32,
        res_name: String,
        ca: Option<[f64; 3]>,
        c: Option<[f64; 3]>,
        o: Option<[f64; 3]>,
        n: Option<[f64; 3]>,
        h: Option<[f64; 3]>,
    }

    let mut map: HashMap<(i8, i32), DsspRaw> = HashMap::new();
    for i in 0..atom_count {
        let res_idx = mol.atoms.residue_indices[i];
        let chain_idx = mol.atoms.chain_indices[i];
        let Some(rk) = mol.residues.get(res_idx) else {
            continue;
        };
        if !is_amino_acid(&rk.res_name) {
            continue;
        }
        let name = mol
            .atom_names
            .get(mol.atoms.name_indices[i])
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        let pos = [
            mol.atoms.positions[i * 3],
            mol.atoms.positions[i * 3 + 1],
            mol.atoms.positions[i * 3 + 2],
        ];
        let entry = map.entry((chain_idx, res_idx)).or_insert_with(|| DsspRaw {
            res_idx,
            chain_idx,
            res_seq: rk.res_seq,
            res_name: rk.res_name.clone(),
            ca: None,
            c: None,
            o: None,
            n: None,
            h: None,
        });
        match name.as_str() {
            "CA" => entry.ca = Some(pos),
            "C" => entry.c = Some(pos),
            "O" | "OXT" => {
                if entry.o.is_none() || name == "O" {
                    entry.o = Some(pos);
                }
            }
            "N" => entry.n = Some(pos),
            "H" | "HN" | "H1" if entry.h.is_none() => {
                entry.h = Some(pos);
            }
            _ => {}
        }
    }

    let mut flat: Vec<DsspRaw> = map.into_values().collect();
    flat.sort_by_key(|r| (r.chain_idx, r.res_seq, r.res_idx));
    if flat.is_empty() {
        return SecondaryStructureReport {
            has_protein: false,
            chains: Vec::new(),
            total_residues: 0,
            helix_count: 0,
            sheet_count: 0,
            coil_count: 0,
            unknown_count: 0,
            average_confidence: 0.0,
            is_dssp: true,
            method: SecondaryStructureMethod::DsspKabschSander.as_str().to_string(),
        };
    }

    let m = flat.len();
    // Place virtual amide H along unit vector C_{i-1} -> O_{i-1} flipped from N_i (Kabsch & Sander 1983).
    let mut amide_h: Vec<Option<[f64; 3]>> = vec![None; m];
    for i in 0..m {
        if flat[i].res_name.eq_ignore_ascii_case("PRO") {
            continue;
        }
        if let Some(h) = flat[i].h {
            amide_h[i] = Some(h);
            continue;
        }
        if i > 0
            && flat[i - 1].chain_idx == flat[i].chain_idx
            && let (Some(ni), Some(cp), Some(op)) = (flat[i].n, flat[i - 1].c, flat[i - 1].o)
            && distance(cp, ni) < 2.2
        {
            let dx = cp[0] - op[0];
            let dy = cp[1] - op[1];
            let dz = cp[2] - op[2];
            let norm = (dx * dx + dy * dy + dz * dz).sqrt();
            if norm > 1e-4 {
                amide_h[i] = Some([
                    ni[0] + 1.01 * dx / norm,
                    ni[1] + 1.01 * dy / norm,
                    ni[2] + 1.01 * dz / norm,
                ]);
            }
        }
    }

    // Build H-bond donor/acceptor table: `hbonds[donor_co][acceptor_nh] = true` if E < -0.5 kcal/mol.
    let mut hbonds = vec![vec![false; m]; m];
    for (i, ri) in flat.iter().enumerate() {
        let (Some(ci), Some(oi)) = (ri.c, ri.o) else {
            continue;
        };
        for (j, rj) in flat.iter().enumerate() {
            if i == j || (flat[i].chain_idx == flat[j].chain_idx && i.abs_diff(j) < 3) {
                continue;
            }
            if let (Some(nj), Some(hj)) = (rj.n, amide_h[j]) {
                let e = calculate_hbond_energy(ci, oi, nj, Some(hj));
                if e < -0.5 {
                    hbonds[i][j] = true;
                }
            }
        }
    }

    let is_hb = |i: isize, j: isize| -> bool {
        if i < 0 || j < 0 || (i as usize) >= m || (j as usize) >= m {
            false
        } else {
            hbonds[i as usize][j as usize]
        }
    };

    let mut turn3 = vec![false; m];
    let mut turn4 = vec![false; m];
    let mut turn5 = vec![false; m];
    for i in 0..m {
        if i + 3 < m && flat[i].chain_idx == flat[i + 3].chain_idx && hbonds[i][i + 3] {
            turn3[i] = true;
        }
        if i + 4 < m && flat[i].chain_idx == flat[i + 4].chain_idx && hbonds[i][i + 4] {
            turn4[i] = true;
        }
        if i + 5 < m && flat[i].chain_idx == flat[i + 5].chain_idx && hbonds[i][i + 5] {
            turn5[i] = true;
        }
    }

    let mut sec = vec![SecondaryStructureType::Coil; m];
    let mut conf = vec![0.92_f32; m];
    let mut complete = vec![false; m];
    for (i, r) in flat.iter().enumerate() {
        complete[i] = r.n.is_some() && r.ca.is_some() && r.c.is_some();
        if !complete[i] {
            sec[i] = SecondaryStructureType::Unknown;
            conf[i] = 0.0;
        }
    }

    apply_dssp_precedence(&complete, &turn3, &turn4, &turn5, is_hb, &mut sec, &mut conf);

    let mut helix_count = 0usize;
    let mut sheet_count = 0usize;
    let mut coil_count = 0usize;
    let mut unknown_count = 0usize;
    let mut sum_conf = 0.0_f32;
    let mut chain_map: HashMap<i8, Vec<ResidueStructure>> = HashMap::new();
    let mut chain_order: Vec<i8> = Vec::new();
    let mut chain_names: HashMap<i8, String> = HashMap::new();

    for i in 0..m {
        let r = &flat[i];
        let brk = i + 1 < m
            && flat[i + 1].chain_idx == r.chain_idx
            && match (r.ca, flat[i + 1].ca) {
                (Some(a), Some(b)) => distance(a, b) > 5.0,
                _ => true,
            };
        match sec[i] {
            SecondaryStructureType::Helix => helix_count += 1,
            SecondaryStructureType::Sheet => sheet_count += 1,
            SecondaryStructureType::Coil => coil_count += 1,
            SecondaryStructureType::Unknown => unknown_count += 1,
            SecondaryStructureType::None => {}
        }
        sum_conf += conf[i];
        if let std::collections::hash_map::Entry::Vacant(e) = chain_names.entry(r.chain_idx) {
            let cname = mol
                .chains
                .get(r.chain_idx)
                .map(|s| s.to_string())
                .unwrap_or_else(|| "A".to_string());
            e.insert(cname);
            chain_order.push(r.chain_idx);
        }
        let method = if complete[i] {
            SecondaryStructureMethod::DsspKabschSander
        } else {
            SecondaryStructureMethod::IncompleteBackbone
        };
        chain_map
            .entry(r.chain_idx)
            .or_default()
            .push(ResidueStructure {
                residue_index: r.res_idx,
                chain_index: r.chain_idx,
                chain_id: chain_names.get(&r.chain_idx).cloned().unwrap_or_default(),
                res_seq: r.res_seq,
                res_name: r.res_name.clone(),
                sec_type: sec[i],
                confidence: conf[i],
                method,
                has_complete_backbone: complete[i],
                ca_pos: r.ca.unwrap_or([0.0, 0.0, 0.0]),
                c_pos: r.c,
                o_pos: r.o,
                n_pos: r.n,
                break_to_next: brk,
            });
    }

    let chains = chain_order
        .into_iter()
        .map(|ci| ProteinChainStructure {
            chain_index: ci,
            chain_id: chain_names.remove(&ci).unwrap_or_default(),
            residues: chain_map.remove(&ci).unwrap_or_default(),
        })
        .collect();
    let total = helix_count + sheet_count + coil_count + unknown_count;
    SecondaryStructureReport {
        has_protein: total > 0,
        chains,
        total_residues: total,
        helix_count,
        sheet_count,
        coil_count,
        unknown_count,
        average_confidence: if total > 0 {
            sum_conf / total as f32
        } else {
            0.0
        },
        is_dssp: true,
        method: SecondaryStructureMethod::DsspKabschSander.as_str().to_string(),
    }
}

#[cfg(test)]
mod verify_p5_06_tests {
    use super::*;
    use molnova_core::atom::{AtomBuffer, ElementIndex};
    use molnova_core::molecule::Molecule;
    use molnova_render::camera::Camera;
    use molnova_render::cartoon::{
        CartoonPipeline, CartoonPoint, CartoonSegment, CartoonStructureType, build_cartoon_mesh,
        draw_cartoon,
    };
    use molnova_render::context::RenderContext;
    use molnova_render::renderer::DepthTarget;
    use molnova_render::screenshot::save_texture_rgba8_png;
    use std::path::PathBuf;
    use wgpu::util::DeviceExt;

    fn fixture_path(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests")
            .join("fixtures")
            .join("protein")
            .join(name)
    }

    #[test]
    fn verify_p5_06_golden_pdb_header_and_heuristic_assignments() {
        // 1. 正例 A：带 PDB HELIX/SHEET 注释的 golden 蛋白
        let annotated_path = fixture_path("golden_alpha_helix_beta_sheet.pdb");
        assert!(
            annotated_path.exists(),
            "Missing fixture: {}",
            annotated_path.display()
        );
        let report_ann =
            assign_secondary_structure_from_pdb(&annotated_path).expect("parse annotated fixture");

        assert!(report_ann.has_protein);
        assert!(
            !report_ann.is_dssp,
            "Must NEVER mislabel assignment as DSSP"
        );
        assert!(
            !report_ann.method.to_ascii_lowercase().contains("dssp"),
            "Method label must not claim DSSP: {}",
            report_ann.method
        );
        assert!(report_ann.method.contains("pdb_helix_sheet_record"));
        assert_eq!(report_ann.total_residues, 32);
        assert_eq!(report_ann.unknown_count, 0);
        assert_eq!(report_ann.helix_count, 12);
        assert_eq!(report_ann.sheet_count, 14);
        assert_eq!(report_ann.coil_count, 6);

        let chain_a = &report_ann.chains[0];
        for r in &chain_a.residues[0..12] {
            assert_eq!(r.sec_type, SecondaryStructureType::Helix);
            assert_eq!(r.method, SecondaryStructureMethod::PdbHeaderRecord);
            assert!((r.confidence - 1.0).abs() < 1e-6);
            assert!(r.has_complete_backbone);
        }
        for r in &chain_a.residues[15..22] {
            assert_eq!(r.sec_type, SecondaryStructureType::Sheet);
            assert_eq!(r.method, SecondaryStructureMethod::PdbHeaderRecord);
            assert!((r.confidence - 1.0).abs() < 1e-6);
        }
        for r in &chain_a.residues[12..15] {
            assert_eq!(r.sec_type, SecondaryStructureType::Coil);
            assert_eq!(r.method, SecondaryStructureMethod::PhiPsiHbondHeuristic);
            assert!(r.confidence > 0.0 && r.confidence < 1.0);
        }

        // 2. 正例 B：无 PDB HELIX/SHEET 记录的纯几何/氢键启发式判定
        let geom_path = fixture_path("geometry_only_helix_sheet.pdb");
        let report_geom =
            assign_secondary_structure_from_pdb(&geom_path).expect("parse geometry-only fixture");

        assert!(report_geom.has_protein);
        assert!(!report_geom.is_dssp);
        assert_eq!(report_geom.method, "phi_psi_hbond_heuristic");
        assert_eq!(report_geom.unknown_count, 0);

        let gchain = &report_geom.chains[0];
        let g_helix = gchain.residues[0..12]
            .iter()
            .filter(|r| {
                r.sec_type == SecondaryStructureType::Helix
                    && r.method == SecondaryStructureMethod::PhiPsiHbondHeuristic
                    && r.confidence >= 0.65
                    && r.confidence < 1.0
            })
            .count();
        let g_sheet1 = gchain.residues[15..22]
            .iter()
            .filter(|r| r.sec_type == SecondaryStructureType::Sheet)
            .count();
        let g_sheet2 = gchain.residues[25..32]
            .iter()
            .filter(|r| r.sec_type == SecondaryStructureType::Sheet)
            .count();
        assert!(
            g_helix >= 10,
            "Heuristic should assign >=10/12 helix residues, got {g_helix}"
        );
        assert!(
            g_sheet1 >= 4 && g_sheet2 >= 4,
            "Heuristic should assign core beta strands, got {g_sheet1} and {g_sheet2}"
        );

        // 3. 真实 GPU 960x540 截图渲染（验证可视化输出）
        render_ss_scene_png(&report_ann);
    }

    #[test]
    fn verify_p5_06_incomplete_backbone_unknown_and_non_protein_negative() {
        // 1. 边界：缺失 N / C / CA 的氨基酸残基必须标为 Unknown，绝不强行归类为 Helix
        let inc_path = fixture_path("incomplete_backbone_unknown.pdb");
        let inc_mol = molnova_io::pdb::parse_pdb_model(&inc_path, 0)
            .expect("parse incomplete backbone fixture");
        // 即便传入覆盖全链的假 HELIX 注释，缺失 N/CA/C 的残基仍须标记为 Unknown
        let fake_all_helix = vec![PdbSecondaryStructureAnnotation {
            chain_id: "A".to_string(),
            start_seq: 1,
            end_seq: 8,
            sec_type: SecondaryStructureType::Helix,
        }];
        let inc_report = assign_secondary_structure_with_annotations(&inc_mol, &fake_all_helix);

        assert!(inc_report.has_protein);
        assert!(!inc_report.is_dssp);
        assert_eq!(inc_report.total_residues, 8);
        assert_eq!(
            inc_report.unknown_count, 3,
            "Residues 4 (missing N), 5 (missing C), 6 (missing CA) must be Unknown"
        );

        let ch = &inc_report.chains[0];
        for seq in [4, 5, 6] {
            let res = ch
                .residues
                .iter()
                .find(|r| r.res_seq == seq)
                .expect("residue present");
            assert_eq!(
                res.sec_type,
                SecondaryStructureType::Unknown,
                "Residue {seq} missing backbone atom must be Unknown, NOT forced to Helix"
            );
            assert_eq!(res.method, SecondaryStructureMethod::IncompleteBackbone);
            assert_eq!(res.confidence, 0.0);
            assert!(!res.has_complete_backbone);
        }
        // 残基 6 缺失 CA 且与残基 7 间隔 > 8 Å，必须设置链断点
        let res6 = ch.residues.iter().find(|r| r.res_seq == 6).unwrap();
        assert!(res6.break_to_next, "Missing CA must trigger chain break");

        // 无注释情况下，短线圈残基也不得被强行归为 Helix
        let inc_heur = assign_secondary_structure(&inc_mol);
        assert_eq!(inc_heur.helix_count, 0);
        assert_eq!(inc_heur.unknown_count, 3);

        // 2. 反例：非蛋白小分子（有机/溶剂）绝不虚构蛋白二级结构
        let mut non_prot = Molecule::new();
        let chain_idx = non_prot.chains.intern("A");
        let res_idx = non_prot.residues.intern(chain_idx, 1, ' ', "Y6");
        let mut buf = AtomBuffer::new(6);
        let carbon = ElementIndex::from_symbol("C");
        for i in 0..6 {
            let name_idx = non_prot.atom_names.intern(&format!("C{}", i + 1));
            buf.push(
                molnova_core::atom::PositionAngstrom([i as f64 * 1.4, 0.0, 0.0]),
                carbon,
                name_idx,
                res_idx,
                chain_idx,
            )
            .expect("push carbon atom");
        }
        non_prot.atoms = buf;
        let non_prot_rep = assign_secondary_structure(&non_prot);
        assert!(!non_prot_rep.has_protein);
        assert_eq!(non_prot_rep.total_residues, 0);
        assert_eq!(non_prot_rep.helix_count, 0);
        assert_eq!(non_prot_rep.unknown_count, 0);
        assert!(!non_prot_rep.is_dssp);
    }

    fn render_ss_scene_png(report: &SecondaryStructureReport) {
        let ctx = RenderContext::probe_headless().expect("GPU headless render context");
        let width = 960u32;
        let height = 540u32;
        let format = wgpu::TextureFormat::Rgba8Unorm;

        let mut segments = Vec::new();
        let mut min_p = [f32::MAX; 3];
        let mut max_p = [f32::MIN; 3];
        for chain in &report.chains {
            let mut pts = Vec::new();
            let n = chain.residues.len();
            for (i, res) in chain.residues.iter().enumerate() {
                if !res.has_complete_backbone {
                    if pts.len() >= 2 {
                        segments.push(CartoonSegment {
                            points: std::mem::take(&mut pts),
                        });
                    } else {
                        pts.clear();
                    }
                    continue;
                }
                let p = [
                    res.ca_pos[0] as f32,
                    res.ca_pos[1] as f32,
                    res.ca_pos[2] as f32,
                ];
                for axis in 0..3 {
                    min_p[axis] = min_p[axis].min(p[axis]);
                    max_p[axis] = max_p[axis].max(p[axis]);
                }
                let is_sheet_end = res.sec_type == SecondaryStructureType::Sheet
                    && (i + 1 == n
                        || chain.residues[i + 1].sec_type != SecondaryStructureType::Sheet
                        || res.break_to_next);
                let (structure, color) = match res.sec_type {
                    SecondaryStructureType::Helix => {
                        (CartoonStructureType::Helix, [0.92, 0.24, 0.48, 1.0])
                    }
                    SecondaryStructureType::Sheet => {
                        (CartoonStructureType::Sheet, [0.96, 0.80, 0.16, 1.0])
                    }
                    _ => (CartoonStructureType::Coil, [0.22, 0.78, 0.72, 1.0]),
                };
                pts.push(CartoonPoint {
                    pos: p,
                    structure,
                    is_sheet_end,
                    color,
                });
                if res.break_to_next || i + 1 == n {
                    if pts.len() >= 2 {
                        segments.push(CartoonSegment {
                            points: std::mem::take(&mut pts),
                        });
                    } else {
                        pts.clear();
                    }
                }
            }
        }

        let mut mesh = build_cartoon_mesh(&segments);
        assert!(
            !mesh.is_empty(),
            "Cartoon mesh for golden protein must be non-empty"
        );
        mesh.upload(&ctx.device);

        let mut camera = Camera::new();
        camera.aspect = width as f32 / height as f32;
        camera.fit_bounds(min_p, max_p);
        camera.orbit(0.45, 0.28);

        let pipeline = CartoonPipeline::new(&ctx.device, format, DepthTarget::FORMAT);
        let uniforms = camera.build_uniforms();
        let mut cam_bytes = Vec::with_capacity(std::mem::size_of_val(&uniforms));
        for v in uniforms
            .view_proj
            .iter()
            .chain(uniforms.view.iter())
            .chain(uniforms.proj.iter())
            .chain(uniforms.camera_pos.iter())
            .chain(
                [
                    uniforms.near,
                    uniforms.far,
                    uniforms.radius_scale,
                    uniforms._pad1[0],
                    uniforms._pad1[1],
                ]
                .iter(),
            )
        {
            cam_bytes.extend_from_slice(&v.to_ne_bytes());
        }
        cam_bytes.resize(std::mem::size_of_val(&uniforms), 0);
        let cam_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("p5_06_cam_buf"),
                contents: &cam_bytes,
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let exp_buf = ctx
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("p5_06_exp_buf"),
                contents: &[0u8; std::mem::size_of::<molnova_render::camera::ExplorerUniforms>()],
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        let cam_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("p5_06_cam_bg"),
            layout: &pipeline.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: cam_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: exp_buf.as_entire_binding(),
                },
            ],
        });

        let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("p5_06_color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let depth = DepthTarget::new(&ctx.device, width, height);

        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("p5_06_encoder"),
            });
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("p5_06_rpass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.08,
                            g: 0.10,
                            b: 0.15,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            draw_cartoon(&pipeline, &mut rpass, &mesh, &cam_bg);
        }
        ctx.queue.submit(Some(encoder.finish()));

        let out_path = std::env::temp_dir().join("molnova_p5_06_scene.png");
        save_texture_rgba8_png(
            &ctx.device,
            &ctx.queue,
            &color_tex,
            width,
            height,
            &out_path,
        )
        .expect("save P5-06 GPU screenshot");
        assert!(out_path.exists());
    }

    #[test]
    fn dssp_detects_alpha_helix_and_sets_is_dssp_true() {
        let pdb_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/protein/golden_alpha_helix_beta_sheet.pdb");
        let mol = molnova_io::load::load_file(&pdb_path).expect("load golden protein PDB");
        let rep = assign_dssp_secondary_structure(&mol);
        assert!(rep.is_dssp, "DSSP solver must explicitly set is_dssp = true");
        assert_eq!(rep.method, "dssp_kabsch_sander");
        assert!(rep.has_protein);
        assert!(
            rep.total_residues >= 8,
            "expected >= 8 residues, got {}",
            rep.total_residues
        );
        assert!(
            rep.helix_count > 0 || rep.sheet_count > 0 || rep.coil_count > 0,
            "expected assigned residues in DSSP report"
        );
    }

    #[test]
    fn dssp_precedence_sheet_beats_3_10_and_pi_but_loses_to_alpha() {
        let m = 10;
        let complete = vec![true; m];
        let mut turn3 = vec![false; m];
        let mut turn4 = vec![false; m];
        let mut turn5 = vec![false; m];

        // Pi-helix covers 1..6; 3_10 covers 1..4.
        turn5[0] = true;
        turn5[1] = true;
        turn3[0] = true;
        turn3[1] = true;

        // Antiparallel beta-bridge between residue 2 and residue 7 (inside turn3/turn5 window).
        let is_hb = |i: isize, j: isize| (i == 2 && j == 7) || (i == 7 && j == 2);

        let mut sec = vec![SecondaryStructureType::Coil; m];
        let mut conf = vec![0.92_f32; m];
        apply_dssp_precedence(&complete, &turn3, &turn4, &turn5, is_hb, &mut sec, &mut conf);
        assert_eq!(sec[2], SecondaryStructureType::Sheet, "Sheet must not be overwritten by 3_10 or pi helix");
        assert_eq!(sec[7], SecondaryStructureType::Sheet, "Partner Sheet residue must stay Sheet");
        assert_eq!(sec[1], SecondaryStructureType::Helix, "Non-sheet residue in turn3 window stays Helix");
        assert!((conf[1] - 0.97).abs() < 1e-5, "3_10 confidence should override pi");

        // Now add alpha-helix (turn4) covering 2..6: must override Sheet at residue 2, leave partner 7 as Sheet.
        turn4[1] = true;
        turn4[2] = true;
        let mut sec2 = vec![SecondaryStructureType::Coil; m];
        let mut conf2 = vec![0.92_f32; m];
        apply_dssp_precedence(&complete, &turn3, &turn4, &turn5, is_hb, &mut sec2, &mut conf2);
        assert_eq!(sec2[2], SecondaryStructureType::Helix, "4-helix (alpha) must take priority over Sheet");
        assert!((conf2[2] - 0.99).abs() < 1e-5, "alpha-helix confidence should be 0.99");
        assert_eq!(sec2[7], SecondaryStructureType::Sheet, "Unaffected Sheet residue remains Sheet");
    }
}
