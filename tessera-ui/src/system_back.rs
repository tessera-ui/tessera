//! Application handling for Android system back navigation.

use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
};

use parking_lot::Mutex;

use crate::{CallbackWith, PxPosition, remember};

/// The screen edge that started a predictive back gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackSwipeEdge {
    /// Left edge of the screen.
    Left,
    /// Right edge of the screen.
    Right,
}

/// A phase of system back navigation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SystemBackEvent {
    /// A predictive gesture started.
    Started(BackSwipeEdge),
    /// The gesture moved. The progress runs from zero to one.
    Progress {
        /// Fraction of the gesture completed.
        progress: f32,
        /// Edge where the gesture started.
        edge: BackSwipeEdge,
    },
    /// The gesture was cancelled. Restore the original view.
    Cancelled,
    /// Perform the back action. A button press can commit without a preview.
    Committed,
}

/// Maps raw predictive back progress in `[0.0, 1.0]` through the standard
/// Android predictive back gesture curve (`CubicBezier(0.1, 0.1, 0.0, 1.0)`).
pub fn predictive_back_progress(progress: f32) -> f32 {
    if !progress.is_finite() || progress <= 0.0 {
        return 0.0;
    }
    if progress >= 1.0 {
        return 1.0;
    }
    let x = f64::from(progress);
    let mut low = 0.0_f64;
    let mut high = 1.0_f64;
    let mut t = x;
    for _ in 0..8 {
        let sample_x = ((1.3 * t - 0.6) * t + 0.3) * t;
        let diff = sample_x - x;
        if diff.abs() <= 1.0e-7 {
            break;
        }
        if diff < 0.0 {
            low = t;
        } else {
            high = t;
        }
        let slope = (3.9 * t - 1.2) * t + 0.3;
        let candidate = t - diff / slope;
        t = if candidate > low && candidate < high {
            candidate
        } else {
            (low + high) * 0.5
        };
    }
    (((-1.7 * t + 2.4) * t + 0.3) * t).clamp(0.0, 1.0) as f32
}

/// Returns the finger displacement in physical pixels since the current
/// predictive back gesture started, when touch coordinates are available.
pub fn back_gesture_touch_delta() -> Option<PxPosition> {
    #[cfg(any(target_os = "android", test, feature = "testing"))]
    {
        let handlers = crate::shared_runtime_resource::<Handlers>();
        let (origin, current) = handlers.lock().gesture_touch?;
        Some(current - origin)
    }
    #[cfg(not(any(target_os = "android", test, feature = "testing")))]
    {
        None
    }
}

#[derive(Clone, Copy)]
#[cfg_attr(
    not(any(target_os = "android", test, feature = "testing")),
    allow(dead_code, reason = "back events are dispatched only on Android")
)]
enum BackCallback {
    Handler(CallbackWith<SystemBackEvent>),
    /// Popup dismissal reacts only to committed navigation; every phase
    /// reaches the optional preview first.
    Dismiss {
        dismiss: crate::Callback,
        preview: Option<CallbackWith<SystemBackEvent>>,
    },
}

impl BackCallback {
    #[cfg(any(target_os = "android", test, feature = "testing"))]
    fn call(self, event: SystemBackEvent) {
        match self {
            Self::Handler(callback) => callback.call(event),
            Self::Dismiss { dismiss, preview } => {
                if let Some(preview) = preview {
                    preview.call(event);
                }
                if event == SystemBackEvent::Committed {
                    dismiss.call();
                }
            }
        }
    }
}

/// Marks an off-screen destination preview that must not handle system back.
#[doc(hidden)]
#[derive(Clone, Copy, PartialEq)]
pub struct BackPreviewScope(pub bool);

#[derive(Default)]
struct Registry {
    next_id: u64,
    callbacks: BTreeMap<u64, BackCallback>,
    #[cfg(any(target_os = "android", test, feature = "testing"))]
    gesture: Option<Option<u64>>,
    #[cfg(any(target_os = "android", test, feature = "testing"))]
    gesture_touch: Option<(PxPosition, PxPosition)>,
}

impl Registry {
    #[cfg(any(target_os = "android", test, feature = "testing"))]
    fn active(&self) -> Option<u64> {
        self.callbacks.last_key_value().map(|(&id, _)| id)
    }

    #[cfg(any(target_os = "android", test, feature = "testing"))]
    fn callback(
        &mut self,
        event: SystemBackEvent,
        touch: Option<PxPosition>,
    ) -> Option<BackCallback> {
        let id = match event {
            SystemBackEvent::Started(_) => {
                let active = self.active();
                self.gesture = Some(active);
                self.gesture_touch = touch.map(|point| (point, point));
                active
            }
            SystemBackEvent::Progress { .. } => {
                if let Some(point) = touch {
                    match &mut self.gesture_touch {
                        Some((_, current)) => *current = point,
                        None => self.gesture_touch = Some((point, point)),
                    }
                }
                self.gesture.flatten()
            }
            SystemBackEvent::Cancelled => self.gesture.take().flatten(),
            SystemBackEvent::Committed => self.gesture.take().unwrap_or_else(|| self.active()),
        }?;
        self.callbacks.get(&id).copied()
    }
}

type Handlers = Mutex<Registry>;

struct Registration {
    handlers: Weak<Handlers>,
    id: u64,
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(handlers) = self.handlers.upgrade() {
            handlers.lock().callbacks.remove(&self.id);
        }
    }
}

/// Registers an application back handler while this component is mounted.
///
/// On Android, the most recently mounted enabled handler receives system back.
/// Enable it only while its destination or overlay can go back. With no enabled
/// handler, Android performs its normal back action. A predictive gesture keeps
/// its starting handler until it commits or is cancelled.
#[crate::tessera]
pub fn system_back_handler(enabled: bool, on_back: Option<CallbackWith<SystemBackEvent>>) {
    if crate::use_context::<BackPreviewScope>().is_some_and(|scope| scope.get().0) {
        return;
    }
    let registration = remember(Registration::new);
    registration.with(|registration| {
        registration.set(on_back.filter(|_| enabled).map(BackCallback::Handler));
    });
}

impl Registration {
    fn new() -> Self {
        let handlers = crate::shared_runtime_resource::<Handlers>();
        let mut registry = handlers.lock();
        let id = registry.next_id;
        registry.next_id += 1;
        Self {
            handlers: Arc::downgrade(&handlers),
            id,
        }
    }

    fn set(&self, callback: Option<BackCallback>) {
        let Some(handlers) = self.handlers.upgrade() else {
            return;
        };
        let mut registry = handlers.lock();
        if let Some(callback) = callback {
            registry.callbacks.insert(self.id, callback);
        } else {
            registry.callbacks.remove(&self.id);
        }
    }
}

/// A popup's place in system back handling, ordered by when it opened.
pub(crate) struct DismissRegistration(Registration);

impl DismissRegistration {
    pub(crate) fn new() -> Self {
        Self(Registration::new())
    }

    pub(crate) fn set(
        &self,
        callback: Option<(crate::Callback, Option<CallbackWith<SystemBackEvent>>)>,
    ) {
        self.0
            .set(callback.map(|(dismiss, preview)| BackCallback::Dismiss { dismiss, preview }));
    }
}

#[cfg(target_os = "android")]
pub(crate) fn enabled() -> bool {
    crate::shared_runtime_resource::<Handlers>()
        .lock()
        .active()
        .is_some()
}

#[cfg(any(target_os = "android", test, feature = "testing"))]
pub(crate) fn dispatch(event: SystemBackEvent) {
    dispatch_with_touch(event, None);
}

#[cfg(any(target_os = "android", test, feature = "testing"))]
pub(crate) fn dispatch_with_touch(event: SystemBackEvent, touch: Option<PxPosition>) {
    let handlers = crate::shared_runtime_resource::<Handlers>();
    let callback = handlers.lock().callback(event, touch);
    if let Some(callback) = callback {
        callback.call(event);
    }
    if matches!(
        event,
        SystemBackEvent::Cancelled | SystemBackEvent::Committed
    ) {
        handlers.lock().gesture_touch = None;
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        State, remember,
        testing::{TestProbe, UiTest},
    };

    use super::*;

    #[crate::tessera]
    fn fixture(
        overlay: TestProbe<Option<State<bool>>>,
        events: TestProbe<Vec<(&'static str, SystemBackEvent)>>,
    ) {
        let visible = remember(|| false);
        overlay.set(Some(visible));
        let app = events.clone();
        system_back_handler(true).on_back(move |event| {
            app.with_mut(|events| events.push(("app", event)));
        });
        system_back_handler(visible.get()).on_back(move |event| {
            events.with_mut(|events| events.push(("overlay", event)));
        });
    }

    #[test]
    fn gesture_keeps_its_owner_and_a_later_button_press_dismisses_the_overlay() {
        let overlay = TestProbe::default();
        let events = TestProbe::default();
        let probe = overlay.clone();
        let mut session = UiTest::new().content(|| fixture(probe.clone(), events.clone()));
        session.frame();
        let overlay = overlay.get().expect("mounted overlay");
        let started = SystemBackEvent::Started(BackSwipeEdge::Right);
        session.dispatch_system_back(started);
        session.run(|| overlay.set(true));
        session.advance(std::time::Duration::from_millis(16));
        session.dispatch_system_back(SystemBackEvent::Cancelled);
        session.dispatch_system_back(SystemBackEvent::Committed);
        assert_eq!(
            events.take(),
            vec![
                ("app", started),
                ("app", SystemBackEvent::Cancelled),
                ("overlay", SystemBackEvent::Committed),
            ]
        );
    }

    #[test]
    fn predictive_back_curve_matches_standard_bezier_and_stays_monotonic() {
        assert_eq!(predictive_back_progress(f32::NAN), 0.0);
        assert_eq!(predictive_back_progress(-0.25), 0.0);
        assert_eq!(predictive_back_progress(0.0), 0.0);
        assert_eq!(predictive_back_progress(1.0), 1.0);
        assert_eq!(predictive_back_progress(2.0), 1.0);
        assert!((predictive_back_progress(0.1625) - 0.5375).abs() < 1.0e-5);
        assert!((predictive_back_progress(0.2448) - 0.6768).abs() < 1.0e-5);
        assert!((predictive_back_progress(0.5216) - 0.9056).abs() < 1.0e-5);

        let mut previous = 0.0_f32;
        for step in 1..=100 {
            let current = predictive_back_progress(step as f32 / 100.0);
            assert!(current > previous);
            previous = current;
        }
    }

    #[crate::tessera]
    fn touch_delta_fixture(deltas: TestProbe<Vec<(SystemBackEvent, Option<PxPosition>)>>) {
        system_back_handler(true).on_back(move |event| {
            deltas.with_mut(|entries| entries.push((event, back_gesture_touch_delta())));
        });
    }

    #[test]
    fn gesture_touch_delta_remains_readable_through_commit_and_clears_afterward() {
        let deltas = TestProbe::default();
        let mut session = UiTest::new().content(|| touch_delta_fixture(deltas.clone()));
        session.frame();

        let started = SystemBackEvent::Started(BackSwipeEdge::Left);
        let moved = SystemBackEvent::Progress {
            progress: 0.4,
            edge: BackSwipeEdge::Left,
        };
        session.dispatch_system_back_at(started, PxPosition::from_f32_xy(12.0, 480.0));
        session.dispatch_system_back_at(moved, PxPosition::from_f32_xy(320.0, 620.0));
        session.dispatch_system_back(SystemBackEvent::Committed);
        session.dispatch_system_back(SystemBackEvent::Committed);

        assert_eq!(
            deltas.take(),
            vec![
                (started, Some(PxPosition::ZERO)),
                (moved, Some(PxPosition::from_f32_xy(308.0, 140.0))),
                (
                    SystemBackEvent::Committed,
                    Some(PxPosition::from_f32_xy(308.0, 140.0))
                ),
                (SystemBackEvent::Committed, None),
            ]
        );
    }
}
