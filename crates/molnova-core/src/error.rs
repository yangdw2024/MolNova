//! MolNova Core Error types
//!
//! 统一的错误域，所有库层使用 thiserror 结构化错误，
//! 应用层使用 anyhow::Context 添加上下文。

use thiserror::Error;

/// 通用结果类型
pub type Result<T> = std::result::Result<T, CoreError>;

/// 核心库错误
#[derive(Error, Debug)]
pub enum CoreError {
    #[error("Index out of bounds: {0}")]
    IndexOutOfBounds(u64),

    #[error("Invalid atom id: {0}")]
    InvalidAtomId(u32),

    #[error("Measurement error: {0}")]
    MeasurementError(String),

    #[error("Selection error: {0}")]
    SelectionError(String),

    #[error("Spatial index error: {0}")]
    SpatialError(String),

    #[error("Storage error: {0}")]
    Storage(String),

    #[error("Trajectory error: {0}")]
    Trajectory(String),

    #[error("Validation error: {0}")]
    Validation(String),
}

impl CoreError {
    /// 获取错误代码（用于日志和 UI 显示）
    pub fn code(&self) -> &'static str {
        match self {
            Self::IndexOutOfBounds(_) => "CORE_IDX_OOB",
            Self::InvalidAtomId(_) => "CORE_BAD_ATOM",
            Self::MeasurementError(_) => "CORE_MEASURE",
            Self::SelectionError(_) => "CORE_SELECT",
            Self::SpatialError(_) => "CORE_SPATIAL",
            Self::Storage(_) => "CORE_STORAGE",
            Self::Trajectory(_) => "CORE_TRAJ",
            Self::Validation(_) => "CORE_VALIDATION",
        }
    }
}
