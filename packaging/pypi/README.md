# molnova (PyPI launcher)

**MolNova v4.3** is a pure native Rust (`wgpu 30` + `egui 0.37` + `winit 0.30`) desktop molecular, trajectory, and volumetric visualizer for Windows, Linux, and macOS.

## Usage

```bash
pip install molnova   # or: pipx install molnova / uv tool install molnova
molnova
molnova --version
molnova --self-test
```

On first launch, `molnova` downloads the matching prebuilt binary (`windows-x86_64`, `linux-x86_64`, `macos-arm64`, or `macos-x86_64`) from [GitHub Releases](https://github.com/yangdw2024/MolNova/releases), strictly verifies its SHA-256 against `SHA256SUMS.txt`, and caches it locally.

> **macOS note**: Unsigned builds may require `xattr -d com.apple.quarantine <path-to-molnova>` once.
> **PEP 668 (Debian/Ubuntu/macOS)**: Prefer `pipx install molnova` or `uv tool install molnova`.
