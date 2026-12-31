use std::sync::Arc;

use encase::ShaderType;
use glam::{Vec2, Vec4};
use tessera_ui::{
    PxSize,
    render::{DrawBlendSpace, DrawContext, DrawablePipeline},
    wgpu::{self, include_wgsl},
};

use crate::pipelines::{
    SharedQuad,
    instanced::{QUAD_VERTICES, storage_layout, write_storage_instances},
};

use super::command::{ProgressArcCap, ProgressArcCommand};

#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
struct ArcUniform {
    position: Vec4,
    color: Vec4,
    screen_size: Vec2,
    stroke_width: f32,
    start_angle_degrees: f32,
    sweep_angle_degrees: f32,
    cap: u32,
    _pad: u32,
}

/// Render pipeline for drawing circular arc strokes.
pub struct ProgressArcPipeline {
    pipeline: wgpu::RenderPipeline,
    pipeline_srgb: Option<wgpu::RenderPipeline>,
    bind_group_layout: wgpu::BindGroupLayout,
    quad_vertex_buffer: Arc<wgpu::Buffer>,
    quad_index_buffer: Arc<wgpu::Buffer>,
    staging: Vec<u8>,
}

impl ProgressArcPipeline {
    /// Creates the arc pipeline with the provided surface configuration.
    pub fn new(
        gpu: &wgpu::Device,
        config: &wgpu::SurfaceConfiguration,
        pipeline_cache: Option<&wgpu::PipelineCache>,
        sample_count: u32,
    ) -> Self {
        let bind_group_layout = storage_layout(gpu, "progress_arc_bind_group_layout");
        let shader = gpu.create_shader_module(include_wgsl!("progress_arc.wgsl"));
        let layout = gpu.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Progress Arc Pipeline Layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = gpu.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Progress Arc Pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: QUAD_VERTICES,
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: tessera_ui::render::ui_stencil_state(),
            multisample: wgpu::MultisampleState {
                count: sample_count,
                ..Default::default()
            },
            multiview_mask: None,
            cache: pipeline_cache,
        });

        let shared_quad = SharedQuad::get(gpu);

        Self {
            pipeline,
            pipeline_srgb: None,
            bind_group_layout,
            quad_vertex_buffer: Arc::clone(shared_quad.vertex()),
            quad_index_buffer: Arc::clone(shared_quad.index()),
            staging: Vec::new(),
        }
    }

    pub(crate) fn with_srgb_blend(
        mut self,
        gpu: &wgpu::Device,
        srgb_blend_format: Option<wgpu::TextureFormat>,
        pipeline_cache: Option<&wgpu::PipelineCache>,
        sample_count: u32,
    ) -> Self {
        self.pipeline_srgb = srgb_blend_format.map(|format| {
            let shader = gpu.create_shader_module(include_wgsl!("progress_arc.wgsl"));
            let layout = gpu.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Progress Arc Pipeline Layout (sRGB)"),
                bind_group_layouts: &[Some(&self.bind_group_layout)],
                immediate_size: 0,
            });
            gpu.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Progress Arc Pipeline (sRGB)"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: QUAD_VERTICES,
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main_srgb"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: tessera_ui::render::ui_stencil_state(),
                multisample: wgpu::MultisampleState {
                    count: sample_count,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: pipeline_cache,
            })
        });
        self
    }
}

fn build_instance(
    command: &ProgressArcCommand,
    geometry: tessera_ui::render::DrawGeometry,
    target_size: PxSize,
) -> ArcUniform {
    let position = geometry.window_origin();
    let [width, height] = geometry.window_size();
    let scale = geometry.local_to_window.scale();
    ArcUniform {
        position: Vec4::new(position.x, position.y, width, height),
        color: Vec4::from_array(command.color.to_array()),
        screen_size: Vec2::new(target_size.width.to_f32(), target_size.height.to_f32()),
        stroke_width: command.stroke_width_px * scale,
        start_angle_degrees: command.start_angle_degrees,
        sweep_angle_degrees: command.sweep_angle_degrees,
        cap: match command.cap {
            ProgressArcCap::Round => 1,
            ProgressArcCap::Butt => 0,
        },
        _pad: 0,
    }
}

impl DrawablePipeline<ProgressArcCommand> for ProgressArcPipeline {
    fn draw(&mut self, context: &mut DrawContext<ProgressArcCommand>) {
        if context.commands.is_empty() {
            return;
        }

        let target_size = context.target_size;
        write_storage_instances(
            &mut self.staging,
            context
                .commands
                .iter()
                .map(|(command, geometry)| build_instance(command, *geometry, target_size)),
        );
        let uniform_buffer = context
            .graphics
            .frame_buffer(wgpu::BufferUsages::STORAGE, &self.staging);

        let bind_group = context
            .graphics
            .cached_bind_group(&wgpu::BindGroupDescriptor {
                layout: &self.bind_group_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buffer.binding(),
                }],
                label: Some("progress_arc_bind_group"),
            });

        let pipeline = if context.blend_space == DrawBlendSpace::Srgb {
            self.pipeline_srgb.as_ref().unwrap_or(&self.pipeline)
        } else {
            &self.pipeline
        };
        context.render_pass.set_pipeline(pipeline);
        context.render_pass.set_bind_group(0, &bind_group, &[]);
        context
            .render_pass
            .set_vertex_buffer(0, self.quad_vertex_buffer.slice(..));
        context
            .render_pass
            .set_index_buffer(self.quad_index_buffer.slice(..), wgpu::IndexFormat::Uint16);
        context
            .render_pass
            .draw_indexed(0..6, 0, 0..context.commands.len() as u32);
    }
}
