use std::{fs, path::Path};

use tessera_components::experiment::cupertino::theme::{Appearance, CupertinoIdiom};
use tessera_ui::{
    PxPosition,
    accesskit::{Action, Node, Role, Toggled},
    testing::UiTest,
};

use super::*;

fn setup(ui: &UiTest) {
    ui.run(|| tessera_ui::EntryRegistry::new().register_package(crate::res::i18n()));
}

fn find_node(ui: &UiTest, label: &str, role: Role) -> (tessera_ui::accesskit::NodeId, Node) {
    ui.inspect_accessibility()
        .unwrap()
        .nodes()
        .iter()
        .find(|(_, node)| node.role() == role && crate::has_label(node, label))
        .map(|(id, node)| (*id, node.clone()))
        .unwrap_or_else(|| panic!("missing {role:?}: {label}"))
}

fn click_node(ui: &mut UiTest, label: &str, role: Role) {
    let (_, node) = find_node(ui, label, role);
    let bounds = node.bounds().expect("node bounds");
    ui.click_at(PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    ));
    ui.frames(2);
}

fn has_heading(ui: &UiTest, label: &str) -> bool {
    ui.inspect_accessibility()
        .unwrap()
        .nodes()
        .iter()
        .any(|(_, node)| node.role() == Role::Heading && crate::has_label(node, label))
}

#[tessera]
fn shell_fixture(destination: CupertinoDestination, appearance: Appearance, idiom: CupertinoIdiom) {
    cupertino_showcase_preview(destination, appearance, idiom);
}

#[test]
fn responsive_shell_switches_between_split_sidebar_and_compact_tabs() {
    let mut ui = UiTest::new().viewport(1080, 768).content(|| {
        shell_fixture(
            CupertinoDestination::Gallery,
            Appearance::Light,
            CupertinoIdiom::Touch,
        )
    });
    setup(&ui);
    ui.frames(3);
    assert!(
        ui.inspect_accessibility()
            .unwrap()
            .nodes()
            .iter()
            .any(|(_, node)| crate::has_label(node, "Cupertino HIG"))
    );
    assert!(has_heading(&ui, "Components Gallery"));

    ui.resize(402, 874);
    ui.frames(3);
    for tab in ["Gallery", "Foundations", "Components", "Appearance"] {
        find_node(&ui, tab, Role::Tab);
    }
    assert!(has_heading(&ui, "Components Gallery"));
}

#[test]
fn gallery_filters_and_opens_all_hig_pages_with_prev_next_and_tabs() {
    let mut ui = UiTest::new().viewport(1280, 1200).content(|| {
        shell_fixture(
            CupertinoDestination::Gallery,
            Appearance::Light,
            CupertinoIdiom::Touch,
        )
    });
    setup(&ui);
    ui.frames(3);
    assert!(has_heading(&ui, "Components Gallery"));

    // Visit every HIG specification page via the sidebar.
    for dest in CupertinoDestination::PAGES {
        let title = ui.run(|| dest.title());
        let (row_id, _) = find_node(&ui, &title, Role::ListBoxOption);
        assert!(ui.accessibility_action(row_id, Action::Click));
        ui.frames(3);
        assert!(has_heading(&ui, &title), "missing heading for {title}");
    }

    // Open Liquid Glass and verify article tabs switch cleanly.
    let (glass_id, _) = find_node(&ui, "Liquid Glass", Role::ListBoxOption);
    assert!(ui.accessibility_action(glass_id, Action::Click));
    ui.frames(3);
    assert!(has_heading(&ui, "Liquid Glass"));

    let (guidelines_id, _) = find_node(&ui, "Guidelines", Role::RadioButton);
    assert!(ui.accessibility_action(guidelines_id, Action::Click));
    ui.frames(2);
    let (_, guidelines_btn) = find_node(&ui, "Guidelines", Role::RadioButton);
    assert_eq!(guidelines_btn.toggled(), Some(Toggled::True));

    let (a11y_id, _) = find_node(&ui, "Platform", Role::RadioButton);
    assert!(ui.accessibility_action(a11y_id, Action::Click));
    ui.frames(2);
    let (_, a11y_btn) = find_node(&ui, "Platform", Role::RadioButton);
    assert_eq!(a11y_btn.toggled(), Some(Toggled::True));

    // Verify Next / Previous footer navigation.
    let (next_id, _) = find_node(&ui, "Next: Color & Type", Role::Button);
    assert!(ui.accessibility_action(next_id, Action::Click));
    ui.frames(3);
    assert!(has_heading(&ui, "Color & Type"));

    let (prev_id, _) = find_node(&ui, "Previous: Liquid Glass", Role::Button);
    assert!(ui.accessibility_action(prev_id, Action::Click));
    ui.frames(3);
    assert!(has_heading(&ui, "Liquid Glass"));

    // Return to Gallery and exercise category filter chips.
    let (gallery_id, _) = find_node(&ui, "Components Gallery", Role::ListBoxOption);
    assert!(ui.accessibility_action(gallery_id, Action::Click));
    ui.frames(3);
    assert!(has_heading(&ui, "Components Gallery"));
    let (actions_chip, _) = find_node(&ui, "Actions", Role::Button);
    assert!(ui.accessibility_action(actions_chip, Action::Click));
    ui.frames(2);
    find_node(&ui, "Open Buttons & Groups", Role::Button);
    assert!(
        !ui.inspect_accessibility()
            .unwrap()
            .nodes()
            .iter()
            .any(|(_, node)| node.role() == Role::Button
                && crate::has_label(node, "Open Liquid Glass")),
        "Actions filter should hide Liquid Glass card"
    );
    let (all_chip, _) = find_node(&ui, "All", Role::Button);
    assert!(ui.accessibility_action(all_chip, Action::Click));
    ui.frames(2);
    find_node(&ui, "Open Liquid Glass", Role::Button);
}

#[test]
fn environment_inspector_updates_appearance_idiom_and_liquid_glass() {
    let mut ui = UiTest::new().viewport(1280, 960).content(|| {
        shell_fixture(
            CupertinoDestination::Gallery,
            Appearance::Light,
            CupertinoIdiom::Touch,
        )
    });
    setup(&ui);
    ui.frames(3);

    let (toggle_id, _) = find_node(&ui, "Customize Environment", Role::Button);
    assert!(ui.accessibility_action(toggle_id, Action::Click));
    ui.frames(3);

    let (dark_id, _) = find_node(&ui, "Dark", Role::RadioButton);
    assert!(ui.accessibility_action(dark_id, Action::Click));
    ui.frames(2);
    let (_, dark_btn) = find_node(&ui, "Dark", Role::RadioButton);
    assert_eq!(dark_btn.toggled(), Some(Toggled::True));

    let (desktop_id, _) = find_node(&ui, "Desktop", Role::RadioButton);
    assert!(ui.accessibility_action(desktop_id, Action::Click));
    ui.frames(2);
    let (_, desktop_btn) = find_node(&ui, "Desktop", Role::RadioButton);
    assert_eq!(desktop_btn.toggled(), Some(Toggled::True));

    let (glass_slider_id, glass_slider) = find_node(&ui, "Liquid Glass", Role::Slider);
    assert_eq!(glass_slider.numeric_value(), Some(0.5));
    assert!(!glass_slider.is_disabled());
    assert!(ui.accessibility_action(glass_slider_id, Action::Increment));
    ui.frames(2);
    let (_, glass_slider) = find_node(&ui, "Liquid Glass", Role::Slider);
    assert!(
        glass_slider.numeric_value().unwrap_or(0.0) > 0.5,
        "incrementing Liquid Glass slider must raise tint_amount: {:?}",
        glass_slider.numeric_value()
    );

    let (on_id, _) = find_node(&ui, "On", Role::RadioButton);
    assert!(ui.accessibility_action(on_id, Action::Click));
    ui.frames(2);
    let (_, on_btn) = find_node(&ui, "On", Role::RadioButton);
    assert_eq!(on_btn.toggled(), Some(Toggled::True));
    let (_, slider_on) = find_node(&ui, "Liquid Glass", Role::Slider);
    assert!(slider_on.is_disabled());

    let (off_id, _) = find_node(&ui, "Off", Role::RadioButton);
    assert!(ui.accessibility_action(off_id, Action::Click));
    ui.frames(2);
    let (_, slider_off) = find_node(&ui, "Liquid Glass", Role::Slider);
    assert!(!slider_off.is_disabled());

    let (sys_id, _) = find_node(&ui, "System", Role::RadioButton);
    assert!(ui.accessibility_action(sys_id, Action::Click));
    ui.frames(2);
    let (_, sys_btn) = find_node(&ui, "System", Role::RadioButton);
    assert_eq!(sys_btn.toggled(), Some(Toggled::True));
}

#[test]
fn cupertino_language_switcher_translates_all_destinations_without_leaking_keys() {
    let mut ui = UiTest::new().viewport(1280, 960).content(|| {
        shell_fixture(
            CupertinoDestination::Gallery,
            Appearance::Light,
            CupertinoIdiom::Touch,
        )
    });
    setup(&ui);
    ui.frames(3);
    assert!(has_heading(&ui, "Components Gallery"));

    let (switch_id, _) = find_node(&ui, "Switch to Simplified Chinese", Role::Button);
    assert!(ui.accessibility_action(switch_id, Action::Click));
    ui.frames(3);
    assert_eq!(ui.run(|| I18n::current().locale()), langid!("zh-CN"));

    for dest in CupertinoDestination::ALL {
        let zh_title = ui.run(|| dest.title());
        let (row_id, _) = find_node(&ui, &zh_title, Role::ListBoxOption);
        assert!(ui.accessibility_action(row_id, Action::Click));
        ui.frames(3);
        assert!(
            has_heading(&ui, &zh_title),
            "missing zh-CN heading for {zh_title}"
        );
        let snapshot = ui.inspect_accessibility().unwrap();
        for (_, node) in snapshot.nodes() {
            for candidate in [node.label(), node.value(), node.description()]
                .into_iter()
                .flatten()
            {
                assert!(
                    !candidate.contains("ui-cupertino-") && !candidate.contains("cupertino-"),
                    "raw localization key leaked on {}: {candidate}",
                    dest.id()
                );
            }
        }
    }

    let switch_back = ui.run(|| {
        I18N.format(
            "ui-switch-language",
            [("language", I18N.text("ui-english").into())],
        )
    });
    let (switch_back_id, _) = find_node(&ui, &switch_back, Role::Button);
    assert!(ui.accessibility_action(switch_back_id, Action::Click));
    ui.frames(3);
    assert_eq!(ui.run(|| I18n::current().locale()), langid!("en"));
    assert!(has_heading(&ui, "Sheets, Alerts & Popovers"));
}

#[test]
fn all_cupertino_symbols_are_well_formed_svgs() {
    for symbol in shared::CupertinoSymbol::ALL {
        let bytes = shared::cached_symbol_svg(symbol, 0x112233);
        let text = std::str::from_utf8(&bytes).expect("utf-8 svg");
        assert!(text.starts_with("<svg "), "{symbol:?} missing <svg header");
        assert!(text.ends_with("</svg>"), "{symbol:?} missing </svg> footer");
        assert!(
            !text.contains("currentColor"),
            "{symbol:?} left unsubstituted currentColor"
        );
        for forbidden in [
            "<clipPath",
            "<mask",
            "<filter",
            "stroke-dasharray",
            "<text",
            "<image",
        ] {
            assert!(
                !text.contains(forbidden),
                "{symbol:?} contains forbidden SVG feature {forbidden}"
            );
        }
    }
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires a native GPU adapter to verify all 68 SVG symbols render"]
fn all_cupertino_symbols_render_visible_pixels() {
    const COLS: usize = 9;
    const CELL: usize = 44;
    let rows = shared::CupertinoSymbol::ALL.len().div_ceil(COLS);
    let width = (COLS * CELL) as u32;
    let height = (rows * CELL) as u32;

    let session = tessera_ui::RuntimeSession::new();
    let _session = session.enter();
    let mut registry = tessera_ui::EntryRegistry::new();
    registry.register_package(tessera_components::ComponentsPackage);
    let mut ui = UiTest::new()
        .viewport(width, height)
        .scale_factor(1.0)
        .samples(4)
        .rendered(registry.finish())
        .content(move || {
            tessera_components::boxed::boxed()
                .alignment(tessera_components::alignment::Alignment::TopStart)
                .modifier(
                    tessera_ui::Modifier::new()
                        .fill_max_size()
                        .background(tessera_ui::Color::WHITE),
                )
                .children(move || {
                    for (idx, symbol) in shared::CupertinoSymbol::ALL.into_iter().enumerate() {
                        let (vb_w, vb_h, _) = shared::symbol_svg_spec(symbol);
                        let icon_w = f64::from(vb_w);
                        let icon_h = f64::from(vb_h);
                        let x = ((idx % COLS) * CELL) as f64 + (CELL as f64 - icon_w) * 0.5;
                        let y = ((idx / COLS) * CELL) as f64 + (CELL as f64 - icon_h) * 0.5;
                        shared::cupertino_symbol(symbol, Dp(24.0))
                            .color(tessera_ui::Color::BLACK)
                            .modifier(tessera_ui::Modifier::new().offset(Dp(x), Dp(y)));
                    }
                });
        });
    ui.frames(3);
    for _ in 0..3 {
        ui.frame();
    }
    let pixels = ui.read_pixels();
    let mut missing = Vec::new();
    for (idx, symbol) in shared::CupertinoSymbol::ALL.into_iter().enumerate() {
        let cx0 = (idx % COLS) * CELL;
        let cy0 = (idx / COLS) * CELL;
        let mut dark_count = 0usize;
        for dy in 0..CELL {
            for dx in 0..CELL {
                let offset = ((cy0 + dy) * width as usize + (cx0 + dx)) * 4;
                if pixels[offset] < 200 {
                    dark_count += 1;
                }
            }
        }
        if dark_count < 8 {
            missing.push((symbol, dark_count));
        }
    }
    assert!(
        missing.is_empty(),
        "symbols failed to render visible SVG pixels: {missing:?}"
    );
}

#[cfg(not(target_family = "wasm"))]
fn render_destination_pixels(
    destination: CupertinoDestination,
    appearance: Appearance,
    width: u32,
    height: u32,
    open_inspector: bool,
    open_tab: Option<&str>,
) -> Vec<u8> {
    let session = tessera_ui::RuntimeSession::new();
    let _session = session.enter();
    let mut registry = tessera_ui::EntryRegistry::new();
    registry.register_package(tessera_components::ComponentsPackage);
    registry.register_package(crate::res::i18n());
    registry.register_package(crate::pages::FONTS);
    let mut ui = UiTest::new()
        .viewport(width, height)
        .scale_factor(2.0)
        .samples(4)
        .rendered(registry.finish())
        .content(move || {
            cupertino_showcase_preview(destination, appearance, CupertinoIdiom::Touch)
        });
    ui.frames(4);
    if let Some(tab_label) = open_tab {
        click_node(&mut ui, tab_label, Role::Tab);
        ui.advance(std::time::Duration::from_millis(800));
    }
    if open_inspector {
        let (toggle_id, _) = find_node(&ui, "Customize Environment", Role::Button);
        assert!(ui.accessibility_action(toggle_id, Action::Click));
        ui.frames(2);
        ui.advance(std::time::Duration::from_millis(800));
    }
    for _ in 0..3 {
        ui.frame();
    }
    ui.read_pixels()
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires a native GPU adapter for redesigned Cupertino HIG visual captures"]
fn render_redesigned_cupertino_hig_showcase_captures() {
    let capture_dir = std::env::var("TESSERA_CUPERTINO_CAPTURE_DIR").ok();
    if let Some(dir) = &capture_dir {
        fs::create_dir_all(dir).expect("create capture directory");
    }

    let cases: [(
        &str,
        CupertinoDestination,
        Appearance,
        u32,
        u32,
        bool,
        Option<&str>,
    ); 8] = [
        (
            "wide_gallery_light.png",
            CupertinoDestination::Gallery,
            Appearance::Light,
            1668,
            1200,
            false,
            None,
        ),
        (
            "wide_gallery_dark.png",
            CupertinoDestination::Gallery,
            Appearance::Dark,
            1668,
            1200,
            false,
            None,
        ),
        (
            "wide_gallery_inspector_light.png",
            CupertinoDestination::Gallery,
            Appearance::Light,
            2200,
            1280,
            true,
            None,
        ),
        (
            "wide_liquid_glass_light.png",
            CupertinoDestination::LiquidGlass,
            Appearance::Light,
            1668,
            1200,
            false,
            None,
        ),
        (
            "wide_buttons_light.png",
            CupertinoDestination::Buttons,
            Appearance::Light,
            1668,
            1200,
            false,
            None,
        ),
        (
            "compact_gallery_light.png",
            CupertinoDestination::Gallery,
            Appearance::Light,
            804,
            1748,
            false,
            None,
        ),
        (
            "compact_appearance_light.png",
            CupertinoDestination::Gallery,
            Appearance::Light,
            804,
            1748,
            false,
            Some("Appearance"),
        ),
        (
            "compact_liquid_glass_light.png",
            CupertinoDestination::LiquidGlass,
            Appearance::Light,
            804,
            1748,
            false,
            None,
        ),
    ];

    let mut light_gallery = None;
    let mut dark_gallery = None;
    for (filename, destination, appearance, width, height, open_inspector, open_tab) in cases {
        let pixels = render_destination_pixels(
            destination,
            appearance,
            width,
            height,
            open_inspector,
            open_tab,
        );
        assert!(
            pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0),
            "{filename} render must not be empty"
        );
        if filename == "wide_gallery_light.png" {
            light_gallery = Some(pixels.clone());
        } else if filename == "wide_gallery_dark.png" {
            dark_gallery = Some(pixels.clone());
        }
        if let Some(dir) = &capture_dir {
            write_rgba_png(&Path::new(dir).join(filename), width, height, &pixels);
        }
    }
    assert_ne!(
        light_gallery.unwrap(),
        dark_gallery.unwrap(),
        "wide gallery light and dark renders must differ"
    );
}

#[cfg(not(target_family = "wasm"))]
fn write_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) {
    let stride = (width * 4) as usize;
    let mut raw = Vec::with_capacity((stride + 1) * height as usize);
    for row in 0..height as usize {
        raw.push(0); // filter type None
        let start = row * stride;
        raw.extend_from_slice(&rgba[start..start + stride]);
    }
    let zlib = zlib_store(&raw);

    let mut out = Vec::with_capacity(zlib.len() + 64);
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    push_png_chunk(&mut out, b"IHDR", &ihdr);
    push_png_chunk(&mut out, b"IDAT", &zlib);
    push_png_chunk(&mut out, b"IEND", &[]);
    fs::write(path, out).expect("write PNG capture");
}

#[cfg(not(target_family = "wasm"))]
fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 16);
    out.extend_from_slice(&[0x78, 0x01]);
    let chunks = data.chunks(65535);
    let count = chunks.len();
    for (idx, chunk) in chunks.enumerate() {
        let is_final = u8::from(idx + 1 == count);
        let len = chunk.len() as u16;
        out.push(is_final);
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

#[cfg(not(target_family = "wasm"))]
fn push_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in chunk_type.iter().chain(data.iter()) {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    out.extend_from_slice(&(!crc).to_be_bytes());
}

#[cfg(not(target_family = "wasm"))]
fn adler32(data: &[u8]) -> u32 {
    let mut s1 = 1u32;
    let mut s2 = 0u32;
    for &byte in data {
        s1 = (s1 + u32::from(byte)) % 65_521;
        s2 = (s2 + s1) % 65_521;
    }
    (s2 << 16) | s1
}

#[test]
fn bug1_repro_dismiss_environment_sheet_then_tap_floating_tab() {
    let mut ui = UiTest::new().viewport(428, 926).content(|| {
        shell_fixture(
            CupertinoDestination::Gallery,
            Appearance::Light,
            CupertinoIdiom::Touch,
        )
    });
    setup(&ui);
    ui.frames(3);
    assert!(has_heading(&ui, "Components Gallery"));

    // Open Environment bottom sheet via Customize Environment button.
    let (_, btn) = find_node(&ui, "Customize Environment", Role::Button);
    let b = btn.bounds().expect("customize env bounds");
    ui.click_at(PxPosition::from_f32_xy(
        ((b.x0 + b.x1) * 0.5) as f32,
        ((b.y0 + b.y1) * 0.5) as f32,
    ));
    ui.frames(4);
    find_node(&ui, "Environment", Role::Dialog);

    // Dismiss via scrim tap above the sheet.
    ui.click_at(PxPosition::from_f32_xy(214.0, 200.0));
    ui.frames(2);

    // (a) Immediately tap Appearance tab while sheet is still closing.
    let (_, tab) = find_node(&ui, "Appearance", Role::Tab);
    let tb = tab.bounds().expect("appearance tab bounds");
    let pos = PxPosition::from_f32_xy(
        ((tb.x0 + tb.x1) * 0.5) as f32,
        ((tb.y0 + tb.y1) * 0.5) as f32,
    );
    ui.pointer_press(1, pos, tessera_ui::PressKeyEventType::Left);
    ui.frames(3);
    ui.pointer_release(1, pos, tessera_ui::PressKeyEventType::Left);
    ui.frames(5);
    assert!(
        has_heading(&ui, "Appearance"),
        "(a) expected Appearance tab heading immediately after closing sheet"
    );

    // (b) Return to Gallery, reopen Environment sheet, dismiss, settle fully, then tap Appearance.
    let (_, gallery_tab) = find_node(&ui, "Gallery", Role::Tab);
    let gb = gallery_tab.bounds().expect("gallery tab bounds");
    ui.click_at(PxPosition::from_f32_xy(
        ((gb.x0 + gb.x1) * 0.5) as f32,
        ((gb.y0 + gb.y1) * 0.5) as f32,
    ));
    ui.frames(3);
    let (_, btn2) = find_node(&ui, "Customize Environment", Role::Button);
    let b2 = btn2.bounds().expect("customize env bounds");
    ui.click_at(PxPosition::from_f32_xy(
        ((b2.x0 + b2.x1) * 0.5) as f32,
        ((b2.y0 + b2.y1) * 0.5) as f32,
    ));
    ui.frames(4);
    ui.click_at(PxPosition::from_f32_xy(214.0, 200.0));
    ui.frames(2);
    ui.advance(std::time::Duration::from_millis(800));
    ui.frames(10);
    let (_, tab2) = find_node(&ui, "Appearance", Role::Tab);
    let tb2 = tab2.bounds().expect("appearance tab bounds");
    let pos2 = PxPosition::from_f32_xy(
        ((tb2.x0 + tb2.x1) * 0.5) as f32,
        ((tb2.y0 + tb2.y1) * 0.5) as f32,
    );
    ui.pointer_press(2, pos2, tessera_ui::PressKeyEventType::Left);
    ui.frames(3);
    ui.pointer_release(2, pos2, tessera_ui::PressKeyEventType::Left);
    ui.frames(5);
    assert!(
        has_heading(&ui, "Appearance"),
        "(b) expected Appearance tab heading after sheet fully settled"
    );
}

#[test]
fn components_tab_navigation_next_previous_back_and_tab_roundtrip() {
    let mut ui = UiTest::new().viewport(428, 926).content(|| {
        shell_fixture(
            CupertinoDestination::Gallery,
            Appearance::Light,
            CupertinoIdiom::Touch,
        )
    });
    setup(&ui);
    ui.frames(3);

    // Switch to Components tab and open Buttons & Groups.
    let (comp_tab_id, _) = find_node(&ui, "Components", Role::Tab);
    assert!(ui.accessibility_action(comp_tab_id, Action::Click));
    ui.frames(3);
    let (buttons_row, _) = find_node(&ui, "Buttons & Groups", Role::ListBoxOption);
    assert!(ui.accessibility_action(buttons_row, Action::Click));
    ui.frames(3);
    assert!(has_heading(&ui, "Buttons & Groups"));

    // Navigate forward via Next and backward via Previous inside Components tab.
    let (next_btn, _) = find_node(&ui, "Next: Menus & Edit Actions", Role::Button);
    assert!(ui.accessibility_action(next_btn, Action::Click));
    ui.frames(3);
    assert!(has_heading(&ui, "Menus & Edit Actions"));

    // Switch away to Appearance and back to Components; Menus & Edit Actions must persist.
    let (app_tab, _) = find_node(&ui, "Appearance", Role::Tab);
    assert!(ui.accessibility_action(app_tab, Action::Click));
    ui.frames(3);
    assert!(has_heading(&ui, "Appearance"));
    let (comp_tab_again, _) = find_node(&ui, "Components", Role::Tab);
    assert!(ui.accessibility_action(comp_tab_again, Action::Click));
    ui.frames(3);
    assert!(has_heading(&ui, "Menus & Edit Actions"));

    let (prev_btn, _) = find_node(&ui, "Previous: Buttons & Groups", Role::Button);
    assert!(ui.accessibility_action(prev_btn, Action::Click));
    ui.frames(3);
    assert!(has_heading(&ui, "Buttons & Groups"));

    // Back button returns to the Components directory list.
    let (back_btn, _) = find_node(&ui, "Components", Role::Button);
    assert!(ui.accessibility_action(back_btn, Action::Click));
    ui.frames(3);
    assert!(has_heading(&ui, "Components"));
    find_node(&ui, "Menus & Edit Actions", Role::ListBoxOption);
}
