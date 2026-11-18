//! MolNova Compat — 多源格式兼容解析器与选择语言 DSL (F7-01)
//!
//! 包含模块：
//! - `error`: 格式兼容与语法解析统一错误类型
//! - `registry`: 格式注册表、自动内容嗅探与能力矩阵查询
//! - `xyz`: 标准与扩展 XYZ 笛卡尔坐标文件解析器
//! - `mol_sdf`: MDL MOL / SDF V2000/V3000 单分子与多分子数据解析器
//! - `mol2`: Tripos Sybyl MOL2 原子、键型与晶胞参数解析器
//! - `selection_dsl`: 分子科学选择语言 DSL 语法解析器与运行时评估器

pub mod error;
pub mod mol2;
pub mod mol_sdf;
pub mod registry;
pub mod selection_dsl;
pub mod xyz;

pub use error::CompatError;
pub use mol_sdf::{parse_mol, parse_mol_sdf};
pub use mol2::parse_mol2;
pub use registry::{FormatCapability, FormatRegistry, SupportedFormat};
pub use selection_dsl::{
    Axis, CompOp, SelectionAst, SelectionError, evaluate_selection, parse_selection_expr,
};
pub use xyz::parse_xyz;
