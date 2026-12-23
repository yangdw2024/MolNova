# Changelog

All notable changes to **MolNova** are documented in this file.

## [v4.3.1]

- **CLI Fail-Closed Hotfix**: Unified headless `parse_cube_summary` with `molnova_io::guard::read_text_file_bounded` + `molnova_compat::cube::parse_cube`, rejecting non-finite (`NaN` / `Inf`) Gaussian Cube voxels with non-zero exit code instead of silently skipping them.
- **Verifiable Scientific Validation Suite (`tests/scientific_validation/`)**: Added stdlib-only CI-integrated scientific validation matrix covering golden PDB/GRO/Hybrid-36/protein fixtures, 4-frame XTC trajectory seeking, CJK+spaces paths, 11 negative red-team/security guards, full 11-point SemVer sync check, and optional live GROMACS built-in solvent box cross-checks (`spc216.gro`, `tip4p.gro`, `tip5p.gro`).

## [v4.3.0]

- **Stability & Safety (P0/P1)**:
  - Disabled ANSI escape codes on Windows console logs (`.with_ansi(!cfg!(windows))`).
  - Added Win32 `GetForegroundWindow()` parent binding for Windows file dialogs and zero-dependency `osascript` / `zenity` / `kdialog` fallbacks on macOS and Linux.
  - Rebuilt Multiwfn integration as an asynchronous, isolated per-run temp sandbox with `Multiwfnpath` + sibling `settings.ini` propagation, RAII `ActiveProcessGuard` cleanup, executable filename whitelist, temp-dir execution block, and 2026+ banner version warning.
  - Unified `reset_per_molecule_state()` and generation-keyed GPU/explorer/IMD/sandbox cache invalidation across every molecule switch path.
  - Fixed IMD & Toy Relaxation Sandbox frame polling accidentally nested inside the click-pick block in `lib.rs`.
  - Added zero-dependency multi-encoding decoder (`UTF-16LE/BE BOM → UTF-8 BOM → UTF-8 → GBK`) and bounded file reader with 128 KiB head probing and OS memory headroom guard (`max(2 GiB, 20% available RAM)`).
  - Enforced `UnitCell` non-singularity (`|det(lattice)| > 1e-8`) on both PDB `CRYST1` and GRO box constructors.
  - Eliminated all production `.unwrap()` calls across all 6 core crates (`TOTAL = 0`).
- **Rendering, 2D Plots & Offline 3D Export (P2)**:
  - Upgraded `VolumeRenderPipeline` to true 2-Pass depth-prepass translucent isosurfaces (prevents back-face bleed and double-layer striping).
  - Decoupled 2D publication SVG export (`PlotExportTheme`: `AcsBold`, `NatureMinimal`, `TransparentInk`, `DarkSlide`), Okabe-Ito colorblind-safe palette, paired X/Y axis inversion, signed negative-Y preservation, and `<clipPath>` bounds.
  - Added self-contained, zero-external-URL, strict-CSP, `textContent`-only XSS-safe offline interactive 3D HTML export.
- **Persistence & Modularity (P3)**:
  - Extended `Preferences` (`preferences.json`) with backward-compatible appearance & layout persistence loaded on startup and atomically saved on close.
  - Extracted `explorer_hud.rs` from `explorer.rs` and `volumetric_analysis.rs` from `advanced_analysis.rs`.
- **Cross-Platform Release Automation & Validation (P4/P5)**:
  - Added `.github/workflows/release.yml` for 4-target prebuilt binaries (`windows-x86_64`, `linux-x86_64`, `macos-arm64`, `macos-x86_64`) + `SHA256SUMS.txt`.
  - Upgraded PyPI and npm thin launchers for 4-platform auto-download, dynamic `SHA256SUMS.txt` verification, `--self-test`, and Gatekeeper guidance.
  - Added `scripts/verify_version_sync.py` and `docs/VALIDATION.md`.

## [v4.2.1]

- Initial / latest documented release of **MolNova**: High-performance native Rust (wgpu + egui + WGSL) molecular, trajectory, and volumetric desktop visualizer.
- Deployed interactive project portal at https://yangdw2024.github.io/MolNova/
- Standardized CI verification, redlines audit compliance, and OSS governance files.
