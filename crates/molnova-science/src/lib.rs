//! MolNova Science — 分子科学计算、轨迹解析、结构特征与分析模块
//!
//! 包含模块：
//! - `trajectory`: 轨迹抽象接口、帧元数据与 LRU 帧缓存系统
//! - `xtc`: GROMACS XTC 压缩轨迹流式解析器
//! - `gro_trajectory`: 多帧拼接 GRO 轨迹流式解析器

pub mod gro_trajectory;
pub mod secondary_structure;
pub mod trajectory;
pub mod xtc;

pub use gro_trajectory::GroTrajectory;
pub use secondary_structure::{
    ProteinChainStructure, ResidueStructure, SecondaryStructureReport, SecondaryStructureType,
    assign_secondary_structure,
};
pub use trajectory::{Trajectory, TrajectoryCache, TrajectoryError, TrajectoryFrame};
pub use xtc::{XtcReader, write_xtc_uncompressed_frame};
