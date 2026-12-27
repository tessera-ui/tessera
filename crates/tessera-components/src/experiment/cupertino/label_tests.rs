use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Color, Dp, Modifier, State,
    accesskit::Role,
    provide_context, remember, tessera,
    testing::{TestProbe, UiTest, WorkPhase},
    use_context,
};

use crate::{column::column, spacer::spacer};

use super::{super::theme::ContentColor, LabelStyle, label};

#[tessera]
fn icon() {
    spacer().modifier(
        Modifier::new()
            .size(Dp(16.0), Dp(16.0))
            .semantics(SemanticsArgs {
                test_tag: Some("icon".into()),
                ..Default::default()
            }),
    );
}

#[tessera]
fn fixture(style: LabelStyle) {
    column().children(move || {
        label("Favorites")
            .style(style)
            .icon(|| icon())
            .modifier(Modifier::new().semantics(SemanticsArgs {
                test_tag: Some("label".into()),
                ..Default::default()
            }));
    });
}

fn width(style: LabelStyle) -> (i32, bool) {
    let mut ui = UiTest::new()
        .viewport(300, 80)
        .content(move || fixture(style));
    let frame = ui.frame();
    let width = frame.node("label").bounds().width.0;
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let named = snapshot.find("Favorites", Role::Label).is_some();
    assert!(
        !ui.inspect_components()
            .nodes()
            .iter()
            .any(|node| node.name().ends_with("label")),
        "label attaches directly to row without an outer wrapper node"
    );
    (width, named)
}

#[test]
fn styles_choose_the_shown_parts_and_keep_the_title_as_the_accessible_name() {
    let (both, both_named) = width(LabelStyle::Automatic);
    let (icon_only, icon_named) = width(LabelStyle::IconOnly);
    let (title_only, title_named) = width(LabelStyle::TitleOnly);
    assert_eq!(icon_only, 16);
    assert_eq!(both, title_only + 16 + 6, "the icon leads the title by 6pt");
    assert!(both_named && icon_named && title_named);
}

#[tessera]
fn color_probe_icon(observed: TestProbe<Option<Color>>) {
    let inherited = use_context::<ContentColor>().map(|color| color.get().0);
    observed.set(inherited);
    spacer().modifier(Modifier::new().size(Dp(16.0), Dp(16.0)));
}

#[tessera]
fn content_color_fixture(
    state_probe: TestProbe<Option<State<ContentColor>>>,
    inherited_icon: TestProbe<Option<Color>>,
    explicit_icon: TestProbe<Option<Color>>,
) {
    let content_color = remember(|| ContentColor(Color::RED));
    state_probe.set(Some(content_color));
    provide_context(content_color.get(), move || {
        let inherited_icon = inherited_icon.clone();
        let explicit_icon = explicit_icon.clone();
        column().children(move || {
            let inherited_icon = inherited_icon.clone();
            let explicit_icon = explicit_icon.clone();
            label("Inherited")
                .icon(move || color_probe_icon(inherited_icon.clone()))
                .modifier(Modifier::new().semantics(SemanticsArgs {
                    test_tag: Some("inherited".into()),
                    ..Default::default()
                }));
            label("Explicit")
                .color(Color::BLUE)
                .icon(move || color_probe_icon(explicit_icon.clone()))
                .modifier(Modifier::new().semantics(SemanticsArgs {
                    test_tag: Some("explicit".into()),
                    ..Default::default()
                }));
        });
    });
}

#[test]
fn inherits_content_color_from_context_unless_explicitly_overridden() {
    let state_probe = TestProbe::default();
    let inherited_icon = TestProbe::default();
    let explicit_icon = TestProbe::default();
    let mut ui = UiTest::new().viewport(300, 120).content({
        let state_probe = state_probe.clone();
        let inherited_icon = inherited_icon.clone();
        let explicit_icon = explicit_icon.clone();
        move || {
            content_color_fixture(
                state_probe.clone(),
                inherited_icon.clone(),
                explicit_icon.clone(),
            );
        }
    });
    let before = ui.frame().node("inherited").bounds();
    assert_eq!(inherited_icon.get(), Some(Color::RED));
    assert_eq!(explicit_icon.get(), Some(Color::BLUE));

    state_probe
        .get()
        .expect("content color state")
        .set(ContentColor(Color::GREEN));
    let after = ui.frames(1).node("inherited").bounds();
    assert_eq!(after, before);
    assert_eq!(inherited_icon.get(), Some(Color::GREEN));
    assert_eq!(explicit_icon.get(), Some(Color::BLUE));
    assert_eq!(ui.work().phase(WorkPhase::Measure).count(), 0);
    assert_eq!(ui.work().count("text", WorkPhase::Build), 1);
}
