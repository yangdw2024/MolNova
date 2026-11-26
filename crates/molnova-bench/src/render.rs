//! Render Benchmark — 真实 GPU 渲染基准测试与可复现截图校验
//!
//! 满足 F3-06 与 P2-11 规范契约：
//! - `mnbench render --scene <path>`
//! - `mnbench render-bench --fixture <path> --camera-json <path> --resolution <WxH> --preset <name> --output-json <path>`
//! - `GpuFrameStats::from_query`
//! - 3 套固定相机姿态及像素容差（正视默认、侧视 VDW 链配色、俯视边界隐藏+残基配色）
//! - 真实离屏渲染、帧耗时 P50/P95、visible_atom_count、GPU/Adapter 信息与防黑屏截图校验

use anyhow::{Context, Result, bail};
use molnova_core::atom::AtomId;
use molnova_core::sha256::Sha256;
use molnova_io::load::load_file;
use molnova_render::camera::Camera;
use molnova_render::colors::{AtomStyleMap, ColorScheme, Representation};
use molnova_render::context::RenderContext;
use molnova_render::renderer::{DepthTarget, RepresentationMode, SceneRenderer};
use molnova_render::screenshot::{read_texture_rgba8, save_texture_rgba8_png};
use molnova_render::stats::GpuFrameStats;
use molnova_render::upload::GpuScene;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Instant;

/// 固定相机姿态配置（对应 `tests/golden/render/camera_presets.json`）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CameraPoseConfig {
    pub name: String,
    pub eye: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    pub fov_y_deg: f32,
    #[serde(default = "default_representation_name")]
    pub representation: String,
    #[serde(default = "default_color_scheme_name")]
    pub color_scheme: String,
    #[serde(default)]
    pub hidden_atom_indices: Vec<u32>,
    #[serde(default = "default_channel_tolerance")]
    pub channel_tolerance: u8,
    #[serde(default = "default_max_diff_ratio")]
    pub max_diff_ratio: f64,
    #[serde(default = "default_min_non_bg_pixels")]
    pub min_non_bg_pixels: usize,
}

fn default_representation_name() -> String {
    "ballstick".to_string()
}

fn default_color_scheme_name() -> String {
    "element".to_string()
}

fn default_channel_tolerance() -> u8 {
    12
}

fn default_max_diff_ratio() -> f64 {
    0.03
}

fn default_min_non_bg_pixels() -> usize {
    16
}

/// 相机姿态 JSON 集合（支持单姿态对象或 `{ "poses": [...] }` 集合）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraPresetBundle {
    pub poses: Vec<CameraPoseConfig>,
}

/// 图像差异与防黑屏校验结果
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImageDiffReport {
    pub width: u32,
    pub height: u32,
    pub total_pixels: usize,
    pub mean_abs_diff: f64,
    pub max_channel_diff: u8,
    pub exceeding_pixels: usize,
    pub diff_pixel_ratio: f64,
    pub channel_tolerance: u8,
    pub max_diff_ratio: f64,
    pub actual_is_black_screen: bool,
    pub passed: bool,
}

/// `render-bench` 完整可复现基准输出报告（P2-11 规范契约）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderBenchReport {
    pub fixture_path: String,
    pub fixture_sha256: String,
    pub preset: String,
    pub camera_pose: CameraPoseConfig,
    pub resolution: [u32; 2],
    pub width: u32,
    pub height: u32,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub fps: f64,
    pub sample_frames: usize,
    pub total_atom_count: u32,
    pub visible_atom_count: u32,
    pub hidden_atom_count: u32,
    pub representation: String,
    pub color_scheme: String,
    pub gpu_adapter: String,
    pub gpu_backend: String,
    pub gpu_tier: String,
    pub non_background_pixels: usize,
    pub is_black_screen: bool,
    pub screenshot_path: Option<String>,
    pub screenshot_sha256: Option<String>,
    pub pixel_rgba_sha256: String,
}

/// `render-bench` 命令行参数解析结构
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderBenchArgs {
    pub fixture: String,
    pub camera_json: Option<String>,
    pub width: u32,
    pub height: u32,
    pub preset: String,
    pub output_json: Option<String>,
    pub screenshot: Option<String>,
    pub frames: usize,
}

impl RenderBenchArgs {
    /// 解析 `render-bench --fixture ... --camera-json ... --resolution WxH --preset ... --output-json ...`
    pub fn parse(args: &[String]) -> Result<Self> {
        let mut fixture: Option<String> = None;
        let mut camera_json: Option<String> = None;
        let mut width: u32 = 640;
        let mut height: u32 = 480;
        let mut preset = "front_default".to_string();
        let mut output_json: Option<String> = None;
        let mut screenshot: Option<String> = None;
        let mut frames: usize = 10;

        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--fixture" | "--scene" => {
                    i += 1;
                    fixture = Some(args.get(i).context("missing value for --fixture")?.clone());
                }
                "--camera-json" => {
                    i += 1;
                    camera_json = Some(
                        args.get(i)
                            .context("missing value for --camera-json")?
                            .clone(),
                    );
                }
                "--resolution" => {
                    i += 1;
                    let raw = args.get(i).context("missing value for --resolution")?;
                    let (w, h) = parse_resolution(raw)?;
                    width = w;
                    height = h;
                }
                "--preset" => {
                    i += 1;
                    preset = args.get(i).context("missing value for --preset")?.clone();
                }
                "--output-json" => {
                    i += 1;
                    output_json = Some(
                        args.get(i)
                            .context("missing value for --output-json")?
                            .clone(),
                    );
                }
                "--screenshot" => {
                    i += 1;
                    screenshot = Some(
                        args.get(i)
                            .context("missing value for --screenshot")?
                            .clone(),
                    );
                }
                "--frames" => {
                    i += 1;
                    frames = args
                        .get(i)
                        .context("missing value for --frames")?
                        .parse()
                        .context("invalid --frames")?;
                    if frames == 0 {
                        bail!("--frames must be >= 1");
                    }
                }
                unknown => bail!("unknown option for render-bench: '{unknown}'"),
            }
            i += 1;
        }

        let fixture = fixture.context("missing required --fixture <PATH>")?;
        Ok(Self {
            fixture,
            camera_json,
            width,
            height,
            preset,
            output_json,
            screenshot,
            frames,
        })
    }
}

/// 解析 `<W>x<H>` 分辨率字符串（拒绝 0 或非法格式）
pub fn parse_resolution(spec: &str) -> Result<(u32, u32)> {
    let lower = spec.trim().to_ascii_lowercase();
    let (w_str, h_str) = lower
        .split_once('x')
        .with_context(|| format!("invalid resolution '{spec}', expected <W>x<H>"))?;
    let w: u32 = w_str
        .parse()
        .with_context(|| format!("invalid resolution width in '{spec}'"))?;
    let h: u32 = h_str
        .parse()
        .with_context(|| format!("invalid resolution height in '{spec}'"))?;
    if w == 0 || h == 0 || w > 16_384 || h > 16_384 {
        bail!("resolution {w}x{h} out of supported range [1..=16384]");
    }
    Ok((w, h))
}

/// 解析表示法名称
pub fn parse_representation(name: &str) -> Result<Representation> {
    match name.trim().to_ascii_lowercase().as_str() {
        "ballstick" | "ball_stick" | "ballandstick" => Ok(Representation::BallStick),
        "vdw" | "spheres" => Ok(Representation::Vdw),
        "line" | "wireframe" => Ok(Representation::Line),
        "points" | "point" => Ok(Representation::Points),
        other => bail!("unsupported representation '{other}'"),
    }
}

/// 解析着色方案名称
pub fn parse_color_scheme(name: &str) -> Result<ColorScheme> {
    match name.trim().to_ascii_lowercase().as_str() {
        "element" | "cpk" => Ok(ColorScheme::Element),
        "residue" | "res" => Ok(ColorScheme::Residue),
        "chain" => Ok(ColorScheme::Chain),
        other => bail!("unsupported color scheme '{other}'"),
    }
}

/// 从 JSON 文件加载指定预设相机姿态（支持集合 JSON 或单姿态 JSON）
pub fn load_camera_pose(path: &Path, preset_name: &str) -> Result<CameraPoseConfig> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("failed to read camera JSON '{}'", path.display()))?;
    if let Ok(bundle) = serde_json::from_str::<CameraPresetBundle>(&content) {
        if let Some(found) = bundle.poses.into_iter().find(|p| p.name == preset_name) {
            return Ok(found);
        }
        bail!(
            "camera preset '{preset_name}' not found in '{}'",
            path.display()
        );
    }
    let single: CameraPoseConfig = serde_json::from_str(&content)
        .with_context(|| format!("invalid camera JSON in '{}'", path.display()))?;
    Ok(single)
}

/// 内置 3 套标准固定相机姿态
pub fn builtin_camera_pose(preset_name: &str) -> Result<CameraPoseConfig> {
    match preset_name.trim().to_ascii_lowercase().as_str() {
        "front_default" | "front" | "ballstick" => Ok(CameraPoseConfig {
            name: "front_default".to_string(),
            eye: [0.0, 0.0, 12.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fov_y_deg: 45.0,
            representation: "ballstick".to_string(),
            color_scheme: "element".to_string(),
            hidden_atom_indices: vec![],
            channel_tolerance: 12,
            max_diff_ratio: 0.03,
            min_non_bg_pixels: 16,
        }),
        "side_vdw_chain" | "side" | "vdw" => Ok(CameraPoseConfig {
            name: "side_vdw_chain".to_string(),
            eye: [12.0, 0.0, 0.0],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            fov_y_deg: 45.0,
            representation: "vdw".to_string(),
            color_scheme: "chain".to_string(),
            hidden_atom_indices: vec![],
            channel_tolerance: 12,
            max_diff_ratio: 0.03,
            min_non_bg_pixels: 16,
        }),
        "top_boundary_hidden_residue" | "top" | "boundary" => Ok(CameraPoseConfig {
            name: "top_boundary_hidden_residue".to_string(),
            eye: [0.0, 12.0, 0.001],
            target: [0.0, 0.0, 0.0],
            up: [0.0, 0.0, -1.0],
            fov_y_deg: 50.0,
            representation: "points".to_string(),
            color_scheme: "residue".to_string(),
            hidden_atom_indices: vec![0],
            channel_tolerance: 12,
            max_diff_ratio: 0.03,
            min_non_bg_pixels: 8,
        }),
        other => bail!("unknown builtin camera preset '{other}'"),
    }
}

/// 检查 RGBA 图像是否为黑屏或空白帧（无前景原子像素）
pub fn analyze_non_background_pixels(rgba: &[u8]) -> (usize, bool) {
    if rgba.len() < 4 {
        return (0, true);
    }
    let bg = [rgba[0], rgba[1], rgba[2]];
    let mut non_bg = 0usize;
    let mut all_black = true;
    for px in rgba.as_chunks::<4>().0 {
        if px[0] > 2 || px[1] > 2 || px[2] > 2 {
            all_black = false;
        }
        let dr = px[0].abs_diff(bg[0]);
        let dg = px[1].abs_diff(bg[1]);
        let db = px[2].abs_diff(bg[2]);
        if dr > 2 || dg > 2 || db > 2 {
            non_bg += 1;
        }
    }
    (non_bg, all_black || non_bg == 0)
}

/// 对比两幅同尺寸 RGBA 图像：允许 GPU 驱动浮点漂移容差，但严格禁止黑屏通过
pub fn compare_rgba_images(
    actual: &[u8],
    reference: &[u8],
    width: u32,
    height: u32,
    channel_tolerance: u8,
    max_diff_ratio: f64,
    min_non_bg_pixels: usize,
) -> Result<ImageDiffReport> {
    let expected_len = (width as usize) * (height as usize) * 4;
    if actual.len() != expected_len || reference.len() != expected_len {
        bail!(
            "RGBA buffer length mismatch: actual={}, reference={}, expected={expected_len}",
            actual.len(),
            reference.len()
        );
    }
    let (non_bg, is_black) = analyze_non_background_pixels(actual);
    let actual_is_black_screen = is_black || non_bg < min_non_bg_pixels;

    let total_pixels = (width as usize) * (height as usize);
    let mut sum_diff: u64 = 0;
    let mut max_channel_diff: u8 = 0;
    let mut exceeding_pixels: usize = 0;

    for (a, r) in actual
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reference.as_chunks::<4>().0.iter())
    {
        let dr = a[0].abs_diff(r[0]);
        let dg = a[1].abs_diff(r[1]);
        let db = a[2].abs_diff(r[2]);
        let px_max = dr.max(dg).max(db);
        if px_max > max_channel_diff {
            max_channel_diff = px_max;
        }
        if px_max > channel_tolerance {
            exceeding_pixels += 1;
        }
        sum_diff += (dr as u64) + (dg as u64) + (db as u64);
    }

    let mean_abs_diff = if total_pixels > 0 {
        (sum_diff as f64) / ((total_pixels * 3) as f64)
    } else {
        0.0
    };
    let diff_pixel_ratio = if total_pixels > 0 {
        (exceeding_pixels as f64) / (total_pixels as f64)
    } else {
        1.0
    };

    // 允许轻微 GPU 漂移容差，但绝不允许黑屏/空白帧通过
    let passed = !actual_is_black_screen && diff_pixel_ratio <= max_diff_ratio;

    Ok(ImageDiffReport {
        width,
        height,
        total_pixels,
        mean_abs_diff,
        max_channel_diff,
        exceeding_pixels,
        diff_pixel_ratio,
        channel_tolerance,
        max_diff_ratio,
        actual_is_black_screen,
        passed,
    })
}

/// 运行可复现静态相机基准测试（P2-11 `render-bench` 核心实现）
pub fn run_reproducible_render_bench(
    args: &RenderBenchArgs,
) -> Result<(RenderBenchReport, Vec<u8>)> {
    let fixture_path = Path::new(&args.fixture);
    let raw_bytes = std::fs::read(fixture_path)
        .with_context(|| format!("failed to read fixture '{}'", fixture_path.display()))?;
    let mut sha = Sha256::new();
    sha.update(&raw_bytes);
    let fixture_sha256 = sha.finalize_hex();

    let mut mol = load_file(fixture_path)?;
    let pose = match &args.camera_json {
        Some(cam_path) => load_camera_pose(Path::new(cam_path), &args.preset)?,
        None => builtin_camera_pose(&args.preset)?,
    };

    let rep = parse_representation(&pose.representation)?;
    let scheme = parse_color_scheme(&pose.color_scheme)?;

    // 应用固定预设中的隐藏原子列表（用于验证隐藏边界场景）
    let mut hidden_applied = 0u32;
    for &idx in &pose.hidden_atom_indices {
        if (idx as usize) < mol.atoms.len() {
            mol.atoms.set_hidden(AtomId(idx), true)?;
            hidden_applied += 1;
        }
    }

    let ctx = RenderContext::probe_headless()
        .map_err(|e| anyhow::anyhow!("Headless GPU probe failed: {e}"))?;
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.viewport_size = (args.width, args.height);
    renderer.set_color_scheme(scheme);
    let _decision = renderer.set_unified_representation(rep, mol.atoms.len());

    let (scene, style_map) = renderer
        .upload_styled_scene(&ctx, &mol, None)
        .map_err(|e| anyhow::anyhow!("upload_styled_scene failed: {e}"))?;
    let bonds = molnova_render::bonds::GpuBondBuffer::from_molecule(&ctx.device, &mol, true, 0.18);

    // 应用固定相机姿态（若目标和视点均为原点偏移则自动锚定到分子质心）
    let mut camera = Camera::new();
    let cx = scene.centroid[0];
    let cy = scene.centroid[1];
    let cz = scene.centroid[2];
    camera.target = nalgebra::Point3::new(
        cx + pose.target[0],
        cy + pose.target[1],
        cz + pose.target[2],
    );
    camera.eye = nalgebra::Point3::new(cx + pose.eye[0], cy + pose.eye[1], cz + pose.eye[2]);
    camera.up = nalgebra::Vector3::new(pose.up[0], pose.up[1], pose.up[2]);
    if camera.up.norm() > 1e-4 {
        camera.up = camera.up.normalize();
    } else {
        camera.up = nalgebra::Vector3::y();
    }
    camera.fov_y = pose.fov_y_deg.clamp(10.0, 120.0).to_radians();
    camera.aspect = args.width as f32 / args.height as f32;
    renderer.update_camera(camera);

    let mut frame_times_ms = Vec::with_capacity(args.frames);
    let mut last_tex: Option<wgpu::Texture> = None;

    for _ in 0..args.frames {
        let t0 = Instant::now();
        let tex = renderer
            .render_scene_offscreen_with_bonds(
                &ctx,
                &scene,
                Some(&bonds),
                (args.width, args.height),
                None,
            )
            .map_err(|e| anyhow::anyhow!("offscreen render failed: {e}"))?;
        let _ = ctx.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        frame_times_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        last_tex = Some(tex);
    }

    let final_tex = last_tex.context("no frame rendered")?;
    let pixels = read_texture_rgba8(&ctx.device, &ctx.queue, &final_tex, args.width, args.height)
        .map_err(|e| anyhow::anyhow!("read_texture_rgba8 failed: {e}"))?;
    let (non_background_pixels, blank_flag) = analyze_non_background_pixels(&pixels);
    let is_black_screen = blank_flag || non_background_pixels < pose.min_non_bg_pixels;

    let mut px_sha = Sha256::new();
    px_sha.update(&pixels);
    let pixel_rgba_sha256 = px_sha.finalize_hex();

    let mut screenshot_sha256 = None;
    if let Some(ref png_str) = args.screenshot {
        let png_path = Path::new(png_str);
        if let Some(parent) = png_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).ok();
        }
        save_texture_rgba8_png(
            &ctx.device,
            &ctx.queue,
            &final_tex,
            args.width,
            args.height,
            png_path,
        )
        .map_err(|e| anyhow::anyhow!("save_texture_rgba8_png failed: {e}"))?;
        let png_bytes = std::fs::read(png_path)?;
        let mut h = Sha256::new();
        h.update(&png_bytes);
        screenshot_sha256 = Some(h.finalize_hex());
    }

    let stats = GpuFrameStats::from_query(
        &frame_times_ms,
        style_map.visible_count() as u32,
        &format!("{rep:?}"),
        args.width,
        args.height,
        &ctx.report.adapter_name,
        &ctx.report.backend,
    );

    let report = RenderBenchReport {
        fixture_path: args.fixture.clone(),
        fixture_sha256,
        preset: pose.name.clone(),
        camera_pose: pose,
        resolution: [args.width, args.height],
        width: args.width,
        height: args.height,
        p50_ms: stats.p50_ms,
        p95_ms: stats.p95_ms,
        fps: stats.fps,
        sample_frames: stats.sample_frames,
        total_atom_count: mol.atoms.len() as u32,
        visible_atom_count: style_map.visible_count() as u32,
        hidden_atom_count: hidden_applied,
        representation: format!("{rep:?}"),
        color_scheme: format!("{scheme:?}"),
        gpu_adapter: ctx.report.adapter_name.clone(),
        gpu_backend: ctx.report.backend.clone(),
        gpu_tier: ctx.report.device_type.clone(),
        non_background_pixels,
        is_black_screen,
        screenshot_path: args.screenshot.clone(),
        screenshot_sha256,
        pixel_rgba_sha256,
    };

    if let Some(ref out_json) = args.output_json {
        let out_path = Path::new(out_json);
        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).ok();
        }
        std::fs::write(out_path, serde_json::to_string_pretty(&report)?)?;
    }

    // 静态基准禁止黑屏通过（除非全部原子被隐藏且预期为 0 可见原子）
    if report.visible_atom_count > 0 && report.is_black_screen {
        bail!(
            "render-bench detected black/blank frame for preset '{}' (non_bg_pixels={}, visible_atoms={})",
            report.preset,
            report.non_background_pixels,
            report.visible_atom_count
        );
    }

    // 保底引用 AtomStyleMap 确保契约连接
    let _ = AtomStyleMap::resolve_representation_lod(rep, mol.atoms.len());

    Ok((report, pixels))
}

/// 运行真实 GPU 渲染基准测试（F3-06 契约方法）
pub fn run_render_benchmark(
    scene_path: &Path,
    frames: usize,
    width: u32,
    height: u32,
    screenshot_out: Option<&Path>,
) -> Result<GpuFrameStats> {
    let mol = load_file(scene_path)?;
    let atom_count = mol.atom_count() as u32;

    let ctx = RenderContext::probe_headless()
        .map_err(|e| anyhow::anyhow!("Headless GPU probe failed: {e}"))?;
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.viewport_size = (width, height);
    renderer.set_representation(RepresentationMode::BallStick);

    let scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol)
        .map_err(|e| anyhow::anyhow!("GpuScene upload failed: {e}"))?;
    renderer.camera.fit_bounds(scene.bounds.0, scene.bounds.1);
    renderer.camera.aspect = width as f32 / height as f32;

    let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Bench Render Color Target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let depth_target = DepthTarget::new(&ctx.device, width, height);

    let mut frame_times_ms = Vec::with_capacity(frames);

    for i in 0..frames {
        // 模拟真实交互旋转与缩放
        renderer.camera.orbit(0.02, 0.005 * ((i % 4) as f32 - 1.5));
        renderer.sync_camera_uniforms(&ctx.queue);

        let t0 = Instant::now();
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Bench Frame Encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Bench Frame Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(renderer.config.clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_target.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            renderer.draw_atoms(&mut pass, &scene);
        }
        ctx.queue.submit(Some(encoder.finish()));
        let _ = ctx.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        frame_times_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
    }

    if let Some(png_path) = screenshot_out {
        if let Some(parent) = png_path.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &color_tex, width, height, png_path)
            .map_err(|e| anyhow::anyhow!("Failed to save benchmark screenshot: {e}"))?;
    }

    Ok(GpuFrameStats::from_query(
        &frame_times_ms,
        atom_count,
        "BallStick",
        width,
        height,
        &ctx.report.adapter_name,
        &ctx.report.backend,
    ))
}
