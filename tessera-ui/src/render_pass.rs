//! Render pass planning

use std::ops::Range;

use smallvec::SmallVec;

use crate::{
    Px, PxRect,
    render::{Command, ComputeCommand, DrawCommand, DrawRegion, SampleRegion},
    render_graph::{DrawGeometry, RenderGraphOp},
};

#[derive(Default)]
pub(crate) struct RenderPassGraph<'a> {
    passes: Vec<RenderPassPlan>,
    draws: Vec<DrawOrClip<'a>>,
    computes: Vec<ComputePlanItem<'a>>,
}

impl<'a> RenderPassGraph<'a> {
    pub(crate) fn build(
        ops: impl IntoIterator<Item = &'a RenderGraphOp>,
        texture_size: wgpu::Extent3d,
        partial_damage: Option<PxRect>,
    ) -> Self {
        let ops = ops.into_iter();
        let mut passes = Vec::new();
        let mut draws = Vec::with_capacity(ops.size_hint().0);
        let mut computes = Vec::new();
        let mut draw_builder = DrawPassBuilder::default();
        let mut compute_start = 0usize;

        for op in ops {
            let RenderGraphOp {
                command,
                geometry,
                type_id,
                ..
            } = op;
            let (geometry, type_id) = (*geometry, *type_id);

            match command {
                Command::Draw(cmd) => {
                    let draw_rect = extract_draw_rect(cmd.draw_region(), geometry, texture_size);
                    if partial_damage
                        .is_some_and(|damage| draw_rect.intersection(&damage).is_none())
                    {
                        continue;
                    }
                    flush_compute_pass(
                        &mut passes,
                        &computes,
                        &mut compute_start,
                        &mut draw_builder,
                    );

                    let sampling_rect = cmd
                        .sample_region()
                        .map(|region| extract_sampling_rect(Some(region), geometry, texture_size));
                    let reads_scene = sampling_rect.is_some();
                    if should_start_new_pass(&draw_builder, reads_scene, sampling_rect) {
                        flush_draw_pass(&mut passes, &draws, &mut draw_builder);
                    }
                    draw_builder.reads_scene |= reads_scene;
                    draw_builder.draw_rects.push(draw_rect);
                    if let Some(rect) = sampling_rect {
                        draw_builder.sampling_rects.push(rect);
                    }
                    draws.push(DrawOrClip::Draw(DrawCommandWithMetadata {
                        command: cmd.as_ref(),
                        type_id,
                        geometry,
                        draw_rect,
                    }));
                }
                Command::Compute(cmd) => {
                    flush_draw_pass(&mut passes, &draws, &mut draw_builder);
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
                    flush_compute_pass(
                        &mut passes,
                        &computes,
                        &mut compute_start,
                        &mut draw_builder,
                    );
                    flush_draw_pass(&mut passes, &draws, &mut draw_builder);
                }
                Command::ClipPush(_) | Command::ShapeClipPush(_) | Command::ClipPop => {
                    flush_compute_pass(
                        &mut passes,
                        &computes,
                        &mut compute_start,
                        &mut draw_builder,
                    );
                    let clip = match command {
                        Command::ClipPush(rect) => ClipOps::Push(*rect),
                        Command::ShapeClipPush(region) => ClipOps::ShapePush {
                            region: *region,
                            index: 0,
                        },
                        Command::ClipPop => ClipOps::Pop,
                        _ => unreachable!(),
                    };
                    draws.push(DrawOrClip::Clip(clip));
                }
            }
        }

        flush_draw_pass(&mut passes, &draws, &mut draw_builder);
        flush_compute_pass(
            &mut passes,
            &computes,
            &mut compute_start,
            &mut draw_builder,
        );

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
            RenderPassPlan::Draw { draws, reads_scene } => RenderPassRef::Draw {
                draws: &self.draws[draws.clone()],
                reads_scene: *reads_scene,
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
    },
    Compute(&'p [ComputePlanItem<'a>]),
}

pub(crate) enum RenderPassPlan {
    /// Draws into the scene; `reads_scene` passes sample the scene first.
    Draw {
        draws: Range<usize>,
        reads_scene: bool,
    },
    /// Filters the scene for the draws that sample it next.
    Compute(Range<usize>),
}

#[derive(Default)]
struct DrawPassBuilder {
    start: usize,
    sampling_rects: SmallVec<[PxRect; 16]>,
    draw_rects: SmallVec<[PxRect; 16]>,
    reads_scene: bool,
    after_compute: bool,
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

fn should_start_new_pass(
    builder: &DrawPassBuilder,
    reads_scene: bool,
    next_sampling_rect: Option<PxRect>,
) -> bool {
    if builder.draw_rects.is_empty() {
        return false;
    }
    if builder.after_compute {
        return !reads_scene
            || next_sampling_rect.is_some_and(|next| {
                !builder
                    .sampling_rects
                    .iter()
                    .all(|rect| rect.is_orthogonal(&next))
                    || !builder
                        .draw_rects
                        .iter()
                        .all(|rect| rect.is_orthogonal(&next))
            });
    }
    if !builder.reads_scene && reads_scene {
        return true;
    }
    if builder.reads_scene && !reads_scene {
        return false;
    }
    let Some(next) = next_sampling_rect else {
        return false;
    };
    // A sampling draw must see earlier draws, and sampled regions in one pass
    // must not overlap.
    !builder
        .sampling_rects
        .iter()
        .all(|rect| rect.is_orthogonal(&next))
        || !builder
            .draw_rects
            .iter()
            .all(|rect| rect.is_orthogonal(&next))
}

fn flush_draw_pass(
    passes: &mut Vec<RenderPassPlan>,
    draws: &[DrawOrClip<'_>],
    builder: &mut DrawPassBuilder,
) {
    if draws.len() > builder.start {
        passes.push(RenderPassPlan::Draw {
            draws: builder.start..draws.len(),
            reads_scene: builder.reads_scene,
        });
        builder.start = draws.len();
    }
    builder.sampling_rects.clear();
    builder.draw_rects.clear();
    builder.reads_scene = false;
    builder.after_compute = false;
}

fn flush_compute_pass(
    passes: &mut Vec<RenderPassPlan>,
    computes: &[ComputePlanItem<'_>],
    start: &mut usize,
    builder: &mut DrawPassBuilder,
) {
    if computes.len() > *start {
        passes.push(RenderPassPlan::Compute(*start..computes.len()));
        *start = computes.len();
        builder.after_compute = true;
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
        let ops = vec![
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 0, 0),
            op(
                Command::ClipPush(PxRect::new(Px(0), Px(0), Px(100), Px(100))),
                1,
                0,
            ),
            op(Command::ClipPop, 2, 0),
            op(Command::Draw(std::sync::Arc::new(ProbeDraw(true))), 3, 50),
        ];
        let plan = RenderPassGraph::build(&ops, target, None);
        assert_eq!(
            plan.passes().len(),
            1,
            "clip state must not split nonoverlapping scene samples"
        );
        let RenderPassPlan::Draw { draws, .. } = &plan.passes()[0] else {
            panic!("draw pass");
        };
        assert_eq!(plan.pass_draws(draws.clone()).len(), 4);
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
        let plan = RenderPassGraph::build(&ops, target, Some(damage));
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
        let plan = RenderPassGraph::build(&ops, target, None);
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
        let plan = RenderPassGraph::build(&ops, target, None);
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
        let plan = RenderPassGraph::build(&ops, target, None);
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
}
