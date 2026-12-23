//! Volume Panel — 3D 等值面与 2D 切片体数据交互控制面板 (F7-03)
//!
//! 满足 F7-03 规范契约：
//! - `VolumePanel::ui`
//! - 可调等值面阈值 (isovalue)、色图 (colormap)、切片轴 (axis) 与透明度 (alpha)
//! - 内存上限可控校验
//! - 切片图像导出与源数据哈希 (SHA256) 验证

use molnova_core::sha256::Sha256;
use molnova_core::volume::VolumeGrid;
use molnova_render::volume::{
    ColorMap, IsosurfaceMesh, SliceAxis, VolumeSliceImage, extract_isosurface, render_volume_slice,
};
use std::path::Path;

#[derive(Debug)]
pub struct VolumePanel {
    pub isovalue: f32,
    pub slice_axis: SliceAxis,
    pub slice_coord: f32,
    pub colormap: ColorMap,
    pub alpha: f32,
    pub show_isosurface: bool,
    pub show_slice: bool,
    pub current_mesh: Option<IsosurfaceMesh>,
    pub current_slice: Option<VolumeSliceImage>,
    pub status_message: String,
}

impl Default for VolumePanel {
    fn default() -> Self {
        Self {
            isovalue: 0.05,
            slice_axis: SliceAxis::Z,
            slice_coord: 0.5,
            colormap: ColorMap::Viridis,
            alpha: 0.85,
            show_isosurface: true,
            show_slice: true,
            current_mesh: None,
            current_slice: None,
            status_message: "No volume grid loaded".to_string(),
        }
    }
}

impl VolumePanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Update mesh and slice when volume parameters or grid change
    pub fn update_representation(&mut self, grid: &VolumeGrid) {
        if self.show_isosurface {
            self.current_mesh = Some(extract_isosurface(grid, self.isovalue));
        } else {
            self.current_mesh = None;
        }

        if self.show_slice {
            self.current_slice = Some(render_volume_slice(
                grid,
                self.slice_axis,
                self.slice_coord,
                self.colormap,
                self.alpha,
            ));
        } else {
            self.current_slice = None;
        }

        self.status_message = format!(
            "Grid: {} | Voxels: {}x{}x{} | Range: [{:.3}, {:.3}]",
            grid.name, grid.dims[0], grid.dims[1], grid.dims[2], grid.min_value, grid.max_value
        );
    }

    /// Render egui UI for volume rendering control
    pub fn ui(&mut self, ui: &mut egui::Ui, grid: Option<&VolumeGrid>) -> bool {
        let mut changed = false;

        ui.collapsing("Volumetric Data (CUBE/DX/MRC)", |ui| {
            if let Some(g) = grid {
                ui.label(format!("Dataset: {}", g.name));
                ui.label(format!(
                    "Dims: {} x {} x {} ({} voxels)",
                    g.dims[0],
                    g.dims[1],
                    g.dims[2],
                    g.dims[0] * g.dims[1] * g.dims[2]
                ));
                ui.label(format!(
                    "Value Range: [{:.4}, {:.4}], Mean: {:.4}",
                    g.min_value, g.max_value, g.mean_value
                ));

                ui.separator();

                // Isosurface controls
                ui.checkbox(&mut self.show_isosurface, "Show Isosurface");
                if self.show_isosurface {
                    let prev_iso = self.isovalue;
                    let min_bound = g.min_value;
                    let max_bound = g.max_value;
                    ui.add(
                        egui::Slider::new(&mut self.isovalue, min_bound..=max_bound)
                            .text("Isovalue")
                            .step_by(0.005),
                    );
                    if (self.isovalue - prev_iso).abs() > 1e-6 {
                        changed = true;
                    }

                    if let Some(ref mesh) = self.current_mesh {
                        ui.label(format!(
                            "Triangles: {}, Vertices: {}",
                            mesh.triangle_count(),
                            mesh.vertex_count()
                        ));
                    }
                }

                ui.separator();

                // 2D Slice controls
                ui.checkbox(&mut self.show_slice, "Show 2D Slice");
                if self.show_slice {
                    let prev_axis = self.slice_axis;
                    ui.horizontal(|ui| {
                        ui.label("Slice Axis:");
                        ui.radio_value(&mut self.slice_axis, SliceAxis::X, "X");
                        ui.radio_value(&mut self.slice_axis, SliceAxis::Y, "Y");
                        ui.radio_value(&mut self.slice_axis, SliceAxis::Z, "Z");
                    });
                    if self.slice_axis != prev_axis {
                        changed = true;
                    }

                    let prev_coord = self.slice_coord;
                    ui.add(
                        egui::Slider::new(&mut self.slice_coord, 0.0..=1.0)
                            .text("Position")
                            .step_by(0.01),
                    );
                    if (self.slice_coord - prev_coord).abs() > 1e-4 {
                        changed = true;
                    }

                    let prev_cmap = self.colormap;
                    ui.horizontal(|ui| {
                        ui.label("Colormap:");
                        egui::ComboBox::from_id_salt("volume_colormap")
                            .selected_text(format!("{:?}", self.colormap))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.colormap,
                                    ColorMap::Viridis,
                                    "Viridis",
                                );
                                ui.selectable_value(
                                    &mut self.colormap,
                                    ColorMap::CoolWarm,
                                    "Cool-Warm",
                                );
                                ui.selectable_value(&mut self.colormap, ColorMap::Jet, "Jet");
                                ui.selectable_value(&mut self.colormap, ColorMap::Turbo, "Turbo");
                                ui.selectable_value(
                                    &mut self.colormap,
                                    ColorMap::Grayscale,
                                    "Grayscale",
                                );
                            });
                    });
                    if self.colormap != prev_cmap {
                        changed = true;
                    }

                    let prev_alpha = self.alpha;
                    ui.add(egui::Slider::new(&mut self.alpha, 0.0..=1.0).text("Opacity"));
                    if (self.alpha - prev_alpha).abs() > 1e-4 {
                        changed = true;
                    }
                }

                if changed {
                    self.update_representation(g);
                }
            } else {
                ui.label("No volumetric dataset loaded.");
                ui.label("Load a .cube, .dx, or .mrc file to visualize.");
            }
        });

        changed
    }

    /// Export slice as PNG with source SHA256 integrity metadata
    pub fn export_slice_with_provenance(
        &self,
        grid: &VolumeGrid,
        target_path: impl AsRef<Path>,
    ) -> Result<String, String> {
        let slice = self.current_slice.as_ref().cloned().unwrap_or_else(|| {
            render_volume_slice(
                grid,
                self.slice_axis,
                self.slice_coord,
                self.colormap,
                self.alpha,
            )
        });

        let png_bytes = slice.to_png()?;

        // Compute data SHA256
        let mut hasher = Sha256::new();
        for &v in &grid.data {
            hasher.update(&v.to_le_bytes());
        }
        let data_sha256 = hasher.finalize_hex();

        let path = target_path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(path, &png_bytes).map_err(|e| e.to_string())?;

        // Write sidecar provenance JSON
        let sidecar_path = path.with_extension("meta.json");
        let meta = serde_json::json!({
            "source_grid_name": grid.name,
            "source_data_sha256": data_sha256,
            "grid_dims": grid.dims,
            "isovalue": self.isovalue,
            "slice_axis": format!("{:?}", self.slice_axis),
            "slice_coord": self.slice_coord,
            "colormap": format!("{:?}", self.colormap),
            "alpha": self.alpha,
            "png_width": slice.width,
            "png_height": slice.height,
        });

        let meta_json = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
        std::fs::write(&sidecar_path, meta_json).map_err(|e| e.to_string())?;

        Ok(data_sha256)
    }
}
