//! Screen 3: Button hierarchy, control sizes, control groups, menus, toggles, and pickers.

use tessera_components::{
    alignment::CrossAxisAlignment,
    column::column,
    experiment::cupertino::{
        button::{ButtonRole, ButtonStyle, button},
        control_group::control_group,
        divider::divider,
        group_box::group_box,
        help_link::help_link,
        menu::{context_menu, menu, menu_divider, menu_item, menu_section},
        picker::{PickerStyle, picker},
        scroll_view::scroll_view,
        text::text,
        theme::{ControlSize, CupertinoIdiom, CupertinoTheme, TextStyle},
        toggle::{ToggleStyle, toggle},
    },
    flow_row::flow_row,
    row::row,
    spacer::spacer,
};
use tessera_foundation::modifier::{ModifierExt as _, Padding};
use tessera_ui::{Dp, Modifier, State, remember, tessera, use_context};

use crate::res::I18N;

use super::{
    ShowcaseEnv,
    shared::{CupertinoSymbol, cupertino_symbol, group_header},
};

/// Showcases buttons, roles, control sizes, control groups, pull-down menus, and choice controls.
#[tessera]
pub(crate) fn controls_and_menus_screen() {
    let bold_enabled = remember(|| true);
    let italic_enabled = remember(|| false);
    let notifications_on = remember(|| true);
    let sync_desktop = remember(|| true);
    let sync_documents = remember(|| false);
    let alignment_choice = remember(|| 1usize);
    let sort_choice = remember(|| 0usize);

    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let compact = match use_context::<ShowcaseEnv>() {
        Some(env) => env.get().viewport_width.get() < Dp(680.0),
        None => false,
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
                    button_hierarchy_card(theme);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    control_sizes_card(theme);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    menus_and_groups_card(idiom, sort_choice);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    choice_controls_card(
                        idiom,
                        notifications_on,
                        bold_enabled,
                        italic_enabled,
                        alignment_choice,
                        sync_desktop,
                        sync_documents,
                        sort_choice,
                    );
                    if compact {
                        spacer().modifier(Modifier::new().height(Dp(84.0)));
                    }
                });
        });
}

#[tessera]
fn button_hierarchy_card(theme: CupertinoTheme) {
    let secondary = theme.secondary_label_color();
    let title = I18N.text("ui-cupertino-controls-hierarchy-title");
    let header_title = title.clone();
    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::HandTap);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    text(I18N.text("ui-cupertino-controls-hierarchy-subtitle"))
                        .style(TextStyle::subheadline())
                        .color(secondary);
                    spacer().modifier(Modifier::new().height(Dp(14.0)));
                    flow_row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .item_spacing(Dp(12.0))
                        .line_spacing(Dp(10.0))
                        .modifier(Modifier::new().fill_max_width())
                        .children(|| {
                            button(I18N.text("ui-cupertino-controls-publish"))
                                .style(ButtonStyle::BorderedProminent)
                                .on_click(|| {});
                            button(I18N.text("ui-cupertino-controls-save-draft"))
                                .style(ButtonStyle::Bordered)
                                .on_click(|| {});
                            button(I18N.text("ui-cupertino-controls-revert"))
                                .style(ButtonStyle::Borderless)
                                .on_click(|| {});
                            button(I18N.text("ui-cupertino-controls-delete-archive"))
                                .style(ButtonStyle::BorderedProminent)
                                .role(ButtonRole::Destructive)
                                .on_click(|| {});
                            button(I18N.text("ui-cupertino-disabled"))
                                .style(ButtonStyle::Bordered)
                                .enabled(false);
                        });
                });
        });
}

#[tessera]
fn control_sizes_card(theme: CupertinoTheme) {
    let secondary = theme.secondary_label_color();
    let title = I18N.text("ui-cupertino-controls-sizes-title");
    let header_title = title.clone();
    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::TextSize);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    text(I18N.text("ui-cupertino-controls-sizes-subtitle"))
                        .style(TextStyle::subheadline())
                        .color(secondary);
                    spacer().modifier(Modifier::new().height(Dp(14.0)));
                    flow_row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .item_spacing(Dp(12.0))
                        .line_spacing(Dp(10.0))
                        .modifier(Modifier::new().fill_max_width())
                        .children(|| {
                            button(I18N.text("ui-cupertino-size-mini"))
                                .style(ButtonStyle::BorderedProminent)
                                .control_size(ControlSize::Mini)
                                .on_click(|| {});
                            button(I18N.text("ui-cupertino-size-small"))
                                .style(ButtonStyle::BorderedProminent)
                                .control_size(ControlSize::Small)
                                .on_click(|| {});
                            button(I18N.text("ui-cupertino-size-regular"))
                                .style(ButtonStyle::BorderedProminent)
                                .control_size(ControlSize::Regular)
                                .on_click(|| {});
                            button(I18N.text("ui-cupertino-size-large"))
                                .style(ButtonStyle::BorderedProminent)
                                .control_size(ControlSize::Large)
                                .on_click(|| {});
                        });
                });
        });
}

#[tessera]
fn menus_and_groups_card(idiom: CupertinoIdiom, sort_choice: State<usize>) {
    let sort_label = I18N.text(match sort_choice.get() {
        1 => "ui-cupertino-name",
        2 => "ui-cupertino-size",
        _ => "ui-cupertino-controls-sort-modified",
    });
    let title = I18N.text("ui-cupertino-controls-groups-title");
    let header_title = title.clone();

    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::MenuSelection);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            let sort_label = sort_label.clone();
            context_menu()
                .child(move || {
                    let sort_label = sort_label.clone();
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            control_group()
                                .accessibility_label(I18N.text("ui-cupertino-navigation"))
                                .modifier(Modifier::new().weight(1.0))
                                .content(|| {
                                    button("")
                                        .accessibility_label(I18N.text("ui-cupertino-back"))
                                        .icon(|| {
                                            cupertino_symbol(
                                                CupertinoSymbol::ChevronLeft,
                                                Dp(15.0),
                                            );
                                        })
                                        .on_click(|| {});
                                    button("")
                                        .accessibility_label(I18N.text("ui-cupertino-forward"))
                                        .icon(|| {
                                            cupertino_symbol(
                                                CupertinoSymbol::ChevronRight,
                                                Dp(15.0),
                                            );
                                        })
                                        .on_click(|| {});
                                    button("")
                                        .accessibility_label(
                                            I18N.text("ui-cupertino-controls-reload"),
                                        )
                                        .icon(|| {
                                            cupertino_symbol(CupertinoSymbol::Clockwise, Dp(18.0));
                                        })
                                        .on_click(|| {});
                                });

                            spacer().modifier(Modifier::new().width(Dp(16.0)));

                            menu(I18N.format(
                                "ui-cupertino-controls-sort-label",
                                [("label", sort_label.clone().into())],
                            ))
                            .icon(|| {
                                cupertino_symbol(CupertinoSymbol::SortArrows, Dp(17.0));
                            })
                            .content(move || {
                                menu_section()
                                    .header(I18N.text("ui-cupertino-sort-by"))
                                    .content(move || {
                                        menu_item(
                                            I18N.text("ui-cupertino-controls-sort-date-modified"),
                                        )
                                        .checked(sort_choice.get() == 0)
                                        .icon(|| {
                                            cupertino_symbol(CupertinoSymbol::Clock, Dp(14.0));
                                        })
                                        .on_click(move || sort_choice.set(0));
                                        menu_item(I18N.text("ui-cupertino-name"))
                                            .checked(sort_choice.get() == 1)
                                            .icon(|| {
                                                cupertino_symbol(
                                                    CupertinoSymbol::TextSize,
                                                    Dp(14.0),
                                                );
                                            })
                                            .on_click(move || sort_choice.set(1));
                                    });
                                menu_divider();
                                menu_item(I18N.text("ui-cupertino-controls-clear-recents"))
                                    .role(ButtonRole::Destructive)
                                    .icon(|| {
                                        cupertino_symbol(CupertinoSymbol::Trash, Dp(14.0));
                                    })
                                    .on_click(|| {});
                            });

                            if !idiom.is_touch() {
                                spacer().modifier(Modifier::new().width(Dp(16.0)));
                                help_link().destination(
                                    "https://developer.apple.com/design/human-interface-guidelines",
                                );
                            }
                        });
                })
                .menu(move || {
                    menu_item(I18N.text("ui-cupertino-controls-sort-by-date"))
                        .on_click(move || sort_choice.set(0));
                    menu_item(I18N.text("ui-cupertino-controls-sort-by-name"))
                        .on_click(move || sort_choice.set(1));
                    menu_divider();
                    menu_item(I18N.text("ui-cupertino-controls-clear-recents"))
                        .role(ButtonRole::Destructive)
                        .on_click(|| {});
                });
        });
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn choice_controls_card(
    idiom: CupertinoIdiom,
    notifications_on: State<bool>,
    bold_enabled: State<bool>,
    italic_enabled: State<bool>,
    alignment_choice: State<usize>,
    sync_desktop: State<bool>,
    sync_documents: State<bool>,
    sort_choice: State<usize>,
) {
    let title = I18N.text("ui-cupertino-controls-toggles-title");
    let header_title = title.clone();
    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::CheckCircle);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    flow_row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .item_spacing(Dp(16.0))
                        .line_spacing(Dp(10.0))
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            toggle(notifications_on.get())
                                .style(ToggleStyle::Switch)
                                .label(I18N.text("ui-cupertino-controls-live-notifications"))
                                .on_value_change(move |value| notifications_on.set(value));
                            toggle(bold_enabled.get())
                                .style(ToggleStyle::Button)
                                .label(I18N.text("ui-cupertino-controls-bold"))
                                .icon(|| {
                                    cupertino_symbol(CupertinoSymbol::Bold, Dp(15.0));
                                })
                                .on_value_change(move |value| bold_enabled.set(value));
                            toggle(italic_enabled.get())
                                .style(ToggleStyle::Button)
                                .label(I18N.text("ui-cupertino-controls-italic"))
                                .icon(|| {
                                    cupertino_symbol(CupertinoSymbol::Italic, Dp(15.0));
                                })
                                .on_value_change(move |value| italic_enabled.set(value));
                        });

                    spacer().modifier(Modifier::new().height(Dp(14.0)));

                    picker(
                        alignment_choice.get(),
                        vec![
                            I18N.text("ui-cupertino-controls-leading"),
                            I18N.text("ui-cupertino-controls-center"),
                            I18N.text("ui-cupertino-controls-trailing"),
                        ],
                    )
                    .style(PickerStyle::Segmented)
                    .accessibility_label(I18N.text("ui-cupertino-controls-alignment"))
                    .on_select(move |index| alignment_choice.set(index))
                    .modifier(Modifier::new().fill_max_width());

                    if !idiom.is_touch() {
                        spacer().modifier(Modifier::new().height(Dp(14.0)));
                        divider();
                        spacer().modifier(Modifier::new().height(Dp(14.0)));
                        row()
                            .cross_axis_alignment(CrossAxisAlignment::Start)
                            .children(move || {
                                column().children(move || {
                                    text(I18N.text("ui-cupertino-controls-icloud-folders"))
                                        .style(TextStyle::subheadline_emphasized());
                                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                                    toggle(sync_desktop.get())
                                        .style(ToggleStyle::Checkbox)
                                        .label(I18N.text("ui-cupertino-controls-desktop-workspace"))
                                        .on_value_change(move |value| sync_desktop.set(value));
                                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                                    toggle(sync_documents.get())
                                        .style(ToggleStyle::Checkbox)
                                        .label(I18N.text("ui-cupertino-controls-documents-archive"))
                                        .on_value_change(move |value| sync_documents.set(value));
                                });
                                spacer().modifier(Modifier::new().width(Dp(32.0)));
                                picker(
                                    sort_choice.get(),
                                    vec![
                                        I18N.text("ui-cupertino-controls-sort-date-modified"),
                                        I18N.text("ui-cupertino-controls-alphabetical"),
                                        I18N.text("ui-cupertino-controls-file-size"),
                                    ],
                                )
                                .style(PickerStyle::RadioGroup)
                                .label(I18N.text("ui-cupertino-controls-sort-direction"))
                                .on_select(move |index| sort_choice.set(index));
                            });
                    }
                });
        });
}
