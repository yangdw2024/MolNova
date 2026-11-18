//! Measurement Panel — 几何测量面板与 CSV 导出
//!
//! 满足 F3-05 规范契约：
//! - 支持 2/3/4 原子点选测量距离（Å）、键角（°）、二面角（°）
//! - 周期性边界条件（PBC）开关
//! - 错误/退化几何（Degenerate）绝不写入成功记录
//! - 支持 CSV 导出并完整保留 source_sha256、单位与 PBC 策略

use molnova_core::atom::AtomId;
use molnova_core::measurement::{
    MeasureError, measure_molecule_angle, measure_molecule_dihedral, measure_molecule_distance,
};
use molnova_core::molecule::Molecule;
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

#[derive(Debug, Default)]
pub struct MeasurementPanel {
    pub mode: MeasureKind,
    pub use_pbc: bool,
    pub pending_atoms: Vec<AtomId>,
    pub records: Vec<MeasurementRecord>,
    pub last_error: Option<String>,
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

    /// 推入一个点选原子；凑齐所需数量后自动从真实 Molecule 计算并保存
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
                // 退化或越界几何绝不写入成功记录
                self.last_error = Some(e.to_string());
                Err(e)
            }
        }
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
            let atoms_str = r
                .atom_ids
                .iter()
                .map(|id| id.to_string())
                .collect::<Vec<_>>()
                .join("-");
            out.push_str(&format!(
                "{},{},{:.6},{},{},{}\n",
                r.kind.label(),
                atoms_str,
                r.value,
                r.unit,
                r.use_pbc,
                r.source_sha256
            ));
        }
        out
    }

    pub fn export_csv(&self, path: &Path) -> std::io::Result<()> {
        std::fs::write(path, self.to_csv())
    }

    pub fn render_ui(&mut self, ui: &mut egui::Ui, _molecule: Option<&Molecule>) {
        ui.collapsing("Measurements", |ui| {
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(self.mode == MeasureKind::Distance, "Dist (2)")
                    .clicked()
                {
                    self.set_mode(MeasureKind::Distance);
                }
                if ui
                    .selectable_label(self.mode == MeasureKind::Angle, "Angle (3)")
                    .clicked()
                {
                    self.set_mode(MeasureKind::Angle);
                }
                if ui
                    .selectable_label(self.mode == MeasureKind::Dihedral, "Dihedral (4)")
                    .clicked()
                {
                    self.set_mode(MeasureKind::Dihedral);
                }
            });
            ui.checkbox(&mut self.use_pbc, "Use PBC (Minimum Image)");
            ui.label(format!(
                "Picked: {}/{}",
                self.pending_atoms.len(),
                self.mode.required_atoms()
            ));
            if let Some(err) = &self.last_error {
                ui.colored_label(egui::Color32::from_rgb(240, 100, 100), err);
            }
            if ui.button("Clear Measurements").clicked() {
                self.clear_records();
            }
            for (idx, r) in self.records.iter().enumerate() {
                ui.label(format!(
                    "#{} {} {:?}: {:.4} {} (PBC={})",
                    idx + 1,
                    r.kind.label(),
                    r.atom_ids,
                    r.value,
                    r.unit,
                    r.use_pbc
                ));
            }
        });
    }
}
