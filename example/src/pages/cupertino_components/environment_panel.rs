//! Shared live environment inspector panel for appearance, idiom, Liquid Glass, and accent controls.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        button::{ButtonStyle, button},
        color_picker::color_picker,
        form::{FormStyle, form, form_section},
        picker::{PickerStyle, picker},
        scroll_view::scroll_view,
        slider::slider,
        text::text,
        theme::{CupertinoIdiom, CupertinoTheme, LiquidGlassPreference, TextStyle},
    },
    flow_row::flow_row,
    modifier::ModifierExt as _,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};
use tessera_foundation::modifier::{ClickableArgs, ModifierExt as _, Padding};
use tessera_i18n::{I18n, langid};
use tessera_ui::{Color, Dp, Modifier, accesskit::Role, tessera, use_context};

use crate::res::I18N;

use super::{
    ReduceTransparencyMode, ShowcaseEnv, ThemeMode,
    shared::{CupertinoSymbol, cupertino_symbol},
};

/// Returns the localized level label for the current Liquid Glass slider value.
pub(crate) fn liquid_glass_level_label(tint_value: f64, reduced: bool) -> String {
    if reduced {
        I18N.text("ui-cupertino-glass-level-reduced")
    } else if tint_value <= 0.12 {
        I18N.text("ui-cupertino-glass-level-clear")
    } else if (tint_value - 0.5).abs() <= 0.08 {
        I18N.text("ui-cupertino-glass-level-default")
    } else if tint_value >= 0.88 {
        I18N.text("ui-cupertino-glass-level-tinted")
    } else {
        format!("{}%", (tint_value * 100.0).round() as i32)
    }
}

/// Interactive global appearance, platform idiom, Liquid Glass, and accent color controls.
#[tessera]
pub(crate) fn environment_panel(env: ShowcaseEnv, theme: CupertinoTheme, in_sheet: bool) {
    let mode_idx = match env.theme_mode.get() {
        ThemeMode::Light => 0,
        ThemeMode::Dark => 1,
        ThemeMode::Automatic => 2,
    };
    let idiom_idx = usize::from(env.idiom.get() == CupertinoIdiom::Desktop);
    let reduce_idx = match env.reduce_transparency_mode.get() {
        ReduceTransparencyMode::System => 0,
        ReduceTransparencyMode::Off => 1,
        ReduceTransparencyMode::On => 2,
    };
    let glass_pref = use_context::<LiquidGlassPreference>()
        .map(|ctx| ctx.get())
        .unwrap_or_default();
    let reduced = glass_pref.resolve_reduce_transparency();
    let tint_override = env.glass_tint_amount.get();
    let has_custom_tint = tint_override.is_some();
    let tint_value = tint_override.unwrap_or_else(|| f64::from(glass_pref.resolve_tint_amount()));
    let level_label = liquid_glass_level_label(tint_value, reduced);
    let secondary = theme.secondary_label_color();
    let active_accent = env
        .custom_accent
        .get()
        .unwrap_or_else(|| theme.tint_color());
    let has_custom_accent = env.custom_accent.get().is_some();

    let horizontal = if env.idiom.get().is_touch() {
        Dp::ZERO
    } else if in_sheet {
        Dp(14.0)
    } else {
        Dp(16.0)
    };
    let bottom = if in_sheet { Dp(24.0) } else { Dp(96.0) };

    scroll_view()
        .modifier(Modifier::new().fill_max_size())
        .content_padding(Padding {
            left: horizontal,
            right: horizontal,
            top: Dp(12.0),
            bottom,
        })
        .child(move || {
            form()
                .style(FormStyle::Grouped)
                .modifier(Modifier::new().fill_max_width())
                .content(move || {
                    form_section()
                        .header(I18N.text("ui-cupertino-env-appearance"))
                        .content(move || {
                            column()
                                .modifier(
                                    Modifier::new()
                                        .fill_max_width()
                                        .padding_symmetric(Dp::ZERO, Dp(6.0)),
                                )
                                .children(move || {
                                    text(I18N.text("ui-cupertino-env-theme-mode"))
                                        .style(TextStyle::subheadline())
                                        .color(secondary);
                                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                                    picker(
                                        mode_idx,
                                        vec![
                                            I18N.text("ui-cupertino-light"),
                                            I18N.text("ui-cupertino-dark"),
                                            I18N.text("ui-cupertino-settings-automatic"),
                                        ],
                                    )
                                    .style(PickerStyle::Segmented)
                                    .accessibility_label(I18N.text("ui-cupertino-env-theme-mode"))
                                    .on_select(move |index| {
                                        let next = match index {
                                            0 => ThemeMode::Light,
                                            1 => ThemeMode::Dark,
                                            _ => ThemeMode::Automatic,
                                        };
                                        env.theme_mode.set(next);
                                    })
                                    .modifier(Modifier::new().fill_max_width());
                                });

                            column()
                                .modifier(
                                    Modifier::new()
                                        .fill_max_width()
                                        .padding_symmetric(Dp::ZERO, Dp(6.0)),
                                )
                                .children(move || {
                                    text(I18N.text("ui-cupertino-env-idiom"))
                                        .style(TextStyle::subheadline())
                                        .color(secondary);
                                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                                    picker(
                                        idiom_idx,
                                        vec![
                                            I18N.text("ui-cupertino-idiom-touch"),
                                            I18N.text("ui-cupertino-idiom-desktop"),
                                        ],
                                    )
                                    .style(PickerStyle::Segmented)
                                    .accessibility_label(I18N.text("ui-cupertino-env-idiom"))
                                    .on_select(move |index| {
                                        env.idiom.set(if index == 1 {
                                            CupertinoIdiom::Desktop
                                        } else {
                                            CupertinoIdiom::Touch
                                        });
                                    })
                                    .modifier(Modifier::new().fill_max_width());
                                });

                            if let Some(locale) = I18n::try_current() {
                                let lang_idx = usize::from(locale.locale() == langid!("zh-CN"));
                                column()
                                    .modifier(
                                        Modifier::new()
                                            .fill_max_width()
                                            .padding_symmetric(Dp::ZERO, Dp(6.0)),
                                    )
                                    .children(move || {
                                        text(I18N.text("ui-cupertino-language"))
                                            .style(TextStyle::subheadline())
                                            .color(secondary);
                                        spacer().modifier(Modifier::new().height(Dp(6.0)));
                                        picker(
                                            lang_idx,
                                            vec![
                                                I18N.text("ui-cupertino-language-en"),
                                                I18N.text("ui-cupertino-language-zh"),
                                            ],
                                        )
                                        .style(PickerStyle::Segmented)
                                        .accessibility_label(I18N.text("ui-cupertino-language"))
                                        .on_select(move |index| {
                                            locale.set_locale(if index == 1 {
                                                langid!("zh-CN")
                                            } else {
                                                langid!("en")
                                            });
                                        })
                                        .modifier(Modifier::new().fill_max_width());
                                    });
                            }
                        });

                    form_section()
                        .header(I18N.text("ui-cupertino-glass-personalization-title"))
                        .footer(if reduced {
                            I18N.text("ui-cupertino-settings-reduce-transparency-note")
                        } else {
                            I18N.text("ui-cupertino-glass-personalization-caption")
                        })
                        .content(move || {
                            column()
                                .modifier(
                                    Modifier::new()
                                        .fill_max_width()
                                        .padding_symmetric(Dp::ZERO, Dp(8.0)),
                                )
                                .children(move || {
                                    row()
                                        .cross_axis_alignment(CrossAxisAlignment::Center)
                                        .modifier(Modifier::new().fill_max_width())
                                        .children(move || {
                                            text(
                                                I18N.text(
                                                    "ui-cupertino-glass-personalization-title",
                                                ),
                                            )
                                            .style(TextStyle::subheadline())
                                            .single_line(true);
                                            spacer().modifier(Modifier::new().weight(1.0));
                                            if has_custom_tint {
                                                button(I18N.text("ui-cupertino-reset"))
                                                    .style(ButtonStyle::Borderless)
                                                    .on_click(move || {
                                                        env.glass_tint_amount.set(None);
                                                    });
                                                spacer().modifier(Modifier::new().width(Dp(6.0)));
                                            }
                                            text(level_label.clone())
                                                .style(TextStyle::subheadline())
                                                .color(secondary)
                                                .single_line(true);
                                        });
                                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                                    slider(tint_value)
                                        .tick_marks(3)
                                        .enabled(!reduced)
                                        .accessibility_label(
                                            I18N.text("ui-cupertino-glass-personalization-title"),
                                        )
                                        .minimum_value_label(move || {
                                            cupertino_symbol(
                                                CupertinoSymbol::GlassClearRects,
                                                Dp(20.0),
                                            )
                                            .color(secondary);
                                        })
                                        .maximum_value_label(move || {
                                            cupertino_symbol(
                                                CupertinoSymbol::GlassTintedRects,
                                                Dp(20.0),
                                            )
                                            .color(secondary);
                                        })
                                        .on_value_change(move |value| {
                                            env.glass_tint_amount.set(Some(value));
                                        })
                                        .modifier(Modifier::new().fill_max_width());
                                });

                            column()
                                .modifier(
                                    Modifier::new()
                                        .fill_max_width()
                                        .padding_symmetric(Dp::ZERO, Dp(6.0)),
                                )
                                .children(move || {
                                    text(I18N.text("ui-cupertino-settings-reduce-transparency"))
                                        .style(TextStyle::subheadline())
                                        .color(secondary);
                                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                                    picker(
                                        reduce_idx,
                                        vec![
                                            I18N.text(
                                                "ui-cupertino-settings-reduce-transparency-system",
                                            ),
                                            I18N.text(
                                                "ui-cupertino-settings-reduce-transparency-off",
                                            ),
                                            I18N.text(
                                                "ui-cupertino-settings-reduce-transparency-on",
                                            ),
                                        ],
                                    )
                                    .style(PickerStyle::Segmented)
                                    .accessibility_label(
                                        I18N.text("ui-cupertino-settings-reduce-transparency"),
                                    )
                                    .on_select(move |index| {
                                        let next = match index {
                                            1 => ReduceTransparencyMode::Off,
                                            2 => ReduceTransparencyMode::On,
                                            _ => ReduceTransparencyMode::System,
                                        };
                                        env.reduce_transparency_mode.set(next);
                                    })
                                    .modifier(Modifier::new().fill_max_width());
                                });
                        });

                    form_section()
                        .header(I18N.text("ui-cupertino-env-accent"))
                        .content(move || {
                            let presets = [
                                (I18N.text("ui-cupertino-color-blue"), theme.system_blue()),
                                (I18N.text("ui-cupertino-color-cyan"), theme.system_cyan()),
                                (
                                    I18N.text("ui-cupertino-color-indigo"),
                                    theme.system_indigo(),
                                ),
                                (
                                    I18N.text("ui-cupertino-color-purple"),
                                    theme.system_purple(),
                                ),
                                (I18N.text("ui-cupertino-color-pink"), theme.system_pink()),
                                (
                                    I18N.text("ui-cupertino-color-orange"),
                                    theme.system_orange(),
                                ),
                                (I18N.text("ui-cupertino-color-green"), theme.system_green()),
                            ];
                            column()
                                .modifier(
                                    Modifier::new()
                                        .fill_max_width()
                                        .padding_symmetric(Dp::ZERO, Dp(8.0)),
                                )
                                .children(move || {
                                    flow_row()
                                        .item_spacing(Dp(8.0))
                                        .line_spacing(Dp(8.0))
                                        .modifier(Modifier::new().fill_max_width())
                                        .children(move || {
                                            for (name, color) in presets.iter().cloned() {
                                                let selected = (active_accent.r - color.r).abs()
                                                    < 0.02
                                                    && (active_accent.g - color.g).abs() < 0.02
                                                    && (active_accent.b - color.b).abs() < 0.02;
                                                accent_swatch(name, color, selected, env);
                                            }
                                        });
                                    spacer().modifier(Modifier::new().height(Dp(12.0)));
                                    row()
                                        .cross_axis_alignment(CrossAxisAlignment::Center)
                                        .modifier(Modifier::new().fill_max_width())
                                        .children(move || {
                                            color_picker(active_accent)
                                                .label(I18N.text("ui-cupertino-env-custom-accent"))
                                                .on_change(move |next| {
                                                    env.custom_accent.set(Some(next));
                                                });
                                            spacer().modifier(Modifier::new().weight(1.0));
                                            if has_custom_accent {
                                                button(I18N.text("ui-cupertino-reset"))
                                                    .style(ButtonStyle::Borderless)
                                                    .on_click(move || {
                                                        env.custom_accent.set(None);
                                                    });
                                            }
                                        });
                                });
                        });
                });
        });
}

#[tessera]
fn accent_swatch(name: String, color: Color, selected: bool, env: ShowcaseEnv) {
    let ring = Shape::continuous_rounded_rectangle(Dp(14.0));
    let dot = Shape::continuous_rounded_rectangle(Dp(11.0));
    boxed()
        .alignment(Alignment::Center)
        .modifier(
            Modifier::new()
                .size(Dp(28.0), Dp(28.0))
                .border_with_shape(
                    if selected { Dp(2.0) } else { Dp(0.0) },
                    if selected { color } else { Color::TRANSPARENT },
                    ring,
                )
                .clickable(ClickableArgs {
                    on_click: tessera_ui::Callback::new(move || {
                        env.custom_accent.set(Some(color));
                    }),
                    role: Some(Role::Button),
                    label: Some(name),
                    ..Default::default()
                }),
        )
        .children(move || {
            boxed().modifier(
                Modifier::new()
                    .size(Dp(20.0), Dp(20.0))
                    .background_with_shape(color, dot),
            );
        });
}
