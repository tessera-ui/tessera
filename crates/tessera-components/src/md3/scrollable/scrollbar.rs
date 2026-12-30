//! Scrollbar components for scrollable viewports.
//!
//! ## Usage
//!
//! Show and drag scroll thumbs beside overflowing content.

use std::{cell::Cell, time::Duration};

use tessera_foundation::{
    modifier::ModifierExt as _,
    pointer_gestures::{
        DragAxis, DragGestureConfig, TapGesture, TapGestureConfig, detect_drag_gestures,
        detect_tap_gestures,
    },
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, Color, ComputedData, Constraint,
    Dp, LayoutResult, MeasurementError, Modifier, PointerEventPass, Px, PxPosition,
    SemanticsModifierNode, State,
    accesskit::{Action, Role},
    launch_once,
    layout::{MeasureScope, PlacementResult, PlacementScope},
    modifier::ModifierCapabilityExt as _,
    remember, tessera,
    time::Instant,
    use_context, with_frame_time,
};

use crate::{
    animation::material_motion::{Scalar, Spec},
    md3::{
        scrollable::{ScrollBarBehavior, ScrollableController, ScrollbarWheelModifierNode},
        surface::surface,
        text_input::TextInputController,
        theme::{MaterialColorScheme, MaterialTheme},
    },
    modifier::with_pointer_input,
    nested_scroll::NestedScrollConnection,
    shape_def::Shape,
};

/// Material Design 3 defaults for the scrollbar components.
///
/// A Material 3 scrollbar is a rounded thumb over the content; it has no
/// persistent track. The thumb uses the `on-surface` hue at a low opacity so
/// it stays legible on both light and dark surfaces.
pub struct ScrollbarDefaults;

impl ScrollbarDefaults {
    /// Default scrollbar thickness.
    pub const THICKNESS: Dp = Dp(8.0);

    /// Default thumb opacity over the surface.
    pub const THUMB_ALPHA: f32 = 0.5;

    /// Thumb opacity while the pointer hovers or drags the thumb.
    pub const THUMB_HOVER_ALPHA: f32 = 0.7;

    /// Returns the default thumb color for the provided scheme.
    pub fn thumb_color(scheme: &MaterialColorScheme) -> Color {
        scheme.on_surface.with_alpha(Self::THUMB_ALPHA)
    }

    /// Returns the thumb color used while hovering or dragging.
    pub fn thumb_hover_color(scheme: &MaterialColorScheme) -> Color {
        scheme.on_surface.with_alpha(Self::THUMB_HOVER_ALPHA)
    }
}

#[derive(Clone, PartialEq, Copy, Default)]
enum ScrollOrientation {
    #[default]
    Vertical,
    Horizontal,
}

impl ScrollOrientation {
    fn position(self, main: Px, cross: Px) -> PxPosition {
        match self {
            Self::Vertical => PxPosition::new(cross, main),
            Self::Horizontal => PxPosition::new(main, cross),
        }
    }

    fn extent(self, size: ComputedData) -> Px {
        match self {
            Self::Vertical => size.height,
            Self::Horizontal => size.width,
        }
    }

    fn size(self, main: Px, cross: Px) -> tessera_ui::PxSize {
        match self {
            Self::Vertical => tessera_ui::PxSize::new(cross, main),
            Self::Horizontal => tessera_ui::PxSize::new(main, cross),
        }
    }

    fn axis_px(self, point: PxPosition) -> Px {
        match self {
            Self::Vertical => point.y_px(),
            Self::Horizontal => point.x_px(),
        }
    }

    fn cursor(self, point: PxPosition) -> (f32, f32) {
        match self {
            Self::Vertical => (point.y, point.x),
            Self::Horizontal => (point.x, point.y),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct ZeroLayout;

impl tessera_ui::LayoutPolicy for ZeroLayout {
    fn measure(&self, _input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        Ok(LayoutResult::new(ComputedData::ZERO))
    }
}

#[cfg(test)]
const HOVER_FADE_DURATION_SECS: f32 = 0.2;
const AUTO_HIDE_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Clone, PartialEq)]
struct ScrollBarLayout {
    orientation: ScrollOrientation,
    target: ScrollbarTarget,
    total: Px,
    visible: Px,
    explicit_offset: Option<Px>,
}

impl ScrollBarLayout {
    fn thumb_offset(&self) -> PxPosition {
        let current_offset = self.explicit_offset.unwrap_or_else(|| match self.target {
            ScrollbarTarget::Viewport(state) => {
                state.with(|c| self.orientation.axis_px(c.child_position()))
            }
            ScrollbarTarget::Editor(_) => Px::ZERO,
        });
        let (extent, travel) = match self.target {
            ScrollbarTarget::Viewport(_) => (self.total, self.visible),
            ScrollbarTarget::Editor(_) => (
                self.total - self.visible,
                self.visible - compute_thumb_size(self.visible, self.total),
            ),
        };
        let progress = if extent <= Px::ZERO {
            0.0
        } else {
            current_offset.to_f32().abs() / extent.to_f32()
        };
        self.orientation
            .position(Px::from_f32(travel.to_f32() * progress), Px::ZERO)
    }
}

impl tessera_ui::LayoutPolicy for ScrollBarLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        let track = children[0];
        let size = track.measure(input, &Constraint::NONE)?;
        result.place_child(track, PxPosition::ZERO);

        let thumb = children[1];
        thumb.measure(input, &Constraint::NONE)?;
        let thumb_offset = input.placement(|| self.thumb_offset());
        result.place_child(thumb, thumb_offset);

        Ok(result.with_size(size.size()))
    }

    fn measure_eq(&self, _other: &Self) -> bool {
        true
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn place(
        &self,
        input: &PlacementScope<'_>,
        _inner: &PlacementResult,
    ) -> Option<PlacementResult> {
        let mut result = LayoutResult::default();
        let children = input.children();
        let Some(&track) = children.first() else {
            return Some(result.into_placement_result());
        };
        result.place_child(track, PxPosition::ZERO);
        let Some(&thumb) = children.get(1) else {
            return Some(result.into_placement_result());
        };
        result.place_child(thumb, self.thumb_offset());
        Some(result.into_placement_result())
    }
}

#[derive(Clone, PartialEq)]
struct ScrollBarConfig {
    total: Px,
    visible: Px,
    explicit_offset: Option<Px>,
    thickness: Dp,
    target: ScrollbarTarget,
    scrollbar_behavior: ScrollBarBehavior,
    track_color: Color,
    thumb_color: Color,
    thumb_hover_color: Color,
    scrollbar_controller: Option<ScrollBarController>,
}

#[derive(Clone, Copy, PartialEq)]
enum ScrollbarTarget {
    Viewport(State<ScrollableController>),
    Editor(State<TextInputController>),
}

impl ScrollBarConfig {
    fn resolved_offset(&self, orientation: ScrollOrientation) -> Px {
        self.explicit_offset.unwrap_or_else(|| match self.target {
            ScrollbarTarget::Viewport(state) => {
                state.with(|c| orientation.axis_px(c.child_position()))
            }
            ScrollbarTarget::Editor(_) => Px::ZERO,
        })
    }

    fn target_position(&self, orientation: ScrollOrientation) -> PxPosition {
        match self.target {
            ScrollbarTarget::Viewport(state) => state.with(|c| c.target_position()),
            ScrollbarTarget::Editor(_) => {
                orientation.position(self.resolved_offset(orientation), Px::ZERO)
            }
        }
    }

    fn move_to(&self, orientation: ScrollOrientation, position: PxPosition, immediate: bool) {
        match self.target {
            ScrollbarTarget::Viewport(state) => state.with_mut(|c| {
                if immediate {
                    c.set_scroll_position(position);
                } else {
                    c.set_target_position(position);
                }
            }),
            ScrollbarTarget::Editor(state) => state.with_mut(|c| {
                c.set_scrollbar_offset(
                    -orientation.axis_px(position),
                    orientation == ScrollOrientation::Horizontal,
                );
            }),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Default)]
/// Mutable state shared by a scrollbar and its viewport.
pub struct ScrollBarInteractionState {
    /// Whether the scrollbar's thumb is currently being dragged.
    pub is_dragging: bool,
    /// Whether the active pointer press started on the thumb.
    pub pressed_on_thumb: bool,
    /// Whether the scrollbar's thumb is currently being hovered.
    pub is_hovered: bool,
    /// Blend from the resting thumb color (0.0) to the hover color (1.0).
    pub hover_progress: f32,
    /// Counts scroll activity; each change restarts the AutoHide timeout.
    pub scroll_activity: u64,
    /// Whether the scrollbar should be visible (for AutoHide behavior).
    pub should_be_visible: bool,
}

/// An explicit owner of the interaction state shared by a scrollbar and viewport.
#[derive(Clone, Copy, PartialEq)]
pub struct ScrollBarController {
    owner: ScrollBarOwner,
}

#[derive(Clone, Copy, PartialEq)]
enum ScrollBarOwner {
    External(State<ScrollBarInteractionState>),
    Viewport {
        controller: State<ScrollableController>,
        vertical: bool,
    },
}

impl ScrollBarController {
    /// Shares a component-owned scrollbar interaction state.
    pub fn new(state: State<ScrollBarInteractionState>) -> Self {
        Self {
            owner: ScrollBarOwner::External(state),
        }
    }

    pub(crate) fn viewport(controller: State<ScrollableController>, vertical: bool) -> Self {
        Self {
            owner: ScrollBarOwner::Viewport {
                controller,
                vertical,
            },
        }
    }

    /// Reads the current interaction state.
    pub fn read(&self) -> ScrollBarInteractionState {
        match self.owner {
            ScrollBarOwner::External(state) => state.get(),
            ScrollBarOwner::Viewport {
                controller,
                vertical,
            } => controller.with(|controller| {
                if vertical {
                    controller.scrollbar_state_v
                } else {
                    controller.scrollbar_state_h
                }
            }),
        }
    }

    pub(super) fn read_untracked(&self) -> ScrollBarInteractionState {
        match self.owner {
            ScrollBarOwner::External(state) => state.get(),
            ScrollBarOwner::Viewport {
                controller,
                vertical,
            } => controller.with_untracked(|controller| {
                if vertical {
                    controller.scrollbar_state_v
                } else {
                    controller.scrollbar_state_h
                }
            }),
        }
    }

    /// Updates the owning state and invalidates its readers.
    pub fn with_mut<R>(&self, update: impl FnOnce(&mut ScrollBarInteractionState) -> R) -> R {
        match self.owner {
            ScrollBarOwner::External(state) => state.with_mut(update),
            ScrollBarOwner::Viewport {
                controller,
                vertical,
            } => controller.with_mut(|controller| {
                let result = update(if vertical {
                    &mut controller.scrollbar_state_v
                } else {
                    &mut controller.scrollbar_state_h
                });
                controller.notify_scrollbar_interaction(vertical);
                result
            }),
        }
    }
}

fn calculate_target_pos(
    orientation: ScrollOrientation,
    cursor_adjusted: f32,
    track_extent: Px,
    thumb_extent: Px,
    total: Px,
    visible: Px,
    fallback: PxPosition,
) -> PxPosition {
    // If the thumb cannot move, return the provided fallback (avoids locking
    // inside this helper).
    let thumb_scrollable_range = track_extent - thumb_extent;
    if thumb_scrollable_range <= Px::ZERO {
        return fallback;
    }

    let progress = (cursor_adjusted / thumb_scrollable_range.to_f32()).clamp(0.0, 1.0);

    let content_scrollable_range = total - visible;
    if content_scrollable_range <= Px::ZERO {
        return PxPosition::ZERO;
    }

    let target = Px::from_f32(-progress * content_scrollable_range.to_f32());
    orientation.position(target, Px::ZERO)
}

fn compute_thumb_color(
    state: &ScrollBarInteractionState,
    thumb_color: Color,
    thumb_hover_color: Color,
) -> Color {
    thumb_color.lerp(&thumb_hover_color, state.hover_progress.clamp(0.0, 1.0))
}

fn hover_target(state: &ScrollBarInteractionState) -> f32 {
    if state.is_hovered || state.is_dragging {
        1.0
    } else {
        0.0
    }
}
#[allow(dead_code)]
fn should_show_scrollbar(args: &ScrollBarConfig, state: &ScrollBarController) -> bool {
    match args.scrollbar_behavior {
        ScrollBarBehavior::AlwaysVisible => true,
        ScrollBarBehavior::Hidden => false,
        ScrollBarBehavior::AutoHide => {
            let state_guard = state.read();
            state_guard.should_be_visible || state_guard.is_dragging || state_guard.is_hovered
        }
    }
}

fn needs_scrollbar_frame_tick(state: &ScrollBarInteractionState, auto_hide: bool) -> bool {
    state.hover_progress != hover_target(state)
        || (auto_hide && (state.should_be_visible || state.is_dragging || state.is_hovered))
}

/// Frame-driven hover fades and AutoHide timeouts of one scrollbar.
struct ScrollBarFrames {
    activity: Option<(u64, Instant)>,
    hover: Scalar,
    visibility: Scalar,
}

impl Default for ScrollBarFrames {
    fn default() -> Self {
        Self {
            activity: None,
            hover: Scalar::new(0.0),
            visibility: Scalar::new(0.0),
        }
    }
}

impl ScrollBarFrames {
    fn from_state(state: &ScrollBarInteractionState, auto_hide: bool, opacity: f32) -> Self {
        let initial_visibility = if auto_hide {
            f64::from(opacity.clamp(0.0, 1.0))
        } else {
            1.0
        };
        Self {
            activity: None,
            hover: Scalar::new(f64::from(state.hover_progress.clamp(0.0, 1.0))),
            visibility: Scalar::new(initial_visibility),
        }
    }

    fn advance(
        &mut self,
        state: &mut ScrollBarInteractionState,
        auto_hide: bool,
        now: Instant,
    ) -> bool {
        let hover = f64::from(hover_target(state));
        self.hover.retarget(hover, Spec::FastEffects, now);
        self.hover.advance(now);
        state.hover_progress = self.hover.value.clamp(0.0, 1.0) as f32;
        if auto_hide {
            if state.should_be_visible && !state.is_dragging && !state.is_hovered {
                let since = match self.activity {
                    Some((activity, since)) if activity == state.scroll_activity => since,
                    _ => {
                        self.activity = Some((state.scroll_activity, now));
                        now
                    }
                };
                if now.saturating_duration_since(since) > AUTO_HIDE_TIMEOUT {
                    state.should_be_visible = false;
                }
            } else if state.is_dragging || state.is_hovered {
                self.activity = Some((state.scroll_activity, now));
            }
            let visible = if state.should_be_visible || state.is_dragging || state.is_hovered {
                1.0
            } else {
                0.0
            };
            let spec = if visible > 0.5 {
                Spec::FastEffects
            } else {
                Spec::Effects
            };
            self.visibility.retarget(visible, spec, now);
            self.visibility.advance(now);
        } else {
            self.visibility.snap(1.0);
        }
        self.hover.is_animating()
            || state.hover_progress != hover_target(state)
            || (auto_hide
                && (state.should_be_visible
                    || state.is_dragging
                    || state.is_hovered
                    || self.visibility.is_animating()
                    || self.visibility.value > 0.01))
    }
}

async fn run_scrollbar_frames(
    state: ScrollBarController,
    auto_hide: bool,
    visibility_opacity: State<f32>,
) {
    let mut frames =
        ScrollBarFrames::from_state(&state.read(), auto_hide, visibility_opacity.get());
    loop {
        let running = with_frame_time(|now| {
            let mut next = state.read();
            let running = frames.advance(&mut next, auto_hide, now);
            if next != state.read() {
                state.with_mut(|state| *state = next);
            }
            let opacity = frames.visibility.value.clamp(0.0, 1.0) as f32;
            if (visibility_opacity.get() - opacity).abs() > f32::EPSILON {
                visibility_opacity.set(opacity);
            }
            running
        })
        .await;
        if !running {
            break;
        }
    }
}

fn mark_scroll_activity(state: &ScrollBarController, behavior: &ScrollBarBehavior) {
    if matches!(*behavior, ScrollBarBehavior::AutoHide) {
        state.with_mut(|state_guard| {
            state_guard.scroll_activity = state_guard.scroll_activity.wrapping_add(1);
            state_guard.should_be_visible = true;
        });
    }
}

fn compute_thumb_progress(args: &ScrollBarConfig, offset: Px) -> f32 {
    let extent = match args.target {
        ScrollbarTarget::Viewport(_) => args.total,
        ScrollbarTarget::Editor(_) => args.total - args.visible,
    };
    if extent <= Px::ZERO {
        0.0
    } else {
        offset.to_f32().abs() / extent.to_f32()
    }
}

fn compute_thumb_size(visible: Px, total: Px) -> Px {
    if total <= Px::ZERO {
        return visible.max(Px::ZERO);
    }
    let visible_len = visible.to_f32().abs();
    let total_len = total.to_f32().abs().max(1.0);
    let thumb = (visible_len * visible_len) / total_len;

    // Clamp the thumb size to ensure it's always visible and provides a
    // reasonable drag target.
    let min_thumb = (visible_len * 0.05).clamp(8.0, 32.0);
    Px::saturating_from_f32(thumb.max(min_thumb).min(visible_len))
}

fn thumb_offset_for(args: &ScrollBarConfig, offset: Px) -> f32 {
    let travel = match args.target {
        ScrollbarTarget::Viewport(_) => args.visible,
        ScrollbarTarget::Editor(_) => args.visible - compute_thumb_size(args.visible, args.total),
    };
    travel.to_f32() * compute_thumb_progress(args, offset)
}

fn thumb_offset(args: &ScrollBarConfig, orientation: ScrollOrientation) -> f32 {
    thumb_offset_for(args, args.resolved_offset(orientation))
}

fn cursor_on_thumb(
    orientation: ScrollOrientation,
    cursor: PxPosition,
    thickness: Px,
    offset: f32,
    extent: Px,
) -> bool {
    let (main, cross) = orientation.cursor(cursor);
    cross >= 0.0
        && cross <= thickness.to_f32()
        && main >= offset
        && main <= offset + extent.to_f32()
}

fn apply_scrollbar_semantics(
    accessibility: &mut AccessibilityNode,
    action_handler: &mut Option<AccessibilityActionHandler>,
    args: &ScrollBarConfig,
    state: &ScrollBarController,
    orientation: ScrollOrientation,
    progress: f32,
) {
    accessibility.role = Some(Role::ScrollBar);
    accessibility.label = Some(
        match orientation {
            ScrollOrientation::Vertical => "Vertical scrollbar",
            ScrollOrientation::Horizontal => "Horizontal scrollbar",
        }
        .to_string(),
    );

    let progress = progress.clamp(0.0, 1.0);
    accessibility.numeric_value = Some(progress as f64);
    accessibility.min_numeric_value = Some(0.0);
    accessibility.max_numeric_value = Some(1.0);
    accessibility.focusable = true;
    accessibility.actions.clear();
    accessibility.actions.push(Action::Increment);
    accessibility.actions.push(Action::Decrement);

    let args_clone = args.clone();
    let state_clone = *state;
    *action_handler = Some(Box::new(move |action| match action {
        Action::Increment => {
            scroll_accessibility_step(&args_clone, &state_clone, orientation, true)
        }
        Action::Decrement => {
            scroll_accessibility_step(&args_clone, &state_clone, orientation, false)
        }
        _ => {}
    }));
}

struct ScrollbarSemanticsModifierNode {
    args: ScrollBarConfig,
    state: ScrollBarController,
    orientation: ScrollOrientation,
}

impl SemanticsModifierNode for ScrollbarSemanticsModifierNode {
    fn apply(
        &self,
        accessibility: &mut AccessibilityNode,
        action_handler: &mut Option<AccessibilityActionHandler>,
    ) {
        let progress =
            compute_thumb_progress(&self.args, self.args.resolved_offset(self.orientation));
        apply_scrollbar_semantics(
            accessibility,
            action_handler,
            &self.args,
            &self.state,
            self.orientation,
            progress,
        );
    }
}

fn scroll_accessibility_step(
    args: &ScrollBarConfig,
    state: &ScrollBarController,
    orientation: ScrollOrientation,
    increment: bool,
) {
    let step_amount = (args.visible.to_f32() * 0.1).max(1.0);
    let step_px = Px::from_f32(step_amount);
    let delta = match orientation {
        ScrollOrientation::Vertical => {
            let dy = if increment { -step_px } else { step_px };
            PxPosition::new(Px::ZERO, dy)
        }
        ScrollOrientation::Horizontal => {
            let dx = if increment { -step_px } else { step_px };
            PxPosition::new(dx, Px::ZERO)
        }
    };

    let new_target = args
        .target_position(orientation)
        .saturating_offset(delta.x_px(), delta.y_px());
    args.move_to(orientation, new_target, false);

    mark_scroll_activity(state, &args.scrollbar_behavior);
}

fn update_drag(
    orientation: ScrollOrientation,
    cursor: Option<PxPosition>,
    calculate_target: &dyn Fn(Px) -> PxPosition,
    args: &ScrollBarConfig,
    state: &ScrollBarController,
) {
    if let Some(cursor_pos) = cursor {
        let new_target_pos = calculate_target(orientation.axis_px(cursor_pos));
        // Dragging the thumb is direct manipulation: the content has to follow
        // the pointer without the eased follow used for wheel notches.
        args.move_to(orientation, new_target_pos, true);
        mark_scroll_activity(state, &args.scrollbar_behavior);
    } else {
        // Cursor left window: stop dragging.
        state.with_mut(|state| state.is_dragging = false);
    }
}

fn update_hover_state(is_on_thumb: bool, state: &ScrollBarController) {
    if is_on_thumb != state.read().is_hovered {
        state.with_mut(|state_guard| state_guard.is_hovered = is_on_thumb);
    }
}

#[derive(Clone, Copy)]
struct ScrollBarTrackMetrics {
    track_extent: Px,
    thumb_extent: Px,
}

fn handle_press(
    orientation: ScrollOrientation,
    args: &ScrollBarConfig,
    state: &ScrollBarController,
    metrics: ScrollBarTrackMetrics,
    cursor_pos: Option<PxPosition>,
) {
    // Capture current target position once to avoid locking inside helper on
    // every call.
    let fallback_pos = args.target_position(orientation);
    let calculate_target_pos = |cursor: Px| -> PxPosition {
        calculate_target_pos(
            orientation,
            (cursor - metrics.thumb_extent / 2).to_f32(),
            metrics.track_extent,
            metrics.thumb_extent,
            args.total,
            args.visible,
            fallback_pos,
        )
    };
    let thickness = args.thickness.to_px();
    let within_track = cursor_pos
        .map(|pos| cursor_on_thumb(orientation, pos, thickness, 0.0, metrics.track_extent))
        .unwrap_or(false);
    let thumb_offset = thumb_offset(args, orientation);
    let is_on_thumb = cursor_pos
        .map(|pos| {
            cursor_on_thumb(
                orientation,
                pos,
                thickness,
                thumb_offset,
                metrics.thumb_extent,
            )
        })
        .unwrap_or(false);
    if is_on_thumb {
        state.with_mut(|state| state.pressed_on_thumb = true);
    } else if within_track && let Some(cursor_pos) = cursor_pos {
        let new_target_pos = calculate_target_pos(orientation.axis_px(cursor_pos));
        args.move_to(orientation, new_target_pos, false);
        mark_scroll_activity(state, &args.scrollbar_behavior);
    }
}

/// # scrollbar_v
///
/// Draw a vertical scrollbar for a scroll viewport.
///
/// ## Usage
///
/// Show and drag the vertical offset of overflowing content.
///
/// ## Parameters
///
/// - `total` — content extent in physical pixels; defaults to controller
///   content.
/// - `visible` — viewport extent in physical pixels; defaults to controller
///   viewport.
/// - `offset` — current scroll offset; defaults to the controller position.
/// - `thickness` — thickness of the scrollbar track.
/// - `controller` — scroll controller the scrollbar reads and drives.
/// - `scrollbar_behavior` — visibility behavior (always, auto-hide, hidden).
/// - `track_color`, `thumb_color`, `thumb_hover_color` — themed colors.
/// - `scrollbar_controller` — shared interaction state; created internally when
///   absent.
///
/// Without a viewport, wheel input passes to ancestors.
#[tessera]
pub fn scrollbar_v(
    total: Option<Px>,
    visible: Option<Px>,
    offset: Option<Px>,
    thickness: Option<Dp>,
    controller: Option<State<ScrollableController>>,
    scrollbar_behavior: Option<ScrollBarBehavior>,
    track_color: Option<Color>,
    thumb_color: Option<Color>,
    thumb_hover_color: Option<Color>,
    scrollbar_controller: Option<ScrollBarController>,
) {
    scrollbar(
        ScrollOrientation::Vertical,
        ScrollbarTarget::Viewport(controller.expect("scrollbar_v requires controller")),
    )
    .total_optional(total)
    .visible_optional(visible)
    .offset_optional(offset)
    .thickness_optional(thickness)
    .scrollbar_behavior_optional(scrollbar_behavior)
    .track_color_optional(track_color)
    .thumb_color_optional(thumb_color)
    .thumb_hover_color_optional(thumb_hover_color)
    .scrollbar_controller_optional(scrollbar_controller);
}

/// # scrollbar_h
///
/// Draw a horizontal scrollbar for a scroll viewport.
///
/// ## Usage
///
/// Show and drag the horizontal offset of overflowing content.
///
/// ## Parameters
///
/// - `total` — content extent in physical pixels; defaults to controller
///   content.
/// - `visible` — viewport extent in physical pixels; defaults to controller
///   viewport.
/// - `offset` — current scroll offset; defaults to the controller position.
/// - `thickness` — thickness of the scrollbar track.
/// - `controller` — scroll controller the scrollbar reads and drives.
/// - `scrollbar_behavior` — visibility behavior (always, auto-hide, hidden).
/// - `track_color`, `thumb_color`, `thumb_hover_color` — themed colors.
/// - `scrollbar_controller` — shared interaction state; created internally when
///   absent.
///
/// Without a viewport, wheel input passes to ancestors.
#[tessera]
pub fn scrollbar_h(
    total: Option<Px>,
    visible: Option<Px>,
    offset: Option<Px>,
    thickness: Option<Dp>,
    controller: Option<State<ScrollableController>>,
    scrollbar_behavior: Option<ScrollBarBehavior>,
    track_color: Option<Color>,
    thumb_color: Option<Color>,
    thumb_hover_color: Option<Color>,
    scrollbar_controller: Option<ScrollBarController>,
) {
    scrollbar(
        ScrollOrientation::Horizontal,
        ScrollbarTarget::Viewport(controller.expect("scrollbar_h requires controller")),
    )
    .total_optional(total)
    .visible_optional(visible)
    .offset_optional(offset)
    .thickness_optional(thickness)
    .scrollbar_behavior_optional(scrollbar_behavior)
    .track_color_optional(track_color)
    .thumb_color_optional(thumb_color)
    .thumb_hover_color_optional(thumb_hover_color)
    .scrollbar_controller_optional(scrollbar_controller);
}

#[tessera]
pub(crate) fn editor_scrollbar(controller: State<TextInputController>, horizontal: bool) {
    let metrics = controller.with(|c| c.scrollbar_metrics());
    if metrics.visible > Px::ZERO && metrics.total > metrics.visible {
        scrollbar(
            if horizontal {
                ScrollOrientation::Horizontal
            } else {
                ScrollOrientation::Vertical
            },
            ScrollbarTarget::Editor(controller),
        )
        .total(metrics.total)
        .visible(metrics.visible)
        .offset(-metrics.offset);
    }
}

#[tessera]
fn scrollbar(
    orientation: ScrollOrientation,
    target: ScrollbarTarget,
    total: Option<Px>,
    visible: Option<Px>,
    offset: Option<Px>,
    thickness: Option<Dp>,
    scrollbar_behavior: Option<ScrollBarBehavior>,
    track_color: Option<Color>,
    thumb_color: Option<Color>,
    thumb_hover_color: Option<Color>,
    scrollbar_controller: Option<ScrollBarController>,
) {
    let explicit_offset = offset;
    let viewport_signal = match target {
        ScrollbarTarget::Viewport(state) if explicit_offset.is_none() => {
            state.with_untracked(|c| c.scrollbar_signal(orientation == ScrollOrientation::Vertical))
        }
        _ => None,
    };
    let (total, visible) = match target {
        ScrollbarTarget::Viewport(state) => {
            if let Some(sig) = viewport_signal {
                let _ = sig.get();
                state.with_untracked(|c| {
                    (
                        total.unwrap_or_else(|| orientation.extent(c.child_size())),
                        visible.unwrap_or_else(|| orientation.extent(c.visible_size())),
                    )
                })
            } else {
                state.with(|c| {
                    (
                        total.unwrap_or_else(|| orientation.extent(c.child_size())),
                        visible.unwrap_or_else(|| orientation.extent(c.visible_size())),
                    )
                })
            }
        }
        ScrollbarTarget::Editor(_) => (total.unwrap_or_default(), visible.unwrap_or_default()),
    };
    let thickness = thickness.unwrap_or(ScrollbarDefaults::THICKNESS);
    let scrollbar_behavior = scrollbar_behavior.unwrap_or_default();
    let track_color = track_color.unwrap_or(Color::TRANSPARENT);
    let (thumb_color, thumb_hover_color) = match (thumb_color, thumb_hover_color) {
        (Some(thumb), Some(hover)) => (thumb, hover),
        (thumb, hover) => {
            let (default_thumb, default_hover) = use_context::<MaterialTheme>()
                .map(|theme| {
                    theme.with(|t| {
                        (
                            ScrollbarDefaults::thumb_color(&t.color_scheme),
                            ScrollbarDefaults::thumb_hover_color(&t.color_scheme),
                        )
                    })
                })
                .unwrap_or_else(|| {
                    let scheme = crate::md3::theme::MaterialColorScheme::default();
                    (
                        ScrollbarDefaults::thumb_color(&scheme),
                        ScrollbarDefaults::thumb_hover_color(&scheme),
                    )
                });
            (
                thumb.unwrap_or(default_thumb),
                hover.unwrap_or(default_hover),
            )
        }
    };
    let args = ScrollBarConfig {
        total,
        visible,
        explicit_offset,
        thickness,
        target,
        scrollbar_behavior,
        track_color,
        thumb_color,
        thumb_hover_color,
        scrollbar_controller,
    };
    let resolved_state = match args.scrollbar_controller {
        Some(controller) => controller,
        None => ScrollBarController::new(remember(ScrollBarInteractionState::default)),
    };
    let mut interaction = if viewport_signal.is_some() {
        resolved_state.read_untracked()
    } else {
        resolved_state.read()
    };
    if !matches!(args.scrollbar_behavior, ScrollBarBehavior::AutoHide) {
        interaction.scroll_activity = 0;
    }
    scrollbar_rendered(orientation, args, resolved_state, interaction);
}

#[tessera]
fn scrollbar_rendered(
    orientation: ScrollOrientation,
    args: ScrollBarConfig,
    state: ScrollBarController,
    interaction: ScrollBarInteractionState,
) {
    let target = args.target;

    let live = remember(|| args.clone());
    if live.with(|current| current != &args) {
        live.set(args.clone());
    }
    let nested_scroll_connection = NestedScrollConnection::nearest();
    let auto_hide = matches!(args.scrollbar_behavior, ScrollBarBehavior::AutoHide);
    let initial_visibility = if auto_hide
        && !interaction.should_be_visible
        && !interaction.is_dragging
        && !interaction.is_hovered
    {
        0.0_f32
    } else {
        1.0_f32
    };
    let visibility_opacity = remember(|| initial_visibility);
    let alpha = if auto_hide {
        visibility_opacity.get().clamp(0.0, 1.0)
    } else {
        1.0
    };
    if needs_scrollbar_frame_tick(&interaction, auto_hide) || (auto_hide && alpha > 0.01) {
        launch_once(run_scrollbar_frames(state, auto_hide, visibility_opacity));
    }

    let visible_target = match args.scrollbar_behavior {
        ScrollBarBehavior::AlwaysVisible => true,
        ScrollBarBehavior::AutoHide => {
            interaction.should_be_visible || interaction.is_dragging || interaction.is_hovered
        }
        ScrollBarBehavior::Hidden => false,
    };
    let should_show = visible_target || (auto_hide && alpha > 0.01);

    if !should_show {
        tessera_ui::layout::layout(ZeroLayout);
        return;
    }

    if args.visible <= Px::ZERO || args.total <= Px::ZERO || args.thickness <= Dp::ZERO {
        tessera_ui::layout::layout(ZeroLayout);
        return;
    }

    let thickness = args.thickness.to_px();
    let track_extent = args.visible;
    let thumb_extent = compute_thumb_size(args.visible, args.total);
    let has_overflow = args.total > args.visible;
    let track_color = if has_overflow {
        args.track_color.with_alpha(args.track_color.a * alpha)
    } else {
        args.track_color.with_alpha(0.0)
    };

    let stop = move || {
        let alive = match state.owner {
            ScrollBarOwner::External(value) => value.is_alive(),
            ScrollBarOwner::Viewport { controller, .. } => controller.is_alive(),
        };
        if alive {
            state.with_mut(|state| {
                state.is_dragging = false;
                state.pressed_on_thumb = false;
            });
        }
    };
    let last_hovered = Cell::new(false);
    let modifier = with_pointer_input(Modifier::new(), move |input| {
        let Some(position) = input.cursor_position_rel else {
            if last_hovered.replace(false) {
                update_hover_state(false, &state);
            }
            return;
        };
        let args = live.get();
        let offset = thumb_offset(&args, orientation);
        let on_thumb = cursor_on_thumb(
            orientation,
            position,
            args.thickness.to_px(),
            offset,
            compute_thumb_size(args.visible, args.total),
        );
        if last_hovered.replace(on_thumb) != on_thumb {
            update_hover_state(on_thumb, &state);
        }
    })
    .pointer_input((orientation, state), move |mut scope| async move {
        detect_tap_gestures(
            &mut scope,
            TapGestureConfig {
                pass: if matches!(target, ScrollbarTarget::Editor(_)) {
                    PointerEventPass::Initial
                } else {
                    PointerEventPass::Main
                },
                consume_down: matches!(target, ScrollbarTarget::Editor(_)),
                consume_up: matches!(target, ScrollbarTarget::Editor(_)),
                ..Default::default()
            },
            |gesture| match gesture {
                TapGesture::Pressed(down) => {
                    let args = live.get();
                    handle_press(
                        orientation,
                        &args,
                        &state,
                        ScrollBarTrackMetrics {
                            track_extent: args.visible,
                            thumb_extent: compute_thumb_size(args.visible, args.total),
                        },
                        down.local_position,
                    );
                }
                TapGesture::Released(_, _) => stop(),
                _ => {}
            },
        )
        .await;
    })
    .pointer_input((orientation, state), move |mut scope| async move {
        let grab_offset = Cell::new(0.0);
        detect_drag_gestures(
            &mut scope,
            DragGestureConfig {
                axis: Some(match orientation {
                    ScrollOrientation::Vertical => DragAxis::Vertical,
                    ScrollOrientation::Horizontal => DragAxis::Horizontal,
                }),
                ..Default::default()
            },
            |down| {
                if state.read().pressed_on_thumb
                    && let Some(position) = down.local_position
                {
                    let args = live.get();
                    grab_offset.set(match target {
                        ScrollbarTarget::Viewport(_) => {
                            (compute_thumb_size(args.visible, args.total) / 2).to_f32()
                        }
                        ScrollbarTarget::Editor(_) => {
                            orientation.cursor(position).0 - thumb_offset(&args, orientation)
                        }
                    });
                    state.with_mut(|state| state.is_dragging = true);
                }
            },
            |event, _, _| {
                if !state.read().is_dragging {
                    return;
                }
                let args = live.get();
                let fallback = args.target_position(orientation);
                update_drag(
                    orientation,
                    event.cursor_position,
                    &|cursor| {
                        calculate_target_pos(
                            orientation,
                            cursor.to_f32() - grab_offset.get(),
                            args.visible,
                            compute_thumb_size(args.visible, args.total),
                            args.total,
                            args.visible,
                            fallback,
                        )
                    },
                    &args,
                    &state,
                );
            },
            |_, _| stop(),
            stop,
        )
        .await;
    });
    let modifier = if let ScrollbarTarget::Viewport(controller) = target {
        modifier.pointer_input(
            (
                controller,
                state,
                args.scrollbar_behavior.clone(),
                nested_scroll_connection.clone(),
            ),
            move |scope| {
                let node = ScrollbarWheelModifierNode {
                    controller,
                    connection: nested_scroll_connection.clone(),
                    scrollbar_controller: state,
                    behavior: live.with(|args| args.scrollbar_behavior.clone()),
                };
                async move {
                    node.detect(scope).await;
                }
            },
        )
    } else {
        modifier
    };
    let modifier = modifier.push_semantics(ScrollbarSemanticsModifierNode {
        args: args.clone(),
        state,
        orientation,
    });

    let thumb_color = if has_overflow {
        let color = compute_thumb_color(&interaction, args.thumb_color, args.thumb_hover_color);
        color.with_alpha(color.a * alpha)
    } else {
        args.thumb_color.with_alpha(0.0)
    };
    tessera_ui::layout::layout(ScrollBarLayout {
        orientation,
        target,
        total: args.total,
        visible: args.visible,
        explicit_offset: args.explicit_offset,
    })
    .modifier(modifier)
    .child(move || {
        for (extent, color) in [(track_extent, track_color), (thumb_extent, thumb_color)] {
            let size = orientation.size(extent, thickness);
            surface()
                .modifier(Modifier::new().constrain(
                    Some(AxisConstraint::exact(size.width)),
                    Some(AxisConstraint::exact(size.height)),
                ))
                .style(color.into())
                .shape(Shape::CAPSULE)
                .child(|| {});
        }
    });
}

#[cfg(test)]
mod tests {
    use tessera_ui::Color;

    use crate::animation::test_instant;

    use super::{
        AUTO_HIDE_TIMEOUT, HOVER_FADE_DURATION_SECS, ScrollBarFrames, ScrollBarInteractionState,
        compute_thumb_color,
    };

    fn nanos(seconds: f32) -> u64 {
        (seconds * 1_000_000_000.0) as u64
    }

    #[test]
    fn thumb_color_fades_towards_the_hover_color_over_frames() {
        let thumb = Color::new(1.0, 0.0, 0.0, 0.4);
        let hovered = Color::new(1.0, 0.0, 0.0, 0.6);
        let mut state = ScrollBarInteractionState::default();
        let mut frames = ScrollBarFrames::default();

        assert_eq!(compute_thumb_color(&state, thumb, hovered), thumb);

        state.is_hovered = true;
        assert!(frames.advance(&mut state, false, test_instant(0)));
        assert_eq!(compute_thumb_color(&state, thumb, hovered), thumb);

        let half = frames.advance(
            &mut state,
            false,
            test_instant(nanos(HOVER_FADE_DURATION_SECS / 2.0)),
        );
        assert!(half);
        let midway = compute_thumb_color(&state, thumb, hovered);
        assert!(midway.a > thumb.a + 1e-3 && midway.a < hovered.a - 1e-3);

        let running = frames.advance(
            &mut state,
            false,
            test_instant(nanos(HOVER_FADE_DURATION_SECS)),
        );
        assert!(!running);
        let faded = compute_thumb_color(&state, thumb, hovered);
        assert!((faded.a - hovered.a).abs() < 1e-5);
    }

    #[test]
    fn auto_hide_timeout_restarts_with_scroll_activity() {
        let mut state = ScrollBarInteractionState {
            should_be_visible: true,
            ..Default::default()
        };
        let mut frames = ScrollBarFrames::default();
        let timeout = AUTO_HIDE_TIMEOUT.as_nanos() as u64;

        assert!(frames.advance(&mut state, true, test_instant(0)));
        state.scroll_activity += 1;
        assert!(frames.advance(&mut state, true, test_instant(timeout / 2)));
        assert!(frames.advance(&mut state, true, test_instant(timeout + 1)));
        assert!(state.should_be_visible);
        assert!(frames.advance(&mut state, true, test_instant(timeout / 2 + timeout + 1)));
        assert!(!state.should_be_visible);
        assert!(frames.advance(
            &mut state,
            true,
            test_instant(timeout / 2 + timeout + 50_000_001),
        ));
        assert!(frames.visibility.value > 0.0 && frames.visibility.value < 1.0);
        assert!(!frames.advance(
            &mut state,
            true,
            test_instant(timeout / 2 + timeout + 300_000_001),
        ));
        assert_eq!(frames.visibility.value, 0.0);
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[path = "scrollbar_bindings_tests.rs"]
mod bindings_tests;
