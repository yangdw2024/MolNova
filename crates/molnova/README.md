# MolNova (`molnova` crate)

Pure native Rust (`wgpu` + `egui` + `winit`) GPU-accelerated molecular, trajectory, and volumetric desktop visualizer & scientific analysis suite.

## Install Desktop Binary

```bash
cargo install molnova-app
molnova --help
```

## Use as a Rust Library

```toml
[dependencies]
molnova = "4.2.1"
```

Modules re-exported: `molnova::core`, `molnova::io`, `molnova::render`, `molnova::science`, `molnova::compat`, `molnova::app`.

See https://github.com/yangdw2024/MolNova for documentation, real OPV/MD benchmarks, and prebuilt Windows binaries.
