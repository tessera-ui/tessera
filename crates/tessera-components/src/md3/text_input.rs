//! Editable text input with Material outlined styling.
//!
//! ## Usage
//!
//! Collect short-form input when the full text field decoration is not needed.
use std::time::Duration;

use glyphon::Action as GlyphonAction;
use tessera_foundation::{
    modifier::{InteractionState, InteractionVisualState, ModifierExt as _},
    scroll_physics::{
        ExponentialInertia, ScrollVelocity as PhysicsScrollVelocity, ScrollVelocityTracker,
    },
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, Callback, CallbackWith, Color,
    ComputedData, Constraint, CursorEventContent, Dp, GestureState, ImeInput, ImeInputModifierNode,
    ImeRequest, KeyboardInput, KeyboardInputModifierNode, LayoutResult, LocalToWindow,
    MOUSE_POINTER_ID, MeasurementError, Modifier, PointerChange, PointerEventPass, PointerId,
    PointerWait, PressKeyEventType, Px, PxPosition, PxSize, ScrollDeltaUnit, ScrollEventContent,
    ScrollEventSource, SemanticsModifierNode, State,
    accesskit::{Action, Role},
    clipboard::{ClipboardAction, ClipboardInput, ClipboardInputModifierNode},
    layout::{MeasureScope, Stack, layout},
    modifier::{CursorModifierExt as _, FocusModifierExt as _, ModifierCapabilityExt as _},
    remember,
    scroll::normalize_platform_scroll_delta,
    tessera,
    time::Instant,
    use_context, winit,
};

pub use tessera_platform::ClipboardImage;
pub use tessera_ui::{ImeAction, KeyboardCapitalization, KeyboardType};

use crate::{
    animation::Animatable,
    md3::{
        scrollable::scrollbar::editor_scrollbar,
        surface::{SurfaceStyle, surface},
        text_edit_core::{ClickType, PlannedImeEvent, text_edit_core},
        theme::{
            MaterialColorScheme, MaterialShapes, MaterialTheme, TextSelectionColors, TextStyle,
        },
    },
    nested_scroll::{NestedScrollConnection, ScrollDelta, ScrollVelocity},
    pos_misc::is_position_inside_bounds,
    shape_def::{RoundedCorner, Shape},
};

pub use crate::md3::text_edit_core::{
    DisplayTransform, PasteContent, RectDef, TextEditorController as TextInputController,
    TransformedText as DisplayTransformText,
};

/// Keyboard trigger policy for invoking a text input's submit callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SubmitTrigger {
    /// Submits on `Enter` in single-line inputs; inserts a newline in multiline
    /// inputs.
    #[default]
    SingleLineEnter,
    /// Submits on `Enter` without `Shift`; `Shift+Enter` inserts a newline in
    /// multiline inputs.
    Enter,
    /// Submits on `Ctrl+Enter` (`Cmd+Enter` on macOS); plain `Enter` inserts a
    /// newline in multiline inputs.
    ActionEnter,
    /// Disables keyboard submission.
    None,
}

/// Keyboard event passed to [`text_input`]'s `on_key_event` callback before
/// built-in editing behavior runs.
#[derive(Clone, Debug, PartialEq)]
pub struct TextInputKeyEvent {
    /// Raw keyboard event.
    pub event: tessera_ui::KeyboardEvent,
    /// Active keyboard modifiers when the event arrived.
    pub modifiers: winit::keyboard::ModifiersState,
    /// Whether an IME composition is currently active.
    pub has_composition: bool,
}

pub(crate) fn resolve_multiline_line_bounds(
    single_line: bool,
    min_lines: Option<usize>,
    max_lines: Option<usize>,
) -> (Option<usize>, Option<usize>) {
    if single_line {
        return (None, None);
    }
    let min = min_lines.map(|count| count.max(1));
    let max = max_lines.map(|count| count.max(min.unwrap_or(1)).max(1));
    (min, max)
}

pub(crate) const DISABLED_CONTENT_ALPHA: f32 = 0.38;

pub(crate) const DISABLED_OUTLINE_ALPHA: f32 = 0.12;

pub(crate) const DISABLED_FILL_ALPHA: f32 = 0.04;

struct TextInputKeyboardModifierNode {
    args: TextInputProps,
    controller: State<TextInputController>,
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
    args: TextInputProps,
    controller: State<TextInputController>,
}

struct TextInputClipboardModifierNode {
    args: TextInputProps,
    controller: State<TextInputController>,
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
                    if let Some(hook) = self.args.on_paste
                        && hook.call(PasteContent::Text(text.clone()))
                    {
                        return;
                    }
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

fn apply_text_input_input_modifiers(
    base: Modifier,
    args: TextInputProps,
    controller: State<TextInputController>,
    nested_scroll: Option<NestedScrollConnection>,
) -> Modifier {
    let modifier = if args.enabled {
        base.hover_cursor_icon(winit::window::CursorIcon::Text)
    } else {
        base
    };
    let modifier = modifier
        .on_focus_changed(move |focus: tessera_ui::FocusState| {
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
        });
    let modifier = if args.external_pointer_handler {
        modifier
    } else {
        modifier.pointer_input((controller, args.clone(), nested_scroll.clone()), {
            let args = args.clone();
            move |scope| async_text_input(scope, args.clone(), controller, nested_scroll.clone())
        })
    };
    modifier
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

#[derive(Clone, PartialEq)]
pub(crate) struct TextInputProps {
    /// Whether the editor is enabled for user input.
    pub enabled: bool,
    pub presentation_state: Option<InteractionVisualState>,
    /// Whether the editor is read-only.
    pub read_only: bool,
    /// Whether the field is displaying an error state.
    pub is_error: bool,
    pub(crate) is_secure: bool,
    pub(crate) external_pointer_handler: bool,
    /// Optional modifier chain applied to the editor container.
    pub modifier: Modifier,
    /// Called when the text content changes. The closure receives the new text
    /// content and returns the updated content.
    pub on_change: CallbackWith<String, String>,
    /// Called when the user submits a single-line field with the Enter key.
    pub on_submit: Callback,
    pub min_width: Option<Dp>,
    pub min_height: Option<Dp>,
    pub background_color: Option<Color>,
    pub border_width: Dp,
    pub border_color: Option<Color>,
    pub shape: Shape,
    pub padding: Dp,
    pub focus_border_color: Option<Color>,
    pub focus_border_width: Option<Dp>,
    pub focus_background_color: Option<Color>,
    pub selection_color: Option<Color>,
    /// Color of the text content. Defaults to the theme on-surface color.
    pub text_color: Option<Color>,
    /// Color of the text cursor. Defaults to the theme primary color.
    pub cursor_color: Option<Color>,
    /// Optional label announced by assistive technologies.
    pub accessibility_label: Option<String>,
    /// Optional description announced by assistive technologies.
    pub accessibility_description: Option<String>,
    /// Initial text content.
    pub initial_text: Option<String>,
    pub font_size: Dp,
    pub line_height: Option<Dp>,
    /// Optional typography override for editable text.
    pub style: Option<TextStyle>,
    /// Whether the editor behaves as a single-line field.
    ///
    /// Text does not wrap and scrolls horizontally.
    pub single_line: bool,
    /// Optional minimum visible line count in multiline mode.
    pub min_lines: Option<usize>,
    /// Optional maximum visible line count before scrolling in multiline mode.
    pub max_lines: Option<usize>,
    /// Optional maximum character count enforced on edits.
    pub max_length: Option<usize>,
    /// Whether `Tab` and `Shift+Tab` indent or unindent multiline text instead
    /// of traversing focus.
    pub accepts_tab: bool,
    /// Keyboard policy for invoking `on_submit`.
    pub submit_trigger: SubmitTrigger,
    /// Optional virtual keyboard layout requested from the platform IME.
    pub keyboard_type: Option<KeyboardType>,
    /// Optional primary action button displayed on the virtual keyboard.
    pub ime_action: Option<ImeAction>,
    /// Optional automatic capitalization policy requested from the virtual keyboard.
    pub capitalization: Option<KeyboardCapitalization>,
    /// Optional automatic spelling correction and suggestion policy.
    pub auto_correct: Option<bool>,
    /// Optional key interceptor invoked before built-in key handling; returning
    /// `true` consumes the key event.
    pub on_key_event: Option<CallbackWith<TextInputKeyEvent, bool>>,
    /// Optional paste interceptor receiving text or RGBA image clipboard
    /// content; returning `true` consumes the paste.
    pub on_paste: Option<CallbackWith<PasteContent, bool>>,
    pub show_scrollbar: bool,
    /// Optional transform applied to text changes before on_change.
    pub input_transform: Option<CallbackWith<String, String>>,
    /// Optional transform applied only for display.
    pub display_transform: Option<DisplayTransform>,
    /// Optional external controller for text, cursor, and selection state.
    ///
    /// When this is `None`, `text_input` creates and owns an internal
    /// controller.
    pub controller: Option<State<TextInputController>>,
}

impl Default for TextInputProps {
    fn default() -> Self {
        Self {
            enabled: true,
            presentation_state: None,
            read_only: false,
            is_error: false,
            is_secure: false,
            external_pointer_handler: false,
            modifier: Modifier::new(),
            on_change: CallbackWith::default_value(),
            on_submit: Callback::noop(),
            min_width: Some(Dp(280.0)),
            min_height: Some(Dp(56.0)),
            background_color: None,
            border_width: Dp(1.0),
            border_color: None,
            shape: MaterialShapes::default().extra_small,
            padding: Dp(16.0),
            focus_border_color: None,
            focus_border_width: Some(Dp(2.0)),
            focus_background_color: None,
            selection_color: None,
            text_color: None,
            cursor_color: None,
            accessibility_label: None,
            accessibility_description: None,
            initial_text: None,
            font_size: Dp(16.0),
            line_height: Some(Dp(24.0)),
            style: None,
            single_line: false,
            min_lines: None,
            max_lines: None,
            max_length: None,
            accepts_tab: false,
            submit_trigger: SubmitTrigger::SingleLineEnter,
            keyboard_type: None,
            ime_action: None,
            capitalization: None,
            auto_correct: None,
            on_key_event: None,
            on_paste: None,
            show_scrollbar: false,
            input_transform: None,
            display_transform: None,
            controller: None,
        }
    }
}

impl TextInputBuilder {
    /// Configure `display_transform` before this component executes.
    #[track_caller]
    pub fn display_transform(&self, value: DisplayTransform) -> Self {
        self.set_display_transform(Some(value))
    }

    /// Configure `display_transform` before this component executes.
    #[track_caller]
    pub fn display_transform_optional(&self, value: Option<DisplayTransform>) -> Self {
        self.set_display_transform(value)
    }

    /// Set a display-only transform with explicit offset mapping.
    #[track_caller]
    pub fn display_transform_mapped<F>(&self, transform: F) -> Self
    where
        F: Fn(&str) -> DisplayTransformText + 'static,
    {
        self.set_display_transform_deferred(move || {
            Some(CallbackWith::new(move |value: String| transform(&value)))
        })
    }
}

/// # text_input
///
/// Renders an editable text field with Material outlined styling and colors
/// resolved from the active theme.
///
/// ## Usage
///
/// Create an interactive text input for forms, note-taking, or other text
/// input scenarios.
///
/// ## Parameters
///
/// - `enabled` — whether the editor is enabled for user input.
/// - `read_only` — whether the editor is read-only.
/// - `is_error` — whether the field is displaying an error state.
/// - `modifier` — optional modifier chain applied to the editor container.
/// - `on_change` — returns the text to keep after an edit. Return the proposed
///   text unchanged to accept it. Without a callback, edits produce empty text.
/// - `on_submit` — called when the user submits a single-line field.
/// - `min_width` — optional minimum width.
/// - `min_height` — optional minimum height.
/// - `background_color` — optional background color.
/// - `border_width` — border width in Dp.
/// - `border_color` — optional border color.
/// - `shape` — container shape.
/// - `padding` — internal padding.
/// - `presentation_state` — optional visual interaction; live interaction takes
///   precedence.
/// - `focus_border_color` — optional focused border color.
/// - `focus_border_width` — optional focused border width.
/// - `focus_background_color` — optional focused background color.
/// - `selection_color` — optional selection highlight color.
/// - `text_color` — optional text color.
/// - `cursor_color` — optional cursor color.
/// - `accessibility_label` — optional accessibility label.
/// - `accessibility_description` — optional accessibility description.
/// - `initial_text` — optional initial text content.
/// - `font_size` — font size in Dp.
/// - `style` — typography override, including weight and letter spacing.
/// - `line_height` — optional line height in Dp.
/// - `single_line` — whether the editor behaves as a single-line field.
/// - `min_lines` — optional minimum visible line count for multiline editors.
/// - `max_lines` — optional maximum visible line count before scrolling for
///   multiline editors.
/// - `max_length` — optional maximum character count enforced on user edits.
/// - `accepts_tab` — whether `Tab` and `Shift+Tab` edit indentation in
///   multiline mode instead of moving keyboard focus.
/// - `submit_trigger` — keyboard policy for calling `on_submit`.
/// - `keyboard_type` — optional virtual keyboard layout requested from the IME.
/// - `ime_action` — optional primary action button displayed on the virtual
///   keyboard (`Next` and `Previous` automatically move focus).
/// - `capitalization` — optional virtual keyboard auto-capitalization mode.
/// - `auto_correct` — optional virtual keyboard spelling correction toggle.
/// - `on_key_event` — optional callback invoked before built-in key handling;
///   return `true` to consume the event.
/// - `on_paste` — optional callback invoked on paste with text or RGBA image
///   clipboard content; return `true` to consume the paste instead of inserting
///   plain text.
/// - `input_transform` — optional transform applied to text changes before
///   `on_change`.
/// - `display_transform` — optional display-only transform.
/// - `controller` — optional external controller for text, cursor, and
///   selection state.
/// - `show_scrollbar` — display a draggable overlay scrollbar when content
///   overflows: horizontal for single-line input, vertical otherwise.
///
/// ## Examples
/// ```rust
/// use tessera_components::md3::{text_input::text_input, theme::material_theme};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn note_title() {
///     material_theme().child(|| {
///         text_input().initial_text("Trip notes").on_change(|title| title);
///     });
/// }
/// ```
#[tessera]
pub fn text_input(
    enabled: Option<bool>,
    presentation_state: Option<InteractionVisualState>,
    read_only: Option<bool>,
    is_error: Option<bool>,
    modifier: Option<Modifier>,
    on_change: Option<CallbackWith<String, String>>,
    on_submit: Option<Callback>,
    min_width: Option<Dp>,
    min_height: Option<Dp>,
    background_color: Option<Color>,
    border_width: Option<Dp>,
    border_color: Option<Color>,
    shape: Option<Shape>,
    padding: Option<Dp>,
    focus_border_color: Option<Color>,
    focus_border_width: Option<Dp>,
    focus_background_color: Option<Color>,
    selection_color: Option<Color>,
    text_color: Option<Color>,
    cursor_color: Option<Color>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
    #[prop(into)] initial_text: Option<String>,
    font_size: Option<Dp>,
    line_height: Option<Dp>,
    style: Option<TextStyle>,
    single_line: Option<bool>,
    min_lines: Option<usize>,
    max_lines: Option<usize>,
    max_length: Option<usize>,
    accepts_tab: Option<bool>,
    submit_trigger: Option<SubmitTrigger>,
    keyboard_type: Option<KeyboardType>,
    ime_action: Option<ImeAction>,
    capitalization: Option<KeyboardCapitalization>,
    auto_correct: Option<bool>,
    on_key_event: Option<CallbackWith<TextInputKeyEvent, bool>>,
    on_paste: Option<CallbackWith<PasteContent, bool>>,
    show_scrollbar: Option<bool>,
    input_transform: Option<CallbackWith<String, String>>,
    #[prop(skip_setter)] display_transform: Option<DisplayTransform>,
    controller: Option<State<TextInputController>>,
) {
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let scheme = theme.color_scheme;
    let props_default = TextInputProps::default();
    let enabled = enabled.unwrap_or(true);
    let read_only = read_only.unwrap_or(false);
    let is_error = is_error.unwrap_or(false);
    let modifier = modifier.unwrap_or_default();
    let min_width = min_width.or(props_default.min_width);
    let min_height = min_height.or(props_default.min_height);
    let background_color = background_color.or(Some(Color::TRANSPARENT));
    let border_width = border_width.unwrap_or(props_default.border_width);
    let border_color = border_color.or(Some(scheme.outline));
    let shape = shape.unwrap_or(theme.shapes.extra_small);
    let padding = padding.unwrap_or(props_default.padding);
    let focus_border_color = focus_border_color.or(Some(scheme.primary));
    let focus_border_width = focus_border_width.or(props_default.focus_border_width);
    let focus_background_color = focus_background_color.or(Some(Color::TRANSPARENT));
    let selection_color =
        selection_color.or(Some(TextSelectionColors::from_scheme(&scheme).background));
    let text_color = text_color.or(Some(if enabled {
        scheme.on_surface
    } else {
        scheme.on_surface.with_alpha(DISABLED_CONTENT_ALPHA)
    }));
    let cursor_color = cursor_color.or(Some(if is_error {
        scheme.error
    } else {
        scheme.primary
    }));
    let style = style.unwrap_or(theme.typography.body_large);
    let font_size = font_size.unwrap_or(style.font_size);
    let line_height = line_height.or(style.line_height);
    let single_line = single_line.unwrap_or(false);
    let args = TextInputProps {
        enabled,
        presentation_state,
        read_only,
        is_error,
        is_secure: false,
        external_pointer_handler: false,
        modifier,
        on_change: on_change.unwrap_or_else(CallbackWith::default_value),
        on_submit: on_submit.unwrap_or_else(Callback::noop),
        min_width,
        min_height,
        background_color,
        border_width,
        border_color,
        shape,
        padding,
        focus_border_color,
        focus_border_width,
        focus_background_color,
        selection_color,
        text_color,
        cursor_color,
        accessibility_label,
        accessibility_description,
        initial_text,
        font_size,
        line_height,
        style: Some(TextStyle {
            font_size,
            line_height,
            ..style
        }),
        single_line,
        min_lines,
        max_lines,
        max_length,
        accepts_tab: accepts_tab.unwrap_or(false),
        submit_trigger: submit_trigger.unwrap_or_default(),
        keyboard_type,
        ime_action,
        capitalization,
        auto_correct,
        on_key_event,
        on_paste,
        show_scrollbar: show_scrollbar.unwrap_or(false),
        input_transform,
        display_transform,
        controller,
    };
    let controller = if let Some(controller) = args.controller {
        controller
    } else {
        remember(|| {
            let mut c = TextInputController::new(args.font_size, args.line_height);
            if let Some(text) = &args.initial_text {
                c.set_text(text);
            }
            c
        })
    };
    let mut editor_args = args.clone();
    let input_modifier = editor_args.modifier.clone();
    editor_args.modifier = Modifier::new();
    editor_args.controller = Some(controller);

    if !editor_args.enabled {
        controller.with(|c| *c.focus_handler()).clear_focus();
    }
    sync_text_input_controller(&controller, &editor_args);
    let nested_scroll = NestedScrollConnection::nearest();
    let focus = controller.with(|c| *c.focus_handler());
    let modifier = apply_text_input_input_modifiers(
        Modifier::new()
            .focus_requester(focus)
            .focusable()
            .focus_properties(
                tessera_ui::FocusProperties::new()
                    .can_focus(editor_args.enabled)
                    .can_request_focus(editor_args.enabled),
            ),
        editor_args.clone(),
        controller,
        nested_scroll,
    );

    let current = editor_args;
    let (min_lines, max_lines) =
        resolve_multiline_line_bounds(current.single_line, current.min_lines, current.max_lines);
    let line_height_px = controller.with(|c| c.line_height());
    let focused_visual = visual_focus(&current, controller);
    let chrome_px =
        (current.padding.to_px() + determine_border_width(&current, focused_visual).to_px()) * 2;
    let min_surface_height = min_lines.map(|count| chrome_px + line_height_px * (count as i32));
    let max_surface_height = max_lines.map(|count| chrome_px + line_height_px * (count as i32));
    let editor_args = remember(|| current.clone());
    if editor_args.with(|args| args != &current) {
        editor_args.set(current);
    }
    layout(StandaloneInputLayout {
        min_height: min_surface_height,
        max_height: max_surface_height,
    })
    .modifier(modifier.then(input_modifier))
    .child(move || {
        let args = editor_args.get();
        let text_input_surface = create_surface_args(&args, &controller, &scheme);
        surface()
            .style(text_input_surface.style)
            .shape(text_input_surface.shape)
            .block_input(text_input_surface.block_input)
            .modifier(text_input_surface.modifier)
            .child(move || {
                text_input_padded_content()
                    .props(editor_args)
                    .controller(controller);
            });
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct StandaloneInputLayout {
    min_height: Option<Px>,
    max_height: Option<Px>,
}

impl tessera_ui::LayoutPolicy for StandaloneInputLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let Some(child) = input.children().first().copied() else {
            return Ok(LayoutResult::default());
        };
        if self.min_height.is_none() && self.max_height.is_none() {
            return Stack.measure(input);
        }
        let parent = *input.parent_constraint().as_ref();
        let height_constraint = match parent.height.resolve_max() {
            Some(exact) if exact == parent.height.resolve_min() => AxisConstraint::exact(exact),
            _ => {
                let natural = Constraint::new(parent.width, AxisConstraint::NONE);
                let mut target = child.probe_intrinsic(input, &natural)?.height;
                if let Some(min_h) = self.min_height {
                    target = target.max(min_h);
                }
                if let Some(max_h) = self.max_height {
                    target = target.min(max_h);
                }
                AxisConstraint::exact(parent.height.clamp(target))
            }
        };
        let measured = child.measure(input, &Constraint::new(parent.width, height_constraint))?;
        let mut result = LayoutResult::new(measured.size());
        result.place_child(child, PxPosition::ZERO);
        Ok(result)
    }
}

#[tessera]
fn text_input_editor(props: TextInputProps) {
    let controller = props
        .controller
        .expect("text_input_editor requires controller to be set");
    let editor_args: TextInputProps = props.clone();

    if !editor_args.enabled {
        controller.with(|c| *c.focus_handler()).clear_focus();
    }
    sync_text_input_controller(&controller, &editor_args);
    let nested_scroll = if editor_args.external_pointer_handler {
        None
    } else {
        NestedScrollConnection::nearest()
    };
    let focus = controller.with(|c| *c.focus_handler());
    let modifier = apply_text_input_input_modifiers(
        editor_args.modifier.clone().then(
            Modifier::new()
                .focus_requester(focus)
                .focusable()
                .focus_properties(
                    tessera_ui::FocusProperties::new()
                        .can_focus(editor_args.enabled)
                        .can_request_focus(editor_args.enabled),
                ),
        ),
        editor_args.clone(),
        controller,
        nested_scroll,
    );

    let show_scrollbar = editor_args.show_scrollbar && editor_args.enabled;
    let current = editor_args;
    let editor_args = remember(|| current.clone());
    if editor_args.with(|args| args != &current) {
        editor_args.set(current);
    }
    layout(EditorViewportLayout { show_scrollbar })
        .modifier(modifier)
        .child(move || {
            text_input_padded_content()
                .props(editor_args)
                .controller(controller);
        });
}

#[derive(Clone, PartialEq)]
struct EditorViewportLayout {
    show_scrollbar: bool,
}

impl tessera_ui::LayoutPolicy for EditorViewportLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let bounds = input.parent_constraint();
        let child_bounds = if self.show_scrollbar {
            *bounds.as_ref()
        } else {
            bounds.without_min()
        };
        let bounds = *bounds.as_ref();
        let child = input.children()[0].measure(input, &child_bounds)?;
        // Keep the pointer and semantic viewport at its assigned size even
        // when the text only measures as wide as the caret.
        let mut result = LayoutResult::new(ComputedData {
            width: bounds.width.clamp(child.width),
            height: bounds.height.clamp(child.height),
        });
        result.place_child(child, PxPosition::ZERO);
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct EditorScrollbarLayout {
    horizontal: bool,
}

impl tessera_ui::LayoutPolicy for EditorScrollbarLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let editor = input.children()[0];
        let bar = input.children().get(1).copied();
        let bounds = *input.parent_constraint().as_ref();
        let measured = editor.measure(input, &bounds)?;
        let size = ComputedData {
            width: bounds.width.clamp(measured.width),
            height: bounds.height.clamp(measured.height),
        };
        let mut result = LayoutResult::new(size);
        result.place_child(editor, PxPosition::ZERO);
        if !input.is_intrinsic()
            && let Some(bar) = bar
        {
            let constraints = Constraint::new(
                AxisConstraint::new(Px::ZERO, Some(size.width)),
                AxisConstraint::new(Px::ZERO, Some(size.height)),
            );
            let track = bar.measure(input, &constraints)?;
            let position = if self.horizontal {
                PxPosition::new(Px::ZERO, size.height - track.height)
            } else {
                PxPosition::new(size.width - track.width, Px::ZERO)
            };
            result.place_child(bar, position);
        }
        Ok(result)
    }
}

#[tessera]
fn text_input_padded_content(
    props: Option<State<TextInputProps>>,
    controller: Option<State<TextInputController>>,
) {
    let props = props.expect("text_input_padded_content requires props to be set");
    let (padding, show_scrollbar, horizontal, enabled) = props.with(|args| {
        (
            args.padding,
            args.show_scrollbar,
            args.single_line,
            args.enabled,
        )
    });
    let controller = controller.expect("text_input_padded_content requires controller to be set");
    if show_scrollbar && enabled {
        layout(EditorScrollbarLayout { horizontal })
            .modifier(Modifier::new().padding_all(padding))
            .child(move || {
                editor_surface(props, controller, Modifier::new(), true);
                editor_scrollbar(controller, horizontal);
            });
    } else {
        editor_surface(
            props,
            controller,
            Modifier::new().padding_all(padding),
            false,
        );
    }
}

#[tessera]
fn editor_surface(
    props: State<TextInputProps>,
    controller: State<TextInputController>,
    modifier: Modifier,
    show_scrollbar: bool,
) {
    layout(Stack).modifier(modifier).child(move || {
        text_edit_core()
            .controller(controller)
            .show_scrollbar(show_scrollbar)
            .presentation_focused(visual_focus(&props.get(), controller));
    });
}

pub(crate) fn visual_focus(args: &TextInputProps, controller: State<TextInputController>) -> bool {
    let mut live = InteractionState::new();
    live.set_focused(controller.with(|c| c.focus_handler().is_focused()));
    live.with_presentation(args.presentation_state, args.enabled)
        .is_focused()
}

#[tessera]
pub(crate) fn text_input_core(args: TextInputProps, controller: State<TextInputController>) {
    let mut core_args = args;
    core_args.controller = Some(controller);
    text_input_editor(core_args);
}

fn sync_text_input_controller(controller: &State<TextInputController>, args: &TextInputProps) {
    if let Some(style) = args.style
        && controller.with(|c| c.text_style()) != style
    {
        controller.with_mut(|c| c.set_text_style(style));
    }

    if let Some(selection_color) = args.selection_color {
        let needs_update = controller.with(|c| c.selection_color() != selection_color);
        if needs_update {
            controller.with_mut(|c| c.set_selection_color(selection_color));
        }
    }
    if let Some(text_color) = args.text_color {
        let needs_update = controller.with(|c| c.text_color() != text_color);
        if needs_update {
            controller.with_mut(|c| c.set_text_color(text_color));
        }
    }
    if let Some(cursor_color) = args.cursor_color {
        let needs_update = controller.with(|c| c.cursor_color() != cursor_color);
        if needs_update {
            controller.with_mut(|c| c.set_cursor_color(cursor_color));
        }
    }
    let display_transform = args.display_transform;
    let needs_display_transform_update =
        controller.with(|c| c.display_transform() != display_transform);
    if needs_display_transform_update {
        controller.with_mut(|c| c.set_display_transform(display_transform));
    }
    let needs_single_line_update = controller.with(|c| c.single_line() != args.single_line);
    if needs_single_line_update {
        controller.with_mut(|c| c.set_single_line(args.single_line));
    }
    let needs_max_length_update = controller.with(|c| c.max_length() != args.max_length);
    if needs_max_length_update {
        controller.with_mut(|c| c.set_max_length(args.max_length));
    }
}

const EDITOR_SCROLL_INERTIA_DECAY: f32 = 5.0;
const EDITOR_SCROLL_INERTIA_MIN_VELOCITY_DP: f32 = 10.0;
const EDITOR_SCROLL_INERTIA_START_THRESHOLD_DP: f32 = 50.0;
const EDITOR_SCROLL_INERTIA_MAX_VELOCITY_DP: f32 = 6000.0;
const EDITOR_SCROLL_VELOCITY_SAMPLE_WINDOW: Duration = Duration::from_millis(90);
const EDITOR_SCROLL_VELOCITY_IDLE_CUTOFF: Duration = Duration::from_millis(65);
const EDITOR_MAX_OVERSCROLL_DP: Dp = Dp(16.0);
const EDITOR_OVERSCROLL_STIFFNESS: f32 = 28.0;
const EDITOR_OVERSCROLL_DAMPING: f32 = 0.9;
const EDITOR_TOUCH_SLOP_DP: Dp = Dp(8.0);
const OUTER_CARET_REVEAL_MARGIN_DP: Dp = Dp(16.0);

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
    active_inertia: Option<ExponentialInertia>,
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

    pub(crate) fn cancel_for_selection_drag(&mut self, controller: State<TextInputController>) {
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

    fn sync_controller_overscroll(&self, controller: State<TextInputController>) {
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
        controller: State<TextInputController>,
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

                if has_h_overflow || !(pre + child + post).is_zero() {
                    if let Some(tracker) = &mut self.velocity_tracker {
                        let win_vec = transform.map_vector(PxPosition::from_f32_xy(dx, 0.0));
                        tracker.push_delta(timestamp, win_vec.x, 0.0);
                    }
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
        controller: State<TextInputController>,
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
        controller: State<TextInputController>,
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
            self.active_inertia = Some(ExponentialInertia::new(
                0.0,
                0.0,
                PhysicsScrollVelocity::new(remaining_vel.x, remaining_vel.y),
                EDITOR_SCROLL_INERTIA_DECAY,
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
        controller: State<TextInputController>,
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
                        ScrollDelta::new(-consumed, 0.0)
                    } else {
                        ScrollDelta::ZERO
                    }
                } else if after_pre.y.abs() > f32::EPSILON
                    && controller.with_mut(|c| c.has_vertical_overflow())
                {
                    let consumed =
                        controller.with_mut(|c| c.scroll_vertical_consumed(-after_pre.y));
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
                    inertia.velocity_x = 0.0;
                }
                if !single_line && remaining.y.abs() > 0.05 {
                    boundary_velocity.y = inertia.velocity_y;
                    inertia.velocity_y = 0.0;
                }

                let scale = (tessera_ui::dp::scale_factor() as f32
                    / transform.scale().max(f32::EPSILON))
                .max(f32::EPSILON);
                let stop_speed = EDITOR_SCROLL_INERTIA_MIN_VELOCITY_DP * scale;
                let still_active = inertia.velocity_x.abs() >= stop_speed
                    || inertia.velocity_y.abs() >= stop_speed;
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

async fn async_text_input(
    mut scope: tessera_ui::PointerInputScope,
    args: TextInputProps,
    controller: State<TextInputController>,
    nested_scroll: Option<NestedScrollConnection>,
) {
    struct SelectionLease(State<TextInputController>);
    impl Drop for SelectionLease {
        fn drop(&mut self) {
            if self.0.is_alive() {
                self.0.with_mut(|controller| {
                    controller.stop_drag();
                    controller.set_overscroll_offset(0.0, 0.0);
                });
            }
        }
    }
    let _lease = SelectionLease(controller);
    let mut active: Option<(PointerId, PxPosition, ClickType, bool)> = None;
    let mut pending_touch_tap: Option<(PointerId, PxPosition, PxPosition)> = None;
    let mut scroll_driver = EditorTouchScrollDriver::new();
    let mut held: Option<(PxPosition, ComputedData)> = None;
    let mut last_frame: Option<Instant> = None;
    loop {
        let edge = held.filter(|&(cursor, size)| {
            active.is_some() && drag_overflows(cursor, &args, &controller, size)
        });
        let needs_frame = edge.is_some() || scroll_driver.needs_frame_clock();
        let event = if needs_frame {
            match scope
                .await_pointer_event_or_frame(PointerEventPass::Main)
                .await
            {
                PointerWait::Event(event) => event,
                PointerWait::Frame(now) => {
                    if let Some((cursor, size)) = edge {
                        let elapsed = last_frame
                            .map_or(Duration::ZERO, |last| now.saturating_duration_since(last));
                        last_frame = Some(now);
                        auto_scroll_drag_selection(cursor, &args, &controller, size, elapsed);
                        drag_selection_to(cursor, &args, &controller, size);
                    } else {
                        last_frame = None;
                    }
                    scroll_driver.on_frame(now, nested_scroll.as_ref(), controller);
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
        let cursor = event.cursor_position;
        let mut pressed = false;
        let inside = cursor.is_some_and(|position| {
            is_position_inside_bounds(
                ComputedData {
                    width: event.size.width,
                    height: event.size.height,
                },
                position,
            )
        });
        let touch_slop_px = EDITOR_TOUCH_SLOP_DP.to_pixels_f32();
        let mut pending_overscroll_samples: Vec<(PointerId, bool)> = Vec::new();
        for mut change in event.changes.iter().cloned() {
            let is_touch = change.pointer_id != MOUSE_POINTER_ID;
            match change.content {
                CursorEventContent::Pressed(PressKeyEventType::Left)
                    if args.enabled && inside && !change.is_consumed() =>
                {
                    let Some(cursor) = cursor else { continue };
                    let window = change
                        .position()
                        .unwrap_or_else(|| event.local_to_window.map_point(cursor));
                    if is_touch {
                        if !change.claim_tap_press() {
                            continue;
                        }
                        pending_touch_tap = Some((change.pointer_id, cursor, window));
                        scroll_driver.on_touch_press(
                            change.pointer_id,
                            change.timestamp,
                            event.local_to_window,
                        );
                    } else {
                        if !change.claim_tap_press() {
                            continue;
                        }
                        if !controller.with(|s| s.focus_handler().is_focused()) {
                            controller.with(|s| *s.focus_handler()).request_focus();
                        }
                        let position = click_selection_pointer_position(
                            cursor,
                            &args,
                            &controller,
                            ComputedData {
                                width: event.size.width,
                                height: event.size.height,
                            },
                        );
                        let kind = controller
                            .with_mut(|s| s.handle_click(position, window, change.timestamp));
                        if kind == ClickType::Single && event.key_modifiers.shift_key() {
                            controller.with_mut(|s| {
                                s.extend_selection_to_point(position);
                            });
                        } else {
                            controller.with_mut(|s| {
                                s.click_at_point(kind, position);
                            });
                        }
                        controller.with_mut(|s| s.start_drag(kind));
                        pressed = true;
                        active = Some((change.pointer_id, position, kind, true));
                        change.consume();
                    }
                }
                CursorEventContent::Moved(_) => {
                    if let Some((tap_id, _, start_win)) = pending_touch_tap
                        && tap_id == change.pointer_id
                    {
                        let move_win = change
                            .position()
                            .or(event.window_cursor_position)
                            .or_else(|| cursor.map(|pt| event.local_to_window.map_point(pt)));
                        if move_win.is_some_and(|pt| start_win.distance_to(pt) > touch_slop_px) {
                            pending_touch_tap = None;
                        }
                    }
                    if controller.with(|s| s.is_dragging()) {
                        let drag_cursor = cursor.or_else(|| {
                            change
                                .position()
                                .or(event.window_cursor_position)
                                .map(|point| event.local_to_window.inverse_point(point))
                        });
                        if let (Some(drag_cursor), Some((pointer, _, _, _))) = (drag_cursor, active)
                            && pointer == change.pointer_id
                        {
                            let size = ComputedData {
                                width: event.size.width,
                                height: event.size.height,
                            };
                            held = Some((drag_cursor, size));
                            drag_selection_to(drag_cursor, &args, &controller, size);
                            change.consume();
                        }
                    }
                }
                CursorEventContent::Released(_) => {
                    if let Some((tap_id, start_local, _)) = pending_touch_tap
                        && tap_id == change.pointer_id
                    {
                        pending_touch_tap = None;
                        if change.gesture_state == GestureState::TapCandidate {
                            if !controller.with(|s| s.focus_handler().is_focused()) {
                                controller.with(|s| *s.focus_handler()).request_focus();
                            }
                            let release_local = cursor.unwrap_or(start_local);
                            let position = click_selection_pointer_position(
                                release_local,
                                &args,
                                &controller,
                                ComputedData {
                                    width: event.size.width,
                                    height: event.size.height,
                                },
                            );
                            controller.with_mut(|s| {
                                s.click_at_point(ClickType::Single, position);
                            });
                            pressed = true;
                            change.consume();
                        }
                    }
                    if active.is_some_and(|(pointer, _, _, _)| pointer == change.pointer_id) {
                        controller.with_mut(|s| s.stop_drag());
                        active = None;
                        held = None;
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
                    if pending_touch_tap.is_some_and(|(tap_id, _, _)| tap_id == change.pointer_id) {
                        pending_touch_tap = None;
                    }
                    if active.is_some_and(|(pointer, _, _, _)| pointer == change.pointer_id) {
                        controller.with_mut(|s| s.stop_drag());
                        active = None;
                        held = None;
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
                    if active.is_some_and(|(pointer, _, _, _)| pointer == change.pointer_id) =>
                {
                    let mut consumed_scroll = scroll.clone();
                    consumed_scroll.delta_x = 0.0;
                    consumed_scroll.delta_y = 0.0;
                    event.set_scroll_remainder(change.pointer_id, consumed_scroll);
                    change.consume();
                }
                CursorEventContent::Scroll(ref scroll)
                    if scroll_driver.can_handle_scroll(
                        args.enabled,
                        inside,
                        change.pointer_id,
                        scroll.source,
                    ) =>
                {
                    if pending_touch_tap.is_some_and(|(tap_id, _, _)| tap_id == change.pointer_id) {
                        pending_touch_tap = None;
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
        let focused = controller.with(|s| s.focus_handler().is_focused());
        if focused && inside {
            event.block_cursor();
        }
        if args.enabled && !args.read_only && focused {
            let request = current_ime_request(
                &args,
                &controller,
                ComputedData {
                    width: event.size.width,
                    height: event.size.height,
                },
            );
            if pressed {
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

fn click_selection_pointer_position(
    cursor_pos: PxPosition,
    args: &TextInputProps,
    controller: &State<TextInputController>,
    size: ComputedData,
) -> PxPosition {
    drag_selection_pointer_position(cursor_pos, args, controller, size).position
}

fn text_content_origin(args: &TextInputProps) -> PxPosition {
    let padding_px: Px = args.padding.into();
    let border_width_px = Px(args.border_width.to_pixels_u32() as i32);
    text_content_origin_from_values(padding_px, border_width_px)
}

fn text_content_origin_from_values(padding_px: Px, border_width_px: Px) -> PxPosition {
    PxPosition::new(padding_px + border_width_px, padding_px + border_width_px)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DragSelectionPointerPosition {
    position: PxPosition,
    overflow_x: Px,
    overflow_y: Px,
}

fn drag_selection_pointer_position(
    cursor_pos: PxPosition,
    args: &TextInputProps,
    controller: &State<TextInputController>,
    size: ComputedData,
) -> DragSelectionPointerPosition {
    let horizontal_scroll =
        controller.with(|s| Px(s.scroll_controller().horizontal().round() as i32));
    let text_origin = text_content_origin(args);
    let viewport_size = text_viewport_size_from_origin(size, text_origin);
    drag_selection_pointer_position_with_scroll(
        cursor_pos,
        viewport_size,
        text_origin,
        horizontal_scroll,
    )
}

fn drag_selection_pointer_position_with_scroll(
    cursor_pos: PxPosition,
    viewport_size: ComputedData,
    text_origin: PxPosition,
    horizontal_scroll: Px,
) -> DragSelectionPointerPosition {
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
        position: PxPosition::from_f32_xy(
            clamped_x + horizontal_scroll.0 as f32,
            // Layout runs are already relative to the vertical scroll origin.
            clamped_y,
        ),
        overflow_x,
        overflow_y,
    }
}

fn text_viewport_size_from_origin(size: ComputedData, text_origin: PxPosition) -> ComputedData {
    let width = (size.width.0 as f32 - text_origin.x * 2.0).round() as i32;
    let height = (size.height.0 as f32 - text_origin.y * 2.0).round() as i32;
    ComputedData {
        width: Px(width).max(Px::ZERO),
        height: Px(height).max(Px::ZERO),
    }
}

fn drag_selection_to(
    cursor: PxPosition,
    args: &TextInputProps,
    controller: &State<TextInputController>,
    size: ComputedData,
) {
    let target = drag_selection_pointer_position(cursor, args, controller, size);
    if controller.with(|s| s.would_drag_change_selection(target.position)) {
        controller.with_mut(|s| {
            s.drag_to_point(target.position);
        });
    }
}

/// Whether the drag pointer lies past the edge along the field's scroll axis.
fn drag_overflows(
    cursor: PxPosition,
    args: &TextInputProps,
    controller: &State<TextInputController>,
    size: ComputedData,
) -> bool {
    let target = drag_selection_pointer_position(cursor, args, controller, size);
    if controller.with(|s| s.single_line()) {
        target.overflow_x != Px::ZERO
    } else {
        target.overflow_y != Px::ZERO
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

fn auto_scroll_drag_selection(
    cursor: PxPosition,
    args: &TextInputProps,
    controller: &State<TextInputController>,
    size: ComputedData,
    elapsed: std::time::Duration,
) {
    let target = drag_selection_pointer_position(cursor, args, controller, size);
    let seconds = elapsed.as_secs_f32().min(0.05);
    controller.with_mut(|s| {
        if s.single_line() {
            if target.overflow_x != Px::ZERO {
                s.scroll_horizontal_by(auto_scroll_speed(target.overflow_x) * seconds);
            }
        } else if target.overflow_y != Px::ZERO {
            s.scroll_vertical_by(auto_scroll_speed(target.overflow_y) * seconds);
        }
    });
}

fn handle_editor_escape(
    controller: &mut TextInputController,
    state: winit::event::ElementState,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
) -> bool {
    if state != winit::event::ElementState::Pressed
        || (controller.composition().is_none() && !controller.has_selection())
    {
        return false;
    }
    controller.apply_action_with_pipeline(GlyphonAction::Escape, on_change, input_transform);
    true
}

fn handle_text_input_keyboard(
    input: &mut tessera_ui::KeyboardInput<'_>,
    args: &TextInputProps,
    controller: &State<TextInputController>,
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
        let has_composition = controller.with(|c| c.composition().is_some());
        if let Some(interceptor) = args.on_key_event
            && interceptor.call(TextInputKeyEvent {
                event: key_event.clone(),
                modifiers: input.key_modifiers,
                has_composition,
            })
        {
            should_block_keyboard = true;
            continue;
        }
        if key_event.logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape) {
            should_block_keyboard |= controller.with_mut(|controller| {
                handle_editor_escape(controller, key_event.state, *on_change, *input_transform)
            });
            continue;
        }
        if let Some(behavior) = resolve_special_key_behavior(
            args.single_line,
            args.accepts_tab,
            args.submit_trigger,
            has_composition,
            input.key_modifiers,
            key_event.state,
            &key_event.logical_key,
            is_macos,
        ) {
            match behavior {
                SpecialKeyBehavior::Submit => {
                    if args.on_submit != Callback::noop() {
                        args.on_submit.call();
                        should_block_keyboard = true;
                    } else if args.single_line {
                        should_block_keyboard = true;
                    }
                    match args.ime_action {
                        Some(ImeAction::Next) => {
                            tessera_ui::focus::request_move_focus(tessera_ui::FocusDirection::Next);
                            should_block_keyboard = true;
                        }
                        Some(ImeAction::Previous) => {
                            tessera_ui::focus::request_move_focus(
                                tessera_ui::FocusDirection::Previous,
                            );
                            should_block_keyboard = true;
                        }
                        _ => {}
                    }
                }
                SpecialKeyBehavior::Propagate => {}
                SpecialKeyBehavior::ConsumeNoop => {
                    should_block_keyboard = true;
                }
                SpecialKeyBehavior::TabEdit { unindent } => {
                    should_block_keyboard = true;
                    if !args.read_only {
                        if unindent {
                            controller.with_mut(|s| {
                                s.unindent_lines_with_pipeline(*on_change, *input_transform);
                            });
                        } else {
                            handle_action(
                                controller,
                                GlyphonAction::Insert('\t'),
                                *on_change,
                                *input_transform,
                            );
                        }
                    }
                }
            }
            continue;
        }

        if let Some(behavior) =
            clipboard_shortcut_for_key(is_ctrl, is_shift, key_event.state, &key_event.logical_key)
        {
            should_block_keyboard = true;
            #[cfg(not(target_family = "wasm"))]
            match behavior {
                ClipboardShortcutBehavior::Copy => {
                    controller.with(|s| {
                        s.copy_selection_to_clipboard();
                    });
                }
                ClipboardShortcutBehavior::Cut => {
                    if !args.read_only {
                        controller.with_mut(|s| {
                            s.cut_selection_with_pipeline(*on_change, *input_transform);
                        });
                    }
                }
                ClipboardShortcutBehavior::Paste => {
                    if !args.read_only {
                        controller.with_mut(|s| {
                            s.paste_from_clipboard_with_pipeline(
                                args.on_paste,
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
            &key_event.logical_key,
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

        if is_context_menu_shortcut(input.key_modifiers, &key_event.logical_key) {
            continue;
        }

        should_block_keyboard = true;
        if let Some(command) = editor_shortcut_for_platform(
            input.key_modifiers,
            key_event.state,
            &key_event.logical_key,
            is_macos,
        ) {
            match command {
                EditorShortcutCommand::SelectAll => {
                    controller.with_mut(|s| s.select_all());
                }
                EditorShortcutCommand::Copy => {
                    controller.with(|s| {
                        s.copy_selection_to_clipboard();
                    });
                }
                EditorShortcutCommand::Cut => {
                    if !args.read_only {
                        controller.with_mut(|s| {
                            s.cut_selection_with_pipeline(*on_change, *input_transform);
                        });
                    }
                }
                EditorShortcutCommand::Paste => {
                    if !args.read_only {
                        controller.with_mut(|s| {
                            s.paste_from_clipboard_with_pipeline(
                                args.on_paste,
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
    args: &TextInputProps,
    controller: &State<TextInputController>,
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
        let submit_on_newline = should_submit_on_ime_newline_for_action(
            args.single_line,
            args.submit_trigger,
            args.ime_action.unwrap_or(ImeAction::Default),
        );
        let Some(plan) = controller.with(|c| c.plan_ime_event(submit_on_newline, &event)) else {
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
    args: &TextInputProps,
    controller: &State<TextInputController>,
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
    let origin = text_content_origin(args);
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResolvedEditorImeOptions {
    pub purpose: winit::window::ImePurpose,
    pub winit_action: winit::event::ImeAction,
    pub keyboard_type: KeyboardType,
    pub ime_action: ImeAction,
    pub capitalization: KeyboardCapitalization,
    pub auto_correct: bool,
    pub multiline: bool,
}

pub(crate) fn resolve_editor_ime_options(
    is_secure: bool,
    single_line: bool,
    submit_trigger: SubmitTrigger,
    keyboard_type: Option<KeyboardType>,
    ime_action: Option<ImeAction>,
    capitalization: Option<KeyboardCapitalization>,
    auto_correct: Option<bool>,
) -> ResolvedEditorImeOptions {
    let raw_keyboard_type = keyboard_type.unwrap_or(KeyboardType::Text);
    let effective_secure = is_secure
        || matches!(
            raw_keyboard_type,
            KeyboardType::Password | KeyboardType::NumberPassword
        );
    let effective_keyboard_type = if is_secure {
        match raw_keyboard_type {
            KeyboardType::Number | KeyboardType::NumberPassword => KeyboardType::NumberPassword,
            _ => KeyboardType::Password,
        }
    } else {
        raw_keyboard_type
    };
    let effective_ime_action = ime_action.unwrap_or(ImeAction::Default);
    let effective_capitalization = if effective_secure
        || !matches!(
            effective_keyboard_type,
            KeyboardType::Text | KeyboardType::Ascii
        ) {
        KeyboardCapitalization::None
    } else {
        capitalization.unwrap_or(KeyboardCapitalization::None)
    };
    let effective_auto_correct = !effective_secure
        && auto_correct.unwrap_or(matches!(effective_keyboard_type, KeyboardType::Text));
    let winit_action = match effective_ime_action {
        ImeAction::Default => {
            if should_submit_on_ime_newline_for_action(
                single_line,
                submit_trigger,
                effective_ime_action,
            ) {
                winit::event::ImeAction::Submit
            } else {
                winit::event::ImeAction::Newline
            }
        }
        ImeAction::None => winit::event::ImeAction::Newline,
        ImeAction::Done | ImeAction::Go | ImeAction::Search | ImeAction::Send => {
            winit::event::ImeAction::Submit
        }
        ImeAction::Next => winit::event::ImeAction::Next,
        ImeAction::Previous => winit::event::ImeAction::Previous,
    };
    ResolvedEditorImeOptions {
        purpose: if effective_secure {
            winit::window::ImePurpose::Password
        } else {
            winit::window::ImePurpose::Normal
        },
        winit_action,
        keyboard_type: effective_keyboard_type,
        ime_action: effective_ime_action,
        capitalization: effective_capitalization,
        auto_correct: effective_auto_correct,
        multiline: !single_line,
    }
}

pub(crate) fn apply_editor_ime_options(
    request: ImeRequest,
    resolved: ResolvedEditorImeOptions,
) -> ImeRequest {
    request
        .with_options(winit::window::ImeOptions {
            purpose: resolved.purpose,
            action: resolved.winit_action,
        })
        .with_keyboard_type(resolved.keyboard_type)
        .with_ime_action(resolved.ime_action)
        .with_capitalization(resolved.capitalization)
        .with_auto_correct(resolved.auto_correct)
        .with_multiline(resolved.multiline)
}

fn current_ime_request(
    args: &TextInputProps,
    controller: &State<TextInputController>,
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
    let resolved = resolve_editor_ime_options(
        args.is_secure,
        args.single_line,
        args.submit_trigger,
        args.keyboard_type,
        args.ime_action,
        args.capitalization,
        args.auto_correct,
    );
    apply_editor_ime_options(
        build_ime_request(text_content_origin(args), computed_data, ime_rect)
            .with_text_state(state),
        resolved,
    )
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

#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SingleLineKeyBehavior {
    Submit,
    Propagate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpecialKeyBehavior {
    Submit,
    Propagate,
    ConsumeNoop,
    TabEdit { unindent: bool },
}

fn is_context_menu_shortcut(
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

#[cfg(test)]
fn should_submit_on_ime_newline(single_line: bool, submit_trigger: SubmitTrigger) -> bool {
    should_submit_on_ime_newline_for_action(single_line, submit_trigger, ImeAction::Default)
}

fn should_submit_on_ime_newline_for_action(
    single_line: bool,
    submit_trigger: SubmitTrigger,
    ime_action: ImeAction,
) -> bool {
    match ime_action {
        ImeAction::Default => match submit_trigger {
            SubmitTrigger::SingleLineEnter => single_line,
            SubmitTrigger::Enter => true,
            SubmitTrigger::ActionEnter | SubmitTrigger::None => false,
        },
        ImeAction::None => false,
        ImeAction::Done | ImeAction::Go | ImeAction::Search | ImeAction::Send => true,
        ImeAction::Next | ImeAction::Previous => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn resolve_special_key_behavior(
    single_line: bool,
    accepts_tab: bool,
    submit_trigger: SubmitTrigger,
    has_composition: bool,
    modifiers: winit::keyboard::ModifiersState,
    key_state: winit::event::ElementState,
    logical_key: &winit::keyboard::Key,
    is_macos: bool,
) -> Option<SpecialKeyBehavior> {
    if key_state != winit::event::ElementState::Pressed {
        return None;
    }

    match logical_key {
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Tab) => {
            if modifiers.control_key() || modifiers.alt_key() || modifiers.super_key() {
                return None;
            }
            if !single_line && accepts_tab {
                Some(SpecialKeyBehavior::TabEdit {
                    unindent: modifiers.shift_key(),
                })
            } else {
                Some(SpecialKeyBehavior::Propagate)
            }
        }
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter) => {
            if has_composition {
                return Some(SpecialKeyBehavior::ConsumeNoop);
            }
            match submit_trigger {
                SubmitTrigger::SingleLineEnter => single_line.then_some(SpecialKeyBehavior::Submit),
                SubmitTrigger::Enter => {
                    if !modifiers.shift_key()
                        && !modifiers.control_key()
                        && !modifiers.alt_key()
                        && !modifiers.super_key()
                    {
                        Some(SpecialKeyBehavior::Submit)
                    } else if single_line {
                        Some(SpecialKeyBehavior::ConsumeNoop)
                    } else {
                        None
                    }
                }
                SubmitTrigger::ActionEnter => {
                    let action_mod = if is_macos {
                        modifiers.super_key()
                    } else {
                        modifiers.control_key() || modifiers.super_key()
                    };
                    if action_mod && !modifiers.alt_key() {
                        Some(SpecialKeyBehavior::Submit)
                    } else if single_line {
                        Some(SpecialKeyBehavior::ConsumeNoop)
                    } else {
                        None
                    }
                }
                SubmitTrigger::None => single_line.then_some(SpecialKeyBehavior::ConsumeNoop),
            }
        }
        _ => None,
    }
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

fn editor_shortcut_for_platform(
    modifiers: winit::keyboard::ModifiersState,
    key_state: winit::event::ElementState,
    logical_key: &winit::keyboard::Key,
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
    let winit::keyboard::Key::Character(s) = logical_key else {
        return None;
    };
    let is_shift = modifiers.shift_key();
    match s.to_lowercase().as_str() {
        "a" if !is_shift => Some(EditorShortcutCommand::SelectAll),
        "c" if !is_shift => Some(EditorShortcutCommand::Copy),
        "x" if !is_shift => Some(EditorShortcutCommand::Cut),
        "v" if !is_shift => Some(EditorShortcutCommand::Paste),
        "z" if is_shift => Some(EditorShortcutCommand::Redo),
        "z" => Some(EditorShortcutCommand::Undo),
        "y" if !is_macos && !is_shift => Some(EditorShortcutCommand::Redo),
        _ => None,
    }
}

fn deletion_motion_for_platform(
    modifiers: winit::keyboard::ModifiersState,
    key_state: winit::event::ElementState,
    logical_key: &winit::keyboard::Key,
    is_macos: bool,
) -> Option<glyphon::cosmic_text::Motion> {
    if key_state != winit::event::ElementState::Pressed {
        return None;
    }
    if is_macos {
        if modifiers.super_key() {
            return match logical_key {
                winit::keyboard::Key::Named(winit::keyboard::NamedKey::Backspace) => {
                    Some(glyphon::cosmic_text::Motion::Home)
                }
                winit::keyboard::Key::Named(winit::keyboard::NamedKey::Delete) => {
                    Some(glyphon::cosmic_text::Motion::End)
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
) -> Option<glyphon::cosmic_text::Motion> {
    if !is_ctrl || key_state != winit::event::ElementState::Pressed {
        return None;
    }

    match logical_key {
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Backspace) => {
            Some(glyphon::cosmic_text::Motion::LeftWord)
        }
        winit::keyboard::Key::Named(winit::keyboard::NamedKey::Delete) => {
            Some(glyphon::cosmic_text::Motion::RightWord)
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

#[cfg(test)]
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

pub(crate) fn handle_action(
    state: &State<TextInputController>,
    action: GlyphonAction,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
) {
    state.with_mut(|c| c.apply_action_with_pipeline(action, on_change, input_transform));
}

struct TextInputSemanticsModifierNode {
    args: TextInputProps,
    controller: State<TextInputController>,
}

impl SemanticsModifierNode for TextInputSemanticsModifierNode {
    fn apply(
        &self,
        accessibility: &mut AccessibilityNode,
        action_handler: &mut Option<AccessibilityActionHandler>,
    ) {
        apply_text_input_semantics(accessibility, action_handler, &self.args, &self.controller);
    }
}

fn is_editing_action(action: &GlyphonAction) -> bool {
    matches!(
        action,
        GlyphonAction::Insert(_)
            | GlyphonAction::Backspace
            | GlyphonAction::Delete
            | GlyphonAction::Enter
    )
}

pub(crate) struct TextInputSurfaceArgs {
    pub(crate) style: SurfaceStyle,
    pub(crate) shape: Shape,
    pub(crate) block_input: bool,
    pub(crate) modifier: Modifier,
}

pub(crate) fn create_surface_args(
    args: &TextInputProps,
    state: &State<TextInputController>,
    scheme: &MaterialColorScheme,
) -> TextInputSurfaceArgs {
    let focused = visual_focus(args, *state);
    let border_width = determine_border_width(args, focused);
    let is_outlined = border_width.to_pixels_f32() > 0.0;
    let style = if is_outlined {
        SurfaceStyle::FilledOutlined {
            fill_color: determine_background_color(args, focused, is_outlined, scheme),
            border_color: determine_border_color(args, focused, scheme),
            border_width,
        }
    } else {
        SurfaceStyle::Filled {
            color: determine_background_color(args, focused, is_outlined, scheme),
        }
    };

    let mut modifier = args.modifier.clone();
    if args.min_width.is_some() || args.min_height.is_some() {
        modifier = modifier.default_min_size(
            args.min_width.unwrap_or(Dp::ZERO),
            args.min_height.unwrap_or(Dp::ZERO),
        );
    }

    TextInputSurfaceArgs {
        style,
        shape: args.shape,
        block_input: !args.enabled,
        modifier,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FieldVisualState {
    focused: bool,
    enabled: bool,
    is_error: bool,
    outlined: bool,
}

fn default_fill_color(scheme: &MaterialColorScheme, state: FieldVisualState) -> Color {
    if !state.enabled && !state.outlined {
        return scheme.on_surface.with_alpha(DISABLED_FILL_ALPHA);
    }
    Color::TRANSPARENT
}

fn default_outline_color(scheme: &MaterialColorScheme, state: FieldVisualState) -> Color {
    if !state.enabled {
        return scheme.on_surface.with_alpha(DISABLED_OUTLINE_ALPHA);
    }
    if state.is_error {
        return scheme.error;
    }
    if state.focused {
        scheme.primary
    } else {
        scheme.outline
    }
}

fn determine_background_color(
    args: &TextInputProps,
    focused: bool,
    is_outlined: bool,
    scheme: &MaterialColorScheme,
) -> Color {
    let state = FieldVisualState {
        focused,
        enabled: args.enabled,
        is_error: args.is_error,
        outlined: is_outlined,
    };
    if !args.enabled {
        return default_fill_color(scheme, state);
    }
    let explicit = if focused {
        args.focus_background_color.or(args.background_color)
    } else {
        args.background_color
    };
    explicit.unwrap_or_else(|| default_fill_color(scheme, state))
}

fn determine_border_color(
    args: &TextInputProps,
    focused: bool,
    scheme: &MaterialColorScheme,
) -> Color {
    let state = FieldVisualState {
        focused,
        enabled: args.enabled,
        is_error: args.is_error,
        outlined: true,
    };
    if !args.enabled || args.is_error {
        return default_outline_color(scheme, state);
    }
    if focused {
        args.focus_border_color
            .or(args.border_color)
            .unwrap_or_else(|| default_outline_color(scheme, state))
    } else {
        args.border_color
            .unwrap_or_else(|| default_outline_color(scheme, state))
    }
}

fn resolve_border_width(
    border_width: Dp,
    focus_border_width: Option<Dp>,
    enabled: bool,
    focused: bool,
) -> Dp {
    if !enabled {
        return border_width;
    }
    if focused {
        focus_border_width.unwrap_or(border_width)
    } else {
        border_width
    }
}

fn determine_border_width(args: &TextInputProps, focused: bool) -> Dp {
    resolve_border_width(
        args.border_width,
        args.focus_border_width,
        args.enabled,
        focused,
    )
}

/// Presets for an already declared text input.
impl TextInputBuilder {
    /// Plain gray-bordered preset.
    pub fn simple(&self) -> Self {
        self.min_width(Dp(120.0))
            .background_color(Color::new(0.9, 0.9, 0.9, 1.0))
            .border_width(Dp(1.0))
            .border_color(Color::new(0.7, 0.7, 0.7, 1.0))
            .shape(Shape::RoundedRectangle {
                top_left: RoundedCorner::manual(Dp(0.0), 3.0),
                top_right: RoundedCorner::manual(Dp(0.0), 3.0),
                bottom_right: RoundedCorner::manual(Dp(0.0), 3.0),
                bottom_left: RoundedCorner::manual(Dp(0.0), 3.0),
            })
    }

    /// [`Self::simple`] preset with a blue focus border.
    pub fn outlined(&self) -> Self {
        self.simple()
            .border_width(Dp(1.0))
            .focus_border_color(Color::new(0.0, 0.5, 1.0, 1.0))
    }

    /// Creates a text input with no border (minimal style).
    ///
    /// Borderless text input with square corners.
    pub fn minimal(&self) -> Self {
        self.min_width(Dp(120.0))
            .background_color(Color::WHITE)
            .shape(Shape::RoundedRectangle {
                top_left: RoundedCorner::manual(Dp(0.0), 3.0),
                top_right: RoundedCorner::manual(Dp(0.0), 3.0),
                bottom_right: RoundedCorner::manual(Dp(0.0), 3.0),
                bottom_left: RoundedCorner::manual(Dp(0.0), 3.0),
            })
    }
}

fn apply_text_input_semantics(
    accessibility: &mut AccessibilityNode,
    action_handler: &mut Option<AccessibilityActionHandler>,
    args: &TextInputProps,
    state: &State<TextInputController>,
) {
    let focus = state.with(|c| *c.focus_handler());
    let submit_action_enabled = should_expose_submit_accessibility_action(
        args.single_line
            || matches!(
                args.submit_trigger,
                SubmitTrigger::Enter | SubmitTrigger::ActionEnter
            ),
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
    if args.enabled && submit_action_enabled {
        accessibility.actions.push(Action::Click);
    }

    if args.enabled {
        let on_submit = args.on_submit;
        *action_handler = Some(Box::new(move |action| match action {
            Action::Focus => focus.request_focus(),
            Action::Blur => focus.clear_focus(),
            Action::Click => {
                if focus.is_focused() && on_submit != Callback::noop() {
                    on_submit.call();
                } else {
                    focus.request_focus();
                }
            }
            _ => {}
        }));
    } else {
        *action_handler = None;
    }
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

#[cfg(all(test, not(target_family = "wasm")))]
#[path = "text_input/clipboard_tests.rs"]
mod clipboard_tests;

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use glyphon::{Action as GlyphonAction, Edit as _};
    use tessera_ui::{
        CallbackWith, Color, ComputedData, Dp, Px, PxPosition, PxSize, accesskit::Role,
        time::Instant, winit,
    };

    use crate::md3::text_edit_core::{
        ClickType, ImeComposition, PlannedImeEdit, PlannedImeEvent, RectDef, TextEditorController,
        TextSelection,
    };

    use super::{
        ClipboardShortcutBehavior, DISABLED_FILL_ALPHA, DISABLED_OUTLINE_ALPHA,
        DragSelectionPointerPosition, FieldVisualState, SingleLineKeyBehavior, build_ime_request,
        clipboard_shortcut_for_key, default_fill_color, default_outline_color,
        deletion_motion_for_key, drag_selection_pointer_position_with_scroll, handle_editor_escape,
        resolve_border_width, should_expose_submit_accessibility_action, single_line_key_behavior,
        text_content_origin_from_values, text_input_accessibility_role,
        text_viewport_size_from_origin,
    };

    #[test]
    fn escape_disposition_leaves_a_plain_caret_unhandled_without_mutating_text() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        let mut controller = TextEditorController::new(Dp(16.0), Some(Dp(24.0)));
        controller.set_text_and_selection("café", TextSelection::collapsed(5));
        assert!(!handle_editor_escape(
            &mut controller,
            winit::event::ElementState::Pressed,
            CallbackWith::identity(),
            None,
        ));
        assert_eq!(controller.text(), "café");
        assert_eq!(controller.selection(), TextSelection::collapsed(5));
        assert!(controller.composition().is_none());
    }

    #[test]
    fn escape_disposition_cancels_a_nonempty_selection_once_without_editing_text() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        let mut controller = TextEditorController::new(Dp(16.0), Some(Dp(24.0)));
        controller.set_text_and_selection("café", TextSelection { start: 0, end: 3 });
        assert_eq!(controller.selection(), TextSelection { start: 0, end: 3 });
        assert!(handle_editor_escape(
            &mut controller,
            winit::event::ElementState::Pressed,
            CallbackWith::identity(),
            None,
        ));
        assert_eq!(controller.text(), "café");
        assert_eq!(controller.selection(), TextSelection::collapsed(3));
        assert!(controller.composition().is_none());
        assert!(!handle_editor_escape(
            &mut controller,
            winit::event::ElementState::Pressed,
            CallbackWith::identity(),
            None,
        ));
    }

    #[test]
    fn escape_disposition_clears_active_composition_and_selection_before_becoming_unhandled() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        let mut controller = TextEditorController::new(Dp(16.0), Some(Dp(24.0)));
        controller.set_text_and_selection("preedit", TextSelection { start: 2, end: 5 });
        controller.set_composition(Some(ImeComposition {
            range: 0..7,
            selection: TextSelection { start: 2, end: 5 },
        }));
        assert!(handle_editor_escape(
            &mut controller,
            winit::event::ElementState::Pressed,
            CallbackWith::identity(),
            None,
        ));
        assert_eq!(controller.text(), "preedit");
        assert_eq!(controller.selection(), TextSelection::collapsed(5));
        assert!(controller.composition().is_none());
        assert!(!handle_editor_escape(
            &mut controller,
            winit::event::ElementState::Pressed,
            CallbackWith::identity(),
            None,
        ));
    }

    #[test]
    fn escape_release_does_not_cancel_an_owned_selection_or_composition() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        let mut controller = TextEditorController::new(Dp(16.0), Some(Dp(24.0)));
        let selection = TextSelection { start: 0, end: 3 };
        let composition = ImeComposition {
            range: 0..3,
            selection: selection.clone(),
        };
        controller.set_text_and_selection("abc", selection.clone());
        controller.set_composition(Some(composition.clone()));
        assert!(!handle_editor_escape(
            &mut controller,
            winit::event::ElementState::Released,
            CallbackWith::identity(),
            None,
        ));
        assert_eq!(controller.text(), "abc");
        assert_eq!(controller.selection(), selection);
        assert_eq!(controller.composition(), Some(&composition));
    }

    fn plan_ime_event_for_state(
        selection: TextSelection,
        composition: Option<ImeComposition>,
        single_line: bool,
        event: &winit::event::Ime,
    ) -> Option<PlannedImeEvent> {
        let text_len = selection.ordered_range().end.max(
            composition
                .as_ref()
                .map(|composition| composition.range.end)
                .unwrap_or(0),
        );
        let mut controller = TextEditorController::new(tessera_ui::Dp(14.0), None);
        controller.set_text_and_selection(&"x".repeat(text_len), selection);
        controller.set_composition(composition);
        controller.plan_ime_event(single_line, event)
    }

    fn pointer_position_for_offset(text: &str, offset: usize) -> PxPosition {
        let mut controller = TextEditorController::new(tessera_ui::Dp(14.0), None);
        controller.set_text_and_selection(text, TextSelection::collapsed(offset));
        let (x, y) = controller
            .editor()
            .cursor_position()
            .expect("cursor position should be available");
        PxPosition::new(Px(x), Px(y))
    }

    #[test]
    fn drag_selection_pointer_position_clamps_and_reports_overflow() {
        let text_origin = text_content_origin_from_values(Px(8), Px(1));
        let size = ComputedData {
            width: Px(120),
            height: Px(40),
        };

        let drag_target = drag_selection_pointer_position_with_scroll(
            PxPosition::new(Px(-4), Px(60)),
            text_viewport_size_from_origin(size, text_origin),
            text_origin,
            Px::ZERO,
        );

        assert_eq!(
            drag_target,
            DragSelectionPointerPosition {
                position: PxPosition::new(Px::ZERO, Px(22)),
                overflow_x: Px(-13),
                overflow_y: Px(29),
            }
        );
    }

    #[test]
    fn click_selection_pointer_position_clamps_inside_text_viewport() {
        let text_origin = text_content_origin_from_values(Px(8), Px(1));
        let size = ComputedData {
            width: Px(120),
            height: Px(40),
        };

        let click_position = drag_selection_pointer_position_with_scroll(
            PxPosition::new(Px(2), Px(4)),
            text_viewport_size_from_origin(size, text_origin),
            text_origin,
            Px::ZERO,
        )
        .position;

        assert_eq!(click_position, PxPosition::new(Px::ZERO, Px::ZERO));
    }

    #[test]
    fn text_viewport_size_removes_padding_and_border_from_surface() {
        let viewport = text_viewport_size_from_origin(
            ComputedData {
                width: Px(120),
                height: Px(40),
            },
            text_content_origin_from_values(Px(8), Px(1)),
        );

        assert_eq!(viewport.width, Px(102));
        assert_eq!(viewport.height, Px(22));
    }

    #[test]
    fn plan_ime_edit_preedit_reuses_existing_composition_range() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        let composition = ImeComposition {
            range: 2..5,
            selection: TextSelection::collapsed(5),
        };

        assert_eq!(
            plan_ime_event_for_state(
                TextSelection::collapsed(5),
                Some(composition),
                false,
                &winit::event::Ime::Preedit("xy".to_string(), Some((1, 1))),
            ),
            Some(PlannedImeEvent::Edit(PlannedImeEdit {
                replacement_range: 2..5,
                replacement_text: "xy".to_string(),
                selection: TextSelection::collapsed(3),
                composition_range: Some(2..4),
            }))
        );
    }

    #[test]
    fn plan_ime_edit_empty_preedit_clears_composition_range() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        let composition = ImeComposition {
            range: 2..5,
            selection: TextSelection::collapsed(5),
        };

        assert_eq!(
            plan_ime_event_for_state(
                TextSelection::collapsed(5),
                Some(composition),
                false,
                &winit::event::Ime::Preedit(String::new(), None),
            ),
            Some(PlannedImeEvent::Edit(PlannedImeEdit {
                replacement_range: 2..5,
                replacement_text: String::new(),
                selection: TextSelection::collapsed(2),
                composition_range: None,
            }))
        );
    }

    #[test]
    fn plan_ime_edit_preedit_without_cursor_offset_preserves_previous_composition_selection() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        let composition = ImeComposition {
            range: 2..5,
            selection: TextSelection { start: 3, end: 4 },
        };

        assert_eq!(
            plan_ime_event_for_state(
                TextSelection::collapsed(5),
                Some(composition),
                false,
                &winit::event::Ime::Preedit("xyzq".to_string(), None),
            ),
            Some(PlannedImeEvent::Edit(PlannedImeEdit {
                replacement_range: 2..5,
                replacement_text: "xyzq".to_string(),
                selection: TextSelection { start: 3, end: 4 },
                composition_range: Some(2..6),
            }))
        );
    }

    #[test]
    fn plan_ime_edit_commit_replaces_current_composition_range() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        let composition = ImeComposition {
            range: 3..6,
            selection: TextSelection::collapsed(6),
        };

        assert_eq!(
            plan_ime_event_for_state(
                TextSelection::collapsed(6),
                Some(composition),
                false,
                &winit::event::Ime::Commit("z".to_string()),
            ),
            Some(PlannedImeEvent::Edit(PlannedImeEdit {
                replacement_range: 3..6,
                replacement_text: "z".to_string(),
                selection: TextSelection::collapsed(4),
                composition_range: None,
            }))
        );
    }

    #[test]
    fn plan_ime_edit_commit_without_composition_replaces_current_selection_range() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        assert_eq!(
            plan_ime_event_for_state(
                TextSelection { start: 6, end: 3 },
                None,
                false,
                &winit::event::Ime::Commit("z".to_string()),
            ),
            Some(PlannedImeEvent::Edit(PlannedImeEdit {
                replacement_range: 3..6,
                replacement_text: "z".to_string(),
                selection: TextSelection::collapsed(4),
                composition_range: None,
            }))
        );
    }

    #[test]
    fn plan_ime_edit_preedit_tracks_full_composition_range_instead_of_caret_range() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        assert_eq!(
            plan_ime_event_for_state(
                TextSelection::collapsed(1),
                None,
                false,
                &winit::event::Ime::Preedit("abcd".to_string(), Some((2, 2))),
            ),
            Some(PlannedImeEvent::Edit(PlannedImeEdit {
                replacement_range: 1..1,
                replacement_text: "abcd".to_string(),
                selection: TextSelection::collapsed(3),
                composition_range: Some(1..5),
            }))
        );
    }

    #[test]
    fn text_input_pointer_sequence_single_click_drag_selects_backward_range() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        let text = "hello world";
        let mut controller = TextEditorController::new(tessera_ui::Dp(14.0), None);
        controller.set_text_and_selection(text, TextSelection::collapsed(6));
        let start_position = pointer_position_for_offset(text, 6);
        let drag_position = pointer_position_for_offset(text, 1);
        let click_time = Instant::now();

        let click_type = controller.handle_click(start_position, start_position, click_time);
        assert!(matches!(click_type, ClickType::Single));
        controller.apply_pointer_action(GlyphonAction::Click {
            x: start_position.x_px().0,
            y: start_position.y_px().0,
        });
        controller.start_drag(click_type);
        controller.apply_pointer_action(GlyphonAction::Drag {
            x: drag_position.x_px().0,
            y: drag_position.y_px().0,
        });

        assert_eq!(controller.selection(), TextSelection { start: 6, end: 1 });
        assert_eq!(controller.cursor_offset(), 1);
    }

    #[test]
    fn text_input_pointer_sequence_double_click_drag_selects_word_range() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        let text = "foo bar baz";
        let mut controller = TextEditorController::new(tessera_ui::Dp(14.0), None);
        controller.set_text_and_selection(text, TextSelection::collapsed(5));
        let first_position = pointer_position_for_offset(text, 5);
        let drag_position = pointer_position_for_offset(text, 9);
        let first_click_time = Instant::now();
        let second_click_time = first_click_time + Duration::from_millis(100);

        let first_click_type =
            controller.handle_click(first_position, first_position, first_click_time);
        assert!(matches!(first_click_type, ClickType::Single));
        controller.apply_pointer_action(GlyphonAction::Click {
            x: first_position.x_px().0,
            y: first_position.y_px().0,
        });

        let second_click_type =
            controller.handle_click(first_position, first_position, second_click_time);
        assert!(matches!(second_click_type, ClickType::Double));
        controller.apply_pointer_action(GlyphonAction::DoubleClick {
            x: first_position.x_px().0,
            y: first_position.y_px().0,
        });
        controller.start_drag(second_click_type);
        controller.apply_pointer_action(GlyphonAction::Drag {
            x: drag_position.x_px().0,
            y: drag_position.y_px().0,
        });

        assert_eq!(controller.selection(), TextSelection { start: 4, end: 11 });
        assert_eq!(controller.cursor_offset(), 11);
    }

    #[test]
    fn text_input_pointer_sequence_triple_click_drag_selects_line_range() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        let text = "111\n222\n333";
        let mut controller = TextEditorController::new(tessera_ui::Dp(14.0), None);
        controller.set_text_and_selection(text, TextSelection::collapsed(5));
        let line_position = pointer_position_for_offset(text, 5);
        let drag_position = pointer_position_for_offset(text, 9);
        let first_click_time = Instant::now();
        let second_click_time = first_click_time + Duration::from_millis(100);
        let third_click_time = second_click_time + Duration::from_millis(100);

        let first_click_type =
            controller.handle_click(line_position, line_position, first_click_time);
        assert!(matches!(first_click_type, ClickType::Single));
        controller.apply_pointer_action(GlyphonAction::Click {
            x: line_position.x_px().0,
            y: line_position.y_px().0,
        });

        let second_click_type =
            controller.handle_click(line_position, line_position, second_click_time);
        assert!(matches!(second_click_type, ClickType::Double));
        controller.apply_pointer_action(GlyphonAction::DoubleClick {
            x: line_position.x_px().0,
            y: line_position.y_px().0,
        });

        let third_click_type =
            controller.handle_click(line_position, line_position, third_click_time);
        assert!(matches!(third_click_type, ClickType::Triple));
        controller.apply_pointer_action(GlyphonAction::TripleClick {
            x: line_position.x_px().0,
            y: line_position.y_px().0,
        });
        controller.start_drag(third_click_type);
        controller.apply_pointer_action(GlyphonAction::Drag {
            x: drag_position.x_px().0,
            y: drag_position.y_px().0,
        });

        assert_eq!(controller.selection(), TextSelection { start: 4, end: 11 });
        assert_eq!(controller.cursor_offset(), 11);
    }

    #[test]
    fn single_line_enter_uses_submit_behavior() {
        assert_eq!(
            single_line_key_behavior(
                true,
                winit::event::ElementState::Pressed,
                &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
            ),
            Some(SingleLineKeyBehavior::Submit)
        );
    }

    #[test]
    fn single_line_tab_propagates_focus_navigation() {
        assert_eq!(
            single_line_key_behavior(
                true,
                winit::event::ElementState::Pressed,
                &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Tab),
            ),
            Some(SingleLineKeyBehavior::Propagate)
        );
    }

    #[test]
    fn multi_line_enter_keeps_default_editing_behavior() {
        assert_eq!(
            single_line_key_behavior(
                false,
                winit::event::ElementState::Pressed,
                &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
            ),
            None
        );
    }

    #[test]
    fn released_enter_does_not_trigger_single_line_submit_behavior() {
        assert_eq!(
            single_line_key_behavior(
                true,
                winit::event::ElementState::Released,
                &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter),
            ),
            None
        );
    }

    #[test]
    fn single_line_ime_commit_newline_uses_submit_behavior() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        assert_eq!(
            plan_ime_event_for_state(
                TextSelection::collapsed(0),
                None,
                true,
                &winit::event::Ime::Commit("\n".to_string()),
            ),
            Some(PlannedImeEvent::Submit)
        );
        assert_eq!(
            plan_ime_event_for_state(
                TextSelection::collapsed(0),
                None,
                true,
                &winit::event::Ime::Commit("\r\n".to_string()),
            ),
            Some(PlannedImeEvent::Submit)
        );
    }

    #[test]
    fn multi_line_ime_commit_newline_keeps_default_editing_behavior() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        assert_eq!(
            plan_ime_event_for_state(
                TextSelection::collapsed(0),
                None,
                false,
                &winit::event::Ime::Commit("\n".to_string()),
            ),
            Some(PlannedImeEvent::Edit(PlannedImeEdit {
                replacement_range: 0..0,
                replacement_text: "\n".to_string(),
                selection: TextSelection::collapsed(1),
                composition_range: None,
            }))
        );
    }

    #[test]
    fn single_line_ime_commit_text_does_not_trigger_submit_behavior() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        assert_eq!(
            plan_ime_event_for_state(
                TextSelection::collapsed(0),
                None,
                true,
                &winit::event::Ime::Commit("done".to_string()),
            ),
            Some(PlannedImeEvent::Edit(PlannedImeEdit {
                replacement_range: 0..0,
                replacement_text: "done".to_string(),
                selection: TextSelection::collapsed(4),
                composition_range: None,
            }))
        );
    }

    #[test]
    fn non_submit_single_line_commit_keeps_edit_plan_instead_of_submit_plan() {
        let runtime = tessera_ui::RuntimeSession::new();
        let _scope = runtime.enter();
        assert!(matches!(
            plan_ime_event_for_state(
                TextSelection::collapsed(0),
                Some(ImeComposition {
                    range: 1..4,
                    selection: TextSelection::collapsed(3),
                }),
                true,
                &winit::event::Ime::Commit("done".to_string()),
            ),
            Some(PlannedImeEvent::Edit(_))
        ));
    }

    #[test]
    fn ctrl_backspace_uses_left_word_deletion_motion() {
        assert_eq!(
            deletion_motion_for_key(
                true,
                winit::event::ElementState::Pressed,
                &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Backspace),
            ),
            Some(glyphon::cosmic_text::Motion::LeftWord)
        );
    }

    #[test]
    fn ctrl_delete_uses_right_word_deletion_motion() {
        assert_eq!(
            deletion_motion_for_key(
                true,
                winit::event::ElementState::Pressed,
                &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Delete),
            ),
            Some(glyphon::cosmic_text::Motion::RightWord)
        );
    }

    #[test]
    fn ctrl_insert_uses_copy_clipboard_shortcut_behavior() {
        assert_eq!(
            clipboard_shortcut_for_key(
                true,
                false,
                winit::event::ElementState::Pressed,
                &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Insert),
            ),
            Some(ClipboardShortcutBehavior::Copy)
        );
    }

    #[test]
    fn shift_insert_uses_paste_clipboard_shortcut_behavior() {
        assert_eq!(
            clipboard_shortcut_for_key(
                false,
                true,
                winit::event::ElementState::Pressed,
                &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Insert),
            ),
            Some(ClipboardShortcutBehavior::Paste)
        );
    }

    #[test]
    fn shift_delete_uses_cut_clipboard_shortcut_behavior() {
        assert_eq!(
            clipboard_shortcut_for_key(
                false,
                true,
                winit::event::ElementState::Pressed,
                &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Delete),
            ),
            Some(ClipboardShortcutBehavior::Cut)
        );
    }

    #[test]
    fn released_insert_does_not_trigger_clipboard_shortcut_behavior() {
        assert_eq!(
            clipboard_shortcut_for_key(
                true,
                false,
                winit::event::ElementState::Released,
                &winit::keyboard::Key::Named(winit::keyboard::NamedKey::Insert),
            ),
            None
        );
    }

    #[test]
    fn single_line_accessibility_uses_text_input_role() {
        assert_eq!(text_input_accessibility_role(true), Role::TextInput);
    }

    #[test]
    fn multi_line_accessibility_uses_multiline_role() {
        assert_eq!(
            text_input_accessibility_role(false),
            Role::MultilineTextInput
        );
    }

    #[test]
    fn submit_accessibility_action_requires_focused_single_line_handler() {
        assert!(should_expose_submit_accessibility_action(true, true, true,));
        assert!(!should_expose_submit_accessibility_action(
            false, true, true,
        ));
        assert!(!should_expose_submit_accessibility_action(
            true, false, true,
        ));
        assert!(!should_expose_submit_accessibility_action(
            true, true, false
        ));
    }

    #[test]
    fn build_ime_request_uses_active_ime_rect_when_available() {
        let ime_request = build_ime_request(
            PxPosition::new(Px(9), Px(11)),
            ComputedData {
                width: Px(120),
                height: Px(40),
            },
            Some(RectDef {
                x: Px(3),
                y: Px(5),
                width: Px(7),
                height: Px(13),
            }),
        );

        assert_eq!(ime_request.local_position, PxPosition::new(Px(12), Px(16)));
        assert_eq!(ime_request.size, PxSize::new(Px(7), Px(13)));
    }

    #[test]
    fn build_ime_request_falls_back_to_component_bounds_without_active_rect() {
        let ime_request = build_ime_request(
            PxPosition::new(Px(9), Px(11)),
            ComputedData {
                width: Px(120),
                height: Px(40),
            },
            None,
        );

        assert_eq!(ime_request.local_position, PxPosition::ZERO);
        assert_eq!(ime_request.size, PxSize::new(Px(120), Px(40)));
    }

    fn scheme() -> crate::md3::theme::MaterialColorScheme {
        crate::md3::theme::MaterialColorScheme::default()
    }

    fn resting_state() -> FieldVisualState {
        FieldVisualState {
            focused: false,
            enabled: true,
            is_error: false,
            outlined: true,
        }
    }

    #[test]
    fn outline_color_follows_the_material_states() {
        let scheme = scheme();
        let resting = resting_state();

        assert_eq!(default_outline_color(&scheme, resting), scheme.outline);
        assert_eq!(
            default_outline_color(
                &scheme,
                FieldVisualState {
                    focused: true,
                    ..resting
                }
            ),
            scheme.primary
        );
        assert_eq!(
            default_outline_color(
                &scheme,
                FieldVisualState {
                    is_error: true,
                    ..resting
                }
            ),
            scheme.error
        );
        assert_eq!(
            default_outline_color(
                &scheme,
                FieldVisualState {
                    enabled: false,
                    focused: true,
                    ..resting
                }
            ),
            scheme.on_surface.with_alpha(DISABLED_OUTLINE_ALPHA)
        );
    }

    #[test]
    fn disabled_fill_depends_on_the_variant() {
        let scheme = scheme();
        let disabled = FieldVisualState {
            enabled: false,
            ..resting_state()
        };

        assert_eq!(
            default_fill_color(
                &scheme,
                FieldVisualState {
                    outlined: false,
                    ..disabled
                }
            ),
            scheme.on_surface.with_alpha(DISABLED_FILL_ALPHA)
        );
        assert_eq!(default_fill_color(&scheme, disabled), Color::TRANSPARENT);
        assert_eq!(
            default_fill_color(&scheme, resting_state()),
            Color::TRANSPARENT
        );
    }

    #[test]
    fn disabled_field_keeps_the_resting_outline_width() {
        assert_eq!(
            resolve_border_width(Dp(1.0), Some(Dp(2.0)), true, true),
            Dp(2.0)
        );
        assert_eq!(
            resolve_border_width(Dp(1.0), Some(Dp(2.0)), false, true),
            Dp(1.0)
        );
    }

    mod weighted_layout {
        use tessera_foundation::modifier::ModifierExt as _;
        use tessera_ui::{Modifier, tessera, testing::UiTest};

        use crate::{
            md3::{text::text, text_input::text_input, theme::material_theme},
            row::row,
        };

        #[tessera]
        fn fixture() {
            material_theme().child(|| {
                row()
                    .modifier(Modifier::new().fill_max_width())
                    .children(|| {
                        text_input()
                            .single_line(true)
                            .accessibility_label("Search field")
                            .modifier(Modifier::new().weight(1.0));
                        crate::md3::button::button()
                            .accessibility_label("Search")
                            .on_click(|| {})
                            .child(|| text("Search"));
                    });
            });
        }

        #[test]
        fn row_weight_on_text_input_leaves_width_for_following_button() {
            let mut session = UiTest::new().viewport(400, 120).content(fixture);
            session.frames(2);
            let nodes = session.accessibility_snapshot().unwrap().nodes;
            let bounds = |label| {
                nodes
                    .iter()
                    .find(|(_, node)| node.label() == Some(label))
                    .and_then(|(_, node)| node.bounds())
                    .unwrap_or_else(|| panic!("missing bounds for {label}"))
            };
            let input = bounds("Search field");
            let button = bounds("Search");
            assert!(
                input.x1 > input.x0,
                "weighted input must remain visible: {input:?}"
            );
            assert!(
                button.x1 > button.x0,
                "following button must remain visible: {button:?}"
            );
            assert!(
                input.x1 <= button.x0,
                "row children must not overlap: {input:?} {button:?}"
            );
        }
    }

    mod scroll_propagation {
        use crate::md3::modifier::ModifierExt as _;

        use tessera_foundation::modifier::ModifierExt as _;
        use tessera_ui::{
            AxisConstraint, Dp, Modifier, Px, PxPosition, State, layout::layout, remember, tessera,
            testing::UiTest,
        };

        use crate::{
            column::column,
            md3::{
                scrollable::ScrollableController,
                text_field::{TextFieldLineLimit, text_field},
                text_input::{TextInputController, text_input},
                theme::{MaterialTheme, material_theme},
            },
            spacer::spacer,
        };

        #[derive(Clone, Copy)]
        enum ProbeKind {
            Plain,
            Input,
            Field,
        }

        #[tessera]
        fn scroll_probe_with_input(
            output: tessera_ui::testing::TestProbe<Option<State<ScrollableController>>>,
        ) {
            let controller = remember(ScrollableController::new);
            output.set(Some(controller));
            material_theme()
                .theme(|| MaterialTheme::default())
                .child(move || {
                    layout(tessera_ui::layout::Stack)
                        .modifier(
                            Modifier::new()
                                .width(Dp(200.0))
                                .height(Dp(100.0))
                                .vertical_scroll(controller),
                        )
                        .child(move || {
                            column().children(move || {
                                text_input();
                                spacer().modifier(Modifier::new().height(Dp(400.0)));
                            });
                        });
                });
        }

        #[tessera]
        fn scroll_probe_plain(
            output: tessera_ui::testing::TestProbe<Option<State<ScrollableController>>>,
        ) {
            let controller = remember(ScrollableController::new);
            output.set(Some(controller));
            material_theme()
                .theme(|| MaterialTheme::default())
                .child(move || {
                    layout(tessera_ui::layout::Stack)
                        .modifier(
                            Modifier::new()
                                .width(Dp(200.0))
                                .height(Dp(100.0))
                                .vertical_scroll(controller),
                        )
                        .child(move || {
                            column().children(move || {
                                spacer().modifier(Modifier::new().height(Dp(56.0)));
                                spacer().modifier(Modifier::new().height(Dp(400.0)));
                            });
                        });
                });
        }

        fn scrolled_after_wheel(kind: ProbeKind, focus_first: bool) -> f32 {
            let output = tessera_ui::testing::TestProbe::default();
            let probe = output.clone();
            let mut session = UiTest::new()
                .content(move || match kind {
                    ProbeKind::Plain => {
                        scroll_probe_plain(probe.clone());
                    }
                    ProbeKind::Input => {
                        scroll_probe_with_input(probe.clone());
                    }
                    ProbeKind::Field => {
                        scroll_probe_with_field(probe.clone());
                    }
                })
                .viewport(200, 100);
            session.frame();
            let controller = output.get().expect("scrollable controller");
            let position = PxPosition::new(Px::new(100), Px::new(20));
            if focus_first {
                session.click_at(position);
            }
            session.pointer_scroll(tessera_ui::MOUSE_POINTER_ID, position, 0.0, -40.0);
            session.frames(1);
            session.frames(36);

            controller.with(|c| c.child_position().y)
        }

        #[test]
        fn parent_scrollable_scrolls_without_text_input() {
            let offset = scrolled_after_wheel(ProbeKind::Plain, false);
            assert!(
                offset != 0.0,
                "plain content should scroll, got y={offset:?}"
            );
        }

        #[test]
        fn wheel_over_unfocused_input_reaches_parent_scrollable() {
            let offset = scrolled_after_wheel(ProbeKind::Input, false);
            assert!(
                offset != 0.0,
                "wheel over an unfocused text input should scroll the parent, got y={offset:?}"
            );
        }

        #[test]
        fn wheel_over_focused_input_reaches_parent_scrollable() {
            let offset = scrolled_after_wheel(ProbeKind::Input, true);
            assert!(
                offset != 0.0,
                "wheel over a focused text input should scroll the parent, got y={offset:?}"
            );
        }

        #[tessera]
        fn scroll_probe_with_field(
            output: tessera_ui::testing::TestProbe<Option<State<ScrollableController>>>,
        ) {
            let controller = remember(ScrollableController::new);
            output.set(Some(controller));
            material_theme()
                .theme(|| MaterialTheme::default())
                .child(move || {
                    layout(tessera_ui::layout::Stack)
                        .modifier(
                            Modifier::new()
                                .width(Dp(200.0))
                                .height(Dp(100.0))
                                .vertical_scroll(controller),
                        )
                        .child(move || {
                            column().children(move || {
                                text_field();
                                spacer().modifier(Modifier::new().height(Dp(400.0)));
                            });
                        });
                });
        }

        #[test]
        fn wheel_over_text_field_reaches_parent_scrollable() {
            let offset = scrolled_after_wheel(ProbeKind::Field, false);
            assert!(
                offset != 0.0,
                "wheel over a text field should scroll the parent, got y={offset:?}"
            );
        }

        #[tessera]
        fn scrolling_editor(
            output: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
            single_line: bool,
        ) {
            let controller = remember(|| {
                let mut editor = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
                editor.set_text(if single_line {
                    "A single long line that extends horizontally beyond the visible area."
                } else {
                    "One\nTwo\nThree\nFour\nFive\nSix\nSeven\nEight"
                });
                editor
            });
            output.set(Some(controller));
            material_theme().child(move || {
                crate::boxed::boxed().children(move || {
                    if single_line {
                        text_input()
                            .controller(controller)
                            .modifier(Modifier::new().width(Dp(160.0)))
                            .single_line(true)
                            .show_scrollbar(true);
                    } else {
                        text_field()
                            .controller(controller)
                            .modifier(Modifier::new().width(Dp(160.0)).constrain(
                                None,
                                Some(AxisConstraint::new(Dp(56.0).into(), Some(Dp(80.0).into()))),
                            ))
                            .line_limit(TextFieldLineLimit::MultiLine)
                            .show_scrollbar(true);
                    }
                })
            });
        }

        #[test]
        fn editor_with_scrollbar_does_not_rebuild_after_layout_settles() {
            use tessera_ui::testing::WorkPhase;

            for (single_line, label) in [
                (true, "Horizontal scrollbar"),
                (false, "Vertical scrollbar"),
            ] {
                let output = tessera_ui::testing::TestProbe::default();
                let mut session = UiTest::new()
                    .viewport(220, 200)
                    .content(move || scrolling_editor(output.clone(), single_line));
                session.frames(3);
                assert_eq!(
                    session.accessibility_node(label).1.numeric_value(),
                    Some(0.0)
                );
                assert_eq!(
                    session.work().count("text_input_editor", WorkPhase::Build),
                    0
                );
            }
        }

        #[test]
        fn editor_scrollbars_follow_wheel_and_drag_without_editing_selection() {
            use tessera_ui::{MOUSE_POINTER_ID, PressKeyEventType, accesskit::Role};

            for (single_line, label) in [
                (true, "Horizontal scrollbar"),
                (false, "Vertical scrollbar"),
            ] {
                let output = tessera_ui::testing::TestProbe::default();
                let probe = output.clone();
                let mut session = UiTest::new()
                    .viewport(220, 200)
                    .content(move || scrolling_editor(probe.clone(), single_line));
                session.frames(3);
                let controller = output.get().unwrap();
                let selection = controller.with(|c| c.selection());
                let (_, node) = session.accessibility_node(label);
                assert_eq!(node.numeric_value(), Some(0.0));
                let center = PxPosition::new(Px(40), Px(24));
                session.pointer_scroll(MOUSE_POINTER_ID, center, 0.0, -30.0);
                session.frames(2);
                let (_, node) = session.accessibility_node(label);
                assert!(node.numeric_value().unwrap() > 0.0);

                // Return to the track start, then drag from the leading edge
                // of the thumb all the way to the track end.
                let bounds = node.bounds().unwrap();
                if !single_line {
                    assert_eq!(
                        bounds.y1 - bounds.y0,
                        48.0,
                        "the text viewport fills the capped field between its padding"
                    );
                }
                let (start, end) = if single_line {
                    (
                        PxPosition::from_f32_xy(
                            bounds.x0 as f32 + 1.0,
                            ((bounds.y0 + bounds.y1) / 2.0) as f32,
                        ),
                        PxPosition::from_f32_xy(
                            bounds.x1 as f32 - 1.0,
                            ((bounds.y0 + bounds.y1) / 2.0) as f32,
                        ),
                    )
                } else {
                    (
                        PxPosition::from_f32_xy(
                            ((bounds.x0 + bounds.x1) / 2.0) as f32,
                            bounds.y0 as f32 + 1.0,
                        ),
                        PxPosition::from_f32_xy(
                            ((bounds.x0 + bounds.x1) / 2.0) as f32,
                            bounds.y1 as f32 - 1.0,
                        ),
                    )
                };
                session.pointer_scroll(MOUSE_POINTER_ID, center, 0.0, 1000.0);
                session.frames(2);
                assert_eq!(session.accessibility_node(label).1.bounds(), Some(bounds));
                session.pointer_move(MOUSE_POINTER_ID, start);
                session.frame();
                session.pointer_press(MOUSE_POINTER_ID, start, PressKeyEventType::Left);
                session.frame();
                session.pointer_move(MOUSE_POINTER_ID, end);
                session.frames(2);
                session.pointer_release(MOUSE_POINTER_ID, end, PressKeyEventType::Left);
                session.frames(2);
                assert_eq!(
                    session.accessibility_node(label).1.numeric_value(),
                    Some(1.0),
                    "{label} bounds={bounds:?} start={start:?} end={end:?}"
                );
                assert_eq!(controller.with(|c| c.selection()), selection);

                if !single_line {
                    session.pointer_scroll(MOUSE_POINTER_ID, center, 0.0, 1000.0);
                    session.frames(2);
                    session.pointer_scroll(MOUSE_POINTER_ID, center, 0.0, -30.0);
                    session.frames(2);
                    session.click_at(PxPosition::new(Px(19), Px(33)));
                    assert!(
                        (4..=7).contains(&controller.with(|c| c.cursor_offset())),
                        "the click should hit the visible bottom of 'Two'"
                    );
                }

                controller.with_mut(|c| c.set_text("Short"));
                session.frames(3);
                if !single_line {
                    session.node("text_field").height(56);
                }
                assert!(
                    !session
                        .accessibility_snapshot()
                        .unwrap()
                        .nodes
                        .iter()
                        .any(|(_, node)| node.role() == Role::ScrollBar)
                );
            }
        }

        #[tessera]
        fn overlay_viewport_comparison(show_scrollbar: bool) {
            material_theme().child(move || {
                column().children(move || {
                    text_input()
                        .initial_text("Short")
                        .single_line(true)
                        .show_scrollbar(show_scrollbar)
                        .accessibility_label("Single-line input")
                        .modifier(Modifier::new().width(Dp(180.0)));
                    text_field()
                        .initial_text("Short")
                        .line_limit(TextFieldLineLimit::MultiLine)
                        .show_scrollbar(show_scrollbar)
                        .accessibility_label("Multiline field")
                        .modifier(Modifier::new().width(Dp(180.0)));
                });
            });
        }

        #[test]
        fn overlay_scrollbar_preserves_full_editor_viewport_without_reserved_gutter() {
            let measure_bounds = |show_scrollbar: bool| {
                let mut session = UiTest::new()
                    .viewport(240, 220)
                    .content(move || overlay_viewport_comparison(show_scrollbar));
                session.frames(3);
                let single = session
                    .accessibility_node("Single-line input")
                    .1
                    .bounds()
                    .expect("single-line bounds");
                let multi = session
                    .accessibility_node("Multiline field")
                    .1
                    .bounds()
                    .expect("multiline bounds");
                (single, multi)
            };

            let (single_without, multi_without) = measure_bounds(false);
            let (single_with, multi_with) = measure_bounds(true);
            assert_eq!(
                (single_with.width(), single_with.height()),
                (single_without.width(), single_without.height()),
                "single-line show_scrollbar(true) must not reserve an 8dp bottom gutter"
            );
            assert_eq!(
                (multi_with.width(), multi_with.height()),
                (multi_without.width(), multi_without.height()),
                "multiline show_scrollbar(true) must not reserve an 8dp trailing gutter"
            );
        }
    }

    #[test]
    fn platform_shortcuts_map_undo_redo_and_macos_or_desktop_deletions() {
        use winit::{
            event::ElementState,
            keyboard::{Key, ModifiersState, NamedKey},
        };

        use super::{
            EditorShortcutCommand, deletion_motion_for_platform, editor_shortcut_for_platform,
        };

        assert_eq!(
            editor_shortcut_for_platform(
                ModifiersState::CONTROL,
                ElementState::Pressed,
                &Key::Character("z".into()),
                false,
            ),
            Some(EditorShortcutCommand::Undo)
        );
        assert_eq!(
            editor_shortcut_for_platform(
                ModifiersState::CONTROL | ModifiersState::SHIFT,
                ElementState::Pressed,
                &Key::Character("Z".into()),
                false,
            ),
            Some(EditorShortcutCommand::Redo)
        );
        assert_eq!(
            editor_shortcut_for_platform(
                ModifiersState::CONTROL,
                ElementState::Pressed,
                &Key::Character("y".into()),
                false,
            ),
            Some(EditorShortcutCommand::Redo)
        );
        assert_eq!(
            editor_shortcut_for_platform(
                ModifiersState::SUPER,
                ElementState::Pressed,
                &Key::Character("z".into()),
                true,
            ),
            Some(EditorShortcutCommand::Undo)
        );
        assert_eq!(
            editor_shortcut_for_platform(
                ModifiersState::SUPER | ModifiersState::SHIFT,
                ElementState::Pressed,
                &Key::Character("z".into()),
                true,
            ),
            Some(EditorShortcutCommand::Redo)
        );
        assert_eq!(
            editor_shortcut_for_platform(
                ModifiersState::SUPER,
                ElementState::Pressed,
                &Key::Character("y".into()),
                true,
            ),
            None
        );

        assert_eq!(
            deletion_motion_for_platform(
                ModifiersState::SUPER,
                ElementState::Pressed,
                &Key::Named(NamedKey::Backspace),
                true,
            ),
            Some(glyphon::cosmic_text::Motion::Home)
        );
        assert_eq!(
            deletion_motion_for_platform(
                ModifiersState::ALT,
                ElementState::Pressed,
                &Key::Named(NamedKey::Backspace),
                true,
            ),
            Some(glyphon::cosmic_text::Motion::LeftWord)
        );
        assert_eq!(
            deletion_motion_for_platform(
                ModifiersState::CONTROL,
                ElementState::Pressed,
                &Key::Named(NamedKey::Backspace),
                false,
            ),
            Some(glyphon::cosmic_text::Motion::LeftWord)
        );
    }

    mod keyboard_ergonomics {
        use tessera_ui::{
            Dp, State, remember, tessera,
            testing::UiTest,
            winit::{
                event::Ime,
                keyboard::{Key, ModifiersState, NamedKey},
            },
        };

        use crate::{
            column::column,
            md3::{
                text_input::{SubmitTrigger, TextInputController, text_input},
                theme::material_theme,
            },
        };

        #[derive(Clone, Default, PartialEq)]
        struct KeyProbe {
            first: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
            second: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
            submits: tessera_ui::testing::TestProbe<usize>,
            intercepted: tessera_ui::testing::TestProbe<usize>,
        }

        #[tessera]
        fn composer_fixture(probe: KeyProbe, accepts_tab: bool) {
            let first = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
            let second = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
            probe.first.set(Some(first));
            probe.second.set(Some(second));
            let submits = probe.submits.clone();
            let intercepted = probe.intercepted.clone();
            material_theme().child(move || {
                let submits = submits.clone();
                let intercepted = intercepted.clone();
                column().children(move || {
                    let submits = submits.clone();
                    let intercepted = intercepted.clone();
                    text_input()
                        .controller(first)
                        .single_line(false)
                        .accepts_tab(accepts_tab)
                        .max_length(8)
                        .submit_trigger(SubmitTrigger::Enter)
                        .on_change(|value| value)
                        .on_key_event(move |key| {
                            if key.event.state == tessera_ui::winit::event::ElementState::Pressed
                                && key.event.logical_key == Key::Named(NamedKey::F2)
                                && !key.has_composition
                            {
                                intercepted.with_mut(|count| *count += 1);
                                return true;
                            }
                            false
                        })
                        .on_submit(move || {
                            submits.with_mut(|count| *count += 1);
                        });
                    text_input()
                        .controller(second)
                        .single_line(false)
                        .on_change(|value| value);
                });
            });
        }

        #[test]
        fn multiline_tab_traverses_focus_by_default_and_indents_when_opted_in() {
            let probe = KeyProbe::default();
            let fixture_probe = probe.clone();
            let mut session = UiTest::new()
                .viewport(360, 220)
                .content(move || composer_fixture(fixture_probe.clone(), false));
            session.frames(3);
            let first = probe.first.get().unwrap();
            let second = probe.second.get().unwrap();
            first.with(|c| c.request_focus());
            session.frames(2);
            assert!(first.with(|c| c.is_focused()));

            session.press_key(NamedKey::Tab);
            session.frames(2);
            assert_eq!(first.with(|c| c.text()), "");
            assert!(second.with(|c| c.is_focused()));

            session.set_key_modifiers(ModifiersState::SHIFT);
            session.press_key(NamedKey::Tab);
            session.set_key_modifiers(ModifiersState::empty());
            session.frames(2);
            assert!(first.with(|c| c.is_focused()));

            let indent_probe = KeyProbe::default();
            let fixture_probe = indent_probe.clone();
            let mut indent_session = UiTest::new()
                .viewport(360, 220)
                .content(move || composer_fixture(fixture_probe.clone(), true));
            indent_session.frames(3);
            let editor = indent_probe.first.get().unwrap();
            editor.with(|c| c.request_focus());
            editor.with_mut(|c| c.set_text("code"));
            editor.with_mut(|c| c.set_cursor_offset(0));
            indent_session.frames(2);

            indent_session.press_key(NamedKey::Tab);
            indent_session.frames(2);
            assert_eq!(editor.with(|c| c.text()), "\tcode");

            indent_session.set_key_modifiers(ModifiersState::SHIFT);
            indent_session.press_key(NamedKey::Tab);
            indent_session.set_key_modifiers(ModifiersState::empty());
            indent_session.frames(2);
            assert_eq!(editor.with(|c| c.text()), "code");
        }

        #[test]
        fn multiline_enter_submit_respects_shift_newline_ime_composition_and_max_length() {
            let probe = KeyProbe::default();
            let fixture_probe = probe.clone();
            let mut session = UiTest::new()
                .viewport(360, 220)
                .content(move || composer_fixture(fixture_probe.clone(), false));
            session.frames(3);
            let first = probe.first.get().unwrap();
            first.with(|c| c.request_focus());
            session.frames(2);

            session.press_key(NamedKey::F2);
            session.frames(1);
            assert_eq!(probe.intercepted.get(), 1);

            session.inject_ime_event(Ime::Preedit("ni".into(), Some((2, 2))));
            session.frames(2);
            session.press_key(NamedKey::Enter);
            session.frames(2);
            assert_eq!(
                probe.submits.get(),
                0,
                "Enter during active IME preedit must not submit"
            );

            session.inject_ime_event(Ime::Commit("你好".into()));
            session.frames(2);
            assert_eq!(first.with(|c| c.text()), "你好");

            session.set_key_modifiers(ModifiersState::SHIFT);
            session.press_key(NamedKey::Enter);
            session.set_key_modifiers(ModifiersState::empty());
            session.frames(2);
            assert_eq!(first.with(|c| c.text()), "你好\n");
            assert_eq!(probe.submits.get(), 0);

            session.press_key(NamedKey::Enter);
            session.frames(2);
            assert_eq!(probe.submits.get(), 1);
            assert_eq!(first.with(|c| c.text()), "你好\n");

            session.inject_ime_event(Ime::Commit("123456789".into()));
            session.frames(2);
            assert_eq!(first.with(|c| c.text()).chars().count(), 8);
            assert_eq!(first.with(|c| c.text()), "你好\n12345");
        }

        #[test]
        fn text_input_publishes_keyboard_options_and_handles_ime_action_navigation() {
            use crate::md3::{
                text_input::{ImeAction, KeyboardCapitalization, KeyboardType},
                theme::MaterialTheme,
            };
            use tessera_ui::winit;

            #[derive(Clone, Default, PartialEq)]
            struct FormProbe {
                first: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
                second: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
                submits: tessera_ui::testing::TestProbe<usize>,
            }

            #[tessera]
            fn form_fixture(probe: FormProbe) {
                material_theme()
                    .theme(MaterialTheme::default)
                    .child(move || {
                        let first = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
                        let second =
                            remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
                        probe.first.set(Some(first));
                        probe.second.set(Some(second));
                        let submits = probe.submits.clone();
                        column().children(move || {
                            let submits = submits.clone();
                            text_input()
                                .controller(first)
                                .single_line(true)
                                .keyboard_type(KeyboardType::Uri)
                                .ime_action(ImeAction::Next)
                                .on_change(|v| v);
                            text_input()
                                .controller(second)
                                .single_line(true)
                                .keyboard_type(KeyboardType::Ascii)
                                .ime_action(ImeAction::Go)
                                .capitalization(KeyboardCapitalization::Characters)
                                .on_submit(move || submits.with_mut(|n| *n += 1))
                                .on_change(|v| v);
                        });
                    });
            }

            let probe = FormProbe::default();
            let fixture_probe = probe.clone();
            let mut session = UiTest::new()
                .viewport(360, 220)
                .content(move || form_fixture(fixture_probe.clone()));
            session.frames(3);
            let first = probe.first.get().expect("first input controller");
            let second = probe.second.get().expect("second input controller");

            session.run(|| first.with(|c| c.request_focus()));
            session.frames(2);
            let req1 = session.ime_request().expect("first field IME request");
            assert_eq!(req1.keyboard_type, KeyboardType::Uri);
            assert_eq!(req1.ime_action, ImeAction::Next);
            assert!(!req1.auto_correct);
            assert!(!req1.multiline);
            assert_eq!(req1.options.action, winit::event::ImeAction::Next);

            session.press_key(NamedKey::Enter);
            session.frames(2);
            assert!(second.with(|c| c.focus_handler().is_focused()));
            let req2 = session.ime_request().expect("second field IME request");
            assert_eq!(req2.keyboard_type, KeyboardType::Ascii);
            assert_eq!(req2.ime_action, ImeAction::Go);
            assert_eq!(req2.capitalization, KeyboardCapitalization::Characters);
            assert!(!req2.auto_correct);
            assert_eq!(req2.options.action, winit::event::ImeAction::Submit);

            session.inject_ime_event(Ime::Action(winit::event::ImeAction::Submit));
            session.frames(2);
            assert_eq!(probe.submits.get(), 1);
        }
    }
}
