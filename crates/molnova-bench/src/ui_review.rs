//! UI Visual Review Capture Engine (F8-04)
//!
//! 满足 F8-04 规范契约：
//! - `UiReview::capture`
//! - 驱动离屏 GPU 渲染视口截图并输出合规性验证证据

use molnova_render::context::RenderContext;
use molnova_render::renderer::SceneRenderer;
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::upload::GpuScene;
use std::path::{Path, PathBuf};

pub struct UiReview;

impl UiReview {
    /// 捕获当前场景渲染画面并保存为高质量验证证据（F8-04 契约方法）
    pub fn capture(
        ctx: &RenderContext,
        renderer: &mut SceneRenderer,
        scene: &GpuScene,
        output_path: &Path,
    ) -> Result<PathBuf, String> {
        let width = 1280u32;
        let height = 720u32;

        let output_texture = renderer
            .render_scene_offscreen_with_bonds(ctx, scene, None, (width, height), None)
            .map_err(|e| format!("Render offscreen error: {:?}", e))?;

        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }

        save_texture_rgba8_png(
            &ctx.device,
            &ctx.queue,
            &output_texture,
            width,
            height,
            output_path,
        )
        .map_err(|e| format!("Failed to save texture PNG: {}", e))?;

        if !output_path.is_file() {
            return Err(format!("Output file was not created: {:?}", output_path));
        }

        let sz = std::fs::metadata(output_path)
            .map_err(|e| e.to_string())?
            .len();
        if sz < 1000 {
            return Err(format!("Generated image file too small ({} bytes)", sz));
        }

        Ok(output_path.to_path_buf())
    }
}
