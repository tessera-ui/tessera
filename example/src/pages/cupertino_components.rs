//! Responsive 7-screen Apple Cupertino 27 showcase mirroring the native SwiftUI reference oracle.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        glass::{GlassMaterial, glass},
        list::{ListStyle, list, list_row, list_section},
        navigation_split_view::{NavigationSplitViewVisibility, navigation_split_view},
        navigation_stack::{NavigationTitleDisplayMode, navigation_stack},
        tab_view::{TabItem, TabViewStyle, tab_view},
        text::text,
        text_field::{TextFieldStyle, text_field},
        theme::{Appearance, CupertinoIdiom, CupertinoTheme, TextStyle, cupertino_theme},
        toolbar::{ToolbarSymbol, toolbar_button, toolbar_group},
    },
    md3::theme::MaterialTheme,
    modifier::ModifierExt as _,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};
use tessera_foundation::modifier::{ClickableArgs, ModifierExt as _, SelectableArgs};
use tessera_shard::shard;
use tessera_ui::{
    Callback, CallbackWith, Color, Dp, LayoutCoordinates, Model, ModelInit, Modifier, RenderSlot,
    State, accesskit::Role, modifier::FocusModifierExt as _, provide_context, remember, tessera,
    use_context,
};

use crate::res::I18N;

use self::{
    collections_screen::collections_screen,
    controls_and_menus_screen::controls_and_menus_screen,
    indicators_and_empty_screen::indicators_and_empty_screen,
    liquid_glass_screen::liquid_glass_screen,
    presentations_screen::presentations_screen,
    search_and_inputs_screen::search_and_inputs_screen,
    shared::{CupertinoSymbol, cupertino_symbol},
    system_settings_screen::system_settings_screen,
};

pub(crate) mod collections_screen;
pub(crate) mod controls_and_menus_screen;
pub(crate) mod indicators_and_empty_screen;
pub(crate) mod liquid_glass_screen;
pub(crate) mod presentations_screen;
pub(crate) mod search_and_inputs_screen;
pub(crate) mod shared;
pub(crate) mod system_settings_screen;

#[cfg(test)]
#[path = "cupertino_components_tests.rs"]
mod tests;

const COMPACT_BREAKPOINT: Dp = Dp(680.0);

/// Context callback provided by the host app so the Cupertino shell can toggle the app drawer.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct AppDrawerOpener(pub Callback);

/// The seven Apple Cupertino 27 showcase screens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShowcaseScreen {
    #[default]
    LiquidGlass,
    SystemSettings,
    ControlsAndMenus,
    SearchAndInputs,
    Collections,
    IndicatorsAndEmpty,
    Presentations,
}

impl ShowcaseScreen {
    pub(crate) const ALL: [Self; 7] = [
        Self::LiquidGlass,
        Self::SystemSettings,
        Self::ControlsAndMenus,
        Self::SearchAndInputs,
        Self::Collections,
        Self::IndicatorsAndEmpty,
        Self::Presentations,
    ];

    #[cfg(test)]
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::LiquidGlass => "01_liquid_glass",
            Self::SystemSettings => "02_system_settings",
            Self::ControlsAndMenus => "03_controls_and_menus",
            Self::SearchAndInputs => "04_search_and_inputs",
            Self::Collections => "05_collections",
            Self::IndicatorsAndEmpty => "06_indicators_and_empty",
            Self::Presentations => "07_presentations",
        }
    }

    pub(crate) fn index(self) -> usize {
        match self {
            Self::LiquidGlass => 0,
            Self::SystemSettings => 1,
            Self::ControlsAndMenus => 2,
            Self::SearchAndInputs => 3,
            Self::Collections => 4,
            Self::IndicatorsAndEmpty => 5,
            Self::Presentations => 6,
        }
    }

    pub(crate) fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(Self::LiquidGlass)
    }

    pub(crate) fn title(self) -> String {
        let key = match self {
            Self::LiquidGlass => "ui-cupertino-screen-liquid-glass-title",
            Self::SystemSettings => "ui-cupertino-screen-system-settings-title",
            Self::ControlsAndMenus => "ui-cupertino-screen-controls-title",
            Self::SearchAndInputs => "ui-cupertino-screen-inputs-title",
            Self::Collections => "ui-cupertino-screen-collections-title",
            Self::IndicatorsAndEmpty => "ui-cupertino-screen-indicators-title",
            Self::Presentations => "ui-cupertino-screen-presentations-title",
        };
        I18N.text(key)
    }

    pub(crate) fn subtitle(self) -> String {
        let key = match self {
            Self::LiquidGlass => "ui-cupertino-screen-liquid-glass-subtitle",
            Self::SystemSettings => "ui-cupertino-screen-system-settings-subtitle",
            Self::ControlsAndMenus => "ui-cupertino-screen-controls-subtitle",
            Self::SearchAndInputs => "ui-cupertino-screen-inputs-subtitle",
            Self::Collections => "ui-cupertino-screen-collections-subtitle",
            Self::IndicatorsAndEmpty => "ui-cupertino-screen-indicators-subtitle",
            Self::Presentations => "ui-cupertino-screen-presentations-subtitle",
        };
        I18N.text(key)
    }

    pub(crate) fn symbol(self) -> CupertinoSymbol {
        match self {
            Self::LiquidGlass => CupertinoSymbol::SparklesStack,
            Self::SystemSettings => CupertinoSymbol::Gear,
            Self::ControlsAndMenus => CupertinoSymbol::SliderGrid,
            Self::SearchAndInputs => CupertinoSymbol::SearchCircleFill,
            Self::Collections => CupertinoSymbol::SidebarSquares,
            Self::IndicatorsAndEmpty => CupertinoSymbol::GaugeDotsNeedle,
            Self::Presentations => CupertinoSymbol::StackedSheets,
        }
    }

    pub(crate) fn accent_color(self, theme: CupertinoTheme) -> Color {
        match self {
            Self::LiquidGlass => theme.system_cyan(),
            Self::SystemSettings => theme.system_blue(),
            Self::ControlsAndMenus => theme.system_indigo(),
            Self::SearchAndInputs => theme.system_purple(),
            Self::Collections => theme.system_teal(),
            Self::IndicatorsAndEmpty => theme.system_orange(),
            Self::Presentations => theme.system_pink(),
        }
    }
}

/// Appearance override selectable from the showcase toolbar and Settings screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ThemeMode {
    Light,
    Dark,
    #[default]
    Automatic,
}

/// Live environment shared by the showcase shell and its seven screens.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ShowcaseEnv {
    pub screen: State<ShowcaseScreen>,
    pub theme_mode: State<ThemeMode>,
    pub idiom: State<CupertinoIdiom>,
    pub custom_accent: State<Option<Color>>,
    pub viewport_width: State<Dp>,
    pub search_query: State<String>,
    pub search_scope: State<usize>,
    pub system_dark: bool,
}

struct ShowcaseModel {
    screen: State<ShowcaseScreen>,
    theme_mode: State<ThemeMode>,
    idiom: State<CupertinoIdiom>,
    custom_accent: State<Option<Color>>,
    viewport_width: State<Dp>,
    search_query: State<String>,
    search_scope: State<usize>,
    visibility: State<NavigationSplitViewVisibility>,
    catalog_screen: State<ShowcaseScreen>,
}

impl ModelInit for ShowcaseModel {
    fn init() -> Self {
        Self {
            screen: State::new(ShowcaseScreen::LiquidGlass),
            theme_mode: State::new(ThemeMode::Automatic),
            idiom: State::new(CupertinoIdiom::Touch),
            custom_accent: State::new(None),
            viewport_width: State::new(Dp(1024.0)),
            search_query: State::new(String::from("glassEffect")),
            search_scope: State::new(0usize),
            visibility: State::new(NavigationSplitViewVisibility::All),
            catalog_screen: State::new(ShowcaseScreen::Collections),
        }
    }
}

#[shard]
pub fn cupertino_components_page(model: Model<ShowcaseModel>) {
    let (
        screen,
        theme_mode,
        idiom,
        custom_accent,
        viewport_width,
        search_query,
        search_scope,
        visibility,
        catalog_screen,
    ) = model.with(|m| {
        (
            m.screen,
            m.theme_mode,
            m.idiom,
            m.custom_accent,
            m.viewport_width,
            m.search_query,
            m.search_scope,
            m.visibility,
            m.catalog_screen,
        )
    });
    let system_dark = match use_context::<MaterialTheme>() {
        Some(theme) => theme.get().color_scheme.is_dark,
        None => false,
    };
    let env = ShowcaseEnv {
        screen,
        theme_mode,
        idiom,
        custom_accent,
        viewport_width,
        search_query,
        search_scope,
        system_dark,
    };
    cupertino_showcase_shell(env, visibility, catalog_screen);
}

/// Renders a single Cupertino 27 showcase screen deterministically for tests and visual verification.
#[tessera]
pub(crate) fn cupertino_showcase_preview(
    screen_value: ShowcaseScreen,
    appearance: Appearance,
    idiom_value: CupertinoIdiom,
) {
    let screen = remember(|| screen_value);
    let theme_mode = remember(|| match appearance {
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
    });
    let idiom = remember(|| idiom_value);
    let custom_accent = remember(|| None::<Color>);
    let viewport_width = remember(|| Dp(1024.0));
    let search_query = remember(|| String::from("glassEffect"));
    let search_scope = remember(|| 0usize);
    let visibility = remember(|| NavigationSplitViewVisibility::All);
    let catalog_screen = remember(|| match screen_value {
        ShowcaseScreen::Collections
        | ShowcaseScreen::IndicatorsAndEmpty
        | ShowcaseScreen::Presentations => screen_value,
        _ => ShowcaseScreen::Collections,
    });
    let env = ShowcaseEnv {
        screen,
        theme_mode,
        idiom,
        custom_accent,
        viewport_width,
        search_query,
        search_scope,
        system_dark: appearance == Appearance::Dark,
    };
    cupertino_showcase_shell(env, visibility, catalog_screen);
}

#[tessera]
fn cupertino_showcase_shell(
    env: ShowcaseEnv,
    visibility: State<NavigationSplitViewVisibility>,
    catalog_screen: State<ShowcaseScreen>,
) {
    let appearance = match env.theme_mode.get() {
        ThemeMode::Light => Appearance::Light,
        ThemeMode::Dark => Appearance::Dark,
        ThemeMode::Automatic => {
            if env.system_dark {
                Appearance::Dark
            } else {
                Appearance::Light
            }
        }
    };
    let theme = CupertinoTheme { appearance };
    let idiom = env.idiom.get();
    let accent = env.custom_accent.get();

    let theme_builder = cupertino_theme().theme(theme).idiom(idiom);
    let theme_builder = if let Some(accent) = accent {
        theme_builder.accent_color(accent)
    } else {
        theme_builder
    };

    theme_builder.child(move || {
        provide_context(env, move || {
            showcase_responsive_root(env, theme, visibility, catalog_screen);
        });
    });
}

#[tessera]
fn showcase_responsive_root(
    env: ShowcaseEnv,
    theme: CupertinoTheme,
    visibility: State<NavigationSplitViewVisibility>,
    catalog_screen: State<ShowcaseScreen>,
) {
    let width = env.viewport_width.get();
    let current = env.screen.get();
    let is_compact = width < COMPACT_BREAKPOINT;
    let drawer_opener = use_context::<AppDrawerOpener>().map(|opener| opener.get());

    let root_bg = match current {
        ShowcaseScreen::SystemSettings => theme.system_grouped_background(),
        ShowcaseScreen::Collections if is_compact => theme.system_grouped_background(),
        _ => theme.system_background(),
    };

    boxed()
        .alignment(Alignment::TopStart)
        .modifier(
            Modifier::new()
                .fill_max_size()
                .background(root_bg)
                .on_layout_coordinates(move |coordinates: LayoutCoordinates| {
                    let next = Dp::from(coordinates.local_size.width);
                    if next.0 > 0.0 && (env.viewport_width.get().0 - next.0).abs() > 0.5 {
                        env.viewport_width.set(next);
                    }
                }),
        )
        .children(move || {
            if is_compact {
                let shell = compact_tab_shell(env, theme, catalog_screen);
                if let Some(opener) = drawer_opener {
                    shell.drawer_opener_shared(opener.0);
                }
            } else {
                let shell = split_shell(env, theme, visibility);
                if let Some(opener) = drawer_opener {
                    shell.drawer_opener_shared(opener.0);
                }
            }
        });
}

#[tessera]
fn split_shell(
    env: ShowcaseEnv,
    theme: CupertinoTheme,
    visibility: State<NavigationSplitViewVisibility>,
    drawer_opener: Option<Callback>,
) {
    let current = env.screen.get();
    let sidebar_collapsed = matches!(
        visibility.get(),
        NavigationSplitViewVisibility::DoubleColumn | NavigationSplitViewVisibility::DetailOnly
    );

    let split = navigation_split_view()
        .sidebar_width(Dp(296.0))
        .sidebar_title("Tessera Cupertino")
        .column_visibility(visibility.get())
        .on_column_visibility_change(move |next| visibility.set(next))
        .sidebar(move || {
            sidebar_list(env, theme);
        })
        .detail(move || {
            let detail = showcase_detail_stack(env, theme, current, false);
            if sidebar_collapsed && let Some(opener) = drawer_opener {
                detail.drawer_opener_shared(opener);
            }
        })
        .modifier(Modifier::new().fill_max_size());

    if let Some(opener) = drawer_opener {
        split.sidebar_leading(move || {
            toolbar_button()
                .symbol(ToolbarSymbol::More)
                .accessibility_label(I18N.text("ui-open-navigation-drawer"))
                .on_click_shared(opener);
        });
    }
}

#[tessera]
fn sidebar_list(env: ShowcaseEnv, theme: CupertinoTheme) {
    let selected = env.screen.get();
    let section_title = I18N.text("ui-cupertino-reference-section");
    let secondary = theme.secondary_label_color();

    list()
        .style(ListStyle::Sidebar)
        .selection(selected.index())
        .on_select(move |idx| {
            env.screen.set(ShowcaseScreen::from_index(idx));
        })
        .accessibility_label(section_title.clone())
        .modifier(Modifier::new().fill_max_size())
        .content(move || {
            list_section()
                .header(section_title.clone())
                .content(move || {
                    for item in ShowcaseScreen::ALL {
                        let is_selected = selected == item;
                        let title = item.title();
                        let subtitle = item.subtitle();
                        let icon_color = if is_selected {
                            Color::WHITE
                        } else {
                            item.accent_color(theme)
                        };
                        let subtitle_color = if is_selected {
                            Color::WHITE.with_alpha(0.84)
                        } else {
                            secondary
                        };
                        list_row(item.index())
                            .accessibility_label(title.clone())
                            .content(move || {
                                row()
                                    .cross_axis_alignment(CrossAxisAlignment::Center)
                                    .modifier(
                                        Modifier::new()
                                            .fill_max_width()
                                            .padding_symmetric(Dp(2.0), Dp(5.0)),
                                    )
                                    .children(move || {
                                        boxed()
                                            .alignment(Alignment::Center)
                                            .modifier(Modifier::new().size(Dp(32.0), Dp(30.0)))
                                            .children(move || {
                                                cupertino_symbol(item.symbol(), Dp(24.0))
                                                    .color(icon_color);
                                            });
                                        spacer().modifier(Modifier::new().width(Dp(10.0)));
                                        column().modifier(Modifier::new().weight(1.0)).children(
                                            move || {
                                                text(title.clone())
                                                    .style(TextStyle::body().with_weight(
                                                        if is_selected { 600 } else { 500 },
                                                    ))
                                                    .single_line(true);
                                                spacer().modifier(Modifier::new().height(Dp(2.0)));
                                                text(subtitle.clone())
                                                    .style(TextStyle::caption1())
                                                    .color(subtitle_color)
                                                    .single_line(true);
                                            },
                                        );
                                    });
                            });
                    }
                });
        });
}

#[tessera]
fn compact_tab_shell(
    env: ShowcaseEnv,
    theme: CupertinoTheme,
    catalog_screen: State<ShowcaseScreen>,
    drawer_opener: Option<Callback>,
) {
    let current = env.screen.get();
    let active_tab = match current {
        ShowcaseScreen::LiquidGlass => 0,
        ShowcaseScreen::SystemSettings => 1,
        ShowcaseScreen::ControlsAndMenus => 2,
        ShowcaseScreen::SearchAndInputs => 3,
        ShowcaseScreen::Collections
        | ShowcaseScreen::IndicatorsAndEmpty
        | ShowcaseScreen::Presentations => 4,
    };

    let items = vec![
        TabItem::new(I18N.text("ui-cupertino-tab-glass")).custom_icon(RenderSlot::new(|| {
            cupertino_symbol(CupertinoSymbol::SparklesStack, Dp(24.8));
        })),
        TabItem::new(I18N.text("ui-cupertino-tab-settings")).custom_icon(RenderSlot::new(|| {
            cupertino_symbol(CupertinoSymbol::Gear, Dp(24.8));
        })),
        TabItem::new(I18N.text("ui-cupertino-tab-controls")).custom_icon(RenderSlot::new(|| {
            cupertino_symbol(CupertinoSymbol::SliderGrid, Dp(24.8));
        })),
        TabItem::new(I18N.text("ui-cupertino-tab-inputs")).custom_icon(RenderSlot::new(|| {
            cupertino_symbol(CupertinoSymbol::SearchCircleFill, Dp(24.8));
        })),
        TabItem::new(I18N.text("ui-cupertino-tab-catalog")).custom_icon(RenderSlot::new(|| {
            cupertino_symbol(CupertinoSymbol::SquareGrid, Dp(24.8));
        })),
    ];
    let titles: Vec<String> = items.iter().map(|item| item.title.clone()).collect();

    tab_view(active_tab, titles)
        .items(items)
        .style(TabViewStyle::FloatingBar)
        .on_select(move |index| match index {
            0 => env.screen.set(ShowcaseScreen::LiquidGlass),
            1 => env.screen.set(ShowcaseScreen::SystemSettings),
            2 => env.screen.set(ShowcaseScreen::ControlsAndMenus),
            3 => env.screen.set(ShowcaseScreen::SearchAndInputs),
            _ => {
                let target = catalog_screen.get();
                env.screen.set(target);
            }
        })
        .modifier(Modifier::new().fill_max_size())
        .content(move |tab_index| {
            let shown = match tab_index {
                0 => ShowcaseScreen::LiquidGlass,
                1 => ShowcaseScreen::SystemSettings,
                2 => ShowcaseScreen::ControlsAndMenus,
                3 => ShowcaseScreen::SearchAndInputs,
                _ => match env.screen.get() {
                    ShowcaseScreen::Collections
                    | ShowcaseScreen::IndicatorsAndEmpty
                    | ShowcaseScreen::Presentations => env.screen.get(),
                    _ => catalog_screen.get(),
                },
            };
            if tab_index == 4 && catalog_screen.get() != shown {
                catalog_screen.set(shown);
            }
            let detail = showcase_detail_stack(env, theme, shown, tab_index == 4);
            if let Some(opener) = drawer_opener {
                detail.drawer_opener_shared(opener);
            }
        });
}

#[tessera]
fn toolbar_search_capsule(theme: CupertinoTheme, search_query: State<String>) {
    let ink = theme.glass_ink_color();
    let has_query = !search_query.with(String::is_empty);
    glass()
        .material(GlassMaterial::Regular)
        .modifier(Modifier::new().width(Dp(240.0)).height(Dp(44.0)))
        .child(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_size()
                        .padding_symmetric(Dp(14.0), Dp::ZERO),
                )
                .children(move || {
                    cupertino_symbol(CupertinoSymbol::MagnifyingGlass, Dp(16.5))
                        .color(ink.with_alpha(0.75));
                    spacer().modifier(Modifier::new().width(Dp(6.0)));
                    text_field()
                        .style(TextFieldStyle::Plain)
                        .placeholder("Search")
                        .initial_text(search_query.get())
                        .accessibility_label("Toolbar Search")
                        .on_change(move |next: String| {
                            search_query.set(next.clone());
                            next
                        })
                        .modifier(Modifier::new().weight(1.0));
                    if has_query {
                        spacer().modifier(Modifier::new().width(Dp(4.0)));
                        cupertino_symbol(CupertinoSymbol::XmarkCircleFill, Dp(17.5))
                            .color(ink.with_alpha(0.92))
                            .modifier(Modifier::new().clickable(ClickableArgs {
                                on_click: Callback::new(move || search_query.set(String::new())),
                                role: Some(Role::Button),
                                label: Some(String::from("Clear Search")),
                                ..Default::default()
                            }));
                    }
                });
        });
}

#[tessera]
fn floating_scope_bar(
    selected: usize,
    labels: Vec<String>,
    theme: CupertinoTheme,
    on_select: CallbackWith<usize>,
) {
    let dark = theme.appearance == Appearance::Dark;
    let active_fill = Color::BLACK.with_alpha(if dark { 0.75 } else { 0.16 });
    let ink = theme.glass_ink_color();
    glass()
        .material(GlassMaterial::Regular)
        .padding(Dp(4.0))
        .modifier(Modifier::new().fill_max_width().height(Dp(36.0)))
        .child(move || {
            let labels = labels.clone();
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
                    for (index, label) in labels.iter().cloned().enumerate() {
                        let is_selected = index == selected;
                        let mut item_modifier = Modifier::new().weight(1.0).fill_max_height();
                        if is_selected {
                            item_modifier =
                                item_modifier.background_with_shape(active_fill, Shape::CAPSULE);
                        }
                        item_modifier = item_modifier.selectable(SelectableArgs {
                            selected: is_selected,
                            on_click: Callback::new(move || on_select.call(index)),
                            role: Some(Role::RadioButton),
                            label: Some(label.clone()),
                            ..Default::default()
                        });
                        boxed()
                            .alignment(Alignment::Center)
                            .modifier(item_modifier)
                            .children(move || {
                                text(label.clone())
                                    .single_line(true)
                                    .style(TextStyle::footnote().with_weight(if is_selected {
                                        600
                                    } else {
                                        500
                                    }))
                                    .color(ink);
                            });
                    }
                });
        });
}

#[tessera]
fn showcase_detail_stack(
    env: ShowcaseEnv,
    theme: CupertinoTheme,
    current: ShowcaseScreen,
    drawer_opener: Option<Callback>,
    show_catalog_bar: bool,
) {
    let is_compact = env.viewport_width.get() < COMPACT_BREAKPOINT;
    let detail_bg = match current {
        ShowcaseScreen::SystemSettings => theme.system_grouped_background(),
        ShowcaseScreen::Collections if is_compact => theme.system_grouped_background(),
        _ => theme.system_background(),
    };
    let show_toolbar_search = current == ShowcaseScreen::SearchAndInputs && !is_compact;
    let show_compact_scopes = current == ShowcaseScreen::SearchAndInputs && is_compact;

    column()
        .modifier(Modifier::new().fill_max_size().background(detail_bg))
        .children(move || {
            let stack = navigation_stack(current.title())
                .title_display_mode(NavigationTitleDisplayMode::Large)
                .actions(move || {
                    toolbar_group().content(move || {
                        toolbar_button()
                            .symbol(ToolbarSymbol::Filter)
                            .accessibility_label(I18N.text("ui-cupertino-filter"))
                            .on_click(|| {});
                        toolbar_button()
                            .symbol(ToolbarSymbol::Share)
                            .accessibility_label(I18N.text("ui-cupertino-share"))
                            .on_click(|| {});
                    });
                    if show_toolbar_search {
                        toolbar_search_capsule(theme, env.search_query);
                    }
                });

            let stack = if let Some(opener) = drawer_opener {
                stack.leading(move || {
                    toolbar_button()
                        .symbol(ToolbarSymbol::More)
                        .accessibility_label(I18N.text("ui-open-navigation-drawer"))
                        .on_click_shared(opener);
                })
            } else {
                stack
            };

            if show_compact_scopes {
                stack.bottom_accessory(move || {
                    floating_scope_bar(
                        env.search_scope.get(),
                        vec![
                            "All".into(),
                            "Controls".into(),
                            "Shaders".into(),
                            "Tokens".into(),
                        ],
                        theme,
                        CallbackWith::new(move |index| env.search_scope.set(index)),
                    );
                });
            } else if show_catalog_bar {
                let catalog_idx = match current {
                    ShowcaseScreen::IndicatorsAndEmpty => 1,
                    ShowcaseScreen::Presentations => 2,
                    _ => 0,
                };
                stack.bottom_accessory(move || {
                    floating_scope_bar(
                        catalog_idx,
                        vec![
                            I18N.text("ui-cupertino-catalog-collections"),
                            I18N.text("ui-cupertino-catalog-progress"),
                            I18N.text("ui-cupertino-catalog-sheets"),
                        ],
                        theme,
                        CallbackWith::new(move |index| {
                            let next = match index {
                                1 => ShowcaseScreen::IndicatorsAndEmpty,
                                2 => ShowcaseScreen::Presentations,
                                _ => ShowcaseScreen::Collections,
                            };
                            env.screen.set(next);
                        }),
                    );
                });
            }

            boxed()
                .modifier(Modifier::new().fill_max_width().weight(1.0))
                .children(move || match current {
                    ShowcaseScreen::LiquidGlass => {
                        liquid_glass_screen();
                    }
                    ShowcaseScreen::SystemSettings => {
                        system_settings_screen();
                    }
                    ShowcaseScreen::ControlsAndMenus => {
                        controls_and_menus_screen();
                    }
                    ShowcaseScreen::SearchAndInputs => {
                        search_and_inputs_screen();
                    }
                    ShowcaseScreen::Collections => {
                        collections_screen();
                    }
                    ShowcaseScreen::IndicatorsAndEmpty => {
                        indicators_and_empty_screen();
                    }
                    ShowcaseScreen::Presentations => {
                        presentations_screen();
                    }
                });
        });
}
