use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{Dp, Modifier, tessera, testing::UiTest};

use crate::{column::column, spacer::spacer};

use super::{GridItem, grid};

#[tessera]
fn tile(index: usize) {
    spacer().modifier(
        Modifier::new()
            .size(Dp(40.0), Dp(30.0))
            .semantics(SemanticsArgs {
                test_tag: Some(format!("tile-{index}")),
                ..Default::default()
            }),
    );
}

#[tessera]
fn fixture(columns: Vec<GridItem>, width: f64) {
    column().children(move || {
        grid(columns.clone())
            .modifier(Modifier::new().width(Dp(width)).semantics(SemanticsArgs {
                test_tag: Some("grid".into()),
                ..Default::default()
            }))
            .content(|| {
                for index in 0..5 {
                    tile(index);
                }
            });
    });
}

fn positions(columns: Vec<GridItem>, width: f64) -> Vec<(i32, i32)> {
    let mut ui = UiTest::new()
        .viewport(400, 400)
        .content(move || fixture(columns.clone(), width));
    let frame = ui.frame();
    (0..5)
        .map(|index| {
            let bounds = frame.node(&format!("tile-{index}")).bounds();
            (bounds.x.0, bounds.y.0)
        })
        .collect()
}

#[test]
fn adaptive_items_fit_as_many_columns_as_the_width_allows() {
    let placed = positions(vec![GridItem::Adaptive { min: Dp(90.0) }], 304.0);
    assert_eq!(&placed[..4], [(28, 0), (132, 0), (236, 0), (28, 38)]);
}

#[test]
fn fixed_columns_keep_their_width_and_flexible_columns_share_the_rest() {
    let placed = positions(vec![GridItem::Fixed(Dp(50.0)), GridItem::flexible()], 208.0);
    assert_eq!(&placed[..2], [(5, 0), (113, 0)]);
    assert_eq!(placed[2], (5, 38));
}

#[test]
fn empty_columns_return_zero_size_without_panicking() {
    let mut ui = UiTest::new().viewport(300, 200).content(|| {
        column().children(|| {
            grid(vec![])
                .modifier(Modifier::new().semantics(SemanticsArgs {
                    test_tag: Some("empty-grid".into()),
                    ..Default::default()
                }))
                .content(|| {
                    tile(0);
                    tile(1);
                });
        });
    });
    let bounds = ui.frame().node("empty-grid").bounds();
    assert_eq!((bounds.width.0, bounds.height.0), (0, 0));
}

#[test]
fn mixed_fixed_and_adaptive_columns_subtract_fixed_tracks_before_expanding() {
    let placed = positions(
        vec![
            GridItem::Fixed(Dp(60.0)),
            GridItem::Adaptive { min: Dp(80.0) },
        ],
        252.0,
    );
    assert_eq!(
        placed,
        [(10, 0), (92, 0), (188, 0), (10, 38), (92, 38)],
        "60dp fixed track leaves 184dp for two 88dp adaptive columns"
    );

    let capped = positions(
        vec![
            GridItem::Fixed(Dp(50.0)),
            GridItem::Flexible {
                min: Dp(30.0),
                max: Dp(60.0),
            },
            GridItem::Adaptive { min: Dp(70.0) },
        ],
        286.0,
    );
    assert_eq!(
        capped,
        [(5, 0), (68, 0), (144, 0), (228, 0), (5, 38)],
        "capped flexible track releases remaining width to expand two 76dp adaptive tracks"
    );
}
