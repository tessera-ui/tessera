use std::rc::Rc;

use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, ComputedData, Dp, LayoutPolicy, LayoutResult,
    MeasurementError, ModelStore, Modifier, PointerInput, PointerInputModifierNode, PxPosition,
    RenderSlot, SemanticsModifierNode, State, focus, key, launch_once,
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

#[cfg(not(target_os = "android"))]
use std::time::Duration;
#[cfg(not(target_os = "android"))]
use tessera_ui::{
    CursorEventContent, DownRequirement, PointerEventPass, PointerInputScope, PressKeyEventType,
    modifier::FocusModifierExt as _,
    system_back::{dispatch_interactive_back, has_active_back_handler},
};

const MAX_BACK_SCALE: f32 = 0.80;
const MIN_EDGE_GAP: Dp = Dp(8.0);
const PAGE_SEPARATION: Dp = Dp(14.0);
const CARD_CORNER_RADIUS: Dp = Dp(28.0);
const CANCEL_SPRING_OMEGA: f32 = 38.729_836;
const COMMIT_DURATION_SECS: f32 = 0.30;
const ENTERING_BASE_OPACITY: f32 = 0.72;
const ENTERING_PREVIEW_GAIN: f32 = 0.14;
#[cfg(not(target_os = "android"))]
const EDGE_SWIPE_ZONE: Dp = Dp(24.0);
#[cfg(not(target_os = "android"))]
const EDGE_SWIPE_SLOP: Dp = Dp(8.0);
#[cfg(not(target_os = "android"))]
const EDGE_SWIPE_COMMIT_PROGRESS: f32 = 0.35;
#[cfg(not(target_os = "android"))]
const EDGE_SWIPE_COMMIT_VELOCITY_DP: f64 = 450.0;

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
    seed_eased: f32,
    seed_dy: f32,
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
    has_backdrop: bool,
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
        for child in &children[..child_count] {
            let child = child.measure(scope, &constraint)?;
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
        let offset = usize::from(self.has_backdrop);
        if self.has_backdrop
            && let Some(&backdrop) = measured.first()
        {
            result.place_child(backdrop, PxPosition::ZERO);
        }
        let cards = &measured[offset.min(measured.len())..];
        if cards.len() == 1 {
            result.place_child(cards[0], second_pos.unwrap_or(first_pos));
        } else if let Some(&first) = cards.first() {
            result.place_child(first, first_pos);
            if let Some(&second) = cards.get(1) {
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
        let offset = usize::from(self.has_backdrop);
        if self.has_backdrop
            && let Some(&backdrop) = children.first()
        {
            result.place_child(backdrop, PxPosition::ZERO);
        }
        let cards = &children[offset.min(children.len())..];
        if cards.len() == 1 {
            result.place_child(cards[0], second_pos.unwrap_or(first_pos));
        } else if let Some(&first) = cards.first() {
            result.place_child(first, first_pos);
            if let Some(&second) = cards.get(1) {
                result.place_child(second, second_pos.unwrap_or(PxPosition::ZERO));
            }
        }
        Some(result.into_placement_result())
    }
}

#[cfg(not(target_os = "android"))]
async fn edge_swipe_back_detector(mut scope: PointerInputScope, viewport_width: State<f32>) {
    struct SwipeLease {
        active: bool,
    }
    impl Drop for SwipeLease {
        fn drop(&mut self) {
            if self.active {
                dispatch_interactive_back(SystemBackEvent::Cancelled, None);
            }
        }
    }

    loop {
        let Some(down) = scope
            .await_first_down(
                PointerEventPass::Initial,
                Some(PressKeyEventType::Left),
                DownRequirement::Any,
            )
            .await
        else {
            return;
        };
        if !has_active_back_handler() {
            continue;
        }
        let Some(start) = down.position else {
            continue;
        };
        let local_start = down.local_to_window.inverse_point(start);
        if local_start.x > EDGE_SWIPE_ZONE.to_pixels_f32() {
            continue;
        }

        let mut lease = SwipeLease { active: false };
        let mut samples: [(Instant, f32); 8] = [(down.change.timestamp, start.x); 8];
        let mut sample_len = 1usize;
        let mut sample_head = 1usize;

        loop {
            let event = scope.await_pointer_event(PointerEventPass::Initial).await;
            if event.is_cancelled() {
                return;
            }
            let Some(change) = event
                .changes
                .iter()
                .find(|change| change.pointer_id == down.change.pointer_id)
            else {
                continue;
            };
            match change.content {
                CursorEventContent::Cancelled(_) => {
                    if lease.active {
                        lease.active = false;
                        dispatch_interactive_back(SystemBackEvent::Cancelled, None);
                    }
                    break;
                }
                CursorEventContent::Released(_) => {
                    if lease.active {
                        lease.active = false;
                        let latest_x = samples[(sample_head + 7) % 8].1;
                        let width = viewport_width.get().max(1.0);
                        let raw_progress = ((latest_x - start.x) / width).clamp(0.0, 1.0);
                        let vx_px = estimate_horizontal_velocity(
                            &samples,
                            sample_len,
                            sample_head,
                            change.timestamp,
                        );
                        let vx_dp = Dp::from_pixels_f32(vx_px).0;
                        let should_commit = vx_dp > -150.0
                            && (raw_progress >= EDGE_SWIPE_COMMIT_PROGRESS
                                || vx_dp >= EDGE_SWIPE_COMMIT_VELOCITY_DP);
                        dispatch_interactive_back(
                            if should_commit {
                                SystemBackEvent::Committed
                            } else {
                                SystemBackEvent::Cancelled
                            },
                            None,
                        );
                    }
                    break;
                }
                CursorEventContent::Moved(point) => {
                    let travel = point - start;
                    if !lease.active {
                        let slop = EDGE_SWIPE_SLOP.to_pixels_f32();
                        if travel.y.abs() > travel.x.abs() && travel.y.abs() >= slop {
                            break;
                        }
                        if travel.x < slop || travel.x <= travel.y.abs() {
                            continue;
                        }
                    }
                    let main_event = scope.await_pointer_event(PointerEventPass::Main).await;
                    if main_event.is_cancelled() {
                        return;
                    }
                    let Some(mut main_change) = main_event.changes.into_iter().find(|change| {
                        change.pointer_id == down.change.pointer_id && !change.is_consumed()
                    }) else {
                        if lease.active {
                            lease.active = false;
                            dispatch_interactive_back(SystemBackEvent::Cancelled, None);
                        }
                        break;
                    };

                    if !lease.active {
                        if !has_active_back_handler() {
                            break;
                        }
                        lease.active = true;
                        dispatch_interactive_back(
                            SystemBackEvent::Started(BackSwipeEdge::Left),
                            Some(start),
                        );
                    }
                    samples[sample_head] = (main_change.timestamp, point.x);
                    sample_head = (sample_head + 1) % 8;
                    sample_len = (sample_len + 1).min(8);

                    let width = viewport_width.get().max(1.0);
                    let progress = ((point.x - start.x) / width).clamp(0.0, 1.0);
                    dispatch_interactive_back(
                        SystemBackEvent::Progress {
                            progress,
                            edge: BackSwipeEdge::Left,
                        },
                        Some(point),
                    );
                    main_change.consume();
                }
                _ => {}
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
fn estimate_horizontal_velocity(
    samples: &[(Instant, f32); 8],
    len: usize,
    head: usize,
    release_time: Instant,
) -> f32 {
    if len < 2 {
        return 0.0;
    }
    let newest_idx = (head + 7) % 8;
    let (newest_t, newest_x) = samples[newest_idx];
    if release_time.saturating_duration_since(newest_t) > Duration::from_millis(65) {
        return 0.0;
    }
    let mut oldest = (newest_t, newest_x);
    for step in 1..len {
        let idx = (head + 8 - 1 - step) % 8;
        let candidate = samples[idx];
        if newest_t.saturating_duration_since(candidate.0) <= Duration::from_millis(90) {
            oldest = candidate;
        }
    }
    let dt = newest_t.saturating_duration_since(oldest.0).as_secs_f32();
    if dt <= 1.0e-4 {
        0.0
    } else {
        (newest_x - oldest.1) / dt
    }
}

#[tessera]
pub(super) fn route_display(controller: State<RouterController>, backdrop: Option<RenderSlot>) {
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
                let (seed_eased, seed_dy) = if let Some((active_id, _, _)) = &current {
                    if let Some(restoring) = preview
                        .get()
                        .filter(|p| p.route_id == *active_id && p.restoring.is_some())
                    {
                        (restoring.eased_progress, restoring.touch_dy)
                    } else if let Some(in_flight) = commit
                        .with(Clone::clone)
                        .filter(|c| c.target_route_id == *active_id && c.linear_t < 1.0)
                    {
                        let eased_t = emphasized_decelerate(in_flight.linear_t);
                        let start_scale = 1.0 - (1.0 - MAX_BACK_SCALE) * in_flight.start_eased;
                        let current_scale = start_scale + (1.0 - start_scale) * eased_t;
                        let eq_eased =
                            ((1.0 - current_scale) / (1.0 - MAX_BACK_SCALE)).clamp(0.0, 1.0);
                        let eq_dy = in_flight.start_touch_dy * (1.0 - eased_t);
                        (eq_eased, eq_dy)
                    } else {
                        (0.0, 0.0)
                    }
                } else {
                    (0.0, 0.0)
                };
                commit.set(None);
                preview.set(current.map(|(route_id, _, _)| Preview {
                    route_id,
                    edge,
                    seed_eased,
                    seed_dy,
                    eased_progress: seed_eased,
                    touch_dy: seed_dy,
                    restoring: None,
                }));
            }
            SystemBackEvent::Progress { progress, edge } => {
                let eased = predictive_back_progress(progress);
                let dy = back_gesture_touch_delta().map_or(0.0, |delta| delta.y);
                preview.with_mut(|preview| {
                    if let Some(preview) = preview {
                        preview.edge = edge;
                        preview.eased_progress =
                            preview.seed_eased + (1.0 - preview.seed_eased) * eased;
                        preview.touch_dy = preview.seed_dy * (1.0 - eased) + dy;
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

    let (deck_mode, active_scale, active_radius, entering_opacity, active_opacity, outgoing_visual) =
        if let Some(gesture) = gesture {
            let scale = 1.0 - (1.0 - MAX_BACK_SCALE) * gesture.eased_progress;
            let radius =
                Dp(CARD_CORNER_RADIUS.0
                    * f64::from((gesture.eased_progress * 5.0).clamp(0.0, 1.0)));
            let entering_alpha = (ENTERING_BASE_OPACITY
                + ENTERING_PREVIEW_GAIN * gesture.eased_progress)
                .clamp(0.0, 1.0);
            (
                RouteDeckMode::Preview {
                    edge: gesture.edge,
                    eased: gesture.eased_progress,
                    touch_dy: gesture.touch_dy,
                },
                scale,
                radius,
                entering_alpha,
                1.0,
                None,
            )
        } else if let Some(transition) = active_commit {
            let eased_t = emphasized_decelerate(transition.linear_t);
            let start_scale = 1.0 - (1.0 - MAX_BACK_SCALE) * transition.start_eased;
            let start_radius =
                CARD_CORNER_RADIUS.0 * f64::from((transition.start_eased * 5.0).clamp(0.0, 1.0));
            let active_scale = start_scale + (1.0 - start_scale) * eased_t;
            let active_radius = Dp(start_radius * f64::from(1.0 - eased_t));
            let start_entering_alpha = (ENTERING_BASE_OPACITY
                + ENTERING_PREVIEW_GAIN * transition.start_eased)
                .clamp(0.0, 1.0);
            let active_alpha =
                (start_entering_alpha + (1.0 - start_entering_alpha) * eased_t).clamp(0.0, 1.0);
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
                1.0,
                active_alpha,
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
            (RouteDeckMode::Idle, 1.0, Dp::ZERO, 1.0, 1.0, None)
        };

    let show_backdrop = deck_mode != RouteDeckMode::Idle && backdrop.is_some();
    #[cfg(not(target_os = "android"))]
    let deck_modifier = {
        let viewport_width = remember(|| 400.0_f32);
        Modifier::new()
            .on_layout_coordinates(move |coords: tessera_ui::LayoutCoordinates| {
                let w = coords.window_bounds().width;
                if w > 0.0 && (viewport_width.get() - w).abs() > 0.5 {
                    viewport_width.set(w);
                }
            })
            .pointer_input(viewport_width, move |scope| {
                edge_swipe_back_detector(scope, viewport_width)
            })
    };
    #[cfg(target_os = "android")]
    let deck_modifier = Modifier::new();

    #[derive(Clone, PartialEq)]
    struct DeckCard {
        id: u64,
        models: PtrRc<ModelStore>,
        route: PtrRc<dyn RouterDestination>,
        preview: bool,
        scale: f32,
        radius: Dp,
        opacity: f32,
        hidden: bool,
    }

    let mut cards = Vec::with_capacity(3);
    if let Some((id, previous_route, previous_models)) = previous {
        cards.push(DeckCard {
            id,
            models: previous_models,
            route: previous_route,
            preview: true,
            scale: active_scale,
            radius: active_radius,
            opacity: entering_opacity,
            hidden: true,
        });
    }
    cards.push(DeckCard {
        id: route_id,
        models,
        route,
        preview: false,
        scale: active_scale,
        radius: active_radius,
        opacity: active_opacity,
        hidden: false,
    });
    if let Some((
        outgoing_id,
        outgoing_models,
        outgoing_route,
        outgoing_scale,
        outgoing_radius,
        outgoing_opacity,
    )) = outgoing_visual
    {
        cards.push(DeckCard {
            id: outgoing_id,
            models: outgoing_models,
            route: outgoing_route,
            preview: true,
            scale: outgoing_scale,
            radius: outgoing_radius,
            opacity: outgoing_opacity,
            hidden: true,
        });
    }

    layout(RouteDeckLayout {
        mode: deck_mode,
        has_backdrop: show_backdrop,
    })
    .modifier(deck_modifier)
    .child(move || {
        if show_backdrop && let Some(backdrop) = backdrop {
            backdrop.render();
        }
        for card in &cards {
            let id = card.id;
            let card = card.clone();
            key(id, || {
                let modifier = if card.hidden {
                    Modifier::new()
                        .push_semantics(HiddenRoute)
                        .push_pointer_preview_input(HiddenRoute)
                } else {
                    Modifier::new()
                };
                route_layer(card.models.get().clone(), card.route.get().clone())
                    .preview(card.preview)
                    .scale(card.scale)
                    .corner_radius(card.radius)
                    .opacity(card.opacity)
                    .modifier(modifier);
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
        node.hide_descendants = true;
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

    type ScrollProbe = TestProbe<Vec<(u8, i32, State<i32>)>>;

    #[shard]
    fn stateful_scroll_page(page_id: Option<u8>, probe: Option<ScrollProbe>) {
        let scroll_offset = remember(|| 0_i32);
        if let (Some(page_id), Some(probe)) = (page_id, probe) {
            probe.with_mut(|entries| entries.push((page_id, scroll_offset.get(), scroll_offset)));
        }
        layout(FillPageLayout);
    }

    #[tessera]
    fn backdrop_fixture() {
        layout(FillPageLayout);
    }

    #[tessera]
    fn scroll_retention_and_edge_swipe_fixture(
        probe: TestProbe<Vec<(u8, i32, State<i32>)>>,
        router_probe: TestProbe<Option<State<RouterController>>>,
        mid_bounds: TestProbe<tessera_ui::FloatRect>,
    ) {
        let router = remember(|| {
            RouterController::with_root(StatefulScrollPageDestination {
                page_id: Some(1),
                probe: Some(probe.clone()),
            })
        });
        router_probe.set(Some(router));
        shard_home().controller(router).backdrop(backdrop_fixture);
        let _ = mid_bounds;
    }

    #[test]
    fn route_retains_scroll_state_on_back_stack_releases_on_pop_and_handles_edge_swipe_and_mid_commit()
     {
        let probe = TestProbe::default();
        let router_probe = TestProbe::default();
        let mid_bounds = TestProbe::default();
        let mut session = UiTest::new().viewport(400, 800).content(|| {
            scroll_retention_and_edge_swipe_fixture(
                probe.clone(),
                router_probe.clone(),
                mid_bounds.clone(),
            )
        });
        session.frame();
        let router = router_probe.get().expect("mounted router");
        let root_scroll_state = probe.take().last().expect("root page rendered").2;
        session.run(|| root_scroll_state.set(-420));
        session.frames(1);
        probe.take();

        // Push Page 2 and scroll it to -180, then push Page 3.
        let p2_probe = probe.clone();
        let p2_bounds = mid_bounds.clone();
        session.run(|| {
            router.with_mut(|r| {
                r.push(StatefulScrollPageDestination {
                    page_id: Some(2),
                    probe: Some(p2_probe),
                });
            });
        });
        session.frames(1);
        let page2_scroll_state = probe.take().last().expect("page 2 rendered").2;
        session.run(|| page2_scroll_state.set(-180));
        session.frames(1);

        session.run(|| {
            router.with_mut(|r| {
                r.push(MeasuredPageDestination {
                    bounds: Some(p2_bounds),
                });
            });
        });
        session.frames(1);
        probe.take();
        assert_eq!(session.run(|| router.with(RouterController::len)), 3);

        // 1. Non-Android left-edge swipe (`start_x = 8.0 <= 24dp`) cancelled short keeps stack = 3
        // while previewing Page 2 with its exact retained `-180` scroll offset!
        session.touch_start(1, PxPosition::from_f32_xy(8.0, 400.0));
        session.frames(1);
        session.touch_move(1, PxPosition::from_f32_xy(80.0, 405.0));
        session.frames(1);
        assert!(
            probe
                .take()
                .iter()
                .any(|(id, offset, _)| *id == 2 && *offset == -180),
            "previewed back-stack page must retain its remembered scroll offset (-180)"
        );
        // Hold so release velocity is zero and progress (72/400 = 0.18 < 0.35) cancels.
        session.frames(6);
        session.touch_end(1);
        session.frames(20);
        assert_eq!(session.run(|| router.with(RouterController::len)), 3);

        // 2. Left-edge swipe past 35% commits pop (3 -> 2), and interrupting mid-commit with a
        // second back gesture starts smoothly from the in-flight shrunk scale instead of snapping to 1.0.
        session.touch_start(2, PxPosition::from_f32_xy(6.0, 400.0));
        session.frames(1);
        session.touch_move(2, PxPosition::from_f32_xy(220.0, 410.0));
        session.frames(6);
        session.touch_end(2);
        session.frames(2);
        assert_eq!(session.run(|| router.with(RouterController::len)), 2);

        // Interrupt while CommitTransition of Page 2 is still expanding (< 300ms):
        session.dispatch_system_back(SystemBackEvent::Started(BackSwipeEdge::Left));
        session.frames(1);
        assert!(
            probe
                .take()
                .iter()
                .any(|(id, offset, _)| *id == 1 && *offset == -420),
            "interrupting mid-commit must immediately seed preview of root page with retained scroll (-420)"
        );
        session.dispatch_system_back(SystemBackEvent::Committed);
        session.frames(24);
        assert_eq!(session.run(|| router.with(RouterController::len)), 1);

        // Popped Page 2's retained component state must be released once its transition completes!
        assert!(
            !session.run(|| page2_scroll_state.is_alive()),
            "popped route component states must be freed when the route's ModelStore drops"
        );
        assert!(session.run(|| root_scroll_state.is_alive()));
    }
}
