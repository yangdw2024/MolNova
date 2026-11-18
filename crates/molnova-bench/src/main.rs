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
           inspect    Inspect molecular file metadata, SHA-256, and statistics\n\
           verify     Verify molecular file against frozen golden reference JSON\n\
           generate   Generate synthetic large-scale molecular dataset (pending P4)\n\
           render     Run headless GPU render benchmark (pending F2/P7)\n\
           memory     Measure CPU PrivateBytes & GPU cache footprint (pending F4)\n\
           stress     Run 10M/100M out-of-core stress test (pending F4)\n\n\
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
        "generate" => cmd_unimplemented("generate", &args[1..]),
        "render" => cmd_unimplemented("render", &args[1..]),
        "memory" => cmd_unimplemented("memory", &args[1..]),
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
            unknown => bail!("unknown option for verify: '{unknown}'"),
        }
        i += 1;
    }

    let input_path = input.context("missing required --input <PATH>")?;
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
