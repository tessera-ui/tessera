use tessera_ui::{
    Callback, CallbackWith, Color, Dp, FocusRequester, Modifier, RenderSlot, accesskit::Role,
    remember, tessera,
};

use super::{
    choice::{ChoiceMark, ChoiceStyle, choice_control, choice_metrics},
    theme::ControlSize,
};

#[cfg(test)]
#[path = "checkbox_tests.rs"]
mod tests;

#[derive(Clone, Copy, PartialEq)]
struct Action {
    value: bool,
    mixed: bool,
    enabled: bool,
    callback: CallbackWith<bool>,
}

/// The checkbox style of [`toggle`](super::toggle::toggle). Activating a mixed checkbox turns it
/// on.
#[tessera]
pub(super) fn checkbox(
    value: bool,
    mixed: Option<bool>,
    on_value_change: Option<CallbackWith<bool>>,
    #[prop(into)] label: Option<String>,
    icon: Option<RenderSlot>,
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
    let mixed = mixed.unwrap_or(false);
    let metrics = choice_metrics(control_size.unwrap_or_default());
    let callback = match on_value_change {
        Some(callback) => callback,
        None => CallbackWith::default_value(),
    };
    let next = Action {
        value,
        mixed,
        enabled,
        callback,
    };
    let action = remember(|| next);
    if action.get() != next {
        action.set(next);
    }
    let activate = Callback::new(move || {
        let action = action.get();
        if action.enabled {
            action.callback.call(action.mixed || !action.value);
        }
    });
    let requester = if let Some(requester) = focus_requester {
        requester
    } else {
        remember(FocusRequester::new).get()
    };
    choice_control(
        ChoiceStyle {
            role: Role::CheckBox,
            mark: if mixed {
                Some(ChoiceMark::Dash)
            } else {
                value.then_some(ChoiceMark::Check)
            },
            glyph_size: Dp(metrics.glyph_size),
            corner_radius: Dp(metrics.checkbox_radius),
            stroke_width: metrics.stroke_width,
            dot_width: metrics.dot_width,
            label_gap: Dp(metrics.label_gap),
            font_size: Dp(metrics.font_size),
            label_line_height: Dp(metrics.checkbox_line_height),
        },
        activate,
        label.unwrap_or_default(),
        enabled,
        window_active.unwrap_or(true),
        modifier.unwrap_or_default(),
        requester,
    )
    .tint_optional(tint)
    .icon_optional(icon)
    .accessibility_label_optional(accessibility_label)
    .description_optional(accessibility_description);
}
