use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Color, Dp, Modifier, State,
    accesskit::{Action, Role},
    remember, tessera,
    testing::{TestProbe, UiTest},
    use_context,
    winit::keyboard::NamedKey,
};

use crate::column::column;

use super::{
    super::{
        text::text,
        theme::{ContentColor, CupertinoIdiom, TextStyle, cupertino_theme},
    },
    ListStyle, list, list_row, list_section,
};

#[tessera]
fn fixture(style: ListStyle, probe: TestProbe<Option<State<usize>>>) {
    let selected = remember(|| 0usize);
    probe.set(Some(selected));
    column().children(move || {
        list()
            .style(style)
            .selection(selected.get())
            .on_select(move |tag| selected.set(tag))
            .accessibility_label("Mailboxes")
            .modifier(Modifier::new().size(Dp(240.0), Dp(240.0)))
            .content(move || {
                list_section()
                    .header("Favorites")
                    .footer("Synced across devices.")
                    .content(move || {
                        for (tag, name) in ["Inbox", "Drafts", "Sent"].into_iter().enumerate() {
                            list_row(tag).accessibility_label(name).content(move || {
                                text(name).modifier(Modifier::new().semantics(SemanticsArgs {
                                    test_tag: Some(format!("row-{tag}")),
                                    ..Default::default()
                                }));
                            });
                        }
                    });
            });
    });
}

fn selected(ui: &UiTest) -> Vec<String> {
    ui.inspect_accessibility()
        .expect("published semantics")
        .nodes()
        .iter()
        .filter(|(_, node)| node.role() == Role::ListBoxOption && node.is_selected() == Some(true))
        .filter_map(|(_, node)| node.label().map(str::to_owned))
        .collect()
}

#[test]
fn clicking_and_arrow_keys_select_rows() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(300, 300)
        .content(|| fixture(ListStyle::Automatic, probe.clone()));
    ui.frame();
    let selection = probe.get().expect("fixture state");
    assert_eq!(selected(&ui), ["Inbox"]);
    assert!(
        ui.inspect_accessibility()
            .expect("published semantics")
            .find("Mailboxes", Role::ListBox)
            .is_some()
    );
    let (sent, _) = ui
        .inspect_accessibility()
        .expect("published semantics")
        .find("Sent", Role::ListBoxOption)
        .map(|(id, node)| (id, node.clone()))
        .expect("row");
    assert!(ui.accessibility_action(sent, Action::Click));
    ui.frames(2);
    assert_eq!(selection.get(), 2);
    assert_eq!(selected(&ui), ["Sent"]);
    ui.press_key(NamedKey::ArrowUp);
    ui.frames(2);
    assert_eq!(selection.get(), 1, "the arrow keys move the selection");
}

#[test]
fn sidebar_rows_are_taller() {
    let height = |style| {
        let probe = TestProbe::default();
        let mut ui = UiTest::new()
            .viewport(300, 300)
            .content(move || fixture(style, probe.clone()));
        ui.frame();
        let bounds = ui
            .inspect_accessibility()
            .expect("published semantics")
            .find("Inbox", Role::ListBoxOption)
            .and_then(|(_, node)| node.bounds())
            .expect("row bounds");
        bounds.y1 - bounds.y0
    };
    assert_eq!(height(ListStyle::Inset), 28.0);
    assert_eq!(height(ListStyle::Sidebar), 32.0);
    assert_eq!(height(ListStyle::InsetGrouped), 52.0);
}

#[tessera]
fn color_reader(probe: TestProbe<Option<Color>>, label: String) {
    probe.set(use_context::<ContentColor>().map(|color| color.get().0));
    text(label);
}

#[tessera]
fn multiline_sidebar_fixture(
    selected_color: TestProbe<Option<Color>>,
    unselected_color: TestProbe<Option<Color>>,
) {
    cupertino_theme()
        .idiom(CupertinoIdiom::Touch)
        .child(move || {
            let selected_color = selected_color.clone();
            let unselected_color = unselected_color.clone();
            list()
                .style(ListStyle::Sidebar)
                .selection(0)
                .on_select(|_| {})
                .modifier(Modifier::new().size(Dp(260.0), Dp(260.0)))
                .content(move || {
                    let selected_color = selected_color.clone();
                    let unselected_color = unselected_color.clone();
                    list_row(0)
                        .accessibility_label("Collections & Tables")
                        .content(move || {
                            let selected_color = selected_color.clone();
                            column().children(move || {
                                color_reader(selected_color.clone(), "Collections & Tables".into());
                                text("Grouped lists, expandable outlines, and tables")
                                    .style(TextStyle::footnote())
                                    .modifier(Modifier::new().semantics(SemanticsArgs {
                                        test_tag: Some("subtitle".into()),
                                        ..Default::default()
                                    }));
                            });
                        });
                    list_row(1)
                        .accessibility_label("Settings")
                        .content(move || {
                            color_reader(unselected_color.clone(), "Settings".into());
                        });
                });
        });
}

#[test]
fn multiline_rows_expand_without_clipping_and_selected_sidebar_rows_use_white_ink() {
    let selected_color = TestProbe::default();
    let unselected_color = TestProbe::default();

    let mut ui = UiTest::new()
        .viewport(320, 320)
        .content(|| multiline_sidebar_fixture(selected_color.clone(), unselected_color.clone()));

    let frame = ui.frame();
    assert_eq!(selected_color.get(), Some(Color::WHITE));
    assert_eq!(unselected_color.get(), None);

    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let multiline_bounds = snapshot
        .find("Collections & Tables", Role::ListBoxOption)
        .and_then(|(_, node)| node.bounds())
        .expect("multiline row bounds");
    let single_bounds = snapshot
        .find("Settings", Role::ListBoxOption)
        .and_then(|(_, node)| node.bounds())
        .expect("single-line touch sidebar row bounds");
    assert_eq!(single_bounds.y1 - single_bounds.y0, 40.0);
    assert!(
        multiline_bounds.y1 - multiline_bounds.y0 > 40.0,
        "two-line row expands taller than minimum touch sidebar height"
    );
    let subtitle = frame.node("subtitle").bounds();
    assert!(
        f64::from(subtitle.y.0 + subtitle.height.0) <= multiline_bounds.y1,
        "subtitle fits inside expanded row without clipping"
    );
}
