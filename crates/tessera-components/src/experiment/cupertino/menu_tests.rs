use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    Color, Dp, FocusRequester, MOUSE_POINTER_ID, Modifier, PressKeyEventType, PxPosition, State,
    accesskit::{Action, Role},
    modifier::FocusModifierExt as _,
    remember, tessera,
    testing::{TestProbe, UiTest},
    use_context,
    winit::keyboard::{ModifiersState, NamedKey},
};

use crate::{column::column, spacer::spacer};

use super::{
    super::{
        button::{ButtonRole, button},
        theme::{ContentColor, CupertinoTheme},
    },
    context_menu, menu, menu_divider, menu_item,
};

#[derive(Clone, Copy)]
struct Controls {
    chosen: State<Vec<&'static str>>,
    behind: State<u32>,
    focus: FocusRequester,
}

#[tessera]
fn fixture(probe: TestProbe<Option<Controls>>) {
    let chosen = remember(Vec::new);
    let behind = remember(|| 0);
    let focus = remember(FocusRequester::new).get();
    probe.set(Some(Controls {
        chosen,
        behind,
        focus,
    }));
    column().children(move || {
        menu("Actions").content(move || {
            menu_item("Copy").on_click(move || chosen.with_mut(|c| c.push("Copy")));
            menu_item("Rename").enabled(false);
            menu_divider();
            menu_item("Delete").on_click(move || chosen.with_mut(|c| c.push("Delete")));
        });
        spacer().modifier(Modifier::new().height(Dp(120.0)));
        button("Behind")
            .focus_requester(focus)
            .on_click(move || behind.set(behind.get() + 1));
    });
}

fn items(ui: &UiTest) -> Vec<String> {
    ui.inspect_accessibility()
        .expect("published semantics")
        .nodes()
        .iter()
        .filter(|(_, node)| node.role() == Role::MenuItem && !node.is_hidden())
        .filter_map(|(_, node)| node.label().map(str::to_owned))
        .collect()
}

fn focused(ui: &UiTest) -> Option<String> {
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    snapshot
        .get(snapshot.focus())
        .and_then(|node| node.label().map(str::to_owned))
}

fn open(ui: &mut UiTest) {
    let (id, _) = ui.accessibility_node("Actions");
    assert!(ui.accessibility_action(id, Action::Click));
    ui.frames(3);
}

#[test]
fn choosing_an_item_runs_it_closes_the_menu_and_returns_focus_to_the_button() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 300)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().expect("fixture state");
    assert!(items(&ui).is_empty());
    assert_eq!(
        ui.accessibility_node("Actions").1.is_expanded(),
        Some(false)
    );
    open(&mut ui);
    assert_eq!(items(&ui), ["Copy", "Rename", "Delete"]);
    assert!(
        ui.inspect_accessibility()
            .expect("published semantics")
            .find("Behind", Role::Button)
            .is_none(),
        "modal menu hides background content from assistive traversal while open"
    );
    let (rename, node) = ui.accessibility_node("Rename");
    assert!(node.is_disabled());
    assert!(!ui.accessibility_action(rename, Action::Click));
    let (delete, _) = ui.accessibility_node("Delete");
    assert!(ui.accessibility_action(delete, Action::Click));
    ui.frames(3);
    assert_eq!(controls.chosen.get(), ["Delete"]);
    assert!(items(&ui).is_empty());
    assert_eq!(
        ui.accessibility_node("Actions").1.is_expanded(),
        Some(false)
    );
    assert_eq!(focused(&ui).as_deref(), Some("Actions"));
}

#[test]
fn escape_and_outside_clicks_dismiss_without_reaching_the_content_behind() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 300)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().expect("fixture state");
    let behind = ui
        .accessibility_node("Behind")
        .1
        .bounds()
        .expect("button bounds");
    open(&mut ui);
    ui.press_key(NamedKey::Escape);
    ui.frames(2);
    assert!(items(&ui).is_empty());

    open(&mut ui);
    ui.click_at(PxPosition::from_f32_xy(
        ((behind.x0 + behind.x1) / 2.0) as f32,
        ((behind.y0 + behind.y1) / 2.0) as f32,
    ));
    ui.frames(2);
    assert!(items(&ui).is_empty());
    assert_eq!(controls.behind.get(), 0, "the dismissing click is consumed");
    assert!(!ui.run(|| controls.focus.is_focused()));
}

#[test]
fn arrow_keys_move_between_enabled_items_and_return_chooses() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 300)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().expect("fixture state");
    open(&mut ui);
    assert_eq!(focused(&ui).as_deref(), Some("Copy"));
    ui.press_key(NamedKey::ArrowDown);
    ui.frames(2);
    assert_eq!(
        focused(&ui).as_deref(),
        Some("Delete"),
        "disabled items are skipped"
    );
    ui.press_key(NamedKey::Enter);
    ui.frames(3);
    assert_eq!(controls.chosen.get(), ["Delete"]);
}

type ContextFixtureState = (State<Vec<&'static str>>, FocusRequester);

#[tessera]
fn context_fixture(probe: TestProbe<Option<ContextFixtureState>>) {
    let chosen = remember(Vec::new);
    let focus = remember(FocusRequester::new).get();
    probe.set(Some((chosen, focus)));
    context_menu()
        .modifier(Modifier::new().focus_requester(focus).focusable())
        .child(|| {
            spacer().modifier(Modifier::new().size(Dp(200.0), Dp(100.0)));
        })
        .menu(move || {
            menu_item("Open").on_click(move || chosen.with_mut(|c| c.push("Open")));
        });
}

#[test]
fn secondary_clicks_control_clicks_keys_and_show_menu_open_the_context_menu() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 300)
        .content(|| context_fixture(probe.clone()));
    ui.frame();
    let (chosen, focus) = probe.get().expect("fixture state");
    let point = PxPosition::from_f32_xy(60.0, 40.0);
    ui.click_at(point);
    ui.frames(2);
    assert!(items(&ui).is_empty(), "primary clicks do not open the menu");

    ui.pointer_press(MOUSE_POINTER_ID, point, PressKeyEventType::Right);
    ui.pointer_release(MOUSE_POINTER_ID, point, PressKeyEventType::Right);
    ui.frames(3);
    let (open_id, node) = ui.accessibility_node("Open");
    let bounds = node.bounds().expect("item bounds");
    assert!(
        (bounds.x0 - 60.0).abs() <= 1.0 && bounds.y0 > 40.0 && bounds.y0 < 40.0 + 10.0,
        "the menu opens at the pointer: {bounds:?}"
    );
    assert!(ui.accessibility_action(open_id, Action::Click));
    ui.frames(3);
    assert_eq!(chosen.get(), ["Open"]);
    assert!(items(&ui).is_empty());

    ui.set_key_modifiers(ModifiersState::CONTROL);
    ui.pointer_press(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
    ui.pointer_release(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
    ui.frames(3);
    ui.set_key_modifiers(ModifiersState::empty());
    assert_eq!(
        items(&ui),
        ["Open"],
        "Control + primary click opens context menu"
    );
    ui.press_key(NamedKey::Escape);
    ui.frames(2);
    assert!(items(&ui).is_empty());

    ui.run(|| focus.request_focus());
    ui.frame();
    ui.press_key(NamedKey::ContextMenu);
    ui.frames(3);
    assert_eq!(items(&ui), ["Open"], "ContextMenu key opens context menu");
    ui.press_key(NamedKey::Escape);
    ui.frames(2);
    assert!(items(&ui).is_empty());

    let target = ui
        .inspect_accessibility()
        .expect("published semantics")
        .nodes()
        .iter()
        .find(|(_, node)| node.supports_action(Action::ShowContextMenu))
        .map(|(id, _)| *id)
        .expect("context menu target");
    assert!(ui.accessibility_action(target, Action::ShowContextMenu));
    ui.frames(3);
    assert_eq!(items(&ui), ["Open"]);
}

#[tessera]
fn icon_color_probe(record: State<Option<Color>>) {
    let color = use_context::<ContentColor>().map(|c| c.get().0);
    if record.get() != color {
        record.set(color);
    }
    spacer().modifier(Modifier::new().size(Dp(10.0), Dp(10.0)));
}

type SubmenuState = (State<Vec<&'static str>>, State<Option<Color>>);

#[tessera]
fn submenu_fixture(probe: TestProbe<Option<SubmenuState>>) {
    let chosen = remember(Vec::new);
    let destructive_ink = remember(|| None);
    probe.set(Some((chosen, destructive_ink)));
    column().children(move || {
        menu("File").content(move || {
            menu("Share").content(move || {
                menu_item("AirDrop").on_click(move || chosen.with_mut(|c| c.push("AirDrop")));
            });
            button("Delete")
                .role(ButtonRole::Destructive)
                .icon(move || icon_color_probe(destructive_ink))
                .on_click(move || chosen.with_mut(|c| c.push("Delete")));
        });
    });
}

#[test]
fn nested_submenus_and_destructive_buttons_forward_role_icon_and_dismiss_hierarchy() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 300)
        .content(|| submenu_fixture(probe.clone()));
    ui.frame();
    let (chosen, destructive_ink) = probe.get().expect("fixture state");
    let (file_id, _) = ui.accessibility_node("File");
    assert!(ui.accessibility_action(file_id, Action::Click));
    ui.frames(3);
    assert_eq!(items(&ui), ["Share", "Delete"]);
    assert_eq!(
        destructive_ink.get(),
        Some(CupertinoTheme::default().system_red()),
        "destructive button inside menu forwards role and red ContentColor to menu_item"
    );

    assert_eq!(focused(&ui).as_deref(), Some("Share"));
    ui.press_key(NamedKey::ArrowRight);
    ui.frames(3);
    assert_eq!(items(&ui), ["Share", "Delete", "AirDrop"]);
    assert_eq!(focused(&ui).as_deref(), Some("AirDrop"));

    ui.press_key(NamedKey::ArrowLeft);
    ui.frames(3);
    assert_eq!(
        items(&ui),
        ["Share", "Delete"],
        "ArrowLeft closes only the submenu"
    );
    assert_eq!(focused(&ui).as_deref(), Some("Share"));

    let (share_id, _) = ui.accessibility_node("Share");
    assert!(ui.accessibility_action(share_id, Action::Click));
    ui.frames(3);
    let (airdrop_id, _) = ui.accessibility_node("AirDrop");
    assert!(ui.accessibility_action(airdrop_id, Action::Click));
    ui.frames(3);
    assert_eq!(chosen.get(), ["AirDrop"]);
    assert!(
        items(&ui).is_empty(),
        "choosing a submenu leaf dismisses the entire menu"
    );
}

/// Rows below the menu button, where only the menu draws.
fn panel_rows(pixels: &[u8]) -> &[u8] {
    &pixels[40 * 400 * 4..200 * 400 * 4]
}

fn check_menu_fades() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 300)
        .rendered(crate::TesseraComponents)
        .content(|| fixture(probe.clone()));
    ui.frames(2);
    let before = ui.read_pixels();
    let (button, _) = ui.accessibility_node("Actions");
    assert!(ui.accessibility_action(button, Action::Click));
    ui.frames(2);
    let early = ui.read_pixels();
    ui.frames(20);
    let open = ui.read_pixels();
    assert_ne!(early, open, "the menu fades in");
    ui.frames(2);
    assert_eq!(open, ui.read_pixels(), "the open menu rests");
    ui.press_key(NamedKey::Escape);
    ui.frames(2);
    let closing = ui.read_pixels();
    assert_ne!(
        panel_rows(&closing),
        panel_rows(&before),
        "the menu fades out instead of vanishing"
    );
    ui.frames(24);
    assert_eq!(panel_rows(&ui.read_pixels()), panel_rows(&before));
}

#[test]
#[ignore = "requires a native GPU adapter for menu pixels"]
fn menus_fade_in_and_out() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::menu::tests::menus_fade_in_and_out",
        check_menu_fades,
    );
}

#[test]
fn closing_menu_does_not_occlude_button_underneath() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 300)
        .content(|| fixture(probe.clone()));
    ui.frames(2);
    let controls = probe.get().expect("controls");
    let (_, behind_node) = ui.accessibility_node("Behind");
    let behind_bounds = behind_node.bounds().expect("behind bounds");
    let (actions_id, _) = ui.accessibility_node("Actions");
    assert!(ui.accessibility_action(actions_id, Action::Click));
    ui.frames(4);
    // Dismiss menu with Escape, then immediately click the Behind button while exit animation runs.
    ui.press_key(NamedKey::Escape);
    ui.frames(1);
    ui.click_at(PxPosition::from_f32_xy(
        ((behind_bounds.x0 + behind_bounds.x1) * 0.5) as f32,
        ((behind_bounds.y0 + behind_bounds.y1) * 0.5) as f32,
    ));
    ui.frames(2);
    assert_eq!(
        controls.behind.get(),
        1,
        "closing menu must not occlude underlying controls"
    );
}
