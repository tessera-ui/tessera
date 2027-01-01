use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    Color, Dp, KeyboardEvent, Modifier, PxPosition, State,
    accesskit::{Action, Role},
    provide_context, remember, tessera,
    testing::{TestProbe, UiTest},
    winit::{event::ElementState, keyboard::NamedKey},
};

use crate::{
    boxed::boxed,
    column::column,
    modifier::ModifierExt as _,
    pipelines::text::{command::TextConstraint, pipeline::TextData},
    spacer::spacer,
    text_edit_core::{DisplayTransform, TextStyle as EditorTextStyle, TransformedText},
};

use super::{
    super::theme::{CupertinoIdiom, TextStyle, cupertino_theme},
    BULLET, TextFieldController, apply_secure_edit, resolve_secure_bullet_style, search_field,
    secure_field, text_editor, text_field,
};

type TextFieldFixtureState = (State<bool>, State<TextFieldController>, State<u32>);
type RecordedTextFieldState = (State<Vec<String>>, State<TextFieldController>);
type BulletStyleControllers = (
    State<TextFieldController>,
    State<TextFieldController>,
    State<TextFieldController>,
);
type RigorousBulletControllers = (
    State<TextFieldController>,
    State<TextFieldController>,
    State<TextFieldController>,
    State<TextFieldController>,
    State<TextFieldController>,
    State<TextFieldController>,
);

#[tessera]
fn fixture(probe: TestProbe<Option<TextFieldFixtureState>>) {
    let enabled = remember(|| true);
    let submits = remember(|| 0);
    let controller = remember(|| {
        let mut controller = TextFieldController::new(Dp(13.0), Some(Dp(16.0)));
        controller.set_text("System settings");
        controller
    });
    probe.set(Some((enabled, controller, submits)));
    text_field()
        .controller(controller)
        .enabled(enabled.get())
        .placeholder("Enter a name")
        .accessibility_description("Text value")
        .on_submit(move || submits.set(submits.get() + 1));
}

#[test]
fn field_exposes_editable_text_semantics_and_preserves_its_value_when_disabled() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new().content(|| fixture(probe.clone()));
    ui.frame();

    let (enabled, controller, _) = probe.get().expect("fixture state");
    let (id, node) = ui.accessibility_node("Enter a name");
    assert_eq!(node.role(), Role::TextInput);
    assert_eq!(node.description(), Some("Text value"));
    assert_eq!(node.value(), Some("System settings"));
    assert!(node.supports_action(Action::Focus));
    assert!(ui.accessibility_action(id, Action::Focus));
    ui.frame();
    assert_eq!(
        controller.with(|controller| controller.text()),
        "System settings"
    );

    enabled.set(false);
    ui.frame();
    let (_, node) = ui.accessibility_node("Enter a name");
    assert!(node.is_disabled());
    assert!(!node.supports_action(Action::Focus));
    assert_eq!(node.value(), Some("System settings"));
    assert_eq!(
        controller.with(|controller| controller.text()),
        "System settings"
    );
}

#[test]
fn pointer_focus_ime_commit_and_submit_update_the_owned_editor() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new().content(|| fixture(probe.clone()));
    ui.frame();
    let (_, controller, submits) = probe.get().expect("fixture state");
    let (_, node) = ui.accessibility_node("Enter a name");
    let bounds = node.bounds().expect("field bounds");
    let center = PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    );
    ui.click_at(center);
    ui.frame();
    assert!(controller.with(|editor| editor.focus_handler().is_focused()));
    ui.inject_text("x");
    ui.frame();
    assert_eq!(
        controller.with(|editor| editor.text().len()),
        "System settings".len() + 1
    );
    assert!(controller.with(|editor| editor.text().contains('x')));
    ui.press_key(NamedKey::Enter);
    ui.inject_key_event(KeyboardEvent::named(
        NamedKey::Enter,
        ElementState::Released,
    ));
    ui.frame();
    assert_eq!(submits.get(), 1);
}

#[tessera]
fn empty_field() {
    text_field()
        .placeholder("Enter a name")
        .accessibility_label("Name");
}

#[test]
fn empty_field_keeps_placeholder_out_of_its_accessible_value() {
    let mut ui = UiTest::new().content(empty_field);
    ui.frame();
    let (_, node) = ui.accessibility_node("Name");
    assert_eq!(node.role(), Role::TextInput);
    assert_eq!(node.value(), None);
    assert!(node.supports_action(Action::Focus));
}

#[tessera]
fn read_only_field(probe: TestProbe<Option<State<TextFieldController>>>) {
    let controller = remember(|| {
        let mut controller = TextFieldController::new(Dp(13.0), Some(Dp(16.0)));
        controller.set_text("Managed value");
        controller
    });
    probe.set(Some(controller));
    text_field()
        .controller(controller)
        .read_only(true)
        .accessibility_label("Managed value");
}

#[test]
fn read_only_field_keeps_its_value_when_focused_and_given_text_input() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new().content(|| read_only_field(probe.clone()));
    ui.frame();
    let controller = probe.get().expect("fixture state");
    let (_, node) = ui.accessibility_node("Managed value");
    let bounds = node.bounds().expect("field bounds");
    ui.click_at(PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    ));
    ui.frame();
    assert!(controller.with(|editor| editor.focus_handler().is_focused()));
    ui.inject_text(" changed");
    ui.frame();
    assert_eq!(controller.with(|editor| editor.text()), "Managed value");
    assert_eq!(
        ui.accessibility_node("Managed value").1.value(),
        Some("Managed value")
    );
}

#[test]
fn secure_edits_map_bullet_changes_back_onto_the_real_text() {
    let b = |count: usize| std::iter::repeat_n(BULLET, count).collect::<String>();
    assert_eq!(
        apply_secure_edit("pas", &b(3), &format!("{}s", b(3)), (3, 3)),
        "pass"
    );
    assert_eq!(
        apply_secure_edit("pass", &b(4), &format!("{}X{}", b(2), b(2)), (2, 2)),
        "paXss",
        "typing in the middle"
    );
    assert_eq!(
        apply_secure_edit("pass", &b(4), &b(3), (4, 4)),
        "pas",
        "backspace at the end"
    );
    assert_eq!(
        apply_secure_edit("pass", &b(4), &b(3), (2, 2)),
        "pss",
        "backspace in the middle"
    );
    assert_eq!(
        apply_secure_edit("pass", &b(4), &b(2), (1, 3)),
        "ps",
        "deleting a selection"
    );
    assert_eq!(
        apply_secure_edit("secret", &b(6), &format!("{}new{}", b(2), b(1)), (2, 5)),
        "senewt",
        "replacing a selection with pasted text"
    );
}

#[tessera]
fn secure_fixture(probe: TestProbe<Option<State<Vec<String>>>>) {
    let values = remember(Vec::new);
    probe.set(Some(values));
    secure_field()
        .placeholder("Password")
        .on_change(move |value: String| {
            values.with_mut(|values| values.push(value.clone()));
            value
        });
}

fn focus_center(ui: &mut UiTest, label: &str) {
    let bounds = ui
        .accessibility_node(label)
        .1
        .bounds()
        .expect("field bounds");
    ui.click_at(PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    ));
    ui.frame();
}

#[test]
fn secure_fields_report_real_text_but_show_and_publish_only_bullets() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(300, 80)
        .content(|| secure_fixture(probe.clone()));
    ui.frame();
    let values = probe.get().expect("fixture state");
    focus_center(&mut ui, "Password");
    ui.inject_text("pa");
    ui.frame();
    ui.inject_text("ss");
    ui.frame();
    assert_eq!(values.get().last().map(String::as_str), Some("pass"));
    ui.press_key(NamedKey::Backspace);
    ui.frame();
    assert_eq!(values.get().last().map(String::as_str), Some("pas"));
    let (_, node) = ui.accessibility_node("Password");
    assert_eq!(node.role(), Role::PasswordInput);
    assert!(
        node.value().is_none_or(|value| !value.contains('p')),
        "the secret is never published"
    );
}

#[tessera]
fn prepopulated_secure_fixture(probe: TestProbe<Option<RecordedTextFieldState>>) {
    let values = remember(Vec::new);
    let controller = remember(|| {
        let mut controller = TextFieldController::new(Dp(13.0), Some(Dp(16.0)));
        controller.set_text("hunter2-liquid-glass");
        controller
    });
    probe.set(Some((values, controller)));
    column().children(move || {
        cupertino_theme()
            .idiom(CupertinoIdiom::Touch)
            .child(move || {
                secure_field()
                    .placeholder("Signing Token")
                    .controller(controller)
                    .on_change(move |value: String| {
                        values.with_mut(|values| values.push(value.clone()));
                        value
                    });
            });
    });
}

#[test]
fn prepopulated_secure_field_masks_initial_secret_and_uses_touch_metrics() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 80)
        .content(|| prepopulated_secure_fixture(probe.clone()));
    ui.frame();
    let (values, controller) = probe.get().expect("fixture state");
    assert_eq!(
        controller.with(|editor| editor.text()),
        std::iter::repeat_n(BULLET, "hunter2-liquid-glass".chars().count()).collect::<String>()
    );
    let (id, node) = ui.accessibility_node("Signing Token");
    assert_eq!(node.role(), Role::PasswordInput);
    assert!(node.value().is_none());
    let bounds = node.bounds().expect("touch field bounds");
    assert!((bounds.y1 - bounds.y0 - 34.0).abs() < 1.0);

    assert!(ui.accessibility_action(id, Action::Focus));
    ui.frame();
    ui.press_key(NamedKey::End);
    ui.frame();
    ui.press_key(NamedKey::Backspace);
    ui.frame();
    assert_eq!(
        values.get().last().map(String::as_str),
        Some("hunter2-liquid-glas")
    );
}

#[tessera]
fn search_fixture(probe: TestProbe<Option<RecordedTextFieldState>>) {
    let values = remember(Vec::new);
    let controller = remember(|| TextFieldController::new(Dp(13.0), Some(Dp(16.0))));
    probe.set(Some((values, controller)));
    search_field()
        .controller(controller)
        .modifier(Modifier::new())
        .on_change(move |value: String| {
            values.with_mut(|values| values.push(value.clone()));
            value
        });
}

#[test]
fn the_search_clear_button_empties_the_query() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(300, 80)
        .content(|| search_fixture(probe.clone()));
    ui.frame();
    let (values, controller) = probe.get().expect("fixture state");
    assert!(
        ui.inspect_accessibility()
            .expect("published semantics")
            .find("Clear text", Role::Button)
            .is_none(),
        "empty search fields hide the clear button"
    );

    focus_center(&mut ui, "Search");
    ui.inject_text("tessera");
    ui.frames(2);
    assert_eq!(
        controller.with(|editor| editor.text().to_string()),
        "tessera"
    );
    let (_, clear_node) = ui.accessibility_node("Clear text");
    assert_eq!(clear_node.role(), Role::Button);
    assert!(clear_node.supports_action(Action::Click));

    let bounds = ui
        .accessibility_node("Search")
        .1
        .bounds()
        .expect("field bounds");
    ui.click_at(PxPosition::from_f32_xy(
        (bounds.x1 - 10.0) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    ));
    ui.frames(2);
    assert_eq!(controller.with(|editor| editor.text().to_string()), "");
    assert_eq!(values.get().last().map(String::as_str), Some(""));

    ui.inject_text("cupertino");
    ui.frames(2);
    let (clear_id, _) = ui.accessibility_node("Clear text");
    assert!(ui.accessibility_action(clear_id, Action::Click));
    ui.frames(2);
    assert_eq!(controller.with(|editor| editor.text().to_string()), "");
}

#[tessera]
fn editor_fixture(probe: TestProbe<Option<State<TextFieldController>>>) {
    let controller = remember(|| TextFieldController::new(Dp(13.0), Some(Dp(16.0))));
    probe.set(Some(controller));
    text_editor()
        .controller(controller)
        .accessibility_label("Notes");
}

#[test]
fn text_editors_take_several_lines() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(300, 200)
        .content(|| editor_fixture(probe.clone()));
    ui.frame();
    let controller = probe.get().expect("fixture state");
    let bounds = ui
        .accessibility_node("Notes")
        .1
        .bounds()
        .expect("editor bounds");
    assert!(bounds.y1 - bounds.y0 >= 84.0);
    focus_center(&mut ui, "Notes");
    ui.inject_text("first");
    ui.frame();
    ui.press_key(NamedKey::Enter);
    ui.frame();
    ui.inject_text("second");
    ui.frame();
    assert_eq!(
        controller.with(|editor| editor.text().to_string()),
        "first\nsecond"
    );
}

#[tessera]
fn bullet_style_fixture(probe: TestProbe<Option<BulletStyleControllers>>) {
    let touch_secure = remember(|| TextFieldController::new(Dp(17.0), Some(Dp(22.0))));
    let desktop_secure = remember(|| TextFieldController::new(Dp(13.0), Some(Dp(16.0))));
    let plain = remember(|| TextFieldController::new(Dp(17.0), Some(Dp(22.0))));
    probe.set(Some((touch_secure, desktop_secure, plain)));
    column().children(move || {
        cupertino_theme()
            .idiom(CupertinoIdiom::Touch)
            .child(move || {
                secure_field()
                    .controller(touch_secure)
                    .accessibility_label("Touch secure");
                text_field().controller(plain).accessibility_label("Plain");
            });
        cupertino_theme()
            .idiom(CupertinoIdiom::Desktop)
            .child(move || {
                secure_field()
                    .controller(desktop_secure)
                    .accessibility_label("Desktop secure");
            });
    });
}

#[test]
fn secure_fields_configure_apple_proportioned_bullet_styles() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 140)
        .content(|| bullet_style_fixture(probe.clone()));
    ui.frame();
    let (touch_secure, desktop_secure, plain) = probe.get().expect("bullet controllers");
    let touch_bullet = touch_secure
        .with(|editor| editor.secure_bullet_style())
        .expect("touch secure bullet style");
    assert_eq!(touch_bullet.bullet, BULLET);
    assert!(
        (touch_bullet.diameter.0 - 7.15).abs() < 0.05,
        "unexpected touch bullet diameter: {}",
        touch_bullet.diameter.0
    );
    let desktop_bullet = desktop_secure
        .with(|editor| editor.secure_bullet_style())
        .expect("desktop secure bullet style");
    assert_eq!(desktop_bullet.bullet, BULLET);
    assert!(
        (desktop_bullet.diameter.0 - 13.0 * (7.15 / 17.0)).abs() < 0.05,
        "unexpected desktop bullet diameter: {}",
        desktop_bullet.diameter.0
    );
    assert!(plain.with(|editor| editor.secure_bullet_style()).is_none());
}

#[tessera]
fn gpu_secure_dots_fixture() {
    boxed().children(|| {
        spacer().modifier(
            Modifier::new()
                .size(Dp(260.0), Dp(80.0))
                .background(Color::WHITE),
        );
        cupertino_theme().idiom(CupertinoIdiom::Touch).child(|| {
            secure_field()
                .initial_text("0123456789")
                .accessibility_label("Token")
                .modifier(Modifier::new().offset(Dp(20.0), Dp(20.0)).width(Dp(220.0)));
        });
    });
}

#[test]
#[ignore = "requires a native GPU adapter"]
fn secure_field_renders_circular_dots_matching_apple_diameter_and_pitch() {
    let mut ui = UiTest::new()
        .viewport(520, 160)
        .scale_factor(2.0)
        .samples(4)
        .rendered(crate::TesseraComponents)
        .content(gpu_secure_dots_fixture);
    ui.frames(3);
    // Scan interior of the field (x in 24..236 pt, y in 23..51 pt at 2x scale).
    let (x0, x1) = (48_u32, 472_u32);
    let (y0, y1) = (46_u32, 102_u32);
    let col_dark: Vec<bool> = (x0..x1)
        .map(|x| {
            (y0..y1).any(|y| {
                let p = ui.pixel(x, y);
                let lum = (u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3;
                lum < 140
            })
        })
        .collect();
    let mut runs = Vec::new();
    let mut start = None;
    for (idx, active) in col_dark.iter().copied().enumerate() {
        match (active, start) {
            (true, None) => start = Some(x0 + idx as u32),
            (false, Some(s)) => {
                runs.push((s, x0 + idx as u32 - 1));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        runs.push((s, x1 - 1));
    }
    assert_eq!(runs.len(), 10, "expected 10 password dots, found {runs:?}");
    let mut centers = Vec::with_capacity(runs.len());
    for (rx0, rx1) in runs {
        let mut min_y = u32::MAX;
        let mut max_y = 0_u32;
        for y in y0..y1 {
            for x in rx0..=rx1 {
                let p = ui.pixel(x, y);
                let lum = (u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3;
                if lum < 140 {
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        let w_pt = f64::from(rx1 - rx0 + 1) / 2.0;
        let h_pt = f64::from(max_y - min_y + 1) / 2.0;
        assert!(
            (6.6..=7.7).contains(&w_pt) && (6.6..=7.7).contains(&h_pt),
            "dot bbox out of range: {w_pt:.2}x{h_pt:.2} pt"
        );
        assert!(
            (w_pt - h_pt).abs() <= 0.5,
            "dot must be circular: {w_pt:.2}x{h_pt:.2} pt"
        );
        centers.push(f64::from(rx0 + rx1) * 0.25);
    }
    let avg_pitch: f64 = centers
        .windows(2)
        .map(|pair| pair[1] - pair[0])
        .sum::<f64>()
        / (centers.len() - 1) as f64;
    assert!(
        (9.8..=10.7).contains(&avg_pitch),
        "unexpected dot pitch: {avg_pitch:.2} pt"
    );
}

#[tessera]
fn rigorous_bullets_fixture(probe: TestProbe<Option<RigorousBulletControllers>>) {
    let mono_secure = remember(|| {
        let mut c = TextFieldController::new(Dp(15.0), Some(Dp(20.0)));
        c.set_text("01234567");
        c
    });
    let mono_plain = remember(|| {
        let mut c = TextFieldController::new(Dp(15.0), Some(Dp(20.0)));
        c.set_text("01234567");
        c
    });
    let single_dot = remember(|| {
        let mut c = TextFieldController::new(Dp(17.0), Some(Dp(22.0)));
        c.set_text("x");
        c
    });
    let four_dots = remember(|| {
        let mut c = TextFieldController::new(Dp(17.0), Some(Dp(22.0)));
        c.set_text("xxxx");
        c
    });
    let reveal_w = DisplayTransform::new(|raw: String| {
        let mut chars: Vec<char> = raw.chars().collect();
        if let Some(last) = chars.last_mut() {
            *last = 'W';
        }
        TransformedText::from_strings(&raw, chars.into_iter().collect())
    });
    let append_ab = DisplayTransform::new(|raw: String| {
        let shown = format!("{raw}AB");
        TransformedText::from_strings(&raw, shown)
    });
    let mixed_reveal = remember(|| {
        let mut c = TextFieldController::new(Dp(17.0), Some(Dp(22.0)));
        c.set_text("0123");
        c.set_display_transform(Some(reveal_w));
        c
    });
    let mixed_pair = remember(|| {
        let mut c = TextFieldController::new(Dp(17.0), Some(Dp(22.0)));
        c.set_text("012");
        c.set_display_transform(Some(append_ab));
        c
    });
    probe.set(Some((
        mono_secure,
        mono_plain,
        single_dot,
        four_dots,
        mixed_reveal,
        mixed_pair,
    )));

    let mono_style = TextStyle {
        font_family: Some("monospace"),
        font_size: Dp(15.0),
        line_height: Dp(20.0),
        ..TextStyle::body()
    };
    column().children(move || {
        cupertino_theme()
            .idiom(CupertinoIdiom::Touch)
            .child(move || {
                provide_context(mono_style, move || {
                    secure_field()
                        .initial_text("01234567")
                        .controller(mono_secure)
                        .accessibility_label("Mono secure");
                    text_field()
                        .initial_text("01234567")
                        .controller(mono_plain)
                        .accessibility_label("Mono plain");
                });
                secure_field()
                    .initial_text("x")
                    .controller(single_dot)
                    .accessibility_label("Single dot");
                secure_field()
                    .initial_text("xxxx")
                    .controller(four_dots)
                    .accessibility_label("Four dots");
                secure_field()
                    .initial_text("0123")
                    .controller(mixed_reveal)
                    .accessibility_label("Mixed reveal");
                secure_field()
                    .initial_text("012")
                    .controller(mixed_pair)
                    .accessibility_label("Mixed pair");
            });
    });
}

#[test]
fn secure_bullets_preserve_monospace_pitch_scale_with_weight_and_keep_single_dot_stable() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(420, 320)
        .content(|| rigorous_bullets_fixture(probe.clone()));
    ui.frames(2);
    let (mono_secure, mono_plain, single_dot, four_dots, mixed_reveal, mixed_pair) =
        probe.get().expect("rigorous bullet controllers");

    // Weight scaling and negative-tracking collision clamping.
    let base_style = EditorTextStyle {
        font_size: Dp(17.0),
        line_height: Some(Dp(22.0)),
        font_weight: 400,
        letter_spacing: Dp::ZERO,
        font_family: Some(".SF NS"),
    };
    let light = resolve_secure_bullet_style(EditorTextStyle {
        font_weight: 300,
        ..base_style
    });
    let regular = resolve_secure_bullet_style(base_style);
    let bold = resolve_secure_bullet_style(EditorTextStyle {
        font_weight: 700,
        ..base_style
    });
    assert!(
        light.diameter.0 < regular.diameter.0 && regular.diameter.0 < bold.diameter.0,
        "expected bullet diameter to grow with weight: light={} regular={} bold={}",
        light.diameter.0,
        regular.diameter.0,
        bold.diameter.0
    );
    assert!(
        (regular.diameter.0 - 7.15).abs() < 0.05,
        "unexpected regular bullet diameter: {}",
        regular.diameter.0
    );
    let tight = resolve_secure_bullet_style(EditorTextStyle {
        letter_spacing: Dp(-5.0),
        ..base_style
    });
    let tight_pitch = 17.0 * (10.26 / 17.0) - 5.0;
    assert!(
        tight.diameter.0 <= tight_pitch * 0.82 + 1e-6,
        "negative tracking must clamp bullet diameter: {} vs pitch {}",
        tight.diameter.0,
        tight_pitch
    );

    // Explicit monospace font preserves 1ch column alignment.
    let mono_bullet = mono_secure
        .with(|editor| editor.secure_bullet_style())
        .expect("mono secure bullet style");
    assert!(
        mono_bullet.tracking.is_none(),
        "monospace secure field must not override glyph tracking: {mono_bullet:?}"
    );
    let mono_secure_w = mono_secure
        .with(|editor| editor.current_text_data())
        .expect("mono secure text data")
        .measure_info()
        .size[0];
    let mono_plain_w = mono_plain
        .with(|editor| editor.current_text_data())
        .expect("mono plain text data")
        .measure_info()
        .size[0];
    assert!(mono_secure_w > 0, "mono secure text width must be positive");
    assert_eq!(
        mono_secure_w, mono_plain_w,
        "8-char monospace secure field must match plain monospace width"
    );

    // Single-dot center stability and caret clearance.
    let (single_centers, single_has_visible) = single_dot
        .with(|editor| editor.current_text_data())
        .expect("single dot text data")
        .masked_bullet_centers_px();
    let (four_centers, four_has_visible) = four_dots
        .with(|editor| editor.current_text_data())
        .expect("four dots text data")
        .masked_bullet_centers_px();
    assert!(!single_has_visible && !four_has_visible);
    assert_eq!(single_centers.len(), 1);
    assert_eq!(four_centers.len(), 4);
    assert!(
        (single_centers[0].0 - four_centers[0].0).abs() <= 0.01,
        "single-dot center x must match multi-dot dot #0: {} vs {}",
        single_centers[0].0,
        four_centers[0].0
    );
    focus_center(&mut ui, "Single dot");
    ui.press_key(NamedKey::End);
    ui.frame();
    let caret_x = single_dot
        .with(|editor| editor.cursor_rect())
        .expect("single dot caret rect")
        .x
        .to_f32();
    assert!(
        caret_x >= 9.5,
        "caret after single dot must clear the 7.15pt dot, got x={caret_x}"
    );

    // Mixed bullet + revealed plaintext keeps geometric bullet centers and natural plaintext advance.
    let (mixed_centers, mixed_has_visible) = mixed_reveal
        .with(|editor| editor.current_text_data())
        .expect("mixed reveal text data")
        .masked_bullet_centers_px();
    assert!(mixed_has_visible, "mixed reveal must keep visible glyphs");
    assert_eq!(mixed_centers.len(), 3, "expected 3 masked bullet centers");
    let mixed_pitch = mixed_centers[1].0 - mixed_centers[0].0;
    assert!(
        (mixed_pitch - 10.26).abs() <= 0.25,
        "unexpected mixed bullet pitch: {mixed_pitch}"
    );

    let ab_natural_w = TextData::shape(
        "AB".into(),
        Color::BLACK,
        mixed_pair.with(|editor| editor.buffer().format().with_bullet_mask(None)),
        TextConstraint::default(),
    )
    .measure_info()
    .size[0];
    let mixed_pair_w = mixed_pair
        .with(|editor| editor.current_text_data())
        .expect("mixed pair text data")
        .measure_info()
        .size[0];
    let (pair_centers, pair_has_visible) = mixed_pair
        .with(|editor| editor.current_text_data())
        .expect("mixed pair text data")
        .masked_bullet_centers_px();
    assert!(pair_has_visible);
    assert_eq!(pair_centers.len(), 3);
    let expected_bullets_end = pair_centers[2].0 + (pair_centers[1].0 - pair_centers[0].0) * 0.5;
    let ab_span_w = mixed_pair_w as f32 - expected_bullets_end;
    assert!(
        (ab_span_w - ab_natural_w as f32).abs() <= 1.5,
        "plaintext tail advance must stay unaffected by bullet tracking: got {ab_span_w:.2} vs natural {ab_natural_w}"
    );
}

#[tessera]
fn gpu_mixed_reveal_fixture() {
    let reveal_h = DisplayTransform::new(|raw: String| {
        let mut chars: Vec<char> = raw.chars().collect();
        if let Some(last) = chars.last_mut() {
            *last = 'H';
        }
        TransformedText::from_strings(&raw, chars.into_iter().collect())
    });
    let controller = remember(|| {
        let mut c = TextFieldController::new(Dp(17.0), Some(Dp(22.0)));
        c.set_text("0123");
        c.set_display_transform(Some(reveal_h));
        c
    });
    boxed().children(move || {
        spacer().modifier(
            Modifier::new()
                .size(Dp(260.0), Dp(80.0))
                .background(Color::WHITE),
        );
        cupertino_theme()
            .idiom(CupertinoIdiom::Touch)
            .child(move || {
                secure_field()
                    .initial_text("0123")
                    .controller(controller)
                    .accessibility_label("Mixed token")
                    .modifier(Modifier::new().offset(Dp(20.0), Dp(20.0)).width(Dp(220.0)));
            });
    });
}

#[test]
#[ignore = "requires a native GPU adapter"]
fn secure_field_mixed_reveal_renders_geometric_dots_beside_visible_character() {
    let mut ui = UiTest::new()
        .viewport(520, 160)
        .scale_factor(2.0)
        .samples(4)
        .rendered(crate::TesseraComponents)
        .content(gpu_mixed_reveal_fixture);
    ui.frames(3);
    let (x0, x1) = (48_u32, 472_u32);
    let (y0, y1) = (46_u32, 102_u32);
    let col_dark: Vec<bool> = (x0..x1)
        .map(|x| {
            (y0..y1).any(|y| {
                let p = ui.pixel(x, y);
                let lum = (u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3;
                lum < 140
            })
        })
        .collect();
    let mut runs = Vec::new();
    let mut start = None;
    for (idx, active) in col_dark.iter().copied().enumerate() {
        match (active, start) {
            (true, None) => start = Some(x0 + idx as u32),
            (false, Some(s)) => {
                runs.push((s, x0 + idx as u32 - 1));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        runs.push((s, x1 - 1));
    }
    assert_eq!(runs.len(), 4, "expected 3 dots + 1 'H', found {runs:?}");
    let mut dot_centers = Vec::with_capacity(3);
    for (idx, (rx0, rx1)) in runs.into_iter().enumerate() {
        let mut min_y = u32::MAX;
        let mut max_y = 0_u32;
        for y in y0..y1 {
            for x in rx0..=rx1 {
                let p = ui.pixel(x, y);
                let lum = (u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3;
                if lum < 140 {
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        let w_pt = f64::from(rx1 - rx0 + 1) / 2.0;
        let h_pt = f64::from(max_y - min_y + 1) / 2.0;
        if idx < 3 {
            assert!(
                (6.6..=7.7).contains(&w_pt) && (6.6..=7.7).contains(&h_pt),
                "bullet #{idx} bbox out of range: {w_pt:.2}x{h_pt:.2} pt"
            );
            assert!(
                (w_pt - h_pt).abs() <= 0.5,
                "bullet #{idx} must stay circular: {w_pt:.2}x{h_pt:.2} pt"
            );
            dot_centers.push(f64::from(rx0 + rx1) * 0.25);
        } else {
            assert!(
                h_pt >= 10.5,
                "revealed character 'H' must render at full glyph height, got {w_pt:.2}x{h_pt:.2} pt"
            );
        }
    }
    let avg_pitch = (dot_centers[2] - dot_centers[0]) * 0.5;
    assert!(
        (9.8..=10.7).contains(&avg_pitch),
        "unexpected mixed dot pitch: {avg_pitch:.2} pt"
    );
}

#[test]
fn remote_keyboard_and_accessibility_actions_update_cupertino_fields() {
    use tessera_ui::{
        accesskit::{ActionData, ActionRequest, TreeId},
        winit::keyboard::{Key, KeyLocation, NativeKey, NativeKeyCode, PhysicalKey},
    };

    #[derive(Clone, Default, PartialEq)]
    struct RemoteCupertinoProbe {
        text_controller: TestProbe<Option<State<TextFieldController>>>,
        secret_controller: TestProbe<Option<State<TextFieldController>>>,
        secret_value: TestProbe<String>,
        submits: TestProbe<usize>,
    }

    #[tessera]
    fn remote_cupertino_fixture(probe: RemoteCupertinoProbe) {
        let text_controller = remember(|| TextFieldController::new(Dp(13.0), Some(Dp(16.0))));
        let secret_controller = remember(|| {
            let mut controller = TextFieldController::new(Dp(13.0), Some(Dp(16.0)));
            controller.set_text("secret");
            controller
        });
        probe.text_controller.set(Some(text_controller));
        probe.secret_controller.set(Some(secret_controller));
        let submits = probe.submits.clone();
        let secret_value = probe.secret_value.clone();
        column().children(move || {
            let submits = submits.clone();
            let secret_value = secret_value.clone();
            text_field()
                .controller(text_controller)
                .accessibility_label("Cupertino remote field")
                .on_submit(move || submits.with_mut(|count| *count += 1));
            secure_field()
                .controller(secret_controller)
                .accessibility_label("Cupertino remote secret")
                .on_change(move |value| {
                    secret_value.set(value.clone());
                    value
                });
        });
    }

    let probe = RemoteCupertinoProbe::default();
    let fixture_probe = probe.clone();
    let mut ui = UiTest::new().content(move || remote_cupertino_fixture(fixture_probe.clone()));
    ui.frames(2);
    let text_controller = probe.text_controller.get().expect("text controller");
    let secret_controller = probe.secret_controller.get().expect("secret controller");

    ui.run(|| text_controller.with(|c| c.request_focus()));
    ui.frames(2);

    let packet = |text: &str| KeyboardEvent {
        physical_key: PhysicalKey::Unidentified(NativeKeyCode::Unidentified),
        logical_key: Key::Unidentified(NativeKey::Windows(0xE7)),
        text: Some(text.to_string()),
        location: KeyLocation::Standard,
        state: ElementState::Pressed,
        repeat: false,
    };
    ui.inject_key_event(packet("remote"));
    ui.inject_key_event(packet("\r"));
    ui.frames(2);
    assert_eq!(text_controller.with(|c| c.text()), "remote");
    assert_eq!(probe.submits.get(), 1);

    let (field_id, field_node) = ui.accessibility_node("Cupertino remote field");
    assert!(field_node.supports_action(Action::SetValue));
    assert!(field_node.supports_action(Action::ReplaceSelectedText));
    assert!(ui.dispatch_accessibility_action(ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node: field_id,
        data: Some(ActionData::Value("alpha\nbeta".into())),
    }));
    ui.frames(2);
    assert_eq!(text_controller.with(|c| c.text()), "alphabeta");

    text_controller.with_mut(|c| c.set_selection_range(5..9));
    assert!(ui.dispatch_accessibility_action(ActionRequest {
        action: Action::ReplaceSelectedText,
        target_tree: TreeId::ROOT,
        target_node: field_id,
        data: Some(ActionData::Value("!".into())),
    }));
    ui.frames(2);
    assert_eq!(text_controller.with(|c| c.text()), "alpha!");

    let (secret_id, secret_node) = ui.accessibility_node("Cupertino remote secret");
    assert!(secret_node.supports_action(Action::SetValue));
    assert_eq!(secret_controller.with(|c| c.text().chars().count()), 6);
    secret_controller.with_mut(|c| c.set_cursor_offset(BULLET.len_utf8() * 2));
    ui.frames(2);
    assert!(ui.dispatch_accessibility_action(ActionRequest {
        action: Action::SetValue,
        target_tree: TreeId::ROOT,
        target_node: secret_id,
        data: Some(ActionData::Value("".into())),
    }));
    ui.frames(2);
    assert_eq!(secret_controller.with(|c| c.text()), "");
    assert_eq!(probe.secret_value.get(), "");
}

fn has_menu_item(ui: &UiTest, label: &str) -> bool {
    ui.accessibility_snapshot()
        .expect("accessibility snapshot")
        .nodes
        .iter()
        .any(|(_, node)| node.role() == Role::MenuItem && node.label() == Some(label))
}

fn has_any_menu_item(ui: &UiTest) -> bool {
    ui.accessibility_snapshot()
        .expect("accessibility snapshot")
        .nodes
        .iter()
        .any(|(_, node)| node.role() == Role::MenuItem)
}

fn has_placed_component(ui: &UiTest, name: &str) -> bool {
    ui.inspect_components()
        .nodes()
        .iter()
        .any(|node| node.name() == name && node.layout_coordinates().is_some())
}

fn click_menu_item(ui: &mut UiTest, label: &str) {
    let (id, _) = ui.accessibility_node(label);
    assert!(ui.accessibility_action(id, Action::Click));
    ui.frames(2);
}

#[tessera]
fn cupertino_ctx_body(
    controller: State<TextFieldController>,
    label: String,
    read_only: bool,
    centered: bool,
) {
    if centered {
        boxed()
            .modifier(Modifier::new().fill_max_size())
            .alignment(crate::alignment::Alignment::Center)
            .children(move || {
                text_field()
                    .controller(controller)
                    .read_only(read_only)
                    .accessibility_label(label.clone());
            });
    } else {
        boxed()
            .modifier(Modifier::new().fill_max_size())
            .children(move || {
                text_field()
                    .controller(controller)
                    .read_only(read_only)
                    .accessibility_label(label.clone());
            });
    }
}

#[tessera]
fn cupertino_ctx_fixture(
    probe: TestProbe<Option<State<TextFieldController>>>,
    initial: String,
    label: String,
    read_only: bool,
    touch_idiom: bool,
    centered: bool,
) {
    let controller = remember(|| {
        let mut c = TextFieldController::new(Dp(17.0), Some(Dp(22.0)));
        c.set_text(&initial);
        c
    });
    probe.set(Some(controller));
    if touch_idiom {
        provide_context(CupertinoIdiom::Touch, move || {
            cupertino_ctx_body(controller, label.clone(), read_only, centered);
        });
    } else {
        cupertino_ctx_body(controller, label, read_only, centered);
    }
}

#[tessera]
fn cupertino_secure_ctx_fixture(
    probe: TestProbe<Option<State<TextFieldController>>>,
    secret_probe: TestProbe<String>,
) {
    let controller = remember(|| TextFieldController::new(Dp(13.0), Some(Dp(16.0))));
    probe.set(Some(controller));
    secure_field()
        .controller(controller)
        .initial_text("topsecret")
        .accessibility_label("Cupertino secret ctx")
        .on_change(move |value| {
            secret_probe.set(value.clone());
            value
        });
}

#[tessera]
fn cupertino_search_and_editor_fixture(
    search_probe: TestProbe<Option<State<TextFieldController>>>,
    editor_probe: TestProbe<Option<State<TextFieldController>>>,
) {
    let search = remember(|| {
        let mut c = TextFieldController::new(Dp(13.0), Some(Dp(16.0)));
        c.set_text("query");
        c
    });
    let editor = remember(|| {
        let mut c = TextFieldController::new(Dp(13.0), Some(Dp(16.0)));
        c.set_text("line one\nline two");
        c
    });
    search_probe.set(Some(search));
    editor_probe.set(Some(editor));
    column().children(move || {
        search_field()
            .controller(search)
            .accessibility_label("Cupertino search ctx");
        text_editor()
            .controller(editor)
            .accessibility_label("Cupertino editor ctx");
    });
}

#[test]
fn right_click_opens_cupertino_context_menu_selects_all_preserves_focus_and_dismisses_outside() {
    use tessera_ui::{MOUSE_POINTER_ID, PressKeyEventType};

    let controller_probe = TestProbe::default();
    let probe = controller_probe.clone();
    let mut ui = UiTest::new().viewport(420, 260).content(move || {
        cupertino_ctx_fixture(
            probe.clone(),
            "hello cupertino".to_string(),
            "Cupertino ctx field".to_string(),
            false,
            false,
            false,
        );
    });
    ui.frames(2);
    let controller = controller_probe.get().expect("controller");
    let (_, node) = ui.accessibility_node("Cupertino ctx field");
    let bounds = node.bounds().expect("field bounds");
    let center = PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    );

    ui.pointer_press(MOUSE_POINTER_ID, center, PressKeyEventType::Right);
    ui.frames(1);
    ui.pointer_release(MOUSE_POINTER_ID, center, PressKeyEventType::Right);
    ui.frames(2);

    assert!(controller.with(|c| c.focus_handler().is_focused()));
    assert!(has_menu_item(&ui, "Cut"));
    assert!(has_menu_item(&ui, "Copy"));
    assert!(has_menu_item(&ui, "Paste"));
    assert!(has_menu_item(&ui, "Select All"));

    click_menu_item(&mut ui, "Select All");
    assert_eq!(
        controller.with(|c| c.selected_text()),
        Some("hello cupertino".to_string())
    );
    assert!(controller.with(|c| c.focus_handler().is_focused()));

    ui.pointer_press(MOUSE_POINTER_ID, center, PressKeyEventType::Right);
    ui.frames(1);
    ui.pointer_release(MOUSE_POINTER_ID, center, PressKeyEventType::Right);
    ui.frames(2);
    assert!(has_any_menu_item(&ui));

    let outside = PxPosition::from_f32_xy(380.0, 220.0);
    ui.pointer_press(MOUSE_POINTER_ID, outside, PressKeyEventType::Left);
    ui.frames(1);
    ui.pointer_release(MOUSE_POINTER_ID, outside, PressKeyEventType::Left);
    for _ in 0..15 {
        ui.advance(std::time::Duration::from_millis(20));
    }
    assert!(!has_any_menu_item(&ui));
}

#[test]
fn context_menu_keyboard_shortcuts_open_cupertino_menu() {
    use tessera_ui::winit::keyboard::{Key, KeyLocation, PhysicalKey};

    let controller_probe = TestProbe::default();
    let probe = controller_probe.clone();
    let mut ui = UiTest::new().viewport(420, 260).content(move || {
        cupertino_ctx_fixture(
            probe.clone(),
            "keyboard menu".to_string(),
            "Cupertino kb menu".to_string(),
            false,
            false,
            false,
        );
    });
    ui.frames(2);
    let controller = controller_probe.get().expect("controller");
    ui.run(|| controller.with(|c| c.request_focus()));
    ui.frames(2);

    ui.inject_key_event(KeyboardEvent {
        physical_key: PhysicalKey::Code(tessera_ui::winit::keyboard::KeyCode::ContextMenu),
        logical_key: Key::Named(NamedKey::ContextMenu),
        text: None,
        location: KeyLocation::Standard,
        state: ElementState::Pressed,
        repeat: false,
    });
    ui.frames(2);
    assert!(has_menu_item(&ui, "Select All"));
    assert!(controller.with(|c| c.focus_handler().is_focused()));
}

#[test]
fn touch_long_press_selects_word_shows_magnifier_then_opens_menu_and_handles_on_release() {
    let controller_probe = TestProbe::default();
    let probe = controller_probe.clone();
    let mut ui = UiTest::new().viewport(400, 260).content(move || {
        cupertino_ctx_fixture(
            probe.clone(),
            "alpha beta gamma".to_string(),
            "Cupertino touch field".to_string(),
            false,
            true,
            true,
        );
    });
    ui.frames(2);
    let controller = controller_probe.get().expect("controller");
    let editor_bounds = ui.node("text_edit_core").bounds();
    let alpha_rect = controller
        .with(|c| c.visual_cursor_for_offset(2))
        .expect("caret inside alpha");
    let alpha_pt = PxPosition::from_f32_xy(
        editor_bounds.x.to_f32() + alpha_rect.x.to_f32(),
        editor_bounds.y.to_f32() + alpha_rect.y.to_f32() + alpha_rect.height.to_f32() * 0.5,
    );

    ui.touch_start(1, alpha_pt);
    for _ in 0..2 {
        ui.advance(std::time::Duration::from_millis(200));
    }
    assert!(!has_placed_component(
        &ui,
        "cupertino_touch_magnifier_popup"
    ));
    for _ in 0..2 {
        ui.advance(std::time::Duration::from_millis(200));
    }

    assert_eq!(
        controller.with(|c| c.selected_text()),
        Some("alpha".to_string())
    );
    assert!(has_placed_component(&ui, "cupertino_touch_magnifier_popup"));
    assert!(has_placed_component(
        &ui,
        "cupertino_touch_selection_handle_popup"
    ));
    assert!(!has_any_menu_item(&ui));

    ui.touch_end(1);
    ui.frames(3);
    assert!(!has_placed_component(
        &ui,
        "cupertino_touch_magnifier_popup"
    ));
    assert!(has_placed_component(
        &ui,
        "cupertino_touch_selection_handle_popup"
    ));
    assert!(has_menu_item(&ui, "Copy"));
}

#[test]
fn touch_handle_drag_updates_selection_and_activates_magnifier() {
    let controller_probe = TestProbe::default();
    let probe = controller_probe.clone();
    let mut ui = UiTest::new().viewport(400, 260).content(move || {
        cupertino_ctx_fixture(
            probe.clone(),
            "alpha beta gamma".to_string(),
            "Cupertino drag handle field".to_string(),
            false,
            true,
            true,
        );
    });
    ui.frames(2);
    let controller = controller_probe.get().expect("controller");
    let editor_bounds = ui.node("text_edit_core").bounds();
    let alpha_rect = controller
        .with(|c| c.visual_cursor_for_offset(2))
        .expect("caret inside alpha");
    let alpha_pt = PxPosition::from_f32_xy(
        editor_bounds.x.to_f32() + alpha_rect.x.to_f32(),
        editor_bounds.y.to_f32() + alpha_rect.y.to_f32() + alpha_rect.height.to_f32() * 0.5,
    );

    ui.touch_start(1, alpha_pt);
    for _ in 0..3 {
        ui.advance(std::time::Duration::from_millis(260));
    }
    ui.touch_end(1);
    ui.frames(3);
    assert_eq!(
        controller.with(|c| c.selected_text()),
        Some("alpha".to_string())
    );

    let snapshot = ui.inspect_components();
    let handles = snapshot
        .nodes()
        .iter()
        .filter(|n| {
            n.name() == "cupertino_touch_selection_handle_popup" && n.layout_coordinates().is_some()
        })
        .collect::<Vec<_>>();
    assert_eq!(handles.len(), 2, "expected Start and End selection handles");

    // End handle sits below the end of "alpha" (rightmost handle).
    let end_handle = handles
        .iter()
        .max_by(|a, b| {
            let ax = a.bounds().expect("a bounds").x;
            let bx = b.bounds().expect("b bounds").x;
            ax.total_cmp(&bx)
        })
        .expect("end handle");
    let end_box = end_handle.bounds().expect("end handle bounds");
    let handle_center = PxPosition::from_f32_xy(
        end_box.x + end_box.width * 0.5,
        end_box.y + end_box.height * 0.5,
    );
    let gamma_rect = controller
        .with(|c| c.visual_cursor_for_offset(14))
        .expect("caret inside gamma");
    let drag_target = PxPosition::from_f32_xy(
        editor_bounds.x.to_f32() + gamma_rect.x.to_f32(),
        handle_center.y,
    );

    ui.touch_start(2, handle_center);
    ui.frames(1);
    assert!(has_placed_component(&ui, "cupertino_touch_magnifier_popup"));
    ui.touch_move(2, drag_target);
    ui.frames(2);
    let selected = controller.with(|c| c.selected_text()).unwrap_or_default();
    assert!(
        selected.len() > "alpha".len(),
        "dragging End handle should extend selection, got {selected:?}"
    );
    ui.touch_end(2);
    ui.frames(2);
    assert!(!has_placed_component(
        &ui,
        "cupertino_touch_magnifier_popup"
    ));
}

#[test]
fn secure_field_hides_copy_and_cut_and_blocks_clipboard_leak_while_allowing_paste() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use tessera_ui::{
        MOUSE_POINTER_ID, PressKeyEventType,
        clipboard::{ClipboardAction, ClipboardResponse, request_clipboard_action},
    };

    let controller_probe = TestProbe::default();
    let secret_probe = TestProbe::default();
    let probe = controller_probe.clone();
    let s_probe = secret_probe.clone();
    let mut ui = UiTest::new().viewport(420, 260).content(move || {
        cupertino_secure_ctx_fixture(probe.clone(), s_probe.clone());
    });
    ui.frames(2);
    let controller = controller_probe.get().expect("controller");
    let (_, node) = ui.accessibility_node("Cupertino secret ctx");
    let bounds = node.bounds().expect("bounds");
    let center = PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    );

    ui.pointer_press(MOUSE_POINTER_ID, center, PressKeyEventType::Right);
    ui.frames(1);
    ui.pointer_release(MOUSE_POINTER_ID, center, PressKeyEventType::Right);
    ui.frames(2);
    assert!(!has_menu_item(&ui, "Copy"));
    assert!(!has_menu_item(&ui, "Cut"));
    assert!(has_menu_item(&ui, "Paste"));
    assert!(has_menu_item(&ui, "Select All"));

    click_menu_item(&mut ui, "Select All");
    let copied = Rc::new(RefCell::new(None::<String>));
    let copied_clone = copied.clone();
    ui.run(move || {
        request_clipboard_action(ClipboardAction::Copy, move |resp| {
            if let ClipboardResponse::Write(write) = resp {
                *copied_clone.borrow_mut() = Some(write.text().to_owned());
                write.complete(true);
            }
        });
    });
    ui.frames(1);
    assert_eq!(copied.borrow().as_deref(), None);

    ui.run(|| {
        request_clipboard_action(ClipboardAction::Paste("hunter2".into()), |_| {});
    });
    ui.frames(2);
    assert_eq!(secret_probe.get(), "hunter2");
    assert_eq!(
        controller.with(|c| c.text()),
        std::iter::repeat_n(BULLET, "hunter2".len()).collect::<String>()
    );
}

#[test]
fn read_only_field_hides_cut_and_paste_and_allows_copy_and_select_all() {
    use tessera_ui::{MOUSE_POINTER_ID, PressKeyEventType};

    let controller_probe = TestProbe::default();
    let probe = controller_probe.clone();
    let mut ui = UiTest::new().viewport(420, 260).content(move || {
        cupertino_ctx_fixture(
            probe.clone(),
            "read only".to_string(),
            "Cupertino ro ctx".to_string(),
            true,
            false,
            false,
        );
    });
    ui.frames(2);
    let (_, node) = ui.accessibility_node("Cupertino ro ctx");
    let bounds = node.bounds().expect("bounds");
    let center = PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    );

    ui.pointer_press(MOUSE_POINTER_ID, center, PressKeyEventType::Right);
    ui.frames(1);
    ui.pointer_release(MOUSE_POINTER_ID, center, PressKeyEventType::Right);
    ui.frames(2);
    assert!(!has_menu_item(&ui, "Cut"));
    assert!(!has_menu_item(&ui, "Paste"));
    assert!(has_menu_item(&ui, "Copy"));
    assert!(has_menu_item(&ui, "Select All"));
}

#[test]
fn search_field_and_text_editor_context_menu_and_clear_button_work() {
    use tessera_ui::{MOUSE_POINTER_ID, PressKeyEventType};

    let search_probe = TestProbe::default();
    let editor_probe = TestProbe::default();
    let sp = search_probe.clone();
    let ep = editor_probe.clone();
    let mut ui = UiTest::new().viewport(420, 320).content(move || {
        cupertino_search_and_editor_fixture(sp.clone(), ep.clone());
    });
    ui.frames(2);
    let search = search_probe.get().expect("search");
    let editor = editor_probe.get().expect("editor");

    let (_, editor_node) = ui.accessibility_node("Cupertino editor ctx");
    let eb = editor_node.bounds().expect("editor bounds");
    let editor_center = PxPosition::from_f32_xy(
        ((eb.x0 + eb.x1) * 0.5) as f32,
        ((eb.y0 + eb.y1) * 0.5) as f32,
    );
    ui.pointer_press(MOUSE_POINTER_ID, editor_center, PressKeyEventType::Right);
    ui.frames(1);
    ui.pointer_release(MOUSE_POINTER_ID, editor_center, PressKeyEventType::Right);
    ui.frames(2);
    assert!(has_menu_item(&ui, "Select All"));
    click_menu_item(&mut ui, "Select All");
    assert_eq!(
        editor.with(|c| c.selected_text()),
        Some("line one\nline two".to_string())
    );

    let (clear_id, _) = ui.accessibility_node("Clear text");
    assert!(ui.accessibility_action(clear_id, Action::Click));
    ui.frames(2);
    assert_eq!(search.with(|c| c.text()), "");
}
