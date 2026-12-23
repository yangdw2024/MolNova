//! MolNova 桌面应用入口与 Headless CLI / JSON IPC 驱动
//!
//! 支持交互式 GUI 启动与面向 MolForge / WaveCraft / GROMACS-GUI 的无头/离屏渲染与生态 IPC：
//! `molnova --open <PATH> [--traj <XTC> --frame <N>] [--cube <CUB> --iso <VAL>] [--tcl <SCRIPT>] [--ipc-json <REQ.json>] --screenshot <PNG>`

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::{Context, Result, bail};
use molnova_core::sha256::sha256_file;
use molnova_render::{GpuScene, RenderContext, SceneRenderer};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read;
use std::path::Path;
use std::process::ExitCode;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Default, Deserialize)]
struct IpcRequest {
    open: Option<String>,
    traj: Option<String>,
    frame: Option<usize>,
    cube: Option<String>,
    iso: Option<f32>,
    tcl: Option<String>,
    tcl_inline: Option<String>,
    screenshot: Option<String>,
    diagnose_json: Option<String>,
    scene_json: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
    rotate_x_deg: Option<f32>,
    rotate_y_deg: Option<f32>,
    rotate_z_deg: Option<f32>,
}

fn print_help() {
    println!(
        "molnova - MolNova v{} Native GPU Molecular Visualizer & Headless CLI\n\n\
         USAGE:\n\
           molnova [OPTIONS]\n\n\
         OPTIONS:\n\
           --open <PATH>              Open and load molecular file (.pdb/.gro/.xyz/.mol/.cub)\n\
           --traj <PATH>              Load MD trajectory (.xtc/.gro) alongside --open\n\
           --frame <USIZE>            Seek trajectory to 0-based frame index (default: 0)\n\
           --cube <PATH>              Load Gaussian Cube volumetric grid (.cub/.cube)\n\
           --iso <F32>                Isosurface threshold for --cube (default: 0.02)\n\
           --tcl <SCRIPT_PATH>        Execute VMD-Tcl camera/style script in headless mode\n\
           --ipc-json <PATH|->        Read JSON IPC batch request from file or '-' (stdin)\n\
           --screenshot <PNG_PATH>    Render offscreen frame and save as PNG\n\
           --diagnose-json <PATH|->   Output GPU & hardware diagnostic report JSON\n\
           --scene-json <PATH|->      Output scene metadata, trajectory & cube JSON\n\
           --width <U32>              Viewport render width (default: 1024)\n\
           --height <U32>             Viewport render height (default: 768)\n\
           -h, --help                 Display this help message\n",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> ExitCode {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .with_ansi(!cfg!(windows))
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
    let mut traj_path: Option<String> = None;
    let mut frame_idx: usize = 0;
    let mut cube_path: Option<String> = None;
    let mut iso_val: f32 = 0.02;
    let mut tcl_path: Option<String> = None;
    let mut tcl_inline: Option<String> = None;
    let mut ipc_json: Option<String> = None;
    let mut diagnose_json: Option<String> = None;
    let mut scene_json: Option<String> = None;
    let mut screenshot_path: Option<String> = None;
    let mut width = 1024u32;
    let mut height = 768u32;
    let mut rot_xyz = [0.0f32; 3];

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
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
                frame_idx = args.get(i).context("--frame requires a usize")?.parse()?;
            }
            "--cube" => {
                i += 1;
                cube_path = Some(args.get(i).context("--cube requires a path")?.clone());
            }
            "--iso" => {
                i += 1;
                iso_val = args.get(i).context("--iso requires a float")?.parse()?;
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
            arg if !arg.starts_with('-') && open_path.is_none() => {
                open_path = Some(arg.to_string());
            }
            unknown => bail!("unknown argument: '{unknown}'"),
        }
        i += 1;
    }

    // 合并 JSON IPC 请求（供 MolForge / WaveCraft / GROMACS-GUI 一键调用）
    if let Some(ref ipc_src) = ipc_json {
        let raw = if ipc_src == "-" {
            let mut buf = String::new();
            std::io::stdin().read_to_string(&mut buf)?;
            buf
        } else {
            std::fs::read_to_string(ipc_src)
                .with_context(|| format!("failed to read --ipc-json file: {ipc_src}"))?
        };
        let req: IpcRequest = serde_json::from_str(&raw).context("invalid --ipc-json payload")?;
        if open_path.is_none() {
            open_path = req.open;
        }
        if traj_path.is_none() {
            traj_path = req.traj;
        }
        if let Some(f) = req.frame {
            frame_idx = f;
        }
        if cube_path.is_none() {
            cube_path = req.cube;
        }
        if let Some(iso) = req.iso {
            iso_val = iso;
        }
        if tcl_path.is_none() {
            tcl_path = req.tcl;
        }
        tcl_inline = req.tcl_inline;
        if screenshot_path.is_none() {
            screenshot_path = req.screenshot;
        }
        if diagnose_json.is_none() {
            diagnose_json = req.diagnose_json;
        }
        if scene_json.is_none() {
            scene_json = req.scene_json;
        }
        if let Some(w) = req.width {
            width = w;
        }
        if let Some(h) = req.height {
            height = h;
        }
        rot_xyz[0] = req.rotate_x_deg.unwrap_or(0.0);
        rot_xyz[1] = req.rotate_y_deg.unwrap_or(0.0);
        rot_xyz[2] = req.rotate_z_deg.unwrap_or(0.0);
    }

    if !iso_val.is_finite() {
        bail!("--iso must be a finite floating-point number, got {iso_val}");
    }

    let is_headless_task = screenshot_path.is_some()
        || diagnose_json.is_some()
        || scene_json.is_some()
        || ipc_json.is_some();

    if !is_headless_task
        && (traj_path.is_some() || cube_path.is_some() || tcl_path.is_some())
    {
        bail!(
            "--traj, --cube, and --tcl require headless mode (pass --screenshot, --scene-json, --diagnose-json, or --ipc-json)"
        );
    }

    if is_headless_task {
        if open_path.is_none() && (traj_path.is_some() || cube_path.is_some()) {
            bail!("--traj and --cube require --open <PATH> to specify the molecular topology");
        }
        let mut source_sha256 = Value::Null;
        let mut atom_count_val = Value::Null;
        let mut bond_count_val = Value::Null;
        let mut bounds_val = Value::Null;
        let mut traj_meta_val = Value::Null;
        let mut cube_meta_val = Value::Null;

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

            let mut mol = molnova_io::load::load_file(p)
                .with_context(|| format!("failed to parse molecular file: {}", p.display()))?;
            mol.validate()
                .with_context(|| "molecule validation failed")?;

            // 可选：加载轨迹并定位到指定帧
            if let Some(ref traj_str) = traj_path {
                let tp = Path::new(traj_str);
                let ext = tp
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let (total_frames, frame) = match ext.as_str() {
                    "xtc" => {
                        let mut reader = molnova_science::XtcReader::open(tp).with_context(|| {
                            format!("failed to open XTC trajectory: {}", tp.display())
                        })?;
                        let n = reader.frame_count();
                        if n == 0 || frame_idx >= n {
                            bail!(
                                "--frame {frame_idx} out of range for XTC trajectory (total frames: {n})"
                            );
                        }
                        let f = reader
                            .read_frame(frame_idx)
                            .with_context(|| format!("failed to read XTC frame {frame_idx}"))?;
                        (n, f)
                    }
                    "gro" => {
                        let mut reader =
                            molnova_science::GroTrajectory::open(tp).with_context(|| {
                                format!("failed to open GRO trajectory: {}", tp.display())
                            })?;
                        let n = reader.frame_count();
                        if n == 0 || frame_idx >= n {
                            bail!(
                                "--frame {frame_idx} out of range for GRO trajectory (total frames: {n})"
                            );
                        }
                        let f = reader
                            .read_frame(frame_idx)
                            .with_context(|| format!("failed to read GRO frame {frame_idx}"))?;
                        (n, f)
                    }
                    other => {
                        bail!(
                            "unsupported --traj format '.{other}' (supported headless trajectory formats: .xtc, .gro)"
                        );
                    }
                };
                if frame.positions.len() as u64 != mol.atom_count() {
                    bail!(
                        "topology/trajectory atom-count mismatch: topology has {} atoms, trajectory frame {} has {} atoms",
                        mol.atom_count(),
                        frame_idx,
                        frame.positions.len()
                    );
                }
                mol.atoms.positions = frame
                    .positions
                    .iter()
                    .flat_map(|p| [p[0] as f64, p[1] as f64, p[2] as f64])
                    .collect();
                traj_meta_val = json!({
                    "file": tp.display().to_string(),
                    "frame_count": total_frames,
                    "active_frame": frame_idx,
                    "time_ps": frame.time_ps,
                });
            }

            // 可选：加载 Gaussian Cube 体数据网格元信息
            if let Some(ref c_str) = cube_path {
                let cp = Path::new(c_str);
                let (dims, vmin, vmax) = parse_cube_summary(cp)
                    .with_context(|| format!("failed to parse Gaussian Cube: {}", cp.display()))?;
                cube_meta_val = json!({
                    "file": cp.display().to_string(),
                    "dims": dims,
                    "isovalue": iso_val,
                    "value_min": vmin,
                    "value_max": vmax,
                });
            }

            let atom_count = mol.atom_count();
            let bond_count = mol.bond_count();
            atom_count_val = json!(atom_count);
            bond_count_val = json!(bond_count);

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

            // 若要求截图，应用视角旋转 / Tcl 脚本并离屏渲染
            if let Some(ref sc_path_str) = screenshot_path {
                let sc_path = Path::new(sc_path_str);
                let mut renderer = SceneRenderer::new(&ctx);
                renderer.camera.fit_bounds(bounds.0, bounds.1);
                if rot_xyz[0].abs() > 1e-4 {
                    renderer.camera.rotate_around_axis_deg([1.0, 0.0, 0.0], rot_xyz[0]);
                }
                if rot_xyz[1].abs() > 1e-4 {
                    renderer.camera.rotate_around_axis_deg([0.0, 1.0, 0.0], rot_xyz[1]);
                }
                if rot_xyz[2].abs() > 1e-4 {
                    renderer.camera.rotate_around_axis_deg([0.0, 0.0, 1.0], rot_xyz[2]);
                }

                // 执行可选的 VMD-Tcl 视角指令（支持 rotate x/y/z by <deg> 与 scale by <f>）
                let tcl_script = if let Some(ref tp) = tcl_path {
                    Some(
                        std::fs::read_to_string(tp)
                            .with_context(|| format!("failed to read --tcl script: {tp}"))?,
                    )
                } else {
                    tcl_inline.clone()
                };
                if let Some(script) = tcl_script {
                    apply_headless_tcl_camera(&script, &mut renderer.camera);
                }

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
                    "trajectory": traj_meta_val,
                    "cube": cube_meta_val,
                });
                write_json_target(target, &scene_payload)?;
            }
        } else if let Some(ref sc_path_str) = screenshot_path {
            let sc_path = Path::new(sc_path_str);
            let mut renderer = SceneRenderer::new(&ctx);
            let dummy_mol = molnova_core::molecule::Molecule::new();
            let dummy_scene = GpuScene::upload(&ctx.device, &ctx.queue, &dummy_mol)?;
            renderer.render_scene_offscreen(&ctx, &dummy_scene, (width, height), Some(sc_path))?;
        }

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
                "trajectory": traj_meta_val,
                "cube": cube_meta_val,
            });
            write_json_target(diag_target, &diag_payload)?;
        }

        return Ok(());
    }

    tracing::info!("MolNova v{} starting desktop window...", env!("CARGO_PKG_VERSION"));
    molnova_app::run_with_initial_file(open_path.map(std::path::PathBuf::from))?;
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

fn parse_cube_summary(path: &Path) -> Result<([usize; 3], f32, f32)> {
    let text = std::fs::read_to_string(path)?;
    let mut lines = text.lines();
    let _c1 = lines.next().context("cube missing comment line 1")?;
    let _c2 = lines.next().context("cube missing comment line 2")?;
    let l3 = lines.next().context("cube missing atom count line")?;
    let raw_natoms = l3
        .split_whitespace()
        .next()
        .context("cube missing natoms")?
        .parse::<isize>()?;
    let is_mo_cube = raw_natoms < 0;
    let natoms = raw_natoms.unsigned_abs();
    let mut dims = [0usize; 3];
    for d in &mut dims {
        let axis_line = lines.next().context("cube missing axis line")?;
        *d = axis_line
            .split_whitespace()
            .next()
            .context("cube missing axis count")?
            .parse::<isize>()?
            .unsigned_abs();
    }
    if dims.contains(&0) {
        bail!("cube grid has zero dimension: {dims:?}");
    }
    for _ in 0..natoms {
        let _ = lines.next();
    }
    if is_mo_cube {
        // Skip Gaussian MO orbital index header line(s): first integer is NMO
        if let Some(mo_line) = lines.next() {
            let mut toks = mo_line.split_whitespace();
            if let Some(nmo_str) = toks.next()
                && let Ok(nmo) = nmo_str.parse::<usize>()
            {
                let mut seen = toks.count();
                while seen < nmo {
                    match lines.next() {
                        Some(extra) => seen += extra.split_whitespace().count(),
                        None => break,
                    }
                }
            }
        }
    }
    let mut vmin = f32::INFINITY;
    let mut vmax = f32::NEG_INFINITY;
    let mut count = 0usize;
    for line in lines {
        for tok in line.split_whitespace() {
            if let Ok(v) = tok.parse::<f32>()
                && v.is_finite()
            {
                vmin = vmin.min(v);
                vmax = vmax.max(v);
                count += 1;
            }
        }
    }
    if count == 0 || !vmin.is_finite() || !vmax.is_finite() {
        bail!("cube file contains no finite voxel scalar values");
    }
    Ok((dims, vmin, vmax))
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
