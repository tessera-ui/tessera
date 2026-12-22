//! Scroll extents reconciled during responsive layout changes.
//!
//! ## Usage
//!
//! Keep an existing scroll position valid when content shrinks after resizing.

use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    CursorEventContent, Dp, GestureState, LayoutCoordinates, MOUSE_POINTER_ID, Modifier,
    PointerChange, Px, PxPosition, ScrollDeltaUnit, ScrollEventContent, ScrollEventSource, State,
    modifier::FocusModifierExt as _, remember, scaled_box, tessera, testing::UiTest,
};

use crate::{
    alignment::Alignment,
    boxed::boxed,
    column::column,
    md3::{modifier::ModifierExt as _, theme::material_theme},
    spacer::spacer,
};

use super::ScrollableController;

#[derive(Clone, Copy, Default)]
struct FixtureHandles {
    scroll: Option<State<ScrollableController>>,
}

#[tessera]
fn fixture(observed: tessera_ui::testing::TestProbe<FixtureHandles>) {
    let scroll = remember(ScrollableController::new);
    let width = remember(|| 1024_i32);
    observed.with_mut(|handles| handles.scroll = Some(scroll));
    material_theme().child(move || {
        boxed()
            .alignment(Alignment::TopStart)
            .modifier(Modifier::new().fill_max_size().on_layout_coordinates(
                move |coordinates: LayoutCoordinates| {
                    let next = coordinates.local_size.width.0;
                    if width.get() != next {
                        width.set(next);
                    }
                },
            ))
            .children(move || {
                let scale = (width.get() as f32 / 1024.0).min(1.0);
                column()
                    .modifier(
                        Modifier::new()
                            .fill_max_width()
                            .height(Dp(320.0))
                            .vertical_scroll(scroll),
                    )
                    .children(move || {
                        spacer().modifier(Modifier::new().height(Dp(48.0)));
                        spacer().modifier(Modifier::new().height(Dp(600.0)));
                        scaled_box(scale).child(|| {
                            spacer().modifier(
                                Modifier::new()
                                    .width(Dp(800.0))
                                    .height(Dp(300.0))
                                    .semantics(tessera_foundation::modifier::SemanticsArgs {
                                        test_tag: Some("scroll-native-scene".into()),
                                        merge_descendants: true,
                                        ..Default::default()
                                    }),
                            );
                        });
                    });
            });
    });
}

#[test]
fn wheel_bottom_is_clamped_during_resize_before_further_input() {
    crate::test_utils::run_isolated_test(
        "md3::scrollable::extent_tests::wheel_bottom_is_clamped_during_resize_before_further_input",
        || {
            let observed = tessera_ui::testing::TestProbe::default();
            let mut renderer = UiTest::new()
                .viewport(1024, 800)
                .content(|| fixture(observed.clone()));
            renderer.frames(12);
            let scroll = observed.get().scroll.expect("Scrollable controller");
            assert_eq!(scroll.with(|scroll| scroll.child_size().height), Px(948));
            assert_eq!(scroll.with(|scroll| scroll.visible_size().height), Px(320));
            renderer.inject_pointer(
                PointerChange::new(
                    renderer.frame_origin() + renderer.frame_time(),
                    MOUSE_POINTER_ID,
                    CursorEventContent::Scroll(ScrollEventContent {
                        delta_x: 0.0,
                        delta_y: -10_000.0,
                        unit: ScrollDeltaUnit::Pixel,
                        source: ScrollEventSource::Wheel,
                    }),
                    GestureState::default(),
                )
                .with_position(PxPosition::from_f32_xy(40.0, 100.0)),
            );
            renderer.frames(120);
            assert_eq!(
                scroll.with(|scroll| scroll.child_position().y),
                -628.0,
                "Real wheel input must establish a valid old bottom without a programmatic setter"
            );
            renderer.resize(640, 1600);
            renderer.frames(12);
            assert_eq!(scroll.with(|scroll| scroll.child_size().height), Px(836));
            assert_eq!(scene_coordinates(&renderer).local_to_window.scale(), 0.625);
            assert_eq!(
                scroll.with(|scroll| scroll.child_position().y),
                -516.0,
                "Resize must clamp the old valid offset before a later click or focus reveal"
            );
            assert_eq!(scroll.with(|scroll| scroll.target_position().y), -516.0);
            let scene = scene_coordinates(&renderer).window_bounds();
            assert_eq!(scene.y, 132.0);
            assert_eq!(scene.y + scene.height, 319.5);
            renderer.frames(12);
            assert_eq!(
                scroll.with(|scroll| scroll.child_position().y),
                -516.0,
                "The reconciled bottom must remain stable without input"
            );
        },
    );
}

fn scene_coordinates(renderer: &UiTest) -> LayoutCoordinates {
    renderer
        .inspect_components()
        .find_tag("scroll-native-scene")
        .expect("native scene")
        .layout_coordinates()
        .expect("native scene geometry")
}

#[tessera]
fn overlay_ime_insets_inner_page(use_overlay_virtual_viewport: bool, loose_height: bool) {
    let list_controller = remember(crate::md3::lazy_list::LazyListController::new);
    let viewport_controller = remember(ScrollableController::new);
    boxed()
        .modifier(
            Modifier::new()
                .fill_max_size()
                .window_insets_padding(tessera_ui::WindowInsets::Ime),
        )
        .alignment(Alignment::TopStart)
        .children(move || {
            let list_modifier = if loose_height {
                Modifier::new().fill_max_width()
            } else {
                Modifier::new().fill_max_size()
            };
            if use_overlay_virtual_viewport {
                // Directly exercise mobile `ScrollBarLayout::Overlay` with `apply_child_offset(false)`
                // and a child whose initial/shrunken height is smaller than the growing container.
                super::scrollable()
                    .modifier(list_modifier)
                    .vertical(true)
                    .horizontal(false)
                    .apply_child_offset(false)
                    .scrollbar_layout(super::ScrollBarLayout::Overlay)
                    .scrollbar_behavior(super::ScrollBarBehavior::AutoHide)
                    .controller(viewport_controller)
                    .child(move || {
                        let visible_h =
                            viewport_controller.with_untracked(|c| c.visible_size().height);
                        let reported_h = if visible_h > Px::ZERO {
                            visible_h
                        } else {
                            Px(640)
                        };
                        column()
                            .modifier(
                                Modifier::new()
                                    .fill_max_width()
                                    .height(Dp::from(reported_h)),
                            )
                            .children(|| {
                                spacer().modifier(
                                    Modifier::new().fill_max_width().height(Dp(48.0)).semantics(
                                        tessera_foundation::modifier::SemanticsArgs {
                                            test_tag: Some("overlay-top-header".into()),
                                            ..Default::default()
                                        },
                                    ),
                                );
                            });
                    });
            } else {
                crate::md3::lazy_list::lazy_column()
                    .modifier(list_modifier)
                    .controller(list_controller)
                    .viewport_controller(viewport_controller)
                    .estimated_item_size(Dp(84.0))
                    .content_padding(Dp(20.0))
                    .item_spacing(Dp(16.0))
                    .items(20, |idx| {
                        spacer().modifier(
                            Modifier::new().fill_max_width().height(Dp(72.0)).semantics(
                                tessera_foundation::modifier::SemanticsArgs {
                                    test_tag: Some(format!("ime-list-item-{idx}")),
                                    ..Default::default()
                                },
                            ),
                        );
                    });
            }
        });
}

#[tessera]
fn overlay_ime_insets_scaffold_shell(
    use_overlay_virtual_viewport: bool,
    loose_height: bool,
    rebuilds: tessera_ui::testing::TestProbe<usize>,
) {
    let ime_visible = tessera_ui::WindowInsets::Ime.get().bottom > Dp::ZERO;
    material_theme().child(move || {
        crate::md3::scaffold::scaffold()
            .bottom_bar(move || {
                if !ime_visible {
                    spacer().modifier(Modifier::new().fill_max_width().height(Dp(88.0)));
                } else {
                    spacer().modifier(Modifier::new().height(Dp::ZERO));
                }
            })
            .content(move || {
                let rebuilds = rebuilds.clone();
                crate::md3::surface::surface()
                    .modifier(Modifier::new().fill_max_size())
                    .child(move || {
                        rebuilds.with_mut(|n| *n += 1);
                        overlay_ime_insets_inner_page(use_overlay_virtual_viewport, loose_height);
                    });
            });
    });
}

#[test]
fn overlay_scrollable_and_lazy_column_stay_top_anchored_across_ime_open_and_back_dismiss() {
    for (use_overlay_virtual_viewport, loose_height) in
        [(true, false), (false, false), (false, true)]
    {
        let rebuilds = tessera_ui::testing::TestProbe::<usize>::default();
        let rp = rebuilds.clone();
        let mut session = UiTest::new().viewport(400, 800).content(move || {
            overlay_ime_insets_scaffold_shell(
                use_overlay_virtual_viewport,
                loose_height,
                rp.clone(),
            );
        });
        let tag = if use_overlay_virtual_viewport {
            "overlay-top-header"
        } else {
            "ime-list-item-0"
        };
        let expected_y = if use_overlay_virtual_viewport { 0 } else { 20 };

        // 1. Initial mount (IME = 0, bottom_bar = 88dp -> content container = 712px):
        // Top item must sit at exact top origin without any BottomEnd initial offset.
        let initial = session.frame();
        initial.node(tag).y(expected_y);

        // 2. First intermediate frame of Android IME slide-up (`ime = 12dp < bottom_bar 88dp`):
        // Hiding bottom_bar expands outer container to 788px (> 712px). Top item must not twitch downward!
        session.run(|| {
            tessera_ui::WindowInsetsController::current().set(
                tessera_ui::Insets::default(),
                tessera_ui::Insets::bottom(Dp(12.0)),
            );
        });
        let mid_open = session.frame();
        mid_open.node(tag).y(expected_y);

        // 3. Full IME open (`ime = 340dp` -> available height shrinks to 460px):
        session.run(|| {
            tessera_ui::WindowInsetsController::current().set(
                tessera_ui::Insets::default(),
                tessera_ui::Insets::bottom(Dp(340.0)),
            );
        });
        let ime_open = session.frames(2);
        ime_open.node(tag).y(expected_y);

        // 4. System Back dismisses IME (`ime = 0`, bottom_bar = 88dp returns -> container grows 460px -> 712px):
        // Must NEVER teleport downward, and lazy_column must re-expose bottom items up to 712px!
        session.run(|| {
            tessera_ui::WindowInsetsController::current()
                .set(tessera_ui::Insets::default(), tessera_ui::Insets::default());
        });
        let after_back = session.frames(2);
        after_back.node(tag).y(expected_y);
        if !use_overlay_virtual_viewport {
            // Item 7 sits at 20 + 7 * (72 + 16) = 636..708px, which was clipped while IME=340dp (460px)
            // and must immediately become visible again once IME closes back to 712px.
            after_back.node("ime-list-item-7").exists();
        }
    }
}
