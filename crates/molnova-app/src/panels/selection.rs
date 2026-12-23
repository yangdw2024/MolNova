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
        self.store
            .get_or_insert_with(|| SelectionStore::new(atom_count))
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

    /// 执行安全选择 DSL 查询（使用向量化 bitset 引擎，记录带位置与提示的语法错误）
    pub fn apply_dsl_query(
        &mut self,
        mol: &Molecule,
        expr: &str,
        selection: &mut SelectionSet,
    ) -> Result<usize, String> {
        self.dsl_input = expr.to_string();
        match molnova_compat::parse_selection_expr(expr) {
            Ok(ast) => {
                self.push_undo(selection);
                let bitset = molnova_compat::evaluate_selection_bitset(&ast, mol);
                let matched = bitset.count_ones();
                *selection = bitset.to_selection_set();
                let store = self.ensure_store(mol.atoms.len());
                store.sync_from_selection_set(selection);
                self.dsl_error = None;
                Ok(matched)
            }
            Err(e) => {
                let msg = e.to_string();
                self.dsl_error = Some(msg.clone());
                Err(msg)
            }
        }
    }

    /// 渲染选择集管理面板（F4-02 / P3-07 / P6-10 契约方法）
    ///
    /// 若选择或隐藏状态发生变化，返回 `true`
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        selection: &mut SelectionSet,
    ) -> bool {
        let mut changed = false;
        let total_atoms = mol.map(|m| m.atoms.len()).unwrap_or(0);
        let visible_atoms = total_atoms.saturating_sub(self.hidden_atoms.len());
        ui.label(
            egui::RichText::new(format!(
                "已选: {}  |  可见: {visible_atoms}/{total_atoms}  |  隐藏: {}",
                selection.len(),
                self.hidden_atoms.len()
            ))
            .small(),
        );
        if selection.len() > DEFAULT_HIGHLIGHT_UI_BUDGET {
            ui.colored_label(
                egui::Color32::from_rgb(230, 180, 60),
                format!(
                    "大选区摘要模式（已选 {} > {DEFAULT_HIGHLIGHT_UI_BUDGET}）",
                    selection.len()
                ),
            );
        }

        if let Some(mol) = mol {
            let field_w = (ui.available_width() - 120.0).max(80.0);
            ui.horizontal(|ui| {
                ui.label("元素:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.element_input)
                        .hint_text("C / F / Cl")
                        .desired_width(field_w),
                );
                if ui.button("选择").clicked() {
                    let sym = self.element_input.clone();
                    self.select_by_element(mol, &sym, selection);
                    changed = true;
                }
            });

            ui.horizontal(|ui| {
                ui.label("残基:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.residue_input)
                        .hint_text("DON / ACC / CAF")
                        .desired_width(field_w),
                );
                if ui.button("按残基").clicked() {
                    let rn = self.residue_input.clone();
                    self.select_by_residue(mol, &rn, selection);
                    changed = true;
                }
            });

            ui.horizontal(|ui| {
                ui.label("命名:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.named_set_input)
                        .hint_text("保存选区名")
                        .desired_width(field_w),
                );
                if ui.button("保存").clicked() {
                    let nm = self.named_set_input.clone();
                    let _ = self.save_named_set(&nm, selection);
                }
            });

            ui.horizontal(|ui| {
                ui.label("DSL:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.dsl_input)
                        .hint_text("element C or element N")
                        .desired_width(field_w),
                )
                .on_hover_text("例如: (element C or element N) and not chain B | resid 1:20");
                if ui.button("执行").clicked() {
                    let expr = self.dsl_input.clone();
                    if self.apply_dsl_query(mol, &expr, selection).is_ok() {
                        changed = true;
                    }
                }
            });
            if let Some(err) = &self.dsl_error {
                ui.add(
                    egui::Label::new(egui::RichText::new(err).color(egui::Color32::from_rgb(248, 113, 113)))
                        .wrap(),
                );
            }

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("全选").clicked() {
                    self.select_all(mol, selection);
                    changed = true;
                }
                if ui.small_button("反选").clicked() {
                    self.invert_selection(mol, selection);
                    changed = true;
                }
                if ui.small_button("清空").clicked() {
                    self.clear_selection(selection);
                    changed = true;
                }
                if ui.small_button("隐藏选中").clicked() {
                    self.hide_selected(selection);
                    changed = true;
                }
                if ui.small_button("孤立选中").clicked() {
                    self.isolate_selected(mol, selection);
                    changed = true;
                }
                if ui.small_button("显示全部").clicked() {
                    self.unhide_all(selection);
                    changed = true;
                }
                if ui.small_button("撤销").clicked() && self.undo(selection) {
                    changed = true;
                }
                if ui.small_button("重做").clicked() && self.redo(selection) {
                    changed = true;
                }
            });
        } else {
            ui.label("请先加载分子结构。");
        }
        changed
    }
}

#[cfg(test)]
mod verify_p6_10_tests {
    use super::*;
    use molnova_compat::{SelectionError, evaluate_selection_bitset, parse_selection_expr};
    use molnova_core::atom::ElementIndex;
    use molnova_render::{
        GpuScene, RenderContext, RepresentationMode, SceneRenderer, save_texture_rgba8_png,
    };

    #[test]
    fn verify_p6_10_dsl_bitset_million_atoms_quoted_neg_resid_injection_and_ui() {
        // 1. 正例 A：(element C or element N) and not chain B + 含空格引号原子名 + 负 resid
        let mut mol = Molecule::new();
        mol.name = "DSL_Golden_MultiChain".to_string();
        let ch_a = mol.chains.intern("A");
        let ch_b = mol.chains.intern("B");
        let res_neg = mol.residues.intern(ch_a, -3, ' ', "ACE");
        let res_a5 = mol.residues.intern(ch_a, 5, ' ', "ALA");
        let res_b2 = mol.residues.intern(ch_b, 2, ' ', "GLY");
        let nm_space = mol.atom_names.intern("CA 1");
        let nm_n = mol.atom_names.intern("N");
        let nm_o = mol.atom_names.intern("O");

        let specs = [
            ([0.0, 0.0, 0.0], ElementIndex(6), nm_space, res_neg, ch_a), // 0: C, A, resid -3, "CA 1" -> MATCH
            ([1.5, 0.0, 0.0], ElementIndex(7), nm_n, res_a5, ch_a), // 1: N, A, resid 5 -> MATCH
            ([3.0, 0.0, 0.0], ElementIndex(8), nm_o, res_a5, ch_a), // 2: O, A, resid 5 -> NO
            ([4.5, 0.0, 0.0], ElementIndex(6), nm_space, res_b2, ch_b), // 3: C, B, resid 2 -> excluded by not chain B
            ([6.0, 0.0, 0.0], ElementIndex(7), nm_n, res_b2, ch_b), // 4: N, B, resid 2 -> excluded by not chain B
        ];
        for &(p, el, nm, rs, ch) in &specs {
            mol.atoms.positions.extend_from_slice(&p);
            mol.atoms.elements.push(el);
            mol.atoms.name_indices.push(nm);
            mol.atoms.residue_indices.push(rs);
            mol.atoms.chain_indices.push(ch);
        }

        let mut panel = SelectionPanel::new();
        let mut sel = SelectionSet::new();
        let count = panel
            .apply_dsl_query(&mol, "(element C or element N) and not chain B", &mut sel)
            .expect("golden DSL query must succeed");
        assert_eq!(count, 2);
        assert!(sel.is_selected(AtomId(0)));
        assert!(sel.is_selected(AtomId(1)));
        assert!(!sel.is_selected(AtomId(2)));
        assert!(!sel.is_selected(AtomId(3)));
        assert!(!sel.is_selected(AtomId(4)));

        // 含空格原子名引号语法 & 负 resid 范围
        let quoted_ast = parse_selection_expr("name \"CA 1\" and resid -5:0").unwrap();
        let quoted_bs = evaluate_selection_bitset(&quoted_ast, &mol);
        assert_eq!(quoted_bs.count_ones(), 1);
        assert!(quoted_bs.contains(0));

        let neg_exact = parse_selection_expr("resid \"-3\"").unwrap();
        assert_eq!(evaluate_selection_bitset(&neg_exact, &mol).count_ones(), 1);

        // 2. 反例：注入 shell/code 表达式一律作为带位置与提示的语法错误拒绝，绝不执行
        let injections = [
            "$(rm -rf /)",
            "element C; exec('import os')",
            "__import__('os').system('calc')",
            "`whoami`",
            "element C | cat /etc/passwd",
            "element C && { echo pwned; }",
        ];
        for bad in injections {
            let err =
                parse_selection_expr(bad).expect_err("injection must be rejected as syntax error");
            assert!(
                matches!(err, SelectionError::SyntaxError { .. }),
                "expected SyntaxError for '{bad}', got {err:?}"
            );
            let msg = err.to_string();
            assert!(
                msg.contains("column") && msg.contains("Hint:"),
                "missing pos/hint: {msg}"
            );
            assert!(panel.apply_dsl_query(&mol, bad, &mut sel).is_err());
            assert!(panel.dsl_error.is_some());
        }

        // 3. 百万原子位集查询验证（无逐原子动态解释器递归）
        let mut big = Molecule::new();
        let b_ch_a = big.chains.intern("A");
        let b_ch_b = big.chains.intern("B");
        let b_res = big.residues.intern(b_ch_a, 1, ' ', "BIG");
        let b_nm = big.atom_names.intern("C");
        let n_big = 1_000_000usize;
        big.atoms.elements.reserve(n_big);
        big.atoms.chain_indices.reserve(n_big);
        big.atoms.name_indices.reserve(n_big);
        big.atoms.residue_indices.reserve(n_big);
        for i in 0..n_big {
            // Even indices: C/N on chain A (500_000 match); Odd indices: chain B or O
            let (el, ch) = match i % 4 {
                0 => (ElementIndex(6), b_ch_a), // match
                1 => (ElementIndex(6), b_ch_b), // excluded by chain B
                2 => (ElementIndex(7), b_ch_a), // match
                _ => (ElementIndex(8), b_ch_a), // excluded by element O
            };
            big.atoms.elements.push(el);
            big.atoms.chain_indices.push(ch);
            big.atoms.name_indices.push(b_nm);
            big.atoms.residue_indices.push(b_res);
        }
        let ast_big = parse_selection_expr("(element C or element N) and not chain B").unwrap();
        let t0 = std::time::Instant::now();
        let bs_big = evaluate_selection_bitset(&ast_big, &big);
        let elapsed = t0.elapsed();
        assert_eq!(bs_big.count_ones(), 500_000);
        assert!(
            elapsed.as_secs_f64() < 3.0,
            "1M-atom bitset evaluation took too long: {elapsed:?}"
        );

        // 4. 真实 egui 面板驱动 + GPU 960x540 场景渲染输出 scene.png
        panel
            .apply_dsl_query(&mol, "(element C or element N) and not chain B", &mut sel)
            .unwrap();
        let egui_ctx = egui::Context::default();
        let mut out = egui_ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::Panel::right("p6_10_sel_panel").show(ctx, |ui| {
                panel.ui(ui, Some(&mol), &mut sel);
            });
        });
        out.textures_delta.clear();

        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload DSL scene");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        renderer.camera.orbit(0.4, 0.2);
        renderer.sync_camera_uniforms(&ctx.queue);
        let tex = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (960, 540), None)
            .expect("render P6-10 GPU scene");
        let out_png = std::env::temp_dir().join("molnova_p6_10_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 960, 540, &out_png)
            .expect("save molnova_p6_10_scene.png");
        assert!(out_png.exists());
    }
}
