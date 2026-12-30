//! Layout & Organization HIG specification pages: Lists/Forms and Tables/Grids/Outlines/SplitViews.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        disclosure_button::disclosure_button,
        disclosure_group::{OutlineItem, disclosure_group, outline_group},
        form::{FormStyle, form, form_section, labeled_content},
        grid::{GridItem, grid},
        list::{ListStyle, list, list_row, list_section},
        picker::{PickerStyle, picker},
        split_view::{h_split_view, v_split_view},
        table::{TableColumn, TableSort, table},
        text::text,
        theme::{CupertinoTheme, TextStyle},
        toggle::{ToggleStyle, toggle},
    },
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
    shared::{CupertinoSymbol, colored_badge, cupertino_symbol, status_pill},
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

/// Interactive HIG specification page for List styles and grouped/column Form layouts.
#[tessera]
pub(crate) fn lists_and_forms_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::ListsAndForms;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let list_style_idx = remember(|| 0usize);
    let selected_row = remember(|| 0usize);
    let form_style_idx = remember(|| 0usize);
    let notifications = remember(|| true);

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(prev)
    .next_optional(next)
    .playground(move || {
        let list_style = match list_style_idx.get() {
            1 => ListStyle::Inset,
            2 => ListStyle::Plain,
            3 => ListStyle::Bordered,
            4 => ListStyle::Sidebar,
            _ => ListStyle::InsetGrouped,
        };
        let form_style = if form_style_idx.get() == 1 {
            FormStyle::Columns
        } else {
            FormStyle::Grouped
        };
        let rows = [
            (
                0usize,
                "Wi-Fi",
                "Studio-5G",
                CupertinoSymbol::Wifi,
                theme.system_blue(),
            ),
            (
                1usize,
                "Airplane Mode",
                "Off",
                CupertinoSymbol::Airplane,
                theme.system_orange(),
            ),
            (
                2usize,
                "Network",
                "Connected",
                CupertinoSymbol::Network,
                theme.system_teal(),
            ),
        ];

        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_card()
                    .title(I18N.text("ui-cupertino-lists"))
                    .subtitle(I18N.text("ui-cupertino-lists-description"))
                    .symbol(CupertinoSymbol::ListIndent)
                    .accent(theme.system_teal())
                    .child(move || {
                        column().modifier(Modifier::new().fill_max_width()).children(move || {
                            picker(
                                list_style_idx.get(),
                                vec![
                                    I18N.text("ui-cupertino-style-inset-grouped"),
                                    I18N.text("ui-cupertino-style-inset"),
                                    I18N.text("ui-cupertino-style-plain"),
                                    I18N.text("ui-cupertino-style-bordered"),
                                    I18N.text("ui-cupertino-style-sidebar"),
                                ],
                            )
                            .style(PickerStyle::Segmented)
                            .accessibility_label(I18N.text("ui-cupertino-lists"))
                            .on_select(move |idx| list_style_idx.set(idx))
                            .modifier(Modifier::new().fill_max_width());
                            spacer().modifier(Modifier::new().height(Dp(14.0)));
                            list()
                                .style(list_style)
                                .selection(selected_row.get())
                                .on_select(move |tag| selected_row.set(tag))
                                .accessibility_label(I18N.text("ui-cupertino-lists"))
                                .modifier(Modifier::new().fill_max_width())
                                .content(move || {
                                    list_section()
                                        .header(I18N.text("ui-cupertino-general"))
                                        .content(move || {
                                            for (tag, title, value, sym, color) in rows {
                                                list_row(tag)
                                                    .accessibility_label(title)
                                                    .content(move || {
                                                        row()
                                                            .cross_axis_alignment(
                                                                CrossAxisAlignment::Center,
                                                            )
                                                            .modifier(
                                                                Modifier::new()
                                                                    .fill_max_width()
                                                                    .padding_symmetric(
                                                                        Dp(2.0),
                                                                        Dp(4.0),
                                                                    ),
                                                            )
                                                            .children(move || {
                                                                colored_badge(sym, color);
                                                                spacer().modifier(
                                                                    Modifier::new().width(Dp(10.0)),
                                                                );
                                                                text(title)
                                                                    .style(TextStyle::body())
                                                                    .modifier(
                                                                        Modifier::new().weight(1.0),
                                                                    );
                                                                text(value)
                                                                    .style(TextStyle::subheadline())
                                                                    .color(
                                                                        theme
                                                                            .secondary_label_color(),
                                                                    );
                                                            });
                                                    });
                                            }
                                        });
                                });
                        });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-forms"))
                    .subtitle(I18N.text("ui-cupertino-forms-description"))
                    .symbol(CupertinoSymbol::Gear)
                    .accent(theme.system_blue())
                    .child(move || {
                        column().modifier(Modifier::new().fill_max_width()).children(move || {
                            picker(
                                form_style_idx.get(),
                                vec![
                                    I18N.text("ui-cupertino-style-grouped"),
                                    I18N.text("ui-cupertino-style-columns"),
                                ],
                            )
                            .style(PickerStyle::Segmented)
                            .accessibility_label(I18N.text("ui-cupertino-forms"))
                            .on_select(move |idx| form_style_idx.set(idx))
                            .modifier(Modifier::new().fill_max_width());
                            spacer().modifier(Modifier::new().height(Dp(14.0)));
                            form()
                                .style(form_style)
                                .modifier(Modifier::new().fill_max_width())
                                .content(move || {
                                    form_section()
                                        .header(I18N.text("ui-cupertino-general"))
                                        .footer(I18N.text("ui-cupertino-form-footer-note"))
                                        .content(move || {
                                            labeled_content(I18N.text("ui-cupertino-name"))
                                                .content(|| {
                                                    text("Tessera Studio")
                                                        .style(TextStyle::body());
                                                });
                                            toggle(notifications.get())
                                                .style(ToggleStyle::Switch)
                                                .label(I18N.text("ui-cupertino-notifications"))
                                                .on_value_change(move |v| notifications.set(v))
                                                .modifier(Modifier::new().fill_max_width());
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
                        I18N.text("ui-cupertino-guide-lists-do-1-title"),
                        I18N.text("ui-cupertino-guide-lists-do-1-body"),
                    )],
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-lists-dont-1-title"),
                        I18N.text("ui-cupertino-guide-lists-dont-1-body"),
                    )],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-lists-touch"),
                    I18N.text("ui-cupertino-platform-lists-desktop"),
                    compact,
                );
            });
    })
    .accessibility(move || {
        hig_spec_card(
            I18N.text("ui-cupertino-spec-title"),
            vec![SpecRow::new(
                I18N.text("ui-cupertino-spec-role"),
                "Role::List / ListBox / ListBoxOption",
            )],
        );
    });
}

/// Interactive HIG specification page for Table, Grid, DisclosureGroup, OutlineGroup, and SplitView.
#[tessera]
pub(crate) fn tables_and_grids_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::TablesAndGrids;
    let (prev, next) = nav_callbacks(env, dest);
    let compact = env.is_compact();
    let sort = remember(|| TableSort {
        column: 0,
        ascending: true,
    });
    let selected_row = remember(|| 0usize);
    let disclosed = remember(|| true);
    let details_open = remember(|| true);
    let split_orientation = remember(|| 0usize);

    let data = [
        ("Liquid Glass Lens", "Barrier", 0.42f64),
        ("Parley Text Atlas", "Raster", 0.19f64),
        ("Dual-Layer Shadow", "SDF", 0.14f64),
        ("Stencil Shape Mask", "Stencil", 0.08f64),
    ];

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(prev)
    .next_optional(next)
    .playground(move || {
        let current_sort = sort.get();
        let mut sorted = data.to_vec();
        sorted.sort_by(|a, b| {
            let ord = match current_sort.column {
                1 => a.1.cmp(b.1),
                2 => a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal),
                _ => a.0.cmp(b.0),
            };
            if current_sort.ascending {
                ord
            } else {
                ord.reverse()
            }
        });
        let secondary = theme.secondary_label_color();

        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_card()
                    .title(I18N.text("ui-cupertino-tables"))
                    .subtitle(I18N.text("ui-cupertino-tables-description"))
                    .symbol(CupertinoSymbol::TableCellsFill)
                    .accent(theme.system_teal())
                    .child(move || {
                        let sorted_rows = sorted.clone();
                        table(
                            vec![
                                TableColumn::new(I18N.text("ui-cupertino-name")),
                                TableColumn::new(I18N.text("ui-cupertino-table-category"))
                                    .width(Dp(100.0)),
                                TableColumn::new(I18N.text("ui-cupertino-table-time"))
                                    .width(Dp(90.0)),
                            ],
                            sorted_rows.len(),
                        )
                        .selection(selected_row.get())
                        .on_select(move |idx| selected_row.set(idx))
                        .sort(current_sort)
                        .on_sort(move |next_sort| sort.set(next_sort))
                        .cell(move |(row_idx, col_idx)| {
                            let entry = sorted_rows[row_idx];
                            match col_idx {
                                1 => {
                                    status_pill(entry.1, theme.system_teal());
                                }
                                2 => {
                                    text(format!("{:.2} ms", entry.2))
                                        .style(TextStyle::subheadline())
                                        .color(secondary)
                                        .single_line(true);
                                }
                                _ => {
                                    text(entry.0)
                                        .style(TextStyle::subheadline_emphasized())
                                        .single_line(true);
                                }
                            }
                        })
                        .modifier(Modifier::new().fill_max_width());
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-grids"))
                    .subtitle(I18N.text("ui-cupertino-grids-description"))
                    .symbol(CupertinoSymbol::SquareGrid)
                    .accent(theme.system_indigo())
                    .child(move || {
                        let colors = [
                            theme.system_blue(),
                            theme.system_cyan(),
                            theme.system_teal(),
                            theme.system_indigo(),
                            theme.system_purple(),
                            theme.system_pink(),
                        ];
                        grid(vec![
                            GridItem::flexible(),
                            GridItem::flexible(),
                            GridItem::flexible(),
                        ])
                        .spacing(Dp(10.0))
                        .modifier(Modifier::new().fill_max_width())
                        .content(move || {
                            for (idx, color) in colors.into_iter().enumerate() {
                                boxed()
                                    .alignment(Alignment::Center)
                                    .modifier(
                                        Modifier::new()
                                            .fill_max_width()
                                            .height(Dp(56.0))
                                            .background_with_shape(
                                                color.with_alpha(0.18),
                                                Shape::continuous_rounded_rectangle(Dp(12.0)),
                                            )
                                            .border_with_shape(
                                                Dp(0.5),
                                                color.with_alpha(0.45),
                                                Shape::continuous_rounded_rectangle(Dp(12.0)),
                                            ),
                                    )
                                    .children(move || {
                                        text(format!(
                                            "{} {}",
                                            I18N.text("ui-cupertino-tile"),
                                            idx + 1
                                        ))
                                        .style(TextStyle::subheadline_emphasized())
                                        .color(color);
                                    });
                            }
                        });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-disclosure-groups"))
                    .subtitle(I18N.text("ui-cupertino-disclosure-groups-description"))
                    .symbol(CupertinoSymbol::Folder)
                    .accent(theme.system_blue())
                    .child(move || {
                        let tree =
                            vec![OutlineItem::new("crates/tessera-components").with_children(
                                vec![
                                    OutlineItem::new("glass.rs"),
                                    OutlineItem::new("button.rs"),
                                    OutlineItem::new("table.rs"),
                                ],
                            )];
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                row()
                                    .cross_axis_alignment(CrossAxisAlignment::Center)
                                    .children(move || {
                                        disclosure_button(details_open.get())
                                            .accessibility_label(I18N.text("ui-cupertino-advanced"))
                                            .on_expanded_change(move |v| details_open.set(v));
                                        spacer().modifier(Modifier::new().width(Dp(8.0)));
                                        text(I18N.text("ui-cupertino-advanced"))
                                            .style(TextStyle::subheadline_emphasized());
                                    });
                                if details_open.get() {
                                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                                    disclosure_group(I18N.text("ui-cupertino-disclosure-groups"))
                                        .expanded(disclosed.get())
                                        .on_expanded_change(move |v| disclosed.set(v))
                                        .content(move || {
                                            outline_group(tree.clone()).row(move |item| {
                                                row()
                                                    .cross_axis_alignment(
                                                        CrossAxisAlignment::Center,
                                                    )
                                                    .modifier(
                                                        Modifier::new()
                                                            .padding_symmetric(Dp(4.0), Dp(3.0)),
                                                    )
                                                    .children(move || {
                                                        cupertino_symbol(
                                                            if item.children.is_empty() {
                                                                CupertinoSymbol::DocText
                                                            } else {
                                                                CupertinoSymbol::Folder
                                                            },
                                                            Dp(15.0),
                                                        )
                                                        .color(theme.system_blue());
                                                        spacer().modifier(
                                                            Modifier::new().width(Dp(8.0)),
                                                        );
                                                        text(item.title.clone())
                                                            .style(TextStyle::subheadline());
                                                    });
                                            });
                                        });
                                }
                            });
                    });
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                hig_card()
                    .title(I18N.text("ui-cupertino-split-views"))
                    .subtitle(I18N.text("ui-cupertino-split-views-description"))
                    .symbol(CupertinoSymbol::SidebarSquares)
                    .accent(theme.system_purple())
                    .child(move || {
                        column()
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                picker(
                                    split_orientation.get(),
                                    vec![
                                        I18N.text("ui-cupertino-split-horizontal"),
                                        I18N.text("ui-cupertino-split-vertical"),
                                    ],
                                )
                                .style(PickerStyle::Segmented)
                                .accessibility_label(I18N.text("ui-cupertino-split-views"))
                                .on_select(move |idx| split_orientation.set(idx))
                                .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(12.0)));
                                hig_stage().child(move || {
                                    let pane_a = theme.system_blue().with_alpha(0.14);
                                    let pane_b = theme.system_purple().with_alpha(0.14);
                                    let frame = Modifier::new()
                                        .fill_max_width()
                                        .height(Dp(150.0))
                                        .border_with_shape(
                                            Dp(0.5),
                                            theme.separator_color().with_alpha(0.4),
                                            Shape::continuous_rounded_rectangle(Dp(10.0)),
                                        );
                                    if split_orientation.get() == 1 {
                                        v_split_view()
                                            .top_height(Dp(70.0))
                                            .min_top(Dp(40.0))
                                            .min_bottom(Dp(40.0))
                                            .modifier(frame)
                                            .top(move || {
                                                boxed()
                                                    .alignment(Alignment::Center)
                                                    .modifier(
                                                        Modifier::new()
                                                            .fill_max_size()
                                                            .background(pane_a),
                                                    )
                                                    .children(|| {
                                                        text("Pane A").style(
                                                            TextStyle::subheadline_emphasized(),
                                                        );
                                                    });
                                            })
                                            .bottom(move || {
                                                boxed()
                                                    .alignment(Alignment::Center)
                                                    .modifier(
                                                        Modifier::new()
                                                            .fill_max_size()
                                                            .background(pane_b),
                                                    )
                                                    .children(|| {
                                                        text("Pane B").style(
                                                            TextStyle::subheadline_emphasized(),
                                                        );
                                                    });
                                            });
                                    } else {
                                        h_split_view()
                                            .leading_width(Dp(180.0))
                                            .min_leading(Dp(90.0))
                                            .min_trailing(Dp(90.0))
                                            .modifier(frame)
                                            .leading(move || {
                                                boxed()
                                                    .alignment(Alignment::Center)
                                                    .modifier(
                                                        Modifier::new()
                                                            .fill_max_size()
                                                            .background(pane_a),
                                                    )
                                                    .children(|| {
                                                        text("Pane A").style(
                                                            TextStyle::subheadline_emphasized(),
                                                        );
                                                    });
                                            })
                                            .trailing(move || {
                                                boxed()
                                                    .alignment(Alignment::Center)
                                                    .modifier(
                                                        Modifier::new()
                                                            .fill_max_size()
                                                            .background(pane_b),
                                                    )
                                                    .children(|| {
                                                        text("Pane B").style(
                                                            TextStyle::subheadline_emphasized(),
                                                        );
                                                    });
                                            });
                                    }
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
                        I18N.text("ui-cupertino-guide-tables-do-1-title"),
                        I18N.text("ui-cupertino-guide-tables-do-1-body"),
                    )],
                    vec![GuidanceItem::new(
                        I18N.text("ui-cupertino-guide-tables-dont-1-title"),
                        I18N.text("ui-cupertino-guide-tables-dont-1-body"),
                    )],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-tables-touch"),
                    I18N.text("ui-cupertino-platform-tables-desktop"),
                    compact,
                );
            });
    })
    .accessibility(move || {
        hig_spec_card(
            I18N.text("ui-cupertino-spec-title"),
            vec![SpecRow::new(
                I18N.text("ui-cupertino-spec-role"),
                "Role::Table / Row / Cell / TreeItem",
            )],
        );
    });
}
