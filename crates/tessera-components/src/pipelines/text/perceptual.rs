use std::{
    num::{NonZeroU64, NonZeroUsize},
    sync::{Arc, Weak},
};

use lru::LruCache;
use parley::{FontData, Layout, PositionedLayoutItem};
use skrifa::instance::NormalizedCoord;
use smallvec::SmallVec;
use tessera_ui::{
    Color, Px, PxPosition, PxSize,
    px::PxRect,
    render::{
        DrawCommand, DrawContext, DrawRegion, DrawablePipeline, FrameContext, PaddingRect,
        SampleRegion,
    },
    wgpu,
};

use crate::pipelines::text::{
    atlas::TextBrush,
    rasterizer::{self, ContentType, RasterizedGlyph},
};

use super::{TextData, line_baseline};

#[cfg(test)]
#[path = "perceptual_tests.rs"]
mod drawing_tests;

const MASK_BYTES: u64 = 32 * 1024 * 1024;
const GLYPH_BYTES: usize = 16 * 1024 * 1024;
const IDLE_FRAMES: u64 = 1200;

fn quantize_subpixel_8(pos: f32) -> (i32, u8) {
    let floor = pos.floor();
    let bin = ((pos - floor) * 8.0).round() as u8;
    if bin >= 8 {
        (floor as i32 + 1, 0)
    } else {
        (floor as i32, bin)
    }
}

fn quantize_origin_8(coord: f32) -> (f32, u8, f32) {
    let mut base = coord.floor();
    let mut bin = ((coord - base) * 8.0).round() as i32;
    if bin >= 8 {
        base += 1.0;
        bin = 0;
    }
    let bin = bin.clamp(0, 7) as u8;
    (base, bin, f32::from(bin) * 0.125)
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct PerceptualGlyphKey {
    font_id: u64,
    font_index: u32,
    glyph_id: u32,
    font_size_bits: u32,
    x_bin: u8,
    y_bin: u8,
    coords_hash: u64,
    skew_bits: u32,
    embolden: bool,
    fg_rgba: [u8; 4],
}

struct CachedGlyph {
    image: Option<RasterizedGlyph>,
    frame: u64,
}

struct GlyphCache {
    images: LruCache<(PerceptualGlyphKey, u32), CachedGlyph>,
    bytes: usize,
}

impl GlyphCache {
    fn new() -> Self {
        Self {
            images: LruCache::new(NonZeroUsize::new(4096).expect("nonzero glyph cache capacity")),
            bytes: 0,
        }
    }

    fn evict(&mut self) {
        if let Some((_, glyph)) = self.images.pop_lru() {
            self.bytes -= glyph.image.as_ref().map_or(0, |image| image.data.len());
        }
    }

    fn begin_frame(&mut self, frame: u64) {
        while self
            .images
            .peek_lru()
            .is_some_and(|(_, glyph)| frame.saturating_sub(glyph.frame) > IDLE_FRAMES)
        {
            self.evict();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn image(
        &mut self,
        key: PerceptualGlyphKey,
        revision: u32,
        frame: u64,
        font_data: &FontData,
        coords: &[NormalizedCoord],
        skew_deg: f32,
    ) -> Option<&RasterizedGlyph> {
        let cache_key = (key, revision);
        if !self.images.contains(&cache_key) {
            let offset = (f32::from(key.x_bin) / 8.0, 0.0);
            let image = rasterizer::rasterize_glyph_unhinted(
                font_data,
                key.glyph_id,
                f32::from_bits(key.font_size_bits),
                coords,
                offset,
                skew_deg,
                key.embolden,
                key.fg_rgba,
            );
            let bytes = image.as_ref().map_or(0, |image| image.data.len());
            if bytes > GLYPH_BYTES {
                return None;
            }
            while self.bytes + bytes > GLYPH_BYTES || self.images.len() == self.images.cap().get() {
                self.evict();
            }
            self.bytes += bytes;
            self.images.put(cache_key, CachedGlyph { image, frame });
        }
        let glyph = self.images.get_mut(&cache_key).expect("cached glyph entry");
        glyph.frame = frame;
        glyph.image.as_ref()
    }
}

struct InkPixels {
    coverage: Vec<u8>,
    intrinsic: Option<Vec<[u8; 4]>>,
    has_intrinsic: bool,
}

impl InkPixels {
    fn new(len: usize) -> Self {
        Self {
            coverage: vec![0; len],
            intrinsic: None,
            has_intrinsic: false,
        }
    }

    fn reset(&mut self, len: usize) {
        self.coverage.clear();
        self.coverage.resize(len, 0);
        self.has_intrinsic = false;
        if let Some(intrinsic) = &mut self.intrinsic {
            intrinsic.clear();
        }
    }

    fn blend(&mut self, index: usize, mask: u8, color: [u8; 4]) {
        let alpha = u32::from(mask.max(color[3]));
        let remaining = 255 - alpha;
        self.coverage[index] =
            (u32::from(mask) + u32::from(self.coverage[index]) * remaining / 255) as u8;
        if color[3] != 0 && !self.has_intrinsic {
            let intrinsic = self.intrinsic.get_or_insert_with(Vec::new);
            intrinsic.clear();
            intrinsic.resize(self.coverage.len(), [0; 4]);
            self.has_intrinsic = true;
        }
        if self.has_intrinsic
            && let Some(intrinsic) = &mut self.intrinsic
        {
            let pixel = &mut intrinsic[index];
            for channel in 0..3 {
                pixel[channel] = (u32::from(color[channel]) * u32::from(color[3]) / 255
                    + u32::from(pixel[channel]) * remaining / 255)
                    as u8;
            }
            pixel[3] = (u32::from(color[3]) + u32::from(pixel[3]) * remaining / 255) as u8;
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PerceptualTextCommand {
    pub data: TextData,
    pub tint: Option<(Color, Vec<PxRect>)>,
}

impl DrawCommand for PerceptualTextCommand {
    fn supports_partial_redraw(&self) -> bool {
        true
    }

    fn sample_region(&self) -> Option<SampleRegion> {
        Some(SampleRegion::uniform_padding_local(Px(1)))
    }

    fn draw_region(&self) -> DrawRegion {
        DrawRegion::PaddedLocal(PaddingRect::uniform(Px(1)))
    }

    fn apply_opacity(&mut self, opacity: f32) {
        self.data.apply_opacity(opacity);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct MaskKey {
    layout: usize,
    scroll: [u32; 2],
    native_grid: Option<u32>,
    scale: u32,
    position: [u8; 2],
    bounds: [u32; 2],
}

struct Mask {
    layout: Weak<Layout<TextBrush>>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    intrinsic: Option<(wgpu::Texture, wgpu::TextureView)>,
    bind_group: wgpu::BindGroup,
    frame: u64,
}

impl Mask {
    fn bytes(&self) -> u64 {
        u64::from(self.texture.width())
            * u64::from(self.texture.height())
            * if self.intrinsic.is_some() { 5 } else { 1 }
    }
}

pub(crate) struct PerceptualTextPipeline {
    pipeline: wgpu::RenderPipeline,
    pass_layout: wgpu::BindGroupLayout,
    mask_layout: wgpu::BindGroupLayout,
    masks: LruCache<MaskKey, Mask>,
    glyphs: GlyphCache,
    transparent: wgpu::TextureView,
    empty_tint: wgpu::Buffer,
    scratch: InkPixels,
    bytes: u64,
    frame: u64,
}

impl PerceptualTextPipeline {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat, samples: u32) -> Self {
        let pass_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Perceptual text pass"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: NonZeroU64::new(80),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let mask_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Perceptual text mask"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Perceptual text"),
            source: wgpu::ShaderSource::Wgsl(include_str!("perceptual.wgsl").into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Perceptual text"),
            bind_group_layouts: &[Some(&pass_layout), Some(&mask_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Perceptual text"),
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
                    format,
                    blend: None,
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
        let transparent = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("Empty text color"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let empty_tint = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Empty text tint bounds"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            pass_layout,
            mask_layout,
            masks: LruCache::new(NonZeroUsize::new(2048).expect("nonzero capacity")),
            glyphs: GlyphCache::new(),
            transparent,
            empty_tint,
            scratch: InkPixels::new(0),
            bytes: 0,
            frame: 0,
        }
    }

    fn evict(&mut self) {
        if let Some((_, mask)) = self.masks.pop_lru() {
            self.bytes -= mask.bytes();
        }
    }

    fn mask(
        &mut self,
        data: &TextData,
        origin: PxPosition,
        scale: f32,
        size: PxSize,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<(MaskKey, [f32; 2])> {
        let (base_x, bin_x, frac_x) = quantize_origin_8(origin.x);
        let base_y = origin.y.round();
        let bin_y = 0u8;
        let frac_y = 0.0f32;
        let base = [base_x, base_y];
        let fraction = [frac_x, frac_y];
        let key = MaskKey {
            layout: Arc::as_ptr(&data.layout.layout) as usize,
            scroll: [
                data.layout.scroll.horizontal.to_bits(),
                data.layout.scroll.vertical.to_bits(),
            ],
            native_grid: data.format.native_grid.map(f32::to_bits),
            scale: scale.to_bits(),
            position: [bin_x, bin_y],
            bounds: [size.width.positive(), size.height.positive()],
        };
        if let Some(mask) = self.masks.get_mut(&key)
            && mask.layout.upgrade().is_some()
        {
            mask.frame = self.frame;
            return Some((key, base));
        }
        let width = (data.layout.measure.size[0].min(key.bounds[0]) as f32 * scale + fraction[0])
            .ceil() as u32;
        let height = (data.layout.measure.size[1].min(key.bounds[1]) as f32 * scale + fraction[1])
            .ceil() as u32;
        let area = u64::from(width) * u64::from(height);
        if width == 0
            || height == 0
            || area * 5 > MASK_BYTES
            || width > device.limits().max_texture_dimension_2d
            || height > device.limits().max_texture_dimension_2d
        {
            return None;
        }
        self.scratch.reset(area as usize);
        let area_left = fraction[0] - data.layout.scroll.horizontal * scale;
        let area_top = fraction[1] - data.layout.scroll.vertical * scale;
        for line in data.layout.layout.lines() {
            let metrics = line.metrics();
            let baseline_delta = line_baseline(&line, data.format.native_grid) - metrics.baseline;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let run = glyph_run.run();
                let font_data = run.font();
                let font_size = run.font_size() * scale;
                if !font_size.is_finite() || font_size <= 0.0 {
                    continue;
                }
                let coords: SmallVec<[NormalizedCoord; 4]> = run
                    .normalized_coords()
                    .iter()
                    .map(|c| NormalizedCoord::from_bits(c.to_bits()))
                    .collect();
                let coords_hash = rasterizer::hash_coords(&coords);
                let synth = run.synthesis();
                let raw_skew = synth.skew().unwrap_or(0.0);
                let skew_deg = if raw_skew.abs() <= 0.01 {
                    0.0_f32
                } else {
                    raw_skew
                };
                let embolden = synth.embolden();
                let brush = glyph_run.style().brush;
                if brush.hidden {
                    continue;
                }
                let fg_rgba = if brush.has_color {
                    [
                        brush.rgba[0],
                        brush.rgba[1],
                        brush.rgba[2],
                        (f32::from(brush.rgba[3]) * data.span_opacity)
                            .round()
                            .clamp(0.0, 255.0) as u8,
                    ]
                } else {
                    [0, 0, 0, 255]
                };
                for glyph in glyph_run.positioned_glyphs() {
                    let raw_x = area_left + glyph.x * scale;
                    let raw_y = area_top + (glyph.y + baseline_delta) * scale;
                    let (gx, x_bin) = quantize_subpixel_8(raw_x);
                    let gy = raw_y.round() as i32;
                    let y_bin = 0u8;
                    let glyph_key = PerceptualGlyphKey {
                        font_id: font_data.data.id(),
                        font_index: font_data.index,
                        glyph_id: glyph.id,
                        font_size_bits: font_size.to_bits(),
                        x_bin,
                        y_bin,
                        coords_hash,
                        skew_bits: skew_deg.to_bits(),
                        embolden,
                        fg_rgba,
                    };
                    let Some(image) = self.glyphs.image(
                        glyph_key,
                        data.layout.font_revision,
                        self.frame,
                        font_data,
                        &coords,
                        skew_deg,
                    ) else {
                        continue;
                    };
                    let image_width = u32::from(image.width);
                    let image_height = u32::from(image.height);
                    for y in 0..image_height {
                        let target_y = gy - i32::from(image.top) + y as i32;
                        if !(0..height as i32).contains(&target_y) {
                            continue;
                        }
                        for x in 0..image_width {
                            let target_x = gx + i32::from(image.left) + x as i32;
                            if !(0..width as i32).contains(&target_x) {
                                continue;
                            }
                            let source = (y * image_width + x) as usize;
                            let target = (target_y as u32 * width + target_x as u32) as usize;
                            let (mask, color) = match image.content_type {
                                ContentType::Mask if brush.has_color => {
                                    let cov = image.data[source];
                                    let alpha =
                                        (u32::from(fg_rgba[3]) * u32::from(cov) + 127) / 255;
                                    (0, [fg_rgba[0], fg_rgba[1], fg_rgba[2], alpha as u8])
                                }
                                ContentType::Mask => (image.data[source], [0; 4]),
                                ContentType::Color => (
                                    0,
                                    image.data[source * 4..source * 4 + 4]
                                        .try_into()
                                        .expect("RGBA8 pixel"),
                                ),
                            };
                            self.scratch.blend(target, mask, color);
                        }
                    }
                }
            }
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Perceptual text coverage"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            texture.as_image_copy(),
            &self.scratch.coverage,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width),
                rows_per_image: Some(height),
            },
            texture.size(),
        );
        let view = texture.create_view(&Default::default());
        let intrinsic = if self.scratch.has_intrinsic {
            self.scratch.intrinsic.as_deref().map(|pixels| {
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("Intrinsic text color"),
                    size: texture.size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                queue.write_texture(
                    texture.as_image_copy(),
                    bytemuck::cast_slice(pixels),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: Some(height),
                    },
                    texture.size(),
                );
                let view = texture.create_view(&Default::default());
                (texture, view)
            })
        } else {
            None
        };
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Perceptual text mask"),
            layout: &self.mask_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        intrinsic
                            .as_ref()
                            .map_or(&self.transparent, |(_, view)| view),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.empty_tint.as_entire_binding(),
                },
            ],
        });
        let bytes = area * if intrinsic.is_some() { 5 } else { 1 };
        while self.bytes + bytes > MASK_BYTES || self.masks.len() == self.masks.cap().get() {
            self.evict();
        }
        if let Some(old) = self.masks.put(
            key,
            Mask {
                layout: Arc::downgrade(&data.layout.layout),
                texture,
                view,
                intrinsic,
                bind_group,
                frame: self.frame,
            },
        ) {
            self.bytes -= old.bytes();
        }
        self.bytes += bytes;
        Some((key, base))
    }
}

impl DrawablePipeline<PerceptualTextCommand> for PerceptualTextPipeline {
    fn begin_frame(&mut self, _: &FrameContext<'_>) {
        self.frame += 1;
        self.glyphs.begin_frame(self.frame);
        while self
            .masks
            .peek_lru()
            .is_some_and(|(_, mask)| self.frame.saturating_sub(mask.frame) > IDLE_FRAMES)
        {
            self.evict();
        }
    }

    fn draw(&mut self, context: &mut DrawContext<'_, '_, '_, PerceptualTextCommand>) {
        if context.commands.is_empty() {
            return;
        }
        context.render_pass.set_pipeline(&self.pipeline);
        let mut cached_pass: Option<(wgpu::Buffer, wgpu::BindGroup)> = None;
        for (command, geometry) in context.commands {
            let origin = geometry.local_to_window.map_point(PxPosition::ZERO);
            let scale = geometry.local_to_window.scale();
            let Some((key, base)) = self.mask(
                &command.data,
                origin,
                scale,
                geometry.local_size,
                context.device,
                context.queue,
            ) else {
                continue;
            };
            let mask = self.masks.get(&key).expect("prepared coverage");
            let (tint_color, tint_rects) = command
                .tint
                .as_ref()
                .map_or((Color::TRANSPARENT, &[][..]), |(color, rects)| {
                    (*color, rects.as_slice())
                });
            let uniform = [
                [
                    base[0],
                    base[1],
                    mask.texture.width() as f32,
                    mask.texture.height() as f32,
                ],
                [
                    context.target_size.width.to_f32(),
                    context.target_size.height.to_f32(),
                    context.scene_rect.x.to_f32(),
                    context.scene_rect.y.to_f32(),
                ],
                command.data.current_color.to_array(),
                [
                    origin.x,
                    origin.y,
                    geometry.window_size()[0],
                    geometry.window_size()[1],
                ],
                tint_color.to_array(),
            ];
            let buffer = context
                .graphics
                .frame_buffer(wgpu::BufferUsages::UNIFORM, bytemuck::cast_slice(&uniform));
            let (uniform_buffer, dynamic_offset, uniform_size) = buffer.dynamic_binding();
            let pass_group = if let Some((cached_buffer, group)) = cached_pass.as_ref()
                && cached_buffer == uniform_buffer
            {
                group
            } else {
                let group = context
                    .graphics
                    .cached_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("Perceptual text pass"),
                        layout: &self.pass_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: uniform_buffer,
                                    offset: 0,
                                    size: Some(uniform_size),
                                }),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(
                                    context.scene_texture_view,
                                ),
                            },
                        ],
                    });
                &cached_pass.insert((uniform_buffer.clone(), group)).1
            };
            context
                .render_pass
                .set_bind_group(0, pass_group, &[dynamic_offset]);
            if tint_rects.is_empty() {
                context.render_pass.set_bind_group(1, &mask.bind_group, &[]);
            } else {
                let tint_bounds: SmallVec<[[f32; 4]; 4]> = tint_rects
                    .iter()
                    .map(|r| {
                        let min = geometry
                            .local_to_window
                            .map_point(PxPosition::new(r.x, r.y));
                        let max = geometry
                            .local_to_window
                            .map_point(PxPosition::new(r.x + r.width, r.y + r.height));
                        [min.x, min.y, max.x, max.y]
                    })
                    .collect();
                let tint_buffer = context.graphics.frame_buffer(
                    wgpu::BufferUsages::STORAGE,
                    bytemuck::cast_slice(&tint_bounds),
                );
                let mask_group = context
                    .graphics
                    .cached_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("Perceptual text mask"),
                        layout: &self.mask_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(&mask.view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(
                                    mask.intrinsic
                                        .as_ref()
                                        .map_or(&self.transparent, |(_, view)| view),
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: tint_buffer.binding(),
                            },
                        ],
                    });
                context.render_pass.set_bind_group(1, &mask_group, &[]);
            }
            context.render_pass.draw(0..6, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use fontique::Blob;
    use skrifa::{FontRef, MetadataProvider as _};

    use super::*;

    #[test]
    fn colored_glyphs_and_label_masks_obey_painter_order() {
        let mut pixels = InkPixels::new(2);
        pixels.blend(0, 255, [0; 4]);
        pixels.blend(0, 0, [255, 0, 0, 128]);
        assert_eq!(pixels.coverage[0], 127);
        assert_eq!(pixels.intrinsic.as_ref().unwrap()[0], [128, 0, 0, 128]);
        pixels.blend(0, 128, [0; 4]);
        assert_eq!(pixels.coverage[0], 191);
        assert_eq!(pixels.intrinsic.as_ref().unwrap()[0], [63, 0, 0, 63]);
        pixels.blend(1, 0, [0, 255, 0, 255]);
        pixels.blend(1, 255, [0; 4]);
        assert_eq!(pixels.coverage[1], 255);
        assert_eq!(pixels.intrinsic.as_ref().unwrap()[1], [0; 4]);
    }

    #[test]
    fn subpixel_8_quantization_preserves_eighth_pixel_positions() {
        for (position, expected) in [
            (0.1, 0.125),
            (0.9, 0.875),
            (-0.1, -0.125),
            (-0.9, -0.875),
            (1.999, 2.0),
        ] {
            let (base, bin) = quantize_subpixel_8(position);
            assert_eq!(base as f32 + f32::from(bin) / 8.0, expected);
        }
    }

    #[test]
    fn glyph_cache_expires_idle_images_and_separates_font_revisions() {
        let font_bytes = include_bytes!("../../../assets/Roboto-Regular.ttf").to_vec();
        let font_ref = FontRef::from_index(&font_bytes, 0).unwrap();
        let glyph_id = font_ref.charmap().map('H').unwrap().to_u32();
        let font_data = FontData {
            data: Blob::new(Arc::new(font_bytes)),
            index: 0,
        };
        let key = PerceptualGlyphKey {
            font_id: font_data.data.id(),
            font_index: font_data.index,
            glyph_id,
            font_size_bits: 26.0_f32.to_bits(),
            x_bin: 0,
            y_bin: 0,
            coords_hash: 0,
            skew_bits: 0.0_f32.to_bits(),
            embolden: false,
            fg_rgba: [0, 0, 0, 255],
        };
        let mut cache = GlyphCache::new();
        cache.images.resize(NonZeroUsize::new(2).unwrap());
        let bytes = cache
            .image(key, 0, 1, &font_data, &[], 0.0)
            .unwrap()
            .data
            .len();
        assert!(bytes > 0);
        cache.image(key, 1, 2, &font_data, &[], 0.0).unwrap();
        assert_eq!(cache.bytes, bytes * 2);
        cache.image(key, 2, 3, &font_data, &[], 0.0).unwrap();
        assert!(!cache.images.contains(&(key, 0)));
        assert_eq!(cache.bytes, bytes * 2);
        cache.begin_frame(2 + IDLE_FRAMES + 1);
        assert_eq!(cache.images.len(), 1);
        cache.begin_frame(3 + IDLE_FRAMES + 1);
        assert!(cache.images.is_empty());
        assert_eq!(cache.bytes, 0);
    }
}
