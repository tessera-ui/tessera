use std::time::Duration;

use tessera_foundation::modifier::{ModifierExt as _, Padding, SemanticsArgs};
use tessera_ui::{
    Dp, FocusRequester, MOUSE_POINTER_ID, Modifier, PressKeyEventType, PxPosition,
    accesskit::{Action, Role},
    modifier::FocusModifierExt as _,
    remember, tessera,
    testing::{TestProbe, UiTest},
    winit::keyboard::NamedKey,
};

use crate::{column::column, modifier::ModifierExt as _, spacer::spacer};

use super::{ScrollEdgeEffectStyle, scroll_view};

#[tessera]
fn row_item(index: usize) {
    spacer().modifier(
        Modifier::new()
            .size(Dp(100.0), Dp(20.0))
            .semantics(SemanticsArgs {
                test_tag: Some(format!("row-{index}")),
                ..Default::default()
            }),
    );
}

#[tessera]
fn fixture() {
    column().children(|| {
        scroll_view()
            .modifier(Modifier::new().size(Dp(100.0), Dp(100.0)))
            .child(|| {
                for index in 0..10 {
                    row_item(index);
                }
            });
    });
}

fn top(ui: &mut UiTest, index: usize) -> i32 {
    ui.frame().node(&format!("row-{index}")).bounds().y.0
}

#[test]
fn precise_scrolling_stretches_past_the_ends_and_springs_back() {
    let mut ui = UiTest::new().viewport(200, 200).content(fixture);
    ui.frame();
    assert_eq!((top(&mut ui, 0), top(&mut ui, 1)), (0, 20));
    let inside = PxPosition::from_f32_xy(50.0, 50.0);
    ui.pointer_scroll(MOUSE_POINTER_ID, inside, 0.0, -30.0);
    ui.frames(2);
    assert_eq!(top(&mut ui, 0), -30);
    ui.pointer_scroll(MOUSE_POINTER_ID, inside, 0.0, -500.0);
    ui.frame();
    let stretched = top(&mut ui, 9);
    assert!(
        (-20..80).contains(&stretched),
        "content stretches past the end with resistance: {stretched}"
    );
    ui.frames(60);
    assert_eq!(
        top(&mut ui, 9),
        80,
        "the last row springs back to the bottom edge"
    );
    ui.pointer_scroll(MOUSE_POINTER_ID, inside, 0.0, 1000.0);
    ui.frame();
    assert!(top(&mut ui, 0) > 0, "content stretches past the start");
    ui.frames(60);
    assert_eq!(top(&mut ui, 0), 0);
}

#[test]
fn only_precise_scrolling_keeps_its_overscroll() {
    use super::scroll_axis;
    assert_eq!(
        scroll_axis(10.0, 0.0, -30.0, 100.0, false),
        (40.0, 0.0, 0.0)
    );
    assert_eq!(
        scroll_axis(90.0, 0.0, -30.0, 100.0, false),
        (100.0, 0.0, -20.0),
        "line scrolling passes the rest on"
    );
    assert_eq!(
        scroll_axis(90.0, 0.0, -30.0, 100.0, true),
        (100.0, 20.0, 0.0),
        "precise scrolling stretches"
    );
    assert_eq!(
        scroll_axis(100.0, 20.0, 30.0, 100.0, true),
        (90.0, 0.0, 0.0),
        "scrolling back first undoes the stretch"
    );
    assert_eq!(
        scroll_axis(0.0, 0.0, 30.0, 0.0, true),
        (0.0, 0.0, 30.0),
        "content that fits does not stretch"
    );
}

#[tessera]
fn padded_and_keyboard_fixture() {
    column().children(|| {
        scroll_view()
            .edge_effect(ScrollEdgeEffectStyle::None)
            .content_padding(Padding::new(Dp(12.0), Dp(24.0), Dp(12.0), Dp(36.0)))
            .modifier(Modifier::new().size(Dp(100.0), Dp(100.0)))
            .child(|| {
                spacer().modifier(
                    Modifier::new()
                        .size(Dp(76.0), Dp(20.0))
                        .focusable()
                        .semantics(SemanticsArgs {
                            role: Some(Role::Button),
                            label: Some("First Row".into()),
                            test_tag: Some("row-0".into()),
                            focusable: true,
                            ..Default::default()
                        }),
                );
                for index in 1..20 {
                    row_item(index);
                }
            });
    });
}

#[test]
fn pointer_drag_inertia_keyboard_paging_and_content_padding_scroll_correctly() {
    let mut ui = UiTest::new()
        .viewport(200, 200)
        .scale_factor(1.0)
        .content(padded_and_keyboard_fixture);
    let initial = ui.frame();
    let row0 = initial.node("row-0").bounds();
    assert_eq!(
        (row0.x.0, row0.y.0),
        (12, 24),
        "content_padding offsets resting content clear of floating chrome"
    );

    ui.pointer_press(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(50.0, 80.0),
        PressKeyEventType::Left,
    );
    ui.frame();
    ui.advance(Duration::from_millis(16));
    ui.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(50.0, 60.0));
    ui.frame();
    ui.advance(Duration::from_millis(16));
    ui.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(50.0, 20.0));
    let at_drag = top(&mut ui, 0);
    assert!(
        at_drag < 24,
        "dragging upward scrolls padded content under the top floating region: {at_drag}"
    );
    ui.advance(Duration::from_millis(8));
    ui.pointer_release(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(50.0, 20.0),
        PressKeyEventType::Left,
    );
    ui.frame();
    ui.advance(Duration::from_millis(250));
    ui.frames(16);
    let after_inertia = top(&mut ui, 0);
    assert!(
        after_inertia < at_drag,
        "momentum inertia continues scrolling after drag release: {after_inertia} < {at_drag}"
    );

    ui.advance(Duration::from_secs(2));
    ui.frames(10);

    let (first_id, _) = ui.accessibility_node("First Row");
    assert!(ui.accessibility_action(first_id, Action::Focus));
    ui.frames(2);

    ui.press_key(NamedKey::Home);
    ui.frames(2);
    assert_eq!(top(&mut ui, 0), 24, "Home returns to the top of content");

    ui.press_key(NamedKey::PageDown);
    ui.frames(2);
    assert_eq!(
        top(&mut ui, 0),
        24 - 90,
        "PageDown advances by 90% of viewport height"
    );

    ui.press_key(NamedKey::End);
    ui.frames(2);
    let row19_bottom = ui.frame().node("row-19").bounds().y.0 + 20;
    assert_eq!(
        row19_bottom,
        100 - 36,
        "End scrolls the last item clear of bottom content_padding"
    );

    ui.press_key(NamedKey::PageUp);
    ui.frames(2);
    assert_eq!(
        ui.frame().node("row-19").bounds().y.0 + 20,
        100 - 36 + 90,
        "PageUp scrolls upward by 90% of viewport height"
    );
}

#[tessera]
fn focus_fixture(probe: TestProbe<Option<FocusRequester>>) {
    let last = remember(FocusRequester::new).get();
    probe.set(Some(last));
    column().children(move || {
        scroll_view()
            .modifier(Modifier::new().size(Dp(100.0), Dp(100.0)))
            .child(move || {
                for index in 0..9 {
                    row_item(index);
                }
                spacer().modifier(
                    Modifier::new()
                        .size(Dp(100.0), Dp(20.0))
                        .focusable()
                        .focus_requester(last)
                        .semantics(SemanticsArgs {
                            test_tag: Some("row-9".into()),
                            ..Default::default()
                        }),
                );
            });
    });
}

fn check_focus_reveal() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(200, 200)
        .rendered(crate::TesseraComponents)
        .content(|| focus_fixture(probe.clone()));
    ui.frames(3);
    assert_eq!(top(&mut ui, 9), 180);
    let last = probe.get().expect("fixture state");
    last.request_focus();
    ui.frames(3);
    assert!(last.is_focused());
    assert_eq!(
        top(&mut ui, 9),
        80,
        "the focused row scrolls just into view"
    );
}

#[test]
#[ignore = "requires a native GPU adapter for focus reveal"]
fn focusing_content_below_the_viewport_scrolls_it_into_view() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::scroll_view::tests::focusing_content_below_the_viewport_scrolls_it_into_view",
        check_focus_reveal,
    );
}

fn check_scroller_fades() {
    let mut ui = UiTest::new()
        .viewport(200, 200)
        .rendered(crate::TesseraComponents)
        .content(fixture);
    ui.frames(2);
    let rest = ui.read_pixels();
    ui.pointer_scroll(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(50.0, 50.0),
        0.0,
        -30.0,
    );
    ui.frames(3);
    let thumb = ui.pixel(95, 50);
    assert!(
        thumb[3] > 0,
        "the scroller appears while scrolling: {thumb:?}"
    );
    ui.advance(Duration::from_millis(1500));
    ui.frames(30);
    assert_eq!(
        ui.pixel(95, 50)[3],
        rest[(50 * 200 + 95) * 4 + 3],
        "the scroller fades out"
    );
}

#[test]
#[ignore = "requires a native GPU adapter for scroller pixels"]
fn scrollers_appear_while_scrolling_and_fade_after_a_pause() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::scroll_view::tests::scrollers_appear_while_scrolling_and_fade_after_a_pause",
        check_scroller_fades,
    );
}

#[tessera]
fn dark_content() {
    column().children(|| {
        scroll_view()
            .modifier(Modifier::new().size(Dp(100.0), Dp(100.0)))
            .child(|| {
                spacer().modifier(
                    Modifier::new()
                        .size(Dp(100.0), Dp(300.0))
                        .background(tessera_ui::Color::BLACK),
                );
            });
    });
}

fn check_soft_edge() {
    let mut ui = UiTest::new()
        .viewport(200, 200)
        .rendered(crate::TesseraComponents)
        .content(dark_content);
    ui.frames(2);
    assert!(
        ui.pixel(50, 1)[0] < 10,
        "unscrolled content shows no edge effect"
    );
    ui.pointer_scroll(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(50.0, 50.0),
        0.0,
        -40.0,
    );
    ui.frames(3);
    assert!(
        ui.pixel(50, 1)[0] > 150,
        "scrolled content fades under the top edge"
    );
    assert!(ui.pixel(50, 60)[0] < 10, "the fade stays near the edge");
}

#[test]
#[ignore = "requires a native GPU adapter for edge effect pixels"]
fn scrolled_content_fades_under_the_top_edge() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::scroll_view::tests::scrolled_content_fades_under_the_top_edge",
        check_soft_edge,
    );
}

#[tessera]
fn nested_scroll_fixture() {
    column().children(|| {
        scroll_view()
            .edge_effect(ScrollEdgeEffectStyle::None)
            .modifier(Modifier::new().size(Dp(120.0), Dp(100.0)))
            .child(|| {
                scroll_view()
                    .edge_effect(ScrollEdgeEffectStyle::None)
                    .modifier(Modifier::new().width(Dp(120.0)))
                    .child(|| {
                        for index in 0..10 {
                            row_item(index);
                        }
                    });
            });
    });
}

#[test]
fn non_scrollable_inner_scroll_view_passes_drag_to_outer_scroll_view() {
    let mut ui = UiTest::new()
        .viewport(200, 200)
        .scale_factor(1.0)
        .content(nested_scroll_fixture);
    ui.frame();
    assert_eq!(top(&mut ui, 0), 0);

    ui.pointer_press(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(50.0, 80.0),
        PressKeyEventType::Left,
    );
    ui.frame();
    ui.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(50.0, 60.0));
    ui.frame();
    ui.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(50.0, 20.0));
    let scrolled = top(&mut ui, 0);
    assert!(
        scrolled < 0,
        "single-pointer drag must pass through a non-scrollable inner scroll_view: {scrolled}"
    );
    ui.pointer_release(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(50.0, 20.0),
        PressKeyEventType::Left,
    );
    ui.frame();
}

#[tessera]
fn nested_list_fixture(selected: TestProbe<Option<usize>>) {
    use crate::experiment::cupertino::list::{ListStyle, list, list_row};
    column().children(move || {
        scroll_view()
            .edge_effect(ScrollEdgeEffectStyle::None)
            .modifier(Modifier::new().size(Dp(160.0), Dp(120.0)))
            .child(move || {
                list()
                    .style(ListStyle::Plain)
                    .on_select(move |tag| selected.set(Some(tag)))
                    .modifier(Modifier::new().width(Dp(160.0)))
                    .content(|| {
                        for index in 0..10 {
                            list_row(index).content(move || {
                                row_item(index);
                            });
                        }
                    });
            });
    });
}

#[test]
fn nested_list_inside_scroll_view_scrolls_with_single_pointer_drag_without_clicking_row() {
    let selected = TestProbe::default();
    let probe = selected.clone();
    let mut ui = UiTest::new()
        .viewport(240, 240)
        .scale_factor(1.0)
        .content(move || nested_list_fixture(probe.clone()));
    ui.frame();
    let initial_top = top(&mut ui, 0);

    // Drag across a clickable row: the outer scroll_view scrolls and no row is selected.
    ui.pointer_press(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(60.0, 90.0),
        PressKeyEventType::Left,
    );
    ui.frame();
    ui.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(60.0, 70.0));
    ui.frame();
    ui.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(60.0, 30.0));
    let dragged_top = top(&mut ui, 0);
    assert!(
        dragged_top < initial_top,
        "dragging across nested list rows must scroll the outer scroll_view: {dragged_top} < {initial_top}"
    );
    ui.pointer_release(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(60.0, 30.0),
        PressKeyEventType::Left,
    );
    ui.frame();
    assert_eq!(selected.get(), None, "drag must not select a list row");

    // In-place tap still selects the row underneath the pointer.
    let tap_bounds = ui.frame().node("row-2").bounds();
    let tap_point = PxPosition::from_f32_xy(
        (tap_bounds.x.0 + tap_bounds.width.0 / 2) as f32,
        (tap_bounds.y.0 + tap_bounds.height.0 / 2) as f32,
    );
    ui.pointer_press(MOUSE_POINTER_ID, tap_point, PressKeyEventType::Left);
    ui.frame();
    ui.pointer_release(MOUSE_POINTER_ID, tap_point, PressKeyEventType::Left);
    ui.frame();
    assert_eq!(selected.get(), Some(2), "tap must still select the row");
}

#[tessera]
fn tall_scroll_fixture() {
    column().children(|| {
        scroll_view()
            .edge_effect(ScrollEdgeEffectStyle::None)
            .modifier(Modifier::new().size(Dp(100.0), Dp(100.0)))
            .child(|| {
                for index in 0..100 {
                    row_item(index);
                }
            });
    });
}

#[test]
fn touch_drag_scrolls_one_to_one_without_double_scrolling() {
    let mut ui = UiTest::new()
        .viewport(200, 200)
        .scale_factor(1.0)
        .content(tall_scroll_fixture);
    ui.frame();
    assert_eq!(top(&mut ui, 0), 0);

    ui.touch_start(1, PxPosition::from_f32_xy(50.0, 90.0));
    ui.frame();
    for step in 1..=6 {
        ui.advance(Duration::from_millis(80));
        ui.touch_move(1, PxPosition::from_f32_xy(50.0, 90.0 - (step * 10) as f32));
        ui.frame();
    }
    let after_drag = top(&mut ui, 0);
    // 60px total movement scrolls 1:1 (previously ~-112px due to double scrolling).
    assert!(
        (-62..=-58).contains(&after_drag),
        "touch drag must scroll 1:1 with pointer movement (expected ~-60), got {after_drag}"
    );
    ui.advance(Duration::from_millis(80));
    ui.touch_end(1);
    ui.frame();
}

#[test]
fn hitch_coalesced_touch_release_does_not_teleport() {
    let mut ui = UiTest::new()
        .viewport(200, 200)
        .scale_factor(1.0)
        .content(tall_scroll_fixture);
    ui.frame();

    ui.touch_start(1, PxPosition::from_f32_xy(50.0, 95.0));
    ui.frame();
    ui.advance(Duration::from_millis(50));
    // First post-hitch move plus coalesced moves dispatched within sub-millisecond burst.
    for step in 1..=6 {
        ui.touch_move(1, PxPosition::from_f32_xy(50.0, 95.0 - (step * 12) as f32));
        ui.advance(Duration::from_micros(20));
    }
    ui.touch_end(1);
    ui.frame();
    ui.advance(Duration::from_millis(16));
    ui.frame();
    let offset = -top(&mut ui, 0);
    assert!(
        offset < 150,
        "hitch-coalesced touch release must not teleport scroll offset: got {offset}"
    );
}
