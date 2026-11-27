# MolNova Fuzz & Property Testing Guide (`tests/fuzz/README.md`, P7-02)

## 1. Objectives & Safety Guarantees

All untrusted structure, trajectory, volumetric, selection DSL, and macro parsers MUST satisfy:
1. **Zero panics** on arbitrary byte streams, invalid UTF-8, truncated files, oversized counts, and NaN/Inf floats.
2. **Bounded memory & time**: Reject malformed/oversized allocations (`MAX_SAFE_VOXEL_COUNT`, `MAX_ALLOWED_SCRIPT_BYTES`, AST depth cap `32`, length cap `10,000`) before allocating.
3. **Algebraic & bit-packed invariants**: `SelectionBitset` / `SelectionStore` boolean laws (`invert(invert(S)) == S`, De Morgan, tail-bit masking, hide/isolate/unhide complementarity) and measurement geometry invariants (triangle inequality, finite angles/dihedrals).

## 2. Deterministic Corpus & Execution

- **Fixed PRNG Seed**: `0x5EED_F022_2026_0702` (xorshift64*) — deterministic and bounded (never runs unbounded in CI or release verification).
- **Volume**: **12,000** malformed/adversarial inputs per test run across:
  - Arbitrary random binary slices (including invalid UTF-8 & truncated headers)
  - Adversarial oversized atom/voxel count headers (`2147483647`, `999999999999`, negative counts)
  - Deeply nested parentheses & injection strings for `selection_dsl` and `macros`
  - Bit-flipped real TRR, DCD, MRC, and PHI binary headers
- **Crash Seed Preservation**: If a failure ever occurs, record the offending seed/index and write the minimal reproducing byte slice into `tests/fuzz/crash_seeds/` before fixing.

## 3. Reproducible Command

```powershell
cargo test -p molnova-compat --lib verify_p7_02 -- --nocapture
```
