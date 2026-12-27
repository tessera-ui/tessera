//! Screen 4: Searchable bar with scopes, tokens, text fields, secure input, and multiline editor.

use tessera_components::{
    alignment::CrossAxisAlignment,
    column::column,
    experiment::cupertino::{
        divider::divider,
        group_box::group_box,
        picker::{PickerStyle, picker},
        scroll_view::scroll_view,
        searchable::searchable,
        text::text,
        text_field::{TextFieldStyle, secure_field, text_editor, text_field},
        theme::{AccentColor, CupertinoTheme, TextStyle},
    },
    flow_row::flow_row,
    row::row,
    spacer::spacer,
};
use tessera_foundation::modifier::{ClickableArgs, ModifierExt as _, Padding};
use tessera_ui::{Callback, Dp, Modifier, State, accesskit::Role, remember, tessera, use_context};

use super::{
    ShowcaseEnv,
    shared::{CupertinoSymbol, cupertino_symbol, group_header, status_pill},
};

const INITIAL_RELEASE_NOTES: &str = "• Adopted Liquid Glass navigation chrome with adaptive specular highlights.\n• Unified semantic typography metrics across macOS 27 and iOS 27.\n• Added rubber-band scroll physics and keyboard focus ring transitions.";

/// Showcases searchable scopes, tokens, rounded text fields, secure inputs, and multiline editing.
#[tessera]
pub(crate) fn search_and_inputs_screen() {
    let local_query = remember(|| String::from("glassEffect"));
    let local_scope = remember(|| 0usize);
    let release_notes = remember(|| String::from(INITIAL_RELEASE_NOTES));

    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let accent = match use_context::<AccentColor>() {
        Some(accent) => accent.get().0,
        None => theme.tint_color(),
    };
    let env = use_context::<ShowcaseEnv>().map(|ctx| ctx.get());
    let (search_query, search_scope, compact) = match env {
        Some(env) => (
            env.search_query,
            env.search_scope,
            env.viewport_width.get() < Dp(680.0),
        ),
        None => (local_query, local_scope, false),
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
                    if env.is_none() {
                        if compact {
                            searchable(search_query.get())
                                .prompt("Search Cupertino components, symbols, tokens")
                                .scopes(vec![
                                    "All".into(),
                                    "Controls".into(),
                                    "Shaders".into(),
                                    "Tokens".into(),
                                ])
                                .scope(search_scope.get())
                                .suggestions(vec![
                                    "GlassEffectContainer".into(),
                                    "GlassButtonStyle".into(),
                                    "NavigationSplitView".into(),
                                ])
                                .on_change(move |next| search_query.set(next))
                                .on_scope_change(move |index| search_scope.set(index))
                                .modifier(Modifier::new().fill_max_width());
                        } else {
                            picker(
                                search_scope.get(),
                                vec![
                                    "All".into(),
                                    "Controls".into(),
                                    "Shaders".into(),
                                    "Tokens".into(),
                                ],
                            )
                            .style(PickerStyle::Segmented)
                            .accessibility_label("Search Scope")
                            .on_select(move |index| search_scope.set(index))
                            .modifier(Modifier::new().fill_max_width());
                        }
                        spacer().modifier(Modifier::new().height(Dp(20.0)));
                    }
                    tokens_and_matches_card(theme, accent, search_query);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    text_fields_card(theme);
                    spacer().modifier(Modifier::new().height(Dp(20.0)));
                    multiline_editor_card(theme, release_notes);
                    if compact {
                        spacer().modifier(Modifier::new().height(Dp(84.0)));
                    }
                });
        });
}

#[tessera]
fn tokens_and_matches_card(
    theme: CupertinoTheme,
    accent: tessera_ui::Color,
    search_query: State<String>,
) {
    let cyan = theme.system_cyan();
    let indigo = theme.system_indigo();
    let green = theme.system_green();
    let query = search_query.get().to_lowercase();
    let show_container =
        query.is_empty() || query.contains("glass") || "glasseffectcontainer".contains(&query);
    let show_button_style =
        query.is_empty() || query.contains("glass") || "glassbuttonstyle".contains(&query);

    group_box()
        .title("Search Tokens & Matching Symbols")
        .label(|| {
            group_header(
                "Search Tokens & Matching Symbols",
                CupertinoSymbol::SparkleMagnifyingGlass,
            );
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    flow_row()
                        .cross_axis_alignment(CrossAxisAlignment::Center)
                        .item_spacing(Dp(8.0))
                        .line_spacing(Dp(8.0))
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            status_pill("Material: Glass", cyan).symbol(CupertinoSymbol::Sparkles);
                            status_pill("Platform: 27", indigo)
                                .symbol(CupertinoSymbol::PaintbrushFill);
                            status_pill("Verified", green).symbol(CupertinoSymbol::VerifiedSeal);
                        });
                    spacer().modifier(Modifier::new().height(Dp(12.0)));
                    divider();
                    spacer().modifier(Modifier::new().height(Dp(10.0)));
                    if show_container || !show_button_style {
                        suggestion_row(
                            CupertinoSymbol::GlassOverlap,
                            accent,
                            "GlassEffectContainer",
                            "Combines and morphs nearby Liquid Glass elements",
                            theme,
                            search_query,
                        );
                    }
                    if show_button_style || !show_container {
                        spacer().modifier(Modifier::new().height(Dp(8.0)));
                        suggestion_row(
                            CupertinoSymbol::CapsuleHalf,
                            accent,
                            "GlassButtonStyle (.glass / .glassProminent)",
                            "Context-aware translucent button artwork",
                            theme,
                            search_query,
                        );
                    }
                });
        });
}

#[tessera]
fn suggestion_row(
    symbol: CupertinoSymbol,
    accent: tessera_ui::Color,
    #[prop(into)] title: String,
    #[prop(into)] detail: String,
    theme: CupertinoTheme,
    search_query: State<String>,
) {
    let secondary = theme.secondary_label_color();
    let tertiary = theme.tertiary_label_color();
    let label = title.clone();
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .fill_max_width()
                .padding_symmetric(Dp::ZERO, Dp(2.0))
                .clickable(ClickableArgs {
                    on_click: Callback::new(move || search_query.set(label.clone())),
                    role: Some(Role::Button),
                    label: Some(title.clone()),
                    ..Default::default()
                }),
        )
        .children(move || {
            cupertino_symbol(symbol, Dp(26.0)).color(accent);
            spacer().modifier(Modifier::new().width(Dp(12.0)));
            column()
                .modifier(Modifier::new().weight(1.0))
                .children(move || {
                    text(title.clone()).style(TextStyle::subheadline_emphasized());
                    text(detail.clone())
                        .style(TextStyle::caption1())
                        .color(secondary);
                });
            spacer().modifier(Modifier::new().width(Dp(8.0)));
            cupertino_symbol(CupertinoSymbol::ArrowUpLeft, Dp(14.0)).color(tertiary);
        });
}

#[tessera]
fn text_fields_card(theme: CupertinoTheme) {
    let secondary = theme.secondary_label_color();
    group_box()
        .title("Text Fields & Secure Inputs")
        .label(|| {
            group_header("Text Fields & Secure Inputs", CupertinoSymbol::CursorIBeam);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    labeled_input("Project Name", secondary, || {
                        text_field()
                            .style(TextFieldStyle::RoundedBorder)
                            .placeholder("Enter project title")
                            .initial_text("Tessera Cupertino Component Suite")
                            .accessibility_label("Project Name")
                            .modifier(Modifier::new().fill_max_width());
                    });
                    spacer().modifier(Modifier::new().height(Dp(14.0)));
                    labeled_input("Bundle Identifier", secondary, || {
                        text_field()
                            .style(TextFieldStyle::RoundedBorder)
                            .placeholder("com.example.app")
                            .initial_text("ui.tessera.showcase")
                            .accessibility_label("Bundle Identifier")
                            .modifier(Modifier::new().fill_max_width());
                    });
                    spacer().modifier(Modifier::new().height(Dp(14.0)));
                    labeled_input("Optional Tagline (Placeholder State)", secondary, || {
                        text_field()
                            .style(TextFieldStyle::RoundedBorder)
                            .placeholder("Add a concise human-readable summary…")
                            .accessibility_label("Optional Tagline")
                            .modifier(Modifier::new().fill_max_width());
                    });
                    spacer().modifier(Modifier::new().height(Dp(14.0)));
                    labeled_input("Signing Token (SecureField)", secondary, || {
                        secure_field()
                            .style(TextFieldStyle::RoundedBorder)
                            .placeholder("API secret key")
                            .initial_text("sk_live_tessera_9842")
                            .accessibility_label("Signing Token")
                            .modifier(Modifier::new().fill_max_width());
                    });
                });
        });
}

#[tessera]
fn labeled_input(
    #[prop(into)] caption: String,
    color: tessera_ui::Color,
    content: tessera_ui::RenderSlot,
) {
    column()
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            text(caption.clone())
                .style(TextStyle::caption1().with_weight(500))
                .color(color)
                .single_line(true);
            spacer().modifier(Modifier::new().height(Dp(6.0)));
            content.render();
        });
}

#[tessera]
fn multiline_editor_card(theme: CupertinoTheme, release_notes: State<String>) {
    let secondary = theme.secondary_label_color();
    let char_count = release_notes.with(|s| s.chars().count());
    group_box()
        .title("Multiline Text Editor")
        .label(|| {
            group_header("Multiline Text Editor", CupertinoSymbol::DocText);
        })
        .modifier(Modifier::new().fill_max_width())
        .child(move || {
            column()
                .modifier(Modifier::new().fill_max_width())
                .children(move || {
                    text_editor()
                        .initial_text(INITIAL_RELEASE_NOTES)
                        .min_height(Dp(116.0))
                        .accessibility_label("Release Notes")
                        .on_change(move |value: String| {
                            release_notes.set(value.clone());
                            value
                        })
                        .modifier(Modifier::new().fill_max_width());
                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                    row()
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            text("Supports rich paste, selection affinity, and IME composition.")
                                .style(TextStyle::caption1())
                                .color(secondary)
                                .modifier(Modifier::new().weight(1.0));
                            spacer().modifier(Modifier::new().width(Dp(8.0)));
                            text(format!("{char_count} chars"))
                                .style(TextStyle::caption1())
                                .color(secondary)
                                .single_line(true);
                        });
                });
        });
}
