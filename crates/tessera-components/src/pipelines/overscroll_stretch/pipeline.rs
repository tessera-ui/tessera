use encase::ShaderType;
use glam::{Vec2, Vec4};
use tessera_ui::{
    render::{DrawContext, DrawablePipeline},
    wgpu,
};

use crate::pipelines::{
    instanced::write_storage_instances, overscroll_stretch::OverscrollStretchCommand,
};

#[derive(ShaderType, Clone, PartialEq, Copy, Debug, Default)]
struct StretchUniforms {
    rect_uv_bounds: Vec4,
    scene_uv: Vec4,
    scene_size_px: Vec2,
    stretch: Vec2,
    params: Vec4,
}

pub(crate) struct OverscrollStretchPipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    staging: Vec<u8>,
}

impl OverscrollStretchPipeline {
    pub fn new(
        gpu: &wgpu::Device,
        pipeline_cache: Option<&wgpu::PipelineCache>,
        config: &wgpu::SurfaceConfiguration,
        sample_count: u32,
    ) -> Self {
        let shader = gpu.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Overscroll Stretch Shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("stretch.wgsl").into()),
        });
        let sampler = gpu.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let bind_group_layout = gpu.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
            label: Some("overscroll_stretch_bind_group_layout"),
        });
        let pipeline_layout = gpu.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Overscroll Stretch Pipeline Layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = gpu.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Overscroll Stretch Render Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: tessera_ui::render::ui_stencil_state(),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: pipeline_cache,
        });
        Self {
            pipeline,
            bind_group_layout,
            sampler,
            staging: Vec::new(),
        }
    }
}

impl DrawablePipeline<OverscrollStretchCommand> for OverscrollStretchPipeline {
    fn draw(&mut self, context: &mut DrawContext<OverscrollStretchCommand>) {
        if context.commands.is_empty() {
            return;
        }
        write_storage_instances(
            &mut self.staging,
            context
                .commands
                .iter()
                .map(|(command, geometry)| stretch_uniforms(command, *geometry, &*context)),
        );
        let buffer = context
            .graphics
            .frame_buffer(wgpu::BufferUsages::STORAGE, &self.staging);
        let bind_group = context
            .graphics
            .cached_bind_group(&wgpu::BindGroupDescriptor {
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(context.scene_texture_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
                label: Some("overscroll_stretch_bind_group"),
            });
        context.render_pass.set_pipeline(&self.pipeline);
        context.render_pass.set_bind_group(0, &bind_group, &[]);
        context
            .render_pass
            .draw(0..6, 0..context.commands.len() as u32);
    }
}

fn stretch_uniforms(
    command: &OverscrollStretchCommand,
    geometry: tessera_ui::render::DrawGeometry,
    context: &DrawContext<OverscrollStretchCommand>,
) -> StretchUniforms {
    let start_pos = geometry.window_origin();
    let [world_width, world_height] = geometry.window_size();
    let screen_w = context.target_size.width.to_f32().max(1.0);
    let screen_h = context.target_size.height.to_f32().max(1.0);

    let scene = context.scene_rect;
    let texture = context.scene_texture_view.texture();
    let (texture_w, texture_h) = (
        (texture.width() as f32).max(1.0),
        (texture.height() as f32).max(1.0),
    );
    let scene_uv = Vec4::new(
        screen_w / texture_w,
        screen_h / texture_h,
        -scene.x.to_f32() / texture_w,
        -scene.y.to_f32() / texture_h,
    );

    StretchUniforms {
        rect_uv_bounds: Vec4::new(
            start_pos.x / screen_w,
            start_pos.y / screen_h,
            (start_pos.x + world_width) / screen_w,
            (start_pos.y + world_height) / screen_h,
        ),
        scene_uv,
        scene_size_px: Vec2::new(scene.width.to_f32(), scene.height.to_f32()),
        stretch: Vec2::new(
            command.stretch_x.clamp(-0.25, 0.25),
            command.stretch_y.clamp(-0.25, 0.25),
        ),
        params: Vec4::new(command.opacity.clamp(0.0, 1.0), 0.0, 0.0, 0.0),
    }
}
