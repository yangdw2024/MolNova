//! Format Registry and Detection Engine (F7-01)
//!
//! 支持格式注册表、自动内容嗅探与能力矩阵查询：
//! - 支持多达 10 种分子科学格式 (PDB, GRO, XYZ, MOL, SDF, MOL2, PQR, PSF, VASP/POSCAR)
//! - 优先基于内容魔数特征进行内容嗅探，规避错误扩展名引发的假死
//! - 针对未知格式显式返回 `SupportedFormat::Unknown`，严禁假识别为合法格式

use serde::{Deserialize, Serialize};
use std::path::Path;

/// 支持的分子化学与计算材料文件格式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SupportedFormat {
    Pdb,
    Gro,
    Xyz,
    Mol,
    Sdf,
    Mol2,
    Pqr,
    Psf,
    VaspPoscar,
    Trr,
    Dcd,
    Lammpstrj,
    Xdatcar,
    Cube,
    Dx,
    Mrc,
    Unknown,
}

impl SupportedFormat {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Pdb => "PDB (Protein Data Bank)",
            Self::Gro => "GRO (GROMACS Coordinate)",
            Self::Xyz => "XYZ (Cartesian Coordinate)",
            Self::Mol => "MOL (MDL Molfile V2000/V3000)",
            Self::Sdf => "SDF (Structure-Data File)",
            Self::Mol2 => "MOL2 (Tripos Sybyl Mol2)",
            Self::Pqr => "PQR (Charge and Radius PDB)",
            Self::Psf => "PSF (CHARMM/X-PLOR Protein Structure File)",
            Self::VaspPoscar => "VASP/POSCAR (VASP Lattice and Positions)",
            Self::Trr => "TRR (GROMACS Binary Trajectory)",
            Self::Dcd => "DCD (CHARMM/NAMD Binary Trajectory)",
            Self::Lammpstrj => "LAMMPS Trajectory (Dump)",
            Self::Xdatcar => "XDATCAR (VASP Trajectory)",
            Self::Cube => "CUBE (Gaussian Volumetric Cube)",
            Self::Dx => "OpenDX (Electrostatic Scalar Field)",
            Self::Mrc => "MRC/CCP4 (Cryo-EM Density Map)",
            Self::Unknown => "Unknown Format",
        }
    }
}

/// 格式能力矩阵
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatCapability {
    pub can_read_atoms: bool,
    pub can_read_bonds: bool,
    pub can_read_cell: bool,
    pub can_read_charges: bool,
    pub can_read_multiple_frames: bool,
}

pub struct FormatRegistry;

impl FormatRegistry {
    /// 自动检测分子文件格式（F7-01 契约公开函数）
    ///
    /// 结合文件路径（扩展名）与文件前部文本内容进行严谨的多层级特征嗅探：
    /// 1. 若提供了内容前缀，优先匹配文件头特征签名（Magic Header / Content Sniffing）
    /// 2. 若内容无法完全定性，回退结合文件扩展名进行校验
    /// 3. 若均无法匹配或属于二进制未知格式，显式返回 `SupportedFormat::Unknown`
    pub fn detect(filename: Option<&Path>, content: Option<&str>) -> SupportedFormat {
        if let Some(txt) = content {
            let trimmed = txt.trim_start();
            if trimmed.is_empty() {
                return SupportedFormat::Unknown;
            }

            // 1. MOL2 特征: 包含 @<TRIPOS>
            if trimmed.contains("@<TRIPOS>MOLECULE") || trimmed.contains("@<TRIPOS>ATOM") {
                return SupportedFormat::Mol2;
            }

            // OpenDX 特征: 包含 class gridpositions counts
            if trimmed.contains("class gridpositions") || trimmed.contains("gridpositions counts") {
                return SupportedFormat::Dx;
            }

            // 2. SDF / MOL 特征: 包含 $$$$ 分隔符 或 V2000 / V3000 / M  END
            if trimmed.contains("$$$$") {
                return SupportedFormat::Sdf;
            }
            if trimmed.contains("M  END") || trimmed.contains("V2000") || trimmed.contains("V3000")
            {
                if let Some(path) = filename
                    && let Some(ext) = path.extension().and_then(|e| e.to_str())
                    && ext.eq_ignore_ascii_case("sdf")
                {
                    return SupportedFormat::Sdf;
                }
                return SupportedFormat::Mol;
            }

            // 3. PSF 特征: 开头含有 PSF 或 !NATOM
            if trimmed.starts_with("PSF") || trimmed.contains("!NATOM") {
                return SupportedFormat::Psf;
            }

            // 4. VASP POSCAR 特征: 包含 Direct 或 Cartesian 关键字且包含晶格行
            let lines: Vec<&str> = trimmed.lines().take(12).collect();
            if lines.len() >= 7 {
                let has_vasp_mode = lines.iter().any(|l| {
                    let s = l.trim().to_ascii_lowercase();
                    s.starts_with("direct")
                        || s.starts_with("cartesian")
                        || s.starts_with("selective")
                });
                if has_vasp_mode {
                    return SupportedFormat::VaspPoscar;
                }
            }

            // 5. PDB / PQR 特征
            if trimmed.starts_with("HEADER")
                || trimmed.starts_with("ATOM  ")
                || trimmed.starts_with("HETATM")
                || trimmed.starts_with("CRYST1")
            {
                if let Some(path) = filename
                    && let Some(ext) = path.extension().and_then(|e| e.to_str())
                    && ext.eq_ignore_ascii_case("pqr")
                {
                    return SupportedFormat::Pqr;
                }
                return SupportedFormat::Pdb;
            }

            // 6. XYZ 特征: 第一行为正整数 (原子数)，第二行为注释/空白，第三行为元素符号+三个浮点数
            if let Some(first_line) = lines.first()
                && let Ok(n_atoms) = first_line.trim().parse::<usize>()
                && n_atoms > 0
                && lines.len() >= 3
            {
                let third_line = lines[2].trim();
                let parts: Vec<&str> = third_line.split_whitespace().collect();
                if parts.len() >= 4
                    && parts[1].parse::<f64>().is_ok()
                    && parts[2].parse::<f64>().is_ok()
                    && parts[3].parse::<f64>().is_ok()
                {
                    return SupportedFormat::Xyz;
                }
            }

            // 7. GRO 特征: 第二行为原子数，后续行为 5 位固定宽度残基编号与原子名称
            if lines.len() >= 3
                && let Ok(n_gro) = lines[1].trim().parse::<usize>()
                && n_gro > 0
                && lines[2].len() >= 20
            {
                return SupportedFormat::Gro;
            }
            // 8. LAMMPS dump 特征: 开头以 ITEM: TIMESTEP
            if trimmed.starts_with("ITEM: TIMESTEP") {
                return SupportedFormat::Lammpstrj;
            }

            // 9. VASP XDATCAR 特征: 包含 Direct configuration=
            if trimmed.contains("Direct configuration=")
                || trimmed.contains("Cartesian configuration=")
            {
                return SupportedFormat::Xdatcar;
            }
        }

        // 回退机制：根据文件扩展名推断
        if let Some(path) = filename
            && let Some(ext) = path.extension().and_then(|e| e.to_str())
        {
            match ext.to_ascii_lowercase().as_str() {
                "pdb" | "ent" => SupportedFormat::Pdb,
                "gro" => SupportedFormat::Gro,
                "xyz" => SupportedFormat::Xyz,
                "mol" => SupportedFormat::Mol,
                "sdf" => SupportedFormat::Sdf,
                "mol2" => SupportedFormat::Mol2,
                "pqr" => SupportedFormat::Pqr,
                "psf" => SupportedFormat::Psf,
                "vasp" | "poscar" => SupportedFormat::VaspPoscar,
                "trr" => SupportedFormat::Trr,
                "dcd" => SupportedFormat::Dcd,
                "lammpstrj" | "dump" => SupportedFormat::Lammpstrj,
                "xdatcar" => SupportedFormat::Xdatcar,
                "cube" => SupportedFormat::Cube,
                "dx" => SupportedFormat::Dx,
                "mrc" | "ccp4" | "map" => SupportedFormat::Mrc,
                _ => SupportedFormat::Unknown,
            }
        } else {
            SupportedFormat::Unknown
        }
    }

    /// 获取特定格式的能力矩阵
    pub fn capabilities(format: SupportedFormat) -> FormatCapability {
        match format {
            SupportedFormat::Pdb => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: true,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Gro => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Xyz => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: false,
                can_read_charges: false,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Mol | SupportedFormat::Sdf => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: true,
                can_read_cell: false,
                can_read_charges: true,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Mol2 => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: true,
                can_read_cell: true,
                can_read_charges: true,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Pqr => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: true,
                can_read_multiple_frames: false,
            },
            SupportedFormat::Psf => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: true,
                can_read_cell: false,
                can_read_charges: true,
                can_read_multiple_frames: false,
            },
            SupportedFormat::VaspPoscar => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: false,
            },
            SupportedFormat::Trr
            | SupportedFormat::Dcd
            | SupportedFormat::Lammpstrj
            | SupportedFormat::Xdatcar => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: true,
            },
            SupportedFormat::Cube => FormatCapability {
                can_read_atoms: true,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: true,
                can_read_multiple_frames: false,
            },
            SupportedFormat::Dx | SupportedFormat::Mrc => FormatCapability {
                can_read_atoms: false,
                can_read_bonds: false,
                can_read_cell: true,
                can_read_charges: false,
                can_read_multiple_frames: false,
            },
            SupportedFormat::Unknown => FormatCapability {
                can_read_atoms: false,
                can_read_bonds: false,
                can_read_cell: false,
                can_read_charges: false,
                can_read_multiple_frames: false,
            },
        }
    }
}
