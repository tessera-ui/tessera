use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    Color, Dp, Modifier, State,
    accesskit::{Action, Role},
    remember, tessera,
    testing::{TestProbe, UiTest, WorkPhase},
};

use crate::{alignment::Alignment, boxed::boxed, image::ImageData, spacer::spacer};

use super::{
    super::{
        button::button,
        glass::{GlassAppearance, GlassMaterial, glass},
        theme::{Appearance, HigTheme, hig_theme},
    },
    GlassGroupLayout, glass_group,
};

fn stripes() -> ImageData {
    let (width, height) = (240, 120);
    let mut pixels = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        for x in 0..width {
            let stripe = if (x + y) / 12 % 2 == 0 { 36 } else { 0 };
            pixels.extend_from_slice(&[
                (60 + x * 150 / width + stripe) as u8,
                (90 + y * 100 / height) as u8,
                (220 - x * 80 / width) as u8,
                255,
            ]);
        }
    }
    ImageData::from_rgba(pixels, width as u32, height as u32)
}

#[tessera]
fn fixture(probe: TestProbe<Option<State<bool>>>) {
    let visible = remember(|| false);
    let image = remember(stripes);
    probe.set(Some(visible));
    boxed()
        .alignment(Alignment::Center)
        .modifier(Modifier::new().size(Dp(240.0), Dp(120.0)))
        .children(move || {
            crate::image::image()
                .painter(image.get())
                .modifier(Modifier::new().fill_max_size());
            if visible.get() {
                glass_group().spacing(Dp(16.0)).gap(Dp(6.0)).child(|| {
                    spacer().modifier(Modifier::new().size(Dp(44.0), Dp(36.0)));
                    spacer().modifier(Modifier::new().size(Dp(44.0), Dp(36.0)));
                });
            }
        });
}

#[test]
#[ignore = "requires a native GPU adapter for glass pixels"]
fn fused_glass_leaves_the_backdrop_untouched_beyond_its_shadow_at_one_pixel_per_point() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(240, 120)
        .scale_factor(1.0)
        .rendered(crate::TesseraComponents)
        .content(|| fixture(probe.clone()));
    ui.frames(3);
    let backdrop = ui.read_pixels();
    ui.run(|| probe.get().expect("fixture state").set(true));
    ui.frames(3);
    let glass = ui.read_pixels();
    let group = ui.node("glass_group").bounds();
    let reach = 12;
    let mut changed = 0;
    for y in 0..120 {
        for x in 0..240 {
            let near = x >= group.x.0 - reach
                && x < group.x.0 + group.width.0 + reach
                && y >= group.y.0 - reach
                && y < group.y.0 + group.height.0 + reach;
            let index = (y * 240 + x) as usize * 4;
            let delta = (0..3)
                .map(|channel| backdrop[index + channel].abs_diff(glass[index + channel]))
                .max()
                .expect("three channels");
            if near {
                changed += usize::from(delta > 8);
            } else {
                assert!(delta <= 2, "pixel ({x}, {y}) changed by {delta}");
            }
        }
    }
    assert!(
        changed > 1000,
        "the glass must render: {changed} pixels changed"
    );
}

#[derive(Clone, Copy)]
struct ThemeGlassControls {
    dark: State<bool>,
    tint: State<Option<Color>>,
    clicks: State<u32>,
}

#[tessera]
fn themed_glass_fixture(probe: TestProbe<Option<ThemeGlassControls>>) {
    let dark = remember(|| false);
    let tint = remember(|| None::<Color>);
    let clicks = remember(|| 0_u32);
    probe.set(Some(ThemeGlassControls { dark, tint, clicks }));
    let appearance = if dark.get() {
        Appearance::Dark
    } else {
        Appearance::Light
    };
    hig_theme().theme(HigTheme { appearance }).child(move || {
        glass()
            .tint_optional(tint.get())
            .accessibility_role(Role::Group)
            .accessibility_label("Navigation")
            .child(move || {
                glass_group()
                    .tint_optional(tint.get())
                    .gap(Dp(6.0))
                    .child(move || {
                        button("Back").on_click(move || clicks.set(clicks.get() + 1));
                        spacer().modifier(Modifier::new().size(Dp(44.0), Dp(24.0)));
                    });
            });
    });
}

#[test]
fn inherited_theme_appearance_tint_and_panel_semantics_repaint_without_remeasuring_or_hiding_children()
 {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(240, 120)
        .with_render_graph()
        .content(|| themed_glass_fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().expect("themed glass controls");
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        1
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 1);
    assert!(
        ui.inspect_accessibility()
            .expect("accessibility tree")
            .find("Navigation", Role::Group)
            .is_some()
    );
    let (back_id, back) = ui.accessibility_node("Back");
    assert_eq!(back.role(), Role::Button);
    assert!(ui.accessibility_action(back_id, Action::Click));
    ui.frame();
    assert_eq!(controls.clicks.get(), 1);

    ui.frame();
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        0
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 0);

    controls.dark.set(true);
    ui.frame();
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        0
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Place), 0);
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 1);

    let dark_tint = HigTheme {
        appearance: Appearance::Dark,
    }
    .tint_color();
    controls.tint.set(Some(dark_tint));
    ui.frame();
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        0
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Place), 0);
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 1);

    for (appearance, glass_appearance) in [
        (Appearance::Light, GlassAppearance::Light),
        (Appearance::Dark, GlassAppearance::Dark),
    ] {
        let untinted = GlassMaterial::Regular.optics(glass_appearance);
        assert_eq!(
            GlassMaterial::Regular.with_tint(glass_appearance, None),
            untinted
        );
        let tinted = GlassMaterial::Regular
            .with_tint(glass_appearance, Some(HigTheme { appearance }.tint_color()));
        assert!(tinted.face_max_luma > untinted.face_max_luma);
        let rows = tinted.face_rows.expect("tinted face rows");
        let green_backdrop = [
            rows[0][1] + rows[0][3],
            rows[1][1] + rows[1][3],
            rows[2][1] + rows[2][3],
        ];
        assert!(
            green_backdrop[2] > green_backdrop[1] + 0.2
                && green_backdrop[1] > green_backdrop[0] + 0.4,
            "blue tint must dominate opposing green backdrop in {appearance:?}: {green_backdrop:?}"
        );
    }
}

#[tessera]
fn mixed_tint_fixture() {
    let cyan = HigTheme {
        appearance: Appearance::Dark,
    }
    .system_cyan();
    hig_theme()
        .theme(HigTheme {
            appearance: Appearance::Dark,
        })
        .child(move || {
            glass_group()
                .spacing(Dp(20.0))
                .gap(Dp(12.0))
                .child(move || {
                    glass().child(|| {
                        spacer().modifier(Modifier::new().size(Dp(80.0), Dp(36.0)));
                    });
                    glass().tint(cyan).child(|| {
                        spacer().modifier(Modifier::new().size(Dp(100.0), Dp(36.0)));
                    });
                });
        });
}

#[test]
fn mixed_tint_glass_children_fuse_into_one_command_with_distinct_tints() {
    super::TEST_GLASS_COMMANDS.with(|commands| commands.borrow_mut().clear());
    let mut ui = UiTest::new()
        .viewport(320, 120)
        .with_render_graph()
        .content(mixed_tint_fixture);
    ui.frame();
    let commands = super::TEST_GLASS_COMMANDS.with(|commands| commands.borrow().clone());
    assert_eq!(commands.len(), 1, "expected one fused liquid glass command");
    let command = &commands[0];
    assert!(command.dark);
    assert_eq!(command.smoothness, 20.0);
    assert_eq!(command.elements.len(), 2);
    assert_eq!(command.elements[0].tint, [0.0; 4]);
    let expected_cyan = super::super::glass::color_to_srgba(
        HigTheme {
            appearance: Appearance::Dark,
        }
        .system_cyan(),
    );
    assert_eq!(command.elements[1].tint, expected_cyan);
    assert_eq!(
        command.material,
        GlassMaterial::Regular.optics(GlassAppearance::Dark)
    );
}
