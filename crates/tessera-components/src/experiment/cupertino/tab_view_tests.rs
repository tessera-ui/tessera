use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    Dp, Modifier, State,
    accesskit::{Action, Role},
    remember, tessera,
    testing::{TestProbe, UiTest},
};

use crate::column::column;

use super::{
    super::{text::text, toolbar::ToolbarSymbol},
    TabItem, TabViewStyle, tab_view,
};

#[tessera]
fn fixture(probe: TestProbe<Option<State<usize>>>) {
    let page = remember(|| 0usize);
    probe.set(Some(page));
    column().children(move || {
        tab_view(page.get(), vec!["General".into(), "Advanced".into()])
            .on_select(move |index| page.set(index))
            .content(|index| {
                text(if index == 0 {
                    "General page"
                } else {
                    "Advanced page"
                });
            });
    });
}

fn shows(ui: &UiTest, label: &str) -> bool {
    ui.inspect_accessibility()
        .expect("published semantics")
        .nodes()
        .iter()
        .any(|(_, node)| node.label() == Some(label))
}

#[test]
fn choosing_a_tab_shows_its_page_and_the_tabs_sit_on_the_box_edge() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 300)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let page = probe.get().expect("fixture state");
    assert!(shows(&ui, "General page"));
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (advanced, tab) = snapshot.find("Advanced", Role::RadioButton).expect("tab");
    let tab = tab.bounds().expect("tab bounds");
    let (_, panel) = snapshot
        .nodes()
        .iter()
        .find(|(_, node)| node.role() == Role::TabPanel)
        .expect("tab panel");
    let panel = panel.bounds().expect("panel bounds");
    assert_eq!(
        (tab.y0 + tab.y1) / 2.0,
        panel.y0,
        "tabs are centred on the box's top edge"
    );
    assert!(ui.accessibility_action(advanced, Action::Click));
    ui.frames(2);
    assert_eq!(page.get(), 1);
    assert!(shows(&ui, "Advanced page"));
    assert!(!shows(&ui, "General page"));
}

#[tessera]
fn styled_fixture(style: TabViewStyle, probe: TestProbe<Option<State<usize>>>) {
    let page = remember(|| 0usize);
    probe.set(Some(page));
    column().children(move || {
        tab_view(page.get(), vec!["General".into(), "Advanced".into()])
            .style(style)
            .on_select(move |index| page.set(index))
            .content(|index| {
                text(if index == 0 {
                    "General page"
                } else {
                    "Advanced page"
                });
            });
    });
}

#[test]
fn tab_bar_tabs_sit_above_the_page_and_sidebar_tabs_are_list_rows() {
    for (style, role) in [
        (TabViewStyle::TabBarOnly, Role::RadioButton),
        (TabViewStyle::SidebarAdaptable, Role::ListBoxOption),
    ] {
        let probe = TestProbe::default();
        let fixture_probe = probe.clone();
        let mut ui = UiTest::new()
            .viewport(500, 300)
            .content(move || styled_fixture(style, fixture_probe.clone()));
        ui.frame();
        let page = probe.get().expect("fixture state");
        let snapshot = ui.inspect_accessibility().expect("published semantics");
        let (advanced, tab) = snapshot.find("Advanced", role).expect("tab");
        let tab = tab.bounds().expect("tab bounds");
        let (_, panel) = snapshot
            .nodes()
            .iter()
            .find(|(_, node)| node.role() == Role::TabPanel)
            .expect("tab panel");
        let panel = panel.bounds().expect("panel bounds");
        if style == TabViewStyle::TabBarOnly {
            assert!(tab.y1 <= panel.y0, "{style:?}: tabs sit above the page");
        } else {
            assert!(tab.x1 <= panel.x0, "{style:?}: tabs sit beside the page");
        }
        assert!(ui.accessibility_action(advanced, Action::Click));
        ui.frames(2);
        assert_eq!(page.get(), 1, "{style:?}");
        assert!(shows(&ui, "Advanced page"), "{style:?}");
    }
}

#[tessera]
fn floating_bar_fixture(
    style: TabViewStyle,
    breakpoint: Option<Dp>,
    probe: TestProbe<Option<State<usize>>>,
) {
    let page = remember(|| 0usize);
    probe.set(Some(page));
    tab_view(page.get(), vec!["Glass".into(), "Catalog".into()])
        .style(style)
        .compact_breakpoint_optional(breakpoint)
        .items(vec![
            TabItem::from("Glass")
                .symbol(ToolbarSymbol::Appearance)
                .badge("4"),
            TabItem::new("Catalog").symbol(ToolbarSymbol::Filter),
        ])
        .modifier(Modifier::new().fill_max_size())
        .on_select(move |index| page.set(index))
        .content(|index| {
            text(if index == 0 {
                "Glass page"
            } else {
                "Catalog page"
            });
        });
}

#[test]
fn floating_bar_and_compact_sidebar_adaptable_render_liquid_glass_bottom_capsule_tabs() {
    for (style, breakpoint) in [
        (TabViewStyle::FloatingBar, None),
        (TabViewStyle::SidebarAdaptable, None),
        (TabViewStyle::SidebarAdaptable, Some(Dp(440.0))),
    ] {
        let probe = TestProbe::default();
        let fixture_probe = probe.clone();
        let mut ui = UiTest::new().viewport(402, 874).content(move || {
            floating_bar_fixture(style, fixture_probe.clone()).breakpoint_optional(breakpoint)
        });
        ui.frame();
        let page = probe.get().expect("page state");

        let snapshot = ui.inspect_accessibility().expect("published semantics");
        assert!(
            snapshot.find("Catalog", Role::ListBoxOption).is_none(),
            "compact width must hide sidebar list options"
        );
        let (_, tab_list) = snapshot
            .nodes()
            .iter()
            .find(|(_, node)| node.role() == Role::TabList)
            .expect("floating tab list");
        let bar_bounds = tab_list.bounds().expect("bar bounds");
        assert_eq!(bar_bounds.x0, 16.0, "16dp horizontal margin");
        assert_eq!(bar_bounds.x1, 386.0, "402 - 16dp horizontal margin");
        assert_eq!(bar_bounds.y1 - bar_bounds.y0, 62.0, "62dp capsule height");
        assert_eq!(bar_bounds.y1, 862.0, "874 - 12dp bottom margin");

        let (_, panel) = snapshot
            .nodes()
            .iter()
            .find(|(_, node)| node.role() == Role::TabPanel)
            .expect("full-bleed tab panel");
        let panel_bounds = panel.bounds().expect("panel bounds");
        assert_eq!(
            (
                panel_bounds.x0,
                panel_bounds.y0,
                panel_bounds.x1,
                panel_bounds.y1
            ),
            (0.0, 0.0, 402.0, 874.0),
            "page content stays full-bleed behind the floating capsule"
        );

        let (_, glass_tab) = snapshot.find("Glass", Role::Tab).expect("glass tab");
        assert_eq!(glass_tab.is_selected(), Some(true));
        assert_eq!(glass_tab.description(), Some("4"));

        let (catalog_id, catalog_tab) = snapshot.find("Catalog", Role::Tab).expect("catalog tab");
        assert_eq!(catalog_tab.is_selected(), Some(false));
        assert!(ui.accessibility_action(catalog_id, Action::Click));
        ui.frames(2);
        assert_eq!(page.get(), 1);
        assert!(shows(&ui, "Catalog page"));
    }
}

#[tessera]
fn custom_icon_tab_fixture(
    active_probe: TestProbe<Option<tessera_ui::Color>>,
    inactive_probe: TestProbe<Option<tessera_ui::Color>>,
) {
    let active_icon = tessera_ui::RenderSlot::new(move || {
        active_probe.set(
            tessera_ui::use_context::<super::super::theme::ContentColor>()
                .map(|color| color.get().0),
        );
        crate::spacer::spacer().modifier(Modifier::new().size(Dp(18.0), Dp(18.0)));
    });
    let inactive_icon = tessera_ui::RenderSlot::new(move || {
        inactive_probe.set(
            tessera_ui::use_context::<super::super::theme::ContentColor>()
                .map(|color| color.get().0),
        );
        crate::spacer::spacer().modifier(Modifier::new().size(Dp(18.0), Dp(18.0)));
    });
    tab_view(0, vec!["Glass".into(), "Catalog".into()])
        .style(TabViewStyle::FloatingBar)
        .items(vec![
            TabItem::new("Glass").custom_icon(active_icon),
            TabItem::new("Catalog").custom_icon(inactive_icon),
        ])
        .modifier(Modifier::new().fill_max_size())
        .content(|_| {
            text("Page");
        });
}

#[test]
fn floating_bar_custom_icon_inherits_active_and_inactive_content_colors() {
    let active_probe = TestProbe::default();
    let inactive_probe = TestProbe::default();
    let mut ui = UiTest::new().viewport(402, 874).content(|| {
        custom_icon_tab_fixture(active_probe.clone(), inactive_probe.clone());
    });
    ui.frame();
    let theme = super::super::theme::CupertinoTheme::default();
    assert_eq!(active_probe.get(), Some(theme.tint_color()));
    let inactive_ink = inactive_probe.get().expect("inactive icon ContentColor");
    assert_ne!(inactive_ink, theme.tint_color());
    assert!(
        inactive_ink.a >= 0.8,
        "unselected tab icon keeps crisp contrast: {inactive_ink:?}"
    );
}

#[test]
fn floating_bar_tab_switch_animates_and_settles_with_zero_waiting_tasks() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new().viewport(402, 874).content(|| {
        floating_bar_fixture(TabViewStyle::FloatingBar, probe.clone());
    });
    ui.frame();
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
    let page = probe.get().expect("page state");
    page.set(1);
    ui.frames(2);
    assert!(
        ui.frame_clock_diagnostics().waiting_tasks > 0,
        "tab switch should drive the sliding pill animation"
    );
    ui.frames(75);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}
