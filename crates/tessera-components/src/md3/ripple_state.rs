//! Ripple state — manage ripple animation and interaction state layers.
//!
//! ## Usage
//!
//! Provide ripple and state-layer feedback for interactive controls such as
//! buttons and surfaces.

use std::time::Duration;

use tessera_ui::{Dp, PxSize, time::Instant};

use crate::md3::theme::MaterialAlpha;

/// Controls how the ripple should be drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RippleSpec {
    /// If true, the ripple originates from the pointer position and is clipped
    /// by the component bounds.
    ///
    /// If false, the ripple originates from the component center.
    pub bounded: bool,
    /// Optional explicit ripple radius. When `None`, the radius is derived from
    /// the component size.
    pub radius: Option<Dp>,
}

impl Default for RippleSpec {
    fn default() -> Self {
        Self {
            bounded: true,
            radius: None,
        }
    }
}

/// A snapshot of the currently running ripple animation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RippleAnimation {
    /// Current animation progress in `[0.0, 1.0)`.
    pub progress: f32,
    /// Ripple origin in normalized `[x, y]` coordinates (0.0..=1.0), relative
    /// to the component bounds.
    pub center: [f32; 2],
    /// Ripple radius in normalized coordinates, relative to the minimum
    /// component dimension.
    pub radius: f32,
    /// Alpha applied to the ripple wave before blending (0.0..=1.0).
    pub alpha: f32,
}

#[derive(Clone, PartialEq, Copy, Debug)]
struct RippleAnimationState {
    start: Instant,
    release_at: Option<Instant>,
    pending_release: bool,
    expand_progress: f32,
    fade_in_progress: f32,
    fade_out_progress: f32,
    progress: f32,
    origin: [f32; 2],
    max_radius: f32,
}

impl RippleAnimationState {
    const EXPAND_DURATION: Duration = Duration::from_millis(225);
    const FADE_IN_DURATION: Duration = Duration::from_millis(75);
    const MIN_EXPAND_BEFORE_FADE: Duration = Duration::from_millis(150);
    const FADE_OUT_DURATION: Duration = Duration::from_millis(150);

    fn new(origin: [f32; 2], max_radius: f32, start: Instant) -> Self {
        Self {
            start,
            release_at: None,
            pending_release: false,
            expand_progress: 0.0,
            fade_in_progress: 0.0,
            fade_out_progress: 0.0,
            progress: 0.0,
            origin,
            max_radius,
        }
    }

    fn snapshot(self) -> RippleAnimation {
        let eased = ease_out_cubic(self.expand_progress);
        let radius = self.max_radius * eased;
        let drift = 0.3 * eased;
        let center = [
            self.origin[0] + (0.5 - self.origin[0]) * drift,
            self.origin[1] + (0.5 - self.origin[1]) * drift,
        ];
        let alpha = MaterialAlpha::PRESSED * self.fade_in_progress * (1.0 - self.fade_out_progress);

        RippleAnimation {
            progress: self.progress,
            center,
            radius,
            alpha,
        }
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Ripple animation and hover state for interactive controls.
pub struct RippleState {
    animation: Option<RippleAnimationState>,
    is_hovered: bool,
    is_focused: bool,
    is_dragged: bool,
    is_pressed: bool,
}

impl Default for RippleState {
    fn default() -> Self {
        Self::new()
    }
}

impl RippleState {
    /// The default duration of a quick-tap ripple animation.
    pub const ANIMATION_DURATION: Duration = Duration::from_millis(300);

    /// Creates a new `RippleState` with default values.
    pub fn new() -> Self {
        Self {
            animation: None,
            is_hovered: false,
            is_focused: false,
            is_dragged: false,
            is_pressed: false,
        }
    }

    /// Starts a new ripple animation from the given click position.
    ///
    /// # Arguments
    ///
    /// * `click_pos` - The normalized `[x, y]` position in 0.0..=1.0 where the
    ///   ripple originates.
    /// * `timestamp` - When the triggering input event occurred; the ripple
    ///   progresses from this time.
    ///
    /// # Example
    /// ```
    /// use tessera_components::md3::ripple_state::RippleState;
    /// let mut state = RippleState::new();
    /// state.start_animation([0.5, 0.5], tessera_ui::time::Instant::now());
    /// ```
    pub fn start_animation(&mut self, click_pos: [f32; 2], timestamp: Instant) {
        self.is_pressed = true;
        self.animation = Some(RippleAnimationState::new(
            [click_pos[0].clamp(0.0, 1.0), click_pos[1].clamp(0.0, 1.0)],
            1.0,
            timestamp,
        ));
    }

    /// Starts a ripple animation using the provided size and spec at the input
    /// event `timestamp`.
    pub fn start_animation_with_spec(
        &mut self,
        click_pos: [f32; 2],
        size: PxSize,
        spec: RippleSpec,
        timestamp: Instant,
    ) {
        let size = [size.width.to_f32(), size.height.to_f32()];
        let center = if spec.bounded { click_pos } else { [0.5, 0.5] };

        let min_dimension = size[0].min(size[1]).max(1.0);
        let max_radius = if let Some(radius) = spec.radius {
            radius.to_pixels_f32() / min_dimension
        } else {
            max_distance_to_corners(center, size) / min_dimension
        };

        self.is_pressed = true;
        self.animation = Some(RippleAnimationState::new(center, max_radius, timestamp));
    }

    /// Marks the ripple as no longer pressed and begins the release fade once
    /// the minimum expansion has completed.
    pub fn release(&mut self) {
        self.set_pressed(false);
    }

    /// Sets whether the component is pressed.
    pub fn set_pressed(&mut self, pressed: bool) {
        self.is_pressed = pressed;
        if !pressed
            && let Some(state) = &mut self.animation
            && state.release_at.is_none()
        {
            state.pending_release = true;
        }
    }

    // Drops a ripple whose frame task stops with its removed owner.
    pub(crate) fn cancel_animation(&mut self) {
        self.animation = None;
    }

    /// Returns the running ripple animation, if any.
    pub fn animation(&self) -> Option<RippleAnimation> {
        self.animation.map(RippleAnimationState::snapshot)
    }

    /// Advances the running ripple to the frame time `now` and returns
    /// whether it is still running.
    pub fn advance(&mut self, now: Instant) -> bool {
        let Some(state) = &mut self.animation else {
            return false;
        };
        let elapsed = now.saturating_duration_since(state.start);
        state.expand_progress = (elapsed.as_secs_f32()
            / RippleAnimationState::EXPAND_DURATION.as_secs_f32())
        .clamp(0.0, 1.0);
        state.fade_in_progress = (elapsed.as_secs_f32()
            / RippleAnimationState::FADE_IN_DURATION.as_secs_f32())
        .clamp(0.0, 1.0);

        if state.pending_release && state.release_at.is_none() {
            state.pending_release = false;
            let min_fade_start = state.start + RippleAnimationState::MIN_EXPAND_BEFORE_FADE;
            state.release_at = Some(now.max(min_fade_start));
        }

        if let Some(release_at) = state.release_at {
            if now >= release_at {
                let fade_elapsed = now.saturating_duration_since(release_at);
                state.fade_out_progress = (fade_elapsed.as_secs_f32()
                    / RippleAnimationState::FADE_OUT_DURATION.as_secs_f32())
                .clamp(0.0, 1.0);
                if state.fade_out_progress >= 1.0 {
                    self.animation = None;
                    return false;
                }
            } else {
                state.fade_out_progress = 0.0;
            }
        } else {
            state.fade_out_progress = 0.0;
        }

        state.progress =
            (state.expand_progress * 0.5 + state.fade_out_progress * 0.5).clamp(0.0, 0.9999);
        true
    }

    /// Returns the current progress of the ripple animation and the origin
    /// position.
    ///
    /// Returns `Some((progress, [x, y]))` if the animation is active, where:
    /// - `progress` is a value in `[0.0, 1.0)` representing the animation
    ///   progress.
    /// - `[x, y]` is the normalized origin of the ripple in 0.0..=1.0.
    ///
    /// Returns `None` if the animation is not active or has completed.
    pub fn get_animation_progress(&self) -> Option<(f32, [f32; 2])> {
        self.animation()
            .map(|animation| (animation.progress, animation.center))
    }

    /// Sets whether the component is hovered.
    pub fn set_hovered(&mut self, hovered: bool) {
        self.is_hovered = hovered;
    }

    /// Returns whether the component is hovered.
    pub fn is_hovered(&self) -> bool {
        self.is_hovered
    }

    /// Sets whether the component is focused.
    pub fn set_focused(&mut self, focused: bool) {
        self.is_focused = focused;
    }

    /// Returns whether the component is focused.
    pub fn is_focused(&self) -> bool {
        self.is_focused
    }

    /// Sets whether the component is dragged.
    pub fn set_dragged(&mut self, dragged: bool) {
        self.is_dragged = dragged;
    }

    /// Returns whether the component is dragged.
    pub fn is_dragged(&self) -> bool {
        self.is_dragged
    }

    /// Returns whether the component is pressed.
    pub fn is_pressed(&self) -> bool {
        self.is_pressed
    }

    /// Returns the state-layer alpha derived from the current interactions.
    pub fn state_layer_alpha(&self) -> f32 {
        if self.is_dragged {
            MaterialAlpha::DRAGGED
        } else if self.is_pressed {
            MaterialAlpha::PRESSED
        } else if self.is_focused {
            MaterialAlpha::FOCUSED
        } else if self.is_hovered {
            MaterialAlpha::HOVER
        } else {
            0.0
        }
    }
}

fn max_distance_to_corners(center: [f32; 2], size: [f32; 2]) -> f32 {
    let origin = [center[0] * size[0], center[1] * size[1]];
    let corners = [
        [0.0, 0.0],
        [size[0], 0.0],
        [size[0], size[1]],
        [0.0, size[1]],
    ];

    corners
        .into_iter()
        .map(|corner| {
            let dx = corner[0] - origin[0];
            let dy = corner[1] - origin[1];
            (dx * dx + dy * dy).sqrt()
        })
        .fold(0.0_f32, f32::max)
}
