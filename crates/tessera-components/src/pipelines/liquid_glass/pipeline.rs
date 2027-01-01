use std::collections::HashMap;

use glam::{IVec4, Vec4};
use smallvec::SmallVec;
use tessera_ui::{
    render::{
        DrawContext, DrawGeometry, DrawPreparationContext, DrawPreparationPassContext,
        DrawablePipeline, FrameContext, ScratchFit, ScratchTexture, ScratchTextureDescriptor,
    },
    wgpu,
};

use super::{
    LiquidGlassCommand,
    params::{self, GlassParams, MAX_LEVELS},
    shared::{BackdropParams, GlassTextures, Shared},
};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
struct PreparedKey {
    command: usize,
    origin: [u32; 2],
    scale: u32,
}

impl PreparedKey {
    fn new(command: &LiquidGlassCommand, geometry: DrawGeometry) -> Self {
        let origin = geometry.window_origin();
        Self {
            // Equal groups in different draws must not share a backdrop chain.
            command: std::ptr::from_ref(command) as usize,
            origin: [origin.x.to_bits(), origin.y.to_bits()],
            scale: geometry.local_to_window.scale().to_bits(),
        }
    }
}

struct Prepared {
    atlas: Option<ScratchTexture>,
    params: GlassParams,
}

struct PendingChain {
    key: PreparedKey,
    layout: ChainLayout,
    rects: SmallVec<[[i32; 4]; MAX_LEVELS]>,
    scene: [i32; 2],
    target_height: i32,
}

/// Backdrop region and blur chain placement, in pixels from the bottom-left target corner.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ChainLayout {
    region: [i32; 4],
    texels: [i32; 2],
    surface_origin: [i32; 2],
    surface_size: [i32; 2],
    levels: usize,
}

impl ChainLayout {
    fn new(bounds: [f32; 4], margin_px: f32, target: [i32; 2], levels: usize) -> Self {
        let [x0, y0, x1, y1] = bounds;
        let expand = margin_px;
        let rx0 = ((x0 - expand).floor() as i32).max(0);
        let ry0 = ((y0 - expand).floor() as i32).max(0);
        let rx1 = ((x1 + expand).ceil() as i32).min(target[0]);
        let ry1 = ((y1 + expand).ceil() as i32).min(target[1]);
        let texels = [((rx1 - rx0) / 2).max(1), ((ry1 - ry0) / 2).max(1)];
        let align = 1 << levels;
        let reach = (1 << (levels + 1)) - 2;
        let sx0 = (rx0 - reach).div_euclid(align) * align;
        let sy0 = (ry0 - reach).div_euclid(align) * align;
        let offset = [(rx0 - sx0) / 2, (ry0 - sy0) / 2];
        let step = 1 << levels.saturating_sub(1);
        let round = |value: i32| (value + step - 1) / step * step;
        Self {
            region: [rx0, ry0, rx1, ry1],
            texels,
            surface_origin: [sx0, sy0],
            surface_size: [
                round(texels[0] + 2 * offset[0]),
                round(texels[1] + 2 * offset[1]),
            ],
            levels,
        }
    }

    fn capture_offset(&self) -> [i32; 2] {
        [
            (self.region[0] - self.surface_origin[0]) / 2,
            (self.region[1] - self.surface_origin[1]) / 2,
        ]
    }

    /// Logical placement of each mip level: every level sits at the origin with halved dimensions.
    fn level_rects(&self) -> Vec<[i32; 4]> {
        let [w, h] = self.surface_size;
        (0..self.levels)
            .map(|level| [0, 0, (w >> level).max(1), (h >> level).max(1)])
            .collect()
    }

    fn chain_size(&self) -> [u32; 2] {
        [self.surface_size[0] as u32, self.surface_size[1] as u32]
    }
}

pub(crate) struct LiquidGlassPipeline {
    shared: Shared,
    glass: wgpu::RenderPipeline,
    glass_srgb: Option<wgpu::RenderPipeline>,
    base: wgpu::ComputePipeline,
    base_srgb: Option<wgpu::ComputePipeline>,
    base_fused: wgpu::ComputePipeline,
    base_fused_srgb: Option<wgpu::ComputePipeline>,
    downsample: wgpu::ComputePipeline,
    downsample_fused: wgpu::ComputePipeline,
    prepared: HashMap<PreparedKey, Prepared>,
    pending_chains: Vec<PendingChain>,
}

impl LiquidGlassPipeline {
    pub fn new(
        gpu: &wgpu::Device,
        pipeline_cache: Option<&wgpu::PipelineCache>,
        config: &wgpu::SurfaceConfiguration,
        srgb_blend_format: Option<wgpu::TextureFormat>,
        sample_count: u32,
    ) -> Self {
        let shared = Shared::new(gpu);
        let glass_srgb = srgb_blend_format.map(|format| {
            shared.render(
                gpu,
                pipeline_cache,
                ["vs_main", "fs_main_srgb"],
                Some((format, sample_count)),
            )
        });
        let base_srgb =
            srgb_blend_format.map(|_| shared.compute_backdrop(gpu, pipeline_cache, "cs_base_srgb"));
        let base_fused_srgb = srgb_blend_format
            .map(|_| shared.compute_backdrop_fused(gpu, pipeline_cache, "cs_base_2_srgb"));
        Self {
            glass: shared.render(
                gpu,
                pipeline_cache,
                ["vs_main", "fs_main"],
                Some((config.format, sample_count)),
            ),
            glass_srgb,
            base: shared.compute_backdrop(gpu, pipeline_cache, "cs_base"),
            base_srgb,
            base_fused: shared.compute_backdrop_fused(gpu, pipeline_cache, "cs_base_2"),
            base_fused_srgb,
            downsample: shared.compute_backdrop(gpu, pipeline_cache, "cs_downsample"),
            downsample_fused: shared.compute_backdrop_fused(gpu, pipeline_cache, "cs_downsample_2"),
            shared,
            prepared: HashMap::new(),
            pending_chains: Vec::new(),
        }
    }

    fn prepare_chain(
        &self,
        context: &mut DrawPreparationContext<'_, LiquidGlassCommand>,
        key: PreparedKey,
    ) -> (Prepared, Option<PendingChain>) {
        let command = context.command;
        let geometry = context.geometry;
        let scale = command.pixels_per_point * geometry.local_to_window.scale();
        let origin = geometry.window_origin();
        let target = [context.target_size.width.0, context.target_size.height.0];
        let height = target[1] as f32;
        let (min, max) =
            command
                .elements
                .iter()
                .fold(([f32::MAX; 2], [f32::MIN; 2]), |(min, max), element| {
                    (
                        [min[0].min(element.x), min[1].min(element.y)],
                        [
                            max[0].max(element.x + element.width),
                            max[1].max(element.y + element.height),
                        ],
                    )
                });
        let left = origin.x + min[0] * scale;
        let right = origin.x + max[0] * scale;
        let top = origin.y + min[1] * scale;
        let bottom = origin.y + max[1] * scale;
        let scene = [context.scene_rect.x.0, context.scene_rect.y.0];

        let mut glass = params::material_params(command, scale);
        let [pad_top, pad_right, pad_bottom, pad_left] =
            command.draw_padding().map(|side| side * scale);
        glass.origin_scale = Vec4::new(origin.x, origin.y, scale, command.opacity);
        glass.target_scene = Vec4::new(
            target[0] as f32,
            target[1] as f32,
            scene[0] as f32,
            scene[1] as f32,
        );
        glass.draw_rect = Vec4::new(
            (left - pad_left).floor().max(0.0),
            (top - pad_top).floor().max(0.0),
            (right + pad_right).ceil().min(target[0] as f32),
            (bottom + pad_bottom).ceil().min(height),
        );

        if !command.material.needs_backdrop_chain() {
            glass.surface = Vec4::ZERO;
            return (
                Prepared {
                    atlas: None,
                    params: glass,
                },
                None,
            );
        }

        let layout = ChainLayout::new(
            [left, height - bottom, right, height - top],
            (command.material.margin + 2.0) * scale,
            target,
            command.material.levels(scale),
        );
        let rects: SmallVec<[[i32; 4]; MAX_LEVELS]> = layout.level_rects().into();
        let chain_size = layout.chain_size();
        let chain = context.graphics.scratch_texture(ScratchTextureDescriptor {
            width: chain_size[0],
            height: chain_size[1],
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            sample_count: 1,
            mip_level_count: layout.levels as u32,
            fit: ScratchFit::Approx,
        });
        glass.surface = Vec4::new(
            layout.surface_origin[0] as f32,
            layout.surface_origin[1] as f32,
            layout.levels as f32,
            glass.surface.w,
        );
        for (level, rect) in rects.iter().enumerate().take(MAX_LEVELS) {
            glass.levels[level] = Vec4::new(
                rect[0] as f32,
                rect[1] as f32,
                rect[2] as f32,
                rect[3] as f32,
            );
        }
        (
            Prepared {
                atlas: Some(chain),
                params: glass,
            },
            Some(PendingChain {
                key,
                layout,
                rects,
                scene,
                target_height: target[1],
            }),
        )
    }
}

impl DrawablePipeline<LiquidGlassCommand> for LiquidGlassPipeline {
    fn prepare(&mut self, context: &mut DrawPreparationContext<'_, LiquidGlassCommand>) {
        if context.command.elements.is_empty() {
            return;
        }
        let key = PreparedKey::new(context.command, context.geometry);
        let (prepared, pending) = self.prepare_chain(context, key);
        self.prepared.insert(key, prepared);
        if let Some(pending) = pending {
            self.pending_chains.push(pending);
        }
    }

    fn finish_prepare(&mut self, context: &mut DrawPreparationPassContext<'_>) {
        if self.pending_chains.is_empty() {
            return;
        }
        let max_levels = self
            .pending_chains
            .iter()
            .map(|chain| chain.layout.levels)
            .max()
            .unwrap_or(0);
        if max_levels == 0 {
            self.pending_chains.clear();
            return;
        }
        let has_base_fused = self
            .pending_chains
            .iter()
            .any(|chain| chain.layout.levels >= 2);
        let has_base_single = self
            .pending_chains
            .iter()
            .any(|chain| chain.layout.levels == 1);
        {
            let mut pass = context
                .encoder
                .begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("liquid glass backdrop level 0"),
                    timestamp_writes: None,
                });
            if has_base_fused {
                pass.set_pipeline(self.base_fused_srgb.as_ref().unwrap_or(&self.base_fused));
                for pending in &self.pending_chains {
                    if pending.layout.levels < 2 {
                        continue;
                    }
                    let Some(chain) = self
                        .prepared
                        .get(&pending.key)
                        .and_then(|prepared| prepared.atlas.as_ref())
                    else {
                        continue;
                    };
                    let rect0 = pending.rects[0];
                    let rect1 = pending.rects[1];
                    let offset = pending.layout.capture_offset();
                    let uniforms = BackdropParams {
                        region: IVec4::new(
                            pending.layout.region[0],
                            pending.layout.region[1],
                            pending.layout.texels[0],
                            pending.layout.texels[1],
                        ),
                        capture: IVec4::new(offset[0], offset[1], pending.target_height, 0),
                        scene: IVec4::new(pending.scene[0], pending.scene[1], 0, 0),
                        levels: IVec4::new(0, 0, rect1[2], rect1[3]),
                        sizes: IVec4::new(0, 0, rect0[2], rect0[3]),
                    };
                    self.shared.dispatch_backdrop_fused_in_pass(
                        context.graphics,
                        &mut pass,
                        &uniforms,
                        context.scene_texture_view,
                        chain.mip_view(0),
                        chain.mip_view(1),
                        [rect0[2], rect0[3]],
                    );
                }
            }
            if has_base_single {
                pass.set_pipeline(self.base_srgb.as_ref().unwrap_or(&self.base));
                for pending in &self.pending_chains {
                    if pending.layout.levels != 1 {
                        continue;
                    }
                    let Some(chain) = self
                        .prepared
                        .get(&pending.key)
                        .and_then(|prepared| prepared.atlas.as_ref())
                    else {
                        continue;
                    };
                    let rect = pending.rects[0];
                    let offset = pending.layout.capture_offset();
                    let uniforms = BackdropParams {
                        region: IVec4::new(
                            pending.layout.region[0],
                            pending.layout.region[1],
                            pending.layout.texels[0],
                            pending.layout.texels[1],
                        ),
                        capture: IVec4::new(offset[0], offset[1], pending.target_height, 0),
                        scene: IVec4::new(pending.scene[0], pending.scene[1], 0, 0),
                        levels: IVec4::ZERO,
                        sizes: IVec4::new(0, 0, rect[2], rect[3]),
                    };
                    self.shared.dispatch_backdrop_in_pass(
                        context.graphics,
                        &mut pass,
                        &uniforms,
                        context.scene_texture_view,
                        chain.mip_view(0),
                        [rect[2], rect[3]],
                    );
                }
            }
        }
        let mut level = 2;
        while level < max_levels {
            let has_pair = self
                .pending_chains
                .iter()
                .any(|chain| chain.layout.levels > level + 1);
            let has_single = self
                .pending_chains
                .iter()
                .any(|chain| chain.layout.levels == level + 1);
            let mut pass = context
                .encoder
                .begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("liquid glass backdrop downsample"),
                    timestamp_writes: None,
                });
            if has_pair {
                pass.set_pipeline(&self.downsample_fused);
                for pending in &self.pending_chains {
                    if pending.layout.levels <= level + 1 {
                        continue;
                    }
                    let Some(chain) = self
                        .prepared
                        .get(&pending.key)
                        .and_then(|prepared| prepared.atlas.as_ref())
                    else {
                        continue;
                    };
                    let source_rect = pending.rects[level - 1];
                    let rect1 = pending.rects[level];
                    let rect2 = pending.rects[level + 1];
                    let offset = pending.layout.capture_offset();
                    let uniforms = BackdropParams {
                        region: IVec4::new(
                            pending.layout.region[0],
                            pending.layout.region[1],
                            pending.layout.texels[0],
                            pending.layout.texels[1],
                        ),
                        capture: IVec4::new(offset[0], offset[1], pending.target_height, 0),
                        scene: IVec4::new(pending.scene[0], pending.scene[1], 0, 0),
                        levels: IVec4::new(0, 0, rect2[2], rect2[3]),
                        sizes: IVec4::new(source_rect[2], source_rect[3], rect1[2], rect1[3]),
                    };
                    self.shared.dispatch_backdrop_fused_in_pass(
                        context.graphics,
                        &mut pass,
                        &uniforms,
                        chain.mip_view((level - 1) as u32),
                        chain.mip_view(level as u32),
                        chain.mip_view((level + 1) as u32),
                        [rect1[2], rect1[3]],
                    );
                }
            }
            if has_single {
                pass.set_pipeline(&self.downsample);
                for pending in &self.pending_chains {
                    if pending.layout.levels != level + 1 {
                        continue;
                    }
                    let Some(chain) = self
                        .prepared
                        .get(&pending.key)
                        .and_then(|prepared| prepared.atlas.as_ref())
                    else {
                        continue;
                    };
                    let rect = pending.rects[level];
                    let source_rect = pending.rects[level - 1];
                    let offset = pending.layout.capture_offset();
                    let uniforms = BackdropParams {
                        region: IVec4::new(
                            pending.layout.region[0],
                            pending.layout.region[1],
                            pending.layout.texels[0],
                            pending.layout.texels[1],
                        ),
                        capture: IVec4::new(offset[0], offset[1], pending.target_height, 0),
                        scene: IVec4::new(pending.scene[0], pending.scene[1], 0, 0),
                        levels: IVec4::ZERO,
                        sizes: IVec4::new(source_rect[2], source_rect[3], rect[2], rect[3]),
                    };
                    self.shared.dispatch_backdrop_in_pass(
                        context.graphics,
                        &mut pass,
                        &uniforms,
                        chain.mip_view((level - 1) as u32),
                        chain.mip_view(level as u32),
                        [rect[2], rect[3]],
                    );
                }
            }
            level += 2;
        }
        self.pending_chains.clear();
    }

    fn end_frame(&mut self, _: &FrameContext<'_>) {
        self.prepared.clear();
        self.pending_chains.clear();
    }

    fn draw(&mut self, context: &mut DrawContext<LiquidGlassCommand>) {
        for &(command, geometry) in context.commands {
            let Some(prepared) = self.prepared.get(&PreparedKey::new(command, geometry)) else {
                continue;
            };
            let (bindings, offsets) = self.shared.bindings(
                context.graphics,
                &prepared.params,
                &params::element_data(command),
                GlassTextures {
                    surface: prepared
                        .atlas
                        .as_ref()
                        .map_or_else(|| self.shared.empty_surface(), |t| &**t),
                    scene: context.scene_texture_view,
                    original: context.scene_texture_view,
                },
            );
            context
                .render_pass
                .set_pipeline(self.glass_srgb.as_ref().unwrap_or(&self.glass));
            context.render_pass.set_bind_group(0, &bindings, &offsets);
            context.render_pass.draw(0..6, 0..1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ChainLayout;

    #[test]
    fn chain_layout_follows_the_capture_rules() {
        // A 764x40 pt group at 2x whose bottom edge is 910 px above the bottom of a 1600x1040
        // target, with a 16 pt margin and a five-level chain.
        let regular = ChainLayout::new([32.0, 910.0, 1560.0, 990.0], 36.0, [1600, 1040], 5);
        assert_eq!(regular.region, [0, 874, 1596, 1026]);
        assert_eq!(regular.texels, [798, 76]);
        assert_eq!(regular.surface_origin, [-64, 800]);
        assert_eq!(regular.surface_size, [864, 160]);

        let clear = ChainLayout::new([32.0, 430.0, 1560.0, 510.0], 6.0, [1600, 1040], 2);
        assert_eq!(clear.region, [26, 424, 1566, 516]);
        assert_eq!(clear.surface_origin, [20, 416]);
        assert_eq!(clear.surface_size, [776, 54]);
        assert_eq!(clear.level_rects(), vec![[0, 0, 776, 54], [0, 0, 388, 27]]);
    }
}
