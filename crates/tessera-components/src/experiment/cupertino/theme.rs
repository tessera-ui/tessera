//! Appearance, platform idiom, colors, and typography shared by Cupertino components.

use tessera_ui::{Color, Dp, RenderSlot, provide_context, tessera, use_context};

fn srgb_channel(value: u8) -> f32 {
    let v = f32::from(value) / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Converts 8-bit sRGB channels into an opaque linear [`Color`].
pub fn srgb(r: u8, g: u8, b: u8) -> Color {
    srgba(r, g, b, 1.0)
}

/// Converts 8-bit sRGB channels and a linear opacity into a [`Color`].
pub fn srgba(r: u8, g: u8, b: u8, alpha: f32) -> Color {
    Color::new(srgb_channel(r), srgb_channel(g), srgb_channel(b), alpha)
}

/// The light or dark appearance of a Cupertino interface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    /// Dark content on light surfaces.
    #[default]
    Light,
    /// Light content on dark surfaces.
    Dark,
}

/// Platform interaction and density idiom for Cupertino controls.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CupertinoIdiom {
    /// Uses touch metrics on iOS and Android, and desktop metrics elsewhere.
    #[default]
    Automatic,
    /// macOS pointer-dense desktop metrics.
    Desktop,
    /// iOS and iPadOS touch-first capsule metrics.
    Touch,
}

impl CupertinoIdiom {
    /// Returns `true` when this idiom resolves to touch metrics.
    pub fn is_touch(self) -> bool {
        match self {
            Self::Automatic => cfg!(any(target_os = "ios", target_os = "android")),
            Self::Desktop => false,
            Self::Touch => true,
        }
    }
}

/// Font metrics used by Cupertino text and control labels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// Font size in density-independent pixels.
    pub font_size: Dp,
    /// Distance between adjacent baselines.
    pub line_height: Dp,
    /// CSS-compatible font weight, from 1 to 1000.
    pub font_weight: u16,
    /// Extra spacing between letters.
    pub letter_spacing: Dp,
    /// Named font family; `None` selects the default sans-serif font.
    pub font_family: Option<&'static str>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_size: Dp(13.0),
            line_height: Dp(16.0),
            font_weight: 400,
            letter_spacing: Dp(0.0),
            font_family: Some(".SF NS"),
        }
    }
}

impl TextStyle {
    const fn preset(font_size: f64, line_height: f64, font_weight: u16) -> Self {
        Self {
            font_size: Dp(font_size),
            line_height: Dp(line_height),
            font_weight,
            letter_spacing: Dp(0.0),
            font_family: Some(".SF NS"),
        }
    }

    /// Large navigation or page title (`34` / `41`, regular).
    pub const fn large_title() -> Self {
        Self::preset(34.0, 41.0, 400)
    }

    /// Bold large navigation or page title (`34` / `41`, bold).
    pub const fn large_title_emphasized() -> Self {
        Self::preset(34.0, 41.0, 700)
    }

    /// Primary section title (`28` / `34`, regular).
    pub const fn title1() -> Self {
        Self::preset(28.0, 34.0, 400)
    }

    /// Secondary section title (`22` / `28`, regular).
    pub const fn title2() -> Self {
        Self::preset(22.0, 28.0, 400)
    }

    /// Bold secondary section title (`22` / `28`, bold).
    pub const fn title2_emphasized() -> Self {
        Self::preset(22.0, 28.0, 700)
    }

    /// Tertiary section title (`20` / `25`, regular).
    pub const fn title3() -> Self {
        Self::preset(20.0, 25.0, 400)
    }

    /// Semibold tertiary section title (`20` / `25`, semibold).
    pub const fn title3_emphasized() -> Self {
        Self::preset(20.0, 25.0, 600)
    }

    /// Emphasized row or group heading (`17` / `22`, semibold).
    pub const fn headline() -> Self {
        Self::preset(17.0, 22.0, 600)
    }

    /// Supporting heading (`15` / `20`, regular).
    pub const fn subheadline() -> Self {
        Self::preset(15.0, 20.0, 400)
    }

    /// Semibold supporting heading (`15` / `20`, semibold).
    pub const fn subheadline_emphasized() -> Self {
        Self::preset(15.0, 20.0, 600)
    }

    /// Standard reading and touch-control copy (`17` / `22`, regular).
    pub const fn body() -> Self {
        Self::preset(17.0, 22.0, 400)
    }

    /// Secondary reading copy (`16` / `21`, regular).
    pub const fn callout() -> Self {
        Self::preset(16.0, 21.0, 400)
    }

    /// Supplementary note or footer copy (`13` / `18`, regular).
    pub const fn footnote() -> Self {
        Self::preset(13.0, 18.0, 400)
    }

    /// Primary caption (`12` / `16`, regular).
    pub const fn caption1() -> Self {
        Self::preset(12.0, 16.0, 400)
    }

    /// Compact secondary caption (`11` / `13`, regular).
    pub const fn caption2() -> Self {
        Self::preset(11.0, 13.0, 400)
    }

    /// Returns a copy of this style with `font_weight`.
    pub const fn with_weight(mut self, font_weight: u16) -> Self {
        self.font_weight = font_weight;
        self
    }
}

/// The size of a control, from the smallest to the largest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlSize {
    /// The smallest size, for dense inspectors and palettes.
    Mini,
    /// A compact size for secondary content.
    Small,
    /// The standard size.
    #[default]
    Regular,
    /// A larger size for prominent controls.
    Large,
    /// The largest size.
    ExtraLarge,
}

/// Colors and appearance inherited by Cupertino components.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CupertinoTheme {
    /// Light or dark surface treatment.
    pub appearance: Appearance,
}

impl CupertinoTheme {
    /// Primary desktop text color in this appearance.
    pub fn label_color(self) -> Color {
        match self.appearance {
            Appearance::Light => Color::BLACK.with_alpha(0.85),
            Appearance::Dark => Color::WHITE.with_alpha(0.85),
        }
    }

    /// Primary text color adapted for `idiom` (full-opacity ink on touch, translucent on desktop).
    pub fn primary_label_color(self, idiom: CupertinoIdiom) -> Color {
        if idiom.is_touch() {
            match self.appearance {
                Appearance::Light => Color::BLACK,
                Appearance::Dark => Color::WHITE,
            }
        } else {
            self.label_color()
        }
    }

    /// Full-opacity foreground ink for content placed on liquid glass.
    pub fn glass_ink_color(self) -> Color {
        match self.appearance {
            Appearance::Light => Color::BLACK,
            Appearance::Dark => Color::WHITE,
        }
    }

    /// Secondary text and supporting icon color.
    pub fn secondary_label_color(self) -> Color {
        match self.appearance {
            Appearance::Light => srgba(0x3C, 0x3C, 0x43, 0.60),
            Appearance::Dark => srgba(0xEB, 0xEB, 0xF5, 0.60),
        }
    }

    /// Tertiary text and disabled control label color.
    pub fn tertiary_label_color(self) -> Color {
        match self.appearance {
            Appearance::Light => srgba(0x3C, 0x3C, 0x43, 0.30),
            Appearance::Dark => srgba(0xEB, 0xEB, 0xF5, 0.30),
        }
    }

    /// Quaternary text and watermark color.
    pub fn quaternary_label_color(self) -> Color {
        match self.appearance {
            Appearance::Light => srgba(0x3C, 0x3C, 0x43, 0.18),
            Appearance::Dark => srgba(0xEB, 0xEB, 0xF5, 0.16),
        }
    }

    /// Placeholder text color in editable fields.
    pub fn placeholder_text_color(self) -> Color {
        self.tertiary_label_color()
    }

    /// Translucent hairline divider color.
    pub fn separator_color(self) -> Color {
        match self.appearance {
            Appearance::Light => srgba(0x3C, 0x3C, 0x43, 0.12),
            Appearance::Dark => srgba(0x54, 0x54, 0x58, 0.50),
        }
    }

    /// Opaque hairline divider color when blending over underlying content is undesirable.
    pub fn opaque_separator_color(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0xC6, 0xC6, 0xC8),
            Appearance::Dark => srgb(0x38, 0x38, 0x3A),
        }
    }

    /// Primary ungrouped canvas background.
    pub fn system_background(self) -> Color {
        match self.appearance {
            Appearance::Light => Color::WHITE,
            Appearance::Dark => Color::BLACK,
        }
    }

    /// Standard desktop window background.
    pub fn window_background(self) -> Color {
        match self.appearance {
            Appearance::Light => Color::WHITE,
            Appearance::Dark => srgb(0x1E, 0x1E, 0x1E),
        }
    }

    /// Secondary ungrouped surface background.
    pub fn secondary_system_background(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0xF2, 0xF2, 0xF7),
            Appearance::Dark => srgb(0x1C, 0x1C, 0x1E),
        }
    }

    /// Elevated or nested ungrouped surface background.
    pub fn tertiary_system_background(self) -> Color {
        match self.appearance {
            Appearance::Light => Color::WHITE,
            Appearance::Dark => srgb(0x2C, 0x2C, 0x2E),
        }
    }

    /// Outer background behind inset grouped lists and forms.
    pub fn system_grouped_background(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0xF2, 0xF2, 0xF7),
            Appearance::Dark => Color::BLACK,
        }
    }

    /// Card and row fill inside grouped lists and forms.
    pub fn secondary_system_grouped_background(self) -> Color {
        match self.appearance {
            Appearance::Light => Color::WHITE,
            Appearance::Dark => srgb(0x1C, 0x1C, 0x1E),
        }
    }

    /// Nested surface fill inside grouped cards.
    pub fn tertiary_system_grouped_background(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0xF2, 0xF2, 0xF7),
            Appearance::Dark => srgb(0x2C, 0x2C, 0x2E),
        }
    }

    /// Thin translucent fill for small controls and tracks.
    pub fn system_fill(self) -> Color {
        match self.appearance {
            Appearance::Light => srgba(0x78, 0x78, 0x80, 0.20),
            Appearance::Dark => srgba(0x78, 0x78, 0x80, 0.36),
        }
    }

    /// Medium translucent fill for controls and wells.
    pub fn secondary_system_fill(self) -> Color {
        match self.appearance {
            Appearance::Light => srgba(0x78, 0x78, 0x80, 0.16),
            Appearance::Dark => srgba(0x78, 0x78, 0x80, 0.32),
        }
    }

    /// Subtle translucent fill for search fields and larger shapes.
    pub fn tertiary_system_fill(self) -> Color {
        match self.appearance {
            Appearance::Light => srgba(0x76, 0x76, 0x80, 0.12),
            Appearance::Dark => srgba(0x76, 0x76, 0x80, 0.24),
        }
    }

    /// Faintest translucent fill for broad backgrounds or disabled wells.
    pub fn quaternary_system_fill(self) -> Color {
        match self.appearance {
            Appearance::Light => srgba(0x74, 0x74, 0x80, 0.08),
            Appearance::Dark => srgba(0x76, 0x76, 0x80, 0.18),
        }
    }

    /// Default interactive tint color.
    pub fn tint_color(self) -> Color {
        self.system_blue()
    }

    /// System blue accent color.
    pub fn system_blue(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0x00, 0x88, 0xFF),
            Appearance::Dark => srgb(0x00, 0x91, 0xFF),
        }
    }

    /// System cyan semantic color.
    pub fn system_cyan(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0x00, 0xC0, 0xE8),
            Appearance::Dark => srgb(0x3C, 0xD3, 0xFE),
        }
    }

    /// System green semantic color.
    pub fn system_green(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0x34, 0xC7, 0x59),
            Appearance::Dark => srgb(0x30, 0xD1, 0x58),
        }
    }

    /// System indigo semantic color.
    pub fn system_indigo(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0x61, 0x55, 0xF5),
            Appearance::Dark => srgb(0x6D, 0x7C, 0xFF),
        }
    }

    /// System mint semantic color.
    pub fn system_mint(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0x00, 0xC8, 0xB3),
            Appearance::Dark => srgb(0x00, 0xDA, 0xC3),
        }
    }

    /// System orange semantic color.
    pub fn system_orange(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0xFF, 0x8D, 0x28),
            Appearance::Dark => srgb(0xFF, 0x92, 0x30),
        }
    }

    /// System pink semantic color.
    pub fn system_pink(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0xFF, 0x2D, 0x55),
            Appearance::Dark => srgb(0xFF, 0x37, 0x5F),
        }
    }

    /// System purple semantic color.
    pub fn system_purple(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0xCB, 0x30, 0xE0),
            Appearance::Dark => srgb(0xDB, 0x34, 0xF2),
        }
    }

    /// System red semantic and destructive-action color.
    pub fn system_red(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0xFF, 0x38, 0x3C),
            Appearance::Dark => srgb(0xFF, 0x42, 0x45),
        }
    }

    /// System teal semantic color.
    pub fn system_teal(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0x00, 0xC3, 0xD0),
            Appearance::Dark => srgb(0x00, 0xD2, 0xE0),
        }
    }

    /// System yellow semantic color.
    pub fn system_yellow(self) -> Color {
        match self.appearance {
            Appearance::Light => srgb(0xFF, 0xCC, 0x00),
            Appearance::Dark => srgb(0xFF, 0xD6, 0x00),
        }
    }

    /// Keyboard focus ring color at full visibility.
    pub fn focus_indicator_color(self) -> Color {
        match self.appearance {
            Appearance::Light => srgba(0x00, 0x67, 0xF4, 0.50),
            Appearance::Dark => srgba(0x1A, 0xA9, 0xFF, 0.50),
        }
    }
}

/// Text color inherited from a containing Cupertino control.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContentColor(pub Color);

/// Accent color inherited from a containing [`cupertino_theme`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AccentColor(pub Color);

fn normalize_tint_amount(tint_amount: f32) -> f32 {
    if tint_amount.is_finite() {
        tint_amount.clamp(LiquidGlassPreference::CLEAR, LiquidGlassPreference::TINTED)
    } else {
        LiquidGlassPreference::DEFAULT_TINT_AMOUNT
    }
}

/// Global Liquid Glass clarity and reduced-transparency preference inherited from
/// [`cupertino_theme`].
///
/// When `tint_amount` is `None` (the default), glass surfaces follow the operating system's
/// Liquid Glass tint preference through
/// [`tessera_ui::SystemThemeController::liquid_glass_tint`], falling back to `0.5` when
/// unreported. Explicit values span `0.0` (Clear, most transparent) through `0.5` (balanced
/// default) to `1.0` (Tinted, highest opacity and contrast), matching iOS 27's Liquid Glass
/// slider.
///
/// When `reduce_transparency` is `None` (the default), glass surfaces follow the operating
/// system's Reduce Transparency accessibility setting through
/// [`tessera_ui::SystemThemeController::reduce_transparency`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LiquidGlassPreference {
    /// Optional clear-to-tinted override in `0.0..=1.0` (`None` follows the OS setting).
    pub tint_amount: Option<f32>,
    /// Optional override for reduced transparency (`None` follows the OS setting).
    pub reduce_transparency: Option<bool>,
}

impl LiquidGlassPreference {
    /// Most transparent glass setting (`0.0`).
    pub const CLEAR: f32 = 0.0;
    /// Balanced default glass setting (`0.5`).
    pub const DEFAULT_TINT_AMOUNT: f32 = 0.5;
    /// Highest-opacity, highest-contrast tinted glass setting (`1.0`).
    pub const TINTED: f32 = 1.0;

    /// Creates a clear glass preference (`tint_amount = Some(0.0)`) following the OS reduce-transparency setting.
    pub const fn clear() -> Self {
        Self {
            tint_amount: Some(Self::CLEAR),
            reduce_transparency: None,
        }
    }

    /// Creates a tinted glass preference (`tint_amount = Some(1.0)`) following the OS reduce-transparency setting.
    pub const fn tinted() -> Self {
        Self {
            tint_amount: Some(Self::TINTED),
            reduce_transparency: None,
        }
    }

    /// Returns a copy with an explicit `tint_amount` clamped to `0.0..=1.0`
    /// (non-finite falls back to `0.5`).
    pub fn with_tint_amount(mut self, tint_amount: f32) -> Self {
        self.tint_amount = Some(normalize_tint_amount(tint_amount));
        self
    }

    /// Returns a copy with an optional `tint_amount` override (`None` follows the OS setting).
    ///
    /// Finite overrides are clamped to `0.0..=1.0`; non-finite overrides fall back to `0.5`.
    pub fn with_tint_amount_override(mut self, tint_amount: Option<f32>) -> Self {
        self.tint_amount = tint_amount.map(normalize_tint_amount);
        self
    }

    /// Returns a copy with an explicit reduced-transparency override (`None` follows the OS).
    pub const fn with_reduce_transparency(mut self, reduce_transparency: Option<bool>) -> Self {
        self.reduce_transparency = reduce_transparency;
        self
    }

    /// Resolves the active tint amount in `0.0..=1.0`, tracking the OS setting when `None`.
    pub fn resolve_tint_amount(self) -> f32 {
        self.tint_amount
            .or_else(|| tessera_ui::SystemThemeController::current().liquid_glass_tint())
            .map_or(Self::DEFAULT_TINT_AMOUNT, normalize_tint_amount)
    }

    /// Returns the resolved tint amount in `0.0..=1.0`, tracking the OS setting when `None`.
    ///
    /// Equivalent to [`Self::resolve_tint_amount`].
    pub fn effective_tint_amount(self) -> f32 {
        self.resolve_tint_amount()
    }

    /// Resolves whether reduced transparency is active, tracking the OS setting when `None`.
    pub fn resolve_reduce_transparency(self) -> bool {
        self.reduce_transparency
            .unwrap_or_else(|| tessera_ui::SystemThemeController::current().reduce_transparency())
    }
}

#[tessera]
fn provide_liquid_glass(preference: Option<LiquidGlassPreference>, child: RenderSlot) {
    if let Some(preference) = preference {
        provide_context(preference, move || {
            child.render();
        });
    } else {
        child.render();
    }
}

/// # cupertino_theme
///
/// Provides appearance, platform idiom, accent color, and Liquid Glass preference for
/// Cupertino controls and content.
///
/// ## Usage
///
/// Apply light or dark appearance, touch or desktop metrics, a custom accent color, or a
/// global Liquid Glass clarity/reduced-transparency preference to an application or section.
///
/// ## Parameters
///
/// - `theme` — appearance to inherit; defaults to an enclosing [`CupertinoTheme`] or light.
/// - `idiom` — optional platform density and interaction idiom override.
/// - `accent_color` — optional accent color inherited by controls inside `child`.
/// - `liquid_glass` — optional global Liquid Glass clarity and reduced-transparency preference.
/// - `child` — themed content.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     text::text,
///     theme::{Appearance, CupertinoIdiom, CupertinoTheme, cupertino_theme},
/// };
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn settings_header() {
///     cupertino_theme()
///         .theme(CupertinoTheme {
///             appearance: Appearance::Dark,
///         })
///         .idiom(CupertinoIdiom::Desktop)
///         .child(|| {
///             text("General");
///         });
/// }
/// ```
#[tessera]
pub fn cupertino_theme(
    theme: Option<CupertinoTheme>,
    idiom: Option<CupertinoIdiom>,
    accent_color: Option<Color>,
    liquid_glass: Option<LiquidGlassPreference>,
    child: Option<RenderSlot>,
) {
    let resolved_theme = match theme {
        Some(theme) => theme,
        None => match use_context::<CupertinoTheme>() {
            Some(inherited) => inherited.get(),
            None => CupertinoTheme::default(),
        },
    };
    let child = child.unwrap_or_else(RenderSlot::empty);
    provide_context(resolved_theme, move || match (idiom, accent_color) {
        (Some(idiom), Some(accent)) => {
            provide_context(idiom, move || {
                provide_context(AccentColor(accent), move || {
                    provide_liquid_glass(child).preference_optional(liquid_glass);
                });
            });
        }
        (Some(idiom), None) => {
            provide_context(idiom, move || {
                provide_liquid_glass(child).preference_optional(liquid_glass);
            });
        }
        (None, Some(accent)) => {
            provide_context(AccentColor(accent), move || {
                provide_liquid_glass(child).preference_optional(liquid_glass);
            });
        }
        (None, None) => {
            provide_liquid_glass(child).preference_optional(liquid_glass);
        }
    });
}
