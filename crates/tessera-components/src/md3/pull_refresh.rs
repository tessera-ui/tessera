//! Pull-to-refresh container and indicator for scrollable content.
//!
//! ## Usage
//!
//! Trigger data reloads when users pull down at the top of a scrollable view.
use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    Callback, CallbackWith, Color, Dp, Modifier, Px, RenderSlot, State, launch_once,
    layout::{Stack, layout},
    modifier::FocusModifierExt as _,
    remember, tessera,
    time::Instant,
    use_context, visual_layer,
};

use crate::{
    alignment::Alignment,
    animation::{
        material_motion::{Scalar, Spec},
        run_frames,
    },
    boxed::boxed,
    md3::{
        progress::{circular_progress_indicator, circular_progress_indicator_rotated},
        surface::surface,
        theme::{MaterialTheme, content_color_for},
    },
    nested_scroll::{
        NestedScrollConnection, PostScrollInput, PreFlingInput, PreScrollInput, ScrollDelta,
        ScrollVelocity,
    },
    shape_def::Shape,
};

/// Material defaults for pull-to-refresh.
pub struct PullRefreshDefaults;

impl PullRefreshDefaults {
    /// Pull distance required to trigger a refresh.
    pub const REFRESH_THRESHOLD: Dp = Dp(80.0);
    /// Offset where the indicator rests while refreshing.
    pub const REFRESHING_OFFSET: Dp = Dp(56.0);
    /// Indicator container size.
    pub const INDICATOR_SIZE: Dp = Dp(40.0);
    /// Indicator stroke width.
    pub const INDICATOR_STROKE_WIDTH: Dp = Dp(2.5);
    /// Indicator elevation.
    pub const INDICATOR_ELEVATION: Dp = Dp(6.0);
}

const DRAG_MULTIPLIER: f32 = 0.5;
const INDICATOR_CONTENT_SCALE: f32 = 0.6;
const INDICATOR_SMOOTHING: f32 = 0.2;
const INDICATOR_FADE_START_PROGRESS: f32 = 0.05;
const INDICATOR_FADE_END_PROGRESS: f32 = 0.25;

fn pull_alpha(progress: f32) -> f32 {
    if progress <= INDICATOR_FADE_START_PROGRESS {
        0.0
    } else if progress >= INDICATOR_FADE_END_PROGRESS {
        1.0
    } else {
        (progress - INDICATOR_FADE_START_PROGRESS)
            / (INDICATOR_FADE_END_PROGRESS - INDICATOR_FADE_START_PROGRESS)
    }
}

/// Tracks pull-to-refresh state and indicator position.
pub struct PullRefreshController {
    refreshing: bool,
    dismissing: bool,
    position: f32,
    target_position: f32,
    distance_pulled: f32,
    threshold: f32,
    refreshing_offset: f32,
    dismiss_scale: Scalar,
    dismiss_alpha: Scalar,
    last_frame: Option<Instant>,
}

impl Default for PullRefreshController {
    fn default() -> Self {
        Self::new()
    }
}

impl PullRefreshController {
    /// Creates a new `PullRefreshController` with default thresholds.
    pub fn new() -> Self {
        Self {
            refreshing: false,
            dismissing: false,
            position: 0.0,
            target_position: 0.0,
            distance_pulled: 0.0,
            threshold: PullRefreshDefaults::REFRESH_THRESHOLD.to_pixels_f32(),
            refreshing_offset: PullRefreshDefaults::REFRESHING_OFFSET.to_pixels_f32(),
            dismiss_scale: Scalar::new(0.01),
            dismiss_alpha: Scalar::new(0.0),
            last_frame: None,
        }
    }

    /// Returns the pull progress as a ratio of the refresh threshold.
    pub fn progress(&self) -> f32 {
        if self.threshold <= 0.0 {
            return 0.0;
        }
        self.adjusted_distance_pulled() / self.threshold
    }

    /// Returns whether a refresh is currently in progress.
    pub fn refreshing(&self) -> bool {
        self.refreshing
    }

    /// Returns the current indicator position in pixels.
    pub fn position(&self) -> Px {
        Px::saturating_from_f32(self.position)
    }

    fn is_pulling(&self) -> bool {
        self.distance_pulled > 0.0
    }

    /// Starts or finishes the refresh and updates the indicator's resting position.
    pub fn set_refreshing(&mut self, refreshing: bool) {
        if self.refreshing == refreshing {
            return;
        }
        self.refreshing = refreshing;
        self.distance_pulled = 0.0;
        if refreshing {
            self.dismissing = false;
            self.dismiss_scale.snap(1.0);
            self.dismiss_alpha.snap(1.0);
            self.set_target_position(self.refreshing_offset);
        } else {
            self.dismissing = true;
            self.dismiss_scale.snap(1.0);
            self.dismiss_alpha.snap(1.0);
            self.dismiss_scale.request_retarget(0.01, Spec::FastSpatial);
            self.dismiss_alpha.request_retarget(0.0, Spec::FastEffects);
            self.set_target_position(0.0);
        }
    }

    fn set_threshold(&mut self, threshold: f32) {
        if threshold.is_finite() && threshold > 0.0 {
            self.threshold = threshold;
        }
    }

    fn set_refreshing_offset(&mut self, offset: f32) {
        if offset.is_finite() && offset >= 0.0 {
            self.refreshing_offset = offset;
            if self.refreshing {
                self.set_target_position(offset);
            }
        }
    }

    fn on_pull(&mut self, pull_delta: f32) -> f32 {
        if self.refreshing {
            return 0.0;
        }

        let new_offset = (self.distance_pulled + pull_delta).max(0.0);
        let consumed = new_offset - self.distance_pulled;
        self.distance_pulled = new_offset;
        self.dismissing = false;
        let progress = self.progress().clamp(0.0, 1.0);
        self.dismiss_scale.snap(f64::from(0.5 + 0.5 * progress));
        self.dismiss_alpha.snap(f64::from(pull_alpha(progress)));
        let position = self.calculate_indicator_position();
        self.position = position;
        self.target_position = position;
        consumed
    }

    fn on_release(&mut self) -> bool {
        if self.refreshing {
            return false;
        }

        let should_refresh = self.adjusted_distance_pulled() > self.threshold;
        self.distance_pulled = 0.0;
        self.set_target_position(0.0);
        should_refresh
    }

    fn cancel_pull(&mut self) {
        if !self.refreshing && self.is_pulling() {
            self.distance_pulled = 0.0;
            self.set_target_position(0.0);
        }
    }

    fn update_dismiss(&mut self, now: Instant) -> bool {
        self.dismiss_scale.advance(now);
        self.dismiss_alpha.advance(now);
        let active = self.dismiss_scale.is_animating() || self.dismiss_alpha.is_animating();
        if self.dismissing && !active {
            self.dismissing = false;
        }
        active
    }

    fn update_position(&mut self, now: Instant, smoothing: f32) -> bool {
        let dismiss_active = self.update_dismiss(now);
        let delta_time = self.last_frame.map_or(0.016, |last| {
            now.saturating_duration_since(last).as_secs_f32()
        });
        self.last_frame = Some(now);

        let diff = self.target_position - self.position;
        if diff.abs() < 0.5 {
            if (self.position - self.target_position).abs() > f32::EPSILON {
                self.position = self.target_position;
                return true;
            }
            return dismiss_active;
        }

        let dt = delta_time.clamp(0.0, 0.25);
        let smoothing = smoothing.clamp(0.0, 0.9999);
        let movement_factor = if smoothing <= f32::EPSILON {
            1.0
        } else {
            1.0 - smoothing.powf(dt * 60.0)
        };

        let old_position = self.position;
        self.position += diff * movement_factor;
        (self.position - old_position).abs() > f32::EPSILON || dismiss_active
    }

    fn adjusted_distance_pulled(&self) -> f32 {
        self.distance_pulled * DRAG_MULTIPLIER
    }

    fn calculate_indicator_position(&self) -> f32 {
        let adjusted = self.adjusted_distance_pulled();
        if adjusted <= self.threshold {
            return adjusted;
        }

        let overshoot_percent = (self.progress().abs() - 1.0).max(0.0);
        let linear_tension = overshoot_percent.clamp(0.0, 2.0);
        let tension_percent = linear_tension - (linear_tension * linear_tension / 4.0);
        self.threshold + self.threshold * tension_percent
    }

    fn set_target_position(&mut self, target: f32) {
        self.target_position = target.max(0.0);
    }

    fn has_pending_animation_frame(&self) -> bool {
        (self.target_position - self.position).abs() > f32::EPSILON
            || self.dismissing
            || self.dismiss_scale.is_animating()
            || self.dismiss_alpha.is_animating()
    }
}

/// # pull_refresh_indicator
///
/// Draws the default pull-to-refresh indicator for refreshable lists and feeds.
///
/// ## Usage
///
/// Use inside a pull-to-refresh container to visualize pull progress or
/// refreshing state.
///
/// ## Parameters
///
/// - `modifier` — optional modifier chain applied to the indicator.
/// - `size` — optional indicator container size.
/// - `background_color` — optional indicator background color.
/// - `content_color` — optional indicator content color.
/// - `track_color` — optional indicator track color.
/// - `stroke_width` — optional indicator stroke width.
/// - `elevation` — optional indicator elevation.
/// - `controller` — optional controller that drives progress and refreshing.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::pull_refresh::{PullRefreshController, pull_refresh_indicator};
/// use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn demo() {
///     material_theme()
///         .theme(|| MaterialTheme::default())
///         .child(move || {
///             let controller = remember(PullRefreshController::new);
///             pull_refresh_indicator().controller(controller);
///         });
/// }
/// ```
#[tessera]
pub fn pull_refresh_indicator(
    modifier: Option<Modifier>,
    size: Option<Dp>,
    background_color: Option<Color>,
    content_color: Option<Color>,
    track_color: Option<Color>,
    stroke_width: Option<Dp>,
    elevation: Option<Dp>,
    controller: Option<State<PullRefreshController>>,
) {
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let background_color = background_color.unwrap_or(scheme.surface);
    let content_color = content_color.unwrap_or_else(|| {
        content_color_for(background_color, &scheme).unwrap_or(scheme.on_surface)
    });
    let controller = match controller {
        Some(value) => value,
        None => remember(PullRefreshController::new),
    };
    if controller
        .with(|s| s.dismissing || s.dismiss_scale.is_animating() || s.dismiss_alpha.is_animating())
    {
        launch_once(run_frames(
            controller,
            PullRefreshController::update_dismiss,
        ));
    }
    let (refreshing, dismissing, progress, dismiss_scale, dismiss_alpha) = controller.with(|s| {
        (
            s.refreshing(),
            s.dismissing,
            s.progress().clamp(0.0, 1.0),
            (s.dismiss_scale.value as f32).max(0.01),
            s.dismiss_alpha.value.clamp(0.0, 1.0) as f32,
        )
    });
    let (indicator_alpha, indicator_scale) = if refreshing {
        (1.0, 1.0)
    } else if dismissing {
        (dismiss_alpha, dismiss_scale)
    } else {
        (pull_alpha(progress), (0.5 + 0.5 * progress).max(0.01))
    };

    if !refreshing && !dismissing && indicator_alpha <= 0.0 {
        return;
    }

    let indicator_size = size.unwrap_or(PullRefreshDefaults::INDICATOR_SIZE);
    let indicator_modifier = modifier
        .unwrap_or_default()
        .size(indicator_size, indicator_size);
    let content_size = Dp(indicator_size.0 * INDICATOR_CONTENT_SCALE as f64);

    visual_layer()
        .scale(indicator_scale.max(0.01))
        .opacity(indicator_alpha)
        .child(move || {
            let indicator_modifier = indicator_modifier.clone();
            surface()
                .modifier(indicator_modifier)
                .shape(Shape::Ellipse)
                .style(background_color.into())
                .elevation(elevation.unwrap_or(PullRefreshDefaults::INDICATOR_ELEVATION))
                .content_alignment(Alignment::Center)
                .child(move || {
                    if refreshing || dismissing {
                        circular_progress_indicator()
                            .diameter(content_size)
                            .stroke_width(
                                stroke_width.unwrap_or(PullRefreshDefaults::INDICATOR_STROKE_WIDTH),
                            )
                            .color(content_color)
                            .track_color(track_color.unwrap_or(Color::TRANSPARENT));
                    } else {
                        circular_progress_indicator_rotated(progress, progress * 180.0)
                            .diameter(content_size)
                            .stroke_width(
                                stroke_width.unwrap_or(PullRefreshDefaults::INDICATOR_STROKE_WIDTH),
                            )
                            .color(content_color)
                            .track_color(track_color.unwrap_or(Color::TRANSPARENT));
                    }
                });
        });
}

/// # pull_refresh
///
/// Wraps a scrollable child and adds pull-to-refresh interaction for lists and
/// feeds.
///
/// ## Usage
///
/// Use for feeds or lists that need to reload data when pulled from the top.
///
/// ## Parameters
///
/// - `modifier` — optional modifier chain applied to the pull-refresh
///   container.
/// - `on_refresh` — optional callback invoked when a refresh is triggered.
/// - `enabled` — whether pull-to-refresh interactions are enabled.
/// - `refresh_threshold` — optional pull distance required to trigger a
///   refresh.
/// - `refreshing_offset` — optional resting offset while refreshing.
/// - `indicator_size` — optional indicator container size.
/// - `indicator_background_color` — optional indicator background color.
/// - `indicator_content_color` — optional indicator content color.
/// - `indicator_track_color` — optional indicator track color.
/// - `indicator_stroke_width` — optional indicator stroke width.
/// - `indicator_elevation` — optional indicator elevation.
/// - `controller` — optional external refresh controller.
/// - `indicator` — optional custom indicator content; uses `indicator_size` and
///   follows the controller position.
/// - `child` — optional content rendered inside the pull-refresh container.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// use tessera_components::{
///     column::column,
///     md3::{
///         modifier::ModifierExt as _,
///         pull_refresh::{PullRefreshController, pull_refresh},
///         scrollable::ScrollableController,
///         text::text,
///     },
///     modifier::ModifierExt as _,
/// };
/// use tessera_ui::{
///     Modifier,
///     layout::{Stack, layout},
///     remember, tessera,
/// };
///
/// #[tessera]
/// fn demo() {
///     material_theme()
///         .theme(|| MaterialTheme::default())
///         .child(|| {
///             let refresh_controller = remember(PullRefreshController::new);
///             let refreshed = remember(|| false);
///             let scroll = remember(ScrollableController::new);
///             pull_refresh()
///                 .on_refresh(move || refreshed.set(true))
///                 .controller(refresh_controller)
///                 .child(move || {
///                     layout(Stack)
///                         .modifier(Modifier::new().vertical_scroll(scroll))
///                         .child(move || {
///                             column().children(move || {
///                                 text(if refreshed.get() { "Updated" } else { "Pull down to refresh" });
///                             });
///                         });
///                 });
///         });
/// }
///
/// ```
#[tessera]
pub fn pull_refresh(
    modifier: Option<Modifier>,
    on_refresh: Option<Callback>,
    enabled: Option<bool>,
    refresh_threshold: Option<Dp>,
    refreshing_offset: Option<Dp>,
    indicator_size: Option<Dp>,
    indicator_background_color: Option<Color>,
    indicator_content_color: Option<Color>,
    indicator_track_color: Option<Color>,
    indicator_stroke_width: Option<Dp>,
    indicator_elevation: Option<Dp>,
    controller: Option<State<PullRefreshController>>,
    indicator: Option<RenderSlot>,
    child: Option<RenderSlot>,
) {
    let enabled = enabled.unwrap_or(true);
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let indicator_background_color = indicator_background_color.unwrap_or(scheme.surface);
    let indicator_content_color = indicator_content_color.unwrap_or_else(|| {
        content_color_for(indicator_background_color, &scheme).unwrap_or(scheme.on_surface)
    });
    let controller = match controller {
        Some(value) => value,
        None => remember(PullRefreshController::new),
    };
    let child = child.unwrap_or_else(RenderSlot::empty);
    let modifier = modifier
        .unwrap_or_else(|| Modifier::new().fill_max_size())
        .clip_to_bounds();

    controller.with_mut(|state| {
        state.set_threshold(
            refresh_threshold
                .unwrap_or(PullRefreshDefaults::REFRESH_THRESHOLD)
                .to_pixels_f32(),
        );
        state.set_refreshing_offset(
            refreshing_offset
                .unwrap_or(PullRefreshDefaults::REFRESHING_OFFSET)
                .to_pixels_f32(),
        );
    });
    if controller.with(|s| s.has_pending_animation_frame()) {
        launch_once(run_frames(controller, |s, now| {
            s.update_position(now, INDICATOR_SMOOTHING);
            let pending = s.has_pending_animation_frame();
            if !pending {
                s.last_frame = None;
            }
            pending
        }));
    }

    let parent_nested_scroll = NestedScrollConnection::nearest();
    let on_refresh = on_refresh.unwrap_or_default();
    let coordinate_scale = remember(|| 1.0_f32);
    let nested_scroll_connection = NestedScrollConnection::new()
        .with_coordinate_scale(coordinate_scale)
        .with_pre_scroll_handler(CallbackWith::new({
            move |input: PreScrollInput| {
                if !enabled || input.source != tessera_ui::ScrollEventSource::Touch {
                    return ScrollDelta::ZERO;
                }

                let consumed_y = if input.available.y < 0.0 && controller.with(|s| s.is_pulling()) {
                    controller.with_mut(|s| s.on_pull(input.available.y))
                } else {
                    0.0
                };
                ScrollDelta::new(0.0, consumed_y)
            }
        }))
        .with_post_scroll_handler(CallbackWith::new({
            move |input: PostScrollInput| {
                if !enabled || input.source != tessera_ui::ScrollEventSource::Touch {
                    return ScrollDelta::ZERO;
                }
                let _ = input.consumed_by_child;

                let consumed_y = if input.available.y > 0.0 {
                    controller.with_mut(|s| s.on_pull(input.available.y))
                } else {
                    0.0
                };
                ScrollDelta::new(0.0, consumed_y)
            }
        }))
        .with_pre_fling_handler(CallbackWith::new({
            move |input: PreFlingInput| {
                if !enabled || !controller.with(|s| s.is_pulling()) {
                    return ScrollVelocity::ZERO;
                }

                let should_refresh = controller.with_mut(|s| s.on_release());
                if should_refresh {
                    on_refresh.call();
                }

                ScrollVelocity::new(0.0, input.available.y)
            }
        }))
        .with_post_fling_handler(CallbackWith::new(move |_| {
            controller.with_mut(PullRefreshController::cancel_pull);
            ScrollVelocity::ZERO
        }))
        .with_parent(parent_nested_scroll);

    layout(Stack)
        .modifier(
            modifier.on_local_to_window(move |transform: tessera_ui::LocalToWindow| {
                if coordinate_scale.get() != transform.scale() {
                    coordinate_scale.set(transform.scale());
                }
            }),
        )
        .child(move || {
            let child = child;
            let nested_scroll_connection = nested_scroll_connection.clone();
            boxed()
                .modifier(
                    Modifier::new()
                        .fill_max_size()
                        .nested_scroll(nested_scroll_connection.clone()),
                )
                .alignment(Alignment::TopCenter)
                .children(move || {
                    child.render();
                    layout(Stack)
                        .modifier(Modifier::new().align(Alignment::TopCenter))
                        .child(move || {
                            let offset = indicator_offset_dp(
                                controller,
                                indicator_size.unwrap_or(PullRefreshDefaults::INDICATOR_SIZE),
                            );
                            layout(Stack)
                                .modifier(Modifier::new().offset(Dp(0.0), offset))
                                .child(move || {
                                    if let Some(indicator) = indicator {
                                        boxed()
                                            .modifier(
                                                Modifier::new().size(
                                                    indicator_size.unwrap_or(
                                                        PullRefreshDefaults::INDICATOR_SIZE,
                                                    ),
                                                    indicator_size.unwrap_or(
                                                        PullRefreshDefaults::INDICATOR_SIZE,
                                                    ),
                                                ),
                                            )
                                            .alignment(Alignment::Center)
                                            .children(move || {
                                                indicator.render();
                                            });
                                    } else {
                                        pull_refresh_indicator()
                                            .size(
                                                indicator_size
                                                    .unwrap_or(PullRefreshDefaults::INDICATOR_SIZE),
                                            )
                                            .background_color(indicator_background_color)
                                            .content_color(indicator_content_color)
                                            .track_color(
                                                indicator_track_color.unwrap_or(Color::TRANSPARENT),
                                            )
                                            .stroke_width(indicator_stroke_width.unwrap_or(
                                                PullRefreshDefaults::INDICATOR_STROKE_WIDTH,
                                            ))
                                            .elevation(indicator_elevation.unwrap_or(
                                                PullRefreshDefaults::INDICATOR_ELEVATION,
                                            ))
                                            .controller(controller);
                                    }
                                });
                        });
                });
        });
}

fn indicator_offset_dp(controller: State<PullRefreshController>, indicator_size: Dp) -> Dp {
    let indicator_offset_px =
        controller.with(|s| s.position().to_f32()) - indicator_size.to_pixels_f32();
    Dp::from_pixels_f32(indicator_offset_px)
}

#[cfg(all(test, not(target_family = "wasm")))]
#[path = "pull_refresh_tests.rs"]
mod tests;

#[cfg(test)]
mod motion_tests {
    use crate::animation::test_instant as at;

    use super::{INDICATOR_SMOOTHING, PullRefreshController};

    #[test]
    fn dismiss_animates_scale_and_alpha_through_intermediate_frames() {
        let mut controller = PullRefreshController::new();
        controller.set_refreshing(true);
        assert!(controller.refreshing());
        assert!(!controller.dismissing);
        assert_eq!(controller.dismiss_scale.value, 1.0);
        assert_eq!(controller.dismiss_alpha.value, 1.0);

        controller.set_refreshing(false);
        assert!(!controller.refreshing());
        assert!(controller.dismissing);
        assert!(controller.has_pending_animation_frame());

        assert!(controller.update_position(at(0), INDICATOR_SMOOTHING));
        assert!(controller.dismissing);

        assert!(controller.update_position(at(40_000_000), INDICATOR_SMOOTHING));
        assert!(controller.dismissing);
        assert!(controller.dismiss_scale.value > 0.01 && controller.dismiss_scale.value < 1.0);
        assert!(controller.dismiss_alpha.value > 0.0 && controller.dismiss_alpha.value < 1.0);

        controller.update_position(at(500_000_000), INDICATOR_SMOOTHING);
        assert!(!controller.dismissing);
        assert_eq!(controller.dismiss_scale.value, 0.01);
        assert_eq!(controller.dismiss_alpha.value, 0.0);
        assert!(!controller.has_pending_animation_frame());
    }
}
