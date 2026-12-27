use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Dp, Modifier, PxPosition,
    accesskit::{Action, Role},
    tessera,
    testing::UiTest,
    winit::keyboard::NamedKey,
};

use crate::{column::column, row::row, spacer::spacer};

use super::{super::text::text, OutlineItem, disclosure_group, outline_group};

#[tessera]
fn fixture() {
    column().children(|| {
        disclosure_group("Advanced").content(|| {
            spacer().modifier(
                Modifier::new()
                    .size(Dp(100.0), Dp(40.0))
                    .semantics(SemanticsArgs {
                        role: Some(Role::Button),
                        label: Some("Reset".into()),
                        ..Default::default()
                    }),
            );
        });
    });
}

fn content_height(ui: &UiTest) -> Option<f64> {
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (_, reset) = snapshot.find("Reset", Role::Button)?;
    let (id, _) = snapshot
        .nodes()
        .iter()
        .find(|(_, node)| node.role() == Role::Group && node.children().len() == 1)?;
    let group = snapshot.get(*id)?.bounds()?;
    reset.bounds()?;
    Some(group.y1 - group.y0)
}

#[test]
fn expanding_reveals_the_content_over_time_and_full_row_clicks_and_arrows_toggle_it() {
    let mut ui = UiTest::new().viewport(300, 200).content(fixture);
    ui.frame();
    assert!(
        content_height(&ui).is_none(),
        "collapsed content is not shown"
    );
    let (header_id, node) = ui.accessibility_node("Advanced");
    assert_eq!(node.role(), Role::Button);
    assert_eq!(node.is_expanded(), Some(false));
    let header_bounds = node.bounds().expect("header bounds");
    assert_eq!(header_bounds.x1 - header_bounds.x0, 300.0);

    assert!(ui.accessibility_action(header_id, Action::Expand));
    ui.frames(6);
    let partial = content_height(&ui).expect("revealing content");
    assert!(
        partial > 0.0 && partial < 44.0,
        "the content grows into view: {partial}"
    );
    ui.frames(20);
    assert_eq!(content_height(&ui), Some(44.0));
    assert_eq!(
        ui.accessibility_node("Advanced").1.is_expanded(),
        Some(true)
    );

    let label = ui.frame().node("text_node").bounds();
    ui.click_at(PxPosition::from_f32_xy(
        (label.x.0 + 4) as f32,
        (label.y.0 + 4) as f32,
    ));
    ui.frames(20);
    assert!(
        content_height(&ui).is_none(),
        "clicking the label collapses the group"
    );

    ui.click_at(PxPosition::from_f32_xy(280.0, (label.y.0 + 4) as f32));
    ui.frames(20);
    assert_eq!(
        content_height(&ui),
        Some(44.0),
        "clicking the trailing area of the full-width header expands the group"
    );

    ui.press_key(NamedKey::ArrowLeft);
    ui.frames(20);
    assert!(
        content_height(&ui).is_none(),
        "Left Arrow collapses a focused disclosure header"
    );

    ui.press_key(NamedKey::ArrowRight);
    ui.frames(20);
    assert_eq!(
        content_height(&ui),
        Some(44.0),
        "Right Arrow expands a focused disclosure header"
    );
}

#[tessera]
fn custom_outline_row(title: String, tag: String) {
    row().children(move || {
        text(title.clone()).modifier(Modifier::new().semantics(SemanticsArgs {
            test_tag: Some(tag.clone()),
            ..Default::default()
        }));
    });
}

#[test]
fn outline_children_appear_under_their_expanded_parent_and_branches_render_custom_rows() {
    let mut ui = UiTest::new().viewport(300, 300).content(|| {
        outline_group(vec![
            OutlineItem::new("Documents").with_children(vec![OutlineItem::new("Report.pdf")]),
            OutlineItem::new("Downloads"),
        ])
        .row(|item| {
            custom_outline_row(item.title.clone(), format!("custom-{}", item.title));
        });
    });
    let initial = ui.frame();
    assert!(
        initial.node("custom-Documents").bounds().width.0 > 0,
        "non-leaf branch node renders through the custom row slot"
    );
    assert!(initial.node("custom-Downloads").bounds().width.0 > 0);

    let shown = |ui: &UiTest, label: &str| {
        ui.inspect_accessibility()
            .expect("published semantics")
            .nodes()
            .iter()
            .any(|(_, node)| node.label() == Some(label) || node.value() == Some(label))
    };
    assert!(!shown(&ui, "Report.pdf"));
    let (documents, _) = ui.accessibility_node("Documents");
    assert!(ui.accessibility_action(documents, Action::Expand));
    let expanded = ui.frames(20);
    assert!(shown(&ui, "Report.pdf"));
    assert!(expanded.node("custom-Report.pdf").bounds().width.0 > 0);
}
