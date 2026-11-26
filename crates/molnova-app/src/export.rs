//! Export — 独立离屏 PNG、可配置精度/BOM CSV、相机 JSON 与科研报告导出（F4-04 / P3-13 契约）
//!
//! - `export_png` / `export_png_offscreen`: 离屏渲染导出（透明/不透明背景、记录分辨率与 LOD、超限提示分块）
//! - `export_selection_csv` / `export_selection_csv_with_options`: 显式精度、中英文字段、Windows Excel UTF-8 BOM 策略
//! - `export_camera_json`: 导出含分辨率与 LOD 模式的可序列化相机 JSON
//! - `export_scientific_report`: 科研摘要导出
//! - 严格路径与空选择校验，绝不创建空文件

use crate::panels::measurement::MeasurementRecord;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use molnova_render::camera::{Camera, CameraBookmark};
use molnova_render::capture::{
    BackgroundMode, OffscreenExportMetadata, capture_scene_offscreen_png, capture_viewport_png,
};
use molnova_render::context::RenderContext;
use molnova_render::renderer::SceneRenderer;
use molnova_render::upload::GpuScene;
use std::path::Path;

/// CSV UTF-8 BOM 编码策略（Windows Excel 打开中文列名时建议选择 `Utf8WithExcelBom`）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CsvBomPolicy {
    #[default]
    Utf8NoBom,
    Utf8WithExcelBom,
}

/// CSV 列头语言
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CsvHeaderLang {
    #[default]
    English,
    Chinese,
}

/// 导出当前真实 Viewport 纹理为 PNG（F4-04 契约函数）
pub fn export_png(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    out_path: &Path,
) -> Result<(), String> {
    capture_viewport_png(device, queue, texture, width, height, out_path).map_err(|e| e.to_string())
}

/// 离屏渲染并导出静态 PNG（P3-13 契约：支持透明/不透明背景、记录 LOD 模式并校检 GPU 纹理上限）
#[allow(clippy::too_many_arguments)]
pub fn export_png_offscreen(
    ctx: &RenderContext,
    renderer: &mut SceneRenderer,
    scene: &GpuScene,
    width: u32,
    height: u32,
    background: BackgroundMode,
    lod_mode: &str,
    out_path: &Path,
) -> Result<OffscreenExportMetadata, String> {
    capture_scene_offscreen_png(
        ctx, renderer, scene, width, height, background, lod_mode, out_path,
    )
    .map_err(|e| e.to_string())
}

/// 导出当前选中原子为 CSV（F4-04 契约函数，默认 6 位小数、无 BOM 英文列头）
pub fn export_selection_csv(
    mol: &Molecule,
    selection: &SelectionSet,
    out_path: &Path,
) -> Result<usize, String> {
    export_selection_csv_with_options(
        mol,
        selection,
        6,
        CsvBomPolicy::Utf8NoBom,
        CsvHeaderLang::English,
        out_path,
    )
}

/// 导出选中原子为 CSV（P3-13 契约：支持自定义小数精度、Windows Excel UTF-8 BOM 与中英文列头）
///
/// 0 选中或目录不存在时返回错误，绝不创建空文件。
pub fn export_selection_csv_with_options(
    mol: &Molecule,
    selection: &SelectionSet,
    precision: usize,
    bom_policy: CsvBomPolicy,
    header_lang: CsvHeaderLang,
    out_path: &Path,
) -> Result<usize, String> {
    if selection.is_empty() {
        return Err("No atoms selected; refusing to export empty CSV".to_string());
    }
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.exists()
    {
        return Err(format!(
            "Target directory does not exist: {}",
            parent.display()
        ));
    }

    let prec = precision.min(12);
    let sha = mol.source_sha256.as_deref().unwrap_or("unknown");
    let header = match header_lang {
        CsvHeaderLang::English => {
            "atom_id,source_serial_raw,element,x_A,y_A,z_A,selected,source_sha256\n"
        }
        CsvHeaderLang::Chinese => {
            "原子ID(atom_id),原始序号(source_serial),元素(element),X坐标(Å),Y坐标(Å),Z坐标(Å),选中(selected),来源哈希(source_sha256)\n"
        }
    };

    let mut csv = String::new();
    if bom_policy == CsvBomPolicy::Utf8WithExcelBom {
        csv.push('\u{FEFF}');
    }
    csv.push_str(header);

    let mut written = 0usize;
    for id in selection.iter() {
        let idx = id.0 as usize;
        if idx >= mol.atoms.len() {
            continue;
        }
        let p = idx * 3;
        let x = mol.atoms.positions[p];
        let y = mol.atoms.positions[p + 1];
        let z = mol.atoms.positions[p + 2];
        let el = mol.atoms.elements[idx].element().symbol;
        let serial = mol
            .source_serials
            .get(idx)
            .map(|b| String::from_utf8_lossy(b).trim().to_string())
            .unwrap_or_default();

        csv.push_str(&format!(
            "{},{},{},{:.prec$},{:.prec$},{:.prec$},true,{}\n",
            idx,
            serial,
            el,
            x,
            y,
            z,
            sha,
            prec = prec
        ));
        written += 1;
    }

    if written == 0 {
        return Err("No valid selected atoms to export".to_string());
    }

    std::fs::write(out_path, csv.as_bytes())
        .map_err(|e| format!("Failed to write CSV '{}': {e}", out_path.display()))?;
    Ok(written)
}

/// 导出当前相机参数与视口/LOD 元数据为 JSON 文件（P3-13 契约函数）
pub fn export_camera_json(
    camera: &Camera,
    viewport_size: (u32, u32),
    lod_mode: &str,
    out_path: &Path,
) -> Result<CameraBookmark, String> {
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.exists()
    {
        return Err(format!(
            "Target directory does not exist: {}",
            parent.display()
        ));
    }
    let bookmark = camera.to_bookmark("exported_camera");
    let payload = serde_json::json!({
        "schema_version": 1,
        "resolution": [viewport_size.0, viewport_size.1],
        "lod_mode": lod_mode,
        "camera": bookmark,
    });
    let text = serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())?;
    std::fs::write(out_path, text.as_bytes())
        .map_err(|e| format!("Failed to write camera JSON '{}': {e}", out_path.display()))?;
    Ok(bookmark)
}

/// 导出科研分析报告（F4-04 契约函数）
pub fn export_scientific_report(
    mol: &Molecule,
    selection: &SelectionSet,
    measurements: &[MeasurementRecord],
    out_path: &Path,
) -> Result<(), String> {
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.exists()
    {
        return Err(format!(
            "Target directory does not exist: {}",
            parent.display()
        ));
    }

    let sha = mol.source_sha256.as_deref().unwrap_or("unknown");
    let mut report = format!(
        "# MolNova Scientific Report\n\n\
         - **Molecule**: {}\n\
         - **Atom Count**: {}\n\
         - **Source SHA-256**: {}\n\
         - **Selected Atoms**: {}\n\n\
         ## Measurements\n",
        mol.name,
        mol.atoms.len(),
        sha,
        selection.len()
    );

    if measurements.is_empty() {
        report.push_str("- None\n");
    } else {
        for (i, m) in measurements.iter().enumerate() {
            report.push_str(&format!(
                "- #{}: {} {:?} = {:.6} {} (PBC={})\n",
                i + 1,
                m.kind.label(),
                m.atom_ids,
                m.value,
                m.unit,
                m.use_pbc
            ));
        }
    }

    std::fs::write(out_path, report.as_bytes())
        .map_err(|e| format!("Failed to write report '{}': {e}", out_path.display()))
}
