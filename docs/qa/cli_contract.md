# MolNova CLI & Diagnostics Contract

## 1. `mnbench` 子命令契约

- `mnbench inspect --input <PATH> [--format <text|json>]`
  - 校验输入文件存在、为普通文件且非空，否则退出非 0（`--format json` 时向 stderr 输出结构化 JSON 错误）。
  - JSON 输出固定包含以下字段：
    `status`, `path`, `file_size_bytes`, `source_sha256`, `atom_count`, `xyz_milli_A_sha256`, `bond_ambiguity`, `gpu`, `elapsed_ms`, `peak_private_bytes`。
  - **禁止假数据原则**：尚未实现的指标必须输出 `null` 且 `status` 为 `"UNVERIFIED"`，不得输出 `0` 或 `"PASS"`。
- `mnbench verify --input <PATH> --reference <JSON_PATH>`
  - 校验输入文件 SHA-256 及后续解析统计与金标准 JSON 一致；任何不匹配退出非 0。
- `mnbench generate | render | memory | stress`
  - 未知子命令或未知参数退出非 0。
  - 在对应模块完成前调用必须输出 `"status": "UNVERIFIED"` 并退出非 0，不得默认退出 0。

## 2. `molnova` 桌面程序 CLI 契约

- `molnova [--open <PATH>] [--diagnose-json <JSON_PATH|->] [--screenshot <PNG_PATH>]`
- 未知参数或 `--open` 指向不存在/空文件时退出非 0，不 panic。
- `--diagnose-json` 输出与 `mnbench inspect` 对齐的诊断 JSON，用于无头自动化验收。

---

## Ecosystem Headless CLI & JSON IPC Contract (v4.2)

For one-click integration from `MolForge`, `WaveCraft`, and `GROMACS-GUI`, `molnova` supports trajectory seeking, Gaussian Cube metadata inspection, VMD-Tcl camera scripts, and structured JSON IPC batching:

```bash
# Direct CLI invocation
molnova --open blend.gro --traj prod.xtc --frame 42 --cube esp.cub --iso 0.02 \
        --tcl view.tcl --screenshot render.png --scene-json meta.json --width 1920 --height 1080

# JSON IPC invocation (file or '-' stdin)
echo '{"open":"blend.gro","rotate_y_deg":35,"screenshot":"out.png","width":1280,"height":720}' | molnova --ipc-json -
```
