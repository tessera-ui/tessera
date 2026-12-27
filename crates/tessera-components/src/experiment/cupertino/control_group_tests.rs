use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Color, Dp, MOUSE_POINTER_ID, Modifier, PressKeyEventType, PxPosition, State,
    accesskit::{Action, Role},
    remember, tessera,
    testing::{TestProbe, UiTest},
};

use crate::{alignment::Alignment, boxed::boxed, column::column, modifier::ModifierExt as _};

use super::{
    super::{
        button::button,
        theme::{ControlSize, CupertinoIdiom, cupertino_theme},
    },
    ControlGroupStyle, control_group,
};

#[tessera]
fn fixture(style: ControlGroupStyle, probe: TestProbe<Option<State<Vec<&'static str>>>>) {
    let pressed = remember(Vec::new);
    probe.set(Some(pressed));
    boxed().alignment(Alignment::TopStart).children(move || {
        control_group()
            .label("Navigation")
            .style(style)
            .content(move || {
                button("Back").on_click(move || pressed.with_mut(|p| p.push("Back")));
                button("Forward").on_click(move || pressed.with_mut(|p| p.push("Forward")));
            });
    });
}

#[test]
fn joined_groups_publish_a_named_group_of_independent_buttons() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 200)
        .content(|| fixture(ControlGroupStyle::Automatic, probe.clone()));
    ui.frame();
    let pressed = probe.get().expect("fixture state");
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, group) = snapshot
        .find("Navigation", Role::Group)
        .expect("named group");
    let group = group.bounds().expect("group bounds");
    let (back, back_node) = snapshot.find("Back", Role::Button).expect("back");
    let (_, forward_node) = snapshot.find("Forward", Role::Button).expect("forward");
    let (back_bounds, forward_bounds) = (
        back_node.bounds().expect("back bounds"),
        forward_node.bounds().expect("forward bounds"),
    );
    assert_eq!(back_bounds.x1, forward_bounds.x0, "the buttons are joined");
    assert_eq!((group.x0, group.x1), (back_bounds.x0, forward_bounds.x1));
    assert!(ui.accessibility_action(back, Action::Click));
    assert_eq!(pressed.get(), ["Back"]);
}

#[test]
fn menu_groups_show_their_buttons_as_menu_items() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 200)
        .content(|| fixture(ControlGroupStyle::Menu, probe.clone()));
    ui.frame();
    let pressed = probe.get().expect("fixture state");
    let (button, node) = ui.accessibility_node("Navigation");
    assert_eq!(node.role(), Role::Button);
    assert!(ui.accessibility_action(button, Action::Click));
    ui.frames(3);
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (forward, _) = snapshot
        .find("Forward", Role::MenuItem)
        .expect("button shown as a menu item");
    assert!(ui.accessibility_action(forward, Action::Click));
    ui.frames(2);
    assert_eq!(pressed.get(), ["Forward"]);
}

fn tagged(tag: &str) -> Modifier {
    Modifier::new().semantics(SemanticsArgs {
        test_tag: Some(tag.into()),
        ..Default::default()
    })
}

#[tessera]
fn capsule_and_disabled_fixture(clicks: TestProbe<Option<State<u32>>>) {
    let count = remember(|| 0u32);
    clicks.set(Some(count));
    column().children(move || {
        cupertino_theme().idiom(CupertinoIdiom::Desktop).child(|| {
            column().children(|| {
                control_group()
                    .label("Regular Desktop")
                    .modifier(tagged("desktop_regular"))
                    .content(|| {
                        button("A");
                        button("B");
                    });
                control_group()
                    .label("Large Desktop")
                    .control_size(ControlSize::Large)
                    .modifier(tagged("desktop_large"))
                    .content(|| {
                        button("A");
                        button("B");
                    });
            });
        });
        cupertino_theme()
            .idiom(CupertinoIdiom::Touch)
            .child(move || {
                column().children(move || {
                    control_group()
                        .accessibility_label("Touch History")
                        .accessibility_description("Back and forward")
                        .enabled(false)
                        .modifier(tagged("touch_regular"))
                        .content(move || {
                            button("Prev").on_click(move || count.set(count.get() + 1));
                            button("Next").on_click(move || count.set(count.get() + 1));
                        });
                });
            });
    });
}

#[test]
fn touch_and_large_control_groups_use_capsule_heights_and_propagate_disabled_state() {
    let clicks = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 200)
        .content(|| capsule_and_disabled_fixture(clicks.clone()));
    let frame = ui.frame();
    assert_eq!(frame.node("desktop_regular").bounds().height.0, 24);
    assert_eq!(frame.node("desktop_large").bounds().height.0, 28);
    assert_eq!(frame.node("touch_regular").bounds().height.0, 32);

    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, group_node) = snapshot
        .find("Touch History", Role::Group)
        .expect("touch group");
    assert_eq!(group_node.description(), Some("Back and forward"));
    assert!(group_node.is_disabled());
    let (prev_id, prev_node) = snapshot.find("Prev", Role::Button).expect("prev button");
    assert!(prev_node.is_disabled());
    assert!(!ui.accessibility_action(prev_id, Action::Click));
    assert_eq!(clicks.get().unwrap().get(), 0);
}

fn check_group_clip_and_dividers() {
    let mut ui = UiTest::new()
        .viewport(300, 100)
        .scale_factor(1.0)
        .rendered(crate::TesseraComponents)
        .content(|| {
            boxed()
                .alignment(Alignment::TopStart)
                .modifier(Modifier::new().fill_max_size().background(Color::WHITE))
                .children(|| {
                    control_group()
                        .label("History")
                        .control_size(ControlSize::Large)
                        .content(|| {
                            button("One").modifier(tagged("one"));
                            button("Two").modifier(tagged("two"));
                            button("Three").modifier(tagged("three"));
                        });
                });
        });
    let frame = ui.frames(2);
    let one = frame.node("one").bounds();
    let two = frame.node("two").bounds();
    let boundary_first = one.width.0 as u32;
    let boundary_second = (one.width.0 + two.width.0) as u32;

    let divider_at_rest = ui.pixel(boundary_first, 14);
    let second_divider_at_rest = ui.pixel(boundary_second, 14);
    assert!(
        divider_at_rest[0] < 200,
        "desktop control group draws a trailing divider at rest: {divider_at_rest:?}"
    );
    assert!(
        second_divider_at_rest[0] < 200,
        "second divider is drawn at rest: {second_divider_at_rest:?}"
    );

    ui.pointer_press(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(10.0, 14.0),
        PressKeyEventType::Left,
    );
    ui.frames(2);
    assert_eq!(
        ui.pixel(0, 0),
        [255, 255, 255, 255],
        "pressed leading button is clipped to the capsule corner"
    );
    let divider_pressed = ui.pixel(boundary_first, 14);
    let second_divider_while_first_pressed = ui.pixel(boundary_second, 14);
    assert!(
        divider_pressed[0] > divider_at_rest[0] + 15,
        "divider adjacent to pressed button hides: {divider_at_rest:?} -> {divider_pressed:?}"
    );
    assert_eq!(
        second_divider_while_first_pressed, second_divider_at_rest,
        "non-adjacent divider remains visible"
    );
}

#[test]
#[ignore = "requires a native GPU adapter for control group pixels"]
fn pressed_edge_buttons_clip_to_group_corners_and_hide_adjacent_dividers() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::control_group::tests::pressed_edge_buttons_clip_to_group_corners_and_hide_adjacent_dividers",
        check_group_clip_and_dividers,
    );
}

#[test]
fn fixed_width_control_group_distributes_width_evenly_across_children() {
    let mut ui = UiTest::new()
        .viewport(320, 100)
        .scale_factor(1.0)
        .content(|| {
            boxed().alignment(Alignment::TopStart).children(|| {
                control_group()
                    .label("Navigation")
                    .modifier(Modifier::new().width(Dp(240.0)))
                    .content(|| {
                        button("A").modifier(tagged("a"));
                        button("B").modifier(tagged("b"));
                        button("C").modifier(tagged("c"));
                    });
            });
        });
    let frame = ui.frame();
    let a = frame.node("a").bounds();
    let b = frame.node("b").bounds();
    let c = frame.node("c").bounds();
    assert_eq!((a.width.0, b.width.0, c.width.0), (80, 80, 80));
    assert_eq!(a.x.0 + a.width.0, b.x.0);
    assert_eq!(b.x.0 + b.width.0, c.x.0);
}
