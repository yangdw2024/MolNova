//! Selection Panel — 元素/残基/链选择、隐藏隔离与可撤销管理
//!
//! 满足 F4-02 规范契约：
//! - `SelectionPanel::ui`
//! - 支持元素/残基/链选择、全选、清空、隐藏隔离、恢复与 Undo 撤销

use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use std::collections::BTreeSet;

#[derive(Debug, Default)]
pub struct SelectionPanel {
    pub element_input: String,
    pub dsl_input: String,
    pub dsl_error: Option<String>,
    pub hidden_atoms: BTreeSet<AtomId>,
    pub undo_stack: Vec<(SelectionSet, BTreeSet<AtomId>)>,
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
    }

    /// 按元素符号选择所有匹配原子，返回匹配数量
    pub fn select_by_element(
        &mut self,
        mol: &Molecule,
        symbol: &str,
        selection: &mut SelectionSet,
    ) -> usize {
        self.push_undo(selection);
        selection.clear();
        let target = symbol.trim();
        let mut count = 0usize;
        for (idx, el) in mol.atoms.elements.iter().enumerate() {
            if el.element().symbol.eq_ignore_ascii_case(target) {
                selection.set(AtomId(idx as u32), true);
                count += 1;
            }
        }
        count
    }

    /// 全选
    pub fn select_all(&mut self, mol: &Molecule, selection: &mut SelectionSet) {
        self.push_undo(selection);
        for i in 0..mol.atoms.len() {
            selection.set(AtomId(i as u32), true);
        }
    }

    /// 清空选择
    pub fn clear_selection(&mut self, selection: &mut SelectionSet) {
        self.push_undo(selection);
        selection.clear();
    }

    /// 隐藏当前选中原子
    pub fn hide_selected(&mut self, selection: &SelectionSet) {
        self.push_undo(selection);
        for id in selection.iter() {
            self.hidden_atoms.insert(id);
        }
    }

    /// 恢复显示全部隐藏原子（AtomId 与 Molecule 源数据完全不变）
    pub fn unhide_all(&mut self, selection: &SelectionSet) {
        self.push_undo(selection);
        self.hidden_atoms.clear();
    }

    /// 撤销上一步选择/隐藏操作
    pub fn undo(&mut self, selection: &mut SelectionSet) -> bool {
        if let Some((prev_sel, prev_hidden)) = self.undo_stack.pop() {
            *selection = prev_sel;
            self.hidden_atoms = prev_hidden;
            true
        } else {
            false
        }
    }

    /// 渲染选择集管理面板（F4-02 契约方法）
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
            ui.label(format!(
                "Selected: {} | Hidden: {}",
                selection.len(),
                self.hidden_atoms.len()
            ));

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
                    if ui.button("Clear").clicked() {
                        self.clear_selection(selection);
                        changed = true;
                    }
                    if ui.button("Hide Sel").clicked() {
                        self.hide_selected(selection);
                        changed = true;
                    }
                    if ui.button("Show All").clicked() {
                        self.unhide_all(selection);
                        changed = true;
                    }
                    if ui.button("Undo").clicked() && self.undo(selection) {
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
