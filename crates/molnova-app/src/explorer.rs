//! MolNova Explorer / Game Mode state, hotkeys (F6-F9, Shift+F, Esc),
//! PBC Wrap Walk, lightweight boundary ghost band, Octree PoreCollider,
//! and heuristic conjugated core mask for raw `.gro`/`.pdb` files.

use molnova_core::molecule::{Molecule, UnitCell};
use molnova_core::spatial::Octree;
use molnova_render::camera::{Camera, CameraMode, ExplorerUniforms};
use nalgebra::{Matrix3, Point3, Vector3};
use winit::keyboard::{Key, NamedKey};

/// Explicit HUD label displayed when the lightweight heuristic conjugated core mask is active
/// prior to running full `compute_osc_morphology`.
pub const HEURISTIC_CORE_MASK_LABEL: &str = "Heuristic Conjugated Core Mask";
pub const OSC_MORPHOLOGY_MASK_LABEL: &str = "OSC Morphology Mask";

/// Default PBC boundary ghost band thickness in Angstroms.
pub const DEFAULT_GHOST_BAND_THICKNESS_ANG: f64 = 18.0;

/// Damping time constant (seconds) for damped FreeFly velocity integration.
pub const FREEFLY_DAMPING_TAU_S: f32 = 0.08;

/// Clamp bounds for real frame `dt` (seconds).
pub const DT_MIN_S: f32 = 0.001;
pub const DT_MAX_S: f32 = 0.05;

/// OPV quick visual presets mapped to `F6`鈥揱F9` (`F1` is intentionally never bound).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OpvVisualPreset {
    #[default]
    None,
    /// `F6`: Alkyl Ghost / Skeleton X-Ray (dims aliphatic sidechains, highlights conjugated core).
    AlkylGhost,
    /// `F7`: Donor / Acceptor / Other phase dual coloring.
    PhaseView,
    /// `F8`: Face-on / Edge-on orientation tilt angle coloring.
    Orientation,
    /// `F9`: D-A interface dimer focus.
    InterfaceDimers,
}

impl OpvVisualPreset {
    /// Map a `winit` key to an OPV preset. `F1` and `F11` are deliberately untouched.
    pub fn from_key(key: &Key) -> Option<Self> {
        match key {
            Key::Named(NamedKey::F6) => Some(Self::AlkylGhost),
            Key::Named(NamedKey::F7) => Some(Self::PhaseView),
            Key::Named(NamedKey::F8) => Some(Self::Orientation),
            Key::Named(NamedKey::F9) => Some(Self::InterfaceDimers),
            _ => None,
        }
    }

    pub fn gpu_preset_mode(self) -> u32 {
        match self {
            Self::None => 0,
            Self::AlkylGhost => 1,
            Self::PhaseView => 2,
            Self::Orientation => 3,
            Self::InterfaceDimers => 4,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::None => "Standard",
            Self::AlkylGhost => "F6: Alkyl Ghost",
            Self::PhaseView => "F7: Phase View",
            Self::Orientation => "F8: Orientation",
            Self::InterfaceDimers => "F9: Interface Dimers",
        }
    }
}

/// Collision mode during Explorer flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollisionMode {
    /// Freely pass through all atoms.
    #[default]
    Ghost,
    /// Probe sphere slides along local free-volume pores via `Octree`.
    PoreCollider,
}

/// Persistent state for Explorer / Game Mode (Phase 0 + Phase 1).
#[derive(Debug, Clone)]
pub struct ExplorerState {
    pub enabled: bool,
    pub mouse_locked: bool,
    pub bubble_radius_ang: f32,
    pub fade_width_ang: f32,
    pub headlamp_boost: f32,
    pub focus_range_ang: f32,
    pub far_fade_power: f32,
    pub sonar_active: bool,
    pub sonar_radius_ang: f32,
    pub sonar_width_ang: f32,
    pub sonar_max_radius_ang: f32,
    pub sonar_speed_ang_per_s: f32,
    pub sonar_mode: u32,
    pub sonar_origin: [f32; 3],
    pub highlight_color: [f32; 4],
    pub xray_ghost_alpha: f32,
    pub pbc_wrap_walk: bool,
    pub collision_mode: CollisionMode,
    pub collider_radius_ang: f32,
    pub visual_preset: OpvVisualPreset,
    pub heuristic_mask_enabled: bool,
    pub using_real_osc_mask: bool,
    pub micro_env: Option<MicroEnvCard>,
    pub rider: RiderState,
    pub imd_host: String,
    pub imd_port: u16,
    pub imd_max_force: f32,
    pub imd_status_label: String,
    pub imd_connected: bool,
    pub imd_last_temp: Option<f32>,
    pub imd_last_etot: Option<f32>,
    pub imd_last_force_mag: f32,
    pub imd_energy_sparkline: Vec<f32>,
    pub toy_sandbox_enabled: bool,
    pub show_imd_panel: bool,
    pub imd_connect_requested: bool,
    pub imd_disconnect_requested: bool,
    pub imd_pause_requested: bool,
    pub imd_go_requested: bool,
    pub imd_pull_requested: bool,
    pub toy_reset_requested: bool,
    pub pbc_ghost_count: usize,
    pub velocity: [f32; 3],
    pub base_speed_ang_per_s: f32,
    pub sprint: bool,
    pub mouse_sensitivity: f32,
    pub saved_camera_mode: CameraMode,
    pub alt_held: bool,
    pub window_focused: bool,
    pub last_cursor_grab_ok: bool,
}

impl Default for ExplorerState {
    fn default() -> Self {
        Self {
            enabled: false,
            mouse_locked: false,
            bubble_radius_ang: 5.5,
            fade_width_ang: 2.5,
            headlamp_boost: 0.28,
            focus_range_ang: 45.0,
            far_fade_power: 1.4,
            sonar_active: false,
            sonar_radius_ang: 0.0,
            sonar_width_ang: 2.5,
            sonar_max_radius_ang: 85.0,
            sonar_speed_ang_per_s: 36.0,
            sonar_mode: 0,
            sonar_origin: [0.0, 0.0, 0.0],
            highlight_color: [0.12, 0.88, 1.0, 1.0],
            xray_ghost_alpha: 0.18,
            pbc_wrap_walk: true,
            collision_mode: CollisionMode::Ghost,
            collider_radius_ang: 1.6,
            visual_preset: OpvVisualPreset::None,
            heuristic_mask_enabled: true,
            using_real_osc_mask: false,
            micro_env: None,
            rider: RiderState::default(),
            imd_host: "127.0.0.1".to_string(),
            imd_port: 8888,
            imd_max_force: 50.0,
            imd_status_label: "Disconnected".to_string(),
            imd_connected: false,
            imd_last_temp: None,
            imd_last_etot: None,
            imd_last_force_mag: 0.0,
            imd_energy_sparkline: Vec::new(),
            toy_sandbox_enabled: false,
            show_imd_panel: false,
            imd_connect_requested: false,
            imd_disconnect_requested: false,
            imd_pause_requested: false,
            imd_go_requested: false,
            imd_pull_requested: false,
            toy_reset_requested: false,
            pbc_ghost_count: 0,
            velocity: [0.0, 0.0, 0.0],
            base_speed_ang_per_s: 16.0,
            sprint: false,
            mouse_sensitivity: 0.0026,
            saved_camera_mode: CameraMode::Orbit,
            alt_held: false,
            window_focused: true,
            last_cursor_grab_ok: false,
        }
    }
}

impl ExplorerState {
    /// Toggle Explorer Mode in-place at the current camera position (zero teleport).
    pub fn toggle_in_place(&mut self, camera: &mut Camera) -> bool {
        if self.enabled {
            self.enabled = false;
            self.force_unlock();
            camera.mode = self.saved_camera_mode;
        } else {
            self.saved_camera_mode = camera.mode;
            self.enabled = true;
            camera.mode = CameraMode::FreeFly;
            self.velocity = [0.0, 0.0, 0.0];
            self.mouse_locked = self.window_focused && !self.alt_held;
        }
        self.enabled
    }

    /// Immediately release mouse lock and zero out residual velocity/sprint.
    pub fn force_unlock(&mut self) {
        self.mouse_locked = false;
        self.velocity = [0.0, 0.0, 0.0];
        self.sprint = false;
    }

    /// Rigid same-frame safety gate: unlock cursor and clear motion on Esc, Alt,
    /// window unfocus, or egui text input focus.
    pub fn apply_safety_gates(
        &mut self,
        esc_pressed: bool,
        alt_held: bool,
        window_focused: bool,
        egui_wants_keyboard: bool,
    ) {
        self.alt_held = alt_held;
        self.window_focused = window_focused;
        if esc_pressed || alt_held || !window_focused || egui_wants_keyboard {
            self.force_unlock();
        }
    }

    /// Trigger a radial feature sonar wave originating at the camera eye.
    pub fn trigger_sonar(&mut self, origin: [f32; 3]) {
        if origin.iter().all(|v| v.is_finite()) {
            self.sonar_origin = origin;
        }
        self.sonar_radius_ang = 0.5;
        self.sonar_active = true;
    }

    /// Advance the active sonar pulse ring.
    pub fn step_sonar(&mut self, dt_raw: f32) {
        if !self.sonar_active || !dt_raw.is_finite() {
            return;
        }
        let dt = dt_raw.clamp(DT_MIN_S, DT_MAX_S);
        self.sonar_radius_ang += self.sonar_speed_ang_per_s * dt;
        if self.sonar_radius_ang > self.sonar_max_radius_ang {
            self.sonar_active = false;
            self.sonar_radius_ang = 0.0;
        }
    }

    /// Toggle or switch OPV quick visual preset (`F6`鈥揱F9`).
    pub fn toggle_preset(&mut self, preset: OpvVisualPreset) {
        if self.visual_preset == preset {
            self.visual_preset = OpvVisualPreset::None;
        } else {
            self.visual_preset = preset;
        }
    }

    /// HUD label describing the active core mask when `AlkylGhost` is enabled.
    pub fn active_mask_badge(&self) -> Option<&'static str> {
        if !self.enabled {
            return None;
        }
        if self.using_real_osc_mask {
            Some(OSC_MORPHOLOGY_MASK_LABEL)
        } else if self.heuristic_mask_enabled {
            Some(HEURISTIC_CORE_MASK_LABEL)
        } else {
            None
        }
    }

    /// Build GPU `ExplorerUniforms` (80 B). Returns disabled uniforms (`enabled = 0.0`)
    /// whenever Explorer Mode is off so existing rendering stays bit-identical.
    pub fn to_uniforms(&self, camera: &Camera) -> ExplorerUniforms {
        if !self.enabled {
            return ExplorerUniforms::disabled();
        }
        let sonar_r = if self.sonar_active {
            self.sonar_radius_ang
        } else {
            0.0
        };
        let ghost_alpha = if self.visual_preset == OpvVisualPreset::AlkylGhost {
            self.xray_ghost_alpha
        } else {
            1.0
        };
        ExplorerUniforms {
            flags_and_radii: [
                1.0,
                self.bubble_radius_ang.max(0.0),
                self.fade_width_ang.max(0.05),
                self.headlamp_boost.max(0.0),
            ],
            focus_and_sonar: [
                self.focus_range_ang.max(self.bubble_radius_ang + 1.0),
                self.far_fade_power.max(0.25),
                sonar_r,
                self.sonar_width_ang.max(0.25),
            ],
            sonar_origin_and_mode: [
                self.sonar_origin[0],
                self.sonar_origin[1],
                self.sonar_origin[2],
                self.sonar_mode as f32,
            ],
            highlight_color: self.highlight_color,
            clip_center_and_pad: [camera.eye.x, camera.eye.y, camera.eye.z, ghost_alpha],
        }
    }

    /// Integrate damped FreeFly velocity and mouse look delta with NaN/Inf guards,
    /// optional PBC Wrap Walk, and optional `Octree` PoreCollider sliding.
    pub fn step_movement(
        &mut self,
        dt_raw: f32,
        move_axes: (f32, f32, f32),
        look_delta: (f32, f32),
        camera: &mut Camera,
        cell: Option<&UnitCell>,
        collider: Option<(&Octree, &Molecule)>,
    ) {
        if !self.enabled {
            return;
        }
        let dt = if dt_raw.is_finite() {
            dt_raw.clamp(DT_MIN_S, DT_MAX_S)
        } else {
            return;
        };

        // 1. Apply finite mouse/stick look delta.
        let (dx, dy) = look_delta;
        if self.mouse_locked && dx.is_finite() && dy.is_finite() && (dx != 0.0 || dy != 0.0) {
            let yaw = -dx * self.mouse_sensitivity;
            let pitch = -dy * self.mouse_sensitivity;
            camera.freefly(0.0, 0.0, 0.0, yaw, pitch);
        }

        // 2. Sanitize move axes and compute target world-space velocity.
        let fwd_in = if move_axes.0.is_finite() {
            move_axes.0.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let right_in = if move_axes.1.is_finite() {
            move_axes.1.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let up_in = if move_axes.2.is_finite() {
            move_axes.2.clamp(-1.0, 1.0)
        } else {
            0.0
        };

        let mut forward = camera.target - camera.eye;
        if forward.norm_squared() < 1e-8 {
            forward = Vector3::new(0.0, 0.0, -1.0);
        } else {
            forward.normalize_mut();
        }
        let up_ref = if camera.up.norm_squared() < 1e-8 {
            Vector3::y()
        } else {
            camera.up.normalize()
        };
        let mut right = forward.cross(&up_ref);
        if right.norm_squared() < 1e-8 {
            right = Vector3::x();
        } else {
            right.normalize_mut();
        }

        let mut desired_dir = forward * fwd_in + right * right_in + up_ref * up_in;
        let mag = desired_dir.norm();
        if mag > 1.0 {
            desired_dir /= mag;
        }

        let speed_mul = if self.sprint { 3.0 } else { 1.0 };
        let speed = self.base_speed_ang_per_s.max(0.1) * speed_mul;
        let target_vel = desired_dir * speed;

        // Exponential approach / braking damping (tau = 0.08 s).
        let alpha = 1.0 - (-dt / FREEFLY_DAMPING_TAU_S).exp();
        for i in 0..3 {
            let v = self.velocity[i] + (target_vel[i] - self.velocity[i]) * alpha;
            self.velocity[i] = if v.is_finite() { v } else { 0.0 };
        }

        let delta = Vector3::new(
            self.velocity[0] * dt,
            self.velocity[1] * dt,
            self.velocity[2] * dt,
        );
        if delta.iter().all(|v| v.is_finite()) {
            camera.eye += delta;
            camera.target += delta;
        }

        // 3. Optional PoreCollider push-out and tangent velocity slide.
        if self.collision_mode == CollisionMode::PoreCollider
            && let Some((octree, mol)) = collider
            && !mol.atoms.is_empty()
        {
            let prev_eye = [
                camera.eye.x as f64,
                camera.eye.y as f64,
                camera.eye.z as f64,
            ];
            let mut eye_f64 = prev_eye;
            resolve_pore_collision(
                &mut eye_f64,
                &mut self.velocity,
                self.collider_radius_ang.max(0.2) as f64,
                octree,
                mol,
            );
            let push = Vector3::new(
                (eye_f64[0] - prev_eye[0]) as f32,
                (eye_f64[1] - prev_eye[1]) as f32,
                (eye_f64[2] - prev_eye[2]) as f32,
            );
            if push.iter().all(|v| v.is_finite()) {
                camera.eye += push;
                camera.target += push;
            }
        }

        // 4. Optional PBC Wrap Walk inside UnitCell [0, 1)^3.
        if self.pbc_wrap_walk
            && let Some(uc) = cell
        {
            pbc_wrap_camera(camera, uc);
        }

        self.step_sonar(dt);
    }
}

/// Convert `UnitCell::matrix_angstrom` (column vectors v1, v2, v3) into `Matrix3<f64>`.
/// Returns `None` for degenerate / zero-volume / non-finite cells.
pub fn unit_cell_matrix(cell: &UnitCell) -> Option<Matrix3<f64>> {
    let m = cell.matrix_angstrom;
    let mat = Matrix3::new(
        m[0][0], m[1][0], m[2][0], m[0][1], m[1][1], m[2][1], m[0][2], m[1][2], m[2][2],
    );
    if !mat.iter().all(|v| v.is_finite()) {
        return None;
    }
    if mat.determinant().abs() < 1e-6 {
        return None;
    }
    Some(mat)
}

/// Wrap camera `eye` and `target` synchronously into fractional coordinates `[0, 1)^3`.
/// Supports orthogonal and triclinic cells; returns `false` if the cell is degenerate.
pub fn pbc_wrap_camera(camera: &mut Camera, cell: &UnitCell) -> bool {
    let Some(mat) = unit_cell_matrix(cell) else {
        return false;
    };
    let Some(inv) = mat.try_inverse() else {
        return false;
    };
    let eye = Vector3::new(
        camera.eye.x as f64,
        camera.eye.y as f64,
        camera.eye.z as f64,
    );
    if !eye.iter().all(|v| v.is_finite()) {
        return false;
    }
    let frac = inv * eye;
    let wrapped = Vector3::new(
        frac.x - frac.x.floor(),
        frac.y - frac.y.floor(),
        frac.z - frac.z.floor(),
    );
    let shift = mat * (wrapped - frac);
    if !shift.iter().all(|v| v.is_finite()) || shift.norm_squared() < 1e-18 {
        return false;
    }
    let shift_f32 = Vector3::new(shift.x as f32, shift.y as f32, shift.z as f32);
    camera.eye = Point3::from(camera.eye.coords + shift_f32);
    camera.target = Point3::from(camera.target.coords + shift_f32);
    true
}

/// Lightweight PBC boundary ghost band: only emits periodic mirror instances for atoms
/// within `edge_thickness_ang` of any of the 6 unit cell faces (avoiding 27x blow-up).
/// Returns `(atom_index, lattice_shift, mirrored_position_ang)`.
pub fn collect_pbc_ghost_band(
    mol: &Molecule,
    cell: &UnitCell,
    edge_thickness_ang: f64,
) -> Vec<(usize, [i8; 3], [f64; 3])> {
    let mut out = Vec::new();
    if mol.atoms.is_empty() || !edge_thickness_ang.is_finite() || edge_thickness_ang <= 0.0 {
        return out;
    }
    let Some(mat) = unit_cell_matrix(cell) else {
        return out;
    };
    let Some(inv) = mat.try_inverse() else {
        return out;
    };

    // Perpendicular thickness along each fractional axis = |v_i 脳 v_j| / |det|
    let v0 = mat.column(0).into_owned();
    let v1 = mat.column(1).into_owned();
    let v2 = mat.column(2).into_owned();
    let vol = mat.determinant().abs();
    let h0 = vol / v1.cross(&v2).norm().max(1e-9);
    let h1 = vol / v2.cross(&v0).norm().max(1e-9);
    let h2 = vol / v0.cross(&v1).norm().max(1e-9);

    let f0 = (edge_thickness_ang / h0.max(1e-6)).min(0.49);
    let f1 = (edge_thickness_ang / h1.max(1e-6)).min(0.49);
    let f2 = (edge_thickness_ang / h2.max(1e-6)).min(0.49);
    let f_thresh = [f0, f1, f2];

    for idx in 0..mol.atoms.len() {
        let base = idx * 3;
        if base + 2 >= mol.atoms.positions.len() {
            break;
        }
        let p = Vector3::new(
            mol.atoms.positions[base],
            mol.atoms.positions[base + 1],
            mol.atoms.positions[base + 2],
        );
        if !p.iter().all(|v| v.is_finite()) {
            continue;
        }
        let frac = inv * p;
        let mut s_opts: [Vec<i8>; 3] = [vec![0], vec![0], vec![0]];
        for axis in 0..3 {
            let f = frac[axis] - frac[axis].floor();
            if f < f_thresh[axis] {
                s_opts[axis].push(1);
            }
            if f > 1.0 - f_thresh[axis] {
                s_opts[axis].push(-1);
            }
        }
        for &sa in &s_opts[0] {
            for &sb in &s_opts[1] {
                for &sc in &s_opts[2] {
                    if sa == 0 && sb == 0 && sc == 0 {
                        continue;
                    }
                    let shift = mat * Vector3::new(sa as f64, sb as f64, sc as f64);
                    let mp = p + shift;
                    out.push((idx, [sa, sb, sc], [mp.x, mp.y, mp.z]));
                }
            }
        }
    }
    out
}

/// Resolve camera sphere-probe collision against nearby atoms using `Octree::query_sphere`.
/// Pushes `eye` outward along contact normals and projects velocity onto the tangent plane.
pub fn resolve_pore_collision(
    eye: &mut [f64; 3],
    velocity: &mut [f32; 3],
    probe_radius: f64,
    octree: &Octree,
    mol: &Molecule,
) -> usize {
    if !probe_radius.is_finite() || probe_radius <= 0.0 || mol.atoms.is_empty() {
        return 0;
    }
    let query_r = probe_radius + 2.2;
    let candidates = octree.query_sphere(*eye, query_r);
    let mut contacts = 0usize;

    for idx in candidates {
        let i = idx as usize;
        let base = i * 3;
        if i >= mol.atoms.len() || base + 2 >= mol.atoms.positions.len() {
            continue;
        }
        let atom_r = approximate_vdw_radius(mol.atoms.elements[i].0);
        let min_dist = probe_radius + atom_r;
        let dx = eye[0] - mol.atoms.positions[base];
        let dy = eye[1] - mol.atoms.positions[base + 1];
        let dz = eye[2] - mol.atoms.positions[base + 2];
        let d2 = dx * dx + dy * dy + dz * dz;
        if d2 < min_dist * min_dist {
            contacts += 1;
            let d = d2.sqrt();
            let (nx, ny, nz) = if d > 1e-6 {
                (dx / d, dy / d, dz / d)
            } else {
                (0.0, 1.0, 0.0)
            };
            let push = min_dist - d;
            eye[0] += nx * push;
            eye[1] += ny * push;
            eye[2] += nz * push;

            let vn = velocity[0] as f64 * nx + velocity[1] as f64 * ny + velocity[2] as f64 * nz;
            if vn < 0.0 {
                velocity[0] -= (vn * nx) as f32;
                velocity[1] -= (vn * ny) as f32;
                velocity[2] -= (vn * nz) as f32;
            }
        }
    }
    contacts
}

fn approximate_vdw_radius(element: u8) -> f64 {
    match element {
        1 => 1.20,  // H
        6 => 1.70,  // C
        7 => 1.55,  // N
        8 => 1.52,  // O
        9 => 1.47,  // F
        16 => 1.80, // S
        17 => 1.75, // Cl
        35 => 1.85, // Br
        _ => 1.65,
    }
}

/// Lightweight heuristic conjugated-core vs aliphatic-sidechain tagger for raw `.gro`/`.pdb`
/// files before full `compute_osc_morphology` runs.
/// Returns `Vec<bool>` where `true` indicates a likely conjugated core atom.
pub fn compute_heuristic_conjugated_core_mask(mol: &Molecule) -> Vec<bool> {
    let n = mol.atoms.len();
    if n == 0 {
        return Vec::new();
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for bi in 0..mol.bonds.len() {
        let a = mol.bonds.atom_a[bi].0 as usize;
        let c = mol.bonds.atom_b[bi].0 as usize;
        if a < n && c < n && a != c {
            adj[a].push(c);
            adj[c].push(a);
        }
    }

    let mut is_core = vec![false; n];
    for i in 0..n {
        let elem = mol.atoms.elements[i].0;
        // Explicit heteroatoms common in OPV conjugated backbones (N, O, S, F, Cl, Br)
        // or unsaturated sp2-like carbons (degree <= 3 heavy-atom neighbors).
        if matches!(elem, 7 | 8 | 16 | 9 | 17 | 35) {
            is_core[i] = true;
            continue;
        }
        if elem != 6 {
            continue;
        }
        let h_neighbors = adj[i]
            .iter()
            .filter(|&&nb| mol.atoms.elements[nb].0 == 1)
            .count();
        let heavy_neighbors = adj[i].len().saturating_sub(h_neighbors);
        // Aliphatic -CH2- / -CH3 carbons have >= 2 hydrogens and <= 2 heavy neighbors
        if h_neighbors <= 1 && heavy_neighbors >= 2 {
            is_core[i] = true;
        }
    }

    // Mark atoms participating in 5/6-membered rings as core via bounded DFS.
    let mut ring_hit = vec![false; n];
    for start in 0..n {
        if mol.atoms.elements[start].0 == 1 || adj[start].len() < 2 {
            continue;
        }
        let mut stack: Vec<(usize, usize, usize)> = Vec::new();
        for &nb in &adj[start] {
            if mol.atoms.elements[nb].0 != 1 {
                stack.push((nb, start, 1));
            }
        }
        let mut steps = 0usize;
        while let Some((cur, prev, depth)) = stack.pop() {
            steps += 1;
            if steps > 128 || depth > 6 {
                continue;
            }
            for &nxt in &adj[cur] {
                if nxt == prev || mol.atoms.elements[nxt].0 == 1 {
                    continue;
                }
                if nxt == start && depth >= 4 {
                    ring_hit[start] = true;
                    ring_hit[cur] = true;
                    break;
                }
                if depth < 6 {
                    stack.push((nxt, cur, depth + 1));
                }
            }
            if ring_hit[start] {
                break;
            }
        }
    }

    for i in 0..n {
        if ring_hit[i] {
            is_core[i] = true;
        }
    }
    is_core
}


/// Build per-atom `molnova_render::fast_path::feature_bits` mask from a `Molecule`
/// and its heuristic conjugated-core classification (ready for `F6`–`F9` GPU shading).
pub fn build_feature_bitmask(mol: &Molecule, core_mask: &[bool]) -> Vec<u32> {
    use molnova_render::fast_path::feature_bits;
    let n = mol.atoms.len();
    let mut out = vec![0u32; n];
    for (i, slot) in out.iter_mut().enumerate().take(n) {
        let mut bits = 0u32;
        if core_mask.get(i).copied().unwrap_or(false) {
            bits |= feature_bits::CONJUGATED_CORE;
        } else {
            bits |= feature_bits::SIDECHAIN_OR_SOLVENT;
        }
        // Lightweight residue-name hints for Donor/Acceptor before full OSC morphology runs.
        if let Some(&res_idx) = mol.atoms.residue_indices.get(i)
            && res_idx >= 0
            && let Some(res_name) = mol.residues.get(res_idx).map(|r| r.res_name.as_str())
        {
            let upper = res_name.to_ascii_uppercase();
            if upper.starts_with("DON") || upper == "DO" || upper.contains("PM6") || upper.contains("D18") {
                bits |= feature_bits::DONOR;
            } else if upper.starts_with("ACC") || upper == "AC" || upper.contains("Y6") || upper.contains("ITIC") {
                bits |= feature_bits::ACCEPTOR;
            }
        }
        *slot = bits;
    }
    out
}


/// Maximum number of motion trail samples retained by Molecule Rider Cam.
pub const RIDER_TRAIL_LEN: usize = 30;

/// Live microenvironment telemetry card displayed near the bottom-right HUD on crosshair hit.
#[derive(Debug, Clone)]
pub struct MicroEnvCard {
    pub atom_id: u32,
    pub residue_name: String,
    pub role_label: &'static str,
    pub tilt_deg: Option<f32>,
    pub orientation_label: &'static str,
    pub planarity_rms: Option<f32>,
    pub nearest_dimer_dist: Option<f32>,
    pub nearest_dimer_slip: Option<f32>,
    pub speed_ang_per_frame: Option<f32>,
}

/// Molecule Rider Cam lock-on state with PBC-unwrapped tracking and 30-frame ghost trail.
#[derive(Debug, Clone, Default)]
pub struct RiderState {
    pub target_atom: Option<u32>,
    pub last_wrapped_centroid: Option<[f32; 3]>,
    pub unwrapped_centroid: [f32; 3],
    pub trail: std::collections::VecDeque<[f32; 3]>,
}

impl RiderState {
    pub fn toggle_lock(&mut self, atom_opt: Option<u32>, wrapped_centroid: Option<[f32; 3]>) -> bool {
        if self.target_atom.is_some() {
            self.target_atom = None;
            self.last_wrapped_centroid = None;
            self.trail.clear();
            false
        } else if let (Some(atom), Some(c)) = (atom_opt, wrapped_centroid) {
            self.target_atom = Some(atom);
            self.last_wrapped_centroid = Some(c);
            self.unwrapped_centroid = c;
            self.trail.clear();
            self.trail.push_back(c);
            true
        } else {
            false
        }
    }

    /// Update rider centroid using `min_image_delta` so crossing a PBC boundary never teleports camera.
    /// Returns the displacement delta `[dx, dy, dz]` to add to the camera.
    pub fn update(&mut self, wrapped_centroid: [f32; 3], cell: Option<&UnitCell>) -> [f32; 3] {
        let Some(_) = self.target_atom else {
            return [0.0, 0.0, 0.0];
        };
        let Some(prev) = self.last_wrapped_centroid else {
            self.last_wrapped_centroid = Some(wrapped_centroid);
            self.unwrapped_centroid = wrapped_centroid;
            self.trail.push_back(wrapped_centroid);
            return [0.0, 0.0, 0.0];
        };
        let delta = molnova_render::fast_path::min_image_delta(prev, wrapped_centroid, cell);
        self.last_wrapped_centroid = Some(wrapped_centroid);
        self.unwrapped_centroid[0] += delta[0];
        self.unwrapped_centroid[1] += delta[1];
        self.unwrapped_centroid[2] += delta[2];

        // Skip trail jump if raw jump exceeds half the shortest box dimension.
        let half_box = cell.and_then(|c| {
            let m = c.a.min(c.b).min(c.c);
            if m.is_finite() && m > 0.1 { Some((m * 0.5) as f32) } else { None }
        });
        let raw_dist = ((wrapped_centroid[0] - prev[0]).powi(2)
            + (wrapped_centroid[1] - prev[1]).powi(2)
            + (wrapped_centroid[2] - prev[2]).powi(2))
        .sqrt();
        if half_box.is_some_and(|hb| raw_dist > hb) {
            self.trail.clear();
        }
        if self.trail.len() >= RIDER_TRAIL_LEN {
            self.trail.pop_front();
        }
        self.trail.push_back(wrapped_centroid);
        delta
    }
}

/// Build GPU per-atom feature bitmask from real `OscLabels` / `PiStackingReport` when available,
/// otherwise fall back cleanly to the lightweight heuristic conjugated-core tagger.
/// Returns `(masks, used_real_osc_mask)`.
pub fn build_osc_or_heuristic_feature_bitmask(
    mol: &Molecule,
    core_mask: &[bool],
    osc_labels: Option<&molnova_science::osc::OscLabels>,
    pi_report: Option<&molnova_science::osc::PiStackingReport>,
) -> (Vec<u32>, bool) {
    use molnova_render::fast_path::feature_bits;
    use molnova_science::osc::OscComponentType;

    let Some(labels) = osc_labels else {
        return (build_feature_bitmask(mol, core_mask), false);
    };

    let n = mol.atoms.len();
    let mut out = vec![0u32; n];
    for (i, slot) in out.iter_mut().enumerate().take(n) {
        let mut bits = 0u32;
        if core_mask.get(i).copied().unwrap_or(false) {
            bits |= feature_bits::CONJUGATED_CORE;
        }
        match labels.atom_labels.get(i).copied().unwrap_or(OscComponentType::Unknown) {
            OscComponentType::Donor => bits |= feature_bits::DONOR,
            OscComponentType::Acceptor => bits |= feature_bits::ACCEPTOR,
            OscComponentType::Solvent => bits |= feature_bits::SIDECHAIN_OR_SOLVENT,
            OscComponentType::Unknown => {
                if !core_mask.get(i).copied().unwrap_or(false) {
                    bits |= feature_bits::SIDECHAIN_OR_SOLVENT;
                }
            }
        }
        *slot = bits;
    }

    // Mark Donor/Acceptor conjugated-core atoms within 5.0 Å of an opposite-role core atom
    // as `INTERFACE_DIMER` so `[F9]` visibly highlights real D-A interface dimer regions.
    let has_dimer_signal = pi_report.is_some_and(|p| !p.stacking_pairs.is_empty());
    let donor_cores: Vec<usize> = (0..n)
        .filter(|&i| (out[i] & feature_bits::DONOR) != 0 && (out[i] & feature_bits::CONJUGATED_CORE) != 0)
        .collect();
    let acceptor_cores: Vec<usize> = (0..n)
        .filter(|&i| (out[i] & feature_bits::ACCEPTOR) != 0 && (out[i] & feature_bits::CONJUGATED_CORE) != 0)
        .collect();
    if has_dimer_signal || (!donor_cores.is_empty() && !acceptor_cores.is_empty()) {
        let cutoff2 = 5.0f64 * 5.0f64;
        for &di in &donor_cores {
            let pd = [
                mol.atoms.positions[di * 3],
                mol.atoms.positions[di * 3 + 1],
                mol.atoms.positions[di * 3 + 2],
            ];
            for &ai in &acceptor_cores {
                let pa = [
                    mol.atoms.positions[ai * 3],
                    mol.atoms.positions[ai * 3 + 1],
                    mol.atoms.positions[ai * 3 + 2],
                ];
                let d2 = (pd[0] - pa[0]).powi(2) + (pd[1] - pa[1]).powi(2) + (pd[2] - pa[2]).powi(2);
                if d2 <= cutoff2 {
                    out[di] |= feature_bits::INTERFACE_DIMER;
                    out[ai] |= feature_bits::INTERFACE_DIMER;
                }
            }
        }
    }

    (out, true)
}

/// Compute a live microenvironment card for a ray-picked atom.
pub fn compute_micro_env_card(
    mol: &Molecule,
    atom_id: u32,
    osc_labels: Option<&molnova_science::osc::OscLabels>,
    pi_report: Option<&molnova_science::osc::PiStackingReport>,
    prev_positions: Option<&[[f32; 3]]>,
    cell: Option<&UnitCell>,
) -> MicroEnvCard {
    use molnova_science::osc::OscComponentType;

    let idx = atom_id as usize;
    let residue_name = mol
        .atoms
        .residue_indices
        .get(idx)
        .copied()
        .filter(|&r| r >= 0)
        .and_then(|r| mol.residues.get(r))
        .map(|r| r.res_name.clone())
        .unwrap_or_else(|| "UNK".to_string());

    let role_label = if let Some(labels) = osc_labels {
        match labels.atom_labels.get(idx).copied().unwrap_or(OscComponentType::Unknown) {
            OscComponentType::Donor => "Donor (OSC)",
            OscComponentType::Acceptor => "Acceptor (OSC)",
            OscComponentType::Solvent => "Solvent / Add.",
            OscComponentType::Unknown => "Unclassified",
        }
    } else {
        let upper = residue_name.to_ascii_uppercase();
        if upper.starts_with("DON") || upper == "DO" || upper.contains("PM6") || upper.contains("D18") {
            "Donor (Heuristic)"
        } else if upper.starts_with("ACC") || upper == "AC" || upper.contains("Y6") || upper.contains("ITIC") {
            "Acceptor (Heuristic)"
        } else {
            "Molecule (Heuristic)"
        }
    };

    let (tilt_deg, orientation_label, nearest_dimer_dist, nearest_dimer_slip) =
        if let Some(pi) = pi_report {
            if let Some(best) = pi
                .stacking_pairs
                .iter()
                .min_by(|a, b| a.face_distance.total_cmp(&b.face_distance))
            {
                let tilt = best.angle_degrees as f32;
                let orient = if tilt < 30.0 {
                    "Face-on"
                } else if tilt > 60.0 {
                    "Edge-on"
                } else {
                    "Tilted"
                };
                (
                    Some(tilt),
                    orient,
                    Some(best.face_distance as f32),
                    Some(best.lateral_offset as f32),
                )
            } else {
                (None, "—", None, None)
            }
        } else {
            (None, "—", None, None)
        };

    let speed_ang_per_frame = if let Some(prev) = prev_positions
        && idx < prev.len()
        && idx * 3 + 2 < mol.atoms.positions.len()
    {
        let cur = [
            mol.atoms.positions[idx * 3] as f32,
            mol.atoms.positions[idx * 3 + 1] as f32,
            mol.atoms.positions[idx * 3 + 2] as f32,
        ];
        let d = molnova_render::fast_path::min_image_delta(prev[idx], cur, cell);
        Some((d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt())
    } else {
        None
    };

    MicroEnvCard {
        atom_id,
        residue_name,
        role_label,
        tilt_deg,
        orientation_label,
        planarity_rms: None,
        nearest_dimer_dist,
        nearest_dimer_slip,
        speed_ang_per_frame,
    }
}

/// Draw Explorer Mode HUD overlays: center crosshair, bottom-right microenvironment card,
/// top-right 3D Box Mini-Map, and projected 30-frame Molecule Rider trail.
/// Build initial `BondInstance` list and `(atom_a, atom_b, shift_a, shift_b)` pairs
/// for `DynamicFrameUploadMap` so bonds move smoothly with atoms during trajectory
/// playback, IMD streaming, and Toy Sandbox stepping (with PBC stretch guarding).
pub type FastPathBondData = (
    Vec<molnova_render::bonds::BondInstance>,
    Vec<(u32, u32, [i8; 3], [i8; 3])>,
);

pub fn build_fast_path_bonds(
    mol: &Molecule,
    bond_radius: f32,
) -> FastPathBondData {
    let m = mol.bonds.len();
    let n = mol.atoms.len();
    let mut instances = Vec::with_capacity(m);
    let mut pairs = Vec::with_capacity(m);
    for idx in 0..m {
        let a = mol.bonds.atom_a[idx].0 as usize;
        let b = mol.bonds.atom_b[idx].0 as usize;
        if a >= n || b >= n {
            continue;
        }
        let p0 = [
            mol.atoms.positions[a * 3] as f32,
            mol.atoms.positions[a * 3 + 1] as f32,
            mol.atoms.positions[a * 3 + 2] as f32,
        ];
        let p1 = [
            mol.atoms.positions[b * 3] as f32,
            mol.atoms.positions[b * 3 + 1] as f32,
            mol.atoms.positions[b * 3 + 2] as f32,
        ];
        let c0 = molnova_render::gpu_types::GpuAtom::element_color(mol.atoms.elements[a].0);
        let c1 = molnova_render::gpu_types::GpuAtom::element_color(mol.atoms.elements[b].0);
        instances.push(molnova_render::bonds::BondInstance {
            p0,
            radius: bond_radius,
            p1,
            flags: 0,
            color0: [c0[0], c0[1], c0[2], 1.0],
            color1: [c1[0], c1[1], c1[2], 1.0],
        });
        pairs.push((a as u32, b as u32, [0, 0, 0], [0, 0, 0]));
    }
    (instances, pairs)
}

pub fn draw_explorer_hud(
    ctx: &egui::Context,
    camera: &Camera,
    cell: Option<&UnitCell>,
    explorer: &mut ExplorerState,
) {
    if !explorer.enabled {
        return;
    }
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("explorer_hud_layer"),
    ));

    // 1. Subtle center crosshair
    let c = screen.center();
    let ch_col = egui::Color32::from_rgba_unmultiplied(226, 232, 240, 175);
    let r = 6.0f32;
    let gap = 2.5f32;
    painter.line_segment([egui::pos2(c.x - r, c.y), egui::pos2(c.x - gap, c.y)], egui::Stroke::new(1.2, ch_col));
    painter.line_segment([egui::pos2(c.x + gap, c.y), egui::pos2(c.x + r, c.y)], egui::Stroke::new(1.2, ch_col));
    painter.line_segment([egui::pos2(c.x, c.y - r), egui::pos2(c.x, c.y - gap)], egui::Stroke::new(1.2, ch_col));
    painter.line_segment([egui::pos2(c.x, c.y + gap), egui::pos2(c.x, c.y + r)], egui::Stroke::new(1.2, ch_col));

    // 2. Top-right 3D Box Mini-Map (orthographic projection of 12 cell edges + camera + view cone)
    if let Some(uc) = cell
        && let Some(mat) = unit_cell_matrix(uc)
    {
        let map_size = 112.0f32;
        let map_rect = egui::Rect::from_min_size(
            egui::pos2(screen.right() - map_size - 14.0, screen.top() + 44.0),
            egui::vec2(map_size, map_size),
        );
        painter.rect_filled(
            map_rect,
            6.0,
            egui::Color32::from_rgba_unmultiplied(15, 23, 42, 185),
        );
        painter.rect_stroke(
            map_rect,
            6.0,
            egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(100, 116, 139, 140)),
            egui::StrokeKind::Inside,
        );

        let ca = mat.column(0);
        let cb = mat.column(1);
        let cc = mat.column(2);
        let a = [ca[0], ca[1], ca[2]];
        let b = [cb[0], cb[1], cb[2]];
        let cv = [cc[0], cc[1], cc[2]];
        let corners = [
            [0.0, 0.0, 0.0],
            a,
            b,
            [a[0] + b[0], a[1] + b[1], a[2] + b[2]],
            cv,
            [a[0] + cv[0], a[1] + cv[1], a[2] + cv[2]],
            [b[0] + cv[0], b[1] + cv[1], b[2] + cv[2]],
            [a[0] + b[0] + cv[0], a[1] + b[1] + cv[1], a[2] + b[2] + cv[2]],
        ];
        let mut mn = [f64::INFINITY; 3];
        let mut mx = [f64::NEG_INFINITY; 3];
        for p in &corners {
            for k in 0..3 {
                mn[k] = mn[k].min(p[k]);
                mx[k] = mx[k].max(p[k]);
            }
        }
        let span = ((mx[0] - mn[0]).max(mx[1] - mn[1]).max(mx[2] - mn[2])).max(1.0) as f32;
        let center_w = [
            ((mn[0] + mx[0]) * 0.5) as f32,
            ((mn[1] + mx[1]) * 0.5) as f32,
            ((mn[2] + mx[2]) * 0.5) as f32,
        ];
        let scale = (map_size - 24.0) / span;
        let proj = |p: [f32; 3]| -> egui::Pos2 {
            let x = (p[0] - center_w[0]) * scale;
            let y = (p[1] - center_w[1]) * scale;
            let z = (p[2] - center_w[2]) * scale;
            // Mild isometric tilt so all 12 box edges remain visible
            let sx = map_rect.center().x + x * 0.85 + z * 0.35;
            let sy = map_rect.center().y - y * 0.85 + z * 0.25;
            egui::pos2(sx, sy)
        };
        let edges = [
            (0, 1), (0, 2), (1, 3), (2, 3),
            (4, 5), (4, 6), (5, 7), (6, 7),
            (0, 4), (1, 5), (2, 6), (3, 7),
        ];
        let edge_col = egui::Color32::from_rgba_unmultiplied(148, 163, 184, 155);
        for (i, j) in edges {
            let p0 = [corners[i][0] as f32, corners[i][1] as f32, corners[i][2] as f32];
            let p1 = [corners[j][0] as f32, corners[j][1] as f32, corners[j][2] as f32];
            painter.line_segment([proj(p0), proj(p1)], egui::Stroke::new(1.0, edge_col));
        }

        // Camera position + view cone
        let eye = [camera.eye.x, camera.eye.y, camera.eye.z];
        let fwd = (camera.target - camera.eye).normalize();
        let p_eye = proj(eye);
        let tip = [eye[0] + fwd.x * span * 0.22, eye[1] + fwd.y * span * 0.22, eye[2] + fwd.z * span * 0.22];
        let p_tip = proj(tip);
        painter.line_segment(
            [p_eye, p_tip],
            egui::Stroke::new(1.6, egui::Color32::from_rgb(56, 189, 248)),
        );
        painter.circle_filled(p_eye, 3.0, egui::Color32::from_rgb(56, 189, 248));

        // Locked Rider target centroid
        if explorer.rider.target_atom.is_some()
            && let Some(rc) = explorer.rider.last_wrapped_centroid
        {
            painter.circle_filled(proj(rc), 3.2, egui::Color32::from_rgb(250, 204, 21));
        }
    }

    // 3. Molecule Rider Cam 30-frame motion trail (screen projection, skipping half-box jumps)
    if explorer.rider.trail.len() >= 2 {
        let vp = camera.view_proj_matrix();
        let half_box = cell.map(|uc| (uc.a.min(uc.b).min(uc.c) * 0.5) as f32);
        let to_screen = |p: [f32; 3]| -> Option<egui::Pos2> {
            let clip = vp * nalgebra::Vector4::new(p[0], p[1], p[2], 1.0);
            if clip.w <= 1e-4 {
                return None;
            }
            let nx = clip.x / clip.w;
            let ny = clip.y / clip.w;
            Some(egui::pos2(
                screen.left() + (nx * 0.5 + 0.5) * screen.width(),
                screen.top() + (0.5 - ny * 0.5) * screen.height(),
            ))
        };
        let len = explorer.rider.trail.len();
        for i in 1..len {
            let a = explorer.rider.trail[i - 1];
            let b = explorer.rider.trail[i];
            let dist = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt();
            if half_box.is_some_and(|hb| dist > hb) {
                continue;
            }
            if let (Some(sa), Some(sb)) = (to_screen(a), to_screen(b)) {
                let alpha = ((i as f32 / len as f32) * 200.0) as u8;
                painter.line_segment(
                    [sa, sb],
                    egui::Stroke::new(1.8, egui::Color32::from_rgba_unmultiplied(250, 204, 21, alpha)),
                );
            }
        }
    }

    // 4. Bottom-right live microenvironment card
    if let Some(card) = &explorer.micro_env {
        egui::Area::new(egui::Id::unique("explorer_micro_env_card"))
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-14.0, -34.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(15, 23, 42, 205))
                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(100, 116, 139, 140)))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(format!("{} · #{} ({})", card.role_label, card.atom_id, card.residue_name))
                                .color(egui::Color32::from_rgb(56, 189, 248))
                                .strong()
                                .size(11.5),
                        );
                        if let Some(tilt) = card.tilt_deg {
                            ui.label(
                                egui::RichText::new(format!("Tilt: {tilt:.1}° ({})", card.orientation_label))
                                    .color(egui::Color32::LIGHT_GRAY)
                                    .size(11.0),
                            );
                        }
                        if let (Some(d), Some(s)) = (card.nearest_dimer_dist, card.nearest_dimer_slip) {
                            ui.label(
                                egui::RichText::new(format!("Dimer: d={d:.2} Å, slip={s:.2} Å"))
                                    .color(egui::Color32::LIGHT_GRAY)
                                    .size(11.0),
                            );
                        }
                        if let Some(spd) = card.speed_ang_per_frame {
                            ui.label(
                                egui::RichText::new(format!("Speed: {spd:.3} Å/frame"))
                                    .color(egui::Color32::LIGHT_GRAY)
                                    .size(11.0),
                            );
                        }
                        if explorer.rider.target_atom.is_some() {
                            ui.label(
                                egui::RichText::new("Rider Cam ON (G to unlock)")
                                    .color(egui::Color32::from_rgb(250, 204, 21))
                                    .size(10.5),
                            );
                        }
                    });
            });
    }

    // 5. Honest Toy Sandbox badge whenever active (off by default)
    if explorer.toy_sandbox_enabled {
        egui::Area::new(egui::Id::unique("explorer_toy_sandbox_badge"))
            .anchor(egui::Align2::LEFT_TOP, egui::vec2(14.0, 44.0))
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(120, 53, 15, 215))
                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(251, 191, 36)))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(8, 5))
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(molnova_science::imd::SANDBOX_MODE_BADGE)
                                .color(egui::Color32::from_rgb(253, 224, 71))
                                .strong()
                                .size(11.0),
                        );
                        ui.label(
                            egui::RichText::new(molnova_science::imd::TOY_PHYSICS_BADGE)
                                .color(egui::Color32::WHITE)
                                .size(10.0),
                        );
                    });
            });
    }

    // 6. Interactive Live IMD, Toy Sandbox & Explorer controls (left-bottom)
    if explorer.imd_connected || explorer.show_imd_panel || explorer.toy_sandbox_enabled {
        egui::Area::new(egui::Id::unique("explorer_imd_status_card"))
            .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(14.0, -34.0))
            .interactable(true)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(egui::Color32::from_rgba_unmultiplied(15, 23, 42, 222))
                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(100, 116, 139, 160)))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        let status_col = if explorer.imd_connected {
                            egui::Color32::from_rgb(52, 211, 153)
                        } else {
                            egui::Color32::LIGHT_GRAY
                        };
                        ui.label(
                            egui::RichText::new(format!(
                                "IMD {}:{} · {}",
                                explorer.imd_host, explorer.imd_port, explorer.imd_status_label
                            ))
                            .color(status_col)
                            .strong()
                            .size(11.0),
                        );
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut explorer.imd_host)
                                    .desired_width(92.0)
                                    .hint_text("127.0.0.1"),
                            );
                            ui.add(
                                egui::DragValue::new(&mut explorer.imd_port)
                                    .range(1..=65535)
                                    .prefix(":"),
                            );
                            if explorer.imd_connected {
                                if ui.small_button("Disconnect").clicked() {
                                    explorer.imd_disconnect_requested = true;
                                }
                            } else if ui.small_button("Connect").clicked() {
                                explorer.imd_connect_requested = true;
                            }
                        });
                        if explorer.imd_connected {
                            ui.horizontal(|ui| {
                                if ui.small_button("Go").clicked() {
                                    explorer.imd_go_requested = true;
                                }
                                if ui.small_button("Pause").clicked() {
                                    explorer.imd_pause_requested = true;
                                }
                                if ui.small_button("Pull +X").clicked() {
                                    explorer.imd_pull_requested = true;
                                }
                            });
                        }
                        if let Some(temp) = explorer.imd_last_temp {
                            let etot = explorer.imd_last_etot.unwrap_or(0.0);
                            ui.label(
                                egui::RichText::new(format!(
                                    "T={temp:.1} K  E_tot={etot:.1}  F_pull={:.2}",
                                    explorer.imd_last_force_mag
                                ))
                                .color(egui::Color32::LIGHT_GRAY)
                                .size(10.5),
                            );
                        }
                        if explorer.imd_energy_sparkline.len() >= 2 {
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(176.0, 26.0),
                                egui::Sense::hover(),
                            );
                            let vals = &explorer.imd_energy_sparkline;
                            let mn = vals.iter().copied().fold(f32::INFINITY, f32::min);
                            let mx = vals.iter().copied().fold(f32::NEG_INFINITY, f32::max);
                            let span = (mx - mn).max(1e-3);
                            let pts: Vec<egui::Pos2> = vals
                                .iter()
                                .enumerate()
                                .map(|(i, v)| {
                                    let x = rect.left()
                                        + (i as f32 / (vals.len() - 1) as f32) * rect.width();
                                    let y = rect.bottom() - ((v - mn) / span) * rect.height();
                                    egui::pos2(x, y)
                                })
                                .collect();
                            ui.painter().add(egui::Shape::line(
                                pts,
                                egui::Stroke::new(1.4, egui::Color32::from_rgb(56, 189, 248)),
                            ));
                        }
                        ui.separator();
                        ui.horizontal(|ui| {
                            let coll_lbl = match explorer.collision_mode {
                                CollisionMode::Ghost => "Collision: Ghost (C)",
                                CollisionMode::PoreCollider => "Collision: Pore (C)",
                            };
                            if ui.small_button(coll_lbl).clicked() {
                                explorer.collision_mode = match explorer.collision_mode {
                                    CollisionMode::Ghost => CollisionMode::PoreCollider,
                                    CollisionMode::PoreCollider => CollisionMode::Ghost,
                                };
                            }
                            if ui.small_button("Sonar (Tab)").clicked() {
                                let eye = [camera.eye.x, camera.eye.y, camera.eye.z];
                                explorer.trigger_sonar(eye);
                            }
                        });
                        ui.add(
                            egui::Slider::new(&mut explorer.bubble_radius_ang, 1.5..=20.0)
                                .text("Bubble Å ([/])"),
                        );
                        ui.horizontal(|ui| {
                            if ui.small_button("Reset Sandbox").clicked() {
                                explorer.toy_reset_requested = true;
                            }
                            if explorer.pbc_ghost_count > 0 {
                                ui.label(
                                    egui::RichText::new(format!("PBC Ghosts: {}", explorer.pbc_ghost_count))
                                        .color(egui::Color32::from_rgb(148, 163, 184))
                                        .size(10.0),
                                );
                            }
                        });
                        ui.label(
                            egui::RichText::new(molnova_science::imd::gromacs_imd_command(
                                explorer.imd_port,
                            ))
                            .color(egui::Color32::from_rgb(148, 163, 184))
                            .size(9.5),
                        );
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use molnova_core::atom::{AtomId, ElementIndex, PositionAngstrom};
    use molnova_core::bond::{BondOrder, BondOrigin};

    fn push_atom(mol: &mut Molecule, element: u8, pos: [f64; 3]) -> AtomId {
        mol.atoms
            .push(PositionAngstrom(pos), ElementIndex(element), 0, 0, 0)
            .expect("push atom")
    }

    #[test]
    fn hotkey_mapping_uses_f6_f9_and_never_f1() {
        assert_eq!(OpvVisualPreset::from_key(&Key::Named(NamedKey::F1)), None);
        assert_eq!(OpvVisualPreset::from_key(&Key::Named(NamedKey::F11)), None);
        assert_eq!(
            OpvVisualPreset::from_key(&Key::Named(NamedKey::F6)),
            Some(OpvVisualPreset::AlkylGhost)
        );
        assert_eq!(
            OpvVisualPreset::from_key(&Key::Named(NamedKey::F7)),
            Some(OpvVisualPreset::PhaseView)
        );
        assert_eq!(
            OpvVisualPreset::from_key(&Key::Named(NamedKey::F8)),
            Some(OpvVisualPreset::Orientation)
        );
        assert_eq!(
            OpvVisualPreset::from_key(&Key::Named(NamedKey::F9)),
            Some(OpvVisualPreset::InterfaceDimers)
        );
    }

    #[test]
    fn safety_gates_unlock_and_clear_velocity() {
        let mut st = ExplorerState::default();
        let mut cam = Camera::new();
        st.toggle_in_place(&mut cam);
        assert!(st.enabled);
        assert!(st.mouse_locked);

        // Esc unlocks
        st.velocity = [3.0, 2.0, -1.0];
        st.sprint = true;
        st.apply_safety_gates(true, false, true, false);
        assert!(!st.mouse_locked);
        assert_eq!(st.velocity, [0.0, 0.0, 0.0]);
        assert!(!st.sprint);

        // Alt unlocks
        st.mouse_locked = true;
        st.velocity = [1.0, 1.0, 1.0];
        st.apply_safety_gates(false, true, true, false);
        assert!(!st.mouse_locked);
        assert_eq!(st.velocity, [0.0, 0.0, 0.0]);

        // Unfocused unlocks
        st.mouse_locked = true;
        st.velocity = [1.0, 0.0, 0.0];
        st.apply_safety_gates(false, false, false, false);
        assert!(!st.mouse_locked);
        assert_eq!(st.velocity, [0.0, 0.0, 0.0]);

        // egui text focus unlocks
        st.mouse_locked = true;
        st.velocity = [0.0, 2.0, 0.0];
        st.apply_safety_gates(false, false, true, true);
        assert!(!st.mouse_locked);
        assert_eq!(st.velocity, [0.0, 0.0, 0.0]);
    }

    #[test]
    fn nan_inf_delta_and_degenerate_cell_are_safe() {
        let mut st = ExplorerState::default();
        let mut cam = Camera::new();
        st.toggle_in_place(&mut cam);
        let eye_before = cam.eye;
        let degenerate = UnitCell::default();
        let empty = Molecule::new();

        st.step_movement(
            f32::NAN,
            (f32::INFINITY, f32::NEG_INFINITY, f32::NAN),
            (f32::NAN, f32::INFINITY),
            &mut cam,
            Some(&degenerate),
            None,
        );
        assert_eq!(cam.eye, eye_before);
        assert!(collect_pbc_ghost_band(&empty, &degenerate, 18.0).is_empty());
        assert!(!pbc_wrap_camera(&mut cam, &degenerate));
    }

    #[test]
    fn pbc_wrap_walk_and_triclinic_roundtrip_accuracy() {
        let uc = UnitCell::from_pdb_cryst1(100.0, 90.0, 80.0, 85.0, 92.0, 110.0)
            .expect("valid triclinic cell");
        let mat = unit_cell_matrix(&uc).expect("invertible");
        let inv = mat.try_inverse().expect("inverse");
        let pt = Vector3::new(37.25, 41.5, 29.75);
        let rt = mat * (inv * pt);
        assert!((rt - pt).norm() < 1e-5);

        let mut cam = Camera::new();
        cam.eye = Point3::new(101.5, 20.0, 15.0);
        cam.target = Point3::new(105.5, 20.0, 15.0);
        let orig_offset = cam.target - cam.eye;
        assert!(pbc_wrap_camera(&mut cam, &uc));
        let new_offset = cam.target - cam.eye;
        assert!((new_offset - orig_offset).norm() < 1e-4);
        assert!(cam.eye.x < 10.0);
    }

    #[test]
    fn ghost_band_only_duplicates_near_boundary_atoms() {
        let uc = UnitCell::from_pdb_cryst1(100.0, 100.0, 100.0, 90.0, 90.0, 90.0).unwrap();
        let mut mol = Molecule::new();
        // Interior atom: far from all 6 faces
        push_atom(&mut mol, 6, [50.0, 50.0, 50.0]);
        // Near-boundary atom: close to x = 0 face
        push_atom(&mut mol, 6, [2.0, 50.0, 50.0]);
        let ghosts = collect_pbc_ghost_band(&mol, &uc, 18.0);
        assert!(!ghosts.is_empty());
        assert!(ghosts.len() < 26); // Far below 27x
        assert!(ghosts.iter().all(|(idx, _, _)| *idx == 1));
    }

    #[test]
    fn pore_collider_pushes_out_and_slides_tangentially() {
        let mut mol = Molecule::new();
        push_atom(&mut mol, 6, [0.0, 0.0, 0.0]);
        let octree = Octree::build(&mol, 8, 4);
        let mut eye = [1.5, 0.0, 0.0];
        let mut vel = [-5.0, 4.0, 0.0];
        let hits = resolve_pore_collision(&mut eye, &mut vel, 1.6, &octree, &mol);
        assert_eq!(hits, 1);
        assert!(eye[0] >= 3.29); // r_C (1.7) + probe (1.6) = 3.3
        assert!(vel[0].abs() < 1e-4); // inward normal velocity cancelled
        assert!((vel[1] - 4.0).abs() < 1e-4); // tangent velocity preserved
    }

    #[test]
    fn heuristic_core_mask_distinguishes_ring_from_alkyl_chain() {
        let mut mol = Molecule::new();
        // 6-member carbon ring (0..6)
        for i in 0..6u32 {
            let angle = (i as f64) * std::f64::consts::TAU / 6.0;
            push_atom(&mut mol, 6, [angle.cos() * 1.4, angle.sin() * 1.4, 0.0]);
        }
        for i in 0..6u32 {
            mol.bonds
                .push(AtomId(i), AtomId((i + 1) % 6), BondOrder::Aromatic, BondOrigin::SourceUnambiguous)
                .unwrap();
        }
        // Aliphatic CH2 attached at atom 5 (atom 6) with 2 H (atoms 7, 8)
        push_atom(&mut mol, 6, [3.0, 0.0, 0.0]);
        push_atom(&mut mol, 1, [3.0, 1.0, 0.0]);
        push_atom(&mut mol, 1, [3.0, -1.0, 0.0]);
        mol.bonds
            .push(AtomId(5), AtomId(6), BondOrder::Single, BondOrigin::SourceUnambiguous)
            .unwrap();
        mol.bonds
            .push(AtomId(6), AtomId(7), BondOrder::Single, BondOrigin::SourceUnambiguous)
            .unwrap();
        mol.bonds
            .push(AtomId(6), AtomId(8), BondOrder::Single, BondOrigin::SourceUnambiguous)
            .unwrap();
        let mask = compute_heuristic_conjugated_core_mask(&mol);
        assert!(mask[0..6].iter().all(|&v| v));
        assert!(!mask[6]);
        assert!(!mask[7]);
        assert!(!mask[8]);
    }

    #[test]
    fn rider_state_unwraps_pbc_and_skips_half_box_trail_jump() {
        let cell = UnitCell::from_pdb_cryst1(20.0, 20.0, 20.0, 90.0, 90.0, 90.0).unwrap();
        let mut rider = RiderState::default();
        assert!(rider.toggle_lock(Some(0), Some([19.5, 5.0, 5.0])));
        // Atom wraps across x=20 boundary to x=0.5 -> min-image delta should be +1.0, not -19.0
        let delta = rider.update([0.5, 5.0, 5.0], Some(&cell));
        assert!((delta[0] - 1.0).abs() < 1e-4);
        assert!((rider.unwrapped_centroid[0] - 20.5).abs() < 1e-4);
        // Raw jump (19.0 > half_box 10.0) resets trail rather than streaking across box
        assert_eq!(rider.trail.len(), 1);
    }

    #[test]
    fn osc_mask_overrides_heuristic_when_labels_present() {
        use molnova_render::fast_path::feature_bits;
        use molnova_science::osc::{OscComponentType, OscLabels};

        let mut mol = Molecule::new();
        push_atom(&mut mol, 6, [0.0, 0.0, 0.0]);
        let core_mask = vec![true];

        // Without OSC labels -> heuristic fallback
        let (h_masks, used_real_h) = build_osc_or_heuristic_feature_bitmask(&mol, &core_mask, None, None);
        assert!(!used_real_h);
        assert_ne!(h_masks[0] & feature_bits::CONJUGATED_CORE, 0);

        // With OSC labels -> real morphology mask
        let labels = OscLabels {
            donor: vec![0],
            acceptor: vec![],
            solvent: vec![],
            unknown: vec![],
            atom_labels: vec![OscComponentType::Donor],
            donor_vdw_volume_fraction: 1.0,
            acceptor_vdw_volume_fraction: 0.0,
            solvent_vdw_volume_fraction: 0.0,
            unknown_vdw_volume_fraction: 0.0,
            volume_fraction_definition: "test".to_string(),
        };
        let (r_masks, used_real_r) =
            build_osc_or_heuristic_feature_bitmask(&mol, &core_mask, Some(&labels), None);
        assert!(used_real_r);
        assert_ne!(r_masks[0] & feature_bits::DONOR, 0);
        assert_ne!(r_masks[0] & feature_bits::CONJUGATED_CORE, 0);
    }
}
