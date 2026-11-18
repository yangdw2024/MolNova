//! MolNova 桌面应用入口与 CLI smoke-render 驱动
//!
//! 支持交互式 GUI 启动与无头/离屏 smoke 验收参数：
//! `molnova.exe --open <PATH> --screenshot <PNG> --diagnose-json <JSON> --scene-json <JSON>`

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Context, Result, bail};
use molnova_core::sha256::sha256_file;
use molnova_render::{GpuScene, RenderContext, SceneRenderer};
use serde_json::{Value, json};
use std::path::Path;
use std::process::ExitCode;
use tracing_subscriber::EnvFilter;

fn print_help() {
    println!(
        "molnova - MolNova v4.2 Molecular Visualization\n\n\
         USAGE:\n\
           molnova [OPTIONS]\n\n\
         OPTIONS:\n\
           --open <PATH>              Open and load molecular file (.pdb or .gro)\n\
           --screenshot <PNG_PATH>    Render offscreen frame and save as PNG\n\
           --diagnose-json <PATH>     Output GPU & hardware diagnostic report JSON (or '-' for stdout)\n\
           --scene-json <PATH>        Output scene metadata & atom count JSON (or '-' for stdout)\n\
           --width <U32>              Viewport render width (default: 1024)\n\
           --height <U32>             Viewport render height (default: 768)\n\
           -h, --help                 Display this help message\n"
    );
}

fn main() -> ExitCode {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .try_init();

    match dispatch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return Ok(());
    }

    let mut open_path: Option<String> = None;
    let mut diagnose_json: Option<String> = None;
    let mut scene_json: Option<String> = None;
    let mut screenshot_path: Option<String> = None;
    let mut width = 1024u32;
    let mut height = 768u32;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--open" => {
                i += 1;
                open_path = Some(args.get(i).context("--open requires a path")?.clone());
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
            "--screenshot" => {
                i += 1;
                screenshot_path = Some(
                    args.get(i)
                        .context("--screenshot requires a PNG path")?
                        .clone(),
                );
            }
            "--width" => {
                i += 1;
                width = args.get(i).context("--width requires a value")?.parse()?;
            }
            "--height" => {
                i += 1;
                height = args.get(i).context("--height requires a value")?.parse()?;
            }
            unknown => bail!("unknown argument: '{unknown}'"),
        }
        i += 1;
    }

    // 若指定了非交互式参数（--screenshot / --diagnose-json / --scene-json），执行无头/离屏任务并退出
    let is_headless_task =
        screenshot_path.is_some() || diagnose_json.is_some() || scene_json.is_some();

    if is_headless_task {
        let mut source_sha256 = Value::Null;
        let mut atom_count_val = Value::Null;
        let mut bond_count_val = Value::Null;
        let mut bounds_val = Value::Null;

        let ctx = RenderContext::probe_headless()
            .context("No compatible GPU adapter/device found for headless rendering")?;
        let gpu_report = ctx.report.clone();

        if let Some(ref p_str) = open_path {
            let p = Path::new(p_str);
            let meta = std::fs::metadata(p)
                .with_context(|| format!("failed to stat --open file: {}", p.display()))?;
            if !meta.is_file() || meta.len() == 0 {
                bail!(
                    "--open file is empty or not a regular file: {}",
                    p.display()
                );
            }

            source_sha256 = Value::String(sha256_file(p)?);

            // 解析分子
            let mol = molnova_io::load::load_file(p)
                .with_context(|| format!("failed to parse molecular file: {}", p.display()))?;
            mol.validate()
                .with_context(|| "molecule validation failed")?;

            let atom_count = mol.atom_count();
            let bond_count = mol.bond_count();
            atom_count_val = json!(atom_count);
            bond_count_val = json!(bond_count);

            // 上传至 GPU
            let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol)
                .context("failed to upload molecular scene to GPU")?;

            let bounds = gpu_scene.bounds;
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

            bounds_val = json!({
                "min": bounds.0,
                "max": bounds.1,
                "center": center,
                "radius": radius,
            });

            // 若要求截图，进行离屏渲染
            if let Some(ref sc_path_str) = screenshot_path {
                let sc_path = Path::new(sc_path_str);
                let mut renderer = SceneRenderer::new(&ctx);
                renderer.camera.fit_bounds(bounds.0, bounds.1);
                renderer
                    .render_scene_offscreen(&ctx, &gpu_scene, (width, height), Some(sc_path))
                    .with_context(|| {
                        format!(
                            "failed to render offscreen screenshot to {}",
                            sc_path.display()
                        )
                    })?;

                if !sc_path.is_file() {
                    bail!("screenshot file was not generated: {}", sc_path.display());
                }
            }

            // 输出 scene-json
            if let Some(ref target) = scene_json {
                let mut element_counts = std::collections::BTreeMap::new();
                for &el in &mol.atoms.elements {
                    *element_counts
                        .entry(el.element().symbol.to_string())
                        .or_insert(0) += 1;
                }
                let xyz_sha = mol.xyz_milli_a_sha256();
                let scene_payload = json!({
                    "file": p.display().to_string(),
                    "sha256": source_sha256,
                    "atom_count": atom_count,
                    "bond_count": bond_count,
                    "bounds": bounds_val,
                    "xyz_milli_A_sha256": xyz_sha,
                    "element_counts": element_counts,
                });
                write_json_target(target, &scene_payload)?;
            }
        } else if let Some(ref sc_path_str) = screenshot_path {
            // 没有输入文件但请求截图（清屏背景）
            let sc_path = Path::new(sc_path_str);
            let mut renderer = SceneRenderer::new(&ctx);
            let dummy_mol = molnova_core::molecule::Molecule::new();
            let dummy_scene = GpuScene::upload(&ctx.device, &ctx.queue, &dummy_mol)?;
            renderer.render_scene_offscreen(&ctx, &dummy_scene, (width, height), Some(sc_path))?;
        }

        // 输出 diagnose-json
        if let Some(ref diag_target) = diagnose_json {
            let diag_payload = json!({
                "status": "GPU_PROBED",
                "open_path": open_path,
                "source_sha256": source_sha256,
                "atom_count": atom_count_val,
                "bond_count": bond_count_val,
                "gpu": gpu_report.to_json_value(),
                "screenshot_path": screenshot_path,
                "bounds": bounds_val,
            });
            write_json_target(diag_target, &diag_payload)?;
        }

        return Ok(());
    }

    // 交互模式启动
    tracing::info!("MolNova v4.2 starting desktop window...");
    molnova_app::run()?;
    Ok(())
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
