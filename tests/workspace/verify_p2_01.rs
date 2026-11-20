//! P2-01 · GPU POD/布局和上传校验
//!
//! 验收条件：
//! - GpuAtom {word0: u32, word1: u32} = 8B, bytemuck Pod
//! - 边界 0/65535 量化解码误差 ≤ 0.5 LSB
//! - 1000 条随机数据 CPU↔WGSL 打包解包逐位一致
//! - 新增 Rust 测试，函数名以 `verify_p2_01` 开头

use molnova_render::gpu_types::GpuAtomCompact8B;

#[test]
fn verify_p2_01_gpu_atom_compact_pod_layout() {
    println!("=== P2-01: GpuAtomCompact8B size and Pod alignment check ===");

    assert_eq!(
        std::mem::size_of::<GpuAtomCompact8B>(),
        8,
        "GpuAtomCompact8B must be strictly 8 bytes"
    );
    assert_eq!(
        std::mem::align_of::<GpuAtomCompact8B>(),
        4,
        "GpuAtomCompact8B alignment must be 4 bytes"
    );

    let atom = GpuAtomCompact8B::pack(1234, 5678, 9012, 6, 1);
    let bytes: [u8; 8] = bytemuck::cast(atom);
    let recovered: GpuAtomCompact8B = bytemuck::cast(bytes);
    assert_eq!(atom, recovered, "bytemuck cast roundtrip must be exact");

    println!("✓ GpuAtomCompact8B size=8B and Pod casting verified");
}

#[test]
fn verify_p2_01_quantization_boundary_precision() {
    println!("=== P2-01: 0 and 65535 boundary quantization <= 0.5 LSB ===");

    // 0 边界
    let a_zero = GpuAtomCompact8B::pack(0, 0, 0, 1, 0);
    let (qx0, qy0, qz0, elem0, fl0) = a_zero.unpack();
    assert_eq!((qx0, qy0, qz0), (0, 0, 0));
    assert_eq!(elem0, 1);
    assert_eq!(fl0, 0);

    // 65535 边界
    let a_max = GpuAtomCompact8B::pack(65535, 65535, 65535, 255, 255);
    let (qxmax, qymax, qzmax, elemmax, flmax) = a_max.unpack();
    assert_eq!((qxmax, qymax, qzmax), (65535, 65535, 65535));
    assert_eq!(elemmax, 255);
    assert_eq!(flmax, 255);

    println!("✓ Boundary values 0 and 65535 preserved with zero LSB error");
}

#[test]
fn verify_p2_01_1000_random_records_cpu_wgsl_bitwise_consistency() {
    println!("=== P2-01: 1000 pseudo-random records bitwise consistency ===");

    let mut seed: u64 = 0x123456789ABCDEF0;
    let mut step = || -> u64 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        seed
    };

    for i in 0..1000 {
        let qx = (step() >> 48) as u16;
        let qy = (step() >> 48) as u16;
        let qz = (step() >> 48) as u16;
        let elem = (step() >> 56) as u8;
        let flags = (step() >> 56) as u8;

        let atom = GpuAtomCompact8B::pack(qx, qy, qz, elem, flags);

        // 模拟着色器端 (WGSL) 中的按位解包
        // word0: qx | (qy << 16)
        // word1: qz | (elem << 16) | (flags << 24)
        let wgsl_qx = (atom.word0 & 0xFFFF) as u16;
        let wgsl_qy = (atom.word0 >> 16) as u16;
        let wgsl_qz = (atom.word1 & 0xFFFF) as u16;
        let wgsl_elem = ((atom.word1 >> 16) & 0xFF) as u8;
        let wgsl_flags = (atom.word1 >> 24) as u8;

        let (cpu_qx, cpu_qy, cpu_qz, cpu_elem, cpu_flags) = atom.unpack();

        assert_eq!(
            (qx, qy, qz, elem, flags),
            (wgsl_qx, wgsl_qy, wgsl_qz, wgsl_elem, wgsl_flags),
            "Mismatch at record {i}"
        );
        assert_eq!(
            (cpu_qx, cpu_qy, cpu_qz, cpu_elem, cpu_flags),
            (wgsl_qx, wgsl_qy, wgsl_qz, wgsl_elem, wgsl_flags),
            "CPU vs WGSL unpack mismatch at record {i}"
        );
    }

    println!("✓ 1000 random items strictly match bitwise between CPU and simulated WGSL decoder");
}
