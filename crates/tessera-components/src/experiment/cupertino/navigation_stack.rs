//! Navigation stacks that title the current page and go back to earlier ones.
//!
//! ## Usage
//!
//! Drill into settings, articles, or details and return along the same path with inline or large
//! titles.

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Callback, Color, Dp, KeyboardInput, KeyboardInputModifierNode, Modifier, RenderSlot,
    accesskit::Role,
    launch,
    layout::{Stack, layout},
    modifier::ModifierCapabilityExt as _,
    remember, tessera, use_context,
    winit::{event::ElementState, keyboard::Key},
};

use crate::{
    animation::{Animatable, SpringMotion, animate_to},
    boxed::boxed,
    column::column,
    res::I18N,
};

use super::{
    text::text,
    theme::{CupertinoIdiom, CupertinoTheme, TextStyle},
    toolbar::{ToolbarStyle, ToolbarSymbol, toolbar, toolbar_button},
};

#[cfg(test)]
#[path = "navigation_stack_tests.rs"]
mod tests;

/// How a [`navigation_stack`] displays the current page title.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavigationTitleDisplayMode {
    /// Uses [`Self::Large`] at the root of a touch navigation stack and [`Self::Inline`] elsewhere.
    #[default]
    Automatic,
    /// Displays a compact title inline inside the top toolbar.
    Inline,
    /// Displays an emphasized large title header below a floating top toolbar.
    Large,
}

struct BackShortcut(Callback);

impl KeyboardInputModifierNode for BackShortcut {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        if !input.key_modifiers.super_key() {
            return;
        }
        let mut back = false;
        input.keyboard_events.retain(|event| {
            if event.logical_key == Key::Character("[".into()) {
                back |= event.state == ElementState::Pressed;
                return false;
            }
            true
        });
        if back {
            self.0.call();
        }
    }
}

/// # navigation_stack
///
/// Titles the current page of a stack of pages and offers a back button to the previous one.
///
/// ## Usage
///
/// Drive a window or touch navigation header from a router's history while people drill into
/// details.
///
/// ## Parameters
///
/// - `root_title` — title of the first page.
/// - `path` — titles of the pages pushed on top of the first, in order; the last is current.
/// - `on_back` — requests returning to the previous page; called by the back button and by
///   Command-[ while focus is in `content`.
/// - `leading` — toolbar items shown on the first page in place of the back button.
/// - `actions` — trailing toolbar items.
/// - `search` — optional search bar rendered below the header (or inside a standalone inline
///   toolbar).
/// - `bottom_accessory` — optional accessory slot rendered below the header/search area.
/// - `title_display_mode` — inline or large title header; defaults to
///   [`NavigationTitleDisplayMode::Automatic`].
/// - `toolbar_style` — optional [`ToolbarStyle`] override for the top bar.
/// - `back_label` — spoken name of the back button; defaults to `"Back"`.
/// - `window_chrome` — reserves room for system window controls; defaults to `false`.
/// - `content` — the current page below the header; omit it to place the header alone.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     navigation_stack::{NavigationTitleDisplayMode, navigation_stack},
///     text::text,
/// };
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn settings_stack() {
///     let path = remember(Vec::<String>::new);
///     navigation_stack("Settings")
///         .title_display_mode(NavigationTitleDisplayMode::Automatic)
///         .path(path.get())
///         .on_back(move || {
///             path.with_mut(|stack| {
///                 stack.pop();
///             });
///         })
///         .content(move || {
///             text(
///                 path.get()
///                     .last()
///                     .cloned()
///                     .unwrap_or_else(|| "General".into()),
///             );
///         });
/// }
/// ```
#[tessera]
pub fn navigation_stack(
    #[prop(into)] root_title: String,
    path: Option<Vec<String>>,
    on_back: Option<Callback>,
    leading: Option<RenderSlot>,
    actions: Option<RenderSlot>,
    search: Option<RenderSlot>,
    bottom_accessory: Option<RenderSlot>,
    title_display_mode: Option<NavigationTitleDisplayMode>,
    toolbar_style: Option<ToolbarStyle>,
    #[prop(into)] back_label: Option<String>,
    window_chrome: Option<bool>,
    content: Option<RenderSlot>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };

    let path = path.unwrap_or_default();
    let depth = path.len();
    let last_depth = remember(|| depth);
    let slide_offset = remember(|| SpringMotion::new(Animatable::spring(0.0, 30.0, 1.0)));
    if depth != last_depth.get() {
        let start = if depth > last_depth.get() {
            28.0
        } else {
            -28.0
        };
        last_depth.set(depth);
        slide_offset.set(SpringMotion::new(Animatable::spring(start, 30.0, 1.0)));
    }
    launch(depth, animate_to(slide_offset, 0.0));
    let offset = slide_offset.with(SpringMotion::value);
    let transition_offset = if offset.abs() > 0.05 { offset } else { 0.0 };
    let can_go_back = depth > 0;
    let title = path.last().cloned().unwrap_or(root_title);
    let back = on_back.unwrap_or_else(Callback::noop);
    let back_label = back_label.unwrap_or_else(|| I18N.text("cupertino-back"));

    let is_large = match title_display_mode.unwrap_or_default() {
        NavigationTitleDisplayMode::Automatic => idiom.is_touch() && !can_go_back,
        NavigationTitleDisplayMode::Inline => false,
        NavigationTitleDisplayMode::Large => true,
    };
    let resolved_toolbar_style = toolbar_style.unwrap_or(if is_large {
        ToolbarStyle::Floating
    } else {
        ToolbarStyle::Automatic
    });

    let shortcut = Callback::new(move || {
        if can_go_back {
            back.call();
        }
    });

    let inline_toolbar_search = if !is_large && content.is_none() && bottom_accessory.is_none() {
        search
    } else {
        None
    };
    let header_search = if inline_toolbar_search.is_some() {
        None
    } else {
        search
    };

    let bar_title = (!is_large).then(|| title.clone());
    let chrome = window_chrome.unwrap_or(false);
    let bar = RenderSlot::new(move || {
        let bar = toolbar()
            .title_optional(bar_title.clone())
            .style(resolved_toolbar_style)
            .window_chrome(chrome);
        if can_go_back {
            let back_label = back_label.clone();
            bar.navigation(move || {
                toolbar_button()
                    .symbol(ToolbarSymbol::Back)
                    .accessibility_label(back_label.clone())
                    .on_click_shared(back);
            });
        } else if let Some(leading) = leading {
            bar.navigation_shared(leading);
        }
        if let Some(actions) = actions {
            bar.actions_shared(actions);
        }
        if let Some(search_slot) = inline_toolbar_search {
            bar.search_shared(search_slot);
        }
    });

    if !is_large && header_search.is_none() && bottom_accessory.is_none() && content.is_none() {
        bar.render();
        return;
    }

    let heading_color = theme.primary_label_color(idiom);
    column()
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            bar.render();
            if is_large {
                large_title_header(title.clone(), heading_color, transition_offset);
            }
            if let Some(search_slot) = header_search {
                header_slot(search_slot, Dp(6.0));
            }
            if let Some(accessory_slot) = bottom_accessory {
                header_slot(accessory_slot, Dp(4.0));
            }
            if let Some(content_slot) = content {
                stack_page(shortcut, transition_offset, content_slot);
            }
        });
}

#[tessera]
fn large_title_header(title: String, color: Color, transition_offset: f32) {
    let mut modifier = Modifier::new()
        .fill_max_width()
        .padding_symmetric(Dp(18.0), Dp(4.0));
    if transition_offset != 0.0 {
        let alpha = (1.0 - transition_offset.abs() / 44.0).clamp(0.35, 1.0);
        modifier = modifier
            .offset(Dp(f64::from(transition_offset * 0.5)), Dp::ZERO)
            .alpha(alpha);
    }
    boxed().modifier(modifier).children(move || {
        text(title.clone())
            .single_line(true)
            .style(TextStyle {
                font_size: Dp(30.0),
                line_height: Dp(36.0),
                font_weight: 700,
                letter_spacing: Dp(-0.4),
                ..TextStyle::large_title_emphasized()
            })
            .color(color)
            .modifier(Modifier::new().semantics(SemanticsArgs {
                role: Some(Role::Heading),
                ..Default::default()
            }));
    });
}

#[tessera]
fn header_slot(slot: RenderSlot, vertical_padding: Dp) {
    boxed()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .padding_symmetric(Dp(16.0), vertical_padding),
        )
        .children_shared(slot);
}

#[tessera]
fn stack_page(shortcut: Callback, transition_offset: f32, content: RenderSlot) {
    let mut modifier = Modifier::new().push_keyboard_input(BackShortcut(shortcut));
    if transition_offset != 0.0 {
        let alpha = (1.0 - transition_offset.abs() / 44.0).clamp(0.35, 1.0);
        modifier = modifier
            .offset(Dp(f64::from(transition_offset)), Dp::ZERO)
            .alpha(alpha);
    }
    layout(Stack).modifier(modifier).child(content);
}
