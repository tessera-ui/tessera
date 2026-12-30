//! Foundations HIG specification pages: Liquid Glass materials and Color, Typography & Layout.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        button::{ButtonStyle, button},
        divider::divider,
        glass::{GlassMaterial, glass},
        glass_group::glass_group,
        group_box::group_box,
        slider::slider,
        text::text,
        theme::{Appearance, ControlSize, CupertinoTheme, LiquidGlassPreference, TextStyle},
    },
    flow_row::flow_row,
    image::image,
    modifier::ModifierExt as _,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};
use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{Color, Dp, Modifier, State, accesskit::Role, remember, tessera, use_context};

use crate::res::I18N;

use super::{
    CupertinoDestination, ShowcaseEnv,
    article::{
        GuidanceItem, SpecRow, hig_article, hig_card, hig_guidance_pair, hig_platform_note,
        hig_spec_card, hig_stage,
    },
    environment_panel::liquid_glass_level_label,
    shared::{
        CupertinoSymbol, blend_over, cupertino_symbol, linear_gradient_image, mesh_gradient_image,
    },
};

/// Interactive HIG specification page for Liquid Glass refraction, tinting, fusion, and Reduce Transparency.
#[tessera]
pub(crate) fn liquid_glass_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::LiquidGlass;
    let compact = env.is_compact();
    let playback = remember(|| true);
    let fusion_spacing = remember(|| 24.0f64);

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(dest.previous())
    .next_optional(dest.next())
    .playground(move || {
        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hero_refraction_stage(theme, playback, compact);
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                glass_personalization_card(env, theme);
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                material_comparison_card(theme, compact);
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                fusion_playground_card(theme, fusion_spacing);
            });
    })
    .guidelines(move || {
        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_guidance_pair(
                    vec![
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-glass-do-1-title"),
                            I18N.text("ui-cupertino-guide-glass-do-1-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-glass-do-2-title"),
                            I18N.text("ui-cupertino-guide-glass-do-2-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-glass-do-3-title"),
                            I18N.text("ui-cupertino-guide-glass-do-3-body"),
                        ),
                    ],
                    vec![
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-glass-dont-1-title"),
                            I18N.text("ui-cupertino-guide-glass-dont-1-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-glass-dont-2-title"),
                            I18N.text("ui-cupertino-guide-glass-dont-2-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-glass-dont-3-title"),
                            I18N.text("ui-cupertino-guide-glass-dont-3-body"),
                        ),
                    ],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-glass-touch"),
                    I18N.text("ui-cupertino-platform-glass-desktop"),
                    compact,
                );
            });
    })
    .accessibility(move || {
        hig_spec_card(
            I18N.text("ui-cupertino-spec-title"),
            vec![
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-reduce-transparency"),
                    I18N.text("ui-cupertino-spec-glass-reduce"),
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-system-sync"),
                    I18N.text("ui-cupertino-spec-glass-sync"),
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-invalidation"),
                    I18N.text("ui-cupertino-spec-glass-paint-only"),
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-contrast"),
                    I18N.text("ui-cupertino-spec-glass-contrast"),
                ),
            ],
        );
    });
}

#[tessera]
fn hero_refraction_stage(theme: CupertinoTheme, playback: State<bool>, compact: bool) {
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
            theme.system_yellow(),
        ],
    ]);
    let active = playback.get();
    let ink = theme.glass_ink_color();
    let cyan = theme.system_cyan();
    let pill_ink = if theme.appearance == Appearance::Dark {
        Color::WHITE
    } else {
        Color::BLACK.with_alpha(0.88)
    };

    boxed()
        .alignment(Alignment::TopStart)
        .modifier(Modifier::new().fill_max_width().height(Dp(248.0)))
        .children(move || {
            image().painter(mesh.clone()).modifier(
                Modifier::new()
                    .fill_max_size()
                    .clip_shape(Shape::continuous_rounded_rectangle(Dp(24.0))),
            );
            column()
                .modifier(Modifier::new().fill_max_size().padding_all(Dp(22.0)))
                .children(move || {
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Start)
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            column()
                                .modifier(Modifier::new().weight(1.0))
                                .children(move || {
                                    text(I18N.text("ui-cupertino-glass-stage-eyebrow"))
                                        .style(TextStyle::caption1().with_weight(600))
                                        .color(Color::WHITE.with_alpha(0.88))
                                        .single_line(true);
                                    spacer().modifier(Modifier::new().height(Dp(4.0)));
                                    text(I18N.text("ui-cupertino-glass-stage-title"))
                                        .style(
                                            if compact {
                                                TextStyle::title2()
                                            } else {
                                                TextStyle::title1()
                                            }
                                            .with_weight(700),
                                        )
                                        .color(Color::WHITE);
                                });
                            cupertino_symbol(CupertinoSymbol::WaveformSearch, Dp(32.0))
                                .color(Color::WHITE.with_alpha(0.92));
                        });
                    spacer().modifier(Modifier::new().weight(1.0));
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            glass_group()
                                .material(GlassMaterial::Regular)
                                .spacing(Dp(18.0))
                                .gap(Dp(12.0))
                                .child(move || {
                                    let label = I18N.text(if active {
                                        "ui-cupertino-glass-playing"
                                    } else {
                                        "ui-cupertino-glass-paused"
                                    });
                                    glass()
                                        .material(GlassMaterial::Regular)
                                        .accessibility_role(Role::Button)
                                        .accessibility_label(label.clone())
                                        .on_click(move || playback.set(!playback.get()))
                                        .child(move || {
                                            row()
                                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                                .modifier(
                                                    Modifier::new()
                                                        .padding_symmetric(Dp(16.0), Dp(10.0)),
                                                )
                                                .children(move || {
                                                    cupertino_symbol(
                                                        if active {
                                                            CupertinoSymbol::Pause
                                                        } else {
                                                            CupertinoSymbol::Play
                                                        },
                                                        Dp(14.5),
                                                    )
                                                    .color(ink);
                                                    spacer()
                                                        .modifier(Modifier::new().width(Dp(8.0)));
                                                    text(label.clone())
                                                        .style(TextStyle::subheadline_emphasized())
                                                        .color(ink)
                                                        .single_line(true);
                                                });
                                        });
                                    glass().material(GlassMaterial::Regular).tint(cyan).child(
                                        move || {
                                            row()
                                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                                .modifier(
                                                    Modifier::new()
                                                        .padding_symmetric(Dp(14.0), Dp(10.0)),
                                                )
                                                .children(move || {
                                                    cupertino_symbol(
                                                        CupertinoSymbol::SpeakerWave,
                                                        Dp(16.0),
                                                    )
                                                    .color(pill_ink);
                                                    spacer()
                                                        .modifier(Modifier::new().width(Dp(8.0)));
                                                    text(
                                                        I18N.text("ui-cupertino-glass-tinted-pill"),
                                                    )
                                                    .style(TextStyle::subheadline_emphasized())
                                                    .color(pill_ink)
                                                    .single_line(true);
                                                });
                                        },
                                    );
                                });
                            spacer().modifier(Modifier::new().weight(1.0));
                            glass()
                                .material(GlassMaterial::Clear)
                                .corner_radius(Dp(20.0))
                                .modifier(Modifier::new().size(Dp(40.0), Dp(40.0)))
                                .accessibility_role(Role::Button)
                                .accessibility_label(I18N.text("ui-cupertino-glass-airplay"))
                                .on_click(|| {})
                                .child(move || {
                                    boxed()
                                        .alignment(Alignment::Center)
                                        .modifier(Modifier::new().fill_max_size())
                                        .children(move || {
                                            cupertino_symbol(CupertinoSymbol::AirPlay, Dp(19.0))
                                                .color(pill_ink);
                                        });
                                });
                        });
                });
        });
}

#[tessera]
fn glass_personalization_card(env: ShowcaseEnv, theme: CupertinoTheme) {
    let glass_pref = use_context::<LiquidGlassPreference>()
        .map(|ctx| ctx.get())
        .unwrap_or_default();
    let reduced = glass_pref.resolve_reduce_transparency();
    let tint_override = env.glass_tint_amount.get();
    let has_custom_tint = tint_override.is_some();
    let tint_value = tint_override.unwrap_or_else(|| f64::from(glass_pref.resolve_tint_amount()));
    let level_label = liquid_glass_level_label(tint_value, reduced);
    let card_bg = theme.secondary_system_grouped_background();
    let card_border = theme.separator_color().with_alpha(0.32);
    let secondary = theme.secondary_label_color();
    let card_shape = Shape::continuous_rounded_rectangle(Dp(24.0));

    column()
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            column()
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .background_with_shape(card_bg, card_shape)
                        .border_with_shape(Dp(0.5), card_border, card_shape)
                        .padding_symmetric(Dp(18.0), Dp(14.0)),
                )
                .children(move || {
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            text(I18N.text("ui-cupertino-glass-personalization-title"))
                                .style(TextStyle::subheadline_emphasized())
                                .single_line(true);
                            spacer().modifier(Modifier::new().weight(1.0));
                            if has_custom_tint {
                                button(I18N.text("ui-cupertino-reset"))
                                    .style(ButtonStyle::Borderless)
                                    .on_click(move || env.glass_tint_amount.set(None));
                                spacer().modifier(Modifier::new().width(Dp(6.0)));
                            }
                            text(level_label.clone())
                                .style(TextStyle::subheadline())
                                .color(secondary)
                                .single_line(true);
                        });
                    spacer().modifier(Modifier::new().height(Dp(10.0)));
                    slider(tint_value)
                        .tick_marks(3)
                        .enabled(!reduced)
                        .accessibility_label(I18N.text("ui-cupertino-glass-personalization-title"))
                        .minimum_value_label(move || {
                            cupertino_symbol(CupertinoSymbol::GlassClearRects, Dp(22.0))
                                .color(secondary);
                        })
                        .maximum_value_label(move || {
                            cupertino_symbol(CupertinoSymbol::GlassTintedRects, Dp(22.0))
                                .color(secondary);
                        })
                        .on_value_change(move |value| env.glass_tint_amount.set(Some(value)))
                        .modifier(Modifier::new().fill_max_width());
                });
            spacer().modifier(Modifier::new().height(Dp(8.0)));
            column()
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .padding_symmetric(Dp(14.0), Dp::ZERO),
                )
                .children(move || {
                    text(I18N.text("ui-cupertino-glass-personalization-caption"))
                        .style(TextStyle::footnote())
                        .color(secondary);
                    if reduced {
                        spacer().modifier(Modifier::new().height(Dp(4.0)));
                        text(I18N.text("ui-cupertino-settings-reduce-transparency-note"))
                            .style(TextStyle::footnote())
                            .color(secondary);
                    }
                });
        });
}

#[tessera]
fn material_comparison_card(theme: CupertinoTheme, compact: bool) {
    let base = theme.system_background();
    let bg = linear_gradient_image(
        &[
            blend_over(theme.system_blue(), 0.34, base),
            blend_over(theme.system_purple(), 0.30, base),
            blend_over(theme.system_orange(), 0.28, base),
        ],
        [0.0, 0.0],
        [1.0, 1.0],
    );

    hig_card()
        .title(I18N.text("ui-cupertino-glass-variants-title"))
        .subtitle(I18N.text("ui-cupertino-glass-variants-subtitle"))
        .symbol(CupertinoSymbol::GlassOverlap)
        .accent(theme.system_cyan())
        .child(move || {
            boxed()
                .alignment(Alignment::Center)
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    image().painter(bg.clone()).modifier(
                        Modifier::new()
                            .fill_max_size()
                            .clip_shape(Shape::continuous_rounded_rectangle(Dp(16.0))),
                    );
                    flow_row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .item_spacing(Dp(12.0))
                        .line_spacing(Dp(12.0))
                        .modifier(Modifier::new().fill_max_width().padding_all(if compact {
                            Dp(14.0)
                        } else {
                            Dp(20.0)
                        }))
                        .children(|| {
                            button(I18N.text("ui-cupertino-glass-prominent-btn"))
                                .style(ButtonStyle::GlassProminent)
                                .on_click(|| {});
                            button(I18N.text("ui-cupertino-glass-regular-btn"))
                                .style(ButtonStyle::Glass)
                                .on_click(|| {});
                            glass().material(GlassMaterial::Clear).child(|| {
                                boxed()
                                    .modifier(Modifier::new().padding_symmetric(Dp(14.0), Dp(9.0)))
                                    .children(|| {
                                        text(I18N.text("ui-cupertino-glass-level-clear"))
                                            .style(TextStyle::subheadline_emphasized())
                                            .single_line(true);
                                    });
                            });
                        });
                });
        });
}

#[tessera]
fn fusion_playground_card(theme: CupertinoTheme, spacing: State<f64>) {
    let base = theme.system_background();
    let bg = linear_gradient_image(
        &[
            blend_over(theme.system_teal(), 0.36, base),
            blend_over(theme.system_indigo(), 0.36, base),
        ],
        [0.0, 0.5],
        [1.0, 0.5],
    );
    let ink = theme.glass_ink_color();
    let s = spacing.get();
    let secondary = theme.secondary_label_color();

    hig_card()
        .title(I18N.text("ui-cupertino-glass-fusion-title"))
        .subtitle(I18N.text("ui-cupertino-glass-fusion-subtitle"))
        .symbol(CupertinoSymbol::HexagonGrid)
        .accent(theme.system_teal())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    boxed()
                        .alignment(Alignment::Center)
                        .modifier(Modifier::new().fill_max_width().height(Dp(104.0)))
                        .children(move || {
                            image().painter(bg.clone()).modifier(
                                Modifier::new()
                                    .fill_max_size()
                                    .clip_shape(Shape::continuous_rounded_rectangle(Dp(16.0))),
                            );
                            glass_group().spacing(Dp(s)).gap(Dp(10.0)).child(move || {
                                for symbol in [
                                    CupertinoSymbol::PencilTip,
                                    CupertinoSymbol::Lasso,
                                    CupertinoSymbol::Paintbrush,
                                ] {
                                    boxed()
                                        .alignment(Alignment::Center)
                                        .modifier(Modifier::new().size(Dp(46.0), Dp(46.0)))
                                        .children(move || {
                                            cupertino_symbol(symbol, Dp(21.0)).color(ink);
                                        });
                                }
                            });
                        });
                    spacer().modifier(Modifier::new().height(Dp(12.0)));
                    row()
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            text(I18N.text("ui-cupertino-glass-fusion-spacing"))
                                .style(TextStyle::subheadline())
                                .single_line(true);
                            spacer().modifier(Modifier::new().weight(1.0));
                            text(format!("{:.0} dp", s))
                                .style(TextStyle::subheadline())
                                .color(secondary)
                                .single_line(true);
                        });
                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                    slider(s)
                        .range(0.0..=40.0)
                        .accessibility_label(I18N.text("ui-cupertino-glass-fusion-spacing"))
                        .on_value_change(move |next| spacing.set(next))
                        .modifier(Modifier::new().fill_max_width());
                });
        });
}

/// Interactive HIG specification page for semantic colors, typography, surfaces, and control sizes.
#[tessera]
pub(crate) fn foundations_page(env: ShowcaseEnv, theme: CupertinoTheme) {
    let dest = CupertinoDestination::Foundations;
    let compact = env.is_compact();

    hig_article(
        dest.category().map(|c| c.title()).unwrap_or_default(),
        dest.accent_color(theme),
        dest.subtitle(),
    )
    .compact(compact)
    .previous_optional(dest.previous())
    .next_optional(dest.next())
    .playground(move || {
        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                color_palette_card(theme);
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                semantic_surfaces_card(theme);
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                typography_scale_card(theme);
                spacer().modifier(Modifier::new().height(Dp(18.0)));
                control_sizes_and_group_box_card(theme);
            });
    })
    .guidelines(move || {
        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                hig_guidance_pair(
                    vec![
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-foundations-do-1-title"),
                            I18N.text("ui-cupertino-guide-foundations-do-1-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-foundations-do-2-title"),
                            I18N.text("ui-cupertino-guide-foundations-do-2-body"),
                        ),
                    ],
                    vec![
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-foundations-dont-1-title"),
                            I18N.text("ui-cupertino-guide-foundations-dont-1-body"),
                        ),
                        GuidanceItem::new(
                            I18N.text("ui-cupertino-guide-foundations-dont-2-title"),
                            I18N.text("ui-cupertino-guide-foundations-dont-2-body"),
                        ),
                    ],
                    compact,
                );
                spacer().modifier(Modifier::new().height(Dp(16.0)));
                hig_platform_note(
                    I18N.text("ui-cupertino-platform-foundations-touch"),
                    I18N.text("ui-cupertino-platform-foundations-desktop"),
                    compact,
                );
            });
    })
    .accessibility(move || {
        hig_spec_card(
            I18N.text("ui-cupertino-spec-title"),
            vec![
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-dynamic-type"),
                    I18N.text("ui-cupertino-spec-foundations-type"),
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-appearance"),
                    I18N.text("ui-cupertino-spec-foundations-appearance"),
                ),
                SpecRow::new(
                    I18N.text("ui-cupertino-spec-contrast"),
                    I18N.text("ui-cupertino-spec-foundations-contrast"),
                ),
            ],
        );
    });
}

#[tessera]
fn color_palette_card(theme: CupertinoTheme) {
    let swatches = [
        ("Blue", theme.system_blue()),
        ("Cyan", theme.system_cyan()),
        ("Indigo", theme.system_indigo()),
        ("Purple", theme.system_purple()),
        ("Pink", theme.system_pink()),
        ("Red", theme.system_red()),
        ("Orange", theme.system_orange()),
        ("Yellow", theme.system_yellow()),
        ("Green", theme.system_green()),
        ("Teal", theme.system_teal()),
        ("Mint", theme.system_mint()),
    ];
    hig_card()
        .title(I18N.text("ui-cupertino-foundations-palette-title"))
        .subtitle(I18N.text("ui-cupertino-foundations-palette-subtitle"))
        .symbol(CupertinoSymbol::PaintbrushFill)
        .accent(theme.system_indigo())
        .child(move || {
            flow_row()
                .item_spacing(Dp(12.0))
                .line_spacing(Dp(12.0))
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    for (name, color) in swatches {
                        column()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .modifier(Modifier::new().width(Dp(68.0)))
                            .children(move || {
                                boxed().modifier(
                                    Modifier::new()
                                        .size(Dp(44.0), Dp(44.0))
                                        .background_with_shape(
                                            color,
                                            Shape::continuous_rounded_rectangle(Dp(12.0)),
                                        ),
                                );
                                spacer().modifier(Modifier::new().height(Dp(4.0)));
                                text(name)
                                    .style(TextStyle::caption1())
                                    .color(theme.secondary_label_color())
                                    .single_line(true);
                            });
                    }
                });
        });
}

#[tessera]
fn semantic_surfaces_card(theme: CupertinoTheme) {
    let secondary = theme.secondary_label_color();
    let surfaces = [
        ("system_background", theme.system_background()),
        (
            "secondary_system_background",
            theme.secondary_system_background(),
        ),
        (
            "system_grouped_background",
            theme.system_grouped_background(),
        ),
        (
            "secondary_system_grouped_background",
            theme.secondary_system_grouped_background(),
        ),
        (
            "tertiary_system_grouped_background",
            theme.tertiary_system_grouped_background(),
        ),
    ];

    hig_card()
        .title(I18N.text("ui-cupertino-foundations-surfaces-title"))
        .symbol(CupertinoSymbol::Layers3D)
        .accent(theme.system_cyan())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    for (index, (name, bg)) in surfaces.into_iter().enumerate() {
                        if index > 0 {
                            spacer().modifier(Modifier::new().height(Dp(8.0)));
                        }
                        let shape = Shape::continuous_rounded_rectangle(Dp(12.0));
                        row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .modifier(
                                Modifier::new()
                                    .fill_max_width()
                                    .background_with_shape(bg, shape)
                                    .border_with_shape(
                                        Dp(0.5),
                                        theme.separator_color().with_alpha(0.35),
                                        shape,
                                    )
                                    .padding_symmetric(Dp(14.0), Dp(10.0)),
                            )
                            .children(move || {
                                text(name).style(TextStyle::subheadline_emphasized());
                                spacer().modifier(Modifier::new().weight(1.0));
                                text(I18N.text("ui-cupertino-foundations-adaptive-token"))
                                    .style(TextStyle::caption1())
                                    .color(secondary)
                                    .single_line(true);
                            });
                    }
                });
        });
}

#[tessera]
fn typography_scale_card(theme: CupertinoTheme) {
    let secondary = theme.secondary_label_color();
    let styles = [
        ("Large Title", "34 pt · Regular", TextStyle::large_title()),
        ("Title 1", "28 pt · Regular", TextStyle::title1()),
        ("Title 2", "22 pt · Regular", TextStyle::title2()),
        ("Title 3", "20 pt · Regular", TextStyle::title3()),
        ("Headline", "17 pt · Semibold", TextStyle::headline()),
        ("Body", "17 pt · Regular", TextStyle::body()),
        ("Callout", "16 pt · Regular", TextStyle::callout()),
        ("Subheadline", "15 pt · Regular", TextStyle::subheadline()),
        ("Footnote", "13 pt · Regular", TextStyle::footnote()),
        ("Caption 1", "12 pt · Regular", TextStyle::caption1()),
        ("Caption 2", "11 pt · Regular", TextStyle::caption2()),
    ];

    hig_card()
        .title(I18N.text("ui-cupertino-foundations-type-title"))
        .subtitle(I18N.text("ui-cupertino-foundations-type-subtitle"))
        .symbol(CupertinoSymbol::TextSize)
        .accent(theme.system_blue())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    for (idx, (name, spec, style)) in styles.into_iter().enumerate() {
                        if idx > 0 {
                            spacer().modifier(Modifier::new().height(Dp(8.0)));
                            divider();
                            spacer().modifier(Modifier::new().height(Dp(8.0)));
                        }
                        row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                text(name)
                                    .style(style)
                                    .modifier(Modifier::new().weight(1.0));
                                text(spec)
                                    .style(TextStyle::caption1())
                                    .color(secondary)
                                    .single_line(true);
                            });
                    }
                });
        });
}

#[tessera]
fn control_sizes_and_group_box_card(theme: CupertinoTheme) {
    hig_card()
        .title(I18N.text("ui-cupertino-foundations-sizes-title"))
        .subtitle(I18N.text("ui-cupertino-foundations-sizes-subtitle"))
        .symbol(CupertinoSymbol::SliderGrid)
        .accent(theme.system_purple())
        .child(move || {
            hig_stage().child(move || {
                column()
                    .modifier(Modifier::new().fill_max_width())
                    .children(move || {
                        flow_row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .item_spacing(Dp(10.0))
                            .line_spacing(Dp(10.0))
                            .modifier(Modifier::new().fill_max_width())
                            .children(|| {
                                for (label, size) in [
                                    ("Mini", ControlSize::Mini),
                                    ("Small", ControlSize::Small),
                                    ("Regular", ControlSize::Regular),
                                    ("Large", ControlSize::Large),
                                    ("ExtraLarge", ControlSize::ExtraLarge),
                                ] {
                                    button(label)
                                        .style(ButtonStyle::Bordered)
                                        .control_size(size);
                                }
                            });
                        spacer().modifier(Modifier::new().height(Dp(14.0)));
                        group_box()
                            .title(I18N.text("ui-cupertino-foundations-groupbox-title"))
                            .modifier(Modifier::new().fill_max_width())
                            .child(move || {
                                column().children(move || {
                                    text(I18N.text("ui-cupertino-foundations-groupbox-body"))
                                        .style(TextStyle::subheadline())
                                        .color(theme.secondary_label_color());
                                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                                    divider();
                                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                                    text(I18N.text("ui-cupertino-foundations-divider-caption"))
                                        .style(TextStyle::footnote())
                                        .color(theme.tertiary_label_color());
                                });
                            });
                    });
            });
        });
}
