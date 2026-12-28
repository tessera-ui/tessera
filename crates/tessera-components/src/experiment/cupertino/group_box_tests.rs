use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Color, Dp, FocusRequester, Modifier, PxPosition, State,
    accesskit::{Action, Role},
    remember, scaled_box, tessera,
    testing::{TestProbe, UiTest, WorkPhase},
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    modifier::ModifierExt as _,
    row::row,
    spacer::spacer,
};

use super::{
    super::{
        button::button,
        text::text,
        theme::{Appearance, CupertinoTheme, cupertino_theme},
    },
    group_box,
};

#[derive(Clone, Copy)]
struct Controls {
    title: State<Option<String>>,
    size: State<Option<(Dp, Dp)>>,
    dark: State<bool>,
    clipped: State<bool>,
    count: State<u32>,
    focus: FocusRequester,
}

fn tag(name: &'static str) -> Modifier {
    Modifier::new().semantics(SemanticsArgs {
        test_tag: Some(name.into()),
        ..Default::default()
    })
}

#[tessera]
fn fixture(probe: TestProbe<Option<Controls>>) {
    let title = remember(|| Some("General".to_owned()));
    let size = remember(|| Some((Dp(200.0), Dp(96.0))));
    let dark = remember(|| false);
    let clipped = remember(|| false);
    let count = remember(|| 0);
    let focus = remember(FocusRequester::new).get();
    probe.set(Some(Controls {
        title,
        size,
        dark,
        clipped,
        count,
        focus,
    }));
    cupertino_theme()
        .theme(CupertinoTheme {
            appearance: if dark.get() {
                Appearance::Dark
            } else {
                Appearance::Light
            },
        })
        .child(move || {
            boxed()
                .alignment(Alignment::TopStart)
                .modifier(Modifier::new().background(if dark.get() {
                    Color::BLACK
                } else {
                    Color::WHITE
                }))
                .children(move || {
                    let mut modifier = tag("group");
                    if let Some((width, height)) = size.get() {
                        modifier = modifier.size(width, height);
                    }
                    if clipped.get() {
                        modifier = modifier.clip_to_bounds();
                    }
                    let group = group_box().modifier(modifier);
                    if let Some(title) = title.get() {
                        group.title(title);
                    }
                    group.child(move || {
                        button("Increment")
                            .accessibility_label("Increment count")
                            .focus_requester(focus)
                            .modifier(tag("control").size(Dp(100.0), Dp(24.0)))
                            .on_click(move || count.set(count.get() + 1));
                    });
                });
        });
}

#[test]
fn title_changes_reposition_content_and_preserve_caller_state_and_action_targets() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 160)
        .content(|| fixture(probe.clone()));
    let frame = ui.frame();
    let controls = probe.get().unwrap();
    let button = frame.node("control").bounds();
    assert_eq!(
        (button.x.0, button.y.0, button.width.0, button.height.0),
        (16, 46, 100, 24)
    );
    let (id, node) = ui.accessibility_node("Increment count");
    assert_eq!(node.role(), Role::Button);
    let tree = ui.inspect_accessibility().unwrap();
    let (_, group) = tree.find("General", Role::Group).unwrap();
    assert_eq!(group.role(), Role::Group);
    assert!(!group.supports_action(Action::Focus));
    ui.click_at(PxPosition::from_f32_xy(66.0, 58.0));
    assert_eq!(controls.count.get(), 1);
    controls.title.set(None);
    let frame = ui.frame();
    assert_eq!(frame.node("control").bounds().y.0, 16);
    assert_eq!(ui.accessibility_node("Increment count").0, id);
    ui.click_at(PxPosition::from_f32_xy(66.0, 28.0));
    assert_eq!(controls.count.get(), 2);
    controls.title.set(Some("Advanced".into()));
    ui.frame();
    assert!(
        ui.inspect_accessibility()
            .unwrap()
            .find("Advanced", Role::Group)
            .is_some()
    );
    assert!(ui.accessibility_action(id, Action::Click));
    ui.frame();
    assert_eq!(controls.count.get(), 3);
    controls.title.set(Some(String::new()));
    assert_eq!(ui.frame().node("control").bounds().y.0, 16);
    controls.size.set(None);
    let natural = ui.frame().node("group").bounds();
    assert_eq!((natural.width.0, natural.height.0), (132, 56));
    controls.title.set(Some("General".into()));
    let natural = ui.frame().node("group").bounds();
    assert_eq!((natural.width.0, natural.height.0), (132, 86));
}

#[test]
fn constrained_and_collapsed_groups_bound_content_and_restore_input() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 160)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().unwrap();
    for size in [(0.0, 0.0), (8.0, 12.0), (20.0, 44.0), (60.0, 56.0)] {
        controls.size.set(Some((Dp(size.0), Dp(size.1))));
        let frame = ui.frame();
        let group = frame.node("group").bounds();
        assert_eq!(
            (group.width.0, group.height.0),
            (size.0 as i32, size.1 as i32)
        );
        let snapshot = ui.inspect_components();
        let child = snapshot
            .parent(snapshot.tagged("control"))
            .unwrap()
            .bounds()
            .unwrap();
        assert!(child.width <= (size.0 as f32 - 32.0).max(0.0));
        assert!(child.height <= (size.1 as f32 - 62.0).max(0.0));
        ui.click_at(PxPosition::from_f32_xy(66.0, 58.0));
        assert_eq!(controls.count.get(), 0);
    }
    controls.size.set(Some((Dp(200.0), Dp(96.0))));
    ui.frame();
    ui.click_at(PxPosition::from_f32_xy(66.0, 58.0));
    assert_eq!(controls.count.get(), 1);
}

#[test]
fn custom_label_slot_renders_icon_and_title_inside_card_above_content() {
    let mut ui = UiTest::new().viewport(320, 160).content(|| {
        group_box()
            .title("Storage")
            .label(|| {
                row()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(|| {
                        spacer().modifier(tag("header-icon").size(Dp(24.0), Dp(24.0)));
                        spacer().modifier(Modifier::new().width(Dp(6.0)));
                        text("Storage");
                    });
            })
            .child(|| {
                spacer().modifier(tag("body").size(Dp(120.0), Dp(28.0)));
            });
    });

    let frame = ui.frame();
    let icon = frame.node("header-icon").bounds();
    let body = frame.node("body").bounds();
    assert_eq!((icon.x.0, icon.y.0), (16, 16));
    assert_eq!((body.x.0, body.y.0), (16, 50));
    assert!(
        ui.inspect_accessibility()
            .unwrap()
            .find("Storage", Role::Group)
            .is_some()
    );
}

#[tessera]
fn scaled_fixture(probe: TestProbe<Option<Controls>>) {
    scaled_box(1.25).child(move || fixture(probe.clone()));
}

fn check_scaled_geometry() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(640, 320)
        .scale_factor(1.5)
        .content(|| scaled_fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().unwrap();
    let bounds = ui.accessibility_node("Increment count").1.bounds().unwrap();
    assert_eq!(
        (
            bounds.x0,
            bounds.y0,
            bounds.x1 - bounds.x0,
            bounds.y1 - bounds.y0
        ),
        (30.0, 86.25, 187.5, 45.0)
    );
    ui.click_at(PxPosition::from_f32_xy(120.0, 108.0));
    assert_eq!(controls.count.get(), 1);
    controls.title.set(None);
    ui.frame();
    assert_eq!(
        ui.accessibility_node("Increment count")
            .1
            .bounds()
            .unwrap()
            .y0,
        30.0
    );
    controls.dark.set(true);
    ui.frame();
    assert_eq!(ui.work().phase(WorkPhase::Measure).count(), 0);
}

#[test]
fn fractional_density_and_ancestor_scaling_keep_content_insets_and_input_in_window_coordinates() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::group_box::tests::fractional_density_and_ancestor_scaling_keep_content_insets_and_input_in_window_coordinates",
        check_scaled_geometry,
    );
}

fn check_pixels() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(640, 320)
        .scale_factor(2.0)
        .rendered(crate::TesseraComponents)
        .content(|| fixture(probe.clone()));
    ui.frames(2);
    let controls = probe.get().unwrap();
    let light_body = ui.pixel(340, 140);
    let light_header = ui.pixel(340, 48);
    assert!(light_body[0].abs_diff(0xF2) <= 1);
    assert!(light_body[2].abs_diff(0xF7) <= 1);
    assert!(light_header[0].abs_diff(0xF2) <= 1);
    assert!(ui.pixel(500, 140)[0].abs_diff(0xFF) <= 1);
    let (id, _) = ui.accessibility_node("Increment count");
    assert!(ui.accessibility_action(id, Action::Focus));
    ui.frames(2);
    assert!(ui.run(|| controls.focus.is_focused()));
    assert_eq!(controls.count.get(), 0);
    controls.dark.set(true);
    ui.frame();
    let dark_body = ui.pixel(340, 140);
    assert!(dark_body[0].abs_diff(0x1C) <= 1);
    assert!(dark_body[2].abs_diff(0x1E) <= 1);
    controls.title.set(None);
    ui.frame();
    assert!(ui.pixel(340, 48)[0].abs_diff(0x1C) <= 1);
    controls.clipped.set(true);
    controls.size.set(Some((Dp::ZERO, Dp::ZERO)));
    ui.frame();
    assert!(ui.pixel(340, 140)[0] <= 1);
    controls.size.set(Some((Dp(200.0), Dp(96.0))));
    ui.frame();
    assert!(ui.pixel(340, 140)[0].abs_diff(0x1C) <= 1);
    assert!(ui.accessibility_action(id, Action::Click));
    ui.frames(15);
    assert_eq!(controls.count.get(), 1);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[test]
#[ignore = "requires a native GPU adapter for group container pixels and focus"]
fn inherited_appearance_title_removal_focus_and_collapsed_recovery_update_real_pixels() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::group_box::tests::inherited_appearance_title_removal_focus_and_collapsed_recovery_update_real_pixels",
        check_pixels,
    );
}

fn check_focused_text_field_ring() {
    use super::super::text_field::{TextFieldStyle, text_field};

    let mut ui = UiTest::new()
        .viewport(360, 140)
        .scale_factor(1.0)
        .rendered(crate::TesseraComponents)
        .content(|| {
            cupertino_theme().child(move || {
                boxed()
                    .alignment(Alignment::Center)
                    .modifier(Modifier::new().fill_max_size().background(Color::WHITE))
                    .children(move || {
                        group_box()
                            .title("Inputs")
                            .modifier(Modifier::new().width(Dp(280.0)))
                            .child(move || {
                                text_field()
                                    .style(TextFieldStyle::RoundedBorder)
                                    .initial_text("Project")
                                    .accessibility_label("Project Name")
                                    .modifier(Modifier::new().fill_max_width().semantics(
                                        SemanticsArgs {
                                            test_tag: Some("project_field".into()),
                                            ..Default::default()
                                        },
                                    ));
                            });
                    });
            });
        });
    ui.frames(2);
    let (id, _) = ui.accessibility_node("Project Name");
    assert!(ui.accessibility_action(id, Action::Focus));
    ui.frames(18);
    let bounds = ui.frame().node("project_field").bounds();
    let mid_x = (bounds.x.0 + bounds.width.0 / 2) as u32;
    let mid_y = (bounds.y.0 + bounds.height.0 / 2) as u32;
    let has_blue = |pixels: Vec<(u32, u32)>| {
        pixels.into_iter().any(|(x, y)| {
            let p = ui.pixel(x, y);
            p[2] > p[0].saturating_add(40)
        })
    };
    let left: Vec<_> = ((bounds.x.0 - 4)..bounds.x.0)
        .map(|x| (x as u32, mid_y))
        .collect();
    let right: Vec<_> = ((bounds.x.0 + bounds.width.0)..(bounds.x.0 + bounds.width.0 + 4))
        .map(|x| (x as u32, mid_y))
        .collect();
    let top: Vec<_> = ((bounds.y.0 - 4)..bounds.y.0)
        .map(|y| (mid_x, y as u32))
        .collect();
    let bottom: Vec<_> = ((bounds.y.0 + bounds.height.0)..(bounds.y.0 + bounds.height.0 + 4))
        .map(|y| (mid_x, y as u32))
        .collect();
    assert!(has_blue(left), "left focus ring edge must not be clipped");
    assert!(has_blue(right), "right focus ring edge must not be clipped");
    assert!(has_blue(top), "top focus ring edge must not be clipped");
    assert!(
        has_blue(bottom),
        "bottom focus ring edge must not be clipped"
    );
}

#[test]
#[ignore = "requires a native GPU adapter for text field focus ring pixels inside group_box"]
fn focused_text_field_inside_group_box_keeps_unclipped_focus_ring() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::group_box::tests::focused_text_field_inside_group_box_keeps_unclipped_focus_ring",
        check_focused_text_field_ring,
    );
}
