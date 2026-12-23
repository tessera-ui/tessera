pub mod pipeline;

use tessera_ui::render::{DrawCommand, SampleRegion};

/// Post-draw command that warps a scroll viewport's rendered content for
/// Android 12+ / Material 3 non-linear boundary overscroll stretch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OverscrollStretchCommand {
    /// Normalized horizontal stretch (`> 0` pulling right from start edge, `< 0` pulling left from end edge).
    pub(crate) stretch_x: f32,
    /// Normalized vertical stretch (`> 0` pulling down from top edge, `< 0` pulling up from bottom edge).
    pub(crate) stretch_y: f32,
    /// Subtree opacity multiplier.
    pub(crate) opacity: f32,
}

impl DrawCommand for OverscrollStretchCommand {
    fn sample_region(&self) -> Option<SampleRegion> {
        Some(SampleRegion::ZERO_PADDING_LOCAL)
    }

    fn apply_opacity(&mut self, opacity: f32) {
        self.opacity *= opacity.clamp(0.0, 1.0);
    }
}
