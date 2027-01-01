use std::{
    collections::VecDeque,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use jni::{
    JNIEnv, JavaVM, NativeMethod,
    objects::{GlobalRef, JObject, JValue},
    sys::{jfloat, jint, jlong},
};
use parking_lot::Mutex;
use winit::platform::android::activity::AndroidApp;

use crate::{PxPosition, time::Instant};

const MAX_BUFFERED_SAMPLES: usize = 512;

#[derive(Clone, Copy, Debug)]
pub(crate) struct AndroidTouchSample {
    pub(crate) pointer_id: u64,
    pub(crate) phase: jint,
    pub(crate) position: PxPosition,
    pub(crate) timestamp: Instant,
}

struct ClockAnchor {
    uptime_ms: i64,
    instant: Instant,
}

#[derive(Default)]
struct SampleBuffer {
    anchor: Option<ClockAnchor>,
    last_instant: Option<Instant>,
    samples: VecDeque<AndroidTouchSample>,
}

impl SampleBuffer {
    fn map_uptime(&mut self, phase: jint, uptime_ms: i64, now: Instant) -> Instant {
        if uptime_ms <= 0 {
            return now;
        }
        let candidate = self.anchor.as_ref().map(|anchor| {
            let delta_ms = uptime_ms - anchor.uptime_ms;
            if delta_ms >= 0 {
                anchor
                    .instant
                    .checked_add(Duration::from_millis(delta_ms as u64))
                    .unwrap_or(now)
            } else {
                anchor
                    .instant
                    .checked_sub(Duration::from_millis((-delta_ms) as u64))
                    .unwrap_or(anchor.instant)
            }
        });
        let mapped = match candidate {
            Some(mapped)
                if phase != 0
                    || (mapped <= now
                        && now.saturating_duration_since(mapped) <= Duration::from_millis(200)) =>
            {
                mapped
            }
            _ => {
                self.anchor = Some(ClockAnchor {
                    uptime_ms,
                    instant: now,
                });
                now
            }
        };
        let monotonic = match self.last_instant {
            Some(prev) if mapped < prev => prev,
            _ => mapped,
        };
        self.last_instant = Some(monotonic);
        monotonic
    }

    fn push(&mut self, pointer_id: u64, phase: jint, x: f32, y: f32, uptime_ms: i64) {
        if !x.is_finite() || !y.is_finite() {
            return;
        }
        let timestamp = self.map_uptime(phase, uptime_ms, Instant::now());
        if self.samples.len() >= MAX_BUFFERED_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(AndroidTouchSample {
            pointer_id,
            phase,
            position: PxPosition::from_f32_xy(x, y),
            timestamp,
        });
    }

    fn take_samples(
        &mut self,
        pointer_id: u64,
        phase: winit::event::TouchPhase,
    ) -> (Vec<AndroidTouchSample>, Option<Instant>) {
        if self.samples.is_empty() {
            return (Vec::new(), None);
        }
        let target_phase = match phase {
            winit::event::TouchPhase::Started => 0,
            winit::event::TouchPhase::Moved => 2,
            winit::event::TouchPhase::Ended => 3,
            winit::event::TouchPhase::Cancelled => 4,
        };
        let mut historical = Vec::new();
        let mut terminal_time = None;
        match phase {
            winit::event::TouchPhase::Started => {
                if !self
                    .samples
                    .iter()
                    .any(|entry| entry.pointer_id == pointer_id && entry.phase == 0)
                {
                    return (historical, None);
                }
                let mut idx = 0;
                while idx < self.samples.len() {
                    let entry = self.samples[idx];
                    if entry.pointer_id != pointer_id {
                        idx += 1;
                        continue;
                    }
                    self.samples.remove(idx);
                    if entry.phase == 0 {
                        terminal_time = Some(entry.timestamp);
                        break;
                    }
                }
            }
            winit::event::TouchPhase::Moved => {
                let mut idx = 0;
                while idx < self.samples.len() {
                    let entry = self.samples[idx];
                    if entry.pointer_id != pointer_id {
                        idx += 1;
                        continue;
                    }
                    if entry.phase == 1 {
                        if let Some(removed) = self.samples.remove(idx) {
                            historical.push(removed);
                        }
                        continue;
                    }
                    if entry.phase == 0 {
                        // Drop stale start entry so moved samples never stall behind it.
                        self.samples.remove(idx);
                        continue;
                    }
                    if entry.phase == 2 {
                        if let Some(removed) = self.samples.remove(idx) {
                            terminal_time = Some(removed.timestamp);
                        }
                        break;
                    }
                    // Encountered Ended/Cancelled before a matching Moved; stop without consuming it.
                    break;
                }
            }
            winit::event::TouchPhase::Ended | winit::event::TouchPhase::Cancelled => {
                if !self
                    .samples
                    .iter()
                    .any(|entry| entry.pointer_id == pointer_id && entry.phase == target_phase)
                {
                    return (historical, None);
                }
                let mut idx = 0;
                while idx < self.samples.len() {
                    let entry = self.samples[idx];
                    if entry.pointer_id != pointer_id {
                        idx += 1;
                        continue;
                    }
                    self.samples.remove(idx);
                    if entry.phase == target_phase {
                        terminal_time = Some(entry.timestamp);
                        break;
                    }
                }
            }
        }
        (historical, terminal_time)
    }
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static BUFFER: LazyLock<Mutex<SampleBuffer>> =
    LazyLock::new(|| Mutex::new(SampleBuffer::default()));

pub(crate) struct TouchHistoryBridge {
    vm: JavaVM,
    activity: GlobalRef,
}

impl TouchHistoryBridge {
    pub(crate) fn new(app: &AndroidApp) -> Option<Self> {
        // SAFETY: Android owns the VM and keeps the Activity reference alive.
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) }.ok()?;
        let activity = {
            let mut env = vm.attach_current_thread().ok()?;
            let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
            let class = env.get_object_class(&activity).ok()?;
            if env
                .get_method_id(&class, "setTesseraTouchHistoryEnabled", "(Z)V")
                .is_err()
            {
                let _ = env.exception_clear();
                return None;
            }
            if let Err(error) = env.register_native_methods(
                class,
                &[NativeMethod {
                    name: "recordTesseraTouchSample".into(),
                    sig: "(IIFFJ)V".into(),
                    fn_ptr: record_sample as *mut _,
                }],
            ) {
                let _ = env.exception_clear();
                tracing::warn!(%error, "Failed to register Android touch history callback");
                return None;
            }
            let global = env.new_global_ref(activity).ok()?;
            if env
                .call_method(
                    global.as_obj(),
                    "setTesseraTouchHistoryEnabled",
                    "(Z)V",
                    &[JValue::Bool(1)],
                )
                .is_err()
            {
                let _ = env.exception_clear();
                return None;
            }
            global
        };
        BUFFER.lock().samples.clear();
        ACTIVE.store(true, Ordering::Release);
        Some(Self { vm, activity })
    }
}

impl Drop for TouchHistoryBridge {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
        if let Ok(mut env) = self.vm.attach_current_thread() {
            let _ = env.call_method(
                self.activity.as_obj(),
                "setTesseraTouchHistoryEnabled",
                "(Z)V",
                &[JValue::Bool(0)],
            );
            let _ = env.exception_clear();
        }
        BUFFER.lock().samples.clear();
    }
}

extern "system" fn record_sample(
    _env: JNIEnv<'_>,
    _activity: JObject<'_>,
    pointer_id: jint,
    phase: jint,
    x: jfloat,
    y: jfloat,
    uptime_ms: jlong,
) {
    if !ACTIVE.load(Ordering::Acquire) || pointer_id < 0 {
        return;
    }
    BUFFER
        .lock()
        .push(pointer_id as u64, phase, x, y, uptime_ms);
}

/// Drains buffered historical move samples and returns the terminal timestamp for `(pointer_id, phase)`.
///
/// `phase`: `0` = Started, `1` = Moved (historical), `2` = Moved (terminal), `3` = Ended, `4` = Cancelled.
pub(crate) fn take_touch_samples(
    pointer_id: u64,
    phase: winit::event::TouchPhase,
) -> (Vec<AndroidTouchSample>, Option<Instant>) {
    if !ACTIVE.load(Ordering::Acquire) {
        return (Vec::new(), None);
    }
    BUFFER.lock().take_samples(pointer_id, phase)
}
