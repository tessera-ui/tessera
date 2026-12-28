//! Scaffold layout for persistent bars and app content.
//!
//! ## Usage
//!
//! Layer top/bottom bars, floating buttons, and snackbars above app content.
use tessera_foundation::modifier::{ModifierExt as _, Padding};
use tessera_ui::{
    Color, ComputedData, Constraint, Dp, LayoutCoordinates, LayoutResult, MeasurementError,
    Modifier, Px, PxPosition, RenderSlot, State, WindowInsets, launch_once,
    layout::{MeasureScope, Stack},
    modifier::FocusModifierExt as _,
    remember, tessera, use_context,
};

use crate::{
    alignment::Alignment,
    animation::{
        material_motion::{Scalar, Spec},
        run_frames,
    },
    md3::theme::MaterialTheme,
    modifier::ModifierExt as _,
};

const FAB_SNACKBAR_GAP: Dp = Dp(16.0);

fn is_bottom_aligned(alignment: Alignment) -> bool {
    matches!(
        alignment,
        Alignment::BottomStart | Alignment::BottomCenter | Alignment::BottomEnd
    )
}

fn center_axis(container: Px, child: Px) -> Px {
    (container - child) / 2
}

fn compute_overlay_offset(
    alignment: Alignment,
    container_w: Px,
    container_h: Px,
    child_w: Px,
    child_h: Px,
) -> (Px, Px) {
    match alignment {
        Alignment::TopStart => (Px::ZERO, Px::ZERO),
        Alignment::TopCenter => (center_axis(container_w, child_w), Px::ZERO),
        Alignment::TopEnd => (container_w - child_w, Px::ZERO),
        Alignment::CenterStart => (Px::ZERO, center_axis(container_h, child_h)),
        Alignment::Center => (
            center_axis(container_w, child_w),
            center_axis(container_h, child_h),
        ),
        Alignment::CenterEnd => (container_w - child_w, center_axis(container_h, child_h)),
        Alignment::BottomStart => (Px::ZERO, container_h - child_h),
        Alignment::BottomCenter => (center_axis(container_w, child_w), container_h - child_h),
        Alignment::BottomEnd => (container_w - child_w, container_h - child_h),
    }
}

#[derive(Clone, PartialEq)]
struct ScaffoldLayout {
    content_padding: Padding,
    fab_alignment: Alignment,
    fab_offset: [Dp; 2],
    snackbar_alignment: Alignment,
    snackbar_offset: [Dp; 2],
    has_content: bool,
    has_top_bar: bool,
    has_bottom_bar: bool,
    has_fab: bool,
    has_snackbar: bool,
    dodge_initialized: bool,
    dodge_offset: f32,
}

impl ScaffoldLayout {
    fn content_constraint(
        &self,
        parent_constraint: Constraint,
        top_bar_height: Px,
        bottom_bar_height: Px,
    ) -> Constraint {
        let left: Px = self.content_padding.left.into();
        let top: Px = self.content_padding.top.into();
        let right: Px = self.content_padding.right.into();
        let bottom: Px = self.content_padding.bottom.into();

        Constraint::new(
            parent_constraint.width - (left + right),
            parent_constraint.height - (top + bottom + top_bar_height + bottom_bar_height),
        )
    }
}

impl tessera_ui::LayoutPolicy for ScaffoldLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        let mut iter = children.into_iter();

        let content = self.has_content.then(|| {
            iter.next()
                .expect("scaffold content slot must exist when has_content is true")
        });
        let bottom_bar = self.has_bottom_bar.then(|| {
            iter.next()
                .expect("scaffold bottom bar slot must exist when has_bottom_bar is true")
        });
        let top_bar = self.has_top_bar.then(|| {
            iter.next()
                .expect("scaffold top bar slot must exist when has_top_bar is true")
        });
        let snackbar = self.has_snackbar.then(|| {
            iter.next()
                .expect("scaffold snackbar slot must exist when has_snackbar is true")
        });
        let fab = self.has_fab.then(|| {
            iter.next()
                .expect("scaffold fab slot must exist when has_fab is true")
        });

        let parent_constraint = *input.parent_constraint().as_ref();
        let unconstrained_children = input.parent_constraint().without_min();

        let top_bar_size = if let Some(child) = top_bar {
            child.measure(input, &unconstrained_children)?.size()
        } else {
            ComputedData {
                width: Px::ZERO,
                height: Px::ZERO,
            }
        };

        let bottom_bar_size = if let Some(child) = bottom_bar {
            child.measure(input, &unconstrained_children)?.size()
        } else {
            ComputedData {
                width: Px::ZERO,
                height: Px::ZERO,
            }
        };

        let content_size = if let Some(child) = content {
            let constraint = self.content_constraint(
                parent_constraint,
                top_bar_size.height,
                bottom_bar_size.height,
            );
            let size = child.measure(input, &constraint)?.size();
            let content_x: Px = self.content_padding.left.into();
            let content_y: Px = self.content_padding.top.into();
            result.place_child(
                child,
                PxPosition::new(content_x, content_y + top_bar_size.height),
            );
            Some(size)
        } else {
            None
        };

        let mut intrinsic_width = top_bar_size.width.max(bottom_bar_size.width);
        if let Some(size) = content_size {
            let left: Px = self.content_padding.left.into();
            let right: Px = self.content_padding.right.into();
            intrinsic_width = intrinsic_width.max(size.width + left + right);
        }

        let intrinsic_height = top_bar_size.height
            + bottom_bar_size.height
            + content_size
                .map(|size| {
                    let top: Px = self.content_padding.top.into();
                    let bottom: Px = self.content_padding.bottom.into();
                    size.height + top + bottom
                })
                .unwrap_or(Px::ZERO);

        let final_width = parent_constraint.width.clamp(intrinsic_width);
        let final_height = parent_constraint.height.clamp(intrinsic_height);

        if let Some(child) = top_bar {
            result.place_child(
                child,
                PxPosition::new(center_axis(final_width, top_bar_size.width), Px::ZERO),
            );
        }

        if let Some(child) = bottom_bar {
            result.place_child(
                child,
                PxPosition::new(
                    center_axis(final_width, bottom_bar_size.width),
                    final_height - bottom_bar_size.height,
                ),
            );
        }

        let bottom_reserved = bottom_bar_size.height;
        let mut snackbar_height = Px::ZERO;

        if let Some(child) = snackbar {
            let size = child.measure(input, &unconstrained_children)?.size();
            snackbar_height = size.height;
            let (x, mut y) = compute_overlay_offset(
                self.snackbar_alignment,
                final_width,
                final_height,
                size.width,
                size.height,
            );
            if is_bottom_aligned(self.snackbar_alignment) {
                y -= bottom_reserved;
            }
            let offset_x: Px = self.snackbar_offset[0].into();
            let offset_y: Px = self.snackbar_offset[1].into();
            result.place_child(child, PxPosition::new(x + offset_x, y + offset_y));
        }

        if let Some(child) = fab {
            let size = child.measure(input, &unconstrained_children)?.size();
            let (x, mut y) = compute_overlay_offset(
                self.fab_alignment,
                final_width,
                final_height,
                size.width,
                size.height,
            );
            if is_bottom_aligned(self.fab_alignment) {
                y -= bottom_reserved;
                let dodge = if self.dodge_initialized {
                    self.dodge_offset
                } else if is_bottom_aligned(self.snackbar_alignment) && snackbar_height > Px::ZERO {
                    snackbar_height.to_f32() + FAB_SNACKBAR_GAP.to_pixels_f32()
                } else {
                    0.0
                };
                y -= Px::new(dodge.max(0.0).round() as i32);
            }
            let offset_x: Px = self.fab_offset[0].into();
            let offset_y: Px = self.fab_offset[1].into();
            result.place_child(child, PxPosition::new(x + offset_x, y + offset_y));
        }

        Ok(result.with_size(ComputedData {
            width: final_width,
            height: final_height,
        }))
    }
}

/// # scaffold
///
/// Layout top/bottom bars with floating content for app screens with persistent
/// actions.
///
/// ## Usage
///
/// Use for screens with app bars, floating actions, and transient messages.
///
/// ## Parameters
///
/// - `modifier` — optional modifier chain applied to the scaffold container.
/// - `window_insets` — optional window insets applied to all slots after
///   subtracting insets consumed by ancestors. Use `WindowInsets::SafeDrawing`
///   for a window-sized scaffold.
/// - `container_color` — optional background color that extends under the
///   insets. With window insets and a theme, defaults to the theme's surface.
/// - `content_padding` — optional padding applied around the content area.
/// - `content` — optional main content slot.
/// - `top_bar` — optional top bar slot.
/// - `bottom_bar` — optional bottom bar slot.
/// - `floating_action_button` — optional floating action button slot.
/// - `floating_action_button_alignment` — optional floating action button
///   alignment.
/// - `floating_action_button_offset` — additional x/y offset applied to the
///   floating action button, defaulting to `0dp`.
/// - `snackbar_host` — optional snackbar host slot.
/// - `snackbar_alignment` — optional snackbar host alignment.
/// - `snackbar_offset` — additional x/y offset applied to the snackbar host,
///   defaulting to `0dp`.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::app_bar::top_app_bar;
/// use tessera_components::md3::scaffold::scaffold;
/// use tessera_components::md3::text::text;
/// use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn demo() {
///     material_theme()
///         .theme(|| MaterialTheme::default())
///         .child(|| {
///             scaffold()
///                 .top_bar(|| {
///                     top_app_bar().title("Inbox");
///                 })
///                 .content(|| {
///                     text("Hello scaffold");
///                 });
///         });
/// }
/// ```
#[tessera]
pub fn scaffold(
    modifier: Option<Modifier>,
    window_insets: Option<WindowInsets>,
    container_color: Option<Color>,
    content_padding: Option<Padding>,
    content: Option<RenderSlot>,
    top_bar: Option<RenderSlot>,
    bottom_bar: Option<RenderSlot>,
    floating_action_button: Option<RenderSlot>,
    floating_action_button_alignment: Option<Alignment>,
    floating_action_button_offset: Option<[Dp; 2]>,
    snackbar_host: Option<RenderSlot>,
    snackbar_alignment: Option<Alignment>,
    snackbar_offset: Option<[Dp; 2]>,
) {
    let mut modifier = modifier.unwrap_or_else(|| Modifier::new().fill_max_size());
    let container_color = if container_color.is_none() && window_insets.is_some() {
        use_context::<MaterialTheme>().map(|theme| theme.get().color_scheme.surface)
    } else {
        container_color
    };
    if let Some(color) = container_color {
        modifier = modifier.background(color);
    }
    if let Some(insets) = window_insets {
        modifier = modifier.window_insets_padding(insets);
    }
    let content_padding = content_padding.unwrap_or(Padding::all(Dp(0.0)));
    let fab_alignment = floating_action_button_alignment.unwrap_or(Alignment::BottomEnd);
    let floating_action_button_offset = floating_action_button_offset.unwrap_or([Dp(0.0), Dp(0.0)]);
    let snackbar_alignment = snackbar_alignment.unwrap_or(Alignment::BottomCenter);
    let snackbar_offset = snackbar_offset.unwrap_or([Dp(0.0), Dp(0.0)]);
    let has_fab = floating_action_button.is_some();
    let has_snackbar = snackbar_host.is_some();
    let dodge_active = has_fab
        && has_snackbar
        && is_bottom_aligned(fab_alignment)
        && is_bottom_aligned(snackbar_alignment);
    let observed_snackbar_height = remember(|| None::<f32>);
    let dodge_initialized = remember(|| !dodge_active);
    let dodge_motion = remember(|| Scalar::new(0.0));
    let last_target = remember(|| 0.0_f64);
    let target_opt = if dodge_active {
        observed_snackbar_height.get().map(|height| {
            if height > 0.0 {
                f64::from(height + FAB_SNACKBAR_GAP.to_pixels_f32())
            } else {
                0.0
            }
        })
    } else {
        Some(0.0)
    };
    if let Some(target) = target_opt {
        if !dodge_initialized.get() {
            dodge_initialized.set(true);
            last_target.set(target);
            dodge_motion.with_mut(|motion| motion.snap(target));
        } else if (last_target.get() - target).abs() > 0.5 {
            last_target.set(target);
            dodge_motion.with_mut(|motion| motion.request_retarget(target, Spec::Spatial));
        }
    }
    if dodge_motion.with(Scalar::is_animating) {
        launch_once(run_frames(dodge_motion, |motion, now| {
            motion.advance(now);
            motion.is_animating()
        }));
    }
    let dodge_is_initialized = dodge_initialized.get();
    let dodge_offset = dodge_motion.with(|motion| (motion.value as f32).max(0.0));

    tessera_ui::layout::layout(ScaffoldLayout {
        content_padding,
        fab_alignment,
        fab_offset: floating_action_button_offset,
        snackbar_alignment,
        snackbar_offset,
        has_content: content.is_some(),
        has_top_bar: top_bar.is_some(),
        has_bottom_bar: bottom_bar.is_some(),
        has_fab,
        has_snackbar,
        dodge_initialized: dodge_is_initialized,
        dodge_offset,
    })
    .modifier(modifier)
    .child(move || {
        if let Some(content) = content {
            content.render();
        }
        if let Some(bottom_bar) = bottom_bar {
            bottom_bar.render();
        }
        if let Some(top_bar) = top_bar {
            top_bar.render();
        }
        if let Some(snackbar_host) = snackbar_host {
            scaffold_snackbar_slot(observed_snackbar_height, snackbar_host);
        }
        if let Some(floating_action_button) = floating_action_button {
            floating_action_button.render();
        }
    });
}

#[tessera]
fn scaffold_snackbar_slot(observed_height: State<Option<f32>>, content: RenderSlot) {
    tessera_ui::layout::layout(Stack)
        .modifier(
            Modifier::new().on_layout_coordinates(move |coords: LayoutCoordinates| {
                observed_height.set_if_changed(Some(coords.local_size.height.to_f32()));
            }),
        )
        .child(content);
}

#[cfg(test)]
mod tests {
    use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
    use tessera_ui::{
        ComputedData, Dp, Insets, LayoutResult, MeasurementError, Modifier, NoopDrawModifier, Px,
        State, WindowInsets, layout::MeasureScope, remember, tessera, testing::TestProbe,
    };

    use crate::alignment::Alignment;

    use super::scaffold;

    #[derive(Clone, PartialEq)]
    struct FixedTestLayout {
        width: i32,
        height: i32,
    }

    impl tessera_ui::LayoutPolicy for FixedTestLayout {
        fn measure(&self, _input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
            Ok(LayoutResult::new(ComputedData {
                width: Px::new(self.width),
                height: Px::new(self.height),
            }))
        }
    }

    #[tessera]
    fn fixed_test_box(tag: Option<String>, width: Option<i32>, height: Option<i32>) {
        let tag = tag.unwrap_or_default();
        let width = width.unwrap_or_default();
        let height = height.unwrap_or_default();

        tessera_ui::layout::layout(FixedTestLayout { width, height })
            .draw(NoopDrawModifier)
            .modifier(Modifier::new().semantics(SemanticsArgs {
                test_tag: Some(tag),
                ..Default::default()
            }));
    }

    #[tessera]
    fn scaffold_layout_case(insets: Option<WindowInsets>) {
        scaffold()
            .modifier(Modifier::new().constrain(
                Some(tessera_ui::AxisConstraint::exact(Px::new(100))),
                Some(tessera_ui::AxisConstraint::exact(Px::new(80))),
            ))
            .window_insets_optional(insets)
            .top_bar(|| {
                fixed_test_box()
                    .tag("scaffold_top".to_string())
                    .width(100)
                    .height(10);
            })
            .bottom_bar(|| {
                fixed_test_box()
                    .tag("scaffold_bottom".to_string())
                    .width(100)
                    .height(12);
            })
            .content(|| {
                fixed_test_box()
                    .tag("scaffold_content".to_string())
                    .width(20)
                    .height(8);
            });
    }

    #[test]
    fn scaffold_positions_top_bottom_and_content_slots() {
        let layout = tessera_ui::testing::UiTest::new()
            .viewport(120, 100)
            .content(scaffold_layout_case)
            .frame();
        layout.node("scaffold_top").rect(0, 0, 100, 10);
        layout.node("scaffold_content").rect(0, 10, 20, 8);
        layout.node("scaffold_bottom").rect(0, 68, 100, 12);
    }

    #[test]
    fn scaffold_positions_bars_and_content_inside_window_insets() {
        let layout = tessera_ui::testing::UiTest::new()
            .viewport(120, 100)
            .content(|| {
                scaffold_layout_case().insets(WindowInsets::Fixed(Insets::new(
                    Dp::ZERO,
                    Dp(10.0),
                    Dp::ZERO,
                    Dp(7.0),
                )))
            })
            .frame();
        layout.node("scaffold_top").rect(0, 10, 100, 10);
        layout.node("scaffold_content").rect(0, 20, 20, 8);
        layout.node("scaffold_bottom").rect(0, 61, 100, 12);
    }

    #[tessera]
    fn scaffold_dodge_case(
        initial_height: i32,
        snackbar_alignment: Alignment,
        probe: TestProbe<Option<State<i32>>>,
    ) {
        let snackbar_height = remember(|| initial_height);
        probe.set(Some(snackbar_height));
        scaffold()
            .modifier(Modifier::new().constrain(
                Some(tessera_ui::AxisConstraint::exact(Px::new(300))),
                Some(tessera_ui::AxisConstraint::exact(Px::new(400))),
            ))
            .snackbar_alignment(snackbar_alignment)
            .snackbar_host(move || {
                let height = snackbar_height.get();
                if height > 0 {
                    fixed_test_box()
                        .tag("scaffold_snackbar".to_string())
                        .width(200)
                        .height(height);
                }
            })
            .floating_action_button(|| {
                fixed_test_box()
                    .tag("scaffold_fab".to_string())
                    .width(56)
                    .height(56);
            });
    }

    #[test]
    fn scaffold_snaps_initial_fab_dodge_and_animates_snackbar_transitions() {
        let probe = TestProbe::default();
        let mut initial = tessera_ui::testing::UiTest::new()
            .viewport(300, 400)
            .content(|| scaffold_dodge_case(72, Alignment::BottomCenter, probe.clone()));
        let frame0 = initial.frame();
        assert_eq!(
            frame0.node("scaffold_fab").bounds().y,
            Px(400 - 56 - 72 - 16)
        );

        let dynamic_probe = TestProbe::default();
        let mut dynamic = tessera_ui::testing::UiTest::new()
            .viewport(300, 400)
            .content(|| scaffold_dodge_case(0, Alignment::BottomCenter, dynamic_probe.clone()));
        let resting = dynamic.frame();
        assert_eq!(resting.node("scaffold_fab").bounds().y, Px(400 - 56));
        let snackbar_height = dynamic_probe.get().expect("snackbar height state");
        snackbar_height.set(72);
        dynamic.frames(6);
        let mid_y = dynamic
            .inspect_components()
            .tagged("scaffold_fab")
            .bounds()
            .expect("fab mid bounds")
            .y;
        assert!(mid_y < (400 - 56) as f32 && mid_y > (400 - 56 - 72 - 16) as f32);
        dynamic.frames(50);
        let dodged = dynamic.frame();
        assert_eq!(
            dodged.node("scaffold_fab").bounds().y,
            Px(400 - 56 - 72 - 16)
        );

        snackbar_height.set(0);
        dynamic.frames(50);
        let restored = dynamic.frame();
        assert_eq!(restored.node("scaffold_fab").bounds().y, Px(400 - 56));

        let top_probe = TestProbe::default();
        let top = tessera_ui::testing::UiTest::new()
            .viewport(300, 400)
            .content(|| scaffold_dodge_case(72, Alignment::TopCenter, top_probe.clone()))
            .frame();
        assert_eq!(top.node("scaffold_fab").bounds().y, Px(400 - 56));
    }
}
