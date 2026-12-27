//! Views that explain why content is unavailable.
//!
//! ## Usage
//!
//! Show an empty search result, an empty mailbox, or a missing connection.

use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, Color, ComputedData, Constraint, Dp,
    LayoutPolicy, LayoutResult, MeasurementError, Modifier, Px, PxPosition, RenderSlot,
    SemanticsModifierNode,
    accesskit::Role,
    layout::{MeasureScope, layout},
    modifier::ModifierCapabilityExt as _,
    provide_context, tessera, use_context,
};

use crate::{
    alignment::{CrossAxisAlignment, MainAxisAlignment},
    column::column,
    spacer::spacer,
};

use super::{
    text::text,
    theme::{ContentColor, CupertinoIdiom, CupertinoTheme, TextStyle},
};

#[cfg(test)]
#[path = "content_unavailable_view_tests.rs"]
mod tests;

#[derive(Clone, PartialEq)]
struct UnavailableViewSemantics {
    label: String,
    description: Option<String>,
}

impl SemanticsModifierNode for UnavailableViewSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.role = Some(Role::Group);
        node.label = Some(self.label.clone());
        if let Some(description) = &self.description {
            node.description = Some(description.clone());
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct UnavailableActionsLayout;

impl LayoutPolicy for UnavailableActionsLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let child_constraint =
            Constraint::new(parent.width.without_min(), parent.height.without_min());
        let children = scope.children();
        let mut sizes = Vec::with_capacity(children.len());
        let mut total_height = Px::ZERO;
        let mut max_width = Px::ZERO;
        for &child in &children {
            let measured = child.measure(scope, &child_constraint)?;
            total_height += measured.height;
            max_width = max_width.max(measured.width);
            sizes.push((child, measured.size()));
        }
        let width = parent.width.clamp(max_width);
        let height = parent.height.clamp(total_height);
        let mut result = LayoutResult::with_capacity(ComputedData { width, height }, sizes.len());
        let mut y = Px::ZERO;
        for (child, size) in sizes {
            result.place_child(child, PxPosition::new((width - size.width) / 2, y));
            y += size.height;
        }
        Ok(result)
    }
}

#[tessera]
fn unavailable_icon(icon: RenderSlot, color: Color) {
    let icon_style = TextStyle {
        font_size: Dp(42.0),
        line_height: Dp(48.0),
        font_weight: 400,
        ..Default::default()
    };
    provide_context(icon_style, move || {
        provide_context(ContentColor(color), move || {
            icon.render();
        });
    });
}

#[tessera]
fn unavailable_actions(actions: RenderSlot) {
    layout(UnavailableActionsLayout).child(actions);
}

/// # content_unavailable_view
///
/// Explains that content is unavailable, with an optional symbol, description, and recovery
/// actions.
///
/// ## Usage
///
/// Show an empty search result, an empty trace list, or a missing connection in place of content.
///
/// ## Parameters
///
/// - `title` — short statement of what is missing.
/// - `icon` — optional symbol above the title, inheriting `42 dp` secondary-label styling.
/// - `description` — optional explanation or suggestion below the title, wrapped at `360 dp`.
/// - `actions` — optional recovery controls centered below the description.
/// - `modifier` — size and placement; the view centers itself in the space offered.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     button::button,
///     content_unavailable_view::content_unavailable_view,
///     text::text,
/// };
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn empty_traces() {
///     content_unavailable_view("No Recorded Trace Snapshots")
///         .icon(|| {
///             text("⌘");
///         })
///         .description(
///             "Capture a GPU frame trace or import a reference bundle to compare layout geometry.",
///         )
///         .actions(|| {
///             button("Start Capture");
///         });
/// }
/// ```
#[tessera]
pub fn content_unavailable_view(
    #[prop(into)] title: String,
    icon: Option<RenderSlot>,
    #[prop(into)] description: Option<String>,
    actions: Option<RenderSlot>,
    modifier: Option<Modifier>,
) {
    let theme = use_context::<CupertinoTheme>()
        .map(|theme| theme.get())
        .unwrap_or_default();
    let idiom = use_context::<CupertinoIdiom>()
        .map(|idiom| idiom.get())
        .unwrap_or_default();
    let title_color = theme.primary_label_color(idiom);
    let secondary_color = theme.secondary_label_color();
    let description_style = if idiom.is_touch() {
        TextStyle::callout()
    } else {
        TextStyle::subheadline()
    };
    let visible_description = description.clone().filter(|value| !value.is_empty());
    column()
        .main_axis_alignment(MainAxisAlignment::Center)
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(modifier.unwrap_or_default().fill_max_size().push_semantics(
            UnavailableViewSemantics {
                label: title.clone(),
                description,
            },
        ))
        .children(move || {
            if let Some(icon) = icon {
                unavailable_icon(icon, secondary_color);
                spacer().modifier(Modifier::new().height(Dp(18.0)));
            }
            text(title.clone())
                .style(TextStyle::title2_emphasized())
                .color(title_color);
            if let Some(description) = visible_description.clone() {
                spacer().modifier(Modifier::new().height(Dp(8.0)));
                text(description)
                    .style(description_style)
                    .color(secondary_color)
                    .modifier(Modifier::new().size_in(None, Some(Dp(360.0)), None, None));
            }
            if let Some(actions) = actions {
                spacer().modifier(Modifier::new().height(Dp(20.0)));
                unavailable_actions(actions);
            }
        });
}
