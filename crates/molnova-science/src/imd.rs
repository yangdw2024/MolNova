//! Pure-Rust VMD-IMD v2 TCP Client & Local Toy Relaxation Sandbox (Phase 3 / PR 4).
//!
//! - Standard VMD IMD v2 protocol (`IMDVERSION = 2`) with non-blocking background `std::thread`
//!   TCP worker and latest-frame overwrite slot so the GUI thread never blocks on network I/O.
//! - Outgoing `IMD_MDCOMM` force clamping (`max_force`) and whole-molecule force distribution
//!   to avoid tearing single bonds or triggering LINCS/BOMD blow-ups.
//! - Optional local toy relaxation sandbox (`10 Å` pocket damped Verlet, off by default) with
//!   explicit honest badges (`HEURISTIC_TOY_PHYSICS` / `SANDBOX_MODE`).

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

pub const IMD_DISCONNECT: i32 = 0;
pub const IMD_ENERGIES: i32 = 1;
pub const IMD_FCOORDS: i32 = 2;
pub const IMD_GO: i32 = 3;
pub const IMD_HANDSHAKE: i32 = 4;
pub const IMD_KILL: i32 = 5;
pub const IMD_MDCOMM: i32 = 6;
pub const IMD_PAUSE: i32 = 7;
pub const IMD_TRATE: i32 = 8;
pub const IMD_IOERROR: i32 = 9;

pub const IMD_VERSION: i32 = 2;
pub const IMD_ENERGY_HISTORY_CAP: usize = 64;

pub const TOY_PHYSICS_BADGE: &str = "HEURISTIC_TOY_PHYSICS (Non-Force-Field Local Relaxation)";
pub const SANDBOX_MODE_BADGE: &str = "SANDBOX_MODE";

/// Standard VMD-IMD energy payload (`40` bytes = 1 `i32` + 9 `f32`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ImdEnergies {
    pub tstep: i32,
    pub temp: f32,
    pub e_tot: f32,
    pub e_bond: f32,
    pub e_angle: f32,
    pub e_dihed: f32,
    pub e_impr: f32,
    pub e_vdw: f32,
    pub e_elec: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImdStatus {
    Disconnected,
    Connecting,
    Connected,
    Error(String),
}

impl ImdStatus {
    pub fn label(&self) -> String {
        match self {
            Self::Disconnected => "Disconnected".to_string(),
            Self::Connecting => "Connecting...".to_string(),
            Self::Connected => "Connected".to_string(),
            Self::Error(e) => format!("Error: {e}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ImdSnapshot {
    pub status: ImdStatus,
    pub latest_coords: Option<Vec<[f32; 3]>>,
    pub latest_energies: Option<ImdEnergies>,
    /// Bounded ring of `(e_tot, temp)` samples for HUD sparklines.
    pub energy_history: VecDeque<(f32, f32)>,
    pub frame_seq: u64,
    pub last_sent_force_mag: f32,
}

impl Default for ImdSnapshot {
    fn default() -> Self {
        Self {
            status: ImdStatus::Disconnected,
            latest_coords: None,
            latest_energies: None,
            energy_history: VecDeque::with_capacity(IMD_ENERGY_HISTORY_CAP),
            frame_seq: 0,
            last_sent_force_mag: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum ImdCommand {
    SendForces(Vec<(u32, [f32; 3])>),
    Go,
    Pause,
    Resume,
    SetTrate(i32),
    Disconnect,
}

/// Clamp a 3D force vector (`kcal/(mol·Å)`) to magnitude `<= max_force`.
/// Non-finite inputs return `[0.0, 0.0, 0.0]`.
pub fn clamp_force(f: [f32; 3], max_force: f32) -> [f32; 3] {
    if !f.iter().all(|v| v.is_finite()) || !max_force.is_finite() || max_force <= 0.0 {
        return [0.0, 0.0, 0.0];
    }
    let mag2 = f[0] * f[0] + f[1] * f[1] + f[2] * f[2];
    let max2 = max_force * max_force;
    if mag2 > max2 && mag2 > 0.0 {
        let s = max_force / mag2.sqrt();
        [f[0] * s, f[1] * s, f[2] * s]
    } else {
        f
    }
}

/// Distribute `total_force` evenly across all atom indices of a molecule,
/// clamping each atom's force to `max_force_per_atom` to avoid tearing single bonds.
pub fn distribute_whole_molecule_force(
    indices: &[u32],
    total_force: [f32; 3],
    max_force_per_atom: f32,
) -> Vec<(u32, [f32; 3])> {
    if indices.is_empty() {
        return Vec::new();
    }
    let inv = 1.0 / (indices.len() as f32);
    let per_atom = clamp_force(
        [total_force[0] * inv, total_force[1] * inv, total_force[2] * inv],
        max_force_per_atom,
    );
    indices.iter().map(|&idx| (idx, per_atom)).collect()
}

/// Generate a copyable GROMACS `.mdp` snippet for interactive MD.
pub fn gromacs_imd_mdp_snippet(port: u16) -> String {
    format!(
        "IMD-group                = System\n; Optional: start paused and connect MolNova\n; gmx mdrun -deffnm md -imdport {port} -imdwait"
    )
}

/// Generate a copyable `gmx mdrun` command for VMD-IMD attachment.
pub fn gromacs_imd_command(port: u16) -> String {
    format!("gmx mdrun -deffnm md -imdport {port} -imdwait")
}

#[inline]
fn write_header(stream: &mut TcpStream, msg_type: i32, length: i32) -> std::io::Result<()> {
    let mut buf = [0u8; 8];
    buf[0..4].copy_from_slice(&msg_type.to_be_bytes());
    buf[4..8].copy_from_slice(&length.to_be_bytes());
    stream.write_all(&buf)
}

#[inline]
fn read_i32_endian(bytes: &[u8], swap_endian: bool) -> i32 {
    let arr = [bytes[0], bytes[1], bytes[2], bytes[3]];
    if swap_endian {
        i32::from_le_bytes(arr)
    } else {
        i32::from_be_bytes(arr)
    }
}

#[inline]
fn read_f32_endian(bytes: &[u8], swap_endian: bool) -> f32 {
    let arr = [bytes[0], bytes[1], bytes[2], bytes[3]];
    if swap_endian {
        f32::from_le_bytes(arr)
    } else {
        f32::from_be_bytes(arr)
    }
}

fn parse_energies(buf: &[u8], swap_endian: bool) -> ImdEnergies {
    ImdEnergies {
        tstep: read_i32_endian(&buf[0..4], swap_endian),
        temp: read_f32_endian(&buf[4..8], swap_endian),
        e_tot: read_f32_endian(&buf[8..12], swap_endian),
        e_bond: read_f32_endian(&buf[12..16], swap_endian),
        e_angle: read_f32_endian(&buf[16..20], swap_endian),
        e_dihed: read_f32_endian(&buf[20..24], swap_endian),
        e_impr: read_f32_endian(&buf[24..28], swap_endian),
        e_vdw: read_f32_endian(&buf[28..32], swap_endian),
        e_elec: read_f32_endian(&buf[32..36], swap_endian),
    }
}

/// Non-blocking VMD-IMD TCP client backed by a dedicated background thread.
pub struct ImdClient {
    shared: Arc<Mutex<ImdSnapshot>>,
    tx: Option<Sender<ImdCommand>>,
    worker: Option<JoinHandle<()>>,
    pub max_force: f32,
}

impl Default for ImdClient {
    fn default() -> Self {
        Self::new(50.0)
    }
}

impl ImdClient {
    pub fn new(max_force: f32) -> Self {
        Self {
            shared: Arc::new(Mutex::new(ImdSnapshot::default())),
            tx: None,
            worker: None,
            max_force: max_force.max(0.1),
        }
    }

    pub fn is_active(&self) -> bool {
        self.tx.is_some()
    }

    pub fn connect(&mut self, addr: String, max_force: f32) {
        self.disconnect();
        self.max_force = max_force.max(0.1);
        let (tx, rx): (Sender<ImdCommand>, Receiver<ImdCommand>) = mpsc::channel();
        let shared = Arc::clone(&self.shared);
        let force_limit = self.max_force;

        if let Ok(mut guard) = shared.lock() {
            *guard = ImdSnapshot {
                status: ImdStatus::Connecting,
                ..ImdSnapshot::default()
            };
        }

        let handle = thread::Builder::new()
            .name("molnova-imd-worker".to_string())
            .spawn(move || run_imd_worker(addr, force_limit, rx, shared))
            .ok();

        if handle.is_some() {
            self.tx = Some(tx);
            self.worker = handle;
        } else if let Ok(mut guard) = self.shared.lock() {
            guard.status = ImdStatus::Error("Failed to spawn IMD worker thread".to_string());
        }
    }

    pub fn send_forces(&self, forces: Vec<(u32, [f32; 3])>) {
        if let Some(tx) = &self.tx {
            let clamped: Vec<(u32, [f32; 3])> = forces
                .into_iter()
                .map(|(idx, f)| (idx, clamp_force(f, self.max_force)))
                .collect();
            let max_mag = clamped
                .iter()
                .map(|(_, f)| (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt())
                .fold(0.0f32, f32::max);
            if let Ok(mut guard) = self.shared.lock() {
                guard.last_sent_force_mag = max_mag;
            }
            let _ = tx.send(ImdCommand::SendForces(clamped));
        }
    }

    pub fn send_go(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(ImdCommand::Go);
        }
    }

    pub fn send_pause(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(ImdCommand::Pause);
        }
    }

    pub fn send_resume(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(ImdCommand::Resume);
        }
    }

    pub fn send_trate(&self, rate: i32) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(ImdCommand::SetTrate(rate.max(1)));
        }
    }

    pub fn disconnect(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(ImdCommand::Disconnect);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
        if let Ok(mut guard) = self.shared.lock()
            && !matches!(guard.status, ImdStatus::Error(_))
        {
            guard.status = ImdStatus::Disconnected;
        }
    }

    pub fn poll_snapshot(&self) -> ImdSnapshot {
        self.shared
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

impl Drop for ImdClient {
    fn drop(&mut self) {
        self.disconnect();
    }
}

fn run_imd_worker(
    addr: String,
    max_force: f32,
    rx: Receiver<ImdCommand>,
    shared: Arc<Mutex<ImdSnapshot>>,
) {
    let sock_addr = match addr.to_socket_addrs().ok().and_then(|mut it| it.next()) {
        Some(sa) => sa,
        None => {
            if let Ok(mut g) = shared.lock() {
                g.status = ImdStatus::Error(format!("Invalid address: {addr}"));
            }
            return;
        }
    };

    let mut stream = match TcpStream::connect_timeout(&sock_addr, Duration::from_secs(3)) {
        Ok(s) => s,
        Err(e) => {
            if let Ok(mut g) = shared.lock() {
                g.status = ImdStatus::Error(e.to_string());
            }
            return;
        }
    };
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(25)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));

    // Perform IMD handshake: expect 8-byte header with msg_type == IMD_HANDSHAKE (4)
    let mut hs = [0u8; 8];
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    if let Err(e) = stream.read_exact(&mut hs) {
        if let Ok(mut g) = shared.lock() {
            g.status = ImdStatus::Error(format!("Handshake read failed: {e}"));
        }
        return;
    }
    // Per VMD-IMD / GROMACS protocol: header `type` is always big-endian (IMD_HANDSHAKE = 4),
    // while `length` (IMDVERSION = 2) is encoded in the server's native host endianness.
    // On little-endian x86_64 hosts (e.g., GROMACS 2026.3 on Windows), version=2 arrives as LE bytes.
    let be_type = i32::from_be_bytes([hs[0], hs[1], hs[2], hs[3]]);
    let le_type = i32::from_le_bytes([hs[0], hs[1], hs[2], hs[3]]);
    if be_type != IMD_HANDSHAKE && le_type != IMD_HANDSHAKE {
        if let Ok(mut g) = shared.lock() {
            g.status = ImdStatus::Error("Unexpected IMD handshake header".to_string());
        }
        return;
    }
    let be_ver = i32::from_be_bytes([hs[4], hs[5], hs[6], hs[7]]);
    let le_ver = i32::from_le_bytes([hs[4], hs[5], hs[6], hs[7]]);
    let (swap_endian, version) = if be_ver == IMD_VERSION || be_ver == 1 {
        (false, be_ver)
    } else if le_ver == IMD_VERSION || le_ver == 1 {
        (true, le_ver)
    } else {
        if let Ok(mut g) = shared.lock() {
            g.status = ImdStatus::Error(format!("Unsupported IMD version: {be_ver} (le={le_ver})"));
        }
        return;
    };
    let _ = version;

    // Respond with IMD_GO to acknowledge handshake
    let _ = write_header(&mut stream, IMD_GO, 0);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));

    if let Ok(mut g) = shared.lock() {
        g.status = ImdStatus::Connected;
    }

    let mut hdr = [0u8; 8];
    loop {
        // 1. Drain outgoing commands
        loop {
            match rx.try_recv() {
                Ok(ImdCommand::Disconnect) => {
                    let _ = write_header(&mut stream, IMD_DISCONNECT, 0);
                    if let Ok(mut g) = shared.lock() {
                        g.status = ImdStatus::Disconnected;
                    }
                    return;
                }
                Ok(ImdCommand::Go) => {
                    let _ = write_header(&mut stream, IMD_GO, 0);
                }
                Ok(ImdCommand::Pause) => {
                    let _ = write_header(&mut stream, IMD_PAUSE, 0);
                }
                Ok(ImdCommand::Resume) => {
                    // Per VMD-IMD v2 / GROMACS protocol, IMD_PAUSE toggles pause/resume.
                    let _ = write_header(&mut stream, IMD_PAUSE, 0);
                }
                Ok(ImdCommand::SetTrate(r)) => {
                    let _ = write_header(&mut stream, IMD_TRATE, r);
                }
                Ok(ImdCommand::SendForces(forces)) => {
                    if !forces.is_empty() {
                        let count = forces.len() as i32;
                        let _ = write_header(&mut stream, IMD_MDCOMM, count);
                        let mut payload = Vec::with_capacity(forces.len() * 16);
                        for (idx, _) in &forces {
                            payload.extend_from_slice(&idx.to_be_bytes());
                        }
                        for (idx, _) in &forces {
                            let _ = idx;
                        }
                        let write_u32 = |v: u32, buf: &mut Vec<u8>| {
                            if swap_endian {
                                buf.extend_from_slice(&v.to_le_bytes());
                            } else {
                                buf.extend_from_slice(&v.to_be_bytes());
                            }
                        };
                        let write_f32 = |v: f32, buf: &mut Vec<u8>| {
                            if swap_endian {
                                buf.extend_from_slice(&v.to_le_bytes());
                            } else {
                                buf.extend_from_slice(&v.to_be_bytes());
                            }
                        };
                        payload.clear();
                        for (idx, _) in &forces {
                            write_u32(*idx, &mut payload);
                        }
                        for (_, f) in &forces {
                            let cf = clamp_force(*f, max_force);
                            write_f32(cf[0], &mut payload);
                            write_f32(cf[1], &mut payload);
                            write_f32(cf[2], &mut payload);
                        }
                        if let Err(e) = stream.write_all(&payload) {
                            if let Ok(mut g) = shared.lock() {
                                g.status = ImdStatus::Error(e.to_string());
                            }
                            return;
                        }
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let _ = write_header(&mut stream, IMD_DISCONNECT, 0);
                    if let Ok(mut g) = shared.lock() {
                        g.status = ImdStatus::Disconnected;
                    }
                    return;
                }
            }
        }

        // 2. Poll incoming packets
        match stream.read_exact(&mut hdr) {
            Ok(()) => {
                let msg_type = read_i32_endian(&hdr[0..4], swap_endian);
                let length = read_i32_endian(&hdr[4..8], swap_endian);
                match msg_type {
                    IMD_DISCONNECT | IMD_KILL => {
                        if let Ok(mut g) = shared.lock() {
                            g.status = ImdStatus::Disconnected;
                        }
                        return;
                    }
                    IMD_IOERROR => {
                        if let Ok(mut g) = shared.lock() {
                            g.status = ImdStatus::Error("Server reported IMD_IOERROR".to_string());
                        }
                        return;
                    }
                    IMD_ENERGIES => {
                        let mut buf = [0u8; 40];
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        if stream.read_exact(&mut buf).is_ok() {
                            let e = parse_energies(&buf, swap_endian);
                            if let Ok(mut g) = shared.lock() {
                                g.latest_energies = Some(e);
                                if g.energy_history.len() >= IMD_ENERGY_HISTORY_CAP {
                                    g.energy_history.pop_front();
                                }
                                g.energy_history.push_back((e.e_tot, e.temp));
                            }
                        }
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));
                    }
                    IMD_FCOORDS if length > 0 && length < 2_000_000 => {
                        let n = length as usize;
                        let mut buf = vec![0u8; n * 12];
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        if stream.read_exact(&mut buf).is_ok() {
                            let mut coords = Vec::with_capacity(n);
                            for i in 0..n {
                                let b = i * 12;
                                coords.push([
                                    read_f32_endian(&buf[b..b + 4], swap_endian),
                                    read_f32_endian(&buf[b + 4..b + 8], swap_endian),
                                    read_f32_endian(&buf[b + 8..b + 12], swap_endian),
                                ]);
                            }
                            if let Ok(mut g) = shared.lock() {
                                g.latest_coords = Some(coords);
                                g.frame_seq = g.frame_seq.wrapping_add(1);
                            }
                        }
                        let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));
                    }
                    _ => {}
                }
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                thread::sleep(Duration::from_millis(4));
            }
            Err(e) => {
                if let Ok(mut g) = shared.lock() {
                    g.status = ImdStatus::Error(e.to_string());
                }
                return;
            }
        }
    }
}

/// Optional local toy relaxation sandbox (`10 Å` pocket damped Verlet, off by default).
/// Explicitly NOT a scientific force field — always display `TOY_PHYSICS_BADGE` & `SANDBOX_MODE_BADGE`.
#[derive(Debug, Clone)]
pub struct ToyRelaxationSandbox {
    pub enabled: bool,
    pub pocket_radius_ang: f32,
    pub anchor_atom: Option<u32>,
    original_positions: Vec<[f32; 3]>,
    pub positions: Vec<[f32; 3]>,
    velocities: Vec<[f32; 3]>,
    pocket_mask: Vec<bool>,
    bonds: Vec<(usize, usize, f32)>,
}

impl Default for ToyRelaxationSandbox {
    fn default() -> Self {
        Self {
            enabled: false,
            pocket_radius_ang: 10.0,
            anchor_atom: None,
            original_positions: Vec::new(),
            positions: Vec::new(),
            velocities: Vec::new(),
            pocket_mask: Vec::new(),
            bonds: Vec::new(),
        }
    }
}

impl ToyRelaxationSandbox {
    /// Initialize sandbox state around `anchor_atom` with a `pocket_radius_ang` local pocket.
    /// Atoms outside the pocket remain strictly anchored.
    pub fn init(&mut self, positions: Vec<[f32; 3]>, bonds: Vec<(usize, usize)>, anchor_atom: u32) {
        let n = positions.len();
        self.anchor_atom = Some(anchor_atom);
        self.original_positions = positions.clone();
        self.positions = positions;
        self.velocities = vec![[0.0, 0.0, 0.0]; n];
        let r2 = self.pocket_radius_ang * self.pocket_radius_ang;
        let center = self
            .original_positions
            .get(anchor_atom as usize)
            .copied()
            .unwrap_or([0.0, 0.0, 0.0]);
        self.pocket_mask = self
            .original_positions
            .iter()
            .map(|p| {
                let dx = p[0] - center[0];
                let dy = p[1] - center[1];
                let dz = p[2] - center[2];
                dx * dx + dy * dy + dz * dz <= r2
            })
            .collect();
        self.bonds = bonds
            .into_iter()
            .filter_map(|(a, b)| {
                if a < n && b < n {
                    let pa = self.original_positions[a];
                    let pb = self.original_positions[b];
                    let rest = ((pb[0] - pa[0]).powi(2)
                        + (pb[1] - pa[1]).powi(2)
                        + (pb[2] - pa[2]).powi(2))
                    .sqrt()
                    .max(0.5);
                    Some((a, b, rest))
                } else {
                    None
                }
            })
            .collect();
    }

    /// Perform one damped Verlet step inside the local pocket.
    /// Outer atoms remain bit-identical to `original_positions`.
    pub fn step(&mut self, dt_raw: f32, pull: Option<(usize, [f32; 3], f32)>) {
        if !self.enabled || self.positions.is_empty() {
            return;
        }
        let dt = dt_raw.clamp(0.0, 0.05);
        if dt <= 0.0 {
            return;
        }
        let n = self.positions.len();
        let mut forces = vec![[0.0f32; 3]; n];

        // 1. Harmonic bond restraints
        let k_bond = 24.0f32;
        for &(a, b, rest) in &self.bonds {
            let pa = self.positions[a];
            let pb = self.positions[b];
            let d = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
            let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if dist > 1e-4 {
                let mag = k_bond * (dist - rest) / dist;
                let fx = d[0] * mag;
                let fy = d[1] * mag;
                let fz = d[2] * mag;
                forces[a][0] += fx;
                forces[a][1] += fy;
                forces[a][2] += fz;
                forces[b][0] -= fx;
                forces[b][1] -= fy;
                forces[b][2] -= fz;
            }
        }

        // 2. Weak tether back toward original pose for stability (only non-pulled pocket atoms)
        let k_tether = 1.5f32;
        for (i, force) in forces.iter_mut().enumerate().take(n) {
            if !self.pocket_mask[i] {
                continue;
            }
            for (k, fc) in force.iter_mut().enumerate() {
                *fc += k_tether * (self.original_positions[i][k] - self.positions[i][k]);
            }
        }

        // 3. Soft steric repulsion inside pocket (cutoff 2.2 Å)
        let cutoff = 2.2f32;
        let cutoff2 = cutoff * cutoff;
        let k_rep = 8.0f32;
        for i in 0..n {
            if !self.pocket_mask[i] {
                continue;
            }
            for j in (i + 1)..n {
                let d = [
                    self.positions[j][0] - self.positions[i][0],
                    self.positions[j][1] - self.positions[i][1],
                    self.positions[j][2] - self.positions[i][2],
                ];
                let d2 = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
                if d2 > 1e-4 && d2 < cutoff2 {
                    let dist = d2.sqrt();
                    let push = k_rep * (cutoff - dist) / dist;
                    for (k, &dk) in d.iter().enumerate() {
                        forces[i][k] -= dk * push;
                        if self.pocket_mask[j] {
                            forces[j][k] += dk * push;
                        }
                    }
                }
            }
        }

        // 4. Optional user spring pull
        if let Some((idx, target, k_pull)) = pull
            && idx < n
            && self.pocket_mask[idx]
        {
            for (k, &tk) in target.iter().enumerate() {
                forces[idx][k] += k_pull * (tk - self.positions[idx][k]);
            }
        }

        // 5. Damped integration with strict displacement clamp (zero NaN/Inf)
        let damping = 0.86f32;
        let max_disp = 0.35f32;
        for (i, &raw_f) in forces.iter().enumerate().take(n) {
            if !self.pocket_mask[i] {
                self.positions[i] = self.original_positions[i];
                self.velocities[i] = [0.0, 0.0, 0.0];
                continue;
            }
            let f = clamp_force(raw_f, 80.0);
            for (k, &fk) in f.iter().enumerate() {
                self.velocities[i][k] = (self.velocities[i][k] + fk * dt) * damping;
                let disp = (self.velocities[i][k] * dt).clamp(-max_disp, max_disp);
                let next = self.positions[i][k] + disp;
                if next.is_finite() {
                    self.positions[i][k] = next;
                }
            }
        }
    }

    /// Restore exact original coordinates and clear velocities.
    pub fn reset(&mut self) {
        self.positions = self.original_positions.clone();
        self.velocities.fill([0.0, 0.0, 0.0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn loopback_mock_vmd_imd_handshake_coords_energies_mdcomm_clamp_disconnect() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let port = listener.local_addr().unwrap().port();
        let addr = format!("127.0.0.1:{port}");

        let server = thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("accept");
            sock.set_read_timeout(Some(Duration::from_secs(3))).unwrap();

            // 1. Send big-endian IMD_HANDSHAKE (version = 2)
            write_header(&mut sock, IMD_HANDSHAKE, IMD_VERSION).unwrap();

            // 2. Expect IMD_GO ack
            let mut hdr = [0u8; 8];
            sock.read_exact(&mut hdr).unwrap();
            assert_eq!(i32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]), IMD_GO);

            // 3. Send IMD_ENERGIES (40 bytes)
            write_header(&mut sock, IMD_ENERGIES, 1).unwrap();
            let mut ebuf = [0u8; 40];
            ebuf[0..4].copy_from_slice(&42i32.to_be_bytes());
            ebuf[4..8].copy_from_slice(&300.5f32.to_be_bytes());
            ebuf[8..12].copy_from_slice(&(-123.4f32).to_be_bytes());
            sock.write_all(&ebuf).unwrap();

            // 4. Send IMD_FCOORDS (2 atoms)
            write_header(&mut sock, IMD_FCOORDS, 2).unwrap();
            let mut cbuf = Vec::with_capacity(24);
            for v in [1.0f32, 2.0, 3.0, 4.0, 5.0, 6.0] {
                cbuf.extend_from_slice(&v.to_be_bytes());
            }
            sock.write_all(&cbuf).unwrap();

            // 5. Read IMD_MDCOMM and verify clamping to max_force = 10.0
            sock.read_exact(&mut hdr).unwrap();
            assert_eq!(i32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]), IMD_MDCOMM);
            assert_eq!(i32::from_be_bytes([hdr[4], hdr[5], hdr[6], hdr[7]]), 1);
            let mut idx_b = [0u8; 4];
            sock.read_exact(&mut idx_b).unwrap();
            assert_eq!(u32::from_be_bytes(idx_b), 1);
            let mut f_b = [0u8; 12];
            sock.read_exact(&mut f_b).unwrap();
            let fx = f32::from_be_bytes([f_b[0], f_b[1], f_b[2], f_b[3]]);
            let fy = f32::from_be_bytes([f_b[4], f_b[5], f_b[6], f_b[7]]);
            let fz = f32::from_be_bytes([f_b[8], f_b[9], f_b[10], f_b[11]]);
            let mag = (fx * fx + fy * fy + fz * fz).sqrt();
            assert!((mag - 10.0).abs() < 1e-3, "expected clamped mag 10.0, got {mag}");

            // 6. Expect IMD_DISCONNECT
            sock.read_exact(&mut hdr).unwrap();
            assert_eq!(
                i32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]),
                IMD_DISCONNECT
            );
        });

        let mut client = ImdClient::new(10.0);
        client.connect(addr, 10.0);

        let mut got_frame = false;
        let mut got_energy = false;
        for _ in 0..100 {
            let snap = client.poll_snapshot();
            if snap.latest_coords.is_some() {
                got_frame = true;
            }
            if snap.latest_energies.is_some() {
                got_energy = true;
            }
            if got_frame && got_energy {
                assert_eq!(snap.status, ImdStatus::Connected);
                assert_eq!(snap.latest_energies.unwrap().tstep, 42);
                assert!((snap.latest_energies.unwrap().temp - 300.5).abs() < 1e-3);
                assert_eq!(snap.latest_coords.as_ref().unwrap()[1], [4.0, 5.0, 6.0]);
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        assert!(got_frame && got_energy, "did not receive mock IMD frame/energies");

        // Send oversized force (mag = 100.0) -> worker clamps to 10.0
        client.send_forces(vec![(1, [100.0, 0.0, 0.0])]);
        thread::sleep(Duration::from_millis(30));
        client.disconnect();
        server.join().expect("mock server panicked");
    }

    #[test]
    fn toy_relaxation_pocket_converges_anchors_outer_and_resets_exact() {
        let initial = vec![
            [0.0, 0.0, 0.0],   // atom 0 (anchor, inside pocket)
            [1.6, 0.0, 0.0],   // atom 1 (bonded neighbor, inside pocket)
            [25.0, 0.0, 0.0],  // atom 2 (outside 10 Å pocket -> must stay anchored)
        ];
        let mut sb = ToyRelaxationSandbox {
            enabled: true,
            pocket_radius_ang: 10.0,
            ..Default::default()
        };
        sb.init(initial.clone(), vec![(0, 1)], 0);

        for _ in 0..40 {
            sb.step(0.03, Some((1, [5.0, 0.0, 0.0], 15.0)));
        }
        // Inner atom moved toward pull target
        assert!(sb.positions[1][0] > initial[1][0] + 0.1);
        // Outer atom strictly anchored
        assert_eq!(sb.positions[2], initial[2]);
        // All coordinates finite
        assert!(sb.positions.iter().flatten().all(|v| v.is_finite()));

        // Reset restores bit-identical initial coordinates
        sb.reset();
        assert_eq!(sb.positions, initial);
    }

    #[test]
    fn gromacs_helpers_and_whole_molecule_distribution() {
        assert!(gromacs_imd_mdp_snippet(8888).contains("IMD-group"));
        assert!(gromacs_imd_command(8888).contains("-imdport 8888 -imdwait"));
        let dist = distribute_whole_molecule_force(&[0, 1, 2, 3], [40.0, 0.0, 0.0], 8.0);
        assert_eq!(dist.len(), 4);
        assert!((dist[0].1[0] - 8.0).abs() < 1e-4);
    }
}
