//! VMD + VESTA 风格分子类别分组显隐管理器、3D 片段扩选与邻域提取（Phase 1）
//!
//! 让用户无需手写任何 DSL 命令，通过鼠标即可：
//! - 按分子类别（resname，如 DON / ACC / CF / DIO / SOL）一键隐藏、只看、选中或单独分层着色
//! - 在 3D 中点击任意原子后一键「扩展到整分子」「选中周围 X Å 完整邻居分子」「孤立/隐藏/反选」「一键 Dimer 扫描」
//! - 保存自定义命名片段，供多图层绘图、Dimer、MD RMSD/RMSF 与 RDF 直接复用

use egui::{Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
use molnova_core::atom::AtomId;
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::selection::SelectionSet;
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// 按残基/分子类别聚合后的统计摘要
#[derive(Debug, Clone)]
pub struct MoleculeClassSummary {
    pub res_name: String,
    pub residue_count: usize,
    pub atom_count: usize,
    pub first_res_idx: i32,
    pub atom_indices: Vec<usize>,
}

/// 用户保存的自定义命名片段
#[derive(Debug, Clone)]
pub struct SavedFragment {
    pub name: String,
    pub atom_indices: Vec<usize>,
}

/// 组件管理器向外返回的动作
#[derive(Debug, Default)]
pub struct ComponentUiAction {
    pub visibility_changed: bool,
    pub selection_changed: bool,
    pub fit_bounds_atoms: Option<Vec<usize>>,
    pub create_layer_for_resname: Option<String>,
    pub apply_osc_vmd_preset: bool,
    pub apply_vesta_crystal_preset: bool,
    pub trigger_dimer_scan_res: Option<usize>,
    pub supercell_changed: bool,
    pub toast: Option<String>,
}

/// 缓存的分子类别分组与片段管理状态
#[derive(Debug, Clone)]
pub struct ComponentManager {
    pub cached_generation: u64,
    pub cached_atom_count: usize,
    pub classes: Vec<MoleculeClassSummary>,
    pub neighbor_radius_ang: f32,
    pub saved_fragments: Vec<SavedFragment>,
    pub new_fragment_name: String,
    pub class_list_height: f32,
}

impl Default for ComponentManager {
    fn default() -> Self {
        Self {
            cached_generation: u64::MAX,
            cached_atom_count: 0,
            classes: Vec::new(),
            neighbor_radius_ang: 4.5,
            saved_fragments: Vec::new(),
            new_fragment_name: String::new(),
            class_list_height: 215.0,
        }
    }
}

impl ComponentManager {
    /// 当场景切换或重载时刷新 O(N) 分子类别分组缓存
    pub fn ensure_synced(&mut self, mol: Option<&Molecule>, generation: u64) {
        let n = mol.map(|m| m.atoms.len()).unwrap_or(0);
        if self.cached_generation == generation && self.cached_atom_count == n {
            return;
        }
        self.cached_generation = generation;
        self.cached_atom_count = n;
        self.classes.clear();
        let Some(m) = mol else {
            return;
        };
        if n == 0 {
            return;
        }

        // 1. 先按真实分子键 (chain_idx, res_seq) 确定主残基名，自动将 Packmol 拆列的尾端原子
        //    （如与 DON #1 同分子的 DO #1、与 ACC #1 同分子的 AC #1）无缝归并回母体分子类别，杜绝幽灵 DO/AC 卡片！
        let mut mol_name_counts: std::collections::HashMap<(i8, i32), BTreeMap<String, usize>> =
            std::collections::HashMap::new();
        for i in 0..n {
            let ri = m.atoms.residue_indices.get(i).copied().unwrap_or(-1);
            if let Some(r) = m.residues.get(ri)
                && r.res_seq > 0
            {
                let rn = r.res_name.trim();
                if !rn.is_empty() {
                    *mol_name_counts
                        .entry((r.chain_idx, r.res_seq))
                        .or_default()
                        .entry(rn.to_string())
                        .or_insert(0) += 1;
                }
            }
        }
        let mut canonical_mol_name: std::collections::HashMap<(i8, i32), String> =
            std::collections::HashMap::with_capacity(mol_name_counts.len());
        for (k, counts) in mol_name_counts {
            if let Some((best, _)) = counts.into_iter().max_by_key(|(_, c)| *c) {
                canonical_mol_name.insert(k, best);
            }
        }

        type ClassBucket = (HashSet<(i8, i32)>, i32, Vec<usize>);
        let mut map: BTreeMap<String, ClassBucket> = BTreeMap::new();
        for i in 0..n {
            let ri = m.atoms.residue_indices.get(i).copied().unwrap_or(-1);
            let (rname, mol_key) = if let Some(r) = m.residues.get(ri) {
                let key = (r.chain_idx, if r.res_seq > 0 { r.res_seq } else { ri });
                let rn = if r.res_seq > 0 {
                    canonical_mol_name
                        .get(&(r.chain_idx, r.res_seq))
                        .cloned()
                        .unwrap_or_else(|| r.res_name.trim().to_string())
                } else {
                    r.res_name.trim().to_string()
                };
                let rn = if rn.is_empty() { "MOL".to_string() } else { rn };
                (rn, key)
            } else {
                ("MOL".to_string(), (-1, ri))
            };
            let entry = map
                .entry(rname)
                .or_insert_with(|| (HashSet::new(), ri.max(0), Vec::new()));
            entry.0.insert(mol_key);
            entry.2.push(i);
        }

        let mut out: Vec<MoleculeClassSummary> = map
            .into_iter()
            .map(|(res_name, (res_set, first_res_idx, atom_indices))| {
                let atom_count = atom_indices.len();
                MoleculeClassSummary {
                    res_name,
                    residue_count: res_set.len().max(1),
                    atom_count,
                    first_res_idx,
                    atom_indices,
                }
            })
            .collect();
        // 按原子总数从多到少排序，核心组分置顶
        out.sort_by_key(|a| std::cmp::Reverse(a.atom_count));
        self.classes = out;
    }

    /// 渲染左侧「结构」页顶部的分子类别显隐/孤立/分层管理器 + VESTA 超胞控件
    #[allow(clippy::too_many_arguments)]
    pub fn ui_class_panel(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        selection: &mut SelectionSet,
        hidden_atoms: &mut BTreeSet<AtomId>,
        supercell: &mut [u8; 3],
        dark: bool,
        zh: bool,
    ) -> ComponentUiAction {
        let mut act = ComponentUiAction::default();
        let sel_bg = ui.visuals().selection.bg_fill;
        let faint_bg = ui.visuals().faint_bg_color;
        let win_stroke = ui.visuals().window_stroke.color;
        let muted = if dark {
            Color32::from_rgb(148, 158, 176)
        } else {
            Color32::from_rgb(94, 102, 114)
        };

        let Some(m) = mol else {
            return act;
        };

        // 1. 顶部一键大师预设与显隐恢复
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            if ui
                .small_button(if zh { "全部显示" } else { "Show All" })
                .clicked()
            {
                hidden_atoms.clear();
                act.visibility_changed = true;
            }
            if ui
                .small_button(if zh { "OSC 经典分层" } else { "OSC Layers" })
                .on_hover_text(if zh {
                    "一键复刻 VMD OSC 形貌风格：正交白底 + 给体蓝 / 受体橙 / 溶剂灰 / 添加剂绿 + 隐藏H + 晶胞框"
                } else {
                    "One-click VMD OSC style: Ortho White + Donor Blue / Acceptor Orange / Solvent Gray + Box"
                })
                .clicked()
            {
                act.apply_osc_vmd_preset = true;
            }
            if ui
                .small_button(if zh { "VESTA 晶体风" } else { "VESTA Style" })
                .on_hover_text(if zh {
                    "一键切换 VESTA 经典元素色 + 论文纯白 + RGB a/b/c 晶胞基矢"
                } else {
                    "One-click VESTA Classic palette + Paper White + RGB a/b/c axes"
                })
                .clicked()
            {
                act.apply_vesta_crystal_preset = true;
            }
        });

        ui.add_space(5.0);

        // 2. 自动分子类别列表（支持双向滚动 + 下方分割线可拖拽调高）
        if !self.classes.is_empty() {
            egui::ScrollArea::both()
                .id_salt("mol_class_groups_scroll")
                .max_height(self.class_list_height.clamp(90.0, 560.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for cls in &self.classes {
                        let hidden_cnt = cls
                            .atom_indices
                            .iter()
                            .filter(|&&i| hidden_atoms.contains(&AtomId(i as u32)))
                            .count();
                        let is_visible = hidden_cnt < cls.atom_count;
                        let selected_cnt = cls
                            .atom_indices
                            .iter()
                            .filter(|&&i| selection.is_selected(AtomId(i as u32)))
                            .count();
                        let is_selected = selected_cnt > 0;

                        egui::Frame::NONE
                            .fill(if is_selected {
                                Color32::from_rgba_unmultiplied(
                                    sel_bg.r(),
                                    sel_bg.g(),
                                    sel_bg.b(),
                                    28,
                                )
                            } else {
                                faint_bg
                            })
                            .stroke(Stroke::new(
                                1.0,
                                if is_selected {
                                    sel_bg
                                } else {
                                    win_stroke
                                },
                            ))
                            .corner_radius(CornerRadius::same(5))
                            .inner_margin(Margin::symmetric(6, 4))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    // 显隐开关
                                    let mut vis_flag = is_visible;
                                    if ui
                                        .checkbox(&mut vis_flag, "")
                                        .on_hover_text(if zh {
                                            "勾选显示 / 取消隐藏此类全部全部分子"
                                        } else {
                                            "Show / Hide this molecule class"
                                        })
                                        .changed()
                                    {
                                        if vis_flag {
                                            for &i in &cls.atom_indices {
                                                hidden_atoms.remove(&AtomId(i as u32));
                                            }
                                        } else {
                                            for &i in &cls.atom_indices {
                                                hidden_atoms.insert(AtomId(i as u32));
                                            }
                                        }
                                        act.visibility_changed = true;
                                    }

                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        ui.label(RichText::new(&cls.res_name).strong().size(12.5));
                                        ui.label(
                                            RichText::new(format!(
                                                "{} 分子 · {} 原子",
                                                cls.residue_count, cls.atom_count
                                            ))
                                            .size(10.5)
                                            .color(muted),
                                        );
                                    });
                                });

                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 2.0);
                                    if ui
                                        .small_button(if zh { "只看" } else { "Only" })
                                        .on_hover_text(if zh {
                                            "隐藏其余类别，仅展示该类分子并居中适配"
                                        } else {
                                            "Isolate only this class"
                                        })
                                        .clicked()
                                    {
                                        let keep: HashSet<usize> =
                                            cls.atom_indices.iter().copied().collect();
                                        hidden_atoms.clear();
                                        for i in 0..m.atoms.len() {
                                            if !keep.contains(&i) {
                                                hidden_atoms.insert(AtomId(i as u32));
                                            }
                                        }
                                        act.visibility_changed = true;
                                        act.fit_bounds_atoms = Some(cls.atom_indices.clone());
                                    }
                                    if ui
                                        .small_button(if is_selected {
                                            if zh { "取消选" } else { "Unsel" }
                                        } else if zh {
                                            "选中"
                                        } else {
                                            "Sel"
                                        })
                                        .clicked()
                                    {
                                        for &i in &cls.atom_indices {
                                            selection.set(AtomId(i as u32), !is_selected);
                                        }
                                        act.selection_changed = true;
                                    }
                                    if ui
                                        .small_button(if zh { "改色/分层" } else { "Layer" })
                                        .on_hover_text(if zh {
                                            "为该类分子新建或定位独立绘图图层，自定义颜色/表示法"
                                        } else {
                                            "Create dedicated visual layer for this class"
                                        })
                                        .clicked()
                                    {
                                        act.create_layer_for_resname = Some(cls.res_name.clone());
                                    }
                                });
                            });
                        ui.add_space(3.0);
                    }
                });
            crate::theme::draggable_hsplitter(
                ui,
                "mol_class_list_hsplit",
                &mut self.class_list_height,
                90.0,
                560.0,
                dark,
            );
        }

        // 3. 一键常用化学片段胶囊（免手打 DSL）
        ui.add_space(4.0);
        ui.label(
            RichText::new(if zh { "快捷化学片段选择:" } else { "Quick Chemical Fragments:" })
                .small()
                .color(muted),
        );
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            if ui.small_button(if zh { "重原子" } else { "Heavy" }).clicked() {
                selection.clear();
                for (i, elem) in m.atoms.elements.iter().enumerate() {
                    if elem.0 != 1 {
                        selection.set(AtomId(i as u32), true);
                    }
                }
                act.selection_changed = true;
            }
            if ui.small_button(if zh { "氢 H" } else { "H" }).clicked() {
                selection.clear();
                for (i, elem) in m.atoms.elements.iter().enumerate() {
                    if elem.0 == 1 {
                        selection.set(AtomId(i as u32), true);
                    }
                }
                act.selection_changed = true;
            }
            if ui.small_button(if zh { "卤素 F/Cl/Br/I" } else { "Halogens" }).clicked() {
                selection.clear();
                for (i, elem) in m.atoms.elements.iter().enumerate() {
                    if matches!(elem.0, 9 | 17 | 35 | 53) {
                        selection.set(AtomId(i as u32), true);
                    }
                }
                act.selection_changed = true;
            }
            if ui.small_button(if zh { "杂原子 N/O/S" } else { "N/O/S" }).clicked() {
                selection.clear();
                for (i, elem) in m.atoms.elements.iter().enumerate() {
                    if matches!(elem.0, 7 | 8 | 15 | 16) {
                        selection.set(AtomId(i as u32), true);
                    }
                }
                act.selection_changed = true;
            }
        });

        // 4. VESTA 周期超胞扩展（仅含晶胞体系显示）
        if m.cell.is_some() {
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if zh { "VESTA 超胞扩展:" } else { "Supercell:" })
                        .small()
                        .strong(),
                );
                let mut changed = false;
                for (idx, axis_lbl) in ["a", "b", "c"].iter().enumerate() {
                    ui.label(RichText::new(*axis_lbl).small().color(muted));
                    if ui.add(egui::DragValue::new(&mut supercell[idx]).range(1..=3)).changed() {
                        changed = true;
                    }
                }
                if *supercell != [1, 1, 1] && ui.small_button("1×1×1").clicked() {
                    *supercell = [1, 1, 1];
                    changed = true;
                }
                if changed {
                    act.supercell_changed = true;
                }
            });
        }

        // 5. 已保存的命名片段快捷组
        if !self.saved_fragments.is_empty() {
            ui.add_space(5.0);
            ui.separator();
            ui.label(
                RichText::new(if zh { "已保存片段组:" } else { "Saved Fragments:" })
                    .small()
                    .color(muted),
            );
            let mut del_idx: Option<usize> = None;
            for (fi, frag) in self.saved_fragments.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{} ({})", frag.name, frag.atom_indices.len())).small().strong());
                    if ui.small_button(if zh { "选" } else { "Sel" }).clicked() {
                        selection.clear();
                        for &i in &frag.atom_indices {
                            selection.set(AtomId(i as u32), true);
                        }
                        act.selection_changed = true;
                    }
                    if ui.small_button(if zh { "只看" } else { "Only" }).clicked() {
                        let keep: HashSet<usize> = frag.atom_indices.iter().copied().collect();
                        hidden_atoms.clear();
                        for i in 0..m.atoms.len() {
                            if !keep.contains(&i) {
                                hidden_atoms.insert(AtomId(i as u32));
                            }
                        }
                        act.visibility_changed = true;
                        act.fit_bounds_atoms = Some(frag.atom_indices.clone());
                    }
                    if ui.small_button("×").clicked() {
                        del_idx = Some(fi);
                    }
                });
            }
            if let Some(i) = del_idx {
                self.saved_fragments.remove(i);
            }
        }

        act
    }
}

/// 将当前选中的任意原子扩展为所属的完整分子（优先按残基分组，无残基时按化学键连通分量 BFS 扩展）
pub fn expand_selection_to_whole_molecules(mol: &Molecule, selection: &mut SelectionSet) -> usize {
    if selection.is_empty() || mol.atoms.is_empty() {
        return 0;
    }
    let n = mol.atoms.len();
    if !mol.residues.is_empty() {
        let mut target_res: HashSet<i32> = HashSet::new();
        for id in selection.iter() {
            let idx = id.as_usize();
            if let Some(&ri) = mol.atoms.residue_indices.get(idx)
                && ri >= 0
            {
                target_res.insert(ri);
            }
        }
        if !target_res.is_empty() {
            for i in 0..n {
                if let Some(&ri) = mol.atoms.residue_indices.get(i)
                    && target_res.contains(&ri)
                {
                    selection.set(AtomId(i as u32), true);
                }
            }
            return target_res.len();
        }
    }

    // 回退：按化学键连通分量 BFS 扩展
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (a, b) in mol.bonds.atom_a.iter().zip(mol.bonds.atom_b.iter()) {
        let (ia, ib) = (a.as_usize(), b.as_usize());
        if ia < n && ib < n {
            adj[ia].push(ib);
            adj[ib].push(ia);
        }
    }
    let mut queue: Vec<usize> = selection
        .iter()
        .map(|a| a.as_usize())
        .filter(|&i| i < n)
        .collect();
    let mut visited: HashSet<usize> = queue.iter().copied().collect();
    while let Some(u) = queue.pop() {
        for &v in &adj[u] {
            if visited.insert(v) {
                selection.set(AtomId(v as u32), true);
                queue.push(v);
            }
        }
    }
    1
}

#[inline]
fn min_img(a: [f64; 3], b: [f64; 3], cell: Option<&UnitCell>) -> [f64; 3] {
    let mut dx = b[0] - a[0];
    let mut dy = b[1] - a[1];
    let mut dz = b[2] - a[2];
    if let Some(c) = cell {
        if c.a > 1e-3 {
            dx -= (dx / c.a).round() * c.a;
        }
        if c.b > 1e-3 {
            dy -= (dy / c.b).round() * c.b;
        }
        if c.c > 1e-3 {
            dz -= (dz / c.c).round() * c.c;
        }
    }
    [dx, dy, dz]
}

/// VMD 经典 `same residue as within R of selected`：将距当前选区 R Å 内的所有完整邻居分子加入选区（支持 PBC 最小镜像）
pub fn expand_selection_by_neighbor_molecules(
    mol: &Molecule,
    selection: &mut SelectionSet,
    radius_ang: f64,
) -> usize {
    if selection.is_empty() || mol.atoms.is_empty() {
        return 0;
    }
    let n = mol.atoms.len();
    let cell = mol.cell.as_ref();
    let r_sq = radius_ang * radius_ang;

    // 收集种子坐标（若种子过大仅取重原子加速）
    let mut seed_pts: Vec<[f64; 3]> = Vec::new();
    for id in selection.iter() {
        let i = id.as_usize();
        if i < n && (selection.len() <= 200 || mol.atoms.elements[i].0 != 1) {
            seed_pts.push([
                mol.atoms.positions[i * 3],
                mol.atoms.positions[i * 3 + 1],
                mol.atoms.positions[i * 3 + 2],
            ]);
        }
    }
    if seed_pts.is_empty() {
        return 0;
    }

    // 计算种子中心与包围球半径用于 O(N) 快速剪枝
    let mut s_com = [0.0f64; 3];
    for p in &seed_pts {
        s_com[0] += p[0];
        s_com[1] += p[1];
        s_com[2] += p[2];
    }
    let inv = 1.0 / (seed_pts.len() as f64);
    s_com = [s_com[0] * inv, s_com[1] * inv, s_com[2] * inv];
    let mut s_rad = 0.0f64;
    for p in &seed_pts {
        let d = min_img(s_com, *p, cell);
        s_rad = s_rad.max((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt());
    }
    let coarse_r_sq = (s_rad + radius_ang + 1.0).powi(2);

    let mut hit_res: HashSet<i32> = HashSet::new();
    let mut hit_atoms: Vec<usize> = Vec::new();
    for i in 0..n {
        if selection.is_selected(AtomId(i as u32)) {
            continue;
        }
        let p = [
            mol.atoms.positions[i * 3],
            mol.atoms.positions[i * 3 + 1],
            mol.atoms.positions[i * 3 + 2],
        ];
        let dc = min_img(s_com, p, cell);
        if dc[0] * dc[0] + dc[1] * dc[1] + dc[2] * dc[2] > coarse_r_sq {
            continue;
        }
        let mut close = false;
        for sp in &seed_pts {
            let d = min_img(*sp, p, cell);
            if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= r_sq {
                close = true;
                break;
            }
        }
        if close {
            hit_atoms.push(i);
            if let Some(&ri) = mol.atoms.residue_indices.get(i)
                && ri >= 0
            {
                hit_res.insert(ri);
            }
        }
    }

    if !hit_res.is_empty() {
        for i in 0..n {
            if let Some(&ri) = mol.atoms.residue_indices.get(i)
                && hit_res.contains(&ri)
            {
                selection.set(AtomId(i as u32), true);
            }
        }
        hit_res.len()
    } else {
        for i in hit_atoms {
            selection.set(AtomId(i as u32), true);
        }
        0
    }
}

/// 渲染 3D 视口底部中央的浮动「选中片段快捷操作条」（选中任意原子后自动出现，零学习门槛！）
#[allow(clippy::too_many_arguments)]
pub fn draw_selection_action_bar(
    ctx: &egui::Context,
    central_rect: egui::Rect,
    mol: &Molecule,
    selection: &mut SelectionSet,
    hidden_atoms: &mut BTreeSet<AtomId>,
    comp: &mut ComponentManager,
    zh: bool,
) -> ComponentUiAction {
    let mut act = ComponentUiAction::default();
    if selection.is_empty() || central_rect.width() < 260.0 {
        return act;
    }

    // 统计选中分子数
    let mut res_set: HashSet<i32> = HashSet::new();
    let mut first_res: Option<usize> = None;
    for id in selection.iter() {
        if let Some(&ri) = mol.atoms.residue_indices.get(id.as_usize())
            && ri >= 0
        {
            res_set.insert(ri);
            if first_res.is_none() {
                first_res = Some(ri as usize);
            }
        }
    }

    let pos = egui::pos2(central_rect.center().x, central_rect.max.y - 14.0);
    egui::Area::new(egui::Id::from(egui::ViewportId::from_hash_of(
        "viewport_selection_action_bar",
    )))
    .pivot(egui::Align2::CENTER_BOTTOM)
    .fixed_pos(pos)
    .order(egui::Order::Middle)
    .show(ctx, |ui| {
        let vis = ui.visuals();
        let wf = vis.window_fill;
        let wb = vis.window_stroke.color;
        egui::Frame::NONE
            .fill(Color32::from_rgba_unmultiplied(wf.r(), wf.g(), wf.b(), 238))
            .stroke(Stroke::new(1.0, wb))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                    ui.label(
                        RichText::new(if zh {
                            format!("已选 {} 原子 ({} 分子)", selection.len(), res_set.len().max(1))
                        } else {
                            format!("{} atoms ({} mols)", selection.len(), res_set.len().max(1))
                        })
                        .strong()
                        .small(),
                    );
                    ui.separator();

                    if ui
                        .small_button(if zh { "扩至整分子 (M)" } else { "Whole Mol (M)" })
                        .clicked()
                    {
                        let n_mol = expand_selection_to_whole_molecules(mol, selection);
                        act.selection_changed = true;
                        act.toast = Some(format!("已扩展选中 {n_mol} 个完整分子 ({} 原子)", selection.len()));
                    }

                    ui.add(
                        egui::DragValue::new(&mut comp.neighbor_radius_ang)
                            .speed(0.2)
                            .range(1.5..=15.0)
                            .suffix(" Å"),
                    );
                    if ui
                        .small_button(if zh { "+邻域分子" } else { "+Within" })
                        .on_hover_text(if zh {
                            "选中距当前选区指定 Å 内的所有完整邻居分子（含 PBC）"
                        } else {
                            "Select all complete neighbor molecules within radius (PBC)"
                        })
                        .clicked()
                    {
                        let added = expand_selection_by_neighbor_molecules(
                            mol,
                            selection,
                            comp.neighbor_radius_ang as f64,
                        );
                        act.selection_changed = true;
                        act.toast = Some(format!(
                            "已扩展选中周围 {:.1} Å 内 +{added} 个完整邻居分子（共 {} 原子）",
                            comp.neighbor_radius_ang,
                            selection.len()
                        ));
                    }

                    ui.separator();

                    if ui.small_button(if zh { "只看选中" } else { "Isolate" }).clicked() {
                        let keep: HashSet<usize> = selection.iter().map(|a| a.as_usize()).collect();
                        hidden_atoms.clear();
                        for i in 0..mol.atoms.len() {
                            if !keep.contains(&i) {
                                hidden_atoms.insert(AtomId(i as u32));
                            }
                        }
                        act.visibility_changed = true;
                        act.fit_bounds_atoms = Some(keep.into_iter().collect());
                    }
                    if ui.small_button(if zh { "隐藏选中" } else { "Hide" }).clicked() {
                        for id in selection.iter() {
                            hidden_atoms.insert(id);
                        }
                        act.visibility_changed = true;
                    }
                    if ui.small_button(if zh { "反选" } else { "Invert" }).clicked() {
                        let old: HashSet<u32> = selection.iter().map(|a| a.0).collect();
                        selection.clear();
                        for i in 0..mol.atoms.len() {
                            if !old.contains(&(i as u32)) {
                                selection.set(AtomId(i as u32), true);
                            }
                        }
                        act.selection_changed = true;
                    }
                    if ui.small_button(if zh { "存为片段" } else { "Save Frag" }).clicked() {
                        let idx = comp.saved_fragments.len() + 1;
                        let name = format!("片段_{idx}");
                        let atoms: Vec<usize> = selection.iter().map(|a| a.as_usize()).collect();
                        comp.saved_fragments.push(SavedFragment {
                            name: name.clone(),
                            atom_indices: atoms,
                        });
                        act.toast = Some(format!("已保存命名片段: {name}（可在结构页随时复用）"));
                    }
                    if let Some(ri) = first_res
                        && ui.small_button(if zh { "Dimer 扫描" } else { "Scan Dimer" }).clicked()
                    {
                        act.trigger_dimer_scan_res = Some(ri);
                    }
                    if ui.small_button(if zh { "恢复全部" } else { "Show All" }).clicked() {
                        hidden_atoms.clear();
                        act.visibility_changed = true;
                    }
                    if ui.small_button("×").on_hover_text(if zh { "清除选择" } else { "Clear" }).clicked() {
                        selection.clear();
                        act.selection_changed = true;
                    }
                });
            });
    });

    act
}
