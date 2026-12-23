use std::sync::Arc;

use encase::ShaderType;
use glam::{Vec2, Vec4};
use tessera_ui::{
    PxSize,
    render::{DrawContext, DrawablePipeline},
    wgpu::{self, include_wgsl},
};

use crate::pipelines::{
    SharedQuad,
    instanced::{QUAD_VERTICES, QuadPipeline, write_storage_instances},
};

use super::command::SimpleRectCommand;

#[derive(ShaderType, Clone, Copy, Debug, PartialEq)]
struct RectUniform {
    position: Vec4,
    color: Vec4,
    screen_size: Vec2,
}

/// Render pipeline for drawing batches of simple rectangles.
pub struct SimpleRectPipeline {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    quad_vertex_buffer: Arc<wgpu::Buffer>,
    quad_index_buffer: Arc<wgpu::Buffer>,
    staging: Vec<u8>,
}

impl SimpleRectPipeline {
    /// Creates the rectangle pipeline with the provided surface configuration.
    pub fn new(
        gpu: &wgpu::Device,
        config: &wgpu::SurfaceConfiguration,
        pipeline_cache: Option<&wgpu::PipelineCache>,
        sample_count: u32,
    ) -> Self {
        let bind_group_layout = gpu.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
            label: Some("simple_rect_bind_group_layout"),
        });

        let pipeline = QuadPipeline {
            label: "Simple Rect Pipeline",
            layout_label: "Simple Rect Pipeline Layout",
            format: config.format,
            sample_count,
            cache: pipeline_cache,
        }
        .create(
            gpu,
            &[Some(&bind_group_layout)],
            include_wgsl!("simple_rect.wgsl"),
            Some(wgpu::Face::Back),
            QUAD_VERTICES,
        );

        let shared_quad = SharedQuad::get(gpu);

        Self {
            pipeline,
            bind_group_layout,
            quad_vertex_buffer: Arc::clone(shared_quad.vertex()),
            quad_index_buffer: Arc::clone(shared_quad.index()),
            staging: Vec::new(),
        }
    }
}

fn build_instance(
    command: &SimpleRectCommand,
    geometry: tessera_ui::render::DrawGeometry,
    target_size: PxSize,
) -> RectUniform {
    let position = geometry.window_origin();
    let [width, height] = geometry.window_size();
    RectUniform {
        position: Vec4::new(position.x, position.y, width, height),
        color: Vec4::from_array(command.color.to_array()),
        screen_size: Vec2::new(target_size.width.to_f32(), target_size.height.to_f32()),
    }
}

impl DrawablePipeline<SimpleRectCommand> for SimpleRectPipeline {
    fn draw(&mut self, context: &mut DrawContext<SimpleRectCommand>) {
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

        let buffer = context
            .graphics
            .frame_buffer(wgpu::BufferUsages::STORAGE, &self.staging);

        let bind_group = context
            .graphics
            .cached_bind_group(&wgpu::BindGroupDescriptor {
                layout: &self.bind_group_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.binding(),
                }],
                label: Some("simple_rect_bind_group"),
            });

        context.render_pass.set_pipeline(&self.pipeline);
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
