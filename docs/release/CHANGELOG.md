# Changelog — MolNova v4.2

## `v4.2.1` (2026-12-07 — UI Flexibility, Unified Export Center & Multi-Registry Release)
- **Performance & Rendering**: Fixed 321k-atom O(N) 3D spatial-hash bond completion (`< 25 ms`), eliminated idle per-frame CPU re-uploads, fixed Win32 startup white flash, and canonicalized Packmol residue grouping (`DON`+`DO`, `ACC`+`AC`).
- **6-Tab Scientific Analysis Studio**: Added OSC conjugated-core PCA/Herman $S$/dimer scanning/3D domain percolation + batch G16 export, $R_g(t)$/MSD(t)/$\rho(z)$/RDF $g(r)$/H-bond/X-bond/chalcogen detection, Multiwfn Module-12 ESP statistics & interactive 2D RDG scatter brushing.
- **UI/UX Overhaul & Unconfined Windows**: Full 118-element periodic table color studio with movable horizontal & vertical splitters, 8 UI themes + 6 font schemes, VMD-Tcl console, responsive scroll-safe sidebars, **Unified 16-Format Export Center** (`PNG`/`300-600 DPI TIFF`/`SVG`/`PDB`/`GRO`/`XYZ`/`MOL`/`GJF`/`ORCA`/`OBJ`/`STL`/`CSV`/`JSON`/`LaTeX`/`Markdown`/`.tcl`), and **Transparent White-Box Workflow Recipes**.
- **Cross-Platform CI & Markets**: Added `crates.io` distribution (`molnova` + workspace crates) alongside GitHub Releases (`Setup.exe` + `MolNova-portable.zip`), PyPI, and npm; CI covers `ubuntu-latest` (Mesa Lavapipe Vulkan) and `windows-latest` (WARP).

## `v4.2.0-rc.1` (Release Candidate Freeze — `P8-09`)

### Highlights & Core Capabilities
- **Pure Native Rust Desktop Architecture**: `wgpu 30` (Vulkan/DX12) + `egui 0.37` + `winit 0.30` single-window dual-pass compositor (`10.33 MB` native Release exe, `4.47 MB` clean portable zip, `1.09 s` median cold startup, zero Python/Conda runtime).
- **Large-Scale Streaming & Rendering (`P2`, `P4`)**: Ray-casting sphere & cylinder impostors, GPU picking, AutoLOD with 15% hysteresis, `.mnov` streaming tiled cache with per-tile CRC32 & `< 2 GiB` Windows Private Bytes for 10M/100M scenes.
- **Full Molecular, Trajectory & Volumetric Compatibility (`P1`, `P5`, `P6`)**:
  - Structure formats: PDB (Hybrid-36), GRO, XYZ/ExtXYZ, MOL/SDF (V2000/V3000), MOL2, PQR, PSF (topology-only guard), VASP POSCAR/CONTCAR.
  - Trajectories: GROMACS XTC/TRR (verified against `MDAnalysis`/`libmdaxdr` oracle), CHARMM/NAMD DCD, LAMMPS Dump, VASP XDATCAR.
  - Volumetric grids & GPU rendering: Gaussian CUBE, OpenDX, CCP4/MRC, DelPhi PHI, XCrySDen XSF/AXSF, bounded-chunk Marching Cubes isosurface, 2D orthogonal slices with picking isolation.
- **Scientific Analysis (`P5`, `P7-07`)**: Right-handed Kabsch alignment, RMSD, $O(\text{atoms})$ streaming Welford RMSF, PBC minimum-image geometry, OSC donor/acceptor explicit rule mapping, phase metrics with cross-PBC contact wrapping, π–π stacking & endgroup spatial grids, GROMACS XVG & Excel UTF-8 BOM CSV export.
- **Desktop UX, Selection DSL & Sandboxed Macros (`P3`, `P6-10`, `P6-11`, `P8-04`, `P8-07`)**: Default `zh-CN` UI with `en-US` toggle, system CJK font fallback (zero bundled unlicensed fonts), 64-bit bitset Selection DSL, `molnova.macro.v1` whitelisted console, offline zero-telemetry `AboutPanel`, atomic `.mproj` save with `.mproj.bak` power-loss recovery.

### Critical Bugs Found & Fixed During Verification
- Fixed GROMACS TRR real XDR `slen + xdr_string` version header parsing (`P6-05`).
- Fixed CHARMM DCD `icntrl` layout (`DELTA`/`has_unit_cell`/`CHARMM version`) and strict Fortran footer checks (`P6-05`).
- Fixed Marching Cubes gradient normal coordinate transform to fractional grid space (`P6-09`).
- Eliminated adversarial 128 GB `Vec::with_capacity` OOM DoS vulnerabilities across `psf`, `xyz`, `vasp`, `lammps`, `xdatcar`, and `cube` parsers (`P7-02`).
- Hardened `.mproj` save against power-loss window via `.mproj.bak` rotation & Windows `\\?\` canonical path stripping (`P7-05`).
- Fixed cross-PBC donor/acceptor spatial-hash neighbor cell wrapping in `phase_metrics_with_pbc` (`P7-07`).

### Unsupported Variants & External Prerequisites
- **Windows 11 / Intel / AMD / WARP-only hosts**: `BLOCKED_EXTERNAL` (verified on physical Windows 10 22H2 + NVIDIA GeForce RTX 5060 Ti).
- **Compiled Inno Setup `Setup.exe`**: `BLOCKED_TOOL` (`ISCC.exe` absent on host; `packaging/installer.iss` verified & `dist/MolNova-portable.zip` ready).
- **Code Signing**: Unsigned native build; verify via `SHA256SUMS.txt`.
- **Scientific & Scale Disclaimers**: Secondary structure heuristic (`is_dssp=false`), OSC contact area proxy (`is_heuristic_proxy=true`), and 100M streaming proxy LOD (`< 2 GiB` RAM, not full-precision 100M per-atom rendering) are explicitly labeled in UI and outputs.
