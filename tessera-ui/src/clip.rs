//! Shape clipping for rendered content and pointer input.
//!
//! ## Usage
//!
//! Restrict a subtree to rounded corners or an elliptical viewport.

use crate::{PxPosition, PxRect};

/// A shape expressed in physical pixels, relative to a node's bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ClipShape {
    /// A rounded rectangle with top-left, top-right, bottom-right, and
    /// bottom-left radii and curvature exponents.
    RoundedRectangle {
        /// Corner radii in physical pixels.
        radii: [f32; 4],
        /// Corner curvature exponents; two produces circular corners.
        exponents: [f32; 4],
    },
    /// A rounded rectangle using QuartzCore continuous G2 corner curves.
    ContinuousRoundedRectangle {
        /// Corner radii in physical pixels (top-left, top-right, bottom-right, bottom-left).
        radii: [f32; 4],
    },
    /// An ellipse inscribed in the node's bounds.
    Ellipse,
}

/// A clipping shape in physical coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClipRegion {
    /// Origin in physical pixels, including fractional placement.
    pub position: PxPosition,
    /// Width and height in physical pixels, including fractional sizes.
    pub size: [f32; 2],
    /// Shape inscribed in the bounds.
    pub shape: ClipShape,
}

impl ClipRegion {
    /// Returns an enclosing integer rectangle, rounded outwards.
    pub fn bounds(self) -> PxRect {
        PxRect::enclosing_f32(self.position, self.size)
    }

    /// Returns a conservative window-space rectangle guaranteed to lie inside
    /// the clipping shape, when one can be determined cheaply.
    pub(crate) fn inscribed_opaque_rect(self) -> Option<crate::PxRect> {
        let [width, height] = self.size;
        if !self.position.x.is_finite()
            || !self.position.y.is_finite()
            || !width.is_finite()
            || !height.is_finite()
            || width <= 0.0
            || height <= 0.0
        {
            return None;
        }
        let max_radius = (width * 0.5).min(height * 0.5).max(0.0);
        let [left, right, top, bottom] = match self.shape {
            ClipShape::Ellipse => return None,
            ClipShape::ContinuousRoundedRectangle { radii } => {
                let inset = |raw: f32| {
                    let r = finite_radius(raw, max_radius);
                    if r <= 0.0 {
                        1.0
                    } else {
                        (0.30 * r).ceil() + 2.0
                    }
                };
                let [tl, tr, br, bl] = radii.map(inset);
                [tl.max(bl), tr.max(br), tl.max(tr), bl.max(br)]
            }
            ClipShape::RoundedRectangle { radii, exponents } => {
                let inset = |raw: f32, raw_exp: f32| {
                    let r = finite_radius(raw, max_radius);
                    if r <= 0.0 {
                        1.0
                    } else if finite_exponent(raw_exp) < 2.0 {
                        r.ceil() + 2.0
                    } else {
                        (0.30 * r).ceil() + 2.0
                    }
                };
                let tl = inset(radii[0], exponents[0]);
                let tr = inset(radii[1], exponents[1]);
                let br = inset(radii[2], exponents[2]);
                let bl = inset(radii[3], exponents[3]);
                [tl.max(bl), tr.max(br), tl.max(tr), bl.max(br)]
            }
        };
        let x0 = (self.position.x + left).ceil();
        let y0 = (self.position.y + top).ceil();
        let x1 = (self.position.x + width - right).floor();
        let y1 = (self.position.y + height - bottom).floor();
        let w = x1 - x0;
        let h = y1 - y0;
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        Some(PxRect::new(
            crate::Px(x0 as i32),
            crate::Px(y0 as i32),
            crate::Px(w as i32),
            crate::Px(h as i32),
        ))
    }

    /// Tests whether an absolute point lies inside the clipping shape.
    pub fn contains(self, position: PxPosition) -> bool {
        let local = position - self.position;
        if !(local.x >= 0.0 && local.y >= 0.0 && local.x < self.size[0] && local.y < self.size[1]) {
            return false;
        }
        let half = [self.size[0] * 0.5, self.size[1] * 0.5];
        let point = [local.x - half[0], local.y - half[1]];
        match self.shape {
            ClipShape::Ellipse => {
                (point[0] / half[0]).powi(2) + (point[1] / half[1]).powi(2) <= 1.0
            }
            ClipShape::RoundedRectangle { radii, exponents } => {
                let corner = match (point[0] < 0.0, point[1] < 0.0) {
                    (true, true) => 0,
                    (false, true) => 1,
                    (false, false) => 2,
                    (true, false) => 3,
                };
                let radius = finite_radius(radii[corner], half[0].min(half[1]));
                if radius == 0.0 {
                    return true;
                }
                let exponent = finite_exponent(exponents[corner]);
                let q = [
                    (point[0].abs() - half[0] + radius).max(0.0) / radius,
                    (point[1].abs() - half[1] + radius).max(0.0) / radius,
                ];
                q[0].powf(exponent) + q[1].powf(exponent) <= 1.0
            }
            ClipShape::ContinuousRoundedRectangle { radii } => {
                let corner = match (point[0] < 0.0, point[1] < 0.0) {
                    (true, true) => 0,
                    (false, true) => 1,
                    (false, false) => 2,
                    (true, false) => 3,
                };
                let radius = finite_radius(radii[corner], half[0].min(half[1]));
                if radius == 0.0 {
                    return true;
                }
                continuous_rounded_rect_sdf(point, half, radius) <= 0.0
            }
        }
    }
}

/// Signed distance to a rounded rectangle with Apple-style G2 continuous corners.
pub(crate) fn continuous_rounded_rect_sdf(point: [f32; 2], half: [f32; 2], radius: f32) -> f32 {
    const C0: f32 = 1.528_665;
    const C1: f32 = -0.528_664_95;

    let ap = [point[0].abs(), point[1].abs()];
    let r = radius.clamp(0.0, half[0].min(half[1]).max(0.0));
    if r <= 0.0 {
        return (ap[0] - half[0]).max(ap[1] - half[1]);
    }
    let len = r * C0;
    let weight = |h: f32| {
        if len == r {
            0.0
        } else {
            ((len - h) / (len - r)).clamp(0.0, 1.0)
        }
    };
    let wx = weight(half[0]);
    let wy = weight(half[1]);
    let extent = len + (r - len) * wx.max(wy);
    let qex = ap[0] - half[0] + extent;
    let qey = ap[1] - half[1] + extent;
    let ux = ((ap[0] - half[0] + len) / len).max(0.0);
    let uy = ((ap[1] - half[1] + len) / len).max(0.0);
    let norm = ux.hypot(uy);
    let hi = ux.max(uy);
    let lo = ux.min(uy);
    let t = if hi == 0.0 {
        0.0
    } else {
        (lo / hi).clamp(0.0, 1.0)
    };
    let poly = (((-0.926_054 * t + 3.156_01) * t - 3.641_22) * t + 1.268_03) * t + 0.268_531;
    let denom = 1.0 - t * t * norm.clamp(0.0, 1.0) * poly;
    let continuous = norm + 1.0 - 1.0 / denom;
    let cx = (ux * C0 + C1).max(0.0);
    let cy = (uy * C0 + C1).max(0.0);
    let circle = cx.hypot(cy) * 0.654_166 + 0.345_834;
    let fx = continuous + (circle - continuous) * wx;
    let fy = continuous + (circle - continuous) * wy;
    let s = if uy > ux { 1.0 } else { -1.0 };
    let w = (0.5 - s + s * t).clamp(0.0, 1.0);
    let f = fx + (fy - fx) * w - 1.0;
    qex.max(qey).min(0.0) + len * f
}

pub(crate) fn finite_radius(radius: f32, max: f32) -> f32 {
    if radius.is_finite() {
        radius.clamp(0.0, max.max(0.0))
    } else {
        0.0
    }
}

pub(crate) fn finite_exponent(exponent: f32) -> f32 {
    if exponent.is_finite() {
        exponent.clamp(1.0, 32.0)
    } else {
        2.0
    }
}

/// Depth and stencil configuration required by UI draw pipelines.
///
/// Set `RenderPipelineDescriptor::depth_stencil` to this value for pipelines
/// submitted through the UI renderer. Independent texture-generation passes
/// may use their own attachment configuration.
pub fn ui_stencil_state() -> Option<wgpu::DepthStencilState> {
    Some(wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Stencil8,
        depth_write_enabled: None,
        depth_compare: None,
        stencil: wgpu::StencilState {
            front: wgpu::StencilFaceState {
                compare: wgpu::CompareFunction::Equal,
                ..Default::default()
            },
            back: wgpu::StencilFaceState {
                compare: wgpu::CompareFunction::Equal,
                ..Default::default()
            },
            read_mask: 0xff,
            write_mask: 0,
        },
        bias: Default::default(),
    })
}

#[cfg(test)]
mod tests {
    use crate::Px;

    use super::*;

    #[test]
    fn shape_hit_testing_matches_mask_geometry() {
        let mut region = ClipRegion {
            position: PxPosition::from_f32_xy(10.0, 20.0),
            size: [100.0, 60.0],
            shape: ClipShape::Ellipse,
        };
        assert!(region.contains(PxPosition::from_f32_xy(60.0, 50.0)));
        assert!(!region.contains(PxPosition::from_f32_xy(11.0, 21.0)));
        region.shape = ClipShape::RoundedRectangle {
            radii: [20.0; 4],
            exponents: [2.0; 4],
        };
        assert!(!region.contains(PxPosition::from_f32_xy(11.0, 21.0)));
        assert!(region.contains(PxPosition::from_f32_xy(30.0, 21.0)));
        assert!(!region.contains(PxPosition::from_f32_xy(109.0, 79.0)));
    }

    #[test]
    fn continuous_rounded_rect_hit_testing_follows_g2_curve() {
        let region = ClipRegion {
            position: PxPosition::from_f32_xy(0.0, 0.0),
            size: [400.0, 400.0],
            shape: ClipShape::ContinuousRoundedRectangle { radii: [84.0; 4] },
        };
        // At dy = 1.5 px from the top edge, the continuous G2 curve pulls inward to ~79.2 px,
        // whereas circular (k=2) starts at ~68.1 px and superellipse (k=3) at ~52.4 px.
        assert!(!region.contains(PxPosition::from_f32_xy(74.0, 1.5)));
        assert!(region.contains(PxPosition::from_f32_xy(81.0, 1.5)));
        assert!(region.contains(PxPosition::from_f32_xy(200.0, 200.0)));

        let sharp = ClipRegion {
            shape: ClipShape::ContinuousRoundedRectangle {
                radii: [0.0, 20.0, 20.0, 20.0],
            },
            ..region
        };
        assert!(sharp.contains(PxPosition::from_f32_xy(0.5, 0.5)));

        let clamped = ClipRegion {
            position: PxPosition::from_f32_xy(0.0, 0.0),
            size: [60.0, 60.0],
            shape: ClipShape::ContinuousRoundedRectangle { radii: [200.0; 4] },
        };
        assert!(!clamped.contains(PxPosition::from_f32_xy(1.0, 1.0)));
        assert!(clamped.contains(PxPosition::from_f32_xy(30.0, 30.0)));
    }

    #[test]
    fn invalid_radii_and_exponents_are_sanitized() {
        assert_eq!(finite_radius(f32::NAN, 10.0), 0.0);
        assert_eq!(finite_radius(100.0, 10.0), 10.0);
        assert_eq!(finite_exponent(f32::INFINITY), 2.0);
        assert_eq!(finite_exponent(-1.0), 1.0);
    }

    #[test]
    fn fractional_masks_keep_geometry_and_round_scissors_outwards() {
        let region = ClipRegion {
            position: PxPosition::from_f32_xy(-0.25, 0.75),
            size: [20.0, 10.0],
            shape: ClipShape::RoundedRectangle {
                radii: [0.0; 4],
                exponents: [2.0; 4],
            },
        };
        assert_eq!(region.bounds(), PxRect::new(Px(-1), Px(0), Px(21), Px(11)));
        assert!(!region.contains(PxPosition::from_f32_xy(0.0, 0.5)));
        assert!(region.contains(PxPosition::from_f32_xy(0.0, 0.8)));
        assert!(!region.contains(PxPosition::from_f32_xy(19.8, 5.0)));
    }

    #[test]
    fn inscribed_opaque_rect_stays_strictly_inside_clip_shape() {
        let assert_contained = |region: ClipRegion| {
            let rect = region
                .inscribed_opaque_rect()
                .expect("expected inscribed rect");
            let x0 = rect.x.0 as f32;
            let y0 = rect.y.0 as f32;
            let x1 = (rect.x.0 + rect.width.0) as f32;
            let y1 = (rect.y.0 + rect.height.0) as f32;
            for (x, y) in [(x0, y0), (x1, y0), (x1, y1), (x0, y1)] {
                assert!(
                    region.contains(PxPosition::from_f32_xy(x, y)),
                    "corner ({x}, {y}) must lie inside {region:?}"
                );
            }
        };

        assert_contained(ClipRegion {
            position: PxPosition::from_f32_xy(24.0, 1290.0),
            size: [1236.0, 1464.0],
            shape: ClipShape::ContinuousRoundedRectangle { radii: [114.0; 4] },
        });
        assert_contained(ClipRegion {
            position: PxPosition::from_f32_xy(10.25, 20.5),
            size: [300.0, 200.0],
            shape: ClipShape::RoundedRectangle {
                radii: [60.0, 20.0, 0.0, 40.0],
                exponents: [1.0, 2.0, 2.0, 3.0],
            },
        });
        assert_eq!(
            ClipRegion {
                position: PxPosition::from_f32_xy(0.0, 0.0),
                size: [100.0, 100.0],
                shape: ClipShape::Ellipse,
            }
            .inscribed_opaque_rect(),
            None
        );
    }
}
