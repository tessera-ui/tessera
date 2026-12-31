use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Dp, Modifier, State,
    accesskit::{Action, Rect, Toggled},
    remember, tessera,
    testing::{TestProbe, UiTest},
};

use crate::spacer::spacer;

use super::{
    super::{
        text::text,
        theme::{ContentColor, CupertinoIdiom, cupertino_theme},
    },
    ToolbarStyle, ToolbarSymbol, toolbar, toolbar_button, toolbar_group,
};

#[tessera]
fn fixture(navigation: bool) {
    let bar = toolbar().title("Documents").actions(|| {
        toolbar_button().label("Share");
    });
    if navigation {
        bar.navigation(|| {
            toolbar_button()
                .symbol(ToolbarSymbol::Back)
                .accessibility_label("Back");
        });
    }
}

fn bounds(ui: &UiTest, label: &str) -> Rect {
    ui.accessibility_node(label)
        .1
        .bounds()
        .expect("published bounds")
}

#[test]
fn items_and_title_follow_the_window_toolbar_insets() {
    let mut ui = UiTest::new().viewport(600, 200).content(|| fixture(true));
    ui.frames(2);
    let divider = ui.node("divider").bounds();
    assert_eq!((divider.y.0, divider.width.0), (52, 600));
    let back = bounds(&ui, "Back");
    assert_eq!((back.x0, back.y0, back.x1, back.y1), (8.0, 8.0, 44.0, 44.0));
    let share = bounds(&ui, "Share");
    assert_eq!((share.y0, share.y1, share.x1), (8.0, 44.0, 592.0));
    assert_eq!(bounds(&ui, "Documents").x0, 56.0);

    let mut ui = UiTest::new().viewport(600, 200).content(|| fixture(false));
    ui.frames(2);
    assert_eq!(bounds(&ui, "Documents").x0, 20.0);
}

#[tessera]
fn floating_group_fixture(probe: TestProbe<Option<(State<bool>, State<u32>)>>) {
    let inspector_active = remember(|| false);
    let filter_clicks = remember(|| 0u32);
    probe.set(Some((inspector_active, filter_clicks)));
    cupertino_theme()
        .idiom(CupertinoIdiom::Touch)
        .child(move || {
            toolbar()
                .style(ToolbarStyle::Floating)
                .navigation(|| {
                    toolbar_button()
                        .icon(|| {
                            text("*").modifier(Modifier::new().semantics(SemanticsArgs {
                                test_tag: Some("custom-icon".into()),
                                ..Default::default()
                            }));
                        })
                        .accessibility_label("Pin");
                })
                .actions(move || {
                    toolbar_group().gap(Dp(4.0)).content(move || {
                        toolbar_button()
                            .symbol(ToolbarSymbol::Filter)
                            .accessibility_label("Filter")
                            .on_click(move || filter_clicks.set(filter_clicks.get() + 1));
                        toolbar_button()
                            .symbol(ToolbarSymbol::Share)
                            .accessibility_label("Share");
                        toolbar_button()
                            .symbol(ToolbarSymbol::Inspector)
                            .active(inspector_active.get())
                            .accessibility_label("Inspector")
                            .on_click(move || inspector_active.set(!inspector_active.get()));
                    });
                    spacer().modifier(Modifier::new().width(Dp(4.0)));
                    toolbar_button()
                        .symbol(ToolbarSymbol::More)
                        .accessibility_label("More");
                });
        });
}

#[test]
fn floating_toolbar_omits_divider_and_fuses_grouped_buttons_with_active_toggle_state() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(420, 120)
        .content(|| floating_group_fixture(probe.clone()));
    ui.frames(2);
    let (inspector_active, filter_clicks) = probe.get().expect("fixture controls");

    let has_divider = ui
        .inspect_components()
        .nodes()
        .iter()
        .any(|node| node.name().ends_with("divider"));
    assert!(
        !has_divider,
        "floating toolbars must not emit a bottom divider"
    );

    let group_count = ui
        .inspect_components()
        .nodes()
        .iter()
        .filter(|node| node.name() == "glass_group")
        .count();
    let glass_count = ui
        .inspect_components()
        .nodes()
        .iter()
        .filter(|node| node.name() == "glass")
        .count();
    assert_eq!(
        group_count, 0,
        "toolbar_group renders one continuous glass capsule instead of pinched metaballs"
    );
    assert_eq!(
        glass_count, 3,
        "Pin, the shared toolbar_group capsule, and More each emit one glass surface"
    );

    let filter = bounds(&ui, "Filter");
    let share = bounds(&ui, "Share");
    assert_eq!(
        filter.y1 - filter.y0,
        44.0,
        "touch toolbar buttons use 44dp height"
    );
    assert_eq!(
        share.x0 - filter.x1,
        4.0,
        "grouped buttons respect group gap"
    );

    let (filter_id, _) = ui.accessibility_node("Filter");
    assert!(ui.accessibility_action(filter_id, Action::Click));
    ui.frame();
    assert_eq!(filter_clicks.get(), 1);

    let (inspector_id, inspector_node) = ui.accessibility_node("Inspector");
    assert_eq!(inspector_node.toggled(), Some(Toggled::False));
    assert!(ui.accessibility_action(inspector_id, Action::Click));
    ui.frames(2);
    assert!(inspector_active.get());
    let (_, inspector_node) = ui.accessibility_node("Inspector");
    assert_eq!(inspector_node.toggled(), Some(Toggled::True));
    assert!(ui.frame().node("custom-icon").bounds().width.0 > 0);
}

#[tessera]
fn all_symbols_fixture(probe: TestProbe<Option<State<Option<tessera_ui::Color>>>>) {
    let observed = remember(|| None::<tessera_ui::Color>);
    probe.set(Some(observed));
    toolbar().actions(move || {
        for (index, symbol) in [
            ToolbarSymbol::Back,
            ToolbarSymbol::Sidebar,
            ToolbarSymbol::Search,
            ToolbarSymbol::Share,
            ToolbarSymbol::Filter,
            ToolbarSymbol::Appearance,
            ToolbarSymbol::Inspector,
            ToolbarSymbol::Add,
            ToolbarSymbol::More,
        ]
        .into_iter()
        .enumerate()
        {
            toolbar_button()
                .symbol(symbol)
                .accessibility_label(format!("Symbol {index}"));
        }
        toolbar_button()
            .active(true)
            .accessibility_label("Tinted Icon")
            .icon(move || {
                if let Some(color) = tessera_ui::use_context::<ContentColor>() {
                    observed.set(Some(color.get().0));
                }
            });
    });
}

#[test]
fn active_toolbar_button_provides_tint_color_to_custom_icon_and_lays_out_all_symbols() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(800, 120)
        .content(|| all_symbols_fixture(probe.clone()));
    ui.frames(2);
    for index in 0..9 {
        let rect = bounds(&ui, &format!("Symbol {index}"));
        assert_eq!((rect.x1 - rect.x0, rect.y1 - rect.y0), (36.0, 36.0));
    }
    let inherited_ink = probe
        .get()
        .expect("probe state")
        .get()
        .expect("ContentColor inherited by active icon");
    assert_eq!(
        inherited_ink,
        super::super::theme::CupertinoTheme::default().tint_color()
    );
}
