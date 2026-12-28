//! Screen 7: Interactive modal sheets, popovers, alerts, action sheets, inspectors, and anatomy specimens.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment, MainAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        button::{ButtonRole, ButtonStyle, button},
        divider::divider,
        form::{FormStyle, form, form_section, labeled_content},
        group_box::group_box,
        presentations::{
            AlertAction, DialogSeverity, SheetDetent, alert, confirmation_dialog, inspector,
            popover, sheet,
        },
        scroll_view::scroll_view,
        text::text,
        theme::{Appearance, CupertinoTheme, TextStyle, srgb},
        toggle::{ToggleStyle, toggle},
    },
    flow_row::flow_row,
    modifier::ModifierExt as _,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};
use tessera_foundation::modifier::{ModifierExt as _, Padding};
use tessera_ui::{Callback, Color, Dp, Modifier, State, remember, tessera, use_context};

use crate::res::I18N;

use super::{
    ShowcaseEnv,
    shared::{CupertinoSymbol, cupertino_symbol, group_header},
};

/// Showcases live presentation triggers alongside sheet and critical alert specimens.
#[tessera]
pub(crate) fn presentations_screen() {
    let show_sheet = remember(|| false);
    let show_popover = remember(|| false);
    let show_alert = remember(|| false);
    let show_confirmation = remember(|| false);
    let show_inspector = remember(|| false);
    let suppress_alerts = remember(|| false);

    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let compact = match use_context::<ShowcaseEnv>() {
        Some(env) => env.get().viewport_width.get() < Dp(680.0),
        None => false,
    };

    inspector(show_inspector.get())
        .inspector_width(Dp(260.0))
        .content(|| {
            inspector_properties();
        })
        .child(move || {
            presentations_body(
                theme,
                compact,
                show_sheet,
                show_popover,
                show_alert,
                show_confirmation,
                show_inspector,
                suppress_alerts,
            );
        });
}

#[tessera]
fn inspector_properties() {
    form().style(FormStyle::Grouped).content(|| {
        form_section()
            .header(I18N.text("ui-cupertino-presentations-layer-props"))
            .content(|| {
                labeled_content(I18N.text("ui-cupertino-presentations-material")).content(|| {
                    text(I18N.text("ui-cupertino-glass")).single_line(true);
                });
                labeled_content(I18N.text("ui-cupertino-presentations-corner-style")).content(
                    || {
                        text(I18N.text("ui-cupertino-presentations-corner-value"))
                            .single_line(true);
                    },
                );
                labeled_content(I18N.text("ui-cupertino-presentations-blend-group")).content(
                    || {
                        text(I18N.text("ui-cupertino-presentations-primary-toolbar"))
                            .single_line(true);
                    },
                );
            });
    });
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn presentations_body(
    theme: CupertinoTheme,
    compact: bool,
    show_sheet: State<bool>,
    show_popover: State<bool>,
    show_alert: State<bool>,
    show_confirmation: State<bool>,
    show_inspector: State<bool>,
    suppress_alerts: State<bool>,
) {
    let close_sheet = Callback::new(move || show_sheet.set(false));
    let close_alert = Callback::new(move || show_alert.set(false));
    let close_confirmation = Callback::new(move || show_confirmation.set(false));

    sheet(show_sheet.get())
        .detent(SheetDetent::Medium)
        .show_grabber(true)
        .on_dismiss_shared(close_sheet)
        .header(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .padding_symmetric(Dp(16.0), Dp(12.0)),
                )
                .children(move || {
                    button(I18N.text("ui-cupertino-cancel"))
                        .style(ButtonStyle::Glass)
                        .on_click(move || show_sheet.set(false));
                    spacer().modifier(Modifier::new().weight(1.0));
                    text(I18N.text("ui-cupertino-presentations-export-reference"))
                        .style(TextStyle::headline())
                        .single_line(true);
                    spacer().modifier(Modifier::new().weight(1.0));
                    button(I18N.text("ui-cupertino-export"))
                        .style(ButtonStyle::GlassProminent)
                        .on_click(move || show_sheet.set(false));
                });
        })
        .content(|| {
            form().style(FormStyle::Grouped).content(|| {
                form_section()
                    .header(I18N.text("ui-cupertino-presentations-export-config"))
                    .content(|| {
                        labeled_content(I18N.text("ui-cupertino-presentations-target-scale"))
                            .content(|| {
                                text("@2x & @3x Retina").single_line(true);
                            });
                        labeled_content(I18N.text("ui-cupertino-presentations-color-profile"))
                            .content(|| {
                                text("sRGB IEC61966-2.1").single_line(true);
                            });
                    });
            });
        });

    alert(
        I18N.text("ui-cupertino-presentations-reset-title"),
        show_alert.get(),
    )
    .severity(DialogSeverity::Critical)
    .message(I18N.text("ui-cupertino-presentations-reset-msg"))
    .actions(vec![
        AlertAction::new(I18N.text("ui-cupertino-cancel"), close_alert).role(ButtonRole::Cancel),
        AlertAction::new(
            I18N.text("ui-cupertino-presentations-reset-action"),
            close_alert,
        )
        .role(ButtonRole::Destructive),
    ])
    .on_dismiss_shared(close_alert);

    confirmation_dialog(
        I18N.text("ui-cupertino-presentations-export-archive"),
        show_confirmation.get(),
    )
    .message(I18N.text("ui-cupertino-presentations-export-archive-msg"))
    .actions(vec![
        AlertAction::new(
            I18N.text("ui-cupertino-presentations-export-png-json"),
            close_confirmation,
        ),
        AlertAction::new(
            I18N.text("ui-cupertino-presentations-export-manifest"),
            close_confirmation,
        ),
        AlertAction::new(I18N.text("ui-cupertino-cancel"), close_confirmation)
            .role(ButtonRole::Cancel),
    ])
    .on_dismiss_shared(close_confirmation);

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
                    triggers_card(
                        theme,
                        show_sheet,
                        show_popover,
                        show_alert,
                        show_confirmation,
                        show_inspector,
                    );
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    sheet_specimen_card(theme);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    alert_specimen_card(theme, suppress_alerts);
                    if compact {
                        spacer().modifier(Modifier::new().height(Dp(84.0)));
                    }
                });
        });
}

#[tessera]
fn triggers_card(
    theme: CupertinoTheme,
    show_sheet: State<bool>,
    show_popover: State<bool>,
    show_alert: State<bool>,
    show_confirmation: State<bool>,
    show_inspector: State<bool>,
) {
    let secondary = theme.secondary_label_color();
    let title = I18N.text("ui-cupertino-presentations-triggers-title");
    let header_title = title.clone();
    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::WindowOnRect);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    text(I18N.text("ui-cupertino-presentations-triggers-subtitle"))
                        .style(TextStyle::subheadline())
                        .color(secondary);
                    spacer().modifier(Modifier::new().height(Dp(14.0)));
                    flow_row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .item_spacing(Dp(12.0))
                        .line_spacing(Dp(10.0))
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            button(I18N.text("ui-cupertino-presentations-present-sheet"))
                                .style(ButtonStyle::BorderedProminent)
                                .on_click(move || show_sheet.set(true));

                            popover(show_popover.get())
                                .on_dismiss(move || show_popover.set(false))
                                .content(move || {
                                    column()
                                        .modifier(
                                            Modifier::new().width(Dp(240.0)).padding_all(Dp(16.0)),
                                        )
                                        .children(move || {
                                            text(
                                                I18N.text(
                                                    "ui-cupertino-presentations-popover-title",
                                                ),
                                            )
                                            .style(TextStyle::headline())
                                            .single_line(true);
                                            spacer().modifier(Modifier::new().height(Dp(6.0)));
                                            text(
                                                I18N.text(
                                                    "ui-cupertino-presentations-popover-desc",
                                                ),
                                            )
                                            .style(TextStyle::caption1())
                                            .color(secondary);
                                        });
                                })
                                .child(move || {
                                    button(I18N.text("ui-cupertino-presentations-show-popover"))
                                        .style(ButtonStyle::Bordered)
                                        .on_click(move || show_popover.set(true));
                                });

                            button(I18N.text("ui-cupertino-presentations-critical-alert"))
                                .style(ButtonStyle::Bordered)
                                .on_click(move || show_alert.set(true));

                            button(I18N.text("ui-cupertino-presentations-action-sheet"))
                                .style(ButtonStyle::Bordered)
                                .on_click(move || show_confirmation.set(true));

                            button(I18N.text("ui-cupertino-presentations-toggle-inspector"))
                                .style(ButtonStyle::Bordered)
                                .on_click(move || show_inspector.set(!show_inspector.get()));
                        });
                });
        });
}

#[tessera]
fn sheet_specimen_card(theme: CupertinoTheme) {
    let surface = if theme.appearance == Appearance::Dark {
        srgb(42, 42, 42)
    } else {
        srgb(244, 244, 245)
    };
    let border = theme.separator_color();
    let grabber = theme.tertiary_label_color();
    let secondary = theme.secondary_label_color();
    let shape = Shape::continuous_rounded_rectangle(Dp(22.0));
    let title = I18N.text("ui-cupertino-presentations-sheet-specimen");
    let header_title = title.clone();

    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::BottomSheetInset);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .background_with_shape(surface, shape)
                        .border_with_shape(Dp(0.5), border, shape),
                )
                .children(move || {
                    spacer().modifier(Modifier::new().height(Dp(10.0)));
                    spacer().modifier(
                        Modifier::new()
                            .size(Dp(36.0), Dp(5.0))
                            .background_with_shape(grabber, Shape::CAPSULE),
                    );
                    row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .modifier(
                            Modifier::new()
                                .fill_max_width()
                                .padding_symmetric(Dp(12.0), Dp(12.0)),
                        )
                        .children(|| {
                            button(I18N.text("ui-cupertino-cancel"))
                                .style(ButtonStyle::Glass)
                                .on_click(|| {});
                            spacer().modifier(Modifier::new().width(Dp(8.0)));
                            boxed()
                                .alignment(Alignment::Center)
                                .modifier(Modifier::new().weight(1.0))
                                .children(|| {
                                    text(I18N.text("ui-cupertino-presentations-new-profile"))
                                        .style(TextStyle::subheadline_emphasized());
                                });
                            spacer().modifier(Modifier::new().width(Dp(8.0)));
                            button(I18N.text("ui-cupertino-done"))
                                .style(ButtonStyle::GlassProminent)
                                .on_click(|| {});
                        });
                    divider();
                    column()
                        .modifier(Modifier::new().fill_max_width().padding_all(Dp(14.0)))
                        .children(move || {
                            specimen_kv(
                                I18N.text("ui-cupertino-presentations-target-device"),
                                "iPhone 18 Pro · macOS 27",
                                secondary,
                            );
                            spacer().modifier(Modifier::new().height(Dp(10.0)));
                            specimen_kv(
                                I18N.text("ui-cupertino-presentations-scale-factor"),
                                "2.0× / 3.0× Retina",
                                secondary,
                            );
                            spacer().modifier(Modifier::new().height(Dp(10.0)));
                            specimen_kv(
                                I18N.text("ui-cupertino-presentations-backdrop-sampling"),
                                "PaddedLocal (24 pt)",
                                secondary,
                            );
                        });
                });
        });
}

#[tessera]
fn specimen_kv(#[prop(into)] key: String, #[prop(into)] value: String, value_color: Color) {
    row()
        .main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            text(key.clone())
                .style(TextStyle::subheadline())
                .single_line(true);
            spacer().modifier(Modifier::new().width(Dp(10.0)));
            text(value.clone())
                .style(TextStyle::footnote())
                .color(value_color)
                .single_line(true);
        });
}

#[tessera]
fn alert_specimen_card(theme: CupertinoTheme, suppress_alerts: State<bool>) {
    let surface = if theme.appearance == Appearance::Dark {
        srgb(36, 36, 36)
    } else {
        srgb(246, 246, 247)
    };
    let border = theme.separator_color();
    let secondary = theme.secondary_label_color();
    let red = theme.system_red();
    let yellow = theme.system_yellow();
    let shape = Shape::continuous_rounded_rectangle(Dp(22.0));
    let title = I18N.text("ui-cupertino-presentations-alert-specimen");
    let header_title = title.clone();

    group_box()
        .title(title)
        .label(move || {
            group_header(header_title.clone(), CupertinoSymbol::ExclamationBubble);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            boxed()
                .alignment(Alignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .padding_symmetric(Dp::ZERO, Dp(8.0)),
                )
                .children(move || {
                    column()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .modifier(
                            Modifier::new()
                                .size_in(None, Some(Dp(360.0)), None, None)
                                .fill_max_width()
                                .background_with_shape(surface, shape)
                                .border_with_shape(Dp(0.5), border, shape)
                                .padding_all(Dp(20.0)),
                        )
                        .children(move || {
                            boxed()
                                .alignment(Alignment::BottomEnd)
                                .modifier(Modifier::new().size(Dp(50.0), Dp(50.0)))
                                .children(move || {
                                    boxed()
                                        .alignment(Alignment::Center)
                                        .modifier(Modifier::new().fill_max_size())
                                        .children(move || {
                                            cupertino_symbol(
                                                CupertinoSymbol::TrashCircle,
                                                Dp(44.0),
                                            )
                                            .color(red);
                                        });
                                    boxed()
                                        .alignment(Alignment::Center)
                                        .modifier(
                                            Modifier::new()
                                                .size(Dp(20.0), Dp(20.0))
                                                .background_with_shape(
                                                    Color::BLACK.with_alpha(0.93),
                                                    Shape::Ellipse,
                                                ),
                                        )
                                        .children(move || {
                                            cupertino_symbol(
                                                CupertinoSymbol::WarningTriangle,
                                                Dp(14.0),
                                            )
                                            .color(yellow);
                                        });
                                });
                            spacer().modifier(Modifier::new().height(Dp(14.0)));
                            text(I18N.text("ui-cupertino-presentations-delete-golden-title"))
                                .style(TextStyle::headline());
                            spacer().modifier(Modifier::new().height(Dp(6.0)));
                            text(I18N.text("ui-cupertino-presentations-delete-golden-msg"))
                                .style(TextStyle::footnote())
                                .color(secondary);
                            spacer().modifier(Modifier::new().height(Dp(14.0)));
                            let dont_ask = I18N.text("ui-cupertino-presentations-dont-ask-drafts");
                            let dont_ask_a11y = dont_ask.clone();
                            row()
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .modifier(Modifier::new().fill_max_width())
                                .children(move || {
                                    text(dont_ask.clone())
                                        .style(TextStyle::footnote())
                                        .modifier(Modifier::new().weight(1.0));
                                    spacer().modifier(Modifier::new().width(Dp(8.0)));
                                    toggle(suppress_alerts.get())
                                        .style(ToggleStyle::Switch)
                                        .accessibility_label(dont_ask_a11y.clone())
                                        .on_value_change(move |value| suppress_alerts.set(value));
                                });
                            spacer().modifier(Modifier::new().height(Dp(16.0)));
                            row()
                                .modifier(Modifier::new().fill_max_width())
                                .children(|| {
                                    button(I18N.text("ui-cupertino-cancel"))
                                        .style(ButtonStyle::Bordered)
                                        .on_click(|| {})
                                        .modifier(Modifier::new().weight(1.0));
                                    spacer().modifier(Modifier::new().width(Dp(10.0)));
                                    button(I18N.text("ui-cupertino-delete"))
                                        .style(ButtonStyle::BorderedProminent)
                                        .role(ButtonRole::Destructive)
                                        .on_click(|| {})
                                        .modifier(Modifier::new().weight(1.0));
                                });
                        });
                });
        });
}
