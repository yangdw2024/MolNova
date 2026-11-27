# P7-05 安全性、文件损坏与异常回滚验收报告（Malicious Inputs & Recovery）

> **任务编号**: `P7-05`  
> **代码位置**: `crates/molnova-app/src/project.rs`、`crates/molnova-core/src/storage/reader.rs`  
> **独立测试标识**: `verify_p7_05`

---

## 1. 安全威胁模型与防御边界

MolNova 将所有外部传入的分子结构文件、二进制缓存（`.mnov`）、工程文件（`.mproj`）、命名选择集名称与宏命令一律视为**不可信输入（Untrusted Input）**，执行以下四层硬防御：

1. **资源与尺寸上限（Caps on Counts / Length / Memory）**
   - `.mproj` 工程文件读取前强制检查磁盘文件长度 `<= MAX_PROJECT_FILE_BYTES`（16 MiB），避免畸形超大 JSON 触发 OOM。
   - 命名选择集数量上限 `MAX_NAMED_SETS = 1024`，单名称长度上限 `128` 字符；测量条目上限 `10_000`；路径长度上限 `4096` 字符。
   - `.mnov` 缓存预校验在解析任何载荷或分配内存之前先校验魔数、版本、端序与偏移/字节数算术溢出。

2. **`.mnov` 偏移与 CRC 边界预校验（`validate_mnov_cache_file`）**
   - 同时覆盖全量 v1（`MNOV1\0\0\0`）与流式分块（`MNOVSTRM`）两种 `.mnov` 格式。
   - 使用 checked arithmetic 校验 `atom_count * stride`、`hot_offset`、`cold_offset`、`directory_offset + directory_bytes <= file_len` 与单 tile 连续偏移区间。
   - 任何偏移溢出、截断、魔数错误、非法版本或 CRC32 不匹配均返回结构化 `ProjectError::CorruptedFormat` / `MnovError`，严禁 panic 或大内存分配。

3. **工程路径遍历与外部路径许可（`ProjectSecurityPolicy`）**
   - 强制拒绝所有包含 `..`（`Component::ParentDir`）、NUL 字节、Windows UNC 网络路径（`\\server\share`）及设备前缀（`\\?\`、`\\.\`）的 `source_path` 与 `cache_ref`。
   - 在严格策略（`ProjectSecurityPolicy::strict()`）下，任何逃逸工程目录的相对或绝对路径均被拒绝（`PathTraversal` / `ExternalPathRequiresApproval`）；外部路径必须显式启用 `allow_external_source_approved = true`（对应用户交互许可）方可加载。
   - 命名选择集键名与 `cache_ref` 强制拒绝 Shell 命令执行片段（`$(...)`、反引号、`|`、`;`、`&&`、`powershell`、`cmd.exe`、`/bin/sh`）及敏感凭据路径（`.ssh`、`id_rsa`、`.aws`、`.netrc`、`.gnupg`、`AppData`、`/etc/shadow`）。

4. **崩溃/电源中断原子提交与异常回滚（`write_json_temp_fsync_rename` & `recover_and_cleanup_project_files`）**
   - 保存流程：`写入 .mproj.tmp -> sync_all() fsync -> 反序列化校验完好性 -> 将现有 .mproj 旋转至 .mproj.bak -> 原子重命名 .mproj.tmp 为 .mproj -> 清理 .mproj.bak`。
   - 若写入 `.mproj.tmp` 期间发生电源中断导致半截损坏文件残留，原 `.mproj` 毫发无损，加载前调用 `recover_and_cleanup_project_files` 自动清理残留 `.mproj.tmp`。
   - 若在旋转替换窗口发生中断导致目标 `.mproj` 缺失但 `.mproj.bak` 完整，恢复逻辑自动将 `.mproj.bak` 回滚为 `.mproj` 并清理陈旧临时文件。

---

## 2. 独立验收测试用例覆盖矩阵

| 测试用例 | 覆盖场景 | 类型 | 预期结果 |
| :--- | :--- | :--- | :--- |
| `verify_p7_05_mnov_bounds_overflow_and_crc_validation` | 正常 `.mnov` v1 / streaming 校验 + 截断/非法魔数/超大 `atom_count` 溢出/越界 `directory_offset`/篡改 CRC32 | 正例 + 反例 + 边界 | 正常缓存通过审计；全部畸形样本安全拒绝且无 panic/OOM |
| `verify_p7_05_project_path_traversal_external_approval_and_injection_guards` | 工程目录内相对/绝对路径 + 显式许可外部路径 + `../` 遍历 + UNC 路径 + 未许可外部路径 + 命名选择集命令/凭据注入 + 超大 `.mproj` | 正例 + 反例 + 边界 | 越界/遍历/未授权外部路径/命令与凭据注入均被明确拒绝 |
| `verify_p7_05_power_loss_rollback_and_temp_file_cleanup` | 正常原子保存 + 模拟写入中段断电（残缺 `.mproj.tmp`）+ 模拟替换窗口断电（仅存 `.mproj.bak`） | 正例 + 边界 + 恢复 | 旧工程完整可加载，断电回滚恢复成功且残留 `.tmp`/`.bak` 彻底清理 |

---

## 3. 验收命令与运行环境

```powershell
cargo test -p molnova-app --lib verify_p7_05
cargo test --workspace -- --test-threads=2
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

- 原始运行日志与校验结果归档于 `evidence/P7-05/`。
