//! Floating toolbars for frequently used page actions.
//!
//! ## Usage
//!
//! Keep editing, formatting, and contextual actions close to the current task.

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    AxisConstraint, Color, ComputedData, Constraint, Dp, LayoutResult, MeasurementError, Modifier,
    PointerEventPass, Px, PxPosition, RenderSlot, accesskit::Role, launch, layout::MeasureScope,
    modifier::FocusModifierExt as _, remember, tessera, time::Instant, use_context,
};

use crate::{
    animation::{
        Motion, animate_to,
        color_motion::ColorMotion,
        material_motion::{Scalar, Spec},
    },
    md3::{surface::surface, theme::MaterialTheme},
    shape_def::Shape,
};

/// Direction in which toolbar actions are arranged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolbarOrientation {
    /// Arrange actions from left to right.
    #[default]
    Horizontal,
    /// Arrange actions from top to bottom.
    Vertical,
}

/// Color treatment for a floating toolbar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolbarColorStyle {
    /// Use the surface container color.
    #[default]
    Standard,
    /// Emphasize the toolbar with the primary container color.
    Vibrant,
}

#[derive(Clone, Copy, PartialEq)]
struct ToolbarExpandMotion {
    expanded: bool,
    expand: Scalar,
    alpha: Scalar,
}

impl ToolbarExpandMotion {
    fn new(expanded: bool) -> Self {
        let value = f64::from(expanded);
        Self {
            expanded,
            expand: Scalar::new(value),
            alpha: Scalar::new(value),
        }
    }

    fn is_animating(&self) -> bool {
        self.expand.is_animating() || self.alpha.is_animating()
    }

    fn expand_progress(&self) -> f32 {
        (self.expand.value as f32).max(0.0)
    }

    fn alpha(&self) -> f32 {
        self.alpha.value.clamp(0.0, 1.0) as f32
    }
}

impl Motion for ToolbarExpandMotion {
    type Target = bool;

    fn is_settled_at(&self, expanded: &bool) -> bool {
        let target = f64::from(*expanded);
        self.expanded == *expanded
            && !self.is_animating()
            && self.expand.value == target
            && self.alpha.value == target
    }

    fn retarget(&mut self, expanded: bool, now: Instant) {
        let target = f64::from(expanded);
        self.expanded = expanded;
        self.expand.retarget(target, Spec::Spatial, now);
        self.alpha.retarget(target, Spec::FastEffects, now);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.expand.advance(now);
        self.alpha.advance(now);
        self.is_animating()
    }
}

#[derive(Clone, Copy, PartialEq)]
struct ToolbarColorsMotion([ColorMotion; 2]);

impl ToolbarColorsMotion {
    fn new(colors: [Color; 2]) -> Self {
        Self(colors.map(ColorMotion::new))
    }

    fn is_animating(&self) -> bool {
        self.0.iter().any(ColorMotion::is_animating)
    }

    fn value(&self) -> [Color; 2] {
        self.0.map(|motion| motion.value())
    }
}

impl Motion for ToolbarColorsMotion {
    type Target = [Color; 2];

    fn is_settled_at(&self, colors: &[Color; 2]) -> bool {
        !self.is_animating() && self.value() == *colors
    }

    fn retarget(&mut self, colors: [Color; 2], now: Instant) {
        self.advance(now);
        for (motion, color) in self.0.iter_mut().zip(colors) {
            motion.retarget(color, Spec::FastEffects, now, false);
        }
    }

    fn advance(&mut self, now: Instant) -> bool {
        for motion in &mut self.0 {
            motion.advance(now);
        }
        self.is_animating()
    }
}

#[tessera]
fn toolbar_section(
    visible: bool,
    interactive: bool,
    alpha: f32,
    orientation: Option<ToolbarOrientation>,
    actions: Option<RenderSlot>,
) {
    let orientation = orientation.unwrap_or_default();
    let mut modifier = Modifier::new().alpha(alpha.clamp(0.0, 1.0));
    if !interactive {
        modifier = modifier
            .clear_and_set_semantics(SemanticsArgs {
                hidden: true,
                ..Default::default()
            })
            .pointer_input((), |mut scope| async move {
                loop {
                    let mut event = scope.await_pointer_event(PointerEventPass::Initial).await;
                    if event.is_cancelled() {
                        return;
                    }
                    for change in &mut event.changes {
                        change.consume();
                    }
                }
            });
    }
    tessera_ui::layout::layout(ToolbarSectionLayout { orientation })
        .modifier(modifier)
        .child(move || {
            if visible && let Some(actions) = actions {
                actions.render();
            }
        });
}

#[derive(Clone, Copy, PartialEq)]
struct ToolbarSectionLayout {
    orientation: ToolbarOrientation,
}

impl tessera_ui::LayoutPolicy for ToolbarSectionLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let children = input.children();
        if children.is_empty() {
            return Ok(LayoutResult::new(ComputedData::ZERO));
        }
        let horizontal = self.orientation == ToolbarOrientation::Horizontal;
        let parent = *input.parent_constraint().as_ref();
        let (main, cross) = if horizontal {
            (parent.width, parent.height)
        } else {
            (parent.height, parent.width)
        };
        let gap = Dp(4.0).to_px();
        let gaps = gap * children.len().saturating_sub(1) as i32;
        let mut total = Px::ZERO;
        let mut max_cross = Px::ZERO;
        let mut measured = Vec::with_capacity(children.len());
        for child in children {
            let main_constraint = AxisConstraint::new(
                Px::ZERO,
                main.resolve_max()
                    .map(|max| (max - gaps - total).max(Px::ZERO)),
            );
            let cross_constraint = AxisConstraint::new(Px::ZERO, cross.resolve_max());
            let constraint = if horizontal {
                Constraint::new(main_constraint, cross_constraint)
            } else {
                Constraint::new(cross_constraint, main_constraint)
            };
            let size = child.measure(input, &constraint)?;
            let (child_main, child_cross) = if horizontal {
                (size.width, size.height)
            } else {
                (size.height, size.width)
            };
            total += child_main;
            max_cross = max_cross.max(child_cross);
            measured.push((child, child_main, child_cross));
        }
        let main_size = main.clamp(total + gaps);
        let cross_size = cross.clamp(max_cross);
        let size = if horizontal {
            ComputedData {
                width: main_size,
                height: cross_size,
            }
        } else {
            ComputedData {
                width: cross_size,
                height: main_size,
            }
        };
        let mut result = LayoutResult::new(size);
        let mut cursor = Px::ZERO;
        for (child, child_main, child_cross) in measured {
            let cross_offset = (cross_size - child_cross) / 2;
            let position = if horizontal {
                PxPosition::new(cursor, cross_offset)
            } else {
                PxPosition::new(cross_offset, cursor)
            };
            result.place_child(child, position);
            cursor += child_main + gap;
        }
        Ok(result)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct FloatingToolbarLayout {
    orientation: ToolbarOrientation,
    expand_progress: f32,
    show_side_actions: bool,
}

impl tessera_ui::LayoutPolicy for FloatingToolbarLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let horizontal = self.orientation == ToolbarOrientation::Horizontal;
        let parent = *input.parent_constraint().as_ref();
        let (main, cross) = if horizontal {
            (parent.width, parent.height)
        } else {
            (parent.height, parent.width)
        };
        let children = input.children();
        let leading = children[0];
        let content = children[1];
        let trailing = children[2];
        let gap = Dp(4.0).to_px();
        let cross_constraint = AxisConstraint::new(Px::ZERO, cross.resolve_max());
        let make_constraint = |main_c: AxisConstraint| {
            if horizontal {
                Constraint::new(main_c, cross_constraint)
            } else {
                Constraint::new(cross_constraint, main_c)
            }
        };
        let to_axes = |size: ComputedData| {
            if horizontal {
                (size.width, size.height)
            } else {
                (size.height, size.width)
            }
        };
        let content_size = content.measure(
            input,
            &make_constraint(AxisConstraint::new(Px::ZERO, main.resolve_max())),
        )?;
        let (content_main, content_cross) = to_axes(content_size.size());
        let side_max = main
            .resolve_max()
            .map(|max| (max - content_main).max(Px::ZERO));
        let leading_size = leading.measure(
            input,
            &make_constraint(AxisConstraint::new(Px::ZERO, side_max)),
        )?;
        let (leading_main, leading_cross) = to_axes(leading_size.size());
        let leading_gap = if leading_main > Px::ZERO {
            gap
        } else {
            Px::ZERO
        };
        let trailing_max = side_max.map(|max| (max - leading_main - leading_gap).max(Px::ZERO));
        let trailing_size = trailing.measure(
            input,
            &make_constraint(AxisConstraint::new(Px::ZERO, trailing_max)),
        )?;
        let (trailing_main, trailing_cross) = to_axes(trailing_size.size());
        let trailing_gap = if trailing_main > Px::ZERO {
            gap
        } else {
            Px::ZERO
        };
        let collapsed_main = content_main;
        let expanded_main =
            leading_main + leading_gap + content_main + trailing_gap + trailing_main;
        let target_main = collapsed_main
            + Px(((expanded_main - collapsed_main).to_f32() * self.expand_progress).round() as i32);
        let main_size = main.clamp(target_main.max(Px::ZERO));
        let cross_size = cross.clamp(content_cross.max(leading_cross).max(trailing_cross));
        let size = if horizontal {
            ComputedData {
                width: main_size,
                height: cross_size,
            }
        } else {
            ComputedData {
                width: cross_size,
                height: main_size,
            }
        };
        let mut result = LayoutResult::new(size);
        let extra = main_size - collapsed_main;
        let expanded_extra = expanded_main - collapsed_main;
        let leading_share = if expanded_extra > Px::ZERO {
            ((leading_main + leading_gap).to_f32() / expanded_extra.to_f32()).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let content_cursor = Px((extra.to_f32() * leading_share).round() as i32);
        let place = |result: &mut LayoutResult, child, cursor: Px, child_cross: Px| {
            let cross_offset = (cross_size - child_cross) / 2;
            let position = if horizontal {
                PxPosition::new(cursor, cross_offset)
            } else {
                PxPosition::new(cross_offset, cursor)
            };
            result.place_child(child, position);
        };
        if self.show_side_actions && leading_main > Px::ZERO {
            place(
                &mut result,
                leading,
                content_cursor - leading_gap - leading_main,
                leading_cross,
            );
        }
        place(&mut result, content, content_cursor, content_cross);
        if self.show_side_actions && trailing_main > Px::ZERO {
            place(
                &mut result,
                trailing,
                content_cursor + content_main + trailing_gap,
                trailing_cross,
            );
        }
        Ok(result)
    }
}

/// # floating_toolbar
///
/// Group frequent actions in a rounded horizontal or vertical floating surface.
///
/// ## Usage
///
/// Show contextual editing actions while preserving room for page content.
///
/// ## Parameters
///
/// - `modifier` — placement and size constraints for the toolbar.
/// - `orientation` — horizontal by default, or vertical.
/// - `color_style` — standard surface or vibrant primary container colors.
/// - `container_color`, `content_color` — optional color overrides.
/// - `elevation` — shadow elevation, 6dp by default; override with zero when
///   the background provides enough visual separation.
/// - `expanded` — whether optional leading and trailing actions are visible.
/// - `leading`, `trailing` — additional actions shown while expanded.
/// - `content` — persistent actions, preferably with 48dp touch targets.
/// - `accessibility_label` — name announced for the toolbar group.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::{button::button, text::text, theme::material_theme, toolbar::floating_toolbar};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn editor_actions() {
///     let bold = remember(|| false);
///     material_theme().child(move || {
///         floating_toolbar().content(move || {
///             button().on_click(move || bold.set(!bold.get())).child(move || {
///                 text(if bold.get() { "Bold" } else { "Regular" });
///             });
///         });
///     });
/// }
/// ```
#[tessera]
pub fn floating_toolbar(
    modifier: Option<Modifier>,
    orientation: Option<ToolbarOrientation>,
    color_style: Option<ToolbarColorStyle>,
    container_color: Option<Color>,
    content_color: Option<Color>,
    elevation: Option<Dp>,
    expanded: Option<bool>,
    leading: Option<RenderSlot>,
    content: Option<RenderSlot>,
    trailing: Option<RenderSlot>,
    #[prop(into)] accessibility_label: Option<String>,
) {
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let vibrant = color_style.unwrap_or_default() == ToolbarColorStyle::Vibrant;
    let target_colors = [
        container_color.unwrap_or(if vibrant {
            scheme.primary_container
        } else {
            scheme.surface_container
        }),
        content_color.unwrap_or(if vibrant {
            scheme.on_primary_container
        } else {
            scheme.on_surface_variant
        }),
    ];
    let color_motion = remember(|| ToolbarColorsMotion::new(target_colors));
    launch(target_colors, animate_to(color_motion, target_colors));
    let [background, foreground] = color_motion.with(ToolbarColorsMotion::value);
    let orientation = orientation.unwrap_or_default();
    let expanded = expanded.unwrap_or(true);
    let expand_motion = remember(|| ToolbarExpandMotion::new(expanded));
    launch(expanded, animate_to(expand_motion, expanded));
    let expand_progress = expand_motion.with(ToolbarExpandMotion::expand_progress);
    let side_alpha = expand_motion.with(ToolbarExpandMotion::alpha);
    // Keep side actions mounted across the first frame after `expanded` flips
    // false so they remain visible throughout the collapse transition.
    let show_side_actions = expanded || expand_motion.with(|m| !m.is_settled_at(&expanded));
    surface()
        .modifier(modifier.unwrap_or_default().focus_group(None))
        .style(background.into())
        .content_color(foreground)
        .shape(Shape::CAPSULE)
        .elevation(elevation.unwrap_or(Dp(6.0)))
        .block_input(false)
        .accessibility_role(Role::Toolbar)
        .accessibility_label_optional(accessibility_label)
        .child(move || {
            let actions = RenderSlot::new(move || {
                toolbar_section(show_side_actions, expanded, side_alpha)
                    .orientation(orientation)
                    .actions_optional(leading);
                toolbar_section(true, true, 1.0)
                    .orientation(orientation)
                    .actions_optional(content);
                toolbar_section(show_side_actions, expanded, side_alpha)
                    .orientation(orientation)
                    .actions_optional(trailing);
            });
            let modifier = match orientation {
                ToolbarOrientation::Horizontal => Modifier::new().height(Dp(64.0)),
                ToolbarOrientation::Vertical => Modifier::new().width(Dp(64.0)),
            };
            tessera_ui::layout::layout(FloatingToolbarLayout {
                orientation,
                expand_progress,
                show_side_actions,
            })
            .modifier(modifier.padding_all(Dp(8.0)).clip_to_bounds())
            .child(actions);
        });
}

#[derive(Clone, Copy, PartialEq)]
struct DockedToolbarLayout;

impl tessera_ui::LayoutPolicy for DockedToolbarLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let padding = Dp(16.0).to_px();
        let height = input.parent_constraint().height().clamp(Dp(64.0).to_px());
        let children = input.children();
        let constraints = Constraint::new(
            AxisConstraint::new(
                Px::ZERO,
                input
                    .parent_constraint()
                    .width()
                    .resolve_max()
                    .map(|width| (width - padding * 2).max(Px::ZERO)),
            ),
            AxisConstraint::new(Px::ZERO, Some((height - Dp(16.0).to_px()).max(Px::ZERO))),
        );
        let mut measured = Vec::with_capacity(children.len());
        let mut total = Px::ZERO;
        for child in children {
            let size = child.measure(input, &constraints)?;
            total += size.width;
            measured.push((child, size));
        }
        let gaps = measured.len().saturating_sub(1) as i32;
        let min_gap = Dp(4.0).to_px();
        let max_gap = Dp(32.0).to_px();
        let width = input
            .parent_constraint()
            .width()
            .resolve_max()
            .unwrap_or(total + padding * 2 + min_gap * gaps);
        let width = input.parent_constraint().width().clamp(width);
        let gap = if gaps == 0 {
            Px::ZERO
        } else {
            ((width - padding * 2 - total) / gaps).clamp(min_gap, max_gap)
        };
        let mut cursor = ((width - total - gap * gaps) / 2).max(padding);
        let mut result = LayoutResult::new(ComputedData { width, height });
        for (child, size) in measured {
            result.place_child(child, PxPosition::new(cursor, (height - size.height) / 2));
            cursor += size.width + gap;
        }
        Ok(result)
    }
}

/// # docked_toolbar
///
/// Present frequent actions across a full-width surface at the edge of a page.
///
/// ## Usage
///
/// Keep page-level editing actions available at the bottom of a workspace.
///
/// ## Parameters
///
/// - `modifier` — placement and optional size constraints.
/// - `color_style` — standard surface or vibrant primary container colors.
/// - `container_color`, `content_color` — optional color overrides.
/// - `content` — action controls with 48dp touch targets, spaced between 4dp
///   and 32dp.
/// - `accessibility_label` — name announced for the toolbar group.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::{button::button, text::text, theme::material_theme, toolbar::docked_toolbar};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn editing_actions() {
///     let saved = remember(|| false);
///     material_theme().child(move || docked_toolbar().content(move || {
///         button().on_click(move || saved.set(true)).child(move || {
///             text(if saved.get() { "Saved" } else { "Save" });
///         });
///     }));
/// }
/// ```
#[tessera]
pub fn docked_toolbar(
    modifier: Option<Modifier>,
    color_style: Option<ToolbarColorStyle>,
    container_color: Option<Color>,
    content_color: Option<Color>,
    content: Option<RenderSlot>,
    #[prop(into)] accessibility_label: Option<String>,
) {
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let vibrant = color_style.unwrap_or_default() == ToolbarColorStyle::Vibrant;
    surface()
        .modifier(
            modifier
                .unwrap_or_default()
                .fill_max_width()
                .focus_group(None),
        )
        .style(
            container_color
                .unwrap_or(if vibrant {
                    scheme.primary_container
                } else {
                    scheme.surface_container
                })
                .into(),
        )
        .content_color(content_color.unwrap_or(if vibrant {
            scheme.on_primary_container
        } else {
            scheme.on_surface_variant
        }))
        .shape(Shape::RECTANGLE)
        .elevation(Dp(0.0))
        .block_input(false)
        .accessibility_role(Role::Toolbar)
        .accessibility_label_optional(accessibility_label)
        .child(move || {
            tessera_ui::layout::layout(DockedToolbarLayout)
                .child(content.unwrap_or_else(RenderSlot::empty));
        });
}

#[cfg(test)]
mod tests {

    use tessera_ui::{Modifier, State, remember, tessera, testing::UiTest};

    use crate::{md3::theme::material_theme, spacer::spacer};

    use super::*;

    #[tessera]
    fn fixture(
        orientation: ToolbarOrientation,
        expanded: bool,
        output: tessera_ui::testing::TestProbe<Option<State<bool>>>,
        content_output: tessera_ui::testing::TestProbe<Option<State<Dp>>>,
    ) {
        let expanded = remember(|| expanded);
        output.set(Some(expanded));
        let observe_content =
            tessera_ui::CallbackWith::new(move |size| content_output.set(Some(size)));
        material_theme().child(move || {
            crate::column::column().children(move || {
                crate::boxed::boxed()
                    .modifier(Modifier::new().semantics(
                        tessera_foundation::modifier::SemanticsArgs {
                            test_tag: Some("toolbar".into()),
                            ..Default::default()
                        },
                    ))
                    .children(move || {
                        floating_toolbar()
                            .orientation(orientation)
                            .expanded(expanded.get())
                            .leading(|| {
                                spacer().modifier(
                                    Modifier::new().size(Dp(48.0), Dp(48.0)).semantics(
                                        tessera_foundation::modifier::SemanticsArgs {
                                            test_tag: Some("leading-action".into()),
                                            ..Default::default()
                                        },
                                    ),
                                );
                            })
                            .content(move || {
                                let size = remember(|| Dp(48.0));
                                observe_content.call(size);
                                spacer().modifier(
                                    Modifier::new().size(size.get(), size.get()).semantics(
                                        tessera_foundation::modifier::SemanticsArgs {
                                            test_tag: Some("content-action".into()),
                                            ..Default::default()
                                        },
                                    ),
                                );
                            })
                            .trailing(|| {
                                spacer().modifier(
                                    Modifier::new().size(Dp(48.0), Dp(48.0)).semantics(
                                        tessera_foundation::modifier::SemanticsArgs {
                                            test_tag: Some("trailing-action".into()),
                                            ..Default::default()
                                        },
                                    ),
                                );
                            });
                    });
            });
        });
    }

    #[test]
    fn toolbar_measures_both_orientations_and_collapsed_actions() {
        for (orientation, expanded, width, height) in [
            (ToolbarOrientation::Horizontal, true, 168, 64),
            (ToolbarOrientation::Vertical, true, 64, 168),
            (ToolbarOrientation::Horizontal, false, 64, 64),
            (ToolbarOrientation::Vertical, false, 64, 64),
        ] {
            let output = tessera_ui::testing::TestProbe::default();
            let content_output = tessera_ui::testing::TestProbe::default();
            let content_probe = content_output.clone();
            let mut session = UiTest::new()
                .content(|| fixture(orientation, expanded, output.clone(), content_probe.clone()))
                .viewport(400, 400);
            let snapshot = session.frame();
            snapshot.node("toolbar").size(width, height);
            if expanded {
                for (tag, offset) in [
                    ("leading-action", 8),
                    ("content-action", 60),
                    ("trailing-action", 112),
                ] {
                    let (x, y) = match orientation {
                        ToolbarOrientation::Horizontal => (offset, 8),
                        ToolbarOrientation::Vertical => (8, offset),
                    };
                    snapshot.node(tag).size(48, 48).position(x, y);
                }
                let toolbar = snapshot.node("toolbar").bounds();
                let trailing = snapshot.node("trailing-action").bounds();
                let end_padding = match orientation {
                    ToolbarOrientation::Horizontal => {
                        toolbar.x + toolbar.width - trailing.x - trailing.width
                    }
                    ToolbarOrientation::Vertical => {
                        toolbar.y + toolbar.height - trailing.y - trailing.height
                    }
                };
                assert_eq!(end_padding, Dp(8.0).to_px());
            } else {
                snapshot.node("content-action").rect(8, 8, 48, 48);
            }
        }
    }

    #[test]
    fn floating_toolbar_collapse_and_reexpand_preserve_live_content_state() {
        for orientation in [ToolbarOrientation::Horizontal, ToolbarOrientation::Vertical] {
            let horizontal = orientation == ToolbarOrientation::Horizontal;
            let main_of = |bounds: tessera_ui::PxRect| {
                if horizontal {
                    bounds.width.0
                } else {
                    bounds.height.0
                }
            };
            let output = tessera_ui::testing::TestProbe::default();
            let content_output = tessera_ui::testing::TestProbe::default();
            let content_probe = content_output.clone();
            let mut session = UiTest::new()
                .content(|| fixture(orientation, true, output.clone(), content_probe.clone()))
                .viewport(400, 400);
            let initial = session.frame();
            initial.node("toolbar").size(
                if horizontal { 168 } else { 64 },
                if horizontal { 64 } else { 168 },
            );
            output.get().expect("fixture state").set(false);
            let mid_collapse = session.frames(4);
            let mid_collapse_main = main_of(mid_collapse.node("toolbar").bounds());
            assert!(
                mid_collapse_main > 64 && mid_collapse_main < 168,
                "expected intermediate collapsing main size, got {mid_collapse_main}"
            );
            session.settle();
            session.node("toolbar").size(64, 64);
            session.node("content-action").rect(8, 8, 48, 48);

            content_output
                .get()
                .expect("persistent content state")
                .set(Dp(40.0));
            let updated = session.frames(1);
            updated.node("toolbar").size(
                if horizontal { 56 } else { 64 },
                if horizontal { 64 } else { 56 },
            );
            updated.node("content-action").size(40, 40).position(
                if horizontal { 8 } else { 12 },
                if horizontal { 12 } else { 8 },
            );

            output.get().expect("fixture state").set(true);
            let mid_expand = session.frames(4);
            let mid_expand_main = main_of(mid_expand.node("toolbar").bounds());
            assert!(
                mid_expand_main > 56 && mid_expand_main < 160,
                "expected intermediate expanding main size, got {mid_expand_main}"
            );
            session.settle();
            session.node("toolbar").size(
                if horizontal { 160 } else { 64 },
                if horizontal { 64 } else { 160 },
            );
            session.node("leading-action").rect(8, 8, 48, 48);
            session.node("content-action").size(40, 40).position(
                if horizontal { 60 } else { 12 },
                if horizontal { 12 } else { 60 },
            );
            session.node("trailing-action").size(48, 48).position(
                if horizontal { 104 } else { 8 },
                if horizontal { 8 } else { 104 },
            );
            assert_eq!(
                content_output
                    .get()
                    .expect("persistent content state")
                    .get(),
                Dp(40.0)
            );
        }
    }

    #[cfg(not(target_family = "wasm"))]
    #[tessera]
    fn elevation_fixture(output: tessera_ui::testing::TestProbe<Option<State<Option<Dp>>>>) {
        let elevation = remember(|| None::<Dp>);
        output.set(Some(elevation));
        material_theme().child(move || {
            surface()
                .modifier(Modifier::new().fill_max_size())
                .style(Color::WHITE.into())
                .shape(Shape::RECTANGLE)
                .child(move || {
                    crate::boxed::boxed()
                        .modifier(Modifier::new().fill_max_size())
                        .alignment(crate::alignment::Alignment::Center)
                        .children(move || {
                            floating_toolbar()
                                .container_color(Color::WHITE)
                                .elevation_optional(elevation.get())
                                .content(|| {
                                    spacer().modifier(Modifier::new().size(Dp(48.0), Dp(48.0)));
                                });
                        });
                });
        });
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn floating_toolbar_default_shadow_matches_6dp_and_zero_override_removes_it() {
        crate::test_utils::run_isolated_test(
            "md3::toolbar::tests::floating_toolbar_default_shadow_matches_6dp_and_zero_override_removes_it",
            check_default_shadow,
        );
    }

    #[cfg(not(target_family = "wasm"))]
    fn check_default_shadow() {
        use tessera_ui::testing::UiTest;

        let output = tessera_ui::testing::TestProbe::default();
        let mut renderer = UiTest::new()
            .viewport(160, 160)
            .rendered(crate::TesseraComponents)
            .content(|| elevation_fixture(output.clone()));
        renderer.frames(4);
        let default = renderer.read_pixels();
        let elevation = output.get().expect("fixture elevation state");
        elevation.set(Some(Dp(6.0)));
        renderer.frames(4);
        assert_eq!(
            default,
            renderer.read_pixels(),
            "the default must reach the same surface drawing as explicit 6dp"
        );

        elevation.set(Some(Dp::ZERO));
        renderer.frames(4);
        let flat = renderer.read_pixels();
        let shadow_pixels = |pixels: &[u8]| {
            let mut crop = Vec::new();
            for y in 112..128 {
                for x in 32..128 {
                    let offset = (y * 160 + x) * 4;
                    crop.extend_from_slice(&pixels[offset..offset + 4]);
                }
            }
            crop
        };
        let default_shadow = shadow_pixels(&default);
        let flat_shadow = shadow_pixels(&flat);
        assert!(
            flat_shadow
                .as_chunks::<4>()
                .0
                .iter()
                .all(|&pixel| pixel == [255; 4]),
            "zero elevation must leave only the white background below the toolbar"
        );
        assert_ne!(
            default_shadow, flat_shadow,
            "the default must draw a visible shadow outside the 64dp container"
        );

        elevation.set(None);
        renderer.frames(4);
        assert_eq!(default, renderer.read_pixels());
    }

    #[tessera]
    fn docked_fixture() {
        material_theme().child(|| {
            crate::column::column().children(|| {
                crate::boxed::boxed()
                    .modifier(Modifier::new().semantics(
                        tessera_foundation::modifier::SemanticsArgs {
                            test_tag: Some("docked".into()),
                            ..Default::default()
                        },
                    ))
                    .children(|| {
                        docked_toolbar().content(|| {
                            spacer().modifier(Modifier::new().size(Dp(48.0), Dp(48.0)).semantics(
                                tessera_foundation::modifier::SemanticsArgs {
                                    test_tag: Some("first-action".into()),
                                    ..Default::default()
                                },
                            ));
                            spacer().modifier(Modifier::new().size(Dp(48.0), Dp(48.0)).semantics(
                                tessera_foundation::modifier::SemanticsArgs {
                                    test_tag: Some("second-action".into()),
                                    ..Default::default()
                                },
                            ));
                        });
                    });
            });
        });
    }

    #[test]
    fn docked_toolbar_fills_the_available_width_at_64dp_height() {
        for (width, gap) in [(132, 4), (140, 12), (320, 32), (800, 32)] {
            let snapshot = UiTest::new()
                .content(docked_fixture)
                .viewport(width, 400)
                .frame();
            snapshot.node("docked").size(width as i32, 64);
            let first = snapshot.node("first-action").bounds();
            let second = snapshot.node("second-action").bounds();
            assert_eq!(second.x - first.x - first.width, Dp(gap as f64).to_px());
            assert_eq!(first.y, Dp(8.0).to_px());
        }
    }
}
