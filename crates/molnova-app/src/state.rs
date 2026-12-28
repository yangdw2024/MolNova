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
    /// VESTA 超胞扩展倍率 (`a × b × c`) 与透明底出版导出开关
    pub supercell: [u8; 3],
    pub export_transparent_bg: bool,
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
            show_3d_labels: true,
            analysis: crate::analysis::AnalysisWorkbench::default(),
            pending_native_open_trajectory: false,
            pending_native_open_xvg: false,
            pending_export_dimer: None,
            pending_export_csv: None,
            supercell: [1, 1, 1],
            export_transparent_bg: false,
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

    /// 导出当前场景的完整 VMD-Tcl 复现脚本快照
    pub fn generate_scene_tcl_snapshot(&self) -> String {
        let mut out = String::from("# MolNova v4.2 Reproducible Scene Script (VMD-Tcl compatible)\n");
        if self.hide_hydrogens {
            out.push_str("hide element H\n");
        }
        match self.camera.projection {
            molnova_render::camera::ProjectionMode::Orthographic => {
                out.push_str("display projection Orthographic\n");
            }
            molnova_render::camera::ProjectionMode::Perspective => {
                out.push_str("display projection Perspective\n");
            }
        }
        if self.show_unit_cell {
            out.push_str("pbc box -color blue\n");
        }
        if self.multi_layer_enabled && !self.layers.is_empty() {
            out.push_str("mol delrep all top\n");
            for (idx, l) in self.layers.iter().enumerate() {
                if !l.enabled {
                    continue;
                }
                let rep = match l.draw_mode {
                    crate::layers::LayerDrawMode::Licorice => format!("Licorice {:.2}", l.bond_radius),
                    crate::layers::LayerDrawMode::BallStick
                    | crate::layers::LayerDrawMode::Hyperball => "CPK".to_string(),
                    crate::layers::LayerDrawMode::Spacefill => "VDW".to_string(),
                    crate::layers::LayerDrawMode::Wireframe => "Lines 1.0".to_string(),
                    crate::layers::LayerDrawMode::Points => "Points".to_string(),
                    crate::layers::LayerDrawMode::Cartoon => "NewCartoon".to_string(),
                };
                out.push_str(&format!(
                    "# Layer {}: {}\nmol representation {rep}\nmol selection {}\nmol material Transparent {:.2}\nmol addrep top\n",
                    idx + 1,
                    l.name,
                    l.selection_expr,
                    l.opacity
                ));
            }
        }
        out
    }

    /// 聚焦镜头到指定原子索引子集（不修改显隐状态）
    pub fn fit_camera_to_atoms(&mut self, atoms: &[usize]) {
        let Some(mol) = self.active_scene.as_ref() else {
            return;
        };
        let n = mol.atoms.len();
        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for &i in atoms {
            if i < n {
                let x = mol.atoms.positions[i * 3] as f32;
                let y = mol.atoms.positions[i * 3 + 1] as f32;
                let z = mol.atoms.positions[i * 3 + 2] as f32;
                mn[0] = mn[0].min(x);
                mn[1] = mn[1].min(y);
                mn[2] = mn[2].min(z);
                mx[0] = mx[0].max(x);
                mx[1] = mx[1].max(y);
                mx[2] = mx[2].max(z);
            }
        }
        if mn[0].is_finite() {
            self.camera.fit_bounds(mn, mx);
        }
    }

    /// 一键复刻 VMD OSC 形貌经典分层风格（对标 `vmd_osc_style.tcl`）
    pub fn apply_vmd_osc_layers_preset(&mut self) {
        self.camera.projection = molnova_render::camera::ProjectionMode::Orthographic;
        self.use_custom_bg = false;
        self.backdrop = crate::theme::BackdropPreset::PaperWhite;
        self.hide_hydrogens = true;
        self.show_unit_cell = true;
        self.unit_cell_rgb = [28, 86, 224];
        self.shading_style = molnova_render::renderer::ShadingStyle::SoftClay;
        self.outline_strength = 0.25;
        self.fog_density = 0.0;
        self.multi_layer_enabled = true;
        self.layers = vec![
            crate::layers::VisualLayer {
                name: "给体 Donor".to_string(),
                enabled: true,
                selection_expr: "resname DON DO PM6 D18 PT1 PT2 PT3 PT4 PD1 PD2 PD3 PD4".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Licorice,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: true,
                custom_rgb: [0, 64, 230], // VMD 经典给体蓝
                atom_scale: 0.9,
                bond_radius: 0.16,
                opacity: 1.0,
            },
            crate::layers::VisualLayer {
                name: "受体 Acceptor".to_string(),
                enabled: true,
                selection_expr: "resname ACC AC Y6 FCL IC1 BTP IC2".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Licorice,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: true,
                custom_rgb: [242, 89, 13], // VMD 经典受体橙红
                atom_scale: 0.9,
                bond_radius: 0.16,
                opacity: 1.0,
            },
            crate::layers::VisualLayer {
                name: "溶剂 Solvent (CF/SOL)".to_string(),
                enabled: true,
                selection_expr: "resname CF CLF SOL HOH WAT".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Wireframe,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: true,
                custom_rgb: [170, 175, 185], // 淡灰弱化溶剂
                atom_scale: 0.5,
                bond_radius: 0.08,
                opacity: 0.35,
            },
            crate::layers::VisualLayer {
                name: "添加剂 Additive (DIO)".to_string(),
                enabled: true,
                selection_expr: "resname DIO CN".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Licorice,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: true,
                custom_rgb: [0, 204, 51], // 鲜绿高亮添加剂
                atom_scale: 1.0,
                bond_radius: 0.24,
                opacity: 1.0,
            },
        ];
        self.pending_upload = true;
        self.status_toast = Some("已应用 VMD OSC 经典分层预设（给体蓝 / 受体橙 / 溶剂灰 / 添加剂绿）".to_string());
    }

    /// 一键应用 VESTA 经典晶体论文风格（VESTA 配色 + 纯白底 + RGB a/b/c 晶胞基矢 + 高明度光影）
    pub fn apply_vesta_crystal_preset(&mut self) {
        self.multi_layer_enabled = false;
        self.licorice_mode = false;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::BallStick;
        self.render_panel.radius_scale = 0.85;
        self.bond_radius = 0.14;
        self.color_palette = molnova_render::colors::ColorPalette::VestaClassic;
        self.shading_style = molnova_render::renderer::ShadingStyle::StudioPbr;
        self.use_custom_bg = false;
        self.backdrop = crate::theme::BackdropPreset::PaperWhite;
        self.show_unit_cell = true;
        self.unit_cell_rgb = [55, 65, 81];
        self.outline_strength = 0.15;
        self.specular_strength = 0.65;
        self.ambient_ao = 0.34;
        self.fog_density = 0.0;
        self.pending_upload = true;
        self.status_toast = Some("已应用 VESTA 经典晶体风格（明快白底 + RGB a/b/c 晶胞基矢）".to_string());
    }

    /// 将当前 3D 视口聚焦并孤立显示指定原子子集（供 Dimer 提取一键预览使用）
    pub fn focus_and_isolate_atoms(&mut self, atoms: &[usize]) {
        let Some(mol) = self.active_scene.as_ref() else {
            return;
        };
        if atoms.is_empty() {
            return;
        }
        let n = mol.atoms.len();
        let keep: std::collections::HashSet<usize> = atoms.iter().copied().collect();
        self.selection.clear();
        self.selection_panel.hidden_atoms.clear();

        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for i in 0..n {
            let id = AtomId(i as u32);
            if keep.contains(&i) {
                self.selection.set(id, true);
                let x = mol.atoms.positions[i * 3] as f32;
                let y = mol.atoms.positions[i * 3 + 1] as f32;
                let z = mol.atoms.positions[i * 3 + 2] as f32;
                mn[0] = mn[0].min(x);
                mn[1] = mn[1].min(y);
                mn[2] = mn[2].min(z);
                mx[0] = mx[0].max(x);
                mx[1] = mx[1].max(y);
                mx[2] = mx[2].max(z);
            } else {
                self.selection_panel.hidden_atoms.insert(id);
            }
        }
        if mn[0].is_finite() {
            self.camera.fit_bounds(mn, mx);
        }
        self.pending_upload = true;
    }

    /// 3D 焦点孤立 + 15% 半透明环境分子衬托模式（用于 Dimer 耦合、渗流通道与非共价键定位）
    pub fn isolate_with_ghost_context(&mut self, focus_atoms: &[usize], focus_label: &str) {
        let Some(mol) = self.active_scene.as_ref() else {
            return;
        };
        if focus_atoms.is_empty() {
            return;
        }
        let n = mol.atoms.len();
        self.selection.clear();
        self.selection_panel.hidden_atoms.clear();

        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for &i in focus_atoms {
            if i < n {
                self.selection.set(AtomId(i as u32), true);
                let x = mol.atoms.positions[i * 3] as f32;
                let y = mol.atoms.positions[i * 3 + 1] as f32;
                let z = mol.atoms.positions[i * 3 + 2] as f32;
                mn[0] = mn[0].min(x);
                mn[1] = mn[1].min(y);
                mn[2] = mn[2].min(z);
                mx[0] = mx[0].max(x);
                mx[1] = mx[1].max(y);
                mx[2] = mx[2].max(z);
            }
        }
        if mn[0].is_finite() {
            self.camera.fit_bounds(mn, mx);
        }

        self.multi_layer_enabled = true;
        self.layers = vec![
            crate::layers::VisualLayer {
                name: format!("焦点: {focus_label}"),
                enabled: true,
                selection_expr: "selected".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Licorice,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: false,
                custom_rgb: [56, 189, 248],
                atom_scale: 1.0,
                bond_radius: 0.20,
                opacity: 1.0,
            },
            crate::layers::VisualLayer {
                name: "周围环境 (15% 透明衬托)".to_string(),
                enabled: true,
                selection_expr: "all".to_string(),
                draw_mode: crate::layers::LayerDrawMode::Wireframe,
                palette: molnova_render::colors::ColorPalette::StudioCpk,
                use_custom_color: true,
                custom_rgb: [148, 163, 184],
                atom_scale: 0.4,
                bond_radius: 0.08,
                opacity: 0.15,
            },
        ];
        self.pending_upload = true;
    }

    /// 统一处理科学分析工作室发出的 2D↔3D 联动与导出动作
    pub fn apply_studio_action(&mut self, sa: crate::analysis_studio::StudioAction, zh: bool) {
        if sa.legacy.request_open_trajectory {
            self.pending_native_open_trajectory = true;
        }
        if sa.legacy.request_open_xvg {
            self.pending_native_open_xvg = true;
        }
        if let Some(atoms) = sa.legacy.focus_dimer_atoms {
            self.focus_and_isolate_atoms(&atoms);
        }
        if let Some((atoms, lbl)) = sa.isolate_with_ghost {
            self.isolate_with_ghost_context(&atoms, &lbl);
            self.status_toast = Some(if zh {
                format!("已聚焦 `{lbl}` ({} 原子) + 15% 透明背景", atoms.len())
            } else {
                format!("Focused `{lbl}` ({} atoms) + 15% ghost context", atoms.len())
            });
        }
        if let Some((atoms, lbl)) = sa.isolate_plain {
            self.focus_and_isolate_atoms(&atoms);
            self.status_toast = Some(if zh {
                format!("已孤立聚焦 `{lbl}` ({} 原子)", atoms.len())
            } else {
                format!("Isolated `{lbl}` ({} atoms)", atoms.len())
            });
        }
        if sa.legacy.restore_all_visibility {
            self.multi_layer_enabled = false;
            self.dispatch(crate::commands::Command::UnhideAll);
            self.dispatch(crate::commands::Command::FitBounds);
        }
        if let Some(frame_idx) = sa.seek_traj_frame
            && let Some(traj) = &mut self.trajectory
            && traj.seek(frame_idx).is_ok()
        {
            self.timeline_panel.sync_from_cache(traj);
            self.apply_trajectory_frame();
        }
        if let Some(pairs) = sa.map_rmsf_to_3d
            && !pairs.is_empty()
        {
            let mut sorted = pairs.clone();
            sorted.sort_by(|a, b| b.1.total_cmp(&a.1));
            let top_k = (sorted.len() / 4).max(1);
            let hot_atoms: Vec<usize> = sorted.into_iter().take(top_k).map(|(i, _)| i).collect();
            self.isolate_with_ghost_context(&hot_atoms, "Top-25% 高柔性原子 (RMSF)");
        }
        if let Some(exp) = sa.legacy.export_dimer {
            self.pending_export_dimer = Some(exp);
        }
        if let Some(csv) = sa.legacy.export_csv_content {
            self.pending_export_csv = Some(csv);
        }
        if let Some(svg) = sa.export_svg_content {
            self.pending_export_svg = Some(svg);
        }
        if sa.export_g16_bundle {
            self.pending_export_g16_bundle = true;
        }
        if let Some(msg) = sa.legacy.status_message {
            self.status_toast = Some(msg);
        }

        // QC Volume Studio sync
        if sa.qc.request_open_surface_cube {
            self.pending_open_surface_cube = true;
        }
        if sa.qc.request_open_color_cube {
            self.pending_open_color_cube = true;
        }
        if sa.qc.request_locate_multiwfn {
            self.pending_locate_multiwfn = true;
        }
        if sa.qc.request_open_wfn {
            self.pending_open_wfn = true;
        }
        if let Some(task) = sa.qc.run_multiwfn_task {
            self.pending_run_multiwfn = Some(task);
        }
        if sa.qc.rebuild_volume_mesh {
            self.pending_volume_rebuild = true;
        }
        if sa.qc.clear_volume {
            self.qc_studio.surface_grid = None;
            self.qc_studio.color_grid = None;
            self.qc_studio.surface_cube_path = None;
            self.qc_studio.color_cube_path = None;
            self.qc_studio.last_triangle_count = 0;
            self.analysis_studio.esp_stats = None;
            self.analysis_studio.rdg_scatter.clear();
            self.analysis_studio.slice_2d = None;
            self.pending_volume_rebuild = true;
        }
        if sa.qc.apply_vmd_white_paper {
            self.use_custom_bg = false;
            self.backdrop = crate::theme::BackdropPreset::PaperWhite;
            self.camera.projection = molnova_render::camera::ProjectionMode::Orthographic;
            self.shading_style = molnova_render::renderer::ShadingStyle::StudioPbr;
            self.outline_strength = 0.0;
            self.fog_density = 0.0;
            self.pending_upload = true;
        }
        if let Some((lo, hi)) = sa.sync_rdg_color_range {
            self.qc_studio.color_min_au = lo;
            self.qc_studio.color_max_au = hi;
            self.pending_volume_rebuild = true;
        }
    }

    /// 切换全局主题并同步 `dark_mode` 标志
    pub fn set_ui_theme(&mut self, theme: crate::theme::UiThemePreset) {
        self.ui_theme = theme;
        self.dark_mode = theme.is_dark();
    }

    /// 将当前全部渲染与配色参数保存为命名自定义预设并持久化到磁盘
    pub fn save_current_as_user_preset(&mut self, name: String) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        let preset = crate::layers::UserStylePreset {
            name: trimmed.to_string(),
            dark_mode: self.dark_mode,
            use_custom_bg: self.use_custom_bg,
            custom_bg_rgb: self.custom_bg_rgb,
            shading_style: self.shading_style,
            color_palette: self.color_palette,
            outline_strength: self.outline_strength,
            fog_density: self.fog_density,
            specular_strength: self.specular_strength,
            ambient_ao: self.ambient_ao,
            key_light_azimuth_deg: self.key_light_azimuth_deg,
            key_light_elevation_deg: self.key_light_elevation_deg,
            fov_deg: self.fov_deg,
            show_unit_cell: self.show_unit_cell,
            unit_cell_rgb: self.unit_cell_rgb,
            hide_hydrogens: self.hide_hydrogens,
            custom_colors: self.custom_colors.clone(),
            multi_layer_enabled: self.multi_layer_enabled,
            layers: self.layers.clone(),
        };
        if let Some(slot) = self.user_presets.iter_mut().find(|p| p.name == preset.name) {
            *slot = preset;
        } else {
            self.user_presets.push(preset);
        }
        match crate::layers::save_user_presets(&self.user_presets) {
            Ok(()) => {
                self.status_toast = Some(format!("已保存自定义风格预设: {trimmed}"));
            }
            Err(e) => {
                self.status_toast = Some(format!("保存预设失败: {e}"));
            }
        }
    }

    /// 应用已保存的用户自定义风格预设
    pub fn apply_user_preset(&mut self, preset: &crate::layers::UserStylePreset) {
        self.dark_mode = preset.dark_mode;
        self.use_custom_bg = preset.use_custom_bg;
        self.custom_bg_rgb = preset.custom_bg_rgb;
        self.shading_style = preset.shading_style;
        self.color_palette = preset.color_palette;
        self.outline_strength = preset.outline_strength;
        self.fog_density = preset.fog_density;
        self.specular_strength = preset.specular_strength;
        self.ambient_ao = preset.ambient_ao;
        self.key_light_azimuth_deg = preset.key_light_azimuth_deg;
        self.key_light_elevation_deg = preset.key_light_elevation_deg;
        self.fov_deg = preset.fov_deg;
        self.camera.fov_y = self.fov_deg.clamp(15.0, 80.0).to_radians();
        self.show_unit_cell = preset.show_unit_cell;
        self.unit_cell_rgb = preset.unit_cell_rgb;
        self.hide_hydrogens = preset.hide_hydrogens;
        self.custom_colors = preset.custom_colors.clone();
        self.multi_layer_enabled = preset.multi_layer_enabled;
        if !preset.layers.is_empty() {
            self.layers = preset.layers.clone();
        }
        self.pending_upload = true;
    }

    /// 预设 0：顶刊 Journal Glossy CPK + IGMH（精准复现并超越 VMD/Tachyon AO：CPK 0.85 / bond 0.30 / AOChalky + 正交）
    pub fn apply_preset_journal_glossy_cpk_igmh(&mut self) {
        self.dark_mode = false;
        self.backdrop = crate::theme::BackdropPreset::PaperWhite;
        self.shading_style = molnova_render::renderer::ShadingStyle::AoChalky;
        self.color_palette = molnova_render::colors::ColorPalette::VestaClassic;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::BallStick;
        self.display_mode = DisplayMode::BallAndStick;
        self.licorice_mode = false;
        self.render_panel.radius_scale = 0.85;
        self.bond_radius = 0.30;
        self.outline_strength = 0.0;
        self.specular_strength = 0.52;
        self.ambient_ao = 0.54;
        self.fog_density = 0.0;
        self.ssao_enabled = true;
        self.camera.projection = molnova_render::camera::ProjectionMode::Orthographic;
        self.pending_upload = true;
    }

    /// 预设 1：Nature / JACS 论文白底插画（Goodsell 描边 + 马卡龙 + 正交投影 + 球棍）
    pub fn apply_preset_nature_paper(&mut self) {
        self.dark_mode = false;
        self.backdrop = crate::theme::BackdropPreset::PaperWhite;
        self.shading_style = molnova_render::renderer::ShadingStyle::PublicationToon;
        self.color_palette = molnova_render::colors::ColorPalette::PastelGoodsell;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::BallStick;
        self.display_mode = DisplayMode::BallAndStick;
        self.licorice_mode = false;
        self.render_panel.radius_scale = 1.05;
        self.bond_radius = 0.17;
        self.outline_strength = 0.72;
        self.specular_strength = 0.25;
        self.ambient_ao = 0.26;
        self.fog_density = 0.15;
        self.camera.projection = molnova_render::camera::ProjectionMode::Orthographic;
        self.pending_upload = true;
    }

    /// 预设 2：ChimeraX 柔光甘草棒（丝滑等径棍棒 + 柔和瓷器阴影 + 轻度描边与深度雾）
    pub fn apply_preset_chimerax_soft(&mut self) {
        self.dark_mode = true;
        self.backdrop = crate::theme::BackdropPreset::Obsidian;
        self.shading_style = molnova_render::renderer::ShadingStyle::SoftClay;
        self.color_palette = molnova_render::colors::ColorPalette::StudioCpk;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::BallStick;
        self.display_mode = DisplayMode::BallAndStick;
        self.licorice_mode = true;
        self.bond_radius = 0.22;
        self.outline_strength = 0.30;
        self.specular_strength = 0.30;
        self.ambient_ao = 0.28;
        self.fog_density = 0.25;
        self.pending_upload = true;
    }

    /// 预设 3：高光暗夜期刊封面（PyMOL 青绿碳 + 琉璃双高光 + 深空蓝背景 + 深度雾）
    pub fn apply_preset_glossy_cover(&mut self) {
        self.dark_mode = true;
        self.backdrop = crate::theme::BackdropPreset::Midnight;
        self.shading_style = molnova_render::renderer::ShadingStyle::GlossyMetallic;
        self.color_palette = molnova_render::colors::ColorPalette::PymolTeal;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::BallStick;
        self.display_mode = DisplayMode::BallAndStick;
        self.licorice_mode = false;
        self.render_panel.radius_scale = 1.0;
        self.bond_radius = 0.15;
        self.outline_strength = 0.0;
        self.specular_strength = 1.15;
        self.ambient_ao = 0.20;
        self.fog_density = 0.30;
        self.camera.projection = molnova_render::camera::ProjectionMode::Perspective;
        self.pending_upload = true;
    }

    /// 预设 4：OSC 给受体相分离形态分析（珊瑚橙 Donor vs 电光青 Acceptor + 范德华 + 晶胞框）
    pub fn apply_preset_osc_morphology(&mut self) {
        self.dark_mode = true;
        self.backdrop = crate::theme::BackdropPreset::Obsidian;
        self.shading_style = molnova_render::renderer::ShadingStyle::SoftClay;
        self.color_palette = molnova_render::colors::ColorPalette::OscDonorAcceptor;
        self.render_panel.representation = molnova_render::renderer::RepresentationMode::Vdw;
        self.display_mode = DisplayMode::Vdw;
        self.licorice_mode = false;
        self.render_panel.radius_scale = 0.95;
        self.outline_strength = 0.18;
        self.specular_strength = 0.28;
        self.ambient_ao = 0.26;
        self.fog_density = 0.35;
        self.show_unit_cell = true;
        self.pending_upload = true;
    }

    /// 切换或关闭分子时统一清零一切单分子衍生状态，防止跨分子残影（保留全局主题/字体/Multiwfn路径偏好）
    pub fn reset_per_molecule_state(&mut self, keep_qc_volume: bool) {
        self.selected_atom = None;
        self.selection.clear();
        self.selection_panel.hidden_atoms.clear();
        self.soft_deleted_atoms.clear();
        self.pending_delete_confirmation = None;
        self.measurement_panel.pending_atoms.clear();
        self.measurement_panel.records.clear();
        self.measurement_panel.last_error = None;
        self.trajectory = None;
        self.cached_bbox = None;
        // Clear per-molecule analysis workbench reports
        self.analysis.trajectory_path = None;
        self.analysis.rmsd_report = None;
        self.analysis.rmsf_report = None;
        self.analysis.md_error = None;
        self.analysis.dimer_results.clear();
        self.analysis.active_dimer_index = None;
        self.analysis.dimer_status = None;
        self.analysis.rdf_report = None;
        self.analysis.rdf_error = None;
        // Clear per-molecule Analysis Studio overlays & results
        self.analysis_studio.osc_report = None;
        self.analysis_studio.active_osc_dimer_idx = None;
        self.analysis_studio.osc_error = None;
        self.analysis_studio.rg_report = None;
        self.analysis_studio.msd_report = None;
        self.analysis_studio.geom_report = None;
        self.analysis_studio.noncovalent_report = None;
        self.analysis_studio.density_report = None;
        self.analysis_studio.rdf_cn_report = None;
        self.analysis_studio.esp_stats = None;
        self.analysis_studio.rdg_scatter.clear();
        self.analysis_studio.rdg_brush = None;
        self.analysis_studio.rdg_drag_anchor = None;
        self.analysis_studio.slice_2d = None;
        self.analysis_studio.qc_analysis_error = None;
        // Clear explorer transient state
        self.explorer.micro_env = None;
        self.explorer.sonar_active = false;
        self.explorer.toy_sandbox_enabled = false;
        self.explorer.pbc_ghost_count = 0;
        if !keep_qc_volume {
            self.qc_studio.reset_per_molecule_grids();
            self.pending_volume_rebuild = true;
        }
    }

    /// 加载内置咖啡因 3D 示例分子（一键体验球棍/范德华/拾取/测量）
    pub fn load_sample_caffeine(&mut self) {
        if let Some(job) = self.active_job.take() {
            job.cancel();
        }
        self.load_generation = self.load_generation.wrapping_add(1);
        let mol = crate::native_dialog::build_sample_caffeine();
        if let Some((min_b, max_b)) = mol.bounding_box() {
            self.camera.fit_bounds(
                [min_b[0] as f32, min_b[1] as f32, min_b[2] as f32],
                [max_b[0] as f32, max_b[1] as f32, max_b[2] as f32],
            );
        }
        self.secondary_structure = Some(molnova_science::secondary_structure::assign_secondary_structure(&mol));
        self.active_scene = Some(Arc::new(mol));
        self.load_status = LoadStatus::Ready;
        self.reset_per_molecule_state(false);
        self.error_dialog = None;
        self.status_toast = Some(if self.i18n.locale == Locale::ZhCn {
            "已加载内置示例分子：咖啡因 (C8H10N4O2, 24 原子, 25 化学键)".to_string()
        } else {
            "Loaded sample molecule: Caffeine (C8H10N4O2, 24 atoms, 25 bonds)".to_string()
        });
        self.pending_upload = true;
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

    /// 应用当前轨迹帧坐标到权威 active_scene
    pub fn apply_trajectory_frame(&mut self) {
        if let Some(traj) = &self.trajectory
            && let Some(frame) = traj.current_frame()
            && let Some(scene) = &mut self.active_scene
        {
            let mol = Arc::make_mut(scene);
            let atom_count = mol.atoms.len().min(frame.positions.len());
            for i in 0..atom_count {
                mol.atoms.positions[i * 3] = frame.positions[i][0] as f64;
                mol.atoms.positions[i * 3 + 1] = frame.positions[i][1] as f64;
                mol.atoms.positions[i * 3 + 2] = frame.positions[i][2] as f64;
            }
            if let Some(cell) = frame.cell {
                mol.cell = Some(cell);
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

    /// 将当前 3D 场景、相机、多图层与双 Cube 等值面状态序列化为标准 `molnova.scene.v1` JSON
    pub fn generate_scene_v1_json(&self) -> String {
        use crate::layers::LayerDrawMode;
        use crate::qc_studio::QcSurfaceMode;
        use crate::scene_contract::{
            MolNovaSceneV1, SCENE_SCHEMA_V1, ScalarRangeUnit, SceneCameraSpec, SceneInputs,
            SceneLayerSpec, SceneLighting, SceneOverlays, VolumetricModeSpec,
            VolumetricSurfaceSpec,
        };
        use molnova_render::camera::ProjectionMode;
        use molnova_render::volume::SurfaceColorMap;

        let rel_name = |p: &Path| -> String {
            p.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("structure.pdb")
                .to_string()
        };

        let mut cubes = Vec::new();
        if self.qc_studio.enabled {
            for slot in self.qc_studio.snapshot_slots() {
                if !slot.enabled {
                    continue;
                }
                let Some(ref sp) = slot.surface_cube_path else {
                    continue;
                };
                let mode = match slot.mode {
                    QcSurfaceMode::DualLobeOrbital => VolumetricModeSpec::DualLobeOrbital,
                    QcSurfaceMode::EspMappedSurface | QcSurfaceMode::RdgWeakInteraction => {
                        VolumetricModeSpec::MappedSurface
                    }
                    QcSurfaceMode::SingleIsosurface => VolumetricModeSpec::SingleIsosurface,
                };
                let cmap = match slot.colormap {
                    SurfaceColorMap::BwrEsp => "bwr",
                    SurfaceColorMap::RwbEsp => "rwb",
                    SurfaceColorMap::BgrRdg => "bgr",
                    SurfaceColorMap::Viridis => "viridis",
                };
                cubes.push(VolumetricSurfaceSpec {
                    label: Some(slot.label),
                    path: rel_name(sp),
                    color_cube: slot.color_cube_path.as_deref().map(rel_name),
                    mode,
                    isovalue: slot.isovalue,
                    colormap: cmap.to_string(),
                    range: Some([slot.color_min_au, slot.color_max_au]),
                    range_unit: ScalarRangeUnit::Au,
                    lobe_colors: Some([
                        format!(
                            "#{:02X}{:02X}{:02X}",
                            slot.pos_lobe_rgb[0], slot.pos_lobe_rgb[1], slot.pos_lobe_rgb[2]
                        ),
                        format!(
                            "#{:02X}{:02X}{:02X}",
                            slot.neg_lobe_rgb[0], slot.neg_lobe_rgb[1], slot.neg_lobe_rgb[2]
                        ),
                    ]),
                    solid_color: Some(format!(
                        "#{:02X}{:02X}{:02X}",
                        slot.solid_rgb[0], slot.solid_rgb[1], slot.solid_rgb[2]
                    )),
                    material: Some("edgy_glass".to_string()),
                    opacity: slot.opacity,
                    import_atoms_if_no_structure: true,
                });
            }
        }

        let layers: Vec<SceneLayerSpec> = self
            .layers
            .iter()
            .map(|l| {
                let st = match l.draw_mode {
                    LayerDrawMode::BallStick => "cpk_ball_stick",
                    LayerDrawMode::Licorice => "licorice",
                    LayerDrawMode::Hyperball => "hyperball",
                    LayerDrawMode::Spacefill => "spacefill",
                    LayerDrawMode::Wireframe => "wireframe",
                    LayerDrawMode::Points => "points",
                    LayerDrawMode::Cartoon => "cartoon",
                };
                let cm = if l.use_custom_color { "uniform" } else { "element" };
                let hex = format!(
                    "#{:02X}{:02X}{:02X}",
                    l.custom_rgb[0], l.custom_rgb[1], l.custom_rgb[2]
                );
                SceneLayerSpec {
                    name: Some(l.name.clone()),
                    selection: l.selection_expr.clone(),
                    style: st.to_string(),
                    color_mode: cm.to_string(),
                    color: if l.use_custom_color { Some(hex) } else { None },
                    ball_scale: Some(l.atom_scale),
                    bond_radius: Some(l.bond_radius),
                    radius_ang: None,
                    material: Some("ao_chalky".to_string()),
                    opacity: l.opacity,
                    enabled: l.enabled,
                }
            })
            .collect();

        let bg = if self.export_transparent_bg || self.export_studio.transparent_bg {
            "transparent".to_string()
        } else if self.use_custom_bg {
            format!(
                "#{:02X}{:02X}{:02X}",
                self.custom_bg_rgb[0], self.custom_bg_rgb[1], self.custom_bg_rgb[2]
            )
        } else if self.dark_mode {
            "dark".to_string()
        } else {
            "white".to_string()
        };

        let proj = match self.camera.projection {
            ProjectionMode::Orthographic => "orthographic",
            ProjectionMode::Perspective => "perspective",
        };

        let scene = MolNovaSceneV1 {
            schema: SCENE_SCHEMA_V1.to_string(),
            style_contract: Some("ecofig.style.v1".to_string()),
            generator: Some(format!("molnova {}", env!("CARGO_PKG_VERSION"))),
            title: Some(self.molecule_name().to_string()),
            preset: Some("journal-glossy-cpk".to_string()),
            background: bg,
            projection: proj.to_string(),
            resolution: [
                self.export_studio.img_width.max(640),
                self.export_studio.img_height.max(360),
            ],
            dpi: self.export_studio.img_dpi.clamp(72, 2400),
            lighting: SceneLighting {
                style: match self.shading_style {
                    molnova_render::renderer::ShadingStyle::AoChalky => "ao-chalky".to_string(),
                    molnova_render::renderer::ShadingStyle::SoftClay => "soft-clay".to_string(),
                    molnova_render::renderer::ShadingStyle::PublicationToon => "toon".to_string(),
                    molnova_render::renderer::ShadingStyle::FlatTechnical => "flat".to_string(),
                    molnova_render::renderer::ShadingStyle::GlossyMetallic => "glossy".to_string(),
                    _ => "ao-glossy-tachyon".to_string(),
                },
                ssao: self.ssao_enabled,
                ao_samples: 16,
                ao_ambient: self.ambient_ao,
                ao_direct: self.specular_strength,
                shadows: Some("soft".to_string()),
                key_light_azimuth_deg: Some(self.key_light_azimuth_deg),
                key_light_elevation_deg: Some(self.key_light_elevation_deg),
                ..SceneLighting::default()
            },
            camera: SceneCameraSpec {
                eye: Some([self.camera.eye.x, self.camera.eye.y, self.camera.eye.z]),
                target: Some([
                    self.camera.target.x,
                    self.camera.target.y,
                    self.camera.target.z,
                ]),
                up: Some([self.camera.up.x, self.camera.up.y, self.camera.up.z]),
                fov_y_deg: Some(self.fov_deg),
                rotate_xyz_deg: [0.0, 0.0, 0.0],
                zoom_scale: None,
                projection: None,
                background: None,
                dpi: None,
            },
            inputs: SceneInputs {
                structure: self.last_attempted_path.as_deref().map(rel_name),
                trajectory: None,
                frame: self
                    .trajectory
                    .as_ref()
                    .map(|t| t.current_index())
                    .unwrap_or(0),
                topology: None,
                volumetric_cubes: cubes,
            },
            layers,
            overlays: SceneOverlays {
                show_unit_cell: self.show_unit_cell,
                show_colorbar: self.qc_studio.show_colorbar_hud,
                show_scale_bar: self.qc_studio.show_scale_bar,
                colorbar_unit: Some("dual_kcal_ev".to_string()),
            },
            tcl_commands: Vec::new(),
        };

        serde_json::to_string_pretty(&scene).unwrap_or_else(|_| "{}".to_string())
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
