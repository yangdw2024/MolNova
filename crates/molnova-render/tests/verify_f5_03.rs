//! F5-03 Tile Cache, Streaming I/O & Non-blocking GPU Upload Verification
//!
//! 满足 F5-03 规范契约：
//! - `CpuTileCache::load`
//! - `GpuTileCache::upload`
//! - `TileScheduler::prioritize`
//! - 1000 次反复 zoom/切换场景无泄漏、小 buffer limit 分块加载不崩溃

use molnova_core::storage::cache::CpuTileCache;
use molnova_core::storage::prefetch::{TileRequest, TileScheduler};
use molnova_render::context::RenderContext;
use molnova_render::gpu_types::GpuAtom;
use molnova_render::upload::GpuTileCache;

#[test]
fn verify_f5_03_tile_cache_scheduler_and_streaming_upload() {
    // 1. CpuTileCache::load 固定预算与 LRU 逐出
    let mut cpu_cache = CpuTileCache::new(2048);
    for i in 0..1000u64 {
        let tile_id = i % 3;
        let tile = cpu_cache
            .load(tile_id, |id| Ok(vec![id as u8; 512]))
            .unwrap();
        assert_eq!(tile.tile_id, tile_id);
        assert!(cpu_cache.used_bytes <= cpu_cache.max_bytes);
    }
    assert!(cpu_cache.hits > 0);
    assert!(cpu_cache.misses > 0);
    cpu_cache.invalidate_scene();
    assert_eq!(cpu_cache.used_bytes, 0);

    // 2. TileScheduler::prioritize 视锥与距离优先级
    let mut reqs = vec![
        TileRequest {
            tile_id: 1,
            distance_sq: 10.0,
            in_frustum: false,
        },
        TileRequest {
            tile_id: 2,
            distance_sq: 100.0,
            in_frustum: true,
        },
        TileRequest {
            tile_id: 3,
            distance_sq: 5.0,
            in_frustum: true,
        },
    ];
    TileScheduler::prioritize(&mut reqs);
    assert_eq!(reqs[0].tile_id, 3);
    assert_eq!(reqs[1].tile_id, 2);
    assert_eq!(reqs[2].tile_id, 1);

    // 3. GpuTileCache::upload 小 buffer limit 模拟器与 1000 次切换无泄漏
    let Ok(ctx) = RenderContext::probe_headless() else {
        return;
    };
    let mut gpu_cache = GpuTileCache::new(256 * 1024, 64 * 1024);
    let chunk: Vec<GpuAtom> = (0..512)
        .map(|i| GpuAtom::new([i as f32, 0.0, 0.0], 1.0, [1.0, 1.0, 1.0, 1.0]))
        .collect();

    for i in 0..1000u64 {
        let tid = i % 32;
        let uploaded = gpu_cache
            .upload(&ctx.device, &ctx.queue, tid, &chunk)
            .expect("Chunked upload within small buffer limit");
        assert_eq!(uploaded, 512);
        assert!(gpu_cache.used_bytes <= gpu_cache.max_bytes);
        if i % 200 == 199 {
            gpu_cache.invalidate_scene();
            assert_eq!(gpu_cache.used_bytes, 0);
        }
    }

    // 超出单块 buffer limit 返回 Err 而不是崩溃
    let oversized: Vec<GpuAtom> = vec![GpuAtom::new([0.0; 3], 1.0, [1.0; 4]); 4096];
    assert!(
        gpu_cache
            .upload(&ctx.device, &ctx.queue, 999, &oversized)
            .is_err()
    );
}
