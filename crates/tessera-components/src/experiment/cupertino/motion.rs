use std::time::Duration;

use tessera_ui::{Color, Dp, State, time::Instant};

use crate::{
    animation::{Animatable, FrameDelta, Motion, animate_to, cubic_bezier_easing},
    shape_def::{RoundedCorner, Shape},
};

use super::theme::{Appearance, CupertinoTheme};

#[cfg(test)]
#[path = "motion_tests.rs"]
mod tests;

/// Duration of a selection change in checkboxes, radio buttons, and segments.
pub(super) const SELECTION: Duration = Duration::from_millis(150);
/// Duration of a disclosure triangle turning a quarter.
pub(super) const DISCLOSURE: Duration = Duration::from_millis(200);
/// Duration of a keyboard focus ring fading in.
pub(super) const FOCUS_RING: Duration = Duration::from_millis(200);

/// A value eased between targets; an interrupted change continues from the current value and
/// takes time in proportion to the remaining distance.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Eased {
    value: f32,
    from: f32,
    to: f32,
    start: Option<Instant>,
    duration: Duration,
    curve: [f32; 4],
}

impl Eased {
    pub(super) fn new(value: f32, duration: Duration) -> Self {
        Self::with_curve(value, duration, [0.42, 0.0, 0.58, 1.0])
    }

    pub(super) fn with_curve(value: f32, duration: Duration, curve: [f32; 4]) -> Self {
        Self {
            value,
            from: value,
            to: value,
            start: None,
            duration,
            curve,
        }
    }

    pub(super) fn value(&self) -> f32 {
        self.value
    }

    pub(super) fn snap(&mut self, value: f32) {
        self.value = value;
        self.from = value;
        self.to = value;
        self.start = None;
    }
}

impl Motion for Eased {
    type Target = f32;

    fn is_settled_at(&self, target: &f32) -> bool {
        self.start.is_none() && self.value == *target
    }

    fn retarget(&mut self, target: f32, now: Instant) {
        self.advance(now);
        self.from = self.value;
        self.to = target;
        self.start = Some(now);
    }

    fn advance(&mut self, now: Instant) -> bool {
        let Some(start) = self.start else {
            return false;
        };
        let span = self.duration.as_secs_f32() * (self.to - self.from).abs().min(1.0);
        let progress = if span > 0.0 {
            now.saturating_duration_since(start).as_secs_f32() / span
        } else {
            1.0
        };
        if progress >= 1.0 {
            self.value = self.to;
            self.start = None;
        } else {
            let [x1, y1, x2, y2] = self.curve;
            let eased = cubic_bezier_easing(progress, x1, y1, x2, y2);
            self.value = self.from + (self.to - self.from) * eased;
        }
        self.start.is_some()
    }
}

/// Angular frequency and damping ratio for a pressed Liquid Glass lens springing upward.
pub(super) const LENS_LIFT_SPRING: (f32, f32) = (26.0, 0.62);
/// Angular frequency and damping ratio for a lifted Liquid Glass lens settling back to rest.
pub(super) const LENS_RELEASE_SPRING: (f32, f32) = (18.5, 0.66);
/// Angular frequency and damping ratio for pressed Liquid Glass buttons and toolbar items.
pub(super) const GLASS_PRESS_SPRING: (f32, f32) = (26.0, 0.58);
/// Angular frequency and damping ratio for Liquid Glass menus, pickers, and popovers opening.
pub(super) const GLASS_POPUP_OPEN_SPRING: (f32, f32) = (38.0, 0.68);

/// Shared lift state (`0.0` recessed pill, `1.0` protruding refractive lens) for interactive
/// Liquid Glass selection indicators.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct LensLiftMotion {
    lift: Animatable,
    held: bool,
    lift_spring: (f32, f32),
    release_spring: (f32, f32),
    delta: FrameDelta,
}

impl LensLiftMotion {
    pub(super) fn new(held: bool) -> Self {
        Self::with_springs(held, LENS_LIFT_SPRING, LENS_RELEASE_SPRING)
    }

    pub(super) fn with_springs(
        held: bool,
        lift_spring: (f32, f32),
        release_spring: (f32, f32),
    ) -> Self {
        let (omega, zeta) = if held { lift_spring } else { release_spring };
        Self {
            lift: Animatable::spring(if held { 1.0 } else { 0.0 }, omega, zeta),
            held,
            lift_spring,
            release_spring,
            delta: FrameDelta::default(),
        }
    }

    fn spring_for(&self, value: f32, held: bool) -> Animatable {
        let (omega, zeta) = if held {
            self.lift_spring
        } else {
            self.release_spring
        };
        Animatable::spring(value, omega, zeta)
    }

    /// Clamped lift factor in `[0.0, 1.0]` suitable for opacity and color blending.
    pub(super) fn value(&self) -> f32 {
        self.lift.value().clamp(0.0, 1.0)
    }

    /// Non-negative lift factor preserving spring overshoot above `1.0` for geometric sizing.
    pub(super) fn scale_value(&self) -> f32 {
        self.lift.value().max(0.0)
    }

    pub(super) fn is_idle_at(&self, held: bool) -> bool {
        self.held == held
            && self.lift.target() == if held { 1.0 } else { 0.0 }
            && self.lift.is_idle()
    }

    pub(super) fn set_held(&mut self, held: bool, _now: Instant) {
        if self.held != held {
            self.lift = self
                .spring_for(self.lift.value(), held)
                .with_velocity(self.lift.velocity());
            self.held = held;
        }
        self.lift.set_target(if held { 1.0 } else { 0.0 });
    }

    pub(super) fn tick(&mut self, dt: f32, _now: Instant) -> bool {
        self.lift.tick(dt);
        !self.lift.is_idle()
    }
}

impl Motion for LensLiftMotion {
    type Target = bool;

    fn is_settled_at(&self, target: &bool) -> bool {
        self.is_idle_at(*target)
    }

    fn retarget(&mut self, target: bool, now: Instant) {
        self.advance(now);
        self.set_held(target, now);
    }

    fn advance(&mut self, now: Instant) -> bool {
        let dt = self.delta.step(now);
        self.tick(dt, now)
    }
}

/// Blends two colors component-wise.
pub(super) fn mix(from: Color, to: Color, fraction: f32) -> Color {
    let lerp = |a: f32, b: f32| a + (b - a) * fraction;
    Color::new(
        lerp(from.r, to.r),
        lerp(from.g, to.g),
        lerp(from.b, to.b),
        lerp(from.a, to.a),
    )
}

/// Fades a focus ring in when focus arrives, and resets it once focus leaves. Callers hide
/// the ring at once when unfocused.
pub(super) async fn focus_ring(ring: State<Eased>, focused: bool) {
    if focused {
        animate_to(ring, 1.0).await;
    } else if ring.is_alive() && ring.with(Eased::value) > 0.0 {
        ring.set(Eased::new(0.0, FOCUS_RING));
    }
}

/// Color of a focus ring for `appearance` at `fade` of its full opacity.
pub(super) fn focus_ring_color_for(appearance: Appearance, fade: f32) -> Color {
    let base = CupertinoTheme { appearance }.focus_indicator_color();
    base.with_alpha(base.a * fade)
}

/// A rounded rectangle with continuous corners of `radius`.
pub(super) fn ring_shape(radius: Dp) -> Shape {
    let corner = RoundedCorner::manual(radius, 2.0);
    Shape::RoundedRectangle {
        top_left: corner,
        top_right: corner,
        bottom_right: corner,
        bottom_left: corner,
    }
}
