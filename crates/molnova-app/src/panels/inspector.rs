//! Inspector Panel — 右侧原子与键歧义属性检查器
//!
//! 满足 F4-01 规范契约：
//! - `InspectorPanel::ui`
//! - 展示 AtomId、源 serial raw、name、element、xyz_A、residue、chain、sourceSHA 与 bond ambiguity
//! - 坏 ID 或无 residue 数据时安全显示警告而非 panic

use crate::state::SelectedAtomInfo;
use molnova_core::molecule::Molecule;

#[derive(Debug, Default)]
pub struct InspectorPanel {
    pub manual_id_input: String,
    pub last_warning: Option<String>,
}

impl InspectorPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// 渲染右侧属性检查器面板（F4-01 契约方法）
    ///
    /// 若用户通过 ID 输入框请求跳转到新原子，返回 `Some(atom_id)`
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        selected: Option<&SelectedAtomInfo>,
    ) -> Option<usize> {
        let mut jump_to_id = None;
        ui.heading("Inspector");

        if let Some(mol) = mol {
            // 手动按 AtomId 跳转查询
            ui.horizontal(|ui| {
                ui.label("Go to AtomId:");
                ui.text_edit_singleline(&mut self.manual_id_input);
                if ui.button("Go").clicked() {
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

            // 选中原子详细属性
            if let Some(info) = selected {
                let chain_name = mol
                    .atoms
                    .chain_indices
                    .get(info.atom_id)
                    .and_then(|&ci| mol.chains.get(ci))
                    .unwrap_or("N/A");
                let sha = mol.source_sha256.as_deref().unwrap_or("N/A");

                ui.label(format!("AtomId: {}", info.atom_id));
                ui.label(format!("Raw Serial: {}", info.raw_serial));
                ui.label(format!("Name: {}", info.atom_name));
                ui.label(format!("Element: {}", info.element));
                ui.label(format!(
                    "XYZ (Å): [{:.3}, {:.3}, {:.3}]",
                    info.position[0], info.position[1], info.position[2]
                ));
                ui.label(format!(
                    "Residue: {} (seq {})",
                    info.residue_name, info.res_seq
                ));
                ui.label(format!("Chain: {chain_name}"));
                ui.label(format!("Source SHA: {sha}"));
            } else {
                ui.label("No atom selected.");
            }

            ui.separator();

            // Bond Ambiguity 统计展示
            let dup = mol.bonds.conect_stats.duplicate_source_labels;
            let amb = mol.bonds.ambiguous.len();
            ui.label(format!(
                "Bond Ambiguity: duplicate_labels={dup}, ambiguous_pairs={amb}"
            ));
        } else {
            ui.label("No molecule loaded.");
        }

        jump_to_id
    }
}
