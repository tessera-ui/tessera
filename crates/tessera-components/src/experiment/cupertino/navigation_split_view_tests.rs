use std::time::Duration;

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Dp, Modifier, State,
    accesskit::{Action, Role},
    remember, tessera,
    testing::{TestProbe, UiTest},
};

use crate::spacer::spacer;

use super::{
    super::text::text, NavigationSplitViewStyle, NavigationSplitViewVisibility,
    navigation_split_view,
};

#[tessera]
fn filler(tag: String) {
    spacer().modifier(Modifier::new().fill_max_size().semantics(SemanticsArgs {
        test_tag: Some(tag),
        ..Default::default()
    }));
}

fn detail_bounds(visibility: NavigationSplitViewVisibility) -> (i32, i32) {
    let mut ui = UiTest::new().viewport(800, 400).content(move || {
        navigation_split_view()
            .column_visibility(visibility)
            .sidebar(|| filler("sidebar".into()))
            .content(|| filler("content".into()))
            .detail(|| filler("detail".into()));
    });
    let bounds = ui.frame().node("detail").bounds();
    (bounds.x.0, bounds.width.0)
}

#[test]
fn column_visibility_shows_or_collapses_the_leading_columns() {
    let mut ui = UiTest::new().viewport(800, 400).content(|| {
        navigation_split_view()
            .sidebar(|| filler("sidebar".into()))
            .detail(|| filler("detail".into()));
    });
    let frame = ui.frame();
    let sidebar_bounds = frame.node("sidebar").bounds();
    assert_eq!(
        (
            sidebar_bounds.x.0,
            sidebar_bounds.y.0,
            sidebar_bounds.width.0,
            sidebar_bounds.height.0
        ),
        (0, 0, 220, 400),
        "full-bleed sidebar spans the full column without outer floating margins"
    );

    assert_eq!(
        detail_bounds(NavigationSplitViewVisibility::All),
        (482, 318)
    );
    assert_eq!(
        detail_bounds(NavigationSplitViewVisibility::DoubleColumn),
        (261, 539)
    );
    assert_eq!(
        detail_bounds(NavigationSplitViewVisibility::DetailOnly),
        (0, 800)
    );
}

fn detail_start(style: NavigationSplitViewStyle) -> i32 {
    let mut ui = UiTest::new().viewport(600, 400).content(move || {
        navigation_split_view()
            .style(style)
            .sidebar(|| filler("sidebar".into()))
            .detail(|| filler("detail".into()));
    });
    ui.frame().node("detail").bounds().x.0
}

#[test]
fn prominent_detail_limits_the_sidebar_to_a_third_of_the_width() {
    assert_eq!(detail_start(NavigationSplitViewStyle::Balanced), 221);
    assert_eq!(detail_start(NavigationSplitViewStyle::ProminentDetail), 201);
}

#[tessera]
fn interactive_sidebar_fixture(probe: TestProbe<Option<State<NavigationSplitViewVisibility>>>) {
    let visibility = remember(|| NavigationSplitViewVisibility::All);
    probe.set(Some(visibility));
    navigation_split_view()
        .sidebar_title("Tessera Cupertino")
        .sidebar_leading(|| {
            text("App").modifier(Modifier::new().semantics(SemanticsArgs {
                test_tag: Some("sidebar-leading".into()),
                ..Default::default()
            }));
        })
        .sidebar_width(Dp(220.0))
        .column_visibility(visibility.get())
        .on_column_visibility_change(move |next| visibility.set(next))
        .sidebar(|| filler("sidebar".into()))
        .detail(|| filler("detail".into()));
}

#[test]
fn sidebar_header_toggles_visibility_and_animates_collapse_and_expand() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(640, 400)
        .content(|| interactive_sidebar_fixture(probe.clone()));
    let initial = ui.frame();
    let visibility = probe.get().expect("visibility state");
    assert_eq!(initial.node("detail").bounds().x.0, 221);
    assert!(initial.node("sidebar-leading").bounds().width.0 > 0);

    let snapshot = ui.inspect_accessibility().expect("published semantics");
    assert!(snapshot.find("Tessera Cupertino", Role::Heading).is_some());
    let (hide_id, _) = snapshot
        .find("Hide Sidebar", Role::Button)
        .expect("hide button");
    assert!(ui.accessibility_action(hide_id, Action::Click));
    ui.frames(2);
    assert_eq!(visibility.get(), NavigationSplitViewVisibility::DetailOnly);

    ui.advance(Duration::from_millis(90));
    let mid_collapse = ui.frame().node("detail").bounds().x.0;
    assert!(
        mid_collapse > 0 && mid_collapse < 221,
        "sidebar collapse animates smoothly through intermediate positions: {mid_collapse}"
    );

    ui.advance(Duration::from_millis(250));
    let collapsed = ui.frames(2);
    assert_eq!(collapsed.node("detail").bounds().x.0, 0);
    assert_eq!(collapsed.node("detail").bounds().width.0, 640);

    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (show_id, _) = snapshot
        .find("Show Sidebar", Role::Button)
        .expect("show button");
    assert!(ui.accessibility_action(show_id, Action::Click));
    ui.frames(2);
    assert_eq!(visibility.get(), NavigationSplitViewVisibility::All);

    ui.advance(Duration::from_millis(90));
    let mid_expand = ui.frame().node("detail").bounds().x.0;
    assert!(
        mid_expand > 0 && mid_expand < 221,
        "sidebar expand animates smoothly through intermediate positions: {mid_expand}"
    );

    ui.advance(Duration::from_millis(250));
    assert_eq!(ui.frames(2).node("detail").bounds().x.0, 221);
}
