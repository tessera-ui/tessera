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
    group_box()
        .title("Button Styles & Semantic Roles")
        .label(|| {
            group_header("Button Styles & Semantic Roles", CupertinoSymbol::HandTap);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    text("Buttons communicate action prominence through fill, border, and semantic role.")
                        .style(TextStyle::subheadline())
                        .color(secondary);
                    spacer().modifier(Modifier::new().height(Dp(14.0)));
                    flow_row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .item_spacing(Dp(12.0))
                        .line_spacing(Dp(10.0))
                        .modifier(Modifier::new().fill_max_width())
                        .children(|| {
                            button("Publish Release")
                                .style(ButtonStyle::BorderedProminent)
                                .on_click(|| {});
                            button("Save Draft")
                                .style(ButtonStyle::Bordered)
                                .on_click(|| {});
                            button("Revert")
                                .style(ButtonStyle::Borderless)
                                .on_click(|| {});
                            button("Delete Archive")
                                .style(ButtonStyle::BorderedProminent)
                                .role(ButtonRole::Destructive)
                                .on_click(|| {});
                            button("Disabled")
                                .style(ButtonStyle::Bordered)
                                .enabled(false);
                        });
                });
        });
}

#[tessera]
fn control_sizes_card(theme: CupertinoTheme) {
    let secondary = theme.secondary_label_color();
    group_box()
        .title("Control Size Scale")
        .label(|| {
            group_header("Control Size Scale", CupertinoSymbol::TextSize);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    text("Standard Cupertino control sizes scale padding, corner radius, and label typography harmoniously.")
                        .style(TextStyle::subheadline())
                        .color(secondary);
                    spacer().modifier(Modifier::new().height(Dp(14.0)));
                    flow_row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .item_spacing(Dp(12.0))
                        .line_spacing(Dp(10.0))
                        .modifier(Modifier::new().fill_max_width())
                        .children(|| {
                            button("Mini")
                                .style(ButtonStyle::BorderedProminent)
                                .control_size(ControlSize::Mini)
                                .on_click(|| {});
                            button("Small")
                                .style(ButtonStyle::BorderedProminent)
                                .control_size(ControlSize::Small)
                                .on_click(|| {});
                            button("Regular")
                                .style(ButtonStyle::BorderedProminent)
                                .control_size(ControlSize::Regular)
                                .on_click(|| {});
                            button("Large")
                                .style(ButtonStyle::BorderedProminent)
                                .control_size(ControlSize::Large)
                                .on_click(|| {});
                        });
                });
        });
}

#[tessera]
fn menus_and_groups_card(idiom: CupertinoIdiom, sort_choice: State<usize>) {
    let sort_label = match sort_choice.get() {
        1 => "Name",
        2 => "Size",
        _ => "Modified",
    };

    group_box()
        .title("Control Groups & Pull-Down Menus")
        .label(|| {
            group_header(
                "Control Groups & Pull-Down Menus",
                CupertinoSymbol::MenuSelection,
            );
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            context_menu()
                .child(move || {
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            control_group()
                                .accessibility_label("Navigation")
                                .modifier(Modifier::new().weight(1.0))
                                .content(|| {
                                    button("")
                                        .accessibility_label("Back")
                                        .icon(|| {
                                            cupertino_symbol(
                                                CupertinoSymbol::ChevronLeft,
                                                Dp(15.0),
                                            );
                                        })
                                        .on_click(|| {});
                                    button("")
                                        .accessibility_label("Forward")
                                        .icon(|| {
                                            cupertino_symbol(
                                                CupertinoSymbol::ChevronRight,
                                                Dp(15.0),
                                            );
                                        })
                                        .on_click(|| {});
                                    button("")
                                        .accessibility_label("Reload")
                                        .icon(|| {
                                            cupertino_symbol(CupertinoSymbol::Clockwise, Dp(18.0));
                                        })
                                        .on_click(|| {});
                                });

                            spacer().modifier(Modifier::new().width(Dp(16.0)));

                            menu(format!("Sort: {sort_label}"))
                                .icon(|| {
                                    cupertino_symbol(CupertinoSymbol::SortArrows, Dp(17.0));
                                })
                                .content(move || {
                                    menu_section().header("Sort By").content(move || {
                                        menu_item("Date Modified")
                                            .checked(sort_choice.get() == 0)
                                            .icon(|| {
                                                cupertino_symbol(CupertinoSymbol::Clock, Dp(14.0));
                                            })
                                            .on_click(move || sort_choice.set(0));
                                        menu_item("Name")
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
                                    menu_item("Clear Recents")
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
                    menu_item("Sort by Date Modified").on_click(move || sort_choice.set(0));
                    menu_item("Sort by Name").on_click(move || sort_choice.set(1));
                    menu_divider();
                    menu_item("Clear Recents")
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
    group_box()
        .title("Toggles & Selection Pickers")
        .label(|| {
            group_header("Toggles & Selection Pickers", CupertinoSymbol::CheckCircle);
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
                                .label("Live Notifications")
                                .on_value_change(move |value| notifications_on.set(value));
                            toggle(bold_enabled.get())
                                .style(ToggleStyle::Button)
                                .label("Bold")
                                .icon(|| {
                                    cupertino_symbol(CupertinoSymbol::Bold, Dp(15.0));
                                })
                                .on_value_change(move |value| bold_enabled.set(value));
                            toggle(italic_enabled.get())
                                .style(ToggleStyle::Button)
                                .label("Italic")
                                .icon(|| {
                                    cupertino_symbol(CupertinoSymbol::Italic, Dp(15.0));
                                })
                                .on_value_change(move |value| italic_enabled.set(value));
                        });

                    spacer().modifier(Modifier::new().height(Dp(14.0)));

                    picker(
                        alignment_choice.get(),
                        vec!["Leading".into(), "Center".into(), "Trailing".into()],
                    )
                    .style(PickerStyle::Segmented)
                    .accessibility_label("Alignment")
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
                                    text("iCloud Folders (Checkbox)")
                                        .style(TextStyle::subheadline_emphasized());
                                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                                    toggle(sync_desktop.get())
                                        .style(ToggleStyle::Checkbox)
                                        .label("Desktop & Workspace")
                                        .on_value_change(move |value| sync_desktop.set(value));
                                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                                    toggle(sync_documents.get())
                                        .style(ToggleStyle::Checkbox)
                                        .label("Documents Archive")
                                        .on_value_change(move |value| sync_documents.set(value));
                                });
                                spacer().modifier(Modifier::new().width(Dp(32.0)));
                                picker(
                                    sort_choice.get(),
                                    vec![
                                        "Date Modified".into(),
                                        "Alphabetical".into(),
                                        "File Size".into(),
                                    ],
                                )
                                .style(PickerStyle::RadioGroup)
                                .label("Sort Direction")
                                .on_select(move |index| sort_choice.set(index));
                            });
                    }
                });
        });
}
