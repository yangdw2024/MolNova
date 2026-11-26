//! P2-10 · 统一颜色和表示策略独立验收测试
//!
//! 验收条件：
//! - ColorScheme::Element / Residue / Chain
//! - Representation::BallStick / Vdw / Line / Points
//! - 共享原子 style map，绝不跨表示复写 core 元素数据
//! - 缺失 chain/residue 使用稳定 fallback palette
//! - 四种表示切换无 state leak
//! - 不同元素的半径与颜色各不相同
//! - 所有模式有一致选中/隐藏语义
//! - 大体系切换自动选择性能 LOD，并在 UI 标记聚合
//! - 函数名以 `verify_p2_10` 开头

use molnova_core::atom::{AtomId, ElementIndex, PositionAngstrom};
use molnova_core::bond::{BondOrder, BondOrigin};
use molnova_core::molecule::Molecule;
use molnova_core::selection::SelectionSet;
use molnova_render::bonds::GpuBondBuffer;
use molnova_render::colors::{
    AtomStyleMap, ColorScheme, FALLBACK_CHAIN_COLOR, FALLBACK_RESIDUE_COLOR,
    LARGE_SYSTEM_LOD_THRESHOLD, Representation, SELECTION_HIGHLIGHT_COLOR,
    element_color_and_vdw_radius,
};
use molnova_render::context::RenderContext;
use molnova_render::renderer::{RenderMode, RepresentationMode, SceneRenderer};
use molnova_render::screenshot::read_texture_rgba8;

fn build_multi_element_test_molecule() -> Molecule {
    let mut mol = Molecule::new();
    let chain_a = mol.chains.intern("A");
    let chain_b = mol.chains.intern("B");
    let res_asp = mol.residues.intern(chain_a, 1, ' ', "ASP");
    let res_lys = mol.residues.intern(chain_b, 2, ' ', "LYS");
    let res_unk = mol.residues.intern(chain_a, 3, ' ', "XYZ99");

    // 0: H (Z=1), chain A, ASP
    mol.atoms
        .push(
            PositionAngstrom([-2.5, 0.0, 0.0]),
            ElementIndex(1),
            0,
            res_asp,
            chain_a,
        )
        .unwrap();
    // 1: C (Z=6), chain A, ASP
    mol.atoms
        .push(
            PositionAngstrom([-1.2, 0.5, 0.0]),
            ElementIndex(6),
            0,
            res_asp,
            chain_a,
        )
        .unwrap();
    // 2: N (Z=7), chain B, LYS
    mol.atoms
        .push(
            PositionAngstrom([0.0, 0.0, 0.0]),
            ElementIndex(7),
            0,
            res_lys,
            chain_b,
        )
        .unwrap();
    // 3: O (Z=8), chain B, LYS
    mol.atoms
        .push(
            PositionAngstrom([1.3, 0.4, 0.0]),
            ElementIndex(8),
            0,
            res_lys,
            chain_b,
        )
        .unwrap();
    // 4: S (Z=16), missing chain (-1) and missing residue (-1)
    mol.atoms
        .push(
            PositionAngstrom([2.6, 0.0, 0.0]),
            ElementIndex(16),
            0,
            -1,
            -1,
        )
        .unwrap();
    // 5: Fe (Z=26), unknown residue XYZ99, empty chain (0)
    mol.atoms
        .push(
            PositionAngstrom([0.0, -1.6, 0.0]),
            ElementIndex(26),
            0,
            res_unk,
            0,
        )
        .unwrap();

    mol.bonds
        .push(
            AtomId(0),
            AtomId(1),
            BondOrder::Single,
            BondOrigin::SourceUnambiguous,
        )
        .unwrap();
    mol.bonds
        .push(
            AtomId(1),
            AtomId(2),
            BondOrder::Single,
            BondOrigin::SourceUnambiguous,
        )
        .unwrap();
    mol.bonds
        .push(
            AtomId(2),
            AtomId(3),
            BondOrder::Double,
            BondOrigin::SourceUnambiguous,
        )
        .unwrap();
    mol.bonds
        .push(
            AtomId(3),
            AtomId(4),
            BondOrder::Single,
            BondOrigin::SourceUnambiguous,
        )
        .unwrap();

    mol
}

#[test]
fn verify_p2_10_distinct_elements_and_fallback_palettes() {
    // 1. 正例：常见元素的颜色和范德华半径各不相同
    let zs = [1u8, 6, 7, 8, 16, 26]; // H, C, N, O, S, Fe
    let props: Vec<([f32; 4], f32)> = zs
        .iter()
        .map(|&z| element_color_and_vdw_radius(z))
        .collect();

    for i in 0..props.len() {
        for j in (i + 1)..props.len() {
            assert_ne!(
                props[i].0, props[j].0,
                "Elements Z={} and Z={} must have distinct colors",
                zs[i], zs[j]
            );
            assert!(
                (props[i].1 - props[j].1).abs() > 1e-4,
                "Elements Z={} and Z={} must have distinct vdw radii ({} vs {})",
                zs[i],
                zs[j],
                props[i].1,
                props[j].1
            );
        }
    }

    // 2. 反例/边界：缺失 chain / residue 严格命中稳定 fallback palette
    let mol = build_multi_element_test_molecule();
    let orig_elements = mol.atoms.elements.clone();
    let orig_positions = mol.atoms.positions.clone();

    let by_elem = AtomStyleMap::build(&mol, ColorScheme::Element, None);
    let by_res = AtomStyleMap::build(&mol, ColorScheme::Residue, None);
    let by_chain = AtomStyleMap::build(&mol, ColorScheme::Chain, None);

    // 残基着色：ASP vs LYS 不同，缺失 residue (-1) 命中稳定 FALLBACK_RESIDUE_COLOR
    assert_ne!(by_res.entries[0].base_color, by_res.entries[2].base_color);
    assert_eq!(by_res.entries[4].base_color, FALLBACK_RESIDUE_COLOR);
    // 未知残基名 XYZ99 使用确定性稳定哈希色，多次构建严格一致
    let by_res_repeat = AtomStyleMap::build(&mol, ColorScheme::Residue, None);
    assert_eq!(
        by_res.entries[5].base_color,
        by_res_repeat.entries[5].base_color
    );

    // 链着色：Chain A vs Chain B 不同，缺失 chain (-1) 和空 chain (0) 命中 FALLBACK_CHAIN_COLOR
    assert_ne!(
        by_chain.entries[0].base_color,
        by_chain.entries[2].base_color
    );
    assert_eq!(by_chain.entries[4].base_color, FALLBACK_CHAIN_COLOR);
    assert_eq!(by_chain.entries[5].base_color, FALLBACK_CHAIN_COLOR);

    // 绝不复写 core 元素或坐标数据
    assert_eq!(mol.atoms.elements, orig_elements);
    assert_eq!(mol.atoms.positions, orig_positions);
    assert_eq!(by_elem.entries.len(), mol.atoms.len());
}

#[test]
fn verify_p2_10_consistent_selection_hidden_and_large_system_lod() {
    let mut mol = build_multi_element_test_molecule();
    // 隐藏第 4 号原子，选中第 2 号原子
    mol.atoms.set_hidden(AtomId(4), true).unwrap();
    let mut sel = SelectionSet::new();
    sel.set(AtomId(2), true);

    let reps = [
        Representation::BallStick,
        Representation::Vdw,
        Representation::Line,
        Representation::Points,
    ];

    for scheme in [
        ColorScheme::Element,
        ColorScheme::Residue,
        ColorScheme::Chain,
    ] {
        let style_map = AtomStyleMap::build(&mol, scheme, Some(&sel));
        assert_eq!(style_map.visible_count(), 5, "Hidden atom must be excluded");
        assert_eq!(
            style_map.visible_selected_count(),
            1,
            "Selected visible atom count must be 1"
        );

        for rep in reps {
            let gpu_atoms = style_map.to_gpu_atoms(&mol, rep);
            // 所有表示法严格输出相同数量的可见原子（隐藏语义一致）
            assert_eq!(gpu_atoms.len(), 5);
            // 选中原子在所有表示法与着色方案下保持统一高亮颜色
            assert_eq!(gpu_atoms[2].color, SELECTION_HIGHLIGHT_COLOR);
            // 选中原子半径相对未选中按 1.15 缩放
            let expected_r = style_map.entries[2].vdw_radius * rep.radius_scale() * 1.15;
            assert!((gpu_atoms[2].radius - expected_r).abs() < 1e-5);
        }
    }

    // 边界：大体系切换自动选择性能 LOD 并在 UI 标记聚合
    let small = AtomStyleMap::resolve_representation_lod(Representation::Vdw, 5_000);
    assert_eq!(small.effective, Representation::Vdw);
    assert!(small.ui_aggregation_badge.is_none());

    let huge = AtomStyleMap::resolve_representation_lod(
        Representation::BallStick,
        LARGE_SYSTEM_LOD_THRESHOLD + 1,
    );
    assert_eq!(huge.requested, Representation::BallStick);
    assert_eq!(huge.effective, Representation::Points);
    assert!(
        huge.ui_aggregation_badge
            .as_deref()
            .is_some_and(|s| s.contains("LOD Aggregated"))
    );
}

#[test]
fn verify_p2_10_four_representation_switch_no_state_leak_gpu() {
    let Ok(ctx) = RenderContext::probe_headless() else {
        println!("Skipping GPU test: headless adapter not available");
        return;
    };

    let mol = build_multi_element_test_molecule();
    let orig_elements = mol.atoms.elements.clone();

    let mut renderer = SceneRenderer::new(&ctx);
    let mut sel = SelectionSet::new();
    sel.set(AtomId(1), true);

    let bonds = GpuBondBuffer::from_molecule(&ctx.device, &mol, false, 0.18);

    let sequence = [
        (
            Representation::BallStick,
            ColorScheme::Element,
            RenderMode::BallAndStick,
            RepresentationMode::BallStick,
        ),
        (
            Representation::Vdw,
            ColorScheme::Residue,
            RenderMode::Vdw,
            RepresentationMode::Vdw,
        ),
        (
            Representation::Line,
            ColorScheme::Chain,
            RenderMode::Wireframe,
            RepresentationMode::Line,
        ),
        (
            Representation::Points,
            ColorScheme::Element,
            RenderMode::Points,
            RepresentationMode::Points,
        ),
        // 切回 BallStick 验证无任何残留状态污染
        (
            Representation::BallStick,
            ColorScheme::Element,
            RenderMode::BallAndStick,
            RepresentationMode::BallStick,
        ),
    ];

    let mut first_ballstick_pixels: Option<Vec<u8>> = None;

    for (step, (rep, scheme, expected_mode, expected_rep_mode)) in sequence.iter().enumerate() {
        renderer.set_color_scheme(*scheme);
        let decision = renderer.set_unified_representation(*rep, mol.atoms.len());
        assert_eq!(decision.effective, *rep);
        assert!(decision.ui_aggregation_badge.is_none());
        assert_eq!(renderer.color_scheme(), *scheme);
        assert_eq!(renderer.config.mode, *expected_mode);
        assert_eq!(renderer.config.representation, *expected_rep_mode);

        let (scene, style_map) = renderer
            .upload_styled_scene(&ctx, &mol, Some(&sel))
            .expect("Upload styled scene");
        assert_eq!(style_map.scheme, *scheme);
        assert_eq!(scene.atom_count as usize, mol.atoms.len());

        renderer.camera.fit_bounds(scene.bounds.0, scene.bounds.1);
        let tex = renderer
            .render_scene_offscreen_with_bonds(&ctx, &scene, Some(&bonds), (320, 240), None)
            .expect("Offscreen render");

        let stats = renderer.last_draw_stats;
        assert_eq!(stats.mode, *expected_rep_mode);
        assert!(stats.draw_calls >= 1, "step {step} should issue draw calls");

        let pixels = read_texture_rgba8(&ctx.device, &ctx.queue, &tex, 320, 240)
            .expect("Read back rendered pixels");
        // 验证非全黑画面（存在着色后的像素变化）
        let distinct_pixels = pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0] != pixels[0] || px[1] != pixels[1] || px[2] != pixels[2])
            .count();
        assert!(
            distinct_pixels > 20,
            "step {step} ({rep:?}/{scheme:?}) rendered blank image ({distinct_pixels} non-bg pixels)"
        );

        if step == 0 {
            first_ballstick_pixels = Some(pixels);
        } else if step == 4 {
            // 切过全部四种表示和三种配色再切回后，渲染输出像素与首次严格一致（零 state leak）
            assert_eq!(
                Some(pixels),
                first_ballstick_pixels,
                "State leak detected after cycling through all 4 representations"
            );
        }
    }

    // 确认 core 元素数据未被任何表示或配色切换修改
    assert_eq!(mol.atoms.elements, orig_elements);
}
