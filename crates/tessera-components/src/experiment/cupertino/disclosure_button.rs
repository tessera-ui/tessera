//! Compact disclosure buttons for expandable content.
//!
//! ## Usage
//!
//! Reveal or hide details in inspectors, settings, and hierarchical lists.

use std::{array, f32::consts::FRAC_PI_2};

use tessera_foundation::{
    modifier::{ClickableArgs, InteractionState, ModifierExt as _},
    pointer_gestures::TapGestureConfig,
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, Callback, CallbackWith, Color, Dp,
    DrawModifierContent, DrawModifierContext, DrawModifierNode, FocusRequester, KeyboardInput,
    KeyboardInputModifierNode, Modifier, SemanticsModifierNode, State,
    accesskit::{Action, Role},
    launch,
    layout::{Stack, layout},
    modifier::{CursorModifierExt as _, ModifierCapabilityExt as _},
    remember, tessera, use_context,
    winit::{
        event::ElementState,
        keyboard::{Key, NamedKey},
        window::CursorIcon,
    },
};

use crate::{
    alignment::Alignment,
    animation::animate_to,
    boxed::boxed,
    modifier::ModifierExt as _,
    pipelines::perceptual_fill::{PerceptualFillCommand, PerceptualStroke},
};

use super::{
    motion::{DISCLOSURE, Eased, FOCUS_RING, focus_ring, focus_ring_color_for, ring_shape},
    theme::{Appearance, ControlSize, CupertinoTheme},
};

#[cfg(test)]
#[path = "disclosure_button_tests.rs"]
mod tests;

#[derive(Clone, Copy, PartialEq)]
struct Value {
    expanded: bool,
    enabled: bool,
    callback: CallbackWith<bool>,
}

impl Value {
    fn request(self, expanded: bool) {
        if self.enabled && self.expanded != expanded {
            self.callback.call(expanded);
        }
    }
}

struct DisclosureKeyboard {
    enabled: bool,
    held: State<bool>,
    value: State<Value>,
    activate: Callback,
}

impl KeyboardInputModifierNode for DisclosureKeyboard {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        if !self.enabled {
            return;
        }
        let modified = input.key_modifiers.control_key()
            || input.key_modifiers.alt_key()
            || input.key_modifiers.super_key();
        if modified && self.held.get() {
            self.held.set(false);
        }
        input.keyboard_events.retain(|event| {
            if modified {
                return true;
            }
            match event.logical_key {
                Key::Named(NamedKey::Space) => {
                    match event.state {
                        ElementState::Pressed => {
                            if !self.held.get() && !event.repeat {
                                self.held.set(true);
                            }
                        }
                        ElementState::Released => {
                            if self.held.get() {
                                self.held.set(false);
                                self.activate.call();
                            }
                        }
                    }
                    false
                }
                Key::Named(NamedKey::ArrowRight) => {
                    if event.state == ElementState::Pressed {
                        self.value.get().request(true);
                    }
                    false
                }
                Key::Named(NamedKey::ArrowLeft) => {
                    if event.state == ElementState::Pressed {
                        self.value.get().request(false);
                    }
                    false
                }
                _ => true,
            }
        });
    }
}

struct DisclosureSemantics(State<Value>);

impl SemanticsModifierNode for DisclosureSemantics {
    fn apply(
        &self,
        node: &mut AccessibilityNode,
        handler: &mut Option<AccessibilityActionHandler>,
    ) {
        let value = self.0.get();
        node.expanded = Some(value.expanded);
        if value.enabled {
            node.actions.push(if value.expanded {
                Action::Collapse
            } else {
                Action::Expand
            });
            let previous = handler.take();
            let state = self.0;
            *handler = Some(Box::new(move |action| match action {
                Action::Expand => state.get().request(true),
                Action::Collapse => state.get().request(false),
                _ => {
                    if let Some(previous) = &previous {
                        previous(action);
                    }
                }
            }));
        }
    }
}

/// The chevron at `turn` (0 pointing right, 1 pointing down).
#[derive(Clone, PartialEq)]
struct Chevron {
    turn: f32,
    color: Color,
    stroke_width: Dp,
}

const COLLAPSED: [[f32; 2]; 3] = [
    [5.374 / 13.0, 2.893 / 13.0],
    [8.721 / 13.0, 6.167 / 13.0],
    [5.361 / 13.0, 9.489 / 13.0],
];
const EXPANDED: [[f32; 2]; 3] = [
    [2.743 / 13.0, 5.152 / 13.0],
    [6.039 / 13.0, 8.552 / 13.0],
    [9.350 / 13.0, 5.173 / 13.0],
];

/// Rotates the collapsed chevron about the glyph centre and corrects it toward the expanded
/// outline, so both ends of the turn are exact.
fn chevron_points(turn: f32) -> [[f32; 2]; 3] {
    let rotate = |[x, y]: [f32; 2], angle: f32| {
        let (sin, cos) = angle.sin_cos();
        let (dx, dy) = (x - 0.5, y - 0.5);
        [0.5 + dx * cos - dy * sin, 0.5 + dx * sin + dy * cos]
    };
    array::from_fn(|index| {
        let turned = rotate(COLLAPSED[index], FRAC_PI_2 * turn);
        let end = rotate(COLLAPSED[index], FRAC_PI_2);
        [
            turned[0] + (EXPANDED[index][0] - end[0]) * turn,
            turned[1] + (EXPANDED[index][1] - end[1]) * turn,
        ]
    })
}

impl DrawModifierNode for Chevron {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let points = chevron_points(self.turn);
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
                edge_smoothness: 1.0,
                line: None,
                stroke: Some(PerceptualStroke {
                    raster_mask: true,
                    color: self.color,
                    width: self.stroke_width,
                    points,
                }),
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

fn glyph_size_for(size: ControlSize) -> f64 {
    match size {
        ControlSize::Mini => 10.0,
        ControlSize::Small => 11.0,
        ControlSize::Regular => 13.0,
        ControlSize::Large => 15.0,
        ControlSize::ExtraLarge => 17.0,
    }
}

#[tessera]
fn disclosure_glyph(turn: f32, color: Color, glyph_size: f64, ring_color: Option<Color>) {
    let scale = glyph_size / 13.0;
    let mut modifier = Modifier::new().size(Dp(glyph_size), Dp(glyph_size));
    if let Some(ring_color) = ring_color {
        modifier = modifier.border_with_shape(Dp(2.0), ring_color, ring_shape(Dp(3.0 * scale)));
    }
    layout(Stack).modifier(modifier.push_draw(Chevron {
        turn,
        color,
        stroke_width: Dp(1.465 * scale),
    }));
}

/// # disclosure_button
///
/// Requests expansion changes from a compact chevron beside optional details.
///
/// ## Usage
///
/// Reveal inspector sections, advanced settings, or hierarchical children.
///
/// ## Parameters
///
/// - `expanded`, `on_expanded_change` — controlled disclosure state and requested updates.
/// - `control_size` — chevron dimensions (`10` to `17` dp); defaults to [`ControlSize::Regular`]
///   (`13` dp).
/// - `enabled` — input and focus availability; defaults to true.
/// - `window_active` — active-window appearance; defaults to true.
/// - `modifier`, `focus_requester` — layout, semantics, and optional external focus handle.
/// - `accessibility_label`, `accessibility_description` — spoken name and context.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::disclosure_button::disclosure_button;
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn advanced_toggle() {
///     let expanded = remember(|| false);
///     disclosure_button(expanded.get())
///         .accessibility_label("Advanced settings")
///         .on_expanded_change(move |next| expanded.set(next));
/// }
/// ```
#[tessera]
pub fn disclosure_button(
    expanded: bool,
    on_expanded_change: Option<CallbackWith<bool>>,
    control_size: Option<ControlSize>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    focus_requester: Option<FocusRequester>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let enabled = enabled.unwrap_or(true);
    let active = window_active.unwrap_or(true);
    let next = Value {
        expanded,
        enabled,
        callback: on_expanded_change.unwrap_or_else(CallbackWith::default_value),
    };
    let value = remember(|| next);
    if value.get() != next {
        value.set(next);
    }
    let activate = Callback::new(move || {
        let current = value.get();
        current.request(!current.expanded);
    });
    let requester = if let Some(requester) = focus_requester {
        requester
    } else {
        remember(FocusRequester::new).get()
    };
    let interaction = remember(InteractionState::new);
    let held = remember(|| false);
    if !enabled {
        if held.get() {
            held.set(false);
        }
    } else if held.get() && !requester.is_focused() {
        held.set(false);
    }
    let pressed = enabled
        && active
        && (held.get() || interaction.with(|state| state.is_pressed() && state.is_hovered()));
    let press_fade = std::time::Duration::from_millis(110);
    let press_motion = remember(|| Eased::new(if pressed { 1.0 } else { 0.0 }, press_fade));
    if pressed && press_motion.with(Eased::value) != 1.0 {
        press_motion.with_mut(|motion| motion.snap(1.0));
    } else if (!enabled || !active) && press_motion.with(Eased::value) != 0.0 {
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
    let theme = use_context::<CupertinoTheme>()
        .map(|theme| theme.get())
        .unwrap_or_default();
    let dark = theme.appearance == Appearance::Dark;
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    let color = if !enabled {
        tint.with_alpha(if dark { 0.25 } else { 0.26 })
    } else if !active {
        tint.with_alpha(0.35)
    } else {
        let rest = if dark { 0.85 } else { 0.55 };
        let held_alpha = if dark { 1.0 } else { 0.85 };
        tint.with_alpha(rest + (held_alpha - rest) * press_t)
    };
    let modifier = modifier
        .unwrap_or_default()
        .clickable(ClickableArgs {
            enabled,
            on_click: activate,
            role: Some(Role::DisclosureTriangle),
            label: accessibility_label,
            description: accessibility_description,
            focus_requester: Some(requester),
            interaction_state: Some(interaction),
            keyboard_activation: false,
            tap_config: TapGestureConfig {
                slop_px: f32::INFINITY,
                cancel_on_exit: false,
                ..Default::default()
            },
            ..Default::default()
        })
        .push_keyboard_input(DisclosureKeyboard {
            enabled,
            held,
            value,
            activate,
        })
        .push_semantics(DisclosureSemantics(value))
        .hover_cursor_icon(CursorIcon::Default);
    let target = if expanded { 1.0 } else { 0.0 };
    let turn = remember(|| Eased::with_curve(target, DISCLOSURE, [0.22, 1.0, 0.36, 1.0]));
    launch(expanded, animate_to(turn, target));
    let turn = turn.with(Eased::value);
    let focused = enabled && active && requester.is_focus_visible();
    let ring = remember(|| Eased::new(0.0, FOCUS_RING));
    launch(focused, focus_ring(ring, focused));
    let ring_fade = if focused {
        ring.with(Eased::value)
    } else {
        0.0
    };
    let ring_color = (ring_fade > 0.0).then(|| focus_ring_color_for(theme.appearance, ring_fade));
    let glyph_size = glyph_size_for(control_size.unwrap_or_default());
    boxed()
        .alignment(Alignment::Center)
        .modifier(modifier)
        .children(move || {
            disclosure_glyph(turn, color, glyph_size).ring_color_optional(ring_color);
        });
}
