//! System status and navigation bar appearance control.
//!
//! Use [`SystemBarsController`] when the app's final theme changes so system
//! bar icons stay legible over the rendered surface. The controller is
//! platform-neutral; platforms that do not expose system bars ignore updates.

use crate::State;

/// Appearance requested for system bar icons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemBarsAppearance {
    /// Light background with dark system bar icons.
    Light,
    /// Dark background with light system bar icons.
    Dark,
}

/// Controller for the active application's system bar appearance.
///
/// Updates are deduplicated per session and re-applied when the platform
/// recreates a window surface.
#[derive(Clone, Copy, PartialEq)]
pub struct SystemBarsController(State<Option<SystemBarsAppearance>>);

struct SystemBarsState {
    _owner: crate::runtime::ModelScope,
    controller: SystemBarsController,
}

impl Default for SystemBarsState {
    fn default() -> Self {
        let owner = crate::runtime::ModelScope::new();
        let controller = SystemBarsController(owner.own_state(None));
        Self {
            _owner: owner,
            controller,
        }
    }
}

impl SystemBarsController {
    /// Returns the active application's system bars controller.
    pub fn current() -> Self {
        crate::local_runtime_resource::<SystemBarsState>().controller
    }

    /// Returns the last appearance requested in this session.
    pub fn appearance(self) -> Option<SystemBarsAppearance> {
        self.0.get()
    }

    /// Sets the system bar icon appearance for the active window.
    ///
    /// Unchanged values cause no platform update.
    pub fn set_appearance(self, appearance: SystemBarsAppearance) {
        if self.0.set_if_changed(Some(appearance)) {
            apply_platform(appearance);
        }
    }
}

#[cfg(target_os = "android")]
fn apply_platform(appearance: SystemBarsAppearance) {
    let Some(context) = crate::PluginContext::current() else {
        return;
    };
    let app = context.android_app();
    // SAFETY: Android owns the VM and keeps the Activity reference alive for
    // the active application.
    let Ok(vm) = (unsafe { crate::jni::JavaVM::from_raw(app.vm_as_ptr().cast()) }) else {
        return;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return;
    };
    // SAFETY: The active event loop keeps the activity's global reference alive.
    let activity = unsafe { crate::jni::objects::JObject::from_raw(app.activity_as_ptr().cast()) };
    let dark = matches!(appearance, SystemBarsAppearance::Dark);
    if let Err(error) = env.call_method(
        &activity,
        "setTesseraSystemBarsAppearance",
        "(Z)V",
        &[crate::jni::objects::JValue::Bool(u8::from(dark))],
    ) {
        let _ = env.exception_clear();
        tracing::warn!(%error, "Failed to update Android system bar appearance");
    }
}

#[cfg(not(target_os = "android"))]
fn apply_platform(_appearance: SystemBarsAppearance) {}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn reapply_current() {
    let appearance = crate::local_runtime_resource::<SystemBarsState>()
        .controller
        .0
        .with_untracked(|appearance| *appearance);
    if let Some(appearance) = appearance {
        apply_platform(appearance);
    }
}

#[cfg(test)]
mod tests {
    use super::{SystemBarsAppearance, SystemBarsController};

    #[test]
    fn remembers_the_requested_system_bars_appearance() {
        let session = crate::RuntimeSession::new();
        let _scope = session.enter();
        let controller = SystemBarsController::current();
        assert_eq!(controller.appearance(), None);

        controller.set_appearance(SystemBarsAppearance::Dark);
        assert_eq!(controller.appearance(), Some(SystemBarsAppearance::Dark));

        controller.set_appearance(SystemBarsAppearance::Light);
        assert_eq!(controller.appearance(), Some(SystemBarsAppearance::Light));
    }
}
