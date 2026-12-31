use std::time::Duration;

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Callback, Dp, Modifier, PxPosition, State,
    accesskit::{Action, Role, Toggled},
    remember, tessera,
    testing::{TestProbe, UiTest},
    winit::keyboard::NamedKey,
};

use crate::{alignment::Alignment, boxed::boxed, column::column, spacer::spacer};

use super::{
    super::{
        button::{ButtonRole, button},
        text::text,
        theme::{CupertinoIdiom, cupertino_theme},
    },
    AlertAction, DialogSeverity, SheetDetent, alert, confirmation_dialog, help, inspector, popover,
    sheet,
};

fn shows(ui: &UiTest, label: &str) -> bool {
    ui.inspect_accessibility()
        .expect("published semantics")
        .nodes()
        .iter()
        .any(|(_, node)| node.label() == Some(label) && !node.is_hidden())
}

#[test]
fn tooltips_appear_standalone_after_the_pointer_rests_and_hide_when_it_leaves() {
    let mut ui = UiTest::new().viewport(300, 200).content(|| {
        column().children(|| {
            help("Share this document").child(|| {
                button("Share");
            });
        });
    });
    ui.frame();
    let bounds = ui
        .accessibility_node("Share")
        .1
        .bounds()
        .expect("button bounds");
    let inside = PxPosition::from_f32_xy((bounds.x0 + 4.0) as f32, (bounds.y0 + 4.0) as f32);
    ui.pointer_move(tessera_ui::MOUSE_POINTER_ID, inside);
    ui.frames(10);
    assert!(!shows(&ui, "Share this document"), "the tooltip waits");
    ui.frames(60);
    assert!(shows(&ui, "Share this document"));
    ui.pointer_move(
        tessera_ui::MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(250.0, 180.0),
    );
    ui.frames(3);
    assert!(!shows(&ui, "Share this document"));
}

#[derive(Clone, Copy)]
struct Controls {
    shown: State<bool>,
    log: State<Vec<&'static str>>,
}

#[tessera]
fn popover_fixture(bottom_anchor: bool, probe: TestProbe<Option<Controls>>) {
    let shown = remember(|| true);
    let log = remember(Vec::new);
    probe.set(Some(Controls { shown, log }));
    boxed()
        .alignment(if bottom_anchor {
            Alignment::BottomCenter
        } else {
            Alignment::TopCenter
        })
        .modifier(Modifier::new().fill_max_size().padding_all(Dp(12.0)))
        .children(move || {
            popover(shown.get())
                .on_dismiss(move || {
                    log.with_mut(|entries| entries.push("dismiss"));
                    shown.set(false);
                })
                .content(|| {
                    text("Details Panel");
                })
                .child(|| {
                    button("Info");
                });
        });
}

#[test]
fn popovers_center_on_anchor_flip_above_bottom_edge_with_beak_and_close_standalone() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 300)
        .content(|| popover_fixture(false, probe.clone()));
    ui.frames(3);
    let controls = probe.get().expect("fixture state");
    assert!(shows(&ui, "Details Panel"));

    let anchor = ui
        .accessibility_node("Info")
        .1
        .bounds()
        .expect("anchor bounds");
    let detail = ui
        .accessibility_node("Details Panel")
        .1
        .bounds()
        .expect("popover text bounds");
    let anchor_center_x = (anchor.x0 + anchor.x1) * 0.5;
    let detail_center_x = (detail.x0 + detail.x1) * 0.5;
    assert!(
        (anchor_center_x - detail_center_x).abs() <= 2.0,
        "popover centers horizontally on anchor: anchor={anchor_center_x}, detail={detail_center_x}"
    );
    assert!(detail.y0 > anchor.y1, "top anchor places popover below");

    let beak = ui
        .inspect_components()
        .nodes()
        .iter()
        .find_map(|node| {
            node.name()
                .ends_with("popover_beak")
                .then(|| node.bounds())
                .flatten()
        })
        .expect("placed popover beak");
    assert_eq!((beak.width, beak.height), (12.0, 7.0));
    assert!((f64::from(beak.x + beak.width * 0.5) - anchor_center_x).abs() <= 1.0);

    ui.click_at(PxPosition::from_f32_xy(290.0, 280.0));
    ui.frames(2);
    assert_eq!(controls.log.get(), ["dismiss"]);
    assert!(!shows(&ui, "Details Panel"));
    controls.shown.set(true);
    ui.frames(3);
    ui.press_key(NamedKey::Escape);
    ui.frames(2);
    assert_eq!(controls.log.get(), ["dismiss", "dismiss"]);

    let bottom_probe = TestProbe::default();
    let mut bottom_ui = UiTest::new()
        .viewport(320, 220)
        .content(|| popover_fixture(true, bottom_probe.clone()));
    bottom_ui.frames(3);
    let bottom_anchor = bottom_ui
        .accessibility_node("Info")
        .1
        .bounds()
        .expect("bottom anchor bounds");
    let flipped_detail = bottom_ui
        .accessibility_node("Details Panel")
        .1
        .bounds()
        .expect("flipped popover bounds");
    assert!(
        flipped_detail.y1 < bottom_anchor.y0,
        "bottom-edge anchor flips popover above: detail.y1={} < anchor.y0={}",
        flipped_detail.y1,
        bottom_anchor.y0
    );
}

#[tessera]
fn alert_fixture(confirm: bool, probe: TestProbe<Option<Controls>>) {
    let shown = remember(|| true);
    let log = remember(Vec::new);
    probe.set(Some(Controls { shown, log }));
    let actions = vec![
        AlertAction::new(
            "Delete",
            Callback::new(move || log.with_mut(|entries| entries.push("delete"))),
        )
        .role(ButtonRole::Destructive),
    ];
    let dismiss = move || {
        log.with_mut(|entries| entries.push("dismiss"));
        shown.set(false);
    };
    if confirm {
        confirmation_dialog("Delete file?", shown.get())
            .actions(actions)
            .on_dismiss(dismiss);
    } else {
        alert("Delete file?", shown.get())
            .message("You can’t undo this action.")
            .actions(vec![
                AlertAction::new(
                    "Keep",
                    Callback::new(move || log.with_mut(|entries| entries.push("cancel"))),
                )
                .role(ButtonRole::Cancel),
                actions[0].clone(),
            ])
            .on_dismiss(dismiss);
    }
}

#[test]
fn alerts_lay_out_two_actions_horizontally_ignore_outside_clicks_and_run_chosen_action() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(420, 400)
        .content(|| alert_fixture(false, probe.clone()));
    ui.frames(3);
    let controls = probe.get().expect("fixture state");
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, dialog) = snapshot
        .find("Delete file?", Role::AlertDialog)
        .expect("alert");
    assert_eq!(dialog.description(), Some("You can’t undo this action."));

    let keep_bounds = ui
        .accessibility_node("Keep")
        .1
        .bounds()
        .expect("keep bounds");
    let delete_bounds = ui
        .accessibility_node("Delete")
        .1
        .bounds()
        .expect("delete bounds");
    assert_eq!(
        keep_bounds.y0, delete_bounds.y0,
        "two-button alerts place actions side by side"
    );
    assert!(
        keep_bounds.x1 < delete_bounds.x0,
        "Cancel sits leading and destructive action sits trailing"
    );
    assert!(
        ((keep_bounds.x1 - keep_bounds.x0) - (delete_bounds.x1 - delete_bounds.x0)).abs() <= 1.0,
        "two-button alert actions have equal width"
    );

    ui.click_at(PxPosition::from_f32_xy(5.0, 5.0));
    ui.frames(2);
    assert!(
        controls.log.get().is_empty(),
        "outside clicks leave alerts open"
    );
    ui.press_key(NamedKey::Escape);
    ui.frames(2);
    assert_eq!(controls.log.get(), ["cancel", "dismiss"]);
    controls.shown.set(true);
    controls.log.set(Vec::new());
    ui.frames(3);
    let (delete, _) = ui.accessibility_node("Delete");
    assert!(ui.accessibility_action(delete, Action::Click));
    ui.frames(2);
    assert_eq!(controls.log.get(), ["delete", "dismiss"]);
}

#[tessera]
fn touch_confirm_fixture(probe: TestProbe<Option<Controls>>) {
    let shown = remember(|| true);
    let log = remember(Vec::new);
    probe.set(Some(Controls { shown, log }));
    cupertino_theme()
        .idiom(CupertinoIdiom::Touch)
        .child(move || {
            confirmation_dialog("Delete file?", shown.get())
                .actions(vec![
                    AlertAction::new(
                        "Delete",
                        Callback::new(move || log.with_mut(|entries| entries.push("delete"))),
                    )
                    .role(ButtonRole::Destructive),
                ])
                .on_dismiss(move || {
                    log.with_mut(|entries| entries.push("dismiss"));
                    shown.set(false);
                });
        });
}

#[test]
fn confirmation_dialogs_add_a_cancel_button_and_present_bottom_action_sheet_on_touch() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(420, 400)
        .content(|| alert_fixture(true, probe.clone()));
    ui.frames(3);
    let controls = probe.get().expect("fixture state");
    let (cancel, _) = ui.accessibility_node("Cancel");
    assert!(ui.accessibility_action(cancel, Action::Click));
    ui.frames(2);
    assert_eq!(controls.log.get(), ["dismiss"]);

    let touch_probe = TestProbe::default();
    let fixture_probe = touch_probe.clone();
    let mut touch_ui = UiTest::new()
        .viewport(402, 874)
        .content(move || touch_confirm_fixture(fixture_probe.clone()));
    touch_ui.frames(3);
    let touch_controls = touch_probe.get().expect("touch controls");
    let delete_rect = touch_ui
        .accessibility_node("Delete")
        .1
        .bounds()
        .expect("touch delete bounds");
    let cancel_rect = touch_ui
        .accessibility_node("Cancel")
        .1
        .bounds()
        .expect("touch cancel bounds");
    assert!(
        cancel_rect.y0 >= delete_rect.y1 + 7.0,
        "iOS 27 action sheet stacks the Cancel capsule below the action capsules"
    );
    assert!(
        cancel_rect.x0 == delete_rect.x0 && cancel_rect.x1 == delete_rect.x1,
        "action sheet capsules share the same card width"
    );
    assert!(
        cancel_rect.y0 > 200.0 && cancel_rect.y1 < 680.0,
        "iOS 27 action sheet floats centered in the window: {:?}",
        cancel_rect
    );
    let (touch_delete, _) = touch_ui.accessibility_node("Delete");
    assert!(touch_ui.accessibility_action(touch_delete, Action::Click));
    touch_ui.frames(2);
    assert_eq!(touch_controls.log.get(), ["delete", "dismiss"]);
}

#[tessera]
fn sheet_fixture(probe: TestProbe<Option<Controls>>) {
    let shown = remember(|| true);
    let log = remember(Vec::new);
    probe.set(Some(Controls { shown, log }));
    sheet(shown.get())
        .on_dismiss(move || {
            log.with_mut(|entries| entries.push("dismiss"));
            shown.set(false);
        })
        .content(|| {
            text("Export");
        });
}

#[tessera]
fn touch_detent_sheet_fixture(detent: SheetDetent) {
    cupertino_theme()
        .idiom(CupertinoIdiom::Touch)
        .child(move || {
            sheet(true)
                .title("New Capture Profile")
                .detent(detent)
                .content(|| {
                    text("Sheet Details");
                });
        });
}

#[test]
fn sheets_stay_open_on_outside_clicks_close_on_escape_and_support_touch_detents_and_grabber() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(600, 400)
        .content(|| sheet_fixture(probe.clone()));
    ui.frames(3);
    let controls = probe.get().expect("fixture state");
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, export) = snapshot
        .nodes()
        .iter()
        .find(|(_, node)| node.label() == Some("Export"))
        .expect("sheet content");
    assert!(
        export.bounds().expect("bounds").y0 < 40.0,
        "the sheet sits at the top on desktop"
    );
    ui.click_at(PxPosition::from_f32_xy(10.0, 390.0));
    ui.frames(2);
    assert!(shows(&ui, "Export"));
    ui.press_key(NamedKey::Escape);
    ui.frames(2);
    assert_eq!(controls.log.get(), ["dismiss"]);

    let sheet_height = |detent: SheetDetent| -> f64 {
        let mut touch_ui = UiTest::new()
            .viewport(402, 800)
            .content(move || touch_detent_sheet_fixture(detent));
        touch_ui.frames(3);
        let has_grabber = touch_ui
            .inspect_components()
            .nodes()
            .iter()
            .any(|node| node.name().ends_with("sheet_grabber"));
        assert!(has_grabber, "touch sheet renders grabber handle by default");
        let snapshot = touch_ui.inspect_accessibility().expect("semantics");
        let (_, dialog) = snapshot
            .find("New Capture Profile", Role::Dialog)
            .expect("sheet dialog");
        let bounds = dialog.bounds().expect("dialog bounds");
        assert!(
            bounds.y1 >= 760.0,
            "touch sheet anchors at BottomCenter: {bounds:?}"
        );
        bounds.y1 - bounds.y0
    };

    let medium_h = sheet_height(SheetDetent::Medium);
    let large_h = sheet_height(SheetDetent::Large);
    assert!(
        large_h > medium_h + 200.0,
        "Large detent ({large_h}) must exceed Medium detent ({medium_h})"
    );
}

#[tessera]
fn fill(tag: String) {
    spacer().modifier(Modifier::new().fill_max_size().semantics(SemanticsArgs {
        test_tag: Some(tag),
        ..Default::default()
    }));
}

#[tessera]
fn inspector_fixture(custom_width: Option<Dp>, probe: TestProbe<Option<State<bool>>>) {
    let shown = remember(|| false);
    probe.set(Some(shown));
    inspector(shown.get())
        .inspector_width_optional(custom_width)
        .content(|| fill("panel".into()))
        .child(|| fill("main".into()));
}

#[tessera]
fn open_inspector_fixture(requested: Dp) {
    inspector(true)
        .inspector_width(requested)
        .content(|| fill("panel".into()))
        .child(|| fill("main".into()));
}

#[test]
fn inspectors_slide_in_narrow_the_content_and_clamp_custom_widths() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(600, 300)
        .content(|| inspector_fixture(probe.clone()));
    let frame = ui.frame();
    assert_eq!(frame.node("main").bounds().width.0, 600);
    probe.get().expect("fixture state").set(true);
    ui.frames(6);
    let partial = ui.frame().node("main").bounds().width.0;
    assert!(
        partial < 600 && partial > 340,
        "the inspector slides in: {partial}"
    );
    ui.advance(Duration::from_millis(400));
    ui.frames(4);
    assert_eq!(ui.frame().node("main").bounds().width.0, 340);

    for (requested, expected_main_w) in [(Dp(180.0), 360), (Dp(300.0), 300), (Dp(420.0), 280)] {
        let mut clamped_ui = UiTest::new()
            .viewport(600, 300)
            .content(move || open_inspector_fixture(requested));
        assert_eq!(
            clamped_ui.frame().node("main").bounds().width.0,
            expected_main_w
        );
    }
}

#[tessera]
fn extras_fixture(probe: TestProbe<Option<State<Vec<bool>>>>) {
    let changes = remember(Vec::new);
    probe.set(Some(changes));
    alert("Erase the disk?", true)
        .severity(DialogSeverity::Critical)
        .icon(|| {
            spacer().modifier(
                Modifier::new()
                    .size(Dp(48.0), Dp(48.0))
                    .semantics(SemanticsArgs {
                        test_tag: Some("icon".into()),
                        ..Default::default()
                    }),
            );
        })
        .suppressed(false)
        .on_suppressed_change(move |suppressed| changes.with_mut(|c| c.push(suppressed)));
}

#[test]
fn alerts_show_their_icon_above_the_title_and_a_suppression_checkbox() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(420, 400)
        .content(|| extras_fixture(probe.clone()));
    ui.frames(3);
    let changes = probe.get().expect("fixture state");
    let icon = ui.frame().node("icon").bounds();
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, title) = snapshot
        .nodes()
        .iter()
        .find(|(_, node)| {
            node.label() == Some("Erase the disk?") && node.role() != Role::AlertDialog
        })
        .expect("title");
    assert!(
        f64::from(icon.y.0 + icon.height.0) <= title.bounds().expect("title bounds").y0,
        "the icon sits above the title"
    );
    let (checkbox, node) = snapshot
        .find("Don’t ask again", Role::CheckBox)
        .expect("suppression checkbox");
    assert_eq!(node.toggled(), Some(Toggled::False));
    assert!(ui.accessibility_action(checkbox, Action::Click));
    ui.frames(2);
    assert_eq!(changes.get(), [true]);
}

#[test]
fn alerts_without_suppression_have_no_checkbox() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(420, 400)
        .content(|| alert_fixture(false, probe.clone()));
    ui.frames(3);
    assert!(
        ui.inspect_accessibility()
            .expect("published semantics")
            .nodes()
            .iter()
            .all(|(_, node)| node.role() != Role::CheckBox)
    );
}

#[tessera]
fn sheet_scrim_and_reopen_fixture(
    open_probe: TestProbe<Option<State<bool>>>,
    detent_probe: TestProbe<Option<State<SheetDetent>>>,
    taps_probe: TestProbe<Option<State<u32>>>,
) {
    let open = remember(|| false);
    let detent = remember(|| SheetDetent::Medium);
    let taps = remember(|| 0u32);
    open_probe.set(Some(open));
    detent_probe.set(Some(detent));
    taps_probe.set(Some(taps));
    cupertino_theme()
        .idiom(CupertinoIdiom::Touch)
        .child(move || {
            crate::column::column().children(move || {
                crate::experiment::cupertino::button::button("Underlying")
                    .on_click(move || taps.set(taps.get() + 1));
                sheet(open.get())
                    .title("Inspector")
                    .detent(detent.get())
                    .on_dismiss(move || open.set(false))
                    .content(|| {
                        text("Sheet Content");
                    });
            });
        });
}

#[test]
fn touch_sheet_unmounts_scrim_on_close_supports_immediate_reopen_and_live_detent_switch() {
    let open_probe = TestProbe::default();
    let detent_probe = TestProbe::default();
    let taps_probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(428, 926)
        .scale_factor(1.0)
        .content(|| {
            sheet_scrim_and_reopen_fixture(
                open_probe.clone(),
                detent_probe.clone(),
                taps_probe.clone(),
            )
        });
    ui.frames(2);
    let open = open_probe.get().expect("open state");
    let detent = detent_probe.get().expect("detent state");
    let taps = taps_probe.get().expect("taps state");

    // Open sheet, switch detent live Medium -> Large -> Medium.
    open.set(true);
    ui.frames(30);
    let med_bounds = ui
        .inspect_accessibility()
        .expect("semantics")
        .find("Inspector", Role::Dialog)
        .expect("dialog")
        .1
        .bounds()
        .expect("bounds");
    detent.set(SheetDetent::Large);
    ui.frames(30);
    let large_bounds = ui
        .inspect_accessibility()
        .expect("semantics")
        .find("Inspector", Role::Dialog)
        .expect("dialog")
        .1
        .bounds()
        .expect("bounds");
    assert!(large_bounds.y1 - large_bounds.y0 > med_bounds.y1 - med_bounds.y0 + 150.0);
    detent.set(SheetDetent::Medium);
    ui.frames(30);

    // Dismiss via scrim, then immediately tap the underlying button while sheet is still closing.
    ui.click_at(PxPosition::from_f32_xy(214.0, 100.0));
    ui.frames(2);
    assert!(!open.get(), "scrim tap dismisses touch bottom sheet");
    let (_, underlying) = ui.accessibility_node("Underlying");
    let ub = underlying.bounds().expect("underlying bounds");
    ui.click_at(PxPosition::from_f32_xy(
        ((ub.x0 + ub.x1) * 0.5) as f32,
        ((ub.y0 + ub.y1) * 0.5) as f32,
    ));
    ui.frames(2);
    assert_eq!(
        taps.get(),
        1,
        "closing sheet scrim must not block underlying clicks"
    );

    // Reopen mid-close animation and verify it stays open cleanly.
    open.set(true);
    ui.frames(20);
    assert!(open.get());
    assert!(
        ui.inspect_accessibility()
            .expect("semantics")
            .find("Inspector", Role::Dialog)
            .is_some()
    );
}
