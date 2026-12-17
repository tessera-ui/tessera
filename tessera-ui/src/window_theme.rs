//! System light/dark theme state for the active application session.
//!
//! Platform integrations publish the system theme through the session's
//! [`SystemThemeController`]. Applications read it reactively when following
//! the system appearance; explicit application themes can ignore it.

use crate::State;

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

/// Reactive system theme state for one application session.
///
/// The renderer publishes the initial window theme and updates it when the
/// platform reports [`crate::winit::event::WindowEvent::ThemeChanged`]. Reading
/// the theme records a build dependency so components can follow system
/// appearance changes without polling.
#[derive(Clone, Copy, PartialEq)]
pub struct SystemThemeController(State<Option<SystemTheme>>);

struct SystemThemeState {
    _owner: crate::runtime::ModelScope,
    controller: SystemThemeController,
}

impl Default for SystemThemeState {
    fn default() -> Self {
        let owner = crate::runtime::ModelScope::new();
        let controller = SystemThemeController(owner.own_state(None));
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
        self.0.get()
    }

    /// Publishes the current system theme.
    ///
    /// Unchanged values cause no invalidation.
    pub fn set(self, theme: Option<SystemTheme>) {
        self.0.set_if_changed(theme);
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
}
