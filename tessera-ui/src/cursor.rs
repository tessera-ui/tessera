//! Cursor and touch input queues.
//!
//! ## Usage
//!
//! Track pointer positions and preserve ordered mouse, touch, and scroll
//! events.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

use crate::{Dp, PxPosition, time::Instant};

/// Pointer identifier used by input changes.
pub type PointerId = u64;
/// Pointer identifier reserved for mouse input.
pub const MOUSE_POINTER_ID: PointerId = 0;

/// Soft queue limit for compacting redundant motion samples during UI jank.
/// Gesture boundaries and scroll deltas are never evicted to meet this limit.
const KEEP_EVENTS_COUNT: usize = 128;

#[derive(Debug, Clone)]
struct TouchPointState {
    pointer_id: PointerId,
    last_position: PxPosition,
    start_position: PxPosition,
    last_update_time: Instant,
    generated_scroll_event: bool,
}

#[derive(Debug, Clone)]
struct TouchScrollConfig {
    min_move_threshold: Dp,
    enabled: bool,
}

impl Default for TouchScrollConfig {
    fn default() -> Self {
        Self {
            min_move_threshold: Dp(8.0),
            enabled: true,
        }
    }
}

/// Central state manager for cursor and touch interactions.
#[derive(Default)]
pub struct CursorState {
    next_touch_pointer_id: PointerId,
    /// Current cursor position, if any cursor is active.
    position: Option<PxPosition>,
    pointer_positions: HashMap<PointerId, Option<PxPosition>>,
    /// Pointer changes awaiting dispatch.
    events: VecDeque<PointerChange>,
    /// Active touch points mapped by their unique touch IDs.
    touch_points: HashMap<u64, TouchPointState>,
    /// Configuration settings for touch scrolling behavior.
    touch_scroll_config: TouchScrollConfig,
    /// If true, the cursor position will be cleared on the next frame.
    clear_position_on_next_frame: bool,
}

impl CursorState {
    pub(crate) fn frame_cleanup(&mut self) {
        if self.clear_position_on_next_frame {
            self.position = None;
            self.clear_position_on_next_frame = false;
        }
    }

    /// Adds a pointer change to the processing queue.
    ///
    /// Under backlog, motion samples may coalesce; scrolls and presses are kept.
    pub fn push_event(&mut self, mut event: PointerChange) {
        if event.position_snapshot().is_none() {
            let position = self
                .pointer_positions
                .get(&event.pointer_id)
                .copied()
                .unwrap_or({
                    if event.pointer_id == MOUSE_POINTER_ID {
                        None
                    } else {
                        self.position
                    }
                });
            event = event.with_position(position);
            self.position = position;
        }
        self.events.push_back(event);
        while self.events.len() > KEEP_EVENTS_COUNT {
            let redundant = self.events.iter().enumerate().find_map(|(index, queued)| {
                if !matches!(queued.content, CursorEventContent::Moved(_)) {
                    return None;
                }
                self.events
                    .iter()
                    .skip(index + 1)
                    .find(|next| next.pointer_id == queued.pointer_id)
                    .filter(|next| matches!(next.content, CursorEventContent::Moved(_)))
                    .map(|_| index)
            });
            if let Some(index) = redundant {
                self.events.remove(index);
            } else {
                break;
            }
        }
    }

    /// Updates the mouse position and current cursor position.
    ///
    /// Pass `None` to clear it. For another pointer, use
    /// [`Self::update_pointer_position`].
    pub fn update_position(&mut self, position: impl Into<Option<PxPosition>>) {
        self.update_pointer_position(MOUSE_POINTER_ID, position);
    }

    /// Updates one pointer's tracked position and the current cursor position.
    ///
    /// Use distinct identifiers for independent synthetic input streams.
    pub fn update_pointer_position(
        &mut self,
        pointer_id: PointerId,
        position: impl Into<Option<PxPosition>>,
    ) {
        let position = position.into();
        self.pointer_positions.insert(pointer_id, position);
        self.position = position;
    }

    /// Takes queued pointer changes in chronological order.
    pub fn take_events(&mut self) -> Vec<PointerChange> {
        self.events.drain(..).collect()
    }

    pub(crate) fn queued_events(&self) -> &VecDeque<PointerChange> {
        &self.events
    }

    /// Clears all cursor state and pending events.
    pub fn clear(&mut self) {
        self.events.clear();
        self.pointer_positions.clear();
        self.position = None;
        self.touch_points.clear();
        self.clear_position_on_next_frame = false;
    }

    /// Returns the current cursor position, if any.
    ///
    /// This is the last mouse or active touch position, if any.
    pub fn position(&self) -> Option<PxPosition> {
        self.position
    }

    /// Handles the start of a touch gesture.
    ///
    /// Registers a touch point and generates a press event.
    #[cfg(any(test, all(feature = "headless", not(target_family = "wasm"))))]
    pub fn handle_touch_start(&mut self, touch_id: u64, position: PxPosition) {
        self.handle_touch_start_at(touch_id, position, Instant::now());
    }

    pub(crate) fn handle_touch_start_at(
        &mut self,
        touch_id: u64,
        position: PxPosition,
        now: Instant,
    ) {
        self.clear_position_on_next_frame = false;
        let mut pointer_id = self.next_touch_pointer_id.wrapping_add(1);
        while pointer_id == MOUSE_POINTER_ID
            || self
                .touch_points
                .values()
                .any(|touch| touch.pointer_id == pointer_id)
        {
            pointer_id = pointer_id.wrapping_add(1);
        }
        self.next_touch_pointer_id = pointer_id;

        self.touch_points.insert(
            touch_id,
            TouchPointState {
                pointer_id,
                last_position: position,
                start_position: position,
                last_update_time: now,
                generated_scroll_event: false,
            },
        );
        self.update_pointer_position(pointer_id, position);
        let press_event = PointerChange::new(
            now,
            pointer_id,
            CursorEventContent::Pressed(PressKeyEventType::Left),
            GestureState::TapCandidate,
        );
        self.push_event(press_event);
    }

    /// Handles touch movement and generates scroll events when appropriate.
    ///
    /// Returns a scroll event after the movement threshold when scrolling is enabled.
    #[cfg(any(test, all(feature = "headless", not(target_family = "wasm"))))]
    pub fn handle_touch_move(
        &mut self,
        touch_id: u64,
        current_position: PxPosition,
    ) -> Option<PointerChange> {
        self.handle_touch_move_at(touch_id, current_position, Instant::now())
    }

    pub(crate) fn handle_touch_move_at(
        &mut self,
        touch_id: u64,
        current_position: PxPosition,
        now: Instant,
    ) -> Option<PointerChange> {
        let touch_state = self.touch_points.get_mut(&touch_id)?;
        let pointer_id = touch_state.pointer_id;
        let mut delta_x = current_position.x - touch_state.last_position.x;
        let mut delta_y = current_position.y - touch_state.last_position.y;
        let cumulative_x = current_position.x - touch_state.start_position.x;
        let cumulative_y = current_position.y - touch_state.start_position.y;
        let distance = cumulative_x.hypot(cumulative_y);
        let min_move_threshold = self.touch_scroll_config.min_move_threshold.to_pixels_f32();
        if self.touch_scroll_config.enabled
            && !touch_state.generated_scroll_event
            && distance >= min_move_threshold
        {
            touch_state.generated_scroll_event = true;
            let beyond_slop = (distance - min_move_threshold) / distance;
            delta_x = cumulative_x * beyond_slop;
            delta_y = cumulative_y * beyond_slop;
        }
        touch_state.last_position = current_position;
        touch_state.last_update_time = now;
        let dragging = touch_state.generated_scroll_event;
        let gesture_state = if dragging {
            GestureState::Dragged
        } else {
            GestureState::TapCandidate
        };
        self.update_pointer_position(pointer_id, current_position);
        self.push_event(PointerChange::new(
            now,
            pointer_id,
            CursorEventContent::Moved(current_position),
            gesture_state,
        ));
        (self.touch_scroll_config.enabled && dragging).then_some(
            PointerChange::new(
                now,
                pointer_id,
                CursorEventContent::Scroll(ScrollEventContent {
                    delta_x,
                    delta_y,
                    unit: ScrollDeltaUnit::Pixel,
                    source: ScrollEventSource::Touch,
                }),
                gesture_state,
            )
            .with_position(current_position),
        )
    }

    /// Ends a touch as a completed gesture and emits a release event.
    #[cfg(any(test, all(feature = "headless", not(target_family = "wasm"))))]
    pub fn handle_touch_end(&mut self, touch_id: u64) {
        self.handle_touch_end_at(touch_id, Instant::now());
    }

    #[cfg(any(
        test,
        feature = "testing",
        all(feature = "headless", not(target_family = "wasm"))
    ))]
    pub(crate) fn handle_touch_end_at(&mut self, touch_id: u64, now: Instant) {
        self.finish_touch(touch_id, false, now);
    }

    pub(crate) fn handle_touch_end_at_position(
        &mut self,
        touch_id: u64,
        position: PxPosition,
        now: Instant,
    ) {
        if let Some(touch_state) = self.touch_points.get_mut(&touch_id) {
            touch_state.last_position = position;
            touch_state.last_update_time = now;
            let distance = (position.x - touch_state.start_position.x)
                .hypot(position.y - touch_state.start_position.y);
            let min_move_threshold = self.touch_scroll_config.min_move_threshold.to_pixels_f32();
            if self.touch_scroll_config.enabled
                && !touch_state.generated_scroll_event
                && distance >= min_move_threshold
            {
                touch_state.generated_scroll_event = true;
            }
        }
        self.finish_touch(touch_id, false, now);
    }

    /// Cancels a touch gesture. Cancellation never produces a tap or fling.
    #[cfg(any(test, all(feature = "headless", not(target_family = "wasm"))))]
    pub fn handle_touch_cancel(&mut self, touch_id: u64) {
        self.handle_touch_cancel_at(touch_id, Instant::now());
    }

    pub(crate) fn handle_touch_cancel_at(&mut self, touch_id: u64, now: Instant) {
        self.finish_touch(touch_id, true, now);
    }

    fn finish_touch(&mut self, touch_id: u64, cancelled: bool, now: Instant) {
        let touch_state = match self.touch_points.remove(&touch_id) {
            Some(state) => state,
            None => return,
        };
        let was_drag = touch_state.generated_scroll_event;
        self.update_pointer_position(touch_state.pointer_id, touch_state.last_position);
        self.push_event(PointerChange::new(
            now,
            touch_state.pointer_id,
            if cancelled {
                CursorEventContent::Cancelled(PressKeyEventType::Left)
            } else {
                CursorEventContent::Released(PressKeyEventType::Left)
            },
            if cancelled || was_drag {
                GestureState::Dragged
            } else {
                GestureState::TapCandidate
            },
        ));
        self.pointer_positions.remove(&touch_state.pointer_id);
        if self.touch_points.is_empty() {
            self.clear_position_on_next_frame = true;
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum PointerPosition {
    #[default]
    Unspecified,
    At(PxPosition),
    Unavailable,
}

/// Represents a single pointer change with timing information.
#[derive(Debug, Clone)]
pub struct PointerChange {
    /// Timestamp indicating when this event occurred.
    pub timestamp: Instant,
    /// Pointer identifier for this input stream.
    pub pointer_id: PointerId,
    /// The specific type and data of this pointer change.
    pub content: CursorEventContent,
    /// Classification of the gesture associated with this event.
    ///
    /// Touch scrolling reports [`GestureState::Dragged`].
    pub gesture_state: GestureState,
    pub(crate) consumed: bool,
    pub(crate) tap_claimed: bool,
    pub(crate) scroll_discrete: Option<bool>,
    pub(crate) sampled_position: PointerPosition,
    pub(crate) live_consumption: Option<Rc<RefCell<PointerConsumption>>>,
}

impl PointerChange {
    /// Creates an unconsumed pointer sample with an explicit event timestamp.
    pub fn new(
        timestamp: Instant,
        pointer_id: PointerId,
        content: CursorEventContent,
        gesture_state: GestureState,
    ) -> Self {
        Self {
            timestamp,
            pointer_id,
            content,
            gesture_state,
            sampled_position: Default::default(),
            consumed: false,
            tap_claimed: false,
            scroll_discrete: None,
            live_consumption: None,
        }
    }

    /// Associates the sample with its window position at the time of input.
    ///
    /// Passing `None` records an unavailable position rather than using a later
    /// cursor location. Movement events always use their own coordinates.
    pub fn with_position(mut self, position: impl Into<Option<PxPosition>>) -> Self {
        self.sampled_position = match position.into() {
            Some(position) => PointerPosition::At(position),
            None => PointerPosition::Unavailable,
        };
        self
    }

    /// Returns the sample's recorded absolute position, when available.
    pub fn position(&self) -> Option<PxPosition> {
        self.position_snapshot().flatten()
    }

    pub(crate) fn position_snapshot(&self) -> Option<Option<PxPosition>> {
        if let CursorEventContent::Moved(position) = self.content {
            return Some(Some(position));
        }
        match self.sampled_position {
            PointerPosition::Unspecified => None,
            PointerPosition::At(position) => Some(Some(position)),
            PointerPosition::Unavailable => Some(None),
        }
    }

    pub(crate) fn resolved_position(&self, fallback: Option<PxPosition>) -> Option<PxPosition> {
        self.position_snapshot().unwrap_or(fallback)
    }

    /// Returns whether this scroll sample represents a discrete wheel step.
    ///
    /// The classification follows the original input when an ancestor
    /// receives a smaller remainder or a different coordinate space.
    pub fn is_discrete_scroll(&self) -> bool {
        self.scroll_discrete.unwrap_or_else(|| {
            matches!(&self.content, CursorEventContent::Scroll(event)
                if crate::scroll::is_discrete_wheel(event))
        })
    }

    /// Marks this change as consumed.
    pub fn consume(&mut self) {
        self.consumed = true;
        if let Some(consumed) = &self.live_consumption {
            consumed.borrow_mut().consumed.insert(self.pointer_id);
        }
    }

    /// Returns whether this change has already been consumed.
    pub fn is_consumed(&self) -> bool {
        self.consumed
            || self
                .live_consumption
                .as_ref()
                .is_some_and(|consumed| consumed.borrow().consumed.contains(&self.pointer_id))
    }

    pub(crate) fn block_propagation(
        &self,
        node_id: indextree::NodeId,
        pass: crate::PointerEventPass,
    ) {
        if let Some(consumption) = &self.live_consumption {
            consumption
                .borrow_mut()
                .blocked
                .insert(self.pointer_id, (node_id, pass));
        }
    }

    pub(crate) fn propagation_blocker(
        &self,
    ) -> Option<(indextree::NodeId, crate::PointerEventPass)> {
        self.live_consumption
            .as_ref()
            .and_then(|consumption| consumption.borrow().blocked.get(&self.pointer_id).copied())
    }

    /// Claims a press for one tap detector without consuming the sample.
    ///
    /// Returns `false` for a non-press sample or a press already claimed by
    /// another detector. Drag and scroll observers can still inspect it.
    pub fn claim_tap_press(&mut self) -> bool {
        if self.tap_claimed || !matches!(self.content, CursorEventContent::Pressed(_)) {
            return false;
        }
        if let Some(consumption) = &self.live_consumption
            && !consumption.borrow_mut().tap_claimed.insert(self.pointer_id)
        {
            return false;
        }
        self.tap_claimed = true;
        true
    }

    pub(crate) fn is_tap_claimed(&self) -> bool {
        self.tap_claimed
            || self.live_consumption.as_ref().is_some_and(|consumption| {
                consumption.borrow().tap_claimed.contains(&self.pointer_id)
            })
    }
}

#[derive(Debug, Default)]
pub(crate) struct PointerConsumption {
    consumed: HashSet<PointerId>,
    tap_claimed: HashSet<PointerId>,
    blocked: HashMap<PointerId, (indextree::NodeId, crate::PointerEventPass)>,
}

/// Contains scroll movement data for scroll events.
///
/// Positive values move content right/down.
#[derive(Debug, Clone, PartialEq)]
pub struct ScrollEventContent {
    /// Horizontal scroll distance in pixels.
    pub delta_x: f32,
    /// Vertical scroll distance in pixels.
    pub delta_y: f32,
    /// Unit used by the originating platform event.
    pub unit: ScrollDeltaUnit,
    /// The input source that produced the scroll event.
    pub source: ScrollEventSource,
}

impl ScrollEventContent {
    /// Returns the horizontal and vertical delta in physical pixels.
    pub fn pixel_delta(&self) -> (f32, f32) {
        crate::scroll::normalize_platform_scroll_delta(
            self.delta_x,
            self.delta_y,
            self.unit,
            self.source,
        )
    }

    /// Converts the sample to pixels so handlers can forward the remaining distance.
    pub fn normalize_to_pixels(&mut self) {
        (self.delta_x, self.delta_y) = self.pixel_delta();
        self.unit = ScrollDeltaUnit::Pixel;
    }

    pub(crate) fn from_wheel(delta: winit::event::MouseScrollDelta) -> Self {
        let (delta_x, delta_y, unit) = match delta {
            winit::event::MouseScrollDelta::LineDelta(x, y) => (x, y, ScrollDeltaUnit::Line),
            winit::event::MouseScrollDelta::PixelDelta(delta) => {
                (delta.x as f32, delta.y as f32, ScrollDeltaUnit::Pixel)
            }
        };
        Self {
            delta_x,
            delta_y,
            unit,
            source: ScrollEventSource::Wheel,
        }
    }
}

/// Enumeration of all possible cursor event types.
#[derive(Debug, Clone, PartialEq)]
pub enum CursorEventContent {
    /// The pointer moved to a new absolute position.
    Moved(PxPosition),
    /// A cursor button or touch point was pressed.
    Pressed(PressKeyEventType),
    /// A cursor button or touch point was released.
    Released(PressKeyEventType),
    /// A touch point was cancelled by the platform.
    Cancelled(PressKeyEventType),
    /// A scroll action occurred (mouse wheel or touch drag).
    Scroll(ScrollEventContent),
}

/// Describes the high-level gesture classification of a cursor event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GestureState {
    /// Indicates the event is part of a potential tap/click interaction.
    #[default]
    TapCandidate,
    /// Indicates the event happened during a drag/scroll gesture.
    Dragged,
}

impl CursorEventContent {
    /// Converts left, right, or middle button presses and releases; other
    /// buttons return `None`.
    pub fn from_press_event(
        state: winit::event::ElementState,
        button: winit::event::MouseButton,
    ) -> Option<Self> {
        let event_type = match button {
            winit::event::MouseButton::Left => PressKeyEventType::Left,
            winit::event::MouseButton::Right => PressKeyEventType::Right,
            winit::event::MouseButton::Middle => PressKeyEventType::Middle,
            _ => return None,
        };
        let state = match state {
            winit::event::ElementState::Pressed => Self::Pressed(event_type),
            winit::event::ElementState::Released => Self::Released(event_type),
        };
        Some(state)
    }

    /// Creates a scroll event preserving the platform's line or pixel units.
    pub fn from_scroll_event(delta: winit::event::MouseScrollDelta) -> Self {
        Self::Scroll(ScrollEventContent::from_wheel(delta))
    }
}

/// Represents the different types of cursor buttons or touch interactions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PressKeyEventType {
    /// The primary mouse button (typically left button) or primary touch.
    Left,
    /// The secondary mouse button (typically right button).
    Right,
    /// The middle mouse button (typically scroll wheel click).
    Middle,
}

/// Indicates the input source for a scroll event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollEventSource {
    /// Scroll generated from a touch drag gesture.
    Touch,
    /// Scroll generated by a mouse wheel or trackpad.
    Wheel,
}

/// Indicates the unit used by the platform to describe a scroll delta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollDeltaUnit {
    /// Delta is expressed as a logical number of lines or wheel steps.
    Line,
    /// Delta is expressed in pixels.
    Pixel,
}

#[cfg(test)]
mod queue_tests {
    use super::*;
    use crate::Px;
    #[test]
    fn long_frame_preserves_touch_boundaries_and_displacement() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut cursor = CursorState::default();
        cursor.handle_touch_start(1, PxPosition::ZERO);
        for x in 1..=300 {
            if let Some(scroll) = cursor.handle_touch_move(1, PxPosition::new(Px(x), Px(0))) {
                cursor.push_event(scroll);
            }
        }
        cursor.handle_touch_end(1);
        let events = cursor.take_events();
        assert!(matches!(events[0].content, CursorEventContent::Pressed(_)));
        assert!(matches!(
            events
                .last()
                .expect("touch end must enqueue a release")
                .content,
            CursorEventContent::Released(_)
        ));
        let distance: f32 = events
            .iter()
            .filter_map(|event| match &event.content {
                CursorEventContent::Scroll(scroll) => Some(scroll.delta_x),
                _ => None,
            })
            .sum();
        assert!((distance - 292.0).abs() < 0.001);
    }
}
#[cfg(test)]
mod tests {
    use super::{CursorEventContent, CursorState, GestureState, PxPosition};
    use crate::Px;

    fn position(x: i32) -> PxPosition {
        PxPosition::new(Px::new(x), Px::ZERO)
    }

    #[test]
    fn queued_samples_keep_their_original_positions_including_unavailable_positions() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut cursor = CursorState::default();
        let sample = |content| {
            super::PointerChange::new(
                crate::time::Instant::now(),
                super::MOUSE_POINTER_ID,
                content,
                GestureState::TapCandidate,
            )
        };
        cursor.update_position(position(10));
        cursor.push_event(sample(CursorEventContent::Pressed(
            super::PressKeyEventType::Left,
        )));
        cursor.update_position(position(20));
        cursor.push_event(sample(CursorEventContent::Released(
            super::PressKeyEventType::Left,
        )));
        cursor.update_position(None);
        cursor.push_event(sample(CursorEventContent::Pressed(
            super::PressKeyEventType::Left,
        )));
        cursor.update_position(position(30));
        let events = cursor.take_events();
        assert_eq!(
            events
                .iter()
                .map(super::PointerChange::position)
                .collect::<Vec<_>>(),
            [Some(position(10)), Some(position(20)), None]
        );
        assert_eq!(events[2].resolved_position(Some(position(30))), None);
        let legacy = sample(CursorEventContent::Pressed(super::PressKeyEventType::Left));
        assert_eq!(
            legacy.resolved_position(Some(position(30))),
            Some(position(30))
        );
    }

    #[test]
    fn independent_pointers_and_delayed_touch_scroll_keep_their_own_positions() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut cursor = CursorState::default();
        cursor.update_position(position(100));
        cursor.handle_touch_start(1, position(0));
        cursor.handle_touch_start(2, position(20));
        let scroll = cursor
            .handle_touch_move(1, position(10))
            .expect("test fixture provides position");
        cursor.handle_touch_move(2, position(50));
        cursor.push_event(scroll);
        cursor.handle_touch_end(1);
        cursor.push_event(super::PointerChange::new(
            crate::time::Instant::now(),
            super::MOUSE_POINTER_ID,
            CursorEventContent::Pressed(super::PressKeyEventType::Left),
            GestureState::TapCandidate,
        ));
        let events = cursor.take_events();
        assert_eq!(events[0].position(), Some(position(0)));
        assert_eq!(events[1].position(), Some(position(20)));
        assert_eq!(events[4].position(), Some(position(10)));
        assert_eq!(events[5].position(), Some(position(10)));
        assert_eq!(events[6].position(), Some(position(100)));
    }

    #[test]
    fn platform_touch_identifiers_never_alias_mouse_and_keep_their_pointer_identity() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut cursor = CursorState::default();
        cursor.handle_touch_start(0, position(0));
        cursor.handle_touch_start(u64::MAX, position(10));
        let start = cursor.take_events();
        let first = start[0].pointer_id;
        let second = start[1].pointer_id;
        assert_ne!(first, super::MOUSE_POINTER_ID);
        assert_ne!(second, super::MOUSE_POINTER_ID);
        assert_ne!(first, second);
        cursor.handle_touch_move(0, position(2));
        cursor.handle_touch_end(0);
        cursor.handle_touch_cancel(u64::MAX);
        let end = cursor.take_events();
        assert_eq!(end[0].pointer_id, first);
        assert_eq!(end[1].pointer_id, first);
        assert_eq!(end[2].pointer_id, second);

        cursor.next_touch_pointer_id = u64::MAX;
        cursor.handle_touch_start(5, position(0));
        assert_ne!(cursor.take_events()[0].pointer_id, super::MOUSE_POINTER_ID);
    }

    #[test]
    fn touch_slop_is_cumulative_and_follow_up_micro_moves_scroll() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut cursor = CursorState::default();
        cursor.handle_touch_start(1, position(0));
        assert!(cursor.handle_touch_move(1, position(4)).is_none());
        assert!(cursor.handle_touch_move(1, position(7)).is_none());
        let first = cursor
            .handle_touch_move(1, position(9))
            .expect("slop crossed");
        assert_eq!(first.gesture_state, GestureState::Dragged);
        let second = cursor
            .handle_touch_move(1, position(10))
            .expect("drag remains active");
        assert_eq!(second.gesture_state, GestureState::Dragged);
        assert!(
            matches!(second.content, CursorEventContent::Scroll(scroll) if scroll.delta_x == 1.0)
        );
    }

    #[test]
    fn touch_slop_scales_with_display_density() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let prev_scale = crate::dp::scale_factor();
        crate::dp::set_scale_factor(3.5);
        let mut cursor = CursorState::default();
        cursor.handle_touch_start(1, position(0));
        assert!(cursor.handle_touch_move(1, position(20)).is_none());
        cursor.handle_touch_end(1);
        let tap_events = cursor.take_events();
        assert_eq!(
            tap_events.last().map(|event| event.gesture_state),
            Some(GestureState::TapCandidate)
        );

        cursor.handle_touch_start(2, position(0));
        let drag = cursor
            .handle_touch_move(2, position(29))
            .expect("8dp (28px at 3.5x) slop crossed");
        assert_eq!(drag.gesture_state, GestureState::Dragged);
        crate::dp::set_scale_factor(prev_scale);
    }

    #[test]
    fn cancelled_touch_is_not_a_tap_boundary() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut cursor = CursorState::default();
        cursor.handle_touch_start(1, position(0));
        cursor.handle_touch_cancel(1);
        let events = cursor.take_events();
        assert!(matches!(
            events.last().map(|event| &event.content),
            Some(CursorEventContent::Cancelled(_))
        ));
        assert_eq!(
            events.last().map(|event| event.gesture_state),
            Some(GestureState::Dragged)
        );
    }

    #[test]
    fn touch_end_at_position_preserves_final_coordinates_and_drag_state() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut cursor = CursorState::default();
        let now = super::Instant::now();
        cursor.handle_touch_start_at(1, position(0), now);
        cursor.handle_touch_end_at_position(1, position(64), now);
        let events = cursor.take_events();
        let last = events.last().expect("released event");
        assert!(matches!(
            last.content,
            CursorEventContent::Released(super::PressKeyEventType::Left)
        ));
        assert_eq!(last.position(), Some(position(64)));
        assert_eq!(last.gesture_state, GestureState::Dragged);
    }
}
