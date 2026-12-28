//! Material text fields for filled, outlined, and secure input.
//!
//! ## Usage
//!
//! Collect short-form inputs like names, passwords, or search queries.
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use tessera_foundation::{
    modifier::{InteractionVisualState, ModifierExt as _, Padding, SemanticsArgs},
    pointer_gestures::{TapGesture, TapGestureConfig, detect_tap_gestures},
};
use tessera_ui::{
    AxisConstraint, Callback, CallbackWith, Color, ComputedData, Constraint, CursorEventContent,
    Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode, ImeRequest, KeyboardInput,
    KeyboardInputModifierNode, LayoutResult, MOUSE_POINTER_ID, MeasurementError, Modifier,
    PointerEventPass, PointerWait, PressKeyEventType, Px, PxPosition, PxSize, RenderSlot, State,
    launch,
    layout::{MeasureScope, PlacementResult, PlacementScope, layout},
    modifier::{CursorModifierExt as _, FocusModifierExt as _, ModifierCapabilityExt as _},
    popup::{PopupPositionInput, PopupPositionPolicy, popup},
    provide_context, remember, scaled_box, tessera,
    time::Instant,
    use_context, visual_layer, winit,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    animation::{
        Motion, animate_to,
        color_motion::ColorMotion,
        material_motion::{Scalar, Spec},
    },
    boxed::boxed,
    column::column,
    md3::{
        divider::horizontal_divider,
        menus::{MenuAnchor, MenuController, MenuPlacement, menu_anchor, menu_item},
        surface::{SurfaceStyle, surface},
        text::text,
        text_edit_core::{ClickType, CursorAffinity, DisplayTransform, text_magnifier_slice},
        text_input::{
            DISABLED_CONTENT_ALPHA, DisplayTransformText, EditorTouchScrollDriver,
            ResolvedEditorImeOptions, SubmitTrigger, TextInputController, TextInputKeyEvent,
            TextInputProps, apply_editor_ime_options, auto_scroll_speed, create_surface_args,
            resolve_editor_ime_options, resolve_multiline_line_bounds, text_input_core,
            visual_focus,
        },
        theme::{
            ContentColor, MaterialAlpha, MaterialColorScheme, MaterialShapes, MaterialTheme,
            TextSelectionColors, TextStyle,
        },
    },
    nested_scroll::NestedScrollConnection,
    res::I18N,
    row::row,
    shape_def::{RoundedCorner, Shape},
    spacer::spacer,
};

pub use crate::md3::text_input::{
    ClipboardImage, ImeAction, KeyboardCapitalization, KeyboardType, PasteContent, RectDef,
    SubmitTrigger as TextFieldSubmitTrigger, TextInputKeyEvent as TextFieldKeyEvent,
};

#[cfg(test)]
use tessera_ui::PxRect;

/// Defaults for Material text fields.
pub struct TextFieldDefaults;

impl TextFieldDefaults {
    /// Default minimum width for text fields.
    pub const MIN_WIDTH: Dp = Dp(280.0);
    /// Default minimum height for text fields.
    pub const MIN_HEIGHT: Dp = Dp(56.0);
    /// Default padding applied on all sides.
    pub const CONTENT_PADDING: Dp = Dp(16.0);
    /// Default outline border width for outlined fields.
    pub const OUTLINED_BORDER_WIDTH: Dp = Dp(1.0);
    /// Default focused border width for outlined fields.
    pub const OUTLINED_FOCUS_BORDER_WIDTH: Dp = Dp(2.0);
    /// Default unfocused indicator thickness for filled fields.
    pub const INDICATOR_THICKNESS: Dp = Dp(1.0);
    /// Default focused indicator thickness for filled fields.
    pub const INDICATOR_FOCUSED_THICKNESS: Dp = Dp(2.0);
    /// Suggested vertical spacing for custom label arrangements.
    pub const LABEL_BOTTOM_PADDING: Dp = Dp(4.0);
    /// Vertical offset from the container top for floating labels.
    pub const FLOATING_LABEL_Y_OFFSET: Dp = Dp(8.0);
    /// Horizontal padding applied around outlined floating labels.
    pub const OUTLINED_LABEL_PADDING: Dp = Dp(2.0);
    /// Extra height applied to outlined label notches.
    pub const OUTLINED_NOTCH_VERTICAL_PADDING: Dp = Dp(2.0);
    /// Horizontal padding between icon slots and the text content.
    pub const ICON_TEXT_PADDING: Dp = Dp(16.0);
    /// Horizontal padding between prefix/suffix and the input text.
    pub const PREFIX_SUFFIX_PADDING: Dp = Dp(2.0);
    /// Top padding above the supporting text and character counter row.
    pub const SUPPORTING_TEXT_TOP_PADDING: Dp = Dp(4.0);
    /// Horizontal spacing between supporting text and the character counter.
    pub const SUPPORTING_TEXT_SPACING: Dp = Dp(16.0);
    /// Default obfuscation character for secure fields.
    pub const OBFUSCATION_CHAR: char = '•';
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TextFieldLayout {
    multiline: bool,
}

impl tessera_ui::LayoutPolicy for TextFieldLayout {
    fn place(
        &self,
        scope: &PlacementScope<'_>,
        _inner: &PlacementResult,
    ) -> Option<PlacementResult> {
        let children = scope.children();
        let mut result = LayoutResult::new(scope.size());
        for child in children {
            result.place_child(child, PxPosition::ZERO);
        }
        Some(result.into_placement_result())
    }

    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent_constraint = *input.parent_constraint().as_ref();
        let children = input.children();
        let width = match parent_constraint.width.resolve_max() {
            Some(max) if max == parent_constraint.width.resolve_min() => max,
            _ => {
                let natural_constraint =
                    Constraint::new(AxisConstraint::NONE, AxisConstraint::NONE);
                let mut natural_width = Px::ZERO;
                for child in &children {
                    natural_width =
                        natural_width.max(child.probe_intrinsic(input, &natural_constraint)?.width);
                }
                parent_constraint.width.clamp(natural_width)
            }
        };
        let child_constraint = Constraint::new(
            AxisConstraint::exact(width),
            if self.multiline {
                parent_constraint.height
            } else {
                parent_constraint.height.without_min()
            },
        );
        let mut height = Px::ZERO;
        let mut result = LayoutResult::default();
        for child in children {
            let measured = child.measure(input, &child_constraint)?;
            height = height.max(measured.height);
            result.place_child(child, PxPosition::ZERO);
        }
        result.size = ComputedData {
            width,
            height: parent_constraint.height.clamp(height),
        };
        Ok(result)
    }
}

/// Line limit behavior for a text field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TextFieldLineLimit {
    /// Restrict input to a single line.
    #[default]
    SingleLine,
    /// Allow multiple lines of input.
    MultiLine,
}

/// Controls which context menu actions are available.
#[derive(Clone, PartialEq, Copy, Debug)]
pub struct TextFieldContextMenu {
    /// Whether the context menu is enabled.
    pub enabled: bool,
    /// Whether the Cut action is available.
    pub allow_cut: bool,
    /// Whether the Copy action is available.
    pub allow_copy: bool,
    /// Whether the Paste action is available.
    pub allow_paste: bool,
    /// Whether the Select All action is available.
    pub allow_select_all: bool,
}

impl TextFieldContextMenu {
    /// Disables the context menu.
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            allow_cut: false,
            allow_copy: false,
            allow_paste: false,
            allow_select_all: false,
        }
    }

    /// Default policy for secure fields (no cut/copy).
    pub fn secure_default() -> Self {
        Self {
            enabled: true,
            allow_cut: false,
            allow_copy: false,
            allow_paste: true,
            allow_select_all: true,
        }
    }
}

impl Default for TextFieldContextMenu {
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

/// Arguments for configuring a Material text field.
#[derive(Clone, PartialEq)]
struct TextFieldProps {
    pub presentation_state: Option<InteractionVisualState>,
    /// Whether the text field is enabled for user input.
    pub enabled: bool,
    /// Whether the text field is read-only.
    pub read_only: bool,
    /// Whether the field is displaying an error state.
    pub is_error: bool,
    /// Optional modifier chain applied to the field container.
    pub modifier: Modifier,
    /// Called when the text content changes. The closure receives the new text
    /// content and returns the updated content.
    pub on_change: CallbackWith<String, String>,
    /// Called when the user submits a single-line field with the Enter key.
    pub on_submit: Callback,
    /// Minimum width in density-independent pixels.
    pub min_width: Option<Dp>,
    /// Minimum height in density-independent pixels.
    pub min_height: Option<Dp>,
    /// Background color of the text field.
    pub background_color: Option<Color>,
    /// Border width in Dp.
    pub border_width: Dp,
    /// Border color of the text field.
    pub border_color: Option<Color>,
    /// The shape of the text field container.
    pub shape: Shape,
    /// Padding inside the text field.
    pub padding: Dp,
    /// Horizontal content padding, defaulting to the uniform padding.
    pub horizontal_padding: Option<Dp>,
    /// Border color when focused.
    pub focus_border_color: Option<Color>,
    /// Border width when focused.
    pub focus_border_width: Option<Dp>,
    /// Background color when focused.
    pub focus_background_color: Option<Color>,
    /// Color for text selection highlight.
    pub selection_color: Option<Color>,
    /// Color of the text content.
    pub text_color: Option<Color>,
    /// Color of the text cursor.
    pub cursor_color: Option<Color>,
    /// Accessible name, defaulting to the visible label.
    pub accessibility_label: Option<String>,
    /// Optional description announced by assistive technologies.
    pub accessibility_description: Option<String>,
    /// Initial text content.
    pub initial_text: Option<String>,
    /// Font size in Dp.
    pub font_size: Dp,
    /// Line height in Dp.
    pub line_height: Option<Dp>,
    /// Optional typography override for editable text.
    pub style: Option<TextStyle>,
    /// Optional label text shown inside the field and floated when focused or
    /// non-empty.
    pub label: Option<String>,
    /// Optional placeholder text shown when input is empty (and the label is
    /// floating, if any).
    pub placeholder: Option<String>,
    /// Optional leading icon shown before the input text.
    pub leading_icon: Option<RenderSlot>,
    /// Optional trailing icon shown after the input text.
    pub trailing_icon: Option<RenderSlot>,
    /// Optional prefix content shown before the input text.
    pub prefix: Option<RenderSlot>,
    /// Optional suffix content shown after the input text.
    pub suffix: Option<RenderSlot>,
    /// Optional helper or error message shown below the field container.
    pub supporting_text: Option<String>,
    /// Optional maximum character count enforced on edits.
    pub max_length: Option<usize>,
    /// Whether to display a live character counter below the field container.
    pub show_counter: Option<bool>,
    /// Whether to show the filled-style indicator line.
    pub show_indicator: bool,
    /// Input line limit policy.
    pub line_limit: TextFieldLineLimit,
    /// Optional minimum visible line count in multiline mode.
    pub min_lines: Option<usize>,
    /// Optional maximum visible line count before scrolling in multiline mode.
    pub max_lines: Option<usize>,
    /// Whether `Tab` and `Shift+Tab` edit indentation in multiline mode.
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
    /// Optional key interceptor invoked before built-in key handling.
    pub on_key_event: Option<CallbackWith<TextInputKeyEvent, bool>>,
    /// Optional paste interceptor receiving text or RGBA image clipboard
    /// content.
    pub on_paste: Option<CallbackWith<PasteContent, bool>>,
    pub show_scrollbar: bool,
    /// Context menu configuration.
    pub context_menu: TextFieldContextMenu,
    /// Optional transform applied to text changes before on_change.
    pub input_transform: Option<CallbackWith<String, String>>,
    /// Optional obfuscation character for secure fields.
    pub obfuscation_char: Option<char>,
    /// Optional transform applied only for display.
    pub display_transform: Option<DisplayTransform>,
    /// Optional external controller for text, cursor, and selection state.
    ///
    /// When this is `None`, `text_field` creates and owns an internal
    /// controller.
    pub controller: Option<State<TextInputController>>,
}

impl TextFieldBuilder {
    /// Applies filled text field defaults.
    pub fn filled(self) -> Self {
        self.background_color_optional(None)
            .border_width(Dp::ZERO)
            .focus_border_width_optional(None)
            .focus_background_color_optional(None)
    }

    /// Applies outlined text field defaults.
    pub fn outlined(self) -> Self {
        self.background_color(Color::TRANSPARENT)
            .border_width(TextFieldDefaults::OUTLINED_BORDER_WIDTH)
            .focus_border_width(TextFieldDefaults::OUTLINED_FOCUS_BORDER_WIDTH)
            .focus_background_color(Color::TRANSPARENT)
    }

    /// Applies secure text field defaults.
    pub fn secure(self) -> Self {
        self.obfuscation_char(TextFieldDefaults::OBFUSCATION_CHAR)
            .line_limit(TextFieldLineLimit::SingleLine)
            .keyboard_type(KeyboardType::Password)
            .auto_correct(false)
            .context_menu(TextFieldContextMenu::secure_default())
    }

    /// Applies outlined secure text field defaults.
    pub fn outlined_secure(self) -> Self {
        self.outlined()
            .obfuscation_char(TextFieldDefaults::OBFUSCATION_CHAR)
            .line_limit(TextFieldLineLimit::SingleLine)
            .keyboard_type(KeyboardType::Password)
            .auto_correct(false)
            .context_menu(TextFieldContextMenu::secure_default())
    }
}

impl Default for TextFieldProps {
    fn default() -> Self {
        let shape = filled_container_shape(&MaterialShapes::default());
        Self {
            presentation_state: None,
            enabled: true,
            read_only: false,
            is_error: false,
            modifier: Modifier::new(),
            on_change: CallbackWith::identity(),
            on_submit: Callback::noop(),
            min_width: Some(TextFieldDefaults::MIN_WIDTH),
            min_height: Some(TextFieldDefaults::MIN_HEIGHT),
            background_color: None,
            border_width: Dp(0.0),
            border_color: None,
            shape,
            padding: TextFieldDefaults::CONTENT_PADDING,
            horizontal_padding: None,
            focus_border_color: None,
            focus_border_width: None,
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
            label: None,
            placeholder: None,
            leading_icon: None,
            trailing_icon: None,
            prefix: None,
            suffix: None,
            supporting_text: None,
            max_length: None,
            show_counter: None,
            show_indicator: true,
            line_limit: TextFieldLineLimit::SingleLine,
            min_lines: None,
            max_lines: None,
            accepts_tab: false,
            submit_trigger: SubmitTrigger::SingleLineEnter,
            keyboard_type: None,
            ime_action: None,
            capitalization: None,
            auto_correct: None,
            on_key_event: None,
            on_paste: None,
            show_scrollbar: false,
            context_menu: TextFieldContextMenu::default(),
            input_transform: None,
            obfuscation_char: None,
            display_transform: None,
            controller: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextFieldMenuAction {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

const PASSWORD_BRIEF_REVEAL_DURATION: Duration = Duration::from_millis(1200);

fn obfuscate_text_with_reveal(
    value: &str,
    mask: char,
    revealed_char_index: Option<usize>,
) -> String {
    value
        .chars()
        .enumerate()
        .map(|(idx, ch)| {
            if ch == '\n' || ch == '\r' || revealed_char_index == Some(idx) {
                ch
            } else {
                mask
            }
        })
        .collect()
}

fn single_inserted_char_index(prev: &str, next: &str) -> Option<usize> {
    if prev == next {
        return None;
    }
    let prev_chars: Vec<char> = prev.chars().collect();
    let next_chars: Vec<char> = next.chars().collect();
    if next_chars.len() != prev_chars.len() + 1 {
        return None;
    }
    let prefix = prev_chars
        .iter()
        .zip(next_chars.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let suffix_matches = prev_chars[prefix..] == next_chars[prefix + 1..];
    if !suffix_matches {
        return None;
    }
    let inserted = next_chars[prefix];
    (!matches!(inserted, '\n' | '\r')).then_some(prefix)
}

pub(crate) struct PasswordRevealState {
    last_text: String,
    revealed_char_index: Option<usize>,
    last_applied: Option<(char, Option<usize>)>,
    epoch: u64,
}

impl PasswordRevealState {
    pub(crate) fn new(controller: State<TextInputController>) -> Self {
        Self {
            last_text: controller.with(|c| c.text()),
            revealed_char_index: None,
            last_applied: None,
            epoch: 0,
        }
    }

    pub(crate) fn sync(
        reveal_state: State<Self>,
        controller: State<TextInputController>,
        mask: char,
        enabled: bool,
        read_only: bool,
    ) -> Option<u64> {
        let current_text = controller.with(|c| c.text());
        let focused = enabled && !read_only && controller.with(|c| c.focus_handler().is_focused());
        let (revealed_index, epoch, changed) = reveal_state.with_mut(|state| {
            if !focused {
                state.revealed_char_index = None;
                state.last_text = current_text;
            } else if state.last_text != current_text {
                if let Some(inserted_idx) =
                    single_inserted_char_index(&state.last_text, &current_text)
                {
                    state.revealed_char_index = Some(inserted_idx);
                    state.epoch = state.epoch.wrapping_add(1);
                    if state.epoch == 0 {
                        state.epoch = 1;
                    }
                } else {
                    state.revealed_char_index = None;
                }
                state.last_text = current_text;
            }
            let next = Some((mask, state.revealed_char_index));
            let changed = if state.last_applied != next {
                state.last_applied = next;
                true
            } else {
                false
            };
            (state.revealed_char_index, state.epoch, changed)
        });
        if changed {
            controller.with_mut(|c| c.invalidate_text_layout());
        }
        (revealed_index.is_some() && epoch != 0).then_some(epoch)
    }

    pub(crate) async fn run_hide_timer(
        reveal_state: State<Self>,
        controller: State<TextInputController>,
        epoch: u64,
    ) {
        tessera_ui::sleep(PASSWORD_BRIEF_REVEAL_DURATION).await;
        if !reveal_state.is_alive() {
            return;
        }
        let cleared = reveal_state.with_mut(|state| {
            if state.epoch == epoch && state.revealed_char_index.is_some() {
                state.revealed_char_index = None;
                true
            } else {
                false
            }
        });
        if cleared && controller.is_alive() {
            controller.with_mut(|c| c.invalidate_text_layout());
        }
    }

    pub(crate) fn apply(
        reveal_state: State<Self>,
        mask: char,
        value: String,
    ) -> DisplayTransformText {
        let idx = if reveal_state.is_alive() {
            reveal_state.with(|s| s.revealed_char_index)
        } else {
            None
        };
        DisplayTransformText::from_strings(&value, obfuscate_text_with_reveal(&value, mask, idx))
    }
}

fn filled_container_shape(shapes: &MaterialShapes) -> Shape {
    match shapes.extra_small {
        Shape::RoundedRectangle {
            top_left,
            top_right,
            ..
        } => Shape::RoundedRectangle {
            top_left,
            top_right,
            bottom_right: RoundedCorner::ZERO,
            bottom_left: RoundedCorner::ZERO,
        },
        other => other,
    }
}

fn apply_single_line(value: String) -> String {
    value.replace(['\n', '\r'], "")
}

fn build_editor_args(
    args: &TextFieldProps,
    input_transform: Option<CallbackWith<String, String>>,
    display_transform: Option<DisplayTransform>,
) -> TextInputProps {
    TextInputProps {
        enabled: args.enabled,
        presentation_state: args.presentation_state,
        read_only: args.read_only,
        is_error: args.is_error,
        is_secure: args.obfuscation_char.is_some(),
        external_pointer_handler: true,
        modifier: args.modifier.clone(),
        on_change: args.on_change,
        on_submit: args.on_submit,
        min_width: args.min_width,
        min_height: args.min_height,
        background_color: args.background_color,
        border_width: args.border_width,
        border_color: args.border_color,
        shape: args.shape,
        padding: args.padding,
        focus_border_color: args.focus_border_color,
        focus_border_width: args.focus_border_width,
        focus_background_color: args.focus_background_color,
        selection_color: args.selection_color,
        text_color: args.text_color,
        cursor_color: args.cursor_color,
        accessibility_label: args
            .accessibility_label
            .clone()
            .or_else(|| args.label.clone().filter(|label| !label.is_empty())),
        accessibility_description: args.accessibility_description.clone(),
        initial_text: args.initial_text.clone(),
        font_size: args.font_size,
        line_height: args.line_height,
        style: args.style,
        single_line: matches!(args.line_limit, TextFieldLineLimit::SingleLine),
        min_lines: args.min_lines,
        max_lines: args.max_lines,
        max_length: args.max_length,
        accepts_tab: args.accepts_tab,
        submit_trigger: args.submit_trigger,
        keyboard_type: args.keyboard_type,
        ime_action: args.ime_action,
        capitalization: args.capitalization,
        auto_correct: args.auto_correct,
        on_key_event: args.on_key_event,
        on_paste: args.on_paste,
        show_scrollbar: args.show_scrollbar,
        context_menu: args.context_menu,
        obfuscation_char: args.obfuscation_char,
        field_geometry: None,
        input_transform,
        display_transform,
        controller: None,
    }
}

fn editor_content_len(controller: &State<TextInputController>) -> usize {
    controller.with(|c| c.text().len())
}

fn label_floating_text_style(theme: &MaterialTheme) -> TextStyle {
    theme.typography.body_small
}

fn label_resting_text_style(theme: &MaterialTheme) -> TextStyle {
    theme.typography.body_large
}

fn placeholder_text_style(
    theme: &MaterialTheme,
    font_size: Dp,
    line_height: Option<Dp>,
) -> TextStyle {
    let base = theme.typography.body_large;
    TextStyle {
        font_size,
        line_height: line_height.or(base.line_height),
        ..base
    }
}

fn resolve_label_color(
    scheme: &MaterialColorScheme,
    focused: bool,
    is_error: bool,
    enabled: bool,
) -> Color {
    if !enabled {
        return scheme.on_surface.with_alpha(DISABLED_CONTENT_ALPHA);
    }
    if is_error {
        return scheme.error;
    }
    if focused {
        scheme.primary
    } else {
        scheme.on_surface_variant
    }
}

fn resolve_placeholder_color(scheme: &MaterialColorScheme, enabled: bool) -> Color {
    if !enabled {
        return scheme.on_surface.with_alpha(DISABLED_CONTENT_ALPHA);
    }
    scheme.on_surface_variant.with_alpha(0.7)
}

fn resolve_indicator_style(
    scheme: &MaterialColorScheme,
    focused: bool,
    is_error: bool,
    enabled: bool,
) -> (Color, Dp) {
    if !enabled {
        return (
            scheme.on_surface.with_alpha(DISABLED_CONTENT_ALPHA),
            TextFieldDefaults::INDICATOR_THICKNESS,
        );
    }
    if is_error {
        let thickness = if focused {
            TextFieldDefaults::INDICATOR_FOCUSED_THICKNESS
        } else {
            TextFieldDefaults::INDICATOR_THICKNESS
        };
        return (scheme.error, thickness);
    }
    if focused {
        (
            scheme.primary,
            TextFieldDefaults::INDICATOR_FOCUSED_THICKNESS,
        )
    } else {
        (
            scheme.on_surface_variant,
            TextFieldDefaults::INDICATOR_THICKNESS,
        )
    }
}

fn resolve_border_width(args: &TextFieldProps, focused: bool) -> Dp {
    if focused {
        args.focus_border_width.unwrap_or(args.border_width)
    } else {
        args.border_width
    }
}

pub(crate) fn resolve_text_field_menu_policy(
    mut menu: TextFieldContextMenu,
    enabled: bool,
    read_only: bool,
) -> TextFieldContextMenu {
    if !enabled {
        return TextFieldContextMenu::disabled();
    }
    if !menu.enabled {
        return menu;
    }
    if read_only {
        menu.allow_cut = false;
        menu.allow_paste = false;
    }
    menu
}

#[derive(Default)]
pub(crate) struct FieldGeometry {
    pub(crate) outer: Option<tessera_ui::LayoutCoordinates>,
    pub(crate) editor: Option<tessera_ui::LayoutCoordinates>,
    pub(crate) editor_visible_window: Option<tessera_ui::FloatRect>,
    pub(crate) editor_visible_window_observed: bool,
}

#[derive(Clone, Copy)]
struct FieldPointerPosition {
    position: PxPosition,
    overflow_x: Px,
    overflow_y: Px,
}

fn field_drag_pointer_position(
    cursor_pos: PxPosition,
    geometry: State<FieldGeometry>,
    controller: State<TextInputController>,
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

fn field_click_pointer_position(
    cursor_pos: PxPosition,
    geometry: State<FieldGeometry>,
    controller: State<TextInputController>,
) -> Option<PxPosition> {
    field_drag_pointer_position(cursor_pos, geometry, controller).map(|target| target.position)
}

fn field_ime_request(
    geometry: State<FieldGeometry>,
    controller: State<TextInputController>,
    ime_options: ResolvedEditorImeOptions,
    outer_size: ComputedData,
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
    let editor_origin = geometry
        .with(|g| {
            let (outer, editor) = (g.outer?, g.editor?);
            Some(
                outer
                    .local_to_window
                    .inverse_point(editor.local_to_window.map_point(PxPosition::ZERO)),
            )
        })
        .unwrap_or(PxPosition::ZERO);
    let request = if let Some(ime_rect) = ime_rect {
        ImeRequest::new(PxSize::new(ime_rect.width, ime_rect.height))
            .with_local_position(editor_origin + PxPosition::new(ime_rect.x, ime_rect.y))
    } else {
        ImeRequest::new(outer_size.into())
    };
    apply_editor_ime_options(request.with_text_state(state), ime_options)
}

fn prepare_context_menu_at_point(
    anchor: PxPosition,
    geometry: State<FieldGeometry>,
    controller: State<TextInputController>,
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

fn context_menu_keyboard_anchor(
    geometry: State<FieldGeometry>,
    controller: State<TextInputController>,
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

fn touch_fallback_menu_anchor(
    geometry: State<FieldGeometry>,
    controller: State<TextInputController>,
    padding: Dp,
    fallback_local: Option<PxPosition>,
    has_handles: bool,
) -> PxPosition {
    let base = context_menu_keyboard_anchor(geometry, controller, padding);
    let x = fallback_local.map_or(base.x, |pt| pt.x);
    let handle_clearance = if has_handles {
        TOUCH_HANDLE_TEARDROP_SIZE.to_pixels_f32() + 6.0
    } else {
        0.0
    };
    PxPosition::from_f32_xy(x, base.y + handle_clearance)
}

struct TextFieldContextMenuKeyboardNode {
    enabled: bool,
    padding: Dp,
    menu_controller: State<MenuController>,
    touch_ui: State<TouchSelectionUiState>,
    geometry: State<FieldGeometry>,
    controller: State<TextInputController>,
}

impl KeyboardInputModifierNode for TextFieldContextMenuKeyboardNode {
    fn on_keyboard_input(&self, mut input: KeyboardInput<'_>) {
        if !self.enabled || !self.controller.with(|c| c.focus_handler().is_focused()) {
            return;
        }
        let is_shift = input.key_modifiers.shift_key();
        let triggered = input.keyboard_events.iter().any(|event| {
            event.state == winit::event::ElementState::Pressed
                && (event.logical_key
                    == winit::keyboard::Key::Named(winit::keyboard::NamedKey::ContextMenu)
                    || (is_shift
                        && event.logical_key
                            == winit::keyboard::Key::Named(winit::keyboard::NamedKey::F10)))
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
                self.menu_controller
                    .with_mut(|menu| menu.open_at(MenuAnchor::at(anchor)));
            }
            input.block_keyboard();
        }
    }
}

const TOUCH_HANDLE_BOX_SIZE: Dp = Dp(44.0);
const TOUCH_HANDLE_TEARDROP_SIZE: Dp = Dp(22.0);
const TOUCH_HANDLE_CURSOR_BALL_SIZE: Dp = Dp(20.0);
const TOUCH_HANDLE_CURSOR_STEM_WIDTH: Dp = Dp(2.5);
const TOUCH_HANDLE_CURSOR_STEM_HEIGHT: Dp = Dp(4.0);
const TOUCH_HANDLE_ENTRANCE_DURATION: Duration = Duration::from_millis(140);
const TOUCH_CURSOR_HANDLE_AUTO_HIDE_DURATION: Duration = Duration::from_millis(3500);
const TOUCH_MAGNIFIER_WIDTH: Dp = Dp(116.0);
const TOUCH_MAGNIFIER_HEIGHT: Dp = Dp(48.0);
const TOUCH_MAGNIFIER_ZOOM: f32 = 1.35;
const TOUCH_MAGNIFIER_VERTICAL_OFFSET: Dp = Dp(36.0);
const TOUCH_MAGNIFIER_EDGE_MARGIN: Dp = Dp(8.0);
const TOUCH_LONG_PRESS_DURATION: std::time::Duration = std::time::Duration::from_millis(500);
const TOUCH_SLOP_DP: Dp = Dp(8.0);
const TOUCH_MULTI_TAP_SLOP_DP: Dp = Dp(12.0);
const TOUCH_CARET_TAP_SLOP_DP: Dp = Dp(14.0);
const TOUCH_DOUBLE_TAP_MS: u128 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TouchHandleKind {
    Start,
    End,
    Cursor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ActiveHandleDrag {
    pub(crate) slot: TouchHandleKind,
    pub(crate) fixed_anchor_offset: Option<usize>,
}

#[derive(Clone)]
struct TouchMenuHapticFlag(Arc<AtomicBool>);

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
    fn take(&self) -> bool {
        self.0.swap(false, Ordering::Relaxed)
    }
}

#[derive(PartialEq, Eq)]
struct SystemMenuLease(tessera_platform::TextContextMenuSessionId);

impl Drop for SystemMenuLease {
    fn drop(&mut self) {
        tessera_platform::text_context_menu::unregister_session(self.0);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct NativeMenuActionEnv {
    on_paste: Option<CallbackWith<PasteContent, bool>>,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
    enabled: bool,
    read_only: bool,
}

fn dispatch_native_context_menu_action(
    native_action: tessera_platform::TextContextMenuAction,
    controller: State<TextInputController>,
    touch_ui: State<TouchSelectionUiState>,
    env: NativeMenuActionEnv,
) {
    if !controller.is_alive() || !touch_ui.is_alive() {
        return;
    }
    match native_action {
        tessera_platform::TextContextMenuAction::Copy => {
            apply_menu_action(
                TextFieldMenuAction::Copy,
                controller,
                env.on_paste,
                env.on_change,
                env.input_transform,
                env.enabled,
                env.read_only,
            );
            controller.with_mut(|c| c.collapse_selection_to_end());
            touch_ui.with_mut(|ui| {
                ui.set_handles_visible(false);
                ui.menu_requested = false;
                ui.clipboard_has_text = true;
            });
        }
        tessera_platform::TextContextMenuAction::Cut => {
            apply_menu_action(
                TextFieldMenuAction::Cut,
                controller,
                env.on_paste,
                env.on_change,
                env.input_transform,
                env.enabled,
                env.read_only,
            );
            let updated_text = controller.with(|c| c.text());
            touch_ui.with_mut(|ui| {
                ui.set_handles_visible(false);
                ui.menu_requested = false;
                ui.clipboard_has_text = true;
                ui.last_synced_text = Some(updated_text);
            });
        }
        tessera_platform::TextContextMenuAction::Paste => {
            apply_menu_action(
                TextFieldMenuAction::Paste,
                controller,
                env.on_paste,
                env.on_change,
                env.input_transform,
                env.enabled,
                env.read_only,
            );
            let updated_text = controller.with(|c| c.text());
            touch_ui.with_mut(|ui| {
                ui.set_handles_visible(false);
                ui.menu_requested = false;
                ui.last_synced_text = Some(updated_text);
            });
        }
        tessera_platform::TextContextMenuAction::SelectAll => {
            apply_menu_action(
                TextFieldMenuAction::SelectAll,
                controller,
                env.on_paste,
                env.on_change,
                env.input_transform,
                env.enabled,
                env.read_only,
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
    pub(crate) active_touch_drag_pointer: Option<tessera_ui::PointerId>,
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

#[derive(Clone, PartialEq)]
struct TextFieldSystemMenuSyncDraw {
    session_id: tessera_platform::TextContextMenuSessionId,
    touch_ui: State<TouchSelectionUiState>,
    haptic_flag: TouchMenuHapticFlag,
    menu_policy: TextFieldContextMenu,
    geometry: State<FieldGeometry>,
    controller: State<TextInputController>,
    read_only: bool,
    is_secure: bool,
}

impl DrawModifierNode for TextFieldSystemMenuSyncDraw {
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
        let raw_window_rect = tessera_ui::FloatRect {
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

fn clip_editor_menu_window_rect(
    raw_window_rect: tessera_ui::FloatRect,
    editor_window_bounds: tessera_ui::FloatRect,
    visible_window: Option<tessera_ui::FloatRect>,
    visible_window_observed: bool,
) -> Option<tessera_ui::FloatRect> {
    let visible_clip = if visible_window_observed {
        visible_window
    } else {
        Some(editor_window_bounds)
    };
    visible_clip.and_then(|clip| raw_window_rect.intersection(clip))
}

fn resolve_handle_slot_endpoint(
    slot: TouchHandleKind,
    controller: State<TextInputController>,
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

fn resolve_handle_tip_window(
    slot: TouchHandleKind,
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
    active_drag: Option<ActiveHandleDrag>,
) -> Option<(PxPosition, f32, bool, TouchHandleKind)> {
    let editor_coords = geometry.with(|g| g.editor)?;
    let (rect, visual_kind) = resolve_handle_slot_endpoint(slot, controller, active_drag)?;
    let tip_local_x = rect.x.to_f32();
    let tip_local_y = (rect.y + rect.height).to_f32();
    let editor_w = editor_coords.local_size.width.to_f32();
    let editor_h = editor_coords.local_size.height.to_f32();
    let visible = tip_local_x >= -2.0
        && tip_local_x <= editor_w + 2.0
        && tip_local_y >= 2.0
        && tip_local_y <= editor_h + 4.0;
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
struct TouchHandlePopupPosition {
    kind: TouchHandleKind,
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
    active_drag: Option<ActiveHandleDrag>,
    layout_version: u64,
}

impl PopupPositionPolicy for TouchHandlePopupPosition {
    fn position(&self, input: &PopupPositionInput) -> PxPosition {
        let box_w = TOUCH_HANDLE_BOX_SIZE.to_pixels_f32();
        let Some((tip_window, _, visible, visual_kind)) =
            resolve_handle_tip_window(self.kind, self.controller, self.geometry, self.active_drag)
        else {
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
        let x = match visual_kind {
            TouchHandleKind::Start => tip_window.x - box_w,
            TouchHandleKind::End => tip_window.x,
            TouchHandleKind::Cursor => tip_window.x - box_w * 0.5,
        };
        PxPosition::from_f32_xy(x, tip_window.y)
    }
}

fn resolve_magnifier_target(
    controller: State<TextInputController>,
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
    bounds: tessera_ui::FloatRect,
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
struct TouchMagnifierPopupPosition {
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
    touch_ui: State<TouchSelectionUiState>,
    layout_version: u64,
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
            (
                TOUCH_MAGNIFIER_WIDTH.to_pixels_f32(),
                TOUCH_MAGNIFIER_HEIGHT.to_pixels_f32(),
            ),
            TOUCH_MAGNIFIER_VERTICAL_OFFSET.to_pixels_f32(),
            TOUCH_MAGNIFIER_EDGE_MARGIN.to_pixels_f32(),
        )
    }
}

#[tessera]
fn touch_magnifier_popup(
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
    touch_ui: State<TouchSelectionUiState>,
    read_only: bool,
) {
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let scheme = theme.color_scheme;
    let layout_version = controller.with(|c| c.layout_version());
    popup(TouchMagnifierPopupPosition {
        controller,
        geometry,
        touch_ui,
        layout_version,
    })
    .modal(false)
    .dismiss_on_outside_press(false)
    .dismiss_on_escape(false)
    .dismiss_on_back(false)
    .child(move || {
        let Some((_, focal_local, caret)) =
            resolve_magnifier_target(controller, geometry, touch_ui)
        else {
            return;
        };
        let mag_w = TOUCH_MAGNIFIER_WIDTH.to_pixels_f32();
        let mag_h = TOUCH_MAGNIFIER_HEIGHT.to_pixels_f32();
        let unscaled_size = PxSize::new(
            Px((mag_w / TOUCH_MAGNIFIER_ZOOM).ceil() as i32).max(Px(1)),
            Px((mag_h / TOUCH_MAGNIFIER_ZOOM).ceil() as i32).max(Px(1)),
        );
        let show_caret = !read_only || controller.with(|c| c.has_selection());
        surface()
            .modifier(
                Modifier::new()
                    .size(TOUCH_MAGNIFIER_WIDTH, TOUCH_MAGNIFIER_HEIGHT)
                    .clear_and_set_semantics(SemanticsArgs {
                        hidden: true,
                        ..Default::default()
                    }),
            )
            .shape(Shape::CAPSULE)
            .elevation(Dp(6.0))
            .style(SurfaceStyle::FilledOutlined {
                fill_color: scheme.surface_container_high,
                border_color: scheme.outline_variant,
                border_width: Dp(1.0),
            })
            .clip_content(true)
            .block_input(false)
            .child(move || {
                let caret = caret.clone();
                scaled_box(TOUCH_MAGNIFIER_ZOOM).child(move || {
                    text_magnifier_slice(
                        controller,
                        focal_local,
                        caret.clone(),
                        unscaled_size,
                        show_caret,
                    );
                });
            });
    });
}

async fn touch_handle_drag_detector(
    mut scope: tessera_ui::PointerInputScope,
    kind: TouchHandleKind,
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
    menu_controller: State<MenuController>,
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
    let mut active_pointer: Option<tessera_ui::PointerId> = None;
    let mut fixed_anchor_offset: Option<usize> = None;
    let mut press_start_window = PxPosition::ZERO;
    let mut moved_past_slop = false;
    let mut grab_offset_window = PxPosition::ZERO;
    let mut held_target_window: Option<PxPosition> = None;
    let mut last_frame: Option<tessera_ui::time::Instant> = None;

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
                    let elapsed = last_frame.map_or(std::time::Duration::ZERO, |last| {
                        now.saturating_duration_since(last)
                    });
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
                    let (tip_win, line_h) =
                        resolve_handle_tip_window(kind, controller, geometry, current_drag)
                            .map_or((press_win, 24.0), |(tip, lh, _, _)| (tip, lh));
                    let target_line_center =
                        PxPosition::from_f32_xy(tip_win.x, tip_win.y - line_h * 0.5);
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
                                menu_controller.with_mut(|m| m.close());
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
                                TextFieldDefaults::CONTENT_PADDING,
                                None,
                                true,
                            );
                            menu_controller.with_mut(|m| m.open_at(MenuAnchor::at(anchor)));
                        } else {
                            menu_controller.with_mut(|m| m.close());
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
            let request = field_ime_request(
                geometry,
                controller,
                config.ime_options,
                ComputedData {
                    width: outer.local_size.width,
                    height: outer.local_size.height,
                },
            );
            event.update_ime(request);
        }
    }
}

fn handle_drag_editor_target(
    editor_local: PxPosition,
    editor_size: PxSize,
    controller: State<TextInputController>,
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

#[tessera]
fn touch_selection_handle_popup(
    kind: TouchHandleKind,
    handle_color: Color,
    entrance_progress: f32,
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
    menu_controller: State<MenuController>,
    touch_ui: State<TouchSelectionUiState>,
    pointer_config: FieldPointerConfig,
) {
    let layout_version = controller.with(|c| c.layout_version());
    let active_drag = touch_ui.with(|ui| ui.active_handle_drag);
    popup(TouchHandlePopupPosition {
        kind,
        controller,
        geometry,
        active_drag,
        layout_version,
    })
    .modal(false)
    .dismiss_on_outside_press(false)
    .dismiss_on_escape(false)
    .dismiss_on_back(false)
    .child(move || {
        let active_drag = touch_ui.with(|ui| ui.active_handle_drag);
        let tip_info = resolve_handle_tip_window(kind, controller, geometry, active_drag);
        let visible = tip_info.is_some_and(|(_, _, vis, _)| vis);
        let visual_kind = tip_info.map_or(kind, |(_, _, _, vk)| vk);
        let is_dragging_this = active_drag.is_some_and(|drag| drag.slot == kind);
        let base_modifier = Modifier::new()
            .size(TOUCH_HANDLE_BOX_SIZE, TOUCH_HANDLE_BOX_SIZE)
            .clear_and_set_semantics(SemanticsArgs {
                hidden: true,
                ..Default::default()
            });
        let modifier = if visible || is_dragging_this {
            base_modifier.pointer_input((kind, controller, pointer_config), move |scope| {
                touch_handle_drag_detector(
                    scope,
                    kind,
                    controller,
                    geometry,
                    menu_controller,
                    touch_ui,
                    pointer_config,
                )
            })
        } else {
            base_modifier
        };
        let alignment = match visual_kind {
            TouchHandleKind::Start => Alignment::TopEnd,
            TouchHandleKind::End => Alignment::TopStart,
            TouchHandleKind::Cursor => Alignment::TopCenter,
        };
        let progress = entrance_progress.clamp(0.0, 1.0);
        let visual_color = handle_color.with_alpha(handle_color.a * progress);
        let scale_factor = (0.72 + 0.28 * progress).clamp(0.72, 1.0);
        boxed()
            .modifier(modifier)
            .alignment(alignment)
            .children(move || {
                if !visible {
                    return;
                }
                match visual_kind {
                    TouchHandleKind::Start => {
                        surface()
                            .modifier(Modifier::new().size(
                                Dp(TOUCH_HANDLE_TEARDROP_SIZE.0 * f64::from(scale_factor)),
                                Dp(TOUCH_HANDLE_TEARDROP_SIZE.0 * f64::from(scale_factor)),
                            ))
                            .shape(Shape::RoundedRectangle {
                                top_left: RoundedCorner::Capsule,
                                top_right: RoundedCorner::ZERO,
                                bottom_right: RoundedCorner::Capsule,
                                bottom_left: RoundedCorner::Capsule,
                            })
                            .style(SurfaceStyle::Filled {
                                color: visual_color,
                            })
                            .block_input(false)
                            .child(|| {});
                    }
                    TouchHandleKind::End => {
                        surface()
                            .modifier(Modifier::new().size(
                                Dp(TOUCH_HANDLE_TEARDROP_SIZE.0 * f64::from(scale_factor)),
                                Dp(TOUCH_HANDLE_TEARDROP_SIZE.0 * f64::from(scale_factor)),
                            ))
                            .shape(Shape::RoundedRectangle {
                                top_left: RoundedCorner::ZERO,
                                top_right: RoundedCorner::Capsule,
                                bottom_right: RoundedCorner::Capsule,
                                bottom_left: RoundedCorner::Capsule,
                            })
                            .style(SurfaceStyle::Filled {
                                color: visual_color,
                            })
                            .block_input(false)
                            .child(|| {});
                    }
                    TouchHandleKind::Cursor => {
                        column()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(move || {
                                surface()
                                    .modifier(Modifier::new().size(
                                        TOUCH_HANDLE_CURSOR_STEM_WIDTH,
                                        Dp(TOUCH_HANDLE_CURSOR_STEM_HEIGHT.0
                                            * f64::from(scale_factor)),
                                    ))
                                    .shape(Shape::RECTANGLE)
                                    .style(SurfaceStyle::Filled {
                                        color: visual_color,
                                    })
                                    .block_input(false)
                                    .child(|| {});
                                surface()
                                    .modifier(Modifier::new().size(
                                        Dp(TOUCH_HANDLE_CURSOR_BALL_SIZE.0
                                            * f64::from(scale_factor)),
                                        Dp(TOUCH_HANDLE_CURSOR_BALL_SIZE.0
                                            * f64::from(scale_factor)),
                                    ))
                                    .shape(Shape::Ellipse)
                                    .style(SurfaceStyle::Filled {
                                        color: visual_color,
                                    })
                                    .block_input(false)
                                    .child(|| {});
                            });
                    }
                }
            });
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct FieldPointerConfig {
    pub(crate) enabled: bool,
    pub(crate) read_only: bool,
    pub(crate) ime_options: ResolvedEditorImeOptions,
    pub(crate) menu_enabled: bool,
}

#[derive(Clone, Copy)]
struct PendingHoldGesture {
    pointer_id: tessera_ui::PointerId,
    is_touch: bool,
    tap_count: u32,
    start_local: PxPosition,
    start_window: PxPosition,
    start_time: tessera_ui::time::Instant,
    frame_anchor: Option<tessera_ui::time::Instant>,
    outer_size: PxSize,
}

#[allow(clippy::too_many_arguments)]
async fn text_field_pointer_detector(
    mut scope: tessera_ui::PointerInputScope,
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
    menu_controller: State<MenuController>,
    touch_ui: State<TouchSelectionUiState>,
    haptic_flag: TouchMenuHapticFlag,
    config: FieldPointerConfig,
    nested_scroll: Option<NestedScrollConnection>,
) {
    struct OuterSelectionLease {
        controller: State<TextInputController>,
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
    let mut active_pointer: Option<tessera_ui::PointerId> = None;
    let mut held: Option<PxPosition> = None;
    let mut last_frame: Option<tessera_ui::time::Instant> = None;
    let mut pending_hold: Option<PendingHoldGesture> = None;
    let mut last_touch_tap: Option<(tessera_ui::time::Instant, PxPosition, u32)> = None;
    let mut post_long_press_origin: Option<(tessera_ui::PointerId, PxPosition)> = None;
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
                        if hold.is_touch {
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
                                menu_controller.with_mut(|menu| menu.close());
                                touch_ui.with_mut(|ui| {
                                    ui.set_handles_visible(has_sel || !config.read_only);
                                    // Defer floating context menu presentation until finger release
                                    // so post-long-press word/character dragging shows the magnifier
                                    // cleanly without menu flicker or keyboard transition races.
                                    ui.menu_requested = false;
                                    ui.active_touch_drag_pointer = Some(hold.pointer_id);
                                });
                            }
                        } else if config.menu_enabled {
                            let _ = &haptic_flag;
                            controller.with_mut(|c| c.stop_drag());
                            lease.owns_drag = false;
                            active_pointer = None;
                            held = None;
                            touch_ui.with_mut(|ui| ui.refresh_clipboard_state());
                            if tessera_platform::text_context_menu::is_supported() {
                                touch_ui.with_mut(|ui| {
                                    ui.menu_requested = true;
                                });
                            } else {
                                menu_controller.with_mut(|menu| {
                                    menu.open_at(MenuAnchor::at(hold.start_local))
                                });
                            }
                        }
                        continue;
                    }

                    if let Some((cursor, target)) = edge {
                        let elapsed = last_frame.map_or(std::time::Duration::ZERO, |last| {
                            now.saturating_duration_since(last)
                        });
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
        let mut pending_overscroll_samples: Vec<(tessera_ui::PointerId, bool)> = Vec::new();
        for mut change in event.changes.iter().cloned() {
            let is_touch = change.pointer_id != MOUSE_POINTER_ID;
            match change.content {
                CursorEventContent::Pressed(PressKeyEventType::Left)
                    if config.enabled && inside && !change.is_consumed() =>
                {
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

                        // Defer touch single and multi-taps until release so a tap followed
                        // immediately by a scroll flick never hijacks scrolling into word selection.
                        pending_hold = Some(PendingHoldGesture {
                            pointer_id: change.pointer_id,
                            is_touch: true,
                            tap_count: next_count,
                            start_local: cursor,
                            start_window: window,
                            start_time: change.timestamp,
                            frame_anchor: None,
                            outer_size: event.size,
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
                        pending_hold = config.menu_enabled.then_some(PendingHoldGesture {
                            pointer_id: change.pointer_id,
                            is_touch: false,
                            tap_count: 1,
                            start_local: cursor,
                            start_window: window,
                            start_time: change.timestamp,
                            frame_anchor: None,
                            outer_size: event.size,
                        });
                        touch_ui.with_mut(|ui| {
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
                        if hold.is_touch {
                            touch_ui.with_mut(|ui| {
                                if ui.touch_pressed {
                                    ui.touch_pressed = false;
                                }
                            });
                        }
                    }
                    if let Some((lp_id, lp_win)) = post_long_press_origin
                        && lp_id == change.pointer_id
                        && move_win.is_some_and(|pt| lp_win.distance_to(pt) > touch_slop_px)
                    {
                        post_long_press_origin = None;
                        touch_ui.with_mut(|ui| {
                            ui.active_touch_drag_pointer = Some(change.pointer_id);
                        });
                        menu_controller.with_mut(|m| m.close());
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
                        if hold.is_touch {
                            touch_ui.with_mut(|ui| {
                                if ui.touch_pressed {
                                    ui.touch_pressed = false;
                                }
                            });
                        }
                        if hold.is_touch
                            && change.gesture_state == tessera_ui::GestureState::TapCandidate
                        {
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
                                            TextFieldDefaults::CONTENT_PADDING,
                                            Some(release_local),
                                            true,
                                        );
                                        menu_controller
                                            .with_mut(|m| m.open_at(MenuAnchor::at(anchor)));
                                    } else {
                                        menu_controller.with_mut(|m| m.close());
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
                                    menu_controller.with_mut(|m| m.close());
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
                                                        TextFieldDefaults::CONTENT_PADDING,
                                                        Some(release_local),
                                                        non_empty,
                                                    );
                                                    menu_controller.with_mut(|m| {
                                                        m.open_at(MenuAnchor::at(anchor))
                                                    });
                                                } else {
                                                    menu_controller.with_mut(|m| m.close());
                                                }
                                            }
                                        } else {
                                            touch_ui.with_mut(|ui| {
                                                ui.set_handles_visible(false);
                                                ui.menu_requested = false;
                                                ui.active_touch_drag_pointer = None;
                                            });
                                            menu_controller.with_mut(|m| m.close());
                                        }
                                    } else {
                                        touch_ui.with_mut(|ui| {
                                            ui.set_handles_visible(non_empty && was_focused);
                                            ui.menu_requested = false;
                                            ui.active_touch_drag_pointer = None;
                                        });
                                        menu_controller.with_mut(|m| m.close());
                                    }
                                }
                                let _ = hold.outer_size;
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
                                    TextFieldDefaults::CONTENT_PADDING,
                                    cursor_pos,
                                    can_show_handles,
                                );
                                menu_controller.with_mut(|m| m.open_at(MenuAnchor::at(anchor)));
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
                        if hold.is_touch {
                            touch_ui.with_mut(|ui| {
                                if ui.touch_pressed {
                                    ui.touch_pressed = false;
                                }
                            });
                        }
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
                        if hold.is_touch {
                            touch_ui.with_mut(|ui| {
                                if ui.touch_pressed {
                                    ui.touch_pressed = false;
                                }
                            });
                        }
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
            let request = field_ime_request(
                geometry,
                controller,
                config.ime_options,
                ComputedData {
                    width: event.size.width,
                    height: event.size.height,
                },
            );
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutlineSliceKind {
    Bottom,
    TopLeft,
    TopRight,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct OutlineSliceLayout {
    kind: OutlineSliceKind,
}

impl tessera_ui::LayoutPolicy for OutlineSliceLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let Some(child) = input.children().first().copied() else {
            return Ok(LayoutResult::default());
        };
        let width_axis = input.parent_constraint().width();
        let height_axis = input.parent_constraint().height();
        let clip_width = width_axis.resolve_min();
        let clip_height = height_axis.resolve_min();
        let full_width = width_axis.resolve_max().unwrap_or(clip_width);
        let full_height = height_axis.resolve_max().unwrap_or(clip_height);
        let origin = match self.kind {
            OutlineSliceKind::Bottom => PxPosition::new(Px::ZERO, full_height - clip_height),
            OutlineSliceKind::TopLeft => PxPosition::ZERO,
            OutlineSliceKind::TopRight => PxPosition::new(full_width - clip_width, Px::ZERO),
        };
        child.measure(input, &Constraint::exact(full_width, full_height))?;
        let mut result = LayoutResult::new(ComputedData {
            width: clip_width.max(Px::ZERO),
            height: clip_height.max(Px::ZERO),
        });
        result.place_child(child, PxPosition::from_f32_xy(-origin.x, -origin.y));
        Ok(result)
    }
}

#[tessera]
fn outline_slice(kind: OutlineSliceKind, color: Color, width: Dp, shape: Shape) {
    tessera_ui::layout::layout(OutlineSliceLayout { kind })
        .modifier(Modifier::new().clip_shape(Shape::RECTANGLE))
        .child(move || {
            surface()
                .style(SurfaceStyle::Outlined { color, width })
                .shape(shape)
                .block_input(false);
        });
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct LabelFloatMotion {
    scalar: Scalar,
    target: bool,
}

impl LabelFloatMotion {
    fn settled(floating: bool) -> Self {
        let value = if floating { 1.0 } else { 0.0 };
        Self {
            scalar: Scalar::new(value),
            target: floating,
        }
    }

    fn snap(&mut self, floating: bool) {
        *self = Self::settled(floating);
    }

    fn value(&self) -> f32 {
        self.scalar.value as f32
    }
}

impl Motion for LabelFloatMotion {
    type Target = bool;

    fn is_settled_at(&self, floating: &bool) -> bool {
        let target = if *floating { 1.0 } else { 0.0 };
        !self.scalar.is_animating() && self.target == *floating && self.scalar.value == target
    }

    fn retarget(&mut self, floating: bool, now: Instant) {
        self.advance(now);
        self.target = floating;
        let target = if floating { 1.0 } else { 0.0 };
        self.scalar.retarget(target, Spec::StandardSpatial, now);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.scalar.advance(now);
        self.scalar.is_animating()
    }
}

fn interpolate_label_style(theme: &MaterialTheme, progress: f32) -> (TextStyle, Dp) {
    let floating = label_floating_text_style(theme);
    let floating_lh = floating
        .line_height
        .unwrap_or(Dp(floating.font_size.0 * 1.2));
    let t = progress.clamp(0.0, 1.0);
    if t >= 1.0 {
        return (
            TextStyle {
                line_height: Some(floating_lh),
                ..floating
            },
            floating_lh,
        );
    }
    let resting = label_resting_text_style(theme);
    let resting_lh = resting.line_height.unwrap_or(Dp(resting.font_size.0 * 1.2));
    if t <= 0.0 {
        return (
            TextStyle {
                line_height: Some(resting_lh),
                ..resting
            },
            resting_lh,
        );
    }
    let font_size =
        Dp(resting.font_size.0 + (floating.font_size.0 - resting.font_size.0) * f64::from(t));
    let line_height = Dp(resting_lh.0 + (floating_lh.0 - resting_lh.0) * f64::from(t));
    (
        TextStyle {
            font_size,
            line_height: Some(line_height),
            ..floating
        },
        line_height,
    )
}

#[derive(Clone, Copy, PartialEq)]
struct OutlinedFieldStackLayout {
    has_floating_label: bool,
    notch_progress: f32,
    has_border: bool,
    horizontal_padding: Dp,
    border_width: Dp,
    label_offset: PxPosition,
}

impl tessera_ui::LayoutPolicy for OutlinedFieldStackLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let children = input.children();
        let Some(&body) = children.first() else {
            return Ok(LayoutResult::default());
        };
        let parent_constraint = *input.parent_constraint().as_ref();
        if input.is_intrinsic() {
            let intrinsic = body.probe_intrinsic(input, &parent_constraint)?;
            return Ok(LayoutResult::new(intrinsic.size()));
        }

        let body_measured = body.measure(input, &parent_constraint)?;
        let size = PxSize::new(body_measured.width, body_measured.height);
        let mut result = LayoutResult::new(body_measured.size());
        result.place_child(body, PxPosition::ZERO);

        let mut next_index = 1usize;
        let mut label_width = Px::ZERO;
        if self.has_floating_label
            && let Some(&label_child) = children.get(next_index)
        {
            next_index += 1;
            let label_constraint = input.parent_constraint().without_min();
            let measured_label = label_child.measure(input, &label_constraint)?;
            label_width = measured_label.width;
            result.place_child(label_child, self.label_offset);
        }

        if self.has_border {
            let notch_padding = TextFieldDefaults::OUTLINED_LABEL_PADDING.to_px().0;
            let pad_px = self.horizontal_padding.to_px().0;
            let notch_t = self.notch_progress.clamp(0.0, 1.0);
            let (left, right) = if self.has_floating_label && notch_t >= 1.0 {
                let left = Px((pad_px - notch_padding).clamp(0, size.width.0));
                let right =
                    Px((pad_px + label_width.0 + notch_padding).clamp(left.0, size.width.0));
                (left, right)
            } else if self.has_floating_label && notch_t > 0.0 {
                let target_left = (pad_px - notch_padding).clamp(0, size.width.0) as f32;
                let target_right = (pad_px + label_width.0 + notch_padding)
                    .clamp(target_left as i32, size.width.0)
                    as f32;
                let center = (target_left + target_right) * 0.5;
                let half = (target_right - target_left) * 0.5 * notch_t;
                let left = Px(((center - half).round() as i32).clamp(0, size.width.0));
                let right = Px(((center + half).round() as i32).clamp(left.0, size.width.0));
                (left, right)
            } else {
                (size.width, size.width)
            };
            let band = Px((self.border_width.to_pixels_f32().ceil() as i32 + 1).min(size.height.0));
            let slices = [
                (
                    PxPosition::new(Px::ZERO, band),
                    PxSize::new(size.width, Px((size.height.0 - band.0).max(0))),
                ),
                (PxPosition::ZERO, PxSize::new(left, band)),
                (
                    PxPosition::new(right, Px::ZERO),
                    PxSize::new(Px((size.width.0 - right.0).max(0)), band),
                ),
            ];
            for (slice_child, (position, clip_size)) in
                children[next_index..].iter().copied().zip(slices)
            {
                if clip_size.width <= Px::ZERO || clip_size.height <= Px::ZERO {
                    continue;
                }
                let slice_constraint = Constraint::new(
                    AxisConstraint::new(clip_size.width, Some(size.width)),
                    AxisConstraint::new(clip_size.height, Some(size.height)),
                );
                slice_child.measure(input, &slice_constraint)?;
                result.place_child(slice_child, position);
            }
        }

        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct FieldContentData {
    args: TextFieldProps,
    editor: TextInputProps,
    theme: MaterialTheme,
    focused: bool,
    empty: bool,
    float_progress: f32,
    label_color: Color,
    indicator_baseline_color: Color,
    indicator_color: Color,
    indicator_thickness: Dp,
    indicator_expand: f32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FieldBodyHeight {
    min_body_height: Option<Px>,
    max_body_height: Option<Px>,
}

impl tessera_ui::LayoutPolicy for FieldBodyHeight {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let Some(child) = input.children().first().copied() else {
            return Ok(LayoutResult::default());
        };
        let axis = input.parent_constraint().height();
        let height = match axis.resolve_max() {
            Some(height) if height == axis.resolve_min() => height,
            _ => {
                let natural =
                    Constraint::new(input.parent_constraint().width(), AxisConstraint::NONE);
                let mut target = child.probe_intrinsic(input, &natural)?.height;
                if let Some(min_h) = self.min_body_height {
                    target = target.max(min_h);
                }
                if let Some(max_h) = self.max_body_height {
                    target = target.min(max_h);
                }
                axis.clamp(target)
            }
        };
        let constraints = Constraint::new(
            input.parent_constraint().width(),
            AxisConstraint::exact(height),
        );
        let measured = child.measure(input, &constraints)?;
        let mut result = LayoutResult::new(measured.size());
        result.place_child(child, PxPosition::ZERO);
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct FieldDecorationLayout {
    single_line: bool,
    line_height: Px,
}

impl tessera_ui::LayoutPolicy for FieldDecorationLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let Some(child) = input.children().first().copied() else {
            return Ok(LayoutResult::default());
        };
        let constraints = if self.single_line {
            Constraint::new(
                AxisConstraint::NONE,
                AxisConstraint::exact(self.line_height),
            )
        } else {
            input.parent_constraint().without_min()
        };
        let measured = child.measure(input, &constraints)?;
        let width = input.parent_constraint().width().clamp(measured.width);
        let height = input.parent_constraint().height().clamp(measured.height);
        let mut result = LayoutResult::new(ComputedData { width, height });
        let y = if self.single_line {
            (height - measured.height) / 2
        } else {
            Px::ZERO
        };
        result.place_child(child, PxPosition::new(Px::ZERO, y));
        Ok(result)
    }
}

#[tessera]
fn field_decoration(content: String, color: Color, style: TextStyle, single_line: bool) {
    let modifier = if single_line {
        Modifier::new().clip_to_bounds()
    } else {
        Modifier::new()
    };
    tessera_ui::layout::layout(FieldDecorationLayout {
        single_line,
        line_height: style
            .line_height
            .unwrap_or(Dp(style.font_size.0 * 1.2))
            .to_px(),
    })
    .modifier(modifier)
    .child(move || {
        text(content.clone()).color(color).style(style);
    });
}

fn blend_touch_press_overlay(base: Color, overlay: Color, alpha: f32) -> Color {
    let src_a = (overlay.a * alpha).clamp(0.0, 1.0);
    if src_a <= 0.0 {
        return base;
    }
    let out_a = src_a + base.a * (1.0 - src_a);
    if out_a <= f32::EPSILON {
        return Color::TRANSPARENT;
    }
    Color::new(
        (overlay.r * src_a + base.r * base.a * (1.0 - src_a)) / out_a,
        (overlay.g * src_a + base.g * base.a * (1.0 - src_a)) / out_a,
        (overlay.b * src_a + base.b * base.a * (1.0 - src_a)) / out_a,
        out_a,
    )
}

#[derive(Clone, Copy, PartialEq)]
struct FieldChromeTarget {
    border_color: Color,
    border_width: f64,
    label_color: Color,
    indicator_baseline_color: Color,
    indicator_color: Color,
    indicator_thickness: f64,
    indicator_expand: f64,
}

#[derive(Clone, Copy, PartialEq)]
struct FieldChromeMotion {
    border_color: ColorMotion,
    border_width: Scalar,
    label_color: ColorMotion,
    indicator_baseline_color: ColorMotion,
    indicator_color: ColorMotion,
    indicator_thickness: Scalar,
    indicator_expand: Scalar,
    target: FieldChromeTarget,
}

impl FieldChromeMotion {
    fn new(target: FieldChromeTarget) -> Self {
        Self {
            border_color: ColorMotion::new(target.border_color),
            border_width: Scalar::new(target.border_width),
            label_color: ColorMotion::new(target.label_color),
            indicator_baseline_color: ColorMotion::new(target.indicator_baseline_color),
            indicator_color: ColorMotion::new(target.indicator_color),
            indicator_thickness: Scalar::new(target.indicator_thickness),
            indicator_expand: Scalar::new(target.indicator_expand),
            target,
        }
    }

    fn snap(&mut self, target: FieldChromeTarget) {
        *self = Self::new(target);
    }
}

impl Motion for FieldChromeMotion {
    type Target = FieldChromeTarget;

    fn is_settled_at(&self, target: &FieldChromeTarget) -> bool {
        !self.border_color.is_animating()
            && !self.border_width.is_animating()
            && !self.label_color.is_animating()
            && !self.indicator_baseline_color.is_animating()
            && !self.indicator_color.is_animating()
            && !self.indicator_thickness.is_animating()
            && !self.indicator_expand.is_animating()
            && self.target == *target
            && self.border_color.value() == target.border_color
            && self.border_width.value == target.border_width
            && self.label_color.value() == target.label_color
            && self.indicator_baseline_color.value() == target.indicator_baseline_color
            && self.indicator_color.value() == target.indicator_color
            && self.indicator_thickness.value == target.indicator_thickness
            && self.indicator_expand.value == target.indicator_expand
    }

    fn retarget(&mut self, target: FieldChromeTarget, now: Instant) {
        self.advance(now);
        self.target = target;
        self.border_color
            .retarget(target.border_color, Spec::FastEffects, now, false);
        self.border_width
            .retarget(target.border_width, Spec::FastEffects, now);
        self.label_color
            .retarget(target.label_color, Spec::FastEffects, now, false);
        self.indicator_baseline_color.retarget(
            target.indicator_baseline_color,
            Spec::FastEffects,
            now,
            false,
        );
        self.indicator_color
            .retarget(target.indicator_color, Spec::FastEffects, now, false);
        self.indicator_thickness
            .retarget(target.indicator_thickness, Spec::FastEffects, now);
        self.indicator_expand
            .retarget(target.indicator_expand, Spec::FastSpatial, now);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.border_color.advance(now);
        self.border_width.advance(now);
        self.label_color.advance(now);
        self.indicator_baseline_color.advance(now);
        self.indicator_color.advance(now);
        self.indicator_thickness.advance(now);
        self.indicator_expand.advance(now);
        self.border_color.is_animating()
            || self.border_width.is_animating()
            || self.label_color.is_animating()
            || self.indicator_baseline_color.is_animating()
            || self.indicator_color.is_animating()
            || self.indicator_thickness.is_animating()
            || self.indicator_expand.is_animating()
    }
}

#[tessera]
fn text_field_content(
    args: Option<TextFieldProps>,
    controller: Option<State<TextInputController>>,
    editor: Option<TextInputProps>,
    geometry: Option<State<FieldGeometry>>,
    touch_ui: Option<State<TouchSelectionUiState>>,
) {
    let args = args.expect("text_field_content requires args");
    let controller = controller.expect("text_field_content requires controller");
    let editor = editor.expect("text_field_content requires editor");
    let geometry = geometry.expect("text_field_content requires geometry");
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let focused = visual_focus(&editor, controller);
    let empty = editor_content_len(&controller) == 0;
    let surface_args = create_surface_args(&editor, &controller, &theme.color_scheme);
    let target_border = match surface_args.style {
        SurfaceStyle::FilledOutlined {
            border_color,
            border_width,
            ..
        } => Some((border_color, border_width)),
        SurfaceStyle::Outlined { color, width } => Some((color, width)),
        _ => None,
    };
    let touch_pressed = args.enabled
        && args.presentation_state.is_none()
        && touch_ui.is_some_and(|ui| ui.with(|state| state.touch_pressed));
    let apply_press = |fill: Color| {
        if touch_pressed {
            blend_touch_press_overlay(fill, theme.color_scheme.on_surface, MaterialAlpha::PRESSED)
        } else {
            fill
        }
    };
    let surface_style = match surface_args.style {
        SurfaceStyle::FilledOutlined { fill_color, .. } => SurfaceStyle::Filled {
            color: apply_press(fill_color),
        },
        SurfaceStyle::Outlined { .. } => SurfaceStyle::Filled {
            color: apply_press(Color::TRANSPARENT),
        },
        SurfaceStyle::Filled { color } => SurfaceStyle::Filled {
            color: apply_press(color),
        },
    };
    let color = args.text_color.unwrap_or(if args.enabled {
        theme.color_scheme.on_surface
    } else {
        theme
            .color_scheme
            .on_surface
            .with_alpha(DISABLED_CONTENT_ALPHA)
    });
    let outlined = resolve_border_width(&args, focused).0 > 0.0;
    let floating = args.label.is_some() && (focused || !empty);
    let has_presentation_override = args.presentation_state.is_some();
    let was_presentation_override = remember(|| has_presentation_override);
    let float_motion = remember(|| LabelFloatMotion::settled(floating));
    let snap_chrome = !args.enabled || has_presentation_override || was_presentation_override.get();
    if args.label.is_none() || snap_chrome {
        if !float_motion.with(|m| m.is_settled_at(&floating)) {
            float_motion.with_mut(|m| m.snap(floating));
        }
    } else {
        launch(floating, animate_to(float_motion, floating));
    }
    let target_label_color =
        resolve_label_color(&theme.color_scheme, focused, args.is_error, args.enabled);
    let (target_indicator_baseline_color, _) =
        resolve_indicator_style(&theme.color_scheme, false, args.is_error, args.enabled);
    let (target_indicator_color, target_indicator_thickness) =
        resolve_indicator_style(&theme.color_scheme, focused, args.is_error, args.enabled);
    let chrome_target = FieldChromeTarget {
        border_color: target_border
            .map_or(theme.color_scheme.outline.with_alpha(0.0), |(color, _)| {
                color
            }),
        border_width: target_border.map_or(0.0, |(_, width)| width.0),
        label_color: target_label_color,
        indicator_baseline_color: target_indicator_baseline_color,
        indicator_color: target_indicator_color,
        indicator_thickness: target_indicator_thickness.0,
        indicator_expand: if focused && args.enabled { 1.0 } else { 0.0 },
    };
    let chrome_motion = remember(|| FieldChromeMotion::new(chrome_target));
    if snap_chrome {
        if !chrome_motion.with(|m| m.is_settled_at(&chrome_target)) {
            chrome_motion.with_mut(|m| m.snap(chrome_target));
        }
    } else {
        launch(chrome_target, animate_to(chrome_motion, chrome_target));
    }
    if was_presentation_override.get() != has_presentation_override {
        was_presentation_override.set(has_presentation_override);
    }
    let chrome = chrome_motion.get();
    let border = target_border.map(|_| {
        (
            chrome.border_color.value(),
            Dp(chrome.border_width.value.max(0.0)),
        )
    });
    let label_color = chrome.label_color.value();
    let indicator_baseline_color = chrome.indicator_baseline_color.value();
    let indicator_color = chrome.indicator_color.value();
    let indicator_thickness = Dp(chrome.indicator_thickness.value.max(0.0));
    let indicator_expand = chrome.indicator_expand.value.clamp(0.0, 1.0) as f32;
    let float_progress = if args.label.is_some() {
        float_motion.with(LabelFloatMotion::value)
    } else {
        0.0
    };
    let show_animated_label = floating || float_progress > 0.0;
    let horizontal_padding = args.horizontal_padding.unwrap_or(args.padding);
    let icon_inset = Dp(36.0 + TextFieldDefaults::ICON_TEXT_PADDING.0);
    let left_inset = if args.leading_icon.is_some() {
        icon_inset
    } else {
        horizontal_padding
    };
    let (animated_label_style, _) = interpolate_label_style(&theme, float_progress);
    let settled_floating_style = label_floating_text_style(&theme);
    let settled_floating_lh = settled_floating_style
        .line_height
        .unwrap_or(Dp(settled_floating_style.font_size.0 * 1.2));
    let floating_outlined_label = (outlined && show_animated_label)
        .then(|| args.label.clone())
        .flatten();
    let outlined_label_offset = if float_progress >= 1.0 {
        PxPosition::new(
            horizontal_padding.into(),
            Dp(-settled_floating_lh.0 * 0.5).into(),
        )
    } else {
        let rest_pos = PxPosition::new(left_inset.into(), args.padding.into());
        let float_pos = PxPosition::new(
            horizontal_padding.into(),
            Dp(-settled_floating_lh.0 * 0.5).into(),
        );
        PxPosition::from_f32_xy(
            rest_pos.x + (float_pos.x - rest_pos.x) * float_progress,
            rest_pos.y + (float_pos.y - rest_pos.y) * float_progress,
        )
    };
    let notch_progress = if float_progress >= 1.0 {
        1.0
    } else if float_progress <= 0.2 {
        0.0
    } else {
        ((float_progress - 0.2) / 0.8).clamp(0.0, 1.0)
    };
    let shape = args.shape;
    let next = FieldContentData {
        args: args.clone(),
        editor,
        theme,
        focused,
        empty,
        float_progress,
        label_color,
        indicator_baseline_color,
        indicator_color,
        indicator_thickness,
        indicator_expand,
    };
    let data = remember(|| next.clone());
    if data.with(|current| current != &next) {
        data.set(next);
    }
    surface()
        .style(surface_style)
        .shape(surface_args.shape)
        .block_input(!args.enabled)
        .propagate_min_constraints(args.line_limit == TextFieldLineLimit::MultiLine)
        .modifier(surface_args.modifier)
        .content_color(color)
        .child(move || {
            let has_floating_label = floating_outlined_label.is_some();
            let border_width = border.map_or(Dp::ZERO, |(_, width)| width);
            layout(OutlinedFieldStackLayout {
                has_floating_label,
                notch_progress,
                has_border: border.is_some(),
                horizontal_padding,
                border_width,
                label_offset: outlined_label_offset,
            })
            .child(move || {
                text_field_body(data, controller, geometry);
                if let Some(label_text) = floating_outlined_label.clone() {
                    text(label_text)
                        .color(label_color)
                        .style(animated_label_style);
                }
                if let Some((border_color, width)) = border {
                    for kind in [
                        OutlineSliceKind::Bottom,
                        OutlineSliceKind::TopLeft,
                        OutlineSliceKind::TopRight,
                    ] {
                        outline_slice(kind, border_color, width, shape);
                    }
                }
            });
        });
}

#[tessera]
fn text_field_body(
    data: State<FieldContentData>,
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
) {
    let FieldContentData {
        args,
        editor: _,
        theme,
        focused,
        empty,
        float_progress,
        ..
    } = data.get();
    let outlined = resolve_border_width(&args, focused).0 > 0.0;
    let floating = args.label.is_some() && (focused || !empty);
    let show_animated_label = floating || float_progress > 0.0;
    let affix_alpha = if args.label.is_some() {
        ((float_progress - 0.35) / 0.65).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let affixes = args.label.is_none() || affix_alpha > 0.0;
    let padding = args.padding;
    let horizontal_padding = args.horizontal_padding.unwrap_or(padding);
    let icon_inset = Dp(36.0 + TextFieldDefaults::ICON_TEXT_PADDING.0);
    let left = if args.leading_icon.is_some() {
        icon_inset
    } else {
        horizontal_padding
    };
    let right = if args.trailing_icon.is_some() {
        icon_inset
    } else {
        horizontal_padding
    };
    let settled_floating_style = label_floating_text_style(&theme);
    let settled_line_height = settled_floating_style
        .line_height
        .unwrap_or(Dp(settled_floating_style.font_size.0 * 1.2));
    let floating_top = Dp(padding
        .0
        .max(TextFieldDefaults::FLOATING_LABEL_Y_OFFSET.0 + settled_line_height.0));
    let top = if !outlined {
        if floating || float_progress >= 1.0 {
            floating_top
        } else if float_progress > 0.0 {
            Dp(padding.0 + (floating_top.0 - padding.0) * f64::from(float_progress))
        } else {
            padding
        }
    } else {
        padding
    };
    let (animated_label_style, _) = interpolate_label_style(&theme, float_progress);
    let bottom = Dp((padding.0 * 2.0 - top.0).max(0.0));
    let decoration = if args.enabled {
        theme.color_scheme.on_surface_variant
    } else {
        theme
            .color_scheme
            .on_surface
            .with_alpha(DISABLED_CONTENT_ALPHA)
    };
    let (min_lines, max_lines) = resolve_multiline_line_bounds(
        matches!(args.line_limit, TextFieldLineLimit::SingleLine),
        args.min_lines,
        args.max_lines,
    );
    let editor_line_height_px = controller.with(|c| c.line_height());
    let vertical_padding_px = top.to_px() + bottom.to_px();
    let min_body_height =
        min_lines.map(|count| vertical_padding_px + editor_line_height_px * (count as i32));
    let max_body_height =
        max_lines.map(|count| vertical_padding_px + editor_line_height_px * (count as i32));
    tessera_ui::layout::layout(FieldBodyHeight {
        min_body_height,
        max_body_height,
    })
    .child(move || {
        boxed().children(move || {
            row()
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .fill_max_height()
                        .padding(Padding::new(left, top, right, bottom)),
                )
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    let prefix = data.with(|d| d.args.prefix);
                    if affixes && let Some(prefix) = prefix {
                        visual_layer().opacity(affix_alpha).child(move || {
                            text_field_slot(prefix, decoration);
                        });
                        spacer().modifier(
                            Modifier::new().width(TextFieldDefaults::PREFIX_SUFFIX_PADDING),
                        );
                    }
                    boxed()
                        .modifier(Modifier::new().weight(1.0))
                        .children(move || {
                            let FieldContentData {
                                args,
                                mut editor,
                                theme,
                                focused,
                                empty,
                                float_progress,
                                label_color,
                                ..
                            } = data.get();
                            editor.field_geometry = Some(geometry);
                            editor.modifier = Modifier::new().fill_max_size();
                            editor.padding = Dp::ZERO;
                            editor.border_width = Dp::ZERO;
                            editor.focus_border_width = Some(Dp::ZERO);
                            text_input_core(editor, controller);
                            let floating = args.label.is_some() && (focused || !empty);
                            let show_animated_label = floating || float_progress > 0.0;
                            if empty
                                && (args.label.is_none() || floating)
                                && let Some(placeholder) = args.placeholder
                            {
                                let base_color =
                                    resolve_placeholder_color(&theme.color_scheme, args.enabled);
                                let placeholder_color = if args.label.is_some() {
                                    base_color.with_alpha(base_color.a * float_progress)
                                } else {
                                    base_color
                                };
                                field_decoration(
                                    placeholder,
                                    placeholder_color,
                                    placeholder_text_style(
                                        &theme,
                                        args.font_size,
                                        args.line_height,
                                    ),
                                    matches!(args.line_limit, TextFieldLineLimit::SingleLine),
                                );
                            }
                            if !show_animated_label && let Some(label) = args.label {
                                field_decoration(
                                    label,
                                    label_color,
                                    label_resting_text_style(&theme),
                                    true,
                                );
                            }
                        });
                    let suffix = data.with(|d| d.args.suffix);
                    if affixes && let Some(suffix) = suffix {
                        spacer().modifier(
                            Modifier::new().width(TextFieldDefaults::PREFIX_SUFFIX_PADDING),
                        );
                        visual_layer().opacity(affix_alpha).child(move || {
                            text_field_slot(suffix, decoration);
                        });
                    }
                });
            let FieldContentData {
                args,
                theme,
                float_progress,
                label_color,
                indicator_baseline_color,
                indicator_color,
                indicator_thickness,
                indicator_expand,
                ..
            } = data.get();
            if let Some(content) = args.leading_icon {
                boxed()
                    .modifier(
                        Modifier::new()
                            .align(Alignment::CenterStart)
                            .width(Dp(48.0))
                            .fill_max_height(),
                    )
                    .alignment(Alignment::Center)
                    .children(move || {
                        text_field_slot(content, decoration);
                    });
            }
            if let Some(content) = args.trailing_icon {
                let color = if args.is_error && args.enabled {
                    theme.color_scheme.error
                } else {
                    decoration
                };
                boxed()
                    .modifier(
                        Modifier::new()
                            .align(Alignment::CenterEnd)
                            .width(Dp(48.0))
                            .fill_max_height(),
                    )
                    .alignment(Alignment::Center)
                    .children(move || {
                        text_field_slot(content, color);
                    });
            }
            if show_animated_label
                && !outlined
                && let Some(label) = args.label.clone()
            {
                let label_y = if float_progress >= 1.0 {
                    TextFieldDefaults::FLOATING_LABEL_Y_OFFSET
                } else {
                    Dp(padding.0
                        + (TextFieldDefaults::FLOATING_LABEL_Y_OFFSET.0 - padding.0)
                            * f64::from(float_progress))
                };
                text(label)
                    .style(animated_label_style)
                    .color(label_color)
                    .modifier(Modifier::new().offset(left, label_y));
            }
            if args.show_indicator && !outlined {
                boxed()
                    .alignment(Alignment::BottomCenter)
                    .modifier(
                        Modifier::new()
                            .align(Alignment::BottomStart)
                            .fill_max_width(),
                    )
                    .children(move || {
                        horizontal_divider()
                            .thickness(TextFieldDefaults::INDICATOR_THICKNESS)
                            .color(indicator_baseline_color);
                        if indicator_expand > 0.01 {
                            visual_layer()
                                .scale_x(indicator_expand.clamp(0.01, 1.0))
                                .pivot([0.5, 1.0])
                                .child(move || {
                                    horizontal_divider()
                                        .thickness(indicator_thickness)
                                        .color(indicator_color);
                                });
                        }
                    });
            }
        });
    });
}

fn resolve_supporting_text_color(
    scheme: &MaterialColorScheme,
    is_error: bool,
    enabled: bool,
) -> Color {
    if !enabled {
        return scheme.on_surface.with_alpha(DISABLED_CONTENT_ALPHA);
    }
    if is_error {
        return scheme.error;
    }
    scheme.on_surface_variant
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct TextFieldWithSupportingLayout;

impl tessera_ui::LayoutPolicy for TextFieldWithSupportingLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let children = input.children();
        let Some(&container) = children.first() else {
            return Ok(LayoutResult::default());
        };
        let parent = *input.parent_constraint().as_ref();
        if input.is_intrinsic() {
            let container_size = container.probe_intrinsic(input, &parent)?;
            let mut total_height = container_size.height;
            if let Some(&supporting) = children.get(1) {
                let supporting_constraint = Constraint::new(
                    AxisConstraint::exact(container_size.width),
                    AxisConstraint::NONE,
                );
                total_height += supporting
                    .probe_intrinsic(input, &supporting_constraint)?
                    .height;
            }
            return Ok(LayoutResult::new(ComputedData {
                width: container_size.width,
                height: parent.height.clamp(total_height),
            }));
        }

        let container_constraint = Constraint::new(parent.width, parent.height.without_min());
        let container_measured = container.measure(input, &container_constraint)?;
        let mut result = LayoutResult::default();
        result.place_child(container, PxPosition::ZERO);
        let mut total_height = container_measured.height;
        if let Some(&supporting) = children.get(1) {
            let supporting_constraint = Constraint::new(
                AxisConstraint::exact(container_measured.width),
                AxisConstraint::NONE,
            );
            let supporting_measured = supporting.measure(input, &supporting_constraint)?;
            result.place_child(supporting, PxPosition::new(Px::ZERO, total_height));
            total_height += supporting_measured.height;
        }
        result.size = ComputedData {
            width: container_measured.width,
            height: parent.height.clamp(total_height),
        };
        Ok(result)
    }
}

#[allow(clippy::too_many_arguments)]
#[tessera]
pub(crate) fn editor_touch_portal(
    enabled: bool,
    read_only: bool,
    handle_color: Color,
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
    menu_controller: State<MenuController>,
    menu_policy: TextFieldContextMenu,
    touch_ui: State<TouchSelectionUiState>,
    pointer_config: FieldPointerConfig,
    on_change: CallbackWith<String, String>,
    on_paste: Option<CallbackWith<PasteContent, bool>>,
    input_transform: Option<CallbackWith<String, String>>,
    content: RenderSlot,
) {
    if menu_policy.enabled {
        menu_anchor()
            .placement(MenuPlacement::BelowStart)
            .offset([Dp(0.0), Dp(4.0)])
            // Keep the editor as the active focus/IME client while its
            // context menu is open. The menu dismisses on outside press.
            .focus_on_open(false)
            .controller(menu_controller)
            .anchor_content_shared(content)
            .menu_content(move |menu| {
                text_field_menu_content(CallbackWith::new(move |action| {
                    apply_editor_menu_action(
                        action,
                        controller,
                        Some(touch_ui),
                        on_paste,
                        on_change,
                        input_transform,
                        enabled,
                        read_only,
                    );
                }))
                .scope(menu)
                .controller(controller)
                .touch_ui(touch_ui)
                .menu(menu_policy);
            });
    } else {
        content.render();
    }

    let is_focused = controller.with(|c| c.focus_handler().is_focused());
    let (
        handles_visible,
        entrance_epoch,
        cursor_epoch,
        is_dragging_handle,
        menu_requested,
        mag_active,
    ) = touch_ui.with(|ui| {
        (
            ui.handles_visible,
            ui.handle_entrance_epoch,
            ui.cursor_handle_epoch,
            ui.active_handle_drag.is_some(),
            ui.menu_requested,
            ui.is_magnifier_active(),
        )
    });
    let menu_open = menu_controller.with(MenuController::is_open);
    let was_menu_open = remember(|| false);
    let handle_layer_epoch = remember(|| 0_u64);
    if menu_open != was_menu_open.get() {
        was_menu_open.set(menu_open);
        if menu_open && !is_dragging_handle {
            handle_layer_epoch.with_mut(|e| *e = e.wrapping_add(1));
        }
    }
    let show_handles = enabled && handles_visible && is_focused;
    let entrance = remember(|| (0_u64, 1.0_f32));
    if show_handles && entrance_epoch != 0 {
        tessera_ui::launch(entrance_epoch, async move {
            let mut start_time: Option<tessera_ui::time::Instant> = None;
            loop {
                let done = tessera_ui::with_frame_time(|now| {
                    let start = *start_time.get_or_insert(now);
                    let elapsed = now.saturating_duration_since(start);
                    if elapsed >= TOUCH_HANDLE_ENTRANCE_DURATION {
                        entrance.set_if_changed((entrance_epoch, 1.0));
                        true
                    } else {
                        let p = (elapsed.as_secs_f32()
                            / TOUCH_HANDLE_ENTRANCE_DURATION.as_secs_f32())
                        .clamp(0.0, 1.0);
                        entrance.set_if_changed((entrance_epoch, crate::animation::easing(p)));
                        false
                    }
                })
                .await;
                if done {
                    break;
                }
            }
        });
    }
    let entrance_progress = entrance.with(|&(ep, val)| {
        if ep == entrance_epoch && entrance_epoch != 0 {
            val
        } else {
            1.0
        }
    });

    if show_handles {
        let has_selection = controller.with(|c| c.has_selection());
        if has_selection {
            tessera_ui::key(handle_layer_epoch.get(), || {
                touch_selection_handle_popup(
                    TouchHandleKind::Start,
                    handle_color,
                    entrance_progress,
                    controller,
                    geometry,
                    menu_controller,
                    touch_ui,
                    pointer_config,
                );
                touch_selection_handle_popup(
                    TouchHandleKind::End,
                    handle_color,
                    entrance_progress,
                    controller,
                    geometry,
                    menu_controller,
                    touch_ui,
                    pointer_config,
                );
            });
        } else if !read_only {
            if !is_dragging_handle && !menu_requested && cursor_epoch != 0 {
                tessera_ui::launch(cursor_epoch, async move {
                    tessera_ui::sleep(TOUCH_CURSOR_HANDLE_AUTO_HIDE_DURATION).await;
                    if !touch_ui.is_alive() || !controller.is_alive() {
                        return;
                    }
                    let has_sel_now = controller.with(|c| c.has_selection());
                    if !has_sel_now {
                        touch_ui.with_mut(|ui| {
                            if ui.cursor_handle_epoch == cursor_epoch
                                && ui.active_handle_drag.is_none()
                                && !ui.menu_requested
                            {
                                ui.handles_visible = false;
                            }
                        });
                    }
                });
            }
            tessera_ui::key(handle_layer_epoch.get(), || {
                touch_selection_handle_popup(
                    TouchHandleKind::Cursor,
                    handle_color,
                    entrance_progress,
                    controller,
                    geometry,
                    menu_controller,
                    touch_ui,
                    pointer_config,
                );
            });
        }
    }

    if enabled && is_focused && mag_active {
        touch_magnifier_popup(controller, geometry, touch_ui, read_only);
    }
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn text_field_inner_body(
    menu_policy: TextFieldContextMenu,
    menu_controller: State<MenuController>,
    touch_ui: State<TouchSelectionUiState>,
    pointer_config: FieldPointerConfig,
    handle_color: Color,
    render_args: TextFieldProps,
    editor_args: TextInputProps,
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
    enabled: bool,
    read_only: bool,
) {
    let on_paste = render_args.on_paste;
    editor_touch_portal(
        enabled,
        read_only,
        handle_color,
        controller,
        geometry,
        menu_controller,
        menu_policy,
        touch_ui,
        pointer_config,
        on_change,
        move || {
            text_field_content()
                .args(render_args.clone())
                .controller(controller)
                .editor(editor_args.clone())
                .geometry(geometry)
                .touch_ui(touch_ui);
        },
    )
    .on_paste_optional(on_paste)
    .input_transform_optional(input_transform);
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn text_field_container(
    multiline: bool,
    container_modifier: Modifier,
    menu_policy: TextFieldContextMenu,
    menu_controller: State<MenuController>,
    touch_ui: State<TouchSelectionUiState>,
    pointer_config: FieldPointerConfig,
    handle_color: Color,
    render_args: TextFieldProps,
    editor_args: TextInputProps,
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
    enabled: bool,
    read_only: bool,
) {
    layout(TextFieldLayout { multiline })
        .modifier(container_modifier)
        .child(move || {
            text_field_inner_body(
                menu_policy,
                menu_controller,
                touch_ui,
                pointer_config,
                handle_color,
                render_args.clone(),
                editor_args.clone(),
                controller,
                geometry,
                on_change,
                enabled,
                read_only,
            )
            .input_transform_optional(input_transform);
        });
}

#[derive(Clone, Copy, PartialEq)]
struct SupportingColorMotion {
    color: ColorMotion,
    target: Color,
}

impl SupportingColorMotion {
    fn new(color: Color) -> Self {
        Self {
            color: ColorMotion::new(color),
            target: color,
        }
    }

    fn snap(&mut self, color: Color) {
        *self = Self::new(color);
    }
}

impl Motion for SupportingColorMotion {
    type Target = Color;

    fn is_settled_at(&self, target: &Color) -> bool {
        !self.color.is_animating() && self.target == *target && self.color.value() == *target
    }

    fn retarget(&mut self, target: Color, now: Instant) {
        self.advance(now);
        self.target = target;
        self.color.retarget(target, Spec::FastEffects, now, false);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.color.advance(now);
        self.color.is_animating()
    }
}

#[tessera]
fn text_field_supporting_row(
    supporting_text: Option<String>,
    counter_text: Option<String>,
    color: Color,
    snap: bool,
    style: TextStyle,
    horizontal_padding: Dp,
) {
    let was_snap = remember(|| snap);
    let motion = remember(|| SupportingColorMotion::new(color));
    if snap || was_snap.get() {
        if !motion.with(|m| m.is_settled_at(&color)) {
            motion.with_mut(|m| m.snap(color));
        }
    } else {
        launch(color, animate_to(motion, color));
    }
    if was_snap.get() != snap {
        was_snap.set(snap);
    }
    let color = motion.with(|m| m.color.value());
    row()
        .modifier(Modifier::new().fill_max_width().padding(Padding::new(
            horizontal_padding,
            TextFieldDefaults::SUPPORTING_TEXT_TOP_PADDING,
            horizontal_padding,
            Dp::ZERO,
        )))
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .children(move || {
            let supporting = supporting_text.clone();
            let counter = counter_text.clone();
            boxed()
                .modifier(Modifier::new().weight(1.0))
                .children(move || {
                    if let Some(supporting) = supporting.clone() {
                        text(supporting).color(color).style(style);
                    }
                });
            if let Some(counter) = counter {
                if supporting_text.is_some() {
                    spacer().modifier(
                        Modifier::new().width(TextFieldDefaults::SUPPORTING_TEXT_SPACING),
                    );
                }
                text(counter).color(color).style(style);
            }
        });
}

#[tessera]
fn text_field_slot(content: RenderSlot, color: Color) {
    provide_context(ContentColor { current: color }, move || content.render());
}

fn apply_menu_action(
    action: TextFieldMenuAction,
    controller: State<TextInputController>,
    on_paste: Option<CallbackWith<PasteContent, bool>>,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
    enabled: bool,
    read_only: bool,
) {
    if !enabled {
        return;
    }
    match action {
        TextFieldMenuAction::Copy => {
            controller.with(|c| {
                c.copy_selection_to_clipboard();
            });
        }
        TextFieldMenuAction::Cut => {
            if read_only {
                return;
            }
            controller.with_mut(|c| {
                c.cut_selection_with_pipeline(on_change, input_transform);
            });
        }
        TextFieldMenuAction::Paste => {
            if read_only {
                return;
            }
            controller.with_mut(|c| {
                c.paste_from_clipboard_with_pipeline(on_paste, on_change, input_transform);
            });
        }
        TextFieldMenuAction::SelectAll => {
            controller.with_mut(|c| c.select_all());
        }
    }
}

pub(crate) fn apply_editor_menu_action(
    action: TextFieldMenuAction,
    controller: State<TextInputController>,
    touch_ui: Option<State<TouchSelectionUiState>>,
    on_paste: Option<CallbackWith<PasteContent, bool>>,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
    enabled: bool,
    read_only: bool,
) {
    apply_menu_action(
        action,
        controller,
        on_paste,
        on_change,
        input_transform,
        enabled,
        read_only,
    );
    if matches!(action, TextFieldMenuAction::Copy | TextFieldMenuAction::Cut)
        && let Some(touch_ui) = touch_ui
    {
        touch_ui.with_mut(|ui| ui.clipboard_has_text = true);
    }
}

#[tessera]
pub(crate) fn text_field_menu_content(
    scope: Option<crate::md3::menus::MenuScope>,
    controller: Option<State<TextInputController>>,
    touch_ui: Option<State<TouchSelectionUiState>>,
    menu: Option<TextFieldContextMenu>,
    on_action: CallbackWith<TextFieldMenuAction>,
) {
    let scope = scope.expect("text field menu scope");
    let controller = controller.expect("text_field_menu_content requires controller to be set");
    let menu = menu.expect("text_field_menu_content requires menu policy to be set");
    if !menu.enabled {
        return;
    }

    let selection_available = controller.with(|c| c.has_selection());
    let can_paste = touch_ui.map_or_else(
        || tessera_platform::clipboard::has_text().unwrap_or(true),
        |ui| ui.with(|s| s.clipboard_has_text),
    );

    if menu.allow_cut {
        menu_item()
            .menu(scope)
            .label(I18N.text("md3-cut"))
            .enabled(selection_available)
            .on_click(move || {
                on_action.call(TextFieldMenuAction::Cut);
            });
    }
    if menu.allow_copy {
        menu_item()
            .menu(scope)
            .label(I18N.text("md3-copy"))
            .enabled(selection_available)
            .on_click(move || {
                on_action.call(TextFieldMenuAction::Copy);
            });
    }
    if menu.allow_paste {
        menu_item()
            .menu(scope)
            .label(I18N.text("md3-paste"))
            .enabled(can_paste)
            .on_click(move || {
                on_action.call(TextFieldMenuAction::Paste);
            });
    }
    if menu.allow_select_all {
        menu_item()
            .menu(scope)
            .label(I18N.text("md3-select-all"))
            .enabled(true)
            .on_click(move || {
                on_action.call(TextFieldMenuAction::SelectAll);
            });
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
        controller: State<TextInputController>,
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

pub(crate) struct EditorTouchSession {
    pub(crate) menu_policy: TextFieldContextMenu,
    pub(crate) pointer_config: FieldPointerConfig,
    pub(crate) modifier: Modifier,
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn prepare_editor_touch_session(
    touch_memory: State<EditorTouchMemory>,
    touch_ui: State<TouchSelectionUiState>,
    menu_controller: State<MenuController>,
    controller: State<TextInputController>,
    geometry: State<FieldGeometry>,
    context_menu: TextFieldContextMenu,
    ime_options: ResolvedEditorImeOptions,
    padding: Dp,
    enabled: bool,
    read_only: bool,
    is_secure: bool,
    on_paste: Option<CallbackWith<PasteContent, bool>>,
    on_change: CallbackWith<String, String>,
    input_transform: Option<CallbackWith<String, String>>,
) -> EditorTouchSession {
    let menu_policy = resolve_text_field_menu_policy(context_menu, enabled, read_only);
    let session_id = touch_ui.with(|ui| ui.session_id);
    let native_action_env = NativeMenuActionEnv {
        on_paste,
        on_change,
        input_transform,
        enabled,
        read_only,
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
        if !enabled && menu_controller.with(MenuController::is_open) {
            menu_controller.with_mut(|m| m.close());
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
            if menu_controller.with(MenuController::is_open) {
                menu_controller.with_mut(|m| m.close());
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
        .push_draw(TextFieldSystemMenuSyncDraw {
            session_id,
            touch_ui,
            haptic_flag: haptic_flag.clone(),
            menu_policy,
            geometry,
            controller,
            read_only,
            is_secure,
        });
    let pointer_config = FieldPointerConfig {
        enabled,
        read_only,
        ime_options,
        menu_enabled: menu_policy.enabled,
    };
    let modifier_base = if menu_policy.enabled {
        modifier_base
            .push_keyboard_input(TextFieldContextMenuKeyboardNode {
                enabled: menu_policy.enabled,
                padding,
                menu_controller,
                touch_ui,
                geometry,
                controller,
            })
            .pointer_input(
                (menu_policy, menu_controller, controller, enabled),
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
                                touch_ui.with_mut(|ui| {
                                    ui.set_handles_visible(false);
                                    ui.menu_requested = false;
                                    ui.refresh_clipboard_state();
                                });
                                prepare_context_menu_at_point(
                                    anchor, geometry, controller, enabled,
                                );
                                menu_controller
                                    .with_mut(|menu| menu.open_at(MenuAnchor::at(anchor)));
                            }
                        },
                    )
                    .await;
                },
            )
    } else {
        modifier_base
    };
    let nested_scroll = NestedScrollConnection::nearest();
    let haptic_for_detector = haptic_flag.clone();
    let modifier = modifier_base.pointer_input(
        (controller, pointer_config, nested_scroll.clone()),
        move |scope| {
            text_field_pointer_detector(
                scope,
                controller,
                geometry,
                menu_controller,
                touch_ui,
                haptic_for_detector.clone(),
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

/// # text_field
///
/// Render a Material text field for short-form input with optional secure
/// obfuscation.
///
/// ## Usage
///
/// Capture names, email addresses, or passwords with Material defaults.
///
/// ## Parameters
///
/// - `presentation_state` — optional visual interaction without changing input
///   or focus.
/// - `enabled` — whether the field accepts user input.
/// - `read_only` — whether the field is read-only.
/// - `is_error` — whether the field is displaying an error state.
/// - `modifier` — optional modifier chain applied to the field container.
/// - `on_change` — optional text change callback.
/// - `on_submit` — optional submit callback for single-line fields.
/// - `min_width` — optional minimum width.
/// - `min_height` — optional minimum height.
/// - `background_color` — optional container background color.
/// - `border_width` — base border width.
/// - `border_color` — optional border color.
/// - `shape` — field container shape.
/// - `padding` — content padding.
/// - `horizontal_padding` — optional horizontal content padding override.
/// - `focus_border_color` — optional focused border color.
/// - `focus_border_width` — optional focused border width.
/// - `focus_background_color` — optional focused background color.
/// - `selection_color` — optional text selection highlight color.
/// - `text_color` — optional text color.
/// - `cursor_color` — optional cursor color.
/// - `accessibility_label` — accessible name; defaults to the visible label.
/// - `accessibility_description` — optional accessibility description.
/// - `initial_text` — optional initial text content.
/// - `font_size` — font size in Dp.
/// - `style` — typography override, including weight and letter spacing.
/// - `line_height` — optional line height in Dp.
/// - `label` — optional label text.
/// - `placeholder` — optional placeholder text.
/// - `leading_icon` — optional leading icon slot.
/// - `trailing_icon` — optional trailing icon slot.
/// - `prefix` — optional prefix slot.
/// - `suffix` — optional suffix slot.
/// - `supporting_text` — optional helper or error message rendered below the
///   field container.
/// - `max_length` — optional maximum character count enforced on edits and
///   displayed in the character counter by default.
/// - `show_counter` — whether to display a live character counter below the
///   field container.
/// - `show_indicator` — whether filled-style indicator is rendered.
/// - `line_limit` — text line limit policy.
/// - `min_lines` — optional minimum visible line count for multiline fields.
/// - `max_lines` — optional maximum visible line count before scrolling for
///   multiline fields.
/// - `accepts_tab` — whether `Tab` and `Shift+Tab` edit indentation in
///   multiline fields instead of traversing keyboard focus.
/// - `submit_trigger` — keyboard policy for calling `on_submit`.
/// - `keyboard_type` — optional virtual keyboard layout requested from the IME.
/// - `ime_action` — optional primary action button displayed on the virtual
///   keyboard (`Next` and `Previous` automatically move focus).
/// - `capitalization` — optional virtual keyboard auto-capitalization mode.
/// - `auto_correct` — optional virtual keyboard spelling correction toggle.
/// - `on_key_event` — optional callback invoked before built-in key handling;
///   return `true` to consume the event.
/// - `on_paste` — optional callback invoked on paste with text or RGBA image
///   clipboard content; return `true` to consume the paste.
/// - `show_scrollbar` — display a draggable overlay scrollbar when content
///   overflows: horizontal for single-line fields, vertical for multiline.
/// - `context_menu` — context menu policy.
/// - `input_transform` — optional input transform callback.
/// - `obfuscation_char` — optional obfuscation character.
/// - `display_transform` — optional display transform.
/// - `controller` — optional external text input controller.
///
/// ## Examples
///
/// ```
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
/// use tessera_components::md3::text_field::text_field;
/// use tessera_ui::CallbackWith;
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// # material_theme()
/// #     .theme(|| MaterialTheme::default())
/// #     .child(|| {
/// let transform = CallbackWith::new(|value: String| value.to_uppercase());
/// text_field().input_transform_shared(transform);
/// # });
/// # }
/// ```
#[tessera]
pub fn text_field(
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
    horizontal_padding: Option<Dp>,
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
    #[prop(into)] label: Option<String>,
    #[prop(into)] placeholder: Option<String>,
    leading_icon: Option<RenderSlot>,
    trailing_icon: Option<RenderSlot>,
    prefix: Option<RenderSlot>,
    suffix: Option<RenderSlot>,
    #[prop(into)] supporting_text: Option<String>,
    max_length: Option<usize>,
    show_counter: Option<bool>,
    show_indicator: Option<bool>,
    line_limit: Option<TextFieldLineLimit>,
    min_lines: Option<usize>,
    max_lines: Option<usize>,
    accepts_tab: Option<bool>,
    submit_trigger: Option<SubmitTrigger>,
    keyboard_type: Option<KeyboardType>,
    ime_action: Option<ImeAction>,
    capitalization: Option<KeyboardCapitalization>,
    auto_correct: Option<bool>,
    on_key_event: Option<CallbackWith<TextInputKeyEvent, bool>>,
    on_paste: Option<CallbackWith<PasteContent, bool>>,
    show_scrollbar: Option<bool>,
    context_menu: Option<TextFieldContextMenu>,
    input_transform: Option<CallbackWith<String, String>>,
    obfuscation_char: Option<char>,
    #[prop(skip_setter)] display_transform: Option<DisplayTransform>,
    controller: Option<State<TextInputController>>,
) {
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let scheme = theme.color_scheme;
    let selection_colors = TextSelectionColors::from_scheme(&scheme);
    let enabled = enabled.unwrap_or(true);
    let read_only = read_only.unwrap_or(false);
    let is_error = is_error.unwrap_or(false);
    let modifier = modifier.unwrap_or_default();
    let min_width = min_width.or(Some(TextFieldDefaults::MIN_WIDTH));
    let min_height = min_height.or(Some(TextFieldDefaults::MIN_HEIGHT));
    let background_color = background_color.or(Some(scheme.surface_container_highest));
    let border_width = border_width.unwrap_or(TextFieldProps::default().border_width);
    let shape = shape.unwrap_or_else(|| {
        if border_width.0 > 0.0 {
            theme.shapes.extra_small
        } else {
            filled_container_shape(&theme.shapes)
        }
    });
    let padding = padding.unwrap_or(TextFieldProps::default().padding);
    let focus_border_color = focus_border_color.or(Some(scheme.primary));
    let focus_background_color = focus_background_color.or(Some(scheme.surface_container_highest));
    let selection_color = selection_color.or(Some(selection_colors.background));
    let text_color = text_color.or(Some(scheme.on_surface));
    let cursor_color = cursor_color.or(Some(scheme.primary));
    let style = style.unwrap_or(theme.typography.body_large);
    let font_size = font_size.unwrap_or(style.font_size);
    let line_height = line_height.or(style.line_height);
    let show_indicator = show_indicator.unwrap_or(true);
    let line_limit = line_limit.unwrap_or(TextFieldProps::default().line_limit);
    let context_menu = context_menu.unwrap_or(TextFieldProps::default().context_menu);
    let args = TextFieldProps {
        enabled,
        presentation_state,
        read_only,
        is_error,
        modifier,
        on_change: on_change.unwrap_or_else(CallbackWith::identity),
        on_submit: on_submit.unwrap_or_else(Callback::noop),
        min_width,
        min_height,
        background_color,
        border_width,
        border_color,
        shape,
        padding,
        horizontal_padding,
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
        label,
        placeholder,
        leading_icon,
        trailing_icon,
        prefix,
        suffix,
        supporting_text,
        max_length,
        show_counter,
        show_indicator,
        line_limit,
        min_lines,
        max_lines,
        accepts_tab: accepts_tab.unwrap_or(false),
        submit_trigger: submit_trigger.unwrap_or_default(),
        keyboard_type,
        ime_action,
        capitalization,
        auto_correct,
        on_key_event,
        on_paste,
        show_scrollbar: show_scrollbar.unwrap_or(false),
        context_menu,
        input_transform,
        obfuscation_char,
        display_transform,
        controller,
    };
    let controller = if let Some(controller) = args.controller {
        controller
    } else {
        remember(|| {
            let mut controller = TextInputController::new(args.font_size, args.line_height);
            if let Some(text) = &args.initial_text {
                controller.set_text(text);
            }
            controller
        })
    };
    let mut args = args.clone();
    args.controller = Some(controller);
    let geometry = remember(FieldGeometry::default);

    let enabled = args.enabled;
    let read_only = args.read_only;
    let input_transform = match (args.line_limit, args.input_transform) {
        (TextFieldLineLimit::SingleLine, None) => Some(CallbackWith::new(apply_single_line)),
        (TextFieldLineLimit::SingleLine, Some(transform)) => {
            Some(CallbackWith::new(move |value| {
                apply_single_line(transform.call(value))
            }))
        }
        (TextFieldLineLimit::MultiLine, transform) => transform,
    };
    let password_reveal = remember(|| PasswordRevealState::new(controller));
    let display_transform = if let Some(mask) = args.obfuscation_char {
        if let Some(epoch) =
            PasswordRevealState::sync(password_reveal, controller, mask, enabled, read_only)
        {
            tessera_ui::launch(
                epoch,
                PasswordRevealState::run_hide_timer(password_reveal, controller, epoch),
            );
        }
        Some(CallbackWith::new(move |value: String| {
            PasswordRevealState::apply(password_reveal, mask, value)
        }))
    } else {
        args.display_transform
    };
    let mut editor_args = build_editor_args(&args, input_transform, display_transform);
    let field_modifier = editor_args.modifier.clone();
    editor_args.modifier = Modifier::new();
    let on_change = args.on_change;
    let render_args = args.clone();
    let handle_color = cursor_color.unwrap_or(scheme.primary);
    let ime_options = resolve_editor_ime_options(
        args.obfuscation_char.is_some(),
        matches!(args.line_limit, TextFieldLineLimit::SingleLine),
        args.submit_trigger,
        args.keyboard_type,
        args.ime_action,
        args.capitalization,
        args.auto_correct,
    );
    let menu_controller = remember(MenuController::new);
    let touch_ui = remember(|| {
        TouchSelectionUiState::new(
            tessera_platform::text_context_menu::next_session_id(),
            controller.with(|c| c.text()),
        )
    });
    let session_id = touch_ui.with(|ui| ui.session_id);
    let touch_memory = remember(|| EditorTouchMemory::new(session_id));
    if tessera_platform::text_context_menu::is_supported() {
        tessera_ui::launch(
            session_id,
            EditorTouchMemory::listen_native_actions(
                touch_memory,
                controller,
                touch_ui,
                session_id,
            ),
        );
    }
    let EditorTouchSession {
        menu_policy,
        pointer_config,
        modifier,
    } = prepare_editor_touch_session(
        touch_memory,
        touch_ui,
        menu_controller,
        controller,
        geometry,
        args.context_menu,
        ime_options,
        args.padding,
        enabled,
        read_only,
        args.obfuscation_char.is_some(),
        args.on_paste,
        on_change,
        input_transform,
    );

    let show_counter_resolved = args.show_counter.unwrap_or(args.max_length.is_some());
    let has_supporting_row = args.supporting_text.is_some() || show_counter_resolved;
    let supporting_color = resolve_supporting_text_color(&scheme, args.is_error, args.enabled);
    let supporting_style = theme.typography.body_small;
    let supporting_padding = args.horizontal_padding.unwrap_or(args.padding);
    let supporting_message = args.supporting_text.clone();
    let max_length_limit = args.max_length;

    let multiline = line_limit == TextFieldLineLimit::MultiLine;
    if has_supporting_row {
        let counter_text = show_counter_resolved.then(|| {
            let char_count = controller.with(|c| c.text().chars().count());
            if let Some(limit) = max_length_limit {
                format!("{char_count} / {limit}")
            } else {
                char_count.to_string()
            }
        });
        layout(TextFieldWithSupportingLayout)
            .modifier(field_modifier)
            .child(move || {
                text_field_container(
                    multiline,
                    modifier.clone(),
                    menu_policy,
                    menu_controller,
                    touch_ui,
                    pointer_config,
                    handle_color,
                    render_args.clone(),
                    editor_args.clone(),
                    controller,
                    geometry,
                    on_change,
                    enabled,
                    read_only,
                )
                .input_transform_optional(input_transform);
                text_field_supporting_row(
                    supporting_color,
                    !enabled || render_args.presentation_state.is_some(),
                    supporting_style,
                    supporting_padding,
                )
                .supporting_text_optional(supporting_message.clone())
                .counter_text_optional(counter_text.clone());
            });
    } else {
        layout(TextFieldLayout { multiline })
            .modifier(field_modifier.then(modifier))
            .child(move || {
                text_field_inner_body(
                    menu_policy,
                    menu_controller,
                    touch_ui,
                    pointer_config,
                    handle_color,
                    render_args.clone(),
                    editor_args.clone(),
                    controller,
                    geometry,
                    on_change,
                    enabled,
                    read_only,
                )
                .input_transform_optional(input_transform);
            });
    }
}

#[cfg(test)]
mod tests {
    use crate::md3::theme::MaterialColorScheme;

    use super::{
        TextFieldDefaults, resolve_indicator_style, resolve_label_color, resolve_placeholder_color,
    };

    fn scheme() -> MaterialColorScheme {
        MaterialColorScheme::default()
    }

    #[test]
    fn label_color_follows_the_material_states() {
        let scheme = scheme();

        assert_eq!(
            resolve_label_color(&scheme, false, false, true),
            scheme.on_surface_variant
        );
        assert_eq!(
            resolve_label_color(&scheme, true, false, true),
            scheme.primary
        );
        assert_eq!(
            resolve_label_color(&scheme, false, true, true),
            scheme.error
        );
        assert_eq!(
            resolve_label_color(&scheme, false, false, false),
            scheme
                .on_surface
                .with_alpha(crate::md3::text_input::DISABLED_CONTENT_ALPHA)
        );
    }

    #[test]
    fn placeholder_color_dims_when_disabled() {
        let scheme = scheme();

        assert_eq!(
            resolve_placeholder_color(&scheme, true),
            scheme.on_surface_variant.with_alpha(0.7)
        );
        assert_eq!(
            resolve_placeholder_color(&scheme, false),
            scheme
                .on_surface
                .with_alpha(crate::md3::text_input::DISABLED_CONTENT_ALPHA)
        );
    }

    #[test]
    fn indicator_style_follows_the_material_states() {
        let scheme = scheme();

        assert_eq!(
            resolve_indicator_style(&scheme, false, false, true),
            (
                scheme.on_surface_variant,
                TextFieldDefaults::INDICATOR_THICKNESS
            )
        );
        assert_eq!(
            resolve_indicator_style(&scheme, true, false, true),
            (
                scheme.primary,
                TextFieldDefaults::INDICATOR_FOCUSED_THICKNESS
            )
        );
        assert_eq!(
            resolve_indicator_style(&scheme, true, true, true),
            (scheme.error, TextFieldDefaults::INDICATOR_FOCUSED_THICKNESS)
        );
        assert_eq!(
            resolve_indicator_style(&scheme, true, false, false),
            (
                scheme
                    .on_surface
                    .with_alpha(crate::md3::text_input::DISABLED_CONTENT_ALPHA),
                TextFieldDefaults::INDICATOR_THICKNESS
            )
        );
    }

    #[tessera_ui::tessera]
    fn pointer_focus_fixture(
        output: tessera_ui::testing::TestProbe<
            Option<tessera_ui::State<crate::md3::text_input::TextInputController>>,
        >,
    ) {
        let controller = tessera_ui::remember(|| {
            crate::md3::text_input::TextInputController::new(
                tessera_ui::Dp(16.0),
                Some(tessera_ui::Dp(24.0)),
            )
        });
        output.set(Some(controller));
        crate::md3::theme::material_theme().child(move || {
            crate::column::column().children(move || {
                crate::md3::text_field::text_field()
                    .outlined()
                    .label("Date")
                    .controller(controller);
            });
        });
    }

    #[test]
    fn clicking_an_empty_outlined_field_focuses_its_editor() {
        use tessera_ui::{PxPosition, testing::UiTest};
        let output = tessera_ui::testing::TestProbe::default();
        let mut session = UiTest::new()
            .content(|| pointer_focus_fixture(output.clone()))
            .viewport(400, 200);
        session.frame();
        session.click_at(PxPosition::from_f32_xy(100.0, 28.0));
        session.frames(1);
        assert!(
            output
                .get()
                .unwrap()
                .with(|c| c.focus_handler().is_focused())
        );
    }

    #[tessera_ui::tessera]
    fn weighted_row_with_text_field_and_button() {
        use tessera_foundation::modifier::ModifierExt as _;
        use tessera_ui::Modifier;

        crate::md3::theme::material_theme().child(|| {
            crate::row::row()
                .modifier(Modifier::new().fill_max_width())
                .children(|| {
                    crate::md3::text_field::text_field()
                        .accessibility_label("Search field")
                        .modifier(Modifier::new().weight(1.0));
                    crate::md3::button::button()
                        .accessibility_label("Search")
                        .on_click(|| {})
                        .child(|| crate::md3::text::text("Search"));
                });
        });
    }

    #[tessera_ui::tessera]
    fn unweighted_row_with_text_field_and_button() {
        use tessera_foundation::modifier::ModifierExt as _;
        use tessera_ui::{Dp, Modifier};

        crate::md3::theme::material_theme().child(|| {
            crate::column::column()
                .modifier(Modifier::new().padding_all(Dp(16.0)))
                .children(|| {
                    crate::row::row()
                        .modifier(Modifier::new().fill_max_width())
                        .children(|| {
                            crate::md3::text_field::text_field()
                                .placeholder("输入文件名或路径关键词...")
                                .accessibility_label("Search field");
                            crate::md3::button::button()
                                .accessibility_label("Search")
                                .on_click(|| {})
                                .child(|| crate::md3::text::text("查询"));
                        });
                });
        });
    }

    #[test]
    fn row_weight_on_text_field_leaves_width_for_following_button() {
        use tessera_ui::testing::UiTest;

        let mut session = UiTest::new()
            .viewport(400, 120)
            .content(weighted_row_with_text_field_and_button);
        session.frames(2);
        let nodes = session.accessibility_snapshot().unwrap().nodes;
        let bounds = |label| {
            nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .and_then(|(_, node)| node.bounds())
                .unwrap_or_else(|| panic!("missing bounds for {label}"))
        };
        let field = bounds("Search field");
        let button = bounds("Search");
        assert!(
            field.x1 > field.x0,
            "weighted text field must remain visible: {field:?}"
        );
        assert!(
            button.x1 > button.x0,
            "following button must remain visible: {button:?}"
        );
        assert!(
            field.x1 <= button.x0,
            "row children must not overlap: {field:?} {button:?}"
        );
    }

    #[test]
    fn row_without_weight_keeps_button_visible_after_text_field() {
        use tessera_ui::testing::UiTest;

        let mut session = UiTest::new()
            .viewport(400, 120)
            .content(unweighted_row_with_text_field_and_button);
        session.frames(2);
        let nodes = session.accessibility_snapshot().unwrap().nodes;
        let bounds = |label| {
            nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .and_then(|(_, node)| node.bounds())
                .unwrap_or_else(|| panic!("missing bounds for {label}"))
        };
        let field = bounds("Search field");
        let button = bounds("Search");
        assert!(field.x1 > field.x0, "text field is not visible: {field:?}");
        assert!(button.x1 > button.x0, "button is not visible: {button:?}");
        assert!(
            field.x1 <= button.x0,
            "row children overlap: {field:?} {button:?}"
        );
    }

    #[tessera_ui::tessera]
    fn context_menu_fixture() {
        use tessera_foundation::modifier::ModifierExt as _;

        let controller = tessera_ui::remember(|| {
            let mut controller = crate::md3::text_input::TextInputController::new(
                tessera_ui::Dp(16.0),
                Some(tessera_ui::Dp(24.0)),
            );
            controller.set_text("Existing text");
            controller
        });
        crate::md3::theme::material_theme().child(move || {
            crate::boxed::boxed()
                .modifier(tessera_ui::Modifier::new().fill_max_size())
                .alignment(crate::alignment::Alignment::TopStart)
                .children(move || {
                    crate::md3::text_field::text_field()
                        .outlined()
                        .modifier(tessera_ui::Modifier::new().fill_max_width())
                        .controller(controller);
                });
        });
    }

    #[tessera_ui::tessera]
    fn context_menu_focus_fixture(
        probe: tessera_ui::testing::TestProbe<
            Option<tessera_ui::State<crate::md3::text_input::TextInputController>>,
        >,
    ) {
        use tessera_foundation::modifier::ModifierExt as _;

        let controller = tessera_ui::remember(|| {
            let mut controller = crate::md3::text_input::TextInputController::new(
                tessera_ui::Dp(16.0),
                Some(tessera_ui::Dp(24.0)),
            );
            controller.set_text("Existing text");
            controller
        });
        probe.set(Some(controller));
        crate::md3::theme::material_theme().child(move || {
            crate::boxed::boxed()
                .modifier(tessera_ui::Modifier::new().fill_max_size())
                .alignment(crate::alignment::Alignment::TopStart)
                .children(move || {
                    crate::md3::text_field::text_field()
                        .outlined()
                        .modifier(tessera_ui::Modifier::new().fill_max_width())
                        .controller(controller);
                });
        });
    }

    #[derive(Clone, Default, PartialEq)]
    struct PopupMenuProbe {
        controller: tessera_ui::testing::TestProbe<
            Option<tessera_ui::State<crate::md3::text_input::TextInputController>>,
        >,
        button_clicks: tessera_ui::testing::TestProbe<usize>,
    }

    #[tessera_ui::tessera]
    fn context_menu_with_later_button(probe: PopupMenuProbe) {
        use tessera_foundation::modifier::ModifierExt as _;

        let controller = tessera_ui::remember(|| {
            let mut controller = crate::md3::text_input::TextInputController::new(
                tessera_ui::Dp(16.0),
                Some(tessera_ui::Dp(24.0)),
            );
            controller.set_text("Existing text");
            controller
        });
        probe.controller.set(Some(controller));
        crate::md3::theme::material_theme().child(move || {
            let clicks = probe.button_clicks.clone();
            crate::column::column()
                .modifier(tessera_ui::Modifier::new().fill_max_size())
                .children(move || {
                    crate::md3::text_field::text_field()
                        .modifier(tessera_ui::Modifier::new().width(tessera_ui::Dp(60.0)))
                        .accessibility_label("Narrow field")
                        .context_menu(super::TextFieldContextMenu {
                            enabled: true,
                            allow_cut: false,
                            allow_copy: false,
                            allow_paste: false,
                            allow_select_all: true,
                        })
                        .controller(controller);
                    crate::md3::button::button()
                        .modifier(
                            tessera_ui::Modifier::new()
                                .fill_max_width()
                                .height(tessera_ui::Dp(48.0)),
                        )
                        .accessibility_label("Later button")
                        .on_click({
                            let clicks = clicks.clone();
                            move || clicks.with_mut(|count| *count += 1)
                        })
                        .child(|| crate::md3::text::text("Behind popup"));
                });
        });
    }

    #[test]
    fn context_menu_escapes_narrow_field_and_hits_above_a_later_button() {
        use tessera_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, PxPosition, accesskit::Role, testing::UiTest,
        };

        let probe = PopupMenuProbe::default();
        let content = probe.clone();
        let mut session = UiTest::new()
            .content(move || context_menu_with_later_button(content.clone()))
            .viewport(300, 180);
        session.frame();
        let field = session.node("Narrow field").bounds();
        let button = session.node("Later button").bounds();
        let pointer = PxPosition::from_f32_xy(field.x.to_f32() + 20.0, field.y.to_f32() + 28.0);
        session.pointer_press(MOUSE_POINTER_ID, pointer, PressKeyEventType::Right);
        session.frame();
        session.pointer_release(MOUSE_POINTER_ID, pointer, PressKeyEventType::Right);
        session.frames(2);

        let tree = session
            .accessibility_snapshot()
            .expect("menu accessibility");
        let item = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::MenuItem)
            .find_map(|(_, node)| node.bounds())
            .expect("the right-click opens the Select all item");
        assert!(
            item.width() > f64::from(field.width.0),
            "the menu item is wider than its anchor: {item:?}, {field:?}"
        );
        let point = PxPosition::from_f32_xy(
            ((item.x0 + item.x1) * 0.5) as f32,
            ((item.y0 + item.y1) * 0.5) as f32,
        );
        assert!(
            button.contains(point) && point.x >= (field.x + field.width).to_f32(),
            "the menu item overlaps the later button: {item:?}, {button:?}"
        );
        let controller = probe.controller.get().expect("text input controller");
        assert!(!controller.with(|controller| controller.has_selection()));
        session.click_at(point);
        session.frames(2);
        assert_eq!(probe.button_clicks.get(), 0);
        assert!(
            controller
                .with(|controller| controller.selected_text().as_deref() == Some("Existing text")),
            "the click must activate the menu item, not the button underneath"
        );
    }

    #[test]
    fn right_click_opens_context_menu_for_existing_text_at_field_edge() {
        use tessera_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, PxPosition, accesskit::Role, testing::UiTest,
        };

        let mut session = UiTest::new()
            .content(context_menu_fixture)
            .viewport(400, 200);
        session.frame();
        let position = PxPosition::from_f32_xy(390.0, 28.0);
        session.pointer_press(MOUSE_POINTER_ID, position, PressKeyEventType::Right);
        session.frames(1);
        assert!(
            !session
                .accessibility_snapshot()
                .expect("tree before right release")
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::MenuItem)
        );
        session.pointer_move(MOUSE_POINTER_ID, PxPosition::from_f32_xy(391.0, 28.0));
        session.frames(1);
        session.pointer_release(MOUSE_POINTER_ID, position, PressKeyEventType::Right);
        session.frames(1);

        let tree = session.accessibility_snapshot().expect("tree");
        let menu_items = tree
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::MenuItem)
            .collect::<Vec<_>>();
        assert!(
            !menu_items.is_empty(),
            "right-clicking populated text near the field edge opens its context menu"
        );
        assert!(menu_items.iter().all(|(_, node)| {
            node.bounds()
                .is_some_and(|bounds| bounds.x0 >= 0.0 && bounds.x1 <= 400.0)
        }));
        session.frames(2);
        assert!(
            session
                .accessibility_snapshot()
                .expect("tree after right release")
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::MenuItem)
        );
    }

    #[test]
    fn right_click_drag_does_not_open_context_menu() {
        use tessera_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, PxPosition, accesskit::Role, testing::UiTest,
        };

        let mut session = UiTest::new()
            .content(context_menu_fixture)
            .viewport(400, 200);
        session.frame();
        let start = PxPosition::from_f32_xy(100.0, 28.0);
        let end = PxPosition::from_f32_xy(120.0, 28.0);
        session.pointer_press(MOUSE_POINTER_ID, start, PressKeyEventType::Right);
        session.frames(1);
        session.pointer_move(MOUSE_POINTER_ID, end);
        session.frames(1);
        session.pointer_release(MOUSE_POINTER_ID, end, PressKeyEventType::Right);
        session.frames(1);

        assert!(
            !session
                .accessibility_snapshot()
                .expect("tree after right-button drag")
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::MenuItem)
        );
    }

    #[test]
    fn long_press_opens_context_menu_for_existing_text() {
        use std::time::Duration;

        use tessera_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, PxPosition, accesskit::Role, testing::UiTest,
        };

        let mut session = UiTest::new()
            .content(context_menu_fixture)
            .viewport(400, 200);
        session.frame();
        let position = PxPosition::from_f32_xy(100.0, 28.0);
        session.pointer_press(MOUSE_POINTER_ID, position, PressKeyEventType::Left);
        session.frames(1);
        session.advance(Duration::from_millis(500));
        session.frames(1);
        assert!(
            session
                .accessibility_snapshot()
                .expect("tree while long-press menu is open")
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::MenuItem)
        );
        session.pointer_release(MOUSE_POINTER_ID, position, PressKeyEventType::Left);
        session.frames(1);

        let tree = session.accessibility_snapshot().expect("tree");
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.role() == Role::MenuItem),
            "holding populated text opens its context menu"
        );
        session.frames(2);
        assert!(
            session
                .accessibility_snapshot()
                .expect("tree after long-press release")
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::MenuItem)
        );
    }

    #[test]
    fn opening_context_menu_preserves_editor_focus_and_ime_client() {
        use std::time::Duration;

        use tessera_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, PxPosition, testing::UiTest, winit::event::Ime,
        };

        let editor_probe = tessera_ui::testing::TestProbe::default();
        let fixture_probe = editor_probe.clone();
        let mut session = UiTest::new()
            .content(move || context_menu_focus_fixture(fixture_probe.clone()))
            .viewport(400, 200);
        session.frame();
        let editor = editor_probe
            .get()
            .expect("fixture publishes its text editor");
        let position = PxPosition::from_f32_xy(100.0, 28.0);
        session.pointer_press(MOUSE_POINTER_ID, position, PressKeyEventType::Left);
        session.frames(1);
        let cursor_before = editor.with(|editor| editor.selection_range());
        session.advance(Duration::from_millis(500));
        session.frames(1);
        assert!(editor.with(|editor| editor.is_focused()));
        assert_eq!(
            editor.with(|editor| editor.selection_range()),
            cursor_before
        );

        session.inject_ime_event(Ime::Commit("!".into()));
        session.frames(1);
        let mut expected = "Existing text".to_owned();
        expected.insert_str(cursor_before.start, "!");
        assert_eq!(editor.with(|editor| editor.text()), expected);

        session.pointer_release(MOUSE_POINTER_ID, position, PressKeyEventType::Left);
        session.frames(2);
        assert!(editor.with(|editor| editor.is_focused()));
    }

    #[test]
    fn outside_press_dismisses_text_field_context_menu() {
        use tessera_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, PxPosition, accesskit::Role, testing::UiTest,
        };

        let mut session = UiTest::new()
            .content(context_menu_fixture)
            .viewport(400, 200);
        session.frame();
        let position = PxPosition::from_f32_xy(390.0, 28.0);
        session.pointer_press(MOUSE_POINTER_ID, position, PressKeyEventType::Right);
        session.frames(1);
        session.pointer_release(MOUSE_POINTER_ID, position, PressKeyEventType::Right);
        session.frames(2);
        assert!(
            session
                .accessibility_snapshot()
                .expect("tree while context menu is open")
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::MenuItem)
        );

        let outside = PxPosition::from_f32_xy(380.0, 180.0);
        session.pointer_press(MOUSE_POINTER_ID, outside, PressKeyEventType::Left);
        session.frames(1);
        session.pointer_release(MOUSE_POINTER_ID, outside, PressKeyEventType::Left);
        session.frames(1);

        assert!(
            !session
                .accessibility_snapshot()
                .expect("tree after outside press")
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::MenuItem),
            "the text-field context menu closes on outside press"
        );
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod native_field_behavior_tests {

    use tessera_ui::{
        MOUSE_POINTER_ID, PressKeyEventType, accesskit::Role, testing::UiTest, winit::event::Ime,
    };

    use super::*;

    #[derive(Clone, Copy, PartialEq)]
    enum Case {
        Filled,
        Outlined,
        Multiline,
        ExplicitHeightMultiline,
        Affixes,
        Secure,
    }

    #[derive(Clone, Default, PartialEq)]
    struct Probe {
        editor: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
        bounds: tessera_ui::testing::TestProbe<Option<PxRect>>,
        changes: tessera_ui::testing::TestProbe<Vec<String>>,
    }

    #[tessera]
    fn fixture(case: Case, probe: Probe) {
        let controller = remember(|| {
            let mut controller = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
            if matches!(case, Case::ExplicitHeightMultiline) {
                controller.set_text("Populated multiline field content");
            }
            controller
        });
        let changes = remember(|| 0_usize);
        probe.editor.set(Some(controller));
        let bounds = probe.bounds.clone();
        let observe_bounds = tessera_ui::CallbackWith::new(move |rect| bounds.set(Some(rect)));
        let on_change = tessera_ui::CallbackWith::new(move |value: String| {
            probe.changes.with_mut(|values| values.push(value.clone()));
            changes.set(changes.get() + 1);
            value
        });
        crate::md3::theme::material_theme().child(move || {
            boxed()
                .alignment(Alignment::TopStart)
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
                    crate::column::column()
                        .modifier(Modifier::new().width(Dp(180.0)))
                        .children(move || {
                            let field = if matches!(case, Case::Outlined) {
                                crate::md3::text_field::text_field().outlined()
                            } else {
                                crate::md3::text_field::text_field().filled()
                            };
                            let mut field_modifier = Modifier::new()
                                .fill_max_width()
                                .on_globally_positioned(move |rect| observe_bounds.call(rect));
                            if matches!(case, Case::ExplicitHeightMultiline) {
                                field_modifier = field_modifier.height(Dp(96.0));
                            }
                            field
                                .controller(controller)
                                .modifier(field_modifier)
                                .min_width(Dp::ZERO)
                                .min_height(Dp(
                                    if matches!(
                                        case,
                                        Case::Multiline | Case::ExplicitHeightMultiline
                                    ) {
                                        96.0
                                    } else {
                                        56.0
                                    },
                                ))
                                .label("Label")
                                .placeholder("Placeholder text longer than the available input")
                                .line_limit(
                                    if matches!(
                                        case,
                                        Case::Multiline | Case::ExplicitHeightMultiline
                                    ) {
                                        TextFieldLineLimit::MultiLine
                                    } else {
                                        TextFieldLineLimit::SingleLine
                                    },
                                )
                                .accessibility_label("Text field")
                                .leading_icon(|| {
                                    boxed()
                                        .modifier(Modifier::new().clear_and_set_semantics(
                                            tessera_foundation::modifier::SemanticsArgs {
                                                role: Some(Role::Image),
                                                label: Some("Leading search decoration".into()),
                                                ..Default::default()
                                            },
                                        ))
                                        .children(|| {
                                            crate::md3::icon::icon()
                                                .painter(
                                                    crate::md3::material_icons::filled::SEARCH_SVG,
                                                )
                                                .size(Dp(24.0));
                                        });
                                })
                                .trailing_icon(|| {
                                    crate::md3::icon::icon()
                                        .painter(crate::md3::material_icons::filled::CANCEL_SVG)
                                        .size(Dp(24.0));
                                })
                                .on_change_shared(on_change);
                            if matches!(case, Case::Affixes) {
                                field
                                    .prefix(|| {
                                        text("$").accessibility_label("Dollar prefix");
                                    })
                                    .suffix(|| {
                                        text("USD");
                                    });
                            }
                            if matches!(case, Case::Secure) {
                                field
                                    .obfuscation_char('•')
                                    .context_menu(TextFieldContextMenu::secure_default());
                            }
                            text(format!("Changes: {}", changes.get()));
                        });
                });
        });
    }

    #[tessera]
    fn notch_fixture(dark: bool, enabled: bool, probe: Probe) {
        let bounds = probe.bounds.clone();
        let observe_bounds = tessera_ui::CallbackWith::new(move |rect| bounds.set(Some(rect)));
        let observe_editor =
            tessera_ui::CallbackWith::new(move |editor| probe.editor.set(Some(editor)));
        crate::md3::theme::material_theme()
            .theme(move || MaterialTheme::from_seed(Color::from_rgb(0.4, 0.3, 0.6), dark))
            .child(move || {
                surface()
                    .style(SurfaceStyle::Filled {
                        color: Color::from_rgb(0.21, 0.55, 0.31),
                    })
                    .modifier(Modifier::new().fill_max_size())
                    .child(move || {
                        boxed()
                            .alignment(Alignment::TopStart)
                            .modifier(Modifier::new().fill_max_size())
                            .children(move || {
                                let scheme =
                                    use_context::<MaterialTheme>().unwrap().get().color_scheme;
                                for (x, label) in [(24.5, true), (244.5, false)] {
                                    if !label {
                                        surface()
                                            .modifier(
                                                Modifier::new()
                                                    .offset(Dp(x), Dp(40.5))
                                                    .size(Dp(180.0), Dp(56.0)),
                                            )
                                            .shape(MaterialShapes::default().extra_small)
                                            .style(SurfaceStyle::Outlined {
                                                color: if enabled {
                                                    scheme.outline
                                                } else {
                                                    scheme.on_surface.with_alpha(
                                                        crate::md3::text_input::DISABLED_OUTLINE_ALPHA,
                                                    )
                                                },
                                                width: Dp(1.0),
                                            });
                                        continue;
                                    }
                                    let controller = remember(|| {
                                        let mut controller =
                                            TextInputController::new(Dp(16.0), Some(Dp(24.0)));
                                        controller.set_text("Input");
                                        controller
                                    });
                                    if label {
                                        observe_editor.call(controller);
                                    }
                                    let field = crate::md3::text_field::text_field()
                                        .outlined()
                                        .shape(MaterialShapes::default().extra_small)
                                        .min_width(Dp::ZERO)
                                        .controller(controller)
                                        .enabled(enabled)
                                        .modifier(
                                            Modifier::new()
                                                .offset(Dp(x), Dp(40.5))
                                                .width(Dp(180.0))
                                                .on_globally_positioned(move |bounds| {
                                                    if label {
                                                        observe_bounds.call(bounds);
                                                    }
                                                }),
                                        );
                                    if label {
                                        field.label("Label");
                                    }
                                }
                            });
                    });
            });
    }

    #[test]
    #[ignore = "Requires a native GPU adapter for outlined field pixels"]
    fn outlined_label_notch_preserves_parent_pixels_and_fractional_stroke_opacity() {
        for dark in [false, true] {
            for enabled in [false, true] {
                let probe = Probe::default();
                let mut renderer = UiTest::new()
                    .viewport(460, 160)
                    .rendered(crate::TesseraComponents)
                    .content(|| notch_fixture(dark, enabled, probe.clone()));
                renderer.frames(7);
                for focused in [false, true] {
                    if focused {
                        if !enabled {
                            break;
                        }
                        probe
                            .editor
                            .get()
                            .unwrap()
                            .with(|editor| editor.focus_handler().request_focus());
                        renderer.frames(4);
                    }
                    let pixels = renderer.read_pixels();
                    let pixel = |x: usize, y: usize| -> [u8; 4] {
                        pixels[(y * 460 + x) * 4..][..4].try_into().unwrap()
                    };
                    let bounds = probe.bounds.get().unwrap();
                    assert_eq!(bounds.height, Dp(56.0).to_px());
                    let x = bounds.x.0 as usize;
                    let y = bounds.y.0 as usize;
                    let background = pixel(2, 2);
                    let tree = renderer.accessibility_snapshot().unwrap();
                    let label = tree
                        .nodes
                        .iter()
                        .find(|(_, node)| {
                            node.role() == Role::Label && node.label() == Some("Label")
                        })
                        .unwrap()
                        .1
                        .bounds()
                        .unwrap();
                    let gap_x = label.x1.ceil() as usize + 1;
                    assert_eq!(
                        pixel(gap_x, y),
                        background,
                        "top stroke must stop at floating label: dark={dark}, enabled={enabled}, focused={focused}"
                    );
                    assert_eq!(
                        pixel(label.x0.floor() as usize - 1, y - 3),
                        background,
                        "transparent notch must preserve arbitrary parent background"
                    );
                    assert_ne!(
                        pixel(x + 120, y),
                        background,
                        "upper stroke outside notch remains painted: dark={dark}, enabled={enabled}, focused={focused}, bounds={bounds:?}, samples={:?}, reference={:?}",
                        [
                            pixel(x + 120, y - 1),
                            pixel(x + 120, y),
                            pixel(x + 120, y + 1)
                        ],
                        [
                            pixel(x + 340, y - 1),
                            pixel(x + 340, y),
                            pixel(x + 340, y + 1)
                        ]
                    );
                    if !focused {
                        assert_eq!(
                            pixel(x + 120, y),
                            pixel(x + 340, y),
                            "unfocused upper stroke must match the unsplit native reference"
                        );
                        for dy in 0..12 {
                            for dx in 0..6 {
                                assert_eq!(
                                    pixel(x + dx, y + dy),
                                    pixel(x + 220 + dx, y + dy),
                                    "fractional clipped outline must match unsplit native stroke at {dx},{dy}; dark={dark}, enabled={enabled}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    fn renderer(case: Case) -> (UiTest<'static>, Probe) {
        let probe = Probe::default();
        let output = probe.clone();
        let mut renderer = UiTest::new()
            .viewport(400, 320)
            .rendered(crate::TesseraComponents)
            .content(move || fixture(case, output.clone()));
        renderer.frames(5);
        (renderer, probe)
    }

    fn click(renderer: &mut UiTest, label: &str, role: Role) {
        let bounds = renderer
            .accessibility_snapshot()
            .expect("field semantics")
            .nodes
            .iter()
            .find(|(_, node)| node.role() == role && node.label() == Some(label))
            .unwrap_or_else(|| panic!("missing {label}"))
            .1
            .bounds()
            .expect("decoration bounds");
        let position = PxPosition::from_f32_xy(
            ((bounds.x0 + bounds.x1) * 0.5) as f32,
            ((bounds.y0 + bounds.y1) * 0.5) as f32,
        );
        renderer.pointer_move(MOUSE_POINTER_ID, position);
        renderer.pointer_press(MOUSE_POINTER_ID, position, PressKeyEventType::Left);
        renderer.pointer_release(MOUSE_POINTER_ID, position, PressKeyEventType::Left);
        renderer.frames(4);
    }

    #[test]
    #[ignore = "Requires a native GPU adapter for actual text shaping and field rendering"]
    fn narrow_single_line_fields_keep_one_line_decorations_and_queued_commits() {
        for case in [Case::Filled, Case::Outlined] {
            let (mut renderer, probe) = renderer(case);
            let editor = probe.editor.get().expect("editor");
            assert_eq!(
                probe.bounds.get().expect("resting bounds").height,
                Dp(56.0).to_px()
            );
            editor.with(|editor| editor.focus_handler().request_focus());
            renderer.frames(4);
            assert_eq!(
                probe.bounds.get().expect("focused bounds").height,
                Dp(56.0).to_px()
            );
            let tree = renderer.accessibility_snapshot().expect("placeholder tree");
            let placeholder = tree
                .nodes
                .iter()
                .find(|(_, node)| {
                    node.role() == Role::Label
                        && node.label() == Some("Placeholder text longer than the available input")
                })
                .expect("native placeholder")
                .1
                .bounds()
                .expect("placeholder bounds");
            assert_eq!(placeholder.height(), 24.0);
            for character in ["a", "l", "p", "h", "a"] {
                renderer.inject_ime_event(Ime::Commit(character.into()));
            }
            renderer.frames(4);
            assert_eq!(editor.with(|editor| editor.text()), "alpha");
            assert_eq!(
                probe.changes.with(|values| values.clone()),
                ["a", "al", "alp", "alph", "alpha"]
            );
            renderer.inject_ime_event(Ime::Commit(" beta".into()));
            renderer.frames(3);
            assert_eq!(editor.with(|editor| editor.text()), "alpha beta");
            let long = "AAAAAAAAAAAAAAAAAAAAAAAA zzzzzzzzzzzzzzzzzzzzzzzz";
            editor.with_mut(|editor| {
                editor.set_text_and_selection(
                    long,
                    crate::md3::text_edit_core::TextSelection::collapsed(long.len()),
                );
            });
            editor.with(|editor| *editor.focus_handler()).clear_focus();
            renderer.frames(4);
            assert!(editor.with(|editor| editor.scroll_controller().horizontal()) > 0.0);
            let end_pixels = renderer.read_pixels();
            let input = renderer
                .accessibility_snapshot()
                .unwrap()
                .nodes
                .into_iter()
                .find(|(_, node)| node.role() == Role::TextInput)
                .unwrap()
                .1
                .bounds()
                .unwrap();
            editor.with_mut(|editor| {
                editor.set_text_and_selection(
                    long,
                    crate::md3::text_edit_core::TextSelection::collapsed(0),
                );
            });
            renderer.frames(4);
            assert_eq!(
                editor.with(|editor| editor.scroll_controller().horizontal()),
                0.0
            );
            assert_eq!(editor.with(|editor| editor.text()), long);
            let start_pixels = renderer.read_pixels();
            let mut changed_glyph_pixels = 0;
            for y in input.y0.ceil() as usize..input.y1.floor() as usize {
                for x in (input.x0.ceil() as usize + 3)..(input.x1.floor() as usize - 3) {
                    let offset = (y * 400 + x) * 4;
                    changed_glyph_pixels += usize::from(
                        end_pixels[offset..offset + 4] != start_pixels[offset..offset + 4],
                    );
                }
            }
            assert!(
                changed_glyph_pixels > 30,
                "horizontal editor scrolling must move the visible glyphs, not only its caret"
            );
        }
        let (mut tall, probe) = renderer(Case::ExplicitHeightMultiline);
        assert_eq!(probe.bounds.get().unwrap().height, Dp(96.0).to_px());
        probe
            .editor
            .get()
            .unwrap()
            .with(|editor| editor.focus_handler().request_focus());
        tall.frames(4);
        let field_bounds = probe.bounds.get().unwrap();
        let tree = tall.accessibility_snapshot().unwrap();
        let nodes: Vec<_> = tree
            .nodes
            .iter()
            .map(|(_, node)| (node.role(), node.label().map(str::to_owned)))
            .collect();
        let input_bounds = tree
            .nodes
            .into_iter()
            .find(|(_, node)| node.role() == Role::MultilineTextInput)
            .unwrap_or_else(|| panic!("missing text input node: {nodes:?}"))
            .1
            .bounds()
            .expect("text input bounds");
        assert_eq!(
            input_bounds.y0,
            field_bounds.y.0 as f64 + Dp(24.0).to_pixels_f64()
        );
        assert_eq!(input_bounds.height(), Dp(64.0).to_pixels_f64());
        assert_eq!(
            probe.bounds.get().unwrap().height,
            Dp(96.0).to_px(),
            "explicit caller height remains authoritative"
        );
        drop(tall);
        let (mut renderer, probe) = renderer(Case::Multiline);
        probe
            .editor
            .get()
            .unwrap()
            .with(|editor| editor.focus_handler().request_focus());
        renderer.frames(4);
        assert!(probe.bounds.get().expect("multiline bounds").height >= Dp(96.0).to_px());
        let tree = renderer.accessibility_snapshot().unwrap();
        let placeholder = tree
            .nodes
            .iter()
            .find(|(_, node)| {
                node.role() == Role::Label
                    && node.label() == Some("Placeholder text longer than the available input")
            })
            .expect("multiline placeholder")
            .1
            .bounds()
            .unwrap();
        assert!(
            placeholder.height() > 24.0,
            "multiline placeholders retain wrapping"
        );
    }

    #[test]
    #[ignore = "Requires a native GPU adapter for actual glyph caret placement"]
    fn decorated_field_fallback_clicks_use_the_measured_editor_origin() {
        let (mut renderer, probe) = renderer(Case::Affixes);
        let editor = probe.editor.get().unwrap();
        let text = "iii";
        editor.with_mut(|editor| {
            editor.set_text_and_selection(
                text,
                crate::md3::text_edit_core::TextSelection {
                    start: text.len(),
                    end: text.len(),
                },
            )
        });
        renderer.frames(4);
        click(&mut renderer, "Leading search decoration", Role::Image);
        assert_eq!(editor.with(|editor| editor.selection().start), 0);
        editor.with_mut(|editor| {
            editor.set_text_and_selection(
                text,
                crate::md3::text_edit_core::TextSelection {
                    start: text.len(),
                    end: text.len(),
                },
            )
        });
        renderer.frames(3);
        click(&mut renderer, "Dollar prefix", Role::Label);
        assert_eq!(editor.with(|editor| editor.selection().start), 0);
    }
    #[test]
    #[ignore = "Requires a native GPU adapter for an actual protected text field"]
    fn obfuscated_field_uses_password_semantics_without_publishing_plaintext() {
        let (mut renderer, probe) = renderer(Case::Secure);
        let editor = probe.editor.get().unwrap();
        editor.with(|editor| editor.focus_handler().request_focus());
        renderer.frames(3);
        renderer.inject_ime_event(Ime::Commit("secret".into()));
        renderer.frames(4);
        assert_eq!(editor.with(|editor| editor.text()), "secret");
        let tree = renderer.accessibility_snapshot().unwrap();
        let node = &tree
            .nodes
            .iter()
            .find(|(_, node)| {
                node.label() == Some("Text field") && node.role() == Role::PasswordInput
            })
            .expect("actual protected editor semantics")
            .1;
        assert_eq!(
            node.value(),
            None,
            "protected text is not exposed through the accessibility value"
        );
        assert!(
            !tree
                .nodes
                .iter()
                .any(|(_, node)| node.value() == Some("secret"))
        );
    }

    #[tessera]
    fn empty_viewport_fixture(label: bool, leading: bool, probe: Probe) {
        let editor = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
        probe.editor.set(Some(editor));
        crate::md3::theme::material_theme().child(move || {
            boxed()
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
                    let field = crate::md3::text_field::text_field()
                        .outlined()
                        .controller(editor)
                        .modifier(
                            Modifier::new()
                                .offset(Dp(24.0), Dp(32.0))
                                .size(Dp(327.0), Dp(56.0)),
                        )
                        .min_width(Dp::ZERO)
                        .min_height(Dp(56.0))
                        .padding(Dp(16.0))
                        .font_size(Dp(16.0))
                        .line_height(Dp(24.0))
                        .accessibility_label("Viewport editor");
                    if label {
                        field.label("Value");
                    }
                    if leading {
                        field.leading_icon(|| {
                            crate::md3::icon::icon()
                                .painter(crate::md3::material_icons::filled::SEARCH_SVG)
                                .size(Dp(24.0));
                        });
                    }
                });
        });
    }

    #[test]
    #[ignore = "requires a native GPU adapter for editor geometry and pointer editing"]
    fn empty_editor_viewport_keeps_its_hit_region_through_edits_and_clear() {
        crate::test_utils::run_isolated_test(
            "md3::text_field::native_field_behavior_tests::empty_editor_viewport_keeps_its_hit_region_through_edits_and_clear",
            || {
                for (label, leading, left, width) in [
                    (false, false, 40.0, 295.0),
                    (true, false, 40.0, 295.0),
                    (true, true, 76.0, 259.0),
                ] {
                    let probe = Probe::default();
                    let mut renderer = UiTest::new()
                        .viewport(400, 160)
                        .rendered(crate::TesseraComponents)
                        .content(|| empty_viewport_fixture(label, leading, probe.clone()));
                    renderer.frames(6);
                    let editor = probe.editor.get().unwrap();
                    let check_bounds = |renderer: &UiTest| {
                        let tree = renderer.accessibility_snapshot().unwrap();
                        let (id, node) = tree
                            .nodes
                            .iter()
                            .find(|(_, node)| {
                                node.role() == Role::TextInput
                                    && node.label() == Some("Viewport editor")
                            })
                            .unwrap();
                        let bounds = node.bounds().unwrap();
                        assert_eq!(
                            (bounds.x0, bounds.y0, bounds.width(), bounds.height()),
                            (left, 48.0, width, 24.0),
                            "editor viewport must not shrink to text or caret: label={label}, leading={leading}"
                        );
                        *id
                    };
                    let click_fixed = |renderer: &mut UiTest| {
                        let point = PxPosition::from_f32_xy(224.0, 60.0);
                        renderer.pointer_move(MOUSE_POINTER_ID, point);
                        renderer.frames(1);
                        renderer.pointer_press(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
                        renderer.frames(1);
                        renderer.pointer_release(MOUSE_POINTER_ID, point, PressKeyEventType::Left);
                        renderer.frames(3);
                    };
                    let id = check_bounds(&renderer);
                    click_fixed(&mut renderer);
                    assert_eq!(renderer.accessibility_snapshot().unwrap().focus, id);
                    renderer.inject_ime_event(Ime::Commit("Q".into()));
                    renderer.frames(3);
                    assert_eq!(editor.with(|editor| editor.text()), "Q");
                    check_bounds(&renderer);
                    editor.with_mut(|editor| editor.set_text(""));
                    tessera_ui::focus::clear_focus(true);
                    renderer.frames(4);
                    check_bounds(&renderer);
                    click_fixed(&mut renderer);
                    assert_eq!(renderer.accessibility_snapshot().unwrap().focus, id);
                    renderer.inject_ime_event(Ime::Commit("R".into()));
                    renderer.frames(3);
                    assert_eq!(editor.with(|editor| editor.text()), "R");
                    check_bounds(&renderer);
                }
            },
        );
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod presentation_behavior_tests {
    use std::time::Duration;

    use tessera_ui::{State, testing::UiTest};

    use crate::md3::modifier::ModifierExt as _;

    use super::*;

    type Presentation = (Option<InteractionVisualState>, bool);

    #[derive(Clone, Default, PartialEq)]
    struct Probe {
        presentation: tessera_ui::testing::TestProbe<Option<State<Presentation>>>,
        editors: tessera_ui::testing::TestProbe<[Option<State<TextInputController>>; 2]>,
        changes: tessera_ui::testing::TestProbe<usize>,
    }

    #[tessera]
    fn fixture(probe: Probe) {
        let presentation = remember(|| (Some(InteractionVisualState::Focus), true));
        probe.presentation.set(Some(presentation));
        let changes = probe.changes.clone();
        let on_change = tessera_ui::CallbackWith::new(move |value: String| {
            changes.with_mut(|count| *count += 1);
            value
        });
        let observe_editor = tessera_ui::CallbackWith::new(move |(index, editor)| {
            probe
                .editors
                .with_mut(|editors| editors[index] = Some(editor))
        });
        crate::md3::theme::material_theme().child(move || {
            boxed()
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
                    for index in 0..2 {
                        let editor =
                            remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
                        observe_editor.call((index, editor));
                        let (visual, enabled) = presentation.get();
                        crate::md3::text_field::text_field()
                            .outlined()
                            .controller(editor)
                            .presentation_state_optional(visual)
                            .enabled(enabled)
                            .label("Label")
                            .accessibility_label(format!("Preview {index}"))
                            .modifier(
                                Modifier::new()
                                    .offset(Dp(20.0 + index as f64 * 300.0), Dp(20.0))
                                    .width(Dp(280.0)),
                            )
                            .on_change_shared(on_change);
                    }
                });
        });
    }

    fn crop(pixels: &[u8], index: usize) -> Vec<u8> {
        let mut result = Vec::new();
        for y in 15..85 {
            let start = (y * 620 + 15 + index * 300) * 4;
            result.extend_from_slice(&pixels[start..start + 290 * 4]);
        }
        result
    }

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn focus_presentation_draws_static_native_fields_without_taking_focus() {
        crate::test_utils::run_isolated_test(
            "md3::text_field::presentation_behavior_tests::focus_presentation_draws_static_native_fields_without_taking_focus",
            || {
                let probe = Probe::default();
                let mut renderer = UiTest::new()
                    .viewport(620, 120)
                    .frame_step(Duration::from_millis(100))
                    .rendered(crate::TesseraComponents)
                    .content(|| fixture(probe.clone()));
                renderer.frames(4);
                let editors = probe.editors.get().map(Option::unwrap);
                assert!(
                    editors
                        .iter()
                        .all(|editor| !editor.with(|editor| editor.focus_handler().is_focused()))
                );
                let semantics = renderer.accessibility_snapshot().unwrap();
                let field_ids: Vec<_> = semantics
                    .nodes
                    .iter()
                    .filter(|(_, node)| node.role() == tessera_ui::accesskit::Role::TextInput)
                    .map(|(id, _)| *id)
                    .collect();
                assert_eq!(field_ids.len(), 2);
                assert!(!field_ids.contains(&semantics.focus));
                let preview = renderer.read_pixels();
                assert_eq!(crop(&preview, 0), crop(&preview, 1));
                renderer.frames(6);
                assert_eq!(
                    renderer.read_pixels(),
                    preview,
                    "preview carets stay visible across blink phases"
                );
                let presentation = probe.presentation.get().unwrap();
                presentation.set((None, true));
                renderer.frames(3);
                assert_ne!(
                    crop(&renderer.read_pixels(), 0),
                    crop(&preview, 0),
                    "native resting decoration differs from focused presentation"
                );
                let rest = renderer.read_pixels();
                presentation.set((Some(InteractionVisualState::Focus), true));
                renderer.frames(3);
                assert_eq!(
                    renderer.read_pixels(),
                    preview,
                    "retained props restore the static focus presentation"
                );
                presentation.set((None, true));
                renderer.frames(3);
                assert_eq!(
                    renderer.read_pixels(),
                    rest,
                    "retained props clear the static focus presentation again"
                );
                assert!(
                    editors
                        .iter()
                        .all(|editor| !editor.with(|editor| editor.focus_handler().is_focused()))
                );

                presentation.set((Some(InteractionVisualState::Focus), false));
                renderer.frames(3);
                let disabled = renderer.read_pixels();
                presentation.set((None, false));
                renderer.frames(3);
                assert_eq!(
                    renderer.read_pixels(),
                    disabled,
                    "disabled style takes precedence over presentation"
                );
                presentation.set((Some(InteractionVisualState::Focus), true));
                renderer.frames(3);
                editors[0].with(|editor| editor.focus_handler().request_focus());
                editors[0].with_mut(|editor| editor.set_text(""));
                renderer.frames(2);
                assert!(editors[0].with(|editor| editor.focus_handler().is_focused()));
                let focused = renderer.read_pixels();
                assert_eq!(
                    crop(&focused, 0),
                    crop(&focused, 1),
                    "actual focus and presentation share the native focused appearance"
                );
                renderer.frames(6);
                let blink_off = renderer.read_pixels();
                assert_ne!(
                    crop(&blink_off, 0),
                    crop(&blink_off, 1),
                    "only the actual focus caret blinks"
                );
                assert_eq!(probe.changes.get(), 0);
            },
        );
    }
    #[test]
    fn placeholder_style_inherits_field_font_size_and_line_height() {
        let theme = MaterialTheme::default();
        let default_props = TextFieldProps::default();
        assert_eq!(
            placeholder_text_style(&theme, default_props.font_size, default_props.line_height),
            theme.typography.body_large
        );

        let compact = TextFieldProps {
            font_size: Dp(14.0),
            line_height: Some(Dp(18.0)),
            ..Default::default()
        };
        let style = placeholder_text_style(&theme, compact.font_size, compact.line_height);
        assert_eq!(style.font_size, Dp(14.0));
        assert_eq!(style.line_height, Some(Dp(18.0)));
    }

    #[test]
    fn secure_field_default_obfuscation_uses_bullet_character() {
        assert_eq!(TextFieldDefaults::OBFUSCATION_CHAR, '•');
    }

    #[tessera]
    fn auto_grow_and_supporting_fixture(
        controller_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
        bounds_probe: tessera_ui::testing::TestProbe<Option<PxRect>>,
    ) {
        let controller = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
        controller_probe.set(Some(controller));
        crate::md3::theme::material_theme().child(move || {
            let bounds_probe = bounds_probe.clone();
            crate::column::column().children(move || {
                let bounds_probe = bounds_probe.clone();
                crate::md3::text_field::text_field()
                    .outlined()
                    .label("Message")
                    .supporting_text("Markdown supported")
                    .max_length(64)
                    .line_limit(TextFieldLineLimit::MultiLine)
                    .min_lines(2)
                    .max_lines(4)
                    .controller(controller)
                    .on_change(|value| value)
                    .modifier(
                        Modifier::new()
                            .width(Dp(240.0))
                            .on_globally_positioned(move |rect| bounds_probe.set(Some(rect))),
                    );
            });
        });
    }

    #[test]
    fn multiline_field_grows_between_min_and_max_lines_and_renders_supporting_counter() {
        let controller_probe = tessera_ui::testing::TestProbe::default();
        let bounds_probe = tessera_ui::testing::TestProbe::default();
        let c_probe = controller_probe.clone();
        let b_probe = bounds_probe.clone();
        let mut session = UiTest::new()
            .viewport(320, 320)
            .content(move || auto_grow_and_supporting_fixture(c_probe.clone(), b_probe.clone()));
        session.frames(3);
        let controller = controller_probe.get().expect("controller");
        let two_line_height = bounds_probe.get().expect("initial bounds").height;
        assert!(
            two_line_height > Dp(56.0).to_px(),
            "min_lines(2) with supporting text must exceed single-line 56dp height"
        );

        let tree = session.accessibility_snapshot().expect("accessibility");
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Markdown supported"))
        );
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some("0 / 64"))
        );

        controller.with_mut(|c| c.set_text("1\n2\n3"));
        session.frames(3);
        let three_line_height = bounds_probe.get().unwrap().height;
        assert!(three_line_height > two_line_height);
        assert!(
            session
                .accessibility_snapshot()
                .unwrap()
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("5 / 64"))
        );

        controller.with_mut(|c| c.set_text("1\n2\n3\n4"));
        session.frames(3);
        let four_line_height = bounds_probe.get().unwrap().height;
        assert!(four_line_height > three_line_height);

        controller.with_mut(|c| c.set_text("1\n2\n3\n4\n5\n6"));
        session.frames(3);
        let six_line_height = bounds_probe.get().unwrap().height;
        assert_eq!(
            six_line_height, four_line_height,
            "max_lines(4) must cap container growth and transition to vertical overflow"
        );
        assert!(controller.with_mut(|c| c.has_vertical_overflow()));
    }

    #[tessera]
    fn padding_gesture_and_menu_fixture(
        controller_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    ) {
        let controller = remember(|| {
            let mut c = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
            c.set_text("alpha beta");
            c
        });
        controller_probe.set(Some(controller));
        crate::md3::theme::material_theme().child(move || {
            boxed()
                .alignment(Alignment::TopStart)
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
                    crate::md3::text_field::text_field()
                        .outlined()
                        .label("Query")
                        .controller(controller)
                        .on_change(|value| value)
                        .modifier(Modifier::new().width(Dp(240.0)));
                });
        });
    }

    #[test]
    fn first_frame_places_floating_label_and_padding_supports_double_click_and_keyboard_menu() {
        use tessera_ui::{
            MOUSE_POINTER_ID, PressKeyEventType, accesskit::Role, winit::keyboard::NamedKey,
        };

        let controller_probe = tessera_ui::testing::TestProbe::default();
        let probe = controller_probe.clone();
        let mut session = UiTest::new()
            .viewport(320, 200)
            .content(move || padding_gesture_and_menu_fixture(probe.clone()));
        session.frame();
        let first_frame_tree = session.accessibility_snapshot().expect("first frame tree");
        let label_bounds = first_frame_tree
            .nodes
            .iter()
            .find(|(_, node)| node.role() == Role::Label && node.label() == Some("Query"))
            .and_then(|(_, node)| node.bounds())
            .expect("floating label measured on first frame");
        assert!(label_bounds.width() > 0.0);

        session.frames(2);
        let controller = controller_probe.get().expect("controller");
        // Click twice inside the top 16dp padding strip (y = 6px, above the 16..40px editor box).
        let padding_point = PxPosition::from_f32_xy(24.0, 6.0);
        for _ in 0..2 {
            session.pointer_move(MOUSE_POINTER_ID, padding_point);
            session.pointer_press(MOUSE_POINTER_ID, padding_point, PressKeyEventType::Left);
            session.frames(1);
            session.pointer_release(MOUSE_POINTER_ID, padding_point, PressKeyEventType::Left);
            session.frames(1);
        }
        session.frames(2);
        assert_eq!(
            controller.with(|c| c.selected_text()),
            Some("alpha".to_string()),
            "double-clicking in outer padding must select the nearest word"
        );

        session.press_key(NamedKey::ContextMenu);
        session.frames(2);
        assert!(
            session
                .accessibility_snapshot()
                .unwrap()
                .nodes
                .iter()
                .any(|(_, node)| node.role() == Role::MenuItem),
            "ContextMenu key must open the text field context menu"
        );
    }

    #[test]
    fn label_float_motion_reverses_mid_flight_without_position_jump() {
        use crate::animation::{Motion as _, test_instant as at};

        let mut motion = LabelFloatMotion::settled(false);
        assert!(motion.is_settled_at(&false));
        motion.retarget(true, at(0));
        assert!(motion.advance(at(75_000_000)));
        let mid = motion.value();
        assert!(
            (0.5..0.8).contains(&mid),
            "StandardSpatial float progress at 75ms should be between 0.5 and 0.8, got {mid}"
        );

        motion.retarget(false, at(75_000_000));
        assert_eq!(
            motion.value(),
            mid,
            "reversing target mid-flight must preserve current position"
        );
        assert!(
            motion.scalar.velocity > 0.0,
            "reversing target mid-flight must preserve positive velocity"
        );
        assert!(motion.advance(at(110_000_000)));
        assert!(motion.value() < mid && motion.value() > 0.0);
        assert!(!motion.advance(at(500_000_000)));
        assert!(motion.is_settled_at(&false));
    }

    #[tessera]
    fn floating_label_motion_fixture(
        outlined: bool,
        controller_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    ) {
        let controller = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
        controller_probe.set(Some(controller));
        crate::md3::theme::material_theme().child(move || {
            boxed()
                .alignment(Alignment::TopStart)
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
                    let field = if outlined {
                        crate::md3::text_field::text_field().outlined()
                    } else {
                        crate::md3::text_field::text_field().filled()
                    };
                    field
                        .label("Account")
                        .placeholder("user@example.com")
                        .controller(controller)
                        .leading_icon(|| {
                            crate::md3::icon::icon()
                                .painter(crate::md3::material_icons::filled::SEARCH_SVG)
                                .size(Dp(24.0));
                        })
                        .modifier(Modifier::new().offset(Dp(20.0), Dp(20.0)).width(Dp(260.0)));
                });
        });
    }

    #[test]
    fn floating_label_glides_smoothly_between_resting_and_floated_positions() {
        use tessera_ui::accesskit::Role;

        for outlined in [true, false] {
            let controller_probe = tessera_ui::testing::TestProbe::default();
            let probe = controller_probe.clone();
            let mut session = UiTest::new()
                .viewport(320, 140)
                .content(move || floating_label_motion_fixture(outlined, probe.clone()));
            session.frames(2);
            let label_bounds = |session: &UiTest| {
                session
                    .accessibility_snapshot()
                    .expect("accessibility tree")
                    .nodes
                    .iter()
                    .find(|(_, node)| node.role() == Role::Label && node.label() == Some("Account"))
                    .and_then(|(_, node)| node.bounds())
                    .expect("Account label bounds")
            };

            let resting = label_bounds(&session);
            let controller = controller_probe.get().expect("controller");
            controller.with(|c| c.request_focus());
            session.frames(6);
            let mid_focus = label_bounds(&session);
            assert!(
                mid_focus.y0 < resting.y0,
                "label must rise upward during focus transition (outlined={outlined}): resting={resting:?}, mid={mid_focus:?}"
            );

            session.frames(12);
            let settled_focus = label_bounds(&session);
            assert!(
                settled_focus.y0 < mid_focus.y0,
                "mid-transition label must lie strictly between resting and settled floated Y (outlined={outlined}): mid={mid_focus:?}, settled={settled_focus:?}"
            );
            if outlined {
                assert!(
                    mid_focus.x0 < resting.x0 && settled_focus.x0 < mid_focus.x0,
                    "outlined label with leading icon must glide diagonally from icon inset to border notch: resting={resting:?}, mid={mid_focus:?}, settled={settled_focus:?}"
                );
            }

            tessera_ui::focus::clear_focus(true);
            session.frames(6);
            let mid_blur = label_bounds(&session);
            assert!(
                mid_blur.y0 > settled_focus.y0 && mid_blur.y0 < resting.y0,
                "blurring an empty field must animate label smoothly back toward resting (outlined={outlined}): settled={settled_focus:?}, mid_blur={mid_blur:?}, resting={resting:?}"
            );
            session.frames(12);
            let settled_blur = label_bounds(&session);
            assert!(
                (settled_blur.y0 - resting.y0).abs() <= 1.0,
                "blurred empty field must settle back at its resting Y position (outlined={outlined}): settled_blur={settled_blur:?}, resting={resting:?}"
            );
        }
    }

    #[tessera]
    fn auto_growing_clipped_composer_fixture(
        controller_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    ) {
        let controller = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
        controller_probe.set(Some(controller));
        crate::md3::theme::material_theme().child(move || {
            boxed()
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
                    surface()
                        .modifier(Modifier::new().offset(Dp(16.0), Dp(24.0)).width(Dp(220.0)))
                        .clip_content(true)
                        .child(move || {
                            crate::md3::text_field::text_field()
                                .modifier(Modifier::new().fill_max_width().constrain(
                                    None,
                                    Some(AxisConstraint::new(
                                        TextFieldDefaults::MIN_HEIGHT.into(),
                                        Some(Dp(104.0).into()),
                                    )),
                                ))
                                .controller(controller)
                                .min_width(Dp::ZERO)
                                .line_limit(TextFieldLineLimit::MultiLine)
                                .show_scrollbar(true)
                                .show_indicator(false)
                                .background_color(Color::TRANSPARENT)
                                .focus_background_color(Color::TRANSPARENT)
                                .border_width(Dp::ZERO)
                                .focus_border_width(Dp::ZERO)
                                .on_change(|s| s);
                        });
                });
        });
    }

    #[test]
    fn auto_growing_wrapped_multiline_field_clamps_stale_scroll_and_keeps_first_line_visible() {
        use tessera_ui::winit::event::Ime;

        let controller_probe = tessera_ui::testing::TestProbe::default();
        let probe = controller_probe.clone();
        let mut session = UiTest::new()
            .viewport(320, 240)
            .content(move || auto_growing_clipped_composer_fixture(probe.clone()));
        session.frames(2);
        let controller = controller_probe.get().expect("controller");
        controller.with(|c| c.request_focus());
        session.frames(2);

        let chunk = "Hello world this wraps onto a second visual line!";
        for ch in chunk.chars() {
            session.inject_ime_event(Ime::Commit(ch.to_string()));
            session.frames(1);
        }
        session.frames(2);

        let (scroll_vertical, first_run_text) = controller.with_mut(|c| {
            let vertical = c.scroll_controller().vertical();
            let first = c
                .buffer_mut()
                .visual_line_texts()
                .into_iter()
                .next()
                .unwrap_or_default();
            (vertical, first)
        });
        assert!(
            scroll_vertical.abs() <= f32::EPSILON,
            "growing to fit wrapped lines must clamp stale vertical scroll to 0, got {scroll_vertical}"
        );
        assert!(
            first_run_text.starts_with("Hello"),
            "first wrapped visual line must remain visible, got {first_run_text:?}"
        );
    }

    #[test]
    fn drag_selection_outside_clipped_surface_auto_scrolls_and_reaches_final_line() {
        use tessera_ui::MOUSE_POINTER_ID;

        let controller_probe = tessera_ui::testing::TestProbe::default();
        let probe = controller_probe.clone();
        let mut session = UiTest::new()
            .viewport(320, 240)
            .with_render_graph()
            .content(move || auto_growing_clipped_composer_fixture(probe.clone()));
        session.frames(2);
        let controller = controller_probe.get().expect("controller");
        let lines = "Line 1 alpha\nLine 2 beta\nLine 3 gamma\nLine 4 delta\nLine 5 epsilon\nLine 6 zeta\nLine 7 omega";
        controller.with_mut(|c| {
            c.set_text(lines);
            c.set_cursor_offset(0);
        });
        session.frames(2);

        // Press on a half-scrolled top line first to verify mouse-down does not jump vertical scroll.
        let center = PxPosition::from_f32_xy(80.0, 60.0);
        session.pointer_scroll(MOUSE_POINTER_ID, center, 0.0, -12.0);
        session.frames(2);
        let scroll_before_press = controller.with(|c| c.scroll_controller().vertical());
        assert_eq!(scroll_before_press, 12.0);

        let start = PxPosition::from_f32_xy(48.0, 46.0);
        session.pointer_move(MOUSE_POINTER_ID, start);
        session.pointer_press(MOUSE_POINTER_ID, start, PressKeyEventType::Left);
        session.frames(1);
        let scroll_on_press = controller.with(|c| c.scroll_controller().vertical());
        assert_eq!(
            scroll_on_press, scroll_before_press,
            "pressing on partially visible text must not jump scroll under the pointer"
        );
        let anchor = controller.with(|c| c.cursor_offset());

        // Drag far below the clipped surface card and hold so auto-scroll advances to the final line.
        let outside_card = PxPosition::from_f32_xy(180.0, 200.0);
        session.pointer_move(MOUSE_POINTER_ID, outside_card);
        session.frames(14);
        let range = controller.with(|c| c.selection_range());
        session.pointer_release(MOUSE_POINTER_ID, outside_card, PressKeyEventType::Left);
        session.frames(1);

        assert_eq!(range.start, anchor);
        assert!(
            lines[range.clone()].contains("Line 7"),
            "dragging outside a clipped surface must keep tracking and auto-scroll to Line 7, got {:?}",
            &lines[range]
        );
        assert!(!controller.with(|c| c.is_dragging()));
    }

    #[tessera]
    fn single_line_drag_ux_fixture(
        initial: String,
        controller_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    ) {
        let controller = remember(|| {
            let mut c = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
            c.set_text(&initial);
            c
        });
        controller_probe.set(Some(controller));
        crate::md3::theme::material_theme().child(move || {
            boxed()
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
                    crate::md3::text_field::text_field()
                        .outlined()
                        .controller(controller)
                        .modifier(Modifier::new().width(Dp(220.0)))
                        .on_change(|s| s);
                });
        });
    }

    #[test]
    fn dragging_left_in_bottom_padding_or_wiggling_near_edge_never_teleports_or_runaway_scrolls() {
        use tessera_ui::{MOUSE_POINTER_ID, testing::WorkPhase};

        let text = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let controller_probe = tessera_ui::testing::TestProbe::default();
        let probe = controller_probe.clone();
        let mut session = UiTest::new()
            .viewport(320, 160)
            .content(move || single_line_drag_ux_fixture(text.to_string(), probe.clone()));
        session.frames(2);
        let controller = controller_probe.get().expect("controller");

        // 1. Start drag at x = 120 and drag LEFT to x = 45 while pointer y enters bottom padding (y = 48).
        let start = PxPosition::from_f32_xy(120.0, 28.0);
        session.pointer_move(MOUSE_POINTER_ID, start);
        session.pointer_press(MOUSE_POINTER_ID, start, PressKeyEventType::Left);
        session.frames(1);
        let anchor = controller.with(|c| c.cursor_offset());

        let left_in_bottom_padding = PxPosition::from_f32_xy(45.0, 48.0);
        session.pointer_move(MOUSE_POINTER_ID, left_in_bottom_padding);
        session.frames(1);
        let (cursor_after_left, left_range) =
            controller.with(|c| (c.cursor_offset(), c.selection_range()));
        assert!(
            cursor_after_left < anchor && left_range.end == anchor,
            "dragging left inside bottom padding must select backward from anchor {anchor}, got cursor={cursor_after_left}, range={left_range:?}"
        );

        // 2. Sub-pixel in-character pointer moves must not thrash text_edit_core rebuilds.
        let mut builds = 0usize;
        for step in 1..=10 {
            let pt = PxPosition::from_f32_xy(45.0 + step as f32 * 0.1, 28.0);
            session.pointer_move(MOUSE_POINTER_ID, pt);
            session.frames(1);
            builds += session.work().count("text_edit_core", WorkPhase::Build);
        }
        assert!(
            builds <= 2,
            "10 sub-pixel moves within 1px must not rebuild text_edit_core every frame, got {builds} builds"
        );
        session.pointer_release(
            MOUSE_POINTER_ID,
            PxPosition::from_f32_xy(46.0, 28.0),
            PressKeyEventType::Left,
        );
        session.frames(1);

        // 3. Scroll to end, then click & wiggle in-bounds near the left padding without runaway peek-margin scrolling.
        controller.with_mut(|c| c.set_cursor_offset(text.len()));
        session.frames(2);
        let scroll_before = controller.with(|c| c.scroll_controller().horizontal());
        assert!(scroll_before > 100.0);

        let near_left = PxPosition::from_f32_xy(22.0, 28.0);
        session.pointer_move(MOUSE_POINTER_ID, near_left);
        session.pointer_press(MOUSE_POINTER_ID, near_left, PressKeyEventType::Left);
        session.frames(1);
        for step in 0..6 {
            let pt = PxPosition::from_f32_xy(22.0 + (step % 2) as f32 * 0.5, 28.0);
            session.pointer_move(MOUSE_POINTER_ID, pt);
            session.frames(1);
        }
        let scroll_after = controller.with(|c| c.scroll_controller().horizontal());
        session.pointer_release(MOUSE_POINTER_ID, near_left, PressKeyEventType::Left);
        session.frames(1);
        assert!(
            (scroll_after - scroll_before).abs() <= f32::EPSILON,
            "in-bounds click/wiggle near edge must not trigger runaway horizontal scroll: before={scroll_before}, after={scroll_after}"
        );
    }

    #[tessera]
    fn multiline_word_drag_fixture(
        controller_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    ) {
        let controller = remember(|| {
            let mut c = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
            c.set_text("alpha beta\n\ngamma delta");
            c
        });
        controller_probe.set(Some(controller));
        crate::md3::theme::material_theme().child(move || {
            boxed()
                .modifier(Modifier::new().fill_max_size())
                .children(move || {
                    crate::md3::text_field::text_field()
                        .outlined()
                        .line_limit(TextFieldLineLimit::MultiLine)
                        .min_lines(4)
                        .controller(controller)
                        .modifier(Modifier::new().width(Dp(240.0)))
                        .on_change(|s| s);
                });
        });
    }

    #[test]
    fn word_drag_across_blank_line_and_left_drag_in_lower_empty_box_stay_anchored() {
        use tessera_ui::MOUSE_POINTER_ID;

        let controller_probe = tessera_ui::testing::TestProbe::default();
        let probe = controller_probe.clone();
        let mut session = UiTest::new()
            .viewport(320, 240)
            .content(move || multiline_word_drag_fixture(probe.clone()));
        session.frames(2);
        let controller = controller_probe.get().expect("controller");

        // Double-click "gamma" on line 3 and drag upward across blank line 2.
        let gamma_pt = PxPosition::from_f32_xy(42.0, 76.0);
        session.pointer_move(MOUSE_POINTER_ID, gamma_pt);
        session.pointer_press(MOUSE_POINTER_ID, gamma_pt, PressKeyEventType::Left);
        session.frames(1);
        session.pointer_release(MOUSE_POINTER_ID, gamma_pt, PressKeyEventType::Left);
        session.frames(1);
        session.pointer_press(MOUSE_POINTER_ID, gamma_pt, PressKeyEventType::Left);
        session.frames(1);
        assert_eq!(controller.with(|c| c.selection_range()), 12..17);

        let blank_pt = PxPosition::from_f32_xy(30.0, 52.0);
        session.pointer_move(MOUSE_POINTER_ID, blank_pt);
        session.frames(1);
        assert_eq!(
            controller.with(|c| c.selection_range()),
            11..17,
            "dragging backward across a blank line in word-selection mode must keep the anchor word selected"
        );
        session.pointer_release(MOUSE_POINTER_ID, blank_pt, PressKeyEventType::Left);
        session.frames(35);

        // Press in the middle of line 3 (x = 85, y = 76) and drag LEFT while drifting into the empty lower space of the 4-line box (x = 30, y = 98).
        let line3_mid = PxPosition::from_f32_xy(85.0, 76.0);
        session.pointer_move(MOUSE_POINTER_ID, line3_mid);
        session.pointer_press(MOUSE_POINTER_ID, line3_mid, PressKeyEventType::Left);
        session.frames(1);
        let anchor = controller.with(|c| c.cursor_offset());

        let left_in_empty_space = PxPosition::from_f32_xy(30.0, 98.0);
        session.pointer_move(MOUSE_POINTER_ID, left_in_empty_space);
        session.frames(1);
        let (end_cursor, range) = controller.with(|c| (c.cursor_offset(), c.selection_range()));
        session.pointer_release(
            MOUSE_POINTER_ID,
            left_in_empty_space,
            PressKeyEventType::Left,
        );
        session.frames(1);

        assert!(
            end_cursor < anchor && range.end == anchor,
            "dragging left below the last line must project onto the last line instead of snapping to text end: anchor={anchor}, end_cursor={end_cursor}, range={range:?}"
        );
    }

    #[test]
    fn touch_swipe_scrolls_without_selecting_and_long_press_selects_word_with_draggable_handles() {
        use std::time::Duration;

        let controller_probe = tessera_ui::testing::TestProbe::default();
        let probe = controller_probe.clone();
        let mut session = UiTest::new()
            .viewport(320, 240)
            .with_render_graph()
            .content(move || auto_growing_clipped_composer_fixture(probe.clone()));
        session.frames(2);
        let controller = controller_probe.get().expect("controller");
        let lines = "Line 1 alpha beta\nLine 2 gamma delta\nLine 3 epsilon zeta\nLine 4 eta theta\nLine 5 iota kappa\nLine 6 lambda mu";
        controller.with_mut(|c| {
            c.set_text(lines);
            c.set_cursor_offset(0);
        });
        session.frames(2);

        // 1. Single-finger touch swipe scrolls vertically without selecting text or jumping caret.
        session.touch_start(1, PxPosition::from_f32_xy(80.0, 90.0));
        session.frames(1);
        session.touch_move(1, PxPosition::from_f32_xy(80.0, 45.0));
        session.frames(2);
        session.touch_end(1);
        session.frames(2);

        assert!(
            !controller.with(|c| c.has_selection()),
            "single-finger touch swipe must scroll without selecting text"
        );
        let scrolled = controller.with(|c| c.scroll_controller().vertical());
        assert!(
            scrolled > 0.0,
            "single-finger touch swipe must advance vertical scroll, got {scrolled:?}"
        );

        // Scroll back to top so Line 1 ("Line 1 alpha beta") is at y = 0 in the editor.
        controller.with_mut(|c| c.set_cursor_offset(0));
        session.frames(2);

        // 2. Touch long-press on "alpha" (field offset (16, 24) + padding 16 => editor origin (32, 40)).
        let alpha_mid = controller
            .with(|c| c.visual_cursor_for_offset("Line 1 al".len()))
            .expect("visual cursor inside 'alpha'");
        let alpha_touch = PxPosition::from_f32_xy(
            32.0 + alpha_mid.x.to_f32(),
            40.0 + alpha_mid.y.to_f32() + alpha_mid.height.to_f32() * 0.5,
        );
        session.touch_start(2, alpha_touch);
        session.frames(2);
        session.advance(Duration::from_millis(500));
        session.frames(2);
        session.touch_end(2);
        session.frames(2);

        assert_eq!(
            controller.with(|c| c.selected_text()),
            Some("alpha".to_string()),
            "touch long-press must select the word under the finger"
        );

        // Dismiss the desktop fallback popup menu with an Escape key or close so we can drag the End teardrop handle directly.
        // Wait: on desktop UiTest (where native text_context_menu::is_supported() is false), the fallback menu opened;
        // find the End handle's tip in window coordinates and drag it right onto "beta"!
        let end_rect = controller
            .with(|c| c.visual_cursor_for_offset(c.selection_range().end))
            .expect("end handle visual cursor");
        // Editor origin is (32, 40); End teardrop handle occupies [tip_x..tip_x+44, tip_y..tip_y+44].
        let handle_grab = PxPosition::from_f32_xy(
            32.0 + end_rect.x.to_f32() + 8.0,
            40.0 + (end_rect.y + end_rect.height).to_f32() + 8.0,
        );
        session.touch_start(3, handle_grab);
        session.frames(1);
        session.touch_move(
            3,
            PxPosition::from_f32_xy(handle_grab.x + 48.0, handle_grab.y),
        );
        session.frames(2);
        session.touch_end(3);
        session.frames(2);

        let extended = controller.with(|c| c.selected_text()).unwrap_or_default();
        assert!(
            extended.starts_with("alpha ") && extended.len() > "alpha ".len(),
            "dragging the End teardrop handle rightward must extend the selection into 'beta', got {extended:?}"
        );
    }

    #[tessera]
    fn high_dpi_touch_lifecycle_fixture(
        field_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    ) {
        let controller = remember(|| {
            let mut c = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
            c.set_text(
                "Line 1 alpha beta gamma delta\nLine 2 epsilon zeta eta theta\nLine 3 iota kappa lambda mu\nLine 4 nu xi omicron pi\nLine 5 rho sigma tau upsilon\nLine 6 phi chi psi omega",
            );
            c
        });
        field_probe.set(Some(controller));

        crate::md3::theme::material_theme().child(move || {
            column()
                .modifier(Modifier::new().fill_max_size().padding_all(Dp(16.0)))
                .children(move || {
                    boxed().modifier(Modifier::new().fill_max_width().height(Dp(60.0)));
                    crate::md3::button::button()
                        .on_click(move || {
                            controller.with_mut(|c| c.set_text("cleared by helper"));
                        })
                        .child(|| {
                            text("ClearHelper");
                        });
                    spacer().modifier(Modifier::new().height(Dp(16.0)));
                    text_field()
                        .modifier(Modifier::new().fill_max_width())
                        .line_limit(TextFieldLineLimit::MultiLine)
                        .min_lines(3)
                        .max_lines(3)
                        .controller(controller);
                });
        });
    }

    #[test]
    fn high_dpi_touch_tap_slop_quick_scroll_and_focus_lifecycle_behave_cleanly() {
        let field_probe = tessera_ui::testing::TestProbe::default();
        let probe = field_probe.clone();
        let mut session = UiTest::new()
            .scale_factor(3.5)
            .viewport(1440, 2400)
            .with_render_graph()
            .content(move || high_dpi_touch_lifecycle_fixture(probe.clone()));
        session.frames(2);
        let controller = field_probe.get().unwrap();
        let editor_bounds = session.node("text_edit_core").bounds();
        let button_bounds = session.node("ClearHelper").bounds();

        let field_pt = PxPosition::from_f32_xy(
            (editor_bounds.x + editor_bounds.width / 2).to_f32(),
            (editor_bounds.y + editor_bounds.height / 2).to_f32(),
        );
        session.touch_start(1, field_pt);
        session.frames(1);
        session.touch_move(1, PxPosition::from_f32_xy(field_pt.x + 21.0, field_pt.y));
        session.frames(1);
        session.touch_end(1);
        session.frames(2);
        assert!(
            controller.with(|c| c.is_focused()),
            "6.0dp thumb roll at 3.5x density must still register as a valid touch tap"
        );

        session.advance(Duration::from_millis(100));
        session.touch_start(2, field_pt);
        session.frames(1);
        session.touch_move(2, PxPosition::from_f32_xy(field_pt.x, field_pt.y - 100.0));
        session.frames(2);
        session.touch_end(2);
        session.frames(2);
        assert!(
            !controller.with(|c| c.has_selection()),
            "tapping then swiping within 300ms must scroll rather than drag-selecting words"
        );
        let scrolled = controller.with(|c| c.scroll_controller().vertical());
        assert!(
            scrolled > 0.0,
            "tap-then-swipe must advance vertical scroll, got {scrolled:?}"
        );

        controller.with_mut(|c| {
            c.scroll_vertical_by(-10_000.0);
            c.set_cursor_offset(0);
        });
        session.frames(2);
        let alpha_rect = controller
            .with(|c| c.visual_cursor_for_offset("Line 1 al".len()))
            .expect("visual cursor inside 'alpha'");
        let tap_a = PxPosition::from_f32_xy(
            editor_bounds.x.to_f32() + alpha_rect.x.to_f32(),
            editor_bounds.y.to_f32() + alpha_rect.y.to_f32() + alpha_rect.height.to_f32() * 0.5,
        );
        let tap_b = PxPosition::from_f32_xy(tap_a.x + 63.0, tap_a.y);

        session.advance(Duration::from_millis(400));
        session.touch_start(3, tap_a);
        session.frames(1);
        session.touch_end(3);
        session.advance(Duration::from_millis(150));
        session.touch_start(4, tap_b);
        session.frames(1);
        session.touch_end(4);
        session.frames(2);
        assert!(
            !controller.with(|c| c.has_selection()),
            "tapping 18dp away within 150ms to adjust caret placement must not select the whole word"
        );

        session.advance(Duration::from_millis(400));
        session.touch_start(5, tap_a);
        session.frames(1);
        session.touch_end(5);
        session.advance(Duration::from_millis(150));
        session.touch_start(6, PxPosition::from_f32_xy(tap_a.x + 14.0, tap_a.y));
        session.frames(1);
        session.touch_end(6);
        session.frames(2);
        assert_eq!(
            controller.with(|c| c.selected_text()),
            Some("alpha".to_string()),
            "stationary touch double-tap within 12dp must select the word"
        );

        // Dismiss the desktop fallback popup menu before testing direct touch routing to siblings.
        if !tessera_platform::text_context_menu::is_supported() {
            session.touch_start(7, PxPosition::from_f32_xy(400.0, 140.0));
            session.frames(1);
            session.touch_end(7);
            session.frames(2);
        }

        let button_center = PxPosition::from_f32_xy(
            (button_bounds.x + button_bounds.width / 2).to_f32(),
            (button_bounds.y + button_bounds.height / 2).to_f32(),
        );
        session.advance(Duration::from_millis(400));
        session.touch_start(8, button_center);
        session.frames(1);
        session.touch_end(8);
        session.frames(2);
        assert_eq!(controller.with(|c| c.text()), "cleared by helper");
        assert!(
            controller.with(|c| c.is_focused()),
            "touching a helper button must preserve text_field focus and keep IME active"
        );

        session.touch_start(9, PxPosition::from_f32_xy(400.0, 140.0));
        session.frames(1);
        session.touch_end(9);
        session.frames(2);
        assert!(
            !controller.with(|c| c.is_focused()),
            "touching unclaimed blank background space must clear text_field focus"
        );
    }

    #[tessera]
    fn touch_scroll_physics_fixture(
        field_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
        input_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    ) {
        let long_lines = (1..=45)
            .map(|i| format!("Line {i:02} alpha beta gamma delta epsilon"))
            .collect::<Vec<_>>()
            .join("\n");
        let long_for_input = long_lines.clone();
        let field_controller = remember(move || {
            let mut c = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
            c.set_text(&long_lines);
            c
        });
        let input_controller = remember(move || {
            let mut c = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
            c.set_text(&long_for_input);
            c
        });
        field_probe.set(Some(field_controller));
        input_probe.set(Some(input_controller));

        crate::md3::theme::material_theme().child(move || {
            column()
                .modifier(Modifier::new().fill_max_size().padding_all(Dp(16.0)))
                .children(move || {
                    text_field()
                        .modifier(Modifier::new().fill_max_width())
                        .line_limit(TextFieldLineLimit::MultiLine)
                        .min_lines(3)
                        .max_lines(3)
                        .controller(field_controller);
                    spacer().modifier(Modifier::new().height(Dp(24.0)));
                    crate::md3::text_input::text_input()
                        .modifier(Modifier::new().fill_max_width())
                        .single_line(false)
                        .min_lines(3)
                        .max_lines(3)
                        .controller(input_controller);
                });
        });
    }

    #[test]
    fn touch_fling_momentum_and_pointer_capture_outside_bounds_scroll_cleanly() {
        let field_probe = tessera_ui::testing::TestProbe::default();
        let input_probe = tessera_ui::testing::TestProbe::default();
        let fp = field_probe.clone();
        let ip = input_probe.clone();
        let mut session = UiTest::new()
            .viewport(420, 640)
            .with_render_graph()
            .content(move || touch_scroll_physics_fixture(fp.clone(), ip.clone()));
        session.frames(2);

        let field_controller = field_probe.get().unwrap();
        let input_controller = input_probe.get().unwrap();
        let field_bounds = session.node("text_field").bounds();
        let input_bounds = session.node("text_input").bounds();
        let scroll_px =
            |ctrl: State<TextInputController>| ctrl.with(|c| c.scroll_controller().vertical());

        let start = PxPosition::from_f32_xy(
            (field_bounds.x + field_bounds.width / 2).to_f32(),
            (field_bounds.y + field_bounds.height - Px(12)).to_f32(),
        );
        session.touch_start(1, start);
        session.frames(1);
        for step in 1..=6 {
            session.touch_move(
                1,
                PxPosition::from_f32_xy(start.x, start.y - (step as f32) * 32.0),
            );
            session.frames(1);
        }
        let scroll_while_outside = scroll_px(field_controller);
        session.touch_move(1, PxPosition::from_f32_xy(start.x, -120.0));
        session.frames(1);
        let scroll_after_outside_move = scroll_px(field_controller);
        assert!(
            scroll_after_outside_move > scroll_while_outside + 15.0,
            "active touch scroll must stay captured after thumb leaves field bounds ({scroll_while_outside} -> {scroll_after_outside_move})"
        );

        session.touch_end(1);
        session.frames(1);
        let at_release = scroll_px(field_controller);
        session.frames(12);
        let after_coast = scroll_px(field_controller);
        assert!(
            after_coast > at_release + 40.0,
            "multiline text_field must coast with inertial momentum after touch lift ({at_release} -> {after_coast})"
        );

        let input_start = PxPosition::from_f32_xy(
            (input_bounds.x + input_bounds.width / 2).to_f32(),
            (input_bounds.y + input_bounds.height - Px(12)).to_f32(),
        );
        session.touch_start(2, input_start);
        session.frames(1);
        for step in 1..=5 {
            session.touch_move(
                2,
                PxPosition::from_f32_xy(input_start.x, input_start.y - (step as f32) * 28.0),
            );
            session.frames(1);
        }
        session.touch_end(2);
        session.frames(1);
        let input_at_release = scroll_px(input_controller);
        session.frames(12);
        let input_after_coast = scroll_px(input_controller);
        assert!(
            !input_controller.with(|c| c.has_selection()),
            "standalone text_input touch swipe must scroll without drag-selecting text"
        );
        assert!(
            input_after_coast > input_at_release + 30.0,
            "standalone text_input must also coast with inertial momentum ({input_at_release} -> {input_after_coast})"
        );
    }

    #[tessera]
    fn single_line_axis_lock_fixture(
        page_probe: tessera_ui::testing::TestProbe<
            Option<State<crate::md3::scrollable::ScrollableController>>,
        >,
        field_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    ) {
        let page_scroll = remember(crate::md3::scrollable::ScrollableController::new);
        let field_controller = remember(|| {
            let mut c = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
            c.set_text("https://tessera-ui.dev/very/long/url/that/overflows/horizontally/across/single/line/viewport/1234567890");
            c
        });
        page_probe.set(Some(page_scroll));
        field_probe.set(Some(field_controller));

        crate::md3::theme::material_theme().child(move || {
            layout(tessera_ui::layout::Stack)
                .modifier(
                    Modifier::new()
                        .width(Dp(260.0))
                        .height(Dp(180.0))
                        .vertical_scroll(page_scroll),
                )
                .child(move || {
                    column().children(move || {
                        text_field()
                            .modifier(Modifier::new().width(Dp(220.0)))
                            .line_limit(TextFieldLineLimit::SingleLine)
                            .controller(field_controller);
                        spacer().modifier(Modifier::new().height(Dp(500.0)));
                    });
                });
        });
    }

    #[test]
    fn single_line_touch_axis_lock_prevents_horizontal_jitter_during_vertical_page_scroll() {
        let page_probe = tessera_ui::testing::TestProbe::default();
        let field_probe = tessera_ui::testing::TestProbe::default();
        let pp = page_probe.clone();
        let fp = field_probe.clone();
        let mut session = UiTest::new()
            .viewport(300, 240)
            .with_render_graph()
            .content(move || single_line_axis_lock_fixture(pp.clone(), fp.clone()));
        session.frames(2);

        let page = page_probe.get().unwrap();
        let field = field_probe.get().unwrap();
        let field_bounds = session.node("text_field").bounds();
        let origin = PxPosition::from_f32_xy(
            (field_bounds.x + field_bounds.width / 2).to_f32(),
            (field_bounds.y + field_bounds.height / 2).to_f32(),
        );

        session.touch_start(1, origin);
        session.frames(1);
        session.touch_move(1, PxPosition::from_f32_xy(origin.x - 16.0, origin.y - 60.0));
        session.frames(1);
        session.touch_move(
            1,
            PxPosition::from_f32_xy(origin.x - 28.0, origin.y - 110.0),
        );
        session.frames(2);
        session.touch_end(1);
        session.frames(4);

        assert_eq!(
            field.with(|c| c.scroll_controller().horizontal()),
            0.0,
            "predominantly vertical touch swipe over single-line field must lock vertically with 0px horizontal jitter"
        );
        assert!(
            page.with(|c| c.child_position().y) < -40.0,
            "vertical touch swipe over single-line field must scroll the parent vertical container"
        );

        session.frames(35);
        page.with_mut(|c| c.set_scroll_position(PxPosition::ZERO));
        session.frames(2);
        let field_bounds = session.node("text_field").bounds();
        let h_origin = PxPosition::from_f32_xy(
            (field_bounds.x + field_bounds.width - Px(24)).to_f32(),
            (field_bounds.y + field_bounds.height / 2).to_f32(),
        );
        session.advance(Duration::from_millis(400));
        session.touch_start(2, h_origin);
        session.frames(1);
        for step in 1..=4 {
            session.touch_move(
                2,
                PxPosition::from_f32_xy(h_origin.x - (step as f32) * 35.0, h_origin.y - 4.0),
            );
            session.frames(1);
        }
        session.touch_end(2);
        session.frames(1);
        let h_at_release = field.with(|c| c.scroll_controller().horizontal());
        session.frames(10);
        let h_after_coast = field.with(|c| c.scroll_controller().horizontal());
        assert!(
            h_at_release > 20.0 && h_after_coast > h_at_release + 15.0,
            "horizontal touch swipe on single-line field must scroll and fling horizontally ({h_at_release} -> {h_after_coast})"
        );
    }

    #[tessera]
    fn nested_scroll_and_overscroll_fixture(
        field_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
        post_scroll_y: tessera_ui::testing::TestProbe<f32>,
        post_fling_y: tessera_ui::testing::TestProbe<f32>,
        attach_connection: bool,
    ) {
        let controller = remember(|| {
            let mut c = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
            c.set_text("Line 1\nLine 2\nLine 3\nLine 4\nLine 5\nLine 6");
            c
        });
        field_probe.set(Some(controller));

        let ps = post_scroll_y.clone();
        let pf = post_fling_y.clone();
        let connection = NestedScrollConnection::new()
            .with_post_scroll_handler(CallbackWith::new(
                move |input: crate::nested_scroll::PostScrollInput| {
                    ps.with_mut(|acc| *acc += input.available.y);
                    input.available
                },
            ))
            .with_post_fling_handler(CallbackWith::new(
                move |vel: crate::nested_scroll::ScrollVelocity| {
                    pf.with_mut(|acc| *acc += vel.y);
                    vel
                },
            ));

        let root_mod = if attach_connection {
            Modifier::new().fill_max_size().nested_scroll(connection)
        } else {
            Modifier::new().fill_max_size()
        };

        crate::md3::theme::material_theme().child(move || {
            column().modifier(root_mod).children(move || {
                text_field()
                    .modifier(Modifier::new().width(Dp(240.0)))
                    .line_limit(TextFieldLineLimit::MultiLine)
                    .min_lines(3)
                    .max_lines(3)
                    .controller(controller);
            });
        });
    }

    #[test]
    fn nested_scroll_handoff_and_boundary_overscroll_relaxation_work_for_touch_fields() {
        let field_probe = tessera_ui::testing::TestProbe::default();
        let post_scroll_y = tessera_ui::testing::TestProbe::default();
        let post_fling_y = tessera_ui::testing::TestProbe::default();
        let fp = field_probe.clone();
        let ps = post_scroll_y.clone();
        let pf = post_fling_y.clone();
        let mut session = UiTest::new()
            .viewport(320, 240)
            .with_render_graph()
            .content(move || {
                nested_scroll_and_overscroll_fixture(fp.clone(), ps.clone(), pf.clone(), true)
            });
        session.frames(2);
        let bounds = session.node("text_field").bounds();
        let center = PxPosition::from_f32_xy(
            (bounds.x + bounds.width / 2).to_f32(),
            (bounds.y + bounds.height - Px(10)).to_f32(),
        );

        session.touch_start(1, center);
        session.frames(1);
        for step in 1..=5 {
            session.touch_move(
                1,
                PxPosition::from_f32_xy(center.x, center.y - (step as f32) * 36.0),
            );
            session.frames(1);
        }
        session.touch_end(1);
        session.frames(16);

        assert!(
            post_scroll_y.get() < -10.0,
            "ancestor NestedScrollConnection must receive unconsumed post_scroll delta past editor bottom, got {}",
            post_scroll_y.get()
        );

        let fp2 = tessera_ui::testing::TestProbe::default();
        let ps2 = tessera_ui::testing::TestProbe::default();
        let pf2 = tessera_ui::testing::TestProbe::default();
        let fp2_c = fp2.clone();
        let mut standalone = UiTest::new()
            .viewport(320, 240)
            .with_render_graph()
            .content(move || {
                nested_scroll_and_overscroll_fixture(fp2_c.clone(), ps2.clone(), pf2.clone(), false)
            });
        standalone.frames(2);
        let standalone_ctrl = fp2.get().unwrap();
        let s_bounds = standalone.node("text_field").bounds();
        let s_center = PxPosition::from_f32_xy(
            (s_bounds.x + s_bounds.width / 2).to_f32(),
            (s_bounds.y + Px(20)).to_f32(),
        );

        standalone.touch_start(1, s_center);
        standalone.frames(1);
        standalone.touch_move(1, PxPosition::from_f32_xy(s_center.x, s_center.y + 50.0));
        standalone.frames(2);
        let pulled = standalone_ctrl.with(|c| c.overscroll_offset().1);
        assert!(
            pulled > 2.0,
            "pulling down at top boundary of standalone text_field must produce rubber-band overscroll, got {pulled}"
        );
        standalone.touch_end(1);
        standalone.frames(30);
        assert_eq!(
            standalone_ctrl.with(|c| c.overscroll_offset()),
            (0.0, 0.0),
            "released boundary overscroll must relax smoothly back to zero"
        );
    }

    #[tessera]
    fn ime_avoidance_and_growing_editor_fixture(
        scroll_probe: tessera_ui::testing::TestProbe<
            Option<State<crate::md3::scrollable::ScrollableController>>,
        >,
        growing_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
        bottom_probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
    ) {
        use crate::md3::modifier::ModifierExt as _;

        let scroll = remember(crate::md3::scrollable::ScrollableController::new);
        let growing = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
        let bottom = remember(|| {
            let mut c = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
            c.set_text("Bottom field");
            c
        });
        scroll_probe.set(Some(scroll));
        growing_probe.set(Some(growing));
        bottom_probe.set(Some(bottom));

        crate::md3::theme::material_theme().child(move || {
            crate::column::column()
                .modifier(Modifier::new().fill_max_size().vertical_scroll(scroll))
                .children(move || {
                    spacer().modifier(Modifier::new().height(Dp(140.0)));
                    text_field()
                        .line_limit(TextFieldLineLimit::MultiLine)
                        .min_lines(2)
                        .controller(growing)
                        .modifier(Modifier::new().width(Dp(260.0)));
                    spacer().modifier(Modifier::new().height(Dp(160.0)));
                    text_field()
                        .line_limit(TextFieldLineLimit::SingleLine)
                        .controller(bottom)
                        .modifier(Modifier::new().width(Dp(260.0)));
                    spacer().modifier(Modifier::new().height(Dp(400.0)));
                });
        });
    }

    #[test]
    fn ime_insets_growth_reveals_focused_bottom_field_and_multiline_typing_keeps_caret_above_ime() {
        let scroll_probe = tessera_ui::testing::TestProbe::default();
        let growing_probe = tessera_ui::testing::TestProbe::default();
        let bottom_probe = tessera_ui::testing::TestProbe::default();
        let sp = scroll_probe.clone();
        let gp = growing_probe.clone();
        let bp = bottom_probe.clone();
        let mut session = UiTest::new().viewport(360, 480).content(move || {
            ime_avoidance_and_growing_editor_fixture(sp.clone(), gp.clone(), bp.clone());
        });
        session.frames(3);
        let scroll = scroll_probe.get().unwrap();
        let growing = growing_probe.get().unwrap();
        let bottom = bottom_probe.get().unwrap();

        // Initially at y ~350..406 inside a 480px window (no IME open yet), focusing needs no scroll.
        session.run(|| bottom.with(|c| c.request_focus()));
        session.frames(2);
        assert!(bottom.with(|c| c.focus_handler().is_focused()));
        assert_eq!(scroll.with(|s| s.child_position().y), 0.0);

        // When the soft keyboard rises by 220dp (leaving 0..260px unoccluded), the active bottom field
        // automatically scrolls above the keyboard without any new tap!
        session.run(|| {
            tessera_ui::WindowInsetsController::current().set(
                tessera_ui::Insets::default(),
                tessera_ui::Insets::bottom(Dp(220.0)),
            );
        });
        session.frames(4);
        let scrolled_for_ime = scroll.with(|s| s.child_position().y);
        assert!(
            scrolled_for_ime < -120.0,
            "rising WindowInsets::Ime must reveal the focused bottom field above the keyboard, got child_position.y = {scrolled_for_ime}"
        );

        // Reset scroll to top and focus the auto-growing multiline editor (max_lines unset) while IME=220dp.
        session.run(|| {
            scroll.with_mut(|s| s.set_scroll_position(PxPosition::ZERO));
            growing.with(|c| c.request_focus());
        });
        session.frames(3);
        let base_scroll = scroll.with(|s| s.child_position().y);

        // Typing 8 newlines grows the multiline editor downward past the 260px unoccluded IME ceiling;
        // caret sub-rect BringIntoView must scroll the outer page to keep the caret above the keyboard.
        for idx in 1..=8 {
            session.inject_text(&format!("Line {idx}\n"));
            session.frames(2);
        }
        let after_typing_scroll = scroll.with(|s| s.child_position().y);
        assert!(
            after_typing_scroll < base_scroll - 100.0,
            "typing newlines in an auto-growing multiline editor must advance outer scroll above IME: before={base_scroll}, after={after_typing_scroll}"
        );
    }

    #[tessera]
    fn ime_sync_and_undo_fixture(
        probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
        clear_on_submit: bool,
    ) {
        let controller = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
        probe.set(Some(controller));
        crate::md3::theme::material_theme().child(move || {
            text_field()
                .line_limit(TextFieldLineLimit::SingleLine)
                .controller(controller)
                .on_submit(move || {
                    if clear_on_submit {
                        controller.with_mut(|c| c.set_text(""));
                    }
                });
        });
    }

    #[test]
    fn external_set_text_and_submit_clear_sync_ime_request_and_text_state_coalesces_word_undo() {
        let probe = tessera_ui::testing::TestProbe::default();
        let p = probe.clone();
        let mut session = UiTest::new().viewport(320, 160).content(move || {
            ime_sync_and_undo_fixture(p.clone(), true);
        });
        session.frames(2);
        let controller = probe.get().unwrap();
        session.run(|| controller.with(|c| c.request_focus()));
        session.frames(2);

        // 1) Rapid Android Ime::TextState typing of "hello" without composition coalesces into 1 word Undo.
        for prefix in ["h", "he", "hel", "hell", "hello"] {
            session.inject_ime_event(winit::event::Ime::TextState(winit::event::ImeTextState {
                text: prefix.into(),
                selection: prefix.len()..prefix.len(),
                composition: None,
            }));
            session.frames(1);
        }
        assert_eq!(controller.with(|c| c.text()), "hello");
        assert!(session.run(|| controller.with_mut(|c| c.undo())));
        assert_eq!(
            controller.with(|c| c.text()),
            "",
            "rapid Ime::TextState typing of 'hello' must coalesce into a single word-level undo step"
        );
        assert!(session.run(|| controller.with_mut(|c| c.redo())));
        assert_eq!(controller.with(|c| c.text()), "hello");

        // 2) Active composition + programmatic controller.set_text("") on an idle frame publishes
        // empty text_state with composition=None and ImeChangeCause::Other.
        session.inject_ime_event(winit::event::Ime::TextState(winit::event::ImeTextState {
            text: "draft".into(),
            selection: 5..5,
            composition: Some(0..5),
        }));
        session.frames(1);
        assert_eq!(
            session.ime_request().map(|r| r.text_state.text.as_str()),
            Some("draft")
        );
        session.run(|| controller.with_mut(|c| c.set_text("")));
        session.frames(1);
        let published = session
            .ime_request()
            .expect("focused editor publishes ImeRequest");
        assert_eq!(published.text_state.text, "");
        assert_eq!(published.text_state.selection, 0..0);
        assert_eq!(published.text_state.composition, None);
        assert_eq!(
            published.change_cause(),
            winit::event::ImeChangeCause::Other
        );

        // 3) Gboard Submit action whose on_submit clears controller.set_text("") also publishes Other.
        session.inject_ime_event(winit::event::Ime::TextState(winit::event::ImeTextState {
            text: "send me".into(),
            selection: 7..7,
            composition: Some(0..7),
        }));
        session.frames(1);
        session.inject_ime_event(winit::event::Ime::Action(winit::event::ImeAction::Submit));
        session.frames(2);
        let after_submit = session
            .ime_request()
            .expect("focused editor stays active after submit");
        assert_eq!(after_submit.text_state.text, "");
        assert_eq!(after_submit.text_state.composition, None);
        assert_eq!(
            after_submit.change_cause(),
            winit::event::ImeChangeCause::Other
        );
    }

    #[test]
    fn text_field_keyboard_options_defaults_secure_promotion_and_ime_next_previous() {
        #[derive(Clone, Default, PartialEq)]
        struct FieldOptionsProbe {
            email: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
            pin: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
            notes: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
            sent: tessera_ui::testing::TestProbe<usize>,
        }

        #[tessera]
        fn options_fixture(probe: FieldOptionsProbe) {
            crate::md3::theme::material_theme()
                .theme(MaterialTheme::default)
                .child(move || {
                    let email = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
                    let pin = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
                    let notes = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
                    probe.email.set(Some(email));
                    probe.pin.set(Some(pin));
                    probe.notes.set(Some(notes));
                    let sent = probe.sent.clone();
                    column().children(move || {
                        let sent = sent.clone();
                        text_field()
                            .controller(email)
                            .label("Email")
                            .keyboard_type(KeyboardType::Email)
                            .ime_action(ImeAction::Next)
                            .on_change(|v| v);
                        text_field()
                            .secure()
                            .controller(pin)
                            .label("PIN")
                            .keyboard_type(KeyboardType::Number)
                            .ime_action(ImeAction::Next)
                            .on_change(|v| v);
                        text_field()
                            .controller(notes)
                            .label("Message")
                            .line_limit(TextFieldLineLimit::MultiLine)
                            .capitalization(KeyboardCapitalization::Sentences)
                            .ime_action(ImeAction::Send)
                            .on_submit(move || sent.with_mut(|n| *n += 1))
                            .on_change(|v| v);
                    });
                });
        }

        let probe = FieldOptionsProbe::default();
        let fixture_probe = probe.clone();
        let mut session = UiTest::new()
            .viewport(400, 360)
            .content(move || options_fixture(fixture_probe.clone()));
        session.frames(3);
        let email = probe.email.get().expect("email controller");
        let pin = probe.pin.get().expect("pin controller");
        let notes = probe.notes.get().expect("notes controller");

        // Touch-focusing the email field publishes Email keyboard type, auto_correct=false, and Next action.
        session.touch_start(1, PxPosition::from_f32_xy(60.0, 28.0));
        session.touch_end(1);
        session.frames(2);
        assert!(email.with(|c| c.focus_handler().is_focused()));
        let email_req = session.ime_request().expect("email IME request");
        assert_eq!(email_req.keyboard_type, KeyboardType::Email);
        assert_eq!(email_req.ime_action, ImeAction::Next);
        assert!(!email_req.auto_correct);
        assert_eq!(email_req.options.action, winit::event::ImeAction::Next);

        // Active IME preedit is finalized and focus advances to PIN on Ime::Action(Next).
        session.inject_ime_event(winit::event::Ime::TextState(winit::event::ImeTextState {
            text: "a@b.co".into(),
            selection: 6..6,
            composition: Some(4..6),
        }));
        session.frames(1);
        session.inject_ime_event(winit::event::Ime::Action(winit::event::ImeAction::Next));
        session.frames(2);
        assert!(email.with(|c| c.composition().is_none()));
        assert!(pin.with(|c| c.focus_handler().is_focused()));

        // Secure + KeyboardType::Number automatically promotes to NumberPassword with Password purpose.
        let pin_req = session.ime_request().expect("PIN IME request");
        assert_eq!(pin_req.keyboard_type, KeyboardType::NumberPassword);
        assert_eq!(pin_req.options.purpose, winit::window::ImePurpose::Password);
        assert!(!pin_req.auto_correct);
        assert_eq!(pin_req.capitalization, KeyboardCapitalization::None);

        // Next advances to multiline message field with Sentences capitalization, auto_correct=true, and Send action.
        session.inject_ime_event(winit::event::Ime::Action(winit::event::ImeAction::Next));
        session.frames(2);
        assert!(notes.with(|c| c.focus_handler().is_focused()));
        let notes_req = session.ime_request().expect("notes IME request");
        assert_eq!(notes_req.keyboard_type, KeyboardType::Text);
        assert_eq!(notes_req.ime_action, ImeAction::Send);
        assert_eq!(notes_req.capitalization, KeyboardCapitalization::Sentences);
        assert!(notes_req.auto_correct);
        assert!(notes_req.multiline);
        assert_eq!(notes_req.options.action, winit::event::ImeAction::Submit);

        session.inject_ime_event(winit::event::Ime::Action(winit::event::ImeAction::Submit));
        session.frames(2);
        assert_eq!(probe.sent.get(), 1);

        // Ime::Action(Previous) navigates back to PIN.
        session.inject_ime_event(winit::event::Ime::Action(winit::event::ImeAction::Previous));
        session.frames(2);
        assert!(pin.with(|c| c.focus_handler().is_focused()));
    }

    #[test]
    fn touch_long_press_defers_menu_until_release_while_showing_magnifier_and_flipping_at_top_edge()
    {
        let viewport_bounds = tessera_ui::FloatRect {
            x: 0.0,
            y: 0.0,
            width: 360.0,
            height: 240.0,
        };
        let top_origin = compute_magnifier_popup_origin(
            PxPosition::from_f32_xy(10.0, 20.0),
            24.0,
            viewport_bounds,
            (116.0, 48.0),
            36.0,
            8.0,
        );
        assert_eq!(
            top_origin.x, 8.0,
            "magnifier near left screen edge must clamp horizontally to 8dp margin"
        );
        assert!(
            top_origin.y > 20.0,
            "magnifier on a top-edge line must flip below the caret instead of clipping off-screen, got y={}",
            top_origin.y
        );
        let lower_origin = compute_magnifier_popup_origin(
            PxPosition::from_f32_xy(355.0, 140.0),
            24.0,
            viewport_bounds,
            (116.0, 48.0),
            36.0,
            8.0,
        );
        assert_eq!(
            lower_origin.x,
            360.0 - 116.0 - 8.0,
            "magnifier near right screen edge must clamp horizontally to 8dp margin"
        );
        assert!(
            lower_origin.y < 140.0,
            "magnifier with sufficient headroom must float above the active line, got y={}",
            lower_origin.y
        );

        let controller_probe = tessera_ui::testing::TestProbe::default();
        let probe = controller_probe.clone();
        let mut session = UiTest::new()
            .viewport(360, 220)
            .with_render_graph()
            .content(move || {
                single_line_drag_ux_fixture("alpha beta gamma".to_string(), probe.clone())
            });
        session.frames(2);
        let controller = controller_probe.get().expect("controller");
        let editor_bounds = session.node("text_edit_core").bounds();
        let alpha_rect = controller
            .with(|c| c.visual_cursor_for_offset(2))
            .expect("caret inside 'alpha'");
        let alpha_pt = PxPosition::from_f32_xy(
            editor_bounds.x.to_f32() + alpha_rect.x.to_f32(),
            editor_bounds.y.to_f32() + alpha_rect.y.to_f32() + alpha_rect.height.to_f32() * 0.5,
        );
        let beta_rect = controller
            .with(|c| c.visual_cursor_for_offset(8))
            .expect("caret inside 'beta'");
        let beta_pt =
            PxPosition::from_f32_xy(editor_bounds.x.to_f32() + beta_rect.x.to_f32(), alpha_pt.y);

        let has_open_menu = |s: &UiTest| {
            s.accessibility_snapshot()
                .expect("accessibility tree")
                .nodes
                .iter()
                .any(|(_, node)| node.role() == tessera_ui::accesskit::Role::MenuItem)
        };
        let has_placed_node = |s: &UiTest, name: &str| {
            s.inspect_components()
                .nodes()
                .iter()
                .any(|n| n.name() == name && n.layout_coordinates().is_some())
        };

        // Hold finger down for 510ms without releasing: word is selected and magnifier popup builds,
        // while the context menu stays deferred until finger release.
        session.touch_start(1, alpha_pt);
        session.frames(2);
        session.advance(Duration::from_millis(510));
        session.frames(2);
        assert_eq!(
            controller.with(|c| c.selected_text()),
            Some("alpha".to_string())
        );
        assert!(
            has_placed_node(&session, "touch_magnifier_popup"),
            "touch magnifier popup must be active during post-long-press drag"
        );
        if !tessera_platform::text_context_menu::is_supported() {
            assert!(
                !has_open_menu(&session),
                "floating context menu must remain deferred while finger is still held down after long-press"
            );
        }

        // Drag rightward across "beta" while finger stays down: selection extends smoothly without menu flicker.
        session.touch_move(1, beta_pt);
        session.frames(2);
        assert_eq!(
            controller.with(|c| c.selected_text()),
            Some("alpha beta".to_string())
        );
        assert!(has_placed_node(&session, "touch_magnifier_popup"));
        if !tessera_platform::text_context_menu::is_supported() {
            assert!(!has_open_menu(&session));
        }

        // Releasing the finger dismisses the magnifier and presents the context menu once at the final bounds.
        session.touch_end(1);
        session.frames(2);
        assert!(
            !has_placed_node(&session, "touch_magnifier_popup"),
            "releasing finger must dismiss the touch magnifier"
        );
        if !tessera_platform::text_context_menu::is_supported() {
            assert!(
                has_open_menu(&session),
                "releasing finger after touch long-press selection must present the context menu"
            );
        }
    }

    #[test]
    fn touch_handle_cross_over_and_soft_wrap_affinity_place_handles_accurately() {
        // 1) Soft-wrap boundary affinity: Upstream stays at end of line 0 while Downstream lands at x=0 on line 1.
        #[tessera]
        fn narrow_wrap_fixture(
            probe: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
        ) {
            let controller = remember(|| {
                let mut c = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
                c.set_text("0123456789abcdefghij0123456789");
                c
            });
            probe.set(Some(controller));
            crate::md3::theme::material_theme().child(move || {
                text_field()
                    .line_limit(TextFieldLineLimit::MultiLine)
                    .min_lines(3)
                    .controller(controller)
                    .modifier(Modifier::new().width(Dp(130.0)))
                    .on_change(|v| v);
            });
        }

        let wrap_probe = tessera_ui::testing::TestProbe::default();
        let wp = wrap_probe.clone();
        let mut wrap_session = UiTest::new()
            .viewport(220, 200)
            .content(move || narrow_wrap_fixture(wp.clone()));
        wrap_session.frames(2);
        let wrap_ctrl = wrap_probe.get().expect("wrap controller");
        let wrap_offset = wrap_ctrl
            .with_mut(|c| c.buffer_mut().second_line_start_offset())
            .expect("second soft-wrapped visual run");
        let upstream = wrap_ctrl
            .with(|c| {
                c.visual_cursor_for_offset_with_affinity(wrap_offset, CursorAffinity::Upstream)
            })
            .expect("upstream soft-wrap cursor");
        let downstream = wrap_ctrl
            .with(|c| {
                c.visual_cursor_for_offset_with_affinity(wrap_offset, CursorAffinity::Downstream)
            })
            .expect("downstream soft-wrap cursor");
        assert!(
            upstream.y < downstream.y && upstream.x > downstream.x && downstream.x == Px::ZERO,
            "soft-wrap boundary must resolve Upstream to end of upper line and Downstream to x=0 of lower line: upstream={upstream:?}, downstream={downstream:?}"
        );

        // 2) Start teardrop handle cross-over past End handle and back without losing handle ownership.
        let controller_probe = tessera_ui::testing::TestProbe::default();
        let probe = controller_probe.clone();
        let mut session = UiTest::new()
            .viewport(360, 220)
            .with_render_graph()
            .content(move || {
                single_line_drag_ux_fixture("alpha beta gamma".to_string(), probe.clone())
            });
        session.frames(2);
        let controller = controller_probe.get().expect("controller");
        let editor_bounds = session.node("text_edit_core").bounds();
        let beta_mid = controller
            .with(|c| c.visual_cursor_for_offset(8))
            .expect("caret inside 'beta'");
        let beta_pt = PxPosition::from_f32_xy(
            editor_bounds.x.to_f32() + beta_mid.x.to_f32(),
            editor_bounds.y.to_f32() + beta_mid.y.to_f32() + beta_mid.height.to_f32() * 0.5,
        );

        // Touch double-tap "beta" to select 6..10 and show Start + End handles.
        session.touch_start(1, beta_pt);
        session.frames(1);
        session.touch_end(1);
        session.advance(Duration::from_millis(120));
        session.touch_start(2, beta_pt);
        session.frames(1);
        session.touch_end(2);
        session.frames(2);
        assert_eq!(
            controller.with(|c| c.selected_text()),
            Some("beta".to_string())
        );

        let start_rect = controller
            .with(|c| {
                c.visual_cursor_for_offset_with_affinity(
                    c.selection_range().start,
                    CursorAffinity::Downstream,
                )
            })
            .expect("start handle rect");
        let gamma_end_rect = controller
            .with(|c| c.visual_cursor_for_offset("alpha beta gamma".len()))
            .expect("gamma end rect");
        let alpha_start_rect = controller
            .with(|c| c.visual_cursor_for_offset(0))
            .expect("alpha start rect");

        // Start handle popup spans [tip_x - 44 .. tip_x, tip_y .. tip_y + 44].
        let start_tip_x = editor_bounds.x.to_f32() + start_rect.x.to_f32();
        let start_tip_y = editor_bounds.y.to_f32() + (start_rect.y + start_rect.height).to_f32();
        let start_grab = PxPosition::from_f32_xy(start_tip_x - 8.0, start_tip_y + 8.0);
        let drag_delta_right = (editor_bounds.x.to_f32() + gamma_end_rect.x.to_f32()) - start_tip_x;
        let drag_delta_left =
            (editor_bounds.x.to_f32() + alpha_start_rect.x.to_f32()) - start_tip_x;

        session.touch_start(3, start_grab);
        session.frames(1);
        assert!(
            session
                .inspect_components()
                .nodes()
                .iter()
                .any(|n| n.name() == "touch_magnifier_popup" && n.layout_coordinates().is_some()),
            "grabbing a selection handle must activate the touch magnifier"
        );
        session.touch_move(
            3,
            PxPosition::from_f32_xy(start_grab.x + drag_delta_right, start_grab.y),
        );
        session.frames(2);
        assert_eq!(
            controller.with(|c| c.selected_text()),
            Some(" gamma".to_string()),
            "dragging Start handle past End anchor must smoothly cross over to select from 'beta'.end to 'gamma'.end"
        );

        // Drag the same held pointer back left of "beta" to cross back smoothly.
        session.touch_move(
            3,
            PxPosition::from_f32_xy(start_grab.x + drag_delta_left, start_grab.y),
        );
        session.frames(2);
        assert_eq!(
            controller.with(|c| c.selected_text()),
            Some("alpha beta".to_string()),
            "dragging the crossed-over handle back left must restore forward selection ending at 'beta'.end"
        );
        session.touch_end(3);
        session.frames(2);
    }

    #[test]
    fn cursor_handle_auto_hides_after_idle_while_range_handles_persist_and_empty_tap_opens_paste() {
        let controller_probe = tessera_ui::testing::TestProbe::default();
        let probe = controller_probe.clone();
        let mut session = UiTest::new()
            .viewport(360, 220)
            .with_render_graph()
            .content(move || single_line_drag_ux_fixture(String::new(), probe.clone()));
        session.frames(2);
        let controller = controller_probe.get().expect("controller");
        let field_bounds = session.node("text_field").bounds();
        // Tap far to the right inside the empty field (x = 180, nowhere near caret x = 0).
        let far_inside_empty = PxPosition::from_f32_xy(
            field_bounds.x.to_f32() + 180.0,
            field_bounds.y.to_f32() + 28.0,
        );

        let has_open_menu = |s: &UiTest| {
            s.accessibility_snapshot()
                .expect("accessibility tree")
                .nodes
                .iter()
                .any(|(_, node)| node.role() == tessera_ui::accesskit::Role::MenuItem)
        };
        let has_handle_popup = |s: &UiTest| {
            s.inspect_components().nodes().iter().any(|n| {
                n.name() == "touch_selection_handle_popup" && n.layout_coordinates().is_some()
            })
        };

        // First tap focuses the empty field without opening the menu.
        session.touch_start(1, far_inside_empty);
        session.frames(1);
        session.touch_end(1);
        session.frames(2);
        assert!(controller.with(|c| c.is_focused()));
        if !tessera_platform::text_context_menu::is_supported() {
            assert!(!has_open_menu(&session));
        }

        // Second tap (after double-tap window) anywhere inside the already-focused empty field opens Paste menu.
        session.advance(Duration::from_millis(450));
        session.touch_start(2, far_inside_empty);
        session.frames(1);
        session.touch_end(2);
        session.frames(2);
        if !tessera_platform::text_context_menu::is_supported()
            && tessera_platform::clipboard::has_text().unwrap_or(true)
        {
            assert!(
                has_open_menu(&session),
                "second tap anywhere inside an already-focused empty field must open Paste menu"
            );
        }

        // Populate text and tap while already focused to show collapsed TouchHandleKind::Cursor.
        session.run(|| {
            controller.with_mut(|c| {
                c.set_text("hello world");
                c.set_cursor_offset(5);
            });
        });
        session.frames(2);
        let editor_bounds = session.node("text_edit_core").bounds();
        let end_of_world = PxPosition::from_f32_xy(
            editor_bounds.x.to_f32() + 140.0,
            editor_bounds.y.to_f32() + 12.0,
        );
        session.advance(Duration::from_millis(450));
        session.touch_start(3, end_of_world);
        session.frames(1);
        session.touch_end(3);
        session.frames(2);
        assert!(
            has_handle_popup(&session),
            "repositioning caret in a focused non-empty field must show collapsed cursor handle"
        );

        // After 3.6s of inactivity (> 3.5s threshold), collapsed cursor handle auto-hides.
        session.advance(Duration::from_millis(3600));
        session.frames(2);
        assert!(
            !has_handle_popup(&session),
            "idle collapsed cursor handle must auto-hide after 3.5s"
        );

        // Double-tap "hello" to create a range selection: Start + End handles must persist past 4s.
        let hello_rect = controller
            .with(|c| c.visual_cursor_for_offset(2))
            .expect("caret inside 'hello'");
        let hello_pt = PxPosition::from_f32_xy(
            editor_bounds.x.to_f32() + hello_rect.x.to_f32(),
            editor_bounds.y.to_f32() + hello_rect.y.to_f32() + hello_rect.height.to_f32() * 0.5,
        );
        session.advance(Duration::from_millis(450));
        session.touch_start(4, hello_pt);
        session.frames(1);
        session.touch_end(4);
        session.advance(Duration::from_millis(120));
        session.touch_start(5, hello_pt);
        session.frames(1);
        session.touch_end(5);
        session.frames(2);
        assert_eq!(
            controller.with(|c| c.selected_text()),
            Some("hello".to_string())
        );
        assert!(has_handle_popup(&session));
        session.advance(Duration::from_millis(4000));
        session.frames(2);
        assert!(
            has_handle_popup(&session),
            "active range selection handles (Start/End) must not auto-hide while text stays selected"
        );
    }

    #[test]
    fn secure_password_brief_reveal_read_only_touch_selection_and_clipped_menu_rect_work() {
        // 1) Viewport-clipped native menu rect calculation (#22).
        let raw = tessera_ui::FloatRect {
            x: 40.0,
            y: 90.0,
            width: 80.0,
            height: 24.0,
        };
        let editor_win = tessera_ui::FloatRect {
            x: 20.0,
            y: 80.0,
            width: 200.0,
            height: 48.0,
        };
        let partial_clip = tessera_ui::FloatRect {
            x: 0.0,
            y: 100.0,
            width: 300.0,
            height: 200.0,
        };
        let clipped = clip_editor_menu_window_rect(raw, editor_win, Some(partial_clip), true)
            .expect("clipped");
        assert_eq!(clipped.y, 100.0);
        assert_eq!(clipped.height, 14.0);
        assert!(
            clip_editor_menu_window_rect(raw, editor_win, None, true).is_none(),
            "fully clipped-out editor inside outer scrollable (visible_window = None) must hide native menu"
        );

        // 2) Secure field brief last-character reveal (#27) and read-only touch selection (#28).
        #[derive(Clone, Default, PartialEq)]
        struct SecureReadOnlyProbe {
            secure: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
            readonly: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
        }

        #[tessera]
        fn secure_readonly_fixture(probe: SecureReadOnlyProbe) {
            let secure = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
            let readonly = remember(|| {
                let mut c = TextInputController::new(Dp(16.0), Some(Dp(24.0)));
                c.set_text("copyable token");
                c
            });
            probe.secure.set(Some(secure));
            probe.readonly.set(Some(readonly));
            crate::md3::theme::material_theme().child(move || {
                column().children(move || {
                    text_field().secure().controller(secure).on_change(|v| v);
                    text_field()
                        .read_only(true)
                        .controller(readonly)
                        .on_change(|v| v);
                });
            });
        }

        let probe = SecureReadOnlyProbe::default();
        let fp = probe.clone();
        let mut session = UiTest::new()
            .viewport(360, 220)
            .content(move || secure_readonly_fixture(fp.clone()));
        session.frames(2);
        let secure = probe.secure.get().expect("secure controller");
        let readonly = probe.readonly.get().expect("readonly controller");
        let rendered_display = |ctrl: State<TextInputController>| {
            ctrl.with(|c| {
                let raw = c.text();
                c.display_transform()
                    .map_or(raw.clone(), |t| t.call(raw).text().to_string())
            })
        };

        session.run(|| secure.with(|c| c.request_focus()));
        session.frames(2);
        session.inject_ime_event(winit::event::Ime::Commit("a".into()));
        session.frames(2);
        assert_eq!(
            rendered_display(secure),
            "a",
            "newly typed single character in secure field must briefly reveal"
        );

        session.advance(Duration::from_millis(200));
        session.inject_ime_event(winit::event::Ime::Commit("b".into()));
        session.frames(2);
        assert_eq!(
            rendered_display(secure),
            "•b",
            "typing next character must immediately mask the previous character and reveal the newest one"
        );

        session.advance(Duration::from_millis(1300));
        session.frames(2);
        assert_eq!(
            rendered_display(secure),
            "••",
            "revealed password character must automatically mask after 1.2s"
        );

        session.inject_ime_event(winit::event::Ime::Commit("xyz".into()));
        session.frames(2);
        assert_eq!(
            rendered_display(secure),
            "•••••",
            "multi-character paste/commit must mask immediately without revealing pasted characters"
        );

        let has_handle_popup = |s: &UiTest| {
            s.inspect_components().nodes().iter().any(|n| {
                n.name() == "touch_selection_handle_popup" && n.layout_coordinates().is_some()
            })
        };

        // Read-only touch single tap: focuses without IME request or collapsed cursor handle.
        let ro_rect = readonly
            .with(|c| c.visual_cursor_for_offset(10))
            .expect("caret inside 'token'");
        let ro_pt = PxPosition::from_f32_xy(
            16.0 + ro_rect.x.to_f32(),
            56.0 + 16.0 + ro_rect.y.to_f32() + ro_rect.height.to_f32() * 0.5,
        );
        session.touch_start(1, ro_pt);
        session.frames(1);
        session.touch_end(1);
        session.frames(2);
        assert!(readonly.with(|c| c.is_focused()));
        assert!(
            session.ime_request().is_none(),
            "read-only field must not request soft keyboard IME on touch tap"
        );
        assert!(
            !has_handle_popup(&session),
            "read-only field must suppress collapsed insertion cursor handle"
        );

        // Read-only touch double-tap: still selects word and shows Start/End selection handles for copying.
        session.advance(Duration::from_millis(450));
        session.touch_start(2, ro_pt);
        session.frames(1);
        session.touch_end(2);
        session.advance(Duration::from_millis(120));
        session.touch_start(3, ro_pt);
        session.frames(1);
        session.touch_end(3);
        session.frames(2);
        assert_eq!(
            readonly.with(|c| c.selected_text()),
            Some("token".to_string())
        );
        assert!(
            has_handle_popup(&session),
            "read-only field must still display Start/End handles for range selection"
        );
    }

    #[test]
    fn text_field_and_text_input_support_focus_requester_modifier_button_click_and_startup_autofocus()
     {
        #[derive(Clone, Default, PartialEq)]
        struct FocusRequesterProbe {
            requester: tessera_ui::testing::TestProbe<Option<tessera_ui::FocusRequester>>,
            query: tessera_ui::testing::TestProbe<Option<State<String>>>,
            input_controller: tessera_ui::testing::TestProbe<Option<State<TextInputController>>>,
        }

        #[tessera]
        fn button_focus_fixture(probe: FocusRequesterProbe) {
            let requester = remember(tessera_ui::FocusRequester::new).get();
            let query = remember(String::new);
            probe.requester.set(Some(requester));
            probe.query.set(Some(query));
            crate::md3::theme::material_theme().child(move || {
                column().children(move || {
                    text_field()
                        .modifier(Modifier::new().focus_requester(requester))
                        .label("Search")
                        .supporting_text("Type to search")
                        .on_change(move |value: String| {
                            query.set(value.clone());
                            value
                        });
                    crate::md3::button::button()
                        .on_click(move || requester.request_focus())
                        .child(|| text("Focus preview"));
                });
            });
        }

        let probe = FocusRequesterProbe::default();
        let fp = probe.clone();
        let mut session = UiTest::new()
            .viewport(360, 220)
            .content(move || button_focus_fixture(fp.clone()));
        session.frames(2);

        let requester = probe.requester.get().expect("requester");
        let query = probe.query.get().expect("query");
        assert!(!session.run(|| requester.is_focused()));
        assert!(session.ime_request().is_none());

        session.node("Focus preview").click();
        session.frames(2);

        assert!(
            session.run(|| requester.is_focused() && requester.has_focus()),
            "clicking button calling requester.request_focus() on text_field().modifier(focus_requester) must focus the field"
        );
        assert!(
            session.ime_request().is_some(),
            "programmatically focused text_field must publish an active ImeRequest"
        );

        session.inject_ime_event(winit::event::Ime::Commit("hello".into()));
        session.frames(2);
        assert_eq!(session.run(|| query.get()), "hello");

        // Startup auto-focus during initial `remember` (before first `sync_changes`)
        // and via `launch_once`, plus standalone `text_input().modifier(focus_requester)`.
        #[tessera]
        fn startup_autofocus_fixture(
            use_launch_once: bool,
            standalone_input: bool,
            probe: FocusRequesterProbe,
        ) {
            let requester = remember(move || {
                let r = tessera_ui::FocusRequester::new();
                if !use_launch_once {
                    r.request_focus();
                }
                r
            })
            .get();
            if use_launch_once {
                tessera_ui::launch_once(async move {
                    requester.request_focus();
                });
            }
            let query = remember(String::new);
            let input_ctrl = remember(|| TextInputController::new(Dp(16.0), Some(Dp(24.0))));
            probe.requester.set(Some(requester));
            probe.query.set(Some(query));
            probe.input_controller.set(Some(input_ctrl));

            crate::md3::theme::material_theme().child(move || {
                if standalone_input {
                    crate::md3::text_input::text_input()
                        .controller(input_ctrl)
                        .modifier(Modifier::new().focus_requester(requester))
                        .on_change(move |value: String| {
                            query.set(value.clone());
                            value
                        });
                } else {
                    text_field()
                        .modifier(Modifier::new().focus_requester(requester))
                        .label("Auto focus")
                        .on_change(move |value: String| {
                            query.set(value.clone());
                            value
                        });
                }
            });
        }

        for (use_launch_once, standalone_input) in
            [(false, false), (true, false), (false, true), (true, true)]
        {
            let probe = FocusRequesterProbe::default();
            let fp = probe.clone();
            let mut session = UiTest::new().viewport(360, 220).content(move || {
                startup_autofocus_fixture(use_launch_once, standalone_input, fp.clone())
            });
            session.frames(2);

            let requester = probe.requester.get().expect("startup requester");
            let query = probe.query.get().expect("startup query");
            let input_ctrl = probe.input_controller.get().expect("input controller");

            assert!(
                session.run(|| requester.is_focused()),
                "startup auto-focus (launch_once={use_launch_once}, standalone={standalone_input}) must focus immediately"
            );
            if standalone_input {
                assert!(
                    session.run(|| input_ctrl.with(|c| c.is_focused())),
                    "standalone text_input must keep both user FocusRequester and internal controller FocusRequester bound"
                );
            }
            assert!(
                session.ime_request().is_some(),
                "startup auto-focus (launch_once={use_launch_once}, standalone={standalone_input}) must activate ImeRequest"
            );

            session.inject_ime_event(winit::event::Ime::Commit("ready".into()));
            session.frames(2);
            assert_eq!(session.run(|| query.get()), "ready");
        }
    }
}
