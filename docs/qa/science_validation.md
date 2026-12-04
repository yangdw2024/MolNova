# MolNova Phase P5 Scientific Validation Report (`P5-14`)

This document summarizes the independent verification, external oracle references, physical units, algorithmic bounds, and known methodological warnings across MolNova's scientific analysis modules (`P5-01` – `P5-14`).

## 1. Trajectory Parsing & External Oracle (`P5-01` – `P5-04`, `P5-14`)

- **Real Trajectory Fixture**:
  - `tests/fixtures/trajectory/golden_mda_libxdrfile_20atoms_4frames.xtc` (20 atoms, 4 frames, GROMACS compressed XTC bitstream encoded by `MDAnalysis` bundling C `libmdaxdr` / `libxdrfile`).
  - **SHA-256**: `5192d385ab5516fce5a39597022b99d3ec76c20350490b7b2a7b1d5b915ec35b`
  - **Matching GRO Topology**: `tests/fixtures/trajectory/golden_mda_20atoms.gro` (20 atoms: 10 `PM6` donor atoms, 10 `Y6` acceptor atoms; coordinates in nm converted to canonical Å).
  - **Reference Oracle**: `tests/fixtures/trajectory/golden_reference.json` generated independently via `MDAnalysis` (`libmdaxdr`).
- **Measured Tolerance**:
  - Coordinate agreement across all 4 frames (20 × 3 coordinates/frame): **max absolute error $\le 0.002\text{ \AA}$** (consistent with XTC precision `1000.0` nm⁻¹ = $0.01\text{ \AA}$ quantization / $0.005\text{ \AA}$ half-step).
  - Box vector agreement: **$\le 0.002\text{ \AA}$**.
  - Topology/trajectory atom-count mismatch is rejected explicitly by `TopologyCheckedTrajectoryReader` without mutating bonds, residues, or `source_hash`.
- **Units**:
  - Internal canonical positions and box lengths: **Ångström (Å)**.
  - Trajectory timestamps: **picoseconds (ps)** (`Option<f64>` in GRO when omitted — never fabricated).

## 2. Trajectory Alignment, RMSD & Streaming RMSF (`P5-05`)

- **Algorithm**:
  - Right-handed Kabsch SVD rigid alignment (`det(R) = +1`, reflection guarded by flipping the sign of the last singular column when `det(V Uᵀ) < 0`).
  - Trajectory RMSD computed over user-selected atom indices after alignment in **Å**.
  - Per-atom RMSF accumulated via Welford's online algorithm in **$O(\text{atoms})$** memory (streaming across arbitrarily many frames).
- **Validation & Tolerances**:
  - Known rigid rotation + translation golden recovers **RMSD $< 10^{-6}\text{ \AA}$**.
  - Analytical 2-frame displacement golden (`±1.0 Å` along X) recovers exact **RMSF = $1.0\text{ \AA}$** within $< 10^{-6}\text{ \AA}$.
  - Degenerate inputs (empty selection, `<3` atoms, collinear/coincident point sets, non-finite coordinates) return explicit `TrajectoryAnalysisError`.

## 3. Protein Secondary Structure & Cartoon/Trace (`P5-06` – `P5-07`)

- **Method Disclosure (Critical Scientific Warning)**:
  - `SecondaryStructureReport.is_dssp` is **always `false`**. Exact Kabsch–Sander DSSP is not claimed.
  - PDB `HELIX` / `SHEET` records take priority (`SecondaryStructureMethod::PdbHeaderRecord`, `confidence = 1.0`).
  - In the absence of PDB header records, MolNova uses a backbone `phi/psi` + electrostatic H-bond + CA-geometry heuristic explicitly tagged `phi_psi_hbond_heuristic` (`confidence` in `0.60..0.92`).
  - Residues missing any backbone atom (`N`, `CA`, or `C`) are explicitly labeled `SecondaryStructureType::Unknown` (`confidence = 0.0`) and are **never** forced to `Helix`.
- **Cartoon / Trace Constraints**:
  - Breaks strictly on chain ID changes, non-consecutive `(res_seq, icode)`, missing CA, or `CA–CA > 5.0 Å`. Single-residue fragments produce zero triangles; zero cross-chain triangles are permitted.
  - Large scenes (`> 500,000` atoms, up to 100M) refuse global CPU cartoon rebuilds without a bounded protein ROI.

## 4. Organic Solar Cell (OSC) Morphology, Stacking & XVG/CSV (`P5-10` – `P5-13`)

- **Donor / Acceptor Labeling (`P5-10`)**:
  - **Strict Warning**: Automatic element-based classification (`detect_molecule_types`) is prohibited. OSC analysis is disabled with an explicit user prompt until user-defined residue/atom-name rules (`OscLabelMapping`) or CSV rules are supplied.
  - CSV rule imports preview duplicate conflicts and default to `OscConflictPolicy::RejectOnConflict` unless the user explicitly selects `FirstWins` or `LastWins`.
  - Volume fractions explicitly disclose their definition: uncorrected vdW spherical volume proxy $\sum \frac{4}{3}\pi r_{\text{vdW}}^3$ alongside exact atom-count fractions.
- **Phase Separation & Domain Metrics (`P5-11`)**:
  - Block-streamed `O(N)` 3D sparse voxel grid + 27-cell spatial hash grid (zero $O(N_{\text{donor}} \times N_{\text{acceptor}})$ quadratic scans).
  - **Scientific Warning**: `contact_area_proxy_angstrom2` is explicitly flagged `is_heuristic_proxy = true` and must **not** be reported as exact physical surface area. Geometric surface estimates (`voxel_face_area_angstrom2`) document $\pm 1$ voxel boundary discretization error.
  - Missing donor or acceptor returns `PhaseMetricsStatus::EmptyPhase` with `0.0` metrics.
- **π–π Stacking & Endgroups (`P5-12`)**:
  - User-configurable `RingTemplate` and `EndgroupAtomTemplate` definitions, Newell plane normals, PBC minimum-image centroid distances, unsigned normal angles in `[0°, 90°]`, and periodic spatial neighbor grid acceleration.
  - All active cutoffs are logged into `applied_params` in every output report rather than hardcoded as universal scientific constants.
  - Degenerate/collinear rings return `OscError::DegenerateRing`.
- **GROMACS XVG & Excel-Ready CSV (`P5-13`)**:
  - Skips `@`/`#` comments while preserving title, axis labels, and legends; supports blank lines, scientific notation, and negative times; rejects mixed column counts (`XvgError::InconsistentColumns`) without silent zero-padding.
  - `report_csv` and `export_xvg_csv_selected` embed physical units, parameters, statistical method (`sample_mean_and_unbiased_stddev_ddof1`), sample count, `source_hash` (SHA-256), and optional UTF-8 BOM for Microsoft Excel compatibility.

## 5. End-to-End Provenance Audit (`P5-14`)

`tests/integration/science_end_to_end.rs` (`verify_p5_14_*`) validates the complete workflow:
`GRO + MDAnalysis/libxdrfile XTC (4 frames)` → `Timeline` → `SelectionSet` → `Kabsch RMSD / Streaming RMSF` + `OSC classification / phase_metrics / pi_stacking / endgroups` → `Excel CSV` + `GPU PNG (with embedded PNG tEXt source_hash chunk)`. Both exported CSV and exported GPU PNG preserve the exact input `source_hash`.

---

## 6. P7-07 Data Precision & Scientific Method Audit (`verify_p7_07`)

`tests/integration/science_metrics.rs` (`verify_p7_07_pbc_cross_boundary_rmsd_dihedral_stacking_and_interface_proxy_oracle`) audits every quantitative scientific method against analytical/external oracles, cross-boundary periodic molecules, deterministic fixed-seed reproducibility, and zero false-positive degenerate guards:

| Scientific Metric | Independent Oracle / Reference | Cross-PBC Boundary Coverage | Verified Error Bound | Units & Method Disclosure |
| :--- | :--- | :--- | :--- | :--- |
| **PBC Minimum-Image Distance** (`distance_checked`) | Closed-form analytic separation across `20 Å` box (`x = 0.8` vs `19.2 Å` → `1.6 Å`) | Yes (two molecules straddling `x = 0/20 Å`) | `< 1e-12 Å` | `Angstrom (Å)`; explicit PBC toggle |
| **Angle & Signed Dihedral** (`angle_checked`, `dihedral_checked`) | Analytical `90°`, `±90°` antisymmetry, `±180°` trans across PBC wrap | Yes (4-atom chain straddling `x = 20/0 Å`) | `< 1e-10°` | `Degrees (°)` in `[0, 180]` / `[-180, 180]`; collinear/zero-length → `MeasureError::Degenerate` |
| **Kabsch Alignment, RMSD & Streaming RMSF** (`kabsch_align`, `rmsf`) | Exact rigid transform (`det(R)=+1`) + fixed-seed `0x5EED_7070` perturbation & analytical 2-frame RMSF | N/A (rigid-body / trajectory space) | `< 1e-10 Å` (rigid); bitwise-identical across repeated runs | `Angstrom (Å)`; empty/`<3`/collinear/NaN → `TrajectoryAnalysisError` |
| **OSC π–π Stacking** (`pi_stacking_with_grid`) | Parallel benzene rings straddling `z = 0/20 Å` (`z = 0.5` & `17.0 Å` → `3.500 Å`, `0.0°`) | Yes (periodic spatial grid `rem_euclid` wrap) | `< 1e-6 Å`, `< 1e-6°` | `Å` & `°`; active cutoffs logged in `applied_params` (never hardcoded as universal physical truth); collinear ring → `OscError::DegenerateRing` |
| **OSC Phase Interface & Domain Metrics** (`phase_metrics_with_pbc`) | Cross-PBC donor/acceptor slab (`x = 0.6` vs `19.4 Å` in `20 Å` box → contacts detected under PBC, `0` without PBC) | Yes (fixed periodic spatial-hash neighbor wrapping in `phase.rs`) | Exact contact count; `±1 voxel` discretization note | `is_heuristic_proxy = true`; explicitly disclosed as **heuristic proxy**, NEVER exact physical surface area; empty/single-phase → `EmptyPhase` with `0.0` (zero false positives) |
| **Trajectory XTC/TRR/DCD Bitstreams** (`P5-01`–`P5-03`, `P6-05`) | Independent `MDAnalysis` (`libmdaxdr` / CHARMM) oracle JSON | Yes (triclinic/orthogonal box vectors) | `≤ 0.002 Å` (XTC quantized), `≤ 1e-5 Å` (TRR/DCD float32) | Canonical `Å` and `ps`; topology/atom-count mismatch rejected |

### Audit Fix Discovered During `P7-07`
- While auditing cross-PBC donor/acceptor interface contacts in `crates/molnova-science/src/osc/phase.rs`, we found that `phase_metrics_with_pbc` computed spatial-hash cell keys without periodic modulo wrapping (`rem_euclid`), causing donor/acceptor pairs straddling periodic box boundaries to miss neighbor lookup even though `pbc_dist_sq` applied minimum-image correction. Fixed `contact_cell_key` and 27-neighbor lookup to wrap periodically when `box_size` is provided, and locked regression coverage in `verify_p7_07_*`.


---

## 7. Real Large-System Cross-Software Benchmarks (MolNova v4.2 vs VMD 1.9.3 & Multiwfn 3.8)

All wall-clock and peak RSS measurements below were executed on the same physical Windows 10 x64 workstation (**AMD Ryzen 7 9700X, 32 GB DDR5, NVIDIA GeForce RTX 5060 Ti 16 GB, DX12 / Vulkan**) using identical input files, measuring full process wall time and Win32 `PeakWorkingSet64` via `psutil` (`scripts/reproduce_benchmarks.py`).

### 7.1 Real Organic Photovoltaic (OPV) Blend Parsing & Memory Comparison

| Real Dataset | Atom Count | File Size | MolNova v4.2 Load Time | VMD 1.9.3 (`-dispdev text`) Load Time | Speedup | MolNova Peak RSS | VMD Peak RSS | Atom / PBC Agreement |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | :--- |
| **PM6:FClFCl OPV Blend (PDB)** | **321,554** | 33.3 MB | **1,913.2 ms** | 3,246.9 ms | **1.70× faster** | **255.3 MB** | 484.6 MB (**-47.3%**) | Exact `321,554` atoms; box `404.510 × 404.530 × 404.530 Å` |
| **FClFCl MD Snapshot (GRO)** | **69,110** | 4.77 MB | **692.2 ms** | 2,269.6 ms | **3.28× faster** | **165.3 MB** | 183.5 MB (**-9.9%**) | Exact `69,110` atoms; box `92.693 × 92.697 × 92.697 Å` |

> **Honest Hardware & LOD Disclosure**:
> Interactive 3D rendering on 321,554 atoms runs at **60 FPS (vsync-capped)** on RTX 5060 Ti (`DX12` backend) with O(N) 3D spatial-hash bond completion (`< 25 ms` per load) and zero per-frame CPU re-uploads. For ultra-large systems exceeding the GPU instance budget (`> 250,000` visible spheres/cylinders under LOD proxy mode), MolNova explicitly activates and displays the `PROXY_VIEW` status indicator rather than claiming 100M full-precision spheres simultaneously on screen.

### 7.2 Real 321,554-Atom OSC & Non-Covalent Analysis Latency

Measured in release mode (`env_bench_real_large_pdb_osc_and_noncovalent`) on the 321,554-atom PM6:FClFCl blend (50 `DON` chains, 190 `ACC` molecules):
- **OSC Conjugated-Core PCA + Herman $S$ + O(N) Dimer Scan + 3D Voxel Domain Size**: **57.8 ms** (`Herman S_don = 0.197`, `S_acc = 0.268`, `d_dom(D) = 0.65 nm`, `d_dom(A) = 0.58 nm`, `D–A dimers = 4`, `A–A dimers = 12`).
- **O(N) Spatial-Hash RDF $g(r)$ + Running $N(r)$**: **28.3 ms** (`first peak = 3.88 Å`).
- **O(N) Non-Covalent Interaction Detector (H-bond / Halogen-bond `C–X···Y` / Chalcogen-lock `S···O/F/N`)**: **325.4 ms** (`176` halogen bonds, `782` chalcogen locks).

### 7.3 Gaussian Cube Coordinate, Unit & Multiwfn Module-12 ESP Verification

- **Coordinate & Unit Conversion**: Gaussian Cube headers store origin and voxel step vectors in **Bohr** (positive `N > 0`) or **Ångström** (`N < 0`). MolNova converts Bohr → Å using CODATA `0.529177210903 Å/Bohr`, achieving **$< 10^{-6}\text{ \AA}$** coordinate agreement with Multiwfn 3.8 and VMD `cubeplugin`.
- **ESP Surface Statistics (`analyze_esp_surface`)**: Follows the Politzer–Murray–Bulat / Multiwfn Module-12 definitions ($A_{\text{tot}}, A^+, A^-, V_{s,\max}, V_{s,\min}, \bar{V}_s^+, \bar{V}_s^-, \sigma^2_{\text{tot}}, \nu, \Pi, \text{MPI}$ in `kcal/mol`, `1 Hartree = 627.509474 kcal/mol`) evaluated on the Marching-Cubes isosurface ($\rho = 0.001\text{ a.u.}$).
- **Public Reproducibility**: Run `python scripts/reproduce_benchmarks.py --download-public` to fetch public RCSB PDB structures and reproduce load-time, peak-RSS, and cross-software checks on any machine.
