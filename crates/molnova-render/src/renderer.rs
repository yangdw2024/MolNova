//! Renderer — 真实 wgpu 帧生命周期、深度附件与错误恢复

use crate::bonds::GpuBondBuffer;
use crate::camera::{Camera, CameraUniforms, ExplorerUniforms};
use crate::colors::{AtomStyleMap, ColorScheme, Representation, RepresentationLodDecision};
use crate::context::{RenderContext, RenderError};
use crate::picking::{PickingPipeline, PickingResources};
use crate::pipelines::{CylinderPipeline, LinePipeline, PointsPipeline, SpherePipeline};
use crate::screenshot::save_texture_rgba8_png;
use crate::upload::GpuScene;
use molnova_core::atom::AtomId;
use std::path::Path;

/// 渲染模式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderMode {
    BallAndStick,
    Vdw,
    Wireframe,
    Points,
    Cartoon,
}

/// 分子显示表示法（F3-03 / F6-02 规范契约）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RepresentationMode {
    Points,
    Vdw,
    Line,
    #[default]
    BallStick,
    Cartoon,
}

/// 单帧绘制调用与几何统计
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawStats {
    pub mode: RepresentationMode,
    pub atom_count: u32,
    pub bond_count: u32,
    pub draw_calls: u32,
    pub vertices_drawn: u64,
    pub has_ambiguous_bonds: bool,
}

/// 科研渲染材质风格（GPU 实时片元着色）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ShadingStyle {
    /// 工作室三点写实光照
    #[default]
    StudioPbr,
    /// ChimeraX 柔光瓷器（半兰伯特软阴影）
    SoftClay,
    /// 顶级期刊插画（Goodsell 分层色阶 + 黑色轮廓描边）
    PublicationToon,
    /// 高光琉璃 / 封面大片双高光
    GlossyMetallic,
    /// 学术平铺简图
    FlatTechnical,
    /// 霓虹荧光边缘透视（封面大片特效）
    RimGlow,
    /// VMD / Tachyon 哑光柔焦 AO Chalky（顶刊 CPK + IGMH 推荐）
    AoChalky,
}

impl ShadingStyle {
    pub const ALL: [Self; 7] = [
        Self::StudioPbr,
        Self::SoftClay,
        Self::PublicationToon,
        Self::GlossyMetallic,
        Self::FlatTechnical,
        Self::RimGlow,
        Self::AoChalky,
    ];

    pub const fn to_shader_id(self) -> f32 {
        match self {
            Self::StudioPbr => 0.0,
            Self::SoftClay => 1.0,
            Self::PublicationToon => 2.0,
            Self::GlossyMetallic => 3.0,
            Self::FlatTechnical => 4.0,
            Self::RimGlow => 5.0,
            Self::AoChalky => 6.0,
        }
    }

    pub const fn label(self, zh: bool) -> &'static str {
        match (self, zh) {
            (Self::StudioPbr, true) => "工作室 PBR",
            (Self::StudioPbr, false) => "Studio PBR",
            (Self::SoftClay, true) => "ChimeraX 柔光",
            (Self::SoftClay, false) => "Soft Clay",
            (Self::PublicationToon, true) => "论文插画描边",
            (Self::PublicationToon, false) => "Goodsell Toon",
            (Self::GlossyMetallic, true) => "高光琉璃",
            (Self::GlossyMetallic, false) => "Glossy Cover",
            (Self::FlatTechnical, true) => "学术平铺",
            (Self::FlatTechnical, false) => "Flat Technical",
            (Self::RimGlow, true) => "霓虹轮廓发光",
            (Self::RimGlow, false) => "Rim Glow",
            (Self::AoChalky, true) => "Tachyon AO 哑光",
            (Self::AoChalky, false) => "AO Chalky",
        }
    }
}

/// 渲染器配置
#[derive(Debug, Clone)]
pub struct RenderConfig {
    pub mode: RenderMode,
    pub representation: RepresentationMode,
    pub color_scheme: ColorScheme,
    pub lod_aggregation_badge: Option<String>,
    pub sphere_quality: f32,
    pub bond_radius: f32,
    pub show_labels: bool,
    pub clear_color: wgpu::Color,
    pub shading_style: ShadingStyle,
    pub outline_strength: f32,
    pub specular_strength: f32,
    pub ambient_ao: f32,
    pub fog_density: f32,
    pub licorice_mode: bool,
    pub multi_layer_baked: bool,
    pub key_light_azimuth_deg: f32,
    pub key_light_elevation_deg: f32,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            mode: RenderMode::BallAndStick,
            representation: RepresentationMode::BallStick,
            color_scheme: ColorScheme::Element,
            lod_aggregation_badge: None,
            sphere_quality: 1.0,
            bond_radius: 0.16,
            show_labels: false,
            clear_color: wgpu::Color {
                r: 0.004,
                g: 0.006,
                b: 0.011,
                a: 1.0,
            },
            shading_style: ShadingStyle::StudioPbr,
            outline_strength: 0.0,
            specular_strength: 0.42,
            ambient_ao: 0.22,
            fog_density: 0.0,
            licorice_mode: false,
            multi_layer_baked: false,
            key_light_azimuth_deg: 28.0,
            key_light_elevation_deg: 36.0,
        }
    }
}

/// 深度缓冲区附件 (`Depth32Float`)
pub struct DepthTarget {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
}

impl DepthTarget {
    pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

    pub fn new(device: &wgpu::Device, width: u32, height: u32) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("MolNova Depth Target"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Self::FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            width: w,
            height: h,
        }
    }
}

/// 单帧渲染上下文
pub struct FrameContext {
    pub output: wgpu::SurfaceTexture,
    pub view: wgpu::TextureView,
    pub encoder: wgpu::CommandEncoder,
}

/// 主场景渲染器
pub struct SceneRenderer {
    pub config: RenderConfig,
    pub camera: Camera,
    pub depth: DepthTarget,
    pub viewport_size: (u32, u32),
    /// 可选实际 3D 视口区域 `[x, y, width, height]`（物理像素），避免侧栏遮挡导致分子偏心被裁切
    pub viewport_rect: Option<[f32; 4]>,
    pub frames_rendered: u64,
    pub sphere_pipeline: SpherePipeline,
    pub points_pipeline: PointsPipeline,
    pub cylinder_pipeline: CylinderPipeline,
    pub line_pipeline: LinePipeline,
    pub cartoon_pipeline: crate::cartoon::CartoonPipeline,
    pub cartoon_mesh: Option<crate::cartoon::CartoonMesh>,
    pub volume_pipeline: crate::volume::VolumeRenderPipeline,
    pub wboit_targets: Option<crate::volume::WboitTargets>,
    pub ssao_pass: crate::post::SsaoPass,
    pub ssao_targets: Option<crate::post::SsaoIntermediateTargets>,
    pub ssao_enabled: bool,
    pub ssao_color_format: wgpu::TextureFormat,
    pub picking_pipeline: PickingPipeline,
    pub picking_resources: Option<PickingResources>,
    pub camera_uniform_buffer: wgpu::Buffer,
    pub explorer_uniform_buffer: wgpu::Buffer,
    pub explorer_uniforms: ExplorerUniforms,
    pub camera_bind_group: wgpu::BindGroup,
    pub last_draw_stats: DrawStats,
}

pub type Renderer = SceneRenderer;

impl SceneRenderer {
    pub fn new(ctx: &RenderContext) -> Self {
        let (w, h) = ctx
            .config
            .as_ref()
            .map(|c| (c.width, c.height))
            .unwrap_or((1280, 720));
        let depth = DepthTarget::new(&ctx.device, w, h);
        let color_format = ctx
            .config
            .as_ref()
            .map(|c| c.format)
            .unwrap_or(wgpu::TextureFormat::Rgba8UnormSrgb);
        let sphere_pipeline =
            SpherePipeline::new(&ctx.device, color_format, Some(DepthTarget::FORMAT));
        let points_pipeline = PointsPipeline::new(
            &ctx.device,
            color_format,
            Some(DepthTarget::FORMAT),
            &sphere_pipeline.bind_group_layout,
        );
        let cylinder_pipeline = CylinderPipeline::new(
            &ctx.device,
            color_format,
            Some(DepthTarget::FORMAT),
            &sphere_pipeline.bind_group_layout,
        );
        let line_pipeline = LinePipeline::new(
            &ctx.device,
            color_format,
            Some(DepthTarget::FORMAT),
            &sphere_pipeline.bind_group_layout,
        );
        let cartoon_pipeline =
            crate::cartoon::CartoonPipeline::new(&ctx.device, color_format, DepthTarget::FORMAT);
        let volume_pipeline = crate::volume::VolumeRenderPipeline::new(
            &ctx.device,
            &sphere_pipeline.bind_group_layout,
            color_format,
        );
        let ssao_pass = crate::post::SsaoPass::new(&ctx.device, color_format);
        let picking_pipeline =
            PickingPipeline::new(&ctx.device, &sphere_pipeline.bind_group_layout);

        let camera = Camera::new();
        let uniforms = camera.build_uniforms();
        let camera_uniform_buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SceneRenderer Camera Uniform Buffer"),
            size: std::mem::size_of::<CameraUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        ctx.queue
            .write_buffer(&camera_uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let explorer_uniforms = ExplorerUniforms::default();
        let explorer_uniform_buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("SceneRenderer Explorer Uniform Buffer"),
            size: std::mem::size_of::<ExplorerUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        ctx.queue.write_buffer(
            &explorer_uniform_buffer,
            0,
            bytemuck::bytes_of(&explorer_uniforms),
        );

        let camera_bind_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("SceneRenderer Camera BindGroup"),
            layout: &sphere_pipeline.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: camera_uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: explorer_uniform_buffer.as_entire_binding(),
                },
            ],
        });

        Self {
            config: RenderConfig::default(),
            camera,
            depth,
            viewport_size: (w.max(1), h.max(1)),
            viewport_rect: None,
            frames_rendered: 0,
            sphere_pipeline,
            points_pipeline,
            cylinder_pipeline,
            line_pipeline,
            cartoon_pipeline,
            cartoon_mesh: None,
            volume_pipeline,
            wboit_targets: None,
            ssao_pass,
            ssao_targets: None,
            ssao_enabled: false,
            ssao_color_format: color_format,
            picking_pipeline,
            picking_resources: None,
            camera_uniform_buffer,
            explorer_uniform_buffer,
            explorer_uniforms,
            camera_bind_group,
            last_draw_stats: DrawStats::default(),
        }
    }

    pub fn set_mode(&mut self, mode: RenderMode) {
        self.config.mode = mode;
        self.config.representation = match mode {
            RenderMode::BallAndStick => RepresentationMode::BallStick,
            RenderMode::Vdw => RepresentationMode::Vdw,
            RenderMode::Wireframe => RepresentationMode::Line,
            RenderMode::Points => RepresentationMode::Points,
            RenderMode::Cartoon => RepresentationMode::Cartoon,
        };
    }

    /// 设置分子显示表示法（F3-03 / P2-10 契约方法，同步 RenderMode 无状态泄漏）
    pub fn set_representation(&mut self, mode: RepresentationMode) {
        self.config.representation = mode;
        self.config.mode = match mode {
            RepresentationMode::BallStick => RenderMode::BallAndStick,
            RepresentationMode::Vdw => RenderMode::Vdw,
            RepresentationMode::Line => RenderMode::Wireframe,
            RepresentationMode::Points => RenderMode::Points,
            RepresentationMode::Cartoon => RenderMode::Cartoon,
        };
        self.config.lod_aggregation_badge = None;
    }

    /// 按统一 `Representation` 切换表示法并自动处理大体系性能 LOD 标记（P2-10 契约方法）
    pub fn set_unified_representation(
        &mut self,
        rep: Representation,
        atom_count: usize,
    ) -> RepresentationLodDecision {
        let decision = AtomStyleMap::resolve_representation_lod(rep, atom_count);
        self.set_representation(decision.effective.to_mode());
        self.config.lod_aggregation_badge = decision.ui_aggregation_badge.clone();
        decision
    }

    /// 设置着色方案（P2-10 契约方法）
    pub fn set_color_scheme(&mut self, scheme: ColorScheme) {
        self.config.color_scheme = scheme;
    }

    /// 获取当前着色方案
    pub fn color_scheme(&self) -> ColorScheme {
        self.config.color_scheme
    }

    /// 使用共享 `AtomStyleMap` 将分子按当前着色方案与表示法上传为 `GpuScene`（不修改原分子数据）
    pub fn upload_styled_scene(
        &self,
        ctx: &RenderContext,
        mol: &molnova_core::molecule::Molecule,
        selection: Option<&molnova_core::selection::SelectionSet>,
    ) -> Result<(GpuScene, AtomStyleMap), RenderError> {
        let style_map = AtomStyleMap::build(mol, self.config.color_scheme, selection);
        let rep = Representation::from_mode(self.config.representation);
        // 球体/点云着色器在 GPU 端还会乘以 CameraUniforms.radius_scale，此处保持与 VDW 一致的基础半径，
        // 选中高亮与隐藏原子语义在 AtomStyleMap 中统一处理。
        let mut gpu_atoms = Vec::with_capacity(style_map.visible_count());
        for style in &style_map.entries {
            if style.hidden {
                continue;
            }
            let idx = style.atom_id.as_usize();
            let pos = [
                mol.atoms.positions[idx * 3] as f32,
                mol.atoms.positions[idx * 3 + 1] as f32,
                mol.atoms.positions[idx * 3 + 2] as f32,
            ];
            let radius = if style.selected {
                style.vdw_radius * 1.15
            } else {
                style.vdw_radius
            };
            let _ = rep;
            gpu_atoms.push(crate::gpu_types::GpuAtom::new(
                pos,
                radius,
                style.effective_color(),
            ));
        }
        let scene = GpuScene::upload_atoms(&ctx.device, &ctx.queue, &gpu_atoms)?;
        Ok((scene, style_map))
    }

    /// 使用扩展出版级调色板上传 `GpuScene`（支持 Licorice 甘草棒无缝等径模式）
    pub fn upload_styled_scene_with_palette(
        &self,
        ctx: &RenderContext,
        mol: &molnova_core::molecule::Molecule,
        palette: crate::colors::ColorPalette,
        selection: Option<&molnova_core::selection::SelectionSet>,
        licorice_radius: Option<f32>,
    ) -> Result<(GpuScene, AtomStyleMap), RenderError> {
        let style_map = AtomStyleMap::build_with_palette(mol, palette, selection);
        let mut gpu_atoms = Vec::with_capacity(style_map.visible_count());
        for style in &style_map.entries {
            if style.hidden {
                continue;
            }
            let idx = style.atom_id.as_usize();
            let pos = [
                mol.atoms.positions[idx * 3] as f32,
                mol.atoms.positions[idx * 3 + 1] as f32,
                mol.atoms.positions[idx * 3 + 2] as f32,
            ];
            let base_r = if let Some(lr) = licorice_radius {
                // 甘草棒模式：球体半径与键圆柱体完全一致，形成丝滑圆头连接
                lr
            } else {
                style.vdw_radius
            };
            let radius = if style.selected {
                base_r * 1.18
            } else {
                base_r
            };
            gpu_atoms.push(crate::gpu_types::GpuAtom::new(
                pos,
                radius,
                style.effective_color(),
            ));
        }
        let scene = GpuScene::upload_atoms(&ctx.device, &ctx.queue, &gpu_atoms)?;
        Ok((scene, style_map))
    }

    /// 设置待渲染的 Cartoon 骨架网格
    pub fn set_cartoon_mesh(&mut self, mesh: Option<crate::cartoon::CartoonMesh>) {
        self.cartoon_mesh = mesh;
    }

    /// 设置 SSAO 屏幕空间环境光遮蔽开关
    pub fn set_ssao_enabled(&mut self, enabled: bool) {
        self.ssao_enabled = enabled;
    }

    pub fn update_camera(&mut self, camera: Camera) {
        self.camera = camera;
    }

    /// 精确拾取当前视口中指定屏幕坐标处的原子（F3-04 规范契约）
    ///
    /// - 输出 AtomId + 1 编码，0 严格代表背景未命中返回 None；
    /// - 共享与 Sphere Impostor 完全一致的 Ray-Sphere 几何测试与深度投影；
    /// - 剪裁区域（Scissor Rect）仅覆盖 1 像素，计算开销极低；
    /// - 异步 Staging Buffer 回读，避免无意义全屏回读与 UI 卡顿。
    pub fn pick(
        &mut self,
        ctx: &RenderContext,
        scene: &GpuScene,
        screen_pos: (u32, u32),
    ) -> Option<AtomId> {
        let vp = self.viewport_size;
        self.pick_at(ctx, scene, screen_pos, vp)
    }

    /// 在指定视口尺寸下拾取指定屏幕像素处的原子
    pub fn pick_at(
        &mut self,
        ctx: &RenderContext,
        scene: &GpuScene,
        screen_pos: (u32, u32),
        viewport_size: (u32, u32),
    ) -> Option<AtomId> {
        let (vp_w, vp_h) = viewport_size;
        if scene.atom_count == 0 || screen_pos.0 >= vp_w || screen_pos.1 >= vp_h {
            return None;
        }

        let need_recreate = match &self.picking_resources {
            Some(res) => res.width != vp_w || res.height != vp_h,
            None => true,
        };
        if need_recreate {
            self.picking_resources = Some(PickingResources::new(&ctx.device, vp_w, vp_h));
        }
        let res = self
            .picking_resources
            .as_ref()
            .ok_or(())
            .ok()?;

        // 拾取与当前相机参数与缩放严格对齐
        self.sync_camera_uniforms(&ctx.queue);

        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("MolNova Picking Command Encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("MolNova Picking Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &res.id_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: 0.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &res.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // 与主 3D 视口保持一致的 viewport 偏移，确保侧栏展开时拾取坐标零偏差
            if let Some([vx, vy, vw, vh]) = self.viewport_rect {
                let x = vx.max(0.0).min(vp_w.saturating_sub(1) as f32);
                let y = vy.max(0.0).min(vp_h.saturating_sub(1) as f32);
                let w = vw.max(1.0).min((vp_w as f32 - x).max(1.0));
                let h = vh.max(1.0).min((vp_h as f32 - y).max(1.0));
                pass.set_viewport(x, y, w, h, 0.0, 1.0);
            }
            // 硬件 Scissor Rect 仅剪裁拾取点所在的 1x1 像素
            pass.set_scissor_rect(screen_pos.0, screen_pos.1, 1, 1);
            pass.set_pipeline(&self.picking_pipeline.pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_vertex_buffer(0, scene.atom_buffer.slice(..));
            pass.draw(0..6, 0..scene.atom_count);
        }

        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &res.id_texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: screen_pos.0,
                    y: screen_pos.1,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &res.staging_buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );

        ctx.queue.submit(Some(encoder.finish()));

        let slice = res.staging_buffer.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = ctx.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });

        rx.recv().ok()?.ok()?;
        let mapped = slice.get_mapped_range().ok()?;
        let raw_val = u32::from_ne_bytes(mapped[0..4].try_into().ok()?);
        drop(mapped);
        res.staging_buffer.unmap();

        if raw_val == 0 {
            None
        } else {
            Some(AtomId(raw_val - 1))
        }
    }

    /// 将当前相机参数与材质/描边/深度雾参数同步至 GPU Uniform 缓冲区
    pub fn sync_camera_uniforms(&self, queue: &wgpu::Queue) {
        let r_scale = if self.config.licorice_mode || self.config.multi_layer_baked {
            // Licorice 或多图层模式原子半径已烘焙进 GpuAtom.radius，无需再乘统一缩放
            1.0
        } else {
            let base_scale = match self.config.representation {
                RepresentationMode::Points => 0.22,
                RepresentationMode::Vdw => 1.0,
                RepresentationMode::Line => 0.1,
                RepresentationMode::BallStick => 0.35,
                RepresentationMode::Cartoon => 0.2,
            };
            (base_scale * self.config.sphere_quality.clamp(0.15, 2.5)).max(0.05)
        };
        let style_params = [
            self.config.shading_style.to_shader_id(),
            self.config.outline_strength.clamp(0.0, 1.0),
            self.config.specular_strength.clamp(0.0, 1.8),
            self.config.ambient_ao.clamp(0.05, 0.85),
        ];
        let fog_color_density = [
            self.config.clear_color.r as f32,
            self.config.clear_color.g as f32,
            self.config.clear_color.b as f32,
            self.config.fog_density.clamp(0.0, 1.0),
        ];
        let az = self.config.key_light_azimuth_deg.to_radians();
        let el = self.config.key_light_elevation_deg.to_radians();
        let light_dir_and_extra = [
            el.cos() * az.sin(),
            el.sin(),
            el.cos() * az.cos(),
            1.0,
        ];
        let uniforms = self.camera.build_uniforms_full(
            r_scale,
            style_params,
            fog_color_density,
            light_dir_and_extra,
        );
        queue.write_buffer(
            &self.camera_uniform_buffer,
            0,
            bytemuck::bytes_of(&uniforms),
        );
    }

    /// 在指定的 RenderPass 中绘制 GpuScene 中的所有原子（球体 Impostor 管线）
    /// Update Explorer mode GPU uniforms (`enabled = 0.0` by default for zero regression).
    pub fn set_explorer_uniforms(&mut self, queue: &wgpu::Queue, uniforms: ExplorerUniforms) {
        self.explorer_uniforms = uniforms;
        queue.write_buffer(
            &self.explorer_uniform_buffer,
            0,
            bytemuck::bytes_of(&self.explorer_uniforms),
        );
    }

    pub fn draw_atoms<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, scene: &'a GpuScene) {
        if scene.atom_count == 0 {
            return;
        }
        pass.set_pipeline(&self.sphere_pipeline.pipeline);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.set_vertex_buffer(0, scene.atom_buffer.slice(..));
        pass.draw(0..6, 0..scene.atom_count);
    }

    /// 在指定的 RenderPass 中绘制点云（Points 管线，F3-03 契约）
    pub fn draw_points<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, scene: &'a GpuScene) {
        if scene.atom_count == 0 {
            return;
        }
        pass.set_pipeline(&self.points_pipeline.pipeline);
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.set_vertex_buffer(0, scene.atom_buffer.slice(..));
        pass.draw(0..6, 0..scene.atom_count);
    }

    /// 在指定的 RenderPass 中绘制键（Line 或 BallStick 圆柱体管线，F3-03 契约）
    pub fn draw_bonds<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>, bonds: &'a GpuBondBuffer) {
        if bonds.bond_count == 0 {
            return;
        }
        match self.config.representation {
            RepresentationMode::Line => {
                if let Some(ref buf) = bonds.line_buffer {
                    let vcount =
                        (buf.size() / std::mem::size_of::<crate::bonds::LineVertex>() as u64)
                            as u32;
                    if vcount > 0 {
                        pass.set_pipeline(&self.line_pipeline.pipeline);
                        pass.set_bind_group(0, &self.camera_bind_group, &[]);
                        pass.set_vertex_buffer(0, buf.slice(..));
                        pass.draw(0..vcount, 0..1);
                    }
                }
            }
            RepresentationMode::BallStick => {
                if let Some(ref buf) = bonds.cylinder_buffer {
                    let count =
                        (buf.size() / std::mem::size_of::<crate::bonds::BondInstance>() as u64)
                            as u32;
                    if count > 0 {
                        pass.set_pipeline(&self.cylinder_pipeline.pipeline);
                        pass.set_bind_group(0, &self.camera_bind_group, &[]);
                        pass.set_vertex_buffer(0, buf.slice(..));
                        pass.draw(0..6, 0..count);
                    }
                }
            }
            _ => {}
        }
    }

    /// 统一分子场景绘制（综合原子、键与表示法调度并统计）
    pub fn draw_scene<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        scene: &'a GpuScene,
        bonds: Option<&'a GpuBondBuffer>,
    ) -> DrawStats {
        let mut draw_calls = 0u32;
        let mut vertices_drawn = 0u64;
        let bond_count = bonds.map(|b| b.bond_count).unwrap_or(0);
        let has_ambiguous = bonds.map(|b| b.has_ambiguous_bonds).unwrap_or(false);

        if self.config.multi_layer_baked {
            if scene.atom_count > 0 {
                self.draw_atoms(pass, scene);
                draw_calls += 1;
                vertices_drawn += (scene.atom_count as u64) * 6;
            }
            if let Some(b) = bonds {
                if let Some(ref cyl) = b.cylinder_buffer {
                    let count =
                        (cyl.size() / std::mem::size_of::<crate::bonds::BondInstance>() as u64)
                            as u32;
                    if count > 0 {
                        pass.set_pipeline(&self.cylinder_pipeline.pipeline);
                        pass.set_bind_group(0, &self.camera_bind_group, &[]);
                        pass.set_vertex_buffer(0, cyl.slice(..));
                        pass.draw(0..6, 0..count);
                        draw_calls += 1;
                        vertices_drawn += (count as u64) * 6;
                    }
                }
                if let Some(ref line) = b.line_buffer {
                    let vcount =
                        (line.size() / std::mem::size_of::<crate::bonds::LineVertex>() as u64)
                            as u32;
                    if vcount > 0 {
                        pass.set_pipeline(&self.line_pipeline.pipeline);
                        pass.set_bind_group(0, &self.camera_bind_group, &[]);
                        pass.set_vertex_buffer(0, line.slice(..));
                        pass.draw(0..vcount, 0..1);
                        draw_calls += 1;
                        vertices_drawn += vcount as u64;
                    }
                }
            }
            if let Some(m) = &self.cartoon_mesh
                && !m.is_empty()
            {
                crate::cartoon::draw_cartoon(
                    &self.cartoon_pipeline,
                    pass,
                    m,
                    &self.camera_bind_group,
                );
                draw_calls += 1;
                vertices_drawn += m.index_count as u64;
            }
            return DrawStats {
                mode: self.config.representation,
                atom_count: scene.atom_count,
                bond_count,
                draw_calls,
                vertices_drawn,
                has_ambiguous_bonds: has_ambiguous,
            };
        }

        match self.config.representation {
            RepresentationMode::Points => {
                if scene.atom_count > 0 {
                    self.draw_points(pass, scene);
                    draw_calls += 1;
                    vertices_drawn += (scene.atom_count as u64) * 6;
                }
            }
            RepresentationMode::Vdw => {
                if scene.atom_count > 0 {
                    self.draw_atoms(pass, scene);
                    draw_calls += 1;
                    vertices_drawn += (scene.atom_count as u64) * 6;
                }
            }
            RepresentationMode::Line => {
                if let Some(b) = bonds
                    && b.bond_count > 0
                {
                    self.draw_bonds(pass, b);
                    draw_calls += 1;
                    vertices_drawn += (b.bond_count as u64) * 2;
                }
            }
            RepresentationMode::BallStick => {
                if scene.atom_count > 0 {
                    self.draw_atoms(pass, scene);
                    draw_calls += 1;
                    vertices_drawn += (scene.atom_count as u64) * 6;
                }
                if let Some(b) = bonds
                    && b.bond_count > 0
                {
                    self.draw_bonds(pass, b);
                    draw_calls += 1;
                    vertices_drawn += (b.bond_count as u64) * 6;
                }
            }
            RepresentationMode::Cartoon => {
                if let Some(m) = &self.cartoon_mesh
                    && !m.is_empty()
                {
                    crate::cartoon::draw_cartoon(
                        &self.cartoon_pipeline,
                        pass,
                        m,
                        &self.camera_bind_group,
                    );
                    draw_calls += 1;
                    vertices_drawn += m.index_count as u64;
                }
            }
        }

        DrawStats {
            mode: self.config.representation,
            atom_count: scene.atom_count,
            bond_count,
            draw_calls,
            vertices_drawn,
            has_ambiguous_bonds: has_ambiguous,
        }
    }

    /// 渲染完整 3D 分子帧（清屏、绘制原子实例，返回 FrameContext 供后续叠加 UI pass）
    pub fn render_frame(
        &mut self,
        ctx: &mut RenderContext,
        scene: Option<&GpuScene>,
    ) -> Result<Option<FrameContext>, RenderError> {
        self.render_frame_with_bonds(ctx, scene, None)
    }

    /// 渲染完整 3D 分子帧（含原子与化学键，按当前 RepresentationMode 调度绘制）
    pub fn render_frame_with_bonds(
        &mut self,
        ctx: &mut RenderContext,
        scene: Option<&GpuScene>,
        bonds: Option<&GpuBondBuffer>,
    ) -> Result<Option<FrameContext>, RenderError> {
        self.render_frame_full(ctx, scene, bonds, None)
    }

    /// 渲染完整 3D 分子帧（含原子、化学键与可选晶胞 3D 线框）
    pub fn render_frame_full(
        &mut self,
        ctx: &mut RenderContext,
        scene: Option<&GpuScene>,
        bonds: Option<&GpuBondBuffer>,
        unit_cell_box: Option<&GpuBondBuffer>,
    ) -> Result<Option<FrameContext>, RenderError> {
        self.render_frame_complete(ctx, scene, bonds, unit_cell_box, None)
    }

    /// 渲染完整 3D 分子帧（含原子、多重键、晶胞基矢、半透明 GPU 体数据等值面与可选实时 SSAO 环境光遮蔽）
    pub fn render_frame_complete(
        &mut self,
        ctx: &mut RenderContext,
        scene: Option<&GpuScene>,
        bonds: Option<&GpuBondBuffer>,
        unit_cell_box: Option<&GpuBondBuffer>,
        volume_mesh: Option<&crate::volume::GpuVolumeMesh>,
    ) -> Result<Option<FrameContext>, RenderError> {
        let Some(mut frame) = self.begin_frame(ctx)? else {
            return Ok(None);
        };
        self.sync_camera_uniforms(&ctx.queue);
        let mut draw_stats = DrawStats::default();
        let surf_w = self.viewport_size.0.max(1);
        let surf_h = self.viewport_size.1.max(1);

        let vp_opt = self.viewport_rect.map(|[vx, vy, vw, vh]| {
            let sw = surf_w as f32;
            let sh = surf_h as f32;
            let x = vx.clamp(0.0, (sw - 1.0).max(0.0));
            let y = vy.clamp(0.0, (sh - 1.0).max(0.0));
            let w = vw.clamp(1.0, (sw - x).max(1.0));
            let h = vh.clamp(1.0, (sh - y).max(1.0));
            (x, y, w, h)
        });

        if volume_mesh.is_some_and(|vm| vm.index_count > 0) {
            let need_wboit = match &self.wboit_targets {
                Some(wt) => wt.width != surf_w || wt.height != surf_h,
                None => true,
            };
            if need_wboit {
                self.wboit_targets = Some(
                    self.volume_pipeline
                        .create_wboit_targets(&ctx.device, surf_w, surf_h),
                );
            }
        }

        if self.ssao_enabled && scene.is_some() {
            // 1. 先将不透明分子骨架（含球棍 + Cartoon 图层）渲染到 SSAO 中间颜色+真实深度缓冲
            let need_new = match &self.ssao_targets {
                Some(t) => t.width != surf_w || t.height != surf_h,
                None => true,
            };
            if need_new {
                self.ssao_targets = Some(crate::post::SsaoIntermediateTargets::new(
                    &ctx.device,
                    self.ssao_color_format,
                    surf_w,
                    surf_h,
                ));
            }
            if let Some(t) = &self.ssao_targets {
                {
                    let mut pass = frame
                        .encoder
                        .begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("MolNova SSAO Scene Pass"),
                            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                view: &t.scene_color_view,
                                depth_slice: None,
                                resolve_target: None,
                                ops: wgpu::Operations {
                                    load: wgpu::LoadOp::Clear(self.config.clear_color),
                                    store: wgpu::StoreOp::Store,
                                },
                            })],
                            depth_stencil_attachment: Some(
                                wgpu::RenderPassDepthStencilAttachment {
                                    view: &t.depth.view,
                                    depth_ops: Some(wgpu::Operations {
                                        load: wgpu::LoadOp::Clear(1.0),
                                        store: wgpu::StoreOp::Store,
                                    }),
                                    stencil_ops: None,
                                },
                            ),
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                    if let Some((x, y, w, h)) = vp_opt {
                        pass.set_viewport(x, y, w, h, 0.0, 1.0);
                        pass.set_scissor_rect(x as u32, y as u32, w as u32, h as u32);
                    }
                    if let Some(sc) = scene {
                        draw_stats = self.draw_scene(&mut pass, sc, bonds);
                    }
                }

                // 2. 执行 16 采样屏幕空间环境光遮蔽后处理（仅针对不透明分子深度）并输出到 Swapchain
                crate::post::apply_ssao(
                    &self.ssao_pass,
                    &ctx.device,
                    &ctx.queue,
                    &mut frame.encoder,
                    &t.scene_color_view,
                    &t.depth.view,
                    &frame.view,
                    &self.camera,
                    surf_w,
                    surf_h,
                    true,
                );

                // 3. Post-SSAO: 叠加晶胞线框
                if let Some(cell) = unit_cell_box
                    && let Some(ref line_buf) = cell.line_buffer
                    && cell.bond_count > 0
                {
                    let mut overlay =
                        frame
                            .encoder
                            .begin_render_pass(&wgpu::RenderPassDescriptor {
                                label: Some("MolNova Post-SSAO Cell Pass"),
                                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                    view: &frame.view,
                                    depth_slice: None,
                                    resolve_target: None,
                                    ops: wgpu::Operations {
                                        load: wgpu::LoadOp::Load,
                                        store: wgpu::StoreOp::Store,
                                    },
                                })],
                                depth_stencil_attachment: Some(
                                    wgpu::RenderPassDepthStencilAttachment {
                                        view: &t.depth.view,
                                        depth_ops: Some(wgpu::Operations {
                                            load: wgpu::LoadOp::Load,
                                            store: wgpu::StoreOp::Store,
                                        }),
                                        stencil_ops: None,
                                    },
                                ),
                                timestamp_writes: None,
                                occlusion_query_set: None,
                                multiview_mask: None,
                            });
                    if let Some((x, y, w, h)) = vp_opt {
                        overlay.set_viewport(x, y, w, h, 0.0, 1.0);
                        overlay.set_scissor_rect(x as u32, y as u32, w as u32, h as u32);
                    }
                    overlay.set_pipeline(&self.line_pipeline.pipeline);
                    overlay.set_bind_group(0, &self.camera_bind_group, &[]);
                    overlay.set_vertex_buffer(0, line_buf.slice(..));
                    overlay.draw(0..(cell.bond_count * 2), 0..1);
                }

                // 4. Post-SSAO WBOIT: 无序半透明叠加双瓣轨道 / 多层 ESP & RDG 等值面
                if let (Some(vm), Some(wt)) = (volume_mesh, &self.wboit_targets)
                    && vm.index_count > 0
                {
                    self.volume_pipeline.render_mesh_wboit(
                        &mut frame.encoder,
                        wt,
                        &frame.view,
                        &t.depth.view,
                        &self.camera_bind_group,
                        vm,
                        vp_opt,
                    );
                }
            }
        } else {
            {
                let mut pass = frame
                    .encoder
                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("MolNova Scene Frame Pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &frame.view,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(self.config.clear_color),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &self.depth.view,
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

                if let Some((x, y, w, h)) = vp_opt {
                    pass.set_viewport(x, y, w, h, 0.0, 1.0);
                    pass.set_scissor_rect(x as u32, y as u32, w as u32, h as u32);
                }

                if let Some(sc) = scene {
                    draw_stats = self.draw_scene(&mut pass, sc, bonds);
                }
                if let Some(cell) = unit_cell_box
                    && let Some(ref line_buf) = cell.line_buffer
                    && cell.bond_count > 0
                {
                    pass.set_pipeline(&self.line_pipeline.pipeline);
                    pass.set_bind_group(0, &self.camera_bind_group, &[]);
                    pass.set_vertex_buffer(0, line_buf.slice(..));
                    pass.draw(0..(cell.bond_count * 2), 0..1);
                }
            }
            if let (Some(vm), Some(wt)) = (volume_mesh, &self.wboit_targets)
                && vm.index_count > 0
            {
                self.volume_pipeline.render_mesh_wboit(
                    &mut frame.encoder,
                    wt,
                    &frame.view,
                    &self.depth.view,
                    &self.camera_bind_group,
                    vm,
                    vp_opt,
                );
            }
        }
        self.last_draw_stats = draw_stats;
        Ok(Some(frame))
    }

    /// 离屏高清出版级渲染（支持透明背景 Alpha=0、晶胞线框、半透明 ESP/轨道等值面与 SSAO）
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_offscreen_complete(
        &mut self,
        ctx: &RenderContext,
        scene: &GpuScene,
        bonds: Option<&GpuBondBuffer>,
        unit_cell_box: Option<&GpuBondBuffer>,
        volume_mesh: Option<&crate::volume::GpuVolumeMesh>,
        size: (u32, u32),
        transparent_bg: bool,
        save_png: Option<&Path>,
    ) -> Result<wgpu::Texture, RenderError> {
        self.render_scene_offscreen_complete_with_dpi(
            ctx,
            scene,
            bonds,
            unit_cell_box,
            volume_mesh,
            size,
            transparent_bg,
            None,
            save_png,
        )
    }

    /// 离屏高清出版级渲染并返回 2×2 SSAA 线性预乘抗锯齿后的直通 sRGB RGBA8 缓冲区
    /// （严格顺序：不透明几何 -> SSAO 深度环境光遮蔽 -> Post-SSAO 晶胞线框 -> Post-SSAO WBOIT 多层半透明等值面）
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_offscreen_rgba8_with_dpi(
        &mut self,
        ctx: &RenderContext,
        scene: &GpuScene,
        bonds: Option<&GpuBondBuffer>,
        unit_cell_box: Option<&GpuBondBuffer>,
        volume_mesh: Option<&crate::volume::GpuVolumeMesh>,
        size: (u32, u32),
        transparent_bg: bool,
        dpi: Option<u32>,
        save_png: Option<&Path>,
    ) -> Result<Vec<u8>, RenderError> {
        let w = size.0.max(1);
        let h = size.1.max(1);
        let max_dim = ctx.device.limits().max_texture_dimension_2d;
        let ssaa = if w.saturating_mul(2) <= max_dim && h.saturating_mul(2) <= max_dim {
            2u32
        } else {
            1u32
        };
        let rw = w * ssaa;
        let rh = h * ssaa;

        let off_depth = DepthTarget::new(&ctx.device, rw, rh);
        self.camera.aspect = w as f32 / h as f32;
        self.sync_camera_uniforms(&ctx.queue);

        let create_color_target = |label: &'static str| -> wgpu::Texture {
            ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: rw,
                    height: rh,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.ssao_color_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };

        let opaque_tex = create_color_target("SceneRenderer Offscreen Opaque 2x");
        let opaque_view = opaque_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let clear = if transparent_bg {
            wgpu::Color::TRANSPARENT
        } else {
            self.config.clear_color
        };

        // Pass 1: Opaque geometry ONLY (atoms + bonds + cartoon backbone) into opaque_tex & off_depth
        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("SceneRenderer Offscreen Complete Encoder"),
            });
        let stats = {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("SceneRenderer Offscreen Opaque Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &opaque_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &off_depth.view,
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
            self.draw_scene(&mut pass, scene, bonds)
        };
        self.last_draw_stats = stats;

        // Pass 2: Optional SSAO strictly on opaque geometry depth (never polluted by outer ESP/orbital shells)
        let active_tex = if self.ssao_enabled && (scene.atom_count > 0 || self.cartoon_mesh.as_ref().is_some_and(|m| !m.is_empty())) {
            let ssao_tex = create_color_target("SceneRenderer Offscreen SSAO 2x");
            let ssao_view = ssao_tex.create_view(&wgpu::TextureViewDescriptor::default());
            crate::post::apply_ssao(
                &self.ssao_pass,
                &ctx.device,
                &ctx.queue,
                &mut encoder,
                &opaque_view,
                &off_depth.view,
                &ssao_view,
                &self.camera,
                rw,
                rh,
                true,
            );
            ssao_tex
        } else {
            opaque_tex
        };
        let active_view = active_tex.create_view(&wgpu::TextureViewDescriptor::default());

        // Pass 3: Post-SSAO Unit Cell wireframe lines
        if let Some(cell) = unit_cell_box
            && let Some(ref line_buf) = cell.line_buffer
            && cell.bond_count > 0
        {
            let mut cell_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("SceneRenderer Offscreen Post-SSAO Cell Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &active_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &off_depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            cell_pass.set_pipeline(&self.line_pipeline.pipeline);
            cell_pass.set_bind_group(0, &self.camera_bind_group, &[]);
            cell_pass.set_vertex_buffer(0, line_buf.slice(..));
            cell_pass.draw(0..(cell.bond_count * 2), 0..1);
        }

        // Pass 4: Post-SSAO WBOIT translucent volumetric surfaces (ESP / Dual-Lobe Orbitals / RDG)
        let _wboit_keepalive = if let Some(vm) = volume_mesh
            && vm.index_count > 0
        {
            let wt = self
                .volume_pipeline
                .create_wboit_targets(&ctx.device, rw, rh);
            self.volume_pipeline.render_mesh_wboit(
                &mut encoder,
                &wt,
                &active_view,
                &off_depth.view,
                &self.camera_bind_group,
                vm,
                None,
            );
            Some(wt)
        } else {
            None
        };

        ctx.queue.submit(Some(encoder.finish()));

        let raw_hi =
            crate::screenshot::read_texture_rgba8(&ctx.device, &ctx.queue, &active_tex, rw, rh)?;
        let final_rgba = if ssaa == 2 {
            crate::screenshot::downsample_2x_rgba8_to_straight_srgb(&raw_hi, w, h, transparent_bg)
        } else {
            let mut buf = raw_hi;
            if transparent_bg {
                crate::screenshot::unpremultiply_straight_srgb_rgba8_in_place(&mut buf);
            }
            buf
        };

        if let Some(path) = save_png {
            crate::screenshot::encode_rgba8_png_with_dpi(&final_rgba, w, h, dpi, path)?;
        }
        Ok(final_rgba)
    }

    /// 离屏高清出版级渲染（支持透明底 Post-SSAO Alpha 透传、2×2 SSAA、WBOIT 与 PNG `pHYs` DPI 物理元数据）
    #[allow(clippy::too_many_arguments)]
    pub fn render_scene_offscreen_complete_with_dpi(
        &mut self,
        ctx: &RenderContext,
        scene: &GpuScene,
        bonds: Option<&GpuBondBuffer>,
        unit_cell_box: Option<&GpuBondBuffer>,
        volume_mesh: Option<&crate::volume::GpuVolumeMesh>,
        size: (u32, u32),
        transparent_bg: bool,
        dpi: Option<u32>,
        save_png: Option<&Path>,
    ) -> Result<wgpu::Texture, RenderError> {
        let w = size.0.max(1);
        let h = size.1.max(1);
        if self.depth.width != w || self.depth.height != h {
            self.depth = DepthTarget::new(&ctx.device, w, h);
        }
        let final_rgba = self.render_scene_offscreen_rgba8_with_dpi(
            ctx,
            scene,
            bonds,
            unit_cell_box,
            volume_mesh,
            (w, h),
            transparent_bg,
            dpi,
            save_png,
        )?;
        let out_extent = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let out_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("SceneRenderer Offscreen Resolved 1x"),
            size: out_extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.ssao_color_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        ctx.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &out_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &final_rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: Some(h),
            },
            out_extent,
        );
        Ok(out_tex)
    }

    /// 离屏渲染 GpuScene，支持可选输出 PNG 截图
    pub fn render_scene_offscreen(
        &mut self,
        ctx: &RenderContext,
        scene: &GpuScene,
        size: (u32, u32),
        save_png: Option<&Path>,
    ) -> Result<wgpu::Texture, RenderError> {
        self.render_scene_offscreen_with_bonds(ctx, scene, None, size, save_png)
    }

    /// 离屏渲染 GpuScene 及可选 GpuBondBuffer，支持根据当前表示法渲染点/VDW/线条/球棍
    pub fn render_scene_offscreen_with_bonds(
        &mut self,
        ctx: &RenderContext,
        scene: &GpuScene,
        bonds: Option<&GpuBondBuffer>,
        size: (u32, u32),
        save_png: Option<&Path>,
    ) -> Result<wgpu::Texture, RenderError> {
        let (width, height) = size;
        let w = width.max(1);
        let h = height.max(1);
        if self.depth.width != w || self.depth.height != h {
            self.depth = DepthTarget::new(&ctx.device, w, h);
            self.viewport_size = (w, h);
        }
        self.camera.aspect = w as f32 / h as f32;
        self.sync_camera_uniforms(&ctx.queue);

        let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("SceneRenderer Offscreen Color"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = ctx
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("SceneRenderer Offscreen Encoder"),
            });

        let stats = {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("SceneRenderer Offscreen Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.config.clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth.view,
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

            self.draw_scene(&mut pass, scene, bonds)
        };
        self.last_draw_stats = stats;

        ctx.queue.submit(Some(encoder.finish()));
        self.frames_rendered += 1;

        if self.ssao_enabled {
            let ssao_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("SceneRenderer Offscreen SSAO Target"),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let ssao_view = ssao_tex.create_view(&wgpu::TextureViewDescriptor::default());

            let mut ssao_encoder =
                ctx.device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("SceneRenderer SSAO Encoder"),
                    });

            crate::post::apply_ssao(
                &self.ssao_pass,
                &ctx.device,
                &ctx.queue,
                &mut ssao_encoder,
                &color_view,
                &self.depth.view,
                &ssao_view,
                &self.camera,
                w,
                h,
                true,
            );

            ctx.queue.submit(Some(ssao_encoder.finish()));

            if let Some(path) = save_png {
                save_texture_rgba8_png(&ctx.device, &ctx.queue, &ssao_tex, w, h, path)?;
            }

            return Ok(ssao_tex);
        }

        if let Some(path) = save_png {
            save_texture_rgba8_png(&ctx.device, &ctx.queue, &color_tex, w, h, path)?;
        }

        Ok(color_tex)
    }

    /// 调整视口与深度附件尺寸；0x0 最小化安全跳过，恢复非零后同步重建深度纹理
    pub fn resize(&mut self, ctx: &mut RenderContext, width: u32, height: u32) {
        ctx.resize(width, height);
        if width == 0 || height == 0 {
            return;
        }
        self.viewport_size = (width, height);
        if self.depth.width != width || self.depth.height != height {
            self.depth = DepthTarget::new(&ctx.device, width, height);
        }
        self.camera.aspect = width as f32 / height as f32;
    }

    /// 获取当前 Surface 帧并创建 CommandEncoder；处理 Lost/Outdated/Timeout 恢复
    pub fn begin_frame(
        &mut self,
        ctx: &mut RenderContext,
    ) -> Result<Option<FrameContext>, RenderError> {
        if ctx.is_minimized {
            return Ok(None);
        }
        let Some(surface) = &ctx.surface else {
            return Err(RenderError::Surface(
                "begin_frame called on headless RenderContext".to_string(),
            ));
        };

        match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(output) => {
                let view = output
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                let encoder = ctx
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("MolNova Frame Encoder"),
                    });
                Ok(Some(FrameContext {
                    output,
                    view,
                    encoder,
                }))
            }
            wgpu::CurrentSurfaceTexture::Suboptimal(output) => {
                ctx.reconfigure_surface();
                let view = output
                    .texture
                    .create_view(&wgpu::TextureViewDescriptor::default());
                let encoder = ctx
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("MolNova Frame Encoder"),
                    });
                Ok(Some(FrameContext {
                    output,
                    view,
                    encoder,
                }))
            }
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Outdated => {
                ctx.reconfigure_surface();
                Ok(None)
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                Ok(None)
            }
            wgpu::CurrentSurfaceTexture::Validation => Err(RenderError::Surface(
                "Surface validation error during acquire".to_string(),
            )),
        }
    }

    /// 提交清屏与深度清理帧并 present
    pub fn render_clear_frame(&mut self, ctx: &mut RenderContext) -> Result<bool, RenderError> {
        let Some(mut frame) = self.begin_frame(ctx)? else {
            return Ok(false);
        };
        {
            let _pass = frame
                .encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("MolNova Clear Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &frame.view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(self.config.clear_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth.view,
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
        }
        ctx.queue.submit(Some(frame.encoder.finish()));
        ctx.queue.present(frame.output);
        self.frames_rendered += 1;
        Ok(true)
    }

    /// 离屏清屏 + 深度附件渲染（用于自动化 60 帧稳定性验证与 PNG 截图）
    pub fn render_offscreen_clear(
        &mut self,
        ctx: &RenderContext,
        width: u32,
        height: u32,
        frames: u32,
        save_png: Option<&Path>,
    ) -> Result<(), RenderError> {
        let w = width.max(1);
        let h = height.max(1);
        if self.depth.width != w || self.depth.height != h {
            self.depth = DepthTarget::new(&ctx.device, w, h);
            self.viewport_size = (w, h);
        }
        let color_tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("MolNova Offscreen Color"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());

        for _ in 0..frames {
            let mut encoder = ctx
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("MolNova Offscreen Clear Encoder"),
                });
            {
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("MolNova Offscreen Clear Pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(self.config.clear_color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth.view,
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
            }
            ctx.queue.submit(Some(encoder.finish()));
            self.frames_rendered += 1;
        }

        if let Some(path) = save_png {
            save_texture_rgba8_png(&ctx.device, &ctx.queue, &color_tex, w, h, path)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_f2_02_depth_target_resize_and_60_frames() {
        let Ok(mut ctx) = RenderContext::probe_headless() else {
            return;
        };
        let mut renderer = SceneRenderer::new(&ctx);
        assert_eq!(renderer.depth.width, 1280);
        assert_eq!(renderer.depth.height, 720);

        // 连续 resize 与最小化 0x0 再恢复，深度纹理尺寸必须严格同步
        renderer.resize(&mut ctx, 0, 0);
        assert!(ctx.is_minimized);
        assert_eq!(renderer.depth.width, 1280);

        renderer.resize(&mut ctx, 1024, 640);
        assert!(!ctx.is_minimized);
        assert_eq!(renderer.depth.width, 1024);
        assert_eq!(renderer.depth.height, 640);
        assert_eq!(renderer.viewport_size, (1024, 640));

        // 真实渲染 60 帧无 validation error 并导出 PNG
        let out_png = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("target")
            .join("f2_02_scene.png");
        renderer
            .render_offscreen_clear(&ctx, 1024, 640, 60, Some(&out_png))
            .unwrap();
        assert_eq!(renderer.frames_rendered, 60);
        assert!(out_png.is_file());
    }
}
