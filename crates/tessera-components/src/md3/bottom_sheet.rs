//! A component that displays content sliding up from the bottom of the screen.
//!
//! ## Usage
//!
//! Used to show contextual information or actions in a modal sheet.

use std::time::Duration;

use tessera_foundation::{
    modifier::{ClickableArgs, InteractionState, ModifierExt as _},
    pointer_gestures::{DragAxis, DragGestureConfig, detect_drag_gestures},
    scroll_physics::ScrollVelocityTracker,
};
use tessera_ui::{
    AxisConstraint, Callback, CallbackWith, Constraint, CursorEventContent, Dp, FocusProperties,
    FocusRequester, FocusScopeNode, FocusTraversalPolicy, LayoutResult, MeasurementError, Modifier,
    PointerEventPass, PressKeyEventType, Px, PxPosition, RenderSlot, State, launch,
    layout::{MeasureScope, PlacementResult, PlacementScope, Stack, layout},
    modifier::FocusModifierExt as _,
    popup::{WindowOrigin, popup},
    remember, remember_with_key,
    system_back::{BackSwipeEdge, SystemBackEvent},
    tessera,
    time::Instant,
    use_context, visual_layer,
};

use crate::{
    alignment::CrossAxisAlignment,
    animation::{
        Motion,
        material_motion::{Scalar, Spec},
        run_frames,
        sheet_drag::SheetDrag,
        visibility_motion::{
            BackPreviewMotion, BackPreviewSample, VisibilityMotion, VisibilitySample,
            back_scrim_alpha,
        },
    },
    column::column,
    md3::{
        modal_scrim::modal_scrim,
        surface::{SurfaceStyle, surface},
        theme::MaterialTheme,
    },
    nested_scroll::{
        NestedScrollConnection, PostScrollInput, PreFlingInput, PreScrollInput, ScrollDelta,
        ScrollVelocity,
    },
    overlay_semantics::dialog_semantics,
    res::I18N,
    shape_def::{RoundedCorner, Shape},
    spacer::spacer,
};

/// Height anchor of an open bottom sheet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BottomSheetExpansion {
    /// Use the partial height, or the content's natural height when
    /// unspecified.
    #[default]
    PartiallyExpanded,
    /// Fill the height available below the sheet's top margin.
    Expanded,
}

/// Controller for [`bottom_sheet`], managing visibility and height.
#[derive(Clone, PartialEq)]
pub struct BottomSheetController {
    is_open: bool,
    motion: VisibilityMotion,
    back: BackPreviewMotion,
    sheet_width_dp: f64,
    is_dragging: bool,
    drag: SheetDrag,
    expansion: BottomSheetExpansion,
    resize: Scalar,
    resize_origin: BottomSheetExpansion,
    resize_range: Dp,
    can_resize: bool,
    requests: u32,
}

impl BottomSheetController {
    /// Creates a new controller.
    pub fn new(initial_open: bool) -> Self {
        Self {
            is_open: initial_open,
            motion: VisibilityMotion::new(initial_open, true),
            back: BackPreviewMotion::new(),
            sheet_width_dp: 0.0,
            is_dragging: false,
            drag: SheetDrag::new(),
            expansion: BottomSheetExpansion::PartiallyExpanded,
            resize: Scalar::with_tolerance(0.0, 0.0015),
            resize_origin: BottomSheetExpansion::PartiallyExpanded,
            resize_range: Dp::ZERO,
            can_resize: true,
            requests: 0,
        }
    }

    /// Initiates the animation to open the bottom sheet.
    ///
    /// No-op if already open; reverses an in-progress close.
    pub fn open(&mut self) {
        if !self.is_open {
            self.motion.request(true);
            self.back.on_open();
            self.is_open = true;
            self.drag.settle();
            self.requests = self.requests.wrapping_add(1);
        }
    }

    /// Initiates the animation to close the bottom sheet.
    ///
    /// No-op if already closed; reverses an in-progress open.
    pub fn close(&mut self) {
        if self.is_open {
            if let Some((open_fraction, norm_velocity, released_at)) =
                self.drag.take_dismiss_handoff()
            {
                self.motion
                    .request_close_from_drag(open_fraction, norm_velocity, released_at);
                self.drag.reset();
            } else {
                self.motion.request(false);
                self.drag.settle();
            }
            self.back.on_close();
            self.is_open = false;
            self.is_dragging = false;
            self.resize.snap(self.expansion_fraction());
            self.requests = self.requests.wrapping_add(1);
        }
    }

    /// Returns whether the sheet is currently open.
    pub fn is_open(&self) -> bool {
        self.is_open
    }

    /// Returns the selected height anchor, including while the sheet is closed.
    pub fn expansion(&self) -> BottomSheetExpansion {
        self.expansion
    }

    /// Selects the expanded height without opening a closed sheet.
    pub fn expand(&mut self) {
        self.expansion = BottomSheetExpansion::Expanded;
        if self.is_open {
            self.resize.request_retarget(1.0, Spec::Spatial);
            self.requests = self.requests.wrapping_add(1);
        } else {
            self.resize.snap(1.0);
        }
    }

    /// Selects the partial height without opening a closed sheet.
    pub fn partially_expand(&mut self) {
        self.expansion = BottomSheetExpansion::PartiallyExpanded;
        if self.is_open {
            self.resize.request_retarget(0.0, Spec::Spatial);
            self.requests = self.requests.wrapping_add(1);
        } else {
            self.resize.snap(0.0);
        }
    }

    /// Switches between partial and expanded heights without changing
    /// visibility.
    pub fn toggle_expansion(&mut self) {
        match self.expansion {
            BottomSheetExpansion::PartiallyExpanded => self.expand(),
            BottomSheetExpansion::Expanded => self.partially_expand(),
        }
    }

    /// Returns whether the sheet is animating in either direction or is about
    /// to start animating on the next frame.
    pub fn is_animating(&self) -> bool {
        self.motion.sample().active
            || (self.is_open
                && (self.drag.is_animating()
                    || self.resize.is_animating()
                    || self.back.is_animating()))
    }

    /// Advances the sheet's motions to `now` and returns whether they are
    /// still running.
    fn advance(&mut self, now: Instant) -> bool {
        self.motion.advance(now);
        self.back.advance(now);
        self.drag.advance(now);
        self.resize.advance(now);
        if !self.is_open && !self.motion.sample().active {
            self.back.reset();
        }
        self.is_animating()
    }

    fn preview_back(&mut self, event: SystemBackEvent) {
        self.back.preview_back(event);
        self.requests = self.requests.wrapping_add(1);
    }

    fn back_scales(&self, back: BackPreviewSample) -> (f32, f32) {
        if back.progress <= 0.0 {
            return (1.0, 1.0);
        }
        let width_dp = if self.sheet_width_dp > 0.0 {
            self.sheet_width_dp
        } else {
            412.0
        };
        let height_dp = if self.drag.extent() > 0.0 {
            self.drag.extent()
        } else {
            320.0
        };
        let max_shrink_x = (48.0 / width_dp.max(48.0)).min(0.15) as f32;
        let max_shrink_y = (24.0 / height_dp.max(24.0)).min(0.15) as f32;
        (
            1.0 - max_shrink_x * back.progress,
            1.0 - max_shrink_y * back.progress,
        )
    }

    fn snapshot(
        &self,
    ) -> (
        bool,
        VisibilitySample,
        f32,
        f64,
        (f32, f32),
        BackPreviewSample,
        f32,
    ) {
        let back = self.back.sample();
        let drag_offset = self.drag_offset();
        let extent_px = Dp(if self.drag.extent() > 0.0 {
            self.drag.extent()
        } else {
            320.0
        })
        .to_pixels_f32();
        let drag_dim = if extent_px > 1.0 {
            (1.0 - (drag_offset.max(0.0) / extent_px)).clamp(0.0, 1.0)
        } else {
            1.0
        };
        (
            self.is_open,
            self.motion.sample(),
            drag_offset,
            self.resize_fraction(),
            self.back_scales(back),
            back,
            drag_dim,
        )
    }

    fn resize_fraction(&self) -> f64 {
        self.resize.value.clamp(0.0, 1.0)
    }

    fn expansion_fraction(&self) -> f64 {
        match self.expansion {
            BottomSheetExpansion::PartiallyExpanded => 0.0,
            BottomSheetExpansion::Expanded => 1.0,
        }
    }

    fn set_dragging(&mut self, dragging: bool) {
        self.is_dragging = dragging;
        if dragging {
            self.drag.grab();
            self.resize.snap(self.resize.value.clamp(0.0, 1.0));
            self.resize_origin = self.expansion;
        }
    }

    fn apply_drag_delta(&mut self, delta_y: f32) -> f32 {
        if !self.is_dragging {
            self.set_dragging(true);
        }
        let mut remaining = delta_y;
        let mut consumed = 0.0;
        if remaining < 0.0 && self.drag_offset() > 0.0 {
            let delta = self.drag.apply_delta(remaining);
            consumed += delta;
            remaining -= delta;
        }
        if self.resize_range.0 > 0.0 {
            let before = self.resize.value.clamp(0.0, 1.0);
            let after =
                (before - Dp::from_pixels_f32(remaining).0 / self.resize_range.0).clamp(0.0, 1.0);
            self.resize.snap(after);
            let delta = Dp((before - after) * self.resize_range.0).to_pixels_f32();
            consumed += delta;
            remaining -= delta;
        }
        if remaining > 0.0 {
            consumed += self.drag.apply_delta(remaining);
        }
        consumed
    }

    fn drag_offset(&self) -> f32 {
        self.drag.offset()
    }

    fn complete_drag(&mut self, velocity: f32, released_at: Option<Instant>) -> bool {
        self.is_dragging = false;
        self.requests = self.requests.wrapping_add(1);
        if self.resize_range.0 > 0.0 && self.resize.value > 0.0 {
            let velocity = Dp::from_pixels_f32(velocity).0;
            let expanded = if velocity.abs() >= 125.0 {
                velocity < 0.0
            } else {
                self.resize.value >= 0.5
            };
            self.expansion = if expanded {
                BottomSheetExpansion::Expanded
            } else {
                BottomSheetExpansion::PartiallyExpanded
            };
            self.resize.velocity = -velocity / self.resize_range.0;
            self.resize
                .request_start_at(self.expansion_fraction(), Spec::Spatial, released_at);
            self.drag.settle();
            false
        } else {
            if self.resize_range.0 > 0.0 {
                self.partially_expand();
            }
            let open_fraction = self.motion.position_fraction();
            self.drag
                .release(velocity, 56.0, 125.0, open_fraction, 320.0, released_at)
        }
    }

    fn cancel_drag(&mut self) {
        self.is_dragging = false;
        self.expansion = self.resize_origin;
        self.resize
            .request_retarget(self.expansion_fraction(), Spec::Spatial);
        self.drag.settle();
        self.requests = self.requests.wrapping_add(1);
    }
}
impl Default for BottomSheetController {
    fn default() -> Self {
        Self::new(false)
    }
}

/// Compute Y position for bottom sheet placement.
fn compute_bottom_sheet_y(
    parent_height: Px,
    child_height: Px,
    progress: f32,
    is_open: bool,
    drag_offset: f32,
) -> f32 {
    let parent = parent_height.0 as f32;
    let child = child_height.0 as f32;
    let y = if is_open {
        parent - child * progress
    } else {
        parent - child * (1.0 - progress)
    };
    y + drag_offset
}

async fn bottom_sheet_drag_detector(
    mut scope: tessera_ui::PointerInputScope,
    controller: State<BottomSheetController>,
    velocity_tracker: State<Option<ScrollVelocityTracker>>,
    interaction: State<InteractionState>,
    on_close: Callback,
) {
    detect_drag_gestures(
        &mut scope,
        DragGestureConfig {
            axis: Some(DragAxis::Vertical),
            ..Default::default()
        },
        |down| {
            velocity_tracker.set(Some(ScrollVelocityTracker::new(
                down.change.timestamp,
                Duration::from_millis(90),
                Duration::from_millis(65),
            )));
            interaction.with_mut(InteractionState::release);
            controller.with_mut(|controller| controller.set_dragging(true));
        },
        |event, change, delta| {
            let consumed = controller.with_mut(|controller| controller.apply_drag_delta(delta.y));
            let window = event
                .local_to_window
                .map_vector(PxPosition::from_f32_xy(0.0, consumed));
            velocity_tracker.with_mut(|tracker| {
                if let Some(tracker) = tracker {
                    tracker.push_delta(change.timestamp, window.x, window.y);
                }
            });
        },
        |event, change| {
            let velocity = velocity_tracker.with_mut(|tracker| {
                tracker
                    .take()
                    .and_then(|mut tracker| tracker.resolve(change.timestamp))
                    .map(|velocity| {
                        event
                            .local_to_window
                            .inverse_vector(PxPosition::from_f32_xy(0.0, velocity.y))
                            .y
                    })
                    .unwrap_or(0.0)
            });
            if controller
                .with_mut(|controller| controller.complete_drag(velocity, Some(change.timestamp)))
            {
                on_close.call();
            }
        },
        || {
            if velocity_tracker.is_alive() {
                velocity_tracker.set(None);
            }
            if controller.is_alive() {
                controller.with_mut(BottomSheetController::cancel_drag);
            }
        },
    )
    .await;
}

async fn bottom_sheet_body_pointer_detector(
    mut scope: tessera_ui::PointerInputScope,
    controller: State<BottomSheetController>,
    on_close: Callback,
) {
    struct DragLease {
        controller: State<BottomSheetController>,
        claimed: bool,
    }
    impl Drop for DragLease {
        fn drop(&mut self) {
            if self.claimed && self.controller.is_alive() {
                self.controller.with_mut(BottomSheetController::cancel_drag);
            }
        }
    }
    loop {
        let Some(down) = scope
            .await_first_down(
                PointerEventPass::Initial,
                Some(PressKeyEventType::Left),
                tessera_ui::DownRequirement::Any,
            )
            .await
        else {
            return;
        };
        let Some(start) = down.position else { continue };
        let mut previous = start;
        let mut drag = DragLease {
            controller,
            claimed: false,
        };
        let mut velocity = ScrollVelocityTracker::new(
            down.change.timestamp,
            Duration::from_millis(90),
            Duration::from_millis(65),
        );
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
                    break;
                }
                CursorEventContent::Released(_) => {
                    if drag.claimed && !change.is_consumed() {
                        drag.claimed = false;
                        let resolved_velocity = velocity
                            .resolve(change.timestamp)
                            .map(|v| {
                                event
                                    .local_to_window
                                    .inverse_vector(PxPosition::from_f32_xy(0.0, v.y))
                                    .y
                            })
                            .unwrap_or(0.0);
                        if controller.with_mut(|c| {
                            c.complete_drag(resolved_velocity, Some(change.timestamp))
                        }) {
                            on_close.call();
                        }
                    }
                    break;
                }
                CursorEventContent::Moved(point) => {
                    let travel = point - start;
                    let delta = point - previous;
                    previous = point;
                    if !drag.claimed
                        && (travel.y.abs() < Dp(8.0).to_pixels_f32()
                            || travel.y.abs() <= travel.x.abs())
                    {
                        continue;
                    }
                    let event = scope.await_pointer_event(PointerEventPass::Main).await;
                    if event.is_cancelled() {
                        return;
                    }
                    if let Some(mut change) = event.changes.into_iter().find(|change| {
                        change.pointer_id == down.change.pointer_id && !change.is_consumed()
                    }) {
                        let window_delta = delta;
                        let local = event.local_to_window.inverse_vector(window_delta);
                        let consumed = controller.with_mut(|controller| {
                            if !drag.claimed {
                                controller.set_dragging(true);
                            }
                            controller.apply_drag_delta(local.y)
                        });
                        drag.claimed = true;
                        let consumed_window = event
                            .local_to_window
                            .map_vector(PxPosition::from_f32_xy(0.0, consumed));
                        velocity.push_delta(change.timestamp, 0.0, consumed_window.y);
                        change.consume();
                    } else {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
}

fn place_bottom_sheet_if_present(
    input: &mut MeasureScope<'_>,
    result: &mut LayoutResult,
    is_open: bool,
    drag_offset: f32,
    progress: f32,
    resize_fraction: f64,
    partial_height: Option<Dp>,
    controller: State<BottomSheetController>,
    resize_range: State<Option<Dp>>,
) {
    let children = input.children();
    let bottom_sheet = children[1];

    let parent_width = input
        .parent_constraint()
        .width()
        .resolve_max()
        .unwrap_or(Px(0));
    let parent_height = input
        .parent_constraint()
        .height()
        .resolve_max()
        .unwrap_or(Px(0));

    let max_width_px = Dp(640.0).to_px();
    let is_large_screen = parent_width > max_width_px;

    let sheet_width = if is_large_screen {
        max_width_px.min((parent_width - Dp(112.0).to_px()).max(Px::ZERO))
    } else {
        parent_width
    };

    // M3 Spec: Top margin 56dp or 72dp.
    let top_margin = if is_large_screen {
        Dp(56.0).to_px()
    } else {
        Dp(72.0).to_px()
    };
    let max_height = (parent_height - top_margin).max(Px(0));

    let constraint = Constraint::new(sheet_width, AxisConstraint::new(Px::ZERO, Some(max_height)));

    let natural_size = match bottom_sheet.measure(input, &constraint) {
        Ok(s) => s,
        Err(_) => return,
    };
    let partial_height = partial_height
        .map(|height| height.to_px().max(Dp(48.0).to_px()).min(max_height))
        .unwrap_or(natural_size.height);
    let range = Dp::from(max_height - partial_height);
    if resize_range.get() != Some(range) {
        resize_range.set(Some(range));
        controller.with_mut(|controller| {
            controller.resize_range = range;
            controller.can_resize = range.0 > 0.0;
        });
    }
    let height = partial_height
        + Px::from_f32(((max_height - partial_height).to_f32() * resize_fraction as f32).round());
    let child_size = if height == natural_size.height {
        natural_size
    } else {
        match bottom_sheet.measure(
            input,
            &Constraint::new(sheet_width, AxisConstraint::exact(height)),
        ) {
            Ok(size) => size,
            Err(_) => return,
        }
    };

    let y = compute_bottom_sheet_y(
        parent_height,
        child_size.height,
        progress,
        is_open,
        drag_offset,
    );

    let x = if is_large_screen {
        (parent_width - child_size.width) / 2
    } else {
        Px(0)
    };

    result.place_child(bottom_sheet, PxPosition::from_f32_xy(x.0 as f32, y));
}
#[tessera]
fn bottom_sheet_drag_handle(
    controller: Option<State<BottomSheetController>>,
    on_close: Option<Callback>,
) {
    let on_close = on_close.unwrap_or_default();
    let controller = controller.expect("bottom_sheet_drag_handle requires controller");
    let velocity_tracker = remember(|| None::<ScrollVelocityTracker>);
    let interaction = remember(InteractionState::new);
    let focus = remember(FocusRequester::new).get();
    let modifier = Modifier::new()
        .clickable(ClickableArgs {
            enabled: controller.with(|controller| controller.can_resize),
            label: Some(I18N.text("md3-drag-handle")),
            focus_requester: Some(focus),
            interaction_state: Some(interaction),
            on_click: Callback::new(move || {
                controller.with_mut(BottomSheetController::toggle_expansion)
            }),
            ..Default::default()
        })
        .pointer_input((controller, on_close), move |scope| {
            bottom_sheet_drag_detector(scope, controller, velocity_tracker, interaction, on_close)
        });

    layout(Stack).modifier(modifier).child(move || {
        column()
            .modifier(Modifier::new().fill_max_width())
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                spacer().modifier(Modifier::new().height(Dp(10.0)));
                let scheme = use_context::<MaterialTheme>()
                    .expect("MaterialTheme must be provided")
                    .get()
                    .color_scheme;
                surface()
                    .style(if focus.is_focus_visible() {
                        SurfaceStyle::Outlined {
                            color: scheme.secondary,
                            width: Dp(2.0),
                        }
                    } else {
                        tessera_ui::Color::TRANSPARENT.into()
                    })
                    .shape(Shape::CAPSULE)
                    .modifier(Modifier::new().size(Dp(56.0), Dp(28.0)))
                    .block_input(false)
                    .content_alignment(crate::alignment::Alignment::Center)
                    .child(move || {
                        surface()
                            .style(scheme.on_surface_variant.with_alpha(0.4).into())
                            .shape(Shape::CAPSULE)
                            .modifier(Modifier::new().size(Dp(32.0), Dp(4.0)))
                            .block_input(false)
                            .child(|| {});
                    });
                spacer().modifier(Modifier::new().height(Dp(10.0)));
            });
    });
}

fn bottom_sheet_pre_scroll(
    controller: State<BottomSheetController>,
    input: PreScrollInput,
) -> ScrollDelta {
    if input.source != tessera_ui::ScrollEventSource::Touch
        || input.available.y >= 0.0
        || controller.with(|c| {
            c.drag_offset() <= 0.0 && (c.resize_fraction() >= 1.0 || c.resize_range.0 <= 0.0)
        })
    {
        return ScrollDelta::ZERO;
    }
    let consumed_y = controller.with_mut(|c| c.apply_drag_delta(input.available.y));
    ScrollDelta::new(0.0, consumed_y)
}

fn bottom_sheet_post_scroll(
    controller: State<BottomSheetController>,
    input: PostScrollInput,
) -> ScrollDelta {
    if input.source != tessera_ui::ScrollEventSource::Touch || input.available.y <= 0.0 {
        return ScrollDelta::ZERO;
    }
    let consumed_y = controller.with_mut(|c| c.apply_drag_delta(input.available.y));
    ScrollDelta::new(0.0, consumed_y)
}

fn bottom_sheet_pre_fling(
    controller: State<BottomSheetController>,
    on_close: Callback,
    input: PreFlingInput,
) -> ScrollVelocity {
    if controller.with(|c| !c.is_dragging && c.drag_offset() <= 0.0) {
        return ScrollVelocity::ZERO;
    }
    let resizing = controller.with(|c| c.resize_range.0 > 0.0 && c.resize_fraction() > 0.0);
    let should_close = controller.with_mut(|c| c.complete_drag(input.available.y, None));
    if should_close {
        on_close.call();
    }
    ScrollVelocity::new(
        0.0,
        if resizing {
            input.available.y
        } else {
            input.available.y.max(0.0)
        },
    )
}

#[tessera]
fn bottom_sheet_content_wrapper(
    accessibility_label: Option<String>,
    nested_scroll_connection: Option<NestedScrollConnection>,
    bottom_sheet_content: Option<RenderSlot>,
    controller: Option<State<BottomSheetController>>,
    back_scale_x: Option<f32>,
    back_scale_y: Option<f32>,
    back_translation: Option<PxPosition>,
    on_close: Option<Callback>,
) {
    let on_close = on_close.unwrap_or_default();
    let back_scale_x = back_scale_x.unwrap_or(1.0).max(0.01);
    let back_scale_y = back_scale_y.unwrap_or(1.0).max(0.01);
    let back_translation = back_translation.unwrap_or(PxPosition::ZERO);
    let controller = controller.expect("bottom_sheet_content_wrapper requires controller");
    let bottom_sheet_content =
        bottom_sheet_content.expect("bottom_sheet_content_wrapper requires sheet content");
    let nested_scroll_connection =
        nested_scroll_connection.expect("sheet content requires its nested scroll connection");
    let scope = remember(FocusScopeNode::new).get();
    let modifier = dialog_semantics(
        Modifier::new()
            .focus_scope(Some(scope))
            .focus_properties(FocusProperties::new().skip_traversal(true))
            .focus_traversal_policy(
                FocusTraversalPolicy::linear()
                    .wrap(true)
                    .tab_navigation(true),
            ),
        accessibility_label,
        true,
    );
    visual_layer()
        .scale_x(back_scale_x)
        .scale_y(back_scale_y)
        .pivot([0.5, 1.0])
        .translation(back_translation)
        .child(move || {
            let bottom_sheet_content = bottom_sheet_content;
            let nested_scroll_connection = nested_scroll_connection.clone();
            layout(Stack).modifier(modifier.clone()).child(move || {
                let bottom_sheet_content = bottom_sheet_content;
                let nested_scroll_connection = nested_scroll_connection.clone();
                let content_wrapper = RenderSlot::new(move || {
                    let bottom_sheet_content = bottom_sheet_content;
                    let nested_scroll_connection = nested_scroll_connection.clone();
                    column()
                        .modifier(
                            Modifier::new()
                                .fill_max_width()
                                .pointer_input((controller, on_close), move |scope| {
                                    bottom_sheet_body_pointer_detector(scope, controller, on_close)
                                })
                                .nested_scroll(nested_scroll_connection.clone()),
                        )
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .children(move || {
                            bottom_sheet_drag_handle()
                                .controller(controller)
                                .on_close_shared(on_close);

                            bottom_sheet_content.render();
                        });
                });
                surface()
                    .style(
                        use_context::<MaterialTheme>()
                            .expect("MaterialTheme must be provided")
                            .get()
                            .color_scheme
                            .surface_container_low
                            .into(),
                    )
                    .shape(Shape::RoundedRectangle {
                        top_left: RoundedCorner::manual(Dp(28.0), 3.0),
                        top_right: RoundedCorner::manual(Dp(28.0), 3.0),
                        bottom_right: RoundedCorner::manual(Dp(0.0), 3.0),
                        bottom_left: RoundedCorner::manual(Dp(0.0), 3.0),
                    })
                    .modifier(Modifier::new().fill_max_width().on_layout_coordinates(
                        move |coordinates: tessera_ui::LayoutCoordinates| {
                            if controller.with(|c| c.back.sample().progress > 0.0) {
                                return;
                            }
                            let width =
                                Dp::from_pixels_f64(f64::from(coordinates.local_size.width.0)).0;
                            let extent =
                                Dp::from_pixels_f64(f64::from(coordinates.local_size.height.0)).0;
                            if controller
                                .with(|c| c.drag.extent() != extent || c.sheet_width_dp != width)
                            {
                                controller.with_mut(|c| {
                                    c.sheet_width_dp = width;
                                    c.drag.set_extent(extent);
                                });
                            }
                        },
                    ))
                    .block_input(true)
                    .child_shared(content_wrapper);
            });
        });
}

/// # bottom_sheet
///
/// Provides a modal bottom sheet for contextual actions or information.
///
/// ## Usage
///
/// Show contextual menus, supplemental information, or simple forms without
/// navigating away from the main screen.
///
/// ## Parameters
///
/// - `accessibility_label` — accessible name describing the dialog or sheet.
/// - `controller` — controls visibility and expansion. Keep the component
///   mounted when closing so its exit animation can finish.
/// - `on_close_request` — called on a scrim tap, unhandled Escape, system back,
///   or a dismissing drag. Defaults to closing the controller.
/// - `partial_height` — optional partial height, including the drag handle;
///   defaults to the content's natural height. It is limited to the available
///   height and is at least 48dp when that space is available.
/// - `bottom_sheet_content` — optional content rendered inside the sheet.
///
/// ## Examples
///
/// ```
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
/// use tessera_components::md3::{bottom_sheet::{BottomSheetController, bottom_sheet}, text::text};
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// use tessera_ui::remember;
///
/// # material_theme()
/// #     .theme(|| MaterialTheme::default())
/// #     .child(|| {
/// let controller = remember(|| BottomSheetController::new(true));
/// bottom_sheet(controller)
///     .accessibility_label("Additional options")
///     .partial_height(tessera_ui::Dp(240.0))
///     .bottom_sheet_content(|| text("More options"));
/// #     });
/// # }
/// ```
#[tessera]
pub fn bottom_sheet(
    controller: State<BottomSheetController>,
    #[prop(into)] accessibility_label: Option<String>,
    on_close_request: Option<Callback>,
    partial_height: Option<Dp>,
    bottom_sheet_content: Option<RenderSlot>,
) {
    let on_close_request = match on_close_request {
        Some(callback) => callback,
        None => Callback::new(move || controller.with_mut(BottomSheetController::close)),
    };
    let partial_height = partial_height.filter(|height| height.0.is_finite());
    let bottom_sheet_content = bottom_sheet_content.unwrap_or_else(RenderSlot::empty);
    let (
        is_open,
        visibility,
        drag_offset,
        resize_fraction,
        (back_scale_x, back_scale_y),
        back,
        drag_dim,
    ) = controller.with(BottomSheetController::snapshot);
    // Separate anchor feedback keeps dismissal state out of measurement
    // dependencies.
    let resize_range = remember_with_key(controller, || None::<Dp>);
    let is_animating = controller.with(|c| c.is_animating());
    if is_animating {
        launch(
            controller.with(|c| c.requests),
            run_frames(controller, BottomSheetController::advance),
        );
    }

    let show_bottom_sheet = is_open || is_animating;
    let progress = if is_open {
        visibility.position
    } else {
        1.0 - visibility.position
    };
    let edge_dir = match back.edge {
        BackSwipeEdge::Left => 1.0,
        BackSwipeEdge::Right => -1.0,
    };
    let back_translation =
        PxPosition::from_f32_xy(Dp(8.0).to_pixels_f32() * back.progress * edge_dir, 0.0);

    if show_bottom_sheet {
        let scrim_alpha = back_scrim_alpha(visibility.opacity * drag_dim * 0.32, back.progress);
        let scrim = use_context::<MaterialTheme>()
            .expect("MaterialTheme must be provided")
            .get()
            .color_scheme
            .scrim
            .with_alpha(scrim_alpha);
        popup(WindowOrigin)
            .modal(true)
            .dismiss_on_outside_press(false)
            .dismiss_on_escape(is_open)
            .dismiss_on_back(is_open)
            .on_back_preview(move |event| {
                controller.with_mut(|controller| controller.preview_back(event));
            })
            .on_dismiss_request(on_close_request)
            .child(move || {
                let accessibility_label = accessibility_label.clone();
                layout(BottomSheetLayout {
                    progress,
                    is_open,
                    drag_offset,
                    resize_fraction,
                    partial_height,
                    controller,
                    resize_range,
                })
                .child(move || {
                    modal_scrim(scrim).on_dismiss_optional(is_open.then_some(on_close_request));

                    let connection = NestedScrollConnection::new()
                        .with_pre_scroll_handler(CallbackWith::new(move |input| {
                            bottom_sheet_pre_scroll(controller, input)
                        }))
                        .with_post_scroll_handler(CallbackWith::new(move |input| {
                            bottom_sheet_post_scroll(controller, input)
                        }))
                        .with_pre_fling_handler(CallbackWith::new(move |input| {
                            bottom_sheet_pre_fling(controller, on_close_request, input)
                        }));
                    bottom_sheet_content_wrapper()
                        .nested_scroll_connection(connection)
                        .accessibility_label_optional(accessibility_label.clone())
                        .bottom_sheet_content_shared(bottom_sheet_content)
                        .controller(controller)
                        .back_scale_x(back_scale_x)
                        .back_scale_y(back_scale_y)
                        .back_translation(back_translation)
                        .on_close_shared(on_close_request);
                });
            });
    }
}

#[derive(Clone, PartialEq)]
struct BottomSheetLayout {
    progress: f32,
    is_open: bool,
    drag_offset: f32,
    resize_fraction: f64,
    partial_height: Option<Dp>,
    controller: State<BottomSheetController>,
    resize_range: State<Option<Dp>>,
}

impl tessera_ui::LayoutPolicy for BottomSheetLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self.resize_fraction == other.resize_fraction
            && self.partial_height == other.partial_height
            && self.controller == other.controller
            && self.resize_range == other.resize_range
    }

    fn place(
        &self,
        input: &PlacementScope<'_>,
        _inner: &PlacementResult,
    ) -> Option<PlacementResult> {
        let children = input.children();
        let scrim = children.first()?;
        let mut result = LayoutResult::new(input.size());
        result.place_child(*scrim, PxPosition::ZERO);
        if let Some(sheet) = children.get(1) {
            let parent_width = input
                .parent_constraint()
                .width()
                .resolve_max()
                .unwrap_or(Px::ZERO);
            let parent_height = input
                .parent_constraint()
                .height()
                .resolve_max()
                .unwrap_or(Px::ZERO);
            let size = sheet.size();
            let x = if parent_width >= Dp(640.0).to_px() {
                (parent_width - size.width) / 2
            } else {
                Px::ZERO
            };
            let y = compute_bottom_sheet_y(
                parent_height,
                size.height,
                self.progress,
                self.is_open,
                self.drag_offset,
            );
            result.place_child(*sheet, PxPosition::from_f32_xy(x.0 as f32, y));
        }
        Some(result.into_placement_result())
    }

    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        let child_constraint = input.parent_constraint().without_min();
        let scrim = children[0];
        let scrim_size = scrim.measure(input, &child_constraint)?;
        result.place_child(scrim, PxPosition::ZERO);

        place_bottom_sheet_if_present(
            input,
            &mut result,
            self.is_open,
            self.drag_offset,
            self.progress,
            self.resize_fraction,
            self.partial_height,
            self.controller,
            self.resize_range,
        );

        Ok(result.with_size(scrim_size.size()))
    }
}

#[cfg(test)]
mod placement_tests {
    use tessera_ui::Px;

    use super::compute_bottom_sheet_y;

    #[test]
    fn reversing_directions_keeps_fractional_sheet_placement_and_drag_offsets() {
        for (open, progress) in [(true, 0.3125), (false, 0.6875)] {
            assert_eq!(
                compute_bottom_sheet_y(Px(600), Px(120), progress, open, 4.25),
                566.75
            );
        }
    }
}

#[cfg(test)]
#[path = "bottom_sheet_tests.rs"]
mod accessibility_tests;
