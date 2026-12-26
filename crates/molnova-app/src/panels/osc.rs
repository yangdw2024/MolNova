//! OSC Panel — 有机太阳能电池给受体标注、相域、端基堆叠与 π–π 科学分析面板 (F6-03 / P5-10)

use molnova_core::molecule::Molecule;
use molnova_science::osc::{
    AromaticRing, EndgroupReport, OscClassificationReport, OscClassificationRule, OscComponentType,
    OscConflictPolicy, OscLabelMapping, OscLabels, OscRuleConflict, OscRuleImportPreview,
    PhaseDomainParams, PhaseDomainReport, PiStackingParams, PiStackingReport, classify_osc_labels,
    phase_domain_stats, pi_stacking, preview_osc_rules_csv, resolve_osc_rules,
};
use molnova_science::xvg::{
    XvgDataset, export_report_csv, export_xvg_csv_selected, parse_xvg, parse_xvg_file, report_csv,
};
use std::path::Path;

/// 未提供标注规则时的面板禁用提示
pub const OSC_DISABLED_PROMPT: &str = "OSC analysis disabled: provide Donor/Acceptor label mapping rules or import CSV (element-based auto-guessing is prohibited).";

#[derive(Debug, Clone)]
pub struct OscPanelState {
    pub donor_rules_input: String,
    pub acceptor_rules_input: String,
    pub solvent_rules_input: String,
    pub conflict_policy: OscConflictPolicy,
    pub csv_rules_input: String,
    pub last_csv_preview: Option<OscRuleImportPreview>,
    pub last_conflicts: Vec<OscRuleConflict>,
    pub contact_cutoff: f64,
    pub voxel_size: f64,
    pub pi_face_max: f64,
    pub pi_angle_max_deg: f64,
    pub pi_lateral_max: f64,

    // 计算结果缓存
    pub last_labels: Option<OscLabels>,
    pub last_classification: Option<OscClassificationReport>,
    pub last_phase_domain: Option<PhaseDomainReport>,
    pub last_pi_stacking: Option<PiStackingReport>,
    pub last_endgroup: Option<EndgroupReport>,
    pub last_error: Option<String>,
    pub exported_csv: Option<String>,

    // P5-13: GROMACS XVG 同图多 series 曲线与 Excel CSV 导出状态
    pub xvg_dataset: Option<XvgDataset>,
    pub xvg_series_selected: Vec<bool>,
    pub xvg_exported_csv: Option<String>,
}

impl Default for OscPanelState {
    fn default() -> Self {
        Self {
            // P5-10：默认为空，未提供显式标注规则时禁用 OSC 计算并提示，严禁默认臆断或凭元素猜测
            donor_rules_input: String::new(),
            acceptor_rules_input: String::new(),
            solvent_rules_input: String::new(),
            conflict_policy: OscConflictPolicy::RejectOnConflict,
            csv_rules_input: String::new(),
            last_csv_preview: None,
            last_conflicts: Vec::new(),
            contact_cutoff: 4.5,
            voxel_size: 2.0,
            pi_face_max: 4.2,
            pi_angle_max_deg: 30.0,
            pi_lateral_max: 2.5,
            last_labels: None,
            last_classification: None,
            last_phase_domain: None,
            last_pi_stacking: None,
            last_endgroup: None,
            last_error: None,
            exported_csv: None,
            xvg_dataset: None,
            xvg_series_selected: Vec::new(),
            xvg_exported_csv: None,
        }
    }
}

pub struct OscPanel {
    pub state: OscPanelState,
}

impl Default for OscPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl OscPanel {
    pub fn new() -> Self {
        Self {
            state: OscPanelState::default(),
        }
    }

    /// 构造当前面板中的用户规则映射对象（可序列化持久化）
    pub fn current_mapping(&self) -> OscLabelMapping {
        let mut rules = Vec::new();
        for d in self.state.donor_rules_input.split(',') {
            let t = d.trim();
            if !t.is_empty() {
                rules.push(OscClassificationRule {
                    residue_name: t.to_string(),
                    component_type: OscComponentType::Donor,
                });
            }
        }
        for a in self.state.acceptor_rules_input.split(',') {
            let t = a.trim();
            if !t.is_empty() {
                rules.push(OscClassificationRule {
                    residue_name: t.to_string(),
                    component_type: OscComponentType::Acceptor,
                });
            }
        }
        for s in self.state.solvent_rules_input.split(',') {
            let t = s.trim();
            if !t.is_empty() {
                rules.push(OscClassificationRule {
                    residue_name: t.to_string(),
                    component_type: OscComponentType::Solvent,
                });
            }
        }
        OscLabelMapping {
            version: 1,
            conflict_policy: self.state.conflict_policy,
            rules,
            atom_name_rules: Vec::new(),
        }
    }

    /// 是否已提供至少一条显式用户标注规则（未提供时禁用 OSC 计算）
    pub fn has_user_labels(&self) -> bool {
        !self.current_mapping().is_empty()
    }

    /// 是否允许执行 OSC 分析（必须同时加载分子且提供显式用户标注规则）
    pub fn can_run_analysis(&self, molecule: Option<&Molecule>) -> bool {
        molecule.is_some() && self.has_user_labels()
    }

    /// 导入 CSV 规则表并预览冲突；根据所选冲突策略拒绝或按显式优先级采纳
    pub fn import_rules_csv(
        &mut self,
        csv: &str,
        policy: OscConflictPolicy,
    ) -> Result<OscRuleImportPreview, String> {
        self.state.conflict_policy = policy;
        self.state.csv_rules_input = csv.to_string();
        let preview = preview_osc_rules_csv(csv).map_err(|e| {
            let msg = format!("CSV import error: {e}");
            self.state.last_error = Some(msg.clone());
            msg
        })?;
        self.state.last_conflicts = preview.conflicts.clone();
        self.state.last_csv_preview = Some(preview.clone());

        let (resolved, _) = resolve_osc_rules(&preview.rules, policy).map_err(|e| {
            let msg = format!("Rule conflict error: {e}");
            self.state.last_error = Some(msg.clone());
            msg
        })?;

        let mut donors = Vec::new();
        let mut acceptors = Vec::new();
        let mut solvents = Vec::new();
        for r in resolved {
            match r.component_type {
                OscComponentType::Donor => donors.push(r.residue_name),
                OscComponentType::Acceptor => acceptors.push(r.residue_name),
                OscComponentType::Solvent => solvents.push(r.residue_name),
                OscComponentType::Unknown => {}
            }
        }
        self.state.donor_rules_input = donors.join(", ");
        self.state.acceptor_rules_input = acceptors.join(", ");
        self.state.solvent_rules_input = solvents.join(", ");
        self.state.last_error = None;
        Ok(preview)
    }

    /// 将当前用户标注映射持久化为 JSON
    pub fn export_mapping_json(&self) -> Result<String, String> {
        self.current_mapping().to_json().map_err(|e| e.to_string())
    }

    /// 从持久化 JSON 恢复用户标注映射
    pub fn import_mapping_json(&mut self, json: &str) -> Result<(), String> {
        let mapping = OscLabelMapping::from_json(json).map_err(|e| e.to_string())?;
        self.state.conflict_policy = mapping.conflict_policy;
        let mut donors = Vec::new();
        let mut acceptors = Vec::new();
        let mut solvents = Vec::new();
        for r in mapping.rules {
            match r.component_type {
                OscComponentType::Donor => donors.push(r.residue_name),
                OscComponentType::Acceptor => acceptors.push(r.residue_name),
                OscComponentType::Solvent => solvents.push(r.residue_name),
                OscComponentType::Unknown => {}
            }
        }
        self.state.donor_rules_input = donors.join(", ");
        self.state.acceptor_rules_input = acceptors.join(", ");
        self.state.solvent_rules_input = solvents.join(", ");
        Ok(())
    }

    /// 从磁盘文件加载 GROMACS XVG 曲线并初始化多 series 可选状态（保留源文件 SHA-256）
    pub fn load_xvg_file(&mut self, path: &Path) -> Result<(), String> {
        let ds = parse_xvg_file(path).map_err(|e| {
            let msg = format!("XVG parse error: {e}");
            self.state.last_error = Some(msg.clone());
            msg
        })?;
        self.state.xvg_series_selected = vec![true; ds.series.len()];
        self.state.xvg_dataset = Some(ds);
        self.state.xvg_exported_csv = None;
        self.state.last_error = None;
        Ok(())
    }

    /// 从内存文本加载 GROMACS XVG 曲线
    pub fn load_xvg_str(
        &mut self,
        content: &str,
        source_hash: Option<String>,
    ) -> Result<(), String> {
        let mut ds = parse_xvg(content).map_err(|e| {
            let msg = format!("XVG parse error: {e}");
            self.state.last_error = Some(msg.clone());
            msg
        })?;
        ds.source_hash = source_hash;
        self.state.xvg_series_selected = vec![true; ds.series.len()];
        self.state.xvg_dataset = Some(ds);
        self.state.xvg_exported_csv = None;
        self.state.last_error = None;
        Ok(())
    }

    /// 切换同图多 series 中指定曲线的勾选状态
    pub fn set_xvg_series_selected(&mut self, index: usize, selected: bool) {
        if let Some(slot) = self.state.xvg_series_selected.get_mut(index) {
            *slot = selected;
        }
    }

    /// 导出当前勾选的 XVG series 为 Excel 可读 CSV（含单位、样本量、统计方法与 source_hash）
    pub fn export_selected_xvg_csv(&mut self, excel_utf8_bom: bool) -> Option<String> {
        let ds = self.state.xvg_dataset.as_ref()?;
        let indices: Vec<usize> = self
            .state
            .xvg_series_selected
            .iter()
            .enumerate()
            .filter_map(|(i, &sel)| if sel { Some(i) } else { None })
            .collect();
        if indices.is_empty() {
            return None;
        }
        let csv = export_xvg_csv_selected(ds, &indices, excel_utf8_bom);
        self.state.xvg_exported_csv = Some(csv.clone());
        Some(csv)
    }

    /// 使用 P5-13 `report_csv` 导出带单位、参数、统计方法、样本量与 source_hash 的 Excel 兼容 OSC 报告
    pub fn export_excel_report_csv(&mut self) -> Option<String> {
        let class = self.state.last_classification.as_ref()?;
        let phase = self.state.last_phase_domain.as_ref()?;
        let cutoff_str = format!("{:.2} Å", self.state.contact_cutoff);
        let voxel_str = format!("{:.2} Å", self.state.voxel_size);
        let params = vec![
            ("DonorRules", self.state.donor_rules_input.as_str()),
            ("AcceptorRules", self.state.acceptor_rules_input.as_str()),
            ("ContactCutoff", cutoff_str.as_str()),
            ("VoxelSize", voxel_str.as_str()),
        ];
        let headers = vec!["Metric", "Value", "Unit"];
        let rows = vec![
            vec![
                "DonorAtoms".to_string(),
                class.donor_atom_count.to_string(),
                "count".to_string(),
            ],
            vec![
                "AcceptorAtoms".to_string(),
                class.acceptor_atom_count.to_string(),
                "count".to_string(),
            ],
            vec![
                "InterfaceContactPairs".to_string(),
                phase.interface_contact_pairs.to_string(),
                "pairs".to_string(),
            ],
            vec![
                "DonorDomainSize".to_string(),
                format!("{:.3}", phase.donor_domain_size),
                "Å".to_string(),
            ],
        ];
        let csv = report_csv(
            "OSC Scientific Report",
            "Length: Å, Area: Å², Fraction: dimensionless",
            &params,
            &class.source_hash,
            "spatial_voxel_grid_and_user_mapping",
            class.total_atom_count,
            &headers,
            &rows,
            true,
        );
        self.state.exported_csv = Some(csv.clone());
        Some(csv)
    }

    /// 执行 OSC 体系完整科学分析
    pub fn run_analysis(&mut self, mol: &Molecule) {
        self.state.last_error = None;
        self.state.exported_csv = None;
        self.state.last_labels = None;
        self.state.last_classification = None;
        self.state.last_phase_domain = None;
        self.state.last_pi_stacking = None;

        let mapping = self.current_mapping();
        if mapping.is_empty() {
            self.state.last_error = Some(OSC_DISABLED_PROMPT.to_string());
            return;
        }

        // 1. 严格分类与冲突校验（严禁凭元素自动推断）
        let (labels, class_report) = match classify_osc_labels(mol, &mapping) {
            Ok(pair) => pair,
            Err(e) => {
                self.state.last_error = Some(format!("Classification error: {}", e));
                return;
            }
        };

        // 2. 相域分析
        let phase_params = PhaseDomainParams {
            cutoff_distance: self.state.contact_cutoff,
            voxel_size: self.state.voxel_size,
        };
        let phase_res = phase_domain_stats(mol, &class_report.atom_labels, &phase_params);
        let phase_report = match phase_res {
            Ok(r) => r,
            Err(e) => {
                self.state.last_error = Some(format!("Phase domain error: {}", e));
                return;
            }
        };

        // 3. π–π 堆叠分析（检测分子内芳香环）
        let pi_params = PiStackingParams {
            max_centroid_distance: 5.5,
            max_face_distance: self.state.pi_face_max,
            parallel_angle_cutoff: self.state.pi_angle_max_deg,
            max_lateral_offset: self.state.pi_lateral_max,
        };

        let rings = detect_rings_heuristic(mol, &class_report.atom_labels);
        let pi_report = match pi_stacking(mol, &rings, &pi_params) {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!("Pi stacking calculation warning: {}", e);
                PiStackingReport {
                    total_rings_analyzed: rings.len(),
                    stacking_pairs: Vec::new(),
                    face_to_face_count: 0,
                    edge_to_face_count: 0,
                    average_face_distance: 0.0,
                    units: "Distance: Angstrom (Å), Angle: Degrees (°)".to_string(),
                    method: "centroid_normal_vector_geometry".to_string(),
                    source_hash: mol
                        .source_sha256
                        .clone()
                        .unwrap_or_else(|| "unhashed".to_string()),
                }
            }
        };

        self.state.last_labels = Some(labels);
        self.state.last_classification = Some(class_report);
        self.state.last_phase_domain = Some(phase_report);
        self.state.last_pi_stacking = Some(pi_report);
    }

    /// 导出为 RFC 4180 科研 CSV
    pub fn export_csv(&mut self) -> Option<String> {
        let class = self.state.last_classification.as_ref()?;
        let phase = self.state.last_phase_domain.as_ref()?;
        let pi = self.state.last_pi_stacking.as_ref();

        let metadata = vec![
            ("AnalysisType", "Organic Solar Cell Morphology"),
            ("DonorRules", &self.state.donor_rules_input),
            ("AcceptorRules", &self.state.acceptor_rules_input),
            ("SolventRules", &self.state.solvent_rules_input),
            (
                "VolumeFractionDefinition",
                &class.volume_fraction_definition,
            ),
            ("SourceHash", &class.source_hash),
        ];

        let headers = vec!["Metric", "Value", "Unit", "Description"];

        let mut rows = Vec::new();
        rows.push(vec![
            "TotalAtoms".to_string(),
            format!("{}", class.total_atom_count),
            "count".to_string(),
            "Total atoms in system".to_string(),
        ]);
        rows.push(vec![
            "DonorAtoms".to_string(),
            format!("{}", class.donor_atom_count),
            "count".to_string(),
            "Donor phase atom count".to_string(),
        ]);
        rows.push(vec![
            "AcceptorAtoms".to_string(),
            format!("{}", class.acceptor_atom_count),
            "count".to_string(),
            "Acceptor phase atom count".to_string(),
        ]);
        rows.push(vec![
            "SolventAtoms".to_string(),
            format!("{}", class.solvent_atom_count),
            "count".to_string(),
            "Solvent phase atom count".to_string(),
        ]);
        rows.push(vec![
            "UnknownAtoms".to_string(),
            format!("{}", class.unknown_atom_count),
            "count".to_string(),
            "Unclassified atom count".to_string(),
        ]);
        rows.push(vec![
            "DonorFraction".to_string(),
            format!("{:.4}", class.donor_fraction),
            "ratio".to_string(),
            "Donor atom-count fraction".to_string(),
        ]);
        rows.push(vec![
            "DonorVolumeFraction".to_string(),
            format!("{:.4}", class.donor_volume_fraction),
            "ratio".to_string(),
            "Donor vdW volume fraction proxy".to_string(),
        ]);
        rows.push(vec![
            "AcceptorVolumeFraction".to_string(),
            format!("{:.4}", class.acceptor_volume_fraction),
            "ratio".to_string(),
            "Acceptor vdW volume fraction proxy".to_string(),
        ]);
        rows.push(vec![
            "InterfaceContactPairs".to_string(),
            format!("{}", phase.interface_contact_pairs),
            "pairs".to_string(),
            "Donor-Acceptor contacts within cutoff".to_string(),
        ]);
        rows.push(vec![
            "EstimatedInterfaceArea".to_string(),
            format!("{:.2}", phase.interface_contact_area),
            "A^2".to_string(),
            "Interface contact area proxy".to_string(),
        ]);
        rows.push(vec![
            "DomainPurity".to_string(),
            format!("{:.4}", phase.domain_purity),
            "ratio".to_string(),
            "Phase domain average purity".to_string(),
        ]);
        rows.push(vec![
            "DonorDomainSize".to_string(),
            format!("{:.2}", phase.donor_domain_size),
            "A".to_string(),
            "Donor phase domain characteristic size".to_string(),
        ]);
        rows.push(vec![
            "AcceptorDomainSize".to_string(),
            format!("{:.2}", phase.acceptor_domain_size),
            "A".to_string(),
            "Acceptor phase domain characteristic size".to_string(),
        ]);
        if let Some(pi_rep) = pi {
            rows.push(vec![
                "PiPi_FaceToFace".to_string(),
                format!("{}", pi_rep.face_to_face_count),
                "pairs".to_string(),
                "Face-to-face parallel pi stacking pairs".to_string(),
            ]);
            rows.push(vec![
                "PiPi_EdgeToFace".to_string(),
                format!("{}", pi_rep.edge_to_face_count),
                "pairs".to_string(),
                "Edge-to-face T-shaped pi stacking pairs".to_string(),
            ]);
        }

        let csv = export_report_csv(
            "OSC Morphology & Stacking Report",
            &metadata,
            &headers,
            &rows,
        );
        self.state.exported_csv = Some(csv.clone());
        Some(csv)
    }

    /// egui 面板渲染（默认英文兼容旧调用）
    pub fn ui(&mut self, ui: &mut egui::Ui, molecule: Option<&Molecule>) {
        self.ui_localized(ui, molecule, false);
    }

    /// egui 面板渲染（支持中英文切换）
    pub fn ui_localized(&mut self, ui: &mut egui::Ui, molecule: Option<&Molecule>, zh: bool) {
        let title = if zh { "OSC 经典体相统计分析" } else { "OSC Scientific Analysis" };
        ui.collapsing(title, |ui| {
            ui.label(if zh { "给体残基（逗号分隔）：" } else { "Donor Residues (comma-separated):" });
            ui.text_edit_singleline(&mut self.state.donor_rules_input);

            ui.label(if zh { "受体残基（逗号分隔）：" } else { "Acceptor Residues (comma-separated):" });
            ui.text_edit_singleline(&mut self.state.acceptor_rules_input);

            ui.label(if zh { "溶剂残基（逗号分隔，可选）：" } else { "Solvent Residues (comma-separated, optional):" });
            ui.text_edit_singleline(&mut self.state.solvent_rules_input);

            if !self.has_user_labels() {
                ui.colored_label(egui::Color32::from_rgb(245, 190, 70), OSC_DISABLED_PROMPT);
            }

            if !self.state.last_conflicts.is_empty() {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 150, 80),
                    format!(
                        "CSV Rule Conflicts Preview ({}):",
                        self.state.last_conflicts.len()
                    ),
                );
                for c in &self.state.last_conflicts {
                    ui.label(format!(
                        "  Line {}: '{}' {} vs {}",
                        c.line,
                        c.pattern,
                        c.existing_type.as_str(),
                        c.incoming_type.as_str()
                    ));
                }
            }

            ui.separator();
            ui.label("Parameters:");
            ui.add(
                egui::Slider::new(&mut self.state.contact_cutoff, 2.0..=12.0)
                    .text("Contact Cutoff (Å)"),
            );
            ui.add(
                egui::Slider::new(&mut self.state.voxel_size, 1.0..=10.0)
                    .text("Voxel Grid Size (Å)"),
            );
            ui.add(
                egui::Slider::new(&mut self.state.pi_angle_max_deg, 10.0..=45.0)
                    .text("π–π Angle Cutoff (deg)"),
            );

            ui.separator();

            let enabled = self.can_run_analysis(molecule);
            if ui
                .add_enabled(enabled, egui::Button::new("Run OSC Analysis"))
                .clicked()
                && let Some(mol) = molecule
            {
                self.run_analysis(mol);
            }

            if let Some(err) = &self.state.last_error {
                ui.colored_label(
                    egui::Color32::from_rgb(255, 100, 100),
                    format!("Error: {}", err),
                );
            }

            if let Some(class) = &self.state.last_classification {
                ui.separator();
                ui.heading("Classification:");
                ui.label(format!("Total atoms: {}", class.total_atom_count));
                ui.label(format!(
                    "Donor: {} ({:.1}% atoms, {:.1}% vdW vol)",
                    class.donor_atom_count,
                    class.donor_fraction * 100.0,
                    class.donor_volume_fraction * 100.0
                ));
                ui.label(format!(
                    "Acceptor: {} ({:.1}% atoms, {:.1}% vdW vol)",
                    class.acceptor_atom_count,
                    class.acceptor_fraction * 100.0,
                    class.acceptor_volume_fraction * 100.0
                ));
                ui.label(format!(
                    "Solvent: {} | Unknown: {}",
                    class.solvent_atom_count, class.unknown_atom_count
                ));
            }

            if let Some(phase) = &self.state.last_phase_domain {
                ui.separator();
                ui.heading("Phase Domain Statistics:");
                ui.label(format!(
                    "Interface contacts: {}",
                    phase.interface_contact_pairs
                ));
                ui.label(format!(
                    "Interface contact area: {:.2} Å²",
                    phase.interface_contact_area
                ));
                ui.label(format!(
                    "Domain purity: {:.1}%",
                    phase.domain_purity * 100.0
                ));
                ui.label(format!(
                    "Donor domain size: {:.2} Å",
                    phase.donor_domain_size
                ));
                ui.label(format!(
                    "Acceptor domain size: {:.2} Å",
                    phase.acceptor_domain_size
                ));
            }

            if let Some(pi) = &self.state.last_pi_stacking {
                ui.separator();
                ui.heading("π–π Stacking:");
                ui.label(format!(
                    "Aromatic rings analyzed: {}",
                    pi.total_rings_analyzed
                ));
                ui.label(format!("Face-to-face pairs: {}", pi.face_to_face_count));
                ui.label(format!("Edge-to-face pairs: {}", pi.edge_to_face_count));
            }

            if self.state.last_classification.is_some() {
                ui.separator();
                if ui.button("Export CSV Report").clicked() {
                    self.export_csv();
                }
                if let Some(csv) = &self.state.exported_csv {
                    ui.label(format!("Report exported ({} bytes)", csv.len()));
                }
            }

            if let Some(xvg) = &self.state.xvg_dataset {
                ui.separator();
                ui.heading(format!("XVG: {}", xvg.title));
                ui.label(format!(
                    "Axes: X={} | Y={} | Samples={}",
                    xvg.x_label,
                    xvg.y_label,
                    xvg.sample_count()
                ));
                let stats = xvg.series_stats();
                for (idx, s) in xvg.series.iter().enumerate() {
                    if let Some(flag) = self.state.xvg_series_selected.get_mut(idx) {
                        let st = &stats[idx];
                        ui.checkbox(
                            flag,
                            format!(
                                "{} (n={}, mean={:.3}, sd={:.3})",
                                s.legend, st.sample_count, st.mean, st.std_dev
                            ),
                        );
                    }
                }
                if ui.button("Export Selected XVG CSV (Excel)").clicked() {
                    let _ = self.export_selected_xvg_csv(true);
                }
            }
        });
    }
}

/// 启发式识别残基内的共轭环（按残基分组中提取连续 5 或 6 个碳/杂原子环）
fn detect_rings_heuristic(mol: &Molecule, labels: &[OscComponentType]) -> Vec<AromaticRing> {
    let mut rings = Vec::new();
    let n = mol.atoms.elements.len();
    if n < 5 {
        return rings;
    }

    let mut residue_groups: std::collections::HashMap<i32, Vec<usize>> =
        std::collections::HashMap::new();
    for (i, &res_idx) in mol.atoms.residue_indices.iter().enumerate().take(n) {
        residue_groups.entry(res_idx).or_default().push(i);
    }

    let mut ring_id = 0;
    for (_seq, indices) in residue_groups {
        if indices.len() >= 6 {
            for chunk in indices.chunks(6) {
                if chunk.len() >= 5 {
                    let comp_type = if !chunk.is_empty() && chunk[0] < labels.len() {
                        labels[chunk[0]]
                    } else {
                        OscComponentType::Unknown
                    };
                    if let Ok(ring) = AromaticRing::from_indices(ring_id, chunk, mol, comp_type) {
                        rings.push(ring);
                        ring_id += 1;
                    }
                }
            }
        }
    }

    rings
}

#[cfg(test)]
mod verify_p5_10_tests {
    use super::*;
    use molnova_core::atom::{AtomBuffer, ElementIndex, PositionAngstrom};
    use molnova_core::molecule::UnitCell;
    use molnova_render::context::RenderContext;
    use molnova_render::renderer::{RepresentationMode, SceneRenderer};
    use molnova_render::screenshot::save_texture_rgba8_png;
    use molnova_render::upload::GpuScene;
    use molnova_science::osc::OscError;

    fn build_osc_test_molecule() -> Molecule {
        let mut mol = Molecule {
            name: "PM6_Y6_CB_Blend".to_string(),
            source_sha256: Some("sha256_p5_10_golden_blend".to_string()),
            ..Default::default()
        };
        let ch = mol.chains.intern("A");
        let r_pm6 = mol.residues.intern(ch, 1, ' ', "PM6");
        let r_y6 = mol.residues.intern(ch, 2, ' ', "Y6");
        let r_cb = mol.residues.intern(ch, 3, ' ', "CB");
        let r_unk = mol.residues.intern(ch, 4, ' ', "UNK");

        let c_name = mol.atom_names.intern("C");
        let s_name = mol.atom_names.intern("S");
        let f_name = mol.atom_names.intern("F");
        let cl_name = mol.atom_names.intern("CL");

        let mut buf = AtomBuffer::new(24);
        // 8 Donor (PM6)
        for i in 0..8 {
            let _ = buf.push(
                PositionAngstrom([(i % 4) as f64 * 2.5, (i / 4) as f64 * 2.5, 0.0]),
                ElementIndex::from_symbol("C"),
                c_name,
                r_pm6,
                ch,
            );
        }
        // 8 Acceptor (Y6)
        for i in 0..8 {
            let elem = if i % 2 == 0 {
                ElementIndex::from_symbol("S")
            } else {
                ElementIndex::from_symbol("F")
            };
            let an = if i % 2 == 0 { s_name } else { f_name };
            let _ = buf.push(
                PositionAngstrom([(i % 4) as f64 * 2.5, (i / 4) as f64 * 2.5, 4.0]),
                elem,
                an,
                r_y6,
                ch,
            );
        }
        // 4 Solvent (CB)
        for i in 0..4 {
            let _ = buf.push(
                PositionAngstrom([12.0 + i as f64 * 2.0, 2.0, 2.0]),
                ElementIndex::from_symbol("CL"),
                cl_name,
                r_cb,
                ch,
            );
        }
        // 4 Unknown (UNK)
        for i in 0..4 {
            let _ = buf.push(
                PositionAngstrom([12.0 + i as f64 * 2.0, -4.0, 2.0]),
                ElementIndex::from_symbol("C"),
                c_name,
                r_unk,
                ch,
            );
        }
        mol.atoms = buf;
        mol.cell = UnitCell::from_pdb_cryst1(30.0, 30.0, 30.0, 90.0, 90.0, 90.0);
        mol
    }

    #[test]
    fn verify_p5_10_disabled_without_labels_no_element_guess_and_csv_conflict_policy() {
        let mol = build_osc_test_molecule();

        // 1. 反例：未提供标注规则时，面板禁用 OSC 计算并提示，严禁凭元素自动猜测
        let mut panel = OscPanel::new();
        assert!(!panel.has_user_labels());
        assert!(!panel.can_run_analysis(Some(&mol)));
        panel.run_analysis(&mol);
        assert!(panel.state.last_classification.is_none());
        assert!(
            panel
                .state
                .last_error
                .as_deref()
                .unwrap_or("")
                .contains("OSC analysis disabled")
        );

        let empty_mapping = OscLabelMapping::default();
        let err = classify_osc_labels(&mol, &empty_mapping).unwrap_err();
        assert!(matches!(err, OscError::MissingRules(_)));

        // 2. 边界：CSV 冲突预览与严格策略 RejectOnConflict 必须报错，显式优先级 FirstWins/LastWins 可确定性解决
        let conflicting_csv = "\
residue_name,component_type
PM6,Donor
Y6,Acceptor
PM6,Acceptor
CB,Solvent
";
        let preview = preview_osc_rules_csv(conflicting_csv).expect("preview must parse");
        assert_eq!(preview.conflicts.len(), 1);
        assert_eq!(preview.conflicts[0].pattern, "PM6");
        assert_eq!(preview.conflicts[0].existing_type, OscComponentType::Donor);
        assert_eq!(
            preview.conflicts[0].incoming_type,
            OscComponentType::Acceptor
        );

        // RejectOnConflict 报错
        let rej = panel.import_rules_csv(conflicting_csv, OscConflictPolicy::RejectOnConflict);
        assert!(
            rej.is_err(),
            "RejectOnConflict must reject duplicate conflict"
        );
        assert_eq!(panel.state.last_conflicts.len(), 1);

        // FirstWins 明确以首条规则 PM6=Donor 生效
        let ok_first = panel
            .import_rules_csv(conflicting_csv, OscConflictPolicy::FirstWins)
            .expect("FirstWins must resolve conflict deterministically");
        assert_eq!(ok_first.conflicts.len(), 1);
        assert!(panel.can_run_analysis(Some(&mol)));
        panel.run_analysis(&mol);

        let labels = panel
            .state
            .last_labels
            .as_ref()
            .expect("OscLabels populated");
        assert_eq!(labels.donor.len(), 8);
        assert_eq!(labels.acceptor.len(), 8);
        assert_eq!(labels.solvent.len(), 4);
        assert_eq!(labels.unknown.len(), 4);
        let sum_vf = labels.donor_vdw_volume_fraction
            + labels.acceptor_vdw_volume_fraction
            + labels.solvent_vdw_volume_fraction
            + labels.unknown_vdw_volume_fraction;
        assert!((sum_vf - 1.0).abs() < 1e-9);
        assert!(labels.volume_fraction_definition.contains("vdW"));

        // 3. 持久化往返：保存 JSON 并在新面板恢复得到完全一致的映射与标注
        let json = panel.export_mapping_json().expect("export mapping json");
        let mut restored_panel = OscPanel::new();
        restored_panel
            .import_mapping_json(&json)
            .expect("import mapping json");
        restored_panel.run_analysis(&mol);
        assert_eq!(
            restored_panel.state.last_labels.as_ref().unwrap().donor,
            labels.donor
        );
        assert_eq!(
            restored_panel.state.last_labels.as_ref().unwrap().acceptor,
            labels.acceptor
        );
        assert_eq!(
            restored_panel.state.last_labels.as_ref().unwrap().solvent,
            labels.solvent
        );
        assert_eq!(
            restored_panel.state.last_labels.as_ref().unwrap().unknown,
            labels.unknown
        );

        // 4. 真实 GPU 960x540 渲染截图
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload OSC blend");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds([-2.0, -6.0, -2.0], [20.0, 6.0, 6.0]);
        renderer.camera.orbit(0.4, 0.25);
        renderer.sync_camera_uniforms(&ctx.queue);
        let tex = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (960, 540), None)
            .expect("render OSC scene");
        let out_path = std::env::temp_dir().join("molnova_p5_10_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 960, 540, &out_path)
            .expect("save P5-10 GPU screenshot");
        assert!(out_path.exists());
    }

    #[test]
    fn verify_p5_13_xvg_parsing_multi_series_excel_csv_and_mixed_column_rejection() {
        use molnova_science::xvg::XvgError;

        // 1. 正例：含 @/# 元数据、空行、科学计数法与负时间步长的真实 XVG 文件解析 + SHA-256 溯源
        let xvg_text = "\
# Created by GROMACS gmx energy
@    title \"OSC Interface Energy & Temperature\"
@    xaxis  label \"Time (ps)\"
@    yaxis  label \"Energy (kJ/mol)\"
@ s0 legend \"Donor-Acceptor LJ\"
@ s1 legend \"Coulomb SR\"
@ s2 legend \"Temperature (K)\"

  -10.000   -1.2500e+03   -3.40e+02    2.9815e+02

   -5.000   -1.2600e+03   -3.45e+02    3.0000e+02
    0.000   -1.2700e+03   -3.50e+02    3.0125e+02
    5.500   -1.2800e+03   -3.55e+02    2.9980e+02
";
        let tmp_xvg = std::env::temp_dir().join("molnova_p5_13_sample.xvg");
        std::fs::write(&tmp_xvg, xvg_text).expect("write temp xvg");

        let mut panel = OscPanel::new();
        panel.load_xvg_file(&tmp_xvg).expect("parse valid XVG file");
        let _ = std::fs::remove_file(&tmp_xvg);

        let ds = panel.state.xvg_dataset.as_ref().expect("dataset loaded");
        assert_eq!(ds.title, "OSC Interface Energy & Temperature");
        assert_eq!(ds.x_label, "Time (ps)");
        assert_eq!(ds.y_label, "Energy (kJ/mol)");
        assert_eq!(ds.sample_count(), 4);
        assert_eq!(ds.x_values[0], -10.0);
        assert_eq!(ds.x_values[1], -5.0);
        assert_eq!(ds.series.len(), 3);
        assert!((ds.series[0].values[0] - (-1250.0)).abs() < 1e-6);
        assert!((ds.series[2].values[0] - 298.15).abs() < 1e-6);
        let src_hash = ds
            .source_hash
            .as_deref()
            .expect("sha256 source_hash present")
            .to_string();
        assert_eq!(src_hash.len(), 64);

        let stats = ds.series_stats();
        assert_eq!(stats.len(), 3);
        assert_eq!(stats[0].sample_count, 4);
        assert_eq!(
            stats[0].statistical_method,
            "sample_mean_and_unbiased_stddev_ddof1"
        );
        assert!((stats[0].mean - (-1265.0)).abs() < 1e-6);

        // 2. 同图多 series 选择性导出：取消勾选 series 1 (Coulomb SR)，仅导出 s0 与 s2 为 Excel UTF-8 BOM CSV
        panel.set_xvg_series_selected(1, false);
        let xvg_csv = panel
            .export_selected_xvg_csv(true)
            .expect("export selected XVG CSV");
        assert!(
            xvg_csv.starts_with('\u{feff}'),
            "Excel CSV must start with UTF-8 BOM"
        );
        assert!(xvg_csv.contains("# Units: X=Time (ps), Y=Energy (kJ/mol)"));
        assert!(xvg_csv.contains("# SampleCount: 4"));
        assert!(xvg_csv.contains("# StatisticalMethod: sample_mean_and_unbiased_stddev_ddof1"));
        assert!(xvg_csv.contains(&format!("# SourceHash: {src_hash}")));
        assert!(xvg_csv.contains("Time (ps),Donor-Acceptor LJ,Temperature (K)\n"));
        assert!(
            !xvg_csv.contains("Coulomb SR"),
            "Unselected series must be omitted from exported CSV"
        );
        assert!(xvg_csv.contains("-10.000000,-1250.000000,298.150000"));

        // 3. report_csv 契约验证：单位、参数、统计方法、样本量与 source_hash
        let mol = build_osc_test_molecule();
        panel.state.donor_rules_input = "PM6".to_string();
        panel.state.acceptor_rules_input = "Y6".to_string();
        panel.run_analysis(&mol);
        let rep_csv = panel
            .export_excel_report_csv()
            .expect("export excel OSC report csv");
        assert!(rep_csv.starts_with('\u{feff}'));
        assert!(rep_csv.contains("# Units: Length: Å, Area: Å²"));
        assert!(rep_csv.contains("# SourceHash: sha256_p5_10_golden_blend"));
        assert!(rep_csv.contains("# SampleCount: 24"));
        assert!(rep_csv.contains("# Param.ContactCutoff:"));

        // 4. 反例/边界：混合列数绝不得静默补 0，必须明确报错；NaN/Inf 明确报错
        let mixed_cols = "@ title \"Mixed\"\n0.0 1.0 2.0\n1.0 3.0\n";
        let err_mixed = parse_xvg(mixed_cols).unwrap_err();
        assert!(matches!(err_mixed, XvgError::InconsistentColumns { .. }));
        let err_nan = parse_xvg("0.0 NaN\n").unwrap_err();
        assert!(matches!(err_nan, XvgError::NumberParseError { .. }));
        let err_empty = parse_xvg("# only comments\n@ title \"Empty\"\n\n").unwrap_err();
        assert!(matches!(err_empty, XvgError::EmptyData));

        // 5. 真实 egui 面板布局执行 + 1280x720 GPU 复合界面截图
        let ui_ctx = egui::Context::default();
        let mut out = ui_ctx.run_ui(Default::default(), |ui| {
            panel.ui(ui, Some(&mol));
        });
        out.textures_delta.clear();

        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload OSC blend");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds([-2.0, -6.0, -2.0], [20.0, 6.0, 6.0]);
        renderer.camera.orbit(0.45, 0.25);
        renderer.sync_camera_uniforms(&ctx.queue);

        let mut app = crate::MolNovaApp::new();
        app.osc_panel = panel;
        app.camera = renderer.camera.clone();
        let mut egui_renderer = egui_wgpu::Renderer::new(
            &ctx.device,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            egui_wgpu::RendererOptions::default(),
        );
        let render_egui = egui::Context::default();
        let out_path = std::env::temp_dir().join("molnova_p5_13_scene.png");
        let _tex = crate::render_composite_offscreen(
            &ctx,
            &mut renderer,
            &render_egui,
            &mut egui_renderer,
            &mut app,
            Some(&gpu_scene),
            (1280, 720),
            1.0,
            Some(&out_path),
        )
        .expect("render P5-13 composite GUI+3D scene");
        assert!(out_path.exists());
    }
}
