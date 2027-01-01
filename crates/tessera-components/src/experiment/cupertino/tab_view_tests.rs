use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    Dp, Modifier, PxPosition, State,
    accesskit::{Action, Role},
    remember, tessera,
    testing::{TestProbe, UiTest},
};

use crate::{column::column, modifier::ModifierExt as _};

use super::{
    super::{text::text, toolbar::ToolbarSymbol},
    FloatingLensSpec, TabItem, TabLensMotion, TabLensTarget, TabViewStyle, tab_view,
};

#[tessera]
fn fixture(probe: TestProbe<Option<State<usize>>>) {
    let page = remember(|| 0usize);
    probe.set(Some(page));
    column().children(move || {
        tab_view(page.get(), vec!["General".into(), "Advanced".into()])
            .on_select(move |index| page.set(index))
            .content(|index| {
                text(if index == 0 {
                    "General page"
                } else {
                    "Advanced page"
                });
            });
    });
}

fn shows(ui: &UiTest, label: &str) -> bool {
    ui.inspect_accessibility()
        .expect("published semantics")
        .nodes()
        .iter()
        .any(|(_, node)| node.label() == Some(label))
}

#[test]
fn choosing_a_tab_shows_its_page_and_the_tabs_sit_on_the_box_edge() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 300)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let page = probe.get().expect("fixture state");
    assert!(shows(&ui, "General page"));
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (advanced, tab) = snapshot.find("Advanced", Role::RadioButton).expect("tab");
    let tab = tab.bounds().expect("tab bounds");
    let (_, panel) = snapshot
        .nodes()
        .iter()
        .find(|(_, node)| node.role() == Role::TabPanel)
        .expect("tab panel");
    let panel = panel.bounds().expect("panel bounds");
    assert_eq!(
        (tab.y0 + tab.y1) / 2.0,
        panel.y0,
        "tabs are centred on the box's top edge"
    );
    assert!(ui.accessibility_action(advanced, Action::Click));
    ui.frames(2);
    assert_eq!(page.get(), 1);
    assert!(shows(&ui, "Advanced page"));
    assert!(!shows(&ui, "General page"));
}

#[tessera]
fn styled_fixture(style: TabViewStyle, probe: TestProbe<Option<State<usize>>>) {
    let page = remember(|| 0usize);
    probe.set(Some(page));
    column().children(move || {
        tab_view(page.get(), vec!["General".into(), "Advanced".into()])
            .style(style)
            .on_select(move |index| page.set(index))
            .content(|index| {
                text(if index == 0 {
                    "General page"
                } else {
                    "Advanced page"
                });
            });
    });
}

#[test]
fn tab_bar_tabs_sit_above_the_page_and_sidebar_tabs_are_list_rows() {
    for (style, role) in [
        (TabViewStyle::TabBarOnly, Role::RadioButton),
        (TabViewStyle::SidebarAdaptable, Role::ListBoxOption),
    ] {
        let probe = TestProbe::default();
        let fixture_probe = probe.clone();
        let mut ui = UiTest::new()
            .viewport(500, 300)
            .content(move || styled_fixture(style, fixture_probe.clone()));
        ui.frame();
        let page = probe.get().expect("fixture state");
        let snapshot = ui.inspect_accessibility().expect("published semantics");
        let (advanced, tab) = snapshot.find("Advanced", role).expect("tab");
        let tab = tab.bounds().expect("tab bounds");
        let (_, panel) = snapshot
            .nodes()
            .iter()
            .find(|(_, node)| node.role() == Role::TabPanel)
            .expect("tab panel");
        let panel = panel.bounds().expect("panel bounds");
        if style == TabViewStyle::TabBarOnly {
            assert!(tab.y1 <= panel.y0, "{style:?}: tabs sit above the page");
        } else {
            assert!(tab.x1 <= panel.x0, "{style:?}: tabs sit beside the page");
        }
        assert!(ui.accessibility_action(advanced, Action::Click));
        ui.frames(2);
        assert_eq!(page.get(), 1, "{style:?}");
        assert!(shows(&ui, "Advanced page"), "{style:?}");
    }
}

#[tessera]
fn floating_bar_fixture(
    style: TabViewStyle,
    breakpoint: Option<Dp>,
    probe: TestProbe<Option<State<usize>>>,
) {
    let page = remember(|| 0usize);
    probe.set(Some(page));
    tab_view(page.get(), vec!["Glass".into(), "Catalog".into()])
        .style(style)
        .compact_breakpoint_optional(breakpoint)
        .items(vec![
            TabItem::from("Glass")
                .symbol(ToolbarSymbol::Appearance)
                .badge("4"),
            TabItem::new("Catalog").symbol(ToolbarSymbol::Filter),
        ])
        .modifier(Modifier::new().fill_max_size())
        .on_select(move |index| page.set(index))
        .content(|index| {
            text(if index == 0 {
                "Glass page"
            } else {
                "Catalog page"
            });
        });
}

#[test]
fn floating_bar_and_compact_sidebar_adaptable_render_liquid_glass_bottom_capsule_tabs() {
    for (style, breakpoint) in [
        (TabViewStyle::FloatingBar, None),
        (TabViewStyle::SidebarAdaptable, None),
        (TabViewStyle::SidebarAdaptable, Some(Dp(440.0))),
    ] {
        let probe = TestProbe::default();
        let fixture_probe = probe.clone();
        let mut ui = UiTest::new().viewport(402, 874).content(move || {
            floating_bar_fixture(style, fixture_probe.clone()).breakpoint_optional(breakpoint)
        });
        ui.frame();
        let page = probe.get().expect("page state");

        let snapshot = ui.inspect_accessibility().expect("published semantics");
        assert!(
            snapshot.find("Catalog", Role::ListBoxOption).is_none(),
            "compact width must hide sidebar list options"
        );
        let (_, tab_list) = snapshot
            .nodes()
            .iter()
            .find(|(_, node)| node.role() == Role::TabList)
            .expect("floating tab list");
        let bar_bounds = tab_list.bounds().expect("bar bounds");
        assert_eq!(bar_bounds.x0, 21.0, "21dp horizontal margin");
        assert_eq!(bar_bounds.x1, 381.0, "402 - 21dp horizontal margin");
        assert_eq!(bar_bounds.y1 - bar_bounds.y0, 62.0, "62dp capsule height");
        assert_eq!(bar_bounds.y1, 862.0, "874 - 12dp bottom margin");

        let (_, panel) = snapshot
            .nodes()
            .iter()
            .find(|(_, node)| node.role() == Role::TabPanel)
            .expect("full-bleed tab panel");
        let panel_bounds = panel.bounds().expect("panel bounds");
        assert_eq!(
            (
                panel_bounds.x0,
                panel_bounds.y0,
                panel_bounds.x1,
                panel_bounds.y1
            ),
            (0.0, 0.0, 402.0, 874.0),
            "page content stays full-bleed behind the floating capsule"
        );

        let (_, glass_tab) = snapshot.find("Glass", Role::Tab).expect("glass tab");
        assert_eq!(glass_tab.is_selected(), Some(true));
        assert_eq!(glass_tab.description(), Some("4"));

        let (catalog_id, catalog_tab) = snapshot.find("Catalog", Role::Tab).expect("catalog tab");
        assert_eq!(catalog_tab.is_selected(), Some(false));
        assert!(ui.accessibility_action(catalog_id, Action::Click));
        ui.frames(2);
        assert_eq!(page.get(), 1);
        assert!(shows(&ui, "Catalog page"));
    }
}

#[tessera]
fn custom_icon_tab_fixture(
    active_probe: TestProbe<Option<tessera_ui::Color>>,
    inactive_probe: TestProbe<Option<tessera_ui::Color>>,
) {
    let active_icon = tessera_ui::RenderSlot::new(move || {
        active_probe.set(
            tessera_ui::use_context::<super::super::theme::ContentColor>()
                .map(|color| color.get().0),
        );
        crate::spacer::spacer().modifier(Modifier::new().size(Dp(18.0), Dp(18.0)));
    });
    let inactive_icon = tessera_ui::RenderSlot::new(move || {
        inactive_probe.set(
            tessera_ui::use_context::<super::super::theme::ContentColor>()
                .map(|color| color.get().0),
        );
        crate::spacer::spacer().modifier(Modifier::new().size(Dp(18.0), Dp(18.0)));
    });
    tab_view(0, vec!["Glass".into(), "Catalog".into()])
        .style(TabViewStyle::FloatingBar)
        .items(vec![
            TabItem::new("Glass").custom_icon(active_icon),
            TabItem::new("Catalog").custom_icon(inactive_icon),
        ])
        .modifier(Modifier::new().fill_max_size())
        .content(|_| {
            text("Page");
        });
}

#[test]
fn floating_bar_custom_icon_inherits_active_and_inactive_content_colors() {
    let active_probe = TestProbe::default();
    let inactive_probe = TestProbe::default();
    let mut ui = UiTest::new().viewport(402, 874).content(|| {
        custom_icon_tab_fixture(active_probe.clone(), inactive_probe.clone());
    });
    ui.frame();
    let theme = super::super::theme::CupertinoTheme::default();
    assert_eq!(active_probe.get(), Some(theme.tint_color()));
    let inactive_ink = inactive_probe.get().expect("inactive icon ContentColor");
    assert_ne!(inactive_ink, theme.tint_color());
    assert!(
        inactive_ink.a >= 0.8,
        "unselected tab icon keeps crisp contrast: {inactive_ink:?}"
    );
}

#[test]
fn floating_bar_tab_switch_animates_and_settles_with_zero_waiting_tasks() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new().viewport(402, 874).content(|| {
        floating_bar_fixture(TabViewStyle::FloatingBar, probe.clone());
    });
    ui.frame();
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
    let page = probe.get().expect("page state");
    page.set(1);
    ui.frames(2);
    assert!(
        ui.frame_clock_diagnostics().waiting_tasks > 0,
        "tab switch should drive the sliding pill animation"
    );
    ui.frames(75);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[tessera]
fn three_tab_floating_bar_fixture(probe: TestProbe<Option<State<usize>>>) {
    let page = remember(|| 0usize);
    probe.set(Some(page));
    tab_view(
        page.get(),
        vec!["Glass".into(), "Controls".into(), "Catalog".into()],
    )
    .style(TabViewStyle::FloatingBar)
    .items(vec![
        TabItem::from("Glass").symbol(ToolbarSymbol::Appearance),
        TabItem::from("Controls").symbol(ToolbarSymbol::Filter),
        TabItem::from("Catalog").symbol(ToolbarSymbol::Sidebar),
    ])
    .modifier(Modifier::new().fill_max_size())
    .on_select(move |index| page.set(index))
    .content(|index| {
        text(match index {
            0 => "Glass page",
            1 => "Controls page",
            _ => "Catalog page",
        });
    });
}

#[test]
fn floating_bar_drag_scrub_switches_tabs_live_and_settles_idle() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(402, 874)
        .scale_factor(1.0)
        .content(|| three_tab_floating_bar_fixture(probe.clone()));
    ui.frames(2);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
    let page = probe.get().expect("page state");
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let center_of = |label: &str| {
        let (_, node) = snapshot.find(label, Role::Tab).expect("tab");
        let b = node.bounds().expect("tab bounds");
        PxPosition::from_f32_xy(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32)
    };
    let glass = center_of("Glass");
    let controls = center_of("Controls");
    let catalog = center_of("Catalog");

    ui.touch_start(3, glass);
    ui.frames(2);
    assert!(ui.frame_clock_diagnostics().waiting_tasks > 0);
    ui.touch_move(3, controls);
    ui.frames(2);
    assert_eq!(
        page.get(),
        0,
        "dragging over Controls previews the lens without switching the page early"
    );
    ui.touch_move(3, catalog);
    ui.frames(2);
    assert_eq!(
        page.get(),
        0,
        "dragging over Catalog previews the lens without switching the page early"
    );
    ui.touch_end(3);
    ui.frames(90);
    assert_eq!(page.get(), 2, "releasing commits Catalog");
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[tessera]
fn floating_bar_gpu_fixture(probe: TestProbe<Option<State<usize>>>) {
    crate::boxed::boxed()
        .modifier(
            Modifier::new()
                .fill_max_size()
                .background(tessera_ui::Color::from_rgb(0.94, 0.94, 0.97)),
        )
        .children(move || {
            floating_bar_fixture(TabViewStyle::FloatingBar, probe.clone());
        });
}

fn check_floating_bar_liquid_lens() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(402, 874)
        .scale_factor(1.0)
        .rendered(crate::TesseraComponents)
        .content(|| floating_bar_gpu_fixture(probe.clone()));
    ui.frames(3);
    let rest = ui.read_pixels();
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, tab_list) = snapshot
        .nodes()
        .iter()
        .find(|(_, node)| node.role() == Role::TabList)
        .expect("floating tab list");
    let bar_bounds = tab_list.bounds().expect("bar bounds");
    let (_, glass_node) = snapshot.find("Glass", Role::Tab).expect("Glass tab");
    let b = glass_node.bounds().expect("tab bounds");
    let glass = PxPosition::from_f32_xy(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32);

    ui.touch_start(4, glass);
    ui.frames(12);
    let held = ui.read_pixels();
    assert_ne!(held, rest, "holding a floating tab lifts the Liquid Lens");
    let probe_y = (bar_bounds.y0 - 4.0).max(0.0) as usize;
    let probe_x0 = bar_bounds.x0.max(0.0) as usize;
    let probe_x1 = bar_bounds.x1.min(401.0) as usize;
    let row_start = (probe_y * 402 + probe_x0) * 4;
    let row_end = (probe_y * 402 + probe_x1) * 4;
    assert_ne!(
        &held[row_start..row_end],
        &rest[row_start..row_end],
        "the held floating tab lens should protrude above the 62dp bar"
    );
    let content_changed = ((b.y0.max(0.0) as usize)..(b.y1.min(873.0) as usize)).any(|y| {
        let start = (y * 402 + b.x0.max(0.0) as usize) * 4;
        let end = (y * 402 + b.x1.min(401.0) as usize) * 4;
        held[start..end] != rest[start..end]
    });
    assert!(
        content_changed,
        "the foreground floating tab lens should refract pixels over the held tab content"
    );
    ui.touch_end(4);
    ui.frames(75);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[test]
fn floating_lens_spec_clamps_edge_overhang_and_omits_at_rest() {
    let base = FloatingLensSpec {
        position: 0.0,
        lift: 0.0,
        lift_scale: 0.0,
        stretch: 0.0,
        count: 5,
        grow_w: 18.0,
        grow_h: 16.0,
        stretch_w: 24.0,
        stretch_h: -10.0,
        edge_overhang: 8.0,
        inset: 0.0,
    };
    assert_eq!(base.rect_dp(362.0, 54.0), None);

    let left = FloatingLensSpec {
        lift: 1.0,
        lift_scale: 1.0,
        ..base
    }
    .rect_dp(362.0, 54.0)
    .expect("left edge lens rect");
    assert!((left[0] - (-8.0)).abs() < 1e-4, "left={left:?}");
    assert!((left[1] - (-8.0)).abs() < 1e-4, "left={left:?}");
    assert!((left[2] - (362.0 / 5.0 + 18.0)).abs() < 1e-4);
    assert!((left[3] - 70.0).abs() < 1e-4);

    let mid = FloatingLensSpec {
        position: 2.0,
        lift: 1.0,
        lift_scale: 1.0,
        ..base
    }
    .rect_dp(362.0, 54.0)
    .expect("middle lens rect");
    let slot_w = 362.0 / 5.0;
    assert!((mid[0] - (slot_w * 2.0 - 9.0)).abs() < 1e-4, "mid={mid:?}");

    let right = FloatingLensSpec {
        position: 4.0,
        lift: 1.0,
        lift_scale: 1.0,
        ..base
    }
    .rect_dp(362.0, 54.0)
    .expect("right edge lens rect");
    assert!(
        (right[0] + right[2] - (362.0 + 8.0)).abs() < 1e-4,
        "right={right:?}"
    );

    // Velocity-driven jelly stretch widens horizontally and squashes vertically.
    let stretched = FloatingLensSpec {
        position: 2.0,
        lift: 1.0,
        lift_scale: 1.0,
        stretch: 0.5,
        ..base
    }
    .rect_dp(362.0, 54.0)
    .expect("stretched lens rect");
    assert!(stretched[2] > mid[2], "stretch widens lens horizontally");
    assert!(stretched[3] < mid[3], "stretch squashes lens vertically");
    let [inv_w, inv_h] = FloatingLensSpec {
        position: 2.0,
        lift: 1.0,
        lift_scale: 1.0,
        stretch: 0.5,
        ..base
    }
    .invert_bar_size_dp(stretched[2], stretched[3]);
    assert!((inv_w - 362.0).abs() < 1e-3, "inv_w={inv_w}");
    assert!((inv_h - 54.0).abs() < 1e-3, "inv_h={inv_h}");
}

#[test]
fn tab_lens_motion_overshoots_stretches_and_rebounds_before_settling() {
    use crate::animation::{Motion as _, test_instant};
    let ms = |v: u64| test_instant(v * 1_000_000);
    let mut motion = TabLensMotion::new(0.0);
    motion.retarget(
        TabLensTarget {
            position: 3.0,
            held: false,
            edge_overshoot: 0.0,
        },
        ms(0),
    );
    let mut max_pos = 0.0f32;
    let mut max_stretch = 0.0f32;
    let mut min_stretch = 0.0f32;
    let mut running = true;
    let mut t = 0u64;
    while running && t < 3000 {
        t += 16;
        running = motion.advance(ms(t));
        max_pos = max_pos.max(motion.position());
        max_stretch = max_stretch.max(motion.stretch());
        min_stretch = min_stretch.min(motion.stretch());
    }
    assert!(
        max_pos > 3.05,
        "underdamped travel spring should overshoot past tab 3: max_pos={max_pos}"
    );
    assert!(
        max_stretch > 0.25,
        "fast travel should stretch the lens horizontally: max_stretch={max_stretch}"
    );
    assert!(
        min_stretch < -0.02,
        "deceleration should rebound into a vertical bounce: min_stretch={min_stretch}"
    );
    assert!(!running, "tab lens motion must settle cleanly");
    assert_eq!(motion.position(), 3.0);
    assert_eq!(motion.lift(), 0.0);
    assert_eq!(motion.stretch(), 0.0);
}

#[test]
#[ignore = "requires a native GPU adapter for floating tab Liquid Lens pixels"]
fn floating_bar_held_and_switching_tab_renders_protruding_liquid_lens() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::tab_view::tests::floating_bar_held_and_switching_tab_renders_protruding_liquid_lens",
        check_floating_bar_liquid_lens,
    );
}

#[tessera]
fn four_tab_floating_fixture(probe: TestProbe<Option<State<usize>>>) {
    let page = remember(|| 0usize);
    probe.set(Some(page));
    tab_view(
        page.get(),
        vec![
            "Gallery".into(),
            "Foundations".into(),
            "Components".into(),
            "Appearance".into(),
        ],
    )
    .style(TabViewStyle::FloatingBar)
    .modifier(Modifier::new().fill_max_size())
    .on_select(move |index| page.set(index))
    .content(|index| {
        text(format!("Page {index}"));
    });
}

#[test]
fn floating_tab_bar_fast_scrub_with_vertical_arc_and_reversal_never_drops() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(428, 926)
        .scale_factor(1.0)
        .content(|| four_tab_floating_fixture(probe.clone()));
    ui.frames(2);
    let page = probe.get().expect("page state");
    let center = |ui: &UiTest, label: &str| {
        let snapshot = ui.inspect_accessibility().expect("semantics");
        let (_, node) = snapshot.find(label, Role::Tab).expect("tab");
        let b = node.bounds().expect("bounds");
        PxPosition::from_f32_xy(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32)
    };
    let gallery = center(&ui, "Gallery");
    let foundations = center(&ui, "Foundations");
    let appearance = center(&ui, "Appearance");

    // Fast horizontal drag -> vertical arc (|dy| > |dx|) -> reversal (dx == 0, dy != 0)
    // -> drift far above the bar -> release on Appearance.
    ui.touch_start(21, gallery);
    ui.frames(1);
    ui.touch_move(21, PxPosition::from_f32_xy(foundations.x, gallery.y));
    ui.frames(1);
    ui.touch_move(
        21,
        PxPosition::from_f32_xy(foundations.x + 2.0, gallery.y - 30.0),
    );
    ui.frames(1);
    ui.touch_move(21, PxPosition::from_f32_xy(appearance.x, gallery.y - 30.0));
    ui.frames(1);
    ui.touch_move(21, PxPosition::from_f32_xy(appearance.x, gallery.y - 120.0));
    ui.frames(1);
    ui.touch_end(21);
    ui.frames(60);
    assert_eq!(
        page.get(),
        3,
        "fast scrub with vertical arc and out-of-bounds release must stay locked and select Appearance"
    );
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);

    // Reverse scrub back to Foundations with a pure vertical jitter step.
    ui.touch_start(22, appearance);
    ui.frames(1);
    ui.touch_move(22, PxPosition::from_f32_xy(foundations.x, appearance.y));
    ui.frames(1);
    ui.touch_move(
        22,
        PxPosition::from_f32_xy(foundations.x, appearance.y - 18.0),
    );
    ui.frames(1);
    ui.touch_end(22);
    ui.frames(60);
    assert_eq!(
        page.get(),
        1,
        "vertical jitter during scrub must not drop selection back to the previous tab"
    );
}
