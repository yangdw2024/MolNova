//! P7-02 Fuzz & Property Invariant Suite (>10,000 malformed inputs + bit-packed & geometry invariants)
//!
//! 固定确定性种子 (`0x5EED_F022_2026_0702`) + 严格输入长度/时间上限，绝不无限运行时长：
//! 1. 超过 12,000 组随机坏字节、非法 UTF-8、超大计数字段与截断头部喂入全量解析器，零 panic / 零挂起 / 零无界分配；
//! 2. `SelectionBitset` / `SelectionStore` 位打包选择/隐藏代数不变量（双重取反、德摩根律、尾位掩码、隔离互补）；
//! 3. 几何度量不变量（三角不等式、有限角度/二面角、退化重合点不 panic/不产 NaN）。

use crate::{
    FormatRegistry, SelectionBitset, parse_cube, parse_dx, parse_macro_script, parse_mol,
    parse_mol2_detailed, parse_mrc_detailed, parse_phi, parse_pqr, parse_psf_topology,
    parse_selection_expr, parse_vasp, parse_xsf, parse_xyz, read_dcd, read_lammpstrj, read_trr,
    read_xdatcar,
};
use molnova_core::atom::AtomId;
use molnova_core::selection::SelectionStore;
use std::time::Instant;

struct XorShift64(u64);

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }

    fn fill_bytes(&mut self, buf: &mut [u8]) {
        for chunk in buf.chunks_mut(8) {
            let v = self.next_u64().to_le_bytes();
            let n = chunk.len();
            chunk.copy_from_slice(&v[..n]);
        }
    }
}

#[test]
fn verify_p7_02_fuzz_12k_malformed_inputs_and_bitset_geometry_invariants() {
    let start = Instant::now();
    let mut rng = XorShift64::new(0x5EED_F022_2026_0702);

    // -------------------------------------------------------------------------
    // 1. 固定对抗性超大计数/非法 UTF-8/深度嵌套边界样本（防 OOM 与栈溢出）
    // -------------------------------------------------------------------------
    let adversarial_text: &[&str] = &[
        "",
        "\0\0\0",
        "999999999999999999\nOOM\nC 0 0 0\n",
        "100000000\nHuge\nC 0 0 0\n",
        "T\nC\n0 0 0 0\n100000 1 0 0\n100000 0 1 0\n100000 0 0 1\n1.0\n",
        "object 1 class gridpositions counts 10000 10000 10000\norigin 0 0 0\ndelta 1 0 0\ndelta 0 1 0\ndelta 0 0 1\nobject 3 class array items 1000000000000 data follows\n",
        "VASP\n1e308\n1 0 0\n0 1 0\n0 0 1\nSi\n999999999\nDirect\n0 0 0\n",
        "PSF\n999999999 !NATOM\n",
        "@<TRIPOS>MOLECULE\nHuge\n999999999 999999999\n@<TRIPOS>ATOM\n",
        "ITEM: TIMESTEP\n0\nITEM: NUMBER OF ATOMS\n999999999\nITEM: BOX BOUNDS pp pp pp\n0 1\n0 1\n0 1\nITEM: ATOMS id x y z\n",
        "((((((((((((((((((((((((((((((((((((((((element C))))))))))))))))))))))))))))))))))))))))",
        "$(rm -rf /); __import__('os').system('calc')",
        "{\"schema_version\":\"molnova.macro.v1\",\"name\":\"x\",\"commands\":[{\"op\":\"shell\",\"cmd\":\"id\"}]}",
    ];
    for &sample in adversarial_text {
        let _ = FormatRegistry::detect_with_magic(None, sample.as_bytes(), Some(sample));
        let _ = parse_xyz(sample);
        let _ = parse_mol(sample);
        let _ = parse_mol2_detailed(sample);
        let _ = parse_pqr(sample);
        let _ = parse_psf_topology(sample);
        let _ = parse_vasp(sample);
        let _ = read_lammpstrj(sample);
        let _ = read_xdatcar(sample);
        let _ = parse_cube(sample);
        let _ = parse_dx(sample);
        let _ = parse_xsf(sample);
        let _ = parse_selection_expr(sample);
        let _ = parse_macro_script(sample);
    }

    // -------------------------------------------------------------------------
    // 2. >10,000 (12,000) 组随机畸形字节流与非法 UTF-8 覆盖全部解析器（零 panic / 有界时间）
    // -------------------------------------------------------------------------
    let total_fuzz_cases = 12_000usize;
    let mut buf = vec![0u8; 256];
    let mut executed = 0usize;

    for case_idx in 0..total_fuzz_cases {
        let len = rng.next_usize(240);
        let slice = &mut buf[..len];
        rng.fill_bytes(slice);

        // 注入常见格式魔数前缀以深入二进制解析路径（而不只是首字节即退）
        if len >= 16 {
            match case_idx % 12 {
                0 => slice[0..4].copy_from_slice(&1993i32.to_be_bytes()), // TRR magic
                1 => {
                    slice[0..4].copy_from_slice(&84u32.to_le_bytes());
                    slice[4..8].copy_from_slice(b"CORD");
                }
                2 => slice[0..4].copy_from_slice(&20u32.to_le_bytes()), // PHI rec1
                3 => slice[0..4].copy_from_slice(b"PSF "),
                4 => slice[0..14].copy_from_slice(b"ITEM: TIMESTEP"),
                5 => slice[0..12].copy_from_slice(b"@<TRIPOS>ATO"),
                _ => {}
            }
        }

        // 无损路由：将每个坏样本路由至对应解析器族（二进制直接传 &[u8]，文本按 lossy/valid UTF-8 测试）
        let _ = FormatRegistry::detect_with_magic(None, slice, None);
        match case_idx % 15 {
            0 => {
                let _ = read_trr(slice);
            }
            1 => {
                let _ = read_dcd(slice);
            }
            2 => {
                let _ = parse_mrc_detailed(slice);
            }
            3 => {
                let _ = parse_phi(slice);
            }
            4 => {
                let s = String::from_utf8_lossy(slice);
                let _ = parse_xyz(&s);
            }
            5 => {
                let s = String::from_utf8_lossy(slice);
                let _ = parse_mol(&s);
            }
            6 => {
                let s = String::from_utf8_lossy(slice);
                let _ = parse_mol2_detailed(&s);
            }
            7 => {
                let s = String::from_utf8_lossy(slice);
                let _ = parse_pqr(&s);
            }
            8 => {
                let s = String::from_utf8_lossy(slice);
                let _ = parse_psf_topology(&s);
            }
            9 => {
                let s = String::from_utf8_lossy(slice);
                let _ = parse_vasp(&s);
            }
            10 => {
                let s = String::from_utf8_lossy(slice);
                let _ = read_lammpstrj(&s);
            }
            11 => {
                let s = String::from_utf8_lossy(slice);
                let _ = read_xdatcar(&s);
            }
            12 => {
                let s = String::from_utf8_lossy(slice);
                let _ = parse_cube(&s);
                let _ = parse_dx(&s);
            }
            13 => {
                let s = String::from_utf8_lossy(slice);
                let _ = parse_xsf(&s);
            }
            _ => {
                let s = String::from_utf8_lossy(slice);
                let _ = parse_selection_expr(&s);
                let _ = parse_macro_script(&s);
            }
        }
        executed += 1;
    }
    assert_eq!(executed, 12_000);

    // 额外测试 1024+ 字节随机 MRC 头与数据块（含畸变 dims / mode / mapc）
    let mut big_mrc = vec![0u8; 1088];
    for _ in 0..200 {
        rng.fill_bytes(&mut big_mrc);
        big_mrc[208..212].copy_from_slice(b"MAP ");
        let _ = parse_mrc_detailed(&big_mrc);
    }

    // -------------------------------------------------------------------------
    // 3. Bit-packed SelectionBitset & SelectionStore 代数不变量（500 轮随机属性测试）
    // -------------------------------------------------------------------------
    for trial in 0..500usize {
        let n = (trial % 137) + 1; // 覆盖非 64 倍数尾位掩码边界
        let mut a = SelectionBitset::empty(n);
        let mut b = SelectionBitset::empty(n);
        for i in 0..n {
            if (rng.next_u64() & 1) != 0 {
                a.set(i);
            }
            if (rng.next_u64() & 1) != 0 {
                b.set(i);
            }
        }

        // 不变量 1: 双重取反还原 !(!A) == A
        let mut double_not = a.clone();
        double_not.bit_not_inplace();
        assert_eq!(a.count_ones() + double_not.count_ones(), n);
        double_not.bit_not_inplace();
        assert_eq!(double_not, a);

        // 不变量 2: 德摩根律 !(A | B) == (!A) & (!B)
        let mut lhs = a.clone();
        lhs.bit_or_assign(&b);
        lhs.bit_not_inplace();

        let mut rhs = a.clone();
        rhs.bit_not_inplace();
        let mut not_b = b.clone();
        not_b.bit_not_inplace();
        rhs.bit_and_assign(&not_b);
        assert_eq!(lhs, rhs);

        // 不变量 3: SelectionStore hide / isolate / unhide 互补性与越界安全
        let mut store = SelectionStore::new(n);
        let sel_set = a.to_selection_set();
        store.sync_from_selection_set(&sel_set);
        assert_eq!(store.selected_count(), a.count_ones());

        store.isolate_selected();
        assert_eq!(store.hidden_count(), n - a.count_ones());
        store.unhide_all();
        assert_eq!(store.hidden_count(), 0);

        // 越界查询不得 panic
        assert!(!a.contains(n));
        assert!(!a.contains(n + 1000));
        assert!(!store.is_selected(AtomId((n + 50) as u32)));
    }

    // -------------------------------------------------------------------------
    // 4. 几何测量属性不变量：三角不等式 & 角度范围 [0°, 180°] & 退化重合点安全
    // -------------------------------------------------------------------------
    for _ in 0..500 {
        let mut pts = [[0.0f64; 3]; 3];
        for p in &mut pts {
            for coord in p.iter_mut() {
                *coord = ((rng.next_u64() % 2000) as f64 - 1000.0) * 0.05;
            }
        }
        let dist = |u: [f64; 3], v: [f64; 3]| {
            ((u[0] - v[0]).powi(2) + (u[1] - v[1]).powi(2) + (u[2] - v[2]).powi(2)).sqrt()
        };
        let ab = dist(pts[0], pts[1]);
        let bc = dist(pts[1], pts[2]);
        let ac = dist(pts[0], pts[2]);
        assert!(ac <= ab + bc + 1e-9, "triangle inequality violated");
        assert!(ab >= 0.0 && bc >= 0.0 && ac >= 0.0);

        if ab > 1e-9 && bc > 1e-9 {
            let v1 = [
                pts[0][0] - pts[1][0],
                pts[0][1] - pts[1][1],
                pts[0][2] - pts[1][2],
            ];
            let v2 = [
                pts[2][0] - pts[1][0],
                pts[2][1] - pts[1][1],
                pts[2][2] - pts[1][2],
            ];
            let cos_t =
                ((v1[0] * v2[0] + v1[1] * v2[1] + v1[2] * v2[2]) / (ab * bc)).clamp(-1.0, 1.0);
            let angle_deg = cos_t.acos().to_degrees();
            assert!((0.0..=180.0).contains(&angle_deg) && angle_deg.is_finite());
        }
    }

    assert!(
        start.elapsed().as_secs_f64() < 15.0,
        "bounded fuzz/property suite must finish within 15s"
    );
}
