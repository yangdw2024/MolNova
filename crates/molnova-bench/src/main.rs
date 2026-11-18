//! MolNova Bench — 性能基准与诊断工具

use anyhow::{Context, Result, bail};
use molnova_core::sha256::sha256_file;
use serde_json::{Value, json};
use std::path::Path;
use std::process::ExitCode;

fn print_help() {
    println!(
        "mnbench - MolNova benchmark & diagnostics\n\n\
         USAGE:\n\
           mnbench inspect --input <PATH> [--format <text|json>]\n\
           mnbench verify --input <PATH> --reference <JSON_PATH>\n\
           mnbench --help\n"
    );
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return Ok(());
    }

    match args[0].as_str() {
        "inspect" => cmd_inspect(&args[1..]),
        "verify" => cmd_verify(&args[1..]),
        other => bail!("unknown subcommand: '{other}'"),
    }
}

fn cmd_inspect(args: &[String]) -> Result<()> {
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
    let meta = std::fs::metadata(path)
        .with_context(|| format!("failed to stat input file: {}", path.display()))?;
    if !meta.is_file() {
        bail!("input path is not a regular file: {}", path.display());
    }
    if meta.len() == 0 {
        bail!("input file is empty: {}", path.display());
    }

    let source_sha256 = sha256_file(path)
        .with_context(|| format!("failed to hash input file: {}", path.display()))?;

    let payload = json!({
        "status": "UNVERIFIED",
        "path": path.display().to_string(),
        "file_size_bytes": meta.len(),
        "source_sha256": source_sha256,
        "atom_count": Value::Null,
        "xyz_milli_A_sha256": Value::Null,
        "bond_ambiguity": Value::Null,
        "gpu": Value::Null,
        "elapsed_ms": Value::Null,
        "peak_private_bytes": Value::Null,
    });

    if format == "json" {
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        println!("path: {}", path.display());
        println!("size: {} bytes", meta.len());
        println!("source_sha256: {source_sha256}");
        println!("status: UNVERIFIED (parser inspection pending F1)");
    }

    Ok(())
}

fn cmd_verify(args: &[String]) -> Result<()> {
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

    let path = Path::new(&input_path);
    let actual_sha256 = sha256_file(path)
        .with_context(|| format!("failed to hash input file: {}", path.display()))?;

    let ref_text = std::fs::read_to_string(&ref_path)
        .with_context(|| format!("failed to read reference JSON: {ref_path}"))?;
    let ref_json: Value = serde_json::from_str(&ref_text)
        .with_context(|| format!("invalid reference JSON: {ref_path}"))?;

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let section_key = match ext.as_str() {
        "pdb" | "ent" => "pdb",
        "gro" => "gro",
        _ => bail!("unsupported file extension for verify: '{ext}'"),
    };

    let expected_sha256 = ref_json
        .get(section_key)
        .and_then(|s| s.get("source_sha256"))
        .and_then(|v| v.as_str())
        .with_context(|| format!("missing {section_key}.source_sha256 in {ref_path}"))?;

    if actual_sha256 != expected_sha256 {
        bail!(
            "source_sha256 mismatch for {}: expected {expected_sha256}, got {actual_sha256}",
            path.display()
        );
    }

    println!("SHA256 VERIFIED ({section_key}): {actual_sha256} (full atom/bond verify pending F1)");
    Ok(())
}
