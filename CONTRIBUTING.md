# Contributing to MolNova

Thank you for your interest in contributing to **MolNova**! All participants are expected to follow our [Code of Conduct](CODE_OF_CONDUCT.md).

## 1. Contributing Code & Documentation

1. Fork and clone the repository (`https://github.com/yangdw2024/MolNova`).
2. Create a focused branch for your change (`feat/...`, `fix/...`, or `docs/...`).
3. Run the local Rust verification suite:

   ```bash
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace --lib -- --test-threads=1
   python -m unittest discover -s tests/scientific_validation -p "test_*.py" -v
   ```

4. Keep production crates free of `.unwrap()`, hardcoded local machine paths, tracked build artifacts, and credential leaks.
5. Open a Pull Request describing the motivation, scientific/engineering scope, and verification output.

## 2. Reporting Issues & Bugs

If you encounter a crash, rendering artifact, parser discrepancy, or scientific calculation mismatch, please open an issue on [GitHub Issues](https://github.com/yangdw2024/MolNova/issues) and include:

- **MolNova version & platform**: output of `molnova --version` and `molnova --capabilities-json -` (OS, GPU adapter/driver, and backend: DX12 / Vulkan / Metal).
- **Minimal reproducible input**: a small structure/cube/scene file (`.pdb`, `.cif`, `.cub`, or `.molnova.scene.v1.json`) or exact CLI command that triggers the issue.
- **Expected vs. actual behavior**: screenshots, terminal error messages, or reference values (e.g., from VMD, Multiwfn, or MDAnalysis).

For security vulnerabilities (such as path-traversal or sandbox escapes), please report privately via GitHub Security Advisories instead of opening a public issue.

## 3. Seeking Support

- **Usage questions, workflows, and scientific rendering tips**: open a thread on [GitHub Discussions](https://github.com/yangdw2024/MolNova/discussions) or file a question-tagged [GitHub Issue](https://github.com/yangdw2024/MolNova/issues).
- **Documentation & CLI reference**: see [README.md](README.md), the `docs/` directory, and the online documentation site at <https://yangdw2024.github.io/MolNova/>.

## 4. Code & Release Standards

- Keep changes small, well-tested, and cross-platform (Windows, Linux `GLIBC <= 2.28`, and macOS Apple Silicon).
- Match existing code style and preserve unrelated documentation/comments.
- Update `README.md`, `CHANGELOG.md`, and `docs/` when changing public behavior or versions.
