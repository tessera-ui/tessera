//! Thin dividers between related content groups.
//!
//! ## Usage
//!
//! Distinguish sections of a form, toolbar, sidebar, list, or menu.

use tessera_ui::{
    Color, ComputedData, Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode,
    LayoutPolicy, LayoutResult, MeasurementError, Modifier,
    layout::{MeasureScope, layout},
    modifier::ModifierCapabilityExt as _,
    tessera, use_context,
};

use crate::pipelines::perceptual_fill::{PerceptualFillCommand, PerceptualLine};

use super::theme::CupertinoTheme;

#[cfg(test)]
#[path = "divider_tests.rs"]
mod tests;

/// Direction in which a divider extends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DividerOrientation {
    /// Extend across the available width.
    #[default]
    Horizontal,
    /// Extend along the available height.
    Vertical,
}

#[derive(Clone, Copy, PartialEq)]
struct DividerLayout(DividerOrientation);

impl LayoutPolicy for DividerLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = scope.parent_constraint();
        let (width, height) = match self.0 {
            DividerOrientation::Horizontal => (
                parent
                    .width()
                    .resolve_max()
                    .unwrap_or(parent.width().resolve_min()),
                parent.height().clamp(Dp(1.0).into()),
            ),
            DividerOrientation::Vertical => (
                parent.width().clamp(Dp(1.0).into()),
                parent
                    .height()
                    .resolve_max()
                    .unwrap_or(parent.height().resolve_min()),
            ),
        };
        Ok(LayoutResult::new(ComputedData { width, height }))
    }
}

#[derive(Clone, Copy, PartialEq)]
struct DividerDraw {
    orientation: DividerOrientation,
    color: Color,
    inset: Dp,
}

impl DrawModifierNode for DividerDraw {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let vertical = self.orientation == DividerOrientation::Vertical;
        let insets = if vertical {
            [self.inset, Dp::ZERO, Dp::ZERO, Dp::ZERO]
        } else {
            [Dp::ZERO, Dp::ZERO, Dp::ZERO, self.inset]
        };
        {
            let mut metadata = context.render_input.metadata_mut();
            let fits = metadata.computed_data().is_none_or(|size| {
                let extent = if vertical { size.height } else { size.width };
                extent.to_f32() > self.inset.to_pixels_f32()
            });
            if fits {
                metadata
                    .fragment_mut()
                    .push_draw_command(PerceptualFillCommand {
                        outline_width: Dp::ZERO,
                        snap_to_pixels: false,
                        path: None,
                        color: self.color,
                        radii: [Dp::ZERO; 2],
                        insets,
                        clip_radius: None,
                        edge_smoothness: 1.0,
                        stroke: None,
                        line: Some(PerceptualLine {
                            vertical,
                            width: Dp(1.0),
                            offset: if vertical { Dp::ZERO } else { Dp(-1.0) },
                        }),
                        gradient: None,
                    });
            }
        }
        content.draw(context.render_input);
    }
}

/// # divider
///
/// Visually separates groups of settings, list rows, menu items, or toolbar content.
///
/// ## Usage
///
/// Distinguish related sections without adding a focus target or announced control.
///
/// ## Parameters
///
/// - `orientation` — direction to extend; defaults to [`DividerOrientation::Horizontal`].
/// - `color` — hairline color override; defaults to [`CupertinoTheme::separator_color`].
/// - `inset` — leading inset for horizontal dividers or top inset for vertical dividers; defaults
///   to [`Dp::ZERO`].
/// - `modifier` — sizing, placement, clipping, and optional authored semantics.
///
/// ## Examples
///
/// ```
/// use tessera_components::{column::column, experiment::cupertino::divider::divider};
/// use tessera_foundation::modifier::ModifierExt as _;
/// use tessera_ui::{Dp, Modifier, tessera};
///
/// #[tessera]
/// fn section_rule() {
///     column().children(|| {
///         divider()
///             .inset(Dp(16.0))
///             .modifier(Modifier::new().width(Dp(240.0)));
///     });
/// }
/// ```
#[tessera]
pub fn divider(
    orientation: Option<DividerOrientation>,
    color: Option<Color>,
    inset: Option<Dp>,
    modifier: Option<Modifier>,
) {
    let orientation = orientation.unwrap_or_default();
    let color = match color {
        Some(color) => color,
        None => use_context::<CupertinoTheme>()
            .map(|theme| theme.get())
            .unwrap_or_default()
            .separator_color(),
    };
    let inset = Dp(inset.unwrap_or(Dp::ZERO).0.max(0.0));
    layout(DividerLayout(orientation)).modifier(modifier.unwrap_or_default().push_draw(
        DividerDraw {
            orientation,
            color,
            inset,
        },
    ));
}
