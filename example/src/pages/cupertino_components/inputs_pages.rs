//! Inputs HIG specification pages: Text Fields & Search and Date & Color Pickers.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        button::{ButtonStyle, button},
        color_picker::color_picker,
        date_picker::{CalendarDate, ClockTime, DatePickerStyle, date_picker},
        divider::divider,
        form::{FormStyle, form, form_section, labeled_content},
        picker::{PickerStyle, picker},
        searchable::searchable,
        text::text,
        text_field::{TextFieldStyle, search_field, secure_field, text_editor, text_field},
        theme::{CupertinoTheme, TextStyle},
    },
    flow_row::flow_row,
    modifier::ModifierExt as _,
    row::row,
    shape_def::Shape,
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

/// Interactive HIG specification page for text fields, secure fields, editors, and searchable bars.
#[tessera]
pub(crate) fn text_fields_and_search_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::TextFieldsAndSearch;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let query = remember(|| String::from("glass"));
    let scope = remember(|| 0usize);
    let tokens = remember(|| vec![String::from("SwiftUI")]);
    let field_text = remember(|| String::from("Cupertino 27"));
    let password = remember(|| String::from("secret-pass"));
    let editor_text = remember(|| I18N.text("ui-cupertino-inputs-initial-notes"));
    let search_bar_text = remember(String::new);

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
        let active_query = query.get();
        let active_scope = scope.get();
        let catalog = [
            ("Liquid Glass", 3),
            ("GlassButtonStyle", 1),
            ("NavigationSplitView", 2),
            ("Slider Tick Marks", 1),
            ("Inset Grouped List", 2),
            ("Reduce Transparency", 3),
        ];

        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_card()
                    .title(I18N.text("ui-cupertino-inputs-searchable-title"))
                    .subtitle(I18N.text("ui-cupertino-inputs-searchable-subtitle"))
                    .symbol(CupertinoSymbol::SearchCircleFill)
                    .accent(theme.system_purple())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                searchable(active_query.clone())
                                    .prompt(I18N.text("ui-cupertino-gallery-search-placeholder"))
                                    .tokens(tokens.get())
                                    .on_tokens_change(move |next_tokens| tokens.set(next_tokens))
                                    .scopes(vec![
                                        I18N.text("ui-cupertino-scope-all"),
                                        I18N.text("ui-cupertino-scope-controls"),
                                        I18N.text("ui-cupertino-scope-layout"),
                                        I18N.text("ui-cupertino-scope-materials"),
                                    ])
                                    .scope(active_scope)
                                    .suggestions(vec![
                                        "Liquid Glass".into(),
                                        "NavigationSplitView".into(),
                                        "Reduce Transparency".into(),
                                    ])
                                    .on_change(move |next_q| query.set(next_q))
                                    .on_scope_change(move |idx| scope.set(idx))
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(12.0)));
                                hig_stage().child(move || {
                                    let lowered = active_query.trim().to_lowercase();
                                    column()
                                        .modifier(Modifier::new().fill_max_width())
                                        .children(move || {
                                            let mut shown = 0usize;
                                            for (entry, entry_scope) in catalog {
                                                if active_scope != 0 && entry_scope != active_scope
                                                {
                                                    continue;
                                                }
                                                if !lowered.is_empty()
                                                    && !entry.to_lowercase().contains(&lowered)
                                                {
                                                    continue;
                                                }
                                                if shown > 0 {
                                                    spacer()
                                                        .modifier(Modifier::new().height(Dp(6.0)));
                                                    divider();
                                                    spacer()
                                                        .modifier(Modifier::new().height(Dp(6.0)));
                                                }
                                                shown += 1;
                                                row()
                                                    .cross_axis_alignment(
                                                        CrossAxisAlignment::Center,
                                                    )
                                                    .children(move || {
                                                        cupertino_symbol(
                                                            CupertinoSymbol::MagnifyingGlass,
                                                            Dp(13.5),
                                                        )
                                                        .color(secondary);
                                                        spacer().modifier(
                                                            Modifier::new().width(Dp(8.0)),
                                                        );
                                                        text(entry).style(TextStyle::subheadline());
                                                    });
                                            }
                                            if shown == 0 {
                                                text(I18N.text("ui-cupertino-no-results"))
                                                    .style(TextStyle::subheadline())
                                                    .color(secondary);
                                            }
                                        });
                                });
                            });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-inputs-fields-title"))
                    .subtitle(I18N.text("ui-cupertino-inputs-fields-subtitle"))
                    .symbol(CupertinoSymbol::CursorIBeam)
                    .accent(theme.system_indigo())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                text_field()
                                    .style(TextFieldStyle::RoundedBorder)
                                    .placeholder(I18N.text("ui-cupertino-full-name"))
                                    .initial_text(field_text.get())
                                    .accessibility_label(I18N.text("ui-cupertino-full-name"))
                                    .on_change(move |next_val: String| {
                                        field_text.set(next_val.clone());
                                        next_val
                                    })
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(10.0)));
                                text_field()
                                    .style(TextFieldStyle::SquareBorder)
                                    .placeholder(I18N.text("ui-cupertino-style-square"))
                                    .accessibility_label(I18N.text("ui-cupertino-style-square"))
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(10.0)));
                                secure_field()
                                    .placeholder(I18N.text("ui-cupertino-password"))
                                    .initial_text(password.get())
                                    .accessibility_label(I18N.text("ui-cupertino-password"))
                                    .on_change(move |next_val: String| {
                                        password.set(next_val.clone());
                                        next_val
                                    })
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(10.0)));
                                search_field()
                                    .placeholder(
                                        I18N.text("ui-cupertino-gallery-search-placeholder"),
                                    )
                                    .initial_text(search_bar_text.get())
                                    .accessibility_label(
                                        I18N.text("ui-cupertino-gallery-search-label"),
                                    )
                                    .on_change(move |next_val: String| {
                                        search_bar_text.set(next_val.clone());
                                        next_val
                                    })
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(10.0)));
                                text_field()
                                    .style(TextFieldStyle::RoundedBorder)
                                    .initial_text(I18N.text("ui-cupertino-readonly-sample"))
                                    .read_only(true)
                                    .accessibility_label(I18N.text("ui-cupertino-readonly-sample"))
                                    .modifier(Modifier::new().fill_max_width());
                            });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-notes"))
                    .symbol(CupertinoSymbol::DocText)
                    .accent(theme.system_teal())
                    .child(move || {
                        let chars = editor_text.with(|s| s.chars().count());
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                text_editor()
                                    .initial_text(editor_text.get())
                                    .min_height(Dp(110.0))
                                    .accessibility_label(I18N.text("ui-cupertino-notes"))
                                    .on_change(move |next_val: String| {
                                        editor_text.set(next_val.clone());
                                        next_val
                                    })
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(8.0)));
                                row().modifier(Modifier::new().fill_max_width()).children(
                                    move || {
                                        spacer().modifier(Modifier::new().weight(1.0));
                                        text(I18N.format(
                                            "ui-cupertino-char-count",
                                            [("count", i32::try_from(chars).unwrap_or(0).into())],
                                        ))
                                        .style(TextStyle::caption1())
                                        .color(secondary);
                                    },
                                );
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
                        I18N.text("ui-cupertino-guide-inputs-do-1-title"),
                        I18N.text("ui-cupertino-guide-inputs-do-1-body"),
                    )],
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-inputs-dont-1-title"),
                        I18N.text("ui-cupertino-guide-inputs-dont-1-body"),
                    )],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-inputs-touch"),
                    I18N.text("ui-cupertino-platform-inputs-desktop"),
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
                    "Role::TextInput / PasswordInput / SearchBox",
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-privacy"),
                    I18N.text("ui-cupertino-spec-inputs-privacy"),
                ),
            ],
        );
    });
}

/// Interactive HIG specification page for DatePicker styles and ColorPicker swatch controls.
#[tessera]
pub(crate) fn date_and_color_pickers_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::DateAndColorPickers;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let date = remember(|| CalendarDate {
        year: 2026,
        month: 12,
        day: 30,
    });
    let time = remember(|| ClockTime {
        hour: 10,
        minute: 30,
    });
    let style_idx = remember(|| 0usize);
    let picked_color = remember(|| theme.system_indigo());

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(prev)
    .next_optional(next)
    .playground(move || {
        let current_date = date.get();
        let current_time = time.get();
        let picker_style = match style_idx.get() {
            1 => DatePickerStyle::Field,
            2 => DatePickerStyle::StepperField,
            3 => DatePickerStyle::Graphical,
            _ => DatePickerStyle::Compact,
        };
        let swatch = picked_color.get();

        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_card()
                    .title(I18N.text("ui-cupertino-date-pickers"))
                    .subtitle(I18N.text("ui-cupertino-date-pickers-description"))
                    .symbol(CupertinoSymbol::Clock)
                    .accent(theme.system_orange())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                picker(
                                    style_idx.get(),
                                    vec![
                                        I18N.text("ui-cupertino-style-compact"),
                                        I18N.text("ui-cupertino-style-field"),
                                        I18N.text("ui-cupertino-style-stepper-field"),
                                        I18N.text("ui-cupertino-style-graphical"),
                                    ],
                                )
                                .style(PickerStyle::Segmented)
                                .accessibility_label(I18N.text("ui-cupertino-date-pickers"))
                                .on_select(move |idx| style_idx.set(idx))
                                .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(12.0)));
                                status_pill(
                                    format!(
                                        "{:04}-{:02}-{:02} · {:02}:{:02}",
                                        current_date.year,
                                        current_date.month,
                                        current_date.day,
                                        current_time.hour,
                                        current_time.minute
                                    ),
                                    theme.system_indigo(),
                                );
                                spacer().modifier(Modifier::new().height(Dp(14.0)));
                                hig_stage().child(move || {
                                    date_picker(current_date)
                                        .style(picker_style)
                                        .time(current_time)
                                        .label(I18N.text("ui-cupertino-schedule-label"))
                                        .on_change(move |next_date| date.set(next_date))
                                        .on_time_change(move |next_time| time.set(next_time));
                                });
                            });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-color-pickers"))
                    .subtitle(I18N.text("ui-cupertino-color-pickers-description"))
                    .symbol(CupertinoSymbol::Paintbrush)
                    .accent(theme.system_pink())
                    .child(move || {
                        form().style(FormStyle::Grouped).content(move || {
                            form_section().content(move || {
                                labeled_content(I18N.text("ui-cupertino-color-sample")).content(
                                    move || {
                                        color_picker(swatch)
                                            .label(I18N.text("ui-cupertino-color-sample"))
                                            .on_change(move |next_color| {
                                                picked_color.set(next_color)
                                            });
                                    },
                                );
                            });
                        });
                        spacer().modifier(Modifier::new().height(Dp(12.0)));
                        flow_row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .item_spacing(Dp(12.0))
                            .line_spacing(Dp(10.0))
                            .children(move || {
                                boxed()
                                    .alignment(Alignment::Center)
                                    .modifier(
                                        Modifier::new()
                                            .size(Dp(84.0), Dp(34.0))
                                            .background_with_shape(
                                                swatch,
                                                Shape::continuous_rounded_rectangle(Dp(10.0)),
                                            ),
                                    )
                                    .children(|| {
                                        text("Sample")
                                            .style(TextStyle::subheadline_emphasized())
                                            .color(tessera_ui::Color::WHITE)
                                            .single_line(true);
                                    });
                                button(I18N.text("ui-cupertino-apply-accent"))
                                    .style(ButtonStyle::BorderedProminent)
                                    .on_click(move || env.custom_accent.set(Some(swatch)));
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
                        I18N.text("ui-cupertino-guide-date-do-1-title"),
                        I18N.text("ui-cupertino-guide-date-do-1-body"),
                    )],
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-date-dont-1-title"),
                        I18N.text("ui-cupertino-guide-date-dont-1-body"),
                    )],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-date-touch"),
                    I18N.text("ui-cupertino-platform-date-desktop"),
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
                    "Role::DatePicker / ColorWell",
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-keyboard"),
                    I18N.text("ui-cupertino-spec-date-keys"),
                ),
            ],
        );
    });
}
