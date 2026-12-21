//! Native floating text context menus for mobile and touch platforms.
//!
//! ## Usage
//!
//! Present OS-level floating text selection menus (`ActionMode.TYPE_FLOATING`
//! with `ACTION_PROCESS_TEXT` on Android, `UIEditMenuInteraction` on iOS 16+)
//! anchored to selection rectangles in custom-rendered text editors.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    task::{Poll, Waker},
};

use parking_lot::Mutex;
use tessera_ui::{Plugin, PluginContext, PluginResult, with_plugin};

#[cfg(target_os = "android")]
mod android;
#[cfg(target_os = "ios")]
mod ios;

/// Opaque session identifier isolating concurrent text input controls.
pub type TextContextMenuSessionId = u64;

/// Shared thread-safe inbox of pending menu actions and session task wakers.
#[derive(Default)]
pub(crate) struct MenuActionInbox {
    actions: VecDeque<(TextContextMenuSessionId, TextContextMenuAction)>,
    wakers: HashMap<TextContextMenuSessionId, Waker>,
}

impl MenuActionInbox {
    #[cfg(any(target_os = "android", target_os = "ios", test))]
    pub(crate) fn push(
        &mut self,
        session_id: TextContextMenuSessionId,
        action: TextContextMenuAction,
    ) {
        self.actions.push_back((session_id, action));
        if let Some(waker) = self.wakers.remove(&session_id) {
            waker.wake();
        }
    }

    fn drain_for_session(
        &mut self,
        session_id: TextContextMenuSessionId,
        active_session: Option<TextContextMenuSessionId>,
    ) -> Vec<TextContextMenuAction> {
        if self.actions.is_empty() {
            return Vec::new();
        }
        let mut matched = Vec::new();
        let mut remaining = VecDeque::with_capacity(self.actions.len());
        while let Some((target_session, action)) = self.actions.pop_front() {
            if target_session == session_id {
                matched.push(action);
            } else if active_session == Some(target_session) {
                remaining.push_back((target_session, action));
            }
        }
        self.actions = remaining;
        matched
    }

    fn register_waker(&mut self, session_id: TextContextMenuSessionId, waker: &Waker) {
        match self.wakers.get_mut(&session_id) {
            Some(existing) if existing.will_wake(waker) => {}
            Some(existing) => *existing = waker.clone(),
            None => {
                self.wakers.insert(session_id, waker.clone());
            }
        }
    }

    fn remove_waker(&mut self, session_id: TextContextMenuSessionId) {
        self.wakers.remove(&session_id);
    }
}

pub(crate) type SharedMenuActionInbox = Arc<Mutex<MenuActionInbox>>;

static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

/// Allocates a unique session identifier for a text editor instance.
pub fn next_session_id() -> TextContextMenuSessionId {
    NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed)
}

/// User action selected from a platform-native floating text context menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextContextMenuAction {
    /// Cut the active selection into the system clipboard.
    Cut,
    /// Copy the active selection into the system clipboard.
    Copy,
    /// Paste system clipboard contents into the active editor.
    Paste,
    /// Select the entire text buffer of the active editor.
    SelectAll,
    /// Replace the active selection with processed text (such as Android
    /// `ACTION_PROCESS_TEXT` translation or text transformation results).
    ReplaceSelection(String),
    /// The native floating menu was dismissed by the user or host OS without
    /// performing a direct edit action.
    Dismissed,
}

/// Selection or caret bounding box in window physical pixel coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextContextMenuRect {
    /// Left edge in window physical pixels.
    pub left: f32,
    /// Top edge in window physical pixels.
    pub top: f32,
    /// Right edge in window physical pixels.
    pub right: f32,
    /// Bottom edge in window physical pixels.
    pub bottom: f32,
}

impl TextContextMenuRect {
    /// Creates a physical pixel anchor rectangle.
    pub const fn new(left: f32, top: f32, right: f32, bottom: f32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    fn approx_eq(self, other: Self) -> bool {
        (self.left - other.left).abs() <= 0.5
            && (self.top - other.top).abs() <= 0.5
            && (self.right - other.right).abs() <= 0.5
            && (self.bottom - other.bottom).abs() <= 0.5
    }
}

/// Parameters describing the anchor bounds and available actions of a native
/// floating text context menu.
#[derive(Clone, Debug, PartialEq)]
pub struct TextContextMenuRequest {
    /// Selection or caret anchor bounds in window physical pixels.
    pub rect: TextContextMenuRect,
    /// Plain text currently selected in the editor (empty when collapsed or
    /// obscured/password-protected).
    pub selected_text: String,
    /// Whether the Cut action is available.
    pub can_cut: bool,
    /// Whether the Copy action is available.
    pub can_copy: bool,
    /// Whether the Paste action is available.
    pub can_paste: bool,
    /// Whether the Select All action is available.
    pub can_select_all: bool,
    /// Whether the editor is read-only.
    pub read_only: bool,
    /// Whether to emit a platform haptic pulse when presenting the menu.
    pub haptic_feedback: bool,
}

impl TextContextMenuRequest {
    fn has_any_action(&self) -> bool {
        self.can_cut || self.can_copy || self.can_paste || self.can_select_all
    }

    fn same_visual_state(&self, other: &Self) -> bool {
        self.rect.approx_eq(other.rect)
            && self.selected_text == other.selected_text
            && self.can_cut == other.can_cut
            && self.can_copy == other.can_copy
            && self.can_paste == other.can_paste
            && self.can_select_all == other.can_select_all
            && self.read_only == other.read_only
    }
}

/// Platform plugin managing native floating text selection toolbars.
#[derive(Default)]
pub struct TextContextMenuPlugin {
    inbox: SharedMenuActionInbox,
    active_session: Option<TextContextMenuSessionId>,
    last_shown: Option<(TextContextMenuSessionId, TextContextMenuRequest)>,
    #[cfg(target_os = "android")]
    backend: Option<android::AndroidTextContextMenu>,
    #[cfg(target_os = "ios")]
    backend: Option<ios::IosTextContextMenu>,
}

impl std::fmt::Debug for TextContextMenuPlugin {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TextContextMenuPlugin")
            .field("supported", &self.is_supported())
            .field("active_session", &self.active_session)
            .finish()
    }
}

impl TextContextMenuPlugin {
    /// Creates a new platform text context menu plugin.
    pub fn new() -> Self {
        Self::default()
    }

    fn is_supported(&self) -> bool {
        #[cfg(target_os = "android")]
        {
            return self.backend.is_some();
        }
        #[cfg(target_os = "ios")]
        {
            return self
                .backend
                .as_ref()
                .is_some_and(ios::IosTextContextMenu::is_supported);
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            false
        }
    }

    fn perform_haptic(&self, _selection_tick: bool) {
        #[cfg(target_os = "android")]
        if let Some(backend) = &self.backend {
            backend.perform_haptic(_selection_tick);
        }
        #[cfg(target_os = "ios")]
        if let Some(backend) = &self.backend {
            backend.perform_haptic(_selection_tick);
        }
    }

    fn show(
        &mut self,
        session_id: TextContextMenuSessionId,
        request: TextContextMenuRequest,
    ) -> bool {
        if !self.is_supported() {
            return false;
        }
        if !request.has_any_action() {
            self.hide(session_id);
            return false;
        }
        if !request.haptic_feedback
            && self
                .last_shown
                .as_ref()
                .is_some_and(|(id, prev)| *id == session_id && prev.same_visual_state(&request))
        {
            return true;
        }

        #[cfg(target_os = "android")]
        if let Some(backend) = &self.backend {
            backend.show_or_update(session_id, &request);
        }
        #[cfg(target_os = "ios")]
        if let Some(backend) = &mut self.backend {
            backend.show_or_update(session_id, &request);
        }

        let mut cached = request;
        cached.haptic_feedback = false;
        self.active_session = Some(session_id);
        self.last_shown = Some((session_id, cached));
        true
    }

    fn hide(&mut self, session_id: TextContextMenuSessionId) {
        if self.active_session != Some(session_id) {
            return;
        }
        self.hide_any();
    }

    fn unregister_session(&mut self, session_id: TextContextMenuSessionId) {
        self.inbox.lock().remove_waker(session_id);
        self.hide(session_id);
    }

    fn hide_any(&mut self) {
        self.active_session = None;
        self.last_shown = None;
        #[cfg(target_os = "android")]
        if let Some(backend) = &self.backend {
            backend.hide();
        }
        #[cfg(target_os = "ios")]
        if let Some(backend) = &mut self.backend {
            backend.hide();
        }
    }

    fn take_actions(&mut self, session_id: TextContextMenuSessionId) -> Vec<TextContextMenuAction> {
        let matched = self
            .inbox
            .lock()
            .drain_for_session(session_id, self.active_session);
        if !matched.is_empty()
            && self
                .last_shown
                .as_ref()
                .is_some_and(|(shown_id, _)| *shown_id == session_id)
        {
            self.last_shown = None;
        }
        matched
    }

    fn poll_actions(
        &mut self,
        session_id: TextContextMenuSessionId,
        waker: &Waker,
    ) -> Vec<TextContextMenuAction> {
        let matched = {
            let mut inbox = self.inbox.lock();
            let matched = inbox.drain_for_session(session_id, self.active_session);
            if matched.is_empty() {
                inbox.register_waker(session_id, waker);
            }
            matched
        };
        if !matched.is_empty()
            && self
                .last_shown
                .as_ref()
                .is_some_and(|(shown_id, _)| *shown_id == session_id)
        {
            self.last_shown = None;
        }
        matched
    }
}

impl Plugin for TextContextMenuPlugin {
    fn on_resumed(&mut self, context: &PluginContext) -> PluginResult {
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        let _ = context;

        #[cfg(target_os = "android")]
        {
            self.backend = android::AndroidTextContextMenu::new(context, self.inbox.clone());
        }
        #[cfg(target_os = "ios")]
        {
            self.backend = ios::IosTextContextMenu::new(context, self.inbox.clone());
        }
        Ok(())
    }

    fn on_suspended(&mut self, _context: &PluginContext) -> PluginResult {
        self.hide_any();
        #[cfg(target_os = "android")]
        {
            self.backend = None;
        }
        #[cfg(target_os = "ios")]
        {
            self.backend = None;
        }
        Ok(())
    }

    fn on_shutdown(&mut self, _context: &PluginContext) -> PluginResult {
        self.hide_any();
        #[cfg(target_os = "android")]
        {
            self.backend = None;
        }
        #[cfg(target_os = "ios")]
        {
            self.backend = None;
        }
        Ok(())
    }
}

/// Returns `true` when the host platform provides a native floating text
/// context menu.
pub fn is_supported() -> bool {
    with_plugin::<TextContextMenuPlugin, _>(|plugin| plugin.is_supported()).unwrap_or(false)
}

/// Presents or updates the native floating text context menu for `session_id`.
///
/// Returns `true` when handled by a native platform menu, or `false` when the
/// caller should fall back to an in-canvas menu.
pub fn show(session_id: TextContextMenuSessionId, request: TextContextMenuRequest) -> bool {
    with_plugin::<TextContextMenuPlugin, _>(|plugin| plugin.show(session_id, request))
        .unwrap_or(false)
}

/// Dismisses the native floating text context menu if currently owned by
/// `session_id`.
pub fn hide(session_id: TextContextMenuSessionId) {
    let _ = with_plugin::<TextContextMenuPlugin, _>(|plugin| plugin.hide(session_id));
}

/// Unregisters `session_id`, removing any pending async waker and dismissing
/// the native floating menu if owned by `session_id`.
pub fn unregister_session(session_id: TextContextMenuSessionId) {
    let _ = with_plugin::<TextContextMenuPlugin, _>(|plugin| plugin.unregister_session(session_id));
}

/// Dismisses any currently visible native floating text context menu.
pub fn hide_any() {
    let _ = with_plugin::<TextContextMenuPlugin, _>(|plugin| plugin.hide_any());
}

/// Drains pending actions triggered from the native floating text context menu
/// for `session_id`.
pub fn take_actions(session_id: TextContextMenuSessionId) -> Vec<TextContextMenuAction> {
    with_plugin::<TextContextMenuPlugin, _>(|plugin| plugin.take_actions(session_id))
        .unwrap_or_default()
}

/// Suspends until one or more actions arrive from the native floating text
/// context menu for `session_id`, waking the owning UI session immediately when
/// a native callback fires.
pub async fn recv_actions(session_id: TextContextMenuSessionId) -> Vec<TextContextMenuAction> {
    std::future::poll_fn(move |cx| {
        let matched = with_plugin::<TextContextMenuPlugin, _>(|plugin| {
            plugin.poll_actions(session_id, cx.waker())
        })
        .unwrap_or_default();
        if matched.is_empty() {
            Poll::Pending
        } else {
            Poll::Ready(matched)
        }
    })
    .await
}

/// Emits a platform long-press haptic pulse when supported.
pub fn perform_long_press_haptic() {
    let _ = with_plugin::<TextContextMenuPlugin, _>(|plugin| plugin.perform_haptic(false));
}

/// Emits a lightweight platform selection-step haptic tick when supported.
pub fn perform_selection_tick_haptic() {
    let _ = with_plugin::<TextContextMenuPlugin, _>(|plugin| plugin.perform_haptic(true));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_ids_are_strictly_increasing() {
        let first = next_session_id();
        let second = next_session_id();
        assert!(second > first);
    }

    #[test]
    fn take_actions_filters_by_session_owner_and_wakes_registered_task() {
        use std::sync::atomic::AtomicBool;
        use std::task::Wake;

        struct FlagWaker(AtomicBool);
        impl Wake for FlagWaker {
            fn wake(self: Arc<Self>) {
                self.0.store(true, Ordering::SeqCst);
            }
        }

        let mut plugin = TextContextMenuPlugin::new();
        let s1 = next_session_id();
        let s2 = next_session_id();
        plugin.active_session = Some(s2);

        let flag = Arc::new(FlagWaker(AtomicBool::new(false)));
        let waker = Waker::from(flag.clone());
        assert!(plugin.poll_actions(s1, &waker).is_empty());
        assert!(!flag.0.load(Ordering::SeqCst));

        {
            let mut inbox = plugin.inbox.lock();
            inbox.push(s1, TextContextMenuAction::Copy);
            inbox.push(s2, TextContextMenuAction::Paste);
            inbox.push(
                s1,
                TextContextMenuAction::ReplaceSelection("translated".to_string()),
            );
        }
        assert!(flag.0.load(Ordering::SeqCst));

        assert_eq!(
            plugin.take_actions(s1),
            vec![
                TextContextMenuAction::Copy,
                TextContextMenuAction::ReplaceSelection("translated".to_string()),
            ]
        );
        assert_eq!(plugin.take_actions(s2), vec![TextContextMenuAction::Paste]);
        assert!(plugin.take_actions(s1).is_empty());
    }
}
