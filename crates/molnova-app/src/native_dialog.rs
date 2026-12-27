//! Native Windows File Dialogs (zero-dependency Win32 comdlg32 FFI),
//! embedded window icon decoder, and built-in sample molecule loader.

use molnova_core::atom::{AtomId, ElementIndex};
use molnova_core::bond::{BondOrder, BondOrigin};
use molnova_core::molecule::Molecule;
use std::path::PathBuf;

/// Open a native file picker for supported molecular formats.
pub fn pick_open_molecular_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "Molecular Files (*.pdb;*.cif;*.mmcif;*.gro;*.xyz;*.mol;*.sdf;*.mol2;*.pqr;*.poscar;*.cube;*.dx)\0*.pdb;*.ent;*.cif;*.mmcif;*.mcif;*.gro;*.xyz;*.extxyz;*.mol;*.sdf;*.mol2;*.pqr;*.poscar;*.contcar;*.vasp;*.cube;*.cub;*.dx;*.mproj\0PDB / mmCIF / GRO (*.pdb;*.cif;*.mmcif;*.gro)\0*.pdb;*.ent;*.cif;*.mmcif;*.gro\0XYZ / MOL / SDF / MOL2\0*.xyz;*.extxyz;*.mol;*.sdf;*.mol2\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(false, "Open Molecular File - MolNova", filter, None)
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(false, "Open Molecular File - MolNova", None)
    }
}

/// Open a native save dialog with custom title, filter label, and default extension.
pub fn pick_save_file_with_ext(title: &str, filter_label: &str, ext: &str) -> Option<PathBuf> {
    let clean_ext = ext.trim_start_matches('.');
    #[cfg(target_os = "windows")]
    {
        let filter = format!("{filter_label} (*.{clean_ext})\0*.{clean_ext}\0All Files (*.*)\0*.*\0\0");
        win32_file_dialog(true, title, &filter, Some(clean_ext))
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = filter_label;
        unix_file_dialog(true, title, Some(clean_ext))
    }
}

/// Open a native save dialog for exporting PNG images.
pub fn pick_save_png_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "PNG Image (*.png)\0*.png\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(true, "Export PNG Image - MolNova", filter, Some("png"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(true, "Export PNG Image - MolNova", Some("png"))
    }
}

/// Open a native save dialog for saving `.mproj` projects.
pub fn pick_save_project_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "MolNova Project (*.mproj)\0*.mproj\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(true, "Save MolNova Project", filter, Some("mproj"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(true, "Save MolNova Project", Some("mproj"))
    }
}

/// Open a native file picker for MD trajectory files (.xtc / multi-frame .gro).
pub fn pick_open_trajectory_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "MD Trajectory (*.xtc;*.dmtj;*.gro;*.trr;*.dcd)\0*.xtc;*.dmtj;*.gro;*.trr;*.dcd\0DynaMol / GROMACS (*.dmtj;*.xtc)\0*.dmtj;*.xtc\0Multi-frame GRO (*.gro)\0*.gro\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(false, "Open MD Trajectory - MolNova", filter, None)
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(false, "Open MD Trajectory - MolNova", None)
    }
}

/// Open a native file picker for GROMACS `.xvg` curve files.
pub fn pick_open_xvg_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "GROMACS XVG Curve (*.xvg)\0*.xvg\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(false, "Open GROMACS XVG Curve - MolNova", filter, None)
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(false, "Open GROMACS XVG Curve - MolNova", None)
    }
}

/// Open a native save dialog for exporting extracted Dimer/Cluster (.xyz / .pdb / .gjf).
pub fn pick_save_structure_file(default_ext: &str) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = match default_ext {
            "gjf" => "Gaussian 16 Input (*.gjf)\0*.gjf\0XYZ Coordinates (*.xyz)\0*.xyz\0PDB Structure (*.pdb)\0*.pdb\0All Files (*.*)\0*.*\0\0",
            "pdb" => "PDB Structure (*.pdb)\0*.pdb\0XYZ Coordinates (*.xyz)\0*.xyz\0Gaussian 16 Input (*.gjf)\0*.gjf\0All Files (*.*)\0*.*\0\0",
            _ => "XYZ Coordinates (*.xyz)\0*.xyz\0PDB Structure (*.pdb)\0*.pdb\0Gaussian 16 Input (*.gjf)\0*.gjf\0All Files (*.*)\0*.*\0\0",
        };
        win32_file_dialog(true, "Export Dimer / Cluster - MolNova", filter, Some(default_ext))
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(true, "Export Dimer / Cluster - MolNova", Some(default_ext))
    }
}

/// Open a native save dialog for exporting scientific CSV curves (RMSD / RMSF / RDF / XVG).
pub fn pick_save_csv_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "CSV Table (*.csv)\0*.csv\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(true, "Export CSV Data - MolNova", filter, Some("csv"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(true, "Export CSV Data - MolNova", Some("csv"))
    }
}

/// Open a native file picker for importing any custom local font (.ttf / .otf / .ttc).
pub fn pick_open_font_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "Font Files (*.ttf;*.ttc;*.otf)\0*.ttf;*.ttc;*.otf\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(false, "Choose Custom UI Font - MolNova", filter, None)
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(false, "Choose Custom UI Font - MolNova", None)
    }
}

/// Open a native file picker for Gaussian CUBE (.cub / .cube) volumetric grids.
pub fn pick_open_cube_file(title: &str) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "Gaussian Cube (*.cub;*.cube)\0*.cub;*.cube\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(false, title, filter, None)
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(false, title, None)
    }
}

/// Open a native file picker for Multiwfn wavefunction files (.fch / .fchk / .wfn / .molden).
pub fn pick_open_wfn_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "Wavefunction (*.fch;*.fchk;*.wfn;*.wfx;*.molden;*.mwfn)\0*.fch;*.fchk;*.wfn;*.wfx;*.molden;*.mwfn\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(false, "Select Wavefunction for Multiwfn - MolNova", filter, None)
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(false, "Select Wavefunction for Multiwfn - MolNova", None)
    }
}

/// Open a native file picker for locating local Multiwfn executable.
pub fn pick_open_exe_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "Executable (*.exe)\0*.exe\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(false, "Locate Multiwfn Executable - MolNova", filter, None)
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(false, "Locate Multiwfn Executable - MolNova", None)
    }
}

/// Open a native file picker for VMD / Tcl visualization scripts (.tcl / .vmd).
pub fn pick_open_tcl_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "VMD / Tcl Script (*.tcl;*.vmd)\0*.tcl;*.vmd\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(false, "Import & Run VMD-Tcl Script - MolNova", filter, None)
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(false, "Import & Run VMD-Tcl Script - MolNova", None)
    }
}

/// Open a native save dialog for vector publication SVG charts.
pub fn pick_save_svg_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "SVG Vector Figure (*.svg)\0*.svg\0All Files (*.*)\0*.*\0\0";
        win32_file_dialog(true, "Export Publication SVG Figure - MolNova", filter, Some("svg"))
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(true, "Export Publication SVG Figure - MolNova", Some("svg"))
    }
}

/// Pick target anchor path whose parent/stem creates a `<stem>_g16_coupling` output folder.
pub fn pick_save_gjf_bundle_anchor() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let filter = "Gaussian 16 Coupling Bundle Folder (Name prefix)\0*.*\0\0";
        win32_file_dialog(
            true,
            "Choose Folder & Prefix for Batch Gaussian 16 3-SP Jobs",
            filter,
            None,
        )
    }
    #[cfg(not(target_os = "windows"))]
    {
        unix_file_dialog(
            true,
            "Choose Folder & Prefix for Batch Gaussian 16 3-SP Jobs",
            None,
        )
    }
}

#[cfg(target_os = "windows")]
fn win32_file_dialog(
    is_save: bool,
    title: &str,
    filter: &str,
    default_ext: Option<&str>,
) -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::ptr;

    #[repr(C)]
    struct OpenFileNameW {
        l_struct_size: u32,
        hwnd_owner: *mut core::ffi::c_void,
        h_instance: *mut core::ffi::c_void,
        lpstr_filter: *const u16,
        lpstr_custom_filter: *mut u16,
        n_max_cust_filter: u32,
        n_filter_index: u32,
        lpstr_file: *mut u16,
        n_max_file: u32,
        lpstr_file_title: *mut u16,
        n_max_file_title: u32,
        lpstr_initial_dir: *const u16,
        lpstr_title: *const u16,
        flags: u32,
        n_file_offset: u16,
        n_file_extension: u16,
        lpstr_def_ext: *const u16,
        l_cust_data: isize,
        lpfn_hook: *const core::ffi::c_void,
        lp_template_name: *const u16,
        pv_reserved: *mut core::ffi::c_void,
        dw_reserved: u32,
        flags_ex: u32,
    }

    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn GetOpenFileNameW(lpofn: *mut OpenFileNameW) -> i32;
        fn GetSaveFileNameW(lpofn: *mut OpenFileNameW) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetForegroundWindow() -> *mut core::ffi::c_void;
    }

    const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;
    const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
    const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
    const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
    const OFN_EXPLORER: u32 = 0x0008_0000;

    let filter_w: Vec<u16> = filter.encode_utf16().collect();
    let title_w: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let def_ext_w: Option<Vec<u16>> =
        default_ext.map(|ext| ext.encode_utf16().chain(std::iter::once(0)).collect());
    let mut file_buf = vec![0u16; 32768];

    let flags = if is_save {
        OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT
    } else {
        OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST
    };

    let owner = unsafe { GetForegroundWindow() };

    let mut ofn = OpenFileNameW {
        l_struct_size: std::mem::size_of::<OpenFileNameW>() as u32,
        hwnd_owner: owner,
        h_instance: ptr::null_mut(),
        lpstr_filter: filter_w.as_ptr(),
        lpstr_custom_filter: ptr::null_mut(),
        n_max_cust_filter: 0,
        n_filter_index: 1,
        lpstr_file: file_buf.as_mut_ptr(),
        n_max_file: file_buf.len() as u32,
        lpstr_file_title: ptr::null_mut(),
        n_max_file_title: 0,
        lpstr_initial_dir: ptr::null(),
        lpstr_title: title_w.as_ptr(),
        flags,
        n_file_offset: 0,
        n_file_extension: 0,
        lpstr_def_ext: def_ext_w.as_ref().map_or(ptr::null(), |v| v.as_ptr()),
        l_cust_data: 0,
        lpfn_hook: ptr::null(),
        lp_template_name: ptr::null(),
        pv_reserved: ptr::null_mut(),
        dw_reserved: 0,
        flags_ex: 0,
    };

    let ok = unsafe {
        if is_save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if ok == 0 {
        return None;
    }

    let end = file_buf.iter().position(|&c| c == 0).unwrap_or(0);
    if end == 0 {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(&file_buf[..end])))
}

/// Zero-dependency native file dialog fallback for macOS (`osascript`) and Linux (`zenity` / `kdialog`).
#[cfg(not(target_os = "windows"))]
fn unix_file_dialog(is_save: bool, title: &str, default_ext: Option<&str>) -> Option<PathBuf> {
    use std::process::Command;

    let safe_title = title.replace(['"', '\\', '\r', '\n', '\0'], " ");

    #[cfg(target_os = "macos")]
    {
        let script = if is_save {
            let def_name = default_ext
                .map(|e| format!("output.{e}"))
                .unwrap_or_else(|| "output".to_string());
            format!(
                "POSIX path of (choose file name with prompt \"{safe_title}\" default name \"{def_name}\")"
            )
        } else {
            format!("POSIX path of (choose file with prompt \"{safe_title}\")")
        };
        let out = Command::new("osascript").args(["-e", &script]).output().ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return if s.is_empty() { None } else { Some(PathBuf::from(s)) };
    }

    #[cfg(not(target_os = "macos"))]
    {
        let mut zenity_args = vec!["--file-selection".to_string(), format!("--title={safe_title}")];
        if is_save {
            zenity_args.push("--save".to_string());
            zenity_args.push("--confirm-overwrite".to_string());
            if let Some(ext) = default_ext {
                zenity_args.push(format!("--filename=output.{ext}"));
            }
        }
        if let Ok(out) = Command::new("zenity").args(&zenity_args).output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(PathBuf::from(s));
                }
            } else {
                return None;
            }
        }

        let mode = if is_save { "--getsavefilename" } else { "--getopenfilename" };
        if let Ok(out) = Command::new("kdialog")
            .args([mode, ".", "--title", &safe_title])
            .output()
            && out.status.success()
        {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
        let _ = default_ext;
        None
    }
}

/// Build a built-in realistic 3D Caffeine (C8H10N4O2) molecule for instant onboarding.
pub fn build_sample_caffeine() -> Molecule {
    let mut mol = Molecule::new();
    mol.name = "Caffeine (C8H10N4O2 Sample)".to_string();

    // Realistic 3D coordinates (Angstrom) for Caffeine
    let atoms: &[(&str, u8, [f64; 3])] = &[
        ("N1", 7, [-1.340, 0.256, 0.000]),
        ("C2", 6, [-0.576, 1.404, 0.000]),
        ("N3", 7, [0.805, 1.249, 0.000]),
        ("C4", 6, [1.335, -0.025, 0.000]),
        ("C5", 6, [0.562, -1.168, 0.000]),
        ("C6", 6, [-0.858, -1.073, 0.000]),
        ("N7", 7, [1.430, -2.248, 0.000]),
        ("C8", 6, [2.671, -1.737, 0.000]),
        ("N9", 7, [2.660, -0.391, 0.000]),
        ("O2", 8, [-1.097, 2.517, 0.000]),
        ("O6", 8, [-1.622, -2.037, 0.000]),
        ("C10", 6, [-2.796, 0.371, 0.000]),
        ("C11", 6, [1.653, 2.444, 0.000]),
        ("C12", 6, [1.076, -3.662, 0.000]),
        ("H8", 1, [3.597, -2.299, 0.000]),
        ("H10A", 1, [-3.128, 0.905, 0.892]),
        ("H10B", 1, [-3.128, 0.905, -0.892]),
        ("H10C", 1, [-3.229, -0.630, 0.000]),
        ("H11A", 1, [1.448, 3.046, 0.891]),
        ("H11B", 1, [1.448, 3.046, -0.891]),
        ("H11C", 1, [2.707, 2.164, 0.000]),
        ("H12A", 1, [0.506, -3.930, 0.892]),
        ("H12B", 1, [0.506, -3.930, -0.892]),
        ("H12C", 1, [1.995, -4.252, 0.000]),
    ];

    mol.atoms.positions.reserve(atoms.len() * 3);
    mol.atoms.elements.reserve(atoms.len());
    mol.atoms.name_indices.reserve(atoms.len());
    mol.atoms.residue_indices.reserve(atoms.len());
    mol.atoms.chain_indices.reserve(atoms.len());

    let chain_idx = mol.chains.intern("A");
    let res_idx = mol.residues.intern(chain_idx, 1, ' ', "CAF");

    for (idx, (name, z, pos)) in atoms.iter().enumerate() {
        mol.atoms.positions.extend_from_slice(pos);
        mol.atoms.elements.push(ElementIndex(*z));
        let name_idx = mol.atom_names.intern(name);
        mol.atoms.name_indices.push(name_idx);
        mol.atoms.residue_indices.push(res_idx);
        mol.atoms.chain_indices.push(chain_idx);
        let serial_str = format!("{:>5}", idx + 1);
        let mut raw = [b' '; 5];
        for (dst, src) in raw.iter_mut().zip(serial_str.as_bytes().iter()) {
            *dst = *src;
        }
        mol.source_serials.push(raw);
    }

    let words = atoms.len().div_ceil(64);
    mol.atoms.selected = vec![0u64; words];
    mol.atoms.hidden = vec![0u64; words];

    let bonds: &[(u32, u32, BondOrder)] = &[
        (0, 1, BondOrder::Single),
        (1, 2, BondOrder::Single),
        (2, 3, BondOrder::Single),
        (3, 4, BondOrder::Double),
        (4, 5, BondOrder::Single),
        (5, 0, BondOrder::Single),
        (4, 6, BondOrder::Single),
        (6, 7, BondOrder::Single),
        (7, 8, BondOrder::Double),
        (8, 3, BondOrder::Single),
        (1, 9, BondOrder::Double),
        (5, 10, BondOrder::Double),
        (0, 11, BondOrder::Single),
        (2, 12, BondOrder::Single),
        (6, 13, BondOrder::Single),
        (7, 14, BondOrder::Single),
        (11, 15, BondOrder::Single),
        (11, 16, BondOrder::Single),
        (11, 17, BondOrder::Single),
        (12, 18, BondOrder::Single),
        (12, 19, BondOrder::Single),
        (12, 20, BondOrder::Single),
        (13, 21, BondOrder::Single),
        (13, 22, BondOrder::Single),
        (13, 23, BondOrder::Single),
    ];

    for &(a, b, order) in bonds {
        mol.bonds.atom_a.push(AtomId(a));
        mol.bonds.atom_b.push(AtomId(b));
        mol.bonds.order.push(order);
        mol.bonds.origin.push(BondOrigin::SourceUnambiguous);
    }

    mol
}

/// Build a crisp 32x32 RGBA MolNova molecular icon for the desktop window titlebar & taskbar.
pub fn load_embedded_window_icon() -> Option<winit::window::Icon> {
    let w = 32u32;
    let h = 32u32;
    let mut rgba = vec![0u8; (w * h * 4) as usize];

    let atoms: &[(f32, f32, f32, [u8; 3])] = &[
        (16.0, 15.5, 5.2, [56, 189, 248]),  // Center cyan atom
        (8.5, 9.5, 3.6, [244, 114, 182]),   // Top-left pink atom
        (24.0, 10.0, 3.6, [74, 222, 128]),  // Top-right green atom
        (16.0, 25.0, 3.8, [250, 204, 21]),  // Bottom gold atom
    ];
    type BondSeg = ((f32, f32), (f32, f32));
    let bonds: &[BondSeg] = &[
        ((16.0, 15.5), (8.5, 9.5)),
        ((16.0, 15.5), (24.0, 10.0)),
        ((16.0, 15.5), (16.0, 25.0)),
    ];

    let dist_seg = |px: f32, py: f32, a: (f32, f32), b: (f32, f32)| -> f32 {
        let vx = b.0 - a.0;
        let vy = b.1 - a.1;
        let len2 = vx * vx + vy * vy;
        let t = if len2 > 1e-6 {
            (((px - a.0) * vx + (py - a.1) * vy) / len2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let dx = px - (a.0 + t * vx);
        let dy = py - (a.1 + t * vy);
        (dx * dx + dy * dy).sqrt()
    };

    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            // Rounded square dark navy tile
            let dx = (fx - 16.0).abs() - 11.0;
            let dy = (fy - 16.0).abs() - 11.0;
            let corner_d = (dx.max(0.0).hypot(dy.max(0.0))) + dx.max(dy).min(0.0) - 4.0;
            let idx = ((y * w + x) * 4) as usize;
            if corner_d > 0.5 {
                continue;
            }
            let alpha = ((0.5 - corner_d).clamp(0.0, 1.0) * 255.0) as u8;
            let mut rgb = [18u8, 28u8, 48u8];

            for &(a, b) in bonds {
                if dist_seg(fx, fy, a, b) <= 1.35 {
                    rgb = [148, 178, 212];
                }
            }
            for &(ax, ay, ar, col) in atoms {
                let d = (fx - ax).hypot(fy - ay);
                if d <= ar {
                    let shade = (1.0 - (d / ar) * 0.45).clamp(0.4, 1.0);
                    rgb = [
                        (col[0] as f32 * shade).min(255.0) as u8,
                        (col[1] as f32 * shade).min(255.0) as u8,
                        (col[2] as f32 * shade).min(255.0) as u8,
                    ];
                }
            }
            rgba[idx] = rgb[0];
            rgba[idx + 1] = rgb[1];
            rgba[idx + 2] = rgb[2];
            rgba[idx + 3] = alpha;
        }
    }

    winit::window::Icon::from_rgba(rgba, w, h).ok()
}
