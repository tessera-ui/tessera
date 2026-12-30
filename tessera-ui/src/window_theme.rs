//! System appearance and display preference state for the active application session.
//!
//! Platform integrations publish the system theme and accessibility display
//! preferences through the session's [`SystemThemeController`]. Applications
//! read them reactively when following the system appearance; explicit
//! application themes can ignore them.

mod platform;

use crate::State;

#[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
pub(crate) use platform::{SystemThemeObserver, install_system_display_preferences_observer};
pub(crate) use platform::{read_liquid_glass_tint, read_reduce_transparency};

/// Quantizes an iOS 27 `UIViewGlassTintAmount` value to UIKit's `0.05` step
/// grid (rounding ties away from zero) and clamps the result to `0.0..=1.0`.
///
/// Non-finite inputs fall back to `0.5`.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) fn quantize_uikit_glass_tint(value: f64) -> f32 {
    if !value.is_finite() {
        return 0.5;
    }
    let scaled = value * 20.0;
    let rounded = if scaled >= 0.0 {
        (scaled + 0.5).floor()
    } else {
        (scaled - 0.5).ceil()
    };
    ((rounded / 20.0) as f32).clamp(0.0, 1.0)
}

/// Maps an optional iOS 27 `UIViewGlassTintAmount` default to `0.0..=1.0`.
///
/// An absent value resolves to the balanced default (`0.5`).
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) fn parse_ios27_tint_amount(raw: Option<f64>) -> f32 {
    raw.map_or(0.5, quantize_uikit_glass_tint)
}

/// Maps an optional iOS 26.1–26.x `UIViewGlassLegibilitySetting` default to `0.0` or `1.0`.
///
/// Setting `1` maps to Tinted (`1.0`); any other value (including `0`, `2`, or absent)
/// maps to Clear (`0.0`).
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) fn map_ios26_legibility_setting(raw: Option<i64>) -> f32 {
    if raw == Some(1) { 1.0 } else { 0.0 }
}

/// Light or dark appearance reported by the operating system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemTheme {
    /// The system is using a light appearance.
    Light,
    /// The system is using a dark appearance.
    Dark,
}

impl From<crate::winit::window::Theme> for SystemTheme {
    fn from(theme: crate::winit::window::Theme) -> Self {
        match theme {
            crate::winit::window::Theme::Light => Self::Light,
            crate::winit::window::Theme::Dark => Self::Dark,
        }
    }
}

/// Reactive system theme and display preference state for one application session.
///
/// The renderer publishes the initial window theme, reduced-transparency
/// preference, and (when available) the system Liquid Glass tint preference,
/// updating them when the platform reports
/// [`crate::winit::event::WindowEvent::ThemeChanged`], window focus changes, or
/// platform display-option notifications. Reading any value records a build
/// dependency so components can follow system changes without polling.
///
/// # Platform Notes
///
/// On iOS `>= 26.1`, the renderer reads the undocumented `com.apple.UIKit`
/// `NSUserDefaults` preference suite (`UIViewGlassTintAmount` on iOS 27.0+ and
/// `UIViewGlassLegibilitySetting` on iOS 26.1–26.x) and observes the matching
/// UIKit Darwin notification without calling private symbols. Note for App
/// Store submissions: Apple's `NSPrivacyAccessedAPICategoryUserDefaults` reason
/// `CA92.1` explicitly excludes system-written information, so apps targeting
/// App Store review should weigh this caveat. On iOS `< 26.1` and all non-iOS
/// platforms, [`Self::liquid_glass_tint`] remains `None`.
#[derive(Clone, Copy, PartialEq)]
pub struct SystemThemeController {
    theme: State<Option<SystemTheme>>,
    reduce_transparency: State<bool>,
    liquid_glass_tint: State<Option<f32>>,
}

struct SystemThemeState {
    _owner: crate::runtime::ModelScope,
    controller: SystemThemeController,
}

impl Default for SystemThemeState {
    fn default() -> Self {
        let owner = crate::runtime::ModelScope::new();
        let controller = SystemThemeController {
            theme: owner.own_state(None),
            reduce_transparency: owner.own_state(false),
            liquid_glass_tint: owner.own_state(None),
        };
        Self {
            _owner: owner,
            controller,
        }
    }
}

impl SystemThemeController {
    /// Returns the active application's system theme controller.
    pub fn current() -> Self {
        crate::local_runtime_resource::<SystemThemeState>().controller
    }

    /// Reads the current system theme and tracks it as a build dependency.
    ///
    /// Returns `None` while the platform has not reported a concrete theme.
    pub fn theme(self) -> Option<SystemTheme> {
        self.theme.get()
    }

    /// Publishes the current system theme.
    ///
    /// Unchanged values cause no invalidation.
    pub fn set(self, theme: Option<SystemTheme>) {
        self.theme.set_if_changed(theme);
    }

    /// Reads whether the operating system requests reduced transparency and
    /// tracks it as a build dependency.
    pub fn reduce_transparency(self) -> bool {
        self.reduce_transparency.get()
    }

    /// Publishes whether the operating system requests reduced transparency.
    ///
    /// Unchanged values cause no invalidation.
    pub fn set_reduce_transparency(self, enabled: bool) {
        self.reduce_transparency.set_if_changed(enabled);
    }

    /// Reads the operating system's Liquid Glass tint amount in `0.0..=1.0`
    /// and tracks it as a build dependency.
    ///
    /// Returns `None` when the platform does not report a system Liquid Glass
    /// tint preference (iOS `< 26.1` and all non-iOS platforms).
    pub fn liquid_glass_tint(self) -> Option<f32> {
        self.liquid_glass_tint.get()
    }

    /// Publishes the operating system's Liquid Glass tint amount.
    ///
    /// Finite values are clamped to `0.0..=1.0`; non-finite values normalize to
    /// `None`. Unchanged values cause no invalidation.
    pub fn set_liquid_glass_tint(self, amount: Option<f32>) {
        let normalized = amount.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 1.0));
        self.liquid_glass_tint.set_if_changed(normalized);
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SystemTheme, SystemThemeController, map_ios26_legibility_setting, parse_ios27_tint_amount,
        quantize_uikit_glass_tint,
    };

    #[test]
    fn publishes_and_deduplicates_the_system_theme() {
        let session = crate::RuntimeSession::new();
        let _scope = session.enter();
        let controller = SystemThemeController::current();
        assert_eq!(controller.theme(), None);

        controller.set(Some(SystemTheme::Dark));
        assert_eq!(controller.theme(), Some(SystemTheme::Dark));

        controller.set(Some(SystemTheme::Light));
        assert_eq!(controller.theme(), Some(SystemTheme::Light));
    }

    #[test]
    fn publishes_and_deduplicates_reduce_transparency_independently() {
        let session = crate::RuntimeSession::new();
        let _scope = session.enter();
        let controller = SystemThemeController::current();
        assert!(!controller.reduce_transparency());
        assert_eq!(controller.theme(), None);

        controller.set_reduce_transparency(true);
        assert!(controller.reduce_transparency());
        assert_eq!(controller.theme(), None);

        controller.set(Some(SystemTheme::Dark));
        assert!(controller.reduce_transparency());
        assert_eq!(controller.theme(), Some(SystemTheme::Dark));

        controller.set_reduce_transparency(true);
        assert!(controller.reduce_transparency());

        controller.set_reduce_transparency(false);
        assert!(!controller.reduce_transparency());
        assert_eq!(controller.theme(), Some(SystemTheme::Dark));
    }

    #[test]
    fn quantizes_and_clamps_ios27_glass_tint() {
        assert_eq!(quantize_uikit_glass_tint(0.025), 0.05);
        assert_eq!(quantize_uikit_glass_tint(0.83), 0.85);
        assert_eq!(quantize_uikit_glass_tint(-0.025), 0.0);
        assert_eq!(quantize_uikit_glass_tint(1.7), 1.0);
        assert_eq!(quantize_uikit_glass_tint(-0.5), 0.0);
        assert_eq!(quantize_uikit_glass_tint(f64::NAN), 0.5);
        assert_eq!(quantize_uikit_glass_tint(f64::INFINITY), 0.5);
        assert_eq!(quantize_uikit_glass_tint(f64::NEG_INFINITY), 0.5);
    }

    #[test]
    fn parses_ios27_and_maps_ios26_glass_defaults() {
        assert_eq!(parse_ios27_tint_amount(None), 0.5);
        assert_eq!(parse_ios27_tint_amount(Some(0.83)), 0.85);
        assert_eq!(parse_ios27_tint_amount(Some(0.0)), 0.0);
        assert_eq!(parse_ios27_tint_amount(Some(1.0)), 1.0);

        assert_eq!(map_ios26_legibility_setting(None), 0.0);
        assert_eq!(map_ios26_legibility_setting(Some(0)), 0.0);
        assert_eq!(map_ios26_legibility_setting(Some(1)), 1.0);
        assert_eq!(map_ios26_legibility_setting(Some(2)), 0.0);
    }

    #[test]
    fn publishes_normalizes_and_deduplicates_liquid_glass_tint_independently() {
        let session = crate::RuntimeSession::new();
        let _scope = session.enter();
        let controller = SystemThemeController::current();
        assert_eq!(controller.liquid_glass_tint(), None);
        assert_eq!(controller.theme(), None);
        assert!(!controller.reduce_transparency());

        controller.set_liquid_glass_tint(Some(0.85));
        assert_eq!(controller.liquid_glass_tint(), Some(0.85));
        assert_eq!(controller.theme(), None);
        assert!(!controller.reduce_transparency());

        // Deduplicate unchanged value.
        controller.set_liquid_glass_tint(Some(0.85));
        assert_eq!(controller.liquid_glass_tint(), Some(0.85));

        // Clamp finite out-of-range values.
        controller.set_liquid_glass_tint(Some(1.5));
        assert_eq!(controller.liquid_glass_tint(), Some(1.0));
        controller.set_liquid_glass_tint(Some(-0.2));
        assert_eq!(controller.liquid_glass_tint(), Some(0.0));

        // Normalize non-finite values to None.
        controller.set_liquid_glass_tint(Some(f32::NAN));
        assert_eq!(controller.liquid_glass_tint(), None);
        controller.set_liquid_glass_tint(Some(0.4));
        controller.set_liquid_glass_tint(Some(f32::INFINITY));
        assert_eq!(controller.liquid_glass_tint(), None);

        // Independent from theme and reduce_transparency.
        controller.set_liquid_glass_tint(Some(0.3));
        controller.set(Some(SystemTheme::Dark));
        controller.set_reduce_transparency(true);
        assert_eq!(controller.liquid_glass_tint(), Some(0.3));
        assert_eq!(controller.theme(), Some(SystemTheme::Dark));
        assert!(controller.reduce_transparency());
    }
}
