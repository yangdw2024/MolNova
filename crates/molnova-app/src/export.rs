//! Export — PNG 截图、选中原子 CSV 与科研报告导出
//!
//! 满足 F4-04 规范契约：
//! - `export_png`
//! - `export_selection_csv`
//! - `export_scientific_report`
//! - 严格路径与空选择校验，绝不创建空文件

use crate::panels::measurement::MeasurementRecord;
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use molnova_render::capture::capture_viewport_png;
use std::path::Path;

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

/// 导出当前选中原子为 CSV（F4-04 契约函数）
///
/// 0 选中或目录不存在时返回错误，绝不创建空文件
pub fn export_selection_csv(
    mol: &Molecule,
    selection: &SelectionSet,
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

    let sha = mol.source_sha256.as_deref().unwrap_or("unknown");
    let mut csv =
        String::from("atom_id,source_serial_raw,element,x_A,y_A,z_A,selected,source_sha256\n");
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
            "{},{},{},{:.6},{:.6},{:.6},true,{}\n",
            idx, serial, el, x, y, z, sha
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
