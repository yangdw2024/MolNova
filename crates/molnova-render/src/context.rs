//! Render Context — GPU 设备检测与上下文
//!
//! 负责探测系统 GPU，选择最合适的 adapter，
//! 并记录设备能力上限用于后续渲染管线决策。

use thiserror::Error;

/// 渲染错误
#[derive(Error, Debug)]
pub enum RenderError {
    #[error("No suitable GPU adapter found")]
    NoAdapter,

    #[error("Device request failed: {0}")]
    DeviceRequest(String),

    #[error("Surface creation failed: {0}")]
    Surface(String),

    #[error("Pipeline error: {0}")]
    Pipeline(String),
}

/// GPU 层级
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuTier {
    /// 独立显卡（高性能）
    Discrete,
    /// 集成显卡（中性能）
    Integrated,
    /// 软件渲染（低性能）
    Software,
}

impl GpuTier {
    /// 是否支持亿级原子渲染
    pub fn supports_hundred_million(&self) -> bool {
        matches!(self, GpuTier::Discrete)
    }

    /// 最大建议原子数（万）
    pub fn max_atoms_recommended(&self) -> u64 {
        match self {
            GpuTier::Discrete => 10_000,  // 1亿
            GpuTier::Integrated => 1_000, // 1000万
            GpuTier::Software => 100,     // 100万
        }
    }
}

/// GPU 设备报告
#[derive(Debug, Clone)]
pub struct DeviceReport {
    pub adapter_name: String,
    pub backend: String,
    pub max_buffer_size: u64,
    pub max_storage_binding: u64,
    pub gpu_tier: GpuTier,
    pub features: Vec<String>,
    pub limits_summary: String,
}

impl DeviceReport {
    /// 生成 JSON 字符串（用于诊断面板）
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "adapter": self.adapter_name,
            "backend": self.backend,
            "gpu_tier": format!("{:?}", self.gpu_tier),
            "max_buffer_size": self.max_buffer_size,
            "max_storage_binding": self.max_storage_binding,
            "features": self.features,
            "limits": self.limits_summary,
        })
        .to_string()
    }
}

/// 渲染上下文
pub struct RenderContext {
    pub report: DeviceReport,
}

impl RenderContext {
    /// 探测 GPU 设备（同步版本，用于启动时）
    pub fn probe() -> Result<Self, RenderError> {
        // P0-05: 实际 wgpu 探测
        // 这里先用占位实现，P2 阶段接入真实 wgpu
        Ok(Self {
            report: DeviceReport {
                adapter_name: "Unknown (probe not yet implemented)".to_string(),
                backend: "Unknown".to_string(),
                max_buffer_size: u64::MAX,
                max_storage_binding: u64::MAX,
                gpu_tier: GpuTier::Software,
                features: vec![],
                limits_summary: "Probe not yet implemented".to_string(),
            },
        })
    }

    /// 检查是否支持指定特性
    pub fn supports(&self, feature: &str) -> bool {
        self.report.features.iter().any(|f| f == feature)
    }
}
