//! MolNova Bench — 性能基准与诊断工具

use molnova_bench::inspect;

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::path::Path;
use std::process::ExitCode;

fn print_root_help() {
    println!(
        "mnbench - MolNova benchmark & diagnostics\n\n\
         SUBCOMMANDS:\n\
           inspect       Inspect molecular file metadata, SHA-256, and statistics\n\
           verify        Verify molecular file against golden reference JSON or seed oracle\n\
           generate      Generate deterministic streaming .mnov / .mnov_stream dataset (up to 100M)\n\
           render        Run headless GPU render benchmark\n\
           render-bench  Run reproducible static-camera GPU render benchmark\n\
           memory        Measure CPU PrivateBytes & WorkingSet footprint\n\
           stress        Run 10M/100M out-of-core stress test (pending P4-12)\n\n\
         Run `mnbench <subcommand> --help` for subcommand options."
    );
}

fn print_inspect_help() {
    println!(
        "mnbench inspect - Inspect molecular file\n\n\
         OPTIONS:\n\
           -i, --input <PATH>        Input molecular file (PDB/GRO)\n\
           -f, --format <text|json>  Output format (default: text)\n\
           -h, --help                Show this help message"
    );
}

fn print_verify_help() {
    println!(
        "mnbench verify - Verify input file against golden reference\n\n\
         OPTIONS:\n\
           -i, --input <PATH>        Input molecular file (PDB/GRO)\n\
           -r, --reference <JSON>    Frozen golden reference JSON path\n\
           -h, --help                Show this help message"
    );
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let wants_json = args
        .windows(2)
        .any(|w| (w[0] == "--format" || w[0] == "-f") && w[1] == "json");

    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if wants_json {
                let err_json = json!({
                    "status": "ERROR",
                    "error": format!("{err:#}"),
                });
                eprintln!(
                    "{}",
                    serde_json::to_string_pretty(&err_json).unwrap_or_default()
                );
            } else {
                eprintln!("error: {err:#}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<()> {
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        print_root_help();
        return Ok(());
    }

    match args[0].as_str() {
        "inspect" => cmd_inspect(&args[1..]),
        "verify" => cmd_verify(&args[1..]),
        "generate" => cmd_generate(&args[1..]),
        "render" => cmd_render(&args[1..]),
        "render-bench" => cmd_render_bench(&args[1..]),
        "memory" => cmd_memory(&args[1..]),
        "stress" => cmd_unimplemented("stress", &args[1..]),
        other => bail!("unknown subcommand: '{other}'"),
    }
}

fn cmd_unimplemented(name: &str, args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "mnbench {name} - NOT YET IMPLEMENTED\n\n\
             This subcommand returns non-zero with status=UNVERIFIED until its phase is completed."
        );
        return Ok(());
    }
    let payload = json!({
        "subcommand": name,
        "status": "UNVERIFIED",
        "elapsed_ms": Value::Null,
        "peak_private_bytes": Value::Null,
        "gpu": Value::Null,
    });
    println!("{}", serde_json::to_string_pretty(&payload)?);
    bail!("subcommand '{name}' is UNVERIFIED (not yet implemented)")
}

fn cmd_inspect(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_inspect_help();
        return Ok(());
    }

    let mut input: Option<String> = None;
    let mut format = "text".to_string();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "-i" => {
                i += 1;
                let val = args.get(i).context("--input requires a path")?;
                input = Some(val.clone());
            }
            "--format" | "-f" => {
                i += 1;
                let val = args.get(i).context("--format requires text|json")?;
                if val != "text" && val != "json" {
                    bail!("unsupported format: '{val}'");
                }
                format = val.clone();
            }
            unknown => bail!("unknown option for inspect: '{unknown}'"),
        }
        i += 1;
    }

    let input_path = input.context("missing required --input <PATH>")?;
    let path = Path::new(&input_path);
    let payload = inspect::inspect_to_json(path)?;

    if format == "json" {
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!("path: {}", payload["path"].as_str().unwrap_or(""));
        println!("format: {}", payload["format"].as_str().unwrap_or(""));
        println!("atom_count: {}", payload["atom_count"]);
        println!(
            "source_sha256: {}",
            payload["source_sha256"].as_str().unwrap_or("")
        );
        println!(
            "xyz_milli_A_sha256: {}",
            payload["xyz_milli_A_sha256"].as_str().unwrap_or("")
        );
        if let Some(i_cnt) = payload["element_counts"].get("I") {
            println!("iodine_atoms: {}", i_cnt);
        }
        println!("resolved_bond_count: {}", payload["resolved_bond_count"]);
        println!("ambiguous_bond_count: {}", payload["ambiguous_bond_count"]);
        println!("elapsed_ms: {}", payload["elapsed_ms"]);
    }

    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_verify_help();
        return Ok(());
    }

    let mut input: Option<String> = None;
    let mut reference: Option<String> = None;
    let mut random_samples: Option<usize> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--input" | "-i" => {
                i += 1;
                let val = args.get(i).context("--input requires a path")?;
                input = Some(val.clone());
            }
            "--reference" | "-r" => {
                i += 1;
                let val = args.get(i).context("--reference requires a JSON path")?;
                reference = Some(val.clone());
            }
            "--random-samples" => {
                i += 1;
                let val = args.get(i).context("--random-samples requires a count")?;
                random_samples = Some(val.parse().context("invalid --random-samples")?);
            }
            unknown => bail!("unknown option for verify: '{unknown}'"),
        }
        i += 1;
    }

    let input_path = input.context("missing required --input <PATH>")?;
    if let Some(samples) = random_samples {
        let verified_count = molnova_bench::fixtures::verify_random_samples(
            Path::new(&input_path),
            samples,
            0x4D4F_4C4E_4F56_4100,
        )?;
        println!("STREAM SAMPLES VERIFIED: {verified_count} samples OK");
        return Ok(());
    }
    let ref_path = reference.context("missing required --reference <JSON_PATH>")?;

    let verified = inspect::verify_against_reference(Path::new(&input_path), Path::new(&ref_path))?;
    println!(
        "GOLDEN VERIFIED ({}, atoms={}): {}",
        verified["format"].as_str().unwrap_or(""),
        verified["atom_count"],
        verified["xyz_milli_A_sha256"].as_str().unwrap_or("")
    );
    Ok(())
}

fn cmd_render(args: &[String]) -> Result<()> {
    let mut scene: Option<String> = None;
    let mut frames: usize = 30;
    let mut width: u32 = 1920;
    let mut height: u32 = 1080;
    let mut screenshot: Option<String> = None;
    let mut format = "json";

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                println!(
                    "mnbench render - Run headless 1080p GPU render benchmark\n\n\
                     OPTIONS:\n\
                       --scene <PATH>         Input molecular file (PDB/GRO)\n\
                       --frames <N>           Number of frames to benchmark (default: 30)\n\
                       --width <W>            Viewport width (default: 1920)\n\
                       --height <H>           Viewport height (default: 1080)\n\
                       --screenshot <PATH>    Save final rendered frame PNG\n\
                       -f, --format <text|json> Output format (default: json)"
                );
                return Ok(());
            }
            "--scene" => {
                i += 1;
                scene = Some(args.get(i).context("missing value for --scene")?.clone());
            }
            "--frames" => {
                i += 1;
                frames = args
                    .get(i)
                    .context("missing value for --frames")?
                    .parse()
                    .context("invalid --frames")?;
            }
            "--width" => {
                i += 1;
                width = args
                    .get(i)
                    .context("missing value for --width")?
                    .parse()
                    .context("invalid --width")?;
            }
            "--height" => {
                i += 1;
                height = args
                    .get(i)
                    .context("missing value for --height")?
                    .parse()
                    .context("invalid --height")?;
            }
            "--screenshot" => {
                i += 1;
                screenshot = Some(
                    args.get(i)
                        .context("missing value for --screenshot")?
                        .clone(),
                );
            }
            "-f" | "--format" => {
                i += 1;
                let v = args.get(i).context("missing value for --format")?;
                format = match v.as_str() {
                    "text" => "text",
                    "json" => "json",
                    other => bail!("unsupported format '{other}'"),
                };
            }
            unknown => bail!("unknown option for render: '{unknown}'"),
        }
        i += 1;
    }

    let scene_path = scene.context("missing required --scene <PATH>")?;
    let stats = molnova_bench::render::run_render_benchmark(
        Path::new(&scene_path),
        frames,
        width,
        height,
        screenshot.as_deref().map(Path::new),
    )?;

    if format == "json" {
        println!("{}", serde_json::to_string_pretty(&stats)?);
    } else {
        println!(
            "RENDER BENCHMARK: atoms={}, res={}x{}, p50={:.2}ms, p95={:.2}ms, fps={:.2}, gpu={} ({})",
            stats.visible_atom_count,
            stats.width,
            stats.height,
            stats.p50_ms,
            stats.p95_ms,
            stats.fps,
            stats.adapter_name,
            stats.backend
        );
    }
    Ok(())
}

fn cmd_render_bench(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "mnbench render-bench - Reproducible static-camera GPU render benchmark (P2-11)\n\n\
             OPTIONS:\n\
               --fixture <PATH>       Input molecular file (PDB/GRO)\n\
               --camera-json <PATH>   Camera pose preset JSON path\n\
               --resolution <WxH>     Viewport resolution (e.g. 1280x720, default: 640x480)\n\
               --preset <NAME>        Preset name (default: front_default)\n\
               --output-json <PATH>   Write full JSON benchmark report to file\n\
               --screenshot <PATH>    Save final rendered frame PNG\n\
               --frames <N>           Number of timed frames (default: 10)"
        );
        return Ok(());
    }
    let parsed = molnova_bench::render::RenderBenchArgs::parse(args)?;
    let (report, _pixels) = molnova_bench::render::run_reproducible_render_bench(&parsed)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

fn cmd_generate(args: &[String]) -> Result<()> {
    let mut atoms: u64 = 1_000_000;
    let mut seed: u64 = 42;
    let mut out: Option<String> = None;
    let mut available_disk_bytes: Option<u64> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                println!(
                    "mnbench generate - Generate deterministic streaming .mnov / .mnov_stream dataset\n\n\
                     OPTIONS:\n\
                       --atoms <N>                 Number of atoms (0, 1, 65536, 65537, 100000000)\n\
                       --seed <S>                  Deterministic PRNG seed (default: 42)\n\
                       --out <PATH>                Output *.mnov or *.mnov_stream path\n\
                       --available-disk-bytes <B>  Optional disk space cap (returns BLOCKED_DISK if insufficient)"
                );
                return Ok(());
            }
            "--atoms" => {
                i += 1;
                atoms = args
                    .get(i)
                    .context("missing value for --atoms")?
                    .parse()
                    .context("invalid --atoms")?;
            }
            "--seed" => {
                i += 1;
                seed = args
                    .get(i)
                    .context("missing value for --seed")?
                    .parse()
                    .context("invalid --seed")?;
            }
            "--out" | "-o" => {
                i += 1;
                out = Some(args.get(i).context("missing value for --out")?.clone());
            }
            "--available-disk-bytes" => {
                i += 1;
                available_disk_bytes = Some(
                    args.get(i)
                        .context("missing value for --available-disk-bytes")?
                        .parse()
                        .context("invalid --available-disk-bytes")?,
                );
            }
            unknown => bail!("unknown option for generate: '{unknown}'"),
        }
        i += 1;
    }

    let out_path = out.context("missing required --out <PATH>")?;
    let path = Path::new(&out_path);
    if let Some(avail) = available_disk_bytes {
        let tiled = path
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mnov"));
        molnova_bench::fixtures::check_disk_budget(atoms, tiled, avail)?;
    }
    let manifest = molnova_bench::fixtures::generate_streaming_dataset(path, atoms, seed)?;
    println!("{}", serde_json::to_string_pretty(&manifest)?);
    Ok(())
}

fn cmd_memory(args: &[String]) -> Result<()> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!(
            "mnbench memory - Sample real Windows process PrivateBytes & WorkingSet\n\n\
             OPTIONS:\n\
               -h, --help    Show this help message"
        );
        return Ok(());
    }
    let mem = molnova_bench::metrics::ProcessMemoryMetrics::sample();
    println!("{}", serde_json::to_string_pretty(&mem)?);
    Ok(())
}
