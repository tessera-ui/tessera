//! Tables of rows and sortable columns.
//!
//! ## Usage
//!
//! Compare files, pipelines, contacts, or records by several attributes at once.

use std::time::Duration;

use tessera_foundation::modifier::{
    ClickableArgs, InteractionState, ModifierExt as _, SemanticsArgs,
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, Callback, CallbackWith, Color,
    ComputedData, Constraint, Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode,
    FocusDirection, FocusRequester, FocusState, FocusTraversalPolicy, LayoutPolicy, LayoutResult,
    MeasurementError, Modifier, Px, PxPosition, RenderSlotWith, SemanticsModifierNode,
    accesskit::Role,
    focus, launch,
    layout::{MeasureScope, Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    remember, tessera, use_context,
};

use crate::{
    alignment::CrossAxisAlignment,
    animation::animate_to,
    column::column,
    modifier::ModifierExt as _,
    pipelines::perceptual_fill::{PerceptualFillCommand, PerceptualStroke},
    res::I18N,
    row::row,
    spacer::spacer,
};

use super::{
    disclosure_button::disclosure_button,
    motion::{Eased, mix},
    scroll_view::scroll_view,
    text::text,
    theme::{AccentColor, Appearance, CupertinoIdiom, CupertinoTheme, TextStyle, srgb},
};

#[cfg(test)]
#[path = "table_tests.rs"]
mod tests;

const DESKTOP_HEADER_HEIGHT: f64 = 36.0;
const TOUCH_HEADER_HEIGHT: f64 = 38.0;
const DESKTOP_ROW_HEIGHT: f64 = 40.0;
const TOUCH_ROW_HEIGHT: f64 = 44.0;
const CELL_PADDING: f64 = 8.0;
const OUTLINE_INDENT: f64 = 16.0;

/// The appearance of a [`table`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableStyle {
    /// The platform default, an inset table with rounded row selection.
    #[default]
    Automatic,
    /// Rows inset from the edges, with continuous rounded selection pills.
    Inset,
    /// A table inside a hairline border, with edge-to-edge rows.
    Bordered,
}

/// A column of a [`table`].
#[derive(Clone, Debug, PartialEq)]
pub struct TableColumn {
    /// Header title and the cells' accessible column name.
    pub title: String,
    /// Fixed width; columns without one share the remaining width.
    pub width: Option<Dp>,
}

impl TableColumn {
    /// Creates a column that shares the remaining width.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            width: None,
        }
    }

    /// Gives the column a fixed width.
    pub fn width(mut self, width: Dp) -> Self {
        self.width = Some(width);
        self
    }
}

/// The column a [`table`] is sorted by, and its direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableSort {
    /// Index of the sorted column.
    pub column: usize,
    /// Whether values increase down the table.
    pub ascending: bool,
}

/// Where a row sits in an outline of expandable rows in a [`table`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableDisclosure {
    /// Nesting depth; top-level rows are at depth 0.
    pub depth: usize,
    /// Whether the row's children are shown, or `None` for a row without children.
    pub expanded: Option<bool>,
}

#[derive(Clone, PartialEq)]
struct Columns(Vec<Option<Dp>>);

impl Columns {
    fn widths(&self, available: Px) -> Vec<Px> {
        let fixed: Px = self
            .0
            .iter()
            .flatten()
            .map(|width| Px::from(*width))
            .fold(Px::ZERO, |sum, width| sum + width);
        let flexible = self.0.iter().filter(|width| width.is_none()).count();
        let share = if flexible > 0 {
            Px(((available - fixed).0.max(0)) / flexible as i32)
        } else {
            Px::ZERO
        };
        self.0
            .iter()
            .map(|width| width.map(Px::from).unwrap_or(share))
            .collect()
    }
}

impl LayoutPolicy for Columns {
    fn measure_eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let width = parent
            .width
            .resolve_max()
            .unwrap_or_else(|| Px::from(Dp(120.0 * self.0.len() as f64)));
        let height = parent.height.clamp(Px::ZERO);
        let widths = self.widths(width);
        let mut result = LayoutResult::new(ComputedData { width, height });
        let mut x = Px::ZERO;
        for (child, column) in scope.children().into_iter().zip(widths) {
            child.measure(
                scope,
                &Constraint::new(AxisConstraint::exact(column), AxisConstraint::exact(height)),
            )?;
            result.place_child(child, PxPosition::new(x, Px::ZERO));
            x += column;
        }
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct RowChrome {
    fill: Color,
    radius: Dp,
    inset: Dp,
    divider_color: Color,
    divider_inset: Dp,
}

impl DrawModifierNode for RowChrome {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        if self.fill.a > 0.0 {
            context
                .render_input
                .metadata_mut()
                .fragment_mut()
                .push_draw_command(PerceptualFillCommand {
                    outline_width: Dp::ZERO,
                    snap_to_pixels: false,
                    path: None,
                    color: self.fill,
                    radii: [self.radius; 2],
                    insets: [Dp::ZERO, self.inset, Dp::ZERO, self.inset],
                    clip_radius: None,
                    line: None,
                    edge_smoothness: 1.0,
                    stroke: None,
                    gradient: None,
                });
        }
        content.draw(context.render_input);
        if self.divider_color.a > 0.0 {
            let mut metadata = context.render_input.metadata_mut();
            let height_px = metadata
                .computed_data()
                .map_or(0.0, |size| size.height.to_f32());
            if height_px > 0.0 {
                let top = Dp((Dp::from_pixels_f32(height_px).0 - 0.5).max(0.0));
                metadata
                    .fragment_mut()
                    .push_draw_command(PerceptualFillCommand {
                        outline_width: Dp::ZERO,
                        snap_to_pixels: false,
                        path: None,
                        color: self.divider_color,
                        radii: [Dp::ZERO; 2],
                        insets: [top, self.divider_inset, Dp::ZERO, self.divider_inset],
                        clip_radius: None,
                        line: None,
                        edge_smoothness: 1.0,
                        stroke: None,
                        gradient: None,
                    });
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct SortIndicator {
    ascending: bool,
    color: Color,
}

impl DrawModifierNode for SortIndicator {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let points = if self.ascending {
            [[0.1, 0.82], [0.5, 0.18], [0.9, 0.82]]
        } else {
            [[0.1, 0.18], [0.5, 0.82], [0.9, 0.18]]
        };
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: Color::TRANSPARENT,
                radii: [Dp::ZERO; 2],
                insets: [Dp::ZERO; 4],
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: Some(PerceptualStroke {
                    raster_mask: true,
                    color: self.color,
                    width: Dp(1.6),
                    points,
                }),
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

struct HeaderSortSemantics {
    column: usize,
    ascending: Option<bool>,
}

impl SemanticsModifierNode for HeaderSortSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.collection_item_info = Some((0, 1, self.column, 1, true));
        if let Some(ascending) = self.ascending {
            node.state_description = Some(I18N.text(if ascending {
                "cupertino-ascending"
            } else {
                "cupertino-descending"
            }));
        }
    }
}

/// # table
///
/// Shows rows of values under sortable column headers, with optional single selection.
///
/// ## Usage
///
/// Compare files by name, size, and date, or browse other records with several attributes.
///
/// ## Parameters
///
/// - `columns` — column titles and widths, in order.
/// - `row_count` — number of rows.
/// - `cell` — content of the cell at `(row, column)`.
/// - `selection`, `on_select` — selected row and requested changes.
/// - `sort`, `on_sort` — the sorted column and requested changes from header clicks; the caller
///   sorts its rows.
/// - `disclosure`, `on_expanded_change` — outline position of each row and requested expansion
///   changes as `(row, expanded)`; the first column shows indentation and disclosure triangles.
///   The caller lists only the rows whose ancestors are expanded.
/// - `style` — inset or bordered; defaults to [`TableStyle::Automatic`].
/// - `alternating_row_backgrounds` — shades every other unselected row; defaults to `false`.
/// - `modifier` — size and placement; the table fills the space its container offers.
/// - `accessibility_label` — spoken name of the table.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     table::{TableColumn, table},
///     text::text,
/// };
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
///
/// let files = [("Report.pdf", "2 MB"), ("Notes.txt", "4 KB")];
/// table(vec![TableColumn::new("Name"), TableColumn::new("Size")], files.len())
///     .cell(move |(row, column)| {
///         let (name, size) = files[row];
///         text(if column == 0 { name } else { size });
///     });
/// # }
/// # tessera_ui::testing::UiTest::new().content(component).frame();
/// ```
#[tessera]
pub fn table(
    columns: Vec<TableColumn>,
    row_count: usize,
    cell: Option<RenderSlotWith<(usize, usize)>>,
    selection: Option<usize>,
    on_select: Option<CallbackWith<usize>>,
    sort: Option<TableSort>,
    on_sort: Option<CallbackWith<TableSort>>,
    disclosure: Option<Vec<TableDisclosure>>,
    on_expanded_change: Option<CallbackWith<(usize, bool)>>,
    style: Option<TableStyle>,
    alternating_row_backgrounds: Option<bool>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
) {
    let style = style.unwrap_or_default();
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
    let touch = idiom.is_touch();
    let alternating = alternating_row_backgrounds.unwrap_or(false);
    let widths = Columns(columns.iter().map(|column| column.width).collect());
    let background = if touch {
        theme.system_background()
    } else {
        theme.window_background()
    };
    let mut modifier = modifier
        .unwrap_or_default()
        .background(background)
        .semantics(SemanticsArgs {
            role: Some(Role::Table),
            label: accessibility_label,
            collection_info: Some((row_count, columns.len(), disclosure.is_some())),
            ..Default::default()
        });
    if style == TableStyle::Bordered {
        modifier = modifier.border(Dp(0.5), theme.separator_color());
    }
    let titles: Vec<String> = columns.iter().map(|column| column.title.clone()).collect();
    let inset = style != TableStyle::Bordered;
    let header_height = Dp(if touch {
        TOUCH_HEADER_HEIGHT
    } else {
        DESKTOP_HEADER_HEIGHT
    });
    let row_height = Dp(if touch {
        TOUCH_ROW_HEIGHT
    } else {
        DESKTOP_ROW_HEIGHT
    });

    column().modifier(modifier).children(move || {
        header_row(
            titles.clone(),
            widths.clone(),
            header_height,
            inset,
            touch,
            theme,
            accent,
        )
        .sort_optional(sort)
        .on_sort_optional(on_sort);
        let widths = widths.clone();
        let disclosure = disclosure.clone();
        scroll_view().child(move || {
            rows(
                row_count,
                widths.clone(),
                row_height,
                alternating,
                inset,
                touch,
                theme,
            )
            .selection_optional(selection)
            .on_select_optional(on_select)
            .disclosure_optional(disclosure.clone())
            .on_expanded_change_optional(on_expanded_change)
            .cell_optional(cell);
        });
    });
}

#[tessera]
#[allow(clippy::too_many_arguments)]
fn header_row(
    titles: Vec<String>,
    widths: Columns,
    height: Dp,
    inset: bool,
    touch: bool,
    theme: CupertinoTheme,
    accent: Color,
    sort: Option<TableSort>,
    on_sort: Option<CallbackWith<TableSort>>,
) {
    let divider_color = if inset && touch {
        Color::TRANSPARENT
    } else {
        theme.separator_color()
    };
    let divider_inset = if inset { Dp(8.0) } else { Dp::ZERO };
    layout(widths)
        .modifier(
            Modifier::new()
                .height(height)
                .push_draw(RowChrome {
                    fill: Color::TRANSPARENT,
                    radius: Dp::ZERO,
                    inset: Dp::ZERO,
                    divider_color,
                    divider_inset,
                })
                .semantics(SemanticsArgs {
                    role: Some(Role::Row),
                    ..Default::default()
                }),
        )
        .child(move || {
            for (index, title) in titles.iter().cloned().enumerate() {
                let sorted = sort.filter(|sort| sort.column == index);
                header_cell(title, index, theme, accent)
                    .sorted_optional(sorted)
                    .on_sort_optional(on_sort);
            }
        });
}

#[tessera]
fn header_cell(
    title: String,
    index: usize,
    theme: CupertinoTheme,
    accent: Color,
    sorted: Option<TableSort>,
    on_sort: Option<CallbackWith<TableSort>>,
) {
    let sortable = on_sort.is_some() || sorted.is_some();
    let header_color = if sortable {
        accent
    } else {
        theme.secondary_label_color()
    };
    let mut modifier = if let Some(on_sort) = on_sort {
        Modifier::new().clickable(ClickableArgs {
            on_click: Callback::new(move || {
                on_sort.call(TableSort {
                    column: index,
                    ascending: sorted.is_none_or(|sort| !sort.ascending),
                })
            }),
            role: Some(Role::ColumnHeader),
            label: Some(title.clone()),
            ..Default::default()
        })
    } else {
        Modifier::new().semantics(SemanticsArgs {
            role: Some(Role::ColumnHeader),
            label: Some(title.clone()),
            ..Default::default()
        })
    };
    modifier = modifier.push_semantics(HeaderSortSemantics {
        column: index,
        ascending: sorted.map(|sort| sort.ascending),
    });

    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            modifier
                .fill_max_size()
                .padding_symmetric(Dp(CELL_PADDING + 4.0), Dp::ZERO),
        )
        .children(move || {
            text(title.clone())
                .style(TextStyle {
                    font_weight: 600,
                    ..Default::default()
                })
                .color(header_color)
                .single_line(true)
                .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }));
            if let Some(sort) = sorted {
                spacer().modifier(Modifier::new().width(Dp(6.0)));
                spacer().modifier(Modifier::new().weight(1.0));
                layout(Stack).modifier(Modifier::new().size(Dp(9.0), Dp(5.5)).push_draw(
                    SortIndicator {
                        ascending: sort.ascending,
                        color: accent,
                    },
                ));
            }
        });
}

#[tessera]
#[allow(clippy::too_many_arguments)]
fn rows(
    row_count: usize,
    widths: Columns,
    row_height: Dp,
    alternating: bool,
    inset: bool,
    touch: bool,
    theme: CupertinoTheme,
    selection: Option<usize>,
    on_select: Option<CallbackWith<usize>>,
    disclosure: Option<Vec<TableDisclosure>>,
    on_expanded_change: Option<CallbackWith<(usize, bool)>>,
    cell: Option<RenderSlotWith<(usize, usize)>>,
) {
    let columns = widths.0.len();
    let mut modifier = Modifier::new()
        .focus_group(None)
        .focus_traversal_policy(FocusTraversalPolicy::linear().single_tab_stop(true));
    if inset && !touch {
        modifier = modifier.padding_symmetric(Dp::ZERO, Dp(4.0));
    }
    column().modifier(modifier).children(move || {
        for row_index in 0..row_count {
            let is_selected = selection == Some(row_index);
            let next_selected = selection == Some(row_index + 1);
            let show_divider = row_index + 1 < row_count && !is_selected && !next_selected;
            table_row(
                row_index,
                columns,
                widths.clone(),
                row_height,
                is_selected,
                alternating,
                inset,
                touch,
                show_divider,
                theme,
            )
            .on_select_optional(on_select)
            .disclosure_optional(
                disclosure
                    .as_ref()
                    .and_then(|rows| rows.get(row_index).copied()),
            )
            .on_expanded_change_optional(on_expanded_change)
            .cell_optional(cell);
        }
    });
}

struct RowSelection(bool);

impl SemanticsModifierNode for RowSelection {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.selected = Some(self.0);
    }
}

#[tessera]
#[allow(clippy::too_many_arguments)]
fn table_row(
    row_index: usize,
    columns: usize,
    widths: Columns,
    row_height: Dp,
    selected: bool,
    alternating: bool,
    inset: bool,
    touch: bool,
    show_divider: bool,
    theme: CupertinoTheme,
    on_select: Option<CallbackWith<usize>>,
    disclosure: Option<TableDisclosure>,
    on_expanded_change: Option<CallbackWith<(usize, bool)>>,
    cell: Option<RenderSlotWith<(usize, usize)>>,
) {
    let selected_fill = match theme.appearance {
        Appearance::Light => srgb(0xE9, 0xE9, 0xEB),
        Appearance::Dark => srgb(0x2C, 0x2C, 0x2E),
    };
    let base_fill = if selected {
        selected_fill
    } else if alternating && row_index % 2 == 1 {
        theme.quaternary_system_fill()
    } else {
        Color::TRANSPARENT
    };
    let interaction = remember(InteractionState::new);
    let pressed = on_select.is_some() && interaction.with(InteractionState::is_pressed);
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
    let divider_color = if show_divider {
        theme.separator_color()
    } else {
        Color::TRANSPARENT
    };
    let (pill_radius, pill_inset, divider_inset) = if !inset {
        (Dp::ZERO, Dp::ZERO, Dp::ZERO)
    } else if touch {
        (Dp(row_height.0 * 0.5), Dp(4.0), Dp(CELL_PADDING + 8.0))
    } else {
        (Dp(6.0), Dp(6.0), Dp(CELL_PADDING + 4.0))
    };
    let requester = remember(FocusRequester::new).get();
    let mut modifier = Modifier::new()
        .height(row_height)
        .push_draw(RowChrome {
            fill,
            radius: pill_radius,
            inset: pill_inset,
            divider_color,
            divider_inset,
        })
        .semantics(SemanticsArgs {
            role: Some(Role::Row),
            collection_item_info: Some((row_index, 1, 0, columns, false)),
            ..Default::default()
        });
    if let Some(select) = on_select {
        modifier = modifier
            .clickable(ClickableArgs {
                on_click: Callback::new(move || select.call(row_index)),
                role: Some(Role::Row),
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
                    select.call(row_index);
                }
            })
            .push_semantics(RowSelection(selected));
    }
    layout(widths).modifier(modifier).child(move || {
        for column in 0..columns {
            let outline = disclosure.filter(|_| column == 0);
            table_cell(row_index, column)
                .disclosure_optional(outline)
                .on_expanded_change_optional(on_expanded_change)
                .cell_optional(cell);
        }
    });
}

#[tessera]
fn table_cell(
    row_index: usize,
    column: usize,
    disclosure: Option<TableDisclosure>,
    on_expanded_change: Option<CallbackWith<(usize, bool)>>,
    cell: Option<RenderSlotWith<(usize, usize)>>,
) {
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .fill_max_size()
                .clip_to_bounds()
                .padding_symmetric(Dp(CELL_PADDING + 4.0), Dp::ZERO)
                .semantics(SemanticsArgs {
                    role: Some(Role::Cell),
                    collection_item_info: Some((row_index, 1, column, 1, false)),
                    ..Default::default()
                }),
        )
        .children(move || {
            if let Some(outline) = disclosure {
                spacer().modifier(Modifier::new().width(Dp(OUTLINE_INDENT * outline.depth as f64)));
                match outline.expanded {
                    Some(expanded) => {
                        let triangle = disclosure_button(expanded);
                        if let Some(on_change) = on_expanded_change {
                            triangle.on_expanded_change(move |next| {
                                on_change.call((row_index, next));
                            });
                        }
                    }
                    None => {
                        spacer().modifier(Modifier::new().width(Dp(13.0)));
                    }
                }
                spacer().modifier(Modifier::new().width(Dp(4.0)));
            }
            if let Some(cell) = cell {
                cell.render((row_index, column));
            }
        });
}
