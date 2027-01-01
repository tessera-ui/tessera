//! Time-based scroll physics shared by scrollable components.
//!
//! The primitives in this module keep their state in floating point pixels so
//! sub-pixel input is accumulated until it can be presented by the renderer.

use std::{collections::VecDeque, time::Duration};

use tessera_ui::time::Instant;

const MIN_SAMPLE_INTERVAL: Duration = Duration::from_millis(4);
const VELOCITY_EMA_TIME_CONSTANT_SECS: f32 = 0.010;

const SPLINE_INFLEXION: f32 = 0.35;
const SPLINE_START_TENSION: f32 = 0.5;
const SPLINE_END_TENSION: f32 = 1.0;
const SPLINE_P1: f32 = SPLINE_START_TENSION * SPLINE_INFLEXION;
const SPLINE_P2: f32 = 1.0 - SPLINE_END_TENSION * (1.0 - SPLINE_INFLEXION);
const SPLINE_SCROLL_FRICTION: f32 = 0.015;
const SPLINE_PHYSICAL_COEFF_PER_DENSITY: f32 = 9.80665 * 39.37 * 160.0 * 0.84;

/// A two-dimensional velocity in pixels per second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScrollVelocity {
    /// Horizontal velocity in pixels per second.
    pub x: f32,
    /// Vertical velocity in pixels per second.
    pub y: f32,
}

impl ScrollVelocity {
    /// Creates a velocity from horizontal and vertical components.
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    /// Returns true when both components are zero.
    pub fn is_zero(self) -> bool {
        self.x == 0.0 && self.y == 0.0
    }
}

/// A bounded, recency-weighted velocity estimator for pointer samples.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollVelocityTracker {
    samples: VecDeque<(Instant, Duration, f32, f32)>,
    pending_delta: ScrollVelocity,
    last_sample_time: Instant,
    has_moved: bool,
    sample_window: Duration,
    idle_cutoff: Duration,
}

impl ScrollVelocityTracker {
    /// Creates a tracker with the supplied history and idle durations.
    pub fn new(now: Instant, sample_window: Duration, idle_cutoff: Duration) -> Self {
        Self {
            samples: VecDeque::new(),
            pending_delta: ScrollVelocity::default(),
            last_sample_time: now,
            has_moved: false,
            sample_window,
            idle_cutoff,
        }
    }

    /// Adds a displacement sample, coalescing equal or sub-millisecond timestamps.
    pub fn push_delta(&mut self, now: Instant, dx: f32, dy: f32) {
        if now < self.last_sample_time || !dx.is_finite() || !dy.is_finite() {
            return;
        }
        let duration = now.duration_since(self.last_sample_time);
        if self.has_moved && duration >= self.idle_cutoff {
            self.samples.clear();
            self.pending_delta = ScrollVelocity::default();
        }
        self.pending_delta.x += dx;
        self.pending_delta.y += dy;
        if duration < MIN_SAMPLE_INTERVAL {
            return;
        }
        let dx = self.pending_delta.x;
        let dy = self.pending_delta.y;
        self.pending_delta = ScrollVelocity::default();
        self.last_sample_time = now;
        self.has_moved = true;
        if dx.is_finite() && dy.is_finite() {
            self.samples.push_back((now, duration, dx, dy));
            self.prune(now);
        }
    }

    /// Returns the estimated release velocity at `now`, if recent samples exist.
    pub fn resolve(&mut self, now: Instant) -> Option<ScrollVelocity> {
        if now >= self.last_sample_time
            && (self.pending_delta.x != 0.0 || self.pending_delta.y != 0.0)
        {
            let tail_dt = now.duration_since(self.last_sample_time);
            let dx = self.pending_delta.x;
            let dy = self.pending_delta.y;
            self.pending_delta = ScrollVelocity::default();
            if tail_dt >= MIN_SAMPLE_INTERVAL {
                self.last_sample_time = now;
                self.has_moved = true;
                if dx.is_finite() && dy.is_finite() {
                    self.samples.push_back((now, tail_dt, dx, dy));
                }
            } else if let Some(last) = self.samples.back_mut()
                && now.saturating_duration_since(last.0) < self.idle_cutoff
            {
                last.0 = now;
                last.1 += tail_dt;
                last.2 += dx;
                last.3 += dy;
                self.last_sample_time = now;
                self.has_moved = true;
            }
        }

        if now.saturating_duration_since(self.last_sample_time) >= self.idle_cutoff {
            return self.has_moved.then_some(ScrollVelocity::default());
        }

        self.prune(now);
        let mut iter = self.samples.iter().copied();
        let (_, first_duration, first_dx, first_dy) = iter.next()?;
        let first_dt = first_duration.as_secs_f32();
        if first_dt <= 0.0 {
            return None;
        }
        let mut estimate = ScrollVelocity::new(first_dx / first_dt, first_dy / first_dt);
        for (_, duration, dx, dy) in iter {
            let dt = duration.as_secs_f32();
            if dt <= 0.0 {
                continue;
            }
            let sample_vx = dx / dt;
            let sample_vy = dy / dt;
            let alpha = (1.0 - (-dt / VELOCITY_EMA_TIME_CONSTANT_SECS).exp()).clamp(0.0, 1.0);
            estimate.x += (sample_vx - estimate.x) * alpha;
            estimate.y += (sample_vy - estimate.y) * alpha;
        }
        Some(estimate)
    }

    /// Returns whether no sample arrived within the idle cutoff.
    pub fn is_idle(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_sample_time) >= self.idle_cutoff
    }

    fn prune(&mut self, now: Instant) {
        while let Some(&(timestamp, _, _, _)) = self.samples.front() {
            if now.saturating_duration_since(timestamp) > self.sample_window
                || self.samples.len() > 128
            {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }
}

/// Exponentially decaying inertial motion with exact time integration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExponentialInertia {
    /// Current offset in pixels.
    pub position_x: f32,
    /// Current offset in pixels.
    pub position_y: f32,
    /// Current velocity in pixels per second.
    pub velocity_x: f32,
    /// Current velocity in pixels per second.
    pub velocity_y: f32,
    decay_rate: f32,
}

impl ExponentialInertia {
    /// Creates inertial motion with a positive decay rate in inverse seconds.
    pub fn new(
        position_x: f32,
        position_y: f32,
        velocity: ScrollVelocity,
        decay_rate: f32,
    ) -> Self {
        Self {
            position_x,
            position_y,
            velocity_x: velocity.x,
            velocity_y: velocity.y,
            decay_rate: decay_rate.max(0.0),
        }
    }

    /// Advances motion by `dt`, returning the integrated displacement.
    pub fn advance(&mut self, dt: Duration) -> ScrollVelocity {
        let seconds = dt.as_secs_f32().max(0.0);
        if seconds == 0.0 {
            return ScrollVelocity::default();
        }
        let displacement_factor = if self.decay_rate > f32::EPSILON {
            (-self.decay_rate * seconds).exp_m1().abs() / self.decay_rate
        } else {
            seconds
        };
        let dx = self.velocity_x * displacement_factor;
        let dy = self.velocity_y * displacement_factor;
        self.position_x += dx;
        self.position_y += dy;
        let decay = (-self.decay_rate * seconds).exp();
        self.velocity_x *= decay;
        self.velocity_y *= decay;
        ScrollVelocity::new(dx, dy)
    }

    /// Returns the current velocity.
    pub fn velocity(&self) -> ScrollVelocity {
        ScrollVelocity::new(self.velocity_x, self.velocity_y)
    }
}

/// Physical spline-based fling inertia aligned with Android / Material 3 `SplineBasedDecay`.
///
/// Distance scales super-linearly with launch speed (`d ∝ v^1.736`) and terminates
/// smoothly in finite time without a prolonged sub-pixel exponential tail.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplineInertia {
    /// Current offset in pixels.
    pub position_x: f32,
    /// Current offset in pixels.
    pub position_y: f32,
    /// Current velocity in pixels per second.
    pub velocity_x: f32,
    /// Current velocity in pixels per second.
    pub velocity_y: f32,
    dir_x: f32,
    dir_y: f32,
    total_distance: f32,
    total_duration: f32,
    elapsed: f32,
    last_distance_fraction: f32,
    active_x: bool,
    active_y: bool,
}

impl SplineInertia {
    /// Creates a spline fling trajectory for `velocity` (in physical pixels/s) at `density` (`px/dp`).
    pub fn new(position_x: f32, position_y: f32, velocity: ScrollVelocity, density: f32) -> Self {
        let speed = velocity.x.hypot(velocity.y);
        let density = if density.is_finite() && density > 0.0 {
            density
        } else {
            1.0
        };
        if !speed.is_finite() || speed <= 1e-3 {
            return Self {
                position_x,
                position_y,
                velocity_x: 0.0,
                velocity_y: 0.0,
                dir_x: 0.0,
                dir_y: 0.0,
                total_distance: 0.0,
                total_duration: 0.0,
                elapsed: 0.0,
                last_distance_fraction: 1.0,
                active_x: false,
                active_y: false,
            };
        }

        let decel_rate = 0.78_f32.ln() / 0.9_f32.ln();
        let decel_minus_one = decel_rate - 1.0;
        let physical_coeff = SPLINE_SCROLL_FRICTION * SPLINE_PHYSICAL_COEFF_PER_DENSITY * density;
        let l = (SPLINE_INFLEXION * speed / physical_coeff).ln();
        let total_duration = (l / decel_minus_one).exp();
        let total_distance = physical_coeff * ((decel_rate / decel_minus_one) * l).exp();
        let dir_x = velocity.x / speed;
        let dir_y = velocity.y / speed;

        Self {
            position_x,
            position_y,
            velocity_x: velocity.x,
            velocity_y: velocity.y,
            dir_x,
            dir_y,
            total_distance,
            total_duration,
            elapsed: 0.0,
            last_distance_fraction: 0.0,
            active_x: velocity.x.abs() > 1e-3,
            active_y: velocity.y.abs() > 1e-3,
        }
    }

    /// Advances motion by `dt`, returning the integrated pixel displacement `(dx, dy)`.
    pub fn advance(&mut self, dt: Duration) -> ScrollVelocity {
        if self.is_finished() {
            self.velocity_x = 0.0;
            self.velocity_y = 0.0;
            return ScrollVelocity::default();
        }
        let seconds = dt.as_secs_f32().max(0.0);
        if seconds == 0.0 {
            return ScrollVelocity::default();
        }

        self.elapsed = (self.elapsed + seconds).min(self.total_duration);
        let t_norm = if self.total_duration > f32::EPSILON {
            (self.elapsed / self.total_duration).clamp(0.0, 1.0)
        } else {
            1.0
        };

        let (dist_frac, vel_coef) = if t_norm >= 1.0 {
            (1.0, 0.0)
        } else {
            eval_android_fling_spline(t_norm)
        };

        let delta_scalar = (dist_frac - self.last_distance_fraction) * self.total_distance;
        self.last_distance_fraction = dist_frac;

        let dx = if self.active_x {
            delta_scalar * self.dir_x
        } else {
            0.0
        };
        let dy = if self.active_y {
            delta_scalar * self.dir_y
        } else {
            0.0
        };
        self.position_x += dx;
        self.position_y += dy;

        let inst_speed = if t_norm >= 1.0 || self.total_duration <= f32::EPSILON {
            0.0
        } else {
            vel_coef * self.total_distance / self.total_duration
        };
        self.velocity_x = if self.active_x {
            inst_speed * self.dir_x
        } else {
            0.0
        };
        self.velocity_y = if self.active_y {
            inst_speed * self.dir_y
        } else {
            0.0
        };
        if t_norm >= 1.0 {
            self.active_x = false;
            self.active_y = false;
        }
        ScrollVelocity::new(dx, dy)
    }

    /// Halts horizontal motion (for example after hitting a horizontal scroll boundary).
    pub fn stop_x(&mut self) {
        self.active_x = false;
        self.velocity_x = 0.0;
    }

    /// Halts vertical motion (for example after hitting a vertical scroll boundary).
    pub fn stop_y(&mut self) {
        self.active_y = false;
        self.velocity_y = 0.0;
    }

    /// Scales position, remaining distance, and velocity by a display-density ratio.
    pub fn scale_by(&mut self, ratio: f32) {
        if !ratio.is_finite() || ratio <= 0.0 {
            return;
        }
        self.position_x *= ratio;
        self.position_y *= ratio;
        self.velocity_x *= ratio;
        self.velocity_y *= ratio;
        self.total_distance *= ratio;
    }

    /// Returns whether the spline trajectory has completed or both axes have stopped.
    pub fn is_finished(&self) -> bool {
        (!self.active_x && !self.active_y)
            || self.total_duration <= f32::EPSILON
            || self.elapsed >= self.total_duration
    }

    /// Returns the current instantaneous velocity.
    pub fn velocity(&self) -> ScrollVelocity {
        ScrollVelocity::new(self.velocity_x, self.velocity_y)
    }
}

/// Evaluates Android's `SplineOverScroller` cubic Bezier curve at normalized time `t ∈ [0, 1]`,
/// returning `(distance_fraction, velocity_coefficient)`.
fn eval_android_fling_spline(t: f32) -> (f32, f32) {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return (0.0, 1.0 / SPLINE_INFLEXION);
    }
    if t >= 1.0 {
        return (1.0, 0.0);
    }

    // Monotonic cubic x(u) = 3 u (1-u)^2 P1 + 3 u^2 (1-u) P2 + u^3.
    // Bracketed Newton-Raphson converges to machine precision in <= 6 iterations.
    let mut lo = 0.0_f32;
    let mut hi = 1.0_f32;
    let mut u = t;
    for _ in 0..8 {
        let one_minus_u = 1.0 - u;
        let x = 3.0 * u * one_minus_u * one_minus_u * SPLINE_P1
            + 3.0 * u * u * one_minus_u * SPLINE_P2
            + u * u * u;
        let err = x - t;
        if err.abs() < 1e-7 {
            break;
        }
        if err < 0.0 {
            lo = u;
        } else {
            hi = u;
        }
        let dx_du = 3.0 * one_minus_u * one_minus_u * SPLINE_P1
            + 6.0 * u * one_minus_u * (SPLINE_P2 - SPLINE_P1)
            + 3.0 * u * u * (1.0 - SPLINE_P2);
        if dx_du > 1e-6 {
            let next = u - err / dx_du;
            u = if next > lo && next < hi {
                next
            } else {
                0.5 * (lo + hi)
            };
        } else {
            u = 0.5 * (lo + hi);
        }
    }

    let one_minus_u = 1.0 - u;
    let dist =
        3.0 * u * one_minus_u * one_minus_u * 0.5 + 3.0 * u * u * one_minus_u * 1.0 + u * u * u;
    let dx_du = 3.0 * one_minus_u * one_minus_u * SPLINE_P1
        + 6.0 * u * one_minus_u * (SPLINE_P2 - SPLINE_P1)
        + 3.0 * u * u * (1.0 - SPLINE_P2);
    let dy_du = 3.0 * one_minus_u * one_minus_u * 0.5 + 6.0 * u * one_minus_u * 0.5;
    let vel_coef = if dx_du > 1e-6 { dy_du / dx_du } else { 0.0 };
    (dist.clamp(0.0, 1.0), vel_coef.max(0.0))
}

#[cfg(test)]
mod velocity_tests {
    use super::*;

    #[test]
    fn equal_timestamp_samples_accumulate_and_idle_release_stops() {
        let now = Instant::now();
        let mut tracker =
            ScrollVelocityTracker::new(now, Duration::from_millis(90), Duration::from_millis(45));
        tracker.push_delta(now, 2.0, 0.0);
        tracker.push_delta(now + Duration::from_millis(10), 8.0, 0.0);
        assert!(
            (tracker
                .resolve(now + Duration::from_millis(10))
                .expect("recent samples should resolve")
                .x
                - 1000.0)
                .abs()
                < 0.01
        );
        assert!(
            tracker
                .resolve(now + Duration::from_millis(80))
                .expect("idle samples should resolve to zero")
                .is_zero()
        );
    }

    #[test]
    fn capacitive_peel_off_within_cutoff_preserves_full_release_velocity() {
        let now = Instant::now();
        let mut tracker =
            ScrollVelocityTracker::new(now, Duration::from_millis(90), Duration::from_millis(45));
        for step in 1..=5 {
            tracker.push_delta(now + Duration::from_millis(step * 8), 0.0, -32.0);
        }
        // Release arrives 24ms after final move sample (typical capacitive lift-off latency).
        let resolved = tracker
            .resolve(now + Duration::from_millis(40 + 24))
            .expect("peel-off within idle cutoff must resolve");
        assert!(
            (resolved.y + 4000.0).abs() < 1.0,
            "peel-off must not linearly slash velocity: got {}",
            resolved.y
        );
    }

    #[test]
    fn accelerating_flick_tracks_terminal_speed_instead_of_diluting_with_slow_start() {
        let now = Instant::now();
        let mut tracker =
            ScrollVelocityTracker::new(now, Duration::from_millis(90), Duration::from_millis(45));
        let speeds_px_per_sec: [f32; 6] = [400.0, 900.0, 1800.0, 3200.0, 4200.0, 4200.0];
        for (i, speed) in speeds_px_per_sec.iter().enumerate() {
            let t = now + Duration::from_millis(((i + 1) * 8) as u64);
            tracker.push_delta(t, 0.0, -speed * 0.008);
        }
        let resolved = tracker
            .resolve(now + Duration::from_millis(48 + 16))
            .expect("accelerating flick should resolve");
        assert!(
            resolved.y <= -3400.0,
            "terminal flick velocity should stay close to release speed (-4200), got {}",
            resolved.y
        );
    }

    #[test]
    fn constant_velocity_is_independent_of_sample_frequency() {
        let now = Instant::now();
        for interval in [5, 10, 20] {
            let mut tracker = ScrollVelocityTracker::new(
                now,
                Duration::from_millis(90),
                Duration::from_millis(65),
            );
            for elapsed in (interval..=80).step_by(interval as usize) {
                tracker.push_delta(now + Duration::from_millis(elapsed), interval as f32, 0.0);
            }
            assert!(
                (tracker
                    .resolve(now + Duration::from_millis(80))
                    .expect("recent samples should resolve")
                    .x
                    - 1000.0)
                    .abs()
                    < 0.01
            );
        }
    }

    #[test]
    fn hitch_coalesced_burst_before_release_does_not_spike_velocity() {
        let now = Instant::now();
        let mut tracker =
            ScrollVelocityTracker::new(now, Duration::from_millis(90), Duration::from_millis(45));
        // 50ms hitch followed by first post-hitch move and 11 coalesced moves over 0.11ms.
        let post_hitch = now + Duration::from_millis(50);
        tracker.push_delta(post_hitch, 0.0, -15.0);
        for i in 1..=11_u64 {
            tracker.push_delta(post_hitch + Duration::from_micros(i * 10), 0.0, -15.0);
        }
        // Release arrives 0.09ms later (tail_dt = 0.2ms).
        let resolved = tracker
            .resolve(post_hitch + Duration::from_micros(200))
            .expect("coalesced post-hitch burst should resolve");
        assert!(
            resolved.y > -4000.0 && resolved.y < -3000.0,
            "coalesced burst must merge into prior segment instead of spiking: got {}",
            resolved.y
        );
    }

    #[test]
    fn isolated_sub_millisecond_burst_does_not_explode() {
        let now = Instant::now();
        let mut tracker =
            ScrollVelocityTracker::new(now, Duration::from_millis(90), Duration::from_millis(45));
        tracker.push_delta(now + Duration::from_micros(50), 0.0, -100.0);
        assert_eq!(tracker.resolve(now + Duration::from_micros(100)), None);
    }
}

#[cfg(test)]
mod tests {
    use super::{ExponentialInertia, ScrollVelocity, SplineInertia};
    use std::time::Duration;

    #[test]
    fn exponential_decay_integral_is_frame_rate_independent() {
        let velocity = ScrollVelocity::new(600.0, 0.0);
        let mut sixty = ExponentialInertia::new(0.0, 0.0, velocity, 5.0);
        let mut one_twenty = ExponentialInertia::new(0.0, 0.0, velocity, 5.0);
        for _ in 0..60 {
            sixty.advance(Duration::from_secs_f32(1.0 / 60.0));
        }
        for _ in 0..120 {
            one_twenty.advance(Duration::from_secs_f32(1.0 / 120.0));
        }
        assert!((sixty.position_x - one_twenty.position_x).abs() < 0.01);
        assert!((sixty.velocity_x - one_twenty.velocity_x).abs() < 0.01);
    }

    #[test]
    fn spline_inertia_is_frame_rate_independent_and_glides_multi_screen_on_fast_flick() {
        let density = 3.5_f32;
        let velocity = ScrollVelocity::new(0.0, -4000.0 * density);
        let mut sixty = SplineInertia::new(0.0, 0.0, velocity, density);
        let mut one_twenty = SplineInertia::new(0.0, 0.0, velocity, density);
        for _ in 0..180 {
            sixty.advance(Duration::from_secs_f32(1.0 / 60.0));
        }
        for _ in 0..360 {
            one_twenty.advance(Duration::from_secs_f32(1.0 / 120.0));
        }
        assert!(sixty.is_finished() && one_twenty.is_finished());
        assert!((sixty.position_y - one_twenty.position_y).abs() < 0.05);
        let glide_dp = -one_twenty.position_y / density;
        assert!(
            glide_dp > 2000.0 && glide_dp < 2500.0,
            "4000 dp/s spline fling should glide ~2158 dp, got {glide_dp}"
        );
    }
}
