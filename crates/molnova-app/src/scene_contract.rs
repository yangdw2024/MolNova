//! `molnova.scene.v1` — 跨仓库统一 3D 场景契约（兼容 GUI 首帧预加载与 Headless 600 DPI 出版批渲染）
//!
//! 100% 兼容上游四仓库方言：
//! - `DynaMol v1.17.0` (`--molnova-scene` / `dynamol.run_bundle.v1`)
//! - `WaveCraft v4.1+` (`opv_contracts.rs` 双 Cube ESP / IGMH / 轨道场景移交)
//! - `MolForge v0.12+` (`build_molnova_scene_v1`)
//! - `GROMACS-Studio v0.4+` (`gmx-mcp` `export_molnova_scene_bundle`)

use crate::layers::{LayerDrawMode, VisualLayer};
use crate::qc_studio::{QcSurfaceMode, load_cube_from_file};
use anyhow::{Context, Result, bail};
use molnova_core::molecule::Molecule;
use molnova_core::sha256::sha256_file;
use molnova_core::volume::VolumeGrid;
use molnova_render::camera::ProjectionMode;
use molnova_render::colors::ColorPalette;
use molnova_render::renderer::ShadingStyle;
use molnova_render::volume::{SurfaceColorMap, verify_dual_cube_overlap};
use molnova_science::{DmtjReader, GroTrajectory, Trajectory, TrajectoryCache, XtcReader};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const SCENE_SCHEMA_V1: &str = "molnova.scene.v1";
pub const MIN_SCENE_RESOLUTION_PX: u32 = 64;
pub const MAX_SCENE_RESOLUTION_PX: u32 = 8192;
pub const MAX_VOLUMETRIC_SURFACES: usize = 4;

fn default_resolution() -> [u32; 2] {
    [1920, 1080]
}

fn default_dpi() -> u32 {
    300
}

fn default_opacity() -> f32 {
    0.76
}

fn default_layer_opacity() -> f32 {
    1.0
}

fn default_true() -> bool {
    true
}

fn default_lighting_style() -> String {
    "ao-glossy-tachyon".to_string()
}

fn default_renderer() -> String {
    "raster".to_string()
}

fn default_ao_samples() -> u32 {
    16
}

fn default_ao_ambient() -> f32 {
    0.38
}

fn default_ao_direct() -> f32 {
    0.62
}

fn default_colormap_str() -> String {
    "bwr".to_string()
}

fn default_layer_style() -> String {
    "cpk_ball_stick".to_string()
}

fn default_color_mode() -> String {
    "element".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MolNovaSceneV1 {
    pub schema: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_contract: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default)]
    pub background: String,
    #[serde(default)]
    pub projection: String,
    #[serde(default = "default_resolution")]
    pub resolution: [u32; 2],
    #[serde(default = "default_dpi")]
    pub dpi: u32,
    #[serde(default)]
    pub lighting: SceneLighting,
    #[serde(default)]
    pub camera: SceneCameraSpec,
    #[serde(default)]
    pub inputs: SceneInputs,
    #[serde(default)]
    pub layers: Vec<SceneLayerSpec>,
    #[serde(default)]
    pub overlays: SceneOverlays,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tcl_commands: Vec<String>,
}

impl Default for MolNovaSceneV1 {
    fn default() -> Self {
        Self {
            schema: SCENE_SCHEMA_V1.to_string(),
            style_contract: Some("ecofig.style.v1".to_string()),
            generator: Some(format!("molnova {}", env!("CARGO_PKG_VERSION"))),
            title: None,
            preset: Some("journal-glossy-cpk".to_string()),
            background: "white".to_string(),
            projection: "orthographic".to_string(),
            resolution: default_resolution(),
            dpi: default_dpi(),
            lighting: SceneLighting::default(),
            camera: SceneCameraSpec::default(),
            inputs: SceneInputs::default(),
            layers: Vec::new(),
            overlays: SceneOverlays::default(),
            tcl_commands: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneLighting {
    #[serde(default = "default_lighting_style")]
    pub style: String,
    #[serde(default = "default_true")]
    pub ssao: bool,
    #[serde(default = "default_ao_samples")]
    pub ao_samples: u32,
    #[serde(default = "default_ao_ambient")]
    pub ao_ambient: f32,
    #[serde(default = "default_ao_direct")]
    pub ao_direct: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadows: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_light_azimuth_deg: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_light_elevation_deg: Option<f32>,
    /// 渲染引擎：`"raster"`（实时/SSAA 栅格化，默认）或 `"pathtrace"`（纯 WGSL Compute BVH 离线光追）
    #[serde(default = "default_renderer")]
    pub renderer: String,
    /// 路径追踪采样数（1..=256，默认 64）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spp: Option<u32>,
    /// 路径追踪漫反射弹射次数（1..=4，默认 2）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounces: Option<u32>,
    /// 路径追踪薄透镜景深光圈半径（Å，0.0 = 无景深）
    #[serde(default)]
    pub dof_aperture: f32,
}

impl SceneLighting {
    pub fn use_pathtracer(&self) -> bool {
        matches!(
            self.renderer.trim().to_ascii_lowercase().as_str(),
            "pathtrace" | "path_trace" | "path-trace" | "raytrace" | "ray_trace" | "tachyon"
        )
    }

    pub fn effective_spp(&self) -> u32 {
        self.spp.unwrap_or(64).clamp(1, 256)
    }

    pub fn effective_bounces(&self) -> u32 {
        self.bounces.unwrap_or(2).clamp(1, 4)
    }
}

impl Default for SceneLighting {
    fn default() -> Self {
        Self {
            style: default_lighting_style(),
            ssao: true,
            ao_samples: default_ao_samples(),
            ao_ambient: default_ao_ambient(),
            ao_direct: default_ao_direct(),
            shadows: Some("soft".to_string()),
            key_light_azimuth_deg: None,
            key_light_elevation_deg: None,
            renderer: default_renderer(),
            spp: None,
            bounces: None,
            dof_aperture: 0.0,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SceneCameraSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fov_y_deg: Option<f32>,
    #[serde(default)]
    pub rotate_xyz_deg: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom_scale: Option<f32>,
    // 兼容 DynaMol v1.17.0 在 camera 对象内冗余写入的 projection / background / dpi 字段
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dpi: Option<u32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SceneInputs {
    /// 主分子结构文件（若为空字符串或 `None`，自动从首个 `.cub` 提取内置原子）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trajectory: Option<String>,
    #[serde(default)]
    pub frame: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topology: Option<String>,
    #[serde(default)]
    pub volumetric_cubes: Vec<VolumetricSurfaceSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SceneOverlays {
    #[serde(default)]
    pub show_unit_cell: bool,
    #[serde(default)]
    pub show_colorbar: bool,
    #[serde(default)]
    pub show_scale_bar: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colorbar_unit: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VolumetricModeSpec {
    #[default]
    Auto,
    DualLobeOrbital,
    MappedSurface,
    SingleIsosurface,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScalarRangeUnit {
    #[default]
    Au,
    KcalMol,
    Ev,
}

impl ScalarRangeUnit {
    pub fn to_au(self, v: f32) -> f32 {
        match self {
            Self::Au => v,
            Self::KcalMol => v / 627.509_46,
            Self::Ev => v / 27.211_386,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VolumetricSurfaceSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(alias = "surface_cube")]
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_cube: Option<String>,
    #[serde(default)]
    pub mode: VolumetricModeSpec,
    pub isovalue: f32,
    #[serde(default = "default_colormap_str")]
    pub colormap: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[f32; 2]>,
    #[serde(default)]
    pub range_unit: ScalarRangeUnit,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lobe_colors: Option<[String; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solid_color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default = "default_true")]
    pub import_atoms_if_no_structure: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneLayerSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub selection: String,
    #[serde(default = "default_layer_style")]
    pub style: String,
    #[serde(default = "default_color_mode")]
    pub color_mode: String,
    /// 兼容 `DynaMol`/`GROMACS-Studio` 的 `"color"` 与 `WaveCraft`/`MolForge` 的 `"accent_color"`
    #[serde(default, alias = "accent_color", skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, alias = "atom_scale", skip_serializing_if = "Option::is_none")]
    pub ball_scale: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bond_radius: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius_ang: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    #[serde(default = "default_layer_opacity")]
    pub opacity: f32,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

/// 解析后的背景设置
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedBackground {
    Transparent,
    SolidRgb([u8; 3]),
}

/// 单个已完成解析与双网格空间重叠校验的体数据表面
#[derive(Debug, Clone)]
pub struct LoadedVolumeEntry {
    pub spec: VolumetricSurfaceSpec,
    pub resolved_surface_path: PathBuf,
    pub resolved_color_path: Option<PathBuf>,
    pub qc_mode: QcSurfaceMode,
    pub colormap: SurfaceColorMap,
    pub range_au: [f32; 2],
    pub pos_lobe_rgb: [u8; 3],
    pub neg_lobe_rgb: [u8; 3],
    pub solid_rgb: [u8; 3],
    pub opacity: f32,
    pub surface_grid: VolumeGrid,
    pub color_grid: Option<VolumeGrid>,
    pub overlap_ratio: Option<f64>,
}

/// 已完成安全边界校验与 CPU 数据加载的完整场景包（同时驱动 GUI 首帧预加载与 Headless 600 DPI 导出）
pub struct PreparedSceneBundle {
    pub spec: MolNovaSceneV1,
    pub base_dir: PathBuf,
    pub molecule: Molecule,
    pub source_path: Option<PathBuf>,
    pub source_sha256: Option<String>,
    pub trajectory_cache: Option<TrajectoryCache>,
    pub trajectory_meta: Option<Value>,
    pub loaded_volumes: Vec<LoadedVolumeEntry>,
    pub resolved_layers: Vec<VisualLayer>,
    pub background: ResolvedBackground,
    pub projection: ProjectionMode,
    pub shading_style: ShadingStyle,
    pub ssao_enabled: bool,
    pub ambient_ao: f32,
    pub specular_strength: f32,
}

pub fn parse_hex_rgb(s: &str) -> Result<[u8; 3]> {
    let trimmed = s.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("invalid hex RGB color '{s}' (expected '#RRGGBB')");
    }
    let r = u8::from_str_radix(&hex[0..2], 16)?;
    let g = u8::from_str_radix(&hex[2..4], 16)?;
    let b = u8::from_str_radix(&hex[4..6], 16)?;
    Ok([r, g, b])
}

pub fn parse_background(raw: &str) -> Result<ResolvedBackground> {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("white") || s.eq_ignore_ascii_case("light") {
        return Ok(ResolvedBackground::SolidRgb([255, 255, 255]));
    }
    if s.eq_ignore_ascii_case("transparent") || s.eq_ignore_ascii_case("alpha") {
        return Ok(ResolvedBackground::Transparent);
    }
    if s.eq_ignore_ascii_case("dark") || s.eq_ignore_ascii_case("black") {
        return Ok(ResolvedBackground::SolidRgb([15, 18, 26]));
    }
    if s.starts_with('#') {
        return Ok(ResolvedBackground::SolidRgb(parse_hex_rgb(s)?));
    }
    bail!("unsupported background '{raw}' (expected 'white', 'transparent', 'dark', or '#RRGGBB')")
}

pub fn parse_projection(raw: &str) -> Result<ProjectionMode> {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "" | "orthographic" | "ortho" => Ok(ProjectionMode::Orthographic),
        "perspective" | "persp" => Ok(ProjectionMode::Perspective),
        _ => bail!("unsupported projection '{raw}' (expected 'orthographic' or 'perspective')"),
    }
}

pub fn parse_colormap(raw: &str) -> Result<SurfaceColorMap> {
    let s = raw.trim().to_ascii_lowercase();
    match s.as_str() {
        "" | "bwr" | "bwr_esp" | "esp" => Ok(SurfaceColorMap::BwrEsp),
        "rwb" | "rwb_esp" => Ok(SurfaceColorMap::RwbEsp),
        "bgr" | "bgr_rdg" | "rdg" | "nci" | "igmh" | "iri" => Ok(SurfaceColorMap::BgrRdg),
        "viridis" => Ok(SurfaceColorMap::Viridis),
        _ => bail!("unsupported volumetric colormap '{raw}' (expected bwr, rwb, bgr, or viridis)"),
    }
}

pub fn parse_shading_style(preset: Option<&str>, lighting_style: &str) -> ShadingStyle {
    let ls = lighting_style.trim().to_ascii_lowercase();
    if ls.contains("ao_chalky") || ls.contains("ao-chalky") || ls.contains("aochalky") || ls.contains("chalky") {
        return ShadingStyle::AoChalky;
    }
    if ls.contains("clay") {
        return ShadingStyle::SoftClay;
    }
    if ls.contains("toon") || ls.contains("goodsell") {
        return ShadingStyle::PublicationToon;
    }
    if ls.contains("flat") {
        return ShadingStyle::FlatTechnical;
    }
    if ls.contains("tachyon") {
        return ShadingStyle::AoChalky;
    }
    if ls.contains("glossy") {
        return ShadingStyle::GlossyMetallic;
    }
    if let Some(p) = preset {
        let pl = p.to_ascii_lowercase();
        if pl.contains("chalky") || pl.contains("tachyon") || pl.contains("igmh") {
            return ShadingStyle::AoChalky;
        }
        if pl.contains("clay") {
            return ShadingStyle::SoftClay;
        }
        if pl.contains("toon") {
            return ShadingStyle::PublicationToon;
        }
    }
    ShadingStyle::StudioPbr
}

/// 安全解析契约引用的文件路径：
/// - 严禁空字节、控制字符与 UNC 路径
/// - 当 `allow_external == false` 时，严禁任何绝对路径或越出 `base_dir` 的 `..` 父目录逃逸
///   （允许 `DynaMol` 同运行包内 `outputs/molnova_scene.json` 引用 `../frame.gro`，但若 `base_dir` 为包内子目录，
///   通过规范化校验禁止逃出 `scene_allowed_root` 或禁止任意深层 `../../..` 穿越系统目录）
pub fn resolve_contract_path(
    raw: &str,
    field_name: &str,
    base_dir: &Path,
    allow_external: bool,
) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        bail!("empty file path in '{field_name}'");
    }
    if trimmed.bytes().any(|b| b == 0 || b < 0x20) {
        bail!("control or NUL byte rejected in path '{field_name}'");
    }
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        bail!("UNC/network share paths are prohibited in '{field_name}': {trimmed}");
    }

    let has_win_drive = trimmed.as_bytes().get(1) == Some(&b':')
        && trimmed.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
    let slash_norm = if cfg!(windows) {
        trimmed.to_string()
    } else {
        trimmed.replace('\\', "/")
    };
    let p = Path::new(&slash_norm);
    let parent_hops = trimmed.split(['/', '\\']).filter(|seg| *seg == "..").count();

    if p.is_absolute() || has_win_drive {
        if !allow_external {
            bail!(
                "external absolute path '{trimmed}' in '{field_name}' rejected (pass --allow-external-paths to permit trusted local paths)"
            );
        }
        if parent_hops > 0 {
            bail!("parent traversal '..' rejected in absolute path '{trimmed}'");
        }
        return Ok(p.to_path_buf());
    }

    // 相对路径：默认禁止超过 1 层父目录跳转（兼容 DynaMol `outputs/molnova_scene.json` -> `../frame.gro`，
    // 同时彻底拦截 `../../../etc/passwd` 或 `..\\..\\Windows\\win.ini` 攻击）
    let max_hops = if allow_external { 4 } else { 1 };
    if parent_hops > max_hops {
        bail!(
            "path traversal rejected in '{field_name}': '{trimmed}' exceeds allowed parent hops ({parent_hops} > {max_hops})"
        );
    }

    let base_canon = std::fs::canonicalize(base_dir)
        .with_context(|| format!("failed to canonicalize scene base directory {}", base_dir.display()))?;
    let allowed_root = if !allow_external && parent_hops == 1 {
        // 允许 outputs/ 子目录向上回退 1 层到 run_bundle 根目录，但绝不允许退到磁盘根目录（如 C:\ / /）
        match base_canon.parent() {
            Some(parent) if parent.parent().is_some() => parent.to_path_buf(),
            _ => base_canon.clone(),
        }
    } else {
        base_canon.clone()
    };

    let joined = base_canon.join(p);
    let target_canon = std::fs::canonicalize(&joined)
        .with_context(|| format!("referenced file in '{field_name}' not found: {}", joined.display()))?;
    if !allow_external && !target_canon.starts_with(&allowed_root) {
        bail!(
            "security policy rejected path '{trimmed}' escaping allowed root '{}'",
            allowed_root.display()
        );
    }
    Ok(target_canon)
}

pub fn convert_layer_spec(idx: usize, spec: &SceneLayerSpec) -> Result<VisualLayer> {
    if !spec.opacity.is_finite() || !(0.0..=1.0).contains(&spec.opacity) {
        bail!("layer[{idx}] opacity must be in 0.0..=1.0, got {}", spec.opacity);
    }
    let draw_mode = match spec.style.trim().to_ascii_lowercase().as_str() {
        "cpk_ball_stick" | "ball_stick" | "ballstick" | "cpk" => LayerDrawMode::BallStick,
        "licorice" | "sticks" | "stick" => LayerDrawMode::Licorice,
        "hyperball" => LayerDrawMode::Hyperball,
        "spacefill" | "vdw" | "spheres" => LayerDrawMode::Spacefill,
        "wireframe" | "lines" | "line" => LayerDrawMode::Wireframe,
        "points" | "point" => LayerDrawMode::Points,
        "cartoon" | "newcartoon" | "ribbon" | "ribbons" => LayerDrawMode::Cartoon,
        other => bail!("layer[{idx}] unsupported style '{other}'"),
    };

    let cm = spec.color_mode.trim().to_ascii_lowercase();
    let (palette, use_custom_color, custom_rgb) = match cm.as_str() {
        "uniform" | "solid" | "custom" => {
            let rgb = match spec.color.as_deref() {
                Some(hex) => parse_hex_rgb(hex)?,
                None => [0, 114, 178], // Okabe-Ito Blue fallback
            };
            (ColorPalette::StudioCpk, true, rgb)
        }
        "element" | "cpk" | "studio_cpk" => (ColorPalette::StudioCpk, false, [56, 189, 248]),
        "element_okabe_ito" | "okabe_ito" | "osc" | "donor_acceptor" => {
            (ColorPalette::OscDonorAcceptor, false, [0, 114, 178])
        }
        "pastel" | "goodsell" => (ColorPalette::PastelGoodsell, false, [56, 189, 248]),
        "vesta" => (ColorPalette::VestaClassic, false, [56, 189, 248]),
        "chain" => (ColorPalette::Chain, false, [56, 189, 248]),
        "residue" => (ColorPalette::Residue, false, [56, 189, 248]),
        other => bail!("layer[{idx}] unsupported color_mode '{other}'"),
    };

    let bond_r = spec
        .bond_radius
        .or(spec.radius_ang)
        .unwrap_or(if draw_mode == LayerDrawMode::Licorice { 0.16 } else { 0.18 });
    let atom_s = spec.ball_scale.unwrap_or(if draw_mode == LayerDrawMode::BallStick {
        0.85
    } else {
        1.0
    });
    if !bond_r.is_finite() || bond_r <= 0.0 || bond_r > 5.0 {
        bail!("layer[{idx}] invalid bond_radius {bond_r}");
    }
    if !atom_s.is_finite() || atom_s <= 0.0 || atom_s > 5.0 {
        bail!("layer[{idx}] invalid ball_scale {atom_s}");
    }

    Ok(VisualLayer {
        name: spec
            .name
            .clone()
            .unwrap_or_else(|| format!("Layer {}", idx + 1)),
        enabled: spec.enabled,
        selection_expr: if spec.selection.trim().is_empty() {
            "all".to_string()
        } else {
            spec.selection.trim().to_string()
        },
        draw_mode,
        palette,
        use_custom_color,
        custom_rgb,
        atom_scale: atom_s,
        bond_radius: bond_r,
        opacity: spec.opacity.clamp(0.05, 1.0),
    })
}

fn validate_grid_all_finite(grid: &VolumeGrid, label: &str) -> Result<()> {
    if grid.data.is_empty() {
        bail!("Gaussian Cube '{label}' contains zero voxel values");
    }
    if !grid.min_value.is_finite() || !grid.max_value.is_finite() {
        bail!("Gaussian Cube '{label}' has non-finite min/max bounds");
    }
    for &v in &grid.data {
        if !v.is_finite() {
            bail!("Gaussian Cube '{label}' contains non-finite (NaN/Inf) voxel scalar value");
        }
    }
    Ok(())
}

impl PreparedSceneBundle {
    pub fn load_from_spec(
        mut spec: MolNovaSceneV1,
        base_dir: &Path,
        allow_external: bool,
    ) -> Result<Self> {
        if spec.schema.trim() != SCENE_SCHEMA_V1 {
            bail!(
                "unsupported scene schema '{}' (expected '{SCENE_SCHEMA_V1}')",
                spec.schema
            );
        }
        let [w, h] = spec.resolution;
        if !(MIN_SCENE_RESOLUTION_PX..=MAX_SCENE_RESOLUTION_PX).contains(&w)
            || !(MIN_SCENE_RESOLUTION_PX..=MAX_SCENE_RESOLUTION_PX).contains(&h)
        {
            bail!(
                "resolution [{w}, {h}] out of allowed range ({MIN_SCENE_RESOLUTION_PX}..={MAX_SCENE_RESOLUTION_PX})"
            );
        }
        if !(72..=2400).contains(&spec.dpi) {
            bail!("dpi {} out of allowed range (72..=2400)", spec.dpi);
        }
        if spec.inputs.volumetric_cubes.len() > MAX_VOLUMETRIC_SURFACES {
            bail!(
                "volumetric_cubes count {} exceeds safety limit ({MAX_VOLUMETRIC_SURFACES})",
                spec.inputs.volumetric_cubes.len()
            );
        }

        // 兼容 camera 内冗余字段回退
        if spec.background.trim().is_empty()
            && let Some(ref cbg) = spec.camera.background
        {
            spec.background = cbg.clone();
        }
        if spec.projection.trim().is_empty()
            && let Some(ref cproj) = spec.camera.projection
        {
            spec.projection = cproj.clone();
        }

        for &ang in &spec.camera.rotate_xyz_deg {
            if !ang.is_finite() {
                bail!("camera.rotate_xyz_deg contains non-finite angle");
            }
        }
        if let Some(z) = spec.camera.zoom_scale
            && (!z.is_finite() || z <= 0.02 || z > 50.0)
        {
            bail!("camera.zoom_scale {z} out of valid range (0.02..=50.0)");
        }
        for vec_opt in [spec.camera.eye, spec.camera.target, spec.camera.up] {
            if let Some(v) = vec_opt
                && !v.iter().all(|x| x.is_finite())
            {
                bail!("camera eye/target/up contains non-finite coordinate");
            }
        }

        let background = parse_background(&spec.background)?;
        let projection = parse_projection(&spec.projection)?;
        let shading_style = parse_shading_style(spec.preset.as_deref(), &spec.lighting.style);
        let ssao_enabled = spec.lighting.ssao;
        let ambient_ao = if spec.lighting.ao_ambient.is_finite() {
            spec.lighting.ao_ambient.clamp(0.10, 0.85)
        } else {
            bail!("lighting.ao_ambient must be finite");
        };
        let specular_strength = if spec.lighting.ao_direct.is_finite() {
            spec.lighting.ao_direct.clamp(0.10, 1.50)
        } else {
            bail!("lighting.ao_direct must be finite");
        };

        // 1. 先加载所有体积网格（若未指定 structure，可从首个 Cube 提取分子结构）
        let mut loaded_volumes = Vec::with_capacity(spec.inputs.volumetric_cubes.len());
        let mut fallback_cube_mol: Option<(Molecule, PathBuf)> = None;

        for (v_idx, v_spec) in spec.inputs.volumetric_cubes.iter().enumerate() {
            if !v_spec.isovalue.is_finite() || v_spec.isovalue.abs() < 1e-7 {
                bail!(
                    "volumetric_cubes[{v_idx}] isovalue must be finite and |iso| >= 1e-7, got {}",
                    v_spec.isovalue
                );
            }
            if !v_spec.opacity.is_finite() || !(0.05..=1.0).contains(&v_spec.opacity) {
                bail!(
                    "volumetric_cubes[{v_idx}] opacity must be in 0.05..=1.0, got {}",
                    v_spec.opacity
                );
            }

            let surf_path = resolve_contract_path(
                &v_spec.path,
                &format!("inputs.volumetric_cubes[{v_idx}].path"),
                base_dir,
                allow_external,
            )?;
            let (surf_cube, mol_opt) = load_cube_from_file(&surf_path)
                .map_err(|e| anyhow::anyhow!("volumetric_cubes[{v_idx}] surface cube error: {e}"))?;
            validate_grid_all_finite(&surf_cube.grid, &surf_path.display().to_string())?;

            if fallback_cube_mol.is_none()
                && v_spec.import_atoms_if_no_structure
                && let Some(m) = mol_opt
            {
                fallback_cube_mol = Some((m, surf_path.clone()));
            }

            let mut resolved_color_path = None;
            let mut color_grid_opt = None;
            let mut overlap_ratio = None;
            if let Some(ref cc_raw) = v_spec.color_cube
                && !cc_raw.trim().is_empty()
            {
                let cp = resolve_contract_path(
                    cc_raw,
                    &format!("inputs.volumetric_cubes[{v_idx}].color_cube"),
                    base_dir,
                    allow_external,
                )?;
                let (cc_data, _) = load_cube_from_file(&cp).map_err(|e| {
                    anyhow::anyhow!("volumetric_cubes[{v_idx}] color_cube error: {e}")
                })?;
                validate_grid_all_finite(&cc_data.grid, &cp.display().to_string())?;
                let ratio = verify_dual_cube_overlap(&surf_cube.grid, &cc_data.grid, 0.80)
                    .map_err(|e| anyhow::anyhow!("volumetric_cubes[{v_idx}] dual-cube mismatch: {e}"))?;
                overlap_ratio = Some(ratio);
                resolved_color_path = Some(cp);
                color_grid_opt = Some(cc_data.grid);
            }

            let cmap_lower = v_spec.colormap.trim().to_ascii_lowercase();
            let is_orbital_hint = cmap_lower == "orbital" || cmap_lower == "dual_lobe";
            let colormap = if is_orbital_hint {
                SurfaceColorMap::BwrEsp
            } else {
                parse_colormap(&v_spec.colormap)?
            };

            let qc_mode = match v_spec.mode {
                VolumetricModeSpec::DualLobeOrbital => QcSurfaceMode::DualLobeOrbital,
                VolumetricModeSpec::SingleIsosurface => QcSurfaceMode::SingleIsosurface,
                VolumetricModeSpec::MappedSurface => {
                    if colormap == SurfaceColorMap::BgrRdg {
                        QcSurfaceMode::RdgWeakInteraction
                    } else {
                        QcSurfaceMode::EspMappedSurface
                    }
                }
                VolumetricModeSpec::Auto => {
                    if color_grid_opt.is_some() {
                        if colormap == SurfaceColorMap::BgrRdg {
                            QcSurfaceMode::RdgWeakInteraction
                        } else {
                            QcSurfaceMode::EspMappedSurface
                        }
                    } else if is_orbital_hint || v_spec.lobe_colors.is_some() {
                        QcSurfaceMode::DualLobeOrbital
                    } else {
                        QcSurfaceMode::SingleIsosurface
                    }
                }
            };

            let default_span = if colormap == SurfaceColorMap::BgrRdg {
                [-0.05f32, 0.05f32]
            } else {
                [-0.03f32, 0.03f32]
            };
            let range_au = if let Some([r0, r1]) = v_spec.range {
                if !r0.is_finite() || !r1.is_finite() || r0 >= r1 {
                    bail!(
                        "volumetric_cubes[{v_idx}] invalid range [{r0}, {r1}] (require finite min < max)"
                    );
                }
                [v_spec.range_unit.to_au(r0), v_spec.range_unit.to_au(r1)]
            } else {
                default_span
            };

            let (pos_lobe_rgb, neg_lobe_rgb) = if let Some(ref pair) = v_spec.lobe_colors {
                (parse_hex_rgb(&pair[0])?, parse_hex_rgb(&pair[1])?)
            } else {
                ([224, 62, 62], [42, 118, 232])
            };
            let solid_rgb = if let Some(ref sc) = v_spec.solid_color {
                parse_hex_rgb(sc)?
            } else {
                [56, 189, 248]
            };

            loaded_volumes.push(LoadedVolumeEntry {
                spec: v_spec.clone(),
                resolved_surface_path: surf_path,
                resolved_color_path,
                qc_mode,
                colormap,
                range_au,
                pos_lobe_rgb,
                neg_lobe_rgb,
                solid_rgb,
                opacity: v_spec.opacity.clamp(0.08, 1.0),
                surface_grid: surf_cube.grid,
                color_grid: color_grid_opt,
                overlap_ratio,
            });
        }

        // 2. 加载主分子结构（或回退至首个 Cube 的分子骨架，或允许纯诊断空分子）
        let structure_non_empty = spec
            .inputs
            .structure
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let (mut molecule, source_path, source_sha256) = if let Some(s_raw) = structure_non_empty {
            let sp = resolve_contract_path(s_raw, "inputs.structure", base_dir, allow_external)?;
            let meta = std::fs::metadata(&sp)
                .with_context(|| format!("failed to stat structure file: {}", sp.display()))?;
            if !meta.is_file() || meta.len() == 0 {
                bail!(
                    "structure file is empty or not a regular file: {}",
                    sp.display()
                );
            }
            let sha = sha256_file(&sp)?;
            let ext = sp
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let mol = if matches!(ext.as_str(), "cub" | "cube") {
                let (c, m_opt) = load_cube_from_file(&sp)
                    .map_err(|e| anyhow::anyhow!("failed to load cube structure: {e}"))?;
                validate_grid_all_finite(&c.grid, &sp.display().to_string())?;
                if loaded_volumes.is_empty() {
                    loaded_volumes.push(LoadedVolumeEntry {
                        spec: VolumetricSurfaceSpec {
                            label: Some("Cube Orbital".to_string()),
                            path: s_raw.to_string(),
                            color_cube: None,
                            mode: VolumetricModeSpec::DualLobeOrbital,
                            isovalue: 0.02,
                            colormap: "bwr".to_string(),
                            range: Some([-0.03, 0.03]),
                            range_unit: ScalarRangeUnit::Au,
                            lobe_colors: None,
                            solid_color: None,
                            material: None,
                            opacity: 0.76,
                            import_atoms_if_no_structure: true,
                        },
                        resolved_surface_path: sp.clone(),
                        resolved_color_path: None,
                        qc_mode: QcSurfaceMode::DualLobeOrbital,
                        colormap: SurfaceColorMap::BwrEsp,
                        range_au: [-0.03, 0.03],
                        pos_lobe_rgb: [224, 62, 62],
                        neg_lobe_rgb: [42, 118, 232],
                        solid_rgb: [56, 189, 248],
                        opacity: 0.76,
                        surface_grid: c.grid,
                        color_grid: None,
                        overlap_ratio: None,
                    });
                }
                m_opt.unwrap_or_default()
            } else {
                let cancel = std::sync::atomic::AtomicBool::new(false);
                let (_fmt, mut imported) =
                    molnova_compat::import_molecule_cancellable(&sp, &cancel, &mut |_| {})
                        .map_err(|e| anyhow::anyhow!("{e}"))
                        .with_context(|| {
                            format!("failed to parse molecular file: {}", sp.display())
                        })?;
                if imported.source_sha256.is_none() {
                    imported.source_sha256 = Some(sha.clone());
                }
                imported
            };
            mol.validate()
                .with_context(|| "molecule validation failed")?;
            (mol, Some(sp), Some(sha))
        } else if let Some((mol, sp)) = fallback_cube_mol {
            mol.validate()
                .with_context(|| "cube-extracted molecule validation failed")?;
            let sha = sha256_file(&sp)?;
            (mol, Some(sp), Some(sha))
        } else {
            if spec.inputs.trajectory.is_some() {
                bail!("inputs.trajectory requires inputs.structure to specify molecular topology");
            }
            (Molecule::new(), None, None)
        };

        // 3. 可选：加载轨迹（原生支持 .xtc / .gro / DynaMol .dmtj v1 & v2）并定位到指定帧
        let mut trajectory_cache = None;
        let mut trajectory_meta = None;
        if let Some(t_raw) = spec
            .inputs
            .trajectory
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let tp = resolve_contract_path(t_raw, "inputs.trajectory", base_dir, allow_external)?;
            let ext = tp
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let source: Box<dyn Trajectory> = match ext.as_str() {
                "xtc" => Box::new(XtcReader::open(&tp).with_context(|| {
                    format!("failed to open XTC trajectory: {}", tp.display())
                })?),
                "gro" => Box::new(GroTrajectory::open(&tp).with_context(|| {
                    format!("failed to open GRO trajectory: {}", tp.display())
                })?),
                "dmtj" => Box::new(DmtjReader::open(&tp).with_context(|| {
                    format!("failed to open DynaMol DMTJ trajectory: {}", tp.display())
                })?),
                other => bail!(
                    "unsupported trajectory format '.{other}' (supported: .xtc, .dmtj, .gro)"
                ),
            };
            let total_frames = source.frame_count();
            let frame_idx = spec.inputs.frame;
            if total_frames == 0 || frame_idx >= total_frames {
                bail!(
                    "frame {frame_idx} out of range for trajectory (total frames: {total_frames})"
                );
            }
            let mut cache = TrajectoryCache::new(source, 32);
            let frame = cache
                .seek(frame_idx)
                .with_context(|| format!("failed to seek trajectory frame {frame_idx}"))?;

            let mol_atoms = molecule.atoms.len();
            if frame.positions.len() > mol_atoms {
                bail!(
                    "topology/trajectory atom-count mismatch: topology has {} atoms, trajectory frame {} has {} atoms",
                    mol_atoms,
                    frame_idx,
                    frame.positions.len()
                );
            }
            // 支持等粒子数标准帧，以及 DynaMol 溶剂蒸发变粒子数帧（前 N_frame 个存活原子更新坐标，其余蒸发原子自动隐藏）
            for (idx, pos) in frame.positions.iter().enumerate() {
                molecule.atoms.positions[idx * 3] = pos[0] as f64;
                molecule.atoms.positions[idx * 3 + 1] = pos[1] as f64;
                molecule.atoms.positions[idx * 3 + 2] = pos[2] as f64;
            }
            if frame.positions.len() < mol_atoms {
                let words = mol_atoms.div_ceil(64);
                if molecule.atoms.hidden.len() < words {
                    molecule.atoms.hidden.resize(words, 0);
                }
                for evaporated_idx in frame.positions.len()..mol_atoms {
                    molecule.atoms.hidden[evaporated_idx / 64] |= 1u64 << (evaporated_idx % 64);
                }
            }
            if let Some(c) = frame.cell {
                molecule.cell = Some(c);
            }

            trajectory_meta = Some(json!({
                "file": tp.display().to_string(),
                "format": ext,
                "frame_count": total_frames,
                "active_frame": frame_idx,
                "active_atoms": frame.positions.len(),
                "time_ps": frame.time_ps,
            }));
            trajectory_cache = Some(cache);
        }

        // 4. 解析多图层配置（若为空，自动注入一套默认 CPK 球棍图层，确保无头与 GUI 均有完整化学键）
        let mut resolved_layers = Vec::with_capacity(spec.layers.len().max(1));
        if spec.layers.is_empty() {
            resolved_layers.push(VisualLayer {
                name: "Main Structure".to_string(),
                enabled: true,
                selection_expr: "all".to_string(),
                draw_mode: LayerDrawMode::BallStick,
                palette: ColorPalette::StudioCpk,
                use_custom_color: false,
                custom_rgb: [56, 189, 248],
                atom_scale: 0.85,
                bond_radius: 0.18,
                opacity: 1.0,
            });
        } else {
            for (idx, l_spec) in spec.layers.iter().enumerate() {
                resolved_layers.push(convert_layer_spec(idx, l_spec)?);
            }
        }

        Ok(Self {
            spec,
            base_dir: base_dir.to_path_buf(),
            molecule,
            source_path,
            source_sha256,
            trajectory_cache,
            trajectory_meta,
            loaded_volumes,
            resolved_layers,
            background,
            projection,
            shading_style,
            ssao_enabled,
            ambient_ao,
            specular_strength,
        })
    }
}

/// 返回生态能力自描述清单（`--capabilities-json`）
pub fn capabilities_manifest_json() -> Value {
    json!({
        "product": "MolNova",
        "version": env!("CARGO_PKG_VERSION"),
        "schemas": [SCENE_SCHEMA_V1],
        "style_contracts": ["ecofig.style.v1"],
        "structure_formats": ["pdb", "gro", "cif", "mmcif", "xyz", "mol", "sdf", "mol2", "pqr", "poscar", "cub", "cube"],
        "trajectory_formats": ["xtc", "dmtj", "gro"],
        "volume_formats": ["cub", "cube"],
        "dual_cube_mapping": true,
        "colormaps": ["bwr", "rwb", "bgr", "viridis"],
        "export_image_formats": ["png", "tiff"],
        "png_phys_dpi": true,
        "transparent_ssao": true,
        "wboit_translucency": true,
        "offscreen_ssaa_2x": true,
        "wgsl_compute_pathtracer": true,
        "parallel_marching_cubes": true,
        "builtin_mcp_stdio": true,
        "molviewspec_mvsj_import": true,
        "vmd_tcl_safe_control_flow": true,
        "shading_styles": [
            "studio_pbr",
            "soft_clay",
            "publication_toon",
            "glossy_metallic",
            "flat_technical",
            "rim_glow",
            "ao_chalky"
        ],
        "embedded_publication_overlays": true,
        "cartoon_layers": true,
        "gui_scene_preload": true,
        "headless_batch_render": true
    })
}
