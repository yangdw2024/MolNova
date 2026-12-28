//! MolNova 桌面应用入口与 Headless CLI / `molnova.scene.v1` 生态驱动
//!
//! 统一支持：
//! 1. 交互式 GUI 预加载（传 `--scene <scene.json>` 或 `--open ... --traj ... --cube ... --color-cube ...`，零报错直开 3D 窗口）
//! 2. 无头 600 DPI 出版级批渲染（传 `--render-out <fig.png|fig.tiff>` / `--screenshot <fig.png>`）
//! 3. 跨仓库能力握手与诊断（`--capabilities-json -`、`--diagnose-json -`、`--scene-json -`、`--ipc-json -`）

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Context, Result, bail};
use molnova_app::qc_studio::QcSurfaceMode;
use molnova_app::scene_contract::{
    LoadedVolumeEntry, MolNovaSceneV1, PreparedSceneBundle, ResolvedBackground, SCENE_SCHEMA_V1,
    ScalarRangeUnit, SceneInputs, VolumetricModeSpec, VolumetricSurfaceSpec,
    capabilities_manifest_json,
};
use molnova_render::bonds::GpuBondBuffer;
use molnova_render::colors::srgb_to_linear_rgb;
use molnova_render::pathtracer::{PathTraceConfig, PathTraceScene, PathTracerPipeline};
use molnova_render::renderer::ShadingStyle;
use molnova_render::screenshot::encode_rgba8_png_with_dpi;
use molnova_render::volume::{CpuVolumeMesh, GpuVolumeMesh};
use molnova_render::{RenderContext, SceneRenderer};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Default, Deserialize)]
struct IpcRequest {
    open: Option<String>,
    traj: Option<String>,
    frame: Option<usize>,
    cube: Option<String>,
    color_cube: Option<String>,
    iso: Option<f32>,
    cmap: Option<String>,
    cbar_range: Option<[f32; 2]>,
    tcl: Option<String>,
    tcl_inline: Option<String>,
    scene: Option<String>,
    screenshot: Option<String>,
    render_out: Option<String>,
    diagnose_json: Option<String>,
    scene_json: Option<String>,
    capabilities_json: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    dpi: Option<u32>,
    transparent: Option<bool>,
    ortho: Option<bool>,
    allow_external_paths: Option<bool>,
    rotate_x_deg: Option<f32>,
    rotate_y_deg: Option<f32>,
    rotate_z_deg: Option<f32>,
    renderer: Option<String>,
    pathtrace: Option<bool>,
    spp: Option<u32>,
    bounces: Option<u32>,
    dof: Option<f32>,
    style: Option<String>,
}

fn print_help() {
    println!(
        "molnova - MolNova v{} Native GPU Molecular Visualizer & Ecosystem CLI\n\n\
         USAGE:\n\
           molnova [render|mcp] [OPTIONS]\n\n\
         SUBCOMMANDS:\n\
           render                       Headless 300/600 DPI publication render mode\n\
           mcp [--allow-external-paths] Start fail-closed stdio JSON-RPC 2.0 MCP server (6 scientific tools)\n\n\
         OPTIONS:\n\
           --scene <SCENE.json|.mvsj|-> Load molnova.scene.v1 or MolViewSpec (.mvsj) manifest\n\
           --render-out <PNG|TIFF>      Render publication-grade offscreen image (.png / .tif / .tiff)\n\
           --open <PATH>                Open molecular file (.pdb/.gro/.xyz/.mol/.cub)\n\
           --traj <PATH>                Load MD trajectory (.xtc/.dmtj/.gro) alongside --open\n\
           --frame <USIZE>              Seek trajectory to 0-based frame index (default: 0)\n\
           --cube <PATH>                Load Gaussian Cube surface grid (.cub/.cube)\n\
           --color-cube <PATH>          Load second Gaussian Cube scalar grid for ESP/IGMH mapping\n\
           --iso <F32>                  Isosurface threshold for --cube (default: 0.02, or 0.001 with --color-cube)\n\
           --cmap <bwr|rwb|bgr|viridis> Volumetric colormap (default: bwr)\n\
           --cbar-range <MIN,MAX>       Scalar color range in a.u. (e.g. -0.03,0.03)\n\
           --tcl <SCRIPT_PATH>          Execute VMD-Tcl camera/style script\n\
           --ipc-json <PATH|->          Read JSON IPC batch request from file or '-' (stdin)\n\
           --screenshot <PNG_PATH>      Alias for --render-out <PNG_PATH>\n\
           --capabilities-json <PATH|-> Output ecosystem capability handshake JSON\n\
           --diagnose-json <PATH|->     Output GPU & hardware diagnostic report JSON\n\
           --scene-json <PATH|->        Output scene metadata, trajectory & cube JSON\n\
           --width <U32>                Render width in pixels (default: 1024 CLI / 1920 scene.v1)\n\
           --height <U32>               Render height in pixels (default: 768 CLI / 1080 scene.v1)\n\
           --dpi <U32>                  Physical print DPI for PNG pHYs / TIFF tags (default: 300)\n\
           --transparent                Render with transparent background (Alpha=0 + SSAO preserved)\n\
           --ortho                      Use orthographic projection\n\
           --pathtrace                  Use pure WGSL @compute BVH offline path tracer (soft shadows + GI)\n\
           --renderer <raster|pathtrace> Select offscreen rendering engine (default: raster)\n\
           --spp <U32>                  Path tracer samples per pixel (1..=256, default: 64)\n\
           --bounces <U32>              Path tracer diffuse GI bounces (1..=4, default: 2)\n\
           --dof <F32>                  Path tracer thin-lens DoF aperture radius in Angstroms (default: 0.0)\n\
           --style <STYLE>              Shading style (studio_pbr|ao_chalky|soft_clay|glossy|toon|flat)\n\
           --allow-external-paths       Permit absolute paths outside scene.json directory\n\
           -h, --help                   Display this help message\n",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> ExitCode {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .with_ansi(!cfg!(windows))
        .with_writer(std::io::stderr)
        .try_init();

    match dispatch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn parse_range_arg(s: &str) -> Result<[f32; 2]> {
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() != 2 {
        bail!("--cbar-range expects 'MIN,MAX' (e.g. -0.03,0.03), got '{s}'");
    }
    let a: f32 = parts[0].trim().parse().context("invalid --cbar-range min")?;
    let b: f32 = parts[1].trim().parse().context("invalid --cbar-range max")?;
    if !a.is_finite() || !b.is_finite() || a >= b {
        bail!("--cbar-range requires finite MIN < MAX, got [{a}, {b}]");
    }
    Ok([a, b])
}

fn dispatch() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return Ok(());
    }
    if args == ["--version"] || args == ["-V"] {
        println!("molnova {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    // 兼容内置 MCP Stdio 服务器子命令：`molnova mcp [--root-dir <DIR>] [--allow-external-paths]`
    if args.first().is_some_and(|a| a == "mcp") {
        let allow_ext = args.iter().any(|a| a == "--allow-external-paths");
        let mut root_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let mut idx = 1usize;
        while idx < args.len() {
            if args[idx] == "--root-dir" {
                let Some(val) = args.get(idx + 1) else {
                    bail!("--root-dir requires a directory path");
                };
                root_dir = PathBuf::from(val);
                idx += 2;
            } else if let Some(val) = args[idx].strip_prefix("--root-dir=") {
                root_dir = PathBuf::from(val);
                idx += 1;
            } else {
                idx += 1;
            }
        }
        let cfg = molnova_app::mcp::McpServerConfig {
            root_dir,
            allow_external_paths: allow_ext,
        };
        return molnova_app::mcp::run_mcp_stdio_server(&cfg);
    }
    // 兼容蓝图子命令风格：`molnova render --scene scene.json --out fig.png --dpi 600`
    let subcmd_render = if args.first().is_some_and(|a| a == "render") {
        args.remove(0);
        true
    } else {
        false
    };

    let mut scene_src: Option<String> = None;
    let mut open_path: Option<String> = None;
    let mut traj_path: Option<String> = None;
    let mut frame_idx: Option<usize> = None;
    let mut cube_path: Option<String> = None;
    let mut color_cube_path: Option<String> = None;
    let mut iso_val: Option<f32> = None;
    let mut cmap_opt: Option<String> = None;
    let mut cbar_range_opt: Option<[f32; 2]> = None;
    let mut tcl_path: Option<String> = None;
    let mut tcl_inline: Option<String> = None;
    let mut ipc_json: Option<String> = None;
    let mut diagnose_json: Option<String> = None;
    let mut scene_json: Option<String> = None;
    let mut capabilities_json: Option<String> = None;
    let mut render_out: Option<String> = None;
    let mut width_opt: Option<u32> = None;
    let mut height_opt: Option<u32> = None;
    let mut dpi_opt: Option<u32> = None;
    let mut transparent_opt: Option<bool> = None;
    let mut ortho_opt: Option<bool> = None;
    let mut allow_external_cli = false;
    let mut used_ipc_json = false;
    let mut rot_xyz = [0.0f32; 3];
    let mut renderer_opt: Option<String> = None;
    let mut spp_opt: Option<u32> = None;
    let mut bounces_opt: Option<u32> = None;
    let mut dof_opt: Option<f32> = None;
    let mut style_opt: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--scene" => {
                i += 1;
                scene_src = Some(args.get(i).context("--scene requires a path or '-'")?.clone());
            }
            "--open" => {
                i += 1;
                open_path = Some(args.get(i).context("--open requires a path")?.clone());
            }
            "--traj" => {
                i += 1;
                traj_path = Some(args.get(i).context("--traj requires a path")?.clone());
            }
            "--frame" => {
                i += 1;
                frame_idx = Some(args.get(i).context("--frame requires a usize")?.parse()?);
            }
            "--cube" => {
                i += 1;
                cube_path = Some(args.get(i).context("--cube requires a path")?.clone());
            }
            "--color-cube" => {
                i += 1;
                color_cube_path = Some(args.get(i).context("--color-cube requires a path")?.clone());
            }
            "--iso" => {
                i += 1;
                let v: f32 = args.get(i).context("--iso requires a float")?.parse()?;
                if !v.is_finite() {
                    bail!("--iso must be a finite floating-point number, got {v}");
                }
                iso_val = Some(v);
            }
            "--cmap" => {
                i += 1;
                cmap_opt = Some(args.get(i).context("--cmap requires a colormap name")?.clone());
            }
            "--cbar-range" => {
                i += 1;
                let raw = args.get(i).context("--cbar-range requires MIN,MAX")?;
                cbar_range_opt = Some(parse_range_arg(raw)?);
            }
            "--tcl" => {
                i += 1;
                tcl_path = Some(args.get(i).context("--tcl requires a script path")?.clone());
            }
            "--ipc-json" => {
                i += 1;
                ipc_json = Some(
                    args.get(i)
                        .context("--ipc-json requires a path or '-'")?
                        .clone(),
                );
            }
            "--capabilities-json" => {
                i += 1;
                capabilities_json = Some(
                    args.get(i)
                        .context("--capabilities-json requires an output path (or '-')")?
                        .clone(),
                );
            }
            "--diagnose-json" => {
                i += 1;
                diagnose_json = Some(
                    args.get(i)
                        .context("--diagnose-json requires an output path (or '-')")?
                        .clone(),
                );
            }
            "--scene-json" => {
                i += 1;
                scene_json = Some(
                    args.get(i)
                        .context("--scene-json requires an output path (or '-')")?
                        .clone(),
                );
            }
            "--screenshot" | "--render-out" | "--out" => {
                i += 1;
                render_out = Some(
                    args.get(i)
                        .context("--render-out / --screenshot requires an image path")?
                        .clone(),
                );
            }
            "--width" => {
                i += 1;
                width_opt = Some(args.get(i).context("--width requires a value")?.parse()?);
            }
            "--height" => {
                i += 1;
                height_opt = Some(args.get(i).context("--height requires a value")?.parse()?);
            }
            "--dpi" => {
                i += 1;
                dpi_opt = Some(args.get(i).context("--dpi requires a value")?.parse()?);
            }
            "--transparent" => {
                transparent_opt = Some(true);
            }
            "--ortho" => {
                ortho_opt = Some(true);
            }
            "--pathtrace" => {
                renderer_opt = Some("pathtrace".to_string());
            }
            "--renderer" => {
                i += 1;
                renderer_opt = Some(
                    args.get(i)
                        .context("--renderer requires 'raster' or 'pathtrace'")?
                        .clone(),
                );
            }
            "--spp" => {
                i += 1;
                spp_opt = Some(args.get(i).context("--spp requires a u32")?.parse()?);
            }
            "--bounces" => {
                i += 1;
                bounces_opt = Some(args.get(i).context("--bounces requires a u32")?.parse()?);
            }
            "--dof" => {
                i += 1;
                let v: f32 = args.get(i).context("--dof requires a float")?.parse()?;
                if !v.is_finite() || v < 0.0 {
                    bail!("--dof must be a finite non-negative number, got {v}");
                }
                dof_opt = Some(v);
            }
            "--style" => {
                i += 1;
                style_opt = Some(
                    args.get(i)
                        .context("--style requires a shading style name")?
                        .clone(),
                );
            }
            "--allow-external-paths" => {
                allow_external_cli = true;
            }
            arg if !arg.starts_with('-') => {
                if subcmd_render && scene_src.is_none() && arg.ends_with(".json") {
                    scene_src = Some(arg.to_string());
                } else if open_path.is_none() {
                    open_path = Some(arg.to_string());
                } else {
                    bail!("unexpected positional argument: '{arg}'");
                }
            }
            unknown => bail!("unknown argument: '{unknown}'"),
        }
        i += 1;
    }

    // 合并 JSON IPC 请求
    if let Some(ref ipc_src) = ipc_json {
        used_ipc_json = true;
        let raw = read_text_or_stdin(ipc_src)
            .with_context(|| format!("failed to read --ipc-json source: {ipc_src}"))?;
        let req: IpcRequest = serde_json::from_str(&raw).context("invalid --ipc-json payload")?;
        if scene_src.is_none() {
            scene_src = req.scene;
        }
        if open_path.is_none() {
            open_path = req.open;
        }
        if traj_path.is_none() {
            traj_path = req.traj;
        }
        if frame_idx.is_none() {
            frame_idx = req.frame;
        }
        if cube_path.is_none() {
            cube_path = req.cube;
        }
        if color_cube_path.is_none() {
            color_cube_path = req.color_cube;
        }
        if iso_val.is_none()
            && let Some(v) = req.iso
        {
            if !v.is_finite() {
                bail!("ipc iso must be finite, got {v}");
            }
            iso_val = Some(v);
        }
        if cmap_opt.is_none() {
            cmap_opt = req.cmap;
        }
        if cbar_range_opt.is_none() {
            cbar_range_opt = req.cbar_range;
        }
        if tcl_path.is_none() {
            tcl_path = req.tcl;
        }
        if tcl_inline.is_none() {
            tcl_inline = req.tcl_inline;
        }
        if render_out.is_none() {
            render_out = req.render_out.or(req.screenshot);
        }
        if diagnose_json.is_none() {
            diagnose_json = req.diagnose_json;
        }
        if scene_json.is_none() {
            scene_json = req.scene_json;
        }
        if capabilities_json.is_none() {
            capabilities_json = req.capabilities_json;
        }
        if width_opt.is_none() {
            width_opt = req.width;
        }
        if height_opt.is_none() {
            height_opt = req.height;
        }
        if dpi_opt.is_none() {
            dpi_opt = req.dpi;
        }
        if transparent_opt.is_none() {
            transparent_opt = req.transparent;
        }
        if ortho_opt.is_none() {
            ortho_opt = req.ortho;
        }
        if req.allow_external_paths == Some(true) {
            allow_external_cli = true;
        }
        rot_xyz[0] = req.rotate_x_deg.unwrap_or(0.0);
        rot_xyz[1] = req.rotate_y_deg.unwrap_or(0.0);
        rot_xyz[2] = req.rotate_z_deg.unwrap_or(0.0);
        if renderer_opt.is_none() {
            renderer_opt = req
                .renderer
                .or_else(|| req.pathtrace.filter(|&b| b).map(|_| "pathtrace".to_string()));
        }
        if spp_opt.is_none() {
            spp_opt = req.spp;
        }
        if bounces_opt.is_none() {
            bounces_opt = req.bounces;
        }
        if dof_opt.is_none() {
            dof_opt = req.dof;
        }
        if style_opt.is_none() {
            style_opt = req.style;
        }
    }

    // 单独握手探测：毫秒级返回，无需 GPU 初始化
    if let Some(ref cap_target) = capabilities_json {
        let mut payload = capabilities_manifest_json();
        if let Ok(ctx) = RenderContext::probe_headless() {
            payload["gpu"] = ctx.report.to_json_value();
        }
        write_json_target(cap_target, &payload)?;
        if render_out.is_none() && diagnose_json.is_none() && scene_json.is_none() {
            return Ok(());
        }
    }

    let is_headless_task = subcmd_render
        || render_out.is_some()
        || diagnose_json.is_some()
        || scene_json.is_some()
        || used_ipc_json;

    // 组装或加载 MolNovaSceneV1
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let (mut spec, base_dir, allow_external) = if let Some(ref s_src) = scene_src {
        let raw = read_text_or_stdin(s_src)
            .with_context(|| format!("failed to read --scene manifest: {s_src}"))?;
        let parsed: MolNovaSceneV1 = if s_src.to_ascii_lowercase().ends_with(".mvsj")
            || molnova_app::molviewspec::is_molviewspec_json(&raw)
        {
            molnova_app::molviewspec::parse_molviewspec_to_scene_v1(&raw)
                .with_context(|| format!("invalid MolViewSpec (.mvsj) JSON in '{s_src}'"))?
        } else {
            serde_json::from_str(&raw)
                .with_context(|| format!("invalid molnova.scene.v1 JSON in '{s_src}'"))?
        };
        let bdir = if s_src == "-" {
            cwd.clone()
        } else {
            Path::new(s_src)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf)
                .unwrap_or_else(|| cwd.clone())
        };
        (parsed, bdir, allow_external_cli)
    } else {
        // 传统 CLI 散装参数归一化为 MolNovaSceneV1
        // 注意：直接本地 CLI 参数允许打开任意路径，但 `--ipc-json` 默认沙箱化（除非显式 `--allow-external-paths`）
        let mut s = MolNovaSceneV1 {
            schema: SCENE_SCHEMA_V1.to_string(),
            resolution: [width_opt.unwrap_or(1024), height_opt.unwrap_or(768)],
            dpi: dpi_opt.unwrap_or(300),
            background: if transparent_opt == Some(true) {
                "transparent".to_string()
            } else {
                "dark".to_string()
            },
            projection: if ortho_opt == Some(true) {
                "orthographic".to_string()
            } else {
                "perspective".to_string()
            },
            inputs: SceneInputs {
                structure: open_path.clone(),
                trajectory: traj_path.clone(),
                frame: frame_idx.unwrap_or(0),
                topology: None,
                volumetric_cubes: Vec::new(),
            },
            ..Default::default()
        };
        if let Some(ref cp) = cube_path {
            if open_path.is_none() && is_headless_task && scene_json.is_some() && color_cube_path.is_none() {
                bail!("--traj and --cube require --open <PATH> to specify the molecular topology");
            }
            let default_iso = if color_cube_path.is_some() { 0.001 } else { 0.02 };
            s.inputs.volumetric_cubes.push(VolumetricSurfaceSpec {
                label: Some("CLI Cube".to_string()),
                path: cp.clone(),
                color_cube: color_cube_path.clone(),
                mode: VolumetricModeSpec::Auto,
                isovalue: iso_val.unwrap_or(default_iso),
                colormap: cmap_opt.clone().unwrap_or_else(|| "bwr".to_string()),
                range: cbar_range_opt,
                range_unit: ScalarRangeUnit::Au,
                lobe_colors: None,
                solid_color: None,
                material: Some("edgy_glass".to_string()),
                opacity: 0.76,
                import_atoms_if_no_structure: true,
            });
        } else if color_cube_path.is_some() {
            bail!("--color-cube requires --cube <SURFACE_CUBE_PATH>");
        }
        (s, cwd, !used_ipc_json || allow_external_cli)
    };

    // 应用 CLI 显式覆盖项到 scene.v1
    if let Some(ref op) = open_path {
        spec.inputs.structure = Some(op.clone());
    }
    if let Some(ref tp) = traj_path {
        spec.inputs.trajectory = Some(tp.clone());
    }
    if let Some(f) = frame_idx {
        spec.inputs.frame = f;
    }
    if let Some(w) = width_opt {
        spec.resolution[0] = w;
    }
    if let Some(h) = height_opt {
        spec.resolution[1] = h;
    }
    if let Some(d) = dpi_opt {
        spec.dpi = d;
    }
    if transparent_opt == Some(true) {
        spec.background = "transparent".to_string();
    }
    if ortho_opt == Some(true) {
        spec.projection = "orthographic".to_string();
    }
    if let Some(ref r) = renderer_opt {
        spec.lighting.renderer = r.clone();
    }
    if let Some(s) = spp_opt {
        spec.lighting.spp = Some(s.clamp(1, 256));
    }
    if let Some(b) = bounces_opt {
        spec.lighting.bounces = Some(b.clamp(1, 4));
    }
    if let Some(d) = dof_opt {
        spec.lighting.dof_aperture = d.clamp(0.0, 5.0);
    }
    if let Some(ref st) = style_opt {
        spec.lighting.style = st.clone();
    }
    if rot_xyz.iter().any(|v| v.abs() > 1e-5) {
        spec.camera.rotate_xyz_deg[0] += rot_xyz[0];
        spec.camera.rotate_xyz_deg[1] += rot_xyz[1];
        spec.camera.rotate_xyz_deg[2] += rot_xyz[2];
    }
    if let Some(ref tp) = tcl_path {
        let script = std::fs::read_to_string(tp)
            .with_context(|| format!("failed to read --tcl script: {tp}"))?;
        for line in script.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                spec.tcl_commands.push(trimmed.to_string());
            }
        }
    }
    if let Some(ref inline) = tcl_inline {
        for line in inline.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('#') {
                spec.tcl_commands.push(trimmed.to_string());
            }
        }
    }

    // 若既无任何输入文件也无无头任务，直接启动空白桌面工作台
    let has_any_scene_input = scene_src.is_some()
        || spec.inputs.structure.is_some()
        || spec.inputs.trajectory.is_some()
        || !spec.inputs.volumetric_cubes.is_empty()
        || !spec.tcl_commands.is_empty();

    if !is_headless_task {
        tracing::info!("MolNova v{} starting desktop window...", env!("CARGO_PKG_VERSION"));
        if has_any_scene_input {
            let bundle = PreparedSceneBundle::load_from_spec(spec, &base_dir, allow_external)?;
            molnova_app::run_with_prepared_scene(Some(bundle))?;
        } else {
            molnova_app::run()?;
        }
        return Ok(());
    }

    if subcmd_render && render_out.is_none() && scene_json.is_none() && diagnose_json.is_none() {
        bail!("'molnova render' requires --render-out <PATH> (or --out / --screenshot)");
    }

    let bundle = PreparedSceneBundle::load_from_spec(spec, &base_dir, allow_external)?;
    execute_headless_bundle(
        bundle,
        render_out.as_deref(),
        scene_json.as_deref(),
        diagnose_json.as_deref(),
    )
}

fn build_cpu_volume_from_entries(entries: &[LoadedVolumeEntry]) -> Option<CpuVolumeMesh> {
    if entries.is_empty() {
        return None;
    }
    let mut cpu_meshes = Vec::with_capacity(entries.len());
    for entry in entries {
        let m_opt = match entry.qc_mode {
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
        if let Some(cm) = m_opt {
            cpu_meshes.push(cm);
        }
    }
    CpuVolumeMesh::merge(&cpu_meshes)
}

fn execute_headless_bundle(
    bundle: PreparedSceneBundle,
    render_out: Option<&str>,
    scene_json: Option<&str>,
    diagnose_json: Option<&str>,
) -> Result<()> {
    let ctx = RenderContext::probe_headless()
        .context("No compatible GPU adapter/device found for headless rendering")?;
    let gpu_report = ctx.report.clone();

    let has_scene_data = !bundle.molecule.atoms.is_empty() || !bundle.loaded_volumes.is_empty();
    let empty_set = BTreeSet::new();
    let overrides = molnova_render::colors::CustomColorOverrides::default();

    let (gpu_scene, gpu_bonds, cartoon_mesh) = if !bundle.molecule.atoms.is_empty() {
        let (sc, bd) = molnova_app::layers::compile_layers_to_gpu(
            &ctx.device,
            &ctx.queue,
            &bundle.molecule,
            &bundle.resolved_layers,
            &overrides,
            None,
            &empty_set,
            &empty_set,
            false,
        )
        .context("failed to compile multi-layer molecular scene to GPU")?;
        let cm = molnova_app::layers::compile_cartoon_layers_to_gpu(
            &ctx.device,
            &bundle.molecule,
            &bundle.resolved_layers,
            &overrides,
            None,
            &empty_set,
            &empty_set,
        );
        (sc, Some(bd), cm)
    } else {
        let sc = molnova_render::GpuScene::upload(&ctx.device, &ctx.queue, &bundle.molecule)
            .context("failed to upload empty GPU scene")?;
        (sc, None, None)
    };

    let unit_cell_box = if bundle.spec.overlays.show_unit_cell
        && let Some(ref cell) = bundle.molecule.cell
    {
        let cell_col = srgb_to_linear_rgb(120, 130, 145);
        Some(GpuBondBuffer::from_unit_cell(&ctx.device, cell, cell_col))
    } else {
        None
    };

    let cpu_volume = build_cpu_volume_from_entries(&bundle.loaded_volumes);
    let gpu_volume = cpu_volume
        .as_ref()
        .and_then(|cm| GpuVolumeMesh::from_cpu_mesh(&ctx.device, cm));

    let bounds = if gpu_scene.atom_count > 0 {
        gpu_scene.bounds
    } else if let Some((mn, mx)) = bundle.molecule.bounding_box() {
        (
            [mn[0] as f32, mn[1] as f32, mn[2] as f32],
            [mx[0] as f32, mx[1] as f32, mx[2] as f32],
        )
    } else {
        gpu_scene.bounds
    };
    let center = [
        (bounds.0[0] + bounds.1[0]) * 0.5,
        (bounds.0[1] + bounds.1[1]) * 0.5,
        (bounds.0[2] + bounds.1[2]) * 0.5,
    ];
    let radius = (0.5
        * ((bounds.1[0] - bounds.0[0]).powi(2)
            + (bounds.1[1] - bounds.0[1]).powi(2)
            + (bounds.1[2] - bounds.0[2]).powi(2))
        .sqrt())
    .max(1.0);

    let bounds_val = if has_scene_data {
        json!({
            "min": bounds.0,
            "max": bounds.1,
            "center": center,
            "radius": radius,
        })
    } else {
        Value::Null
    };

    if let Some(out_str) = render_out {
        let out_path = Path::new(out_str);
        let [width, height] = bundle.spec.resolution;
        let dpi = bundle.spec.dpi;
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.config.shading_style = bundle.shading_style;
        renderer.config.ambient_ao = bundle.ambient_ao;
        renderer.config.specular_strength = bundle.specular_strength;
        renderer.config.multi_layer_baked = true;
        renderer.set_cartoon_mesh(cartoon_mesh);
        if let Some(az) = bundle.spec.lighting.key_light_azimuth_deg {
            renderer.config.key_light_azimuth_deg = az;
        }
        if let Some(el) = bundle.spec.lighting.key_light_elevation_deg {
            renderer.config.key_light_elevation_deg = el;
        }
        renderer.ssao_enabled = bundle.ssao_enabled;
        renderer
            .ssao_pass
            .set_sample_count(bundle.spec.lighting.ao_samples);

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
        // Tight publication framing after rotations (includes cartoon backbone, volumetric mesh & unit cell AABB)
        if has_scene_data && bundle.spec.camera.eye.is_none() && bundle.spec.camera.target.is_none()
        {
            let mut fit_min = bounds.0;
            let mut fit_max = bounds.1;
            if let Some((mmn, mmx)) = bundle.molecule.bounding_box() {
                for k in 0..3 {
                    fit_min[k] = fit_min[k].min(mmn[k] as f32);
                    fit_max[k] = fit_max[k].max(mmx[k] as f32);
                }
            }
            if let Some((vmn, vmx)) = cpu_volume.as_ref().and_then(|vm| vm.bounds()) {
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
            let left_reserve = if bundle.spec.overlays.show_colorbar && !bundle.loaded_volumes.is_empty() {
                0.15
            } else {
                0.0
            };
            renderer.camera.fit_bounds_tight(fit_min, fit_max, 0.80, left_reserve);
        }
        if let Some(z) = bundle.spec.camera.zoom_scale {
            renderer.camera.scale_view_by(z);
        }
        for cmd in &bundle.spec.tcl_commands {
            apply_headless_tcl_camera(cmd, &mut renderer.camera);
        }

        let ext = out_path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("png")
            .to_ascii_lowercase();
        let is_tiff = matches!(ext.as_str(), "tif" | "tiff");

        let mut rgba = if bundle.spec.lighting.use_pathtracer() {
            let (pt_atoms, mut pt_bonds, _) = if !bundle.molecule.atoms.is_empty() {
                molnova_app::layers::compile_layers_cpu(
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
            // Include crisp VESTA-style unit cell cylinders (a=red, b=green, c=blue) in path-traced crystal figures
            if bundle.spec.overlays.show_unit_cell
                && let Some(ref cell) = bundle.molecule.cell
            {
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
                let cell_r = (radius * 0.0055).clamp(0.025, 0.10);
                for (p0, p1, col) in [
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
                ] {
                    pt_bonds.push(molnova_render::bonds::BondInstance {
                        p0,
                        radius: cell_r,
                        p1,
                        flags: 0,
                        color0: col,
                        color1: col,
                    });
                }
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
            let pt_scene = PathTraceScene::from_geometry(
                &pt_atoms,
                1.0,
                &pt_bonds,
                cpu_volume.as_ref(),
                glossy_atoms,
            );
            let pipeline = PathTracerPipeline::new(&ctx.device);
            pipeline
                .render_rgba8(&ctx, &pt_scene, &renderer.camera, width, height, &pt_cfg)
                .with_context(|| {
                    format!(
                        "failed to path-trace publication offscreen image to {}",
                        out_path.display()
                    )
                })?
        } else {
            renderer
                .render_scene_offscreen_rgba8_with_dpi(
                    &ctx,
                    &gpu_scene,
                    gpu_bonds.as_ref(),
                    unit_cell_box.as_ref(),
                    gpu_volume.as_ref(),
                    (width, height),
                    transparent_bg,
                    Some(dpi),
                    None,
                )
                .with_context(|| {
                    format!(
                        "failed to render publication offscreen image to {}",
                        out_path.display()
                    )
                })?
        };

        let dark_canvas = matches!(
            bundle.background,
            ResolvedBackground::SolidRgb([r, g, b]) if (r as u32 + g as u32 + b as u32) < 360
        );
        let overlay_cfg =
            molnova_app::publication_overlay::PublicationOverlayConfig::from_headless_bundle(
                bundle.spec.overlays.show_colorbar,
                bundle.spec.overlays.show_scale_bar,
                bundle.spec.overlays.colorbar_unit.as_deref(),
                &bundle.loaded_volumes,
                dark_canvas,
            );
        if overlay_cfg.is_active() {
            molnova_app::publication_overlay::composite_publication_overlays(
                &mut rgba,
                width,
                height,
                &renderer.camera,
                &overlay_cfg,
            );
        }

        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        if is_tiff {
            let tiff_bytes =
                molnova_app::export_studio::encode_rgba8_tiff(&rgba, width, height, dpi)
                    .map_err(|e| anyhow::anyhow!("TIFF encoding failed: {e}"))?;
            std::fs::write(out_path, tiff_bytes)?;
        } else {
            encode_rgba8_png_with_dpi(&rgba, width, height, Some(dpi), out_path)
                .map_err(|e| anyhow::anyhow!("PNG encoding failed: {e}"))?;
        }

        if !out_path.is_file() {
            bail!("rendered output file was not generated: {}", out_path.display());
        }
    }

    let cube_meta_val = if let Some(first_v) = bundle.loaded_volumes.first() {
        json!({
            "file": first_v.resolved_surface_path.display().to_string(),
            "color_cube": first_v.resolved_color_path.as_ref().map(|p| p.display().to_string()),
            "dims": first_v.surface_grid.dims,
            "isovalue": first_v.spec.isovalue,
            "value_min": first_v.surface_grid.min_value,
            "value_max": first_v.surface_grid.max_value,
            "range_au": first_v.range_au,
            "overlap_ratio": first_v.overlap_ratio,
            "surface_count": bundle.loaded_volumes.len(),
        })
    } else {
        Value::Null
    };

    if let Some(target) = scene_json {
        let mut element_counts = std::collections::BTreeMap::new();
        for &el in &bundle.molecule.atoms.elements {
            *element_counts
                .entry(el.element().symbol.to_string())
                .or_insert(0) += 1;
        }
        let scene_payload = json!({
            "schema": SCENE_SCHEMA_V1,
            "file": bundle.source_path.as_ref().map(|p| p.display().to_string()),
            "sha256": bundle.source_sha256,
            "atom_count": bundle.molecule.atom_count(),
            "bond_count": bundle.molecule.bond_count(),
            "bounds": bounds_val,
            "xyz_milli_A_sha256": bundle.molecule.xyz_milli_a_sha256(),
            "element_counts": element_counts,
            "trajectory": bundle.trajectory_meta,
            "cube": cube_meta_val,
            "layer_count": bundle.resolved_layers.len(),
            "resolution": bundle.spec.resolution,
            "dpi": bundle.spec.dpi,
            "renderer": if bundle.spec.lighting.use_pathtracer() { "pathtrace" } else { "raster" },
            "pathtrace_spp": if bundle.spec.lighting.use_pathtracer() {
                json!(bundle.spec.lighting.effective_spp())
            } else {
                Value::Null
            },
        });
        write_json_target(target, &scene_payload)?;
    }

    if let Some(diag_target) = diagnose_json {
        let atom_val = if bundle.source_path.is_some() {
            json!(bundle.molecule.atom_count())
        } else {
            Value::Null
        };
        let bond_val = if bundle.source_path.is_some() {
            json!(bundle.molecule.bond_count())
        } else {
            Value::Null
        };
        let diag_payload = json!({
            "status": "GPU_PROBED",
            "open_path": bundle.source_path.as_ref().map(|p| p.display().to_string()),
            "source_sha256": bundle.source_sha256,
            "atom_count": atom_val,
            "bond_count": bond_val,
            "gpu": gpu_report.to_json_value(),
            "screenshot_path": render_out,
            "bounds": bounds_val,
            "trajectory": bundle.trajectory_meta,
            "cube": cube_meta_val,
        });
        write_json_target(diag_target, &diag_payload)?;
    }

    Ok(())
}

fn apply_headless_tcl_camera(script: &str, camera: &mut molnova_render::camera::Camera) {
    for raw_line in script.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() >= 4
            && tokens[0].eq_ignore_ascii_case("rotate")
            && tokens[2].eq_ignore_ascii_case("by")
            && let Ok(deg) = tokens[3].parse::<f32>()
        {
            match tokens[1].to_ascii_lowercase().as_str() {
                "x" => camera.rotate_around_axis_deg([1.0, 0.0, 0.0], deg),
                "y" => camera.rotate_around_axis_deg([0.0, 1.0, 0.0], deg),
                "z" => camera.rotate_around_axis_deg([0.0, 0.0, 1.0], deg),
                _ => {}
            }
        } else if tokens.len() >= 3
            && tokens[0].eq_ignore_ascii_case("scale")
            && tokens[1].eq_ignore_ascii_case("by")
            && let Ok(factor) = tokens[2].parse::<f32>()
        {
            camera.scale_view_by(factor);
        }
    }
}

fn read_text_or_stdin(src: &str) -> Result<String> {
    if src == "-" {
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        Ok(buf)
    } else {
        Ok(std::fs::read_to_string(src)?)
    }
}

fn write_json_target(target: &str, payload: &Value) -> Result<()> {
    let text = serde_json::to_string_pretty(payload)?;
    if target == "-" {
        println!("{text}");
    } else {
        let p = Path::new(target);
        if let Some(parent) = p.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(p, format!("{text}\n"))?;
    }
    Ok(())
}
