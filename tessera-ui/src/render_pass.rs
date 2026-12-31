//! Render pass planning

use std::ops::Range;

use smallvec::SmallVec;

use crate::{
    Px, PxRect,
    render::{Command, ComputeCommand, DrawBlendSpace, DrawCommand, DrawRegion, SampleRegion},
    render_graph::{DrawGeometry, RenderGraphOp},
};

#[derive(Default)]
pub(crate) struct RenderPassGraph<'a> {
    passes: Vec<RenderPassPlan>,
    draws: Vec<DrawOrClip<'a>>,
    computes: Vec<ComputePlanItem<'a>>,
}

#[derive(Clone, Copy, PartialEq)]
enum ClipItem {
    Rect(PxRect),
    Shape(crate::render::ClipRegion),
}

impl ClipItem {
    fn bounds(self) -> PxRect {
        match self {
            Self::Rect(rect) => rect,
            Self::Shape(region) => region.bounds(),
        }
    }
}

struct ScheduledDraw<'a> {
    draw: DrawCommandWithMetadata<'a>,
    clip_path_id: usize,
    visible_draw_rect: PxRect,
    sampling_rect: Option<PxRect>,
}

#[derive(Default)]
struct DrawLayer<'a> {
    draws: Vec<ScheduledDraw<'a>>,
    draw_rects: SmallVec<[PxRect; 16]>,
    sampling_rects: SmallVec<[PxRect; 16]>,
    draw_bounds: Option<PxRect>,
    sampling_bounds: Option<PxRect>,
    reads_scene: bool,
    blend_space: DrawBlendSpace,
    all_srgb_capable: bool,
    after_compute: bool,
    has_internal_overlap: bool,
}

impl<'a> RenderPassGraph<'a> {
    pub(crate) fn build(
        ops: impl IntoIterator<Item = &'a RenderGraphOp>,
        texture_size: wgpu::Extent3d,
        partial_damage: Option<PxRect>,
        srgb_blend_enabled: bool,
    ) -> Self {
        let ops_vec: Vec<&'a RenderGraphOp> = ops.into_iter().collect();
        let target_rect = PxRect::new(
            Px::ZERO,
            Px::ZERO,
            Px(texture_size.width as i32),
            Px(texture_size.height as i32),
        );
        let culled =
            compute_opaque_culling(&ops_vec, texture_size, target_rect, srgb_blend_enabled);
        let mut passes = Vec::new();
        let mut draws = Vec::with_capacity(ops_vec.len());
        let mut computes = Vec::new();
        let mut compute_start = 0usize;
        let mut input_clips: SmallVec<[ClipItem; 8]> = SmallVec::new();
        let mut active_rect_clips: SmallVec<[PxRect; 8]> = SmallVec::new();
        let mut emitted_clips: SmallVec<[ClipItem; 8]> = SmallVec::new();
        let mut segment_layers: Vec<DrawLayer<'a>> = Vec::new();
        let mut clip_paths: Vec<SmallVec<[ClipItem; 4]>> = Vec::new();
        let mut current_clip_path_id: Option<usize> = None;
        let mut segment_after_compute = false;

        for (op_index, op) in ops_vec.into_iter().enumerate() {
            let RenderGraphOp {
                command,
                geometry,
                type_id,
                ..
            } = op;
            let (geometry, type_id) = (*geometry, *type_id);

            match command {
                Command::Draw(cmd) => {
                    if culled[op_index] {
                        continue;
                    }
                    let active_clip = active_rect_clips.last().copied().unwrap_or(target_rect);
                    let draw_rect = extract_draw_rect(cmd.draw_region(), geometry, texture_size);
                    let Some(visible_draw_rect) = draw_rect.intersection(&active_clip) else {
                        continue;
                    };
                    if visible_draw_rect.width <= Px::ZERO || visible_draw_rect.height <= Px::ZERO {
                        continue;
                    }
                    if partial_damage
                        .is_some_and(|damage| visible_draw_rect.intersection(&damage).is_none())
                    {
                        continue;
                    }
                    if flush_compute_pass(&mut passes, &computes, &mut compute_start) {
                        segment_after_compute = true;
                    }

                    let wants_srgb =
                        srgb_blend_enabled && cmd.blend_space() == DrawBlendSpace::Srgb;
                    let can_srgb = srgb_blend_enabled && (wants_srgb || cmd.supports_srgb_blend());
                    let can_linear = !wants_srgb;
                    let sampling_rect = if wants_srgb && !cmd.samples_scene_in_srgb_blend() {
                        None
                    } else {
                        cmd.sample_region().map(|region| {
                            extract_sampling_rect(Some(region), geometry, texture_size)
                        })
                    };
                    let reads_scene = sampling_rect.is_some();
                    if segment_layers
                        .first()
                        .is_some_and(|layer| layer.after_compute)
                        && !reads_scene
                    {
                        flush_draw_layers(
                            &mut passes,
                            &mut draws,
                            &mut segment_layers,
                            &mut clip_paths,
                            &mut current_clip_path_id,
                            &mut emitted_clips,
                            &input_clips,
                            &mut segment_after_compute,
                        );
                    }

                    let clip_path_id = current_clip_path_id.unwrap_or_else(|| {
                        let id = clip_paths
                            .iter()
                            .position(|path| path.as_slice() == input_clips.as_slice())
                            .unwrap_or_else(|| {
                                let id = clip_paths.len();
                                clip_paths.push(SmallVec::from_slice(&input_clips));
                                id
                            });
                        current_clip_path_id = Some(id);
                        id
                    });

                    let mut min_layer = 0usize;
                    for k in (0..segment_layers.len()).rev() {
                        if min_layer > k {
                            break;
                        }
                        let layer = &segment_layers[k];
                        if let Some(sample) = sampling_rect {
                            let conflicts_draw =
                                layer.draw_bounds.is_some_and(|b| !b.is_orthogonal(&sample))
                                    && layer.draw_rects.iter().any(|r| !r.is_orthogonal(&sample));
                            // Read-after-read overlaps are safe: all draws in a
                            // `reads_scene` pass sample the snapshot captured
                            // before the pass begins.
                            if conflicts_draw {
                                min_layer = min_layer.max(k + 1);
                                continue;
                            }
                        }
                        let waw = layer
                            .draw_bounds
                            .is_some_and(|b| !b.is_orthogonal(&visible_draw_rect))
                            && layer
                                .draw_rects
                                .iter()
                                .any(|r| !r.is_orthogonal(&visible_draw_rect));
                        let war = layer
                            .sampling_bounds
                            .is_some_and(|b| !b.is_orthogonal(&visible_draw_rect))
                            && layer
                                .sampling_rects
                                .iter()
                                .any(|s| !s.is_orthogonal(&visible_draw_rect));
                        if waw || war {
                            let can_share_layer = match layer.blend_space {
                                DrawBlendSpace::Srgb => can_srgb,
                                DrawBlendSpace::Linear => can_linear || layer.all_srgb_capable,
                            };
                            if can_share_layer {
                                min_layer = min_layer.max(k);
                            } else {
                                min_layer = min_layer.max(k + 1);
                            }
                        }
                    }

                    let target = segment_layers
                        .iter()
                        .enumerate()
                        .skip(min_layer)
                        .find_map(|(idx, layer)| {
                            let blend_ok = match layer.blend_space {
                                DrawBlendSpace::Srgb => can_srgb,
                                DrawBlendSpace::Linear => {
                                    can_linear || (wants_srgb && layer.all_srgb_capable)
                                }
                            };
                            let compatible = blend_ok
                                && if layer.after_compute {
                                    reads_scene
                                } else {
                                    layer.reads_scene || !reads_scene
                                };
                            compatible.then_some(idx)
                        })
                        .unwrap_or_else(|| {
                            let idx = segment_layers.len();
                            let after_compute = segment_layers.is_empty() && segment_after_compute;
                            segment_after_compute = false;
                            segment_layers.push(DrawLayer {
                                reads_scene,
                                blend_space: if wants_srgb {
                                    DrawBlendSpace::Srgb
                                } else {
                                    DrawBlendSpace::Linear
                                },
                                all_srgb_capable: can_srgb,
                                after_compute,
                                ..DrawLayer::default()
                            });
                            idx
                        });

                    let target_layer = &mut segment_layers[target];
                    if wants_srgb && target_layer.blend_space == DrawBlendSpace::Linear {
                        target_layer.blend_space = DrawBlendSpace::Srgb;
                    }
                    target_layer.all_srgb_capable &= can_srgb;
                    if !target_layer.has_internal_overlap {
                        // Preserve relative order for both write-after-write
                        // draw overlaps and write-after-read overlaps against
                        // an earlier draw's sampling region.
                        let overlaps_draw = target_layer
                            .draw_bounds
                            .is_some_and(|b| !b.is_orthogonal(&visible_draw_rect))
                            && target_layer
                                .draw_rects
                                .iter()
                                .any(|r| !r.is_orthogonal(&visible_draw_rect));
                        let overlaps_sample = target_layer
                            .sampling_bounds
                            .is_some_and(|b| !b.is_orthogonal(&visible_draw_rect))
                            && target_layer
                                .sampling_rects
                                .iter()
                                .any(|s| !s.is_orthogonal(&visible_draw_rect));
                        if overlaps_draw || overlaps_sample {
                            target_layer.has_internal_overlap = true;
                        }
                    }
                    target_layer.draw_rects.push(visible_draw_rect);
                    target_layer.draw_bounds = Some(
                        target_layer
                            .draw_bounds
                            .map_or(visible_draw_rect, |b| b.union(&visible_draw_rect)),
                    );
                    if let Some(rect) = sampling_rect {
                        target_layer.sampling_rects.push(rect);
                        target_layer.sampling_bounds = Some(
                            target_layer
                                .sampling_bounds
                                .map_or(rect, |b| b.union(&rect)),
                        );
                    }
                    target_layer.draws.push(ScheduledDraw {
                        draw: DrawCommandWithMetadata {
                            command: cmd.as_ref(),
                            type_id,
                            geometry,
                            draw_rect,
                        },
                        clip_path_id,
                        visible_draw_rect,
                        sampling_rect,
                    });
                }
                Command::Compute(cmd) => {
                    flush_draw_layers(
                        &mut passes,
                        &mut draws,
                        &mut segment_layers,
                        &mut clip_paths,
                        &mut current_clip_path_id,
                        &mut emitted_clips,
                        &input_clips,
                        &mut segment_after_compute,
                    );
                    let sampling_rect =
                        extract_sampling_rect(Some(cmd.barrier()), geometry, texture_size);
                    let target_rect = extract_target_rect(geometry, texture_size);
                    computes.push(ComputePlanItem {
                        command: cmd.as_ref(),
                        geometry,
                        target_rect,
                        sampling_rect,
                    });
                }
                Command::PlatformView(_) => {
                    if flush_compute_pass(&mut passes, &computes, &mut compute_start) {
                        segment_after_compute = true;
                    }
                    flush_draw_layers(
                        &mut passes,
                        &mut draws,
                        &mut segment_layers,
                        &mut clip_paths,
                        &mut current_clip_path_id,
                        &mut emitted_clips,
                        &input_clips,
                        &mut segment_after_compute,
                    );
                }
                Command::ClipPush(_) | Command::ShapeClipPush(_) | Command::ClipPop => {
                    if flush_compute_pass(&mut passes, &computes, &mut compute_start) {
                        segment_after_compute = true;
                    }
                    match command {
                        Command::ClipPush(rect) => {
                            let item = ClipItem::Rect(*rect);
                            let active_clip =
                                active_rect_clips.last().copied().unwrap_or(target_rect);
                            input_clips.push(item);
                            active_rect_clips.push(
                                active_clip
                                    .intersection(&item.bounds())
                                    .unwrap_or(PxRect::ZERO),
                            );
                        }
                        Command::ShapeClipPush(region) => {
                            let item = ClipItem::Shape(*region);
                            let active_clip =
                                active_rect_clips.last().copied().unwrap_or(target_rect);
                            input_clips.push(item);
                            active_rect_clips.push(
                                active_clip
                                    .intersection(&item.bounds())
                                    .unwrap_or(PxRect::ZERO),
                            );
                        }
                        Command::ClipPop => {
                            input_clips.pop();
                            active_rect_clips.pop();
                        }
                        _ => unreachable!(),
                    }
                    current_clip_path_id = None;
                }
            }
        }

        flush_draw_layers(
            &mut passes,
            &mut draws,
            &mut segment_layers,
            &mut clip_paths,
            &mut current_clip_path_id,
            &mut emitted_clips,
            &input_clips,
            &mut segment_after_compute,
        );
        flush_compute_pass(&mut passes, &computes, &mut compute_start);

        Self {
            passes,
            draws,
            computes,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn passes(&self) -> &[RenderPassPlan] {
        &self.passes
    }

    pub(crate) fn draws(&self) -> &[DrawOrClip<'a>] {
        &self.draws
    }

    pub(crate) fn draws_mut(&mut self) -> &mut [DrawOrClip<'a>] {
        &mut self.draws
    }

    pub(crate) fn computes(&self) -> &[ComputePlanItem<'a>] {
        &self.computes
    }

    pub(crate) fn iter_passes(&self) -> impl Iterator<Item = RenderPassRef<'_, 'a>> {
        self.passes.iter().map(|pass| match pass {
            RenderPassPlan::Draw {
                draws,
                reads_scene,
                blend_space,
            } => RenderPassRef::Draw {
                draws: &self.draws[draws.clone()],
                reads_scene: *reads_scene,
                blend_space: *blend_space,
            },
            RenderPassPlan::Compute(range) => RenderPassRef::Compute(&self.computes[range.clone()]),
        })
    }

    #[cfg(test)]
    pub(crate) fn pass_draws(&self, draws: Range<usize>) -> &[DrawOrClip<'a>] {
        &self.draws[draws]
    }
}

#[derive(Clone, Copy)]
pub(crate) enum RenderPassRef<'p, 'a> {
    Draw {
        draws: &'p [DrawOrClip<'a>],
        reads_scene: bool,
        blend_space: DrawBlendSpace,
    },
    Compute(&'p [ComputePlanItem<'a>]),
}

pub(crate) enum RenderPassPlan {
    /// Draws into the scene; `reads_scene` passes sample the scene first.
    Draw {
        draws: Range<usize>,
        reads_scene: bool,
        blend_space: DrawBlendSpace,
    },
    /// Filters the scene for the draws that sample it next.
    Compute(Range<usize>),
}

pub(crate) struct ComputePlanItem<'a> {
    pub(crate) command: &'a dyn ComputeCommand,
    pub(crate) geometry: DrawGeometry,
    pub(crate) target_rect: PxRect,
    pub(crate) sampling_rect: PxRect,
}

pub(crate) struct DrawCommandWithMetadata<'a> {
    pub(crate) command: &'a dyn DrawCommand,
    pub(crate) type_id: std::any::TypeId,
    pub(crate) geometry: DrawGeometry,
    pub(crate) draw_rect: PxRect,
}

pub(crate) enum DrawOrClip<'a> {
    Draw(DrawCommandWithMetadata<'a>),
    Clip(ClipOps),
}

pub(crate) enum ClipOps {
    Push(PxRect),
    ShapePush {
        region: crate::render::ClipRegion,
        index: u32,
    },
    Pop,
}

fn clamp_rect_to_texture(rect: PxRect, texture_size: wgpu::Extent3d) -> PxRect {
    rect.intersection(&PxRect::new(
        Px::ZERO,
        Px::ZERO,
        Px(texture_size.width as i32),
        Px(texture_size.height as i32),
    ))
    .unwrap_or(PxRect::ZERO)
}

fn extract_sampling_rect(
    barrier: Option<SampleRegion>,
    geometry: DrawGeometry,
    texture_size: wgpu::Extent3d,
) -> PxRect {
    match barrier {
        Some(SampleRegion::Global) => PxRect {
            x: Px(0),
            y: Px(0),
            width: Px(texture_size.width as i32),
            height: Px(texture_size.height as i32),
        },
        Some(SampleRegion::PaddedLocal(sampling)) => clamp_rect_to_texture(
            geometry.padded_window_bounds(sampling).outward(),
            texture_size,
        ),
        Some(SampleRegion::Absolute(rect)) => clamp_rect_to_texture(rect, texture_size),
        None => extract_target_rect(geometry, texture_size),
    }
}

fn extract_draw_rect(
    region: DrawRegion,
    geometry: DrawGeometry,
    texture_size: wgpu::Extent3d,
) -> PxRect {
    match region {
        DrawRegion::Global => PxRect {
            x: Px(0),
            y: Px(0),
            width: Px(texture_size.width as i32),
            height: Px(texture_size.height as i32),
        },
        DrawRegion::PaddedLocal(padding) => clamp_rect_to_texture(
            geometry.padded_window_bounds(padding).outward(),
            texture_size,
        ),
        DrawRegion::Absolute(rect) => clamp_rect_to_texture(rect, texture_size),
    }
}

fn extract_target_rect(geometry: DrawGeometry, texture_size: wgpu::Extent3d) -> PxRect {
    clamp_rect_to_texture(geometry.window_bounds().outward(), texture_size)
}

fn transition_clips(
    draws: &mut Vec<DrawOrClip<'_>>,
    emitted_clips: &mut SmallVec<[ClipItem; 8]>,
    target_clips: &[ClipItem],
) {
    let common = emitted_clips
        .iter()
        .zip(target_clips.iter())
        .take_while(|(a, b)| a == b)
        .count();
    while emitted_clips.len() > common {
        emitted_clips.pop();
        draws.push(DrawOrClip::Clip(ClipOps::Pop));
    }
    for &item in &target_clips[common..] {
        emitted_clips.push(item);
        match item {
            ClipItem::Rect(rect) => draws.push(DrawOrClip::Clip(ClipOps::Push(rect))),
            ClipItem::Shape(region) => {
                draws.push(DrawOrClip::Clip(ClipOps::ShapePush { region, index: 0 }));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn flush_draw_layers<'a>(
    passes: &mut Vec<RenderPassPlan>,
    draws: &mut Vec<DrawOrClip<'a>>,
    segment_layers: &mut Vec<DrawLayer<'a>>,
    clip_paths: &mut Vec<SmallVec<[ClipItem; 4]>>,
    current_clip_path_id: &mut Option<usize>,
    emitted_clips: &mut SmallVec<[ClipItem; 8]>,
    input_clips: &[ClipItem],
    segment_after_compute: &mut bool,
) {
    if segment_layers.is_empty() {
        if emitted_clips.as_slice() != input_clips {
            let start = draws.len();
            transition_clips(draws, emitted_clips, input_clips);
            passes.push(RenderPassPlan::Draw {
                draws: start..draws.len(),
                reads_scene: false,
                blend_space: DrawBlendSpace::Linear,
            });
        }
        clip_paths.clear();
        *current_clip_path_id = None;
        *segment_after_compute = false;
        return;
    }

    // Sort pairwise-disjoint layers and dependency-reorder overlapping layers
    // before emitting so lookahead to the next layer's first clip path is
    // accurate.
    for layer in segment_layers.iter_mut() {
        if !layer.has_internal_overlap && layer.draws.len() > 1 {
            layer
                .draws
                .sort_by_key(|item| (item.clip_path_id, item.draw.type_id));
        } else if layer.draws.len() > 1 && layer.draws.len() <= 256 {
            reorder_overlapping_layer_draws(&mut layer.draws);
        }
    }

    let next_first_clip_ids: SmallVec<[Option<usize>; 8]> = (0..segment_layers.len())
        .map(|idx| {
            segment_layers
                .get(idx + 1)
                .and_then(|next| next.draws.first().map(|item| item.clip_path_id))
        })
        .collect();
    let layer_count = segment_layers.len();
    for (layer_idx, layer) in segment_layers.drain(..).enumerate() {
        let start = draws.len();
        for scheduled in layer.draws {
            let target_clips = clip_paths[scheduled.clip_path_id].as_slice();
            transition_clips(draws, emitted_clips, target_clips);
            draws.push(DrawOrClip::Draw(scheduled.draw));
        }
        if layer_idx + 1 < layer_count {
            if let Some(next_clip_id) = next_first_clip_ids[layer_idx] {
                let next_clips = clip_paths[next_clip_id].as_slice();
                let common = emitted_clips
                    .iter()
                    .zip(next_clips.iter())
                    .take_while(|(a, b)| a == b)
                    .count();
                while emitted_clips.len() > common {
                    emitted_clips.pop();
                    draws.push(DrawOrClip::Clip(ClipOps::Pop));
                }
            }
        } else {
            transition_clips(draws, emitted_clips, input_clips);
        }
        passes.push(RenderPassPlan::Draw {
            draws: start..draws.len(),
            reads_scene: layer.reads_scene,
            blend_space: layer.blend_space,
        });
    }

    clip_paths.clear();
    *current_clip_path_id = None;
    *segment_after_compute = false;
}

/// Reorders draws inside a layer with internal overlaps so compatible draws
/// batch together while strictly preserving relative order for WAW draw
/// overlaps and WAR overlaps against an earlier draw's sampling region.
fn reorder_overlapping_layer_draws(draws: &mut [ScheduledDraw<'_>]) {
    let n = draws.len();
    let mut in_degree: SmallVec<[u16; 64]> = SmallVec::with_capacity(n);
    in_degree.resize(n, 0);
    for i in 0..n {
        let rect_i = draws[i].visible_draw_rect;
        let mut count = 0u16;
        for j in 0..i {
            if !draws[j].visible_draw_rect.is_orthogonal(&rect_i)
                || draws[j]
                    .sampling_rect
                    .is_some_and(|s| !s.is_orthogonal(&rect_i))
            {
                count += 1;
            }
        }
        in_degree[i] = count;
    }

    let mut emitted: SmallVec<[bool; 64]> = SmallVec::with_capacity(n);
    emitted.resize(n, false);
    let mut order: SmallVec<[usize; 64]> = SmallVec::with_capacity(n);
    let mut last_key: Option<(usize, std::any::TypeId)> = None;

    for _ in 0..n {
        let mut same_batch: Option<usize> = None;
        let mut same_clip: Option<usize> = None;
        let mut first_ready: Option<usize> = None;
        for i in 0..n {
            if emitted[i] || in_degree[i] != 0 {
                continue;
            }
            if first_ready.is_none() {
                first_ready = Some(i);
            }
            if let Some((last_clip, last_type)) = last_key {
                let item = &draws[i];
                if item.clip_path_id == last_clip {
                    if item.draw.type_id == last_type {
                        same_batch = Some(i);
                        break;
                    }
                    if same_clip.is_none() {
                        same_clip = Some(i);
                    }
                }
            } else {
                break;
            }
        }
        let chosen = same_batch
            .or(same_clip)
            .or(first_ready)
            .expect("DAG always has a ready draw");
        emitted[chosen] = true;
        let chosen_rect = draws[chosen].visible_draw_rect;
        let chosen_sample = draws[chosen].sampling_rect;
        for k in (chosen + 1)..n {
            if !emitted[k]
                && (!chosen_rect.is_orthogonal(&draws[k].visible_draw_rect)
                    || chosen_sample.is_some_and(|s| !s.is_orthogonal(&draws[k].visible_draw_rect)))
            {
                in_degree[k] -= 1;
            }
        }
        last_key = Some((draws[chosen].clip_path_id, draws[chosen].draw.type_id));
        order.push(chosen);
    }

    // Apply permutation in place using a position map.
    let mut cur_at: SmallVec<[usize; 64]> = (0..n).collect();
    let mut pos_of: SmallVec<[usize; 64]> = (0..n).collect();
    for slot in 0..n {
        let want = order[slot];
        let cur_pos = pos_of[want];
        if cur_pos != slot {
            draws.swap(slot, cur_pos);
            let displaced = cur_at[slot];
            cur_at.swap(slot, cur_pos);
            pos_of[want] = slot;
            pos_of[displaced] = cur_pos;
        }
    }
}

fn flush_compute_pass(
    passes: &mut Vec<RenderPassPlan>,
    computes: &[ComputePlanItem<'_>],
    start: &mut usize,
) -> bool {
    if computes.len() > *start {
        passes.push(RenderPassPlan::Compute(*start..computes.len()));
        *start = computes.len();
        true
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use crate::{PxPosition, PxSize};

    use super::*;

    #[derive(Clone)]
    struct ProbeDraw(bool);

    impl DrawCommand for ProbeDraw {
        fn sample_region(&self) -> Option<SampleRegion> {
            self.0
                .then_some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
        }
        fn apply_opacity(&mut self, _: f32) {}
    }

    fn op(command: Command, sequence_index: usize, x: i32) -> RenderGraphOp {
        RenderGraphOp {
            command,
            type_id: std::any::TypeId::of::<ProbeDraw>(),
            geometry: DrawGeometry::from_position_size(
                PxPosition::new(Px(x), Px(0)),
                PxSize::new(Px(10), Px(10)),
            ),
            opacity: 1.0,
            sequence_index,
        }
    }

    #[test]
    fn clip_state_preserves_sampled_draw_batching() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 100,
            height: 100,
            depth_or_array_layers: 1,
        };
        let clip = PxRect::new(Px(0), Px(0), Px(100), Px(100));
        let ops = vec![
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 0, 0),
            op(Command::ClipPush(clip), 1, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 2, 20),
            op(Command::ClipPop, 3, 0),
            op(Command::ClipPush(clip), 4, 0),
            op(Command::ClipPop, 5, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 6, 50),
        ];
        let plan = RenderPassGraph::build(&ops, target, None, false);
        assert_eq!(
            plan.passes().len(),
            1,
            "clip state must not split nonoverlapping scene samples"
        );
        let RenderPassPlan::Draw { draws, .. } = &plan.passes()[0] else {
            panic!("draw pass");
        };
        assert_eq!(plan.pass_draws(draws.clone()).len(), 5);
        assert!(matches!(
            plan.pass_draws(draws.clone()),
            [
                DrawOrClip::Draw(_),
                DrawOrClip::Draw(_),
                DrawOrClip::Clip(ClipOps::Push(_)),
                DrawOrClip::Draw(_),
                DrawOrClip::Clip(ClipOps::Pop),
            ]
        ));
    }

    #[test]
    fn partial_damage_keeps_clip_transitions_and_only_materializes_intersecting_draws() {
        let target = wgpu::Extent3d {
            width: 100,
            height: 100,
            depth_or_array_layers: 1,
        };
        let damage = PxRect::new(Px(48), Px(0), Px(12), Px(10));
        let ops = [
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(false))), 0, 0),
            op(Command::ClipPush(damage), 1, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(false))), 2, 50),
            op(Command::ClipPop, 3, 0),
        ];
        let plan = RenderPassGraph::build(&ops, target, Some(damage), false);
        let [RenderPassPlan::Draw { draws, .. }] = plan.passes() else {
            panic!("expected one draw pass");
        };
        assert!(matches!(
            plan.pass_draws(draws.clone()),
            [DrawOrClip::Clip(ClipOps::Push(rect)), DrawOrClip::Draw(draw), DrawOrClip::Clip(ClipOps::Pop)]
            if *rect == damage && draw.draw_rect.x == Px(50)
        ));
    }

    #[test]
    fn fractional_draw_and_sample_bounds_round_outwards() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let size = PxSize::new(Px(20), Px(10));
        let position = PxPosition::from_f32_xy(10.25, 10.75);
        let geometry = DrawGeometry::from_position_size(position, size);
        let target = wgpu::Extent3d {
            width: 100,
            height: 100,
            depth_or_array_layers: 1,
        };
        let expected = PxRect::new(Px(10), Px(10), Px(21), Px(11));
        assert_eq!(
            extract_draw_rect(
                DrawRegion::PaddedLocal(crate::render::PaddingRect::ZERO),
                geometry,
                target
            ),
            expected
        );
        assert_eq!(
            extract_sampling_rect(
                Some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO)),
                geometry,
                target
            ),
            expected
        );
        assert_eq!(
            extract_target_rect(DrawGeometry::from_position_size(position, size), target),
            expected
        );
    }

    #[test]
    fn scaled_draw_plan_preserves_local_geometry_and_window_sampling_under_clips() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let geometry = DrawGeometry::new(
            PxSize::new(Px(240), Px(56)),
            crate::LocalToWindow::new(0.625, PxPosition::from_f32_xy(10.25, 20.5))
                .expect("test fixture provides from_f32_xy"),
        );
        let mut draw = op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 1, 0);
        draw.geometry = geometry;
        let ops = [
            op(
                Command::ClipPush(PxRect::new(Px(12), Px(24), Px(4), Px(4))),
                0,
                0,
            ),
            draw,
        ];
        let plan = RenderPassGraph::build(
            &ops,
            wgpu::Extent3d {
                width: 400,
                height: 200,
                depth_or_array_layers: 1,
            },
            None,
            false,
        );
        let draws = || {
            plan.passes().iter().flat_map(|pass| match pass {
                RenderPassPlan::Draw { draws, .. } => plan.pass_draws(draws.clone()),
                RenderPassPlan::Compute(_) => &[],
            })
        };
        assert!(draws().any(|command| {
            matches!(command, DrawOrClip::Clip(ClipOps::Push(rect)) if *rect == PxRect::new(Px(12), Px(24), Px(4), Px(4)))
        }));
        let draw = draws()
            .find_map(|command| match command {
                DrawOrClip::Draw(draw) => Some(draw),
                DrawOrClip::Clip(_) => None,
            })
            .expect("missing native draw");
        assert_eq!(draw.geometry, geometry);
        assert_eq!(draw.geometry.local_size, PxSize::new(Px(240), Px(56)));
        assert_eq!(draw.draw_rect, PxRect::new(Px(10), Px(20), Px(151), Px(36)));
        assert_eq!(
            extract_sampling_rect(
                Some(SampleRegion::uniform_padding_local(Px(4))),
                draw.geometry,
                wgpu::Extent3d {
                    width: 400,
                    height: 200,
                    depth_or_array_layers: 1
                },
            ),
            PxRect::new(Px(7), Px(18), Px(156), Px(40)),
            "sampling must scale local padding and remain independent of draw clipping"
        );
        let absolute = PxRect::new(Px(30), Px(40), Px(50), Px(60));
        assert_eq!(
            extract_sampling_rect(
                Some(SampleRegion::Absolute(absolute)),
                draw.geometry,
                wgpu::Extent3d {
                    width: 400,
                    height: 200,
                    depth_or_array_layers: 1
                },
            ),
            absolute
        );
    }

    #[test]
    fn negative_bounds_do_not_extend_the_opposite_edge() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 100,
            height: 100,
            depth_or_array_layers: 1,
        };
        assert_eq!(
            extract_target_rect(
                DrawGeometry::from_position_size(
                    PxPosition::from_f32_xy(-3.25, -2.5),
                    PxSize::new(Px(20), Px(10))
                ),
                target
            ),
            PxRect::new(Px(0), Px(0), Px(17), Px(8))
        );
        assert_eq!(
            clamp_rect_to_texture(PxRect::new(Px(-5), Px(-2), Px(20), Px(10)), target),
            PxRect::new(Px(0), Px(0), Px(15), Px(8))
        );
    }

    #[derive(Clone)]
    struct ProbeCompute;

    impl ComputeCommand for ProbeCompute {
        fn barrier(&self) -> SampleRegion {
            SampleRegion::Global
        }
    }

    #[test]
    fn non_conflicting_unsampled_draws_share_reads_scene_pass() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 100,
            height: 100,
            depth_or_array_layers: 1,
        };
        let ops = [
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 0, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(false))), 1, 20),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 2, 50),
        ];
        let plan = RenderPassGraph::build(&ops, target, None, false);
        assert_eq!(plan.passes().len(), 1);
        assert!(matches!(
            &plan.passes()[0],
            RenderPassPlan::Draw {
                reads_scene: true,
                ..
            }
        ));
    }

    #[test]
    fn sampled_draw_overlapping_earlier_unsampled_draw_starts_new_pass() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 100,
            height: 100,
            depth_or_array_layers: 1,
        };
        let ops = [
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 0, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(false))), 1, 20),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 2, 20),
        ];
        let plan = RenderPassGraph::build(&ops, target, None, false);
        assert_eq!(plan.passes().len(), 2);
        assert!(matches!(
            &plan.passes()[0],
            RenderPassPlan::Draw {
                reads_scene: true,
                ..
            }
        ));
        assert!(matches!(
            &plan.passes()[1],
            RenderPassPlan::Draw {
                reads_scene: true,
                ..
            }
        ));
    }

    #[test]
    fn compute_output_pass_flushes_before_unsampled_draw() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 100,
            height: 100,
            depth_or_array_layers: 1,
        };
        let ops = [
            op(Command::Compute(std::sync::Arc::new(ProbeCompute)), 0, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 1, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(false))), 2, 20),
        ];
        let plan = RenderPassGraph::build(&ops, target, None, false);
        assert_eq!(plan.passes().len(), 3);
        assert!(matches!(plan.passes()[0], RenderPassPlan::Compute(_)));
        assert!(matches!(
            &plan.passes()[1],
            RenderPassPlan::Draw {
                reads_scene: true,
                ..
            }
        ));
        assert!(matches!(
            &plan.passes()[2],
            RenderPassPlan::Draw {
                reads_scene: false,
                ..
            }
        ));
    }

    #[test]
    fn draws_outside_clip_are_culled() {
        let target = wgpu::Extent3d {
            width: 100,
            height: 100,
            depth_or_array_layers: 1,
        };
        let viewport = PxRect::new(Px(0), Px(0), Px(50), Px(50));
        let shape = crate::render::ClipRegion {
            position: PxPosition::ZERO,
            size: [50.0, 50.0],
            shape: crate::render::ClipShape::RoundedRectangle {
                radii: [8.0; 4],
                exponents: [2.0; 4],
            },
        };
        let ops = [
            op(Command::ClipPush(viewport), 0, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 1, 10),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 2, 80),
            op(Command::ClipPop, 3, 0),
            op(Command::ShapeClipPush(shape), 4, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(false))), 5, 80),
            op(Command::ClipPop, 6, 0),
        ];
        let plan = RenderPassGraph::build(&ops, target, None, false);
        assert_eq!(plan.passes().len(), 1);
        assert_eq!(plan.draws().len(), 3);
        assert!(matches!(
            plan.draws()[0],
            DrawOrClip::Clip(ClipOps::Push(_))
        ));
        assert!(matches!(plan.draws()[1], DrawOrClip::Draw(_)));
        assert!(matches!(plan.draws()[2], DrawOrClip::Clip(ClipOps::Pop)));
    }

    #[test]
    fn disjoint_layered_controls_merge_into_minimal_passes() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 400,
            height: 100,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct FillDraw;
        impl DrawCommand for FillDraw {
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct TextDraw;
        impl DrawCommand for TextDraw {
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        let mut ops = Vec::new();
        let mut seq = 0;
        for card in 0..2 {
            let x0 = card * 200;
            ops.push(RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(ProbeDraw(false))),
                type_id: std::any::TypeId::of::<ProbeDraw>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(x0), Px(0)),
                    PxSize::new(Px(190), Px(50)),
                ),
                opacity: 1.0,
                sequence_index: seq,
            });
            seq += 1;
            ops.push(op(
                Command::ClipPush(PxRect::new(Px(x0), Px(0), Px(190), Px(50))),
                seq,
                0,
            ));
            seq += 1;
            for control in 0..5 {
                let cx = x0 + control * 35;
                ops.push(RenderGraphOp {
                    command: Command::Draw(std::sync::Arc::new(FillDraw)),
                    type_id: std::any::TypeId::of::<FillDraw>(),
                    geometry: DrawGeometry::from_position_size(
                        PxPosition::new(Px(cx), Px(5)),
                        PxSize::new(Px(30), Px(30)),
                    ),
                    opacity: 1.0,
                    sequence_index: seq,
                });
                seq += 1;
                ops.push(RenderGraphOp {
                    command: Command::Draw(std::sync::Arc::new(TextDraw)),
                    type_id: std::any::TypeId::of::<TextDraw>(),
                    geometry: DrawGeometry::from_position_size(
                        PxPosition::new(Px(cx), Px(5)),
                        PxSize::new(Px(30), Px(30)),
                    ),
                    opacity: 1.0,
                    sequence_index: seq,
                });
                seq += 1;
            }
            ops.push(op(Command::ClipPop, seq, 0));
            seq += 1;
        }
        let plan = RenderPassGraph::build(&ops, target, None, false);
        assert_eq!(plan.passes().len(), 3);
        assert!(matches!(
            plan.passes()[0],
            RenderPassPlan::Draw {
                reads_scene: false,
                ..
            }
        ));
        assert!(matches!(
            plan.passes()[1],
            RenderPassPlan::Draw {
                reads_scene: true,
                ..
            }
        ));
        assert!(matches!(
            plan.passes()[2],
            RenderPassPlan::Draw {
                reads_scene: true,
                ..
            }
        ));
    }

    #[test]
    fn overlapping_draws_preserve_painter_order_and_war_hazards() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 100,
            height: 100,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct TaggedDraw {
            id: u8,
            reads: bool,
        }
        impl DrawCommand for TaggedDraw {
            fn sample_region(&self) -> Option<SampleRegion> {
                self.reads
                    .then_some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        let make = |id: u8, reads: bool, seq: usize, x: i32| RenderGraphOp {
            command: Command::Draw(std::sync::Arc::new(TaggedDraw { id, reads })),
            type_id: std::any::TypeId::of::<TaggedDraw>(),
            geometry: DrawGeometry::from_position_size(
                PxPosition::new(Px(x), Px(0)),
                PxSize::new(Px(10), Px(10)),
            ),
            opacity: 1.0,
            sequence_index: seq,
        };
        let ops = [
            make(1, false, 0, 0),
            make(2, true, 1, 0),
            make(3, false, 2, 0),
            make(4, true, 3, 0),
        ];
        let plan = RenderPassGraph::build(&ops, target, None, false);
        let order: Vec<u8> = plan
            .draws()
            .iter()
            .filter_map(|item| match item {
                DrawOrClip::Draw(draw) => draw
                    .command
                    .downcast_ref::<TaggedDraw>()
                    .map(|tagged| tagged.id),
                DrawOrClip::Clip(_) => None,
            })
            .collect();
        assert_eq!(order, [1, 2, 3, 4]);
        assert_eq!(plan.passes().len(), 3);
    }

    #[test]
    fn shape_clips_pop_before_next_layer_when_not_shared() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 100,
            height: 100,
            depth_or_array_layers: 1,
        };
        let shape = crate::render::ClipRegion {
            position: PxPosition::ZERO,
            size: [40.0, 40.0],
            shape: crate::render::ClipShape::RoundedRectangle {
                radii: [8.0; 4],
                exponents: [2.0; 4],
            },
        };
        let ops = [
            op(Command::ShapeClipPush(shape), 0, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 1, 10),
            op(Command::ClipPop, 2, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 3, 10),
        ];
        let plan = RenderPassGraph::build(&ops, target, None, false);
        assert_eq!(plan.passes().len(), 2);
        let RenderPassPlan::Draw { draws: first, .. } = &plan.passes()[0] else {
            panic!("first draw pass");
        };
        assert!(matches!(
            plan.pass_draws(first.clone()),
            [
                DrawOrClip::Clip(ClipOps::ShapePush { .. }),
                DrawOrClip::Draw(_),
                DrawOrClip::Clip(ClipOps::Pop),
            ]
        ));
    }

    #[test]
    fn overlapping_sample_regions_without_draw_conflict_merge_into_one_pass() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 200,
            height: 100,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct PaddedSampleDraw;
        impl DrawCommand for PaddedSampleDraw {
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::uniform_padding_local(Px(16)))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        let make = |seq: usize, x: i32| RenderGraphOp {
            command: Command::Draw(std::sync::Arc::new(PaddedSampleDraw)),
            type_id: std::any::TypeId::of::<PaddedSampleDraw>(),
            geometry: DrawGeometry::from_position_size(
                PxPosition::new(Px(x), Px(20)),
                PxSize::new(Px(20), Px(20)),
            ),
            opacity: 1.0,
            sequence_index: seq,
        };
        // Draw rects [20..40] and [58..78] do not overlap each other's sample
        // rects [4..56] and [42..94], while the two sample rects overlap on
        // [42..56] (pure read-after-read).
        let ops = [make(0, 20), make(1, 58)];
        let plan = RenderPassGraph::build(&ops, target, None, false);
        assert_eq!(plan.passes().len(), 1);
        assert!(matches!(
            plan.passes()[0],
            RenderPassPlan::Draw {
                reads_scene: true,
                ..
            }
        ));
    }

    #[test]
    fn draw_overlapping_earlier_sample_region_preserves_war_layer() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 200,
            height: 100,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct SampledBand(u8);
        impl DrawCommand for SampledBand {
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::uniform_padding_local(Px(16)))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct PlainDraw(u8);
        impl DrawCommand for PlainDraw {
            fn apply_opacity(&mut self, _: f32) {}
        }
        let ops = [
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(PlainDraw(1))),
                type_id: std::any::TypeId::of::<PlainDraw>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(20), Px(20)),
                    PxSize::new(Px(20), Px(20)),
                ),
                opacity: 1.0,
                sequence_index: 0,
            },
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(SampledBand(2))),
                type_id: std::any::TypeId::of::<SampledBand>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(20), Px(20)),
                    PxSize::new(Px(20), Px(20)),
                ),
                opacity: 1.0,
                sequence_index: 1,
            },
            // Drawn inside SampledBand's padded sample rect [4..56] without
            // overlapping [20..40]; must not move ahead of SampledBand.
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(PlainDraw(3))),
                type_id: std::any::TypeId::of::<PlainDraw>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(44), Px(20)),
                    PxSize::new(Px(10), Px(20)),
                ),
                opacity: 1.0,
                sequence_index: 2,
            },
        ];
        let plan = RenderPassGraph::build(&ops, target, None, false);
        let order: Vec<u8> = plan
            .draws()
            .iter()
            .filter_map(|item| match item {
                DrawOrClip::Draw(draw) => draw
                    .command
                    .downcast_ref::<PlainDraw>()
                    .map(|p| p.0)
                    .or_else(|| draw.command.downcast_ref::<SampledBand>().map(|s| s.0)),
                DrawOrClip::Clip(_) => None,
            })
            .collect();
        assert_eq!(order, [1, 2, 3]);
    }

    #[test]
    fn overlapping_layer_coalesces_disjoint_draws_above_background_preserving_order() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 200,
            height: 200,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct Bg;
        impl DrawCommand for Bg {
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct CardB;
        impl DrawCommand for CardB {
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct CardC;
        impl DrawCommand for CardC {
            fn apply_opacity(&mut self, _: f32) {}
        }
        let ops = [
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(Bg)),
                type_id: std::any::TypeId::of::<Bg>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(0), Px(0)),
                    PxSize::new(Px(200), Px(200)),
                ),
                opacity: 1.0,
                sequence_index: 0,
            },
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(CardB)),
                type_id: std::any::TypeId::of::<CardB>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(10), Px(10)),
                    PxSize::new(Px(30), Px(30)),
                ),
                opacity: 1.0,
                sequence_index: 1,
            },
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(CardC)),
                type_id: std::any::TypeId::of::<CardC>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(60), Px(10)),
                    PxSize::new(Px(30), Px(30)),
                ),
                opacity: 1.0,
                sequence_index: 2,
            },
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(CardB)),
                type_id: std::any::TypeId::of::<CardB>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(10), Px(60)),
                    PxSize::new(Px(30), Px(30)),
                ),
                opacity: 1.0,
                sequence_index: 3,
            },
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(CardC)),
                type_id: std::any::TypeId::of::<CardC>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(60), Px(60)),
                    PxSize::new(Px(30), Px(30)),
                ),
                opacity: 1.0,
                sequence_index: 4,
            },
        ];
        let plan = RenderPassGraph::build(&ops, target, None, false);
        assert_eq!(plan.passes().len(), 1);
        let order: Vec<&'static str> = plan
            .draws()
            .iter()
            .filter_map(|item| match item {
                DrawOrClip::Draw(draw) => {
                    if draw.command.downcast_ref::<Bg>().is_some() {
                        Some("Bg")
                    } else if draw.command.downcast_ref::<CardB>().is_some() {
                        Some("B")
                    } else if draw.command.downcast_ref::<CardC>().is_some() {
                        Some("C")
                    } else {
                        None
                    }
                }
                DrawOrClip::Clip(_) => None,
            })
            .collect();
        assert_eq!(order, ["Bg", "B", "B", "C", "C"]);
    }

    #[test]
    fn overlapping_layer_preserves_order_of_overlapping_draws() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 100,
            height: 100,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct TypeA(u8);
        impl DrawCommand for TypeA {
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct TypeB(u8);
        impl DrawCommand for TypeB {
            fn apply_opacity(&mut self, _: f32) {}
        }
        let ops = [
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(TypeA(1))),
                type_id: std::any::TypeId::of::<TypeA>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(10), Px(10)),
                    PxSize::new(Px(40), Px(40)),
                ),
                opacity: 1.0,
                sequence_index: 0,
            },
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(TypeB(2))),
                type_id: std::any::TypeId::of::<TypeB>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(20), Px(20)),
                    PxSize::new(Px(40), Px(40)),
                ),
                opacity: 1.0,
                sequence_index: 1,
            },
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(TypeA(3))),
                type_id: std::any::TypeId::of::<TypeA>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(30), Px(30)),
                    PxSize::new(Px(40), Px(40)),
                ),
                opacity: 1.0,
                sequence_index: 2,
            },
        ];
        let plan = RenderPassGraph::build(&ops, target, None, false);
        let order: Vec<u8> = plan
            .draws()
            .iter()
            .filter_map(|item| match item {
                DrawOrClip::Draw(draw) => draw
                    .command
                    .downcast_ref::<TypeA>()
                    .map(|a| a.0)
                    .or_else(|| draw.command.downcast_ref::<TypeB>().map(|b| b.0)),
                DrawOrClip::Clip(_) => None,
            })
            .collect();
        assert_eq!(order, [1, 2, 3]);
    }

    #[test]
    fn srgb_blend_commands_merge_overlapping_layers_without_scene_reads() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let target = wgpu::Extent3d {
            width: 200,
            height: 200,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct Bg;
        impl DrawCommand for Bg {
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct SrgbFill;
        impl DrawCommand for SrgbFill {
            fn blend_space(&self) -> DrawBlendSpace {
                DrawBlendSpace::Srgb
            }
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct SrgbText;
        impl DrawCommand for SrgbText {
            fn blend_space(&self) -> DrawBlendSpace {
                DrawBlendSpace::Srgb
            }
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        let ops = [
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(Bg)),
                type_id: std::any::TypeId::of::<Bg>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(0), Px(0)),
                    PxSize::new(Px(200), Px(200)),
                ),
                opacity: 1.0,
                sequence_index: 0,
            },
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(SrgbFill)),
                type_id: std::any::TypeId::of::<SrgbFill>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(10), Px(10)),
                    PxSize::new(Px(100), Px(40)),
                ),
                opacity: 1.0,
                sequence_index: 1,
            },
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(SrgbText)),
                type_id: std::any::TypeId::of::<SrgbText>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(20), Px(20)),
                    PxSize::new(Px(60), Px(20)),
                ),
                opacity: 1.0,
                sequence_index: 2,
            },
        ];

        let plan = RenderPassGraph::build(&ops, target, None, true);
        assert_eq!(plan.passes().len(), 2);
        assert!(matches!(
            plan.passes()[0],
            RenderPassPlan::Draw {
                reads_scene: false,
                blend_space: DrawBlendSpace::Linear,
                ..
            }
        ));
        assert!(matches!(
            plan.passes()[1],
            RenderPassPlan::Draw {
                reads_scene: false,
                blend_space: DrawBlendSpace::Srgb,
                ..
            }
        ));

        let fallback = RenderPassGraph::build(&ops, target, None, false);
        assert_eq!(fallback.passes().len(), 3);
        assert!(matches!(
            fallback.passes()[1],
            RenderPassPlan::Draw {
                reads_scene: true,
                blend_space: DrawBlendSpace::Linear,
                ..
            }
        ));
        assert!(matches!(
            fallback.passes()[2],
            RenderPassPlan::Draw {
                reads_scene: true,
                blend_space: DrawBlendSpace::Linear,
                ..
            }
        ));
    }

    #[test]
    fn srgb_sampling_command_merges_with_following_srgb_overlay_draws() {
        let target = wgpu::Extent3d {
            width: 400,
            height: 400,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct SrgbGlass;
        impl DrawCommand for SrgbGlass {
            fn blend_space(&self) -> DrawBlendSpace {
                DrawBlendSpace::Srgb
            }
            fn samples_scene_in_srgb_blend(&self) -> bool {
                true
            }
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct SrgbText;
        impl DrawCommand for SrgbText {
            fn blend_space(&self) -> DrawBlendSpace {
                DrawBlendSpace::Srgb
            }
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }

        let ops = [
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(SrgbGlass)),
                type_id: std::any::TypeId::of::<SrgbGlass>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(10), Px(10)),
                    PxSize::new(Px(120), Px(48)),
                ),
                opacity: 1.0,
                sequence_index: 0,
            },
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(SrgbText)),
                type_id: std::any::TypeId::of::<SrgbText>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(24), Px(20)),
                    PxSize::new(Px(80), Px(24)),
                ),
                opacity: 1.0,
                sequence_index: 1,
            },
        ];

        let plan = RenderPassGraph::build(&ops, target, None, true);
        assert_eq!(plan.passes().len(), 1);
        assert!(matches!(
            plan.passes()[0],
            RenderPassPlan::Draw {
                reads_scene: true,
                blend_space: DrawBlendSpace::Srgb,
                ..
            }
        ));
    }

    #[test]
    fn pure_linear_srgb_capable_commands_stay_in_linear_pass() {
        let target = wgpu::Extent3d {
            width: 400,
            height: 400,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct FlexShape;
        impl DrawCommand for FlexShape {
            fn supports_srgb_blend(&self) -> bool {
                true
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct FlexIcon;
        impl DrawCommand for FlexIcon {
            fn supports_srgb_blend(&self) -> bool {
                true
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        let ops = [
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(FlexShape)),
                type_id: std::any::TypeId::of::<FlexShape>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(0), Px(0)),
                    PxSize::new(Px(200), Px(200)),
                ),
                opacity: 1.0,
                sequence_index: 0,
            },
            RenderGraphOp {
                command: Command::Draw(std::sync::Arc::new(FlexIcon)),
                type_id: std::any::TypeId::of::<FlexIcon>(),
                geometry: DrawGeometry::from_position_size(
                    PxPosition::new(Px(16), Px(16)),
                    PxSize::new(Px(24), Px(24)),
                ),
                opacity: 1.0,
                sequence_index: 1,
            },
        ];
        let plan = RenderPassGraph::build(&ops, target, None, true);
        assert_eq!(plan.passes().len(), 1);
        assert!(matches!(
            plan.passes()[0],
            RenderPassPlan::Draw {
                reads_scene: false,
                blend_space: DrawBlendSpace::Linear,
                ..
            }
        ));
    }

    #[test]
    fn linear_srgb_capable_layers_promote_and_merge_to_two_srgb_passes_with_glass() {
        let target = wgpu::Extent3d {
            width: 400,
            height: 400,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct FlexShape;
        impl DrawCommand for FlexShape {
            fn supports_srgb_blend(&self) -> bool {
                true
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct SrgbFill;
        impl DrawCommand for SrgbFill {
            fn blend_space(&self) -> DrawBlendSpace {
                DrawBlendSpace::Srgb
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct FlexIcon;
        impl DrawCommand for FlexIcon {
            fn supports_srgb_blend(&self) -> bool {
                true
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct SrgbText;
        impl DrawCommand for SrgbText {
            fn blend_space(&self) -> DrawBlendSpace {
                DrawBlendSpace::Srgb
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct SrgbGlass;
        impl DrawCommand for SrgbGlass {
            fn blend_space(&self) -> DrawBlendSpace {
                DrawBlendSpace::Srgb
            }
            fn samples_scene_in_srgb_blend(&self) -> bool {
                true
            }
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }

        let make =
            |cmd: Command, id: std::any::TypeId, seq: usize, x: i32, y: i32, w: i32, h: i32| {
                RenderGraphOp {
                    command: cmd,
                    type_id: id,
                    geometry: DrawGeometry::from_position_size(
                        PxPosition::new(Px(x), Px(y)),
                        PxSize::new(Px(w), Px(h)),
                    ),
                    opacity: 1.0,
                    sequence_index: seq,
                }
            };
        let ops = [
            make(
                Command::Draw(std::sync::Arc::new(FlexShape)),
                std::any::TypeId::of::<FlexShape>(),
                0,
                0,
                0,
                300,
                300,
            ),
            make(
                Command::Draw(std::sync::Arc::new(SrgbFill)),
                std::any::TypeId::of::<SrgbFill>(),
                1,
                10,
                10,
                200,
                60,
            ),
            make(
                Command::Draw(std::sync::Arc::new(FlexIcon)),
                std::any::TypeId::of::<FlexIcon>(),
                2,
                20,
                20,
                24,
                24,
            ),
            make(
                Command::Draw(std::sync::Arc::new(SrgbText)),
                std::any::TypeId::of::<SrgbText>(),
                3,
                50,
                20,
                80,
                24,
            ),
            make(
                Command::Draw(std::sync::Arc::new(SrgbGlass)),
                std::any::TypeId::of::<SrgbGlass>(),
                4,
                10,
                40,
                220,
                60,
            ),
            make(
                Command::Draw(std::sync::Arc::new(FlexIcon)),
                std::any::TypeId::of::<FlexIcon>(),
                5,
                20,
                50,
                24,
                24,
            ),
            make(
                Command::Draw(std::sync::Arc::new(SrgbText)),
                std::any::TypeId::of::<SrgbText>(),
                6,
                50,
                50,
                80,
                24,
            ),
        ];

        let plan = RenderPassGraph::build(&ops, target, None, true);
        assert_eq!(plan.passes().len(), 2);
        assert!(matches!(
            plan.passes()[0],
            RenderPassPlan::Draw {
                reads_scene: false,
                blend_space: DrawBlendSpace::Srgb,
                ..
            }
        ));
        assert!(matches!(
            plan.passes()[1],
            RenderPassPlan::Draw {
                reads_scene: true,
                blend_space: DrawBlendSpace::Srgb,
                ..
            }
        ));
    }

    #[test]
    fn opaque_rect_culls_fully_covered_earlier_draws_including_reads_scene() {
        let target = wgpu::Extent3d {
            width: 400,
            height: 400,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct EarlierGlass;
        impl DrawCommand for EarlierGlass {
            fn blend_space(&self) -> DrawBlendSpace {
                DrawBlendSpace::Srgb
            }
            fn samples_scene_in_srgb_blend(&self) -> bool {
                true
            }
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct OpaqueSheet;
        impl DrawCommand for OpaqueSheet {
            fn apply_opacity(&mut self, _: f32) {}
            fn opaque_rect(&self, geometry: DrawGeometry) -> Option<PxRect> {
                let o = geometry.window_origin();
                let [w, h] = geometry.window_size();
                Some(PxRect::new(
                    Px(o.x as i32),
                    Px(o.y as i32),
                    Px(w as i32),
                    Px(h as i32),
                ))
            }
        }
        let make =
            |cmd: Command, id: std::any::TypeId, seq: usize, x: i32, y: i32, w: i32, h: i32| {
                RenderGraphOp {
                    command: cmd,
                    type_id: id,
                    geometry: DrawGeometry::from_position_size(
                        PxPosition::new(Px(x), Px(y)),
                        PxSize::new(Px(w), Px(h)),
                    ),
                    opacity: 1.0,
                    sequence_index: seq,
                }
            };
        let ops = [
            make(
                Command::Draw(std::sync::Arc::new(EarlierGlass)),
                std::any::TypeId::of::<EarlierGlass>(),
                0,
                50,
                50,
                100,
                100,
            ),
            make(
                Command::Draw(std::sync::Arc::new(OpaqueSheet)),
                std::any::TypeId::of::<OpaqueSheet>(),
                1,
                0,
                0,
                300,
                300,
            ),
        ];
        let plan = RenderPassGraph::build(&ops, target, None, true);
        assert_eq!(plan.passes().len(), 1);
        assert_eq!(plan.draws().len(), 1);
    }

    #[test]
    fn intermediate_reads_scene_keeps_covered_earlier_draw_alive() {
        let target = wgpu::Extent3d {
            width: 400,
            height: 400,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct EarlierDraw;
        impl DrawCommand for EarlierDraw {
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct MidSampler;
        impl DrawCommand for MidSampler {
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct OpaqueSheet;
        impl DrawCommand for OpaqueSheet {
            fn apply_opacity(&mut self, _: f32) {}
            fn opaque_rect(&self, geometry: DrawGeometry) -> Option<PxRect> {
                let o = geometry.window_origin();
                let [w, h] = geometry.window_size();
                Some(PxRect::new(
                    Px(o.x as i32),
                    Px(o.y as i32),
                    Px(w as i32),
                    Px(h as i32),
                ))
            }
        }
        let make =
            |cmd: Command, id: std::any::TypeId, seq: usize, x: i32, y: i32, w: i32, h: i32| {
                RenderGraphOp {
                    command: cmd,
                    type_id: id,
                    geometry: DrawGeometry::from_position_size(
                        PxPosition::new(Px(x), Px(y)),
                        PxSize::new(Px(w), Px(h)),
                    ),
                    opacity: 1.0,
                    sequence_index: seq,
                }
            };
        let ops = [
            make(
                Command::Draw(std::sync::Arc::new(EarlierDraw)),
                std::any::TypeId::of::<EarlierDraw>(),
                0,
                50,
                50,
                100,
                100,
            ),
            make(
                Command::Draw(std::sync::Arc::new(MidSampler)),
                std::any::TypeId::of::<MidSampler>(),
                1,
                50,
                50,
                300,
                100,
            ),
            make(
                Command::Draw(std::sync::Arc::new(OpaqueSheet)),
                std::any::TypeId::of::<OpaqueSheet>(),
                2,
                0,
                0,
                300,
                300,
            ),
        ];
        let plan = RenderPassGraph::build(&ops, target, None, true);
        let draw_count = plan
            .draws()
            .iter()
            .filter(|op| matches!(op, DrawOrClip::Draw(_)))
            .count();
        assert_eq!(draw_count, 3);
    }

    #[test]
    fn sampler_after_opaque_sheet_still_culls_draw_before_sheet() {
        let target = wgpu::Extent3d {
            width: 400,
            height: 400,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct EarlierDraw;
        impl DrawCommand for EarlierDraw {
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct OpaqueSheet;
        impl DrawCommand for OpaqueSheet {
            fn apply_opacity(&mut self, _: f32) {}
            fn opaque_rect(&self, geometry: DrawGeometry) -> Option<PxRect> {
                let o = geometry.window_origin();
                let [w, h] = geometry.window_size();
                Some(PxRect::new(
                    Px(o.x as i32),
                    Px(o.y as i32),
                    Px(w as i32),
                    Px(h as i32),
                ))
            }
        }
        #[derive(Clone)]
        struct TopSampler;
        impl DrawCommand for TopSampler {
            fn sample_region(&self) -> Option<SampleRegion> {
                Some(SampleRegion::PaddedLocal(crate::render::PaddingRect::ZERO))
            }
            fn apply_opacity(&mut self, _: f32) {}
        }
        let make =
            |cmd: Command, id: std::any::TypeId, seq: usize, x: i32, y: i32, w: i32, h: i32| {
                RenderGraphOp {
                    command: cmd,
                    type_id: id,
                    geometry: DrawGeometry::from_position_size(
                        PxPosition::new(Px(x), Px(y)),
                        PxSize::new(Px(w), Px(h)),
                    ),
                    opacity: 1.0,
                    sequence_index: seq,
                }
            };
        let ops = [
            make(
                Command::Draw(std::sync::Arc::new(EarlierDraw)),
                std::any::TypeId::of::<EarlierDraw>(),
                0,
                50,
                50,
                100,
                100,
            ),
            make(
                Command::Draw(std::sync::Arc::new(OpaqueSheet)),
                std::any::TypeId::of::<OpaqueSheet>(),
                1,
                0,
                0,
                300,
                300,
            ),
            make(
                Command::Draw(std::sync::Arc::new(TopSampler)),
                std::any::TypeId::of::<TopSampler>(),
                2,
                50,
                50,
                100,
                100,
            ),
        ];
        let plan = RenderPassGraph::build(&ops, target, None, true);
        let draw_count = plan
            .draws()
            .iter()
            .filter(|op| matches!(op, DrawOrClip::Draw(_)))
            .count();
        assert_eq!(draw_count, 2);
    }

    #[test]
    fn opaque_draw_inside_shape_clip_occludes_inscribed_interior_only() {
        let target = wgpu::Extent3d {
            width: 400,
            height: 400,
            depth_or_array_layers: 1,
        };
        #[derive(Clone)]
        struct UnderDraw;
        impl DrawCommand for UnderDraw {
            fn apply_opacity(&mut self, _: f32) {}
        }
        #[derive(Clone)]
        struct OpaqueRounded;
        impl DrawCommand for OpaqueRounded {
            fn apply_opacity(&mut self, _: f32) {}
            fn opaque_rect(&self, geometry: DrawGeometry) -> Option<PxRect> {
                let o = geometry.window_origin();
                let [w, h] = geometry.window_size();
                Some(PxRect::new(
                    Px(o.x as i32),
                    Px(o.y as i32),
                    Px(w as i32),
                    Px(h as i32),
                ))
            }
        }
        let make =
            |cmd: Command, id: std::any::TypeId, seq: usize, x: i32, y: i32, w: i32, h: i32| {
                RenderGraphOp {
                    command: cmd,
                    type_id: id,
                    geometry: DrawGeometry::from_position_size(
                        PxPosition::new(Px(x), Px(y)),
                        PxSize::new(Px(w), Px(h)),
                    ),
                    opacity: 1.0,
                    sequence_index: seq,
                }
            };
        let shape = crate::render::ClipRegion {
            position: PxPosition::from_f32_xy(0.0, 0.0),
            size: [300.0, 300.0],
            shape: crate::render::ClipShape::ContinuousRoundedRectangle { radii: [80.0; 4] },
        };
        // Corner inset for r=80 is ceil(0.30 * 80) + 2 = 26 px, so safe rect is [26..274, 26..274].
        let ops = [
            make(
                Command::Draw(std::sync::Arc::new(UnderDraw)),
                std::any::TypeId::of::<UnderDraw>(),
                0,
                100,
                100,
                80,
                80,
            ),
            make(
                Command::Draw(std::sync::Arc::new(UnderDraw)),
                std::any::TypeId::of::<UnderDraw>(),
                1,
                0,
                0,
                40,
                40,
            ),
            make(
                Command::ShapeClipPush(shape),
                std::any::TypeId::of::<Command>(),
                2,
                0,
                0,
                300,
                300,
            ),
            make(
                Command::Draw(std::sync::Arc::new(OpaqueRounded)),
                std::any::TypeId::of::<OpaqueRounded>(),
                3,
                0,
                0,
                300,
                300,
            ),
            make(
                Command::ClipPop,
                std::any::TypeId::of::<Command>(),
                4,
                0,
                0,
                0,
                0,
            ),
        ];
        let plan = RenderPassGraph::build(&ops, target, None, true);
        let kept: Vec<Px> = plan
            .draws()
            .iter()
            .filter_map(|op| match op {
                DrawOrClip::Draw(draw) => Some(draw.draw_rect.x),
                DrawOrClip::Clip(_) => None,
            })
            .collect();
        // Interior UnderDraw (x=100) is culled; corner UnderDraw (x=0) and OpaqueRounded stay.
        assert_eq!(kept, vec![Px(0), Px(0)]);
    }
}

fn rect_contains(outer: PxRect, inner: PxRect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

fn compute_opaque_culling(
    ops: &[&RenderGraphOp],
    texture_size: wgpu::Extent3d,
    target_rect: PxRect,
    srgb_blend_enabled: bool,
) -> Vec<bool> {
    let mut culled = vec![false; ops.len()];
    if ops.is_empty() {
        return culled;
    }
    let mut rect_clips: SmallVec<[PxRect; 8]> = SmallVec::new();
    let mut opaque_clip_stack: SmallVec<[Option<PxRect>; 8]> = SmallVec::new();
    let mut clip_state: Vec<(PxRect, Option<PxRect>)> = Vec::with_capacity(ops.len());

    for op in ops {
        let active_clip = rect_clips.last().copied().unwrap_or(target_rect);
        let active_opaque_clip = opaque_clip_stack
            .last()
            .copied()
            .unwrap_or(Some(target_rect));
        clip_state.push((active_clip, active_opaque_clip));
        match &op.command {
            Command::ClipPush(rect) => {
                rect_clips.push(active_clip.intersection(rect).unwrap_or(PxRect::ZERO));
                opaque_clip_stack.push(active_opaque_clip.and_then(|cur| cur.intersection(rect)));
            }
            Command::ShapeClipPush(region) => {
                rect_clips.push(
                    active_clip
                        .intersection(&region.bounds())
                        .unwrap_or(PxRect::ZERO),
                );
                opaque_clip_stack.push(active_opaque_clip.and_then(|cur| {
                    region
                        .inscribed_opaque_rect()
                        .and_then(|r| cur.intersection(&r))
                }));
            }
            Command::ClipPop => {
                rect_clips.pop();
                opaque_clip_stack.pop();
            }
            _ => {}
        }
    }

    const MIN_OCCLUDER_AREA: i64 = 64 * 64;
    let mut occluders: SmallVec<[(PxRect, SmallVec<[PxRect; 8]>); 4]> = SmallVec::new();

    for i in (0..ops.len()).rev() {
        let op = ops[i];
        match &op.command {
            Command::Compute(_) | Command::PlatformView(_) => {
                occluders.clear();
            }
            Command::Draw(cmd) => {
                let (active_clip, active_opaque_clip) = clip_state[i];
                let draw_rect = extract_draw_rect(cmd.draw_region(), op.geometry, texture_size);
                let Some(visible_draw_rect) = draw_rect.intersection(&active_clip) else {
                    continue;
                };
                if visible_draw_rect.width <= Px::ZERO || visible_draw_rect.height <= Px::ZERO {
                    continue;
                }
                let is_occluded = occluders.iter().any(|(occ_rect, samples)| {
                    rect_contains(*occ_rect, visible_draw_rect)
                        && samples.iter().all(|s| s.is_orthogonal(&visible_draw_rect))
                });
                if is_occluded {
                    culled[i] = true;
                    continue;
                }
                let wants_srgb = srgb_blend_enabled && cmd.blend_space() == DrawBlendSpace::Srgb;
                let sampling_rect = if wants_srgb && !cmd.samples_scene_in_srgb_blend() {
                    None
                } else {
                    cmd.sample_region().map(|region| {
                        extract_sampling_rect(Some(region), op.geometry, texture_size)
                    })
                };
                if let Some(sample) = sampling_rect {
                    for (occ_rect, samples) in &mut occluders {
                        if !occ_rect.is_orthogonal(&sample) {
                            samples.push(sample);
                        }
                    }
                }
                if let Some(opaque_clip) = active_opaque_clip
                    && let Some(raw_occ) = cmd.opaque_rect(op.geometry)
                    && let Some(occ) = raw_occ.intersection(&opaque_clip)
                {
                    let area = i64::from(occ.width.0.max(0)) * i64::from(occ.height.0.max(0));
                    if area >= MIN_OCCLUDER_AREA {
                        if occluders.len() < 4 {
                            occluders.push((occ, SmallVec::new()));
                        } else if let Some((min_idx, (min_rect, _))) =
                            occluders.iter().enumerate().min_by_key(|(_, (r, _))| {
                                i64::from(r.width.0.max(0)) * i64::from(r.height.0.max(0))
                            })
                        {
                            let min_area = i64::from(min_rect.width.0.max(0))
                                * i64::from(min_rect.height.0.max(0));
                            if area > min_area {
                                occluders[min_idx] = (occ, SmallVec::new());
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    culled
}
