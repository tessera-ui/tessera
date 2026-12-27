//! Screen 6: Determinate progress bars, capacity and accessory gauges, and empty states.

use tessera_components::{
    alignment::CrossAxisAlignment,
    column::column,
    experiment::cupertino::{
        button::{ButtonStyle, button},
        content_unavailable_view::content_unavailable_view,
        gauge::{GaugeStyle, gauge},
        group_box::group_box,
        progress::{ProgressViewStyle, progress_view},
        scroll_view::scroll_view,
        text::text,
        theme::{CupertinoTheme, TextStyle},
    },
    row::row,
    spacer::spacer,
};
use tessera_foundation::modifier::{ModifierExt as _, Padding};
use tessera_ui::{Dp, Modifier, State, remember, tessera, use_context};

use super::{
    ShowcaseEnv,
    shared::{CupertinoSymbol, cupertino_symbol, group_header},
};

/// Showcases determinate progress bars, capacity gauges, and a content-unavailable state.
#[tessera]
pub(crate) fn indicators_and_empty_screen() {
    let compile_progress = remember(|| 0.68f64);
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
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
                    progress_card(theme, compile_progress, compact);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    gauges_card(theme, compact);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    empty_state_card(theme, compile_progress);
                    if compact {
                        spacer().modifier(Modifier::new().height(Dp(84.0)));
                    }
                });
        });
}

#[tessera]
fn progress_card(theme: CupertinoTheme, compile_progress: State<f64>, compact: bool) {
    let fraction = compile_progress.get();
    let pct = (fraction * 100.0).round() as i32;
    let warm = (fraction * 42.0).floor() as i32;
    let teal = theme.system_teal();
    let secondary = theme.secondary_label_color();

    group_box()
        .title("Determinate Progress Views")
        .label(|| {
            group_header("Determinate Progress Views", CupertinoSymbol::ChartDoc);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    progress_view()
                        .value(fraction)
                        .total(1.0)
                        .style(ProgressViewStyle::Linear)
                        .accessibility_label("Precompiling Metal & WebGPU Pipelines")
                        .label(move || {
                            row()
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .modifier(Modifier::new().fill_max_width())
                                .children(move || {
                                    text("Precompiling Metal & WebGPU Pipelines")
                                        .style(
                                            if compact {
                                                TextStyle::footnote()
                                            } else {
                                                TextStyle::subheadline()
                                            }
                                            .with_weight(500),
                                        )
                                        .single_line(true)
                                        .modifier(Modifier::new().weight(1.0));
                                    spacer().modifier(Modifier::new().width(Dp(6.0)));
                                    text(format!("{pct}%"))
                                        .style(if compact {
                                            TextStyle::footnote()
                                        } else {
                                            TextStyle::subheadline()
                                        })
                                        .color(secondary)
                                        .single_line(true);
                                });
                        })
                        .current_value_label(move || {
                            text(format!("{warm} of 42 pipeline states warm"))
                                .style(TextStyle::caption1())
                                .color(secondary)
                                .single_line(true);
                        })
                        .modifier(Modifier::new().fill_max_width());

                    spacer().modifier(Modifier::new().height(Dp(18.0)));

                    progress_view()
                        .value(0.45)
                        .total(1.0)
                        .style(ProgressViewStyle::Linear)
                        .tint(teal)
                        .accessibility_label("Asset Bundle Verification")
                        .label(|| {
                            text("Asset Bundle Verification")
                                .style(TextStyle::subheadline())
                                .single_line(true);
                        })
                        .modifier(Modifier::new().fill_max_width());
                });
        });
}

#[tessera]
fn gauges_card(theme: CupertinoTheme, compact: bool) {
    let green = theme.system_green();
    let mint = theme.system_mint();
    let cyan = theme.system_cyan();
    let indigo = theme.system_indigo();
    let secondary = theme.secondary_label_color();
    let gauge_gap = if compact { Dp(16.0) } else { Dp(24.0) };

    group_box()
        .title("Capacity & Accessory Gauges")
        .label(|| {
            group_header(
                "Capacity & Accessory Gauges",
                CupertinoSymbol::GaugeNeedleFill,
            );
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    gauge(0.34)
                        .range(0.0..=1.0)
                        .style(GaugeStyle::LinearCapacity)
                        .gradient(vec![green, mint, cyan])
                        .label(|| {
                            text("120 Hz Frame Budget (2.8 ms / 8.33 ms)")
                                .style(TextStyle::subheadline().with_weight(500));
                        })
                        .current_value_label(|| {
                            text("34%").single_line(true);
                        })
                        .minimum_value_label(|| {
                            text("0 ms").style(TextStyle::caption1()).single_line(true);
                        })
                        .maximum_value_label(|| {
                            text("8.3 ms")
                                .style(TextStyle::caption1())
                                .single_line(true);
                        })
                        .accessibility_label("Frame Budget")
                        .modifier(Modifier::new().fill_max_width());

                    spacer().modifier(Modifier::new().height(Dp(18.0)));

                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            column()
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .children(move || {
                                    gauge(0.34)
                                        .style(GaugeStyle::AccessoryCircular)
                                        .tint(cyan)
                                        .label(|| {
                                            text("GPU").single_line(true);
                                        })
                                        .current_value_label(|| {
                                            text("34%").single_line(true);
                                        })
                                        .accessibility_label("GPU");
                                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                                    text("GPU Load")
                                        .style(TextStyle::caption1())
                                        .color(secondary)
                                        .single_line(true);
                                });

                            spacer().modifier(Modifier::new().width(gauge_gap));

                            column()
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .children(move || {
                                    gauge(0.62)
                                        .style(GaugeStyle::AccessoryCircularCapacity)
                                        .tint(indigo)
                                        .label(|| {
                                            text("VRAM").single_line(true);
                                        })
                                        .current_value_label(|| {
                                            text("62%").single_line(true);
                                        })
                                        .accessibility_label("VRAM");
                                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                                    text("Atlas Cache")
                                        .style(TextStyle::caption1())
                                        .color(secondary)
                                        .single_line(true);
                                });

                            spacer().modifier(Modifier::new().width(gauge_gap));

                            column()
                                .modifier(Modifier::new().weight(1.0))
                                .children(move || {
                                    text("Thermal Headroom")
                                        .style(TextStyle::caption1().with_weight(500))
                                        .single_line(true);
                                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                                    gauge(0.86)
                                        .style(GaugeStyle::AccessoryLinearCapacity)
                                        .tint(green)
                                        .label(|| {
                                            text("Nominal").single_line(true);
                                        })
                                        .accessibility_label("Thermal Headroom")
                                        .modifier(Modifier::new().fill_max_width());
                                });
                        });
                });
        });
}

#[tessera]
fn empty_state_card(theme: CupertinoTheme, compile_progress: State<f64>) {
    let secondary = theme.secondary_label_color();
    group_box()
        .title("Content Unavailable View")
        .label(|| {
            group_header("Content Unavailable View", CupertinoSymbol::Tray);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            content_unavailable_view("No Recorded Trace Snapshots")
                .icon(move || {
                    cupertino_symbol(CupertinoSymbol::WaveformEcg, Dp(46.0)).color(secondary);
                })
                .description("Capture a GPU frame trace or import a reference bundle to compare layout geometry and pixels.")
                .actions(move || {
                    empty_state_actions(compile_progress);
                })
                .modifier(Modifier::new().fill_max_width().height(Dp(236.0)));
        });
}

#[tessera]
fn empty_state_actions(compile_progress: State<f64>) {
    row().children(move || {
        button("Start Capture")
            .style(ButtonStyle::BorderedProminent)
            .on_click(move || {
                let next = compile_progress.get() + 0.08;
                compile_progress.set(if next > 1.0 { 0.36 } else { next });
            });
        spacer().modifier(Modifier::new().width(Dp(12.0)));
        button("Import Bundle…")
            .style(ButtonStyle::Bordered)
            .on_click(|| {});
    });
}
