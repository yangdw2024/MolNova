//! Selection Panel — 元素/残基/链选择、命名选择集、隐藏隔离与可撤销管理（F4-02 / P3-07 契约）
//!
//! - 底层结合 `SelectionStore` (BitVec) 与 `SelectionSet`，集合操作原子数量始终保持可见
//! - 支持全选 / 清空 / 反选 / 按元素 / 按残基 / 保存命名选择集（按稳定 AtomId）
//! - 支持隐藏 / 隔离 / 恢复显示与 Undo / Redo 撤销重做
//! - 大选择集高亮强制预算上限，绝不为每个原子分配独立 UI 对象

use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_core::selection::{DEFAULT_HIGHLIGHT_UI_BUDGET, SelectionSet, SelectionStore};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default)]
pub struct SelectionPanel {
    pub element_input: String,
    pub residue_input: String,
    pub named_set_input: String,
    pub dsl_input: String,
    pub dsl_error: Option<String>,
    pub hidden_atoms: BTreeSet<AtomId>,
    pub named_sets: BTreeMap<String, Vec<AtomId>>,
    pub undo_stack: Vec<(SelectionSet, BTreeSet<AtomId>)>,
    pub redo_stack: Vec<(SelectionSet, BTreeSet<AtomId>)>,
    pub store: Option<SelectionStore>,
}

impl SelectionPanel {
    pub fn new() -> Self {
        Self::default()
    }

    fn push_undo(&mut self, selection: &SelectionSet) {
        self.undo_stack
            .push((selection.clone(), self.hidden_atoms.clone()));
        if self.undo_stack.len() > 64 {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    /// 确保内部 BitVec `SelectionStore` 与当前分子原子数同步
    pub fn ensure_store(&mut self, atom_count: usize) -> &mut SelectionStore {
        let need_new = self
            .store
            .as_ref()
            .is_none_or(|s| s.atom_count() != atom_count);
        if need_new {
            self.store = Some(SelectionStore::new(atom_count));
        }
        self.store.as_mut().unwrap()
    }

    /// 按元素符号选择所有匹配原子，返回匹配数量
    pub fn select_by_element(
        &mut self,
        mol: &Molecule,
        symbol: &str,
        selection: &mut SelectionSet,
    ) -> usize {
        self.push_undo(selection);
        let store = self.ensure_store(mol.atoms.len());
        let count = store.by_element(mol, symbol);
        *selection = store.to_selection_set();
        count
    }

    /// 按残基名选择所有匹配原子，返回匹配数量
    pub fn select_by_residue(
        &mut self,
        mol: &Molecule,
        res_name: &str,
        selection: &mut SelectionSet,
    ) -> usize {
        self.push_undo(selection);
        let store = self.ensure_store(mol.atoms.len());
        let count = store.by_residue(mol, res_name);
        *selection = store.to_selection_set();
        count
    }

    /// 全选
    pub fn select_all(&mut self, mol: &Molecule, selection: &mut SelectionSet) {
        self.push_undo(selection);
        let store = self.ensure_store(mol.atoms.len());
        store.select_all();
        *selection = store.to_selection_set();
    }

    /// 反选
    pub fn invert_selection(&mut self, mol: &Molecule, selection: &mut SelectionSet) {
        self.push_undo(selection);
        let store = self.ensure_store(mol.atoms.len());
        store.sync_from_selection_set(selection);
        store.invert();
        *selection = store.to_selection_set();
    }

    /// 清空选择
    pub fn clear_selection(&mut self, selection: &mut SelectionSet) {
        self.push_undo(selection);
        selection.clear();
        if let Some(store) = self.store.as_mut() {
            store.clear();
        }
    }

    /// 隐藏当前选中原子（非破坏性，AtomId 不变）
    pub fn hide_selected(&mut self, selection: &SelectionSet) {
        self.push_undo(selection);
        for id in selection.iter() {
            self.hidden_atoms.insert(id);
        }
        if let Some(store) = self.store.as_mut() {
            store.sync_from_selection_set(selection);
            store.hide_selected();
        }
    }

    /// 隔离当前选中原子（仅显示选中原子，隐藏其余原子）
    pub fn isolate_selected(&mut self, mol: &Molecule, selection: &SelectionSet) {
        self.push_undo(selection);
        self.hidden_atoms.clear();
        for i in 0..mol.atoms.len() {
            let id = AtomId(i as u32);
            if !selection.is_selected(id) {
                self.hidden_atoms.insert(id);
            }
        }
        let store = self.ensure_store(mol.atoms.len());
        store.sync_from_selection_set(selection);
        store.isolate_selected();
    }

    /// 恢复显示全部隐藏原子（AtomId 与 Molecule 源数据完全不变）
    pub fn unhide_all(&mut self, selection: &SelectionSet) {
        self.push_undo(selection);
        self.hidden_atoms.clear();
        if let Some(store) = self.store.as_mut() {
            store.unhide_all();
        }
    }

    /// 保存当前选择集为命名选择集（按稳定 AtomId 存储）
    pub fn save_named_set(
        &mut self,
        name: &str,
        selection: &SelectionSet,
    ) -> Result<usize, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Named selection set name cannot be empty".to_string());
        }
        let ids: Vec<AtomId> = selection.iter().collect();
        let len = ids.len();
        self.named_sets.insert(trimmed.to_string(), ids);
        if let Some(store) = self.store.as_mut() {
            store.sync_from_selection_set(selection);
            let _ = store.save_named_set(trimmed);
        }
        Ok(len)
    }

    /// 按名称恢复命名选择集
    pub fn load_named_set(&mut self, name: &str, selection: &mut SelectionSet) -> bool {
        let Some(ids) = self.named_sets.get(name.trim()).cloned() else {
            return false;
        };
        self.push_undo(selection);
        selection.clear();
        for id in ids {
            selection.set(id, true);
        }
        if let Some(store) = self.store.as_mut() {
            store.sync_from_selection_set(selection);
        }
        true
    }

    /// 撤销上一步选择/隐藏/隔离操作
    pub fn undo(&mut self, selection: &mut SelectionSet) -> bool {
        if let Some((prev_sel, prev_hidden)) = self.undo_stack.pop() {
            self.redo_stack
                .push((selection.clone(), self.hidden_atoms.clone()));
            *selection = prev_sel;
            self.hidden_atoms = prev_hidden;
            true
        } else {
            false
        }
    }

    /// 重做上一步被撤销的选择/隐藏/隔离操作
    pub fn redo(&mut self, selection: &mut SelectionSet) -> bool {
        if let Some((next_sel, next_hidden)) = self.redo_stack.pop() {
            self.undo_stack
                .push((selection.clone(), self.hidden_atoms.clone()));
            *selection = next_sel;
            self.hidden_atoms = next_hidden;
            true
        } else {
            false
        }
    }

    /// 渲染选择集管理面板（F4-02 / P3-07 契约方法）
    ///
    /// 若选择或隐藏状态发生变化，返回 `true`
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        selection: &mut SelectionSet,
    ) -> bool {
        let mut changed = false;
        ui.collapsing("Selection & Visibility", |ui| {
            let total_atoms = mol.map(|m| m.atoms.len()).unwrap_or(0);
            let visible_atoms = total_atoms.saturating_sub(self.hidden_atoms.len());
            ui.label(format!(
                "Selected: {} | Visible: {visible_atoms}/{total_atoms} | Hidden: {}",
                selection.len(),
                self.hidden_atoms.len()
            ));
            if selection.len() > DEFAULT_HIGHLIGHT_UI_BUDGET {
                ui.colored_label(
                    egui::Color32::from_rgb(230, 180, 60),
                    format!(
                        "Highlight budget active: displaying summary ({} atoms > {DEFAULT_HIGHLIGHT_UI_BUDGET})",
                        selection.len()
                    ),
                );
            }

            if let Some(mol) = mol {
                ui.horizontal(|ui| {
                    ui.label("Element:");
                    ui.text_edit_singleline(&mut self.element_input);
                    if ui.button("Select").clicked() {
                        let sym = self.element_input.clone();
                        self.select_by_element(mol, &sym, selection);
                        changed = true;
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("Residue:");
                    ui.text_edit_singleline(&mut self.residue_input);
                    if ui.button("By Res").clicked() {
                        let rn = self.residue_input.clone();
                        self.select_by_residue(mol, &rn, selection);
                        changed = true;
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("Named Set:");
                    ui.text_edit_singleline(&mut self.named_set_input);
                    if ui.button("Save Set").clicked() {
                        let nm = self.named_set_input.clone();
                        let _ = self.save_named_set(&nm, selection);
                    }
                });

                ui.horizontal(|ui| {
                    ui.label("DSL Query:");
                    ui.text_edit_singleline(&mut self.dsl_input);
                    if ui.button("Apply DSL").clicked() {
                        match molnova_compat::parse_selection_expr(&self.dsl_input) {
                            Ok(ast) => {
                                self.push_undo(selection);
                                *selection = molnova_compat::evaluate_selection(&ast, mol);
                                self.dsl_error = None;
                                changed = true;
                            }
                            Err(e) => {
                                self.dsl_error = Some(format!("{}", e));
                            }
                        }
                    }
                });
                if let Some(err) = &self.dsl_error {
                    ui.colored_label(egui::Color32::RED, err);
                }

                ui.horizontal(|ui| {
                    if ui.button("All").clicked() {
                        self.select_all(mol, selection);
                        changed = true;
                    }
                    if ui.button("Invert").clicked() {
                        self.invert_selection(mol, selection);
                        changed = true;
                    }
                    if ui.button("Clear").clicked() {
                        self.clear_selection(selection);
                        changed = true;
                    }
                    if ui.button("Hide Sel").clicked() {
                        self.hide_selected(selection);
                        changed = true;
                    }
                    if ui.button("Isolate").clicked() {
                        self.isolate_selected(mol, selection);
                        changed = true;
                    }
                    if ui.button("Show All").clicked() {
                        self.unhide_all(selection);
                        changed = true;
                    }
                    if ui.button("Undo").clicked() && self.undo(selection) {
                        changed = true;
                    }
                    if ui.button("Redo").clicked() && self.redo(selection) {
                        changed = true;
                    }
                });
            } else {
                ui.label("Load a molecule to use selection tools.");
            }
        });
        changed
    }
}
