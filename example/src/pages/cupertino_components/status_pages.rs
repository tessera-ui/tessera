//! Status HIG specification pages: Progress & Gauges and Content Unavailable empty states.

use tessera_components::{
    alignment::CrossAxisAlignment,
    column::column,
    experiment::cupertino::{
        button::{ButtonStyle, button},
        content_unavailable_view::content_unavailable_view,
        gauge::{GaugeStyle, gauge},
        picker::{PickerStyle, picker},
        progress::{ProgressViewStyle, progress_view},
        slider::slider,
        text::text,
        theme::{CupertinoTheme, TextStyle},
    },
    flow_row::flow_row,
    row::row,
    spacer::spacer,
};
use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{Callback, Dp, Modifier, remember, tessera};

use crate::res::I18N;

use super::{
    CupertinoDestination, ShowcaseEnv,
    article::{
        GuidanceItem, SpecRow, hig_article, hig_card, hig_guidance_pair, hig_platform_note,
        hig_spec_card, hig_stage,
    },
    shared::{CupertinoSymbol, cupertino_symbol, status_pill},
};

fn nav_callbacks(
    env: ShowcaseEnv,
    dest: CupertinoDestination,
) -> (Option<(String, Callback)>, Option<(String, Callback)>) {
    let prev = dest.previous().map(|target| {
        (
            target.title(),
            Callback::new(move || env.open_destination(target)),
        )
    });
    let next = dest.next().map(|target| {
        (
            target.title(),
            Callback::new(move || env.open_destination(target)),
        )
    });
    (prev, next)
}

/// Interactive HIG specification page covering ProgressView and all 5 Gauge styles.
#[tessera]
pub(crate) fn progress_and_gauges_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::ProgressAndGauges;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let value = remember(|| 0.68f64);

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(prev)
    .next_optional(next)
    .playground(move || {
        let current = value.get();
        let pct = (current * 100.0).round() as i32;
        let secondary = theme.secondary_label_color();

        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_card()
                    .title(I18N.text("ui-cupertino-progress-title"))
                    .subtitle(I18N.text("ui-cupertino-progress-subtitle"))
                    .symbol(CupertinoSymbol::Clockwise)
                    .accent(theme.system_orange())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                row().modifier(Modifier::new().fill_max_width()).children(
                                    move || {
                                        text(I18N.text("ui-cupertino-progress-value"))
                                            .style(TextStyle::subheadline_emphasized());
                                        spacer().modifier(Modifier::new().weight(1.0));
                                        text(format!("{pct}%"))
                                            .style(TextStyle::subheadline())
                                            .color(secondary);
                                    },
                                );
                                spacer().modifier(Modifier::new().height(Dp(6.0)));
                                slider(current)
                                    .accessibility_label(I18N.text("ui-cupertino-progress-value"))
                                    .on_value_change(move |v| value.set(v))
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(10.0)));
                                flow_row()
                                    .item_spacing(Dp(8.0))
                                    .line_spacing(Dp(8.0))
                                    .children(move || {
                                        button("-15%").style(ButtonStyle::Bordered).on_click(
                                            move || value.set((value.get() - 0.15).clamp(0.0, 1.0)),
                                        );
                                        button("+15%").style(ButtonStyle::Bordered).on_click(
                                            move || value.set((value.get() + 0.15).clamp(0.0, 1.0)),
                                        );
                                        button(I18N.text("ui-cupertino-reset"))
                                            .style(ButtonStyle::Borderless)
                                            .on_click(move || value.set(0.68));
                                    });
                                spacer().modifier(Modifier::new().height(Dp(14.0)));
                                hig_stage().child(move || {
                                    column()
                                        .modifier(Modifier::new().fill_max_width())
                                        .children(move || {
                                            progress_view()
                                                .value(current)
                                                .style(ProgressViewStyle::Linear)
                                                .label(|| {
                                                    text(I18N.text("ui-cupertino-progress-linear"))
                                                        .style(TextStyle::subheadline());
                                                })
                                                .current_value_label(move || {
                                                    text(format!("{pct}%"))
                                                        .style(TextStyle::caption1())
                                                        .color(secondary);
                                                })
                                                .modifier(Modifier::new().fill_max_width());
                                            spacer().modifier(Modifier::new().height(Dp(16.0)));
                                            flow_row()
                                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                                .item_spacing(Dp(22.0))
                                                .line_spacing(Dp(12.0))
                                                .children(move || {
                                                    progress_view()
                                                        .value(current)
                                                        .style(ProgressViewStyle::Circular)
                                                        .label(|| {
                                                            text(I18N.text(
                                                                "ui-cupertino-progress-determinate",
                                                            ))
                                                            .style(TextStyle::caption1());
                                                        });
                                                    progress_view()
                                                        .style(ProgressViewStyle::Circular)
                                                        .label(|| {
                                                            text(I18N.text(
                                                                "ui-cupertino-progress-spinner",
                                                            ))
                                                            .style(TextStyle::caption1());
                                                        });
                                                });
                                        });
                                });
                            });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-gauges-title"))
                    .subtitle(I18N.text("ui-cupertino-gauges-subtitle"))
                    .symbol(CupertinoSymbol::GaugeDotsNeedle)
                    .accent(theme.system_teal())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                let gradient = vec![
                                    theme.system_green(),
                                    theme.system_yellow(),
                                    theme.system_orange(),
                                ];
                                gauge(current)
                                    .style(GaugeStyle::LinearCapacity)
                                    .title(I18N.text("ui-cupertino-gauge-capacity"))
                                    .gradient(gradient.clone())
                                    .current_value_label(move || {
                                        text(format!("{pct}%")).style(TextStyle::caption1());
                                    })
                                    .minimum_value_label(|| text("0").style(TextStyle::caption2()))
                                    .maximum_value_label(|| {
                                        text("100").style(TextStyle::caption2())
                                    })
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(16.0)));
                                flow_row()
                                    .cross_axis_alignment(CrossAxisAlignment::Center)
                                    .item_spacing(Dp(18.0))
                                    .line_spacing(Dp(14.0))
                                    .modifier(Modifier::new().fill_max_width())
                                    .children(move || {
                                        gauge(current)
                                            .style(GaugeStyle::AccessoryLinear)
                                            .gradient(gradient.clone())
                                            .modifier(Modifier::new().width(Dp(110.0)));
                                        gauge(current)
                                            .style(GaugeStyle::AccessoryLinearCapacity)
                                            .gradient(gradient.clone())
                                            .modifier(Modifier::new().width(Dp(110.0)));
                                        gauge(current)
                                            .style(GaugeStyle::AccessoryCircular)
                                            .gradient(gradient.clone())
                                            .current_value_label(move || {
                                                text(format!("{pct}")).style(TextStyle::caption1());
                                            });
                                        gauge(current)
                                            .style(GaugeStyle::AccessoryCircularCapacity)
                                            .gradient(gradient)
                                            .current_value_label(move || {
                                                text(format!("{pct}%"))
                                                    .style(TextStyle::caption1());
                                            });
                                    });
                            });
                    });
            });
    })
    .guidelines(move || {
        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_guidance_pair(
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-progress-do-1-title"),
                        I18N.text("ui-cupertino-guide-progress-do-1-body"),
                    )],
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-progress-dont-1-title"),
                        I18N.text("ui-cupertino-guide-progress-dont-1-body"),
                    )],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-progress-touch"),
                    I18N.text("ui-cupertino-platform-progress-desktop"),
                    compact,
                );
            });
    })
    .accessibility(move || {
        hig_spec_card(
            I18N.text("ui-cupertino-spec-title"),
            vec![
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-role"),
                    "Role::ProgressIndicator / Meter",
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-value"),
                    I18N.text("ui-cupertino-spec-progress-value"),
                ),
            ],
        );
    });
}

/// Interactive HIG specification page for ContentUnavailableView empty and recovery states.
#[tessera]
pub(crate) fn content_unavailable_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::ContentUnavailable;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let preset = remember(|| 0usize);
    let recovery_hits = remember(|| 0u32);

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(prev)
    .next_optional(next)
    .playground(move || {
        let mode = preset.get();
        let (title, desc, action_label, icon) = match mode {
            1 => (
                I18N.text("ui-cupertino-empty-offline-title"),
                I18N.text("ui-cupertino-empty-offline-desc"),
                I18N.text("ui-cupertino-empty-retry"),
                CupertinoSymbol::Wifi,
            ),
            2 => (
                I18N.text("ui-cupertino-empty-library-title"),
                I18N.text("ui-cupertino-empty-library-desc"),
                I18N.text("ui-cupertino-empty-create"),
                CupertinoSymbol::Tray,
            ),
            _ => (
                I18N.text("ui-cupertino-no-results"),
                I18N.text("ui-cupertino-no-results-description"),
                I18N.text("ui-cupertino-clear-search"),
                CupertinoSymbol::SparkleMagnifyingGlass,
            ),
        };
        let hits = recovery_hits.get();

        hig_card()
            .title(I18N.text("ui-cupertino-content-unavailable"))
            .subtitle(I18N.text("ui-cupertino-content-unavailable-description"))
            .symbol(CupertinoSymbol::SparkleMagnifyingGlass)
            .accent(theme.system_orange())
            .child(move || {
                column()
                    .modifier(Modifier::new().fill_max_width())
                    .children(move || {
                        picker(
                            mode,
                            vec![
                                I18N.text("ui-cupertino-empty-preset-search"),
                                I18N.text("ui-cupertino-empty-preset-offline"),
                                I18N.text("ui-cupertino-empty-preset-library"),
                            ],
                        )
                        .style(PickerStyle::Segmented)
                        .accessibility_label(I18N.text("ui-cupertino-content-unavailable"))
                        .on_select(move |idx| preset.set(idx))
                        .modifier(Modifier::new().fill_max_width());
                        spacer().modifier(Modifier::new().height(Dp(12.0)));
                        status_pill(
                            I18N.format(
                                "ui-cupertino-activations",
                                [("count", i32::try_from(hits).unwrap_or(0).into())],
                            ),
                            theme.system_orange(),
                        );
                        spacer().modifier(Modifier::new().height(Dp(14.0)));
                        hig_stage().child(move || {
                            content_unavailable_view(title.clone())
                                .icon(move || {
                                    cupertino_symbol(icon, Dp(42.0))
                                        .color(theme.secondary_label_color());
                                })
                                .description(desc.clone())
                                .actions(move || {
                                    button(action_label.clone())
                                        .style(ButtonStyle::BorderedProminent)
                                        .on_click(move || {
                                            recovery_hits.set(recovery_hits.get() + 1)
                                        });
                                })
                                .modifier(Modifier::new().fill_max_width().height(Dp(230.0)));
                        });
                    });
            });
    })
    .guidelines(move || {
        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_guidance_pair(
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-empty-do-1-title"),
                        I18N.text("ui-cupertino-guide-empty-do-1-body"),
                    )],
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-empty-dont-1-title"),
                        I18N.text("ui-cupertino-guide-empty-dont-1-body"),
                    )],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-empty-touch"),
                    I18N.text("ui-cupertino-platform-empty-desktop"),
                    compact,
                );
            });
    })
    .accessibility(move || {
        hig_spec_card(
            I18N.text("ui-cupertino-spec-title"),
            vec![SpecRow::new(
                I18N.text("ui-cupertino-spec-focus"),
                I18N.text("ui-cupertino-spec-empty-focus"),
            )],
        );
    });
}
