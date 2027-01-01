//! Preserves browser hardware `PointerEvent.timeStamp` values for touch input on WASM.

use std::{cell::RefCell, collections::VecDeque, rc::Rc, time::Duration};

use js_sys::Array;
use wasm_bindgen::{JsCast, JsValue, closure::Closure, prelude::wasm_bindgen};
use web_sys::{AddEventListenerOptions, HtmlCanvasElement, PointerEvent};

use crate::time::Instant;

const MAX_BUFFERED_TIMESTAMPS: usize = 512;

#[derive(Clone, Copy, Debug)]
struct TouchTimestampSample {
    pointer_id: u64,
    phase: u8,
    timestamp: Instant,
}

struct ClockAnchor {
    event_ms: f64,
    instant: Instant,
}

#[derive(Default)]
struct TimestampBuffer {
    anchor: Option<ClockAnchor>,
    last_instant: Option<Instant>,
    samples: VecDeque<TouchTimestampSample>,
}

impl TimestampBuffer {
    fn map_event_timestamp(&mut self, phase: u8, event_ms: f64) -> Instant {
        let now = Instant::now();
        if !event_ms.is_finite() || event_ms < 0.0 {
            return now;
        }
        let mapped = if phase == 0 || self.anchor.is_none() {
            let perf_now = web_sys::window()
                .and_then(|window| window.performance())
                .map(|perf| perf.now());
            let anchor_event_ms = perf_now
                .filter(|value| value.is_finite())
                .unwrap_or(event_ms);
            self.anchor = Some(ClockAnchor {
                event_ms: anchor_event_ms,
                instant: now,
            });
            let delta_ms = event_ms - anchor_event_ms;
            if delta_ms >= 0.0 {
                now.checked_add(Duration::from_secs_f64(delta_ms / 1000.0))
                    .unwrap_or(now)
            } else {
                now.checked_sub(Duration::from_secs_f64(-delta_ms / 1000.0))
                    .unwrap_or(now)
            }
        } else if let Some(anchor) = &self.anchor {
            let delta_ms = event_ms - anchor.event_ms;
            if delta_ms >= 0.0 {
                anchor
                    .instant
                    .checked_add(Duration::from_secs_f64(delta_ms / 1000.0))
                    .unwrap_or(now)
            } else {
                anchor
                    .instant
                    .checked_sub(Duration::from_secs_f64(-delta_ms / 1000.0))
                    .unwrap_or(anchor.instant)
            }
        } else {
            now
        };
        let monotonic = match self.last_instant {
            Some(prev) if mapped < prev => prev,
            _ => mapped,
        };
        self.last_instant = Some(monotonic);
        monotonic
    }

    fn push(&mut self, pointer_id: u64, phase: u8, event_ms: f64) {
        let timestamp = self.map_event_timestamp(phase, event_ms);
        if self.samples.len() >= MAX_BUFFERED_TIMESTAMPS {
            self.samples.pop_front();
        }
        self.samples.push_back(TouchTimestampSample {
            pointer_id,
            phase,
            timestamp,
        });
    }

    fn take(&mut self, pointer_id: u64, phase: winit::event::TouchPhase) -> Option<Instant> {
        if self.samples.is_empty() {
            return None;
        }
        let target_phase: u8 = match phase {
            winit::event::TouchPhase::Started => 0,
            winit::event::TouchPhase::Moved => 1,
            winit::event::TouchPhase::Ended => 2,
            winit::event::TouchPhase::Cancelled => 3,
        };
        if !self
            .samples
            .iter()
            .any(|entry| entry.pointer_id == pointer_id && entry.phase == target_phase)
        {
            return None;
        }
        let mut idx = 0;
        while idx < self.samples.len() {
            let entry = self.samples[idx];
            if entry.pointer_id != pointer_id {
                idx += 1;
                continue;
            }
            if target_phase == 1 {
                if entry.phase == 0 {
                    self.samples.remove(idx);
                    continue;
                }
                if entry.phase == 1 {
                    return self.samples.remove(idx).map(|removed| removed.timestamp);
                }
                return None;
            }
            self.samples.remove(idx);
            if entry.phase == target_phase {
                return Some(entry.timestamp);
            }
        }
        None
    }
}

thread_local! {
    static BUFFER: RefCell<TimestampBuffer> = RefCell::new(TimestampBuffer::default());
}

#[wasm_bindgen]
extern "C" {
    type PointerCoalescedEvents;

    #[wasm_bindgen(method, getter, js_name = getCoalescedEvents)]
    fn has_get_coalesced_events(this: &PointerCoalescedEvents) -> JsValue;

    #[wasm_bindgen(method, js_name = getCoalescedEvents)]
    fn get_coalesced_events(this: &PointerCoalescedEvents) -> Array;
}

fn push_pointer_event(event: &PointerEvent, phase: u8) {
    if event.pointer_type() != "touch" {
        return;
    }
    let pointer_id = event.pointer_id();
    if pointer_id < 0 {
        return;
    }
    let pointer_id = pointer_id as u64;
    BUFFER.with(|buffer| {
        let mut buffer = buffer.borrow_mut();
        if phase == 1 {
            let coalesced: &PointerCoalescedEvents = event.unchecked_ref();
            if !coalesced.has_get_coalesced_events().is_undefined() {
                let items = coalesced.get_coalesced_events();
                if items.length() > 0 {
                    for item in items.iter() {
                        let sample: PointerEvent = item.unchecked_into();
                        buffer.push(pointer_id, phase, sample.time_stamp());
                    }
                    return;
                }
            }
        }
        buffer.push(pointer_id, phase, event.time_stamp());
    });
}

struct ListenerRegistration {
    canvas: HtmlCanvasElement,
    event_type: &'static str,
    closure: Closure<dyn FnMut(PointerEvent)>,
}

impl Drop for ListenerRegistration {
    fn drop(&mut self) {
        let _ = self.canvas.remove_event_listener_with_callback_and_bool(
            self.event_type,
            self.closure.as_ref().unchecked_ref(),
            true,
        );
    }
}

/// Passive capture-phase listener bridge recording browser touch timestamps.
pub(crate) struct WebTouchHistoryBridge {
    _listeners: Rc<Vec<ListenerRegistration>>,
}

impl WebTouchHistoryBridge {
    pub(crate) fn new(canvas: &HtmlCanvasElement) -> Option<Self> {
        BUFFER.with(|buffer| {
            let mut buffer = buffer.borrow_mut();
            buffer.samples.clear();
            buffer.anchor = None;
            buffer.last_instant = None;
        });
        let specs: [(&'static str, u8); 4] = [
            ("pointerdown", 0),
            ("pointermove", 1),
            ("pointerup", 2),
            ("pointercancel", 3),
        ];
        let options = AddEventListenerOptions::new();
        options.set_capture(true);
        options.set_passive(true);
        let mut listeners = Vec::with_capacity(specs.len());
        for (event_type, phase) in specs {
            let closure = Closure::<dyn FnMut(PointerEvent)>::new(move |event: PointerEvent| {
                push_pointer_event(&event, phase);
            });
            if canvas
                .add_event_listener_with_callback_and_add_event_listener_options(
                    event_type,
                    closure.as_ref().unchecked_ref(),
                    &options,
                )
                .is_err()
            {
                return None;
            }
            listeners.push(ListenerRegistration {
                canvas: canvas.clone(),
                event_type,
                closure,
            });
        }
        Some(Self {
            _listeners: Rc::new(listeners),
        })
    }
}

impl Drop for WebTouchHistoryBridge {
    fn drop(&mut self) {
        BUFFER.with(|buffer| {
            let mut buffer = buffer.borrow_mut();
            buffer.samples.clear();
            buffer.anchor = None;
            buffer.last_instant = None;
        });
    }
}

pub(crate) fn take_touch_timestamp(
    pointer_id: u64,
    phase: winit::event::TouchPhase,
) -> Option<Instant> {
    BUFFER.with(|buffer| buffer.borrow_mut().take(pointer_id, phase))
}
