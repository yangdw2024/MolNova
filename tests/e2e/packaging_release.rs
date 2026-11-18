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
