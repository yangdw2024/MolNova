# OSC Morphology Analysis Reproducibility & Parameter Sensitivity Guide

This document provides reproducible test commands, standard fixtures, and parameter-sensitivity guidelines for MolNova's Organic Solar Cell (OSC) morphology analysis suite (`molnova-science`: `osc::*` and `advanced_analysis::*`).

## 1. Reproducible Standard Test Data & Commands

All core OSC metrics are locked by deterministic unit and integration tests using bundled fixtures in `tests/fixtures/trajectory/`:

```bash
# 1. Deterministic OSC stacking, endgroup orientation, and 3D voxel phase tests
cargo test -p molnova-science --lib

# 2. Cross-PBC boundary oracle & end-to-end provenance (GRO + XTC -> OSC -> CSV/PNG)
cargo test -p molnova-science --lib science_metrics_tests
cargo test -p molnova-app --lib science_end_to_end_tests
cargo test -p molnova-science --test verify_f6_03
```

## 2. Algorithm Summary & Physical Definitions

| Metric | Module | Physical Definition | Output Unit |
| :--- | :--- | :--- | :--- |
| **Conjugated-Core Orientation & Herman $S$** | `advanced_analysis::compute_osc_morphology` | 3×3 covariance PCA smallest eigenvector $\mathbf{n}_i$ per molecule; tilt angle $\theta_i = \arccos(\lvert \mathbf{n}_i \cdot \hat{\mathbf{z}} \rvert) \in [0^\circ, 90^\circ]$; $S = \frac{1}{2}(3\langle \cos^2 \theta \rangle - 1)$ (`+1.0` = ideal face-on, `-0.5` = ideal edge-on, `0.0` = isotropic) | Degrees (`°`), dimensionless $S$ |
| **π–π Stacking & Dimer Scanner** | `osc::stacking` / `advanced_analysis` | O(N) periodic spatial-hash neighbor search; PBC minimum-image centroid distance $d_{\text{cm}}$, plane-to-plane $d_{\pi} = d_{\text{cm}} \cos\alpha$, lateral slip $d_{\text{slip}} = \sqrt{d_{\text{cm}}^2 - d_{\pi}^2}$, unsigned inter-plane angle $\gamma \in [0^\circ, 90^\circ]$ | Ångström (`Å`), Degrees (`°`) |
| **3D Voxel Domain Size & Z-Percolation** | `osc::phase` / `advanced_analysis` | Discretizes donor/acceptor heavy atoms onto an isotropic 3D voxel grid of edge length `voxel_size`, computes mean chord length along X/Y/Z (`domain_size_nm`) and 6-connected BFS spanning paths from $z_{\min}$ to $z_{\max}$ | Nanometers (`nm`), boolean + path fraction |
| **Batch Gaussian 16 3-SP Coupling Export** | `advanced_analysis::write_g16_coupling_bundle` | Exports `dimer.gjf`, `monomer_A.gjf`, `monomer_B.gjf` with `pop=full iop(3/33=1,3/36=-1)` for direct transfer-integral ($J$) calculation | `.gjf` input bundle |

## 3. Parameter Sensitivity Guidelines

Because morphology metrics depend on geometric cutoffs and voxel discretization, **MolNova always records active parameters in every exported CSV/JSON report** (`applied_params`) and never hides them as universal constants:

| Parameter | Recommended Default | Sensitivity & Trade-Offs |
| :--- | :--- | :--- |
| **π–π Centroid Cutoff (`max_dist_angstrom`)** | `4.2 Å` (test `3.8 / 4.2 / 4.5 Å`) | Decreasing to `3.8 Å` isolates tight crystalline π-stacks; increasing to `4.5 Å` captures disordered/slipped amorphous dimers. Always report the exact cutoff alongside dimer counts. |
| **Inter-Plane Angle Cutoff (`max_angle_deg`)** | `30.0°` (test `20° / 30° / 35°`) | Tightening to `20°` enforces strict co-facial stacking; `30°` matches standard OPV MD literature for thermally fluctuated NFA/polymer backbones. |
| **3D Voxel Edge Size (`voxel_size_angstrom`)** | `2.5 Å` (test `1.5 / 2.5 / 4.0 Å`) | `< 1.5 Å` introduces artificial interstitial voids between alkyl side chains (underestimating domain continuity); `> 4.0 Å` blurs fine intermixed D/A interfaces ($\pm 1$ voxel boundary discretization error). `2.0–3.0 Å` is optimal for atomistic OPV blends. |
| **Donor / Acceptor Mapping (`OscLabelMapping`)** | Explicit residue/atom rules | Automatic element-only guessing is disabled by design; Packmol split-residue tails (e.g., `DON`+`DO`, `ACC`+`AC`) are canonicalized by `(chain_idx, res_seq)` before analysis. |
