//! Shared, design-system-independent text-input touch selection, floating
//! context-menu synchronization, handle dragging, magnifier positioning, and
//! touch scroll physics.
//!
//! ## Usage
//!
//! Design systems (`md3`, `experiment::cupertino`) plug their own menu and
//! handle/magnifier visuals into the state and detectors defined here.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use tessera_foundation::{
    modifier::SemanticsArgs,
    pointer_gestures::{TapGesture, TapGestureConfig, detect_tap_gestures},
    scroll_physics::{
        ScrollVelocity as PhysicsScrollVelocity, ScrollVelocityTracker, SplineInertia,
    },
};
use tessera_ui::{
    Callback, CallbackWith, CursorEventContent, Dp, DrawModifierContent, DrawModifierContext,
    DrawModifierNode, FloatRect, ImeRequest, KeyboardInput, KeyboardInputModifierNode,
    LayoutCoordinates, LocalToWindow, MOUSE_POINTER_ID, Modifier, PointerChange, PointerEventPass,
    PointerId, PointerInputScope, PointerWait, PressKeyEventType, Px, PxPosition, PxSize,
    ScrollDeltaUnit, ScrollEventContent, ScrollEventSource, State,
    modifier::{CursorModifierExt as _, FocusModifierExt as _, ModifierCapabilityExt as _},
    popup::{PopupPositionInput, PopupPositionPolicy},
    scroll::normalize_platform_scroll_delta,
    time::Instant,
    winit,
};

use crate::{
    animation::Animatable,
    nested_scroll::{NestedScrollConnection, ScrollDelta, ScrollVelocity},
    text_edit_core::{ClickType, CursorAffinity, PasteContent, RectDef, TextEditorController},
};

pub(crate) const TOUCH_HANDLE_BOX_SIZE: Dp = Dp(44.0);
pub(crate) const TOUCH_HANDLE_ENTRANCE_DURATION: Duration = Duration::from_millis(140);
pub(crate) const TOUCH_CURSOR_HANDLE_AUTO_HIDE_DURATION: Duration = Duration::from_millis(3500);
pub(crate) const TOUCH_MAGNIFIER_ZOOM: f32 = 1.35;
pub(crate) const TOUCH_MAGNIFIER_EDGE_MARGIN: Dp = Dp(8.0);
pub(crate) const TOUCH_LONG_PRESS_DURATION: Duration = Duration::from_millis(500);
const TOUCH_SLOP_DP: Dp = Dp(8.0);
const TOUCH_MULTI_TAP_SLOP_DP: Dp = Dp(12.0);
const TOUCH_CARET_TAP_SLOP_DP: Dp = Dp(14.0);
const TOUCH_DOUBLE_TAP_MS: u128 = 300;

const EDITOR_SCROLL_INERTIA_MIN_VELOCITY_DP: f32 = 15.0;
const EDITOR_SCROLL_INERTIA_START_THRESHOLD_DP: f32 = 50.0;
const EDITOR_SCROLL_INERTIA_MAX_VELOCITY_DP: f32 = 8000.0;
const EDITOR_SCROLL_VELOCITY_SAMPLE_WINDOW: Duration = Duration::from_millis(90);
const EDITOR_SCROLL_VELOCITY_IDLE_CUTOFF: Duration = Duration::from_millis(45);
const EDITOR_MAX_OVERSCROLL_DP: Dp = Dp(16.0);
const EDITOR_OVERSCROLL_STIFFNESS: f32 = 28.0;
const EDITOR_OVERSCROLL_DAMPING: f32 = 0.9;

/// Design-system-independent context menu action identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextEditMenuAction {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

/// Resolved policy controlling which context menu actions are allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TextEditContextMenuPolicy {
    pub(crate) enabled: bool,
    pub(crate) allow_cut: bool,
    pub(crate) allow_copy: bool,
    pub(crate) allow_paste: bool,
    pub(crate) allow_select_all: bool,
}

impl Default for TextEditContextMenuPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            allow_cut: true,
            allow_copy: true,
            allow_paste: true,
            allow_select_all: true,
        }
    }
}

impl TextEditContextMenuPolicy {
    pub(crate) const fn disabled() -> Self {
        Self {
            enabled: false,
            allow_cut: false,
            allow_copy: false,
            allow_paste: false,
            allow_select_all: false,
        }
    }

    pub(crate) const fn resolve(mut self, enabled: bool, read_only: bool, is_secure: bool) -> Self {
        if !enabled {
            return Self::disabled();
        }
        if !self.enabled {
            return self;
        }
        if read_only {
            self.allow_cut = false;
            self.allow_paste = false;
        }
        if is_secure {
            self.allow_cut = false;
            self.allow_copy = false;
        }
        self
    }
}

/// Tracks outer container, inner editor, and clipped visible-window geometry.
#[derive(Default)]
pub(crate) struct FieldGeometry {
    pub(crate) outer: Option<LayoutCoordinates>,
    pub(crate) editor: Option<LayoutCoordinates>,
    pub(crate) editor_visible_window: Option<FloatRect>,
    pub(crate) editor_visible_window_observed: bool,
}

impl PartialEq for FieldGeometry {
    fn eq(&self, other: &Self) -> bool {
        self.outer == other.outer
            && self.editor == other.editor
            && self.editor_visible_window == other.editor_visible_window
            && self.editor_visible_window_observed == other.editor_visible_window_observed
    }
}

/// Identifies a draggable touch selection handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TouchHandleKind {
    Start,
    End,
    Cursor,
}

/// Vertical anchor edge where a touch handle attaches to the caret line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TouchHandleAnchor {
    /// Handle hangs below the bottom of the caret line (MD3 teardrops,
    /// Cupertino End and Cursor handles).
    Bottom,
    /// Handle stands above the top of the caret line (Cupertino Start handle).
    Top,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ActiveHandleDrag {
    pub(crate) slot: TouchHandleKind,
    pub(crate) fixed_anchor_offset: Option<usize>,
}

/// Callbacks bridging the shared detectors to a design system's in-canvas
/// fallback context menu.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct FallbackMenuCallbacks {
    pub(crate) open_at: CallbackWith<PxPosition>,
    pub(crate) close: Callback,
    pub(crate) is_open: CallbackWith<(), bool>,
}

/// Shared hook for building an IME request from field geometry and controller.
pub(crate) type ImeRequestBuilder =
    CallbackWith<(State<FieldGeometry>, State<TextEditorController>, PxSize), ImeRequest>;

/// Returns `true` when `logical_key` and `modifiers` invoke the context menu
/// (`ContextMenu` key or `Shift+F10`).
pub(crate) fn is_context_menu_shortcut(
    modifiers: winit::keyboard::ModifiersState,
    logical_key: &winit::keyboard::Key,
) -> bool {
    *logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::ContextMenu)
        || (modifiers.shift_key()
            && !modifiers.control_key()
            && !modifiers.alt_key()
            && !modifiers.super_key()
            && *logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::F10))
}

#[derive(Clone, Copy)]
pub(crate) struct FieldPointerPosition {
    pub(crate) position: PxPosition,
    pub(crate) overflow_x: Px,
    pub(crate) overflow_y: Px,
}

pub(crate) fn field_drag_pointer_position(
    cursor_pos: PxPosition,
    geometry: State<FieldGeometry>,
    controller: State<TextEditorController>,
) -> Option<FieldPointerPosition> {
    let (outer, editor) = geometry.with(|geometry| (geometry.outer, geometry.editor));
    let (outer, editor) = (outer?, editor?);
    let editor_cursor = editor
        .local_to_window
        .inverse_point(outer.local_to_window.map_point(cursor_pos));
    let horizontal = controller.with(|controller| controller.scroll_controller().horizontal());
    let viewport_width = editor.local_size.width.to_f32();
    let viewport_height = editor.local_size.height.to_f32();
    let overflow_x = if editor_cursor.x < 0.0 {
        Px(editor_cursor.x.round() as i32)
    } else if editor_cursor.x > viewport_width {
        Px((editor_cursor.x - viewport_width).round() as i32)
    } else {
        Px::ZERO
    };
    let overflow_y = if editor_cursor.y < 0.0 {
        Px(editor_cursor.y.round() as i32)
    } else if editor_cursor.y > viewport_height {
        Px((editor_cursor.y - viewport_height).round() as i32)
    } else {
        Px::ZERO
    };
    Some(FieldPointerPosition {
        position: PxPosition::from_f32_xy(
            editor_cursor.x.clamp(0.0, viewport_width) + horizontal,
            editor_cursor.y.clamp(0.0, viewport_height),
        ),
        overflow_x,
        overflow_y,
    })
}

pub(crate) fn field_click_pointer_position(
    cursor_pos: PxPosition,
    geometry: State<FieldGeometry>,
    controller: State<TextEditorController>,
) -> Option<PxPosition> {
    field_drag_pointer_position(cursor_pos, geometry, controller).map(|target| target.position)
}

pub(crate) fn prepare_context_menu_at_point(
    anchor: PxPosition,
    geometry: State<FieldGeometry>,
    controller: State<TextEditorController>,
    enabled: bool,
) {
    if !enabled {
        return;
    }
    if !controller.with(|c| c.focus_handler().is_focused()) {
        controller.with(|c| *c.focus_handler()).request_focus();
    }
    if let Some(position) = field_click_pointer_position(anchor, geometry, controller) {
        let should_move_caret = controller.with(|c| {
            if !c.has_selection() {
                return true;
            }
            let range = c.selection_range();
            c.hit_offset_at_point(position)
                .is_none_or(|hit| !range.contains(&hit))
        });
        if should_move_caret {
            controller.with_mut(|c| {
                c.click_at_point(ClickType::Single, position);
            });
        }
    }
}

pub(crate) fn context_menu_keyboard_anchor(
    geometry: State<FieldGeometry>,
    controller: State<TextEditorController>,
    padding: Dp,
) -> PxPosition {
    let editor_origin = geometry
        .with(|g| {
            let (outer, editor) = (g.outer?, g.editor?);
            Some(
                outer
                    .local_to_window
                    .inverse_point(editor.local_to_window.map_point(PxPosition::ZERO)),
            )
        })
        .unwrap_or_else(|| PxPosition::new(padding.into(), padding.into()));
    if let Some(rect) = controller.with(|c| c.current_ime_rect()) {
        editor_origin + PxPosition::new(rect.x, rect.y + rect.height)
    } else {
        let line_height = controller.with(|c| c.line_height());
        editor_origin + PxPosition::new(Px::ZERO, line_height)
    }
}

pub(crate) fn touch_fallback_menu_anchor(
    geometry: State<FieldGeometry>,
    controller: State<TextEditorController>,
    padding: Dp,
    fallback_local: Option<PxPosition>,
    has_handles: bool,
    handle_clearance_dp: f32,
) -> PxPosition {
    let base = context_menu_keyboard_anchor(geometry, controller, padding);
    let x = fallback_local.map_or(base.x, |pt| pt.x);
    let handle_clearance = if has_handles {
        Dp(f64::from(handle_clearance_dp)).to_pixels_f32()
    } else {
        0.0
    };
    PxPosition::from_f32_xy(x, base.y + handle_clearance)
}

pub(crate) fn clip_editor_menu_window_rect(
    raw_window_rect: FloatRect,
    editor_window_bounds: FloatRect,
    visible_window: Option<FloatRect>,
    visible_window_observed: bool,
) -> Option<FloatRect> {
    let visible_clip = if visible_window_observed {
        visible_window
    } else {
        Some(editor_window_bounds)
    };
    visible_clip.and_then(|clip| raw_window_rect.intersection(clip))
}

#[derive(Clone)]
pub(crate) struct TouchMenuHapticFlag(Arc<AtomicBool>);

impl Default for TouchMenuHapticFlag {
    fn default() -> Self {
        Self(Arc::new(AtomicBool::new(false)))
    }
}

impl PartialEq for TouchMenuHapticFlag {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for TouchMenuHapticFlag {}

impl TouchMenuHapticFlag {
    pub(crate) fn take(&self) -> bool {
        self.0.swap(false, Ordering::Relaxed)
    }
}

#[derive(PartialEq, Eq)]
pub(crate) struct SystemMenuLease(tessera_platform::TextContextMenuSessionId);

impl Drop for SystemMenuLease {
    fn drop(&mut self) {
        tessera_platform::text_context_menu::unregister_session(self.0);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct NativeMenuActionEnv {
    pub(crate) on_paste: Option<CallbackWith<PasteContent, bool>>,
    pub(crate) on_change: CallbackWith<String, String>,
    pub(crate) input_transform: Option<CallbackWith<String, String>>,
    pub(crate) enabled: bool,
    pub(crate) read_only: bool,
    pub(crate) is_secure: bool,
}

pub(crate) fn apply_text_edit_menu_action(
    action: TextEditMenuAction,
    controller: State<TextEditorController>,
    touch_ui: Option<State<TouchSelectionUiState>>,
    on_paste: Option<CallbackWith<PasteContent, bool>>,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
    enabled: bool,
    read_only: bool,
    is_secure: bool,
) {
    if !enabled {
        return;
    }
    match action {
        TextEditMenuAction::Copy => {
            if is_secure {
                return;
            }
            if controller.with(|c| c.copy_selection_to_clipboard())
                && let Some(touch_ui) = touch_ui
            {
                touch_ui.with_mut(|ui| ui.clipboard_has_text = true);
            }
        }
        TextEditMenuAction::Cut => {
            if read_only || is_secure {
                return;
            }
            if controller.with_mut(|c| c.cut_selection_with_pipeline(on_change, input_transform))
                && let Some(touch_ui) = touch_ui
            {
                touch_ui.with_mut(|ui| ui.clipboard_has_text = true);
            }
        }
        TextEditMenuAction::Paste => {
            if read_only {
                return;
            }
            controller.with_mut(|c| {
                c.paste_from_clipboard_with_pipeline(on_paste, on_change, input_transform);
            });
        }
        TextEditMenuAction::SelectAll => {
            controller.with_mut(|c| c.select_all());
        }
    }
}

pub(crate) fn dispatch_native_context_menu_action(
    native_action: tessera_platform::TextContextMenuAction,
    controller: State<TextEditorController>,
    touch_ui: State<TouchSelectionUiState>,
    env: NativeMenuActionEnv,
) {
    if !controller.is_alive() || !touch_ui.is_alive() {
        return;
    }
    match native_action {
        tessera_platform::TextContextMenuAction::Copy => {
            apply_text_edit_menu_action(
                TextEditMenuAction::Copy,
                controller,
                Some(touch_ui),
                env.on_paste,
                env.on_change,
                env.input_transform,
                env.enabled,
                env.read_only,
                env.is_secure,
            );
            controller.with_mut(|c| c.collapse_selection_to_end());
            touch_ui.with_mut(|ui| {
                ui.set_handles_visible(false);
                ui.menu_requested = false;
                if !env.is_secure {
                    ui.clipboard_has_text = true;
                }
            });
        }
        tessera_platform::TextContextMenuAction::Cut => {
            apply_text_edit_menu_action(
                TextEditMenuAction::Cut,
                controller,
                Some(touch_ui),
                env.on_paste,
                env.on_change,
                env.input_transform,
                env.enabled,
                env.read_only,
                env.is_secure,
            );
            let updated_text = controller.with(|c| c.text());
            touch_ui.with_mut(|ui| {
                ui.set_handles_visible(false);
                ui.menu_requested = false;
                if !env.is_secure && !env.read_only {
                    ui.clipboard_has_text = true;
                }
                ui.last_synced_text = Some(updated_text);
            });
        }
        tessera_platform::TextContextMenuAction::Paste => {
            apply_text_edit_menu_action(
                TextEditMenuAction::Paste,
                controller,
                Some(touch_ui),
                env.on_paste,
                env.on_change,
                env.input_transform,
                env.enabled,
                env.read_only,
                env.is_secure,
            );
            let updated_text = controller.with(|c| c.text());
            touch_ui.with_mut(|ui| {
                ui.set_handles_visible(false);
                ui.menu_requested = false;
                ui.last_synced_text = Some(updated_text);
            });
        }
        tessera_platform::TextContextMenuAction::SelectAll => {
            apply_text_edit_menu_action(
                TextEditMenuAction::SelectAll,
                controller,
                Some(touch_ui),
                env.on_paste,
                env.on_change,
                env.input_transform,
                env.enabled,
                env.read_only,
                env.is_secure,
            );
            touch_ui.with_mut(|ui| {
                ui.refresh_clipboard_state();
                ui.set_handles_visible(true);
                ui.menu_requested = true;
            });
        }
        tessera_platform::TextContextMenuAction::ReplaceSelection(replacement) => {
            if env.enabled && !env.read_only {
                controller.with_mut(|c| {
                    c.replace_selected_text_with_pipeline(
                        &replacement,
                        env.on_change,
                        env.input_transform,
                    );
                });
            }
            let updated_text = controller.with(|c| c.text());
            touch_ui.with_mut(|ui| {
                ui.set_handles_visible(false);
                ui.menu_requested = false;
                ui.last_synced_text = Some(updated_text);
            });
        }
        tessera_platform::TextContextMenuAction::Dismissed => {
            touch_ui.with_mut(|ui| {
                ui.menu_requested = false;
                ui.bump_cursor_handle_activity();
            });
        }
    }
}

#[derive(Clone, PartialEq)]
pub(crate) struct TouchSelectionUiState {
    pub(crate) session_id: tessera_platform::TextContextMenuSessionId,
    pub(crate) handles_visible: bool,
    pub(crate) menu_requested: bool,
    pub(crate) touch_pressed: bool,
    pub(crate) ime_visible_since_focus: bool,
    pub(crate) ime_dismissed_by_system: bool,
    pub(crate) active_handle_drag: Option<ActiveHandleDrag>,
    pub(crate) active_touch_drag_pointer: Option<PointerId>,
    pub(crate) clipboard_has_text: bool,
    pub(crate) cursor_handle_epoch: u64,
    pub(crate) handle_entrance_epoch: u64,
    pub(crate) last_synced_text: Option<String>,
}

impl TouchSelectionUiState {
    pub(crate) fn new(
        session_id: tessera_platform::TextContextMenuSessionId,
        initial_text: String,
    ) -> Self {
        Self {
            session_id,
            handles_visible: false,
            menu_requested: false,
            touch_pressed: false,
            ime_visible_since_focus: false,
            ime_dismissed_by_system: false,
            active_handle_drag: None,
            active_touch_drag_pointer: None,
            clipboard_has_text: tessera_platform::clipboard::has_text().unwrap_or(true),
            cursor_handle_epoch: 0,
            handle_entrance_epoch: 0,
            last_synced_text: Some(initial_text),
        }
    }

    pub(crate) fn refresh_clipboard_state(&mut self) {
        self.clipboard_has_text = tessera_platform::clipboard::has_text().unwrap_or(true);
    }

    pub(crate) fn bump_cursor_handle_activity(&mut self) {
        self.cursor_handle_epoch = self.cursor_handle_epoch.wrapping_add(1);
        if self.cursor_handle_epoch == 0 {
            self.cursor_handle_epoch = 1;
        }
    }

    pub(crate) fn set_handles_visible(&mut self, visible: bool) {
        if visible {
            if !self.handles_visible {
                self.handle_entrance_epoch = self.handle_entrance_epoch.wrapping_add(1);
                if self.handle_entrance_epoch == 0 {
                    self.handle_entrance_epoch = 1;
                }
            }
            self.bump_cursor_handle_activity();
        }
        self.handles_visible = visible;
    }

    pub(crate) fn is_magnifier_active(&self) -> bool {
        self.active_handle_drag.is_some() || self.active_touch_drag_pointer.is_some()
    }
}

pub(crate) struct EditorTouchMemory {
    _lease: SystemMenuLease,
    haptic_flag: TouchMenuHapticFlag,
    native_env: Option<NativeMenuActionEnv>,
}

impl EditorTouchMemory {
    pub(crate) fn new(session_id: tessera_platform::TextContextMenuSessionId) -> Self {
        Self {
            _lease: SystemMenuLease(session_id),
            haptic_flag: TouchMenuHapticFlag::default(),
            native_env: None,
        }
    }

    pub(crate) async fn listen_native_actions(
        memory: State<Self>,
        controller: State<TextEditorController>,
        touch_ui: State<TouchSelectionUiState>,
        session_id: tessera_platform::TextContextMenuSessionId,
    ) {
        loop {
            let actions = tessera_platform::text_context_menu::recv_actions(session_id).await;
            if !memory.is_alive() {
                return;
            }
            let Some(env) = memory.with(|m| m.native_env) else {
                continue;
            };
            for native_action in actions {
                dispatch_native_context_menu_action(native_action, controller, touch_ui, env);
            }
        }
    }
}

struct TextEditContextMenuKeyboardNode {
    enabled: bool,
    padding: Dp,
    fallback_menu: FallbackMenuCallbacks,
    touch_ui: State<TouchSelectionUiState>,
    geometry: State<FieldGeometry>,
    controller: State<TextEditorController>,
}

impl KeyboardInputModifierNode for TextEditContextMenuKeyboardNode {
    fn on_keyboard_input(&self, mut input: KeyboardInput<'_>) {
        if !self.enabled || !self.controller.with(|c| c.focus_handler().is_focused()) {
            return;
        }
        let triggered = input.keyboard_events.iter().any(|event| {
            event.state == winit::event::ElementState::Pressed
                && is_context_menu_shortcut(input.key_modifiers, &event.logical_key)
        });
        if triggered {
            if tessera_platform::text_context_menu::is_supported() {
                self.touch_ui.with_mut(|ui| {
                    ui.refresh_clipboard_state();
                    ui.menu_requested = true;
                });
            } else {
                self.touch_ui.with_mut(|ui| ui.refresh_clipboard_state());
                let anchor =
                    context_menu_keyboard_anchor(self.geometry, self.controller, self.padding);
                self.fallback_menu.open_at.call(anchor);
            }
            input.block_keyboard();
        }
    }
}

#[derive(Clone, PartialEq)]
struct TextEditSystemMenuSyncDraw {
    session_id: tessera_platform::TextContextMenuSessionId,
    touch_ui: State<TouchSelectionUiState>,
    haptic_flag: TouchMenuHapticFlag,
    menu_policy: TextEditContextMenuPolicy,
    geometry: State<FieldGeometry>,
    controller: State<TextEditorController>,
    read_only: bool,
    is_secure: bool,
}

impl DrawModifierNode for TextEditSystemMenuSyncDraw {
    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent) {
        content.draw(ctx.render_input);
        if !tessera_platform::text_context_menu::is_supported() {
            return;
        }
        let should_show = self.touch_ui.with(|ui| {
            self.menu_policy.enabled
                && ui.menu_requested
                && ui.active_handle_drag.is_none()
                && ui.active_touch_drag_pointer.is_none()
        });
        if !should_show {
            tessera_platform::text_context_menu::hide(self.session_id);
            return;
        }
        let Some(editor_coords) = self.geometry.with(|g| g.editor) else {
            tessera_platform::text_context_menu::hide(self.session_id);
            return;
        };
        let editor_w = editor_coords.local_size.width.to_f32();
        let editor_h = editor_coords.local_size.height.to_f32();
        if editor_w <= 0.0 || editor_h <= 0.0 {
            tessera_platform::text_context_menu::hide(self.session_id);
            return;
        }

        let Some((local_min, local_max, has_selection, text_len, full_selected, selected_text)) =
            self.controller.with(|c| {
                let has_sel = c.has_selection();
                let text = c.text();
                let text_len = text.len();
                let full_sel = has_sel && c.selection_range() == (0..text_len);
                let sel_text = if has_sel && !self.is_secure {
                    c.selected_text().unwrap_or_default()
                } else {
                    String::new()
                };
                if has_sel {
                    let rects = c.current_selection_rects();
                    let mut iter = rects.iter();
                    let first = iter.next()?;
                    let mut min_x = first.x.to_f32();
                    let mut min_y = first.y.to_f32();
                    let mut max_x = (first.x + first.width).to_f32();
                    let mut max_y = (first.y + first.height).to_f32();
                    for rect in iter {
                        min_x = min_x.min(rect.x.to_f32());
                        min_y = min_y.min(rect.y.to_f32());
                        max_x = max_x.max((rect.x + rect.width).to_f32());
                        max_y = max_y.max((rect.y + rect.height).to_f32());
                    }
                    Some((
                        PxPosition::from_f32_xy(min_x, min_y),
                        PxPosition::from_f32_xy(max_x, max_y),
                        true,
                        text_len,
                        full_sel,
                        sel_text,
                    ))
                } else {
                    let caret = c.cursor_rect()?;
                    let cx = caret.x.to_f32();
                    let cy = caret.y.to_f32();
                    let cw = caret.width.to_f32().max(2.0);
                    let ch = caret.height.to_f32().max(2.0);
                    if cx < -2.0 || cx > editor_w + 2.0 || cy + ch <= 0.0 || cy >= editor_h {
                        return None;
                    }
                    Some((
                        PxPosition::from_f32_xy(cx.max(0.0), cy.max(0.0)),
                        PxPosition::from_f32_xy((cx + cw).min(editor_w), (cy + ch).min(editor_h)),
                        false,
                        text_len,
                        false,
                        String::new(),
                    ))
                }
            })
        else {
            tessera_platform::text_context_menu::hide(self.session_id);
            return;
        };

        let win_tl = editor_coords.local_to_window.map_point(local_min);
        let win_br = editor_coords.local_to_window.map_point(local_max);
        let left = win_tl.x.min(win_br.x);
        let top = win_tl.y.min(win_br.y);
        let right = win_tl.x.max(win_br.x).max(left + 2.0);
        let bottom = win_tl.y.max(win_br.y).max(top + 2.0);
        let raw_window_rect = FloatRect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        };
        let (visible_window, visible_observed) = self
            .geometry
            .with(|g| (g.editor_visible_window, g.editor_visible_window_observed));
        let Some(clipped) = clip_editor_menu_window_rect(
            raw_window_rect,
            editor_coords.window_bounds(),
            visible_window,
            visible_observed,
        ) else {
            tessera_platform::text_context_menu::hide(self.session_id);
            return;
        };

        let clipboard_has_text = self.touch_ui.with(|ui| ui.clipboard_has_text);
        let can_copy = self.menu_policy.allow_copy && has_selection && !self.is_secure;
        let can_cut =
            self.menu_policy.allow_cut && has_selection && !self.read_only && !self.is_secure;
        let can_paste = self.menu_policy.allow_paste && !self.read_only && clipboard_has_text;
        let can_select_all = self.menu_policy.allow_select_all && text_len > 0 && !full_selected;
        let haptic_feedback = self.haptic_flag.take();

        tessera_platform::text_context_menu::show(
            self.session_id,
            tessera_platform::TextContextMenuRequest {
                rect: tessera_platform::TextContextMenuRect::new(
                    clipped.x,
                    clipped.y,
                    (clipped.x + clipped.width).max(clipped.x + 2.0),
                    (clipped.y + clipped.height).max(clipped.y + 2.0),
                ),
                selected_text,
                can_cut,
                can_copy,
                can_paste,
                can_select_all,
                read_only: self.read_only,
                haptic_feedback,
            },
        );
    }
}

pub(crate) fn resolve_handle_slot_endpoint(
    slot: TouchHandleKind,
    controller: State<TextEditorController>,
    active_drag: Option<ActiveHandleDrag>,
) -> Option<(RectDef, TouchHandleKind)> {
    controller.with(|c| {
        if slot == TouchHandleKind::Cursor {
            if c.has_selection() {
                return None;
            }
            return c.cursor_rect().map(|rect| (rect, TouchHandleKind::Cursor));
        }
        if !c.has_selection() {
            return None;
        }
        if let Some(ActiveHandleDrag {
            slot: dragged_slot,
            fixed_anchor_offset: Some(anchor),
        }) = active_drag
            && matches!(dragged_slot, TouchHandleKind::Start | TouchHandleKind::End)
        {
            let sel = c.selection();
            let moving = if sel.start == anchor {
                sel.end
            } else {
                sel.start
            };
            let (offset, visual_kind, affinity) = if slot == dragged_slot {
                if moving <= anchor {
                    (moving, TouchHandleKind::Start, CursorAffinity::Downstream)
                } else {
                    (moving, TouchHandleKind::End, CursorAffinity::Upstream)
                }
            } else if moving <= anchor {
                (anchor, TouchHandleKind::End, CursorAffinity::Upstream)
            } else {
                (anchor, TouchHandleKind::Start, CursorAffinity::Downstream)
            };
            return c
                .visual_cursor_for_offset_with_affinity(offset, affinity)
                .map(|rect| (rect, visual_kind));
        }
        match slot {
            TouchHandleKind::Start => c
                .visual_cursor_for_offset_with_affinity(
                    c.selection_range().start,
                    CursorAffinity::Downstream,
                )
                .map(|rect| (rect, TouchHandleKind::Start)),
            TouchHandleKind::End => c
                .visual_cursor_for_offset_with_affinity(
                    c.selection_range().end,
                    CursorAffinity::Upstream,
                )
                .map(|rect| (rect, TouchHandleKind::End)),
            TouchHandleKind::Cursor => None,
        }
    })
}

pub(crate) fn resolve_handle_tip_window(
    slot: TouchHandleKind,
    anchor: TouchHandleAnchor,
    controller: State<TextEditorController>,
    geometry: State<FieldGeometry>,
    active_drag: Option<ActiveHandleDrag>,
) -> Option<(PxPosition, f32, bool, TouchHandleKind)> {
    let editor_coords = geometry.with(|g| g.editor)?;
    let (rect, visual_kind) = resolve_handle_slot_endpoint(slot, controller, active_drag)?;
    let tip_local_x = rect.x.to_f32();
    let tip_local_y = match anchor {
        TouchHandleAnchor::Bottom => (rect.y + rect.height).to_f32(),
        TouchHandleAnchor::Top => rect.y.to_f32(),
    };
    let editor_w = editor_coords.local_size.width.to_f32();
    let editor_h = editor_coords.local_size.height.to_f32();
    let visible = match anchor {
        TouchHandleAnchor::Bottom => {
            tip_local_x >= -2.0
                && tip_local_x <= editor_w + 2.0
                && tip_local_y >= 2.0
                && tip_local_y <= editor_h + 4.0
        }
        TouchHandleAnchor::Top => {
            tip_local_x >= -2.0
                && tip_local_x <= editor_w + 2.0
                && tip_local_y >= -4.0
                && tip_local_y <= editor_h - 2.0
        }
    };
    let tip_window = editor_coords
        .local_to_window
        .map_point(PxPosition::from_f32_xy(tip_local_x, tip_local_y));
    Some((
        tip_window,
        rect.height.to_f32().max(16.0),
        visible,
        visual_kind,
    ))
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct TouchHandlePopupPosition {
    pub(crate) kind: TouchHandleKind,
    pub(crate) start_anchor: TouchHandleAnchor,
    pub(crate) end_anchor: TouchHandleAnchor,
    pub(crate) center_horizontally: bool,
    pub(crate) controller: State<TextEditorController>,
    pub(crate) geometry: State<FieldGeometry>,
    pub(crate) active_drag: Option<ActiveHandleDrag>,
    pub(crate) layout_version: u64,
}

impl TouchHandlePopupPosition {
    pub(crate) fn anchor_for(&self, visual_kind: TouchHandleKind) -> TouchHandleAnchor {
        match visual_kind {
            TouchHandleKind::Start => self.start_anchor,
            TouchHandleKind::End | TouchHandleKind::Cursor => self.end_anchor,
        }
    }
}

impl PopupPositionPolicy for TouchHandlePopupPosition {
    fn position(&self, input: &PopupPositionInput) -> PxPosition {
        let box_w = TOUCH_HANDLE_BOX_SIZE.to_pixels_f32();
        let box_h = TOUCH_HANDLE_BOX_SIZE.to_pixels_f32();
        let Some((_, visual_kind)) =
            resolve_handle_slot_endpoint(self.kind, self.controller, self.active_drag)
        else {
            return PxPosition::new(Px(-10_000), Px(-10_000));
        };
        let anchor = self.anchor_for(visual_kind);
        let Some((tip_window, _, visible, visual_kind)) = resolve_handle_tip_window(
            self.kind,
            anchor,
            self.controller,
            self.geometry,
            self.active_drag,
        ) else {
            return PxPosition::new(Px(-10_000), Px(-10_000));
        };
        let visible_clip = self.geometry.with(|g| {
            if g.editor_visible_window_observed {
                g.editor_visible_window
            } else {
                input.visible_anchor
            }
        });
        if visible_clip.is_some() && !visible {
            return PxPosition::new(Px(-10_000), Px(-10_000));
        }
        if let Some(visible_anchor) = visible_clip {
            let tol = 4.0;
            if tip_window.x < visible_anchor.x - tol
                || tip_window.x > visible_anchor.x + visible_anchor.width + tol
                || tip_window.y < visible_anchor.y - tol
                || tip_window.y > visible_anchor.y + visible_anchor.height + tol
            {
                return PxPosition::new(Px(-10_000), Px(-10_000));
            }
        } else {
            return PxPosition::new(Px(-10_000), Px(-10_000));
        }
        let x = if self.center_horizontally {
            tip_window.x - box_w * 0.5
        } else {
            match anchor {
                TouchHandleAnchor::Top => tip_window.x - box_w * 0.5,
                TouchHandleAnchor::Bottom => match visual_kind {
                    TouchHandleKind::Start => tip_window.x - box_w,
                    TouchHandleKind::End => tip_window.x,
                    TouchHandleKind::Cursor => tip_window.x - box_w * 0.5,
                },
            }
        };
        let y = match anchor {
            TouchHandleAnchor::Top => tip_window.y - box_h,
            TouchHandleAnchor::Bottom => tip_window.y,
        };
        PxPosition::from_f32_xy(x, y)
    }
}

pub(crate) fn resolve_magnifier_target(
    controller: State<TextEditorController>,
    geometry: State<FieldGeometry>,
    touch_ui: State<TouchSelectionUiState>,
) -> Option<(PxPosition, PxPosition, RectDef)> {
    let (active_handle_drag, active_touch_drag) =
        touch_ui.with(|ui| (ui.active_handle_drag, ui.active_touch_drag_pointer));
    if active_handle_drag.is_none() && active_touch_drag.is_none() {
        return None;
    }
    let editor_coords = geometry.with(|g| g.editor)?;
    let caret = if let Some(drag) = active_handle_drag {
        resolve_handle_slot_endpoint(drag.slot, controller, Some(drag))?.0
    } else {
        controller.with(|c| {
            c.visual_cursor_for_offset(c.cursor_offset())
                .or_else(|| c.cursor_rect())
        })?
    };
    let focal_local = PxPosition::from_f32_xy(
        caret.x.to_f32(),
        caret.y.to_f32() + caret.height.to_f32() * 0.5,
    );
    let focal_window = editor_coords.local_to_window.map_point(focal_local);
    Some((focal_window, focal_local, caret))
}

pub(crate) fn compute_magnifier_popup_origin(
    focal_window: PxPosition,
    line_height: f32,
    bounds: FloatRect,
    mag_size: (f32, f32),
    vertical_offset: f32,
    edge_margin: f32,
) -> PxPosition {
    let (mag_w, mag_h) = mag_size;
    let min_x = bounds.x + edge_margin;
    let max_x = (bounds.x + bounds.width - mag_w - edge_margin).max(min_x);
    let x = (focal_window.x - mag_w * 0.5).clamp(min_x, max_x);

    let min_y = bounds.y + edge_margin;
    let max_y = (bounds.y + bounds.height - mag_h - edge_margin).max(min_y);
    let above_y = focal_window.y - line_height * 0.5 - vertical_offset - mag_h;
    let y = if above_y >= min_y {
        above_y
    } else {
        (focal_window.y + line_height * 0.5 + vertical_offset).clamp(min_y, max_y)
    };
    PxPosition::from_f32_xy(x, y)
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct TouchMagnifierPopupPosition {
    pub(crate) controller: State<TextEditorController>,
    pub(crate) geometry: State<FieldGeometry>,
    pub(crate) touch_ui: State<TouchSelectionUiState>,
    pub(crate) layout_version: u64,
    pub(crate) size: (Dp, Dp),
    pub(crate) vertical_offset: Dp,
    pub(crate) edge_margin: Dp,
}

impl PopupPositionPolicy for TouchMagnifierPopupPosition {
    fn position(&self, input: &PopupPositionInput) -> PxPosition {
        let visible_clip = self.geometry.with(|g| {
            if g.editor_visible_window_observed {
                g.editor_visible_window
            } else {
                input.visible_anchor
            }
        });
        if visible_clip.is_none() {
            return PxPosition::new(Px(-10_000), Px(-10_000));
        }
        let Some((focal_window, _, caret)) =
            resolve_magnifier_target(self.controller, self.geometry, self.touch_ui)
        else {
            return PxPosition::new(Px(-10_000), Px(-10_000));
        };
        compute_magnifier_popup_origin(
            focal_window,
            caret.height.to_f32().max(16.0),
            input.bounds,
            (self.size.0.to_pixels_f32(), self.size.1.to_pixels_f32()),
            self.vertical_offset.to_pixels_f32(),
            self.edge_margin.to_pixels_f32(),
        )
    }
}

/// Configuration for the shared editor pointer and handle detectors.
#[derive(Clone, Copy, PartialEq)]
pub(crate) struct FieldPointerConfig {
    pub(crate) enabled: bool,
    pub(crate) read_only: bool,
    pub(crate) menu_enabled: bool,
    pub(crate) padding: Dp,
    pub(crate) handle_clearance_dp: f32,
    pub(crate) build_ime_request: ImeRequestBuilder,
}

pub(crate) fn handle_drag_editor_target(
    editor_local: PxPosition,
    editor_size: PxSize,
    controller: State<TextEditorController>,
) -> (Px, Px, PxPosition) {
    let vw = editor_size.width.to_f32();
    let vh = editor_size.height.to_f32();
    let overflow_x = if editor_local.x < 0.0 {
        Px(editor_local.x.floor() as i32)
    } else if editor_local.x > vw {
        Px((editor_local.x - vw).ceil() as i32)
    } else {
        Px::ZERO
    };
    let overflow_y = if editor_local.y < 0.0 {
        Px(editor_local.y.floor() as i32)
    } else if editor_local.y > vh {
        Px((editor_local.y - vh).ceil() as i32)
    } else {
        Px::ZERO
    };
    let h_scroll = controller.with(|c| c.scroll_controller().horizontal());
    let clamped_x = editor_local.x.clamp(0.0, vw.max(0.0)) + h_scroll;
    let clamped_y = editor_local.y.clamp(0.0, vh.max(0.0));
    (
        overflow_x,
        overflow_y,
        PxPosition::from_f32_xy(clamped_x, clamped_y),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn touch_handle_drag_detector(
    mut scope: PointerInputScope,
    kind: TouchHandleKind,
    anchor_mode: TouchHandleAnchor,
    controller: State<TextEditorController>,
    geometry: State<FieldGeometry>,
    fallback_menu: FallbackMenuCallbacks,
    touch_ui: State<TouchSelectionUiState>,
    config: FieldPointerConfig,
) {
    struct HandleDragLease {
        kind: TouchHandleKind,
        touch_ui: State<TouchSelectionUiState>,
        active: bool,
    }
    impl Drop for HandleDragLease {
        fn drop(&mut self) {
            if self.active && self.touch_ui.is_alive() {
                self.touch_ui.with_mut(|ui| {
                    if ui
                        .active_handle_drag
                        .is_some_and(|drag| drag.slot == self.kind)
                    {
                        ui.active_handle_drag = None;
                    }
                });
            }
        }
    }

    let mut lease = HandleDragLease {
        kind,
        touch_ui,
        active: false,
    };
    let mut active_pointer: Option<PointerId> = None;
    let mut fixed_anchor_offset: Option<usize> = None;
    let mut press_start_window = PxPosition::ZERO;
    let mut moved_past_slop = false;
    let mut grab_offset_window = PxPosition::ZERO;
    let mut held_target_window: Option<PxPosition> = None;
    let mut last_frame: Option<Instant> = None;

    loop {
        let edge_target = held_target_window.and_then(|target_win| {
            active_pointer?;
            let editor = geometry.with(|g| g.editor)?;
            let editor_local = editor.local_to_window.inverse_point(target_win);
            let target = handle_drag_editor_target(editor_local, editor.local_size, controller);
            let overflows = if controller.with(|c| c.single_line()) {
                target.0 != Px::ZERO
            } else {
                target.1 != Px::ZERO
            };
            overflows.then_some((target_win, target))
        });

        let event = if let Some((target_win, (overflow_x, overflow_y, _))) = edge_target {
            match scope
                .await_pointer_event_or_frame(PointerEventPass::Main)
                .await
            {
                PointerWait::Event(event) => event,
                PointerWait::Frame(now) => {
                    let elapsed = last_frame
                        .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
                    last_frame = Some(now);
                    let seconds = elapsed.as_secs_f32().min(0.05);
                    controller.with_mut(|c| {
                        if c.single_line() {
                            if overflow_x != Px::ZERO {
                                c.scroll_horizontal_by(auto_scroll_speed(overflow_x) * seconds);
                            }
                        } else if overflow_y != Px::ZERO {
                            c.scroll_vertical_by(auto_scroll_speed(overflow_y) * seconds);
                        }
                    });
                    if let Some(editor) = geometry.with(|g| g.editor) {
                        let editor_local = editor.local_to_window.inverse_point(target_win);
                        let (_, _, hit_pos) =
                            handle_drag_editor_target(editor_local, editor.local_size, controller);
                        let changed = controller
                            .with_mut(|c| c.drag_handle_to_point(fixed_anchor_offset, hit_pos));
                        if changed {
                            tessera_platform::text_context_menu::perform_selection_tick_haptic();
                        }
                    }
                    continue;
                }
            }
        } else {
            last_frame = None;
            scope.await_pointer_event(PointerEventPass::Main).await
        };

        if event.is_cancelled() {
            return;
        }

        let cursor_pos = event.cursor_position;
        let inside = cursor_pos.is_some_and(|pos| {
            pos.x >= 0.0
                && pos.y >= 0.0
                && pos.x < event.size.width.to_f32()
                && pos.y < event.size.height.to_f32()
        });
        let mut selection_updated = false;
        let mut released = false;

        for mut change in event.changes.iter().cloned() {
            match change.content {
                CursorEventContent::Pressed(PressKeyEventType::Left)
                    if config.enabled && inside && !change.is_consumed() =>
                {
                    let press_win = change
                        .position()
                        .or(event.window_cursor_position)
                        .unwrap_or_else(|| {
                            event
                                .local_to_window
                                .map_point(cursor_pos.unwrap_or(PxPosition::ZERO))
                        });
                    let current_drag = touch_ui.with(|ui| ui.active_handle_drag);
                    let (tip_win, line_h) = resolve_handle_tip_window(
                        kind,
                        anchor_mode,
                        controller,
                        geometry,
                        current_drag,
                    )
                    .map_or((press_win, 24.0), |(tip, lh, _, _)| (tip, lh));
                    let target_line_center = match anchor_mode {
                        TouchHandleAnchor::Bottom => {
                            PxPosition::from_f32_xy(tip_win.x, tip_win.y - line_h * 0.5)
                        }
                        TouchHandleAnchor::Top => {
                            PxPosition::from_f32_xy(tip_win.x, tip_win.y + line_h * 0.5)
                        }
                    };
                    grab_offset_window = PxPosition::from_f32_xy(
                        target_line_center.x - press_win.x,
                        target_line_center.y - press_win.y,
                    );
                    fixed_anchor_offset = controller.with(|c| {
                        if !c.has_selection() {
                            return None;
                        }
                        let range = c.selection_range();
                        match kind {
                            TouchHandleKind::Start => Some(range.end),
                            TouchHandleKind::End => Some(range.start),
                            TouchHandleKind::Cursor => None,
                        }
                    });
                    active_pointer = Some(change.pointer_id);
                    press_start_window = press_win;
                    moved_past_slop = false;
                    held_target_window = Some(target_line_center);
                    lease.active = true;
                    touch_ui.with_mut(|ui| {
                        ui.active_handle_drag = Some(ActiveHandleDrag {
                            slot: kind,
                            fixed_anchor_offset,
                        });
                        ui.bump_cursor_handle_activity();
                    });
                    change.consume();
                }
                CursorEventContent::Moved(_) if active_pointer == Some(change.pointer_id) => {
                    let move_win = change
                        .position()
                        .or(event.window_cursor_position)
                        .or_else(|| cursor_pos.map(|pt| event.local_to_window.map_point(pt)));
                    if let Some(move_win) = move_win {
                        if press_start_window.distance_to(move_win) > TOUCH_SLOP_DP.to_pixels_f32()
                        {
                            if !moved_past_slop
                                && !tessera_platform::text_context_menu::is_supported()
                            {
                                fallback_menu.close.call();
                            }
                            moved_past_slop = true;
                        }
                        let target_win = PxPosition::from_f32_xy(
                            move_win.x + grab_offset_window.x,
                            move_win.y + grab_offset_window.y,
                        );
                        held_target_window = Some(target_win);
                        if let Some(editor) = geometry.with(|g| g.editor) {
                            let editor_local = editor.local_to_window.inverse_point(target_win);
                            let (_, _, hit_pos) = handle_drag_editor_target(
                                editor_local,
                                editor.local_size,
                                controller,
                            );
                            let changed = controller
                                .with_mut(|c| c.drag_handle_to_point(fixed_anchor_offset, hit_pos));
                            if changed {
                                tessera_platform::text_context_menu::perform_selection_tick_haptic(
                                );
                            }
                            selection_updated |= changed;
                        }
                        change.consume();
                    }
                }
                CursorEventContent::Released(_) | CursorEventContent::Cancelled(_)
                    if active_pointer == Some(change.pointer_id) =>
                {
                    active_pointer = None;
                    held_target_window = None;
                    fixed_anchor_offset = None;
                    lease.active = false;
                    released = true;
                    let next_menu = touch_ui.with_mut(|ui| {
                        ui.active_handle_drag = None;
                        ui.bump_cursor_handle_activity();
                        if kind == TouchHandleKind::Cursor {
                            if !moved_past_slop && config.menu_enabled {
                                ui.refresh_clipboard_state();
                                ui.menu_requested = !ui.menu_requested;
                            } else {
                                ui.menu_requested = false;
                            }
                        } else if config.menu_enabled {
                            ui.refresh_clipboard_state();
                            ui.menu_requested = true;
                        }
                        ui.menu_requested
                    });
                    if !tessera_platform::text_context_menu::is_supported() {
                        if next_menu {
                            let anchor = touch_fallback_menu_anchor(
                                geometry,
                                controller,
                                config.padding,
                                None,
                                true,
                                config.handle_clearance_dp,
                            );
                            fallback_menu.open_at.call(anchor);
                        } else {
                            fallback_menu.close.call();
                        }
                    }
                    moved_past_slop = false;
                    change.consume();
                }
                CursorEventContent::Scroll(ref scroll)
                    if active_pointer == Some(change.pointer_id) =>
                {
                    let mut consumed_scroll = scroll.clone();
                    consumed_scroll.delta_x = 0.0;
                    consumed_scroll.delta_y = 0.0;
                    event.set_scroll_remainder(change.pointer_id, consumed_scroll);
                    change.consume();
                }
                _ => {}
            }
        }

        if (selection_updated || released)
            && config.enabled
            && !config.read_only
            && controller.with(|c| c.focus_handler().is_focused())
            && let Some(outer) = geometry.with(|g| g.outer)
        {
            let request = config
                .build_ime_request
                .call((geometry, controller, outer.local_size));
            event.update_ime(request);
        }
    }
}

#[derive(Clone, Copy)]
struct PendingHoldGesture {
    pointer_id: PointerId,
    tap_count: u32,
    start_local: PxPosition,
    start_window: PxPosition,
    start_time: Instant,
    frame_anchor: Option<Instant>,
}

pub(crate) async fn text_edit_pointer_detector(
    mut scope: PointerInputScope,
    controller: State<TextEditorController>,
    geometry: State<FieldGeometry>,
    fallback_menu: FallbackMenuCallbacks,
    touch_ui: State<TouchSelectionUiState>,
    config: FieldPointerConfig,
    nested_scroll: Option<NestedScrollConnection>,
) {
    struct OuterSelectionLease {
        controller: State<TextEditorController>,
        touch_ui: State<TouchSelectionUiState>,
        owns_drag: bool,
    }
    impl Drop for OuterSelectionLease {
        fn drop(&mut self) {
            if self.controller.is_alive() {
                self.controller.with_mut(|controller| {
                    if self.owns_drag {
                        controller.stop_drag();
                    }
                    controller.set_overscroll_offset(0.0, 0.0);
                });
            }
            if self.touch_ui.is_alive() {
                self.touch_ui.with_mut(|ui| {
                    ui.active_touch_drag_pointer = None;
                    ui.touch_pressed = false;
                });
            }
        }
    }

    let mut lease = OuterSelectionLease {
        controller,
        touch_ui,
        owns_drag: false,
    };
    let mut active_pointer: Option<PointerId> = None;
    let mut held: Option<PxPosition> = None;
    let mut last_frame: Option<Instant> = None;
    let mut pending_hold: Option<PendingHoldGesture> = None;
    let mut last_touch_tap: Option<(Instant, PxPosition, u32)> = None;
    let mut post_long_press_origin: Option<(PointerId, PxPosition)> = None;
    let mut scroll_driver = EditorTouchScrollDriver::new();

    loop {
        let edge = held.and_then(|cursor| {
            active_pointer?;
            let target = field_drag_pointer_position(cursor, geometry, controller)?;
            let overflows = if controller.with(|c| c.single_line()) {
                target.overflow_x != Px::ZERO
            } else {
                target.overflow_y != Px::ZERO
            };
            overflows.then_some((cursor, target))
        });
        let needs_frame_clock =
            edge.is_some() || pending_hold.is_some() || scroll_driver.needs_frame_clock();
        let event = if needs_frame_clock {
            match scope
                .await_pointer_event_or_frame(PointerEventPass::Main)
                .await
            {
                PointerWait::Event(event) => event,
                PointerWait::Frame(now) => {
                    scroll_driver.on_frame(now, nested_scroll.as_ref(), controller);
                    let hold_elapsed = pending_hold.as_mut().map(|hold| {
                        let anchor = *hold
                            .frame_anchor
                            .get_or_insert_with(|| hold.start_time.min(now));
                        now.saturating_duration_since(anchor)
                    });
                    if let Some(hold) = pending_hold
                        && hold_elapsed.is_some_and(|dt| dt >= TOUCH_LONG_PRESS_DURATION)
                    {
                        pending_hold = None;
                        scroll_driver.cancel_for_selection_drag(controller);
                        touch_ui.with_mut(|ui| {
                            ui.touch_pressed = false;
                        });
                        controller
                            .with(|controller| *controller.focus_handler())
                            .request_focus();
                        if let Some(position) =
                            field_click_pointer_position(hold.start_local, geometry, controller)
                        {
                            controller
                                .with_mut(|c| c.select_word_or_place_caret_at_point(position));
                            let has_sel = controller.with(|c| c.has_selection());
                            let drag_kind = if has_sel {
                                ClickType::Double
                            } else {
                                ClickType::Single
                            };
                            controller.with_mut(|c| c.start_drag(drag_kind));
                            lease.owns_drag = true;
                            active_pointer = Some(hold.pointer_id);
                            held = Some(hold.start_local);
                            post_long_press_origin = Some((hold.pointer_id, hold.start_window));
                            tessera_platform::text_context_menu::perform_long_press_haptic();
                            fallback_menu.close.call();
                            touch_ui.with_mut(|ui| {
                                ui.set_handles_visible(has_sel || !config.read_only);
                                ui.menu_requested = false;
                                ui.active_touch_drag_pointer = Some(hold.pointer_id);
                            });
                        }
                        continue;
                    }

                    if let Some((cursor, target)) = edge {
                        let elapsed = last_frame
                            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
                        last_frame = Some(now);
                        let seconds = elapsed.as_secs_f32().min(0.05);
                        controller.with_mut(|c| {
                            if c.single_line() {
                                if target.overflow_x != Px::ZERO {
                                    c.scroll_horizontal_by(
                                        auto_scroll_speed(target.overflow_x) * seconds,
                                    );
                                }
                            } else if target.overflow_y != Px::ZERO {
                                c.scroll_vertical_by(
                                    auto_scroll_speed(target.overflow_y) * seconds,
                                );
                            }
                        });
                        if let Some(updated) =
                            field_drag_pointer_position(cursor, geometry, controller)
                            && controller.with(|c| c.would_drag_change_selection(updated.position))
                        {
                            let changed =
                                controller.with_mut(|c| c.drag_to_point(updated.position));
                            if changed && active_pointer.is_some_and(|pid| pid != MOUSE_POINTER_ID)
                            {
                                tessera_platform::text_context_menu::perform_selection_tick_haptic(
                                );
                            }
                        }
                    } else {
                        last_frame = None;
                    }
                    continue;
                }
            }
        } else {
            last_frame = None;
            scope.await_pointer_event(PointerEventPass::Main).await
        };
        if event.is_cancelled() {
            return;
        }
        let cursor_pos = event.cursor_position;
        let inside = cursor_pos.is_some_and(|position| {
            position.x >= 0.0
                && position.y >= 0.0
                && position.x < event.size.width.to_f32()
                && position.y < event.size.height.to_f32()
        });
        if inside {
            event.block_cursor();
        }
        let touch_slop_px = TOUCH_SLOP_DP.to_pixels_f32();
        let multi_tap_slop_px = TOUCH_MULTI_TAP_SLOP_DP.to_pixels_f32();
        let caret_tap_slop_px = TOUCH_CARET_TAP_SLOP_DP.to_pixels_f32();
        let mut show_ime_now = false;
        let mut selection_updated = false;
        let mut pending_overscroll_samples: Vec<(PointerId, bool)> = Vec::new();
        for mut change in event.changes.iter().cloned() {
            let is_touch = change.pointer_id != MOUSE_POINTER_ID;
            match change.content {
                CursorEventContent::Pressed(PressKeyEventType::Left)
                    if config.enabled && inside && !change.is_consumed() =>
                {
                    if cfg!(target_os = "macos")
                        && !is_touch
                        && config.menu_enabled
                        && event.key_modifiers.control_key()
                    {
                        continue;
                    }
                    if !change.claim_tap_press() {
                        continue;
                    }
                    let cursor = cursor_pos.unwrap_or(PxPosition::ZERO);
                    let window = change
                        .position()
                        .unwrap_or_else(|| event.local_to_window.map_point(cursor));
                    if is_touch {
                        let next_count = last_touch_tap
                            .and_then(|(prev_time, prev_win, count)| {
                                let dt = change
                                    .timestamp
                                    .saturating_duration_since(prev_time)
                                    .as_millis();
                                let dist = prev_win.distance_to(window);
                                (dt <= TOUCH_DOUBLE_TAP_MS && dist <= multi_tap_slop_px)
                                    .then(|| (count + 1).min(3))
                            })
                            .unwrap_or(1);

                        pending_hold = Some(PendingHoldGesture {
                            pointer_id: change.pointer_id,
                            tap_count: next_count,
                            start_local: cursor,
                            start_window: window,
                            start_time: change.timestamp,
                            frame_anchor: None,
                        });
                        post_long_press_origin = None;
                        scroll_driver.on_touch_press(
                            change.pointer_id,
                            change.timestamp,
                            event.local_to_window,
                        );
                        touch_ui.with_mut(|ui| {
                            if !ui.touch_pressed {
                                ui.touch_pressed = true;
                            }
                        });
                    } else {
                        scroll_driver.cancel_for_selection_drag(controller);
                        pending_hold = None;
                        touch_ui.with_mut(|ui| {
                            ui.touch_pressed = false;
                            ui.set_handles_visible(false);
                            ui.menu_requested = false;
                        });
                        controller
                            .with(|controller| *controller.focus_handler())
                            .request_focus();
                        if let Some(position) =
                            field_click_pointer_position(cursor, geometry, controller)
                        {
                            let kind = controller
                                .with_mut(|c| c.handle_click(position, window, change.timestamp));
                            if kind == ClickType::Single && event.key_modifiers.shift_key() {
                                controller.with_mut(|c| {
                                    c.extend_selection_to_point(position);
                                });
                            } else {
                                controller.with_mut(|c| {
                                    c.click_at_point(kind, position);
                                });
                            }
                            controller.with_mut(|c| c.start_drag(kind));
                            lease.owns_drag = true;
                            active_pointer = Some(change.pointer_id);
                            held = Some(cursor);
                            show_ime_now = true;
                            change.consume();
                        }
                    }
                }
                CursorEventContent::Moved(_) => {
                    let move_win = change
                        .position()
                        .or(event.window_cursor_position)
                        .or_else(|| cursor_pos.map(|pt| event.local_to_window.map_point(pt)));
                    if let Some(hold) = pending_hold
                        && hold.pointer_id == change.pointer_id
                        && move_win
                            .is_some_and(|pt| hold.start_window.distance_to(pt) > touch_slop_px)
                    {
                        pending_hold = None;
                        touch_ui.with_mut(|ui| {
                            if ui.touch_pressed {
                                ui.touch_pressed = false;
                            }
                        });
                    }
                    if let Some((lp_id, lp_win)) = post_long_press_origin
                        && lp_id == change.pointer_id
                        && move_win.is_some_and(|pt| lp_win.distance_to(pt) > touch_slop_px)
                    {
                        post_long_press_origin = None;
                        touch_ui.with_mut(|ui| {
                            ui.active_touch_drag_pointer = Some(change.pointer_id);
                        });
                        fallback_menu.close.call();
                    }
                    if active_pointer == Some(change.pointer_id)
                        && controller.with(|c| c.is_dragging())
                    {
                        let drag_cursor = cursor_pos.or_else(|| {
                            change
                                .position()
                                .or(event.window_cursor_position)
                                .map(|point| event.local_to_window.inverse_point(point))
                        });
                        if let Some(drag_cursor) = drag_cursor {
                            held = Some(drag_cursor);
                            if let Some(target) =
                                field_drag_pointer_position(drag_cursor, geometry, controller)
                                && controller
                                    .with(|c| c.would_drag_change_selection(target.position))
                            {
                                let changed =
                                    controller.with_mut(|c| c.drag_to_point(target.position));
                                if changed && is_touch {
                                    tessera_platform::text_context_menu::perform_selection_tick_haptic();
                                }
                                selection_updated |= changed;
                            }
                            change.consume();
                        }
                    }
                }
                CursorEventContent::Released(_) => {
                    post_long_press_origin = None;
                    if let Some(hold) = pending_hold
                        && hold.pointer_id == change.pointer_id
                    {
                        pending_hold = None;
                        touch_ui.with_mut(|ui| {
                            if ui.touch_pressed {
                                ui.touch_pressed = false;
                            }
                        });
                        if change.gesture_state == tessera_ui::GestureState::TapCandidate {
                            let release_local = cursor_pos.unwrap_or(hold.start_local);
                            let release_win = change.position().unwrap_or(hold.start_window);
                            last_touch_tap = Some((change.timestamp, release_win, hold.tap_count));

                            let was_focused = controller.with(|c| c.focus_handler().is_focused());
                            let had_selection = controller.with(|c| c.has_selection());
                            let prev_offset = controller.with(|c| c.cursor_offset());
                            let prev_caret = controller.with(|c| c.cursor_rect());
                            let reopening_dismissed_ime =
                                touch_ui.with(|ui| ui.ime_dismissed_by_system);
                            if reopening_dismissed_ime {
                                touch_ui.with_mut(|ui| {
                                    ui.ime_dismissed_by_system = false;
                                    ui.ime_visible_since_focus = false;
                                });
                            }

                            controller
                                .with(|controller| *controller.focus_handler())
                                .request_focus();
                            if let Some(position) =
                                field_click_pointer_position(release_local, geometry, controller)
                            {
                                if hold.tap_count >= 2 {
                                    let kind = if hold.tap_count == 2 {
                                        ClickType::Double
                                    } else {
                                        ClickType::Triple
                                    };
                                    controller.with_mut(|c| {
                                        c.click_at_point(kind, position);
                                    });
                                    let has_sel = controller.with(|c| c.has_selection());
                                    touch_ui.with_mut(|ui| {
                                        if has_sel && config.menu_enabled {
                                            ui.refresh_clipboard_state();
                                        }
                                        ui.set_handles_visible(has_sel);
                                        ui.menu_requested = has_sel && config.menu_enabled;
                                        ui.active_touch_drag_pointer = None;
                                    });
                                    if has_sel
                                        && config.menu_enabled
                                        && !tessera_platform::text_context_menu::is_supported()
                                    {
                                        let anchor = touch_fallback_menu_anchor(
                                            geometry,
                                            controller,
                                            config.padding,
                                            Some(release_local),
                                            true,
                                            config.handle_clearance_dp,
                                        );
                                        fallback_menu.open_at.call(anchor);
                                    } else {
                                        fallback_menu.close.call();
                                    }
                                } else if config.read_only {
                                    controller.with_mut(|c| {
                                        c.click_at_point(ClickType::Single, position);
                                    });
                                    touch_ui.with_mut(|ui| {
                                        ui.set_handles_visible(false);
                                        ui.menu_requested = false;
                                        ui.active_touch_drag_pointer = None;
                                    });
                                    fallback_menu.close.call();
                                } else {
                                    let h_scroll =
                                        controller.with(|c| c.scroll_controller().horizontal());
                                    let local_tap_x = position.x - h_scroll;
                                    let local_tap_y = position.y;
                                    let near_existing_caret = was_focused
                                        && !reopening_dismissed_ime
                                        && !had_selection
                                        && prev_caret.is_some_and(|caret| {
                                            let cx = caret.x.to_f32();
                                            let cy = caret.y.to_f32();
                                            let ch = caret.height.to_f32();
                                            (local_tap_x - cx).abs() <= caret_tap_slop_px
                                                && local_tap_y >= cy - caret_tap_slop_px * 0.5
                                                && local_tap_y <= cy + ch + caret_tap_slop_px * 0.5
                                        });

                                    controller.with_mut(|c| {
                                        c.click_at_point(ClickType::Single, position);
                                    });
                                    let non_empty = controller.with(|c| !c.text().is_empty());
                                    let tapped_existing_caret = near_existing_caret
                                        && controller.with(|c| c.cursor_offset()) == prev_offset;
                                    let empty_focused_tap = was_focused
                                        && !reopening_dismissed_ime
                                        && !had_selection
                                        && !non_empty;
                                    if (tapped_existing_caret || empty_focused_tap)
                                        && config.menu_enabled
                                    {
                                        let can_open_on_empty = if empty_focused_tap {
                                            touch_ui.with_mut(|ui| {
                                                ui.refresh_clipboard_state();
                                                ui.clipboard_has_text
                                            })
                                        } else {
                                            touch_ui.with_mut(|ui| ui.refresh_clipboard_state());
                                            true
                                        };
                                        if can_open_on_empty {
                                            let next_menu = touch_ui.with(|ui| !ui.menu_requested);
                                            touch_ui.with_mut(|ui| {
                                                ui.set_handles_visible(non_empty);
                                                ui.menu_requested = next_menu;
                                                ui.active_touch_drag_pointer = None;
                                            });
                                            if !tessera_platform::text_context_menu::is_supported()
                                            {
                                                if next_menu {
                                                    let anchor = touch_fallback_menu_anchor(
                                                        geometry,
                                                        controller,
                                                        config.padding,
                                                        Some(release_local),
                                                        non_empty,
                                                        config.handle_clearance_dp,
                                                    );
                                                    fallback_menu.open_at.call(anchor);
                                                } else {
                                                    fallback_menu.close.call();
                                                }
                                            }
                                        } else {
                                            touch_ui.with_mut(|ui| {
                                                ui.set_handles_visible(false);
                                                ui.menu_requested = false;
                                                ui.active_touch_drag_pointer = None;
                                            });
                                            fallback_menu.close.call();
                                        }
                                    } else {
                                        touch_ui.with_mut(|ui| {
                                            ui.set_handles_visible(non_empty && was_focused);
                                            ui.menu_requested = false;
                                            ui.active_touch_drag_pointer = None;
                                        });
                                        fallback_menu.close.call();
                                    }
                                }
                                show_ime_now = !config.read_only;
                                change.consume();
                            }
                        }
                    }
                    if active_pointer == Some(change.pointer_id) {
                        controller.with_mut(|c| c.stop_drag());
                        lease.owns_drag = false;
                        active_pointer = None;
                        held = None;
                        if is_touch {
                            let has_sel = controller.with(|c| c.has_selection());
                            let non_empty = controller.with(|c| !c.text().is_empty());
                            let can_show_handles = has_sel || (!config.read_only && non_empty);
                            let can_show_menu = config.menu_enabled
                                && (has_sel
                                    || (!config.read_only
                                        && (non_empty
                                            || tessera_platform::clipboard::has_text()
                                                .unwrap_or(true))));
                            touch_ui.with_mut(|ui| {
                                ui.active_touch_drag_pointer = None;
                                if can_show_menu {
                                    ui.refresh_clipboard_state();
                                }
                                ui.set_handles_visible(can_show_handles);
                                ui.menu_requested = can_show_menu;
                            });
                            if can_show_menu && !tessera_platform::text_context_menu::is_supported()
                            {
                                let anchor = touch_fallback_menu_anchor(
                                    geometry,
                                    controller,
                                    config.padding,
                                    cursor_pos,
                                    can_show_handles,
                                    config.handle_clearance_dp,
                                );
                                fallback_menu.open_at.call(anchor);
                            }
                            show_ime_now = !config.read_only;
                        }
                        change.consume();
                    }
                    if is_touch {
                        scroll_driver.on_touch_release(
                            change.pointer_id,
                            change.timestamp,
                            event.local_to_window,
                            nested_scroll.as_ref(),
                            controller,
                        );
                    }
                }
                CursorEventContent::Cancelled(_) => {
                    post_long_press_origin = None;
                    if let Some(hold) = pending_hold
                        && hold.pointer_id == change.pointer_id
                    {
                        pending_hold = None;
                        touch_ui.with_mut(|ui| {
                            if ui.touch_pressed {
                                ui.touch_pressed = false;
                            }
                        });
                    }
                    if active_pointer == Some(change.pointer_id) {
                        controller.with_mut(|c| c.stop_drag());
                        lease.owns_drag = false;
                        active_pointer = None;
                        held = None;
                        if is_touch {
                            touch_ui.with_mut(|ui| {
                                ui.active_touch_drag_pointer = None;
                            });
                        }
                        change.consume();
                    }
                    if is_touch {
                        scroll_driver.on_touch_cancel(
                            change.pointer_id,
                            event.local_to_window,
                            nested_scroll.as_ref(),
                        );
                    }
                }
                CursorEventContent::Scroll(ref scroll)
                    if active_pointer == Some(change.pointer_id) =>
                {
                    let mut consumed_scroll = scroll.clone();
                    consumed_scroll.delta_x = 0.0;
                    consumed_scroll.delta_y = 0.0;
                    event.set_scroll_remainder(change.pointer_id, consumed_scroll);
                    change.consume();
                }
                CursorEventContent::Scroll(ref scroll)
                    if scroll_driver.can_handle_scroll(
                        config.enabled,
                        inside,
                        change.pointer_id,
                        scroll.source,
                    ) =>
                {
                    if let Some(hold) = pending_hold
                        && hold.pointer_id == change.pointer_id
                    {
                        pending_hold = None;
                        touch_ui.with_mut(|ui| {
                            if ui.touch_pressed {
                                ui.touch_pressed = false;
                            }
                        });
                    }
                    let (remainder, overscroll_sample) = scroll_driver.on_scroll_sample(
                        change.pointer_id,
                        change.timestamp,
                        scroll,
                        event.local_to_window,
                        nested_scroll.as_ref(),
                        controller,
                    );
                    if let Some(sample) = overscroll_sample {
                        pending_overscroll_samples.push(sample);
                    }
                    event.set_scroll_remainder(change.pointer_id, remainder);
                }
                _ => {}
            }
        }
        if (show_ime_now || selection_updated)
            && config.enabled
            && !config.read_only
            && controller.with(|c| c.focus_handler().is_focused())
        {
            let request = config
                .build_ime_request
                .call((geometry, controller, event.size));
            if show_ime_now {
                event.show_ime(request);
            } else {
                event.update_ime(request);
            }
        }
        if !pending_overscroll_samples.is_empty() {
            let final_event = scope.await_pointer_event(PointerEventPass::Final).await;
            if final_event.is_cancelled() {
                return;
            }
            for (pid, single_line) in pending_overscroll_samples {
                scroll_driver.apply_unconsumed_final_overscroll(
                    pid,
                    single_line,
                    &final_event.changes,
                    controller,
                );
            }
        }
    }
}

pub(crate) struct EditorTouchSession {
    pub(crate) menu_policy: TextEditContextMenuPolicy,
    pub(crate) pointer_config: FieldPointerConfig,
    pub(crate) modifier: Modifier,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_editor_touch_session(
    touch_memory: State<EditorTouchMemory>,
    touch_ui: State<TouchSelectionUiState>,
    fallback_menu: FallbackMenuCallbacks,
    controller: State<TextEditorController>,
    geometry: State<FieldGeometry>,
    menu_policy: TextEditContextMenuPolicy,
    padding: Dp,
    handle_clearance_dp: f32,
    build_ime_request: ImeRequestBuilder,
    enabled: bool,
    read_only: bool,
    is_secure: bool,
    on_paste: Option<CallbackWith<PasteContent, bool>>,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
) -> EditorTouchSession {
    let menu_policy = menu_policy.resolve(enabled, read_only, is_secure);
    let session_id = touch_ui.with(|ui| ui.session_id);
    let native_action_env = NativeMenuActionEnv {
        on_paste,
        on_change,
        input_transform,
        enabled,
        read_only,
        is_secure,
    };
    let haptic_flag = touch_memory.with_mut(|m| {
        if m.native_env != Some(native_action_env) {
            m.native_env = Some(native_action_env);
        }
        m.haptic_flag.clone()
    });

    for native_action in tessera_platform::text_context_menu::take_actions(session_id) {
        dispatch_native_context_menu_action(native_action, controller, touch_ui, native_action_env);
    }

    let is_focused = controller.with(|c| c.focus_handler().is_focused());
    let current_text = controller.with(|c| c.text());
    if !enabled || !is_focused {
        if touch_ui.with(|ui| {
            ui.handles_visible
                || ui.menu_requested
                || ui.touch_pressed
                || ui.ime_visible_since_focus
                || ui.ime_dismissed_by_system
                || ui.active_handle_drag.is_some()
                || ui.active_touch_drag_pointer.is_some()
        }) {
            touch_ui.with_mut(|ui| {
                ui.set_handles_visible(false);
                ui.menu_requested = false;
                ui.touch_pressed = false;
                ui.ime_visible_since_focus = false;
                ui.ime_dismissed_by_system = false;
                ui.active_handle_drag = None;
                ui.active_touch_drag_pointer = None;
                ui.last_synced_text = Some(current_text);
            });
            tessera_platform::text_context_menu::hide(session_id);
        } else if touch_ui.with(|ui| ui.last_synced_text.as_deref() != Some(current_text.as_str()))
        {
            touch_ui.with_mut(|ui| {
                ui.last_synced_text = Some(current_text);
            });
        }
        if !enabled && fallback_menu.is_open.call(()) {
            fallback_menu.close.call();
        }
    } else {
        let ime_open = tessera_ui::WindowInsets::Ime.get().bottom > Dp::ZERO;
        if ime_open {
            if touch_ui.with(|ui| !ui.ime_visible_since_focus || ui.ime_dismissed_by_system) {
                touch_ui.with_mut(|ui| {
                    ui.ime_visible_since_focus = true;
                    ui.ime_dismissed_by_system = false;
                });
            }
        } else if touch_ui.with(|ui| ui.ime_visible_since_focus && !ui.ime_dismissed_by_system) {
            let hide_collapsed_handle = !controller.with(|c| c.has_selection())
                && touch_ui.with(|ui| ui.handles_visible && !ui.menu_requested);
            touch_ui.with_mut(|ui| {
                ui.ime_dismissed_by_system = true;
                if hide_collapsed_handle {
                    ui.set_handles_visible(false);
                }
            });
        }
        if touch_ui.with(|ui| ui.last_synced_text.as_deref() != Some(current_text.as_str())) {
            let had_ui = touch_ui.with(|ui| ui.handles_visible || ui.menu_requested);
            touch_ui.with_mut(|ui| {
                ui.set_handles_visible(false);
                ui.menu_requested = false;
                ui.last_synced_text = Some(current_text);
            });
            if had_ui {
                tessera_platform::text_context_menu::hide(session_id);
            }
            if fallback_menu.is_open.call(()) {
                fallback_menu.close.call();
            }
        }
    }

    let modifier_base = if enabled {
        Modifier::new().hover_cursor_icon(winit::window::CursorIcon::Text)
    } else {
        Modifier::new()
    };
    let modifier_base = modifier_base
        .on_layout_coordinates(move |bounds| {
            if geometry.with(|geometry| geometry.outer) != Some(bounds) {
                geometry.with_mut(|geometry| geometry.outer = Some(bounds));
            }
        })
        .push_draw(TextEditSystemMenuSyncDraw {
            session_id,
            touch_ui,
            haptic_flag,
            menu_policy,
            geometry,
            controller,
            read_only,
            is_secure,
        });
    let pointer_config = FieldPointerConfig {
        enabled,
        read_only,
        menu_enabled: menu_policy.enabled,
        padding,
        handle_clearance_dp,
        build_ime_request,
    };
    let modifier_base = if menu_policy.enabled {
        let mut base = modifier_base
            .push_keyboard_input(TextEditContextMenuKeyboardNode {
                enabled: menu_policy.enabled,
                padding,
                fallback_menu,
                touch_ui,
                geometry,
                controller,
            })
            .pointer_input(
                (menu_policy, fallback_menu, controller, enabled),
                move |mut scope| async move {
                    detect_tap_gestures(
                        &mut scope,
                        TapGestureConfig {
                            pass: PointerEventPass::Initial,
                            button: PressKeyEventType::Right,
                            slop_px: Dp(8.0).to_pixels_f32(),
                            consume_down: true,
                            consume_up: true,
                            ..Default::default()
                        },
                        |gesture| {
                            if let TapGesture::Tapped(down, up) = gesture
                                && let Some(anchor) = up
                                    .position()
                                    .map(|point| down.local_to_window.inverse_point(point))
                                    .or(down.local_position)
                            {
                                open_context_menu_from_secondary_press(
                                    anchor,
                                    geometry,
                                    controller,
                                    touch_ui,
                                    fallback_menu,
                                    enabled,
                                );
                            }
                        },
                    )
                    .await;
                },
            );
        if cfg!(target_os = "macos") {
            base = base.pointer_input(
                (menu_policy, fallback_menu, controller, enabled),
                move |mut scope| async move {
                    loop {
                        let event = scope.await_pointer_event(PointerEventPass::Initial).await;
                        if event.is_cancelled() {
                            return;
                        }
                        if !event.key_modifiers.control_key() {
                            continue;
                        }
                        for mut change in event.changes.iter().cloned() {
                            if change.pointer_id == MOUSE_POINTER_ID
                                && matches!(
                                    change.content,
                                    CursorEventContent::Pressed(PressKeyEventType::Left)
                                )
                                && !change.is_consumed()
                                && let Some(anchor) = event.cursor_position.filter(|pos| {
                                    pos.x >= 0.0
                                        && pos.y >= 0.0
                                        && pos.x < event.size.width.to_f32()
                                        && pos.y < event.size.height.to_f32()
                                })
                            {
                                open_context_menu_from_secondary_press(
                                    anchor,
                                    geometry,
                                    controller,
                                    touch_ui,
                                    fallback_menu,
                                    enabled,
                                );
                                change.consume();
                            }
                        }
                    }
                },
            );
        }
        base
    } else {
        modifier_base
    };
    let nested_scroll = NestedScrollConnection::nearest();
    let modifier = modifier_base.pointer_input(
        (controller, pointer_config, nested_scroll.clone()),
        move |scope| {
            text_edit_pointer_detector(
                scope,
                controller,
                geometry,
                fallback_menu,
                touch_ui,
                pointer_config,
                nested_scroll.clone(),
            )
        },
    );

    EditorTouchSession {
        menu_policy,
        pointer_config,
        modifier,
    }
}

fn open_context_menu_from_secondary_press(
    anchor: PxPosition,
    geometry: State<FieldGeometry>,
    controller: State<TextEditorController>,
    touch_ui: State<TouchSelectionUiState>,
    fallback_menu: FallbackMenuCallbacks,
    enabled: bool,
) {
    prepare_context_menu_at_point(anchor, geometry, controller, enabled);
    if tessera_platform::text_context_menu::is_supported() {
        touch_ui.with_mut(|ui| {
            ui.set_handles_visible(false);
            ui.refresh_clipboard_state();
            ui.menu_requested = true;
        });
    } else {
        touch_ui.with_mut(|ui| {
            ui.set_handles_visible(false);
            ui.menu_requested = false;
            ui.refresh_clipboard_state();
        });
        fallback_menu.open_at.call(anchor);
    }
}

/// Scroll speed grows with the distance past the edge, independent of how
/// often the pointer reports movement. One frame is capped to avoid jumps
/// after a stall.
pub(crate) fn auto_scroll_speed(overflow: Px) -> f32 {
    const BASE: f32 = 240.0;
    const PER_PX: f32 = 10.0;
    const MAX_DISTANCE: f32 = 240.0;
    let distance = overflow.to_f32().abs().min(MAX_DISTANCE);
    (BASE + distance * PER_PX) * overflow.to_f32().signum()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TouchScrollAxisLock {
    Horizontal,
    Vertical,
}

pub(crate) struct EditorTouchScrollDriver {
    captured_touch_pointer: Option<PointerId>,
    touch_axis_lock: Option<TouchScrollAxisLock>,
    touch_engaged_editor: bool,
    velocity_tracker: Option<ScrollVelocityTracker>,
    active_inertia: Option<SplineInertia>,
    inertia_last_tick: Option<Instant>,
    expected_scroll_generation: u64,
    last_transform: LocalToWindow,
    overscroll_x: Animatable,
    overscroll_y: Animatable,
    overscroll_last_tick: Option<Instant>,
}

impl EditorTouchScrollDriver {
    pub(crate) fn new() -> Self {
        Self {
            captured_touch_pointer: None,
            touch_axis_lock: None,
            touch_engaged_editor: false,
            velocity_tracker: None,
            active_inertia: None,
            inertia_last_tick: None,
            expected_scroll_generation: 0,
            last_transform: LocalToWindow::IDENTITY,
            overscroll_x: Animatable::spring(
                0.0,
                EDITOR_OVERSCROLL_STIFFNESS,
                EDITOR_OVERSCROLL_DAMPING,
            ),
            overscroll_y: Animatable::spring(
                0.0,
                EDITOR_OVERSCROLL_STIFFNESS,
                EDITOR_OVERSCROLL_DAMPING,
            ),
            overscroll_last_tick: None,
        }
    }

    pub(crate) fn needs_frame_clock(&self) -> bool {
        self.active_inertia.is_some()
            || (self.captured_touch_pointer.is_none()
                && (!self.overscroll_x.is_idle() || !self.overscroll_y.is_idle()))
    }

    pub(crate) fn on_touch_press(
        &mut self,
        pointer_id: PointerId,
        now: Instant,
        transform: LocalToWindow,
    ) {
        self.captured_touch_pointer = Some(pointer_id);
        self.touch_axis_lock = None;
        self.touch_engaged_editor = false;
        self.active_inertia = None;
        self.inertia_last_tick = None;
        self.overscroll_last_tick = None;
        self.last_transform = transform;
        self.velocity_tracker = Some(ScrollVelocityTracker::new(
            now,
            EDITOR_SCROLL_VELOCITY_SAMPLE_WINDOW,
            EDITOR_SCROLL_VELOCITY_IDLE_CUTOFF,
        ));
    }

    pub(crate) fn cancel_for_selection_drag(&mut self, controller: State<TextEditorController>) {
        self.captured_touch_pointer = None;
        self.touch_axis_lock = None;
        self.touch_engaged_editor = false;
        self.velocity_tracker = None;
        self.active_inertia = None;
        self.inertia_last_tick = None;
        self.overscroll_last_tick = None;
        self.overscroll_x =
            Animatable::spring(0.0, EDITOR_OVERSCROLL_STIFFNESS, EDITOR_OVERSCROLL_DAMPING);
        self.overscroll_y =
            Animatable::spring(0.0, EDITOR_OVERSCROLL_STIFFNESS, EDITOR_OVERSCROLL_DAMPING);
        if controller.is_alive() && controller.with(|c| c.overscroll_offset()) != (0.0, 0.0) {
            controller.with_mut(|c| {
                c.set_overscroll_offset(0.0, 0.0);
            });
        }
    }

    pub(crate) fn can_handle_scroll(
        &self,
        enabled: bool,
        inside: bool,
        pointer_id: PointerId,
        source: ScrollEventSource,
    ) -> bool {
        enabled
            && (inside
                || (source == ScrollEventSource::Touch
                    && self.captured_touch_pointer == Some(pointer_id)))
    }

    fn unwind_overscroll_axis(spring: &mut Animatable, delta: f32) -> (f32, f32) {
        let current = spring.value();
        if current.abs() <= 0.05 || delta * current >= 0.0 {
            return (0.0, delta);
        }
        if (current + delta) * current <= 0.0 {
            *spring =
                Animatable::spring(0.0, EDITOR_OVERSCROLL_STIFFNESS, EDITOR_OVERSCROLL_DAMPING);
            (-current, delta + current)
        } else {
            let next = current + delta;
            let mut next_spring =
                Animatable::spring(next, EDITOR_OVERSCROLL_STIFFNESS, EDITOR_OVERSCROLL_DAMPING);
            next_spring.set_target(0.0);
            *spring = next_spring;
            (delta, 0.0)
        }
    }

    fn add_drag_overscroll_axis(spring: &mut Animatable, raw_delta: f32) {
        let max_px = EDITOR_MAX_OVERSCROLL_DP.to_pixels_f32().max(1.0);
        let current = spring.value();
        let resistance = 0.45 / (1.0 + (current.abs() / max_px) * 2.0);
        let next = (current + raw_delta * resistance).clamp(-max_px, max_px);
        let mut next_spring =
            Animatable::spring(next, EDITOR_OVERSCROLL_STIFFNESS, EDITOR_OVERSCROLL_DAMPING);
        next_spring.set_target(0.0);
        *spring = next_spring;
    }

    fn sync_controller_overscroll(&self, controller: State<TextEditorController>) {
        let target = (self.overscroll_x.value(), self.overscroll_y.value());
        let current = controller.with(|c| c.overscroll_offset());
        if (current.0 - target.0).abs() >= 0.05
            || (current.1 - target.1).abs() >= 0.05
            || ((target.0 == 0.0 || target.1 == 0.0) && current != target)
        {
            controller.with_mut(|c| {
                c.set_overscroll_offset(target.0, target.1);
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn on_scroll_sample(
        &mut self,
        pointer_id: PointerId,
        timestamp: Instant,
        scroll: &ScrollEventContent,
        transform: LocalToWindow,
        nested_scroll: Option<&NestedScrollConnection>,
        controller: State<TextEditorController>,
    ) -> (ScrollEventContent, Option<(PointerId, bool)>) {
        self.last_transform = transform;
        let mut remainder = scroll.clone();
        let (dx, dy) = normalize_platform_scroll_delta(
            scroll.delta_x,
            scroll.delta_y,
            scroll.unit,
            scroll.source,
        );
        let single_line = controller.with(|c| c.single_line());
        let connection = nested_scroll.map(|conn| conn.in_space(transform));

        if single_line {
            if scroll.source == ScrollEventSource::Touch {
                if self.touch_axis_lock.is_none()
                    && (dx.abs() > f32::EPSILON || dy.abs() > f32::EPSILON)
                {
                    let has_h_overflow = controller.with_mut(|c| c.has_horizontal_overflow());
                    let lock = if !has_h_overflow || dy.abs() > dx.abs() * 1.15 {
                        TouchScrollAxisLock::Vertical
                    } else {
                        TouchScrollAxisLock::Horizontal
                    };
                    self.touch_axis_lock = Some(lock);
                }
                if self.touch_axis_lock != Some(TouchScrollAxisLock::Horizontal) {
                    return (remainder, None);
                }

                let has_h_overflow = controller.with_mut(|c| c.has_horizontal_overflow());
                self.touch_engaged_editor |= has_h_overflow;
                let (unwound_x, dx_after_unwind) =
                    Self::unwind_overscroll_axis(&mut self.overscroll_x, dx);
                if unwound_x.abs() > f32::EPSILON {
                    self.sync_controller_overscroll(controller);
                }
                let available = ScrollDelta::new(dx_after_unwind, 0.0);
                let pre = connection
                    .as_ref()
                    .map(|conn| conn.pre_scroll(available, ScrollEventSource::Touch))
                    .unwrap_or(ScrollDelta::ZERO);
                let after_pre = available - pre;
                let child = if after_pre.x.abs() > f32::EPSILON && has_h_overflow {
                    let consumed =
                        controller.with_mut(|c| c.scroll_horizontal_consumed(-after_pre.x));
                    if consumed.abs() > f32::EPSILON {
                        controller.with_mut(|c| c.note_touch_scroll_activity());
                    }
                    ScrollDelta::new(-consumed, 0.0)
                } else {
                    ScrollDelta::ZERO
                };
                let after_child = after_pre - child;
                let post = connection
                    .as_ref()
                    .map(|conn| conn.post_scroll(child, after_child, ScrollEventSource::Touch))
                    .unwrap_or(ScrollDelta::ZERO);
                let remaining = after_child - post;

                if (has_h_overflow || !(pre + child + post).is_zero())
                    && let Some(tracker) = &mut self.velocity_tracker
                {
                    let win_vec = transform.map_vector(PxPosition::from_f32_xy(dx, 0.0));
                    tracker.push_delta(timestamp, win_vec.x, 0.0);
                }
                remainder.delta_x = remaining.x;
                remainder.delta_y = 0.0;
                remainder.unit = ScrollDeltaUnit::Pixel;
                let check_overscroll =
                    (has_h_overflow && remaining.x.abs() > 0.01).then_some((pointer_id, true));
                return (remainder, check_overscroll);
            }

            let use_y_as_x = scroll.source == ScrollEventSource::Wheel
                && dx.abs() <= f32::EPSILON
                && dy.abs() > f32::EPSILON;
            let has_h_overflow = controller.with_mut(|c| c.has_horizontal_overflow());
            if use_y_as_x {
                if has_h_overflow {
                    let consumed = controller.with_mut(|c| c.scroll_horizontal_consumed(-dy));
                    remainder.delta_y = dy + consumed;
                    remainder.delta_x = dx;
                    remainder.unit = ScrollDeltaUnit::Pixel;
                }
                return (remainder, None);
            }
            if dx.abs() > f32::EPSILON {
                let available = ScrollDelta::new(dx, 0.0);
                let pre = connection
                    .as_ref()
                    .map(|conn| conn.pre_scroll(available, scroll.source))
                    .unwrap_or(ScrollDelta::ZERO);
                let after_pre = available - pre;
                let child = if after_pre.x.abs() > f32::EPSILON && has_h_overflow {
                    let consumed =
                        controller.with_mut(|c| c.scroll_horizontal_consumed(-after_pre.x));
                    if consumed.abs() > f32::EPSILON {
                        controller.with_mut(|c| c.note_touch_scroll_activity());
                    }
                    ScrollDelta::new(-consumed, 0.0)
                } else {
                    ScrollDelta::ZERO
                };
                let after_child = after_pre - child;
                let post = connection
                    .as_ref()
                    .map(|conn| conn.post_scroll(child, after_child, scroll.source))
                    .unwrap_or(ScrollDelta::ZERO);
                let remaining = after_child - post;
                remainder.delta_x = remaining.x;
                remainder.delta_y = dy;
                remainder.unit = ScrollDeltaUnit::Pixel;
            }
            return (remainder, None);
        }

        let has_v_overflow = controller.with_mut(|c| c.has_vertical_overflow());
        let mut dy_for_scroll = dy;
        if scroll.source == ScrollEventSource::Touch {
            self.touch_engaged_editor |= has_v_overflow;
            let (unwound_y, dy_after_unwind) =
                Self::unwind_overscroll_axis(&mut self.overscroll_y, dy);
            if unwound_y.abs() > f32::EPSILON {
                self.sync_controller_overscroll(controller);
            }
            dy_for_scroll = dy_after_unwind;
        }
        if dy_for_scroll.abs() > f32::EPSILON || connection.is_some() {
            let available = ScrollDelta::new(0.0, dy_for_scroll);
            let pre = connection
                .as_ref()
                .map(|conn| conn.pre_scroll(available, scroll.source))
                .unwrap_or(ScrollDelta::ZERO);
            let after_pre = available - pre;
            let child = if after_pre.y.abs() > f32::EPSILON && has_v_overflow {
                let consumed = controller.with_mut(|c| c.scroll_vertical_consumed(-after_pre.y));
                if scroll.source == ScrollEventSource::Touch && consumed.abs() > f32::EPSILON {
                    controller.with_mut(|c| c.note_touch_scroll_activity());
                }
                ScrollDelta::new(0.0, -consumed)
            } else {
                ScrollDelta::ZERO
            };
            let after_child = after_pre - child;
            let post = connection
                .as_ref()
                .map(|conn| conn.post_scroll(child, after_child, scroll.source))
                .unwrap_or(ScrollDelta::ZERO);
            let remaining = after_child - post;

            if scroll.source == ScrollEventSource::Touch
                && (has_v_overflow || !(pre + child + post).is_zero())
                && let Some(tracker) = &mut self.velocity_tracker
            {
                let win_vec = transform.map_vector(PxPosition::from_f32_xy(0.0, dy));
                tracker.push_delta(timestamp, 0.0, win_vec.y);
            }

            remainder.delta_y = remaining.y;
            remainder.delta_x = dx;
            remainder.unit = ScrollDeltaUnit::Pixel;
            let check_overscroll = (scroll.source == ScrollEventSource::Touch
                && has_v_overflow
                && remaining.y.abs() > 0.01)
                .then_some((pointer_id, false));
            return (remainder, check_overscroll);
        }

        (remainder, None)
    }

    pub(crate) fn apply_unconsumed_final_overscroll(
        &mut self,
        pointer_id: PointerId,
        single_line: bool,
        final_changes: &[PointerChange],
        controller: State<TextEditorController>,
    ) {
        if self.captured_touch_pointer != Some(pointer_id) {
            return;
        }
        for change in final_changes {
            if change.pointer_id != pointer_id || change.is_consumed() {
                continue;
            }
            if let CursorEventContent::Scroll(ref scroll) = change.content
                && scroll.source == ScrollEventSource::Touch
            {
                let (dx, dy) = normalize_platform_scroll_delta(
                    scroll.delta_x,
                    scroll.delta_y,
                    scroll.unit,
                    scroll.source,
                );
                if single_line && dx.abs() > 0.01 {
                    Self::add_drag_overscroll_axis(&mut self.overscroll_x, dx);
                    self.sync_controller_overscroll(controller);
                } else if !single_line && dy.abs() > 0.01 {
                    Self::add_drag_overscroll_axis(&mut self.overscroll_y, dy);
                    self.sync_controller_overscroll(controller);
                }
            }
        }
    }

    pub(crate) fn on_touch_release(
        &mut self,
        pointer_id: PointerId,
        now: Instant,
        transform: LocalToWindow,
        nested_scroll: Option<&NestedScrollConnection>,
        controller: State<TextEditorController>,
    ) {
        if self.captured_touch_pointer != Some(pointer_id) {
            return;
        }
        self.captured_touch_pointer = None;
        self.last_transform = transform;
        let axis_lock = self.touch_axis_lock.take();
        let engaged = std::mem::replace(&mut self.touch_engaged_editor, false);
        self.overscroll_x.set_target(0.0);
        self.overscroll_y.set_target(0.0);
        self.overscroll_last_tick = Some(now);

        let raw_window_vel = self
            .velocity_tracker
            .take()
            .and_then(|mut tracker| tracker.resolve(now))
            .unwrap_or_default();
        if !engaged {
            return;
        }

        let local_vec =
            transform.inverse_vector(PxPosition::from_f32_xy(raw_window_vel.x, raw_window_vel.y));
        let single_line = controller.with(|c| c.single_line());
        let scale = (tessera_ui::dp::scale_factor() as f32 / transform.scale().max(f32::EPSILON))
            .max(f32::EPSILON);
        let start_threshold = EDITOR_SCROLL_INERTIA_START_THRESHOLD_DP * scale;
        let min_threshold = EDITOR_SCROLL_INERTIA_MIN_VELOCITY_DP * scale;
        let max_vel = EDITOR_SCROLL_INERTIA_MAX_VELOCITY_DP * scale;

        let mut vx = if single_line && axis_lock == Some(TouchScrollAxisLock::Horizontal) {
            local_vec.x.clamp(-max_vel, max_vel)
        } else {
            0.0
        };
        let mut vy = if !single_line {
            local_vec.y.clamp(-max_vel, max_vel)
        } else {
            0.0
        };
        if vx.abs() < start_threshold {
            vx = 0.0;
        }
        if vy.abs() < start_threshold {
            vy = 0.0;
        }

        let connection = nested_scroll.map(|conn| conn.in_space(transform));
        let available_vel = ScrollVelocity::new(vx, vy);
        let pre_consumed = if !available_vel.is_zero() {
            connection
                .as_ref()
                .map(|conn| conn.pre_fling(available_vel))
                .unwrap_or(ScrollVelocity::ZERO)
        } else {
            ScrollVelocity::ZERO
        };
        let remaining_vel = available_vel - pre_consumed;
        if remaining_vel.x.abs() >= min_threshold || remaining_vel.y.abs() >= min_threshold {
            self.active_inertia = Some(SplineInertia::new(
                0.0,
                0.0,
                PhysicsScrollVelocity::new(remaining_vel.x, remaining_vel.y),
                scale,
            ));
            self.inertia_last_tick = Some(now);
            self.expected_scroll_generation = controller.with(|c| c.scroll_generation());
        } else if let Some(conn) = &connection {
            conn.post_fling(ScrollVelocity::ZERO);
        }
    }

    pub(crate) fn on_touch_cancel(
        &mut self,
        pointer_id: PointerId,
        transform: LocalToWindow,
        nested_scroll: Option<&NestedScrollConnection>,
    ) {
        if self.captured_touch_pointer != Some(pointer_id) {
            return;
        }
        self.captured_touch_pointer = None;
        self.touch_axis_lock = None;
        self.touch_engaged_editor = false;
        self.velocity_tracker = None;
        self.active_inertia = None;
        self.inertia_last_tick = None;
        self.overscroll_x.set_target(0.0);
        self.overscroll_y.set_target(0.0);
        self.overscroll_last_tick = None;
        if let Some(conn) = nested_scroll {
            conn.in_space(transform).post_fling(ScrollVelocity::ZERO);
        }
    }

    pub(crate) fn on_frame(
        &mut self,
        now: Instant,
        nested_scroll: Option<&NestedScrollConnection>,
        controller: State<TextEditorController>,
    ) {
        let transform = self.last_transform;
        let connection = nested_scroll.map(|conn| conn.in_space(transform));

        if let Some(mut inertia) = self.active_inertia.take() {
            if controller.with(|c| c.scroll_generation()) != self.expected_scroll_generation {
                self.inertia_last_tick = None;
            } else {
                let last = self.inertia_last_tick.replace(now).unwrap_or(now);
                let dt = now.saturating_duration_since(last);
                let step = inertia.advance(dt);
                let displacement = ScrollDelta::new(step.x, step.y);
                let single_line = controller.with(|c| c.single_line());

                let pre = connection
                    .as_ref()
                    .map(|conn| conn.pre_scroll(displacement, ScrollEventSource::Touch))
                    .unwrap_or(ScrollDelta::ZERO);
                let after_pre = displacement - pre;
                let child = if single_line {
                    if after_pre.x.abs() > f32::EPSILON
                        && controller.with_mut(|c| c.has_horizontal_overflow())
                    {
                        let consumed =
                            controller.with_mut(|c| c.scroll_horizontal_consumed(-after_pre.x));
                        if consumed.abs() > f32::EPSILON {
                            controller.with_mut(|c| c.note_touch_scroll_activity());
                        }
                        ScrollDelta::new(-consumed, 0.0)
                    } else {
                        ScrollDelta::ZERO
                    }
                } else if after_pre.y.abs() > f32::EPSILON
                    && controller.with_mut(|c| c.has_vertical_overflow())
                {
                    let consumed =
                        controller.with_mut(|c| c.scroll_vertical_consumed(-after_pre.y));
                    if consumed.abs() > f32::EPSILON {
                        controller.with_mut(|c| c.note_touch_scroll_activity());
                    }
                    ScrollDelta::new(0.0, -consumed)
                } else {
                    ScrollDelta::ZERO
                };
                self.expected_scroll_generation = controller.with(|c| c.scroll_generation());
                let after_child = after_pre - child;
                let post = connection
                    .as_ref()
                    .map(|conn| conn.post_scroll(child, after_child, ScrollEventSource::Touch))
                    .unwrap_or(ScrollDelta::ZERO);
                let remaining = after_child - post;

                let mut boundary_velocity = ScrollVelocity::ZERO;
                if single_line && remaining.x.abs() > 0.05 {
                    boundary_velocity.x = inertia.velocity_x;
                    inertia.stop_x();
                }
                if !single_line && remaining.y.abs() > 0.05 {
                    boundary_velocity.y = inertia.velocity_y;
                    inertia.stop_y();
                }

                let scale = (tessera_ui::dp::scale_factor() as f32
                    / transform.scale().max(f32::EPSILON))
                .max(f32::EPSILON);
                let stop_speed = EDITOR_SCROLL_INERTIA_MIN_VELOCITY_DP * scale;
                let still_active = !inertia.is_finished()
                    && (inertia.velocity_x.abs() >= stop_speed
                        || inertia.velocity_y.abs() >= stop_speed);
                if still_active {
                    self.active_inertia = Some(inertia);
                    self.inertia_last_tick = Some(now);
                } else {
                    self.inertia_last_tick = None;
                    let post_consumed = connection
                        .as_ref()
                        .map(|conn| conn.post_fling(boundary_velocity))
                        .unwrap_or(ScrollVelocity::ZERO);
                    let unabsorbed = boundary_velocity - post_consumed;
                    let max_px = EDITOR_MAX_OVERSCROLL_DP.to_pixels_f32().max(1.0);
                    if unabsorbed.x.abs() >= stop_speed {
                        let cur = self.overscroll_x.value().clamp(-max_px, max_px);
                        let mut sp = Animatable::spring(
                            cur,
                            EDITOR_OVERSCROLL_STIFFNESS,
                            EDITOR_OVERSCROLL_DAMPING,
                        )
                        .with_velocity((unabsorbed.x * 0.2).clamp(-max_px * 18.0, max_px * 18.0));
                        sp.set_target(0.0);
                        self.overscroll_x = sp;
                        self.overscroll_last_tick = Some(now);
                    }
                    if unabsorbed.y.abs() >= stop_speed {
                        let cur = self.overscroll_y.value().clamp(-max_px, max_px);
                        let mut sp = Animatable::spring(
                            cur,
                            EDITOR_OVERSCROLL_STIFFNESS,
                            EDITOR_OVERSCROLL_DAMPING,
                        )
                        .with_velocity((unabsorbed.y * 0.2).clamp(-max_px * 18.0, max_px * 18.0));
                        sp.set_target(0.0);
                        self.overscroll_y = sp;
                        self.overscroll_last_tick = Some(now);
                    }
                }
            }
        }

        if self.captured_touch_pointer.is_none()
            && (!self.overscroll_x.is_idle() || !self.overscroll_y.is_idle())
        {
            let last = self.overscroll_last_tick.replace(now).unwrap_or(now);
            let dt = now.saturating_duration_since(last).as_secs_f32();
            if dt > 0.0 {
                let max_px = EDITOR_MAX_OVERSCROLL_DP.to_pixels_f32().max(1.0);
                self.overscroll_x.tick(dt);
                self.overscroll_y.tick(dt);
                if self.overscroll_x.value().abs() > max_px {
                    let clamped = self.overscroll_x.value().clamp(-max_px, max_px);
                    let mut sp = Animatable::spring(
                        clamped,
                        EDITOR_OVERSCROLL_STIFFNESS,
                        EDITOR_OVERSCROLL_DAMPING,
                    );
                    sp.set_target(0.0);
                    self.overscroll_x = sp;
                }
                if self.overscroll_y.value().abs() > max_px {
                    let clamped = self.overscroll_y.value().clamp(-max_px, max_px);
                    let mut sp = Animatable::spring(
                        clamped,
                        EDITOR_OVERSCROLL_STIFFNESS,
                        EDITOR_OVERSCROLL_DAMPING,
                    );
                    sp.set_target(0.0);
                    self.overscroll_y = sp;
                }
                self.sync_controller_overscroll(controller);
            }
            if self.overscroll_x.is_idle() && self.overscroll_y.is_idle() {
                self.overscroll_last_tick = None;
                self.sync_controller_overscroll(controller);
            }
        }
    }
}

/// Helper to keep hidden touch handle/magnifier overlays out of accessibility.
pub(crate) fn hidden_overlay_semantics() -> SemanticsArgs {
    SemanticsArgs {
        hidden: true,
        ..Default::default()
    }
}
