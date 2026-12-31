//! Forms of labeled controls, grouped into sections.
//!
//! ## Usage
//!
//! Lay out settings and data entry with aligned labels or grouped section cards.

use std::{any::TypeId, cell::RefCell, rc::Rc};

use tessera_foundation::modifier::{ModifierExt as _, Padding, SemanticsArgs};
use tessera_ui::{
    AxisConstraint, Color, ComputedData, Constraint, Dp, DrawModifierContent, DrawModifierContext,
    DrawModifierNode, LayoutPolicy, LayoutResult, MeasurementError, Modifier, ParentDataMap,
    ParentDataModifierNode, Px, PxPosition, PxSize, RenderSlot, StatefulLayoutPolicy,
    accesskit::Role,
    layout::{LayoutChild, MeasureScope, layout},
    modifier::ModifierCapabilityExt as _,
    provide_context, remember, tessera, use_context,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    pipelines::{perceptual_fill::PerceptualFillCommand, shape::command::ShapeCommand},
    row::row,
    shape_def::{ResolvedShape, Shape},
    spacer::spacer,
};

use super::{
    text::text,
    theme::{ContentColor, CupertinoIdiom, CupertinoTheme, TextStyle},
};

#[cfg(test)]
#[path = "form_tests.rs"]
mod tests;

const COLUMNS_STACK_BREAKPOINT: Dp = Dp(320.0);
const COLUMN_GAP: Dp = Dp(8.0);
const COLUMN_ROW_VERTICAL_PADDING: Dp = Dp(4.0);
const STACKED_LABEL_GAP: Dp = Dp(4.0);
const STACKED_ROW_GAP: Dp = Dp(10.0);
const GROUPED_HORIZONTAL_INSET: Dp = Dp(16.0);
const TOUCH_GROUPED_HORIZONTAL_INSET: Dp = Dp(20.0);

/// The appearance and layout arrangement of a [`form`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FormStyle {
    /// Uses grouped cards on touch idioms and aligned columns on desktop.
    #[default]
    Automatic,
    /// Trailing-aligned labels in a leading column beside their controls, stacking when narrow.
    Columns,
    /// Sections in continuous rounded cards with leading labels, trailing controls, and dividers.
    Grouped,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FormContext {
    grouped: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FormSectionCardContext;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FormItemRole {
    Label,
    Control,
    SectionHeader,
    SectionFooter,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FormItemParentData(FormItemRole);

impl ParentDataModifierNode for FormItemParentData {
    fn apply_parent_data(&self, data: &mut ParentDataMap) {
        data.insert(TypeId::of::<FormItemRole>(), Box::new(self.0));
    }

    fn equivalent(&self, other: &dyn ParentDataModifierNode) -> bool {
        (other as &dyn std::any::Any)
            .downcast_ref::<Self>()
            .is_some_and(|other| self == other)
    }
}

enum ColumnEntry {
    Pair(LayoutChild, LayoutChild),
    Single(LayoutChild, Option<FormItemRole>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ColumnsFormLayout;

impl LayoutPolicy for ColumnsFormLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        if children.is_empty() {
            return Ok(LayoutResult::new(ComputedData {
                width: parent.width.resolve_min(),
                height: parent.height.resolve_min(),
            }));
        }

        let mut entries = Vec::with_capacity(children.len());
        let mut index = 0;
        while index < children.len() {
            let role = children[index].parent_data::<FormItemRole>(scope);
            if role == Some(FormItemRole::Label)
                && index + 1 < children.len()
                && children[index + 1].parent_data::<FormItemRole>(scope)
                    == Some(FormItemRole::Control)
            {
                entries.push(ColumnEntry::Pair(children[index], children[index + 1]));
                index += 2;
            } else {
                entries.push(ColumnEntry::Single(children[index], role));
                index += 1;
            }
        }

        let max_width = parent.width.resolve_max();
        let stacked = max_width.is_some_and(|width| width < Px::from(COLUMNS_STACK_BREAKPOINT));
        let unbounded_height = AxisConstraint::new(Px::ZERO, None);
        let mut result = LayoutResult::default();
        let mut y = Px::ZERO;
        let mut content_width = Px::ZERO;

        if stacked {
            let child_constraint =
                Constraint::new(AxisConstraint::new(Px::ZERO, max_width), unbounded_height);
            for entry in entries {
                match entry {
                    ColumnEntry::Pair(label, control) => {
                        if y > Px::ZERO {
                            y += Px::from(STACKED_ROW_GAP);
                        }
                        let label_size = label.measure(scope, &child_constraint)?.size();
                        result.place_child(label, PxPosition::new(Px::ZERO, y));
                        content_width = content_width.max(label_size.width);
                        y += label_size.height + Px::from(STACKED_LABEL_GAP);

                        let control_size = control.measure(scope, &child_constraint)?.size();
                        result.place_child(control, PxPosition::new(Px::ZERO, y));
                        content_width = content_width.max(control_size.width);
                        y += control_size.height;
                    }
                    ColumnEntry::Single(child, role) => {
                        if y > Px::ZERO {
                            y += Px::from(Dp(if role == Some(FormItemRole::SectionHeader) {
                                12.0
                            } else {
                                6.0
                            }));
                        }
                        let size = child.measure(scope, &child_constraint)?.size();
                        result.place_child(child, PxPosition::new(Px::ZERO, y));
                        content_width = content_width.max(size.width);
                        y += size.height;
                    }
                }
            }
        } else {
            let label_max = max_width.map(|width| (width - Px::from(Dp(80.0))).max(Px::ZERO));
            let label_constraint =
                Constraint::new(AxisConstraint::new(Px::ZERO, label_max), unbounded_height);
            let mut label_sizes = Vec::with_capacity(entries.len());
            let mut label_column_width = Px::ZERO;
            for entry in &entries {
                if let ColumnEntry::Pair(label, _) = entry {
                    let measured = label.measure(scope, &label_constraint)?.size();
                    label_column_width = label_column_width.max(measured.width);
                    label_sizes.push(measured);
                }
            }

            let gap = Px::from(COLUMN_GAP);
            let row_padding = Px::from(COLUMN_ROW_VERTICAL_PADDING);
            let control_x = if label_column_width > Px::ZERO {
                label_column_width + gap
            } else {
                Px::ZERO
            };
            let control_max = max_width.map(|width| (width - control_x).max(Px::ZERO));
            let control_constraint =
                Constraint::new(AxisConstraint::new(Px::ZERO, control_max), unbounded_height);
            let single_constraint =
                Constraint::new(AxisConstraint::new(Px::ZERO, max_width), unbounded_height);

            let mut pair_index = 0;
            for entry in entries {
                match entry {
                    ColumnEntry::Pair(label, control) => {
                        let label_size = label_sizes[pair_index];
                        pair_index += 1;
                        let control_size = control.measure(scope, &control_constraint)?.size();
                        let row_height =
                            label_size.height.max(control_size.height) + row_padding * 2;
                        result.place_child(
                            label,
                            PxPosition::new(
                                label_column_width - label_size.width,
                                y + (row_height - label_size.height) / 2,
                            ),
                        );
                        result.place_child(
                            control,
                            PxPosition::new(control_x, y + (row_height - control_size.height) / 2),
                        );
                        content_width = content_width.max(control_x + control_size.width);
                        y += row_height;
                    }
                    ColumnEntry::Single(child, role) => {
                        if role == Some(FormItemRole::SectionHeader) && y > Px::ZERO {
                            y += Px::from(Dp(10.0));
                        } else if role == Some(FormItemRole::SectionFooter) && y > Px::ZERO {
                            y += Px::from(Dp(4.0));
                        }
                        let size = child.measure(scope, &single_constraint)?.size();
                        result.place_child(child, PxPosition::new(Px::ZERO, y));
                        content_width = content_width.max(size.width);
                        y += size.height;
                        if role == Some(FormItemRole::SectionHeader) {
                            y += Px::from(Dp(4.0));
                        }
                    }
                }
            }
        }

        Ok(result.with_size(ComputedData {
            width: parent.width.clamp(content_width),
            height: parent.height.clamp(y),
        }))
    }
}

#[derive(Clone, Default)]
struct SharedSeparators(Rc<RefCell<Vec<Px>>>);

impl PartialEq for SharedSeparators {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, PartialEq)]
struct GroupedCardLayout {
    min_row_height: Dp,
    horizontal_inset: Dp,
    separators: SharedSeparators,
}

impl LayoutPolicy for GroupedCardLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self.min_row_height == other.min_row_height
            && self.horizontal_inset == other.horizontal_inset
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other)
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        if children.is_empty() {
            if !scope.is_intrinsic() {
                self.separators.0.borrow_mut().clear();
            }
            return Ok(LayoutResult::new(ComputedData {
                width: parent.width.resolve_min(),
                height: parent.height.resolve_min(),
            }));
        }

        let inset_px = Px::from(self.horizontal_inset);
        let horizontal_pad = inset_px * 2;
        let child_width = match parent.width.resolve_max() {
            Some(max) => AxisConstraint::exact((max - horizontal_pad).max(Px::ZERO)),
            None => AxisConstraint::new((parent.width.min - horizontal_pad).max(Px::ZERO), None),
        };
        let child_constraint = Constraint::new(child_width, AxisConstraint::new(Px::ZERO, None));
        let min_row_px = Px::from(self.min_row_height);
        let rule_threshold = Px::from(Dp(2.0));

        let mut measured = Vec::with_capacity(children.len());
        let mut max_child_width = Px::ZERO;
        for child in &children {
            let size = child.measure(scope, &child_constraint)?.size();
            max_child_width = max_child_width.max(size.width);
            measured.push(size);
        }

        let mut result = LayoutResult::default();
        let mut separator_ys = Vec::with_capacity(children.len().saturating_sub(1));
        let mut y = Px::ZERO;
        for (index, (child, size)) in children.into_iter().zip(&measured).enumerate() {
            let is_rule = size.height <= rule_threshold;
            let slot_height = if is_rule {
                size.height
            } else {
                size.height.max(min_row_px)
            };
            result.place_child(
                child,
                PxPosition::new(inset_px, y + (slot_height - size.height) / 2),
            );
            y += slot_height;
            if index + 1 < measured.len() && !is_rule && measured[index + 1].height > rule_threshold
            {
                separator_ys.push(y);
            }
        }

        if !scope.is_intrinsic() {
            *self.separators.0.borrow_mut() = separator_ys;
        }

        let desired_width = parent
            .width
            .resolve_max()
            .unwrap_or(max_child_width + horizontal_pad);
        Ok(result.with_size(ComputedData {
            width: parent.width.clamp(desired_width),
            height: parent.height.clamp(y),
        }))
    }
}

#[derive(Clone, PartialEq)]
struct GroupedCardDraw {
    fill: Color,
    border_color: Color,
    border_width: Dp,
    separator_color: Color,
    separator_inset: Dp,
    symmetric_separator: bool,
    radius: Dp,
    separators: SharedSeparators,
}

impl DrawModifierNode for GroupedCardDraw {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let shape = Shape::continuous_rounded_rectangle(self.radius);
        let computed = {
            let mut metadata = context.render_input.metadata_mut();
            let size = metadata.computed_data().unwrap_or(ComputedData::ZERO);
            if size.width > Px::ZERO && size.height > Px::ZERO && self.fill.a > 0.0 {
                let px_size = PxSize::new(size.width, size.height);
                if let ResolvedShape::Rounded {
                    corner_radii,
                    corner_g2,
                } = shape.resolve_for_size(px_size)
                {
                    metadata
                        .fragment_mut()
                        .push_draw_command(ShapeCommand::Rect {
                            color: self.fill,
                            corner_radii,
                            corner_g2,
                        });
                }
            }
            size
        };

        content.draw(context.render_input);

        if computed.width <= Px::ZERO || computed.height <= Px::ZERO {
            return;
        }
        let mut metadata = context.render_input.metadata_mut();
        let total_height_dp = Dp::from_pixels_f32(computed.height.to_f32());
        if self.separator_color.a > 0.0 {
            let hairline = if self.symmetric_separator {
                Dp::from_pixels_f32(1.0)
            } else {
                Dp(0.5)
            };
            let right_inset = if self.symmetric_separator {
                self.separator_inset
            } else {
                Dp::ZERO
            };
            for &sep_y in self.separators.0.borrow().iter() {
                let top = Dp((Dp::from_pixels_f32(sep_y.to_f32()).0 - hairline.0 * 0.5).max(0.0));
                let bottom = Dp((total_height_dp.0 - top.0 - hairline.0).max(0.0));
                metadata
                    .fragment_mut()
                    .push_draw_command(PerceptualFillCommand {
                        outline_width: Dp::ZERO,
                        snap_to_pixels: false,
                        path: None,
                        color: self.separator_color,
                        radii: [Dp::ZERO; 2],
                        insets: [top, right_inset, bottom, self.separator_inset],
                        clip_radius: None,
                        line: None,
                        edge_smoothness: 1.0,
                        stroke: None,
                        gradient: None,
                    });
            }
        }
        if self.border_width.0 > 0.0 && self.border_color.a > 0.0 {
            let px_size = PxSize::new(computed.width, computed.height);
            if let ResolvedShape::Rounded {
                corner_radii,
                corner_g2,
            } = shape.resolve_for_size(px_size)
            {
                metadata
                    .fragment_mut()
                    .push_draw_command(ShapeCommand::OutlinedRect {
                        color: self.border_color,
                        corner_radii,
                        corner_g2,
                        border_width: self.border_width.to_pixels_f32(),
                    });
            }
        }
    }
}

/// # form
///
/// Lays out labeled controls with aligned labels or grouped section cards.
///
/// ## Usage
///
/// Build settings panes and data entry forms from [`labeled_content`] rows and [`form_section`]s.
///
/// ## Parameters
///
/// - `content` — the form's [`labeled_content`] rows and [`form_section`]s.
/// - `style` — columns or grouped section cards; defaults to [`FormStyle::Automatic`].
/// - `modifier` — size and placement.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     form::{form, labeled_content},
///     text_field::text_field,
///     toggle::toggle,
/// };
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
///
/// form().content(|| {
///     labeled_content("Name").content(|| {
///         text_field().placeholder("Full name");
///     });
///     labeled_content("Updates").content(|| {
///         toggle(true).label("Install automatically");
///     });
/// });
/// # }
/// # tessera_ui::testing::UiTest::new().content(component).frame();
/// ```
#[tessera]
pub fn form(content: Option<RenderSlot>, style: Option<FormStyle>, modifier: Option<Modifier>) {
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let grouped = match style.unwrap_or_default() {
        FormStyle::Automatic => idiom.is_touch(),
        FormStyle::Columns => false,
        FormStyle::Grouped => true,
    };
    let content = match content {
        Some(content) => content,
        None => RenderSlot::empty(),
    };
    let form_modifier = modifier.unwrap_or_default().semantics(SemanticsArgs {
        role: Some(Role::Form),
        ..Default::default()
    });
    provide_context(FormContext { grouped }, move || {
        if grouped {
            column()
                .modifier(form_modifier.clone())
                .children_shared(content);
        } else {
            layout(ColumnsFormLayout)
                .modifier(form_modifier.clone())
                .child(content);
        }
    });
}

/// # labeled_content
///
/// Shows a control or read-only value beside its label.
///
/// ## Usage
///
/// Label each field, toggle, or summary value in a [`form`]. Unstyled [`text`] inside `content`
/// inherits [`CupertinoTheme::secondary_label_color`].
///
/// ## Parameters
///
/// - `label` — the row's label.
/// - `content` — the trailing control or value.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     form::{form, labeled_content},
///     text::text,
/// };
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
///
/// form().content(|| {
///     labeled_content("Resolution").content(|| {
///         text("3840 × 2160 @ 120 Hz");
///     });
/// });
/// # }
/// # tessera_ui::testing::UiTest::new().content(component).frame();
/// ```
#[tessera]
pub fn labeled_content(#[prop(into)] label: String, content: Option<RenderSlot>) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let form_ctx = use_context::<FormContext>().map(|ctx| ctx.get());
    let in_section_card = use_context::<FormSectionCardContext>().is_some();
    let touch = idiom.is_touch();
    let label_color = theme.primary_label_color(idiom);
    let secondary_color = theme.secondary_label_color();
    let label_style = if touch {
        TextStyle::body()
    } else {
        TextStyle::default()
    };
    let content = match content {
        Some(content) => content,
        None => RenderSlot::empty(),
    };

    match form_ctx {
        Some(FormContext { grouped: false }) => {
            text(label)
                .style(label_style)
                .color(label_color)
                .single_line(true)
                .modifier(
                    Modifier::new().push_parent_data(FormItemParentData(FormItemRole::Label)),
                );
            boxed()
                .alignment(Alignment::CenterStart)
                .modifier(
                    Modifier::new().push_parent_data(FormItemParentData(FormItemRole::Control)),
                )
                .children(move || {
                    provide_context(label_style, move || {
                        provide_context(ContentColor(secondary_color), move || {
                            content.render();
                        });
                    });
                });
        }
        Some(FormContext { grouped: true }) => {
            let min_height = if touch { Dp(52.0) } else { Dp(32.0) };
            let horizontal = if in_section_card {
                Dp::ZERO
            } else if touch {
                TOUCH_GROUPED_HORIZONTAL_INSET
            } else {
                GROUPED_HORIZONTAL_INSET
            };
            let vertical = if touch { Dp(12.0) } else { Dp(6.0) };
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .default_min_size(Dp::ZERO, min_height)
                        .padding_symmetric(horizontal, vertical),
                )
                .children(move || {
                    text(label.clone())
                        .style(label_style)
                        .color(label_color)
                        .single_line(true);
                    spacer().modifier(Modifier::new().width(Dp(12.0)));
                    spacer().modifier(Modifier::new().weight(1.0));
                    provide_context(label_style, move || {
                        provide_context(ContentColor(secondary_color), move || {
                            content.render();
                        });
                    });
                });
        }
        None => {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .padding_symmetric(Dp::ZERO, Dp(4.0)),
                )
                .children(move || {
                    text(label.clone())
                        .style(label_style)
                        .color(label_color)
                        .single_line(true);
                    spacer().modifier(Modifier::new().width(COLUMN_GAP));
                    provide_context(label_style, move || {
                        provide_context(ContentColor(secondary_color), move || {
                            content.render();
                        });
                    });
                });
        }
    }
}

/// # form_section
///
/// Groups related rows of a [`form`] with an optional natural-case header and footer.
///
/// ## Usage
///
/// Separate a settings pane into groups such as Connectivity, Display, and Privacy.
///
/// ## Parameters
///
/// - `header` — optional natural-case header text above the section.
/// - `content` — the section's rows.
/// - `footer` — optional supporting footnote text below the section.
/// - `footer_slot` — optional custom footer content below the section; takes precedence over
///   `footer` when both are set.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     form::{FormStyle, form, form_section, labeled_content},
///     toggle::toggle,
/// };
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
///
/// form().style(FormStyle::Grouped).content(|| {
///     form_section()
///         .header("Notifications")
///         .footer("Alerts appear on the Lock Screen.")
///         .content(|| {
///             labeled_content("Sounds").content(|| {
///                 toggle(true);
///             });
///         });
/// });
/// # }
/// # tessera_ui::testing::UiTest::new().content(component).frame();
/// ```
#[tessera]
pub fn form_section(
    #[prop(into)] header: Option<String>,
    content: Option<RenderSlot>,
    #[prop(into)] footer: Option<String>,
    footer_slot: Option<RenderSlot>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let touch = idiom.is_touch();
    let grouped = match use_context::<FormContext>() {
        Some(ctx) => ctx.get().grouped,
        None => touch,
    };
    let header = header.filter(|header| !header.is_empty());
    let footer = footer.filter(|footer| !footer.is_empty());
    let secondary = theme.secondary_label_color();
    let header_style = if touch {
        TextStyle::headline()
    } else {
        TextStyle {
            font_size: Dp(13.0),
            line_height: Dp(16.0),
            font_weight: 600,
            ..Default::default()
        }
    };
    let content = match content {
        Some(content) => content,
        None => RenderSlot::empty(),
    };

    if grouped {
        let horizontal_inset = if touch {
            TOUCH_GROUPED_HORIZONTAL_INSET
        } else {
            GROUPED_HORIZONTAL_INSET
        };
        let radius = if touch { Dp(26.0) } else { Dp(12.0) };
        let min_row_height = if touch { Dp(52.0) } else { Dp(32.0) };
        let border_width = if touch { Dp::ZERO } else { Dp(0.5) };
        let separators = remember(SharedSeparators::default).get();
        let card_fill = theme.secondary_system_grouped_background();
        let separator_color = theme.separator_color();
        column()
            .modifier(
                Modifier::new()
                    .fill_max_width()
                    .padding_symmetric(Dp::ZERO, Dp(if touch { 10.0 } else { 8.0 })),
            )
            .children(move || {
                if let Some(header) = header.clone() {
                    text(header.clone())
                        .style(header_style)
                        .color(secondary)
                        .modifier(
                            Modifier::new()
                                .padding(Padding {
                                    left: horizontal_inset,
                                    right: horizontal_inset,
                                    bottom: Dp(if touch { 7.0 } else { 6.0 }),
                                    ..Default::default()
                                })
                                .semantics(SemanticsArgs {
                                    role: Some(Role::Heading),
                                    label: Some(header),
                                    ..Default::default()
                                }),
                        );
                }

                grouped_section_card(
                    min_row_height,
                    horizontal_inset,
                    touch,
                    card_fill,
                    separator_color,
                    border_width,
                    radius,
                    separators.clone(),
                    content,
                );

                if let Some(footer_slot) = footer_slot {
                    boxed()
                        .alignment(Alignment::TopStart)
                        .modifier(Modifier::new().padding(Padding {
                            left: horizontal_inset,
                            right: horizontal_inset,
                            top: Dp(6.0),
                            ..Default::default()
                        }))
                        .children(move || {
                            provide_context(TextStyle::footnote(), move || {
                                provide_context(ContentColor(secondary), move || {
                                    footer_slot.render();
                                });
                            });
                        });
                } else if let Some(footer) = footer.clone() {
                    text(footer)
                        .style(TextStyle::footnote())
                        .color(secondary)
                        .modifier(Modifier::new().padding(Padding {
                            left: horizontal_inset,
                            right: horizontal_inset,
                            top: Dp(6.0),
                            ..Default::default()
                        }));
                }
            });
    } else {
        if let Some(header) = header {
            text(header.clone())
                .style(header_style)
                .color(secondary)
                .modifier(
                    Modifier::new()
                        .push_parent_data(FormItemParentData(FormItemRole::SectionHeader))
                        .semantics(SemanticsArgs {
                            role: Some(Role::Heading),
                            label: Some(header),
                            ..Default::default()
                        }),
                );
        }
        content.render();
        if let Some(footer_slot) = footer_slot {
            boxed()
                .alignment(Alignment::TopStart)
                .modifier(
                    Modifier::new()
                        .push_parent_data(FormItemParentData(FormItemRole::SectionFooter)),
                )
                .children(move || {
                    provide_context(TextStyle::footnote(), move || {
                        provide_context(ContentColor(secondary), move || {
                            footer_slot.render();
                        });
                    });
                });
        } else if let Some(footer) = footer {
            text(footer)
                .style(TextStyle::footnote())
                .color(secondary)
                .modifier(
                    Modifier::new()
                        .push_parent_data(FormItemParentData(FormItemRole::SectionFooter)),
                );
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn grouped_section_card(
    min_row_height: Dp,
    horizontal_inset: Dp,
    symmetric_separator: bool,
    card_fill: Color,
    separator_color: Color,
    border_width: Dp,
    radius: Dp,
    separators: SharedSeparators,
    content: RenderSlot,
) {
    layout(StatefulLayoutPolicy(GroupedCardLayout {
        min_row_height,
        horizontal_inset,
        separators: separators.clone(),
    }))
    .draw(GroupedCardDraw {
        fill: card_fill,
        border_color: separator_color,
        border_width,
        separator_color,
        separator_inset: horizontal_inset,
        symmetric_separator,
        radius,
        separators,
    })
    .modifier(Modifier::new().fill_max_width())
    .child(move || {
        provide_context(FormSectionCardContext, move || {
            content.render();
        });
    });
}
