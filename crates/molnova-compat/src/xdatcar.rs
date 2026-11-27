//! VASP XDATCAR Trajectory Parser (F7-02 / P6-06)
//!
//! 完整支持 VASP XDATCAR 固定晶胞 (NVT) 与变晶胞 (NPT) 轨迹流解析：
//! - 正确解析正缩放因子与负体积缩放因子，以及完整 3×3 非正交（单斜/三斜）晶格基矢与 `UnitCell`
//! - 支持连续 `Direct configuration= k` / `Cartesian configuration= k` 帧与变晶胞重复头帧
//! - 严格将分数坐标投影至笛卡尔空间 (Å)：`r = sx * a + sy * b + sz * c`
//! - 实现 `molnova_science::Trajectory` 统一接口与边界截断保护

use crate::error::CompatError;
use crate::vasp::unit_cell_from_lattice_angstrom;
use molnova_core::molecule::UnitCell;
use molnova_science::trajectory::{Trajectory, TrajectoryError, TrajectoryFrame};

#[derive(Debug)]
pub struct XdatcarTrajectory {
    frames: Vec<TrajectoryFrame>,
    atom_count: usize,
    title: String,
    species: Vec<String>,
    counts: Vec<usize>,
}

impl XdatcarTrajectory {
    pub fn new(frames: Vec<TrajectoryFrame>, atom_count: usize, title: String) -> Self {
        Self {
            frames,
            atom_count,
            title,
            species: Vec::new(),
            counts: Vec::new(),
        }
    }

    pub fn species(&self) -> &[String] {
        &self.species
    }

    pub fn counts(&self) -> &[usize] {
        &self.counts
    }
}

impl Trajectory for XdatcarTrajectory {
    fn frame_count(&self) -> usize {
        self.frames.len()
    }

    fn atom_count(&self) -> usize {
        self.atom_count
    }

    fn frame(&mut self, index: usize) -> Result<TrajectoryFrame, TrajectoryError> {
        self.frames
            .get(index)
            .cloned()
            .ok_or(TrajectoryError::FrameOutOfBounds {
                index,
                total: self.frames.len(),
            })
    }

    fn title(&self) -> &str {
        &self.title
    }
}

struct XdatcarHeader {
    title: String,
    effective_linear_scale: f64,
    lattice: [[f64; 3]; 3],
    unit_cell: Option<UnitCell>,
    species: Vec<String>,
    counts: Vec<usize>,
    total_atoms: usize,
}

fn parse_xdatcar_header<'a, I>(
    lines: &mut std::iter::Peekable<I>,
    first_title_line: Option<(usize, &'a str)>,
) -> Result<XdatcarHeader, CompatError>
where
    I: Iterator<Item = (usize, &'a str)>,
{
    let (_, title_line) = match first_title_line {
        Some(l) => l,
        None => lines.next().ok_or(CompatError::EmptyContent)?,
    };
    let title = title_line.trim().to_string();

    let (scale_idx, scale_line) = lines.next().ok_or(CompatError::TruncatedData {
        format: "XDATCAR",
        expected: "Scale factor line".to_string(),
        found: "EOF".to_string(),
    })?;
    let raw_scale = scale_line
        .trim()
        .parse::<f64>()
        .map_err(|e| CompatError::InvalidFormat {
            format: "XDATCAR",
            line: scale_idx + 1,
            message: format!("Invalid scale factor '{}': {e}", scale_line.trim()),
        })?;
    if !raw_scale.is_finite() || raw_scale == 0.0 {
        return Err(CompatError::InvalidFormat {
            format: "XDATCAR",
            line: scale_idx + 1,
            message: format!("Scale factor must be finite and non-zero, got {raw_scale}"),
        });
    }

    let mut raw_lattice = [[0.0f64; 3]; 3];
    for (i, row) in raw_lattice.iter_mut().enumerate() {
        let (lat_idx, lat_line) = lines.next().ok_or(CompatError::TruncatedData {
            format: "XDATCAR",
            expected: format!("Lattice vector row {}", i + 1),
            found: "EOF".to_string(),
        })?;
        let tokens: Vec<&str> = lat_line.split_whitespace().collect();
        if tokens.len() < 3 {
            return Err(CompatError::InvalidFormat {
                format: "XDATCAR",
                line: lat_idx + 1,
                message: format!(
                    "Lattice line requires 3 floats, found '{}'",
                    lat_line.trim()
                ),
            });
        }
        for j in 0..3 {
            let v: f64 = tokens[j].parse().map_err(|e| CompatError::InvalidFormat {
                format: "XDATCAR",
                line: lat_idx + 1,
                message: format!("Invalid lattice value '{}': {e}", tokens[j]),
            })?;
            if !v.is_finite() {
                return Err(CompatError::InvalidFormat {
                    format: "XDATCAR",
                    line: lat_idx + 1,
                    message: format!("Non-finite lattice value '{}'", tokens[j]),
                });
            }
            row[j] = v;
        }
    }

    let raw_det = det3(raw_lattice).abs();
    if raw_det <= 1e-12 {
        return Err(CompatError::InvalidFormat {
            format: "XDATCAR",
            line: scale_idx + 4,
            message: format!("Degenerate XDATCAR lattice (|det| = {raw_det})"),
        });
    }
    let effective_linear_scale = if raw_scale > 0.0 {
        raw_scale
    } else {
        (-raw_scale / raw_det).cbrt()
    };

    let mut lattice = [[0.0f64; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            lattice[i][j] = raw_lattice[i][j] * effective_linear_scale;
        }
    }
    let unit_cell = unit_cell_from_lattice_angstrom(lattice);

    let (line5_idx, line5) = lines.next().ok_or(CompatError::TruncatedData {
        format: "XDATCAR",
        expected: "Element names or counts line".to_string(),
        found: "EOF".to_string(),
    })?;
    let line5_toks: Vec<&str> = line5.split_whitespace().collect();
    let line5_all_ints =
        !line5_toks.is_empty() && line5_toks.iter().all(|t| t.parse::<usize>().is_ok());

    let (species, counts_line_idx, counts_line) = if !line5_all_ints {
        let sp: Vec<String> = line5_toks.iter().map(|s| (*s).to_string()).collect();
        let (c_idx, c_line) = lines.next().ok_or(CompatError::TruncatedData {
            format: "XDATCAR",
            expected: "Atom counts line".to_string(),
            found: "EOF".to_string(),
        })?;
        (sp, c_idx, c_line)
    } else {
        (Vec::new(), line5_idx, line5)
    };

    let mut counts = Vec::new();
    let mut total_atoms = 0usize;
    for tok in counts_line.split_whitespace() {
        let count = tok
            .parse::<usize>()
            .map_err(|e| CompatError::InvalidFormat {
                format: "XDATCAR",
                line: counts_line_idx + 1,
                message: format!("Invalid element atom count '{tok}': {e}"),
            })?;
        counts.push(count);
        total_atoms += count;
    }

    if total_atoms == 0 {
        return Err(CompatError::InvalidFormat {
            format: "XDATCAR",
            line: counts_line_idx + 1,
            message: "Total atoms in XDATCAR cannot be 0".to_string(),
        });
    }

    Ok(XdatcarHeader {
        title,
        effective_linear_scale,
        lattice,
        unit_cell,
        species,
        counts,
        total_atoms,
    })
}

fn det3(m: [[f64; 3]; 3]) -> f64 {
    let a = m[0];
    let b = m[1];
    let c = m[2];
    let cross = [
        b[1] * c[2] - b[2] * c[1],
        b[2] * c[0] - b[0] * c[2],
        b[0] * c[1] - b[1] * c[0],
    ];
    a[0] * cross[0] + a[1] * cross[1] + a[2] * cross[2]
}

/// 解析 VASP XDATCAR 轨迹文本（F7-02 / P6-06 契约公开函数）
pub fn read_xdatcar(content: &str) -> Result<XdatcarTrajectory, CompatError> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    let mut lines = trimmed.lines().enumerate().peekable();
    let mut cur_hdr = parse_xdatcar_header(&mut lines, None)?;
    let title = cur_hdr.title.clone();
    let total_atoms = cur_hdr.total_atoms;
    let species = cur_hdr.species.clone();
    let counts = cur_hdr.counts.clone();

    let mut frames = Vec::new();

    while let Some((hdr_idx, hdr_line)) = lines.next() {
        let t = hdr_line.trim();
        if t.is_empty() {
            continue;
        }
        let lower = t.to_ascii_lowercase();
        let is_direct = lower.starts_with("direct");
        let is_cartesian = lower.starts_with("cartesian");

        if !is_direct && !is_cartesian {
            // 变晶胞 NPT XDATCAR：新帧以重复的标题+缩放+3×3 晶格头开始
            let next_hdr = parse_xdatcar_header(&mut lines, Some((hdr_idx, hdr_line)))?;
            if next_hdr.total_atoms != total_atoms {
                return Err(CompatError::InvalidFormat {
                    format: "XDATCAR",
                    line: hdr_idx + 1,
                    message: format!(
                        "Variable-cell XDATCAR atom count mismatch: expected {total_atoms}, found {}",
                        next_hdr.total_atoms
                    ),
                });
            }
            cur_hdr = next_hdr;
            continue;
        }

        let frame_step = t
            .split('=')
            .nth(1)
            .and_then(|s| s.trim().parse::<i32>().ok())
            .unwrap_or_else(|| (frames.len() + 1) as i32);

        let mut positions = Vec::with_capacity(total_atoms.min(65_536));
        if total_atoms > content.len() / 5 + 1 {
            return Err(CompatError::TruncatedData {
                format: "XDATCAR",
                expected: format!("{total_atoms} coordinate rows"),
                found: format!("input buffer of {} bytes", content.len()),
            });
        }
        for i in 0..total_atoms {
            let (cline_idx, cline) = lines.next().ok_or(CompatError::TruncatedData {
                format: "XDATCAR",
                expected: format!("{total_atoms} coordinate rows"),
                found: format!("{i} rows before EOF in configuration {frame_step}"),
            })?;
            let tokens: Vec<&str> = cline.split_whitespace().collect();
            if tokens.len() < 3 {
                return Err(CompatError::InvalidFormat {
                    format: "XDATCAR",
                    line: cline_idx + 1,
                    message: format!(
                        "Coordinate line requires 3 floats, found '{}'",
                        cline.trim()
                    ),
                });
            }
            let sx = tokens[0]
                .parse::<f64>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "XDATCAR",
                    line: cline_idx + 1,
                    message: format!("Invalid sx: {e}"),
                })?;
            let sy = tokens[1]
                .parse::<f64>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "XDATCAR",
                    line: cline_idx + 1,
                    message: format!("Invalid sy: {e}"),
                })?;
            let sz = tokens[2]
                .parse::<f64>()
                .map_err(|e| CompatError::InvalidFormat {
                    format: "XDATCAR",
                    line: cline_idx + 1,
                    message: format!("Invalid sz: {e}"),
                })?;

            let (x, y, z) = if is_direct {
                (
                    sx * cur_hdr.lattice[0][0]
                        + sy * cur_hdr.lattice[1][0]
                        + sz * cur_hdr.lattice[2][0],
                    sx * cur_hdr.lattice[0][1]
                        + sy * cur_hdr.lattice[1][1]
                        + sz * cur_hdr.lattice[2][1],
                    sx * cur_hdr.lattice[0][2]
                        + sy * cur_hdr.lattice[1][2]
                        + sz * cur_hdr.lattice[2][2],
                )
            } else {
                (
                    sx * cur_hdr.effective_linear_scale,
                    sy * cur_hdr.effective_linear_scale,
                    sz * cur_hdr.effective_linear_scale,
                )
            };

            positions.push([x as f32, y as f32, z as f32]);
        }

        let time_ps = frame_step as f64 * 0.001;
        frames.push(TrajectoryFrame::new(
            frame_step,
            time_ps,
            positions,
            cur_hdr.unit_cell,
        ));
    }

    if frames.is_empty() {
        return Err(CompatError::EmptyContent);
    }

    Ok(XdatcarTrajectory {
        frames,
        atom_count: total_atoms,
        title: if title.is_empty() {
            "VASP XDATCAR".to_string()
        } else {
            title
        },
        species,
        counts,
    })
}

#[cfg(test)]
mod verify_p6_06_tests {
    use super::*;
    use crate::lammps::{LammpsTypeMap, read_lammpstrj};
    use molnova_core::molecule::Molecule;
    use molnova_render::{
        GpuScene, RenderContext, RepresentationMode, SceneRenderer, save_texture_rgba8_png,
    };

    #[test]
    fn verify_p6_06_lammps_id_remap_triclinic_scaled_typemap_and_xdatcar_nonorthogonal() {
        // 1. 正例 A：LAMMPS 动态列顺序 + 每帧完全打乱原子行顺序 -> 与有序 dump 轨迹坐标完全一致
        let ordered_dump = "\
ITEM: TIMESTEP
0
ITEM: NUMBER OF ATOMS
4
ITEM: BOX BOUNDS pp pp pp
0.0 20.0
0.0 20.0
0.0 20.0
ITEM: ATOMS id type x y z
1 1 1.0 2.0 3.0
2 2 4.0 5.0 6.0
3 1 7.0 8.0 9.0
4 2 10.0 11.0 12.0
ITEM: TIMESTEP
50
ITEM: NUMBER OF ATOMS
4
ITEM: BOX BOUNDS pp pp pp
0.0 20.0
0.0 20.0
0.0 20.0
ITEM: ATOMS id type x y z
1 1 1.5 2.5 3.5
2 2 4.5 5.5 6.5
3 1 7.5 8.5 9.5
4 2 10.5 11.5 12.5
";
        // 打乱列顺序 (z type x id y) 且每帧打乱行顺序
        let shuffled_dump = "\
ITEM: TIMESTEP
0
ITEM: NUMBER OF ATOMS
4
ITEM: BOX BOUNDS pp pp pp
0.0 20.0
0.0 20.0
0.0 20.0
ITEM: ATOMS z type x id y
9.0 1 7.0 3 8.0
3.0 1 1.0 1 2.0
12.0 2 10.0 4 11.0
6.0 2 4.0 2 5.0
ITEM: TIMESTEP
50
ITEM: NUMBER OF ATOMS
4
ITEM: BOX BOUNDS pp pp pp
0.0 20.0
0.0 20.0
0.0 20.0
ITEM: ATOMS y id z x type
11.5 4 12.5 10.5 2
5.5 2 6.5 4.5 2
2.5 1 3.5 1.5 1
8.5 3 9.5 7.5 1
";
        let mut t_ord = read_lammpstrj(ordered_dump).expect("ordered dump");
        let mut t_shuf = read_lammpstrj(shuffled_dump).expect("shuffled dump");
        assert_eq!(t_ord.frame_count(), 2);
        assert_eq!(t_shuf.frame_count(), 2);
        assert_eq!(t_shuf.atom_ids(), &[1, 2, 3, 4]);
        for fi in 0..2 {
            let f_o = t_ord.frame(fi).unwrap();
            let f_s = t_shuf.frame(fi).unwrap();
            assert_eq!(
                f_o.positions, f_s.positions,
                "shuffled frame {fi} must match ordered"
            );
        }

        // 2. 正例 B：LAMMPS 三斜盒 (xy xz yz) + 分数坐标 xs ys zs，与官方 LAMMPS 解析公式 oracle 核验
        // 设定真晶胞: xlo=0, xhi=10, ylo=0, yhi=8, zlo=0, zhi=6, xy=2.0, xz=1.0, yz=0.5
        // 则官方 bounding box:
        //   xlo_bound = 0 + min(0, 2, 1, 3) = 0.0, xhi_bound = 10 + max(0, 2, 1, 3) = 13.0
        //   ylo_bound = 0 + min(0, 0.5) = 0.0,     yhi_bound = 8 + max(0, 0.5) = 8.5
        //   zlo_bound = 0.0,                       zhi_bound = 6.0
        let triclinic_dump = "\
ITEM: TIMESTEP
100
ITEM: NUMBER OF ATOMS
3
ITEM: BOX BOUNDS xy xz yz pp pp pp
0.0 13.0 2.0
0.0 8.5 1.0
0.0 6.0 0.5
ITEM: ATOMS id type xs ys zs
3 2 0.5 0.5 0.5
1 1 0.0 0.0 0.0
2 1 0.25 0.5 0.0
";
        let mut t_tri = read_lammpstrj(triclinic_dump).expect("triclinic LAMMPS dump");
        let tri_f0 = t_tri.frame(0).unwrap();
        let tri_cell = tri_f0.cell.expect("triclinic UnitCell");
        // a = [10, 0, 0], b = [2, 8, 0], c = [1, 0.5, 6]
        assert!((tri_cell.a - 10.0).abs() < 1e-6);
        assert!((tri_cell.b - (2.0f64.hypot(8.0))).abs() < 1e-6);
        assert!((tri_cell.c - (1.0f64 + 0.25 + 36.0).sqrt()).abs() < 1e-6);
        let expected_gamma = (2.0 / 2.0f64.hypot(8.0)).acos().to_degrees();
        assert!((tri_cell.gamma - expected_gamma).abs() < 1e-5);
        // Atom ID 3 at (0.5, 0.5, 0.5) => [0.5*10 + 0.5*2 + 0.5*1, 0.5*8 + 0.5*0.5, 0.5*6] = [6.5, 4.25, 3.0]
        assert!((tri_f0.positions[2][0] - 6.5).abs() < 1e-5);
        assert!((tri_f0.positions[2][1] - 4.25).abs() < 1e-5);
        assert!((tri_f0.positions[2][2] - 3.0).abs() < 1e-5);

        // 3. 正例 C + 反例：LAMMPS type -> element 必须显式映射，绝不猜 type=1 为 H
        let mut partial_map = LammpsTypeMap::new();
        partial_map.insert_symbol(1, "C").unwrap();
        let unmapped_err = t_tri
            .resolve_elements(&partial_map)
            .expect_err("missing type 2 mapping must fail");
        assert!(unmapped_err.to_string().contains("type 2"));

        partial_map.insert_symbol(2, "O").unwrap();
        let elems = t_tri
            .resolve_elements(&partial_map)
            .expect("full type map succeeds");
        assert_eq!(elems.len(), 3);
        assert_eq!(elems[0].atomic_number(), 6); // ID 1 -> type 1 -> C
        assert_eq!(elems[2].atomic_number(), 8); // ID 3 -> type 2 -> O

        // 4. 正例 D：VASP XDATCAR 变晶胞 NPT + 非正交单斜晶胞 Direct 坐标投影与 oracle 一致
        let npt_xdatcar = "\
Monoclinic NPT XDATCAR
1.0
  5.0  0.0  0.0
  1.0  5.0  0.0
  0.0  0.0  6.0
Si O
1 1
Direct configuration=     1
  0.0  0.0  0.0
  0.5  0.5  0.5
Monoclinic NPT XDATCAR
1.0
  5.2  0.0  0.0
  1.2  5.0  0.0
  0.0  0.0  6.4
Si O
1 1
Direct configuration=     2
  0.0  0.0  0.0
  0.5  0.5  0.5
";
        let mut xdat = read_xdatcar(npt_xdatcar).expect("parse NPT non-orthogonal XDATCAR");
        assert_eq!(xdat.frame_count(), 2);
        assert_eq!(xdat.atom_count(), 2);
        assert_eq!(xdat.species(), &["Si", "O"]);

        let xf0 = xdat.frame(0).unwrap();
        // Frame 1 atom 1: 0.5*[5,0,0] + 0.5*[1,5,0] + 0.5*[0,0,6] = [3.0, 2.5, 3.0]
        assert!((xf0.positions[1][0] - 3.0).abs() < 1e-5);
        assert!((xf0.positions[1][1] - 2.5).abs() < 1e-5);
        assert!((xf0.positions[1][2] - 3.0).abs() < 1e-5);
        assert!((xf0.cell.unwrap().gamma - 90.0).abs() > 5.0);

        let xf1 = xdat.frame(1).unwrap();
        // Frame 2 atom 1: 0.5*[5.2,0,0] + 0.5*[1.2,5,0] + 0.5*[0,0,6.4] = [3.2, 2.5, 3.2]
        assert!((xf1.positions[1][0] - 3.2).abs() < 1e-5);
        assert!((xf1.positions[1][2] - 3.2).abs() < 1e-5);
        assert!((xf1.cell.unwrap().a - 5.2).abs() < 1e-5);

        // 5. 反例：缺 id 列、重复 id、跨帧 id 集变更
        let no_id_dump = ordered_dump.replace("id type x y z", "type x y z");
        assert!(read_lammpstrj(&no_id_dump).is_err());
        let dup_id_dump = ordered_dump.replace("2 2 4.0 5.0 6.0", "1 2 4.0 5.0 6.0");
        assert!(read_lammpstrj(&dup_id_dump).is_err());

        // 6. 真实 GPU 960x540 渲染三斜 LAMMPS 轨迹帧为 scene.png
        let mut mol = Molecule::new();
        mol.name = "LAMMPS Triclinic Trajectory Frame".to_string();
        mol.cell = Some(tri_cell);
        let ch = mol.chains.intern("A");
        let rs = mol.residues.intern(ch, 1, ' ', "LMP");
        for (i, (&pos, &el)) in tri_f0.positions.iter().zip(elems.iter()).enumerate() {
            let nm = mol.atom_names.intern(&format!("A{}", i + 1));
            mol.atoms
                .positions
                .extend_from_slice(&[pos[0] as f64, pos[1] as f64, pos[2] as f64]);
            mol.atoms.elements.push(el);
            mol.atoms.name_indices.push(nm);
            mol.atoms.residue_indices.push(rs);
            mol.atoms.chain_indices.push(ch);
        }
        let ctx = RenderContext::probe_headless().expect("GPU headless context");
        let gpu_scene =
            GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("upload LAMMPS frame");
        let mut renderer = SceneRenderer::new(&ctx);
        renderer.set_representation(RepresentationMode::BallStick);
        renderer
            .camera
            .fit_bounds(gpu_scene.bounds.0, gpu_scene.bounds.1);
        renderer.camera.orbit(0.45, 0.25);
        renderer.sync_camera_uniforms(&ctx.queue);
        let tex = renderer
            .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (960, 540), None)
            .expect("render P6-06 GPU scene");
        let out_png = std::env::temp_dir().join("molnova_p6_06_scene.png");
        save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 960, 540, &out_png)
            .expect("save molnova_p6_06_scene.png");
        assert!(out_png.exists());
    }
}
