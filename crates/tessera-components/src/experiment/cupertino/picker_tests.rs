use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    Dp, Modifier, PxPosition, State,
    accesskit::{Action, Role, Toggled},
    remember, tessera,
    testing::{TestProbe, UiTest},
};

use crate::column::column;

use super::{PickerStyle, picker};

#[derive(Clone, Copy)]
struct Controls {
    selection: State<usize>,
    requests: State<Vec<usize>>,
}

#[tessera]
fn fixture(style: PickerStyle, labeled: bool, probe: TestProbe<Option<Controls>>) {
    let selection = remember(|| 0usize);
    let requests = remember(Vec::new);
    probe.set(Some(Controls {
        selection,
        requests,
    }));
    let control = picker(
        selection.get(),
        vec!["Standard".into(), "Express".into(), "Overnight".into()],
    )
    .style(style)
    .on_select(move |index| {
        requests.with_mut(|requests| requests.push(index));
        selection.set(index);
    });
    if labeled {
        control.label("Delivery");
    } else {
        control.accessibility_label("Delivery");
    }
}

fn exercise(style: PickerStyle) {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 120)
        .content(|| fixture(style, true, probe.clone()));
    ui.frame();
    let controls = probe.get().expect("fixture state");
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    assert!(
        snapshot.find("Delivery", Role::RadioGroup).is_some(),
        "the label names the group"
    );
    let (id, node) = snapshot
        .find("Express", Role::RadioButton)
        .expect("option node");
    assert_eq!(node.toggled(), Some(Toggled::False));
    assert!(ui.accessibility_action(id, Action::Click));
    ui.frames(2);
    assert_eq!(controls.requests.get(), [1]);
    assert_eq!(controls.selection.get(), 1);
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    assert_eq!(
        snapshot
            .find("Express", Role::RadioButton)
            .map(|(_, node)| node.toggled()),
        Some(Some(Toggled::True))
    );
    assert_eq!(
        snapshot
            .nodes()
            .iter()
            .filter(|(_, node)| !node.is_hidden() && node.label() == Some("Delivery"))
            .count(),
        1,
        "the visible label reads only as the group name"
    );
}

#[test]
fn every_style_publishes_a_named_radio_group_and_requests_selection() {
    for style in [
        PickerStyle::Segmented,
        PickerStyle::RadioGroup,
        PickerStyle::Inline,
        PickerStyle::Palette,
    ] {
        exercise(style);
    }
}

#[test]
fn tabs_style_publishes_tablist_and_tab_selection_separately_from_toggled_state() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 120)
        .content(|| fixture(PickerStyle::Tabs, true, probe.clone()));
    ui.frame();
    let controls = probe.get().expect("fixture state");
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    assert!(snapshot.find("Delivery", Role::TabList).is_some());
    let (_, standard) = snapshot.find("Standard", Role::Tab).expect("first tab");
    let (express_id, express) = snapshot.find("Express", Role::Tab).expect("second tab");
    assert_eq!(standard.is_selected(), Some(true));
    assert_eq!(standard.toggled(), None);
    assert_eq!(express.is_selected(), Some(false));
    assert_eq!(express.toggled(), None);
    assert!(ui.accessibility_action(express_id, Action::Click));
    ui.frames(2);
    assert_eq!(controls.selection.get(), 1);
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, express) = snapshot.find("Express", Role::Tab).expect("selected tab");
    assert_eq!(express.is_selected(), Some(true));
    assert_eq!(express.toggled(), None);
}

#[test]
fn radio_options_stack_at_swiftui_spacing_after_the_label() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(1200, 360)
        .scale_factor(3.0)
        .content(|| fixture(PickerStyle::RadioGroup, true, probe.clone()));
    ui.frame();
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let bounds = |label: &str| {
        snapshot
            .find(label, Role::RadioButton)
            .and_then(|(_, node)| node.bounds())
            .expect("option bounds")
    };
    let (first, second) = (bounds("Standard"), bounds("Express"));
    assert_eq!(first.y1 - first.y0, 49.0, "16 1/3pt rows at 3x");
    assert_eq!(second.y0 - first.y1, 18.0, "6pt spacing at 3x");
    assert!(first.x0 > 8.0, "options follow the leading label");
}

#[tessera]
fn wide_segmented_picker_fixture() {
    column().children(|| {
        picker(0, vec!["Light".into(), "Dark".into()])
            .label("Appearance")
            .style(PickerStyle::Segmented)
            .modifier(Modifier::new().width(Dp(320.0)));
    });
}

#[test]
fn unlabeled_pickers_start_at_the_control_and_wide_labeled_pickers_align_trailing() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 120)
        .content(|| fixture(PickerStyle::RadioGroup, false, probe.clone()));
    ui.frame();
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, group) = snapshot
        .find("Delivery", Role::RadioGroup)
        .expect("group node");
    assert_eq!(group.bounds().map(|bounds| bounds.x0), Some(0.0));

    let mut wide_ui = UiTest::new()
        .viewport(400, 120)
        .scale_factor(1.0)
        .content(|| wide_segmented_picker_fixture());
    wide_ui.frame();
    let snapshot = wide_ui
        .inspect_accessibility()
        .expect("published semantics");
    let (_, control) = snapshot
        .find("Appearance", Role::RadioGroup)
        .expect("segmented group");
    let control_bounds = control.bounds().expect("segmented bounds");
    assert_eq!(
        control_bounds.x1, 320.0,
        "picker control aligns flush on the trailing edge of a wide row"
    );
}

#[tessera]
fn standalone_pop_up_fixture(probe: TestProbe<Option<Controls>>) {
    let selection = remember(|| 0usize);
    let requests = remember(Vec::new);
    probe.set(Some(Controls {
        selection,
        requests,
    }));
    picker(
        selection.get(),
        vec!["Standard".into(), "Express".into(), "Overnight".into()],
    )
    .label("Delivery")
    .style(PickerStyle::Automatic)
    .modifier(Modifier::new().offset(Dp(24.0), Dp(60.0)))
    .on_select(move |index| {
        requests.with_mut(|requests| requests.push(index));
        selection.set(index);
    });
}

#[test]
fn pop_up_buttons_open_standalone_with_selection_over_button_and_choose_or_dismiss() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 300)
        .scale_factor(1.0)
        .content(|| standalone_pop_up_fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().expect("fixture state");
    controls.selection.set(1);
    ui.frames(2);
    let (button, node) = ui.accessibility_node("Delivery");
    assert_eq!(node.role(), Role::Button);
    assert_eq!(node.is_expanded(), Some(false));
    let anchor = node.bounds().expect("button bounds");
    assert!(ui.accessibility_action(button, Action::Click));
    ui.frames(3);
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, express) = snapshot
        .find("Express", Role::MenuItemCheckBox)
        .expect("selected option");
    assert_eq!(express.toggled(), Some(Toggled::True));
    let row = express.bounds().expect("item bounds");
    assert!(
        (((row.y0 + row.y1) - (anchor.y0 + anchor.y1)) / 2.0).abs() <= 1.0,
        "the selected option opens over the button: row={row:?} anchor={anchor:?}"
    );
    let (overnight, _) = snapshot
        .find("Overnight", Role::MenuItemCheckBox)
        .expect("other option");
    assert!(ui.accessibility_action(overnight, Action::Click));
    ui.frames(3);
    assert_eq!(controls.requests.get(), [2]);
    assert!(
        ui.inspect_accessibility()
            .expect("published semantics")
            .find("Express", Role::MenuItemCheckBox)
            .is_none(),
        "choosing closes the menu"
    );

    // Reopen and dismiss via outside click without requiring presentation_host.
    let (button, _) = ui.accessibility_node("Delivery");
    assert!(ui.accessibility_action(button, Action::Click));
    ui.frames(2);
    assert!(
        ui.inspect_accessibility()
            .expect("published semantics")
            .find("Overnight", Role::MenuItemCheckBox)
            .is_some()
    );
    ui.click_at(PxPosition::from_f32_xy(380.0, 280.0));
    ui.frames(2);
    assert!(
        ui.inspect_accessibility()
            .expect("published semantics")
            .find("Overnight", Role::MenuItemCheckBox)
            .is_none(),
        "outside press dismisses standalone pop-up menu"
    );
}

#[tessera]
fn floating_capsule_fixture(probe: TestProbe<Option<Controls>>) {
    let selection = remember(|| 0usize);
    let requests = remember(Vec::new);
    probe.set(Some(Controls {
        selection,
        requests,
    }));
    picker(
        selection.get(),
        vec!["All".into(), "Controls".into(), "Tokens".into()],
    )
    .style(PickerStyle::FloatingCapsule)
    .accessibility_label("Scope")
    .modifier(Modifier::new().width(Dp(300.0)).height(Dp(36.0)))
    .on_select(move |index| {
        requests.with_mut(|requests| requests.push(index));
        selection.set(index);
    });
}

#[test]
fn floating_capsule_picker_supports_click_drag_scrub_and_radio_semantics() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(360, 120)
        .scale_factor(1.0)
        .content(|| floating_capsule_fixture(probe.clone()));
    ui.frames(2);
    let controls = probe.get().expect("fixture controls");
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    assert!(snapshot.find("Scope", Role::RadioGroup).is_some());
    let (_, all_node) = snapshot.find("All", Role::RadioButton).expect("All radio");
    let (_, controls_node) = snapshot
        .find("Controls", Role::RadioButton)
        .expect("Controls radio");
    let (_, tokens_node) = snapshot
        .find("Tokens", Role::RadioButton)
        .expect("Tokens radio");
    assert_eq!(all_node.toggled(), Some(Toggled::True));
    assert_eq!(controls_node.toggled(), Some(Toggled::False));

    let center_of = |node: &tessera_ui::accesskit::Node| {
        let b = node.bounds().expect("bounds");
        PxPosition::from_f32_xy(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32)
    };
    let start = center_of(all_node);
    let mid = center_of(controls_node);
    let end = center_of(tokens_node);

    ui.touch_start(5, start);
    ui.frames(2);
    ui.touch_move(5, mid);
    ui.frames(2);
    ui.touch_move(5, end);
    ui.frames(2);
    ui.touch_end(5);
    ui.frames(75);
    assert_eq!(controls.selection.get(), 2);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);

    ui.click_at(start);
    ui.frames(75);
    assert_eq!(controls.selection.get(), 0);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[tessera]
fn floating_capsule_enable_fixture(
    enabled_probe: TestProbe<Option<State<bool>>>,
    selection_probe: TestProbe<Option<State<usize>>>,
) {
    let enabled = remember(|| true);
    let selection = remember(|| 0usize);
    enabled_probe.set(Some(enabled));
    selection_probe.set(Some(selection));
    picker(
        selection.get(),
        vec!["One".into(), "Two".into(), "Three".into()],
    )
    .style(PickerStyle::FloatingCapsule)
    .enabled(enabled.get())
    .accessibility_label("Mode")
    .modifier(Modifier::new().width(Dp(300.0)).height(Dp(36.0)))
    .on_select(move |index| selection.set(index));
}

#[test]
fn floating_capsule_picker_clears_stale_press_when_disabled_mid_scrub() {
    let enabled_probe = TestProbe::default();
    let selection_probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(360, 120)
        .scale_factor(1.0)
        .content(|| {
            floating_capsule_enable_fixture(enabled_probe.clone(), selection_probe.clone())
        });
    ui.frames(2);
    let enabled = enabled_probe.get().expect("enabled state");
    let selection = selection_probe.get().expect("selection state");
    let snapshot = ui.inspect_accessibility().expect("semantics");
    let (_, one) = snapshot.find("One", Role::RadioButton).expect("One");
    let (_, three) = snapshot.find("Three", Role::RadioButton).expect("Three");
    let center = |node: &tessera_ui::accesskit::Node| {
        let b = node.bounds().expect("bounds");
        PxPosition::from_f32_xy(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32)
    };

    ui.touch_start(8, center(one));
    ui.frames(2);
    ui.touch_move(8, center(three));
    ui.frames(2);
    assert_eq!(selection.get(), 2, "live drag scrub selects Three");
    enabled.set(false);
    ui.frames(2);
    enabled.set(true);
    ui.frames(60);
    assert_eq!(
        ui.frame_clock_diagnostics().waiting_tasks,
        0,
        "lens must settle cleanly after disable/re-enable without stale press"
    );
    // A late release from the pre-disable pointer must not trigger another selection change.
    selection.set(0);
    ui.frames(2);
    ui.touch_end(8);
    ui.frames(10);
    assert_eq!(
        selection.get(),
        0,
        "stale touch_end must not overwrite selection"
    );
}

#[test]
fn floating_capsule_picker_fast_scrub_survives_vertical_arc_after_lock_and_yields_to_vertical_scroll()
 {
    let enabled_probe = TestProbe::default();
    let selection_probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(360, 200)
        .scale_factor(1.0)
        .content(|| {
            floating_capsule_enable_fixture(enabled_probe.clone(), selection_probe.clone())
        });
    ui.frames(2);
    let selection = selection_probe.get().expect("selection state");
    let snapshot = ui.inspect_accessibility().expect("semantics");
    let (_, one) = snapshot.find("One", Role::RadioButton).expect("One");
    let (_, two) = snapshot.find("Two", Role::RadioButton).expect("Two");
    let (_, three) = snapshot.find("Three", Role::RadioButton).expect("Three");
    let center = |node: &tessera_ui::accesskit::Node| {
        let b = node.bounds().expect("bounds");
        PxPosition::from_f32_xy(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32)
    };
    let p1 = center(one);
    let p2 = center(two);
    let p3 = center(three);

    // Lock horizontally, then arc vertically and finish on Three.
    ui.touch_start(19, p1);
    ui.frames(1);
    ui.touch_move(19, PxPosition::from_f32_xy(p2.x, p1.y));
    ui.frames(1);
    ui.touch_move(19, PxPosition::from_f32_xy(p2.x + 1.0, p1.y - 45.0));
    ui.frames(1);
    ui.touch_move(19, PxPosition::from_f32_xy(p3.x, p1.y - 45.0));
    ui.frames(1);
    ui.touch_end(19);
    ui.frames(60);
    assert_eq!(
        selection.get(),
        2,
        "locked horizontal scrub must survive vertical arc"
    );

    // Initial vertical scroll gesture must yield and leave selection unchanged.
    ui.touch_start(20, p1);
    ui.frames(1);
    ui.touch_move(20, PxPosition::from_f32_xy(p1.x, p1.y - 40.0));
    ui.frames(1);
    ui.touch_move(20, PxPosition::from_f32_xy(p2.x, p1.y - 50.0));
    ui.frames(1);
    ui.touch_end(20);
    ui.frames(20);
    assert_eq!(
        selection.get(),
        2,
        "initial vertical drag on picker must yield to vertical scrolling"
    );
}
