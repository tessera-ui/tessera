//! Fractional geometry and uniform coordinate transformations.
//!
//! ## Usage
//!
//! Map local control geometry into window coordinates without changing layout
//! units.

use crate::{Px, PxPosition, PxRect, PxSize};

/// A rectangle in fractional physical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FloatRect {
    /// Left edge.
    pub x: f32,
    /// Top edge.
    pub y: f32,
    /// Horizontal extent.
    pub width: f32,
    /// Vertical extent.
    pub height: f32,
}

impl FloatRect {
    /// An empty rectangle at the origin.
    pub const ZERO: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 0.0,
        height: 0.0,
    };

    /// Creates a rectangle from a fractional origin and integer layout size.
    pub fn from_position_size(position: PxPosition, size: PxSize) -> Self {
        Self {
            x: position.x,
            y: position.y,
            width: size.width.0 as f32,
            height: size.height.0 as f32,
        }
    }

    /// Returns the smallest integer rectangle containing this rectangle.
    #[inline]
    pub fn outward(self) -> PxRect {
        let x = floor_to_i32(self.x);
        let y = floor_to_i32(self.y);
        let right = ceil_to_i32(self.x + self.width);
        let bottom = ceil_to_i32(self.y + self.height);
        PxRect {
            x: Px(x),
            y: Px(y),
            width: Px(right.saturating_sub(x).max(0)),
            height: Px(bottom.saturating_sub(y).max(0)),
        }
    }

    /// Rounds an origin and layout extents to the nearest integer pixels.
    pub fn rounded(self) -> PxRect {
        PxRect {
            x: Px(self.x.round() as i32),
            y: Px(self.y.round() as i32),
            width: Px(self.width.round() as i32),
            height: Px(self.height.round() as i32),
        }
    }

    /// Returns whether a point is inside the rectangle, excluding its far
    /// edges.
    pub fn contains(self, point: PxPosition) -> bool {
        point.x >= self.x
            && point.y >= self.y
            && point.x < self.x + self.width
            && point.y < self.y + self.height
    }

    /// Returns the positive-area intersection of two rectangles.
    pub fn intersection(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = (self.x + self.width).min(other.x + other.width);
        let bottom = (self.y + self.height).min(other.y + other.height);
        (right > x && bottom > y).then_some(Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }
}

impl From<PxRect> for FloatRect {
    fn from(rect: PxRect) -> Self {
        Self {
            x: rect.x.0 as f32,
            y: rect.y.0 as f32,
            width: rect.width.0 as f32,
            height: rect.height.0 as f32,
        }
    }
}

/// A positive uniform scale followed by a translation in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalToWindow {
    scale: f32,
    translation: PxPosition,
}

impl Default for LocalToWindow {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl LocalToWindow {
    /// The identity coordinate transformation.
    pub const IDENTITY: Self = Self {
        scale: 1.0,
        translation: PxPosition::ZERO,
    };

    /// Creates a finite, invertible uniform coordinate transformation.
    pub fn new(scale: f32, translation: PxPosition) -> Option<Self> {
        (scale.is_finite()
            && scale > 0.0
            && scale.recip().is_finite()
            && translation.x.is_finite()
            && translation.y.is_finite())
        .then_some(Self { scale, translation })
    }

    /// Returns the uniform scale.
    pub const fn scale(self) -> f32 {
        self.scale
    }

    /// Returns the mapped local origin.
    pub const fn translation(self) -> PxPosition {
        self.translation
    }

    #[inline]
    pub(crate) fn translate_window(self, delta: PxPosition) -> Self {
        Self {
            scale: self.scale,
            translation: self.translation + delta,
        }
    }

    /// Maps a local point into window coordinates.
    #[inline]
    pub fn map_point(self, point: PxPosition) -> PxPosition {
        if self.scale == 1.0 {
            self.translation + point
        } else {
            self.translation + self.map_vector(point)
        }
    }

    /// Maps a local displacement into window coordinates.
    #[inline]
    pub fn map_vector(self, vector: PxPosition) -> PxPosition {
        if self.scale == 1.0 {
            vector
        } else {
            PxPosition::from_f32_xy(vector.x * self.scale, vector.y * self.scale)
        }
    }

    /// Maps a window point into local coordinates.
    pub fn inverse_point(self, point: PxPosition) -> PxPosition {
        self.inverse_vector(point - self.translation)
    }

    /// Maps a window displacement into local coordinates.
    pub fn inverse_vector(self, vector: PxPosition) -> PxPosition {
        PxPosition::from_f32_xy(vector.x / self.scale, vector.y / self.scale)
    }

    /// Composes a child transformation followed by this transformation.
    pub fn compose(self, child: Self) -> Option<Self> {
        Self::new(self.scale * child.scale, self.map_point(child.translation))
    }

    /// Moves the local origin without changing the scale.
    pub fn with_local_origin(self, origin: PxPosition) -> Self {
        Self {
            scale: self.scale,
            translation: self.map_point(origin),
        }
    }

    /// Maps an integer layout size into fractional window extents.
    pub fn map_size(self, size: PxSize) -> [f32; 2] {
        [
            size.width.0 as f32 * self.scale,
            size.height.0 as f32 * self.scale,
        ]
    }

    /// Maps a local rectangle into window coordinates.
    #[inline]
    pub fn map_rect(self, rect: FloatRect) -> FloatRect {
        if self.scale == 1.0 {
            FloatRect {
                x: self.translation.x + rect.x,
                y: self.translation.y + rect.y,
                width: rect.width,
                height: rect.height,
            }
        } else {
            let origin = self.map_point(PxPosition::from_f32_xy(rect.x, rect.y));
            FloatRect {
                x: origin.x,
                y: origin.y,
                width: rect.width * self.scale,
                height: rect.height * self.scale,
            }
        }
    }

    /// Maps a window rectangle into local coordinates.
    pub fn inverse_rect(self, rect: FloatRect) -> FloatRect {
        let origin = self.inverse_point(PxPosition::from_f32_xy(rect.x, rect.y));
        FloatRect {
            x: origin.x,
            y: origin.y,
            width: rect.width / self.scale,
            height: rect.height / self.scale,
        }
    }
}

/// Local layout dimensions and their exact placement in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LayoutCoordinates {
    /// Unscaled physical layout dimensions.
    pub local_size: PxSize,
    /// Coordinate transformation for this layout node.
    pub local_to_window: LocalToWindow,
}

impl LayoutCoordinates {
    /// Returns the exact bounds of this layout node in the window.
    pub fn window_bounds(self) -> FloatRect {
        self.local_to_window.map_rect(FloatRect::from_position_size(
            PxPosition::ZERO,
            self.local_size,
        ))
    }
}

#[derive(Clone, Copy, PartialEq)]
struct ScaleChildren(f32);

impl crate::BuildModifierNode for ScaleChildren {
    fn apply(&self, runtime: &mut crate::runtime::TesseraRuntime) {
        runtime.set_current_children_scale(self.0);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct ScaleLayout(f32);

impl crate::LayoutPolicy for ScaleLayout {
    fn measure(
        &self,
        scope: &mut crate::layout::MeasureScope<'_>,
    ) -> Result<crate::LayoutResult, crate::MeasurementError> {
        let children = scope.children();
        if children.is_empty() {
            return Ok(crate::LayoutResult::new(crate::ComputedData {
                width: scope.parent_constraint().width().min,
                height: scope.parent_constraint().height().min,
            }));
        }
        if children.len() != 1 {
            return Err(crate::MeasurementError::MeasureFnFailed(
                "A scale boundary requires exactly one layout child".to_owned(),
            ));
        }
        let parent = *scope.parent_constraint().as_ref();
        let inverse_axis = |axis: crate::AxisConstraint| {
            let max = axis
                .max
                .map(|value| Px((value.0 as f32 / self.0).floor() as i32));
            let min = Px((axis.min.0 as f32 / self.0).ceil() as i32);
            crate::AxisConstraint::new(max.map_or(min, |max| min.min(max)), max)
        };
        let constraint = crate::Constraint {
            width: inverse_axis(parent.width),
            height: inverse_axis(parent.height),
        };
        let child = children[0].measure(scope, &constraint)?;
        let size = crate::ComputedData {
            width: parent
                .width
                .clamp(Px((child.width.0 as f32 * self.0).ceil() as i32)),
            height: parent
                .height
                .clamp(Px((child.height.0 as f32 * self.0).ceil() as i32)),
        };
        let mut result = crate::LayoutResult::new(size);
        result.place_child(child, PxPosition::ZERO);
        Ok(result)
    }
}

/// Uniformly scales one layout child, for example to fit an interactive preview.
///
/// `scale` must be finite, positive, and invertible.
#[crate::tessera]
pub fn scaled_box(scale: f32, child: Option<crate::RenderSlot>) {
    let transform = LocalToWindow::new(scale, PxPosition::ZERO)
        .expect("Scale must be finite, positive, and invertible");
    let child = child.unwrap_or_else(crate::RenderSlot::empty);
    crate::layout::layout(ScaleLayout(transform.scale()))
        .modifier(crate::Modifier::new().push_build(ScaleChildren(transform.scale())))
        .child(move || child.render());
}

#[derive(Clone, Copy, PartialEq)]
struct VisualLayerLayout {
    scale_x: f32,
    scale_y: f32,
    pivot: [f32; 2],
    translation: PxPosition,
}

impl VisualLayerLayout {
    fn height_ratio(self) -> f32 {
        self.scale_y / self.scale_x
    }

    fn is_anisotropic(self) -> bool {
        (self.scale_y - self.scale_x).abs() > 1.0e-5
    }

    fn window_offset(
        self,
        size: crate::ComputedData,
        child_size: crate::ComputedData,
    ) -> PxPosition {
        let width = size.width.to_f32();
        let height = size.height.to_f32();
        let rendered_width = child_size.width.to_f32() * self.scale_x;
        let rendered_height = child_size.height.to_f32() * self.scale_x;
        PxPosition::from_f32_xy(
            (width - rendered_width) * self.pivot[0] + self.translation.x,
            (height - rendered_height) * self.pivot[1] + self.translation.y,
        )
    }

    fn local_child_position(
        self,
        size: crate::ComputedData,
        child_size: crate::ComputedData,
    ) -> PxPosition {
        let offset = self.window_offset(size, child_size);
        PxPosition::from_f32_xy(offset.x / self.scale_x, offset.y / self.scale_x)
    }
}

impl crate::LayoutPolicy for VisualLayerLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        (self.height_ratio() - other.height_ratio()).abs() <= 1.0e-5
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(
        &self,
        scope: &mut crate::layout::MeasureScope<'_>,
    ) -> Result<crate::LayoutResult, crate::MeasurementError> {
        let children = scope.children();
        if children.is_empty() {
            return Ok(crate::LayoutResult::new(
                crate::ComputedData::min_from_constraint(scope.parent_constraint().as_ref()),
            ));
        }
        if children.len() != 1 {
            return Err(crate::MeasurementError::MeasureFnFailed(
                "A visual layer requires at most one layout child".to_owned(),
            ));
        }
        if !self.is_anisotropic() {
            let child = children[0].measure(scope, scope.parent_constraint().as_ref())?;
            let size = child.size();
            let mut result = crate::LayoutResult::new(size);
            result.place_child(child, self.local_child_position(size, size));
            return Ok(result);
        }

        let parent = *scope.parent_constraint().as_ref();
        let ratio = self.height_ratio();
        let (size, child) = if parent.height.max == Some(parent.height.min) {
            let unscaled_height = parent.height.min;
            let compensated_height = Px((unscaled_height.0 as f32 * ratio).round().max(0.0) as i32);
            let child = children[0].measure(
                scope,
                &crate::Constraint {
                    width: parent.width,
                    height: crate::AxisConstraint::exact(compensated_height),
                },
            )?;
            let size = crate::ComputedData {
                width: child.width,
                height: unscaled_height,
            };
            (size, child)
        } else {
            let natural = children[0].measure(scope, &parent)?;
            let unscaled_size = natural.size();
            let compensated_height =
                Px((unscaled_size.height.0 as f32 * ratio).round().max(0.0) as i32);
            let child = if compensated_height == unscaled_size.height {
                natural
            } else {
                children[0].measure(
                    scope,
                    &crate::Constraint::exact(unscaled_size.width, compensated_height),
                )?
            };
            (unscaled_size, child)
        };
        let child_size = child.size();
        let mut result = crate::LayoutResult::new(size);
        result.place_child(child, self.local_child_position(size, child_size));
        Ok(result)
    }

    fn place(
        &self,
        scope: &crate::layout::PlacementScope<'_>,
        _measured: &crate::layout::PlacementResult,
    ) -> Option<crate::layout::PlacementResult> {
        let mut result = crate::LayoutResult::new(scope.size());
        if let Some(child) = scope.children().first() {
            let size = crate::ComputedData {
                width: scope.size().width,
                height: scope.size().height,
            };
            let child_size = crate::ComputedData {
                width: child.size().width,
                height: child.size().height,
            };
            result.place_child(*child, self.local_child_position(size, child_size));
        }
        Some(result.into_placement_result())
    }
}

#[derive(Clone, Copy, PartialEq)]
struct VisualLayerDraw {
    layout: VisualLayerLayout,
    corner_radius_px: f32,
    opacity: f32,
}

impl crate::DrawModifierNode for VisualLayerDraw {
    fn has_lifecycle_hooks(&self) -> bool {
        false
    }

    fn draw(
        &self,
        ctx: &mut crate::DrawModifierContext<'_, '_>,
        content: &mut dyn crate::DrawModifierContent,
    ) {
        {
            let mut metadata = ctx.render_input.metadata_mut();
            if self.opacity < 1.0 {
                metadata.multiply_opacity(self.opacity);
            }
            if self.corner_radius_px > 0.0
                && let Some(size) = metadata.computed_data()
            {
                let rendered_width = size.width.to_f32() * self.layout.scale_x;
                let rendered_height = size.height.to_f32() * self.layout.scale_y;
                let offset = PxPosition::from_f32_xy(
                    (size.width.to_f32() - rendered_width) * self.layout.pivot[0]
                        + self.layout.translation.x,
                    (size.height.to_f32() - rendered_height) * self.layout.pivot[1]
                        + self.layout.translation.y,
                );
                metadata.set_clip_region(crate::render::ClipRegion {
                    position: offset,
                    size: [rendered_width, rendered_height],
                    shape: crate::render::ClipShape::RoundedRectangle {
                        radii: [self.corner_radius_px; 4],
                        exponents: [2.0; 4],
                    },
                });
            }
        }
        content.draw(ctx.render_input);
    }
}

/// Transforms one layout child visually around a normalized pivot.
///
/// `scale` sets a uniform default scale (`1.0` by default); `scale_x` and
/// `scale_y` optionally override horizontal and vertical scaling independently
/// while preserving uniform coordinate invertibility. Scales must be finite,
/// positive, and invertible. `pivot` is normalized within the unscaled child
/// bounds (`[0.5, 0.5]` by default). `translation` shifts the transformed
/// content in physical pixels, `corner_radius` clips the transformed bounds to
/// rounded corners, and `opacity` multiplies subtree opacity.
#[crate::tessera]
pub fn visual_layer(
    scale: Option<f32>,
    scale_x: Option<f32>,
    scale_y: Option<f32>,
    pivot: Option<[f32; 2]>,
    translation: Option<PxPosition>,
    corner_radius: Option<crate::Dp>,
    opacity: Option<f32>,
    child: Option<crate::RenderSlot>,
) {
    let default_scale = scale.unwrap_or(1.0);
    let transform_x = LocalToWindow::new(scale_x.unwrap_or(default_scale), PxPosition::ZERO)
        .expect("Scale must be finite, positive, and invertible");
    let transform_y = LocalToWindow::new(scale_y.unwrap_or(default_scale), PxPosition::ZERO)
        .expect("Scale must be finite, positive, and invertible");
    let raw_pivot = pivot.unwrap_or([0.5, 0.5]);
    let pivot = [
        if raw_pivot[0].is_finite() {
            raw_pivot[0]
        } else {
            0.5
        },
        if raw_pivot[1].is_finite() {
            raw_pivot[1]
        } else {
            0.5
        },
    ];
    let raw_translation = translation.unwrap_or(PxPosition::ZERO);
    let translation = PxPosition::from_f32_xy(
        if raw_translation.x.is_finite() {
            raw_translation.x
        } else {
            0.0
        },
        if raw_translation.y.is_finite() {
            raw_translation.y
        } else {
            0.0
        },
    );
    let corner_radius_px = corner_radius
        .map(|radius| radius.to_pixels_f32())
        .filter(|radius| radius.is_finite() && *radius > 0.0)
        .unwrap_or(0.0);
    let opacity = opacity
        .filter(|alpha| alpha.is_finite())
        .map_or(1.0, |alpha| alpha.clamp(0.0, 1.0));
    let child = child.unwrap_or_else(crate::RenderSlot::empty);
    let policy = VisualLayerLayout {
        scale_x: transform_x.scale(),
        scale_y: transform_y.scale(),
        pivot,
        translation,
    };
    let node = crate::layout::layout(policy)
        .modifier(crate::Modifier::new().push_build(ScaleChildren(transform_x.scale())));
    let node = if corner_radius_px > 0.0 || opacity < 1.0 {
        node.draw(VisualLayerDraw {
            layout: policy,
            corner_radius_px,
            opacity,
        })
    } else {
        node
    };
    node.child(move || child.render());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fractional_scale_preserves_exact_control_geometry_and_outward_clip() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let transform = LocalToWindow::new(0.625, PxPosition::from_f32_xy(10.25, 20.5))
            .expect("test fixture provides from_f32_xy");
        let bounds = transform.map_rect(FloatRect::from_position_size(
            PxPosition::ZERO,
            PxSize::new(Px(240), Px(56)),
        ));
        assert_eq!(
            bounds,
            FloatRect {
                x: 10.25,
                y: 20.5,
                width: 150.0,
                height: 35.0
            }
        );
        assert_eq!(
            bounds.outward(),
            PxRect {
                x: Px(10),
                y: Px(20),
                width: Px(151),
                height: Px(36)
            }
        );
        assert_eq!(
            transform.map_point(PxPosition::from_f32_xy(52.0, 0.0)).x,
            42.75
        );
        assert_eq!(
            transform.inverse_point(PxPosition::from_f32_xy(40.25, 35.5)),
            PxPosition::from_f32_xy(48.0, 24.0)
        );
    }

    #[test]
    fn nested_uniform_transforms_compose_once_and_reject_noninvertible_values() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let parent = LocalToWindow::new(0.5, PxPosition::from_f32_xy(10.25, 20.5))
            .expect("test fixture provides from_f32_xy");
        let child = LocalToWindow::new(1.25, PxPosition::from_f32_xy(8.0, 12.0))
            .expect("test fixture provides from_f32_xy");
        let combined = parent
            .compose(child)
            .expect("test fixture provides compose");
        assert_eq!(
            combined.map_point(PxPosition::from_f32_xy(16.0, 24.0)),
            PxPosition::from_f32_xy(24.25, 41.5)
        );
        for scale in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::from_bits(1)] {
            assert!(LocalToWindow::new(scale, PxPosition::ZERO).is_none());
        }
    }
}

#[cfg(all(test, feature = "testing"))]
#[path = "geometry_tests.rs"]
mod layout_tests;

#[inline]
pub(crate) fn floor_to_i32(v: f32) -> i32 {
    if v.abs() < 2_147_483_520.0 {
        let t = v as i32;
        if (t as f32) > v { t - 1 } else { t }
    } else {
        v.floor() as i32
    }
}

#[inline]
pub(crate) fn ceil_to_i32(v: f32) -> i32 {
    if v.abs() < 2_147_483_520.0 {
        let t = v as i32;
        if (t as f32) < v { t + 1 } else { t }
    } else {
        v.ceil() as i32
    }
}
