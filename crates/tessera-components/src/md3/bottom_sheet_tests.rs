use std::time::Duration;

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    CursorEventContent, Dp, FocusDirection, GestureState, MOUSE_POINTER_ID, Modifier,
    PointerChange, PressKeyEventType, PxPosition, State,
    accesskit::{Action, Rect, Role},
    focus, remember, tessera,
    testing::{TestProbe, UiTest},
};

use crate::{
    boxed::boxed,
    md3::{button::button, surface::surface, theme::material_theme},
    spacer::spacer,
};

use super::{BottomSheetController, BottomSheetExpansion, bottom_sheet};

#[tessera]
fn clipped_anchor_fixture(background_clicks: TestProbe<usize>) {
    let controller = remember(|| BottomSheetController::new(false));
    material_theme().child(move || {
        let background_clicks = background_clicks.clone();
        boxed()
            .modifier(Modifier::new().fill_max_size())
            .children(move || {
                boxed()
                    .modifier(Modifier::new().size(Dp(100.0), Dp(60.0)).clip_to_bounds())
                    .children(move || {
                        button()
                            .accessibility_label("Open options")
                            .on_click(move || controller.with_mut(BottomSheetController::open));
                        bottom_sheet(controller)
                            .partial_height(Dp(200.0))
                            .bottom_sheet_content(|| {
                                spacer().modifier(Modifier::new().semantics(SemanticsArgs {
                                    test_tag: Some("sheet-content".into()),
                                    ..Default::default()
                                }));
                            });
                    });
                let background_clicks = background_clicks.clone();
                button()
                    .accessibility_label("Background action")
                    .modifier(Modifier::new().offset(Dp(140.0), Dp::ZERO))
                    .on_click(move || background_clicks.with_mut(|count| *count += 1));
            });
    });
}

#[test]
fn sheet_escapes_anchor_clip_and_keeps_background_blocked_until_exit() {
    let background_clicks = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 600)
        .content(|| clipped_anchor_fixture(background_clicks.clone()));
    ui.frame();
    ui.click_at(PxPosition::from_f32_xy(20.0, 20.0));
    let shown = ui.frames(64);
    assert_eq!(shown.node("sheet-content").bounds().y.0, 448);
    let scrim_point = PxPosition::from_f32_xy(160.0, 20.0);
    ui.click_at(scrim_point);
    assert_eq!(background_clicks.get(), 0);
    ui.click_at(scrim_point);
    assert_eq!(background_clicks.get(), 0);
    ui.frames(64);
    ui.click_at(scrim_point);
    assert_eq!(background_clicks.get(), 1);
}

#[derive(Clone, Copy, Default)]
struct FixtureHandles {
    controller: Option<State<BottomSheetController>>,
    partial: Option<Dp>,
    closes: usize,
}

#[tessera]
fn fixture(observed: tessera_ui::testing::TestProbe<FixtureHandles>) {
    let controller = remember(|| BottomSheetController::new(true));
    observed.with_mut(|handles| handles.controller = Some(controller));
    material_theme().child(move || {
        let observed = observed.clone();
        surface()
            .modifier(Modifier::new().fill_max_size())
            .child(|| {});
        bottom_sheet(controller)
            .partial_height_optional(observed.get().partial)
            .accessibility_label("Resizable sheet")
            .on_close_request(move || {
                observed.with_mut(|handles| handles.closes += 1);
                controller.with_mut(BottomSheetController::close);
            })
            .bottom_sheet_content(|| {
                spacer().modifier(Modifier::new().height(Dp(120.0)));
            });
    });
}

fn bounds(renderer: &UiTest, label: &str) -> Rect {
    renderer
        .accessibility_snapshot()
        .unwrap()
        .nodes
        .into_iter()
        .find(|(_, node)| node.label() == Some(label) && node.role() != Role::Label)
        .unwrap_or_else(|| panic!("missing {label}"))
        .1
        .bounds()
        .unwrap()
}

fn tap(renderer: &mut UiTest, point: PxPosition) {
    renderer.pointer_move(MOUSE_POINTER_ID, point);
    renderer.pointer_press(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
    renderer.frames(1);
    renderer.pointer_release(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
    renderer.frames(4);
}

fn check_handle() {
    let observed = tessera_ui::testing::TestProbe::new(FixtureHandles {
        partial: Some(Dp(240.0)),
        ..Default::default()
    });
    let mut renderer = UiTest::new()
        .viewport(400, 640)
        .frame_step(Duration::from_millis(20))
        .content(|| fixture(observed.clone()));
    renderer.frames(8);
    let controller = observed.get().controller.unwrap();
    let tree = renderer.accessibility_snapshot().unwrap();
    let (handle_id, handle) = tree
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Drag handle"))
        .unwrap();
    assert_eq!(handle.role(), Role::Button);
    assert!(handle.supports_action(Action::Click));
    assert_eq!(handle.bounds().unwrap().height(), 48.0);
    assert_eq!(handle.bounds().unwrap().width(), 400.0);
    assert_eq!(bounds(&renderer, "Resizable sheet").height(), 240.0);
    assert!(focus::request_move_focus(FocusDirection::Next));
    renderer.frames(4);
    assert_eq!(renderer.accessibility_snapshot().unwrap().focus, *handle_id);
    let handle = bounds(&renderer, "Drag handle");
    let point = PxPosition::from_f32_xy(
        ((handle.x0 + handle.x1) / 2.0) as f32,
        ((handle.y0 + handle.y1) / 2.0) as f32,
    );
    tap(&mut renderer, point);
    assert_eq!(
        controller.with(BottomSheetController::expansion),
        BottomSheetExpansion::Expanded
    );
    let expanding = bounds(&renderer, "Resizable sheet").height();
    assert!(
        expanding > 240.0 && expanding < 568.0,
        "expansion must animate through intermediate heights: {expanding}"
    );
    renderer.frames(40);
    assert_eq!(bounds(&renderer, "Resizable sheet").height(), 568.0);
    assert!(controller.with(BottomSheetController::is_open));
    assert_eq!(observed.get().closes, 0);
    let tree = renderer.accessibility_snapshot().unwrap();
    let handle_id = tree
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Drag handle"))
        .unwrap()
        .0;
    assert!(renderer.accessibility_action(handle_id, Action::Click));
    renderer.frames(4);
    assert_eq!(
        controller.with(BottomSheetController::expansion),
        BottomSheetExpansion::PartiallyExpanded
    );
    let collapsing = bounds(&renderer, "Resizable sheet").height();
    assert!(
        collapsing > 240.0 && collapsing < 568.0,
        "collapse must animate through intermediate heights: {collapsing}"
    );
    renderer.frames(40);
    assert_eq!(bounds(&renderer, "Resizable sheet").height(), 240.0);
    assert_eq!(renderer.accessibility_snapshot().unwrap().focus, handle_id);
    let handle = bounds(&renderer, "Drag handle");
    let point = PxPosition::from_f32_xy(
        ((handle.x0 + handle.x1) / 2.0) as f32,
        ((handle.y0 + handle.y1) / 2.0) as f32,
    );
    renderer.pointer_move(MOUSE_POINTER_ID, point);
    renderer.pointer_press(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
    renderer.frames(1);
    let moved = PxPosition::from_f32_xy(point.x, point.y + 20.0);
    renderer.pointer_move(MOUSE_POINTER_ID, moved);
    renderer.frames(2);
    assert!(bounds(&renderer, "Drag handle").y0 > handle.y0 + 5.0);
    // Hold past the velocity tracker's idle cutoff so release is not a fling.
    renderer.frames(6);
    renderer.pointer_release(MOUSE_POINTER_ID, moved, PressKeyEventType::Left);
    renderer.frames(40);
    assert_eq!(
        controller.with(BottomSheetController::expansion),
        BottomSheetExpansion::PartiallyExpanded
    );
    assert_eq!(bounds(&renderer, "Resizable sheet").height(), 240.0);
    assert_eq!(
        observed.get().closes,
        0,
        "a short drag must settle without toggling or dismissing"
    );
    tap(&mut renderer, PxPosition::from_f32_xy(10.0, 10.0));
    assert_eq!(observed.get().closes, 1);
    assert!(!controller.with(BottomSheetController::is_open));
}

#[test]
fn gpu_bottom_sheet_handle_cycles_real_heights_without_activating_after_a_drag() {
    crate::test_utils::run_isolated_test(
        "md3::bottom_sheet::accessibility_tests::gpu_bottom_sheet_handle_cycles_real_heights_without_activating_after_a_drag",
        check_handle,
    );
}

fn move_handle(
    renderer: &mut UiTest,
    observed: &tessera_ui::testing::TestProbe<FixtureHandles>,
    scale: f64,
    distance: f32,
) -> PxPosition {
    let handle = bounds(renderer, "Drag handle");
    let start = PxPosition::from_f32_xy(
        ((handle.x0 + handle.x1) * 0.5) as f32,
        ((handle.y0 + handle.y1) * 0.5) as f32,
    );
    renderer.pointer_move(MOUSE_POINTER_ID, start);
    renderer.pointer_press(MOUSE_POINTER_ID, start, PressKeyEventType::Left);
    renderer.frames(1);
    let direction = distance.signum();
    renderer.pointer_move(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(start.x, start.y + direction * 4.0 * scale as f32),
    );
    renderer.frames(1);
    let end = PxPosition::from_f32_xy(start.x, start.y + distance * scale as f32);
    renderer.pointer_move(MOUSE_POINTER_ID, end);
    renderer.frames(1);
    assert!(observed.get().controller.unwrap().with(|c| c.is_dragging));
    // Input dispatch follows layout; publish the updated height on the next
    // frame.
    renderer.frames(1);
    end
}

fn release_handle(renderer: &mut UiTest, point: PxPosition) {
    renderer.frames(6);
    renderer.pointer_release(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
    renderer.frames(40);
}

fn assert_sheet_height(renderer: &UiTest, height: f64, scale: f64) {
    let sheet = bounds(renderer, "Resizable sheet");
    assert_eq!(sheet.height(), height * scale);
    assert_eq!(sheet.y0, (640.0 - height) * scale);
    assert_eq!(sheet.y1, 640.0 * scale);
}

fn check_handle_resize(scale: f64) {
    let observed = tessera_ui::testing::TestProbe::new(FixtureHandles {
        partial: Some(Dp(240.0)),
        ..Default::default()
    });
    let mut renderer = UiTest::new()
        .viewport((400.0 * scale) as u32, (640.0 * scale) as u32)
        .scale_factor(scale)
        .frame_step(Duration::from_millis(20))
        .content(|| fixture(observed.clone()));
    renderer.frames(8);
    let controller = observed.get().controller.unwrap();
    assert!(focus::request_move_focus(FocusDirection::Next));
    renderer.frames(4);
    let tree = renderer.accessibility_snapshot().unwrap();
    let focus = tree.focus;
    let handle_id = tree
        .nodes
        .iter()
        .find(|(_, node)| node.label() == Some("Drag handle"))
        .unwrap()
        .0;
    assert_eq!(focus, handle_id);
    assert_sheet_height(&renderer, 240.0, scale);

    let point = move_handle(&mut renderer, &observed, scale, -220.0);
    assert_sheet_height(&renderer, 456.0, scale);
    assert_eq!(
        controller.with(BottomSheetController::expansion),
        BottomSheetExpansion::PartiallyExpanded
    );
    release_handle(&mut renderer, point);
    assert_sheet_height(&renderer, 568.0, scale);
    assert_eq!(
        controller.with(BottomSheetController::expansion),
        BottomSheetExpansion::Expanded
    );
    assert_eq!(renderer.accessibility_snapshot().unwrap().focus, focus);
    assert!(controller.with(BottomSheetController::is_open));
    assert_eq!(observed.get().closes, 0);

    let point = move_handle(&mut renderer, &observed, scale, 220.0);
    assert_sheet_height(&renderer, 352.0, scale);
    release_handle(&mut renderer, point);
    assert_sheet_height(&renderer, 240.0, scale);
    assert_eq!(
        controller.with(BottomSheetController::expansion),
        BottomSheetExpansion::PartiallyExpanded
    );
    assert_eq!(
        observed.get().closes,
        0,
        "resizing to partial must not dismiss"
    );

    let point = move_handle(&mut renderer, &observed, scale, -20.0);
    assert_sheet_height(&renderer, 256.0, scale);
    release_handle(&mut renderer, point);
    assert_sheet_height(&renderer, 240.0, scale);
    assert_eq!(
        controller.with(BottomSheetController::expansion),
        BottomSheetExpansion::PartiallyExpanded
    );

    move_handle(&mut renderer, &observed, scale, -220.0);
    assert_sheet_height(&renderer, 456.0, scale);
    renderer.inject_pointer(PointerChange::new(
        tessera_ui::time::Instant::now(),
        MOUSE_POINTER_ID,
        CursorEventContent::Cancelled(PressKeyEventType::Left),
        GestureState::TapCandidate,
    ));
    renderer.frames(40);
    assert_sheet_height(&renderer, 240.0, scale);
    assert_eq!(
        controller.with(BottomSheetController::expansion),
        BottomSheetExpansion::PartiallyExpanded
    );
    assert_eq!(renderer.accessibility_snapshot().unwrap().focus, focus);
    assert!(controller.with(BottomSheetController::is_open));
    assert_eq!(
        observed.get().closes,
        0,
        "short and cancelled resizes must not activate"
    );
}

#[test]
fn gpu_bottom_sheet_handle_resizes_between_anchors_and_cancels() {
    crate::test_utils::run_isolated_test(
        "md3::bottom_sheet::accessibility_tests::gpu_bottom_sheet_handle_resizes_between_anchors_and_cancels",
        || check_handle_resize(1.0),
    );
}

#[test]
fn gpu_bottom_sheet_handle_resizes_between_anchors_at_fractional_density() {
    crate::test_utils::run_isolated_test(
        "md3::bottom_sheet::accessibility_tests::gpu_bottom_sheet_handle_resizes_between_anchors_at_fractional_density",
        || check_handle_resize(1.5),
    );
}

#[test]
fn gpu_bottom_sheet_natural_height_and_small_viewport_remain_bounded() {
    crate::test_utils::run_isolated_test(
        "md3::bottom_sheet::accessibility_tests::gpu_bottom_sheet_natural_height_and_small_viewport_remain_bounded",
        || {
            let observed = tessera_ui::testing::TestProbe::default();
            let mut renderer = UiTest::new()
                .viewport(400, 640)
                .content(|| fixture(observed.clone()));
            renderer.frames(8);
            assert_eq!(bounds(&renderer, "Resizable sheet").height(), 168.0);
            let controller = observed.get().controller.unwrap();
            controller.with_mut(BottomSheetController::expand);
            renderer.frames(40);
            assert_eq!(bounds(&renderer, "Resizable sheet").height(), 568.0);
            for (width, expected_width, expected_left, expected_top) in [
                (640, 640.0, 0.0, 72.0),
                (641, 529.0, 56.0, 56.0),
                (700, 588.0, 56.0, 56.0),
                (752, 640.0, 56.0, 56.0),
                (800, 640.0, 80.0, 56.0),
            ] {
                renderer.resize(width, 640);
                renderer.frames(8);
                let sheet = bounds(&renderer, "Resizable sheet");
                assert_eq!(sheet.width(), expected_width, "viewport width {width}");
                assert_eq!(sheet.x0, expected_left, "viewport width {width}");
                assert_eq!(sheet.y0, expected_top, "viewport width {width}");
                assert_eq!(sheet.y1, 640.0, "viewport width {width}");
            }
            renderer.resize(400, 640);
            controller.with_mut(BottomSheetController::partially_expand);
            renderer.frames(40);
            assert_eq!(bounds(&renderer, "Resizable sheet").height(), 168.0);
            renderer.resize(400, 100);
            renderer.frames(8);
            assert_eq!(bounds(&renderer, "Resizable sheet").height(), 28.0);
            let tree = renderer.accessibility_snapshot().unwrap();
            let handle = tree
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some("Drag handle"))
                .unwrap()
                .1
                .clone();
            assert!(
                handle.is_disabled(),
                "one available height cannot offer a false resize action"
            );
            assert!(!handle.supports_action(Action::Click));
            assert!(controller.with(BottomSheetController::is_open));
            controller.with_mut(BottomSheetController::close);
            renderer.frames(40);
            controller.with_mut(BottomSheetController::expand);
            assert!(!controller.with(BottomSheetController::is_open));
            controller.with_mut(BottomSheetController::partially_expand);
            assert!(!controller.with(BottomSheetController::is_open));
        },
    );
}

#[test]
fn bottom_sheet_predictive_back_scales_around_bottom_center_with_standard_curve() {
    let observed = tessera_ui::testing::TestProbe::new(FixtureHandles {
        partial: Some(Dp(240.0)),
        ..Default::default()
    });
    let mut renderer = UiTest::new()
        .viewport(400, 640)
        .frame_step(Duration::from_millis(16))
        .content(|| fixture(observed.clone()));
    renderer.frames(8);
    let controller = observed.get().controller.expect("mounted controller");
    let initial = bounds(&renderer, "Resizable sheet");
    assert_eq!(
        (initial.x0, initial.x1, initial.y0, initial.y1),
        (0.0, 400.0, 400.0, 640.0)
    );

    renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Started(
        tessera_ui::system_back::BackSwipeEdge::Left,
    ));
    renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Progress {
        progress: 0.25,
        edge: tessera_ui::system_back::BackSwipeEdge::Left,
    });
    renderer.frames(1);
    let mid = bounds(&renderer, "Resizable sheet");

    renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Progress {
        progress: 1.0,
        edge: tessera_ui::system_back::BackSwipeEdge::Left,
    });
    renderer.frames(1);
    let full = bounds(&renderer, "Resizable sheet");

    assert!((full.x0 - 32.0).abs() < 0.5, "got {full:?}");
    assert!((full.x1 - 384.0).abs() < 0.5, "got {full:?}");
    assert!(
        (full.y1 - 640.0).abs() < 0.5,
        "bottom must stay pinned: {full:?}"
    );
    assert!(full.y0 > 420.0 && full.y0 < 440.0, "got {full:?}");
    assert!(
        mid.x0 / full.x0 > 0.65,
        "25% raw progress must follow predictive back easing: mid={mid:?}, full={full:?}"
    );
    assert!(renderer.run(|| controller.with(BottomSheetController::is_open)));

    renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Cancelled);
    renderer.frames(24);
    let restored = bounds(&renderer, "Resizable sheet");
    assert_eq!(restored, initial);

    renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Committed);
    assert_eq!(observed.get().closes, 1);
    assert!(!renderer.run(|| controller.with(BottomSheetController::is_open)));
}

#[tessera]
fn body_drag_fixture(
    observed: tessera_ui::testing::TestProbe<(Option<State<BottomSheetController>>, usize, usize)>,
) {
    let controller = remember(|| BottomSheetController::new(true));
    observed.with_mut(|state| state.0 = Some(controller));
    material_theme().child(move || {
        let click_probe = observed.clone();
        let close_probe = observed.clone();
        surface()
            .modifier(Modifier::new().fill_max_size())
            .child(|| {});
        bottom_sheet(controller)
            .partial_height(Dp(240.0))
            .accessibility_label("Body draggable sheet")
            .on_close_request(move || {
                close_probe.with_mut(|state| state.2 += 1);
                controller.with_mut(BottomSheetController::close);
            })
            .bottom_sheet_content(move || {
                let click_probe = click_probe.clone();
                button()
                    .accessibility_label("Sheet action")
                    .on_click(move || {
                        click_probe.with_mut(|state| state.1 += 1);
                    });
                spacer().modifier(Modifier::new().height(Dp(120.0)));
            });
    });
}

#[test]
fn bottom_sheet_body_drags_anywhere_preserves_button_taps_and_continues_release_velocity() {
    let observed = tessera_ui::testing::TestProbe::default();
    let mut renderer = UiTest::new()
        .viewport(400, 640)
        .frame_step(Duration::from_millis(16))
        .content(|| body_drag_fixture(observed.clone()));
    renderer.frames(8);
    let controller = observed.get().0.expect("mounted controller");

    // 1. Tapping a child button inside the body activates the button without dragging the sheet.
    let btn = bounds(&renderer, "Sheet action");
    let btn_center = PxPosition::from_f32_xy(
        ((btn.x0 + btn.x1) * 0.5) as f32,
        ((btn.y0 + btn.y1) * 0.5) as f32,
    );
    tap(&mut renderer, btn_center);
    assert_eq!(observed.get().1, 1);
    assert_eq!(observed.get().2, 0);

    // 2. Dragging downward on the non-handle body surface (y = 580) drags the sheet smoothly
    // and upon fast release continues downward monotonically without upward counter-spring bounce.
    let body_start = PxPosition::from_f32_xy(200.0, 560.0);
    renderer.touch_start(1, body_start);
    renderer.frames(1);
    renderer.touch_move(1, PxPosition::from_f32_xy(200.0, 580.0));
    renderer.frames(1);
    renderer.touch_move(1, PxPosition::from_f32_xy(200.0, 610.0));
    renderer.frames(1);
    let mid_drag_y = bounds(&renderer, "Body draggable sheet").y0;
    assert!(
        mid_drag_y > 420.0,
        "dragging non-handle sheet body must move the sheet downward: y0={mid_drag_y}"
    );
    renderer.touch_end(1);
    renderer.frames(1);
    let release_y0 = bounds(&renderer, "Body draggable sheet").y0;
    assert_eq!(observed.get().2, 1);
    assert!(!controller.with(BottomSheetController::is_open));

    // Verify monotonic downward exit (no upward stall/reversal from fighting SheetDrag spring!).
    renderer.frames(1);
    let next_y0 = bounds(&renderer, "Body draggable sheet").y0;
    assert!(
        next_y0 > release_y0,
        "dismissal must continue downward immediately after release: release_y0={release_y0}, next_y0={next_y0}"
    );
}

#[tessera]
fn non_dismissible_fixture(observed: TestProbe<FixtureHandles>) {
    let controller = remember(|| BottomSheetController::new(true));
    observed.with_mut(|handles| handles.controller = Some(controller));
    material_theme().child(move || {
        let observed = observed.clone();
        surface()
            .modifier(Modifier::new().fill_max_size())
            .child(|| {});
        bottom_sheet(controller)
            .partial_height_optional(observed.get().partial)
            .accessibility_label("Locked sheet")
            .on_close_request(move || {
                observed.with_mut(|handles| handles.closes += 1);
            })
            .bottom_sheet_content(|| {
                spacer().modifier(Modifier::new().height(Dp(120.0)));
            });
    });
}

#[test]
fn non_dismissible_bottom_sheet_springs_back_after_committed_system_back() {
    let observed = TestProbe::new(FixtureHandles {
        partial: Some(Dp(240.0)),
        ..Default::default()
    });
    let mut renderer = UiTest::new()
        .viewport(400, 640)
        .frame_step(Duration::from_millis(16))
        .content(|| non_dismissible_fixture(observed.clone()));
    renderer.frames(8);
    let controller = observed.get().controller.expect("mounted controller");
    let initial = bounds(&renderer, "Locked sheet");
    assert_eq!(
        (initial.x0, initial.x1, initial.y0, initial.y1),
        (0.0, 400.0, 400.0, 640.0)
    );

    renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Started(
        tessera_ui::system_back::BackSwipeEdge::Left,
    ));
    renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Progress {
        progress: 0.8,
        edge: tessera_ui::system_back::BackSwipeEdge::Left,
    });
    renderer.frames(1);
    let preview = bounds(&renderer, "Locked sheet");
    assert!(
        preview.width() < initial.width() - 20.0 && preview.height() < initial.height() - 10.0,
        "preview must shrink: initial={initial:?}, preview={preview:?}"
    );

    renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Committed);
    assert_eq!(observed.get().closes, 1);
    assert!(renderer.run(|| controller.with(BottomSheetController::is_open)));
    renderer.frames(4);
    let springing = bounds(&renderer, "Locked sheet");
    assert!(
        springing.width() > preview.width() && springing.width() < initial.width(),
        "width must spring back through intermediate bounds: preview={preview:?}, springing={springing:?}, initial={initial:?}"
    );
    assert!(
        springing.height() > preview.height() && springing.height() < initial.height(),
        "height must spring back through intermediate bounds: preview={preview:?}, springing={springing:?}, initial={initial:?}"
    );

    renderer.frames(40);
    let restored = bounds(&renderer, "Locked sheet");
    assert!((restored.x0 - initial.x0).abs() < 0.5);
    assert!((restored.x1 - initial.x1).abs() < 0.5);
    assert!((restored.y0 - initial.y0).abs() < 0.5);
    assert!((restored.y1 - initial.y1).abs() < 0.5);
}

#[test]
fn bottom_sheet_toggle_expansion_animates_through_intermediate_heights() {
    let observed = TestProbe::new(FixtureHandles {
        partial: Some(Dp(240.0)),
        ..Default::default()
    });
    let mut renderer = UiTest::new()
        .viewport(400, 640)
        .frame_step(Duration::from_millis(16))
        .content(|| fixture(observed.clone()));
    renderer.frames(8);
    let controller = observed.get().controller.expect("mounted controller");
    assert_eq!(bounds(&renderer, "Resizable sheet").height(), 240.0);

    controller.with_mut(BottomSheetController::toggle_expansion);
    renderer.frames(5);
    let mid_expand = bounds(&renderer, "Resizable sheet").height();
    assert!(
        mid_expand > 250.0 && mid_expand < 558.0,
        "expanding must animate through intermediate heights: {mid_expand}"
    );
    renderer.frames(40);
    assert_eq!(bounds(&renderer, "Resizable sheet").height(), 568.0);

    controller.with_mut(BottomSheetController::toggle_expansion);
    renderer.frames(5);
    let mid_collapse = bounds(&renderer, "Resizable sheet").height();
    assert!(
        mid_collapse > 250.0 && mid_collapse < 558.0,
        "collapsing must animate through intermediate heights: {mid_collapse}"
    );
    renderer.frames(40);
    assert_eq!(bounds(&renderer, "Resizable sheet").height(), 240.0);
}
