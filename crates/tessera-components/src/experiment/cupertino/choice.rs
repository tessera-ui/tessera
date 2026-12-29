use tessera_foundation::{
    modifier::{ClickableArgs, InteractionState, ModifierExt as _, Padding, SemanticsArgs},
    pointer_gestures::TapGestureConfig,
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, Callback, Color, Dp, DrawModifierContent,
    DrawModifierContext, DrawModifierNode, FocusRequester, KeyboardInput,
    KeyboardInputModifierNode, Modifier, RenderSlot, SemanticsModifierNode, State,
    accesskit::{Role, Toggled},
    launch,
    layout::{Stack, layout},
    modifier::{CursorModifierExt as _, ModifierCapabilityExt as _},
    provide_context, remember, tessera, use_context,
    winit::{
        event::ElementState,
        keyboard::{Key, NamedKey},
        window::CursorIcon,
    },
};

use crate::{
    alignment::CrossAxisAlignment,
    animation::animate_to,
    modifier::ModifierExt as _,
    pipelines::perceptual_fill::{PerceptualFillCommand, PerceptualStroke},
    row::row,
};

use super::{
    motion::{Eased, FOCUS_RING, SELECTION, focus_ring, focus_ring_color_for, mix, ring_shape},
    text::text,
    theme::{AccentColor, Appearance, ContentColor, ControlSize, CupertinoTheme, TextStyle},
};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum ChoiceMark {
    Check,
    Dash,
    Dot,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct ChoiceMetrics {
    pub glyph_size: f64,
    pub checkbox_radius: f64,
    pub stroke_width: f64,
    pub dot_width: f64,
    pub label_gap: f64,
    pub font_size: f64,
    pub checkbox_line_height: f64,
    pub radio_line_height: f64,
    pub radio_row_spacing: f64,
}

pub(super) fn choice_metrics(control_size: ControlSize) -> ChoiceMetrics {
    match control_size {
        ControlSize::Mini => ChoiceMetrics {
            glyph_size: 12.0,
            checkbox_radius: 3.75,
            stroke_width: 1.53,
            dot_width: 3.75,
            label_gap: 4.0,
            font_size: 10.0,
            checkbox_line_height: 13.0,
            radio_line_height: 13.0,
            radio_row_spacing: 4.5,
        },
        ControlSize::Small => ChoiceMetrics {
            glyph_size: 14.0,
            checkbox_radius: 4.375,
            stroke_width: 1.785,
            dot_width: 4.375,
            label_gap: 4.5,
            font_size: 11.0,
            checkbox_line_height: 15.0,
            radio_line_height: 14.5,
            radio_row_spacing: 5.0,
        },
        ControlSize::Regular => ChoiceMetrics {
            glyph_size: 16.0,
            checkbox_radius: 5.0,
            stroke_width: 2.04,
            dot_width: 5.0,
            label_gap: 5.0,
            font_size: 13.0,
            checkbox_line_height: 17.0,
            radio_line_height: 49.0 / 3.0,
            radio_row_spacing: 6.0,
        },
        ControlSize::Large | ControlSize::ExtraLarge => ChoiceMetrics {
            glyph_size: 18.0,
            checkbox_radius: 5.625,
            stroke_width: 2.295,
            dot_width: 5.625,
            label_gap: 6.0,
            font_size: 15.0,
            checkbox_line_height: 19.0,
            radio_line_height: 19.0,
            radio_row_spacing: 7.0,
        },
    }
}

pub(super) fn active_choice_fill(dark: bool, pressed: bool, accent: Option<Color>) -> Color {
    if let Some(accent) = accent {
        if pressed {
            if dark {
                mix(accent, Color::WHITE, 0.16)
            } else {
                mix(accent, Color::BLACK, 0.22)
            }
        } else {
            accent
        }
    } else if pressed {
        if dark {
            Color::from_rgb(0.012983031, 0.2541521, 1.0)
        } else {
            Color::from_rgb(0.0, 0.18, 0.60)
        }
    } else {
        Color::from_rgb(0.0, 0.19461783, 1.0)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct ChoiceStyle {
    pub role: Role,
    pub mark: Option<ChoiceMark>,
    pub glyph_size: Dp,
    pub corner_radius: Dp,
    pub stroke_width: f64,
    pub dot_width: f64,
    /// Space between the glyph and the label.
    pub label_gap: Dp,
    pub font_size: Dp,
    /// Height of the line the label is centred in.
    pub label_line_height: Dp,
}

struct ChoiceSemantics(Option<ChoiceMark>);

impl SemanticsModifierNode for ChoiceSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.toggled = Some(match self.0 {
            None => Toggled::False,
            Some(ChoiceMark::Dash) => Toggled::Mixed,
            Some(_) => Toggled::True,
        });
    }
}

pub(super) struct ChoiceKeyboard {
    pub enabled: bool,
    pub held: State<bool>,
    pub activate: Callback,
}

impl KeyboardInputModifierNode for ChoiceKeyboard {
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
            if event.logical_key != Key::Named(NamedKey::Space) || modified {
                return true;
            }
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
        });
    }
}

#[derive(Clone, PartialEq)]
struct Glyph(PerceptualFillCommand);

impl DrawModifierNode for Glyph {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(self.0.clone());
        content.draw(context.render_input);
    }
}

#[tessera]
fn choice_glyph(command: PerceptualFillCommand, glyph_size: Dp, appearance: Appearance, ring: f32) {
    let mut modifier = Modifier::new().size(glyph_size, glyph_size);
    if ring > 0.0 {
        modifier = modifier.border_with_shape(
            Dp(2.0),
            focus_ring_color_for(appearance, ring),
            ring_shape(command.radii[0]),
        );
    }
    layout(Stack).modifier(modifier.push_draw(Glyph(command)));
}

#[tessera]
fn choice_icon(icon: RenderSlot, ink: Color, left_gap: Dp) {
    layout(Stack)
        .modifier(
            Modifier::new()
                .padding(Padding {
                    left: left_gap,
                    ..Default::default()
                })
                .clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }),
        )
        .child(move || {
            provide_context(ContentColor(ink), move || {
                icon.render();
            });
        });
}

#[tessera]
pub(super) fn choice_control(
    style: ChoiceStyle,
    activate: Callback,
    label: String,
    enabled: bool,
    active: bool,
    modifier: Modifier,
    requester: FocusRequester,
    tint: Option<Color>,
    icon: Option<RenderSlot>,
    focus_modifier: Option<Modifier>,
    accessibility_label: Option<String>,
    description: Option<String>,
) {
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
    let theme = match use_context::<CupertinoTheme>() {
        Some(inherited) => inherited.get(),
        None => CupertinoTheme::default(),
    };
    let accent = match tint {
        Some(color) => Some(color),
        None => match use_context::<AccentColor>() {
            Some(inherited) => Some(inherited.get().0),
            None => None,
        },
    };
    let dark = theme.appearance == Appearance::Dark;
    let selected = style.mark.is_some();
    let target = if selected { 1.0 } else { 0.0 };
    let selection = remember(|| Eased::new(target, SELECTION));
    launch(selected, animate_to(selection, target));
    let progress = selection.with(Eased::value);
    // The last mark keeps drawing while it fades out.
    let shown_mark = remember(|| style.mark);
    if style.mark.is_some() && shown_mark.get() != style.mark {
        shown_mark.set(style.mark);
    }
    let neutral_tint = if dark { Color::WHITE } else { Color::BLACK };
    let fill_for = |selected: bool, pressed: bool| {
        if enabled && active && selected {
            active_choice_fill(dark, pressed, accent)
        } else {
            neutral_tint.with_alpha(match (enabled, selected, pressed && active) {
                (false, false, _) => 0.05,
                (false, true, _) => 0.07,
                (true, _, true) => 0.20,
                (true, false, false) => 0.10,
                (true, true, false) => 0.14,
            })
        }
    };
    let rest_fill = mix(fill_for(false, false), fill_for(true, false), progress);
    let held_fill = mix(fill_for(false, true), fill_for(true, true), progress);
    let fill = mix(rest_fill, held_fill, press_t);
    let ink = if enabled {
        theme.label_color()
    } else {
        neutral_tint.with_alpha(if dark { 0.25 } else { 0.26 })
    };
    let mark_color = if enabled && active { Color::WHITE } else { ink };
    // Marks fade in while growing from 60% about the glyph centre; the dot grows from nothing.
    let scale = 0.6 + 0.4 * progress;
    let stroke = match shown_mark.get() {
        Some(mark) if progress > 0.0 => Some(PerceptualStroke {
            raster_mask: false,
            color: mark_color.with_alpha(mark_color.a * progress),
            width: Dp(if mark == ChoiceMark::Dot {
                style.dot_width * f64::from(progress)
            } else {
                style.stroke_width
            }),
            points: match mark {
                ChoiceMark::Check => [[0.253, 0.548], [0.434, 0.750], [0.734, 0.298]],
                ChoiceMark::Dash => [[0.35, 0.50], [0.50, 0.50], [0.65, 0.50]],
                ChoiceMark::Dot => [[0.50, 0.50]; 3],
            }
            .map(|[x, y]| [0.5 + (x - 0.5) * scale, 0.5 + (y - 0.5) * scale]),
        }),
        _ => None,
    };
    let spoken = match accessibility_label {
        Some(spoken) => spoken,
        None => label.clone(),
    };
    let modifier = modifier
        .clickable(ClickableArgs {
            enabled,
            on_click: activate,
            label: Some(spoken),
            description,
            role: Some(style.role),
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
        .then(focus_modifier.unwrap_or_default())
        .push_keyboard_input(ChoiceKeyboard {
            enabled,
            held,
            activate,
        })
        .push_semantics(ChoiceSemantics(style.mark))
        .hover_cursor_icon(CursorIcon::Default);
    let focused = enabled && active && requester.is_focus_visible();
    let ring = remember(|| Eased::new(0.0, FOCUS_RING));
    launch(focused, focus_ring(ring, focused));
    let ring = if focused {
        ring.with(Eased::value)
    } else {
        0.0
    };
    row()
        .modifier(modifier)
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            choice_glyph(
                PerceptualFillCommand {
                    outline_width: Dp::ZERO,
                    snap_to_pixels: false,
                    path: None,
                    color: fill,
                    radii: [style.corner_radius; 2],
                    stroke: stroke.clone(),
                    insets: [Dp(0.0); 4],
                    clip_radius: None,
                    line: None,
                    edge_smoothness: 1.0,
                    gradient: None,
                },
                style.glyph_size,
                theme.appearance,
                ring,
            );
            if let Some(icon) = icon {
                choice_icon(icon, ink, style.label_gap);
            }
            if !label.is_empty() {
                text(label.clone())
                    .style(TextStyle {
                        font_size: style.font_size,
                        line_height: style.label_line_height,
                        ..Default::default()
                    })
                    .color(ink)
                    .single_line(true)
                    .modifier(
                        Modifier::new()
                            .padding(Padding {
                                left: style.label_gap,
                                ..Default::default()
                            })
                            .clear_and_set_semantics(SemanticsArgs {
                                hidden: true,
                                ..Default::default()
                            }),
                    );
            }
        });
}
