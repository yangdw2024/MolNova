//! Built-in VMD-Tcl Compatible Command Console & Script Execution Engine.
//!
//! Lets computational chemistry users run standard VMD `.tcl` / `.vmd` visualization
//! commands (such as `vmd_osc_style.tcl`, `rotate x/y/z by <deg>`, `mol addrep`,
//! `color change rgb`, `display projection`, `pbc box`, `hide`/`show`/`isolate`,
//! `opacity`, `ssao`) directly inside MolNova without external Tcl runtime dependencies.

use crate::layers::{LayerDrawMode, VisualLayer, evaluate_layer_mask};
use crate::state::AppState;
use crate::theme::BackdropPreset;
use molnova_core::atom::AtomId;
use molnova_render::camera::ProjectionMode;
use molnova_render::colors::ColorPalette;
use molnova_render::renderer::ShadingStyle;
use std::collections::HashMap;
use std::path::Path;

/// Built-in VMD-Tcl Console & Script Editor State
#[derive(Debug, Clone)]
pub struct VmdTclConsoleState {
    /// Single-line interactive REPL input
    pub command_input: String,
    /// Multi-line `.tcl` / `.vmd` script editor buffer
    pub script_buffer: String,
    /// Command history (for quick recall)
    pub history: Vec<String>,
    /// Output log lines (`(is_error, message)`)
    pub logs: Vec<(bool, String)>,
    /// Persistent VMD 0..32 ColorID RGB table (`[r, g, b]` in 0..255)
    pub vmd_color_table: [[u8; 3]; 33],
    /// Dynamic splitter ratio (0.20..=0.80) between script editor and output log
    pub editor_split_ratio: f32,
    /// Persistent Tcl variables (`set k v`)
    pub vars: HashMap<String, String>,
    /// Pending `mol representation` state before `mol addrep`
    pub pending_draw_mode: LayerDrawMode,
    pub pending_bond_radius: f32,
    pub pending_atom_scale: f32,
    pub pending_selection: String,
    pub pending_use_solid: bool,
    pub pending_solid_rgb: [u8; 3],
    pub pending_palette: ColorPalette,
    pub pending_opacity: f32,
}

impl Default for VmdTclConsoleState {
    fn default() -> Self {
        Self {
            command_input: String::new(),
            script_buffer: String::new(),
            history: Vec::new(),
            logs: vec![(
                false,
                "MolNova VMD-Tcl 控制台就绪。支持单行命令、自由编写多行脚本或导入任意 .tcl/.vmd 文件；输入 `help` 查看全部指令。"
                    .to_string(),
            )],
            vmd_color_table: default_vmd_color_table(),
            editor_split_ratio: 0.56,
            vars: HashMap::new(),
            pending_draw_mode: LayerDrawMode::Licorice,
            pending_bond_radius: 0.18,
            pending_atom_scale: 0.9,
            pending_selection: "all".to_string(),
            pending_use_solid: false,
            pending_solid_rgb: [56, 189, 248],
            pending_palette: ColorPalette::StudioCpk,
            pending_opacity: 1.0,
        }
    }
}

/// Standard VMD ColorID 0..32 palette
pub fn default_vmd_color_table() -> [[u8; 3]; 33] {
    [
        [0, 0, 255],     // 0 blue
        [255, 0, 0],     // 1 red
        [90, 90, 90],    // 2 gray
        [255, 128, 0],   // 3 orange
        [255, 255, 0],   // 4 yellow
        [128, 128, 80],  // 5 tan
        [153, 153, 153], // 6 silver
        [0, 204, 51],    // 7 green
        [255, 255, 255], // 8 white
        [255, 153, 153], // 9 pink
        [64, 210, 230],  // 10 cyan
        [153, 51, 204],  // 11 purple
        [128, 255, 0],   // 12 lime
        [204, 102, 153], // 13 mauve
        [204, 153, 51],  // 14 ochre
        [128, 178, 255], // 15 iceblue
        [15, 15, 18],    // 16 black
        [235, 225, 90],  // 17 yellow2
        [220, 200, 70],  // 18 yellow3
        [120, 210, 80],  // 19 green2
        [60, 170, 90],   // 20 green3
        [60, 195, 210],  // 21 cyan2
        [40, 155, 195],  // 22 cyan3
        [60, 120, 235],  // 23 blue2
        [40, 80, 210],   // 24 blue3
        [130, 80, 220],  // 25 violet
        [170, 90, 225],  // 26 violet2
        [210, 60, 190],  // 27 magenta
        [235, 95, 175],  // 28 magenta2
        [230, 65, 65],   // 29 red2
        [190, 45, 45],   // 30 red3
        [235, 110, 45],  // 31 orange2
        [215, 95, 35],   // 32 orange3
    ]
}

pub const PRESET_OSC_TCL: &str = r#"# VMD 兼容：OSC 有机光伏共混形貌分层渲染脚本
display projection Orthographic
color Display Background white
display depthcue off
hide_h on

# 自定义 VMD ColorID RGB
color change rgb 0 0.00 0.25 0.90
color change rgb 3 0.95 0.35 0.05
color change rgb 6 0.65 0.67 0.72
color change rgb 7 0.00 0.80 0.20

mol delrep all

# 1. 给体 Donor（蓝，甘草棒）
mol representation Licorice 0.18
mol selection resname DON DO PM6 D18
mol color ColorID 0
mol material Opaque
mol addrep top

# 2. 受体 Acceptor（橙红，甘草棒）
mol representation Licorice 0.18
mol selection resname ACC AC Y6 FCL
mol color ColorID 3
mol material Opaque
mol addrep top

# 3. 溶剂 Solvent（半透明淡灰线框）
mol representation Lines 1.0
mol selection resname CF CLF SOL HOH
mol color ColorID 6
mol material Transparent 0.30
mol addrep top

# 4. 晶胞框与视角微调
pbc box -color blue
style clay
rotate y by 20
rotate x by -12
"#;

pub const PRESET_GHOST_HOST_TCL: &str = r#"# 半透明环境 + 核心高光突出脚本（PyMOL / ChimeraX 风格）
display projection Perspective
color Display Background #0D111A
hide_h on
style pbr
ssao on

mol delrep all

# 主体受体：亮青色不透明甘草棒
mol representation Licorice 0.20
mol selection resname ACC AC Y6 FCL
mol color ColorID 10
mol material Opaque
mol addrep top

# 周围给体：32% 半透明范德华云雾衬托
mol representation VDW 0.78
mol selection resname DON DO PM6 D18
mol color ColorID 3
mol material Transparent 0.32
mol addrep top

rotate x by 18
rotate y by 32
"#;

pub const PRESET_VIEW_ROTATE_TCL: &str = r#"# 精确三轴旋转与缩放视角微调示例
display resetview
display projection Orthographic
rotate x by 25
rotate y by -35
rotate z by 10
scale by 1.25
"#;

/// Load and execute a `.tcl` or `.vmd` script from disk
pub fn run_tcl_file(app: &mut AppState, path: &Path) -> Result<usize, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("无法读取脚本 {}: {e}", path.display()))?;
    app.tcl_console.script_buffer = content.clone();
    let count = execute_tcl_script(app, &content);
    app.tcl_console.logs.push((
        false,
        format!(
            "已执行脚本文件 {}（{} 条有效指令）",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("script.tcl"),
            count
        ),
    ));
    Ok(count)
}

/// Execute a multi-line VMD-Tcl script directly on `AppState` (with bounded safe `for`/`foreach`/`if`/`expr`/`incr` control flow).
pub fn execute_tcl_script(app: &mut AppState, script: &str) -> usize {
    let mut steps = 0usize;
    let executed = execute_tcl_block(app, script, 0, &mut steps);

    // Keep log bounded
    if app.tcl_console.logs.len() > 200 {
        let drop_n = app.tcl_console.logs.len() - 200;
        app.tcl_console.logs.drain(0..drop_n);
    }
    executed
}

fn execute_tcl_block(app: &mut AppState, script: &str, depth: usize, steps: &mut usize) -> usize {
    use crate::vmd_tcl_flow::{
        MAX_TCL_EXEC_STEPS, MAX_TCL_RECURSION_DEPTH, eval_tcl_bool, expand_vars_and_expr,
        split_tcl_blocks, split_tcl_raw_words,
    };

    if depth > MAX_TCL_RECURSION_DEPTH {
        app.tcl_console.logs.push((
            true,
            format!("Tcl 嵌套深度超出安全上限 ({MAX_TCL_RECURSION_DEPTH})，已中止"),
        ));
        return 0;
    }

    let mut executed = 0usize;
    for stmt in split_tcl_blocks(script) {
        if *steps >= MAX_TCL_EXEC_STEPS {
            app.tcl_console.logs.push((
                true,
                format!("Tcl 执行步数超出安全上限 ({MAX_TCL_EXEC_STEPS})，已防死循环熔断"),
            ));
            break;
        }
        let raw_words = split_tcl_raw_words(&stmt);
        if raw_words.is_empty() {
            continue;
        }
        let head = raw_words[0].to_ascii_lowercase();
        match head.as_str() {
            "proc" => {
                app.tcl_console.logs.push((
                    false,
                    format!("[compat] 跳过 proc 定义: {}", raw_words.get(1).map(String::as_str).unwrap_or("")),
                ));
            }
            "if" => {
                // `if {cond} {body} ?elseif {cond} {body}? ?else {body}?`
                let mut idx = 1usize;
                let mut branch_taken = false;
                while idx + 1 < raw_words.len() && !branch_taken {
                    let cond = &raw_words[idx];
                    let mut body_idx = idx + 1;
                    if raw_words
                        .get(body_idx)
                        .is_some_and(|w| w.eq_ignore_ascii_case("then"))
                    {
                        body_idx += 1;
                    }
                    let Some(body) = raw_words.get(body_idx) else {
                        break;
                    };
                    match eval_tcl_bool(cond, &app.tcl_console.vars) {
                        Ok(true) => {
                            executed += execute_tcl_block(app, body, depth + 1, steps);
                            branch_taken = true;
                        }
                        Ok(false) => {
                            idx = body_idx + 1;
                            if raw_words
                                .get(idx)
                                .is_some_and(|w| w.eq_ignore_ascii_case("elseif"))
                            {
                                idx += 1;
                            } else if raw_words
                                .get(idx)
                                .is_some_and(|w| w.eq_ignore_ascii_case("else"))
                            {
                                if let Some(else_body) = raw_words.get(idx + 1) {
                                    executed +=
                                        execute_tcl_block(app, else_body, depth + 1, steps);
                                }
                                break;
                            } else {
                                break;
                            }
                        }
                        Err(e) => {
                            app.tcl_console
                                .logs
                                .push((true, format!("if 条件求值失败 `{cond}`: {e}")));
                            break;
                        }
                    }
                }
            }
            "foreach" => {
                // `foreach varName {item1 item2 ...} {body}`
                if raw_words.len() >= 4 {
                    let var_name = raw_words[1].clone();
                    let list_expanded = expand_vars_and_expr(&raw_words[2], &app.tcl_console.vars);
                    let body = raw_words[3].clone();
                    for item in list_expanded.split_whitespace() {
                        if *steps >= MAX_TCL_EXEC_STEPS {
                            break;
                        }
                        *steps += 1;
                        app.tcl_console
                            .vars
                            .insert(var_name.clone(), item.to_string());
                        executed += execute_tcl_block(app, &body, depth + 1, steps);
                    }
                }
            }
            "for" => {
                // `for {init} {cond} {next} {body}`
                if raw_words.len() >= 5 {
                    let init = raw_words[1].clone();
                    let cond = raw_words[2].clone();
                    let next = raw_words[3].clone();
                    let body = raw_words[4].clone();
                    executed += execute_tcl_block(app, &init, depth + 1, steps);
                    while *steps < MAX_TCL_EXEC_STEPS {
                        match eval_tcl_bool(&cond, &app.tcl_console.vars) {
                            Ok(true) => {
                                *steps += 1;
                                executed += execute_tcl_block(app, &body, depth + 1, steps);
                                executed += execute_tcl_block(app, &next, depth + 1, steps);
                            }
                            Ok(false) => break,
                            Err(e) => {
                                app.tcl_console
                                    .logs
                                    .push((true, format!("for 条件求值失败 `{cond}`: {e}")));
                                break;
                            }
                        }
                    }
                    if *steps >= MAX_TCL_EXEC_STEPS {
                        app.tcl_console.logs.push((
                            true,
                            format!(
                                "Tcl 执行步数超出安全上限 ({MAX_TCL_EXEC_STEPS})，已防死循环熔断"
                            ),
                        ));
                    }
                }
            }
            _ => {
                *steps += 1;
                let expanded = expand_vars_and_expr(&stmt, &app.tcl_console.vars);
                if execute_single_statement(app, &expanded) {
                    executed += 1;
                }
            }
        }
    }
    executed
}

fn tokenize_tcl(stmt: &str, vars: &HashMap<String, String>) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut brace_level = 0usize;

    let chars: Vec<char> = stmt.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '{' && !in_quotes {
            if brace_level == 0 && cur.is_empty() {
                brace_level = 1;
                i += 1;
                continue;
            }
            brace_level += 1;
            cur.push(ch);
        } else if ch == '}' && !in_quotes && brace_level > 0 {
            brace_level -= 1;
            if brace_level == 0 {
                tokens.push(std::mem::take(&mut cur));
                i += 1;
                continue;
            }
            cur.push(ch);
        } else if ch == '"' && brace_level == 0 {
            in_quotes = !in_quotes;
        } else if ch.is_whitespace() && !in_quotes && brace_level == 0 {
            if !cur.is_empty() {
                tokens.push(expand_vars(&cur, vars));
                cur.clear();
            }
        } else {
            cur.push(ch);
        }
        i += 1;
    }
    if !cur.is_empty() {
        tokens.push(expand_vars(&cur, vars));
    }
    tokens
}

fn expand_vars(tok: &str, vars: &HashMap<String, String>) -> String {
    if !tok.contains('$') {
        return tok.to_string();
    }
    let mut out = String::new();
    let chars: Vec<char> = tok.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && i + 1 < chars.len() {
            i += 1;
            let mut name = String::new();
            if chars[i] == '{' {
                i += 1;
                while i < chars.len() && chars[i] != '}' {
                    name.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() && chars[i] == '}' {
                    i += 1;
                }
            } else {
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    name.push(chars[i]);
                    i += 1;
                }
            }
            if let Some(val) = vars.get(&name) {
                out.push_str(val);
            } else {
                out.push('$');
                out.push_str(&name);
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn normalize_vmd_selection(expr: &str) -> String {
    // Strip common VMD qualifiers like `and not hydrogen` (handled globally or cleanly)
    let cleaned = expr
        .replace("and not hydrogen", "")
        .replace("not hydrogen", "heavy")
        .replace("noh", "heavy");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "all".to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_named_color(name: &str, table: &[[u8; 3]; 33]) -> Option<[u8; 3]> {
    let lower = name.trim().to_ascii_lowercase();
    if let Some(hex) = lower.strip_prefix('#')
        && hex.len() == 6
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&hex[0..2], 16),
            u8::from_str_radix(&hex[2..4], 16),
            u8::from_str_radix(&hex[4..6], 16),
        )
    {
        return Some([r, g, b]);
    }
    if let Ok(id) = lower.parse::<usize>()
        && id < table.len()
    {
        return Some(table[id]);
    }
    match lower.as_str() {
        "blue" => Some(table[0]),
        "red" => Some(table[1]),
        "gray" | "grey" => Some(table[2]),
        "orange" => Some(table[3]),
        "yellow" => Some(table[4]),
        "tan" => Some(table[5]),
        "silver" => Some(table[6]),
        "green" => Some(table[7]),
        "white" => Some([255, 255, 255]),
        "pink" => Some(table[9]),
        "cyan" => Some(table[10]),
        "purple" => Some(table[11]),
        "lime" => Some(table[12]),
        "iceblue" => Some(table[15]),
        "black" => Some([13, 17, 26]),
        _ => None,
    }
}

fn execute_single_statement(app: &mut AppState, stmt: &str) -> bool {
    let tokens = tokenize_tcl(stmt, &app.tcl_console.vars);
    if tokens.is_empty() {
        return false;
    }
    let cmd = tokens[0].to_ascii_lowercase();
    match cmd.as_str() {
        "help" | "?" => {
            app.tcl_console.logs.push((
                false,
                "支持命令: rotate x|y|z by <deg> | scale by <k> | display projection Ortho/Persp | display resetview | display depthcue on/off | color Display Background <c> | color change rgb <id> <r> <g> <b> | mol delrep all/<i/top> | mol representation Lines/Licorice/CPK/VDW/Points [r] | mol selection <expr> | mol color ColorID <id>/Element | mol material Opaque/Transparent [alpha] | mol addrep | pbc box [-color <c>] | hide/show/isolate/select <expr> | hide_h on/off | opacity <idx> <alpha> | style pbr/clay/toon/glossy | ssao on/off | preset osc/vesta".to_string(),
            ));
            true
        }
        "set" => {
            if tokens.len() >= 3 {
                let val = tokens[2..].join(" ");
                app.tcl_console.vars.insert(tokens[1].clone(), val.clone());
                app.tcl_console
                    .logs
                    .push((false, format!("set {} = {}", tokens[1], val)));
                true
            } else {
                false
            }
        }
        "incr" => {
            if let Some(var) = tokens.get(1) {
                let delta: f64 = tokens
                    .get(2)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(1.0);
                let cur: f64 = app
                    .tcl_console
                    .vars
                    .get(var)
                    .and_then(|s| s.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let next_s = crate::vmd_tcl_flow::format_tcl_number(cur + delta);
                app.tcl_console.vars.insert(var.clone(), next_s);
                true
            } else {
                false
            }
        }
        "animate" => {
            // `animate goto <idx|start|end>`
            if tokens
                .get(1)
                .is_some_and(|s| s.eq_ignore_ascii_case("goto"))
                && let Some(target) = tokens.get(2)
            {
                let total = app
                    .trajectory
                    .as_ref()
                    .map(|t| t.frame_count())
                    .unwrap_or(0);
                if total > 0 {
                    let frame_idx = match target.to_ascii_lowercase().as_str() {
                        "start" | "first" => 0,
                        "end" | "last" => total - 1,
                        other => other.parse::<usize>().unwrap_or(0).min(total - 1),
                    };
                    app.timeline_panel.current_frame = frame_idx;
                    app.apply_trajectory_frame();
                    app.tcl_console
                        .logs
                        .push((false, format!("轨迹定位至第 {frame_idx} 帧 (animate goto)")));
                    return true;
                }
            }
            false
        }
        "puts" => {
            let msg = tokens[1..].join(" ");
            app.tcl_console.logs.push((false, msg));
            true
        }
        "rotate" => {
            // VMD syntax: `rotate x|y|z by <deg>` (or shorthand `rotate x <deg>`)
            if tokens.len() >= 3 {
                let axis_idx = match tokens[1].to_ascii_lowercase().as_str() {
                    "x" => 0u8,
                    "y" => 1u8,
                    "z" => 2u8,
                    _ => {
                        app.tcl_console.logs.push((
                            true,
                            format!("未知旋转轴 `{}`，请使用 x / y / z", tokens[1]),
                        ));
                        return false;
                    }
                };
                let deg_str = if tokens.len() >= 4 && tokens[2].eq_ignore_ascii_case("by") {
                    &tokens[3]
                } else {
                    &tokens[2]
                };
                if let Ok(deg) = deg_str.parse::<f32>() {
                    app.camera.rotate_camera_local_deg(axis_idx, deg);
                    app.tcl_console.logs.push((
                        false,
                        format!("已绕 {} 轴精确旋转 {:.1}°", tokens[1].to_ascii_uppercase(), deg),
                    ));
                    true
                } else {
                    app.tcl_console
                        .logs
                        .push((true, format!("角度解析失败: `{deg_str}`")));
                    false
                }
            } else {
                app.tcl_console
                    .logs
                    .push((true, "用法: rotate x|y|z by <角度>".to_string()));
                false
            }
        }
        "scale" => {
            let factor_str = if tokens.len() >= 3 && tokens[1].eq_ignore_ascii_case("by") {
                &tokens[2]
            } else if tokens.len() >= 2 {
                &tokens[1]
            } else {
                ""
            };
            if let Ok(f) = factor_str.parse::<f32>() {
                app.camera.scale_view_by(f);
                app.tcl_console
                    .logs
                    .push((false, format!("已缩放视角倍率: {f:.3}x")));
                true
            } else {
                app.tcl_console
                    .logs
                    .push((true, "用法: scale by <倍率> (如 1.25)".to_string()));
                false
            }
        }
        "display" => {
            let sub = tokens.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            match sub.as_str() {
                "projection" => {
                    let mode = tokens.get(2).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                    if mode.starts_with("ortho") {
                        app.camera.projection = ProjectionMode::Orthographic;
                        app.tcl_console
                            .logs
                            .push((false, "投影模式 -> 正交 (Orthographic)".to_string()));
                    } else {
                        app.camera.projection = ProjectionMode::Perspective;
                        app.tcl_console
                            .logs
                            .push((false, "投影模式 -> 透视 (Perspective)".to_string()));
                    }
                    true
                }
                "resetview" => {
                    app.dispatch(crate::commands::Command::FitBounds);
                    app.tcl_console
                        .logs
                        .push((false, "已重置并居中适配视角 (display resetview)".to_string()));
                    true
                }
                "depthcue" => {
                    let on = tokens
                        .get(2)
                        .map(|s| matches!(s.to_ascii_lowercase().as_str(), "on" | "1" | "true"))
                        .unwrap_or(false);
                    app.fog_density = if on { 0.45 } else { 0.0 };
                    app.tcl_console.logs.push((
                        false,
                        format!("景深雾化 (depthcue) -> {}", if on { "开启" } else { "关闭" }),
                    ));
                    true
                }
                _ => {
                    app.tcl_console
                        .logs
                        .push((false, format!("[vmd-compat] display {sub} 已兼容忽略")));
                    true
                }
            }
        }
        "color" => {
            let sub = tokens.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            if sub == "display"
                && tokens
                    .get(2)
                    .map(|s| s.eq_ignore_ascii_case("background"))
                    .unwrap_or(false)
            {
                if let Some(col_name) = tokens.get(3) {
                    let lower = col_name.to_ascii_lowercase();
                    if lower == "white" {
                        app.use_custom_bg = false;
                        app.backdrop = BackdropPreset::PaperWhite;
                    } else if lower == "black" || lower == "obsidian" {
                        app.use_custom_bg = false;
                        app.backdrop = BackdropPreset::Obsidian;
                    } else if let Some(rgb) =
                        parse_named_color(col_name, &app.tcl_console.vmd_color_table)
                    {
                        app.use_custom_bg = true;
                        app.custom_bg_rgb = rgb;
                    }
                    app.pending_upload = true;
                    app.tcl_console
                        .logs
                        .push((false, format!("3D 背景色 -> {col_name}")));
                    return true;
                }
            } else if sub == "change"
                && tokens
                    .get(2)
                    .map(|s| s.eq_ignore_ascii_case("rgb"))
                    .unwrap_or(false)
                && tokens.len() >= 7
                && let (Ok(id), Ok(r), Ok(g), Ok(b)) = (
                    tokens[3].parse::<usize>(),
                    tokens[4].parse::<f32>(),
                    tokens[5].parse::<f32>(),
                    tokens[6].parse::<f32>(),
                )
                && id < app.tcl_console.vmd_color_table.len()
            {
                let rgb = [
                    (r.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (g.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (b.clamp(0.0, 1.0) * 255.0).round() as u8,
                ];
                app.tcl_console.vmd_color_table[id] = rgb;
                app.tcl_console.logs.push((
                    false,
                    format!("VMD ColorID {id} -> RGB({}, {}, {})", rgb[0], rgb[1], rgb[2]),
                ));
                return true;
            }
            app.tcl_console
                .logs
                .push((false, format!("[vmd-compat] color {sub}")));
            true
        }
        "mol" => {
            let sub = tokens.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            match sub.as_str() {
                "delrep" => {
                    let target = tokens.get(2).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                    if target == "all" {
                        app.layers.clear();
                        app.multi_layer_enabled = true;
                        app.pending_upload = true;
                        app.tcl_console.logs.push((false, "已清空全部渲染图层 (mol delrep all)".to_string()));
                    } else if let Ok(idx) = target.parse::<usize>()
                        && idx < app.layers.len()
                    {
                        app.layers.remove(idx);
                        app.pending_upload = true;
                        app.tcl_console.logs.push((false, format!("已删除图层 #{idx}")));
                    }
                    true
                }
                "representation" | "rep" => {
                    let rep = tokens.get(2).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                    match rep.as_str() {
                        "licorice" | "bonds" | "stick" | "sticks" => {
                            app.tcl_console.pending_draw_mode = LayerDrawMode::Licorice;
                            if let Some(r) = tokens.get(3).and_then(|s| s.parse::<f32>().ok()) {
                                app.tcl_console.pending_bond_radius = r.clamp(0.06, 0.45);
                            }
                        }
                        "cpk" | "ballstick" => {
                            app.tcl_console.pending_draw_mode = LayerDrawMode::BallStick;
                            if let Some(s) = tokens.get(3).and_then(|s| s.parse::<f32>().ok()) {
                                app.tcl_console.pending_atom_scale = s.clamp(0.25, 2.0);
                            }
                        }
                        "vdw" | "spacefill" => {
                            app.tcl_console.pending_draw_mode = LayerDrawMode::Spacefill;
                            if let Some(s) = tokens.get(3).and_then(|s| s.parse::<f32>().ok()) {
                                app.tcl_console.pending_atom_scale = s.clamp(0.25, 2.0);
                            }
                        }
                        "lines" | "line" | "wireframe" => {
                            app.tcl_console.pending_draw_mode = LayerDrawMode::Wireframe;
                        }
                        "points" | "point" => {
                            app.tcl_console.pending_draw_mode = LayerDrawMode::Points;
                        }
                        _ => {
                            app.tcl_console.pending_draw_mode = LayerDrawMode::BallStick;
                        }
                    }
                    true
                }
                "selection" | "sel" => {
                    let raw = tokens[2..].join(" ");
                    if raw.to_ascii_lowercase().contains("not hydrogen") {
                        app.hide_hydrogens = true;
                    }
                    app.tcl_console.pending_selection = normalize_vmd_selection(&raw);
                    true
                }
                "color" => {
                    let mode = tokens.get(2).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                    if mode == "colorid" {
                        if let Some(id_str) = tokens.get(3)
                            && let Some(rgb) =
                                parse_named_color(id_str, &app.tcl_console.vmd_color_table)
                        {
                            app.tcl_console.pending_use_solid = true;
                            app.tcl_console.pending_solid_rgb = rgb;
                        }
                    } else if mode == "element" || mode == "name" || mode == "type" {
                        app.tcl_console.pending_use_solid = false;
                        app.tcl_console.pending_palette = ColorPalette::StudioCpk;
                    } else if mode == "resname" {
                        app.tcl_console.pending_use_solid = false;
                        app.tcl_console.pending_palette = ColorPalette::VestaClassic;
                    } else if let Some(rgb) =
                        parse_named_color(&mode, &app.tcl_console.vmd_color_table)
                    {
                        app.tcl_console.pending_use_solid = true;
                        app.tcl_console.pending_solid_rgb = rgb;
                    }
                    true
                }
                "material" => {
                    let mat = tokens.get(2).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
                    let explicit_alpha = tokens.get(3).and_then(|s| s.parse::<f32>().ok());
                    match mat.as_str() {
                        "transparent" | "glass" | "glass1" | "glass2" | "glass3" => {
                            app.tcl_console.pending_opacity =
                                explicit_alpha.unwrap_or(0.35).clamp(0.10, 1.0);
                        }
                        "ghost" => {
                            app.tcl_console.pending_opacity =
                                explicit_alpha.unwrap_or(0.22).clamp(0.10, 1.0);
                        }
                        "aochalky" | "ao_chalky" | "ao-chalky" | "tachyon" => {
                            app.tcl_console.pending_opacity =
                                explicit_alpha.unwrap_or(1.0).clamp(0.10, 1.0);
                            app.shading_style = ShadingStyle::AoChalky;
                        }
                        "diffuse" | "softclay" => {
                            app.tcl_console.pending_opacity =
                                explicit_alpha.unwrap_or(1.0).clamp(0.10, 1.0);
                            app.shading_style = ShadingStyle::SoftClay;
                        }
                        "glossy" | "shiny" => {
                            app.tcl_console.pending_opacity =
                                explicit_alpha.unwrap_or(1.0).clamp(0.10, 1.0);
                            app.shading_style = ShadingStyle::GlossyMetallic;
                        }
                        "toon" => {
                            app.tcl_console.pending_opacity =
                                explicit_alpha.unwrap_or(1.0).clamp(0.10, 1.0);
                            app.shading_style = ShadingStyle::PublicationToon;
                        }
                        _ => {
                            app.tcl_console.pending_opacity =
                                explicit_alpha.unwrap_or(1.0).clamp(0.10, 1.0);
                        }
                    }
                    true
                }
                "addrep" => {
                    let idx = app.layers.len() + 1;
                    let layer = VisualLayer {
                        name: format!("Tcl 图层 {idx} ({})", app.tcl_console.pending_selection),
                        enabled: true,
                        selection_expr: app.tcl_console.pending_selection.clone(),
                        draw_mode: app.tcl_console.pending_draw_mode,
                        palette: app.tcl_console.pending_palette,
                        use_custom_color: app.tcl_console.pending_use_solid,
                        custom_rgb: app.tcl_console.pending_solid_rgb,
                        atom_scale: app.tcl_console.pending_atom_scale,
                        bond_radius: app.tcl_console.pending_bond_radius,
                        opacity: app.tcl_console.pending_opacity,
                    };
                    app.tcl_console.logs.push((
                        false,
                        format!(
                            "新增图层 #{idx}: [{}] {:?} alpha={:.0}%",
                            layer.selection_expr,
                            layer.draw_mode,
                            layer.opacity * 100.0
                        ),
                    ));
                    app.layers.push(layer);
                    app.multi_layer_enabled = true;
                    app.pending_upload = true;
                    true
                }
                _ => {
                    app.tcl_console
                        .logs
                        .push((false, format!("[vmd-compat] mol {sub}")));
                    true
                }
            }
        }
        "pbc" => {
            let sub = tokens.get(1).map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            if sub == "off" {
                app.show_unit_cell = false;
                app.tcl_console.logs.push((false, "已隐藏周期性晶胞框 (pbc off)".to_string()));
            } else {
                app.show_unit_cell = true;
                for w in tokens.windows(2) {
                    if w[0].eq_ignore_ascii_case("-color")
                        && let Some(rgb) =
                            parse_named_color(&w[1], &app.tcl_console.vmd_color_table)
                    {
                        app.unit_cell_rgb = rgb;
                    }
                }
                app.tcl_console.logs.push((false, "已显示周期性晶胞框 (pbc box)".to_string()));
            }
            app.pending_upload = true;
            true
        }
        "hide_h" => {
            let on = tokens
                .get(1)
                .map(|s| matches!(s.to_ascii_lowercase().as_str(), "on" | "1" | "true"))
                .unwrap_or(!app.hide_hydrogens);
            app.hide_hydrogens = on;
            app.pending_upload = true;
            app.tcl_console.logs.push((
                false,
                format!("隐藏氢原子 -> {}", if on { "开启" } else { "关闭" }),
            ));
            true
        }
        "opacity" => {
            if tokens.len() >= 3
                && let (Ok(idx), Ok(alpha)) = (tokens[1].parse::<usize>(), tokens[2].parse::<f32>())
            {
                let real_idx = if idx > 0 && idx <= app.layers.len() {
                    idx - 1
                } else {
                    idx
                };
                if let Some(layer) = app.layers.get_mut(real_idx) {
                    layer.opacity = alpha.clamp(0.10, 1.0);
                    app.multi_layer_enabled = true;
                    app.pending_upload = true;
                    app.tcl_console.logs.push((
                        false,
                        format!("图层 {} 透明度 -> {:.0}%", layer.name, layer.opacity * 100.0),
                    ));
                    return true;
                }
            }
            app.tcl_console
                .logs
                .push((true, "用法: opacity <图层序号 1..N> <0.10..1.0>".to_string()));
            false
        }
        "style" => {
            let s = tokens.get(1).map(|x| x.to_ascii_lowercase()).unwrap_or_default();
            app.shading_style = match s.as_str() {
                "aochalky" | "ao_chalky" | "ao-chalky" | "chalky" | "tachyon" => {
                    ShadingStyle::AoChalky
                }
                "clay" | "softclay" | "chimerax" => ShadingStyle::SoftClay,
                "toon" | "cel" => ShadingStyle::PublicationToon,
                "glossy" | "glass" => ShadingStyle::GlossyMetallic,
                "flat" | "ambient" => ShadingStyle::FlatTechnical,
                "neon" | "rim" => ShadingStyle::RimGlow,
                _ => ShadingStyle::StudioPbr,
            };
            app.tcl_console
                .logs
                .push((false, format!("渲染材质风格 -> {:?}", app.shading_style)));
            true
        }
        "ssao" => {
            let on = tokens
                .get(1)
                .map(|s| matches!(s.to_ascii_lowercase().as_str(), "on" | "1" | "true"))
                .unwrap_or(!app.ssao_enabled);
            app.ssao_enabled = on;
            app.tcl_console.logs.push((
                false,
                format!("GPU 实时 SSAO 阴影 -> {}", if on { "开启" } else { "关闭" }),
            ));
            true
        }
        "preset" => {
            let p = tokens.get(1).map(|x| x.to_ascii_lowercase()).unwrap_or_default();
            if p == "vesta" {
                app.apply_vesta_crystal_preset();
                app.tcl_console.logs.push((false, "已应用 VESTA 晶体风格预设".to_string()));
            } else {
                app.apply_vmd_osc_layers_preset();
                app.tcl_console.logs.push((false, "已应用 VMD OSC 经典分层预设".to_string()));
            }
            true
        }
        "hide" | "show" | "isolate" | "select" => {
            let expr = tokens[1..].join(" ");
            let Some(mol) = app.active_scene.clone() else {
                app.tcl_console
                    .logs
                    .push((true, "当前尚未加载分子结构".to_string()));
                return false;
            };
            let mask = evaluate_layer_mask(&mol, &expr, &app.selection, false);
            let mut matched = 0usize;
            match cmd.as_str() {
                "hide" => {
                    for (i, &m) in mask.iter().enumerate() {
                        if m {
                            app.selection_panel.hidden_atoms.insert(AtomId(i as u32));
                            matched += 1;
                        }
                    }
                    app.pending_upload = true;
                    app.tcl_console
                        .logs
                        .push((false, format!("已隐藏 {matched} 个原子 ({expr})")));
                }
                "show" => {
                    if expr.trim().is_empty() || expr.eq_ignore_ascii_case("all") {
                        app.selection_panel.hidden_atoms.clear();
                        matched = mol.atoms.len();
                    } else {
                        for (i, &m) in mask.iter().enumerate() {
                            if m {
                                app.selection_panel.hidden_atoms.remove(&AtomId(i as u32));
                                matched += 1;
                            }
                        }
                    }
                    app.pending_upload = true;
                    app.tcl_console
                        .logs
                        .push((false, format!("已显示 {matched} 个原子 ({expr})")));
                }
                "isolate" => {
                    app.selection_panel.hidden_atoms.clear();
                    for (i, &m) in mask.iter().enumerate() {
                        if m {
                            matched += 1;
                        } else {
                            app.selection_panel.hidden_atoms.insert(AtomId(i as u32));
                        }
                    }
                    app.pending_upload = true;
                    app.tcl_console
                        .logs
                        .push((false, format!("仅显示 {matched} 个原子 ({expr})")));
                }
                "select" => {
                    app.selection.clear();
                    for (i, &m) in mask.iter().enumerate() {
                        if m {
                            app.selection.set(AtomId(i as u32), true);
                            matched += 1;
                        }
                    }
                    app.pending_upload = true;
                    app.tcl_console
                        .logs
                        .push((false, format!("已选中 {matched} 个原子 ({expr})")));
                }
                _ => {}
            }
            true
        }
        "axes" | "menu" | "light" | "package" | "after" | "source" | "render" => {
            app.tcl_console
                .logs
                .push((false, format!("[vmd-compat] {cmd} 已安全跳过")));
            true
        }
        _ => {
            app.tcl_console.logs.push((
                true,
                format!("未识别命令 `{}`（输入 `help` 查看支持列表）", tokens[0]),
            ));
            false
        }
    }
}

/// Render the floating VMD-Tcl Console & Script Runner window
pub fn ui_tcl_console_window(app: &mut AppState, ctx: &egui::Context) {
    if !app.show_tcl_console {
        return;
    }
    let zh = app.i18n.locale == crate::i18n::Locale::ZhCn;
    let mut open = app.show_tcl_console;
    let mut run_cmd: Option<String> = None;
    let mut run_script = false;

    let default_sz = crate::theme::adaptive_window_size(ctx, 620.0, 520.0, 320.0, 220.0);
    egui::Window::new(if zh {
        "VMD-Tcl 兼容命令控制台 & 脚本工作台"
    } else {
        "VMD-Tcl Command Console & Script Runner"
    })
    .id(egui::Id::from(egui::ViewportId::from_hash_of(
        "vmd_tcl_console_win",
    )))
    .open(&mut open)
    .default_pos(crate::theme::centered_window_pos(ctx, default_sz.x, default_sz.y))
    .default_size(default_sz)
    .min_size([320.0, 220.0])
    .constrain_to(crate::theme::unconfined_window_rect(ctx))
    .resizable(true)
    .collapsible(true)
    .show(ctx, |ui| {
        // 顶部快捷操作栏：导入 .tcl/.vmd、执行脚本、清空、可选参考模板
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(if zh { "导入并运行 .tcl/.vmd..." } else { "Import .tcl/.vmd..." })
                .clicked()
            {
                app.pending_open_tcl = true;
            }
            if ui
                .button(if zh { "运行下方脚本" } else { "Run Script" })
                .clicked()
            {
                run_script = true;
            }
            if ui.small_button(if zh { "清空脚本" } else { "Clear Script" }).clicked() {
                app.tcl_console.script_buffer.clear();
            }
            if ui.small_button(if zh { "清空日志" } else { "Clear Log" }).clicked() {
                app.tcl_console.logs.clear();
            }
            ui.separator();
            egui::ComboBox::from_id_salt("tcl_optional_templates")
                .selected_text(if zh { "插入示例片段..." } else { "Insert Example..." })
                .width(122.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(false, if zh { "OSC 分层渲染示例" } else { "OSC Layers Example" })
                        .clicked()
                    {
                        app.tcl_console.script_buffer = PRESET_OSC_TCL.to_string();
                    }
                    if ui
                        .selectable_label(false, if zh { "半透明主客体对比示例" } else { "Transparent Host-Guest" })
                        .clicked()
                    {
                        app.tcl_console.script_buffer = PRESET_GHOST_HOST_TCL.to_string();
                    }
                    if ui
                        .selectable_label(false, if zh { "精确三轴旋转示例" } else { "3-Axis Rotation" })
                        .clicked()
                    {
                        app.tcl_console.script_buffer = PRESET_VIEW_ROTATE_TCL.to_string();
                    }
                });
        });

        ui.add_space(6.0);

        // 单行实时交互命令输入 (REPL)
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("vmd>").monospace().strong());
            let resp = ui.add(
                egui::TextEdit::singleline(&mut app.tcl_console.command_input)
                    .font(egui::TextStyle::Monospace)
                    .hint_text(if zh {
                        "输入任意命令如: rotate y by 45; scale by 1.2; opacity 1 0.35; help"
                    } else {
                        "e.g. rotate y by 45; scale by 1.2; opacity 1 0.35; help"
                    })
                    .desired_width((ui.available_width() - 62.0).max(120.0)),
            );
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if enter || ui.button(if zh { "执行" } else { "Run" }).clicked() {
                let cmd = app.tcl_console.command_input.trim().to_string();
                if !cmd.is_empty() {
                    run_cmd = Some(cmd);
                    app.tcl_console.command_input.clear();
                }
            }
        });

        ui.add_space(6.0);

        // 全动态自适应高度：拖动窗口边缘或拖动中间分隔条即可自由调整编辑区与日志区比例，零死高度！
        let total_avail = ui.available_height().max(160.0);
        let chrome_h = 56.0;
        let usable_h = (total_avail - chrome_h).max(110.0);
        let split = app.tcl_console.editor_split_ratio.clamp(0.20, 0.80);
        let editor_h = (usable_h * split).max(60.0);
        let log_h = (usable_h - editor_h).max(48.0);

        ui.label(
            egui::RichText::new(if zh {
                "多行 VMD-Tcl 脚本编辑器（自由输入或导入 .tcl/.vmd，窗口可任意拉伸）"
            } else {
                "Multi-line VMD-Tcl Script Editor (resizable)"
            })
            .strong()
            .small(),
        );
        egui::ScrollArea::both()
            .id_salt("tcl_script_editor_scroll")
            .min_scrolled_height(editor_h)
            .max_height(editor_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_sized(
                    [ui.available_width(), editor_h],
                    egui::TextEdit::multiline(&mut app.tcl_console.script_buffer)
                        .font(egui::TextStyle::Monospace)
                        .hint_text(if zh {
                            "# 在此自由编写任意 VMD-Tcl 脚本，或点击左上角“导入并运行 .tcl/.vmd...”\n# 例如：\n#   rotate y by 30\n#   hide resname CF\n#   style clay"
                        } else {
                            "# Type any VMD-Tcl script here, or click Import .tcl/.vmd..."
                        }),
                );
            });

        // 可拖拽高度分隔条（鼠标上下拖动即可实时分配编辑区与日志区高度）
        let mut editor_px = editor_h;
        if crate::theme::draggable_hsplitter(
            ui,
            "tcl_editor_log_hsplit",
            &mut editor_px,
            60.0,
            (usable_h - 48.0).max(60.0),
            ui.visuals().dark_mode,
        ) {
            app.tcl_console.editor_split_ratio = (editor_px / usable_h.max(1.0)).clamp(0.18, 0.84);
        }

        // 执行输出日志（自动填满剩余窗口高度，支持双向滚动）
        ui.label(
            egui::RichText::new(if zh { "执行输出日志（拖动上方分隔线或窗口边缘可自由调高）" } else { "Console Output" })
                .strong()
                .small(),
        );
        egui::ScrollArea::both()
            .id_salt("tcl_console_log_scroll")
            .stick_to_bottom(true)
            .min_scrolled_height(log_h)
            .max_height(log_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (is_err, line) in &app.tcl_console.logs {
                    let rt = egui::RichText::new(line).monospace().size(12.0);
                    if *is_err {
                        ui.label(rt.color(egui::Color32::from_rgb(239, 68, 68)));
                    } else {
                        ui.label(rt);
                    }
                }
            });
    });

    app.show_tcl_console = open;

    if let Some(cmd) = run_cmd {
        app.tcl_console.history.push(cmd.clone());
        app.tcl_console.logs.push((false, format!("vmd> {cmd}")));
        execute_tcl_script(app, &cmd);
    }
    if run_script {
        let script = app.tcl_console.script_buffer.clone();
        let n = execute_tcl_script(app, &script);
        app.tcl_console
            .logs
            .push((false, format!("--- 脚本执行完成（共 {n} 条指令）---")));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tcl_executes_vmd_osc_script_and_axis_rotations() {
        let mut app = AppState::new();
        let eye_before = app.camera.eye;
        let count = execute_tcl_script(&mut app, PRESET_OSC_TCL);
        assert!(count >= 15);
        assert_eq!(app.camera.projection, ProjectionMode::Orthographic);
        assert!(app.multi_layer_enabled);
        assert_eq!(app.layers.len(), 3);
        assert!((app.layers[2].opacity - 0.30).abs() < 1e-3);
        assert!(app.show_unit_cell);
        assert!((app.camera.eye - eye_before).norm() > 1e-3);
    }

    #[test]
    fn tcl_variable_substitution_and_opacity_command() {
        let mut app = AppState::new();
        execute_tcl_script(&mut app, "set deg 45\nrotate y by $deg\nopacity 1 0.40");
        assert!((app.layers[0].opacity - 0.40).abs() < 1e-3);
    }

    #[test]
    fn tcl_safe_control_flow_for_foreach_if_expr_and_runaway_guard() {
        let mut app = AppState::new();
        let script = r#"
            set sum 0
            for {set i 1} {$i <= 4} {incr i} {
                set sum [expr {$sum + $i}]
                rotate y by 5
            }
            set hits 0
            foreach tag {DON ACC SOL} {
                if {$tag == 0 || $sum == 10} {
                    incr hits
                }
            }
            if {$sum == 10} {
                style aochalky
            } else {
                style flat
            }
        "#;
        let n = execute_tcl_script(&mut app, script);
        assert!(n >= 8);
        assert_eq!(app.tcl_console.vars.get("sum").map(String::as_str), Some("10"));
        assert_eq!(app.tcl_console.vars.get("hits").map(String::as_str), Some("3"));
        assert_eq!(app.shading_style, ShadingStyle::AoChalky);

        // Runaway infinite loop must trip MAX_TCL_EXEC_STEPS cleanly without hanging
        execute_tcl_script(&mut app, "for {set k 0} {$k >= 0} {incr k} { set x $k }");
        assert!(
            app.tcl_console
                .logs
                .iter()
                .any(|(is_err, msg)| *is_err && msg.contains("防死循环熔断"))
        );
    }
}
