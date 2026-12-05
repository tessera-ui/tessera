use tessera_ui::{
    render::{DrawContext, DrawablePipeline, FrameContext},
    wgpu,
};

use crate::pipelines::instanced::QuadPipeline;

use super::command::PathStrokeCommand;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Instance {
    position: [f32; 4],
    bounds: [f32; 4],
    color: [f32; 4],
    screen: [f32; 4],
    geometry: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Segment {
    points: [f32; 4],
    caps: [f32; 4],
}

struct Buffer {
    buffer: tessera_ui::render::TrackedBuffer,
    bind_group: wgpu::BindGroup,
    capacity: usize,
    segments: tessera_ui::render::TrackedBuffer,
    segment_capacity: usize,
}

#[derive(Default)]
struct PathStrokeScratch {
    instances: Vec<Instance>,
    segments: Vec<Segment>,
    path: Vec<(glam::Vec2, glam::Vec2, Segment)>,
    bin_counts: Vec<u32>,
    bin_offsets: Vec<usize>,
}

impl PathStrokeScratch {
    fn clear(&mut self) {
        self.instances.clear();
        self.segments.clear();
    }

    fn push_command(
        &mut self,
        command: &PathStrokeCommand,
        size: tessera_ui::PxSize,
        position: tessera_ui::PxPosition,
        scale: f32,
        target_size: tessera_ui::PxSize,
    ) {
        if command.points.len() < 2 || command.stroke <= 0.0 {
            return;
        }
        let radius = command.stroke * 0.5;
        let padding = glam::Vec2::splat(radius + scale.recip());
        self.path.clear();
        let mut raw_low = glam::Vec2::splat(f32::INFINITY);
        let mut raw_high = glam::Vec2::splat(f32::NEG_INFINITY);
        for points in command.points.windows(2) {
            let a = points[0];
            let b = points[1];
            if a.distance_squared(b) > 1e-15 {
                raw_low = raw_low.min(a).min(b);
                raw_high = raw_high.max(a).max(b);
                self.path.push((
                    a,
                    b,
                    Segment {
                        points: [a.x, a.y, b.x, b.y],
                        caps: [0.0; 4],
                    },
                ));
            }
        }
        let Some(last) = self.path.last_mut() else {
            return;
        };
        if !command.round && !command.closed {
            last.2.caps[1] = 1.0;
            self.path[0].2.caps[0] = 1.0;
        }
        let low = (raw_low - padding).max(glam::Vec2::ZERO);
        let high =
            (raw_high + padding).min(glam::Vec2::new(size.width.to_f32(), size.height.to_f32()));
        if high.x <= low.x || high.y <= low.y {
            return;
        }
        // Disjoint tiles blend each path once, including translucent joins.
        // Counting-sort segments directly into `self.segments` to avoid per-tile
        // Vec allocations.
        const TILE: f32 = 8.0;
        let first = (low / TILE).floor().as_ivec2();
        let last = (high / TILE).ceil().as_ivec2();
        let columns = (last.x - first.x) as usize;
        let rows = (last.y - first.y) as usize;
        let tile_count = columns * rows;

        self.bin_counts.clear();
        self.bin_counts.resize(tile_count, 0);
        for (a, b, _) in &self.path {
            let start = ((a.min(*b) - padding).max(low) / TILE)
                .floor()
                .as_ivec2()
                .max(first);
            let end = ((a.max(*b) + padding).min(high) / TILE)
                .ceil()
                .as_ivec2()
                .min(last);
            for y in start.y..end.y {
                let row_offset = (y - first.y) as usize * columns;
                for x in start.x..end.x {
                    self.bin_counts[row_offset + (x - first.x) as usize] += 1;
                }
            }
        }

        self.bin_offsets.clear();
        self.bin_offsets.reserve(tile_count);
        let mut running = self.segments.len();
        let screen = [
            target_size.width.to_f32(),
            target_size.height.to_f32(),
            0.0,
            0.0,
        ];
        let color = command.color.to_array();
        for (index, &count) in self.bin_counts.iter().enumerate() {
            self.bin_offsets.push(running);
            if count == 0 {
                continue;
            }
            let x = first.x as f32 + (index % columns) as f32;
            let y = first.y as f32 + (index / columns) as f32;
            let start = glam::Vec2::new(x * TILE, y * TILE).max(low);
            let end = glam::Vec2::new((x + 1.0) * TILE, (y + 1.0) * TILE).min(high);
            self.instances.push(Instance {
                position: [position.x, position.y, radius, scale],
                bounds: [start.x, start.y, end.x, end.y],
                color,
                screen,
                geometry: [running as u32, count, 0, 0],
            });
            running += count as usize;
        }

        self.segments.resize(running, bytemuck::Zeroable::zeroed());
        for (a, b, segment) in &self.path {
            let start = ((a.min(*b) - padding).max(low) / TILE)
                .floor()
                .as_ivec2()
                .max(first);
            let end = ((a.max(*b) + padding).min(high) / TILE)
                .ceil()
                .as_ivec2()
                .min(last);
            for y in start.y..end.y {
                let row_offset = (y - first.y) as usize * columns;
                for x in start.x..end.x {
                    let slot = &mut self.bin_offsets[row_offset + (x - first.x) as usize];
                    self.segments[*slot] = *segment;
                    *slot += 1;
                }
            }
        }
    }
}

pub(crate) struct PathStrokePipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    buffers: Vec<Buffer>,
    cursor: usize,
    scratch: PathStrokeScratch,
}

impl PathStrokePipeline {
    pub(crate) fn new(
        device: &tessera_ui::render::GraphicsDevice,
        config: &wgpu::SurfaceConfiguration,
        cache: Option<&wgpu::PipelineCache>,
        sample_count: u32,
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Path Stroke Instances"),
            entries: &(0..2)
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                })
                .collect::<Vec<_>>(),
        });
        let pipeline = QuadPipeline {
            label: "Path Stroke Pipeline",
            layout_label: "Path Stroke Pipeline Layout",
            format: config.format,
            sample_count,
            cache,
        }
        .create(
            device,
            &[Some(&layout)],
            wgpu::include_wgsl!("path_stroke.wgsl"),
            None,
            &[],
        );
        Self {
            pipeline,
            layout,
            buffers: Vec::new(),
            cursor: 0,
            scratch: PathStrokeScratch::default(),
        }
    }

    fn ensure_buffer(
        &mut self,
        device: &tessera_ui::render::GraphicsDevice,
        count: usize,
        segment_count: usize,
    ) {
        if self.buffers.get(self.cursor).is_some_and(|buffer| {
            buffer.capacity >= count && buffer.segment_capacity >= segment_count
        }) {
            return;
        }
        let capacity = count
            .max(64)
            .max(
                self.buffers
                    .get(self.cursor)
                    .map_or(0, |buffer| buffer.capacity),
            )
            .next_power_of_two();
        let buffer = device.create_buffer(
            "path_stroke_instances",
            &wgpu::BufferDescriptor {
                label: Some("Path Stroke Instances"),
                size: (capacity * std::mem::size_of::<Instance>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );
        let segment_capacity = segment_count
            .max(1024)
            .max(
                self.buffers
                    .get(self.cursor)
                    .map_or(0, |buffer| buffer.segment_capacity),
            )
            .next_power_of_two();
        let segments = device.create_buffer(
            "path_stroke_instances",
            &wgpu::BufferDescriptor {
                label: Some("Path Stroke Segments"),
                size: (segment_capacity * std::mem::size_of::<Segment>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            },
        );
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Path Stroke Instances"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: segments.as_entire_binding(),
                },
            ],
        });

        let buffer = Buffer {
            buffer,
            bind_group,
            capacity,
            segments,
            segment_capacity,
        };
        if self.cursor < self.buffers.len() {
            self.buffers[self.cursor] = buffer;
        } else {
            self.buffers.push(buffer);
        }
    }
}

impl DrawablePipeline<PathStrokeCommand> for PathStrokePipeline {
    fn begin_frame(&mut self, _context: &FrameContext<'_>) {
        self.cursor = 0;
    }

    fn draw(&mut self, context: &mut DrawContext<'_, '_, '_, PathStrokeCommand>) {
        if context.commands.is_empty() {
            return;
        }
        self.scratch.clear();
        for (command, geometry) in context.commands {
            self.scratch.push_command(
                command,
                geometry.local_size,
                geometry.window_origin(),
                geometry.local_to_window.scale(),
                context.target_size,
            );
        }
        if self.scratch.instances.is_empty() {
            return;
        }
        let instance_count = self.scratch.instances.len();
        let segment_count = self.scratch.segments.len();
        self.ensure_buffer(context.graphics, instance_count, segment_count);
        let buffer = &self.buffers[self.cursor];
        context.graphics.write_buffer(
            &buffer.buffer,
            0,
            bytemuck::cast_slice(&self.scratch.instances),
        );
        context.graphics.write_buffer(
            &buffer.segments,
            0,
            bytemuck::cast_slice(&self.scratch.segments),
        );
        context.render_pass.set_pipeline(&self.pipeline);
        context
            .render_pass
            .set_bind_group(0, &buffer.bind_group, &[]);
        context.render_pass.draw(0..6, 0..instance_count as u32);
        self.cursor += 1;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tessera_ui::{Color, Px, PxPosition, PxSize};

    use super::{Instance, PathStrokeCommand, PathStrokeScratch, Segment};

    fn legacy_bin(
        command: &PathStrokeCommand,
        size: PxSize,
        position: PxPosition,
        scale: f32,
        target_size: PxSize,
    ) -> (Vec<Instance>, Vec<Segment>) {
        let mut instances = Vec::new();
        let mut segments = Vec::new();
        let radius = command.stroke * 0.5;
        let padding = glam::Vec2::splat(radius + scale.recip());
        let mut path: Vec<_> = command
            .points
            .windows(2)
            .filter_map(|points| {
                let a = points[0];
                let b = points[1];
                (a.distance_squared(b) > 1e-15).then_some((
                    a,
                    b,
                    Segment {
                        points: [a.x, a.y, b.x, b.y],
                        caps: [0.0; 4],
                    },
                ))
            })
            .collect();
        let Some(last) = path.last_mut() else {
            return (instances, segments);
        };
        if !command.round && !command.closed {
            last.2.caps[1] = 1.0;
            path[0].2.caps[0] = 1.0;
        }
        let low = path
            .iter()
            .fold(glam::Vec2::splat(f32::INFINITY), |value, (a, b, _)| {
                value.min(*a).min(*b)
            })
            - padding;
        let high = path
            .iter()
            .fold(glam::Vec2::splat(f32::NEG_INFINITY), |value, (a, b, _)| {
                value.max(*a).max(*b)
            })
            + padding;
        let low = low.max(glam::Vec2::ZERO);
        let high = high.min(glam::Vec2::new(size.width.to_f32(), size.height.to_f32()));
        const TILE: f32 = 8.0;
        let first = (low / TILE).floor().as_ivec2();
        let last = (high / TILE).ceil().as_ivec2();
        let columns = (last.x - first.x) as usize;
        let rows = (last.y - first.y) as usize;
        let mut bins: Vec<Vec<Segment>> = vec![Vec::new(); columns * rows];
        for (a, b, segment) in &path {
            let start = ((a.min(*b) - padding).max(low) / TILE)
                .floor()
                .as_ivec2()
                .max(first);
            let end = ((a.max(*b) + padding).min(high) / TILE)
                .ceil()
                .as_ivec2()
                .min(last);
            for y in start.y..end.y {
                for x in start.x..end.x {
                    bins[(y - first.y) as usize * columns + (x - first.x) as usize].push(*segment);
                }
            }
        }
        for (index, bin) in bins.into_iter().enumerate() {
            if bin.is_empty() {
                continue;
            }
            let x = first.x as f32 + (index % columns) as f32;
            let y = first.y as f32 + (index / columns) as f32;
            let start = glam::Vec2::new(x * TILE, y * TILE).max(low);
            let end = glam::Vec2::new((x + 1.0) * TILE, (y + 1.0) * TILE).min(high);
            let offset = segments.len();
            segments.extend(bin);
            instances.push(Instance {
                position: [position.x, position.y, radius, scale],
                bounds: [start.x, start.y, end.x, end.y],
                color: command.color.to_array(),
                screen: [
                    target_size.width.to_f32(),
                    target_size.height.to_f32(),
                    0.0,
                    0.0,
                ],
                geometry: [offset as u32, (segments.len() - offset) as u32, 0, 0],
            });
        }
        (instances, segments)
    }

    #[test]
    fn flat_tile_binning_matches_legacy_bins_across_reused_frames() {
        let points: Vec<glam::Vec2> = (0..120)
            .map(|i| {
                let t = i as f32 * 2.5;
                glam::Vec2::new(t, 20.0 + (t * 0.15).sin() * 12.0)
            })
            .collect();
        let command = PathStrokeCommand {
            points: Arc::from(points),
            color: Color::new(0.2, 0.5, 0.9, 1.0),
            stroke: 4.0,
            round: false,
            closed: false,
        };
        let size = PxSize::new(Px(320), Px(48));
        let position = PxPosition::from_f32_xy(12.0, 24.0);
        let target_size = PxSize::new(Px(800), Px(600));

        let (expected_instances, expected_segments) =
            legacy_bin(&command, size, position, 2.0, target_size);
        let mut scratch = PathStrokeScratch::default();
        for _ in 0..3 {
            scratch.clear();
            scratch.push_command(&command, size, position, 2.0, target_size);
            assert_eq!(scratch.instances, expected_instances);
            assert_eq!(scratch.segments, expected_segments);
        }
    }
}
