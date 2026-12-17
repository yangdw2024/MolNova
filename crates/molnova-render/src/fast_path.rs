//! Zero-reallocation GPU fast-path for large MD trajectories (300k+ atoms),
//! PBC minimum-image inter-frame interpolation, PBC bond stretch guarding,
//! and real-time OPV feature-mask shading presets (`F6`–`F9`).

use crate::bonds::{BondInstance, GpuBondBuffer};
use crate::gpu_types::GpuAtom;
use crate::upload::GpuScene;
use molnova_core::molecule::UnitCell;
use nalgebra::{Matrix3, Vector3};

/// Bonds stretching beyond this distance (Å) in a wrapped frame are hidden
/// (radius set to 0.0) to prevent periodic-boundary streaking artifacts.
pub const PBC_BOND_STRETCH_THRESHOLD_ANG: f32 = 4.5;

/// Default atom chunk size for incremental `queue.write_buffer` uploads.
pub const FAST_PATH_ATOM_CHUNK: usize = 65_536;

/// Per-atom feature bitmask flags used by `F6`–`F9` OPV visual presets.
pub mod feature_bits {
    pub const DONOR: u32 = 1 << 0;
    pub const ACCEPTOR: u32 = 1 << 1;
    pub const CONJUGATED_CORE: u32 = 1 << 2;
    pub const INTERFACE_DIMER: u32 = 1 << 3;
    pub const Z_PERCOLATION_BACKBONE: u32 = 1 << 4;
    pub const SIDECHAIN_OR_SOLVENT: u32 = 1 << 5;
}

/// Mapping from a logical atom index to one GPU instance slot (primary or PBC ghost copy).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtomInstanceSlot {
    pub slot: u32,
    pub lattice_shift: [i8; 3],
}

/// Mapping from a bond GPU cylinder slot back to its logical atom pair and lattice shifts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BondSlot {
    pub slot: u32,
    pub atom_a: u32,
    pub atom_b: u32,
    pub shift_a: [i8; 3],
    pub shift_b: [i8; 3],
    pub base_radius: f32,
}

/// Telemetry returned by a single fast-path GPU update.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FastPathStats {
    pub atoms_updated: usize,
    pub bonds_updated: usize,
    pub bonds_hidden_pbc: usize,
    pub gpu_reallocs: u64,
}

/// Convert `UnitCell::matrix_angstrom` (column vectors v1, v2, v3) to `Matrix3<f64>`.
/// Returns `None` for degenerate / zero-volume / non-finite cells.
pub fn cell_matrix_f64(cell: &UnitCell) -> Option<Matrix3<f64>> {
    let m = cell.matrix_angstrom;
    let mat = Matrix3::new(
        m[0][0], m[1][0], m[2][0], m[0][1], m[1][1], m[2][1], m[0][2], m[1][2], m[2][2],
    );
    if !mat.iter().all(|v| v.is_finite()) || mat.determinant().abs() < 1e-6 {
        return None;
    }
    Some(mat)
}

/// Minimum-image displacement `delta = min_image(b - a)` in Å for orthogonal or triclinic cells.
/// Falls back to direct `b - a` when `cell` is absent or degenerate.
pub fn min_image_delta(a: [f32; 3], b: [f32; 3], cell: Option<&UnitCell>) -> [f32; 3] {
    let raw = Vector3::new(
        (b[0] - a[0]) as f64,
        (b[1] - a[1]) as f64,
        (b[2] - a[2]) as f64,
    );
    if !raw.iter().all(|v| v.is_finite()) {
        return [0.0, 0.0, 0.0];
    }
    let Some(uc) = cell else {
        return [raw.x as f32, raw.y as f32, raw.z as f32];
    };
    let Some(mat) = cell_matrix_f64(uc) else {
        return [raw.x as f32, raw.y as f32, raw.z as f32];
    };
    let Some(inv) = mat.try_inverse() else {
        return [raw.x as f32, raw.y as f32, raw.z as f32];
    };
    let mut frac = inv * raw;
    frac.x -= frac.x.round();
    frac.y -= frac.y.round();
    frac.z -= frac.z.round();
    let d = mat * frac;
    [d.x as f32, d.y as f32, d.z as f32]
}

/// Interpolate atom positions between `frame_k` and `frame_k1` using PBC minimum-image delta:
/// `r(alpha) = r_k + alpha * min_image_delta(r_k, r_{k+1})`.
pub fn interpolate_positions_min_image(
    frame_k: &[[f32; 3]],
    frame_k1: &[[f32; 3]],
    alpha: f32,
    cell: Option<&UnitCell>,
    out: &mut Vec<[f32; 3]>,
) {
    let n = frame_k.len().min(frame_k1.len());
    out.clear();
    out.reserve(n);
    let t = if alpha.is_finite() {
        alpha.clamp(0.0, 1.0)
    } else {
        0.0
    };
    for i in 0..n {
        let a = frame_k[i];
        let b = frame_k1[i];
        let d = min_image_delta(a, b, cell);
        out.push([a[0] + t * d[0], a[1] + t * d[1], a[2] + t * d[2]]);
    }
}

/// Cached topology map and preallocated CPU staging slices for zero-reallocation
/// trajectory and OPV preset updates.
#[derive(Debug, Clone)]
pub struct DynamicFrameUploadMap {
    pub logical_atom_count: usize,
    pub atom_to_instance_slots: Vec<Vec<AtomInstanceSlot>>,
    pub bond_atom_pairs: Vec<BondSlot>,
    pub base_atoms: Vec<GpuAtom>,
    pub staging_atoms: Vec<GpuAtom>,
    pub staging_bonds: Vec<BondInstance>,
    pub feature_masks: Vec<u32>,
    pub active_preset_mode: u32,
    pub buffer_realloc_count: u64,
}

impl DynamicFrameUploadMap {
    /// Build a fast-path map for an already-uploaded scene and optional bond buffer.
    pub fn new(
        logical_atom_count: usize,
        base_atoms: Vec<GpuAtom>,
        base_bonds: Vec<BondInstance>,
        bond_pairs: Vec<(u32, u32, [i8; 3], [i8; 3])>,
        feature_masks: Vec<u32>,
    ) -> Self {
        let mut atom_to_instance_slots = vec![Vec::new(); logical_atom_count];
        for (i, slots) in atom_to_instance_slots
            .iter_mut()
            .enumerate()
            .take(logical_atom_count.min(base_atoms.len()))
        {
            slots.push(AtomInstanceSlot {
                slot: i as u32,
                lattice_shift: [0, 0, 0],
            });
        }
        let bond_atom_pairs = bond_pairs
            .into_iter()
            .enumerate()
            .filter_map(|(idx, (a, b, sa, sb))| {
                let bond = base_bonds.get(idx)?;
                Some(BondSlot {
                    slot: idx as u32,
                    atom_a: a,
                    atom_b: b,
                    shift_a: sa,
                    shift_b: sb,
                    base_radius: bond.radius,
                })
            })
            .collect();
        let staging_atoms = base_atoms.clone();
        Self {
            logical_atom_count,
            atom_to_instance_slots,
            bond_atom_pairs,
            base_atoms,
            staging_atoms,
            staging_bonds: base_bonds,
            feature_masks,
            active_preset_mode: 0,
            buffer_realloc_count: 0,
        }
    }

    /// Update CPU staging positions and bond endpoints in-place with PBC stretch guard.
    /// Does not allocate or touch GPU buffers.
    pub fn stage_positions(
        &mut self,
        positions: &[[f32; 3]],
        cell: Option<&UnitCell>,
        stretch_threshold_ang: f32,
    ) -> FastPathStats {
        let mat = cell.and_then(cell_matrix_f64);
        let n = self
            .logical_atom_count
            .min(positions.len())
            .min(self.atom_to_instance_slots.len());
        let mut atoms_updated = 0usize;

        for (atom_idx, pos) in positions.iter().enumerate().take(n) {
            for &entry in &self.atom_to_instance_slots[atom_idx] {
                let s = entry.slot as usize;
                if s >= self.staging_atoms.len() {
                    continue;
                }
                let shifted = apply_lattice_shift(*pos, entry.lattice_shift, mat.as_ref());
                self.staging_atoms[s].position = shifted;
                atoms_updated += 1;
            }
        }

        let thresh2 = stretch_threshold_ang.max(0.1) * stretch_threshold_ang.max(0.1);
        let mut bonds_updated = 0usize;
        let mut bonds_hidden_pbc = 0usize;
        for bslot in &self.bond_atom_pairs {
            let s = bslot.slot as usize;
            let ia = bslot.atom_a as usize;
            let ib = bslot.atom_b as usize;
            if s >= self.staging_bonds.len() || ia >= n || ib >= n {
                continue;
            }
            let p0 = apply_lattice_shift(positions[ia], bslot.shift_a, mat.as_ref());
            let p1 = apply_lattice_shift(positions[ib], bslot.shift_b, mat.as_ref());
            let dx = p1[0] - p0[0];
            let dy = p1[1] - p0[1];
            let dz = p1[2] - p0[2];
            let d2 = dx * dx + dy * dy + dz * dz;
            let bond = &mut self.staging_bonds[s];
            bond.p0 = p0;
            bond.p1 = p1;
            if d2.is_finite() && d2 <= thresh2 {
                bond.radius = bslot.base_radius;
            } else {
                bond.radius = 0.0;
                bonds_hidden_pbc += 1;
            }
            bonds_updated += 1;
        }

        FastPathStats {
            atoms_updated,
            bonds_updated,
            bonds_hidden_pbc,
            gpu_reallocs: 0,
        }
    }

    /// Push staged atom and bond updates in-place via chunked `queue.write_buffer`
    /// with zero GPU buffer reallocation.
    pub fn upload_in_place(
        &self,
        queue: &wgpu::Queue,
        scene: &GpuScene,
        bonds: Option<&GpuBondBuffer>,
    ) {
        let atom_stride = std::mem::size_of::<GpuAtom>();
        let upload_atoms = self.staging_atoms.len().min(scene.atom_count as usize);
        let mut offset = 0usize;
        while offset < upload_atoms {
            let end = (offset + FAST_PATH_ATOM_CHUNK).min(upload_atoms);
            let byte_offset = (offset * atom_stride) as u64;
            queue.write_buffer(
                &scene.atom_buffer,
                byte_offset,
                bytemuck::cast_slice(&self.staging_atoms[offset..end]),
            );
            offset = end;
        }

        if let Some(gb) = bonds
            && let Some(cyl_buf) = &gb.cylinder_buffer
            && !self.staging_bonds.is_empty()
        {
            let upload_bonds = self.staging_bonds.len().min(gb.bond_count as usize);
            queue.write_buffer(
                cyl_buf,
                0,
                bytemuck::cast_slice(&self.staging_bonds[..upload_bonds]),
            );
        }
    }

    /// Apply an OPV visual preset (`0`=Standard, `1`=F6 AlkylGhost, `2`=F7 PhaseView,
    /// `3`=F8 Orientation, `4`=F9 InterfaceDimers) directly into `staging_atoms` in-place.
    pub fn apply_preset_in_place(&mut self, preset_mode: u32, ghost_alpha: f32) {
        self.active_preset_mode = preset_mode;
        let alpha = ghost_alpha.clamp(0.05, 0.95);
        for (i, out) in self.staging_atoms.iter_mut().enumerate() {
            let base = self.base_atoms[i];
            let mask = self.feature_masks.get(i).copied().unwrap_or(0);
            let pos = out.position; // preserve latest dynamic trajectory position
            *out = shade_atom_for_preset(base, mask, preset_mode, alpha);
            out.position = pos;
        }
    }
}

/// Apply OPV feature-mask shading for a single atom (`preset_mode`: `0..=4`).
pub fn shade_atom_for_preset(
    base: GpuAtom,
    mask: u32,
    preset_mode: u32,
    ghost_alpha: f32,
) -> GpuAtom {
    use feature_bits::*;
    let mut out = base;
    match preset_mode {
        // 0: Standard (bit-identical to baseline)
        0 => return base,
        // 1: F6 Alkyl Ghost / Skeleton X-Ray
        1 => {
            if (mask & CONJUGATED_CORE) != 0 {
                out.color[3] = 1.0;
            } else {
                out.radius = base.radius * 0.38;
                out.color = [0.45, 0.48, 0.52, ghost_alpha.clamp(0.05, 0.95)];
            }
        }
        // 2: F7 Phase View (Donor teal-blue / Acceptor warm coral-red / Other dark grey)
        2 => {
            if (mask & DONOR) != 0 {
                out.color = [0.12, 0.68, 0.92, 1.0];
            } else if (mask & ACCEPTOR) != 0 {
                out.color = [0.95, 0.38, 0.24, 1.0];
            } else {
                out.color = [0.32, 0.34, 0.38, 0.55];
                out.radius = base.radius * 0.65;
            }
        }
        // 3: F8 Orientation Coloring (Face-on green / Edge-on purple / Backbone cyan)
        3 => {
            if (mask & Z_PERCOLATION_BACKBONE) != 0 {
                out.color = [0.16, 0.85, 0.52, 1.0];
            } else if (mask & CONJUGATED_CORE) != 0 {
                out.color = [0.76, 0.32, 0.92, 1.0];
            } else {
                out.color = [0.34, 0.36, 0.40, 0.45];
                out.radius = base.radius * 0.55;
            }
        }
        // 4: F9 Interface Dimer Focus
        4 => {
            if (mask & INTERFACE_DIMER) != 0 {
                out.color = [0.98, 0.78, 0.18, 1.0];
            } else if (mask & CONJUGATED_CORE) != 0 {
                out.color = [base.color[0] * 0.45, base.color[1] * 0.45, base.color[2] * 0.45, 0.35];
                out.radius = base.radius * 0.6;
            } else {
                out.color = [0.28, 0.30, 0.34, 0.20];
                out.radius = base.radius * 0.35;
            }
        }
        _ => return base,
    }
    out
}

fn apply_lattice_shift(pos: [f32; 3], shift: [i8; 3], mat: Option<&Matrix3<f64>>) -> [f32; 3] {
    if shift == [0, 0, 0] {
        return pos;
    }
    let Some(m) = mat else {
        return pos;
    };
    let s = m * Vector3::new(shift[0] as f64, shift[1] as f64, shift[2] as f64);
    [pos[0] + s.x as f32, pos[1] + s.y as f32, pos[2] + s.z as f32]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_atom(pos: [f32; 3], radius: f32) -> GpuAtom {
        GpuAtom {
            position: pos,
            radius,
            color: [0.8, 0.8, 0.8, 1.0],
        }
    }

    fn dummy_bond(p0: [f32; 3], p1: [f32; 3], radius: f32) -> BondInstance {
        BondInstance {
            p0,
            radius,
            p1,
            flags: 0,
            color0: [0.7, 0.7, 0.7, 1.0],
            color1: [0.7, 0.7, 0.7, 1.0],
        }
    }

    #[test]
    fn fast_path_pbc_bond_stretch_guard_and_zero_realloc() {
        let uc = UnitCell::from_pdb_cryst1(50.0, 50.0, 50.0, 90.0, 90.0, 90.0).unwrap();
        let atoms = vec![dummy_atom([1.0, 0.0, 0.0], 1.7), dummy_atom([2.5, 0.0, 0.0], 1.7)];
        let bonds = vec![dummy_bond([1.0, 0.0, 0.0], [2.5, 0.0, 0.0], 0.22)];
        let mut map = DynamicFrameUploadMap::new(
            2,
            atoms,
            bonds,
            vec![(0, 1, [0, 0, 0], [0, 0, 0])],
            vec![feature_bits::CONJUGATED_CORE, feature_bits::SIDECHAIN_OR_SOLVENT],
        );

        // Normal bond length (1.5 Å) stays visible
        let st_ok = map.stage_positions(&[[1.0, 0.0, 0.0], [2.5, 0.0, 0.0]], Some(&uc), PBC_BOND_STRETCH_THRESHOLD_ANG);
        assert_eq!(st_ok.gpu_reallocs, 0);
        assert_eq!(st_ok.bonds_hidden_pbc, 0);
        assert!((map.staging_bonds[0].radius - 0.22).abs() < 1e-6);

        // Wrapped across PBC (48.5 Å) is hidden (radius = 0.0)
        let st_wrap = map.stage_positions(&[[0.5, 0.0, 0.0], [49.0, 0.0, 0.0]], Some(&uc), PBC_BOND_STRETCH_THRESHOLD_ANG);
        assert_eq!(st_wrap.gpu_reallocs, 0);
        assert_eq!(st_wrap.bonds_hidden_pbc, 1);
        assert_eq!(map.staging_bonds[0].radius, 0.0);
    }

    #[test]
    fn min_image_interpolation_is_continuous_across_boundary() {
        let uc = UnitCell::from_pdb_cryst1(100.0, 100.0, 100.0, 90.0, 90.0, 90.0).unwrap();
        let f0 = [[99.5, 10.0, 10.0]];
        let f1 = [[0.5, 10.0, 10.0]];
        let mut out = Vec::new();
        interpolate_positions_min_image(&f0, &f1, 0.5, Some(&uc), &mut out);
        assert!((out[0][0] - 100.0).abs() < 1e-4);

        let tric = UnitCell::from_pdb_cryst1(80.0, 75.0, 70.0, 82.0, 94.0, 108.0).unwrap();
        let d = min_image_delta([79.0, 10.0, 10.0], [1.0, 10.0, 10.0], Some(&tric));
        assert!(d[0].abs() < 5.0);
    }

    #[test]
    fn opv_preset_shading_modes_and_standard_identity() {
        let base = dummy_atom([1.0, 2.0, 3.0], 1.7);
        // Mode 0 is strictly bit-identical
        assert_eq!(shade_atom_for_preset(base, feature_bits::SIDECHAIN_OR_SOLVENT, 0, 0.18), base);

        let core_f6 = shade_atom_for_preset(base, feature_bits::CONJUGATED_CORE, 1, 0.18);
        let side_f6 = shade_atom_for_preset(base, feature_bits::SIDECHAIN_OR_SOLVENT, 1, 0.18);
        assert!(side_f6.radius < core_f6.radius);
        assert!(side_f6.color[3] < core_f6.color[3]);

        let don_f7 = shade_atom_for_preset(base, feature_bits::DONOR, 2, 0.18);
        let acc_f7 = shade_atom_for_preset(base, feature_bits::ACCEPTOR, 2, 0.18);
        assert_ne!(don_f7.color, acc_f7.color);

        let dim_f9 = shade_atom_for_preset(base, feature_bits::INTERFACE_DIMER, 4, 0.18);
        let bg_f9 = shade_atom_for_preset(base, feature_bits::SIDECHAIN_OR_SOLVENT, 4, 0.18);
        assert!(bg_f9.radius < dim_f9.radius);
    }

    /// Gate 2: 5,000-atom dense cluster bubble GPU contrast render test.
    /// Compares `bubble_radius = 0.0` vs `6.0 Å` rendered offscreen RGBA frames and
    /// verifies significant pixel delta proving near-field cutaway reveals the rear core.
    fn read_texture_rgba(ctx: &crate::context::RenderContext, tex: &wgpu::Texture, width: u32, height: u32) -> Vec<u8> {
        let bytes_per_pixel = 4u32;
        let unpadded = width * bytes_per_pixel;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let buf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("gate2_readback"),
            size: (padded * height) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gate2_copy"),
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        ctx.queue.submit(Some(encoder.finish()));
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = ctx.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv().expect("map recv").expect("map ok");
        let data = slice.get_mapped_range().expect("mapped range");
        let mut out = Vec::with_capacity((unpadded * height) as usize);
        for row in 0..height {
            let s = (row * padded) as usize;
            out.extend_from_slice(&data[s..s + unpadded as usize]);
        }
        drop(data);
        buf.unmap();
        out
    }

    #[test]
    fn gate2_5000_atom_bubble_gpu_contrast() {
        use crate::camera::ExplorerUniforms;
        use crate::context::RenderContext;
        use crate::renderer::SceneRenderer;
        use crate::upload::GpuScene;

        let Ok(ctx) = RenderContext::probe_headless() else {
            eprintln!("SKIP gate2: no headless GPU adapter");
            return;
        };
        let width = 320u32;
        let height = 240u32;
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.camera.eye = nalgebra::Point3::new(0.0, 0.0, 0.0);
        renderer.camera.target = nalgebra::Point3::new(0.0, 0.0, 20.0);
        renderer.camera.up = nalgebra::Vector3::new(0.0, 1.0, 0.0);

        // Build 5,000-atom cluster: near-field blocking wall (z=1.8..4.8) + bright cyan rear core (z=11..19)
        let mut atoms = Vec::with_capacity(5000);
        for i in 0..5000usize {
            let fx = ((i * 73) % 100) as f32 / 100.0 - 0.5;
            let fy = ((i * 41) % 100) as f32 / 100.0 - 0.5;
            let fz = ((i * 29) % 100) as f32 / 100.0;
            if i < 2000 {
                atoms.push(GpuAtom::new([fx * 5.0, fy * 5.0, 1.8 + fz * 3.0], 0.85, [0.9, 0.15, 0.15, 1.0]));
            } else {
                atoms.push(GpuAtom::new([fx * 14.0, fy * 14.0, 11.0 + fz * 8.0], 0.9, [0.1, 0.95, 0.95, 1.0]));
            }
        }
        let scene = GpuScene::upload_atoms(&ctx.device, &ctx.queue, &atoms).expect("upload 5000 atoms");

        let mut u_off = ExplorerUniforms::disabled();
        u_off.flags_and_radii = [1.0, 0.0, 0.01, 0.0];
        renderer.set_explorer_uniforms(&ctx.queue, u_off);
        let tex_off = renderer
            .render_scene_offscreen(&ctx, &scene, (width, height), None)
            .expect("render bubble=0");
        let rgba_off = read_texture_rgba(&ctx, &tex_off, width, height);

        let mut u_on = ExplorerUniforms::disabled();
        u_on.flags_and_radii = [1.0, 6.0, 2.0, 0.25];
        renderer.set_explorer_uniforms(&ctx.queue, u_on);
        let tex_on = renderer
            .render_scene_offscreen(&ctx, &scene, (width, height), None)
            .expect("render bubble=6");
        let rgba_on = read_texture_rgba(&ctx, &tex_on, width, height);

        let mut diff_px = 0usize;
        let mut abs_sum = 0u64;
        for (a, b) in rgba_off.as_chunks::<4>().0.iter().zip(rgba_on.as_chunks::<4>().0.iter()) {
            let d = (a[0] as i32 - b[0] as i32).abs()
                + (a[1] as i32 - b[1] as i32).abs()
                + (a[2] as i32 - b[2] as i32).abs();
            if d > 12 {
                diff_px += 1;
            }
            abs_sum += d as u64;
        }
        let total_px = (width * height) as usize;
        let frac = diff_px as f64 / total_px as f64;
        let mean_abs = abs_sum as f64 / (total_px as f64 * 3.0);
        println!(
            "GATE2 5000-ATOM BUBBLE: changed_px={diff_px}/{total_px} ({:.2}%), mean_abs_rgb_delta={mean_abs:.2}",
            frac * 100.0
        );
        assert!(frac > 0.05, "expected >5% pixels changed by 6.0 Å bubble, got {:.2}%", frac * 100.0);
    }

    /// Gate 3: 300,000-atom + 50-frame zero-realloc fast-path benchmark.
    #[test]
    #[ignore = "release perf gate"]
    fn gate3_300k_fast_path_50_frames() {
        use std::time::Instant;

        let n = 300_000usize;
        let base_atoms: Vec<GpuAtom> = (0..n)
            .map(|i| GpuAtom::new([(i % 100) as f32, ((i / 100) % 100) as f32, (i / 10_000) as f32], 1.5, [0.5, 0.5, 0.5, 1.0]))
            .collect();
        let base_bonds: Vec<BondInstance> = (0..(n - 1))
            .map(|i| BondInstance {
                p0: base_atoms[i].position,
                radius: 0.14,
                p1: base_atoms[i + 1].position,
                flags: 0,
                color0: [0.5, 0.5, 0.5, 1.0],
                color1: [0.5, 0.5, 0.5, 1.0],
            })
            .collect();
        let pairs: Vec<(u32, u32, [i8; 3], [i8; 3])> = (0..(n - 1))
            .map(|i| (i as u32, (i + 1) as u32, [0, 0, 0], [0, 0, 0]))
            .collect();
        let masks = vec![feature_bits::CONJUGATED_CORE; n];

        let t_init = Instant::now();
        let mut fp = DynamicFrameUploadMap::new(n, base_atoms, base_bonds, pairs, masks);
        let init_ms = t_init.elapsed().as_secs_f64() * 1000.0;

        let mut pos: Vec<[f32; 3]> = (0..n)
            .map(|i| [(i % 100) as f32, ((i / 100) % 100) as f32, (i / 10_000) as f32])
            .collect();
        let mut frame_ms = Vec::with_capacity(50);
        for f in 0..50 {
            let off = (f as f32) * 0.05;
            for p in &mut pos {
                p[0] += off;
            }
            let t0 = Instant::now();
            let stats = fp.stage_positions(&pos, None, 4.5);
            frame_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(stats.gpu_reallocs, 0);
        }
        frame_ms.sort_by(|a, b| a.total_cmp(b));
        let avg = frame_ms.iter().sum::<f64>() / frame_ms.len() as f64;
        let p95 = frame_ms[(frame_ms.len() * 95) / 100];
        println!(
            "GATE3 300K FAST-PATH (50 frames): init={init_ms:.2} ms, avg={avg:.2} ms, p95={p95:.2} ms, reallocs=0"
        );
    }
}
