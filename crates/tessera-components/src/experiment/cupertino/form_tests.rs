use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Color, Dp, Modifier, State,
    accesskit::Role,
    remember, tessera,
    testing::{TestProbe, UiTest},
    use_context,
};

use crate::{column::column, spacer::spacer};

use super::{
    super::{
        content_unavailable_view::content_unavailable_view,
        text::text,
        theme::{ContentColor, CupertinoIdiom, CupertinoTheme, cupertino_theme},
    },
    FormStyle, form, form_section, labeled_content,
};

#[tessera]
fn control(tag: String) {
    spacer().modifier(
        Modifier::new()
            .size(Dp(60.0), Dp(20.0))
            .semantics(SemanticsArgs {
                test_tag: Some(tag),
                ..Default::default()
            }),
    );
}

#[tessera]
fn responsive_form_fixture(probe: TestProbe<Option<State<Dp>>>) {
    let width = remember(|| Dp(400.0));
    probe.set(Some(width));
    column().children(move || {
        form()
            .modifier(Modifier::new().width(width.get()))
            .content(|| {
                labeled_content("Name").content(|| control("short".into()));
                labeled_content("Default browser").content(|| control("long".into()));
            });
    });
}

#[test]
fn column_forms_align_their_controls_after_the_widest_label() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(480, 240)
        .content(|| responsive_form_fixture(probe.clone()));

    let frame = ui.frame();
    let width = probe.get().expect("fixture state");
    let short = frame.node("short").bounds();
    let long = frame.node("long").bounds();
    assert_eq!(short.x.0, long.x.0);
    assert!(
        short.x.0 > 40,
        "controls follow the label column in one frame"
    );

    width.set(Dp(240.0));
    let narrow = ui.frame();
    let short_narrow = narrow.node("short").bounds();
    let long_narrow = narrow.node("long").bounds();
    assert_eq!(short_narrow.x.0, 0);
    assert_eq!(long_narrow.x.0, 0);
    assert!(
        short_narrow.y.0 >= 16,
        "stacked control sits below its leading label"
    );
    assert!(long_narrow.y.0 > short_narrow.y.0 + short_narrow.height.0);

    width.set(Dp(400.0));
    let restored = ui.frame();
    assert_eq!(
        restored.node("short").bounds().x.0,
        restored.node("long").bounds().x.0
    );
    assert!(restored.node("short").bounds().x.0 > 40);
}

#[tessera]
fn color_probe_value(probe: TestProbe<Option<Color>>, value: String) {
    let inherited = use_context::<ContentColor>().map(|color| color.get().0);
    probe.set(inherited);
    text(value).modifier(Modifier::new().semantics(SemanticsArgs {
        test_tag: Some("value".into()),
        ..Default::default()
    }));
}

#[tessera]
fn touch_grouped_form_fixture(probe: TestProbe<Option<Color>>) {
    column().children(move || {
        let probe = probe.clone();
        cupertino_theme()
            .idiom(CupertinoIdiom::Touch)
            .child(move || {
                let probe = probe.clone();
                form()
                    .style(FormStyle::Automatic)
                    .modifier(Modifier::new().width(Dp(360.0)))
                    .content(move || {
                        let probe = probe.clone();
                        form_section()
                            .header("Display & Appearance")
                            .footer("Adjust external monitor refresh rate.")
                            .content(move || {
                                let probe = probe.clone();
                                labeled_content("Resolution").content(move || {
                                    color_probe_value(probe.clone(), "3840 × 2160 @ 120 Hz".into());
                                });
                                labeled_content("HDR").content(|| control("hdr".into()));
                            });
                    });
            });
    });
}

#[test]
fn touch_automatic_and_grouped_sections_apply_cupertino_insets_footers_and_secondary_value_color() {
    let color_probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 320)
        .content(|| touch_grouped_form_fixture(color_probe.clone()));

    let frame = ui.frame();
    assert_eq!(
        color_probe.get(),
        Some(CupertinoTheme::default().secondary_label_color())
    );
    let hdr = frame.node("hdr").bounds();
    assert_eq!(
        hdr.x.0 + hdr.width.0,
        360 - 20,
        "grouped section card insets trailing controls by 20dp"
    );
    let value = frame.node("value").bounds();
    assert!(
        hdr.y.0 - value.y.0 >= 44,
        "touch grouped rows preserve at least 44dp vertical cadence"
    );

    let snapshot = ui.inspect_accessibility().expect("published semantics");
    assert!(
        snapshot
            .find("Display & Appearance", Role::Heading)
            .is_some(),
        "section headers preserve natural case"
    );
    assert!(
        snapshot
            .find("Adjust external monitor refresh rate.", Role::Label)
            .is_some()
    );
}

#[test]
fn unavailable_content_publishes_its_title_and_description() {
    let mut ui = UiTest::new().viewport(400, 200).content(|| {
        content_unavailable_view("No Results").description("Try a new search.");
    });
    ui.frame();
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, node) = snapshot.find("No Results", Role::Group).expect("view");
    assert_eq!(node.description(), Some("Try a new search."));
}
