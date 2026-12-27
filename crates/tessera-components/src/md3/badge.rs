//! Material Design badge primitives.
//!
//! ## Usage
//!
//! Highlight counts or status markers on top of icons and other UI elements.

use tessera_ui::{
    AxisConstraint, Color, ComputedData, Constraint, Dp, LayoutResult, MeasurementError, Modifier,
    Px, PxPosition, PxSize, RenderSlot, State, launch, layout::MeasureScope, provide_context,
    remember, tessera, time::Instant, use_context,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment, MainAxisAlignment},
    animation::{
        Motion, animate_to,
        color_motion::ColorMotion,
        material_motion::{Scalar, Spec},
        run_frames,
    },
    boxed::boxed,
    md3::theme::{ContentColor, MaterialTheme, content_color_for},
    pipelines::shape::command::ShapeCommand,
    row::row,
    shape_def::{ResolvedShape, Shape},
};

fn badge_pixels(value: Dp) -> Px {
    Px::from_f32(value.to_pixels_f32().round())
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct BadgedBoxLayout;

impl tessera_ui::LayoutPolicy for BadgedBoxLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        debug_assert_eq!(
            children.len(),
            2,
            "badged_box expects exactly two children: anchor and badge",
        );

        let parent_constraint = *input.parent_constraint().as_ref();
        let badge_constraint = Constraint::new(
            parent_constraint.width.without_min(),
            parent_constraint.height.without_min(),
        );

        let anchor = children[0];
        let badge = children[1];

        let badge_data = badge.measure(input, &badge_constraint)?;
        let anchor_size = anchor.measure(input, &parent_constraint)?;

        result.place_child(anchor, PxPosition::new(Px(0), Px(0)));

        let badge_size_px = badge_pixels(BadgeDefaults::SIZE);
        let has_content = badge_data.width > badge_size_px;

        let horizontal_offset = badge_pixels(if has_content {
            BadgeDefaults::WITH_CONTENT_HORIZONTAL_OFFSET
        } else {
            BadgeDefaults::OFFSET
        });

        let vertical_offset = badge_pixels(if has_content {
            BadgeDefaults::WITH_CONTENT_VERTICAL_OFFSET
        } else {
            BadgeDefaults::OFFSET
        });

        let badge_x = anchor_size.width - horizontal_offset;
        let badge_y = -badge_data.height + vertical_offset;

        result.place_child(badge, PxPosition::new(badge_x, badge_y));

        Ok(result.with_size(ComputedData {
            width: anchor_size.width,
            height: anchor_size.height,
        }))
    }
}

#[derive(Clone, Copy, PartialEq)]
struct BadgeLayout {
    container_color: Color,
}

impl tessera_ui::LayoutPolicy for BadgeLayout {
    fn measure_eq(&self, _other: &Self) -> bool {
        true
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other)
    }

    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let size_px = badge_pixels(BadgeDefaults::SIZE);
        let intrinsic = Constraint::new(
            AxisConstraint::new(size_px, None),
            AxisConstraint::new(size_px, None),
        );
        let effective = Constraint::new(
            intrinsic.width.intersect(input.parent_constraint().width()),
            intrinsic
                .height
                .intersect(input.parent_constraint().height()),
        );

        let width = effective.width.clamp(size_px);
        let height = effective.height.clamp(size_px);

        Ok(LayoutResult::new(ComputedData { width, height }))
    }
}

impl tessera_ui::DrawModifierNode for BadgeLayout {
    fn draw(
        &self,
        ctx: &mut tessera_ui::DrawModifierContext<'_, '_>,
        content: &mut dyn tessera_ui::DrawModifierContent,
    ) {
        draw_badge(ctx, content, self.container_color);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct BadgeColorsMotion([ColorMotion; 2]);

impl BadgeColorsMotion {
    fn new(colors: [Color; 2]) -> Self {
        Self(colors.map(ColorMotion::new))
    }

    fn is_animating(self) -> bool {
        self.0.iter().any(ColorMotion::is_animating)
    }

    fn value(self) -> [Color; 2] {
        self.0.map(|motion| motion.value())
    }
}

impl Motion for BadgeColorsMotion {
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

#[derive(Clone, Copy, PartialEq)]
struct BadgeWithContentLayout {
    container_color: Color,
    padding_px: Px,
    width_target: State<Option<f64>>,
    width_motion: State<Option<Scalar>>,
}

impl tessera_ui::LayoutPolicy for BadgeWithContentLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self.padding_px == other.padding_px
            && self.width_target == other.width_target
            && self.width_motion == other.width_motion
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other)
    }

    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        debug_assert_eq!(
            children.len(),
            1,
            "badge_with_content expects a single row child",
        );

        let min_size_px = badge_pixels(BadgeDefaults::LARGE_SIZE);
        let intrinsic = Constraint::new(
            AxisConstraint::new(min_size_px, None),
            AxisConstraint::new(min_size_px, None),
        );
        let effective = Constraint::new(
            intrinsic.width.intersect(input.parent_constraint().width()),
            intrinsic
                .height
                .intersect(input.parent_constraint().height()),
        );

        let max_width = effective
            .width
            .resolve_max()
            .map(|v| (v - self.padding_px * 2).max(Px(0)));
        let max_height = effective.height.resolve_max();

        let child_constraint = Constraint::new(
            AxisConstraint::new(Px::ZERO, max_width),
            AxisConstraint::new(Px::ZERO, max_height),
        );

        let row = children[0];
        let row_data = row.measure(input, &child_constraint)?;

        let measured_width = (row_data.width + self.padding_px * 2).max(min_size_px);
        let target_f64 = f64::from(measured_width.to_f32());
        if self.width_target.with(|value| *value) != Some(target_f64) {
            self.width_target.set(Some(target_f64));
        }
        let animated_width = self.width_motion.with(|motion| match motion {
            Some(scalar) => Px::new(scalar.value.max(0.0).round() as i32),
            None => measured_width,
        });
        let measured_height = row_data.height.max(min_size_px);

        let width = effective.width.clamp(animated_width);
        let height = effective.height.clamp(measured_height);

        let x = (width - row_data.width) / 2;
        let y = (height - row_data.height) / 2;
        result.place_child(row, PxPosition::new(x, y));

        Ok(result.with_size(ComputedData { width, height }))
    }
}

impl tessera_ui::DrawModifierNode for BadgeWithContentLayout {
    fn draw(
        &self,
        ctx: &mut tessera_ui::DrawModifierContext<'_, '_>,
        content: &mut dyn tessera_ui::DrawModifierContent,
    ) {
        draw_badge(ctx, content, self.container_color);
    }
}

fn draw_badge(
    ctx: &mut tessera_ui::DrawModifierContext<'_, '_>,
    content: &mut dyn tessera_ui::DrawModifierContent,
    color: Color,
) {
    let input = &mut *ctx.render_input;
    let mut metadata = input.metadata_mut();
    let size = metadata
        .computed_data()
        .expect("badge must have computed size before record");

    let ResolvedShape::Rounded {
        corner_radii,
        corner_g2,
    } = BadgeDefaults::SHAPE.resolve_for_size(PxSize::new(size.width, size.height))
    else {
        unreachable!("badge shape must resolve to a rounded rectangle");
    };

    metadata
        .fragment_mut()
        .push_draw_command(ShapeCommand::Rect {
            color,
            corner_radii,
            corner_g2,
        });
    content.draw(input);
}

/// Default values for [`badge`], [`badge_with_content`], and [`badged_box`].
pub struct BadgeDefaults;

impl BadgeDefaults {
    /// Default badge size when it has no content.
    pub const SIZE: Dp = Dp(6.0);
    /// Default badge size when it has content.
    pub const LARGE_SIZE: Dp = Dp(16.0);

    /// Default badge shape.
    pub const SHAPE: Shape = Shape::CAPSULE;

    /// Horizontal padding for badges with content.
    pub const WITH_CONTENT_HORIZONTAL_PADDING: Dp = Dp(4.0);

    /// Horizontal offset for badges with content relative to the anchor.
    pub const WITH_CONTENT_HORIZONTAL_OFFSET: Dp = Dp(12.0);
    /// Vertical offset for badges with content relative to the anchor.
    pub const WITH_CONTENT_VERTICAL_OFFSET: Dp = Dp(14.0);

    /// Offset for badges without content relative to the anchor.
    pub const OFFSET: Dp = Dp(6.0);

    /// Default light-theme container color for a badge.
    pub fn container_color() -> Color {
        MaterialTheme::default().color_scheme.error
    }
}

/// # badged_box
///
/// Positions a badge relative to an anchor element.
///
/// ## Usage
///
/// Display counts or status indicators on top of icons in navigation or
/// toolbars.
///
/// ## Parameters
///
/// - `badge` — badge slot rendered on top of content.
/// - `content` — anchor content slot.
/// - `modifier` — layout, drawing, and accessibility configuration.
///
/// ## Examples
///
/// ```rust
/// use tessera_components::{
///     boxed::boxed,
///     md3::{badge::{badged_box, badge_with_content}, text::text},
/// };
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn inbox_icon() {
///     badged_box()
///         .content(|| boxed().children(|| text("Inbox")))
///         .badge(|| badge_with_content().content(|| text("3")));
/// }
/// ```
#[tessera]
pub fn badged_box(
    badge: Option<RenderSlot>,
    content: Option<RenderSlot>,
    modifier: Option<Modifier>,
) {
    tessera_ui::layout::layout(BadgedBoxLayout)
        .modifier(modifier.unwrap_or_default())
        .child(move || {
            boxed()
                .alignment(Alignment::Center)
                .children_shared(content.unwrap_or_else(RenderSlot::empty));
            boxed().children_shared(badge.unwrap_or_else(RenderSlot::empty));
        });
}

/// # badge
///
/// Renders an icon-only badge.
///
/// ## Usage
///
/// Mark an icon as having new activity without showing a numeric count.
///
/// ## Parameters
///
/// - `container_color` — optional background color of the badge.
/// - `content_color` — optional preferred content color for descendants.
/// - `modifier` — layout, drawing, and accessibility configuration.
///
/// ## Examples
///
/// ```rust
/// use tessera_components::md3::badge::badge;
/// use tessera_ui::Color;
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
/// # material_theme()
/// #     .theme(|| MaterialTheme::default())
/// #     .child(|| {
/// badge().content_color(Color::WHITE);
/// #     });
/// # }
/// ```
#[tessera]
pub fn badge(
    container_color: Option<Color>,
    content_color: Option<Color>,
    modifier: Option<Modifier>,
) {
    let _ = content_color;
    let container_color = if let Some(color) = container_color {
        color
    } else {
        use_context::<MaterialTheme>()
            .expect("MaterialTheme must be provided")
            .get()
            .color_scheme
            .error
    };
    let policy = BadgeLayout { container_color };
    tessera_ui::layout::layout(policy)
        .modifier(modifier.unwrap_or_default())
        .draw(policy);
}

/// # badge_with_content
///
/// Renders a badge that contains short content, such as a number.
///
/// ## Usage
///
/// Display compact counts (for example, unread messages) on top of navigation
/// icons.
///
/// ## Parameters
///
/// - `container_color` — optional background color of the badge.
/// - `content_color` — optional preferred content color for descendants.
/// - `content` — optional content slot rendered inside the badge.
/// - `modifier` — layout, drawing, and accessibility configuration.
///
/// ## Examples
///
/// ```rust
/// use tessera_components::md3::{badge::badge_with_content, text::text};
/// use tessera_ui::Color;
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
/// # material_theme()
/// #     .theme(|| MaterialTheme::default())
/// #     .child(|| {
/// badge_with_content()
///     .content_color(Color::WHITE)
///     .content(|| text("3"));
/// #     });
/// # }
/// ```
#[tessera]
pub fn badge_with_content(
    container_color: Option<Color>,
    content_color: Option<Color>,
    content: Option<RenderSlot>,
    modifier: Option<Modifier>,
) {
    let content = content.unwrap_or_else(RenderSlot::empty);
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let scheme = theme.color_scheme;
    let typography = theme.typography;

    let target_container_color = container_color.unwrap_or(scheme.error);
    let target_content_color = if let Some(color) = content_color {
        color
    } else if let Some(color) = content_color_for(target_container_color, &scheme) {
        color
    } else {
        use_context::<ContentColor>()
            .map(|color| color.get().current)
            .unwrap_or(ContentColor::default().current)
    };
    let target_colors = [target_container_color, target_content_color];
    let colors_motion = remember(|| BadgeColorsMotion::new(target_colors));
    launch(target_colors, animate_to(colors_motion, target_colors));
    let [container_color, content_color] = colors_motion.with(|motion| motion.value());

    let width_target = remember(|| None::<f64>);
    let width_motion = remember(|| None::<Scalar>);
    if let Some(target_width) = width_target.get() {
        let needs_init = width_motion.with(Option::is_none);
        if needs_init {
            width_motion.set(Some(Scalar::new(target_width)));
        } else {
            launch(target_width.to_bits(), async move {
                if width_motion.with(|motion| {
                    motion.is_some_and(|scalar| {
                        scalar.value == target_width && !scalar.is_animating()
                    })
                }) {
                    return;
                }
                let mut target = Some(target_width);
                run_frames(width_motion, move |motion, now| {
                    let scalar = motion.get_or_insert_with(|| Scalar::new(target_width));
                    if let Some(target) = target.take() {
                        scalar.retarget(target, Spec::FastSpatial, now);
                    }
                    scalar.advance(now);
                    scalar.is_animating()
                })
                .await;
            });
        }
    }

    let padding_px = badge_pixels(BadgeDefaults::WITH_CONTENT_HORIZONTAL_PADDING);
    let policy = BadgeWithContentLayout {
        container_color,
        padding_px,
        width_target,
        width_motion,
    };
    tessera_ui::layout::layout(policy)
        .modifier(modifier.unwrap_or_default())
        .draw(policy)
        .child(move || {
            provide_context(
                ContentColor {
                    current: content_color,
                },
                || {
                    provide_context(typography.label_small, move || {
                        row()
                            .main_axis_alignment(MainAxisAlignment::Center)
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children_shared(content);
                    });
                },
            );
        });
}

#[cfg(test)]
mod tests;
