//! Window toolbars with titles, navigation, fused glass groups, and toolbar buttons.
//!
//! ## Usage
//!
//! Title a window or page and offer navigation and actions in unified or floating Liquid Glass
//! toolbars.

use std::sync::Arc;

use glam::Vec2;
use tessera_foundation::modifier::{ClickableArgs, InteractionState, ModifierExt as _};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, Callback, Color, ComputedData, Constraint, Dp,
    DrawModifierContent, DrawModifierContext, DrawModifierNode, FocusRequester, Insets,
    LayoutPolicy, LayoutResult, MeasurementError, Modifier, Px, PxPosition, RenderSlot,
    SemanticsModifierNode, WindowInsets,
    accesskit::{Role, Toggled},
    launch,
    layout::{MeasureScope, Stack, layout},
    modifier::ModifierCapabilityExt as _,
    provide_context, remember,
    renderer::AppTitleBar,
    tessera, use_context, visual_layer,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    animation::{Animatable, SpringMotion, animate_to},
    boxed::boxed,
    column::column,
    flow_row::flow_row,
    modifier::ModifierExt as _,
    pipelines::{
        path_stroke::command::PathStrokeCommand,
        perceptual_fill::{PerceptualFillCommand, PerceptualStroke},
    },
    res::I18N,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};

use super::{
    divider::divider,
    glass::{GlassAppearance, GlassMaterial, glass},
    motion::GLASS_PRESS_SPRING,
    text::text,
    theme::{
        AccentColor, Appearance, ContentColor, CupertinoIdiom, CupertinoTheme, TextStyle, srgb,
    },
};

#[cfg(test)]
#[path = "toolbar_tests.rs"]
mod tests;

const HEIGHT: Dp = Dp(52.0);
const TOUCH_HEIGHT: Dp = Dp(54.0);
const CONTROLS_WIDTH: f64 = 92.0;
const ITEM_SIZE: Dp = Dp(36.0);
const TOUCH_ITEM_SIZE: Dp = Dp(44.0);
const ITEM_SPACING: Dp = Dp(8.0);

/// Chrome treatment for a [`toolbar`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolbarStyle {
    /// Uses [`Self::Floating`] on touch idioms and [`Self::Unified`] on desktop.
    #[default]
    Automatic,
    /// Solid window header bar separated from content by a bottom hairline divider.
    Unified,
    /// Transparent overlay bar without a bottom divider so glass items float over content.
    Floating,
}

/// Context marker provided to [`toolbar_button`]s inside a [`toolbar_group`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ToolbarGroupContext;

/// A symbol drawn inside a [`toolbar_button`] or tab item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarSymbol {
    /// A leading chevron for returning to the previous page.
    Back,
    /// A window frame with a leading sidebar column.
    Sidebar,
    /// A magnifying glass for search actions.
    Search,
    /// An open box with an upward arrow for sharing or exporting.
    Share,
    /// Three centered horizontal lines of decreasing width for filtering.
    Filter,
    /// A half-filled contrast circle for toggling appearance.
    Appearance,
    /// A window frame with a trailing inspector column.
    Inspector,
    /// A centered plus sign for creating items.
    Add,
    /// Three horizontal ellipsis dots for secondary overflow menus.
    More,
}

pub(super) fn window_background(appearance: Appearance) -> Color {
    CupertinoTheme { appearance }.window_background()
}

/// # toolbar
///
/// Shows a top bar with optional window controls, leading navigation, title, and trailing actions.
///
/// ## Usage
///
/// Place at the top of a window or page to title content and offer navigation or action buttons.
///
/// ## Parameters
///
/// - `title` — inline title shown after leading navigation items.
/// - `navigation` — leading navigational items, usually [`toolbar_button`]s.
/// - `actions` — trailing items, usually [`toolbar_button`]s, [`toolbar_group`]s, and
///   [`toolbar_spacer`]s.
/// - `search` — optional trailing search field.
/// - `style` — unified header bar or floating overlay; defaults to [`ToolbarStyle::Automatic`].
/// - `window_chrome` — reserves room for system window controls, or draws custom window controls
///   when no system title bar is active; defaults to `false`.
/// - `modifier` — layout and semantics overrides.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::toolbar::{
///     ToolbarStyle, ToolbarSymbol, toolbar, toolbar_button, toolbar_group,
/// };
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn document_toolbar() {
///     toolbar()
///         .style(ToolbarStyle::Floating)
///         .title("Documents")
///         .navigation(|| {
///             toolbar_button()
///                 .symbol(ToolbarSymbol::Back)
///                 .accessibility_label("Back")
///                 .on_click(|| {});
///         })
///         .actions(|| {
///             toolbar_group().content(|| {
///                 toolbar_button()
///                     .symbol(ToolbarSymbol::Filter)
///                     .accessibility_label("Filter")
///                     .on_click(|| {});
///                 toolbar_button()
///                     .symbol(ToolbarSymbol::Share)
///                     .accessibility_label("Share")
///                     .on_click(|| {});
///             });
///         });
/// }
/// ```
#[tessera]
pub fn toolbar(
    #[prop(into)] title: Option<String>,
    navigation: Option<RenderSlot>,
    actions: Option<RenderSlot>,
    search: Option<RenderSlot>,
    style: Option<ToolbarStyle>,
    window_chrome: Option<bool>,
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
    let floating = match style.unwrap_or_default() {
        ToolbarStyle::Automatic => idiom.is_touch(),
        ToolbarStyle::Unified => false,
        ToolbarStyle::Floating => true,
    };
    let title_bar = if window_chrome.unwrap_or(false) {
        AppTitleBar::current()
    } else {
        AppTitleBar::None
    };
    let is_touch = idiom.is_touch();
    let has_navigation = navigation.is_some();
    let leading = match title_bar {
        AppTitleBar::None => {
            if floating && is_touch {
                Dp(16.0)
            } else {
                Dp(4.0)
            }
        }
        _ => Dp(CONTROLS_WIDTH),
    };
    let trailing_edge = if floating && is_touch {
        Dp(20.0)
    } else {
        ITEM_SPACING
    };
    let action_spacing = if floating && is_touch {
        Dp(12.0)
    } else {
        ITEM_SPACING
    };
    let row_height = if is_touch { TOUCH_HEIGHT } else { HEIGHT };
    let center_title = floating && is_touch;
    let label_color = theme.primary_label_color(idiom);
    let mut outer_modifier = modifier.unwrap_or_default().fill_max_width();
    if title_bar == AppTitleBar::None {
        let sys = WindowInsets::SystemBars.get();
        outer_modifier = outer_modifier.window_insets_padding(WindowInsets::Fixed(Insets::new(
            sys.left,
            sys.top,
            sys.right,
            Dp::ZERO,
        )));
    }

    if floating {
        let row = toolbar_row(
            title_bar,
            has_navigation,
            center_title,
            leading,
            trailing_edge,
            action_spacing,
            label_color,
            outer_modifier.height(row_height),
        )
        .title_optional(title);
        if let Some(navigation) = navigation {
            row.navigation_shared(navigation);
        }
        if let Some(actions) = actions {
            row.actions_shared(actions);
        }
        if let Some(search) = search {
            row.search_shared(search);
        }
        return;
    }

    column()
        .modifier(outer_modifier.background(window_background(theme.appearance)))
        .children(move || {
            let row = toolbar_row(
                title_bar,
                has_navigation,
                center_title,
                leading,
                trailing_edge,
                action_spacing,
                label_color,
                Modifier::new().fill_max_width().height(row_height),
            )
            .title_optional(title.clone());
            if let Some(navigation) = navigation {
                row.navigation_shared(navigation);
            }
            if let Some(actions) = actions {
                row.actions_shared(actions);
            }
            if let Some(search) = search {
                row.search_shared(search);
            }
            divider();
        });
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn toolbar_row(
    title: Option<String>,
    navigation: Option<RenderSlot>,
    actions: Option<RenderSlot>,
    search: Option<RenderSlot>,
    title_bar: AppTitleBar,
    has_navigation: bool,
    center_title: bool,
    leading: Dp,
    trailing_edge: Dp,
    action_spacing: Dp,
    label_color: Color,
    modifier: Modifier,
) {
    let centered_title = if center_title { title.clone() } else { None };
    let inline_title = if center_title { None } else { title };
    let row_content = RenderSlot::new(move || {
        row()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .modifier(Modifier::new().fill_max_size())
            .children(move || {
                let inline_title = inline_title.clone();
                boxed()
                    .alignment(Alignment::CenterStart)
                    .modifier(Modifier::new().width(leading).fill_max_height())
                    .children(move || {
                        if title_bar == AppTitleBar::Custom {
                            window_controls();
                        }
                    });
                if let Some(navigation) = navigation {
                    spacer().modifier(Modifier::new().width(Dp(4.0)));
                    flow_row()
                        .item_spacing(ITEM_SPACING)
                        .children_shared(navigation);
                }
                boxed()
                    .alignment(Alignment::CenterStart)
                    .modifier(
                        Modifier::new()
                            .weight(1.0)
                            .fill_max_height()
                            .padding_symmetric(
                                Dp(if has_navigation { 12.0 } else { 16.0 }),
                                Dp::ZERO,
                            )
                            .window_drag_region(),
                    )
                    .children(move || {
                        if let Some(title) = inline_title.clone() {
                            text(title)
                                .single_line(true)
                                .style(TextStyle {
                                    font_size: Dp(15.0),
                                    line_height: Dp(19.0),
                                    font_weight: 600,
                                    ..Default::default()
                                })
                                .color(label_color);
                        }
                    });
                if let Some(actions) = actions {
                    flow_row()
                        .item_spacing(action_spacing)
                        .children_shared(actions);
                }
                if let Some(search) = search {
                    spacer().modifier(Modifier::new().width(ITEM_SPACING));
                    toolbar_search(search);
                }
                spacer().modifier(Modifier::new().width(trailing_edge));
            });
    });

    if let Some(centered_title) = centered_title {
        layout(Stack).modifier(modifier).child(move || {
            boxed()
                .alignment(Alignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_size()
                        .padding_symmetric(Dp(72.0), Dp::ZERO),
                )
                .children(move || {
                    text(centered_title.clone())
                        .single_line(true)
                        .style(TextStyle::headline())
                        .color(label_color);
                });
            row_content.render();
        });
    } else {
        layout(Stack).modifier(modifier).child(row_content);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum WindowControl {
    Close,
    Minimize,
    Zoom,
}

#[tessera]
fn window_controls() {
    row()
        .modifier(Modifier::new().padding_symmetric(Dp(19.0), Dp::ZERO))
        .children(|| {
            window_control(WindowControl::Close);
            spacer().modifier(Modifier::new().width(Dp(9.0)));
            window_control(WindowControl::Minimize);
            spacer().modifier(Modifier::new().width(Dp(9.0)));
            window_control(WindowControl::Zoom);
        });
}

#[tessera]
fn window_control(control: WindowControl) {
    let (color, label, action): (Color, &str, fn()) = match control {
        WindowControl::Close => (
            srgb(0xFF, 0x5F, 0x57),
            "cupertino-close-window",
            tessera_platform::window::close,
        ),
        WindowControl::Minimize => (
            srgb(0xFE, 0xBC, 0x2E),
            "cupertino-minimize-window",
            tessera_platform::window::minimize,
        ),
        WindowControl::Zoom => (
            srgb(0x28, 0xC8, 0x40),
            "cupertino-zoom-window",
            tessera_platform::window::toggle_maximize,
        ),
    };
    layout(Stack).modifier(
        Modifier::new()
            .size(Dp(14.0), Dp(14.0))
            .background_with_shape(color, Shape::Ellipse)
            .clickable(ClickableArgs {
                on_click: Callback::new(action),
                role: Some(Role::Button),
                label: Some(I18N.text(label)),
                ..Default::default()
            }),
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ToolbarGroupSemantics;

impl SemanticsModifierNode for ToolbarGroupSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.role = Some(Role::Group);
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ToggledSemantics(Toggled);

impl SemanticsModifierNode for ToggledSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.toggled = Some(self.0);
    }
}

#[derive(Clone, PartialEq, Eq)]
struct StaticButtonSemantics {
    label: Option<String>,
    toggled: Option<Toggled>,
}

impl SemanticsModifierNode for StaticButtonSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.role = Some(Role::Button);
        node.label = self.label.clone();
        node.toggled = self.toggled;
        node.hide_descendants = true;
    }
}

#[derive(Clone, Copy, PartialEq)]
struct ToolbarGroupRowLayout {
    gap: Dp,
    inset: Dp,
    vertical_inset: Dp,
}

impl LayoutPolicy for ToolbarGroupRowLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let gap = self.gap.to_pixels_f32();
        let inset = self.inset.to_pixels_f32();
        let vertical_inset = self.vertical_inset.to_pixels_f32();
        let children = scope.children();
        let child_constraint = Constraint::new(
            tessera_ui::AxisConstraint::new(Px::ZERO, parent.width.resolve_max()),
            tessera_ui::AxisConstraint::new(Px::ZERO, parent.height.resolve_max()),
        );
        let mut sizes = Vec::with_capacity(children.len());
        for &child in &children {
            sizes.push(child.measure(scope, &child_constraint)?.size());
        }
        let max_height = sizes.iter().map(|s| s.height).max().unwrap_or(Px::ZERO);
        let total_height = Px((max_height.to_f32() + vertical_inset * 2.0).ceil() as i32);
        let mut x = inset;
        let mut result = LayoutResult::default();
        for (child, size) in children.into_iter().zip(sizes) {
            let y = vertical_inset + (max_height - size.height).to_f32() * 0.5;
            result.place_child(child, PxPosition::from_f32_xy(x, y));
            x += size.width.to_f32() + gap;
        }
        let width_f = if x > inset {
            x - gap + inset
        } else {
            inset * 2.0
        };
        Ok(result.with_size(ComputedData {
            width: parent.width.clamp(Px(width_f.ceil() as i32)),
            height: parent.height.clamp(total_height),
        }))
    }
}

/// # toolbar_group
///
/// Groups related [`toolbar_button`]s inside a single continuous Liquid Glass capsule.
///
/// ## Usage
///
/// Cluster related actions such as filtering and sharing inside one smooth shared glass pill
/// rather than floating as detached circles.
///
/// ## Parameters
///
/// - `spacing` — kept for API compatibility with fused groups.
/// - `gap` — spacing between adjacent buttons in the group; defaults to `8.0` dp on touch and
///   `2.0` dp on desktop.
/// - `modifier` — layout and semantics overrides for the group container.
/// - `content` — the grouped [`toolbar_button`] items.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::toolbar::{
///     ToolbarSymbol, toolbar_button, toolbar_group,
/// };
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn trailing_actions() {
///     toolbar_group().content(|| {
///         toolbar_button()
///             .symbol(ToolbarSymbol::Filter)
///             .accessibility_label("Filter")
///             .on_click(|| {});
///         toolbar_button()
///             .symbol(ToolbarSymbol::Share)
///             .accessibility_label("Share")
///             .on_click(|| {});
///     });
/// }
/// ```
#[tessera]
pub fn toolbar_group(
    spacing: Option<Dp>,
    gap: Option<Dp>,
    modifier: Option<Modifier>,
    content: Option<RenderSlot>,
) {
    let _ = spacing;
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let is_touch = use_context::<CupertinoIdiom>().is_some_and(|idiom| idiom.get().is_touch());
    let gap = gap.unwrap_or(if is_touch { Dp(8.0) } else { Dp(2.0) });
    let inset = Dp(4.0);
    let vertical_inset = Dp::ZERO;
    glass()
        .material(GlassMaterial::Regular)
        .appearance(GlassAppearance::from(theme.appearance))
        .modifier(
            modifier
                .unwrap_or_default()
                .push_semantics(ToolbarGroupSemantics),
        )
        .child(move || {
            layout(ToolbarGroupRowLayout {
                gap,
                inset,
                vertical_inset,
            })
            .child(move || {
                provide_context(ToolbarGroupContext, move || {
                    if let Some(content) = content {
                        content.render();
                    }
                });
            });
        });
}

/// # toolbar_button
///
/// Shows a Liquid Glass toolbar button with a built-in symbol, custom icon slot, or text label.
///
/// ## Usage
///
/// Offer navigation, toggling, and actions inside a [`toolbar`] or [`toolbar_group`].
///
/// ## Parameters
///
/// - `symbol` — built-in [`ToolbarSymbol`] shown in a circular button; takes precedence over
///   `icon` and `label`.
/// - `icon` — custom icon slot rendered with inherited foreground tint.
/// - `label` — text shown in a capsule button and its default accessible name.
/// - `active` — optional active toggle state; tints the button with [`CupertinoTheme::tint_color`].
/// - `on_click` — action invoked when the button is activated.
/// - `modifier` — layout and semantics overrides.
/// - `accessibility_label` — spoken name, required for icon-only buttons.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::toolbar::{ToolbarSymbol, toolbar_button};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn inspector_toggle() {
///     toolbar_button()
///         .symbol(ToolbarSymbol::Inspector)
///         .active(true)
///         .accessibility_label("Toggle Inspector")
///         .on_click(|| {});
/// }
/// ```
#[tessera]
pub fn toolbar_button(
    symbol: Option<ToolbarSymbol>,
    icon: Option<RenderSlot>,
    #[prop(into)] label: Option<String>,
    active: Option<bool>,
    on_click: Option<Callback>,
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
    let tint_color = match use_context::<AccentColor>() {
        Some(accent) => accent.get().0,
        None => theme.tint_color(),
    };
    let grouped = use_context::<ToolbarGroupContext>().is_some();
    let focus_requester = remember(FocusRequester::new).get();

    let item_size = if idiom.is_touch() {
        TOUCH_ITEM_SIZE
    } else {
        ITEM_SIZE
    };
    let is_active = active.unwrap_or(false);
    let color = if is_active {
        tint_color
    } else if idiom.is_touch() {
        theme.glass_ink_color()
    } else {
        theme.label_color()
    };

    let shown_label = if symbol.is_some() {
        None
    } else {
        label.clone()
    };
    let icon_only = symbol.is_some() || (icon.is_some() && shown_label.is_none());
    let spoken_label = accessibility_label.or(label);
    let toggled = active.map(|on| if on { Toggled::True } else { Toggled::False });

    let content_slot = RenderSlot::new(move || {
        let shown_label = shown_label.clone();
        boxed()
            .alignment(Alignment::Center)
            .modifier(if icon_only {
                Modifier::new().size(item_size, item_size)
            } else {
                Modifier::new()
                    .height(item_size)
                    .padding_symmetric(Dp(12.0), Dp::ZERO)
            })
            .children(move || {
                if let Some(symbol) = symbol {
                    symbol_glyph(symbol, color);
                } else if let Some(icon) = icon {
                    let shown_label = shown_label.clone();
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .children(move || {
                            provide_context(ContentColor(color), move || {
                                icon.render();
                            });
                            if let Some(label_text) = shown_label.clone() {
                                spacer().modifier(Modifier::new().width(Dp(6.0)));
                                text(label_text).single_line(true).color(color);
                            }
                        });
                } else if let Some(label_text) = shown_label.clone() {
                    text(label_text).single_line(true).color(color);
                }
            });
    });

    if grouped {
        let mut item_modifier = modifier.unwrap_or_default().height(item_size);
        if icon_only {
            item_modifier = item_modifier.width(item_size);
        }
        let press_t = if let Some(on_click) = on_click {
            let interaction = remember(InteractionState::new);
            let pressed = interaction.with(InteractionState::is_pressed);
            let press_motion = remember(|| {
                SpringMotion::new(Animatable::spring(
                    if pressed { 1.0 } else { 0.0 },
                    GLASS_PRESS_SPRING.0,
                    GLASS_PRESS_SPRING.1,
                ))
            });
            launch(
                pressed,
                animate_to(press_motion, if pressed { 1.0 } else { 0.0 }),
            );
            item_modifier = item_modifier.clickable(ClickableArgs {
                on_click,
                role: Some(Role::Button),
                label: spoken_label,
                focus_requester: Some(focus_requester),
                interaction_state: Some(interaction),
                ..Default::default()
            });
            if let Some(toggled) = toggled {
                item_modifier = item_modifier.push_semantics(ToggledSemantics(toggled));
            }
            press_motion.with(SpringMotion::value)
        } else {
            item_modifier = item_modifier.push_semantics(StaticButtonSemantics {
                label: spoken_label,
                toggled,
            });
            0.0
        };
        let mut pill_modifier = Modifier::new().height(item_size);
        if icon_only {
            pill_modifier = pill_modifier.width(item_size);
        }
        if is_active {
            let highlight = tint_color.with_alpha(if theme.appearance == Appearance::Dark {
                0.24
            } else {
                0.16
            });
            pill_modifier = pill_modifier.background_with_shape(highlight, Shape::CAPSULE);
        }
        let highlight_t = press_t.clamp(0.0, 1.0);
        if highlight_t > 0.0 {
            let press_fill = Color::WHITE.with_alpha(
                (if theme.appearance == Appearance::Dark {
                    0.18
                } else {
                    0.24
                }) * highlight_t,
            );
            pill_modifier = pill_modifier.background_with_shape(press_fill, Shape::CAPSULE);
        }
        let scale = (1.0 + 0.08 * press_t).max(0.5);
        layout(Stack).modifier(item_modifier).child(move || {
            let pill_modifier = pill_modifier.clone();
            visual_layer()
                .scale(scale)
                .pivot([0.5, 0.5])
                .child(move || {
                    boxed()
                        .alignment(Alignment::Center)
                        .modifier(pill_modifier.clone())
                        .children_shared(content_slot);
                });
        });
        return;
    }

    let mut size = modifier.unwrap_or_default().height(item_size);
    if icon_only {
        size = size.width(item_size);
    }
    let button = glass();
    if let Some(on_click) = on_click {
        if let Some(toggled) = toggled {
            size = size.push_semantics(ToggledSemantics(toggled));
        }
        button
            .on_click_shared(on_click)
            .accessibility_role(Role::Button)
            .accessibility_label_optional(spoken_label);
    } else {
        size = size.push_semantics(StaticButtonSemantics {
            label: spoken_label,
            toggled,
        });
    }
    button
        .material(GlassMaterial::Regular)
        .appearance(GlassAppearance::from(theme.appearance))
        .tint_optional(is_active.then(|| tint_color.with_alpha(0.22)))
        .modifier(size)
        .child_shared(content_slot);
}

#[tessera]
pub(super) fn symbol_glyph(symbol: ToolbarSymbol, color: Color) {
    let is_touch = use_context::<CupertinoIdiom>().is_some_and(|idiom| idiom.get().is_touch());
    match symbol {
        ToolbarSymbol::Back => {
            layout(Stack).modifier(
                Modifier::new()
                    .size(Dp(18.0), Dp(18.0))
                    .push_draw(BackChevron { color }),
            );
        }
        ToolbarSymbol::Sidebar => {
            panel_frame_glyph(color, false, is_touch);
        }
        ToolbarSymbol::Inspector => {
            panel_frame_glyph(color, true, is_touch);
        }
        ToolbarSymbol::Appearance => {
            layout(Stack).modifier(
                Modifier::new()
                    .size(Dp(16.0), Dp(16.0))
                    .push_draw(AppearanceGlyph { color }),
            );
        }
        ToolbarSymbol::Filter => {
            let (width, height) = if is_touch {
                (Dp(22.0), Dp(13.0))
            } else {
                (Dp(18.0), Dp(11.0))
            };
            layout(Stack).modifier(Modifier::new().size(width, height).push_draw(
                VectorSymbolGlyph {
                    symbol,
                    color,
                    is_touch,
                },
            ));
        }
        ToolbarSymbol::Share => {
            let (width, height) = if is_touch {
                (Dp(19.5), Dp(24.5))
            } else {
                (Dp(16.0), Dp(20.0))
            };
            layout(Stack).modifier(Modifier::new().size(width, height).push_draw(
                VectorSymbolGlyph {
                    symbol,
                    color,
                    is_touch,
                },
            ));
        }
        ToolbarSymbol::Search | ToolbarSymbol::Add | ToolbarSymbol::More => {
            layout(Stack).modifier(Modifier::new().size(Dp(18.0), Dp(18.0)).push_draw(
                VectorSymbolGlyph {
                    symbol,
                    color,
                    is_touch,
                },
            ));
        }
    }
}

#[tessera]
fn panel_frame_glyph(color: Color, trailing: bool, is_touch: bool) {
    let scale = if is_touch { 1.0 } else { 0.8 };
    let frame_w = Dp(25.0 * scale);
    let frame_h = Dp(20.0 * scale);
    let border_w = Dp(2.0 * scale);
    let frame = Shape::continuous_rounded_rectangle(Dp(4.5 * scale));
    let rule_x = Dp((if trailing { 15.0 } else { 8.0 }) * scale);
    let rule_y = Dp(1.3 * scale);
    let rule_h = Dp(17.4 * scale);
    let line_x = Dp((if trailing { 18.0 } else { 3.0 }) * scale);
    let line_w = Dp(4.0 * scale);
    let line_h = Dp(1.5 * scale);
    boxed()
        .modifier(
            Modifier::new()
                .size(frame_w, frame_h)
                .border_with_shape(border_w, color, frame),
        )
        .children(move || {
            spacer().modifier(
                Modifier::new()
                    .offset(rule_x, rule_y)
                    .size(border_w, rule_h)
                    .background(color),
            );
            for line in 0..3 {
                spacer().modifier(
                    Modifier::new()
                        .offset(line_x, Dp((4.5 + 3.0 * f64::from(line)) * scale))
                        .size(line_w, line_h)
                        .background_with_shape(color, Shape::CAPSULE),
                );
            }
        });
}

#[derive(Clone, PartialEq)]
struct BackChevron {
    color: Color,
}

impl DrawModifierNode for BackChevron {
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
                snap_to_pixels: false,
                path: None,
                color: Color::TRANSPARENT,
                radii: [Dp::ZERO; 2],
                insets: [Dp::ZERO; 4],
                clip_radius: None,
                edge_smoothness: 1.0,
                line: None,
                stroke: Some(PerceptualStroke {
                    raster_mask: true,
                    color: self.color,
                    width: Dp(1.8),
                    points: [
                        [11.0 / 18.0, 3.0 / 18.0],
                        [5.0 / 18.0, 9.0 / 18.0],
                        [11.0 / 18.0, 15.0 / 18.0],
                    ],
                }),
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

#[derive(Clone, PartialEq)]
struct AppearanceGlyph {
    color: Color,
}

impl DrawModifierNode for AppearanceGlyph {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        {
            let mut metadata = context.render_input.metadata_mut();
            let fragment = metadata.fragment_mut();
            fragment.push_draw_command(PerceptualFillCommand {
                outline_width: Dp(1.5),
                snap_to_pixels: false,
                path: None,
                color: self.color,
                radii: [Dp(8.0); 2],
                insets: [Dp::ZERO; 4],
                clip_radius: None,
                edge_smoothness: 1.0,
                line: None,
                stroke: None,
                gradient: None,
            });
            fragment.push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: self.color,
                radii: [Dp::ZERO; 2],
                insets: [Dp(0.75), Dp(8.0), Dp(0.75), Dp(0.75)],
                clip_radius: Some(Dp(8.0)),
                edge_smoothness: 1.0,
                line: None,
                stroke: None,
                gradient: None,
            });
        }
        content.draw(context.render_input);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct VectorSymbolGlyph {
    symbol: ToolbarSymbol,
    color: Color,
    is_touch: bool,
}

fn fill_pill(color: Color, insets: [Dp; 4], radius: Dp) -> PerceptualFillCommand {
    PerceptualFillCommand {
        outline_width: Dp::ZERO,
        snap_to_pixels: false,
        path: None,
        color,
        radii: [radius; 2],
        insets,
        clip_radius: None,
        edge_smoothness: 1.0,
        line: None,
        stroke: None,
        gradient: None,
    }
}

fn stroke_points(points_dp: &[[f32; 2]], color: Color, width_dp: f64) -> PathStrokeCommand {
    let scale = Dp(1.0).to_pixels_f32();
    let points: Vec<Vec2> = points_dp
        .iter()
        .map(|&[x, y]| Vec2::new(x * scale, y * scale))
        .collect();
    PathStrokeCommand {
        points: Arc::from(points),
        color,
        stroke: Dp(width_dp).to_pixels_f32(),
        round: true,
        closed: false,
    }
}

fn push_quarter_arc(
    points: &mut Vec<[f32; 2]>,
    center: [f32; 2],
    radius: f32,
    start_angle: f32,
    end_angle: f32,
    scale: f32,
) {
    const SEGMENTS: usize = 5;
    for step in 0..=SEGMENTS {
        let t = step as f32 / SEGMENTS as f32;
        let angle = start_angle + (end_angle - start_angle) * t;
        points.push([
            (center[0] + radius * angle.cos()) * scale,
            (center[1] + radius * angle.sin()) * scale,
        ]);
    }
}

fn rounded_share_tray_points(scale: f32) -> Vec<[f32; 2]> {
    let radius = 2.8_f32;
    let left = 1.0_f32;
    let right = 18.5_f32;
    let top = 8.0_f32;
    let bottom = 23.5_f32;
    let half_pi = std::f32::consts::FRAC_PI_2;
    let mut points = Vec::with_capacity(26);
    points.push([5.5 * scale, top * scale]);
    push_quarter_arc(
        &mut points,
        [left + radius, top + radius],
        radius,
        -half_pi,
        -std::f32::consts::PI,
        scale,
    );
    push_quarter_arc(
        &mut points,
        [left + radius, bottom - radius],
        radius,
        std::f32::consts::PI,
        half_pi,
        scale,
    );
    push_quarter_arc(
        &mut points,
        [right - radius, bottom - radius],
        radius,
        half_pi,
        0.0,
        scale,
    );
    push_quarter_arc(
        &mut points,
        [right - radius, top + radius],
        radius,
        0.0,
        -half_pi,
        scale,
    );
    points.push([13.5 * scale, top * scale]);
    points
}

impl DrawModifierNode for VectorSymbolGlyph {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        {
            let mut metadata = context.render_input.metadata_mut();
            let fragment = metadata.fragment_mut();
            match self.symbol {
                ToolbarSymbol::Search => {
                    fragment.push_draw_command(PerceptualFillCommand {
                        outline_width: Dp(1.7),
                        radii: [Dp(5.5); 2],
                        ..fill_pill(self.color, [Dp(2.0), Dp(5.0), Dp(5.0), Dp(2.0)], Dp(5.5))
                    });
                    fragment.push_draw_command(stroke_points(
                        &[[11.0, 11.0], [15.6, 15.6]],
                        self.color,
                        1.8,
                    ));
                }
                ToolbarSymbol::Share => {
                    let (scale, stroke_w) = if self.is_touch {
                        (1.0_f32, 2.0_f64)
                    } else {
                        (0.82_f32, 1.65_f64)
                    };
                    let tray = rounded_share_tray_points(scale);
                    fragment.push_draw_command(stroke_points(&tray, self.color, stroke_w));
                    fragment.push_draw_command(stroke_points(
                        &[[9.75 * scale, 14.5 * scale], [9.75 * scale, 1.4 * scale]],
                        self.color,
                        stroke_w,
                    ));
                    fragment.push_draw_command(stroke_points(
                        &[
                            [5.5 * scale, 5.1 * scale],
                            [9.75 * scale, 1.4 * scale],
                            [14.0 * scale, 5.1 * scale],
                        ],
                        self.color,
                        stroke_w,
                    ));
                }
                ToolbarSymbol::Filter => {
                    if self.is_touch {
                        fragment.push_draw_command(fill_pill(
                            self.color,
                            [Dp(0.0), Dp(0.0), Dp(11.0), Dp(0.0)],
                            Dp(1.0),
                        ));
                        fragment.push_draw_command(fill_pill(
                            self.color,
                            [Dp(5.5), Dp(2.0), Dp(5.5), Dp(2.0)],
                            Dp(1.0),
                        ));
                        fragment.push_draw_command(fill_pill(
                            self.color,
                            [Dp(11.0), Dp(4.5), Dp(0.0), Dp(4.5)],
                            Dp(1.0),
                        ));
                    } else {
                        fragment.push_draw_command(fill_pill(
                            self.color,
                            [Dp(0.0), Dp(0.0), Dp(9.3), Dp(0.0)],
                            Dp(0.85),
                        ));
                        fragment.push_draw_command(fill_pill(
                            self.color,
                            [Dp(4.65), Dp(1.65), Dp(4.65), Dp(1.65)],
                            Dp(0.85),
                        ));
                        fragment.push_draw_command(fill_pill(
                            self.color,
                            [Dp(9.3), Dp(3.7), Dp(0.0), Dp(3.7)],
                            Dp(0.85),
                        ));
                    }
                }
                ToolbarSymbol::Add => {
                    fragment.push_draw_command(fill_pill(
                        self.color,
                        [Dp(8.1), Dp(3.0), Dp(8.1), Dp(3.0)],
                        Dp(0.9),
                    ));
                    fragment.push_draw_command(fill_pill(
                        self.color,
                        [Dp(3.0), Dp(8.1), Dp(3.0), Dp(8.1)],
                        Dp(0.9),
                    ));
                }
                ToolbarSymbol::More => {
                    for left in [2.6, 7.5, 12.4] {
                        fragment.push_draw_command(fill_pill(
                            self.color,
                            [Dp(7.5), Dp(18.0 - left - 3.0), Dp(7.5), Dp(left)],
                            Dp(1.5),
                        ));
                    }
                }
                ToolbarSymbol::Back
                | ToolbarSymbol::Sidebar
                | ToolbarSymbol::Appearance
                | ToolbarSymbol::Inspector => {}
            }
        }
        content.draw(context.render_input);
    }
}

#[tessera]
fn toolbar_search(search: RenderSlot) {
    boxed()
        .alignment(Alignment::Center)
        .modifier(Modifier::new().width(Dp(180.0)))
        .children_shared(search);
}

/// # toolbar_spacer
///
/// Separates groups of items in a [`toolbar`].
///
/// ## Usage
///
/// Set apart unrelated actions, such as sharing from editing, in a toolbar.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::toolbar::{toolbar, toolbar_button, toolbar_spacer};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn editing_toolbar() {
///     toolbar().actions(|| {
///         toolbar_button().label("Bold").on_click(|| {});
///         toolbar_spacer();
///         toolbar_button().label("Share").on_click(|| {});
///     });
/// }
/// ```
#[tessera]
pub fn toolbar_spacer() {
    spacer().modifier(Modifier::new().width(Dp(8.0)));
}
