//! Search fields with capsule tokens, completion suggestions, and scopes.
//!
//! ## Usage
//!
//! Search a mailbox or library, suggest completions, and narrow results by scope.

use std::time::Duration;

use tessera_foundation::modifier::{
    ClickableArgs, InteractionState, ModifierExt as _, SemanticsArgs,
};
use tessera_ui::{
    AxisConstraint, Callback, CallbackWith, ComputedData, Constraint, Dp, FloatRect, LayoutPolicy,
    LayoutResult, MeasurementError, Modifier, Px, PxPosition, RenderSlot,
    accesskit::Role,
    launch,
    layout::{MeasureScope, layout},
    provide_context, remember, tessera, use_context,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    animation::animate_to,
    boxed::boxed,
    column::column,
    modifier::ModifierExt as _,
    res::I18N,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};

use super::{
    menu::{MenuContext, menu_item},
    motion::Eased,
    picker::{PickerStyle, picker},
    presentation::{PopupPlacement, SurfaceStyle, present_surface},
    text::text,
    text_field::{TextFieldController, search_field},
    theme::{AccentColor, CupertinoIdiom, CupertinoTheme, TextStyle},
};

#[cfg(test)]
#[path = "searchable_tests.rs"]
mod tests;

const MIN_SUGGESTION_WIDTH: Dp = Dp(220.0);
const TOKEN_HEIGHT: Dp = Dp(26.0);
const TOKEN_HORIZONTAL_PADDING: Dp = Dp(10.0);
const TOKEN_VERTICAL_PADDING: Dp = Dp(5.0);
const TOKEN_GAP: Dp = Dp(8.0);

#[derive(Clone, Copy, PartialEq)]
struct SuggestionColumn;

impl LayoutPolicy for SuggestionColumn {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let mut width = Px::from(MIN_SUGGESTION_WIDTH);
        for child in &children {
            width = width.max(child.probe_intrinsic(scope, &Constraint::NONE)?.width);
        }
        width = parent.width.clamp(width);
        let mut y = Px::ZERO;
        let mut placed = Vec::with_capacity(children.len());
        for child in &children {
            let size = child
                .measure(
                    scope,
                    &Constraint::new(
                        AxisConstraint::exact(width),
                        AxisConstraint::new(Px::ZERO, None),
                    ),
                )?
                .size();
            placed.push((*child, y));
            y += size.height;
        }
        let mut result = LayoutResult::new(ComputedData {
            width,
            height: parent.height.clamp(y),
        });
        for (child, top) in placed {
            result.place_child(child, PxPosition::new(Px::ZERO, top));
        }
        Ok(result)
    }
}

#[tessera]
fn suggestion_column(children: RenderSlot) {
    layout(SuggestionColumn).child(children);
}

/// # searchable
///
/// Shows a search field with optional capsule tokens, completion suggestions, and search scopes.
///
/// ## Usage
///
/// Search a list or library, suggest completions while typing, and narrow results by scope.
///
/// ## Parameters
///
/// - `text`, `on_change` — the query and requested changes.
/// - `prompt` — hint shown while the field is empty; defaults to `"Search"`.
/// - `tokens`, `on_tokens_change` — search tokens shown before the query; clicking a token
///   requests its removal.
/// - `suggestions`, `on_suggestion` — completions shown in an anchored popup below the search bar
///   while typing; choosing one requests it as the query unless `on_suggestion` handles it.
/// - `scopes`, `scope`, `on_scope_change` — scope titles shown below the field while searching,
///   the selected scope, and requested changes.
/// - `on_submit` — called when the user submits with Enter.
/// - `modifier` — size and placement.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::searchable::searchable;
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn document_search() {
///     let query = remember(String::new);
///     searchable(query.get())
///         .suggestions(vec!["Invoices".into(), "Receipts".into()])
///         .scopes(vec!["All".into(), "Unread".into()])
///         .on_change(move |text| query.set(text));
/// }
/// ```
#[tessera]
pub fn searchable(
    #[prop(into)] text: String,
    on_change: Option<CallbackWith<String>>,
    #[prop(into)] prompt: Option<String>,
    tokens: Option<Vec<String>>,
    on_tokens_change: Option<CallbackWith<Vec<String>>>,
    suggestions: Option<Vec<String>>,
    on_suggestion: Option<CallbackWith<usize>>,
    scopes: Option<Vec<String>>,
    scope: Option<usize>,
    on_scope_change: Option<CallbackWith<usize>>,
    on_submit: Option<Callback>,
    modifier: Option<Modifier>,
) {
    let is_touch = use_context::<CupertinoIdiom>().is_some_and(|idiom| idiom.get().is_touch());
    let controller = remember(|| {
        if is_touch {
            TextFieldController::new(Dp(17.0), Some(Dp(22.0)))
        } else {
            TextFieldController::new(Dp(13.0), Some(Dp(16.0)))
        }
    });
    if controller.with(|editor| editor.text() != text) {
        controller.with_mut(|editor| editor.set_text(&text));
    }
    let focused = controller.with(|editor| editor.focus_handler().is_focused());
    // Dismissing hides the suggestions until the query changes.
    let dismissed = remember(|| None::<String>);
    let tokens = tokens.unwrap_or_default();
    let suggestions = suggestions.unwrap_or_default();
    let scopes = scopes.unwrap_or_default();
    let showing_suggestions = focused
        && !text.is_empty()
        && !suggestions.is_empty()
        && dismissed.get().as_deref() != Some(text.as_str());
    let change = CallbackWith::new(move |value: String| {
        if let Some(on_change) = on_change {
            on_change.call(value);
        }
    });
    let dismiss = {
        let text = text.clone();
        Callback::new(move || dismissed.set(Some(text.clone())))
    };
    let choose = {
        let suggestions = suggestions.clone();
        CallbackWith::new(move |index: usize| match on_suggestion {
            Some(on_suggestion) => on_suggestion.call(index),
            None => {
                if let Some(suggestion) = suggestions.get(index) {
                    dismissed.set(Some(suggestion.clone()));
                    change.call(suggestion.clone());
                }
            }
        })
    };
    let shown = suggestions.clone();
    let suggestions_slot = RenderSlot::new(move || suggestion_list(shown.clone(), choose, dismiss));
    let searching = focused || !text.is_empty();
    column()
        .modifier(modifier.unwrap_or_default().semantics(SemanticsArgs {
            role: Some(Role::Search),
            ..Default::default()
        }))
        .children(move || {
            let tokens = tokens.clone();
            let prompt = prompt.clone();
            boxed()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    let tokens = tokens.clone();
                    let prompt = prompt.clone();
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            for (index, token) in tokens.iter().cloned().enumerate() {
                                let remaining: Vec<String> = tokens
                                    .iter()
                                    .enumerate()
                                    .filter(|(other, _)| *other != index)
                                    .map(|(_, item)| item.clone())
                                    .collect();
                                let chip = search_token(token);
                                if let Some(on_tokens_change) = on_tokens_change {
                                    chip.on_remove(move || {
                                        on_tokens_change.call(remaining.clone())
                                    });
                                }
                                spacer().modifier(Modifier::new().width(TOKEN_GAP));
                            }
                            search_field()
                                .controller(controller)
                                .placeholder_optional(prompt.clone())
                                .on_submit_optional(on_submit)
                                .on_change(move |value: String| {
                                    change.call(value.clone());
                                    value
                                })
                                .modifier(Modifier::new().weight(1.0));
                        });
                    present_surface(
                        showing_suggestions,
                        FloatRect::ZERO,
                        SurfaceStyle {
                            placement: PopupPlacement::Below,
                            modal: false,
                            radius: Dp(12.0),
                            padding: Dp(5.0),
                            focus: false,
                        },
                        suggestions_slot,
                        dismiss,
                    );
                });
            let show_scopes = searching && !scopes.is_empty();
            let scope_reveal = remember(|| {
                Eased::with_curve(
                    if show_scopes { 1.0 } else { 0.0 },
                    Duration::from_millis(180),
                    [0.22, 1.0, 0.36, 1.0],
                )
            });
            launch(
                show_scopes,
                animate_to(scope_reveal, if show_scopes { 1.0 } else { 0.0 }),
            );
            let scope_fraction = scope_reveal.with(Eased::value);
            if scope_fraction > 0.0 && !scopes.is_empty() {
                let scope_modifier = if scope_fraction < 1.0 {
                    Modifier::new().alpha(scope_fraction)
                } else {
                    Modifier::new()
                };
                spacer().modifier(Modifier::new().height(Dp(8.0 * f64::from(scope_fraction))));
                let bar = picker(scope.unwrap_or(0), scopes.clone())
                    .style(PickerStyle::Segmented)
                    .accessibility_label(I18N.text("cupertino-search-scope"))
                    .modifier(scope_modifier);
                if let Some(on_scope_change) = on_scope_change {
                    bar.on_select_shared(on_scope_change);
                }
            }
        });
}

#[tessera]
fn suggestion_list(suggestions: Vec<String>, choose: CallbackWith<usize>, dismiss: Callback) {
    let items = RenderSlot::new(move || {
        for (index, suggestion) in suggestions.iter().cloned().enumerate() {
            menu_item(suggestion).on_click(move || choose.call(index));
        }
    });
    provide_context(
        MenuContext {
            dismiss,
            steals_focus: true,
        },
        move || {
            suggestion_column(items);
        },
    );
}

/// A capsule token in a search bar; clicking it requests its removal.
#[tessera]
fn search_token(title: String, on_remove: Option<Callback>) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let tint = match use_context::<AccentColor>() {
        Some(accent) => accent.get().0,
        None => theme.tint_color(),
    };
    let enabled = on_remove.is_some();
    let click = match on_remove {
        Some(callback) => callback,
        None => Callback::noop(),
    };
    let interaction = remember(InteractionState::new);
    let pressed = enabled && interaction.with(InteractionState::is_pressed);
    let press_motion =
        remember(|| Eased::new(if pressed { 1.0 } else { 0.0 }, Duration::from_millis(110)));
    if pressed && press_motion.with(Eased::value) != 1.0 {
        press_motion.with_mut(|motion| motion.snap(1.0));
    } else if !enabled && press_motion.with(Eased::value) != 0.0 {
        press_motion.with_mut(|motion| motion.snap(0.0));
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
    boxed()
        .alignment(Alignment::Center)
        .modifier(
            Modifier::new()
                .height(TOKEN_HEIGHT)
                .background_with_shape(tint.with_alpha(0.14 + 0.12 * press_t), Shape::CAPSULE)
                .padding_symmetric(TOKEN_HORIZONTAL_PADDING, TOKEN_VERTICAL_PADDING)
                .clickable(ClickableArgs {
                    on_click: click,
                    enabled,
                    role: Some(Role::Button),
                    label: Some(title.clone()),
                    description: Some("Remove token".into()),
                    interaction_state: Some(interaction),
                    ..Default::default()
                }),
        )
        .children(move || {
            text(title.clone())
                .style(TextStyle::caption1().with_weight(500))
                .color(tint)
                .single_line(true)
                .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }));
        });
}
