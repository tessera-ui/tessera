use std::{ops::RangeInclusive, time::Duration};

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Color, Dp, Modifier, PlacementModifierNode, PxPosition, State,
    accesskit::{Action, Role},
    modifier::ModifierCapabilityExt as _,
    remember, scaled_box, tessera,
    testing::{TestProbe, UiTest, WorkPhase},
    use_context,
};

use crate::{alignment::Alignment, boxed::boxed, column::column, modifier::ModifierExt as _};

use super::{
    super::{
        button::button,
        text::text,
        theme::{
            Appearance, ContentColor, CupertinoIdiom, CupertinoTheme, TextStyle, cupertino_theme,
        },
    },
    GaugeStyle, gauge, sample_gradient,
};

#[derive(Clone, Copy)]
struct Controls {
    value: State<f64>,
    range: State<RangeInclusive<f64>>,
    style: State<GaugeStyle>,
    size: State<(Dp, Dp)>,
    shift: State<Dp>,
    dark: State<bool>,
}

#[derive(Clone, Copy, PartialEq)]
struct Offset(Dp);

impl PlacementModifierNode for Offset {
    fn transform_position(&self, position: PxPosition) -> PxPosition {
        let shift = self.0.to_pixels_f32();
        position + PxPosition::from_f32_xy(shift, shift)
    }
}

#[tessera]
fn fixture(probe: TestProbe<Option<Controls>>) {
    let value = remember(|| 0.25);
    let range = remember(|| 0.0..=1.0);
    let style = remember(|| GaugeStyle::LinearCapacity);
    let size = remember(|| (Dp(180.0), Dp(16.0)));
    let shift = remember(|| Dp::ZERO);
    let dark = remember(|| false);
    probe.set(Some(Controls {
        value,
        range,
        style,
        size,
        shift,
        dark,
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
                    Color::from_rgb(0.010022826, 0.010022826, 0.010022826)
                } else {
                    Color::from_rgb(0.8900054, 0.8900054, 0.8900054)
                }))
                .children(move || {
                    let (width, height) = size.get();
                    gauge(value.get())
                        .range(range.get())
                        .style(style.get())
                        .accessibility_label("Storage")
                        .accessibility_description("Used disk space")
                        .modifier(
                            Modifier::new()
                                .push_placement(Offset(shift.get()))
                                .size(width, height),
                        );
                });
        });
}

#[test]
fn caller_values_are_clamped_for_read_only_meter_semantics_without_edit_actions() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 100)
        .content(|| fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().expect("fixture state");
    let (id, node) = ui.accessibility_node("Storage");
    assert_eq!(node.role(), Role::Meter);
    assert_eq!(node.numeric_value(), Some(0.25));
    assert_eq!(node.description(), Some("Used disk space"));
    for action in [
        Action::Focus,
        Action::Click,
        Action::Increment,
        Action::Decrement,
        Action::SetValue,
    ] {
        assert!(!node.supports_action(action));
        assert!(!ui.accessibility_action(id, action));
    }
    ui.click_at(PxPosition::from_f32_xy(150.0, 10.0));
    assert_eq!(controls.value.get(), 0.25);
    controls.value.set(2.0);
    ui.frame();
    assert_eq!(
        ui.accessibility_node("Storage").1.numeric_value(),
        Some(1.0)
    );
    controls.range.set(20.0..=80.0);
    ui.frame();
    let (current, node) = ui.accessibility_node("Storage");
    assert_eq!(current, id);
    assert_eq!(
        (
            node.numeric_value(),
            node.min_numeric_value(),
            node.max_numeric_value()
        ),
        (Some(20.0), Some(20.0), Some(80.0))
    );
    for style in [
        GaugeStyle::AccessoryLinear,
        GaugeStyle::AccessoryLinearCapacity,
        GaugeStyle::AccessoryCircular,
        GaugeStyle::AccessoryCircularCapacity,
    ] {
        controls.style.set(style);
        ui.frame();
        assert_eq!(ui.accessibility_node("Storage").1.role(), Role::Meter);
    }
    let mut labelled = UiTest::new().content(|| {
        gauge(0.5).title("Battery");
    });
    labelled.frame();
    let (_, node) = labelled.accessibility_node("Battery");
    assert_eq!(
        (
            node.role(),
            node.numeric_value(),
            node.min_numeric_value(),
            node.max_numeric_value()
        ),
        (Role::Meter, Some(0.5), Some(0.0), Some(1.0))
    );
}

#[tessera]
fn input_fixture(probe: TestProbe<Option<State<u32>>>) {
    let clicks = remember(|| 0);
    probe.set(Some(clicks));
    boxed().alignment(Alignment::TopStart).children(move || {
        button("Continue")
            .accessibility_label("Continue action")
            .modifier(Modifier::new().size(Dp(180.0), Dp(24.0)))
            .on_click(move || clicks.set(clicks.get() + 1));
        gauge(0.5)
            .accessibility_label("Capacity")
            .modifier(Modifier::new().size(Dp(180.0), Dp(24.0)));
    });
}

#[test]
fn read_only_gauges_do_not_consume_pointer_input_above_an_action() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(240, 80)
        .content(|| input_fixture(probe.clone()));
    ui.frame();
    ui.click_at(PxPosition::from_f32_xy(60.0, 12.0));
    assert_eq!(probe.get().expect("fixture state").get(), 1);
}

#[tessera]
fn scaled_fixture(probe: TestProbe<Option<Controls>>) {
    scaled_box(1.25).child(move || fixture(probe.clone()));
}

fn check_scaled_geometry() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(600, 200)
        .scale_factor(1.5)
        .content(|| scaled_fixture(probe.clone()));
    ui.frame();
    let controls = probe.get().expect("fixture state");
    let bounds = ui
        .accessibility_node("Storage")
        .1
        .bounds()
        .expect("meter bounds");
    assert_eq!(
        (bounds.x1 - bounds.x0, bounds.y1 - bounds.y0),
        (337.5, 30.0)
    );
    controls.size.set((Dp::ZERO, Dp::ZERO));
    ui.frame();
    controls.size.set((Dp(180.0), Dp(16.0)));
    ui.frame();
    let bounds = ui
        .accessibility_node("Storage")
        .1
        .bounds()
        .expect("meter bounds");
    assert_eq!(
        (bounds.x1 - bounds.x0, bounds.y1 - bounds.y0),
        (337.5, 30.0)
    );
    controls.value.set(0.9);
    controls.dark.set(true);
    ui.frame();
    assert_eq!(ui.work().phase(WorkPhase::Measure).count(), 0);
    let mut natural = UiTest::new()
        .viewport(600, 200)
        .scale_factor(1.5)
        .content(|| {
            boxed().alignment(Alignment::TopStart).children(|| {
                gauge(0.25);
            });
        });
    let bounds = natural.frame().node("capacity_bar").bounds();
    assert_eq!(
        (bounds.width.0, bounds.height.0),
        (600, 24),
        "the bar spans the available width at 16pt tall"
    );
}

#[test]
fn fractional_density_ancestor_scaling_and_collapsed_layout_preserve_local_geometry() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::gauge::tests::fractional_density_ancestor_scaling_and_collapsed_layout_preserve_local_geometry",
        check_scaled_geometry,
    );
}

fn check_capacity_pixels() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(440, 100)
        .scale_factor(2.0)
        .rendered(crate::TesseraComponents)
        .content(|| fixture(probe.clone()));
    ui.frames(2);
    let controls = probe.get().expect("fixture state");
    let green = ui.pixel(30, 15);
    assert_eq!(&green[..3], &[52, 199, 89]);
    assert!(ui.pixel(300, 15)[0].abs_diff(225) <= 1);
    assert!(
        ui.pixel(30, 0)[1].abs_diff(173) <= 2,
        "the outline darkens the top row"
    );
    controls.range.set(0.0..=5.0);
    controls.value.set(0.6);
    ui.frame();
    assert_eq!(ui.pixel(43, 15), green);
    assert!(ui.pixel(44, 15)[0].abs_diff(225) <= 1);
    controls.range.set(0.0..=1.0);
    controls.value.set(0.0);
    ui.frame();
    let empty = ui.read_pixels();
    controls.value.set(0.001);
    ui.frame();
    assert_eq!(empty, ui.read_pixels());
    controls.value.set(0.25);
    controls.dark.set(true);
    ui.frame();
    assert_eq!(&ui.pixel(30, 15)[..3], &[48, 209, 88]);
    assert!(ui.pixel(300, 15)[0].abs_diff(48) <= 1);
    let dark = ui.read_pixels();
    controls.shift.set(Dp(0.25));
    ui.frame();
    assert!(ui.pixel(0, 15)[0].abs_diff(25) <= 1);
    assert!(ui.pixel(1, 15)[1].abs_diff(182) <= 2);
    controls.shift.set(Dp::ZERO);
    controls.size.set((Dp::ZERO, Dp::ZERO));
    ui.frame();
    assert!(ui.pixel(30, 15)[0].abs_diff(25) <= 1);
    controls.size.set((Dp(180.0), Dp(16.0)));
    ui.frame();
    assert_eq!(dark, ui.read_pixels());
    ui.advance(Duration::from_secs(1));
    assert_eq!(dark, ui.read_pixels());
    assert_eq!(ui.frame_clock_diagnostics().waiting_tasks, 0);
}

#[test]
#[ignore = "requires a native GPU adapter for capacity pixels"]
fn capacity_fill_outline_pixel_alignment_and_collapsed_recovery_update_retained_pixels() {
    crate::test_utils::run_isolated_test(
        "experiment::cupertino::gauge::tests::capacity_fill_outline_pixel_alignment_and_collapsed_recovery_update_retained_pixels",
        check_capacity_pixels,
    );
}

type StyleState = State<Option<(TextStyle, Color)>>;

#[tessera]
fn slot_probe(tag: String, label_text: String, out: StyleState) {
    let style = use_context::<TextStyle>()
        .map(|style| style.get())
        .unwrap_or_default();
    let color = use_context::<ContentColor>()
        .map(|color| color.get().0)
        .unwrap_or(Color::TRANSPARENT);
    out.set_if_changed(Some((style, color)));
    text(label_text).modifier(Modifier::new().semantics(SemanticsArgs {
        test_tag: Some(tag),
        ..Default::default()
    }));
}

#[tessera]
fn linear_capacity_slots_fixture(probe: TestProbe<Option<(StyleState, StyleState)>>) {
    let current_ctx = remember(|| None);
    let min_ctx = remember(|| None);
    probe.set(Some((current_ctx, min_ctx)));
    let theme = CupertinoTheme::default();
    cupertino_theme()
        .idiom(CupertinoIdiom::Touch)
        .child(move || {
            boxed().alignment(Alignment::TopStart).children(move || {
                gauge(0.34)
                    .style(GaugeStyle::LinearCapacity)
                    .gradient(vec![
                        theme.system_green(),
                        theme.system_yellow(),
                        theme.system_orange(),
                    ])
                    .label(|| {
                        text("120 Hz Frame Budget").modifier(Modifier::new().semantics(
                            SemanticsArgs {
                                test_tag: Some("header_label".into()),
                                ..Default::default()
                            },
                        ));
                    })
                    .current_value_label(move || {
                        slot_probe("header_value".into(), "34%".into(), current_ctx);
                    })
                    .minimum_value_label(move || {
                        slot_probe("footer_min".into(), "0 ms".into(), min_ctx);
                    })
                    .maximum_value_label(|| {
                        text("8.3 ms").modifier(Modifier::new().semantics(SemanticsArgs {
                            test_tag: Some("footer_max".into()),
                            ..Default::default()
                        }));
                    })
                    .accessibility_label("Frame Budget")
                    .modifier(Modifier::new().width(Dp(300.0)));
            });
        });
}

#[test]
fn linear_capacity_arranges_header_and_footer_slots_touch_capsule_and_gradient_stops() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(320, 140)
        .scale_factor(1.0)
        .content(|| linear_capacity_slots_fixture(probe.clone()));
    let frame = ui.frame();
    let theme = CupertinoTheme::default();
    let (current_ctx, min_ctx) = probe.get().expect("slot contexts");

    let header_label = frame.node("header_label").bounds();
    let header_value = frame.node("header_value").bounds();
    let bar = frame.node("capacity_bar").bounds();
    let footer_min = frame.node("footer_min").bounds();
    let footer_max = frame.node("footer_max").bounds();

    assert_eq!(bar.height.0, 16);
    assert!(
        bar.y.0 >= header_label.y.0 + header_label.height.0 + 6,
        "label sits above capacity bar: label={header_label:?}, bar={bar:?}"
    );
    assert!(
        bar.x.0 >= footer_min.x.0 + footer_min.width.0 + 8,
        "minimum label flanks left of bar: min={footer_min:?}, bar={bar:?}"
    );
    assert!(
        footer_max.x.0 >= bar.x.0 + bar.width.0 + 8,
        "maximum label flanks right of bar: bar={bar:?}, max={footer_max:?}"
    );
    assert!(
        header_value.y.0 >= bar.y.0 + bar.height.0 + 4,
        "current value sits centered below capacity bar: bar={bar:?}, value={header_value:?}"
    );

    let (_, current_color) = current_ctx.get().expect("current_value_label context");
    assert_eq!(current_color, theme.secondary_label_color());
    let (min_style, min_color) = min_ctx.get().expect("minimum_value_label context");
    assert_eq!(min_style.font_size, Dp(12.0));
    assert_eq!(min_color, theme.secondary_label_color());

    let stops = [
        theme.system_green(),
        theme.system_yellow(),
        theme.system_orange(),
    ];
    assert_eq!(sample_gradient(&stops, 0.0), theme.system_green());
    assert_eq!(sample_gradient(&stops, 0.5), theme.system_yellow());
    assert_eq!(sample_gradient(&stops, 1.0), theme.system_orange());
}

#[tessera]
fn accessory_gauges_fixture(probe: TestProbe<Option<StyleState>>) {
    let center_ctx = remember(|| None);
    probe.set(Some(center_ctx));
    let theme = CupertinoTheme::default();
    column().children(move || {
        gauge(0.62)
            .style(GaugeStyle::AccessoryCircularCapacity)
            .tint(theme.system_indigo())
            .current_value_label(move || {
                slot_probe(
                    "ring_value".into(),
                    "999.9% VRAMOVERFLOW".into(),
                    center_ctx,
                );
            })
            .accessibility_label("VRAM")
            .modifier(Modifier::new().semantics(SemanticsArgs {
                test_tag: Some("circular_capacity".into()),
                ..Default::default()
            }));
        gauge(0.34)
            .style(GaugeStyle::AccessoryCircular)
            .tint(theme.system_teal())
            .label(|| {
                text("GPU").modifier(Modifier::new().semantics(SemanticsArgs {
                    test_tag: Some("dial_bottom".into()),
                    ..Default::default()
                }));
            })
            .current_value_label(|| {
                text("34%").modifier(Modifier::new().semantics(SemanticsArgs {
                    test_tag: Some("dial_center".into()),
                    ..Default::default()
                }));
            })
            .accessibility_label("GPU Load")
            .modifier(Modifier::new().semantics(SemanticsArgs {
                test_tag: Some("circular_dial".into()),
                ..Default::default()
            }));
        gauge(0.86)
            .style(GaugeStyle::AccessoryLinearCapacity)
            .tint(theme.system_green())
            .label(|| {
                text("Nominal").modifier(Modifier::new().semantics(SemanticsArgs {
                    test_tag: Some("acc_linear_label".into()),
                    ..Default::default()
                }));
            })
            .current_value_label(|| {
                text("86%").modifier(Modifier::new().semantics(SemanticsArgs {
                    test_tag: Some("acc_linear_value".into()),
                    ..Default::default()
                }));
            })
            .accessibility_label("Thermal Headroom")
            .modifier(Modifier::new().width(Dp(200.0)));
    });
}

#[test]
fn circular_and_accessory_linear_gauges_size_to_cupertino_metrics_and_contain_center_labels() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(260, 220)
        .scale_factor(1.0)
        .content(|| accessory_gauges_fixture(probe.clone()));
    let frame = ui.frame();
    let center_ctx = probe.get().expect("ring value style");
    let (ring_style, _) = center_ctx.get().expect("captured style");
    assert_eq!(ring_style.font_size, Dp(16.0));
    assert_eq!(ring_style.font_weight, 600);

    let ring_bounds = frame.node("circular_capacity").bounds();
    assert_eq!((ring_bounds.width.0, ring_bounds.height.0), (58, 58));
    let center_container = frame.node("circular_capacity_center").bounds();
    assert!(
        center_container.width.0 <= 42 && center_container.height.0 <= 42,
        "center label box must stay inside the 47dp inner ring opening: {center_container:?}"
    );

    let dial_bounds = frame.node("circular_dial").bounds();
    assert_eq!((dial_bounds.width.0, dial_bounds.height.0), (58, 58));
    let dial_center = frame.node("dial_center").bounds();
    let dial_bottom = frame.node("dial_bottom").bounds();
    assert!(dial_bottom.y.0 > dial_center.y.0);

    let acc_label = frame.node("acc_linear_label").bounds();
    let acc_value = frame.node("acc_linear_value").bounds();
    let acc_bar = frame.node("accessory_capacity_bar").bounds();
    assert!(acc_value.x.0 > acc_label.x.0 + acc_label.width.0);
    assert_eq!((acc_bar.width.0, acc_bar.height.0), (200, 6));

    let mut touch_ui = UiTest::new()
        .viewport(260, 80)
        .scale_factor(1.0)
        .content(|| {
            cupertino_theme().idiom(CupertinoIdiom::Touch).child(|| {
                column().children(|| {
                    gauge(0.5)
                        .style(GaugeStyle::AccessoryLinearCapacity)
                        .modifier(Modifier::new().width(Dp(200.0)));
                });
            });
        });
    let touch_bar = touch_ui.frame().node("accessory_capacity_bar").bounds();
    assert_eq!((touch_bar.width.0, touch_bar.height.0), (200, 4));
}
