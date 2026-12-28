//! Screen 5: Responsive table, outline hierarchy, and compact inset-grouped collections.

use tessera_components::{
    alignment::CrossAxisAlignment,
    column::column,
    experiment::cupertino::{
        disclosure_group::{OutlineItem, disclosure_group, outline_group},
        group_box::group_box,
        list::{ListStyle, list, list_row, list_section},
        scroll_view::scroll_view,
        table::{TableColumn, TableSort, table},
        text::text,
        theme::{CupertinoTheme, TextStyle},
    },
    modifier::ModifierExt as _,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};
use tessera_foundation::modifier::{ModifierExt as _, Padding};
use tessera_ui::{Color, Dp, Modifier, State, remember, tessera, use_context};

use crate::res::I18N;

use super::{
    ShowcaseEnv,
    shared::{CupertinoSymbol, cupertino_symbol, group_header, status_pill},
};

#[derive(Clone, Copy, PartialEq)]
struct PipelineRow {
    id: usize,
    pipeline: &'static str,
    category_key: &'static str,
    frame_time_ms: f64,
    status_key: &'static str,
}

const PIPELINES: [PipelineRow; 4] = [
    PipelineRow {
        id: 0,
        pipeline: "Liquid Glass Lens",
        category_key: "ui-cupertino-collections-cat-barrier",
        frame_time_ms: 0.42,
        status_key: "ui-cupertino-collections-status-optimal",
    },
    PipelineRow {
        id: 1,
        pipeline: "Parley Text Atlas",
        category_key: "ui-cupertino-collections-cat-raster",
        frame_time_ms: 0.19,
        status_key: "ui-cupertino-collections-status-optimal",
    },
    PipelineRow {
        id: 2,
        pipeline: "Dual-Layer Shadow",
        category_key: "ui-cupertino-collections-cat-sdf",
        frame_time_ms: 0.14,
        status_key: "ui-cupertino-collections-status-optimal",
    },
    PipelineRow {
        id: 3,
        pipeline: "Stencil Shape Mask",
        category_key: "ui-cupertino-collections-cat-stencil",
        frame_time_ms: 0.08,
        status_key: "ui-cupertino-collections-status-cached",
    },
];

fn sorted_pipelines(sort: TableSort) -> Vec<PipelineRow> {
    let mut rows = PIPELINES.to_vec();
    rows.sort_by(|a, b| {
        let ord = match sort.column {
            0 => a.pipeline.cmp(b.pipeline),
            1 => I18N.text(a.category_key).cmp(&I18N.text(b.category_key)),
            2 => a
                .frame_time_ms
                .partial_cmp(&b.frame_time_ms)
                .unwrap_or(std::cmp::Ordering::Equal),
            _ => I18N.text(a.status_key).cmp(&I18N.text(b.status_key)),
        };
        if sort.ascending { ord } else { ord.reverse() }
    });
    rows
}

fn file_meta(title: &str, theme: CupertinoTheme) -> (CupertinoSymbol, Color, String) {
    match title {
        "crates/tessera-components" => (
            CupertinoSymbol::Folder,
            theme.system_blue(),
            I18N.text("ui-cupertino-collections-file-count"),
        ),
        "glass.rs" => (
            CupertinoSymbol::Sparkles,
            theme.system_cyan(),
            String::from("19.8 KB"),
        ),
        "button.rs" => (
            CupertinoSymbol::CapsuleFill,
            theme.system_indigo(),
            String::from("14.2 KB"),
        ),
        "table.rs" => (
            CupertinoSymbol::TableCellsFill,
            theme.system_teal(),
            String::from("18.6 KB"),
        ),
        "pipelines/liquid_glass.wgsl" => (
            CupertinoSymbol::FunctionFx,
            theme.system_purple(),
            String::from("11.4 KB"),
        ),
        _ => (
            CupertinoSymbol::DocText,
            theme.secondary_label_color(),
            String::new(),
        ),
    }
}

fn workspace_tree() -> Vec<OutlineItem> {
    vec![
        OutlineItem::new("crates/tessera-components").with_children(vec![
            OutlineItem::new("glass.rs"),
            OutlineItem::new("button.rs"),
            OutlineItem::new("table.rs"),
        ]),
        OutlineItem::new("pipelines/liquid_glass.wgsl"),
    ]
}

/// Showcases sortable tables, outline hierarchies, and compact inset-grouped lists.
#[tessera]
pub(crate) fn collections_screen() {
    let selected_id = remember(|| 0usize);
    let sort = remember(|| TableSort {
        column: 2,
        ascending: false,
    });
    let crates_expanded = remember(|| true);

    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let viewport_width = match use_context::<ShowcaseEnv>() {
        Some(env) => env.get().viewport_width.get(),
        None => Dp(1024.0),
    };

    if viewport_width < Dp(560.0) {
        compact_collections(theme, crates_expanded);
    } else {
        regular_collections(theme, selected_id, sort);
    }
}

#[tessera]
fn regular_collections(theme: CupertinoTheme, selected_id: State<usize>, sort: State<TableSort>) {
    let current_sort = sort.get();
    let rows = sorted_pipelines(current_sort);
    let selected_pos = rows.iter().position(|row| row.id == selected_id.get());
    let elevated = theme.tertiary_system_background();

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
                    let table_card = pipeline_table_card(
                        rows.clone(),
                        current_sort,
                        selected_id,
                        sort,
                        elevated,
                        theme,
                    );
                    if let Some(pos) = selected_pos {
                        table_card.selected_pos(pos);
                    }
                    spacer().modifier(Modifier::new().height(Dp(16.0)));
                    outline_hierarchy_card(elevated, theme);
                });
        });
}

#[tessera]
fn pipeline_table_card(
    rows: Vec<PipelineRow>,
    current_sort: TableSort,
    selected_pos: Option<usize>,
    selected_id: State<usize>,
    sort: State<TableSort>,
    elevated: Color,
    theme: CupertinoTheme,
) {
    let title = I18N.text("ui-cupertino-collections-table-title");
    let header_title = title.clone();
    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::TableCells);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            let rows = rows.clone();
            column()
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .background_with_shape(
                            elevated,
                            Shape::continuous_rounded_rectangle(Dp(12.0)),
                        )
                        .padding_all(Dp(8.0)),
                )
                .children(move || {
                    let cell_rows = rows.clone();
                    let select_rows = rows.clone();
                    let table_widget = table(
                        vec![
                            TableColumn::new(I18N.text("ui-cupertino-collections-col-pipeline")),
                            TableColumn::new(I18N.text("ui-cupertino-collections-col-subsystem")),
                            TableColumn::new(I18N.text("ui-cupertino-collections-col-gpu-time"))
                                .width(Dp(108.0)),
                            TableColumn::new(I18N.text("ui-cupertino-collections-col-status"))
                                .width(Dp(124.0)),
                        ],
                        rows.len(),
                    )
                    .sort(current_sort)
                    .on_sort(move |next| sort.set(next))
                    .on_select(move |index| {
                        if let Some(entry) = select_rows.get(index) {
                            selected_id.set(entry.id);
                        }
                    })
                    .modifier(Modifier::new().fill_max_width().height(Dp(224.0)))
                    .cell(move |(row_idx, col_idx)| {
                        if let Some(entry) = cell_rows.get(row_idx).copied() {
                            pipeline_table_cell(entry, col_idx, theme);
                        }
                    });
                    if let Some(pos) = selected_pos {
                        table_widget.selection(pos);
                    }
                });
        });
}

#[tessera]
fn outline_hierarchy_card(elevated: Color, theme: CupertinoTheme) {
    let title = I18N.text("ui-cupertino-collections-outline-title");
    let header_title = title.clone();
    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::ListIndent);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .background_with_shape(
                            elevated,
                            Shape::continuous_rounded_rectangle(Dp(16.0)),
                        )
                        .padding_symmetric(Dp(14.0), Dp(10.0)),
                )
                .children(move || {
                    outline_group(workspace_tree()).row(move |item| {
                        outline_file_row(item.title.clone(), theme);
                    });
                });
        });
}

#[tessera]
fn pipeline_table_cell(entry: PipelineRow, column: usize, theme: CupertinoTheme) {
    match column {
        0 => {
            text(entry.pipeline)
                .style(TextStyle::subheadline_emphasized())
                .single_line(true);
        }
        1 => {
            text(I18N.text(entry.category_key))
                .style(TextStyle::subheadline())
                .color(theme.secondary_label_color())
                .single_line(true);
        }
        2 => {
            text(format!("{:.2} ms", entry.frame_time_ms))
                .style(TextStyle::subheadline())
                .single_line(true);
        }
        _ => {
            status_pill(I18N.text(entry.status_key), theme.system_green());
        }
    }
}

#[tessera]
fn outline_file_row(title: String, theme: CupertinoTheme, tint_override: Option<Color>) {
    let (symbol, default_tint, size_text) = file_meta(&title, theme);
    let tint = tint_override.unwrap_or(default_tint);
    let secondary = theme.secondary_label_color();
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .fill_max_width()
                .padding_symmetric(Dp::ZERO, Dp(6.0)),
        )
        .children(move || {
            let icon_size = match symbol {
                CupertinoSymbol::CapsuleFill => Dp(27.0),
                CupertinoSymbol::TableCellsFill => Dp(25.0),
                _ => Dp(20.0),
            };
            cupertino_symbol(symbol, icon_size).color(tint);
            spacer().modifier(Modifier::new().width(Dp(10.0)));
            text(title.clone())
                .style(TextStyle::body())
                .single_line(true);
            spacer().modifier(Modifier::new().weight(1.0));
            text(size_text.clone())
                .style(TextStyle::caption1())
                .color(secondary)
                .single_line(true);
        });
}

#[tessera]
fn compact_collections(theme: CupertinoTheme, crates_expanded: State<bool>) {
    let green = theme.system_green();
    let secondary = theme.secondary_label_color();

    list()
        .style(ListStyle::InsetGrouped)
        .modifier(Modifier::new().fill_max_size())
        .content(move || {
            list_section()
                .header(I18N.text("ui-cupertino-collections-disclosure-header"))
                .content(move || {
                    list_row(0).content(move || {
                        disclosure_group("crates/tessera-components")
                            .header(move || {
                                outline_file_row("crates/tessera-components".into(), theme);
                            })
                            .expanded(crates_expanded.get())
                            .on_expanded_change(move |open| crates_expanded.set(open))
                            .modifier(Modifier::new().fill_max_width())
                            .content(move || {
                                for name in ["glass.rs", "button.rs", "table.rs"] {
                                    outline_file_row(name.into(), theme);
                                }
                            });
                    });
                    list_row(1).content(move || {
                        outline_file_row("pipelines/liquid_glass.wgsl".into(), theme)
                            .tint_override(theme.tint_color());
                    });
                });

            list_section()
                .header(I18N.text("ui-cupertino-collections-pipelines-header"))
                .content(move || {
                    for (idx, entry) in PIPELINES.iter().copied().enumerate() {
                        list_row(10 + idx)
                            .accessibility_label(entry.pipeline)
                            .content(move || {
                                row()
                                    .cross_axis_alignment(CrossAxisAlignment::Center)
                                    .modifier(Modifier::new().fill_max_width())
                                    .children(move || {
                                        column().modifier(Modifier::new().weight(1.0)).children(
                                            move || {
                                                text(entry.pipeline)
                                                    .style(TextStyle::body().with_weight(500))
                                                    .single_line(true);
                                                text(I18N.text(entry.category_key))
                                                    .style(TextStyle::caption1())
                                                    .color(secondary)
                                                    .single_line(true);
                                            },
                                        );
                                        column()
                                            .cross_axis_alignment(CrossAxisAlignment::End)
                                            .children(move || {
                                                text(format!("{:.2} ms", entry.frame_time_ms))
                                                    .style(TextStyle::subheadline())
                                                    .single_line(true);
                                                text(I18N.text(entry.status_key))
                                                    .style(TextStyle::caption2().with_weight(600))
                                                    .color(green)
                                                    .single_line(true);
                                            });
                                    });
                            });
                    }
                    spacer().modifier(Modifier::new().height(Dp(84.0)));
                });
        });
}
