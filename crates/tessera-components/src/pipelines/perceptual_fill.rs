use tessera_ui::{
    Color, Dp, Px, PxRect,
    render::{
        DrawBlendSpace, DrawCommand, DrawContext, DrawGeometry, DrawRegion, DrawablePipeline,
        PaddingRect, SampleRegion,
    },
    wgpu,
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum PerceptualGradientAxis {
    /// Horizontal across the outer `clip_rect` width (`0..1`).
    HorizontalOuter,
    /// Vertical across the inset `rect` height (`0..1`).
    VerticalRect,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct PerceptualGradient {
    pub axis: PerceptualGradientAxis,
    pub count: u8,
    pub stops: [Color; 7],
}

#[derive(Clone, PartialEq)]
pub(crate) struct PerceptualFillCommand {
    pub color: Color,
    pub radii: [Dp; 2],
    pub insets: [Dp; 4],
    pub clip_radius: Option<Dp>,
    pub edge_smoothness: f32,
    pub stroke: Option<PerceptualStroke>,
    pub path: Option<PerceptualPath>,
    pub line: Option<PerceptualLine>,
    pub outline_width: Dp,
    pub snap_to_pixels: bool,
    pub gradient: Option<PerceptualGradient>,
}

#[derive(Clone, PartialEq)]
pub(crate) struct PerceptualLine {
    pub vertical: bool,
    pub width: Dp,
    pub offset: Dp,
}

#[derive(Clone, PartialEq)]
pub(crate) struct PerceptualStroke {
    pub color: Color,
    pub width: Dp,
    pub points: [[f32; 2]; 3],
    pub raster_mask: bool,
}

#[derive(Clone, PartialEq)]
pub(crate) struct PerceptualPath {
    pub color: Color,
    pub width: Dp,
    pub points: [[f32; 2]; 13],
    pub dot: [f32; 2],
    pub dot_radius: Dp,
}

#[derive(Clone, PartialEq)]
pub(crate) struct PerceptualSpokesCommand {
    pub tint: Color,
    pub inner: Dp,
    pub outer: Dp,
    pub radius: Dp,
    pub edge_width_px: f32,
    pub weights: [f32; 8],
}

impl DrawCommand for PerceptualSpokesCommand {
    fn supports_partial_redraw(&self) -> bool {
        true
    }

    fn blend_space(&self) -> DrawBlendSpace {
        DrawBlendSpace::Srgb
    }

    fn sample_region(&self) -> Option<SampleRegion> {
        Some(SampleRegion::PaddedLocal(PaddingRect::uniform(Px::ZERO)))
    }

    fn draw_region(&self) -> DrawRegion {
        DrawRegion::PaddedLocal(PaddingRect::uniform(Px::ZERO))
    }

    fn apply_opacity(&mut self, opacity: f32) {
        self.tint.a *= opacity;
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct PerceptualSweepCommand {
    pub track: Color,
    pub lower_edge: f32,
    pub accent: Color,
    pub height: Dp,
    pub advance: f32,
    pub width: Dp,
    pub stretch: [f32; 2],
    pub tail_opacity: f32,
    pub mirrored: bool,
    pub opacity: f32,
}

impl DrawCommand for PerceptualSweepCommand {
    fn supports_partial_redraw(&self) -> bool {
        true
    }

    fn blend_space(&self) -> DrawBlendSpace {
        DrawBlendSpace::Srgb
    }

    fn sample_region(&self) -> Option<SampleRegion> {
        Some(SampleRegion::PaddedLocal(PaddingRect::ZERO))
    }

    fn draw_region(&self) -> DrawRegion {
        DrawRegion::PaddedLocal(PaddingRect::ZERO)
    }

    fn apply_opacity(&mut self, opacity: f32) {
        self.opacity *= opacity;
    }
}

/// The outline of a gauge dial, blended in gamma space like the other perceptual fills.
#[derive(Clone, PartialEq)]
pub(crate) struct PerceptualDialCommand {
    pub color: Color,
    pub shape: DialShape,
    /// Stroke width of arcs, in points.
    pub stroke: Dp,
    /// Circle removed from the shape and an optional dot drawn at its centre: centre offset from
    /// the node centre, cut radius, and dot radius, in points. A zero cut radius removes nothing.
    pub marker: [Dp; 4],
    /// Optional angular gradient across the arc: `(stops, count, t_start, t_end)`.
    pub gradient: Option<([Color; 7], u8, f32, f32)>,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum DialShape {
    /// An arc with round ends; angles in degrees clockwise from three o'clock.
    Arc { start: f32, sweep: f32 },
    /// A full ring.
    Ring,
    /// A capsule filling the node.
    Capsule,
}

impl DrawCommand for PerceptualDialCommand {
    fn supports_partial_redraw(&self) -> bool {
        true
    }

    fn blend_space(&self) -> DrawBlendSpace {
        DrawBlendSpace::Srgb
    }

    fn sample_region(&self) -> Option<SampleRegion> {
        Some(SampleRegion::PaddedLocal(PaddingRect::uniform(Px::ZERO)))
    }

    fn draw_region(&self) -> DrawRegion {
        DrawRegion::PaddedLocal(PaddingRect::uniform(Px::ZERO))
    }

    fn apply_opacity(&mut self, opacity: f32) {
        self.color.a *= opacity;
        if let Some((stops, count, _, _)) = &mut self.gradient {
            for stop in stops.iter_mut().take(usize::from(*count)) {
                stop.a *= opacity;
            }
        }
    }
}

impl DrawCommand for PerceptualFillCommand {
    fn supports_partial_redraw(&self) -> bool {
        true
    }

    fn blend_space(&self) -> DrawBlendSpace {
        DrawBlendSpace::Srgb
    }

    fn sample_region(&self) -> Option<SampleRegion> {
        Some(SampleRegion::PaddedLocal(self.padding()))
    }

    fn draw_region(&self) -> DrawRegion {
        DrawRegion::PaddedLocal(self.padding())
    }

    fn opaque_rect(&self, geometry: DrawGeometry) -> Option<PxRect> {
        if self.color.a < 1.0
            || self.outline_width > Dp::ZERO
            || self.path.is_some()
            || self.line.is_some()
            || self.stroke.is_some()
            || self.gradient.is_some()
            || self.clip_radius.is_some()
        {
            return None;
        }
        let origin = geometry.window_origin();
        let [width, height] = geometry.window_size();
        let scale = geometry.local_to_window.scale();
        if width <= 0.0 || height <= 0.0 || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let top = self.insets[0].to_pixels_f32() * scale;
        let right = self.insets[1].to_pixels_f32() * scale;
        let bottom = self.insets[2].to_pixels_f32() * scale;
        let left = self.insets[3].to_pixels_f32() * scale;
        let max_r = self.radii[0]
            .to_pixels_f32()
            .max(self.radii[1].to_pixels_f32())
            .max(0.0);
        let corner_inset = if max_r <= 0.0 {
            1.0
        } else {
            (0.30 * max_r * scale).ceil() + 2.0
        };
        let x0 = (origin.x + left + corner_inset).ceil();
        let y0 = (origin.y + top + corner_inset).ceil();
        let x1 = (origin.x + width - right - corner_inset).floor();
        let y1 = (origin.y + height - bottom - corner_inset).floor();
        let w = x1 - x0;
        let h = y1 - y0;
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        Some(PxRect::new(
            Px(x0 as i32),
            Px(y0 as i32),
            Px(w as i32),
            Px(h as i32),
        ))
    }

    fn apply_opacity(&mut self, opacity: f32) {
        self.color.a *= opacity;
        if let Some(stroke) = &mut self.stroke {
            stroke.color.a *= opacity;
        }
        if let Some(path) = &mut self.path {
            path.color.a *= opacity;
        }
        if let Some(gradient) = &mut self.gradient {
            for stop in gradient.stops.iter_mut().take(usize::from(gradient.count)) {
                stop.a *= opacity;
            }
        }
    }
}

impl PerceptualFillCommand {
    fn padding(&self) -> PaddingRect {
        if let Some(line) = &self.line {
            return PaddingRect::uniform(
                Px::from(line.width) + Px::from(Dp(line.offset.0.abs())) + Px(1),
            );
        }
        let extra = (self.edge_smoothness.ceil() as i32).max(1) + i32::from(self.snap_to_pixels);
        let inset_px = |dp: Dp| dp.to_pixels_f32().floor() as i32;
        PaddingRect {
            top: Px(extra - inset_px(self.insets[0])),
            right: Px(extra - inset_px(self.insets[1])),
            bottom: Px(extra - inset_px(self.insets[2])),
            left: Px(extra - inset_px(self.insets[3])),
        }
    }
}

type InstanceData = [[f32; 4]; 18];

const INITIAL_BATCH_INSTANCES: usize = 256;

struct BatchBuffer {
    buffer: wgpu::Buffer,
    bind_group: Option<wgpu::BindGroup>,
    capacity: usize,
    instances: Vec<InstanceData>,
}

impl BatchBuffer {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        srgb_blend: bool,
        capacity: usize,
    ) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Perceptual fill storage"),
            size: (capacity * std::mem::size_of::<InstanceData>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = srgb_blend.then(|| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Perceptual fill"),
                layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            })
        });
        Self {
            buffer,
            bind_group,
            capacity,
            instances: Vec::with_capacity(capacity),
        }
    }
}

pub(crate) struct PerceptualFillPipeline {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    srgb_blend: bool,
    batches: Vec<BatchBuffer>,
    current_batch: usize,
    scratch: Vec<InstanceData>,
}

impl PerceptualFillPipeline {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        srgb_blend_format: Option<wgpu::TextureFormat>,
        samples: u32,
    ) -> Self {
        Self::with_fragment(
            device,
            format,
            srgb_blend_format,
            samples,
            "fs_main",
            "fs_main_srgb",
        )
    }

    fn with_fragment(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        srgb_blend_format: Option<wgpu::TextureFormat>,
        samples: u32,
        linear_entry: &str,
        srgb_entry: &str,
    ) -> Self {
        let srgb_blend = srgb_blend_format.is_some();
        let (target_format, entry_point, blend) = match srgb_blend_format {
            Some(srgb_format) => (
                srgb_format,
                srgb_entry,
                Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            ),
            None => (format, linear_entry, None),
        };
        let storage_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let backdrop_entry = wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = if srgb_blend {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Perceptual fill"),
                entries: &[storage_entry],
            })
        } else {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Perceptual fill"),
                entries: &[storage_entry, backdrop_entry],
            })
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Perceptual fill"),
            source: wgpu::ShaderSource::Wgsl(include_str!("perceptual_fill.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Perceptual fill"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let vertex_entry = if srgb_blend && linear_entry == "fs_main" {
            "vs_main_srgb"
        } else {
            "vs_main"
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Perceptual fill"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some(vertex_entry),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(entry_point),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: tessera_ui::render::ui_stencil_state(),
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            multiview_mask: None,
            cache: None,
        });
        Self {
            pipeline,
            layout,
            srgb_blend,
            batches: Vec::new(),
            current_batch: 0,
            scratch: Vec::new(),
        }
    }

    fn begin_frame(&mut self) {
        self.current_batch = 0;
        for batch in &mut self.batches {
            batch.instances.clear();
        }
    }

    fn end_frame(&self, queue: &wgpu::Queue) {
        for batch in self
            .batches
            .iter()
            .take(self.current_batch + 1)
            .filter(|batch| !batch.instances.is_empty())
        {
            queue.write_buffer(&batch.buffer, 0, bytemuck::cast_slice(&batch.instances));
        }
    }

    fn flush_instances<T: DrawCommand>(&mut self, context: &mut DrawContext<'_, '_, '_, T>) {
        let count = self.scratch.len();
        if count == 0 {
            return;
        }
        if self.batches.get(self.current_batch).is_some_and(|batch| {
            !batch.instances.is_empty() && batch.instances.len() + count > batch.capacity
        }) {
            self.current_batch += 1;
        }
        let index = self.current_batch;
        if self
            .batches
            .get(index)
            .is_none_or(|batch| batch.capacity < count)
        {
            let stride = std::mem::size_of::<InstanceData>();
            let max_instances =
                (context.device.limits().max_storage_buffer_binding_size as usize / stride).max(1);
            let capacity = count
                .max(INITIAL_BATCH_INSTANCES)
                .checked_next_power_of_two()
                .unwrap_or(max_instances)
                .min(max_instances);
            assert!(
                capacity >= count,
                "Perceptual fill instance batch exceeds storage binding limit"
            );
            let batch = BatchBuffer::new(context.device, &self.layout, self.srgb_blend, capacity);
            if index == self.batches.len() {
                self.batches.push(batch);
            } else {
                self.batches[index] = batch;
            }
        }
        let batch = &mut self.batches[index];
        let start = batch.instances.len() as u32;
        batch.instances.extend_from_slice(&self.scratch);
        let end = batch.instances.len() as u32;
        context.render_pass.set_pipeline(&self.pipeline);
        if let Some(bindings) = &batch.bind_group {
            context.render_pass.set_bind_group(0, bindings, &[]);
        } else {
            let bindings = context
                .graphics
                .cached_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("Perceptual fill"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: batch.buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(
                                context.scene_texture_view,
                            ),
                        },
                    ],
                });
            context.render_pass.set_bind_group(0, &bindings, &[]);
        }
        context.render_pass.draw(0..6, start..end);
    }
}

impl DrawablePipeline<PerceptualFillCommand> for PerceptualFillPipeline {
    fn begin_frame(&mut self, _: &tessera_ui::render::FrameContext<'_>) {
        PerceptualFillPipeline::begin_frame(self);
    }

    fn end_frame(&mut self, context: &tessera_ui::render::FrameContext<'_>) {
        PerceptualFillPipeline::end_frame(self, context.queue);
    }

    fn draw(&mut self, context: &mut DrawContext<'_, '_, '_, PerceptualFillCommand>) {
        self.scratch.clear();
        for (command, geometry) in context.commands {
            let mut origin = geometry.window_origin();
            let mut size = geometry.window_size();
            let scale = geometry.local_to_window.scale();
            if command.snap_to_pixels {
                // Flipped raster coordinates need opposite tie directions on the two axes.
                origin.x = origin.x.round();
                origin.y = origin.y.floor();
            }
            if let Some(line) = &command.line {
                if size[0] <= 0.0 || size[1] <= 0.0 {
                    continue;
                }
                let stroke = line.width.to_pixels_f32() * scale;
                let offset = line.offset.to_pixels_f32() * scale;
                if line.vertical {
                    origin.x = (origin.x + size[0] * 0.5).floor() + offset;
                    size[0] = stroke;
                    size[1] = (origin.y + size[1]).floor() - origin.y.floor();
                    origin.y = origin.y.floor();
                } else {
                    origin.y = (origin.y + size[1] * 0.5).floor() + offset;
                    size[1] = stroke;
                    size[0] = (origin.x + size[0]).floor() - origin.x.floor();
                    origin.x = origin.x.floor();
                }
            }
            let clip_rect = [origin.x, origin.y, size[0], size[1]];
            let [top, right, bottom, left] =
                command.insets.map(|inset| inset.to_pixels_f32() * scale);
            origin.x += left;
            origin.y += top;
            size[0] = (size[0] - left - right).max(0.0);
            size[1] = (size[1] - top - bottom).max(0.0);
            if command.snap_to_pixels {
                size = size.map(f32::round);
                if size[0] <= 0.0 || size[1] <= 0.0 {
                    continue;
                }
            }
            let mut pad = command.edge_smoothness.max(1.0) + f32::from(command.snap_to_pixels);
            if let Some(stroke) = &command.stroke {
                pad = pad.max(stroke.width.to_pixels_f32() * scale * 0.5 + 2.0);
            }
            if let Some(path) = &command.path {
                pad = pad.max(path.width.to_pixels_f32() * scale * 0.5 + 2.0);
            }
            let raster_rect = if command.line.is_some() {
                clip_rect
            } else {
                let left_bound = clip_rect[0].max(origin.x - pad);
                let top_bound = clip_rect[1].max(origin.y - pad);
                let right_bound = (clip_rect[0] + clip_rect[2]).min(origin.x + size[0] + pad);
                let bottom_bound = (clip_rect[1] + clip_rect[3]).min(origin.y + size[1] + pad);
                if right_bound <= left_bound || bottom_bound <= top_bound {
                    continue;
                }
                [
                    left_bound,
                    top_bound,
                    right_bound - left_bound,
                    bottom_bound - top_bound,
                ]
            };
            let radii = std::array::from_fn::<_, 2, _>(|axis| {
                (command.radii[axis].to_pixels_f32() * scale).min(
                    if command.radii[0] == command.radii[1] {
                        size[0].min(size[1]) * 0.5
                    } else {
                        size[1] * 0.5
                    },
                )
            });
            let mut uniforms = [[0.0; 4]; 18];
            uniforms[0] = raster_rect;
            uniforms[1] = clip_rect;
            uniforms[2] = [origin.x, origin.y, size[0], size[1]];
            uniforms[3] = [
                context.target_size.width.to_f32(),
                context.target_size.height.to_f32(),
                context.scene_rect.x.to_f32(),
                context.scene_rect.y.to_f32(),
            ];
            uniforms[4] = command.color.to_array();
            uniforms[5] = [
                radii[0],
                radii[1],
                command.edge_smoothness,
                command.clip_radius.map_or(-1.0, |radius| {
                    (radius.to_pixels_f32() * scale).min(clip_rect[2].min(clip_rect[3]) * 0.5)
                }),
            ];
            uniforms[6] = command
                .stroke
                .as_ref()
                .map(|stroke| stroke.color.to_array())
                .or_else(|| command.path.as_ref().map(|path| path.color.to_array()))
                .unwrap_or([0.0; 4]);
            uniforms[7] = command.stroke.as_ref().map_or([0.0; 4], |stroke| {
                [
                    stroke.points[0][0],
                    stroke.points[0][1],
                    stroke.points[1][0],
                    stroke.points[1][1],
                ]
            });
            uniforms[8] = command.stroke.as_ref().map_or([0.0; 4], |stroke| {
                [
                    stroke.points[2][0],
                    stroke.points[2][1],
                    stroke.width.to_pixels_f32() * scale,
                    if stroke.raster_mask { 1.0 } else { 0.0 },
                ]
            });
            uniforms[9] = [command.outline_width.to_pixels_f32() * scale, 0.0, 0.0, 0.0];
            if let Some(path) = &command.path {
                for (index, point) in path.points.iter().enumerate() {
                    uniforms[10 + index / 2][index % 2 * 2] = point[0];
                    uniforms[10 + index / 2][index % 2 * 2 + 1] = point[1];
                }
                uniforms[16][2..].copy_from_slice(&path.dot);
                uniforms[17] = [
                    path.width.to_pixels_f32() * scale,
                    path.dot_radius.to_pixels_f32() * scale,
                    1.0,
                    0.0,
                ];
            } else if let Some(gradient) = &command.gradient
                && gradient.count >= 2
            {
                let count = usize::from(gradient.count).min(7);
                uniforms[9][1] = match gradient.axis {
                    PerceptualGradientAxis::HorizontalOuter => 1.0,
                    PerceptualGradientAxis::VerticalRect => 2.0,
                };
                uniforms[9][2] = count as f32;
                for (index, stop) in gradient.stops.iter().enumerate().take(count) {
                    uniforms[10 + index] = stop.to_array();
                }
            }
            self.scratch.push(uniforms);
        }
        self.flush_instances(context);
    }
}

pub(crate) struct PerceptualSpokesPipeline(PerceptualFillPipeline);

impl PerceptualSpokesPipeline {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        srgb_blend_format: Option<wgpu::TextureFormat>,
        samples: u32,
    ) -> Self {
        Self(PerceptualFillPipeline::with_fragment(
            device,
            format,
            srgb_blend_format,
            samples,
            "fs_spokes",
            "fs_spokes_srgb",
        ))
    }
}

impl DrawablePipeline<PerceptualSpokesCommand> for PerceptualSpokesPipeline {
    fn begin_frame(&mut self, _: &tessera_ui::render::FrameContext<'_>) {
        self.0.begin_frame();
    }

    fn end_frame(&mut self, context: &tessera_ui::render::FrameContext<'_>) {
        self.0.end_frame(context.queue);
    }

    fn draw(&mut self, context: &mut DrawContext<'_, '_, '_, PerceptualSpokesCommand>) {
        self.0.scratch.clear();
        for (command, geometry) in context.commands {
            let [width, height] = geometry.window_size();
            if width <= 0.0 || height <= 0.0 {
                continue;
            }
            let origin = geometry.window_origin();
            let scale = geometry.local_to_window.scale();
            let rect = [origin.x, origin.y, width, height];
            let mut uniforms = [[0.0; 4]; 18];
            uniforms[0] = rect;
            uniforms[1] = rect;
            uniforms[2] = rect;
            uniforms[3] = [
                context.target_size.width.to_f32(),
                context.target_size.height.to_f32(),
                context.scene_rect.x.to_f32(),
                context.scene_rect.y.to_f32(),
            ];
            uniforms[4] = command.tint.to_array();
            uniforms[5] = [
                command.inner.to_pixels_f32() * scale,
                command.outer.to_pixels_f32() * scale,
                command.radius.to_pixels_f32() * scale,
                command.edge_width_px,
            ];
            uniforms[6].copy_from_slice(&command.weights[..4]);
            uniforms[7].copy_from_slice(&command.weights[4..]);
            self.0.scratch.push(uniforms);
        }
        self.0.flush_instances(context);
    }
}

pub(crate) struct PerceptualDialPipeline(PerceptualFillPipeline);

impl PerceptualDialPipeline {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        srgb_blend_format: Option<wgpu::TextureFormat>,
        samples: u32,
    ) -> Self {
        Self(PerceptualFillPipeline::with_fragment(
            device,
            format,
            srgb_blend_format,
            samples,
            "fs_dial",
            "fs_dial_srgb",
        ))
    }
}

impl DrawablePipeline<PerceptualDialCommand> for PerceptualDialPipeline {
    fn begin_frame(&mut self, _: &tessera_ui::render::FrameContext<'_>) {
        self.0.begin_frame();
    }

    fn end_frame(&mut self, context: &tessera_ui::render::FrameContext<'_>) {
        self.0.end_frame(context.queue);
    }

    fn draw(&mut self, context: &mut DrawContext<'_, '_, '_, PerceptualDialCommand>) {
        self.0.scratch.clear();
        for (command, geometry) in context.commands {
            let [width, height] = geometry.window_size();
            if width <= 0.0 || height <= 0.0 {
                continue;
            }
            let origin = geometry.window_origin();
            let scale = geometry.local_to_window.scale();
            let px = |value: Dp| value.to_pixels_f32() * scale;
            let rect = [origin.x, origin.y, width, height];
            let mut uniforms = [[0.0; 4]; 18];
            uniforms[0] = rect;
            uniforms[1] = rect;
            uniforms[2] = rect;
            uniforms[3] = [
                context.target_size.width.to_f32(),
                context.target_size.height.to_f32(),
                context.scene_rect.x.to_f32(),
                context.scene_rect.y.to_f32(),
            ];
            uniforms[4] = command.color.to_array();
            let (kind, start, sweep) = match command.shape {
                DialShape::Arc { start, sweep } => (0.0, start, sweep),
                DialShape::Ring => (1.0, 0.0, 360.0),
                DialShape::Capsule => (2.0, 0.0, 0.0),
            };
            uniforms[5] = [px(command.stroke), start, sweep, kind];
            uniforms[6] = command.marker.map(px);
            if let Some((stops, count, t_start, t_end)) = &command.gradient
                && *count >= 2
            {
                let count = usize::from(*count).min(7);
                uniforms[9][2] = count as f32;
                uniforms[17][0] = *t_start;
                uniforms[17][1] = *t_end;
                for (index, stop) in stops.iter().enumerate().take(count) {
                    uniforms[10 + index] = stop.to_array();
                }
            }
            self.0.scratch.push(uniforms);
        }
        self.0.flush_instances(context);
    }
}

pub(crate) struct PerceptualSweepPipeline(PerceptualFillPipeline);

impl PerceptualSweepPipeline {
    pub fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        srgb_blend_format: Option<wgpu::TextureFormat>,
        samples: u32,
    ) -> Self {
        Self(PerceptualFillPipeline::with_fragment(
            device,
            format,
            srgb_blend_format,
            samples,
            "fs_sweep",
            "fs_sweep_srgb",
        ))
    }
}

impl DrawablePipeline<PerceptualSweepCommand> for PerceptualSweepPipeline {
    fn begin_frame(&mut self, _: &tessera_ui::render::FrameContext<'_>) {
        self.0.begin_frame();
    }

    fn end_frame(&mut self, context: &tessera_ui::render::FrameContext<'_>) {
        self.0.end_frame(context.queue);
    }

    fn draw(&mut self, context: &mut DrawContext<'_, '_, '_, PerceptualSweepCommand>) {
        self.0.scratch.clear();
        for (command, geometry) in context.commands {
            let [width, height] = geometry.window_size();
            if width <= 0.0 || height <= 0.0 || command.opacity <= 0.0 {
                continue;
            }
            let origin = geometry.window_origin();
            let scale = geometry.local_to_window.scale();
            let rect = [origin.x, origin.y, width, height];
            let mut uniforms = [[0.0; 4]; 18];
            uniforms[0] = rect;
            uniforms[1] = rect;
            uniforms[2] = rect;
            uniforms[3] = [
                context.target_size.width.to_f32(),
                context.target_size.height.to_f32(),
                context.scene_rect.x.to_f32(),
                context.scene_rect.y.to_f32(),
            ];
            uniforms[4] = command.track.to_array();
            let track_height = (command.height.to_pixels_f32() * scale)
                .min(height)
                .min(width);
            let radius = track_height * 0.5;
            let end_length = Dp(48.0).to_pixels_f32() * scale;
            uniforms[5] = [
                track_height,
                radius - end_length + command.advance * (width + end_length - 2.0 * radius),
                command.width.to_pixels_f32() * scale,
                command.lower_edge,
            ];
            uniforms[6] = command.accent.to_array();
            uniforms[7] = [
                command.stretch[0],
                command.stretch[1],
                command.tail_opacity,
                f32::from(command.mirrored),
            ];
            uniforms[8] = [command.opacity, 0.0, 0.0, 0.0];
            self.0.scratch.push(uniforms);
        }
        self.0.flush_instances(context);
    }
}
