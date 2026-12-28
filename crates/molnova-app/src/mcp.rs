//! Built-in Fail-Closed MCP (Model Context Protocol) Stdio JSON-RPC 2.0 Server (`molnova mcp`).
//!
//! Zero external HTTP/network dependencies; communicates exclusively over line-delimited
//! JSON-RPC 2.0 stdin/stdout with strict path-traversal guards (`resolve_contract_path`).
//! Exposes 6 scientific & publication tools for AI agents (Claude Desktop, Antigravity, Codex):
//! 1. `inspect_structure` — Parse PDB/GRO/CIF/mmCIF/XYZ/MOL/Cube metadata & SHA-256
//! 2. `analyze_osc_morphology` — Conjugated-core PCA, Herman S, domain size, Z-percolation, π–π dimers
//! 3. `analyze_trajectory` — XTC/DMTJ/GRO frame count, Kabsch RMSD & Rg(t)
//! 4. `analyze_cube_esp` — Dual Gaussian Cube Multiwfn Module-12 ESP descriptors (kcal/mol)
//! 5. `render_scene_v1` — Publication 600 DPI GPU raster or WGSL `@compute` BVH path-traced PNG/TIFF
//! 6. `export_table` — `ecofig.style.v1` LaTeX booktabs, Word three-line HTML, or Origin CSV

use crate::layers::compile_layers_cpu;
use crate::publication_overlay::{PublicationOverlayConfig, composite_publication_overlays};
use crate::qc_studio::{QcSurfaceMode, load_cube_from_file};
use crate::scene_contract::{
    LoadedVolumeEntry, MolNovaSceneV1, PreparedSceneBundle, ResolvedBackground,
    resolve_contract_path,
};
use anyhow::{Context, Result, bail};
use molnova_core::sha256::sha256_file;
use molnova_render::bonds::GpuBondBuffer;
use molnova_render::colors::srgb_to_linear_rgb;
use molnova_render::pathtracer::{PathTraceConfig, PathTraceScene, PathTracerPipeline};
use molnova_render::renderer::ShadingStyle;
use molnova_render::screenshot::encode_rgba8_png_with_dpi;
use molnova_render::volume::{CpuVolumeMesh, GpuVolumeMesh, verify_dual_cube_overlap};
use molnova_render::{RenderContext, SceneRenderer};
use molnova_science::advanced_analysis::{
    analyze_esp_surface, compute_osc_morphology, compute_rg_series,
};
use molnova_science::ecofig::{
    export_booktabs_latex_table, export_origin_csv, export_word_threeline_html,
};
use molnova_science::trajectory::{Trajectory, TrajectoryCache};
use molnova_science::trajectory_analysis::kabsch_align;
use molnova_science::{DmtjReader, GroTrajectory, XtcReader};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

/// Configuration for the built-in fail-closed stdio MCP server.
#[derive(Debug, Clone)]
pub struct McpServerConfig {
    pub root_dir: PathBuf,
    pub allow_external_paths: bool,
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            root_dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            allow_external_paths: false,
        }
    }
}

/// Run the line-delimited JSON-RPC 2.0 MCP server on stdin/stdout until EOF.
pub fn run_mcp_stdio_server(cfg: &McpServerConfig) -> Result<()> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    for line_res in stdin.lock().lines() {
        let line = line_res.context("failed reading stdin in molnova mcp")?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(resp) = handle_jsonrpc_line(trimmed, cfg) {
            let serialized = serde_json::to_string(&resp)?;
            writeln!(out, "{serialized}")?;
            out.flush()?;
        }
    }
    Ok(())
}

/// Pure request dispatcher (also called directly by unit tests without spawning stdio pipes).
pub fn handle_jsonrpc_line(raw_line: &str, cfg: &McpServerConfig) -> Option<Value> {
    let req: Value = match serde_json::from_str(raw_line) {
        Ok(v) => v,
        Err(e) => {
            return Some(jsonrpc_error(
                Value::Null,
                -32700,
                &format!("Parse error: {e}"),
            ));
        }
    };
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));

    // Notifications (no id) require no response
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }
    let req_id = id.unwrap_or(Value::Null);

    match method {
        "initialize" => Some(jsonrpc_ok(
            req_id,
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": "molnova-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        )),
        "ping" => Some(jsonrpc_ok(req_id, json!({}))),
        "tools/list" => Some(jsonrpc_ok(req_id, json!({ "tools": mcp_tools_schema() }))),
        "tools/call" => {
            let tool_name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match dispatch_tool_call(tool_name, &args, cfg) {
                Ok(payload) => Some(jsonrpc_ok(
                    req_id,
                    json!({
                        "content": [{
                            "type": "text",
                            "text": serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string())
                        }],
                        "structuredContent": payload,
                        "isError": false
                    }),
                )),
                Err(err) => Some(jsonrpc_ok(
                    req_id,
                    json!({
                        "content": [{
                            "type": "text",
                            "text": format!("error: {err:#}")
                        }],
                        "isError": true
                    }),
                )),
            }
        }
        other => Some(jsonrpc_error(
            req_id,
            -32601,
            &format!("Method not found: '{other}'"),
        )),
    }
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i32, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": code, "message": message }
    })
}

pub fn mcp_tools_schema() -> Vec<Value> {
    vec![
        json!({
            "name": "inspect_structure",
            "description": "Inspect a molecular or crystal structure (.pdb/.gro/.cif/.mmcif/.xyz/.mol/.cub) and return atom/bond counts, formula, element histogram, residues, unit cell, bounding box, and SHA-256.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string", "description": "Relative (or allowed external) path to structure file." }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "analyze_osc_morphology",
            "description": "Run OPV/OSC conjugated-core PCA orientation (Herman S, face-on/edge-on), 3D voxel domain size, Z-percolation, and O(N) π–π dimer scan. Requires explicit donor/acceptor residue names (never guesses by element).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "donor_resnames": { "type": "array", "items": { "type": "string" } },
                    "acceptor_resnames": { "type": "array", "items": { "type": "string" } },
                    "dimer_cutoff_ang": { "type": "number", "default": 4.2 }
                },
                "required": ["path", "donor_resnames", "acceptor_resnames"]
            }
        }),
        json!({
            "name": "analyze_trajectory",
            "description": "Analyze an MD trajectory (.xtc/.dmtj/.gro) paired with a topology: frame count, time span, Kabsch RMSD (Å), and mass-weighted Rg(t) (Å).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "topology_path": { "type": "string" },
                    "trajectory_path": { "type": "string" },
                    "max_frames": { "type": "integer", "default": 200 }
                },
                "required": ["topology_path", "trajectory_path"]
            }
        }),
        json!({
            "name": "analyze_cube_esp",
            "description": "Compute Multiwfn Module-12 electrostatic potential (ESP) surface descriptors (A_tot, V_s_max, V_s_min, sigma^2_tot, nu, Pi, MPI in kcal/mol) from paired density and ESP Gaussian Cube files.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "density_cube": { "type": "string" },
                    "esp_cube": { "type": "string" },
                    "isovalue": { "type": "number", "default": 0.001 }
                },
                "required": ["density_cube", "esp_cube"]
            }
        }),
        json!({
            "name": "render_scene_v1",
            "description": "Render a molnova.scene.v1 manifest (or MolViewSpec .mvsj) to a publication 300/600 DPI PNG or lossless TIFF using SSAA rasterization or the universal WGSL @compute BVH path tracer.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scene_path": { "type": "string", "description": "Path to molnova.scene.v1 JSON or .mvsj file." },
                    "output_path": { "type": "string", "description": "Output .png or .tiff path inside workspace." },
                    "pathtrace": { "type": "boolean", "default": false },
                    "spp": { "type": "integer", "default": 64 },
                    "dpi": { "type": "integer", "default": 600 }
                },
                "required": ["scene_path", "output_path"]
            }
        }),
        json!({
            "name": "export_table",
            "description": "Format tabular scientific data into ACS/Nature publication LaTeX booktabs, Word three-line HTML, or Origin CSV using ecofig.style.v1.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "format": { "type": "string", "enum": ["latex", "word_html", "origin_csv"] },
                    "caption": { "type": "string" },
                    "headers": { "type": "array", "items": { "type": "string" } },
                    "rows": { "type": "array", "items": { "type": "array", "items": { "type": "string" } } }
                },
                "required": ["format", "headers", "rows"]
            }
        }),
    ]
}

fn dispatch_tool_call(name: &str, args: &Value, cfg: &McpServerConfig) -> Result<Value> {
    match name {
        "inspect_structure" => tool_inspect_structure(args, cfg),
        "analyze_osc_morphology" => tool_analyze_osc_morphology(args, cfg),
        "analyze_trajectory" => tool_analyze_trajectory(args, cfg),
        "analyze_cube_esp" => tool_analyze_cube_esp(args, cfg),
        "render_scene_v1" => tool_render_scene_v1(args, cfg),
        "export_table" => tool_export_table(args),
        other => bail!("unknown MCP tool '{other}'"),
    }
}

fn require_str<'a>(args: &'a Value, key: &str) -> Result<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("missing required string argument '{key}'"))
}

fn resolve_input_file(raw: &str, field: &str, cfg: &McpServerConfig) -> Result<PathBuf> {
    resolve_contract_path(raw, field, &cfg.root_dir, cfg.allow_external_paths)
}

fn resolve_output_file(raw: &str, field: &str, cfg: &McpServerConfig) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b == 0 || b < 0x20) {
        bail!("invalid output path in '{field}'");
    }
    if trimmed.starts_with("\\\\") || trimmed.starts_with("//") {
        bail!("UNC paths prohibited in '{field}'");
    }
    let has_drive = trimmed.as_bytes().get(1) == Some(&b':')
        && trimmed.as_bytes().first().is_some_and(u8::is_ascii_alphabetic);
    let p = Path::new(trimmed);
    if (p.is_absolute() || has_drive) && !cfg.allow_external_paths {
        bail!("external output path '{trimmed}' rejected (start server with --allow-external-paths)");
    }
    if trimmed.split(['/', '\\']).any(|seg| seg == "..") {
        bail!("parent traversal '..' rejected in output path '{trimmed}'");
    }
    Ok(if p.is_absolute() || has_drive {
        p.to_path_buf()
    } else {
        cfg.root_dir.join(p)
    })
}

fn load_molecule_any(path: &Path) -> Result<molnova_core::molecule::Molecule> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if matches!(ext.as_str(), "cub" | "cube") {
        let (_c, m_opt) =
            load_cube_from_file(path).map_err(|e| anyhow::anyhow!("cube parse error: {e}"))?;
        Ok(m_opt.unwrap_or_default())
    } else {
        let cancel = AtomicBool::new(false);
        let (_fmt, mol) = molnova_compat::import_molecule_cancellable(path, &cancel, &mut |_| {})
            .map_err(|e| anyhow::anyhow!("structure parse error: {e}"))?;
        Ok(mol)
    }
}

fn tool_inspect_structure(args: &Value, cfg: &McpServerConfig) -> Result<Value> {
    let raw = require_str(args, "path")?;
    let path = resolve_input_file(raw, "path", cfg)?;
    let sha = sha256_file(&path)?;
    let mol = load_molecule_any(&path)?;

    let mut elements: BTreeMap<String, usize> = BTreeMap::new();
    for &el in &mol.atoms.elements {
        *elements.entry(el.element().symbol.to_string()).or_insert(0) += 1;
    }
    let mut resnames: BTreeMap<String, usize> = BTreeMap::new();
    for ri in 0..mol.residues.len() {
        if let Some(r) = mol.residues.get(ri as i32) {
            *resnames.entry(r.res_name.trim().to_string()).or_insert(0) += 1;
        }
    }
    let bbox = mol.bounding_box().map(|(mn, mx)| json!({ "min": mn, "max": mx }));
    let cell = mol.cell.as_ref().map(|c| {
        let m = c.matrix_angstrom;
        let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
        json!({
            "matrix_angstrom": c.matrix_angstrom,
            "volume_ang3": det.abs()
        })
    });

    Ok(json!({
        "file": path.display().to_string(),
        "sha256": sha,
        "atom_count": mol.atom_count(),
        "bond_count": mol.bond_count(),
        "residue_count": mol.residues.len(),
        "chain_count": mol.chains.len(),
        "element_counts": elements,
        "residue_counts": resnames,
        "bounding_box_angstrom": bbox,
        "unit_cell": cell
    }))
}

fn tool_analyze_osc_morphology(args: &Value, cfg: &McpServerConfig) -> Result<Value> {
    let raw = require_str(args, "path")?;
    let path = resolve_input_file(raw, "path", cfg)?;
    let mol = load_molecule_any(&path)?;

    let extract_list = |k: &str| -> Result<Vec<String>> {
        let arr = args
            .get(k)
            .and_then(Value::as_array)
            .with_context(|| format!("'{k}' must be a non-empty array of residue names"))?;
        let out: Vec<String> = arr
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_ascii_uppercase())
            .filter(|s| !s.is_empty())
            .collect();
        if out.is_empty() {
            bail!("'{k}' cannot be empty (explicit residue labels required)");
        }
        Ok(out)
    };
    let donors = extract_list("donor_resnames")?;
    let acceptors = extract_list("acceptor_resnames")?;
    let cutoff = args
        .get("dimer_cutoff_ang")
        .and_then(Value::as_f64)
        .unwrap_or(4.2)
        .clamp(2.5, 8.0);

    let donor_expr = donors.join(",");
    let acceptor_expr = acceptors.join(",");
    let voxel_size_ang = 5.0;
    let rep = compute_osc_morphology(
        &mol,
        &donor_expr,
        &acceptor_expr,
        cutoff,
        voxel_size_ang,
        mol.cell.is_some(),
        50,
    )
    .map_err(|e| anyhow::anyhow!("OSC morphology analysis failed: {e}"))?;

    let top_dimers: Vec<Value> = rep
        .dimers
        .iter()
        .take(15)
        .map(|d| {
            json!({
                "kind": d.kind.label(),
                "res_a": d.label_a,
                "res_b": d.label_b,
                "d_pi_ang": d.d_pi_plane_ang,
                "d_com_ang": d.d_com_ang,
                "d_min_ang": d.d_min_ang,
                "slip_ang": d.slip_ang,
                "angle_deg": d.plane_angle_deg
            })
        })
        .collect();

    Ok(json!({
        "donor_molecule_count": rep.donor_mol_count,
        "acceptor_molecule_count": rep.acceptor_mol_count,
        "donor_herman_s": rep.donor_herman_s,
        "acceptor_herman_s": rep.acceptor_herman_s,
        "donor_face_on_pct": rep.donor_face_on_pct,
        "acceptor_face_on_pct": rep.acceptor_face_on_pct,
        "donor_domain_size_nm": rep.domain.donor_domain_nm,
        "acceptor_domain_size_nm": rep.domain.acceptor_domain_nm,
        "donor_z_percolating": rep.domain.donor_percolates_z,
        "acceptor_z_percolating": rep.domain.acceptor_percolates_z,
        "da_dimer_count": rep.da_dimer_count,
        "dd_dimer_count": rep.dd_dimer_count,
        "aa_dimer_count": rep.aa_dimer_count,
        "top_dimers": top_dimers,
        "applied_params": {
            "dimer_cutoff_ang": cutoff,
            "voxel_size_ang": voxel_size_ang
        }
    }))
}

fn tool_analyze_trajectory(args: &Value, cfg: &McpServerConfig) -> Result<Value> {
    let top_raw = require_str(args, "topology_path")?;
    let trj_raw = require_str(args, "trajectory_path")?;
    let top_path = resolve_input_file(top_raw, "topology_path", cfg)?;
    let trj_path = resolve_input_file(trj_raw, "trajectory_path", cfg)?;
    let max_frames = args
        .get("max_frames")
        .and_then(Value::as_u64)
        .unwrap_or(200)
        .clamp(1, 5000) as usize;

    let mol = load_molecule_any(&top_path)?;
    let ext = trj_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let source: Box<dyn Trajectory> = match ext.as_str() {
        "xtc" => Box::new(XtcReader::open(&trj_path)?),
        "dmtj" => Box::new(DmtjReader::open(&trj_path)?),
        "gro" => Box::new(GroTrajectory::open(&trj_path)?),
        other => bail!("unsupported trajectory extension '.{other}' (expected .xtc/.dmtj/.gro)"),
    };
    let total_frames = source.frame_count();
    let n_eval = total_frames.min(max_frames);
    let mut cache = TrajectoryCache::new(source, 16);

    let heavy_indices: Vec<usize> = (0..mol.atoms.len())
        .filter(|&i| mol.atoms.elements[i].0 != 1)
        .collect();
    let sel_idx: Vec<usize> = if heavy_indices.len() >= 3 {
        heavy_indices
    } else {
        (0..mol.atoms.len()).collect()
    };

    let mut ref_coords: Vec<[f64; 3]> = Vec::new();
    let mut times_ps = Vec::with_capacity(n_eval);
    let mut rmsd_ang = Vec::with_capacity(n_eval);
    for f in 0..n_eval {
        let frame = cache.seek(f)?;
        times_ps.push(frame.time_ps);
        let pts: Vec<[f64; 3]> = sel_idx
            .iter()
            .filter_map(|&i| frame.positions.get(i).map(|p| [p[0] as f64, p[1] as f64, p[2] as f64]))
            .collect();
        if f == 0 {
            ref_coords = pts;
            rmsd_ang.push(0.0);
        } else if pts.len() == ref_coords.len() && pts.len() >= 3 {
            let val = kabsch_align(&pts, &ref_coords)
                .map(|r| r.rmsd_angstrom)
                .unwrap_or(0.0);
            rmsd_ang.push(val);
        } else {
            rmsd_ang.push(0.0);
        }
    }

    let rg_rep = compute_rg_series(&mol, &mut cache, &sel_idx).ok();
    let mean_rmsd = if rmsd_ang.is_empty() {
        0.0
    } else {
        rmsd_ang.iter().sum::<f64>() / rmsd_ang.len() as f64
    };

    Ok(json!({
        "format": ext,
        "total_frames": total_frames,
        "evaluated_frames": n_eval,
        "atom_count": mol.atom_count(),
        "mean_rmsd_ang": mean_rmsd,
        "max_rmsd_ang": rmsd_ang.iter().copied().fold(0.0f64, f64::max),
        "times_ps": times_ps,
        "rmsd_ang": rmsd_ang,
        "rg_mean_ang": rg_rep.as_ref().map(|r| r.mean_rg_ang),
        "rg_series_ang": rg_rep.as_ref().map(|r| &r.rg_ang)
    }))
}

fn tool_analyze_cube_esp(args: &Value, cfg: &McpServerConfig) -> Result<Value> {
    let dens_raw = require_str(args, "density_cube")?;
    let esp_raw = require_str(args, "esp_cube")?;
    let isovalue = args
        .get("isovalue")
        .and_then(Value::as_f64)
        .unwrap_or(0.001) as f32;
    if !isovalue.is_finite() || isovalue <= 0.0 {
        bail!("isovalue must be finite and > 0");
    }

    let dens_path = resolve_input_file(dens_raw, "density_cube", cfg)?;
    let esp_path = resolve_input_file(esp_raw, "esp_cube", cfg)?;
    let (dens, _) = load_cube_from_file(&dens_path)
        .map_err(|e| anyhow::anyhow!("density_cube load error: {e}"))?;
    let (esp, _) =
        load_cube_from_file(&esp_path).map_err(|e| anyhow::anyhow!("esp_cube load error: {e}"))?;
    let overlap = verify_dual_cube_overlap(&dens.grid, &esp.grid, 0.80)
        .map_err(|e| anyhow::anyhow!("dual-cube overlap check failed: {e}"))?;

    let stats = analyze_esp_surface(&dens.grid, &esp.grid, isovalue)
        .map_err(|e| anyhow::anyhow!("ESP surface analysis failed: {e}"))?;

    Ok(json!({
        "isovalue_au": isovalue,
        "overlap_ratio": overlap,
        "surface_area_ang2": stats.area_total_a2,
        "positive_area_ang2": stats.area_pos_a2,
        "negative_area_ang2": stats.area_neg_a2,
        "v_s_max_kcal_mol": stats.vs_max_kcal,
        "v_s_min_kcal_mol": stats.vs_min_kcal,
        "v_s_avg_pos_kcal_mol": stats.vs_pos_avg_kcal,
        "v_s_avg_neg_kcal_mol": stats.vs_neg_avg_kcal,
        "sigma2_tot_kcal2": stats.sigma2_tot,
        "nu_balance": stats.nu_balance,
        "pi_internal_charge_sep_kcal": stats.pi_avg_dev_kcal,
        "mpi_kcal_mol": stats.mpi_kcal,
        "units": "kcal/mol (1 Hartree = 627.509474 kcal/mol)"
    }))
}

fn build_cpu_volume_mcp(entries: &[LoadedVolumeEntry]) -> Option<CpuVolumeMesh> {
    let mut meshes = Vec::new();
    for entry in entries {
        let m = match entry.qc_mode {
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
        if let Some(cm) = m {
            meshes.push(cm);
        }
    }
    CpuVolumeMesh::merge(&meshes)
}

fn tool_render_scene_v1(args: &Value, cfg: &McpServerConfig) -> Result<Value> {
    let scene_raw = require_str(args, "scene_path")?;
    let out_raw = require_str(args, "output_path")?;
    let scene_path = resolve_input_file(scene_raw, "scene_path", cfg)?;
    let out_path = resolve_output_file(out_raw, "output_path", cfg)?;

    let text = std::fs::read_to_string(&scene_path)
        .with_context(|| format!("failed reading scene {}", scene_path.display()))?;
    let mut spec: MolNovaSceneV1 = if crate::molviewspec::is_molviewspec_json(&text) {
        crate::molviewspec::parse_molviewspec_to_scene_v1(&text)?
    } else {
        serde_json::from_str(&text).context("invalid molnova.scene.v1 JSON")?
    };

    if args.get("pathtrace").and_then(Value::as_bool) == Some(true) {
        spec.lighting.renderer = "pathtrace".to_string();
    }
    if let Some(spp) = args.get("spp").and_then(Value::as_u64) {
        spec.lighting.spp = Some((spp as u32).clamp(1, 256));
    }
    if let Some(dpi) = args.get("dpi").and_then(Value::as_u64) {
        spec.dpi = (dpi as u32).clamp(72, 2400);
    }

    let base_dir = scene_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(&cfg.root_dir);
    let bundle = PreparedSceneBundle::load_from_spec(spec, base_dir, cfg.allow_external_paths)?;

    let ctx = RenderContext::probe_headless()
        .context("No compatible GPU adapter available for headless MCP rendering")?;
    let empty_set = BTreeSet::new();
    let overrides = molnova_render::colors::CustomColorOverrides::default();
    let (gpu_scene, gpu_bonds, cartoon_mesh) = if !bundle.molecule.atoms.is_empty() {
        let (sc, bd) = crate::layers::compile_layers_to_gpu(
            &ctx.device,
            &ctx.queue,
            &bundle.molecule,
            &bundle.resolved_layers,
            &overrides,
            None,
            &empty_set,
            &empty_set,
            false,
        )?;
        let cm = crate::layers::compile_cartoon_layers_to_gpu(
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
        let sc = molnova_render::GpuScene::upload(&ctx.device, &ctx.queue, &bundle.molecule)?;
        (sc, None, None)
    };
    let cpu_vol = build_cpu_volume_mcp(&bundle.loaded_volumes);
    let gpu_vol = cpu_vol
        .as_ref()
        .and_then(|cm| GpuVolumeMesh::from_cpu_mesh(&ctx.device, cm));
    let cell_box = if bundle.spec.overlays.show_unit_cell
        && let Some(ref c) = bundle.molecule.cell
    {
        Some(GpuBondBuffer::from_unit_cell(
            &ctx.device,
            c,
            srgb_to_linear_rgb(120, 130, 145),
        ))
    } else {
        None
    };

    let [width, height] = bundle.spec.resolution;
    let dpi = bundle.spec.dpi;
    let has_scene_data = !bundle.molecule.atoms.is_empty() || !bundle.loaded_volumes.is_empty();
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
    let radius = (0.5
        * ((bounds.1[0] - bounds.0[0]).powi(2)
            + (bounds.1[1] - bounds.0[1]).powi(2)
            + (bounds.1[2] - bounds.0[2]).powi(2))
        .sqrt())
    .max(1.0);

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
    // Tight publication framing after rotations (unions molecule, volumetric mesh & unit cell AABB)
    if has_scene_data && bundle.spec.camera.eye.is_none() && bundle.spec.camera.target.is_none() {
        let mut fit_min = bounds.0;
        let mut fit_max = bounds.1;
        if let Some((mmn, mmx)) = bundle.molecule.bounding_box() {
            for k in 0..3 {
                fit_min[k] = fit_min[k].min(mmn[k] as f32);
                fit_max[k] = fit_max[k].max(mmx[k] as f32);
            }
        }
        if let Some((vmn, vmx)) = cpu_vol.as_ref().and_then(|vm| vm.bounds()) {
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
        let left_reserve =
            if bundle.spec.overlays.show_colorbar && !bundle.loaded_volumes.is_empty() {
                0.15
            } else {
                0.0
            };
        renderer
            .camera
            .fit_bounds_tight(fit_min, fit_max, 0.80, left_reserve);
    }
    if let Some(z) = bundle.spec.camera.zoom_scale {
        renderer.camera.scale_view_by(z);
    }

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

    let use_pt = bundle.spec.lighting.use_pathtracer();
    let mut rgba = if use_pt {
        let (pt_atoms, mut pt_bonds, _) = if !bundle.molecule.atoms.is_empty() {
            compile_layers_cpu(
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
        let glossy = matches!(
            bundle.shading_style,
            ShadingStyle::GlossyMetallic | ShadingStyle::StudioPbr
        );
        let bg_lin = match bundle.background {
            ResolvedBackground::Transparent => [1.0, 1.0, 1.0],
            ResolvedBackground::SolidRgb([r, g, b]) => {
                let l = srgb_to_linear_rgb(r, g, b);
                [l[0], l[1], l[2]]
            }
        };
        let pt_cfg = PathTraceConfig {
            spp: bundle.spec.lighting.effective_spp(),
            bounces: bundle.spec.lighting.effective_bounces(),
            dof_aperture: bundle.spec.lighting.dof_aperture.max(0.0),
            glossy_atoms: glossy,
            transparent_bg,
            background_linear_rgb: bg_lin,
            ..PathTraceConfig::default()
        };
        let pt_scene =
            PathTraceScene::from_geometry(&pt_atoms, 1.0, &pt_bonds, cpu_vol.as_ref(), glossy);
        PathTracerPipeline::new(&ctx.device).render_rgba8(
            &ctx,
            &pt_scene,
            &renderer.camera,
            width,
            height,
            &pt_cfg,
        )?
    } else {
        renderer.render_scene_offscreen_rgba8_with_dpi(
            &ctx,
            &gpu_scene,
            gpu_bonds.as_ref(),
            cell_box.as_ref(),
            gpu_vol.as_ref(),
            (width, height),
            transparent_bg,
            Some(dpi),
            None,
        )?
    };

    let dark_canvas = matches!(
        bundle.background,
        ResolvedBackground::SolidRgb([r, g, b]) if (r as u32 + g as u32 + b as u32) < 360
    );
    let ov = PublicationOverlayConfig::from_headless_bundle(
        bundle.spec.overlays.show_colorbar,
        bundle.spec.overlays.show_scale_bar,
        bundle.spec.overlays.colorbar_unit.as_deref(),
        &bundle.loaded_volumes,
        dark_canvas,
    );
    if ov.is_active() {
        composite_publication_overlays(&mut rgba, width, height, &renderer.camera, &ov);
    }

    if let Some(parent) = out_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let is_tiff = out_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "tif" | "tiff"));
    if is_tiff {
        let bytes = crate::export_studio::encode_rgba8_tiff(&rgba, width, height, dpi)
            .map_err(|e| anyhow::anyhow!("TIFF error: {e}"))?;
        std::fs::write(&out_path, bytes)?;
    } else {
        encode_rgba8_png_with_dpi(&rgba, width, height, Some(dpi), &out_path)
            .map_err(|e| anyhow::anyhow!("PNG error: {e}"))?;
    }

    Ok(json!({
        "output_path": out_path.display().to_string(),
        "sha256": sha256_file(&out_path)?,
        "resolution": [width, height],
        "dpi": dpi,
        "renderer": if use_pt { "pathtrace" } else { "raster" },
        "atom_count": bundle.molecule.atom_count()
    }))
}

fn tool_export_table(args: &Value) -> Result<Value> {
    let fmt = require_str(args, "format")?;
    let caption = args
        .get("caption")
        .and_then(Value::as_str)
        .unwrap_or("MolNova Scientific Summary");
    let headers: Vec<String> = args
        .get("headers")
        .and_then(Value::as_array)
        .context("'headers' must be an array of strings")?
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    let rows: Vec<Vec<String>> = args
        .get("rows")
        .and_then(Value::as_array)
        .context("'rows' must be a 2D array of strings")?
        .iter()
        .map(|r| {
            r.as_array()
                .map(|a| {
                    a.iter()
                        .map(|v| v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))
                        .collect()
                })
                .unwrap_or_default()
        })
        .collect();

    let header_refs: Vec<&str> = headers.iter().map(String::as_str).collect();
    let text = match fmt.to_ascii_lowercase().as_str() {
        "latex" => export_booktabs_latex_table(caption, "tab:molnova", &header_refs, &rows),
        "word_html" => export_word_threeline_html(caption, &header_refs, &rows),
        "origin_csv" => export_origin_csv(&header_refs, &rows),
        other => bail!("unsupported table format '{other}' (expected latex|word_html|origin_csv)"),
    };

    Ok(json!({
        "format": fmt,
        "style_contract": "ecofig.style.v1",
        "content": text
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_tools_list_and_table_export_roundtrip() {
        let cfg = McpServerConfig::default();
        let init = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            &cfg,
        )
        .expect("init response");
        assert_eq!(init["result"]["serverInfo"]["name"], "molnova-mcp");

        let list = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
            &cfg,
        )
        .expect("list response");
        let tools = list["result"]["tools"].as_array().expect("tools array");
        assert_eq!(tools.len(), 6);

        let call = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"export_table","arguments":{"format":"latex","caption":"OPV Summary","headers":["System","Atoms"],"rows":[["PM6:NFA-C","321554"]]}}}"#,
            &cfg,
        )
        .expect("call response");
        assert_eq!(call["result"]["isError"], false);
        let latex = call["result"]["structuredContent"]["content"]
            .as_str()
            .expect("latex string");
        assert!(latex.contains("\\toprule"));
        assert!(latex.contains("PM6:NFA-C"));
    }

    #[test]
    fn mcp_rejects_path_traversal_and_unknown_method() {
        let cfg = McpServerConfig {
            root_dir: std::env::temp_dir(),
            allow_external_paths: false,
        };
        let bad_path = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"inspect_structure","arguments":{"path":"../../../etc/passwd"}}}"#,
            &cfg,
        )
        .expect("bad path response");
        assert_eq!(bad_path["result"]["isError"], true);

        let unknown = handle_jsonrpc_line(
            r#"{"jsonrpc":"2.0","id":5,"method":"evil/shell_exec","params":{}}"#,
            &cfg,
        )
        .expect("unknown method response");
        assert_eq!(unknown["error"]["code"], -32601);
    }
}
