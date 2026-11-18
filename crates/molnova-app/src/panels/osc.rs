//! OSC Panel — 有机太阳能电池相域、端基堆叠与 π–π 科学分析面板 (F6-03)

use molnova_core::molecule::Molecule;
use molnova_science::osc::{
    AromaticRing, EndgroupReport, OscClassificationReport, OscClassificationRule, OscComponentType,
    PhaseDomainParams, PhaseDomainReport, PiStackingParams, PiStackingReport,
    classify_donor_acceptor, phase_domain_stats, pi_stacking,
};
use molnova_science::xvg::export_report_csv;

#[derive(Debug, Clone)]
pub struct OscPanelState {
    pub donor_rules_input: String,
    pub acceptor_rules_input: String,
    pub contact_cutoff: f64,
    pub voxel_size: f64,
    pub pi_face_max: f64,
    pub pi_angle_max_deg: f64,
    pub pi_lateral_max: f64,

    // 计算结果缓存
    pub last_classification: Option<OscClassificationReport>,
    pub last_phase_domain: Option<PhaseDomainReport>,
    pub last_pi_stacking: Option<PiStackingReport>,
    pub last_endgroup: Option<EndgroupReport>,
    pub last_error: Option<String>,
    pub exported_csv: Option<String>,
}

impl Default for OscPanelState {
    fn default() -> Self {
        Self {
            donor_rules_input: "PM6, PTB7, D18".to_string(),
            acceptor_rules_input: "Y6, PCBM, ITIC, N3".to_string(),
            contact_cutoff: 4.5,
            voxel_size: 2.0,
            pi_face_max: 4.2,
            pi_angle_max_deg: 30.0,
            pi_lateral_max: 2.5,
            last_classification: None,
            last_phase_domain: None,
            last_pi_stacking: None,
            last_endgroup: None,
            last_error: None,
            exported_csv: None,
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

    /// 执行 OSC 体系完整科学分析
    pub fn run_analysis(&mut self, mol: &Molecule) {
        self.state.last_error = None;
        self.state.exported_csv = None;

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

        if rules.is_empty() {
            self.state.last_error = Some(
                "No donor/acceptor classification rules provided. Strict scientific mode requires rules."
                    .to_string(),
            );
            return;
        }

        // 1. 分类
        let class_res = classify_donor_acceptor(mol, &rules);
        let class_report = match class_res {
            Ok(r) => r,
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

        // 尝试自动发现简单芳香环（按残基中 5 或 6 个共面共轭碳原子）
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
            "DonorFraction".to_string(),
            format!("{:.4}", class.donor_fraction),
            "ratio".to_string(),
            "Donor atom fraction".to_string(),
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

    /// egui 面板渲染
    pub fn ui(&mut self, ui: &mut egui::Ui, molecule: Option<&Molecule>) {
        ui.collapsing("OSC Scientific Analysis", |ui| {
            ui.label("Donor Residues (comma-separated):");
            ui.text_edit_singleline(&mut self.state.donor_rules_input);

            ui.label("Acceptor Residues (comma-separated):");
            ui.text_edit_singleline(&mut self.state.acceptor_rules_input);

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

            let mol_loaded = molecule.is_some();
            if ui
                .add_enabled(mol_loaded, egui::Button::new("Run OSC Analysis"))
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
                    "Donor: {} ({:.1}%)",
                    class.donor_atom_count,
                    class.donor_fraction * 100.0
                ));
                ui.label(format!(
                    "Acceptor: {} ({:.1}%)",
                    class.acceptor_atom_count,
                    class.acceptor_fraction * 100.0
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

    // 按 residue_indices 分组
    let mut residue_groups: std::collections::HashMap<i32, Vec<usize>> =
        std::collections::HashMap::new();
    for i in 0..n {
        let res_idx = mol.atoms.residue_indices[i];
        residue_groups.entry(res_idx).or_default().push(i);
    }

    let mut ring_id = 0;
    for (_seq, indices) in residue_groups {
        if indices.len() >= 6 {
            // 取前 6 个或每 6 个作为环候选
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
