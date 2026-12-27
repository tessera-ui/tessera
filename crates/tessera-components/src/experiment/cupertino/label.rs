//! Labels that pair a title with an icon.
//!
//! ## Usage
//!
//! Name a command, setting, or list row with text and a symbol.

use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, Color, Dp, Modifier, RenderSlot,
    SemanticsModifierNode, accesskit::Role, modifier::ModifierCapabilityExt as _, provide_context,
    tessera,
};

use crate::{alignment::CrossAxisAlignment, row::row, spacer::spacer};

use super::{text::text, theme::ContentColor};

#[cfg(test)]
#[path = "label_tests.rs"]
mod tests;

/// The appearance of a [`label`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LabelStyle {
    /// The platform default, the icon followed by the title.
    #[default]
    Automatic,
    /// The icon followed by the title.
    TitleAndIcon,
    /// The icon alone; the title remains the accessible name.
    IconOnly,
    /// The title alone.
    TitleOnly,
}

struct LabelSemantics {
    label: String,
}

impl SemanticsModifierNode for LabelSemantics {
    fn apply(
        &self,
        accessibility: &mut AccessibilityNode,
        _: &mut Option<AccessibilityActionHandler>,
    ) {
        if accessibility.role.is_none() {
            accessibility.role = Some(Role::Label);
        }
        if accessibility.label.is_none() {
            accessibility.label = Some(self.label.clone());
        }
        accessibility.hide_descendants = true;
    }
}

/// # label
///
/// Shows a title with an icon, or either one alone.
///
/// ## Usage
///
/// Name commands in toolbars and menus, or rows in lists and settings, with a symbol while
/// inheriting foreground [`ContentColor`] from enclosing controls.
///
/// ## Parameters
///
/// - `title` — visible text and accessible name.
/// - `icon` — optional symbol shown before the title.
/// - `style` — which parts to show; defaults to [`LabelStyle::Automatic`].
/// - `color` — optional foreground override; otherwise inherits [`ContentColor`] or the theme's
///   label color.
/// - `modifier` — layout and additional semantics.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{label::label, text::text};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn favorite_item() {
///     label("Favorites").icon(|| {
///         text("★");
///     });
/// }
/// ```
#[tessera]
pub fn label(
    #[prop(into)] title: String,
    icon: Option<RenderSlot>,
    style: Option<LabelStyle>,
    color: Option<Color>,
    modifier: Option<Modifier>,
) {
    let style = style.unwrap_or_default();
    let show_icon = style != LabelStyle::TitleOnly && icon.is_some();
    let show_title = style != LabelStyle::IconOnly || icon.is_none();
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(modifier.unwrap_or_default().push_semantics(LabelSemantics {
            label: title.clone(),
        }))
        .children(move || {
            if let Some(color) = color {
                provide_context(ContentColor(color), move || {
                    if show_icon && let Some(icon) = icon {
                        icon.render();
                    }
                    if show_icon && show_title {
                        spacer().modifier(Modifier::new().width(Dp(6.0)));
                    }
                    if show_title {
                        text(title.clone()).color(color).single_line(true);
                    }
                });
            } else {
                if show_icon && let Some(icon) = icon {
                    icon.render();
                }
                if show_icon && show_title {
                    spacer().modifier(Modifier::new().width(Dp(6.0)));
                }
                if show_title {
                    text(title.clone()).single_line(true);
                }
            }
        });
}
