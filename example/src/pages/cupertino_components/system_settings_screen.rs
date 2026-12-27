//! Screen 2: Grouped System Settings form with live theme and accent controls.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        color_picker::color_picker,
        date_picker::{CalendarDate, ClockTime, DatePickerStyle, date_picker},
        disclosure_group::disclosure_group,
        form::{FormStyle, form, form_section, labeled_content},
        link::link,
        picker::{PickerStyle, picker},
        scroll_view::scroll_view,
        slider::slider,
        stepper::stepper,
        text::text,
        theme::{CupertinoTheme, TextStyle},
        toggle::{ToggleStyle, toggle},
    },
    image::image,
    row::row,
    spacer::spacer,
};
use tessera_foundation::modifier::{ModifierExt as _, Padding};
use tessera_i18n::{I18n, langid};
use tessera_ui::{Color, Dp, Modifier, State, remember, tessera, use_context};

use crate::res::I18N;

use super::{
    ShowcaseEnv, ThemeMode,
    shared::{
        CupertinoSymbol, circular_linear_gradient_image, colored_badge, cupertino_symbol,
        settings_badge_label,
    },
};

/// Showcases a grouped Settings form wired to live appearance and accent state.
#[tessera]
pub(crate) fn system_settings_screen() {
    let airplane_mode = remember(|| false);
    let wifi_enabled = remember(|| true);
    let true_tone = remember(|| true);
    let local_theme_mode = remember(|| ThemeMode::Automatic);
    let brightness = remember(|| 0.50f64);
    let grid_columns = remember(|| 3.0f64);
    let retry_budget = remember(|| 3.0f64);
    let scheduled_date = remember(|| CalendarDate {
        year: 2026,
        month: 12,
        day: 23,
    });
    let scheduled_time = remember(|| ClockTime { hour: 8, minute: 1 });
    let advanced_expanded = remember(|| true);

    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let env = use_context::<ShowcaseEnv>().map(|ctx| ctx.get());
    let local_accent = remember(|| theme.system_cyan());
    let compact = match env {
        Some(env) => env.viewport_width.get() < Dp(680.0),
        None => false,
    };

    let theme_mode_state = match env {
        Some(env) => env.theme_mode,
        None => local_theme_mode,
    };
    let active_accent = match env {
        Some(env) => match env.custom_accent.get() {
            Some(color) => color,
            None => theme.system_cyan(),
        },
        None => local_accent.get(),
    };

    scroll_view()
        .modifier(Modifier::new().fill_max_size())
        .content_padding(Padding {
            left: Dp(18.0),
            right: Dp(18.0),
            top: Dp(12.0),
            bottom: Dp(20.0),
        })
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    form()
                        .style(FormStyle::Grouped)
                        .modifier(Modifier::new().fill_max_width())
                        .content(move || {
                            form_section().content(move || {
                                profile_header_row(theme);
                            });

                            form_section()
                                .header(I18N.text("ui-cupertino-settings-connectivity"))
                                .content(move || {
                                    connectivity_rows(theme, airplane_mode, wifi_enabled);
                                });

                            form_section()
                                .header(I18N.text("ui-cupertino-settings-display"))
                                .content(move || {
                                    display_rows(
                                        theme,
                                        theme_mode_state,
                                        true_tone,
                                        brightness,
                                        grid_columns,
                                    );
                                });

                            form_section()
                                .header(I18N.text("ui-cupertino-settings-schedule"))
                                .content(move || {
                                    let section = schedule_rows(
                                        theme,
                                        compact,
                                        local_accent,
                                        active_accent,
                                        retry_budget,
                                        scheduled_date,
                                        scheduled_time,
                                        advanced_expanded,
                                    );
                                    if let Some(env) = env {
                                        section.env(env);
                                    }
                                });
                        });
                    if compact {
                        spacer().modifier(Modifier::new().height(Dp(84.0)));
                    }
                });
        });
}

#[tessera]
fn profile_header_row(theme: CupertinoTheme) {
    let avatar = circular_linear_gradient_image(
        52.0,
        &[theme.system_cyan(), theme.system_blue()],
        [0.0, 0.0],
        [1.0, 1.0],
    );
    let secondary = theme.secondary_label_color();
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .fill_max_width()
                .padding_symmetric(Dp::ZERO, Dp(8.0)),
        )
        .children(move || {
            boxed()
                .alignment(Alignment::Center)
                .modifier(Modifier::new().size(Dp(52.0), Dp(52.0)))
                .children(move || {
                    image()
                        .painter(avatar.clone())
                        .modifier(Modifier::new().fill_max_size());
                    text("TS")
                        .style(TextStyle::title3_emphasized())
                        .color(Color::WHITE)
                        .single_line(true);
                });
            spacer().modifier(Modifier::new().width(Dp(14.0)));
            column()
                .modifier(Modifier::new().weight(1.0))
                .children(move || {
                    text("Tessera Studio")
                        .style(TextStyle::headline())
                        .single_line(true);
                    spacer().modifier(Modifier::new().height(Dp(2.0)));
                    text(I18N.text("ui-cupertino-settings-account-subtitle"))
                        .style(TextStyle::subheadline())
                        .color(secondary);
                });
        });
}

#[tessera]
fn connectivity_rows(theme: CupertinoTheme, airplane_mode: State<bool>, wifi_enabled: State<bool>) {
    let orange = theme.system_orange();
    let blue = theme.system_blue();
    let teal = theme.system_teal();
    let secondary = theme.secondary_label_color();

    toggle(airplane_mode.get())
        .style(ToggleStyle::Switch)
        .label(I18N.text("ui-cupertino-settings-airplane-mode"))
        .icon(move || {
            colored_badge(CupertinoSymbol::Airplane, orange);
        })
        .on_value_change(move |value| airplane_mode.set(value))
        .modifier(Modifier::new().fill_max_width());

    toggle(wifi_enabled.get())
        .style(ToggleStyle::Switch)
        .label(I18N.text("ui-cupertino-settings-wifi"))
        .icon(move || {
            colored_badge(CupertinoSymbol::Wifi, blue);
        })
        .on_value_change(move |value| wifi_enabled.set(value))
        .modifier(Modifier::new().fill_max_width());

    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .fill_max_width()
                .default_min_size(Dp::ZERO, Dp(44.0))
                .padding_symmetric(Dp::ZERO, Dp(8.0)),
        )
        .children(move || {
            settings_badge_label(
                I18N.text("ui-cupertino-settings-current-network"),
                CupertinoSymbol::Network,
                teal,
            );
            spacer().modifier(Modifier::new().weight(1.0));
            text("Studio-5G")
                .style(TextStyle::body())
                .color(secondary)
                .single_line(true);
        });
}

#[tessera]
fn display_rows(
    theme: CupertinoTheme,
    theme_mode_state: State<ThemeMode>,
    true_tone: State<bool>,
    brightness: State<f64>,
    grid_columns: State<f64>,
) {
    let mode_idx = match theme_mode_state.get() {
        ThemeMode::Light => 0,
        ThemeMode::Dark => 1,
        ThemeMode::Automatic => 2,
    };
    let yellow = theme.system_yellow();
    let secondary = theme.secondary_label_color();
    let brightness_pct = (brightness.get() * 100.0).round() as i32;
    let cols = grid_columns.get().round() as i32;

    boxed()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .padding_symmetric(Dp::ZERO, Dp(8.0)),
        )
        .children(move || {
            picker(
                mode_idx,
                vec![
                    I18N.text("ui-cupertino-light"),
                    I18N.text("ui-cupertino-dark"),
                    I18N.text("ui-cupertino-settings-automatic"),
                ],
            )
            .style(PickerStyle::Segmented)
            .accessibility_label(I18N.text("ui-cupertino-settings-theme-mode"))
            .on_select(move |index| {
                let next = match index {
                    0 => ThemeMode::Light,
                    1 => ThemeMode::Dark,
                    _ => ThemeMode::Automatic,
                };
                theme_mode_state.set(next);
            })
            .modifier(Modifier::new().fill_max_width());
        });

    if let Some(locale) = I18n::try_current() {
        let lang_idx = usize::from(locale.locale() == langid!("zh-CN"));
        labeled_content(I18N.text("ui-cupertino-language")).content(move || {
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
            .modifier(Modifier::new().width(Dp(180.0)));
        });
    }

    toggle(true_tone.get())
        .style(ToggleStyle::Switch)
        .label(I18N.text("ui-cupertino-settings-true-tone"))
        .icon(move || {
            colored_badge(CupertinoSymbol::SunMax, yellow);
        })
        .on_value_change(move |value| true_tone.set(value))
        .modifier(Modifier::new().fill_max_width());

    column()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .padding_symmetric(Dp::ZERO, Dp(8.0)),
        )
        .children(move || {
            row()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    text(I18N.text("ui-cupertino-settings-brightness"))
                        .style(TextStyle::subheadline())
                        .single_line(true);
                    spacer().modifier(Modifier::new().weight(1.0));
                    text(format!("{brightness_pct}%"))
                        .style(TextStyle::subheadline())
                        .color(secondary)
                        .single_line(true);
                });
            spacer().modifier(Modifier::new().height(Dp(8.0)));
            slider(brightness.get())
                .accessibility_label(I18N.text("ui-cupertino-settings-brightness"))
                .minimum_value_label(move || {
                    cupertino_symbol(CupertinoSymbol::SunMin, Dp(17.0)).color(secondary);
                })
                .maximum_value_label(move || {
                    cupertino_symbol(CupertinoSymbol::SunMax, Dp(18.0)).color(secondary);
                })
                .on_value_change(move |value| brightness.set(value))
                .modifier(Modifier::new().fill_max_width());
        });

    column()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .padding_symmetric(Dp::ZERO, Dp(8.0)),
        )
        .children(move || {
            row()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    text(I18N.text("ui-cupertino-settings-grid-columns"))
                        .style(TextStyle::subheadline())
                        .single_line(true);
                    spacer().modifier(Modifier::new().weight(1.0));
                    text(I18N.format("ui-cupertino-settings-cols", [("count", cols.into())]))
                        .style(TextStyle::subheadline())
                        .color(secondary)
                        .single_line(true);
                });
            spacer().modifier(Modifier::new().height(Dp(8.0)));
            slider(grid_columns.get())
                .range(1.0..=6.0)
                .step(1.0)
                .accessibility_label(I18N.text("ui-cupertino-settings-grid-columns"))
                .on_value_change(move |value| grid_columns.set(value))
                .modifier(Modifier::new().fill_max_width());
        });
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn schedule_rows(
    theme: CupertinoTheme,
    compact: bool,
    env: Option<ShowcaseEnv>,
    local_accent: State<Color>,
    active_accent: Color,
    retry_budget: State<f64>,
    scheduled_date: State<CalendarDate>,
    scheduled_time: State<ClockTime>,
    advanced_expanded: State<bool>,
) {
    let green = theme.system_green();
    let secondary = theme.secondary_label_color();
    let retries = retry_budget.get().round() as i32;
    let retry_title = I18N.text(if compact {
        "ui-cupertino-settings-retry-budget-compact"
    } else {
        "ui-cupertino-settings-retry-budget"
    });
    let quiet_title = I18N.text(if compact {
        "ui-cupertino-settings-quiet-hours-compact"
    } else {
        "ui-cupertino-settings-quiet-hours"
    });

    stepper(retry_budget.get())
        .range(1.0..=10.0)
        .increment(1.0)
        .wraps(false)
        .accessibility_label(I18N.text("ui-cupertino-settings-retry-budget"))
        .label(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    boxed()
                        .modifier(Modifier::new().weight(1.0))
                        .children(move || {
                            settings_badge_label(
                                retry_title.clone(),
                                CupertinoSymbol::Clockwise,
                                green,
                            )
                            .icon_size(Dp(14.0));
                        });
                    spacer().modifier(Modifier::new().width(Dp(8.0)));
                    text(format!("{retries}×"))
                        .style(TextStyle::body())
                        .color(secondary)
                        .single_line(true);
                });
        })
        .on_value_change(move |value| retry_budget.set(value))
        .modifier(Modifier::new().fill_max_width());

    date_picker(scheduled_date.get())
        .label(quiet_title)
        .accessibility_label(I18N.text("ui-cupertino-settings-quiet-hours"))
        .style(DatePickerStyle::Compact)
        .time(scheduled_time.get())
        .on_change(move |date| scheduled_date.set(date))
        .on_time_change(move |time| scheduled_time.set(time))
        .modifier(Modifier::new().fill_max_width());

    color_picker(active_accent)
        .label(I18N.text("ui-cupertino-settings-highlight-tint"))
        .on_change(move |color| match env {
            Some(env) => env.custom_accent.set(Some(color)),
            None => local_accent.set(color),
        })
        .modifier(Modifier::new().fill_max_width());

    disclosure_group(I18N.text("ui-cupertino-settings-diagnostics"))
        .expanded(advanced_expanded.get())
        .on_expanded_change(move |open| advanced_expanded.set(open))
        .modifier(Modifier::new().fill_max_width())
        .content(|| {
            labeled_content(I18N.text("ui-cupertino-settings-gpu-pipeline")).content(|| {
                text("Metal / WebGPU").single_line(true);
            });
            labeled_content(I18N.text("ui-cupertino-settings-stencil-limit")).content(|| {
                text("255").single_line(true);
            });
            boxed()
                .modifier(Modifier::new().padding_symmetric(Dp::ZERO, Dp(6.0)))
                .children(|| {
                    link(
                        I18N.text("ui-cupertino-settings-hig-link"),
                        "https://developer.apple.com/design/human-interface-guidelines",
                    );
                });
        });
}
