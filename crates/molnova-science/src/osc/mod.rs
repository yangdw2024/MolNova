//! OSC (Organic Solar Cells) Scientific Analysis Module (F6-03)

pub mod classification;
pub mod endgroup;
pub mod phase_domain;
pub mod pi_stacking;

pub use classification::{
    OscClassificationReport, OscClassificationRule, OscComponentType, OscError,
    classify_donor_acceptor,
};
pub use endgroup::{EndgroupPairResult, EndgroupReport, EndgroupTemplate, endgroup_analysis};
pub use phase_domain::{PhaseDomainParams, PhaseDomainReport, phase_domain_stats};
pub use pi_stacking::{
    AromaticRing, PiStackingPair, PiStackingParams, PiStackingReport, PiStackingType, pi_stacking,
};
