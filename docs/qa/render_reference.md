# MolNova Reproducible Render Benchmark & Golden Reference Protocol (P2-11)

## 1. CLI Contract

```bash
mnbench render-bench \
  --fixture tests/fixtures/minimal.pdb \
  --camera-json tests/golden/render/camera_presets.json \
  --resolution 1280x720 \
  --preset front_default \
  --output-json evidence/P2-11/render_bench.json \
  --screenshot evidence/P2-11/scene.png
```

### Required JSON Output Fields
- `fixture_path`, `fixture_sha256`
- `preset`, `camera_pose` (`eye`, `target`, `up`, `fov_y_deg`, `representation`, `color_scheme`, `hidden_atom_indices`)
- `resolution` (`[width, height]`), `width`, `height`
- `p50_ms`, `p95_ms`, `fps`, `sample_frames`
- `total_atom_count`, `visible_atom_count`, `hidden_atom_count`
- `gpu_adapter`, `gpu_backend`, `gpu_tier`
- `non_background_pixels`, `is_black_screen`, `pixel_rgba_sha256`

## 2. Fixed Camera Poses & Independent References (`tests/golden/render/camera_presets.json`)

| Preset | Camera Attitude | Representation | Color Scheme | Hidden Atoms | Purpose |
| :--- | :--- | :--- | :--- | :---: | :--- |
| `front_default` | `+Z` Front (`[0, 0, 12]`) | `BallStick` | `Element` | 0 | Canonical front view & CPK element colors |
| `side_vdw_chain` | `+X` Side (`[12, 0, 0]`) | `Vdw` | `Chain` | 0 | Side view, full VDW radii & chain palette |
| `top_boundary_hidden_residue` | `+Y` Top boundary (`[0, 12, 0.001]`) | `Points` | `Residue` | 1 (`[0]`) | Near-pole boundary camera, hidden atom filtering & residue palette |

## 3. Pixel Drift Tolerance & Anti-Black-Screen Policy
- **GPU Drift Tolerance**: `channel_tolerance = 12` (out of 255) and `max_diff_ratio = 0.03` (3% of pixels) to absorb driver/hardware rounding differences across DX12/Vulkan/WARP GPUs.
- **Zero-Tolerance for Blank/Black Screens**: Any rendered frame whose `non_background_pixels < min_non_bg_pixels` or where all RGB channels are black (`<= 2`) is strictly rejected (`passed = false`, non-zero exit), even if compared against a dark image.
- **Platform Requirement**: Windows GPU/DX12/Vulkan PASS must be generated on a real Windows host with an active GPU adapter; headless Linux environments without a GPU cannot certify Windows GPU PASS.
