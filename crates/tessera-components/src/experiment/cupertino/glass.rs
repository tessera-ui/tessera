//! Liquid glass material that refracts, blurs, and tones its backdrop.
//!
//! ## Usage
//!
//! Use as a translucent background for floating controls, panels, and toolbars.

use std::f32::consts::FRAC_PI_2;

use tessera_foundation::modifier::{
    ClickableArgs, InteractionState, ModifierExt as _, SemanticsArgs,
};
use tessera_ui::{
    Callback, Color, ComputedData, Constraint, Dp, FocusRequester, LayoutResult, MeasurementError,
    Modifier, Px, PxPosition, RenderSlot,
    accesskit::Role,
    launch,
    layout::{MeasureScope, Stack, layout},
    modifier::ModifierCapabilityExt as _,
    remember, tessera, use_context, visual_layer,
};

use crate::{
    animation::{Animatable, SpringMotion, animate_to},
    padding_utils::remove_padding_from_constraint,
    pipelines::liquid_glass::{
        LiquidGlassCommand, LiquidGlassElement, LiquidGlassMaterial, ToneMatrix,
    },
};

use super::{
    glass_group::{GlassGroupChildConfig, GlassGroupChildData, GlassGroupContext},
    motion::{GLASS_PRESS_SPRING, mix},
    theme::{Appearance, CupertinoTheme, LiquidGlassPreference},
};

/// Selects how the glass filters its backdrop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassMaterial {
    /// Frosted glass for controls and surfaces that need stronger separation.
    #[default]
    Regular,
    /// More transparent glass that retains more of the backdrop's color and contrast.
    Clear,
}

/// Selects the glass material's light or dark treatment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GlassAppearance {
    /// A brighter glass surface for use with dark content.
    #[default]
    Light,
    /// A darker glass surface for use with light content.
    Dark,
}

impl From<Appearance> for GlassAppearance {
    fn from(appearance: Appearance) -> Self {
        match appearance {
            Appearance::Light => Self::Light,
            Appearance::Dark => Self::Dark,
        }
    }
}

impl From<GlassAppearance> for Appearance {
    fn from(appearance: GlassAppearance) -> Self {
        match appearance {
            GlassAppearance::Light => Self::Light,
            GlassAppearance::Dark => Self::Dark,
        }
    }
}

fn linear_to_srgb_channel(channel: f32) -> f32 {
    let c = channel.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

pub(super) fn color_to_srgba(color: Color) -> [f32; 4] {
    [
        linear_to_srgb_channel(color.r),
        linear_to_srgb_channel(color.g),
        linear_to_srgb_channel(color.b),
        color.a.clamp(0.0, 1.0),
    ]
}

/// Resolved Liquid Glass treatment for the current frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GlassTreatment {
    pub tint_amount: f32,
    pub reduce_transparency: bool,
}

impl Default for GlassTreatment {
    fn default() -> Self {
        Self {
            tint_amount: LiquidGlassPreference::DEFAULT_TINT_AMOUNT,
            reduce_transparency: false,
        }
    }
}

pub(super) fn resolve_glass_treatment(preference: Option<LiquidGlassPreference>) -> GlassTreatment {
    let preference = preference.unwrap_or_default();
    GlassTreatment {
        tint_amount: preference.resolve_tint_amount(),
        reduce_transparency: preference.resolve_reduce_transparency(),
    }
}

fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_array<const N: usize>(a: [f32; N], b: [f32; N], t: f32) -> [f32; N] {
    std::array::from_fn(|i| lerp_f32(a[i], b[i], t))
}

fn lerp_tone_matrix(a: ToneMatrix, b: ToneMatrix, t: f32) -> ToneMatrix {
    ToneMatrix {
        white: lerp_f32(a.white, b.white, t),
        black: lerp_f32(a.black, b.black, t),
        saturation: lerp_f32(a.saturation, b.saturation, t),
        fill: lerp_array(a.fill, b.fill, t),
    }
}

fn lerp_material(a: LiquidGlassMaterial, b: LiquidGlassMaterial, t: f32) -> LiquidGlassMaterial {
    LiquidGlassMaterial {
        margin: lerp_f32(a.margin, b.margin, t),
        field_extent: lerp_f32(a.field_extent, b.field_extent, t),
        inner_refraction: lerp_array(a.inner_refraction, b.inner_refraction, t),
        outer_refraction: lerp_array(a.outer_refraction, b.outer_refraction, t),
        refraction_distance: lerp_array(a.refraction_distance, b.refraction_distance, t),
        refraction_opacity: lerp_f32(a.refraction_opacity, b.refraction_opacity, t),
        blur_radius: lerp_f32(a.blur_radius, b.blur_radius, t),
        blur_opacity: lerp_array(a.blur_opacity, b.blur_opacity, t),
        blur_distance: lerp_array(a.blur_distance, b.blur_distance, t),
        blur_fill_radius: lerp_f32(a.blur_fill_radius, b.blur_fill_radius, t),
        blur_fill: lerp_array(a.blur_fill, b.blur_fill, t),
        face: lerp_tone_matrix(a.face, b.face, t),
        face_rows: None,
        face_max_luma: lerp_f32(a.face_max_luma, b.face_max_luma, t),
        face_opacity: lerp_f32(a.face_opacity, b.face_opacity, t),
        shadow: lerp_tone_matrix(a.shadow, b.shadow, t),
        shadow_opacity: lerp_f32(a.shadow_opacity, b.shadow_opacity, t),
        shadow_radius: lerp_f32(a.shadow_radius, b.shadow_radius, t),
        shadow_offset: lerp_f32(a.shadow_offset, b.shadow_offset, t),
        ring: lerp_array(a.ring, b.ring, t),
        highlight: lerp_array(a.highlight, b.highlight, t),
        clamp: lerp_f32(a.clamp, b.clamp, t),
        vibrant: std::array::from_fn(|row| lerp_array(a.vibrant[row], b.vibrant[row], t)),
    }
}

fn reduced_transparency_optics(appearance: GlassAppearance) -> LiquidGlassMaterial {
    let dark = appearance == GlassAppearance::Dark;
    LiquidGlassMaterial {
        margin: 1.0,
        field_extent: 4.0,
        inner_refraction: [0.0, 0.0],
        outer_refraction: [0.0, 0.0],
        refraction_distance: [-1.0, 0.0],
        refraction_opacity: 0.0,
        blur_radius: 0.0,
        blur_opacity: [0.0; 4],
        blur_distance: [-1.0, 0.0, 0.0, 0.0],
        blur_fill_radius: 0.0,
        blur_fill: [0.0; 3],
        face: if dark {
            ToneMatrix {
                white: 1.0,
                black: 0.0,
                saturation: 1.0,
                fill: [0.16, 0.16, 0.18, 0.96],
            }
        } else {
            ToneMatrix {
                white: 1.0,
                black: 0.0,
                saturation: 1.0,
                fill: [0.96, 0.96, 0.97, 0.96],
            }
        },
        face_rows: None,
        face_max_luma: 1.0,
        face_opacity: 1.0,
        shadow: ToneMatrix {
            white: 1.0,
            black: 0.0,
            saturation: 1.0,
            fill: [0.0, 0.0, 0.0, 0.3],
        },
        shadow_opacity: 0.08,
        shadow_radius: 4.0,
        shadow_offset: 6.0,
        ring: [0.0, 1.0, 1.0, 0.18, 1.0],
        highlight: [
            FRAC_PI_2,
            1.0,
            if dark { 1.308_997 } else { 1.850_049 },
            0.15,
            -1.0,
            -0.25,
        ],
        clamp: if dark { 1.308_311 } else { 1.069_61 },
        vibrant: [[0.0; 5]; 4],
    }
}

impl GlassMaterial {
    #[cfg(test)]
    pub(crate) fn optics(self, appearance: GlassAppearance) -> LiquidGlassMaterial {
        self.optics_with_treatment(appearance, GlassTreatment::default())
    }

    pub(super) fn optics_with_treatment(
        self,
        appearance: GlassAppearance,
        treatment: GlassTreatment,
    ) -> LiquidGlassMaterial {
        if treatment.reduce_transparency {
            return reduced_transparency_optics(appearance);
        }
        let baseline = self.optics_baseline(appearance);
        let t = treatment.tint_amount.clamp(0.0, 1.0);
        if (t - 0.5).abs() <= f32::EPSILON {
            return baseline;
        }
        if t < 0.5 {
            lerp_material(self.optics_clear_end(appearance), baseline, t * 2.0)
        } else {
            lerp_material(
                baseline,
                self.optics_tinted_end(appearance),
                (t - 0.5) * 2.0,
            )
        }
    }

    fn optics_baseline(self, appearance: GlassAppearance) -> LiquidGlassMaterial {
        match self {
            Self::Regular => {
                let dark = appearance == GlassAppearance::Dark;
                LiquidGlassMaterial {
                    margin: 16.0,
                    field_extent: 8.890_358,
                    inner_refraction: [-20.0, 10.0],
                    outer_refraction: [16.0, 16.0],
                    refraction_distance: [-1.0, 0.0],
                    refraction_opacity: 0.6,
                    blur_radius: 5.0,
                    blur_opacity: [0.0, 0.0, 0.5, 1.0],
                    blur_distance: [-20.0, -1.0, 0.0, 0.0],
                    blur_fill_radius: 8.0,
                    blur_fill: if dark {
                        [0.9, 0.0, 0.5]
                    } else {
                        [0.0, 0.9, 0.5]
                    },
                    face: if dark {
                        ToneMatrix {
                            white: 1.125,
                            black: 0.125,
                            saturation: 1.3,
                            fill: [0.0; 4],
                        }
                    } else {
                        ToneMatrix {
                            white: 1.03,
                            black: 0.4,
                            saturation: 1.2,
                            fill: [1.0, 1.0, 1.0, 0.2],
                        }
                    },
                    face_rows: None,
                    face_max_luma: if dark { 0.6 } else { 0.94 },
                    face_opacity: 1.0,
                    shadow: ToneMatrix {
                        white: 1.0,
                        black: 0.0,
                        saturation: 1.0,
                        fill: [0.0, 0.0, 0.0, 0.3],
                    },
                    shadow_opacity: 0.04,
                    shadow_radius: 4.0,
                    shadow_offset: 8.0,
                    ring: [8.0, 4.0, 5.0, 0.06, 1.0],
                    highlight: [
                        FRAC_PI_2,
                        1.0,
                        if dark { 1.308_997 } else { 1.850_049 },
                        0.4,
                        -1.0,
                        -0.25,
                    ],
                    clamp: if dark { 1.308_311 } else { 1.069_61 },
                    vibrant: [
                        [1.1202, -0.1894, -0.019, 0.0, 0.1471],
                        [-0.0563, 0.9871, -0.0191, 0.0, 0.1471],
                        [-0.0563, -0.1893, 1.1574, 0.0, 0.1471],
                        [0.0, 0.0, 0.0, 1.0, 0.0],
                    ],
                }
            }
            Self::Clear => LiquidGlassMaterial {
                margin: 1.0,
                field_extent: 2.0,
                inner_refraction: [-26.0, 14.4],
                outer_refraction: [8.0, 5.0],
                refraction_distance: [-1.0, 0.0],
                refraction_opacity: 0.0,
                blur_radius: 0.75,
                blur_opacity: [1.0, 0.5, 0.5, 1.0],
                blur_distance: [-20.0, -1.0, 0.0, 0.0],
                blur_fill_radius: 0.0,
                blur_fill: [0.0; 3],
                face: ToneMatrix {
                    white: 1.08,
                    black: 0.125,
                    saturation: 1.06,
                    fill: [1.0, 1.0, 1.0, 0.0],
                },
                face_rows: None,
                face_max_luma: 1.0,
                face_opacity: 1.0,
                shadow: ToneMatrix {
                    white: 1.0,
                    black: 0.0,
                    saturation: 1.2,
                    fill: [0.0, 0.0, 0.0, 0.1],
                },
                shadow_opacity: 0.0,
                shadow_radius: 0.0,
                shadow_offset: 8.0,
                ring: [0.0; 5],
                highlight: [FRAC_PI_2, 1.0, 1.308_997, 0.4, -1.0, -0.25],
                clamp: 1.191_748,
                vibrant: [
                    [1.3192, -0.0478, -0.0047, 0.0, 0.2],
                    [-0.0142, 1.2856, -0.0048, 0.0, 0.2],
                    [-0.0142, -0.0476, 1.3285, 0.0, 0.2],
                    [0.0, 0.0, 0.0, 1.0, 0.0],
                ],
            },
        }
    }

    fn optics_clear_end(self, appearance: GlassAppearance) -> LiquidGlassMaterial {
        let mut material = self.optics_baseline(appearance);
        let dark = appearance == GlassAppearance::Dark;
        match self {
            Self::Regular => {
                material.blur_radius = 2.5;
                material.blur_fill_radius = 3.5;
                material.blur_fill = if dark {
                    [0.45, 0.0, 0.18]
                } else {
                    [0.0, 0.45, 0.18]
                };
                material.face = if dark {
                    ToneMatrix {
                        white: 1.08,
                        black: 0.05,
                        saturation: 1.15,
                        fill: [0.0; 4],
                    }
                } else {
                    ToneMatrix {
                        white: 1.02,
                        black: 0.14,
                        saturation: 1.12,
                        fill: [1.0, 1.0, 1.0, 0.04],
                    }
                };
                material.face_max_luma = if dark { 0.82 } else { 0.98 };
                material.shadow_opacity = 0.03;
                material.ring = [8.0, 4.0, 5.0, 0.04, 1.0];
            }
            Self::Clear => {
                material.blur_radius = 0.35;
                material.face = ToneMatrix {
                    white: 1.04,
                    black: 0.05,
                    saturation: 1.03,
                    fill: [1.0, 1.0, 1.0, 0.0],
                };
                material.face_max_luma = 1.0;
            }
        }
        material
    }

    fn optics_tinted_end(self, appearance: GlassAppearance) -> LiquidGlassMaterial {
        let mut material = self.optics_baseline(appearance);
        let dark = appearance == GlassAppearance::Dark;
        match self {
            Self::Regular => {
                material.refraction_opacity = 0.25;
                material.blur_radius = 14.0;
                material.blur_opacity = [0.75, 0.75, 0.85, 1.0];
                material.blur_fill_radius = 16.0;
                material.blur_fill = if dark {
                    [0.95, 0.0, 0.88]
                } else {
                    [0.0, 0.95, 0.88]
                };
                material.face = if dark {
                    ToneMatrix {
                        white: 0.92,
                        black: 0.06,
                        saturation: 1.10,
                        fill: [0.10, 0.10, 0.12, 0.70],
                    }
                } else {
                    ToneMatrix {
                        white: 1.02,
                        black: 0.62,
                        saturation: 1.08,
                        fill: [0.97, 0.97, 0.98, 0.68],
                    }
                };
                material.face_max_luma = if dark { 0.45 } else { 0.98 };
                material.shadow_opacity = 0.08;
                material.ring = [8.0, 4.0, 5.0, 0.14, 1.0];
            }
            Self::Clear => {
                material.margin = 16.0;
                material.field_extent = 8.890_358;
                material.blur_radius = 12.0;
                material.blur_opacity = [1.0, 0.75, 0.85, 1.0];
                material.blur_fill_radius = 14.0;
                material.blur_fill = if dark {
                    [0.70, 0.0, 0.72]
                } else {
                    [0.0, 0.70, 0.72]
                };
                material.face = if dark {
                    ToneMatrix {
                        white: 0.96,
                        black: 0.08,
                        saturation: 1.08,
                        fill: [0.10, 0.10, 0.12, 0.56],
                    }
                } else {
                    ToneMatrix {
                        white: 1.03,
                        black: 0.45,
                        saturation: 1.05,
                        fill: [0.97, 0.97, 0.98, 0.52],
                    }
                };
                material.face_max_luma = if dark { 0.55 } else { 0.97 };
                material.shadow_opacity = 0.04;
                material.ring = [8.0, 4.0, 5.0, 0.10, 1.0];
            }
        }
        material
    }

    #[cfg(test)]
    pub(crate) fn with_tint(
        self,
        appearance: GlassAppearance,
        tint: Option<Color>,
    ) -> LiquidGlassMaterial {
        let mut base = self.optics(appearance);
        let Some(color) = tint else {
            return base;
        };
        let [tr, tg, tb, ta] = color_to_srgba(color);
        if ta <= 0.0 {
            return base;
        }
        let t = [tr, tg, tb];
        let untinted = base.face.rows();
        base.face_max_luma = base.face_max_luma + (1.0 - base.face_max_luma) * ta;
        const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
        let rows = std::array::from_fn(|i| {
            let u = untinted[i].to_array();
            let tinted = match appearance {
                GlassAppearance::Light => [
                    0.14 * t[i] * LUMA[0],
                    0.14 * t[i] * LUMA[1],
                    0.14 * t[i] * LUMA[2],
                    0.84 * t[i],
                ],
                GlassAppearance::Dark => [
                    if i == 0 { 0.14 } else { 0.0 },
                    if i == 1 { 0.14 } else { 0.0 },
                    if i == 2 { 0.14 } else { 0.0 },
                    0.96 * t[i],
                ],
            };
            std::array::from_fn(|j| u[j] + (tinted[j] - u[j]) * ta)
        });
        base.face_rows = Some(rows);
        base
    }
}

/// # glass
///
/// Renders a liquid glass surface that refracts, blurs, and tones its backdrop.
///
/// ## Usage
///
/// Place floating controls, panels, or toolbars over rich content.
///
/// ## Parameters
///
/// - `material` — backdrop treatment; defaults to [`GlassMaterial::Regular`].
/// - `appearance` — light or dark treatment; defaults to an enclosing [`CupertinoTheme`] or light.
/// - `tint` — optional translucent surface tint blended into the glass face while keeping
///   refraction, blur, and highlights.
/// - `corner_radius` — corner radius of the continuous-corner shape; defaults to a capsule.
/// - `modifier` — modifier chain applied to the glass.
/// - `padding` — inner padding around the child.
/// - `on_click` — optional click callback.
/// - `block_input` — stops pointer input from reaching content beneath the glass.
/// - `accessibility_role` — optional accessibility role.
/// - `accessibility_label` — optional accessibility label.
/// - `accessibility_description` — optional accessibility description.
/// - `accessibility_focusable` — makes the glass focusable for assistive technologies.
/// - `child` — content drawn on the glass.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     glass::{GlassMaterial, glass},
///     text::text,
/// };
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn status_pill() {
///     glass().material(GlassMaterial::Clear).child(|| {
///         text("Content on glass");
///     });
/// }
/// ```
#[tessera]
pub fn glass(
    material: Option<GlassMaterial>,
    appearance: Option<GlassAppearance>,
    tint: Option<Color>,
    corner_radius: Option<Dp>,
    modifier: Option<Modifier>,
    padding: Option<Dp>,
    on_click: Option<Callback>,
    block_input: Option<bool>,
    accessibility_role: Option<Role>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
    accessibility_focusable: Option<bool>,
    child: Option<RenderSlot>,
) {
    let appearance = match appearance {
        Some(appearance) => appearance,
        None => match use_context::<CupertinoTheme>() {
            Some(theme) => GlassAppearance::from(theme.get().appearance),
            None => GlassAppearance::Light,
        },
    };
    let block_input = block_input.unwrap_or(false);
    let accessibility_focusable = accessibility_focusable.unwrap_or(false);
    let focus_requester = remember(FocusRequester::new).get();
    let role = accessibility_role.or_else(|| accessibility_focusable.then_some(Role::Button));
    let mut modifier = modifier.unwrap_or_default();
    let mut resolved_tint = tint;
    let mut press_t = 0.0f32;
    let is_clickable = on_click.is_some();
    if let Some(on_click) = on_click {
        let interaction = remember(InteractionState::new);
        let pressed = interaction.with(InteractionState::is_pressed);
        let press_motion = remember(|| {
            SpringMotion::new(Animatable::spring(
                if pressed { 1.0 } else { 0.0 },
                GLASS_PRESS_SPRING.0,
                GLASS_PRESS_SPRING.1,
            ))
        });
        launch(
            pressed,
            animate_to(press_motion, if pressed { 1.0 } else { 0.0 }),
        );
        press_t = press_motion.with(SpringMotion::value);
        let tint_t = press_t.clamp(0.0, 1.0);
        if tint_t > 0.0 {
            let dark = appearance == GlassAppearance::Dark;
            let press_color = Color::WHITE.with_alpha(if dark { 0.20 } else { 0.26 });
            resolved_tint = Some(match tint {
                Some(base) => mix(base, mix(base, Color::WHITE, 0.20), tint_t),
                None => press_color.with_alpha(press_color.a * tint_t),
            });
        }
        modifier = modifier.clickable(ClickableArgs {
            on_click,
            block_input,
            role,
            label: accessibility_label,
            description: accessibility_description,
            focus_requester: Some(focus_requester),
            interaction_state: Some(interaction),
            ..Default::default()
        });
    } else {
        if block_input {
            modifier = modifier.block_touch_propagation();
        }
        if role.is_some() || accessibility_label.is_some() || accessibility_description.is_some() {
            let args = SemanticsArgs {
                role,
                label: accessibility_label,
                description: accessibility_description,
                focusable: accessibility_focusable,
                ..Default::default()
            };
            modifier = if role == Some(Role::Button) {
                modifier.clear_and_set_semantics(args)
            } else {
                modifier.semantics(args)
            };
        }
    }
    let in_glass_group = use_context::<GlassGroupContext>().is_some();
    if in_glass_group {
        modifier = modifier.push_parent_data(GlassGroupChildData(GlassGroupChildConfig {
            tint: resolved_tint,
            corner_radius,
        }));
    }
    let treatment =
        resolve_glass_treatment(use_context::<LiquidGlassPreference>().map(|ctx| ctx.get()));
    let policy = GlassLayout {
        material: material.unwrap_or_default(),
        appearance,
        treatment,
        tint: resolved_tint,
        corner_radius,
        padding: padding.unwrap_or(Dp(0.0)),
        draw_glass: !in_glass_group,
    };
    if is_clickable && !in_glass_group {
        let scale = (1.0 + 0.10 * press_t).max(0.5);
        layout(Stack).modifier(modifier).child(move || {
            visual_layer()
                .scale(scale)
                .pivot([0.5, 0.5])
                .child(move || {
                    layout(policy).draw(policy).child(move || {
                        if let Some(child) = child.as_ref() {
                            child.render();
                        }
                    });
                });
        });
    } else {
        layout(policy)
            .modifier(modifier)
            .draw(policy)
            .child(move || {
                if let Some(child) = child.as_ref() {
                    child.render();
                }
            });
    }
}

#[derive(Clone, Copy, PartialEq)]
struct GlassLayout {
    material: GlassMaterial,
    appearance: GlassAppearance,
    treatment: GlassTreatment,
    tint: Option<Color>,
    corner_radius: Option<Dp>,
    padding: Dp,
    draw_glass: bool,
}

impl tessera_ui::LayoutPolicy for GlassLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self.padding == other.padding
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other)
    }

    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let parent = *input.parent_constraint().as_ref();
        let inner = Constraint::new(
            remove_padding_from_constraint(parent.width, self.padding.into()),
            remove_padding_from_constraint(parent.height, self.padding.into()),
        );
        let content = match input.children().first() {
            Some(&child) => {
                let size = child.measure(input, &inner)?.size();
                let inset = self.padding.to_pixels_f32();
                result.place_child(child, PxPosition::from_f32_xy(inset, inset));
                size
            }
            None => ComputedData {
                width: Px(0),
                height: Px(0),
            },
        };
        let padding: Px = self.padding.into();
        Ok(result.with_size(ComputedData {
            width: parent.width.clamp(content.width + padding * 2),
            height: parent.height.clamp(content.height + padding * 2),
        }))
    }
}

impl tessera_ui::DrawModifierNode for GlassLayout {
    fn draw(
        &self,
        ctx: &mut tessera_ui::DrawModifierContext<'_, '_>,
        content: &mut dyn tessera_ui::DrawModifierContent,
    ) {
        if self.draw_glass {
            let scale = Dp(1.0).to_pixels_f32();
            let Some(size) = ctx.render_input.metadata_mut().computed_data() else {
                content.draw(ctx.render_input);
                return;
            };
            let (width, height) = (size.width.to_f32() / scale, size.height.to_f32() / scale);
            let command = LiquidGlassCommand {
                material: self
                    .material
                    .optics_with_treatment(self.appearance, self.treatment),
                elements: vec![LiquidGlassElement {
                    x: 0.0,
                    y: 0.0,
                    width,
                    height,
                    radius: self
                        .corner_radius
                        .map_or(width.min(height) * 0.5, |radius| radius.0 as f32),
                    tint: self.tint.map(color_to_srgba).unwrap_or([0.0; 4]),
                }],
                smoothness: 0.0,
                pixels_per_point: scale,
                opacity: 1.0,
                dark: self.appearance == GlassAppearance::Dark,
            };
            #[cfg(test)]
            super::glass_group::record_glass_command(&command);
            ctx.render_input
                .metadata_mut()
                .fragment_mut()
                .push_draw_command(command);
        }
        content.draw(ctx.render_input);
    }
}

/// Builds a standalone `GlassMaterial::Regular` draw command for popup and overlay panels.
pub(super) fn regular_surface_command(
    width: f32,
    height: f32,
    radius: f32,
    scale: f32,
    dark: bool,
    treatment: GlassTreatment,
) -> LiquidGlassCommand {
    let appearance = if dark {
        GlassAppearance::Dark
    } else {
        GlassAppearance::Light
    };
    LiquidGlassCommand {
        material: GlassMaterial::Regular.optics_with_treatment(appearance, treatment),
        elements: vec![LiquidGlassElement {
            x: 0.0,
            y: 0.0,
            width,
            height,
            radius,
            tint: [0.0; 4],
        }],
        smoothness: 0.0,
        pixels_per_point: scale,
        opacity: 1.0,
        dark,
    }
}

/// Active capsule pill material adapted for reduced transparency.
pub(super) fn recessed_pill_material_with_treatment(
    dark: bool,
    treatment: GlassTreatment,
) -> LiquidGlassMaterial {
    let face = if treatment.reduce_transparency {
        if dark {
            ToneMatrix {
                white: 1.0,
                black: 0.0,
                saturation: 1.0,
                fill: [0.28, 0.28, 0.31, 1.0],
            }
        } else {
            ToneMatrix {
                white: 1.0,
                black: 0.0,
                saturation: 1.0,
                fill: [0.87, 0.87, 0.90, 1.0],
            }
        }
    } else if dark {
        ToneMatrix {
            white: 0.914,
            black: -0.086,
            saturation: 1.12,
            fill: [0.0; 4],
        }
    } else {
        ToneMatrix {
            white: 0.922,
            black: -0.078,
            saturation: 1.04,
            fill: [0.0; 4],
        }
    };
    LiquidGlassMaterial {
        margin: 0.0,
        field_extent: 1.0,
        inner_refraction: [0.0, 0.0],
        outer_refraction: [0.0, 0.0],
        refraction_distance: [-1.0, 0.0],
        refraction_opacity: 0.0,
        blur_radius: 0.0,
        blur_opacity: [0.0; 4],
        blur_distance: [-1.0, 0.0, 0.0, 0.0],
        blur_fill_radius: 0.0,
        blur_fill: [0.0; 3],
        face,
        face_rows: None,
        face_max_luma: 1.0,
        face_opacity: 1.0,
        shadow: ToneMatrix {
            white: 1.0,
            black: 0.0,
            saturation: 1.0,
            fill: [0.0; 4],
        },
        shadow_opacity: 0.0,
        shadow_radius: 0.0,
        shadow_offset: 0.0,
        ring: [0.0; 5],
        highlight: [0.0; 6],
        clamp: 1.0,
        vibrant: [[0.0; 5]; 4],
    }
}
