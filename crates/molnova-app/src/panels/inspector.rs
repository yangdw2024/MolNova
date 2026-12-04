//! Inspector Panel — 右侧原子与键歧义属性检查器（F4-01 / P3-06 契约）
//!
//! - 展示 AtomId、源 serial raw、name、element、精确 f64 xyz_A、residue、chain、sourceSHA、bond ambiguity
//! - 缺失 name / charge / B-factor 等冷属性时严格标注 `N/A`，绝不猜测默认值
//! - 提供复制 AtomId / 精确坐标文本与跳转按钮

use crate::state::SelectedAtomInfo;
use molnova_core::molecule::Molecule;

/// 缺失元数据时统一显示的占位标记（绝不猜值）
pub const META_NA: &str = "N/A";

/// 单个原子的按需精确属性只读视图（用于 Inspector 渲染、复制与单测校验）
#[derive(Debug, Clone, PartialEq)]
pub struct AtomInspectorView {
    pub atom_id: usize,
    pub raw_serial: String,
    pub atom_name: String,
    pub element: String,
    pub position_angstrom: [f64; 3],
    pub residue_name: String,
    pub residue_seq: String,
    pub chain_name: String,
    pub charge: String,
    pub b_factor: String,
    pub source_sha256: String,
}

impl AtomInspectorView {
    /// 按需从权威 Molecule 提取精确 f64 坐标与冷属性，缺失字段严格标 `N/A`
    pub fn from_molecule(mol: &Molecule, atom_id: usize) -> Option<Self> {
        if atom_id >= mol.atoms.len() {
            return None;
        }
        let p = atom_id * 3;
        let position_angstrom = [
            mol.atoms.positions[p],
            mol.atoms.positions[p + 1],
            mol.atoms.positions[p + 2],
        ];
        let element = mol.atoms.elements[atom_id].element().symbol.to_string();
        let raw_serial = mol
            .source_serials
            .get(atom_id)
            .map(|b| String::from_utf8_lossy(b).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| META_NA.to_string());
        let atom_name = mol
            .atoms
            .name_indices
            .get(atom_id)
            .and_then(|&ni| mol.atom_names.get(ni))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| META_NA.to_string());
        let res_entry = mol
            .atoms
            .residue_indices
            .get(atom_id)
            .and_then(|&ri| mol.residues.get(ri));
        let residue_name = res_entry
            .map(|r| r.res_name.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| META_NA.to_string());
        let residue_seq = res_entry
            .map(|r| r.res_seq.to_string())
            .unwrap_or_else(|| META_NA.to_string());
        let chain_name = mol
            .atoms
            .chain_indices
            .get(atom_id)
            .and_then(|&ci| mol.chains.get(ci))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| META_NA.to_string());
        let source_sha256 = mol
            .source_sha256
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(META_NA)
            .to_string();

        Some(Self {
            atom_id,
            raw_serial,
            atom_name,
            element,
            position_angstrom,
            residue_name,
            residue_seq,
            chain_name,
            // 当前 Molecule SOA 未存储 charge / B-factor 时必须显式标注 N/A，绝不猜测 0.0
            charge: META_NA.to_string(),
            b_factor: META_NA.to_string(),
            source_sha256,
        })
    }

    /// 格式化可复制的 AtomId 文本
    pub fn copy_atom_id_text(&self) -> String {
        format!("{}", self.atom_id)
    }

    /// 格式化可复制的高精度坐标文本（单位 Å）
    pub fn copy_coords_text(&self) -> String {
        format!(
            "{:.6}, {:.6}, {:.6}",
            self.position_angstrom[0], self.position_angstrom[1], self.position_angstrom[2]
        )
    }
}

#[derive(Debug, Default)]
pub struct InspectorPanel {
    pub manual_id_input: String,
    pub last_warning: Option<String>,
    pub last_copied_text: Option<String>,
}

impl InspectorPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// 按需精确查询指定原子视图
    pub fn inspect_atom(&mut self, mol: &Molecule, atom_id: usize) -> Option<AtomInspectorView> {
        let view = AtomInspectorView::from_molecule(mol, atom_id);
        if view.is_none() {
            self.last_warning = Some(format!(
                "Warning: AtomId {} out of bounds (max {})",
                atom_id,
                mol.atoms.len().saturating_sub(1)
            ));
        } else {
            self.last_warning = None;
        }
        view
    }

    /// 渲染右侧属性检查器面板（F4-01 / P3-06 契约方法）
    ///
    /// 若用户通过 ID 输入框请求跳转到新原子，返回 `Some(atom_id)`
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        selected: Option<&SelectedAtomInfo>,
    ) -> Option<usize> {
        let mut jump_to_id = None;

        if let Some(mol) = mol {
            // 手动按 AtomId 跳转查询（自适应宽度防止 Go 按钮被裁切）
            ui.horizontal(|ui| {
                ui.label("AtomId:");
                let input_w = (ui.available_width() - 56.0).max(70.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.manual_id_input)
                        .hint_text("0..N-1")
                        .desired_width(input_w),
                );
                if ui.button("跳转").clicked() {
                    match self.manual_id_input.trim().parse::<usize>() {
                        Ok(id) if id < mol.atoms.len() => {
                            self.last_warning = None;
                            jump_to_id = Some(id);
                        }
                        Ok(id) => {
                            self.last_warning = Some(format!(
                                "Warning: AtomId {} out of bounds (max {})",
                                id,
                                mol.atoms.len().saturating_sub(1)
                            ));
                        }
                        Err(_) => {
                            self.last_warning = Some(format!(
                                "Warning: Invalid AtomId '{}'",
                                self.manual_id_input.trim()
                            ));
                        }
                    }
                }
            });

            if let Some(warn) = &self.last_warning {
                ui.colored_label(egui::Color32::from_rgb(240, 120, 80), warn);
            }

            ui.separator();

            // 选中原子详细属性（严格使用 AtomInspectorView，缺失字段标 N/A）
            if let Some(info) = selected
                && let Some(view) = AtomInspectorView::from_molecule(mol, info.atom_id)
            {
                ui.label(format!("AtomId: {}", view.atom_id));
                ui.label(format!("Raw Serial: {}", view.raw_serial));
                ui.label(format!("Name: {}", view.atom_name));
                ui.label(format!("Element: {}", view.element));
                ui.label(format!(
                    "XYZ (Å): [{:.6}, {:.6}, {:.6}]",
                    view.position_angstrom[0], view.position_angstrom[1], view.position_angstrom[2]
                ));
                ui.label(format!(
                    "Residue: {} (seq {})",
                    view.residue_name, view.residue_seq
                ));
                ui.label(format!("Chain: {}", view.chain_name));
                ui.label(format!("Charge: {}", view.charge));
                ui.label(format!("B-Factor: {}", view.b_factor));
                ui.label(format!("Source SHA: {}", view.source_sha256));

                ui.horizontal(|ui| {
                    if ui.button("Copy AtomId").clicked() {
                        let text = view.copy_atom_id_text();
                        ui.ctx().copy_text(text.clone());
                        self.last_copied_text = Some(text);
                    }
                    if ui.button("Copy XYZ").clicked() {
                        let text = view.copy_coords_text();
                        ui.ctx().copy_text(text.clone());
                        self.last_copied_text = Some(text);
                    }
                    if ui.button("Jump").clicked() {
                        jump_to_id = Some(view.atom_id);
                    }
                });
            } else {
                ui.label("No atom selected.");
            }

            ui.separator();

            // Bond Ambiguity 统计展示
            let dup = mol.bonds.conect_stats.duplicate_source_labels;
            let amb = mol.bonds.ambiguous.len();
            ui.add(
                egui::Label::new(format!(
                    "Bond Ambiguity: duplicate_labels={dup}, ambiguous_pairs={amb}"
                ))
                .wrap(),
            );
        } else {
            ui.label("No molecule loaded.");
        }

        jump_to_id
    }
}
