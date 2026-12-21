//! Interruptible motion for transient surfaces.
//!
//! ## Usage
//!
//! Preserve position and velocity while surfaces open, close and reverse.

use tessera_ui::{
    system_back::{
        BackSwipeEdge, SystemBackEvent, back_gesture_touch_delta, predictive_back_progress,
    },
    time::Instant,
};

use super::{
    Motion,
    material_motion::{Scalar, Spec},
};

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct VisibilityMotion {
    position: Scalar,
    opacity: Scalar,
    spatial: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct VisibilitySample {
    pub position: f32,
    pub opacity: f32,
    pub active: bool,
}

impl VisibilityMotion {
    pub fn new(open: bool, spatial: bool) -> Self {
        let value = f64::from(open);
        Self {
            position: Scalar::new(value),
            opacity: Scalar::new(value),
            spatial,
        }
    }

    fn spec(&self) -> Spec {
        if self.spatial {
            Spec::Spatial
        } else {
            Spec::Effects
        }
    }

    /// Retargets the motion at the next [`Motion::advance`].
    pub fn request(&mut self, open: bool) {
        let target = f64::from(open);
        self.position.request_retarget(target, self.spec());
        self.opacity.request_retarget(target, Spec::Effects);
    }

    pub fn position_fraction(&self) -> f64 {
        self.position.value.clamp(0.0, 1.0)
    }

    /// Continues a drag-initiated dismissal seamlessly from `open_fraction`
    /// with `normalized_velocity` (`d(open_fraction)/dt`).
    pub fn request_close_from_drag(
        &mut self,
        open_fraction: f64,
        normalized_velocity: f64,
        released_at: Option<Instant>,
    ) {
        let clamped = open_fraction.clamp(0.0, 1.0);
        self.position.snap(clamped);
        self.position.velocity = if normalized_velocity.is_finite() {
            normalized_velocity
        } else {
            0.0
        };
        self.position
            .request_start_at(0.0, self.spec(), released_at);
        if self.opacity.value > clamped {
            self.opacity.snap(clamped);
        }
        self.opacity
            .request_retarget_at(0.0, Spec::Effects, released_at);
    }

    pub fn sample(&self) -> VisibilitySample {
        VisibilitySample {
            position: self.position.value.clamp(0.0, 1.0) as f32,
            opacity: self.opacity.value.clamp(0.0, 1.0) as f32,
            active: self.position.is_animating() || self.opacity.is_animating(),
        }
    }
}

impl Motion for VisibilityMotion {
    type Target = bool;

    fn is_settled_at(&self, open: &bool) -> bool {
        let target = f64::from(*open);
        !self.sample().active && self.position.value == target && self.opacity.value == target
    }

    fn retarget(&mut self, open: bool, now: Instant) {
        let target = f64::from(open);
        self.position.retarget(target, self.spec(), now);
        self.opacity.retarget(target, Spec::Effects, now);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.position.advance(now);
        self.opacity.advance(now);
        self.sample().active
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct BackPreviewMotion {
    progress: Scalar,
    touch_dy: Scalar,
    edge: BackSwipeEdge,
    in_gesture: bool,
    holding_exit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BackPreviewSample {
    pub progress: f32,
    pub touch_dy: f32,
    pub edge: BackSwipeEdge,
    pub active: bool,
}

impl BackPreviewMotion {
    pub fn new() -> Self {
        Self {
            progress: Scalar::new(0.0),
            touch_dy: Scalar::new(0.0),
            edge: BackSwipeEdge::Left,
            in_gesture: false,
            holding_exit: false,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::new();
    }

    pub fn on_open(&mut self) {
        self.in_gesture = false;
        if self.holding_exit {
            self.holding_exit = false;
            self.progress.request_retarget(0.0, Spec::Spatial);
            self.touch_dy.request_retarget(0.0, Spec::Spatial);
        } else {
            self.progress.snap(0.0);
            self.touch_dy.snap(0.0);
        }
    }

    pub fn on_close(&mut self) {
        self.in_gesture = false;
        if self.progress.value > 0.0 || self.touch_dy.value.abs() > 0.5 {
            self.holding_exit = true;
            self.progress.snap(self.progress.value);
            self.touch_dy.snap(self.touch_dy.value);
        } else {
            self.holding_exit = false;
            self.progress.snap(0.0);
            self.touch_dy.snap(0.0);
        }
    }

    pub fn preview_back(&mut self, event: SystemBackEvent) {
        match event {
            SystemBackEvent::Started(edge) => {
                self.edge = edge;
                self.in_gesture = true;
                self.holding_exit = false;
                self.progress.snap(0.0);
                self.touch_dy.snap(0.0);
            }
            SystemBackEvent::Progress { progress, edge } => {
                if self.in_gesture {
                    let eased = predictive_back_progress(progress);
                    let dy = back_gesture_touch_delta().map_or(0.0, |delta| delta.y);
                    self.edge = edge;
                    self.progress.snap(f64::from(eased));
                    self.touch_dy.snap(f64::from(dy));
                }
            }
            SystemBackEvent::Cancelled => {
                if self.in_gesture {
                    self.in_gesture = false;
                    if let Some(delta) = back_gesture_touch_delta() {
                        self.touch_dy.snap(f64::from(delta.y));
                    }
                    self.progress.request_retarget(0.0, Spec::Spatial);
                    self.touch_dy.request_retarget(0.0, Spec::Spatial);
                }
            }
            SystemBackEvent::Committed => {
                if self.in_gesture {
                    self.in_gesture = false;
                    if let Some(delta) = back_gesture_touch_delta() {
                        self.touch_dy.snap(f64::from(delta.y));
                    }
                    self.holding_exit =
                        self.progress.value > 0.0 || self.touch_dy.value.abs() > 0.5;
                }
            }
        }
    }

    pub fn is_animating(&self) -> bool {
        self.progress.is_animating() || self.touch_dy.is_animating()
    }

    pub fn advance(&mut self, now: Instant) -> bool {
        self.progress.advance(now);
        self.touch_dy.advance(now);
        self.is_animating()
    }

    pub fn sample(&self) -> BackPreviewSample {
        BackPreviewSample {
            progress: self.progress.value.clamp(0.0, 1.0) as f32,
            touch_dy: self.touch_dy.value as f32,
            edge: self.edge,
            active: self.is_animating(),
        }
    }
}

impl Default for BackPreviewMotion {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use crate::animation::{Motion, test_instant as at};

    use super::VisibilityMotion;

    #[test]
    fn reversal_samples_current_values_and_preserves_incoming_velocities() {
        let mut motion = VisibilityMotion::new(false, true);
        motion.retarget(true, at(0));
        motion.advance(at(100_000_000));
        let before = motion.sample();
        assert!((before.position - 0.65983106).abs() < 0.000001);
        assert!((before.opacity - 0.9084218).abs() < 0.000001);
        motion.retarget(false, at(100_000_000));
        let after = motion.sample();
        assert_eq!(after.position, before.position);
        assert_eq!(after.opacity, before.opacity);
        assert!((motion.position.velocity - 6.2883265905).abs() < 0.000001);
        assert!((motion.opacity.velocity - 2.9305022222).abs() < 0.000001);
        motion.advance(at(130_000_000));
        let closing = motion.sample();
        motion.retarget(true, at(130_000_000));
        assert_eq!(motion.sample().position, closing.position);
        assert_eq!(motion.sample().opacity, closing.opacity);
        assert!(!motion.advance(at(2_000_000_000)));
        let settled = motion.sample();
        assert_eq!(
            (settled.position, settled.opacity, settled.active),
            (1.0, 1.0, false)
        );
    }

    #[test]
    fn effects_initial_states_redundant_targets_and_same_frame_reversal_settle() {
        let mut initial = VisibilityMotion::new(true, false);
        assert!(initial.is_settled_at(&true));
        initial.retarget(false, at(0));
        initial.retarget(true, at(0));
        assert!(!initial.sample().active);
        assert!(initial.is_settled_at(&true));
        let mut motion = VisibilityMotion::new(false, false);
        motion.retarget(true, at(0));
        motion.retarget(true, at(50_000_000));
        motion.advance(at(100_000_000));
        assert!((motion.sample().opacity - 0.9084218).abs() < 0.000001);
        motion.retarget(false, at(100_000_000));
        motion.advance(at(2_000_000_000));
        let settled = motion.sample();
        assert_eq!(
            (settled.position, settled.opacity, settled.active),
            (0.0, 0.0, false)
        );
        assert!(motion.is_settled_at(&false));
    }
}
