//! Read-only `MolViewSpec` (`.mvsj`) v1 Subset Importer → `molnova.scene.v1`.
//!
//! Converts declarative Mol* / PDBe MolViewSpec state trees (`kind: "single"`,
//! `root: { kind: "root", children: [...] }`) into native `MolNovaSceneV1` manifests
//! while preserving MolNova's strict offline / fail-closed path policy (remote
//! `http://` / `https://` URLs are rejected cleanly instead of triggering hidden
//! network fetches).

use crate::scene_contract::{
    MolNovaSceneV1, SCENE_SCHEMA_V1, SceneCameraSpec, SceneInputs, SceneLayerSpec,
};
use anyhow::{Context, Result, bail};
use serde_json::Value;

/// Detect whether a raw JSON payload is a MolViewSpec (`.mvsj`) state tree.
pub fn is_molviewspec_json(raw: &str) -> bool {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return false;
    };
    val.get("root")
        .and_then(|r| r.get("kind"))
        .and_then(Value::as_str)
        .is_some_and(|k| k.eq_ignore_ascii_case("root"))
}

/// Convert a MolViewSpec (`.mvsj`) JSON string into a native `MolNovaSceneV1` manifest.
pub fn parse_molviewspec_to_scene_v1(raw: &str) -> Result<MolNovaSceneV1> {
    let doc: Value = serde_json::from_str(raw).context("invalid MolViewSpec (.mvsj) JSON")?;
    let root = doc
        .get("root")
        .filter(|v| v.is_object())
        .context("MolViewSpec missing 'root' object")?;
    if root.get("kind").and_then(Value::as_str) != Some("root") {
        bail!("MolViewSpec root.kind must be 'root'");
    }

    let mut scene = MolNovaSceneV1 {
        schema: SCENE_SCHEMA_V1.to_string(),
        title: doc
            .get("metadata")
            .and_then(|m| m.get("title"))
            .and_then(Value::as_str)
            .map(str::to_string),
        background: "white".to_string(),
        projection: "orthographic".to_string(),
        camera: SceneCameraSpec::default(),
        inputs: SceneInputs::default(),
        layers: Vec::new(),
        ..MolNovaSceneV1::default()
    };

    let mut ctx = WalkContext {
        selection: "all".to_string(),
        layer_idx: 0,
    };
    walk_mvs_node(root, &mut ctx, &mut scene)?;

    Ok(scene)
}

#[derive(Clone)]
struct WalkContext {
    selection: String,
    layer_idx: usize,
}

fn walk_mvs_node(node: &Value, ctx: &mut WalkContext, scene: &mut MolNovaSceneV1) -> Result<()> {
    let kind = node
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let params = node.get("params").and_then(Value::as_object);
    let children = node
        .get("children")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    match kind.as_str() {
        "root" | "parse" | "model_from_structure" | "structure" => {
            for ch in children {
                walk_mvs_node(ch, ctx, scene)?;
            }
        }
        "download" => {
            if let Some(url) = params.and_then(|p| p.get("url")).and_then(Value::as_str) {
                let trimmed = url.trim();
                let lower = trimmed.to_ascii_lowercase();
                if lower.starts_with("http://") || lower.starts_with("https://") {
                    bail!(
                        "MolNova offline security policy rejects remote MolViewSpec URL '{trimmed}'; download the structure locally and reference a relative path."
                    );
                }
                let local_path = trimmed
                    .strip_prefix("file:///")
                    .or_else(|| trimmed.strip_prefix("file://"))
                    .unwrap_or(trimmed);
                if scene.inputs.structure.is_none() && !local_path.is_empty() {
                    scene.inputs.structure = Some(local_path.to_string());
                }
            }
            for ch in children {
                walk_mvs_node(ch, ctx, scene)?;
            }
        }
        "canvas" => {
            if let Some(bg) = params
                .and_then(|p| p.get("background_color"))
                .and_then(Value::as_str)
            {
                scene.background = normalize_mvs_color_name(bg);
            }
            for ch in children {
                walk_mvs_node(ch, ctx, scene)?;
            }
        }
        "camera" => {
            if let Some(p) = params {
                if let Some(pos) = parse_vec3(p.get("position")) {
                    scene.camera.eye = Some(pos);
                }
                if let Some(tgt) = parse_vec3(p.get("target")) {
                    scene.camera.target = Some(tgt);
                }
                if let Some(up) = parse_vec3(p.get("up")) {
                    scene.camera.up = Some(up);
                }
            }
        }
        "component" => {
            let mut child_ctx = ctx.clone();
            if let Some(sel) = params.and_then(|p| p.get("selector")) {
                child_ctx.selection = map_mvs_selector(sel);
            }
            for ch in children {
                walk_mvs_node(ch, &mut child_ctx, scene)?;
            }
            ctx.layer_idx = child_ctx.layer_idx;
        }
        "representation" => {
            let rep_type = params
                .and_then(|p| p.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("ball_and_stick")
                .to_ascii_lowercase();
            let style = match rep_type.as_str() {
                "cartoon" | "backbone" | "carbohydrate" => "cartoon",
                "spacefill" | "surface" => "spacefill",
                "line" | "wireframe" => "wireframe",
                "licorice" | "sticks" => "licorice",
                _ => "cpk_ball_stick",
            };

            let mut color_mode = "element".to_string();
            let mut uniform_hex: Option<String> = None;
            let mut opacity = 1.0f32;

            for ch in children {
                let ckind = ch
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let cparams = ch.get("params").and_then(Value::as_object);
                if ckind == "color" {
                    if let Some(col_str) = cparams.and_then(|p| p.get("color")).and_then(Value::as_str) {
                        let hex = resolve_mvs_color_hex(col_str);
                        color_mode = "uniform".to_string();
                        uniform_hex = Some(hex);
                    }
                } else if ckind == "opacity"
                    && let Some(op) = cparams
                        .and_then(|p| p.get("opacity"))
                        .and_then(Value::as_f64)
                {
                    opacity = (op as f32).clamp(0.08, 1.0);
                }
            }

            ctx.layer_idx += 1;
            scene.layers.push(SceneLayerSpec {
                name: Some(format!("MVS Layer {} ({})", ctx.layer_idx, rep_type)),
                selection: ctx.selection.clone(),
                style: style.to_string(),
                color_mode,
                color: uniform_hex,
                ball_scale: None,
                bond_radius: None,
                radius_ang: None,
                material: Some("ao_chalky".to_string()),
                opacity,
                enabled: true,
            });
        }
        _ => {
            // Gracefully descend through unsupported decorative MVS nodes (e.g. tooltip/label/focus)
            for ch in children {
                walk_mvs_node(ch, ctx, scene)?;
            }
        }
    }

    Ok(())
}

fn parse_vec3(val: Option<&Value>) -> Option<[f32; 3]> {
    let arr = val?.as_array()?;
    if arr.len() != 3 {
        return None;
    }
    let x = arr[0].as_f64()? as f32;
    let y = arr[1].as_f64()? as f32;
    let z = arr[2].as_f64()? as f32;
    if x.is_finite() && y.is_finite() && z.is_finite() {
        Some([x, y, z])
    } else {
        None
    }
}

fn map_mvs_selector(sel: &Value) -> String {
    if let Some(s) = sel.as_str() {
        return match s.trim().to_ascii_lowercase().as_str() {
            "polymer" | "protein" | "nucleic" => "protein".to_string(),
            "ligand" | "branched" | "ion" => "ligand".to_string(),
            "water" => "water".to_string(),
            _ => "all".to_string(),
        };
    }
    if let Some(obj) = sel.as_object() {
        let mut clauses = Vec::new();
        if let Some(ch) = obj
            .get("label_asym_id")
            .or_else(|| obj.get("auth_asym_id"))
            .and_then(Value::as_str)
        {
            clauses.push(format!("chain {ch}"));
        }
        if let Some(res) = obj
            .get("label_comp_id")
            .or_else(|| obj.get("auth_comp_id"))
            .and_then(Value::as_str)
        {
            clauses.push(format!("resname {res}"));
        }
        if let Some(sym) = obj.get("type_symbol").and_then(Value::as_str) {
            clauses.push(format!("element {sym}"));
        }
        if !clauses.is_empty() {
            return clauses.join(" and ");
        }
    }
    "all".to_string()
}

fn normalize_mvs_color_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('#') && trimmed.len() == 7 {
        return trimmed.to_string();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "white" | "#fff" => "white".to_string(),
        "black" | "#000" => "dark".to_string(),
        "transparent" => "transparent".to_string(),
        _ => resolve_mvs_color_hex(trimmed),
    }
}

fn resolve_mvs_color_hex(name: &str) -> String {
    let trimmed = name.trim();
    if trimmed.starts_with('#') && trimmed.len() == 7 {
        return trimmed.to_string();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "red" | "crimson" => "#DC2626".to_string(),
        "blue" | "royalblue" => "#2563EB".to_string(),
        "green" | "forestgreen" => "#16A34A".to_string(),
        "yellow" | "gold" => "#EAB308".to_string(),
        "orange" => "#EA580C".to_string(),
        "cyan" | "teal" => "#0891B2".to_string(),
        "magenta" | "purple" => "#9333EA".to_string(),
        "gray" | "grey" | "silver" => "#94A3B8".to_string(),
        "white" => "#FFFFFF".to_string(),
        "black" => "#111827".to_string(),
        _ => "#0072B2".to_string(), // Okabe-Ito Blue fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn molviewspec_single_tree_maps_to_scene_v1_layers_and_camera() {
        let mvsj = r##"{
            "kind": "single",
            "metadata": { "title": "Crambin 1CRN MVSJ" },
            "root": {
                "kind": "root",
                "children": [
                    { "kind": "canvas", "params": { "background_color": "white" } },
                    { "kind": "camera", "params": { "position": [0, 0, 42], "target": [10, 10, 5], "up": [0, 1, 0] } },
                    {
                        "kind": "download",
                        "params": { "url": "1CRN.cif" },
                        "children": [
                            {
                                "kind": "parse",
                                "params": { "format": "mmcif" },
                                "children": [
                                    {
                                        "kind": "structure",
                                        "params": { "type": "model" },
                                        "children": [
                                            {
                                                "kind": "component",
                                                "params": { "selector": "polymer" },
                                                "children": [
                                                    {
                                                        "kind": "representation",
                                                        "params": { "type": "cartoon" },
                                                        "children": [
                                                            { "kind": "color", "params": { "color": "teal" } }
                                                        ]
                                                    }
                                                ]
                                            },
                                            {
                                                "kind": "component",
                                                "params": { "selector": { "type_symbol": "S" } },
                                                "children": [
                                                    {
                                                        "kind": "representation",
                                                        "params": { "type": "spacefill" },
                                                        "children": [
                                                            { "kind": "color", "params": { "color": "#EAB308" } },
                                                            { "kind": "opacity", "params": { "opacity": 0.9 } }
                                                        ]
                                                    }
                                                ]
                                            }
                                        ]
                                    }
                                ]
                            }
                        ]
                    }
                ]
            }
        }"##;

        assert!(is_molviewspec_json(mvsj));
        let scene = parse_molviewspec_to_scene_v1(mvsj).expect("parse mvsj");
        assert_eq!(scene.schema, SCENE_SCHEMA_V1);
        assert_eq!(scene.title.as_deref(), Some("Crambin 1CRN MVSJ"));
        assert_eq!(scene.inputs.structure.as_deref(), Some("1CRN.cif"));
        assert_eq!(scene.camera.eye, Some([0.0, 0.0, 42.0]));
        assert_eq!(scene.layers.len(), 2);
        assert_eq!(scene.layers[0].selection, "protein");
        assert_eq!(scene.layers[0].style, "cartoon");
        assert_eq!(scene.layers[0].color.as_deref(), Some("#0891B2"));
        assert_eq!(scene.layers[1].selection, "element S");
        assert_eq!(scene.layers[1].style, "spacefill");
        assert!((scene.layers[1].opacity - 0.9).abs() < 1e-4);
    }

    #[test]
    fn molviewspec_rejects_remote_http_urls_fail_closed() {
        let remote = r#"{
            "kind": "single",
            "root": {
                "kind": "root",
                "children": [
                    { "kind": "download", "params": { "url": "https://files.rcsb.org/download/1CRN.cif" } }
                ]
            }
        }"#;
        let err = parse_molviewspec_to_scene_v1(remote).expect_err("must reject remote URL");
        assert!(err.to_string().contains("offline security policy"));
    }
}
