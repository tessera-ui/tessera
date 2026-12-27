//! Toggles for settings that are on or off, as checkboxes, switches, or buttons.
//!
//! ## Usage
//!
//! Turn options and settings on or off, or show a partially applied group setting.

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    AxisConstraint, CallbackWith, Color, ComputedData, Constraint, Dp, FocusRequester,
    LayoutPolicy, LayoutResult, MeasurementError, Modifier, Px, PxPosition, RenderSlot,
    layout::{MeasureScope, layout},
    provide_context, tessera, use_context,
};

use crate::{alignment::CrossAxisAlignment, row::row, spacer::spacer};

use super::{
    button::push_button,
    checkbox::checkbox,
    switch::switch,
    text::text,
    theme::{AccentColor, ContentColor, ControlSize, CupertinoIdiom, CupertinoTheme, TextStyle},
};

#[cfg(test)]
#[path = "toggle_tests.rs"]
mod tests;

/// Places the leading label/icon on the start edge and the switch control flush on the end edge,
/// preserving natural `leading + 8dp + switch` width when unconstrained.
#[derive(Clone, Copy, PartialEq)]
struct SwitchRowLayout;

impl LayoutPolicy for SwitchRowLayout {
    fn measure_eq(&self, _: &Self) -> bool {
        true
    }

    fn placement_eq(&self, _: &Self) -> bool {
        true
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let [leading, control] = children.as_slice() else {
            return Ok(LayoutResult::new(ComputedData::min_from_constraint(
                &parent,
            )));
        };
        let gap = Px::from(Dp(8.0));
        let control_size = control
            .measure(
                scope,
                &Constraint::new(parent.width.without_min(), parent.height.without_min()),
            )?
            .size();
        let leading_max = parent
            .width
            .resolve_max()
            .map(|max| (max - control_size.width - gap).max(Px::ZERO));
        let leading_size = leading
            .measure(
                scope,
                &Constraint::new(
                    AxisConstraint::new(Px::ZERO, leading_max),
                    parent.height.without_min(),
                ),
            )?
            .size();
        let natural_width = leading_size.width + gap + control_size.width;
        let natural_height = leading_size.height.max(control_size.height);
        let width = parent.width.clamp(natural_width);
        let height = parent.height.clamp(natural_height);
        let mut result = LayoutResult::new(ComputedData { width, height });
        result.place_child(
            *leading,
            PxPosition::new(Px::ZERO, Px((height - leading_size.height).0 / 2)),
        );
        result.place_child(
            *control,
            PxPosition::new(
                (width - control_size.width).max(Px::ZERO),
                Px((height - control_size.height).0 / 2),
            ),
        );
        Ok(result)
    }
}

/// The appearance of a [`toggle`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToggleStyle {
    /// Uses a switch on touch idioms and a checkbox on desktop idioms.
    #[default]
    Automatic,
    /// A square box with a checkmark, followed by the label.
    Checkbox,
    /// The label followed by a sliding switch.
    Switch,
    /// A push button that stays highlighted while on.
    Button,
}

/// Switches a setting on or off as a checkbox, switch, or button.
///
/// [`ToggleStyle::Automatic`] resolves to [`ToggleStyle::Switch`] when the enclosing
/// [`CupertinoIdiom`] is touch and [`ToggleStyle::Checkbox`] on desktop. When a switch toggle receives
/// extra horizontal space (such as inside a settings card or `.fill_max_width()`), its label and
/// optional leading `icon` stay leading-aligned while the switch aligns flush to the trailing
/// edge.
///
/// # Examples
///
/// ```
/// use tessera_components::experiment::cupertino::toggle::{ToggleStyle, toggle};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn notification_settings() {
///     let notifications = remember(|| true);
///     toggle(notifications.get())
///         .label("Notifications")
///         .on_value_change(move |on| notifications.set(on));
///     toggle(notifications.get())
///         .label("Show previews")
///         .style(ToggleStyle::Switch)
///         .enabled(notifications.get());
/// }
/// ```
#[tessera]
pub fn toggle(
    is_on: bool,
    on_value_change: Option<CallbackWith<bool>>,
    #[prop(into)] label: Option<String>,
    icon: Option<RenderSlot>,
    style: Option<ToggleStyle>,
    control_size: Option<ControlSize>,
    tint: Option<Color>,
    mixed: Option<bool>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    focus_requester: Option<FocusRequester>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let mixed = mixed.unwrap_or(false);
    let label = label.unwrap_or_default();
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(inherited) => inherited.get(),
        None => CupertinoIdiom::default(),
    };
    let resolved_style = match style.unwrap_or_default() {
        ToggleStyle::Automatic => {
            if idiom.is_touch() {
                ToggleStyle::Switch
            } else {
                ToggleStyle::Checkbox
            }
        }
        explicit => explicit,
    };
    match resolved_style {
        ToggleStyle::Automatic | ToggleStyle::Checkbox => {
            checkbox(is_on)
                .mixed(mixed)
                .on_value_change_optional(on_value_change)
                .label(label)
                .icon_optional(icon)
                .control_size_optional(control_size)
                .tint_optional(tint)
                .enabled_optional(enabled)
                .window_active_optional(window_active)
                .modifier_optional(modifier)
                .focus_requester_optional(focus_requester)
                .accessibility_label_optional(accessibility_label)
                .accessibility_description_optional(accessibility_description);
        }
        ToggleStyle::Switch => {
            let spoken = match accessibility_label {
                Some(spoken) => Some(spoken),
                None if !label.is_empty() => Some(label.clone()),
                None => None,
            };
            if label.is_empty() && icon.is_none() {
                switch(is_on)
                    .mixed(mixed)
                    .on_value_change_optional(on_value_change)
                    .control_size_optional(control_size)
                    .tint_optional(tint)
                    .enabled_optional(enabled)
                    .window_active_optional(window_active)
                    .modifier_optional(modifier)
                    .focus_requester_optional(focus_requester)
                    .accessibility_label_optional(spoken)
                    .accessibility_description_optional(accessibility_description);
            } else {
                let enabled_val = enabled.unwrap_or(true);
                layout(SwitchRowLayout)
                    .modifier(modifier.unwrap_or_default())
                    .child(move || {
                        if let Some(icon) = icon {
                            switch_leading(label.clone(), icon, enabled_val)
                                .control_size_optional(control_size);
                        } else {
                            switch_label(label.clone(), enabled_val)
                                .control_size_optional(control_size);
                        }
                        switch(is_on)
                            .mixed(mixed)
                            .on_value_change_optional(on_value_change)
                            .control_size_optional(control_size)
                            .tint_optional(tint)
                            .enabled_optional(enabled)
                            .window_active_optional(window_active)
                            .focus_requester_optional(focus_requester)
                            .accessibility_label_optional(spoken.clone())
                            .accessibility_description_optional(accessibility_description.clone());
                    });
            }
        }
        ToggleStyle::Button => {
            let on = is_on && !mixed;
            if let Some(tint_color) = tint {
                provide_context(AccentColor(tint_color), move || {
                    push_button(label.clone())
                        .toggled(on)
                        .icon_optional(icon)
                        .control_size_optional(control_size)
                        .on_click(move || {
                            if let Some(callback) = on_value_change {
                                callback.call(!on);
                            }
                        })
                        .enabled_optional(enabled)
                        .window_active_optional(window_active)
                        .modifier_optional(modifier.clone())
                        .focus_requester_optional(focus_requester)
                        .accessibility_label_optional(accessibility_label.clone())
                        .accessibility_description_optional(accessibility_description.clone());
                });
            } else {
                push_button(label)
                    .toggled(on)
                    .icon_optional(icon)
                    .control_size_optional(control_size)
                    .on_click(move || {
                        if let Some(callback) = on_value_change {
                            callback.call(!on);
                        }
                    })
                    .enabled_optional(enabled)
                    .window_active_optional(window_active)
                    .modifier_optional(modifier)
                    .focus_requester_optional(focus_requester)
                    .accessibility_label_optional(accessibility_label)
                    .accessibility_description_optional(accessibility_description);
            }
        }
    }
}

fn switch_label_style(idiom: CupertinoIdiom, control_size: Option<ControlSize>) -> TextStyle {
    match control_size.unwrap_or_default() {
        ControlSize::Mini => TextStyle {
            font_size: Dp(10.0),
            line_height: Dp(13.0),
            ..Default::default()
        },
        ControlSize::Small => TextStyle {
            font_size: Dp(11.0),
            line_height: Dp(14.0),
            ..Default::default()
        },
        ControlSize::Regular if idiom.is_touch() => TextStyle::body(),
        ControlSize::Regular => TextStyle {
            line_height: Dp(17.0),
            ..Default::default()
        },
        ControlSize::Large | ControlSize::ExtraLarge => {
            if idiom.is_touch() {
                TextStyle::body()
            } else {
                TextStyle {
                    font_size: Dp(15.0),
                    line_height: Dp(20.0),
                    ..Default::default()
                }
            }
        }
    }
}

#[tessera]
fn switch_leading(
    content: String,
    icon: RenderSlot,
    control_size: Option<ControlSize>,
    enabled: bool,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(inherited) => inherited.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(inherited) => inherited.get(),
        None => CupertinoIdiom::default(),
    };
    let color = if enabled {
        theme.primary_label_color(idiom)
    } else {
        theme.tertiary_label_color()
    };
    let gap = if idiom.is_touch() { Dp(12.0) } else { Dp(8.0) };
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        }))
        .children(move || {
            provide_context(ContentColor(color), move || {
                icon.render();
            });
            if !content.is_empty() {
                spacer().modifier(Modifier::new().width(gap));
                text(content.clone())
                    .style(switch_label_style(idiom, control_size))
                    .color(color)
                    .single_line(true);
            }
        });
}

#[tessera]
fn switch_label(content: String, control_size: Option<ControlSize>, enabled: bool) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(inherited) => inherited.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(inherited) => inherited.get(),
        None => CupertinoIdiom::default(),
    };
    let color = if enabled {
        theme.primary_label_color(idiom)
    } else {
        theme.tertiary_label_color()
    };
    text(content)
        .style(switch_label_style(idiom, control_size))
        .color(color)
        .single_line(true)
        .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        }));
}
