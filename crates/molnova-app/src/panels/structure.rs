//! Structure Tree — 虚拟化多链分子结构树面板（F4-01 / P3-06 契约）
//!
//! - 严格按 `chain -> residue -> atoms` 组织，跨链同残基序号 (resid) 显示为独立条目
//! - 虚拟滚动与页窗口限流（10M / 100M 级体系只构建当前页窗口，绝不展开千万级节点）
//! - 支持搜索筛选、持久化折叠状态、与 3D SelectionSet 高亮联动

use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use std::collections::{BTreeMap, HashSet};

/// 单页最大构建行数硬上限，防止超大规模体系 UI 卡死
pub const MAX_VIRTUAL_TREE_ROWS: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeRow {
    Chain {
        name: String,
        residue_count: usize,
    },
    Residue {
        res_idx: usize,
        chain_name: String,
        name: String,
        res_seq: i32,
        atom_start: usize,
        atom_end: usize,
    },
    Atom {
        atom_id: usize,
        label: String,
    },
}

/// 虚拟分页窗口（适用于 10M / 100M 级流式大体系零分配滚动）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VirtualPageWindow {
    pub total_items: u64,
    pub page_offset: u64,
    pub page_size: usize,
    pub visible_indices: Vec<u64>,
    pub has_more: bool,
}

#[derive(Debug)]
pub struct StructureTree {
    pub search_query: String,
    pub collapsed_chains: HashSet<String>,
    pub expanded_residues: HashSet<usize>,
    pub page_size: usize,
    pub page_offset: u64,
    pub last_rendered_rows: usize,
    pub warning_message: Option<String>,
    pub tree_height: f32,
}

impl Default for StructureTree {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            collapsed_chains: HashSet::new(),
            expanded_residues: HashSet::new(),
            page_size: 64,
            page_offset: 0,
            last_rendered_rows: 0,
            warning_message: None,
            tree_height: 320.0,
        }
    }
}

impl StructureTree {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn toggle_chain(&mut self, chain: &str) {
        if self.collapsed_chains.contains(chain) {
            self.collapsed_chains.remove(chain);
        } else {
            self.collapsed_chains.insert(chain.to_string());
        }
    }

    pub fn toggle_residue(&mut self, res_idx: usize) {
        if self.expanded_residues.contains(&res_idx) {
            self.expanded_residues.remove(&res_idx);
        } else {
            self.expanded_residues.insert(res_idx);
        }
    }

    /// 计算超大规模（如 10M / 100M 原子）体系的 O(page_size) 虚拟滚动窗口，绝不展开全量节点
    pub fn compute_virtual_page(&self, total_items: u64, offset: u64) -> VirtualPageWindow {
        let cap = self.page_size.clamp(1, MAX_VIRTUAL_TREE_ROWS);
        let start = offset.min(total_items);
        let end = start.saturating_add(cap as u64).min(total_items);
        let visible_indices: Vec<u64> = (start..end).collect();
        VirtualPageWindow {
            total_items,
            page_offset: start,
            page_size: cap,
            visible_indices,
            has_more: end < total_items,
        }
    }

    /// 增量计算当前可见行索引（支持多链区分跨 chain 同 resid，无 residue 时降级为分页原子列表）
    pub fn build_virtual_rows(&mut self, mol: Option<&Molecule>) -> Vec<TreeRow> {
        self.warning_message = None;
        let Some(mol) = mol else {
            return Vec::new();
        };
        let n_atoms = mol.atoms.len();
        if n_atoms == 0 {
            return Vec::new();
        }

        let query = self.search_query.trim().to_ascii_lowercase();
        let mut rows = Vec::new();

        if mol.residues.is_empty() {
            self.warning_message =
                Some("No residue metadata; showing flat virtualized atom list.".to_string());
            let limit = n_atoms.min(self.page_size * 4);
            for i in 0..limit {
                let el = mol.atoms.elements[i].element().symbol;
                let name = mol
                    .atoms
                    .name_indices
                    .get(i)
                    .and_then(|&ni| mol.atom_names.get(ni))
                    .filter(|s| !s.is_empty())
                    .unwrap_or("N/A");
                let label = format!("#{i} {name} ({el})");
                if query.is_empty() || label.to_ascii_lowercase().contains(&query) {
                    rows.push(TreeRow::Atom { atom_id: i, label });
                }
                if rows.len() >= self.page_size * 2 {
                    break;
                }
            }
            return rows;
        }

        // 预先 O(N) 统计每个残基的真实起止 AtomId（彻底修复全部显示 [0..0] 的缺陷）
        let n_res = mol.residues.len();
        let mut res_ranges: Vec<(usize, usize, usize)> = vec![(usize::MAX, 0, 0); n_res];
        for (atom_id, &ri) in mol.atoms.residue_indices.iter().enumerate() {
            if ri >= 0 && (ri as usize) < n_res {
                let entry = &mut res_ranges[ri as usize];
                if atom_id < entry.0 {
                    entry.0 = atom_id;
                }
                if atom_id > entry.1 {
                    entry.1 = atom_id;
                }
                entry.2 += 1;
            }
        }

        // 按真实 chain_idx 分组全部残基，确保跨链同 resid 显示为严格独立的条目
        let mut chain_groups: BTreeMap<i8, Vec<usize>> = BTreeMap::new();
        for r_idx in 0..n_res {
            if let Some(res) = mol.residues.get(r_idx as i32) {
                chain_groups.entry(res.chain_idx).or_default().push(r_idx);
            }
        }

        'chains: for (chain_idx, res_indices) in chain_groups {
            let chain_name = mol
                .chains
                .get(chain_idx)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if chain_idx < 0 {
                        "N/A".to_string()
                    } else {
                        format!("Chain#{chain_idx}")
                    }
                });

            rows.push(TreeRow::Chain {
                name: chain_name.clone(),
                residue_count: res_indices.len(),
            });
            if rows.len() >= MAX_VIRTUAL_TREE_ROWS {
                break;
            }

            if self.collapsed_chains.contains(&chain_name) {
                continue;
            }

            for r_idx in res_indices {
                let Some(res) = mol.residues.get(r_idx as i32) else {
                    continue;
                };
                let res_label = format!("{chain_name}:{} {}", res.res_name, res.res_seq);
                if !query.is_empty() && !res_label.to_ascii_lowercase().contains(&query) {
                    continue;
                }
                let (a_start, a_end, a_cnt) = res_ranges[r_idx];
                let (s, e) = if a_cnt > 0 { (a_start, a_end) } else { (0, 0) };
                rows.push(TreeRow::Residue {
                    res_idx: r_idx,
                    chain_name: chain_name.clone(),
                    name: res.res_name.clone(),
                    res_seq: res.res_seq,
                    atom_start: s,
                    atom_end: e,
                });
                if rows.len() >= MAX_VIRTUAL_TREE_ROWS {
                    break 'chains;
                }

                if self.expanded_residues.contains(&r_idx) {
                    let target_ri = r_idx as i32;
                    let mut pushed = 0usize;
                    for (a_id, &ri) in mol.atoms.residue_indices.iter().enumerate() {
                        if ri == target_ri {
                            let el = mol.atoms.elements[a_id].element().symbol;
                            let name = mol
                                .atoms
                                .name_indices
                                .get(a_id)
                                .and_then(|&ni| mol.atom_names.get(ni))
                                .filter(|s| !s.is_empty())
                                .unwrap_or("N/A");
                            rows.push(TreeRow::Atom {
                                atom_id: a_id,
                                label: format!("#{a_id} {name} ({el})"),
                            });
                            pushed += 1;
                            if pushed >= self.page_size || rows.len() >= MAX_VIRTUAL_TREE_ROWS {
                                break;
                            }
                        }
                    }
                }

                if rows.len() >= MAX_VIRTUAL_TREE_ROWS {
                    break 'chains;
                }
            }
        }

        rows
    }

    /// 渲染虚拟化结构树 UI（F4-01 / P3-06 契约方法）
    ///
    /// 返回本次点击选中的 AtomId（若有）
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        selection: &mut SelectionSet,
    ) -> Option<usize> {
        let mut clicked_atom = None;

        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("筛选:").weak());
            ui.add(
                egui::TextEdit::singleline(&mut self.search_query)
                    .hint_text("残基名 / 链 / 序号...")
                    .desired_width(ui.available_width()),
            );
        });
        ui.add_space(4.0);

        let rows = self.build_virtual_rows(mol);
        if let Some(warn) = &self.warning_message {
            ui.colored_label(egui::Color32::from_rgb(230, 180, 60), warn);
        }

        let row_height = 20.0;
        let total_rows = rows.len();
        let mut rendered_count = 0usize;

        let dark_mode = ui.visuals().dark_mode;
        egui::ScrollArea::both()
            .id_salt("structure_tree_scroll")
            .max_height(self.tree_height.clamp(100.0, 680.0))
            .auto_shrink([false, false])
            .show_rows(ui, row_height, total_rows, |ui, row_range| {
                for r in &rows[row_range] {
                    rendered_count += 1;
                    match r {
                        TreeRow::Chain {
                            name,
                            residue_count,
                        } => {
                            let collapsed = self.collapsed_chains.contains(name);
                            let icon = if collapsed { ">" } else { "v" };
                            if ui
                                .button(format!("{icon} Chain {name} ({residue_count} res)"))
                                .clicked()
                            {
                                self.toggle_chain(name);
                            }
                        }
                        TreeRow::Residue {
                            res_idx,
                            chain_name,
                            name,
                            res_seq,
                            atom_start,
                            atom_end,
                        } => {
                            let expanded = self.expanded_residues.contains(res_idx);
                            let icon = if expanded { "v" } else { ">" };
                            if ui
                                .selectable_label(
                                    false,
                                    format!(
                                        "  {icon} [{chain_name}] {name} {res_seq} [{}..{}]",
                                        atom_start, atom_end
                                    ),
                                )
                                .clicked()
                            {
                                self.toggle_residue(*res_idx);
                            }
                        }
                        TreeRow::Atom { atom_id, label } => {
                            let is_sel = selection.is_selected(AtomId(*atom_id as u32));
                            if ui
                                .selectable_label(is_sel, format!("    {label}"))
                                .clicked()
                            {
                                selection.select_single(AtomId(*atom_id as u32));
                                clicked_atom = Some(*atom_id);
                            }
                        }
                    }
                }
            });
        crate::theme::draggable_hsplitter(
            ui,
            "structure_tree_hsplit",
            &mut self.tree_height,
            100.0,
            680.0,
            dark_mode,
        );

        self.last_rendered_rows = rendered_count;
        clicked_atom
    }
}
