//! Measurement Panel — 几何测量面板、相机跟随叠加层与 CSV/工程恢复（F3-05 / P3-08 契约）
//!
//! - 支持 2/3/4 原子测量距离（Å）、键角（°）、二面角（°），严格从权威 f64 冷坐标计算（绝不取 GPU u16 量化值）
//! - 原子数不足、超限或存在重复原子时禁用测量操作并给出可读错误提示
//! - 显示单位 Å/°、原子编号与显式 PBC 标志；生成跟随相机的 3D→屏幕空间叠加层线段与文字锚点
//! - 支持复制单行 CSV、导出完整 CSV 以及从 `.mproj` 工程会话恢复测量记录

use crate::project::SavedMeasurement;
use molnova_core::atom::AtomId;
use molnova_core::measurement::{
    MeasureError, measure_molecule_angle, measure_molecule_dihedral, measure_molecule_distance,
};
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use molnova_render::camera::Camera;
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MeasureKind {
    #[default]
    Distance,
    Angle,
    Dihedral,
}

impl MeasureKind {
    pub fn required_atoms(self) -> usize {
        match self {
            MeasureKind::Distance => 2,
            MeasureKind::Angle => 3,
            MeasureKind::Dihedral => 4,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MeasureKind::Distance => "Distance",
            MeasureKind::Angle => "Angle",
            MeasureKind::Dihedral => "Dihedral",
        }
    }

    pub fn from_label(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "angle" => MeasureKind::Angle,
            "dihedral" | "torsion" => MeasureKind::Dihedral,
            _ => MeasureKind::Distance,
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            MeasureKind::Distance => "Å",
            MeasureKind::Angle | MeasureKind::Dihedral => "°",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MeasurementRecord {
    pub kind: MeasureKind,
    pub atom_ids: Vec<u32>,
    pub value: f64,
    pub unit: String,
    pub use_pbc: bool,
    pub source_sha256: String,
}

impl MeasurementRecord {
    /// 格式化单条可复制的 CSV 数据行（含单位、原子编号、PBC 标志与 source_sha256）
    pub fn to_csv_row(&self) -> String {
        let atoms_str = self
            .atom_ids
            .iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
            .join("-");
        format!(
            "{},{},{:.6},{},{},{}",
            self.kind.label(),
            atoms_str,
            self.value,
            self.unit,
            self.use_pbc,
            self.source_sha256
        )
    }

    /// 格式化叠加层显示标签（显式含单位、原子编号与 PBC 标志）
    pub fn overlay_label(&self) -> String {
        let pbc_tag = if self.use_pbc { "PBC:ON" } else { "PBC:OFF" };
        format!(
            "{} {:?}: {:.3} {} [{}]",
            self.kind.label(),
            self.atom_ids,
            self.value,
            self.unit,
            pbc_tag
        )
    }

    /// 转换为 `.mproj` 持久化记录
    pub fn to_saved(&self) -> SavedMeasurement {
        SavedMeasurement {
            kind: self.kind.label().to_string(),
            atom_ids: self.atom_ids.clone(),
            value: self.value,
            unit: self.unit.clone(),
            use_pbc: self.use_pbc,
        }
    }

    /// 从 `.mproj` 持久化记录恢复
    pub fn from_saved(saved: &SavedMeasurement, source_sha256: &str) -> Self {
        Self {
            kind: MeasureKind::from_label(&saved.kind),
            atom_ids: saved.atom_ids.clone(),
            value: saved.value,
            unit: saved.unit.clone(),
            use_pbc: saved.use_pbc,
            source_sha256: source_sha256.to_string(),
        }
    }
}

/// 相机跟随叠加层几何与屏幕标签锚点
#[derive(Debug, Clone, PartialEq)]
pub struct MeasurementOverlayAnchor {
    pub record_index: usize,
    pub label: String,
    pub world_anchor: [f32; 3],
    pub screen_anchor: Option<(u32, u32)>,
    pub world_segments: Vec<([f32; 3], [f32; 3])>,
    pub screen_segments: Vec<((u32, u32), (u32, u32))>,
}

#[derive(Debug, Default)]
pub struct MeasurementPanel {
    pub mode: MeasureKind,
    pub use_pbc: bool,
    pub pending_atoms: Vec<AtomId>,
    pub records: Vec<MeasurementRecord>,
    pub last_error: Option<String>,
    pub last_copied_csv_row: Option<String>,
}

impl MeasurementPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_mode(&mut self, mode: MeasureKind) {
        if self.mode != mode {
            self.mode = mode;
            self.pending_atoms.clear();
            self.last_error = None;
        }
    }

    /// 校验一组原子 ID 是否满足当前测量模式（拒绝数量不符或重复原子，返回可读提示）
    pub fn validate_atom_list(&self, ids: &[AtomId]) -> Result<(), String> {
        let required = self.mode.required_atoms();
        if ids.len() != required {
            return Err(format!(
                "{} measurement requires exactly {} distinct atoms, but {} selected.",
                self.mode.label(),
                required,
                ids.len()
            ));
        }
        let mut seen = HashSet::with_capacity(ids.len());
        for &id in ids {
            if !seen.insert(id) {
                return Err(format!(
                    "Duplicate atom AtomId({}) detected; {} requires {} distinct atoms.",
                    id.0,
                    self.mode.label(),
                    required
                ));
            }
        }
        Ok(())
    }

    /// 检查当前 `SelectionSet` 是否满足测量前提，不满足时用于禁用按钮并显示提示
    pub fn can_measure_selection(&self, selection: &SelectionSet) -> Result<Vec<AtomId>, String> {
        let ids: Vec<AtomId> = selection.iter().collect();
        self.validate_atom_list(&ids)?;
        Ok(ids)
    }

    /// 基于当前明确有序原子列表执行权威 f64 测量（绝不使用 GPU 量化 u16 坐标）
    pub fn measure_atoms(
        &mut self,
        mol: &Molecule,
        ids: &[AtomId],
    ) -> Result<&MeasurementRecord, String> {
        self.last_error = None;
        if let Err(msg) = self.validate_atom_list(ids) {
            self.last_error = Some(msg.clone());
            return Err(msg);
        }
        let res = match self.mode {
            MeasureKind::Distance => measure_molecule_distance(mol, ids[0], ids[1], self.use_pbc),
            MeasureKind::Angle => measure_molecule_angle(mol, ids[0], ids[1], ids[2], self.use_pbc),
            MeasureKind::Dihedral => {
                measure_molecule_dihedral(mol, ids[0], ids[1], ids[2], ids[3], self.use_pbc)
            }
        };
        match res {
            Ok(val) => {
                let rec = MeasurementRecord {
                    kind: self.mode,
                    atom_ids: ids.iter().map(|a| a.0).collect(),
                    value: val,
                    unit: self.mode.unit().to_string(),
                    use_pbc: self.use_pbc,
                    source_sha256: mol
                        .source_sha256
                        .clone()
                        .unwrap_or_else(|| "unknown".to_string()),
                };
                self.records.push(rec);
                self.records
                    .last()
                    .ok_or_else(|| "Measurement record insertion failed".to_string())
            }
            Err(e) => {
                let msg = e.to_string();
                self.last_error = Some(msg.clone());
                Err(msg)
            }
        }
    }

    /// 基于 `SelectionSet` 一键测量（选择数量不符合要求时返回可读错误并拒绝写入）
    pub fn measure_from_selection(
        &mut self,
        mol: &Molecule,
        selection: &SelectionSet,
    ) -> Result<&MeasurementRecord, String> {
        let ids = match self.can_measure_selection(selection) {
            Ok(v) => v,
            Err(msg) => {
                self.last_error = Some(msg.clone());
                return Err(msg);
            }
        };
        self.measure_atoms(mol, &ids)
    }

    /// 推入一个点选原子；凑齐所需数量后自动从真实 Molecule f64 坐标计算并保存
    pub fn push_atom(
        &mut self,
        mol: &Molecule,
        atom_id: AtomId,
    ) -> Result<Option<&MeasurementRecord>, MeasureError> {
        self.last_error = None;
        self.pending_atoms.push(atom_id);
        let needed = self.mode.required_atoms();
        if self.pending_atoms.len() < needed {
            return Ok(None);
        }

        let ids: Vec<AtomId> = self.pending_atoms.drain(..needed).collect();
        let res = match self.mode {
            MeasureKind::Distance => measure_molecule_distance(mol, ids[0], ids[1], self.use_pbc),
            MeasureKind::Angle => measure_molecule_angle(mol, ids[0], ids[1], ids[2], self.use_pbc),
            MeasureKind::Dihedral => {
                measure_molecule_dihedral(mol, ids[0], ids[1], ids[2], ids[3], self.use_pbc)
            }
        };

        match res {
            Ok(val) => {
                let rec = MeasurementRecord {
                    kind: self.mode,
                    atom_ids: ids.into_iter().map(|a| a.0).collect(),
                    value: val,
                    unit: self.mode.unit().to_string(),
                    use_pbc: self.use_pbc,
                    source_sha256: mol
                        .source_sha256
                        .clone()
                        .unwrap_or_else(|| "unknown".to_string()),
                };
                self.records.push(rec);
                Ok(self.records.last())
            }
            Err(e) => {
                // 退化、重复或越界几何绝不写入成功记录
                self.last_error = Some(e.to_string());
                Err(e)
            }
        }
    }

    /// 计算所有测量结果跟随当前相机投影的 3D 线段与屏幕标签锚点
    pub fn project_overlay_anchors(
        &self,
        mol: &Molecule,
        camera: &Camera,
        viewport_width: u32,
        viewport_height: u32,
    ) -> Vec<MeasurementOverlayAnchor> {
        let mut anchors = Vec::with_capacity(self.records.len());
        for (idx, rec) in self.records.iter().enumerate() {
            let mut pts: Vec<[f32; 3]> = Vec::with_capacity(rec.atom_ids.len());
            for &aid in &rec.atom_ids {
                let i = aid as usize;
                if i < mol.atoms.len() {
                    pts.push([
                        mol.atoms.positions[i * 3] as f32,
                        mol.atoms.positions[i * 3 + 1] as f32,
                        mol.atoms.positions[i * 3 + 2] as f32,
                    ]);
                }
            }
            if pts.len() < 2 {
                continue;
            }
            let world_anchor = if pts.len() == 3 {
                // 键角文字锚定在顶点原子附近
                pts[1]
            } else {
                // 距离/二面角文字锚定在几何中点
                let inv = 1.0 / (pts.len() as f32);
                let mut sum = [0.0f32; 3];
                for p in &pts {
                    sum[0] += p[0];
                    sum[1] += p[1];
                    sum[2] += p[2];
                }
                [sum[0] * inv, sum[1] * inv, sum[2] * inv]
            };

            let mut world_segments = Vec::with_capacity(pts.len() - 1);
            let mut screen_segments = Vec::new();
            for win in pts.windows(2) {
                world_segments.push((win[0], win[1]));
                if let (Some(a), Some(b)) = (
                    camera.world_to_screen(win[0], viewport_width, viewport_height),
                    camera.world_to_screen(win[1], viewport_width, viewport_height),
                ) {
                    screen_segments.push((a, b));
                }
            }

            anchors.push(MeasurementOverlayAnchor {
                record_index: idx,
                label: rec.overlay_label(),
                world_anchor,
                screen_anchor: camera.world_to_screen(
                    world_anchor,
                    viewport_width,
                    viewport_height,
                ),
                world_segments,
                screen_segments,
            });
        }
        anchors
    }

    /// 导出可持久化到 `.mproj` 工程的测量列表
    pub fn to_saved_measurements(&self) -> Vec<SavedMeasurement> {
        self.records
            .iter()
            .map(MeasurementRecord::to_saved)
            .collect()
    }

    /// 从 `.mproj` 工程记录恢复测量列表
    pub fn restore_from_project(&mut self, saved: &[SavedMeasurement], source_sha256: &str) {
        self.records = saved
            .iter()
            .map(|s| MeasurementRecord::from_saved(s, source_sha256))
            .collect();
        self.pending_atoms.clear();
        self.last_error = None;
    }

    pub fn clear_records(&mut self) {
        self.records.clear();
        self.pending_atoms.clear();
        self.last_error = None;
    }

    /// 导出 CSV 字符串（包含 source_sha256、单位与 PBC 策略）
    pub fn to_csv(&self) -> String {
        let mut out = String::from("kind,atoms,value,unit,pbc,source_sha256\n");
        for r in &self.records {
            out.push_str(&r.to_csv_row());
            out.push('\n');
        }
        out
    }

    pub fn export_csv(&self, path: &Path) -> std::io::Result<()> {
        std::fs::write(path, self.to_csv())
    }

    pub fn render_ui(&mut self, ui: &mut egui::Ui, molecule: Option<&Molecule>) {
        self.render_ui_localized(ui, molecule, false);
    }

    pub fn render_ui_localized(
        &mut self,
        ui: &mut egui::Ui,
        _molecule: Option<&Molecule>,
        zh: bool,
    ) {
        ui.label(
            egui::RichText::new(if zh {
                "步骤：① 选模式 → ② 在 3D 画布左键依次点击原子 → ③ 自动标注并支持复制 CSV"
            } else {
                "Steps: 1. Pick mode -> 2. Left-click atoms in 3D canvas -> 3. Read & copy CSV"
            })
            .small()
            .weak(),
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(
                    self.mode == MeasureKind::Distance,
                    if zh { "距离 (2原子)" } else { "Dist (2)" },
                )
                .clicked()
            {
                self.set_mode(MeasureKind::Distance);
            }
            if ui
                .selectable_label(
                    self.mode == MeasureKind::Angle,
                    if zh { "键角 (3原子)" } else { "Angle (3)" },
                )
                .clicked()
            {
                self.set_mode(MeasureKind::Angle);
            }
            if ui
                .selectable_label(
                    self.mode == MeasureKind::Dihedral,
                    if zh { "二面角 (4原子)" } else { "Dihedral (4)" },
                )
                .clicked()
            {
                self.set_mode(MeasureKind::Dihedral);
            }
        });
        ui.checkbox(
            &mut self.use_pbc,
            if zh {
                "启用周期性最小镜像 (PBC)"
            } else {
                "Use PBC (Minimum Image)"
            },
        );
        ui.horizontal_wrapped(|ui| {
            ui.label(if zh {
                format!(
                    "已点选: {}/{}",
                    self.pending_atoms.len(),
                    self.mode.required_atoms()
                )
            } else {
                format!(
                    "Picked: {}/{}",
                    self.pending_atoms.len(),
                    self.mode.required_atoms()
                )
            });
            let mut remove_idx: Option<usize> = None;
            for (idx, aid) in self.pending_atoms.iter().enumerate() {
                if ui
                    .small_button(format!("#{} ×", aid.0))
                    .on_hover_text(if zh { "点击移除此待测原子" } else { "Remove picked atom" })
                    .clicked()
                {
                    remove_idx = Some(idx);
                }
            }
            if let Some(ri) = remove_idx {
                self.pending_atoms.remove(ri);
            }
        });
        let ready = self.pending_atoms.len() == self.mode.required_atoms();
        if !ready {
            let kind_zh = match self.mode {
                MeasureKind::Distance => "距离",
                MeasureKind::Angle => "键角",
                MeasureKind::Dihedral => "二面角",
            };
            ui.small(if zh {
                format!(
                    "请在 3D 视口再点击 {} 个不重复原子以测量{} ({})",
                    self.mode.required_atoms().saturating_sub(self.pending_atoms.len()),
                    kind_zh,
                    self.mode.unit()
                )
            } else {
                format!(
                    "Select {} distinct atoms to measure {} ({})",
                    self.mode.required_atoms(),
                    self.mode.label(),
                    self.mode.unit()
                )
            });
        }
        if let Some(err) = &self.last_error {
            ui.colored_label(egui::Color32::from_rgb(240, 100, 100), err);
        }
        if ui
            .button(if zh { "清空测量记录" } else { "Clear Measurements" })
            .clicked()
        {
            self.clear_records();
        }
        let mut copy_row: Option<String> = None;
        for (idx, r) in self.records.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("#{} {}", idx + 1, r.overlay_label()));
                if ui
                    .small_button(if zh { "复制 CSV" } else { "Copy CSV" })
                    .clicked()
                {
                    let row = r.to_csv_row();
                    ui.ctx().copy_text(row.clone());
                    copy_row = Some(row);
                }
            });
        }
        if copy_row.is_some() {
            self.last_copied_csv_row = copy_row;
        }
    }
}
