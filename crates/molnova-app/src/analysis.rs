//! VMD-Grade Scientific Analysis Workbench — MD 轨迹分析 (RMSD/RMSF)、Dimer/团簇提取与 PBC 解缠导出 (XYZ/PDB/GJF)、
//! 径向分布函数 RDF g(r) 与 GROMACS XVG 曲线绘图工作台

use egui::{Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use molnova_core::atom::AtomId;
use molnova_core::molecule::{Molecule, UnitCell};
use molnova_science::gro_trajectory::GroTrajectory;
use molnova_science::trajectory::{Trajectory, TrajectoryCache};
use molnova_science::trajectory_analysis::{
    RmsdSeriesReport, RmsfReport, StreamingRmsfAccumulator, kabsch_align, rmsd,
};
use molnova_science::xtc::XtcReader;
use molnova_science::xvg::{XvgDataset, parse_xvg_file};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// 分析工作台子标签页
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AnalysisSubTab {
    #[default]
    Dimer,
    QcSurface,
    Trajectory,
    RdfXvg,
    Osc,
}

/// RMSD/RMSF 原子子集选择策略
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MdAtomScope {
    #[default]
    HeavyAtoms,
    AllAtoms,
    SelectedAtoms,
}

/// Dimer 提取结果条目
#[derive(Debug, Clone)]
pub struct DimerCandidate {
    pub seed_res_idx: u32,
    pub seed_label: String,
    pub partner_res_idx: u32,
    pub partner_label: String,
    /// 最小原子间距离（Å，含 PBC 最小镜像）
    pub min_distance_ang: f64,
    /// 质心/几何中心距离（Å，含 PBC 最小镜像）
    pub com_distance_ang: f64,
    /// 截断距离内的近接触原子对数
    pub contact_pairs: usize,
    /// 合并后 Dimer 总原子数
    pub total_atoms: usize,
    /// 种子分子原始原子索引
    pub seed_atoms: Vec<usize>,
    /// 邻居分子原始原子索引
    pub partner_atoms: Vec<usize>,
    /// 将邻居分子平移到相对种子分子的最小镜像位移向量（Å）
    pub partner_pbc_shift: [f64; 3],
}

/// 径向分布函数 RDF g(r) 结果
#[derive(Debug, Clone)]
pub struct RdfReport {
    pub r_angstrom: Vec<f64>,
    pub g_r: Vec<f64>,
    pub group_a_count: usize,
    pub group_b_count: usize,
    pub peak_r: f64,
    pub peak_g: f64,
    pub used_pbc: bool,
    pub volume_ang3: f64,
}

/// Dimer 导出格式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DimerExportFormat {
    Xyz,
    Pdb,
    GaussianGjf,
}

impl DimerExportFormat {
    pub const fn ext(self) -> &'static str {
        match self {
            Self::Xyz => "xyz",
            Self::Pdb => "pdb",
            Self::GaussianGjf => "gjf",
        }
    }
}

/// 分析面板向外发出的交互动作（由 AppState/WindowApp 统一执行）
#[derive(Debug, Default)]
pub struct AnalysisAction {
    pub request_open_trajectory: bool,
    pub request_open_xvg: bool,
    pub focus_dimer_atoms: Option<Vec<usize>>,
    pub restore_all_visibility: bool,
    pub export_dimer: Option<(usize, DimerExportFormat)>,
    pub export_csv_content: Option<String>,
    pub status_message: Option<String>,
}

/// 科学分析工作台完整状态
#[derive(Debug, Clone)]
pub struct AnalysisWorkbench {
    pub sub_tab: AnalysisSubTab,

    // --- 1. MD 轨迹 & RMSD/RMSF ---
    pub trajectory_path: Option<PathBuf>,
    pub md_scope: MdAtomScope,
    pub md_align_kabsch: bool,
    pub md_ref_frame: usize,
    pub md_max_atoms_cap: usize,
    pub rmsd_report: Option<RmsdSeriesReport>,
    pub rmsf_report: Option<RmsfReport>,
    pub md_error: Option<String>,

    // --- 2. Dimer / 邻居团簇提取 ---
    pub dimer_seed_res_idx: usize,
    pub dimer_partner_filter: String,
    pub dimer_cutoff_ang: f32,
    pub dimer_use_pbc: bool,
    pub dimer_heavy_only_dist: bool,
    pub dimer_max_results: usize,
    pub dimer_results: Vec<DimerCandidate>,
    pub active_dimer_index: Option<usize>,
    pub gjf_route_card: String,
    pub gjf_charge: i32,
    pub gjf_multiplicity: i32,
    pub dimer_status: Option<String>,

    // --- 3. RDF g(r) & XVG 曲线 ---
    pub rdf_group_a_expr: String,
    pub rdf_group_b_expr: String,
    pub rdf_rmax_ang: f32,
    pub rdf_dr_ang: f32,
    pub rdf_use_pbc: bool,
    pub rdf_report: Option<RdfReport>,
    pub rdf_error: Option<String>,
    pub xvg_path: Option<PathBuf>,
    pub xvg_dataset: Option<XvgDataset>,
    pub xvg_error: Option<String>,
}

impl Default for AnalysisWorkbench {
    fn default() -> Self {
        Self {
            sub_tab: AnalysisSubTab::Dimer,
            trajectory_path: None,
            md_scope: MdAtomScope::HeavyAtoms,
            md_align_kabsch: true,
            md_ref_frame: 0,
            md_max_atoms_cap: 4000,
            rmsd_report: None,
            rmsf_report: None,
            md_error: None,
            dimer_seed_res_idx: 0,
            dimer_partner_filter: String::new(),
            dimer_cutoff_ang: 4.5,
            dimer_use_pbc: true,
            dimer_heavy_only_dist: true,
            dimer_max_results: 30,
            dimer_results: Vec::new(),
            active_dimer_index: None,
            gjf_route_card: "#p wB97XD/6-31G(d,p) EmpiricalDispersion=GD3BJ".to_string(),
            gjf_charge: 0,
            gjf_multiplicity: 1,
            dimer_status: None,
            rdf_group_a_expr: "element S".to_string(),
            rdf_group_b_expr: "element F Cl".to_string(),
            rdf_rmax_ang: 12.0,
            rdf_dr_ang: 0.2,
            rdf_use_pbc: true,
            rdf_report: None,
            rdf_error: None,
            xvg_path: None,
            xvg_dataset: None,
            xvg_error: None,
        }
    }
}

/// 打开 `.xtc` 或多帧 `.gro` 轨迹并包装为 LRU `TrajectoryCache`
pub fn open_trajectory_file(path: &Path) -> Result<TrajectoryCache, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let source: Box<dyn Trajectory> = match ext.as_str() {
        "xtc" => {
            let reader = XtcReader::open(path).map_err(|e| format!("XTC 解析失败: {e}"))?;
            Box::new(reader)
        }
        "gro" => {
            let reader = GroTrajectory::open(path).map_err(|e| format!("GRO 轨迹解析失败: {e}"))?;
            Box::new(reader)
        }
        "dmtj" => {
            let reader = molnova_science::DmtjReader::open(path)
                .map_err(|e| format!("DMTJ 轨迹解析失败: {e}"))?;
            Box::new(reader)
        }
        _ => {
            return Err(format!(
                "暂不支持的轨迹扩展名 .{ext}（当前原生支持 .xtc / .dmtj / 多帧 .gro）"
            ));
        }
    };
    if source.frame_count() == 0 {
        return Err("轨迹文件不含有效帧（frame_count = 0）".to_string());
    }
    Ok(TrajectoryCache::new(source, 32))
}

/// 从路径加载 GROMACS `.xvg` 曲线
pub fn load_xvg_from_path(path: &Path) -> Result<XvgDataset, String> {
    parse_xvg_file(path).map_err(|e| format!("XVG 解析失败: {e}"))
}

/// 正交周期性盒最小镜像位移 `delta = b - a`（Å）
#[inline]
fn min_image_delta(a: [f64; 3], b: [f64; 3], cell: Option<&UnitCell>, use_pbc: bool) -> [f64; 3] {
    let mut dx = b[0] - a[0];
    let mut dy = b[1] - a[1];
    let mut dz = b[2] - a[2];
    if use_pbc
        && let Some(c) = cell
    {
        if c.a > 1e-3 {
            dx -= (dx / c.a).round() * c.a;
        }
        if c.b > 1e-3 {
            dy -= (dy / c.b).round() * c.b;
        }
        if c.c > 1e-3 {
            dz -= (dz / c.c).round() * c.c;
        }
    }
    [dx, dy, dz]
}

/// 计算单分子（残基）内解缠后的完整坐标（以首原子为锚，消除跨越 PBC 盒边界的断键撕裂）
fn unwrap_residue_positions(
    mol: &Molecule,
    atoms: &[usize],
    cell: Option<&UnitCell>,
    use_pbc: bool,
) -> Vec<[f64; 3]> {
    if atoms.is_empty() {
        return Vec::new();
    }
    let anchor = atom_pos(mol, atoms[0]);
    let mut out = Vec::with_capacity(atoms.len());
    for &idx in atoms {
        let p = atom_pos(mol, idx);
        let d = min_image_delta(anchor, p, cell, use_pbc);
        out.push([anchor[0] + d[0], anchor[1] + d[1], anchor[2] + d[2]]);
    }
    out
}

#[inline]
fn atom_pos(mol: &Molecule, idx: usize) -> [f64; 3] {
    [
        mol.atoms.positions[idx * 3],
        mol.atoms.positions[idx * 3 + 1],
        mol.atoms.positions[idx * 3 + 2],
    ]
}

/// 扫描并提取相对种子残基的近邻 Dimer 列表（按最小原子间距升序排列）
pub fn scan_dimers(
    mol: &Molecule,
    seed_res_idx: u32,
    cutoff_ang: f64,
    partner_filter: &str,
    use_pbc: bool,
    heavy_only: bool,
    max_results: usize,
) -> Result<Vec<DimerCandidate>, String> {
    let n = mol.atoms.len();
    if n == 0 {
        return Err("当前没有已加载的分子体系".to_string());
    }
    if mol.residues.is_empty() {
        return Err("当前结构缺少残基/分子分组信息".to_string());
    }
    if (seed_res_idx as usize) >= mol.residues.len() {
        return Err(format!(
            "种子残基索引 {} 超出范围 (0..{})",
            seed_res_idx,
            mol.residues.len() - 1
        ));
    }

    // 1. 按残基索引归组所有原子（O(N)）
    let mut res_atoms: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, &r) in mol.atoms.residue_indices.iter().enumerate().take(n) {
        if r >= 0 {
            res_atoms.entry(r as u32).or_default().push(i);
        }
    }

    let Some(seed_atoms) = res_atoms.get(&seed_res_idx) else {
        return Err(format!("残基索引 {seed_res_idx} 下没有原子"));
    };
    let cell = mol.cell.as_ref();
    let seed_unwrapped = unwrap_residue_positions(mol, seed_atoms, cell, use_pbc);

    // 提取种子分子用于测距的原子坐标（默认仅重原子，加速 2x 且避免 H 噪声）
    let mut seed_pts: Vec<[f64; 3]> = Vec::with_capacity(seed_atoms.len());
    let mut seed_com = [0.0f64; 3];
    for (&idx, &p) in seed_atoms.iter().zip(seed_unwrapped.iter()) {
        seed_com[0] += p[0];
        seed_com[1] += p[1];
        seed_com[2] += p[2];
        if !heavy_only || mol.atoms.elements[idx].0 != 1 {
            seed_pts.push(p);
        }
    }
    if seed_pts.is_empty() {
        seed_pts = seed_unwrapped.clone();
    }
    let inv_s = 1.0 / (seed_atoms.len().max(1) as f64);
    seed_com = [seed_com[0] * inv_s, seed_com[1] * inv_s, seed_com[2] * inv_s];
    let mut seed_radius = 0.0f64;
    for p in &seed_pts {
        let dx = p[0] - seed_com[0];
        let dy = p[1] - seed_com[1];
        let dz = p[2] - seed_com[2];
        seed_radius = seed_radius.max((dx * dx + dy * dy + dz * dz).sqrt());
    }

    let seed_label = mol
        .residues
        .get(seed_res_idx as i32)
        .map(|r| format!("{} #{}", r.res_name.trim(), r.res_seq))
        .unwrap_or_else(|| format!("RES #{seed_res_idx}"));

    let filter_tokens: Vec<String> = partner_filter
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .filter(|s| !s.is_empty())
        .map(|s| s.to_ascii_uppercase())
        .collect();

    let cutoff_sq = cutoff_ang * cutoff_ang;
    let mut candidates: Vec<DimerCandidate> = Vec::new();

    // 2. 遍历候选邻居分子（包围球初筛 + 精确最小原子距离计算）
    for (&res_idx, partner_atoms) in &res_atoms {
        if res_idx == seed_res_idx || partner_atoms.is_empty() {
            continue;
        }
        let Some(meta) = mol.residues.get(res_idx as i32) else {
            continue;
        };
        let rname = meta.res_name.trim().to_ascii_uppercase();
        if !filter_tokens.is_empty()
            && !filter_tokens
                .iter()
                .any(|tok| rname.contains(tok) || meta.res_seq.to_string() == *tok)
        {
            continue;
        }

        let partner_unwrapped = unwrap_residue_positions(mol, partner_atoms, cell, use_pbc);
        let mut p_com = [0.0f64; 3];
        for p in &partner_unwrapped {
            p_com[0] += p[0];
            p_com[1] += p[1];
            p_com[2] += p[2];
        }
        let inv_p = 1.0 / (partner_atoms.len() as f64);
        p_com = [p_com[0] * inv_p, p_com[1] * inv_p, p_com[2] * inv_p];

        // 计算邻居分子整体相对种子分子的最小镜像平移
        let d_com = min_image_delta(seed_com, p_com, cell, use_pbc);
        let shift = [
            seed_com[0] + d_com[0] - p_com[0],
            seed_com[1] + d_com[1] - p_com[1],
            seed_com[2] + d_com[2] - p_com[2],
        ];
        let com_dist = (d_com[0] * d_com[0] + d_com[1] * d_com[1] + d_com[2] * d_com[2]).sqrt();

        // 快速包围球剪枝
        let mut p_radius = 0.0f64;
        let mut p_pts: Vec<[f64; 3]> = Vec::with_capacity(partner_atoms.len());
        for (&idx, &p) in partner_atoms.iter().zip(partner_unwrapped.iter()) {
            let sp = [p[0] + shift[0], p[1] + shift[1], p[2] + shift[2]];
            let dx = sp[0] - (seed_com[0] + d_com[0]);
            let dy = sp[1] - (seed_com[1] + d_com[1]);
            let dz = sp[2] - (seed_com[2] + d_com[2]);
            p_radius = p_radius.max((dx * dx + dy * dy + dz * dz).sqrt());
            if !heavy_only || mol.atoms.elements[idx].0 != 1 {
                p_pts.push(sp);
            }
        }
        if com_dist > seed_radius + p_radius + cutoff_ang + 0.5 {
            continue;
        }
        if p_pts.is_empty() {
            for p in &partner_unwrapped {
                p_pts.push([p[0] + shift[0], p[1] + shift[1], p[2] + shift[2]]);
            }
        }

        // 精确计算最小原子距离与接触对数
        let mut min_sq = f64::INFINITY;
        let mut contacts = 0usize;
        for sp in &seed_pts {
            for pp in &p_pts {
                let dx = sp[0] - pp[0];
                let dy = sp[1] - pp[1];
                let dz = sp[2] - pp[2];
                let d2 = dx * dx + dy * dy + dz * dz;
                if d2 < min_sq {
                    min_sq = d2;
                }
                if d2 <= cutoff_sq {
                    contacts += 1;
                }
            }
        }

        if contacts > 0 && min_sq <= cutoff_sq {
            candidates.push(DimerCandidate {
                seed_res_idx,
                seed_label: seed_label.clone(),
                partner_res_idx: res_idx,
                partner_label: format!("{} #{}", meta.res_name.trim(), meta.res_seq),
                min_distance_ang: min_sq.sqrt(),
                com_distance_ang: com_dist,
                contact_pairs: contacts,
                total_atoms: seed_atoms.len() + partner_atoms.len(),
                seed_atoms: seed_atoms.clone(),
                partner_atoms: partner_atoms.clone(),
                partner_pbc_shift: shift,
            });
        }
    }

    candidates.sort_by(|a, b| a.min_distance_ang.total_cmp(&b.min_distance_ang));
    candidates.truncate(max_results.max(1));
    Ok(candidates)
}

/// 将指定 Dimer 按 PBC 解缠完整坐标序列化为 `.xyz` / `.pdb` / Gaussian `.gjf` 文本
pub fn format_dimer_export(
    mol: &Molecule,
    dimer: &DimerCandidate,
    fmt: DimerExportFormat,
    use_pbc: bool,
    gjf_route: &str,
    charge: i32,
    mult: i32,
) -> String {
    let cell = mol.cell.as_ref();
    let seed_pos = unwrap_residue_positions(mol, &dimer.seed_atoms, cell, use_pbc);
    let partner_pos_raw = unwrap_residue_positions(mol, &dimer.partner_atoms, cell, use_pbc);
    let partner_pos: Vec<[f64; 3]> = partner_pos_raw
        .into_iter()
        .map(|p| {
            [
                p[0] + dimer.partner_pbc_shift[0],
                p[1] + dimer.partner_pbc_shift[1],
                p[2] + dimer.partner_pbc_shift[2],
            ]
        })
        .collect();

    // 合并所有原子，并平移质心至原点方便量子化学计算收敛
    let mut rows: Vec<(usize, [f64; 3], bool)> =
        Vec::with_capacity(dimer.seed_atoms.len() + dimer.partner_atoms.len());
    let mut com = [0.0f64; 3];
    for (&idx, &p) in dimer.seed_atoms.iter().zip(seed_pos.iter()) {
        rows.push((idx, p, true));
        com[0] += p[0];
        com[1] += p[1];
        com[2] += p[2];
    }
    for (&idx, &p) in dimer.partner_atoms.iter().zip(partner_pos.iter()) {
        rows.push((idx, p, false));
        com[0] += p[0];
        com[1] += p[1];
        com[2] += p[2];
    }
    let inv = 1.0 / (rows.len().max(1) as f64);
    com = [com[0] * inv, com[1] * inv, com[2] * inv];

    let mut out = String::new();
    match fmt {
        DimerExportFormat::Xyz => {
            out.push_str(&format!("{}\n", rows.len()));
            out.push_str(&format!(
                "MolNova Dimer: {} <-> {} | d_min={:.3} A | d_COM={:.3} A | centered\n",
                dimer.seed_label, dimer.partner_label, dimer.min_distance_ang, dimer.com_distance_ang
            ));
            for (idx, p, _) in &rows {
                let sym = mol.atoms.elements[*idx].element().symbol;
                out.push_str(&format!(
                    "{:<4} {:12.6} {:12.6} {:12.6}\n",
                    sym,
                    p[0] - com[0],
                    p[1] - com[1],
                    p[2] - com[2]
                ));
            }
        }
        DimerExportFormat::GaussianGjf => {
            out.push_str("%nprocshared=16\n");
            out.push_str("%mem=32GB\n");
            out.push_str("%chk=dimer.chk\n");
            let route = if gjf_route.trim().is_empty() {
                "#p wB97XD/6-31G(d,p)"
            } else {
                gjf_route.trim()
            };
            out.push_str(&format!("{route}\n\n"));
            out.push_str(&format!(
                "MolNova Extracted Dimer {} <-> {} (d_min={:.3} A, d_COM={:.3} A)\n\n",
                dimer.seed_label, dimer.partner_label, dimer.min_distance_ang, dimer.com_distance_ang
            ));
            out.push_str(&format!("{charge} {mult}\n"));
            for (idx, p, _) in &rows {
                let sym = mol.atoms.elements[*idx].element().symbol;
                out.push_str(&format!(
                    " {:<4} {:12.6} {:12.6} {:12.6}\n",
                    sym,
                    p[0] - com[0],
                    p[1] - com[1],
                    p[2] - com[2]
                ));
            }
            out.push('\n');
        }
        DimerExportFormat::Pdb => {
            out.push_str(&format!(
                "REMARK   MolNova Extracted Dimer {} <-> {} d_min={:.3} A d_COM={:.3} A\n",
                dimer.seed_label, dimer.partner_label, dimer.min_distance_ang, dimer.com_distance_ang
            ));
            for (serial, (idx, p, is_seed)) in rows.iter().enumerate() {
                let sym = mol.atoms.elements[*idx].element().symbol;
                let aname = mol
                    .atom_names
                    .get(mol.atoms.name_indices[*idx])
                    .unwrap_or(sym);
                let res_idx = mol.atoms.residue_indices[*idx];
                let res_name = mol
                    .residues
                    .get(res_idx)
                    .map(|r| r.res_name.trim())
                    .unwrap_or("MOL");
                let chain = if *is_seed { 'A' } else { 'B' };
                let rseq = if *is_seed { 1 } else { 2 };
                out.push_str(&format!(
                    "ATOM  {:5} {:<4} {:>3} {}{:4}    {:8.3}{:8.3}{:8.3}  1.00  0.00          {:>2}\n",
                    (serial + 1) % 100_000,
                    &aname[..aname.len().min(4)],
                    &res_name[..res_name.len().min(3)],
                    chain,
                    rseq,
                    p[0] - com[0],
                    p[1] - com[1],
                    p[2] - com[2],
                    sym
                ));
            }
            out.push_str("END\n");
        }
    }
    out
}

/// 运行当前轨迹上的真实 Kabsch RMSD(t) 与 O(N) 流式 Welford RMSF 分析
pub fn run_trajectory_rmsd_rmsf(
    mol: &Molecule,
    traj: &mut TrajectoryCache,
    scope: MdAtomScope,
    selected_atoms: &BTreeSet<AtomId>,
    ref_frame_idx: usize,
    align: bool,
    max_atoms_cap: usize,
) -> Result<(RmsdSeriesReport, RmsfReport), String> {
    let total_frames = traj.frame_count();
    if total_frames == 0 {
        return Err("轨迹不含有效帧".to_string());
    }
    let traj_atoms = traj.atom_count();
    let mol_atoms = mol.atoms.len();
    let n_common = traj_atoms.min(mol_atoms);
    if n_common == 0 {
        return Err("分子与轨迹原子数为 0".to_string());
    }

    let mut indices: Vec<usize> = match scope {
        MdAtomScope::AllAtoms => (0..n_common).collect(),
        MdAtomScope::HeavyAtoms => (0..n_common)
            .filter(|&i| mol.atoms.elements[i].0 != 1)
            .collect(),
        MdAtomScope::SelectedAtoms => selected_atoms
            .iter()
            .map(|a| a.as_usize())
            .filter(|&i| i < n_common)
            .collect(),
    };
    if indices.is_empty() {
        return Err("所选 RMSD/RMSF 原子集合为空（请先选中原子或切换为重原子/全部原子）".to_string());
    }
    if indices.len() > max_atoms_cap.max(16) {
        let stride = indices.len().div_ceil(max_atoms_cap.max(16));
        indices = indices.into_iter().step_by(stride).collect();
    }

    let orig_idx = traj.current_index();
    let ref_idx = ref_frame_idx.min(total_frames - 1);
    let ref_frame = traj
        .seek(ref_idx)
        .map_err(|e| format!("读取参考帧失败: {e}"))?;
    let ref_coords: Vec<[f64; 3]> = indices
        .iter()
        .map(|&i| {
            let p = ref_frame.positions[i];
            [p[0] as f64, p[1] as f64, p[2] as f64]
        })
        .collect();

    let mut acc = StreamingRmsfAccumulator::new(indices.len())
        .map_err(|e| format!("初始化 RMSF 累加器失败: {e}"))?;
    let mut frame_indices = Vec::with_capacity(total_frames);
    let mut times_ps = Vec::with_capacity(total_frames);
    let mut rmsd_vals = Vec::with_capacity(total_frames);
    let do_align = align && indices.len() >= 3;

    for f in 0..total_frames {
        let fr = traj
            .seek(f)
            .map_err(|e| format!("读取第 {f} 帧失败: {e}"))?;
        let coords: Vec<[f64; 3]> = indices
            .iter()
            .map(|&i| {
                let p = fr.positions[i];
                [p[0] as f64, p[1] as f64, p[2] as f64]
            })
            .collect();
        let (r_val, aligned_pos) = if do_align {
            match kabsch_align(&coords, &ref_coords) {
                Ok(ka) => (ka.rmsd_angstrom, ka.aligned_positions),
                Err(_) => {
                    let r = rmsd(&coords, &ref_coords, false).unwrap_or(0.0);
                    (r, coords)
                }
            }
        } else {
            let r = rmsd(&coords, &ref_coords, false).unwrap_or(0.0);
            (r, coords)
        };
        acc.push_frame(&aligned_pos)
            .map_err(|e| format!("RMSF 累加失败: {e}"))?;
        frame_indices.push(f);
        times_ps.push(fr.time_ps);
        rmsd_vals.push(r_val);
    }

    let _ = traj.seek(orig_idx);
    let rmsf_vals = acc.finish().map_err(|e| format!("RMSF 汇总失败: {e}"))?;

    Ok((
        RmsdSeriesReport {
            frame_indices,
            times_ps,
            rmsd_angstrom: rmsd_vals,
            aligned: do_align,
            unit: "Angstrom".to_string(),
        },
        RmsfReport {
            atom_indices: indices,
            rmsf_angstrom: rmsf_vals,
            frame_count: total_frames,
            aligned: do_align,
            unit: "Angstrom".to_string(),
        },
    ))
}

/// 计算 3D 径向分布函数 RDF g(r)（支持 PBC 最小镜像与任意两选区表达式）
pub fn compute_rdf(
    mol: &Molecule,
    expr_a: &str,
    expr_b: &str,
    r_max: f64,
    dr: f64,
    use_pbc: bool,
) -> Result<RdfReport, String> {
    if mol.atom_count() == 0 {
        return Err("当前未加载分子体系".to_string());
    }
    let empty_sel = molnova_core::selection::SelectionSet::new();
    let mask_a = crate::layers::evaluate_layer_mask(mol, expr_a, &empty_sel, false);
    let mask_b = crate::layers::evaluate_layer_mask(mol, expr_b, &empty_sel, false);
    let mut group_a: Vec<usize> = mask_a
        .iter()
        .enumerate()
        .filter_map(|(i, &m)| m.then_some(i))
        .collect();
    let mut group_b: Vec<usize> = mask_b
        .iter()
        .enumerate()
        .filter_map(|(i, &m)| m.then_some(i))
        .collect();

    if group_a.is_empty() || group_b.is_empty() {
        return Err(format!(
            "RDF 选区为空：Group A={} 原子，Group B={} 原子（支持 element S / resname DON / all）",
            group_a.len(),
            group_b.len()
        ));
    }

    // 超大体系确定性均匀抽样防止主线程卡顿，确保交互秒级返回
    const MAX_GROUP: usize = 1500;
    if group_a.len() > MAX_GROUP {
        let step = group_a.len().div_ceil(MAX_GROUP);
        group_a = group_a.into_iter().step_by(step).collect();
    }
    if group_b.len() > MAX_GROUP {
        let step = group_b.len().div_ceil(MAX_GROUP);
        group_b = group_b.into_iter().step_by(step).collect();
    }

    let r_max = r_max.clamp(2.0, 30.0);
    let dr = dr.clamp(0.05, 1.0);
    let n_bins = ((r_max / dr).ceil() as usize).max(4);
    let mut hist = vec![0u64; n_bins];
    let cell = mol.cell.as_ref();
    let r_max_sq = r_max * r_max;

    for &ia in &group_a {
        let pa = atom_pos(mol, ia);
        for &ib in &group_b {
            if ia == ib {
                continue;
            }
            let pb = atom_pos(mol, ib);
            let d = min_image_delta(pa, pb, cell, use_pbc);
            let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            if d2 > 1e-8 && d2 < r_max_sq {
                let r = d2.sqrt();
                let bin = (r / dr) as usize;
                if bin < n_bins {
                    hist[bin] += 1;
                }
            }
        }
    }

    // 体积估算：优先使用晶胞真实体积，否则使用分子包围盒体积
    let volume = if let Some(c) = cell
        && use_pbc
        && c.a > 1e-3
        && c.b > 1e-3
        && c.c > 1e-3
    {
        c.a * c.b * c.c
    } else if let Some((mn, mx)) = mol.bounding_box() {
        ((mx[0] - mn[0]).max(1.0)) * ((mx[1] - mn[1]).max(1.0)) * ((mx[2] - mn[2]).max(1.0))
    } else {
        1000.0
    };

    let norm_prefactor = volume / ((group_a.len() as f64) * (group_b.len() as f64));
    let mut r_angstrom = Vec::with_capacity(n_bins);
    let mut g_r = Vec::with_capacity(n_bins);
    let mut peak_r = 0.0f64;
    let mut peak_g = 0.0f64;

    for (b, &cnt) in hist.iter().enumerate() {
        let r0 = b as f64 * dr;
        let r1 = (b + 1) as f64 * dr;
        let r_mid = 0.5 * (r0 + r1);
        let shell_vol = (4.0 / 3.0) * std::f64::consts::PI * (r1.powi(3) - r0.powi(3));
        let g = if shell_vol > 1e-9 {
            (cnt as f64) * norm_prefactor / shell_vol
        } else {
            0.0
        };
        if g > peak_g {
            peak_g = g;
            peak_r = r_mid;
        }
        r_angstrom.push(r_mid);
        g_r.push(g);
    }

    Ok(RdfReport {
        r_angstrom,
        g_r,
        group_a_count: group_a.len(),
        group_b_count: group_b.len(),
        peak_r,
        peak_g,
        used_pbc: use_pbc && cell.is_some(),
        volume_ang3: volume,
    })
}

/// 轻量内嵌 2D 科研折线图绘制器（支持多曲线、网格、极值刻度与鼠标悬停十字读数）
pub fn draw_2d_curve_plot(
    ui: &mut egui::Ui,
    dark_mode: bool,
    title: &str,
    x_label: &str,
    y_label: &str,
    series: &[(&str, Color32, &[f64], &[f64])],
    height: f32,
) {
    let width = ui.available_width().max(180.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let painter = ui.painter_at(rect);

    let bg = if dark_mode {
        Color32::from_rgb(13, 17, 26)
    } else {
        Color32::from_rgb(252, 253, 255)
    };
    let border = if dark_mode {
        Color32::from_rgb(46, 59, 82)
    } else {
        Color32::from_rgb(203, 213, 225)
    };
    let grid = if dark_mode {
        Color32::from_rgba_unmultiplied(71, 85, 105, 90)
    } else {
        Color32::from_rgba_unmultiplied(148, 163, 184, 90)
    };
    let text_col = if dark_mode {
        Color32::from_rgb(198, 210, 228)
    } else {
        Color32::from_rgb(51, 65, 85)
    };

    painter.rect(
        rect,
        CornerRadius::same(6),
        bg,
        Stroke::new(1.0, border),
        egui::StrokeKind::Middle,
    );

    let pad_l = 42.0;
    let pad_r = 10.0;
    let pad_t = 20.0;
    let pad_b = 22.0;
    let plot = Rect::from_min_max(
        Pos2::new(rect.min.x + pad_l, rect.min.y + pad_t),
        Pos2::new(rect.max.x - pad_r, rect.max.y - pad_b),
    );
    if plot.width() < 20.0 || plot.height() < 20.0 {
        return;
    }

    painter.text(
        Pos2::new(rect.min.x + 8.0, rect.min.y + 4.0),
        egui::Align2::LEFT_TOP,
        title,
        FontId::proportional(11.0),
        text_col,
    );

    // 统计全部曲线的 X / Y 范围
    let mut x_min = f64::INFINITY;
    let mut x_max = f64::NEG_INFINITY;
    let mut y_min = f64::INFINITY;
    let mut y_max = f64::NEG_INFINITY;
    for &(_, _, xs, ys) in series {
        for (&x, &y) in xs.iter().zip(ys.iter()) {
            if x.is_finite() && y.is_finite() {
                x_min = x_min.min(x);
                x_max = x_max.max(x);
                y_min = y_min.min(y);
                y_max = y_max.max(y);
            }
        }
    }
    if !x_min.is_finite() || !y_min.is_finite() {
        return;
    }
    if (x_max - x_min).abs() < 1e-9 {
        x_max = x_min + 1.0;
    }
    if (y_max - y_min).abs() < 1e-9 {
        y_max = y_min + 1.0;
    }
    let y_pad = (y_max - y_min) * 0.08;
    let y_lo = (y_min - y_pad).min(y_min);
    let y_hi = y_max + y_pad;

    // 网格线与刻度文字
    for i in 0..=3 {
        let t = i as f32 / 3.0;
        let py = plot.max.y - t * plot.height();
        painter.line_segment(
            [Pos2::new(plot.min.x, py), Pos2::new(plot.max.x, py)],
            Stroke::new(0.7, grid),
        );
        let yv = y_lo + (t as f64) * (y_hi - y_lo);
        painter.text(
            Pos2::new(plot.min.x - 4.0, py),
            egui::Align2::RIGHT_CENTER,
            format!("{yv:.2}"),
            FontId::monospace(9.5),
            text_col,
        );
    }
    painter.text(
        Pos2::new(plot.min.x, plot.max.y + 4.0),
        egui::Align2::LEFT_TOP,
        format!("{x_min:.1}"),
        FontId::monospace(9.5),
        text_col,
    );
    painter.text(
        Pos2::new(plot.max.x, plot.max.y + 4.0),
        egui::Align2::RIGHT_TOP,
        format!("{x_max:.1} {x_label}"),
        FontId::monospace(9.5),
        text_col,
    );
    painter.text(
        Pos2::new(rect.max.x - 8.0, rect.min.y + 4.0),
        egui::Align2::RIGHT_TOP,
        y_label,
        FontId::proportional(9.5),
        text_col,
    );

    // 绘制每条折线
    for &(_, col, xs, ys) in series {
        let n = xs.len().min(ys.len());
        if n < 2 {
            continue;
        }
        let step = (n / 320).max(1);
        let mut pts = Vec::with_capacity(n / step + 2);
        for i in (0..n).step_by(step) {
            let nx = ((xs[i] - x_min) / (x_max - x_min)) as f32;
            let ny = ((ys[i] - y_lo) / (y_hi - y_lo)) as f32;
            pts.push(Pos2::new(
                plot.min.x + nx.clamp(0.0, 1.0) * plot.width(),
                plot.max.y - ny.clamp(0.0, 1.0) * plot.height(),
            ));
        }
        painter.add(egui::Shape::line(pts, Stroke::new(1.8, col)));
    }

    // 悬停读数十字准星
    if let Some(hp) = response.hover_pos()
        && plot.contains(hp)
    {
        painter.line_segment(
            [Pos2::new(hp.x, plot.min.y), Pos2::new(hp.x, plot.max.y)],
            Stroke::new(0.8, Color32::from_rgb(250, 204, 21)),
        );
        let nx = ((hp.x - plot.min.x) / plot.width()) as f64;
        let xv = x_min + nx * (x_max - x_min);
        if let Some(&(_, _, xs, ys)) = series.first()
            && !xs.is_empty()
            && !ys.is_empty()
        {
            let best_i = xs
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| (*a - xv).abs().total_cmp(&(*b - xv).abs()))
                .map(|(i, _)| i)
                .unwrap_or(0);
            if best_i < ys.len() {
                painter.text(
                    Pos2::new(plot.center().x, plot.min.y + 2.0),
                    egui::Align2::CENTER_TOP,
                    format!("x={:.2}, y={:.3}", xs[best_i], ys[best_i]),
                    FontId::monospace(10.0),
                    Color32::from_rgb(250, 204, 21),
                );
            }
        }
    }
}

impl AnalysisWorkbench {
    /// 可复用的 Dimer 扫描与 PBC 解缠导出卡片
    pub fn ui_dimer_section(
        &mut self,
        ui: &mut egui::Ui,
        mol: &Molecule,
        dark_mode: bool,
        zh: bool,
    ) -> AnalysisAction {
        let mut action = AnalysisAction::default();
        let accent = if dark_mode {
            Color32::from_rgb(56, 189, 248)
        } else {
            Color32::from_rgb(37, 99, 235)
        };
        let muted = if dark_mode {
            Color32::from_rgb(138, 154, 180)
        } else {
            Color32::from_rgb(100, 116, 139)
        };
        crate::theme::studio_card(
            ui,
            dark_mode,
            Some(if zh {
                "单分子种子 Dimer 提取 (XYZ / PDB / GJF)"
            } else {
                "Single-Seed Dimer Extractor"
            }),
            |ui| {
                if mol.residues.is_empty() {
                    ui.label(RichText::new("当前结构缺少残基信息").color(muted));
                    return;
                }
                let max_res = mol.residues.len().saturating_sub(1);
                self.dimer_seed_res_idx = self.dimer_seed_res_idx.min(max_res);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if zh { "种子残基:" } else { "Seed:" }).small());
                    ui.add(egui::DragValue::new(&mut self.dimer_seed_res_idx).range(0..=max_res));
                    ui.label(RichText::new(if zh { "邻居:" } else { "Filter:" }).small());
                    ui.add(
                        egui::TextEdit::singleline(&mut self.dimer_partner_filter)
                            .hint_text("ACC / DON / 留空")
                            .desired_width(90.0),
                    );
                });
                ui.add(
                    egui::Slider::new(&mut self.dimer_cutoff_ang, 2.0..=12.0)
                        .text(if zh { "截断 Å" } else { "Cutoff Å" }),
                );
                if ui.button(if zh { "扫描当前种子 Dimer" } else { "Scan Seed Dimers" }).clicked() {
                    match scan_dimers(
                        mol,
                        self.dimer_seed_res_idx as u32,
                        self.dimer_cutoff_ang as f64,
                        &self.dimer_partner_filter,
                        self.dimer_use_pbc,
                        self.dimer_heavy_only_dist,
                        self.dimer_max_results,
                    ) {
                        Ok(list) => {
                            self.dimer_status = Some(format!("找到 {} 组近邻 Dimer", list.len()));
                            self.dimer_results = list;
                            self.active_dimer_index = None;
                        }
                        Err(e) => self.dimer_status = Some(e),
                    }
                }
                if let Some(ref st) = self.dimer_status {
                    ui.label(RichText::new(st).small().color(accent));
                }
                if !self.dimer_results.is_empty() {
                    egui::ScrollArea::vertical()
                        .id_salt("reusable_dimer_results_scroll")
                        .max_height(180.0)
                        .show(ui, |ui| {
                            for (idx, d) in self.dimer_results.iter().enumerate() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "#{:02} {}↔{} d={:.2}Å",
                                            idx + 1,
                                            d.seed_label,
                                            d.partner_label,
                                            d.min_distance_ang
                                        ))
                                        .small(),
                                    );
                                    if ui.small_button(if zh { "聚焦" } else { "Focus" }).clicked() {
                                        let mut all = d.seed_atoms.clone();
                                        all.extend_from_slice(&d.partner_atoms);
                                        action.focus_dimer_atoms = Some(all);
                                        self.active_dimer_index = Some(idx);
                                    }
                                    if ui.small_button("XYZ").clicked() {
                                        action.export_dimer = Some((idx, DimerExportFormat::Xyz));
                                    }
                                    if ui.small_button("GJF").clicked() {
                                        action.export_dimer = Some((idx, DimerExportFormat::GaussianGjf));
                                    }
                                });
                            }
                        });
                }
            },
        );
        action
    }

    /// 可复用的 GROMACS .xvg 曲线卡片
    pub fn ui_xvg_card(
        &mut self,
        ui: &mut egui::Ui,
        dark_mode: bool,
        zh: bool,
    ) -> AnalysisAction {
        let mut action = AnalysisAction::default();
        let muted = if dark_mode {
            Color32::from_rgb(138, 154, 180)
        } else {
            Color32::from_rgb(100, 116, 139)
        };
        crate::theme::studio_card(
            ui,
            dark_mode,
            Some(if zh {
                "GROMACS .xvg 曲线分析与导出"
            } else {
                "GROMACS .xvg Curve Viewer"
            }),
            |ui| {
                if ui
                    .button(if zh { "打开 .xvg 文件..." } else { "Open .xvg File..." })
                    .clicked()
                {
                    action.request_open_xvg = true;
                }
                if let Some(ref e) = self.xvg_error {
                    ui.colored_label(Color32::from_rgb(248, 113, 113), e);
                }
                if let Some(ref ds) = self.xvg_dataset {
                    let palette = [
                        Color32::from_rgb(56, 189, 248),
                        Color32::from_rgb(249, 115, 22),
                        Color32::from_rgb(74, 222, 128),
                        Color32::from_rgb(192, 132, 252),
                    ];
                    let plot_series: Vec<(&str, Color32, &[f64], &[f64])> = ds
                        .series
                        .iter()
                        .enumerate()
                        .take(4)
                        .map(|(i, s)| {
                            (
                                s.legend.as_str(),
                                palette[i % palette.len()],
                                ds.x_values.as_slice(),
                                s.values.as_slice(),
                            )
                        })
                        .collect();
                    let title = if ds.title.is_empty() {
                        "XVG Curve"
                    } else {
                        ds.title.as_str()
                    };
                    draw_2d_curve_plot(
                        ui,
                        dark_mode,
                        title,
                        &ds.x_label,
                        &ds.y_label,
                        &plot_series,
                        140.0,
                    );
                    for st in ds.series_stats().iter().take(4) {
                        ui.label(
                            RichText::new(format!(
                                "{}: 均值 {:.3} ± {:.3} (N={})",
                                st.legend, st.mean, st.std_dev, st.sample_count
                            ))
                            .monospace()
                            .size(10.5)
                            .color(muted),
                        );
                    }
                    if ui
                        .small_button(if zh { "导出 XVG CSV..." } else { "Export XVG CSV..." })
                        .clicked()
                    {
                        let mut csv = String::from("x");
                        for s in &ds.series {
                            csv.push(',');
                            csv.push_str(&s.legend.replace(',', "_"));
                        }
                        csv.push('\n');
                        for row in 0..ds.x_values.len() {
                            csv.push_str(&format!("{:.6}", ds.x_values[row]));
                            for s in &ds.series {
                                csv.push_str(&format!(",{:.6}", s.values[row]));
                            }
                            csv.push('\n');
                        }
                        action.export_csv_content = Some(csv);
                    }
                }
            },
        );
        action
    }

    /// 渲染左侧「分析」标签页下的完整 VMD 级科学分析界面
    #[allow(clippy::too_many_arguments)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        mol: Option<&Molecule>,
        trajectory: &mut Option<TrajectoryCache>,
        selected_atom_id: Option<usize>,
        selection_set: &BTreeSet<AtomId>,
        osc_panel: &mut crate::panels::OscPanel,
        dark_mode: bool,
        zh: bool,
    ) -> AnalysisAction {
        let mut action = AnalysisAction::default();
        let accent = if dark_mode {
            Color32::from_rgb(56, 189, 248)
        } else {
            Color32::from_rgb(37, 99, 235)
        };
        let muted = if dark_mode {
            Color32::from_rgb(138, 154, 180)
        } else {
            Color32::from_rgb(100, 116, 139)
        };

        // 顶部分析子模块切换条
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
            for (tab, cn, en) in [
                (AnalysisSubTab::Dimer, "Dimer 提取", "Dimer"),
                (AnalysisSubTab::QcSurface, "轨道/ESP/RDG", "QC Cube"),
                (AnalysisSubTab::Trajectory, "MD 轨迹", "MD Traj"),
                (AnalysisSubTab::RdfXvg, "RDF / XVG", "RDF/XVG"),
                (AnalysisSubTab::Osc, "OSC 形态", "OSC"),
            ] {
                if ui
                    .selectable_label(
                        self.sub_tab == tab,
                        RichText::new(if zh { cn } else { en }).strong().small(),
                    )
                    .clicked()
                {
                    self.sub_tab = tab;
                }
            }
        });
        ui.add_space(6.0);

        match self.sub_tab {
            AnalysisSubTab::QcSurface => {
                // 由 AppState 在外层渲染 QcVolumeStudio（避免循环借用）
            }
            AnalysisSubTab::Dimer => {
                crate::theme::studio_card(
                    ui,
                    dark_mode,
                    Some(if zh {
                        "Dimer / 近邻团簇提取 (PBC 解缠导出)"
                    } else {
                        "Dimer / Neighbor Cluster Extractor"
                    }),
                    |ui| {
                        let Some(m) = mol else {
                            ui.label(
                                RichText::new(if zh {
                                    "请先打开分子或 MD 体系文件（如 .pdb / .gro）。"
                                } else {
                                    "Open a molecular structure (.pdb/.gro) first."
                                })
                                .color(muted),
                            );
                            return;
                        };
                        let res_count = m.residues.len();
                        ui.label(
                            RichText::new(format!(
                                "{}: {} | {}: {}",
                                if zh { "总分子/残基数" } else { "Residues" },
                                res_count,
                                if zh { "周期盒" } else { "PBC Box" },
                                if m.cell.is_some() {
                                    if zh { "已检测" } else { "Present" }
                                } else if zh {
                                    "无"
                                } else {
                                    "None"
                                }
                            ))
                            .small()
                            .color(muted),
                        );
                        ui.add_space(4.0);

                        // 一键拾取当前选中原子所属分子作为 Seed
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .button(if zh {
                                    "采用当前选中原子所在分子"
                                } else {
                                    "Use Picked Atom's Molecule"
                                })
                                .clicked()
                            {
                                let pick_idx = selected_atom_id
                                    .or_else(|| selection_set.iter().next().map(|a| a.as_usize()));
                                if let Some(ai) = pick_idx
                                    && ai < m.atoms.len()
                                {
                                    let r = m.atoms.residue_indices[ai];
                                    if r >= 0 {
                                        self.dimer_seed_res_idx = r as usize;
                                        self.dimer_status = Some(format!(
                                            "已锁定种子分子索引 #{}",
                                            self.dimer_seed_res_idx
                                        ));
                                    }
                                } else {
                                    self.dimer_status = Some(
                                        "请先在 3D 视口左键点击任意原子，或在下方直接输入残基编号"
                                            .to_string(),
                                    );
                                }
                            }
                            if ui
                                .small_button(if zh { "恢复显示全体系" } else { "Show All" })
                                .clicked()
                            {
                                action.restore_all_visibility = true;
                                self.active_dimer_index = None;
                            }
                        });

                        ui.add_space(4.0);
                        let max_res = res_count.saturating_sub(1);
                        self.dimer_seed_res_idx = self.dimer_seed_res_idx.min(max_res);
                        let seed_preview = m
                            .residues
                            .get(self.dimer_seed_res_idx as i32)
                            .map(|r| format!("{} #{}", r.res_name.trim(), r.res_seq))
                            .unwrap_or_else(|| "-".to_string());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(if zh { "种子残基:" } else { "Seed:" }).small());
                            ui.add(
                                egui::DragValue::new(&mut self.dimer_seed_res_idx)
                                    .range(0..=max_res),
                            );
                            ui.label(RichText::new(seed_preview).small().strong().color(accent));
                        });

                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(if zh { "邻居筛选:" } else { "Partner:" }).small(),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut self.dimer_partner_filter)
                                    .hint_text("留空=全部, 或 ACC / DON / Y6")
                                    .desired_width((ui.available_width() - 8.0).max(80.0)),
                            );
                        });

                        ui.add(
                            egui::Slider::new(&mut self.dimer_cutoff_ang, 2.0..=12.0)
                                .text(if zh { "截断距离 Å" } else { "Cutoff Å" }),
                        );
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(
                                &mut self.dimer_use_pbc,
                                if zh { "PBC 最小镜像" } else { "PBC Min-Image" },
                            );
                            ui.checkbox(
                                &mut self.dimer_heavy_only_dist,
                                if zh { "仅按重原子测距" } else { "Heavy Atoms Only" },
                            );
                        });

                        ui.add_space(4.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(if zh {
                                        "扫描近邻 Dimer 对"
                                    } else {
                                        "Scan Neighbor Dimers"
                                    })
                                    .strong(),
                                )
                                .fill(Color32::from_rgb(37, 99, 235)),
                            )
                            .clicked()
                        {
                            match scan_dimers(
                                m,
                                self.dimer_seed_res_idx as u32,
                                self.dimer_cutoff_ang as f64,
                                &self.dimer_partner_filter,
                                self.dimer_use_pbc,
                                self.dimer_heavy_only_dist,
                                self.dimer_max_results,
                            ) {
                                Ok(list) => {
                                    self.dimer_status = Some(format!(
                                        "在 {:.1} Å 内找到 {} 组近邻 Dimer（按 d_min 排序）",
                                        self.dimer_cutoff_ang,
                                        list.len()
                                    ));
                                    self.dimer_results = list;
                                    self.active_dimer_index = None;
                                }
                                Err(e) => {
                                    self.dimer_status = Some(e);
                                }
                            }
                        }

                        if let Some(ref st) = self.dimer_status {
                            ui.add_space(3.0);
                            ui.label(RichText::new(st).small().color(accent));
                        }

                        // Gaussian .gjf 头部配置折叠项
                        ui.add_space(4.0);
                        ui.collapsing(
                            if zh {
                                "Gaussian .gjf 导出模板设置"
                            } else {
                                "Gaussian .gjf Template"
                            },
                            |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.gjf_route_card)
                                        .desired_width(ui.available_width()),
                                );
                                ui.horizontal(|ui| {
                                    ui.label(if zh { "电荷:" } else { "Chg:" });
                                    ui.add(egui::DragValue::new(&mut self.gjf_charge).range(-8..=8));
                                    ui.label(if zh { "多重度:" } else { "Mult:" });
                                    ui.add(
                                        egui::DragValue::new(&mut self.gjf_multiplicity)
                                            .range(1..=9),
                                    );
                                });
                            },
                        );

                        // 结果列表（支持一键 3D 孤立聚焦 + 导出 XYZ / PDB / GJF）
                        if !self.dimer_results.is_empty() {
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical()
                                .id_salt("dimer_results_scroll")
                                .max_height(260.0)
                                .show(ui, |ui| {
                                    for (idx, d) in self.dimer_results.iter().enumerate() {
                                        let is_active = self.active_dimer_index == Some(idx);
                                        egui::Frame::NONE
                                            .fill(if is_active {
                                                Color32::from_rgba_unmultiplied(37, 99, 235, 45)
                                            } else if dark_mode {
                                                Color32::from_rgb(16, 21, 31)
                                            } else {
                                                Color32::from_rgb(241, 245, 250)
                                            })
                                            .stroke(Stroke::new(
                                                1.0,
                                                if is_active {
                                                    accent
                                                } else if dark_mode {
                                                    Color32::from_rgb(44, 58, 82)
                                                } else {
                                                    Color32::from_rgb(203, 213, 225)
                                                },
                                            ))
                                            .corner_radius(CornerRadius::same(6))
                                            .inner_margin(egui::Margin::same(6))
                                            .show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "#{:02}  {} ↔ {}",
                                                        idx + 1,
                                                        d.seed_label,
                                                        d.partner_label
                                                    ))
                                                    .strong()
                                                    .small(),
                                                );
                                                ui.label(
                                                    RichText::new(format!(
                                                        "d_min = {:.2} Å | d_COM = {:.2} Å | 接触 {} | {} 原子",
                                                        d.min_distance_ang,
                                                        d.com_distance_ang,
                                                        d.contact_pairs,
                                                        d.total_atoms
                                                    ))
                                                    .monospace()
                                                    .size(10.5)
                                                    .color(muted),
                                                );
                                                ui.horizontal_wrapped(|ui| {
                                                    if ui
                                                        .small_button(if zh {
                                                            "3D 孤立聚焦"
                                                        } else {
                                                            "Isolate 3D"
                                                        })
                                                        .clicked()
                                                    {
                                                        let mut all = d.seed_atoms.clone();
                                                        all.extend_from_slice(&d.partner_atoms);
                                                        action.focus_dimer_atoms = Some(all);
                                                        self.active_dimer_index = Some(idx);
                                                    }
                                                    if ui.small_button("XYZ").clicked() {
                                                        action.export_dimer =
                                                            Some((idx, DimerExportFormat::Xyz));
                                                    }
                                                    if ui.small_button("PDB").clicked() {
                                                        action.export_dimer =
                                                            Some((idx, DimerExportFormat::Pdb));
                                                    }
                                                    if ui.small_button("Gaussian .gjf").clicked() {
                                                        action.export_dimer = Some((
                                                            idx,
                                                            DimerExportFormat::GaussianGjf,
                                                        ));
                                                    }
                                                });
                                            });
                                        ui.add_space(4.0);
                                    }
                                });
                        }
                    },
                );
            }

            AnalysisSubTab::Trajectory => {
                crate::theme::studio_card(
                    ui,
                    dark_mode,
                    Some(if zh {
                        "分子动力学轨迹加载与 RMSD / RMSF 分析"
                    } else {
                        "MD Trajectory & RMSD / RMSF"
                    }),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(if zh {
                                            "加载轨迹 (.xtc / .gro)..."
                                        } else {
                                            "Load Trajectory..."
                                        })
                                        .strong(),
                                    )
                                    .fill(Color32::from_rgb(37, 99, 235)),
                                )
                                .clicked()
                            {
                                action.request_open_trajectory = true;
                            }
                        });

                        if let Some(traj) = trajectory.as_mut() {
                            ui.add_space(4.0);
                            let fname = self
                                .trajectory_path
                                .as_ref()
                                .and_then(|p| p.file_name())
                                .and_then(|n| n.to_str())
                                .unwrap_or("Trajectory");
                            ui.label(
                                RichText::new(format!(
                                    "{fname} · {} 帧 · {} 原子",
                                    traj.frame_count(),
                                    traj.atom_count()
                                ))
                                .small()
                                .color(accent),
                            );
                            ui.separator();

                            ui.horizontal_wrapped(|ui| {
                                for (sc, cn, en) in [
                                    (MdAtomScope::HeavyAtoms, "重原子", "Heavy"),
                                    (MdAtomScope::AllAtoms, "全部原子", "All"),
                                    (MdAtomScope::SelectedAtoms, "当前选区", "Selected"),
                                ] {
                                    if ui
                                        .selectable_label(self.md_scope == sc, if zh { cn } else { en })
                                        .clicked()
                                    {
                                        self.md_scope = sc;
                                    }
                                }
                            });

                            ui.horizontal(|ui| {
                                ui.checkbox(
                                    &mut self.md_align_kabsch,
                                    if zh { "Kabsch 刚体对齐" } else { "Kabsch Align" },
                                );
                                ui.label(RichText::new(if zh { "参考帧:" } else { "Ref:" }).small());
                                let max_f = traj.frame_count().saturating_sub(1);
                                self.md_ref_frame = self.md_ref_frame.min(max_f);
                                ui.add(egui::DragValue::new(&mut self.md_ref_frame).range(0..=max_f));
                            });

                            ui.add_space(4.0);
                            if ui
                                .button(if zh {
                                    "计算全轨迹 RMSD(t) & RMSF"
                                } else {
                                    "Compute RMSD & RMSF"
                                })
                                .clicked()
                            {
                                if let Some(m) = mol {
                                    match run_trajectory_rmsd_rmsf(
                                        m,
                                        traj,
                                        self.md_scope,
                                        selection_set,
                                        self.md_ref_frame,
                                        self.md_align_kabsch,
                                        self.md_max_atoms_cap,
                                    ) {
                                        Ok((rmsd_rep, rmsf_rep)) => {
                                            self.rmsd_report = Some(rmsd_rep);
                                            self.rmsf_report = Some(rmsf_rep);
                                            self.md_error = None;
                                        }
                                        Err(e) => {
                                            self.md_error = Some(e);
                                        }
                                    }
                                } else {
                                    self.md_error = Some("请先加载对应的拓扑结构文件（.gro / .pdb）".to_string());
                                }
                            }
                        } else {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(if zh {
                                    "工作流：① 先打开拓扑结构 (.gro / .pdb) → ② 点击上方加载 GROMACS .xtc 或多帧 .gro 轨迹 → ③ 底部时间轴实时播放 + 计算 Kabsch RMSD / Welford RMSF 曲线。"
                                } else {
                                    "Workflow: Open topology (.gro/.pdb) -> Load .xtc / multi-frame .gro trajectory -> Play timeline & run Kabsch RMSD/RMSF."
                                })
                                .small()
                                .color(muted),
                            );
                        }

                        if let Some(ref err) = self.md_error {
                            ui.colored_label(Color32::from_rgb(248, 113, 113), err);
                        }

                        if let Some(ref rep) = self.rmsd_report {
                            ui.add_space(6.0);
                            let mean = rep.rmsd_angstrom.iter().sum::<f64>()
                                / (rep.rmsd_angstrom.len().max(1) as f64);
                            let max_v = rep
                                .rmsd_angstrom
                                .iter()
                                .copied()
                                .fold(0.0f64, f64::max);
                            ui.label(
                                RichText::new(format!(
                                    "RMSD 均值: {mean:.3} Å | 峰值: {max_v:.3} Å ({} 帧)",
                                    rep.frame_indices.len()
                                ))
                                .small()
                                .color(accent),
                            );
                            draw_2d_curve_plot(
                                ui,
                                dark_mode,
                                "RMSD(t)",
                                "ps",
                                "Å",
                                &[("RMSD", Color32::from_rgb(56, 189, 248), &rep.times_ps, &rep.rmsd_angstrom)],
                                135.0,
                            );
                            if ui
                                .small_button(if zh { "导出 RMSD CSV..." } else { "Export RMSD CSV..." })
                                .clicked()
                            {
                                let mut csv = String::from("frame,time_ps,rmsd_angstrom\n");
                                for i in 0..rep.frame_indices.len() {
                                    csv.push_str(&format!(
                                        "{},{:.6},{:.6}\n",
                                        rep.frame_indices[i],
                                        rep.times_ps[i],
                                        rep.rmsd_angstrom[i]
                                    ));
                                }
                                action.export_csv_content = Some(csv);
                            }
                        }

                        if let Some(ref rf) = self.rmsf_report {
                            ui.add_space(6.0);
                            let xs: Vec<f64> = rf.atom_indices.iter().map(|&i| i as f64).collect();
                            draw_2d_curve_plot(
                                ui,
                                dark_mode,
                                "RMSF (Per Atom)",
                                "atom",
                                "Å",
                                &[("RMSF", Color32::from_rgb(249, 115, 22), &xs, &rf.rmsf_angstrom)],
                                125.0,
                            );
                            if ui
                                .small_button(if zh { "导出 RMSF CSV..." } else { "Export RMSF CSV..." })
                                .clicked()
                            {
                                let mut csv = String::from("atom_index,rmsf_angstrom\n");
                                for i in 0..rf.atom_indices.len() {
                                    csv.push_str(&format!(
                                        "{},{:.6}\n",
                                        rf.atom_indices[i], rf.rmsf_angstrom[i]
                                    ));
                                }
                                action.export_csv_content = Some(csv);
                            }
                        }
                    },
                );
            }

            AnalysisSubTab::RdfXvg => {
                // 1. 径向分布函数 RDF g(r)
                crate::theme::studio_card(
                    ui,
                    dark_mode,
                    Some(if zh {
                        "径向分布函数 RDF g(r)"
                    } else {
                        "Radial Distribution Function g(r)"
                    }),
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("组 A:").small());
                            ui.add(
                                egui::TextEdit::singleline(&mut self.rdf_group_a_expr)
                                    .hint_text("element S / resname DON")
                                    .desired_width((ui.available_width() - 8.0).max(80.0)),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("组 B:").small());
                            ui.add(
                                egui::TextEdit::singleline(&mut self.rdf_group_b_expr)
                                    .hint_text("element F Cl / resname ACC")
                                    .desired_width((ui.available_width() - 8.0).max(80.0)),
                            );
                        });
                        ui.add(
                            egui::Slider::new(&mut self.rdf_rmax_ang, 4.0..=20.0)
                                .text(if zh { "最大半径 r_max Å" } else { "r_max Å" }),
                        );
                        ui.add(
                            egui::Slider::new(&mut self.rdf_dr_ang, 0.05..=0.5)
                                .text(if zh { "步长 dr Å" } else { "dr Å" }),
                        );
                        ui.horizontal(|ui| {
                            ui.checkbox(
                                &mut self.rdf_use_pbc,
                                if zh { "使用 PBC 周期盒" } else { "Use PBC" },
                            );
                            if ui
                                .add_enabled(
                                    mol.is_some(),
                                    egui::Button::new(if zh { "计算 g(r)" } else { "Compute g(r)" }),
                                )
                                .clicked()
                                && let Some(m) = mol
                            {
                                match compute_rdf(
                                    m,
                                    &self.rdf_group_a_expr,
                                    &self.rdf_group_b_expr,
                                    self.rdf_rmax_ang as f64,
                                    self.rdf_dr_ang as f64,
                                    self.rdf_use_pbc,
                                ) {
                                    Ok(rep) => {
                                        self.rdf_report = Some(rep);
                                        self.rdf_error = None;
                                    }
                                    Err(e) => {
                                        self.rdf_error = Some(e);
                                    }
                                }
                            }
                        });

                        if let Some(ref e) = self.rdf_error {
                            ui.colored_label(Color32::from_rgb(248, 113, 113), e);
                        }
                        if let Some(ref r) = self.rdf_report {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "首峰 r = {:.2} Å (g = {:.2}) | A={} B={}",
                                    r.peak_r, r.peak_g, r.group_a_count, r.group_b_count
                                ))
                                .small()
                                .color(accent),
                            );
                            draw_2d_curve_plot(
                                ui,
                                dark_mode,
                                "RDF g(r)",
                                "Å",
                                "g(r)",
                                &[("g(r)", Color32::from_rgb(34, 211, 238), &r.r_angstrom, &r.g_r)],
                                135.0,
                            );
                            if ui
                                .small_button(if zh { "导出 RDF CSV..." } else { "Export RDF CSV..." })
                                .clicked()
                            {
                                let mut csv = String::from("r_angstrom,g_r\n");
                                for i in 0..r.r_angstrom.len() {
                                    csv.push_str(&format!(
                                        "{:.4},{:.6}\n",
                                        r.r_angstrom[i], r.g_r[i]
                                    ));
                                }
                                action.export_csv_content = Some(csv);
                            }
                        }
                    },
                );

                ui.add_space(8.0);

                // 2. GROMACS XVG 曲线绘图器
                crate::theme::studio_card(
                    ui,
                    dark_mode,
                    Some(if zh {
                        "GROMACS .xvg 曲线分析与导出"
                    } else {
                        "GROMACS .xvg Curve Viewer"
                    }),
                    |ui| {
                        if ui
                            .button(if zh { "打开 .xvg 文件..." } else { "Open .xvg File..." })
                            .clicked()
                        {
                            action.request_open_xvg = true;
                        }
                        if let Some(ref e) = self.xvg_error {
                            ui.colored_label(Color32::from_rgb(248, 113, 113), e);
                        }
                        if let Some(ref ds) = self.xvg_dataset {
                            let palette = [
                                Color32::from_rgb(56, 189, 248),
                                Color32::from_rgb(249, 115, 22),
                                Color32::from_rgb(74, 222, 128),
                                Color32::from_rgb(192, 132, 252),
                            ];
                            let plot_series: Vec<(&str, Color32, &[f64], &[f64])> = ds
                                .series
                                .iter()
                                .enumerate()
                                .take(4)
                                .map(|(i, s)| {
                                    (
                                        s.legend.as_str(),
                                        palette[i % palette.len()],
                                        ds.x_values.as_slice(),
                                        s.values.as_slice(),
                                    )
                                })
                                .collect();
                            let title = if ds.title.is_empty() {
                                "XVG Curve"
                            } else {
                                ds.title.as_str()
                            };
                            draw_2d_curve_plot(
                                ui,
                                dark_mode,
                                title,
                                &ds.x_label,
                                &ds.y_label,
                                &plot_series,
                                140.0,
                            );
                            for st in ds.series_stats().iter().take(4) {
                                ui.label(
                                    RichText::new(format!(
                                        "{}: 均值 {:.3} ± {:.3} (N={})",
                                        st.legend, st.mean, st.std_dev, st.sample_count
                                    ))
                                    .monospace()
                                    .size(10.5)
                                    .color(muted),
                                );
                            }
                            if ui
                                .small_button(if zh { "导出 XVG CSV..." } else { "Export XVG CSV..." })
                                .clicked()
                            {
                                let mut csv = String::from("x");
                                for s in &ds.series {
                                    csv.push(',');
                                    csv.push_str(&s.legend.replace(',', "_"));
                                }
                                csv.push('\n');
                                for row in 0..ds.x_values.len() {
                                    csv.push_str(&format!("{:.6}", ds.x_values[row]));
                                    for s in &ds.series {
                                        csv.push_str(&format!(",{:.6}", s.values[row]));
                                    }
                                    csv.push('\n');
                                }
                                action.export_csv_content = Some(csv);
                            }
                        }
                    },
                );
            }

            AnalysisSubTab::Osc => {
                crate::theme::studio_card(
                    ui,
                    dark_mode,
                    Some(if zh {
                        "OSC 有机光电形态分析"
                    } else {
                        "OSC Scientific Analysis"
                    }),
                    |ui| {
                        osc_panel.ui_localized(ui, mol, zh);
                    },
                );
            }
        }

        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::ElementIndex;

    fn make_two_molecule_pbc_box() -> Molecule {
        let mut mol = Molecule::new();
        mol.cell = UnitCell::from_gro_box_nm(&[2.0, 2.0, 2.0]); // 20 x 20 x 20 Å box
        let chain = mol.chains.intern("A");
        let r0 = mol.residues.intern(chain, 1, ' ', "DON");
        let r1 = mol.residues.intern(chain, 2, ' ', "ACC");

        // Molecule 0 near x=1.0 Å; Molecule 1 near x=19.0 Å -> across PBC boundary distance is 2.0 Å!
        let pts: &[(&str, u8, i32, [f64; 3])] = &[
            ("C1", 6, r0, [1.0, 10.0, 10.0]),
            ("S1", 16, r0, [2.2, 10.0, 10.0]),
            ("C2", 6, r1, [19.0, 10.0, 10.0]),
            ("F1", 9, r1, [18.0, 10.0, 10.0]),
        ];
        for (name, z, r, pos) in pts {
            mol.atoms.positions.extend_from_slice(pos);
            mol.atoms.elements.push(ElementIndex(*z));
            let ni = mol.atom_names.intern(name);
            mol.atoms.name_indices.push(ni);
            mol.atoms.residue_indices.push(*r);
            mol.atoms.chain_indices.push(chain);
        }
        let words = pts.len().div_ceil(64);
        mol.atoms.selected = vec![0u64; words];
        mol.atoms.hidden = vec![0u64; words];
        mol
    }

    #[test]
    fn test_dimer_pbc_scan_and_gjf_export() {
        let mol = make_two_molecule_pbc_box();
        let dimers = scan_dimers(&mol, 0, 4.5, "ACC", true, true, 10).unwrap();
        assert_eq!(dimers.len(), 1);
        let d = &dimers[0];
        // C1 (1.0) <-> C2 (19.0 across 20 Å box = -1.0) => d_min = 2.0 Å
        assert!((d.min_distance_ang - 2.0).abs() < 1e-6);
        assert_eq!(d.total_atoms, 4);

        let gjf = format_dimer_export(
            &mol,
            d,
            DimerExportFormat::GaussianGjf,
            true,
            "#p wB97XD/6-31G(d,p)",
            0,
            1,
        );
        assert!(gjf.contains("#p wB97XD/6-31G(d,p)"));
        assert!(gjf.contains("0 1"));
        assert!(gjf.contains("S"));
        assert!(gjf.contains("F"));
    }

    #[test]
    fn test_rdf_compute_pbc() {
        let mol = make_two_molecule_pbc_box();
        let rep = compute_rdf(&mol, "element S", "element F", 10.0, 0.5, true).unwrap();
        assert_eq!(rep.group_a_count, 1);
        assert_eq!(rep.group_b_count, 1);
        // S (2.2) <-> F (18.0 -> -2.0 across 20 Å box) => distance 4.2 Å
        assert!((rep.peak_r - 4.25).abs() < 0.3);
        assert!(rep.peak_g > 0.0);
    }
}

