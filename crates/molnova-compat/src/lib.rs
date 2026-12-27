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

pub mod cif;
pub mod cube;
pub mod dcd;
pub mod dx;
pub mod error;
pub mod lammps;
pub mod macros;
pub mod mol2;
pub mod mol_sdf;
pub mod mrc;
pub mod phi;
pub mod pqr;
pub mod psf;
pub mod registry;
pub mod selection_dsl;
pub mod trr;
pub mod vasp;
pub mod xdatcar;
pub mod xsf;
pub mod xyz;

pub use cif::{looks_like_cif, parse_cif};
pub use cube::{
    BOHR_TO_ANGSTROM, CubeAtom, CubeData, parse_cube, parse_cube_streaming_to_disk, write_cube,
};
pub use dcd::{DcdTrajectory, IndexedDcdReader, read_dcd, write_dcd, write_dcd_with_endian};
pub use dx::{parse_dx, parse_dx_streaming_to_disk, write_dx};
pub use error::CompatError;
pub use lammps::{LammpsTrajectory, LammpsTypeMap, read_lammpstrj};
pub use macros::{
    MACRO_SCHEMA_VERSION, MacroCommand, MacroError, MacroExecutionPolicy, MacroLimits, MacroScript,
    MacroStepLog, MacroTranscript, execute_macro_script, parse_macro_script,
    pending_side_effect_summaries, validate_sandbox_path,
};
pub use mol_sdf::{
    SdfRecordPolicy, parse_mol, parse_mol_sdf, parse_mol_sdf_to_sink, parse_sdf_with_policy,
};
pub use mol2::{Mol2BondOrder, Mol2Data, parse_mol2, parse_mol2_detailed};
pub use mrc::{MrcData, parse_mrc, parse_mrc_detailed, write_mrc, write_mrc_with_options};
pub use phi::{PhiData, PhiVariant, parse_phi, write_delphi_phi};
pub use pqr::{PqrData, parse_pqr};
pub use psf::{
    PsfAtomRecord, PsfTopology, apply_psf_topology_to_structure, load_psf_standalone,
    parse_psf_topology,
};
pub use registry::{
    FormatCapability, FormatDescriptor, FormatId, FormatRegistry, FormatSupportStatus, ImportError,
    SupportedFormat, feed_molecule_to_sink, import_molecule_cancellable, import_to_atom_batch_sink,
};
pub use selection_dsl::{
    Axis, CompOp, SelectionAst, SelectionBitset, SelectionError, evaluate_selection,
    evaluate_selection_bitset, parse_selection_expr,
};
pub use trr::{
    IndexedTrrReader, TrrTrajectory, read_trr, validate_trajectory_topology, write_trr_frame,
};
pub use vasp::{
    VaspCoordMode, VaspData, VaspScaleSemantics, VaspVersion, parse_vasp, parse_vasp_with_species,
    unit_cell_from_lattice_angstrom,
};
pub use xdatcar::{XdatcarTrajectory, read_xdatcar};
pub use xsf::{XsfData, parse_xsf};
pub use xyz::{XyzFramePolicy, parse_xyz, parse_xyz_frames, parse_xyz_to_sink};

/// Unified volumetric grid reader for CUBE, OpenDX, and CCP4/MRC
pub fn read_grid(
    path: impl AsRef<std::path::Path>,
) -> Result<molnova_core::volume::VolumeGrid, CompatError> {
    let p = path.as_ref();
    let bytes = std::fs::read(p).map_err(|e| CompatError::InvalidFormat {
        format: "Grid",
        line: 0,
        message: format!("Failed to read file '{}': {}", p.display(), e),
    })?;

    read_grid_bytes(&bytes, p.extension().and_then(|s| s.to_str()))
}

/// Unified volumetric grid reader from bytes with optional extension hint
pub fn read_grid_bytes(
    bytes: &[u8],
    extension_hint: Option<&str>,
) -> Result<molnova_core::volume::VolumeGrid, CompatError> {
    if bytes.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let ext = extension_hint.map(|s| s.to_ascii_lowercase());

    // 1. Check for CCP4/MRC binary signature
    if bytes.len() >= 1024 && &bytes[208..212] == b"MAP " {
        return mrc::parse_mrc(bytes);
    }
    if let Some(ref e) = ext
        && (e == "mrc" || e == "ccp4" || e == "map")
    {
        return mrc::parse_mrc(bytes);
    }

    // 2. Text formats (OpenDX and Gaussian CUBE)
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t,
        Err(_) => {
            return Err(CompatError::InvalidFormat {
                format: "Grid",
                line: 0,
                message: "Non-UTF-8 binary data without valid MRC header".to_string(),
            });
        }
    };

    if let Some(ref e) = ext {
        match e.as_str() {
            "dx" => return dx::parse_dx(text),
            "cube" => return cube::parse_cube(text).map(|c| c.grid),
            _ => {}
        }
    }

    // Sniff text
    if text.contains("gridpositions") || text.contains("class gridpositions") {
        return dx::parse_dx(text);
    }

    // Attempt CUBE then DX
    match cube::parse_cube(text) {
        Ok(c) => Ok(c.grid),
        Err(_) => dx::parse_dx(text),
    }
}

#[cfg(test)]
#[path = "../../../tests/property/parse_invariants.rs"]
mod parse_invariants_tests;
