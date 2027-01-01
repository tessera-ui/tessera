use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    Color, Dp, FocusRequester, KeyboardEvent, MOUSE_POINTER_ID, Modifier, PressKeyEventType,
    PxPosition, State,
    accesskit::{Action, Role, Toggled},
    remember, tessera,
    testing::{TestProbe, UiTest},
    winit::{event::ElementState, keyboard::NamedKey},
};

use crate::{column::column, modifier::ModifierExt as _};

use super::{
    super::{
        button::{button, button_scope},
        theme::{ControlSize, CupertinoIdiom, cupertino_theme},
    },
    Segment, SegmentTracking, segmented_control,
};

#[derive(Clone, Copy)]
struct Controls {
    segments: State<Vec<Segment>>,
    selected: State<Option<usize>>,
    selected_indices: State<Vec<usize>>,
    enabled: State<bool>,
    accept: State<bool>,
    width: State<Dp>,
    requests: State<Vec<usize>>,
    before: FocusRequester,
    after: FocusRequester,
    submits: State<u32>,
}

#[tessera]
fn fixture(probe: TestProbe<Option<Controls>>, tracking: SegmentTracking) {
    let segments = remember(|| {
        vec![
            Segment::new("Day"),
            Segment::new("Week"),
            Segment::new("Month"),
        ]
    });
    let selected = remember(|| Some(0usize));
    let selected_indices = remember(Vec::new);
    let enabled = remember(|| true);
    let accept = remember(|| true);
    let width = remember(|| Dp(240.0));
    let requests = remember(Vec::new);
    let before = remember(FocusRequester::new).get();
    let after = remember(FocusRequester::new).get();
    let submits = remember(|| 0);
    probe.set(Some(Controls {
        segments,
        selected,
        selected_indices,
        enabled,
        accept,
        width,
        requests,
        before,
        after,
        submits,
    }));
    button_scope().child(move |scope| {
        column()
            .modifier(Modifier::new().background(Color::WHITE))
            .children(move || {
                button("Before").focus_requester(before);
                segmented_control(segments.get())
                    .tracking(tracking)
                    .selected_optional(selected.get())
                    .selected_indices(selected_indices.get())
                    .enabled(enabled.get())
                    .accessibility_label("Period")
                    .modifier(Modifier::new().width(width.get()))
                    .on_select(move |index| {
                        requests.with_mut(|requests| requests.push(index));
                        if accept.get() {
                            if tracking == SegmentTracking::SelectAny {
                                selected_indices.with_mut(|indices| {
                                    if let Some(position) = indices.iter().position(|&i| index == i)
                                    {
                                        indices.remove(position);
                                    } else {
                                        indices.push(index);
                                    }
                                });
                            } else {
                                selected.set(Some(index));
                            }
                        }
                    });
                button("Save")
                    .scope(scope)
                    .default_action(true)
                    .focus_requester(after)
                    .on_click(move || submits.set(submits.get() + 1));
            });
    });
}

fn center(ui: &UiTest<'_>, label: &str) -> PxPosition {
    let (_, node) = ui.accessibility_node(label);
    let bounds = node.bounds().unwrap();
    PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    )
}

#[test]
fn pointer_selection_reselection_and_disabled_segments_use_caller_owned_values() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 160)
        .content(|| fixture(probe.clone(), SegmentTracking::SelectOne));
    ui.frame();
    let controls = probe.get().unwrap();
    let week = center(&ui, "Week");
    ui.click_at(week);
    ui.click_at(week);
    assert_eq!(controls.requests.get(), [1, 1]);
    assert_eq!(controls.selected.get(), Some(1));
    let month = center(&ui, "Month");
    ui.pointer_press(MOUSE_POINTER_ID, month, PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(controls.requests.get(), [1, 1]);
    ui.pointer_release(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(390.0, 150.0),
        PressKeyEventType::Left,
    );
    ui.frames(1);
    assert_eq!(controls.requests.get(), [1, 1]);
    ui.pointer_press(
        MOUSE_POINTER_ID,
        center(&ui, "Day"),
        PressKeyEventType::Left,
    );
    ui.frames(1);
    ui.pointer_move(MOUSE_POINTER_ID, month);
    ui.frames(1);
    assert_eq!(controls.selected.get(), Some(1));
    assert_eq!(controls.requests.get(), [1, 1]);
    ui.pointer_release(MOUSE_POINTER_ID, month, PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(controls.selected.get(), Some(2));
    assert_eq!(controls.requests.get(), [1, 1, 2]);
    controls.accept.set(false);
    controls.selected.set(None);
    ui.frames(1);
    ui.click_at(center(&ui, "Month"));
    assert_eq!(controls.selected.get(), None);
    assert_eq!(controls.requests.get(), [1, 1, 2, 2]);
    assert_eq!(
        ui.accessibility_node("Month").1.toggled(),
        Some(Toggled::False)
    );
    controls.segments.with_mut(|items| items[1].enabled = false);
    ui.frames(1);
    ui.click_at(center(&ui, "Week"));
    assert_eq!(controls.requests.get(), [1, 1, 2, 2]);
    let (_, week) = ui.accessibility_node("Week");
    assert!(week.is_disabled());
    assert!(!week.supports_action(Action::Click));
    controls.enabled.set(false);
    ui.frames(1);
    ui.click_at(center(&ui, "Day"));
    assert_eq!(controls.requests.get(), [1, 1, 2, 2]);
    assert!(ui.accessibility_node("Period").1.is_disabled());
    assert!(ui.accessibility_node("Day").1.is_disabled());
}

fn check_shrinking_and_replacing_segments() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 160)
        .scale_factor(1.5)
        .content(|| fixture(probe.clone(), SegmentTracking::SelectOne));
    ui.frame();
    let controls = probe.get().unwrap();
    controls.width.set(Dp(241.0));
    ui.frames(1);
    let bounds = |ui: &UiTest<'_>, name| ui.accessibility_node(name).1.bounds().unwrap();
    let day = bounds(&ui, "Day");
    let week = bounds(&ui, "Week");
    let month = bounds(&ui, "Month");
    assert_eq!(day.x1, week.x0);
    assert_eq!(week.x1, month.x0);
    assert_eq!(month.x1, bounds(&ui, "Period").x1);
    controls.segments.set(vec![Segment::new("Only")]);
    ui.frames(1);
    let label_bounds = |ui: &UiTest<'_>| {
        ui.inspect_components()
            .nodes()
            .iter()
            .find(|node| {
                node.name() == "text_node"
                    && node
                        .semantics()
                        .is_some_and(|semantics| semantics.label.as_deref() == Some("Only"))
            })
            .unwrap()
            .bounds()
            .unwrap()
    };
    let label = label_bounds(&ui);
    controls.width.set(Dp((label.width + 49.0) as f64 / 1.5));
    ui.frames(1);
    let frame = ui.frames(1);
    let group = frame.node("Period").bounds();
    let label = label_bounds(&ui);
    assert_eq!(label.x - group.x.to_f32(), 25.0);
    controls.segments.set(vec![
        Segment::new("Day"),
        Segment::new("Week"),
        Segment::new("Month"),
    ]);
    controls.width.set(Dp(0.0));
    ui.frames(1);
    assert_eq!(ui.frames(1).node("Period").bounds().width.0, 0);
    controls.width.set(Dp(240.0));
    controls.segments.with_mut(|items| {
        items[0].label = "Daytime".into();
        items.truncate(2);
    });
    controls.selected.set(Some(2));
    ui.frames(1);
    assert_eq!(
        ui.accessibility_node("Daytime").1.toggled(),
        Some(Toggled::False)
    );
    assert_eq!(
        ui.accessibility_node("Week").1.toggled(),
        Some(Toggled::False)
    );
    ui.click_at(center(&ui, "Daytime"));
    assert_eq!(controls.requests.get(), [0]);
    assert_eq!(controls.selected.get(), Some(0));
    controls.segments.set(Vec::new());
    ui.frames(1);
    assert_eq!(
        ui.accessibility_snapshot()
            .unwrap()
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::RadioButton)
            .count(),
        0
    );
}

#[test]
fn shrinking_and_replacing_segments_preserve_contiguous_bounds_and_current_actions() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::segmented_control::tests::shrinking_and_replacing_segments_preserve_contiguous_bounds_and_current_actions",
        check_shrinking_and_replacing_segments,
    );
}

fn key_up(ui: &mut UiTest<'_>, key: NamedKey) {
    ui.inject_key_event(KeyboardEvent::named(key, ElementState::Released));
    ui.frames(1);
}

#[test]
fn select_any_reports_independent_toggles_without_owning_selection() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 160)
        .content(|| fixture(probe.clone(), SegmentTracking::SelectAny));
    ui.frame();
    let controls = probe.get().unwrap();
    assert_eq!(
        ui.accessibility_node("Day").1.toggled(),
        Some(Toggled::False)
    );
    ui.click_at(center(&ui, "Day"));
    ui.click_at(center(&ui, "Week"));
    assert_eq!(
        ui.accessibility_node("Day").1.toggled(),
        Some(Toggled::True)
    );
    assert_eq!(
        ui.accessibility_node("Week").1.toggled(),
        Some(Toggled::True)
    );

    controls.accept.set(false);
    ui.click_at(center(&ui, "Week"));
    assert_eq!(controls.requests.get(), [0, 1, 1]);
    assert_eq!(
        ui.accessibility_node("Week").1.toggled(),
        Some(Toggled::True)
    );
    controls.accept.set(true);
    controls.segments.with_mut(|items| items[1].enabled = false);
    ui.frames(1);
    let (week, disabled) = ui.accessibility_node("Week");
    assert!(disabled.is_disabled());
    assert_eq!(disabled.toggled(), Some(Toggled::True));
    assert!(!disabled.supports_action(Action::Click));
    ui.click_at(center(&ui, "Week"));
    assert!(!ui.accessibility_action(week, Action::Click));
    assert_eq!(controls.requests.get(), [0, 1, 1]);

    let (day, _) = ui.accessibility_node("Day");
    assert!(ui.accessibility_action(day, Action::Focus));
    ui.frames(1);
    ui.press_key(NamedKey::ArrowRight);
    key_up(&mut ui, NamedKey::ArrowRight);
    let (month, _) = ui.accessibility_node("Month");
    assert_eq!(ui.accessibility_snapshot().unwrap().focus, month);
    assert_eq!(controls.requests.get(), [0, 1, 1]);
    ui.press_key(NamedKey::Space);
    ui.frames(1);
    assert_eq!(controls.requests.get(), [0, 1, 1]);
    key_up(&mut ui, NamedKey::Space);
    assert_eq!(
        ui.accessibility_node("Month").1.toggled(),
        Some(Toggled::True)
    );
    assert!(ui.accessibility_action(month, Action::Click));
    ui.frames(1);
    assert_eq!(controls.requests.get(), [0, 1, 1, 2, 2]);
    assert_eq!(
        ui.accessibility_node("Month").1.toggled(),
        Some(Toggled::False)
    );
}

#[test]
fn select_any_retargets_drag_and_cancels_outside_or_invalidated_presses() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 160)
        .content(|| fixture(probe.clone(), SegmentTracking::SelectAny));
    ui.frame();
    let controls = probe.get().unwrap();
    let day = center(&ui, "Day");
    let month = center(&ui, "Month");
    ui.pointer_press(MOUSE_POINTER_ID, day, PressKeyEventType::Left);
    ui.frames(1);
    ui.pointer_move(MOUSE_POINTER_ID, month);
    ui.frames(1);
    assert!(controls.requests.get().is_empty());
    ui.pointer_release(MOUSE_POINTER_ID, month, PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(controls.requests.get(), [2]);
    assert_eq!(controls.selected_indices.get(), [2]);

    ui.pointer_press(MOUSE_POINTER_ID, day, PressKeyEventType::Left);
    ui.frames(1);
    ui.pointer_release(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(390.0, 150.0),
        PressKeyEventType::Left,
    );
    ui.frames(1);
    assert_eq!(controls.requests.get(), [2]);

    ui.pointer_press(MOUSE_POINTER_ID, day, PressKeyEventType::Left);
    ui.frames(1);
    controls.segments.with_mut(|items| items[0].enabled = false);
    ui.frames(1);
    ui.pointer_release(MOUSE_POINTER_ID, month, PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(controls.requests.get(), [2]);
    ui.click_at(month);
    assert_eq!(controls.requests.get(), [2, 2]);
    assert!(controls.selected_indices.get().is_empty());
}

fn check_keyboard_and_pixels() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 160)
        .scale_factor(1.0)
        .rendered(crate::TesseraComponents)
        .content(|| fixture(probe.clone(), SegmentTracking::SelectOne));
    ui.frames(3);
    let controls = probe.get().unwrap();
    controls.segments.with_mut(|items| items[1].enabled = false);
    ui.frames(1);
    let (month_id, _) = ui.accessibility_node("Month");
    let (day_id, _) = ui.accessibility_node("Day");
    let initial = ui.read_pixels();
    ui.run(|| controls.before.request_focus());
    ui.frames(1);
    ui.press_key(NamedKey::Tab);
    ui.frames(1);
    key_up(&mut ui, NamedKey::Tab);
    assert_eq!(
        ui.accessibility_snapshot().unwrap().focus,
        ui.accessibility_node("Day").0
    );
    assert!(controls.requests.get().is_empty());
    ui.frames(15);
    assert_ne!(initial, ui.read_pixels());
    ui.press_key(NamedKey::ArrowRight);
    ui.frames(1);
    key_up(&mut ui, NamedKey::ArrowRight);
    assert_eq!(ui.accessibility_snapshot().unwrap().focus, month_id);
    assert_eq!(controls.selected.get(), Some(0));
    assert!(controls.requests.get().is_empty());
    ui.frames(15);
    assert_ne!(initial, ui.read_pixels());
    ui.press_key(NamedKey::ArrowRight);
    key_up(&mut ui, NamedKey::ArrowRight);
    assert_eq!(ui.accessibility_snapshot().unwrap().focus, day_id);
    assert!(controls.requests.get().is_empty());
    ui.press_key(NamedKey::ArrowLeft);
    ui.frames(1);
    key_up(&mut ui, NamedKey::ArrowLeft);
    assert_eq!(ui.accessibility_snapshot().unwrap().focus, month_id);
    assert_eq!(controls.selected.get(), Some(0));
    ui.run(|| controls.after.request_focus());
    ui.frames(1);
    let count = controls.requests.get().len();
    assert!(ui.accessibility_action(month_id, Action::Focus));
    ui.frames(15);
    assert_eq!(controls.requests.get().len(), count);
    assert_eq!(controls.selected.get(), Some(0));
    let focused = ui.read_pixels();
    ui.press_key(NamedKey::Space);
    ui.frames(1);
    assert_eq!(controls.requests.get().len(), count);
    assert_ne!(focused, ui.read_pixels());
    let mut repeated = KeyboardEvent::named(NamedKey::Space, ElementState::Pressed);
    repeated.repeat = true;
    ui.inject_key_event(repeated);
    ui.frames(1);
    key_up(&mut ui, NamedKey::Space);
    assert_eq!(controls.selected.get(), Some(2));
    assert_eq!(controls.requests.get().len(), count + 1);
    assert!(ui.accessibility_action(month_id, Action::Click));
    ui.frames(1);
    assert_eq!(controls.requests.get().len(), count + 2);
    ui.press_key(NamedKey::Enter);
    ui.frames(1);
    assert_eq!(controls.submits.get(), 1);
    key_up(&mut ui, NamedKey::Enter);
    assert_eq!(controls.requests.get().len(), count + 2);
    ui.press_key(NamedKey::Tab);
    ui.frames(1);
    key_up(&mut ui, NamedKey::Tab);
    assert!(ui.run(|| controls.after.is_focused()));
    assert!(ui.accessibility_action(month_id, Action::Focus));
    ui.frames(1);
    ui.press_key(NamedKey::Space);
    ui.frames(1);
    controls.segments.with_mut(|items| {
        items.pop();
    });
    ui.frames(1);
    key_up(&mut ui, NamedKey::Space);
    assert_eq!(controls.requests.get().len(), count + 2);
    assert_eq!(controls.selected.get(), Some(2));
    assert_eq!(
        ui.accessibility_snapshot()
            .unwrap()
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::RadioButton)
            .count(),
        2
    );
}

#[test]
#[ignore = "requires a native GPU adapter for keyboard dispatch and pixels"]
fn keyboard_navigation_focus_actions_and_removal_use_the_segmented_control() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::segmented_control::tests::keyboard_navigation_focus_actions_and_removal_use_the_segmented_control",
        check_keyboard_and_pixels,
    );
}

#[test]
fn momentary_segments_activate_repeatedly_without_a_selection_or_focus_action() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 160)
        .content(|| fixture(probe.clone(), SegmentTracking::Momentary));
    ui.frames(1);
    let controls = probe.get().unwrap();
    assert_eq!(ui.accessibility_node("Period").1.role(), Role::Group);
    let (day, node) = ui.accessibility_node("Day");
    assert_eq!(node.role(), Role::Button);
    assert_eq!(node.toggled(), None);
    assert!(ui.accessibility_action(day, Action::Focus));
    ui.frames(1);
    ui.press_key(NamedKey::ArrowRight);
    key_up(&mut ui, NamedKey::ArrowRight);
    assert_eq!(
        ui.accessibility_snapshot().unwrap().focus,
        ui.accessibility_node("Week").0
    );
    assert!(controls.requests.get().is_empty());

    let month = center(&ui, "Month");
    ui.click_at(month);
    ui.click_at(month);
    assert_eq!(controls.requests.get(), [2, 2]);
    assert_eq!(ui.accessibility_node("Month").1.toggled(), None);

    let day = center(&ui, "Day");
    let week = center(&ui, "Week");
    ui.pointer_press(MOUSE_POINTER_ID, day, PressKeyEventType::Left);
    ui.frames(1);
    ui.pointer_move(MOUSE_POINTER_ID, week);
    ui.frames(1);
    ui.pointer_release(MOUSE_POINTER_ID, week, PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(controls.requests.get(), [2, 2]);

    let month_id = ui.accessibility_node("Month").0;
    assert!(ui.accessibility_action(month_id, Action::Focus));
    ui.frames(1);
    ui.press_key(NamedKey::Space);
    ui.frames(1);
    assert_eq!(controls.requests.get(), [2, 2]);
    key_up(&mut ui, NamedKey::Space);
    assert_eq!(controls.requests.get(), [2, 2, 2]);
    ui.press_key(NamedKey::Enter);
    key_up(&mut ui, NamedKey::Enter);
    assert_eq!(controls.requests.get(), [2, 2, 2]);

    ui.pointer_press(MOUSE_POINTER_ID, month, PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(controls.requests.get(), [2, 2, 2]);
    controls.segments.with_mut(|items| items[2].enabled = false);
    ui.frames(1);
    ui.pointer_release(MOUSE_POINTER_ID, month, PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(controls.requests.get(), [2, 2, 2]);
    let (_, disabled) = ui.accessibility_node("Month");
    assert!(disabled.is_disabled());
    assert!(!disabled.supports_action(Action::Click));
}

fn check_momentary_exterior_focus() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(640, 256)
        .scale_factor(2.0)
        .rendered(crate::TesseraComponents)
        .content(|| fixture(probe.clone(), SegmentTracking::Momentary));
    ui.frames(3);
    let (day, node) = ui.accessibility_node("Day");
    let bounds = node.bounds().unwrap();
    let x = ((bounds.x0 + bounds.x1) * 0.5) as usize;
    let y = bounds.y0 as usize;
    let offset = (640 * (y - 5) + x) * 4;
    let idle = ui.read_pixels();
    assert!(ui.accessibility_action(day, Action::Focus));
    ui.frames(15);
    let focused = ui.read_pixels();
    assert_ne!(&focused[offset..offset + 4], &idle[offset..offset + 4]);
    assert_eq!(ui.accessibility_node("Day").1.bounds(), Some(bounds));

    ui.press_key(NamedKey::ArrowRight);
    key_up(&mut ui, NamedKey::ArrowRight);
    assert_eq!(
        ui.accessibility_snapshot().unwrap().focus,
        ui.accessibility_node("Week").0
    );
    assert_eq!(
        &ui.read_pixels()[offset..offset + 4],
        &idle[offset..offset + 4]
    );
    assert!(probe.get().unwrap().requests.get().is_empty());
}

#[test]
#[ignore = "requires a native GPU adapter for focus ring pixels"]
fn momentary_focus_draws_outside_hit_bounds_and_erases_on_traversal() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::segmented_control::tests::momentary_focus_draws_outside_hit_bounds_and_erases_on_traversal",
        check_momentary_exterior_focus,
    );
}

fn check_momentary_press_dividers() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 160)
        .scale_factor(1.0)
        .rendered(crate::TesseraComponents)
        .content(|| fixture(probe.clone(), SegmentTracking::Momentary));
    ui.frames(3);
    let seams = ["Week", "Month"].map(|label| {
        let bounds = ui.accessibility_node(label).1.bounds().unwrap();
        ((bounds.y0 as usize + 7) * 400 + bounds.x0 as usize) * 4
    });
    let read = |ui: &UiTest<'_>| {
        let pixels = ui.read_pixels();
        seams.map(|i| pixels[i])
    };
    let rest = read(&ui);
    let day = center(&ui, "Day");
    let month = center(&ui, "Month");
    ui.pointer_press(MOUSE_POINTER_ID, day, PressKeyEventType::Left);
    ui.frames(2);
    assert!(read(&ui)[0] > rest[0]);
    assert_eq!(read(&ui)[1], rest[1]);
    ui.pointer_move(MOUSE_POINTER_ID, month);
    ui.frames(2);
    assert_eq!(read(&ui), rest);
    ui.pointer_release(MOUSE_POINTER_ID, month, PressKeyEventType::Left);
    ui.frames(2);

    let week = center(&ui, "Week");
    ui.pointer_press(MOUSE_POINTER_ID, week, PressKeyEventType::Left);
    ui.frames(2);
    assert!(
        read(&ui)
            .into_iter()
            .zip(rest)
            .all(|(held, rest)| held > rest)
    );
    ui.pointer_release(MOUSE_POINTER_ID, week, PressKeyEventType::Left);
    ui.frames(2);
    assert_eq!(read(&ui), rest);
    assert_eq!(probe.get().unwrap().requests.get(), [1]);
}

#[test]
#[ignore = "requires a native GPU adapter for divider pixels"]
fn momentary_press_hides_only_the_adjacent_dividers() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::segmented_control::tests::momentary_press_hides_only_the_adjacent_dividers",
        check_momentary_press_dividers,
    );
}

#[tessera]
fn touch_tabs_fixture(probe: TestProbe<Option<State<usize>>>) {
    let current = remember(|| 0usize);
    probe.set(Some(current));
    cupertino_theme()
        .idiom(CupertinoIdiom::Touch)
        .child(move || {
            column().children(move || {
                segmented_control(vec![
                    Segment::new("Light"),
                    Segment::new("Dark"),
                    Segment::new("Automatic"),
                ])
                .selected(current.get())
                .tab_semantics(true)
                .accessibility_label("Appearance")
                .modifier(Modifier::new().width(Dp(300.0)))
                .on_select(move |index| current.set(index));
            });
        });
}

#[tessera]
fn large_segmented_fixture() {
    column().children(|| {
        segmented_control(vec![Segment::new("One"), Segment::new("Two")])
            .selected(0)
            .control_size(ControlSize::Large)
            .accessibility_label("Scale");
    });
}

#[test]
fn tab_semantics_and_touch_capsule_scrub_across_segments() {
    let selected = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 120)
        .scale_factor(1.0)
        .content(|| touch_tabs_fixture(selected.clone()));
    ui.frame();
    let current = selected.get().expect("selected state");
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, list) = snapshot
        .find("Appearance", Role::TabList)
        .expect("tab list container");
    let list_bounds = list.bounds().expect("tab list bounds");
    assert_eq!(list_bounds.y1 - list_bounds.y0, 32.0, "32dp touch capsule");

    let (_, light) = snapshot.find("Light", Role::Tab).expect("first tab");
    let (_, dark) = snapshot.find("Dark", Role::Tab).expect("second tab");
    assert_eq!(light.is_selected(), Some(true));
    assert_eq!(light.toggled(), None);
    assert_eq!(dark.is_selected(), Some(false));
    assert_eq!(dark.toggled(), None);

    // Touch horizontal scrub past touch slop across segments commits the final segment on release.
    let start = center(&ui, "Light");
    let mid = center(&ui, "Dark");
    let end = center(&ui, "Automatic");
    ui.touch_start(1, start);
    ui.frames(1);
    ui.touch_move(1, mid);
    ui.frames(1);
    ui.touch_move(1, end);
    ui.frames(1);
    ui.touch_end(1);
    ui.frames(1);
    assert_eq!(current.get(), 2);

    // Desktop Large control_size also adopts the 32dp capsule track height.
    let mut large_ui = UiTest::new()
        .viewport(300, 80)
        .scale_factor(1.0)
        .content(|| large_segmented_fixture());
    large_ui.frame();
    let scale_bounds = large_ui
        .accessibility_node("Scale")
        .1
        .bounds()
        .expect("large bounds");
    assert_eq!(scale_bounds.y1 - scale_bounds.y0, 32.0);
}

#[test]
fn touch_capsule_pill_slides_with_overshoot_flight_lift_and_stretch() {
    use crate::animation::{Motion as _, test_instant};

    use super::{CapsulePillMotion, CapsulePillTarget};

    let ms = |value: u64| test_instant(value * 1_000_000);
    let mut motion = CapsulePillMotion::new(Some(0.0));
    assert!(motion.is_settled_at(&CapsulePillTarget {
        position: Some(0.0),
        scrubbing: false,
    }));
    assert_eq!(motion.position(), 0.0);
    assert_eq!(motion.presence(), 1.0);

    motion.retarget(
        CapsulePillTarget {
            position: Some(2.0),
            scrubbing: false,
        },
        ms(0),
    );
    let mut peak_pos = 0.0f32;
    let mut peak_flight_lift = 0.0f32;
    let mut peak_stretch = 0.0f32;
    let mut mid = 0.0f32;
    let mut t = 0u64;
    let mut running = true;
    while running && t < 2000 {
        t += 16;
        running = motion.advance(ms(t));
        if t == 80 {
            mid = motion.position();
        }
        peak_pos = peak_pos.max(motion.position());
        peak_flight_lift = peak_flight_lift.max(motion.flight_lift());
        peak_stretch = peak_stretch.max(motion.stretch());
    }
    assert!(
        mid > 0.2 && mid < 1.9,
        "capsule pill should slide through intermediate positions: {mid}"
    );
    assert!(
        peak_pos > 2.02,
        "underdamped capsule pill should overshoot target: {peak_pos}"
    );
    assert!(
        peak_flight_lift > 0.2,
        "fast capsule slide should lift lens during flight: {peak_flight_lift}"
    );
    assert!(
        peak_stretch > 0.05,
        "fast capsule slide should drive jelly stretch: {peak_stretch}"
    );
    assert!(!running, "capsule pill must settle");
    assert!((motion.position() - 2.0).abs() < 1e-3);
    assert_eq!(motion.flight_lift(), 0.0);
    assert_eq!(motion.stretch(), 0.0);

    // Selecting from None snaps position and fades presence in.
    let mut empty = CapsulePillMotion::new(None);
    assert!(empty.is_settled_at(&CapsulePillTarget {
        position: None,
        scrubbing: false,
    }));
    empty.retarget(
        CapsulePillTarget {
            position: Some(1.0),
            scrubbing: false,
        },
        ms(0),
    );
    assert_eq!(empty.position(), 1.0);
    empty.advance(ms(60));
    assert!(empty.presence() > 0.1 && empty.presence() < 1.0);

    // UI-level settlement check after switching segment.
    let selected = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 120)
        .scale_factor(1.0)
        .content(|| touch_tabs_fixture(selected.clone()));
    ui.frame();
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
    let current = selected.get().expect("selected state");
    current.set(2);
    ui.frames(2);
    assert!(ui.frame_clock_diagnostics().waiting_tasks > 0);
    ui.frames(75);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[test]
fn touch_capsule_drag_moves_lens_before_release_and_settles_idle() {
    let selected = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 120)
        .scale_factor(1.0)
        .content(|| touch_tabs_fixture(selected.clone()));
    ui.frame();
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
    let current = selected.get().expect("selected state");
    let start = center(&ui, "Light");
    let mid = center(&ui, "Dark");
    ui.touch_start(7, start);
    ui.frames(2);
    assert!(
        ui.frame_clock_diagnostics().waiting_tasks > 0,
        "holding capsule segment lifts the refractive lens"
    );
    ui.touch_move(7, mid);
    ui.frames(2);
    assert_eq!(
        current.get(),
        0,
        "SelectOne commits on release while the lens tracks the drag live"
    );
    assert!(ui.frame_clock_diagnostics().waiting_tasks > 0);
    ui.touch_end(7);
    ui.frames(75);
    assert_eq!(current.get(), 1);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

fn check_touch_capsule_liquid_lens() {
    let selected = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 120)
        .scale_factor(1.0)
        .rendered(crate::TesseraComponents)
        .content(|| touch_tabs_fixture(selected.clone()));
    ui.frames(3);
    let rest = ui.read_pixels();
    let list_bounds = ui
        .inspect_accessibility()
        .unwrap()
        .find("Appearance", Role::TabList)
        .unwrap()
        .1
        .bounds()
        .unwrap();
    let light = center(&ui, "Light");
    ui.touch_start(9, light);
    ui.frames(12);
    let held = ui.read_pixels();
    assert_ne!(
        held, rest,
        "holding a touch capsule segment renders the lifted Liquid Glass lens"
    );
    // Check a strip immediately above the track where the protruding lens extends.
    let probe_y = (list_bounds.y0 - 2.0).max(0.0) as usize;
    let probe_x0 = list_bounds.x0.max(0.0) as usize;
    let probe_x1 = list_bounds.x1.min(399.0) as usize;
    let row_start = (probe_y * 400 + probe_x0) * 4;
    let row_end = (probe_y * 400 + probe_x1) * 4;
    assert_ne!(
        &held[row_start..row_end],
        &rest[row_start..row_end],
        "the held capsule lens should protrude above the 32dp track"
    );
    ui.touch_end(9);
    ui.frames(75);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[test]
#[ignore = "requires a native GPU adapter for touch capsule Liquid Lens pixels"]
fn touch_capsule_hold_renders_protruding_liquid_lens() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::segmented_control::tests::touch_capsule_hold_renders_protruding_liquid_lens",
        check_touch_capsule_liquid_lens,
    );
}

#[tessera]
fn five_segment_narrow_fixture(selected_probe: TestProbe<Option<State<usize>>>) {
    let selected = remember(|| 2usize);
    selected_probe.set(Some(selected));
    cupertino_theme()
        .idiom(CupertinoIdiom::Touch)
        .child(move || {
            segmented_control(vec![
                Segment::new("Mini"),
                Segment::new("Small"),
                Segment::new("Regular"),
                Segment::new("Large"),
                Segment::new("XL"),
            ])
            .selected(selected.get())
            .accessibility_label("Control Size")
            .modifier(Modifier::new().width(Dp(352.0)))
            .on_select(move |idx| selected.set(idx));
        });
}

#[test]
fn narrow_five_segment_touch_control_shrinks_padding_and_handles_cancel() {
    let selected_probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(428, 120)
        .scale_factor(1.0)
        .content(|| five_segment_narrow_fixture(selected_probe.clone()));
    ui.frame();
    let selected = selected_probe.get().expect("selected state");
    for (idx, label) in ["Mini", "Small", "Regular", "Large", "XL"]
        .iter()
        .enumerate()
    {
        ui.click_at(center(&ui, label));
        ui.frames(2);
        assert_eq!(selected.get(), idx, "segment {label} should be selectable");
    }
    let mini = center(&ui, "Mini");
    ui.touch_start(11, mini);
    ui.frames(2);
    ui.touch_cancel(11);
    ui.frames(90);
    assert_eq!(selected.get(), 4, "cancelled press must not change segment");
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[test]
fn capsule_segmented_control_fast_scrub_survives_vertical_drift_and_arc() {
    let selected_probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 200)
        .scale_factor(1.0)
        .content(|| touch_tabs_fixture(selected_probe.clone()));
    ui.frame();
    let selected = selected_probe.get().expect("selected state");
    let light = center(&ui, "Light");
    let dark = center(&ui, "Dark");
    let auto = center(&ui, "Automatic");

    // Lock horizontally first, then drift 60dp above the 32dp track before releasing on Automatic.
    ui.touch_start(15, light);
    ui.frames(1);
    ui.touch_move(15, PxPosition::from_f32_xy(dark.x, light.y));
    ui.frames(1);
    ui.touch_move(15, PxPosition::from_f32_xy(dark.x + 2.0, light.y - 60.0));
    ui.frames(1);
    ui.touch_move(15, PxPosition::from_f32_xy(auto.x, light.y - 60.0));
    ui.frames(1);
    ui.touch_end(15);
    ui.frames(60);
    assert_eq!(
        selected.get(),
        2,
        "locked horizontal scrub must survive vertical drift above the track and commit Automatic"
    );

    // Pure initial vertical drag must yield instead of selecting a segment.
    ui.touch_start(16, light);
    ui.frames(1);
    ui.touch_move(16, PxPosition::from_f32_xy(light.x, light.y - 40.0));
    ui.frames(1);
    ui.touch_end(16);
    ui.frames(20);
    assert_eq!(
        selected.get(),
        2,
        "initial vertical drag should yield without changing the selected segment"
    );
}
