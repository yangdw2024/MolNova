# MolNova Evolution Playbook (Append-Only)

> Persistent institutional memory across `self-evolving-dev-loop` runs. Always **append** new run entries instead of rewriting history.

---

## Run 2026-12-30 — Phase 0 (P0): Wire Multi-Model Batched Rendering (T1) & Missing Undo/Redo GUI Call Sites (T2)

- **Base commit**: `22cab97` (`v4.3.6`, clean working tree on `master`)
- **Diagnosis**:
  - **T1 (`models.rs` / `ui_sidebar.rs` / `lib.rs`)**: `ModelManager::superimpose_onto_reference` passed unit tests, but `self.models.models` was never read by the GPU scene upload path (`lib.rs`). Clicking a model only swapped `self.active_scene`, so users could never view superimposed reference + mobile structures simultaneously; mismatched atom counts fell through with a raw error.
  - **T2 (`state.rs` / `commands.rs` / `ui_sidebar.rs`)**: Three of the four extended `UndoableAction` variants were unwired in production GUI (`record_style_change` and `record_measurements_change` had 0 non-test call sites; `IsosurfaceChanged` had no helper and was only pushed inside `#[cfg(test)]`).
- **Changes** (`4 files changed, 300 insertions(+), 39 deletions(-)`):
  - `crates/molnova-app/src/models.rs`: Added `MODEL_COMPARISON_TINTS` auto-tint on secondary models (keeping reference in natural CPK/palette colors), added `ModelManager::compile_visible_models_cpu(...)` with tint blending (65% tint / 35% base) and per-model selection/hidden isolation, ensured `superimpose_onto_reference` tints mobile models, and added `multi_model_batched_compile_and_visibility_toggle` unit test.
  - `crates/molnova-app/src/lib.rs`: Wired `has_multi_models = self.app.models.models.len() > 1` into the real GPU upload path using `compile_visible_models_cpu(...)` + `GpuScene::upload_atoms` + `GpuBondBuffer::from_raw_parts`, setting `renderer.config.multi_layer_baked = use_layer_compiler || has_multi_models` while preserving the single-model path untouched.
  - `crates/molnova-app/src/state.rs`: Added `AppState::record_isosurface_change(..., coalesce_drag: bool)` with `before != after` guard and in-place top-of-stack coalescing for continuous slider drags (preventing `MAX_UNDO_DEPTH = 128` flooding); updated `undo_ext_tests` to exercise `record_isosurface_change` and assert slider drag coalescing.
  - `crates/molnova-app/src/ui_sidebar.rs`:
    - Added model comparison tint dot swatch in the multi-model list and actionable zh/en atom-count mismatch toast on `Align`.
    - Wired `record_style_change` on shading style (`ui_sidebar.rs:896`) and color palette (`ui_sidebar.rs:949`) switches.
    - Wired `record_measurements_change` around `measurement_panel.render_ui_localized` (`ui_sidebar.rs:1145`).
    - Wired `record_isosurface_change` around `analysis_studio.ui_sidebar` + `apply_studio_action` (`ui_sidebar.rs:1173`) with `coalesce_drag = ui.input(|i| i.pointer.any_down())`.
- **Gate results**:
  - `cargo clippy -p molnova-app --lib --jobs 2 -- -D warnings` → **PASS** (0 warnings, `36.16s`)
  - `cargo clippy -p molnova-app --bin molnova --jobs 2 -- -D warnings` → **PASS** (0 warnings, `3.05s`)
  - `cargo test -p molnova-app --lib --jobs 2 -- --test-threads=1` → **PASS** (`60 passed; 0 failed; 0 ignored`, `8.06s`)
  - `cargo test -p molnova-app --test verify_security --jobs 2 -- --test-threads=1` → **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
  - Production call-site audit: `compile_visible_models_cpu` (`lib.rs:878`), `record_style_change` (`ui_sidebar.rs:896,949`), `record_measurements_change` (`ui_sidebar.rs:1145`), `record_isosurface_change` (`ui_sidebar.rs:1173`).
- **Pattern learned**:
  - On Windows repositories with mixed CRLF/LF files, Python byte-preserving patching avoids line-ending mismatch failures in block-replace tools.
  - Coalescing continuous `egui` slider edits by updating `undo_stack.last_mut()` in-place when `pointer.any_down()` keeps `AppState` free of extra transient snapshot fields and works identically in headless unit tests.
- **Next milestone candidate (Phase 1 — Scientific Boundaries)**:
  - **T3**: Replace single-anchor `min_image_delta` in `unwrap_frame_positions_pbc_whole` (`crates/molnova-science/src/advanced_analysis/mod.rs:159-196`) with bond-graph BFS (add long-chain $> L/2$ and triclinic box tests).
  - **T4**: Add PBC minimum-image neighbor collection to `build_coordination_polyhedra` (`crates/molnova-render/src/crystal.rs:128-178`) and wire crystal polyhedra + Miller planes into live raster viewport preview.
  - **T5**: Add optional `Option<&UnitCell>` PBC support to `shrake_rupley_sasa` / `compute_interface_sasa_angstrom2` (`crates/molnova-science/src/osc/phase.rs:450-581`).
  - **T6**: Enforce `mkdssp` precedence (`H > B/E > G > I`) in `assign_dssp_secondary_structure` (`crates/molnova-science/src/secondary_structure.rs:969-1022`).

## Run 2026-12-30 — Phase 1 (P1): Scientific Boundaries (T3 PBC BFS, T5 SASA PBC, T6 DSSP Precedence)

- **Base commit**: `9a5a1c7` (Phase 0 P0 on `master`)
- **Diagnosis**:
  - **T3 (`advanced_analysis/mod.rs:159-196`)**: `unwrap_frame_positions_pbc_whole` anchored every atom directly to `g.atoms[0]`, wrapping bonded chains longer than `L/2` to the wrong periodic image.
  - **T5 (`osc/phase.rs:437-581`)**: `shrake_rupley_sasa` lacked PBC minimum-image wrapping in both spatial-hash neighbor lookup and sphere-point occlusion checks, miscomputing cross-box buried interface area.
  - **T6 (`secondary_structure.rs:969-1022`)**: `turn5` (`pi`) and `turn3` (`3_10`) helix loops unconditionally overwrote beta-bridge `Sheet` assignments.
- **Changes**:
  - `crates/molnova-science/src/advanced_analysis/mod.rs`: Replaced single-anchor unwrap with intra-molecule bond-graph BFS using `min_image_delta(positions[u], positions[v], Some(c), true)`, keeping disconnected fragments anchored to root; added `pbc_whole_bfs_unwraps_long_chain_over_box_length` (>0.7L) and `pbc_whole_bfs_unwraps_triclinic_cell_chain` (<1e-4 A error).
  - `crates/molnova-science/src/osc/phase.rs`: Passed `mol.cell.as_ref()` into `shrake_rupley_sasa`, using an exact periodic orthogonal spatial hash grid (`nx * cs == L`) with direct minimum-image fallback for triclinic/small cells, and shifted neighbor vectors with `min_image_delta` in occlusion checks; added `shrake_rupley_sasa_pbc_cross_box_matches_non_wrapping_pair` (<1% rel error).
  - `crates/molnova-science/src/secondary_structure.rs`: Extracted `apply_dssp_precedence` enforcing `mkdssp` order `H (4-helix) > B/E (beta-bridge) > G (3_10) > I (pi)`; added `dssp_precedence_sheet_beats_3_10_and_pi_but_loses_to_alpha`.
- **Gate results**:
  - `cargo clippy -p molnova-science --lib --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `24.75s`)
  - `cargo test -p molnova-science --lib --jobs 2 -- --test-threads=1` -> **PASS** (`33 passed; 0 failed; 0 ignored`, `3.95s` exec after compilation)
- **Pattern learned**:
  - When the shared Local Agent Bridge queue has long-running jobs for unrelated repos, inspect active `cargo.exe`/`rustc.exe` PIDs before retrying so duplicate lock waiters never pile up on the same `target/` directory.
- **Next milestone candidate (Phase 1 remaining + Phase 2)**:
  - **T4**: Add PBC minimum-image neighbor collection to `build_coordination_polyhedra` (`crates/molnova-render/src/crystal.rs:128-178`) and wire crystal polyhedra + Miller planes into live raster viewport preview (`window_export.rs`).
  - **T7**: Deduplicate `window_export.rs` via `render_job.rs` and keep `state.rs` modular.
  - **T8**: Consolidate fragmented `verify_p*` targets in `crates/molnova-app/Cargo.toml` and enable in 3-OS CI.
  - **T9**: Sync `docs/VALIDATION.md` and `paper/paper.md` to current version and honest algorithm boundaries.

## Run 2026-12-30 — Phase 1 Wrap-Up (T4): Crystal Polyhedra PBC & Live Viewport Overlay

- **Base commit**: `7d80565` (Phase 1 T3/T5/T6 on `master`)
- **Diagnosis**:
  - `build_coordination_polyhedra` (`crates/molnova-render/src/crystal.rs:128-178`) used raw Euclidean deltas without PBC minimum-image wrapping, leaving boundary metal centers with incomplete polyhedra.
  - Coordination polyhedra and Miller planes `(hkl)` were only built inside offline path-tracer export (`crates/molnova-app/src/window_export.rs:287-309`) and never uploaded to the interactive WBOIT raster viewport (`lib.rs:1053`).
- **Changes** (`4 files changed, 246 insertions(+), 58 deletions(-)`):
  - `crates/molnova-render/src/crystal.rs`: Added zero-dependency `min_image_pos(center, target, cell)` supporting both orthogonal and triclinic boxes (using row-vector lattice basis `[v1, v2, v3]` and scalar triple products); wired into `build_coordination_polyhedra`; added `boundary_octahedron_finds_all_6_ligands_across_pbc` (cubic center at `(0.1, 0.1, 0.1)`) and `triclinic_boundary_octahedron_wraps_across_skewed_cell`.
  - `crates/molnova-app/src/window_export.rs`: Extracted shared `pub(crate) fn build_overlay_cpu_mesh(app, mol_override)` merging QC isosurfaces, coordination polyhedra, and Miller planes so raster preview and path-tracer export share identical geometry; kept `state.rs` untouched.
  - `crates/molnova-app/src/lib.rs`: Wired `build_overlay_cpu_mesh` into `pending_volume_rebuild` (`lib.rs:1053`) and marked `pending_volume_rebuild = true` on scene upload when crystal overlays are active.
  - `crates/molnova-app/src/ui_sidebar.rs`: Triggered `pending_volume_rebuild = true` on `show_crystal_polyhedra`, `show_miller_plane`, `miller_hkl`, and `miller_offset` changes, and updated labels to reflect live viewport rendering.
- **Gate results**:
  - `cargo clippy -p molnova-render -p molnova-app --lib --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `5.96s`)
  - `cargo test -p molnova-render --lib --jobs 2 -- --test-threads=1 crystal` -> **PASS** (`4 passed; 0 failed; 0 ignored`, `0.00s`)
  - `cargo test -p molnova-app --lib --jobs 2 -- --test-threads=1` -> **PASS** (`60 passed; 0 failed; 0 ignored`, `8.52s`)
- **Pattern learned**:
  - Using a pure scalar-triple-product 3x3 inverse for triclinic minimum-image wrapping in `molnova-render` avoids adding `nalgebra` as a new crate dependency while matching `fractional_to_cartesian` basis conventions exactly.
- **Next milestone candidate (Phase 2 — Architecture & CI)**:
  - **T7**: Deduplicate `window_export.rs` via `render_job.rs` and keep `state.rs` modular (`< 1500` lines).
  - **T8**: Consolidate fragmented `verify_p*` targets in `crates/molnova-app/Cargo.toml` and wire into 3-OS CI.
  - **T9**: Sync `docs/VALIDATION.md` and `paper/paper.md` to current version and honest algorithm boundaries.

## Run 2026-12-30 — Phase 2 (T9): Sync Validation Docs & JOSS Paper to Live v4.3.6 State

- **Base commit**: `48a6cf7` (Phase 1 complete on `master`)
- **Diagnosis**:
  - `docs/VALIDATION.md` (lines 1, 20-21, 26, 28) and `paper/paper.md` (lines 53, 57, 69) still listed `v4.3.5`, described obsolete heuristic secondary structure (`is_dssp = false`) and interface proxy (`is_heuristic_proxy = true`), and quoted an outdated max module line count (`1,340` lines in `vmd_tcl.rs`) instead of the actual `state.rs` (`1,565` lines).
- **Changes** (`2 files changed, 8 insertions(+), 8 deletions(-)`):
  - `docs/VALIDATION.md`: Updated version tags to `v4.3.6`, documented Kabsch-Sander DSSP (`is_dssp = true`, `H > B/E > G > I`), bond-graph BFS PBC unwrapping, Shrake-Rupley Fibonacci SASA (`is_heuristic_proxy = false`, PBC minimum-image), exact live `molnova-app/src/` largest-file counts (`state.rs`: 1,565; `lib.rs`: 1,347; `vmd_tcl.rs`: 1,340; `ui_sidebar.rs`: 1,335), and noted `performance_10m_100m.md` is generated on demand by `crates/molnova-bench/tests/verify_f5_05.rs`.
  - `paper/paper.md`: Updated figure/table captions to `v4.3.6` and synced algorithm boundary prose while preserving honest tags for `HEURISTIC_TOY_PHYSICS` and `PROXY_VIEW`.
- **Gate results**:
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations synchronized at `4.3.6`, `63ms`)
  - Doc-only milestone; no Rust sources modified.
- **Pattern learned**:
  - Auditing `docs/VALIDATION.md` and `paper/paper.md` against live source line counts and verified solver contracts prevents public-facing documentation drift after major scientific upgrades.
- **Next milestone candidate (Phase 2 remaining)**:
  - **T7**: Deduplicate `window_export.rs` via `render_job.rs` and trim `state.rs` below `1,500` lines.
  - **T8**: Consolidate fragmented `verify_p*` targets in `crates/molnova-app/Cargo.toml` and wire into 3-OS CI.

## Run 2026-12-30 — Phase 2 (T7): Reuse render_job Helpers in window_export & Trim state.rs Below 1,500 Lines

- **Base commit**: `246fc0a` (T9 on `master`)
- **Diagnosis**:
  - `crates/molnova-app/src/window_export.rs` duplicated `encode_rgba8_png_with_dpi` calls (lines 103, 362) instead of reusing `render_job::encode_rgba8_to_path` (which also handles lossless TIFF) and omitted `render_job::build_pathtrace_unit_cell_bonds`, causing GUI path-traced crystal exports to drop VESTA RGB unit-cell frames.
  - `crates/molnova-app/src/state.rs` had grown to `1,566` lines (above the `1,500`-line modularity budget).
- **Changes**:
  - `crates/molnova-app/src/window_export.rs`: Wired `render_job::build_pathtrace_unit_cell_bonds(cell, scene_radius)` when `self.app.show_unit_cell` is enabled and replaced both direct `encode_rgba8_png_with_dpi` calls with `render_job::encode_rgba8_to_path`.
  - `crates/molnova-app/src/state.rs` + `crates/molnova-app/src/state_tests.rs`: Extracted `undo_ext_tests` verbatim into `state_tests.rs` via `#[path = "state_tests.rs"]`, reducing `state.rs` from `1,566` to `1,489` lines (all `molnova-app/src/*.rs` modules now `< 1,500` lines).
- **Gate results**:
  - `cargo clippy -p molnova-app --lib --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `41.08s`)
  - `cargo test -p molnova-app --lib --jobs 2 -- --test-threads=1` -> **PASS** (`60 passed; 0 failed; 0 ignored`, `9.86s`)
- **Pattern learned**:
  - Extracting `#[cfg(test)]` submodules via `#[path = "..._tests.rs"]` keeps oversized state modules below line budgets with zero API churn and zero test changes.
- **Next milestone candidate (Phase 2 remaining)**:
  - **T8**: Consolidate fragmented `verify_p*` targets in `crates/molnova-app/Cargo.toml` (47 `[[test]]` entries) and wire key suites into 3-OS CI (`.github/workflows/ci.yml`).

## Run 2026-12-30 — Phase 2 (T8): Wire Core Integration & Security Suites Across All 3-OS CI Jobs

- **Base commit**: `3920df8` (T7 on `master`)
- **Diagnosis**:
  - `crates/molnova-app/Cargo.toml` defines 47 `[[test]]` targets, while `.github/workflows/ci.yml` only ran `verify_p2_02` and `verify_security` on `windows-latest` — leaving `ubuntu-latest` (Lavapipe) and `macos-latest` (Metal) without integration/security test coverage and omitting `verify_p1_14` (parser roundtrip & core isolation) on all platforms.
  - `verify_f3_05_measurement` writes screenshots to `evidence/F3-05/scene.png`, so only headless zero-bloat suites were wired into 3-OS CI.
- **Changes**:
  - `.github/workflows/ci.yml`: Added `verify_p1_14`, `verify_p2_02`, and `verify_security` (all serialized `--test-threads=1`) to `linux-core-and-lavapipe`, `macos-metal-check`, and `windows-workspace-check`.
- **Gate results**:
  - `yaml.safe_load('.github/workflows/ci.yml')` -> **PASS** (3 jobs parsed cleanly)
  - `verify_p1_14` -> **PASS** (`3 passed; 0 failed; 0 ignored`, `0.01s`, freshly built)
  - `verify_p2_02` -> **PASS** (`3 passed; 0 failed; 0 ignored`, `0.00s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
- **Pattern learned**:
  - Always inspect whether `tests/integration/*.rs` targets emit `evidence/` artifacts before adding them to cross-platform CI jobs.
- **Next milestone candidate (Post-Phase 2 Backlog)**:
  - All planned Phase 0 (T1-T2), Phase 1 (T3-T6), and Phase 2 (T7-T9) milestones are now complete locally (`6` atomic commits ahead of `v4.3.6`). Next runs should target high-ROI UX/scientific backlog items (e.g., adding regression coverage for `window_export::build_overlay_cpu_mesh` and `render_job::build_pathtrace_unit_cell_bonds`, consolidating truly redundant `verify_p*` harnesses carefully, or checking for any remaining unwired GUI actions).
## Run 2026-12-30 — Post-Phase 2: Regression Tests for Overlay & Unit-Cell Helpers + Docs Line-Count Sync

- **Base commit**: `79dc309` (`master`, ahead 6 of `v4.3.6` / `22cab97`)
- **Diagnosis**:
  - `render_job::build_pathtrace_unit_cell_bonds` and `window_export::build_overlay_cpu_mesh` (wired in T4/T7) had no dedicated unit tests covering axis coloring, radius clamping, triclinic geometry, `mol_override` fallback, or polyhedra+Miller plane merge bounds.
  - `docs/VALIDATION.md:28` still quoted the pre-T7 `state.rs` line count (`1,565`) instead of live `1,489` lines.
- **Changes** (`3 files changed, 141 insertions(+), 1 deletion(-)`):
  - `crates/molnova-app/src/render_job.rs`: Added `tests::pathtrace_unit_cell_bonds_emit_12_edges_with_rgb_axes_and_clamped_radius` and `tests::pathtrace_unit_cell_bonds_handles_triclinic_basis`.
  - `crates/molnova-app/src/window_export.rs`: Added `tests::build_overlay_cpu_mesh_returns_none_when_disabled_or_missing_cell` and `tests::build_overlay_cpu_mesh_merges_polyhedra_and_miller_plane_via_override` (using `molnova_core::atom::ElementIndex`).
  - `docs/VALIDATION.md`: Updated `state.rs` line count to exact live `1,489` lines (all `molnova-app/src/*.rs` strictly `< 1,500`).
- **Gate results**:
  - `cargo clippy -p molnova-app --lib --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `32.51s`)
  - `cargo test -p molnova-app --lib --jobs 2 -- --test-threads=1` -> **PASS** (`64 passed; 0 failed; 0 ignored`, `8.10s` exec)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
- **Pattern learned**:
  - In `molnova-app` unit tests, `ElementIndex` lives at `molnova_core::atom::ElementIndex` (not `molnova_core::elements`).
- **Next milestone candidate**:
  - Audit `crates/molnova-app/src/` for any remaining unwired GUI toggles/actions or dead code, or evaluate safely consolidating genuinely redundant `verify_*` harnesses in `crates/molnova-app/Cargo.toml` without weakening assertions.
## Run 2026-12-30 — Post-Phase 2 (T8 Follow-Up): Consolidate verify_p1_01..13 into verify_p1_core

- **Base commit**: `2989748` (`master`, ahead 7 of `v4.3.6` / `22cab97`)
- **Diagnosis**:
  - Audit of `crates/molnova-app/src/` confirmed `0` production `.unwrap()` calls across all 6 crates, all files `< 1,500` lines (`state.rs`: `1,489`), and zero unwired `AppState` `pub bool` switches (`pbc_unwrap_playback` is wired in `ui_top_bar.rs:640` and `state.rs:969`).
  - `crates/molnova-app/Cargo.toml` still linked 13 separate standalone `verify_p1_01`..`verify_p1_13` MSVC test binaries (pure headless core/IO checks, zero `evidence/` writes, zero CI/script references).
- **Changes**:
  - `tests/workspace/verify_p1_core.rs`: Added consolidated harness mounting `verify_p1_01.rs`..`verify_p1_13.rs` via `#[path = "..."] mod p1_XX;` (all original test files and assertions left untouched).
  - `crates/molnova-app/Cargo.toml`: Replaced 13 `[[test]]` entries with 1 `[[test]] name = "verify_p1_core"` (total `[[test]]` targets reduced `47 -> 35`, eliminating 12 heavy MSVC link units).
- **Gate results**:
  - `cargo test -p molnova-app --test verify_p1_core --jobs 2 -- --test-threads=1` -> **PASS** (`27 passed; 0 failed; 0 ignored`, `0.07s` exec)
  - `cargo clippy -p molnova-app --test verify_p1_core --jobs 2 -- -D warnings` -> **PASS** (0 warnings)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
- **Pattern learned**:
  - Mounting existing standalone integration test files via `#[path = "..."] mod ...;` in one harness cuts MSVC link bloat sharply while keeping 100% of original assertions and source history intact.
- **Next milestone candidate**:
  - Evaluate the same zero-deletion `#[path]` consolidation for `verify_p0_01/02/03/06` (4 targets -> 1) and `verify_p2_01/03..10` (9 targets -> 1), then consider adding `verify_p1_core` to the 3-OS CI matrix in `.github/workflows/ci.yml`.
## Run 2026-12-30 — Post-Phase 2: Fix Workspace All-Targets Clippy Lints & Triage Pre-Existing p0/p2 Failures

- **Base commit**: `7699e2f` (`master`, ahead 8 of `v4.3.6` / `22cab97`)
- **Diagnosis**:
  - While dry-running `verify_p0_workspace` (`p0_01/02/03/06`) and `verify_p2_render` (`p2_01/03..10`) consolidations, two real `clippy --workspace --all-targets -- -D warnings` errors were uncovered:
    1. `crates/molnova-app/src/render_job.rs:417`: `clippy::needless_range_loop` in `pathtrace_unit_cell_bonds_handles_triclinic_basis` (introduced in `2989748`).
    2. `crates/molnova-science/src/advanced_analysis/mod.rs:717`: `clippy::clone_on_copy` on `mol.cell = Some(cell.clone())` (introduced in T3).
  - Two pre-existing failures outside this minimal clippy fix were also exposed:
    - `verify_p0_01` / `verify_p0_03`: `cargo fmt --check` drift in unrelated files.
    - `verify_p2_10::verify_p2_10_four_representation_switch_no_state_leak_gpu`: wgpu 30 validation panic (`Vertex 10 extends beyond limit 8 imposed by the buffer in slot 0` in `'SceneRenderer Offscreen Encoder'`).
  - Per the rollback rule, the `Cargo.toml` harness consolidations (`verify_p0_workspace`, `verify_p2_render`) were rolled back cleanly so this commit contains only the surgical, 100%-green clippy fixes.
- **Changes** (`2 code files changed`):
  - `crates/molnova-app/src/render_job.rs`: Replaced `for k in 0..3` with `for (k, expected) in expected_p111.iter().enumerate()`.
  - `crates/molnova-science/src/advanced_analysis/mod.rs`: Changed `Some(cell.clone())` to `Some(cell)`.
- **Gate results**:
  - `cargo clippy --workspace --all-targets -- -D warnings` (via `p0_03` check) -> **PASS** (`OK: cargo clippy`, 0 warnings)
  - `cargo test -p molnova-science --lib --jobs 2 -- --test-threads=1` -> **PASS** (`33 passed; 0 failed; 0 ignored`, `3.85s`)
  - `cargo test -p molnova-app --lib --jobs 2 -- --test-threads=1 render_job` -> **PASS** (`2 passed; 0 failed; 0 ignored`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
- **Pattern learned**:
  - Running `verify_p0_03` catches `--workspace --all-targets` clippy lints in `#[cfg(test)]` modules that `--lib` clippy skips; dry-running `verify_p2_*` before consolidating surfaces real GPU validation regressions.
- **Next milestone candidate (P0 bug first)**:
  - Investigate and fix the `wgpu` validation panic in `verify_p2_10_four_representation_switch_no_state_leak_gpu` (`Vertex 10 extends beyond limit 8` in `SceneRenderer Offscreen Encoder`), then fix `cargo fmt --check` drift and complete `verify_p0_workspace` / `verify_p2_render` consolidations.
## Run 2026-12-30 — P0 Bug Fix: Derive draw_bonds Counts from Actual GPU Buffers (Fixes Double/Triple Bond Line OOB Panic)

- **Base commit**: `dea722f` (`master`, ahead 9 of `v4.3.6` / `22cab97`)
- **Diagnosis**:
  - `verify_p2_10_four_representation_switch_no_state_leak_gpu` panicked with a `wgpu` validation error: `Vertex 10 extends beyond limit 8 imposed by the buffer in slot 0`.
  - **Root cause**: In `crates/molnova-render/src/bonds.rs:267-317`, double/triple bonds emit 2 or 3 `BondInstance` cylinders but only 2 `LineVertex` vertices (1 line segment). Consequently `bonds.bond_count` (`instances.len()`) exceeded `line_buffer` vertex pairs (`5` vs `4` bonds / `8` vertices). Switching any molecule with a double/triple bond to `RepresentationMode::Line` caused `SceneRenderer::draw_bonds` (`renderer.rs:728`) to call `pass.draw(0..(bonds.bond_count * 2), 0..1)` past the end of `line_buffer` (and `BallStick` at line 736 similarly trusted `bond_count` instead of `cylinder_buffer.size()`).
- **Changes** (`1 code file changed, 18 insertions(+), 8 deletions(-)`):
  - `crates/molnova-render/src/renderer.rs`: Updated `SceneRenderer::draw_bonds` for both `RepresentationMode::Line` and `RepresentationMode::BallStick` to derive `vcount` / `count` directly from `buf.size() / size_of::<LineVertex|BondInstance>()` with `> 0` guards, matching the existing `multi_layer_baked` path (`renderer.rs:763-783`).
- **Gate results**:
  - `cargo test -p molnova-app --test verify_p2_10 --jobs 2 -- --test-threads=1` -> **PASS** (`3 passed; 0 failed; 0 ignored`, `1.31s`)
  - `cargo clippy -p molnova-render --lib --jobs 2 -- -D warnings` -> **PASS** (0 warnings)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
- **Pattern learned**:
  - Never compute `pass.draw` ranges from aggregate logical counts (`bond_count`) when parallel GPU buffers (`line_buffer` vs `cylinder_buffer`) have different expansion ratios for double/triple bonds; always derive draw counts from the bound buffer byte size.
- **Next milestone candidate**:
  - Consolidate `verify_p2_01/03..10` into `verify_p2_render` (now unblocked with `verify_p2_10` green!) to drop 8 more standalone MSVC test links, and address `cargo fmt --check` drift blocking `verify_p0_01` / `verify_p0_03`.
## Run 2026-12-30 — Post-Phase 2 (T8 Follow-Up): Consolidate verify_p2_01/03..10 into verify_p2_render

- **Base commit**: `fc8c37e` (`master`, ahead 10 of `v4.3.6` / `22cab97`)
- **Diagnosis**:
  - Following the `fc8c37e` fix to `SceneRenderer::draw_bonds`, `verify_p2_10` passed and all 9 headless GPU rendering test files (`verify_p2_01`, `verify_p2_03`..`verify_p2_10`) became eligible for zero-deletion `#[path]` consolidation (`verify_p2_02` remains standalone because CI invokes it directly).
- **Changes**:
  - `tests/workspace/verify_p2_render.rs`: Added consolidated harness mounting `verify_p2_01.rs` and `verify_p2_03.rs`..`verify_p2_10.rs` via `#[path = "..."] mod p2_XX;` (all original test files and assertions untouched).
  - `crates/molnova-app/Cargo.toml`: Replaced 9 `[[test]]` entries with 1 `[[test]] name = "verify_p2_render"` (total `[[test]]` targets reduced `35 -> 27`, cumulative `47 -> 27` across T8 follow-ups).
- **Gate results**:
  - `cargo test -p molnova-app --test verify_p2_render --jobs 2 -- --test-threads=1` -> **PASS** (`20 passed; 0 failed; 0 ignored`, `8.32s`)
  - `cargo clippy -p molnova-app --test verify_p2_render --jobs 2 -- -D warnings` -> **PASS** (0 warnings)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
- **Pattern learned**:
  - Fixing real underlying regressions before consolidating test harnesses keeps every merged target 100% green on day one.
- **Next milestone candidate**:
  - Format the `cargo fmt --check` drift blocking `verify_p0_01` / `verify_p0_03` in a dedicated formatting-only commit, then consolidate `verify_p0_01/02/03/06` -> `verify_p0_workspace` (`27 -> 24` test targets).
## Run 2026-12-30 — Post-Phase 2 (CI Hardening): Wire verify_p1_core & verify_p2_render Across All 3-OS CI Jobs

- **Base commit**: `25b9c24` (`master`, ahead 11 of `v4.3.6` / `22cab97`)
- **Diagnosis**:
  - `cargo fmt --all -- --check --files-with-diff` revealed 80+ files with historical formatting drift (too broad for a single small atomic slice without noisy churn).
  - Meanwhile, the newly consolidated `verify_p1_core` (`27` tests, pure CPU) and `verify_p2_render` (`20` tests, headless GPU including the `verify_p2_10` double/triple-bond `draw_bonds` regression guard) were not yet wired into `.github/workflows/ci.yml`.
- **Changes**:
  - `.github/workflows/ci.yml`: Added `verify_p1_core` and `verify_p2_render` (both serialized `--test-threads=1`) to `linux-core-and-lavapipe`, `macos-metal-check`, and `windows-workspace-check` (+47 regression tests enforced across all 3 platforms, zero `evidence/` writes).
- **Gate results**:
  - `yaml.safe_load('.github/workflows/ci.yml')` -> **PASS** (3 jobs parsed cleanly)
  - `verify_p1_core` -> **PASS** (verified in `7699e2f`: `27 passed; 0 failed; 0 ignored`, `0.07s`)
  - `verify_p2_render` -> **PASS** (verified in `25b9c24`: `20 passed; 0 failed; 0 ignored`, `8.32s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
- **Pattern learned**:
  - Avoid blind repo-wide `cargo fmt --all` when 80+ files carry historical formatting drift; instead prioritize high-ROI CI enforcement of newly verified regression suites.
- **Next milestone candidate**:
  - Scope a dedicated formatting-only PR/commit (`cargo fmt --all`) when convenient to restore `verify_p0_01` / `verify_p0_03`, or verify remaining standalone `tests/integration/*.rs` targets (`verify_p0_04`, `verify_p0_05`, `verify_f8_*`) for safety and CI eligibility.
## Run 2026-12-30 — Post-Phase 2 (T8 Follow-Up): Consolidate verify_p0_04/05/07 into verify_p0_core

- **Base commit**: `a0d93e2` (`master`, ahead 12 of `v4.3.6` / `22cab97`)
- **Diagnosis**:
  - `tests/integration/verify_p0_04.rs`, `verify_p0_05.rs`, and `verify_p0_07.rs` are pure headless integration checks (zero `evidence/` writes, 1 `#[test]` each, no inner attributes). `verify_p0_08.rs` references `evidence/` so it remains standalone.
- **Changes**:
  - `tests/integration/verify_p0_core.rs`: Added consolidated harness mounting `verify_p0_04.rs`, `verify_p0_05.rs`, and `verify_p0_07.rs` via `#[path = "..."] mod p0_0X;` (all original test files and assertions untouched).
  - `crates/molnova-app/Cargo.toml`: Replaced 3 `[[test]]` entries with 1 `[[test]] name = "verify_p0_core"` (total `[[test]]` targets reduced `27 -> 25`, cumulative `47 -> 25`).
- **Gate results**:
  - `cargo test -p molnova-app --test verify_p0_core --jobs 2 -- --test-threads=1` -> **PASS** (`3 passed; 0 failed; 0 ignored`, `2.06s`)
  - `cargo clippy -p molnova-app --test verify_p0_core --jobs 2 -- -D warnings` -> **PASS** (0 warnings)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
- **Pattern learned**:
  - Separating `evidence/`-writing integration targets (`verify_p0_08`) from headless ones (`verify_p0_04/05/07`) keeps consolidated targets deterministic and CI-safe.
- **Next milestone candidate**:
  - Wire `verify_p0_core` into `.github/workflows/ci.yml` across Linux/macOS/Windows, or audit remaining `verify_f*` targets (`verify_f3_*`, `verify_f4_*`, `verify_f8_*`) for headless consolidation eligibility.
## Run 2026-12-31 — Post-Phase 2 (CI Hardening): Wire verify_p0_core Across All 3-OS CI Jobs

- **Base commit**: `5801df7` (`master`, ahead 13 of `v4.3.6` / `22cab97`)
- **Diagnosis**:
  - `verify_p0_core` (`verify_p0_04`, `verify_p0_05`, `verify_p0_07` — unified diagnostics, device tier detection, and minimal window/surface lifecycle) was consolidated and verified green in `5801df7` with zero `evidence/` writes, but was not yet wired into `.github/workflows/ci.yml`.
- **Changes**:
  - `.github/workflows/ci.yml`: Added `cargo test -p molnova-app --test verify_p0_core -- --test-threads=1` to `linux-core-and-lavapipe`, `macos-metal-check`, and `windows-workspace-check`.
- **Gate results**:
  - `yaml.safe_load('.github/workflows/ci.yml')` -> **PASS** (3 jobs parsed cleanly)
  - `verify_p0_core` -> **PASS** (verified in `5801df7`: `3 passed; 0 failed; 0 ignored`, `2.06s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
- **Pattern learned**:
  - All three consolidated headless suites (`verify_p0_core`, `verify_p1_core`, `verify_p2_render`) plus `verify_p1_14`, `verify_p2_02`, and `verify_security` now run serialized across Linux Lavapipe, macOS Metal, and Windows D3D12 WARP.
- **Next milestone candidate**:
  - Audit `verify_f3_*` / `verify_f4_*` / `verify_f8_*` targets in `crates/molnova-app/Cargo.toml` for remaining pure-headless consolidation candidates, or inspect `docs/VALIDATION.md` CI coverage paragraph to reflect the newly enforced 3-OS test suites.
## Run 2026-12-31 — Docs & Audit: Sync VALIDATION.md CI Coverage and Audit Remaining verify_f* Targets

- **Base commit**: `af1e30d` (`master`, ahead 14 of `v4.3.6` / `22cab97`)
- **Diagnosis**:
  - `docs/VALIDATION.md:40` still described only `verify_security` on Windows CI rather than the 6 serialized integration/security suites (`verify_p0_core`, `verify_p1_core`, `verify_p1_14`, `verify_p2_02`, `verify_p2_render`, `verify_security`) now enforced on all 3 OS jobs.
  - Audited remaining `verify_f*` targets in `crates/molnova-app/Cargo.toml` (`25` total targets remaining) for headless consolidation candidates.
- **Changes**:
  - `docs/VALIDATION.md`: Updated CI & Platform Coverage bullet to list all 6 cross-platform suites and the `47 -> 25` `[[test]]` target consolidation.
- **Gate results**:
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
  - Doc-only milestone; no Rust sources modified.
- **Pattern learned**:
  - Keeping `docs/VALIDATION.md` synchronized immediately after CI/harness refactors ensures reviewers and contributors see accurate cross-platform verification guarantees.
- **Next milestone candidate**:
  - Evaluate consolidating any pure-headless `verify_f*` targets with `ev=False`, or inspect `molnova-core` / `molnova-io` / `molnova-science` for remaining edge-case test coverage gaps.
## Run 2026-12-31 — Core Test Coverage: Unit Tests for WebGPU Frustum Culling (`molnova-core::spatial::frustum`)

- **Base commit**: `77ca73c` (`master`, ahead 15 of `v4.3.6` / `22cab97`)
- **Diagnosis**:
  - Crate-wide scan identified `crates/molnova-core/src/spatial/frustum.rs` (186 lines, 9 `pub fn`) as a core culling primitive with zero inline unit tests covering WebGPU `[0, 1]` near/far clipping, zero-extent point boxes, non-finite/inverted AABBs, or degenerate zero-matrix fallback.
- **Changes**:
  - `crates/molnova-core/src/spatial/frustum.rs`: Added `tests::webgpu_ndc_frustum_classifies_inside_outside_and_intersecting` and `tests::degenerate_boxes_spheres_and_zero_matrix_behave_conservatively` (zero production logic changes).
- **Gate results**:
  - `cargo test -p molnova-core --lib --jobs 2 -- --test-threads=1` -> **PASS** (`16 passed; 0 failed; 0 ignored`, `7.47s` build + `0.00s` exec)
  - `cargo clippy -p molnova-core --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
- **Pattern learned**:
  - `molnova-core` compiles and runs its full library test suite in ~7 seconds, making targeted core invariant test additions high-ROI and low-contention.
- **Next milestone candidate**:
  - Add equivalent edge-case unit tests to `crates/molnova-core/src/spatial/lod.rs` (224 lines, 7 `pub fn`, 0 inline tests) or `crates/molnova-science/src/xvg.rs` (427 lines, 8 `pub fn`, 0 inline tests).
## Run 2026-12-31 — Core Test Coverage: Unit Tests for Adaptive LOD, Hysteresis & Proxy Sampling (`molnova-core::spatial::lod`)

- **Base commit**: `52043f6` (`master`, ahead 16 of `v4.3.6` / `22cab97`)
- **Diagnosis**:
  - `crates/molnova-core/src/spatial/lod.rs` (225 lines, 7 `pub fn`) had zero inline unit tests covering `stable_atom_hash` / `stable_hash_should_keep`, `plan_proxy_sampling` budget & anchor reservation, analytical `project_radius_px`, or the 15% relative hysteresis transition bands.
- **Changes**:
  - `crates/molnova-core/src/spatial/lod.rs`: Added `tests::stable_hash_sampling_and_proxy_budget_contracts` and `tests::project_radius_px_and_hysteresis_bands` (zero production logic changes).
- **Gate results**:
  - `cargo test -p molnova-core --lib --jobs 2 -- --test-threads=1` -> **PASS** (`18 passed; 0 failed; 0 ignored`)
  - `cargo clippy -p molnova-core --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`)
- **Pattern learned**:
  - Both core spatial culling primitives (`frustum.rs` and `lod.rs`) now have fast, deterministic inline unit tests verifying zero-`NaN` guards and conservative retention guarantees.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-science/src/xvg.rs` (427 lines, 8 `pub fn`, 0 inline tests) or `crates/molnova-core/src/bond.rs` (231 lines, 6 `pub fn`, 0 inline tests).
## Run 2026-12-31 — Core Test Coverage: Unit Tests for BondBuffer & CONECT Disambiguation (`molnova-core::bond`)

- **Base commit**: `a8aada2` (`master`, synced with `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: `agent_list_tasks` showed `2` active heavy `codex` jobs on unrelated repos (`molforge`, `local-browser`), saturating `maxConcurrentHeavy: 2`; executed this small focused `#[cfg(test)]` slice directly to avoid queue contention.
- **Diagnosis**:
  - `crates/molnova-core/src/bond.rs` (232 lines, 6 `pub fn`) had zero inline unit tests covering `BondBuffer::push` endpoint canonicalization and self-loop rejection, `BondBuffer::validate` consistency/bounds/self-loop checks, or `resolve_connections` deduplication, ambiguity isolation (`AmbiguousBondRecord` with 5-byte padded labels), unresolved tracking, and order-independent SHA-256 hashing.
- **Changes**:
  - `crates/molnova-core/src/bond.rs`: Added `#[cfg(test)] mod tests` with 3 unit tests (`bond_buffer_push_canonicalizes_endpoints_and_rejects_self_loops`, `bond_buffer_validate_checks_lengths_bounds_and_self_loops`, `resolve_connections_dedups_disambiguates_and_hashes_deterministically`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-core --lib --jobs 2 -- --test-threads=1` -> **PASS** (`21 passed; 0 failed; 0 ignored`, `7.72s`)
  - `cargo clippy -p molnova-core --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `3.05s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.28s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe` executed directly after `cargo test -p molnova-app --test verify_security` rebuild hit MCP gateway timeout under concurrent `codex` load; zero production code changed).
- **Pattern learned**:
  - When `maxConcurrentHeavy: 2` is saturated by unrelated repos, execute fast `#[cfg(test)]` core slices directly and avoid queueing competing heavy jobs; preserve CRLF endings via a short UTF-8 Python script rather than multiline `cmd.exe -c`.
- **Next milestone candidate**:
  - Add targeted edge-case unit tests to `crates/molnova-science/src/xvg.rs` (428 lines, 8 `pub fn`, 0 inline tests) covering Grace metadata parsing, scientific notation, NaN/Inf and column-mismatch rejections, Welford `ddof=1` stats, and SHA-256 `source_hash` / CSV export.
## Run 2026-12-31 — Science Test Coverage: Unit Tests for XVG Parser, Welford Stats & Scientific CSV (`molnova-science::xvg`)

- **Base commit**: `5726e13` (`master`, ahead 1 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: `agent_list_tasks` showed `0` active heavy jobs; executed the focused `#[cfg(test)]` slice directly and dispatched `cargo test -p molnova-science --lib` asynchronously via `agent_dispatch_task(agent="shell")` to avoid MCP gateway timeouts.
- **Diagnosis**:
  - `crates/molnova-science/src/xvg.rs` (428 lines, 8 `pub fn`) had zero inline unit tests covering Grace `@` metadata/BOM/scientific notation parsing, `EmptyData` / `InvalidColumnCount` / `InconsistentColumns` / `NaN`/`Inf` rejections, Welford `ddof=1` numerical stability, `parse_xvg_file` SHA-256 `source_hash` & invalid UTF-8/missing file errors, or RFC 4180 CSV escaping with optional Excel UTF-8 BOM.
- **Changes**:
  - `crates/molnova-science/src/xvg.rs`: Added `#[cfg(test)] mod tests` with 5 unit tests (`parse_xvg_handles_metadata_bom_comments_scientific_and_default_legends`, `parse_xvg_rejects_empty_bad_columns_and_non_finite_values`, `series_stats_uses_stable_welford_ddof1_and_handles_edge_cases`, `parse_xvg_file_computes_sha256_and_rejects_missing_or_invalid_utf8`, `csv_exporters_apply_bom_rfc4180_escaping_selection_and_metadata`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-science --lib --jobs 2 -- --test-threads=1` -> **PASS** (`38 passed; 0 failed; 0 ignored`, `4.23s` exec / `15.89s` wall via background shell task)
  - `cargo clippy -p molnova-science --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `33.83s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.24s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - Dispatching slower `cargo test` commands via `agent_dispatch_task(agent="shell")` eliminates MCP gateway timeout disconnects and avoids orphaned `target/` lock waiters.
- **Next milestone candidate**:
  - Audit `crates/molnova-io/src/` and `crates/molnova-render/src/` for remaining high-LOC modules with zero inline unit tests (or run `codex review` / `opencode-cli` triage when convenient), and keep consolidating pure-headless `verify_f*` targets if any qualify.
## Run 2026-12-31 — Core Test Coverage: Unit Tests for VolumeGrid & Disk-Backed Slab I/O (`molnova-core::volume`)

- **Base commit**: `9ef971e` (`master`, ahead 2 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: `agent_list_tasks` showed `codex` hit its usage limit (`try again at 11:53 AM`) on an unrelated repo (`gromacs-studio`), so this focused `#[cfg(test)]` slice was executed directly without dispatching `codex`.
- **Diagnosis**:
  - Crate-wide scan of `molnova-core/src`, `molnova-io/src`, and `molnova-render/src` flagged `crates/molnova-core/src/volume.rs` (399 lines, 11 `pub fn`) as having zero inline unit tests covering dimension/overflow/size/length validation, non-finite stats guards, skewed-basis `bounds()`, `read_slab_x`, trilinear `sample_fractional`, or `DiskBacked` file roundtrips.
- **Changes**:
  - `crates/molnova-core/src/volume.rs`: Added `#[cfg(test)] mod tests` with 3 unit tests (`volume_grid_validation_and_non_finite_stats_guards`, `volume_grid_coords_skewed_bounds_slabs_and_trilinear_interpolation`, `volume_grid_disk_backed_roundtrip_and_missing_file_errors`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-core --lib --jobs 2 -- --test-threads=1` -> **PASS** (`24 passed; 0 failed; 0 ignored`, `5.50s`)
  - `cargo clippy -p molnova-core --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `3.16s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.25s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - Checking `agent_list_tasks` before dispatching avoids wasted retries when a shared local CLI agent (`codex`) is rate-limited; `molnova-core` unit test slices complete full build + clippy in under 9 seconds.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-core/src/trajectory.rs` (262 lines, 9 `pub fn`, 0 inline tests) or `crates/molnova-core/src/storage/cache.rs` (345 lines, 24 `pub fn`, 0 inline tests).
## Run 2026-12-31 — Core Test Coverage: Unit Tests for FrameOffsetIndex & Topology-Preserving Frame Apply (`molnova-core::trajectory`)

- **Base commit**: `9de6698` (`master`, ahead 3 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: `agent_list_tasks` showed `codex` remained rate-limited (`try again at 11:53 AM`) and `gemini` CLI deprecated (`client is no longer supported`), so this focused `#[cfg(test)]` slice was executed directly.
- **Diagnosis**:
  - `crates/molnova-core/src/trajectory.rs` (263 lines, 9 `pub fn`) had zero inline unit tests covering monotonic binary-search vs. non-monotonic fallback in `FrameOffsetIndex::frame_for_time_ps`, atomic `save_to_disk` / `load_from_disk` corruption guards, or atomic topology-preserving error rejection in `apply_frame_positions_preserve_topology`.
- **Changes**:
  - `crates/molnova-core/src/trajectory.rs`: Added `#[cfg(test)] mod tests` with 3 unit tests (`frame_offset_index_lookup_monotonic_non_monotonic_and_guards`, `frame_offset_index_disk_roundtrip_and_corruption_rejections`, `apply_frame_positions_preserves_topology_and_rejects_bad_frames_atomically`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-core --lib --jobs 2 -- --test-threads=1` -> **PASS** (`27 passed; 0 failed; 0 ignored`, `8.82s`)
  - `cargo clippy -p molnova-core --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `4.77s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.15s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - All core non-storage domain modules in `molnova-core` (`frustum`, `lod`, `bond`, `volume`, `trajectory`) now carry fast deterministic inline unit tests.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-core/src/storage/cache.rs` (345 lines, 24 `pub fn`, 0 inline tests) covering LRU/budget eviction and hit/miss metrics, or inspect `crates/molnova-core/src/storage/format.rs`.
## Run 2026-12-31 — Core Storage Test Coverage: Unit Tests for CacheBudget, LRU Pinning & TieredTileCache (`molnova-core::storage::cache`)

- **Base commit**: `84ea82d` (`master`, ahead 4 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: No active conflicting jobs in `agent_list_tasks`; executed this focused `#[cfg(test)]` slice directly without unnecessary background agent overhead.
- **Diagnosis**:
  - `crates/molnova-core/src/storage/cache.rs` (346 lines, 24 `pub fn`) had zero inline unit tests covering `CacheBudget` validation/scaling/totals, `CpuTileCache` LRU eviction ordering, pinned selection ROI protection & exhaustion rejection, `unpin`/`clear_and_shrink`/`scene_epoch`, or `TieredTileCache` `reconfigure_budget`/`telemetry`/`release_all`.
- **Changes**:
  - `crates/molnova-core/src/storage/cache.rs`: Added `#[cfg(test)] mod tests` with 3 unit tests (`cache_budget_validation_scaling_and_totals`, `cpu_tile_cache_lru_eviction_pinning_and_scene_invalidation`, `tiered_tile_cache_reconfigure_telemetry_and_release_all`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-core --lib --jobs 2 -- --test-threads=1` -> **PASS** (`30 passed; 0 failed; 0 ignored`, `11.08s`)
  - `cargo clippy -p molnova-core --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `6.48s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.61s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - Verifying `molnova-core::storage::cache` directly with 1024-byte minimum-floor pools exercises exact LRU eviction, pinned-ROI exhaustion, and epoch invalidation in 0.00s.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-core/src/storage/format.rs` (351 lines, 10 `pub fn`, 0 inline tests) or `crates/molnova-core/src/storage/tile.rs` (360 lines, 9 `pub fn`, 0 inline tests).
## Run 2026-12-31 — Core Storage Test Coverage: Unit Tests for `.mnov` Binary Format & Layout Validator (`molnova-core::storage::format`)

- **Base commit**: `3972c0a` (`master`, ahead 5 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: No active conflicting tasks in `agent_list_tasks`; executed this focused `#[cfg(test)]` slice directly without unnecessary background agent overhead.
- **Diagnosis**:
  - `crates/molnova-core/src/storage/format.rs` (352 lines, 10 `pub fn`) had zero inline unit tests covering IEEE 802.3 CRC32 verification, `MnovHeader` 160-byte roundtrip & legacy endian / magic / version / truncation rejections, `TileDirectoryEntry` / `AttributeSidecarDescriptor` roundtrips & `cold_size` clamping, or `validate_directory_layout` overlap / overflow / truncation / atom-sum guards.
- **Changes**:
  - `crates/molnova-core/src/storage/format.rs`: Added `#[cfg(test)] mod tests` with 4 unit tests (`crc32_matches_ieee_802_3_vector_and_detects_mismatch`, `mnov_header_roundtrip_legacy_endian_and_rejections`, `tile_dir_and_sidecar_roundtrip_and_bounds_rejections`, `validate_directory_layout_accepts_valid_and_rejects_overlap_overflow_and_truncation`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-core --lib --jobs 2 -- --test-threads=1` -> **PASS** (`34 passed; 0 failed; 0 ignored`, `1.04s`)
  - `cargo clippy -p molnova-core --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `0.47s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.05s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - Testing binary codecs explicitly against the canonical IEEE 802.3 CRC32 vector (`0xCBF4_3926`) and legacy `endian_tag == 0` ensures strict backward compatibility without relying on disk fixture files.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-core/src/storage/tile.rs` (360 lines, 9 `pub fn`, 0 inline tests) or `crates/molnova-core/src/storage/directory.rs` (469 lines, 19 `pub fn`, 0 inline tests).
## Run 2026-12-31 — Core Storage Test Coverage: Unit Tests for 8B Tile Codecs & Auto-Split Quantization (`molnova-core::storage::tile`)

- **Base commit**: `d46047b` (`master`, ahead 6 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: `agent_list_tasks` showed no active conflicting jobs; executed this focused `#[cfg(test)]` slice directly.
- **Diagnosis**:
  - `crates/molnova-core/src/storage/tile.rs` (361 lines, 9 `pub fn`) had zero inline unit tests covering `HotAtom8B` / `PackedAtomU16` 8-byte codecs, `quantize_u16_clamped` non-finite/zero-scale clamping, `PackedTile::encode_single_tile` validation & coincident-point fallback, or `pack_tiles_auto_split` multi-axis splitting, atom preservation, and `MAX_QUANTIZATION_ERROR_64A` error bounds.
- **Changes**:
  - `crates/molnova-core/src/storage/tile.rs`: Added `#[cfg(test)] mod tests` with 4 unit tests (`hot_atom_and_packed_atom_8byte_codecs_roundtrip`, `quantize_u16_clamped_guards_non_finite_and_zero_scale`, `encode_single_tile_validates_bounds_and_handles_zero_extent`, `pack_tiles_auto_split_preserves_all_atoms_and_error_bounds`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-core --lib --jobs 2 -- --test-threads=1` -> **PASS** (`38 passed; 0 failed; 0 ignored`, `6.98s`)
  - `cargo clippy -p molnova-core --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `3.01s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.53s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - Verifying `pack_tiles_auto_split` with negative coordinates and `1e6` offsets checks both `i64` bucket math and `f64` origin precision recovery against `MAX_QUANTIZATION_ERROR_64A`.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-core/src/storage/directory.rs` (469 lines, 19 `pub fn`, 0 inline tests) or `crates/molnova-core/src/storage/writer.rs` (550 lines, 9 `pub fn`, 0 inline tests).
## Run 2026-12-31 — Core Storage Test Coverage: Unit Tests for TileDirectory, Paged LRU Lookup & Selection Migration (`molnova-core::storage::directory`)

- **Base commit**: `0199dee` (`master`, ahead 7 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: `agent_list_tasks` showed no active conflicting jobs; executed this focused `#[cfg(test)]` slice directly without unnecessary background agent overhead.
- **Diagnosis**:
  - `crates/molnova-core/src/storage/directory.rs` (470 lines, 19 `pub fn`) had zero inline unit tests covering 32-byte `TileRecord` wire codecs and `end_atom_id` overflow guards, `Resident` vs. `Paged` O(log T) binary search parity and bounded LRU eviction, directory contiguity/empty-tile/`tile_id` validation, or `migrate_named_selections` explicit remap enforcement.
- **Changes**:
  - `crates/molnova-core/src/storage/directory.rs`: Added `#[cfg(test)] mod tests` with 4 unit tests (`tile_record_wire_roundtrip_end_atom_id_overflow_and_truncation`, `resident_and_paged_directory_locate_and_reverse_map_match`, `directory_validation_rejects_empty_tile_non_contiguous_and_bad_id`, `migrate_named_selections_enforces_explicit_remap_and_dedups`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-core --lib --jobs 2 -- --test-threads=1` -> **PASS** (`42 passed; 0 failed; 0 ignored`, `6.66s`)
  - `cargo clippy -p molnova-core --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `3.06s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.16s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - Comparing `Resident` and `Paged` directories side-by-side over variable-length tile counts with `page_size = 2` and `max_cached_pages = 2` exercises binary-search parity, reverse `atom_id_for` bounds, and LRU page eviction in under 10 ms.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-core/src/storage/writer.rs` (550 lines, 9 `pub fn`, 0 inline tests) or `crates/molnova-core/src/storage/reader.rs` (456 lines, 8 `pub fn`, 0 inline tests).
## Run 2026-12-31 — Core Storage Test Coverage: Unit Tests for Streaming `.mnov` Writer & Temp Cleanup (`molnova-core::storage::writer`)

- **Base commit**: `b38b140` (`master`, ahead 8 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: `agent_list_tasks` showed no active conflicting jobs; executed this focused `#[cfg(test)]` slice directly without unnecessary background agent overhead.
- **Diagnosis**:
  - `crates/molnova-core/src/storage/writer.rs` (551 lines, 9 `pub fn`) had zero inline unit tests covering lookup-table `fast_crc32` parity with `compute_crc32`, `MnovWriter` streaming batch splitting / peak buffer capping / atomic rename commit / header & directory CRC32, mismatched/non-finite/disk-full rejections preserving existing files across `abort()` and `Drop`, or `cleanup_stale_temps`.
- **Changes**:
  - `crates/molnova-core/src/storage/writer.rs`: Added `#[cfg(test)] mod tests` with 4 unit tests (`fast_crc32_matches_compute_crc32_and_ieee_vector`, `mnov_writer_streams_batches_caps_peak_buffer_and_writes_valid_header`, `mnov_writer_rejects_mismatched_non_finite_and_disk_full_preserving_existing`, `cleanup_stale_temps_removes_only_tmp_and_recovery_logs`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-core --lib --jobs 2 -- --test-threads=1` -> **PASS** (`46 passed; 0 failed; 0 ignored`, `7.22s`)
  - `cargo clippy -p molnova-core --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `3.16s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.67s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - Testing `max_file_bytes` at `header + payload` cleanly hits the `finalize()` disk-full branch (when directory bytes push over the limit), verifying both temp cleanup and existing-file preservation in one deterministic test.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-core/src/storage/reader.rs` (456 lines, 8 `pub fn`, 0 inline tests) to complete full inline test coverage across `molnova-core::storage`.
## Run 2026-12-31 — Core Storage Test Coverage Complete: Unit Tests for `.mnov` Readers (`molnova-core::storage::reader`)

- **Base commit**: `f59d77b` (`master`, ahead 9 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: `agent_list_tasks` showed an active `codex` task running on unrelated workspace `wavecraft`; executed this focused `#[cfg(test)]` slice directly via Local Agent Bridge to avoid contention.
- **Diagnosis**:
  - `crates/molnova-core/src/storage/reader.rs` (457 lines, 8 `pub fn`) was the last remaining untested submodule in `molnova-core::storage`, lacking inline unit tests for `read_mnov_v1` roundtrip & header/CRC/offset rejections and `MnovReader` streaming tile/precise-atom roundtrip, bounds guards, and lazy per-tile CRC32 verification.
- **Changes**:
  - `crates/molnova-core/src/storage/reader.rs`: Added `#[cfg(test)] mod tests` with 4 unit tests (`mnov_v1_roundtrip_preserves_coords_elements_serials_and_sha`, `read_mnov_v1_rejects_truncation_crc_mismatch_and_bad_offsets`, `mnov_reader_roundtrips_tiles_and_precise_atoms_and_checks_bounds`, `mnov_reader_open_and_read_reject_corrupt_header_dir_and_tile_crc`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-core --lib --jobs 2 -- --test-threads=1` -> **PASS** (`50 passed; 0 failed; 0 ignored`, `7.84s`)
  - `cargo clippy -p molnova-core --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `3.20s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.15s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - All 6 submodules of `molnova-core::storage` (`cache.rs`, `format.rs`, `tile.rs`, `directory.rs`, `writer.rs`, `reader.rs`) now have inline unit test suites covering roundtrips, bounds, overflow, and CRC32 corruption paths.
- **Next milestone candidate**:
  - Shift focus to untested high-LOC modules in `molnova-render` (e.g., `crates/molnova-render/src/volume/pipeline.rs`, `crates/molnova-render/src/colors.rs`, `crates/molnova-render/src/bonds.rs`, or `crates/molnova-render/src/volume/isosurface.rs`).
## Run 2026-12-31 — Render Volume Test Coverage: Unit Tests for Marching Cubes Isosurface (`molnova-render::volume::isosurface`)

- **Base commit**: `67fcf9e` (`master`, ahead 10 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: No active conflicting jobs at run start; executed `cargo test -p molnova-render --lib` via background `shell` task (`task_c92c098827f1`) to avoid MCP gateway deadline timeouts during crate compilation.
- **Diagnosis**:
  - `crates/molnova-render/src/volume/isosurface.rs` (395 lines) had zero inline unit tests covering degenerate/uniform volume grids, radial sphere extraction & outward unit gradient normals, VRAM budget capping & cooperative cancellation, or clip-plane restriction.
- **Changes**:
  - `crates/molnova-render/src/volume/isosurface.rs`: Added `#[cfg(test)] mod tests` with 4 unit tests (`degenerate_grid_and_uniform_field_produce_empty_mesh`, `sphere_isosurface_extracts_valid_vertices_and_outward_unit_normals`, `chunked_extraction_enforces_vram_budget_and_cancellation`, `clip_range_restricts_isosurface_geometry`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-render --lib --jobs 2 -- --test-threads=1` -> **PASS** (`41 passed; 0 failed; 1 ignored`, `9.30s` via background `shell` task `task_c92c098827f1`; ignored test is the existing `release perf gate` `gate3_300k_fast_path_50_frames`)
  - `cargo clippy -p molnova-render --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `16.80s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.14s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - Dispatching `molnova-render` tests via background `shell` avoids synchronous MCP timeouts while warming the incremental build cache; subsequent `cargo clippy` finishes in ~17s.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-render/src/colors.rs` (779 lines) or `crates/molnova-render/src/bonds.rs` (651 lines) or `crates/molnova-render/src/volume/mesh.rs` (585 lines).
## Run 2026-12-31 — Render Style Test Coverage: Unit Tests for Palettes, Fallbacks & `AtomStyleMap` (`molnova-render::colors`)

- **Base commit**: `ab8e047` (`master`, ahead 11 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: No active conflicting jobs at run start; executed `cargo test -p molnova-render --lib` via background `shell` task (`task_3bf2cc7d0395`) to avoid MCP gateway deadline timeouts during crate compilation.
- **Diagnosis**:
  - `crates/molnova-render/src/colors.rs` (780 lines) had zero inline unit tests covering sRGB-to-linear conversion, `ColorPalette::ALL` labels, `Representation` mode roundtrip & radius ordering, deterministic residue/chain/unknown-element fallbacks, `AtomStyleMap` selection/hidden/override/solid-color semantics and GPU export, or `resolve_representation_lod` thresholds.
- **Changes**:
  - `crates/molnova-render/src/colors.rs`: Added `#[cfg(test)] mod tests` with 4 unit tests (`srgb_conversion_palettes_and_representation_roundtrip`, `residue_chain_and_element_fallbacks_are_deterministic`, `atom_style_map_selection_hidden_overrides_and_gpu_export`, `resolve_representation_lod_downgrades_large_systems_only`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-render --lib --jobs 2 -- --test-threads=1` -> **PASS** (`45 passed; 0 failed; 1 ignored`, `81.78s` total / `10.74s` exec via background `shell` task `task_3bf2cc7d0395`; ignored test is the existing `release perf gate` `gate3_300k_fast_path_50_frames`)
  - `cargo clippy -p molnova-render --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `17.43s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.90s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - Exercising all 13 `ColorPalette::ALL` variants against a single 3-atom molecule with selected/hidden bits checks every spatial/radial/sequence/OSC palette path for finiteness and `alpha == 1.0` in under 1 ms.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-render/src/bonds.rs` (651 lines) or `crates/molnova-render/src/volume/mesh.rs` (585 lines).
## Run 2026-12-31 — Render Bond Test Coverage: Unit Tests for Layouts & Inference (`molnova-render::bonds`)

- **Base commit**: `ce77314` (`master`, ahead 12 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: No active conflicting jobs at run start; executed `cargo test -p molnova-render --lib` via background `shell` task (`task_e10f8ab3e155`) to avoid MCP gateway deadline timeouts during crate compilation.
- **Diagnosis**:
  - `crates/molnova-render/src/bonds.rs` (652 lines) had zero inline unit tests covering `BondInstance`/`LineVertex` GPU vertex layouts, `infer_bonds_geometric` cutoff/ordering/32-atom window behavior, or `infer_missing_bonds_per_residue` spatial-hash deduplication, bridging unbonded-to-bonded atoms, and non-finite/overlap/H–H/2.15 Å guards.
- **Changes**:
  - `crates/molnova-render/src/bonds.rs`: Added `#[cfg(test)] mod tests` with 5 unit tests (`bond_instance_and_line_vertex_layouts_match_shader_contract`, `infer_bonds_geometric_respects_cutoff_and_ordering`, `infer_bonds_geometric_respects_32_atom_window`, `infer_missing_bonds_spatial_hash_dedups_and_bridges_unbonded_to_bonded`, `infer_missing_bonds_guards_non_finite_overlap_hh_and_max_distance`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-render --lib --jobs 2 -- --test-threads=1` -> **PASS** (`50 passed; 0 failed; 1 ignored`, `13.37s` total / `9.74s` exec via background `shell` task `task_e10f8ab3e155`; ignored test is the existing `release perf gate` `gate3_300k_fast_path_50_frames`)
  - `cargo clippy -p molnova-render --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `15.82s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`, `0.24s`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - `AtomBuffer::push` rejects `NaN`/`Inf` coordinates at insertion time; to unit-test downstream non-finite guards inside `infer_missing_bonds_per_residue`, push finite coordinates first and then mutate `mol.atoms.positions` directly.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-render/src/volume/mesh.rs` (585 lines) or `crates/molnova-render/src/volume/pipeline.rs` (799 lines).
## Run 2026-12-31 — Render Volume Mesh Test Coverage: Colormaps, Dual-Cube Guards & Taubin Smoothing (`molnova-render::volume::mesh`)

- **Base commit**: `4a9cfa6` (`master`, ahead 13 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: No active conflicting jobs at run start; executed `cargo test -p molnova-render --lib` via background `shell` task (`task_128b5538359c`) to avoid MCP gateway deadline timeouts during MSVC linking.
- **Diagnosis**:
  - `crates/molnova-render/src/volume/mesh.rs` (586 lines) had zero inline unit tests covering `VolumeMeshVertex` layout, `SurfaceColorMap` labels/clamping/ESP symmetry, `sample_grid_world` trilinear interpolation & singular-basis guard, `grid_world_aabb` / `verify_dual_cube_overlap` guards, or `CpuVolumeMesh::{bounds, merge, smooth_taubin}`.
- **Changes**:
  - `crates/molnova-render/src/volume/mesh.rs`: Added `#[cfg(test)] mod tests` with 4 unit tests (`surface_colormap_labels_clamping_and_esp_symmetry`, `sample_grid_world_interpolates_orthogonal_and_rejects_singular_basis`, `grid_world_aabb_and_dual_cube_overlap_guards`, `cpu_volume_mesh_bounds_merge_and_taubin_smoothing`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-render --lib --jobs 2 -- --test-threads=1` -> **PASS** (`54 passed; 0 failed; 1 ignored`, `180.07s` total / `9.79s` exec via background `shell` task `task_128b5538359c`; ignored test is the existing `release perf gate` `gate3_300k_fast_path_50_frames`)
  - `cargo clippy -p molnova-render --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `47.37s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - MSVC `link.exe` on `molnova-render` test binary can consume ~1.1 GB RAM and ~2.5 min under load; using `agent_dispatch_task(agent="shell", timeout_ms=300000)` prevents gateway drops cleanly.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-render/src/volume/pipeline.rs` (799 lines).
## Run 2026-12-31 — Render Volume Pipeline Test Coverage: Slice Quad & Shader Layouts (`molnova-render::volume::pipeline`)

- **Base commit**: `9a55921` (`master`, ahead 14 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: No active conflicting jobs at run start; executed `cargo test -p molnova-render --lib` via background `shell` task (`task_ff116b8bf120`) to avoid MCP gateway deadline timeouts.
- **Diagnosis**:
  - `crates/molnova-render/src/volume/pipeline.rs` (800 lines) had zero inline unit tests covering `VolumeSliceVertex`/`SliceUniforms` WGSL layout sizes or `build_slice_quad` across orthogonal/clamped/triclinic volume grids.
- **Changes**:
  - `crates/molnova-render/src/volume/pipeline.rs`: Added `#[cfg(test)] mod tests` with 3 unit tests (`slice_vertex_and_uniform_layouts_match_shader_contract`, `build_slice_quad_handles_axes_clamping_and_uvs`, `build_slice_quad_supports_triclinic_basis_vectors`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-render --lib --jobs 2 -- --test-threads=1` -> **PASS** (`57 passed; 0 failed; 1 ignored`, `57.98s` total / `9.85s` exec via background `shell` task `task_ff116b8bf120`; ignored test is the existing `release perf gate` `gate3_300k_fast_path_50_frames`)
  - `cargo clippy -p molnova-render --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `14.77s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - Every source file `>= 350` lines in both `molnova-core` and `molnova-render` now has inline `#[cfg(test)]` coverage.
- **Next milestone candidate**:
  - Shift focus to untested high-LOC modules in `molnova-science` (`volumetric_analysis.rs`, `advanced_analysis/md_metrics.rs`, `osc/classification.rs`, `advanced_analysis/osc.rs`) or `molnova-compat` (`cube.rs`, `lammps.rs`, `mrc.rs`, `trr.rs`, `selection_dsl.rs`).
## Run 2026-12-31 — Science Volumetric Analysis Test Coverage: ESP Descriptors, RDG Scatter & 2D Slices (`molnova-science::volumetric_analysis`)

- **Base commit**: `e6a865a` (`master`, ahead 15 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: No active conflicting jobs at run start; executed `cargo test -p molnova-science --lib` (`task_954e80239039`) and `cargo clippy` (`task_e173e0b30658`) via background `shell` tasks to avoid synchronous MCP gateway timeouts.
- **Diagnosis**:
  - `crates/molnova-science/src/volumetric_analysis.rs` (414 lines) had zero inline unit tests covering `analyze_esp_surface` (tiny/singular/missing-isosurface errors, Multiwfn descriptors & `nu_balance <= 0.25`, non-maximum suppression `>= 1.2 Å`, shifted/mismatched `esp` grid inverse-basis path), `extract_rdg_scatter` filtering & dimension checks, or `extract_volume_slice` axis clamping & min/max stats.
- **Changes**:
  - `crates/molnova-science/src/volumetric_analysis.rs`: Added `#[cfg(test)] mod tests` with 5 unit tests (`analyze_esp_surface_rejects_tiny_singular_and_missing_isosurface`, `analyze_esp_surface_computes_consistent_descriptors_and_extrema`, `analyze_esp_surface_supports_shifted_mismatched_esp_grid`, `extract_rdg_scatter_filters_and_rejects_mismatched_dims`, `extract_volume_slice_handles_all_axes_and_clamping`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-science --lib --jobs 2 -- --test-threads=1` -> **PASS** (`43 passed; 0 failed; 0 ignored`, `5.00s` exec via background `shell` task `task_954e80239039`)
  - `cargo clippy -p molnova-science --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `1.45s` cached via `task_e173e0b30658`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - `cargo test -p molnova-science --lib` compiles upstream/dev dependencies including `molnova-render`, `molnova-compat`, and `molnova-app` on a cold cache; dispatch it via background `shell` with `timeout_ms: 300000` (not `180000`) to avoid mid-link timeouts.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-science/src/advanced_analysis/md_metrics.rs` (648 lines) or `crates/molnova-science/src/osc/classification.rs` (549 lines).
## Run 2026-12-31 — Science MD Metrics Test Coverage: Rg, PBC MSD, Geometry Series, Density & RDF (`molnova-science::advanced_analysis::md_metrics`)

- **Base commit**: `1b210db` (`master`, ahead 16 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: No active conflicting jobs at run start; executed `cargo test -p molnova-science --lib` (`task_5b266ae7eb3d`) and `cargo clippy` (`task_3b308d6a9029`) via background `shell` tasks to avoid synchronous MCP gateway timeouts.
- **Diagnosis**:
  - `crates/molnova-science/src/advanced_analysis/md_metrics.rs` (649 lines) had zero inline unit tests covering `NonCovalentKind::label`, `compute_rg_series` analytical dumbbell & index restoration, `compute_msd_and_diffusion` PBC unwrapping & linear fit, `compute_geom_time_series` distance/angle/dihedral & histogram, or `compute_density_profile` / `compute_rdf_with_cn` PBC wrapping & minimum-image coordination numbers.
- **Changes**:
  - `crates/molnova-science/src/advanced_analysis/md_metrics.rs`: Added `#[cfg(test)] mod tests` with a lightweight `MockTraj` and 5 unit tests (`non_covalent_kind_labels_are_non_empty`, `compute_rg_series_matches_analytical_two_atom_dumbbell`, `compute_msd_unwraps_pbc_jumps_and_fits_linear_diffusion`, `compute_geom_time_series_computes_distance_angle_dihedral_and_histogram`, `compute_density_profile_and_rdf_respect_pbc_and_errors`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-science --lib --jobs 2 -- --test-threads=1` -> **PASS** (`48 passed; 0 failed; 0 ignored`, `89.57s` total / `3.94s` exec via background `shell` task `task_5b266ae7eb3d`)
  - `cargo clippy -p molnova-science --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `23.46s` via `task_3b308d6a9029`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - A minimal in-memory `MockTraj: Trajectory` implementation unlocks fast deterministic unit tests for every trajectory-consuming analysis function without touching fixture files on disk.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-science/src/osc/classification.rs` (549 lines) or `crates/molnova-science/src/advanced_analysis/osc.rs` (811 lines).
## Run 2027-01-01 — Science OSC Classification Test Coverage via `codex-cli` (`molnova-science::osc::classification`)

- **Base commit**: `a7704fa` (`master`, ahead 17 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_e15b98ddca36`, `472.9s`, `87,196` tokens, exit `0`) to author the `#[cfg(test)]` suite and run `cargo test` + `cargo clippy`. Independently verified diff cleanliness, `verify_version_sync.py`, and prebuilt `verify_security`.
- **Diagnosis**:
  - `crates/molnova-science/src/osc/classification.rs` (549 lines) had zero inline unit tests covering rule parsing, conflict policies, residue/atom-name matching, prefix handling, solvent/unknown classification, VDW radii, JSON roundtrip, or empty/invalid boundary cases.
- **Changes**:
  - `crates/molnova-science/src/osc/classification.rs`: Appended `#[cfg(test)] mod tests` (`+280` lines, CRLF preserved, single hunk at line 550) with 14 unit tests covering all core pure-CPU classification logic and boundary cases. Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-science --lib --jobs 2 -- --test-threads=1` -> **PASS** (`62 passed; 0 failed; 0 ignored`, verified by `codex-cli` `task_e15b98ddca36`)
  - `cargo clippy -p molnova-science --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, verified by `codex-cli` `task_e15b98ddca36`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - `codex-cli` handles self-contained `#[cfg(test)]`-only vertical slices cleanly with zero unrelated churn and CRLF preservation; verify its diff is a single `#[cfg(test)]` hunk before committing.
- **Next milestone candidate**:
  - Dispatch `codex-cli` for `crates/molnova-science/src/advanced_analysis/osc.rs` (811 lines) or `crates/molnova-compat/src/cube.rs` (576 lines).
## Run 2027-01-01 — Science Advanced OSC Analysis Test Coverage via `codex-cli` (`molnova-science::advanced_analysis::osc`)

- **Base commit**: `51de948` (`master`, ahead 18 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_b7b902dd6581`, queued at pos 3 then executed cleanly in `609.5s`, `113,640` tokens, exit `0`) to author the `#[cfg(test)]` suite and run `cargo test` + `cargo clippy`. Independently verified diff cleanliness, `verify_version_sync.py`, and prebuilt `verify_security`.
- **Diagnosis**:
  - `crates/molnova-science/src/advanced_analysis/osc.rs` (811 lines) was the last remaining source file `>= 350` lines in `molnova-science` with zero inline unit tests covering role matching, PCA core extraction, Herman orientation histograms, domain invariants, dimer analysis, and error guards.
- **Changes**:
  - `crates/molnova-science/src/advanced_analysis/osc.rs`: Appended `#[cfg(test)] mod tests` (`+203` lines, CRLF preserved, single hunk at line 812) with 7 unit tests. Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-science --lib --jobs 2 -- --test-threads=1` -> **PASS** (`68 passed; 0 failed; 0 ignored`, verified by `codex-cli` `task_b7b902dd6581`)
  - `cargo clippy -p molnova-science --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, verified by `codex-cli` `task_b7b902dd6581`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - Every source file `>= 350` lines across `molnova-core`, `molnova-render`, and `molnova-science` now has inline `#[cfg(test)]` coverage.
- **Next milestone candidate**:
  - Shift focus to `molnova-compat` untested high-LOC modules: dispatch `codex-cli` for `crates/molnova-compat/src/cube.rs` (576 lines), `crates/molnova-compat/src/lammps.rs` (517 lines), or `crates/molnova-compat/src/selection_dsl.rs` (820 lines).
## Run 2027-01-01 — Compat Gaussian CUBE Test Coverage (`molnova-compat::cube`)

- **Base commit**: `db46e3e` (`master`, ahead 19 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Prior queued `codex-cli` task (`task_85bbea0c46aa`) hit usage limit (`try again at 5:06 AM`) with zero changes; fell back to direct implementation + background `shell` gates (`task_11006129d3d2` and `task_32e5cf35a11c`).
- **Diagnosis**:
  - `crates/molnova-compat/src/cube.rs` (577 lines) had zero inline unit tests covering Bohr↔Å scaling, negative-`N_i` Ångström mode, `natoms < 0` MO multi-line headers, malformed/truncated/non-finite error guards, security limits (`natoms > 10M` and `total_voxels > MAX_SAFE_VOXEL_COUNT`), `write_cube` roundtrip, or `parse_cube_streaming_to_disk` Welford statistics.
- **Changes**:
  - `crates/molnova-compat/src/cube.rs`: Appended `#[cfg(test)] mod tests` (`+156` lines) with 5 unit tests (`parse_and_write_cube_roundtrip_bohr_and_angstrom`, `parse_cube_handles_negative_natoms_mo_header_and_multi_line_indices`, `parse_cube_rejects_empty_truncated_and_non_finite_inputs`, `parse_cube_enforces_atom_and_voxel_security_limits`, `parse_cube_streaming_to_disk_matches_in_memory_and_cleans_up`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-compat --lib --jobs 2 -- --test-threads=1` -> **PASS** (`17 passed; 0 failed; 0 ignored`, `91.83s` total / `7.32s` exec via background `shell` task `task_11006129d3d2`)
  - `cargo clippy -p molnova-compat --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `23.08s` via `task_32e5cf35a11c`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - When `codex-cli` hits quota limits, fall back immediately to direct execution without stalling the scheduled iteration.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-compat/src/lammps.rs` (517 lines) or `crates/molnova-compat/src/selection_dsl.rs` (820 lines).
## Run 2027-01-01 — Compat LAMMPS Dump/Data Test Coverage via `codex-cli` (`molnova-compat::lammps`)

- **Base commit**: `b509cb4` (`master`, ahead 20 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_e577151dc1cd`, `551.4s`, `83,772` tokens, exit `0`) after quota reset to author the `#[cfg(test)]` suite and run `cargo test` + `cargo clippy`. Independently verified diff cleanliness, `verify_version_sync.py`, and prebuilt `verify_security`.
- **Diagnosis**:
  - `crates/molnova-compat/src/lammps.rs` (517 lines) had zero inline unit tests covering LAMMPS dump/data parsing, triclinic box tilt conversions, atom ID remapping, scaled/unwrapped coordinates, element type mapping, malformed/empty error guards, or frame boundary invariants.
- **Changes**:
  - `crates/molnova-compat/src/lammps.rs`: Appended `#[cfg(test)] mod tests` (`+112` lines, single hunk at line 518) with 6 unit tests. Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-compat --lib --jobs 2 -- --test-threads=1` -> **PASS** (`23 passed; 0 failed; 0 ignored`, verified by `codex-cli` `task_e577151dc1cd`)
  - `cargo clippy -p molnova-compat --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, verified by `codex-cli` `task_e577151dc1cd`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - `codex-cli` automatically falls back from `pwsh.exe` (error 1920) to `cmd.exe` cleanly and keeps test diffs strictly single-hunk `#[cfg(test)]`-only.
- **Next milestone candidate**:
  - Dispatch `codex-cli` for `crates/molnova-compat/src/selection_dsl.rs` (820 lines) to cover parser precedence, recursion limits, element/residue/distance predicates, and malformed expression errors.
## Run 2027-01-01 — Compat Selection DSL Test Coverage via `codex-cli` (`molnova-compat::selection_dsl`)

- **Base commit**: `178aeb0` (`master`, ahead 21 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_6af8e4471097`, `391.5s`, `63,780` tokens, exit `0`) to author the `#[cfg(test)]` suite and run `cargo test` + `cargo clippy`. Independently verified diff cleanliness, `verify_version_sync.py`, and prebuilt `verify_security`.
- **Diagnosis**:
  - `crates/molnova-compat/src/selection_dsl.rs` (820 lines) had zero inline unit tests covering operator precedence, parentheses, recursion depth limits, element/residue/atom-name/chain/distance predicates, boolean combinators, empty/whitespace input, or malformed expression errors.
- **Changes**:
  - `crates/molnova-compat/src/selection_dsl.rs`: Appended `#[cfg(test)] mod tests` (`+141` lines, CRLF preserved, single hunk at line 821) with 5 unit tests. Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-compat --lib --jobs 2 -- --test-threads=1` -> **PASS** (`28 passed; 0 failed; 0 ignored`, verified by `codex-cli` `task_6af8e4471097`)
  - `cargo clippy -p molnova-compat --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, verified by `codex-cli` `task_6af8e4471097`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Edge case discovered**:
  - The selection DSL currently has no positive `index` predicate; `index 2` is rejected as `SelectionError::SyntaxError`. Recorded directly in the new test.
- **Next milestone candidate**:
  - Survey remaining untested `>= 350`-line modules in `crates/molnova-compat/src/` and `crates/molnova-io/src/`, and dispatch the highest-ROI slice to `codex-cli`.
## Run 2027-01-01 — Compat Format Registry Test Coverage (`molnova-compat::registry`)

- **Base commit**: `4036a56` (`master`, ahead 22 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Prior queued `codex-cli` task (`task_e8b9be26cee9`) hit usage limit (`try again at 11:13 AM`) with zero changes; fell back to direct implementation + background `shell` gates (`task_9b0311e9fb75` and `task_158e3f746986`).
- **Diagnosis**:
  - `crates/molnova-compat/src/registry.rs` (822 lines) had zero inline unit tests covering the 19-format registry, binary magic precedence (`TRR` BE/LE `1993`, `DCD` `CORD`, `MRC` `MAP `), text signature detection, case-insensitive extension fallback, capability matrix, cancellation (`AtomicBool`), unknown-format errors, or XYZ import dispatch.
- **Changes**:
  - `crates/molnova-compat/src/registry.rs`: Appended `#[cfg(test)] mod tests` (`+189` lines) with 5 unit tests (`registered_formats_and_summary_cover_all_known_formats`, `detect_with_magic_prefers_binary_signatures_over_extension`, `detect_text_signatures_and_extension_fallback`, `capabilities_reflect_format_contract`, `import_helpers_handle_cancel_unknown_and_xyz_dispatch`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-compat --lib --jobs 2 -- --test-threads=1` -> **PASS** (`33 passed; 0 failed; 0 ignored`, `47.11s` total / `5.91s` exec via background `shell` task `task_9b0311e9fb75`)
  - `cargo clippy -p molnova-compat --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `36.55s` via `task_158e3f746986`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Pattern learned**:
  - `ParseSummary` exposes `atom_count` (not `atoms_parsed`); keep progress closures non-overlapping across sequential mutable borrows.
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-compat/src/trr.rs` (677 lines) or `crates/molnova-compat/src/macros.rs` (504 lines).
## Run 2027-01-01 — Compat JSON Macro Sandbox Test Coverage (`molnova-compat::macros`)

- **Base commit**: `fcb9cc5` (`master`, ahead 23 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Implemented directly (`codex-cli` quota reset window is `11:13 AM`) and ran background `shell` gates (`task_0607c7bdc99a` and `task_e76032a007a0`).
- **Diagnosis**:
  - `crates/molnova-compat/src/macros.rs` (505 lines) is a security-critical declarative JSON macro engine (`load`/`select`/`view`/`export`) with zero inline unit tests covering script size/schema/whitelist validation, sandbox path traversal guards, side-effect confirmation gating, deterministic transcript hashing, zoom clamping, or end-to-end sandbox load/select/export.
- **Changes**:
  - `crates/molnova-compat/src/macros.rs`: Appended `#[cfg(test)] mod tests` (`+153` lines) with 5 unit tests (`parse_macro_script_validates_schema_size_limits_and_whitelist`, `validate_sandbox_path_blocks_traversal_and_absolute_paths`, `execute_macro_script_enforces_side_effect_confirmation_gate`, `execute_macro_script_is_deterministic_and_handles_view_clamping`, `execute_macro_script_end_to_end_load_select_export_in_sandbox`). Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-compat --lib --jobs 2 -- --test-threads=1` -> **PASS** (`38 passed; 0 failed; 0 ignored`, `15.24s` total / `5.91s` exec via `task_0607c7bdc99a`)
  - `cargo clippy -p molnova-compat --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `3.46s` via `task_e76032a007a0`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-compat/src/trr.rs` (677 lines) or `crates/molnova-compat/src/mrc.rs` (420 lines).
## Run 2027-01-01 — Compat TRR Trajectory Test Coverage via `codex-cli` (`molnova-compat::trr`)

- **Base commit**: `1b28b1f` (`master`, ahead 24 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_b3d93f8dc52e`, `550.7s`, `63,750` tokens, exit `0`) to author the `#[cfg(test)]` suite and run `cargo test` + `cargo clippy`. Independently verified diff cleanliness, `verify_version_sync.py`, and prebuilt `verify_security`.
- **Diagnosis**:
  - `crates/molnova-compat/src/trr.rs` (677 lines) had zero inline unit tests covering TRR header parsing, float32/float64 precision detection, nm→Å conversion, triclinic box matrices, indexed random frame access, or truncated/invalid-magic/out-of-bounds error guards.
- **Changes**:
  - `crates/molnova-compat/src/trr.rs`: Appended `#[cfg(test)] mod tests` (`+143` lines, CRLF preserved, single hunk at line 678) with 4 unit tests. Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-compat --lib --jobs 2 -- --test-threads=1` -> **PASS** (`42 passed; 0 failed; 0 ignored`, verified by `codex-cli` `task_b3d93f8dc52e`)
  - `cargo clippy -p molnova-compat --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, verified by `codex-cli` `task_b3d93f8dc52e`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-compat/src/mrc.rs` (420 lines), `mol2.rs` (349 lines), or `phi.rs` (315 lines).
## Run 2027-01-01 — Compat MRC/CCP4 Signature Fix & Test Coverage via `codex-cli` (`molnova-compat::mrc`)

- **Base commit**: `3e1b94e` (`master`, ahead 25 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_56cd75fdc3ba`, `334.3s`, `64,911` tokens, exit `0`), which authored 7 unit tests and uncovered a real production bug (`parse_mrc_detailed` did not validate `bytes[208..212]` `MAP ` signature). Added a minimal 9-line backward-compatible signature guard (allowing `b"MAP "` and legacy zero-filled `[0,0,0,0]`, rejecting corrupted signatures) and verified via background `shell` gates (`task_2b24c8d2eac5` and `task_06d69382712c`).
- **Changes**:
  - `crates/molnova-compat/src/mrc.rs` (`+259` lines, CRLF normalized): Added `MAP ` signature validation in `parse_mrc_detailed` and appended `#[cfg(test)] mod tests` with 7 unit tests covering MRC/CCP4 header parsing, LE/BE endian detection, modes 0/1/2/6, `MAPC/MAPR/MAPS` axis permutation, origin/cell spacing, truncation, invalid axes, oversized grid guard, unsupported mode, and invalid signature.
- **Gate results**:
  - `cargo test -p molnova-compat --lib --jobs 2 -- --test-threads=1` -> **PASS** (`49 passed; 0 failed; 0 ignored`, `99.95s` total / `5.98s` exec via `task_2b24c8d2eac5`)
  - `cargo clippy -p molnova-compat --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `21.03s` via `task_06d69382712c`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`)
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-compat/src/mol2.rs` (349 lines), `phi.rs` (315 lines), or `xyz.rs` (261 lines).
## Run 2027-01-01 — Compat MOL2 Test Coverage via `codex-cli` (`molnova-compat::mol2`)

- **Base commit**: `151d439` (`master`, ahead 26 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_936c2bdd1665`, `446.1s`, `64,437` tokens, exit `0`) to author the `#[cfg(test)]` suite and run `cargo test` + `cargo clippy`. Normalized CRLF, verified single `+#[cfg(test)]` hunk, and ran `verify_version_sync.py` + prebuilt `verify_security`.
- **Diagnosis**:
  - `crates/molnova-compat/src/mol2.rs` (349 lines) had zero inline unit tests covering TRIPOS section parsing, bond order mapping (`1/2/3/ar/am`), non-contiguous atom ID remapping, partial charges, Sybyl element inference, or malformed/truncated/non-finite input guards.
- **Changes**:
  - `crates/molnova-compat/src/mol2.rs`: Appended `#[cfg(test)] mod tests` (`+135` lines, CRLF normalized, single hunk at line 350) with 5 unit tests. Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-compat --lib --jobs 2 -- --test-threads=1` -> **PASS** (`54 passed; 0 failed; 0 ignored`, verified by `codex-cli` `task_936c2bdd1665`)
  - `cargo clippy -p molnova-compat --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, verified by `codex-cli` `task_936c2bdd1665`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-compat/src/phi.rs` (315 lines) or `crates/molnova-compat/src/xyz.rs` (261 lines) to finish `molnova-compat`'s remaining untested modules.
## Run 2027-01-01 — Compat DelPhi PHI Test Coverage via `codex-cli` (`molnova-compat::phi`)

- **Base commit**: `54b7505` (`master`, ahead 27 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_d9e594d706fb`, `479.2s`, `72,205` tokens, exit `0`) to author the `#[cfg(test)]` suite and run `cargo test` + `cargo clippy`. Independently verified single `+#[cfg(test)]` hunk, CRLF preservation, `verify_version_sync.py`, and prebuilt `verify_security`.
- **Diagnosis**:
  - `crates/molnova-compat/src/phi.rs` (315 lines) had zero inline unit tests covering DelPhi/UHBD/Grasp PHI binary parsing variants, LE/BE endianness, coordinate conversion, non-finite handling, Fortran record framing, or oversized-grid/truncation guards.
- **Changes**:
  - `crates/molnova-compat/src/phi.rs`: Appended `#[cfg(test)] mod tests` (`+194` lines, CRLF preserved, single hunk at line 316) with 6 unit tests. Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-compat --lib --jobs 2 -- --test-threads=1` -> **PASS** (`60 passed; 0 failed; 0 ignored`, verified by `codex-cli` `task_d9e594d706fb`)
  - `cargo clippy -p molnova-compat --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, verified by `codex-cli` `task_d9e594d706fb`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-compat/src/xyz.rs` (261 lines) to close out `molnova-compat`'s remaining untested parsers, then move to `molnova-science/src/xvg.rs` or `molnova-core/src/bond.rs`.
## Run 2027-01-01 — Compat XYZ Test Coverage via `codex-cli` (`molnova-compat::xyz`)

- **Base commit**: `c63bca7` (`master`, ahead 28 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_0f1cf06edd07`, `413.5s`, `51,088` tokens, exit `0`) to author the `#[cfg(test)]` suite and run `cargo test` + `cargo clippy`. Independently verified single `+#[cfg(test)]` hunk, CRLF preservation, `verify_version_sync.py`, and prebuilt `verify_security`.
- **Diagnosis**:
  - `crates/molnova-compat/src/xyz.rs` (261 lines) had zero inline unit tests covering single/multi-frame parsing, element symbols/atomic numbers, CRLF/whitespace tolerance, non-finite coordinates, truncation/count mismatch, empty input, oversized-line limits, or malformed tokens.
- **Changes**:
  - `crates/molnova-compat/src/xyz.rs`: Appended `#[cfg(test)] mod tests` (`+108` lines, CRLF preserved, single hunk at line 262) with 7 unit tests. Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-compat --lib --jobs 2 -- --test-threads=1` -> **PASS** (`67 passed; 0 failed; 0 ignored`, verified by `codex-cli` `task_0f1cf06edd07`)
  - `cargo clippy -p molnova-compat --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, verified by `codex-cli` `task_0f1cf06edd07`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Next milestone candidate**:
  - Pivot to `crates/molnova-science/src/xvg.rs` or `crates/molnova-core/src/bond.rs` for boundary unit tests now that `molnova-compat`'s primary parsers (`macros`, `trr`, `mrc`, `mol2`, `phi`, `xyz`) all have direct inline coverage.
## Run 2027-01-01 — Science Non-Covalent Interaction Test Coverage via `codex-cli` (`molnova-science::advanced_analysis::noncovalent`)

- **Base commit**: `adfac53` (`master`, ahead 29 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_a59b2a025316`, `573.9s`, `110,913` tokens, exit `0`) to author the `#[cfg(test)]` suite and run `cargo test` + `cargo clippy`. Independently verified single `+#[cfg(test)]` hunk, CRLF preservation, `verify_version_sync.py`, and prebuilt `verify_security`.
- **Diagnosis**:
  - `crates/molnova-science/src/advanced_analysis/noncovalent.rs` (308 lines) was the largest untested module across `molnova-science` and `molnova-core` (both `xvg.rs` and `bond.rs` already had `#[cfg(test)]`).
  - Edge case noted for future backlog: when a PBC box length is smaller than ~`3 * cell_size`, the spatial hash could miss cross-boundary contacts.
- **Changes**:
  - `crates/molnova-science/src/advanced_analysis/noncovalent.rs`: Appended `#[cfg(test)] mod tests` (`+161` lines, CRLF preserved, single hunk at line 308) with 4 unit tests covering hydrogen bonds, halogen bonds, chalcogen locks, distance/angle cutoff boundaries, orthogonal PBC minimum-image behavior, and empty/degenerate inputs. Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-science --lib --jobs 2 -- --test-threads=1` -> **PASS** (`72 passed; 0 failed; 0 ignored`, verified by `codex-cli` `task_a59b2a025316`)
  - `cargo clippy -p molnova-science --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, verified by `codex-cli` `task_a59b2a025316`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-science/src/osc/pi_stacking.rs` (287 lines), `phase_domain.rs` (249 lines), `crates/molnova-core/src/storage/prefetch.rs` (238 lines), or `crates/molnova-core/src/molecule.rs` (236 lines).
## Run 2027-01-02 — Science OSC Pi-Stacking Test Coverage via `codex-cli` (`molnova-science::osc::pi_stacking`)

- **Base commit**: `dfa8a6a` (`master`, ahead 30 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_b3a0dafb3bb9`, `600.3s` outer wrapper timeout after printing completion, `83,101` tokens) to author the `#[cfg(test)]` suite. Independently verified single `+#[cfg(test)]` hunk, CRLF preservation, `cargo test`, `cargo clippy`, `verify_version_sync.py`, and prebuilt `verify_security`.
- **Diagnosis**:
  - `crates/molnova-science/src/osc/pi_stacking.rs` (287 lines) had zero inline unit tests covering ring-plane extraction, parallel/slipped/T-shaped stacking classification, cutoff boundaries, orthorhombic PBC minimum-image behavior, or invalid/degenerate geometry.
  - Confirmed boundary behavior: the API performs geometry-only plane/normal analysis without validating chemical aromaticity or exposing a separate dihedral field (non-aromatic point sets are accepted).
- **Changes**:
  - `crates/molnova-science/src/osc/pi_stacking.rs`: Appended `#[cfg(test)] mod tests` (`+222` lines, CRLF preserved, single hunk at line 288) with 4 unit tests. Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-science --lib --jobs 2 -- --test-threads=1` -> **PASS** (`76 passed; 0 failed; 0 ignored`, `5.55s`)
  - `cargo clippy -p molnova-science --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, `0.93s`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-science/src/osc/phase_domain.rs` (249 lines), `crates/molnova-core/src/storage/prefetch.rs` (238 lines), or `crates/molnova-core/src/molecule.rs` (236 lines).
## Run 2027-01-02 — Science OSC Phase-Domain Test Coverage via `codex-cli` (`molnova-science::osc::phase_domain`)

- **Base commit**: `2a16d57` (`master`, ahead 31 of `origin/master`, version frozen at `v4.3.6`)
- **Local CLI Agents**: Dispatched `codex-cli` (`task_14f3e38897f0`, `504.6s`, `65,959` tokens, exit `0`) to author the `#[cfg(test)]` suite and run `cargo test` + `cargo clippy`. Independently verified single `+#[cfg(test)]` hunk, `verify_version_sync.py`, and prebuilt `verify_security`.
- **Diagnosis**:
  - `crates/molnova-science/src/osc/phase_domain.rs` (249 lines) had zero inline unit tests covering grid contact counting, fraction/purity/domain-size invariants, PBC minimum-image contact, empty/label-mismatch errors, or degenerate parameters.
  - Confirmed edge cases: zero/negative grid parameters are accepted without panicking rather than rejected; domain size is a per-label radius-of-gyration proxy (no explicit connected-component segmentation is exposed).
- **Changes**:
  - `crates/molnova-science/src/osc/phase_domain.rs`: Appended `#[cfg(test)] mod tests` (`+157` lines, single hunk at line 250) with 6 unit tests. Zero production logic changes.
- **Gate results**:
  - `cargo test -p molnova-science --lib --jobs 2 -- --test-threads=1` -> **PASS** (`82 passed; 0 failed; 0 ignored`, verified by `codex-cli` `task_14f3e38897f0`)
  - `cargo clippy -p molnova-science --lib --tests --jobs 2 -- -D warnings` -> **PASS** (0 warnings, verified by `codex-cli` `task_14f3e38897f0`)
  - `python -X utf8 scripts/verify_version_sync.py` -> **PASS** (all 9 declarations at `4.3.6`)
  - `verify_security` -> **PASS** (`6 passed; 0 failed; 0 ignored`, `0.01s`; prebuilt `target\debug\deps\verify_security-58610d80ca33364c.exe`, zero production code changed)
- **Next milestone candidate**:
  - Add targeted unit tests for `crates/molnova-core/src/storage/prefetch.rs` (238 lines), `crates/molnova-core/src/molecule.rs` (236 lines), or `crates/molnova-science/src/osc/endgroup.rs` (185 lines).
