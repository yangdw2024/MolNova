//! MolNova 桌面应用入口

use anyhow::{Context, Result, bail};
use molnova_core::sha256::sha256_file;
use serde_json::{Value, json};
use std::path::Path;
use std::process::ExitCode;
use tracing_subscriber::EnvFilter;

fn print_help() {
    println!(
        "molnova - MolNova v4.2 Molecular Visualization\n\n\
         USAGE:\n\
           molnova [--open <PATH>] [--diagnose-json <JSON_PATH>] [--screenshot <PNG_PATH>]\n\
           molnova --help\n"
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
    let mut screenshot_path: Option<String> = None;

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
            "--screenshot" => {
                i += 1;
                screenshot_path = Some(
                    args.get(i)
                        .context("--screenshot requires a PNG path")?
                        .clone(),
                );
            }
            unknown => bail!("unknown argument: '{unknown}'"),
        }
        i += 1;
    }

    if let Some(diag_target) = diagnose_json {
        let mut source_sha256 = Value::Null;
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
        }

        let gpu_val = match molnova_render::RenderContext::probe_headless() {
            Ok(ctx) => ctx.report.to_json_value(),
            Err(_) => Value::Null,
        };

        let payload = json!({
            "status": if gpu_val.is_null() { "UNVERIFIED" } else { "GPU_PROBED" },
            "open_path": open_path,
            "source_sha256": source_sha256,
            "atom_count": Value::Null,
            "xyz_milli_A_sha256": Value::Null,
            "bond_ambiguity": Value::Null,
            "gpu": gpu_val,
            "screenshot_path": screenshot_path,
            "elapsed_ms": Value::Null,
            "peak_private_bytes": Value::Null,
        });
        let text = serde_json::to_string_pretty(&payload)?;
        if diag_target == "-" {
            println!("{text}");
        } else {
            if let Some(parent) = Path::new(&diag_target).parent()
                && !parent.as_os_str().is_empty()
            {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&diag_target, format!("{text}\n"))?;
        }
        return Ok(());
    }

    tracing::info!("MolNova v4.2 starting...");
    molnova_app::run()?;
    Ok(())
}
