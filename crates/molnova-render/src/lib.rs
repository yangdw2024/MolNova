//! MolNova Render — GPU 渲染引擎

// #![warn(missing_docs)]  // TODO: 后续阶段启用

pub mod camera;
pub mod context;
pub mod gpu_types;
pub mod pipelines;
pub mod renderer;
pub mod screenshot;
pub mod upload;

pub use camera::{Camera, CameraUniforms};
pub use context::{DeviceReport, GpuTier, RenderContext};
pub use gpu_types::GpuAtom;
pub use pipelines::{
    SphereInstance, SpherePipeline, create_sphere_bind_group_layout, create_sphere_pipeline,
};
pub use renderer::{DepthTarget, RenderMode, Renderer, SceneRenderer};
pub use screenshot::{read_texture_rgba8, save_texture_rgba8_png};
pub use upload::GpuScene;
