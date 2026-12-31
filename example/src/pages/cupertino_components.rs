//! Apple Human Interface Guidelines (HIG) design-system gallery and interactive specification
//! browser for Tessera's experimental Cupertino component library.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        button::{ButtonStyle, button},
        glass::{GlassMaterial, glass},
        list::{ListStyle, list, list_row, list_section},
        navigation_split_view::{NavigationSplitViewVisibility, navigation_split_view},
        navigation_stack::{NavigationTitleDisplayMode, navigation_stack},
        picker::{PickerStyle, picker},
        presentations::{SheetDetent, inspector, sheet},
        scroll_view::scroll_view,
        tab_view::{TabItem, TabViewStyle, tab_view},
        text::text,
        text_field::{TextFieldStyle, text_field},
        theme::{
            Appearance, CupertinoIdiom, CupertinoTheme, LiquidGlassPreference, TextStyle,
            cupertino_theme,
        },
        toolbar::{ToolbarSymbol, toolbar_button, toolbar_group},
    },
    md3::theme::MaterialTheme,
    modifier::ModifierExt as _,
    row::row,
    spacer::spacer,
};
use tessera_foundation::modifier::{ClickableArgs, ModifierExt as _, Padding};
use tessera_i18n::{I18n, langid};
use tessera_shard::shard;
use tessera_ui::{
    Callback, Color, Dp, LayoutCoordinates, Model, ModelInit, Modifier, RenderSlot, State,
    accesskit::Role, key, modifier::FocusModifierExt as _, provide_context, remember, tessera,
    use_context,
};

use crate::res::I18N;

use self::{
    actions_pages::{buttons_page, menus_page},
    environment_panel::environment_panel,
    foundations_pages::{foundations_page, liquid_glass_page},
    gallery_screen::gallery_screen,
    inputs_pages::{date_and_color_pickers_page, text_fields_and_search_page},
    layout_pages::{lists_and_forms_page, tables_and_grids_page},
    navigation_and_presentations_pages::{navigation_and_toolbars_page, presentations_page},
    selection_pages::{pickers_page, sliders_and_steppers_page, toggles_page},
    shared::{CupertinoSymbol, cupertino_symbol},
    status_pages::{content_unavailable_page, progress_and_gauges_page},
};

pub(crate) mod actions_pages;
pub(crate) mod article;
pub(crate) mod environment_panel;
pub(crate) mod foundations_pages;
pub(crate) mod gallery_screen;
pub(crate) mod inputs_pages;
pub(crate) mod layout_pages;
pub(crate) mod navigation_and_presentations_pages;
pub(crate) mod selection_pages;
pub(crate) mod shared;
pub(crate) mod status_pages;

#[cfg(test)]
#[path = "cupertino_components_tests.rs"]
mod tests;

const COMPACT_BREAKPOINT: Dp = Dp(760.0);

/// Context callback provided by the host app so the Cupertino shell can toggle the app drawer.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct AppDrawerOpener(pub Callback);

/// Apple Human Interface Guidelines category grouping for Cupertino components.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HigCategory {
    Foundations,
    MenusAndActions,
    SelectionAndInput,
    Status,
    LayoutAndOrganization,
    NavigationAndSearch,
    Presentation,
}

impl HigCategory {
    pub(crate) const ALL: [Self; 7] = [
        Self::Foundations,
        Self::MenusAndActions,
        Self::SelectionAndInput,
        Self::Status,
        Self::LayoutAndOrganization,
        Self::NavigationAndSearch,
        Self::Presentation,
    ];

    pub(crate) fn title(self) -> String {
        let key = match self {
            Self::Foundations => "ui-cupertino-cat-foundations",
            Self::MenusAndActions => "ui-cupertino-cat-actions",
            Self::SelectionAndInput => "ui-cupertino-cat-selection",
            Self::Status => "ui-cupertino-cat-status",
            Self::LayoutAndOrganization => "ui-cupertino-cat-layout",
            Self::NavigationAndSearch => "ui-cupertino-cat-navigation",
            Self::Presentation => "ui-cupertino-cat-presentation",
        };
        I18N.text(key)
    }

    pub(crate) fn short_title(self) -> String {
        let key = match self {
            Self::Foundations => "ui-cupertino-cat-foundations-short",
            Self::MenusAndActions => "ui-cupertino-cat-actions-short",
            Self::SelectionAndInput => "ui-cupertino-cat-selection-short",
            Self::Status => "ui-cupertino-cat-status-short",
            Self::LayoutAndOrganization => "ui-cupertino-cat-layout-short",
            Self::NavigationAndSearch => "ui-cupertino-cat-navigation-short",
            Self::Presentation => "ui-cupertino-cat-presentation-short",
        };
        I18N.text(key)
    }

    pub(crate) fn accent_color(self, theme: CupertinoTheme) -> Color {
        match self {
            Self::Foundations => theme.system_cyan(),
            Self::MenusAndActions => theme.system_blue(),
            Self::SelectionAndInput => theme.system_indigo(),
            Self::Status => theme.system_orange(),
            Self::LayoutAndOrganization => theme.system_teal(),
            Self::NavigationAndSearch => theme.system_purple(),
            Self::Presentation => theme.system_pink(),
        }
    }
}

/// All destinations inside the redesigned Cupertino HIG gallery and specification browser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CupertinoDestination {
    #[default]
    Gallery,
    LiquidGlass,
    Foundations,
    Buttons,
    Menus,
    Toggles,
    Pickers,
    SlidersAndSteppers,
    TextFieldsAndSearch,
    DateAndColorPickers,
    ProgressAndGauges,
    ContentUnavailable,
    ListsAndForms,
    TablesAndGrids,
    NavigationAndToolbars,
    Presentations,
}

impl CupertinoDestination {
    pub(crate) const ALL: [Self; 16] = [
        Self::Gallery,
        Self::LiquidGlass,
        Self::Foundations,
        Self::Buttons,
        Self::Menus,
        Self::Toggles,
        Self::Pickers,
        Self::SlidersAndSteppers,
        Self::TextFieldsAndSearch,
        Self::DateAndColorPickers,
        Self::ProgressAndGauges,
        Self::ContentUnavailable,
        Self::ListsAndForms,
        Self::TablesAndGrids,
        Self::NavigationAndToolbars,
        Self::Presentations,
    ];

    pub(crate) const PAGES: [Self; 15] = [
        Self::LiquidGlass,
        Self::Foundations,
        Self::Buttons,
        Self::Menus,
        Self::Toggles,
        Self::Pickers,
        Self::SlidersAndSteppers,
        Self::TextFieldsAndSearch,
        Self::DateAndColorPickers,
        Self::ProgressAndGauges,
        Self::ContentUnavailable,
        Self::ListsAndForms,
        Self::TablesAndGrids,
        Self::NavigationAndToolbars,
        Self::Presentations,
    ];

    #[cfg(test)]
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Gallery => "gallery",
            Self::LiquidGlass => "liquid_glass",
            Self::Foundations => "foundations",
            Self::Buttons => "buttons",
            Self::Menus => "menus",
            Self::Toggles => "toggles",
            Self::Pickers => "pickers",
            Self::SlidersAndSteppers => "sliders_and_steppers",
            Self::TextFieldsAndSearch => "text_fields_and_search",
            Self::DateAndColorPickers => "date_and_color_pickers",
            Self::ProgressAndGauges => "progress_and_gauges",
            Self::ContentUnavailable => "content_unavailable",
            Self::ListsAndForms => "lists_and_forms",
            Self::TablesAndGrids => "tables_and_grids",
            Self::NavigationAndToolbars => "navigation_and_toolbars",
            Self::Presentations => "presentations",
        }
    }

    pub(crate) fn index(self) -> usize {
        Self::ALL.iter().position(|item| *item == self).unwrap_or(0)
    }

    pub(crate) fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or(Self::Gallery)
    }

    pub(crate) fn category(self) -> Option<HigCategory> {
        match self {
            Self::Gallery => None,
            Self::LiquidGlass | Self::Foundations => Some(HigCategory::Foundations),
            Self::Buttons | Self::Menus => Some(HigCategory::MenusAndActions),
            Self::Toggles
            | Self::Pickers
            | Self::SlidersAndSteppers
            | Self::TextFieldsAndSearch
            | Self::DateAndColorPickers => Some(HigCategory::SelectionAndInput),
            Self::ProgressAndGauges | Self::ContentUnavailable => Some(HigCategory::Status),
            Self::ListsAndForms | Self::TablesAndGrids => Some(HigCategory::LayoutAndOrganization),
            Self::NavigationAndToolbars => Some(HigCategory::NavigationAndSearch),
            Self::Presentations => Some(HigCategory::Presentation),
        }
    }

    pub(crate) fn title(self) -> String {
        let key = match self {
            Self::Gallery => "ui-cupertino-gallery-title",
            Self::LiquidGlass => "ui-cupertino-page-liquid-glass-title",
            Self::Foundations => "ui-cupertino-page-foundations-title",
            Self::Buttons => "ui-cupertino-page-buttons-title",
            Self::Menus => "ui-cupertino-page-menus-title",
            Self::Toggles => "ui-cupertino-page-toggles-title",
            Self::Pickers => "ui-cupertino-page-pickers-title",
            Self::SlidersAndSteppers => "ui-cupertino-page-sliders-title",
            Self::TextFieldsAndSearch => "ui-cupertino-page-inputs-title",
            Self::DateAndColorPickers => "ui-cupertino-page-date-color-title",
            Self::ProgressAndGauges => "ui-cupertino-page-progress-title",
            Self::ContentUnavailable => "ui-cupertino-page-empty-title",
            Self::ListsAndForms => "ui-cupertino-page-lists-title",
            Self::TablesAndGrids => "ui-cupertino-page-tables-title",
            Self::NavigationAndToolbars => "ui-cupertino-page-navigation-title",
            Self::Presentations => "ui-cupertino-page-presentations-title",
        };
        I18N.text(key)
    }

    pub(crate) fn subtitle(self) -> String {
        let key = match self {
            Self::Gallery => "ui-cupertino-gallery-hero-subtitle",
            Self::LiquidGlass => "ui-cupertino-page-liquid-glass-subtitle",
            Self::Foundations => "ui-cupertino-page-foundations-subtitle",
            Self::Buttons => "ui-cupertino-page-buttons-subtitle",
            Self::Menus => "ui-cupertino-page-menus-subtitle",
            Self::Toggles => "ui-cupertino-page-toggles-subtitle",
            Self::Pickers => "ui-cupertino-page-pickers-subtitle",
            Self::SlidersAndSteppers => "ui-cupertino-page-sliders-subtitle",
            Self::TextFieldsAndSearch => "ui-cupertino-page-inputs-subtitle",
            Self::DateAndColorPickers => "ui-cupertino-page-date-color-subtitle",
            Self::ProgressAndGauges => "ui-cupertino-page-progress-subtitle",
            Self::ContentUnavailable => "ui-cupertino-page-empty-subtitle",
            Self::ListsAndForms => "ui-cupertino-page-lists-subtitle",
            Self::TablesAndGrids => "ui-cupertino-page-tables-subtitle",
            Self::NavigationAndToolbars => "ui-cupertino-page-navigation-subtitle",
            Self::Presentations => "ui-cupertino-page-presentations-subtitle",
        };
        I18N.text(key)
    }

    pub(crate) fn symbol(self) -> CupertinoSymbol {
        match self {
            Self::Gallery => CupertinoSymbol::SquareGrid,
            Self::LiquidGlass => CupertinoSymbol::SparklesStack,
            Self::Foundations => CupertinoSymbol::PaintbrushFill,
            Self::Buttons => CupertinoSymbol::CapsuleFill,
            Self::Menus => CupertinoSymbol::MenuSelection,
            Self::Toggles => CupertinoSymbol::CheckCircle,
            Self::Pickers => CupertinoSymbol::CapsuleHalf,
            Self::SlidersAndSteppers => CupertinoSymbol::SliderGrid,
            Self::TextFieldsAndSearch => CupertinoSymbol::SearchCircleFill,
            Self::DateAndColorPickers => CupertinoSymbol::Clock,
            Self::ProgressAndGauges => CupertinoSymbol::GaugeDotsNeedle,
            Self::ContentUnavailable => CupertinoSymbol::SparkleMagnifyingGlass,
            Self::ListsAndForms => CupertinoSymbol::ListIndent,
            Self::TablesAndGrids => CupertinoSymbol::TableCellsFill,
            Self::NavigationAndToolbars => CupertinoSymbol::SidebarSquares,
            Self::Presentations => CupertinoSymbol::StackedSheets,
        }
    }

    pub(crate) fn accent_color(self, theme: CupertinoTheme) -> Color {
        match self.category() {
            Some(category) => category.accent_color(theme),
            None => theme.tint_color(),
        }
    }

    pub(crate) fn keywords(self) -> &'static str {
        match self {
            Self::Gallery => "gallery home overview components",
            Self::LiquidGlass => {
                "glass glass_group refraction blur clear tinted reduce transparency"
            }
            Self::Foundations => {
                "color typography dynamic type divider group_box theme control size"
            }
            Self::Buttons => {
                "button control_group label link help_link glass prominent destructive"
            }
            Self::Menus => "menu menu_item context_menu pull-down popup",
            Self::Toggles => "toggle switch checkbox indeterminate mixed",
            Self::Pickers => "picker segmented floating capsule radio inline palette popup",
            Self::SlidersAndSteppers => "slider tick marks step stepper increment",
            Self::TextFieldsAndSearch => {
                "text_field secure_field search_field searchable text_editor"
            }
            Self::DateAndColorPickers => "date_picker calendar clock time color_picker swatch",
            Self::ProgressAndGauges => "progress_view spinner linear circular gauge capacity",
            Self::ContentUnavailable => "content_unavailable_view empty error offline",
            Self::ListsAndForms => "list inset grouped plain bordered sidebar form labeled_content",
            Self::TablesAndGrids => "table sort grid disclosure_group outline_group split_view",
            Self::NavigationAndToolbars => {
                "navigation_stack navigation_split_view tab_view toolbar"
            }
            Self::Presentations => "sheet popover alert confirmation_dialog inspector help tooltip",
        }
    }

    pub(crate) fn matches_query(self, query: &str) -> bool {
        let trimmed = query.trim().to_lowercase();
        if trimmed.is_empty() {
            return true;
        }
        self.title().to_lowercase().contains(&trimmed)
            || self.subtitle().to_lowercase().contains(&trimmed)
            || self.keywords().contains(&trimmed)
            || self
                .category()
                .is_some_and(|cat| cat.title().to_lowercase().contains(&trimmed))
    }

    pub(crate) fn previous(self) -> Option<Self> {
        let pos = Self::PAGES.iter().position(|item| *item == self)?;
        pos.checked_sub(1).map(|idx| Self::PAGES[idx])
    }

    pub(crate) fn next(self) -> Option<Self> {
        let pos = Self::PAGES.iter().position(|item| *item == self)?;
        Self::PAGES.get(pos + 1).copied()
    }
}

/// Appearance override selectable from the showcase toolbar and environment inspector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ThemeMode {
    Light,
    Dark,
    #[default]
    Automatic,
}

/// Reduced-transparency override selectable in the environment inspector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ReduceTransparencyMode {
    #[default]
    System,
    Off,
    On,
}

/// Live environment shared by the Cupertino HIG shell, gallery, inspector, and 15 spec pages.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct ShowcaseEnv {
    pub destination: State<CupertinoDestination>,
    pub theme_mode: State<ThemeMode>,
    pub idiom: State<CupertinoIdiom>,
    pub custom_accent: State<Option<Color>>,
    pub glass_tint_amount: State<Option<f64>>,
    pub reduce_transparency_mode: State<ReduceTransparencyMode>,
    pub inspector_open: State<bool>,
    pub gallery_query: State<String>,
    pub gallery_category: State<Option<HigCategory>>,
    pub viewport_width: State<Dp>,
    pub system_dark: bool,
}

impl ShowcaseEnv {
    pub(crate) fn is_compact(self) -> bool {
        self.viewport_width.get() < COMPACT_BREAKPOINT
    }

    pub(crate) fn open_destination(self, destination: CupertinoDestination) {
        self.destination.set(destination);
    }
}

struct ShowcaseModel {
    destination: State<CupertinoDestination>,
    theme_mode: State<ThemeMode>,
    idiom: State<CupertinoIdiom>,
    custom_accent: State<Option<Color>>,
    glass_tint_amount: State<Option<f64>>,
    reduce_transparency_mode: State<ReduceTransparencyMode>,
    inspector_open: State<bool>,
    gallery_query: State<String>,
    gallery_category: State<Option<HigCategory>>,
    viewport_width: State<Dp>,
    visibility: State<NavigationSplitViewVisibility>,
    compact_foundation: State<CupertinoDestination>,
    compact_component: State<Option<CupertinoDestination>>,
}

impl ModelInit for ShowcaseModel {
    fn init() -> Self {
        Self {
            destination: State::new(CupertinoDestination::Gallery),
            theme_mode: State::new(ThemeMode::Automatic),
            idiom: State::new(CupertinoIdiom::Touch),
            custom_accent: State::new(None),
            glass_tint_amount: State::new(None),
            reduce_transparency_mode: State::new(ReduceTransparencyMode::System),
            inspector_open: State::new(false),
            gallery_query: State::new(String::new()),
            gallery_category: State::new(None),
            viewport_width: State::new(Dp(1080.0)),
            visibility: State::new(NavigationSplitViewVisibility::All),
            compact_foundation: State::new(CupertinoDestination::LiquidGlass),
            compact_component: State::new(None),
        }
    }
}

#[shard]
pub fn cupertino_components_page(model: Model<ShowcaseModel>) {
    let (
        destination,
        theme_mode,
        idiom,
        custom_accent,
        glass_tint_amount,
        reduce_transparency_mode,
        inspector_open,
        gallery_query,
        gallery_category,
        viewport_width,
        visibility,
        compact_foundation,
        compact_component,
    ) = model.with(|m| {
        (
            m.destination,
            m.theme_mode,
            m.idiom,
            m.custom_accent,
            m.glass_tint_amount,
            m.reduce_transparency_mode,
            m.inspector_open,
            m.gallery_query,
            m.gallery_category,
            m.viewport_width,
            m.visibility,
            m.compact_foundation,
            m.compact_component,
        )
    });
    let system_dark = use_context::<MaterialTheme>().is_some_and(|t| t.get().color_scheme.is_dark);
    let env = ShowcaseEnv {
        destination,
        theme_mode,
        idiom,
        custom_accent,
        glass_tint_amount,
        reduce_transparency_mode,
        inspector_open,
        gallery_query,
        gallery_category,
        viewport_width,
        system_dark,
    };
    cupertino_showcase_shell(env, visibility, compact_foundation, compact_component);
}

/// Renders a single Cupertino HIG destination deterministically for tests and visual verification.
#[tessera]
pub(crate) fn cupertino_showcase_preview(
    destination_value: CupertinoDestination,
    appearance: Appearance,
    idiom_value: CupertinoIdiom,
) {
    let destination = remember(|| destination_value);
    let theme_mode = remember(|| match appearance {
        Appearance::Light => ThemeMode::Light,
        Appearance::Dark => ThemeMode::Dark,
    });
    let idiom = remember(|| idiom_value);
    let custom_accent = remember(|| None::<Color>);
    let glass_tint_amount = remember(|| None::<f64>);
    let reduce_transparency_mode = remember(|| ReduceTransparencyMode::System);
    let inspector_open = remember(|| false);
    let gallery_query = remember(String::new);
    let gallery_category = remember(|| None::<HigCategory>);
    let viewport_width = remember(|| Dp(1080.0));
    let visibility = remember(|| NavigationSplitViewVisibility::All);
    let compact_foundation = remember(|| match destination_value {
        CupertinoDestination::Foundations => CupertinoDestination::Foundations,
        _ => CupertinoDestination::LiquidGlass,
    });
    let compact_component = remember(|| match destination_value.category() {
        Some(HigCategory::Foundations) | None => None,
        Some(_) => Some(destination_value),
    });
    let env = ShowcaseEnv {
        destination,
        theme_mode,
        idiom,
        custom_accent,
        glass_tint_amount,
        reduce_transparency_mode,
        inspector_open,
        gallery_query,
        gallery_category,
        viewport_width,
        system_dark: appearance == Appearance::Dark,
    };
    cupertino_showcase_shell(env, visibility, compact_foundation, compact_component);
}

#[tessera]
fn cupertino_showcase_shell(
    env: ShowcaseEnv,
    visibility: State<NavigationSplitViewVisibility>,
    compact_foundation: State<CupertinoDestination>,
    compact_component: State<Option<CupertinoDestination>>,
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
    let liquid_glass = LiquidGlassPreference::default()
        .with_tint_amount_override(env.glass_tint_amount.get().map(|v| v as f32))
        .with_reduce_transparency(match env.reduce_transparency_mode.get() {
            ReduceTransparencyMode::System => None,
            ReduceTransparencyMode::Off => Some(false),
            ReduceTransparencyMode::On => Some(true),
        });

    let theme_builder = cupertino_theme()
        .theme(theme)
        .idiom(idiom)
        .liquid_glass(liquid_glass);
    let theme_builder = if let Some(accent) = accent {
        theme_builder.accent_color(accent)
    } else {
        theme_builder
    };

    theme_builder.child(move || {
        provide_context(env, move || {
            showcase_responsive_root(
                env,
                theme,
                visibility,
                compact_foundation,
                compact_component,
            );
        });
    });
}

#[tessera]
fn showcase_responsive_root(
    env: ShowcaseEnv,
    theme: CupertinoTheme,
    visibility: State<NavigationSplitViewVisibility>,
    compact_foundation: State<CupertinoDestination>,
    compact_component: State<Option<CupertinoDestination>>,
) {
    let is_compact = env.is_compact();
    let drawer_opener = use_context::<AppDrawerOpener>().map(|opener| opener.get());
    let root_bg = theme.system_grouped_background();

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
                let shell = compact_tab_shell(env, theme, compact_foundation, compact_component);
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
    let current = env.destination.get();
    let sidebar_collapsed = matches!(
        visibility.get(),
        NavigationSplitViewVisibility::DoubleColumn | NavigationSplitViewVisibility::DetailOnly
    );

    let split = navigation_split_view()
        .sidebar_width(Dp(280.0))
        .sidebar_title(I18N.text("ui-cupertino-sidebar-title"))
        .column_visibility(visibility.get())
        .on_column_visibility_change(move |next| visibility.set(next))
        .sidebar(move || {
            sidebar_list(env, theme);
        })
        .detail(move || {
            inspector(env.inspector_open.get())
                .inspector_width(Dp(320.0))
                .content(move || {
                    environment_panel(env, theme, false);
                })
                .child(move || {
                    let detail = showcase_detail_stack(env, theme, current, false);
                    if sidebar_collapsed && let Some(opener) = drawer_opener {
                        detail.drawer_opener_shared(opener);
                    }
                });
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
    let selected = env.destination.get();
    let secondary = theme.secondary_label_color();

    scroll_view()
        .modifier(Modifier::new().fill_max_size())
        .content_padding(Padding {
            left: Dp(0.0),
            right: Dp(0.0),
            top: Dp(4.0),
            bottom: Dp(24.0),
        })
        .child(move || {
            list()
                .style(ListStyle::Sidebar)
                .selection(selected.index())
                .on_select(move |idx| {
                    env.open_destination(CupertinoDestination::from_index(idx));
                })
                .accessibility_label(I18N.text("ui-cupertino-sidebar-title"))
                .modifier(Modifier::new().fill_max_width())
                .content(move || {
                    list_section().content(move || {
                        sidebar_row(CupertinoDestination::Gallery, selected, theme, secondary);
                    });
                    for category in HigCategory::ALL {
                        let header = category.title();
                        list_section().header(header).content(move || {
                            for dest in CupertinoDestination::PAGES {
                                if dest.category() == Some(category) {
                                    sidebar_row(dest, selected, theme, secondary);
                                }
                            }
                        });
                    }
                });
        });
}

#[tessera]
fn sidebar_row(
    dest: CupertinoDestination,
    selected: CupertinoDestination,
    theme: CupertinoTheme,
    secondary: Color,
) {
    let is_selected = selected == dest;
    let title = dest.title();
    let icon_color = if is_selected {
        Color::WHITE
    } else {
        dest.accent_color(theme)
    };
    let title_color = if is_selected {
        Color::WHITE
    } else {
        theme.label_color()
    };
    let _ = secondary;

    list_row(dest.index())
        .accessibility_label(title.clone())
        .content(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .padding_symmetric(Dp(2.0), Dp(3.0)),
                )
                .children(move || {
                    boxed()
                        .alignment(Alignment::Center)
                        .modifier(Modifier::new().size(Dp(24.0), Dp(22.0)))
                        .children(move || {
                            cupertino_symbol(dest.symbol(), Dp(17.5)).color(icon_color);
                        });
                    spacer().modifier(Modifier::new().width(Dp(8.0)));
                    text(title.clone())
                        .style(TextStyle::subheadline().with_weight(if is_selected {
                            600
                        } else {
                            400
                        }))
                        .color(title_color)
                        .single_line(true);
                });
        });
}

#[tessera]
fn compact_tab_shell(
    env: ShowcaseEnv,
    theme: CupertinoTheme,
    compact_foundation: State<CupertinoDestination>,
    compact_component: State<Option<CupertinoDestination>>,
    drawer_opener: Option<Callback>,
) {
    let current = env.destination.get();
    let active_tab = match current {
        CupertinoDestination::Gallery => 0,
        CupertinoDestination::LiquidGlass | CupertinoDestination::Foundations => 1,
        _ => {
            if env.inspector_open.get() && compact_component.get().is_none() {
                3
            } else {
                2
            }
        }
    };
    let active_tab = remember(|| active_tab);

    let items = vec![
        TabItem::new(I18N.text("ui-cupertino-tab-gallery")).custom_icon(RenderSlot::new(|| {
            cupertino_symbol(CupertinoSymbol::SquareGrid, Dp(23.5));
        })),
        TabItem::new(I18N.text("ui-cupertino-tab-foundations")).custom_icon(RenderSlot::new(
            || {
                cupertino_symbol(CupertinoSymbol::SparklesStack, Dp(23.5));
            },
        )),
        TabItem::new(I18N.text("ui-cupertino-tab-components")).custom_icon(RenderSlot::new(|| {
            cupertino_symbol(CupertinoSymbol::SidebarSquares, Dp(23.5));
        })),
        TabItem::new(I18N.text("ui-cupertino-tab-appearance")).custom_icon(RenderSlot::new(|| {
            cupertino_symbol(CupertinoSymbol::Gear, Dp(23.5));
        })),
    ];
    let titles: Vec<String> = items.iter().map(|item| item.title.clone()).collect();

    sheet(env.inspector_open.get())
        .detent(SheetDetent::Medium)
        .show_grabber(true)
        .title(I18N.text("ui-cupertino-env-title"))
        .header(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    text(I18N.text("ui-cupertino-env-title")).style(TextStyle::headline());
                    spacer().modifier(Modifier::new().weight(1.0));
                    button(I18N.text("ui-cupertino-done"))
                        .style(ButtonStyle::GlassProminent)
                        .on_click(move || env.inspector_open.set(false));
                });
        })
        .on_dismiss(move || env.inspector_open.set(false))
        .content(move || {
            environment_panel(env, theme, true);
        });

    tab_view(active_tab.get(), titles)
        .items(items)
        .style(TabViewStyle::FloatingBar)
        .on_select(move |index| {
            let previous_tab = active_tab.get();
            if previous_tab == 2 && index != 2 {
                let current_dest = env.destination.get();
                if !matches!(
                    current_dest,
                    CupertinoDestination::Gallery
                        | CupertinoDestination::Foundations
                        | CupertinoDestination::LiquidGlass
                ) {
                    compact_component.set(Some(current_dest));
                }
            }
            active_tab.set(index);
            match index {
                0 => env.destination.set(CupertinoDestination::Gallery),
                1 => env.destination.set(compact_foundation.get()),
                2 => {
                    if let Some(page) = compact_component.get() {
                        env.destination.set(page);
                    }
                }
                _ => {}
            }
        })
        .modifier(Modifier::new().fill_max_size())
        .content(move |tab_index| match tab_index {
            0 => {
                let shown = env.destination.get();
                let detail = showcase_detail_stack(env, theme, shown, false);
                if let Some(opener) = drawer_opener {
                    detail.drawer_opener_shared(opener);
                }
            }
            1 => {
                let shown = match env.destination.get() {
                    CupertinoDestination::Foundations => CupertinoDestination::Foundations,
                    CupertinoDestination::LiquidGlass => CupertinoDestination::LiquidGlass,
                    _ => compact_foundation.get(),
                };
                let detail = showcase_detail_stack(env, theme, shown, true);
                if let Some(opener) = drawer_opener {
                    detail.drawer_opener_shared(opener);
                }
            }
            2 => {
                if let Some(selected) = compact_component.get() {
                    let shown = match env.destination.get() {
                        CupertinoDestination::Gallery
                        | CupertinoDestination::Foundations
                        | CupertinoDestination::LiquidGlass => selected,
                        other => other,
                    };
                    let detail = showcase_detail_stack(env, theme, shown, false)
                        .back_label(I18N.text("ui-cupertino-tab-components"))
                        .on_back(move || {
                            compact_component.set(None);
                        });
                    if let Some(opener) = drawer_opener {
                        detail.drawer_opener_shared(opener);
                    }
                } else {
                    let list_page = compact_components_index(env, theme, compact_component);
                    if let Some(opener) = drawer_opener {
                        list_page.drawer_opener_shared(opener);
                    }
                }
            }
            _ => {
                column()
                    .modifier(
                        Modifier::new()
                            .fill_max_size()
                            .background(theme.system_grouped_background()),
                    )
                    .children(move || {
                        let mut stack = navigation_stack(I18N.text("ui-cupertino-tab-appearance"))
                            .title_display_mode(NavigationTitleDisplayMode::Large)
                            .actions(move || {
                                compact_appearance_toolbar(env, theme);
                            });
                        if let Some(opener) = drawer_opener {
                            stack = stack.leading(move || {
                                toolbar_button()
                                    .symbol(ToolbarSymbol::More)
                                    .accessibility_label(I18N.text("ui-open-navigation-drawer"))
                                    .on_click_shared(opener);
                            });
                        }
                        drop(stack);
                        boxed()
                            .modifier(Modifier::new().fill_max_width().weight(1.0))
                            .children(move || {
                                environment_panel(env, theme, false);
                            });
                    });
            }
        });
}

#[tessera]
fn compact_appearance_toolbar(env: ShowcaseEnv, theme: CupertinoTheme) {
    toolbar_group().content(move || {
        language_toolbar_button();
        appearance_toggle_button(env, theme);
    });
}

#[tessera]
fn compact_components_index(
    env: ShowcaseEnv,
    theme: CupertinoTheme,
    compact_component: State<Option<CupertinoDestination>>,
    drawer_opener: Option<Callback>,
) {
    let secondary = theme.secondary_label_color();
    column()
        .modifier(
            Modifier::new()
                .fill_max_size()
                .background(theme.system_grouped_background()),
        )
        .children(move || {
            let mut stack = navigation_stack(I18N.text("ui-cupertino-tab-components"))
                .title_display_mode(NavigationTitleDisplayMode::Large)
                .actions(move || {
                    showcase_toolbar_actions(env, theme, false);
                });
            if let Some(opener) = drawer_opener {
                stack = stack.leading(move || {
                    toolbar_button()
                        .symbol(ToolbarSymbol::More)
                        .accessibility_label(I18N.text("ui-open-navigation-drawer"))
                        .on_click_shared(opener);
                });
            }
            drop(stack);
            scroll_view()
                .modifier(Modifier::new().fill_max_width().weight(1.0))
                .content_padding(Padding {
                    left: Dp(0.0),
                    right: Dp(0.0),
                    top: Dp(4.0),
                    bottom: Dp(104.0),
                })
                .child(move || {
                    list()
                        .style(ListStyle::InsetGrouped)
                        .accessibility_label(I18N.text("ui-cupertino-tab-components"))
                        .on_select(move |idx| {
                            let dest = CupertinoDestination::from_index(idx);
                            compact_component.set(Some(dest));
                            env.open_destination(dest);
                        })
                        .modifier(Modifier::new().fill_max_width())
                        .content(move || {
                            for category in HigCategory::ALL {
                                if category == HigCategory::Foundations {
                                    continue;
                                }
                                list_section().header(category.title()).content(move || {
                                    for dest in CupertinoDestination::PAGES {
                                        if dest.category() == Some(category) {
                                            let title = dest.title();
                                            let subtitle = dest.subtitle();
                                            let icon_color = dest.accent_color(theme);
                                            list_row(dest.index())
                                                .accessibility_label(title.clone())
                                                .content(move || {
                                                    row()
                                                        .cross_axis_alignment(
                                                            CrossAxisAlignment::Center,
                                                        )
                                                        .modifier(
                                                            Modifier::new()
                                                                .fill_max_width()
                                                                .padding_symmetric(
                                                                    Dp(0.0),
                                                                    Dp(4.0),
                                                                ),
                                                        )
                                                        .children(move || {
                                                            cupertino_symbol(
                                                                dest.symbol(),
                                                                Dp(19.0),
                                                            )
                                                            .color(icon_color);
                                                            spacer().modifier(
                                                                Modifier::new().width(Dp(12.0)),
                                                            );
                                                            column()
                                                                .modifier(
                                                                    Modifier::new().weight(1.0),
                                                                )
                                                                .children(move || {
                                                                    text(title.clone())
                                                                        .style(TextStyle::body())
                                                                        .single_line(true);
                                                                    text(subtitle.clone())
                                                                        .style(
                                                                            TextStyle::caption1(),
                                                                        )
                                                                        .color(secondary)
                                                                        .single_line(true);
                                                                });
                                                            cupertino_symbol(
                                                                CupertinoSymbol::ChevronRight,
                                                                Dp(12.0),
                                                            )
                                                            .color(secondary.with_alpha(0.6));
                                                        });
                                                });
                                        }
                                    }
                                });
                            }
                        });
                });
        });
}

#[tessera]
fn toolbar_search_capsule(theme: CupertinoTheme, search_query: State<String>) {
    let ink = theme.glass_ink_color();
    let has_query = !search_query.with(String::is_empty);
    glass()
        .material(GlassMaterial::Regular)
        .modifier(Modifier::new().width(Dp(230.0)).height(Dp(40.0)))
        .child(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_size()
                        .padding_symmetric(Dp(12.0), Dp::ZERO),
                )
                .children(move || {
                    cupertino_symbol(CupertinoSymbol::MagnifyingGlass, Dp(15.5))
                        .color(ink.with_alpha(0.75));
                    spacer().modifier(Modifier::new().width(Dp(6.0)));
                    text_field()
                        .style(TextFieldStyle::Plain)
                        .placeholder(I18N.text("ui-cupertino-gallery-search-placeholder"))
                        .initial_text(search_query.get())
                        .accessibility_label(I18N.text("ui-cupertino-gallery-search-label"))
                        .on_change(move |next: String| {
                            search_query.set(next.clone());
                            next
                        })
                        .modifier(Modifier::new().weight(1.0));
                    if has_query {
                        spacer().modifier(Modifier::new().width(Dp(4.0)));
                        cupertino_symbol(CupertinoSymbol::XmarkCircleFill, Dp(16.0))
                            .color(ink.with_alpha(0.85))
                            .modifier(Modifier::new().clickable(ClickableArgs {
                                on_click: Callback::new(move || search_query.set(String::new())),
                                role: Some(Role::Button),
                                label: Some(I18N.text("ui-cupertino-clear-search")),
                                ..Default::default()
                            }));
                    }
                });
        });
}

#[tessera]
fn language_toolbar_button() {
    if let Some(locale) = I18n::try_current() {
        toolbar_button()
            .icon(|| {
                cupertino_symbol(CupertinoSymbol::Globe, Dp(18.5));
            })
            .accessibility_label(
                I18N.format(
                    "ui-switch-language",
                    [(
                        "language",
                        I18N.text(if locale.locale() == langid!("zh-CN") {
                            "ui-english"
                        } else {
                            "ui-language-chinese"
                        })
                        .into(),
                    )],
                ),
            )
            .on_click(move || {
                let chinese = locale.locale() == langid!("zh-CN");
                locale.set_locale(if chinese {
                    langid!("en")
                } else {
                    langid!("zh-CN")
                });
            });
    }
}

#[tessera]
fn appearance_toggle_button(env: ShowcaseEnv, theme: CupertinoTheme) {
    let is_dark = theme.appearance == Appearance::Dark;
    toolbar_button()
        .symbol(ToolbarSymbol::Appearance)
        .accessibility_label(I18N.text(if is_dark {
            "ui-cupertino-switch-to-light"
        } else {
            "ui-cupertino-switch-to-dark"
        }))
        .on_click(move || {
            env.theme_mode.set(if is_dark {
                ThemeMode::Light
            } else {
                ThemeMode::Dark
            });
        });
}

#[tessera]
fn showcase_toolbar_actions(env: ShowcaseEnv, theme: CupertinoTheme, show_search: bool) {
    let inspector_open = env.inspector_open.get();
    toolbar_group().content(move || {
        language_toolbar_button();
        appearance_toggle_button(env, theme);
        toolbar_button()
            .symbol(ToolbarSymbol::Inspector)
            .active(inspector_open)
            .accessibility_label(I18N.text("ui-cupertino-env-toggle"))
            .on_click(move || {
                env.inspector_open.set(!inspector_open);
            });
    });
    if show_search {
        toolbar_search_capsule(theme, env.gallery_query);
    }
}

#[tessera]
fn showcase_detail_stack(
    env: ShowcaseEnv,
    theme: CupertinoTheme,
    current: CupertinoDestination,
    drawer_opener: Option<Callback>,
    show_foundations_switch: bool,
    #[prop(into)] back_label: Option<String>,
    on_back: Option<Callback>,
) {
    let is_compact = env.is_compact();
    let show_search = current == CupertinoDestination::Gallery && !is_compact;
    let gallery_title = CupertinoDestination::Gallery.title();
    let back_title = back_label.unwrap_or_else(|| gallery_title.clone());
    let back_action = match on_back {
        Some(callback) => callback,
        None => Callback::new(move || env.open_destination(CupertinoDestination::Gallery)),
    };
    let path = if current == CupertinoDestination::Gallery || show_foundations_switch {
        Vec::new()
    } else {
        vec![current.title()]
    };
    let root_title = if show_foundations_switch {
        current.title()
    } else {
        back_title.clone()
    };

    column()
        .modifier(
            Modifier::new()
                .fill_max_size()
                .background(theme.system_grouped_background()),
        )
        .children(move || {
            let mut stack = navigation_stack(root_title.clone())
                .path(path.clone())
                .back_label(back_title.clone())
                .on_back_shared(back_action)
                .title_display_mode(NavigationTitleDisplayMode::Large)
                .actions(move || {
                    showcase_toolbar_actions(env, theme, show_search);
                });

            if let Some(opener) = drawer_opener
                && current == CupertinoDestination::Gallery
            {
                stack = stack.leading(move || {
                    toolbar_button()
                        .symbol(ToolbarSymbol::More)
                        .accessibility_label(I18N.text("ui-open-navigation-drawer"))
                        .on_click_shared(opener);
                });
            }

            if show_foundations_switch {
                let idx = usize::from(current == CupertinoDestination::Foundations);
                stack = stack.bottom_accessory(move || {
                    picker(
                        idx,
                        vec![
                            CupertinoDestination::LiquidGlass.title(),
                            CupertinoDestination::Foundations.title(),
                        ],
                    )
                    .style(PickerStyle::FloatingCapsule)
                    .accessibility_label(I18N.text("ui-cupertino-tab-foundations"))
                    .on_select(move |index| {
                        env.open_destination(if index == 1 {
                            CupertinoDestination::Foundations
                        } else {
                            CupertinoDestination::LiquidGlass
                        });
                    })
                    .modifier(Modifier::new().fill_max_width().height(Dp(36.0)));
                });
            }
            drop(stack);

            boxed()
                .modifier(Modifier::new().fill_max_width().weight(1.0))
                .children(move || {
                    key(current, move || match current {
                        CupertinoDestination::Gallery => {
                            gallery_screen(env, theme);
                        }
                        CupertinoDestination::LiquidGlass => {
                            liquid_glass_page(env, theme);
                        }
                        CupertinoDestination::Foundations => {
                            foundations_page(env, theme);
                        }
                        CupertinoDestination::Buttons => {
                            buttons_page(env, theme);
                        }
                        CupertinoDestination::Menus => {
                            menus_page(env, theme);
                        }
                        CupertinoDestination::Toggles => {
                            toggles_page(env, theme);
                        }
                        CupertinoDestination::Pickers => {
                            pickers_page(env, theme);
                        }
                        CupertinoDestination::SlidersAndSteppers => {
                            sliders_and_steppers_page(env, theme);
                        }
                        CupertinoDestination::TextFieldsAndSearch => {
                            text_fields_and_search_page(env, theme);
                        }
                        CupertinoDestination::DateAndColorPickers => {
                            date_and_color_pickers_page(env, theme);
                        }
                        CupertinoDestination::ProgressAndGauges => {
                            progress_and_gauges_page(env, theme);
                        }
                        CupertinoDestination::ContentUnavailable => {
                            content_unavailable_page(env, theme);
                        }
                        CupertinoDestination::ListsAndForms => {
                            lists_and_forms_page(env, theme);
                        }
                        CupertinoDestination::TablesAndGrids => {
                            tables_and_grids_page(env, theme);
                        }
                        CupertinoDestination::NavigationAndToolbars => {
                            navigation_and_toolbars_page(env, theme);
                        }
                        CupertinoDestination::Presentations => {
                            presentations_page(env, theme);
                        }
                    });
                });
        });
}
