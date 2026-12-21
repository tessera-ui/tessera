//! Drag displacement and settling for sheets.
//!
//! ## Usage
//!
//! Return released sheets smoothly to their anchors at any display density.

use tessera_ui::{Dp, time::Instant};

use super::material_motion::{Scalar, Spec};

#[derive(Clone, PartialEq)]
pub(crate) struct SheetDrag {
    offset: Scalar,
    extent: f64,
    dismiss_handoff: Option<(f64, f64, Option<Instant>)>,
}

impl SheetDrag {
    pub fn new() -> Self {
        Self {
            offset: Scalar::new(0.0),
            extent: 0.0,
            dismiss_handoff: None,
        }
    }

    pub fn extent(&self) -> f64 {
        self.extent
    }

    pub fn set_extent(&mut self, extent: f64) {
        self.extent = extent.max(0.0);
        if self.offset.value > self.extent {
            self.offset.snap(self.extent);
        }
    }

    pub fn offset(&self) -> f32 {
        Dp(self.offset.value.max(0.0)).to_pixels_f32()
    }

    pub fn is_animating(&self) -> bool {
        self.offset.is_animating()
    }

    /// Moves to `now` and returns whether the offset is still settling.
    pub fn advance(&mut self, now: Instant) -> bool {
        self.offset.advance(now);
        self.offset.is_animating()
    }

    pub fn grab(&mut self) {
        self.dismiss_handoff = None;
        self.offset.snap(self.offset.value.max(0.0));
    }

    pub fn reset(&mut self) {
        self.dismiss_handoff = None;
        self.offset.snap(0.0);
    }

    pub fn take_dismiss_handoff(&mut self) -> Option<(f64, f64, Option<Instant>)> {
        self.dismiss_handoff.take()
    }

    pub fn apply_delta(&mut self, pixels: f32) -> f32 {
        let before = self.offset.value.max(0.0);
        let limit = if self.extent > 0.0 {
            self.extent
        } else {
            f64::INFINITY
        };
        let after = (before + Dp::from_pixels_f32(pixels).0).clamp(0.0, limit);
        self.offset.snap(after);
        Dp(after - before).to_pixels_f32()
    }

    pub fn settle(&mut self) {
        self.dismiss_handoff = None;
        self.offset.request_retarget(0.0, Spec::Spatial);
    }

    /// Returns whether a release at `velocity` should dismiss the sheet and
    /// prepares either a velocity-continuous close handoff or a settle back to
    /// the open anchor.
    pub fn release(
        &mut self,
        velocity: f32,
        distance: f64,
        speed: f64,
        current_open_fraction: f64,
        fallback_extent_dp: f64,
        released_at: Option<Instant>,
    ) -> bool {
        let velocity = Dp::from_pixels_f32(velocity).0;
        let close = if velocity.abs() >= speed {
            velocity > 0.0
        } else {
            self.offset.value >= distance
        };
        if close {
            let extent = if self.extent > 0.0 {
                self.extent
            } else {
                fallback_extent_dp.max(1.0)
            };
            let dragged_fraction = (self.offset.value.max(0.0) / extent).clamp(0.0, 1.0);
            let remaining_open = (current_open_fraction - dragged_fraction).clamp(0.0, 1.0);
            let normalized_velocity = -velocity / extent;
            self.dismiss_handoff = Some((remaining_open, normalized_velocity, released_at));
        } else {
            self.dismiss_handoff = None;
        }
        self.offset.velocity = velocity;
        self.offset
            .request_start_at(0.0, Spec::Spatial, released_at);
        close
    }
}
