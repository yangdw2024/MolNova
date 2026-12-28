//! MolNova Science — 分子科学计算、轨迹解析、结构特征与分析模块
//!
//! 包含模块：
//! - `trajectory`: 轨迹抽象接口、帧元数据与 LRU 帧缓存系统
//! - `xtc`: GROMACS XTC 压缩轨迹流式解析器
//! - `gro_trajectory`: 多帧拼接 GRO 轨迹流式解析器
//! - `secondary_structure`: 蛋白质二级结构智能推断与特征提取
//! - `osc`: 有机太阳能电池 (OSC) 给受体相域、端基堆叠与 π–π 分布分析 (F6-03)
//! - `xvg`: GROMACS XVG 曲线解析与科学 CSV 格式导出 (F6-03)

pub mod advanced_analysis;
pub mod dmtj;
pub mod ecofig;
pub mod gro_trajectory;
pub mod imd;
pub mod osc;
pub mod secondary_structure;
pub mod trajectory;
pub mod trajectory_analysis;
pub mod volumetric_analysis;
pub mod xtc;
pub mod xvg;

pub use dmtj::{DMTJ_FORMAT_V1, DMTJ_FORMAT_V2_QUANT16, DMTJ_MAGIC, DmtjFrameIndexEntry, DmtjReader};
pub use ecofig::{
    CLASSIC_BR_PALETTE, ECOFIG_SCHEMA_V1, EcoFigPalette, EcoFigPreset, EcoFigStyleV1,
    EcoLineSeries, OKABE_ITO_PALETTE, export_booktabs_latex_table, export_ecofig_histogram_svg,
    export_ecofig_line_svg, export_ecofig_rdg_scatter_svg, export_origin_csv,
    export_word_threeline_html,
};
pub use gro_trajectory::{GroFrameIndexEntry, GroFrameReader, GroTrajectory};
pub use osc::{
    AromaticRing, EndgroupAtomTemplate, EndgroupGridReport, EndgroupPairResult, EndgroupParams,
    EndgroupReport, EndgroupTemplate, InterfaceMetric, OscAtomNameRule, OscClassificationReport,
    OscClassificationRule, OscComponentType, OscConflictPolicy, OscError, OscLabelMapping,
    OscLabels, OscRuleConflict, OscRuleImportPreview, PhaseDomainParams, PhaseDomainReport,
    PhaseDomainSizes, PhaseMetricsReport, PhaseMetricsStatus, PiStackingGridReport, PiStackingPair,
    PiStackingParams, PiStackingReport, PiStackingType, RingTemplate, STREAMING_BLOCK_ATOMS,
    VDW_VOLUME_FRACTION_DEFINITION, build_ring_checked, classify_donor_acceptor,
    classify_osc_labels, endgroup_analysis, endgroup_analysis_with_grid,
    extract_endgroups_by_templates, extract_rings_by_templates, phase_domain_stats, phase_metrics,
    phase_metrics_with_pbc, pi_stacking, pi_stacking_with_grid, preview_osc_rules_csv,
    resolve_osc_rules,
};
pub use secondary_structure::{
    PdbSecondaryStructureAnnotation, ProteinChainStructure, ResidueStructure,
    SecondaryStructureMethod, SecondaryStructureReport, SecondaryStructureType,
    assign_secondary_structure, assign_secondary_structure_from_pdb,
    assign_secondary_structure_with_annotations, assign_secondary_structure_with_pdb_text,
    parse_pdb_ss_annotations, parse_pdb_ss_annotations_from_file,
};
pub use trajectory::{Trajectory, TrajectoryCache, TrajectoryError, TrajectoryFrame};
pub use xtc::{XtcReader, write_xtc_uncompressed_frame};
pub use xvg::{
    XvgDataset, XvgError, XvgSeries, XvgSeriesStats, export_report_csv, export_xvg_csv,
    export_xvg_csv_selected, parse_xvg, parse_xvg_file, report_csv,
};
