# MolNova End-to-End Automated Test Suite (`docs/qa/e2e.md`, P7-01)

## 1. Five Core User Journeys (Verified in Debug & Release Builds)

Implemented in `tests/e2e/open_select_measure_export.rs` (`verify_p7_01_five_core_user_journeys_and_failure_diagnostics`):

1. **Journey 1 — Large Real PDB Full Lifecycle (`ydw-PM6-FClFCl.pdb`, 321,554 atoms)**:
   - Open PDB → verify golden `xyz_milli_a_sha256` (`b653ed63e7d62da4c3aea7970d1e568075293db4c743866fef92b6be41837034`) → GPU upload & composite render (3D + egui) → GPU pixel pick → distance measurement → atomic `.mproj` save & reopen verification → CSV selection export + PNG screenshot export.
2. **Journey 2 — Real GROMACS GRO + Vectorized DSL + Deterministic GPU Framebuffer Oracle (`FClFCl_md2.gro`, 69,110 atoms)**:
   - Open GRO → vectorized bitset DSL (`element C`) → Hide Selected + Undo visibility restore → render two identical offscreen GPU passes and assert identical RGBA SHA-256 framebuffer digest.
3. **Journey 3 — Non-Orthogonal VASP Crystal Reproducibility (`tests/fixtures/vasp/monoclinic_direct.vasp`)**:
   - Parse VASP5 non-orthogonal Direct crystal twice → assert identical `xyz_milli_a_sha256` scene hash → GPU upload & offscreen PNG export.
4. **Journey 4 — Multi-Frame Trajectory Random Access (`tests/fixtures/trajectory/golden_mda_3frames.trr`)**:
   - Open MDAnalysis-generated 3-frame TRR via `IndexedTrrReader` → random-access seek frames 0 and 2 → compute cross-frame displacement.
5. **Journey 5 — Error Recovery, Window Minimize/Resize & Automatic Failure Diagnostics Export**:
   - Resize to `0×0` (minimized) and recover to `960×540` without panic → load corrupt `.mproj` cleanly without clobbering disk → verify `dump_failure_diagnostics` exports both a non-empty failure PNG screenshot and a structured diagnostic log (recording journey name, failure reason, GPU adapter, backend, and driver).

---

## 2. Reproducible Commands

```powershell
# Release build E2E verification (5 core user journeys)
cargo test --release -p molnova-app --test verify_f4_05_mvp verify_p7_01 -- --nocapture

# Full workspace verification
cargo test --workspace -- --test-threads=2
```

---

## 3. Windows Display / RDP Boundary Note

- Automated E2E tests execute real GPU Vulkan/DX12 offscreen rendering and egui compositing on the target Windows host (NVIDIA GeForce RTX 5060 Ti).
- On headless Windows RDP environments lacking a physical monitor output, offscreen Vulkan/DX12 rendering validates shaders, depth buffers, picking readback, and egui paint tessellation, while physical swapchain presentation (`winit` window swapchain) still requires an active desktop session or virtual display driver and is never claimed verified without physical desktop evidence.
