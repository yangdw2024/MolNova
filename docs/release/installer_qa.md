# P8-03 Windows Installer 安装、升级与卸载 QA 规范（Installer QA）

> **任务编号**: `P8-03`  
> **安装脚本**: `packaging/installer.iss`、`scripts/package-installer.ps1`  
> **便携兜底产物**: `dist/MolNova-portable.zip`  
> **独立测试标识**: `verify_p8_03`

---

## 1. Per-User 无管理员权限安装规范

1. **权限与安装目录**
   - `PrivilegesRequired=lowest`（默认单用户安装，无需 UAC 管理员提权），允许在用户显式请求时通过 `PrivilegesRequiredOverridesAllowed=dialog` 切换。
   - 默认目录：`{localappdata}\Programs\MolNova`（即 `%LOCALAPPDATA%\Programs\MolNova`）。
   - `SetupIconFile=..\assets\app_icon.ico`，`UninstallDisplayIcon={app}\molnova.exe`。
2. **快捷方式与卸载入口**
   - 开始菜单：`{group}\MolNova` 与 `{group}\Uninstall MolNova`。
   - 桌面图标：`{userdesktop}\MolNova`（`Tasks: desktopicon`，默认不勾选，由用户显式选择）。
   - 控制面板 / 设置 -> 应用与功能 注册标准卸载入口。
3. **升级与卸载的数据保留原则（Zero User Data Loss）**
   - 仅部署并清理 `{app}` 下的程序二进制与只读资源（`molnova.exe`、`molnova.exe.manifest`、`resources/`、`LICENSE`、`README.md`）。
   - 用户偏好配置位于 `%APPDATA%\MolNova`，用户工程文件（`*.mproj`）与科学数据文件位于用户文档/工作目录。
   - **版本升级**（`UsePreviousAppDir=yes`）仅覆盖程序文件，绝不覆盖或删除任何 `.mproj` 工程或用户偏好。
   - **卸载**仅移除 `{app}` 程序文件与快捷方式，默认完整保留用户 `.mproj` 工程与数据文件。

---

## 2. 工具链与干净虚拟机验收状态（诚实披露）

| 检查项 | 当前状态 | 真实说明 |
| :--- | :---: | :--- |
| `packaging/installer.iss` 单用户/快捷方式/数据保留静态与模拟审计 | **PASS** | `verify_p8_03` 验证所有 Inno Setup 规范字段及模拟安装/升级/卸载周期不损毁 `.mproj` |
| 便携版兜底交付（`dist/MolNova-portable.zip`） | **PASS** | 已通过 `P8-02` 全新中文空格路径解压与真实 GPU 渲染验收 |
| Inno Setup `ISCC.exe` 编译真实 `Setup.exe` | **PASS** | 已由本机 `D:\Inno Setup 7\ISCC.exe`（Inno Setup 7.0.1-beta）真实编译生成 `dist/MolNova-4.2.0-windows-x64-Setup.exe`（`5,322,596 B` / 5.08 MB，SHA-256 `f92d76f213af026188f07a04b5aaff6eeba1291903b85c28a3d75afd8574fe32`），并在 `dist/installer_status.json` 标记 `BUILT` |
| 干净 Windows 虚拟机安装/升级/卸载三件套 | **BLOCKED_EXTERNAL** | 安装包已生成，待在干净 Windows 10/11 VM 上执行实际安装/覆盖升级/卸载并核验 `.mproj` 留存 |

---

## 3. 复现步骤

```powershell
# 自动探测 PATH / Inno Setup 6/7（也支持 -IsccPath 或 $env:ISCC_PATH）
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/package-installer.ps1 -Version 4.2.0
```
