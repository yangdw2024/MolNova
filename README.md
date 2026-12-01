# MolNova

**High-performance native Rust (`wgpu` + `egui` + WGSL) molecular, trajectory, and volumetric desktop visualizer.**

[![CI](https://github.com/yangdw2024/MolNova/actions/workflows/ci.yml/badge.svg)](https://github.com/yangdw2024/MolNova/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/yangdw2024/MolNova)](https://github.com/yangdw2024/MolNova/releases)
[![PyPI](https://img.shields.io/pypi/v/molnova)](https://pypi.org/project/molnova/)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](./LICENSE)

> **Role in the Computational Chemistry Ecosystem:** MolNova is the **pure native GPU molecular & volumetric visualization core** (zero Python/Conda/Electron runtime required). It complements — rather than replaces — [MolForge](https://github.com/yangdw2024/MolForge) (2D/3D structure preparation & QC orchestration workbench), [WaveCraft](https://github.com/yangdw2024/WaveCraft) (Multiwfn wavefunction analysis workbench), [CalChem](https://github.com/yangdw2024/CalChem) (native Rust/CUDA quantum chemistry solver), and [GROMACS-GUI](https://github.com/yangdw2024/GROMACS-GUI) (MD workflow suite).

![MolNova Native wgpu + egui Dark UI](evidence/ui/1920x1080_dpi100_en_dark.png)

---

## Core Capabilities

- **Pure Native GPU Rendering (`wgpu` 30 + WGSL + `egui` 0.37)**: Ray-cast sphere impostors with adaptive `AutoLOD` (15% hysteresis), GPU depth-buffer picking, and bounded-memory `StreamingProxyLOD` for `.mnov` out-of-core datasets.
- **Broad Format Support** (see [`docs/qa/format_compat_matrix.md`](docs/qa/format_compat_matrix.md)):
  - **Structures & Topologies**: `PDB` (including Hybrid-36 >99,999 serials), `GRO` (nm→Å + triclinic cells), `PQR`, `PSF`, `XYZ` / Extended XYZ, `MDL MOL/SDF` (V2000/V3000), `Tripos MOL2`, `VASP POSCAR/CONTCAR`.
  - **MD Trajectories**: `XTC`, `TRR`, `DCD`, `LAMMPS Dump`, `VASP XDATCAR`, concatenated `.gro` with Kabsch RMSD and streaming Welford RMSF.
  - **Volumetric Scalar Fields**: `Gaussian CUBE`, `OpenDX (APBS)`, `CCP4/MRC`, `DelPhi PHI`, `XCrySDen XSF/AXSF` with Marching Cubes isosurfaces and orthogonal 2D slices.
- **Fast Selection DSL & Precision Measurements**: 64-bit bitmap parallel filtering (`elem C`, `name CA and resname ALA`, `within 5.0 of resname Y6`), `f64` cold-store distances/angles/dihedrals with optional PBC minimum-image convention.
- **Organic Solar Cell (OSC) Analysis**: Explicit user-defined donor/acceptor labeling, voxel-based domain size & PBC contact interface proxy (`is_heuristic_proxy = true`), $\pi\text{--}\pi$ stacking / end-group orientation with full parameter provenance, and XVG/CSV export.
- **Headless CLI Mode**: Scriptable diagnostics and off-screen batch screenshots (`MolNova.exe --open sample.pdb --screenshot scene.png --width 1280 --height 720`).

---

## Workspace Architecture

MolNova is structured as a 7-crate Rust 2024 workspace:

| Crate | Responsibility |
| :--- | :--- |
| `crates/molnova-core` | Atom/residue/element models, 64-bit selection bitmaps, `f64` measurements, SHA-256 verification |
| `crates/molnova-io` | High-speed fixed-column and streaming parsers (PDB Hybrid-36, GRO, `.mnov` out-of-core format) |
| `crates/molnova-compat` | Extended format parsers (`MOL/SDF`, `MOL2`, `PQR`, `PSF`, `POSCAR`, `TRR`, `DCD`, `LAMMPS`, `MRC`, `PHI`, `XSF`) |
| `crates/molnova-science` | MD trajectory random-access indexing (`XTC`/`.gro`), Kabsch RMSD/RMSF, secondary structure, OSC phase & stacking analysis |
| `crates/molnova-render` | `wgpu` + WGSL pipelines, ray-cast impostors, `AutoLOD`, `StreamingProxyLOD`, volumetric Marching Cubes & 2D slices |
| `crates/molnova-app` | Desktop application shell (`egui` + `winit`), bilingual UI (`en-US` / `zh-CN`), headless CLI entry point (`molnova`) |
| `crates/molnova-bench` | Off-screen GPU benchmark runner (`mnbench`) producing raw CSV/JSON performance ledgers |

---

## Installation & Quick Start

### 1. Prebuilt Windows x64 Binary (Recommended)

Download `MolNova-portable.zip` or the Windows installer from [GitHub Releases](https://github.com/yangdw2024/MolNova/releases) and verify `SHA256SUMS.txt`.

> **Note:** Release binaries are currently **unsigned** Windows x64 (`x86_64-pc-windows-msvc`) builds. Always verify the SHA-256 checksum before launching.

### 2. CLI Launcher Wrappers (PyPI / npm)

```bash
# Python wrapper (downloads & verifies the matching GitHub Release binary)
pip install molnova
molnova --help

# npm wrapper
npx molnova --help
```

### 3. Build & Test from Source

Requires Rust toolchain pinned in [`rust-toolchain.toml`](rust-toolchain.toml) (`1.99.1`):

```bash
# Run core/IO/science/format unit tests (no discrete GPU required)
cargo test -p molnova-core -p molnova-io -p molnova-science -p molnova-compat --lib --locked

# Build release binary
cargo build --release --locked -p molnova-app
```

> **Versioning note:** Workspace Cargo manifests keep `version = "4.0.0"` to preserve the frozen `Cargo.lock` SHA-256 release gate (`tests/e2e/final_delivery.rs`), while the product release line is `v4.2.0` (`[workspace.metadata.molnova].semver = "4.2.0"`).

---

## Measured Benchmarks & Honest Scope

All figures below come directly from [`docs/qa/final_benchmarks.md`](docs/qa/final_benchmarks.md) (`cargo test -p molnova-bench --lib verify_p7_06`), measured on a single verified Windows 10 x64 testbed (AMD Ryzen 7 9700X, 15.1 GB RAM, NVIDIA GeForce RTX 5060 Ti, Vulkan, 1920×1080):

| Scene | Total Atoms | Active Visible Instances | LOD Policy | p50 (fps) | p95 (fps) | Status |
| :--- | ---: | ---: | :--- | ---: | ---: | :--- |
| `320k_all_atom_lattice` | 320,000 | 320,000 | `AutoLOD` (15% hysteresis) | 1297.19 | 1143.90 | PASS |
| `10M_streaming_proxy` | 10,000,000 | 250,000 | `StreamingProxyLOD` (`<2 GiB` RAM) | 1567.15 | 1454.55 | PASS |
| `100M_streaming_proxy` | 100,000,000 | 250,000 | `StreamingProxyLOD` (`<2 GiB` RAM) | 1542.97 | 1507.84 | PASS |
| Win11 / Intel Iris Xe / AMD GPU | 320,000 | — | — | N/A | N/A | `BLOCKED_EXTERNAL` (untested) |

**Important Clarifications:**
- **10M / 100M atom mode** uses out-of-core `.mnov` streaming with a bounded proxy instance budget (250k visible instances, `< 2 GiB` RAM) rather than drawing 100M full-precision spheres simultaneously; exact measurements read back lossless `f64` coordinates on demand.
- **Platform verification**: Currently verified on Windows 10 22H2 + NVIDIA Vulkan. Windows 11, Intel/AMD GPUs, macOS, and Linux require independent external machine verification (tracked in [`docs/qa/windows_matrix.md`](docs/qa/windows_matrix.md)).

---

## Documentation

- [User Guide (中文用户手册)](docs/release/USER_GUIDE.md)
- [Format Compatibility Matrix](docs/qa/format_compat_matrix.md)
- [Science Validation Report](docs/qa/science_validation.md)
- [Final Benchmarks](docs/qa/final_benchmarks.md)
- [Changelog](docs/release/CHANGELOG.md)
- [Third-Party Notices](docs/THIRD_PARTY.md)

## License

Released under the [MIT License](./LICENSE).
