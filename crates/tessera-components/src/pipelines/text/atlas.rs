use std::{hash::BuildHasherDefault, mem, num::NonZeroUsize};

use etagere::{Allocation, BucketedAtlasAllocator, size2};
use lru::LruCache;
use parley::{FontData, Layout, PositionedLayoutItem};
use rustc_hash::FxHasher;
use skrifa::{instance::NormalizedCoord, outline::HintingInstance};
use smallvec::SmallVec;
use tessera_ui::wgpu::{
    self, BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout,
    BindGroupLayoutDescriptor, BindGroupLayoutEntry, BindingResource, BindingType, BlendState,
    Buffer, BufferBindingType, BufferDescriptor, BufferUsages, ColorTargetState, ColorWrites,
    DepthStencilState, Device, Extent3d, FilterMode, FragmentState, MipmapFilterMode,
    MultisampleState, Origin3d, PipelineCompilationOptions, PipelineLayoutDescriptor,
    PrimitiveState, PrimitiveTopology, Queue, RenderPass, RenderPipeline, RenderPipelineDescriptor,
    Sampler, SamplerDescriptor, ShaderModuleDescriptor, ShaderSource, ShaderStages,
    TexelCopyBufferLayout, TexelCopyTextureInfo, Texture, TextureAspect, TextureDescriptor,
    TextureDimension, TextureFormat, TextureSampleType, TextureUsages, TextureView,
    TextureViewDescriptor, TextureViewDimension, VertexAttribute, VertexBufferLayout, VertexFormat,
    VertexState, VertexStepMode, util::DeviceExt,
};

use super::rasterizer::{self, ContentType, GlyphCacheKey, SubpixelBin};

type FxBuildHasher = BuildHasherDefault<FxHasher>;

/// Packed per-glyph instance vertex consumed by `text_shader.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GlyphVertex {
    pos: [i32; 2],
    dim: [u16; 2],
    uv: [u16; 2],
    color: u32,
    content_type_with_srgb: [u16; 2],
    depth: f32,
}

/// Physical-pixel clipping rectangle for a laid out text area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ClipBounds {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) right: i32,
    pub(crate) bottom: i32,
}

/// Color stored on Parley style spans (sRGB RGBA bytes).
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) struct TextBrush {
    pub(crate) rgba: [u8; 4],
    pub(crate) has_color: bool,
    pub(crate) hidden: bool,
    pub(crate) metadata: usize,
}

impl TextBrush {
    pub(crate) const fn new(rgba: [u8; 4], metadata: usize) -> Self {
        Self {
            rgba,
            has_color: true,
            hidden: false,
            metadata,
        }
    }

    #[allow(dead_code)]
    pub(crate) const fn default_with_metadata(metadata: usize) -> Self {
        Self {
            rgba: [0, 0, 0, 0],
            has_color: false,
            hidden: false,
            metadata,
        }
    }

    pub(crate) const fn hidden() -> Self {
        Self {
            rgba: [0, 0, 0, 0],
            has_color: false,
            hidden: true,
            metadata: 0,
        }
    }
}

/// Positioned text layout passed to the GPU atlas renderer.
pub(crate) struct PreparedTextArea<'a> {
    pub(crate) layout: &'a Layout<TextBrush>,
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) scale: f32,
    pub(crate) bounds: ClipBounds,
    pub(crate) default_color: [u8; 4],
    pub(crate) span_opacity: f32,
}

/// Target surface resolution uniform.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ViewportParams {
    screen_resolution: [u32; 2],
    _pad: [u32; 2],
}

#[derive(Clone, Copy, Debug)]
enum AtlasSlot {
    InAtlas {
        x: u16,
        y: u16,
        content_type: ContentType,
    },
    Empty,
}

struct GlyphDetails {
    width: u16,
    height: u16,
    left: i16,
    top: i16,
    slot: AtlasSlot,
    alloc_id: Option<etagere::AllocId>,
    last_used: usize,
}

struct InnerAtlas {
    format: TextureFormat,
    channels: usize,
    texture: Texture,
    view: TextureView,
    packer: BucketedAtlasAllocator,
    size: u32,
    cache: LruCache<GlyphCacheKey, GlyphDetails, FxBuildHasher>,
    generation: usize,
    max_size: u32,
}

impl InnerAtlas {
    fn new(device: &Device, format: TextureFormat, channels: usize, initial_size: u32) -> Self {
        let max_size = device.limits().max_texture_dimension_2d;
        let size = initial_size.min(max_size);
        let packer = BucketedAtlasAllocator::new(size2(size as i32, size as i32));
        let texture = Self::create_texture(device, format, size);
        let view = texture.create_view(&TextureViewDescriptor::default());
        Self {
            format,
            channels,
            texture,
            view,
            packer,
            size,
            cache: LruCache::unbounded_with_hasher(FxBuildHasher::default()),
            generation: 0,
            max_size,
        }
    }

    fn create_texture(device: &Device, format: TextureFormat, size: u32) -> Texture {
        device.create_texture(&TextureDescriptor {
            label: Some("tessera text atlas"),
            size: Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_DST
                | TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    }

    fn try_allocate(&mut self, width: usize, height: usize) -> Option<Allocation> {
        let req = size2(width as i32, height as i32);
        loop {
            if let Some(allocation) = self.packer.allocate(req) {
                return Some(allocation);
            }
            let (_, oldest) = self.cache.peek_lru()?;
            if oldest.last_used == self.generation {
                return None;
            }
            let (_, evicted) = self.cache.pop_lru()?;
            if let Some(alloc_id) = evicted.alloc_id {
                self.packer.deallocate(alloc_id);
            }
        }
    }

    fn grow(&mut self, device: &Device, queue: &Queue) -> bool {
        if self.size >= self.max_size {
            return false;
        }
        let new_size = (self.size * 2).min(self.max_size);
        let texture = Self::create_texture(device, self.format, new_size);
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_texture(
            self.texture.as_image_copy(),
            texture.as_image_copy(),
            Extent3d {
                width: self.size,
                height: self.size,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        self.packer.grow(size2(new_size as i32, new_size as i32));
        self.texture = texture;
        self.view = self.texture.create_view(&TextureViewDescriptor::default());
        self.size = new_size;
        true
    }

    fn trim(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct HintingCacheKey {
    font_id: u64,
    font_index: u32,
    font_size_bits: u32,
    coords_hash: u64,
}

const HINTING_CACHE_CAPACITY: usize = 64;

/// Shared GPU glyph atlas backing mask and color text rendering.
pub(crate) struct GlyphAtlas {
    mask: InnerAtlas,
    color: InnerAtlas,
    hinting_cache: LruCache<HintingCacheKey, Option<HintingInstance>, FxBuildHasher>,
    atlas_layout: BindGroupLayout,
    uniforms_layout: BindGroupLayout,
    sampler: Sampler,
    bind_group: BindGroup,
    pipeline: RenderPipeline,
}

impl GlyphAtlas {
    pub(crate) fn new(
        device: &Device,
        target_format: TextureFormat,
        msaa: MultisampleState,
        depth_stencil: Option<DepthStencilState>,
    ) -> Self {
        const INITIAL_MASK_SIZE: u32 = 1024;
        const INITIAL_COLOR_SIZE: u32 = 256;
        let mask = InnerAtlas::new(device, TextureFormat::R8Unorm, 1, INITIAL_MASK_SIZE);
        let color = InnerAtlas::new(device, TextureFormat::Rgba8UnormSrgb, 4, INITIAL_COLOR_SIZE);

        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("tessera text atlas sampler"),
            min_filter: FilterMode::Nearest,
            mag_filter: FilterMode::Nearest,
            mipmap_filter: MipmapFilterMode::Nearest,
            lod_min_clamp: 0.0,
            lod_max_clamp: 0.0,
            ..Default::default()
        });

        let atlas_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("tessera text atlas layout"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let uniforms_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("tessera text uniforms layout"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let bind_group =
            Self::create_atlas_bind_group(device, &atlas_layout, &color.view, &mask.view, &sampler);

        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("tessera text shader"),
            source: ShaderSource::Wgsl(include_str!("text_shader.wgsl").into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("tessera text pipeline layout"),
            bind_group_layouts: &[Some(&atlas_layout), Some(&uniforms_layout)],
            immediate_size: 0,
        });

        let vertex_layout = [VertexBufferLayout {
            array_stride: mem::size_of::<GlyphVertex>() as u64,
            step_mode: VertexStepMode::Instance,
            attributes: &[
                VertexAttribute {
                    format: VertexFormat::Sint32x2,
                    offset: 0,
                    shader_location: 0,
                },
                VertexAttribute {
                    format: VertexFormat::Uint32,
                    offset: 8,
                    shader_location: 1,
                },
                VertexAttribute {
                    format: VertexFormat::Uint32,
                    offset: 12,
                    shader_location: 2,
                },
                VertexAttribute {
                    format: VertexFormat::Uint32,
                    offset: 16,
                    shader_location: 3,
                },
                VertexAttribute {
                    format: VertexFormat::Uint32,
                    offset: 20,
                    shader_location: 4,
                },
                VertexAttribute {
                    format: VertexFormat::Float32,
                    offset: 24,
                    shader_location: 5,
                },
            ],
        }];

        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("tessera text pipeline"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(vertex_layout[0].clone())],
                compilation_options: PipelineCompilationOptions::default(),
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(ColorTargetState {
                    format: target_format,
                    blend: Some(BlendState::ALPHA_BLENDING),
                    write_mask: ColorWrites::default(),
                })],
                compilation_options: PipelineCompilationOptions::default(),
            }),
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil,
            multisample: msaa,
            cache: None,
            multiview_mask: None,
        });

        Self {
            mask,
            color,
            hinting_cache: LruCache::with_hasher(
                NonZeroUsize::new(HINTING_CACHE_CAPACITY).expect("nonzero hinting cache capacity"),
                FxBuildHasher::default(),
            ),
            atlas_layout,
            uniforms_layout,
            sampler,
            bind_group,
            pipeline,
        }
    }

    fn create_atlas_bind_group(
        device: &Device,
        layout: &BindGroupLayout,
        color_view: &TextureView,
        mask_view: &TextureView,
        sampler: &Sampler,
    ) -> BindGroup {
        device.create_bind_group(&BindGroupDescriptor {
            label: Some("tessera text atlas bind group"),
            layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(color_view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(mask_view),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    pub(crate) fn trim(&mut self) {
        self.mask.trim();
        self.color.trim();
    }

    fn rebuild_bind_group(&mut self, device: &Device) {
        self.bind_group = Self::create_atlas_bind_group(
            device,
            &self.atlas_layout,
            &self.color.view,
            &self.mask.view,
            &self.sampler,
        );
    }

    fn inner_mut(&mut self, content_type: ContentType) -> &mut InnerAtlas {
        match content_type {
            ContentType::Color => &mut self.color,
            ContentType::Mask => &mut self.mask,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn get_or_insert(
        &mut self,
        device: &Device,
        queue: &Queue,
        key: GlyphCacheKey,
        font_data: &FontData,
        glyph_id: u32,
        font_size: f32,
        coords: &[NormalizedCoord],
        offset: (f32, f32),
        skew_deg: f32,
        embolden: bool,
        fg_rgba: [u8; 4],
    ) -> Option<(u16, u16, i16, i16, AtlasSlot)> {
        let mask_gen = self.mask.generation;
        if let Some(details) = self.mask.cache.get_mut(&key) {
            details.last_used = mask_gen;
            return Some((
                details.width,
                details.height,
                details.left,
                details.top,
                details.slot,
            ));
        }
        let color_gen = self.color.generation;
        if let Some(details) = self.color.cache.get_mut(&key) {
            details.last_used = color_gen;
            return Some((
                details.width,
                details.height,
                details.left,
                details.top,
                details.slot,
            ));
        }

        let hint_key = HintingCacheKey {
            font_id: key.font_id,
            font_index: key.font_index,
            font_size_bits: key.font_size_bits,
            coords_hash: key.coords_hash,
        };
        let hinting = if let Some(cached) = self.hinting_cache.get(&hint_key) {
            cached.as_ref()
        } else {
            let instance = rasterizer::create_hinting_instance(font_data, font_size, coords);
            self.hinting_cache.put(hint_key, instance);
            self.hinting_cache
                .peek(&hint_key)
                .and_then(|cached| cached.as_ref())
        };
        let rasterized = rasterizer::rasterize_glyph_with_hinting(
            font_data, glyph_id, font_size, coords, offset, skew_deg, embolden, fg_rgba, hinting,
        )?;

        if rasterized.width == 0 || rasterized.height == 0 {
            let inner = &mut self.mask;
            let entry = GlyphDetails {
                width: 0,
                height: 0,
                left: 0,
                top: 0,
                slot: AtlasSlot::Empty,
                alloc_id: None,
                last_used: inner.generation,
            };
            inner.cache.put(key, entry);
            return Some((0, 0, 0, 0, AtlasSlot::Empty));
        }

        let mut grew = false;
        let allocation = loop {
            let inner = self.inner_mut(rasterized.content_type);
            if let Some(alloc) = inner.try_allocate(
                usize::from(rasterized.width),
                usize::from(rasterized.height),
            ) {
                break alloc;
            }
            if !inner.grow(device, queue) {
                return None;
            }
            grew = true;
        };
        if grew {
            self.rebuild_bind_group(device);
        }

        let inner = self.inner_mut(rasterized.content_type);
        let min = allocation.rectangle.min;
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &inner.texture,
                mip_level: 0,
                origin: Origin3d {
                    x: min.x as u32,
                    y: min.y as u32,
                    z: 0,
                },
                aspect: TextureAspect::All,
            },
            &rasterized.data,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(u32::from(rasterized.width) * inner.channels as u32),
                rows_per_image: None,
            },
            Extent3d {
                width: u32::from(rasterized.width),
                height: u32::from(rasterized.height),
                depth_or_array_layers: 1,
            },
        );

        let slot = AtlasSlot::InAtlas {
            x: min.x as u16,
            y: min.y as u16,
            content_type: rasterized.content_type,
        };
        inner.cache.put(
            key,
            GlyphDetails {
                width: rasterized.width,
                height: rasterized.height,
                left: rasterized.left,
                top: rasterized.top,
                slot,
                alloc_id: Some(allocation.id),
                last_used: inner.generation,
            },
        );
        Some((
            rasterized.width,
            rasterized.height,
            rasterized.left,
            rasterized.top,
            slot,
        ))
    }
}

/// Per-batch vertex and viewport buffer reused across frames.
pub(crate) struct TextBatchRenderer {
    vertices: Vec<GlyphVertex>,
    vertex_buffer: Buffer,
    vertex_capacity: u64,
    params_buffer: Buffer,
    params_bind_group: BindGroup,
    params: ViewportParams,
}

fn scaled_glyph_font_size(run_font_size: f32, area_scale: f32) -> Option<f32> {
    if !run_font_size.is_finite()
        || run_font_size <= 0.0
        || !area_scale.is_finite()
        || area_scale <= 0.0
    {
        return None;
    }
    // Quantize to 26.6 fixed-point (1/64 px, matching skrifa's internal Size
    // precision) so sub-pixel touch jitter during interactive scale gestures
    // reuses cached atlas glyphs.
    let quantized = (run_font_size * area_scale * 64.0).round() * (1.0 / 64.0);
    (quantized.is_finite() && quantized > 0.0).then_some(quantized)
}

impl TextBatchRenderer {
    const INITIAL_VERTEX_BYTES: u64 = 4096;

    pub(crate) fn new(device: &Device, atlas: &GlyphAtlas) -> Self {
        let vertex_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("tessera text vertices"),
            size: Self::INITIAL_VERTEX_BYTES,
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let params = ViewportParams {
            screen_resolution: [1, 1],
            _pad: [0, 0],
        };
        let params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("tessera text viewport params"),
            contents: bytemuck::bytes_of(&params),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        });
        let params_bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("tessera text uniforms bind group"),
            layout: &atlas.uniforms_layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: params_buffer.as_entire_binding(),
            }],
        });
        Self {
            vertices: Vec::new(),
            vertex_buffer,
            vertex_capacity: Self::INITIAL_VERTEX_BYTES,
            params_buffer,
            params_bind_group,
            params,
        }
    }

    pub(crate) fn update_viewport(&mut self, queue: &Queue, width: u32, height: u32) {
        let next = [width.max(1), height.max(1)];
        if self.params.screen_resolution != next {
            self.params.screen_resolution = next;
            queue.write_buffer(&self.params_buffer, 0, bytemuck::bytes_of(&self.params));
        }
    }

    pub(crate) fn prepare<'a>(
        &mut self,
        device: &Device,
        queue: &Queue,
        atlas: &mut GlyphAtlas,
        areas: impl IntoIterator<Item = PreparedTextArea<'a>>,
    ) {
        self.vertices.clear();
        for area in areas {
            let bounds = area.bounds;
            if bounds.right <= bounds.left
                || bounds.bottom <= bounds.top
                || !area.scale.is_finite()
                || area.scale <= 0.0
            {
                continue;
            }
            for line in area.layout.lines() {
                let metrics = line.metrics();
                let line_top = area.top
                    + metrics.block_min_coord.min(metrics.content_block_min_coord) * area.scale;
                let line_bottom = area.top
                    + metrics.block_max_coord.max(metrics.content_block_max_coord) * area.scale;
                if line_bottom < bounds.top as f32 || line_top > bounds.bottom as f32 {
                    continue;
                }
                for item in line.items() {
                    let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                        continue;
                    };
                    let run = glyph_run.run();
                    let Some(font_size) = scaled_glyph_font_size(run.font_size(), area.scale)
                    else {
                        continue;
                    };
                    let font_data = run.font();
                    let coords: SmallVec<[NormalizedCoord; 4]> = run
                        .normalized_coords()
                        .iter()
                        .map(|c| NormalizedCoord::from_bits(c.to_bits()))
                        .collect();
                    let coords_hash = rasterizer::hash_coords(&coords);
                    let synth = run.synthesis();
                    let skew_deg = synth.skew().unwrap_or(0.0);
                    let embolden = synth.embolden();
                    let brush = glyph_run.style().brush;
                    if brush.hidden {
                        continue;
                    }
                    let base_rgba = if !brush.has_color {
                        area.default_color
                    } else {
                        let [r, g, b, a] = brush.rgba;
                        [
                            r,
                            g,
                            b,
                            (f32::from(a) * area.span_opacity).round().clamp(0.0, 255.0) as u8,
                        ]
                    };
                    let packed_color = (u32::from(base_rgba[3]) << 24)
                        | (u32::from(base_rgba[0]) << 16)
                        | (u32::from(base_rgba[1]) << 8)
                        | u32::from(base_rgba[2]);

                    for glyph in glyph_run.positioned_glyphs() {
                        let raw_x = area.left + glyph.x * area.scale;
                        let raw_y = area.top + glyph.y * area.scale;
                        let (gx, x_bin) = SubpixelBin::new(raw_x);
                        let gy = raw_y.round() as i32;
                        let y_bin = SubpixelBin::Zero;
                        let key = GlyphCacheKey::new(
                            font_data,
                            glyph.id,
                            font_size,
                            x_bin,
                            y_bin,
                            coords_hash,
                            skew_deg,
                            embolden,
                            [0, 0, 0, 255],
                        );
                        let Some((gw, gh, left, top, slot)) = atlas.get_or_insert(
                            device,
                            queue,
                            key,
                            font_data,
                            glyph.id,
                            font_size,
                            &coords,
                            (x_bin.as_float(), y_bin.as_float()),
                            skew_deg,
                            embolden,
                            [0, 0, 0, 255],
                        ) else {
                            continue;
                        };
                        let AtlasSlot::InAtlas {
                            x: mut atlas_x,
                            y: mut atlas_y,
                            content_type,
                        } = slot
                        else {
                            continue;
                        };

                        let mut x = gx + i32::from(left);
                        let mut y = gy - i32::from(top);
                        let mut width = i32::from(gw);
                        let mut height = i32::from(gh);

                        let max_x = x + width;
                        let max_y = y + height;
                        if x >= bounds.right
                            || max_x <= bounds.left
                            || y >= bounds.bottom
                            || max_y <= bounds.top
                        {
                            continue;
                        }
                        if x < bounds.left {
                            let shift = bounds.left - x;
                            x = bounds.left;
                            width = max_x - bounds.left;
                            atlas_x = atlas_x.saturating_add(shift as u16);
                        }
                        if x + width > bounds.right {
                            width = bounds.right - x;
                        }
                        if y < bounds.top {
                            let shift = bounds.top - y;
                            y = bounds.top;
                            height = max_y - bounds.top;
                            atlas_y = atlas_y.saturating_add(shift as u16);
                        }
                        if y + height > bounds.bottom {
                            height = bounds.bottom - y;
                        }
                        if width <= 0 || height <= 0 {
                            continue;
                        }

                        self.vertices.push(GlyphVertex {
                            pos: [x, y],
                            dim: [width as u16, height as u16],
                            uv: [atlas_x, atlas_y],
                            color: packed_color,
                            content_type_with_srgb: [content_type as u16, 1],
                            depth: 0.0,
                        });
                    }
                }
            }
        }

        if self.vertices.is_empty() {
            return;
        }
        let raw = bytemuck::cast_slice(&self.vertices);
        let needed = raw.len() as u64;
        if needed <= self.vertex_capacity {
            queue.write_buffer(&self.vertex_buffer, 0, raw);
        } else {
            let new_capacity = needed.next_power_of_two().max(Self::INITIAL_VERTEX_BYTES);
            self.vertex_buffer.destroy();
            self.vertex_buffer = device.create_buffer(&BufferDescriptor {
                label: Some("tessera text vertices"),
                size: new_capacity,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.vertex_capacity = new_capacity;
            queue.write_buffer(&self.vertex_buffer, 0, raw);
        }
    }

    pub(crate) fn render(&self, atlas: &GlyphAtlas, pass: &mut RenderPass<'_>) {
        if self.vertices.is_empty() {
            return;
        }
        pass.set_pipeline(&atlas.pipeline);
        pass.set_bind_group(0, &atlas.bind_group, &[]);
        pass.set_bind_group(1, &self.params_bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.draw(0..4, 0..self.vertices.len() as u32);
    }
}

#[cfg(test)]
mod tests {
    use super::scaled_glyph_font_size;

    #[test]
    fn scaled_glyph_font_size_tracks_transform_scale_and_coalesces_subpixel_jitter() {
        assert_eq!(scaled_glyph_font_size(56.0, 1.0), Some(56.0));
        assert_eq!(scaled_glyph_font_size(56.0, 0.625), Some(35.0));
        assert_eq!(scaled_glyph_font_size(32.0, 1.5), Some(48.0));

        let base = scaled_glyph_font_size(56.0, 0.8).expect("valid scaled font size");
        assert!((base - 44.8).abs() <= 1.0 / 128.0);
        assert_eq!(scaled_glyph_font_size(56.0, 0.800_05), Some(base));

        for invalid in [0.0, -0.5, f32::NAN, f32::INFINITY, 1.0e-5] {
            assert_eq!(scaled_glyph_font_size(56.0, invalid), None);
            assert_eq!(scaled_glyph_font_size(invalid, 0.8), None);
        }
    }
}
