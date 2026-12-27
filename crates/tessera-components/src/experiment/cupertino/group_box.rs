//! Titled card containers for related controls.
//!
//! ## Usage
//!
//! Organize settings, inspector sections, and related form controls inside a rounded surface.

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, ComputedData, Constraint, Dp,
    LayoutPolicy, LayoutResult, MeasurementError, Modifier, Px, PxPosition, RenderSlot,
    SemanticsModifierNode,
    accesskit::Role,
    layout::{MeasureScope, layout},
    modifier::ModifierCapabilityExt as _,
    provide_context, tessera, use_context,
};

use crate::{alignment::Alignment, boxed::boxed, modifier::ModifierExt as _, shape_def::Shape};

use super::{
    text::text,
    theme::{ContentColor, CupertinoIdiom, CupertinoTheme, TextStyle},
};

#[cfg(test)]
#[path = "group_box_tests.rs"]
mod tests;

const CARD_RADIUS: Dp = Dp(12.0);
const CARD_PADDING: f64 = 16.0;
const HEADER_SPACING: f64 = 10.0;
const TOUCH_CARD_RADIUS: Dp = Dp(8.0);
const TOUCH_CARD_PADDING: f64 = 18.0;
const TOUCH_HEADER_SPACING: f64 = 12.0;

struct GroupSemantics(Option<String>);

impl SemanticsModifierNode for GroupSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.role.get_or_insert(Role::Group);
        if node.label.is_none() {
            node.label = self.0.clone();
        }
        node.hide_descendants = false;
    }
}

#[tessera]
fn group_box_header(label: RenderSlot, style: TextStyle) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let ink = theme.primary_label_color(idiom);
    boxed()
        .alignment(Alignment::CenterStart)
        .modifier(Modifier::new().clip_to_bounds())
        .children(move || {
            provide_context(style, move || {
                provide_context(ContentColor(ink), move || {
                    label.render();
                });
            });
        });
}

#[tessera]
fn group_box_content(child: RenderSlot) {
    boxed()
        .alignment(Alignment::TopStart)
        .modifier(Modifier::new().clip_to_bounds())
        .children(move || {
            child.render();
        });
}

#[derive(Clone, Copy, PartialEq)]
struct GroupLayout {
    has_header: bool,
    custom_label: bool,
    padding: f64,
    header_spacing: f64,
}

impl LayoutPolicy for GroupLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let padding_total = Px::from(Dp(self.padding * 2.0));
        let mut result = LayoutResult::default();

        let header = if self.has_header {
            let available_height = parent
                .height
                .max
                .map(|max| (max - padding_total).max(Px::ZERO));
            let header_height = match (self.custom_label, available_height) {
                (false, Some(max)) => AxisConstraint::at_most(Px::from(Dp(22.0)).min(max)),
                (false, None) => AxisConstraint::at_most(Px::from(Dp(22.0))),
                (true, Some(max)) => AxisConstraint::at_most(max),
                (true, None) => AxisConstraint::new(Px::ZERO, None),
            };
            Some(children[0].measure(
                scope,
                &Constraint::new((parent.width - padding_total).without_min(), header_height),
            )?)
        } else {
            None
        };

        let header_block = header.map_or(Px::ZERO, |measured| {
            measured.height + Px::from(Dp(self.header_spacing))
        });
        let vertical_overhead = padding_total + header_block;
        let content = children[usize::from(self.has_header)];
        let mut content_width = parent.width - padding_total;
        if let Some(header) = header {
            content_width.min = content_width.clamp(header.width);
        }
        let measured = content.measure(
            scope,
            &Constraint::new(content_width, parent.height - vertical_overhead),
        )?;
        let inner_width = measured
            .width
            .max(header.map_or(Px::ZERO, |header| header.width));
        let width = parent.width.clamp(inner_width + padding_total);
        let height = parent.height.clamp(measured.height + vertical_overhead);
        let pad_px = Dp(self.padding).to_pixels_f32();

        if self.has_header {
            result.place_child(
                children[0],
                PxPosition::from_f32_xy(pad_px.min(width.to_f32()), pad_px.min(height.to_f32())),
            );
        }
        result.place_child(
            content,
            PxPosition::from_f32_xy(
                pad_px.min(width.to_f32()),
                (pad_px + header_block.to_f32()).min(height.to_f32()),
            ),
        );
        Ok(result.with_size(ComputedData { width, height }))
    }
}

/// # group_box
///
/// Groups related controls in a continuous rounded surface card with an optional internal header.
///
/// ## Usage
///
/// Organize settings, tables, or inspector controls inside a secondary surface card without
/// making the container itself focusable.
///
/// ## Parameters
///
/// - `title` — optional visible semibold header and default accessible group name.
/// - `label` — optional custom internal header content (such as an icon and title) rendered above
///   `child`; takes visual precedence over `title` while preserving `title` for accessibility.
/// - `modifier` — sizing, placement, and authored semantics.
/// - `child` — grouped content inside the card.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{group_box::group_box, toggle::toggle};
/// use tessera_ui::{remember, tessera};
/// # #[tessera]
/// # fn component() {
///
/// let email = remember(|| false);
/// group_box().title("Notifications").child(move || {
///     toggle(email.get()).label("Email").on_value_change(move |on| email.set(on));
/// });
/// # }
/// # tessera_ui::testing::UiTest::new().content(component).frame();
/// ```
#[tessera]
pub fn group_box(
    #[prop(into)] title: Option<String>,
    label: Option<RenderSlot>,
    modifier: Option<Modifier>,
    child: Option<RenderSlot>,
) {
    let title = title.filter(|title| !title.is_empty());
    let custom_label = label.is_some();
    let has_header = custom_label || title.is_some();
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let touch = idiom.is_touch();
    let header_style = if touch {
        TextStyle::headline()
    } else {
        TextStyle::subheadline_emphasized()
    };
    let (card_radius, card_padding, header_spacing) = if touch {
        (TOUCH_CARD_RADIUS, TOUCH_CARD_PADDING, TOUCH_HEADER_SPACING)
    } else {
        (CARD_RADIUS, CARD_PADDING, HEADER_SPACING)
    };
    let content = match child {
        Some(child) => child,
        None => RenderSlot::empty(),
    };

    layout(GroupLayout {
        has_header,
        custom_label,
        padding: card_padding,
        header_spacing,
    })
    .modifier(
        modifier
            .unwrap_or_default()
            .push_semantics(GroupSemantics(title.clone()))
            .background_with_shape(
                theme.secondary_system_background(),
                Shape::continuous_rounded_rectangle(card_radius),
            ),
    )
    .child(move || {
        if let Some(label) = label {
            group_box_header(label, header_style);
        } else if let Some(title) = &title {
            text(title.clone())
                .style(header_style)
                .single_line(true)
                .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }));
        }
        group_box_content(content);
    });
}
