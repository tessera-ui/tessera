use std::time::Duration;

use tessera_foundation::modifier::{InteractionState, ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Color, Dp, FocusRequester, KeyboardEvent, MOUSE_POINTER_ID, Modifier, PressKeyEventType,
    PxPosition, State,
    accesskit::{Action, Role},
    modifier::FocusModifierExt as _,
    remember, tessera,
    testing::{TestProbe, UiTest},
    use_context,
    winit::{event::ElementState, keyboard::NamedKey},
};

use crate::{
    alignment::Alignment, boxed::boxed, column::column, modifier::ModifierExt as _, spacer::spacer,
};

use super::{
    super::{
        text::text,
        theme::{
            Appearance, ContentColor, ControlSize, CupertinoIdiom, CupertinoTheme, cupertino_theme,
            srgb,
        },
        toggle::{ToggleStyle, toggle},
    },
    ButtonBorderShape, ButtonRole, ButtonStyle, button, button_scope,
};

#[derive(Clone, Copy)]
struct Controls {
    enabled: State<bool>,
    show_default: State<bool>,
    ordinary: State<u32>,
    primary: State<u32>,
    interaction: State<InteractionState>,
    focus: FocusRequester,
    sibling_focus: FocusRequester,
}

#[tessera]
fn fixture(probe: TestProbe<Option<Controls>>) {
    let enabled = remember(|| true);
    let show_default = remember(|| true);
    let ordinary = remember(|| 0);
    let primary = remember(|| 0);
    let interaction = remember(InteractionState::new);
    let focus = remember(FocusRequester::new).get();
    let sibling_focus = remember(FocusRequester::new).get();
    probe.set(Some(Controls {
        enabled,
        show_default,
        ordinary,
        primary,
        interaction,
        focus,
        sibling_focus,
    }));
    button_scope().child(move |scope| {
        column()
            .modifier(Modifier::new().background(Color::WHITE))
            .children(move || {
                button("Cancel")
                    .scope(scope)
                    .enabled(enabled.get())
                    .interaction_state(interaction)
                    .focus_requester(focus)
                    .on_click(move || ordinary.set(ordinary.get() + 1))
                    .modifier(Modifier::new().width(Dp(100.0)).semantics(SemanticsArgs {
                        test_tag: Some("ordinary".into()),
                        ..Default::default()
                    }));
                if show_default.get() {
                    button("Save")
                        .scope(scope)
                        .default_action(true)
                        .enabled(enabled.get())
                        .on_click(move || primary.set(primary.get() + 1))
                        .modifier(Modifier::new().width(Dp(100.0)).semantics(SemanticsArgs {
                            test_tag: Some("primary".into()),
                            ..Default::default()
                        }));
                }
                text("Other content")
                    .modifier(Modifier::new().focus_requester(sibling_focus).focusable());
            });
    });
}

#[test]
fn pointer_press_release_cancel_and_disabled_transitions_use_the_button_input_path() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(300, 160)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().unwrap();
    let position = PxPosition::from_f32_xy(50.0, 12.0);
    ui.pointer_press(MOUSE_POINTER_ID, position, PressKeyEventType::Left);
    ui.frames(1);
    assert!(controls.interaction.with(InteractionState::is_pressed));
    assert_eq!(controls.ordinary.get(), 0);
    ui.pointer_release(MOUSE_POINTER_ID, position, PressKeyEventType::Left);
    ui.frames(1);
    assert!(!controls.interaction.with(InteractionState::is_pressed));
    assert_eq!(controls.ordinary.get(), 1);
    ui.pointer_press(MOUSE_POINTER_ID, position, PressKeyEventType::Left);
    ui.frames(1);
    ui.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(200.0, 100.0));
    ui.pointer_release(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(200.0, 100.0),
        PressKeyEventType::Left,
    );
    ui.frames(1);
    assert_eq!(controls.ordinary.get(), 1);
    controls.enabled.set(false);
    ui.frames(1);
    ui.click_at(position);
    assert_eq!(controls.ordinary.get(), 1);
    assert!(!ui.run(|| controls.focus.is_focused()));
}

fn check_scoped_keyboard() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .rendered(crate::TesseraComponents)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().unwrap();
    ui.run(|| controls.focus.request_focus());
    ui.frames(1);
    assert!(
        ui.run(|| controls.focus.is_focused()),
        "keyboard fixture must own focus before input"
    );
    ui.press_key(NamedKey::Space);
    ui.frames(1);
    assert!(
        ui.run(|| controls.focus.is_focused()),
        "key press must preserve focus"
    );
    assert_eq!(controls.ordinary.get(), 0);
    ui.press_key(NamedKey::Space);
    ui.frames(1);
    assert_eq!(controls.ordinary.get(), 0);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::Space,
        ElementState::Released,
    ));
    ui.frames(1);
    assert_eq!(controls.ordinary.get(), 1);
    assert!(!controls.interaction.with(InteractionState::is_pressed));
    assert!(ui.run(|| controls.focus.is_focus_visible()));
    ui.press_key(NamedKey::Enter);
    ui.frames(1);
    assert_eq!(controls.primary.get(), 1);
    let mut repeated = KeyboardEvent::named(NamedKey::Enter, ElementState::Pressed);
    repeated.repeat = true;
    ui.inject_key_event(repeated);
    ui.frames(1);
    assert_eq!(controls.primary.get(), 2);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::Enter,
        ElementState::Released,
    ));
    ui.frames(1);
    assert_eq!(controls.primary.get(), 2);
    assert_eq!(controls.ordinary.get(), 1);
    ui.run(|| controls.sibling_focus.request_focus());
    ui.frames(1);
    assert!(ui.run(|| controls.sibling_focus.is_focused()));
    ui.press_key(NamedKey::Enter);
    ui.frames(1);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::Enter,
        ElementState::Released,
    ));
    ui.frames(1);
    assert_eq!(controls.primary.get(), 3);
    controls.show_default.set(false);
    ui.frames(1);
    ui.press_key(NamedKey::Enter);
    ui.frames(1);
    assert_eq!(controls.primary.get(), 3);
    assert_eq!(controls.ordinary.get(), 1);
}

fn check_keyboard_cancellation() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .rendered(crate::TesseraComponents)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().unwrap();
    ui.run(|| controls.focus.request_focus());
    ui.frames(1);
    ui.press_key(NamedKey::Space);
    ui.frames(1);
    controls.enabled.set(false);
    ui.frames(1);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::Space,
        ElementState::Released,
    ));
    ui.frames(1);
    assert_eq!(controls.ordinary.get(), 0);
    assert!(!controls.interaction.with(InteractionState::is_pressed));
    controls.enabled.set(true);
    ui.frames(1);
    ui.run(|| controls.focus.request_focus());
    ui.frames(1);
    ui.press_key(NamedKey::Space);
    ui.frames(1);
    ui.set_key_modifiers(tessera_ui::winit::keyboard::ModifiersState::CONTROL);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::Space,
        ElementState::Released,
    ));
    ui.frames(1);
    ui.set_key_modifiers(tessera_ui::winit::keyboard::ModifiersState::empty());
    assert_eq!(controls.ordinary.get(), 0);
    ui.press_key(NamedKey::Space);
    ui.frames(1);
    ui.run(|| controls.sibling_focus.request_focus());
    ui.frames(1);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::Space,
        ElementState::Released,
    ));
    ui.frames(1);
    assert_eq!(controls.ordinary.get(), 0);
    ui.run(|| controls.focus.request_focus());
    ui.frames(1);
    ui.press_key(NamedKey::Enter);
    ui.frames(1);
    assert_eq!(controls.primary.get(), 1);
    controls.show_default.set(false);
    ui.frames(1);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::Enter,
        ElementState::Released,
    ));
    ui.frames(1);
    assert_eq!(controls.primary.get(), 1);
    assert_eq!(controls.ordinary.get(), 0);
}

#[test]
#[ignore = "requires a native GPU adapter for keyboard dispatch"]
fn focused_space_activates_on_release_and_return_targets_the_scoped_default() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::button::tests::focused_space_activates_on_release_and_return_targets_the_scoped_default",
        check_scoped_keyboard,
    );
}

#[test]
#[ignore = "requires a native GPU adapter for keyboard dispatch"]
fn disabling_held_space_and_removing_the_default_prevent_later_activation() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::button::tests::disabling_held_space_and_removing_the_default_prevent_later_activation",
        check_keyboard_cancellation,
    );
}

fn check_accessibility_and_pixels() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(300, 120)
        .rendered(crate::TesseraComponents)
        .content(|| fixture(probe.clone()));
    ui.frames(3);
    let controls = probe.get().unwrap();
    let (id, ordinary) = ui.accessibility_node("Cancel");
    assert_eq!(ordinary.role(), Role::Button);
    assert!(ordinary.supports_action(Action::Click));
    assert_eq!(
        ui.accessibility_snapshot()
            .unwrap()
            .nodes
            .iter()
            .filter(|(_, node)| !node.is_hidden() && node.label() == Some("Cancel"))
            .count(),
        1
    );
    let initial = ui.read_pixels();
    ui.pointer_press(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(50.0, 12.0),
        PressKeyEventType::Left,
    );
    ui.frames(2);
    assert_ne!(initial, ui.read_pixels());
    ui.pointer_release(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(50.0, 12.0),
        PressKeyEventType::Left,
    );
    ui.frames(2);
    assert_eq!(controls.ordinary.get(), 1);
    assert_eq!(initial, ui.read_pixels());
    assert!(ui.accessibility_action(id, tessera_ui::accesskit::Action::Focus));
    ui.frames(15);
    assert_eq!(controls.ordinary.get(), 1);
    assert_ne!(initial, ui.read_pixels());
    let focused = ui.read_pixels();
    ui.press_key(NamedKey::Enter);
    ui.frames(2);
    assert_ne!(focused, ui.read_pixels());
    assert_eq!(controls.primary.get(), 1);
    ui.advance(Duration::from_millis(100));
    ui.frames(1);
    assert_eq!(focused, ui.read_pixels());
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::Enter,
        ElementState::Released,
    ));
    ui.frames(2);
    assert_eq!(controls.primary.get(), 1);
    assert_eq!(focused, ui.read_pixels());
    ui.press_key(NamedKey::Space);
    ui.frames(2);
    assert_ne!(focused, ui.read_pixels());
    assert_eq!(controls.ordinary.get(), 1);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::Space,
        ElementState::Released,
    ));
    ui.frames(2);
    assert_eq!(controls.ordinary.get(), 2);
    assert_eq!(focused, ui.read_pixels());
    assert!(ui.accessibility_action(id, Action::Click));
    ui.frames(2);
    assert_eq!(controls.ordinary.get(), 3);
    controls.enabled.set(false);
    ui.frames(2);
    let (id, disabled) = ui.accessibility_node("Cancel");
    assert!(disabled.is_disabled());
    assert!(!disabled.supports_action(Action::Click));
    ui.accessibility_action(id, Action::Click);
    ui.frames(1);
    assert_eq!(controls.ordinary.get(), 3);
    assert_ne!(initial, ui.read_pixels());
}

#[tessera]
fn backdrop_fixture() {
    boxed().alignment(Alignment::TopStart).children(|| {
        for (index, (gray, dark)) in [
            (1.0, false),
            (0.8900054, false),
            (0.010022826, true),
            (0.051269457, true),
        ]
        .into_iter()
        .enumerate()
        {
            cupertino_theme()
                .theme(CupertinoTheme {
                    appearance: if dark {
                        Appearance::Dark
                    } else {
                        Appearance::Light
                    },
                })
                .child(move || {
                    for (row, enabled) in [true, false].into_iter().enumerate() {
                        boxed()
                            .modifier(
                                Modifier::new()
                                    .offset(Dp(index as f64 * 100.0), Dp(row as f64 * 40.0))
                                    .size(Dp(100.0), Dp(24.0))
                                    .background(Color::from_rgb(gray, gray, gray)),
                            )
                            .children(move || {
                                button("Save")
                                    .enabled(enabled)
                                    .window_active(false)
                                    .modifier(Modifier::new().fill_max_size());
                            });
                    }
                });
        }
    });
}

fn check_backdrop_pixels() {
    let mut ui = UiTest::new()
        .viewport(800, 160)
        .scale_factor(2.0)
        .samples(4)
        .rendered(crate::TesseraComponents)
        .content(backdrop_fixture);
    ui.frames(3);
    let pixels = ui.read_pixels();
    for (column, values) in [[236, 245], [224, 232], [43, 33], [79, 72]]
        .into_iter()
        .enumerate()
    {
        for (row, expected) in values.into_iter().enumerate() {
            let offset = ((row * 80 + 24) * 800 + column * 200 + 10) * 4;
            for channel in 0..3 {
                assert!(
                    (i32::from(pixels[offset + channel]) - expected).abs() <= 2,
                    "backdrop column {column}, enabled row {row}, channel {channel}: {} != {expected}",
                    pixels[offset + channel]
                );
            }
        }
    }
}

#[test]
#[ignore = "requires a native GPU adapter"]
fn inactive_button_tints_follow_light_and_dark_backdrops() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::button::tests::inactive_button_tints_follow_light_and_dark_backdrops",
        check_backdrop_pixels,
    );
}

#[test]
#[ignore = "requires a native GPU adapter"]
fn pointer_and_accessibility_update_pressed_disabled_default_and_focus_pixels() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::button::tests::pointer_and_accessibility_update_pressed_disabled_default_and_focus_pixels",
        check_accessibility_and_pixels,
    );
}

fn tagged(tag: &str) -> Modifier {
    Modifier::new().semantics(SemanticsArgs {
        test_tag: Some(tag.into()),
        ..Default::default()
    })
}

#[test]
fn control_sizes_set_button_heights_and_bare_styles_drop_the_bezel_padding() {
    let mut ui = UiTest::new().viewport(400, 600).content(|| {
        column().children(|| {
            cupertino_theme().idiom(CupertinoIdiom::Desktop).child(|| {
                column().children(|| {
                    for (tag, size) in [
                        ("mini", ControlSize::Mini),
                        ("small", ControlSize::Small),
                        ("regular", ControlSize::Regular),
                        ("large", ControlSize::Large),
                        ("extra", ControlSize::ExtraLarge),
                    ] {
                        button("Go").control_size(size).modifier(tagged(tag));
                    }
                    button("Go")
                        .style(ButtonStyle::Plain)
                        .modifier(tagged("plain"));
                    button("Go")
                        .style(ButtonStyle::Borderless)
                        .modifier(tagged("borderless"));
                });
            });
            cupertino_theme().idiom(CupertinoIdiom::Touch).child(|| {
                column().children(|| {
                    for (tag, size) in [
                        ("t_mini", ControlSize::Mini),
                        ("t_small", ControlSize::Small),
                        ("t_regular", ControlSize::Regular),
                        ("t_large", ControlSize::Large),
                        ("t_extra", ControlSize::ExtraLarge),
                    ] {
                        button("Go").control_size(size).modifier(tagged(tag));
                    }
                });
            });
        });
    });
    let frame = ui.frame();
    let heights: Vec<i32> = ["mini", "small", "regular", "large", "extra"]
        .iter()
        .map(|tag| frame.node(tag).bounds().height.0)
        .collect();
    assert_eq!(heights, [16, 20, 24, 28, 36]);
    let touch_heights: Vec<i32> = ["t_mini", "t_small", "t_regular", "t_large", "t_extra"]
        .iter()
        .map(|tag| frame.node(tag).bounds().height.0)
        .collect();
    assert_eq!(touch_heights, [28, 28, 34, 50, 56]);
    let plain = frame.node("plain").bounds();
    assert_eq!(
        plain.height.0, 16,
        "a plain button is as tall as its title line"
    );
    let regular_width = frame.node("regular").bounds().width.0;
    assert!(plain.width.0 < regular_width - 20);
    assert!(frame.node("borderless").bounds().width.0 < regular_width - 10);
}

#[tessera]
fn styles_fixture(probe: TestProbe<Option<State<Vec<ButtonStyle>>>>) {
    let clicks = remember(Vec::new);
    probe.set(Some(clicks));
    column().children(move || {
        for style in [
            ButtonStyle::Automatic,
            ButtonStyle::Bordered,
            ButtonStyle::BorderedProminent,
            ButtonStyle::Borderless,
            ButtonStyle::Plain,
            ButtonStyle::Link,
            ButtonStyle::AccessoryBar,
            ButtonStyle::AccessoryBarAction,
            ButtonStyle::Glass,
            ButtonStyle::GlassProminent,
        ] {
            button(format!("{style:?}"))
                .style(style)
                .on_click(move || clicks.with_mut(|clicks| clicks.push(style)));
        }
    });
}

#[test]
fn every_style_is_an_activatable_button() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 600)
        .content(|| styles_fixture(probe.clone()));
    ui.frame();
    let clicks: State<Vec<ButtonStyle>> = probe.get().expect("fixture state");
    for label in [
        "Automatic",
        "Plain",
        "Link",
        "AccessoryBar",
        "Glass",
        "GlassProminent",
    ] {
        let (id, node) = ui.accessibility_node(label);
        assert_eq!(node.role(), tessera_ui::accesskit::Role::Button);
        assert!(ui.accessibility_action(id, tessera_ui::accesskit::Action::Click));
    }
    assert_eq!(
        clicks.get(),
        [
            ButtonStyle::Automatic,
            ButtonStyle::Plain,
            ButtonStyle::Link,
            ButtonStyle::AccessoryBar,
            ButtonStyle::Glass,
            ButtonStyle::GlassProminent
        ]
    );
}

#[tessera]
fn icon_probe(record: State<Option<Color>>) {
    let color = use_context::<ContentColor>().map(|c| c.get().0);
    if record.get() != color {
        record.set(color);
    }
    spacer().modifier(Modifier::new().size(Dp(12.0), Dp(12.0)));
}

type IconColors = (State<Option<Color>>, State<Option<Color>>);

#[tessera]
fn icon_fixture(colors: TestProbe<Option<IconColors>>, custom_tint: Color) {
    let prominent_ink = remember(|| None);
    let borderless_ink = remember(|| None);
    colors.set(Some((prominent_ink, borderless_ink)));
    column().children(move || {
        button("Download")
            .style(ButtonStyle::GlassProminent)
            .modifier(tagged("with_label"))
            .icon(move || icon_probe(prominent_ink));
        button("")
            .style(ButtonStyle::Borderless)
            .tint(custom_tint)
            .accessibility_label("Add")
            .modifier(tagged("icon_only"))
            .icon(move || icon_probe(borderless_ink));
        button("")
            .style(ButtonStyle::Glass)
            .accessibility_label("Circle")
            .modifier(tagged("glass_circle"))
            .icon(|| {
                spacer().modifier(Modifier::new().size(Dp(12.0), Dp(12.0)));
            });
    });
}

#[test]
fn icon_slot_inherits_content_color_and_centers_when_unlabeled() {
    let colors = TestProbe::default();
    let custom_tint = srgb(0x34, 0xC7, 0x59);
    let mut ui = UiTest::new()
        .viewport(300, 200)
        .content(|| icon_fixture(colors.clone(), custom_tint));
    let frame = ui.frame();
    let (prominent_ink, borderless_ink) = colors.get().expect("icon colors");
    assert_eq!(prominent_ink.get(), Some(Color::WHITE));
    assert_eq!(borderless_ink.get(), Some(custom_tint));
    let circle = frame.node("glass_circle").bounds();
    assert_eq!(
        circle.width, circle.height,
        "icon-only glass button is square"
    );
    assert!(frame.node("with_label").bounds().width.0 > circle.width.0 + 30);
    assert_eq!(
        ui.accessibility_node("Add").1.role(),
        tessera_ui::accesskit::Role::Button
    );
}

fn check_role_and_hover_pixels() {
    let mut ui = UiTest::new()
        .viewport(200, 80)
        .scale_factor(1.0)
        .rendered(crate::TesseraComponents)
        .content(|| {
            column().children(|| {
                button("Delete")
                    .style(ButtonStyle::BorderedProminent)
                    .role(ButtonRole::Destructive)
                    .modifier(tagged("delete"));
                button("More")
                    .style(ButtonStyle::AccessoryBar)
                    .modifier(tagged("more"));
            });
        });
    let frame = ui.frames(2);
    let delete = frame.node("delete").bounds();
    let more = frame.node("more").bounds();
    let fill = ui.pixel(delete.x.0 as u32 + 3, delete.y.0 as u32 + 12);
    assert!(
        fill[0] > 200 && fill[1] < 100,
        "a destructive prominent button is red: {fill:?}"
    );
    let corner = (more.x.0 as u32 + 3, more.y.0 as u32 + 12);
    let rest = ui.pixel(corner.0, corner.1);
    ui.pointer_move(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(more.x.0 as f32 + 10.0, more.y.0 as f32 + 12.0),
    );
    ui.frames(2);
    let hovered = ui.pixel(corner.0, corner.1);
    assert!(
        hovered[3] > rest[3],
        "an accessory bar button shows a fill on hover: {rest:?} -> {hovered:?}"
    );
}

#[test]
#[ignore = "requires a native GPU adapter for button pixels"]
fn destructive_prominent_buttons_are_red_and_accessory_bar_buttons_fill_on_hover() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::button::tests::destructive_prominent_buttons_are_red_and_accessory_bar_buttons_fill_on_hover",
        check_role_and_hover_pixels,
    );
}

#[tessera]
fn ring_fixture(probe: TestProbe<Option<FocusRequester>>) {
    let focus = remember(FocusRequester::new).get();
    probe.set(Some(focus));
    column().children(move || {
        button("Save").focus_requester(focus);
    });
}

fn check_focus_ring_fade() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(120, 40)
        .scale_factor(1.0)
        .rendered(crate::TesseraComponents)
        .content(|| ring_fixture(probe.clone()));
    ui.frames(2);
    let focus = probe.get().expect("fixture state");
    let resting = ui.read_pixels();
    let (id, _) = ui.accessibility_node("Save");
    assert!(ui.accessibility_action(id, tessera_ui::accesskit::Action::Focus));
    ui.frames(4);
    let fading = ui.read_pixels();
    ui.frames(15);
    let full = ui.read_pixels();
    assert_ne!(fading, resting, "the ring starts to appear");
    assert_ne!(fading, full, "the ring fades in");
    ui.frames(2);
    assert_eq!(full, ui.read_pixels(), "the ring settles");
    ui.run(|| focus.clear_focus());
    ui.frame();
    assert_eq!(resting, ui.read_pixels(), "the ring disappears at once");
    assert!(ui.accessibility_action(id, tessera_ui::accesskit::Action::Focus));
    ui.frames(4);
    assert_eq!(
        fading,
        ui.read_pixels(),
        "refocusing fades the ring in again"
    );
}

#[test]
#[ignore = "requires a native GPU adapter for focus ring pixels"]
fn focus_rings_fade_in_and_disappear_at_once() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::button::tests::focus_rings_fade_in_and_disappear_at_once",
        check_focus_ring_fade,
    );
}

#[tessera]
fn cancel_escape_fixture(probe: TestProbe<Option<(State<u32>, FocusRequester)>>) {
    let cancelled = remember(|| 0u32);
    let focus = remember(FocusRequester::new).get();
    probe.set(Some((cancelled, focus)));
    button_scope().child(move |scope| {
        column()
            .modifier(
                Modifier::new()
                    .fill_max_size()
                    .background(srgb(240, 232, 248)),
            )
            .children(move || {
                button("Cancel")
                    .scope(scope)
                    .role(ButtonRole::Cancel)
                    .on_click(move || cancelled.set(cancelled.get() + 1));
                button("Download")
                    .focus_requester(focus)
                    .style(ButtonStyle::GlassProminent)
                    .modifier(tagged("glass_prominent"));
                button("Preview")
                    .style(ButtonStyle::Glass)
                    .border_shape(ButtonBorderShape::RoundedRectangle)
                    .modifier(tagged("glass_rounded"));
                toggle(true)
                    .label("On")
                    .style(ToggleStyle::Button)
                    .window_active(false)
                    .modifier(Modifier::new().width(Dp(80.0)).semantics(SemanticsArgs {
                        test_tag: Some("toggle_on".into()),
                        ..Default::default()
                    }));
                toggle(false)
                    .label("Off")
                    .style(ToggleStyle::Button)
                    .window_active(false)
                    .modifier(Modifier::new().width(Dp(80.0)).semantics(SemanticsArgs {
                        test_tag: Some("toggle_off".into()),
                        ..Default::default()
                    }));
            });
    });
}

fn check_cancel_escape_glass_and_inactive_toggle() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 220)
        .scale_factor(1.0)
        .rendered(crate::TesseraComponents)
        .content(|| cancel_escape_fixture(probe.clone()));
    let frame = ui.frames(2);
    let (cancelled, focus) = probe.get().expect("fixture state");
    ui.run(|| focus.request_focus());
    ui.frame();
    ui.press_key(NamedKey::Escape);
    ui.frames(1);
    assert_eq!(cancelled.get(), 1, "Escape triggers ButtonRole::Cancel");

    let prominent = frame.node("glass_prominent").bounds();
    let prominent_px = ui.pixel(prominent.x.0 as u32 + 6, prominent.y.0 as u32 + 12);
    assert!(
        prominent_px[2] > prominent_px[0] + 40,
        "GlassProminent tints the liquid glass surface with system blue: {prominent_px:?}"
    );

    let on_bounds = frame.node("toggle_on").bounds();
    let off_bounds = frame.node("toggle_off").bounds();
    let on_px = ui.pixel(on_bounds.x.0 as u32 + 6, on_bounds.y.0 as u32 + 12);
    let off_px = ui.pixel(off_bounds.x.0 as u32 + 6, off_bounds.y.0 as u32 + 12);
    assert!(
        on_px[0] + 6 < off_px[0],
        "inactive toggled-on button remains darker than toggled-off: on={on_px:?}, off={off_px:?}"
    );
}

#[test]
#[ignore = "requires a native GPU adapter"]
fn cancel_role_responds_to_escape_and_glass_and_inactive_toggles_render_distinctly() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::button::tests::cancel_role_responds_to_escape_and_glass_and_inactive_toggles_render_distinctly",
        check_cancel_escape_glass_and_inactive_toggle,
    );
}

fn check_glass_prominent_edges(samples: u32) {
    let mut ui = UiTest::new()
        .viewport(240, 120)
        .scale_factor(2.0)
        .samples(samples)
        .rendered(crate::TesseraComponents)
        .content(|| {
            boxed()
                .alignment(Alignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_size()
                        .background(srgb(244, 244, 245)),
                )
                .children(|| {
                    button("Done")
                        .style(ButtonStyle::GlassProminent)
                        .modifier(tagged("done"));
                });
        });
    let frame = ui.frames(3);
    let bounds = frame.node("done").bounds();
    let x0 = bounds.x.0 as u32;
    let y0 = bounds.y.0 as u32;
    let x1 = (bounds.x.0 + bounds.width.0) as u32;
    let y1 = (bounds.y.0 + bounds.height.0) as u32;
    let mid_y = (y0 + y1) / 2;
    let mid_x = (x0 + x1) / 2;

    // Left and right capsule tips must transition monotonically from neutral backdrop to blue
    // without a darkened navy rim pixel or a white inner seam.
    for x in x0.saturating_sub(2)..=(x0 + 8) {
        let p = ui.pixel(x, mid_y);
        assert!(
            p[2] >= p[1] && p[1] >= p[0],
            "samples={samples} left tip pixel x={x} should stay neutral-to-blue: {p:?}"
        );
        assert!(
            p[2] > p[0].saturating_add(30) || p[0] >= 235,
            "samples={samples} left tip pixel x={x} must not show a gray outer halo: {p:?}"
        );
        if x >= x0 + 2 {
            assert!(
                p[2] >= 220,
                "samples={samples} left tip interior pixel x={x} must not darken: {p:?}"
            );
        }
    }
    for x in x1.saturating_sub(8)..=(x1 + 2).min(239) {
        let p = ui.pixel(x, mid_y);
        assert!(
            p[2] >= p[1] && p[1] >= p[0],
            "samples={samples} right tip pixel x={x} should stay neutral-to-blue: {p:?}"
        );
        assert!(
            p[2] > p[0].saturating_add(30) || p[0] >= 235,
            "samples={samples} right tip pixel x={x} must not show a gray outer halo: {p:?}"
        );
        if x + 2 < x1 {
            assert!(
                p[2] >= 220,
                "samples={samples} right tip interior pixel x={x} must not darken: {p:?}"
            );
        }
    }
    // Check top and bottom capsule edges have no white inner ring.
    for y in (y0 + 2)..=(y0 + 6) {
        let p = ui.pixel(mid_x, y);
        assert!(
            p[0] < 40 && p[2] >= 230,
            "samples={samples} top edge y={y} must not show a white inner seam: {p:?}"
        );
    }
    for y in y1.saturating_sub(6)..=y1.saturating_sub(2) {
        let p = ui.pixel(mid_x, y);
        assert!(
            p[0] < 40 && p[2] >= 230,
            "samples={samples} bottom edge y={y} must not show a white inner seam: {p:?}"
        );
    }
}

#[test]
#[ignore = "requires a native GPU adapter for GlassProminent rim pixel checks"]
fn glass_prominent_capsule_edges_are_smooth_at_1x_and_4x() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::button::tests::glass_prominent_capsule_edges_are_smooth_at_1x_and_4x",
        || {
            check_glass_prominent_edges(4);
            check_glass_prominent_edges(1);
        },
    );
}

fn color_bounds(
    pixels: &[u8],
    width: usize,
    region: (usize, usize, usize, usize),
    predicate: impl Fn(&[u8]) -> bool,
) -> Option<(usize, usize, usize, usize)> {
    let (x0, y0, x1, y1) = region;
    let mut min_x = usize::MAX;
    let mut min_y = usize::MAX;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let idx = (y * width + x) * 4;
            if predicate(&pixels[idx..idx + 4]) {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    (min_x <= max_x && min_y <= max_y).then_some((min_x, min_y, max_x, max_y))
}

#[tessera]
fn pressed_button_symmetry_fixture(style: ButtonStyle) {
    remember(|| {
        crate::fonts::register_font_bytes(
            Some("Roboto"),
            include_bytes!("../../../assets/Roboto-Regular.ttf"),
        )
    });
    cupertino_theme()
        .idiom(CupertinoIdiom::Touch)
        .child(move || {
            boxed()
                .alignment(Alignment::Center)
                .modifier(
                    Modifier::new()
                        .fill_max_size()
                        .background(srgb(244, 244, 245)),
                )
                .children(move || {
                    button("Action")
                        .style(style)
                        .on_click(|| {})
                        .modifier(tagged("target"));
                });
        });
}

fn check_pressed_button_symmetry(style: ButtonStyle, expect_grow: bool) {
    let (vw, vh) = (320usize, 160usize);
    let mut ui = UiTest::new()
        .viewport(vw as u32, vh as u32)
        .scale_factor(2.0)
        .samples(4)
        .rendered(crate::TesseraComponents)
        .content(move || pressed_button_symmetry_fixture(style));
    let frame = ui.frames(3);
    let bounds = frame.node("target").bounds();
    let center = PxPosition::from_f32_xy(
        bounds.x.0 as f32 + bounds.width.0 as f32 * 0.5,
        bounds.y.0 as f32 + bounds.height.0 as f32 * 0.5,
    );
    let search = (0, 0, vw - 1, vh - 1);
    let is_blue = |p: &[u8]| p[2] > p[0].saturating_add(40);
    let is_white_glyph = |p: &[u8]| p[0] > 210 && p[1] > 210 && p[2] > 210;

    let measure = |pixels: &[u8]| {
        let surf = color_bounds(pixels, vw, search, is_blue)
            .unwrap_or_else(|| panic!("{style:?}: missing blue surface pixels"));
        let glyph_region = (
            surf.0 + 8,
            surf.1 + 6,
            surf.2.saturating_sub(8),
            surf.3.saturating_sub(6),
        );
        let text = color_bounds(pixels, vw, glyph_region, is_white_glyph)
            .unwrap_or_else(|| panic!("{style:?}: missing white glyph pixels inside {surf:?}"));
        (surf, text)
    };
    let rect_center =
        |b: (usize, usize, usize, usize)| ((b.0 + b.2) as f32 * 0.5, (b.1 + b.3) as f32 * 0.5);
    let rect_size =
        |b: (usize, usize, usize, usize)| ((b.2 - b.0 + 1) as f32, (b.3 - b.1 + 1) as f32);

    let (rest_surf, rest_text) = measure(&ui.read_pixels());
    ui.touch_start(1, center);
    ui.frames(12);
    let (held_surf, held_text) = measure(&ui.read_pixels());

    let (rs_w, rs_h) = rect_size(rest_surf);
    let (hs_w, hs_h) = rect_size(held_surf);
    let (rt_w, rt_h) = rect_size(rest_text);
    let (ht_w, ht_h) = rect_size(held_text);
    let (rs_cx, rs_cy) = rect_center(rest_surf);
    let (hs_cx, hs_cy) = rect_center(held_surf);
    let (rt_cx, rt_cy) = rect_center(rest_text);
    let (ht_cx, ht_cy) = rect_center(held_text);

    if expect_grow {
        assert!(
            hs_w > rs_w * 1.08 && hs_h > rs_h * 1.08,
            "{style:?} surface must grow on press: rest={rest_surf:?} ({rs_w}x{rs_h}), held={held_surf:?} ({hs_w}x{hs_h})"
        );
        assert!(
            ht_w > rt_w * 1.08 && ht_h > rt_h * 1.08,
            "{style:?} text must grow on press: rest={rest_text:?} ({rt_w}x{rt_h}), held={held_text:?} ({ht_w}x{ht_h})"
        );
        let d_left = rest_surf.0 as f32 - held_surf.0 as f32;
        let d_right = held_surf.2 as f32 - rest_surf.2 as f32;
        let d_top = rest_surf.1 as f32 - held_surf.1 as f32;
        let d_bottom = held_surf.3 as f32 - rest_surf.3 as f32;
        assert!(
            (d_left - d_right).abs() <= 2.0 && (d_top - d_bottom).abs() <= 2.0,
            "{style:?} surface growth must be symmetric: d_left={d_left}, d_right={d_right}, d_top={d_top}, d_bottom={d_bottom}"
        );
    } else {
        assert!(
            hs_w < rs_w && hs_h <= rs_h,
            "{style:?} surface must shrink on press: rest={rest_surf:?}, held={held_surf:?}"
        );
        assert!(
            ht_w <= rt_w && ht_h <= rt_h,
            "{style:?} text must shrink on press: rest={rest_text:?}, held={held_text:?}"
        );
    }
    assert!(
        (hs_cx - rs_cx).abs() <= 1.5 && (hs_cy - rs_cy).abs() <= 1.5,
        "{style:?} surface center drifted: rest=({rs_cx}, {rs_cy}), held=({hs_cx}, {hs_cy})"
    );
    assert!(
        (ht_cx - rt_cx).abs() <= 1.5 && (ht_cy - rt_cy).abs() <= 1.5,
        "{style:?} text center drifted: rest=({rt_cx}, {rt_cy}), held=({ht_cx}, {ht_cy})"
    );

    ui.touch_end(1);
    ui.frames(60);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[test]
#[ignore = "requires a native GPU adapter for pressed button scale symmetry checks"]
fn pressed_glass_and_bordered_buttons_scale_symmetrically_around_center() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::button::tests::pressed_glass_and_bordered_buttons_scale_symmetrically_around_center",
        || {
            check_pressed_button_symmetry(ButtonStyle::GlassProminent, true);
            check_pressed_button_symmetry(ButtonStyle::BorderedProminent, false);
        },
    );
}
