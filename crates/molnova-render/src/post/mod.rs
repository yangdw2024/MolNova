//! Post-processing effects (SSAO, Tone Mapping, etc.)

pub mod ssao;

pub use ssao::{SsaoPass, SsaoUniforms, apply_ssao};
