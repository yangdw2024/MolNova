# MolNova Workspace Agent Guardrails

- **No Fabricated PASS or Artifacts**: Never claim PASS for untested OS/GPU targets or missing tools. Mark untested external OS/hardware as `BLOCKED_EXTERNAL` and missing build tools (e.g., Inno Setup `ISCC.exe`) as `BLOCKED_TOOL`. Never copy `molnova.exe` to fake a Windows `Setup.exe` installer.
- **Gate Evidence Format (`gate_v2.py`)**:
  - Write `review.json` as UTF-8 **without BOM**.
  - Each entry in `checks[].evidence` must reference a **single** existing non-empty filename (never comma-separated filenames).
  - Ensure `code_commit` matches `git rev-parse HEAD` before running `gate_v2.py verify <ID>`.
  - Visual tasks (`requires_visual_evidence: true`) must place a real `>= 640x360` GPU-rendered `scene.png` in both `evidence/<ID>/scene.png` and `state/evidence/<ID>/scene.png`.
- **Clean Working Tree Under Tests**: Tests must write temporary outputs to `std::env::temp_dir()` unless an explicit opt-in env var is set, so `cargo test --workspace` never leaves untracked or modified files in `docs/` or `evidence/`.
