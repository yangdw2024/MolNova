# MolNova

**MolNova v4.2** is a pure native Rust (`wgpu 30` + `egui 0.37` + `winit 0.30`) Windows desktop molecular and volumetric visualizer designed for 10M/100M-atom streaming, trajectories (`XTC`/`TRR`/`DCD`/`LAMMPS`/`XDATCAR`), volumetric grids (`CUBE`/`DX`/`CCP4`/`PHI`/`XSF`), and organic semiconductor (OSC) morphology analysis.

## Quick Start (Python / pip)

```bash
pip install molnova
molnova
```

On first launch on Windows x64, `molnova` automatically downloads the official `v4.2.1` portable binary from [GitHub Releases](https://github.com/yangdw2024/MolNova/releases/tag/v4.2.1), verifies its SHA-256 checksum, caches it under `%LOCALAPPDATA%\MolNova\v4.2.1`, and launches `molnova.exe` with any CLI arguments forwarded.

### Options

- `molnova [file.pdb ...]` — launch MolNova (optionally opening structure/trajectory/project files)
- `molnova --download-only` — download and verify the Windows binary without launching the GUI
- `molnova --version` — print wrapper & target release version
