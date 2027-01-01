//! Push buttons for actions and default form submission.
//!
//! ## Usage
//!
//! Confirm changes, cancel operations, and invoke commands with pointer or keyboard input.

use std::time::Duration;

use tessera_foundation::modifier::{
    ClickableArgs, InteractionState, ModifierExt as _, Padding, SemanticsArgs,
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, Callback, Color, Dp, DrawModifierContent,
    DrawModifierContext, DrawModifierNode, FocusRequester, KeyboardInput,
    KeyboardInputModifierNode, Modifier, RenderSlot, RenderSlotWith, SemanticsModifierNode, State,
    accesskit::{HasPopup, Role, Toggled},
    launch, launch_once,
    layout::{Stack, layout},
    modifier::{CursorModifierExt as _, ModifierCapabilityExt as _},
    provide_context, remember, remember_with_key, tessera,
    time::Instant,
    use_context, visual_layer,
    winit::{
        event::ElementState,
        keyboard::{Key, NamedKey},
        window::CursorIcon,
    },
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    animation::{Animatable, SpringMotion, animate_to, run_frames},
    boxed::boxed,
    column::column,
    modifier::ModifierExt as _,
    pipelines::perceptual_fill::{PerceptualFillCommand, PerceptualStroke},
    row::row,
    shape_def::{RoundedCorner, Shape},
    spacer::spacer,
};

use super::{
    control_group::{ControlGroupButtonData, ControlGroupContext},
    glass::{GlassAppearance, GlassMaterial, glass},
    link::link_color,
    menu::{MenuContext, menu_item},
    motion::{Eased, FOCUS_RING, GLASS_PRESS_SPRING, focus_ring, focus_ring_color_for, mix},
    text::text,
    theme::{
        AccentColor, Appearance, ContentColor, ControlSize, CupertinoIdiom, CupertinoTheme,
        TextStyle, srgb,
    },
};

#[cfg(test)]
#[path = "button_tests.rs"]
mod tests;

#[derive(Clone, Copy, PartialEq)]
struct DefaultAction {
    callback: Callback,
    pressed: State<bool>,
    pulse: State<Option<Instant>>,
}

impl DefaultAction {
    fn release(self) {
        if self.pressed.is_alive() {
            self.pressed.set(false);
        }
    }
}

fn cancel_key(held: State<Option<(NamedKey, DefaultAction)>>) {
    if let Some((_, action)) = held.get() {
        held.set(None);
        action.release();
    }
}

/// A form-local Return-key and Escape-key target supplied by [`button_scope`].
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ButtonScope {
    target: State<Option<State<Option<DefaultAction>>>>,
    cancel: State<Option<State<Option<DefaultAction>>>>,
}

impl ButtonScope {
    fn action(self) -> Option<DefaultAction> {
        self.target
            .get()
            .filter(|state| state.is_alive())
            .and_then(|state| state.get())
    }

    fn cancel_action(self) -> Option<DefaultAction> {
        self.cancel
            .get()
            .filter(|state| state.is_alive())
            .and_then(|state| state.get())
    }
}

struct ActionRegistration {
    slot: State<Option<State<Option<DefaultAction>>>>,
    action: State<Option<DefaultAction>>,
}

impl Drop for ActionRegistration {
    fn drop(&mut self) {
        if self.slot.is_alive() && self.slot.get() == Some(self.action) {
            self.slot.set(None);
        }
    }
}

struct ButtonKeyboard {
    enabled: bool,
    callback: Callback,
    pressed: State<bool>,
    pulse: State<Option<Instant>>,
    scope: Option<ButtonScope>,
    held: State<Option<(NamedKey, DefaultAction)>>,
    scope_only: bool,
}

impl KeyboardInputModifierNode for ButtonKeyboard {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        if !self.enabled {
            return;
        }
        let modified = input.key_modifiers.control_key()
            || input.key_modifiers.alt_key()
            || input.key_modifiers.super_key();
        if modified {
            cancel_key(self.held);
        }
        input.keyboard_events.retain(|event| {
            let Key::Named(key) = event.logical_key else {
                return true;
            };
            if key == NamedKey::Escape {
                if modified {
                    return true;
                }
                let Some(action) = self.scope.and_then(ButtonScope::cancel_action) else {
                    return true;
                };
                if event.state == ElementState::Pressed {
                    action.pulse.set(Some(input.timestamp));
                    action.callback.call();
                }
                return false;
            }
            if key != NamedKey::Enter && (key != NamedKey::Space || self.scope_only) {
                return true;
            }
            if modified {
                return true;
            }
            let action = if key == NamedKey::Enter && self.scope.is_some() {
                self.scope.and_then(ButtonScope::action)
            } else {
                Some(DefaultAction {
                    callback: self.callback,
                    pressed: self.pressed,
                    pulse: self.pulse,
                })
            };
            let Some(action) = action else {
                cancel_key(self.held);
                return self.scope_only;
            };
            if key == NamedKey::Enter {
                if event.state == ElementState::Pressed {
                    action.pulse.set(Some(input.timestamp));
                    action.callback.call();
                }
                return false;
            }
            match event.state {
                ElementState::Pressed => {
                    if self.held.get().is_none() {
                        self.held.set(Some((key, action)));
                        action.pressed.set(true);
                    }
                }
                ElementState::Released => {
                    if let Some((held_key, previous)) = self.held.get()
                        && held_key == key
                    {
                        self.held.set(None);
                        previous.release();
                        if previous == action {
                            action.callback.call();
                        }
                    }
                }
            }
            false
        });
    }
}

/// # button_scope
///
/// Routes unhandled Return input within focused form content to its enabled default button, and
/// unhandled Escape input to its enabled [`ButtonRole::Cancel`] button.
///
/// ## Usage
///
/// Share one scope between a form, its primary confirmation action, and its cancel action.
///
/// ## Parameters
///
/// - `child` — content receiving the explicit scope; arrange multiple controls in a row or column.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::button::{ButtonRole, button, button_scope};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn save_dialog_actions() {
///     button_scope().child(|scope| {
///         button("Cancel")
///             .scope(scope)
///             .role(ButtonRole::Cancel)
///             .on_click(|| {});
///         button("Save")
///             .scope(scope)
///             .default_action(true)
///             .on_click(|| {});
///     });
/// }
/// ```
#[tessera]
pub fn button_scope(child: Option<RenderSlotWith<ButtonScope>>) {
    let scope = ButtonScope {
        target: remember(|| None),
        cancel: remember(|| None),
    };
    let pressed = remember(|| false);
    let pulse = remember(|| None);
    let held = remember(|| None);
    layout(Stack)
        .modifier(Modifier::new().push_keyboard_input(ButtonKeyboard {
            enabled: true,
            callback: Callback::noop(),
            pressed,
            pulse,
            scope: Some(scope),
            held,
            scope_only: true,
        }))
        .child(move || {
            if let Some(child) = child {
                child.render(scope);
            }
        });
}

fn button_shape(radius: Dp, capsule: bool) -> Shape {
    let corner = if capsule {
        RoundedCorner::Capsule
    } else {
        RoundedCorner::manual(radius, 2.0)
    };
    Shape::RoundedRectangle {
        top_left: corner,
        top_right: corner,
        bottom_right: corner,
        bottom_left: corner,
    }
}

struct ButtonToggleSemantics(Option<bool>);

impl SemanticsModifierNode for ButtonToggleSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        if let Some(on) = self.0 {
            node.toggled = Some(if on { Toggled::True } else { Toggled::False });
        }
    }
}

/// The appearance of a [`button`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonStyle {
    /// The platform default, a bordered push button.
    #[default]
    Automatic,
    /// A push button with a translucent neutral fill.
    Bordered,
    /// A push button filled with the accent color.
    BorderedProminent,
    /// A tinted title with minimal bezel padding.
    Borderless,
    /// The title alone, dimmed while pressed.
    Plain,
    /// The title in the link color.
    Link,
    /// A compact button for accessory bars that shows a fill on hover.
    AccessoryBar,
    /// An action in an accessory bar, such as adding or removing an item.
    AccessoryBarAction,
    /// A liquid glass button.
    Glass,
    /// A liquid glass button tinted with the accent color.
    GlassProminent,
}

/// The outer border shape of a [`button`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonBorderShape {
    /// Uses capsules on touch, large desktop buttons, and glass styles, and rounded rectangles
    /// on compact desktop buttons.
    #[default]
    Automatic,
    /// Circular ends sized to half the button's shortest edge.
    Capsule,
    /// Continuous rounded corners.
    RoundedRectangle,
}

/// The purpose of a [`button`], which can change its appearance and keyboard shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonRole {
    /// Cancels the current operation; responds to Escape inside a [`button_scope`].
    Cancel,
    /// Deletes data or performs another action that cannot be undone; shown in red.
    Destructive,
}

/// A symbol after a button's title that shows it opens a menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ButtonIndicator {
    /// A down chevron, for buttons that pull down a menu of commands.
    PullDown,
    /// Up and down chevrons, for buttons that pop up a menu of choices.
    PopUp,
}

struct MenuButtonSemantics(bool);

impl SemanticsModifierNode for MenuButtonSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.has_popup = Some(HasPopup::Menu);
        node.expanded = Some(self.0);
    }
}

#[derive(Clone, PartialEq)]
struct Chevron {
    points: [[f32; 2]; 3],
    color: Color,
}

impl DrawModifierNode for Chevron {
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
                line: None,
                edge_smoothness: 1.0,
                stroke: Some(PerceptualStroke {
                    raster_mask: true,
                    color: self.color,
                    width: Dp(1.5),
                    points: self.points,
                }),
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

#[tessera]
fn chevron(points: [[f32; 2]; 3], color: Color) {
    layout(Stack).modifier(
        Modifier::new()
            .size(Dp(8.0), Dp(5.0))
            .push_draw(Chevron { points, color }),
    );
}

const DOWN: [[f32; 2]; 3] = [[0.1, 0.15], [0.5, 0.85], [0.9, 0.15]];
const UP: [[f32; 2]; 3] = [[0.1, 0.85], [0.5, 0.15], [0.9, 0.85]];

#[tessera]
fn indicator_glyph(indicator: ButtonIndicator, color: Color) {
    column()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || match indicator {
            ButtonIndicator::PullDown => {
                chevron(DOWN, color);
            }
            ButtonIndicator::PopUp => {
                chevron(UP, color);
                spacer().modifier(Modifier::new().height(Dp(2.0)));
                chevron(DOWN, color);
            }
        });
}

#[derive(Clone, Copy)]
struct SizeMetrics {
    height: f64,
    font: f64,
    line: f64,
    padding: f64,
    radius: f64,
    capsule: bool,
}

fn size_metrics(size: ControlSize, touch: bool) -> SizeMetrics {
    let (height, font, line, padding, radius, capsule) = if touch {
        match size {
            ControlSize::Mini => (28.0, 15.0, 18.0, 10.0, 14.0, true),
            ControlSize::Small => (28.0, 15.0, 18.0, 10.0, 14.0, true),
            ControlSize::Regular => (34.0, 17.0, 20.0, 12.0, 17.0, true),
            ControlSize::Large => (50.0, 17.0, 20.0, 20.0, 25.0, true),
            ControlSize::ExtraLarge => (56.0, 19.0, 22.0, 24.0, 28.0, true),
        }
    } else {
        match size {
            ControlSize::Mini => (16.0, 9.0, 11.0, 6.0, 4.0, false),
            ControlSize::Small => (20.0, 11.0, 14.0, 8.0, 5.0, false),
            ControlSize::Regular => (24.0, 13.0, 16.0, 12.0, 6.0, false),
            ControlSize::Large => (28.0, 13.0, 16.0, 14.0, 14.0, true),
            ControlSize::ExtraLarge => (36.0, 15.0, 19.0, 16.0, 18.0, true),
        }
    };
    SizeMetrics {
        height,
        font,
        line,
        padding,
        radius,
        capsule,
    }
}

fn rounded_rect_radius(size: ControlSize, touch: bool) -> f64 {
    if touch {
        match size {
            ControlSize::Mini | ControlSize::Small => 6.0,
            ControlSize::Regular => 8.0,
            ControlSize::Large | ControlSize::ExtraLarge => 10.0,
        }
    } else {
        match size {
            ControlSize::Mini => 4.0,
            ControlSize::Small => 5.0,
            ControlSize::Regular => 6.0,
            ControlSize::Large => 8.0,
            ControlSize::ExtraLarge => 10.0,
        }
    }
}

#[derive(Clone, PartialEq)]
struct ButtonBackground(Color, Dp);

impl DrawModifierNode for ButtonBackground {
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
                color: self.0,
                radii: [self.1; 2],
                insets: [Dp(0.0); 4],
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: None,
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

/// # button
///
/// Invokes an action on pointer or Space release, or when a form's default Return key or cancel
/// Escape key is pressed.
///
/// ## Usage
///
/// Submit forms, confirm choices, and invoke application commands.
///
/// ## Parameters
///
/// - `label` — visible title and default accessible name.
/// - `on_click` — action invoked once per completed activation.
/// - `enabled` — disables input, focus traversal, and accessibility activation when false.
/// - `default_action`, `scope` — primary action and its explicit Return/Escape-key scope.
/// - `style` — push button, title-only, link, accessory bar, or liquid glass appearance; defaults
///   to [`ButtonStyle::Automatic`].
/// - `border_shape` — automatic, capsule, or rounded-rectangle outer shape.
/// - `role` — cancel or destructive purpose; destructive buttons are red.
/// - `control_size` — height, font, and padding; defaults to regular.
/// - `tint` — optional accent color override.
/// - `icon` — optional leading icon slot receiving [`ContentColor`] matching the button ink.
/// - `window_active` — whether the containing window is active; defaults to true.
/// - `modifier` — caller layout and semantics.
/// - `interaction_state`, `focus_requester` — optional external interaction and focus handles.
/// - `accessibility_label`, `accessibility_description` — spoken content overrides.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::button::{ButtonStyle, button};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn toolbar_action() {
///     button("Publish")
///         .style(ButtonStyle::GlassProminent)
///         .on_click(|| {});
/// }
/// ```
#[tessera]
pub fn button(
    #[prop(into)] label: String,
    on_click: Option<Callback>,
    enabled: Option<bool>,
    default_action: Option<bool>,
    scope: Option<ButtonScope>,
    style: Option<ButtonStyle>,
    border_shape: Option<ButtonBorderShape>,
    role: Option<ButtonRole>,
    control_size: Option<ControlSize>,
    tint: Option<Color>,
    icon: Option<RenderSlot>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    interaction_state: Option<State<InteractionState>>,
    focus_requester: Option<FocusRequester>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    if use_context::<MenuContext>().is_some() {
        menu_item(label)
            .on_click_optional(on_click)
            .enabled_optional(enabled)
            .role_optional(role)
            .icon_optional(icon)
            .accessibility_label_optional(accessibility_label)
            .accessibility_description_optional(accessibility_description);
        return;
    }
    push_button(label)
        .on_click_optional(on_click)
        .enabled_optional(enabled)
        .default_action_optional(default_action)
        .scope_optional(scope)
        .style_optional(style)
        .border_shape_optional(border_shape)
        .role_optional(role)
        .control_size_optional(control_size)
        .tint_optional(tint)
        .icon_optional(icon)
        .window_active_optional(window_active)
        .modifier_optional(modifier)
        .interaction_state_optional(interaction_state)
        .focus_requester_optional(focus_requester)
        .accessibility_label_optional(accessibility_label)
        .accessibility_description_optional(accessibility_description);
}

/// The push button behind [`button`] and the button style of
/// [`toggle`](super::toggle::toggle). `toggled` publishes an on/off state and highlights the
/// button while on.
#[tessera]
pub(super) fn push_button(
    #[prop(into)] label: String,
    on_click: Option<Callback>,
    enabled: Option<bool>,
    default_action: Option<bool>,
    toggled: Option<bool>,
    indicator: Option<ButtonIndicator>,
    expanded: Option<bool>,
    scope: Option<ButtonScope>,
    style: Option<ButtonStyle>,
    border_shape: Option<ButtonBorderShape>,
    role: Option<ButtonRole>,
    control_size: Option<ControlSize>,
    tint: Option<Color>,
    icon: Option<RenderSlot>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    interaction_state: Option<State<InteractionState>>,
    focus_requester: Option<FocusRequester>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let group = use_context::<ControlGroupContext>().map(|ctx| ctx.get());
    let enabled = enabled.unwrap_or(true) && group.and_then(|group| group.enabled).unwrap_or(true);
    let default_action = default_action.unwrap_or(false);
    let is_cancel = role == Some(ButtonRole::Cancel);
    let active = window_active
        .or_else(|| group.and_then(|group| group.window_active))
        .unwrap_or(true);
    let interaction = if let Some(state) = interaction_state {
        state
    } else {
        remember(InteractionState::new)
    };
    let requester = if let Some(requester) = focus_requester {
        requester
    } else {
        remember(FocusRequester::new).get()
    };
    let held = remember(|| None::<(NamedKey, DefaultAction)>);
    let keyboard_pressed = remember(|| false);
    let pulse = remember(|| None::<Instant>);
    let callback = on_click.unwrap_or_else(Callback::noop);
    let default_registration = remember(|| None::<DefaultAction>);
    let cancel_registration = remember(|| None::<DefaultAction>);
    if let Some(scope) = scope {
        remember_with_key((scope, false), move || ActionRegistration {
            slot: scope.target,
            action: default_registration,
        });
        let next_default = (enabled && default_action).then_some(DefaultAction {
            callback,
            pressed: keyboard_pressed,
            pulse,
        });
        if default_registration.get() != next_default {
            default_registration.set(next_default);
        }
        if enabled && default_action && scope.target.get() != Some(default_registration) {
            assert!(
                scope.action().is_none(),
                "a button scope supports one enabled default action"
            );
            scope.target.set(Some(default_registration));
        } else if (!enabled || !default_action) && scope.target.get() == Some(default_registration)
        {
            scope.target.set(None);
        }

        remember_with_key((scope, true), move || ActionRegistration {
            slot: scope.cancel,
            action: cancel_registration,
        });
        let next_cancel = (enabled && is_cancel).then_some(DefaultAction {
            callback,
            pressed: keyboard_pressed,
            pulse,
        });
        if cancel_registration.get() != next_cancel {
            cancel_registration.set(next_cancel);
        }
        if enabled && is_cancel && scope.cancel.get() != Some(cancel_registration) {
            assert!(
                scope.cancel_action().is_none(),
                "a button scope supports one enabled cancel action"
            );
            scope.cancel.set(Some(cancel_registration));
        } else if (!enabled || !is_cancel) && scope.cancel.get() == Some(cancel_registration) {
            scope.cancel.set(None);
        }
    }
    if !enabled {
        cancel_key(held);
        if keyboard_pressed.get() {
            keyboard_pressed.set(false);
        }
        if pulse.get().is_some() {
            pulse.set(None);
        }
    }
    if held.get().is_some() && !requester.is_focused() {
        cancel_key(held);
    }
    let theme = use_context::<CupertinoTheme>()
        .map(|theme| theme.get())
        .unwrap_or_default();
    let idiom = use_context::<CupertinoIdiom>()
        .map(|idiom| idiom.get())
        .unwrap_or_default();
    let inherited_accent = use_context::<AccentColor>().map(|accent| accent.get().0);
    let dark = theme.appearance == Appearance::Dark;
    let touch = idiom.is_touch();
    let pulsing = pulse.get().is_some();
    if pulsing {
        launch_once(run_frames(pulse, |pulse, now| {
            if pulse.is_some_and(|start| {
                now.saturating_duration_since(start) >= Duration::from_millis(100)
            }) {
                *pulse = None;
            }
            pulse.is_some()
        }));
    }
    let pressed = enabled
        && (pulsing || keyboard_pressed.get() || interaction.with(InteractionState::is_pressed));
    let style = style.unwrap_or_default();
    let grouped = group.is_some();
    let is_glass = matches!(style, ButtonStyle::Glass | ButtonStyle::GlassProminent) && !grouped;
    let press_target = if pressed { 1.0 } else { 0.0 };
    let press_motion = remember(|| {
        SpringMotion::new(Animatable::spring(
            press_target,
            GLASS_PRESS_SPRING.0,
            GLASS_PRESS_SPRING.1,
        ))
    });
    let press_t = if touch || is_glass {
        launch(pressed, animate_to(press_motion, press_target));
        press_motion.with(SpringMotion::value)
    } else {
        if press_motion.with(SpringMotion::value) != press_target {
            press_motion.set(SpringMotion::new(Animatable::spring(
                press_target,
                GLASS_PRESS_SPRING.0,
                GLASS_PRESS_SPRING.1,
            )));
        }
        press_target
    };
    let focused = enabled && active && requester.is_focus_visible();
    let ring = remember(|| Eased::new(0.0, FOCUS_RING));
    launch(focused, focus_ring(ring, focused));
    let ring_fade = if focused {
        ring.with(Eased::value)
    } else {
        0.0
    };
    let resolved_size = control_size
        .or_else(|| group.and_then(|group| group.control_size))
        .unwrap_or_default();
    let mut metrics = size_metrics(resolved_size, touch);
    if let Some(group) = group {
        metrics.height = group.height;
    }
    let destructive = role == Some(ButtonRole::Destructive);
    let hovered = interaction.with(InteractionState::is_hovered);
    let glass_prominent =
        style == ButtonStyle::GlassProminent || default_action || toggled == Some(true);
    let highlighted = default_action
        || toggled == Some(true)
        || matches!(
            style,
            ButtonStyle::BorderedProminent | ButtonStyle::GlassProminent
        );
    let fill_accent = if destructive {
        theme.system_red()
    } else {
        tint.or(inherited_accent)
            .unwrap_or_else(|| theme.tint_color())
    };
    let base_tint = if dark { Color::WHITE } else { Color::BLACK };
    let bordered = matches!(
        style,
        ButtonStyle::Automatic | ButtonStyle::Bordered | ButtonStyle::BorderedProminent
    ) || highlighted;
    let touch_toggle_button = touch && active && toggled.is_some() && !is_glass && !grouped;
    let fill_for = |pressed: bool| {
        if grouped {
            base_tint.with_alpha(if pressed && enabled && active {
                0.08
            } else {
                0.0
            })
        } else if !active && toggled == Some(true) && bordered {
            base_tint.with_alpha(if enabled { 0.125 } else { 0.065 })
        } else if !enabled && toggled == Some(true) && active {
            if dark {
                srgb(15, 98, 187)
            } else {
                srgb(72, 154, 244)
            }
        } else if touch_toggle_button && enabled {
            if toggled == Some(true) {
                fill_accent.with_alpha(match (dark, pressed) {
                    (true, true) => 0.30,
                    (true, false) => 0.24,
                    (false, true) => 0.24,
                    (false, false) => 0.16,
                })
            } else if pressed {
                base_tint.with_alpha(0.08)
            } else {
                Color::TRANSPARENT
            }
        } else if enabled && highlighted && active {
            if pressed {
                mix(fill_accent, Color::BLACK, 0.3)
            } else {
                fill_accent
            }
        } else if bordered {
            if touch && enabled && active {
                if tint.is_some() || destructive {
                    fill_accent.with_alpha(match (dark, pressed) {
                        (true, true) => 0.30,
                        (true, false) => 0.24,
                        (false, true) => 0.22,
                        (false, false) => 0.15,
                    })
                } else if pressed {
                    theme.secondary_system_fill()
                } else {
                    theme.tertiary_system_fill()
                }
            } else {
                base_tint.with_alpha(match (dark, enabled, pressed && active) {
                    (false, false, _) => 0.04,
                    (false, true, true) => 0.16,
                    (false, true, false) => 0.075,
                    (true, false, _) => 0.035,
                    (true, true, true) => 0.16,
                    (true, true, false) => 0.08,
                })
            }
        } else if matches!(
            style,
            ButtonStyle::AccessoryBar | ButtonStyle::AccessoryBarAction
        ) && enabled
        {
            base_tint.with_alpha(if pressed {
                0.12
            } else if hovered {
                0.06
            } else {
                0.0
            })
        } else {
            Color::TRANSPARENT
        }
    };
    let fill = mix(fill_for(false), fill_for(true), press_t.clamp(0.0, 1.0));

    let glass_tint_for = |pressed: bool| {
        if !is_glass {
            None
        } else if glass_prominent {
            Some(if !enabled {
                fill_accent.with_alpha(0.45)
            } else if !active {
                fill_accent.with_alpha(0.55)
            } else if pressed {
                mix(fill_accent, Color::WHITE, if dark { 0.20 } else { 0.22 })
            } else {
                fill_accent
            })
        } else if enabled && active && pressed {
            Some(Color::WHITE.with_alpha(if dark { 0.20 } else { 0.28 }))
        } else {
            None
        }
    };
    let glass_press = press_t.clamp(0.0, 1.0);
    let glass_tint = match (glass_tint_for(false), glass_tint_for(true)) {
        (Some(rest), Some(held)) => Some(mix(rest, held, glass_press)),
        (None, Some(held)) if glass_press > 0.0 => Some(held.with_alpha(held.a * glass_press)),
        (Some(rest), None) if glass_press < 1.0 => {
            Some(rest.with_alpha(rest.a * (1.0 - glass_press)))
        }
        _ => None,
    };

    let on = toggled == Some(true) && active;
    let filled = enabled && highlighted && active;
    let base_ink = if is_glass {
        if glass_prominent {
            Color::WHITE.with_alpha(if enabled { 1.0 } else { 0.55 })
        } else if !enabled {
            theme.glass_ink_color().with_alpha(0.35)
        } else if destructive {
            theme.system_red()
        } else if let Some(explicit_tint) = tint {
            explicit_tint
        } else {
            theme.glass_ink_color()
        }
    } else if touch_toggle_button && enabled {
        fill_accent
    } else if filled || on {
        Color::WHITE.with_alpha(if filled { 1.0 } else { 0.5 })
    } else if !enabled {
        base_tint.with_alpha(if dark { 0.25 } else { 0.26 })
    } else if style == ButtonStyle::Link {
        link_color(theme.appearance)
    } else if destructive {
        theme.system_red()
    } else if style == ButtonStyle::Borderless {
        fill_accent
    } else if let Some(explicit_tint) = tint {
        explicit_tint
    } else if touch && active && bordered && !grouped {
        fill_accent
    } else {
        theme.primary_label_color(idiom)
    };
    let ink = if matches!(
        style,
        ButtonStyle::Plain | ButtonStyle::Borderless | ButtonStyle::Link
    ) {
        mix(
            base_ink,
            base_ink.with_alpha(base_ink.a * 0.5),
            press_t.clamp(0.0, 1.0),
        )
    } else {
        base_ink
    };

    let border_shape = border_shape.unwrap_or_default();
    let is_capsule = match border_shape {
        ButtonBorderShape::Capsule => true,
        ButtonBorderShape::RoundedRectangle => false,
        ButtonBorderShape::Automatic => touch || is_glass || metrics.capsule,
    };
    let radius = Dp(if is_capsule {
        metrics.height * 0.5
    } else if border_shape == ButtonBorderShape::RoundedRectangle {
        rounded_rect_radius(resolved_size, touch)
    } else {
        metrics.radius
    });
    let bare = matches!(style, ButtonStyle::Plain | ButtonStyle::Link);
    let borderless = style == ButtonStyle::Borderless && !grouped && !highlighted;
    let icon_only = label.is_empty() && icon.is_some() && indicator.is_none();
    let shape = button_shape(radius, is_capsule);
    let spoken_label = accessibility_label.or_else(|| (!label.is_empty()).then(|| label.clone()));
    let mut modifier = modifier
        .unwrap_or_default()
        .push_keyboard_preview_input(ButtonKeyboard {
            enabled,
            callback,
            pressed: keyboard_pressed,
            pulse,
            scope,
            held,
            scope_only: false,
        })
        .clickable(ClickableArgs {
            on_click: callback,
            enabled,
            role: Some(Role::Button),
            label: spoken_label,
            description: accessibility_description,
            interaction_state: Some(interaction),
            focus_requester: Some(requester),
            ..Default::default()
        })
        .hover_cursor_icon(if style == ButtonStyle::Link {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        });
    let min_size = if !bare && !borderless {
        let min_width = if icon_only {
            metrics.height
        } else {
            metrics.height + 4.0
        };
        Some((Dp(min_width), Dp(metrics.height)))
    } else if borderless && touch {
        Some((Dp(metrics.line + 8.0), Dp(metrics.height)))
    } else {
        None
    };
    if let Some((min_w, min_h)) = min_size {
        modifier = modifier.default_min_size(min_w, min_h);
    }
    if ring_fade > 0.0 {
        modifier = modifier.border_with_shape(
            Dp(2.0),
            focus_ring_color_for(theme.appearance, ring_fade),
            shape,
        );
    }
    modifier = modifier.push_semantics(ButtonToggleSemantics(toggled));
    if let Some(expanded) = expanded {
        modifier = modifier.push_semantics(MenuButtonSemantics(expanded));
    }
    let touch_bordered_swell = touch && bordered && !is_glass && !grouped;
    if grouped {
        modifier = modifier
            .push_parent_data(ControlGroupButtonData {
                enabled,
                active,
                interaction,
                keyboard_pressed,
                pulse,
            })
            .push_draw(ButtonBackground(fill, Dp::ZERO));
    } else if !is_glass && !touch_bordered_swell {
        modifier = modifier.push_draw(ButtonBackground(fill, radius));
    }
    let insets = if bare {
        Padding::default()
    } else if borderless {
        Padding::symmetric(
            Dp(if touch { 6.0 } else { 4.0 }),
            Dp(if touch {
                ((metrics.height - metrics.line) * 0.5).max(0.0)
            } else {
                0.0
            }),
        )
    } else {
        let horizontal = if icon_only {
            ((metrics.height - metrics.line) * 0.5).max(4.0)
        } else {
            metrics.padding
        };
        Padding::symmetric(
            Dp(horizontal),
            Dp(((metrics.height - metrics.line) * 0.5).max(0.0)),
        )
    };
    let title = ButtonTitle {
        label,
        icon,
        indicator,
        ink,
        font: Dp(metrics.font),
        line: Dp(metrics.line),
    };
    if is_glass {
        let scale = (1.0 + 0.14 * press_t).max(0.5);
        let glass_corner_radius =
            (border_shape == ButtonBorderShape::RoundedRectangle).then_some(radius);
        let mut inner_modifier = Modifier::new();
        if let Some((min_w, min_h)) = min_size {
            inner_modifier = inner_modifier.default_min_size(min_w, min_h);
        }
        layout(Stack).modifier(modifier).child(move || {
            let title = title.clone();
            let inner_modifier = inner_modifier.clone();
            visual_layer()
                .scale(scale)
                .pivot([0.5, 0.5])
                .child(move || {
                    let title = title.clone();
                    glass()
                        .material(GlassMaterial::Regular)
                        .appearance(GlassAppearance::from(theme.appearance))
                        .tint_optional(glass_tint)
                        .corner_radius_optional(glass_corner_radius)
                        .padding(Dp::ZERO)
                        .block_input(false)
                        .modifier(inner_modifier.clone())
                        .child(move || {
                            let title = title.clone();
                            boxed()
                                .alignment(Alignment::Center)
                                .modifier(Modifier::new().padding(insets))
                                .children(move || button_title(title.clone()));
                        });
                });
        });
    } else if touch_bordered_swell {
        let scale = (1.0 - 0.03 * press_t).max(0.85);
        let mut inner_modifier = Modifier::new();
        if let Some((min_w, min_h)) = min_size {
            inner_modifier = inner_modifier.default_min_size(min_w, min_h);
        }
        inner_modifier = inner_modifier
            .push_draw(ButtonBackground(fill, radius))
            .padding(insets);
        layout(Stack).modifier(modifier).child(move || {
            let title = title.clone();
            let inner_modifier = inner_modifier.clone();
            visual_layer()
                .scale(scale)
                .pivot([0.5, 0.5])
                .child(move || {
                    let title = title.clone();
                    boxed()
                        .alignment(Alignment::Center)
                        .modifier(inner_modifier.clone())
                        .children(move || button_title(title.clone()));
                });
        });
    } else {
        boxed()
            .alignment(Alignment::Center)
            .modifier(modifier.padding(insets))
            .children(move || button_title(title.clone()));
    }
}

#[derive(Clone, PartialEq)]
struct ButtonTitle {
    label: String,
    icon: Option<RenderSlot>,
    indicator: Option<ButtonIndicator>,
    ink: Color,
    font: Dp,
    line: Dp,
}

#[tessera]
fn button_title(title: ButtonTitle) {
    let ink = title.ink;
    provide_context(ContentColor(ink), move || {
        let title = title.clone();
        row()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                if let Some(icon) = title.icon {
                    icon.render();
                    if !title.label.is_empty() {
                        spacer().modifier(Modifier::new().width(Dp(6.0)));
                    }
                }
                if !title.label.is_empty() {
                    title_text(title.clone());
                }
                if let Some(indicator) = title.indicator {
                    if title.icon.is_some() || !title.label.is_empty() {
                        spacer().modifier(Modifier::new().width(Dp(6.0)));
                    }
                    indicator_glyph(indicator, title.ink);
                }
            });
    });
}

#[tessera]
fn title_text(title: ButtonTitle) {
    text(title.label)
        .style(TextStyle {
            font_size: title.font,
            line_height: title.line,
            ..Default::default()
        })
        .color(title.ink)
        .single_line(true)
        .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        }));
}
