# Memory / CPU / GPU Stability Stress Protocol (`tests/stress/memory.md`, P7-04)

## 1. Hard Gates & Accounting Separation

- **CPU Process Memory Gate**: Real Windows `Get-Process` `PrivateMemorySize64` peak MUST remain strictly `< 2 GiB` (`2,147,483,648` bytes) across `10M` and `100M` streaming scenes.
- **No Double-Heap Expansion**: `10^8`-atom high-precision attributes remain disk-backed (`.mnov` / `VolumeValueSource::DiskBacked`) and are never duplicated simultaneously on the CPU heap.
- **Independent VRAM Tracking**: GPU buffer allocations (`GpuScene::atom_buffer.size()`) are recorded separately in `MemoryStabilitySample::vram_bytes` and never conflated with CPU Private Bytes.
- **Leak Detection & Task Attribution**: `analyze_memory_stability` computes `p50`, `p95`, `peak`, and steady-state linear slope (`bytes/cycle`). Exceeding the 2 GiB cap attributes failure to `P4-05/P4-09`; progressive growth attributes failure to `P4-03/P2-04` (cache eviction / GPU buffer teardown).

## 2. Automated Gate Suite (`verify_p7_04`)

Implemented in `crates/molnova-bench/src/metrics.rs` (`verify_p7_04_10m_100m_open_close_cycles_private_bytes_under_2gb_and_leak_detector`):
- Executes 6 alternating `10M` ↔ `100M` streaming open → GPU upload → offscreen render → teardown cycles on NVIDIA GeForce RTX 5060 Ti (Vulkan), sampling real Windows `PrivateMemorySize64` and independent GPU VRAM after each cycle.
- Validates positive steady-state stability (`< 2 GiB`, zero leak) plus negative leak-detection and over-2GiB attribution unit tests.

## 3. 30-Minute Continuous Operator Soak Procedure

Automated unit gates cannot sleep 30 wall-clock minutes inside `cargo test --workspace`. For full 30-minute soak certification prior to final production release, run the bounded soak loop with 1 Hz Windows Private Bytes logging:

```powershell
# 1 Hz Windows PrivateMemorySize64 soak monitor alongside MolNova / mnbench
$end = (Get-Date).AddMinutes(30)
while ((Get-Date) -lt $end) {
  cargo test --release -p molnova-bench --lib verify_p7_04 -- --nocapture | Out-Null
  Start-Sleep -Seconds 1
}
```
