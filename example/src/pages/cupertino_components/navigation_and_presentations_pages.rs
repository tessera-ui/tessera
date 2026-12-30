//! Navigation & Search and Presentation HIG specification pages.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        button::{ButtonRole, ButtonStyle, button},
        form::{FormStyle, form, form_section, labeled_content},
        navigation_split_view::{NavigationSplitViewVisibility, navigation_split_view},
        navigation_stack::{NavigationTitleDisplayMode, navigation_stack},
        picker::{PickerStyle, picker},
        presentations::{
            AlertAction, DialogSeverity, SheetDetent, alert, confirmation_dialog, help, popover,
            sheet,
        },
        tab_view::{TabViewStyle, tab_view},
        text::text,
        theme::{CupertinoTheme, TextStyle},
        toggle::{ToggleStyle, toggle},
        toolbar::{
            ToolbarStyle, ToolbarSymbol, toolbar, toolbar_button, toolbar_group, toolbar_spacer,
        },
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
    shared::{CupertinoSymbol, cupertino_symbol},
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

/// Interactive HIG specification page for NavigationStack, TabView, Toolbar, and SplitView.
#[tessera]
pub(crate) fn navigation_and_toolbars_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::NavigationAndToolbars;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let depth = remember(|| 0usize);
    let large_title = remember(|| true);
    let tab_style_idx = remember(|| 0usize);
    let active_tab = remember(|| 0usize);
    let toolbar_floating = remember(|| true);
    let split_vis = remember(|| 0usize);

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(prev)
    .next_optional(next)
    .playground(move || {
        let current_depth = depth.get();
        let path: Vec<String> = match current_depth {
            0 => Vec::new(),
            1 => vec![I18N.text("ui-cupertino-nav-demo-detail")],
            _ => vec![
                I18N.text("ui-cupertino-nav-demo-detail"),
                I18N.text("ui-cupertino-nav-demo-inspector"),
            ],
        };
        let tab_style = match tab_style_idx.get() {
            1 => TabViewStyle::TabBarOnly,
            2 => TabViewStyle::FloatingBar,
            _ => TabViewStyle::Grouped,
        };
        let visibility = match split_vis.get() {
            1 => NavigationSplitViewVisibility::DoubleColumn,
            2 => NavigationSplitViewVisibility::DetailOnly,
            _ => NavigationSplitViewVisibility::All,
        };

        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_card()
                    .title(I18N.text("ui-cupertino-nav-stack-title"))
                    .subtitle(I18N.text("ui-cupertino-nav-stack-subtitle"))
                    .symbol(CupertinoSymbol::ChevronRight)
                    .accent(theme.system_purple())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                flow_row()
                                    .cross_axis_alignment(CrossAxisAlignment::Center)
                                    .item_spacing(Dp(12.0))
                                    .line_spacing(Dp(8.0))
                                    .children(move || {
                                        button(I18N.text("ui-cupertino-nav-push"))
                                            .style(ButtonStyle::BorderedProminent)
                                            .enabled(current_depth < 2)
                                            .on_click(move || {
                                                depth.set((depth.get() + 1).min(2));
                                            });
                                        button(I18N.text("ui-cupertino-back"))
                                            .style(ButtonStyle::Bordered)
                                            .enabled(current_depth > 0)
                                            .on_click(move || {
                                                depth.set(depth.get().saturating_sub(1));
                                            });
                                        toggle(large_title.get())
                                            .label(I18N.text("ui-cupertino-nav-large-title"))
                                            .on_value_change(move |v| large_title.set(v));
                                    });
                                spacer().modifier(Modifier::new().height(Dp(12.0)));
                                hig_stage().child(move || {
                                    navigation_stack(I18N.text("ui-cupertino-nav-demo-root"))
                                        .path(path.clone())
                                        .title_display_mode(if large_title.get() {
                                            NavigationTitleDisplayMode::Large
                                        } else {
                                            NavigationTitleDisplayMode::Inline
                                        })
                                        .on_back(move || depth.set(depth.get().saturating_sub(1)))
                                        .content(move || {
                                            text(
                                                I18N.format(
                                                    "ui-cupertino-nav-depth",
                                                    [(
                                                        "depth",
                                                        i32::try_from(current_depth)
                                                            .unwrap_or(0)
                                                            .into(),
                                                    )],
                                                ),
                                            )
                                            .style(TextStyle::subheadline())
                                            .color(theme.secondary_label_color());
                                        });
                                });
                            });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-tab-views"))
                    .subtitle(I18N.text("ui-cupertino-tab-views-description"))
                    .symbol(CupertinoSymbol::SquareGrid)
                    .accent(theme.system_indigo())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                picker(
                                    tab_style_idx.get(),
                                    vec![
                                        I18N.text("ui-cupertino-style-grouped"),
                                        I18N.text("ui-cupertino-style-tab-bar-only"),
                                        I18N.text("ui-cupertino-style-floating"),
                                    ],
                                )
                                .style(PickerStyle::Segmented)
                                .accessibility_label(I18N.text("ui-cupertino-tab-views"))
                                .on_select(move |idx| tab_style_idx.set(idx))
                                .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(12.0)));
                                tab_view(
                                    active_tab.get(),
                                    vec![
                                        I18N.text("ui-cupertino-general"),
                                        I18N.text("ui-cupertino-favorites"),
                                        I18N.text("ui-cupertino-advanced"),
                                    ],
                                )
                                .style(tab_style)
                                .on_select(move |idx| active_tab.set(idx))
                                .content(move |idx| {
                                    boxed()
                                        .alignment(Alignment::Center)
                                        .modifier(
                                            Modifier::new()
                                                .fill_max_width()
                                                .height(Dp(120.0))
                                                .background(theme.system_grouped_background()),
                                        )
                                        .children(move || {
                                            text(format!("Tab {}", idx + 1))
                                                .style(TextStyle::headline());
                                        });
                                })
                                .modifier(Modifier::new().fill_max_width().height(Dp(180.0)));
                            });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-toolbar-title"))
                    .subtitle(I18N.text("ui-cupertino-toolbar-subtitle"))
                    .symbol(CupertinoSymbol::ShareUp)
                    .accent(theme.system_cyan())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                toggle(toolbar_floating.get())
                                    .label(I18N.text("ui-cupertino-style-floating"))
                                    .on_value_change(move |v| toolbar_floating.set(v));
                                spacer().modifier(Modifier::new().height(Dp(12.0)));
                                hig_stage().child(move || {
                                    toolbar()
                                        .title(I18N.text("ui-cupertino-toolbar-sample-title"))
                                        .style(if toolbar_floating.get() {
                                            ToolbarStyle::Floating
                                        } else {
                                            ToolbarStyle::Unified
                                        })
                                        .actions(|| {
                                            toolbar_group().content(|| {
                                                toolbar_button()
                                                    .symbol(ToolbarSymbol::Filter)
                                                    .accessibility_label("Filter")
                                                    .on_click(|| {});
                                                toolbar_button()
                                                    .symbol(ToolbarSymbol::Share)
                                                    .accessibility_label("Share")
                                                    .on_click(|| {});
                                            });
                                            toolbar_spacer();
                                            toolbar_button()
                                                .symbol(ToolbarSymbol::Add)
                                                .accessibility_label("Add")
                                                .on_click(|| {});
                                        })
                                        .modifier(Modifier::new().fill_max_width());
                                });
                            });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-navigation-split-views"))
                    .subtitle(I18N.text("ui-cupertino-navigation-split-views-description"))
                    .symbol(CupertinoSymbol::SidebarSquares)
                    .accent(theme.system_blue())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                picker(
                                    split_vis.get(),
                                    vec!["All".into(), "Double".into(), "Detail".into()],
                                )
                                .style(PickerStyle::Segmented)
                                .accessibility_label(
                                    I18N.text("ui-cupertino-navigation-split-views"),
                                )
                                .on_select(move |idx| split_vis.set(idx))
                                .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(12.0)));
                                navigation_split_view()
                                    .sidebar_width(Dp(150.0))
                                    .sidebar_title("Sidebar")
                                    .column_visibility(visibility)
                                    .sidebar(move || {
                                        boxed()
                                            .alignment(Alignment::Center)
                                            .modifier(Modifier::new().fill_max_size())
                                            .children(|| {
                                                text("Items").style(TextStyle::subheadline())
                                            });
                                    })
                                    .detail(move || {
                                        boxed()
                                            .alignment(Alignment::Center)
                                            .modifier(Modifier::new().fill_max_size().background(
                                                theme.secondary_system_grouped_background(),
                                            ))
                                            .children(|| {
                                                text("Detail").style(TextStyle::headline())
                                            });
                                    })
                                    .modifier(
                                        Modifier::new()
                                            .fill_max_width()
                                            .height(Dp(140.0))
                                            .border_with_shape(
                                                Dp(0.5),
                                                theme.separator_color().with_alpha(0.35),
                                                Shape::continuous_rounded_rectangle(Dp(12.0)),
                                            ),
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
                        I18N.text("ui-cupertino-guide-nav-do-1-title"),
                        I18N.text("ui-cupertino-guide-nav-do-1-body"),
                    )],
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-nav-dont-1-title"),
                        I18N.text("ui-cupertino-guide-nav-dont-1-body"),
                    )],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-nav-touch"),
                    I18N.text("ui-cupertino-platform-nav-desktop"),
                    compact,
                );
            });
    })
    .accessibility(move || {
        hig_spec_card(
            I18N.text("ui-cupertino-spec-title"),
            vec![SpecRow::new(
                I18N.text("ui-cupertino-spec-role"),
                "Role::Navigation / TabList / Tab / Toolbar",
            )],
        );
    });
}

/// Interactive HIG specification page for Sheet, Popover, Alert, ConfirmationDialog, Inspector, and Help.
#[tessera]
pub(crate) fn presentations_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::Presentations;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let show_sheet = remember(|| false);
    let large_detent = remember(|| false);
    let show_grabber = remember(|| true);
    let show_popover = remember(|| false);
    let show_alert = remember(|| false);
    let critical = remember(|| true);
    let suppress_alerts = remember(|| false);
    let show_confirmation = remember(|| false);

    let close_sheet = Callback::new(move || show_sheet.set(false));
    let close_alert = Callback::new(move || show_alert.set(false));
    let close_confirmation = Callback::new(move || show_confirmation.set(false));

    sheet(show_sheet.get())
        .detent(if large_detent.get() {
            SheetDetent::Large
        } else {
            SheetDetent::Medium
        })
        .show_grabber(show_grabber.get())
        .title(I18N.text("ui-cupertino-presentations-sheet-title"))
        .on_dismiss_shared(close_sheet)
        .header(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    text(I18N.text("ui-cupertino-presentations-sheet-title"))
                        .style(TextStyle::headline());
                    spacer().modifier(Modifier::new().weight(1.0));
                    button(I18N.text("ui-cupertino-done"))
                        .style(ButtonStyle::GlassProminent)
                        .on_click_shared(close_sheet);
                });
        })
        .content(move || {
            form().style(FormStyle::Grouped).content(move || {
                form_section()
                    .header(I18N.text("ui-cupertino-general"))
                    .content(move || {
                        toggle(large_detent.get())
                            .style(ToggleStyle::Switch)
                            .label(I18N.text("ui-cupertino-presentations-large-detent"))
                            .on_value_change(move |v| large_detent.set(v))
                            .modifier(Modifier::new().fill_max_width());
                        toggle(show_grabber.get())
                            .style(ToggleStyle::Switch)
                            .label(I18N.text("ui-cupertino-presentations-show-grabber"))
                            .on_value_change(move |v| show_grabber.set(v))
                            .modifier(Modifier::new().fill_max_width());
                    });
            });
        });

    alert(I18N.text("ui-cupertino-delete-title"), show_alert.get())
        .message(I18N.text("ui-cupertino-delete-message"))
        .severity(if critical.get() {
            DialogSeverity::Critical
        } else {
            DialogSeverity::Standard
        })
        .suppressed(suppress_alerts.get())
        .on_suppressed_change(move |v| suppress_alerts.set(v))
        .suppression_title(I18N.text("ui-cupertino-dont-ask-again"))
        .actions(vec![
            AlertAction::new(I18N.text("ui-cupertino-cancel"), close_alert)
                .role(ButtonRole::Cancel),
            AlertAction::new(I18N.text("ui-cupertino-delete"), close_alert)
                .role(ButtonRole::Destructive),
        ])
        .on_dismiss_shared(close_alert);

    confirmation_dialog(
        I18N.text("ui-cupertino-discard-title"),
        show_confirmation.get(),
    )
    .message(I18N.text("ui-cupertino-delete-message"))
    .actions(vec![
        AlertAction::new(I18N.text("ui-cupertino-discard"), close_confirmation)
            .role(ButtonRole::Destructive),
        AlertAction::new(I18N.text("ui-cupertino-cancel"), close_confirmation)
            .role(ButtonRole::Cancel),
    ])
    .on_dismiss_shared(close_confirmation);

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(prev)
    .next_optional(next)
    .playground(move || {
        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_card()
                    .title(I18N.text("ui-cupertino-presentations-live-title"))
                    .subtitle(I18N.text("ui-cupertino-presentations-live-subtitle"))
                    .symbol(CupertinoSymbol::StackedSheets)
                    .accent(theme.system_pink())
                    .child(move || {
                        flow_row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .item_spacing(Dp(12.0))
                            .line_spacing(Dp(12.0))
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                button(I18N.text("ui-cupertino-sheets"))
                                    .style(ButtonStyle::BorderedProminent)
                                    .on_click(move || show_sheet.set(true));
                                popover(show_popover.get())
                                    .on_dismiss(move || show_popover.set(false))
                                    .content(move || {
                                        column()
                                            .modifier(Modifier::new().width(Dp(210.0)))
                                            .children(|| {
                                                text(I18N.text("ui-cupertino-popovers"))
                                                    .style(TextStyle::headline());
                                                spacer().modifier(Modifier::new().height(Dp(4.0)));
                                                text(
                                                    I18N.text("ui-cupertino-popovers-description"),
                                                )
                                                .style(TextStyle::footnote());
                                            });
                                    })
                                    .child(move || {
                                        button(I18N.text("ui-cupertino-popovers"))
                                            .style(ButtonStyle::Bordered)
                                            .on_click(move || {
                                                show_popover.set(!show_popover.get())
                                            });
                                    });
                                button(I18N.text("ui-cupertino-alerts"))
                                    .style(ButtonStyle::Bordered)
                                    .on_click(move || show_alert.set(true));
                                button(I18N.text("ui-cupertino-action-sheet"))
                                    .style(ButtonStyle::Bordered)
                                    .on_click(move || show_confirmation.set(true));
                                button(I18N.text("ui-cupertino-show-inspector"))
                                    .style(ButtonStyle::Glass)
                                    .on_click(move || {
                                        env.inspector_open.set(!env.inspector_open.get())
                                    });
                            });
                        spacer().modifier(Modifier::new().height(Dp(14.0)));
                        form().style(FormStyle::Grouped).content(move || {
                            form_section().content(move || {
                                toggle(critical.get())
                                    .style(ToggleStyle::Switch)
                                    .label(I18N.text("ui-cupertino-alert-critical"))
                                    .on_value_change(move |v| critical.set(v))
                                    .modifier(Modifier::new().fill_max_width());
                                labeled_content(I18N.text("ui-cupertino-tooltips")).content(|| {
                                    help(I18N.text("ui-cupertino-tooltip-text")).child(|| {
                                        row()
                                            .cross_axis_alignment(CrossAxisAlignment::Center)
                                            .children(|| {
                                                cupertino_symbol(
                                                    CupertinoSymbol::ExclamationBubble,
                                                    Dp(16.0),
                                                );
                                                spacer().modifier(Modifier::new().width(Dp(6.0)));
                                                text(I18N.text("ui-cupertino-hover-hint"))
                                                    .style(TextStyle::subheadline());
                                            });
                                    });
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
                        I18N.text("ui-cupertino-guide-present-do-1-title"),
                        I18N.text("ui-cupertino-guide-present-do-1-body"),
                    )],
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-present-dont-1-title"),
                        I18N.text("ui-cupertino-guide-present-dont-1-body"),
                    )],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-present-touch"),
                    I18N.text("ui-cupertino-platform-present-desktop"),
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
                    "Role::Dialog / AlertDialog / Tooltip",
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-keyboard"),
                    I18N.text("ui-cupertino-spec-present-keys"),
                ),
            ],
        );
    });
}
