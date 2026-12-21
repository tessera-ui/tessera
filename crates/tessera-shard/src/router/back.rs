use std::rc::Rc;

use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, ComputedData, Dp, LayoutPolicy, LayoutResult,
    MeasurementError, ModelStore, Modifier, PointerInput, PointerInputModifierNode, PxPosition,
    SemanticsModifierNode, State, focus, key, launch_once,
    layout::{MeasureScope, PlacementResult, PlacementScope, Stack, layout},
    modifier::ModifierCapabilityExt as _,
    provide_context, remember,
    system_back::{
        BackPreviewScope, BackSwipeEdge, SystemBackEvent, back_gesture_touch_delta,
        predictive_back_progress, system_back_handler,
    },
    tessera,
    time::Instant,
    use_context, visual_layer, with_frame_time,
};

use crate::{RouterController, RouterDestination};

const MAX_BACK_SCALE: f32 = 0.80;
const MIN_EDGE_GAP: Dp = Dp(8.0);
const PAGE_SEPARATION: Dp = Dp(14.0);
const CARD_CORNER_RADIUS: Dp = Dp(28.0);
const CANCEL_SPRING_OMEGA: f32 = 38.729_836;
const COMMIT_DURATION_SECS: f32 = 0.30;

fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, progress: f32) -> f32 {
    if !progress.is_finite() || progress <= 0.0 {
        return 0.0;
    }
    if progress >= 1.0 {
        return 1.0;
    }
    let target_x = f64::from(progress);
    let ax = 1.0 - 3.0 * x2 + 3.0 * x1;
    let bx = 3.0 * x2 - 6.0 * x1;
    let cx = 3.0 * x1;
    let ay = 1.0 - 3.0 * y2 + 3.0 * y1;
    let by = 3.0 * y2 - 6.0 * y1;
    let cy = 3.0 * y1;

    let mut low = 0.0_f64;
    let mut high = 1.0_f64;
    let mut t = target_x;
    for _ in 0..8 {
        let sample_x = ((ax * t + bx) * t + cx) * t;
        let diff = sample_x - target_x;
        if diff.abs() <= 1.0e-7 {
            break;
        }
        if diff < 0.0 {
            low = t;
        } else {
            high = t;
        }
        let slope = (3.0 * ax * t + 2.0 * bx) * t + cx;
        t = if slope.abs() > 1.0e-6 {
            let candidate = t - diff / slope;
            if candidate > low && candidate < high {
                candidate
            } else {
                (low + high) * 0.5
            }
        } else {
            (low + high) * 0.5
        };
    }
    (((ay * t + by) * t + cy) * t).clamp(0.0, 1.0) as f32
}

fn emphasized_decelerate(progress: f32) -> f32 {
    cubic_bezier(0.05, 0.7, 0.1, 1.0, progress)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RoutePairGeometry {
    scale: f32,
    corner_radius: Dp,
    entering_pos: PxPosition,
    foreground_pos: PxPosition,
}

fn compute_route_pair_geometry(
    size: ComputedData,
    edge: BackSwipeEdge,
    eased: f32,
    touch_dy: f32,
) -> RoutePairGeometry {
    let eased = eased.clamp(0.0, 1.0);
    let scale = 1.0 - (1.0 - MAX_BACK_SCALE) * eased;
    let width = size.width.to_f32();
    let height = size.height.to_f32();
    let scaled_width = width * scale;
    let scaled_height = height * scale;
    let min_gap = MIN_EDGE_GAP.to_pixels_f32();
    let page_gap = PAGE_SEPARATION.to_pixels_f32();

    let center_x = (width - scaled_width) * 0.5;
    let foreground_x = match edge {
        BackSwipeEdge::Left => (width - scaled_width - min_gap * eased).max(center_x),
        BackSwipeEdge::Right => center_x,
    };
    let center_y = (height - scaled_height) * 0.5;
    let max_dy = (center_y - min_gap * eased).max(0.0);
    let y_ratio = if height > 0.0 {
        (touch_dy.abs() / (height * 0.5)).min(1.0)
    } else {
        0.0
    };
    let y_decel = 1.0 - (1.0 - y_ratio).powf(1.5);
    let card_y = center_y + max_dy * y_decel * touch_dy.signum();
    let entering_x = foreground_x - scaled_width - page_gap;
    let corner_radius = Dp(CARD_CORNER_RADIUS.0 * f64::from((eased * 5.0).clamp(0.0, 1.0)));

    RoutePairGeometry {
        scale,
        corner_radius,
        entering_pos: PxPosition::from_f32_xy(entering_x, card_y),
        foreground_pos: PxPosition::from_f32_xy(foreground_x, card_y),
    }
}

#[derive(Clone, Copy)]
struct Preview {
    route_id: u64,
    edge: BackSwipeEdge,
    eased_progress: f32,
    touch_dy: f32,
    restoring: Option<(Option<Instant>, f32, f32)>,
}

#[derive(Clone)]
struct CommitTransition {
    target_route_id: u64,
    outgoing_id: u64,
    outgoing_route: PtrRc<dyn RouterDestination>,
    outgoing_models: PtrRc<ModelStore>,
    edge: BackSwipeEdge,
    start_eased: f32,
    start_touch_dy: f32,
    linear_t: f32,
    started: Option<Instant>,
}

#[derive(Clone, Copy, PartialEq)]
enum RouteDeckMode {
    Idle,
    Preview {
        edge: BackSwipeEdge,
        eased: f32,
        touch_dy: f32,
    },
    Commit {
        edge: BackSwipeEdge,
        start_eased: f32,
        start_touch_dy: f32,
        eased_t: f32,
    },
}

#[derive(Clone, Copy, PartialEq)]
struct RouteDeckLayout {
    mode: RouteDeckMode,
}

impl RouteDeckLayout {
    fn placements(self, size: ComputedData) -> (PxPosition, Option<PxPosition>) {
        match self.mode {
            RouteDeckMode::Idle => (PxPosition::ZERO, None),
            RouteDeckMode::Preview {
                edge,
                eased,
                touch_dy,
            } => {
                let pair = compute_route_pair_geometry(size, edge, eased, touch_dy);
                (pair.entering_pos, Some(pair.foreground_pos))
            }
            RouteDeckMode::Commit {
                edge,
                start_eased,
                start_touch_dy,
                eased_t,
            } => {
                let pair = compute_route_pair_geometry(size, edge, start_eased, start_touch_dy);
                let remaining = 1.0 - eased_t;
                let active_pos = PxPosition::from_f32_xy(
                    pair.entering_pos.x * remaining,
                    pair.entering_pos.y * remaining,
                );
                let width = size.width.to_f32();
                let outgoing_pos = PxPosition::from_f32_xy(
                    pair.foreground_pos.x + (width - pair.foreground_pos.x) * eased_t,
                    pair.foreground_pos.y * remaining,
                );
                (active_pos, Some(outgoing_pos))
            }
        }
    }
}

impl LayoutPolicy for RouteDeckLayout {
    fn measure_eq(&self, _other: &Self) -> bool {
        true
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let child_count = scope.children().len();
        if child_count == 0 {
            return Ok(LayoutResult::new(ComputedData::min_from_constraint(
                scope.parent_constraint().as_ref(),
            )));
        }
        let constraint = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let mut final_width = tessera_ui::Px::ZERO;
        let mut final_height = tessera_ui::Px::ZERO;
        let mut measured = Vec::with_capacity(child_count);
        for index in 0..child_count {
            let child = children[index].measure(scope, &constraint)?;
            final_width = final_width.max(child.width);
            final_height = final_height.max(child.height);
            measured.push(child);
        }
        let size = ComputedData {
            width: final_width,
            height: final_height,
        };
        let (first_pos, second_pos) = self.placements(size);
        let mut result = LayoutResult::new(size);
        if measured.len() == 1 {
            result.place_child(measured[0], second_pos.unwrap_or(first_pos));
        } else {
            result.place_child(measured[0], first_pos);
            if let Some(second) = measured.get(1).copied() {
                result.place_child(second, second_pos.unwrap_or(PxPosition::ZERO));
            }
        }
        Ok(result)
    }

    fn place(
        &self,
        scope: &PlacementScope<'_>,
        _measured: &PlacementResult,
    ) -> Option<PlacementResult> {
        let size = ComputedData {
            width: scope.size().width,
            height: scope.size().height,
        };
        let (first_pos, second_pos) = self.placements(size);
        let mut result = LayoutResult::new(scope.size());
        let children = scope.children();
        if children.len() == 1 {
            result.place_child(children[0], second_pos.unwrap_or(first_pos));
        } else if let Some(&first) = children.first() {
            result.place_child(first, first_pos);
            if let Some(&second) = children.get(1) {
                result.place_child(second, second_pos.unwrap_or(PxPosition::ZERO));
            }
        }
        Some(result.into_placement_result())
    }
}

#[tessera]
pub(super) fn route_display(controller: State<RouterController>) {
    let (route_id, route, models) = controller
        .with(|router| router.route_at_depth(0))
        .expect("Router stack should not be empty");
    let can_pop = controller.with(|router| router.len() > 1);
    let preview = remember(|| None::<Preview>);
    let commit = remember(|| None::<CommitTransition>);
    system_back_handler(can_pop).on_back(move |event| {
        let current = controller.with(|router| {
            (router.len() > 1)
                .then(|| router.route_at_depth(0))
                .flatten()
        });
        match event {
            SystemBackEvent::Started(edge) => {
                commit.set(None);
                preview.set(current.map(|(route_id, _, _)| Preview {
                    route_id,
                    edge,
                    eased_progress: 0.0,
                    touch_dy: 0.0,
                    restoring: None,
                }));
            }
            SystemBackEvent::Progress { progress, edge } => {
                let eased = predictive_back_progress(progress);
                let dy = back_gesture_touch_delta().map_or(0.0, |delta| delta.y);
                preview.with_mut(|preview| {
                    if let Some(preview) = preview {
                        preview.edge = edge;
                        preview.eased_progress = eased;
                        preview.touch_dy = dy;
                        preview.restoring = None;
                    }
                });
            }
            SystemBackEvent::Cancelled => {
                let dy = back_gesture_touch_delta();
                preview.with_mut(|preview| {
                    if let Some(active) = preview {
                        if let Some(delta) = dy {
                            active.touch_dy = delta.y;
                        }
                        if active.eased_progress > 0.0 || active.touch_dy.abs() > 0.5 {
                            active.restoring = Some((None, active.eased_progress, active.touch_dy));
                        } else {
                            *preview = None;
                        }
                    }
                });
            }
            SystemBackEvent::Committed => {
                let dy = back_gesture_touch_delta();
                let started = preview.get().filter(|preview| preview.restoring.is_none());
                preview.set(None);
                if let Some((id, outgoing_route, outgoing_models)) = current
                    && started.is_none_or(|started| started.route_id == id)
                {
                    let next_top = controller
                        .with(|router| router.route_at_depth(1).map(|(next_id, _, _)| next_id));
                    controller.with_mut(RouterController::pop);
                    focus::defer_keyboard_until_layout();
                    if let (Some(started), Some(target_route_id)) = (started, next_top)
                        && started.eased_progress > 0.0
                    {
                        commit.set(Some(CommitTransition {
                            target_route_id,
                            outgoing_id: id,
                            outgoing_route: PtrRc(outgoing_route),
                            outgoing_models: PtrRc(outgoing_models),
                            edge: started.edge,
                            start_eased: started.eased_progress,
                            start_touch_dy: dy.map_or(started.touch_dy, |delta| delta.y),
                            linear_t: 0.0,
                            started: None,
                        }));
                    } else {
                        commit.set(None);
                    }
                }
            }
        }
    });

    let gesture = preview.get().filter(|preview| preview.route_id == route_id);
    if gesture.is_some_and(|gesture| gesture.restoring.is_some()) {
        launch_once(async move {
            loop {
                let restoring = with_frame_time(|now| {
                    preview.with_mut(|preview| {
                        if let Some(active) = preview
                            && let Some((start, origin_progress, origin_dy)) = &mut active.restoring
                        {
                            let start = *start.get_or_insert(now);
                            let elapsed = now.saturating_duration_since(start).as_secs_f32();
                            let omega_t = CANCEL_SPRING_OMEGA * elapsed;
                            let factor = (1.0 + omega_t) * (-omega_t).exp();
                            if factor > 0.005 {
                                active.eased_progress = *origin_progress * factor;
                                active.touch_dy = *origin_dy * factor;
                                return true;
                            }
                        }
                        *preview = None;
                        false
                    })
                })
                .await;
                if !restoring {
                    break;
                }
            }
        });
    }

    let active_commit = commit
        .with(|commit| commit.clone())
        .filter(|transition| transition.target_route_id == route_id);
    if active_commit.is_some() {
        launch_once(async move {
            loop {
                let running = with_frame_time(|now| {
                    commit.with_mut(|commit| {
                        if let Some(active) = commit {
                            let start = *active.started.get_or_insert(now);
                            let fraction = (now.saturating_duration_since(start).as_secs_f32()
                                / COMMIT_DURATION_SECS)
                                .min(1.0);
                            if fraction < 1.0 {
                                active.linear_t = fraction;
                                return true;
                            }
                        }
                        *commit = None;
                        false
                    })
                })
                .await;
                if !running {
                    break;
                }
            }
        });
    }

    let gesture =
        gesture.filter(|gesture| gesture.eased_progress > 0.0 || gesture.touch_dy.abs() > 0.5);
    let previous = gesture
        .and_then(|_| controller.with(|router| router.route_at_depth(1)))
        .map(|(id, prev_route, prev_models)| (id, PtrRc(prev_route), PtrRc(prev_models)));
    let route = PtrRc(route);
    let models = PtrRc(models);

    let (deck_mode, active_scale, active_radius, outgoing_visual) = if let Some(gesture) = gesture {
        let scale = 1.0 - (1.0 - MAX_BACK_SCALE) * gesture.eased_progress;
        let radius =
            Dp(CARD_CORNER_RADIUS.0 * f64::from((gesture.eased_progress * 5.0).clamp(0.0, 1.0)));
        (
            RouteDeckMode::Preview {
                edge: gesture.edge,
                eased: gesture.eased_progress,
                touch_dy: gesture.touch_dy,
            },
            scale,
            radius,
            None,
        )
    } else if let Some(transition) = active_commit {
        let eased_t = emphasized_decelerate(transition.linear_t);
        let start_scale = 1.0 - (1.0 - MAX_BACK_SCALE) * transition.start_eased;
        let start_radius =
            CARD_CORNER_RADIUS.0 * f64::from((transition.start_eased * 5.0).clamp(0.0, 1.0));
        let active_scale = start_scale + (1.0 - start_scale) * eased_t;
        let active_radius = Dp(start_radius * f64::from(1.0 - eased_t));
        let outgoing_opacity = (1.0 - 3.0 * transition.linear_t).clamp(0.0, 1.0);
        (
            RouteDeckMode::Commit {
                edge: transition.edge,
                start_eased: transition.start_eased,
                start_touch_dy: transition.start_touch_dy,
                eased_t,
            },
            active_scale,
            active_radius,
            Some((
                transition.outgoing_id,
                transition.outgoing_models,
                transition.outgoing_route,
                start_scale,
                Dp(start_radius),
                outgoing_opacity,
            )),
        )
    } else {
        (RouteDeckMode::Idle, 1.0, Dp::ZERO, None)
    };

    layout(RouteDeckLayout { mode: deck_mode }).child(move || {
        if let Some((id, previous, previous_models)) = &previous {
            key(*id, || {
                route_layer(previous_models.get().clone(), previous.get().clone())
                    .preview(true)
                    .scale(active_scale)
                    .corner_radius(active_radius)
                    .modifier(
                        Modifier::new()
                            .push_semantics(HiddenRoute)
                            .push_pointer_preview_input(HiddenRoute),
                    );
            });
        }
        key(route_id, || {
            route_layer(models.get().clone(), route.get().clone())
                .scale(active_scale)
                .corner_radius(active_radius);
        });
        if let Some((
            outgoing_id,
            outgoing_models,
            outgoing_route,
            outgoing_scale,
            outgoing_radius,
            outgoing_opacity,
        )) = &outgoing_visual
        {
            key(*outgoing_id, || {
                route_layer(outgoing_models.get().clone(), outgoing_route.get().clone())
                    .preview(true)
                    .scale(*outgoing_scale)
                    .corner_radius(*outgoing_radius)
                    .opacity(*outgoing_opacity)
                    .modifier(
                        Modifier::new()
                            .push_semantics(HiddenRoute)
                            .push_pointer_preview_input(HiddenRoute),
                    );
            });
        }
    });
}

struct PtrRc<T: ?Sized>(Rc<T>);

impl<T: ?Sized> PtrRc<T> {
    fn get(&self) -> &Rc<T> {
        &self.0
    }
}

impl<T: ?Sized> Clone for PtrRc<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T: ?Sized> PartialEq for PtrRc<T> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[tessera]
fn route_layer(
    models: Rc<ModelStore>,
    #[prop(skip_eq)] route: Rc<dyn RouterDestination>,
    scale: Option<f32>,
    corner_radius: Option<Dp>,
    opacity: Option<f32>,
    modifier: Option<Modifier>,
    preview: Option<bool>,
) {
    let preview = preview.unwrap_or(false)
        || use_context::<BackPreviewScope>().is_some_and(|scope| scope.get().0);
    let models = PtrRc(models);
    let route = PtrRc(route);
    let modifier = modifier.unwrap_or_default();
    visual_layer()
        .scale(scale.unwrap_or(1.0))
        .pivot([0.0, 0.0])
        .corner_radius(corner_radius.unwrap_or(Dp::ZERO))
        .opacity(opacity.unwrap_or(1.0))
        .child(move || {
            let models = models.clone();
            let route = route.clone();
            layout(Stack).modifier(modifier.clone()).child(move || {
                provide_context(models.get().scope(), || {
                    provide_context(BackPreviewScope(preview), || route.get().render());
                });
            });
        });
}

struct HiddenRoute;

impl SemanticsModifierNode for HiddenRoute {
    fn apply(
        &self,
        node: &mut AccessibilityNode,
        _handler: &mut Option<AccessibilityActionHandler>,
    ) {
        node.hidden = true;
        node.merge_descendants = false;
    }
}

impl PointerInputModifierNode for HiddenRoute {
    fn on_pointer_input(&self, mut input: PointerInput<'_>) {
        input.block_cursor();
    }
}

#[cfg(test)]
mod tests {
    use tessera_ui::testing::{TestProbe, UiTest};

    use super::*;
    use crate::{shard, shard_home};

    struct PreviewModel {
        value: tessera_ui::State<usize>,
    }

    impl tessera_ui::ModelInit for PreviewModel {
        fn init() -> Self {
            Self {
                value: tessera_ui::State::new(0),
            }
        }
    }

    #[shard]
    fn preview_page(
        model: tessera_ui::Model<PreviewModel>,
        label: Option<u8>,
        observed: Option<TestProbe<Vec<(u8, usize)>>>,
    ) {
        if let (Some(label), Some(observed)) = (label, observed) {
            observed.with_mut(|pages| pages.push((label, model.with(|model| model.value.get()))));
        }
        layout(Stack).child(|| {});
    }

    #[tessera]
    fn fixture(
        observed: TestProbe<Vec<(u8, usize)>>,
        stack: TestProbe<Option<State<RouterController>>>,
    ) {
        let router = remember(|| {
            let mut router = RouterController::with_root(PreviewPageDestination {
                label: Some(1),
                observed: Some(observed.clone()),
            });
            router.push(PreviewPageDestination {
                label: Some(2),
                observed: Some(observed.clone()),
            });
            for (route, value) in [(0, 10), (1, 20)] {
                router
                    .route_models(route)
                    .expect("route exists")
                    .model(<PreviewModel as tessera_ui::ModelInit>::init)
                    .with(|model| model.value.set(value));
            }
            router
        });
        stack.set(Some(router));
        shard_home().controller(router);
    }

    #[test]
    fn predictive_back_previews_previous_route_state_and_only_pops_on_commit() {
        let observed = TestProbe::default();
        let stack = TestProbe::default();
        let controller = stack.clone();
        let mut session = UiTest::new().content(|| fixture(observed.clone(), controller.clone()));
        session.frame();
        let controller = stack.get().expect("mounted controller");
        assert_eq!(observed.take(), vec![(2, 20)]);

        for event in [
            SystemBackEvent::Started(BackSwipeEdge::Left),
            SystemBackEvent::Progress {
                progress: 0.5,
                edge: BackSwipeEdge::Left,
            },
        ] {
            session.dispatch_system_back(event);
        }
        session.advance(std::time::Duration::from_millis(16));
        assert!(observed.take().contains(&(1, 10)));
        assert_eq!(session.run(|| controller.with(RouterController::len)), 2);
        session.dispatch_system_back(SystemBackEvent::Cancelled);
        session.advance(std::time::Duration::from_millis(16));
        session.advance(std::time::Duration::from_millis(192));
        assert_eq!(session.run(|| controller.with(RouterController::len)), 2);

        session.dispatch_system_back(SystemBackEvent::Committed);
        session.advance(std::time::Duration::from_millis(16));
        assert_eq!(session.run(|| controller.with(RouterController::len)), 1);
        session.dispatch_system_back(SystemBackEvent::Committed);
        assert_eq!(session.run(|| controller.with(RouterController::len)), 1);
    }

    #[derive(Clone, Copy, PartialEq)]
    struct FillPageLayout;

    impl LayoutPolicy for FillPageLayout {
        fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
            let parent = *scope.parent_constraint().as_ref();
            Ok(LayoutResult::new(ComputedData {
                width: parent.width.resolve_max().unwrap_or(tessera_ui::Px(400)),
                height: parent.height.resolve_max().unwrap_or(tessera_ui::Px(800)),
            }))
        }
    }

    #[shard]
    fn measured_page(bounds: Option<TestProbe<tessera_ui::FloatRect>>) {
        use tessera_ui::modifier::FocusModifierExt as _;
        let modifier = if let Some(bounds) = bounds {
            Modifier::new().on_layout_coordinates(move |coords: tessera_ui::LayoutCoordinates| {
                bounds.set(coords.window_bounds());
            })
        } else {
            Modifier::new()
        };
        layout(FillPageLayout).modifier(modifier);
    }

    #[tessera]
    fn geometry_fixture(
        root_bounds: TestProbe<tessera_ui::FloatRect>,
        top_bounds: TestProbe<tessera_ui::FloatRect>,
    ) {
        let router = remember(|| {
            let mut router = RouterController::with_root(MeasuredPageDestination {
                bounds: Some(root_bounds),
            });
            router.push(MeasuredPageDestination {
                bounds: Some(top_bounds),
            });
            router
        });
        shard_home().controller(router);
    }

    #[test]
    fn route_predictive_back_matches_official_scale_margins_vertical_shift_and_commit_transition() {
        let root_bounds = TestProbe::default();
        let top_bounds = TestProbe::default();
        let mut session = UiTest::new()
            .viewport(1440, 3168)
            .scale_factor(3.5)
            .content(|| geometry_fixture(root_bounds.clone(), top_bounds.clone()));
        session.frame();
        assert_eq!(
            top_bounds.get(),
            tessera_ui::FloatRect {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 3168.0,
            }
        );

        session.dispatch_system_back_at(
            SystemBackEvent::Started(BackSwipeEdge::Left),
            PxPosition::from_f32_xy(10.0, 1500.0),
        );
        session.dispatch_system_back_at(
            SystemBackEvent::Progress {
                progress: 0.2485,
                edge: BackSwipeEdge::Left,
            },
            PxPosition::from_f32_xy(420.0, 1500.0),
        );
        session.advance(std::time::Duration::from_millis(16));
        let fg = top_bounds.get();
        let entering = root_bounds.get();
        assert!((fg.width - 1244.0).abs() < 2.0, "got {fg:?}");
        assert!((fg.x - 177.0).abs() < 2.0, "got {fg:?}");
        assert!(
            ((1440.0 - (fg.x + fg.width)) - 19.0).abs() < 2.0,
            "got {fg:?}"
        );
        assert!(
            (fg.x - (entering.x + entering.width) - 49.0).abs() < 1.0,
            "got entering={entering:?}, fg={fg:?}"
        );
        assert!((entering.y - fg.y).abs() < 0.5);

        session.dispatch_system_back_at(
            SystemBackEvent::Progress {
                progress: 0.671,
                edge: BackSwipeEdge::Left,
            },
            PxPosition::from_f32_xy(900.0, 1900.0),
        );
        session.advance(std::time::Duration::from_millis(16));
        let shifted = top_bounds.get();
        let centered_y = (3168.0 - shifted.height) * 0.5;
        assert!(
            shifted.y > centered_y + 80.0,
            "expected downward touch tracking, got {shifted:?}"
        );

        session.dispatch_system_back(SystemBackEvent::Committed);
        session.advance(std::time::Duration::from_millis(16));
        let post_commit_start = root_bounds.get();
        assert!(
            post_commit_start.width < 1400.0 && post_commit_start.x < -10.0,
            "commit must expand smoothly from the previewed card instead of snapping: {post_commit_start:?}"
        );

        session.frames(24);
        assert_eq!(
            root_bounds.get(),
            tessera_ui::FloatRect {
                x: 0.0,
                y: 0.0,
                width: 1440.0,
                height: 3168.0,
            }
        );
    }
}
