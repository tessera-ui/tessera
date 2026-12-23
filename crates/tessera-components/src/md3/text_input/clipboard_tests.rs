use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    Dp, Modifier, State,
    clipboard::{ClipboardAction, ClipboardResponse, ClipboardWrite, request_clipboard_action},
    remember, tessera,
    testing::UiTest,
};

use crate::{
    column::column,
    md3::{
        text_edit_core::TextSelection,
        text_input::{TextInputController, text_input},
        theme::material_theme,
    },
};

#[derive(Clone, Default, PartialEq)]
struct Probe {
    editor: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    other: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    read_only: tessera_ui::testing::TestProbe<Option<State<bool>>>,
    enabled: tessera_ui::testing::TestProbe<Option<State<bool>>>,
    changes: tessera_ui::testing::TestProbe<Vec<String>>,
    write: tessera_ui::testing::TestProbe<Option<ClipboardWrite>>,
    handled: tessera_ui::testing::TestProbe<bool>,
}

#[tessera]
fn fixture(probe: Probe) {
    let editor = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
    let other = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
    let read_only = remember(|| false);
    let enabled = remember(|| true);
    probe.editor.set(Some(editor));
    probe.other.set(Some(other));
    probe.read_only.set(Some(read_only));
    probe.enabled.set(Some(enabled));
    let changes = probe.changes.clone();
    let on_change = tessera_ui::CallbackWith::new(move |text: String| {
        changes.with_mut(|changes| changes.push(text.clone()));
        text.to_uppercase()
    });
    material_theme().child(move || {
        column().children(move || {
            text_input()
                .controller(editor)
                .modifier(Modifier::new().width(Dp(280.0)))
                .single_line(true)
                .enabled(enabled.get())
                .read_only(read_only.get())
                .input_transform(|text| text.replace(['\r', '\n'], ""))
                .on_change_shared(on_change);
            text_input().controller(other).single_line(true);
        });
    });
}

fn request(probe: &Probe, action: ClipboardAction) {
    probe.handled.set(false);
    probe.write.with_mut(|write| *write = None);
    let probe = probe.clone();
    request_clipboard_action(action, move |response| {
        probe
            .handled
            .set(!matches!(response, ClipboardResponse::Ignored));
        if let ClipboardResponse::Write(write) = response {
            probe.write.with_mut(|pending| *pending = Some(write));
        }
    });
}

fn arrange(probe: &Probe, editor: State<TextInputController>) {
    editor.with_mut(|editor| {
        editor.set_text_and_selection("abé🙂z", TextSelection { start: 8, end: 2 })
    });
    probe.changes.with_mut(Vec::clear);
}

fn check_edits() {
    let probe = Probe::default();
    let output = probe.clone();
    let mut renderer = UiTest::new()
        .viewport(480, 240)
        .content(move || fixture(output.clone()));
    renderer.frames(4);
    let editor = probe.editor.get().expect("editor");
    editor.with(|editor| editor.focus_handler().request_focus());
    renderer.frames(4);
    renderer.inject_ime_event(tessera_ui::winit::event::Ime::Preedit(
        "ni".into(),
        Some((2, 2)),
    ));
    renderer.frames(3);
    assert!(editor.with(|editor| editor.composition().is_some()));
    assert!(editor.with(|editor| !editor.current_composition_rects().is_empty()));
    probe
        .other
        .get()
        .expect("other")
        .with(|other| other.focus_handler().request_focus());
    renderer.frames(3);
    assert_eq!(editor.with(|editor| editor.text()), "NI");
    assert!(editor.with(|editor| editor.composition().is_none()));
    assert!(editor.with(|editor| editor.current_composition_rects().is_empty()));
    editor.with(|editor| editor.focus_handler().request_focus());
    renderer.frames(3);
    renderer.inject_ime_event(tessera_ui::winit::event::Ime::Preedit(
        "h".into(),
        Some((1, 1)),
    ));
    renderer.frames(3);
    assert_eq!(editor.with(|editor| editor.text()), "NIH");

    arrange(&probe, editor);
    request(&probe, ClipboardAction::Copy);
    renderer.frames(3);
    assert!(probe.handled.get());
    let write = probe.write.with_mut(Option::take).expect("copy write");
    assert_eq!(write.text(), "é🙂");
    write.complete(true);
    assert_eq!(editor.with(|editor| editor.text()), "abé🙂z");
    assert!(probe.changes.with(Vec::is_empty));

    request(&probe, ClipboardAction::Cut);
    renderer.frames(3);
    probe
        .write
        .with_mut(Option::take)
        .expect("denied cut")
        .complete(false);
    assert_eq!(editor.with(|editor| editor.text()), "abé🙂z");
    assert!(probe.changes.with(Vec::is_empty));

    request(&probe, ClipboardAction::Cut);
    renderer.frames(3);
    probe
        .write
        .with_mut(Option::take)
        .expect("accepted cut")
        .complete(true);
    assert_eq!(editor.with(|editor| editor.text()), "ABZ");
    assert_eq!(probe.changes.with(Clone::clone), ["abz"]);

    arrange(&probe, editor);
    request(&probe, ClipboardAction::Paste("xy\r\n".into()));
    renderer.frames(3);
    assert_eq!(editor.with(|editor| editor.text()), "ABXYZ");
    assert_eq!(probe.changes.with(Clone::clone), ["abxyz"]);
    assert!(editor.with(|editor| editor.selection().is_collapsed()));
    assert_eq!(
        probe.other.get().expect("other").with(|other| other.text()),
        ""
    );

    arrange(&probe, editor);
    request(&probe, ClipboardAction::Cut);
    renderer.frames(3);
    let stale = probe.write.with_mut(Option::take).expect("pending cut");
    request(&probe, ClipboardAction::Paste("new".into()));
    renderer.frames(3);
    stale.complete(true);
    assert_eq!(editor.with(|editor| editor.text()), "ABNEWZ");
    assert_eq!(probe.changes.with(Clone::clone), ["abnewz"]);

    probe.read_only.get().expect("read-only state").set(true);
    renderer.frames(3);
    arrange(&probe, editor);
    request(&probe, ClipboardAction::Paste("replace".into()));
    renderer.frames(3);
    assert!(probe.handled.get());
    assert_eq!(editor.with(|editor| editor.text()), "abé🙂z");
    request(&probe, ClipboardAction::Cut);
    renderer.frames(3);
    assert!(probe.write.with(Option::is_none));
    request(&probe, ClipboardAction::Copy);
    renderer.frames(3);
    assert_eq!(
        probe
            .write
            .with_mut(Option::take)
            .expect("read-only copy")
            .text(),
        "é🙂"
    );

    probe.enabled.get().expect("enabled state").set(false);
    renderer.frames(3);
    request(&probe, ClipboardAction::Paste("disabled".into()));
    renderer.frames(3);
    assert!(!probe.handled.get());
    assert_eq!(editor.with(|editor| editor.text()), "abé🙂z");
}

#[test]
fn focused_edits_keep_ime_ownership_and_acknowledge_clipboard_writes() {
    crate::test_utils::run_isolated_test(
        "md3::text_input::clipboard_tests::focused_edits_keep_ime_ownership_and_acknowledge_clipboard_writes",
        check_edits,
    );
}

#[derive(Clone, Default, PartialEq)]
struct PasteHookProbe {
    editor: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    intercept: tessera_ui::testing::TestProbe<Option<State<bool>>>,
    pasted: tessera_ui::testing::TestProbe<Vec<String>>,
}

#[tessera]
fn paste_hook_fixture(probe: PasteHookProbe) {
    let editor = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
    let intercept = remember(|| true);
    probe.editor.set(Some(editor));
    probe.intercept.set(Some(intercept));
    let pasted = probe.pasted.clone();
    material_theme().child(move || {
        let pasted = pasted.clone();
        text_input()
            .controller(editor)
            .single_line(true)
            .on_paste(move |payload| {
                if let crate::md3::text_input::PasteContent::Text(value) = payload {
                    pasted.with_mut(|items| items.push(value));
                }
                intercept.get()
            })
            .on_change(|value| value);
    });
}

#[test]
fn on_paste_callback_consumes_or_falls_back_on_clipboard_action_paste() {
    let probe = PasteHookProbe::default();
    let fixture_probe = probe.clone();
    let mut session = UiTest::new()
        .viewport(320, 120)
        .content(move || paste_hook_fixture(fixture_probe.clone()));
    session.frames(3);
    let editor = probe.editor.get().expect("editor");
    let intercept = probe.intercept.get().expect("intercept state");
    editor.with(|c| c.request_focus());
    editor.with_mut(|c| c.set_text_with_cursor("base:", 5));
    session.frames(2);

    request_clipboard_action(ClipboardAction::Paste("blocked".into()), |_| {});
    session.frames(2);
    assert_eq!(probe.pasted.get(), vec!["blocked".to_string()]);
    assert_eq!(editor.with(|c| c.text()), "base:");

    intercept.set(false);
    session.frames(1);
    request_clipboard_action(ClipboardAction::Paste("allowed".into()), |_| {});
    session.frames(2);
    assert_eq!(
        probe.pasted.get(),
        vec!["blocked".to_string(), "allowed".to_string()]
    );
    assert_eq!(editor.with(|c| c.text()), "base:allowed");
}
