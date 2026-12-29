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
use tessera_ui::{
    Dp, Modifier, State, launch, remember, tessera, time::Instant, use_context, with_frame_time,
};

use crate::res::I18N;

use super::{
    ShowcaseEnv,
    shared::{CupertinoSymbol, cupertino_symbol, group_header},
};

#[derive(Clone, Copy)]
struct ProgressSpring {
    value: f64,
    velocity: f64,
    last_tick: Option<Instant>,
}

impl ProgressSpring {
    fn new(initial: f64) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            last_tick: None,
        }
    }

    fn is_settled_at(&self, target: f64) -> bool {
        self.last_tick.is_none() && (self.value - target).abs() <= f64::EPSILON
    }

    fn step(&mut self, target: f64, now: Instant) -> bool {
        let Some(previous) = self.last_tick.replace(now) else {
            if (self.value - target).abs() <= 0.0005 && self.velocity.abs() <= 0.002 {
                self.value = target;
                self.velocity = 0.0;
                self.last_tick = None;
                return false;
            }
            return true;
        };
        let dt = now
            .saturating_duration_since(previous)
            .as_secs_f64()
            .min(0.25);
        if dt > 0.0 {
            const OMEGA: f64 = 14.0;
            const ZETA: f64 = 0.92;
            let substeps = ((dt / (1.0 / 240.0)).ceil() as usize).max(1);
            let h = dt / substeps as f64;
            for _ in 0..substeps {
                let accel =
                    -OMEGA * OMEGA * (self.value - target) - 2.0 * ZETA * OMEGA * self.velocity;
                self.velocity += accel * h;
                self.value += self.velocity * h;
            }
        }
        if (self.value - target).abs() <= 0.0005 && self.velocity.abs() <= 0.002 {
            self.value = target;
            self.velocity = 0.0;
            self.last_tick = None;
            false
        } else {
            true
        }
    }
}

/// Showcases determinate progress bars, capacity gauges, and a content-unavailable state.
#[tessera]
pub(crate) fn indicators_and_empty_screen() {
    let compile_progress = remember(|| 0.68f64);
    let target_progress = compile_progress.get();
    let shown_progress = remember(|| ProgressSpring::new(target_progress));
    launch(target_progress.to_bits(), async move {
        if shown_progress.with(|spring| spring.is_settled_at(target_progress)) {
            return;
        }
        shown_progress.with_mut(|spring| spring.last_tick = None);
        while with_frame_time(|now| {
            shown_progress.with_mut(|spring| spring.step(target_progress, now))
        })
        .await
        {}
    });
    let animated_progress = shown_progress.with(|spring| spring.value.clamp(0.0, 1.0));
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
                    progress_card(theme, animated_progress, compact);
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
fn progress_card(theme: CupertinoTheme, fraction: f64, compact: bool) {
    let pct = (fraction * 100.0).round() as i32;
    let warm = (fraction * 42.0).floor() as i32;
    let teal = theme.system_teal();
    let secondary = theme.secondary_label_color();

    let title = I18N.text("ui-cupertino-indicators-progress-title");
    let header_title = title.clone();
    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::ChartDoc);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    let precompiling = I18N.text("ui-cupertino-indicators-precompiling");
                    let precompiling_a11y = precompiling.clone();
                    progress_view()
                        .value(fraction)
                        .total(1.0)
                        .style(ProgressViewStyle::Linear)
                        .accessibility_label(precompiling_a11y)
                        .label(move || {
                            row()
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .modifier(Modifier::new().fill_max_width())
                                .children(move || {
                                    text(precompiling.clone())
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
                            text(I18N.format(
                                "ui-cupertino-indicators-warm-states",
                                [("count", warm.into())],
                            ))
                            .style(TextStyle::caption1())
                            .color(secondary)
                            .single_line(true);
                        })
                        .modifier(Modifier::new().fill_max_width());

                    spacer().modifier(Modifier::new().height(Dp(18.0)));

                    let verify_label = I18N.text("ui-cupertino-indicators-verify-assets");
                    let verify_a11y = verify_label.clone();
                    progress_view()
                        .value(0.45)
                        .total(1.0)
                        .style(ProgressViewStyle::Linear)
                        .tint(teal)
                        .accessibility_label(verify_a11y)
                        .label(move || {
                            text(verify_label.clone())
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

    let title = I18N.text("ui-cupertino-indicators-gauges-title");
    let header_title = title.clone();
    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::GaugeNeedleFill);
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
                            text(I18N.text("ui-cupertino-indicators-frame-budget-label"))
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
                        .accessibility_label(I18N.text("ui-cupertino-indicators-frame-budget"))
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
                                    text(I18N.text("ui-cupertino-indicators-gpu-load"))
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
                                    text(I18N.text("ui-cupertino-indicators-atlas-cache"))
                                        .style(TextStyle::caption1())
                                        .color(secondary)
                                        .single_line(true);
                                });

                            spacer().modifier(Modifier::new().width(gauge_gap));

                            column()
                                .modifier(Modifier::new().weight(1.0))
                                .children(move || {
                                    let thermal = I18N.text("ui-cupertino-indicators-thermal");
                                    text(thermal.clone())
                                        .style(TextStyle::caption1().with_weight(500))
                                        .single_line(true);
                                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                                    gauge(0.86)
                                        .style(GaugeStyle::AccessoryLinearCapacity)
                                        .tint(green)
                                        .label(|| {
                                            text(I18N.text("ui-cupertino-indicators-nominal"))
                                                .single_line(true);
                                        })
                                        .accessibility_label(thermal)
                                        .modifier(Modifier::new().fill_max_width());
                                });
                        });
                });
        });
}

#[tessera]
fn empty_state_card(theme: CupertinoTheme, compile_progress: State<f64>) {
    let secondary = theme.secondary_label_color();
    let title = I18N.text("ui-cupertino-indicators-empty-title");
    let header_title = title.clone();
    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::Tray);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            content_unavailable_view(I18N.text("ui-cupertino-indicators-no-traces"))
                .icon(move || {
                    cupertino_symbol(CupertinoSymbol::WaveformEcg, Dp(46.0)).color(secondary);
                })
                .description(I18N.text("ui-cupertino-indicators-no-traces-desc"))
                .actions(move || {
                    empty_state_actions(compile_progress);
                })
                .modifier(Modifier::new().fill_max_width().height(Dp(236.0)));
        });
}

#[tessera]
fn empty_state_actions(compile_progress: State<f64>) {
    row().children(move || {
        button(I18N.text("ui-cupertino-indicators-start-capture"))
            .style(ButtonStyle::BorderedProminent)
            .on_click(move || {
                let next = compile_progress.get() + 0.08;
                compile_progress.set(if next > 1.0 { 0.36 } else { next });
            });
        spacer().modifier(Modifier::new().width(Dp(12.0)));
        button(I18N.text("ui-cupertino-indicators-import-bundle"))
            .style(ButtonStyle::Bordered)
            .on_click(|| {});
    });
}
