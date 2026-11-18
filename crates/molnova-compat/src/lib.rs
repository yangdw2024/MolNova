//! MolNova Compat — 多源格式兼容解析器与选择语言 DSL (F7-01 / F7-02)
//!
//! 包含模块：
//! - `error`: 格式兼容与语法解析统一错误类型
//! - `registry`: 格式注册表、自动内容嗅探与能力矩阵查询
//! - `xyz`: 标准与扩展 XYZ 笛卡尔坐标文件解析器
//! - `mol_sdf`: MDL MOL / SDF V2000/V3000 单分子与多分子数据解析器
//! - `mol2`: Tripos Sybyl MOL2 原子、键型与晶胞参数解析器
//! - `selection_dsl`: 分子科学选择语言 DSL 语法解析器与运行时评估器
//! - `trr`: GROMACS TRR XDR 全精度二进制轨迹解析器 (F7-02)
//! - `dcd`: CHARMM / NAMD DCD 二进制轨迹解析器 (F7-02)
//! - `lammps`: LAMMPS dump 文本轨迹解析器 (F7-02)
//! - `xdatcar`: VASP XDATCAR 晶格与直接坐标轨迹解析器 (F7-02)

pub mod dcd;
pub mod error;
pub mod lammps;
pub mod mol2;
pub mod mol_sdf;
pub mod registry;
pub mod selection_dsl;
pub mod trr;
pub mod xdatcar;
pub mod xyz;

pub use dcd::{DcdTrajectory, read_dcd, write_dcd};
pub use error::CompatError;
pub use lammps::{LammpsTrajectory, read_lammpstrj};
pub use mol_sdf::{parse_mol, parse_mol_sdf};
pub use mol2::parse_mol2;
pub use registry::{FormatCapability, FormatRegistry, SupportedFormat};
pub use selection_dsl::{
    Axis, CompOp, SelectionAst, SelectionError, evaluate_selection, parse_selection_expr,
};
pub use trr::{TrrTrajectory, read_trr, write_trr_frame};
pub use xdatcar::{XdatcarTrajectory, read_xdatcar};
pub use xyz::parse_xyz;
