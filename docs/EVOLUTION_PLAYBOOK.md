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
