//! Quantum Chemistry & Volumetric Surface Studio (Phase 2 + Phase 3)
//!
//! 深度对标 VMD + Multiwfn 3.8 工作流：
//! - 支持直接加载单个 `.cub`（双瓣正负轨道 HOMO/LUMO/电子-空穴，对标 `showorb.vmd`）
//! - 支持加载双 `.cub` 标量映射表面（`density.cub` + `ESP.cub` 蓝白红双单位 ESP 表面，对标 `ESPiso.vmd`；
//!   以及 `RDG.cub` + `func1.cub` 蓝绿红弱相互作用表面）
//! - 支持自动探测或用户指定本机 `Multiwfn` 可执行程序（零硬编码路径），一键生成并自动回载渲染到 3D 视口
//! - 3D 视口出版级叠加层：双单位（kcal/mol & eV）ESP Colorbar + 动态世界尺度比例尺 Scale Bar (Å)

use egui::{Color32, RichText};
use molnova_compat::cube::{CubeData, parse_cube};
use molnova_core::atom::{AtomId, ElementIndex};
use molnova_core::bond::{BondOrder, BondOrigin};
use molnova_core::molecule::Molecule;
use molnova_core::volume::VolumeGrid;
use molnova_render::volume::{CpuVolumeMesh, GpuVolumeMesh, SurfaceColorMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

pub use crate::qc_multiwfn::*;

/// 等值面渲染模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QcSurfaceMode {
    /// 双瓣正负等值面（HOMO / LUMO / 电子-空穴 / 自旋密度，对标 `showorb.vmd`）
    #[default]
    DualLobeOrbital,
    /// 双 Cube 标量映射表面（ESP 静电势表面，对标 `ESPiso.vmd`）
    EspMappedSurface,
    /// 双 Cube 弱相互作用表面（RDG / NCI / IRI / IGMH）
    RdgWeakInteraction,
    /// 单等值面（电子密度 / ELF / LOL）
    SingleIsosurface,
}

impl QcSurfaceMode {
    pub const ALL: [Self; 4] = [
        Self::DualLobeOrbital,
        Self::EspMappedSurface,
        Self::RdgWeakInteraction,
        Self::SingleIsosurface,
    ];

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::DualLobeOrbital, true) => "双瓣轨道 (±iso)",
            (Self::DualLobeOrbital, false) => "Dual-Lobe Orbital",
            (Self::EspMappedSurface, true) => "ESP 静电势表面",
            (Self::EspMappedSurface, false) => "ESP Surface",
            (Self::RdgWeakInteraction, true) => "RDG / NCI 弱相互作用",
            (Self::RdgWeakInteraction, false) => "RDG / NCI",
            (Self::SingleIsosurface, true) => "单色等值面",
            (Self::SingleIsosurface, false) => "Single Isosurface",
        }
    }
}

/// 本机 Multiwfn 一键任务类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MultiwfnPresetTask {
    HomoOrbital,
    LumoOrbital,
    EspSurface,
    RdgNci,
}

/// 量子化学体数据工作台向外返回的动作
#[derive(Debug, Default)]
pub struct QcStudioAction {
    pub request_open_surface_cube: bool,
    pub request_open_color_cube: bool,
    pub request_locate_multiwfn: bool,
    pub request_open_wfn: bool,
    pub run_multiwfn_task: Option<MultiwfnPresetTask>,
    pub rebuild_volume_mesh: bool,
    pub clear_volume: bool,
    pub apply_vmd_white_paper: bool,
}

/// 单个可独立调节与开关的体数据等值面槽位（支持多轨道 HOMO+LUMO 或 ESP+RDG 叠加共绘）
#[derive(Debug, Clone)]
pub struct QcVolumeSlot {
    pub label: String,
    pub enabled: bool,
    pub mode: QcSurfaceMode,
    pub surface_cube_path: Option<PathBuf>,
    pub color_cube_path: Option<PathBuf>,
    pub surface_grid: Option<VolumeGrid>,
    pub color_grid: Option<VolumeGrid>,
    pub isovalue: f32,
    pub opacity: f32,
    pub pos_lobe_rgb: [u8; 3],
    pub neg_lobe_rgb: [u8; 3],
    pub solid_rgb: [u8; 3],
    pub colormap: SurfaceColorMap,
    pub color_min_au: f32,
    pub color_max_au: f32,
}

/// 量子化学 & 体数据等值面工作台状态（支持多槽位独立调控与合并 WBOIT 渲染）
#[derive(Debug)]
pub struct QcVolumeStudio {
    pub enabled: bool,
    pub slots: Vec<QcVolumeSlot>,
    pub active_slot_idx: usize,
    pub mode: QcSurfaceMode,
    pub surface_cube_path: Option<PathBuf>,
    pub color_cube_path: Option<PathBuf>,
    pub surface_grid: Option<VolumeGrid>,
    pub color_grid: Option<VolumeGrid>,
    pub import_cube_molecule: bool,

    pub isovalue: f32,
    pub opacity: f32,
    pub pos_lobe_rgb: [u8; 3],
    pub neg_lobe_rgb: [u8; 3],
    pub solid_rgb: [u8; 3],

    pub colormap: SurfaceColorMap,
    /// 标量映射下限（默认 a.u.，如 ESP = -0.03 a.u. ≈ -18.8 kcal/mol ≈ -0.82 eV）
    pub color_min_au: f32,
    /// 标量映射上限（默认 a.u.，如 ESP = +0.03 a.u.）
    pub color_max_au: f32,
    pub show_colorbar_hud: bool,
    pub show_scale_bar: bool,
    pub last_triangle_count: usize,

    // 本机 Multiwfn 联动状态（零硬编码，通过 PATH / MULTIWFN_BIN 或用户选择定位）
    pub multiwfn_bin: Option<PathBuf>,
    pub wfn_path: Option<PathBuf>,
    pub status_msg: Option<String>,
    pub active_job: Option<MultiwfnJobHandle>,
}

impl Default for QcVolumeStudio {
    fn default() -> Self {
        Self {
            enabled: true,
            slots: Vec::new(),
            active_slot_idx: 0,
            mode: QcSurfaceMode::EspMappedSurface,
            surface_cube_path: None,
            color_cube_path: None,
            surface_grid: None,
            color_grid: None,
            import_cube_molecule: true,
            isovalue: 0.001,
            opacity: 0.72,
            pos_lobe_rgb: [224, 62, 62],   // VMD / Multiwfn 经典珊瑚红 (+)
            neg_lobe_rgb: [42, 118, 232],  // VMD / Multiwfn 经典宝石蓝 (-)
            solid_rgb: [56, 189, 248],
            colormap: SurfaceColorMap::BwrEsp,
            color_min_au: -0.03,
            color_max_au: 0.03,
            show_colorbar_hud: true,
            show_scale_bar: false,
            last_triangle_count: 0,
            multiwfn_bin: detect_multiwfn_from_env(),
            wfn_path: None,
            status_msg: None,
            active_job: None,
        }
    }
}

/// 从环境变量 `MULTIWFN_BIN` 或系统 `PATH` 自动探测 Multiwfn（绝不硬编码个人盘符路径）
pub fn detect_multiwfn_from_env() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("MULTIWFN_BIN") {
        let pb = PathBuf::from(p.trim());
        if pb.is_file() {
            return Some(pb);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in ["Multiwfn_noGUI.exe", "Multiwfn.exe", "Multiwfn_noGUI", "Multiwfn"] {
                let cand = dir.join(name);
                if cand.is_file() {
                    return Some(cand);
                }
            }
        }
    }
    None
}

/// 从 Gaussian Cube 文件解析体数据与内置原子结构（自动将 Bohr 转为 Å 并几何推断共价键）
pub fn load_cube_from_file(path: &Path) -> Result<(CubeData, Option<Molecule>), String> {
    let text = molnova_io::guard::read_text_file_bounded(
        path,
        molnova_io::guard::DEFAULT_MAX_TEXT_READ_BYTES,
    )
    .map_err(|e| format!("读取 Cube 文件失败 {}: {e}", path.display()))?;
    let cube = parse_cube(&text).map_err(|e| format!("解析 Cube 失败: {e}"))?;

    let mol_opt = if !cube.atoms.is_empty() {
        let mut mol = Molecule::new();
        mol.name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Cube Molecule")
            .to_string();
        let chain_idx = mol.chains.intern("A");
        let res_idx = mol.residues.intern(chain_idx, 1, ' ', "MOL");
        for (i, a) in cube.atoms.iter().enumerate() {
            mol.atoms.positions.extend_from_slice(&a.position);
            mol.atoms.elements.push(ElementIndex(a.atomic_number));
            let sym = ElementIndex(a.atomic_number).element().symbol;
            let ni = mol.atom_names.intern(&format!("{sym}{}", i + 1));
            mol.atoms.name_indices.push(ni);
            mol.atoms.residue_indices.push(res_idx);
            mol.atoms.chain_indices.push(chain_idx);
        }
        let words = cube.atoms.len().div_ceil(64);
        mol.atoms.selected = vec![0u64; words];
        mol.atoms.hidden = vec![0u64; words];

        // 为 Cube 分子推断合理共价化学键
        let pairs = molnova_render::bonds::infer_bonds_geometric(&mol, 1.95);
        for (ia, ib) in pairs {
            mol.bonds.atom_a.push(AtomId(ia as u32));
            mol.bonds.atom_b.push(AtomId(ib as u32));
            mol.bonds.order.push(BondOrder::Single);
            mol.bonds.origin.push(BondOrigin::Inferred { method_id: 1 });
        }
        Some(mol)
    } else {
        None
    };

    Ok((cube, mol_opt))
}

impl QcVolumeStudio {
    fn current_fields_as_slot(&self, label: String, enabled: bool) -> QcVolumeSlot {
        QcVolumeSlot {
            label,
            enabled,
            mode: self.mode,
            surface_cube_path: self.surface_cube_path.clone(),
            color_cube_path: self.color_cube_path.clone(),
            surface_grid: self.surface_grid.clone(),
            color_grid: self.color_grid.clone(),
            isovalue: self.isovalue,
            opacity: self.opacity,
            pos_lobe_rgb: self.pos_lobe_rgb,
            neg_lobe_rgb: self.neg_lobe_rgb,
            solid_rgb: self.solid_rgb,
            colormap: self.colormap,
            color_min_au: self.color_min_au,
            color_max_au: self.color_max_au,
        }
    }

    /// 将当前面板实时编辑字段同步回 `slots[active_slot_idx]`（绝不覆盖其他槽位）
    pub fn sync_active_fields_to_slot(&mut self) {
        if self.slots.is_empty() {
            if self.surface_grid.is_some() || self.surface_cube_path.is_some() {
                let lbl = self
                    .surface_cube_path
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .and_then(|s| s.to_str())
                    .unwrap_or("Surface 1")
                    .to_string();
                self.slots.push(self.current_fields_as_slot(lbl, true));
                self.active_slot_idx = 0;
            }
            return;
        }
        if self.active_slot_idx >= self.slots.len() {
            self.active_slot_idx = self.slots.len() - 1;
        }
        let existing_lbl = self.slots[self.active_slot_idx].label.clone();
        let existing_en = self.slots[self.active_slot_idx].enabled;
        self.slots[self.active_slot_idx] = self.current_fields_as_slot(existing_lbl, existing_en);
    }

    fn apply_slot_to_active_fields(&mut self, idx: usize) {
        if let Some(s) = self.slots.get(idx).cloned() {
            self.active_slot_idx = idx;
            self.mode = s.mode;
            self.surface_cube_path = s.surface_cube_path;
            self.color_cube_path = s.color_cube_path;
            self.surface_grid = s.surface_grid;
            self.color_grid = s.color_grid;
            self.isovalue = s.isovalue;
            self.opacity = s.opacity;
            self.pos_lobe_rgb = s.pos_lobe_rgb;
            self.neg_lobe_rgb = s.neg_lobe_rgb;
            self.solid_rgb = s.solid_rgb;
            self.colormap = s.colormap;
            self.color_min_au = s.color_min_au;
            self.color_max_au = s.color_max_au;
        }
    }

    /// 切换当前活动体数据槽位（自动保存旧槽位参数并加载新槽位参数）
    pub fn select_slot(&mut self, idx: usize) {
        if idx < self.slots.len() {
            self.sync_active_fields_to_slot();
            self.apply_slot_to_active_fields(idx);
        }
    }

    /// 新增一个空白等值面槽位并切至该槽位（最多 4 个槽位，对齐 `MAX_VOLUMETRIC_SURFACES`）
    pub fn add_empty_slot(&mut self) {
        self.sync_active_fields_to_slot();
        if self.slots.len() >= crate::scene_contract::MAX_VOLUMETRIC_SURFACES {
            return;
        }
        let next_num = self.slots.len() + 1;
        let new_slot = QcVolumeSlot {
            label: format!("Surface {next_num}"),
            enabled: true,
            mode: QcSurfaceMode::DualLobeOrbital,
            surface_cube_path: None,
            color_cube_path: None,
            surface_grid: None,
            color_grid: None,
            isovalue: 0.03,
            opacity: 0.72,
            pos_lobe_rgb: [224, 62, 62],
            neg_lobe_rgb: [42, 118, 232],
            solid_rgb: [56, 189, 248],
            colormap: SurfaceColorMap::BwrEsp,
            color_min_au: -0.03,
            color_max_au: 0.03,
        };
        self.slots.push(new_slot);
        let new_idx = self.slots.len() - 1;
        self.apply_slot_to_active_fields(new_idx);
    }

    /// 删除当前活动槽位（若仅剩 1 个槽位则清空体数据）
    pub fn remove_active_slot(&mut self) {
        if self.slots.len() <= 1 {
            self.slots.clear();
            self.active_slot_idx = 0;
            self.surface_cube_path = None;
            self.color_cube_path = None;
            self.surface_grid = None;
            self.color_grid = None;
            self.last_triangle_count = 0;
            return;
        }
        let idx = self.active_slot_idx.min(self.slots.len() - 1);
        self.slots.remove(idx);
        let next_idx = idx.min(self.slots.len() - 1);
        self.apply_slot_to_active_fields(next_idx);
    }

    /// 从 `molnova.scene.v1` 已解析的多表面数组完整导入全部槽位（不再丢失第 2+ 表面）
    pub fn load_slots_from_entries(&mut self, entries: &[crate::scene_contract::LoadedVolumeEntry]) {
        self.slots.clear();
        self.active_slot_idx = 0;
        if entries.is_empty() {
            return;
        }
        self.enabled = true;
        for (idx, e) in entries.iter().enumerate() {
            let lbl = e
                .spec
                .label
                .clone()
                .or_else(|| {
                    e.resolved_surface_path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| format!("Surface {}", idx + 1));
            self.slots.push(QcVolumeSlot {
                label: lbl,
                enabled: true,
                mode: e.qc_mode,
                surface_cube_path: Some(e.resolved_surface_path.clone()),
                color_cube_path: e.resolved_color_path.clone(),
                surface_grid: Some(e.surface_grid.clone()),
                color_grid: e.color_grid.clone(),
                isovalue: e.spec.isovalue,
                opacity: e.opacity,
                pos_lobe_rgb: e.pos_lobe_rgb,
                neg_lobe_rgb: e.neg_lobe_rgb,
                solid_rgb: e.solid_rgb,
                colormap: e.colormap,
                color_min_au: e.range_au[0],
                color_max_au: e.range_au[1],
            });
        }
        self.apply_slot_to_active_fields(0);
    }

    /// 返回叠加了最新活动面板参数的所有非空槽位快照
    pub fn snapshot_slots(&self) -> Vec<QcVolumeSlot> {
        if self.slots.is_empty() {
            if self.surface_grid.is_some() || self.surface_cube_path.is_some() {
                return vec![self.current_fields_as_slot("QC Studio Surface".to_string(), true)];
            }
            return Vec::new();
        }
        let mut out = self.slots.clone();
        let idx = self.active_slot_idx.min(out.len() - 1);
        let lbl = out[idx].label.clone();
        let en = out[idx].enabled;
        out[idx] = self.current_fields_as_slot(lbl, en);
        out
    }

    /// 提取当前应当绘制在离屏导出图上的出版级色标棒配置（若开启了 `show_colorbar_hud`）
    pub fn active_publication_colorbar_spec(
        &self,
    ) -> Option<crate::publication_overlay::PublicationColorbarSpec> {
        if !self.enabled || !self.show_colorbar_hud {
            return None;
        }
        let snap = self.snapshot_slots();
        let chosen = snap
            .get(self.active_slot_idx)
            .filter(|s| {
                s.enabled
                    && s.color_grid.is_some()
                    && matches!(
                        s.mode,
                        QcSurfaceMode::EspMappedSurface | QcSurfaceMode::RdgWeakInteraction
                    )
            })
            .or_else(|| {
                snap.iter().find(|s| {
                    s.enabled
                        && s.color_grid.is_some()
                        && matches!(
                            s.mode,
                            QcSurfaceMode::EspMappedSurface | QcSurfaceMode::RdgWeakInteraction
                        )
                })
            })?;
        Some(crate::publication_overlay::PublicationColorbarSpec {
            is_esp_dual_unit: chosen.mode == QcSurfaceMode::EspMappedSurface,
            colormap: chosen.colormap,
            min_au: chosen.color_min_au,
            max_au: chosen.color_max_au,
            unit_override: None,
        })
    }

    /// 提取所有启用槽位的合并 CPU 等值面网格（支持无 GPU 设备下的单元测试与多表面合并上传）
    pub fn build_merged_cpu_mesh(&mut self) -> Option<CpuVolumeMesh> {
        if !self.enabled {
            self.last_triangle_count = 0;
            return None;
        }
        self.sync_active_fields_to_slot();
        let mut cpu_meshes = Vec::new();
        for slot in &self.slots {
            if !slot.enabled {
                continue;
            }
            let Some(ref surf) = slot.surface_grid else {
                continue;
            };
            let m_opt = match slot.mode {
                QcSurfaceMode::DualLobeOrbital => CpuVolumeMesh::from_dual_lobe_orbitals(
                    surf,
                    slot.isovalue,
                    slot.pos_lobe_rgb,
                    slot.neg_lobe_rgb,
                    slot.opacity,
                ),
                QcSurfaceMode::EspMappedSurface | QcSurfaceMode::RdgWeakInteraction => {
                    CpuVolumeMesh::from_mapped_surface(
                        surf,
                        slot.color_grid.as_ref(),
                        slot.isovalue,
                        slot.color_min_au,
                        slot.color_max_au,
                        slot.colormap,
                        slot.solid_rgb,
                        slot.opacity,
                    )
                }
                QcSurfaceMode::SingleIsosurface => CpuVolumeMesh::from_mapped_surface(
                    surf,
                    None,
                    slot.isovalue,
                    slot.color_min_au,
                    slot.color_max_au,
                    slot.colormap,
                    slot.solid_rgb,
                    slot.opacity,
                ),
            };
            if let Some(cm) = m_opt {
                cpu_meshes.push(cm);
            }
        }
        let merged = CpuVolumeMesh::merge(&cpu_meshes);
        self.last_triangle_count = merged.as_ref().map(|m| m.indices.len() / 3).unwrap_or(0);
        merged
    }

    /// 根据当前所有启用槽位实时合并重建 GPU 等值面网格（配合 WBOIT 无序透明管线同屏渲染）
    pub fn build_gpu_mesh(&mut self, device: &wgpu::Device) -> Option<GpuVolumeMesh> {
        let merged = self.build_merged_cpu_mesh()?;
        let mesh = GpuVolumeMesh::from_cpu_mesh(device, &merged);
        self.last_triangle_count = mesh.as_ref().map(|m| m.triangle_count).unwrap_or(0);
        mesh
    }

    /// 切换模式并自动匹配 VMD / Multiwfn 权威默认阈值与色标范围
    pub fn switch_mode(&mut self, new_mode: QcSurfaceMode) {
        self.mode = new_mode;
        match new_mode {
            QcSurfaceMode::DualLobeOrbital => {
                self.isovalue = 0.03;
                self.opacity = 0.78;
            }
            QcSurfaceMode::EspMappedSurface => {
                self.isovalue = 0.001;
                self.opacity = 0.72;
                self.colormap = SurfaceColorMap::BwrEsp;
                self.color_min_au = -0.03;
                self.color_max_au = 0.03;
                self.show_colorbar_hud = true;
            }
            QcSurfaceMode::RdgWeakInteraction => {
                self.isovalue = 0.5;
                self.opacity = 0.85;
                self.colormap = SurfaceColorMap::BgrRdg;
                self.color_min_au = -0.035;
                self.color_max_au = 0.02;
                self.show_colorbar_hud = true;
            }
            QcSurfaceMode::SingleIsosurface => {
                self.isovalue = 0.002;
                self.opacity = 0.70;
            }
        }
    }

    /// Reset per-molecule volumetric grids while preserving user Multiwfn binary config.
    pub fn reset_per_molecule_grids(&mut self) {
        self.slots.clear();
        self.active_slot_idx = 0;
        self.surface_cube_path = None;
        self.color_cube_path = None;
        self.surface_grid = None;
        self.color_grid = None;
        self.last_triangle_count = 0;
        self.cancel_multiwfn_job();
    }

    pub fn cancel_multiwfn_job(&mut self) {
        if let Some(job) = self.active_job.take() {
            job.cancel();
            self.status_msg = Some("已取消 Multiwfn 后台任务并清理临时目录".to_string());
        }
    }

    pub fn is_multiwfn_running(&self) -> bool {
        self.active_job.is_some()
    }

    /// Start an isolated, non-blocking background Multiwfn job with RAII cleanup.
    pub fn start_multiwfn_job(&mut self, task: MultiwfnPresetTask) -> Result<(), String> {
        if self.active_job.is_some() {
            return Err("已有 Multiwfn 任务正在运行，请等待完成或先点击取消".to_string());
        }
        let exe = self
            .multiwfn_bin
            .clone()
            .ok_or_else(|| "请先指定本机 Multiwfn 可执行文件（Multiwfn_noGUI.exe 或 Multiwfn.exe）".to_string())?;
        let wfn = self
            .wfn_path
            .clone()
            .ok_or_else(|| "请先选择波函数文件（.fch / .fchk / .wfn / .molden）".to_string())?;
        validate_multiwfn_executable(&exe)?;
        if !wfn.is_file() {
            return Err(format!("找不到波函数文件: {}", wfn.display()));
        }

        let cancel_flag = Arc::new(AtomicBool::new(false));
        let stage = Arc::new(std::sync::Mutex::new("初始化隔离沙箱...".to_string()));
        let (tx, rx) = std::sync::mpsc::channel();

        let cancel_bg = Arc::clone(&cancel_flag);
        let stage_bg = Arc::clone(&stage);
        std::thread::Builder::new()
            .name("molnova-multiwfn".to_string())
            .spawn(move || {
                let res = run_multiwfn_sandboxed(&exe, &wfn, task, &cancel_bg, &stage_bg);
                let _ = tx.send(res);
            })
            .map_err(|e| format!("无法启动 Multiwfn 工作线程: {e}"))?;

        self.active_job = Some(MultiwfnJobHandle {
            task,
            started_at: Instant::now(),
            cancel_flag,
            stage,
            rx,
        });
        self.status_msg = Some("正在后台运行 Multiwfn...".to_string());
        Ok(())
    }

    /// Non-blocking poll for active Multiwfn background job.
    pub fn poll_multiwfn_job(&mut self) -> Option<Result<MultiwfnJobOutput, String>> {
        let poll = self.active_job.as_ref()?.poll();
        match poll {
            MultiwfnJobPoll::Running {
                stage,
                elapsed_secs,
            } => {
                self.status_msg = Some(format!("{stage} ({elapsed_secs:.1}s)"));
                None
            }
            MultiwfnJobPoll::Cancelled => {
                self.active_job = None;
                self.status_msg = Some("Multiwfn 任务已取消，临时目录已清理".to_string());
                None
            }
            MultiwfnJobPoll::Done(res) => {
                self.active_job = None;
                Some(*res)
            }
        }
    }

    /// Synchronous wrapper (kept for compatibility/tests); uses the isolated RAII sandbox.
    pub fn execute_multiwfn_task(
        &self,
        task: MultiwfnPresetTask,
    ) -> Result<MultiwfnJobOutput, String> {
        let exe = self
            .multiwfn_bin
            .as_ref()
            .ok_or_else(|| "请先指定本机 Multiwfn 可执行文件（Multiwfn_noGUI.exe 或 Multiwfn.exe）".to_string())?;
        let wfn = self
            .wfn_path
            .as_ref()
            .ok_or_else(|| "请先选择波函数文件（.fch / .fchk / .wfn / .molden）".to_string())?;
        validate_multiwfn_executable(exe)?;
        if !wfn.is_file() {
            return Err(format!("找不到波函数文件: {}", wfn.display()));
        }
        let cancel = AtomicBool::new(false);
        let stage = std::sync::Mutex::new(String::new());
        run_multiwfn_sandboxed(exe, wfn, task, &cancel, &stage)
    }

    /// 渲染左侧「分析 → 量子/等值面」完整控制界面
    pub fn ui(&mut self, ui: &mut egui::Ui, dark_mode: bool, zh: bool) -> QcStudioAction {
        let mut act = QcStudioAction::default();
        let muted = if dark_mode {
            Color32::from_rgb(148, 158, 176)
        } else {
            Color32::from_rgb(94, 102, 114)
        };

        // 1. 体数据等值面加载与模式切换
        crate::theme::studio_card(
            ui,
            dark_mode,
            Some(if zh {
                "GPU 等值面 (轨道 / ESP / RDG · 对标 VMD)"
            } else {
                "GPU Isosurfaces (Orbitals / ESP / RDG)"
            }),
            |ui| {
                self.sync_active_fields_to_slot();
                if !self.slots.is_empty() {
                    let mut clicked_idx = None;
                    let mut toggled_rebuild = false;
                    let mut add_clicked = false;
                    let mut remove_clicked = false;
                    let slot_len = self.slots.len();
                    let cur_idx = self.active_slot_idx;
                    ui.horizontal_wrapped(|ui| {
                        for (idx, slot) in self.slots.iter_mut().enumerate().take(slot_len) {
                            let is_cur = idx == cur_idx;
                            if ui.checkbox(&mut slot.enabled, "").changed() {
                                toggled_rebuild = true;
                            }
                            let tab_lbl = format!("#{} {}", idx + 1, slot.label);
                            if ui.selectable_label(is_cur, tab_lbl).clicked() && !is_cur {
                                clicked_idx = Some(idx);
                            }
                        }
                        if slot_len < crate::scene_contract::MAX_VOLUMETRIC_SURFACES
                            && ui
                                .small_button(if zh { "+ 叠加层" } else { "+ Slot" })
                                .clicked()
                        {
                            add_clicked = true;
                        }
                        if slot_len > 1
                            && ui
                                .small_button(if zh { "移除当前" } else { "Remove" })
                                .clicked()
                        {
                            remove_clicked = true;
                        }
                    });
                    if let Some(idx) = clicked_idx {
                        self.select_slot(idx);
                    }
                    if add_clicked {
                        self.add_empty_slot();
                    }
                    if remove_clicked {
                        self.remove_active_slot();
                        act.rebuild_volume_mesh = true;
                    }
                    if toggled_rebuild {
                        act.rebuild_volume_mesh = true;
                    }
                    ui.add_space(4.0);
                }
                ui.horizontal_wrapped(|ui| {
                    for m in QcSurfaceMode::ALL {
                        if ui
                            .selectable_label(self.mode == m, m.label(zh))
                            .clicked()
                        {
                            self.switch_mode(m);
                            act.rebuild_volume_mesh = true;
                        }
                    }
                });
                ui.add_space(4.0);
                ui.checkbox(
                    &mut self.import_cube_molecule,
                    if zh { "载入 Cube 时同步导入其分子结构" } else { "Import molecule from Cube" },
                );

                ui.horizontal_wrapped(|ui| {
                    let surf_btn_lbl = match self.mode {
                        QcSurfaceMode::DualLobeOrbital => if zh { "加载轨道 .cub..." } else { "Load Orbital .cub..." },
                        QcSurfaceMode::EspMappedSurface => if zh { "1. 加载密度 density.cub..." } else { "1. Load density.cub..." },
                        QcSurfaceMode::RdgWeakInteraction => if zh { "1. 加载 RDG.cub..." } else { "1. Load RDG.cub..." },
                        QcSurfaceMode::SingleIsosurface => if zh { "加载体数据 .cub..." } else { "Load .cub..." },
                    };
                    if ui
                        .add(
                            egui::Button::new(RichText::new(surf_btn_lbl).strong().color(Color32::WHITE))
                                .fill(ui.visuals().selection.bg_fill),
                        )
                        .clicked()
                    {
                        act.request_open_surface_cube = true;
                    }

                    if matches!(
                        self.mode,
                        QcSurfaceMode::EspMappedSurface | QcSurfaceMode::RdgWeakInteraction
                    ) {
                        let map_lbl = if self.mode == QcSurfaceMode::EspMappedSurface {
                            if zh { "2. 加载映射 ESP.cub..." } else { "2. Load ESP.cub..." }
                        } else if zh {
                            "2. 加载映射 func1.cub..."
                        } else {
                            "2. Load func1.cub..."
                        };
                        if ui.button(map_lbl).clicked() {
                            act.request_open_color_cube = true;
                        }
                    }
                });

                if let Some(ref sp) = self.surface_cube_path {
                    let sname = sp.file_name().and_then(|n| n.to_str()).unwrap_or("surface.cub");
                    let cname = self
                        .color_cube_path
                        .as_ref()
                        .and_then(|p| p.file_name())
                        .and_then(|n| n.to_str())
                        .unwrap_or("无");
                    ui.label(
                        RichText::new(format!(
                            "表面: {sname} | 映射: {cname} | {} 三角面",
                            self.last_triangle_count
                        ))
                        .small()
                        .color(muted),
                    );
                }

                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(&mut self.enabled, if zh { "显示等值面" } else { "Show Surface" })
                        .changed()
                    {
                        act.rebuild_volume_mesh = true;
                    }
                    if ui
                        .small_button(if zh { "VMD 白底出图风" } else { "VMD White Style" })
                        .clicked()
                    {
                        act.apply_vmd_white_paper = true;
                    }
                    if self.surface_grid.is_some()
                        && ui.small_button(if zh { "清除体数据" } else { "Clear" }).clicked()
                    {
                        act.clear_volume = true;
                    }
                });

                // 实时等值面参数调控
                if self.surface_grid.is_some() {
                    ui.separator();
                    let iso_range = match self.mode {
                        QcSurfaceMode::DualLobeOrbital => 0.002..=0.15,
                        QcSurfaceMode::EspMappedSurface => 0.0002..=0.02,
                        QcSurfaceMode::RdgWeakInteraction => 0.1..=1.2,
                        QcSurfaceMode::SingleIsosurface => 0.0002..=0.2,
                    };
                    if ui
                        .add(
                            egui::Slider::new(&mut self.isovalue, iso_range)
                                .logarithmic(true)
                                .text(if zh { "等值面阈值" } else { "Isovalue" }),
                        )
                        .changed()
                    {
                        act.rebuild_volume_mesh = true;
                    }
                    if ui
                        .add(
                            egui::Slider::new(&mut self.opacity, 0.15..=1.0)
                                .text(if zh { "玻璃不透明度" } else { "Opacity" }),
                        )
                        .changed()
                    {
                        act.rebuild_volume_mesh = true;
                    }

                    match self.mode {
                        QcSurfaceMode::DualLobeOrbital => {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("正相 (+):").small());
                                if ui.color_edit_button_srgb(&mut self.pos_lobe_rgb).changed() {
                                    act.rebuild_volume_mesh = true;
                                }
                                ui.label(RichText::new("负相 (-):").small());
                                if ui.color_edit_button_srgb(&mut self.neg_lobe_rgb).changed() {
                                    act.rebuild_volume_mesh = true;
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                for (lbl, p, n) in [
                                    ("红/蓝", [224, 62, 62], [42, 118, 232]),
                                    ("橙/青", [245, 118, 48], [24, 188, 212]),
                                    ("紫/绿", [158, 86, 232], [38, 198, 128]),
                                ] {
                                    if ui.small_button(lbl).clicked() {
                                        self.pos_lobe_rgb = p;
                                        self.neg_lobe_rgb = n;
                                        act.rebuild_volume_mesh = true;
                                    }
                                }
                            });
                        }
                        QcSurfaceMode::EspMappedSurface | QcSurfaceMode::RdgWeakInteraction => {
                            ui.horizontal_wrapped(|ui| {
                                for cm in SurfaceColorMap::ALL {
                                    if ui
                                        .selectable_label(self.colormap == cm, cm.label(zh))
                                        .clicked()
                                    {
                                        self.colormap = cm;
                                        act.rebuild_volume_mesh = true;
                                    }
                                }
                            });
                            let mut range_changed = false;
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("色标 min (a.u.):").small());
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut self.color_min_au)
                                            .speed(0.002)
                                            .range(-0.5..=0.0),
                                    )
                                    .changed()
                                {
                                    range_changed = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("色标 max (a.u.):").small());
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut self.color_max_au)
                                            .speed(0.002)
                                            .range(0.0..=0.5),
                                    )
                                    .changed()
                                {
                                    range_changed = true;
                                }
                            });
                            if self.mode == QcSurfaceMode::EspMappedSurface {
                                let kcal_hi = self.color_max_au * 627.509;
                                let ev_hi = self.color_max_au * 27.2114;
                                ui.label(
                                    RichText::new(format!(
                                        "≈ ±{kcal_hi:.1} kcal/mol  |  ±{ev_hi:.2} eV"
                                    ))
                                    .small()
                                    .color(muted),
                                );
                            }
                            if range_changed {
                                act.rebuild_volume_mesh = true;
                            }
                            ui.checkbox(
                                &mut self.show_colorbar_hud,
                                if zh { "3D 视口显示双单位色标棒" } else { "Show Colorbar HUD" },
                            );
                        }
                        QcSurfaceMode::SingleIsosurface => {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(if zh { "等值面颜色:" } else { "Color:" }).small());
                                if ui.color_edit_button_srgb(&mut self.solid_rgb).changed() {
                                    act.rebuild_volume_mesh = true;
                                }
                            });
                        }
                    }
                }
            },
        );

        ui.add_space(8.0);

        // 2. 本机 Multiwfn 一键联动面板（零硬编码）
        crate::theme::studio_card(
            ui,
            dark_mode,
            Some(if zh {
                "本机 Multiwfn 一键计算 & 自动回载渲染"
            } else {
                "Local Multiwfn One-Click Pipeline"
            }),
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button(if zh { "指定 Multiwfn.exe..." } else { "Locate Multiwfn..." })
                        .clicked()
                    {
                        act.request_locate_multiwfn = true;
                    }
                    if ui
                        .small_button(if zh { "选择波函数 (.fch/.wfn)..." } else { "Select .fch/.wfn..." })
                        .clicked()
                    {
                        act.request_open_wfn = true;
                    }
                });
                let bin_str = self
                    .multiwfn_bin
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("未配置（点击上方指定）");
                let wfn_str = self
                    .wfn_path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("未选择");
                ui.label(
                    RichText::new(format!("程序: {bin_str}\n波函数: {wfn_str}"))
                        .small()
                        .color(muted),
                );
                let running = self.active_job.is_some();
                let ready = self.multiwfn_bin.is_some() && self.wfn_path.is_some() && !running;
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(ready, egui::Button::new("一键 HOMO"))
                        .clicked()
                    {
                        act.run_multiwfn_task = Some(MultiwfnPresetTask::HomoOrbital);
                    }
                    if ui
                        .add_enabled(ready, egui::Button::new("一键 LUMO"))
                        .clicked()
                    {
                        act.run_multiwfn_task = Some(MultiwfnPresetTask::LumoOrbital);
                    }
                    if ui
                        .add_enabled(ready, egui::Button::new("一键 ESP 表面"))
                        .clicked()
                    {
                        act.run_multiwfn_task = Some(MultiwfnPresetTask::EspSurface);
                    }
                    if ui
                        .add_enabled(ready, egui::Button::new("一键 RDG 弱作用"))
                        .clicked()
                    {
                        act.run_multiwfn_task = Some(MultiwfnPresetTask::RdgNci);
                    }
                    if running && ui.small_button(if zh { "取消任务" } else { "Cancel" }).clicked() {
                        self.cancel_multiwfn_job();
                    }
                });
                if let Some(ref st) = self.status_msg {
                    ui.add_space(3.0);
                    ui.label(RichText::new(st).small().color(ui.visuals().selection.bg_fill));
                }
            },
        );

        act
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiwfn_executable_validator_blocks_wrong_name_and_temp_dir() {
        let tmp = std::env::temp_dir().join(format!("molnova_test_mwfn_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let fake_bad = tmp.join("evil.exe");
        let fake_mwfn_in_tmp = tmp.join("Multiwfn.exe");
        std::fs::write(&fake_bad, b"x").expect("write");
        std::fs::write(&fake_mwfn_in_tmp, b"x").expect("write");
        assert!(validate_multiwfn_executable(&fake_bad).is_err());
        assert!(validate_multiwfn_executable(&fake_mwfn_in_tmp).is_err());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn multiwfn_version_warning_detects_2026_banner_only() {
        let v38 = "Multiwfn -- A Multifunctional Wavefunction Analyzer\nVersion 3.8(dev)\n";
        assert!(detect_multiwfn_version_warning(v38).is_none());
        let v26 = "Multiwfn 2026.12.11 release banner\n";
        assert!(detect_multiwfn_version_warning(v26).is_some());
    }

    #[test]
    fn multi_slot_volume_studio_retains_and_merges_multiple_surfaces() {
        let make_sphere_grid = |cx: f64, sign: f32| -> VolumeGrid {
            let n = 12usize;
            let step = 0.6f64;
            let origin = [-3.3 + cx, -3.3, -3.3];
            let mut data = Vec::with_capacity(n * n * n);
            for ix in 0..n {
                let x = -3.3 + ix as f64 * step;
                for iy in 0..n {
                    let y = -3.3 + iy as f64 * step;
                    for iz in 0..n {
                        let z = -3.3 + iz as f64 * step;
                        let r2 = x * x + y * y + z * z;
                        data.push(sign * ((-r2 / 2.2).exp() as f32));
                    }
                }
            }
            VolumeGrid::new(
                [n, n, n],
                origin,
                [[step, 0.0, 0.0], [0.0, step, 0.0], [0.0, 0.0, step]],
                data,
                "SlotGrid",
            )
            .expect("grid")
        };

        let mut qc = QcVolumeStudio::default();
        qc.switch_mode(QcSurfaceMode::SingleIsosurface);
        qc.surface_cube_path = Some(PathBuf::from("slot1.cub"));
        qc.surface_grid = Some(make_sphere_grid(-3.0, 1.0));
        qc.isovalue = 0.25;
        qc.sync_active_fields_to_slot();
        let tri_slot1 = qc.build_merged_cpu_mesh().expect("slot 1 mesh").indices.len() / 3;
        assert!(tri_slot1 > 20);

        qc.add_empty_slot();
        qc.switch_mode(QcSurfaceMode::SingleIsosurface);
        qc.surface_cube_path = Some(PathBuf::from("slot2.cub"));
        qc.surface_grid = Some(make_sphere_grid(3.0, 1.0));
        qc.isovalue = 0.25;
        let tri_both = qc.build_merged_cpu_mesh().expect("merged 2-slot mesh").indices.len() / 3;
        assert_eq!(qc.slots.len(), 2);
        assert_eq!(tri_both, tri_slot1 * 2, "both volume slots must merge without overwriting Slot 1");

        qc.select_slot(0);
        qc.isovalue = 0.35;
        let merged_after = qc.build_merged_cpu_mesh().expect("merged after edit");
        assert!(merged_after.indices.len() / 3 > tri_slot1);
        assert!((qc.slots[1].isovalue - 0.25).abs() < 1e-6);
    }
}
