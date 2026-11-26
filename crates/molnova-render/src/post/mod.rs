//! Post-processing effects (SSAO, Tone Mapping, etc.)

pub mod ssao;

pub use ssao::{
    SSAO_MAX_SAMPLES, SsaoConfig, SsaoIntermediateTargets, SsaoPass, SsaoUniforms, apply_ssao,
    default_ssao_enabled_for_tier,
};
