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
        theme::{Appearance, CupertinoTheme, cupertino_theme},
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
    cupertino_theme()
        .theme(CupertinoTheme { appearance })
        .child(move || {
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

    let dark_tint = CupertinoTheme {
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
        let tinted = GlassMaterial::Regular.with_tint(
            glass_appearance,
            Some(CupertinoTheme { appearance }.tint_color()),
        );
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
    let cyan = CupertinoTheme {
        appearance: Appearance::Dark,
    }
    .system_cyan();
    cupertino_theme()
        .theme(CupertinoTheme {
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
        CupertinoTheme {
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

#[tessera]
fn glass_optics_fixture() {
    use crate::{
        experiment::cupertino::{
            tab_view::{TabItem, TabViewStyle, tab_view},
            theme::{CupertinoIdiom, srgb},
        },
        modifier::ModifierExt as _,
    };

    let orange = srgb(224, 180, 44);
    let lavender = srgb(232, 208, 246);
    let blue = srgb(0, 136, 255);
    let teal = srgb(8, 72, 80);
    let light_cyan = CupertinoTheme {
        appearance: Appearance::Light,
    }
    .system_cyan();
    let dark_cyan = CupertinoTheme {
        appearance: Appearance::Dark,
    }
    .system_cyan();

    boxed()
        .alignment(Alignment::TopStart)
        .modifier(Modifier::new().size(Dp(260.0), Dp(272.0)))
        .children(move || {
            // Row 1: untinted Light Regular capsule over pure white.
            boxed()
                .alignment(Alignment::TopStart)
                .modifier(
                    Modifier::new()
                        .size(Dp(260.0), Dp(64.0))
                        .background(Color::WHITE),
                )
                .children(|| {
                    glass()
                        .material(GlassMaterial::Regular)
                        .appearance(GlassAppearance::Light)
                        .modifier(
                            Modifier::new()
                                .offset(Dp(40.0), Dp(14.0))
                                .size(Dp(100.0), Dp(36.0)),
                        );
                });

            // Row 2: cyan-tinted Light & Dark Regular capsules over warm orange.
            boxed()
                .alignment(Alignment::TopStart)
                .modifier(
                    Modifier::new()
                        .offset(Dp::ZERO, Dp(64.0))
                        .size(Dp(260.0), Dp(64.0))
                        .background(orange),
                )
                .children(move || {
                    glass()
                        .material(GlassMaterial::Regular)
                        .appearance(GlassAppearance::Light)
                        .tint(light_cyan)
                        .modifier(
                            Modifier::new()
                                .offset(Dp(20.0), Dp(14.0))
                                .size(Dp(80.0), Dp(36.0)),
                        );
                    glass()
                        .material(GlassMaterial::Regular)
                        .appearance(GlassAppearance::Dark)
                        .tint(dark_cyan)
                        .modifier(
                            Modifier::new()
                                .offset(Dp(150.0), Dp(14.0))
                                .size(Dp(80.0), Dp(36.0)),
                        );
                });

            // Row 3: untinted Light Regular capsule 10dp right of a blue block on lavender.
            boxed()
                .alignment(Alignment::TopStart)
                .modifier(
                    Modifier::new()
                        .offset(Dp::ZERO, Dp(128.0))
                        .size(Dp(260.0), Dp(64.0))
                        .background(lavender),
                )
                .children(move || {
                    spacer().modifier(
                        Modifier::new()
                            .offset(Dp(20.0), Dp(14.0))
                            .size(Dp(50.0), Dp(36.0))
                            .background(blue),
                    );
                    glass()
                        .material(GlassMaterial::Regular)
                        .appearance(GlassAppearance::Light)
                        .modifier(
                            Modifier::new()
                                .offset(Dp(80.0), Dp(14.0))
                                .size(Dp(100.0), Dp(36.0)),
                        );
                });

            // Row 4: Dark floating tab bar over saturated teal backdrop.
            cupertino_theme()
                .theme(CupertinoTheme {
                    appearance: Appearance::Dark,
                })
                .idiom(CupertinoIdiom::Touch)
                .child(move || {
                    boxed()
                        .alignment(Alignment::TopStart)
                        .modifier(
                            Modifier::new()
                                .offset(Dp::ZERO, Dp(192.0))
                                .size(Dp(260.0), Dp(80.0))
                                .background(teal),
                        )
                        .children(|| {
                            tab_view(0, vec!["Glass".into(), "Catalog".into()])
                                .style(TabViewStyle::FloatingBar)
                                .items(vec![TabItem::new("Glass"), TabItem::new("Catalog")])
                                .modifier(Modifier::new().fill_max_size());
                        });
                });
        });
}

#[test]
#[ignore = "requires a native GPU adapter for glass pixels"]
fn liquid_glass_renders_apple_hairline_rims_refraction_and_recessed_pills() {
    let mut ui = UiTest::new()
        .viewport(520, 544)
        .scale_factor(2.0)
        .samples(4)
        .rendered(crate::TesseraComponents)
        .content(glass_optics_fixture);
    ui.frames(3);
    let pixels = ui.read_pixels();
    let px = |x: usize, y: usize| -> [u8; 3] {
        let i = (y * 520 + x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };

    // 1. Hairline outer rim on untinted Light glass over white.
    let left_rim = px(79, 64);
    let top_rim = px(180, 27);
    let outside_left = px(78, 64);
    assert!(
        (190..=206).contains(&left_rim[0]),
        "expected left outer rim in 190..=206, got {left_rim:?}"
    );
    assert!(
        (228..=241).contains(&top_rim[0]),
        "expected top outer rim in 228..=241, got {top_rim:?}"
    );
    assert!(
        outside_left[0] >= 252,
        "expected 2px outside left edge to stay white, got {outside_left:?}"
    );

    // 2. Cyan-tinted outer right rim: cyan in Light mode, darkened warm backdrop in Dark mode.
    let light_right_rim = px(200, 192);
    let dark_right_rim = px(460, 192);
    assert!(
        i32::from(light_right_rim[2]) > i32::from(light_right_rim[0]) + 100,
        "expected Light tinted right rim to be cyan-dominant, got {light_right_rim:?}"
    );
    assert!(
        i32::from(dark_right_rim[0]) > i32::from(dark_right_rim[2]) + 60,
        "expected Dark tinted right rim to darken warm backdrop, got {dark_right_rim:?}"
    );

    // 3. Refraction pulls blue block 10dp left into inner-left meniscus of glass capsule.
    let meniscus_edge = px(160, 320);
    let meniscus = px(161, 320);
    let interior = px(260, 320);
    let meniscus_edge_br = i32::from(meniscus_edge[2]) - i32::from(meniscus_edge[0]);
    let meniscus_br = i32::from(meniscus[2]) - i32::from(meniscus[0]);
    let interior_br = i32::from(interior[2]) - i32::from(interior[0]);
    assert!(
        meniscus_edge_br >= interior_br + 35 && meniscus_br >= interior_br + 18,
        "expected blue refraction meniscus: edge={meniscus_edge:?} meniscus={meniscus:?} interior={interior:?}"
    );

    // 4. Recessed active tab pill darkens luminance while preserving teal chroma.
    let active_tab = px(64, 458);
    let inactive_tab = px(456, 458);
    let active_luma =
        i32::from(active_tab[0]) + i32::from(active_tab[1]) + i32::from(active_tab[2]);
    let inactive_luma =
        i32::from(inactive_tab[0]) + i32::from(inactive_tab[1]) + i32::from(inactive_tab[2]);
    assert!(
        active_luma < inactive_luma,
        "expected active recessed pill darker than inactive: active={active_tab:?} inactive={inactive_tab:?}"
    );
    assert!(
        active_tab[2] >= 65,
        "expected active recessed pill to preserve teal chroma: active={active_tab:?}"
    );
}

#[test]
fn liquid_glass_preference_optics_interpolate_and_honor_reduce_transparency() {
    use super::super::glass::GlassTreatment;

    for material in [GlassMaterial::Regular, GlassMaterial::Clear] {
        for appearance in [GlassAppearance::Light, GlassAppearance::Dark] {
            let clear = material.optics_with_treatment(
                appearance,
                GlassTreatment {
                    tint_amount: 0.0,
                    reduce_transparency: false,
                },
            );
            let default = material.optics_with_treatment(
                appearance,
                GlassTreatment {
                    tint_amount: 0.5,
                    reduce_transparency: false,
                },
            );
            let baseline = material.optics(appearance);
            let tinted = material.optics_with_treatment(
                appearance,
                GlassTreatment {
                    tint_amount: 1.0,
                    reduce_transparency: false,
                },
            );
            let reduced = material.optics_with_treatment(
                appearance,
                GlassTreatment {
                    tint_amount: 0.0,
                    reduce_transparency: true,
                },
            );

            assert_eq!(default, baseline, "{material:?} {appearance:?}");
            assert!(
                clear.blur_radius < default.blur_radius && default.blur_radius < tinted.blur_radius,
                "blur ordering failed for {material:?} {appearance:?}: clear={}, default={}, tinted={}",
                clear.blur_radius,
                default.blur_radius,
                tinted.blur_radius
            );
            assert!(
                clear.face.fill[3] <= default.face.fill[3]
                    && default.face.fill[3] < tinted.face.fill[3],
                "fill alpha ordering failed for {material:?} {appearance:?}: clear={}, default={}, tinted={}",
                clear.face.fill[3],
                default.face.fill[3],
                tinted.face.fill[3]
            );
            assert_eq!(reduced.refraction_opacity, 0.0);
            assert_eq!(reduced.blur_radius, 0.0);
            assert!(reduced.face.fill[3] >= 0.95);
        }
    }
}

#[derive(Clone, Copy)]
struct LiquidGlassPreferenceControls {
    tint_amount: State<Option<f32>>,
    reduce_override: State<Option<bool>>,
}

#[tessera]
fn liquid_glass_preference_fixture(probe: TestProbe<Option<LiquidGlassPreferenceControls>>) {
    use super::super::theme::LiquidGlassPreference;

    let tint_amount = remember(|| None::<f32>);
    let reduce_override = remember(|| None::<bool>);
    probe.set(Some(LiquidGlassPreferenceControls {
        tint_amount,
        reduce_override,
    }));
    let preference = LiquidGlassPreference::default()
        .with_tint_amount_override(tint_amount.get())
        .with_reduce_transparency(reduce_override.get());
    cupertino_theme()
        .theme(CupertinoTheme {
            appearance: Appearance::Light,
        })
        .liquid_glass(preference)
        .child(|| {
            glass_group().gap(Dp(6.0)).child(|| {
                glass().child(|| {
                    spacer().modifier(Modifier::new().size(Dp(44.0), Dp(28.0)));
                });
                glass().child(|| {
                    spacer().modifier(Modifier::new().size(Dp(44.0), Dp(28.0)));
                });
            });
        });
}

#[test]
fn liquid_glass_preference_and_system_reduce_transparency_repaint_without_remeasuring() {
    use tessera_ui::SystemThemeController;

    super::TEST_GLASS_COMMANDS.with(|commands| commands.borrow_mut().clear());
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(240, 120)
        .with_render_graph()
        .content(|| liquid_glass_preference_fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().expect("preference controls");
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        1
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 1);

    let baseline_blur = super::TEST_GLASS_COMMANDS.with(|commands| {
        commands
            .borrow()
            .last()
            .expect("baseline glass command")
            .material
            .blur_radius
    });

    controls.tint_amount.set(Some(0.0));
    ui.frame();
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        0
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Place), 0);
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 1);
    let clear_blur = super::TEST_GLASS_COMMANDS.with(|commands| {
        commands
            .borrow()
            .last()
            .expect("clear glass command")
            .material
            .blur_radius
    });
    assert!(clear_blur < baseline_blur);

    controls.tint_amount.set(Some(1.0));
    ui.frame();
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        0
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Place), 0);
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 1);
    let tinted_blur = super::TEST_GLASS_COMMANDS.with(|commands| {
        commands
            .borrow()
            .last()
            .expect("tinted glass command")
            .material
            .blur_radius
    });
    assert!(tinted_blur > baseline_blur);

    ui.run(|| SystemThemeController::current().set_reduce_transparency(true));
    ui.frame();
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        0
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Place), 0);
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 1);
    let reduced_refraction = super::TEST_GLASS_COMMANDS.with(|commands| {
        commands
            .borrow()
            .last()
            .expect("reduced glass command")
            .material
            .refraction_opacity
    });
    assert_eq!(reduced_refraction, 0.0);

    controls.reduce_override.set(Some(false));
    ui.frame();
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        0
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Place), 0);
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 1);
    let override_blur = super::TEST_GLASS_COMMANDS.with(|commands| {
        commands
            .borrow()
            .last()
            .expect("override glass command")
            .material
            .blur_radius
    });
    assert_eq!(override_blur, tinted_blur);
}

#[test]
fn liquid_glass_preference_follows_system_tint_and_repaints_without_remeasuring() {
    use tessera_ui::SystemThemeController;

    super::TEST_GLASS_COMMANDS.with(|commands| commands.borrow_mut().clear());
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(240, 120)
        .with_render_graph()
        .content(|| liquid_glass_preference_fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().expect("preference controls");
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        1
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 1);

    let baseline_blur = super::TEST_GLASS_COMMANDS.with(|commands| {
        commands
            .borrow()
            .last()
            .expect("baseline glass command")
            .material
            .blur_radius
    });

    ui.run(|| SystemThemeController::current().set_liquid_glass_tint(Some(0.85)));
    ui.frame();
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        0
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Place), 0);
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 1);
    let system_blur = super::TEST_GLASS_COMMANDS.with(|commands| {
        commands
            .borrow()
            .last()
            .expect("system tint glass command")
            .material
            .blur_radius
    });
    assert!(
        system_blur > baseline_blur,
        "expected system tint 0.85 blur ({system_blur}) > baseline ({baseline_blur})"
    );

    // Explicit override supersedes the OS tint value without re-measuring.
    controls.tint_amount.set(Some(0.0));
    ui.frame();
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        0
    );
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Place), 0);
    assert_eq!(ui.work().executed::<GlassGroupLayout>(WorkPhase::Paint), 1);
    let override_blur = super::TEST_GLASS_COMMANDS.with(|commands| {
        commands
            .borrow()
            .last()
            .expect("explicit override glass command")
            .material
            .blur_radius
    });
    assert!(
        override_blur < baseline_blur,
        "expected explicit clear override blur ({override_blur}) < baseline ({baseline_blur})"
    );

    // OS updates while overridden do not change the resolved material.
    ui.run(|| SystemThemeController::current().set_liquid_glass_tint(Some(1.0)));
    ui.frame();
    assert_eq!(
        ui.work().executed::<GlassGroupLayout>(WorkPhase::Measure),
        0
    );
    let still_override_blur = super::TEST_GLASS_COMMANDS.with(|commands| {
        commands
            .borrow()
            .last()
            .expect("still overridden glass command")
            .material
            .blur_radius
    });
    assert_eq!(still_override_blur, override_blur);
}
