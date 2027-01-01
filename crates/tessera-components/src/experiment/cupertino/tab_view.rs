//! Tab views that switch between pages of content.
//!
//! ## Usage
//!
//! Divide settings, inspectors, or top-level app destinations into pages chosen from a tab bar,
//! floating Liquid Glass capsule, or adaptive sidebar.

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, Callback, CallbackWith, Color,
    ComputedData, Constraint, CursorEventContent, Dp, DrawModifierContent, DrawModifierContext,
    DrawModifierNode, FocusRequester, GestureState, LayoutPolicy, LayoutResult, MeasurementError,
    Modifier, PointerEventPass, PointerId, PointerInput, PointerInputModifierNode,
    PressKeyEventType, Px, PxPosition, RenderSlot, RenderSlotWith, SemanticsModifierNode, State,
    WindowInsets,
    accesskit::{Action as AxAction, Role, Toggled},
    launch,
    layout::{LayoutChild, MeasureScope, Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    provide_context, remember, tessera,
    time::Instant,
    use_context, visual_layer,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment, MainAxisAlignment},
    animation::{Animatable, FrameDelta, Motion, animate_to},
    boxed::boxed,
    column::column,
    modifier::ModifierExt as _,
    pipelines::{
        liquid_glass::{
            LiquidGlassCommand, LiquidGlassElement,
            lens::{LiquidLensCommand, LiquidLensOptics},
        },
        perceptual_fill::{PerceptualFillCommand, PerceptualLine},
    },
    row::row,
    shape_def::Shape,
    spacer::spacer,
};

use super::{
    choice::ChoiceKeyboard,
    glass::{GlassAppearance, GlassMaterial, glass},
    list::{ListStyle, list, list_row},
    motion::{LensLiftMotion, mix},
    segmented_control::{Segment, segmented_control},
    text::text,
    theme::{
        AccentColor, Appearance, ContentColor, CupertinoIdiom, CupertinoTheme, TextStyle, srgb,
    },
    toolbar::{ToolbarSymbol, symbol_glyph},
};

#[cfg(test)]
#[path = "tab_view_tests.rs"]
mod tests;

const DEFAULT_COMPACT_BREAKPOINT: Dp = Dp(480.0);
const SIDEBAR_TAB_WIDTH: Dp = Dp(180.0);
const FLOATING_BAR_HEIGHT: Dp = Dp(62.0);
const FLOATING_BAR_BOTTOM_MARGIN: Dp = Dp(12.0);
const FLOATING_BAR_HORIZONTAL_MARGIN: Dp = Dp(21.0);
const FLOATING_BAR_MAX_WIDTH: Dp = Dp(480.0);

/// Metadata for a tab in a [`tab_view`], including an optional symbol, custom icon, and badge.
#[derive(Clone, PartialEq)]
pub struct TabItem {
    /// Display title and accessible label of the tab.
    pub title: String,
    /// Optional short badge text displayed on the tab.
    pub badge: Option<String>,
    /// Optional toolbar symbol displayed alongside or above the tab title.
    pub icon: Option<ToolbarSymbol>,
    /// Optional custom icon slot rendered with inherited [`ContentColor`]; takes precedence over
    /// `icon`.
    pub custom_icon: Option<RenderSlot>,
}

impl std::fmt::Debug for TabItem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TabItem")
            .field("title", &self.title)
            .field("badge", &self.badge)
            .field("icon", &self.icon)
            .field("has_custom_icon", &self.custom_icon.is_some())
            .finish()
    }
}

impl TabItem {
    /// Creates a tab item with `title`.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            badge: None,
            icon: None,
            custom_icon: None,
        }
    }

    /// Attaches badge text to the tab item.
    pub fn badge(mut self, badge: impl Into<String>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// Attaches a [`ToolbarSymbol`] icon to the tab item.
    pub fn symbol(mut self, symbol: ToolbarSymbol) -> Self {
        self.icon = Some(symbol);
        self
    }

    /// Attaches a custom icon slot rendered with inherited [`ContentColor`].
    pub fn custom_icon(mut self, icon: RenderSlot) -> Self {
        self.custom_icon = Some(icon);
        self
    }
}

impl From<String> for TabItem {
    fn from(title: String) -> Self {
        Self::new(title)
    }
}

impl From<&str> for TabItem {
    fn from(title: &str) -> Self {
        Self::new(title)
    }
}

/// The appearance and navigation layout of a [`tab_view`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabViewStyle {
    /// Uses [`Self::FloatingBar`] on touch idioms and [`Self::Grouped`] on desktop.
    #[default]
    Automatic,
    /// Tabs centred on the top edge of a box around the page.
    Grouped,
    /// Tabs above the page, without a box.
    TabBarOnly,
    /// A sidebar list in regular widths that switches to [`Self::FloatingBar`] below
    /// `compact_breakpoint`.
    SidebarAdaptable,
    /// Full-bleed page content with a floating Liquid Glass bottom tab capsule.
    FloatingBar,
}

#[derive(Clone, Copy, PartialEq)]
struct TabLayout;

impl LayoutPolicy for TabLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let [tabs, page] = children.as_slice() else {
            return Ok(LayoutResult::new(ComputedData::min_from_constraint(
                &parent,
            )));
        };
        let tab_size = tabs
            .measure(
                scope,
                &Constraint::new(
                    AxisConstraint::new(Px::ZERO, parent.width.resolve_max()),
                    AxisConstraint::new(Px::ZERO, None),
                ),
            )?
            .size();
        let overlap = Px(tab_size.height.0 / 2);
        let page_height = match parent.height.resolve_max() {
            Some(max) => AxisConstraint::exact((max - overlap).max(Px::ZERO)),
            None => AxisConstraint::new(Px::ZERO, None),
        };
        let page_size = page
            .measure(
                scope,
                &Constraint::new(
                    match parent.width.resolve_max() {
                        Some(max) => AxisConstraint::exact(max),
                        None => AxisConstraint::new(tab_size.width, None),
                    },
                    page_height,
                ),
            )?
            .size();
        let width = page_size.width.max(tab_size.width);
        let mut result = LayoutResult::new(ComputedData {
            width,
            height: page_size.height + overlap,
        });
        result.place_child(*page, PxPosition::new(Px::ZERO, overlap));
        result.place_child(
            *tabs,
            PxPosition::new(Px((width - tab_size.width).0 / 2), Px::ZERO),
        );
        Ok(result)
    }
}

fn measure_floating_tab_view(
    scope: &mut MeasureScope<'_>,
    parent: Constraint,
    page: LayoutChild,
    bar: LayoutChild,
) -> Result<LayoutResult, MeasurementError> {
    let margin_x = Px::from(FLOATING_BAR_HORIZONTAL_MARGIN);
    let safe_bottom = WindowInsets::SystemBars.get().bottom;
    let margin_bottom_dp = if safe_bottom.0 > 0.0 {
        Dp((safe_bottom.0 - 13.0).max(21.0))
    } else {
        FLOATING_BAR_BOTTOM_MARGIN
    };
    let margin_bottom = Px::from(margin_bottom_dp);
    let max_bar_w = Px::from(FLOATING_BAR_MAX_WIDTH);

    if let Some(max_h) = parent.height.resolve_max() {
        let width = parent.width.resolve_max().unwrap_or(Px::from(Dp(402.0)));
        let height = parent.height.clamp(max_h);
        page.measure(
            scope,
            &Constraint::new(AxisConstraint::exact(width), AxisConstraint::exact(height)),
        )?;
        let bar_w = (width - margin_x * 2).max(Px::ZERO).min(max_bar_w);
        let bar_h = Px::from(FLOATING_BAR_HEIGHT).min(height);
        bar.measure(
            scope,
            &Constraint::new(AxisConstraint::exact(bar_w), AxisConstraint::exact(bar_h)),
        )?;
        let mut result = LayoutResult::new(ComputedData { width, height });
        result.place_child(page, PxPosition::ZERO);
        result.place_child(
            bar,
            PxPosition::new(
                (width - bar_w) / 2,
                (height - bar_h - margin_bottom).max(Px::ZERO),
            ),
        );
        return Ok(result);
    }

    let avail_w = parent.width.resolve_max();
    let page_size = page
        .measure(
            scope,
            &Constraint::new(
                AxisConstraint::new(Px::ZERO, avail_w),
                AxisConstraint::new(Px::ZERO, None),
            ),
        )?
        .size();
    let width = avail_w.unwrap_or_else(|| page_size.width.max(Px::from(Dp(320.0))));
    let bar_w = (width - margin_x * 2).max(Px::ZERO).min(max_bar_w);
    let bar_h = Px::from(FLOATING_BAR_HEIGHT);
    bar.measure(
        scope,
        &Constraint::new(AxisConstraint::exact(bar_w), AxisConstraint::exact(bar_h)),
    )?;
    let height = page_size.height + margin_bottom * 2 + bar_h;
    let mut result = LayoutResult::new(ComputedData { width, height });
    result.place_child(page, PxPosition::ZERO);
    result.place_child(
        bar,
        PxPosition::new((width - bar_w) / 2, page_size.height + margin_bottom),
    );
    Ok(result)
}

#[derive(Clone, Copy, PartialEq)]
struct FloatingTabLayout;

impl LayoutPolicy for FloatingTabLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let [page, bar] = children.as_slice() else {
            return Ok(LayoutResult::new(ComputedData::min_from_constraint(
                &parent,
            )));
        };
        measure_floating_tab_view(scope, parent, *page, *bar)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct SidebarAdaptableLayout {
    breakpoint: Dp,
}

impl LayoutPolicy for SidebarAdaptableLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let [sidebar, page, bar] = children.as_slice() else {
            return Ok(LayoutResult::new(ComputedData::min_from_constraint(
                &parent,
            )));
        };
        let avail_w = parent.width.resolve_max();
        let is_compact = avail_w.is_some_and(|w| w < Px::from(self.breakpoint));
        if is_compact {
            return measure_floating_tab_view(scope, parent, *page, *bar);
        }

        let width = avail_w.unwrap_or(Px::from(Dp(600.0)));
        let height = parent.height.resolve_max().unwrap_or(Px::from(Dp(400.0)));
        let sidebar_w = (Px::from(SIDEBAR_TAB_WIDTH) + Px::from(Dp(1.0))).min(width);
        let detail_w = (width - sidebar_w).max(Px::ZERO);
        sidebar.measure(
            scope,
            &Constraint::new(
                AxisConstraint::exact(sidebar_w),
                AxisConstraint::exact(height),
            ),
        )?;
        page.measure(
            scope,
            &Constraint::new(
                AxisConstraint::exact(detail_w),
                AxisConstraint::exact(height),
            ),
        )?;
        let mut result = LayoutResult::new(ComputedData { width, height });
        result.place_child(*sidebar, PxPosition::ZERO);
        result.place_child(*page, PxPosition::new(sidebar_w, Px::ZERO));
        Ok(result)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct TrailingBorder(Color);

impl DrawModifierNode for TrailingBorder {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        content.draw(context.render_input);
        let mut metadata = context.render_input.metadata_mut();
        let Some(size) = metadata.computed_data() else {
            return;
        };
        let width_dp = Dp::from_pixels_f32(size.width.to_f32()).0;
        if width_dp <= 1.0 {
            return;
        }
        metadata
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: true,
                path: None,
                color: self.0,
                radii: [Dp::ZERO; 2],
                insets: [Dp::ZERO, Dp::ZERO, Dp::ZERO, Dp(width_dp - 1.0)],
                clip_radius: None,
                edge_smoothness: 1.0,
                stroke: None,
                line: Some(PerceptualLine {
                    vertical: true,
                    width: Dp(1.0),
                    offset: Dp::ZERO,
                }),
                gradient: None,
            });
    }
}

/// # tab_view
///
/// Switches between pages of content with a top segmented bar, adaptive sidebar, or floating
/// Liquid Glass bottom tab capsule.
///
/// ## Usage
///
/// Divide a settings window, inspector, or touch application into distinct pages.
///
/// ## Parameters
///
/// - `selection`, `on_select` — index of the active page and selection callback.
/// - `tabs` — tab titles in order (used when `items` is `None`).
/// - `items` — optional [`TabItem`] descriptors providing symbols and badges for each tab.
/// - `content` — page builder receiving the active tab index.
/// - `style` — grouped box tabs, top tab bar, adaptive sidebar, or floating bottom capsule;
///   defaults to [`TabViewStyle::Automatic`].
/// - `compact_breakpoint` — width below which [`TabViewStyle::SidebarAdaptable`] switches to
///   [`TabViewStyle::FloatingBar`]; defaults to `480.0` dp.
/// - `modifier` — size and placement overrides.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     tab_view::{TabItem, TabViewStyle, tab_view},
///     text::text,
///     toolbar::ToolbarSymbol,
/// };
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn app_tabs() {
///     let page = remember(|| 0usize);
///     tab_view(page.get(), vec!["Browse".into(), "Search".into()])
///         .style(TabViewStyle::FloatingBar)
///         .items(vec![
///             TabItem::new("Browse")
///                 .symbol(ToolbarSymbol::Sidebar)
///                 .badge("3"),
///             TabItem::new("Search").symbol(ToolbarSymbol::Search),
///         ])
///         .on_select(move |index| page.set(index))
///         .content(|index| {
///             text(if index == 0 { "Browse" } else { "Search" });
///         });
/// }
/// ```
#[tessera]
pub fn tab_view(
    selection: usize,
    tabs: Vec<String>,
    items: Option<Vec<TabItem>>,
    on_select: Option<CallbackWith<usize>>,
    content: Option<RenderSlotWith<usize>>,
    style: Option<TabViewStyle>,
    compact_breakpoint: Option<Dp>,
    modifier: Option<Modifier>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let resolved_items: Vec<TabItem> = match items {
        Some(items) => items,
        None => {
            let mut built = Vec::with_capacity(tabs.len());
            for title in tabs {
                built.push(TabItem::new(title));
            }
            built
        }
    };

    let resolved_style = match style.unwrap_or_default() {
        TabViewStyle::Automatic => {
            if idiom.is_touch() {
                TabViewStyle::FloatingBar
            } else {
                TabViewStyle::Grouped
            }
        }
        other => other,
    };

    match resolved_style {
        TabViewStyle::Automatic | TabViewStyle::Grouped => {}
        TabViewStyle::TabBarOnly => {
            tab_bar_view(selection, resolved_items)
                .on_select_optional(on_select)
                .content_optional(content)
                .modifier_optional(modifier);
            return;
        }
        TabViewStyle::FloatingBar => {
            floating_bar_tab_view(selection, resolved_items)
                .on_select_optional(on_select)
                .content_optional(content)
                .modifier_optional(modifier);
            return;
        }
        TabViewStyle::SidebarAdaptable => {
            sidebar_adaptable_tab_view(
                selection,
                resolved_items,
                compact_breakpoint.unwrap_or(DEFAULT_COMPACT_BREAKPOINT),
            )
            .on_select_optional(on_select)
            .content_optional(content)
            .modifier_optional(modifier);
            return;
        }
    }

    let dark = theme.appearance == Appearance::Dark;
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    layout(TabLayout)
        .modifier(modifier.unwrap_or_default().semantics(SemanticsArgs {
            role: Some(Role::TabList),
            ..Default::default()
        }))
        .child(move || {
            let mut segments = Vec::with_capacity(resolved_items.len());
            for item in &resolved_items {
                segments.push(Segment::new(item.title.clone()));
            }
            let control = segmented_control(segments).selected(selection);
            if let Some(on_select) = on_select {
                control.on_select_shared(on_select);
            }
            tab_page(selection, tint).content_optional(content);
        });
}

#[tessera]
fn tab_page(selection: usize, tint: Color, content: Option<RenderSlotWith<usize>>) {
    let shape = Shape::continuous_rounded_rectangle(Dp(8.0));
    layout(Stack)
        .modifier(
            Modifier::new()
                .background_with_shape(tint.with_alpha(0.04), shape)
                .border_with_shape(Dp(1.0), tint.with_alpha(0.08), shape)
                .padding_symmetric(Dp(16.0), Dp(20.0))
                .semantics(SemanticsArgs {
                    role: Some(Role::TabPanel),
                    ..Default::default()
                }),
        )
        .child(move || {
            if let Some(content) = content {
                content.render(selection);
            }
        });
}

#[tessera]
fn tab_bar_view(
    selection: usize,
    items: Vec<TabItem>,
    on_select: Option<CallbackWith<usize>>,
    content: Option<RenderSlotWith<usize>>,
    modifier: Option<Modifier>,
) {
    column()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(modifier.unwrap_or_default().semantics(SemanticsArgs {
            role: Some(Role::TabList),
            ..Default::default()
        }))
        .children(move || {
            let mut segments = Vec::with_capacity(items.len());
            for item in &items {
                segments.push(Segment::new(item.title.clone()));
            }
            let control = segmented_control(segments).selected(selection);
            if let Some(on_select) = on_select {
                control.on_select_shared(on_select);
            }
            spacer().modifier(Modifier::new().height(Dp(12.0)));
            tab_panel(selection).content_optional(content);
        });
}

#[tessera]
fn tab_panel(selection: usize, content: Option<RenderSlotWith<usize>>) {
    layout(Stack)
        .modifier(Modifier::new().fill_max_size().semantics(SemanticsArgs {
            role: Some(Role::TabPanel),
            ..Default::default()
        }))
        .child(move || {
            if let Some(content) = content {
                content.render(selection);
            }
        });
}

#[tessera]
fn floating_bar_tab_view(
    selection: usize,
    items: Vec<TabItem>,
    on_select: Option<CallbackWith<usize>>,
    content: Option<RenderSlotWith<usize>>,
    modifier: Option<Modifier>,
) {
    layout(FloatingTabLayout)
        .modifier(modifier.unwrap_or_default())
        .child(move || {
            tab_panel(selection).content_optional(content);
            floating_tab_capsule(selection, items.clone()).on_select_optional(on_select);
        });
}

#[tessera]
fn sidebar_adaptable_tab_view(
    selection: usize,
    items: Vec<TabItem>,
    breakpoint: Dp,
    on_select: Option<CallbackWith<usize>>,
    content: Option<RenderSlotWith<usize>>,
    modifier: Option<Modifier>,
) {
    layout(SidebarAdaptableLayout { breakpoint })
        .modifier(modifier.unwrap_or_default())
        .child(move || {
            sidebar_tab_column(selection, items.clone()).on_select_optional(on_select);
            tab_panel(selection).content_optional(content);
            floating_tab_capsule(selection, items.clone()).on_select_optional(on_select);
        });
}

#[tessera]
fn sidebar_tab_column(
    selection: usize,
    items: Vec<TabItem>,
    on_select: Option<CallbackWith<usize>>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let fill = match theme.appearance {
        Appearance::Light => srgb(0xF2, 0xF2, 0xF7),
        Appearance::Dark => srgb(0x14, 0x15, 0x18),
    };
    let label_color = theme.label_color();
    let badge_bg = theme.system_red();
    boxed()
        .modifier(
            Modifier::new()
                .fill_max_size()
                .background(fill)
                .push_draw(TrailingBorder(theme.separator_color()))
                .padding_symmetric(Dp(1.0), Dp::ZERO),
        )
        .children(move || {
            let items = items.clone();
            let sidebar = list()
                .style(ListStyle::Sidebar)
                .selection(selection)
                .content(move || {
                    for (index, item) in items.iter().cloned().enumerate() {
                        let title = item.title.clone();
                        let badge = item.badge.clone();
                        let icon = item.icon;
                        let custom_icon = item.custom_icon;
                        list_row(index)
                            .accessibility_label(title.clone())
                            .content(move || {
                                let badge = badge.clone();
                                row()
                                    .cross_axis_alignment(CrossAxisAlignment::Center)
                                    .modifier(Modifier::new().fill_max_width())
                                    .children(move || {
                                        if let Some(slot) = custom_icon {
                                            provide_context(ContentColor(label_color), move || {
                                                slot.render();
                                            });
                                            spacer().modifier(Modifier::new().width(Dp(8.0)));
                                        } else if let Some(symbol) = icon {
                                            symbol_glyph(symbol, label_color);
                                            spacer().modifier(Modifier::new().width(Dp(8.0)));
                                        }
                                        boxed().modifier(Modifier::new().weight(1.0)).children(
                                            move || {
                                                text(title.clone()).single_line(true);
                                            },
                                        );
                                        if let Some(badge_text) = badge.clone() {
                                            tab_badge_pill(badge_text, badge_bg);
                                        }
                                    });
                            });
                    }
                });
            if let Some(on_select) = on_select {
                sidebar.on_select_shared(on_select);
            }
        });
}

const TAB_TRAVEL_SPRING: (f32, f32) = (17.5, 0.66);
const TAB_SCRUB_SPRING: (f32, f32) = (28.0, 0.72);
const TAB_FLIGHT_LIFT_SPRING: (f32, f32) = (24.0, 0.62);
const TAB_STRETCH_SPRING: (f32, f32) = (24.0, 0.48);
const TAB_BAR_SCALE_SPRING: (f32, f32) = (22.0, 0.64);
const TAB_BAR_SHIFT_SPRING: (f32, f32) = (22.0, 0.70);
const FLOATING_TAB_LENS_GROW_W: f32 = 30.0;
const FLOATING_TAB_LENS_GROW_H: f32 = 18.0;
const FLOATING_TAB_LENS_EDGE_OVERHANG: f32 = 11.0;
const FLOATING_TAB_LENS_STRETCH_W: f32 = 34.0;
const FLOATING_TAB_LENS_STRETCH_H: f32 = -14.0;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct TabScrubPress {
    pub pointer: PointerId,
    pub index: usize,
    pub position: f32,
    pub committed: Option<usize>,
    pub start_x: f32,
    pub start_y: f32,
    pub scrubbing: bool,
    pub edge_overshoot: f32,
}

fn scrub_metrics(rel_x: f32, width: f32, count: usize) -> (usize, f32) {
    if count <= 1 || width <= 0.0 {
        return (0, 0.0);
    }
    let ratio = (rel_x / width).clamp(0.0, 1.0);
    let max_index = (count - 1) as f32;
    let position = (ratio * count as f32 - 0.5).clamp(0.0, max_index);
    let index = (ratio * count as f32).floor().clamp(0.0, max_index) as usize;
    (index, position)
}

fn edge_overshoot_dp(rel_x: f32, width: f32) -> f32 {
    if width <= 0.0 {
        return 0.0;
    }
    let scale = Dp(1.0).to_pixels_f32().max(f32::EPSILON);
    let raw_px = if rel_x < 0.0 {
        rel_x
    } else if rel_x > width {
        rel_x - width
    } else {
        0.0
    };
    let raw_dp = raw_px / scale;
    (raw_dp / 60.0).tanh() * 4.5
}

pub(super) struct FloatingTabPointer {
    pub press: State<Option<TabScrubPress>>,
    pub count: usize,
    pub allow_vertical_scroll_yield: bool,
    pub commit_on_release: bool,
    pub on_select: Option<CallbackWith<usize>>,
}

impl PointerInputModifierNode for FloatingTabPointer {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        if input.pass != PointerEventPass::Main || self.count == 0 {
            return;
        }
        let width = input.computed_data.width.to_f32();
        let height = input.computed_data.height.to_f32();
        let position = input.cursor_position_rel;
        let mut press = self.press.get();
        for change in input.pointer_changes.iter_mut() {
            let sample_pos = change
                .position()
                .map(|point| input.local_to_window.inverse_point(point))
                .or(position);
            let is_left_press = matches!(
                change.content,
                CursorEventContent::Pressed(PressKeyEventType::Left)
            );
            if !is_left_press && press.is_some_and(|active| active.pointer != change.pointer_id) {
                continue;
            }
            if change.is_consumed() {
                if press.is_some_and(|active| active.pointer == change.pointer_id) {
                    press = None;
                }
                continue;
            }
            match change.content {
                CursorEventContent::Pressed(PressKeyEventType::Left) => {
                    if let Some(sample_pos) = sample_pos {
                        let (x, y) = (sample_pos.x, sample_pos.y);
                        if x >= 0.0
                            && x <= width
                            && y >= 0.0
                            && y <= height
                            && change.claim_tap_press()
                        {
                            let (index, scrub_pos) = scrub_metrics(x, width, self.count);
                            press = Some(TabScrubPress {
                                pointer: change.pointer_id,
                                index,
                                position: scrub_pos,
                                committed: None,
                                start_x: x,
                                start_y: y,
                                scrubbing: false,
                                edge_overshoot: 0.0,
                            });
                        }
                    }
                }
                CursorEventContent::Moved(_) => {
                    if let Some(active) = press.as_mut() {
                        if let Some(sample_pos) = sample_pos {
                            let mut yielded = false;
                            if change.gesture_state == GestureState::Dragged && !active.scrubbing {
                                if self.allow_vertical_scroll_yield {
                                    let dx = (sample_pos.x - active.start_x).abs();
                                    let dy = (sample_pos.y - active.start_y).abs();
                                    if dy > dx {
                                        press = None;
                                        yielded = true;
                                    } else {
                                        active.scrubbing = true;
                                    }
                                } else {
                                    active.scrubbing = true;
                                }
                            }
                            if !yielded && let Some(active) = press.as_mut() {
                                let (index, scrub_pos) =
                                    scrub_metrics(sample_pos.x, width, self.count);
                                active.position = scrub_pos;
                                active.edge_overshoot = edge_overshoot_dp(sample_pos.x, width);
                                if change.gesture_state == GestureState::Dragged {
                                    change.consume();
                                    if index != active.index {
                                        active.index = index;
                                        if !self.commit_on_release {
                                            active.committed = Some(index);
                                            if let Some(on_select) = self.on_select {
                                                on_select.call(index);
                                            }
                                        }
                                    }
                                } else {
                                    active.index = index;
                                }
                            }
                        } else if change.gesture_state == GestureState::Dragged {
                            if !self.allow_vertical_scroll_yield {
                                active.scrubbing = true;
                            }
                            change.consume();
                        }
                    }
                }
                CursorEventContent::Released(PressKeyEventType::Left) => {
                    if let Some(active) = press.take() {
                        change.consume();
                        let final_index = sample_pos
                            .map(|p| scrub_metrics(p.x, width, self.count).0)
                            .unwrap_or(active.index);
                        if active.committed != Some(final_index)
                            && let Some(on_select) = self.on_select
                        {
                            on_select.call(final_index);
                        }
                    }
                }
                CursorEventContent::Scroll(ref scroll) if press.is_some() => {
                    let active = press.expect("checked is_some");
                    if !self.allow_vertical_scroll_yield
                        || active.scrubbing
                        || scroll.delta_x.abs() >= scroll.delta_y.abs()
                    {
                        change.consume();
                    } else {
                        press = None;
                    }
                }
                CursorEventContent::Cancelled(_) | CursorEventContent::Scroll(_) => {
                    press = None;
                }
                _ => {}
            }
        }
        if self.press.is_alive() && self.press.get() != press {
            self.press.set(press);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct TabLensTarget {
    pub position: f32,
    pub held: bool,
    pub edge_overshoot: f32,
}

/// Spring-driven position, refractive lens lift, jelly squash-and-stretch, and outer bar response
/// for floating capsule navigation controls.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct TabLensMotion {
    position: Animatable,
    press_lift: LensLiftMotion,
    flight_lift: Animatable,
    stretch: Animatable,
    bar_scale: Animatable,
    bar_shift: Animatable,
    held: bool,
    delta: FrameDelta,
}

impl TabLensMotion {
    pub(super) fn new(initial: f32) -> Self {
        Self {
            position: Animatable::spring(initial, TAB_TRAVEL_SPRING.0, TAB_TRAVEL_SPRING.1),
            press_lift: LensLiftMotion::new(false),
            flight_lift: Animatable::spring(
                0.0,
                TAB_FLIGHT_LIFT_SPRING.0,
                TAB_FLIGHT_LIFT_SPRING.1,
            ),
            stretch: Animatable::spring(0.0, TAB_STRETCH_SPRING.0, TAB_STRETCH_SPRING.1),
            bar_scale: Animatable::spring(1.0, TAB_BAR_SCALE_SPRING.0, TAB_BAR_SCALE_SPRING.1),
            bar_shift: Animatable::spring(0.0, TAB_BAR_SHIFT_SPRING.0, TAB_BAR_SHIFT_SPRING.1),
            held: false,
            delta: FrameDelta::default(),
        }
    }

    pub(super) fn position(&self) -> f32 {
        self.position.value()
    }

    /// Clamped lift factor in `[0.0, 1.0]` for opacity, blending, and rest-pill crossfade.
    pub(super) fn lift(&self) -> f32 {
        self.press_lift
            .value()
            .max(self.flight_lift.value().clamp(0.0, 1.0))
    }

    /// Non-negative lift factor preserving spring overshoot above `1.0` for lens geometry.
    pub(super) fn lift_scale(&self) -> f32 {
        self.press_lift
            .scale_value()
            .max(self.flight_lift.value().max(0.0))
    }

    /// Signed velocity-driven jelly deformation (`> 0` stretched wide/flat, `< 0` landing bounce).
    pub(super) fn stretch(&self) -> f32 {
        self.stretch.value()
    }

    pub(super) fn bar_scale(&self) -> f32 {
        self.bar_scale.value().clamp(0.95, 1.08)
    }

    pub(super) fn bar_shift_dp(&self) -> f32 {
        self.bar_shift.value()
    }

    fn flight_drive(&self) -> f32 {
        if self.position.is_idle() {
            return 0.0;
        }
        let travel = (self.position.value() - self.position.target()).abs();
        let speed = self.position.velocity().abs();
        (travel.min(1.0) * 1.05 + (speed / 7.0).min(1.0) * 0.55).clamp(0.0, 1.0)
    }

    fn stretch_drive(&self, prev_speed: f32, dt: f32) -> f32 {
        if self.position.is_idle() {
            return 0.0;
        }
        let speed = self.position.velocity().abs();
        let speed_term = (speed / 13.0).tanh();
        let speed_rate = if dt > 1.0e-5 {
            (speed - prev_speed) / dt
        } else {
            0.0
        };
        let brake_term = ((-speed_rate).max(0.0) / 95.0).min(0.60);
        (speed_term - brake_term).clamp(-0.55, 1.0)
    }

    fn bar_scale_drive(&self) -> f32 {
        if self.held {
            1.038
        } else {
            1.0 + 0.015 * self.flight_lift.value().clamp(0.0, 1.0)
        }
    }
}

impl Motion for TabLensMotion {
    type Target = TabLensTarget;

    fn is_settled_at(&self, target: &TabLensTarget) -> bool {
        self.held == target.held
            && self.position.target() == target.position
            && self.position.is_idle()
            && self.press_lift.is_idle_at(target.held)
            && self.flight_lift.target() == 0.0
            && self.flight_lift.is_idle()
            && self.stretch.target() == 0.0
            && self.stretch.is_idle()
            && self.bar_scale.target() == (if target.held { 1.038 } else { 1.0 })
            && self.bar_scale.is_idle()
            && self.bar_shift.target() == target.edge_overshoot
            && self.bar_shift.is_idle()
    }

    fn retarget(&mut self, target: TabLensTarget, now: Instant) {
        self.advance(now);
        if self.held != target.held {
            let (omega, zeta) = if target.held {
                TAB_SCRUB_SPRING
            } else {
                TAB_TRAVEL_SPRING
            };
            self.position = Animatable::spring(self.position.value(), omega, zeta)
                .with_velocity(self.position.velocity());
            self.held = target.held;
        }
        self.position.set_target(target.position);
        self.press_lift.set_held(target.held, now);
        self.bar_shift.set_target(target.edge_overshoot);
        self.bar_scale.set_target(self.bar_scale_drive());
    }

    fn advance(&mut self, now: Instant) -> bool {
        let dt = self.delta.step(now);
        let prev_speed = self.position.velocity().abs();
        self.position.tick(dt);
        self.flight_lift.set_target(self.flight_drive());
        self.flight_lift.tick(dt);
        self.stretch.set_target(self.stretch_drive(prev_speed, dt));
        self.stretch.tick(dt);
        self.bar_scale.set_target(self.bar_scale_drive());
        self.bar_scale.tick(dt);
        self.bar_shift.tick(dt);
        let lifting = self.press_lift.tick(dt, now);
        lifting
            || !self.position.is_idle()
            || !self.flight_lift.is_idle()
            || !self.stretch.is_idle()
            || !self.bar_scale.is_idle()
            || !self.bar_shift.is_idle()
    }
}

/// Geometry specification for a lifted refractive capsule lens sliding across equal-width slots.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct FloatingLensSpec {
    pub position: f32,
    pub lift: f32,
    pub lift_scale: f32,
    pub stretch: f32,
    pub count: usize,
    pub grow_w: f32,
    pub grow_h: f32,
    pub stretch_w: f32,
    pub stretch_h: f32,
    pub edge_overhang: f32,
    pub inset: f32,
}

impl FloatingLensSpec {
    fn effective_growth(self, height_dp: f32) -> (f32, f32, f32) {
        let lift_alpha = self.lift.clamp(0.0, 1.0);
        let lift_geom = self.lift_scale.max(0.0);
        let base_h = (height_dp - self.inset * 2.0).max(0.0);
        let grow_w = (self.grow_w * lift_geom + self.stretch_w * self.stretch * lift_alpha)
            .max(-(self.grow_w.max(0.0) * 0.5));
        let raw_grow_h = self.grow_h * lift_geom + self.stretch_h * self.stretch * lift_alpha;
        let min_lens_h = (base_h - 4.0).max(1.0);
        let grow_h = (base_h + raw_grow_h).max(min_lens_h) - base_h;
        let overhang = self.edge_overhang * lift_geom + 4.0 * self.stretch.abs() * lift_alpha;
        (grow_w, grow_h, overhang)
    }

    pub(super) fn rect_dp(self, width_dp: f32, height_dp: f32) -> Option<[f32; 4]> {
        let lift_alpha = self.lift.clamp(0.0, 1.0);
        if self.count == 0 || lift_alpha <= 0.001 || width_dp <= 0.0 || height_dp <= 0.0 {
            return None;
        }
        let slot_w = width_dp / self.count as f32;
        let base_w = (slot_w - self.inset * 2.0).max(0.0);
        let base_h = (height_dp - self.inset * 2.0).max(0.0);
        let (grow_w, grow_h, overhang) = self.effective_growth(height_dp);
        let lens_w = base_w + grow_w;
        let lens_h = base_h + grow_h;
        let ideal_x = slot_w * self.position + self.inset - grow_w * 0.5;
        let min_x = -overhang;
        let max_x = (width_dp - lens_w + overhang).max(min_x);
        let lens_x = ideal_x.clamp(min_x, max_x);
        let lens_y = self.inset - grow_h * 0.5;
        Some([lens_x, lens_y, lens_w, lens_h])
    }

    fn invert_bar_size_dp(self, lens_w_dp: f32, lens_h_dp: f32) -> [f32; 2] {
        let lift_alpha = self.lift.clamp(0.0, 1.0);
        let lift_geom = self.lift_scale.max(0.0);
        let grow_w = (self.grow_w * lift_geom + self.stretch_w * self.stretch * lift_alpha)
            .max(-(self.grow_w.max(0.0) * 0.5));
        let raw_grow_h = self.grow_h * lift_geom + self.stretch_h * self.stretch * lift_alpha;
        let bar_w = ((lens_w_dp - grow_w + self.inset * 2.0) * self.count as f32).max(1.0);
        let candidate_h = lens_h_dp - raw_grow_h + self.inset * 2.0;
        let bar_h = candidate_h.max(1.0);
        let (_, eff_grow_h, _) = self.effective_growth(bar_h);
        let exact_h = (lens_h_dp - eff_grow_h + self.inset * 2.0).max(1.0);
        [bar_w, exact_h]
    }
}

#[derive(Clone, Copy, PartialEq)]
struct LensAlignedContentLayout {
    spec: FloatingLensSpec,
}

impl LayoutPolicy for LensAlignedContentLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let lens_w = parent.width.resolve_max().unwrap_or(Px::ZERO);
        let lens_h = parent.height.resolve_max().unwrap_or(Px::ZERO);
        let mut result = LayoutResult::new(ComputedData {
            width: lens_w,
            height: lens_h,
        });
        if let Some(&content) = scope.children().first() {
            let scale = Dp(1.0).to_pixels_f32().max(f32::EPSILON);
            let [bar_w_dp, bar_h_dp] = self
                .spec
                .invert_bar_size_dp(lens_w.to_f32() / scale, lens_h.to_f32() / scale);
            let bar_w = Px((bar_w_dp * scale).round() as i32).max(Px::ZERO);
            let bar_h = Px((bar_h_dp * scale).round() as i32).max(Px::ZERO);
            content.measure(scope, &Constraint::exact(bar_w, bar_h))?;
            if let Some([lx, ly, _, _]) = self.spec.rect_dp(bar_w_dp, bar_h_dp) {
                result.place_child(
                    content,
                    PxPosition::from_f32_xy((-lx * scale).round(), (-ly * scale).round()),
                );
            } else {
                result.place_child(content, PxPosition::ZERO);
            }
        }
        Ok(result)
    }
}

/// Lays out a base slot container at child 0 and places an optional non-expanding foreground lens
/// sibling at child 1 without altering the container's reported size.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct FloatingLensOverlayLayout {
    pub spec: FloatingLensSpec,
}

impl LayoutPolicy for FloatingLensOverlayLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let children = scope.children();
        let Some(&base) = children.first() else {
            return Ok(LayoutResult::new(ComputedData::min_from_constraint(
                scope.parent_constraint().as_ref(),
            )));
        };
        let base_size = base
            .measure(scope, scope.parent_constraint().as_ref())?
            .size();
        let mut result = LayoutResult::new(base_size);
        result.place_child(base, PxPosition::ZERO);
        if let Some(&overlay) = children.get(1) {
            let scale = Dp(1.0).to_pixels_f32();
            if let Some([lx, ly, lw, lh]) = self.spec.rect_dp(
                base_size.width.to_f32() / scale,
                base_size.height.to_f32() / scale,
            ) {
                let lens_w = Px((lw * scale).round() as i32).max(Px::ZERO);
                let lens_h = Px((lh * scale).round() as i32).max(Px::ZERO);
                overlay.measure(scope, &Constraint::exact(lens_w, lens_h))?;
                result.place_child(
                    overlay,
                    PxPosition::from_f32_xy((lx * scale).round(), (ly * scale).round()),
                );
            }
        }
        Ok(result)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct FloatingLensOverlayDraw {
    opacity: f32,
    optics: LiquidLensOptics,
}

impl DrawModifierNode for FloatingLensOverlayDraw {
    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent) {
        let scale = Dp(1.0).to_pixels_f32();
        if let Some(size) = ctx.render_input.metadata_mut().computed_data() {
            let width_dp = size.width.to_f32() / scale;
            let height_dp = size.height.to_f32() / scale;
            if width_dp > 0.0 && height_dp > 0.0 && self.opacity > 0.001 {
                ctx.render_input
                    .metadata_mut()
                    .fragment_mut()
                    .push_draw_command(LiquidLensCommand {
                        element: LiquidGlassElement {
                            x: 0.0,
                            y: 0.0,
                            width: width_dp,
                            height: height_dp,
                            radius: width_dp.min(height_dp) * 0.5,
                            tint: [0.0; 4],
                        },
                        pixels_per_point: scale,
                        opacity: self.opacity.clamp(0.0, 1.0),
                        optics: self.optics,
                    });
            }
        }
        content.draw(ctx.render_input);
    }
}

/// Renders only the foreground refractive lens surface with pass-through input and semantics.
#[tessera]
pub(super) fn floating_lens_overlay(opacity: f32, optics: Option<LiquidLensOptics>) {
    let treatment = super::glass::resolve_glass_treatment(
        use_context::<super::theme::LiquidGlassPreference>().map(|pref| pref.get()),
    );
    if treatment.reduce_transparency {
        return;
    }
    spacer().modifier(
        Modifier::new()
            .fill_max_size()
            .push_draw(FloatingLensOverlayDraw {
                opacity,
                optics: optics.unwrap_or_default(),
            }),
    );
}

/// Draws the resting recessed pill behind floating capsule items.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct FloatingTabPillDraw {
    pub dark: bool,
    pub spec: FloatingLensSpec,
    pub treatment: super::glass::GlassTreatment,
}

impl DrawModifierNode for FloatingTabPillDraw {
    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent) {
        let scale = Dp(1.0).to_pixels_f32();
        let Some(size) = ctx.render_input.metadata_mut().computed_data() else {
            content.draw(ctx.render_input);
            return;
        };
        let (width, height) = (size.width.to_f32() / scale, size.height.to_f32() / scale);
        let lift = self.spec.lift.clamp(0.0, 1.0);
        let pill_opacity = if self.treatment.reduce_transparency {
            1.0
        } else {
            1.0 - lift
        };
        if self.spec.count > 0 && pill_opacity > 0.0 {
            let slot_w = width / self.spec.count as f32;
            let clamped = self.spec.position.clamp(0.0, (self.spec.count - 1) as f32);
            let command = LiquidGlassCommand {
                material: super::glass::recessed_pill_material_with_treatment(
                    self.dark,
                    self.treatment,
                ),
                elements: vec![LiquidGlassElement {
                    x: slot_w * clamped,
                    y: 0.0,
                    width: slot_w,
                    height,
                    radius: slot_w.min(height) * 0.5,
                    tint: [0.0; 4],
                }],
                smoothness: 0.0,
                pixels_per_point: scale,
                opacity: pill_opacity,
                dark: self.dark,
            };
            ctx.render_input
                .metadata_mut()
                .fragment_mut()
                .push_draw_command(command);
        }
        content.draw(ctx.render_input);
    }
}

pub(super) struct FloatingCapsuleItemSemantics {
    pub role: Role,
    pub label: String,
    pub description: Option<String>,
    pub selected: bool,
    pub radio_toggle: bool,
    pub activate: Callback,
}

impl SemanticsModifierNode for FloatingCapsuleItemSemantics {
    fn apply(
        &self,
        node: &mut AccessibilityNode,
        handler: &mut Option<AccessibilityActionHandler>,
    ) {
        node.role = Some(self.role);
        node.label = Some(self.label.clone());
        node.description = self.description.clone();
        node.hide_descendants = true;
        if self.radio_toggle {
            node.selected = None;
            node.toggled = Some(if self.selected {
                Toggled::True
            } else {
                Toggled::False
            });
        } else {
            node.selected = Some(self.selected);
            node.toggled = None;
        }
        node.actions.push(AxAction::Click);
        let activate = self.activate;
        *handler = Some(Box::new(move |action| {
            if action == AxAction::Click {
                activate.call();
            }
        }));
    }
}

#[tessera]
fn floating_tab_lens_content(
    items: Vec<TabItem>,
    selection: usize,
    spec: FloatingLensSpec,
    tint_color: Color,
    theme: CupertinoTheme,
) {
    let lift_alpha = spec.lift.clamp(0.0, 1.0);
    layout(LensAlignedContentLayout { spec })
        .modifier(
            Modifier::new()
                .fill_max_size()
                .clip_shape(Shape::CAPSULE)
                .alpha(lift_alpha),
        )
        .child(move || {
            let items = items.clone();
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
                    for (index, item) in items.iter().cloned().enumerate() {
                        floating_tab_item_visual(item, index == selection, tint_color, theme);
                    }
                });
        });
}

#[tessera]
fn floating_tab_lens_layer(
    items: Vec<TabItem>,
    selection: usize,
    spec: FloatingLensSpec,
    tint_color: Color,
    theme: CupertinoTheme,
    dark: bool,
) {
    let lift_alpha = spec.lift.clamp(0.0, 1.0);
    layout(Stack)
        .modifier(Modifier::new().fill_max_size())
        .child(move || {
            floating_tab_lens_content(items.clone(), selection, spec, tint_color, theme);
            floating_lens_overlay(lift_alpha)
                .optics(LiquidLensOptics::floating_tab(dark, lift_alpha));
        });
}

#[tessera]
fn floating_tab_capsule(
    selection: usize,
    items: Vec<TabItem>,
    on_select: Option<CallbackWith<usize>>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let tint_color = match use_context::<AccentColor>() {
        Some(accent) => accent.get().0,
        None => theme.tint_color(),
    };
    let count = items.len();
    let max_index = count.saturating_sub(1);
    let rest_index = selection.min(max_index) as f32;
    let press = remember(|| None::<TabScrubPress>);
    let scrub = press.get();
    let lens_target = match scrub {
        Some(active) => TabLensTarget {
            position: active.position,
            held: true,
            edge_overshoot: active.edge_overshoot,
        },
        None => TabLensTarget {
            position: rest_index,
            held: false,
            edge_overshoot: 0.0,
        },
    };
    let lens_motion = remember(|| TabLensMotion::new(rest_index));
    launch(
        (
            lens_target.position.to_bits(),
            lens_target.held,
            lens_target.edge_overshoot.to_bits(),
        ),
        animate_to(lens_motion, lens_target),
    );
    let (animated_pos, lift, lift_scale, stretch, bar_scale, bar_shift_dp) =
        lens_motion.with(|m| {
            (
                m.position(),
                m.lift(),
                m.lift_scale(),
                m.stretch(),
                m.bar_scale(),
                m.bar_shift_dp(),
            )
        });
    let dark = theme.appearance == Appearance::Dark;
    let treatment = super::glass::resolve_glass_treatment(
        use_context::<super::theme::LiquidGlassPreference>().map(|pref| pref.get()),
    );
    let spec = FloatingLensSpec {
        position: animated_pos,
        lift,
        lift_scale,
        stretch,
        count,
        grow_w: FLOATING_TAB_LENS_GROW_W,
        grow_h: FLOATING_TAB_LENS_GROW_H,
        stretch_w: FLOATING_TAB_LENS_STRETCH_W,
        stretch_h: FLOATING_TAB_LENS_STRETCH_H,
        edge_overhang: FLOATING_TAB_LENS_EDGE_OVERHANG,
        inset: 0.0,
    };
    let lens_active = lift > 0.001 && !treatment.reduce_transparency;
    let bar_shift_px = Dp(f64::from(bar_shift_dp)).to_pixels_f32();
    visual_layer()
        .scale(bar_scale)
        .translation(PxPosition::from_f32_xy(bar_shift_px, 0.0))
        .pivot([0.5, 0.5])
        .child(move || {
            let items = items.clone();
            glass()
                .material(GlassMaterial::Regular)
                .appearance(GlassAppearance::from(theme.appearance))
                .padding(Dp(4.0))
                .block_input(true)
                .accessibility_role(Role::TabList)
                .modifier(Modifier::new().fill_max_size())
                .child(move || {
                    let items = items.clone();
                    layout(FloatingLensOverlayLayout { spec })
                        .modifier(Modifier::new().fill_max_size())
                        .child(move || {
                            let items_for_overlay = items.clone();
                            row()
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .modifier(
                                    Modifier::new()
                                        .fill_max_size()
                                        .push_pointer_input(FloatingTabPointer {
                                            press,
                                            count,
                                            allow_vertical_scroll_yield: false,
                                            commit_on_release: true,
                                            on_select,
                                        })
                                        .push_draw(FloatingTabPillDraw {
                                            dark,
                                            spec,
                                            treatment,
                                        }),
                                )
                                .children(move || {
                                    for (index, item) in items.iter().cloned().enumerate() {
                                        let active_weight = if lens_active {
                                            let base = (1.0 - (index as f32 - animated_pos).abs())
                                                .clamp(0.0, 1.0);
                                            base * (1.0 - lift)
                                        } else {
                                            (1.0 - (index as f32 - animated_pos).abs())
                                                .clamp(0.0, 1.0)
                                        };
                                        let tab_item = floating_tab_item(
                                            index,
                                            item,
                                            index == selection,
                                            active_weight,
                                            tint_color,
                                            theme,
                                        );
                                        if let Some(on_select) = on_select {
                                            tab_item.on_select_shared(on_select);
                                        }
                                    }
                                });
                            if lens_active {
                                floating_tab_lens_layer(
                                    items_for_overlay,
                                    selection,
                                    spec,
                                    tint_color,
                                    theme,
                                    dark,
                                );
                            }
                        });
                });
        });
}

#[tessera]
fn floating_tab_item_visual(item: TabItem, is_selected: bool, ink: Color, theme: CupertinoTheme) {
    let title = item.title;
    let badge = item.badge;
    let icon = item.icon;
    let custom_icon = item.custom_icon;
    let has_icon = custom_icon.is_some() || icon.is_some();
    let badge_bg = theme.system_red();
    boxed()
        .alignment(Alignment::Center)
        .modifier(
            Modifier::new()
                .weight(1.0)
                .fill_max_height()
                .clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }),
        )
        .children(move || {
            let badge = badge.clone();
            let title = title.clone();
            column()
                .main_axis_alignment(MainAxisAlignment::Center)
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    if has_icon {
                        let badge = badge.clone();
                        boxed().alignment(Alignment::TopEnd).children(move || {
                            boxed()
                                .modifier(Modifier::new().padding_symmetric(Dp(6.0), Dp(1.0)))
                                .children(move || {
                                    if let Some(slot) = custom_icon {
                                        provide_context(ContentColor(ink), move || {
                                            slot.render();
                                        });
                                    } else if let Some(symbol) = icon {
                                        symbol_glyph(symbol, ink);
                                    }
                                });
                            if let Some(badge_text) = badge.clone() {
                                tab_badge_pill(badge_text, badge_bg);
                            }
                        });
                        spacer().modifier(Modifier::new().height(Dp(2.0)));
                    }
                    let badge_inline = if !has_icon { badge.clone() } else { None };
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .children(move || {
                            text(title.clone())
                                .single_line(true)
                                .style(TextStyle {
                                    font_size: Dp(10.0),
                                    line_height: Dp(12.0),
                                    font_weight: if is_selected { 600 } else { 500 },
                                    ..Default::default()
                                })
                                .color(ink);
                            if let Some(badge_text) = badge_inline.clone() {
                                spacer().modifier(Modifier::new().width(Dp(4.0)));
                                tab_badge_pill(badge_text, badge_bg);
                            }
                        });
                });
        });
}

#[tessera]
fn floating_tab_item(
    index: usize,
    item: TabItem,
    is_selected: bool,
    active_weight: f32,
    tint_color: Color,
    theme: CupertinoTheme,
    on_select: Option<CallbackWith<usize>>,
) {
    let focus_requester = remember(FocusRequester::new).get();
    let held = remember(|| false);
    if held.get() && !focus_requester.is_focused() {
        held.set(false);
    }
    let click = match on_select {
        Some(callback) => Callback::new(move || callback.call(index)),
        None => Callback::noop(),
    };
    let dark = theme.appearance == Appearance::Dark;
    let inactive_ink = if dark {
        theme.glass_ink_color().with_alpha(0.94)
    } else {
        theme.glass_ink_color()
    };
    let ink = if active_weight >= 1.0 {
        tint_color
    } else if active_weight <= 0.0 {
        inactive_ink
    } else {
        mix(inactive_ink, tint_color, active_weight)
    };
    let item_modifier = Modifier::new()
        .weight(1.0)
        .fill_max_height()
        .focusable()
        .focus_requester(focus_requester)
        .push_keyboard_input(ChoiceKeyboard {
            enabled: true,
            held,
            activate: click,
        })
        .push_semantics(FloatingCapsuleItemSemantics {
            role: Role::Tab,
            label: item.title.clone(),
            description: item.badge.clone(),
            selected: is_selected,
            radio_toggle: false,
            activate: click,
        });

    let title = item.title;
    let badge = item.badge;
    let icon = item.icon;
    let custom_icon = item.custom_icon;
    let has_icon = custom_icon.is_some() || icon.is_some();
    let badge_bg = theme.system_red();
    boxed()
        .alignment(Alignment::Center)
        .modifier(item_modifier)
        .children(move || {
            let badge = badge.clone();
            let title = title.clone();
            column()
                .main_axis_alignment(MainAxisAlignment::Center)
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    if has_icon {
                        let badge = badge.clone();
                        boxed().alignment(Alignment::TopEnd).children(move || {
                            boxed()
                                .modifier(Modifier::new().padding_symmetric(Dp(6.0), Dp(1.0)))
                                .children(move || {
                                    if let Some(slot) = custom_icon {
                                        provide_context(ContentColor(ink), move || {
                                            slot.render();
                                        });
                                    } else if let Some(symbol) = icon {
                                        symbol_glyph(symbol, ink);
                                    }
                                });
                            if let Some(badge_text) = badge.clone() {
                                tab_badge_pill(badge_text, badge_bg);
                            }
                        });
                        spacer().modifier(Modifier::new().height(Dp(2.0)));
                    }
                    let badge_inline = if !has_icon { badge.clone() } else { None };
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .children(move || {
                            text(title.clone())
                                .single_line(true)
                                .style(TextStyle {
                                    font_size: Dp(10.0),
                                    line_height: Dp(12.0),
                                    font_weight: if is_selected { 600 } else { 500 },
                                    ..Default::default()
                                })
                                .color(ink)
                                .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                                    hidden: true,
                                    ..Default::default()
                                }));
                            if let Some(badge_text) = badge_inline.clone() {
                                spacer().modifier(Modifier::new().width(Dp(4.0)));
                                tab_badge_pill(badge_text, badge_bg);
                            }
                        });
                });
        });
}

#[tessera]
fn tab_badge_pill(badge_text: String, background: Color) {
    boxed()
        .alignment(Alignment::Center)
        .modifier(
            Modifier::new()
                .default_min_size(Dp(18.0), Dp(18.0))
                .background_with_shape(background, Shape::CAPSULE)
                .padding_symmetric(Dp(5.0), Dp(2.0))
                .clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }),
        )
        .children(move || {
            text(badge_text.clone())
                .single_line(true)
                .style(TextStyle {
                    font_size: Dp(12.0),
                    line_height: Dp(14.0),
                    font_weight: 500,
                    ..Default::default()
                })
                .color(Color::WHITE);
        });
}
