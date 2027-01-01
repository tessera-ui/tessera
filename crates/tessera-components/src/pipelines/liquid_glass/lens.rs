use std::collections::HashMap;

use glam::{IVec4, Vec4};
use tessera_ui::{
    Px,
    render::{
        DrawBlendSpace, DrawCommand, DrawContext, DrawGeometry, DrawPreparationContext, DrawRegion,
        DrawablePipeline, FrameContext, PaddingRect, SampleRegion, ScratchFit, ScratchTexture,
        ScratchTextureDescriptor,
    },
    wgpu,
};

use super::{
    LiquidGlassCommand, LiquidGlassElement, LiquidGlassMaterial, ToneMatrix,
    params::{self, GlassParams},
    shared::{BackdropParams, GlassTextures, Shared},
};

/// Extent of the lens shading and its shadow beyond the lens, in points.
const REACH: f32 = 24.0;

/// Glass shading of the lens body; it samples a full-resolution backdrop without blur.
const BODY: LiquidGlassMaterial = LiquidGlassMaterial {
    margin: 2.0,
    field_extent: 8.062_464,
    inner_refraction: [-4.65, 3.1],
    outer_refraction: [0.0, 0.0],
    refraction_distance: [-1.0, 0.0],
    refraction_opacity: 0.0,
    blur_radius: 0.0,
    blur_opacity: [0.0; 4],
    blur_distance: [-10.0, 0.0, 0.0, 0.0],
    blur_fill_radius: 0.0,
    blur_fill: [0.0; 3],
    face: ToneMatrix {
        white: 1.0,
        black: 0.0,
        saturation: 1.0,
        fill: [1.0, 1.0, 1.0, 0.0],
    },
    face_rows: None,
    face_max_luma: 1.0,
    face_opacity: 1.0,
    shadow: ToneMatrix {
        white: 0.0,
        black: 0.0,
        saturation: 1.0,
        fill: [0.0, 0.0, 0.0, 1.0],
    },
    shadow_opacity: 0.001,
    shadow_radius: 8.0,
    shadow_offset: 7.0,
    ring: [8.0, 4.0, 3.0, 0.1, 0.0],
    highlight: [std::f32::consts::FRAC_PI_2, 1.0, 2.094_395, 0.5, -1.0, -0.3],
    clamp: 0.0,
    vibrant: [
        [1.1202, -0.1894, -0.019, 0.0, 0.1471],
        [-0.0563, 0.9871, -0.0191, 0.0, 0.1471],
        [-0.0563, -0.1893, 1.1574, 0.0, 0.1471],
        [0.0, 0.0, 0.0, 1.0, 0.0],
    ],
};

/// Optical displacement, magnification, chromatic dispersion, and shadow settings for a
/// [`LiquidLensCommand`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LiquidLensOptics {
    pub displacement_height: f32,
    pub displacement_strength: f32,
    pub magnification: f32,
    pub aberration_strength: f32,
    pub aberration_offset: f32,
    pub edge_start: f32,
    pub shadow_opacity: f32,
    pub shadow_radius: f32,
    pub shadow_offset: f32,
}

impl Default for LiquidLensOptics {
    fn default() -> Self {
        Self {
            displacement_height: 31.0,
            displacement_strength: 7.75,
            magnification: 0.0,
            aberration_strength: 1.631_579,
            aberration_offset: 17.222_22,
            edge_start: -6.2,
            shadow_opacity: 0.001,
            shadow_radius: 8.0,
            shadow_offset: 7.0,
        }
    }
}

impl LiquidLensOptics {
    /// Calibrated optics matching the native iOS floating tab bar Liquid Glass lens.
    ///
    /// `lift` scales displacement, magnification, and chromatic dispersion smoothly to zero as the
    /// lens settles so the background and lens interior never double-expose during fade-out.
    pub(crate) fn floating_tab(dark: bool, lift: f32) -> Self {
        let strength = lift.clamp(0.0, 1.0);
        Self {
            displacement_height: 36.0,
            displacement_strength: 18.0 * strength,
            magnification: 0.095 * strength,
            aberration_strength: 4.8 * strength,
            aberration_offset: 22.0,
            edge_start: -10.5,
            shadow_opacity: (if dark { 0.22 } else { 0.11 }) * strength,
            shadow_radius: 10.0,
            shadow_offset: 1.5,
        }
    }

    /// Calibrated optics matching native iOS slider thumb Liquid Glass lenses.
    ///
    /// Keeps the centered track flat and full-height while adding an achromatic inward meniscus
    /// flare along the outer rim and a clean bottom drop shadow without leaking above the top edge.
    pub(crate) fn slider_thumb(dark: bool, lift: f32) -> Self {
        let strength = lift.clamp(0.0, 1.0);
        Self {
            displacement_height: 8.0,
            displacement_strength: -9.0 * strength,
            magnification: 0.0,
            aberration_strength: 0.0,
            aberration_offset: 18.0,
            edge_start: -6.2,
            shadow_opacity: (if dark { 0.20 } else { 0.08 }) * strength,
            shadow_radius: 6.5,
            shadow_offset: 7.0,
        }
    }

    /// Calibrated optics matching native iOS switch thumb Liquid Glass lenses.
    ///
    /// `lift` scales displacement, magnification, dispersion, and drop shadow smoothly to zero
    /// during release so the resting thumb and lifted lens never double-expose.
    pub(crate) fn control_thumb(dark: bool, lift: f32) -> Self {
        let strength = lift.clamp(0.0, 1.0);
        Self {
            displacement_height: 32.0,
            displacement_strength: 15.0 * strength,
            magnification: 0.08 * strength,
            aberration_strength: 3.4 * strength,
            aberration_offset: 18.0,
            edge_start: -8.5,
            shadow_opacity: (if dark { 0.20 } else { 0.12 }) * strength,
            shadow_radius: 8.5,
            shadow_offset: 3.0,
        }
    }

    /// Calibrated optics matching native iOS segmented control and floating capsule lenses.
    ///
    /// `displacement_height` stays shallower than half the capsule lens height so centered text
    /// remains optically flat and sharp while the outer rim refracts and disperses. `lift` scales
    /// displacement, magnification, dispersion, and drop shadow smoothly to zero during settle so
    /// the capsule text never ghosts across the lens edge.
    pub(crate) fn capsule_control(dark: bool, lift: f32) -> Self {
        let strength = lift.clamp(0.0, 1.0);
        Self {
            displacement_height: 10.5,
            displacement_strength: 10.5 * strength,
            magnification: 0.045 * strength,
            aberration_strength: 4.0 * strength,
            aberration_offset: 11.0,
            edge_start: -7.5,
            shadow_opacity: (if dark { 0.22 } else { 0.11 }) * strength,
            shadow_radius: 9.0,
            shadow_offset: 2.0,
        }
    }
}

/// Draw command for a pressed control rendered as a refracting lens.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LiquidLensCommand {
    /// Lens rectangle in local points.
    pub element: LiquidGlassElement,
    pub pixels_per_point: f32,
    pub opacity: f32,
    pub optics: LiquidLensOptics,
}

impl LiquidLensCommand {
    fn reach_dp(&self) -> f32 {
        if self.optics.shadow_opacity > 0.005 {
            REACH.max(self.optics.shadow_radius * 2.4 + self.optics.shadow_offset.abs() + 2.0)
        } else {
            REACH
        }
    }

    fn padding(&self) -> Px {
        Px((self.reach_dp() * self.pixels_per_point).ceil() as i32)
    }

    fn glass(&self) -> LiquidGlassCommand {
        let mut material = BODY;
        material.shadow_opacity = self.optics.shadow_opacity;
        material.shadow_radius = self.optics.shadow_radius;
        material.shadow_offset = self.optics.shadow_offset;
        if self.optics.shadow_opacity > 0.005 {
            material.field_extent = BODY
                .field_extent
                .max(self.optics.shadow_radius * 2.4 + self.optics.shadow_offset.abs());
        }
        LiquidGlassCommand {
            material,
            elements: vec![self.element],
            smoothness: 0.0,
            pixels_per_point: self.pixels_per_point,
            opacity: self.opacity,
            dark: false,
        }
    }
}

impl DrawCommand for LiquidLensCommand {
    fn supports_partial_redraw(&self) -> bool {
        true
    }

    fn blend_space(&self) -> DrawBlendSpace {
        DrawBlendSpace::Srgb
    }

    fn samples_scene_in_srgb_blend(&self) -> bool {
        true
    }

    fn draw_region(&self) -> DrawRegion {
        DrawRegion::PaddedLocal(PaddingRect::uniform(self.padding()))
    }

    fn sample_region(&self) -> Option<SampleRegion> {
        Some(SampleRegion::uniform_padding_local(self.padding() + Px(2)))
    }

    fn apply_opacity(&mut self, opacity: f32) {
        self.opacity *= opacity.clamp(0.0, 1.0);
    }
}

struct Prepared {
    original: ScratchTexture,
    body: ScratchTexture,
    params: GlassParams,
}

pub(crate) struct LiquidLensPipeline {
    shared: Shared,
    copy: wgpu::ComputePipeline,
    copy_srgb: Option<wgpu::ComputePipeline>,
    displace: wgpu::RenderPipeline,
    background: wgpu::RenderPipeline,
    lens: wgpu::RenderPipeline,
    lens_srgb: Option<wgpu::RenderPipeline>,
    prepared: HashMap<(usize, [u32; 2], u32), Prepared>,
}

fn key(command: &LiquidLensCommand, geometry: DrawGeometry) -> (usize, [u32; 2], u32) {
    let origin = geometry.window_origin();
    (
        std::ptr::from_ref(command) as usize,
        [origin.x.to_bits(), origin.y.to_bits()],
        geometry.local_to_window.scale().to_bits(),
    )
}

impl LiquidLensPipeline {
    pub fn new(
        gpu: &wgpu::Device,
        pipeline_cache: Option<&wgpu::PipelineCache>,
        config: &wgpu::SurfaceConfiguration,
        srgb_blend_format: Option<wgpu::TextureFormat>,
        sample_count: u32,
    ) -> Self {
        let shared = Shared::new(gpu);
        let lens_srgb = srgb_blend_format.map(|format| {
            shared.render(
                gpu,
                pipeline_cache,
                ["vs_main", "fs_lens_srgb"],
                Some((format, sample_count)),
            )
        });
        let copy_srgb =
            srgb_blend_format.map(|_| shared.compute_copy(gpu, pipeline_cache, "cs_copy_srgb"));
        Self {
            copy: shared.compute_copy(gpu, pipeline_cache, "cs_copy"),
            copy_srgb,
            displace: shared.render(gpu, pipeline_cache, ["vs_region", "fs_lens_displace"], None),
            background: shared.render(
                gpu,
                pipeline_cache,
                ["vs_region", "fs_lens_background"],
                None,
            ),
            lens: shared.render(
                gpu,
                pipeline_cache,
                ["vs_main", "fs_lens"],
                Some((config.format, sample_count)),
            ),
            lens_srgb,
            shared,
            prepared: HashMap::new(),
        }
    }

    fn region_pass(
        &self,
        context: &mut DrawPreparationContext<'_, LiquidLensCommand>,
        pipeline: &wgpu::RenderPipeline,
        params: &GlassParams,
        elements: &params::Elements,
        source: &wgpu::TextureView,
        output: &wgpu::TextureView,
    ) {
        let (bindings, offsets) = self.shared.bindings(
            context.graphics,
            params,
            elements,
            GlassTextures {
                surface: source,
                scene: source,
                original: source,
            },
        );
        let mut pass = context
            .encoder
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("liquid lens region"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: output,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        pass.set_viewport(0.0, 0.0, params.levels[0].z, params.levels[0].w, 0.0, 1.0);
        pass.set_scissor_rect(0, 0, params.levels[0].z as u32, params.levels[0].w as u32);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bindings, &offsets);
        pass.draw(0..6, 0..1);
    }

    fn prepare_lens(
        &self,
        context: &mut DrawPreparationContext<'_, LiquidLensCommand>,
    ) -> Prepared {
        let command = context.command.clone();
        let scale = command.pixels_per_point * context.geometry.local_to_window.scale();
        let origin = context.geometry.window_origin();
        let target = [context.target_size.width.0, context.target_size.height.0];
        let reach = command.reach_dp() * scale;
        let element = command.element;
        let x0 = ((origin.x + element.x * scale - reach).floor() as i32).max(0);
        let y0 = ((origin.y + element.y * scale - reach).floor() as i32).max(0);
        let x1 =
            ((origin.x + (element.x + element.width) * scale + reach).ceil() as i32).min(target[0]);
        let y1 = ((origin.y + (element.y + element.height) * scale + reach).ceil() as i32)
            .min(target[1]);
        let size = [(x1 - x0).max(1), (y1 - y0).max(1)];
        let lease = |context: &mut DrawPreparationContext<'_, LiquidLensCommand>, usage| {
            context.graphics.scratch_texture(ScratchTextureDescriptor {
                width: size[0] as u32,
                height: size[1] as u32,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | usage,
                sample_count: 1,
                mip_level_count: 1,
                fit: ScratchFit::Approx,
            })
        };
        let original = lease(context, wgpu::TextureUsages::STORAGE_BINDING);
        let displaced = lease(context, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let body = lease(context, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let scene = [context.scene_rect.x.0, context.scene_rect.y.0];
        self.shared.dispatch_copy(
            context.graphics,
            context.encoder,
            self.copy_srgb.as_ref().unwrap_or(&self.copy),
            &BackdropParams {
                region: IVec4::new(x0, y0, 0, 0),
                capture: IVec4::ZERO,
                scene: IVec4::new(scene[0], scene[1], 0, 0),
                levels: IVec4::ZERO,
                sizes: IVec4::new(0, 0, size[0], size[1]),
            },
            context.scene_texture_view,
            &original,
            size,
        );

        let glass = command.glass();
        let mut params = params::material_params(&glass, scale);
        params.origin_scale = Vec4::new(origin.x, origin.y, scale, command.opacity);
        params.target_scene = Vec4::new(target[0] as f32, target[1] as f32, x0 as f32, y0 as f32);
        params.draw_rect = Vec4::new(x0 as f32, y0 as f32, x1 as f32, y1 as f32);
        params.surface = Vec4::new(0.0, 0.0, 1.0, 0.0);
        params.levels[0] = Vec4::new(0.0, 0.0, size[0] as f32, size[1] as f32);
        params.sampling = Vec4::new(scale, 0.0, 0.0, 0.0);
        let optics = command.optics;
        params.lens_displacement = Vec4::new(
            optics.displacement_height,
            1.0,
            optics.displacement_strength * scale,
            optics.magnification,
        );
        params.lens_aberration = Vec4::new(
            optics.aberration_strength,
            f32::MAX,
            optics.aberration_offset,
            0.0,
        );
        let angle = -std::f32::consts::PI / 12.0;
        params.lens_directions = Vec4::new(angle.cos(), angle.sin(), 1.0, 0.0);
        params.lens_edge = Vec4::new(optics.edge_start, 0.0, 1.0, 0.0);
        let elements = params::element_data(&glass);
        self.region_pass(
            context,
            &self.displace,
            &params,
            &elements,
            &original,
            &displaced,
        );
        self.region_pass(
            context,
            &self.background,
            &params,
            &elements,
            &displaced,
            &body,
        );
        Prepared {
            original,
            body,
            params,
        }
    }
}

impl DrawablePipeline<LiquidLensCommand> for LiquidLensPipeline {
    fn prepare(&mut self, context: &mut DrawPreparationContext<'_, LiquidLensCommand>) {
        let prepared = self.prepare_lens(context);
        self.prepared
            .insert(key(context.command, context.geometry), prepared);
    }

    fn end_frame(&mut self, _: &FrameContext<'_>) {
        self.prepared.clear();
    }

    fn draw(&mut self, context: &mut DrawContext<LiquidLensCommand>) {
        for &(command, geometry) in context.commands {
            let Some(prepared) = self.prepared.get(&key(command, geometry)) else {
                continue;
            };
            let (bindings, offsets) = self.shared.bindings(
                context.graphics,
                &prepared.params,
                &params::element_data(&command.glass()),
                GlassTextures {
                    surface: &prepared.body,
                    scene: &prepared.body,
                    original: &prepared.original,
                },
            );
            context
                .render_pass
                .set_pipeline(self.lens_srgb.as_ref().unwrap_or(&self.lens));
            context.render_pass.set_bind_group(0, &bindings, &offsets);
            context.render_pass.draw(0..6, 0..1);
        }
    }
}
