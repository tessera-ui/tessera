//! Apple HIG Components Gallery landing page with live miniature widget previews, search, and
//! category filtering.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        button::{ButtonStyle, button},
        content_unavailable_view::content_unavailable_view,
        divider::divider,
        gauge::{GaugeStyle, gauge},
        glass::{GlassMaterial, glass},
        glass_group::glass_group,
        picker::{PickerStyle, picker},
        progress::{ProgressViewStyle, progress_view},
        scroll_view::scroll_view,
        slider::slider,
        text::text,
        text_field::search_field,
        theme::{Appearance, ControlSize, CupertinoTheme, LiquidGlassPreference, TextStyle},
        toggle::{ToggleStyle, toggle},
    },
    flow_row::flow_row,
    image::image,
    modifier::ModifierExt as _,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};
use tessera_foundation::modifier::{ClickableArgs, ModifierExt as _, Padding};
use tessera_ui::{Callback, Color, Dp, Modifier, accesskit::Role, tessera, use_context};

use crate::res::I18N;

use super::{
    CupertinoDestination, HigCategory, ShowcaseEnv,
    environment_panel::liquid_glass_level_label,
    shared::{CupertinoSymbol, cupertino_symbol, mesh_gradient_image, status_pill},
};

/// Renders the responsive Cupertino HIG Components Gallery with live miniature previews.
#[tessera]
pub(crate) fn gallery_screen(env: ShowcaseEnv, theme: CupertinoTheme) {
    let width = env.viewport_width.get();
    let compact = env.is_compact();
    let query = env.gallery_query.get();
    let selected_cat = env.gallery_category.get();
    let columns = if width < Dp(640.0) {
        1
    } else if width < Dp(1160.0) {
        2
    } else {
        3
    };
    let horizontal_pad = if compact { Dp(20.0) } else { Dp(28.0) };
    let bottom_pad = if compact { Dp(104.0) } else { Dp(44.0) };

    scroll_view()
        .modifier(Modifier::new().fill_max_size())
        .content_padding(Padding {
            left: horizontal_pad,
            right: horizontal_pad,
            top: Dp(8.0),
            bottom: bottom_pad,
        })
        .child(move || {
            boxed()
                .alignment(Alignment::TopCenter)
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    column()
                        .modifier(Modifier::new().fill_max_width().size_in(
                            None,
                            Some(Dp(1160.0)),
                            None,
                            None,
                        ))
                        .children(move || {
                            gallery_hero(env, theme, compact);
                            spacer().modifier(Modifier::new().height(Dp(18.0)));

                            if compact {
                                search_field()
                                    .placeholder(
                                        I18N.text("ui-cupertino-gallery-search-placeholder"),
                                    )
                                    .initial_text(query.clone())
                                    .accessibility_label(
                                        I18N.text("ui-cupertino-gallery-search-label"),
                                    )
                                    .on_change(move |next: String| {
                                        env.gallery_query.set(next.clone());
                                        next
                                    })
                                    .modifier(Modifier::new().fill_max_width());
                                spacer().modifier(Modifier::new().height(Dp(14.0)));
                            }

                            category_filter_strip(env, theme).selected_optional(selected_cat);
                            spacer().modifier(Modifier::new().height(Dp(20.0)));

                            let mut total_matches = 0usize;
                            for category in HigCategory::ALL {
                                if selected_cat.is_some_and(|filter| filter != category) {
                                    continue;
                                }
                                let mut entries = Vec::new();
                                for dest in CupertinoDestination::PAGES {
                                    if dest.category() == Some(category)
                                        && dest.matches_query(&query)
                                    {
                                        entries.push(dest);
                                    }
                                }
                                if entries.is_empty() {
                                    continue;
                                }
                                total_matches += entries.len();
                                category_section(env, theme, category, entries, columns);
                                spacer().modifier(Modifier::new().height(Dp(24.0)));
                            }

                            if total_matches == 0 {
                                content_unavailable_view(I18N.text("ui-cupertino-no-results"))
                                    .icon(move || {
                                        cupertino_symbol(
                                            CupertinoSymbol::SparkleMagnifyingGlass,
                                            Dp(44.0),
                                        )
                                        .color(theme.secondary_label_color());
                                    })
                                    .description(I18N.text("ui-cupertino-no-results-description"))
                                    .actions(move || {
                                        button(I18N.text("ui-cupertino-clear-search"))
                                            .style(ButtonStyle::BorderedProminent)
                                            .on_click(move || {
                                                env.gallery_query.set(String::new());
                                                env.gallery_category.set(None);
                                            });
                                    })
                                    .modifier(Modifier::new().fill_max_width().height(Dp(260.0)));
                            }
                        });
                });
        });
}

#[tessera]
fn gallery_hero(env: ShowcaseEnv, theme: CupertinoTheme, compact: bool) {
    let mesh = mesh_gradient_image([
        [
            theme.system_indigo(),
            theme.system_cyan(),
            theme.system_mint(),
        ],
        [
            theme.system_purple(),
            theme.system_blue(),
            theme.system_teal(),
        ],
        [
            theme.system_pink(),
            theme.system_orange(),
            theme.system_blue(),
        ],
    ]);
    let appearance_label = I18N.text(if theme.appearance == Appearance::Dark {
        "ui-cupertino-dark"
    } else {
        "ui-cupertino-light"
    });
    let idiom_label = I18N.text(if env.idiom.get().is_touch() {
        "ui-cupertino-idiom-touch"
    } else {
        "ui-cupertino-idiom-desktop"
    });
    let glass_pref = use_context::<LiquidGlassPreference>()
        .map(|ctx| ctx.get())
        .unwrap_or_default();
    let reduced = glass_pref.resolve_reduce_transparency();
    let tint_value = env
        .glass_tint_amount
        .get()
        .unwrap_or_else(|| f64::from(glass_pref.resolve_tint_amount()));
    let glass_label = liquid_glass_level_label(tint_value, reduced);
    let pill_ink = if theme.appearance == Appearance::Dark {
        Color::WHITE
    } else {
        Color::BLACK.with_alpha(0.88)
    };

    let meta_label = format!("{appearance_label} · {idiom_label} · {glass_label}");
    boxed()
        .alignment(Alignment::TopStart)
        .modifier(Modifier::new().fill_max_width().height(if compact {
            Dp(288.0)
        } else {
            Dp(252.0)
        }))
        .children(move || {
            image().painter(mesh.clone()).modifier(
                Modifier::new()
                    .fill_max_size()
                    .clip_shape(Shape::continuous_rounded_rectangle(Dp(26.0))),
            );
            column()
                .modifier(Modifier::new().fill_max_size().padding_all(if compact {
                    Dp(20.0)
                } else {
                    Dp(24.0)
                }))
                .children(move || {
                    let top_meta_label = meta_label.clone();
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            text(I18N.text("ui-cupertino-gallery-eyebrow"))
                                .style(TextStyle::caption1().with_weight(600))
                                .color(Color::WHITE.with_alpha(0.88))
                                .single_line(true);
                            if !compact {
                                spacer().modifier(Modifier::new().weight(1.0));
                                hero_meta_chip(top_meta_label.clone());
                            }
                        });
                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                    text(I18N.text("ui-cupertino-gallery-hero-title"))
                        .style(
                            if compact {
                                TextStyle::title2()
                            } else {
                                TextStyle::title1()
                            }
                            .with_weight(700),
                        )
                        .color(Color::WHITE);
                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                    text(I18N.text("ui-cupertino-gallery-hero-subtitle"))
                        .style(TextStyle::subheadline())
                        .color(Color::WHITE.with_alpha(0.90));
                    spacer().modifier(Modifier::new().weight(1.0));
                    flow_row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .item_spacing(Dp(10.0))
                        .line_spacing(Dp(10.0))
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            glass()
                                .material(GlassMaterial::Regular)
                                .accessibility_role(Role::Button)
                                .accessibility_label(I18N.text("ui-cupertino-cta-liquid-glass"))
                                .on_click(move || {
                                    env.open_destination(CupertinoDestination::LiquidGlass);
                                })
                                .child(move || {
                                    row()
                                        .cross_axis_alignment(CrossAxisAlignment::Center)
                                        .modifier(
                                            Modifier::new().padding_symmetric(Dp(14.0), Dp(9.0)),
                                        )
                                        .children(move || {
                                            cupertino_symbol(CupertinoSymbol::Sparkles, Dp(14.5))
                                                .color(pill_ink);
                                            spacer().modifier(Modifier::new().width(Dp(6.0)));
                                            text(I18N.text("ui-cupertino-cta-liquid-glass"))
                                                .style(TextStyle::subheadline_emphasized())
                                                .color(pill_ink)
                                                .single_line(true);
                                        });
                                });
                            glass()
                                .material(GlassMaterial::Clear)
                                .accessibility_role(Role::Button)
                                .accessibility_label(I18N.text("ui-cupertino-cta-customize"))
                                .on_click(move || {
                                    env.inspector_open.set(true);
                                })
                                .child(move || {
                                    row()
                                        .cross_axis_alignment(CrossAxisAlignment::Center)
                                        .modifier(
                                            Modifier::new().padding_symmetric(Dp(14.0), Dp(9.0)),
                                        )
                                        .children(move || {
                                            cupertino_symbol(CupertinoSymbol::Gear, Dp(14.5))
                                                .color(pill_ink);
                                            spacer().modifier(Modifier::new().width(Dp(6.0)));
                                            text(I18N.text("ui-cupertino-cta-customize"))
                                                .style(TextStyle::subheadline_emphasized())
                                                .color(pill_ink)
                                                .single_line(true);
                                        });
                                });
                            if compact {
                                hero_meta_chip(meta_label.clone());
                            }
                        });
                });
        });
}

#[tessera]
fn hero_meta_chip(label: String) {
    let shape = Shape::continuous_rounded_rectangle(Dp(14.0));
    boxed()
        .alignment(Alignment::Center)
        .modifier(
            Modifier::new()
                .background_with_shape(Color::BLACK.with_alpha(0.24), shape)
                .padding_symmetric(Dp(11.0), Dp(6.0)),
        )
        .children(move || {
            text(label.clone())
                .style(TextStyle::caption1().with_weight(600))
                .color(Color::WHITE.with_alpha(0.95))
                .single_line(true);
        });
}

#[tessera]
fn category_filter_strip(env: ShowcaseEnv, theme: CupertinoTheme, selected: Option<HigCategory>) {
    flow_row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .item_spacing(Dp(8.0))
        .line_spacing(Dp(8.0))
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            filter_chip(
                I18N.text("ui-cupertino-scope-all"),
                selected.is_none(),
                theme.tint_color(),
                theme,
                Callback::new(move || env.gallery_category.set(None)),
            );
            for category in HigCategory::ALL {
                let active = selected == Some(category);
                filter_chip(
                    category.short_title(),
                    active,
                    category.accent_color(theme),
                    theme,
                    Callback::new(move || {
                        env.gallery_category
                            .set(if active { None } else { Some(category) });
                    }),
                );
            }
        });
}

#[tessera]
fn filter_chip(
    label: String,
    active: bool,
    accent: Color,
    theme: CupertinoTheme,
    on_click: Callback,
) {
    let bg = if active {
        accent
    } else {
        theme.secondary_system_grouped_background()
    };
    let fg = if active {
        Color::WHITE
    } else {
        theme.label_color()
    };
    let border = if active {
        accent
    } else {
        theme.separator_color().with_alpha(0.32)
    };
    let shape = Shape::continuous_rounded_rectangle(Dp(16.0));
    boxed()
        .alignment(Alignment::Center)
        .modifier(
            Modifier::new()
                .background_with_shape(bg, shape)
                .border_with_shape(Dp(0.5), border, shape)
                .clickable(ClickableArgs {
                    on_click,
                    role: Some(Role::Button),
                    label: Some(label.clone()),
                    ..Default::default()
                })
                .padding_symmetric(Dp(13.0), Dp(7.0)),
        )
        .children(move || {
            text(label.clone())
                .style(TextStyle::subheadline().with_weight(if active { 600 } else { 500 }))
                .color(fg)
                .single_line(true);
        });
}

#[tessera]
fn category_section(
    env: ShowcaseEnv,
    theme: CupertinoTheme,
    category: HigCategory,
    entries: Vec<CupertinoDestination>,
    columns: usize,
) {
    let count = entries.len();
    let accent = category.accent_color(theme);

    column()
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    text(category.title())
                        .style(TextStyle::title3_emphasized())
                        .single_line(true);
                    spacer().modifier(Modifier::new().width(Dp(8.0)));
                    status_pill(count.to_string(), accent);
                });
            spacer().modifier(Modifier::new().height(Dp(12.0)));
            for chunk in entries.chunks(columns) {
                let row_items = chunk.to_vec();
                row()
                    .cross_axis_alignment(CrossAxisAlignment::Stretch)
                    .modifier(Modifier::new().fill_max_width())
                    .children(move || {
                        for col_idx in 0..columns {
                            if col_idx > 0 {
                                spacer().modifier(Modifier::new().width(Dp(14.0)));
                            }
                            if let Some(&dest) = row_items.get(col_idx) {
                                boxed()
                                    .modifier(Modifier::new().weight(1.0))
                                    .children(move || {
                                        gallery_card(env, theme, dest);
                                    });
                            } else {
                                spacer().modifier(Modifier::new().weight(1.0));
                            }
                        }
                    });
                spacer().modifier(Modifier::new().height(Dp(14.0)));
            }
        });
}

#[tessera]
fn gallery_card(env: ShowcaseEnv, theme: CupertinoTheme, dest: CupertinoDestination) {
    let title = dest.title();
    let subtitle = dest.subtitle();
    let accent = dest.accent_color(theme);
    let card_bg = theme.secondary_system_grouped_background();
    let border = theme.separator_color().with_alpha(0.32);
    let secondary = theme.secondary_label_color();
    let shape = Shape::continuous_rounded_rectangle(Dp(20.0));
    let access_label = I18N.format("ui-cupertino-open-page", [("title", title.clone().into())]);

    column()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .background_with_shape(card_bg, shape)
                .border_with_shape(Dp(0.5), border, shape)
                .clickable(ClickableArgs {
                    on_click: Callback::new(move || env.open_destination(dest)),
                    role: Some(Role::Button),
                    label: Some(access_label),
                    ..Default::default()
                })
                .padding_all(Dp(12.0)),
        )
        .children(move || {
            preview_stage(dest, theme, accent);
            spacer().modifier(Modifier::new().height(Dp(12.0)));
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    cupertino_symbol(dest.symbol(), Dp(16.0)).color(accent);
                    spacer().modifier(Modifier::new().width(Dp(7.0)));
                    text(title.clone())
                        .style(TextStyle::headline())
                        .single_line(true)
                        .modifier(Modifier::new().weight(1.0));
                    cupertino_symbol(CupertinoSymbol::ChevronRight, Dp(11.0))
                        .color(secondary.with_alpha(0.65));
                });
            spacer().modifier(Modifier::new().height(Dp(4.0)));
            text(subtitle.clone())
                .style(TextStyle::footnote())
                .color(secondary);
        });
}

#[tessera]
fn preview_stage(dest: CupertinoDestination, theme: CupertinoTheme, accent: Color) {
    let stage_bg = accent.with_alpha(if theme.appearance == Appearance::Dark {
        0.16
    } else {
        0.08
    });
    let stage_shape = Shape::continuous_rounded_rectangle(Dp(14.0));
    let surface = theme.secondary_system_grouped_background();
    let sep = theme.separator_color().with_alpha(0.35);

    boxed()
        .alignment(Alignment::Center)
        .modifier(
            Modifier::new()
                .fill_max_width()
                .height(Dp(108.0))
                .background_with_shape(stage_bg, stage_shape)
                .clip_shape(stage_shape)
                .padding_all(Dp(12.0)),
        )
        .children(move || match dest {
            CupertinoDestination::LiquidGlass => {
                let bg = mesh_gradient_image([
                    [
                        theme.system_cyan(),
                        theme.system_blue(),
                        theme.system_indigo(),
                    ],
                    [
                        theme.system_pink(),
                        theme.system_purple(),
                        theme.system_teal(),
                    ],
                    [
                        theme.system_orange(),
                        theme.system_yellow(),
                        theme.system_mint(),
                    ],
                ]);
                boxed()
                    .alignment(Alignment::Center)
                    .modifier(Modifier::new().fill_max_size())
                    .children(move || {
                        image().painter(bg.clone()).modifier(
                            Modifier::new()
                                .fill_max_size()
                                .clip_shape(Shape::continuous_rounded_rectangle(Dp(10.0))),
                        );
                        glass_group().spacing(Dp(12.0)).gap(Dp(8.0)).child(move || {
                            glass().material(GlassMaterial::Regular).child(|| {
                                boxed()
                                    .modifier(Modifier::new().padding_symmetric(Dp(12.0), Dp(6.0)))
                                    .children(|| {
                                        cupertino_symbol(CupertinoSymbol::Play, Dp(12.0));
                                    });
                            });
                            glass()
                                .material(GlassMaterial::Clear)
                                .tint(theme.system_cyan())
                                .child(|| {
                                    boxed()
                                        .modifier(
                                            Modifier::new().padding_symmetric(Dp(12.0), Dp(6.0)),
                                        )
                                        .children(|| {
                                            cupertino_symbol(CupertinoSymbol::Sparkles, Dp(12.0));
                                        });
                                });
                        });
                    });
            }
            CupertinoDestination::Foundations => {
                column()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        text("Aa")
                            .style(TextStyle::title1().with_weight(700))
                            .single_line(true);
                        spacer().modifier(Modifier::new().height(Dp(8.0)));
                        row().children(move || {
                            for color in [
                                theme.system_blue(),
                                theme.system_cyan(),
                                theme.system_purple(),
                                theme.system_pink(),
                                theme.system_orange(),
                            ] {
                                boxed().modifier(
                                    Modifier::new()
                                        .size(Dp(18.0), Dp(18.0))
                                        .background_with_shape(
                                            color,
                                            Shape::continuous_rounded_rectangle(Dp(9.0)),
                                        ),
                                );
                                spacer().modifier(Modifier::new().width(Dp(6.0)));
                            }
                        });
                    });
            }
            CupertinoDestination::Buttons => {
                row()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(|| {
                        button(I18N.text("ui-cupertino-preview-action"))
                            .style(ButtonStyle::BorderedProminent)
                            .control_size(ControlSize::Small);
                        spacer().modifier(Modifier::new().width(Dp(8.0)));
                        button(I18N.text("ui-cupertino-preview-more"))
                            .style(ButtonStyle::Bordered)
                            .control_size(ControlSize::Small);
                    });
            }
            CupertinoDestination::Menus => {
                row()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .modifier(
                        Modifier::new()
                            .background_with_shape(
                                surface,
                                Shape::continuous_rounded_rectangle(Dp(10.0)),
                            )
                            .border_with_shape(
                                Dp(0.5),
                                sep,
                                Shape::continuous_rounded_rectangle(Dp(10.0)),
                            )
                            .padding_symmetric(Dp(12.0), Dp(8.0)),
                    )
                    .children(move || {
                        cupertino_symbol(CupertinoSymbol::MenuSelection, Dp(16.0)).color(accent);
                        spacer().modifier(Modifier::new().width(Dp(8.0)));
                        text(I18N.text("ui-cupertino-page-menus-title"))
                            .style(TextStyle::subheadline_emphasized())
                            .single_line(true);
                        spacer().modifier(Modifier::new().width(Dp(10.0)));
                        cupertino_symbol(CupertinoSymbol::SortArrows, Dp(12.0))
                            .color(theme.secondary_label_color());
                    });
            }
            CupertinoDestination::Toggles => {
                row()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(|| {
                        toggle(true)
                            .style(ToggleStyle::Switch)
                            .control_size(ControlSize::Small);
                        spacer().modifier(Modifier::new().width(Dp(14.0)));
                        toggle(true)
                            .style(ToggleStyle::Checkbox)
                            .control_size(ControlSize::Small);
                    });
            }
            CupertinoDestination::Pickers => {
                picker(
                    0,
                    vec![
                        I18N.text("ui-cupertino-preview-day"),
                        I18N.text("ui-cupertino-preview-week"),
                    ],
                )
                .style(PickerStyle::Segmented)
                .modifier(Modifier::new().width(Dp(180.0)));
            }
            CupertinoDestination::SlidersAndSteppers => {
                slider(0.5)
                    .tick_marks(3)
                    .modifier(Modifier::new().width(Dp(180.0)));
            }
            CupertinoDestination::TextFieldsAndSearch => {
                row()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .modifier(
                        Modifier::new()
                            .width(Dp(200.0))
                            .background_with_shape(
                                surface,
                                Shape::continuous_rounded_rectangle(Dp(18.0)),
                            )
                            .border_with_shape(
                                Dp(0.5),
                                sep,
                                Shape::continuous_rounded_rectangle(Dp(18.0)),
                            )
                            .padding_symmetric(Dp(12.0), Dp(8.0)),
                    )
                    .children(move || {
                        cupertino_symbol(CupertinoSymbol::MagnifyingGlass, Dp(14.0))
                            .color(theme.secondary_label_color());
                        spacer().modifier(Modifier::new().width(Dp(8.0)));
                        text(I18N.text("ui-cupertino-gallery-search-placeholder"))
                            .style(TextStyle::subheadline())
                            .color(theme.secondary_label_color())
                            .single_line(true);
                    });
            }
            CupertinoDestination::DateAndColorPickers => {
                row()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        boxed()
                            .modifier(
                                Modifier::new()
                                    .background_with_shape(
                                        surface,
                                        Shape::continuous_rounded_rectangle(Dp(10.0)),
                                    )
                                    .border_with_shape(
                                        Dp(0.5),
                                        sep,
                                        Shape::continuous_rounded_rectangle(Dp(10.0)),
                                    )
                                    .padding_symmetric(Dp(10.0), Dp(6.0)),
                            )
                            .children(|| {
                                text("Dec 30")
                                    .style(TextStyle::subheadline_emphasized())
                                    .single_line(true);
                            });
                        spacer().modifier(Modifier::new().width(Dp(10.0)));
                        boxed().modifier(
                            Modifier::new()
                                .size(Dp(26.0), Dp(26.0))
                                .background_with_shape(
                                    theme.system_pink(),
                                    Shape::continuous_rounded_rectangle(Dp(13.0)),
                                )
                                .border_with_shape(
                                    Dp(2.0),
                                    surface,
                                    Shape::continuous_rounded_rectangle(Dp(13.0)),
                                ),
                        );
                    });
            }
            CupertinoDestination::ProgressAndGauges => {
                row()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        gauge(0.72)
                            .style(GaugeStyle::AccessoryCircularCapacity)
                            .current_value_label(|| {
                                text("72")
                                    .style(TextStyle::caption1().with_weight(600))
                                    .single_line(true);
                            });
                        spacer().modifier(Modifier::new().width(Dp(16.0)));
                        progress_view()
                            .value(0.68)
                            .style(ProgressViewStyle::Linear)
                            .modifier(Modifier::new().width(Dp(110.0)));
                    });
            }
            CupertinoDestination::ContentUnavailable => {
                column()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        cupertino_symbol(CupertinoSymbol::Tray, Dp(28.0))
                            .color(theme.secondary_label_color());
                        spacer().modifier(Modifier::new().height(Dp(4.0)));
                        text(I18N.text("ui-cupertino-no-results"))
                            .style(TextStyle::caption1().with_weight(600))
                            .color(theme.secondary_label_color())
                            .single_line(true);
                    });
            }
            CupertinoDestination::ListsAndForms => {
                column()
                    .modifier(
                        Modifier::new()
                            .width(Dp(190.0))
                            .background_with_shape(
                                surface,
                                Shape::continuous_rounded_rectangle(Dp(12.0)),
                            )
                            .border_with_shape(
                                Dp(0.5),
                                sep,
                                Shape::continuous_rounded_rectangle(Dp(12.0)),
                            )
                            .padding_symmetric(Dp(12.0), Dp(8.0)),
                    )
                    .children(move || {
                        row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(move || {
                                cupertino_symbol(CupertinoSymbol::Wifi, Dp(14.0))
                                    .color(theme.system_blue());
                                spacer().modifier(Modifier::new().width(Dp(8.0)));
                                text("Wi-Fi")
                                    .style(TextStyle::caption1().with_weight(500))
                                    .single_line(true);
                            });
                        spacer().modifier(Modifier::new().height(Dp(6.0)));
                        divider();
                        spacer().modifier(Modifier::new().height(Dp(6.0)));
                        row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(move || {
                                cupertino_symbol(CupertinoSymbol::Airplane, Dp(14.0))
                                    .color(theme.system_orange());
                                spacer().modifier(Modifier::new().width(Dp(8.0)));
                                text("Focus")
                                    .style(TextStyle::caption1().with_weight(500))
                                    .single_line(true);
                            });
                    });
            }
            CupertinoDestination::TablesAndGrids => {
                column()
                    .modifier(
                        Modifier::new()
                            .width(Dp(196.0))
                            .background_with_shape(
                                surface,
                                Shape::continuous_rounded_rectangle(Dp(10.0)),
                            )
                            .border_with_shape(
                                Dp(0.5),
                                sep,
                                Shape::continuous_rounded_rectangle(Dp(10.0)),
                            )
                            .padding_all(Dp(8.0)),
                    )
                    .children(move || {
                        for row_idx in 0..3 {
                            if row_idx > 0 {
                                spacer().modifier(Modifier::new().height(Dp(5.0)));
                            }
                            row()
                                .modifier(Modifier::new().fill_max_width())
                                .children(move || {
                                    for col_idx in 0..3 {
                                        if col_idx > 0 {
                                            spacer().modifier(Modifier::new().width(Dp(6.0)));
                                        }
                                        let bar_color = if row_idx == 0 {
                                            accent.with_alpha(0.55)
                                        } else {
                                            theme.separator_color().with_alpha(0.35)
                                        };
                                        boxed().modifier(
                                            Modifier::new()
                                                .weight(1.0)
                                                .height(Dp(10.0))
                                                .background_with_shape(
                                                    bar_color,
                                                    Shape::continuous_rounded_rectangle(Dp(4.0)),
                                                ),
                                        );
                                    }
                                });
                        }
                    });
            }
            CupertinoDestination::NavigationAndToolbars => {
                glass_group().spacing(Dp(10.0)).gap(Dp(8.0)).child(move || {
                    glass().material(GlassMaterial::Regular).child(move || {
                        row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .modifier(Modifier::new().padding_symmetric(Dp(14.0), Dp(8.0)))
                            .children(move || {
                                cupertino_symbol(CupertinoSymbol::ChevronLeft, Dp(13.0))
                                    .color(accent);
                                spacer().modifier(Modifier::new().width(Dp(14.0)));
                                cupertino_symbol(CupertinoSymbol::SidebarSquares, Dp(15.0));
                                spacer().modifier(Modifier::new().width(Dp(14.0)));
                                cupertino_symbol(CupertinoSymbol::ShareUp, Dp(15.0));
                            });
                    });
                });
            }
            CupertinoDestination::Presentations => {
                column()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .modifier(
                        Modifier::new()
                            .width(Dp(176.0))
                            .background_with_shape(
                                surface,
                                Shape::continuous_rounded_rectangle(Dp(14.0)),
                            )
                            .border_with_shape(
                                Dp(0.5),
                                sep,
                                Shape::continuous_rounded_rectangle(Dp(14.0)),
                            )
                            .padding_symmetric(Dp(14.0), Dp(8.0)),
                    )
                    .children(move || {
                        boxed().modifier(
                            Modifier::new()
                                .size(Dp(34.0), Dp(4.0))
                                .background_with_shape(
                                    theme.separator_color().with_alpha(0.55),
                                    Shape::continuous_rounded_rectangle(Dp(2.0)),
                                ),
                        );
                        spacer().modifier(Modifier::new().height(Dp(10.0)));
                        text(I18N.text("ui-cupertino-page-presentations-title"))
                            .style(TextStyle::caption1().with_weight(600))
                            .single_line(true);
                        spacer().modifier(Modifier::new().height(Dp(3.0)));
                        text("Sheet · Popover · Alert")
                            .style(TextStyle::caption2())
                            .color(theme.secondary_label_color())
                            .single_line(true);
                    });
            }
            CupertinoDestination::Gallery => {}
        });
}
