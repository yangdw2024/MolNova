//! MolNova Render — GPU 渲染引擎

// #![warn(missing_docs)]  // TODO: 后续阶段启用

pub mod bonds;
pub mod camera;
pub mod capture;
pub mod cartoon;
pub mod colors;
pub mod context;
pub mod crystal;
pub mod fast_path;
pub mod gpu_types;
pub mod pathtracer;
pub mod picking;
pub mod pipelines;
pub mod post;
pub mod renderer;
pub mod screenshot;
pub mod stats;
pub mod upload;
pub mod visibility;
pub mod volume;

pub use bonds::{BondInstance, GpuBondBuffer, LineVertex};
pub use camera::{Camera, CameraBookmark, CameraMode, CameraUniforms, ExplorerUniforms, PresetView, ViewportState};
pub use capture::{
    BackgroundMode, OffscreenExportMetadata, capture_scene_offscreen_png, capture_viewport_png,
    validate_export_dimensions,
};
pub use cartoon::{
    CartoonBackboneNode, CartoonLod, CartoonMesh, CartoonPipeline, CartoonPoint, CartoonRoiBounds,
    CartoonSegment, CartoonStructureType, CartoonVertex, DEFAULT_MAX_CA_GAP_ANGSTROM,
    LARGE_SCENE_CARTOON_ROI_ATOM_LIMIT, build_cartoon_mesh, build_cartoon_mesh_for_scene,
    build_cartoon_mesh_lod, build_trace_mesh, draw_cartoon, segment_backbone_nodes,
};
pub use colors::{
    AtomStyle, AtomStyleMap, ColorScheme, FALLBACK_CHAIN_COLOR, FALLBACK_RESIDUE_COLOR,
    LARGE_SYSTEM_LOD_THRESHOLD, Representation, RepresentationLodDecision,
    SELECTION_HIGHLIGHT_COLOR, chain_color, element_color_and_vdw_radius, residue_color,
};
pub use context::{
    DeviceHealth, DeviceReport, GpuLifecycleLog, GpuTier, RenderContext, probe_adapter,
};
pub use fast_path::{
    AtomInstanceSlot, BondSlot, DynamicFrameUploadMap, FastPathStats,
    PBC_BOND_STRETCH_THRESHOLD_ANG, feature_bits, interpolate_positions_min_image,
    min_image_delta, shade_atom_for_preset,
};
pub use gpu_types::{GpuAtom, GpuAtomCompact8B};
pub use pathtracer::{
    BvhNode, PathTraceConfig, PathTraceScene, PathTracerPipeline, PtPrimitive,
};
pub use picking::{PickingPipeline, PickingResources, RectPickMode, rectangle_pick};
pub use pipelines::{
    CylinderPipeline, LinePipeline, PointsPipeline, SphereInstance, SpherePipeline,
    create_sphere_bind_group_layout, create_sphere_pipeline,
};
pub use post::{
    SSAO_MAX_SAMPLES, SsaoConfig, SsaoIntermediateTargets, SsaoPass, SsaoUniforms, apply_ssao,
    default_ssao_enabled_for_tier,
};
pub use renderer::{
    DepthTarget, DrawStats, RenderMode, Renderer, RepresentationMode, SceneRenderer,
};
pub use screenshot::{read_texture_rgba8, save_texture_rgba8_png};
pub use stats::GpuFrameStats;
pub use upload::GpuScene;
pub use visibility::VisibilitySet;
pub use volume::{
    ChunkedIsosurfaceResult, ColorMap, DEFAULT_VOLUME_CHUNK_EDGE, DEFAULT_VOLUME_VRAM_BUDGET_BYTES,
    IsosurfaceMesh, SliceAxis, VolumeChunkBounds, VolumeChunkPlan, VolumeMeshVertex,
    VolumeRenderPipeline, VolumeRenderSettings, VolumeSliceImage, VolumeSliceVertex,
    extract_isosurface, extract_isosurface_chunked, plan_volume_chunks, render_volume_slice,
    render_volume_slice_with_range, should_volume_intercept_pick,
};
