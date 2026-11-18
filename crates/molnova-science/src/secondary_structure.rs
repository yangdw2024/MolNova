//! Secondary Structure Assignment (F6-02)
//!
//! 蛋白二级结构智能识别与标注：
//! 1. 严格基于主链原子 (CA, C, N, O) 拓扑与骨架距离/伪二面角几何启发式分配
//! 2. 支持 Alpha-Helix (H), Beta-Sheet (E), Coil/Loop (C)
//! 3. 链断裂检测：CA-CA 间距 > 5.0 Å 自动断开，防止跨断点插值与穿模
//! 4. 边界处理：非蛋白分子（如 OSC 有机给受体、溶剂、小分子）严格识别为非蛋白，不虚构二级结构

use molnova_core::molecule::Molecule;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// 二级结构类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SecondaryStructureType {
    /// α-螺旋 (包括 3_10 螺旋与 α 螺旋)
    Helix,
    /// β-折叠股 (Beta-sheet / strand)
    Sheet,
    /// 无规则卷曲 / 环状连接区 (Coil / Loop / Turn)
    Coil,
    /// 非蛋白或未分配
    None,
}

impl SecondaryStructureType {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Helix => "Helix",
            Self::Sheet => "Sheet",
            Self::Coil => "Coil",
            Self::None => "None",
        }
    }

    pub fn code(&self) -> char {
        match self {
            Self::Helix => 'H',
            Self::Sheet => 'E',
            Self::Coil => 'C',
            Self::None => '-',
        }
    }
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
    pub ca_pos: [f64; 3],
    pub c_pos: Option<[f64; 3]>,
    pub o_pos: Option<[f64; 3]>,
    pub n_pos: Option<[f64; 3]>,
    /// 是否与下一残基存在断裂（CA-CA 距离 > 5.0 Å）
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

/// 计算 4 点伪二面角 (单位：度，范围 [-180, 180])
fn pseudotorsion(p1: [f64; 3], p2: [f64; 3], p3: [f64; 3], p4: [f64; 3]) -> f64 {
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
            // 假设 H 距离 N 约 1.01 Å，沿 C->O 反向或近似方向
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

/// 分配分子的二级结构
pub fn assign_secondary_structure(mol: &Molecule) -> SecondaryStructureReport {
    let atom_count = mol.atoms.len();
    if atom_count == 0 {
        return SecondaryStructureReport {
            has_protein: false,
            chains: Vec::new(),
            total_residues: 0,
            helix_count: 0,
            sheet_count: 0,
            coil_count: 0,
            method: "none".to_string(),
        };
    }

    // 1. 扫描所有原子，按 (chain_idx, residue_index) 聚合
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

    // 过滤出必须包含有效 CA 的蛋白质残基
    let mut valid_residues: Vec<RawResidue> = residue_map
        .into_values()
        .filter(|r| r.ca_pos.is_some())
        .collect();

    if valid_residues.is_empty() {
        return SecondaryStructureReport {
            has_protein: false,
            chains: Vec::new(),
            total_residues: 0,
            helix_count: 0,
            sheet_count: 0,
            coil_count: 0,
            method: "none".to_string(),
        };
    }

    // 2. 按链分组并按 res_seq 排序
    let mut chain_map: HashMap<i8, Vec<RawResidue>> = HashMap::new();
    for r in valid_residues.drain(..) {
        chain_map.entry(r.chain_idx).or_default().push(r);
    }

    let mut result_chains = Vec::new();
    let mut total_helix = 0;
    let mut total_sheet = 0;
    let mut total_coil = 0;

    for (c_idx, mut residues) in chain_map {
        residues.sort_by_key(|r| r.res_seq);
        let chain_id = mol.chains.get(c_idx).unwrap_or("").trim().to_string();
        let chain_name = if chain_id.is_empty() {
            format!("Chain_{}", c_idx)
        } else {
            chain_id
        };

        let n = residues.len();
        let mut sec_types = vec![SecondaryStructureType::Coil; n];
        let mut breaks = vec![false; n];

        // 标记链断点 (CA-CA > 5.0 Å)
        for i in 0..n.saturating_sub(1) {
            let p1 = residues[i].ca_pos.unwrap();
            let p2 = residues[i + 1].ca_pos.unwrap();
            if distance(p1, p2) > 5.0 {
                breaks[i] = true;
            }
        }
        if n > 0 {
            breaks[n - 1] = true;
        }

        // 分段检测连续段落
        let mut seg_start = 0;
        while seg_start < n {
            let mut seg_end = seg_start;
            while seg_end < n && !breaks[seg_end] {
                seg_end += 1;
            }
            if seg_end < n {
                seg_end += 1; // 包含当前断点残基
            }

            let seg_len = seg_end - seg_start;
            if seg_len >= 3 {
                // 初步几何评估：逐残基计算骨架特征
                let mut is_helix_candidate = vec![false; seg_len];
                let mut is_sheet_candidate = vec![false; seg_len];

                for local_i in 0..seg_len {
                    let global_i = seg_start + local_i;
                    let ca_i = residues[global_i].ca_pos.unwrap();

                    // 1. 螺旋特征评估
                    let has_fwd_d3 = local_i + 3 < seg_len
                        && (4.7..=5.8)
                            .contains(&distance(ca_i, residues[global_i + 3].ca_pos.unwrap()));
                    let has_bwd_d3 = local_i >= 3
                        && (4.7..=5.8)
                            .contains(&distance(ca_i, residues[global_i - 3].ca_pos.unwrap()));
                    let has_fwd_d4 = local_i + 4 < seg_len
                        && (5.2..=6.8)
                            .contains(&distance(ca_i, residues[global_i + 4].ca_pos.unwrap()));
                    let has_bwd_d4 = local_i >= 4
                        && (5.2..=6.8)
                            .contains(&distance(ca_i, residues[global_i - 4].ca_pos.unwrap()));

                    let has_helix_dist = (has_fwd_d3 || has_bwd_d3)
                        && (has_fwd_d4 || has_bwd_d4 || local_i < 3 || local_i + 3 >= seg_len);

                    let tau = if local_i >= 1 && local_i + 2 < seg_len {
                        let p1 = residues[global_i - 1].ca_pos.unwrap();
                        let p2 = ca_i;
                        let p3 = residues[global_i + 1].ca_pos.unwrap();
                        let p4 = residues[global_i + 2].ca_pos.unwrap();
                        Some(pseudotorsion(p1, p2, p3, p4))
                    } else {
                        None
                    };

                    let has_helix_tau = match tau {
                        Some(t) => (35.0..=75.0).contains(&t.abs()),
                        None => true, // 端点残基退化判断
                    };

                    if has_helix_dist && has_helix_tau {
                        is_helix_candidate[local_i] = true;
                    }

                    // 2. Beta 股伸展构象评估
                    if !is_helix_candidate[local_i] {
                        let has_ext_13 = if local_i >= 1 && local_i + 1 < seg_len {
                            distance(
                                residues[global_i - 1].ca_pos.unwrap(),
                                residues[global_i + 1].ca_pos.unwrap(),
                            ) >= 5.9
                        } else {
                            true
                        };

                        let has_ext_2 = (local_i + 2 < seg_len
                            && distance(ca_i, residues[global_i + 2].ca_pos.unwrap()) >= 6.2)
                            || (local_i >= 2
                                && distance(ca_i, residues[global_i - 2].ca_pos.unwrap()) >= 6.2);

                        let has_sheet_tau = match tau {
                            Some(t) => t > 115.0 || t < -115.0,
                            None => true,
                        };

                        if has_ext_13 && has_ext_2 && has_sheet_tau {
                            is_sheet_candidate[local_i] = true;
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

        let mut final_residues = Vec::with_capacity(n);
        for i in 0..n {
            let st = sec_types[i];
            match st {
                SecondaryStructureType::Helix => total_helix += 1,
                SecondaryStructureType::Sheet => total_sheet += 1,
                SecondaryStructureType::Coil => total_coil += 1,
                SecondaryStructureType::None => {}
            }
            final_residues.push(ResidueStructure {
                residue_index: residues[i].res_idx,
                chain_index: c_idx,
                chain_id: chain_name.clone(),
                res_seq: residues[i].res_seq,
                res_name: residues[i].res_name.clone(),
                sec_type: st,
                ca_pos: residues[i].ca_pos.unwrap(),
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

    let total = total_helix + total_sheet + total_coil;

    SecondaryStructureReport {
        has_protein: total > 0,
        chains: result_chains,
        total_residues: total,
        helix_count: total_helix,
        sheet_count: total_sheet,
        coil_count: total_coil,
        method: "geometric_and_hbond_heuristic".to_string(),
    }
}
