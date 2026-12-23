//!
//! ## Usage
//!
//! Keep dialog actions visible when available width changes.

use std::time::Duration;

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Callback, Dp, Modifier, State,
    accesskit::{Node, Role},
    remember, tessera,
    testing::{TestProbe, UiTest},
};

use crate::md3::{
    button::button,
    dialog::{DialogController, DialogRole, basic_dialog, dialog, full_screen_dialog},
    text::text,
    theme::material_theme,
};

#[tessera]
fn dialog_action_fixture() {
    material_theme().child(|| {
        let controller = remember(|| DialogController::new(true));
        dialog(move || controller.with_mut(DialogController::close))
            .accessibility_label("Confirmation")
            .controller(controller)
            .content(|| {
                basic_dialog()
                    .headline("Confirmation")
                    .supporting_text("Choose an action.")
                    .dismiss_button(|| {
                        button()
                            .text()
                            .modifier(Modifier::new().width(Dp(160.0)).semantics(SemanticsArgs {
                                test_tag: Some("dismiss".into()),
                                ..Default::default()
                            }))
                            .accessibility_label("Dismiss action")
                            .on_click(|| {})
                            .child(|| {
                                text("Dismiss action");
                            });
                    })
                    .confirm_button(|| {
                        button()
                            .text()
                            .modifier(Modifier::new().width(Dp(160.0)).semantics(SemanticsArgs {
                                test_tag: Some("confirm".into()),
                                ..Default::default()
                            }))
                            .accessibility_label("Confirm action")
                            .on_click(|| {})
                            .child(|| {
                                text("Confirm action");
                            });
                    });
            });
    });
}

#[test]
fn dialog_actions_wrap_when_the_row_cannot_fit() {
    for (width, should_wrap) in [(340, true), (800, false)] {
        let snapshot = UiTest::new()
            .content(dialog_action_fixture)
            .viewport(width, 500)
            .frame();
        let dismiss = snapshot.node("dismiss").bounds();
        let confirm = snapshot.node("confirm").bounds();
        if should_wrap {
            assert!(
                confirm.y >= dismiss.y + dismiss.height,
                "actions must wrap without overlap"
            );
        } else {
            assert_eq!(dismiss.y, confirm.y, "actions should share a row");
            assert!(
                dismiss.x + dismiss.width <= confirm.x,
                "actions must not overlap"
            );
        }
    }
}

#[tessera]
fn dialog_accessibility_fixture(observed: TestProbe<Option<State<u8>>>) {
    let settings = remember(|| 0_u8);
    observed.set(Some(settings));
    material_theme().child(move || {
        let controller = remember(|| DialogController::new(true));
        let (label, description) = match settings.get() {
            0 => (Some("Initial title"), Some("Initial message")),
            1 => (Some("Updated title"), Some("Updated message")),
            2 => (None, None),
            3 => (Some("Editor"), None),
            4 => (Some("Custom body"), None),
            5 => (Some("Pick departure"), None),
            6 => (Some("Pick time"), None),
            _ => (Some("Explicit title"), Some("Explicit description")),
        };
        dialog(move || controller.with_mut(DialogController::close))
            .controller(controller)
            .role(DialogRole::AlertDialog)
            .accessibility_label_optional(label.map(str::to_owned))
            .accessibility_description_optional(description.map(str::to_owned))
            .content(move || match settings.get() {
                0 | 1 | 7 => {
                    let updated = settings.get() == 1;
                    basic_dialog()
                        .headline(if updated {
                            "Updated title"
                        } else {
                            "Initial title"
                        })
                        .supporting_text(if updated {
                            "Updated message"
                        } else {
                            "Initial message"
                        });
                }
                2 => {
                    text("Custom content");
                }
                3 => {
                    full_screen_dialog(Callback::new(|| {})).title("Editor");
                }
                5 => {
                    crate::md3::date_picker::date_picker_dialog().title("Pick departure");
                }
                6 => {
                    crate::md3::time_picker::time_picker_dialog().title("Pick time");
                }
                _ => {
                    basic_dialog()
                        .headline("Custom body")
                        .supporting_text("Unused supporting text")
                        .content(|| {
                            text("Custom content");
                        });
                }
            });
    });
}

fn dialog_node(renderer: &UiTest) -> Node {
    let nodes = renderer.accessibility_snapshot().unwrap().nodes;
    let mut dialogs = nodes
        .into_iter()
        .map(|(_, node)| node)
        .filter(|node| matches!(node.role(), Role::Dialog | Role::AlertDialog));
    let dialog = dialogs.next().expect("a single dialog must be published");
    assert!(
        dialogs.next().is_none(),
        "standard content must not create nested dialogs"
    );
    dialog
}

#[test]
fn dialog_publishes_the_callers_label_and_description_across_content_updates() {
    let observed = TestProbe::default();
    let mut renderer = UiTest::new()
        .viewport(600, 500)
        .frame_step(Duration::from_millis(20))
        .content(|| dialog_accessibility_fixture(observed.clone()));
    renderer.frames(4);
    let settings = observed.get().unwrap();
    for (variant, label, description) in [
        (0, Some("Initial title"), Some("Initial message")),
        (1, Some("Updated title"), Some("Updated message")),
        (2, None, None),
        (3, Some("Editor"), None),
        (4, Some("Custom body"), None),
        (5, Some("Pick departure"), None),
        (6, Some("Pick time"), None),
        (7, Some("Explicit title"), Some("Explicit description")),
    ] {
        settings.set(variant);
        renderer.frames(4);
        let dialog = dialog_node(&renderer);
        assert_eq!(dialog.label(), label);
        assert_eq!(dialog.description(), description);
        assert_eq!(dialog.role(), Role::AlertDialog);
    }
}

#[tessera]
fn dialog_back_fixture(probe: TestProbe<Option<State<DialogController>>>) {
    material_theme().child(move || {
        let controller = remember(|| DialogController::new(true));
        probe.set(Some(controller));
        dialog(move || controller.with_mut(DialogController::close))
            .controller(controller)
            .accessibility_label("Predictive dialog")
            .content(|| {
                basic_dialog()
                    .headline("Predictive dialog")
                    .supporting_text("Swipe back to preview dismissal.");
            });
    });
}

#[test]
fn dialog_predictive_back_scales_and_shifts_with_touch_before_closing_on_commit() {
    let probe = TestProbe::default();
    let mut renderer = UiTest::new()
        .viewport(600, 500)
        .frame_step(Duration::from_millis(16))
        .content(|| dialog_back_fixture(probe.clone()));
    renderer.frames(4);
    let controller = probe.get().expect("mounted dialog controller");
    let initial = dialog_node(&renderer).bounds().expect("dialog bounds");

    renderer.dispatch_system_back_at(
        tessera_ui::system_back::SystemBackEvent::Started(
            tessera_ui::system_back::BackSwipeEdge::Left,
        ),
        tessera_ui::PxPosition::from_f32_xy(8.0, 200.0),
    );
    renderer.dispatch_system_back_at(
        tessera_ui::system_back::SystemBackEvent::Progress {
            progress: 1.0,
            edge: tessera_ui::system_back::BackSwipeEdge::Left,
        },
        tessera_ui::PxPosition::from_f32_xy(380.0, 360.0),
    );
    renderer.frames(1);
    let preview = dialog_node(&renderer).bounds().expect("preview bounds");

    assert!((preview.width() / initial.width() - 0.90).abs() < 0.01);
    let initial_center_x = (initial.x0 + initial.x1) * 0.5;
    let preview_center_x = (preview.x0 + preview.x1) * 0.5;
    let initial_center_y = (initial.y0 + initial.y1) * 0.5;
    let preview_center_y = (preview.y0 + preview.y1) * 0.5;
    assert!(preview_center_x > initial_center_x + 12.0);
    assert!(preview_center_y > initial_center_y + 10.0);
    assert!(renderer.run(|| controller.with(DialogController::is_open)));

    renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Cancelled);
    renderer.frames(24);
    let restored = dialog_node(&renderer).bounds().expect("restored bounds");
    assert!((restored.width() - initial.width()).abs() < 0.5);
    assert!((restored.x0 - initial.x0).abs() < 0.5);
    assert!((restored.y0 - initial.y0).abs() < 0.5);

    renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Committed);
    assert!(!renderer.run(|| controller.with(DialogController::is_open)));
}
