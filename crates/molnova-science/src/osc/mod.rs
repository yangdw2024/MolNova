//! OSC (Organic Solar Cells) Scientific Analysis Module (F6-03 / P5-10..P5-12)

pub mod classification;
pub mod endgroup;
pub mod endgroups;
pub mod phase;
pub mod phase_domain;
pub mod pi_stacking;
pub mod stacking;

pub use classification::{
    OscAtomNameRule, OscClassificationReport, OscClassificationRule, OscComponentType,
    OscConflictPolicy, OscError, OscLabelMapping, OscLabels, OscRuleConflict, OscRuleImportPreview,
    VDW_VOLUME_FRACTION_DEFINITION, classify_donor_acceptor, classify_osc_labels,
    preview_osc_rules_csv, resolve_osc_rules,
};
pub use endgroup::{EndgroupPairResult, EndgroupReport, EndgroupTemplate, endgroup_analysis};
pub use endgroups::{
    EndgroupAtomTemplate, EndgroupGridReport, EndgroupParams, endgroup_analysis_with_grid,
    extract_endgroups_by_templates,
};
pub use phase::{
    InterfaceMetric, PhaseDomainSizes, PhaseMetricsReport, PhaseMetricsStatus,
    STREAMING_BLOCK_ATOMS, phase_metrics, phase_metrics_with_pbc,
};
pub use phase_domain::{PhaseDomainParams, PhaseDomainReport, phase_domain_stats};
pub use pi_stacking::{
    AromaticRing, PiStackingPair, PiStackingParams, PiStackingReport, PiStackingType, pi_stacking,
};
pub use stacking::{
    PiStackingGridReport, RingTemplate, build_ring_checked, extract_rings_by_templates,
    pi_stacking_with_grid,
};
