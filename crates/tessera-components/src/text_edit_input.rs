use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, Callback, CallbackWith, ComputedData, Dp,
    ImeInput, ImeInputModifierNode, ImeRequest, KeyboardInput, KeyboardInputModifierNode,
    KeyboardType, Modifier, Px, PxPosition, PxSize, SemanticsModifierNode, State,
    accesskit::{Action, Role},
    clipboard::{ClipboardAction, ClipboardInput, ClipboardInputModifierNode},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    winit,
};

use crate::{
    pipelines::text::editor::{TextEditAction, TextEditMotion},
    text_edit_core::{
        PlannedImeEvent, RectDef, TextEditorController, effective_logical_key, shortcut_key_letter,
    },
    text_edit_overlay::is_context_menu_shortcut,
};

const OUTER_CARET_REVEAL_MARGIN_DP: Dp = Dp(16.0);

#[derive(Clone, PartialEq)]
pub(crate) struct TextEditInput {
    pub(crate) enabled: bool,
    pub(crate) read_only: bool,
    pub(crate) is_secure: bool,
    pub(crate) single_line: bool,
    pub(crate) on_change: CallbackWith<String, String>,
    pub(crate) on_submit: Callback,
    pub(crate) input_transform: Option<CallbackWith<String, String>>,
    pub(crate) accessibility_label: Option<String>,
    pub(crate) accessibility_description: Option<String>,
    pub(crate) content_insets: TextEditInsets,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct TextEditInsets {
    pub(crate) horizontal: Dp,
    pub(crate) vertical: Dp,
    pub(crate) border: Dp,
}

impl TextEditInsets {
    fn origin(self) -> PxPosition {
        // The layout rounds the border and padding in separate modifier stages.
        let border = Px(self.border.to_pixels_u32() as i32);
        PxPosition::new(
            Px::from(self.horizontal) + border,
            Px::from(self.vertical) + border,
        )
    }
}

struct TextInputKeyboardModifierNode {
    args: TextEditInput,
    controller: State<TextEditorController>,
}

impl KeyboardInputModifierNode for TextInputKeyboardModifierNode {
    fn on_keyboard_input(&self, mut input: KeyboardInput<'_>) {
        handle_text_input_keyboard(
            &mut input,
            &self.args,
            &self.controller,
            &self.args.on_change,
            &self.args.input_transform,
        );
    }
}

struct TextInputImeModifierNode {
    args: TextEditInput,
    controller: State<TextEditorController>,
}

struct TextInputClipboardModifierNode {
    args: TextEditInput,
    controller: State<TextEditorController>,
}

impl ClipboardInputModifierNode for TextInputClipboardModifierNode {
    fn on_clipboard_input(&self, mut input: ClipboardInput<'_>) {
        let controller = self.controller;
        if !self.args.enabled || !controller.with(|c| c.focus_handler().is_focused()) {
            return;
        }
        input.handle();
        match input.action {
            ClipboardAction::Paste(text) => {
                if !self.args.read_only {
                    controller.with_mut(|c| {
                        c.replace_selected_text_with_pipeline(
                            text,
                            self.args.on_change,
                            self.args.input_transform,
                        );
                    });
                }
            }
            ClipboardAction::Copy | ClipboardAction::Cut => {
                if self.args.is_secure {
                    return;
                }
                if self.args.read_only && matches!(input.action, ClipboardAction::Cut) {
                    return;
                }
                let Some(text) = controller.with(|c| c.selected_text()) else {
                    return;
                };
                if matches!(input.action, ClipboardAction::Cut) {
                    let (version, selection) =
                        controller.with(|c| (c.text_layout_version(), c.selection()));
                    let on_change = self.args.on_change;
                    let input_transform = self.args.input_transform;
                    input.write_text(text, move || {
                        if controller.is_alive()
                            && controller.with(|c| {
                                c.text_layout_version() == version && c.selection() == selection
                            })
                        {
                            controller.with_mut(|c| {
                                c.replace_selected_text_with_pipeline(
                                    "",
                                    on_change,
                                    input_transform,
                                );
                            });
                        }
                    });
                } else {
                    input.write_text(text, || {});
                }
            }
        }
    }
}

impl ImeInputModifierNode for TextInputImeModifierNode {
    fn on_ime_input(&self, mut input: ImeInput<'_>) {
        handle_text_input_ime(
            &mut input,
            &self.args,
            &self.controller,
            &self.args.on_change,
            &self.args.input_transform,
        );
    }
}

pub(crate) fn attach_text_edit_non_pointer_input(
    base: Modifier,
    args: TextEditInput,
    controller: State<TextEditorController>,
) -> Modifier {
    base.on_focus_changed(move |focus: tessera_ui::FocusState| {
        if !focus.is_focused()
            && controller.is_alive()
            && controller.with(|c| c.composition().is_some())
        {
            controller.with_mut(|c| c.clear_composition());
        }
    })
    .push_semantics(TextInputSemanticsModifierNode {
        args: args.clone(),
        controller,
    })
    .push_keyboard_input(TextInputKeyboardModifierNode {
        args: args.clone(),
        controller,
    })
    .push_clipboard_input(TextInputClipboardModifierNode {
        args: args.clone(),
        controller,
    })
    .push_ime_input(TextInputImeModifierNode { args, controller })
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct DragSelectionPointerPosition {
    position: PxPosition,
    overflow_x: Px,
    overflow_y: Px,
}

#[cfg(test)]
fn drag_selection_pointer_position_in_viewport(
    cursor_pos: PxPosition,
    size: ComputedData,
    text_origin: PxPosition,
) -> DragSelectionPointerPosition {
    let viewport_size = text_viewport_size_from_origin(size, text_origin);
    let viewport_width = viewport_size.width.0 as f32;
    let viewport_height = viewport_size.height.0 as f32;
    let text_relative_x = cursor_pos.x - text_origin.x;
    let text_relative_y = cursor_pos.y - text_origin.y;
    let overflow_x = if text_relative_x < 0.0 {
        Px(text_relative_x.round() as i32)
    } else if text_relative_x > viewport_width {
        Px((text_relative_x - viewport_width).round() as i32)
    } else {
        Px::ZERO
    };
    let overflow_y = if text_relative_y < 0.0 {
        Px(text_relative_y.round() as i32)
    } else if text_relative_y > viewport_height {
        Px((text_relative_y - viewport_height).round() as i32)
    } else {
        Px::ZERO
    };
    let clamped_x = text_relative_x.clamp(0.0, viewport_width);
    let clamped_y = text_relative_y.clamp(0.0, viewport_height);

    DragSelectionPointerPosition {
        position: PxPosition::from_f32_xy(clamped_x, clamped_y),
        overflow_x,
        overflow_y,
    }
}

#[cfg(test)]
fn text_viewport_size_from_origin(size: ComputedData, text_origin: PxPosition) -> ComputedData {
    let width = (size.width.0 as f32 - text_origin.x * 2.0).round() as i32;
    let height = (size.height.0 as f32 - text_origin.y * 2.0).round() as i32;
    ComputedData {
        width: Px(width).max(Px::ZERO),
        height: Px(height).max(Px::ZERO),
    }
}

fn handle_editor_escape(
    controller: &mut TextEditorController,
    state: winit::event::ElementState,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
) -> bool {
    if state != winit::event::ElementState::Pressed
        || (controller.composition().is_none() && !controller.has_selection())
    {
        return false;
    }
    controller.apply_action_with_pipeline(TextEditAction::Escape, on_change, input_transform);
    true
}

fn handle_text_input_keyboard(
    input: &mut tessera_ui::KeyboardInput<'_>,
    args: &TextEditInput,
    controller: &State<TextEditorController>,
    on_change: &CallbackWith<String, String>,
    input_transform: &Option<CallbackWith<String, String>>,
) {
    if !args.enabled || !controller.with(|s| s.focus_handler().is_focused()) {
        return;
    }

    let before_edit = controller.with(|c| {
        (
            c.text_layout_version(),
            c.selection(),
            c.composition().map(|comp| comp.range.clone()),
        )
    });

    let is_macos = cfg!(target_os = "macos");
    let is_ctrl = if is_macos {
        input.key_modifiers.super_key()
    } else {
        input.key_modifiers.control_key() || input.key_modifiers.super_key()
    };
    let is_shift = input.key_modifiers.shift_key();
    let mut all_actions = Vec::new();
    let mut should_block_keyboard = false;
    for key_event in input.keyboard_events.iter().cloned() {
        let logical_key = effective_logical_key(&key_event);
        if logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape) {
            should_block_keyboard |= controller.with_mut(|controller| {
                handle_editor_escape(controller, key_event.state, *on_change, *input_transform)
            });
            continue;
        }
        if let Some(behavior) =
            single_line_key_behavior(args.single_line, key_event.state, &logical_key)
        {
            match behavior {
                SingleLineKeyBehavior::Submit => {
                    if controller.with(|c| c.composition().is_some()) {
                        should_block_keyboard = true;
                    } else if args.on_submit != Callback::noop() {
                        args.on_submit.call();
                        should_block_keyboard = true;
                    } else if args.single_line {
                        should_block_keyboard = true;
                    }
                }
                SingleLineKeyBehavior::Propagate => {}
            }
            continue;
        }

        if let Some(behavior) =
            clipboard_shortcut_for_key(is_ctrl, is_shift, key_event.state, &logical_key)
        {
            should_block_keyboard = true;
            #[cfg(not(target_family = "wasm"))]
            match behavior {
                ClipboardShortcutBehavior::Copy => {
                    if !args.is_secure {
                        controller.with(|s| {
                            s.copy_selection_to_clipboard();
                        });
                    }
                }
                ClipboardShortcutBehavior::Cut => {
                    if !args.read_only && !args.is_secure {
                        controller.with_mut(|s| {
                            s.cut_selection_with_pipeline(*on_change, *input_transform);
                        });
                    }
                }
                ClipboardShortcutBehavior::Paste => {
                    if !args.read_only {
                        controller.with_mut(|s| {
                            s.paste_from_clipboard_with_pipeline(
                                None,
                                *on_change,
                                *input_transform,
                            );
                        });
                    }
                }
            }
            #[cfg(target_family = "wasm")]
            let _ = behavior;
            continue;
        }

        if let Some(motion) = deletion_motion_for_platform(
            input.key_modifiers,
            key_event.state,
            &logical_key,
            is_macos,
        ) {
            should_block_keyboard = true;
            if !args.read_only {
                controller.with_mut(|s| {
                    s.delete_motion_with_pipeline(motion, *on_change, *input_transform);
                });
            }
            continue;
        }

        if is_context_menu_shortcut(input.key_modifiers, &logical_key) {
            continue;
        }

        should_block_keyboard = true;
        if let Some(command) = editor_shortcut_for_key_event(
            input.key_modifiers,
            key_event.state,
            &logical_key,
            key_event.physical_key,
            is_macos,
        ) {
            match command {
                EditorShortcutCommand::SelectAll => {
                    controller.with_mut(|s| s.select_all());
                }
                EditorShortcutCommand::Copy => {
                    if !args.is_secure {
                        controller.with(|s| {
                            s.copy_selection_to_clipboard();
                        });
                    }
                }
                EditorShortcutCommand::Cut => {
                    if !args.read_only && !args.is_secure {
                        controller.with_mut(|s| {
                            s.cut_selection_with_pipeline(*on_change, *input_transform);
                        });
                    }
                }
                EditorShortcutCommand::Paste => {
                    if !args.read_only {
                        controller.with_mut(|s| {
                            s.paste_from_clipboard_with_pipeline(
                                None,
                                *on_change,
                                *input_transform,
                            );
                        });
                    }
                }
                EditorShortcutCommand::Undo => {
                    if !args.read_only {
                        controller.with_mut(|s| {
                            s.undo_with_pipeline(*on_change, *input_transform);
                        });
                    }
                }
                EditorShortcutCommand::Redo => {
                    if !args.read_only {
                        controller.with_mut(|s| {
                            s.redo_with_pipeline(*on_change, *input_transform);
                        });
                    }
                }
            }
            continue;
        }

        controller.with_mut(|s| {
            if let Some(actions) =
                s.map_key_event_to_action_for_platform(key_event, input.key_modifiers, is_macos)
            {
                all_actions.extend(actions);
            }
        });
    }
    if !all_actions.is_empty() {
        if args.read_only {
            all_actions.retain(|action| !is_editing_action(action));
        }
        for action in all_actions {
            handle_action(controller, action, *on_change, *input_transform);
        }
    }

    let computed_data = input.computed_data;
    if controller.with(|c| {
        (
            c.text_layout_version(),
            c.selection(),
            c.composition().map(|comp| comp.range.clone()),
        ) != before_edit
    }) {
        controller.with(|c| c.request_outer_caret_reveal());
    }
    maybe_request_outer_caret_reveal(args, controller, computed_data);

    if !args.read_only && controller.with(|s| s.focus_handler().is_focused()) {
        input
            .ime_session()
            .update(current_ime_request(args, controller, computed_data));
    }

    if should_block_keyboard {
        input.block_keyboard();
    }
}

fn handle_text_input_ime(
    input: &mut tessera_ui::ImeInput<'_>,
    args: &TextEditInput,
    controller: &State<TextEditorController>,
    on_change: &CallbackWith<String, String>,
    input_transform: &Option<CallbackWith<String, String>>,
) {
    if !args.enabled || !controller.with(|s| s.focus_handler().is_focused()) {
        return;
    }
    let computed_data = input.computed_data;
    if args.read_only {
        maybe_request_outer_caret_reveal(args, controller, computed_data);
        input.block_ime();
        return;
    }

    let had_events = !input.ime_events.is_empty();
    let before_edit = had_events.then(|| {
        controller.with(|c| {
            (
                c.text_layout_version(),
                c.selection(),
                c.composition().map(|comp| comp.range.clone()),
            )
        })
    });

    for event in input.ime_events.drain(..) {
        if !controller.with(|controller| controller.focus_handler().is_focused()) {
            break;
        }
        let direction = match event {
            winit::event::Ime::Action(winit::event::ImeAction::Next) => {
                Some(tessera_ui::FocusDirection::Next)
            }
            winit::event::Ime::Action(winit::event::ImeAction::Previous) => {
                Some(tessera_ui::FocusDirection::Previous)
            }
            _ => None,
        };
        if let Some(direction) = direction {
            controller.with_mut(|c| c.clear_composition());
            tessera_ui::focus::request_move_focus(direction);
            break;
        }
        let Some(plan) = controller.with(|c| c.plan_ime_event(args.single_line, &event)) else {
            continue;
        };
        match plan {
            PlannedImeEvent::Submit => {
                controller.with_mut(|c| c.clear_composition());
                if args.on_submit != Callback::noop() {
                    args.on_submit.call();
                }
            }
            PlannedImeEvent::Edit(plan) => {
                controller.with_mut(|c| {
                    c.apply_ime_edit_with_pipeline(&plan, *on_change, *input_transform);
                });
            }
        }
    }

    if let Some(before) = before_edit
        && controller.with(|c| {
            (
                c.text_layout_version(),
                c.selection(),
                c.composition().map(|comp| comp.range.clone()),
            ) != before
        })
    {
        controller.with(|c| c.request_outer_caret_reveal());
    }
    maybe_request_outer_caret_reveal(args, controller, computed_data);

    input
        .ime_session()
        .update(current_ime_request(args, controller, computed_data));
    input.block_ime();
}

fn maybe_request_outer_caret_reveal(
    args: &TextEditInput,
    controller: &State<TextEditorController>,
    computed_data: ComputedData,
) {
    let (focus, caret_rect) =
        controller.with(|c| (*c.focus_handler(), c.take_pending_outer_caret_reveal_rect()));
    if !focus.is_focused() {
        return;
    }
    let Some(caret_rect) = caret_rect else {
        return;
    };
    let origin = args.content_insets.origin();
    let origin_x = Px::saturating_from_f32(origin.x);
    let origin_y = Px::saturating_from_f32(origin.y);
    let margin = OUTER_CARET_REVEAL_MARGIN_DP.to_px();
    let raw_x = origin_x + caret_rect.x;
    let raw_w = caret_rect.width.max(Px(2));
    let clamped_left = raw_x.max(Px::ZERO).min(computed_data.width);
    let clamped_right = (raw_x + raw_w).max(clamped_left).min(computed_data.width);
    let reveal_rect = tessera_ui::PxRect::new(
        clamped_left,
        origin_y + caret_rect.y - margin,
        (clamped_right - clamped_left).max(Px(1)),
        (caret_rect.height + margin * 2).max(Px(1)),
    );
    focus.request_reveal_rect(reveal_rect);
}

fn current_ime_request(
    args: &TextEditInput,
    controller: &State<TextEditorController>,
    computed_data: ComputedData,
) -> ImeRequest {
    let (ime_rect, state) = controller.with(|c| {
        (
            c.current_ime_rect(),
            winit::event::ImeTextState {
                text: c.text(),
                selection: c.selection().start..c.selection().end,
                composition: c.composition().map(|composition| composition.range.clone()),
            },
        )
    });
    build_ime_request(args.content_insets.origin(), computed_data, ime_rect)
        .with_text_state(state)
        .with_options(winit::window::ImeOptions {
            purpose: if args.is_secure {
                winit::window::ImePurpose::Password
            } else {
                winit::window::ImePurpose::Normal
            },
            action: if args.single_line {
                winit::event::ImeAction::Submit
            } else {
                winit::event::ImeAction::Newline
            },
        })
        .with_keyboard_type(if args.is_secure {
            KeyboardType::Password
        } else {
            KeyboardType::Text
        })
        .with_auto_correct(!args.is_secure)
        .with_multiline(!args.single_line)
}

fn build_ime_request(
    text_origin: PxPosition,
    computed_data: ComputedData,
    ime_rect: Option<RectDef>,
) -> ImeRequest {
    ime_rect
        .map(|ime_rect| {
            ImeRequest::new(PxSize::new(ime_rect.width, ime_rect.height))
                .with_local_position(text_origin + PxPosition::new(ime_rect.x, ime_rect.y))
        })
        .unwrap_or_else(|| ImeRequest::new(computed_data.into()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SingleLineKeyBehavior {
    Submit,
    Propagate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClipboardShortcutBehavior {
    Copy,
    Cut,
    Paste,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditorShortcutCommand {
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Redo,
}

fn editor_shortcut_for_key_event(
    modifiers: winit::keyboard::ModifiersState,
    key_state: winit::event::ElementState,
    logical_key: &winit::keyboard::Key,
    physical_key: winit::keyboard::PhysicalKey,
    is_macos: bool,
) -> Option<EditorShortcutCommand> {
    if key_state != winit::event::ElementState::Pressed || modifiers.alt_key() {
        return None;
    }
    let primary = if is_macos {
        modifiers.super_key() && !modifiers.control_key()
    } else {
        modifiers.control_key() || modifiers.super_key()
    };
    if !primary {
        return None;
    }
    let key = shortcut_key_letter(logical_key, physical_key)?;
    let is_shift = modifiers.shift_key();
    match key {
        'a' if !is_shift => Some(EditorShortcutCommand::SelectAll),
        'c' if !is_shift => Some(EditorShortcutCommand::Copy),
        'x' if !is_shift => Some(EditorShortcutCommand::Cut),
        'v' if !is_shift => Some(EditorShortcutCommand::Paste),
        'z' if is_shift => Some(EditorShortcutCommand::Redo),
        'z' => Some(EditorShortcutCommand::Undo),
        'y' if !is_macos && !is_shift => Some(EditorShortcutCommand::Redo),
        _ => None,
    }
}

fn deletion_motion_for_platform(
    modifiers: winit::keyboard::ModifiersState,
    key_state: winit::event::ElementState,
    logical_key: &winit::keyboard::Key,
    is_macos: bool,
) -> Option<TextEditMotion> {
    if key_state != winit::event::ElementState::Pressed {
        return None;
    }
    if is_macos {
        if modifiers.super_key() {
            return match logical_key {
                winit::keyboard::Key::Named(winit::keyboard::NamedKey::Backspace) => {
                    Some(TextEditMotion::Home)
                }
                winit::keyboard::Key::Named(winit::keyboard::NamedKey::Delete) => {
                    Some(TextEditMotion::End)
                }
                _ => None,
            };
        }
        return deletion_motion_for_key(
            modifiers.alt_key() || modifiers.control_key(),
            key_state,
            logical_key,
        );
    }
    deletion_motion_for_key(
        modifiers.control_key() || modifiers.super_key(),
        key_state,
        logical_key,
    )
}

fn deletion_motion_for_key(
    is_ctrl: bool,
    key_state: winit::event::ElementState,
    logical_key: &winit::keyboard::Key,
) -> Option<TextEditMotion> {
    if !is_ctrl || key_state != winit::event::ElementState::Pressed {
        return None;
    }

    match logical_key {
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Backspace) => {
            Some(TextEditMotion::LeftWord)
        }
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Delete) => {
            Some(TextEditMotion::RightWord)
        }
        _ => None,
    }
}

fn clipboard_shortcut_for_key(
    is_ctrl: bool,
    is_shift: bool,
    key_state: winit::event::ElementState,
    logical_key: &winit::keyboard::Key,
) -> Option<ClipboardShortcutBehavior> {
    if key_state != winit::event::ElementState::Pressed {
        return None;
    }

    match logical_key {
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Insert) if is_ctrl => {
            Some(ClipboardShortcutBehavior::Copy)
        }
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Insert) if is_shift => {
            Some(ClipboardShortcutBehavior::Paste)
        }
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Delete) if is_shift => {
            Some(ClipboardShortcutBehavior::Cut)
        }
        _ => None,
    }
}

fn single_line_key_behavior(
    single_line: bool,
    key_state: winit::event::ElementState,
    logical_key: &winit::keyboard::Key,
) -> Option<SingleLineKeyBehavior> {
    if !single_line || key_state != winit::event::ElementState::Pressed {
        return None;
    }

    match logical_key {
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter) => {
            Some(SingleLineKeyBehavior::Submit)
        }
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Tab) => {
            Some(SingleLineKeyBehavior::Propagate)
        }
        _ => None,
    }
}

fn handle_action(
    state: &State<TextEditorController>,
    action: TextEditAction,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
) {
    state.with_mut(|c| c.apply_action_with_pipeline(action, on_change, input_transform));
}

struct TextInputSemanticsModifierNode {
    args: TextEditInput,
    controller: State<TextEditorController>,
}

impl SemanticsModifierNode for TextInputSemanticsModifierNode {
    fn apply(
        &self,
        accessibility: &mut AccessibilityNode,
        action_handler: &mut Option<AccessibilityActionHandler>,
    ) {
        apply_text_input_semantics(accessibility, action_handler, &self.args, &self.controller);
    }

    fn on_action_request(&self, request: &tessera_ui::accesskit::ActionRequest) -> bool {
        if !self.args.enabled {
            return false;
        }
        let focus = self.controller.with(|c| *c.focus_handler());
        match request.action {
            Action::Focus => {
                focus.request_focus();
                true
            }
            Action::Blur => {
                focus.clear_focus();
                true
            }
            Action::Click => {
                if focus.is_focused() && self.args.on_submit != Callback::noop() {
                    self.args.on_submit.call();
                } else {
                    focus.request_focus();
                }
                true
            }
            _ if !self.args.read_only => self.controller.with_mut(|c| {
                c.apply_accessibility_action_request(
                    request,
                    self.args.single_line,
                    self.args.on_change,
                    self.args.input_transform,
                )
            }),
            _ => false,
        }
    }
}

fn is_editing_action(action: &TextEditAction) -> bool {
    matches!(
        action,
        TextEditAction::Insert(_)
            | TextEditAction::Backspace
            | TextEditAction::Delete
            | TextEditAction::Enter
    )
}

fn apply_text_input_semantics(
    accessibility: &mut AccessibilityNode,
    action_handler: &mut Option<AccessibilityActionHandler>,
    args: &TextEditInput,
    state: &State<TextEditorController>,
) {
    let focus = state.with(|c| *c.focus_handler());
    let submit_action_enabled = should_expose_submit_accessibility_action(
        args.single_line,
        focus.is_focused(),
        args.on_submit != Callback::noop(),
    );
    accessibility.role = Some(if args.is_secure {
        Role::PasswordInput
    } else {
        text_input_accessibility_role(args.single_line)
    });
    accessibility.disabled = !args.enabled;
    accessibility.label = args.accessibility_label.clone();
    accessibility.description = args.accessibility_description.clone();

    let current_text = state.with(|c| c.text());
    accessibility.value = (!args.is_secure && !current_text.is_empty()).then_some(current_text);

    accessibility.is_editable_text = args.enabled && !args.read_only;
    accessibility.focusable = args.enabled;
    accessibility.actions.clear();
    if args.enabled && !args.read_only {
        accessibility
            .actions
            .extend([Action::SetValue, Action::ReplaceSelectedText]);
    }
    if args.enabled && submit_action_enabled {
        accessibility.actions.push(Action::Click);
    }

    *action_handler = None;
}

fn text_input_accessibility_role(single_line: bool) -> Role {
    if single_line {
        Role::TextInput
    } else {
        Role::MultilineTextInput
    }
}

fn should_expose_submit_accessibility_action(
    single_line: bool,
    focused: bool,
    has_submit_handler: bool,
) -> bool {
    single_line && focused && has_submit_handler
}

#[cfg(test)]
#[path = "text_edit_input_tests.rs"]
mod tests;
