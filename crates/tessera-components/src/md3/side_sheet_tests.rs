use std::time::Duration;

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Dp, Modifier, PxPosition, RenderSlot, State, remember,
    system_back::{BackSwipeEdge, SystemBackEvent},
    tessera,
    testing::UiTest,
};

use crate::{
    boxed::boxed,
    column::column,
    md3::{
        navigation_drawer::navigation_drawer_item,
        navigation_rail::{navigation_rail, navigation_rail_item},
        theme::material_theme,
    },
};

use super::{SideSheetController, SideSheetPosition, modal_side_sheet, standard_side_sheet};

#[derive(Clone, Default)]
struct FixtureOutput {
    open: Option<State<SideSheetController>>,
    dimensions: Option<State<(Dp, Dp)>>,
}

fn tag(name: &str) -> Modifier {
    Modifier::new().semantics(SemanticsArgs {
        test_tag: Some(name.to_owned()),
        ..Default::default()
    })
}

#[tessera]
fn fixture(
    case: (bool, SideSheetPosition, i32),
    output: tessera_ui::testing::TestProbe<FixtureOutput>,
) {
    let (modal, position, width) = case;
    let open = remember(|| SideSheetController::new(true));
    output.with_mut(|output| output.open = Some(open));
    material_theme().child(move || {
        column()
            .modifier(Modifier::new().width(Dp(700.0)))
            .children(move || {
                let main = RenderSlot::new(move || {
                    boxed()
                        .modifier(tag("host").size(Dp(f64::from(width)), Dp(480.0)))
                        .children(|| {});
                });
                let sheet = RenderSlot::new(|| {
                    boxed().modifier(tag("sheet").fill_max_size()).children(|| {
                        navigation_rail().expanded(true).content(move |rail_scope| {
                            for index in 0..3 {
                                boxed()
                                    .modifier(tag(&format!("destination-{index}")))
                                    .children(move || {
                                        navigation_rail_item(rail_scope)
                                            .label(format!("Destination {index}"));
                                    });
                            }
                        });
                    });
                });
                if modal {
                    main.render();
                    modal_side_sheet(open)
                        .position(position)
                        .on_close_request(move || open.with_mut(SideSheetController::close))
                        .side_sheet_content_shared(sheet);
                } else {
                    standard_side_sheet()
                        .controller(open)
                        .position(position)
                        .on_close_request(move || open.with_mut(SideSheetController::close))
                        .main_content_shared(main)
                        .side_sheet_content_shared(sheet);
                }
            });
    });
}

#[test]
fn intrinsic_hosts_bound_side_sheets_and_keep_destinations_separate_and_scrims_clickable() {
    crate::test_utils::run_isolated_test(
        "md3::side_sheet::host_tests::intrinsic_hosts_bound_side_sheets_and_keep_destinations_separate_and_scrims_clickable",
        || {
            for modal in [true, false] {
                for position in [SideSheetPosition::Start, SideSheetPosition::End] {
                    for width in [320, 600] {
                        let case = (modal, position, width);
                        let output = tessera_ui::testing::TestProbe::default();
                        let mut session = UiTest::new()
                            .content(|| fixture(case, output.clone()))
                            .viewport(800, 600);
                        session.frame();
                        let snapshot = session.advance(Duration::from_millis(1_000));
                        snapshot.node("host").size(width, 480);
                        let sheet = snapshot.node("sheet").bounds();
                        let expected_sheet_width = if modal { 352 } else { width.min(400) - 48 };
                        assert_eq!(sheet.width.0, expected_sheet_width);
                        assert_eq!(
                            sheet.height.0,
                            if modal { 552 } else { 432 },
                            "modal sheets use window bounds; standard sheets use their host"
                        );
                        let expected_x = if position == SideSheetPosition::End {
                            if modal {
                                424
                            } else {
                                (width - 400).max(0) + 24
                            }
                        } else {
                            24
                        };
                        assert_eq!(sheet.x.0, expected_x);
                        let mut previous_bottom = sheet.y.0;
                        for index in 0..3 {
                            let item = snapshot.node(&format!("destination-{index}")).bounds();
                            assert!(
                                item.height.0 >= 48,
                                "navigation targets must retain usable height"
                            );
                            assert!(item.y.0 >= previous_bottom, "destinations must not overlap");
                            previous_bottom = item.y.0 + item.height.0;
                        }
                        if modal && width == 600 {
                            let x = if position == SideSheetPosition::Start {
                                550.0
                            } else {
                                50.0
                            };
                            let point = PxPosition::from_f32_xy(x, 300.0);
                            session.click_at(point);
                            assert!(
                                !output
                                    .get()
                                    .open
                                    .expect("mounted sheet visibility")
                                    .with(SideSheetController::is_open),
                                "the area outside the sheet must have a dismissible scrim"
                            );
                        }
                    }
                }
            }
        },
    );
}

#[test]
fn modal_sheet_previews_back_without_closing_until_commit() {
    let output = tessera_ui::testing::TestProbe::default();
    let mut session = UiTest::new()
        .viewport(800, 600)
        .content(|| fixture((true, SideSheetPosition::Start, 600), output.clone()));
    session.frame();
    session.advance(Duration::from_millis(1_000));
    let initial = session
        .inspect_components()
        .tagged("sheet")
        .bounds()
        .expect("sheet bounds");
    let open = output.get().open.expect("mounted sheet");

    session.dispatch_system_back(SystemBackEvent::Started(BackSwipeEdge::Right));
    session.dispatch_system_back(SystemBackEvent::Progress {
        progress: 0.25,
        edge: BackSwipeEdge::Right,
    });
    session.advance(Duration::from_millis(16));
    let mid_preview = session
        .inspect_components()
        .tagged("sheet")
        .bounds()
        .expect("mid preview bounds");
    session.dispatch_system_back(SystemBackEvent::Progress {
        progress: 1.0,
        edge: BackSwipeEdge::Right,
    });
    session.advance(Duration::from_millis(16));
    let full_preview = session
        .inspect_components()
        .tagged("sheet")
        .bounds()
        .expect("full preview bounds");

    let initial_right = initial.x + initial.width;
    let mid_retract = initial_right - (mid_preview.x + mid_preview.width);
    let full_retract = initial_right - (full_preview.x + full_preview.width);
    assert!(
        full_retract >= 20.0 && full_retract <= 26.0,
        "full side-sheet back preview must stay bounded near 24dp instead of sliding off-screen: initial={initial:?}, full={full_preview:?}"
    );
    assert!(
        mid_retract / full_retract > 0.65,
        "25% raw progress must follow the decelerating predictive back curve: mid={mid_retract}, full={full_retract}"
    );
    assert!(full_preview.y > initial.y + 12.0);
    assert!(session.run(|| open.with(SideSheetController::is_open)));

    session.dispatch_system_back(SystemBackEvent::Cancelled);
    session.frames(24);
    let restored = session
        .inspect_components()
        .tagged("sheet")
        .bounds()
        .expect("restored bounds");
    assert!((restored.x - initial.x).abs() < 0.5);
    assert!((restored.y - initial.y).abs() < 0.5);
    assert!((restored.width - initial.width).abs() < 0.5);
    assert!((restored.height - initial.height).abs() < 0.5);
    session.dispatch_system_back(SystemBackEvent::Committed);
    assert!(!session.run(|| open.with(SideSheetController::is_open)));
}

#[test]
fn attached_edge_back_pins_vertical_edges_and_standard_side_sheet_closes_on_system_back() {
    // 1. Attached edge (Start + Left) pins top and bottom edges while shrinking width.
    let output = tessera_ui::testing::TestProbe::default();
    let mut modal_session = UiTest::new()
        .viewport(800, 600)
        .content(|| fixture((true, SideSheetPosition::Start, 600), output.clone()));
    modal_session.frame();
    modal_session.advance(Duration::from_millis(1_000));
    let initial = modal_session
        .inspect_components()
        .tagged("sheet")
        .bounds()
        .expect("sheet bounds");
    modal_session.dispatch_system_back(SystemBackEvent::Started(BackSwipeEdge::Left));
    modal_session.dispatch_system_back(SystemBackEvent::Progress {
        progress: 1.0,
        edge: BackSwipeEdge::Left,
    });
    modal_session.advance(Duration::from_millis(16));
    let attached_preview = modal_session
        .inspect_components()
        .tagged("sheet")
        .bounds()
        .expect("attached preview bounds");
    assert!(
        attached_preview.width < initial.width - 18.0,
        "attached-edge swipe must horizontally squish sheet: initial={initial:?}, preview={attached_preview:?}"
    );
    assert!(
        (attached_preview.y - initial.y).abs() < 1.5
            && ((attached_preview.y + attached_preview.height) - (initial.y + initial.height))
                .abs()
                < 1.5,
        "attached-edge swipe must keep top and bottom vertically docked: initial={initial:?}, preview={attached_preview:?}"
    );

    // 2. Standard side sheet intercepts system back and closes instead of leaking back to host.
    let std_output = tessera_ui::testing::TestProbe::default();
    let mut std_session = UiTest::new()
        .viewport(800, 600)
        .content(|| fixture((false, SideSheetPosition::End, 600), std_output.clone()));
    std_session.frame();
    std_session.advance(Duration::from_millis(1_000));
    let std_open = std_output.get().open.expect("mounted standard sheet");
    assert!(std_session.run(|| std_open.with(SideSheetController::is_open)));
    std_session.dispatch_system_back(SystemBackEvent::Started(BackSwipeEdge::Right));
    std_session.dispatch_system_back(SystemBackEvent::Progress {
        progress: 0.5,
        edge: BackSwipeEdge::Right,
    });
    std_session.advance(Duration::from_millis(16));
    assert!(std_session.run(|| std_open.with(SideSheetController::is_open)));
    std_session.dispatch_system_back(SystemBackEvent::Committed);
    assert!(!std_session.run(|| std_open.with(SideSheetController::is_open)));
}

#[tessera]
fn configured_fixture(
    case: (bool, SideSheetPosition, i32),
    output: tessera_ui::testing::TestProbe<FixtureOutput>,
) {
    let (_, _, width) = case;
    let open = remember(|| SideSheetController::new(true));
    let dimensions = remember(|| (Dp(360.0), Dp::ZERO));
    output.with_mut(|output| output.open = Some(open));
    output.with_mut(|output| output.dimensions = Some(dimensions));
    material_theme().child(move || {
        column()
            .modifier(Modifier::new().fill_max_size())
            .children(move || {
                boxed()
                    .modifier(
                        tag("configured-host")
                            .size(Dp(f64::from(width)), Dp(480.0))
                            .clip_to_bounds(),
                    )
                    .children(move || {
                        modal_side_sheet(open)
                            .position(SideSheetPosition::Start)
                            .max_width(dimensions.with(|value| value.0))
                            .content_padding(dimensions.with(|value| value.1))
                            .on_close_request(move || open.with_mut(SideSheetController::close))
                            .side_sheet_content(|| {
                                column()
                                    .modifier(
                                        tag("configured-sheet")
                                            .fill_max_size()
                                            .padding_all(Dp(12.0)),
                                    )
                                    .children(|| {
                                        navigation_drawer_item()
                                            .label("Inbox")
                                            .modifier(tag("configured-destination"));
                                    });
                            });
                    });
            });
    });
}

#[test]
fn configured_modal_width_and_padding_remeasure_the_actual_sheet_and_preserve_scrim_boundary() {
    crate::test_utils::run_isolated_test(
        "md3::side_sheet::host_tests::configured_modal_width_and_padding_remeasure_the_actual_sheet_and_preserve_scrim_boundary",
        || {
            for width in [600, 320] {
                let case = (true, SideSheetPosition::Start, width);
                let output = tessera_ui::testing::TestProbe::default();
                let mut session = UiTest::new()
                    .content(|| configured_fixture(case, output.clone()))
                    .viewport(800, 600);
                session.frame();
                let initial = session.advance(Duration::from_millis(1_000));
                initial.node("configured-host").size(width, 480);
                initial
                    .node("configured-sheet")
                    .size(360, 600)
                    .position(0, 0);
                initial
                    .node("configured-destination")
                    .size(336, 56)
                    .position(12, 12);
                let dimensions = output.get().dimensions.expect("mounted sheet dimensions");
                dimensions.with_mut(|value| value.0 = Dp(300.0));
                let resized = session.frames(1);
                resized.node("configured-sheet").size(300, 600);
                resized.node("configured-destination").size(276, 56);
                dimensions.with_mut(|value| value.1 = Dp(16.0));
                let padded = session.frames(1);
                padded.node("configured-sheet").rect(16, 16, 268, 568);
                padded.node("configured-destination").rect(28, 28, 244, 56);
                if width == 600 {
                    dimensions.set((Dp(360.0), Dp::ZERO));
                    session.frames(1);
                    session.click_at(PxPosition::from_f32_xy(355.0, 240.0));
                    assert!(
                        output
                            .get()
                            .open
                            .expect("mounted sheet visibility")
                            .with(SideSheetController::is_open),
                        "the sheet's blank ending inset must still block scrim activation"
                    );
                    session.click_at(PxPosition::from_f32_xy(380.0, 240.0));
                    assert!(
                        !output
                            .get()
                            .open
                            .expect("mounted sheet visibility")
                            .with(SideSheetController::is_open),
                        "the old 360–400dp sheet band must now belong to the scrim"
                    );
                }
            }
        },
    );
}

#[test]
fn configured_modal_dimensions_keep_nonfinite_and_negative_inputs_out_of_constraints() {
    crate::test_utils::run_isolated_test(
        "md3::side_sheet::host_tests::configured_modal_dimensions_keep_nonfinite_and_negative_inputs_out_of_constraints",
        || {
            let case = (true, SideSheetPosition::Start, 600);
            let output = tessera_ui::testing::TestProbe::default();
            let mut session = UiTest::new()
                .content(|| configured_fixture(case, output.clone()))
                .viewport(800, 600);
            session.frame();
            session.advance(Duration::from_millis(1_000));
            let dimensions = output.get().dimensions.expect("mounted sheet dimensions");
            for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
                dimensions.set((Dp(value), Dp(value)));
                let snapshot = session.frames(1);
                snapshot.node("configured-sheet").rect(24, 24, 352, 552);
            }
            dimensions.set((Dp(360.0), Dp(-16.0)));
            let snapshot = session.frames(1);
            snapshot.node("configured-sheet").rect(0, 0, 360, 600);
        },
    );
}

#[tessera]
fn non_dismissible_fixture(
    modal: bool,
    output: tessera_ui::testing::TestProbe<(Option<State<SideSheetController>>, usize)>,
) {
    let open = remember(|| SideSheetController::new(true));
    output.with_mut(|state| state.0 = Some(open));
    material_theme().child(move || {
        let output = output.clone();
        column()
            .modifier(Modifier::new().width(Dp(700.0)))
            .children(move || {
                let close_probe = output.clone();
                let main = RenderSlot::new(|| {
                    boxed()
                        .modifier(tag("host").size(Dp(600.0), Dp(480.0)))
                        .children(|| {});
                });
                let sheet = RenderSlot::new(|| {
                    boxed()
                        .modifier(tag("sheet").fill_max_size())
                        .children(|| {});
                });
                let on_close = move || {
                    close_probe.with_mut(|state| state.1 += 1);
                };
                if modal {
                    main.render();
                    modal_side_sheet(open)
                        .position(SideSheetPosition::Start)
                        .on_close_request(on_close)
                        .side_sheet_content_shared(sheet);
                } else {
                    standard_side_sheet()
                        .controller(open)
                        .position(SideSheetPosition::Start)
                        .on_close_request(on_close)
                        .main_content_shared(main)
                        .side_sheet_content_shared(sheet);
                }
            });
    });
}

#[test]
fn non_dismissible_side_sheets_spring_back_after_committed_system_back() {
    for modal in [true, false] {
        let output = tessera_ui::testing::TestProbe::default();
        let mut session = UiTest::new()
            .viewport(800, 600)
            .content(|| non_dismissible_fixture(modal, output.clone()));
        session.frame();
        session.advance(Duration::from_millis(1_000));
        let open = output.get().0.expect("mounted side sheet");
        let initial = session
            .inspect_components()
            .tagged("sheet")
            .bounds()
            .expect("initial bounds");

        session.dispatch_system_back(SystemBackEvent::Started(BackSwipeEdge::Right));
        session.dispatch_system_back(SystemBackEvent::Progress {
            progress: 0.8,
            edge: BackSwipeEdge::Right,
        });
        session.advance(Duration::from_millis(16));
        let preview = session
            .inspect_components()
            .tagged("sheet")
            .bounds()
            .expect("preview bounds");
        assert!(
            preview.width < initial.width - 10.0 && preview.height < initial.height - 10.0,
            "modal={modal}: preview must shrink: initial={initial:?}, preview={preview:?}"
        );

        session.dispatch_system_back(SystemBackEvent::Committed);
        assert_eq!(output.get().1, 1, "modal={modal}");
        assert!(session.run(|| open.with(SideSheetController::is_open)));
        session.frames(4);
        let springing = session
            .inspect_components()
            .tagged("sheet")
            .bounds()
            .expect("springing bounds");
        assert!(
            springing.width > preview.width && springing.width < initial.width,
            "modal={modal}: width must spring back: preview={preview:?}, springing={springing:?}, initial={initial:?}"
        );
        assert!(
            springing.height > preview.height && springing.height < initial.height,
            "modal={modal}: height must spring back: preview={preview:?}, springing={springing:?}, initial={initial:?}"
        );

        session.frames(40);
        let restored = session
            .inspect_components()
            .tagged("sheet")
            .bounds()
            .expect("restored bounds");
        assert!((restored.x - initial.x).abs() < 0.5, "modal={modal}");
        assert!((restored.y - initial.y).abs() < 0.5, "modal={modal}");
        assert!(
            (restored.width - initial.width).abs() < 0.5,
            "modal={modal}"
        );
        assert!(
            (restored.height - initial.height).abs() < 0.5,
            "modal={modal}"
        );
    }
}
