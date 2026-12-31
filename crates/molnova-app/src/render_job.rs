//! Canonical unified headless/publication render job kernel (`molnova_app::render_job`).
//!
//! Single source of truth shared by CLI (`molnova render` / `--render-out`),
//! built-in MCP server (`render_scene_v1`), and future progressive viewport exports:
//! - Volumetric multi-slot mesh assembly (`build_cpu_volume_from_entries`)
//! - VESTA-style RGB unit-cell cylinders for path-traced crystal renders
//! - Tight 8-corner view-aligned publication framing (union of molecule + volume + cell + colorbar margin)
//! - Raster (SSAA + WBOIT + Post-SSAO) & WGSL `@compute` BVH path-tracer execution
//! - Publication overlays (`ab_glyph` dual-unit colorbar & scale bar) + PNG (`pHYs`) / TIFF encoding

use crate::layers::compile_layers_cpu;
use crate::publication_overlay::{PublicationOverlayConfig, composite_publication_overlays};
use crate::qc_studio::QcSurfaceMode;
use crate::scene_contract::{LoadedVolumeEntry, PreparedSceneBundle, ResolvedBackground};
use anyhow::{Context, Result};
use molnova_core::molecule::UnitCell;
use molnova_render::bonds::{BondInstance, GpuBondBuffer};
use molnova_render::colors::srgb_to_linear_rgb;
use molnova_render::pathtracer::{PathTraceConfig, PathTraceScene, PathTracerPipeline};
use molnova_render::renderer::ShadingStyle;
use molnova_render::screenshot::encode_rgba8_png_with_dpi;
use molnova_render::volume::{CpuVolumeMesh, GpuVolumeMesh};
use molnova_render::{RenderContext, SceneRenderer};
use std::collections::BTreeSet;
use std::path::Path;

/// Merge all loaded volumetric entries into a single CPU Marching-Cubes mesh for GPU upload or BVH tracing.
pub fn build_cpu_volume_from_entries(entries: &[LoadedVolumeEntry]) -> Option<CpuVolumeMesh> {
    if entries.is_empty() {
        return None;
    }
    let mut meshes = Vec::with_capacity(entries.len());
    for entry in entries {
        let m = match entry.qc_mode {
            QcSurfaceMode::DualLobeOrbital => CpuVolumeMesh::from_dual_lobe_orbitals(
                &entry.surface_grid,
                entry.spec.isovalue,
                entry.pos_lobe_rgb,
                entry.neg_lobe_rgb,
                entry.opacity,
            ),
            QcSurfaceMode::EspMappedSurface | QcSurfaceMode::RdgWeakInteraction => {
                CpuVolumeMesh::from_mapped_surface(
                    &entry.surface_grid,
                    entry.color_grid.as_ref(),
                    entry.spec.isovalue,
                    entry.range_au[0],
                    entry.range_au[1],
                    entry.colormap,
                    entry.solid_rgb,
                    entry.opacity,
                )
            }
            QcSurfaceMode::SingleIsosurface => CpuVolumeMesh::from_mapped_surface(
                &entry.surface_grid,
                None,
                entry.spec.isovalue,
                entry.range_au[0],
                entry.range_au[1],
                entry.colormap,
                entry.solid_rgb,
                entry.opacity,
            ),
        };
        if let Some(cm) = m {
            meshes.push(cm);
        }
    }
    CpuVolumeMesh::merge(&meshes)
}

/// Build crisp VESTA-style RGB crystallographic unit-cell cylinders (`a`=red, `b`=green, `c`=blue).
pub fn build_pathtrace_unit_cell_bonds(cell: &UnitCell, scene_radius: f32) -> Vec<BondInstance> {
    let m = cell.matrix_angstrom;
    let v1 = [m[0][0] as f32, m[0][1] as f32, m[0][2] as f32];
    let v2 = [m[1][0] as f32, m[1][1] as f32, m[1][2] as f32];
    let v3 = [m[2][0] as f32, m[2][1] as f32, m[2][2] as f32];
    let add = |a: [f32; 3], b: [f32; 3]| [a[0] + b[0], a[1] + b[1], a[2] + b[2]];
    let p000 = [0.0, 0.0, 0.0];
    let p110 = add(v1, v2);
    let p101 = add(v1, v3);
    let p011 = add(v2, v3);
    let p111 = add(p110, v3);
    let gray = srgb_to_linear_rgb(100, 116, 139);
    let red_a = [0.85, 0.08, 0.08, 1.0];
    let grn_b = [0.06, 0.65, 0.16, 1.0];
    let blu_c = [0.08, 0.30, 0.90, 1.0];
    let cell_r = (scene_radius * 0.0055).clamp(0.025, 0.10);
    [
        (p000, v1, red_a),
        (p000, v2, grn_b),
        (p000, v3, blu_c),
        (v1, p110, gray),
        (v1, p101, gray),
        (v2, p110, gray),
        (v2, p011, gray),
        (v3, p101, gray),
        (v3, p011, gray),
        (p110, p111, gray),
        (p101, p111, gray),
        (p011, p111, gray),
    ]
    .into_iter()
    .map(|(p0, p1, col)| BondInstance {
        p0,
        radius: cell_r,
        p1,
        flags: 0,
        color0: col,
        color1: col,
    })
    .collect()
}

/// Apply canonical camera orientation, rotations, and tight 8-corner AABB framing.
pub fn configure_publication_camera(
    renderer: &mut SceneRenderer,
    bundle: &PreparedSceneBundle,
    bounds: ([f32; 3], [f32; 3]),
    cpu_volume: Option<&CpuVolumeMesh>,
    width: u32,
    height: u32,
) {
    let has_scene_data = !bundle.molecule.atoms.is_empty() || !bundle.loaded_volumes.is_empty();
    renderer.camera.projection = bundle.projection;
    renderer.camera.aspect = width as f32 / height as f32;
    if let Some(fov) = bundle.spec.camera.fov_y_deg {
        renderer.camera.fov_y = fov.clamp(15.0, 80.0).to_radians();
    }
    if has_scene_data {
        renderer.camera.fit_bounds(bounds.0, bounds.1);
    }
    if let (Some(eye), Some(tgt)) = (bundle.spec.camera.eye, bundle.spec.camera.target) {
        renderer.camera.eye = nalgebra::Point3::new(eye[0], eye[1], eye[2]);
        renderer.camera.target = nalgebra::Point3::new(tgt[0], tgt[1], tgt[2]);
        if let Some(up) = bundle.spec.camera.up {
            renderer.camera.up = nalgebra::Vector3::new(up[0], up[1], up[2]);
        }
    }
    let rot = bundle.spec.camera.rotate_xyz_deg;
    if rot[0].abs() > 1e-4 {
        renderer.camera.rotate_around_axis_deg([1.0, 0.0, 0.0], rot[0]);
    }
    if rot[1].abs() > 1e-4 {
        renderer.camera.rotate_around_axis_deg([0.0, 1.0, 0.0], rot[1]);
    }
    if rot[2].abs() > 1e-4 {
        renderer.camera.rotate_around_axis_deg([0.0, 0.0, 1.0], rot[2]);
    }

    if has_scene_data && bundle.spec.camera.eye.is_none() && bundle.spec.camera.target.is_none() {
        let mut fit_min = bounds.0;
        let mut fit_max = bounds.1;
        if let Some((mmn, mmx)) = bundle.molecule.bounding_box() {
            for k in 0..3 {
                fit_min[k] = fit_min[k].min(mmn[k] as f32);
                fit_max[k] = fit_max[k].max(mmx[k] as f32);
            }
        }
        if let Some((vmn, vmx)) = cpu_volume.and_then(|vm| vm.bounds()) {
            for k in 0..3 {
                fit_min[k] = fit_min[k].min(vmn[k]);
                fit_max[k] = fit_max[k].max(vmx[k]);
            }
        }
        if bundle.spec.overlays.show_unit_cell
            && let Some(ref cell) = bundle.molecule.cell
        {
            let m = cell.matrix_angstrom;
            for ix in [0.0f32, 1.0] {
                for iy in [0.0f32, 1.0] {
                    for iz in [0.0f32, 1.0] {
                        let px = ix * m[0][0] as f32 + iy * m[1][0] as f32 + iz * m[2][0] as f32;
                        let py = ix * m[0][1] as f32 + iy * m[1][1] as f32 + iz * m[2][1] as f32;
                        let pz = ix * m[0][2] as f32 + iy * m[1][2] as f32 + iz * m[2][2] as f32;
                        fit_min[0] = fit_min[0].min(px);
                        fit_min[1] = fit_min[1].min(py);
                        fit_min[2] = fit_min[2].min(pz);
                        fit_max[0] = fit_max[0].max(px);
                        fit_max[1] = fit_max[1].max(py);
                        fit_max[2] = fit_max[2].max(pz);
                    }
                }
            }
        }
        let left_reserve =
            if bundle.spec.overlays.show_colorbar && !bundle.loaded_volumes.is_empty() {
                0.15
            } else {
                0.0
            };
        renderer
            .camera
            .fit_bounds_tight(fit_min, fit_max, 0.80, left_reserve);
    }
    if let Some(z) = bundle.spec.camera.zoom_scale {
        renderer.camera.scale_view_by(z);
    }
}

/// Bundled GPU/CPU scene buffers passed into [`render_prepared_scene_rgba8`].
pub struct PreparedRenderInputs<'a> {
    pub gpu_scene: &'a molnova_render::GpuScene,
    pub gpu_bonds: Option<&'a GpuBondBuffer>,
    pub unit_cell_box: Option<&'a GpuBondBuffer>,
    pub cpu_volume: Option<&'a CpuVolumeMesh>,
    pub gpu_volume: Option<&'a GpuVolumeMesh>,
    pub cartoon_mesh: Option<&'a molnova_render::cartoon::CartoonMesh>,
    pub scene_radius: f32,
}

/// Render a `PreparedSceneBundle` to RGBA8 bytes (with publication overlays) using the canonical pipeline.
pub fn render_prepared_scene_rgba8(
    ctx: &RenderContext,
    renderer: &mut SceneRenderer,
    bundle: &PreparedSceneBundle,
    inputs: &PreparedRenderInputs<'_>,
) -> Result<Vec<u8>> {
    let PreparedRenderInputs {
        gpu_scene,
        gpu_bonds,
        unit_cell_box,
        cpu_volume,
        gpu_volume,
        cartoon_mesh,
        scene_radius,
    } = *inputs;
    let [width, height] = bundle.spec.resolution;
    let dpi = bundle.spec.dpi;
    let transparent_bg = match bundle.background {
        ResolvedBackground::Transparent => true,
        ResolvedBackground::SolidRgb([r, g, b]) => {
            let lin = srgb_to_linear_rgb(r, g, b);
            renderer.config.clear_color = wgpu::Color {
                r: lin[0] as f64,
                g: lin[1] as f64,
                b: lin[2] as f64,
                a: 1.0,
            };
            false
        }
    };

    let mut rgba = if bundle.spec.lighting.use_pathtracer() {
        let empty_set = BTreeSet::new();
        let overrides = molnova_render::colors::CustomColorOverrides::default();
        let (pt_atoms, mut pt_bonds, _) = if !bundle.molecule.atoms.is_empty() {
            compile_layers_cpu(
                &bundle.molecule,
                &bundle.resolved_layers,
                &overrides,
                None,
                &empty_set,
                &empty_set,
                false,
            )
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };
        if bundle.spec.overlays.show_unit_cell
            && let Some(ref cell) = bundle.molecule.cell
        {
            pt_bonds.extend(build_pathtrace_unit_cell_bonds(cell, scene_radius));
        }
        let glossy_atoms = matches!(
            bundle.shading_style,
            ShadingStyle::GlossyMetallic | ShadingStyle::StudioPbr
        );
        let bg_linear = match bundle.background {
            ResolvedBackground::Transparent => [1.0, 1.0, 1.0],
            ResolvedBackground::SolidRgb([r, g, b]) => {
                let lin = srgb_to_linear_rgb(r, g, b);
                [lin[0], lin[1], lin[2]]
            }
        };
        let pt_cfg = PathTraceConfig {
            spp: bundle.spec.lighting.effective_spp(),
            bounces: bundle.spec.lighting.effective_bounces(),
            dof_aperture: bundle.spec.lighting.dof_aperture.max(0.0),
            key_light_azimuth_deg: renderer.config.key_light_azimuth_deg,
            key_light_elevation_deg: renderer.config.key_light_elevation_deg,
            ambient_intensity: (bundle.ambient_ao * 1.65).clamp(0.25, 1.15),
            direct_intensity: (bundle.specular_strength * 1.15).clamp(0.30, 1.40),
            specular_strength: if glossy_atoms { 0.80 } else { 0.42 },
            glossy_atoms,
            transparent_bg,
            background_linear_rgb: bg_linear,
            ..PathTraceConfig::default()
        };
        let pt_scene = PathTraceScene::from_geometry_with_cartoon(
            &pt_atoms,
            1.0,
            &pt_bonds,
            cpu_volume,
            cartoon_mesh,
            glossy_atoms,
        );
        PathTracerPipeline::new(&ctx.device)
            .render_rgba8(ctx, &pt_scene, &renderer.camera, width, height, &pt_cfg)
            .context("failed to path-trace publication offscreen image")?
    } else {
        renderer
            .render_scene_offscreen_rgba8_with_dpi(
                ctx,
                gpu_scene,
                gpu_bonds,
                unit_cell_box,
                gpu_volume,
                (width, height),
                transparent_bg,
                Some(dpi),
                None,
            )
            .context("failed to render publication offscreen image")?
    };

    let dark_canvas = matches!(
        bundle.background,
        ResolvedBackground::SolidRgb([r, g, b]) if (r as u32 + g as u32 + b as u32) < 360
    );
    let overlay_cfg = PublicationOverlayConfig::from_headless_bundle(
        bundle.spec.overlays.show_colorbar,
        bundle.spec.overlays.show_scale_bar,
        bundle.spec.overlays.colorbar_unit.as_deref(),
        &bundle.loaded_volumes,
        dark_canvas,
    );
    if overlay_cfg.is_active() {
        composite_publication_overlays(&mut rgba, width, height, &renderer.camera, &overlay_cfg);
    }

    Ok(rgba)
}

/// Write RGBA8 pixels to PNG (with physical DPI `pHYs`) or lossless TIFF.
pub fn encode_rgba8_to_path(
    rgba: &[u8],
    width: u32,
    height: u32,
    dpi: u32,
    out_path: &Path,
) -> Result<()> {
    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let is_tiff = out_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "tif" | "tiff"));
    if is_tiff {
        let bytes = crate::export_studio::encode_rgba8_tiff(rgba, width, height, dpi)
            .map_err(|e| anyhow::anyhow!("TIFF encoding failed: {e}"))?;
        std::fs::write(out_path, bytes)?;
    } else {
        encode_rgba8_png_with_dpi(rgba, width, height, Some(dpi), out_path)
            .map_err(|e| anyhow::anyhow!("PNG encoding failed: {e}"))?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pathtrace_unit_cell_bonds_emit_12_edges_with_rgb_axes_and_clamped_radius() {
        let cell = UnitCell::from_pdb_cryst1(10.0, 12.0, 15.0, 90.0, 90.0, 90.0)
            .expect("valid orthorhombic cell");

        let bonds = build_pathtrace_unit_cell_bonds(&cell, 10.0);
        assert_eq!(bonds.len(), 12, "unit cell frame must have 12 edges");

        // Primary RGB crystallographic axes originate at origin
        assert_eq!(bonds[0].p0, [0.0, 0.0, 0.0]);
        assert!((bonds[0].p1[0] - 10.0).abs() < 1e-4);
        assert!(bonds[0].color0[0] > bonds[0].color0[1] && bonds[0].color0[0] > bonds[0].color0[2]);

        assert_eq!(bonds[1].p0, [0.0, 0.0, 0.0]);
        assert!((bonds[1].p1[1] - 12.0).abs() < 1e-4);
        assert!(bonds[1].color0[1] > bonds[1].color0[0] && bonds[1].color0[1] > bonds[1].color0[2]);

        assert_eq!(bonds[2].p0, [0.0, 0.0, 0.0]);
        assert!((bonds[2].p1[2] - 15.0).abs() < 1e-4);
        assert!(bonds[2].color0[2] > bonds[2].color0[0] && bonds[2].color0[2] > bonds[2].color0[1]);

        // Nominal radius = 10.0 * 0.0055 = 0.055
        assert!((bonds[0].radius - 0.055).abs() < 1e-5);

        // Radius clamping bounds: [0.025, 0.10]
        let tiny = build_pathtrace_unit_cell_bonds(&cell, 0.0);
        assert!((tiny[0].radius - 0.025).abs() < 1e-6);
        let huge = build_pathtrace_unit_cell_bonds(&cell, 100.0);
        assert!((huge[0].radius - 0.10).abs() < 1e-6);

        // Remaining edges terminate at valid finite parallelepiped corners
        for b in &bonds {
            for c in b.p0.iter().chain(b.p1.iter()) {
                assert!(c.is_finite());
            }
            assert_eq!(b.color0, b.color1);
        }
    }

    #[test]
    fn pathtrace_unit_cell_bonds_handles_triclinic_basis() {
        let cell = UnitCell::from_pdb_cryst1(9.0, 10.0, 11.0, 75.0, 82.0, 68.0)
            .expect("valid triclinic cell");
        let bonds = build_pathtrace_unit_cell_bonds(&cell, 12.0);
        assert_eq!(bonds.len(), 12);
        let v1 = bonds[0].p1;
        let v2 = bonds[1].p1;
        let v3 = bonds[2].p1;
        let expected_p111 = [v1[0] + v2[0] + v3[0], v1[1] + v2[1] + v3[1], v1[2] + v2[2] + v3[2]];
        // Last three edges meet at corner (1, 1, 1)
        for b in &bonds[9..12] {
            for (k, expected) in expected_p111.iter().enumerate() {
                assert!((b.p1[k] - expected).abs() < 1e-4);
            }
        }
    }
}
