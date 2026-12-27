use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Color, Dp, Modifier, State,
    accesskit::Role,
    remember, tessera,
    testing::{TestProbe, UiTest},
    use_context,
};

use crate::{row::row, spacer::spacer};

use super::{
    super::{
        button::button,
        text::text,
        theme::{
            Appearance, ContentColor, CupertinoIdiom, CupertinoTheme, TextStyle, cupertino_theme,
        },
    },
    content_unavailable_view,
};

type IconContextState = State<Option<(TextStyle, Color)>>;

#[tessera]
fn icon_probe(out: IconContextState) {
    let style = use_context::<TextStyle>()
        .map(|style| style.get())
        .unwrap_or_default();
    let color = use_context::<ContentColor>()
        .map(|color| color.get().0)
        .unwrap_or(Color::TRANSPARENT);
    out.set_if_changed(Some((style, color)));
    text("◈").modifier(Modifier::new().semantics(SemanticsArgs {
        test_tag: Some("empty_icon".into()),
        ..Default::default()
    }));
}

#[tessera]
fn empty_state_fixture(probe: TestProbe<Option<(IconContextState, State<Appearance>)>>) {
    let icon_ctx = remember(|| None);
    let appearance = remember(|| Appearance::Light);
    probe.set(Some((icon_ctx, appearance)));
    cupertino_theme()
        .theme(CupertinoTheme {
            appearance: appearance.get(),
        })
        .idiom(CupertinoIdiom::Touch)
        .child(move || {
            content_unavailable_view("No Capture Diffs")
                .icon(move || {
                    icon_probe(icon_ctx);
                })
                .description(
                    "Capture a GPU frame trace or import a reference bundle to compare layout geometry, pixel diffs, and shader timing across appearances.",
                )
                .actions(|| {
                    row().children(|| {
                        button("Start Capture");
                        spacer().modifier(Modifier::new().width(Dp(12.0)));
                        button("Import Bundle");
                    });
                });
        });
}

#[test]
fn centers_icon_title_description_and_actions_with_cupertino_hierarchy_and_max_width() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(720, 420)
        .scale_factor(1.0)
        .content(|| empty_state_fixture(probe.clone()));
    let frame = ui.frame();
    let (icon_ctx, appearance) = probe.get().expect("empty state probe");

    let (icon_style, icon_color) = icon_ctx.get().expect("inherited icon context");
    assert_eq!(icon_style.font_size, Dp(42.0));
    assert_eq!(icon_style.line_height, Dp(48.0));
    assert_eq!(icon_style.font_weight, 400);
    assert_eq!(
        icon_color,
        CupertinoTheme {
            appearance: Appearance::Light,
        }
        .secondary_label_color()
    );

    let icon_bounds = frame.node("empty_icon").bounds();
    let actions_bounds = frame.node("unavailable_actions").bounds();
    let icon_center_x = icon_bounds.x.0 + icon_bounds.width.0 / 2;
    let actions_center_x = actions_bounds.x.0 + actions_bounds.width.0 / 2;
    assert!(
        (icon_center_x - 360).abs() <= 2,
        "icon must center horizontally in 720px viewport: {icon_bounds:?}"
    );
    assert!(
        (actions_center_x - 360).abs() <= 2,
        "actions must center horizontally in 720px viewport: {actions_bounds:?}"
    );
    assert!(actions_bounds.y.0 > icon_bounds.y.0 + icon_bounds.height.0 + 40);

    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, group_node) = snapshot
        .find("No Capture Diffs", Role::Group)
        .expect("empty state group");
    assert_eq!(
        group_node.description(),
        Some(
            "Capture a GPU frame trace or import a reference bundle to compare layout geometry, pixel diffs, and shader timing across appearances."
        )
    );
    let (_, desc_node) = ui.accessibility_node(
        "Capture a GPU frame trace or import a reference bundle to compare layout geometry, pixel diffs, and shader timing across appearances.",
    );
    let desc_bounds = desc_node.bounds().expect("description bounds");
    assert!(
        desc_bounds.width() <= 360.0,
        "description width must be constrained to 360dp: {desc_bounds:?}"
    );
    assert!(
        desc_bounds.height() > 24.0,
        "long description must wrap onto multiple lines within 360dp: {desc_bounds:?}"
    );
    let desc_center_x = (desc_bounds.x0 + desc_bounds.x1) * 0.5;
    assert!(
        (desc_center_x - 360.0).abs() <= 2.0,
        "wrapped description block must center horizontally: {desc_bounds:?}"
    );

    let (_, start_btn) = snapshot
        .find("Start Capture", Role::Button)
        .expect("start capture action");
    assert!(start_btn.bounds().is_some());

    appearance.set(Appearance::Dark);
    ui.frame();
    let (_, dark_icon_color) = icon_ctx.get().expect("dark icon context");
    assert_eq!(
        dark_icon_color,
        CupertinoTheme {
            appearance: Appearance::Dark,
        }
        .secondary_label_color()
    );
}
