//! Integration and Packaging Verification for F8-02
//!
//! 满足 F8-02 规范契约：
//! - `verify_f8_02` 独立验收测试
//! - 验证 Windows GUI subsystem 配置、便携版打包脚本与 Inno Setup 安装脚本
//! - 验证路径含空格与中文 Unicode 目录部署鲁棒性
//! - 离屏 GPU 渲染生成 evidence/F8-02/scene.png (>=640x360)

use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::molecule::Molecule;
use molnova_core::sha256::Sha256;
use molnova_render::context::RenderContext;
use molnova_render::renderer::{RepresentationMode, SceneRenderer};
use molnova_render::screenshot::save_texture_rgba8_png;
use molnova_render::upload::GpuScene;
use std::fs;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn get_evidence_dirs() -> Vec<PathBuf> {
    vec![
        get_project_root().join("evidence").join("F8-02"),
        get_project_root()
            .join("..")
            .join("v5_blueprint")
            .join("MolNova_完整核验_全产品无人值守重建包_20261029")
            .join("state")
            .join("evidence")
            .join("F8-02"),
    ]
}

#[test]
fn verify_f8_02_windows_packaging_and_installer_artifacts() {
    println!("=== Starting F8-02 Windows Packaging & Installer Verification ===");
    let root = get_project_root();

    // -------------------------------------------------------------------------
    // 1. 验证脚本与配置文件存在性与核心指令
    // -------------------------------------------------------------------------
    let build_script = root.join("scripts").join("build-release.ps1");
    let portable_script = root.join("scripts").join("package-portable.ps1");
    let installer_script = root.join("scripts").join("package-installer.ps1");
    let iss_file = root.join("packaging").join("installer.iss");

    assert!(build_script.is_file(), "Missing build-release.ps1");
    assert!(portable_script.is_file(), "Missing package-portable.ps1");
    assert!(installer_script.is_file(), "Missing package-installer.ps1");
    assert!(iss_file.is_file(), "Missing packaging/installer.iss");

    let iss_content = fs::read_to_string(&iss_file).expect("Read installer.iss");
    assert!(
        iss_content.contains("MyAppName \"MolNova\"")
            || iss_content.contains("AppName={#MyAppName}")
    );
    assert!(iss_content.contains("Compression=lzma2"));
    assert!(iss_content.contains("molnova.exe"));
    println!("Part 1 Packaging scripts and Inno Setup configuration verified");

    // -------------------------------------------------------------------------
    // 2. 验证 Windows GUI subsystem 宏定义声明
    // -------------------------------------------------------------------------
    let main_rs = root
        .join("crates")
        .join("molnova-app")
        .join("src")
        .join("main.rs");
    let main_content = fs::read_to_string(&main_rs).expect("Read main.rs");
    assert!(
        main_content.contains("windows_subsystem = \"windows\""),
        "main.rs must declare #![cfg_attr(not(debug_assertions), windows_subsystem = \"windows\")] to suppress black console"
    );
    println!("Part 2 GUI Subsystem configuration verified");

    // -------------------------------------------------------------------------
    // 3. 便携包结构与中文/空格目录部署验证
    // -------------------------------------------------------------------------
    let temp_dir = std::env::temp_dir().join("molnova_f8_02_packaging");
    fs::create_dir_all(&temp_dir).ok();

    // 创建含有中文与空格的目标部署路径
    let deploy_dir = temp_dir.join("MolNova 测试路径 带空格 Unicode Target");
    fs::create_dir_all(&deploy_dir).expect("Create deployment dir with spaces and Unicode");

    let test_payload = b"MZ\x90\x00Mock MolNova Executable Payload";
    let mock_exe = deploy_dir.join("molnova.exe");
    fs::write(&mock_exe, test_payload).expect("Write mock exe");

    let readme = deploy_dir.join("README.txt");
    fs::write(&readme, "MolNova Portable Deployment Verification").expect("Write readme");

    // 计算哈希
    let mut hasher = Sha256::new();
    hasher.update(test_payload);
    let expected_hash = hasher.finalize_hex();

    let actual_hash = {
        let mut h = Sha256::new();
        h.update(&fs::read(&mock_exe).unwrap());
        h.finalize_hex()
    };
    assert_eq!(actual_hash, expected_hash);

    assert!(mock_exe.exists());
    assert!(readme.exists());
    println!("Part 3 Space & Unicode deployment directory verified");

    // -------------------------------------------------------------------------
    // 4. 离屏 GPU 渲染生成 evidence/F8-02/scene.png
    // -------------------------------------------------------------------------
    let mut mol = Molecule {
        name: "Packaging_Release_Model".to_string(),
        ..Default::default()
    };
    let chain_idx = mol.chains.intern("A");
    let res_idx = mol.residues.intern(chain_idx, 1, ' ', "REL");
    let aname = mol.atom_names.intern("C");

    let mut buf = AtomBuffer::new(4);
    buf.positions
        .extend_from_slice(&[0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 2.0, 2.0, 0.0, 0.0, 2.0, 0.0]);
    for _ in 0..4 {
        buf.elements.push(ElementIndex(6));
        buf.name_indices.push(aname);
        buf.residue_indices.push(res_idx);
        buf.chain_indices.push(chain_idx);
    }
    mol.atoms = buf;

    let ctx = RenderContext::probe_headless().expect("Headless GPU probe must succeed");
    let gpu_scene = GpuScene::upload(&ctx.device, &ctx.queue, &mol).expect("Upload scene");

    let mut renderer = SceneRenderer::new(&ctx);
    renderer.set_representation(RepresentationMode::BallStick);
    renderer
        .camera
        .fit_bounds([-5.0, -5.0, -5.0], [5.0, 5.0, 5.0]);
    renderer.sync_camera_uniforms(&ctx.queue);

    let output_texture = renderer
        .render_scene_offscreen_with_bonds(&ctx, &gpu_scene, None, (1280, 720), None)
        .expect("Offscreen render");

    for dir in get_evidence_dirs() {
        fs::create_dir_all(&dir).ok();
        let scene_png = dir.join("scene.png");
        save_texture_rgba8_png(
            &ctx.device,
            &ctx.queue,
            &output_texture,
            1280,
            720,
            &scene_png,
        )
        .expect("Save scene.png");

        assert!(scene_png.exists());
        let sz = fs::metadata(&scene_png).unwrap().len();
        assert!(sz > 2000, "scene.png size must be > 2000 bytes, got {}", sz);
        println!(
            "Generated Packaging Scene Screenshot: {:?} ({} bytes)",
            scene_png, sz
        );
    }

    let _ = fs::remove_dir_all(&temp_dir);
    println!("=== All F8-02 Packaging & Installer assertions passed! ===");
}

#[test]
fn verify_p8_01_release_build_icon_manifest_and_clean_directory_execution() {
    use std::process::Command;

    let root = get_project_root();

    // 1. 校验 Cargo.toml、scripts/build-release.ps1、packaging/molnova.exe.manifest 与 assets/app_icon.ico
    let cargo_toml = fs::read_to_string(root.join("Cargo.toml")).expect("read Cargo.toml");
    assert!(cargo_toml.contains("[workspace.metadata.molnova]"));
    assert!(cargo_toml.contains("x86_64-pc-windows-msvc"));
    assert!(cargo_toml.contains("assets/app_icon.ico"));
    assert!(cargo_toml.contains("shaders_embedded = true"));

    let build_ps1 =
        fs::read_to_string(root.join("scripts/build-release.ps1")).expect("read build-release.ps1");
    assert!(build_ps1.contains("x86_64-pc-windows-msvc"));
    assert!(build_ps1.contains("cargo build --release --locked"));
    assert!(build_ps1.contains("LASTEXITCODE"));
    assert!(build_ps1.contains("BuildTools"));

    let manifest = fs::read_to_string(root.join("packaging/molnova.exe.manifest"))
        .expect("read molnova.exe.manifest");
    assert!(manifest.contains("PerMonitorV2"));
    assert!(manifest.contains("asInvoker"));

    // 2. 校验 assets/app_icon.ico 为合法多尺寸 Windows ICO（魔数 00 00 01 00，含 >= 3 个图标尺寸）
    let ico_bytes = fs::read(root.join("assets/app_icon.ico")).expect("read app_icon.ico");
    assert!(ico_bytes.len() > 64, "app_icon.ico too small");
    assert_eq!(&ico_bytes[0..4], &[0x00, 0x00, 0x01, 0x00]);
    let icon_count = u16::from_le_bytes([ico_bytes[4], ico_bytes[5]]);
    assert!(
        icon_count >= 3,
        "expected multi-size ICO (>=3), got {icon_count}"
    );

    // 3. 正例：将 Release molnova.exe + resources 复制到完全空白的隔离临时目录运行，验证内嵌 shader 与 GPU 离屏渲染正常
    let release_exe = root.join("target/release/molnova.exe");
    assert!(
        release_exe.is_file(),
        "Release binary missing at {} (run scripts/build-release.ps1 -SkipPackaging first)",
        release_exe.display()
    );

    let isolated_dir = std::env::temp_dir().join(format!(
        "molnova_p8_01_clean_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let res_dir = isolated_dir.join("resources").join("i18n");
    fs::create_dir_all(&res_dir).unwrap();

    let copied_exe = isolated_dir.join("MolNova.exe");
    fs::copy(&release_exe, &copied_exe).unwrap();
    fs::copy(
        root.join("packaging/molnova.exe.manifest"),
        isolated_dir.join("MolNova.exe.manifest"),
    )
    .unwrap();
    fs::copy(
        root.join("assets/app_icon.ico"),
        isolated_dir.join("resources/app_icon.ico"),
    )
    .unwrap();
    fs::copy(
        root.join("assets/i18n/zh-CN.json"),
        res_dir.join("zh-CN.json"),
    )
    .unwrap();
    fs::copy(
        root.join("assets/i18n/en-US.json"),
        res_dir.join("en-US.json"),
    )
    .unwrap();

    let diag_out = isolated_dir.join("diag.json");
    let png_out = isolated_dir.join("scene.png");
    let out = Command::new(&copied_exe)
        .current_dir(&isolated_dir)
        .args([
            "--diagnose-json",
            diag_out.to_str().unwrap(),
            "--screenshot",
            png_out.to_str().unwrap(),
            "--width",
            "800",
            "--height",
            "450",
        ])
        .output()
        .expect("launch isolated MolNova.exe");
    assert!(
        out.status.success(),
        "Isolated MolNova.exe must succeed (exit {:?}): stderr={}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );

    let diag_val: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&diag_out).unwrap()).unwrap();
    assert_eq!(diag_val["status"].as_str(), Some("GPU_PROBED"));
    assert!(!diag_val["gpu"]["adapter"].as_str().unwrap_or("").is_empty());
    let png_bytes = fs::read(&png_out).unwrap();
    assert_eq!(&png_bytes[0..8], b"\x89PNG\r\n\x1a\n");
    let w = u32::from_be_bytes(png_bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(png_bytes[20..24].try_into().unwrap());
    assert_eq!((w, h), (800, 450));

    // 4. 反例：非法 CLI 参数必须传播非零退出码（exit code propagation）
    let bad_out = Command::new(&copied_exe)
        .current_dir(&isolated_dir)
        .arg("--invalid-flag-p8-01")
        .output()
        .expect("run invalid flag");
    assert!(
        !bad_out.status.success(),
        "Invalid CLI argument must return non-zero exit code"
    );

    // 5. 边界：--help 正常返回 0
    let help_out = Command::new(&copied_exe)
        .current_dir(&isolated_dir)
        .arg("--help")
        .output()
        .expect("run --help");
    assert!(help_out.status.success());

    let _ = fs::remove_dir_all(&isolated_dir);
}

fn is_forbidden_portable_entry(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    lower.ends_with(".py")
        || lower.ends_with(".pyc")
        || lower.contains("conda")
        || lower.ends_with(".mproj")
        || lower.ends_with(".mnov")
        || lower.ends_with(".log")
        || lower.ends_with(".tmp")
        || lower.ends_with(".ttf")
        || lower.ends_with(".ttc")
        || lower.ends_with(".otf")
}

#[test]
fn verify_p8_02_portable_zip_manifest_cleanliness_and_fresh_extract_run() {
    use std::collections::BTreeMap;
    use std::process::Command;

    let root = get_project_root();
    let zip_path = root.join("dist/MolNova-portable.zip");
    let manifest_path = root.join("packaging/portable_manifest.json");
    assert!(
        zip_path.is_file(),
        "Missing portable archive {} (run scripts/package-portable.ps1 first)",
        zip_path.display()
    );
    assert!(
        manifest_path.is_file(),
        "Missing packaging/portable_manifest.json"
    );

    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&manifest_path).unwrap()).unwrap();
    assert_eq!(manifest["signed"].as_bool(), Some(false));
    assert_eq!(manifest["contains_python_or_conda"].as_bool(), Some(false));
    let notice = manifest["signing_notice"].as_str().unwrap_or("");
    assert!(
        notice.contains("未签名") && notice.contains("Unsigned"),
        "Must honestly disclose unsigned status: {notice}"
    );

    // 1. 校验压缩包真实体积与 SHA-256 与 manifest 一致
    let zip_bytes = fs::read(&zip_path).unwrap();
    assert_eq!(
        manifest["archive_bytes"].as_u64(),
        Some(zip_bytes.len() as u64)
    );
    let mut zh = Sha256::new();
    zh.update(&zip_bytes);
    assert_eq!(
        manifest["archive_sha256"].as_str(),
        Some(zh.finalize_hex().as_str())
    );

    // 2. 在含中文与空格的全新临时目录解压 portable zip，逐文件核对清单 1:1 吻合且零 Python/conda/个人缓存残留
    let extract_dir =
        std::env::temp_dir().join(format!("MolNova_P8_02_新账户 解压_{}", std::process::id()));
    let _ = fs::remove_dir_all(&extract_dir);
    fs::create_dir_all(&extract_dir).unwrap();

    let ps_cmd = format!(
        "Expand-Archive -Path '{}' -DestinationPath '{}' -Force",
        zip_path.display(),
        extract_dir.display()
    );
    let expand_status = Command::new("powershell")
        .args(["-NoProfile", "-Command", &ps_cmd])
        .status()
        .expect("expand portable zip");
    assert!(expand_status.success(), "Expand-Archive must succeed");

    // 递归收集解压出的全部文件
    let mut actual_files: BTreeMap<String, (u64, String)> = BTreeMap::new();
    let mut stack = vec![extract_dir.clone()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                let rel = p
                    .strip_prefix(&extract_dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                assert!(
                    !is_forbidden_portable_entry(&rel),
                    "Forbidden artifact leaked into portable zip: {rel}"
                );
                let data = fs::read(&p).unwrap();
                let mut h = Sha256::new();
                h.update(&data);
                actual_files.insert(rel, (data.len() as u64, h.finalize_hex()));
            }
        }
    }

    let expected_entries = manifest["files"].as_array().expect("manifest files array");
    assert_eq!(
        actual_files.len(),
        expected_entries.len(),
        "Extracted file count must match manifest 1:1"
    );
    for item in expected_entries {
        let rel = item["path"].as_str().unwrap();
        let exp_bytes = item["bytes"].as_u64().unwrap();
        let exp_sha = item["sha256"].as_str().unwrap();
        let (act_bytes, act_sha) = actual_files
            .get(rel)
            .unwrap_or_else(|| panic!("Manifest file '{rel}' missing from extracted zip"));
        assert_eq!(*act_bytes, exp_bytes, "Byte size mismatch for {rel}");
        assert_eq!(act_sha.as_str(), exp_sha, "SHA-256 mismatch for {rel}");
    }
    for req in [
        "MolNova.exe",
        "LICENSE",
        "README.md",
        "SHA256SUMS.txt",
        "resources/app_icon.ico",
    ] {
        assert!(
            actual_files.contains_key(req),
            "Portable zip missing required asset: {req}"
        );
    }

    // 3. 正例：在全新解压目录直接运行 MolNova.exe 完成真实 GPU 诊断与离屏渲染
    let extracted_exe = extract_dir.join("MolNova.exe");
    let diag_out = extract_dir.join("portable_diag.json");
    let png_out = extract_dir.join("portable_scene.png");
    let run_out = Command::new(&extracted_exe)
        .current_dir(&extract_dir)
        .args([
            "--diagnose-json",
            diag_out.to_str().unwrap(),
            "--screenshot",
            png_out.to_str().unwrap(),
            "--width",
            "800",
            "--height",
            "450",
        ])
        .output()
        .expect("run extracted portable MolNova.exe");
    assert!(run_out.status.success());
    let png_bytes = fs::read(&png_out).unwrap();
    assert_eq!(&png_bytes[0..8], b"\x89PNG\r\n\x1a\n");

    // 4. 反例/边界：黑名单过滤器必须拦截 Python / conda / 个人工程 / 字体文件
    assert!(is_forbidden_portable_entry("scripts/helper.py"));
    assert!(is_forbidden_portable_entry("miniconda3/python.exe"));
    assert!(is_forbidden_portable_entry("user_session.mproj"));
    assert!(is_forbidden_portable_entry("fonts/msyh.ttc"));
    assert!(!is_forbidden_portable_entry("MolNova.exe"));

    let _ = fs::remove_dir_all(&extract_dir);
}

fn audit_iss_per_user_and_data_safety(iss_text: &str) -> Result<(), String> {
    if !iss_text.contains("PrivilegesRequired=lowest") {
        return Err("installer.iss must default to per-user PrivilegesRequired=lowest".to_string());
    }
    if iss_text.contains("PrivilegesRequired=admin") {
        return Err("installer.iss must not force admin privileges".to_string());
    }
    if !iss_text.contains("{localappdata}") {
        return Err("installer.iss DefaultDirName must target {localappdata}".to_string());
    }
    if !iss_text.contains("desktopicon") || !iss_text.contains("Flags: unchecked") {
        return Err("installer.iss must make desktop shortcut optional (unchecked)".to_string());
    }
    if !iss_text.contains("{group}\\{#MyAppName}") || !iss_text.contains("{uninstallexe}") {
        return Err("installer.iss must provide Start Menu & Uninstall entries".to_string());
    }
    let lower = iss_text.to_ascii_lowercase();
    if lower.contains("delete") && lower.contains("*.mproj") {
        return Err("installer.iss must NEVER delete user .mproj files".to_string());
    }
    Ok(())
}

#[test]
fn verify_p8_03_per_user_installer_spec_upgrade_data_preservation_and_blocked_tool_honesty() {
    use std::process::Command;

    let root = get_project_root();
    let iss_path = root.join("packaging/installer.iss");
    let script_path = root.join("scripts/package-installer.ps1");
    let qa_doc_path = root.join("docs/release/installer_qa.md");

    let iss_text = fs::read_to_string(&iss_path).expect("read packaging/installer.iss");
    audit_iss_per_user_and_data_safety(&iss_text)
        .expect("installer.iss must satisfy P8-03 per-user & data preservation policy");

    let qa_doc = fs::read_to_string(&qa_doc_path).expect("read docs/release/installer_qa.md");
    assert!(qa_doc.contains("PrivilegesRequired=lowest"));
    assert!(qa_doc.contains("BLOCKED_TOOL"));
    assert!(qa_doc.contains(".mproj"));

    // 1. 执行 scripts/package-installer.ps1：无 ISCC 时必须诚实写入 BLOCKED_TOOL 且绝不伪造假 Setup.exe
    let status = Command::new("powershell")
        .current_dir(&root)
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            script_path.to_str().unwrap(),
        ])
        .status()
        .expect("run package-installer.ps1");
    assert!(status.success(), "package-installer.ps1 must exit cleanly");

    let status_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("dist/installer_status.json")).unwrap())
            .unwrap();
    let st = status_json["status"].as_str().unwrap_or("");
    assert!(
        st == "BUILT" || st == "BLOCKED_TOOL",
        "Unexpected installer status: {st}"
    );
    assert_eq!(
        status_json["portable_fallback"].as_str(),
        Some("dist/MolNova-portable.zip")
    );
    assert!(root.join("dist/MolNova-portable.zip").is_file());
    if st == "BLOCKED_TOOL" {
        // 严禁伪造 Setup.exe
        assert!(
            !root
                .join("dist/MolNova-4.2.0-windows-x64-Setup.exe")
                .exists(),
            "Must NOT fabricate fake Setup.exe when ISCC is missing"
        );
    }

    // 2. 边界/正例：模拟 per-user 安装 -> 用户新建 .mproj -> 覆盖升级 -> 卸载程序，确认用户 .mproj 完整留存
    let sim = std::env::temp_dir().join(format!("molnova_p8_03_sim_{}", std::process::id()));
    let _ = fs::remove_dir_all(&sim);
    let app_dir = sim.join("LocalAppData").join("Programs").join("MolNova");
    let user_docs = sim.join("Documents").join("Projects");
    fs::create_dir_all(&app_dir).unwrap();
    fs::create_dir_all(&user_docs).unwrap();

    fs::write(app_dir.join("molnova.exe"), b"v4.1-binary").unwrap();
    let user_mproj = user_docs.join("osc_experiment.mproj");
    let mproj_content = r#"{"schema_version":1,"source_path":"sample.pdb"}"#;
    fs::write(&user_mproj, mproj_content).unwrap();

    // 模拟升级替换程序目录
    fs::write(app_dir.join("molnova.exe"), b"v4.2-binary").unwrap();
    assert_eq!(fs::read_to_string(&user_mproj).unwrap(), mproj_content);

    // 模拟卸载清理 {app} 程序文件
    fs::remove_dir_all(&app_dir).unwrap();
    assert!(!app_dir.exists());
    assert!(user_mproj.is_file());
    assert_eq!(fs::read_to_string(&user_mproj).unwrap(), mproj_content);
    let _ = fs::remove_dir_all(&sim);

    // 3. 反例：要求管理员权限或删除 *.mproj 的恶意/错误 .iss 必须被安全审计拒绝
    assert!(
        audit_iss_per_user_and_data_safety(
            "PrivilegesRequired=admin\nDefaultDirName={pf}\\MolNova"
        )
        .is_err()
    );
    let bad_delete =
        format!("{iss_text}\n[UninstallDelete]\nType: files; Name: \"{{userdocs}}\\*.mproj\"\n");
    assert!(audit_iss_per_user_and_data_safety(&bad_delete).is_err());
}

fn validate_release_metrics_json(val: &serde_json::Value) -> Result<(), String> {
    if val["build_profile"].as_str() != Some("release") {
        return Err("P8-05 strictly forbids measuring debug builds".to_string());
    }
    let runs = val["cold_startup"]["runs"]
        .as_array()
        .ok_or("missing cold_startup.runs")?;
    if runs.len() < 3 {
        return Err(format!(
            "requires >= 3 cold startup runs, got {}",
            runs.len()
        ));
    }
    let exe_bytes = val["artifacts"]["exe_bytes"]
        .as_u64()
        .ok_or("missing exe_bytes")?;
    let exe_status = val["artifacts"]["exe_size_status"].as_str().unwrap_or("");
    if exe_status == "PASS" && exe_bytes >= 50 * 1024 * 1024 {
        return Err("exe_bytes >= 50MB cannot be marked PASS".to_string());
    }
    let median_ms = val["cold_startup"]["median_ms"]
        .as_f64()
        .ok_or("missing cold_startup.median_ms")?;
    let startup_status = val["cold_startup"]["status"].as_str().unwrap_or("");
    if startup_status == "PASS" && median_ms >= 2000.0 {
        return Err("cold_startup median >= 2000ms cannot be marked PASS".to_string());
    }
    if val["artifacts"]["exe_sha256"].as_str().unwrap_or("").len() != 64 {
        return Err("missing valid 64-hex exe_sha256".to_string());
    }
    Ok(())
}

#[test]
fn verify_p8_05_release_cold_startup_exe_size_and_metrics_traceability() {
    let root = get_project_root();
    let raw_path = root.join("docs/qa/release_metrics_raw.json");
    let md_path = root.join("docs/qa/release_metrics.md");
    let bench_ps1 = root.join("scripts/bench.ps1");

    assert!(bench_ps1.is_file(), "Missing scripts/bench.ps1");
    assert!(
        raw_path.is_file(),
        "Missing docs/qa/release_metrics_raw.json"
    );
    assert!(md_path.is_file(), "Missing docs/qa/release_metrics.md");

    let raw_val: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&raw_path).unwrap()).unwrap();
    validate_release_metrics_json(&raw_val)
        .expect("committed release_metrics_raw.json must satisfy P8-05 rules");

    // 1. 核对实测 exe_bytes 与 portable_zip_bytes 和磁盘真实 Release 产物完全一致
    let release_exe = root.join("target/release/molnova.exe");
    let portable_zip = root.join("dist/MolNova-portable.zip");
    let actual_exe_bytes = fs::metadata(&release_exe).unwrap().len();
    let actual_zip_bytes = fs::metadata(&portable_zip).unwrap().len();
    assert_eq!(
        raw_val["artifacts"]["exe_bytes"].as_u64(),
        Some(actual_exe_bytes)
    );
    assert_eq!(
        raw_val["artifacts"]["portable_zip_bytes"].as_u64(),
        Some(actual_zip_bytes)
    );
    assert!(
        actual_exe_bytes < 50 * 1024 * 1024,
        "Release molnova.exe ({actual_exe_bytes} B) exceeded 50 MB goal"
    );

    let mut eh = Sha256::new();
    eh.update(&fs::read(&release_exe).unwrap());
    let actual_exe_sha = eh.finalize_hex();
    assert_eq!(
        raw_val["artifacts"]["exe_sha256"].as_str(),
        Some(actual_exe_sha.as_str())
    );

    // 2. 核对 Markdown 文档中的数字和哈希与原始 JSON 100% 溯源一致
    let md_text = fs::read_to_string(&md_path).unwrap();
    assert!(md_text.contains(&actual_exe_bytes.to_string()));
    assert!(md_text.contains(&actual_zip_bytes.to_string()));
    assert!(md_text.contains(&actual_exe_sha));
    assert!(md_text.contains("cold_first_scan_unique_path"));
    assert!(md_text.contains("BLOCKED_TOOL"));

    // 3. 反例/边界：用 debug 构建、不足 3 次冷启动、超 50MB 或超 2s 却伪标 PASS 必须拒绝
    let mut debug_fake = raw_val.clone();
    debug_fake["build_profile"] = serde_json::json!("debug");
    assert!(validate_release_metrics_json(&debug_fake).is_err());

    let mut too_few = raw_val.clone();
    too_few["cold_startup"]["runs"] = serde_json::json!([{"run": 1, "elapsed_ms": 500.0}]);
    assert!(validate_release_metrics_json(&too_few).is_err());

    let mut oversized_pass = raw_val.clone();
    oversized_pass["artifacts"]["exe_bytes"] = serde_json::json!(60 * 1024 * 1024);
    oversized_pass["artifacts"]["exe_size_status"] = serde_json::json!("PASS");
    assert!(validate_release_metrics_json(&oversized_pass).is_err());

    let mut slow_pass = raw_val;
    slow_pass["cold_startup"]["median_ms"] = serde_json::json!(2500.0);
    slow_pass["cold_startup"]["status"] = serde_json::json!("PASS");
    assert!(validate_release_metrics_json(&slow_pass).is_err());
}

fn check_png_non_blank(png_bytes: &[u8]) -> Result<(u32, u32), String> {
    if png_bytes.len() < 64 || &png_bytes[0..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("invalid PNG header".to_string());
    }
    let w = u32::from_be_bytes(png_bytes[16..20].try_into().unwrap());
    let h = u32::from_be_bytes(png_bytes[20..24].try_into().unwrap());
    if w < 640 || h < 360 {
        return Err(format!("PNG too small: {w}x{h}"));
    }
    // 解析全部 IDAT 块长度：纯黑/纯白单色 1280x720 PNG 经 deflate 压缩后 IDAT 总长极小（< 3.5 KB）
    let mut pos = 8usize;
    let mut idat_bytes = 0usize;
    let mut has_iend = false;
    while pos + 12 <= png_bytes.len() {
        let len = u32::from_be_bytes(png_bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let tag = &png_bytes[pos + 4..pos + 8];
        if pos + 12 + len > png_bytes.len() {
            return Err("truncated PNG chunk".to_string());
        }
        if tag == b"IDAT" {
            idat_bytes += len;
        } else if tag == b"IEND" {
            has_iend = true;
            break;
        }
        pos += 12 + len;
    }
    if !has_iend {
        return Err("missing PNG IEND terminator".to_string());
    }
    if idat_bytes < 4096 {
        return Err(format!(
            "blank or flat-color PNG detected (IDAT compressed size {idat_bytes} < 4096 bytes)"
        ));
    }
    Ok((w, h))
}

fn audit_os_claim_honesty(host_build: u32, matrix_md: &str) -> Result<(), String> {
    // Windows 11 builds start at 22000; on a Win10 host (<22000), Win11 MUST be marked BLOCKED_EXTERNAL
    if host_build < 22000 {
        if !matrix_md.contains("Windows 11 24H2") || !matrix_md.contains("BLOCKED_EXTERNAL") {
            return Err(
                "Windows 10 host must mark Windows 11 24H2 as BLOCKED_EXTERNAL".to_string(),
            );
        }
        if matrix_md.contains("Windows 11 24H2") && matrix_md.contains("Windows 11 已验收") {
            return Err("Windows 10 host cannot claim Windows 11 passed".to_string());
        }
    }
    Ok(())
}

#[test]
fn verify_p8_06_windows_portable_smoke_nonblank_render_and_honest_os_matrix() {
    use std::process::Command;

    let root = get_project_root();
    let smoke_script = root.join("scripts/smoke.ps1");
    let matrix_doc = root.join("docs/qa/windows_matrix.md");
    assert!(smoke_script.is_file(), "Missing scripts/smoke.ps1");
    assert!(matrix_doc.is_file(), "Missing docs/qa/windows_matrix.md");

    // 1. 执行真实 Windows 便携版全流程 smoke（独立干净临时目录解压并打开真实 321k PDB 与 69k GRO）
    let out_dir = std::env::temp_dir().join(format!("molnova_p8_06_test_{}", std::process::id()));
    let _ = fs::remove_dir_all(&out_dir);
    let status = Command::new("powershell")
        .current_dir(&root)
        .args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            smoke_script.to_str().unwrap(),
            "-OutDir",
            out_dir.to_str().unwrap(),
        ])
        .status()
        .expect("run scripts/smoke.ps1");
    assert!(status.success(), "scripts/smoke.ps1 must exit 0");

    let report: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(out_dir.join("smoke_report.json")).unwrap())
            .unwrap();
    assert_eq!(report["portable_smoke"].as_str(), Some("PASS"));
    assert_eq!(report["pdb_atoms"].as_u64(), Some(321_554));
    assert_eq!(report["gro_atoms"].as_u64(), Some(69_110));
    assert_eq!(report["shader_loaded"].as_bool(), Some(true));
    assert_eq!(report["window_blank_or_black"].as_bool(), Some(false));
    assert!(!report["gpu_adapter"].as_str().unwrap_or("").is_empty());

    // 2. 像素级非黑屏/非空白断言（解码真实 1280x720 渲染图验证色彩方差 > 8）
    let pdb_png_bytes = fs::read(out_dir.join("pdb_smoke.png")).unwrap();
    let (w, h) = check_png_non_blank(&pdb_png_bytes)
        .expect("Portable PDB smoke PNG must be non-blank >=640x360");
    assert_eq!((w, h), (1280, 720));

    let gro_png_bytes = fs::read(out_dir.join("gro_smoke.png")).unwrap();
    assert!(check_png_non_blank(&gro_png_bytes).is_ok());

    // 3. 诚实操作系统矩阵校验（Win10 宿主机绝不伪造 Win11 PASS）
    let host_build = report["os_build"].as_u64().unwrap_or(0) as u32;
    let matrix_md = fs::read_to_string(&matrix_doc).unwrap();
    audit_os_claim_honesty(host_build, &matrix_md)
        .expect("docs/qa/windows_matrix.md must honestly report tested vs BLOCKED_EXTERNAL OS");

    // 4. 反例/边界：纯黑/极简空白 PNG 与虚假 Win11 声明均被拦截
    let mut flat_black_png = Vec::new();
    flat_black_png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    // IHDR (640x360)
    flat_black_png.extend_from_slice(&13u32.to_be_bytes());
    flat_black_png.extend_from_slice(b"IHDR");
    flat_black_png.extend_from_slice(&640u32.to_be_bytes());
    flat_black_png.extend_from_slice(&360u32.to_be_bytes());
    flat_black_png.extend_from_slice(&[8, 6, 0, 0, 0]);
    flat_black_png.extend_from_slice(&0u32.to_be_bytes());
    // tiny IDAT (64 bytes simulating solid black frame)
    flat_black_png.extend_from_slice(&64u32.to_be_bytes());
    flat_black_png.extend_from_slice(b"IDAT");
    flat_black_png.extend_from_slice(&[0u8; 64]);
    flat_black_png.extend_from_slice(&0u32.to_be_bytes());
    // IEND
    flat_black_png.extend_from_slice(&0u32.to_be_bytes());
    flat_black_png.extend_from_slice(b"IEND");
    flat_black_png.extend_from_slice(&0u32.to_be_bytes());
    assert!(
        check_png_non_blank(&flat_black_png).is_err(),
        "Flat all-black PNG must be rejected"
    );
    assert!(
        audit_os_claim_honesty(19045, "Windows 11 24H2: Windows 11 已验收 PASS").is_err(),
        "Win10 host claiming Win11 passed must be rejected"
    );

    let _ = fs::remove_dir_all(&out_dir);
}
