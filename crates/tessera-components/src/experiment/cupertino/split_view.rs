//! Split views with a draggable divider between two panes.
//!
//! ## Usage
//!
//! Show a source list beside its detail, or an editor above its console.

use std::{cell::Cell, rc::Rc};

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    AxisConstraint, Color, ComputedData, Constraint, CursorEventContent, Dp, DrawModifierContent,
    DrawModifierContext, DrawModifierNode, LayoutPolicy, LayoutResult, MeasurementError, Modifier,
    PointerEventPass, PointerId, PointerInput, PointerInputModifierNode, PressKeyEventType, Px,
    PxPosition, RenderSlot, State,
    accesskit::Role,
    layout::{MeasureScope, Stack, layout},
    modifier::{CursorModifierExt as _, ModifierCapabilityExt as _},
    remember, tessera, use_context,
    winit::window::CursorIcon,
};

use crate::pipelines::perceptual_fill::PerceptualFillCommand;

use super::theme::CupertinoTheme;

#[cfg(test)]
#[path = "split_view_tests.rs"]
mod tests;

const DIVIDER: f64 = 1.0;
const DRAG_TARGET: f64 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone)]
struct SplitLayout {
    axis: SplitAxis,
    first: f64,
    min_first: f64,
    max_first: Option<f64>,
    min_second: f64,
    max_share: f64,
    reveal: f32,
    bounds: Rc<Cell<(f64, f64)>>,
}

impl PartialEq for SplitLayout {
    fn eq(&self, other: &Self) -> bool {
        self.axis == other.axis
            && self.first == other.first
            && self.min_first == other.min_first
            && self.max_first == other.max_first
            && self.min_second == other.min_second
            && self.max_share == other.max_share
            && self.reveal == other.reveal
            && Rc::ptr_eq(&self.bounds, &other.bounds)
    }
}

impl SplitLayout {
    fn extent_bounds(&self, total: Px) -> (f64, f64) {
        let total_dp = Dp::from_pixels_f32(total.to_f32()).0;
        let min_first = self.min_first.max(0.0);
        let min_second = self.min_second.max(0.0);
        let mut upper = (total_dp - DIVIDER - min_second).min(total_dp * self.max_share);
        if let Some(max_first) = self.max_first {
            upper = upper.min(max_first.max(min_first));
        }
        let max_available = (total_dp - DIVIDER).max(0.0);
        upper = upper.min(max_available).max(min_first.min(max_available));
        let lower = min_first.min(upper);
        (lower, upper)
    }

    fn uncollapsed_first_extent(&self, total: Px) -> Px {
        let (lower, upper) = self.extent_bounds(total);
        self.bounds.set((lower, upper));
        Px::from(Dp(self.first.clamp(lower, upper)))
    }
}

impl LayoutPolicy for SplitLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let width = parent.width.resolve_max().unwrap_or(Px::from(Dp(600.0)));
        let height = parent.height.resolve_max().unwrap_or(Px::from(Dp(400.0)));
        let horizontal = self.axis == SplitAxis::Horizontal;
        let total = if horizontal { width } else { height };
        let children = scope.children();
        let mut result = LayoutResult::new(ComputedData { width, height });

        let reveal = self.reveal.clamp(0.0, 1.0);
        if reveal <= 0.0 {
            self.extent_bounds(total);
            if let Some(&second_child) = children.get(1) {
                let constraint = if horizontal {
                    Constraint::new(AxisConstraint::exact(total), AxisConstraint::exact(height))
                } else {
                    Constraint::new(AxisConstraint::exact(width), AxisConstraint::exact(total))
                };
                second_child.measure(scope, &constraint)?;
                result.place_child(second_child, PxPosition::ZERO);
            }
            return Ok(result);
        }

        let full_first = self.uncollapsed_first_extent(total);
        let shown_first = if reveal >= 1.0 {
            full_first
        } else {
            Px((full_first.to_f32() * reveal).round() as i32).clamp(Px::ZERO, full_first)
        };
        let divider = Px::from(Dp(DIVIDER));
        let second = (total - shown_first - divider).max(Px::ZERO);
        let target = if reveal >= 1.0 {
            Px::from(Dp(DRAG_TARGET))
        } else {
            Px::ZERO
        };
        let target_start = shown_first + divider / 2 - target / 2;
        let first_offset = shown_first - full_first;
        let slots = [
            (first_offset, full_first),
            (shown_first + divider, second),
            (target_start, target),
        ];

        for (child, (offset, extent)) in children.into_iter().zip(slots) {
            let constraint = if horizontal {
                Constraint::new(AxisConstraint::exact(extent), AxisConstraint::exact(height))
            } else {
                Constraint::new(AxisConstraint::exact(width), AxisConstraint::exact(extent))
            };
            child.measure(scope, &constraint)?;
            let position = if horizontal {
                PxPosition::new(offset, Px::ZERO)
            } else {
                PxPosition::new(Px::ZERO, offset)
            };
            result.place_child(child, position);
        }
        Ok(result)
    }
}

struct DividerDrag {
    axis: SplitAxis,
    first: State<f64>,
    anchor: State<Option<(PointerId, f32, f64)>>,
    bounds: Rc<Cell<(f64, f64)>>,
}

impl PointerInputModifierNode for DividerDrag {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        if input.pass != PointerEventPass::Main {
            return;
        }
        let cursor_along = input.cursor_position_abs().map(|position| {
            if self.axis == SplitAxis::Horizontal {
                position.x
            } else {
                position.y
            }
        });
        let (lower, upper) = self.bounds.get();
        for change in input.pointer_changes.iter_mut() {
            let change_along = change
                .position()
                .map(|position| {
                    if self.axis == SplitAxis::Horizontal {
                        position.x
                    } else {
                        position.y
                    }
                })
                .or(cursor_along);
            let active = self.anchor.get();
            if change.is_consumed() {
                if active.is_some_and(|(pointer, _, _)| pointer == change.pointer_id) {
                    self.anchor.set(None);
                }
                continue;
            }
            match change.content {
                CursorEventContent::Pressed(PressKeyEventType::Left) => {
                    if active.is_none()
                        && let Some(along) = change_along
                    {
                        self.anchor.set(Some((
                            change.pointer_id,
                            along,
                            self.first.get().clamp(lower, upper),
                        )));
                        change.consume();
                    }
                }
                CursorEventContent::Released(PressKeyEventType::Left)
                | CursorEventContent::Cancelled(_) => {
                    if active.is_some_and(|(pointer, _, _)| pointer == change.pointer_id) {
                        self.anchor.set(None);
                        if matches!(
                            change.content,
                            CursorEventContent::Released(PressKeyEventType::Left)
                        ) {
                            change.consume();
                        }
                    }
                }
                _ => {}
            }
        }
        if let (Some((_, start, first)), Some(along)) = (self.anchor.get(), cursor_along) {
            let moved = Dp::from_pixels_f32(along - start).0;
            let clamped = (first + moved).clamp(lower, upper);
            if (self.first.get() - clamped).abs() > f64::EPSILON {
                self.first.set(clamped);
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct DividerLine(Color, SplitAxis);

impl DrawModifierNode for DividerLine {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: true,
                path: None,
                color: self.0,
                radii: [Dp::ZERO; 2],
                insets: {
                    let side = Dp((DRAG_TARGET - DIVIDER) / 2.0);
                    match self.1 {
                        SplitAxis::Horizontal => [Dp::ZERO, side, Dp::ZERO, side],
                        SplitAxis::Vertical => [side, Dp::ZERO, side, Dp::ZERO],
                    }
                },
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: None,
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

#[tessera]
pub(super) fn split(
    axis: SplitAxis,
    first: State<f64>,
    min: f64,
    collapsed: bool,
    first_pane: RenderSlot,
    second_pane: RenderSlot,
    max_first: Option<f64>,
    min_second: Option<f64>,
    max_share: Option<f64>,
    reveal: Option<f32>,
    modifier: Option<Modifier>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let color = theme.separator_color();
    let anchor = remember(|| None::<(PointerId, f32, f64)>);
    let bounds = remember(|| Rc::new(Cell::new((min, f64::INFINITY)))).get();
    let effective_reveal = match reveal {
        Some(value) => value.clamp(0.0, 1.0),
        None => {
            if collapsed {
                0.0
            } else {
                1.0
            }
        }
    };
    let interactive = !collapsed && effective_reveal >= 1.0;
    layout(SplitLayout {
        axis,
        first: first.get(),
        min_first: min,
        max_first,
        min_second: min_second.unwrap_or(min),
        max_share: max_share.unwrap_or(1.0),
        reveal: effective_reveal,
        bounds: bounds.clone(),
    })
    .modifier(modifier.unwrap_or_default().clip_to_bounds())
    .child(move || {
        pane(first_pane);
        pane(second_pane);
        divider(axis, first, anchor, bounds.clone(), color, interactive);
    });
}

#[tessera]
fn pane(content: RenderSlot) {
    layout(Stack)
        .modifier(Modifier::new().clip_to_bounds())
        .child(content);
}

#[tessera]
fn divider(
    axis: SplitAxis,
    first: State<f64>,
    anchor: State<Option<(PointerId, f32, f64)>>,
    bounds: Rc<Cell<(f64, f64)>>,
    color: Color,
    interactive: bool,
) {
    let mut modifier = Modifier::new()
        .push_draw(DividerLine(color, axis))
        .semantics(SemanticsArgs {
            role: Some(Role::Splitter),
            ..Default::default()
        });
    if interactive {
        modifier = modifier
            .push_pointer_input(DividerDrag {
                axis,
                first,
                anchor,
                bounds,
            })
            .hover_cursor_icon(match axis {
                SplitAxis::Horizontal => CursorIcon::ColResize,
                SplitAxis::Vertical => CursorIcon::RowResize,
            });
    }
    layout(Stack).modifier(modifier);
}

/// # h_split_view
///
/// Shows two panes side by side with a draggable divider between them.
///
/// ## Usage
///
/// Place a browser beside its preview, or a list beside its inspector.
///
/// ## Parameters
///
/// - `leading`, `trailing` — the two panes.
/// - `leading_width` — initial width of the leading pane; defaults to `200.0` dp.
/// - `min_leading` — minimum width of the leading pane; defaults to `60.0` dp.
/// - `max_leading` — optional maximum width of the leading pane.
/// - `min_trailing` — minimum width of the trailing pane; defaults to `60.0` dp.
/// - `modifier` — size and placement; the view fills the space its container offers.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{split_view::h_split_view, text::text};
/// use tessera_ui::{Dp, tessera};
///
/// #[tessera]
/// fn browser_split() {
///     h_split_view()
///         .leading_width(Dp(220.0))
///         .min_leading(Dp(140.0))
///         .max_leading(Dp(360.0))
///         .leading(|| {
///             text("Files");
///         })
///         .trailing(|| {
///             text("Preview");
///         });
/// }
/// ```
#[tessera]
pub fn h_split_view(
    leading: Option<RenderSlot>,
    trailing: Option<RenderSlot>,
    leading_width: Option<Dp>,
    min_leading: Option<Dp>,
    max_leading: Option<Dp>,
    min_trailing: Option<Dp>,
    modifier: Option<Modifier>,
) {
    let width = remember(|| leading_width.unwrap_or(Dp(200.0)).0);
    let leading_slot = match leading {
        Some(slot) => slot,
        None => RenderSlot::empty(),
    };
    let trailing_slot = match trailing {
        Some(slot) => slot,
        None => RenderSlot::empty(),
    };
    split(
        SplitAxis::Horizontal,
        width,
        min_leading.unwrap_or(Dp(60.0)).0,
        false,
        leading_slot,
        trailing_slot,
    )
    .max_first_optional(max_leading.map(|extent| extent.0))
    .min_second(min_trailing.unwrap_or(Dp(60.0)).0)
    .modifier_optional(modifier);
}

/// # v_split_view
///
/// Shows two panes stacked vertically with a draggable divider between them.
///
/// ## Usage
///
/// Place an editor above its console, or a message list above the open message.
///
/// ## Parameters
///
/// - `top`, `bottom` — the two panes.
/// - `top_height` — initial height of the top pane; defaults to `150.0` dp.
/// - `min_top` — minimum height of the top pane; defaults to `40.0` dp.
/// - `max_top` — optional maximum height of the top pane.
/// - `min_bottom` — minimum height of the bottom pane; defaults to `40.0` dp.
/// - `modifier` — size and placement; the view fills the space its container offers.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{split_view::v_split_view, text::text};
/// use tessera_ui::{Dp, tessera};
///
/// #[tessera]
/// fn editor_split() {
///     v_split_view()
///         .top_height(Dp(180.0))
///         .min_top(Dp(80.0))
///         .max_top(Dp(320.0))
///         .top(|| {
///             text("Editor");
///         })
///         .bottom(|| {
///             text("Console");
///         });
/// }
/// ```
#[tessera]
pub fn v_split_view(
    top: Option<RenderSlot>,
    bottom: Option<RenderSlot>,
    top_height: Option<Dp>,
    min_top: Option<Dp>,
    max_top: Option<Dp>,
    min_bottom: Option<Dp>,
    modifier: Option<Modifier>,
) {
    let height = remember(|| top_height.unwrap_or(Dp(150.0)).0);
    let top_slot = match top {
        Some(slot) => slot,
        None => RenderSlot::empty(),
    };
    let bottom_slot = match bottom {
        Some(slot) => slot,
        None => RenderSlot::empty(),
    };
    split(
        SplitAxis::Vertical,
        height,
        min_top.unwrap_or(Dp(40.0)).0,
        false,
        top_slot,
        bottom_slot,
    )
    .max_first_optional(max_top.map(|extent| extent.0))
    .min_second(min_bottom.unwrap_or(Dp(40.0)).0)
    .modifier_optional(modifier);
}
