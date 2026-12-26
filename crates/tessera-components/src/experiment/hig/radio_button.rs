use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Callback, Color, Dp, FocusDirection, FocusRequester, FocusState, FocusTraversalPolicy,
    Modifier, RenderSlotWith,
    accesskit::Role,
    focus,
    layout::{Stack, layout},
    modifier::FocusModifierExt as _,
    remember, tessera,
};

use super::{
    choice::{ChoiceMark, ChoiceStyle, choice_control, choice_metrics},
    theme::ControlSize,
};

/// Space between regular radio rows.
pub(super) const RADIO_ROW_SPACING: Dp = Dp(6.0);

pub(super) fn radio_row_spacing(control_size: ControlSize) -> Dp {
    if control_size == ControlSize::Regular {
        RADIO_ROW_SPACING
    } else {
        Dp(choice_metrics(control_size).radio_row_spacing)
    }
}

#[cfg(test)]
#[path = "radio_button_tests.rs"]
mod tests;

/// Enables group navigation for choices inside [`radio_group`].
#[derive(Clone, Copy, PartialEq)]
pub(super) struct RadioGroupScope(());

/// The single-Tab-stop container behind the radio group style of [`picker`](super::picker::picker).
#[tessera]
pub(super) fn radio_group(
    child: Option<RenderSlotWith<RadioGroupScope>>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let modifier = modifier
        .unwrap_or_default()
        .focus_group(None)
        .focus_traversal_policy(
            FocusTraversalPolicy::linear()
                .wrap(true)
                .single_tab_stop(true),
        )
        .semantics(SemanticsArgs {
            role: Some(Role::RadioGroup),
            label: accessibility_label,
            description: accessibility_description,
            ..Default::default()
        });
    layout(Stack).modifier(modifier).child(move || {
        if let Some(child) = child {
            child.render(RadioGroupScope(()));
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
struct Action {
    enabled: bool,
    callback: Callback,
}

/// One choice of the radio group style of [`picker`](super::picker::picker).
#[tessera]
pub(super) fn radio_button(
    selected: bool,
    on_select: Option<Callback>,
    #[prop(into)] label: Option<String>,
    group: Option<RadioGroupScope>,
    control_size: Option<ControlSize>,
    tint: Option<Color>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    focus_requester: Option<FocusRequester>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let enabled = enabled.unwrap_or(true);
    let metrics = choice_metrics(control_size.unwrap_or_default());
    let callback = match on_select {
        Some(callback) => callback,
        None => Callback::noop(),
    };
    let next = Action { enabled, callback };
    let action = remember(|| next);
    if action.get() != next {
        action.set(next);
    }
    let activate = Callback::new(move || {
        let action = action.get();
        if action.enabled {
            action.callback.call();
        }
    });
    let requester = if let Some(requester) = focus_requester {
        requester
    } else {
        remember(FocusRequester::new).get()
    };
    let mut focus_modifier = Modifier::new();
    if enabled && group.is_some() {
        focus_modifier = focus_modifier
            .preferred_tab_stop(selected)
            .on_focus_changed(move |state: FocusState| {
                if state.is_focused()
                    && matches!(
                        focus::focus_change_direction(),
                        Some(
                            FocusDirection::Left
                                | FocusDirection::Right
                                | FocusDirection::Up
                                | FocusDirection::Down
                        )
                    )
                {
                    activate.call();
                }
            });
    }
    choice_control(
        ChoiceStyle {
            role: Role::RadioButton,
            mark: selected.then_some(ChoiceMark::Dot),
            glyph_size: Dp(metrics.glyph_size),
            corner_radius: Dp(metrics.glyph_size * 0.5),
            stroke_width: metrics.stroke_width,
            dot_width: metrics.dot_width,
            label_gap: Dp(metrics.label_gap),
            font_size: Dp(metrics.font_size),
            label_line_height: Dp(metrics.radio_line_height),
        },
        activate,
        label.unwrap_or_default(),
        enabled,
        window_active.unwrap_or(true),
        modifier.unwrap_or_default(),
        requester,
    )
    .tint_optional(tint)
    .focus_modifier(focus_modifier)
    .accessibility_label_optional(accessibility_label)
    .description_optional(accessibility_description);
}
