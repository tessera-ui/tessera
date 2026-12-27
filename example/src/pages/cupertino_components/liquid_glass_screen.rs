//! Screen 1: Liquid Glass lensing, tinted pills, glass button styles, and fused glass clusters.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        button::{ButtonStyle, button},
        glass::{GlassMaterial, glass},
        glass_group::glass_group,
        scroll_view::scroll_view,
        slider::slider,
        text::text,
        theme::{Appearance, CupertinoTheme, TextStyle},
    },
    flow_row::flow_row,
    image::{ImageData, image},
    modifier::ModifierExt as _,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};
use tessera_foundation::modifier::{ModifierExt as _, Padding};
use tessera_ui::{
    AxisConstraint, Color, ComputedData, Constraint, Dp, LayoutPolicy, LayoutResult,
    MeasurementError, Modifier, PxPosition, RenderSlot, State,
    accesskit::Role,
    layout::{MeasureScope, layout},
    remember, tessera, use_context,
};

use crate::res::I18N;

use super::{
    ShowcaseEnv,
    shared::{
        CupertinoSymbol, blend_over, cupertino_symbol, rounded_linear_gradient_image,
        rounded_mesh_gradient_image,
    },
};

/// Showcases Liquid Glass over a chromatic mesh stage, glass buttons, and fused clusters.
#[tessera]
pub(crate) fn liquid_glass_screen() {
    let playback_active = remember(|| true);
    let volume = remember(|| 0.72f64);
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let viewport_width = match use_context::<ShowcaseEnv>() {
        Some(env) => env.get().viewport_width.get().0,
        None => 1024.0,
    };
    let compact = viewport_width < 680.0;
    let card_width_dp = (if compact {
        viewport_width - 36.0
    } else {
        viewport_width - 296.0 - 36.0
    })
    .max(240.0) as f32;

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
                    hero_glass_stage(theme, playback_active, volume, compact, card_width_dp);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    glass_buttons_card(theme, volume, card_width_dp);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    fused_glass_card(theme, card_width_dp);
                    if compact {
                        spacer().modifier(Modifier::new().height(Dp(84.0)));
                    }
                });
        });
}

#[derive(Clone, Copy, PartialEq)]
struct BackgroundStack;

impl LayoutPolicy for BackgroundStack {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let children = scope.children();
        let parent = *scope.parent_constraint().as_ref();
        let bg = children[0];
        let fg = children[1];
        let fg_size = fg.measure(scope, &parent)?;
        let bg_constraint = Constraint::new(
            AxisConstraint::new(fg_size.width, Some(fg_size.width)),
            AxisConstraint::new(fg_size.height, Some(fg_size.height)),
        );
        let _ = bg.measure(scope, &bg_constraint)?;
        let mut result = LayoutResult::new(ComputedData {
            width: fg_size.width,
            height: fg_size.height,
        });
        result.place_child(bg, PxPosition::ZERO);
        result.place_child(fg, PxPosition::ZERO);
        Ok(result)
    }
}

#[tessera]
fn gradient_card(bg: ImageData, child: Option<RenderSlot>) {
    let content = child.unwrap_or_else(RenderSlot::empty);
    layout(BackgroundStack)
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            image().painter(bg.clone());
            column()
                .modifier(Modifier::new().fill_max_width().padding_all(Dp(20.0)))
                .children(move || {
                    content.render();
                });
        });
}

#[tessera]
fn hero_glass_stage(
    theme: CupertinoTheme,
    playback_active: State<bool>,
    volume: State<f64>,
    compact: bool,
    card_width_dp: f32,
) {
    let mesh = rounded_mesh_gradient_image(
        card_width_dp,
        300.0,
        28.0,
        [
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
        ],
    );
    let active = playback_active.get();
    let pct = (volume.get() * 100.0).round() as i32;
    let ink = theme.glass_ink_color();
    let cyan = theme.system_cyan();

    boxed()
        .alignment(Alignment::TopStart)
        .modifier(Modifier::new().fill_max_width().height(Dp(300.0)))
        .children(move || {
            image()
                .painter(mesh.clone())
                .modifier(Modifier::new().fill_max_size());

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
                                    text(I18N.text("ui-cupertino-glass-eyebrow"))
                                        .style(TextStyle {
                                            font_size: Dp(12.0),
                                            line_height: Dp(16.0),
                                            font_weight: 600,
                                            letter_spacing: Dp(1.1),
                                            font_family: Some(".SF NS"),
                                        })
                                        .color(Color::WHITE.with_alpha(0.85))
                                        .single_line(true);
                                    spacer().modifier(Modifier::new().height(Dp(4.0)));
                                    text(I18N.text("ui-cupertino-glass-hero-title"))
                                        .style(
                                            if compact {
                                                TextStyle::title2()
                                            } else {
                                                TextStyle::title1()
                                            }
                                            .with_weight(700),
                                        )
                                        .color(Color::WHITE)
                                        .single_line(true);
                                });
                            cupertino_symbol(CupertinoSymbol::WaveformSearch, Dp(34.0))
                                .color(Color::WHITE.with_alpha(0.92));
                        });

                    spacer().modifier(Modifier::new().height(Dp(18.0)));

                    let tile_gap = if compact { Dp(8.0) } else { Dp(12.0) };
                    row()
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            metric_tile(
                                I18N.text("ui-cupertino-glass-refraction"),
                                "1.48 nD",
                                CupertinoSymbol::HexagonGrid,
                                compact,
                            );
                            spacer().modifier(Modifier::new().width(tile_gap));
                            metric_tile(
                                I18N.text("ui-cupertino-glass-elevation"),
                                "24 pt",
                                CupertinoSymbol::Layers3D,
                                compact,
                            );
                            spacer().modifier(Modifier::new().width(tile_gap));
                            metric_tile(
                                I18N.text("ui-cupertino-glass-luminance"),
                                "HDR",
                                CupertinoSymbol::SunBadge,
                                compact,
                            );
                        });
                });

            let pill_ink = if theme.appearance == Appearance::Dark {
                Color::WHITE
            } else {
                Color::BLACK.with_alpha(0.88)
            };
            boxed()
                .alignment(Alignment::BottomStart)
                .modifier(Modifier::new().fill_max_size().padding_all(Dp(16.0)))
                .children(move || {
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            glass_group()
                                .material(GlassMaterial::Regular)
                                .spacing(Dp(20.0))
                                .gap(Dp(12.0))
                                .child(move || {
                                    let play_label = I18N.text(if active {
                                        "ui-cupertino-glass-playing"
                                    } else {
                                        "ui-cupertino-glass-paused"
                                    });
                                    glass()
                                        .material(GlassMaterial::Regular)
                                        .accessibility_role(Role::Button)
                                        .accessibility_label(play_label.clone())
                                        .on_click(move || {
                                            playback_active.set(!playback_active.get())
                                        })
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
                                                        Dp(15.0),
                                                    )
                                                    .color(ink);
                                                    spacer()
                                                        .modifier(Modifier::new().width(Dp(8.0)));
                                                    text(play_label.clone())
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
                                                        Dp(17.0),
                                                    )
                                                    .color(pill_ink);
                                                    spacer()
                                                        .modifier(Modifier::new().width(Dp(8.0)));
                                                    text(I18N.format(
                                                        "ui-cupertino-glass-spatial",
                                                        [("percent", pct.into())],
                                                    ))
                                                    .style(
                                                        TextStyle::subheadline().with_weight(500),
                                                    )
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
                                            cupertino_symbol(CupertinoSymbol::AirPlay, Dp(20.0))
                                                .color(pill_ink);
                                        });
                                });
                        });
                });
        });
}

#[tessera]
fn metric_tile(
    #[prop(into)] title: String,
    #[prop(into)] value: String,
    symbol: CupertinoSymbol,
    compact: bool,
) {
    column()
        .modifier(
            Modifier::new()
                .weight(1.0)
                .background_with_shape(
                    Color::BLACK.with_alpha(0.20),
                    Shape::continuous_rounded_rectangle(Dp(16.0)),
                )
                .padding_all(if compact { Dp(10.0) } else { Dp(12.0) }),
        )
        .children(move || {
            cupertino_symbol(symbol, Dp(20.0)).color(Color::WHITE);
            spacer().modifier(Modifier::new().height(Dp(6.0)));
            text(value.clone())
                .style(if compact {
                    TextStyle::subheadline_emphasized()
                } else {
                    TextStyle::headline()
                })
                .color(Color::WHITE)
                .single_line(true);
            spacer().modifier(Modifier::new().height(Dp(4.0)));
            text(title.clone())
                .style(TextStyle::caption1())
                .color(Color::WHITE.with_alpha(0.80))
                .single_line(true);
        });
}

#[tessera]
fn glass_buttons_card(theme: CupertinoTheme, volume: State<f64>, card_width_dp: f32) {
    let base = theme.system_background();
    let bg = rounded_linear_gradient_image(
        card_width_dp,
        196.0,
        24.0,
        &[
            blend_over(theme.system_blue(), 0.28, base),
            blend_over(theme.system_purple(), 0.26, base),
            blend_over(theme.system_orange(), 0.24, base),
        ],
        [0.0, 0.0],
        [1.0, 1.0],
    );
    let secondary = theme.secondary_label_color();

    gradient_card(bg).child(move || {
        text(I18N.text("ui-cupertino-glass-buttons-title"))
            .style(TextStyle::headline())
            .single_line(true);
        spacer().modifier(Modifier::new().height(Dp(2.0)));
        text(I18N.text("ui-cupertino-glass-buttons-subtitle"))
            .style(TextStyle::subheadline())
            .color(secondary);
        spacer().modifier(Modifier::new().height(Dp(16.0)));
        flow_row()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .item_spacing(Dp(12.0))
            .line_spacing(Dp(10.0))
            .modifier(Modifier::new().fill_max_width())
            .children(|| {
                button(I18N.text("ui-cupertino-glass-download"))
                    .style(ButtonStyle::GlassProminent)
                    .on_click(|| {});
                button(I18N.text("ui-cupertino-glass-preview"))
                    .style(ButtonStyle::Glass)
                    .on_click(|| {});
                button(I18N.text("ui-cupertino-glass-bookmark"))
                    .style(ButtonStyle::Glass)
                    .icon(|| {
                        cupertino_symbol(CupertinoSymbol::Bookmark, Dp(17.0));
                    })
                    .on_click(|| {});
            });
        spacer().modifier(Modifier::new().height(Dp(16.0)));
        slider(volume.get())
            .accessibility_label(I18N.text("ui-cupertino-glass-ambient-intensity"))
            .minimum_value_label(|| {
                cupertino_symbol(CupertinoSymbol::SunMin, Dp(17.0));
            })
            .maximum_value_label(|| {
                cupertino_symbol(CupertinoSymbol::SunMax, Dp(18.0));
            })
            .on_value_change(move |value| volume.set(value))
            .modifier(Modifier::new().fill_max_width());
    });
}

#[tessera]
fn fused_glass_card(theme: CupertinoTheme, card_width_dp: f32) {
    let base = theme.system_background();
    let bg = rounded_linear_gradient_image(
        card_width_dp,
        156.0,
        24.0,
        &[
            blend_over(theme.system_teal(), 0.35, base),
            blend_over(theme.system_indigo(), 0.35, base),
        ],
        [0.0, 0.5],
        [1.0, 0.5],
    );
    let secondary = theme.secondary_label_color();
    let ink = theme.glass_ink_color();

    gradient_card(bg).child(move || {
        text(I18N.text("ui-cupertino-glass-cluster-title")).style(TextStyle::headline());
        spacer().modifier(Modifier::new().height(Dp(2.0)));
        text(I18N.text("ui-cupertino-glass-cluster-subtitle"))
            .style(TextStyle::subheadline())
            .color(secondary);
        spacer().modifier(Modifier::new().height(Dp(16.0)));
        flow_row()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .item_spacing(Dp(24.0))
            .line_spacing(Dp(12.0))
            .children(move || {
                glass_group().spacing(Dp(36.0)).gap(Dp(8.0)).child(move || {
                    cluster_icon(CupertinoSymbol::PencilTip, ink);
                    cluster_icon(CupertinoSymbol::Lasso, ink);
                    cluster_icon(CupertinoSymbol::Paintbrush, ink);
                });
                glass_group()
                    .spacing(Dp(12.0))
                    .gap(Dp(16.0))
                    .child(move || {
                        cluster_icon(CupertinoSymbol::ShareUp, ink);
                        cluster_icon(CupertinoSymbol::Ellipsis, ink);
                    });
            });
    });
}

#[tessera]
fn cluster_icon(symbol: CupertinoSymbol, color: Color) {
    boxed()
        .alignment(Alignment::Center)
        .modifier(Modifier::new().size(Dp(44.0), Dp(44.0)))
        .children(move || {
            cupertino_symbol(symbol, Dp(21.0)).color(color);
        });
}
