//! System appearance and display preference state for the active application session.
//!
//! Platform integrations publish the system theme and accessibility display
//! preferences through the session's [`SystemThemeController`]. Applications
//! read them reactively when following the system appearance; explicit
//! application themes can ignore them.

mod platform;

use crate::State;

pub(crate) use platform::read_reduce_transparency;
#[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
pub(crate) use platform::{SystemThemeObserver, install_reduce_transparency_observer};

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
/// The renderer publishes the initial window theme and reduced-transparency
/// preference, updating them when the platform reports
/// [`crate::winit::event::WindowEvent::ThemeChanged`], window focus changes, or
/// platform display-option notifications. Reading either value records a build
/// dependency so components can follow system changes without polling.
#[derive(Clone, Copy, PartialEq)]
pub struct SystemThemeController {
    theme: State<Option<SystemTheme>>,
    reduce_transparency: State<bool>,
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
}

#[cfg(test)]
mod tests {
    use super::{SystemTheme, SystemThemeController};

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
}
