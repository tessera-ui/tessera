//! Scrollable viewports driven by a [`ScrollableController`].
//!
//! ## Usage
//!
//! Turn a layout node into a scroll viewport with `Modifier::vertical_scroll`
//! or `Modifier::horizontal_scroll` to display content that overflows its
//! bounds.
pub mod scrollbar;
use std::time::Duration;

use tessera_foundation::{
    modifier::ModifierExt as _,
    pointer_gestures::{ScrollGestureConfig, detect_scroll_gestures},
    scroll_physics::{ScrollVelocityTracker as FoundationVelocityTracker, SplineInertia},
};
use tessera_ui::{
    AxisConstraint, BuildModifierNode, Color, ComputedData, Constraint, Dp, DrawModifierContent,
    DrawModifierContext, DrawModifierNode, GestureState, LayoutCoordinates, LayoutModifier,
    LayoutModifierChild, LayoutModifierInput, LayoutResult, MeasurementError, Modifier,
    ModifierBuildContext, PointerEventPass, Px, PxPosition, RenderSlot, ScrollEventSource, State,
    focus::FocusRevealRequest,
    launch_once,
    layout::{MeasureScope, Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    remember, tessera,
    time::Instant,
};

use crate::{
    animation::run_frames,
    nested_scroll::{NestedScrollConnection, ScrollDelta, ScrollVelocity},
    pipelines::overscroll_stretch::OverscrollStretchCommand,
    pos_misc::is_position_inside_bounds,
};

pub use crate::md3::scrollable::scrollbar::{
    ScrollBarController, ScrollbarDefaults, scrollbar_h, scrollbar_v,
};

const SCROLL_INERTIA_MIN_VELOCITY_DP: f32 = 15.0;
const SCROLL_INERTIA_START_THRESHOLD_DP: f32 = 50.0;
const SCROLL_INERTIA_MAX_VELOCITY_DP: f32 = 8000.0;
const SCROLL_FLING_CATCH_VELOCITY_DP: f32 = 45.0;
const SCROLL_FLYWHEEL_MIN_RESIDUAL_DP: f32 = 300.0;
const SCROLL_FLYWHEEL_MIN_FLICK_DP: f32 = 400.0;
const SCROLL_FLYWHEEL_GAIN: f32 = 0.65;
const SCROLL_FLYWHEEL_WINDOW: Duration = Duration::from_millis(350);
const SCROLL_VELOCITY_SAMPLE_WINDOW: Duration = Duration::from_millis(90);
const SCROLL_VELOCITY_IDLE_CUTOFF: Duration = Duration::from_millis(45);
const OVERSCROLL_MAX_DP: f32 = 42.0;
const OVERSCROLL_OMEGA: f32 = 18.0;
const OVERSCROLL_MAX_STRETCH_RATIO: f32 = 0.14;
const TOUCH_AXIS_LOCK_RATIO: f32 = 1.15;

#[cfg(any(target_os = "android", target_os = "ios"))]
const DEFAULT_OVERLAY_SCROLLBAR_THICKNESS: Dp = Dp(4.0);
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const DEFAULT_OVERLAY_SCROLLBAR_THICKNESS: Dp = ScrollbarDefaults::THICKNESS;

pub(crate) const DEFAULT_SCROLL_SMOOTHING: f32 = 0.75;

fn clamp_scroll_coordinate(value: f32, boundary: f32, enabled: bool) -> f32 {
    if !enabled {
        0.0
    } else if value < boundary {
        boundary
    } else if value > 0.0 {
        0.0
    } else {
        value
    }
}

/// Defines the behavior of the scrollbar visibility.
#[derive(Debug, Clone, PartialEq)]
pub enum ScrollBarBehavior {
    /// The scrollbar is always visible.
    AlwaysVisible,
    /// The scrollbar is only visible when scrolling.
    AutoHide,
    /// No scrollbar at all.
    Hidden,
}

#[allow(clippy::derivable_impls)]
impl Default for ScrollBarBehavior {
    fn default() -> Self {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            Self::AutoHide
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            Self::AlwaysVisible
        }
    }
}

/// Defines the layout of the scrollbar relative to the scrollable content.
#[derive(Debug, Clone, PartialEq)]
pub enum ScrollBarLayout {
    /// The scrollbar is placed alongside the content (takes up space in the
    /// layout).
    Alongside,
    /// The scrollbar is overlaid on top of the content (doesn't take up space).
    Overlay,
}

#[allow(clippy::derivable_impls)]
impl Default for ScrollBarLayout {
    fn default() -> Self {
        #[cfg(any(target_os = "android", target_os = "ios"))]
        {
            Self::Overlay
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            Self::Alongside
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct LazyScrollWindow {
    pub(crate) signal: State<u64>,
    pub(crate) vertical: bool,
    pub(crate) valid_min: Px,
    pub(crate) valid_max: Px,
}

#[derive(Clone, Copy, PartialEq)]
struct ScrollableSignals {
    animation: State<u64>,
    scrollbar_v: State<u64>,
    scrollbar_h: State<u64>,
    stretch: State<u64>,
}

fn bump_signal(signal: State<u64>) {
    if signal.is_alive() {
        signal.with_mut(|v| *v = v.wrapping_add(1));
    }
}

/// Scroll position and viewport state shared with scroll modifiers.
#[derive(Clone, PartialEq)]
pub struct ScrollableController {
    density: f64,
    viewport_scale: f32,
    viewport_axes: Option<(bool, bool)>,
    /// The current position of the child component (for rendering)
    child_position: PxPosition,
    /// The target position of the child component (scrolling destination)
    target_position: PxPosition,
    /// Floating-point target retained between rendered pixel positions.
    target_position_f32: (f32, f32),
    /// Floating-point current position retained between rendered pixel
    /// positions.
    child_position_f32: (f32, f32),
    // Preserve interpolation steps smaller than f32 precision in long
    // virtualized lists.
    animation_position: (f64, f64),
    /// The child component size
    child_size: ComputedData,
    /// The visible area size
    visible_size: ComputedData,
    /// Optional override for the child size used to clamp scroll extents.
    override_child_size: Option<ComputedData>,
    /// Last frame time for delta time calculation
    last_frame: Option<Instant>,
    /// The state for vertical scrollbar
    scrollbar_state_v: scrollbar::ScrollBarInteractionState,
    /// The state for horizontal scrollbar
    scrollbar_state_h: scrollbar::ScrollBarInteractionState,
    /// Velocity tracking for touch-driven inertia.
    velocity_tracker: Option<FoundationVelocityTracker>,
    /// Active inertia state after a touch release.
    active_inertia: Option<SplineInertia>,
    inertia_last_tick: Option<Instant>,
    /// Residual fling velocity captured when a touch press interrupts an active fling.
    flywheel_residual: Option<(ScrollVelocity, Instant)>,
    /// Active boundary overscroll stretch offset in local physical pixels.
    overscroll: (f32, f32),
    /// Active boundary overscroll velocity in local physical pixels per second.
    overscroll_velocity: (f32, f32),
    /// Whether an active touch gesture is holding or pulling boundary overscroll.
    overscroll_dragging: bool,
    /// Whether anything other than construction has positioned this viewport.
    ///
    /// Virtualized containers need to tell "this viewport has not been set up
    /// yet" apart from "the viewport sits at the top", because a fresh
    /// viewport and a viewport scrolled back to the top both report a zero
    /// offset.
    positioned: bool,
    signals: Option<ScrollableSignals>,
    lazy_window: Option<LazyScrollWindow>,
}

impl Default for ScrollableController {
    fn default() -> Self {
        Self::new()
    }
}

impl ScrollableController {
    /// Creates an unscrolled controller.
    pub fn new() -> Self {
        Self {
            density: tessera_ui::dp::scale_factor(),
            viewport_scale: 1.0,
            viewport_axes: None,
            child_position: PxPosition::ZERO,
            target_position: PxPosition::ZERO,
            target_position_f32: (0.0, 0.0),
            child_position_f32: (0.0, 0.0),
            animation_position: (0.0, 0.0),
            child_size: ComputedData::ZERO,
            visible_size: ComputedData::ZERO,
            override_child_size: None,
            last_frame: None,
            scrollbar_state_v: scrollbar::ScrollBarInteractionState::default(),
            scrollbar_state_h: scrollbar::ScrollBarInteractionState::default(),
            velocity_tracker: None,
            active_inertia: None,
            inertia_last_tick: None,
            flywheel_residual: None,
            overscroll: (0.0, 0.0),
            overscroll_velocity: (0.0, 0.0),
            overscroll_dragging: false,
            positioned: false,
            signals: None,
            lazy_window: None,
        }
    }

    pub(crate) fn scrollbar_signal(&self, vertical: bool) -> Option<State<u64>> {
        self.signals
            .map(|s| {
                if vertical {
                    s.scrollbar_v
                } else {
                    s.scrollbar_h
                }
            })
            .filter(State::is_alive)
    }

    pub(crate) fn density_differs(&self, density: f64) -> bool {
        self.density != density
    }

    pub(crate) fn lazy_window_differs(&self, window: LazyScrollWindow) -> bool {
        self.lazy_window != Some(window)
    }

    pub(crate) fn set_lazy_window(&mut self, window: Option<LazyScrollWindow>) {
        self.lazy_window = window;
    }

    pub(crate) fn notify_scrollbar_interaction(&self, vertical: bool) {
        if let Some(sig) = self.scrollbar_signal(vertical) {
            bump_signal(sig);
        }
    }

    fn notify_animation_if_pending(&self) {
        if self.has_pending_animation_frame()
            && let Some(signals) = self.signals
        {
            bump_signal(signals.animation);
        }
    }

    fn notify_extents_changed(&mut self) {
        if let Some(signals) = self.signals {
            bump_signal(signals.scrollbar_v);
            bump_signal(signals.scrollbar_h);
        }
        if let Some(window) = self.lazy_window {
            bump_signal(window.signal);
        }
    }

    fn notify_position_changed(&mut self) {
        if let Some(window) = self.lazy_window {
            let offset = if window.vertical {
                (-self.child_position.y_px()).max(Px::ZERO)
            } else {
                (-self.child_position.x_px()).max(Px::ZERO)
            };
            if offset < window.valid_min || offset >= window.valid_max {
                bump_signal(window.signal);
            }
        }
    }

    /// Returns the current child position relative to the scrollable container.
    ///
    /// Values are already clamped.
    pub fn child_position(&self) -> PxPosition {
        self.child_position
    }

    /// Returns the active boundary overscroll stretch offset in physical pixels.
    pub fn overscroll_offset(&self) -> PxPosition {
        PxPosition::from_f32_xy(self.overscroll.0, self.overscroll.1)
    }

    fn notify_stretch_changed(&self) {
        if let Some(signals) = self.signals {
            bump_signal(signals.stretch);
        }
    }

    fn normalized_overscroll_stretch(&self) -> (f32, f32) {
        let w = self.visible_size.width.to_f32().max(120.0);
        let h = self.visible_size.height.to_f32().max(120.0);
        let sx = if self.overscroll.0.abs() < 0.05 {
            0.0
        } else {
            (self.overscroll.0 / w)
                .clamp(-OVERSCROLL_MAX_STRETCH_RATIO, OVERSCROLL_MAX_STRETCH_RATIO)
        };
        let sy = if self.overscroll.1.abs() < 0.05 {
            0.0
        } else {
            (self.overscroll.1 / h)
                .clamp(-OVERSCROLL_MAX_STRETCH_RATIO, OVERSCROLL_MAX_STRETCH_RATIO)
        };
        (sx, sy)
    }

    /// Returns whether this viewport has been positioned by scrolling yet.
    ///
    /// A freshly created controller reports `false`. Any scroll input,
    /// programmatic position or animation marks it as positioned, so
    /// consumers can distinguish an untouched viewport from one that
    /// currently sits at the top.
    pub fn is_positioned(&self) -> bool {
        self.positioned
    }

    /// Returns the currently visible viewport size of the scrollable container.
    pub fn visible_size(&self) -> ComputedData {
        self.visible_size
    }

    #[cfg(test)]
    pub(crate) fn set_visible_size_for_test(&mut self, size: ComputedData) {
        self.visible_size = size;
        self.notify_extents_changed();
    }

    pub(crate) fn child_size(&self) -> ComputedData {
        self.child_size
    }

    /// Overrides the child size used for scroll extent calculation.
    ///
    /// The new extent is immediately available to scrolling and scrollbars.
    pub fn override_child_size(&mut self, size: ComputedData) {
        self.update_density(tessera_ui::dp::scale_factor());
        self.override_child_size = Some(size);
        self.child_size = size;
        if let Some((vertical, horizontal)) = self.viewport_axes
            && self.visible_size != ComputedData::ZERO
            && self.needs_layout_reconciliation(size, self.visible_size, vertical, horizontal)
        {
            self.reconcile_layout_extents(size, self.visible_size, vertical, horizontal);
        } else {
            self.notify_extents_changed();
        }
    }

    pub(crate) fn target_position(&self) -> PxPosition {
        self.target_position
    }

    pub(crate) fn set_target_position(&mut self, target: PxPosition) {
        self.update_density(tessera_ui::dp::scale_factor());
        self.cancel_inertia();
        self.velocity_tracker = None;
        self.positioned = true;
        self.target_position = target;
        self.target_position_f32 = (target.x, target.y);
        self.notify_animation_if_pending();
    }

    /// Instantly sets the scroll position without animation.
    ///
    /// This is useful for restoring a saved scroll position when remounting
    /// a component.
    pub fn set_scroll_position(&mut self, position: PxPosition) {
        self.update_density(tessera_ui::dp::scale_factor());
        self.cancel_inertia();
        self.velocity_tracker = None;
        self.flywheel_residual = None;
        self.reset_overscroll();
        self.last_frame = None;
        self.positioned = true;
        self.child_position = position;
        self.target_position = position;
        self.child_position_f32 = (position.x, position.y);
        self.animation_position = (position.x as f64, position.y as f64);
        self.target_position_f32 = (position.x, position.y);
        self.notify_position_changed();
    }

    pub(crate) fn translate_scroll_position(&mut self, delta: PxPosition) {
        // Layout anchoring changes the content origin, not the remaining
        // motion.
        self.child_position = self.child_position + delta;
        self.target_position = self.target_position + delta;
        self.child_position_f32.0 += delta.x;
        self.child_position_f32.1 += delta.y;
        self.target_position_f32.0 += delta.x;
        self.target_position_f32.1 += delta.y;
        self.animation_position.0 += f64::from(delta.x);
        self.animation_position.1 += f64::from(delta.y);
        self.notify_position_changed();
    }

    pub(crate) fn update_density(&mut self, density: f64) -> f64 {
        let ratio = density / self.density;
        if density == self.density {
            return 1.0;
        }
        self.density = density;
        self.animation_position.0 *= ratio;
        self.animation_position.1 *= ratio;
        self.child_position_f32 = (
            self.animation_position.0 as f32,
            self.animation_position.1 as f32,
        );
        self.target_position_f32.0 = (f64::from(self.target_position_f32.0) * ratio) as f32;
        self.target_position_f32.1 = (f64::from(self.target_position_f32.1) * ratio) as f32;
        self.child_position =
            PxPosition::from_f32_xy(self.child_position_f32.0, self.child_position_f32.1);
        self.target_position =
            PxPosition::from_f32_xy(self.target_position_f32.0, self.target_position_f32.1);
        let scale_size = |size: ComputedData| ComputedData {
            width: Px((f64::from(size.width.0) * ratio) as i32),
            height: Px((f64::from(size.height.0) * ratio) as i32),
        };
        self.child_size = scale_size(self.child_size);
        self.visible_size = scale_size(self.visible_size);
        self.override_child_size = self.override_child_size.map(scale_size);
        if let Some(inertia) = &mut self.active_inertia {
            inertia.scale_by(ratio as f32);
        }
        self.overscroll.0 *= ratio as f32;
        self.overscroll.1 *= ratio as f32;
        self.overscroll_velocity.0 *= ratio as f32;
        self.overscroll_velocity.1 *= ratio as f32;
        self.flywheel_residual = None;
        // Samples collected in the previous physical units cannot be mixed with
        // new input.
        self.velocity_tracker = None;
        ratio
    }

    fn needs_layout_reconciliation(
        &self,
        child_size: ComputedData,
        visible_size: ComputedData,
        vertical: bool,
        horizontal: bool,
    ) -> bool {
        self.child_size != child_size
            || self.visible_size != visible_size
            || constrain_position(
                self.child_position,
                &child_size,
                &visible_size,
                vertical,
                horizontal,
            ) != self.child_position
            || constrain_position(
                self.target_position,
                &child_size,
                &visible_size,
                vertical,
                horizontal,
            ) != self.target_position
    }

    fn reconcile_layout_extents(
        &mut self,
        child_size: ComputedData,
        visible_size: ComputedData,
        vertical: bool,
        horizontal: bool,
    ) {
        self.child_size = child_size;
        self.visible_size = visible_size;
        let minimum = constrain_position(
            PxPosition::new(Px(i32::MIN), Px(i32::MIN)),
            &child_size,
            &visible_size,
            vertical,
            horizontal,
        );
        self.animation_position.0 = self.animation_position.0.clamp(f64::from(minimum.x), 0.0);
        self.animation_position.1 = self.animation_position.1.clamp(f64::from(minimum.y), 0.0);
        self.child_position_f32 = (
            self.animation_position.0 as f32,
            self.animation_position.1 as f32,
        );
        self.child_position =
            PxPosition::from_f32_xy(self.child_position_f32.0, self.child_position_f32.1);
        self.target_position_f32.0 = self.target_position_f32.0.clamp(minimum.x, 0.0);
        self.target_position_f32.1 = self.target_position_f32.1.clamp(minimum.y, 0.0);
        self.target_position =
            PxPosition::from_f32_xy(self.target_position_f32.0, self.target_position_f32.1);
        if let Some(inertia) = &mut self.active_inertia {
            inertia.position_x = inertia.position_x.clamp(minimum.x, 0.0);
            inertia.position_y = inertia.position_y.clamp(minimum.y, 0.0);
        }
        if !self.has_pending_animation_frame() {
            self.last_frame = None;
        }
        self.notify_extents_changed();
        self.notify_animation_if_pending();
    }

    pub(crate) fn update_scroll_position(&mut self, now: Instant, smoothing: f32) -> bool {
        let delta_time = self
            .last_frame
            .map(|last| now.saturating_duration_since(last).as_secs_f32())
            .unwrap_or(1.0 / 60.0)
            .clamp(0.0, 0.25);
        self.last_frame = Some(now);
        let old = self.child_position;
        let (target_x, target_y) = self.target_position_f32;
        let (current_x, current_y) = self.animation_position;
        let smoothing = smoothing.clamp(0.0, 0.9999);
        let response = if smoothing == 0.0 {
            f32::INFINITY
        } else {
            -(smoothing).ln() * 60.0
        };
        let factor = if response.is_infinite() {
            1.0
        } else {
            1.0 - (-response * delta_time).exp()
        };
        self.animation_position = (
            current_x + (target_x as f64 - current_x) * factor as f64,
            current_y + (target_y as f64 - current_y) * factor as f64,
        );
        if (target_x as f64 - self.animation_position.0).abs() < 0.01 {
            self.animation_position.0 = target_x as f64;
        }
        if (target_y as f64 - self.animation_position.1).abs() < 0.01 {
            self.animation_position.1 = target_y as f64;
        }
        self.child_position_f32 = (
            self.animation_position.0 as f32,
            self.animation_position.1 as f32,
        );
        self.child_position =
            PxPosition::from_f32_xy(self.child_position_f32.0, self.child_position_f32.1);
        let overscroll_changed = self.advance_overscroll_relaxation(delta_time);
        if !self.has_pending_animation_frame() {
            self.last_frame = None;
            self.animation_position = (target_x as f64, target_y as f64);
        }
        if old != self.child_position {
            self.positioned = true;
            self.notify_position_changed();
        }
        if overscroll_changed {
            self.notify_stretch_changed();
        }
        old != self.child_position || overscroll_changed
    }

    fn reset_overscroll(&mut self) {
        if self.overscroll != (0.0, 0.0) || self.overscroll_velocity != (0.0, 0.0) {
            self.overscroll = (0.0, 0.0);
            self.overscroll_velocity = (0.0, 0.0);
            self.overscroll_dragging = false;
            self.notify_stretch_changed();
        } else {
            self.overscroll_dragging = false;
        }
    }

    fn advance_overscroll_relaxation(&mut self, dt: f32) -> bool {
        if self.overscroll_dragging || dt <= 0.0 {
            return false;
        }
        let step_axis = |x0: f32, v0: f32| -> (f32, f32) {
            if x0.abs() < 0.05 && v0.abs() < 0.5 {
                return (0.0, 0.0);
            }
            let exp_term = (-OVERSCROLL_OMEGA * dt).exp();
            let c2 = v0 + OVERSCROLL_OMEGA * x0;
            let x1 = (x0 + c2 * dt) * exp_term;
            let v1 = (v0 - OVERSCROLL_OMEGA * c2 * dt) * exp_term;
            if x1.abs() < 0.05 && v1.abs() < 0.5 {
                (0.0, 0.0)
            } else {
                (x1, v1)
            }
        };
        let prev = self.overscroll;
        let (nx, vx) = step_axis(self.overscroll.0, self.overscroll_velocity.0);
        let (ny, vy) = step_axis(self.overscroll.1, self.overscroll_velocity.1);
        self.overscroll = (nx, ny);
        self.overscroll_velocity = (vx, vy);
        (prev.0 - nx).abs() >= 0.01
            || (prev.1 - ny).abs() >= 0.01
            || ((nx == 0.0 || ny == 0.0) && prev != self.overscroll)
    }

    fn unwind_overscroll(&mut self, delta: ScrollDelta) -> (ScrollDelta, ScrollDelta) {
        let unwind_axis = |cur: &mut f32, d: f32| -> (f32, f32) {
            if cur.abs() <= 0.05 || d * (*cur) >= 0.0 {
                return (0.0, d);
            }
            if (*cur + d) * (*cur) <= 0.0 {
                let consumed = -*cur;
                *cur = 0.0;
                (consumed, d - consumed)
            } else {
                *cur += d;
                (d, 0.0)
            }
        };
        let prev = self.overscroll;
        let (ux, rx) = unwind_axis(&mut self.overscroll.0, delta.x);
        let (uy, ry) = unwind_axis(&mut self.overscroll.1, delta.y);
        if self.overscroll != prev {
            self.notify_stretch_changed();
        }
        (ScrollDelta::new(ux, uy), ScrollDelta::new(rx, ry))
    }

    fn pull_overscroll(
        &mut self,
        dx: f32,
        dy: f32,
        viewport: ComputedData,
        vertical: bool,
        horizontal: bool,
    ) {
        let extent = self.override_child_size.unwrap_or(self.child_size);
        let can_x = horizontal && extent.width > viewport.width;
        let can_y = vertical && extent.height > viewport.height;
        let local_density = (self.density as f32 / self.viewport_scale.max(f32::EPSILON)).max(0.5);
        let max_px = (OVERSCROLL_MAX_DP * local_density).max(1.0);
        let prev = self.overscroll;
        if can_x && dx.abs() > 0.01 {
            let resistance = 0.48 / (1.0 + (self.overscroll.0.abs() / max_px) * 2.2);
            self.overscroll.0 = (self.overscroll.0 + dx * resistance).clamp(-max_px, max_px);
            self.overscroll_velocity.0 = 0.0;
        }
        if can_y && dy.abs() > 0.01 {
            let resistance = 0.48 / (1.0 + (self.overscroll.1.abs() / max_px) * 2.2);
            self.overscroll.1 = (self.overscroll.1 + dy * resistance).clamp(-max_px, max_px);
            self.overscroll_velocity.1 = 0.0;
        }
        if self.overscroll != prev {
            self.overscroll_dragging = true;
            self.notify_stretch_changed();
        }
    }

    fn release_overscroll_drag(&mut self) {
        if self.overscroll_dragging {
            self.overscroll_dragging = false;
            self.notify_animation_if_pending();
        }
    }

    fn absorb_overscroll_velocity(
        &mut self,
        velocity: ScrollVelocity,
        viewport: ComputedData,
        vertical: bool,
        horizontal: bool,
    ) {
        let extent = self.override_child_size.unwrap_or(self.child_size);
        let can_x = horizontal && extent.width > viewport.width;
        let can_y = vertical && extent.height > viewport.height;
        let local_density = (self.density as f32 / self.viewport_scale.max(f32::EPSILON)).max(0.5);
        let min_speed = SCROLL_INERTIA_MIN_VELOCITY_DP * local_density;
        let max_px = (OVERSCROLL_MAX_DP * local_density).max(1.0);
        let max_impulse = max_px * OVERSCROLL_OMEGA * std::f32::consts::E * 0.72;
        let mut triggered = false;
        if can_x && velocity.x.abs() >= min_speed {
            self.overscroll_velocity.0 = (velocity.x * 0.20).clamp(-max_impulse, max_impulse);
            triggered = true;
        }
        if can_y && velocity.y.abs() >= min_speed {
            self.overscroll_velocity.1 = (velocity.y * 0.20).clamp(-max_impulse, max_impulse);
            triggered = true;
        }
        if triggered {
            self.overscroll_dragging = false;
            self.notify_animation_if_pending();
        }
    }

    fn is_catchable_fling(&self, transform_scale: f32) -> bool {
        let Some(inertia) = &self.active_inertia else {
            return false;
        };
        let threshold =
            SCROLL_FLING_CATCH_VELOCITY_DP * (self.density as f32 / transform_scale.max(1e-4));
        inertia.velocity_x.hypot(inertia.velocity_y) >= threshold
    }

    fn begin_touch_press(&mut self, now: Instant) {
        self.flywheel_residual = self
            .active_inertia
            .as_ref()
            .map(|i| (ScrollVelocity::new(i.velocity_x, i.velocity_y), now));
        self.cancel_inertia();
        self.overscroll_dragging = true;
        self.overscroll_velocity = (0.0, 0.0);
        self.target_position_f32 = self.child_position_f32;
        self.target_position = self.child_position;
        self.velocity_tracker = Some(FoundationVelocityTracker::new(
            now,
            SCROLL_VELOCITY_SAMPLE_WINDOW,
            SCROLL_VELOCITY_IDLE_CUTOFF,
        ));
    }

    fn cancel_inertia(&mut self) {
        self.active_inertia = None;
        self.inertia_last_tick = None;
    }

    // Direct-manipulation input starts at the displayed floating-point
    // position, discarding any pending line-wheel animation rather than
    // jumping to it.
    fn apply_input_delta(
        &mut self,
        delta: ScrollDelta,
        source: ScrollEventSource,
        discrete: bool,
        container_size: &ComputedData,
        vertical: bool,
        horizontal: bool,
    ) -> ScrollDelta {
        self.cancel_inertia();
        if source != ScrollEventSource::Touch {
            self.velocity_tracker = None;
        }
        let immediate = !discrete;
        if immediate {
            self.target_position_f32 = self.child_position_f32;
            self.target_position = self.child_position;
        }
        let consumed = self.apply_scroll_delta(delta, container_size, vertical, horizontal);
        if immediate {
            self.child_position_f32 = self.target_position_f32;
            self.child_position = self.target_position;
            self.animation_position = (
                self.child_position_f32.0 as f64,
                self.child_position_f32.1 as f64,
            );
        }
        if immediate {
            self.notify_position_changed();
        } else {
            self.notify_animation_if_pending();
        }
        consumed
    }
    fn apply_scroll_delta(
        &mut self,
        delta: ScrollDelta,
        container_size: &ComputedData,
        vertical_scrollable: bool,
        horizontal_scrollable: bool,
    ) -> ScrollDelta {
        self.positioned = true;
        let current_target = self.target_position_f32;
        let proposed = (current_target.0 + delta.x, current_target.1 + delta.y);
        let extent_size = self.override_child_size.unwrap_or(self.child_size);
        let constrained_target = constrain_position(
            PxPosition::new(Px::new(i32::MIN), Px::new(i32::MIN)),
            &extent_size,
            container_size,
            vertical_scrollable,
            horizontal_scrollable,
        );
        let constrained = (constrained_target.x, constrained_target.y);
        let next = (
            clamp_scroll_coordinate(proposed.0, constrained.0, horizontal_scrollable),
            clamp_scroll_coordinate(proposed.1, constrained.1, vertical_scrollable),
        );
        self.target_position_f32 = next;
        self.target_position = PxPosition::from_f32_xy(next.0, next.1);
        self.notify_animation_if_pending();
        ScrollDelta::new(next.0 - current_target.0, next.1 - current_target.1)
    }

    fn push_touch_delta(&mut self, now: Instant, dx: f32, dy: f32) {
        let tracker = self.velocity_tracker.get_or_insert_with(|| {
            FoundationVelocityTracker::new(
                now,
                SCROLL_VELOCITY_SAMPLE_WINDOW,
                SCROLL_VELOCITY_IDLE_CUTOFF,
            )
        });
        tracker.push_delta(now, dx, dy);
    }

    fn resolve_touch_velocity(&mut self, now: Instant) -> ScrollVelocity {
        let Some(mut tracker) = self.velocity_tracker.take() else {
            self.flywheel_residual = None;
            return ScrollVelocity::ZERO;
        };
        if let Some(velocity) = tracker.resolve(now) {
            let density = self.density as f32;
            let speed = velocity.x.hypot(velocity.y);
            if speed.is_finite() && speed > SCROLL_INERTIA_START_THRESHOLD_DP * density {
                let scale = (SCROLL_INERTIA_MAX_VELOCITY_DP * density / speed).min(1.0);
                return ScrollVelocity::new(velocity.x * scale, velocity.y * scale);
            }
        }
        self.flywheel_residual = None;
        ScrollVelocity::ZERO
    }

    fn apply_flywheel_boost(
        &mut self,
        now: Instant,
        local_velocity: ScrollVelocity,
        transform_scale: f32,
    ) -> ScrollVelocity {
        let Some((residual, captured_at)) = self.flywheel_residual.take() else {
            return local_velocity;
        };
        if local_velocity.is_zero()
            || now.saturating_duration_since(captured_at) > SCROLL_FLYWHEEL_WINDOW
        {
            return local_velocity;
        }
        let local_density = (self.density as f32 / transform_scale.max(1e-4)).max(0.5);
        let min_res = SCROLL_FLYWHEEL_MIN_RESIDUAL_DP * local_density;
        let min_flick = SCROLL_FLYWHEEL_MIN_FLICK_DP * local_density;
        let max_speed = SCROLL_INERTIA_MAX_VELOCITY_DP * local_density;

        let mut vx = local_velocity.x;
        let mut vy = local_velocity.y;
        if residual.x.abs() >= min_res
            && vx.abs() >= min_flick
            && residual.x.signum() == vx.signum()
        {
            vx += residual.x * SCROLL_FLYWHEEL_GAIN;
        }
        if residual.y.abs() >= min_res
            && vy.abs() >= min_flick
            && residual.y.signum() == vy.signum()
        {
            vy += residual.y * SCROLL_FLYWHEEL_GAIN;
        }
        let speed = vx.hypot(vy);
        if speed > max_speed && speed.is_finite() {
            let scale = max_speed / speed;
            vx *= scale;
            vy *= scale;
        }
        ScrollVelocity::new(vx, vy)
    }

    fn start_inertia(&mut self, now: Instant, velocity: ScrollVelocity) {
        if velocity.is_zero() {
            return;
        }
        let local_density = (self.density as f32 / self.viewport_scale.max(1e-4)).max(0.5);
        self.inertia_last_tick = Some(now);
        self.active_inertia = Some(SplineInertia::new(
            self.target_position_f32.0,
            self.target_position_f32.1,
            tessera_foundation::scroll_physics::ScrollVelocity::new(velocity.x, velocity.y),
            local_density,
        ));
        self.notify_animation_if_pending();
    }

    fn has_pending_animation_frame(&self) -> bool {
        self.child_position_f32 != self.target_position_f32
            || self.active_inertia.is_some()
            || (!self.overscroll_dragging
                && (self.overscroll.0.abs() >= 0.05
                    || self.overscroll.1.abs() >= 0.05
                    || self.overscroll_velocity.0.abs() >= 0.5
                    || self.overscroll_velocity.1.abs() >= 0.5))
    }
}

pub(crate) fn synchronize_scroll_density(controller: State<ScrollableController>) {
    let density = tessera_ui::dp::scale_factor();
    if controller.with(|controller| controller.density != density) {
        controller.with_mut(|controller| {
            controller.update_density(density);
        });
    }
}

#[derive(Clone, PartialEq)]
struct ScrollableAlongsideLayout {
    vertical: bool,
    horizontal: bool,
}

impl tessera_ui::LayoutPolicy for ScrollableAlongsideLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        let mut final_size = ComputedData::ZERO;
        let child_constraint = input.parent_constraint().without_min();
        let mut content_constraint = Constraint::new(
            input.parent_constraint().width(),
            input.parent_constraint().height(),
        );

        if self.vertical {
            let scrollbar = children[1];
            let size = scrollbar.measure(input, &child_constraint)?;
            content_constraint.width -= size.width;
            final_size.width += size.width;
        }

        if self.horizontal {
            let scrollbar = if self.vertical {
                children[2]
            } else {
                children[1]
            };
            let size = scrollbar.measure(input, &child_constraint)?;
            content_constraint.height -= size.height;
            final_size.height += size.height;
        }

        let content = children[0];
        let content_measurement = content.measure(input, &content_constraint)?;
        final_size.width += content_measurement.width;
        final_size.height += content_measurement.height;

        result.place_child(content, PxPosition::ZERO);
        if self.vertical {
            result.place_child(
                children[1],
                PxPosition::new(content_measurement.width, Px::ZERO),
            );
        }
        if self.horizontal {
            let scrollbar = if self.vertical {
                children[2]
            } else {
                children[1]
            };
            result.place_child(
                scrollbar,
                PxPosition::new(Px::ZERO, content_measurement.height),
            );
        }

        Ok(result.with_size(final_size))
    }
}

#[derive(Clone, PartialEq)]
struct ScrollableOverlayLayout {
    vertical: bool,
    horizontal: bool,
}

impl tessera_ui::LayoutPolicy for ScrollableOverlayLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        let content_constraint = Constraint::new(
            input.parent_constraint().width(),
            input.parent_constraint().height(),
        );
        let content = children[0];
        let content_measurement = content.measure(input, &content_constraint)?;
        let final_size = content_measurement.size();
        result.place_child(content, PxPosition::ZERO);

        let scrollbar_constraint = Constraint::new(
            AxisConstraint::at_most(final_size.width),
            AxisConstraint::at_most(final_size.height),
        );
        if self.vertical {
            let scrollbar = children[1];
            let size = scrollbar.measure(input, &scrollbar_constraint)?;
            result.place_child(
                scrollbar,
                PxPosition::new(
                    (final_size.width - size.width).max(Px::ZERO),
                    (final_size.height - size.height).max(Px::ZERO),
                ),
            );
        }
        if self.horizontal {
            let scrollbar = if self.vertical {
                children[2]
            } else {
                children[1]
            };
            let size = scrollbar.measure(input, &scrollbar_constraint)?;
            result.place_child(
                scrollbar,
                PxPosition::new(
                    (final_size.width - size.width).max(Px::ZERO),
                    (final_size.height - size.height).max(Px::ZERO),
                ),
            );
        }

        Ok(result.with_size(final_size))
    }
}

struct ScrollLayoutModifierNode {
    controller: State<ScrollableController>,
    vertical: bool,
    horizontal: bool,
    apply_child_offset: bool,
}

impl PartialEq for ScrollLayoutModifierNode {
    fn eq(&self, other: &Self) -> bool {
        self.controller == other.controller
            && self.vertical == other.vertical
            && self.horizontal == other.horizontal
            && self.apply_child_offset == other.apply_child_offset
    }
}

impl LayoutModifier for ScrollLayoutModifierNode {
    fn measure(
        &self,
        input: &LayoutModifierInput<'_>,
        child: &mut dyn LayoutModifierChild,
    ) -> Result<LayoutResult, MeasurementError> {
        let parent = input.layout_input.parent_constraint();
        let mut child_constraint = *parent.as_ref();
        if self.vertical {
            child_constraint.height = if self.apply_child_offset {
                AxisConstraint::NONE
            } else {
                parent.height().without_min()
            };
        }
        if self.horizontal {
            child_constraint.width = if self.apply_child_offset {
                AxisConstraint::NONE
            } else {
                parent.width().without_min()
            };
        }

        let child_measurement = child.measure(&child_constraint)?;
        let width = parent.width().clamp(child_measurement.width);
        let height = parent.height().clamp(child_measurement.height);
        let computed_data = ComputedData { width, height };
        let current_child_position = if self.apply_child_offset {
            input.placement(|| {
                let (next_child_size, needs_reconcile, pos) = self.controller.with(|c| {
                    let next_child_size = c.override_child_size.unwrap_or(child_measurement);
                    let needs_reconcile = c.needs_layout_reconciliation(
                        next_child_size,
                        computed_data,
                        self.vertical,
                        self.horizontal,
                    );
                    (next_child_size, needs_reconcile, c.child_position())
                });
                if needs_reconcile {
                    self.controller.with_mut(|c| {
                        c.reconcile_layout_extents(
                            next_child_size,
                            computed_data,
                            self.vertical,
                            self.horizontal,
                        )
                    });
                    self.controller.with(|c| c.child_position())
                } else {
                    pos
                }
            })
        } else {
            self.controller.with_mut(|c| {
                let next_child_size = c.override_child_size.unwrap_or(child_measurement);
                if c.needs_layout_reconciliation(
                    next_child_size,
                    computed_data,
                    self.vertical,
                    self.horizontal,
                ) {
                    c.reconcile_layout_extents(
                        next_child_size,
                        computed_data,
                        self.vertical,
                        self.horizontal,
                    );
                }
            });
            PxPosition::ZERO
        };
        child.place(current_child_position);

        Ok(LayoutResult::new(computed_data))
    }
}

pub(crate) fn apply_scroll_modifier(
    base: Modifier,
    controller: State<ScrollableController>,
    vertical: bool,
    horizontal: bool,
) -> Modifier {
    if !(vertical || horizontal) {
        return base;
    }

    base.push_build(ScrollBuild {
        controller,
        vertical,
        horizontal,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct OverscrollStretchDrawModifier {
    stretch_x: f32,
    stretch_y: f32,
}

impl DrawModifierNode for OverscrollStretchDrawModifier {
    fn has_lifecycle_hooks(&self) -> bool {
        false
    }

    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent) {
        content.draw(ctx.render_input);
        if self.stretch_x.abs() > 1e-4 || self.stretch_y.abs() > 1e-4 {
            ctx.render_input
                .metadata_mut()
                .fragment_mut()
                .push_draw_command(OverscrollStretchCommand {
                    stretch_x: self.stretch_x,
                    stretch_y: self.stretch_y,
                    opacity: 1.0,
                });
        }
    }
}

struct ScrollBuild {
    controller: State<ScrollableController>,
    vertical: bool,
    horizontal: bool,
}

impl BuildModifierNode for ScrollBuild {
    fn materialize(&self, context: &mut ModifierBuildContext) -> Option<Modifier> {
        let Self {
            controller,
            vertical,
            horizontal,
        } = *self;
        let anim_signal = context.state(|| 0_u64);
        let sb_v_signal = context.state(|| 0_u64);
        let sb_h_signal = context.state(|| 0_u64);
        let stretch_signal = context.state(|| 0_u64);
        let signals = ScrollableSignals {
            animation: anim_signal,
            scrollbar_v: sb_v_signal,
            scrollbar_h: sb_h_signal,
            stretch: stretch_signal,
        };
        if controller.with_untracked(|c| c.signals != Some(signals)) {
            controller.with_mut(|c| {
                c.signals = Some(signals);
            });
        }
        let _ = anim_signal.get();
        let _ = stretch_signal.get();
        synchronize_scroll_density(controller);

        let scrollbar_state_v = ScrollBarController::viewport(controller, true);
        let scrollbar_state_h = ScrollBarController::viewport(controller, false);
        if controller.with_untracked(|c| c.has_pending_animation_frame()) {
            context.launch(run_frames(controller, |c, now| {
                c.update_scroll_position(now, DEFAULT_SCROLL_SMOOTHING);
                let still_pending = c.has_pending_animation_frame();
                if !still_pending && let Some(signals) = c.signals {
                    bump_signal(signals.animation);
                }
                still_pending
            }));
        }
        let (stretch_x, stretch_y) =
            controller.with_untracked(ScrollableController::normalized_overscroll_stretch);
        let nested_scroll_connection = context.nested_scroll_parent();
        let modifier = apply_scrollable_viewport_input_modifier(ScrollableViewportInputArgs {
            base: Modifier::new(),
            controller,
            vertical,
            horizontal,
            scrollbar_behavior: ScrollBarBehavior::Hidden,
            scrollbar_state_v,
            scrollbar_state_h,
            nested_scroll_connection,
        });
        let modifier = modifier.on_layout_coordinates(move |coordinates: LayoutCoordinates| {
            let scale = coordinates.local_to_window.scale();
            if controller.with(|controller| (controller.viewport_scale, controller.viewport_axes))
                != (scale, Some((vertical, horizontal)))
            {
                controller.with_mut(|controller| {
                    controller.viewport_scale = scale;
                    controller.viewport_axes = Some((vertical, horizontal));
                });
            }
        });
        let modifier =
            apply_scrollable_focus_reveal_modifier(modifier, controller, vertical, horizontal);
        let modifier = if stretch_x.abs() > 1e-4 || stretch_y.abs() > 1e-4 {
            modifier.push_draw(OverscrollStretchDrawModifier {
                stretch_x,
                stretch_y,
            })
        } else {
            modifier
        };
        Some(
            modifier
                .clip_to_bounds()
                .push_layout(ScrollLayoutModifierNode {
                    controller,
                    vertical,
                    horizontal,
                    apply_child_offset: true,
                }),
        )
    }
}

#[tessera]
pub(crate) fn scrollable(
    modifier: Option<Modifier>,
    vertical: Option<bool>,
    horizontal: Option<bool>,
    scroll_smoothing: Option<f32>,
    apply_child_offset: Option<bool>,
    scrollbar_behavior: Option<ScrollBarBehavior>,
    scrollbar_track_color: Option<Color>,
    scrollbar_thumb_color: Option<Color>,
    scrollbar_thumb_hover_color: Option<Color>,
    scrollbar_layout: Option<ScrollBarLayout>,
    controller: Option<State<ScrollableController>>,
    child: Option<RenderSlot>,
) {
    let vertical = vertical.unwrap_or(false);
    let horizontal = horizontal.unwrap_or(false);
    let scroll_smoothing = scroll_smoothing.unwrap_or(DEFAULT_SCROLL_SMOOTHING);
    let apply_child_offset = apply_child_offset.unwrap_or(true);
    let scrollbar_behavior = scrollbar_behavior.unwrap_or_default();
    let scrollbar_layout = scrollbar_layout.unwrap_or_default();
    let controller = match controller {
        Some(value) => value,
        None => remember(ScrollableController::new),
    };
    let child = child.unwrap_or_else(RenderSlot::empty);
    let modifier = modifier.unwrap_or_else(|| Modifier::new().fill_max_size());

    match scrollbar_layout {
        ScrollBarLayout::Alongside => {
            layout(Stack).modifier(modifier).child(move || {
                scrollable_with_alongside_scrollbar()
                    .controller(controller)
                    .vertical(vertical)
                    .horizontal(horizontal)
                    .scroll_smoothing(scroll_smoothing)
                    .apply_child_offset(apply_child_offset)
                    .scrollbar_behavior(scrollbar_behavior.clone())
                    .scrollbar_track_color_optional(scrollbar_track_color)
                    .scrollbar_thumb_color_optional(scrollbar_thumb_color)
                    .scrollbar_thumb_hover_color_optional(scrollbar_thumb_hover_color)
                    .child_shared(child);
            });
        }
        ScrollBarLayout::Overlay => {
            layout(Stack).modifier(modifier).child(move || {
                scrollable_with_overlay_scrollbar()
                    .controller(controller)
                    .vertical(vertical)
                    .horizontal(horizontal)
                    .scroll_smoothing(scroll_smoothing)
                    .apply_child_offset(apply_child_offset)
                    .scrollbar_behavior(scrollbar_behavior.clone())
                    .scrollbar_track_color_optional(scrollbar_track_color)
                    .scrollbar_thumb_color_optional(scrollbar_thumb_color)
                    .scrollbar_thumb_hover_color_optional(scrollbar_thumb_hover_color)
                    .child_shared(child);
            });
        }
    }
}

#[tessera]
fn scrollbar_v_bound(
    controller: Option<State<ScrollableController>>,
    thickness: Option<Dp>,
    scrollbar_behavior: Option<ScrollBarBehavior>,
    track_color: Option<Color>,
    thumb_color: Option<Color>,
    thumb_hover_color: Option<Color>,
    scrollbar_controller: Option<ScrollBarController>,
) {
    let controller = controller.expect("scrollbar_v_bound requires controller");
    let scrollbar_behavior = scrollbar_behavior.unwrap_or_default();
    scrollbar_v()
        .thickness_optional(thickness)
        .controller(controller)
        .scrollbar_behavior(scrollbar_behavior)
        .track_color_optional(track_color)
        .thumb_color_optional(thumb_color)
        .thumb_hover_color_optional(thumb_hover_color)
        .scrollbar_controller(
            scrollbar_controller.unwrap_or_else(|| ScrollBarController::viewport(controller, true)),
        );
}

#[tessera]
fn scrollbar_h_bound(
    controller: Option<State<ScrollableController>>,
    thickness: Option<Dp>,
    scrollbar_behavior: Option<ScrollBarBehavior>,
    track_color: Option<Color>,
    thumb_color: Option<Color>,
    thumb_hover_color: Option<Color>,
    scrollbar_controller: Option<ScrollBarController>,
) {
    let controller = controller.expect("scrollbar_h_bound requires controller");
    let scrollbar_behavior = scrollbar_behavior.unwrap_or_default();
    scrollbar_h()
        .thickness_optional(thickness)
        .controller(controller)
        .scrollbar_behavior(scrollbar_behavior)
        .track_color_optional(track_color)
        .thumb_color_optional(thumb_color)
        .thumb_hover_color_optional(thumb_hover_color)
        .scrollbar_controller(
            scrollbar_controller
                .unwrap_or_else(|| ScrollBarController::viewport(controller, false)),
        );
}

#[tessera]
fn scrollable_with_alongside_scrollbar(
    controller: Option<State<ScrollableController>>,
    vertical: Option<bool>,
    horizontal: Option<bool>,
    scroll_smoothing: Option<f32>,
    apply_child_offset: Option<bool>,
    scrollbar_behavior: Option<ScrollBarBehavior>,
    scrollbar_track_color: Option<Color>,
    scrollbar_thumb_color: Option<Color>,
    scrollbar_thumb_hover_color: Option<Color>,
    child: Option<RenderSlot>,
) {
    let vertical = vertical.unwrap_or(false);
    let horizontal = horizontal.unwrap_or(false);
    let scroll_smoothing = scroll_smoothing.unwrap_or(DEFAULT_SCROLL_SMOOTHING);
    let apply_child_offset = apply_child_offset.unwrap_or(true);
    let scrollbar_behavior = scrollbar_behavior.unwrap_or_default();
    let controller = controller.expect("scrollable_with_alongside_scrollbar requires controller");
    let child = child.unwrap_or_else(RenderSlot::empty);
    let scrollbar_v_state = ScrollBarController::viewport(controller, true);
    let scrollbar_h_state = ScrollBarController::viewport(controller, false);

    tessera_ui::layout::layout(ScrollableAlongsideLayout {
        vertical,
        horizontal,
    })
    .child(move || {
        scrollable_viewport()
            .vertical(vertical)
            .horizontal(horizontal)
            .scroll_smoothing(scroll_smoothing)
            .apply_child_offset(apply_child_offset)
            .scrollbar_behavior(scrollbar_behavior.clone())
            .controller(controller)
            .scrollbar_state_v(scrollbar_v_state)
            .scrollbar_state_h(scrollbar_h_state)
            .child_shared(child);

        if vertical {
            scrollbar_v_bound()
                .controller(controller)
                .scrollbar_behavior(scrollbar_behavior.clone())
                .thickness(ScrollbarDefaults::THICKNESS)
                .track_color_optional(scrollbar_track_color)
                .thumb_color_optional(scrollbar_thumb_color)
                .thumb_hover_color_optional(scrollbar_thumb_hover_color)
                .scrollbar_controller(scrollbar_v_state);
        }

        if horizontal {
            scrollbar_h_bound()
                .controller(controller)
                .scrollbar_behavior(scrollbar_behavior.clone())
                .thickness(ScrollbarDefaults::THICKNESS)
                .track_color_optional(scrollbar_track_color)
                .thumb_color_optional(scrollbar_thumb_color)
                .thumb_hover_color_optional(scrollbar_thumb_hover_color)
                .scrollbar_controller(scrollbar_h_state);
        }
    });
}

#[tessera]
fn scrollable_with_overlay_scrollbar(
    controller: Option<State<ScrollableController>>,
    vertical: Option<bool>,
    horizontal: Option<bool>,
    scroll_smoothing: Option<f32>,
    apply_child_offset: Option<bool>,
    scrollbar_behavior: Option<ScrollBarBehavior>,
    scrollbar_track_color: Option<Color>,
    scrollbar_thumb_color: Option<Color>,
    scrollbar_thumb_hover_color: Option<Color>,
    child: Option<RenderSlot>,
) {
    let vertical = vertical.unwrap_or(false);
    let horizontal = horizontal.unwrap_or(false);
    let scroll_smoothing = scroll_smoothing.unwrap_or(DEFAULT_SCROLL_SMOOTHING);
    let apply_child_offset = apply_child_offset.unwrap_or(true);
    let scrollbar_behavior = scrollbar_behavior.unwrap_or_default();
    let controller = controller.expect("scrollable_with_overlay_scrollbar requires controller");
    let child = child.unwrap_or_else(RenderSlot::empty);

    let scrollbar_v_state = ScrollBarController::viewport(controller, true);
    let scrollbar_h_state = ScrollBarController::viewport(controller, false);

    tessera_ui::layout::layout(ScrollableOverlayLayout {
        vertical,
        horizontal,
    })
    .child(move || {
        scrollable_viewport()
            .vertical(vertical)
            .horizontal(horizontal)
            .scroll_smoothing(scroll_smoothing)
            .apply_child_offset(apply_child_offset)
            .scrollbar_behavior(scrollbar_behavior.clone())
            .controller(controller)
            .scrollbar_state_v(scrollbar_v_state)
            .scrollbar_state_h(scrollbar_h_state)
            .child_shared(child);

        if vertical {
            scrollbar_v_bound()
                .controller(controller)
                .scrollbar_behavior(scrollbar_behavior.clone())
                .thickness(DEFAULT_OVERLAY_SCROLLBAR_THICKNESS)
                .track_color_optional(scrollbar_track_color)
                .thumb_color_optional(scrollbar_thumb_color)
                .thumb_hover_color_optional(scrollbar_thumb_hover_color)
                .scrollbar_controller(scrollbar_v_state);
        }

        if horizontal {
            scrollbar_h_bound()
                .controller(controller)
                .scrollbar_behavior(scrollbar_behavior.clone())
                .thickness(DEFAULT_OVERLAY_SCROLLBAR_THICKNESS)
                .track_color_optional(scrollbar_track_color)
                .thumb_color_optional(scrollbar_thumb_color)
                .thumb_hover_color_optional(scrollbar_thumb_hover_color)
                .scrollbar_controller(scrollbar_h_state);
        }
    });
}

struct ScrollSampleConsumption {
    child: ScrollDelta,
    gesture: ScrollDelta,
}

struct ScrollInputTarget<'a> {
    controller: State<ScrollableController>,
    vertical: bool,
    horizontal: bool,
    viewport: ComputedData,
    connection: Option<&'a NestedScrollConnection>,
    transform: tessera_ui::LocalToWindow,
}

impl ScrollInputTarget<'_> {
    fn apply(
        &self,
        event: &mut tessera_ui::ScrollEventContent,
        discrete: bool,
    ) -> ScrollSampleConsumption {
        let connection = self
            .connection
            .map(|connection| connection.in_space(self.transform));
        let available = ScrollDelta::new(event.delta_x, event.delta_y);
        let pre = connection
            .as_ref()
            .map(|connection| connection.pre_scroll(available, event.source))
            .unwrap_or(ScrollDelta::ZERO);
        let child = self.controller.with_mut(|controller| {
            controller.apply_input_delta(
                available - pre,
                event.source,
                discrete,
                &self.viewport,
                self.vertical,
                self.horizontal,
            )
        });
        let available_after_child = available - pre - child;
        let post = connection
            .as_ref()
            .map(|connection| connection.post_scroll(child, available_after_child, event.source))
            .unwrap_or(ScrollDelta::ZERO);
        let remaining = available_after_child - post;
        event.delta_x = remaining.x;
        event.delta_y = remaining.y;
        ScrollSampleConsumption {
            child,
            gesture: pre + child + post,
        }
    }
}

struct ScrollbarWheelModifierNode {
    controller: State<ScrollableController>,
    connection: Option<NestedScrollConnection>,
    scrollbar_controller: ScrollBarController,
    behavior: ScrollBarBehavior,
}

impl ScrollbarWheelModifierNode {
    async fn detect(&self, mut scope: tessera_ui::PointerInputScope) {
        detect_scroll_gestures(
            &mut scope,
            ScrollGestureConfig::default(),
            |input, change, event| {
                if !input.is_pointer_inside() || event.source != ScrollEventSource::Wheel {
                    return;
                }
                let (viewport_scale, axes) = self
                    .controller
                    .with(|controller| (controller.viewport_scale, controller.viewport_axes));
                let Some(axes) = axes else {
                    return;
                };
                let target = ScrollInputTarget {
                    controller: self.controller,
                    vertical: axes.0,
                    horizontal: axes.1,
                    viewport: self.controller.with(|controller| controller.visible_size()),
                    connection: self.connection.as_ref(),
                    transform: tessera_ui::LocalToWindow::new(viewport_scale, PxPosition::ZERO)
                        .expect("Viewport scale is finite and positive"),
                };
                let discrete = change.is_discrete_scroll();
                event.normalize_to_pixels();
                let to_viewport = input.local_to_window.scale() / viewport_scale;
                event.delta_x *= to_viewport;
                event.delta_y *= to_viewport;
                let consumption = target.apply(event, discrete);
                event.delta_x /= to_viewport;
                event.delta_y /= to_viewport;
                if !consumption.child.is_zero() && self.behavior == ScrollBarBehavior::AutoHide {
                    self.scrollbar_controller.with_mut(|state| {
                        state.scroll_activity = state.scroll_activity.wrapping_add(1);
                        state.should_be_visible = true;
                    });
                }
            },
        )
        .await;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TouchAxisLock {
    Horizontal,
    Vertical,
}

struct ScrollableViewportPointerModifierNode {
    controller: State<ScrollableController>,
    vertical: bool,
    horizontal: bool,
    scrollbar_behavior: ScrollBarBehavior,
    scrollbar_state_v: ScrollBarController,
    scrollbar_state_h: ScrollBarController,
    pointer: std::cell::Cell<Option<tessera_ui::PointerId>>,
    caught_fling_pointer: std::cell::Cell<Option<tessera_ui::PointerId>>,
    touch_axis_lock: std::cell::Cell<Option<TouchAxisLock>>,
    touch_axis_accum: std::cell::Cell<(f32, f32)>,
    inertia_active: std::cell::Cell<bool>,
    nested_scroll_connection: Option<NestedScrollConnection>,
}

struct ScrollableViewportInputArgs {
    base: Modifier,
    controller: State<ScrollableController>,
    vertical: bool,
    horizontal: bool,
    scrollbar_behavior: ScrollBarBehavior,
    scrollbar_state_v: ScrollBarController,
    scrollbar_state_h: ScrollBarController,
    nested_scroll_connection: Option<NestedScrollConnection>,
}

fn apply_scrollable_viewport_input_modifier(args: ScrollableViewportInputArgs) -> Modifier {
    let ScrollableViewportInputArgs {
        base,
        controller,
        vertical,
        horizontal,
        scrollbar_behavior,
        scrollbar_state_v,
        scrollbar_state_h,
        nested_scroll_connection,
    } = args;
    let key = (
        controller,
        vertical,
        horizontal,
        scrollbar_behavior.clone(),
        nested_scroll_connection.clone(),
    );
    let input = std::rc::Rc::new(ScrollableViewportPointerModifierNode {
        controller,
        vertical,
        horizontal,
        scrollbar_behavior,
        scrollbar_state_v,
        scrollbar_state_h,
        pointer: std::cell::Cell::new(None),
        caught_fling_pointer: std::cell::Cell::new(None),
        touch_axis_lock: std::cell::Cell::new(None),
        touch_axis_accum: std::cell::Cell::new((0.0, 0.0)),
        inertia_active: std::cell::Cell::new(false),
        nested_scroll_connection,
    });
    let initial_catcher = input.clone();
    let lifecycle = input.clone();
    base.pointer_input(key.clone(), move |mut scope| {
        let input = initial_catcher.clone();
        async move {
            loop {
                let mut event = scope.await_pointer_event(PointerEventPass::Initial).await;
                if event.is_cancelled() {
                    return;
                }
                if event.changes.is_empty() {
                    continue;
                }
                input.handle_initial_pass(
                    &mut event.changes,
                    event.cursor_position,
                    ComputedData {
                        width: event.size.width,
                        height: event.size.height,
                    },
                    event.local_to_window,
                );
            }
        }
    })
    .pointer_input(key.clone(), move |mut scope| {
        let input = lifecycle.clone();
        async move {
            loop {
                let event = scope.await_pointer_event(PointerEventPass::Main).await;
                if event.is_cancelled() {
                    return;
                }
                if event.changes.is_empty() && !input.inertia_active.get() {
                    continue;
                }
                let mut changes: Vec<_> = event
                    .changes
                    .iter()
                    .filter(|change| {
                        !matches!(change.content, tessera_ui::CursorEventContent::Scroll(_))
                    })
                    .cloned()
                    .collect();
                input.handle_changes(
                    event.pass,
                    &mut changes,
                    event.cursor_position,
                    ComputedData {
                        width: event.size.width,
                        height: event.size.height,
                    },
                    event.local_to_window,
                );
            }
        }
    })
    .pointer_input(key, move |mut scope| {
        let input = input.clone();
        async move {
            loop {
                let event = scope.await_pointer_event(PointerEventPass::Main).await;
                if event.is_cancelled() {
                    return;
                }
                let viewport = ComputedData {
                    width: event.size.width,
                    height: event.size.height,
                };
                let mut pending_overscroll_pointers: Vec<tessera_ui::PointerId> = Vec::new();
                for mut change in event.changes.iter().cloned() {
                    if change.is_consumed() {
                        continue;
                    }
                    if let tessera_ui::CursorEventContent::Scroll(scroll) = change.content.clone() {
                        let touch_source = scroll.source == ScrollEventSource::Touch;
                        change.content = tessera_ui::CursorEventContent::Scroll(scroll);
                        input.handle_changes(
                            event.pass,
                            std::slice::from_mut(&mut change),
                            event.cursor_position,
                            viewport,
                            event.local_to_window,
                        );
                        if let tessera_ui::CursorEventContent::Scroll(ref remainder) =
                            change.content
                        {
                            let exhausted = remainder.delta_x.abs() < f32::EPSILON
                                && remainder.delta_y.abs() < f32::EPSILON;
                            if touch_source
                                && input.pointer.get() == Some(change.pointer_id)
                                && ((input.horizontal && remainder.delta_x.abs() > 0.01)
                                    || (input.vertical && remainder.delta_y.abs() > 0.01))
                            {
                                pending_overscroll_pointers.push(change.pointer_id);
                            }
                            event.set_scroll_remainder(change.pointer_id, remainder.clone());
                            if exhausted {
                                change.consume();
                            }
                        }
                    }
                }
                if !pending_overscroll_pointers.is_empty() {
                    let final_event = scope.await_pointer_event(PointerEventPass::Final).await;
                    if final_event.is_cancelled() {
                        return;
                    }
                    input.handle_final_overscroll(
                        &pending_overscroll_pointers,
                        &final_event.changes,
                        viewport,
                    );
                }
            }
        }
    })
}

impl ScrollableViewportPointerModifierNode {
    fn bump_autohide_scrollbars(&self, child_consumed: ScrollDelta) {
        if !matches!(self.scrollbar_behavior, ScrollBarBehavior::AutoHide)
            || child_consumed.is_zero()
        {
            return;
        }
        if self.vertical && child_consumed.y.abs() > f32::EPSILON {
            self.scrollbar_state_v.with_mut(|scrollbar_controller| {
                scrollbar_controller.scroll_activity =
                    scrollbar_controller.scroll_activity.wrapping_add(1);
                scrollbar_controller.should_be_visible = true;
            });
        }
        if self.horizontal && child_consumed.x.abs() > f32::EPSILON {
            self.scrollbar_state_h.with_mut(|scrollbar_controller| {
                scrollbar_controller.scroll_activity =
                    scrollbar_controller.scroll_activity.wrapping_add(1);
                scrollbar_controller.should_be_visible = true;
            });
        }
    }

    fn reset_pointer_gesture_state(&self) {
        self.pointer.set(None);
        self.caught_fling_pointer.set(None);
        self.touch_axis_lock.set(None);
        self.touch_axis_accum.set((0.0, 0.0));
    }

    fn handle_initial_pass(
        &self,
        changes: &mut [tessera_ui::PointerChange],
        cursor_position_rel: Option<PxPosition>,
        computed_data: ComputedData,
        transform: tessera_ui::LocalToWindow,
    ) {
        let is_cursor_in_component = cursor_position_rel
            .map(|pos| is_position_inside_bounds(computed_data, pos))
            .unwrap_or(false);
        for change in changes {
            if is_cursor_in_component
                && self.pointer.get().is_none()
                && !change.is_consumed()
                && matches!(
                    change.content,
                    tessera_ui::CursorEventContent::Pressed(tessera_ui::PressKeyEventType::Left)
                )
            {
                let catchable_fling = self
                    .controller
                    .with(|c| c.is_catchable_fling(transform.scale()));
                self.pointer.set(Some(change.pointer_id));
                self.caught_fling_pointer
                    .set(catchable_fling.then_some(change.pointer_id));
                self.touch_axis_lock.set(None);
                self.touch_axis_accum.set((0.0, 0.0));
                self.inertia_active.set(false);
                self.controller
                    .with_mut(|c| c.begin_touch_press(change.timestamp));
                if catchable_fling {
                    // Intercept the press so braking a flying list never triggers an accidental
                    // child click or focus steal underneath the finger.
                    change.consume();
                }
                continue;
            }

            if self.caught_fling_pointer.get() == Some(change.pointer_id) {
                match change.content {
                    tessera_ui::CursorEventContent::Released(
                        tessera_ui::PressKeyEventType::Left,
                    ) => {
                        self.caught_fling_pointer.set(None);
                        if change.gesture_state == GestureState::TapCandidate {
                            self.reset_pointer_gesture_state();
                            self.controller.with_mut(|c| {
                                c.velocity_tracker = None;
                                c.flywheel_residual = None;
                                c.release_overscroll_drag();
                            });
                            change.consume();
                        }
                    }
                    tessera_ui::CursorEventContent::Cancelled(_) => {
                        self.reset_pointer_gesture_state();
                        self.inertia_active.set(false);
                        self.controller.with_mut(|c| {
                            c.velocity_tracker = None;
                            c.flywheel_residual = None;
                            c.cancel_inertia();
                            c.release_overscroll_drag();
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    fn handle_final_overscroll(
        &self,
        pointers: &[tessera_ui::PointerId],
        final_changes: &[tessera_ui::PointerChange],
        viewport: ComputedData,
    ) {
        for change in final_changes {
            if change.is_consumed() || !pointers.contains(&change.pointer_id) {
                continue;
            }
            if let tessera_ui::CursorEventContent::Scroll(mut scroll) = change.content.clone()
                && scroll.source == ScrollEventSource::Touch
            {
                scroll.normalize_to_pixels();
                self.controller.with_mut(|c| {
                    c.pull_overscroll(
                        scroll.delta_x,
                        scroll.delta_y,
                        viewport,
                        self.vertical,
                        self.horizontal,
                    );
                });
            }
        }
    }

    fn advance_inertia(
        &self,
        now: Instant,
        viewport: &ComputedData,
        transform: tessera_ui::LocalToWindow,
    ) {
        let connection = self
            .nested_scroll_connection
            .as_ref()
            .map(|connection| connection.in_space(transform));
        let step = self.controller.with_mut(|controller| {
            let mut inertia = controller.active_inertia.take()?;
            let last = controller.inertia_last_tick.replace(now).unwrap_or(now);
            let displacement = inertia.advance(now.saturating_duration_since(last));
            Some((inertia, ScrollDelta::new(displacement.x, displacement.y)))
        });
        let Some((mut inertia, displacement)) = step else {
            return;
        };
        let pre = connection
            .as_ref()
            .map(|connection| connection.pre_scroll(displacement, ScrollEventSource::Touch))
            .unwrap_or(ScrollDelta::ZERO);
        let child = self.controller.with_mut(|controller| {
            controller.apply_input_delta(
                displacement - pre,
                ScrollEventSource::Touch,
                false,
                viewport,
                self.vertical,
                self.horizontal,
            )
        });
        self.bump_autohide_scrollbars(child);
        let available = displacement - pre - child;
        let post = connection
            .as_ref()
            .map(|connection| connection.post_scroll(child, available, ScrollEventSource::Touch))
            .unwrap_or(ScrollDelta::ZERO);
        let remaining = available - post;
        // Subtracting large scroll coordinates loses fractional precision;
        // that rounding residue does not indicate a scroll boundary.
        let target = self
            .controller
            .with(|controller| controller.target_position_f32);
        let tolerance_x = (target.0.abs() * f32::EPSILON * 2.0).max(0.001);
        let tolerance_y = (target.1.abs() * f32::EPSILON * 2.0).max(0.001);
        let mut velocity = ScrollVelocity::ZERO;
        if remaining.x.abs() > tolerance_x {
            velocity.x = inertia.velocity_x;
            inertia.stop_x();
        }
        if remaining.y.abs() > tolerance_y {
            velocity.y = inertia.velocity_y;
            inertia.stop_y();
        }
        let stop_speed = self.controller.with(|c| c.density as f32) / transform.scale().max(1e-4)
            * SCROLL_INERTIA_MIN_VELOCITY_DP;
        let active = !inertia.is_finished()
            && (inertia.velocity_x.abs() >= stop_speed || inertia.velocity_y.abs() >= stop_speed);
        self.inertia_active.set(active);
        self.controller.with_mut(|controller| {
            if active {
                controller.active_inertia = Some(inertia);
                controller.inertia_last_tick = Some(now);
            }
        });
        if !active {
            let post_consumed = connection
                .as_ref()
                .map(|connection| connection.post_fling(velocity))
                .unwrap_or(ScrollVelocity::ZERO);
            let unabsorbed = velocity - post_consumed;
            if !unabsorbed.is_zero() {
                self.controller.with_mut(|controller| {
                    controller.absorb_overscroll_velocity(
                        unabsorbed,
                        *viewport,
                        self.vertical,
                        self.horizontal,
                    );
                });
            }
        }
    }

    fn resolve_single_axis_touch_lock(&self, dx: f32, dy: f32) -> Option<TouchAxisLock> {
        if self.vertical == self.horizontal {
            return None;
        }
        if let Some(existing) = self.touch_axis_lock.get() {
            return Some(existing);
        }
        let (acc_x, acc_y) = self.touch_axis_accum.get();
        let next_x = acc_x + dx;
        let next_y = acc_y + dy;
        self.touch_axis_accum.set((next_x, next_y));
        let ax = next_x.abs();
        let ay = next_y.abs();
        if ax < 0.5 && ay < 0.5 {
            return None;
        }
        let lock = if ax > ay * TOUCH_AXIS_LOCK_RATIO {
            Some(TouchAxisLock::Horizontal)
        } else if ay > ax * TOUCH_AXIS_LOCK_RATIO {
            Some(TouchAxisLock::Vertical)
        } else if ax.hypot(ay) >= 4.0 {
            Some(if ax >= ay {
                TouchAxisLock::Horizontal
            } else {
                TouchAxisLock::Vertical
            })
        } else {
            None
        };
        if let Some(locked) = lock {
            self.touch_axis_lock.set(Some(locked));
        }
        lock
    }

    fn handle_changes(
        &self,
        pass: tessera_ui::PointerEventPass,
        changes: &mut [tessera_ui::PointerChange],
        cursor_position_rel: Option<PxPosition>,
        computed_data: ComputedData,
        transform: tessera_ui::LocalToWindow,
    ) {
        if pass != tessera_ui::PointerEventPass::Main {
            return;
        }
        if changes.is_empty() && !self.inertia_active.get() {
            return;
        }
        // Inertia advances with the latest pointer sample or, between samples,
        // with the latest frame observed by the scroll animation task.
        let now = changes
            .iter()
            .map(|change| change.timestamp)
            .max()
            .max(self.controller.with(|c| c.last_frame));
        let connection = self
            .nested_scroll_connection
            .as_ref()
            .map(|connection| connection.in_space(transform));
        let is_cursor_in_component = cursor_position_rel
            .map(|pos| is_position_inside_bounds(computed_data, pos))
            .unwrap_or(false);
        let mut started_inertia_this_call = false;
        for change in changes {
            let changes = std::slice::from_mut(change);
            let is_touch_scroll = matches!(
                changes[0].content,
                tessera_ui::CursorEventContent::Scroll(ref scroll)
                    if scroll.source == ScrollEventSource::Touch
            );
            let pressed = is_cursor_in_component
                && self.pointer.get().is_none()
                && matches!(
                    changes[0].content,
                    tessera_ui::CursorEventContent::Pressed(tessera_ui::PressKeyEventType::Left)
                );
            if pressed {
                self.pointer.set(Some(changes[0].pointer_id));
                self.caught_fling_pointer.set(None);
                self.touch_axis_lock.set(None);
                self.touch_axis_accum.set((0.0, 0.0));
                self.inertia_active.set(false);
                self.controller
                    .with_mut(|c| c.begin_touch_press(changes[0].timestamp));
            }

            if is_touch_scroll && self.pointer.get().is_none() {
                self.pointer.set(Some(changes[0].pointer_id));
                self.touch_axis_lock.set(None);
                self.touch_axis_accum.set((0.0, 0.0));
                self.controller
                    .with_mut(|c| c.begin_touch_press(changes[0].timestamp));
            }

            let pointer_matches_touch =
                !is_touch_scroll || self.pointer.get() == Some(changes[0].pointer_id);
            let should_handle_scroll = pointer_matches_touch
                && (is_cursor_in_component
                    || (is_touch_scroll && self.pointer.get() == Some(changes[0].pointer_id)));

            // Release is intentionally handled after all scroll samples in this
            // frame.
            if should_handle_scroll {
                let discrete = changes[0].is_discrete_scroll();
                let timestamp = changes[0].timestamp;
                if !changes[0].is_consumed()
                    && let tessera_ui::CursorEventContent::Scroll(scroll_event) =
                        &mut changes[0].content
                {
                    scroll_event.normalize_to_pixels();
                    let mut skip_for_cross_axis = false;
                    let mut suppress_cross_axis = false;
                    if scroll_event.source == ScrollEventSource::Touch
                        && self.vertical != self.horizontal
                    {
                        match self.resolve_single_axis_touch_lock(
                            scroll_event.delta_x,
                            scroll_event.delta_y,
                        ) {
                            Some(TouchAxisLock::Horizontal) => {
                                if self.horizontal {
                                    scroll_event.delta_y = 0.0;
                                    suppress_cross_axis = true;
                                } else {
                                    skip_for_cross_axis = true;
                                }
                            }
                            Some(TouchAxisLock::Vertical) => {
                                if self.vertical {
                                    scroll_event.delta_x = 0.0;
                                    suppress_cross_axis = true;
                                } else {
                                    skip_for_cross_axis = true;
                                }
                            }
                            None => {}
                        }
                    }

                    if !skip_for_cross_axis {
                        let unwound = if scroll_event.source == ScrollEventSource::Touch {
                            let (unwound, after_unwind) = self.controller.with_mut(|c| {
                                c.unwind_overscroll(ScrollDelta::new(
                                    scroll_event.delta_x,
                                    scroll_event.delta_y,
                                ))
                            });
                            scroll_event.delta_x = after_unwind.x;
                            scroll_event.delta_y = after_unwind.y;
                            unwound
                        } else {
                            ScrollDelta::ZERO
                        };

                        let consumption = ScrollInputTarget {
                            controller: self.controller,
                            vertical: self.vertical,
                            horizontal: self.horizontal,
                            viewport: computed_data,
                            connection: self.nested_scroll_connection.as_ref(),
                            transform,
                        }
                        .apply(scroll_event, discrete);
                        if suppress_cross_axis {
                            if self.horizontal {
                                scroll_event.delta_y = 0.0;
                            } else if self.vertical {
                                scroll_event.delta_x = 0.0;
                            }
                        }
                        let child_consumed = consumption.child;
                        let gesture_consumed = consumption.gesture + unwound;
                        if scroll_event.source == ScrollEventSource::Touch
                            && !gesture_consumed.is_zero()
                        {
                            self.controller.with_mut(|c| {
                                let window = transform.map_vector(PxPosition::from_f32_xy(
                                    gesture_consumed.x,
                                    gesture_consumed.y,
                                ));
                                c.push_touch_delta(timestamp, window.x, window.y);
                            });
                        }
                        self.bump_autohide_scrollbars(child_consumed);
                    }
                }

                let target = self.controller.with(|c| c.target_position());
                let child_size = self.controller.with(|c| c.child_size());
                let constrained_position = constrain_position(
                    target,
                    &child_size,
                    &computed_data,
                    self.vertical,
                    self.horizontal,
                );
                if target != constrained_position {
                    self.controller
                        .with_mut(|c| c.set_target_position(constrained_position));
                }
            }
            // A captured gesture can end outside the viewport. Resolve only
            // after the last scroll sample, independently of the
            // current hit-test result.
            let cancelled = changes.iter().any(|change| {
                self.pointer.get() == Some(change.pointer_id)
                    && matches!(change.content, tessera_ui::CursorEventContent::Cancelled(_))
            });
            if cancelled {
                self.reset_pointer_gesture_state();
                self.inertia_active.set(false);
                self.controller.with_mut(|c| {
                    c.velocity_tracker = None;
                    c.flywheel_residual = None;
                    c.cancel_inertia();
                    c.release_overscroll_drag();
                });
                if let Some(connection) = &connection {
                    connection.post_fling(ScrollVelocity::ZERO);
                }
            } else if let Some(release_timestamp) = changes.iter().find_map(|change| {
                (self.pointer.get() == Some(change.pointer_id)
                    && matches!(
                        change.content,
                        tessera_ui::CursorEventContent::Released(
                            tessera_ui::PressKeyEventType::Left
                        )
                    ))
                .then_some(change.timestamp)
            }) {
                let axis_lock = self.touch_axis_lock.get();
                self.reset_pointer_gesture_state();
                let available_velocity = self.controller.with_mut(|c| {
                    c.release_overscroll_drag();
                    let raw_win = c.resolve_touch_velocity(release_timestamp);
                    let local =
                        transform.inverse_vector(PxPosition::from_f32_xy(raw_win.x, raw_win.y));
                    let mut local_vel = ScrollVelocity::new(
                        if self.horizontal
                            && (self.vertical || axis_lock != Some(TouchAxisLock::Vertical))
                        {
                            local.x
                        } else {
                            0.0
                        },
                        if self.vertical
                            && (self.horizontal || axis_lock != Some(TouchAxisLock::Horizontal))
                        {
                            local.y
                        } else {
                            0.0
                        },
                    );
                    if !self.horizontal {
                        local_vel.x = 0.0;
                    }
                    if !self.vertical {
                        local_vel.y = 0.0;
                    }
                    c.apply_flywheel_boost(release_timestamp, local_vel, transform.scale())
                });
                let consumed_velocity = connection
                    .as_ref()
                    .map(|connection| connection.pre_fling(available_velocity))
                    .unwrap_or(ScrollVelocity::ZERO);
                let start_time = now.unwrap_or(release_timestamp);
                let inertia_started = self.controller.with_mut(|c| {
                    c.start_inertia(start_time, available_velocity - consumed_velocity);
                    c.active_inertia.is_some()
                });
                started_inertia_this_call = inertia_started;
                self.inertia_active.set(inertia_started);
                if !inertia_started && let Some(connection) = &connection {
                    connection.post_fling(ScrollVelocity::ZERO);
                }
            }
        }
        if !started_inertia_this_call
            && let Some(now) = now
            && self.controller.with(|c| c.active_inertia.is_some())
        {
            self.advance_inertia(now, &computed_data, transform);
        }
    }
}

#[tessera]
fn scrollable_viewport(
    vertical: Option<bool>,
    horizontal: Option<bool>,
    scroll_smoothing: Option<f32>,
    apply_child_offset: Option<bool>,
    scrollbar_behavior: Option<ScrollBarBehavior>,
    controller: Option<State<ScrollableController>>,
    scrollbar_state_v: Option<ScrollBarController>,
    scrollbar_state_h: Option<ScrollBarController>,
    child: Option<RenderSlot>,
) {
    let vertical = vertical.unwrap_or(false);
    let horizontal = horizontal.unwrap_or(false);
    let scroll_smoothing = scroll_smoothing.unwrap_or(DEFAULT_SCROLL_SMOOTHING);
    let apply_child_offset = apply_child_offset.unwrap_or(true);
    let scrollbar_behavior = scrollbar_behavior.unwrap_or_default();
    let controller = controller.expect("scrollable_viewport requires controller");
    let anim_signal = remember(|| 0_u64);
    let sb_v_signal = remember(|| 0_u64);
    let sb_h_signal = remember(|| 0_u64);
    let stretch_signal = remember(|| 0_u64);
    let signals = ScrollableSignals {
        animation: anim_signal,
        scrollbar_v: sb_v_signal,
        scrollbar_h: sb_h_signal,
        stretch: stretch_signal,
    };
    if controller.with_untracked(|c| c.signals != Some(signals)) {
        controller.with_mut(|c| {
            c.signals = Some(signals);
        });
    }
    let _ = stretch_signal.get();
    let (stretch_x, stretch_y) =
        controller.with_untracked(ScrollableController::normalized_overscroll_stretch);
    let scrollbar_state_v =
        scrollbar_state_v.unwrap_or_else(|| ScrollBarController::viewport(controller, true));
    let scrollbar_state_h =
        scrollbar_state_h.unwrap_or_else(|| ScrollBarController::viewport(controller, false));
    let child = child.unwrap_or_else(RenderSlot::empty);
    let nested_scroll_connection = NestedScrollConnection::nearest();
    let modifier = apply_scrollable_viewport_input_modifier(ScrollableViewportInputArgs {
        base: Modifier::new(),
        controller,
        vertical,
        horizontal,
        scrollbar_behavior: scrollbar_behavior.clone(),
        scrollbar_state_v,
        scrollbar_state_h,
        nested_scroll_connection,
    });
    let modifier = modifier.on_layout_coordinates(move |coordinates: LayoutCoordinates| {
        let scale = coordinates.local_to_window.scale();
        if controller.with(|controller| (controller.viewport_scale, controller.viewport_axes))
            != (scale, Some((vertical, horizontal)))
        {
            controller.with_mut(|controller| {
                controller.viewport_scale = scale;
                controller.viewport_axes = Some((vertical, horizontal));
            });
        }
    });
    let modifier = if vertical || horizontal {
        apply_scrollable_focus_reveal_modifier(modifier, controller, vertical, horizontal)
    } else {
        modifier
    };
    let modifier = if stretch_x.abs() > 1e-4 || stretch_y.abs() > 1e-4 {
        modifier.push_draw(OverscrollStretchDrawModifier {
            stretch_x,
            stretch_y,
        })
    } else {
        modifier
    };
    let modifier = modifier
        .clip_to_bounds()
        .push_layout(ScrollLayoutModifierNode {
            controller,
            vertical,
            horizontal,
            apply_child_offset,
        });
    layout(Stack).modifier(modifier).child(move || {
        scrollable_animation_driver(controller, scroll_smoothing);
        child.render();
    });
}

#[tessera]
fn scrollable_animation_driver(controller: State<ScrollableController>, scroll_smoothing: f32) {
    let signal =
        controller.with_untracked(|c| c.signals.map(|s| s.animation).filter(State::is_alive));
    let pending = if let Some(signal) = signal {
        let _ = signal.get();
        let density = tessera_ui::dp::scale_factor();
        if controller.with_untracked(|c| c.density != density) {
            controller.with_mut(|c| {
                c.update_density(density);
            });
        }
        controller.with_untracked(|c| c.has_pending_animation_frame())
    } else {
        synchronize_scroll_density(controller);
        controller.with(|c| c.has_pending_animation_frame())
    };
    if pending {
        launch_once(run_frames(controller, move |c, now| {
            c.update_scroll_position(now, scroll_smoothing);
            let still_pending = c.has_pending_animation_frame();
            if !still_pending && let Some(signals) = c.signals {
                bump_signal(signals.animation);
            }
            still_pending
        }));
    }
}

fn apply_scrollable_focus_reveal_modifier(
    base: Modifier,
    controller: State<ScrollableController>,
    vertical: bool,
    horizontal: bool,
) -> Modifier {
    base.focus_reveal_handler(move |request: FocusRevealRequest| {
        let target = request.local_target_bounds();
        let viewport = request.local_viewport_bounds();
        let (current_position, child_size, visible_size) =
            controller.with(|c| (c.child_position(), c.child_size(), c.visible_size()));
        let mut desired_position = current_position;

        if horizontal {
            desired_position.x = reveal_axis_position(
                current_position.x,
                target.x,
                target.x + target.width,
                viewport.x,
                viewport.x + viewport.width,
            );
        }

        if vertical {
            desired_position.y = reveal_axis_position(
                current_position.y,
                target.y,
                target.y + target.height,
                viewport.y,
                viewport.y + viewport.height,
            );
        }

        let constrained_position = constrain_position(
            desired_position,
            &child_size,
            &visible_size,
            vertical,
            horizontal,
        );
        if constrained_position == current_position {
            return false;
        }

        controller.with_mut(|c| c.set_scroll_position(constrained_position));
        true
    })
}

fn reveal_axis_position(
    current: f32,
    target_start: f32,
    target_end: f32,
    viewport_start: f32,
    viewport_end: f32,
) -> f32 {
    if target_start < viewport_start {
        current + (viewport_start - target_start)
    } else if target_end > viewport_end {
        current - (target_end - viewport_end)
    } else {
        current
    }
}

fn constrain_axis(pos: f32, child_len: Px, container_len: Px) -> f32 {
    let child_len = child_len.0 as f32;
    let container_len = container_len.0 as f32;
    if child_len <= container_len {
        return 0.0;
    }

    if pos > 0.0 {
        0.0
    } else if pos + child_len < container_len {
        container_len - child_len
    } else {
        pos
    }
}

fn constrain_position(
    position: PxPosition,
    child_size: &ComputedData,
    container_size: &ComputedData,
    vertical_scrollable: bool,
    horizontal_scrollable: bool,
) -> PxPosition {
    let x = if horizontal_scrollable {
        constrain_axis(position.x, child_size.width, container_size.width)
    } else {
        0.0
    };

    let y = if vertical_scrollable {
        constrain_axis(position.y, child_size.height, container_size.height)
    } else {
        0.0
    };

    PxPosition::from_f32_xy(x, y)
}

#[cfg(test)]
mod scroll_tests {
    use super::*;
    use crate::animation::test_instant;
    fn controller() -> ScrollableController {
        let mut controller = ScrollableController::new();
        controller.child_size = ComputedData {
            width: Px(100),
            height: Px(2000),
        };
        controller.visible_size = ComputedData {
            width: Px(100),
            height: Px(100),
        };
        controller
    }
    #[test]
    fn extent_reconciliation_preserves_valid_interpolation_and_inertia() {
        let mut scroll = controller();
        scroll.set_scroll_position(PxPosition::from_f32_xy(0.0, -200.5));
        scroll.animation_position.1 = -200.500_000_001;
        scroll.set_target_position(PxPosition::from_f32_xy(0.0, -300.75));
        let now = test_instant(0);
        scroll.start_inertia(now, ScrollVelocity::new(0.0, -120.5));
        scroll.last_frame = Some(test_instant(16_000_000));
        let animation = scroll.animation_position;
        let inertia = scroll.active_inertia;
        let viewport = scroll.visible_size;
        scroll.reconcile_layout_extents(
            ComputedData {
                width: Px(100),
                height: Px(1800),
            },
            viewport,
            true,
            false,
        );
        assert_eq!(scroll.animation_position, animation);
        assert_eq!(scroll.child_position().y, -200.5);
        assert_eq!(scroll.target_position().y, -300.75);
        assert_eq!(scroll.active_inertia, inertia);
        assert_eq!(scroll.inertia_last_tick, Some(now));
        assert_eq!(scroll.last_frame, Some(test_instant(16_000_000)));
        assert!(scroll.has_pending_animation_frame());
    }

    #[test]
    fn override_extent_reconciliation_clamps_disabled_axis_and_preserves_boundary_velocity() {
        let mut scroll = controller();
        scroll.set_scroll_position(PxPosition::from_f32_xy(-12.25, -1500.5));
        scroll.set_target_position(PxPosition::from_f32_xy(-30.75, -1900.25));
        let now = test_instant(0);
        scroll.start_inertia(now, ScrollVelocity::new(-40.0, -120.5));
        scroll.override_child_size(ComputedData {
            width: Px(100),
            height: Px(800),
        });
        let (child, viewport) = (scroll.child_size, scroll.visible_size);
        assert!(
            scroll.needs_layout_reconciliation(child, viewport, true, false),
            "An already-published virtual extent must still invalidate out-of-range offsets"
        );
        scroll.reconcile_layout_extents(child, viewport, true, false);
        assert_eq!(
            scroll.child_position(),
            PxPosition::from_f32_xy(0.0, -700.0)
        );
        assert_eq!(
            scroll.target_position(),
            PxPosition::from_f32_xy(0.0, -700.0)
        );
        assert_eq!(scroll.animation_position, (0.0, -700.0));
        let inertia = scroll
            .active_inertia
            .expect("Boundary velocity remains available for nested dispatch");
        assert_eq!((inertia.position_x, inertia.position_y), (0.0, -700.0));
        assert_eq!((inertia.velocity_x, inertia.velocity_y), (-40.0, -120.5));
        assert_eq!(scroll.inertia_last_tick, Some(now));
        assert!(!scroll.needs_layout_reconciliation(child, viewport, true, false));
    }

    #[test]
    fn pixel_input_accumulates_subpixels_without_smoothing() {
        let mut controller = controller();
        let viewport = controller.visible_size;
        for _ in 0..20 {
            controller.apply_input_delta(
                ScrollDelta::new(0.0, -0.1),
                ScrollEventSource::Wheel,
                false,
                &viewport,
                true,
                false,
            );
        }
        assert!((controller.child_position_f32.1 + 2.0).abs() < 0.0001);
        assert!(!controller.has_pending_animation_frame());
    }
    #[test]
    fn smoothing_does_not_snap_when_one_frame_rounds_to_same_pixel() {
        let mut controller = controller();
        controller.set_target_position(PxPosition::new(Px(0), Px(-100)));
        controller.last_frame = Some(test_instant(0));
        controller.update_scroll_position(test_instant(1_000_000), 0.99);
        assert!(controller.child_position_f32.1 > -1.0);
        assert!(controller.has_pending_animation_frame());
        for frame in 1..2000 {
            controller.update_scroll_position(test_instant(frame * 16_666_667), 0.99);
        }
        assert!(!controller.has_pending_animation_frame());
        assert_eq!(controller.child_position.y, -100.0);
    }

    #[test]
    fn translating_layout_origin_preserves_smoothing_and_idle_state() {
        let mut original = controller();
        original.set_scroll_position(PxPosition::from_f32_xy(-100.25, -200.5));
        original.set_target_position(PxPosition::from_f32_xy(-300.25, -500.5));
        original.update_scroll_position(test_instant(16_666_667), 0.75);
        let mut translated = original.clone();
        let delta = PxPosition::new(Px(-80), Px(-120));
        translated.translate_scroll_position(delta);
        for frame in 2..100 {
            original.update_scroll_position(test_instant(frame * 16_666_667), 0.75);
            translated.update_scroll_position(test_instant(frame * 16_666_667), 0.75);
            let expected = original.child_position() + delta;
            let actual = translated.child_position();
            assert!((actual.x - expected.x).abs() < 0.0001);
            assert!((actual.y - expected.y).abs() < 0.0001);
            assert_eq!(
                translated.has_pending_animation_frame(),
                original.has_pending_animation_frame()
            );
        }
        assert_eq!(
            translated.child_position(),
            PxPosition::from_f32_xy(-380.25, -620.5)
        );
        translated.translate_scroll_position(PxPosition::new(Px(80), Px(120)));
        assert_eq!(translated.child_position(), original.child_position());
        assert!(!translated.has_pending_animation_frame());
    }

    #[test]
    fn density_changes_scale_animation_distance_and_inertial_motion() {
        let mut original = controller();
        original.set_scroll_position(PxPosition::from_f32_xy(-100.25, -200.5));
        original.set_target_position(PxPosition::from_f32_xy(-300.25, -500.5));
        original.update_scroll_position(test_instant(16_666_667), 0.75);
        let now = test_instant(0);
        original.start_inertia(now, ScrollVelocity::new(120.0, -240.0));
        let mut scaled = original.clone();
        scaled.update_density(original.density * 1.5);
        assert_eq!(scaled.last_frame, original.last_frame);
        assert_eq!(scaled.inertia_last_tick, Some(now));
        assert_eq!(
            scaled.target_position(),
            PxPosition::from_f32_xy(-450.375, -750.75)
        );
        let remaining = original.target_position().y - original.child_position().y;
        let scaled_remaining = scaled.target_position().y - scaled.child_position().y;
        assert!((scaled_remaining - remaining * 1.5).abs() < 0.0001);
        let mut original_motion = original.active_inertia.expect("active inertia");
        let motion = scaled.active_inertia.as_mut().expect("scaled inertia");
        assert_eq!(motion.velocity_x, 180.0);
        assert_eq!(motion.velocity_y, -360.0);
        let before = original_motion.advance(Duration::from_millis(32));
        let after = motion.advance(Duration::from_millis(32));
        assert!((after.x - before.x * 1.5).abs() < 0.0001);
        assert!((after.y - before.y * 1.5).abs() < 0.0001);
        scaled.update_density(original.density);
        assert_eq!(scaled.child_position(), original.child_position());
        assert_eq!(scaled.target_position(), original.target_position());
        assert!(scaled.has_pending_animation_frame());
    }

    #[test]
    fn large_virtual_offsets_reach_the_target_and_stop_the_animation_clock() {
        for smoothing in [0.75, 0.99] {
            let mut controller = controller();
            controller.set_scroll_position(PxPosition::from_f32_xy(-765_072.0, -1_250_500.0));
            let target = PxPosition::from_f32_xy(-765_576.0, -1_251_004.0);
            controller.set_target_position(target);
            for frame in 1..2000 {
                controller.update_scroll_position(test_instant(frame * 16_666_667), smoothing);
            }
            assert_eq!(controller.child_position(), target);
            assert!(!controller.has_pending_animation_frame());
        }
    }

    #[test]
    fn overridden_child_extent_allows_scrolling_past_measured_child() {
        let mut controller = controller();
        controller.child_size.height = controller.visible_size.height;
        controller.override_child_size(ComputedData {
            width: controller.child_size.width,
            height: Px(2000),
        });
        let viewport = controller.visible_size;
        controller.apply_input_delta(
            ScrollDelta::new(0.0, -300.0),
            ScrollEventSource::Wheel,
            true,
            &viewport,
            true,
            false,
        );
        assert!(controller.target_position.y < 0.0);
    }
    #[test]
    fn touch_and_programmatic_position_interrupt_inertia() {
        let mut controller = controller();
        let viewport = controller.visible_size;
        let now = test_instant(0);
        controller.start_inertia(now, ScrollVelocity::new(0.0, -1000.0));
        controller.apply_input_delta(
            ScrollDelta::new(0.0, -2.0),
            ScrollEventSource::Touch,
            false,
            &viewport,
            true,
            false,
        );
        assert!(controller.active_inertia.is_none());
        controller.start_inertia(now, ScrollVelocity::new(0.0, -1000.0));
        controller.set_scroll_position(PxPosition::ZERO);
        assert!(!controller.has_pending_animation_frame());
    }
    #[test]
    fn holding_still_does_not_start_inertia_and_release_has_no_velocity() {
        let mut controller = controller();
        let now = test_instant(0);
        controller.push_touch_delta(now, 0.0, -10.0);
        controller.push_touch_delta(now + Duration::from_millis(10), 0.0, -10.0);
        assert!(controller.active_inertia.is_none());
        assert!(
            controller
                .resolve_touch_velocity(now + Duration::from_millis(100))
                .is_zero()
        );
    }

    #[test]
    fn fling_launch_threshold_and_cap_use_the_same_logical_speed_at_each_density() {
        let start = test_instant(0);
        let sample = start + Duration::from_millis(10);
        for density in [1.0, 3.0] {
            let mut controller = controller();
            controller.update_density(density);
            controller.push_touch_delta(start, 0.0, 0.0);
            controller.push_touch_delta(sample, 0.0, -0.4 * density as f32);
            assert!(controller.resolve_touch_velocity(sample).is_zero());

            controller.push_touch_delta(start, 0.0, 0.0);
            controller.push_touch_delta(sample, 0.0, -100.0 * density as f32);
            let logical = controller.resolve_touch_velocity(sample).y / density as f32;
            assert!(
                (logical + 8000.0).abs() < 0.01,
                "Logical fling speed: {logical}"
            );
        }
    }

    #[test]
    fn line_wheel_steps_reach_the_top_from_the_bottom() {
        let mut controller = controller();
        let viewport = controller.visible_size;
        controller.set_scroll_position(PxPosition::new(Px(0), Px(-1900)));
        let mut frame = 0u64;
        let mut steps = 0;
        while controller.child_position.y != 0.0 && steps < 200 {
            controller.apply_input_delta(
                ScrollDelta::new(0.0, 40.0),
                ScrollEventSource::Wheel,
                true,
                &viewport,
                true,
                false,
            );
            steps += 1;
            for _ in 0..30 {
                frame += 1;
                controller.update_scroll_position(
                    test_instant(frame * 16_666_667),
                    DEFAULT_SCROLL_SMOOTHING,
                );
            }
        }
        assert_eq!(
            controller.child_position.y,
            0.0,
            "steps={steps} current={:?} target={:?} target_f32={:?} pending={}",
            controller.child_position,
            controller.target_position,
            controller.target_position_f32,
            controller.has_pending_animation_frame()
        );
    }

    #[test]
    fn pixel_overshoot_reaches_the_top_from_the_bottom() {
        let mut controller = controller();
        let viewport = controller.visible_size;
        controller.set_scroll_position(PxPosition::new(Px(0), Px(-1900)));
        controller.apply_input_delta(
            ScrollDelta::new(0.0, 1900.5),
            ScrollEventSource::Wheel,
            true,
            &viewport,
            true,
            false,
        );
        for frame in 1..=60u64 {
            controller
                .update_scroll_position(test_instant(frame * 16_666_667), DEFAULT_SCROLL_SMOOTHING);
        }
        assert_eq!(
            controller.child_position.y, 0.0,
            "current={:?}",
            controller.child_position
        );
        assert!(!controller.has_pending_animation_frame());
    }

    #[test]
    fn discrete_wheel_notch_eases_towards_its_target() {
        let mut controller = controller();
        let viewport = controller.visible_size;
        controller.apply_input_delta(
            ScrollDelta::new(0.0, -120.0),
            ScrollEventSource::Wheel,
            true,
            &viewport,
            true,
            false,
        );
        // A notch must not teleport: the position only moves once frames run.
        assert_eq!(controller.child_position.y, 0.0);
        assert!(controller.has_pending_animation_frame());

        let mut travelled = Vec::new();
        for frame in 1..=4u64 {
            controller
                .update_scroll_position(test_instant(frame * 16_666_667), DEFAULT_SCROLL_SMOOTHING);
            travelled.push(controller.child_position.y);
        }
        // Each frame covers less than the whole step and moves forwards.
        assert!(travelled[0] < 0.0 && travelled[0] > -120.0, "{travelled:?}");
        assert!(
            travelled.windows(2).all(|pair| pair[1] <= pair[0]),
            "scroll must stay monotonic: {travelled:?}"
        );
        assert!(
            travelled[3] < travelled[0],
            "later frames must keep easing: {travelled:?}"
        );

        for frame in 5..=60u64 {
            controller
                .update_scroll_position(test_instant(frame * 16_666_667), DEFAULT_SCROLL_SMOOTHING);
        }
        assert_eq!(controller.child_position.y, -120.0);
        assert!(!controller.has_pending_animation_frame());
    }

    #[test]
    fn continuous_trackpad_delta_keeps_tracking_directly() {
        let mut controller = controller();
        let viewport = controller.visible_size;
        controller.apply_input_delta(
            ScrollDelta::new(0.0, -80.0),
            ScrollEventSource::Wheel,
            false,
            &viewport,
            true,
            false,
        );
        assert_eq!(controller.child_position.y, -80.0);
        assert!(!controller.has_pending_animation_frame());
    }

    #[test]
    fn fresh_viewport_is_not_positioned_until_it_scrolls() {
        let controller = controller();
        assert!(!controller.is_positioned());
    }

    #[test]
    fn viewport_stays_positioned_after_scrolling_back_to_the_top() {
        let mut controller = controller();
        let viewport = controller.visible_size;
        controller.apply_input_delta(
            ScrollDelta::new(0.0, -500.0),
            ScrollEventSource::Wheel,
            true,
            &viewport,
            true,
            false,
        );
        let mut frame = 0u64;
        for _ in 0..40 {
            frame += 1;
            controller
                .update_scroll_position(test_instant(frame * 16_666_667), DEFAULT_SCROLL_SMOOTHING);
        }
        assert!(controller.is_positioned());
        assert_eq!(controller.child_position.y, -500.0);
        controller.apply_input_delta(
            ScrollDelta::new(0.0, 500.0),
            ScrollEventSource::Wheel,
            true,
            &viewport,
            true,
            false,
        );
        for _ in 0..40 {
            frame += 1;
            controller
                .update_scroll_position(test_instant(frame * 16_666_667), DEFAULT_SCROLL_SMOOTHING);
        }
        assert_eq!(controller.child_position(), PxPosition::ZERO);
        assert!(
            controller.is_positioned(),
            "a viewport at the top must not look like a fresh one"
        );
    }

    mod scroll_modifier_api {
        use crate::md3::modifier::ModifierExt as _;

        use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
        use tessera_ui::{
            Dp, Modifier, Px, PxPosition, State, layout::layout, remember, tessera, testing::UiTest,
        };

        use crate::{column::column, spacer::spacer};

        use super::ScrollableController;

        #[tessera]
        fn scroll_modifier_case(
            output: tessera_ui::testing::TestProbe<Option<State<ScrollableController>>>,
        ) {
            let controller = remember(ScrollableController::new);
            output.set(Some(controller));
            layout(tessera_ui::layout::Stack)
                .modifier(Modifier::new().vertical_scroll(controller))
                .child(move || {
                    column().children(move || {
                        spacer().modifier(Modifier::new().height(Dp(400.0)).semantics(
                            SemanticsArgs {
                                test_tag: Some("inner".to_string()),
                                ..Default::default()
                            },
                        ));
                    });
                });
        }

        #[test]
        fn cached_viewport_publishes_updated_scroll_extent() {
            let output = tessera_ui::testing::TestProbe::default();
            let mut session = UiTest::new()
                .content(|| scroll_modifier_case(output.clone()))
                .viewport(100, 100);
            session.frame();
            let controller = output.get().expect("scroll controller");
            controller.with_mut(|c| {
                c.override_child_size(tessera_ui::ComputedData {
                    width: Px(100),
                    height: Px(400),
                });
            });
            session.frames(1);
            controller.with_mut(|c| {
                c.override_child_size(tessera_ui::ComputedData {
                    width: Px(100),
                    height: Px(800),
                });
            });
            session.frames(1);
            assert_eq!(controller.with(|c| c.child_size().height), Px(800));
            controller.with_mut(|c| c.set_scroll_position(PxPosition::new(Px(0), Px(-650))));
            let snapshot = session.frames(1);
            snapshot.node("inner").y(-650);
        }

        #[test]
        fn vertical_scroll_modifier_reapplies_offset() {
            let output = tessera_ui::testing::TestProbe::default();
            let mut session = UiTest::new()
                .content(|| scroll_modifier_case(output.clone()))
                .viewport(100, 100);
            let snapshot = session.frame();
            snapshot.node("inner").y(0);

            let controller = output.get().expect("scroll controller");
            controller.with_mut(|c| {
                c.set_scroll_position(PxPosition::new(Px(0), Px(-40)));
            });

            let snapshot = session.frames(1);
            snapshot.node("inner").y(-40);
        }

        #[tessera]
        fn fling_catch_and_overscroll_case(
            ctrl_out: tessera_ui::testing::TestProbe<Option<State<ScrollableController>>>,
            clicks: tessera_ui::testing::TestProbe<Vec<usize>>,
        ) {
            let controller = remember(ScrollableController::new);
            ctrl_out.set(Some(controller));
            crate::md3::scrollable::scrollable()
                .vertical(true)
                .controller(controller)
                .scrollbar_behavior(crate::md3::scrollable::ScrollBarBehavior::Hidden)
                .child(move || {
                    let clicks = clicks.clone();
                    column().children(move || {
                        for idx in 0..80 {
                            let clicks = clicks.clone();
                            spacer().modifier(
                                Modifier::new().fill_max_width().height(Dp(60.0)).clickable(
                                    tessera_foundation::modifier::ClickableArgs {
                                        on_click: tessera_ui::Callback::new(move || {
                                            let mut list = clicks.get();
                                            list.push(idx);
                                            clicks.set(list);
                                        }),
                                        ..Default::default()
                                    },
                                ),
                            );
                        }
                    });
                });
        }

        #[test]
        fn touch_to_stop_active_fling_does_not_fire_child_click_and_stationary_tap_clicks() {
            let ctrl_probe = tessera_ui::testing::TestProbe::default();
            let clicks_probe = tessera_ui::testing::TestProbe::<Vec<usize>>::default();
            let cp = ctrl_probe.clone();
            let cl = clicks_probe.clone();
            let mut session = UiTest::new()
                .content(move || fling_catch_and_overscroll_case(cp.clone(), cl.clone()))
                .viewport(360, 640);
            session.frame();

            // Fast upward flick.
            session.touch_start(1, PxPosition::from_f32_xy(180.0, 500.0));
            session.frame();
            for step in 1..=5 {
                session.advance(std::time::Duration::from_millis(8));
                session.touch_move(
                    1,
                    PxPosition::from_f32_xy(180.0, 500.0 - step as f32 * 45.0),
                );
                session.frame();
            }
            session.advance(std::time::Duration::from_millis(8));
            session.touch_end(1);
            session.frame();

            // Let inertia fly for 4 frames, then touch down & lift to brake the flying list.
            for _ in 0..4 {
                session.advance(std::time::Duration::from_millis(16));
                session.frame();
            }
            let ctrl = ctrl_probe.get().expect("controller");
            assert!(
                ctrl.with(|c| c.active_inertia.is_some()),
                "list must be actively flinging before catch"
            );

            session.touch_start(2, PxPosition::from_f32_xy(180.0, 320.0));
            session.frame();
            let pos_at_catch = ctrl.with(|c| c.child_position().y);
            session.advance(std::time::Duration::from_millis(32));
            session.touch_end(2);
            session.frame();
            session.advance(std::time::Duration::from_millis(32));
            session.frame();

            assert!(
                clicks_probe.get().is_empty(),
                "catching an active fling must never trigger child on_click, got {:?}",
                clicks_probe.get()
            );
            assert_eq!(ctrl.with(|c| c.child_position().y), pos_at_catch);

            // Once stationary, a normal tap clicks immediately.
            session.touch_start(3, PxPosition::from_f32_xy(180.0, 120.0));
            session.frame();
            session.advance(std::time::Duration::from_millis(24));
            session.touch_end(3);
            session.frame();
            assert_eq!(clicks_probe.get().len(), 1);
        }

        #[test]
        fn top_boundary_pull_stretches_overscroll_and_relaxes_smoothly_to_zero() {
            let ctrl_probe = tessera_ui::testing::TestProbe::default();
            let clicks_probe = tessera_ui::testing::TestProbe::<Vec<usize>>::default();
            let cp = ctrl_probe.clone();
            let cl = clicks_probe.clone();
            let mut session = UiTest::new()
                .content(move || fling_catch_and_overscroll_case(cp.clone(), cl.clone()))
                .viewport(360, 640);
            session.frame();
            let ctrl = ctrl_probe.get().expect("controller");

            // Pull downward at top boundary (y = 0).
            session.touch_start(1, PxPosition::from_f32_xy(180.0, 150.0));
            session.frame();
            session.touch_move(1, PxPosition::from_f32_xy(180.0, 230.0));
            session.frame();
            let stretched = ctrl.with(|c| c.overscroll_offset().y);
            assert!(
                stretched > 5.0,
                "pulling past top boundary must build positive overscroll stretch, got {stretched}"
            );

            // Release and verify spring relaxation back to 0.
            session.touch_end(1);
            session.frame();
            for _ in 0..40 {
                session.advance(std::time::Duration::from_millis(16));
                session.frame();
            }
            assert_eq!(
                ctrl.with(|c| c.overscroll_offset()),
                PxPosition::ZERO,
                "overscroll stretch must relax cleanly to zero"
            );
        }

        #[tessera]
        fn nested_cross_axis_case(
            outer_out: tessera_ui::testing::TestProbe<Option<State<ScrollableController>>>,
            inner_out: tessera_ui::testing::TestProbe<Option<State<ScrollableController>>>,
        ) {
            let outer = remember(ScrollableController::new);
            let inner = remember(ScrollableController::new);
            outer_out.set(Some(outer));
            inner_out.set(Some(inner));
            crate::md3::scrollable::scrollable()
                .vertical(true)
                .controller(outer)
                .scrollbar_behavior(crate::md3::scrollable::ScrollBarBehavior::Hidden)
                .child(move || {
                    column().children(move || {
                        crate::md3::scrollable::scrollable()
                            .modifier(Modifier::new().fill_max_width().height(Dp(180.0)))
                            .horizontal(true)
                            .controller(inner)
                            .scrollbar_behavior(crate::md3::scrollable::ScrollBarBehavior::Hidden)
                            .child(move || {
                                crate::row::row().children(move || {
                                    spacer().modifier(
                                        Modifier::new().width(Dp(1200.0)).height(Dp(160.0)),
                                    );
                                });
                            });
                        spacer().modifier(Modifier::new().fill_max_width().height(Dp(1600.0)));
                    });
                });
        }

        #[test]
        fn nested_horizontal_scroller_locks_cross_axis_drift_without_leaking_to_vertical_parent() {
            let outer_probe = tessera_ui::testing::TestProbe::default();
            let inner_probe = tessera_ui::testing::TestProbe::default();
            let op = outer_probe.clone();
            let ip = inner_probe.clone();
            let mut session = UiTest::new()
                .content(move || nested_cross_axis_case(op.clone(), ip.clone()))
                .viewport(360, 640);
            session.frame();
            let outer = outer_probe.get().expect("outer");
            let inner = inner_probe.get().expect("inner");

            // Diagonal ~15-degree horizontal thumb swipe inside the horizontal inner scroller.
            session.touch_start(1, PxPosition::from_f32_xy(300.0, 90.0));
            session.frame();
            session.touch_move(1, PxPosition::from_f32_xy(220.0, 110.0));
            session.frame();
            session.touch_move(1, PxPosition::from_f32_xy(140.0, 130.0));
            session.frame();
            session.touch_end(1);
            session.frame();

            assert!(
                inner.with(|c| c.child_position().x) < -100.0,
                "inner horizontal scroller must scroll horizontally"
            );
            assert_eq!(
                outer.with(|c| c.child_position().y),
                0.0,
                "cross-axis vertical drift must not leak into outer vertical scroller"
            );
        }

        #[tessera]
        fn hitch_release_case(
            controller_out: tessera_ui::testing::TestProbe<Option<State<ScrollableController>>>,
        ) {
            let controller = remember(ScrollableController::new);
            controller_out.set(Some(controller));
            crate::md3::scrollable::scrollable()
                .vertical(true)
                .controller(controller)
                .scrollbar_behavior(crate::md3::scrollable::ScrollBarBehavior::Hidden)
                .child(|| {
                    spacer().modifier(Modifier::new().fill_max_width().height(Dp(4000.0)));
                });
        }

        #[test]
        fn hitch_before_touch_release_does_not_jump_on_lift_frame() {
            let controller_probe = tessera_ui::testing::TestProbe::default();
            let cp = controller_probe.clone();
            let mut session = UiTest::new()
                .content(move || hitch_release_case(cp.clone()))
                .viewport(360, 640);
            session.frame();
            let controller = controller_probe.get().expect("controller");

            session.touch_start(1, PxPosition::from_f32_xy(180.0, 500.0));
            session.frame();
            session.advance(std::time::Duration::from_millis(55));
            session.touch_move(1, PxPosition::from_f32_xy(180.0, 440.0));
            session.advance(std::time::Duration::from_micros(50));
            session.touch_move(1, PxPosition::from_f32_xy(180.0, 380.0));
            session.frame();
            let before_release = controller.with(|c| c.child_position().y);
            session.advance(std::time::Duration::from_micros(50));
            session.touch_end(1);
            session.frame();
            let on_release = controller.with(|c| c.child_position().y);
            assert!(
                (on_release - before_release).abs() < 1.0,
                "release frame must not jump ahead from stale timestamp: before={before_release}, on_release={on_release}"
            );
        }
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[path = "scrollable_focus_tests.rs"]
mod focus_tests;

#[cfg(all(test, not(target_family = "wasm")))]
#[path = "scrollable_extent_tests.rs"]
mod extent_tests;
