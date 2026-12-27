use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Color, Dp, MOUSE_POINTER_ID, Modifier, PressKeyEventType, PxPosition, tessera, testing::UiTest,
};

use crate::spacer::spacer;

use super::{
    super::theme::{Appearance, CupertinoTheme, cupertino_theme},
    h_split_view, v_split_view,
};

#[tessera]
fn filler(tag: String) {
    spacer().modifier(Modifier::new().fill_max_size().semantics(SemanticsArgs {
        test_tag: Some(tag),
        ..Default::default()
    }));
}

#[tessera]
fn fixture() {
    h_split_view()
        .leading_width(Dp(100.0))
        .leading(|| filler("leading".into()))
        .trailing(|| filler("trailing".into()));
}

#[test]
fn dragging_the_divider_resizes_the_panes_within_their_minimum_widths() {
    let mut ui = UiTest::new().viewport(400, 200).content(fixture);
    let frame = ui.frame();
    assert_eq!(frame.node("leading").bounds().width.0, 100);
    assert_eq!(frame.node("trailing").bounds().x.0, 101);
    assert_eq!(frame.node("trailing").bounds().width.0, 299);
    let divider = PxPosition::from_f32_xy(100.5, 100.0);
    ui.pointer_press(MOUSE_POINTER_ID, divider, PressKeyEventType::Left);
    ui.frame();
    ui.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(150.5, 100.0));
    ui.frame();
    ui.pointer_release(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(150.5, 100.0),
        PressKeyEventType::Left,
    );
    let frame = ui.frames(2);
    assert_eq!(frame.node("leading").bounds().width.0, 150);
    ui.pointer_press(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(150.5, 100.0),
        PressKeyEventType::Left,
    );
    ui.frame();
    ui.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(5.0, 100.0));
    ui.frame();
    ui.pointer_release(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(5.0, 100.0),
        PressKeyEventType::Left,
    );
    let frame = ui.frames(2);
    assert_eq!(
        frame.node("leading").bounds().width.0,
        60,
        "panes keep their minimum width"
    );
}

#[tessera]
fn clamped_fixture() {
    cupertino_theme()
        .theme(CupertinoTheme {
            appearance: Appearance::Dark,
        })
        .child(|| {
            h_split_view()
                .leading_width(Dp(120.0))
                .min_leading(Dp(80.0))
                .max_leading(Dp(180.0))
                .leading(|| filler("leading".into()))
                .trailing(|| {
                    v_split_view()
                        .top_height(Dp(100.0))
                        .min_top(Dp(50.0))
                        .max_top(Dp(140.0))
                        .top(|| filler("top".into()))
                        .bottom(|| filler("bottom".into()));
                });
        });
}

#[test]
fn horizontal_and_vertical_splits_clamp_to_custom_min_and_max_extents() {
    let dark_separator = CupertinoTheme {
        appearance: Appearance::Dark,
    }
    .separator_color();
    assert!(
        dark_separator.r > 0.05 && dark_separator.a > 0.4,
        "dark separator must remain visible on dark surfaces: {dark_separator:?}"
    );
    assert_ne!(dark_separator, Color::BLACK);

    let mut ui = UiTest::new().viewport(400, 240).content(clamped_fixture);
    let frame = ui.frame();
    assert_eq!(frame.node("leading").bounds().width.0, 120);
    assert_eq!(frame.node("top").bounds().height.0, 100);

    ui.pointer_press(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(120.5, 120.0),
        PressKeyEventType::Left,
    );
    ui.frame();
    ui.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(320.0, 120.0));
    ui.frame();
    ui.pointer_release(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(320.0, 120.0),
        PressKeyEventType::Left,
    );
    let frame = ui.frames(2);
    assert_eq!(frame.node("leading").bounds().width.0, 180);

    ui.pointer_press(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(260.0, 100.5),
        PressKeyEventType::Left,
    );
    ui.frame();
    ui.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(260.0, 210.0));
    ui.frame();
    ui.pointer_release(
        MOUSE_POINTER_ID,
        PxPosition::from_f32_xy(260.0, 210.0),
        PressKeyEventType::Left,
    );
    let frame = ui.frames(2);
    assert_eq!(frame.node("top").bounds().height.0, 140);
}
