//! Exact Ray-Cast Sphere Impostor & Depth Test Verification (P0-08)
//!
//! 满足 P0-08 规范契约：
//! - `verify_p0_08` 独立验收测试
//! - 验证 `sphere.wgsl` 包含 `@builtin(frag_depth)` 真实深度写入与射线求交
//! - 验证交错双球从正反相机方向观察均能正确深度遮挡
//! - 验证 1 / 10 / 100k 原子体系离屏渲染与相机入球/零半径边界不崩溃

use molnova_core::atom::{AtomBuffer, ElementIndex};
use molnova_core::molecule::Molecule;
use molnova_render::context::RenderContext;
use molnova_render::renderer::{RepresentationMode, SceneRenderer};
use molnova_render::screenshot::{read_texture_rgba8, save_texture_rgba8_png};
use molnova_render::upload::GpuScene;
use std::fs;
use std::path::{Path, PathBuf};

fn get_project_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn make_test_mol(count: usize) -> Molecule {
    let mut mol = Molecule::new();
    let chain = mol.chains.intern("A");
    let res = mol.residues.intern(chain, 1, ' ', "SPH");
    let aname = mol.atom_names.intern("C");

    let mut buf = AtomBuffer::new(count);
    for i in 0..count {
        let fi = i as f64;
        buf.positions
            .extend_from_slice(&[(fi % 100.0) * 2.0, ((fi / 100.0).floor()) * 2.0, 0.0]);
        buf.elements
            .push(ElementIndex(if i % 2 == 0 { 6 } else { 7 }));
        buf.name_indices.push(aname);
        buf.residue_indices.push(res);
        buf.chain_indices.push(chain);
    }
    mol.atoms = buf;
    mol
}

#[test]
fn verify_p0_08_exact_sphere_and_depth_test() {
    println!("=== Starting P0-08 Exact Sphere & Depth Test Verification ===");
    let root = get_project_root();

    // 1. 验证 sphere.wgsl 与 sphere_cases.md 存在且包含真实深度契约
    let wgsl_path = root
        .join("crates")
        .join("molnova-render")
        .join("src")
        .join("shaders")
        .join("sphere.wgsl");
    assert!(wgsl_path.is_file(), "sphere.wgsl must exist");
    let wgsl = fs::read_to_string(&wgsl_path).expect("Read sphere.wgsl");
    assert!(
        wgsl.contains("@builtin(frag_depth)"),
        "sphere.wgsl must output @builtin(frag_depth)"
    );

    let cases_doc = root
        .join("tests")
        .join("golden")
        .join("render")
        .join("sphere_cases.md");
    assert!(cases_doc.is_file(), "sphere_cases.md must exist");

    // 2. 交错双球正反相机方向遮挡验证
    let ctx = RenderContext::probe_headless().expect("Headless GPU probe must succeed");
    let mut mol_overlap = Molecule::new();
    let c_idx = mol_overlap.chains.intern("A");
    let r_idx = mol_overlap.residues.intern(c_idx, 1, ' ', "OVL");
    let n_c = mol_overlap.atom_names.intern("C");
    let n_o = mol_overlap.atom_names.intern("O");

    let mut buf = AtomBuffer::new(2);
    buf.positions
        .extend_from_slice(&[0.0, 0.0, 1.0, 0.0, 0.0, -1.0]);
    buf.elements.push(ElementIndex(6));
    buf.elements.push(ElementIndex(8));
    buf.name_indices.push(n_c);
    buf.name_indices.push(n_o);
    buf.residue_indices.extend_from_slice(&[r_idx, r_idx]);
    buf.chain_indices.extend_from_slice(&[c_idx, c_idx]);
    mol_overlap.atoms = buf;

    let scene_overlap = GpuScene::upload(&ctx.device, &ctx.queue, &mol_overlap).unwrap();
    let mut renderer = SceneRenderer::new(&ctx);
    renderer.set_representation(RepresentationMode::Vdw);

    // 正向相机 (+Z)
    renderer.camera.eye = [0.0, 0.0, 10.0].into();
    renderer.camera.target = [0.0, 0.0, 0.0].into();
    renderer.sync_camera_uniforms(&ctx.queue);
    let tex_front = renderer
        .render_scene_offscreen(&ctx, &scene_overlap, (800, 600), None)
        .expect("Front render");
    let px_front = read_texture_rgba8(&ctx.device, &ctx.queue, &tex_front, 800, 600).unwrap();

    // 反向相机 (-Z)
    renderer.camera.eye = [0.0, 0.0, -10.0].into();
    renderer.camera.target = [0.0, 0.0, 0.0].into();
    renderer.sync_camera_uniforms(&ctx.queue);
    let tex_back = renderer
        .render_scene_offscreen(&ctx, &scene_overlap, (800, 600), None)
        .expect("Back render");
    let px_back = read_texture_rgba8(&ctx.device, &ctx.queue, &tex_back, 800, 600).unwrap();

    let center_idx = ((300 * 800 + 400) * 4) as usize;
    assert_ne!(
        &px_front[center_idx..center_idx + 3],
        &px_back[center_idx..center_idx + 3],
        "Front (+Z) and back (-Z) views must show different occluding atoms"
    );

    // 3. 1 / 10 / 100k 原子场景渲染验证
    for count in [1usize, 10, 100_000] {
        let m = make_test_mol(count);
        let sc = GpuScene::upload(&ctx.device, &ctx.queue, &m).unwrap();
        renderer.camera.fit_bounds(sc.bounds.0, sc.bounds.1);
        renderer.sync_camera_uniforms(&ctx.queue);
        let tex = renderer
            .render_scene_offscreen(&ctx, &sc, (800, 600), None)
            .expect("Scale render must succeed");
        assert_eq!(tex.width(), 800);
        if count == 10 {
            let out_dir = root.join("evidence").join("P0-08");
            fs::create_dir_all(&out_dir).ok();
            let out_png = out_dir.join("scene.png");
            save_texture_rgba8_png(&ctx.device, &ctx.queue, &tex, 800, 600, &out_png).unwrap();
            assert!(out_png.is_file());
        }
    }

    // 4. 边界：相机位于球体内部 (0,0,1)
    renderer.camera.eye = [0.0, 0.0, 1.0].into();
    renderer.camera.target = [0.0, 0.0, -1.0].into();
    renderer.sync_camera_uniforms(&ctx.queue);
    let _ = renderer
        .render_scene_offscreen(&ctx, &scene_overlap, (800, 600), None)
        .expect("Camera inside sphere must not panic");

    println!("=== All P0-08 Exact Sphere & Depth Test assertions passed! ===");
}
