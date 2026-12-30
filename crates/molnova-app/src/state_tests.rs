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
