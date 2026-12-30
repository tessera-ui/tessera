//! Editorial Apple HIG page primitives shared across Cupertino specification screens.

use tessera_components::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    experiment::cupertino::{
        divider::divider,
        form::{FormStyle, form, form_section, labeled_content},
        picker::{PickerStyle, picker},
        scroll_view::scroll_view,
        text::text,
        theme::{CupertinoTheme, TextStyle},
    },
    modifier::ModifierExt as _,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};
use tessera_foundation::modifier::{ClickableArgs, ModifierExt as _, Padding};
use tessera_ui::{
    Callback, Color, Dp, Modifier, RenderSlot, accesskit::Role, remember, tessera, use_context,
};

use crate::res::I18N;

use super::{
    CupertinoDestination, ShowcaseEnv,
    shared::{CupertinoSymbol, cupertino_symbol, status_pill},
};

/// Active tab inside a Cupertino HIG specification article.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ArticleTab {
    #[default]
    Playground,
    Guidelines,
    Accessibility,
}

/// A single concise Do or Don't bullet shown in a HIG guidance pair.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GuidanceItem {
    pub title: String,
    pub body: String,
}

impl GuidanceItem {
    pub(crate) fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
        }
    }
}

/// A key/value specification row rendered inside [`hig_spec_card`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpecRow {
    pub label: String,
    pub value: String,
}

impl SpecRow {
    pub(crate) fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
        }
    }
}

/// Full Apple HIG specification article with segmented tabs and sequential page navigation.
#[tessera]
pub(crate) fn hig_article(
    #[prop(into)] category_label: String,
    accent: Color,
    #[prop(into)] summary: String,
    playground: Option<RenderSlot>,
    guidelines: Option<RenderSlot>,
    accessibility: Option<RenderSlot>,
    previous: Option<CupertinoDestination>,
    next: Option<CupertinoDestination>,
    compact: Option<bool>,
) {
    let compact = compact.unwrap_or(false);
    let playground = playground.unwrap_or_else(RenderSlot::empty);
    let guidelines = guidelines.unwrap_or_else(RenderSlot::empty);
    let accessibility = accessibility.unwrap_or_else(RenderSlot::empty);
    let env = use_context::<ShowcaseEnv>().map(|ctx| ctx.get());
    let previous = if let (Some(env), Some(target)) = (env, previous) {
        Some((
            target.title(),
            Callback::new(move || env.open_destination(target)),
        ))
    } else {
        None
    };
    let next = if let (Some(env), Some(target)) = (env, next) {
        Some((
            target.title(),
            Callback::new(move || env.open_destination(target)),
        ))
    } else {
        None
    };
    let tab = remember(ArticleTab::default);
    let active_tab = tab.get();
    let tab_index = match active_tab {
        ArticleTab::Playground => 0,
        ArticleTab::Guidelines => 1,
        ArticleTab::Accessibility => 2,
    };
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let secondary = theme.secondary_label_color();
    let horizontal_pad = if compact { Dp(16.0) } else { Dp(28.0) };
    let bottom_pad = if compact { Dp(98.0) } else { Dp(44.0) };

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
                            Some(Dp(940.0)),
                            None,
                            None,
                        ))
                        .children(move || {
                            row()
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .modifier(Modifier::new().fill_max_width())
                                .children(move || {
                                    status_pill(category_label.clone(), accent);
                                });
                            spacer().modifier(Modifier::new().height(Dp(10.0)));
                            text(summary.clone())
                                .style(TextStyle::body())
                                .color(secondary);
                            spacer().modifier(Modifier::new().height(Dp(16.0)));
                            picker(
                                tab_index,
                                vec![
                                    I18N.text("ui-cupertino-tab-playground"),
                                    I18N.text("ui-cupertino-tab-guidelines"),
                                    I18N.text("ui-cupertino-tab-accessibility"),
                                ],
                            )
                            .style(PickerStyle::Segmented)
                            .accessibility_label(I18N.text("ui-cupertino-section-tabs"))
                            .on_select(move |index| {
                                let next_tab = match index {
                                    1 => ArticleTab::Guidelines,
                                    2 => ArticleTab::Accessibility,
                                    _ => ArticleTab::Playground,
                                };
                                tab.set(next_tab);
                            })
                            .modifier(Modifier::new().fill_max_width());
                            spacer().modifier(Modifier::new().height(Dp(20.0)));

                            match active_tab {
                                ArticleTab::Playground => playground.render(),
                                ArticleTab::Guidelines => guidelines.render(),
                                ArticleTab::Accessibility => accessibility.render(),
                            }

                            if previous.is_some() || next.is_some() {
                                spacer().modifier(Modifier::new().height(Dp(24.0)));
                                hig_footer(theme, compact)
                                    .previous_optional(previous.clone())
                                    .next_optional(next.clone());
                            }
                        });
                });
        });
}

/// Crisp Apple grouped card with optional header symbol, title, and description.
#[tessera]
pub(crate) fn hig_card(
    #[prop(into)] title: Option<String>,
    #[prop(into)] subtitle: Option<String>,
    symbol: Option<CupertinoSymbol>,
    accent: Option<Color>,
    child: Option<RenderSlot>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let card_bg = theme.secondary_system_grouped_background();
    let border_color = theme.separator_color().with_alpha(0.32);
    let secondary = theme.secondary_label_color();
    let icon_color = accent.unwrap_or_else(|| theme.tint_color());
    let shape = Shape::continuous_rounded_rectangle(Dp(20.0));
    let has_header = title.is_some() || subtitle.is_some();

    column()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .background_with_shape(card_bg, shape)
                .border_with_shape(Dp(0.5), border_color, shape)
                .padding_all(Dp(18.0)),
        )
        .children(move || {
            if let Some(title) = &title {
                let title = title.clone();
                row()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .modifier(Modifier::new().fill_max_width())
                    .children(move || {
                        if let Some(symbol) = symbol {
                            cupertino_symbol(symbol, Dp(18.0)).color(icon_color);
                            spacer().modifier(Modifier::new().width(Dp(8.0)));
                        }
                        text(title.clone())
                            .style(TextStyle::headline())
                            .modifier(Modifier::new().weight(1.0));
                    });
            }
            if let Some(subtitle) = &subtitle {
                let subtitle = subtitle.clone();
                if title.is_some() {
                    spacer().modifier(Modifier::new().height(Dp(4.0)));
                }
                text(subtitle)
                    .style(TextStyle::subheadline())
                    .color(secondary);
            }
            if has_header && child.is_some() {
                spacer().modifier(Modifier::new().height(Dp(14.0)));
            }
            if let Some(child) = child {
                child.render();
            }
        });
}

/// Recessed rounded stage inside a [`hig_card`] so live controls stand out clearly.
#[tessera]
pub(crate) fn hig_stage(child: Option<RenderSlot>) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let bg = theme.system_grouped_background();
    let border_color = theme.separator_color().with_alpha(0.24);
    let shape = Shape::continuous_rounded_rectangle(Dp(14.0));

    column()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .background_with_shape(bg, shape)
                .border_with_shape(Dp(0.5), border_color, shape)
                .padding_all(Dp(16.0)),
        )
        .children(move || {
            if let Some(child) = child {
                child.render();
            }
        });
}

/// Two-column (wide) or stacked (compact) Apple HIG Do and Don't guidance cards.
#[tessera]
pub(crate) fn hig_guidance_pair(
    do_items: Vec<GuidanceItem>,
    dont_items: Vec<GuidanceItem>,
    compact: bool,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let green = theme.system_green();
    let red = theme.system_red();

    if compact {
        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                guidance_column(
                    I18N.text("ui-cupertino-hig-do"),
                    CupertinoSymbol::CheckCircle,
                    green,
                    do_items.clone(),
                );
                spacer().modifier(Modifier::new().height(Dp(14.0)));
                guidance_column(
                    I18N.text("ui-cupertino-hig-dont"),
                    CupertinoSymbol::XmarkCircleFill,
                    red,
                    dont_items.clone(),
                );
            });
    } else {
        row()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                boxed()
                    .modifier(Modifier::new().weight(1.0))
                    .children(move || {
                        guidance_column(
                            I18N.text("ui-cupertino-hig-do"),
                            CupertinoSymbol::CheckCircle,
                            green,
                            do_items.clone(),
                        );
                    });
                spacer().modifier(Modifier::new().width(Dp(14.0)));
                boxed()
                    .modifier(Modifier::new().weight(1.0))
                    .children(move || {
                        guidance_column(
                            I18N.text("ui-cupertino-hig-dont"),
                            CupertinoSymbol::XmarkCircleFill,
                            red,
                            dont_items.clone(),
                        );
                    });
            });
    }
}

#[tessera]
fn guidance_column(
    heading: String,
    symbol: CupertinoSymbol,
    tint: Color,
    items: Vec<GuidanceItem>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let bg = theme.secondary_system_grouped_background();
    let secondary = theme.secondary_label_color();
    let shape = Shape::continuous_rounded_rectangle(Dp(20.0));

    column()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .background_with_shape(bg, shape)
                .border_with_shape(Dp(0.5), tint.with_alpha(0.35), shape)
                .padding_all(Dp(18.0)),
        )
        .children(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    cupertino_symbol(symbol, Dp(19.0)).color(tint);
                    spacer().modifier(Modifier::new().width(Dp(8.0)));
                    text(heading.clone())
                        .style(TextStyle::headline())
                        .color(tint)
                        .single_line(true);
                });
            spacer().modifier(Modifier::new().height(Dp(12.0)));
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    spacer().modifier(Modifier::new().height(Dp(10.0)));
                    divider();
                    spacer().modifier(Modifier::new().height(Dp(10.0)));
                }
                let title = item.title.clone();
                let body = item.body.clone();
                column()
                    .modifier(Modifier::new().fill_max_width())
                    .children(move || {
                        text(title.clone()).style(TextStyle::subheadline_emphasized());
                        spacer().modifier(Modifier::new().height(Dp(2.0)));
                        text(body.clone())
                            .style(TextStyle::footnote())
                            .color(secondary);
                    });
            }
        });
}

/// Platform adaptation callout contrasting Touch (iOS/iPadOS) and Desktop (macOS).
#[tessera]
pub(crate) fn hig_platform_note(
    #[prop(into)] touch_note: String,
    #[prop(into)] desktop_note: String,
    compact: bool,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let blue = theme.system_blue();
    let indigo = theme.system_indigo();

    hig_card()
        .title(I18N.text("ui-cupertino-hig-platform-adaptation"))
        .symbol(CupertinoSymbol::WindowOnRect)
        .accent(blue)
        .child(move || {
            if compact {
                column()
                    .modifier(Modifier::new().fill_max_width())
                    .children(move || {
                        platform_callout(
                            I18N.text("ui-cupertino-idiom-touch"),
                            touch_note.clone(),
                            blue,
                        );
                        spacer().modifier(Modifier::new().height(Dp(12.0)));
                        platform_callout(
                            I18N.text("ui-cupertino-idiom-desktop"),
                            desktop_note.clone(),
                            indigo,
                        );
                    });
            } else {
                row()
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .modifier(Modifier::new().fill_max_width())
                    .children(move || {
                        boxed()
                            .modifier(Modifier::new().weight(1.0))
                            .children(move || {
                                platform_callout(
                                    I18N.text("ui-cupertino-idiom-touch"),
                                    touch_note.clone(),
                                    blue,
                                );
                            });
                        spacer().modifier(Modifier::new().width(Dp(12.0)));
                        boxed()
                            .modifier(Modifier::new().weight(1.0))
                            .children(move || {
                                platform_callout(
                                    I18N.text("ui-cupertino-idiom-desktop"),
                                    desktop_note.clone(),
                                    indigo,
                                );
                            });
                    });
            }
        });
}

#[tessera]
fn platform_callout(title: String, body: String, tint: Color) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let bg = tint.with_alpha(0.08);
    let secondary = theme.secondary_label_color();
    let shape = Shape::continuous_rounded_rectangle(Dp(12.0));

    column()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .background_with_shape(bg, shape)
                .padding_all(Dp(14.0)),
        )
        .children(move || {
            text(title.clone())
                .style(TextStyle::subheadline_emphasized())
                .color(tint)
                .single_line(true);
            spacer().modifier(Modifier::new().height(Dp(4.0)));
            text(body.clone())
                .style(TextStyle::footnote())
                .color(secondary);
        });
}

/// Grouped specification table documenting semantics, keyboard, focus, and platform behavior.
#[tessera]
pub(crate) fn hig_spec_card(#[prop(into)] title: String, rows: Vec<SpecRow>) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let secondary = theme.secondary_label_color();

    form()
        .style(FormStyle::Grouped)
        .modifier(Modifier::new().fill_max_width())
        .content(move || {
            form_section().header(title.clone()).content(move || {
                for spec in rows.iter() {
                    let label = spec.label.clone();
                    let value = spec.value.clone();
                    labeled_content(label).content(move || {
                        text(value.clone())
                            .style(TextStyle::subheadline())
                            .color(secondary);
                    });
                }
            });
        });
}

#[tessera]
fn hig_footer(
    theme: CupertinoTheme,
    compact: bool,
    previous: Option<(String, Callback)>,
    next: Option<(String, Callback)>,
) {
    if compact {
        column()
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                if let Some((title, callback)) = &previous {
                    footer_nav_card(
                        theme,
                        I18N.text("ui-cupertino-nav-previous"),
                        title.clone(),
                        *callback,
                        false,
                    );
                }
                if previous.is_some() && next.is_some() {
                    spacer().modifier(Modifier::new().height(Dp(10.0)));
                }
                if let Some((title, callback)) = &next {
                    footer_nav_card(
                        theme,
                        I18N.text("ui-cupertino-nav-next"),
                        title.clone(),
                        *callback,
                        true,
                    );
                }
            });
    } else {
        row()
            .cross_axis_alignment(CrossAxisAlignment::Stretch)
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                if let Some((title, callback)) = previous.clone() {
                    boxed()
                        .modifier(Modifier::new().weight(1.0))
                        .children(move || {
                            footer_nav_card(
                                theme,
                                I18N.text("ui-cupertino-nav-previous"),
                                title.clone(),
                                callback,
                                false,
                            );
                        });
                } else {
                    spacer().modifier(Modifier::new().weight(1.0));
                }
                spacer().modifier(Modifier::new().width(Dp(12.0)));
                if let Some((title, callback)) = next.clone() {
                    boxed()
                        .modifier(Modifier::new().weight(1.0))
                        .children(move || {
                            footer_nav_card(
                                theme,
                                I18N.text("ui-cupertino-nav-next"),
                                title.clone(),
                                callback,
                                true,
                            );
                        });
                } else {
                    spacer().modifier(Modifier::new().weight(1.0));
                }
            });
    }
}

#[tessera]
fn footer_nav_card(
    theme: CupertinoTheme,
    eyebrow: String,
    title: String,
    on_click: Callback,
    trailing: bool,
) {
    let bg = theme.secondary_system_grouped_background();
    let border_color = theme.separator_color().with_alpha(0.32);
    let secondary = theme.secondary_label_color();
    let tint = theme.tint_color();
    let shape = Shape::continuous_rounded_rectangle(Dp(18.0));
    let label = format!("{eyebrow}: {title}");

    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .fill_max_width()
                .background_with_shape(bg, shape)
                .border_with_shape(Dp(0.5), border_color, shape)
                .clickable(ClickableArgs {
                    on_click,
                    role: Some(Role::Button),
                    label: Some(label),
                    ..Default::default()
                })
                .padding_symmetric(Dp(16.0), Dp(14.0)),
        )
        .children(move || {
            if !trailing {
                cupertino_symbol(CupertinoSymbol::ChevronLeft, Dp(14.0)).color(tint);
                spacer().modifier(Modifier::new().width(Dp(10.0)));
            }
            column()
                .modifier(Modifier::new().weight(1.0))
                .children(move || {
                    text(eyebrow.clone())
                        .style(TextStyle::caption1())
                        .color(secondary)
                        .single_line(true);
                    spacer().modifier(Modifier::new().height(Dp(2.0)));
                    text(title.clone())
                        .style(TextStyle::headline())
                        .color(tint)
                        .single_line(true);
                });
            if trailing {
                spacer().modifier(Modifier::new().width(Dp(10.0)));
                cupertino_symbol(CupertinoSymbol::ChevronRight, Dp(14.0)).color(tint);
            }
        });
}
