//! Minimal Windows Window and Surface Lifecycle Verification Test (P0-07)
//!
//! 满足 P0-07 规范契约：
//! - `verify_p0_07` 独立验收测试
//! - 验证 `App::new`, `App::on_event`, `App::render_frame` 契约方法
//! - 验证 1024x720 与 1920x1080 尺寸调节与视口长宽比同步
//! - 验证窗口最小化 (0x0) 与恢复生命周期无 surface out-of-date panic
//! - 验证 egui + 3D 复合离屏渲染无缝集成

use molnova_app::{App, MolNovaApp};
use molnova_render::context::RenderContext;
use molnova_render::renderer::SceneRenderer;
use std::fs;
use std::path::{Path, PathBuf};
use winit::dpi::PhysicalSize;
use winit::event::WindowEvent;

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

#[test]
fn verify_p0_07_minimal_window_and_surface_lifecycle() {
    println!("=== Starting P0-07 Window & Surface Lifecycle Verification ===");
    let root = get_project_root();

    // -------------------------------------------------------------------------
    // 1. App 构造与契约方法初始验证
    // -------------------------------------------------------------------------
    let mut app = App::new();
    assert!(app.window.is_none());
    assert!(app.render_ctx.is_none());

    // render_frame 在无设备时安全返回 Ok(false)，绝不 panic
    let no_dev_res = app.render_frame();
    assert!(no_dev_res.is_ok());
    assert!(!no_dev_res.unwrap());

    // -------------------------------------------------------------------------
    // 2. 真实 GPU 探测与离屏上下文注入
    // -------------------------------------------------------------------------
    let ctx = RenderContext::probe_headless().expect("Headless GPU probe must succeed");
    let renderer = SceneRenderer::new(&ctx);

    app.render_ctx = Some(ctx);
    app.renderer = Some(renderer);

    // -------------------------------------------------------------------------
    // 3. 尺寸变换 (1024x720 与 1920x1080) 响应与相机长宽比同步验证
    // -------------------------------------------------------------------------
    let size_1024 = PhysicalSize::new(1024u32, 720u32);
    let event_resize_1 = WindowEvent::Resized(size_1024);
    assert!(app.on_event(&event_resize_1));

    let renderer_ref = app.renderer.as_ref().unwrap();
    assert_eq!(renderer_ref.viewport_size, (1024, 720));
    let aspect_1 = (1024.0 / 720.0f32 - renderer_ref.camera.aspect).abs();
    assert!(aspect_1 < 1e-4, "Camera aspect ratio must match 1024/720");

    let size_1080 = PhysicalSize::new(1920u32, 1080u32);
    let event_resize_2 = WindowEvent::Resized(size_1080);
    assert!(app.on_event(&event_resize_2));

    let renderer_ref2 = app.renderer.as_ref().unwrap();
    assert_eq!(renderer_ref2.viewport_size, (1920, 1080));
    let aspect_2 = (1920.0 / 1080.0f32 - renderer_ref2.camera.aspect).abs();
    assert!(aspect_2 < 1e-4, "Camera aspect ratio must match 1920/1080");

    println!("Part 1 Viewport resizing (1024x720 -> 1920x1080) and aspect ratio sync verified");

    // -------------------------------------------------------------------------
    // 4. 边界用例：最小化 (0x0) 与恢复生命周期无 panic 验证
    // -------------------------------------------------------------------------
    let size_minimized = PhysicalSize::new(0u32, 0u32);
    let event_min = WindowEvent::Resized(size_minimized);
    assert!(app.on_event(&event_min));

    let ctx_ref = app.render_ctx.as_ref().unwrap();
    assert!(
        ctx_ref.is_minimized,
        "Context must flag is_minimized on 0x0 resize"
    );

    // 从最小化恢复至 1280x720
    let size_restored = PhysicalSize::new(1280u32, 720u32);
    let event_restore = WindowEvent::Resized(size_restored);
    assert!(app.on_event(&event_restore));

    let ctx_ref_restored = app.render_ctx.as_ref().unwrap();
    assert!(
        !ctx_ref_restored.is_minimized,
        "Context must clear is_minimized on restore"
    );

    // 窗口关闭请求处理
    let event_close = WindowEvent::CloseRequested;
    assert!(app.on_event(&event_close));

    println!("Part 2 Window minimization (0x0) and restoration lifecycle verified without panic");

    // -------------------------------------------------------------------------
    // 5. egui + 3D 场景复合渲染离屏输出验证
    // -------------------------------------------------------------------------
    let mut inner_app = MolNovaApp::new();
    let egui_ctx = egui::Context::default();
    let ctx_for_comp = app.render_ctx.as_ref().unwrap();
    let mut renderer_for_comp = SceneRenderer::new(ctx_for_comp);
    let mut egui_renderer = egui_wgpu::Renderer::new(
        &ctx_for_comp.device,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        egui_wgpu::RendererOptions::default(),
    );

    let test_scene_png = root.join("target").join("test_p0_07_scene.png");
    let comp_tex = molnova_app::render_composite_offscreen(
        ctx_for_comp,
        &mut renderer_for_comp,
        &egui_ctx,
        &mut egui_renderer,
        &mut inner_app,
        None,
        (1024, 720),
        1.0,
        Some(&test_scene_png),
    )
    .expect("render_composite_offscreen must succeed");

    assert!(
        test_scene_png.is_file(),
        "Generated scene screenshot must exist"
    );
    let sz = fs::metadata(&test_scene_png).unwrap().len();
    assert!(
        sz > 1000,
        "Screenshot size must be > 1000 bytes, got {}",
        sz
    );
    assert_eq!(comp_tex.width(), 1024);
    assert_eq!(comp_tex.height(), 720);

    // 清理测试临时文件
    fs::remove_file(&test_scene_png).ok();

    println!(
        "Part 3 egui + 3D composite rendering frame successfully produced ({} bytes)",
        sz
    );
    println!("=== All P0-07 Minimal Window & Surface Lifecycle assertions passed! ===");
}
