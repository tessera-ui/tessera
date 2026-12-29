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

/// Duration for a pressed indicator to lift into a protruding Liquid Glass lens.
pub(super) const LENS_LIFT_DURATION: Duration = Duration::from_millis(180);
/// Angular frequency and damping ratio for a lifted Liquid Glass lens settling back to rest.
pub(super) const LENS_RELEASE_SPRING: (f32, f32) = (14.5, 0.74);

fn lens_release_spring(value: f32) -> Animatable {
    Animatable::spring(value, LENS_RELEASE_SPRING.0, LENS_RELEASE_SPRING.1)
}

#[derive(Clone, Copy, PartialEq)]
struct LensLifting {
    start: Instant,
    from: f32,
}

impl LensLifting {
    fn at(self, now: Instant) -> f32 {
        let progress = now.saturating_duration_since(self.start).as_secs_f32()
            / LENS_LIFT_DURATION.as_secs_f32();
        self.from + (1.0 - self.from) * cubic_bezier_easing(progress, 0.42, 0.0, 0.58, 1.0)
    }

    fn done(self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) >= LENS_LIFT_DURATION
    }
}

/// Shared lift state (`0.0` recessed pill, `1.0` protruding refractive lens) for interactive
/// Liquid Glass selection indicators.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct LensLiftMotion {
    lift: Animatable,
    lifting: Option<LensLifting>,
    delta: FrameDelta,
}

impl LensLiftMotion {
    pub(super) fn new(held: bool) -> Self {
        Self {
            lift: lens_release_spring(if held { 1.0 } else { 0.0 }),
            lifting: None,
            delta: FrameDelta::default(),
        }
    }

    pub(super) fn value(&self) -> f32 {
        self.lift.value().clamp(0.0, 1.0)
    }

    pub(super) fn is_idle_at(&self, held: bool) -> bool {
        self.lifting.is_none()
            && self.lift.target() == if held { 1.0 } else { 0.0 }
            && self.lift.is_idle()
    }

    pub(super) fn set_held(&mut self, held: bool, now: Instant) {
        if held {
            if self.lifting.is_none() && self.lift.target() != 1.0 {
                self.lifting = Some(LensLifting {
                    start: now,
                    from: self.value(),
                });
            }
        } else if let Some(lifting) = self.lifting.take() {
            // Preserve the lift height and velocity when a press releases mid-rise.
            let value = lifting.at(now);
            let velocity = (lifting.at(now + Duration::from_millis(1)) - value) * 1000.0;
            self.lift = lens_release_spring(value).with_velocity(velocity);
            self.lift.set_target(0.0);
        } else {
            self.lift.set_target(0.0);
        }
    }

    pub(super) fn tick(&mut self, dt: f32, now: Instant) -> bool {
        if let Some(lifting) = self.lifting {
            if lifting.done(now) {
                self.lifting = None;
                self.lift = lens_release_spring(1.0);
            } else {
                self.lift = lens_release_spring(lifting.at(now));
                self.lift.set_target(1.0);
            }
        } else {
            self.lift.tick(dt);
        }
        self.lifting.is_some() || !self.lift.is_idle()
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
