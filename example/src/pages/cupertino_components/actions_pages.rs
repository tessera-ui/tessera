//! Menus & Actions HIG specification pages: Buttons/ControlGroups/Links and Menus/ContextMenus.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        button::{ButtonRole, ButtonStyle, button},
        control_group::control_group,
        help_link::help_link,
        label::{LabelStyle, label},
        link::link,
        menu::{context_menu, menu, menu_divider, menu_item, menu_section},
        picker::{PickerStyle, picker},
        text::text,
        theme::{ControlSize, CupertinoTheme, TextStyle},
        toggle::{ToggleStyle, toggle},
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

/// Interactive HIG specification page for buttons, roles, control groups, labels, and links.
#[tessera]
pub(crate) fn buttons_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::Buttons;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let size_idx = remember(|| 2usize);
    let enabled = remember(|| true);
    let show_icon = remember(|| true);
    let click_count = remember(|| 0u32);
    let favorite_on = remember(|| true);

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(prev)
    .next_optional(next)
    .playground(move || {
        let control_size = match size_idx.get() {
            0 => ControlSize::Mini,
            1 => ControlSize::Small,
            3 => ControlSize::Large,
            4 => ControlSize::ExtraLarge,
            _ => ControlSize::Regular,
        };
        let is_enabled = enabled.get();
        let with_icon = show_icon.get();
        let count = click_count.get();

        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_card()
                    .title(I18N.text("ui-cupertino-buttons-styles-title"))
                    .subtitle(I18N.text("ui-cupertino-buttons-styles-subtitle"))
                    .symbol(CupertinoSymbol::CapsuleFill)
                    .accent(theme.system_blue())
                    .child(move || {
                        column().modifier(Modifier::new().fill_max_width()).children(move || {
                            picker(
                                size_idx.get(),
                                vec![
                                    "Mini".into(),
                                    "Small".into(),
                                    "Regular".into(),
                                    "Large".into(),
                                    "XL".into(),
                                ],
                            )
                            .style(PickerStyle::Segmented)
                            .accessibility_label(I18N.text("ui-cupertino-control-size"))
                            .on_select(move |idx| size_idx.set(idx))
                            .modifier(Modifier::new().fill_max_width());
                            spacer().modifier(Modifier::new().height(Dp(12.0)));
                            flow_row()
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .item_spacing(Dp(16.0))
                                .line_spacing(Dp(8.0))
                                .modifier(Modifier::new().fill_max_width())
                                .children(move || {
                                    toggle(is_enabled)
                                        .label(I18N.text("ui-cupertino-enabled"))
                                        .on_value_change(move |v| enabled.set(v));
                                    toggle(with_icon)
                                        .label(I18N.text("ui-cupertino-show-icon"))
                                        .on_value_change(move |v| show_icon.set(v));
                                    status_pill(
                                        I18N.format(
                                            "ui-cupertino-activations",
                                            [("count", i32::try_from(count).unwrap_or(0).into())],
                                        ),
                                        theme.system_blue(),
                                    );
                                });
                            spacer().modifier(Modifier::new().height(Dp(14.0)));
                            hig_stage().child(move || {
                                flow_row()
                                    .cross_axis_alignment(CrossAxisAlignment::Center)
                                    .item_spacing(Dp(12.0))
                                    .line_spacing(Dp(12.0))
                                    .modifier(Modifier::new().fill_max_width())
                                    .children(move || {
                                        for (label_text, style) in [
                                            ("Glass Prominent", ButtonStyle::GlassProminent),
                                            ("Glass", ButtonStyle::Glass),
                                            ("Bordered Prominent", ButtonStyle::BorderedProminent),
                                            ("Bordered", ButtonStyle::Bordered),
                                            ("Borderless", ButtonStyle::Borderless),
                                            ("Plain", ButtonStyle::Plain),
                                            ("Automatic", ButtonStyle::Automatic),
                                        ] {
                                            let btn = button(label_text)
                                                .style(style)
                                                .control_size(control_size)
                                                .enabled(is_enabled)
                                                .on_click(move || {
                                                    click_count.set(click_count.get() + 1)
                                                });
                                            if with_icon {
                                                btn.icon(|| {
                                                    cupertino_symbol(
                                                        CupertinoSymbol::Sparkles,
                                                        Dp(15.0),
                                                    );
                                                });
                                            }
                                        }
                                    });
                            });
                        });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-buttons-roles-title"))
                    .subtitle(I18N.text("ui-cupertino-buttons-roles-subtitle"))
                    .symbol(CupertinoSymbol::WarningTriangle)
                    .accent(theme.system_red())
                    .child(move || {
                        flow_row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .item_spacing(Dp(12.0))
                            .line_spacing(Dp(10.0))
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                button(I18N.text("ui-cupertino-role-primary"))
                                    .style(ButtonStyle::BorderedProminent)
                                    .default_action(true)
                                    .on_click(move || click_count.set(click_count.get() + 1));
                                button(I18N.text("ui-cupertino-cancel"))
                                    .style(ButtonStyle::Bordered)
                                    .role(ButtonRole::Cancel)
                                    .on_click(|| {});
                                button(I18N.text("ui-cupertino-delete"))
                                    .style(ButtonStyle::Bordered)
                                    .role(ButtonRole::Destructive)
                                    .icon(|| {
                                        cupertino_symbol(CupertinoSymbol::Trash, Dp(14.5));
                                    })
                                    .on_click(|| {});
                                toggle(favorite_on.get())
                                    .style(ToggleStyle::Button)
                                    .label(I18N.text("ui-cupertino-favorites"))
                                    .on_value_change(move |v| favorite_on.set(v));
                            });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-control-groups-title"))
                    .subtitle(I18N.text("ui-cupertino-control-groups-subtitle"))
                    .symbol(CupertinoSymbol::HandTap)
                    .accent(theme.system_indigo())
                    .child(move || {
                        flow_row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .item_spacing(Dp(16.0))
                            .line_spacing(Dp(12.0))
                            .modifier(Modifier::new().fill_max_width())
                            .children(|| {
                                control_group().content(|| {
                                    button(I18N.text("ui-cupertino-preview-day"))
                                        .on_click(|| {});
                                    button(I18N.text("ui-cupertino-preview-week"))
                                        .on_click(|| {});
                                    button(I18N.text("ui-cupertino-export")).on_click(|| {});
                                });
                                label(I18N.text("ui-cupertino-style-title-and-icon"))
                                    .style(LabelStyle::TitleAndIcon)
                                    .icon(|| {
                                        cupertino_symbol(CupertinoSymbol::Bookmark, Dp(15.0));
                                    });
                                label(I18N.text("ui-cupertino-style-icon-only"))
                                    .style(LabelStyle::IconOnly)
                                    .icon(|| {
                                        cupertino_symbol(CupertinoSymbol::Bookmark, Dp(16.0));
                                    });
                                link(
                                    I18N.text("ui-cupertino-hig-link"),
                                    "https://developer.apple.com/design/human-interface-guidelines/",
                                );
                                help_link()
                                    .accessibility_label(I18N.text("ui-cupertino-help-link"));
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
                            I18N.text("ui-cupertino-guide-buttons-do-1-title"),
                            I18N.text("ui-cupertino-guide-buttons-do-1-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-buttons-do-2-title"),
                            I18N.text("ui-cupertino-guide-buttons-do-2-body"),
                        ),
                    ],
                    vec![
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-buttons-dont-1-title"),
                            I18N.text("ui-cupertino-guide-buttons-dont-1-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-buttons-dont-2-title"),
                            I18N.text("ui-cupertino-guide-buttons-dont-2-body"),
                        ),
                    ],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-buttons-touch"),
                    I18N.text("ui-cupertino-platform-buttons-desktop"),
                    compact,
                );
            });
    })
    .accessibility(move || {
        hig_spec_card(
            I18N.text("ui-cupertino-spec-title"),
            vec![
                SpecRow::new(I18N.text("ui-cupertino-spec-role"), "Role::Button"),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-keyboard"),
                    I18N.text("ui-cupertino-spec-buttons-keys"),
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-labels"),
                    I18N.text("ui-cupertino-spec-buttons-labels"),
                ),
            ],
        );
    });
}

/// Interactive HIG specification page for pull-down menus, sections, and context menus.
#[tessera]
pub(crate) fn menus_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::Menus;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let last_action = remember(|| String::from("—"));
    let sort_idx = remember(|| 0usize);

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
                    .title(I18N.text("ui-cupertino-menus-pulldown-title"))
                    .subtitle(I18N.text("ui-cupertino-menus-pulldown-subtitle"))
                    .symbol(CupertinoSymbol::MenuSelection)
                    .accent(theme.system_blue())
                    .child(move || {
                        flow_row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .item_spacing(Dp(14.0))
                            .line_spacing(Dp(12.0))
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                menu(I18N.text("ui-cupertino-style-menu"))
                                    .icon(|| {
                                        cupertino_symbol(CupertinoSymbol::Ellipsis, Dp(15.0));
                                    })
                                    .content(move || {
                                        menu_section()
                                            .header(I18N.text("ui-cupertino-general"))
                                            .content(move || {
                                                menu_item(I18N.text("ui-cupertino-menu-duplicate"))
                                                    .shortcut("Cmd+D")
                                                    .on_click(move || {
                                                        last_action.set(
                                                            I18N.text(
                                                                "ui-cupertino-menu-duplicate",
                                                            ),
                                                        );
                                                    });
                                                menu_item(I18N.text("ui-cupertino-export"))
                                                    .shortcut("Cmd+E")
                                                    .on_click(move || {
                                                        last_action
                                                            .set(I18N.text("ui-cupertino-export"));
                                                    });
                                                menu_item(I18N.text("ui-cupertino-menu-archive"))
                                                    .enabled(false);
                                            });
                                        menu_divider();
                                        menu_item(I18N.text("ui-cupertino-delete"))
                                            .role(ButtonRole::Destructive)
                                            .on_click(move || {
                                                last_action.set(I18N.text("ui-cupertino-delete"));
                                            });
                                    });
                                picker(
                                    sort_idx.get(),
                                    vec![
                                        I18N.text("ui-cupertino-name"),
                                        I18N.text("ui-cupertino-size"),
                                        I18N.text("ui-cupertino-sort-date"),
                                    ],
                                )
                                .style(PickerStyle::PopUpButton)
                                .accessibility_label(I18N.text("ui-cupertino-sort-by"))
                                .on_select(move |idx| sort_idx.set(idx));
                                status_pill(
                                    I18N.format(
                                        "ui-cupertino-last-action",
                                        [("action", last_action.get().into())],
                                    ),
                                    theme.system_blue(),
                                );
                            });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-menus-context-title"))
                    .subtitle(I18N.text("ui-cupertino-menus-context-subtitle"))
                    .symbol(CupertinoSymbol::CursorIBeam)
                    .accent(theme.system_indigo())
                    .child(move || {
                        context_menu()
                            .modifier(Modifier::new().fill_max_width())
                            .child(move || {
                                boxed()
                                    .alignment(Alignment::Center)
                                    .modifier(
                                        Modifier::new()
                                            .fill_max_width()
                                            .height(Dp(96.0))
                                            .background_with_shape(
                                                theme.system_grouped_background(),
                                                Shape::continuous_rounded_rectangle(Dp(14.0)),
                                            )
                                            .border_with_shape(
                                                Dp(0.5),
                                                theme.separator_color().with_alpha(0.35),
                                                Shape::continuous_rounded_rectangle(Dp(14.0)),
                                            ),
                                    )
                                    .children(move || {
                                        row()
                                            .cross_axis_alignment(CrossAxisAlignment::Center)
                                            .children(move || {
                                                cupertino_symbol(
                                                    CupertinoSymbol::MenuSelection,
                                                    Dp(18.0),
                                                )
                                                .color(theme.system_blue());
                                                spacer().modifier(Modifier::new().width(Dp(8.0)));
                                                text(I18N.text("ui-cupertino-context-hint"))
                                                    .style(TextStyle::subheadline())
                                                    .color(secondary);
                                            });
                                    });
                            })
                            .menu(move || {
                                menu_item(I18N.text("ui-cupertino-menu-duplicate")).on_click(
                                    move || {
                                        last_action.set(I18N.text("ui-cupertino-menu-duplicate"));
                                    },
                                );
                                menu_item(I18N.text("ui-cupertino-export")).on_click(move || {
                                    last_action.set(I18N.text("ui-cupertino-export"));
                                });
                                menu_divider();
                                menu_item(I18N.text("ui-cupertino-delete"))
                                    .role(ButtonRole::Destructive)
                                    .on_click(move || {
                                        last_action.set(I18N.text("ui-cupertino-delete"));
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
                            I18N.text("ui-cupertino-guide-menus-do-1-title"),
                            I18N.text("ui-cupertino-guide-menus-do-1-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-menus-do-2-title"),
                            I18N.text("ui-cupertino-guide-menus-do-2-body"),
                        ),
                    ],
                    vec![
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-menus-dont-1-title"),
                            I18N.text("ui-cupertino-guide-menus-dont-1-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-menus-dont-2-title"),
                            I18N.text("ui-cupertino-guide-menus-dont-2-body"),
                        ),
                    ],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-menus-touch"),
                    I18N.text("ui-cupertino-platform-menus-desktop"),
                    compact,
                );
            });
    })
    .accessibility(move || {
        hig_spec_card(
            I18N.text("ui-cupertino-spec-title"),
            vec![
                SpecRow::new(I18N.text("ui-cupertino-spec-role"), "Role::Menu / MenuItem"),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-keyboard"),
                    I18N.text("ui-cupertino-spec-menus-keys"),
                ),
            ],
        );
    });
}
