//! Tab views that switch between pages of content.
//!
//! ## Usage
//!
//! Divide settings, inspectors, or top-level app destinations into pages chosen from a tab bar,
//! floating Liquid Glass capsule, or adaptive sidebar.

use std::time::Duration;

use tessera_foundation::modifier::{
    InteractionState, ModifierExt as _, SelectableArgs, SemanticsArgs,
};
use tessera_ui::{
    AxisConstraint, Callback, CallbackWith, Color, ComputedData, Constraint, Dp,
    DrawModifierContent, DrawModifierContext, DrawModifierNode, FocusRequester, LayoutPolicy,
    LayoutResult, MeasurementError, Modifier, Px, PxPosition, RenderSlot, RenderSlotWith,
    accesskit::Role,
    launch,
    layout::{LayoutChild, MeasureScope, Stack, layout},
    modifier::ModifierCapabilityExt as _,
    provide_context, remember, tessera, use_context,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment, MainAxisAlignment},
    animation::{Animatable, SpringMotion, animate_to},
    boxed::boxed,
    column::column,
    modifier::ModifierExt as _,
    pipelines::{
        liquid_glass::{LiquidGlassCommand, LiquidGlassElement},
        perceptual_fill::{PerceptualFillCommand, PerceptualLine},
    },
    row::row,
    shape_def::Shape,
    spacer::spacer,
};

use super::{
    glass::{GlassAppearance, GlassMaterial, glass, recessed_pill_material},
    list::{ListStyle, list, list_row},
    motion::{Eased, mix},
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
const FLOATING_BAR_HORIZONTAL_MARGIN: Dp = Dp(16.0);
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
    let margin_bottom = Px::from(FLOATING_BAR_BOTTOM_MARGIN);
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
        let width_dp = f64::from(Dp::from_pixels_f32(size.width.to_f32()).0);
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

const TAB_PRESS_FADE: Duration = Duration::from_millis(110);

#[derive(Clone, Copy, PartialEq)]
struct SlidingRecessedGlassPillDraw {
    dark: bool,
    position: f32,
    count: usize,
}

impl DrawModifierNode for SlidingRecessedGlassPillDraw {
    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent) {
        let scale = Dp(1.0).to_pixels_f32();
        if self.count > 0
            && let Some(size) = ctx.render_input.metadata_mut().computed_data()
        {
            let (width, height) = (size.width.to_f32() / scale, size.height.to_f32() / scale);
            let slot_w = width / self.count as f32;
            let clamped = self.position.clamp(0.0, (self.count - 1) as f32);
            let command = LiquidGlassCommand {
                material: recessed_pill_material(self.dark),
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
                opacity: 1.0,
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
    let max_index = items.len().saturating_sub(1);
    let target_index = selection.min(max_index) as f32;
    let pill_pos = remember(|| SpringMotion::new(Animatable::spring(target_index, 12.0, 0.76)));
    launch(target_index.to_bits(), animate_to(pill_pos, target_index));
    let animated_pos = pill_pos.with(SpringMotion::value);
    let dark = theme.appearance == Appearance::Dark;
    let count = items.len();
    glass()
        .material(GlassMaterial::Regular)
        .appearance(GlassAppearance::from(theme.appearance))
        .padding(Dp(4.0))
        .block_input(true)
        .accessibility_role(Role::TabList)
        .modifier(Modifier::new().fill_max_size())
        .child(move || {
            let items = items.clone();
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_size()
                        .push_draw(SlidingRecessedGlassPillDraw {
                            dark,
                            position: animated_pos,
                            count,
                        }),
                )
                .children(move || {
                    for (index, item) in items.iter().cloned().enumerate() {
                        let tab_item =
                            floating_tab_item(index, item, index == selection, tint_color, theme);
                        if let Some(on_select) = on_select {
                            tab_item.on_select_shared(on_select);
                        }
                    }
                });
        });
}

#[tessera]
fn floating_tab_item(
    index: usize,
    item: TabItem,
    is_selected: bool,
    tint_color: Color,
    theme: CupertinoTheme,
    on_select: Option<CallbackWith<usize>>,
) {
    let focus_requester = remember(FocusRequester::new).get();
    let interaction = remember(InteractionState::new);
    let pressed = interaction.with(InteractionState::is_pressed);
    let press_motion = remember(|| Eased::new(if pressed { 1.0 } else { 0.0 }, TAB_PRESS_FADE));
    launch(
        pressed,
        animate_to(press_motion, if pressed { 1.0 } else { 0.0 }),
    );
    let press_t = press_motion.with(Eased::value);
    let click = match on_select {
        Some(callback) => Callback::new(move || callback.call(index)),
        None => Callback::noop(),
    };
    let dark = theme.appearance == Appearance::Dark;
    let base_ink = if is_selected {
        tint_color
    } else {
        theme
            .glass_ink_color()
            .with_alpha(if dark { 0.94 } else { 0.82 })
    };
    let ink = mix(base_ink, base_ink.with_alpha(base_ink.a * 0.65), press_t);
    let item_modifier = Modifier::new()
        .weight(1.0)
        .fill_max_height()
        .selectable(SelectableArgs {
            selected: is_selected,
            on_click: click,
            role: Some(Role::Tab),
            label: Some(item.title.clone()),
            description: item.badge.clone(),
            focus_requester: Some(focus_requester),
            interaction_state: Some(interaction),
            ..Default::default()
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
                                    font_size: Dp(11.0),
                                    line_height: Dp(13.0),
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
                .background_with_shape(background, Shape::CAPSULE)
                .padding_symmetric(Dp(5.0), Dp(1.0))
                .clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }),
        )
        .children(move || {
            text(badge_text.clone())
                .single_line(true)
                .style(TextStyle {
                    font_size: Dp(10.0),
                    line_height: Dp(12.0),
                    font_weight: 700,
                    ..Default::default()
                })
                .color(Color::WHITE);
        });
}
