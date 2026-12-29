//! Lists of rows with optional selection.
//!
//! ## Usage
//!
//! Show messages, files, settings, or a sidebar of destinations in rows.

use std::{cell::RefCell, rc::Rc, time::Duration};

use tessera_foundation::modifier::{
    ClickableArgs, InteractionState, ModifierExt as _, Padding, SemanticsArgs,
};
use tessera_ui::{
    AxisConstraint, Callback, CallbackWith, Color, ComputedData, Constraint, Dp,
    DrawModifierContent, DrawModifierContext, DrawModifierNode, FocusDirection, FocusRequester,
    FocusState, FocusTraversalPolicy, LayoutPolicy, LayoutResult, MeasurementError, Modifier, Px,
    PxPosition, PxSize, RenderSlot, SemanticsModifierNode, StatefulLayoutPolicy,
    accesskit::Role,
    focus, launch,
    layout::{MeasureScope, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    provide_context, remember, tessera, use_context,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    animation::animate_to,
    boxed::boxed,
    column::column,
    modifier::ModifierExt as _,
    pipelines::{perceptual_fill::PerceptualFillCommand, shape::command::ShapeCommand},
    row::row,
    shape_def::{ResolvedShape, Shape},
};

use super::{
    motion::{Eased, mix},
    scroll_view::scroll_view,
    text::text,
    theme::{AccentColor, ContentColor, CupertinoIdiom, CupertinoTheme, TextStyle},
};

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;

const INSET_GROUPED_RADIUS: Dp = Dp(26.0);
const INSET_GROUPED_HORIZONTAL: Dp = Dp(16.0);

/// The appearance of a [`list`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ListStyle {
    /// Uses [`ListStyle::InsetGrouped`] on touch idioms and [`ListStyle::Inset`] on desktop.
    #[default]
    Automatic,
    /// Rows edge to edge, with rectangular selection.
    Plain,
    /// Rows inset from the edges, with rounded selection.
    Inset,
    /// Sections in continuous rounded cards over the grouped background, with inset dividers.
    InsetGrouped,
    /// An inset list inside a hairline border.
    Bordered,
    /// A source list for a window's sidebar, with capsule selection and no opaque background.
    Sidebar,
}

#[derive(Clone, Copy, PartialEq)]
struct ListContext {
    selection: Option<usize>,
    on_select: Option<CallbackWith<usize>>,
    style: ListStyle,
    alternating: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ListSectionCardContext;

#[derive(Clone, Default)]
struct SharedSeparators(Rc<RefCell<Vec<Px>>>);

impl PartialEq for SharedSeparators {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, PartialEq)]
struct SectionCardLayout {
    separators: SharedSeparators,
}

impl LayoutPolicy for SectionCardLayout {
    fn measure_eq(&self, _other: &Self) -> bool {
        true
    }

    fn placement_eq(&self, _other: &Self) -> bool {
        true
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

        let child_width = match parent.width.resolve_max() {
            Some(max) => AxisConstraint::exact(max),
            None => AxisConstraint::new(parent.width.min, None),
        };
        let child_constraint = Constraint::new(child_width, AxisConstraint::new(Px::ZERO, None));
        let rule_threshold = Px::from(Dp(2.0));

        let mut measured = Vec::with_capacity(children.len());
        let mut max_width = Px::ZERO;
        for child in &children {
            let size = child.measure(scope, &child_constraint)?.size();
            max_width = max_width.max(size.width);
            measured.push(size);
        }

        let mut result = LayoutResult::default();
        let mut separator_ys = Vec::with_capacity(children.len().saturating_sub(1));
        let mut y = Px::ZERO;
        for (index, (child, size)) in children.into_iter().zip(&measured).enumerate() {
            result.place_child(child, PxPosition::new(Px::ZERO, y));
            y += size.height;
            if index + 1 < measured.len()
                && size.height > rule_threshold
                && measured[index + 1].height > rule_threshold
            {
                separator_ys.push(y);
            }
        }

        if !scope.is_intrinsic() {
            *self.separators.0.borrow_mut() = separator_ys;
        }

        Ok(result.with_size(ComputedData {
            width: parent
                .width
                .clamp(parent.width.resolve_max().unwrap_or(max_width)),
            height: parent.height.clamp(y),
        }))
    }
}

#[derive(Clone, PartialEq)]
struct SectionCardDraw {
    fill: Color,
    separator_color: Color,
    separator_inset: Dp,
    radius: Dp,
    separators: SharedSeparators,
}

impl DrawModifierNode for SectionCardDraw {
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

        if computed.width <= Px::ZERO
            || computed.height <= Px::ZERO
            || self.separator_color.a <= 0.0
        {
            return;
        }
        let mut metadata = context.render_input.metadata_mut();
        let total_height_dp = Dp::from_pixels_f32(computed.height.to_f32());
        for &sep_y in self.separators.0.borrow().iter() {
            let top = Dp((Dp::from_pixels_f32(sep_y.to_f32()).0 - 0.25).max(0.0));
            let bottom = Dp((total_height_dp.0 - top.0 - 0.5).max(0.0));
            metadata
                .fragment_mut()
                .push_draw_command(PerceptualFillCommand {
                    outline_width: Dp::ZERO,
                    snap_to_pixels: false,
                    path: None,
                    color: self.separator_color,
                    radii: [Dp::ZERO; 2],
                    insets: [top, Dp::ZERO, bottom, self.separator_inset],
                    clip_radius: None,
                    line: None,
                    edge_smoothness: 1.0,
                    stroke: None,
                    gradient: None,
                });
        }
    }
}

fn resolve_style(style: ListStyle, idiom: CupertinoIdiom) -> ListStyle {
    match style {
        ListStyle::Automatic => {
            if idiom.is_touch() {
                ListStyle::InsetGrouped
            } else {
                ListStyle::Inset
            }
        }
        other => other,
    }
}

/// # list
///
/// Shows rows in a scrolling list, with optional single selection.
///
/// ## Usage
///
/// Present mail, files, settings, or sidebar destinations that people browse and select.
///
/// ## Parameters
///
/// - `content` — the list's [`list_row`]s and [`list_section`]s.
/// - `selection`, `on_select` — tag of the selected row and requested changes.
/// - `style` — edge-to-edge, inset, inset grouped, bordered, or sidebar; defaults to
///   [`ListStyle::Automatic`].
/// - `alternating_row_backgrounds` — shades every other row; defaults to `false`.
/// - `modifier` — size and placement; the list fills the space its container offers.
/// - `accessibility_label` — spoken name of the list.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     list::{list, list_row},
///     text::text,
/// };
/// use tessera_ui::{remember, tessera};
/// # #[tessera]
/// # fn component() {
///
/// let selected = remember(|| 0usize);
/// list()
///     .selection(selected.get())
///     .on_select(move |tag| selected.set(tag))
///     .content(|| {
///         for (tag, name) in ["Inbox", "Drafts", "Sent"].into_iter().enumerate() {
///             list_row(tag).content(move || {
///                 text(name);
///             });
///         }
///     });
/// # }
/// # tessera_ui::testing::UiTest::new().content(component).frame();
/// ```
#[tessera]
pub fn list(
    content: Option<RenderSlot>,
    selection: Option<usize>,
    on_select: Option<CallbackWith<usize>>,
    style: Option<ListStyle>,
    alternating_row_backgrounds: Option<bool>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let resolved_style = resolve_style(style.unwrap_or_default(), idiom);
    let context = ListContext {
        selection,
        on_select,
        style: resolved_style,
        alternating: alternating_row_backgrounds.unwrap_or(false),
    };
    let background = match resolved_style {
        ListStyle::Sidebar => Color::TRANSPARENT,
        ListStyle::InsetGrouped => theme.system_grouped_background(),
        _ if idiom.is_touch() => theme.system_background(),
        _ => theme.window_background(),
    };
    let mut modifier = modifier
        .unwrap_or_default()
        .background(background)
        .focus_group(None)
        .focus_traversal_policy(FocusTraversalPolicy::linear().single_tab_stop(true))
        .semantics(SemanticsArgs {
            role: Some(if on_select.is_some() {
                Role::ListBox
            } else {
                Role::List
            }),
            label: accessibility_label,
            ..Default::default()
        });
    if resolved_style == ListStyle::Bordered {
        modifier = modifier.border(Dp(0.5), theme.separator_color());
    }
    let content = match content {
        Some(content) => content,
        None => RenderSlot::empty(),
    };
    provide_context(context, move || {
        scroll_view()
            .modifier(modifier.clone())
            .child(move || list_body(resolved_style, content));
    });
}

#[tessera]
fn list_body(style: ListStyle, content: RenderSlot) {
    let (horizontal, vertical) = match style {
        ListStyle::Plain => (Dp::ZERO, Dp::ZERO),
        ListStyle::InsetGrouped => (INSET_GROUPED_HORIZONTAL, Dp(12.0)),
        _ => (Dp::ZERO, Dp(6.0)),
    };
    column()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .padding_symmetric(horizontal, vertical),
        )
        .children_shared(content);
}

struct RowSelection(bool);

impl SemanticsModifierNode for RowSelection {
    fn apply(
        &self,
        node: &mut tessera_ui::AccessibilityNode,
        _: &mut Option<tessera_ui::AccessibilityActionHandler>,
    ) {
        node.selected = Some(self.0);
    }
}

/// # list_row
///
/// Shows one row of a [`list`], selectable by its tag.
///
/// ## Usage
///
/// Show one message, file, setting, or destination in a list. Multi-line content such as a title
/// and subtitle expands the row height naturally.
///
/// ## Parameters
///
/// - `tag` — identifies the row for the list's selection.
/// - `content` — the row's content, laid out horizontally.
/// - `accessibility_label` — spoken name of the row.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     list::{list, list_row},
///     text::text,
/// };
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
///
/// list().content(|| {
///     list_row(0).content(|| {
///         text("Documents");
///     });
/// });
/// # }
/// # tessera_ui::testing::UiTest::new().content(component).frame();
/// ```
#[tessera]
pub fn list_row(
    tag: usize,
    content: Option<RenderSlot>,
    #[prop(into)] accessibility_label: Option<String>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let accent = match use_context::<AccentColor>() {
        Some(accent) => accent.get().0,
        None => theme.tint_color(),
    };
    let context = use_context::<ListContext>().map(|ctx| ctx.get());
    let in_section_card = use_context::<ListSectionCardContext>().is_some();
    let touch = idiom.is_touch();
    let style = context
        .map(|ctx| ctx.style)
        .unwrap_or_else(|| resolve_style(ListStyle::Automatic, idiom));
    let selected = context.is_some_and(|ctx| ctx.selection == Some(tag));
    let requester = remember(FocusRequester::new).get();
    let select = context.and_then(|ctx| ctx.on_select);

    let base_fill = if selected {
        accent
    } else if context.is_some_and(|ctx| ctx.alternating) && tag % 2 == 1 {
        theme.quaternary_system_fill()
    } else {
        Color::TRANSPARENT
    };
    let interaction = remember(InteractionState::new);
    let pressed = select.is_some() && interaction.with(InteractionState::is_pressed);
    let press_motion =
        remember(|| Eased::new(if pressed { 1.0 } else { 0.0 }, Duration::from_millis(110)));
    if pressed && press_motion.with(Eased::value) != 1.0 {
        press_motion.with_mut(|motion| motion.snap(1.0));
    }
    launch(pressed, async move {
        if !pressed {
            animate_to(press_motion, 0.0).await;
        }
    });
    let press_t = if pressed {
        1.0
    } else {
        press_motion.with(Eased::value)
    };
    let fill = if selected || press_t <= 0.0 {
        base_fill
    } else {
        mix(base_fill, theme.tertiary_system_fill(), press_t)
    };

    let min_height = match style {
        ListStyle::Sidebar => {
            if touch {
                Dp(40.0)
            } else {
                Dp(32.0)
            }
        }
        ListStyle::InsetGrouped => Dp(44.0),
        ListStyle::Plain | ListStyle::Inset | ListStyle::Bordered | ListStyle::Automatic => {
            if touch { Dp(44.0) } else { Dp(28.0) }
        }
    };

    let (outer_inset, row_shape, inner_horizontal, inner_vertical) = match style {
        ListStyle::Sidebar => (Dp(10.0), Shape::CAPSULE, Dp(12.0), Dp(6.0)),
        ListStyle::Plain => (
            Dp::ZERO,
            Shape::RECTANGLE,
            Dp(12.0),
            if touch { Dp(10.0) } else { Dp(6.0) },
        ),
        ListStyle::InsetGrouped => (
            Dp::ZERO,
            if in_section_card {
                Shape::RECTANGLE
            } else {
                Shape::continuous_rounded_rectangle(Dp(12.0))
            },
            INSET_GROUPED_HORIZONTAL,
            Dp(10.0),
        ),
        ListStyle::Inset | ListStyle::Bordered | ListStyle::Automatic => (
            Dp(10.0),
            Shape::continuous_rounded_rectangle(Dp(8.0)),
            Dp(10.0),
            if touch { Dp(10.0) } else { Dp(6.0) },
        ),
    };

    let mut modifier = Modifier::new()
        .padding_symmetric(outer_inset, Dp::ZERO)
        .fill_max_width()
        .default_min_size(Dp::ZERO, min_height)
        .background_with_shape(fill, row_shape);

    if let Some(select) = select {
        modifier = modifier
            .clickable(ClickableArgs {
                on_click: Callback::new(move || select.call(tag)),
                role: Some(Role::ListBoxOption),
                label: accessibility_label,
                focus_requester: Some(requester),
                interaction_state: Some(interaction),
                ..Default::default()
            })
            .preferred_tab_stop(selected)
            .on_focus_changed(move |state: FocusState| {
                if state.is_focused()
                    && matches!(
                        focus::focus_change_direction(),
                        Some(FocusDirection::Up | FocusDirection::Down)
                    )
                {
                    select.call(tag);
                }
            })
            .push_semantics(RowSelection(selected));
    } else {
        modifier = modifier.semantics(SemanticsArgs {
            role: Some(Role::ListItem),
            label: accessibility_label,
            ..Default::default()
        });
    }

    modifier = modifier.padding_symmetric(inner_horizontal, inner_vertical);
    let content = match content {
        Some(content) => content,
        None => RenderSlot::empty(),
    };

    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(modifier)
        .children(move || {
            if selected {
                provide_context(ContentColor(Color::WHITE), move || {
                    content.render();
                });
            } else {
                content.render();
            }
        });
}

/// # list_section
///
/// Groups rows of a [`list`] with an optional natural-case header and footer.
///
/// ## Usage
///
/// Divide a sidebar into Favorites and Locations, or an inset-grouped list into rounded section
/// cards with supporting footnotes.
///
/// ## Parameters
///
/// - `header` — optional natural-case header text above the rows.
/// - `content` — the section's rows.
/// - `footer` — optional supporting footnote text below the section.
/// - `footer_slot` — optional custom footer content below the section; takes precedence over
///   `footer` when both are set.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     list::{ListStyle, list, list_row, list_section},
///     text::text,
/// };
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
///
/// list().style(ListStyle::Sidebar).content(|| {
///     list_section().header("Favorites").content(|| {
///         list_row(0).content(|| {
///             text("Desktop");
///         });
///     });
/// });
/// # }
/// # tessera_ui::testing::UiTest::new().content(component).frame();
/// ```
#[tessera]
pub fn list_section(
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
    let style = use_context::<ListContext>()
        .map(|ctx| ctx.get().style)
        .unwrap_or_else(|| resolve_style(ListStyle::Automatic, idiom));
    let header = header.filter(|header| !header.is_empty());
    let footer = footer.filter(|footer| !footer.is_empty());
    let secondary = theme.secondary_label_color();
    let content = match content {
        Some(content) => content,
        None => RenderSlot::empty(),
    };

    if style == ListStyle::InsetGrouped {
        let separators = remember(SharedSeparators::default).get();
        let card_fill = theme.secondary_system_grouped_background();
        let separator_color = theme.separator_color();
        column()
            .modifier(
                Modifier::new()
                    .fill_max_width()
                    .padding_symmetric(Dp::ZERO, Dp(8.0)),
            )
            .children(move || {
                if let Some(header) = header.clone() {
                    section_header(
                        header,
                        TextStyle::subheadline_emphasized(),
                        secondary,
                        INSET_GROUPED_HORIZONTAL,
                    );
                }

                list_section_card(card_fill, separator_color, separators.clone(), content);

                let section_footer = render_section_footer(secondary, INSET_GROUPED_HORIZONTAL)
                    .footer_optional(footer.clone());
                if let Some(footer_slot) = footer_slot {
                    section_footer.footer_slot_shared(footer_slot);
                }
            });
    } else {
        let horizontal = match style {
            ListStyle::Plain => Dp(12.0),
            ListStyle::Sidebar => Dp(22.0),
            _ => Dp(20.0),
        };
        let header_style = if idiom.is_touch() {
            TextStyle::subheadline_emphasized()
        } else {
            TextStyle {
                font_size: Dp(12.0),
                line_height: Dp(16.0),
                font_weight: 600,
                ..Default::default()
            }
        };
        if let Some(header) = header {
            section_header(header, header_style, secondary, horizontal);
        }
        content.render();
        let section_footer = render_section_footer(secondary, horizontal).footer_optional(footer);
        if let Some(footer_slot) = footer_slot {
            section_footer.footer_slot_shared(footer_slot);
        }
    }
}

#[tessera]
fn section_header(header: String, style: TextStyle, color: Color, inset: Dp) {
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .default_min_size(Dp::ZERO, Dp(28.0))
                .padding(Padding {
                    left: inset,
                    right: inset,
                    top: Dp(4.0),
                    bottom: Dp(4.0),
                    ..Default::default()
                })
                .semantics(SemanticsArgs {
                    role: Some(Role::Heading),
                    label: Some(header.clone()),
                    ..Default::default()
                }),
        )
        .children(move || {
            text(header.clone()).style(style).color(color).modifier(
                Modifier::new().clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }),
            );
        });
}

#[tessera]
fn render_section_footer(
    footer: Option<String>,
    footer_slot: Option<RenderSlot>,
    color: Color,
    inset: Dp,
) {
    let padding = Padding {
        left: inset,
        right: inset,
        top: Dp(6.0),
        bottom: Dp(2.0),
        ..Default::default()
    };
    if let Some(footer_slot) = footer_slot {
        boxed()
            .alignment(Alignment::TopStart)
            .modifier(Modifier::new().padding(padding))
            .children(move || {
                provide_context(TextStyle::footnote(), move || {
                    provide_context(ContentColor(color), move || {
                        footer_slot.render();
                    });
                });
            });
    } else if let Some(footer) = footer {
        text(footer)
            .style(TextStyle::footnote())
            .color(color)
            .modifier(Modifier::new().padding(padding));
    }
}

#[tessera]
fn list_section_card(
    card_fill: Color,
    separator_color: Color,
    separators: SharedSeparators,
    content: RenderSlot,
) {
    layout(StatefulLayoutPolicy(SectionCardLayout {
        separators: separators.clone(),
    }))
    .draw(SectionCardDraw {
        fill: card_fill,
        separator_color,
        separator_inset: INSET_GROUPED_HORIZONTAL,
        radius: INSET_GROUPED_RADIUS,
        separators,
    })
    .modifier(
        Modifier::new()
            .fill_max_width()
            .clip_shape(Shape::continuous_rounded_rectangle(INSET_GROUPED_RADIUS)),
    )
    .child(move || {
        provide_context(ListSectionCardContext, move || {
            content.render();
        });
    });
}
