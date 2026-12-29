//! Color pickers with a circular rainbow-spectrum color well and a swatch palette popover.
//!
//! ## Usage
//!
//! Choose a highlight, glass tint, or accent color in forms, settings, and inspectors.

use std::time::Duration;

use tessera_foundation::modifier::{
    ClickableArgs, InteractionState, ModifierExt as _, SemanticsArgs,
};
use tessera_ui::{
    Callback, CallbackWith, Color, Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode,
    FloatRect, Modifier, RenderSlot, accesskit::Role, launch, modifier::ModifierCapabilityExt as _,
    remember, tessera, use_context, visual_layer,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment, MainAxisAlignment},
    animation::animate_to,
    boxed::boxed,
    column::column,
    modifier::ModifierExt as _,
    pipelines::progress_arc::command::{ProgressArcCap, ProgressArcCommand},
    res::I18N,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};

use super::{
    motion::Eased,
    presentation::{PopupPlacement, SurfaceStyle, present_surface},
    text::text,
    theme::{AccentColor, Appearance, CupertinoIdiom, CupertinoTheme, TextStyle, srgb},
};

#[cfg(test)]
#[path = "color_picker_tests.rs"]
mod tests;

const SPECTRUM_SEGMENTS: usize = 36;
const SPECTRUM_RING_WIDTH: Dp = Dp(3.0);
const SPECTRUM_RING_GAP: Dp = Dp(2.0);
const DESKTOP_WELL_DIAMETER: Dp = Dp(28.0);
const TOUCH_WELL_DIAMETER: Dp = Dp(32.0);

/// Named system colors and grayscale swatches offered in the color palette popover.
fn palette() -> [(String, Color); 16] {
    [
        (I18N.text("cupertino-color-red"), srgb(255, 56, 60)),
        (I18N.text("cupertino-color-orange"), srgb(255, 141, 40)),
        (I18N.text("cupertino-color-yellow"), srgb(255, 204, 0)),
        (I18N.text("cupertino-color-green"), srgb(52, 199, 89)),
        (I18N.text("cupertino-color-mint"), srgb(0, 200, 179)),
        (I18N.text("cupertino-color-teal"), srgb(0, 195, 208)),
        (I18N.text("cupertino-color-blue"), srgb(0, 136, 255)),
        (I18N.text("cupertino-color-purple"), srgb(203, 48, 224)),
        (I18N.text("cupertino-color-pink"), srgb(255, 45, 85)),
        (I18N.text("cupertino-color-brown"), srgb(172, 127, 94)),
        (I18N.text("cupertino-color-black"), srgb(0, 0, 0)),
        (I18N.text("cupertino-color-dark-gray"), srgb(64, 64, 64)),
        (I18N.text("cupertino-color-gray"), srgb(128, 128, 128)),
        (I18N.text("cupertino-color-light-gray"), srgb(192, 192, 192)),
        (I18N.text("cupertino-color-silver"), srgb(224, 224, 224)),
        (I18N.text("cupertino-color-white"), srgb(255, 255, 255)),
    ]
}

fn hsv_to_srgb_bytes(hue_degrees: f32, saturation: f32, value: f32) -> (u8, u8, u8) {
    let h = (hue_degrees.rem_euclid(360.0)) / 60.0;
    let c = value * saturation;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let m = value - c;
    let (r1, g1, b1) = if h < 1.0 {
        (c, x, 0.0)
    } else if h < 2.0 {
        (x, c, 0.0)
    } else if h < 3.0 {
        (0.0, c, x)
    } else if h < 4.0 {
        (0.0, x, c)
    } else if h < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let to_byte = |channel: f32| ((channel + m).clamp(0.0, 1.0) * 255.0).round() as u8;
    (to_byte(r1), to_byte(g1), to_byte(b1))
}

fn spectrum_hue_color(angle_degrees: f32, enabled: bool, appearance: Appearance) -> Color {
    let hue = (angle_degrees + 195.0).rem_euclid(360.0);
    let (s, v) = if enabled {
        (0.92, 0.98)
    } else {
        match appearance {
            Appearance::Light => (0.22, 0.78),
            Appearance::Dark => (0.22, 0.44),
        }
    };
    let (r, g, b) = hsv_to_srgb_bytes(hue, s, v);
    srgb(r, g, b)
}

#[derive(Clone, Copy, PartialEq)]
struct SpectrumRing {
    enabled: bool,
    appearance: Appearance,
}

impl DrawModifierNode for SpectrumRing {
    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent) {
        let stroke_px = SPECTRUM_RING_WIDTH.to_pixels_f32();
        let step = 360.0 / SPECTRUM_SEGMENTS as f32;
        {
            let mut metadata = ctx.render_input.metadata_mut();
            let fragment = metadata.fragment_mut();
            for index in 0..SPECTRUM_SEGMENTS {
                let start = index as f32 * step;
                let mid = start + step * 0.5;
                fragment.push_draw_command(ProgressArcCommand {
                    color: spectrum_hue_color(mid, self.enabled, self.appearance),
                    stroke_width_px: stroke_px,
                    start_angle_degrees: start,
                    sweep_angle_degrees: step,
                    cap: ProgressArcCap::Butt,
                });
            }
        }
        content.draw(ctx.render_input);
    }
}

/// # color_picker
///
/// Chooses a color from an anchored swatch palette triggered by a circular rainbow-spectrum color
/// well.
///
/// ## Usage
///
/// Pick highlight, glass tint, or accent colors in settings rows and inspectors.
///
/// ## Parameters
///
/// - `selection`, `on_change` — the chosen color and requested changes.
/// - `label` — optional leading title rendered alongside the well and used as the default
///   accessible name.
/// - `enabled` — whether the color can change; defaults to true.
/// - `modifier` — layout and additional semantics.
/// - `accessibility_label` — spoken name override for the color well.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::color_picker::color_picker;
/// use tessera_ui::{Color, remember, tessera};
///
/// #[tessera]
/// fn tint_setting_row() {
///     let tint = remember(|| Color::from_rgb(0.0, 0.53, 1.0));
///     color_picker(tint.get())
///         .label("Glass Tint")
///         .on_change(move |color| tint.set(color));
/// }
/// ```
#[tessera]
pub fn color_picker(
    selection: Color,
    on_change: Option<CallbackWith<Color>>,
    #[prop(into)] label: Option<String>,
    enabled: Option<bool>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
) {
    let enabled = enabled.unwrap_or(true);
    let visible_label = label.filter(|value| !value.is_empty());
    let spoken_label = accessibility_label
        .or_else(|| visible_label.clone())
        .or_else(|| Some(I18N.text("cupertino-color")));

    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let touch = idiom.is_touch();
    let label_style = if touch {
        TextStyle::body()
    } else {
        TextStyle::default()
    };
    let label_color = if enabled {
        theme.primary_label_color(idiom)
    } else {
        theme.tertiary_label_color()
    };
    let choose = CallbackWith::new(move |color: Color| {
        if let Some(on_change) = on_change {
            on_change.call(color);
        }
    });
    let base_modifier = modifier.unwrap_or_default();

    if let Some(title) = visible_label {
        row()
            .main_axis_alignment(MainAxisAlignment::SpaceBetween)
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .modifier(base_modifier)
            .children(move || {
                text(title.clone())
                    .style(label_style)
                    .color(label_color)
                    .single_line(true)
                    .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                        hidden: true,
                        ..Default::default()
                    }));
                spacer().modifier(Modifier::new().width(Dp(12.0)));
                color_well(selection, choose, enabled, touch)
                    .spoken_label_optional(spoken_label.clone());
            });
    } else {
        color_well(selection, choose, enabled, touch)
            .spoken_label_optional(spoken_label)
            .modifier(base_modifier);
    }
}

#[tessera]
fn color_well(
    selection: Color,
    choose: CallbackWith<Color>,
    enabled: bool,
    spoken_label: Option<String>,
    touch: bool,
    modifier: Option<Modifier>,
) {
    let open = remember(|| false);
    if !enabled && open.get() {
        open.set(false);
    }
    let is_open = open.get() && enabled;
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let accent = match use_context::<AccentColor>() {
        Some(accent) => accent.get().0,
        None => theme.tint_color(),
    };
    let diameter = if touch {
        TOUCH_WELL_DIAMETER
    } else {
        DESKTOP_WELL_DIAMETER
    };
    let inset = Dp(SPECTRUM_RING_WIDTH.0 + SPECTRUM_RING_GAP.0);
    let disc_color = if enabled {
        selection
    } else {
        selection.with_alpha(selection.a * 0.45)
    };
    let disc_border = theme.separator_color();

    let dismiss = Callback::new(move || {
        if open.get() {
            open.set(false);
        }
    });
    let toggle_open = Callback::new(move || open.set(!open.get()));
    let palette_slot = RenderSlot::new(move || {
        palette_panel(selection, choose, dismiss, accent, disc_border);
    });

    let interaction = remember(InteractionState::new);
    let pressed = enabled && interaction.with(InteractionState::is_pressed);
    let press_motion =
        remember(|| Eased::new(if pressed { 1.0 } else { 0.0 }, Duration::from_millis(110)));
    launch(
        pressed,
        animate_to(press_motion, if pressed { 1.0 } else { 0.0 }),
    );
    let press_t = press_motion.with(Eased::value);

    boxed()
        .modifier(modifier.unwrap_or_default())
        .children(move || {
            let spoken_label = spoken_label.clone();
            visual_layer()
                .scale(1.0 - 0.06 * press_t)
                .pivot([0.5, 0.5])
                .child(move || {
                    let spoken_label = spoken_label.clone();
                    boxed()
                        .alignment(Alignment::Center)
                        .modifier(
                            Modifier::new()
                                .size(diameter, diameter)
                                .push_draw(SpectrumRing {
                                    enabled,
                                    appearance: theme.appearance,
                                })
                                .padding_all(inset)
                                .clickable(ClickableArgs {
                                    on_click: toggle_open,
                                    enabled,
                                    role: Some(Role::ColorWell),
                                    label: spoken_label,
                                    interaction_state: Some(interaction),
                                    ..Default::default()
                                }),
                        )
                        .children(move || {
                            spacer().modifier(
                                Modifier::new()
                                    .fill_max_size()
                                    .background_with_shape(disc_color, Shape::Ellipse)
                                    .border_with_shape(Dp(0.5), disc_border, Shape::Ellipse),
                            );
                        });
                });
            present_surface(
                is_open,
                FloatRect::ZERO,
                SurfaceStyle {
                    placement: PopupPlacement::Below,
                    modal: false,
                    radius: Dp(14.0),
                    padding: Dp(10.0),
                    focus: true,
                },
                palette_slot,
                dismiss,
            );
        });
}

#[tessera]
fn palette_panel(
    selection: Color,
    choose: CallbackWith<Color>,
    dismiss: Callback,
    accent: Color,
    border: Color,
) {
    column().children(move || {
        for (row_index, row_colors) in palette().chunks(8).enumerate() {
            if row_index > 0 {
                spacer().modifier(Modifier::new().height(Dp(6.0)));
            }
            let row_colors = row_colors.to_vec();
            row().children(move || {
                for (col_index, (name, color)) in row_colors.iter().cloned().enumerate() {
                    if col_index > 0 {
                        spacer().modifier(Modifier::new().width(Dp(6.0)));
                    }
                    swatch(name, color, color == selection, accent, border).on_choose(move || {
                        choose.call(color);
                        dismiss.call();
                    });
                }
            });
        }
    });
}

#[tessera]
fn swatch(
    name: String,
    color: Color,
    selected: bool,
    accent: Color,
    border: Color,
    on_choose: Option<Callback>,
) {
    let interaction = remember(InteractionState::new);
    let pressed = on_choose.is_some() && interaction.with(InteractionState::is_pressed);
    let press_motion =
        remember(|| Eased::new(if pressed { 1.0 } else { 0.0 }, Duration::from_millis(110)));
    launch(
        pressed,
        animate_to(press_motion, if pressed { 1.0 } else { 0.0 }),
    );
    let press_t = press_motion.with(Eased::value);
    let mut modifier = Modifier::new()
        .size(Dp(26.0), Dp(26.0))
        .background_with_shape(color, Shape::Ellipse)
        .border_with_shape(
            if selected { Dp(2.5) } else { Dp(0.5) },
            if selected { accent } else { border },
            Shape::Ellipse,
        );
    if let Some(on_choose) = on_choose {
        modifier = modifier.clickable(ClickableArgs {
            on_click: on_choose,
            role: Some(Role::Button),
            label: Some(name),
            interaction_state: Some(interaction),
            ..Default::default()
        });
    }
    visual_layer()
        .scale(1.0 - 0.10 * press_t)
        .pivot([0.5, 0.5])
        .child(move || {
            boxed().modifier(modifier.clone()).children(|| {});
        });
}
