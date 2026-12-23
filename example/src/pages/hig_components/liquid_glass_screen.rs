//! Screen 1: Liquid Glass lensing, tinted pills, glass button styles, and fused glass clusters.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::hig::{
        button::{ButtonStyle, button},
        glass::{GlassMaterial, glass},
        glass_group::glass_group,
        scroll_view::scroll_view,
        slider::slider,
        text::text,
        theme::{HigTheme, TextStyle},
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

use super::{
    ShowcaseEnv,
    shared::{HigSymbol, blend_over, hig_symbol, linear_gradient_image, mesh_gradient_image},
};

/// Showcases Liquid Glass over a chromatic mesh stage, glass buttons, and fused clusters.
#[tessera]
pub(crate) fn liquid_glass_screen() {
    let playback_active = remember(|| true);
    let volume = remember(|| 0.72f64);
    let theme = match use_context::<HigTheme>() {
        Some(theme) => theme.get(),
        None => HigTheme::default(),
    };
    let compact = match use_context::<ShowcaseEnv>() {
        Some(env) => env.get().viewport_width.get() < Dp(680.0),
        None => false,
    };

    scroll_view()
        .modifier(Modifier::new().fill_max_size())
        .content_padding(Padding::all(Dp(20.0)))
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    hero_glass_stage(theme, playback_active, volume, compact);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    glass_buttons_card(theme, volume);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    fused_glass_card(theme);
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
fn gradient_card(bg: ImageData, radius: Dp, child: Option<RenderSlot>) {
    let content = child.unwrap_or_else(RenderSlot::empty);
    layout(BackgroundStack)
        .modifier(
            Modifier::new()
                .fill_max_width()
                .clip_shape(Shape::rounded_rectangle(radius)),
        )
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
    theme: HigTheme,
    playback_active: State<bool>,
    volume: State<f64>,
    compact: bool,
) {
    let mesh = mesh_gradient_image(
        192,
        128,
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
        .modifier(
            Modifier::new()
                .fill_max_width()
                .height(Dp(310.0))
                .clip_shape(Shape::rounded_rectangle(Dp(28.0))),
        )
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
                                    text("SPATIAL AUDIO & OPTICS")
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
                                    text("Monterey Coastline")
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
                            hig_symbol(HigSymbol::WaveformSearch, Dp(30.0))
                                .color(Color::WHITE.with_alpha(0.92));
                        });

                    spacer().modifier(Modifier::new().height(Dp(18.0)));

                    let tile_gap = if compact { Dp(8.0) } else { Dp(12.0) };
                    row()
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            metric_tile("Refraction", "1.48 nD", HigSymbol::HexagonGrid, compact);
                            spacer().modifier(Modifier::new().width(tile_gap));
                            metric_tile("Elevation", "24 pt", HigSymbol::Layers3D, compact);
                            spacer().modifier(Modifier::new().width(tile_gap));
                            metric_tile("Luminance", "HDR", HigSymbol::SunBadge, compact);
                        });
                });

            let bright_ink = Color::BLACK.with_alpha(0.86);
            boxed()
                .alignment(Alignment::BottomStart)
                .modifier(Modifier::new().fill_max_size().padding_all(Dp(16.0)))
                .children(move || {
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            glass()
                                .material(GlassMaterial::Regular)
                                .accessibility_role(Role::Button)
                                .accessibility_label(if active { "Playing" } else { "Paused" })
                                .on_click(move || playback_active.set(!playback_active.get()))
                                .child(move || {
                                    row()
                                        .cross_axis_alignment(CrossAxisAlignment::Center)
                                        .modifier(
                                            Modifier::new().padding_symmetric(Dp(16.0), Dp(10.0)),
                                        )
                                        .children(move || {
                                            hig_symbol(
                                                if active {
                                                    HigSymbol::Pause
                                                } else {
                                                    HigSymbol::Play
                                                },
                                                Dp(14.0),
                                            )
                                            .color(ink);
                                            spacer().modifier(Modifier::new().width(Dp(8.0)));
                                            text(if active { "Playing" } else { "Paused" })
                                                .style(TextStyle::subheadline_emphasized())
                                                .color(ink)
                                                .single_line(true);
                                        });
                                });

                            spacer().modifier(Modifier::new().width(Dp(12.0)));

                            glass()
                                .material(GlassMaterial::Regular)
                                .tint(cyan)
                                .child(move || {
                                    row()
                                        .cross_axis_alignment(CrossAxisAlignment::Center)
                                        .modifier(
                                            Modifier::new().padding_symmetric(Dp(14.0), Dp(10.0)),
                                        )
                                        .children(move || {
                                            hig_symbol(HigSymbol::SpeakerWave, Dp(15.0))
                                                .color(bright_ink);
                                            spacer().modifier(Modifier::new().width(Dp(8.0)));
                                            text(format!("Spatial {pct}%"))
                                                .style(TextStyle::subheadline().with_weight(500))
                                                .color(bright_ink)
                                                .single_line(true);
                                        });
                                });

                            spacer().modifier(Modifier::new().weight(1.0));

                            glass()
                                .material(GlassMaterial::Clear)
                                .corner_radius(Dp(20.0))
                                .modifier(Modifier::new().size(Dp(40.0), Dp(40.0)))
                                .accessibility_role(Role::Button)
                                .accessibility_label("AirPlay")
                                .on_click(|| {})
                                .child(move || {
                                    boxed()
                                        .alignment(Alignment::Center)
                                        .modifier(Modifier::new().fill_max_size())
                                        .children(move || {
                                            hig_symbol(HigSymbol::AirPlay, Dp(18.0))
                                                .color(bright_ink);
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
    symbol: HigSymbol,
    compact: bool,
) {
    column()
        .modifier(
            Modifier::new()
                .weight(1.0)
                .background_with_shape(
                    Color::BLACK.with_alpha(0.20),
                    Shape::rounded_rectangle(Dp(16.0)),
                )
                .padding_all(if compact { Dp(10.0) } else { Dp(12.0) }),
        )
        .children(move || {
            hig_symbol(symbol, Dp(18.0)).color(Color::WHITE);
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
fn glass_buttons_card(theme: HigTheme, volume: State<f64>) {
    let base = theme.secondary_system_background();
    let bg = linear_gradient_image(
        160,
        96,
        &[
            blend_over(theme.system_blue(), 0.28, base),
            blend_over(theme.system_purple(), 0.26, base),
            blend_over(theme.system_orange(), 0.24, base),
        ],
        [0.0, 0.0],
        [1.0, 1.0],
    );
    let secondary = theme.secondary_label_color();

    gradient_card(bg, Dp(24.0)).child(move || {
        text("Native Glass Button Styles")
            .style(TextStyle::headline())
            .single_line(true);
        spacer().modifier(Modifier::new().height(Dp(2.0)));
        text("Standard .glass and .glassProminent styles over chromatic surfaces")
            .style(TextStyle::subheadline())
            .color(secondary);
        spacer().modifier(Modifier::new().height(Dp(16.0)));
        flow_row()
            .item_spacing(Dp(12.0))
            .line_spacing(Dp(10.0))
            .modifier(Modifier::new().fill_max_width())
            .children(|| {
                button("Download")
                    .style(ButtonStyle::GlassProminent)
                    .on_click(|| {});
                button("Preview").style(ButtonStyle::Glass).on_click(|| {});
                button("Bookmark")
                    .style(ButtonStyle::Glass)
                    .icon(|| {
                        hig_symbol(HigSymbol::Bookmark, Dp(15.0));
                    })
                    .on_click(|| {});
            });
        spacer().modifier(Modifier::new().height(Dp(16.0)));
        slider(volume.get())
            .accessibility_label("Ambient Intensity")
            .minimum_value_label(|| {
                hig_symbol(HigSymbol::SunMin, Dp(16.0));
            })
            .maximum_value_label(|| {
                hig_symbol(HigSymbol::SunMax, Dp(18.0));
            })
            .on_value_change(move |value| volume.set(value))
            .modifier(Modifier::new().fill_max_width());
    });
}

#[tessera]
fn fused_glass_card(theme: HigTheme) {
    let base = theme.secondary_system_background();
    let bg = linear_gradient_image(
        160,
        72,
        &[
            blend_over(theme.system_teal(), 0.35, base),
            blend_over(theme.system_indigo(), 0.35, base),
        ],
        [0.0, 0.5],
        [1.0, 0.5],
    );
    let secondary = theme.secondary_label_color();
    let ink = theme.glass_ink_color();

    gradient_card(bg, Dp(24.0)).child(move || {
        text("Fused GlassEffectContainer Cluster")
            .style(TextStyle::headline())
            .single_line(true);
        spacer().modifier(Modifier::new().height(Dp(2.0)));
        text(
            "Adjacent glass shapes within the container spacing threshold merge smoothly at rest.",
        )
        .style(TextStyle::subheadline())
        .color(secondary);
        spacer().modifier(Modifier::new().height(Dp(16.0)));
        flow_row()
            .item_spacing(Dp(24.0))
            .line_spacing(Dp(12.0))
            .children(move || {
                glass_group().spacing(Dp(36.0)).gap(Dp(8.0)).child(move || {
                    cluster_icon(HigSymbol::PencilTip, ink);
                    cluster_icon(HigSymbol::Lasso, ink);
                    cluster_icon(HigSymbol::Paintbrush, ink);
                });
                glass_group()
                    .spacing(Dp(12.0))
                    .gap(Dp(16.0))
                    .child(move || {
                        cluster_icon(HigSymbol::ShareUp, ink);
                        cluster_icon(HigSymbol::Ellipsis, ink);
                    });
            });
    });
}

#[tessera]
fn cluster_icon(symbol: HigSymbol, color: Color) {
    boxed()
        .alignment(Alignment::Center)
        .modifier(Modifier::new().size(Dp(44.0), Dp(44.0)))
        .children(move || {
            hig_symbol(symbol, Dp(19.0)).color(color);
        });
}
