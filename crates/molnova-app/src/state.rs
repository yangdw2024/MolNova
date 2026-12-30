//! AppState — 核心应用状态机与加载状态管理
//!
//! 满足 F2-06 规范契约：
//! - `AppState::open_file`
//! - `AppState::on_load_result`
//! - `AppState::cancel_load`

use crate::commands::{
    ActivityLogEntry, AppStateKind, Command, CommandDispatcher, CommandOutcome, UndoableAction,
};
use crate::i18n::{I18n, Locale};
use crate::load_job::{LoadJob, LoadJobPoll};
use crate::panels::inspector::InspectorPanel;
use crate::panels::measurement::MeasurementPanel;
use crate::panels::rendering::RenderPanel;
use crate::panels::selection::SelectionPanel;
use crate::panels::structure::StructureTree;
use crate::panels::timeline::{TimelineAction, TimelinePanel};
use molnova_core::atom::AtomId;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use molnova_render::camera::Camera;
use molnova_science::trajectory::TrajectoryCache;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MAX_RECENT_FILES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadStatus {
    Empty,
    Loading { loaded_atoms: u64, path: PathBuf },
    Ready,
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayMode {
    #[default]
    BallAndStick,
    Vdw,
    Wireframe,
    Cartoon,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct SelectedAtomInfo {
    pub atom_id: usize,
    pub raw_serial: String,
    pub element: String,
    pub residue_name: String,
    pub res_seq: i32,
    pub atom_name: String,
    pub position: [f64; 3],
}

/// MolNova 主应用状态机（唯一权威 Scene 所有权）
pub struct AppState {
    pub camera: Camera,
    pub active_scene: Option<Arc<Molecule>>,
    pub active_job: Option<LoadJob>,
    pub load_status: LoadStatus,
    pub window_size: (u32, u32),
    pub display_mode: DisplayMode,
    pub recent_files: VecDeque<PathBuf>,
    pub error_dialog: Option<String>,
    pub open_dialog_open: bool,
    pub open_path_input: String,
    pub pending_upload: bool,
    pub selected_atom: Option<SelectedAtomInfo>,
    pub selection: SelectionSet,
    pub measurement_panel: MeasurementPanel,
    pub structure_tree: StructureTree,
    pub inspector_panel: InspectorPanel,
    pub render_panel: RenderPanel,
    pub selection_panel: SelectionPanel,
    pub trajectory: Option<TrajectoryCache>,
    pub timeline_panel: TimelinePanel,
    pub secondary_structure: Option<molnova_science::SecondaryStructureReport>,
    pub ssao_enabled: bool,
    pub osc_panel: crate::panels::OscPanel,
    pub commands: CommandDispatcher,
    pub load_generation: u64,
    pub i18n: I18n,
    pub recent_store: crate::recent::RecentFilesStore,
    pub last_attempted_path: Option<PathBuf>,
    pub pending_large_file_prompt: Option<crate::recent::LargeFileCachePrompt>,
    pub pending_overwrite_path: Option<PathBuf>,
    /// 工程级非破坏性软删除原子集合（导出时应用，不修改源文件或重排 AtomId）
    pub soft_deleted_atoms: std::collections::BTreeSet<AtomId>,
    /// 待用户二次确认的软删除原子列表（默认必须经过一次确认）
    pub pending_delete_confirmation: Option<Vec<AtomId>>,
    /// 桌面交互界面开关与原生对话框请求标志
    pub dark_mode: bool,
    pub sidebar_tab: crate::theme::SidebarTab,
    pub backdrop: crate::theme::BackdropPreset,
    pub show_left_panel: bool,
    pub show_right_inspector: bool,
    pub show_timeline_dock: bool,
    pub show_about_dialog: bool,
    pub show_diagnostics_window: bool,
    pub show_console_window: bool,
    pub show_view_window: bool,
    pub show_volume_window: bool,
    pub pending_native_open: bool,
    pub pending_native_save_project: bool,
    pub pending_native_export_png: bool,
    pub about_info: Option<crate::about::AboutInfo>,
    pub diagnostics_panel: crate::panels::DeviceDiagnosticsPanel,
    pub diagnostics: crate::diagnostics::Diagnostics,
    pub console_panel: crate::panels::MacroConsolePanel,
    pub view_panel: crate::panels::ViewPanel,
    pub volume_panel: crate::panels::VolumePanel,
    pub status_toast: Option<String>,
    /// 高级出版级可视化渲染状态（10 种配色 / 5 种材质 / 甘草棒 / 描边 / 深度雾 / 晶胞框）
    pub color_palette: molnova_render::colors::ColorPalette,
    pub shading_style: molnova_render::renderer::ShadingStyle,
    pub licorice_mode: bool,
    pub bond_radius: f32,
    pub outline_strength: f32,
    pub specular_strength: f32,
    pub ambient_ao: f32,
    pub fog_density: f32,
    pub show_unit_cell: bool,
    pub export_png_scale: u32,
    /// 用户深度自定义系统（逐元素 RGB 覆盖 / 自定义背景与晶胞色 / 主光源角度 / FOV / 隐藏氢 / VMD 多图层 / 可保存预设）
    pub hide_hydrogens: bool,
    pub use_custom_bg: bool,
    pub custom_bg_rgb: [u8; 3],
    pub unit_cell_rgb: [u8; 3],
    pub key_light_azimuth_deg: f32,
    pub key_light_elevation_deg: f32,
    pub fov_deg: f32,
    pub custom_colors: molnova_render::colors::CustomColorOverrides,
    pub multi_layer_enabled: bool,
    pub layers: Vec<crate::layers::VisualLayer>,
    pub user_presets: Vec<crate::layers::UserStylePreset>,
    pub new_preset_name: String,
    /// 实际可见 3D 视口逻辑矩形 `[x, y, w, h]`（消除侧栏遮挡导致的偏心与裁切）
    pub last_central_rect: Option<[f32; 4]>,
    /// 全 118 号元素周期表 & 专业 2D 调色器窗口状态
    pub show_periodic_table: bool,
    pub pro_color_picker: crate::periodic_table::ProColorPickerState,
    /// 全局主题与专业字体自定义（8 套设计师主题 + 7 种强调色 + 6 套静态字体 + 任意本机字体导入）
    pub show_appearance_window: bool,
    pub ui_theme: crate::theme::UiThemePreset,
    pub ui_accent: crate::theme::UiAccentChoice,
    pub ui_font_preset: crate::i18n::UiFontPreset,
    pub custom_font_path: Option<PathBuf>,
    pub pending_native_open_font: bool,
    pub ui_font_scale: f32,
    pub ui_corner_radius: u8,
    /// 3D 视口原子/几何测量浮动标签叠加
    pub show_3d_labels: bool,
    /// VMD 级科学分析工作台（Dimer 提取 / MD 轨迹 RMSD-RMSF / RDF / XVG）
    pub analysis: crate::analysis::AnalysisWorkbench,
    pub pending_native_open_trajectory: bool,
    pub pending_native_open_xvg: bool,
    pub pending_export_dimer: Option<(usize, crate::analysis::DimerExportFormat)>,
    pub pending_export_csv: Option<String>,
    /// VESTA 超胞扩展倍率 (`a × b × c`)、实时 PBC 整分子去跨盒拉丝与透明底出版导出开关
    pub supercell: [u8; 3],
    pub pbc_unwrap_playback: bool,
    pub export_transparent_bg: bool,
    /// Multi-model scene container & Kabsch superimposition registry (`v4.3.7`).
    pub models: crate::models::ModelManager,
    pub pending_native_open_additional_model: bool,
    pub pending_export_gif: bool,
    pub pending_export_mp4: bool,
    pub dragging_layer_idx: Option<usize>,
    /// Crystallographic overlay toggles (`v4.3.8`: coordination polyhedra & Miller `(hkl)` planes).
    pub show_crystal_polyhedra: bool,
    pub show_miller_plane: bool,
    pub miller_hkl: [i32; 3],
    pub miller_offset: f32,
    pub last_dssp_summary: Option<String>,
    pub last_sasa_summary: Option<String>,
    /// VMD + VESTA 分子类别分组显隐管理器与片段扩选器
    pub components: crate::components::ComponentManager,
    /// Multiwfn + VMD GPU 体数据等值面（轨道 / ESP / RDG）与量子化学联动工作台
    pub qc_studio: crate::qc_studio::QcVolumeStudio,
    pub pending_volume_rebuild: bool,
    pub pending_open_surface_cube: bool,
    pub pending_open_color_cube: bool,
    pub pending_locate_multiwfn: bool,
    pub pending_open_wfn: bool,
    pub pending_run_multiwfn: Option<crate::qc_studio::MultiwfnPresetTask>,
    /// 3D 视口精确旋转轴与角度步长（X=0, Y=1, Z=2）
    pub hud_rot_axis: u8,
    pub hud_rot_step_deg: f32,
    /// 按 load_generation 缓存的场景 AABB 包围盒，避免每帧 O(N) 遍历数十万原子
    #[allow(clippy::type_complexity)]
    pub cached_bbox: Option<(u64, ([f32; 3], [f32; 3]))>,
    /// 内置 VMD-Tcl 兼容命令控制台与脚本运行器
    pub show_tcl_console: bool,
    pub tcl_console: crate::vmd_tcl::VmdTclConsoleState,
    pub pending_open_tcl: bool,
    /// 全套科研分析工作室（OPV形貌/Dimer+G16/MD动力学/非共价相互作用/ESP+RDG/SVG导出）
    pub analysis_studio: crate::analysis_studio::AnalysisStudioState,
    pub pending_export_svg: Option<String>,
    pub pending_export_g16_bundle: bool,
    /// 统一全格式导出中心（图像/结构/量化/3D网格/数据/Tcl脚本）
    pub export_studio: crate::export_studio::ExportStudioState,
    pub pending_export_action: Option<crate::export_studio::ExportAction>,
    /// 透明白盒可调工作流配方（每步可见/可勾选/可改参/可转脚本）
    pub workflow_studio: crate::workflows::WorkflowStudioState,
    /// Explorer / Game Mode state (Phase 0 + Phase 1)
    pub explorer: crate::explorer::ExplorerState,
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

impl AppState {
    pub fn new() -> Self {
        Self {
            camera: Camera::new(),
            active_scene: None,
            active_job: None,
            load_status: LoadStatus::Empty,
            window_size: (1024, 720),
            display_mode: DisplayMode::default(),
            recent_files: VecDeque::with_capacity(MAX_RECENT_FILES),
            error_dialog: None,
            open_dialog_open: false,
            open_path_input: String::new(),
            pending_upload: false,
            selected_atom: None,
            selection: SelectionSet::new(),
            measurement_panel: MeasurementPanel::new(),
            structure_tree: StructureTree::new(),
            inspector_panel: InspectorPanel::new(),
            render_panel: RenderPanel::new(),
            selection_panel: SelectionPanel::new(),
            trajectory: None,
            timeline_panel: TimelinePanel::new(),
            secondary_structure: None,
            ssao_enabled: false,
            osc_panel: crate::panels::OscPanel::new(),
            commands: CommandDispatcher::new(),
            load_generation: 0,
            i18n: I18n::default(),
            recent_store: crate::recent::RecentFilesStore::default(),
            last_attempted_path: None,
            pending_large_file_prompt: None,
            pending_overwrite_path: None,
            soft_deleted_atoms: std::collections::BTreeSet::new(),
            pending_delete_confirmation: None,
            dark_mode: true,
            sidebar_tab: crate::theme::SidebarTab::Structure,
            backdrop: crate::theme::BackdropPreset::Obsidian,
            show_left_panel: true,
            show_right_inspector: false,
            show_timeline_dock: false,
            show_about_dialog: false,
            show_diagnostics_window: false,
            show_console_window: false,
            show_view_window: false,
            show_volume_window: false,
            pending_native_open: false,
            pending_native_save_project: false,
            pending_native_export_png: false,
            about_info: None,
            diagnostics_panel: crate::panels::DeviceDiagnosticsPanel::new(),
            diagnostics: crate::diagnostics::Diagnostics::new(),
            console_panel: crate::panels::MacroConsolePanel::new(),
            view_panel: crate::panels::ViewPanel::new(),
            volume_panel: crate::panels::VolumePanel::new(),
            status_toast: None,
            color_palette: molnova_render::colors::ColorPalette::StudioCpk,
            shading_style: molnova_render::renderer::ShadingStyle::StudioPbr,
            licorice_mode: false,
            bond_radius: 0.16,
            outline_strength: 0.0,
            specular_strength: 0.42,
            ambient_ao: 0.22,
            fog_density: 0.0,
            show_unit_cell: true,
            export_png_scale: 2,
            hide_hydrogens: false,
            use_custom_bg: false,
            custom_bg_rgb: [13, 17, 26],
            unit_cell_rgb: [56, 189, 248],
            key_light_azimuth_deg: 28.0,
            key_light_elevation_deg: 36.0,
            fov_deg: 45.0,
            custom_colors: molnova_render::colors::CustomColorOverrides::default(),
            multi_layer_enabled: false,
            layers: vec![crate::layers::VisualLayer::default()],
            user_presets: crate::layers::load_user_presets(),
            new_preset_name: String::new(),
            last_central_rect: None,
            show_periodic_table: false,
            pro_color_picker: crate::periodic_table::ProColorPickerState::default(),
            show_appearance_window: false,
            ui_theme: crate::theme::UiThemePreset::LinearCharcoal,
            ui_accent: crate::theme::UiAccentChoice::ThemeDefault,
            ui_font_preset: crate::i18n::UiFontPreset::StudioYaHei,
            custom_font_path: None,
            pending_native_open_font: false,
            ui_font_scale: 1.0,
            ui_corner_radius: 6,
            show_3d_labels: false,
            analysis: crate::analysis::AnalysisWorkbench::default(),
            pending_native_open_trajectory: false,
            pending_native_open_xvg: false,
            pending_export_dimer: None,
            pending_export_csv: None,
            supercell: [1, 1, 1],
            pbc_unwrap_playback: true,
            export_transparent_bg: false,
            models: crate::models::ModelManager::new(),
            pending_native_open_additional_model: false,
            pending_export_gif: false,
            pending_export_mp4: false,
            dragging_layer_idx: None,
            show_crystal_polyhedra: false,
            show_miller_plane: false,
            miller_hkl: [1, 1, 1],
            miller_offset: 0.5,
            last_dssp_summary: None,
            last_sasa_summary: None,
            components: crate::components::ComponentManager::default(),
            qc_studio: crate::qc_studio::QcVolumeStudio::default(),
            pending_volume_rebuild: false,
            pending_open_surface_cube: false,
            pending_open_color_cube: false,
            pending_locate_multiwfn: false,
            pending_open_wfn: false,
            pending_run_multiwfn: None,
            hud_rot_axis: 1,
            hud_rot_step_deg: 15.0,
            cached_bbox: None,
            show_tcl_console: false,
            tcl_console: crate::vmd_tcl::VmdTclConsoleState::default(),
            pending_open_tcl: false,
            analysis_studio: crate::analysis_studio::AnalysisStudioState::default(),
            pending_export_svg: None,
            pending_export_g16_bundle: false,
            export_studio: crate::export_studio::ExportStudioState::default(),
            pending_export_action: None,
            workflow_studio: crate::workflows::WorkflowStudioState::default(),
            explorer: crate::explorer::ExplorerState::default(),
        }
    }

    /// 计算当前有效可见原子数（总原子数减去隐藏与软删除并集，绝不重排 AtomId）
    pub fn visible_atom_count(&self) -> usize {
        let total = self.atom_count() as usize;
        if total == 0 {
            return 0;
        }
        let mut invisible = 0usize;
        for id in self
            .selection_panel
            .hidden_atoms
            .union(&self.soft_deleted_atoms)
        {
            if id.as_usize() < total {
                invisible += 1;
            }
        }
        total.saturating_sub(invisible)
    }

    /// 导出时过滤掉软删除原子，返回保留的稳定 AtomId（源文件与内存 Molecule 保持不变）
    pub fn export_surviving_atom_ids(&self) -> Vec<AtomId> {
        let total = self.atom_count() as usize;
        (0..total)
            .map(|i| AtomId(i as u32))
            .filter(|id| !self.soft_deleted_atoms.contains(id))
            .collect()
    }

    /// 清除当前错误提示框并将 Error 状态恢复至有效场景状态或 NoFile
    pub fn dismiss_error(&mut self) {
        self.error_dialog = None;
        if matches!(self.load_status, LoadStatus::Error(_)) {
            self.load_status = if self.active_scene.is_some() {
                LoadStatus::Ready
            } else {
                LoadStatus::Empty
            };
        }
    }

    /// 重试上一次尝试打开的文件路径
    pub fn retry_last_open(&mut self) -> bool {
        let Some(last) = self.last_attempted_path.clone() else {
            return false;
        };
        self.open_file(last);
        true
    }

    /// 从持久化的最近文件存储恢复最近文件队列
    pub fn restore_recent_store(&mut self, store: crate::recent::RecentFilesStore) {
        self.recent_files.clear();
        for entry in &store.entries {
            self.recent_files.push_back(entry.as_path());
        }
        self.recent_store = store;
    }

    /// 切换界面语言（默认简体中文 zh-CN，可切换至 en-US）
    pub fn set_locale(&mut self, locale: Locale) {
        self.i18n.set_locale(locale);
    }

    /// 获取本地化字符串
    pub fn tr(&self, key: &str, args: &[(&str, &str)]) -> String {
        self.i18n.tr(key, args)
    }

    /// 返回当前强类型应用生命周期状态（NoFile / Loading / Ready / Error）
    pub fn lifecycle_state(&self) -> AppStateKind {
        AppStateKind::from(&self.load_status)
    }

    /// 获取活动日志只读视图
    pub fn activity_log(&self) -> &[ActivityLogEntry] {
        &self.commands.activity_log
    }

    /// 将命令入队，供主循环或测试统一批处理
    pub fn enqueue_command(&mut self, cmd: Command) {
        self.commands.enqueue(cmd);
    }

    /// 清空并按序执行队列中全部待处理命令
    pub fn drain_commands(&mut self) -> Vec<CommandOutcome> {
        let mut outcomes = Vec::new();
        while let Some(cmd) = self.commands.pop_pending() {
            outcomes.push(self.dispatch(cmd));
        }
        outcomes
    }

    /// 关闭当前场景并彻底清理一切残余状态，安全返回 NoFile
    pub fn close_scene(&mut self) {
        if let Some(job) = self.active_job.take() {
            job.cancel();
        }
        self.load_generation = self.load_generation.wrapping_add(1);
        self.active_scene = None;
        self.reset_per_molecule_state(false);
        self.secondary_structure = None;
        self.error_dialog = None;
        self.status_toast = None;
        self.load_status = LoadStatus::Empty;
        self.pending_upload = true;
    }

    /// 统一命令分发入口（所有菜单/工具栏/快捷键/视图状态变更经此驱动并记入活动日志）
    pub fn dispatch(&mut self, cmd: Command) -> CommandOutcome {
        let state_before = self.lifecycle_state();
        let (command_name, applied, detail) = match cmd {
            Command::OpenFile(path) => {
                // 在测量模式打开新文件时先重置正在点选的未完成测量缓冲，防止旧原子 ID 串扰
                self.measurement_panel.pending_atoms.clear();
                self.measurement_panel.last_error = None;
                let desc = format!("open {}", path.display());
                self.open_file(&path);
                ("OpenFile", true, desc)
            }
            Command::CancelLoad => {
                let was_loading = matches!(self.load_status, LoadStatus::Loading { .. });
                self.cancel_load();
                (
                    "CancelLoad",
                    was_loading,
                    if was_loading {
                        "cancelled active load job".to_string()
                    } else {
                        "no active load job".to_string()
                    },
                )
            }
            Command::CloseScene => {
                let had_scene = self.active_scene.is_some() || self.active_job.is_some();
                self.close_scene();
                (
                    "CloseScene",
                    had_scene,
                    "closed scene to NoFile".to_string(),
                )
            }
            Command::ResetView => {
                let before = self.camera.clone();
                let after = Camera::new();
                self.camera = after.clone();
                self.commands
                    .push_undoable(UndoableAction::CameraChanged { before, after });
                ("ResetView", true, "reset camera to default".to_string())
            }
            Command::FitBounds => {
                if let Some(mol) = &self.active_scene
                    && let Some((min_b, max_b)) = mol.bounding_box()
                {
                    let before = self.camera.clone();
                    self.camera.fit_bounds(
                        [min_b[0] as f32, min_b[1] as f32, min_b[2] as f32],
                        [max_b[0] as f32, max_b[1] as f32, max_b[2] as f32],
                    );
                    let after = self.camera.clone();
                    self.commands
                        .push_undoable(UndoableAction::CameraChanged { before, after });
                    (
                        "FitBounds",
                        true,
                        "fitted camera to molecule bounds".to_string(),
                    )
                } else {
                    (
                        "FitBounds",
                        false,
                        "no molecule loaded for FitBounds".to_string(),
                    )
                }
            }
            Command::SetDisplayMode(mode) => {
                let before = self.display_mode;
                self.render_panel.representation = match mode {
                    DisplayMode::BallAndStick => {
                        molnova_render::renderer::RepresentationMode::BallStick
                    }
                    DisplayMode::Vdw => molnova_render::renderer::RepresentationMode::Vdw,
                    DisplayMode::Wireframe => molnova_render::renderer::RepresentationMode::Line,
                    DisplayMode::Cartoon => molnova_render::renderer::RepresentationMode::Cartoon,
                };
                if before != mode {
                    self.display_mode = mode;
                    self.pending_upload = true;
                    self.commands
                        .push_undoable(UndoableAction::DisplayModeChanged {
                            before,
                            after: mode,
                        });
                    ("SetDisplayMode", true, format!("{before:?} -> {mode:?}"))
                } else {
                    self.pending_upload = true;
                    ("SetDisplayMode", false, format!("already {mode:?}"))
                }
            }
            Command::SelectAtom(atom_id) => {
                let before = self.selection.clone();
                if self.select_atom(atom_id).is_some() {
                    let after = self.selection.clone();
                    self.pending_upload = true;
                    self.commands
                        .push_undoable(UndoableAction::SelectionChanged { before, after });
                    ("SelectAtom", true, format!("selected atom {atom_id}"))
                } else {
                    (
                        "SelectAtom",
                        false,
                        format!("invalid atom {atom_id} or no scene"),
                    )
                }
            }
            Command::ClearSelection => {
                let had_any = !self.selection.is_empty() || self.selected_atom.is_some();
                if had_any {
                    let before = self.selection.clone();
                    self.clear_selection();
                    let after = self.selection.clone();
                    self.pending_upload = true;
                    self.commands
                        .push_undoable(UndoableAction::SelectionChanged { before, after });
                }
                ("ClearSelection", had_any, "cleared selection".to_string())
            }
            Command::HideSelected => {
                if self.selection.is_empty() {
                    (
                        "HideSelected",
                        false,
                        "no atoms selected to hide".to_string(),
                    )
                } else {
                    let before_hidden = self.selection_panel.hidden_atoms.clone();
                    let before_soft_deleted = self.soft_deleted_atoms.clone();
                    for id in self.selection.iter() {
                        self.selection_panel.hidden_atoms.insert(id);
                    }
                    let after_hidden = self.selection_panel.hidden_atoms.clone();
                    self.pending_upload = true;
                    self.commands
                        .push_undoable(UndoableAction::VisibilityChanged {
                            before_hidden,
                            after_hidden,
                            before_soft_deleted: before_soft_deleted.clone(),
                            after_soft_deleted: before_soft_deleted,
                        });
                    (
                        "HideSelected",
                        true,
                        format!(
                            "hid {} selected atoms (non-destructive)",
                            self.selection.len()
                        ),
                    )
                }
            }
            Command::UnhideAll => {
                let had_hidden = !self.selection_panel.hidden_atoms.is_empty();
                if had_hidden {
                    let before_hidden = self.selection_panel.hidden_atoms.clone();
                    let before_soft_deleted = self.soft_deleted_atoms.clone();
                    self.selection_panel.hidden_atoms.clear();
                    self.pending_upload = true;
                    self.commands
                        .push_undoable(UndoableAction::VisibilityChanged {
                            before_hidden,
                            after_hidden: std::collections::BTreeSet::new(),
                            before_soft_deleted: before_soft_deleted.clone(),
                            after_soft_deleted: before_soft_deleted,
                        });
                }
                (
                    "UnhideAll",
                    had_hidden,
                    "unhid all hidden atoms".to_string(),
                )
            }
            Command::IsolateSelected => {
                let total = self.atom_count() as usize;
                if total == 0 || self.selection.is_empty() {
                    (
                        "IsolateSelected",
                        false,
                        "no scene or empty selection for isolate".to_string(),
                    )
                } else {
                    let before_hidden = self.selection_panel.hidden_atoms.clone();
                    let before_soft_deleted = self.soft_deleted_atoms.clone();
                    self.selection_panel.hidden_atoms.clear();
                    for i in 0..total {
                        let id = AtomId(i as u32);
                        if !self.selection.is_selected(id) {
                            self.selection_panel.hidden_atoms.insert(id);
                        }
                    }
                    let after_hidden = self.selection_panel.hidden_atoms.clone();
                    self.pending_upload = true;
                    self.commands
                        .push_undoable(UndoableAction::VisibilityChanged {
                            before_hidden,
                            after_hidden,
                            before_soft_deleted: before_soft_deleted.clone(),
                            after_soft_deleted: before_soft_deleted,
                        });
                    (
                        "IsolateSelected",
                        true,
                        format!("isolated {} atoms (non-destructive)", self.selection.len()),
                    )
                }
            }
            Command::RequestSoftDelete => {
                let targets: Vec<AtomId> = self.selection.iter().collect();
                if targets.is_empty() {
                    (
                        "RequestSoftDelete",
                        false,
                        "no atoms selected for soft delete".to_string(),
                    )
                } else {
                    let n = targets.len();
                    self.pending_delete_confirmation = Some(targets);
                    (
                        "RequestSoftDelete",
                        false,
                        format!("awaiting user confirmation to soft-delete {n} atoms"),
                    )
                }
            }
            Command::ConfirmSoftDelete => {
                if let Some(targets) = self.pending_delete_confirmation.take() {
                    let before_hidden = self.selection_panel.hidden_atoms.clone();
                    let before_soft_deleted = self.soft_deleted_atoms.clone();
                    let n = targets.len();
                    for id in targets {
                        self.soft_deleted_atoms.insert(id);
                    }
                    let after_soft_deleted = self.soft_deleted_atoms.clone();
                    self.pending_upload = true;
                    self.commands
                        .push_undoable(UndoableAction::VisibilityChanged {
                            before_hidden: before_hidden.clone(),
                            after_hidden: before_hidden,
                            before_soft_deleted,
                            after_soft_deleted,
                        });
                    (
                        "ConfirmSoftDelete",
                        true,
                        format!("soft-deleted {n} atoms (undoable, AtomId preserved)"),
                    )
                } else {
                    (
                        "ConfirmSoftDelete",
                        false,
                        "no pending delete confirmation".to_string(),
                    )
                }
            }
            Command::CancelPendingDelete => {
                let had = self.pending_delete_confirmation.take().is_some();
                (
                    "CancelPendingDelete",
                    had,
                    "cancelled pending soft delete".to_string(),
                )
            }
            Command::ToggleSsao(enabled) => {
                let before = self.ssao_enabled;
                if before != enabled {
                    self.ssao_enabled = enabled;
                    self.commands.push_undoable(UndoableAction::SsaoToggled {
                        before,
                        after: enabled,
                    });
                    ("ToggleSsao", true, format!("ssao={enabled}"))
                } else {
                    ("ToggleSsao", false, format!("ssao unchanged ({enabled})"))
                }
            }
            Command::TimelinePlay => ("TimelinePlay", true, "timeline playing".to_string()),
            Command::TimelinePause => ("TimelinePause", true, "timeline paused".to_string()),
            Command::TimelineSeek(idx) => {
                ("TimelineSeek", true, format!("timeline seek frame {idx}"))
            }
            Command::TimelineSetLoop(lp) => {
                ("TimelineSetLoop", true, format!("timeline loop={lp}"))
            }
            Command::TimelineSetSpeed(spd) => (
                "TimelineSetSpeed",
                true,
                format!("timeline speed={spd:.2}x"),
            ),
            Command::TimelineCancelPending => (
                "TimelineCancelPending",
                true,
                "cancelled pending timeline frame load".to_string(),
            ),
            Command::Undo => {
                let ok = self.undo_action();
                (
                    "Undo",
                    ok,
                    if ok {
                        "undid last action"
                    } else {
                        "undo stack empty"
                    }
                    .to_string(),
                )
            }
            Command::Redo => {
                let ok = self.redo_action();
                (
                    "Redo",
                    ok,
                    if ok {
                        "redid last action"
                    } else {
                        "redo stack empty"
                    }
                    .to_string(),
                )
            }
        };

        let state_after = self.lifecycle_state();
        self.commands
            .record_activity(command_name, state_before, state_after, detail.clone());
        CommandOutcome {
            command_name,
            applied,
            state_before,
            state_after,
            detail,
        }
    }

    /// 撤销最近一条可撤销动作
    pub fn undo_action(&mut self) -> bool {
        let Some(action) = self.commands.undo_stack.pop() else {
            return false;
        };
        match &action {
            UndoableAction::DisplayModeChanged { before, .. } => {
                self.display_mode = *before;
                self.pending_upload = true;
            }
            UndoableAction::SelectionChanged { before, .. } => {
                self.selection = before.clone();
                if self.selection.is_empty() {
                    self.selected_atom = None;
                }
                self.pending_upload = true;
            }
            UndoableAction::VisibilityChanged {
                before_hidden,
                before_soft_deleted,
                ..
            } => {
                self.selection_panel.hidden_atoms = before_hidden.clone();
                self.soft_deleted_atoms = before_soft_deleted.clone();
                self.pending_upload = true;
            }
            UndoableAction::CameraChanged { before, .. } => {
                self.camera = before.clone();
            }
            UndoableAction::SsaoToggled { before, .. } => {
                self.ssao_enabled = *before;
            }
            UndoableAction::LayersChanged {
                before_enabled,
                before,
                ..
            } => {
                self.multi_layer_enabled = *before_enabled;
                self.layers = before.clone();
                self.pending_upload = true;
            }
            UndoableAction::StyleChanged {
                before_palette,
                before_shading,
                ..
            } => {
                self.color_palette = *before_palette;
                self.shading_style = *before_shading;
                self.pending_upload = true;
            }
            UndoableAction::IsosurfaceChanged {
                slot_index,
                before_iso,
                before_color_min,
                before_color_max,
                before_colormap,
                ..
            } => {
                if let Some(slot) = self.qc_studio.slots.get_mut(*slot_index) {
                    slot.isovalue = *before_iso;
                    slot.color_min_au = *before_color_min;
                    slot.color_max_au = *before_color_max;
                    slot.colormap = *before_colormap;
                }
                if self.qc_studio.active_slot_idx == *slot_index {
                    self.qc_studio.isovalue = *before_iso;
                    self.qc_studio.color_min_au = *before_color_min;
                    self.qc_studio.color_max_au = *before_color_max;
                    self.qc_studio.colormap = *before_colormap;
                }
                self.pending_volume_rebuild = true;
            }
            UndoableAction::MeasurementsChanged { before, .. } => {
                self.measurement_panel.records = before.clone();
            }
        }
        self.commands.redo_stack.push(action);
        true
    }

    /// 重做最近一条被撤销的动作
    pub fn redo_action(&mut self) -> bool {
        let Some(action) = self.commands.redo_stack.pop() else {
            return false;
        };
        match &action {
            UndoableAction::DisplayModeChanged { after, .. } => {
                self.display_mode = *after;
                self.pending_upload = true;
            }
            UndoableAction::SelectionChanged { after, .. } => {
                self.selection = after.clone();
                if self.selection.is_empty() {
                    self.selected_atom = None;
                }
                self.pending_upload = true;
            }
            UndoableAction::VisibilityChanged {
                after_hidden,
                after_soft_deleted,
                ..
            } => {
                self.selection_panel.hidden_atoms = after_hidden.clone();
                self.soft_deleted_atoms = after_soft_deleted.clone();
                self.pending_upload = true;
            }
            UndoableAction::CameraChanged { after, .. } => {
                self.camera = after.clone();
            }
            UndoableAction::SsaoToggled { after, .. } => {
                self.ssao_enabled = *after;
            }
            UndoableAction::LayersChanged {
                after_enabled,
                after,
                ..
            } => {
                self.multi_layer_enabled = *after_enabled;
                self.layers = after.clone();
                self.pending_upload = true;
            }
            UndoableAction::StyleChanged {
                after_palette,
                after_shading,
                ..
            } => {
                self.color_palette = *after_palette;
                self.shading_style = *after_shading;
                self.pending_upload = true;
            }
            UndoableAction::IsosurfaceChanged {
                slot_index,
                after_iso,
                after_color_min,
                after_color_max,
                after_colormap,
                ..
            } => {
                if let Some(slot) = self.qc_studio.slots.get_mut(*slot_index) {
                    slot.isovalue = *after_iso;
                    slot.color_min_au = *after_color_min;
                    slot.color_max_au = *after_color_max;
                    slot.colormap = *after_colormap;
                }
                if self.qc_studio.active_slot_idx == *slot_index {
                    self.qc_studio.isovalue = *after_iso;
                    self.qc_studio.color_min_au = *after_color_min;
                    self.qc_studio.color_max_au = *after_color_max;
                    self.qc_studio.colormap = *after_colormap;
                }
                self.pending_volume_rebuild = true;
            }
            UndoableAction::MeasurementsChanged { after, .. } => {
                self.measurement_panel.records = after.clone();
            }
        }
        self.commands.undo_stack.push(action);
        true
    }

    /// 附加轨迹数据
    pub fn attach_trajectory(&mut self, cache: TrajectoryCache) {
        self.timeline_panel.sync_from_cache(&cache);
        self.trajectory = Some(cache);
        self.apply_trajectory_frame();
    }

    /// 应用当前轨迹帧坐标到权威 active_scene（可选实时 PBC whole/unwrap 去跨盒拉丝）
    pub fn apply_trajectory_frame(&mut self) {
        if let Some(traj) = &self.trajectory
            && let Some(frame) = traj.current_frame()
            && let Some(scene) = &mut self.active_scene
        {
            let mol = Arc::make_mut(scene);
            if let Some(cell) = frame.cell {
                mol.cell = Some(cell);
            }
            let atom_count = mol.atoms.len().min(frame.positions.len());
            if self.pbc_unwrap_playback && atom_count == mol.atoms.len() && mol.cell.is_some() {
                let mut unwrapped = frame.positions.clone();
                molnova_science::advanced_analysis::unwrap_frame_positions_pbc_whole(
                    mol,
                    &mut unwrapped,
                    mol.cell.as_ref(),
                );
                for (i, p) in unwrapped.iter().enumerate() {
                    mol.atoms.positions[i * 3] = p[0] as f64;
                    mol.atoms.positions[i * 3 + 1] = p[1] as f64;
                    mol.atoms.positions[i * 3 + 2] = p[2] as f64;
                }
            } else {
                for i in 0..atom_count {
                    mol.atoms.positions[i * 3] = frame.positions[i][0] as f64;
                    mol.atoms.positions[i * 3 + 1] = frame.positions[i][1] as f64;
                    mol.atoms.positions[i * 3 + 2] = frame.positions[i][2] as f64;
                }
            }
            self.pending_upload = true;
        }
    }

    /// 时间轴动作处理
    pub fn handle_timeline_action(&mut self, action: TimelineAction) {
        if matches!(action, TimelineAction::None) {
            return;
        }
        let mut frame_changed = false;
        if let Some(traj) = &mut self.trajectory {
            match action {
                TimelineAction::None => return,
                TimelineAction::Play => traj.play(),
                TimelineAction::Pause => traj.pause(),
                TimelineAction::TogglePlay => traj.toggle_play(),
                TimelineAction::StepForward => {
                    frame_changed = traj.step_forward().is_ok();
                }
                TimelineAction::StepBackward => {
                    frame_changed = traj.step_backward().is_ok();
                }
                TimelineAction::FirstFrame => {
                    frame_changed = traj.seek(0).is_ok();
                }
                TimelineAction::LastFrame => {
                    let total = traj.frame_count();
                    if total > 0 {
                        frame_changed = traj.seek(total - 1).is_ok();
                    }
                }
                TimelineAction::Seek(idx) => {
                    frame_changed = traj.seek(idx).is_ok();
                }
                TimelineAction::SpeedChanged(s) => traj.set_speed(s),
                TimelineAction::LoopChanged(l) => traj.set_loop(l),
                TimelineAction::CancelPendingLoad => {
                    self.timeline_panel.loading_in_flight = false;
                }
            }
            self.timeline_panel.sync_from_cache(traj);
        }
        if frame_changed {
            self.apply_trajectory_frame();
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        self.window_size = (width, height);
    }

    /// 打开指定文件（PDB / GRO）：非阻塞启动后台加载线程，旧场景保持完好
    pub fn open_file(&mut self, path: impl AsRef<Path>) {
        let path = path.as_ref();
        let path_buf = path.to_path_buf();
        self.last_attempted_path = Some(path_buf.clone());

        if !path.is_file() {
            let msg = self.tr(
                "error.file_not_found",
                &[("path", &path.display().to_string())],
            );
            self.load_status = LoadStatus::Error(msg.clone());
            self.error_dialog = Some(msg);
            return;
        }

        // 维护最近文件列表（去重并保留最多 MAX_RECENT_FILES 条，同时同步到 Unicode 持久化存储）
        self.recent_files.retain(|p| p != &path_buf);
        self.recent_files.push_front(path_buf.clone());
        if self.recent_files.len() > MAX_RECENT_FILES {
            self.recent_files.truncate(MAX_RECENT_FILES);
        }
        self.recent_store.record(&path_buf);

        // 若已有后台加载任务，先请求取消旧任务
        if let Some(old) = self.active_job.take() {
            old.cancel();
        }
        // 在测量模式打开新文件时清空未完成的测量采样点
        self.measurement_panel.pending_atoms.clear();
        self.measurement_panel.last_error = None;
        self.load_generation = self.load_generation.wrapping_add(1);

        self.load_status = LoadStatus::Loading {
            loaded_atoms: 0,
            path: path_buf.clone(),
        };
        self.error_dialog = None;
        self.active_job = Some(LoadJob::start(path_buf));
    }

    /// 取消当前后台加载任务，递增代次以阻止取消/完成竞态；若无有效场景则彻底回到 NoFile 无残留
    pub fn cancel_load(&mut self) {
        if let Some(job) = self.active_job.take() {
            job.cancel();
        }
        self.load_generation = self.load_generation.wrapping_add(1);
        self.error_dialog = None;
        if self.active_scene.is_some() {
            self.load_status = LoadStatus::Ready;
        } else {
            self.selected_atom = None;
            self.selection.clear();
            self.measurement_panel.pending_atoms.clear();
            self.trajectory = None;
            self.secondary_structure = None;
            self.load_status = LoadStatus::Empty;
        }
    }

    /// 带代次校验的加载结果提交（防止取消后旧后台线程晚到完成造成的竞态污染）
    pub fn on_load_result_for_generation(
        &mut self,
        generation: u64,
        result: Result<Molecule, String>,
    ) -> bool {
        if generation != self.load_generation {
            self.commands.record_activity(
                "StaleLoadIgnored",
                self.lifecycle_state(),
                self.lifecycle_state(),
                format!(
                    "ignored stale load generation {generation} != {}",
                    self.load_generation
                ),
            );
            return false;
        }
        self.on_load_result(result)
    }

    /// 处理后台加载返回的结果（用于状态机闭环与单元测试模拟）
    pub fn on_load_result(&mut self, result: Result<Molecule, String>) -> bool {
        self.active_job = None;
        match result {
            Ok(mol) => match mol.validate() {
                Ok(()) => {
                    let ss = molnova_science::secondary_structure::assign_secondary_structure(&mol);
                    self.secondary_structure = Some(ss);
                    self.active_scene = Some(Arc::new(mol));
                    // 切换新分子时彻底清零上一分子的所有衍生状态与叠加层
                    self.reset_per_molecule_state(false);
                    self.load_status = LoadStatus::Ready;
                    self.pending_upload = true;
                    self.error_dialog = None;
                    self.status_toast = None;
                    true
                }
                Err(e) => {
                    let msg = format!("Validation failed: {e}");
                    self.load_status = LoadStatus::Error(msg.clone());
                    self.error_dialog = Some(msg);
                    false
                }
            },
            Err(e) => {
                self.load_status = LoadStatus::Error(e.clone());
                self.error_dialog = Some(e);
                false
            }
        }
    }

    /// 非阻塞轮询后台加载结果；仅当加载且校验成功时返回 true
    pub fn poll_load(&mut self) -> bool {
        let Some(job) = self.active_job.as_mut() else {
            return false;
        };
        match job.poll() {
            LoadJobPoll::Pending { loaded_atoms } => {
                self.load_status = LoadStatus::Loading {
                    loaded_atoms,
                    path: job.path.clone(),
                };
                false
            }
            LoadJobPoll::Ready(mol) => self.on_load_result(Ok(*mol)),
            LoadJobPoll::Failed(err) => {
                self.on_load_result(Err(err));
                false
            }
            LoadJobPoll::Cancelled => {
                self.active_job = None;
                self.load_status = if self.active_scene.is_some() {
                    LoadStatus::Ready
                } else {
                    LoadStatus::Empty
                };
                false
            }
        }
    }

    /// 从二级结构分析报告生成可用于渲染的 Cartoon 片段序列
    pub fn build_cartoon_segments(&self) -> Vec<molnova_render::cartoon::CartoonSegment> {
        let Some(ss) = &self.secondary_structure else {
            return Vec::new();
        };
        let mut segments = Vec::new();
        for chain in &ss.chains {
            let mut curr_points = Vec::new();
            let n = chain.residues.len();
            for i in 0..n {
                let res = &chain.residues[i];
                let is_sheet_end = res.sec_type == molnova_science::SecondaryStructureType::Sheet
                    && (i + 1 == n
                        || chain.residues[i + 1].sec_type
                            != molnova_science::SecondaryStructureType::Sheet
                        || res.break_to_next);
                let (color, structure) = match res.sec_type {
                    molnova_science::SecondaryStructureType::Helix => (
                        [0.92, 0.25, 0.45, 1.0],
                        molnova_render::cartoon::CartoonStructureType::Helix,
                    ),
                    molnova_science::SecondaryStructureType::Sheet => (
                        [0.95, 0.82, 0.15, 1.0],
                        molnova_render::cartoon::CartoonStructureType::Sheet,
                    ),
                    _ => (
                        [0.25, 0.75, 0.65, 1.0],
                        molnova_render::cartoon::CartoonStructureType::Coil,
                    ),
                };
                curr_points.push(molnova_render::cartoon::CartoonPoint {
                    pos: [
                        res.ca_pos[0] as f32,
                        res.ca_pos[1] as f32,
                        res.ca_pos[2] as f32,
                    ],
                    structure,
                    is_sheet_end,
                    color,
                });
                if res.break_to_next || i + 1 == n {
                    if curr_points.len() >= 2 {
                        segments.push(molnova_render::cartoon::CartoonSegment {
                            points: std::mem::take(&mut curr_points),
                        });
                    } else {
                        curr_points.clear();
                    }
                }
            }
        }
        segments
    }

    /// 获取当前加载分子的真实原子数量
    pub fn atom_count(&self) -> u64 {
        self.active_scene
            .as_ref()
            .map(|m| m.atom_count())
            .unwrap_or(0)
    }

    /// 获取当前分子的名称
    pub fn molecule_name(&self) -> &str {
        self.active_scene
            .as_ref()
            .map(|m| {
                if m.name.is_empty() {
                    "Untitled"
                } else {
                    m.name.as_str()
                }
            })
            .unwrap_or("No molecule loaded")
    }

    /// 选择/点选指定 AtomId (0-based) 并提取精确的化学与源数据属性
    pub fn select_atom(&mut self, atom_id: usize) -> Option<SelectedAtomInfo> {
        let mol = self.active_scene.as_ref()?;
        if atom_id >= mol.atoms.len() {
            self.selected_atom = None;
            return None;
        }
        let p = atom_id * 3;
        let pos = [
            mol.atoms.positions[p],
            mol.atoms.positions[p + 1],
            mol.atoms.positions[p + 2],
        ];
        let el = mol.atoms.elements[atom_id].element().symbol.to_string();
        let raw_serial = mol
            .source_serials
            .get(atom_id)
            .map(|b| String::from_utf8_lossy(b).trim().to_string())
            .unwrap_or_default();
        let res_idx = mol
            .atoms
            .residue_indices
            .get(atom_id)
            .copied()
            .unwrap_or(-1);
        let res_entry = mol.residues.get(res_idx);
        let residue_name = res_entry
            .map(|r| r.res_name.clone())
            .unwrap_or_else(|| "UNK".to_string());
        let res_seq = res_entry.map(|r| r.res_seq).unwrap_or(0);
        let name_idx = mol.atoms.name_indices.get(atom_id).copied().unwrap_or(0);
        let atom_name = mol
            .atom_names
            .get(name_idx)
            .map(|n| n.to_string())
            .unwrap_or_else(|| el.clone());

        let info = SelectedAtomInfo {
            atom_id,
            raw_serial,
            element: el,
            residue_name,
            res_seq,
            atom_name,
            position: pos,
        };
        self.selected_atom = Some(info.clone());
        self.selection.select_single(AtomId(atom_id as u32));
        Some(info)
    }

    /// 清除当前选中的原子
    pub fn clear_selection(&mut self) {
        self.selected_atom = None;
        self.selection.clear();
        self.selection_panel.hidden_atoms.clear();
        self.soft_deleted_atoms.clear();
        self.pending_delete_confirmation = None;
    }

    /// 获取当前已加载分子的源元数据诊断信息
    pub fn inspect_source_metadata(&self) -> Option<serde_json::Value> {
        let mol = self.active_scene.as_ref()?;
        let mut element_counts = std::collections::BTreeMap::new();
        for &el in &mol.atoms.elements {
            *element_counts
                .entry(el.element().symbol.to_string())
                .or_insert(0) += 1;
        }
        let (min_b, max_b) = mol.bounding_box().unwrap_or(([0.0; 3], [0.0; 3]));
        Some(serde_json::json!({
            "source_sha256": mol.source_sha256.clone().unwrap_or_default(),
            "atom_count": mol.atom_count(),
            "xyz_milli_A_sha256": mol.xyz_milli_a_sha256(),
            "element_counts": element_counts,
            "iodine_count": element_counts.get("I").copied().unwrap_or(0),
            "bounds": {
                "min": min_b,
                "max": max_b,
            }
        }))
    }

    /// 端到端同步加载真实 PDB 并初始化相机 fit bounds（供 E2E 测试与无头首帧验证）
    pub fn e2e_open_pdb_real(&mut self, path: impl AsRef<Path>) -> anyhow::Result<()> {
        let path = path.as_ref();
        let mol = molnova_io::load::load_file(path)?;
        let (min_b, max_b) = mol.bounding_box().unwrap_or(([0.0; 3], [0.0; 3]));
        self.load_generation = self.load_generation.wrapping_add(1);
        self.active_scene = Some(Arc::new(mol));
        self.reset_per_molecule_state(false);
        self.load_status = LoadStatus::Ready;
        self.pending_upload = true;
        let min_f32 = [min_b[0] as f32, min_b[1] as f32, min_b[2] as f32];
        let max_f32 = [max_b[0] as f32, max_b[1] as f32, max_b[2] as f32];
        self.camera.fit_bounds(min_f32, max_f32);
        Ok(())
    }

    /// Ensure the active molecule is registered in `self.models` for multi-model comparison/alignment.
    pub fn sync_active_model_into_registry(&mut self) {
        if self.models.is_empty()
            && let Some(mol) = self.active_scene.clone()
        {
            let name = self.molecule_name().to_string();
            let src_path = self.last_attempted_path.clone();
            self.models.replace_active(name, mol, src_path);
        }
    }

    /// Record a layer stack edit onto the undo stack.
    pub fn record_layers_change(
        &mut self,
        before_enabled: bool,
        before: Vec<crate::layers::VisualLayer>,
    ) {
        if before_enabled != self.multi_layer_enabled || before != self.layers {
            self.commands.push_undoable(UndoableAction::LayersChanged {
                before_enabled,
                after_enabled: self.multi_layer_enabled,
                before,
                after: self.layers.clone(),
            });
        }
    }

    /// Record a color palette / shading style edit onto the undo stack.
    pub fn record_style_change(
        &mut self,
        before_palette: molnova_render::colors::ColorPalette,
        before_shading: molnova_render::renderer::ShadingStyle,
    ) {
        if before_palette != self.color_palette || before_shading != self.shading_style {
            self.commands.push_undoable(UndoableAction::StyleChanged {
                before_palette,
                after_palette: self.color_palette,
                before_shading,
                after_shading: self.shading_style,
            });
        }
    }

    /// Record a measurements list edit onto the undo stack.
    pub fn record_measurements_change(
        &mut self,
        before: Vec<crate::panels::measurement::MeasurementRecord>,
    ) {
        if before != self.measurement_panel.records {
            self.commands
                .push_undoable(UndoableAction::MeasurementsChanged {
                    before,
                    after: self.measurement_panel.records.clone(),
                });
        }
    }

    /// Record a QC isosurface parameter edit (`isovalue`, color range, colormap) onto the undo stack.
    ///
    /// When `coalesce_drag` is `true` and the top undo entry is already an `IsosurfaceChanged`
    /// for the same `slot_index`, updates its `after_*` snapshot in-place so continuous slider
    /// drags do not flood `CommandDispatcher::MAX_UNDO_DEPTH`.
    pub fn record_isosurface_change(
        &mut self,
        slot_index: usize,
        before_iso: f32,
        before_color_min: f32,
        before_color_max: f32,
        before_colormap: molnova_render::volume::SurfaceColorMap,
        coalesce_drag: bool,
    ) {
        let after_iso = self.qc_studio.isovalue;
        let after_color_min = self.qc_studio.color_min_au;
        let after_color_max = self.qc_studio.color_max_au;
        let after_colormap = self.qc_studio.colormap;
        if (before_iso - after_iso).abs() <= f32::EPSILON
            && (before_color_min - after_color_min).abs() <= f32::EPSILON
            && (before_color_max - after_color_max).abs() <= f32::EPSILON
            && before_colormap == after_colormap
        {
            return;
        }
        if coalesce_drag
            && let Some(UndoableAction::IsosurfaceChanged {
                slot_index: prev_slot,
                after_iso: prev_after_iso,
                after_color_min: prev_after_cmin,
                after_color_max: prev_after_cmax,
                after_colormap: prev_after_cmap,
                ..
            }) = self.commands.undo_stack.last_mut()
            && *prev_slot == slot_index
        {
            *prev_after_iso = after_iso;
            *prev_after_cmin = after_color_min;
            *prev_after_cmax = after_color_max;
            *prev_after_cmap = after_colormap;
            self.commands.redo_stack.clear();
            return;
        }
        self.commands.push_undoable(UndoableAction::IsosurfaceChanged {
            slot_index,
            before_iso,
            after_iso,
            before_color_min,
            after_color_min,
            before_color_max,
            after_color_max,
            before_colormap,
            after_colormap,
        });
    }

    /// 端到端同步加载真实 GRO 并初始化相机 fit bounds（供 E2E 测试与首帧验证）
    pub fn e2e_open_gro_real(&mut self, path: impl AsRef<Path>) -> anyhow::Result<()> {
        let path = path.as_ref();
        let mol = molnova_io::load::load_file(path)?;
        let (min_b, max_b) = mol.bounding_box().unwrap_or(([0.0; 3], [0.0; 3]));
        self.load_generation = self.load_generation.wrapping_add(1);
        self.active_scene = Some(Arc::new(mol));
        self.reset_per_molecule_state(false);
        self.load_status = LoadStatus::Ready;
        self.pending_upload = true;
        let min_f32 = [min_b[0] as f32, min_b[1] as f32, min_b[2] as f32];
        let max_f32 = [max_b[0] as f32, max_b[1] as f32, max_b[2] as f32];
        self.camera.fit_bounds(min_f32, max_f32);
        Ok(())
    }
}

#[cfg(test)]
mod undo_ext_tests {
    use super::*;
    use crate::panels::measurement::{MeasureKind, MeasurementRecord};
    use molnova_render::colors::ColorPalette;
    use molnova_render::renderer::ShadingStyle;
    use molnova_render::volume::SurfaceColorMap;

    #[test]
    fn undo_redo_covers_layers_style_isosurface_and_measurements() {
        let mut app = AppState::new();

        // 1. Layers undo/redo
        let before_en = app.multi_layer_enabled;
        let before_layers = app.layers.clone();
        app.multi_layer_enabled = true;
        app.layers.push(crate::layers::VisualLayer {
            name: "Halogens".into(),
            ..Default::default()
        });
        app.record_layers_change(before_en, before_layers.clone());
        assert!(app.undo_action());
        assert_eq!(app.multi_layer_enabled, before_en);
        assert_eq!(app.layers, before_layers);
        assert!(app.redo_action());
        assert!(app.multi_layer_enabled);
        assert_eq!(app.layers.len(), before_layers.len() + 1);

        // 2. Style (palette + shading) undo/redo
        let b_pal = app.color_palette;
        let b_shd = app.shading_style;
        app.color_palette = ColorPalette::ClassicJmol;
        app.shading_style = ShadingStyle::GlossyMetallic;
        app.record_style_change(b_pal, b_shd);
        assert!(app.undo_action());
        assert_eq!(app.color_palette, b_pal);
        assert_eq!(app.shading_style, b_shd);
        assert!(app.redo_action());
        assert_eq!(app.color_palette, ColorPalette::ClassicJmol);
        assert_eq!(app.shading_style, ShadingStyle::GlossyMetallic);

        // 3. Isosurface undo/redo (including drag coalescing check)
        app.qc_studio.isovalue = 0.02;
        app.qc_studio.color_min_au = -0.05;
        app.qc_studio.color_max_au = 0.05;
        app.qc_studio.colormap = SurfaceColorMap::Viridis;
        let depth_before_iso = app.commands.undo_stack.len();
        app.qc_studio.isovalue = 0.04;
        app.record_isosurface_change(0, 0.02, -0.05, 0.05, SurfaceColorMap::Viridis, true);
        app.qc_studio.isovalue = 0.05;
        app.qc_studio.color_min_au = -0.08;
        app.qc_studio.color_max_au = 0.08;
        app.qc_studio.colormap = SurfaceColorMap::BwrEsp;
        app.record_isosurface_change(0, 0.04, -0.05, 0.05, SurfaceColorMap::Viridis, true);
        assert_eq!(app.commands.undo_stack.len(), depth_before_iso + 1, "slider drags must coalesce");
        assert!(app.undo_action());
        assert!((app.qc_studio.isovalue - 0.02).abs() < 1e-6);
        assert_eq!(app.qc_studio.colormap, SurfaceColorMap::Viridis);
        assert!(app.redo_action());
        assert!((app.qc_studio.isovalue - 0.05).abs() < 1e-6);
        assert_eq!(app.qc_studio.colormap, SurfaceColorMap::BwrEsp);

        // 4. Measurements undo/redo
        let before_meas = app.measurement_panel.records.clone();
        app.measurement_panel.records.push(MeasurementRecord {
            kind: MeasureKind::Distance,
            atom_ids: vec![0, 1],
            value: 1.54,
            unit: "Å".into(),
            use_pbc: false,
            source_sha256: "test".into(),
        });
        app.record_measurements_change(before_meas);
        assert!(app.undo_action());
        assert!(app.measurement_panel.records.is_empty());
        assert!(app.redo_action());
        assert_eq!(app.measurement_panel.records.len(), 1);
    }
}
