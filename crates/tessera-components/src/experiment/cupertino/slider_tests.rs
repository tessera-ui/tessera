use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    CursorEventContent, Dp, FocusRequester, GestureState, KeyboardEvent, MOUSE_POINTER_ID,
    Modifier, PointerChange, PressKeyEventType, PxPosition, State,
    accesskit::{Action, Role},
    modifier::ModifierCapabilityExt as _,
    remember, scaled_box, tessera,
    testing::{TestProbe, UiTest},
    time::Instant,
    winit::{event::ElementState, keyboard::NamedKey},
};

use crate::column::column;

use super::{
    super::{
        text::text,
        theme::{CupertinoIdiom, LiquidGlassPreference, cupertino_theme},
    },
    slider,
};

#[derive(Clone, Copy)]
struct Controls {
    value: State<f64>,
    enabled: State<bool>,
    accept: State<bool>,
    visible: State<bool>,
    width: State<Dp>,
    requests: State<Vec<f64>>,
    focus: FocusRequester,
}

#[tessera]
fn fixture(probe: TestProbe<Option<Controls>>) {
    let value = remember(|| 0.5);
    let enabled = remember(|| true);
    let accept = remember(|| true);
    let visible = remember(|| true);
    let width = remember(|| Dp(240.0));
    let requests = remember(Vec::new);
    let focus = remember(FocusRequester::new).get();
    probe.set(Some(Controls {
        value,
        enabled,
        accept,
        visible,
        width,
        requests,
        focus,
    }));
    column().children(move || {
        if visible.get() {
            slider(value.get())
                .enabled(enabled.get())
                .focus_requester(focus)
                .accessibility_label("Volume")
                .modifier(Modifier::new().width(width.get()).height(Dp(24.0)))
                .on_value_change(move |next| {
                    requests.with_mut(|requests| requests.push(next));
                    if accept.get() {
                        value.set(next);
                    }
                });
        }
    });
}

fn point(x: f32) -> PxPosition {
    PxPosition::from_f32_xy(x, 12.0)
}

#[test]
fn dragging_preserves_grab_offset_and_rejected_values_remain_controlled() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 100)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().unwrap();
    ui.pointer_press(MOUSE_POINTER_ID, point(124.0), PressKeyEventType::Left);
    ui.frames(1);
    assert!(controls.requests.get().is_empty());
    ui.pointer_move(MOUSE_POINTER_ID, point(179.0));
    ui.frames(1);
    assert_eq!(controls.value.get(), 0.75);
    ui.pointer_release(MOUSE_POINTER_ID, point(179.0), PressKeyEventType::Left);
    ui.frames(1);
    controls.accept.set(false);
    ui.frames(1);
    ui.click_at(point(10.0));
    assert_eq!(controls.value.get(), 0.75);
    assert_eq!(*controls.requests.get().last().unwrap(), 0.0);
    controls.value.set(0.25);
    ui.frames(1);
    assert_eq!(
        ui.accessibility_node("Volume").1.numeric_value(),
        Some(0.25)
    );
    ui.click_at(point(230.0));
    assert_eq!(controls.value.get(), 0.25);
    assert_eq!(*controls.requests.get().last().unwrap(), 1.0);
}

#[tessera]
fn scaled_fixture(probe: TestProbe<Option<Controls>>) {
    scaled_box(1.25).child(move || fixture(probe.clone()));
}

fn check_transformed_drag() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(600, 120)
        .scale_factor(1.5)
        .content(|| scaled_fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().unwrap();
    let (_, node) = ui.accessibility_node("Volume");
    let bounds = node.bounds().unwrap();
    assert_eq!(bounds.x1 - bounds.x0, 450.0);
    let point = |fraction: f64| {
        PxPosition::from_f32_xy(
            (bounds.x0 + 18.75 + 412.5 * fraction) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        )
    };
    ui.pointer_press(41, point(0.5), PressKeyEventType::Left);
    ui.frames(1);
    ui.pointer_press(42, point(0.0), PressKeyEventType::Left);
    ui.pointer_move(42, point(1.0));
    ui.pointer_release(42, point(1.0), PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(controls.value.get(), 0.5);
    ui.pointer_move(41, point(0.75));
    ui.frames(1);
    assert_eq!(controls.value.get(), 0.75);
    ui.inject_pointer(
        PointerChange::new(
            Instant::now(),
            41,
            CursorEventContent::Cancelled(PressKeyEventType::Left),
            GestureState::Dragged,
        )
        .with_position(point(0.75)),
    );
    ui.frames(1);
    ui.pointer_move(41, point(1.0));
    ui.pointer_release(41, point(1.0), PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(controls.value.get(), 0.75);
    assert_eq!(controls.requests.get(), [0.75]);
}

#[test]
fn fractional_density_and_ancestor_scaling_preserve_pointer_identity_and_cancellation() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::slider::tests::fractional_density_and_ancestor_scaling_preserve_pointer_identity_and_cancellation",
        check_transformed_drag,
    );
}

#[test]
fn custom_ranges_clamp_presentation_and_accessibility_uses_the_current_range() {
    let value = TestProbe::default();
    let range = TestProbe::default();
    let mut ui = UiTest::new().content(|| range_fixture(value.clone(), range.clone()));
    ui.frame();
    let current = value.get().unwrap();
    let limits = range.get().unwrap();
    let (id, node) = ui.accessibility_node("Level");
    assert_eq!(
        (
            node.min_numeric_value(),
            node.max_numeric_value(),
            node.numeric_value_step()
        ),
        (Some(20.0), Some(80.0), Some(3.0))
    );
    assert!(ui.accessibility_action(id, Action::Increment));
    ui.frame();
    assert_eq!(current.get(), 53.0);
    limits.set(0.0..=10.0);
    ui.frame();
    assert_eq!(ui.accessibility_node("Level").1.numeric_value(), Some(10.0));
    assert!(ui.accessibility_action(id, Action::Decrement));
    ui.frame();
    assert_eq!(current.get(), 9.5);
}

#[tessera]
fn range_fixture(
    value: TestProbe<Option<State<f64>>>,
    range: TestProbe<Option<State<std::ops::RangeInclusive<f64>>>>,
) {
    let current = remember(|| 50.0);
    let limits = remember(|| 20.0..=80.0);
    value.set(Some(current));
    range.set(Some(limits));
    slider(current.get())
        .range(limits.get())
        .accessibility_label("Level")
        .on_value_change(move |next| current.set(next));
}

#[test]
fn disabling_removal_and_narrow_layouts_cancel_dragging_without_losing_the_value() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 100)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().unwrap();
    ui.pointer_press(MOUSE_POINTER_ID, point(120.0), PressKeyEventType::Left);
    ui.frames(1);
    controls.enabled.set(false);
    ui.frames(1);
    ui.pointer_move(MOUSE_POINTER_ID, point(230.0));
    ui.pointer_release(MOUSE_POINTER_ID, point(230.0), PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(controls.value.get(), 0.5);
    let (id, node) = ui.accessibility_node("Volume");
    assert!(node.is_disabled());
    assert_eq!(node.role(), Role::Slider);
    assert!(!ui.accessibility_action(id, Action::Increment));
    controls.enabled.set(true);
    controls.width.set(Dp(0.0));
    ui.frames(1);
    assert_eq!(ui.frames(1).node("Volume").bounds().width.0, 0);
    controls.width.set(Dp(8.0));
    ui.frames(1);
    ui.click_at(point(4.0));
    assert_eq!(controls.value.get(), 0.5);
    controls.width.set(Dp(240.0));
    ui.frames(60);
    assert_eq!(ui.frame().node("slider_thumb").bounds().x.0, 110);
    ui.pointer_press(MOUSE_POINTER_ID, point(120.0), PressKeyEventType::Left);
    ui.frames(1);
    controls.visible.set(false);
    ui.frames(1);
    ui.pointer_release(MOUSE_POINTER_ID, point(230.0), PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(controls.value.get(), 0.5);
    assert!(controls.requests.get().is_empty());
}

fn check_keyboard() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 100)
        .rendered(crate::TesseraComponents)
        .content(|| fixture(probe.clone()));
    ui.frames(2);
    let controls = probe.get().unwrap();
    let (id, _) = ui.accessibility_node("Volume");
    let resting = ui.read_pixels();
    assert!(ui.accessibility_action(id, Action::Focus));
    ui.frames(15);
    assert!(ui.run(|| controls.focus.is_focused()));
    assert!(controls.requests.get().is_empty());
    assert_ne!(resting, ui.read_pixels());
    ui.press_key(NamedKey::ArrowRight);
    ui.frames(1);
    assert_eq!(controls.value.get(), 0.55);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::ArrowRight,
        ElementState::Released,
    ));
    ui.frames(1);
    assert_eq!(controls.requests.get(), [0.55]);
    let mut repeated = KeyboardEvent::named(NamedKey::ArrowRight, ElementState::Pressed);
    repeated.repeat = true;
    ui.inject_key_event(repeated);
    ui.frames(1);
    assert!((controls.value.get() - 0.6).abs() < 1e-12);
    controls.value.set(0.55);
    ui.frames(1);
    assert!(ui.accessibility_action(id, Action::Decrement));
    ui.frames(1);
    assert_eq!(controls.value.get(), 0.5);
    controls.value.set(1.0);
    ui.frames(1);
    ui.press_key(NamedKey::ArrowUp);
    ui.frames(1);
    assert_eq!(controls.requests.get().len(), 3);
    assert_eq!(*controls.requests.get().last().unwrap(), 0.5);
    ui.press_key(NamedKey::PageDown);
    ui.frames(1);
    assert!((controls.value.get() - 0.8).abs() < 1e-12);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::PageDown,
        ElementState::Released,
    ));
    ui.frames(1);
    assert_eq!(controls.requests.get().len(), 4);
    ui.press_key(NamedKey::Home);
    ui.frames(1);
    assert_eq!(controls.value.get(), 0.0);
    ui.inject_key_event(KeyboardEvent::named(NamedKey::Home, ElementState::Released));
    ui.press_key(NamedKey::PageUp);
    ui.frames(1);
    assert!((controls.value.get() - 0.2).abs() < 1e-12);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::PageUp,
        ElementState::Released,
    ));
    ui.press_key(NamedKey::End);
    ui.frames(1);
    assert_eq!(controls.value.get(), 1.0);
    ui.inject_key_event(KeyboardEvent::named(NamedKey::End, ElementState::Released));
    controls.enabled.set(false);
    ui.frames(1);
    assert!(!ui.run(|| controls.focus.is_focused()));
    assert!(!ui.accessibility_action(id, Action::Increment));
    assert_eq!(ui.accessibility_node("Volume").1.numeric_value(), Some(1.0));
}

#[test]
#[ignore = "requires a native GPU adapter for keyboard dispatch"]
fn keyboard_and_accessibility_adjust_the_latest_controlled_value_without_focus_activation() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::slider::tests::keyboard_and_accessibility_adjust_the_latest_controlled_value_without_focus_activation",
        check_keyboard,
    );
}

#[tessera]
fn stepped_fixture(probe: TestProbe<Option<State<f64>>>) {
    let value = remember(|| 0.3);
    probe.set(Some(value));
    column().children(move || {
        slider(value.get())
            .step(0.25)
            .accessibility_label("Quality")
            .on_value_change(move |next| value.set(next));
        slider(0.5).accessibility_label("Volume");
    });
}

#[test]
fn steps_snap_requested_values_and_add_tick_marks() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(300, 200)
        .content(|| stepped_fixture(probe.clone()));
    ui.frame();
    let value = probe.get().expect("fixture state");
    let (id, node) = ui.accessibility_node("Quality");
    assert_eq!(node.numeric_value_step(), Some(0.25));
    assert!(ui.accessibility_action(id, Action::Increment));
    ui.frame();
    assert_eq!(value.get(), 0.5, "0.55 snaps to the nearest step");
    let height = |label: &str| {
        let bounds = ui
            .accessibility_node(label)
            .1
            .bounds()
            .expect("slider bounds");
        bounds.y1 - bounds.y0
    };
    assert_eq!(
        height("Quality"),
        22.0,
        "tick marks add room below the track"
    );
    assert_eq!(height("Volume"), 16.0);
}

#[tessera]
fn touch_accessory_slider_fixture(
    value: TestProbe<Option<State<f64>>>,
    editing: TestProbe<Option<State<Vec<bool>>>>,
) {
    let current = remember(|| 0.5);
    let edits = remember(Vec::<bool>::new);
    value.set(Some(current));
    editing.set(Some(edits));
    cupertino_theme()
        .idiom(CupertinoIdiom::Touch)
        .child(move || {
            column().children(move || {
                slider(current.get())
                    .step(0.25)
                    .minimum_value_label(|| {
                        text("Min");
                    })
                    .maximum_value_label(|| {
                        text("Max");
                    })
                    .accessibility_label("Brightness")
                    .modifier(Modifier::new().width(Dp(300.0)))
                    .on_value_change(move |next| current.set(next))
                    .on_editing_changed(move |active| {
                        edits.with_mut(|edits| edits.push(active));
                    });
            });
        });
}

#[test]
fn touch_stadium_thumb_editing_callbacks_and_accessory_labels_layout_cleanly() {
    let editing = TestProbe::default();
    let value = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(360, 100)
        .scale_factor(1.0)
        .content(|| touch_accessory_slider_fixture(value.clone(), editing.clone()));
    ui.frame();
    let edits = editing.get().expect("editing log");
    let current = value.get().expect("slider value");

    let (_, node) = ui.accessibility_node("Brightness");
    assert!(node.supports_action(Action::SetValue));
    let track_bounds = node.bounds().expect("track bounds");
    // Touch stepped slider uses the iOS 27 34dp row height without external tick dots below the track.
    assert_eq!(track_bounds.y1 - track_bounds.y0, 34.0);
    assert!(
        track_bounds.x0 > 0.0,
        "leading minimum label precedes track"
    );
    assert!(
        track_bounds.x1 < 300.0,
        "trailing maximum label follows track"
    );

    let thumb = ui.frame().node("slider_thumb").bounds();
    assert_eq!((thumb.width.0, thumb.height.0), (37, 24));

    let press_pos = PxPosition::from_f32_xy(track_bounds.x1 as f32 - 4.0, 14.0);
    ui.pointer_press(MOUSE_POINTER_ID, press_pos, PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(edits.get(), [true]);
    ui.pointer_release(MOUSE_POINTER_ID, press_pos, PressKeyEventType::Left);
    ui.frames(1);
    assert_eq!(edits.get(), [true, false]);
    assert_eq!(current.get(), 1.0);
}

#[test]
fn touch_slider_press_lifts_into_lens_with_spring_overshoot_and_stretch() {
    use crate::animation::{Motion as _, test_instant};

    use super::{SliderMotion, SliderTarget};

    let ms = |value: u64| test_instant(value * 1_000_000);
    let mut motion = SliderMotion::new(0.25);
    assert!(motion.is_settled_at(&SliderTarget {
        lifted: false,
        fraction: 0.25,
        snap: false,
    }));

    // Press-hold springs upward with underdamped overshoot before settling at 1.0.
    motion.retarget(
        SliderTarget {
            lifted: true,
            fraction: 0.25,
            snap: true,
        },
        ms(0),
    );
    let mut peak_lift_scale = 0.0f32;
    for step in 1..=35 {
        motion.advance(ms(step * 16));
        peak_lift_scale = peak_lift_scale.max(motion.lift_scale());
    }
    assert!(
        peak_lift_scale > 1.03,
        "underdamped lift spring should overshoot 1.0: {peak_lift_scale}"
    );
    assert!((motion.lift() - 1.0).abs() < 1e-3);
    assert_eq!(motion.stretch(), 0.0);

    // Release springs back to resting capsule and settles cleanly.
    motion.retarget(
        SliderTarget {
            lifted: false,
            fraction: 0.25,
            snap: false,
        },
        ms(560),
    );
    let mut t = 576u64;
    let mut running = true;
    while running && t < 2000 {
        running = motion.advance(ms(t));
        t += 16;
    }
    assert!(!running, "slider lift release must settle");
    assert_eq!(motion.lift(), 0.0);
    assert_eq!(motion.stretch(), 0.0);

    // Non-drag jump animates fraction through intermediate positions with velocity stretch.
    motion.retarget(
        SliderTarget {
            lifted: false,
            fraction: 0.75,
            snap: false,
        },
        ms(t),
    );
    let mut mid_frac = 0.25f32;
    let mut peak_stretch = 0.0f32;
    for step in 1..=40 {
        motion.advance(ms(t + step * 16));
        if step == 4 {
            mid_frac = motion.fraction();
        }
        peak_stretch = peak_stretch.max(motion.stretch());
    }
    assert!(
        mid_frac > 0.30 && mid_frac < 0.72,
        "non-drag fraction should spring smoothly: {mid_frac}"
    );
    assert!(
        peak_stretch > 0.05,
        "fast slider travel should drive positive stretch: {peak_stretch}"
    );

    // UI-level check on touch slider thumb bounds during press, hold, and release.
    let editing = TestProbe::default();
    let value = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(360, 100)
        .scale_factor(1.0)
        .content(|| touch_accessory_slider_fixture(value.clone(), editing.clone()));
    ui.frame();
    let track_bounds = ui
        .accessibility_node("Brightness")
        .1
        .bounds()
        .expect("track bounds");
    let thumb_rest = ui.frame().node("slider_thumb").bounds();
    assert_eq!((thumb_rest.width.0, thumb_rest.height.0), (37, 24));
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);

    let center_pos =
        PxPosition::from_f32_xy(((track_bounds.x0 + track_bounds.x1) * 0.5) as f32, 14.0);
    ui.pointer_press(MOUSE_POINTER_ID, center_pos, PressKeyEventType::Left);
    let thumb_mid = ui.frames(3).node("slider_thumb").bounds();
    assert!(
        thumb_mid.width.0 > 37 && thumb_mid.height.0 > 24,
        "slider thumb should expand mid-lift: {thumb_mid:?}"
    );
    let thumb_lifted = ui.frames(60).node("slider_thumb").bounds();
    assert_eq!(
        (thumb_lifted.width.0, thumb_lifted.height.0),
        (58, 37),
        "settled lifted touch slider matches switch lens dimensions"
    );

    ui.pointer_release(MOUSE_POINTER_ID, center_pos, PressKeyEventType::Left);
    let thumb_settled = ui.frames(90).node("slider_thumb").bounds();
    assert_eq!((thumb_settled.width.0, thumb_settled.height.0), (37, 24));
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[tessera]
fn touch_tick_marks_fixture(
    value_probe: TestProbe<Option<State<f64>>>,
    reduce_transparency: Option<bool>,
) {
    let current = remember(|| 0.5);
    value_probe.set(Some(current));
    let mut theme = cupertino_theme().idiom(CupertinoIdiom::Touch);
    if let Some(enabled) = reduce_transparency {
        theme = theme
            .liquid_glass(LiquidGlassPreference::default().with_reduce_transparency(Some(enabled)));
    }
    theme.child(move || {
        column().children(move || {
            slider(current.get())
                .tick_marks(3)
                .accessibility_label("Glass Balance")
                .modifier(Modifier::new().width(Dp(237.0)))
                .on_value_change(move |next| current.set(next));
        });
    });
}

#[test]
fn touch_tick_marks_stay_continuous_within_28dp_and_honor_reduce_transparency() {
    let value_probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 100)
        .scale_factor(1.0)
        .content(|| touch_tick_marks_fixture(value_probe.clone()).reduce_transparency(true));
    ui.frame();

    let track_bounds = ui
        .accessibility_node("Glass Balance")
        .1
        .bounds()
        .expect("track bounds");
    assert_eq!(track_bounds.y1 - track_bounds.y0, 34.0);

    // Drag to 25% of track travel; tick_marks must NOT snap to 0.0 / 0.5 / 1.0.
    let travel_start = track_bounds.x0 + 18.5;
    let travel = (track_bounds.x1 - track_bounds.x0) - 37.0;
    let target = PxPosition::from_f32_xy((travel_start + travel * 0.25) as f32, 14.0);
    ui.pointer_press(MOUSE_POINTER_ID, target, PressKeyEventType::Left);
    let thumb_pressed = ui.frames(16).node("slider_thumb").bounds();
    assert_eq!(
        (thumb_pressed.width.0, thumb_pressed.height.0),
        (37, 24),
        "reduce transparency must keep touch slider thumb unlifted"
    );
    ui.pointer_release(MOUSE_POINTER_ID, target, PressKeyEventType::Left);
    ui.frames(2);
    let value = value_probe.get().expect("value state").get();
    assert!(
        value > 0.18 && value < 0.32,
        "tick_marks must remain continuous, got {value}"
    );
}

struct ScrollLeakObserver(TestProbe<usize>);

impl tessera_ui::PointerInputModifierNode for ScrollLeakObserver {
    fn on_pointer_input(&self, input: tessera_ui::PointerInput<'_>) {
        if input.pass != tessera_ui::PointerEventPass::Final {
            return;
        }
        for change in input.pointer_changes.iter() {
            if matches!(change.content, CursorEventContent::Scroll(_)) && !change.is_consumed() {
                self.0.with_mut(|count| *count += 1);
            }
        }
    }
}

#[tessera]
fn slider_scroll_observer_fixture(
    value_probe: TestProbe<Option<State<f64>>>,
    leaked_scrolls: TestProbe<usize>,
) {
    let current = remember(|| 0.5);
    value_probe.set(Some(current));
    column()
        .modifier(Modifier::new().push_pointer_input(ScrollLeakObserver(leaked_scrolls)))
        .children(move || {
            slider(current.get())
                .accessibility_label("Volume")
                .modifier(Modifier::new().width(Dp(240.0)))
                .on_value_change(move |next| current.set(next));
        });
}

#[test]
fn slider_consumes_touch_scroll_while_dragging() {
    let value_probe = TestProbe::default();
    let leaked_scrolls = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 100)
        .scale_factor(1.0)
        .content(|| slider_scroll_observer_fixture(value_probe.clone(), leaked_scrolls.clone()));
    ui.frame();
    let bounds = ui
        .accessibility_node("Volume")
        .1
        .bounds()
        .expect("slider bounds");
    let start = PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    );
    ui.touch_start(30, start);
    ui.frames(1);
    ui.touch_move(30, PxPosition::from_f32_xy(start.x + 40.0, start.y + 30.0));
    ui.frames(1);
    ui.touch_end(30);
    ui.frames(2);
    assert_eq!(
        leaked_scrolls.get(),
        0,
        "dragging a slider must consume touch scroll events"
    );
}
