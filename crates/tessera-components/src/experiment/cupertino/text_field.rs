//! Editable text fields, secure fields, search fields, and text editors.
//!
//! ## Usage
//!
//! Collect names, passwords, search terms, and longer notes in forms and settings.

use std::time::Duration;

use tessera_foundation::modifier::{ClickableArgs, ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Callback, CallbackWith, Color, Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode,
    FocusProperties, Modifier, Px, PxPosition, PxSize, State,
    accesskit::Role,
    launch,
    layout::{Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    remember, tessera, use_context,
};

use crate::{
    alignment::Alignment,
    animation::animate_to,
    boxed::boxed,
    modifier::ModifierExt as _,
    pipelines::{
        perceptual_fill::{PerceptualFillCommand, PerceptualStroke},
        text::pipeline::{TextData, TextFormat},
    },
    res::I18N,
    shape_def::Shape,
    text_edit_core::{SecureBulletStyle, TextStyle as EditorTextStyle, text_edit_core},
    text_edit_input::{TextEditInput, TextEditInsets, attach_text_edit_input},
};

pub use crate::text_edit_core::TextEditorController as TextFieldController;

use super::{
    motion::{Eased, FOCUS_RING, focus_ring, focus_ring_color_for},
    text::text,
    theme::{
        AccentColor, Appearance, ControlSize, CupertinoIdiom, CupertinoTheme, TextStyle, srgb,
    },
};

#[cfg(test)]
#[path = "text_field_tests.rs"]
mod tests;

const FOCUS_OUTSET: Dp = Dp(3.0);
const DEFAULT_EDITOR_MIN_HEIGHT: Dp = Dp(84.0);

#[derive(Clone, PartialEq)]
struct FieldFocusRing(Option<Color>, Dp);

impl DrawModifierNode for FieldFocusRing {
    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent) {
        content.draw(ctx.render_input);
        let Some(color) = self.0 else {
            return;
        };
        let mut metadata = ctx.render_input.metadata_mut();
        let Some(size) = metadata.computed_data() else {
            return;
        };
        if size.width <= Px::ZERO || size.height <= Px::ZERO {
            return;
        }
        let outset = FOCUS_OUTSET.to_px();
        let fragment = metadata.fragment_mut();
        let index = fragment.push_draw_command(PerceptualFillCommand {
            color,
            radii: [self.1; 2],
            insets: [Dp::ZERO; 4],
            clip_radius: None,
            edge_smoothness: 1.0,
            stroke: None,
            path: None,
            line: None,
            outline_width: Dp(3.5),
            snap_to_pixels: false,
            gradient: None,
        });
        let op = &mut fragment.ops_mut()[index as usize];
        op.position_override = Some(PxPosition::new(-outset, -outset));
        op.size_override = Some(PxSize::new(
            size.width + outset * 2,
            size.height + outset * 2,
        ));
    }
}

/// The appearance of a [`text_field`] or [`secure_field`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextFieldStyle {
    /// The platform default rounded border style.
    #[default]
    Automatic,
    /// A field with a continuous rounded border.
    RoundedBorder,
    /// A field with a square border.
    SquareBorder,
    /// The text alone, without a border, background, or focus ring.
    Plain,
}

/// The appearance of a [`text_editor`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextEditorStyle {
    /// The platform default surface background and hairline border.
    #[default]
    Automatic,
    /// The text alone, without a background or border.
    Plain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FieldKind {
    Rounded,
    Square,
    Plain,
    Search,
    Editor { background: bool },
}

impl FieldKind {
    fn from_style(style: TextFieldStyle) -> Self {
        match style {
            TextFieldStyle::Automatic | TextFieldStyle::RoundedBorder => Self::Rounded,
            TextFieldStyle::SquareBorder => Self::Square,
            TextFieldStyle::Plain => Self::Plain,
        }
    }

    fn shows_focus_ring(self) -> bool {
        matches!(
            self,
            Self::Rounded | Self::Square | Self::Search | Self::Editor { background: true }
        )
    }

    fn single_line(self) -> bool {
        !matches!(self, Self::Editor { .. })
    }
}

/// Bullet shown for each character of a secure field.
const BULLET: char = '\u{2022}';
/// Apple Cupertino 27 secure-field dot diameter relative to font size (`7.15 pt` at `17 pt` body).
const SECURE_BULLET_DIAMETER_RATIO: f64 = 7.15 / 17.0;
/// Apple Cupertino 27 secure-field center-to-center dot pitch relative to font size (`10.26 pt` at `17 pt` body).
const SECURE_BULLET_PITCH_RATIO: f64 = 10.26 / 17.0;

fn secure_bullet_weight_factor(weight: u16) -> f64 {
    let w = f64::from(weight.clamp(100, 900));
    if w <= 400.0 {
        1.0 + (w - 400.0) / 300.0 * 0.12
    } else {
        1.0 + (w - 400.0) / 500.0 * 0.16
    }
}

fn resolve_secure_bullet_style(style: EditorTextStyle) -> SecureBulletStyle {
    let line_height = style.line_height.unwrap_or(Dp(style.font_size.0 * 1.2));
    let line_height_px = line_height.to_px().to_f32();
    let points = style.font_size.0 as f32;
    let probe_format = TextFormat::new(
        style.font_size,
        line_height,
        style.font_weight,
        Dp::ZERO,
        style.font_family,
    )
    .with_line_height_px(line_height_px)
    .with_optical_size(Some(points.max(17.0)))
    .with_point_size(Some(points))
    .with_native_rasterization(true);
    let monospace = TextData::is_monospace_format(probe_format);
    let raw_adv = TextData::single_glyph_advance_dp(BULLET, probe_format);
    let (tracking, effective_pitch) = if monospace {
        (None, raw_adv.map(|adv| adv + style.letter_spacing.0))
    } else {
        let target_pitch = style.font_size.0 * SECURE_BULLET_PITCH_RATIO + style.letter_spacing.0;
        (
            raw_adv.map(|adv| Dp(target_pitch - adv)),
            Some(target_pitch),
        )
    };
    let base_diameter = style.font_size.0
        * SECURE_BULLET_DIAMETER_RATIO
        * secure_bullet_weight_factor(style.font_weight);
    let max_diameter = effective_pitch
        .map(|pitch| (pitch * 0.82).max(1.5))
        .unwrap_or(f64::INFINITY);
    let diameter = Dp(base_diameter.min(max_diameter).max(1.5));
    SecureBulletStyle {
        bullet: BULLET,
        diameter,
        tracking,
    }
}

/// Applies an edit of the bullets shown by a secure field to its real text. `selection` is the
/// selected character range before the edit; characters that are not bullets were typed or
/// pasted at that position.
fn apply_secure_edit(
    real: &str,
    shown_before: &str,
    shown_after: &str,
    selection: (usize, usize),
) -> String {
    let real: Vec<char> = real.chars().collect();
    let before = shown_before.chars().count();
    let after: Vec<char> = shown_after.chars().collect();
    if after.is_empty() {
        return String::new();
    }
    let typed: Vec<char> = after.iter().copied().filter(|c| *c != BULLET).collect();
    let removed = (before + typed.len()).saturating_sub(after.len());
    let (start, end) = (selection.0.min(selection.1), selection.0.max(selection.1));
    let (from, to) = if let Some(at) = after.iter().position(|c| *c != BULLET) {
        (at, at + removed)
    } else if end > start {
        (start, end)
    } else if start >= removed {
        (start - removed, start)
    } else {
        (start, start + removed)
    };
    let (from, to) = (from.min(real.len()), to.min(real.len()));
    real[..from]
        .iter()
        .chain(&typed)
        .chain(&real[to..])
        .collect()
}

fn bullets(text: &str) -> String {
    std::iter::repeat_n(BULLET, text.chars().count()).collect()
}

fn default_text_style(touch: bool, size: ControlSize) -> TextStyle {
    if touch {
        match size {
            ControlSize::Mini => TextStyle::footnote(),
            ControlSize::Small => TextStyle::subheadline(),
            ControlSize::Regular | ControlSize::Large | ControlSize::ExtraLarge => {
                TextStyle::body()
            }
        }
    } else {
        match size {
            ControlSize::Mini => TextStyle {
                font_size: Dp(10.0),
                line_height: Dp(13.0),
                ..TextStyle::default()
            },
            ControlSize::Small => TextStyle {
                font_size: Dp(11.0),
                line_height: Dp(14.0),
                ..TextStyle::default()
            },
            ControlSize::Regular => TextStyle::default(),
            ControlSize::Large | ControlSize::ExtraLarge => TextStyle {
                font_size: Dp(15.0),
                line_height: Dp(20.0),
                ..TextStyle::default()
            },
        }
    }
}

struct FieldMetrics {
    min_height: Dp,
    shape: Shape,
    ring_radius: Dp,
    fill: Option<Color>,
    border: Option<(Dp, Color)>,
    horizontal_pad: Dp,
    vertical_pad: Dp,
    text_color: Color,
    placeholder_color: Color,
    cursor_color: Color,
    selection_color: Color,
    selected_text_color: Color,
}

#[allow(clippy::too_many_arguments)]
fn resolve_field_metrics(
    kind: FieldKind,
    touch: bool,
    size: ControlSize,
    editor_min_height: Option<Dp>,
    theme: CupertinoTheme,
    idiom: CupertinoIdiom,
    tint: Color,
    enabled: bool,
    window_active: bool,
) -> FieldMetrics {
    let text_color = if enabled {
        theme.primary_label_color(idiom)
    } else {
        theme.tertiary_label_color()
    };
    let placeholder_color = theme.placeholder_text_color();
    let cursor_color = tint;
    let selection_color = if window_active {
        tint.with_alpha(0.24)
    } else {
        theme.quaternary_system_fill()
    };
    let selected_text_color = theme.primary_label_color(idiom);

    let single_height = if touch {
        match size {
            ControlSize::Mini => Dp(28.0),
            ControlSize::Small => Dp(30.0),
            ControlSize::Regular => Dp(34.0),
            ControlSize::Large => Dp(40.0),
            ControlSize::ExtraLarge => Dp(44.0),
        }
    } else {
        match size {
            ControlSize::Mini => Dp(18.0),
            ControlSize::Small => Dp(21.0),
            ControlSize::Regular => Dp(24.0),
            ControlSize::Large => Dp(28.0),
            ControlSize::ExtraLarge => Dp(32.0),
        }
    };

    match kind {
        FieldKind::Rounded => {
            if touch {
                FieldMetrics {
                    min_height: single_height,
                    shape: Shape::continuous_rounded_rectangle(Dp(7.0)),
                    ring_radius: Dp(9.0),
                    fill: Some(theme.system_background()),
                    border: Some((Dp(0.5), theme.separator_color())),
                    horizontal_pad: Dp(10.0),
                    vertical_pad: Dp(4.0),
                    text_color,
                    placeholder_color,
                    cursor_color,
                    selection_color,
                    selected_text_color,
                }
            } else {
                FieldMetrics {
                    min_height: single_height,
                    shape: Shape::continuous_rounded_rectangle(Dp(6.0)),
                    ring_radius: Dp(8.0),
                    fill: Some(theme.window_background()),
                    border: Some((Dp(1.0), theme.separator_color())),
                    horizontal_pad: Dp(8.0),
                    vertical_pad: Dp(3.0),
                    text_color,
                    placeholder_color,
                    cursor_color,
                    selection_color,
                    selected_text_color,
                }
            }
        }
        FieldKind::Square => FieldMetrics {
            min_height: single_height,
            shape: Shape::RECTANGLE,
            ring_radius: Dp(2.0),
            fill: Some(if touch {
                theme.system_background()
            } else {
                theme.window_background()
            }),
            border: Some((Dp(1.0), theme.separator_color())),
            horizontal_pad: if touch { Dp(10.0) } else { Dp(8.0) },
            vertical_pad: Dp(3.0),
            text_color,
            placeholder_color,
            cursor_color,
            selection_color,
            selected_text_color,
        },
        FieldKind::Plain => FieldMetrics {
            min_height: single_height,
            shape: Shape::RECTANGLE,
            ring_radius: Dp::ZERO,
            fill: None,
            border: None,
            horizontal_pad: Dp::ZERO,
            vertical_pad: Dp(2.0),
            text_color,
            placeholder_color,
            cursor_color,
            selection_color,
            selected_text_color,
        },
        FieldKind::Search => {
            let min_height = if touch {
                match size {
                    ControlSize::Mini => Dp(30.0),
                    ControlSize::Small => Dp(32.0),
                    ControlSize::Regular => Dp(36.0),
                    ControlSize::Large => Dp(40.0),
                    ControlSize::ExtraLarge => Dp(44.0),
                }
            } else {
                match size {
                    ControlSize::Mini => Dp(22.0),
                    ControlSize::Small => Dp(24.0),
                    ControlSize::Regular => Dp(28.0),
                    ControlSize::Large => Dp(32.0),
                    ControlSize::ExtraLarge => Dp(36.0),
                }
            };
            FieldMetrics {
                min_height,
                shape: Shape::CAPSULE,
                ring_radius: Dp(min_height.0 * 0.5 + 2.0),
                fill: Some(theme.tertiary_system_fill()),
                border: if touch {
                    None
                } else {
                    Some((Dp(0.5), theme.separator_color()))
                },
                horizontal_pad: if touch { Dp(32.0) } else { Dp(26.0) },
                vertical_pad: Dp(3.0),
                text_color,
                placeholder_color,
                cursor_color,
                selection_color,
                selected_text_color,
            }
        }
        FieldKind::Editor { background } => FieldMetrics {
            min_height: editor_min_height.unwrap_or(DEFAULT_EDITOR_MIN_HEIGHT),
            shape: Shape::continuous_rounded_rectangle(Dp(10.0)),
            ring_radius: Dp(12.0),
            fill: if background {
                Some(theme.secondary_system_grouped_background())
            } else {
                None
            },
            border: if background {
                Some((Dp(1.0), theme.quaternary_label_color()))
            } else {
                None
            },
            horizontal_pad: if background { Dp(10.0) } else { Dp::ZERO },
            vertical_pad: if background { Dp(8.0) } else { Dp(4.0) },
            text_color,
            placeholder_color,
            cursor_color,
            selection_color,
            selected_text_color,
        },
    }
}

/// # text_field
///
/// Provides a compact, editable single-line field for names, identifiers, and settings.
///
/// ## Usage
///
/// Collect one-line values in forms, inspectors, and preference panes.
///
/// ## Parameters
///
/// - `placeholder` — optional hint shown while the field is empty.
/// - `initial_text` — initial value, used when the field owns its controller.
/// - `on_change` — optional value transformation and change callback.
/// - `on_submit` — callback invoked when the user submits with Enter.
/// - `style` — rounded, square, or no border; defaults to [`TextFieldStyle::Automatic`].
/// - `control_size` — density scale; defaults to [`ControlSize::Regular`].
/// - `enabled`, `read_only` — whether the field accepts focus and text edits.
/// - `window_active` — whether to show active selection, caret, and focus visuals;
///   defaults to true.
/// - `modifier` — layout and node behavior.
/// - `controller` — optional external editor state.
/// - `accessibility_label`, `accessibility_description` — spoken name and context.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::text_field::text_field;
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn project_name_input() {
///     let name = remember(String::new);
///     text_field()
///         .placeholder("Project Name")
///         .on_change(move |value: String| {
///             name.set(value.clone());
///             value
///         });
/// }
/// ```
#[tessera]
pub fn text_field(
    #[prop(into)] placeholder: Option<String>,
    #[prop(into)] initial_text: Option<String>,
    on_change: Option<CallbackWith<String, String>>,
    on_submit: Option<Callback>,
    style: Option<TextFieldStyle>,
    control_size: Option<ControlSize>,
    enabled: Option<bool>,
    read_only: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    controller: Option<State<TextFieldController>>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    field(FieldKind::from_style(style.unwrap_or_default()), false)
        .placeholder_optional(placeholder)
        .initial_text_optional(initial_text)
        .on_change_optional(on_change)
        .on_submit_optional(on_submit)
        .control_size_optional(control_size)
        .enabled_optional(enabled)
        .read_only_optional(read_only)
        .window_active_optional(window_active)
        .modifier_optional(modifier)
        .controller_optional(controller)
        .accessibility_label_optional(accessibility_label)
        .accessibility_description_optional(accessibility_description);
}

/// # secure_field
///
/// Collects a password or other secret, showing a bullet for each character.
///
/// ## Usage
///
/// Ask for passwords, passcodes, and signing tokens in sign-in and settings forms.
///
/// ## Parameters
///
/// - `placeholder` — optional hint shown while the field is empty.
/// - `initial_text` — initial secret value, masked immediately as bullets.
/// - `on_change` — receives the entered secret and returns the value to keep.
/// - `on_submit` — callback invoked when the user submits with Enter.
/// - `style` — rounded, square, or no border; defaults to [`TextFieldStyle::Automatic`].
/// - `control_size` — density scale; defaults to [`ControlSize::Regular`].
/// - `enabled` — whether the field accepts focus and edits.
/// - `window_active` — whether to show active selection, caret, and focus visuals.
/// - `modifier` — layout and node behavior.
/// - `controller` — optional external editor state.
/// - `accessibility_label`, `accessibility_description` — spoken name and context.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::text_field::secure_field;
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn token_input() {
///     let secret = remember(|| String::from("hunter2-liquid-glass"));
///     secure_field()
///         .placeholder("API secret key")
///         .initial_text(secret.get())
///         .on_change(move |value: String| {
///             secret.set(value.clone());
///             value
///         });
/// }
/// ```
#[tessera]
pub fn secure_field(
    #[prop(into)] placeholder: Option<String>,
    #[prop(into)] initial_text: Option<String>,
    on_change: Option<CallbackWith<String, String>>,
    on_submit: Option<Callback>,
    style: Option<TextFieldStyle>,
    control_size: Option<ControlSize>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    controller: Option<State<TextFieldController>>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    field(FieldKind::from_style(style.unwrap_or_default()), true)
        .placeholder_optional(placeholder)
        .initial_text_optional(initial_text)
        .on_change_optional(on_change)
        .on_submit_optional(on_submit)
        .control_size_optional(control_size)
        .enabled_optional(enabled)
        .window_active_optional(window_active)
        .modifier_optional(modifier)
        .controller_optional(controller)
        .accessibility_label_optional(accessibility_label)
        .accessibility_description_optional(accessibility_description);
}

/// # search_field
///
/// Collects a search query in a capsule field with a leading search glyph and trailing clear
/// button.
///
/// ## Usage
///
/// Filter a list or search a document from a toolbar or the top of a view.
///
/// ## Parameters
///
/// - `placeholder` — hint shown while the field is empty; defaults to `"Search"`.
/// - `initial_text` — initial query value when the field owns its controller.
/// - `on_change` — receives each edit of the query and returns the value to keep.
/// - `on_submit` — callback invoked when the user submits with Enter.
/// - `control_size` — density scale; defaults to [`ControlSize::Regular`].
/// - `enabled` — whether the field accepts focus and edits.
/// - `modifier` — layout and node behavior.
/// - `controller` — optional external editor state.
/// - `accessibility_label` — spoken name; defaults to the placeholder.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::text_field::search_field;
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn symbol_search() {
///     let query = remember(String::new);
///     search_field().on_change(move |value: String| {
///         query.set(value.clone());
///         value
///     });
/// }
/// ```
#[tessera]
pub fn search_field(
    #[prop(into)] placeholder: Option<String>,
    #[prop(into)] initial_text: Option<String>,
    on_change: Option<CallbackWith<String, String>>,
    on_submit: Option<Callback>,
    control_size: Option<ControlSize>,
    enabled: Option<bool>,
    modifier: Option<Modifier>,
    controller: Option<State<TextFieldController>>,
    #[prop(into)] accessibility_label: Option<String>,
) {
    let resolved_placeholder = match placeholder {
        Some(value) => value,
        None => I18N.text("cupertino-search"),
    };
    field(FieldKind::Search, false)
        .placeholder(resolved_placeholder)
        .initial_text_optional(initial_text)
        .on_change_optional(on_change)
        .on_submit_optional(on_submit)
        .control_size_optional(control_size)
        .enabled_optional(enabled)
        .modifier_optional(modifier)
        .controller_optional(controller)
        .accessibility_label_optional(accessibility_label);
}

/// # text_editor
///
/// Edits multiple lines of plain text inside a rounded container.
///
/// ## Usage
///
/// Write notes, release descriptions, and other multi-line text in a form or inspector.
///
/// ## Parameters
///
/// - `initial_text` — initial value, used when the editor owns its controller.
/// - `on_change` — optional value transformation and change callback.
/// - `style` — with or without the surface background and border; defaults to
///   [`TextEditorStyle::Automatic`].
/// - `min_height` — minimum height of the editor; defaults to `84.0 dp`.
/// - `enabled`, `read_only` — whether the editor accepts focus and edits.
/// - `window_active` — whether to show active selection and caret visuals.
/// - `modifier` — layout and node behavior.
/// - `controller` — optional external editor state.
/// - `accessibility_label`, `accessibility_description` — spoken name and context.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::text_field::text_editor;
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn release_notes_editor() {
///     let notes = remember(String::new);
///     text_editor()
///         .accessibility_label("Release Notes")
///         .on_change(move |value: String| {
///             notes.set(value.clone());
///             value
///         });
/// }
/// ```
#[tessera]
pub fn text_editor(
    #[prop(into)] initial_text: Option<String>,
    on_change: Option<CallbackWith<String, String>>,
    style: Option<TextEditorStyle>,
    min_height: Option<Dp>,
    enabled: Option<bool>,
    read_only: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    controller: Option<State<TextFieldController>>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let resolved_label = match accessibility_label {
        Some(value) => value,
        None => "Text editor".to_owned(),
    };
    field(
        FieldKind::Editor {
            background: style.unwrap_or_default() == TextEditorStyle::Automatic,
        },
        false,
    )
    .initial_text_optional(initial_text)
    .on_change_optional(on_change)
    .editor_min_height_optional(min_height)
    .enabled_optional(enabled)
    .read_only_optional(read_only)
    .window_active_optional(window_active)
    .modifier_optional(modifier)
    .controller_optional(controller)
    .accessibility_label(resolved_label)
    .accessibility_description_optional(accessibility_description);
}

#[tessera]
fn field(
    kind: FieldKind,
    secure: bool,
    #[prop(into)] placeholder: Option<String>,
    #[prop(into)] initial_text: Option<String>,
    on_change: Option<CallbackWith<String, String>>,
    on_submit: Option<Callback>,
    control_size: Option<ControlSize>,
    editor_min_height: Option<Dp>,
    enabled: Option<bool>,
    read_only: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    controller: Option<State<TextFieldController>>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let single_line = kind.single_line();
    let enabled = enabled.unwrap_or(true);
    let read_only = read_only.unwrap_or(false);
    let window_active = window_active.unwrap_or(true);
    let size = control_size.unwrap_or_default();

    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let tint = match use_context::<AccentColor>() {
        Some(accent) => accent.get().0,
        None => theme.tint_color(),
    };
    let touch = idiom.is_touch();
    let text_style = if control_size.is_some() {
        default_text_style(touch, size)
    } else {
        match use_context::<TextStyle>() {
            Some(style) => style.get(),
            None => default_text_style(touch, size),
        }
    };

    let metrics = resolve_field_metrics(
        kind,
        touch,
        size,
        editor_min_height,
        theme,
        idiom,
        tint,
        enabled,
        window_active,
    );
    let editor_style = EditorTextStyle {
        font_size: text_style.font_size,
        line_height: Some(text_style.line_height),
        font_weight: text_style.font_weight,
        letter_spacing: text_style.letter_spacing,
        font_family: text_style.font_family,
    };
    let secure_bullet = secure.then(|| resolve_secure_bullet_style(editor_style));

    let initial_secret = if secure && controller.is_none() {
        initial_text.clone().unwrap_or_default()
    } else {
        String::new()
    };
    let secret = remember(|| initial_secret.clone());

    let controller = match controller {
        Some(external) => external,
        None => remember(|| {
            let mut owned =
                TextFieldController::new(editor_style.font_size, editor_style.line_height);
            owned.set_single_line(single_line);
            if secure {
                if !initial_secret.is_empty() {
                    owned.set_text(&bullets(&initial_secret));
                }
            } else if let Some(initial) = initial_text.as_deref() {
                owned.set_text(initial);
            }
            owned.set_text_raster_style(editor_style, true);
            owned.set_secure_bullet_style(secure_bullet);
            owned
        }),
    };

    if secure {
        if controller.with(|editor| {
            editor.composition().is_none() && editor.text().chars().any(|c| c != BULLET)
        }) {
            let raw = controller.with(|editor| editor.text().to_string());
            let masked = bullets(&raw);
            secret.set(raw);
            controller.with_mut(|editor| editor.set_text(&masked));
        } else if controller.with(|editor| editor.text().is_empty())
            && !secret.with(String::is_empty)
        {
            secret.set(String::new());
        }
    }

    if controller.with(TextFieldController::single_line) != single_line {
        controller.with_mut(|editor| editor.set_single_line(single_line));
    }
    if controller
        .with(|editor| editor.text_style() != editor_style || editor.native_ink().is_none())
    {
        controller.with_mut(|editor| editor.set_text_raster_style(editor_style, true));
    }
    if controller.with(|editor| editor.secure_bullet_style()) != secure_bullet {
        controller.with_mut(|editor| editor.set_secure_bullet_style(secure_bullet));
    }
    if controller.with(|editor| editor.text_color()) != metrics.text_color {
        controller.with_mut(|editor| editor.set_text_color(metrics.text_color));
    }
    if controller.with(|editor| editor.cursor_color()) != metrics.cursor_color {
        controller.with_mut(|editor| editor.set_cursor_color(metrics.cursor_color));
    }
    if controller.with(|editor| editor.selection_color()) != metrics.selection_color {
        controller.with_mut(|editor| editor.set_selection_color(metrics.selection_color));
    }
    if !enabled {
        controller
            .with(|editor| *editor.focus_handler())
            .clear_focus();
    }

    let focus = controller.with(|editor| *editor.focus_handler());
    let focused = kind.shows_focus_ring() && enabled && window_active && focus.is_focused();
    let ring = remember(|| Eased::new(0.0, FOCUS_RING));
    launch(focused, focus_ring(ring, focused));
    let ring_fade = if focused {
        ring.with(Eased::value)
    } else {
        0.0
    };
    let ring_color = if ring_fade > 0.0 {
        Some(focus_ring_color_for(theme.appearance, ring_fade))
    } else {
        None
    };

    let base_change = match on_change {
        Some(callback) => callback,
        None => CallbackWith::identity(),
    };
    // A secure field edits bullets and keeps the real text beside them. The editor is being
    // written while it reports a change, so the shown text and selection are tracked here.
    let shown = remember(|| (String::new(), (0usize, 0usize)));
    if secure && controller.with(|editor| editor.composition().is_none()) {
        let current = controller.with(|editor| {
            let text = editor.text();
            let selection = editor.selection();
            let start = text[..text.floor_char_boundary(selection.start.min(text.len()))]
                .chars()
                .count();
            let end = text[..text.floor_char_boundary(selection.end.min(text.len()))]
                .chars()
                .count();
            (text.to_string(), (start, end))
        });
        if shown.get() != current {
            shown.set(current);
        }
    }
    let resolved_change = if secure {
        CallbackWith::new(move |next: String| {
            let (before, selection) = shown.get();
            let real = apply_secure_edit(&secret.get(), &before, &next, selection);
            let kept = base_change.call(real);
            let masked = bullets(&kept);
            let typed = next.chars().filter(|c| *c != BULLET).count();
            let caret = (selection.0.min(selection.1) + typed).min(masked.chars().count());
            shown.set((masked.clone(), (caret, caret)));
            secret.set(kept);
            masked
        })
    } else {
        base_change
    };

    let resolved_submit = match on_submit {
        Some(callback) => callback,
        None => Callback::noop(),
    };
    let resolved_label = match accessibility_label {
        Some(label) => label,
        None => match placeholder.clone() {
            Some(hint) => hint,
            None => "Text field".to_owned(),
        },
    };
    let input = TextEditInput {
        enabled,
        read_only,
        is_secure: secure,
        single_line,
        on_change: resolved_change,
        on_submit: resolved_submit,
        input_transform: None,
        accessibility_label: Some(resolved_label),
        accessibility_description,
        content_insets: TextEditInsets {
            horizontal: metrics.horizontal_pad,
            vertical: metrics.vertical_pad,
            border: Dp::ZERO,
        },
    };

    let mut outer = modifier
        .unwrap_or_default()
        .default_min_size(Dp(160.0), metrics.min_height);
    if kind.shows_focus_ring() {
        outer = outer.push_draw(FieldFocusRing(ring_color, metrics.ring_radius));
    }
    if let Some(fill) = metrics.fill {
        outer = outer.background_with_shape(fill, metrics.shape);
    }
    if let Some((border_width, border_color)) = metrics.border {
        outer = outer.border_with_shape(border_width, border_color, metrics.shape);
    }
    if kind == FieldKind::Search {
        outer = outer.push_draw(SearchMagnifier {
            color: theme.secondary_label_color(),
            touch,
        });
    }
    outer = outer.then(
        Modifier::new()
            .focus_requester(focus)
            .focusable()
            .focus_properties(
                FocusProperties::new()
                    .can_focus(enabled)
                    .can_request_focus(enabled),
            ),
    );
    outer = attach_text_edit_input(outer, input, controller);

    let placeholder_visible = controller.with(|editor| editor.text().is_empty());
    let placeholder_color = metrics.placeholder_color;
    let selected_text_color = metrics.selected_text_color;
    let horizontal_pad = metrics.horizontal_pad;
    let vertical_pad = metrics.vertical_pad;
    let alignment = if single_line {
        Alignment::CenterStart
    } else {
        Alignment::TopStart
    };

    let show_clear = kind == FieldKind::Search && !placeholder_visible && enabled;
    let clear_fade = remember(|| {
        Eased::new(
            if show_clear { 1.0 } else { 0.0 },
            Duration::from_millis(120),
        )
    });
    launch(
        show_clear,
        animate_to(clear_fade, if show_clear { 1.0 } else { 0.0 }),
    );
    let clear_t = clear_fade.with(Eased::value);
    let clear_action = if show_clear {
        Some(Callback::new(move || {
            let kept = resolved_change.call(String::new());
            controller.with_mut(|editor| editor.set_text(&kept));
            controller
                .with(|editor| *editor.focus_handler())
                .request_focus();
        }))
    } else {
        None
    };
    let clear_badge_color = theme.secondary_label_color();
    let clear_cross_color = match theme.appearance {
        Appearance::Light => Color::WHITE,
        Appearance::Dark => srgb(0x1C, 0x1C, 0x1E),
    };

    if kind == FieldKind::Search {
        boxed()
            .alignment(alignment)
            .modifier(outer)
            .children(move || {
                boxed()
                    .alignment(alignment)
                    .modifier(Modifier::new().padding_symmetric(horizontal_pad, vertical_pad))
                    .children(move || {
                        if placeholder_visible && let Some(hint) = placeholder.as_deref() {
                            text(hint)
                                .style(text_style)
                                .color(placeholder_color)
                                .single_line(true)
                                .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                                    hidden: true,
                                    ..Default::default()
                                }));
                        }
                        text_edit_core()
                            .controller(controller)
                            .read_only(read_only)
                            .window_active(window_active)
                            .selected_text_color(selected_text_color);
                    });
                if show_clear || clear_t > 0.0 {
                    search_clear_button(clear_badge_color, clear_cross_color, touch, clear_t)
                        .on_clear_optional(clear_action);
                }
            });
    } else {
        boxed()
            .alignment(alignment)
            .modifier(outer.padding_symmetric(horizontal_pad, vertical_pad))
            .children(move || {
                if placeholder_visible && let Some(hint) = placeholder.as_deref() {
                    text(hint)
                        .style(text_style)
                        .color(placeholder_color)
                        .single_line(single_line)
                        .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                            hidden: true,
                            ..Default::default()
                        }));
                }
                text_edit_core()
                    .controller(controller)
                    .read_only(read_only)
                    .window_active(window_active)
                    .selected_text_color(selected_text_color);
            });
    }
}

#[tessera]
fn search_clear_button(
    on_clear: Option<Callback>,
    badge_color: Color,
    cross_color: Color,
    touch: bool,
    fade: f32,
) {
    let extent = if touch { Dp(32.0) } else { Dp(26.0) };
    let badge_dp = (if touch { 17.0 } else { 14.0 }) * (0.75 + 0.25 * f64::from(fade));
    let mut modifier = Modifier::new()
        .align(Alignment::CenterEnd)
        .size(extent, extent);
    if let Some(on_clear) = on_clear {
        modifier = modifier.clickable(ClickableArgs {
            on_click: on_clear,
            role: Some(Role::Button),
            label: Some(I18N.text("cupertino-clear-text")),
            ..Default::default()
        });
    } else {
        modifier = modifier.clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        });
    }
    layout(Stack).modifier(modifier.push_draw(ClearBadge {
        badge_color: badge_color.with_alpha(badge_color.a * fade),
        cross_color: cross_color.with_alpha(cross_color.a * fade),
        badge_dp,
    }));
}

#[derive(Clone, PartialEq)]
struct SearchMagnifier {
    color: Color,
    touch: bool,
}

#[derive(Clone, PartialEq)]
struct ClearBadge {
    badge_color: Color,
    cross_color: Color,
    badge_dp: f64,
}

fn decoration(color: Color, area: [Dp; 4]) -> PerceptualFillCommand {
    PerceptualFillCommand {
        outline_width: Dp::ZERO,
        snap_to_pixels: false,
        path: None,
        color,
        radii: [Dp::ZERO; 2],
        insets: area,
        clip_radius: None,
        line: None,
        edge_smoothness: 1.0,
        stroke: None,
        gradient: None,
    }
}

fn stroke_line(
    color: Color,
    width: Dp,
    points: [[f32; 2]; 3],
    area: [Dp; 4],
) -> PerceptualFillCommand {
    PerceptualFillCommand {
        stroke: Some(PerceptualStroke {
            raster_mask: false,
            color,
            width,
            points,
        }),
        ..decoration(Color::TRANSPARENT, area)
    }
}

impl DrawModifierNode for SearchMagnifier {
    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent) {
        let mut metadata = ctx.render_input.metadata_mut();
        if let Some(size) = metadata.computed_data() {
            let width = Dp::from_pixels_f32(size.width.to_f32()).0;
            let height = Dp::from_pixels_f32(size.height.to_f32()).0;
            let (glyph_size, lens_size, stroke_w, left) = if self.touch {
                (14.5, 11.0, 1.6, 10.0)
            } else {
                (12.0, 9.0, 1.5, 8.0)
            };
            let top = ((height - glyph_size) * 0.5).max(0.0);
            let bottom = (height - top - glyph_size).max(0.0);
            let lens_right = (width - left - lens_size).max(0.0);
            let lens_bottom = (height - top - lens_size).max(0.0);
            let handle_left = left + lens_size - 1.2;
            let handle_top = top + lens_size - 1.2;
            let handle_right = (width - left - glyph_size).max(0.0);
            let fragment = metadata.fragment_mut();
            // Insets are top, right, bottom, left.
            fragment.push_draw_command(PerceptualFillCommand {
                outline_width: Dp(stroke_w),
                radii: [Dp(lens_size * 0.5); 2],
                ..decoration(
                    self.color,
                    [Dp(top), Dp(lens_right), Dp(lens_bottom), Dp(left)],
                )
            });
            fragment.push_draw_command(stroke_line(
                self.color,
                Dp(stroke_w),
                [[0.0, 0.0], [0.5, 0.5], [1.0, 1.0]],
                [
                    Dp(handle_top),
                    Dp(handle_right),
                    Dp(bottom),
                    Dp(handle_left),
                ],
            ));
        }
        content.draw(ctx.render_input);
    }
}

impl DrawModifierNode for ClearBadge {
    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent) {
        let mut metadata = ctx.render_input.metadata_mut();
        if let Some(size) = metadata.computed_data() {
            let width = Dp::from_pixels_f32(size.width.to_f32()).0;
            let height = Dp::from_pixels_f32(size.height.to_f32()).0;
            let h_inset = ((width - self.badge_dp) * 0.5).max(0.0);
            let v_inset = ((height - self.badge_dp) * 0.5).max(0.0);
            let cross_pad = self.badge_dp * 0.29;
            let cross = [
                Dp(v_inset + cross_pad),
                Dp(h_inset + cross_pad),
                Dp(v_inset + cross_pad),
                Dp(h_inset + cross_pad),
            ];
            let fragment = metadata.fragment_mut();
            fragment.push_draw_command(PerceptualFillCommand {
                radii: [Dp(self.badge_dp * 0.5); 2],
                ..decoration(
                    self.badge_color,
                    [Dp(v_inset), Dp(h_inset), Dp(v_inset), Dp(h_inset)],
                )
            });
            fragment.push_draw_command(stroke_line(
                self.cross_color,
                Dp(1.4),
                [[0.0, 0.0], [0.5, 0.5], [1.0, 1.0]],
                cross,
            ));
            fragment.push_draw_command(stroke_line(
                self.cross_color,
                Dp(1.4),
                [[1.0, 0.0], [0.5, 0.5], [0.0, 1.0]],
                cross,
            ));
        }
        content.draw(ctx.render_input);
    }
}
