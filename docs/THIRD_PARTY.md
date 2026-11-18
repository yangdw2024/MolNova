# Third-Party Dependencies

## Core Dependencies

| Crate | Version | License | Purpose |
|-------|---------|---------|---------|
| wgpu | 30.0.1 | MIT/Apache-2.0 | GPU rendering (Vulkan/Metal/DX12) |
| egui | 0.37.0 | MIT OR Apache-2.0 | Immediate mode GUI |
| egui-wgpu | 0.37.0 | MIT OR Apache-2.0 | egui wgpu integration |
| egui-winit | 0.37.0 | MIT OR Apache-2.0 | egui winit integration |
| winit | 0.30.13 | Apache-2.0 | Cross-platform windowing |
| nalgebra | 0.33.3 | Apache-2.0 | Linear algebra |
| rayon | 1.12.0 | Apache-2.0 | Data parallelism |
| serde | 1.0.229 | MIT OR Apache-2.0 | Serialization |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | Derive errors |
| anyhow | 1.0.104 | MIT OR Apache-2.0 | Easy error handling |
| tracing | 0.1.44 | MIT | Structured logging |
| tracing-subscriber | 0.3.23 | MIT | Logging subscriber |
| bytemuck | 1.25.2 | MIT OR Apache-2.0 | Casting between types |

## License Summary

- **MIT OR Apache-2.0**: most crates (standard Rust ecosystem)
- **MIT**: tracing, tracing-subscriber
- **Apache-2.0**: nalgebra, rayon, winit

All licenses are permissive and compatible with MIT project licensing.
