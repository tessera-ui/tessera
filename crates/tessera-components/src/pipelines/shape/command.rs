use glam::{Vec2, Vec4};
use tessera_ui::{
    Color, Px, PxPosition, PxRect, PxSize,
    render::{DrawCommand, DrawGeometry, DrawRegion, PaddingRect},
};

use crate::shape_def::ResolvedShape;

use super::pipeline::ShapeUniforms;

/// Represents a shape drawable
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeCommand {
    /// A filled rectangle
    Rect {
        /// Color of the rectangle (RGBA)
        color: Color,
        /// Corner radii of the rectangle (tl, tr, br, bl)
        corner_radii: [f32; 4],
        /// G2 exponent per corner (tl, tr, br, bl).
        /// k=2.0 results in standard G1 circular corners.
        corner_g2: [f32; 4],
    },
    /// A filled rectangle scaled around its center without changing its draw
    /// bounds.
    ScaledRect {
        /// Fill color.
        color: Color,
        /// Original circular corner radii in local pixels, ordered clockwise.
        corner_radii: [f32; 4],
        /// Original corner exponents, ordered clockwise.
        corner_g2: [f32; 4],
        /// Finite horizontal and vertical scales in the inclusive range
        /// `0..=1`. A zero axis produces an empty shape.
        scale: [f32; 2],
    },
    /// An outlined rectangle
    OutlinedRect {
        /// Color of the border (RGBA)
        color: Color,
        /// Corner radii of the rectangle (tl, tr, br, bl)
        corner_radii: [f32; 4],
        /// G2 exponent per corner (tl, tr, br, bl).
        corner_g2: [f32; 4],
        /// Width of the border
        border_width: f32,
    },
    /// A filled rectangle with ripple effect animation
    RippleRect {
        /// Color of the rectangle (RGBA)
        color: Color,
        /// Corner radii of therectangle (tl, tr, br, bl)
        corner_radii: [f32; 4],
        /// G2 exponent per corner (tl, tr, br, bl).
        corner_g2: [f32; 4],
        /// Ripple effect properties
        ripple: RippleProps,
    },
    /// An outlined rectangle with ripple effect animation
    RippleOutlinedRect {
        /// Color of the border (RGBA)
        color: Color,
        /// Corner radii of the rectangle (tl, tr, br, bl)
        corner_radii: [f32; 4],
        /// G2 exponent per corner (tl, tr, br, bl).
        corner_g2: [f32; 4],
        /// Width of the border
        border_width: f32,
        /// Ripple effect properties
        ripple: RippleProps,
    },
    /// A filled ellipse
    Ellipse {
        /// Color of the ellipse (RGBA)
        color: Color,
    },
    /// An outlined ellipse
    OutlinedEllipse {
        /// Color of the border (RGBA)
        color: Color,
        /// Width of the border
        border_width: f32,
    },
    /// A filled rectangle with an outline
    FilledOutlinedRect {
        /// Color of the rectangle (RGBA)
        color: Color,
        /// Color of the border (RGBA)
        border_color: Color,
        /// Corner radii of the rectangle (tl, tr, br, bl)
        corner_radii: [f32; 4],
        /// G2 exponent per corner (tl, tr, br, bl).
        corner_g2: [f32; 4],
        /// Width of the border
        border_width: f32,
    },
    /// A filled rectangle with an outline and ripple effect animation
    RippleFilledOutlinedRect {
        /// Color of the rectangle (RGBA)
        color: Color,
        /// Color of the border (RGBA)
        border_color: Color,
        /// Corner radii of the rectangle (tl, tr, br, bl)
        corner_radii: [f32; 4],
        /// G2 exponent per corner (tl, tr, br, bl).
        corner_g2: [f32; 4],
        /// Width of the border
        border_width: f32,
        /// Ripple effect properties
        ripple: RippleProps,
    },
    /// A filled ellipse with an outline
    FilledOutlinedEllipse {
        /// Color of the ellipse (RGBA)
        color: Color,
        /// Color of the border (RGBA)
        border_color: Color,
        /// Width of the border
        border_width: f32,
    },
    /// A Gaussian-blurred shape that extends beyond its bounds by
    /// `smoothness`.
    Shadow {
        /// Shadow color (RGBA)
        color: Color,
        /// Shape that casts the shadow.
        shape: ResolvedShape,
        /// Blur radius in pixels, three standard deviations of the Gaussian.
        smoothness: f32,
    },
}

impl DrawCommand for ShapeCommand {
    fn supports_partial_redraw(&self) -> bool {
        true
    }

    fn supports_srgb_blend(&self) -> bool {
        true
    }

    fn draw_region(&self) -> DrawRegion {
        match self {
            Self::Shadow { smoothness, .. } => {
                let pad = Px(smoothness.max(0.0).ceil() as i32);
                DrawRegion::PaddedLocal(PaddingRect {
                    top: pad,
                    right: pad,
                    bottom: pad,
                    left: pad,
                })
            }
            _ => DrawRegion::PaddedLocal(PaddingRect::ZERO),
        }
    }

    fn opaque_rect(&self, geometry: DrawGeometry) -> Option<PxRect> {
        let Self::Rect {
            color,
            corner_radii,
            corner_g2,
        } = self
        else {
            return None;
        };
        if color.a < 1.0 {
            return None;
        }
        let origin = geometry.window_origin();
        let [width, height] = geometry.window_size();
        let scale = geometry.local_to_window.scale();
        if width <= 0.0 || height <= 0.0 || !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let max_r = corner_radii
            .iter()
            .copied()
            .fold(0.0_f32, f32::max)
            .max(0.0);
        let has_sharp_or_concave = corner_g2.iter().any(|&k| k > 0.0 && k < 2.0);
        let inset = if max_r <= 0.0 {
            1.0
        } else if has_sharp_or_concave {
            (max_r * scale).ceil() + 2.0
        } else {
            (0.30 * max_r * scale).ceil() + 2.0
        };
        let x0 = (origin.x + inset).ceil();
        let y0 = (origin.y + inset).ceil();
        let x1 = (origin.x + width - inset).floor();
        let y1 = (origin.y + height - inset).floor();
        let w = x1 - x0;
        let h = y1 - y0;
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        Some(PxRect::new(
            Px(x0 as i32),
            Px(y0 as i32),
            Px(w as i32),
            Px(h as i32),
        ))
    }

    fn apply_opacity(&mut self, opacity: f32) {
        fn scale_color(color: &mut Color, factor: f32) {
            *color = color.with_alpha(color.a * factor);
        }

        let factor = opacity.clamp(0.0, 1.0);
        match self {
            Self::Rect { color, .. }
            | Self::ScaledRect { color, .. }
            | Self::OutlinedRect { color, .. }
            | Self::Ellipse { color }
            | Self::OutlinedEllipse { color, .. }
            | Self::Shadow { color, .. } => scale_color(color, factor),
            Self::RippleRect { color, ripple, .. }
            | Self::RippleOutlinedRect { color, ripple, .. } => {
                scale_color(color, factor);
                ripple.alpha *= factor;
            }
            Self::FilledOutlinedRect {
                color,
                border_color,
                ..
            }
            | Self::FilledOutlinedEllipse {
                color,
                border_color,
                ..
            } => {
                scale_color(color, factor);
                scale_color(border_color, factor);
            }
            Self::RippleFilledOutlinedRect {
                color,
                border_color,
                ripple,
                ..
            } => {
                scale_color(color, factor);
                scale_color(border_color, factor);
                ripple.alpha *= factor;
            }
        }
    }
}

/// Properties for ripple effect animation
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RippleProps {
    /// Center position of the ripple in normalized coordinates [-0.5, 0.5]
    pub center: [f32; 2],
    /// If true, the ripple is clipped by the shape bounds.
    ///
    /// If false, the ripple is not clipped by the shape (but is still bounded
    /// by the draw quad).
    pub bounded: bool,
    /// Current radius of the ripple (0.0 to 1.0, where 1.0 covers the entire
    /// shape)
    pub radius: f32,
    /// Alpha value for the ripple effect (0.0 to 1.0)
    pub alpha: f32,
    /// Color of the ripple effect (RGB)
    pub color: Color,
}

impl Default for RippleProps {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            bounded: true,
            radius: 0.0,
            alpha: 0.0,
            color: Color::WHITE,
        }
    }
}

pub(crate) fn rect_to_uniforms(
    command: &ShapeCommand,
    size: PxSize,
    position: PxPosition,
) -> ShapeUniforms {
    let (
        primary_color_rgba,
        border_color_rgba,
        corner_radii,
        corner_g2,
        border_width,
        render_mode,
        ripple,
    ) = match command {
        ShapeCommand::Rect {
            color,
            corner_radii,
            corner_g2,
        } => (
            *color,
            Color::TRANSPARENT,
            *corner_radii,
            *corner_g2,
            0.0,
            0.0,
            None,
        ),
        ShapeCommand::ScaledRect {
            color,
            corner_radii,
            corner_g2,
            scale,
        } => {
            assert!(
                scale
                    .iter()
                    .all(|value| value.is_finite() && (0.0..=1.0).contains(value)),
                "shape scales must be finite and in 0..=1",
            );
            (
                *color,
                Color::TRANSPARENT,
                *corner_radii,
                *corner_g2,
                0.0,
                2.0,
                None,
            )
        }
        ShapeCommand::OutlinedRect {
            color,
            corner_radii,
            corner_g2,
            border_width,
        } => (
            *color,
            Color::TRANSPARENT,
            *corner_radii,
            *corner_g2,
            *border_width,
            1.0,
            None,
        ),
        ShapeCommand::RippleRect {
            color,
            corner_radii,
            corner_g2,
            ripple,
        } => (
            *color,
            Color::TRANSPARENT,
            *corner_radii,
            *corner_g2,
            0.0,
            3.0,
            Some(*ripple),
        ),
        ShapeCommand::RippleOutlinedRect {
            color,
            corner_radii,
            corner_g2,
            border_width,
            ripple,
        } => (
            *color,
            Color::TRANSPARENT,
            *corner_radii,
            *corner_g2,
            *border_width,
            4.0,
            Some(*ripple),
        ),
        ShapeCommand::Ellipse { color } => (
            *color,
            Color::TRANSPARENT,
            [-1.0, -1.0, -1.0, -1.0],
            [0.0; 4],
            0.0,
            0.0,
            None,
        ),
        ShapeCommand::OutlinedEllipse {
            color,
            border_width,
        } => (
            *color,
            Color::TRANSPARENT,
            [-1.0, -1.0, -1.0, -1.0],
            [0.0; 4],
            *border_width,
            1.0,
            None,
        ),
        ShapeCommand::FilledOutlinedRect {
            color,
            border_color,
            corner_radii,
            corner_g2,
            border_width,
        } => (
            *color,
            *border_color,
            *corner_radii,
            *corner_g2,
            *border_width,
            5.0,
            None,
        ),
        ShapeCommand::RippleFilledOutlinedRect {
            color,
            border_color,
            corner_radii,
            corner_g2,
            border_width,
            ripple,
        } => (
            *color,
            *border_color,
            *corner_radii,
            *corner_g2,
            *border_width,
            5.0,
            Some(*ripple),
        ),
        ShapeCommand::FilledOutlinedEllipse {
            color,
            border_color,
            border_width,
        } => (
            *color,
            *border_color,
            [-1.0, -1.0, -1.0, -1.0],
            [0.0; 4],
            *border_width,
            5.0,
            None,
        ),
        ShapeCommand::Shadow {
            color,
            shape,
            smoothness,
        } => {
            let (corner_radii, corner_g2) = match *shape {
                ResolvedShape::Rounded {
                    corner_radii,
                    corner_g2,
                } => (corner_radii, corner_g2),
                ResolvedShape::Ellipse => ([-1.0; 4], [0.0; 4]),
            };
            (
                *color,
                Color::TRANSPARENT,
                corner_radii,
                corner_g2,
                smoothness / 3.0,
                6.0,
                None,
            )
        }
    };

    let width = size.width;
    let height = size.height;

    let (ripple_params, ripple_color) = if let ShapeCommand::ScaledRect { scale, .. } = command {
        (Vec4::new(scale[0], scale[1], 0.0, 0.0), Vec4::ZERO)
    } else if let Some(r_props) = ripple {
        let bounded_flag = if r_props.bounded { 1.0 } else { 0.0 };
        (
            Vec4::new(
                r_props.center[0],
                r_props.center[1],
                r_props.radius,
                r_props.alpha,
            ),
            Vec4::new(
                r_props.color.r,
                r_props.color.g,
                r_props.color.b,
                bounded_flag,
            ),
        )
    } else {
        (Vec4::ZERO, Vec4::ZERO)
    };

    ShapeUniforms {
        corner_radii: corner_radii.into(),
        corner_g2: corner_g2.into(),
        primary_color: primary_color_rgba.to_array().into(),
        border_color: border_color_rgba.to_array().into(),
        render_mode,
        ripple_params,
        ripple_color,
        border_width,
        position: [position.x, position.y, width.to_f32(), height.to_f32()].into(),
        screen_size: Vec2::ZERO, // Will be populated in the pipeline
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
#[path = "scaled_rect_tests.rs"]
mod scaled_rect_tests;
