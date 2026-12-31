pub mod lens;
mod params;
pub mod pipeline;
mod shared;

use glam::Vec4;
use tessera_ui::{
    Px,
    render::{DrawBlendSpace, DrawCommand, DrawRegion, PaddingRect, SampleRegion},
};

/// A colour matrix described by contrast endpoints, saturation and a fill blend.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ToneMatrix {
    pub white: f32,
    pub black: f32,
    pub saturation: f32,
    pub fill: [f32; 4],
}

impl ToneMatrix {
    /// Rows of a 3x4 matrix: saturation compensated for the black/white contrast, the contrast
    /// remap, then a blend toward the fill colour by its alpha.
    pub(crate) fn rows(self) -> [Vec4; 3] {
        let contrast = self.white - self.black;
        let saturation = if contrast != 0.0 {
            self.saturation / contrast
        } else {
            self.saturation
        };
        let keep = 1.0 - self.fill[3];
        std::array::from_fn(|row| {
            let mut out = [0.0; 4];
            for (column, value) in out.iter_mut().take(3).enumerate() {
                let identity = if row == column { saturation } else { 0.0 };
                *value = keep * contrast * ((1.0 - saturation) * LUMA[column] + identity);
            }
            out[3] = keep * self.black + self.fill[3] * self.fill[row];
            Vec4::from_array(out)
        })
    }
}

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// Optical inputs of a liquid glass material. Lengths are in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LiquidGlassMaterial {
    /// Extra backdrop captured around the group.
    pub margin: f32,
    /// How far the glass field extends outside each element.
    pub field_extent: f32,
    pub inner_refraction: [f32; 2],
    pub outer_refraction: [f32; 2],
    pub refraction_distance: [f32; 2],
    pub refraction_opacity: f32,
    pub blur_radius: f32,
    pub blur_opacity: [f32; 4],
    pub blur_distance: [f32; 4],
    pub blur_fill_radius: f32,
    /// Darken, lighten and normal opacities of the blur fill.
    pub blur_fill: [f32; 3],
    pub face: ToneMatrix,
    pub face_rows: Option<[[f32; 4]; 3]>,
    pub face_max_luma: f32,
    pub face_opacity: f32,
    pub shadow: ToneMatrix,
    pub shadow_opacity: f32,
    pub shadow_radius: f32,
    pub shadow_offset: f32,
    /// Offset, stroke width, blur radius, opacity and mask of the ring shadow.
    pub ring: [f32; 5],
    /// Angle, height, spread, amount, effect offset and colour bias of the edge highlight.
    pub highlight: [f32; 6],
    pub clamp: f32,
    /// Rows of the colour matrix applied under the diffuse highlight (RGBA in, bias last).
    pub vibrant: [[f32; 5]; 4],
}

/// One fused element: a continuous-corner rectangle in group-local points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LiquidGlassElement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub radius: f32,
    /// Optional per-element sRGBA tint (`a == 0.0` falls back to the group material face).
    pub tint: [f32; 4],
}

impl LiquidGlassElement {
    /// Blend toward a circular arc per axis when the continuous corner does not fit the side.
    fn corner(self) -> Vec4 {
        let radius = self.radius.abs();
        let length = 1.528_665 * radius;
        let weight = |half: f32| {
            if length == radius {
                0.0
            } else {
                ((length - half) / (length - radius)).clamp(0.0, 1.0)
            }
        };
        Vec4::new(
            radius,
            weight(self.width * 0.5),
            weight(self.height * 0.5),
            0.0,
        )
    }
}

/// Draw command for one fused glass group.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LiquidGlassCommand {
    pub material: LiquidGlassMaterial,
    pub elements: Vec<LiquidGlassElement>,
    /// Fusion distance between elements, in points.
    pub smoothness: f32,
    pub pixels_per_point: f32,
    pub opacity: f32,
    /// Selects dark-appearance tint blending for per-element tints.
    pub dark: bool,
}

impl LiquidGlassCommand {
    fn field_padding(&self) -> f32 {
        self.material.field_extent + self.smoothness
    }

    fn outer_field_padding(&self) -> f32 {
        // Smooth union expands outward by at most k / 4 (at h = 0.5, k = smoothness).
        let fusion_outer = if self.elements.len() > 1 {
            0.25 * self.smoothness
        } else {
            0.0
        };
        self.material.field_extent + fusion_outer
    }

    /// Asymmetric draw padding `[top, right, bottom, left]` in points.
    pub(crate) fn draw_padding(&self) -> [f32; 4] {
        let base = self.outer_field_padding();
        let has_shadow = self.material.shadow_opacity > 0.0;
        let has_outer_ring = self.material.ring[3] > 0.0 && self.material.ring[4] < 1.0;
        let shadow_y_up = if has_shadow {
            (-self.material.shadow_offset).max(0.0)
        } else {
            0.0
        };
        let shadow_y_down = if has_shadow {
            self.material.shadow_offset.max(0.0)
        } else {
            0.0
        };
        let ring_y_up = if has_outer_ring {
            (-self.material.ring[0]).max(0.0)
        } else {
            0.0
        };
        let ring_y_down = if has_outer_ring {
            self.material.ring[0].max(0.0)
        } else {
            0.0
        };
        let y_up = shadow_y_up.max(ring_y_up);
        let y_down = shadow_y_down.max(ring_y_down);
        [base + y_up, base, base + y_down, base]
    }
}

impl DrawCommand for LiquidGlassCommand {
    fn supports_partial_redraw(&self) -> bool {
        true
    }

    fn blend_space(&self) -> DrawBlendSpace {
        DrawBlendSpace::Srgb
    }

    fn samples_scene_in_srgb_blend(&self) -> bool {
        true
    }

    fn draw_region(&self) -> DrawRegion {
        let [top, right, bottom, left] = self
            .draw_padding()
            .map(|side| Px((side * self.pixels_per_point).ceil() as i32));
        DrawRegion::PaddedLocal(PaddingRect {
            top,
            right,
            bottom,
            left,
        })
    }

    fn sample_region(&self) -> Option<SampleRegion> {
        let needs_chain = self.material.needs_backdrop_chain();
        let min_margin = if needs_chain {
            self.material.margin + 2.0
        } else {
            0.0
        };
        let [top, right, bottom, left] = self
            .draw_padding()
            .map(|side| Px((min_margin.max(side) * self.pixels_per_point).ceil() as i32 + 2));
        Some(SampleRegion::PaddedLocal(PaddingRect {
            top,
            right,
            bottom,
            left,
        }))
    }

    fn apply_opacity(&mut self, opacity: f32) {
        self.opacity *= opacity.clamp(0.0, 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_blur_material_sample_region_omits_backdrop_margin() {
        let material = LiquidGlassMaterial {
            margin: 24.0,
            field_extent: 4.0,
            inner_refraction: [0.0, 0.0],
            outer_refraction: [0.0, 0.0],
            refraction_distance: [0.0, 0.0],
            refraction_opacity: 0.0,
            blur_radius: 0.0,
            blur_opacity: [0.0; 4],
            blur_distance: [0.0; 4],
            blur_fill_radius: 0.0,
            blur_fill: [0.0; 3],
            face: ToneMatrix {
                white: 1.0,
                black: 0.0,
                saturation: 1.0,
                fill: [1.0, 1.0, 1.0, 0.2],
            },
            face_rows: None,
            face_max_luma: 1.0,
            face_opacity: 1.0,
            shadow: ToneMatrix {
                white: 0.0,
                black: 0.0,
                saturation: 0.0,
                fill: [0.0; 4],
            },
            shadow_opacity: 0.0,
            shadow_radius: 0.0,
            shadow_offset: 0.0,
            ring: [0.0; 5],
            highlight: [0.0; 6],
            clamp: 0.0,
            vibrant: [[0.0; 5]; 4],
        };
        let command = LiquidGlassCommand {
            material,
            elements: Vec::new(),
            smoothness: 0.0,
            pixels_per_point: 3.0,
            opacity: 1.0,
            dark: false,
        };
        assert_eq!(
            command.sample_region(),
            Some(SampleRegion::uniform_padding_local(Px(14)))
        );
    }

    #[test]
    fn draw_region_uses_asymmetric_shadow_and_ring_padding() {
        let material = LiquidGlassMaterial {
            margin: 16.0,
            field_extent: 4.0,
            inner_refraction: [0.0, 0.0],
            outer_refraction: [0.0, 0.0],
            refraction_distance: [0.0, 0.0],
            refraction_opacity: 0.0,
            blur_radius: 0.0,
            blur_opacity: [0.0; 4],
            blur_distance: [0.0; 4],
            blur_fill_radius: 0.0,
            blur_fill: [0.0; 3],
            face: ToneMatrix {
                white: 1.0,
                black: 0.0,
                saturation: 1.0,
                fill: [1.0, 1.0, 1.0, 0.2],
            },
            face_rows: None,
            face_max_luma: 1.0,
            face_opacity: 1.0,
            shadow: ToneMatrix {
                white: 0.0,
                black: 0.0,
                saturation: 0.0,
                fill: [0.0; 4],
            },
            shadow_opacity: 0.1,
            shadow_radius: 4.0,
            shadow_offset: 8.0,
            ring: [8.0, 4.0, 5.0, 0.1, 1.0],
            highlight: [0.0; 6],
            clamp: 0.0,
            vibrant: [[0.0; 5]; 4],
        };
        let command = LiquidGlassCommand {
            material,
            elements: Vec::new(),
            smoothness: 0.0,
            pixels_per_point: 3.0,
            opacity: 1.0,
            dark: false,
        };
        assert_eq!(
            command.draw_region(),
            DrawRegion::PaddedLocal(PaddingRect {
                top: Px(12),
                right: Px(12),
                bottom: Px(36),
                left: Px(12),
            })
        );

        let mut no_outer_padding = command;
        no_outer_padding.material.shadow_opacity = 0.0;
        no_outer_padding.material.ring[4] = 1.0;
        assert_eq!(
            no_outer_padding.draw_region(),
            DrawRegion::PaddedLocal(PaddingRect::uniform(Px(12)))
        );
    }

    #[test]
    fn draw_region_uses_tight_smooth_union_outer_padding() {
        let material = LiquidGlassMaterial {
            margin: 16.0,
            field_extent: 4.0,
            inner_refraction: [0.0, 0.0],
            outer_refraction: [0.0, 0.0],
            refraction_distance: [0.0, 0.0],
            refraction_opacity: 0.0,
            blur_radius: 0.0,
            blur_opacity: [0.0; 4],
            blur_distance: [0.0; 4],
            blur_fill_radius: 0.0,
            blur_fill: [0.0; 3],
            face: ToneMatrix {
                white: 1.0,
                black: 0.0,
                saturation: 1.0,
                fill: [1.0, 1.0, 1.0, 0.2],
            },
            face_rows: None,
            face_max_luma: 1.0,
            face_opacity: 1.0,
            shadow: ToneMatrix {
                white: 0.0,
                black: 0.0,
                saturation: 0.0,
                fill: [0.0; 4],
            },
            shadow_opacity: 0.0,
            shadow_radius: 0.0,
            shadow_offset: 0.0,
            ring: [0.0; 5],
            highlight: [0.0; 6],
            clamp: 0.0,
            vibrant: [[0.0; 5]; 4],
        };
        let element = LiquidGlassElement {
            x: 0.0,
            y: 0.0,
            width: 40.0,
            height: 40.0,
            radius: 10.0,
            tint: [0.0; 4],
        };
        let single = LiquidGlassCommand {
            material,
            elements: vec![element],
            smoothness: 20.0,
            pixels_per_point: 3.0,
            opacity: 1.0,
            dark: false,
        };
        assert_eq!(single.draw_padding(), [4.0, 4.0, 4.0, 4.0]);

        let multi = LiquidGlassCommand {
            elements: vec![element, element],
            ..single
        };
        assert_eq!(multi.draw_padding(), [9.0, 9.0, 9.0, 9.0]);
    }
}
