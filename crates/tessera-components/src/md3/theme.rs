//! Material theme primitives for color, typography, and shape.
//!
//! ## Usage
//!
//! Provide app-wide defaults for Material components.

use tessera_ui::{CallbackWith, Color, Dp, RenderSlot, provide_context, tessera};

use crate::{
    pipelines::text::pipeline::TextFormat,
    shape_def::{RoundedCorner, Shape},
};

mod color_scheme;

const DEFAULT_SEED_ARGB: u32 = 0xFF6750A4;

/// Ambient content color used by text and icons when no explicit tint is
/// provided.
#[derive(Clone, PartialEq, Copy, Debug)]
pub struct ContentColor {
    /// The current content color.
    pub current: Color,
}

impl Default for ContentColor {
    fn default() -> Self {
        ContentColor {
            current: Color::BLACK,
        }
    }
}

/// Standard Material 3 alpha values used for state layers and disabled content.
pub struct MaterialAlpha;

impl MaterialAlpha {
    /// Alpha for hover state layers.
    pub const HOVER: f32 = 0.08;
    /// Alpha for pressed state layers.
    pub const PRESSED: f32 = 0.1;
    /// Alpha for focused state layers.
    pub const FOCUSED: f32 = 0.1;
    /// Alpha for dragged state layers.
    pub const DRAGGED: f32 = 0.16;
    /// Alpha for disabled containers (e.g., filled controls).
    pub const DISABLED_CONTAINER: f32 = 0.12;
    /// Alpha for disabled content (text/icons) placed on disabled containers.
    pub const DISABLED_CONTENT: f32 = 0.38;
}

/// Colors used for text selection highlights and handles.
#[derive(Clone, PartialEq, Copy, Debug)]
pub struct TextSelectionColors {
    /// Color of the selection handle (when rendered).
    pub handle: Color,
    /// Background color of the selection highlight.
    pub background: Color,
}

impl TextSelectionColors {
    /// Creates selection colors based on the current Material scheme.
    pub fn from_scheme(scheme: &MaterialColorScheme) -> Self {
        Self {
            handle: scheme.primary,
            background: scheme.primary.with_alpha(0.35),
        }
    }
}

/// Returns the matching content color for a background color in the scheme.
///
/// When the background color does not match a known scheme color, this returns
/// `None`.
pub fn content_color_for(background: Color, scheme: &MaterialColorScheme) -> Option<Color> {
    scheme.content_color_for(background)
}

/// Font family, metrics, weight, and tracking for a single text style.
#[derive(Clone, PartialEq, Copy, Debug)]
pub struct TextStyle {
    /// Font size in density-independent pixels (dp).
    pub font_size: Dp,
    /// Optional line height override in density-independent pixels (dp).
    pub line_height: Option<Dp>,
    /// CSS-compatible font weight, from 1 to 1000.
    pub font_weight: u16,
    /// Extra spacing between letters in density-independent pixels.
    pub letter_spacing: Dp,
    /// Optional named font family; `None` uses the default sans-serif family.
    pub font_family: Option<&'static str>,
}

impl From<TextStyle> for TextFormat {
    fn from(style: TextStyle) -> Self {
        Self::new(
            style.font_size,
            style.line_height.unwrap_or(style.font_size),
            style.font_weight,
            style.letter_spacing,
            style.font_family,
        )
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_size: Dp(16.0),
            line_height: Some(Dp(24.0)),
            font_weight: 400,
            letter_spacing: Dp(0.0),
            font_family: None,
        }
    }
}

/// Material typography scale used by components to resolve default text styles.
#[derive(Clone, PartialEq, Copy, Debug)]
pub struct MaterialTypography {
    /// Large display text.
    pub display_large: TextStyle,
    /// Medium display text.
    pub display_medium: TextStyle,
    /// Small display text.
    pub display_small: TextStyle,
    /// Large headline text.
    pub headline_large: TextStyle,
    /// Medium headline text.
    pub headline_medium: TextStyle,
    /// Small headline text.
    pub headline_small: TextStyle,
    /// Large title text.
    pub title_large: TextStyle,
    /// Medium title text.
    pub title_medium: TextStyle,
    /// Small title text.
    pub title_small: TextStyle,
    /// Large body text.
    pub body_large: TextStyle,
    /// Medium body text.
    pub body_medium: TextStyle,
    /// Small body text.
    pub body_small: TextStyle,
    /// Large label text.
    pub label_large: TextStyle,
    /// Medium label text.
    pub label_medium: TextStyle,
    /// Small label text.
    pub label_small: TextStyle,
}

impl Default for MaterialTypography {
    fn default() -> Self {
        Self {
            display_large: TextStyle {
                font_size: Dp(57.0),
                line_height: Some(Dp(64.0)),
                font_weight: 400,
                letter_spacing: Dp(-0.2),
                font_family: None,
            },
            display_medium: TextStyle {
                font_size: Dp(45.0),
                line_height: Some(Dp(52.0)),
                font_weight: 400,
                letter_spacing: Dp(0.0),
                font_family: None,
            },
            display_small: TextStyle {
                font_size: Dp(36.0),
                line_height: Some(Dp(44.0)),
                font_weight: 400,
                letter_spacing: Dp(0.0),
                font_family: None,
            },
            headline_large: TextStyle {
                font_size: Dp(32.0),
                line_height: Some(Dp(40.0)),
                font_weight: 400,
                letter_spacing: Dp(0.0),
                font_family: None,
            },
            headline_medium: TextStyle {
                font_size: Dp(28.0),
                line_height: Some(Dp(36.0)),
                font_weight: 400,
                letter_spacing: Dp(0.0),
                font_family: None,
            },
            headline_small: TextStyle {
                font_size: Dp(24.0),
                line_height: Some(Dp(32.0)),
                font_weight: 400,
                letter_spacing: Dp(0.0),
                font_family: None,
            },
            title_large: TextStyle {
                font_size: Dp(22.0),
                line_height: Some(Dp(28.0)),
                font_weight: 400,
                letter_spacing: Dp(0.0),
                font_family: None,
            },
            title_medium: TextStyle {
                font_size: Dp(16.0),
                line_height: Some(Dp(24.0)),
                font_weight: 500,
                letter_spacing: Dp(0.2),
                font_family: None,
            },
            title_small: TextStyle {
                font_size: Dp(14.0),
                line_height: Some(Dp(20.0)),
                font_weight: 500,
                letter_spacing: Dp(0.1),
                font_family: None,
            },
            body_large: TextStyle {
                font_size: Dp(16.0),
                line_height: Some(Dp(24.0)),
                font_weight: 400,
                letter_spacing: Dp(0.5),
                font_family: None,
            },
            body_medium: TextStyle {
                font_size: Dp(14.0),
                line_height: Some(Dp(20.0)),
                font_weight: 400,
                letter_spacing: Dp(0.2),
                font_family: None,
            },
            body_small: TextStyle {
                font_size: Dp(12.0),
                line_height: Some(Dp(16.0)),
                font_weight: 400,
                letter_spacing: Dp(0.4),
                font_family: None,
            },
            label_large: TextStyle {
                font_size: Dp(14.0),
                line_height: Some(Dp(20.0)),
                font_weight: 500,
                letter_spacing: Dp(0.1),
                font_family: None,
            },
            label_medium: TextStyle {
                font_size: Dp(12.0),
                line_height: Some(Dp(16.0)),
                font_weight: 500,
                letter_spacing: Dp(0.5),
                font_family: None,
            },
            label_small: TextStyle {
                font_size: Dp(11.0),
                line_height: Some(Dp(16.0)),
                font_weight: 500,
                letter_spacing: Dp(0.5),
                font_family: None,
            },
        }
    }
}

impl MaterialTypography {
    /// Returns the emphasized type scale with stronger weights and tracking.
    pub fn emphasized(&self) -> Self {
        let mut scale = *self;
        for style in [
            &mut scale.display_large,
            &mut scale.display_medium,
            &mut scale.display_small,
            &mut scale.headline_large,
            &mut scale.headline_medium,
            &mut scale.headline_small,
            &mut scale.title_large,
            &mut scale.body_large,
            &mut scale.body_medium,
            &mut scale.body_small,
        ] {
            style.font_weight = 500;
        }
        for style in [
            &mut scale.title_medium,
            &mut scale.title_small,
            &mut scale.label_large,
            &mut scale.label_medium,
            &mut scale.label_small,
        ] {
            style.font_weight = 700;
        }
        scale.display_large.letter_spacing = Dp(0.0);
        scale.body_large.letter_spacing = Dp(0.15);
        scale.body_medium.letter_spacing = Dp(0.25);
        scale.title_medium.letter_spacing = Dp(0.15);
        scale
    }
}

/// Material shape scale used by components to resolve default container shapes.
#[derive(Clone, PartialEq, Copy, Debug)]
pub struct MaterialShapes {
    /// Extra small container shape.
    pub extra_small: Shape,
    /// Small container shape.
    pub small: Shape,
    /// Medium container shape.
    pub medium: Shape,
    /// Large container shape.
    pub large: Shape,
    /// Increased large container shape for prominent medium-sized controls.
    pub large_increased: Shape,
    /// Extra large container shape.
    pub extra_large: Shape,
}

impl Default for MaterialShapes {
    fn default() -> Self {
        let rounded = |radius| {
            let corner = RoundedCorner::manual(Dp(radius), 2.0);
            Shape::RoundedRectangle {
                top_left: corner,
                top_right: corner,
                bottom_left: corner,
                bottom_right: corner,
            }
        };
        Self {
            extra_small: rounded(4.0),
            small: rounded(8.0),
            medium: rounded(12.0),
            large: rounded(16.0),
            large_increased: rounded(20.0),
            extra_large: rounded(28.0),
        }
    }
}

/// Material theme container holding the three primary Material 3 theme
/// primitives.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct MaterialTheme {
    /// Color scheme used by Material components.
    pub color_scheme: MaterialColorScheme,
    /// Typography scale used by text-based components.
    pub typography: MaterialTypography,
    /// Shape scale used by container components.
    pub shapes: MaterialShapes,
}

impl MaterialTheme {
    /// Create a theme from an explicit color scheme, using default typography
    /// and shapes.
    pub fn from_color_scheme(color_scheme: MaterialColorScheme) -> Self {
        Self {
            color_scheme,
            ..Self::default()
        }
    }

    /// Create a theme from a linear sRGB seed color.
    pub fn from_seed(seed: Color, is_dark: bool) -> Self {
        Self::from_color_scheme(scheme_from_seed(seed, is_dark))
    }
}

/// # material_theme
///
/// Provides a Material theme context (color scheme, typography, shapes) to
/// descendants.
///
/// ## Usage
///
/// Wrap your app (or a subtree) to configure defaults for Material components.
///
/// ## Parameters
///
/// - `theme` — optional theme producer for descendants.
/// - `child` — optional content rendered with the provided theme.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::{
///     text::text,
///     theme::{MaterialColorScheme, MaterialTheme, MaterialTypography, material_theme},
/// };
/// use tessera_ui::{Color, tessera};
///
/// #[tessera]
/// fn app() {
///     let scheme = MaterialColorScheme::light_from_seed(Color::from_rgb(0.4, 0.3, 0.6));
///     let typography = MaterialTypography::default();
///
///     material_theme()
///         .theme(move || MaterialTheme {
///             color_scheme: scheme.clone(),
///             typography,
///             ..MaterialTheme::default()
///         })
///         .child(|| text("Welcome"));
/// }
/// ```
#[tessera]
pub fn material_theme(theme: Option<CallbackWith<(), MaterialTheme>>, child: Option<RenderSlot>) {
    let theme = theme.unwrap_or_else(CallbackWith::default_value);
    let child = child.unwrap_or_else(RenderSlot::empty);
    provide_context(theme.call(()), move || child.render());
}

/// A Material Design color scheme, which can be light or dark,
/// produced from a seed color.
///
/// The default is a light Tonal Spot scheme using the 2025 color specification
/// and the sRGB seed `#6750A4`.
#[derive(Clone, PartialEq, Debug)]
pub struct MaterialColorScheme {
    /// Indicates if the scheme is dark mode (`true`) or light mode (`false`).
    pub is_dark: bool,
    /// The primary color of the scheme.
    pub primary: Color,
    /// Color used for content on top of `primary`.
    pub on_primary: Color,
    /// A container color for `primary`.
    pub primary_container: Color,
    /// Color used for content on top of `primary_container`.
    pub on_primary_container: Color,
    /// The secondary color of the scheme.
    pub secondary: Color,
    /// Color used for content on top of `secondary`.
    pub on_secondary: Color,
    /// A container color for `secondary`.
    pub secondary_container: Color,
    /// Color used for content on top of `secondary_container`.
    pub on_secondary_container: Color,
    /// The tertiary color of the scheme.
    pub tertiary: Color,
    /// Color used for content on top of `tertiary`.
    pub on_tertiary: Color,
    /// A container color for `tertiary`.
    pub tertiary_container: Color,
    /// Color used for content on top of `tertiary_container`.
    pub on_tertiary_container: Color,
    /// The error color of the scheme.
    pub error: Color,
    /// Color used for content on top of `error`.
    pub on_error: Color,
    /// A container color for `error`.
    pub error_container: Color,
    /// Color used for content on top of `error_container`.
    pub on_error_container: Color,
    /// The background color of the scheme.
    pub background: Color,
    /// Color used for content on top of `background`.
    pub on_background: Color,
    /// The surface color of the scheme.
    pub surface: Color,
    /// Color used for content on top of `surface`.
    pub on_surface: Color,
    /// A variant of the surface color.
    pub surface_variant: Color,
    /// Color used for content on top of `surface_variant`.
    pub on_surface_variant: Color,
    /// The outline color.
    pub outline: Color,
    /// A variant of the outline color.
    pub outline_variant: Color,
    /// The shadow color.
    pub shadow: Color,
    /// The scrim color.
    pub scrim: Color,
    /// Tint color used by tonal elevation overlays on surfaces.
    pub surface_tint: Color,
    /// Brighter surface color used by expressive surface roles.
    pub surface_bright: Color,
    /// Dimmer surface color used by expressive surface roles.
    pub surface_dim: Color,
    /// An inverse of the surface color.
    pub inverse_surface: Color,
    /// Color used for content on top of `inverse_surface`.
    pub inverse_on_surface: Color,
    /// An inverse of the primary color.
    pub inverse_primary: Color,
    /// A container color for surfaces.
    pub surface_container: Color,
    /// A high container color for surfaces.
    pub surface_container_high: Color,
    /// A low container color for surfaces.
    pub surface_container_highest: Color,
    /// A low container color for surfaces.
    pub surface_container_low: Color,
    /// A lowest container color for surfaces.
    pub surface_container_lowest: Color,
    /// Fixed primary color role that maintains the same tone in light/dark
    /// themes.
    pub primary_fixed: Color,
    /// Fixed primary dim color role that maintains the same tone in light/dark
    /// themes.
    pub primary_fixed_dim: Color,
    /// Content color used on `primary_fixed` and `primary_fixed_dim`.
    pub on_primary_fixed: Color,
    /// Lower-emphasis content color used on `primary_fixed` roles.
    pub on_primary_fixed_variant: Color,
    /// Fixed secondary color role that maintains the same tone in light/dark
    /// themes.
    pub secondary_fixed: Color,
    /// Fixed secondary dim color role that maintains the same tone in
    /// light/dark themes.
    pub secondary_fixed_dim: Color,
    /// Content color used on `secondary_fixed` and `secondary_fixed_dim`.
    pub on_secondary_fixed: Color,
    /// Lower-emphasis content color used on `secondary_fixed` roles.
    pub on_secondary_fixed_variant: Color,
    /// Fixed tertiary color role that maintains the same tone in light/dark
    /// themes.
    pub tertiary_fixed: Color,
    /// Fixed tertiary dim color role that maintains the same tone in light/dark
    /// themes.
    pub tertiary_fixed_dim: Color,
    /// Content color used on `tertiary_fixed` and `tertiary_fixed_dim`.
    pub on_tertiary_fixed: Color,
    /// Lower-emphasis content color used on `tertiary_fixed` roles.
    pub on_tertiary_fixed_variant: Color,
}

impl MaterialColorScheme {
    /// Generates a light color scheme derived from a linear sRGB seed color.
    pub fn light_from_seed(seed: Color) -> Self {
        scheme_from_seed(seed, false)
    }

    /// Generates a dark color scheme derived from a linear sRGB seed color.
    pub fn dark_from_seed(seed: Color) -> Self {
        scheme_from_seed(seed, true)
    }

    /// Returns the matching content color for a background color in this
    /// scheme.
    ///
    /// When the background color does not match a known scheme color, this
    /// returns `None`.
    pub fn content_color_for(&self, background: Color) -> Option<Color> {
        if background == self.primary {
            Some(self.on_primary)
        } else if background == self.secondary {
            Some(self.on_secondary)
        } else if background == self.tertiary {
            Some(self.on_tertiary)
        } else if background == self.background {
            Some(self.on_background)
        } else if background == self.error {
            Some(self.on_error)
        } else if background == self.primary_container {
            Some(self.on_primary_container)
        } else if background == self.secondary_container {
            Some(self.on_secondary_container)
        } else if background == self.tertiary_container {
            Some(self.on_tertiary_container)
        } else if background == self.error_container {
            Some(self.on_error_container)
        } else if background == self.inverse_surface {
            Some(self.inverse_on_surface)
        } else if background == self.surface {
            Some(self.on_surface)
        } else if background == self.surface_variant {
            Some(self.on_surface_variant)
        } else if background == self.surface_bright
            || background == self.surface_container
            || background == self.surface_container_high
            || background == self.surface_container_highest
            || background == self.surface_container_low
            || background == self.surface_container_lowest
            || background == self.surface_dim
        {
            Some(self.on_surface)
        } else if background == self.primary_fixed || background == self.primary_fixed_dim {
            Some(self.on_primary_fixed)
        } else if background == self.secondary_fixed || background == self.secondary_fixed_dim {
            Some(self.on_secondary_fixed)
        } else if background == self.tertiary_fixed || background == self.tertiary_fixed_dim {
            Some(self.on_tertiary_fixed)
        } else {
            None
        }
    }

    /// Computes the surface tonal color at an elevation.
    pub fn surface_color_at_elevation(&self, elevation: Dp) -> Color {
        if elevation.0 == 0.0 {
            return self.surface;
        }
        let alpha = ((4.5 * (elevation.0 + 1.0).ln()) + 2.0) / 100.0;
        self.surface.blend_over(self.surface_tint, alpha as f32)
    }

    /// Returns `surface_color_at_elevation` for the scheme surface, otherwise
    /// returns `background`.
    pub fn surface_color_at_elevation_for(&self, background: Color, elevation: Dp) -> Color {
        if background == self.surface {
            self.surface_color_at_elevation(elevation)
        } else {
            background
        }
    }
}

impl Default for MaterialColorScheme {
    fn default() -> Self {
        MaterialColorScheme::light_from_seed(argb_to_color(DEFAULT_SEED_ARGB))
    }
}

fn scheme_from_seed(seed: Color, is_dark: bool) -> MaterialColorScheme {
    color_scheme::scheme_from_seed(seed, is_dark)
}

fn linear_to_srgb_channel(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn srgb_to_linear_channel(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn color_to_argb(color: Color) -> u32 {
    let r = (linear_to_srgb_channel(color.r) * 255.0 + 0.5) as u32;
    let g = (linear_to_srgb_channel(color.g) * 255.0 + 0.5) as u32;
    let b = (linear_to_srgb_channel(color.b) * 255.0 + 0.5) as u32;
    let a = (color.a.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    (a << 24) | (r << 16) | (g << 8) | b
}

fn argb_to_color(argb: u32) -> Color {
    let a = ((argb >> 24) & 0xFF) as f32 / 255.0;
    let r_srgb = ((argb >> 16) & 0xFF) as f32 / 255.0;
    let g_srgb = ((argb >> 8) & 0xFF) as f32 / 255.0;
    let b_srgb = (argb & 0xFF) as f32 / 255.0;
    Color::new(
        srgb_to_linear_channel(r_srgb),
        srgb_to_linear_channel(g_srgb),
        srgb_to_linear_channel(b_srgb),
        a,
    )
}

#[cfg(test)]
mod tests {
    use tessera_ui::Color;

    use super::MaterialColorScheme;

    fn assert_reference_roles(scheme: MaterialColorScheme, expected: [[f32; 3]; 12]) {
        let actual = [
            ("primary", scheme.primary),
            ("on_primary", scheme.on_primary),
            ("primary_container", scheme.primary_container),
            ("on_primary_container", scheme.on_primary_container),
            ("secondary", scheme.secondary),
            ("secondary_container", scheme.secondary_container),
            ("on_secondary_container", scheme.on_secondary_container),
            ("tertiary", scheme.tertiary),
            ("surface", scheme.surface),
            ("surface_container_low", scheme.surface_container_low),
            ("on_surface", scheme.on_surface),
            ("outline", scheme.outline),
        ];
        for ((role, actual), expected) in actual.into_iter().zip(expected) {
            for (actual, expected) in [actual.r, actual.g, actual.b].into_iter().zip(expected) {
                assert!(
                    (actual - expected).abs() < 0.000_001,
                    "{role}: expected {expected}, got {actual}"
                );
            }
            assert_eq!(actual.a, 1.0, "{role} must be opaque");
        }
    }

    #[test]
    fn default_light_roles_match_material_2025_reference() {
        assert_reference_roles(
            MaterialColorScheme::default(),
            [
                [0.130136477, 0.095307467, 0.250158285],
                [0.982250550, 0.930110858, 1.000000000],
                [0.658374817, 0.545724461, 0.982250550],
                [0.066625939, 0.045186204, 0.149959790],
                [0.122138772, 0.107023103, 0.165132195],
                [0.806952258, 0.730460740, 0.938685728],
                [0.090841711, 0.078187422, 0.124771818],
                [0.198069320, 0.084376212, 0.162029376],
                [0.982250550, 0.930110858, 0.991102097],
                [0.938685728, 0.879622397, 0.955973353],
                [0.034339807, 0.030713444, 0.042311411],
                [0.205078736, 0.191201683, 0.226965874],
            ],
        );
    }

    #[test]
    fn seeded_dark_roles_match_material_2025_reference() {
        assert_reference_roles(
            MaterialColorScheme::dark_from_seed(Color::from_rgb(
                0.135633335,
                0.080219820,
                0.371237695,
            )),
            [
                [0.610495571, 0.527115126, 0.838799012],
                [0.057805430, 0.042311411, 0.114435374],
                [0.095307467, 0.074213568, 0.168269400],
                [0.814846572, 0.730460740, 1.000000000],
                [0.597201788, 0.539479489, 0.708375780],
                [0.048171824, 0.039546235, 0.072271851],
                [0.552011402, 0.496932995, 0.658374817],
                [1.000000000, 0.623960392, 0.863157213],
                [0.004776953, 0.004024717, 0.006048833],
                [0.006995410, 0.006048833, 0.009134059],
                [0.822785754, 0.768151147, 0.863157213],
                [0.187820772, 0.171441101, 0.208636870],
            ],
        );
    }

    #[test]
    fn all_roles_match_material_color_utilities_spec2025_tonal_spot_reference() {
        let cases: &[(u32, bool, [u32; 49])] = &[
            (
                0xFF6750A4,
                false,
                [
                    0xFF655789, 0xFFFDF7FF, 0xFFD4C3FD, 0xFF493C6C, 0xFF625C71, 0xFFFDF7FF,
                    0xFFE8DEF8, 0xFF554F63, 0xFF7B5270, 0xFFFFF7F9, 0xFFF4BFE3, 0xFF5F3956,
                    0xFFA8364B, 0xFFFFF7F7, 0xFFF97386, 0xFF6E0523, 0xFFFDF7FE, 0xFF34313A,
                    0xFFFDF7FE, 0xFF34313A, 0xFFE7E0EC, 0xFF615D68, 0xFF7D7983, 0xFFB5B0BB,
                    0xFF000000, 0xFF000000, 0xFF655789, 0xFF0F0D12, 0xFFA09BA1, 0xFFD4C3FD,
                    0xFFFDF7FF, 0xFFDED8E4, 0xFFF2ECF5, 0xFFECE6F0, 0xFFE7E0EC, 0xFFF8F1FA,
                    0xFFFFFFFF, 0xFFD4C3FD, 0xFFC6B6EE, 0xFF352857, 0xFF524576, 0xFFE8DEF8,
                    0xFFDAD0EA, 0xFF423C50, 0xFF5F586E, 0xFFF4BFE3, 0xFFE5B2D5, 0xFF4A2642,
                    0xFF694260,
                ],
            ),
            (
                0xFF6750A4,
                true,
                [
                    0xFFCDC0EC, 0xFF443A5F, 0xFF574D72, 0xFFE9DEFF, 0xFFCBC2DB, 0xFF433D51,
                    0xFF3E384C, 0xFFC4BBD4, 0xFFFFCFEF, 0xFF69415F, 0xFFF4BFE3, 0xFF5F3956,
                    0xFFF97386, 0xFF490013, 0xFF871C34, 0xFFFF97A3, 0xFF0F0D12, 0xFFEAE3EF,
                    0xFF0F0D12, 0xFFEAE3EF, 0xFF27242D, 0xFFAEA9B4, 0xFF78737E, 0xFF4A4650,
                    0xFF000000, 0xFF000000, 0xFFCDC0EC, 0xFFFDF7FE, 0xFF575459, 0xFF645980,
                    0xFF2D2B30, 0xFF0F0D12, 0xFF1B181F, 0xFF211E26, 0xFF27242D, 0xFF141218,
                    0xFF000000, 0xFFDED0FE, 0xFFD0C3EF, 0xFF3C3256, 0xFF594E74, 0xFFE8DEF8,
                    0xFFDAD0EA, 0xFF423C50, 0xFF5F586E, 0xFFF4BFE3, 0xFFE5B2D5, 0xFF4A2642,
                    0xFF694260,
                ],
            ),
            (
                0xFFFF0000,
                false,
                [
                    0xFF8C4E44, 0xFFFFF7F6, 0xFFFAAA9D, 0xFF602B23, 0xFF785752, 0xFFFFF7F6,
                    0xFFFFDAD4, 0xFF694A45, 0xFF7A5927, 0xFFFFF8F2, 0xFFFDD092, 0xFF634514,
                    0xFFA8364B, 0xFFFFF7F7, 0xFFF97386, 0xFF6E0523, 0xFFFFF8F6, 0xFF3E2F2C,
                    0xFFFFF8F6, 0xFF3E2F2C, 0xFFF6DDD9, 0xFF6D5B58, 0xFF8A7673, 0xFFC3ADA9,
                    0xFF000000, 0xFF000000, 0xFF8C4E44, 0xFF130D0B, 0xFFA79A98, 0xFFFAAA9D,
                    0xFFFFF8F6, 0xFFEDD5D1, 0xFFFEE9E6, 0xFFFAE3E0, 0xFFF6DDD9, 0xFFFFF0EE,
                    0xFFFFFFFF, 0xFFFAAA9D, 0xFFEA9D90, 0xFF451610, 0xFF6B332B, 0xFFFFDAD4,
                    0xFFF6CBC4, 0xFF553833, 0xFF74544E, 0xFFFDD092, 0xFFEEC286, 0xFF4E3303,
                    0xFF6E4E1D,
                ],
            ),
            (
                0xFFFF0000,
                true,
                [
                    0xFFF9B6AC, 0xFF61342C, 0xFF76453D, 0xFFFFDBD5, 0xFFE7BDB6, 0xFF563934,
                    0xFF513430, 0xFFDFB6AF, 0xFFFFE1BA, 0xFF6D4E1C, 0xFFFDD092, 0xFF634514,
                    0xFFF97386, 0xFF490013, 0xFF871C34, 0xFFFF97A3, 0xFF130D0B, 0xFFF9E0DC,
                    0xFF130D0B, 0xFFF9E0DC, 0xFF302220, 0xFFBCA6A3, 0xFF84716E, 0xFF554441,
                    0xFF000000, 0xFF000000, 0xFFF9B6AC, 0xFFFFF8F6, 0xFF5D5351, 0xFF855149,
                    0xFF332A29, 0xFF130D0B, 0xFF221715, 0xFF291D1B, 0xFF302220, 0xFF1A1110,
                    0xFF000000, 0xFFF9B6AC, 0xFFEAA99E, 0xFF49201A, 0xFF6C3C35, 0xFFFFDAD4,
                    0xFFF6CBC4, 0xFF553833, 0xFF74544E, 0xFFFDD092, 0xFFEEC286, 0xFF4E3303,
                    0xFF6E4E1D,
                ],
            ),
            (
                0xFFFFD600,
                false,
                [
                    0xFF6E5E1C, 0xFFFFF8ED, 0xFFF6DF8F, 0xFF5E4F0D, 0xFF685F40, 0xFFFFF8ED,
                    0xFFEFE2BC, 0xFF5A5134, 0xFF7F562B, 0xFFFFF7F4, 0xFFDAA774, 0xFF492902,
                    0xFFA73B21, 0xFFFFF7F6, 0xFFFD795A, 0xFF6E1400, 0xFFFFF8EF, 0xFF363225,
                    0xFFFFF8EF, 0xFF363225, 0xFFEAE2CE, 0xFF645F4F, 0xFF807A6A, 0xFFB9B19F,
                    0xFF000000, 0xFF000000, 0xFF6E5E1C, 0xFF100E08, 0xFFA19C92, 0xFFF6DF8F,
                    0xFFFFF8EF, 0xFFE2D9C6, 0xFFF5EDDD, 0xFFF0E7D6, 0xFFEAE2CE, 0xFFFAF3E4,
                    0xFFFFFFFF, 0xFFF6DF8F, 0xFFE7D182, 0xFF4A3C00, 0xFF695917, 0xFFEFE2BC,
                    0xFFE1D4AE, 0xFF473F23, 0xFF645B3D, 0xFFDAA774, 0xFFCB9968, 0xFF271300,
                    0xFF543109,
                ],
            ),
            (
                0xFFFFD600,
                true,
                [
                    0xFFD8C688, 0xFF4B3F0F, 0xFF5F5220, 0xFFF6E3A2, 0xFFD2C6A1, 0xFF484024,
                    0xFF433B20, 0xFFCBBF9A, 0xFFE9B481, 0xFF55330A, 0xFFDAA774, 0xFF492902,
                    0xFFFD795A, 0xFF4A0A00, 0xFF85230A, 0xFFFF9B82, 0xFF100E08, 0xFFEDE5D1,
                    0xFF100E08, 0xFFEDE5D1, 0xFF292619, 0xFFB2AB98, 0xFF7B7565, 0xFF4C4839,
                    0xFF000000, 0xFF000000, 0xFFD8C688, 0xFFFFF8EF, 0xFF58554C, 0xFF6C5E2B,
                    0xFF2F2C24, 0xFF100E08, 0xFF1C1910, 0xFF231F15, 0xFF292619, 0xFF16130B,
                    0xFF000000, 0xFFF5E2A2, 0xFFE6D495, 0xFF4A3F0E, 0xFF685B28, 0xFFEFE2BC,
                    0xFFE1D4AE, 0xFF473F23, 0xFF645B3D, 0xFFDAA774, 0xFFCB9968, 0xFF271300,
                    0xFF543109,
                ],
            ),
            (
                0xFF00C853,
                false,
                [
                    0xFF3E6942, 0xFFE9FFE5, 0xFFBEEFBD, 0xFF315B35, 0xFF526451, 0xFFEAFFE6,
                    0xFFD4E8D0, 0xFF455644, 0xFF5D632F, 0xFFF8FEBC, 0xFFF8FFBC, 0xFF5D632F,
                    0xFFA73B21, 0xFFFFF7F6, 0xFFFD795A, 0xFF6E1400, 0xFFF8FAF3, 0xFF2D342C,
                    0xFFF8FAF3, 0xFF2D342C, 0xFFDDE5D9, 0xFF596158, 0xFF757D73, 0xFFACB4A9,
                    0xFF000000, 0xFF000000, 0xFF3E6942, 0xFF0C0F0B, 0xFF9B9E98, 0xFFC7F8C6,
                    0xFFF4FCEF, 0xFFD4DCD0, 0xFFEAF0E5, 0xFFE4EADF, 0xFFDDE5D9, 0xFFF1F5EC,
                    0xFFFFFFFF, 0xFFBEEFBD, 0xFFB0E1B0, 0xFF1E4824, 0xFF3A653E, 0xFFD4E8D0,
                    0xFFC6DAC3, 0xFF334333, 0xFF4E604E, 0xFFF8FFBC, 0xFFEAF0AF, 0xFF4B501F,
                    0xFF676E39,
                ],
            ),
            (
                0xFF00C853,
                true,
                [
                    0xFFABD0AA, 0xFF28472B, 0xFF3A5A3C, 0xFFC8EDC5, 0xFFB8CCB5, 0xFF334433,
                    0xFF2F402F, 0xFFB1C5AE, 0xFFF8FFBC, 0xFF5D632F, 0xFFEAF0AF, 0xFF545A28,
                    0xFFFD795A, 0xFF4A0A00, 0xFF85230A, 0xFFFF9B82, 0xFF0C0F0B, 0xFFE0E8DC,
                    0xFF0C0F0B, 0xFFE0E8DC, 0xFF202820, 0xFFA5ADA2, 0xFF70786E, 0xFF424A41,
                    0xFF000000, 0xFF000000, 0xFFABD0AA, 0xFFF8FAF3, 0xFF525651, 0xFF466748,
                    0xFF292D28, 0xFF0C0F0B, 0xFF161B15, 0xFF1B211B, 0xFF202820, 0xFF101510,
                    0xFF000000, 0xFFC7ECC5, 0xFFB9DEB7, 0xFF27462A, 0xFF436344, 0xFFD4E8D0,
                    0xFFC6DAC3, 0xFF334333, 0xFF4E604E, 0xFFF8FFBC, 0xFFEAF0AF, 0xFF4B501F,
                    0xFF676E39,
                ],
            ),
            (
                0xFF00BCD4,
                false,
                [
                    0xFF1D6874, 0xFFEDFBFF, 0xFFA4E8F6, 0xFF005763, 0xFF4B6368, 0xFFEDFBFF,
                    0xFFCDE7ED, 0xFF3E565B, 0xFF446182, 0xFFF7F9FF, 0xFFB9D7FD, 0xFF2D4B6A,
                    0xFFA83836, 0xFFFFF7F6, 0xFFFA746F, 0xFF6E0A12, 0xFFF6FAFB, 0xFF2A3436,
                    0xFFF6FAFB, 0xFF2A3436, 0xFFDAE4E7, 0xFF576163, 0xFF727C7F, 0xFFA9B4B6,
                    0xFF000000, 0xFF000000, 0xFF1D6874, 0xFF0A0F10, 0xFF999E9F, 0xFFA4E8F6,
                    0xFFF1FBFE, 0xFFD1DCDE, 0xFFE8EFF1, 0xFFE1EAEC, 0xFFDAE4E7, 0xFFEFF5F6,
                    0xFFFFFFFF, 0xFFA4E8F6, 0xFF96D9E8, 0xFF00424C, 0xFF11616D, 0xFFCDE7ED,
                    0xFFBFD9DF, 0xFF2B4348, 0xFF485F65, 0xFFB9D7FD, 0xFFABC9EE, 0xFF183856,
                    0xFF375574,
                ],
            ),
            (
                0xFF00BCD4,
                true,
                [
                    0xFF9DCFDA, 0xFF0F4750, 0xFF275963, 0xFFB9ECF7, 0xFFB1CBD1, 0xFF2C4449,
                    0xFF273F44, 0xFFAAC4CA, 0xFFD0E4FF, 0xFF365474, 0xFFB9D7FD, 0xFF2D4B6A,
                    0xFFFA746F, 0xFF490006, 0xFF871F21, 0xFFFF9993, 0xFF0A0F10, 0xFFDDE7EA,
                    0xFF0A0F10, 0xFFDDE7EA, 0xFF1E2729, 0xFFA3ADAF, 0xFF6D777A, 0xFF404A4C,
                    0xFF000000, 0xFF000000, 0xFF9DCFDA, 0xFFF6FAFB, 0xFF515657, 0xFF356670,
                    0xFF282D2E, 0xFF0A0F10, 0xFF131B1C, 0xFF192123, 0xFF1E2729, 0xFF0E1416,
                    0xFF000000, 0xFFB9EBF6, 0xFFABDDE8, 0xFF0D464F, 0xFF31626C, 0xFFCDE7ED,
                    0xFFBFD9DF, 0xFF2B4348, 0xFF485F65, 0xFFB9D7FD, 0xFFABC9EE, 0xFF183856,
                    0xFF375574,
                ],
            ),
            (
                0xFF1A73E8,
                false,
                [
                    0xFF495F8B, 0xFFF9F8FF, 0xFFB0C7F9, 0xFF29406A, 0xFF575F72, 0xFFF9F8FF,
                    0xFFDBE2F9, 0xFF4A5264, 0xFF685781, 0xFFFEF7FF, 0xFFE4CEFF, 0xFF54436B,
                    0xFFA83836, 0xFFFFF7F6, 0xFFFA746F, 0xFF6E0A12, 0xFFFAF9FE, 0xFF2F323A,
                    0xFFFAF9FE, 0xFF2F323A, 0xFFE0E2ED, 0xFF5C5F68, 0xFF787A84, 0xFFAFB1BC,
                    0xFF000000, 0xFF000000, 0xFF495F8B, 0xFF0D0E12, 0xFF9C9CA2, 0xFFB0C7F9,
                    0xFFF9F9FF, 0xFFD8D9E4, 0xFFEDEDF6, 0xFFE7E8F1, 0xFFE0E2ED, 0xFFF3F3FA,
                    0xFFFFFFFF, 0xFFB0C7F9, 0xFFA2B9EA, 0xFF122B54, 0xFF324973, 0xFFDBE2F9,
                    0xFFCCD4EA, 0xFF373F51, 0xFF545B6E, 0xFFE4CEFF, 0xFFD6C0F1, 0xFF403157,
                    0xFF5D4D75,
                ],
            ),
            (
                0xFF1A73E8,
                true,
                [
                    0xFFB6C6ED, 0xFF304060, 0xFF425274, 0xFFD9E3FF, 0xFFBFC6DC, 0xFF384052,
                    0xFF333B4D, 0xFFB7BFD5, 0xFFEFDFFF, 0xFF5C4C75, 0xFFE4CEFF, 0xFF54436B,
                    0xFFFA746F, 0xFF490006, 0xFF871F21, 0xFFFF9993, 0xFF0D0E12, 0xFFE3E5F0,
                    0xFF0D0E12, 0xFFE3E5F0, 0xFF23262D, 0xFFA8ABB5, 0xFF72757E, 0xFF454850,
                    0xFF000000, 0xFF000000, 0xFFB6C6ED, 0xFFFAF9FE, 0xFF545559, 0xFF4F5F81,
                    0xFF2B2C30, 0xFF0D0E12, 0xFF171A1F, 0xFF1D2026, 0xFF23262D, 0xFF111318,
                    0xFF000000, 0xFFC7D7FF, 0xFFB9C9F0, 0xFF273858, 0xFF445476, 0xFFDBE2F9,
                    0xFFCCD4EA, 0xFF373F51, 0xFF545B6E, 0xFFE4CEFF, 0xFFD6C0F1, 0xFF403157,
                    0xFF5D4D75,
                ],
            ),
            (
                0xFFE91E63,
                false,
                [
                    0xFF8A4D58, 0xFFFFF7F7, 0xFFF6A9B5, 0xFF5F2A34, 0xFF76575B, 0xFFFFF7F7,
                    0xFFFFD9DE, 0xFF684A4E, 0xFF765377, 0xFFFFF7FA, 0xFFF8CCF6, 0xFF624164,
                    0xFFA83836, 0xFFFFF7F6, 0xFFFA746F, 0xFF6E0A12, 0xFFFFF8F7, 0xFF3D2F31,
                    0xFFFFF8F7, 0xFF3D2F31, 0xFFF4DDDF, 0xFF6C5B5D, 0xFF897678, 0xFFC2ADAF,
                    0xFF000000, 0xFF000000, 0xFF8A4D58, 0xFF130C0D, 0xFFA79A9B, 0xFFF6A9B5,
                    0xFFFFF8F7, 0xFFEBD5D7, 0xFFFDE9EB, 0xFFF8E3E5, 0xFFF4DDDF, 0xFFFFF0F1,
                    0xFFFFFFFF, 0xFFF6A9B5, 0xFFE79CA8, 0xFF451520, 0xFF69323D, 0xFFFFD9DE,
                    0xFFF3CACF, 0xFF54383C, 0xFF725358, 0xFFF8CCF6, 0xFFE9BFE8, 0xFF4E2F50,
                    0xFF6C4B6E,
                ],
            ),
            (
                0xFFE91E63,
                true,
                [
                    0xFFF6B6BF, 0xFF60333B, 0xFF75454D, 0xFFFFDADE, 0xFFE5BDC2, 0xFF55393D,
                    0xFF4F3438, 0xFFDDB5BA, 0xFFFFDEFC, 0xFF6B4A6D, 0xFFF8CCF6, 0xFF624164,
                    0xFFFA746F, 0xFF490006, 0xFF871F21, 0xFFFF9993, 0xFF130C0D, 0xFFF7E0E2,
                    0xFF130C0D, 0xFFF7E0E2, 0xFF302224, 0xFFBBA6A8, 0xFF837173, 0xFF544446,
                    0xFF000000, 0xFF000000, 0xFFF6B6BF, 0xFFFFF8F7, 0xFF5D5354, 0xFF835159,
                    0xFF322A2B, 0xFF130C0D, 0xFF211718, 0xFF281D1E, 0xFF302224, 0xFF1A1112,
                    0xFF000000, 0xFFFFBEC7, 0xFFF0B0BA, 0xFF4F252D, 0xFF704149, 0xFFFFD9DE,
                    0xFFF3CACF, 0xFF54383C, 0xFF725358, 0xFFF8CCF6, 0xFFE9BFE8, 0xFF4E2F50,
                    0xFF6C4B6E,
                ],
            ),
            (
                0xFF808080,
                false,
                [
                    0xFF1C6872, 0xFFEBFCFF, 0xFFA9EEF9, 0xFF005B65, 0xFF4B6367, 0xFFEBFCFF,
                    0xFFCDE7EC, 0xFF3E565A, 0xFF426281, 0xFFF7F9FF, 0xFFBADAFF, 0xFF2D4D6B,
                    0xFFA83836, 0xFFFFF7F6, 0xFFFA746F, 0xFF6E0A12, 0xFFF6FAFB, 0xFF2A3436,
                    0xFFF6FAFB, 0xFF2A3436, 0xFFDAE4E6, 0xFF576163, 0xFF727D7E, 0xFFA9B4B6,
                    0xFF000000, 0xFF000000, 0xFF1C6872, 0xFF0A0F10, 0xFF999E9E, 0xFFACF1FC,
                    0xFFF1FBFD, 0xFFD1DCDE, 0xFFE8EFF1, 0xFFE1EAEB, 0xFFDAE4E6, 0xFFEEF5F6,
                    0xFFFFFFFF, 0xFFA9EEF9, 0xFF9BDFEB, 0xFF00474F, 0xFF16656F, 0xFFCDE7EC,
                    0xFFBFD9DE, 0xFF2B4347, 0xFF476064, 0xFFBADAFF, 0xFFACCCF0, 0xFF173A57,
                    0xFF375775,
                ],
            ),
            (
                0xFF808080,
                true,
                [
                    0xFF9CCFD8, 0xFF0E474E, 0xFF265961, 0xFFB9ECF5, 0xFFB1CBD0, 0xFF2C4448,
                    0xFF273F43, 0xFFAAC4C9, 0xFFD4E7FF, 0xFF365675, 0xFFBADAFF, 0xFF2D4D6B,
                    0xFFFA746F, 0xFF490006, 0xFF871F21, 0xFFFF9993, 0xFF0A0F10, 0xFFDDE7E9,
                    0xFF0A0F10, 0xFFDDE7E9, 0xFF1E2729, 0xFFA2ADAF, 0xFF6D7779, 0xFF404A4B,
                    0xFF000000, 0xFF000000, 0xFF9CCFD8, 0xFFF6FAFB, 0xFF515657, 0xFF34666E,
                    0xFF282D2E, 0xFF0A0F10, 0xFF131B1C, 0xFF192122, 0xFF1E2729, 0xFF0E1416,
                    0xFF000000, 0xFFB8EBF4, 0xFFAADDE6, 0xFF0C464D, 0xFF30636A, 0xFFCDE7EC,
                    0xFFBFD9DE, 0xFF2B4347, 0xFF476064, 0xFFBADAFF, 0xFFACCCF0, 0xFF173A57,
                    0xFF375775,
                ],
            ),
        ];
        for &(seed, is_dark, expected) in cases {
            let s = super::scheme_from_seed(super::argb_to_color(seed), is_dark);
            let actual = [
                s.primary,
                s.on_primary,
                s.primary_container,
                s.on_primary_container,
                s.secondary,
                s.on_secondary,
                s.secondary_container,
                s.on_secondary_container,
                s.tertiary,
                s.on_tertiary,
                s.tertiary_container,
                s.on_tertiary_container,
                s.error,
                s.on_error,
                s.error_container,
                s.on_error_container,
                s.background,
                s.on_background,
                s.surface,
                s.on_surface,
                s.surface_variant,
                s.on_surface_variant,
                s.outline,
                s.outline_variant,
                s.shadow,
                s.scrim,
                s.surface_tint,
                s.inverse_surface,
                s.inverse_on_surface,
                s.inverse_primary,
                s.surface_bright,
                s.surface_dim,
                s.surface_container,
                s.surface_container_high,
                s.surface_container_highest,
                s.surface_container_low,
                s.surface_container_lowest,
                s.primary_fixed,
                s.primary_fixed_dim,
                s.on_primary_fixed,
                s.on_primary_fixed_variant,
                s.secondary_fixed,
                s.secondary_fixed_dim,
                s.on_secondary_fixed,
                s.on_secondary_fixed_variant,
                s.tertiary_fixed,
                s.tertiary_fixed_dim,
                s.on_tertiary_fixed,
                s.on_tertiary_fixed_variant,
            ]
            .map(super::color_to_argb);
            for (index, (got, want)) in actual.into_iter().zip(expected).enumerate() {
                assert_eq!(
                    got, want,
                    "seed {seed:#010X} is_dark={is_dark} role[{index}]: got {got:#010X}, expected {want:#010X}"
                );
            }
        }
    }
}
