//! Time picker components for selecting a clock time.
//!
//! ## Usage
//!
//! Use to let users choose a time for alarms, reminders, or schedules.

use std::{f32::consts::TAU, sync::Arc};

use tessera_foundation::modifier::{InteractionState, ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    AxisConstraint, Color, ComputedData, Constraint, CursorEventContent, Dp, FocusProperties,
    FocusRequester, KeyboardInput, KeyboardInputModifierNode, LayoutResult, MeasurementError,
    Modifier, PointerInput, PointerInputModifierNode, PressKeyEventType, Px, PxPosition,
    RenderSlot, State,
    accesskit::{Role, Toggled},
    focus, launch,
    layout::MeasureScope,
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    provide_context, remember, tessera,
    time::{Instant, SystemTime, UNIX_EPOCH},
    use_context, visual_layer, winit,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    animation::{
        Motion, animate_to,
        color_motion::ColorMotion,
        material_motion::{Scalar, Spec},
    },
    column::column,
    image_vector::{ImageVectorData, TintMode},
    md3::{
        icon::icon,
        icon_button::icon_button,
        material_icons::filled,
        surface::{SurfaceStyle, surface},
        text::text,
        text_input::{TextInputController, text_input},
        theme::{ContentColor, MaterialTheme},
    },
    pipelines::image_vector::command::ImageVectorVertex,
    res::I18N,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};

const CLOCK_SIZE: Dp = Dp(256.0);
const CLOCK_OUTER_RADIUS: f32 = 101.0;
const CLOCK_INNER_RADIUS: f32 = 69.0;

#[cfg(all(test, not(target_family = "wasm")))]
#[path = "time_picker/accessibility_tests.rs"]
mod accessibility_tests;

/// The time unit currently selected for dial adjustment or manual entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimePickerSelection {
    /// Adjust or enter the hour.
    #[default]
    Hour,
    /// Adjust or enter the minute.
    Minute,
}

/// Display modes supported by [`time_picker`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimePickerDisplayMode {
    /// Touch-friendly picker layout.
    #[default]
    Picker,
    /// Input-focused layout with labels.
    Input,
}

/// Preferred arrangement of the clock dial and time controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TimePickerLayout {
    /// Stack the time controls above the clock dial.
    #[default]
    Vertical,
    /// Place the time controls beside the dial when at least 524dp is
    /// available. Narrower containers fall back to the vertical
    /// arrangement.
    Horizontal,
}

/// Indicates whether the selected time is in AM or PM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DayPeriod {
    /// Ante meridiem (before noon).
    Am,
    /// Post meridiem (after noon).
    Pm,
}

/// Holds the current selection for a time picker.
pub struct TimePickerController {
    hour: u8,
    minute: u8,
    is_24_hour: bool,
    display_mode: TimePickerDisplayMode,
    selection: TimePickerSelection,
}

impl TimePickerController {
    /// Creates a time picker state with the provided initial values.
    pub fn new(
        initial_hour: u8,
        initial_minute: u8,
        is_24_hour: bool,
        display_mode: TimePickerDisplayMode,
    ) -> Self {
        Self {
            hour: clamp_hour(initial_hour),
            minute: clamp_minute(initial_minute),
            is_24_hour,
            display_mode,
            selection: TimePickerSelection::Hour,
        }
    }

    /// Returns the selected hour in 24-hour form (0-23).
    pub fn hour(&self) -> u8 {
        self.hour
    }

    /// Returns the selected minute (0-59).
    pub fn minute(&self) -> u8 {
        self.minute
    }

    /// Returns whether the picker uses 24-hour mode.
    pub fn is_24_hour(&self) -> bool {
        self.is_24_hour
    }

    /// Returns the display mode.
    pub fn display_mode(&self) -> TimePickerDisplayMode {
        self.display_mode
    }

    /// Returns the time unit currently selected for adjustment or manual entry.
    pub fn selection(&self) -> TimePickerSelection {
        self.selection
    }

    /// Returns the period for 12-hour mode.
    pub fn period(&self) -> DayPeriod {
        if self.hour >= 12 {
            DayPeriod::Pm
        } else {
            DayPeriod::Am
        }
    }

    /// Returns the hour to display in the UI.
    pub fn hour_for_display(&self) -> u8 {
        if self.is_24_hour {
            self.hour
        } else {
            let hour = self.hour % 12;
            if hour == 0 { 12 } else { hour }
        }
    }

    /// Sets the hour, clamped to 0-23.
    pub fn set_hour(&mut self, hour: u8) {
        self.hour = clamp_hour(hour);
    }

    /// Sets the minute, clamped to 0-59.
    pub fn set_minute(&mut self, minute: u8) {
        self.minute = clamp_minute(minute);
    }

    /// Sets 24-hour mode on or off.
    pub fn set_is_24_hour(&mut self, is_24_hour: bool) {
        self.is_24_hour = is_24_hour;
    }

    /// Sets the display mode.
    pub fn set_display_mode(&mut self, mode: TimePickerDisplayMode) {
        self.display_mode = mode;
    }

    /// Toggles between picker and input modes.
    pub fn toggle_display_mode(&mut self) {
        self.display_mode = match self.display_mode {
            TimePickerDisplayMode::Picker => TimePickerDisplayMode::Input,
            TimePickerDisplayMode::Input => TimePickerDisplayMode::Picker,
        };
    }

    /// Updates the period when in 12-hour mode.
    pub fn set_period(&mut self, period: DayPeriod) {
        if self.is_24_hour {
            return;
        }
        let is_pm = self.hour >= 12;
        match (period, is_pm) {
            (DayPeriod::Am, true) => self.hour = self.hour.saturating_sub(12),
            (DayPeriod::Pm, false) => self.hour = (self.hour + 12).min(23),
            _ => {}
        }
    }

    /// Increments the hour by the given step, wrapping around.
    pub fn increment_hour(&mut self, step: u8) {
        let step = normalize_step(step, 23);
        self.hour = ((self.hour as u16 + step as u16) % 24) as u8;
    }

    /// Decrements the hour by the given step, wrapping around.
    pub fn decrement_hour(&mut self, step: u8) {
        let step = normalize_step(step, 23) as i16;
        let value = (self.hour as i16 - step).rem_euclid(24);
        self.hour = value as u8;
    }

    /// Increments the minute by the given step, wrapping around.
    pub fn increment_minute(&mut self, step: u8) {
        let step = normalize_step(step, 59);
        self.minute = ((self.minute as u16 + step as u16) % 60) as u8;
    }

    /// Decrements the minute by the given step, wrapping around.
    pub fn decrement_minute(&mut self, step: u8) {
        let step = normalize_step(step, 59) as i16;
        let value = (self.minute as i16 - step).rem_euclid(60);
        self.minute = value as u8;
    }

    fn snapshot(&self) -> TimePickerSnapshot {
        TimePickerSnapshot {
            hour: self.hour,
            minute: self.minute,
            is_24_hour: self.is_24_hour,
            display_mode: self.display_mode,
            selection: self.selection,
        }
    }
}

impl Default for TimePickerController {
    fn default() -> Self {
        let (hour, minute) = current_time_utc();
        TimePickerController::new(hour, minute, false, TimePickerDisplayMode::Picker)
    }
}

#[derive(Clone, PartialEq)]
struct TimePickerSnapshot {
    hour: u8,
    minute: u8,
    is_24_hour: bool,
    display_mode: TimePickerDisplayMode,
    selection: TimePickerSelection,
}

/// # time_picker
///
/// Render a time picker for selecting an hour and minute value.
///
/// ## Usage
///
/// Use when users need to choose a time for reminders or scheduling.
///
/// ## Parameters
///
/// - `modifier` — modifier chain applied to the time picker.
/// - `initial_hour` — initial hour for the internal state.
/// - `initial_minute` — initial minute for the internal state.
/// - `is_24_hour` — whether the internal state uses 24-hour mode.
/// - `display_mode` — initial display mode for the internal state.
/// - `hour_step` — pointer snapping interval for hour changes.
/// - `minute_step` — pointer snapping interval for minute changes.
/// - `controller` — optional external state for selected time and display mode.
/// - `layout` — preferred dial arrangement; defaults to vertical.
///
/// Labeled clock values and manual entry select their exact value. Pointer
/// snapping steps apply to selecting a position on the dial.
///
/// ## Examples
///
/// ```
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
/// use tessera_components::md3::time_picker::{TimePickerLayout, time_picker};
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
///
/// # material_theme()
/// #     .theme(|| MaterialTheme::default())
/// #     .child(|| {
/// time_picker().layout(TimePickerLayout::Horizontal);
/// # });
/// # }
/// ```
#[tessera]
pub fn time_picker(
    modifier: Option<Modifier>,
    initial_hour: Option<u8>,
    initial_minute: Option<u8>,
    is_24_hour: Option<bool>,
    display_mode: Option<TimePickerDisplayMode>,
    hour_step: Option<u8>,
    minute_step: Option<u8>,
    controller: Option<State<TimePickerController>>,
    layout: Option<TimePickerLayout>,
) {
    let modifier = modifier.unwrap_or_default();
    let initial_hour = initial_hour.unwrap_or(0);
    let initial_minute = initial_minute.unwrap_or(0);
    let is_24_hour = is_24_hour.unwrap_or(false);
    let display_mode = display_mode.unwrap_or_default();
    let hour_step = hour_step.unwrap_or(1);
    let minute_step = minute_step.unwrap_or(1);
    let state = if let Some(state) = controller {
        state
    } else {
        remember(|| {
            TimePickerController::new(initial_hour, initial_minute, is_24_hour, display_mode)
        })
    };
    time_picker_content(
        state,
        modifier,
        hour_step,
        minute_step,
        layout.unwrap_or_default(),
    );
}

#[tessera]
fn time_picker_content(
    state: State<TimePickerController>,
    modifier: Modifier,
    hour_step: u8,
    minute_step: u8,
    arrangement: TimePickerLayout,
) {
    let snapshot = state.with(TimePickerController::snapshot);
    let input = snapshot.display_mode == TimePickerDisplayMode::Input;
    let last_input = remember(|| input);
    let mode_rev = remember(|| 0u64);
    let clock_fade = remember(|| TimeScalarMotion::new(1.0, Spec::FastEffects));
    if last_input.get() != input {
        last_input.set(input);
        mode_rev.set(mode_rev.get().wrapping_add(1));
        if !input {
            clock_fade.with_mut(|m| m.snap(0.0));
        }
    }
    if !input {
        launch(mode_rev.get(), animate_to(clock_fade, 1.0));
    }
    let clock_opacity = clock_fade.with(TimeScalarMotion::value).clamp(0.0, 1.0);
    #[cfg(test)]
    let modifier = modifier.push_semantics(TimePickerTag("time-picker"));
    tessera_ui::layout::layout(TimePickerMeasure {
        arrangement,
        input,
        is_24_hour: snapshot.is_24_hour,
    })
    .modifier(modifier)
    .child(move || {
        time_number(state, TimePickerSelection::Hour, input);
        let theme = use_context::<MaterialTheme>()
            .expect("MaterialTheme must be provided")
            .get();
        surface()
            .modifier(Modifier::new().size(Dp(24.0), Dp(if input { 72.0 } else { 80.0 })))
            .style(Color::TRANSPARENT.into())
            .content_alignment(Alignment::Center)
            .child(move || {
                text(":").style(theme.typography.display_large);
            });
        time_number(state, TimePickerSelection::Minute, input);
        if !snapshot.is_24_hour {
            time_period_selector(state, input);
        }
        if !input {
            visual_layer().opacity(clock_opacity).child(move || {
                time_clock(state, hour_step, minute_step);
            });
        }
    });
}

#[cfg(test)]
#[derive(Clone, PartialEq)]
struct TimePickerTag(&'static str);

#[cfg(test)]
impl tessera_ui::SemanticsModifierNode for TimePickerTag {
    fn apply(
        &self,
        node: &mut tessera_ui::AccessibilityNode,
        _: &mut Option<tessera_ui::AccessibilityActionHandler>,
    ) {
        node.key = Some(self.0.to_owned());
    }
}

#[derive(Clone, PartialEq)]
struct TimePickerMeasure {
    arrangement: TimePickerLayout,
    input: bool,
    is_24_hour: bool,
}

impl tessera_ui::LayoutPolicy for TimePickerMeasure {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let horizontal = !self.input
            && self.arrangement != TimePickerLayout::Vertical
            && parent
                .width
                .max
                .is_none_or(|width| width >= Dp(524.0).to_px());
        let width = if horizontal {
            524.0
        } else if self.is_24_hour {
            256.0
        } else {
            280.0
        };
        let width = parent.width.clamp(Dp(width).to_px());
        let field_width = Dp(if self.is_24_hour && !horizontal && !self.input {
            114.0
        } else {
            96.0
        })
        .to_px();
        let field_height = Dp(if self.input { 72.0 } else { 80.0 }).to_px();
        let fields_width = field_width * 2 + Dp(24.0).to_px();
        let natural_height = if self.input {
            Dp(92.0).to_px()
        } else if horizontal {
            CLOCK_SIZE.to_px()
        } else {
            Dp(372.0).to_px()
        };
        let height = parent.height.clamp(natural_height);
        let mut result = LayoutResult::new(ComputedData { width, height });
        let children = scope.children();
        let controls_width = fields_width
            + if !horizontal && !self.is_24_hour {
                Dp(64.0).to_px()
            } else {
                Px::ZERO
            };
        let controls_x = if horizontal {
            Px::ZERO
        } else {
            (width - controls_width).max(Px::ZERO) / 2
        };
        let controls_y = if horizontal {
            (height - CLOCK_SIZE.to_px()).max(Px::ZERO) / 2
                + Dp(if self.is_24_hour { 88.0 } else { 72.0 }).to_px()
        } else {
            Px::ZERO
        };
        for (index, child) in children.iter().copied().take(3).enumerate() {
            let child_width = if index == 1 {
                Dp(24.0).to_px()
            } else {
                field_width
            };
            child.measure(
                scope,
                &Constraint::new(AxisConstraint::exact(child_width), AxisConstraint::NONE),
            )?;
            let x = match index {
                0 => Px::ZERO,
                1 => field_width,
                _ => field_width + Dp(24.0).to_px(),
            };
            result.place_child(child, PxPosition::new(controls_x + x, controls_y));
        }
        if !self.is_24_hour {
            let period = children[3];
            let (period_width, period_height, x, y) = if horizontal {
                (
                    Dp(216.0).to_px(),
                    Dp(38.0).to_px(),
                    controls_x,
                    controls_y + field_height + Dp(16.0).to_px(),
                )
            } else {
                (
                    Dp(52.0).to_px(),
                    field_height,
                    controls_x + fields_width + Dp(12.0).to_px(),
                    controls_y,
                )
            };
            period.measure(
                scope,
                &Constraint::new(
                    AxisConstraint::exact(period_width),
                    AxisConstraint::exact(period_height),
                ),
            )?;
            result.place_child(period, PxPosition::new(x, y));
        }
        if !self.input {
            let clock = *children.last().expect("clock dial");
            clock.measure(scope, &Constraint::NONE)?;
            let (x, y) = if horizontal {
                (
                    Dp(268.0).to_px(),
                    (height - CLOCK_SIZE.to_px()).max(Px::ZERO) / 2,
                )
            } else {
                (
                    (width - CLOCK_SIZE.to_px()).max(Px::ZERO) / 2,
                    Dp(116.0).to_px(),
                )
            };
            result.place_child(clock, PxPosition::new(x, y));
        }
        Ok(result)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct TimeScalarMotion {
    scalar: Scalar,
    target: f64,
    spec: Spec,
}

impl TimeScalarMotion {
    fn new(value: f64, spec: Spec) -> Self {
        Self {
            scalar: Scalar::new(value),
            target: value,
            spec,
        }
    }

    fn snap(&mut self, value: f64) {
        self.scalar.snap(value);
        self.target = value;
    }

    fn value(&self) -> f32 {
        self.scalar.value as f32
    }
}

impl Motion for TimeScalarMotion {
    type Target = f64;

    fn is_settled_at(&self, target: &f64) -> bool {
        !self.scalar.is_animating() && self.target == *target && self.scalar.value == *target
    }

    fn retarget(&mut self, target: f64, now: Instant) {
        self.advance(now);
        self.target = target;
        self.scalar.retarget(target, self.spec, now);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.scalar.advance(now);
        self.scalar.is_animating()
    }
}

#[derive(Clone, Copy, PartialEq)]
struct TimeColorPair {
    background: Color,
    foreground: Color,
}

#[derive(Clone, Copy, PartialEq)]
struct TimeColorPairMotion {
    background: ColorMotion,
    foreground: ColorMotion,
    target: TimeColorPair,
}

impl TimeColorPairMotion {
    fn new(target: TimeColorPair) -> Self {
        Self {
            background: ColorMotion::new(target.background),
            foreground: ColorMotion::new(target.foreground),
            target,
        }
    }
}

impl Motion for TimeColorPairMotion {
    type Target = TimeColorPair;

    fn is_settled_at(&self, target: &TimeColorPair) -> bool {
        !self.background.is_animating()
            && !self.foreground.is_animating()
            && self.target == *target
            && self.background.value() == target.background
            && self.foreground.value() == target.foreground
    }

    fn retarget(&mut self, target: TimeColorPair, now: Instant) {
        self.advance(now);
        self.target = target;
        self.background
            .retarget(target.background, Spec::FastEffects, now, false);
        self.foreground
            .retarget(target.foreground, Spec::FastEffects, now, false);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.background.advance(now);
        self.foreground.advance(now);
        self.background.is_animating() || self.foreground.is_animating()
    }
}

#[tessera]
fn time_number(state: State<TimePickerController>, field: TimePickerSelection, input: bool) {
    let snapshot = state.with(TimePickerController::snapshot);
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let scheme = theme.color_scheme;
    let selected = snapshot.selection == field;
    let value = if field == TimePickerSelection::Hour {
        hour_for_display(snapshot.hour, snapshot.is_24_hour)
    } else {
        snapshot.minute
    };
    let width = if snapshot.is_24_hour && !input {
        114.0
    } else {
        96.0
    };
    let height = if input { 72.0 } else { 80.0 };
    let label = if field == TimePickerSelection::Hour {
        I18N.text("md3-hour")
    } else {
        I18N.text("md3-minute")
    };
    let color_target = TimeColorPair {
        background: if selected && !input {
            scheme.primary_container
        } else {
            scheme.surface_container_highest
        },
        foreground: if selected && !input {
            scheme.on_primary_container
        } else {
            scheme.on_surface
        },
    };
    let color_motion = remember(|| TimeColorPairMotion::new(color_target));
    launch(color_target, animate_to(color_motion, color_target));
    let (background, foreground) =
        color_motion.with(|m| (m.background.value(), m.foreground.value()));

    let last_input = remember(|| input);
    let mode_rev = remember(|| 0u64);
    let mode_fade = remember(|| TimeScalarMotion::new(1.0, Spec::FastEffects));
    if last_input.get() != input {
        last_input.set(input);
        mode_rev.set(mode_rev.get().wrapping_add(1));
        mode_fade.with_mut(|m| m.snap(0.0));
    }
    launch(mode_rev.get(), animate_to(mode_fade, 1.0));
    let mode_opacity = mode_fade.with(TimeScalarMotion::value).clamp(0.0, 1.0);

    visual_layer().opacity(mode_opacity).child(move || {
        let label = label.clone();
        column().children(move || {
            if input {
                let controller = remember(|| {
                    let mut controller = TextInputController::new(Dp(45.0), Some(Dp(52.0)));
                    controller.set_text(&format_two_digit(value));
                    controller.set_alignment(crate::pipelines::text::editor::TextAlign::Center);
                    controller
                });
                let previous = remember(|| format_two_digit(value));
                let was_focused = remember(|| false);
                let focused = controller.with(|c| c.focus_handler().is_focused());
                if focused != was_focused.get() {
                    was_focused.set(focused);
                    if focused {
                        state.with_mut(|s| s.selection = field);
                        controller.with_mut(|c| c.select_all());
                    }
                }
                if !focused && controller.with(|c| c.text()) != format_two_digit(value) {
                    controller.with_mut(|c| c.set_text(&format_two_digit(value)));
                    previous.set(format_two_digit(value));
                }
                text_input()
                    .modifier(Modifier::new().size(Dp(width), Dp(height)))
                    .controller(controller)
                    .min_width(Dp(width))
                    .min_height(Dp(height))
                    .padding(Dp(10.0))
                    .style(theme.typography.display_medium)
                    .font_size(Dp(45.0))
                    .line_height(Dp(52.0))
                    .background_color(background)
                    .focus_background_color(scheme.primary_container)
                    .border_width(Dp(0.0))
                    .focus_border_width(Dp(2.0))
                    .focus_border_color(scheme.primary)
                    .shape(theme.shapes.small)
                    .text_color(foreground)
                    .accessibility_label(label.clone())
                    .single_line(true)
                    .on_change(move |text| {
                        if text.len() > 2 || !text.bytes().all(|ch| ch.is_ascii_digit()) {
                            return previous.get();
                        }
                        if let Ok(number) = text.parse::<u8>() {
                            let is_24_hour = state.with(TimePickerController::is_24_hour);
                            let valid = match field {
                                TimePickerSelection::Hour => {
                                    if is_24_hour {
                                        number <= 23
                                    } else {
                                        (1..=12).contains(&number)
                                    }
                                }
                                TimePickerSelection::Minute => number <= 59,
                            };
                            if !valid {
                                return previous.get();
                            }
                            state.with_mut(|s| match field {
                                TimePickerSelection::Hour => s.set_hour(if is_24_hour {
                                    number
                                } else {
                                    number % 12 + if s.period() == DayPeriod::Pm { 12 } else { 0 }
                                }),
                                TimePickerSelection::Minute => s.set_minute(number),
                            });
                        }
                        previous.set(text.clone());
                        text
                    });
                spacer().modifier(Modifier::new().height(Dp(4.0)));
                text(label.clone())
                    .style(theme.typography.body_small)
                    .color(scheme.on_surface_variant);
            } else {
                surface()
                    .modifier(
                        Modifier::new()
                            .size(Dp(width), Dp(height))
                            .clear_and_set_semantics(SemanticsArgs {
                                value: Some(format_two_digit(value)),
                                selected: Some(selected),
                                ..Default::default()
                            }),
                    )
                    .style(background.into())
                    .shape(theme.shapes.small)
                    .content_alignment(Alignment::Center)
                    .accessibility_label(label.clone())
                    .on_click(move || {
                        state.with_mut(|s| s.selection = field);
                        focus::defer_keyboard_until_layout();
                    })
                    .child(move || {
                        text(format_two_digit(value))
                            .style(theme.typography.display_large)
                            .color(foreground);
                    });
            }
        });
    });
}

#[tessera]
fn period_visual_layer(
    state: State<TimePickerController>,
    input: bool,
    interactions: [State<InteractionState>; 2],
    requesters: [FocusRequester; 2],
) {
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let scheme = theme.color_scheme;
    let period = state.with(TimePickerController::period);
    let pill_target = if period == DayPeriod::Am { 0.0 } else { 1.0 };
    let pill_motion = remember(|| TimeScalarMotion::new(pill_target, Spec::FastSpatial));
    launch(pill_target.to_bits(), animate_to(pill_motion, pill_target));
    let pill_progress = pill_motion.with(TimeScalarMotion::value);
    let text_target = TimeColorPair {
        background: if period == DayPeriod::Am {
            scheme.on_tertiary_container
        } else {
            scheme.on_surface_variant
        },
        foreground: if period == DayPeriod::Pm {
            scheme.on_tertiary_container
        } else {
            scheme.on_surface_variant
        },
    };
    let text_motion = remember(|| TimeColorPairMotion::new(text_target));
    launch(text_target, animate_to(text_motion, text_target));
    let (am_color, pm_color) = text_motion.with(|m| (m.background.value(), m.foreground.value()));
    tessera_ui::layout::layout(PeriodVisualMeasure {
        input,
        pill_progress,
    })
    .modifier(
        Modifier::new()
            .clip_shape(theme.shapes.small)
            .clear_and_set_semantics(SemanticsArgs::default()),
    )
    .child(move || {
        surface()
            .style(scheme.tertiary_container.into())
            .shape(Shape::RECTANGLE)
            .block_input(false)
            .child(|| {});
        for (index, (label, text_color)) in [("md3-am", am_color), ("md3-pm", pm_color)]
            .into_iter()
            .enumerate()
        {
            surface()
                .style(Color::TRANSPARENT.into())
                .shape(Shape::RECTANGLE)
                .focus_requester(requesters[index])
                .interaction_state(interactions[index])
                .show_ripple(false)
                .block_input(false)
                .content_alignment(Alignment::Center)
                .child(move || {
                    text(I18N.text(label))
                        .style(theme.typography.title_medium)
                        .color(text_color);
                });
        }
        surface()
            .shape(theme.shapes.small)
            .block_input(false)
            .style(SurfaceStyle::Outlined {
                color: scheme.outline,
                width: Dp(1.0),
            });
        surface()
            .shape(Shape::RECTANGLE)
            .block_input(false)
            .style(scheme.outline.into());
    });
}

#[tessera]
fn time_period_selector(state: State<TimePickerController>, input: bool) {
    let period = state.with(TimePickerController::period);
    let requesters = remember(|| [FocusRequester::new(), FocusRequester::new()]).get();
    let interactions = [
        remember(InteractionState::new),
        remember(InteractionState::new),
    ];
    tessera_ui::layout::layout(PeriodMeasure { input })
        .modifier(Modifier::new().semantics(SemanticsArgs {
            test_tag: cfg!(test).then(|| "time-period".to_owned()),
            role: Some(Role::RadioGroup),
            label: Some(I18N.text("md3-am-pm")),
            ..Default::default()
        }))
        .child(move || {
            period_visual_layer(state, input, interactions, requesters);
            for (index, (label, value)) in [("md3-am", DayPeriod::Am), ("md3-pm", DayPeriod::Pm)]
                .into_iter()
                .enumerate()
            {
                surface()
                    .modifier(
                        Modifier::new()
                            .clear_and_set_semantics(SemanticsArgs::default())
                            .push_keyboard_input(PeriodNavigation {
                                state,
                                requesters,
                                index,
                            }),
                    )
                    .style(Color::TRANSPARENT.into())
                    .shape(Shape::RECTANGLE)
                    .interaction_state(interactions[index])
                    .show_state_layer(false)
                    .show_ripple(false)
                    .accessibility_label(I18N.text(label))
                    .focus_requester(requesters[index])
                    .focus_properties(FocusProperties::new().skip_traversal(value != period))
                    .accessibility_role(Role::RadioButton)
                    .accessibility_toggled(if value == period {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .on_click(move || {
                        state.with_mut(|state| state.set_period(value));
                        focus::defer_keyboard_until_layout();
                    });
            }
        });
}

#[derive(Clone, PartialEq)]
struct PeriodMeasure {
    input: bool,
}

impl tessera_ui::LayoutPolicy for PeriodMeasure {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let width = parent.width.clamp(Dp(52.0).to_px());
        let height = parent
            .height
            .clamp(Dp(if self.input { 72.0 } else { 80.0 }).to_px());
        let horizontal = width > height;
        let mut result = LayoutResult::new(ComputedData { width, height });
        let children = scope.children();
        children[0].measure(
            scope,
            &Constraint::new(AxisConstraint::exact(width), AxisConstraint::exact(height)),
        )?;
        result.place_child(children[0], PxPosition::ZERO);
        let target_height = Dp(48.0).to_px();
        // Targets remain outside the visual clip so compact toggles keep 48dp
        // hit areas.
        for (index, child) in children.iter().copied().skip(1).enumerate() {
            let first = if horizontal { width / 2 } else { height / 2 };
            let (w, h, x, y) = if horizontal {
                (
                    if index == 0 { first } else { width - first },
                    target_height,
                    if index == 0 { Px::ZERO } else { first },
                    (height - target_height) / 2,
                )
            } else {
                (
                    width,
                    target_height,
                    Px::ZERO,
                    if index == 0 {
                        first - target_height
                    } else {
                        first
                    },
                )
            };
            child.measure(
                scope,
                &Constraint::new(AxisConstraint::exact(w), AxisConstraint::exact(h)),
            )?;
            result.place_child(child, PxPosition::new(x, y));
        }
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct PeriodVisualMeasure {
    input: bool,
    pill_progress: f32,
}

impl tessera_ui::LayoutPolicy for PeriodVisualMeasure {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let width = parent.width.clamp(Dp(52.0).to_px());
        let height = parent
            .height
            .clamp(Dp(if self.input { 72.0 } else { 80.0 }).to_px());
        let horizontal = width > height;
        let mut result = LayoutResult::new(ComputedData { width, height });
        let children = scope.children();
        let first = if horizontal { width / 2 } else { height / 2 };
        let t = self.pill_progress.clamp(0.0, 1.0);
        let (pill_w, pill_h, pill_pos) = if horizontal {
            let w = first.to_f32() + (width - first - first).to_f32() * t;
            (
                Px(w.round().max(1.0) as i32),
                height,
                PxPosition::from_f32_xy(first.to_f32() * t, 0.0),
            )
        } else {
            let h = first.to_f32() + (height - first - first).to_f32() * t;
            (
                width,
                Px(h.round().max(1.0) as i32),
                PxPosition::from_f32_xy(0.0, first.to_f32() * t),
            )
        };
        children[0].measure(
            scope,
            &Constraint::new(AxisConstraint::exact(pill_w), AxisConstraint::exact(pill_h)),
        )?;
        result.place_child(children[0], pill_pos);
        for (index, child) in children.iter().copied().skip(1).take(2).enumerate() {
            let (w, h, x, y) = if horizontal {
                (
                    if index == 0 { first } else { width - first },
                    height,
                    if index == 0 { Px::ZERO } else { first },
                    Px::ZERO,
                )
            } else {
                (
                    width,
                    if index == 0 { first } else { height - first },
                    Px::ZERO,
                    if index == 0 { Px::ZERO } else { first },
                )
            };
            child.measure(
                scope,
                &Constraint::new(AxisConstraint::exact(w), AxisConstraint::exact(h)),
            )?;
            result.place_child(child, PxPosition::new(x, y));
        }
        children[3].measure(
            scope,
            &Constraint::new(AxisConstraint::exact(width), AxisConstraint::exact(height)),
        )?;
        result.place_child(children[3], PxPosition::ZERO);
        let thickness = Dp(1.0).to_px();
        let (w, h, x, y) = if horizontal {
            (thickness, height, first, Px::ZERO)
        } else {
            (width, thickness, Px::ZERO, first)
        };
        children[4].measure(
            scope,
            &Constraint::new(AxisConstraint::exact(w), AxisConstraint::exact(h)),
        )?;
        result.place_child(children[4], PxPosition::new(x, y));
        Ok(result)
    }
}

#[derive(Clone, Copy)]
struct PeriodNavigation {
    state: State<TimePickerController>,
    requesters: [FocusRequester; 2],
    index: usize,
}

impl KeyboardInputModifierNode for PeriodNavigation {
    fn on_keyboard_input(&self, mut input: KeyboardInput<'_>) {
        if input.key_modifiers.control_key()
            || input.key_modifiers.alt_key()
            || input.key_modifiers.super_key()
            || input.key_modifiers.shift_key()
        {
            return;
        }
        for event in input.keyboard_events.iter() {
            if event.state != winit::event::ElementState::Pressed {
                continue;
            }
            let index = match event.logical_key {
                winit::keyboard::Key::Named(
                    winit::keyboard::NamedKey::ArrowLeft
                    | winit::keyboard::NamedKey::ArrowRight
                    | winit::keyboard::NamedKey::ArrowUp
                    | winit::keyboard::NamedKey::ArrowDown,
                ) => 1 - self.index,
                winit::keyboard::Key::Named(winit::keyboard::NamedKey::Home) => 0,
                winit::keyboard::Key::Named(winit::keyboard::NamedKey::End) => 1,
                _ => continue,
            };
            self.state.with_mut(|state| {
                state.set_period(if index == 0 {
                    DayPeriod::Am
                } else {
                    DayPeriod::Pm
                });
            });
            self.requesters[index].request_focus();
            focus::defer_keyboard_until_layout();
            input.block_keyboard();
            return;
        }
    }
}

fn clock_track(radius: f32) -> ImageVectorData {
    let vertices = [
        [127.0, 128.0 - radius],
        [129.0, 128.0 - radius],
        [129.0, 128.0],
        [127.0, 128.0],
    ]
    .map(|position| ImageVectorVertex {
        position: [position[0] / 256.0, position[1] / 256.0],
        color: Color::WHITE,
    });
    ImageVectorData::new(
        256.0,
        256.0,
        Arc::new(vertices.to_vec()),
        Arc::new(vec![0, 1, 2, 0, 2, 3]),
    )
}

fn target_clock_hand(
    hour: u8,
    minute: u8,
    is_24_hour: bool,
    selection: TimePickerSelection,
) -> (f64, f64) {
    let inner = selection == TimePickerSelection::Hour && is_24_hour && (hour == 0 || hour > 12);
    let radius = if inner {
        f64::from(CLOCK_INNER_RADIUS)
    } else {
        f64::from(CLOCK_OUTER_RADIUS)
    };
    let angle = if selection == TimePickerSelection::Hour {
        f64::from(hour % 12) * f64::from(TAU) / 12.0
    } else {
        f64::from(minute) * f64::from(TAU) / 60.0
    };
    (angle, radius)
}

fn shortest_angle_delta(from: f64, to: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let delta = (to - from).rem_euclid(tau);
    if delta > std::f64::consts::PI {
        delta - tau
    } else {
        delta
    }
}

#[derive(Clone, Copy, PartialEq)]
struct ClockHandTarget {
    angle: f64,
    radius: f64,
}

#[derive(Clone, Copy, PartialEq)]
struct ClockHandMotion {
    angle: Scalar,
    radius: Scalar,
    target: ClockHandTarget,
}

impl ClockHandMotion {
    fn new(target: ClockHandTarget) -> Self {
        Self {
            angle: Scalar::new(target.angle),
            radius: Scalar::new(target.radius),
            target,
        }
    }

    fn snap(&mut self, target: ClockHandTarget) {
        *self = Self::new(target);
    }
}

impl Motion for ClockHandMotion {
    type Target = ClockHandTarget;

    fn is_settled_at(&self, target: &ClockHandTarget) -> bool {
        let delta = shortest_angle_delta(self.angle.value, target.angle).abs();
        !self.angle.is_animating()
            && !self.radius.is_animating()
            && self.target == *target
            && delta <= 1e-6
            && self.radius.value == target.radius
    }

    fn retarget(&mut self, target: ClockHandTarget, now: Instant) {
        self.advance(now);
        self.target = target;
        let angle_target = self.angle.value + shortest_angle_delta(self.angle.value, target.angle);
        self.angle.retarget(angle_target, Spec::Spatial, now);
        self.radius.retarget(target.radius, Spec::Spatial, now);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.angle.advance(now);
        self.radius.advance(now);
        self.angle.is_animating() || self.radius.is_animating()
    }
}

#[derive(Clone, PartialEq)]
struct ClockLayout {
    hand_angle: f32,
    hand_radius: f32,
}

impl tessera_ui::LayoutPolicy for ClockLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let size = CLOCK_SIZE.to_px();
        let mut result = LayoutResult::new(ComputedData {
            width: size,
            height: size,
        });
        let children = scope.children();
        let factor = CLOCK_SIZE.to_pixels_f32() / 256.0;
        for (index, child) in children.iter().copied().enumerate() {
            let measured = child.measure(scope, &Constraint::NONE)?;
            let (x, y) = match index {
                0 | 1 => (128.0, 128.0),
                2 => (
                    128.0 + self.hand_radius * self.hand_angle.sin(),
                    128.0 - self.hand_radius * self.hand_angle.cos(),
                ),
                3 => (128.0, 128.0),
                _ => {
                    let slot = index - 4;
                    let radius = if slot >= 12 {
                        CLOCK_INNER_RADIUS
                    } else {
                        CLOCK_OUTER_RADIUS
                    };
                    let angle = (slot % 12) as f32 * TAU / 12.0;
                    (128.0 + radius * angle.sin(), 128.0 - radius * angle.cos())
                }
            };
            result.place_child(
                child,
                PxPosition::from_f32_xy(
                    x * factor - measured.width.to_f32() / 2.0,
                    y * factor - measured.height.to_f32() / 2.0,
                ),
            );
        }
        Ok(result)
    }
}

#[derive(Clone, Copy)]
struct ClockInput {
    state: State<TimePickerController>,
    dragging: State<bool>,
    hour_step: u8,
    minute_step: u8,
    focus: State<ClockFocus>,
}

impl PointerInputModifierNode for ClockInput {
    fn on_pointer_input(&self, mut input: PointerInput<'_>) {
        if input.pointer_changes.is_empty() {
            return;
        }
        if input
            .pointer_changes
            .iter()
            .any(|c| matches!(c.content, CursorEventContent::Cancelled(_)))
        {
            self.dragging.set(false);
            return;
        }
        let Some(position) = input.cursor_position_rel else {
            if input.has_unconsumed_release() {
                self.dragging.set(false);
            }
            return;
        };
        let pressed = input.pointer_changes.iter().any(|c| {
            !c.is_consumed()
                && matches!(
                    c.content,
                    CursorEventContent::Pressed(PressKeyEventType::Left)
                )
        });
        let released = input.has_unconsumed_release();
        if pressed {
            let width = input.computed_data.width.to_f32();
            let height = input.computed_data.height.to_f32();
            if position.x < 0.0 || position.y < 0.0 || position.x >= width || position.y >= height {
                return;
            }
            self.dragging.set(true);
        }
        if !self.dragging.get() {
            return;
        }
        let center = input.computed_data.width.to_f32() / 2.0;
        let dx = position.x - center;
        let dy = position.y - center;
        let angle = dx.atan2(-dy).rem_euclid(TAU);
        self.state.with_mut(|s| match s.selection {
            TimePickerSelection::Hour => {
                let index = (angle * 12.0 / TAU).round() as u8 % 12;
                let hour = if s.is_24_hour {
                    if dx.hypot(dy) < center * 85.0 / 128.0 {
                        if index == 0 { 0 } else { index + 12 }
                    } else if index == 0 {
                        12
                    } else {
                        index
                    }
                } else {
                    index + if s.period() == DayPeriod::Pm { 12 } else { 0 }
                };
                s.set_hour(
                    (hour / normalize_step(self.hour_step, 23))
                        * normalize_step(self.hour_step, 23),
                );
                if released {
                    s.selection = TimePickerSelection::Minute;
                }
            }
            TimePickerSelection::Minute => {
                let step = normalize_step(self.minute_step, 59);
                let minute = (angle * 60.0 / TAU).round() as u8 % 60;
                s.set_minute((minute / step) * step);
            }
        });
        let slot = self
            .state
            .with(|state| selected_clock_slot(&state.snapshot()));
        let requester = self.focus.with_mut(|focus| {
            focus.anchor = slot;
            focus.requesters[slot]
        });
        requester.request_focus();
        if released {
            self.dragging.set(false);
            focus::defer_keyboard_until_layout();
        }
        input.consume_pointer_changes();
    }
}

#[derive(Clone, Copy)]
struct ClockFocus {
    requesters: [FocusRequester; 24],
    anchor: usize,
    field: TimePickerSelection,
}

impl ClockFocus {
    fn new(snapshot: &TimePickerSnapshot) -> Self {
        Self {
            requesters: std::array::from_fn(|_| FocusRequester::new()),
            anchor: selected_clock_slot(snapshot),
            field: snapshot.selection,
        }
    }
}

fn selected_clock_slot(snapshot: &TimePickerSnapshot) -> usize {
    match snapshot.selection {
        TimePickerSelection::Hour if snapshot.is_24_hour && snapshot.hour == 0 => 12,
        TimePickerSelection::Hour if snapshot.is_24_hour && snapshot.hour > 12 => {
            snapshot.hour as usize
        }
        TimePickerSelection::Hour => (snapshot.hour % 12) as usize,
        TimePickerSelection::Minute => ((snapshot.minute as f32 / 5.0).round() as usize) % 12,
    }
}

fn clock_value_number(field: TimePickerSelection, index: usize) -> u8 {
    match (field, index) {
        (TimePickerSelection::Minute, _) => index as u8 * 5,
        (TimePickerSelection::Hour, 0) => 12,
        (TimePickerSelection::Hour, 12) => 0,
        (TimePickerSelection::Hour, _) => index as u8,
    }
}

fn select_clock_slot(state: State<TimePickerController>, index: usize) {
    state.with_mut(|state| {
        let number = clock_value_number(state.selection, index);
        match state.selection {
            TimePickerSelection::Hour => {
                let hour = if state.is_24_hour {
                    number
                } else {
                    number % 12
                        + if state.period() == DayPeriod::Pm {
                            12
                        } else {
                            0
                        }
                };
                state.set_hour(hour);
            }
            TimePickerSelection::Minute => {
                state.set_minute(number);
            }
        }
    });
}

#[derive(Clone, Copy)]
struct ClockNavigation {
    focus: State<ClockFocus>,
    index: usize,
    count: usize,
}

impl KeyboardInputModifierNode for ClockNavigation {
    fn on_keyboard_input(&self, mut input: KeyboardInput<'_>) {
        if input.key_modifiers.control_key()
            || input.key_modifiers.alt_key()
            || input.key_modifiers.super_key()
            || input.key_modifiers.shift_key()
        {
            return;
        }
        for event in input.keyboard_events.iter() {
            if event.state != winit::event::ElementState::Pressed {
                continue;
            }
            let target = match event.logical_key {
                winit::keyboard::Key::Named(
                    winit::keyboard::NamedKey::ArrowRight | winit::keyboard::NamedKey::ArrowDown,
                ) => (self.index + 1) % self.count,
                winit::keyboard::Key::Named(
                    winit::keyboard::NamedKey::ArrowLeft | winit::keyboard::NamedKey::ArrowUp,
                ) => (self.index + self.count - 1) % self.count,
                winit::keyboard::Key::Named(winit::keyboard::NamedKey::Home) => 0,
                winit::keyboard::Key::Named(winit::keyboard::NamedKey::End) => self.count - 1,
                _ => continue,
            };
            let requester = self.focus.with_mut(|focus| {
                focus.anchor = target;
                focus.requesters[target]
            });
            requester.request_focus();
            focus::defer_keyboard_until_layout();
            input.block_keyboard();
            return;
        }
    }
}

#[tessera]
fn time_clock(state: State<TimePickerController>, hour_step: u8, minute_step: u8) {
    let snapshot = state.with(TimePickerController::snapshot);
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let scheme = theme.color_scheme;
    let dragging = remember(|| false);
    let focus = remember(|| ClockFocus::new(&snapshot));
    let count = if snapshot.is_24_hour && snapshot.selection == TimePickerSelection::Hour {
        24
    } else {
        12
    };
    let current = focus.get();
    if current.field != snapshot.selection
        || current.anchor >= count
        || !current.requesters.iter().any(FocusRequester::is_focused)
    {
        let anchor = selected_clock_slot(&snapshot);
        if current.field != snapshot.selection || current.anchor != anchor {
            focus.with_mut(|focus| {
                focus.anchor = anchor;
                focus.field = snapshot.selection;
            });
        }
    }
    let (target_angle, target_radius) = target_clock_hand(
        snapshot.hour,
        snapshot.minute,
        snapshot.is_24_hour,
        snapshot.selection,
    );
    let hand_target = ClockHandTarget {
        angle: target_angle,
        radius: target_radius,
    };
    let hand_motion = remember(|| ClockHandMotion::new(hand_target));
    if dragging.get() {
        if !hand_motion.with(|m| m.is_settled_at(&hand_target)) {
            hand_motion.with_mut(|m| m.snap(hand_target));
        }
    } else {
        launch(hand_target, animate_to(hand_motion, hand_target));
    }
    let (hand_angle, hand_radius) =
        hand_motion.with(|m| (m.angle.value as f32, m.radius.value as f32));

    let last_selection = remember(|| snapshot.selection);
    let digit_rev = remember(|| 0u64);
    let digit_fade = remember(|| TimeScalarMotion::new(1.0, Spec::FastEffects));
    if last_selection.get() != snapshot.selection {
        last_selection.set(snapshot.selection);
        digit_rev.set(digit_rev.get().wrapping_add(1));
        digit_fade.with_mut(|m| m.snap(0.0));
    }
    launch(digit_rev.get(), animate_to(digit_fade, 1.0));
    let digit_opacity = digit_fade.with(TimeScalarMotion::value).clamp(0.0, 1.0);

    let policy = ClockLayout {
        hand_angle,
        hand_radius,
    };
    let interaction = ClockInput {
        state,
        dragging,
        hour_step,
        minute_step,
        focus,
    };
    tessera_ui::layout::layout(policy.clone())
        .modifier(
            Modifier::new()
                .size(CLOCK_SIZE, CLOCK_SIZE)
                .semantics(SemanticsArgs {
                    test_tag: cfg!(test).then(|| "time-clock".to_owned()),
                    role: Some(Role::Group),
                    label: Some(
                        if snapshot.selection == TimePickerSelection::Hour {
                            I18N.text("md3-hours")
                        } else {
                            I18N.text("md3-minutes")
                        }
                        .to_owned(),
                    ),
                    ..Default::default()
                })
                .focus_restorer(
                    None,
                    Some(focus.with(|focus| focus.requesters[focus.anchor])),
                )
                .push_pointer_preview_input(interaction),
        )
        .child(move || {
            surface()
                .modifier(Modifier::new().size(CLOCK_SIZE, CLOCK_SIZE))
                .style(scheme.surface_container_highest.into())
                .shape(Shape::Ellipse)
                .child(|| {});
            let track = tessera_ui::remember_with_key(hand_radius.to_bits(), move || {
                clock_track(hand_radius)
            })
            .get();
            icon()
                .painter(track)
                .size(CLOCK_SIZE)
                .rotation(hand_angle.to_degrees())
                .tint(scheme.primary)
                .tint_mode(TintMode::Solid);
            surface()
                .modifier(Modifier::new().size(Dp(48.0), Dp(48.0)))
                .style(scheme.primary.into())
                .shape(Shape::Ellipse)
                .content_alignment(Alignment::Center)
                .child(move || {
                    if snapshot.selection == TimePickerSelection::Minute
                        && !snapshot.minute.is_multiple_of(5)
                    {
                        surface()
                            .modifier(Modifier::new().size(Dp(4.0), Dp(4.0)))
                            .style(scheme.on_primary.into())
                            .shape(Shape::Ellipse)
                            .child(|| {});
                    }
                });
            surface()
                .modifier(Modifier::new().size(Dp(8.0), Dp(8.0)))
                .style(scheme.primary.into())
                .shape(Shape::Ellipse)
                .child(|| {});
            for index in 0..count {
                clock_value(state, focus, index, count, digit_opacity);
            }
        });
}

#[tessera]
fn clock_value(
    state: State<TimePickerController>,
    focus: State<ClockFocus>,
    index: usize,
    count: usize,
    digit_opacity: f32,
) {
    let snapshot = state.with(TimePickerController::snapshot);
    let theme = use_context::<MaterialTheme>().expect("theme").get();
    let number = clock_value_number(snapshot.selection, index);
    let selected = index == selected_clock_slot(&snapshot);
    let (requester, anchor) = focus.with(|focus| (focus.requesters[index], focus.anchor));
    let field = if snapshot.selection == TimePickerSelection::Hour {
        I18N.text("md3-hour")
    } else {
        I18N.text("md3-minute")
    };
    let total = if snapshot.selection == TimePickerSelection::Minute {
        60
    } else if snapshot.is_24_hour {
        24
    } else {
        12
    };
    surface()
        .modifier(
            Modifier::new()
                .size(Dp(48.0), Dp(48.0))
                .clear_and_set_semantics(SemanticsArgs {
                    selected: Some(selected),
                    ..Default::default()
                })
                .on_focus_event(move |state: tessera_ui::FocusState| {
                    if state.is_focused() && focus.with(|focus| focus.anchor != index) {
                        focus.with_mut(|focus| focus.anchor = index);
                    }
                })
                .push_keyboard_input(ClockNavigation {
                    focus,
                    index,
                    count,
                }),
        )
        .style(Color::TRANSPARENT.into())
        .shape(Shape::Ellipse)
        .show_ripple(false)
        .focus_requester(requester)
        .focus_properties(FocusProperties::new().skip_traversal(index != anchor))
        .accessibility_label(I18N.format(
            "md3-clock-value",
            [
                ("field", field.into()),
                ("number", number.into()),
                ("total", total.into()),
            ],
        ))
        .on_click(move || select_clock_slot(state, index))
        .content_alignment(Alignment::Center)
        .child(move || {
            visual_layer().opacity(digit_opacity).child(move || {
                text(if snapshot.selection == TimePickerSelection::Minute {
                    format_two_digit(number)
                } else {
                    number.to_string()
                })
                .style(theme.typography.body_large)
                .color(if selected {
                    theme.color_scheme.on_primary
                } else {
                    theme.color_scheme.on_surface
                });
            });
        });
}

/// # time_picker_dialog
///
/// Render a time picker dialog body with optional action buttons.
///
/// ## Usage
///
/// Use as the content of [`dialog`](crate::md3::dialog::dialog) for modal time selection.
///
/// ## Parameters
///
/// - `controller` — state handle used by the embedded time picker.
/// - `title` — optional override for the dialog title.
/// - `confirm_button` — optional confirm button content.
/// - `dismiss_button` — optional dismiss button content.
/// - `show_mode_toggle` — whether the display mode toggle is shown.
/// - `picker_modifier` — modifier chain applied to the embedded picker.
/// - `picker_initial_hour` — initial picker hour.
/// - `picker_initial_minute` — initial picker minute.
/// - `picker_is_24_hour` — whether the picker uses 24-hour mode.
/// - `picker_display_mode` — initial picker display mode.
/// - `picker_hour_step` — hour step size for the picker.
/// - `picker_minute_step` — minute step size for the picker.
/// - `picker_layout` — preferred dial arrangement; defaults to vertical.
///
/// ## Examples
///
/// ```
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
/// use tessera_ui::remember;
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// use tessera_components::md3::time_picker::{TimePickerLayout, TimePickerController, time_picker_dialog};
///
/// # material_theme()
/// #     .theme(|| MaterialTheme::default())
/// #     .child(|| {
/// let state = remember(TimePickerController::default);
/// time_picker_dialog()
///     .controller(state)
///     .picker_layout(TimePickerLayout::Horizontal);
/// # });
/// # }
/// ```
#[tessera]
pub fn time_picker_dialog(
    controller: Option<State<TimePickerController>>,
    #[prop(into)] title: Option<String>,
    confirm_button: Option<RenderSlot>,
    dismiss_button: Option<RenderSlot>,
    show_mode_toggle: Option<bool>,
    picker_modifier: Option<Modifier>,
    picker_initial_hour: Option<u8>,
    picker_initial_minute: Option<u8>,
    picker_is_24_hour: Option<bool>,
    picker_display_mode: Option<TimePickerDisplayMode>,
    picker_hour_step: Option<u8>,
    picker_minute_step: Option<u8>,
    picker_layout: Option<TimePickerLayout>,
) {
    let show_mode_toggle = show_mode_toggle.unwrap_or(true);
    let picker_modifier = picker_modifier.unwrap_or_default();
    let picker_initial_hour = picker_initial_hour.unwrap_or(0);
    let picker_initial_minute = picker_initial_minute.unwrap_or(0);
    let picker_is_24_hour = picker_is_24_hour.unwrap_or(false);
    let picker_display_mode = picker_display_mode.unwrap_or_default();
    let picker_hour_step = picker_hour_step.unwrap_or(1);
    let picker_minute_step = picker_minute_step.unwrap_or(1);
    let state = if let Some(state) = controller {
        state
    } else {
        remember(|| {
            TimePickerController::new(
                picker_initial_hour,
                picker_initial_minute,
                picker_is_24_hour,
                picker_display_mode,
            )
        })
    };
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let modifier = Modifier::new();
    #[cfg(test)]
    let modifier = modifier.push_semantics(TimePickerTag("time-picker-dialog"));
    tessera_ui::layout::layout(TimeDialogMeasure {
        arrangement: picker_layout.unwrap_or_default(),
        input: state.with(|state| state.display_mode() == TimePickerDisplayMode::Input),
    })
    .modifier(modifier)
    .child(move || {
        text(
            title
                .clone()
                .unwrap_or_else(|| I18N.text("md3-select-time")),
        )
        .style(theme.typography.label_medium)
        .color(theme.color_scheme.on_surface_variant);
        time_picker()
            .modifier(picker_modifier.clone())
            .controller(state)
            .hour_step(picker_hour_step)
            .minute_step(picker_minute_step)
            .layout(picker_layout.unwrap_or_default());
        row()
            .modifier(Modifier::new().fill_max_width().height(Dp(40.0)))
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .children(move || {
                if show_mode_toggle {
                    time_display_mode_toggle(state);
                }
                spacer().modifier(Modifier::new().weight(1.0));
                provide_context(
                    ContentColor {
                        current: theme.color_scheme.primary,
                    },
                    || {
                        row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(move || {
                                if let Some(dismiss) = dismiss_button {
                                    dismiss.render();
                                }
                                if dismiss_button.is_some() && confirm_button.is_some() {
                                    spacer().modifier(Modifier::new().width(Dp(8.0)));
                                }
                                if let Some(confirm) = confirm_button {
                                    confirm.render();
                                }
                            });
                    },
                );
            });
    });
}

#[derive(Clone, PartialEq)]
struct TimeDialogMeasure {
    arrangement: TimePickerLayout,
    input: bool,
}

impl tessera_ui::LayoutPolicy for TimeDialogMeasure {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let gap = Dp(
            if !self.input
                && self.arrangement == TimePickerLayout::Horizontal
                && parent
                    .width
                    .max
                    .is_none_or(|width| width >= Dp(524.0).to_px())
            {
                0.0
            } else {
                20.0
            },
        )
        .to_px();
        let title = children[0].probe(
            scope,
            &Constraint::new(parent.width.without_min(), AxisConstraint::NONE),
        )?;
        let mut body = children[1].measure(
            scope,
            &Constraint::new(
                parent.width.without_min(),
                (parent.height - title.height - gap - Dp(64.0).to_px()).without_min(),
            ),
        )?;
        let resolved_gap = Dp(
            if !self.input
                && self.arrangement == TimePickerLayout::Horizontal
                && body.width >= Dp(524.0).to_px()
            {
                0.0
            } else {
                20.0
            },
        )
        .to_px();
        if resolved_gap != gap {
            body = children[1].measure(
                scope,
                &Constraint::new(
                    parent.width.without_min(),
                    (parent.height - title.height - resolved_gap - Dp(64.0).to_px()).without_min(),
                ),
            )?;
        }
        let title = children[0].measure(
            scope,
            &Constraint::new(AxisConstraint::exact(body.width), AxisConstraint::NONE),
        )?;
        let actions = children[2].measure(
            scope,
            &Constraint::new(
                AxisConstraint::exact(body.width),
                AxisConstraint::exact(Dp(40.0).to_px()),
            ),
        )?;
        let body_y = title.height + resolved_gap;
        let actions_y = body_y + body.height + Dp(24.0).to_px();
        let mut result = LayoutResult::new(ComputedData {
            width: parent.width.clamp(body.width),
            height: parent.height.clamp(actions_y + actions.height),
        });
        result.place_child(children[0], PxPosition::ZERO);
        result.place_child(children[1], PxPosition::new(Px::ZERO, body_y));
        result.place_child(children[2], PxPosition::new(Px::ZERO, actions_y));
        Ok(result)
    }
}

#[tessera]
fn time_display_mode_toggle(state: State<TimePickerController>) {
    let input = state.with(|s| s.display_mode == TimePickerDisplayMode::Input);
    icon_button()
        .standard()
        .icon(if input {
            filled::SCHEDULE_SVG
        } else {
            filled::KEYBOARD_SVG
        })
        .accessibility_label(if input {
            I18N.text("md3-switch-to-clock")
        } else {
            I18N.text("md3-switch-to-time-input")
        })
        .on_click(move || {
            state.with_mut(TimePickerController::toggle_display_mode);
            focus::defer_keyboard_until_layout();
        });
}

fn format_two_digit(value: u8) -> String {
    format!("{value:02}")
}

fn hour_for_display(hour: u8, is_24_hour: bool) -> u8 {
    if is_24_hour {
        hour
    } else {
        let hour = hour % 12;
        if hour == 0 { 12 } else { hour }
    }
}

fn normalize_step(step: u8, max: u8) -> u8 {
    if step == 0 { 1 } else { step.min(max) }
}

fn clamp_hour(hour: u8) -> u8 {
    hour.min(23)
}

fn clamp_minute(minute: u8) -> u8 {
    minute.min(59)
}

fn current_time_utc() -> (u8, u8) {
    let duration = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = duration.as_secs();
    let hour = ((secs / 3_600) % 24) as u8;
    let minute = ((secs / 60) % 60) as u8;
    (hour, minute)
}

#[cfg(test)]
mod tests {

    use tessera_foundation::modifier::ModifierExt as _;
    use tessera_ui::{Dp, Modifier, PxPosition, State, remember, tessera, testing::UiTest};

    use crate::md3::theme::material_theme;

    use super::{
        TimePickerController, TimePickerLayout, TimePickerSelection, time_picker,
        time_picker_dialog,
    };

    #[tessera]
    fn clock_fixture(
        is_24_hour: bool,
        output: tessera_ui::testing::TestProbe<Option<State<TimePickerController>>>,
    ) {
        let state = remember(|| TimePickerController::new(10, 8, is_24_hour, Default::default()));
        output.set(Some(state));
        material_theme().child(move || {
            time_picker().controller(state);
        });
    }

    #[tessera]
    fn arrangement_fixture(arrangement: TimePickerLayout, is_24_hour: bool) {
        material_theme().child(move || {
            crate::boxed::boxed().children(move || {
                time_picker().layout(arrangement).is_24_hour(is_24_hour);
            });
        });
    }

    #[test]
    fn dial_arrangement_uses_available_space_and_horizontal_period_geometry() {
        for (arrangement, is_24_hour, viewport, size, clock_x, clock_y) in [
            (
                TimePickerLayout::Vertical,
                false,
                (800, 600),
                (280, 372),
                12,
                116,
            ),
            (
                TimePickerLayout::Horizontal,
                false,
                (800, 600),
                (524, 256),
                268,
                0,
            ),
            (
                TimePickerLayout::Horizontal,
                true,
                (800, 600),
                (524, 256),
                268,
                0,
            ),
            (
                TimePickerLayout::Horizontal,
                false,
                (400, 600),
                (280, 372),
                12,
                116,
            ),
            (
                TimePickerLayout::Horizontal,
                false,
                (524, 300),
                (524, 256),
                268,
                0,
            ),
            (
                TimePickerLayout::Horizontal,
                false,
                (523, 600),
                (280, 372),
                12,
                116,
            ),
        ] {
            let mut session = UiTest::new()
                .content(move || arrangement_fixture(arrangement, is_24_hour))
                .viewport(viewport.0, viewport.1);
            let snapshot = session.frame();
            snapshot.node("time-picker").size(size.0, size.1);
            let clock = snapshot.node("time-clock").bounds();
            assert_eq!((clock.x.raw(), clock.y.raw()), (clock_x, clock_y));
            if !is_24_hour {
                let period = snapshot.node("time-period").bounds();
                if size.0 == 524 {
                    assert_eq!(
                        (
                            period.x.raw(),
                            period.y.raw(),
                            period.width.raw(),
                            period.height.raw()
                        ),
                        (0, 168, 216, 38)
                    );
                } else {
                    assert_eq!(
                        (
                            period.x.raw(),
                            period.y.raw(),
                            period.width.raw(),
                            period.height.raw()
                        ),
                        (228, 0, 52, 80)
                    );
                }
            }
        }
    }

    #[tessera]
    fn constrained_dialog_fixture() {
        material_theme().child(|| {
            crate::boxed::boxed().children(|| {
                time_picker_dialog()
                    .picker_layout(TimePickerLayout::Horizontal)
                    .picker_modifier(Modifier::new().width(Dp(400.0)));
            });
        });
    }

    #[test]
    fn constrained_horizontal_dialog_restores_vertical_header_spacing() {
        let mut session = UiTest::new()
            .content(constrained_dialog_fixture)
            .viewport(800, 600);
        let snapshot = session.frame();
        snapshot.node("time-picker-dialog").size(400, 472);
        let clock = snapshot.node("time-clock").bounds();
        assert_eq!((clock.x.raw(), clock.y.raw()), (72, 152));
    }

    #[test]
    fn dial_pointer_selection_distinguishes_inner_hours_and_advances_to_minutes() {
        for (is_24_hour, radius, expected_hour) in [(false, 101.0, 3), (true, 69.0, 15)] {
            let output = tessera_ui::testing::TestProbe::default();
            let mut session = UiTest::new()
                .content(|| clock_fixture(is_24_hour, output.clone()))
                .viewport(400, 500);
            let snapshot = session.frame();
            snapshot.node("time-clock").size(256, 256);
            let bounds = snapshot.node("time-clock").bounds();
            let cursor = PxPosition::from_f32_xy(
                bounds.x.to_f32() + bounds.width.to_f32() / 2.0 + radius,
                bounds.y.to_f32() + bounds.height.to_f32() / 2.0,
            );
            session.click_at(cursor);
            let state = output.get().unwrap();
            assert_eq!(state.with(TimePickerController::hour), expected_hour);
            assert_eq!(state.with(|s| s.selection), TimePickerSelection::Minute);
            session.click_at(cursor);
            assert_eq!(state.with(TimePickerController::minute), 15);
        }
    }
    #[tessera]
    fn time_input_fixture(
        output: tessera_ui::testing::TestProbe<Option<State<TimePickerController>>>,
    ) {
        let state = remember(|| {
            let mut state =
                TimePickerController::new(10, 8, false, super::TimePickerDisplayMode::Input);
            state.selection = TimePickerSelection::Minute;
            state
        });
        output.set(Some(state));
        material_theme().child(move || {
            crate::column::column().children(move || {
                time_picker().controller(state);
            });
        });
    }

    #[test]
    fn focusing_an_input_updates_the_active_clock_field() {
        let output = tessera_ui::testing::TestProbe::default();
        let mut session = UiTest::new()
            .content(|| time_input_fixture(output.clone()))
            .viewport(400, 500);
        session.frame();
        session.click_at(PxPosition::from_f32_xy(48.0, 36.0));
        session.frames(3);
        assert_eq!(
            output.get().unwrap().with(|s| s.selection),
            TimePickerSelection::Hour
        );
    }
}
