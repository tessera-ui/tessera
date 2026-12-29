use std::{fs, path::Path};

use tessera_components::experiment::cupertino::theme::{Appearance, CupertinoIdiom};
use tessera_ui::{
    PxPosition,
    accesskit::{Action, Node, Role},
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
fn shell_fixture(appearance: Appearance, idiom: CupertinoIdiom) {
    cupertino_showcase_preview(ShowcaseScreen::LiquidGlass, appearance, idiom);
}

#[test]
fn responsive_shell_switches_between_split_sidebar_and_floating_tab_bar() {
    let mut ui = UiTest::new()
        .viewport(1024, 768)
        .content(|| shell_fixture(Appearance::Light, CupertinoIdiom::Touch));
    setup(&ui);
    ui.frames(3);
    assert!(
        ui.inspect_accessibility()
            .unwrap()
            .nodes()
            .iter()
            .any(|(_, node)| { crate::has_label(node, "Tessera Cupertino") })
    );
    assert!(has_heading(&ui, "Liquid Glass"));

    ui.resize(402, 874);
    ui.frames(3);
    assert!(
        ui.inspect_accessibility()
            .unwrap()
            .nodes()
            .iter()
            .any(|(_, node)| { crate::has_label(node, "Catalog") })
    );
    assert!(has_heading(&ui, "Liquid Glass"));
}

#[test]
fn sidebar_selects_all_seven_screens_and_settings_controls_update_theme() {
    let mut ui = UiTest::new()
        .viewport(1024, 1200)
        .content(|| shell_fixture(Appearance::Light, CupertinoIdiom::Touch));
    setup(&ui);
    ui.frames(3);

    for screen in ShowcaseScreen::ALL {
        let title = ui.run(|| screen.title());
        let (row_id, _) = find_node(&ui, &title, Role::ListBoxOption);
        assert!(ui.accessibility_action(row_id, Action::Click));
        ui.frames(3);
        assert!(has_heading(&ui, &title), "missing heading for {title}");
    }

    let (settings_id, _) = find_node(&ui, "System Settings", Role::ListBoxOption);
    assert!(ui.accessibility_action(settings_id, Action::Click));
    ui.frames(3);

    let (airplane_id, _) = find_node(&ui, "Airplane Mode", Role::Switch);
    assert!(ui.accessibility_action(airplane_id, Action::Click));
    ui.frames(2);
    let (_, airplane) = find_node(&ui, "Airplane Mode", Role::Switch);
    assert_eq!(
        airplane.toggled(),
        Some(tessera_ui::accesskit::Toggled::True)
    );

    let (dark_id, _) = find_node(&ui, "Dark", Role::RadioButton);
    assert!(ui.accessibility_action(dark_id, Action::Click));
    ui.frames(2);
    let (_, dark) = find_node(&ui, "Dark", Role::RadioButton);
    assert_eq!(dark.toggled(), Some(tessera_ui::accesskit::Toggled::True));
}

#[test]
fn pointer_clicks_navigate_across_all_sidebar_and_compact_tab_screens() {
    let mut ui = UiTest::new()
        .viewport(2000, 1284)
        .scale_factor(2.0)
        .content(|| shell_fixture(Appearance::Light, CupertinoIdiom::Touch));
    setup(&ui);
    ui.frames(3);

    for screen in [
        ShowcaseScreen::SystemSettings,
        ShowcaseScreen::ControlsAndMenus,
        ShowcaseScreen::SearchAndInputs,
        ShowcaseScreen::Collections,
        ShowcaseScreen::IndicatorsAndEmpty,
        ShowcaseScreen::Presentations,
        ShowcaseScreen::LiquidGlass,
    ] {
        let title = ui.run(|| screen.title());
        click_node(&mut ui, &title, Role::ListBoxOption);
        assert!(has_heading(&ui, &title), "missing heading for {title}");
    }

    click_node(&mut ui, "Hide Sidebar", Role::Button);
    click_node(&mut ui, "Show Sidebar", Role::Button);
    click_node(&mut ui, "System Settings", Role::ListBoxOption);
    assert!(has_heading(&ui, "System Settings"));

    ui.resize(780, 1688);
    ui.frames(3);

    for (tab, heading) in [
        ("Settings", "System Settings"),
        ("Controls", "Controls & Menus"),
        ("Inputs", "Search & Inputs"),
        ("Catalog", "Collections & Tables"),
    ] {
        click_node(&mut ui, tab, Role::Tab);
        assert!(
            has_heading(&ui, heading),
            "missing heading {heading} after clicking tab {tab}"
        );
    }

    for (scope, heading) in [
        ("Progress", "Progress & Gauges"),
        ("Sheets", "Sheets & Alerts"),
        ("Collections", "Collections & Tables"),
    ] {
        click_node(&mut ui, scope, Role::RadioButton);
        assert!(
            has_heading(&ui, heading),
            "missing heading {heading} after clicking scope {scope}"
        );
    }

    click_node(&mut ui, "Glass", Role::Tab);
    assert!(has_heading(&ui, "Liquid Glass"));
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

#[test]
fn cupertino_language_switcher_translates_all_seven_screens() {
    let mut ui = UiTest::new()
        .viewport(1280, 960)
        .content(|| shell_fixture(Appearance::Light, CupertinoIdiom::Touch));
    setup(&ui);
    ui.frames(3);
    assert!(has_heading(&ui, "Liquid Glass"));

    // Click the Cupertino toolbar globe button to switch to Simplified Chinese.
    let (switch_id, _) = find_node(&ui, "Switch to Simplified Chinese", Role::Button);
    assert!(ui.accessibility_action(switch_id, Action::Click));
    ui.frames(3);
    assert_eq!(ui.run(|| I18n::current().locale()), langid!("zh-CN"));

    for screen in ShowcaseScreen::ALL {
        let zh_title = ui.run(|| screen.title());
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
                    screen.id()
                );
            }
        }
    }

    // Switch back to English via the System Settings Language segmented picker.
    let (settings_id, _) = find_node(&ui, "系统设置", Role::ListBoxOption);
    assert!(ui.accessibility_action(settings_id, Action::Click));
    ui.frames(3);
    let (en_id, _) = find_node(&ui, "English", Role::RadioButton);
    assert!(ui.accessibility_action(en_id, Action::Click));
    ui.frames(3);
    assert_eq!(ui.run(|| I18n::current().locale()), langid!("en"));
    assert!(has_heading(&ui, "System Settings"));
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires a native GPU adapter to verify all 66 SVG symbols render"]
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
fn count_distinct_ink_pixels(
    pixels: &[u8],
    width: usize,
    height: usize,
    rect: (usize, usize, usize, usize),
) -> usize {
    let x0 = rect.0.min(width.saturating_sub(1));
    let y0 = rect.1.min(height.saturating_sub(1));
    let x1 = rect.2.min(width.saturating_sub(1));
    let y1 = rect.3.min(height.saturating_sub(1));
    let mut rs = Vec::new();
    let mut gs = Vec::new();
    let mut bs = Vec::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            let idx = (y * width + x) * 4;
            rs.push(pixels[idx]);
            gs.push(pixels[idx + 1]);
            bs.push(pixels[idx + 2]);
        }
    }
    if rs.is_empty() {
        return 0;
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    let (mr, mg, mb) = (i32::from(rs[mid]), i32::from(gs[mid]), i32::from(bs[mid]));
    let mut count = 0usize;
    for y in y0..=y1 {
        for x in x0..=x1 {
            let idx = (y * width + x) * 4;
            let dist = (i32::from(pixels[idx]) - mr).abs()
                + (i32::from(pixels[idx + 1]) - mg).abs()
                + (i32::from(pixels[idx + 2]) - mb).abs();
            if dist >= 35 {
                count += 1;
            }
        }
    }
    count
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires a native GPU adapter to verify compact floating tab icons stay visible during transitions"]
fn compact_floating_tab_icons_stay_visible_during_press_and_switch() {
    let (vw, vh) = (402usize, 480usize);
    let session = tessera_ui::RuntimeSession::new();
    let _session = session.enter();
    let mut registry = tessera_ui::EntryRegistry::new();
    registry.register_package(tessera_components::ComponentsPackage);
    registry.register_package(crate::res::i18n());
    registry.register_package(crate::pages::FONTS);
    let mut ui = UiTest::new()
        .viewport(vw as u32, vh as u32)
        .scale_factor(1.0)
        .samples(4)
        .rendered(registry.finish())
        .content(|| {
            cupertino_showcase_preview(
                ShowcaseScreen::LiquidGlass,
                Appearance::Light,
                CupertinoIdiom::Touch,
            );
        });
    ui.frames(6);
    for _ in 0..3 {
        ui.frame();
    }
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let mut tabs = Vec::new();
    for label in ["Glass", "Settings", "Controls", "Inputs", "Catalog"] {
        let (_, node) = snapshot
            .nodes()
            .iter()
            .find(|(_, node)| node.role() == Role::Tab && crate::has_label(node, label))
            .unwrap_or_else(|| panic!("missing tab {label}"));
        let b = node.bounds().expect("tab bounds");
        let icon_rect = (
            (b.x0 as usize).saturating_add(12),
            (b.y0 as usize).saturating_add(4),
            (b.x1 as usize).saturating_sub(12),
            (b.y0 + (b.y1 - b.y0) * 0.65) as usize,
        );
        let center =
            PxPosition::from_f32_xy(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32);
        tabs.push((label, icon_rect, center));
    }

    let check_all_icons = |step: &str, pixels: &[u8]| {
        for &(label, rect, _) in &tabs {
            let ink = count_distinct_ink_pixels(pixels, vw, vh, rect);
            assert!(
                ink >= 12,
                "tab icon {label} dropped out at {step}: only {ink} ink pixels in {rect:?}"
            );
        }
    };

    check_all_icons("rest", &ui.read_pixels());
    ui.touch_start(7, tabs[0].2);
    for frame in 0..4 {
        ui.frame();
        check_all_icons(&format!("press tab 0 frame {frame}"), &ui.read_pixels());
    }
    ui.touch_move(7, tabs[1].2);
    for frame in 0..4 {
        ui.frame();
        check_all_icons(&format!("drag tab 1 frame {frame}"), &ui.read_pixels());
    }
    ui.touch_move(7, tabs[2].2);
    for frame in 0..4 {
        ui.frame();
        check_all_icons(&format!("drag tab 2 frame {frame}"), &ui.read_pixels());
    }
    ui.touch_end(7);
    ui.frames(75);
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[cfg(not(target_family = "wasm"))]
#[test]
#[ignore = "requires a native GPU adapter for headless showcase renders"]
fn render_all_seven_cupertino_showcase_screens_in_light_and_dark() {
    let capture_dir = std::env::var("TESSERA_CUPERTINO_CAPTURE_DIR").ok();
    if let Some(dir) = &capture_dir {
        fs::create_dir_all(dir).expect("create capture directory");
    }

    for screen in ShowcaseScreen::ALL {
        let light_pixels = render_screen_pixels(screen, Appearance::Light, 1668, 2388);
        let dark_pixels = render_screen_pixels(screen, Appearance::Dark, 804, 1748);

        assert!(
            light_pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0),
            "{} light render must not be empty",
            screen.id()
        );
        assert!(
            dark_pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0),
            "{} dark render must not be empty",
            screen.id()
        );
        assert_ne!(
            &light_pixels[..400],
            &dark_pixels[..400],
            "{} light and dark renders should differ",
            screen.id()
        );

        if let Some(dir) = &capture_dir {
            let light_path = Path::new(dir).join(format!("ipad_{}_light.png", screen.id()));
            let dark_path = Path::new(dir).join(format!("iphone_{}_dark.png", screen.id()));
            write_rgba_png(&light_path, 1668, 2388, &light_pixels);
            write_rgba_png(&dark_path, 804, 1748, &dark_pixels);
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn render_screen_pixels(
    screen: ShowcaseScreen,
    appearance: Appearance,
    width: u32,
    height: u32,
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
        .content(move || cupertino_showcase_preview(screen, appearance, CupertinoIdiom::Touch));
    ui.frames(3);
    // Allow progressive GPU texture uploads (4 MiB per-frame budget) to complete.
    for _ in 0..3 {
        ui.frame();
    }
    ui.read_pixels()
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
