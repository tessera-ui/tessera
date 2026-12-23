use tessera_ui::{
    AxisConstraint, LayoutModifier, LayoutModifierChild, LayoutModifierInput, LayoutResult,
    MeasurementError, WindowInsets,
};

use super::layout::{ConstraintModifierNode, PaddingModifierNode};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct InsetPadding {
    pub insets: WindowInsets,
    pub consume_only: bool,
}

impl LayoutModifier for InsetPadding {
    fn has_lifecycle_hooks(&self) -> bool {
        false
    }

    fn measure(
        &self,
        input: &LayoutModifierInput<'_>,
        child: &mut dyn LayoutModifierChild,
    ) -> Result<LayoutResult, MeasurementError> {
        let requested = self.insets.get();
        let padding = if self.consume_only {
            Default::default()
        } else {
            requested.exclude(input.layout_input.consumed_window_insets())
        };
        input
            .layout_input
            .with_consumed_window_insets(requested, || {
                PaddingModifierNode { padding }.measure(input, child)
            })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct InsetSize {
    pub insets: WindowInsets,
    pub edge: usize,
}

impl LayoutModifier for InsetSize {
    fn has_lifecycle_hooks(&self) -> bool {
        false
    }

    fn measure(
        &self,
        input: &LayoutModifierInput<'_>,
        child: &mut dyn LayoutModifierChild,
    ) -> Result<LayoutResult, MeasurementError> {
        let insets = self
            .insets
            .get()
            .exclude(input.layout_input.consumed_window_insets());
        let edge = [insets.left, insets.top, insets.right, insets.bottom][self.edge].to_px();
        let axis = Some(AxisConstraint::exact(edge));
        let horizontal = self.edge.is_multiple_of(2);
        ConstraintModifierNode {
            width_override: axis.filter(|_| horizontal),
            height_override: axis.filter(|_| !horizontal),
            fill_width: false,
            fill_height: false,
            enforce_incoming: true,
        }
        .measure(input, child)
    }
}
