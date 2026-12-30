//! Selection & Input HIG specification pages: Toggles, Pickers, and Sliders & Steppers.

use tessera_components::{
    alignment::CrossAxisAlignment,
    column::column,
    experiment::cupertino::{
        divider::divider,
        form::{FormStyle, form, form_section},
        picker::{PickerStyle, picker},
        slider::slider,
        stepper::stepper,
        text::text,
        theme::{ControlSize, CupertinoTheme, TextStyle},
        toggle::{ToggleStyle, toggle},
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

/// Interactive HIG specification page for switches, checkboxes, mixed states, and button toggles.
#[tessera]
pub(crate) fn toggles_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::Toggles;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let auto_on = remember(|| true);
    let wifi_on = remember(|| true);
    let sync_desktop = remember(|| true);
    let sync_docs = remember(|| false);
    let bold_on = remember(|| true);

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(prev)
    .next_optional(next)
    .playground(move || {
        let all_on = sync_desktop.get() && sync_docs.get();
        let mixed = sync_desktop.get() != sync_docs.get();

        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_card()
                    .title(I18N.text("ui-cupertino-toggles-styles-title"))
                    .subtitle(I18N.text("ui-cupertino-toggles-styles-subtitle"))
                    .symbol(CupertinoSymbol::CheckCircle)
                    .accent(theme.system_green())
                    .child(move || {
                        form().style(FormStyle::Grouped).content(move || {
                            form_section().content(move || {
                                toggle(auto_on.get())
                                    .style(ToggleStyle::Automatic)
                                    .label(I18N.text("ui-cupertino-toggle-automatic"))
                                    .on_value_change(move |v| auto_on.set(v))
                                    .modifier(Modifier::new().fill_max_width());
                                toggle(wifi_on.get())
                                    .style(ToggleStyle::Switch)
                                    .label(I18N.text("ui-cupertino-toggle-switch"))
                                    .on_value_change(move |v| wifi_on.set(v))
                                    .modifier(Modifier::new().fill_max_width());
                                toggle(false)
                                    .style(ToggleStyle::Switch)
                                    .enabled(false)
                                    .label(I18N.text("ui-cupertino-disabled"))
                                    .modifier(Modifier::new().fill_max_width());
                            });
                        });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-toggles-checkbox-title"))
                    .subtitle(I18N.text("ui-cupertino-toggles-checkbox-subtitle"))
                    .symbol(CupertinoSymbol::ListIndent)
                    .accent(theme.system_indigo())
                    .child(move || {
                        hig_stage().child(move || {
                            column()
                                .modifier(Modifier::new().fill_max_width())
                                .children(move || {
                                    toggle(all_on)
                                        .mixed(mixed)
                                        .style(ToggleStyle::Checkbox)
                                        .label(I18N.text("ui-cupertino-toggle-sync-all"))
                                        .on_value_change(move |next_val| {
                                            sync_desktop.set(next_val);
                                            sync_docs.set(next_val);
                                        });
                                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                                    divider();
                                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                                    column()
                                        .modifier(
                                            Modifier::new().padding_symmetric(Dp(20.0), Dp::ZERO),
                                        )
                                        .children(move || {
                                            toggle(sync_desktop.get())
                                                .style(ToggleStyle::Checkbox)
                                                .label(I18N.text("ui-cupertino-toggle-desktop"))
                                                .on_value_change(move |v| sync_desktop.set(v));
                                            spacer().modifier(Modifier::new().height(Dp(6.0)));
                                            toggle(sync_docs.get())
                                                .style(ToggleStyle::Checkbox)
                                                .label(I18N.text("ui-cupertino-toggle-docs"))
                                                .on_value_change(move |v| sync_docs.set(v));
                                        });
                                    spacer().modifier(Modifier::new().height(Dp(12.0)));
                                    toggle(bold_on.get())
                                        .style(ToggleStyle::Button)
                                        .label(I18N.text("ui-cupertino-toggle-button"))
                                        .on_value_change(move |v| bold_on.set(v));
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
                    vec![
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-toggles-do-1-title"),
                            I18N.text("ui-cupertino-guide-toggles-do-1-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-toggles-do-2-title"),
                            I18N.text("ui-cupertino-guide-toggles-do-2-body"),
                        ),
                    ],
                    vec![
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-toggles-dont-1-title"),
                            I18N.text("ui-cupertino-guide-toggles-dont-1-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-toggles-dont-2-title"),
                            I18N.text("ui-cupertino-guide-toggles-dont-2-body"),
                        ),
                    ],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-toggles-touch"),
                    I18N.text("ui-cupertino-platform-toggles-desktop"),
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
                    "Role::Switch / CheckBox / ToggleButton",
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-mixed"),
                    I18N.text("ui-cupertino-spec-toggles-mixed"),
                ),
            ],
        );
    });
}

/// Interactive HIG specification page covering all Cupertino picker styles.
#[tessera]
pub(crate) fn pickers_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::Pickers;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let selected = remember(|| 1usize);

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(prev)
    .next_optional(next)
    .playground(move || {
        let options = vec![
            I18N.text("ui-cupertino-preview-day"),
            I18N.text("ui-cupertino-preview-week"),
            I18N.text("ui-cupertino-preview-month"),
        ];
        let idx = selected.get();
        let active_label = options.get(idx).cloned().unwrap_or_default();

        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_card()
                    .title(I18N.text("ui-cupertino-pickers-styles-title"))
                    .subtitle(I18N.text("ui-cupertino-pickers-styles-subtitle"))
                    .symbol(CupertinoSymbol::CapsuleHalf)
                    .accent(theme.system_indigo())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                status_pill(active_label.clone(), theme.system_indigo());
                                spacer().modifier(Modifier::new().height(Dp(14.0)));
                                picker(idx, options.clone())
                                    .style(PickerStyle::Segmented)
                                    .accessibility_label("Segmented Picker")
                                    .on_select(move |v| selected.set(v))
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(14.0)));
                                picker(idx, options.clone())
                                    .style(PickerStyle::FloatingCapsule)
                                    .accessibility_label("Floating Capsule Picker")
                                    .on_select(move |v| selected.set(v))
                                    .modifier(Modifier::new().fill_max_width().height(Dp(38.0)));
                                spacer().modifier(Modifier::new().height(Dp(14.0)));
                                let flow_options = options.clone();
                                flow_row()
                                    .cross_axis_alignment(CrossAxisAlignment::Center)
                                    .item_spacing(Dp(14.0))
                                    .line_spacing(Dp(12.0))
                                    .modifier(Modifier::new().fill_max_width())
                                    .children(move || {
                                        picker(idx, flow_options.clone())
                                            .style(PickerStyle::Menu)
                                            .accessibility_label("Menu Picker")
                                            .on_select(move |v| selected.set(v));
                                        picker(idx, flow_options.clone())
                                            .style(PickerStyle::PopUpButton)
                                            .accessibility_label("Pop-Up Picker")
                                            .on_select(move |v| selected.set(v));
                                        picker(idx, flow_options.clone())
                                            .style(PickerStyle::Palette)
                                            .accessibility_label("Palette Picker")
                                            .on_select(move |v| selected.set(v));
                                    });
                                spacer().modifier(Modifier::new().height(Dp(16.0)));
                                hig_stage().child(move || {
                                    picker(idx, options.clone())
                                        .style(PickerStyle::RadioGroup)
                                        .accessibility_label("Radio Group Picker")
                                        .on_select(move |v| selected.set(v));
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
                        I18N.text("ui-cupertino-guide-pickers-do-1-title"),
                        I18N.text("ui-cupertino-guide-pickers-do-1-body"),
                    )],
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-pickers-dont-1-title"),
                        I18N.text("ui-cupertino-guide-pickers-dont-1-body"),
                    )],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-pickers-touch"),
                    I18N.text("ui-cupertino-platform-pickers-desktop"),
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
                    "Role::RadioButton / ComboBox / PopUpButton",
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-keyboard"),
                    I18N.text("ui-cupertino-spec-pickers-keys"),
                ),
            ],
        );
    });
}

/// Interactive HIG specification page for continuous/stepped sliders, tick marks, and steppers.
#[tessera]
pub(crate) fn sliders_and_steppers_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::SlidersAndSteppers;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let brightness = remember(|| 0.62f64);
    let glass_ticks = remember(|| 0.50f64);
    let rating = remember(|| 3.0f64);
    let is_dragging = remember(|| false);
    let count = remember(|| 4.0f64);
    let fractional = remember(|| 1.5f64);

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(prev)
    .next_optional(next)
    .playground(move || {
        let secondary = theme.secondary_label_color();
        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_card()
                    .title(I18N.text("ui-cupertino-sliders-title"))
                    .subtitle(I18N.text("ui-cupertino-sliders-subtitle"))
                    .symbol(CupertinoSymbol::SliderGrid)
                    .accent(theme.system_indigo())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                row().modifier(Modifier::new().fill_max_width()).children(
                                    move || {
                                        text(I18N.text("ui-cupertino-slider-continuous"))
                                            .style(TextStyle::subheadline_emphasized());
                                        spacer().modifier(Modifier::new().weight(1.0));
                                        text(format!(
                                            "{}%",
                                            (brightness.get() * 100.0).round() as i32
                                        ))
                                        .style(TextStyle::subheadline())
                                        .color(secondary);
                                    },
                                );
                                spacer().modifier(Modifier::new().height(Dp(6.0)));
                                slider(brightness.get())
                                    .accessibility_label(
                                        I18N.text("ui-cupertino-slider-continuous"),
                                    )
                                    .minimum_value_label(move || {
                                        cupertino_symbol(CupertinoSymbol::SunMin, Dp(17.0))
                                            .color(secondary);
                                    })
                                    .maximum_value_label(move || {
                                        cupertino_symbol(CupertinoSymbol::SunMax, Dp(18.0))
                                            .color(secondary);
                                    })
                                    .on_value_change(move |v| brightness.set(v))
                                    .on_editing_changed(move |active| is_dragging.set(active))
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(14.0)));
                                row().modifier(Modifier::new().fill_max_width()).children(
                                    move || {
                                        text(I18N.text("ui-cupertino-slider-ticks-only"))
                                            .style(TextStyle::subheadline_emphasized());
                                        spacer().modifier(Modifier::new().weight(1.0));
                                        status_pill(
                                            I18N.text(if is_dragging.get() {
                                                "ui-cupertino-slider-editing"
                                            } else {
                                                "ui-cupertino-slider-idle"
                                            }),
                                            if is_dragging.get() {
                                                theme.system_blue()
                                            } else {
                                                theme.secondary_label_color()
                                            },
                                        );
                                    },
                                );
                                spacer().modifier(Modifier::new().height(Dp(6.0)));
                                slider(glass_ticks.get())
                                    .tick_marks(3)
                                    .accessibility_label(
                                        I18N.text("ui-cupertino-slider-ticks-only"),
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
                                    .on_value_change(move |v| glass_ticks.set(v))
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(14.0)));
                                row().modifier(Modifier::new().fill_max_width()).children(
                                    move || {
                                        text(I18N.text("ui-cupertino-slider-stepped"))
                                            .style(TextStyle::subheadline_emphasized());
                                        spacer().modifier(Modifier::new().weight(1.0));
                                        text(format!("{:.0} / 5", rating.get()))
                                            .style(TextStyle::subheadline())
                                            .color(secondary);
                                    },
                                );
                                spacer().modifier(Modifier::new().height(Dp(6.0)));
                                slider(rating.get())
                                    .range(1.0..=5.0)
                                    .step(1.0)
                                    .accessibility_label(I18N.text("ui-cupertino-slider-stepped"))
                                    .on_value_change(move |v| rating.set(v))
                                    .modifier(Modifier::new().fill_max_width());
                            });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-steppers-title"))
                    .subtitle(I18N.text("ui-cupertino-steppers-subtitle"))
                    .symbol(CupertinoSymbol::SortArrows)
                    .accent(theme.system_teal())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                stepper(count.get())
                                    .range(0.0..=10.0)
                                    .wraps(true)
                                    .label(move || {
                                        text(I18N.format(
                                            "ui-cupertino-stepper-count",
                                            [("count", (count.get().round() as i32).into())],
                                        ))
                                        .style(TextStyle::body());
                                    })
                                    .on_value_change(move |v| count.set(v))
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(12.0)));
                                stepper(fractional.get())
                                    .range(0.0..=5.0)
                                    .increment(0.5)
                                    .control_size(ControlSize::Small)
                                    .label(move || {
                                        text(format!("{:.1}×", fractional.get()))
                                            .style(TextStyle::body());
                                    })
                                    .on_value_change(move |v| fractional.set(v))
                                    .modifier(Modifier::new().fill_max_width());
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
                        I18N.text("ui-cupertino-guide-sliders-do-1-title"),
                        I18N.text("ui-cupertino-guide-sliders-do-1-body"),
                    )],
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-sliders-dont-1-title"),
                        I18N.text("ui-cupertino-guide-sliders-dont-1-body"),
                    )],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-sliders-touch"),
                    I18N.text("ui-cupertino-platform-sliders-desktop"),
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
                    "Role::Slider / SpinButton",
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-keyboard"),
                    I18N.text("ui-cupertino-spec-sliders-keys"),
                ),
            ],
        );
    });
}
