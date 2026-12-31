//! VSync-paced display link and ProMotion frame-rate hint for iOS.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, NSObject, NSObjectProtocol},
    sel,
};
use objc2_foundation::{NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::{CADisplayLink, CAFrameRateRange};
use objc2_ui_kit::{UIScreen, UIView};

use crate::winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

const IDLE_HOLDOVER: Duration = Duration::from_millis(150);

struct DisplayLinkTargetState {
    tick_pending: Arc<AtomicBool>,
    send_tick: Box<dyn Fn()>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "TesseraDisplayLinkTarget"]
    #[ivars = DisplayLinkTargetState]
    struct DisplayLinkTarget;

    unsafe impl NSObjectProtocol for DisplayLinkTarget {}

    impl DisplayLinkTarget {
        #[unsafe(method(onDisplayLink:))]
        fn on_display_link(&self, _sender: &CADisplayLink) {
            let state = self.ivars();
            if !state.tick_pending.swap(true, Ordering::AcqRel) {
                (state.send_tick)();
            }
        }
    }
);

impl DisplayLinkTarget {
    fn new(
        mtm: MainThreadMarker,
        tick_pending: Arc<AtomicBool>,
        send_tick: Box<dyn Fn()>,
    ) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(DisplayLinkTargetState {
            tick_pending,
            send_tick,
        });
        // SAFETY: `NSObject`'s `-init` initializes the superclass state cleanly.
        unsafe { msg_send![super(this), init] }
    }
}

fn maximum_frames_per_second(mtm: MainThreadMarker, window: Option<&Window>) -> isize {
    if let Some(window) = window
        && let Ok(window_handle) = window.window_handle()
        && let RawWindowHandle::UiKit(handle) = window_handle.as_raw()
    {
        // SAFETY: Winit owns the root `UIView`, and display-link setup runs on the main thread.
        let root_view = unsafe { &*handle.ui_view.as_ptr().cast::<UIView>() };
        if let Some(ui_window) = root_view.window() {
            return ui_window.screen().maximumFramesPerSecond();
        }
    }
    #[allow(deprecated)]
    UIScreen::mainScreen(mtm).maximumFramesPerSecond()
}

/// Drives frame redraws on iOS via `CADisplayLink` so active animations and
/// scrolling tick cleanly at the display refresh rate (including 120 Hz
/// ProMotion) without busy-polling when damage is empty.
pub(crate) struct IosDisplayLink {
    link: Retained<CADisplayLink>,
    tick_pending: Arc<AtomicBool>,
    active: bool,
    last_active: Instant,
}

impl IosDisplayLink {
    /// Creates a paused display link registered on the main run loop.
    pub(crate) fn new(
        mtm: MainThreadMarker,
        window: Option<&Window>,
        send_tick: impl Fn() + 'static,
    ) -> Self {
        let max_fps = maximum_frames_per_second(mtm, window);
        let tick_pending = Arc::new(AtomicBool::new(false));
        let target = DisplayLinkTarget::new(mtm, tick_pending.clone(), Box::new(send_tick));
        let target_obj: &AnyObject = target.as_ref();
        // SAFETY: `target` implements `-onDisplayLink:` with the expected signature,
        // and `Drop` invalidates the link to break the retain cycle.
        let link = unsafe {
            CADisplayLink::displayLinkWithTarget_selector(target_obj, sel!(onDisplayLink:))
        };
        if max_fps > 60 {
            let supports_range: bool =
                unsafe { msg_send![&link, respondsToSelector: sel!(setPreferredFrameRateRange:)] };
            if supports_range {
                let max = max_fps as f32;
                link.setPreferredFrameRateRange(CAFrameRateRange::new(80.0, max, max));
            }
        }
        link.setPaused(true);
        let run_loop = NSRunLoop::mainRunLoop();
        // SAFETY: Called on the main thread with the main run loop and a valid common mode.
        unsafe {
            link.addToRunLoop_forMode(&run_loop, NSRunLoopCommonModes);
        }
        Self {
            link,
            tick_pending,
            active: false,
            last_active: Instant::now(),
        }
    }

    /// Returns whether the display link is currently unpaused.
    pub(crate) fn is_active(&self) -> bool {
        self.active
    }

    /// Clears the queued tick flag after the event loop receives a tick event.
    pub(crate) fn acknowledge_tick(&self) {
        self.tick_pending.store(false, Ordering::Release);
    }

    /// Keeps the display link running while redraws are pending and pauses it
    /// after a short idle holdover to save power.
    pub(crate) fn set_active(&mut self, active: bool) {
        let now = Instant::now();
        if active {
            self.last_active = now;
            if !self.active {
                self.link.setPaused(false);
                self.active = true;
            }
        } else if self.active && now.saturating_duration_since(self.last_active) >= IDLE_HOLDOVER {
            self.link.setPaused(true);
            self.active = false;
        }
    }
}

impl Drop for IosDisplayLink {
    fn drop(&mut self) {
        self.link.invalidate();
    }
}
