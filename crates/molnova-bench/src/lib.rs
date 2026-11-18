//! MolNova Bench — 性能基准、元数据提取与文件核验库

pub mod fixtures;
pub mod inspect;
pub mod metrics;
pub mod render;
pub mod report;

pub use report::{FinalReport, ReleaseGate};
