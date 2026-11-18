# MolNova v4.2 MVP Comprehensive Gate (F4-05)

## Gate Scope
1. **Real 321,554-Atom PDB E2E**: Open `ydw-PM6-FClFCl.pdb` -> GPU upload & sphere rendering -> camera orbit/pan/zoom -> GPU `AtomId` picking -> distance/angle/dihedral measurement -> `.mproj` atomic save/reload -> PNG & CSV export.
2. **Real 69,110-Atom GRO E2E**: Open `FClFCl_md2.gro` -> Fit bounds -> `UnitCell` box display -> PNG export.
3. **Resilience & Boundaries**: Window resize / 0x0 minimize / invalid file load recovery without losing active scene or crashing.
4. **Static & Suite Gates**: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` all exit 0.
