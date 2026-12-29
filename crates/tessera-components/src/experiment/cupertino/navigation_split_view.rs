//! Navigation split views with a full-bleed sidebar, optional content column, and detail.
//!
//! ## Usage
//!
//! Build mail-, notes-, or settings-style windows that browse a hierarchy beside its detail.

use std::time::Duration;

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    CallbackWith, Dp, Modifier, RenderSlot,
    accesskit::Role,
    launch,
    layout::{Stack, layout},
    remember, tessera, use_context,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    animation::animate_to,
    boxed::boxed,
    column::column,
    modifier::ModifierExt as _,
    res::I18N,
    row::row,
    spacer::spacer,
};

use super::{
    motion::Eased,
    split_view::{SplitAxis, split},
    text::text,
    theme::{Appearance, CupertinoIdiom, CupertinoTheme, TextStyle, srgb},
    toolbar::{ToolbarSymbol, toolbar_button},
};

#[cfg(test)]
#[path = "navigation_split_view_tests.rs"]
mod tests;

const COLUMN_MOTION: Duration = Duration::from_millis(240);
const COLUMN_CURVE: [f32; 4] = [0.22, 1.0, 0.36, 1.0];
const PROMINENT_SHARE: f64 = 1.0 / 3.0;
const SIDEBAR_HEADER_HEIGHT: Dp = Dp(52.0);

/// Which columns of a [`navigation_split_view`] are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavigationSplitViewVisibility {
    /// The platform default, showing all available columns.
    #[default]
    Automatic,
    /// Every column.
    All,
    /// The content and detail columns, hiding the sidebar.
    DoubleColumn,
    /// Only the detail column.
    DetailOnly,
}

/// How a [`navigation_split_view`] shares its width between the detail and leading columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavigationSplitViewStyle {
    /// The platform default, balanced columns.
    #[default]
    Automatic,
    /// The leading columns keep their widths beside the detail.
    Balanced,
    /// The detail keeps the largest share: each leading column takes at most a third of the
    /// width it divides.
    ProminentDetail,
}

/// # navigation_split_view
///
/// Shows a full-bleed sidebar, an optional content column, and a detail column side by side.
///
/// ## Usage
///
/// Browse mailboxes, folders, or settings categories in a sidebar beside their detail.
///
/// ## Parameters
///
/// - `sidebar` — the leading column, usually a sidebar [`list`](super::list::list).
/// - `sidebar_title` — optional header title displayed at the top of the sidebar column.
/// - `sidebar_leading` — optional leading accessory slot in the sidebar header.
/// - `content` — optional middle column between the sidebar and detail.
/// - `detail` — the trailing detail column.
/// - `column_visibility` — which columns are shown; defaults to all.
/// - `on_column_visibility_change` — optional callback invoked when the built-in sidebar toggle is
///   activated.
/// - `style` — how the detail shares width; defaults to [`NavigationSplitViewStyle::Automatic`].
/// - `sidebar_width`, `content_width` — initial widths; default to `220.0` dp and `260.0` dp.
/// - `modifier` — size and placement; the view fills the space its container offers.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     list::{ListStyle, list, list_row},
///     navigation_split_view::{NavigationSplitViewVisibility, navigation_split_view},
///     text::text,
/// };
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn mail_browser() {
///     let visibility = remember(NavigationSplitViewVisibility::default);
///     navigation_split_view()
///         .sidebar_title("Mailboxes")
///         .column_visibility(visibility.get())
///         .on_column_visibility_change(move |next| visibility.set(next))
///         .sidebar(|| {
///             list().style(ListStyle::Sidebar).content(|| {
///                 list_row(0).content(|| {
///                     text("Inbox");
///                 });
///             });
///         })
///         .detail(|| {
///             text("No message selected");
///         });
/// }
/// ```
#[tessera]
pub fn navigation_split_view(
    sidebar: Option<RenderSlot>,
    #[prop(into)] sidebar_title: Option<String>,
    sidebar_leading: Option<RenderSlot>,
    content: Option<RenderSlot>,
    detail: Option<RenderSlot>,
    column_visibility: Option<NavigationSplitViewVisibility>,
    on_column_visibility_change: Option<CallbackWith<NavigationSplitViewVisibility>>,
    style: Option<NavigationSplitViewStyle>,
    sidebar_width: Option<Dp>,
    content_width: Option<Dp>,
    modifier: Option<Modifier>,
) {
    let visibility = column_visibility.unwrap_or_default();
    let sidebar_extent = remember(|| sidebar_width.unwrap_or(Dp(220.0)).0);
    let content_extent = remember(|| content_width.unwrap_or(Dp(260.0)).0);
    let sidebar_hidden = matches!(
        visibility,
        NavigationSplitViewVisibility::DoubleColumn | NavigationSplitViewVisibility::DetailOnly
    );
    let content_hidden = visibility == NavigationSplitViewVisibility::DetailOnly;

    let sidebar_target = if sidebar_hidden { 0.0 } else { 1.0 };
    let sidebar_reveal =
        remember(|| Eased::with_curve(sidebar_target, COLUMN_MOTION, COLUMN_CURVE));
    launch(sidebar_hidden, animate_to(sidebar_reveal, sidebar_target));
    let sidebar_fraction = sidebar_reveal.with(Eased::value).clamp(0.0, 1.0);

    let content_target = if content_hidden { 0.0 } else { 1.0 };
    let content_reveal =
        remember(|| Eased::with_curve(content_target, COLUMN_MOTION, COLUMN_CURVE));
    launch(content_hidden, animate_to(content_reveal, content_target));
    let content_fraction = content_reveal.with(Eased::value).clamp(0.0, 1.0);

    let max_share =
        (style == Some(NavigationSplitViewStyle::ProminentDetail)).then_some(PROMINENT_SHARE);
    let has_content = content.is_some();
    let detail_slot = match detail {
        Some(slot) => slot,
        None => RenderSlot::empty(),
    };
    let sidebar_slot = match sidebar {
        Some(slot) => slot,
        None => RenderSlot::empty(),
    };

    let base_trailing = match content {
        Some(content_slot) => RenderSlot::new(move || {
            split(
                SplitAxis::Horizontal,
                content_extent,
                160.0,
                content_hidden,
                content_slot,
                detail_slot,
            )
            .reveal(content_fraction)
            .max_share_optional(max_share);
        }),
        None => detail_slot,
    };

    let trailing = match on_column_visibility_change {
        Some(on_change) if sidebar_hidden => RenderSlot::new(move || {
            boxed()
                .alignment(Alignment::TopStart)
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
                    base_trailing.render();
                    boxed()
                        .modifier(Modifier::new().padding_all(Dp(8.0)))
                        .children(move || {
                            toolbar_button()
                                .symbol(ToolbarSymbol::Sidebar)
                                .accessibility_label(I18N.text("cupertino-show-sidebar"))
                                .on_click(move || {
                                    on_change.call(NavigationSplitViewVisibility::All)
                                });
                        });
                });
        }),
        _ => base_trailing,
    };

    let collapsed_visibility = if has_content {
        NavigationSplitViewVisibility::DoubleColumn
    } else {
        NavigationSplitViewVisibility::DetailOnly
    };
    split(
        SplitAxis::Horizontal,
        sidebar_extent,
        150.0,
        sidebar_hidden,
        RenderSlot::new(move || {
            let panel = sidebar_panel(sidebar_slot, collapsed_visibility)
                .sidebar_title_optional(sidebar_title.clone());
            if let Some(leading) = sidebar_leading {
                panel.sidebar_leading_shared(leading);
            }
            if let Some(on_change) = on_column_visibility_change {
                panel.on_column_visibility_change_shared(on_change);
            }
        }),
        trailing,
    )
    .reveal(sidebar_fraction)
    .max_share_optional(max_share)
    .modifier(modifier.unwrap_or_default().semantics(SemanticsArgs {
        role: Some(Role::Group),
        ..Default::default()
    }));
}

#[tessera]
fn sidebar_panel(
    content: RenderSlot,
    collapsed_visibility: NavigationSplitViewVisibility,
    sidebar_title: Option<String>,
    sidebar_leading: Option<RenderSlot>,
    on_column_visibility_change: Option<CallbackWith<NavigationSplitViewVisibility>>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let fill = match (idiom.is_touch(), theme.appearance) {
        (true, Appearance::Light) => srgb(230, 234, 238),
        (true, Appearance::Dark) => srgb(25, 30, 33),
        (false, Appearance::Light) => srgb(0xF2, 0xF2, 0xF7),
        (false, Appearance::Dark) => srgb(0x14, 0x15, 0x18),
    };
    let has_header = sidebar_title.is_some()
        || sidebar_leading.is_some()
        || on_column_visibility_change.is_some();
    if !has_header {
        layout(Stack)
            .modifier(Modifier::new().fill_max_size().background(fill))
            .child(content);
        return;
    }
    let label_color = theme.primary_label_color(idiom);
    let touch = idiom.is_touch();
    let header_padding = if touch { Dp(16.0) } else { Dp(12.0) };
    let has_leading = sidebar_leading.is_some();
    let title_alignment = if touch && !has_leading {
        Alignment::Center
    } else {
        Alignment::CenterStart
    };
    let title_style = if touch {
        TextStyle::headline()
    } else {
        TextStyle {
            font_size: Dp(15.0),
            line_height: Dp(20.0),
            font_weight: 600,
            ..Default::default()
        }
    };
    column()
        .modifier(Modifier::new().fill_max_size().background(fill))
        .children(move || {
            let sidebar_title = sidebar_title.clone();
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .height(SIDEBAR_HEADER_HEIGHT)
                        .padding_symmetric(header_padding, Dp::ZERO),
                )
                .children(move || {
                    if let Some(leading) = sidebar_leading {
                        leading.render();
                        spacer().modifier(Modifier::new().width(Dp(8.0)));
                    } else if touch && on_column_visibility_change.is_some() {
                        spacer().modifier(Modifier::new().width(Dp(40.0)));
                    }
                    boxed()
                        .alignment(title_alignment)
                        .modifier(Modifier::new().weight(1.0).fill_max_height())
                        .children(move || {
                            if let Some(title) = sidebar_title.clone() {
                                text(title)
                                    .single_line(true)
                                    .style(title_style)
                                    .color(label_color)
                                    .modifier(Modifier::new().semantics(SemanticsArgs {
                                        role: Some(Role::Heading),
                                        ..Default::default()
                                    }));
                            }
                        });
                    if let Some(on_change) = on_column_visibility_change {
                        toolbar_button()
                            .symbol(ToolbarSymbol::Sidebar)
                            .accessibility_label(I18N.text("cupertino-hide-sidebar"))
                            .on_click(move || on_change.call(collapsed_visibility));
                    }
                });
            boxed()
                .modifier(Modifier::new().weight(1.0).fill_max_width())
                .children_shared(content);
        });
}
