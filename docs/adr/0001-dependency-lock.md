# ADR-0001: Dependency Version Lock

## Status
Accepted

## Context
MolNova v4.0 requires a stable, reproducible build with locked dependency versions. The blueprint specifies exact versions for wgpu, egui, and winit.

## Decision
We lock the following versions in Cargo.toml workspace.dependencies:

- **wgpu = 30.0.1**: Cross-platform GPU API (Vulkan/Metal/DX12/WebGPU)
- **egui = 0.37.0**: Immediate mode GUI framework
- **egui-wgpu = 0.37.0**: egui wgpu backend
- **egui-winit = 0.37.0**: egui winit integration
- **winit = 0.30.13**: Window management
- **nalgebra = 0.33**: Linear algebra
- **rayon = 1.10**: CPU parallelism
- **serde = 1.0**: Serialization
- **thiserror = 2.0**: Structured errors
- **anyhow = 1.0**: Application errors
- **tracing = 0.1**: Logging
- **tracing-subscriber = 0.3**: Logging subscriber

## Verification
- `cargo tree -d` shows no duplicate wgpu major versions
- Cargo.lock is committed and `--locked` builds work
- All licenses are permissive (MIT/Apache-2.0)

## Consequences
- Build reproducibility across machines
- Breaking changes from major version updates are controlled
- Periodic updates will be evaluated in dedicated maintenance phases
