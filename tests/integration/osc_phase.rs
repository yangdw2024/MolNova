//! P5-11 独立验收测试：OSC 相分离与相域统计（平面双片解析趋势、分块流式网格、EmptyPhase 边界与 GPU 可视化）

use super::*;
use molnova_render::camera::Camera;
use molnova_render::context::RenderContext;
use molnova_render::pipelines::{SphereInstance, SpherePipeline};
use molnova_render::renderer::DepthTarget;
use molnova_render::screenshot::save_texture_rgba8_png;
use wgpu::util::DeviceExt;

/// 构造两片平面界面 synthetic fixture：
/// - Donor 占据 x in [0, lx), y in [0, ly), z in [0, thickness_d)
/// - Acceptor 占据 x in [0, lx), y in [0, ly), z in [thickness_d, thickness_d + thickness_a)
///
/// 理论平面界面面积 = lx * ly (Å²)，理论给体/受体相域厚度 = thickness_d / thickness_a (Å)
fn build_planar_two_slab(
    nx: usize,
    ny: usize,
    nz_donor: usize,
    nz_acceptor: usize,
    spacing: f64,
) -> (Vec<OscComponentType>, Vec<f64>) {
    let mut labels = Vec::new();
    let mut positions = Vec::new();

    for ix in 0..nx {
        for iy in 0..ny {
            let x = (ix as f64 + 0.5) * spacing;
            let y = (iy as f64 + 0.5) * spacing;
            for iz in 0..nz_donor {
                let z = (iz as f64 + 0.5) * spacing;
                labels.push(OscComponentType::Donor);
                positions.extend_from_slice(&[x, y, z]);
            }
            for iz in 0..nz_acceptor {
                let z = ((nz_donor + iz) as f64 + 0.5) * spacing;
                labels.push(OscComponentType::Acceptor);
                positions.extend_from_slice(&[x, y, z]);
            }
        }
    }
    (labels, positions)
}

#[test]
fn verify_p5_11_planar_two_slab_analytical_trend_and_streaming_grid() {
    let voxel = 2.0;
    let cutoff = 3.2;

    // 1. 基准平面双片：6x6 体素界面 (12 x 12 = 144 Å²)，Donor 厚度 4 层 (8 Å)，Acceptor 厚度 4 层 (8 Å)
    let (lab_a, pos_a) = build_planar_two_slab(6, 6, 4, 4, voxel);
    let rep_a = phase_metrics(&lab_a, &pos_a, voxel, cutoff).expect("planar slab A");
    assert_eq!(rep_a.status, PhaseMetricsStatus::Valid);
    assert!(
        (rep_a.interface_metric.voxel_face_area_angstrom2 - 144.0).abs() < 1e-6,
        "Expected exact 144 Å² planar interface area, got {}",
        rep_a.interface_metric.voxel_face_area_angstrom2
    );
    assert!(
        (rep_a.domain_sizes.donor_angstrom - 8.0).abs() < 1e-6,
        "Expected donor thickness 8.0 Å, got {}",
        rep_a.domain_sizes.donor_angstrom
    );
    assert!(
        (rep_a.domain_sizes.acceptor_angstrom - 8.0).abs() < 1e-6,
        "Expected acceptor thickness 8.0 Å, got {}",
        rep_a.domain_sizes.acceptor_angstrom
    );
    assert!(rep_a.interface_metric.is_heuristic_proxy);
    assert!(
        rep_a
            .interface_metric
            .discretization_error_note
            .contains("NOT be reported as exact physical surface area")
    );
    assert!(rep_a.interface_metric.contact_pair_count > 0);
    assert!(rep_a.units.contains("Å²"));

    // 2. 界面面积翻倍：12x6 体素界面 (24 x 12 = 288 Å²) -> 界面面积精确翻倍，相域厚度保持 8 Å 不变
    let (lab_b, pos_b) = build_planar_two_slab(12, 6, 4, 4, voxel);
    let rep_b = phase_metrics(&lab_b, &pos_b, voxel, cutoff).expect("planar slab B");
    assert!(
        (rep_b.interface_metric.voxel_face_area_angstrom2 - 288.0).abs() < 1e-6,
        "Double-area slab must yield 288 Å², got {}",
        rep_b.interface_metric.voxel_face_area_angstrom2
    );
    assert!(
        rep_b.interface_metric.contact_pair_count > rep_a.interface_metric.contact_pair_count,
        "Contact pairs must increase monotonically with planar interface area"
    );
    assert!((rep_b.domain_sizes.donor_angstrom - 8.0).abs() < 1e-6);

    // 3. 给体厚度翻倍：6x6 体素界面，Donor 厚度 8 层 (16 Å) -> 给体相域尺寸精确翻倍为 16 Å
    let (lab_c, pos_c) = build_planar_two_slab(6, 6, 8, 4, voxel);
    let rep_c = phase_metrics(&lab_c, &pos_c, voxel, cutoff).expect("planar slab C");
    assert!((rep_c.interface_metric.voxel_face_area_angstrom2 - 144.0).abs() < 1e-6);
    assert!(
        (rep_c.domain_sizes.donor_angstrom - 16.0).abs() < 1e-6,
        "Double-thickness donor slab must report 16.0 Å, got {}",
        rep_c.domain_sizes.donor_angstrom
    );

    // 4. 大规模分块流式网格性能验证（> 16,000 原子，多流式块处理，无 O(N_d * N_a) 卡顿）
    let (lab_big, pos_big) = build_planar_two_slab(32, 32, 8, 8, voxel);
    assert_eq!(lab_big.len(), 16_384);
    let rep_big = phase_metrics(&lab_big, &pos_big, voxel, cutoff).expect("streaming large slab");
    assert_eq!(rep_big.status, PhaseMetricsStatus::Valid);
    assert_eq!(rep_big.streaming_blocks_processed, 4);
    assert!((rep_big.interface_metric.voxel_face_area_angstrom2 - 4096.0).abs() < 1e-6);

    // 5. 真实 GPU 960x540 平面双片给/受体相分离渲染截图
    render_planar_slab_png(&lab_a, &pos_a);
}

#[test]
fn verify_p5_11_empty_phase_zero_and_invalid_parameter_guards() {
    // 1. 仅给体无受体 -> 明确返回 EmptyPhase 与 0
    let donor_only = vec![OscComponentType::Donor; 4];
    let pos4 = vec![0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0, 2.0, 2.0, 0.0];
    let rep_no_acc = phase_metrics(&donor_only, &pos4, 2.0, 4.0).expect("donor-only empty phase");
    assert!(matches!(
        rep_no_acc.status,
        PhaseMetricsStatus::EmptyPhase { ref missing } if missing == "acceptor"
    ));
    assert_eq!(rep_no_acc.domain_sizes.donor_angstrom, 0.0);
    assert_eq!(rep_no_acc.domain_sizes.acceptor_angstrom, 0.0);
    assert_eq!(rep_no_acc.interface_metric.voxel_face_area_angstrom2, 0.0);
    assert_eq!(rep_no_acc.interface_metric.contact_pair_count, 0);

    // 2. 仅受体无给体 -> 明确返回 EmptyPhase 与 0
    let acc_only = vec![OscComponentType::Acceptor; 4];
    let rep_no_don = phase_metrics(&acc_only, &pos4, 2.0, 4.0).expect("acceptor-only empty phase");
    assert!(matches!(
        rep_no_don.status,
        PhaseMetricsStatus::EmptyPhase { ref missing } if missing == "donor"
    ));
    assert_eq!(rep_no_don.interface_metric.voxel_face_area_angstrom2, 0.0);

    // 3. 空体系 -> EmptyPhase
    let rep_empty = phase_metrics(&[], &[], 2.0, 4.0).expect("empty system");
    assert!(matches!(
        rep_empty.status,
        PhaseMetricsStatus::EmptyPhase { .. }
    ));

    // 4. 反例：非法体素/截断参数、长度不匹配与 NaN 坐标显式报错
    assert!(phase_metrics(&donor_only, &pos4, 0.0, 4.0).is_err());
    assert!(phase_metrics(&donor_only, &pos4, 2.0, -1.0).is_err());
    assert!(phase_metrics(&donor_only, &pos4[0..6], 2.0, 4.0).is_err());
    let mut bad_pos = pos4.clone();
    bad_pos[3] = f64::NAN;
    assert!(phase_metrics(&donor_only, &bad_pos, 2.0, 4.0).is_err());
}

fn render_planar_slab_png(labels: &[OscComponentType], positions: &[f64]) {
    let ctx = RenderContext::probe_headless().expect("GPU headless context");
    let width = 960u32;
    let height = 540u32;
    let format = wgpu::TextureFormat::Rgba8Unorm;

    let mut spheres = Vec::with_capacity(labels.len());
    for (i, &lab) in labels.iter().enumerate() {
        let color = match lab {
            OscComponentType::Donor => [0.92, 0.25, 0.45, 1.0],
            OscComponentType::Acceptor => [0.18, 0.72, 0.94, 1.0],
            _ => [0.65, 0.65, 0.65, 1.0],
        };
        spheres.push(SphereInstance {
            center: [
                positions[i * 3] as f32,
                positions[i * 3 + 1] as f32,
                positions[i * 3 + 2] as f32,
            ],
            radius: 0.72,
            color,
        });
    }

    let mut sphere_bytes =
        Vec::with_capacity(spheres.len() * std::mem::size_of::<SphereInstance>());
    for s in &spheres {
        for v in s
            .center
            .iter()
            .chain(std::iter::once(&s.radius))
            .chain(s.color.iter())
        {
            sphere_bytes.extend_from_slice(&v.to_ne_bytes());
        }
    }
    let sphere_buf = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("p5_11_spheres"),
            contents: &sphere_bytes,
            usage: wgpu::BufferUsages::VERTEX,
        });

    let mut cam = Camera::new();
    cam.aspect = width as f32 / height as f32;
    cam.fit_bounds([0.0, 0.0, 0.0], [12.0, 12.0, 16.0]);
    cam.orbit(0.65, 0.35);
    let uniforms = cam.build_uniforms();
    let mut cam_bytes = Vec::with_capacity(std::mem::size_of_val(&uniforms));
    for v in uniforms
        .view_proj
        .iter()
        .chain(uniforms.view.iter())
        .chain(uniforms.proj.iter())
        .chain(uniforms.camera_pos.iter())
        .chain(
            [
                uniforms.near,
                uniforms.far,
                uniforms.radius_scale,
                uniforms._pad1[0],
                uniforms._pad1[1],
            ]
            .iter(),
        )
    {
        cam_bytes.extend_from_slice(&v.to_ne_bytes());
    }
    cam_bytes.resize(std::mem::size_of_val(&uniforms), 0);
    let cam_buf = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("p5_11_cam"),
            contents: &cam_bytes,
            usage: wgpu::BufferUsages::UNIFORM,
        });

    let pipe = SpherePipeline::new(&ctx.device, format, Some(DepthTarget::FORMAT));
    let exp_buf = ctx
        .device
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("p5_11_exp_buf"),
            contents: &[0u8; std::mem::size_of::<molnova_render::camera::ExplorerUniforms>()],
            usage: wgpu::BufferUsages::UNIFORM,
        });
    let bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("p5_11_bg"),
        layout: &pipe.bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: cam_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: exp_buf.as_entire_binding(),
            },
        ],
    });

    let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("p5_11_color"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
    let depth = DepthTarget::new(&ctx.device, width, height);

    let mut enc = ctx
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("p5_11_enc"),
        });
    {
        let mut rpass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("p5_11_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.06,
                        g: 0.08,
                        b: 0.13,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth.view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rpass.set_pipeline(&pipe.pipeline);
        rpass.set_bind_group(0, &bg, &[]);
        rpass.set_vertex_buffer(0, sphere_buf.slice(..));
        rpass.draw(0..6, 0..spheres.len() as u32);
    }
    ctx.queue.submit(Some(enc.finish()));

    let out_path = std::env::temp_dir().join("molnova_p5_11_scene.png");
    save_texture_rgba8_png(
        &ctx.device,
        &ctx.queue,
        &color_tex,
        width,
        height,
        &out_path,
    )
    .expect("save P5-11 GPU screenshot");
    assert!(out_path.exists());
}
