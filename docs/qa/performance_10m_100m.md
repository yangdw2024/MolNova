# Reproducible GPU / Memory / IO Performance Report (321k Real Blend)

> **Scope note**: This historical report measures a real **321,554-atom** PDB (`PM6-NFA-C.pdb`), **not** 10M/100M atoms. Interactive 10M/100M claims refer exclusively to tiled `.mnov` streaming and proxy LOD budgets (`> 250k` visible instance budget triggers `PROXY_VIEW`).

- **Scene**: PM6-NFA-C.pdb (321,554 atoms)
- **Resolution**: 1920x1080
- **GPU Adapter**: NVIDIA GeForce RTX 5060 Ti (Vulkan)
- **Run 1**: p50=0.467 ms, p95=0.953 ms, 1747.70 FPS
- **Run 2**: p50=0.476 ms, p95=0.866 ms, 1786.10 FPS
- **Run 3**: p50=0.515 ms, p95=0.836 ms, 1747.09 FPS
- **Windows PrivateBytes**: 322662400 bytes (< 2GB: true)
