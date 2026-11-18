//! Structure Tree — 虚拟化分子结构树面板
//!
//! 满足 F4-01 规范契约：
//! - `StructureTree::ui`
//! - 按 chain -> residue -> atoms 虚拟滚动分页渲染，绝不每帧创建 321,554 个 egui 节点
//! - 支持搜索筛选、持久化折叠状态、与 3D SelectionSet 高亮联动

use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeRow {
    Chain {
        name: String,
        residue_count: usize,
    },
    Residue {
        res_idx: usize,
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

#[derive(Debug)]
pub struct StructureTree {
    pub search_query: String,
    pub collapsed_chains: HashSet<String>,
    pub expanded_residues: HashSet<usize>,
    pub page_size: usize,
    pub last_rendered_rows: usize,
    pub warning_message: Option<String>,
}

impl Default for StructureTree {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            collapsed_chains: HashSet::new(),
            expanded_residues: HashSet::new(),
            page_size: 64,
            last_rendered_rows: 0,
            warning_message: None,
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

    /// 增量计算当前可见行索引（无 residue 数据时安全降级为按原子分页）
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
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| el.to_string());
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

        // 按 chain -> residue -> atoms 增量展开
        let chain_name = if mol.chains.is_empty() {
            "A".to_string()
        } else {
            mol.chains.get(0).unwrap_or("A").to_string()
        };
        rows.push(TreeRow::Chain {
            name: chain_name.clone(),
            residue_count: mol.residues.len(),
        });

        if !self.collapsed_chains.contains(&chain_name) {
            let n_res = mol.residues.len();
            for r_idx in 0..n_res {
                let Some(res) = mol.residues.get(r_idx as i32) else {
                    continue;
                };
                let res_label = format!("{} {}", res.res_name, res.res_seq);
                if !query.is_empty() && !res_label.to_ascii_lowercase().contains(&query) {
                    continue;
                }
                rows.push(TreeRow::Residue {
                    res_idx: r_idx,
                    name: res.res_name.clone(),
                    res_seq: res.res_seq,
                    atom_start: 0,
                    atom_end: 0,
                });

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
                                .map(|s| s.to_string())
                                .unwrap_or_else(|| el.to_string());
                            rows.push(TreeRow::Atom {
                                atom_id: a_id,
                                label: format!("#{a_id} {name} ({el})"),
                            });
                            pushed += 1;
                            if pushed >= self.page_size {
                                break;
                            }
                        }
                    }
                }

                // 防止单帧构建过多行
                if rows.len() >= 2000 {
                    break;
                }
            }
        }

        rows
    }

    /// 渲染虚拟化结构树 UI（F4-01 契约方法）
    ///
    /// 返回本次点击选中的 AtomId（若有）
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        selection: &mut SelectionSet,
    ) -> Option<usize> {
        let mut clicked_atom = None;

        ui.heading("Structure Tree");
        ui.horizontal(|ui| {
            ui.label("Filter:");
            ui.text_edit_singleline(&mut self.search_query);
        });

        let rows = self.build_virtual_rows(mol);
        if let Some(warn) = &self.warning_message {
            ui.colored_label(egui::Color32::from_rgb(230, 180, 60), warn);
        }

        let row_height = 20.0;
        let total_rows = rows.len();
        let mut rendered_count = 0usize;

        egui::ScrollArea::vertical()
            .id_salt("structure_tree_scroll")
            .max_height(320.0)
            .show_rows(ui, row_height, total_rows, |ui, row_range| {
                for r in &rows[row_range] {
                    rendered_count += 1;
                    match r {
                        TreeRow::Chain {
                            name,
                            residue_count,
                        } => {
                            let collapsed = self.collapsed_chains.contains(name);
                            let icon = if collapsed { "▶" } else { "▼" };
                            if ui
                                .button(format!("{icon} Chain {name} ({residue_count} res)"))
                                .clicked()
                            {
                                self.toggle_chain(name);
                            }
                        }
                        TreeRow::Residue {
                            res_idx,
                            name,
                            res_seq,
                            atom_start,
                            atom_end,
                        } => {
                            let expanded = self.expanded_residues.contains(res_idx);
                            let icon = if expanded { "▼" } else { "▶" };
                            if ui
                                .selectable_label(
                                    false,
                                    format!(
                                        "  {icon} {name} {res_seq} [{}..{}]",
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

        self.last_rendered_rows = rendered_count;
        clicked_atom
    }
}
