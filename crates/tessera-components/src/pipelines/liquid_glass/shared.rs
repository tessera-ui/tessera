use encase::{ShaderSize, ShaderType, StorageBuffer, UniformBuffer, internal::WriteInto};
use glam::IVec4;
use smallvec::{SmallVec, smallvec};
use tessera_ui::{render::GraphicsDevice, wgpu};

use super::params::{Elements, GlassParams};

#[derive(ShaderType)]
pub(super) struct BackdropParams {
    pub region: IVec4,
    pub capture: IVec4,
    pub scene: IVec4,
    pub levels: IVec4,
    pub sizes: IVec4,
}

/// Shader modules, layouts and the sampler shared by the glass and lens pipelines.
pub(super) struct Shared {
    glass_shader: wgpu::ShaderModule,
    glass_layout: wgpu::BindGroupLayout,
    glass_pipeline_layout: wgpu::PipelineLayout,
    backdrop_shader: wgpu::ShaderModule,
    backdrop_layout: wgpu::BindGroupLayout,
    backdrop_pipeline_layout: wgpu::PipelineLayout,
    backdrop_fused_shader: wgpu::ShaderModule,
    backdrop_fused_layout: wgpu::BindGroupLayout,
    backdrop_fused_pipeline_layout: wgpu::PipelineLayout,
    copy_shader: wgpu::ShaderModule,
    copy_layout: wgpu::BindGroupLayout,
    copy_pipeline_layout: wgpu::PipelineLayout,
    empty_surface: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

/// Textures read by one glass or lens draw.
pub(super) struct GlassTextures<'a> {
    pub surface: &'a wgpu::TextureView,
    pub scene: &'a wgpu::TextureView,
    pub original: &'a wgpu::TextureView,
}

fn uniform_bytes<T: ShaderSize + WriteInto>(value: &T) -> SmallVec<[u8; 640]> {
    let mut content: SmallVec<[u8; 640]> = smallvec![0u8; T::SHADER_SIZE.get() as usize];
    UniformBuffer::new(content.as_mut_slice())
        .write(value)
        .expect("liquid glass uniforms");
    content
}

fn storage_bytes<T: ShaderType + WriteInto>(value: &T) -> SmallVec<[u8; 512]> {
    let mut content: SmallVec<[u8; 512]> = smallvec![0u8; value.size().get() as usize];
    StorageBuffer::new(content.as_mut_slice())
        .write(value)
        .expect("liquid glass storage");
    content
}

impl Shared {
    pub fn new(gpu: &wgpu::Device) -> Self {
        let glass_shader = gpu.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid glass"),
            source: wgpu::ShaderSource::Wgsl(include_str!("glass.wgsl").into()),
        });
        let backdrop_shader = gpu.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid glass backdrop"),
            source: wgpu::ShaderSource::Wgsl(include_str!("backdrop.wgsl").into()),
        });
        let backdrop_fused_shader = gpu.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid glass backdrop fused"),
            source: wgpu::ShaderSource::Wgsl(include_str!("backdrop_fused.wgsl").into()),
        });
        let copy_shader = gpu.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("liquid glass copy"),
            source: wgpu::ShaderSource::Wgsl(include_str!("copy.wgsl").into()),
        });
        let texture = |binding, visibility, filterable| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let buffer = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let glass_layout = gpu.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("liquid glass layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | fragment,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: Some(GlassParams::SHADER_SIZE),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: fragment,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: true,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture(2, fragment, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: fragment,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture(4, fragment, false),
                texture(5, fragment, false),
            ],
        });
        let backdrop_layout = gpu.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("liquid glass backdrop layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: Some(BackdropParams::SHADER_SIZE),
                    },
                    count: None,
                },
                texture(1, wgpu::ShaderStages::COMPUTE, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let backdrop_fused_layout =
            gpu.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("liquid glass backdrop fused layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: true,
                            min_binding_size: Some(BackdropParams::SHADER_SIZE),
                        },
                        count: None,
                    },
                    texture(1, wgpu::ShaderStages::COMPUTE, true),
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: wgpu::TextureFormat::Rgba8Unorm,
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: wgpu::TextureFormat::Rgba8Unorm,
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });
        let copy_layout = gpu.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("liquid glass copy layout"),
            entries: &[
                buffer(
                    0,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::BufferBindingType::Uniform,
                ),
                texture(1, wgpu::ShaderStages::COMPUTE, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba16Float,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let layout = |label, bind_group_layout| {
            gpu.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(bind_group_layout)],
                immediate_size: 0,
            })
        };
        let empty_surface = gpu
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("liquid glass empty surface"),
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
        Self {
            glass_pipeline_layout: layout("liquid glass pipeline layout", &glass_layout),
            backdrop_pipeline_layout: layout(
                "liquid glass backdrop pipeline layout",
                &backdrop_layout,
            ),
            backdrop_fused_pipeline_layout: layout(
                "liquid glass backdrop fused pipeline layout",
                &backdrop_fused_layout,
            ),
            copy_pipeline_layout: layout("liquid glass copy pipeline layout", &copy_layout),
            glass_shader,
            glass_layout,
            backdrop_shader,
            backdrop_layout,
            backdrop_fused_shader,
            backdrop_fused_layout,
            copy_shader,
            copy_layout,
            empty_surface,
            sampler: gpu.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("liquid glass sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            }),
        }
    }

    pub fn empty_surface(&self) -> &wgpu::TextureView {
        &self.empty_surface
    }

    /// A render pipeline over glass.wgsl. `sample_count` selects a final UI draw into the
    /// target format; `None` draws into a single-sampled half-float region texture.
    pub fn render(
        &self,
        gpu: &wgpu::Device,
        cache: Option<&wgpu::PipelineCache>,
        entry_points: [&str; 2],
        target: Option<(wgpu::TextureFormat, u32)>,
    ) -> wgpu::RenderPipeline {
        let (format, samples) = target.unwrap_or((wgpu::TextureFormat::Rgba16Float, 1));
        gpu.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry_points[1]),
            layout: Some(&self.glass_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &self.glass_shader,
                entry_point: Some(entry_points[0]),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.glass_shader,
                entry_point: Some(entry_points[1]),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    // The shaders composite over the sampled scene themselves.
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: target.and(tessera_ui::render::ui_stencil_state()),
            multisample: wgpu::MultisampleState {
                count: samples,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache,
        })
    }

    pub fn compute_backdrop(
        &self,
        gpu: &wgpu::Device,
        cache: Option<&wgpu::PipelineCache>,
        entry_point: &str,
    ) -> wgpu::ComputePipeline {
        gpu.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry_point),
            layout: Some(&self.backdrop_pipeline_layout),
            module: &self.backdrop_shader,
            entry_point: Some(entry_point),
            compilation_options: Default::default(),
            cache,
        })
    }

    pub fn compute_backdrop_fused(
        &self,
        gpu: &wgpu::Device,
        cache: Option<&wgpu::PipelineCache>,
        entry_point: &str,
    ) -> wgpu::ComputePipeline {
        gpu.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry_point),
            layout: Some(&self.backdrop_fused_pipeline_layout),
            module: &self.backdrop_fused_shader,
            entry_point: Some(entry_point),
            compilation_options: Default::default(),
            cache,
        })
    }

    pub fn compute_copy(
        &self,
        gpu: &wgpu::Device,
        cache: Option<&wgpu::PipelineCache>,
        entry_point: &str,
    ) -> wgpu::ComputePipeline {
        gpu.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(entry_point),
            layout: Some(&self.copy_pipeline_layout),
            module: &self.copy_shader,
            entry_point: Some(entry_point),
            compilation_options: Default::default(),
            cache,
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_backdrop_in_pass(
        &self,
        graphics: &GraphicsDevice,
        pass: &mut wgpu::ComputePass<'_>,
        uniforms: &BackdropParams,
        source: &wgpu::TextureView,
        destination: &wgpu::TextureView,
        size: [i32; 2],
    ) {
        let buffer = graphics.frame_buffer(wgpu::BufferUsages::UNIFORM, &uniform_bytes(uniforms));
        let (raw_buf, dynamic_offset, binding_size) = buffer.dynamic_binding();
        let bindings = graphics.cached_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("liquid glass backdrop bindings"),
            layout: &self.backdrop_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: raw_buf,
                        offset: 0,
                        size: Some(binding_size),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(destination),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        pass.set_bind_group(0, &bindings, &[dynamic_offset]);
        pass.dispatch_workgroups(
            (size[0] as u32).div_ceil(8),
            (size[1] as u32).div_ceil(8),
            1,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_backdrop_fused_in_pass(
        &self,
        graphics: &GraphicsDevice,
        pass: &mut wgpu::ComputePass<'_>,
        uniforms: &BackdropParams,
        source: &wgpu::TextureView,
        destination: &wgpu::TextureView,
        destination2: &wgpu::TextureView,
        dst1_size: [i32; 2],
    ) {
        let buffer = graphics.frame_buffer(wgpu::BufferUsages::UNIFORM, &uniform_bytes(uniforms));
        let (raw_buf, dynamic_offset, binding_size) = buffer.dynamic_binding();
        let bindings = graphics.cached_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("liquid glass backdrop fused bindings"),
            layout: &self.backdrop_fused_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: raw_buf,
                        offset: 0,
                        size: Some(binding_size),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(destination),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(destination2),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        pass.set_bind_group(0, &bindings, &[dynamic_offset]);
        pass.dispatch_workgroups(
            (dst1_size[0] as u32).div_ceil(16),
            (dst1_size[1] as u32).div_ceil(16),
            1,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_copy(
        &self,
        graphics: &GraphicsDevice,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::ComputePipeline,
        uniforms: &BackdropParams,
        source: &wgpu::TextureView,
        destination: &wgpu::TextureView,
        size: [i32; 2],
    ) {
        let buffer = graphics.frame_buffer(wgpu::BufferUsages::UNIFORM, &uniform_bytes(uniforms));
        let bindings = graphics.cached_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("liquid glass copy bindings"),
            layout: &self.copy_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(destination),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("liquid glass copy"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bindings, &[]);
        pass.dispatch_workgroups(
            (size[0] as u32).div_ceil(8),
            (size[1] as u32).div_ceil(8),
            1,
        );
    }

    pub fn bindings(
        &self,
        graphics: &GraphicsDevice,
        params: &GlassParams,
        elements: &Elements,
        textures: GlassTextures<'_>,
    ) -> (wgpu::BindGroup, [u32; 2]) {
        let uniforms = graphics.frame_buffer(wgpu::BufferUsages::UNIFORM, &uniform_bytes(params));
        let elements = graphics.frame_buffer(wgpu::BufferUsages::STORAGE, &storage_bytes(elements));
        let (u_buf, u_offset, u_size) = uniforms.dynamic_binding();
        let (e_buf, e_offset, e_size) = elements.dynamic_binding();
        let view = wgpu::BindingResource::TextureView;
        let group = graphics.cached_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("liquid glass bindings"),
            layout: &self.glass_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: u_buf,
                        offset: 0,
                        size: Some(u_size),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: e_buf,
                        offset: 0,
                        size: Some(e_size),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: view(textures.surface),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: view(textures.scene),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: view(textures.original),
                },
            ],
        });
        (group, [u_offset, e_offset])
    }
}
