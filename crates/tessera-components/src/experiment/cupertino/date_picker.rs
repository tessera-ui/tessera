//! Date pickers with compact calendar pills, editable segmented fields, and graphical calendars.
//!
//! ## Usage
//!
//! Choose a due date, a release schedule, or a date range limit in forms and settings.

use std::time::Duration;

use tessera_foundation::modifier::{
    ClickableArgs, InteractionState, ModifierExt as _, SemanticsArgs,
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, Callback, CallbackWith, Color, Dp,
    DrawModifierContent, DrawModifierContext, DrawModifierNode, FloatRect, FocusRequester,
    FocusTraversalPolicy, KeyboardInput, KeyboardInputModifierNode, Modifier, RenderSlot,
    SemanticsModifierNode, State,
    accesskit::Role,
    launch,
    layout::{Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    remember, tessera,
    time::{SystemTime, UNIX_EPOCH},
    use_context,
    winit::{
        event::ElementState,
        keyboard::{Key, NamedKey},
    },
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment, MainAxisAlignment},
    animation::animate_to,
    boxed::boxed,
    column::column,
    modifier::ModifierExt as _,
    pipelines::perceptual_fill::{PerceptualFillCommand, PerceptualStroke},
    res::I18N,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};

use super::{
    button::{ButtonStyle, button},
    motion::{Eased, SELECTION, mix},
    presentation::{PopupPlacement, SurfaceStyle, present_surface},
    text::text,
    theme::{AccentColor, ControlSize, CupertinoIdiom, CupertinoTheme, TextStyle},
};

#[cfg(test)]
#[path = "date_picker_tests.rs"]
mod tests;

const CELL_SIZE: Dp = Dp(36.0);

/// A day in the proleptic Gregorian calendar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CalendarDate {
    /// Year, such as 2026.
    pub year: i32,
    /// Month from 1 to 12.
    pub month: u8,
    /// Day of the month from 1.
    pub day: u8,
}

impl CalendarDate {
    /// Creates a date, or `None` when the month or day does not exist.
    pub fn new(year: i32, month: u8, day: u8) -> Option<Self> {
        ((1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month))
            .then_some(Self { year, month, day })
    }

    /// Returns the date `days` days later, or earlier when negative.
    pub fn adding_days(self, days: i64) -> Self {
        Self::from_ordinal(self.ordinal() + days)
    }

    /// Returns the date `months` months later, keeping the day within the month.
    pub fn adding_months(self, months: i32) -> Self {
        let index = self.year * 12 + i32::from(self.month) - 1 + months;
        let year = index.div_euclid(12);
        let month = (index.rem_euclid(12) + 1) as u8;
        Self {
            year,
            month,
            day: self.day.min(days_in_month(year, month)),
        }
    }

    /// Day of the week, from 0 for Sunday to 6 for Saturday.
    pub fn weekday(self) -> u8 {
        // The ordinal counts from 0001-01-01, a Monday.
        ((self.ordinal() + 1).rem_euclid(7)) as u8
    }

    fn ordinal(self) -> i64 {
        let year = i64::from(self.year) - 1;
        let mut days =
            year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
        for month in 1..self.month {
            days += i64::from(days_in_month(self.year, month));
        }
        days + i64::from(self.day) - 1
    }

    fn from_ordinal(ordinal: i64) -> Self {
        let mut year = (ordinal / 366 + 1) as i32;
        while Self::new(year + 1, 1, 1).is_some_and(|date| date.ordinal() <= ordinal) {
            year += 1;
        }
        while (Self {
            year,
            month: 1,
            day: 1,
        })
        .ordinal()
            > ordinal
        {
            year -= 1;
        }
        let mut remaining = ordinal
            - Self {
                year,
                month: 1,
                day: 1,
            }
            .ordinal();
        let mut month = 1;
        while remaining >= i64::from(days_in_month(year, month)) {
            remaining -= i64::from(days_in_month(year, month));
            month += 1;
        }
        Self {
            year,
            month,
            day: remaining as u8 + 1,
        }
    }

    fn clamped(self, range: Option<(CalendarDate, CalendarDate)>) -> Self {
        match range {
            Some((first, last)) => self.max(first).min(last),
            None => self,
        }
    }
}

fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        2 if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn current_utc_date() -> CalendarDate {
    let seconds = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_secs() as i64,
        Err(_) => 0,
    };
    CalendarDate {
        year: 1970,
        month: 1,
        day: 1,
    }
    .adding_days(seconds / 86_400)
}

fn month_name(month: u8) -> String {
    let key = match month {
        1 => "cupertino-month-1",
        2 => "cupertino-month-2",
        3 => "cupertino-month-3",
        4 => "cupertino-month-4",
        5 => "cupertino-month-5",
        6 => "cupertino-month-6",
        7 => "cupertino-month-7",
        8 => "cupertino-month-8",
        9 => "cupertino-month-9",
        10 => "cupertino-month-10",
        11 => "cupertino-month-11",
        _ => "cupertino-month-12",
    };
    I18N.text(key)
}

fn short_month_name(month: u8) -> String {
    let key = match month {
        1 => "cupertino-month-short-1",
        2 => "cupertino-month-short-2",
        3 => "cupertino-month-short-3",
        4 => "cupertino-month-short-4",
        5 => "cupertino-month-short-5",
        6 => "cupertino-month-short-6",
        7 => "cupertino-month-short-7",
        8 => "cupertino-month-short-8",
        9 => "cupertino-month-short-9",
        10 => "cupertino-month-short-10",
        11 => "cupertino-month-short-11",
        _ => "cupertino-month-short-12",
    };
    I18N.text(key)
}

fn strip_isolates(value: String) -> String {
    value.replace(['\u{2068}', '\u{2069}'], "")
}

fn format_spoken_date(date: CalendarDate) -> String {
    strip_isolates(I18N.format(
        "cupertino-date-medium",
        [
            ("month", month_name(date.month).into()),
            ("day", date.day.into()),
            ("year", date.year.into()),
        ],
    ))
}

fn format_compact_date(date: CalendarDate) -> String {
    strip_isolates(I18N.format(
        "cupertino-date-medium",
        [
            ("month", short_month_name(date.month).into()),
            ("day", date.day.into()),
            ("year", date.year.into()),
        ],
    ))
}

/// A wall-clock time with 24-hour `hour` (`0..=23`) and `minute` (`0..=59`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClockTime {
    /// Hour of the day from `0` to `23`.
    pub hour: u8,
    /// Minute of the hour from `0` to `59`.
    pub minute: u8,
}

impl ClockTime {
    /// Creates a clock time, or `None` when `hour >= 24` or `minute >= 60`.
    pub fn new(hour: u8, minute: u8) -> Option<Self> {
        (hour < 24 && minute < 60).then_some(Self { hour, minute })
    }

    /// Returns a time shifted by `hours` (wrapping across midnight).
    pub fn adding_hours(self, hours: i32) -> Self {
        let hour = (i32::from(self.hour) + hours).rem_euclid(24) as u8;
        Self {
            hour,
            minute: self.minute,
        }
    }

    /// Returns a time shifted by `minutes` (wrapping across hours and midnight).
    pub fn adding_minutes(self, minutes: i32) -> Self {
        let total = (i32::from(self.hour) * 60 + i32::from(self.minute) + minutes).rem_euclid(1440);
        Self {
            hour: (total / 60) as u8,
            minute: (total % 60) as u8,
        }
    }
}

fn format_compact_time(time: ClockTime) -> String {
    let suffix = if time.hour < 12 { "AM" } else { "PM" };
    let hour12 = match time.hour % 12 {
        0 => 12,
        other => other,
    };
    format!("{hour12}:{:02} {suffix}", time.minute)
}

/// The appearance of a [`date_picker`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DatePickerStyle {
    /// The platform default compact pill button that opens a graphical calendar popover.
    #[default]
    Automatic,
    /// An atomic pill button showing the formatted date that opens a calendar popover when clicked.
    Compact,
    /// A field with keyboard-editable month, day, and year segments.
    Field,
    /// A segmented date field with an increment/decrement stepper beside it.
    StepperField,
    /// An inline month calendar grid.
    Graphical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Segment {
    Month,
    Day,
    Year,
}

impl Segment {
    fn step(self, date: CalendarDate, by: i32) -> CalendarDate {
        match self {
            Self::Month => date.adding_months(by),
            Self::Day => date.adding_days(i64::from(by)),
            Self::Year => date.adding_months(by * 12),
        }
    }
}

/// # date_picker
///
/// Chooses a calendar date using a compact popover pill, an editable segmented field, or an inline
/// month calendar.
///
/// ## Usage
///
/// Pick due dates, release schedules, and birthdays in forms and settings rows.
///
/// ## Parameters
///
/// - `selection`, `on_change` — the chosen date and requested changes.
/// - `time`, `on_time_change` — optional wall-clock time shown in a companion compact pill beside
///   the date pill, with a lightweight popover for adjusting hours and minutes.
/// - `label` — optional leading title rendered alongside the picker and used as the default
///   accessible name.
/// - `style` — compact pill with a calendar popover, segmented field, stepper field, or inline
///   graphical calendar; defaults to [`DatePickerStyle::Automatic`].
/// - `range` — earliest and latest selectable dates.
/// - `today` — optional override for the highlighted current day in graphical calendars.
/// - `enabled` — whether the date can change; defaults to true.
/// - `modifier` — layout and additional semantics.
/// - `accessibility_label` — spoken name override for the picker.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::date_picker::{CalendarDate, date_picker};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn release_schedule_row() {
///     let due = remember(|| CalendarDate::new(2026, 12, 23).unwrap_or(CalendarDate {
///         year: 2026,
///         month: 12,
///         day: 23,
///     }));
///     date_picker(due.get())
///         .label("Release Date")
///         .on_change(move |date| due.set(date));
/// }
/// ```
#[tessera]
pub fn date_picker(
    selection: CalendarDate,
    on_change: Option<CallbackWith<CalendarDate>>,
    time: Option<ClockTime>,
    on_time_change: Option<CallbackWith<ClockTime>>,
    #[prop(into)] label: Option<String>,
    style: Option<DatePickerStyle>,
    range: Option<(CalendarDate, CalendarDate)>,
    today: Option<CalendarDate>,
    enabled: Option<bool>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
) {
    let enabled = enabled.unwrap_or(true);
    let resolved_style = style.unwrap_or_default();
    let resolved_today = today.unwrap_or_else(current_utc_date);
    let visible_label = label.filter(|value| !value.is_empty());
    let spoken_label = accessibility_label.or_else(|| visible_label.clone());
    let spoken_value = format_spoken_date(selection);

    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let label_style = if idiom.is_touch() {
        TextStyle::body()
    } else {
        TextStyle::default()
    };
    let label_color = if enabled {
        theme.primary_label_color(idiom)
    } else {
        theme.tertiary_label_color()
    };

    let change = CallbackWith::new(move |date: CalendarDate| {
        let date = date.clamped(range);
        if enabled
            && date != selection
            && let Some(on_change) = on_change
        {
            on_change.call(date);
        }
    });
    let change_time = CallbackWith::new(move |next: ClockTime| {
        if enabled
            && Some(next) != time
            && let Some(on_time_change) = on_time_change
        {
            on_time_change.call(next);
        }
    });

    let base_modifier = modifier.unwrap_or_default();

    if let Some(title) = visible_label {
        if resolved_style == DatePickerStyle::Graphical {
            column().modifier(base_modifier).children(move || {
                picker_label(title.clone(), label_style, label_color);
                spacer().modifier(Modifier::new().height(Dp(8.0)));
                calendar(selection, resolved_today, change).modifier(Modifier::new().semantics(
                    date_input_semantics(spoken_label.clone(), spoken_value.clone()),
                ));
            });
        } else {
            row()
                .main_axis_alignment(MainAxisAlignment::SpaceBetween)
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(base_modifier)
                .children(move || {
                    boxed()
                        .alignment(Alignment::CenterStart)
                        .modifier(Modifier::new().weight(1.0))
                        .children(move || {
                            picker_label(title.clone(), label_style, label_color);
                        });
                    spacer().modifier(Modifier::new().width(Dp(12.0)));
                    match resolved_style {
                        DatePickerStyle::Field => {
                            date_field(selection, change, false, enabled).modifier(
                                Modifier::new().semantics(date_input_semantics(
                                    spoken_label.clone(),
                                    spoken_value.clone(),
                                )),
                            );
                        }
                        DatePickerStyle::StepperField => {
                            date_field(selection, change, true, enabled).modifier(
                                Modifier::new().semantics(date_input_semantics(
                                    spoken_label.clone(),
                                    spoken_value.clone(),
                                )),
                            );
                        }
                        DatePickerStyle::Automatic
                        | DatePickerStyle::Compact
                        | DatePickerStyle::Graphical => {
                            compact_field(
                                selection,
                                resolved_today,
                                change,
                                change_time,
                                enabled,
                                spoken_value.clone(),
                            )
                            .time_optional(time)
                            .spoken_label_optional(spoken_label.clone());
                        }
                    }
                });
        }
    } else {
        match resolved_style {
            DatePickerStyle::Graphical => {
                calendar(selection, resolved_today, change).modifier(
                    base_modifier.semantics(date_input_semantics(spoken_label, spoken_value)),
                );
            }
            DatePickerStyle::Field => {
                date_field(selection, change, false, enabled).modifier(
                    base_modifier.semantics(date_input_semantics(spoken_label, spoken_value)),
                );
            }
            DatePickerStyle::StepperField => {
                date_field(selection, change, true, enabled).modifier(
                    base_modifier.semantics(date_input_semantics(spoken_label, spoken_value)),
                );
            }
            DatePickerStyle::Automatic | DatePickerStyle::Compact => {
                compact_field(
                    selection,
                    resolved_today,
                    change,
                    change_time,
                    enabled,
                    spoken_value,
                )
                .time_optional(time)
                .spoken_label_optional(spoken_label)
                .modifier(base_modifier);
            }
        }
    }
}

fn date_input_semantics(label: Option<String>, value: String) -> SemanticsArgs {
    SemanticsArgs {
        role: Some(Role::DateInput),
        label,
        value: Some(value),
        ..Default::default()
    }
}

#[tessera]
fn picker_label(title: String, style: TextStyle, color: Color) {
    text(title)
        .style(style)
        .color(color)
        .single_line(true)
        .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        }));
}

#[tessera]
fn compact_field(
    selection: CalendarDate,
    today: CalendarDate,
    change: CallbackWith<CalendarDate>,
    time: Option<ClockTime>,
    change_time: CallbackWith<ClockTime>,
    enabled: bool,
    spoken_label: Option<String>,
    spoken_value: String,
    modifier: Option<Modifier>,
) {
    let open = remember(|| false);
    if !enabled && open.get() {
        open.set(false);
    }
    let is_open = open.get() && enabled;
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
    let (pill_height, pill_shape, pill_text_style) = if touch {
        (Dp(36.0), Shape::CAPSULE, TextStyle::body())
    } else {
        (
            Dp(34.0),
            Shape::continuous_rounded_rectangle(Dp(8.0)),
            TextStyle {
                font_size: Dp(13.0),
                line_height: Dp(16.0),
                font_weight: 500,
                ..TextStyle::default()
            },
        )
    };
    let ink = if !enabled {
        theme.tertiary_label_color()
    } else if is_open {
        tint
    } else {
        theme.primary_label_color(idiom)
    };

    let dismiss = Callback::new(move || {
        if open.get() {
            open.set(false);
        }
    });
    let toggle_open = Callback::new(move || open.set(!open.get()));
    let calendar_slot = RenderSlot::new(move || calendar_panel(selection, today, change, dismiss));
    let display_text = format_compact_date(selection);
    let time_label = spoken_label
        .as_deref()
        .map(|label| format!("{label} Time"))
        .unwrap_or_else(|| "Time".to_owned());

    let date_pill = RenderSlot::new(move || {
        let spoken_label = spoken_label.clone();
        let spoken_value = spoken_value.clone();
        let display_text = display_text.clone();
        let interaction = remember(InteractionState::new);
        let pressed = enabled && interaction.with(InteractionState::is_pressed);
        let press_motion =
            remember(|| Eased::new(if pressed { 1.0 } else { 0.0 }, Duration::from_millis(110)));
        if pressed && press_motion.with(Eased::value) != 1.0 {
            press_motion.with_mut(|motion| motion.snap(1.0));
        } else if !enabled && press_motion.with(Eased::value) != 0.0 {
            press_motion.with_mut(|motion| motion.snap(0.0));
        }
        launch(pressed, async move {
            if !pressed {
                animate_to(press_motion, 0.0).await;
            }
        });
        let press_t = if pressed {
            1.0
        } else {
            press_motion.with(Eased::value)
        };
        let pill_bg = mix(
            theme.tertiary_system_fill(),
            theme.secondary_system_fill(),
            press_t,
        );
        boxed().children(move || {
            let spoken_label = spoken_label.clone();
            let spoken_value = spoken_value.clone();
            let display_text = display_text.clone();
            boxed()
                .alignment(Alignment::Center)
                .modifier(
                    Modifier::new()
                        .height(pill_height)
                        .background_with_shape(pill_bg, pill_shape)
                        .padding_symmetric(Dp(12.0), Dp::ZERO)
                        .clickable(ClickableArgs {
                            on_click: toggle_open,
                            enabled,
                            role: Some(Role::DateInput),
                            label: spoken_label,
                            interaction_state: Some(interaction),
                            ..Default::default()
                        })
                        .push_semantics(SegmentValue(spoken_value)),
                )
                .children(move || {
                    text(display_text.clone())
                        .style(pill_text_style)
                        .color(ink)
                        .single_line(true)
                        .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                            hidden: true,
                            ..Default::default()
                        }));
                });
            present_surface(
                is_open,
                FloatRect::ZERO,
                SurfaceStyle {
                    placement: PopupPlacement::Below,
                    modal: false,
                    radius: Dp(14.0),
                    padding: Dp(12.0),
                    focus: true,
                },
                calendar_slot,
                dismiss,
            );
        });
    });

    if let Some(clock) = time {
        row()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .modifier(modifier.unwrap_or_default())
            .children(move || {
                date_pill.render();
                spacer().modifier(Modifier::new().width(Dp(6.0)));
                compact_time_pill(
                    clock,
                    change_time,
                    enabled,
                    time_label.clone(),
                    pill_height,
                    pill_shape,
                    pill_text_style,
                );
            });
    } else {
        boxed()
            .modifier(modifier.unwrap_or_default())
            .children_shared(date_pill);
    }
}

#[tessera]
fn compact_time_pill(
    time: ClockTime,
    change_time: CallbackWith<ClockTime>,
    enabled: bool,
    spoken_label: String,
    pill_height: Dp,
    pill_shape: Shape,
    pill_text_style: TextStyle,
) {
    let open = remember(|| false);
    if !enabled && open.get() {
        open.set(false);
    }
    let is_open = open.get() && enabled;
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
    let ink = if !enabled {
        theme.tertiary_label_color()
    } else if is_open {
        tint
    } else {
        theme.primary_label_color(idiom)
    };
    let dismiss = Callback::new(move || {
        if open.get() {
            open.set(false);
        }
    });
    let toggle_open = Callback::new(move || open.set(!open.get()));
    let formatted = format_compact_time(time);
    let panel_slot = RenderSlot::new(move || {
        time_panel(time, change_time, dismiss);
    });
    let interaction = remember(InteractionState::new);
    let pressed = enabled && interaction.with(InteractionState::is_pressed);
    let press_motion =
        remember(|| Eased::new(if pressed { 1.0 } else { 0.0 }, Duration::from_millis(110)));
    if pressed && press_motion.with(Eased::value) != 1.0 {
        press_motion.with_mut(|motion| motion.snap(1.0));
    } else if !enabled && press_motion.with(Eased::value) != 0.0 {
        press_motion.with_mut(|motion| motion.snap(0.0));
    }
    launch(pressed, async move {
        if !pressed {
            animate_to(press_motion, 0.0).await;
        }
    });
    let press_t = if pressed {
        1.0
    } else {
        press_motion.with(Eased::value)
    };
    let pill_bg = mix(
        theme.tertiary_system_fill(),
        theme.secondary_system_fill(),
        press_t,
    );

    boxed().children(move || {
        let formatted = formatted.clone();
        let spoken_label = spoken_label.clone();
        boxed()
            .alignment(Alignment::Center)
            .modifier(
                Modifier::new()
                    .height(pill_height)
                    .background_with_shape(pill_bg, pill_shape)
                    .padding_symmetric(Dp(12.0), Dp::ZERO)
                    .clickable(ClickableArgs {
                        on_click: toggle_open,
                        enabled,
                        role: Some(Role::DateInput),
                        label: Some(spoken_label),
                        interaction_state: Some(interaction),
                        ..Default::default()
                    })
                    .push_semantics(SegmentValue(formatted.clone())),
            )
            .children(move || {
                text(formatted.clone())
                    .style(pill_text_style)
                    .color(ink)
                    .single_line(true)
                    .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                        hidden: true,
                        ..Default::default()
                    }));
            });
        present_surface(
            is_open,
            FloatRect::ZERO,
            SurfaceStyle {
                placement: PopupPlacement::Below,
                modal: false,
                radius: Dp(14.0),
                padding: Dp(12.0),
                focus: true,
            },
            panel_slot,
            dismiss,
        );
    });
}

#[tessera]
fn time_panel(time: ClockTime, change_time: CallbackWith<ClockTime>, dismiss: Callback) {
    let display = format_compact_time(time);
    column()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .children(move || {
            text(display.clone())
                .style(TextStyle::headline())
                .single_line(true);
            spacer().modifier(Modifier::new().height(Dp(10.0)));
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    button("-1h")
                        .style(ButtonStyle::Bordered)
                        .accessibility_label(I18N.text("cupertino-previous-hour"))
                        .on_click(move || change_time.call(time.adding_hours(-1)));
                    spacer().modifier(Modifier::new().width(Dp(6.0)));
                    button("+1h")
                        .style(ButtonStyle::Bordered)
                        .accessibility_label(I18N.text("cupertino-next-hour"))
                        .on_click(move || change_time.call(time.adding_hours(1)));
                    spacer().modifier(Modifier::new().width(Dp(10.0)));
                    button("-15m")
                        .style(ButtonStyle::Bordered)
                        .accessibility_label(I18N.text("cupertino-previous-15-minutes"))
                        .on_click(move || change_time.call(time.adding_minutes(-15)));
                    spacer().modifier(Modifier::new().width(Dp(6.0)));
                    button("+15m")
                        .style(ButtonStyle::Bordered)
                        .accessibility_label(I18N.text("cupertino-next-15-minutes"))
                        .on_click(move || change_time.call(time.adding_minutes(15)));
                });
            spacer().modifier(Modifier::new().height(Dp(10.0)));
            button(I18N.text("cupertino-done"))
                .style(ButtonStyle::BorderedProminent)
                .on_click_shared(dismiss);
        });
}

#[tessera]
fn calendar_panel(
    selection: CalendarDate,
    today: CalendarDate,
    change: CallbackWith<CalendarDate>,
    dismiss: Callback,
) {
    let choose = CallbackWith::new(move |date: CalendarDate| {
        change.call(date);
        dismiss.call();
    });
    calendar(selection, today, choose);
}

struct SegmentValue(String);

impl SemanticsModifierNode for SegmentValue {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.value = Some(self.0.clone());
    }
}

struct SegmentKeys {
    segment: Segment,
    selection: CalendarDate,
    change: CallbackWith<CalendarDate>,
}

impl KeyboardInputModifierNode for SegmentKeys {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        let mut step = 0;
        input.keyboard_events.retain(|event| {
            if event.state != ElementState::Pressed {
                return true;
            }
            match event.logical_key {
                Key::Named(NamedKey::ArrowUp) => step += 1,
                Key::Named(NamedKey::ArrowDown) => step -= 1,
                _ => return true,
            }
            false
        });
        if step != 0 {
            self.change.call(self.segment.step(self.selection, step));
        }
    }
}

#[tessera]
fn date_field(
    selection: CalendarDate,
    change: CallbackWith<CalendarDate>,
    stepper: bool,
    enabled: bool,
    modifier: Option<Modifier>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let accent = match use_context::<AccentColor>() {
        Some(accent) => accent.get().0,
        None => theme.tint_color(),
    };
    let last = remember(|| Segment::Day);
    let shape = Shape::continuous_rounded_rectangle(Dp(6.0));
    let height = if idiom.is_touch() { Dp(34.0) } else { Dp(24.0) };
    let fill = if idiom.is_touch() {
        theme.system_background()
    } else {
        theme.window_background()
    };
    let separator_ink = theme.secondary_label_color();
    let label_ink = if enabled {
        theme.primary_label_color(idiom)
    } else {
        theme.tertiary_label_color()
    };

    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(modifier.unwrap_or_default())
        .children(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(
                    Modifier::new()
                        .height(height)
                        .background_with_shape(fill, shape)
                        .border_with_shape(Dp(1.0), theme.separator_color(), shape)
                        .padding_symmetric(Dp(6.0), Dp::ZERO)
                        .focus_group(None)
                        .focus_traversal_policy(FocusTraversalPolicy::linear()),
                )
                .children(move || {
                    for (index, segment) in [Segment::Month, Segment::Day, Segment::Year]
                        .into_iter()
                        .enumerate()
                    {
                        if index > 0 {
                            text("/").color(separator_ink);
                        }
                        date_segment(segment, selection, change, enabled, last, label_ink, accent);
                    }
                });
            if stepper {
                spacer().modifier(Modifier::new().width(Dp(4.0)));
                date_stepper(selection, change, enabled, last);
            }
        });
}

#[tessera]
fn date_segment(
    segment: Segment,
    selection: CalendarDate,
    change: CallbackWith<CalendarDate>,
    enabled: bool,
    last: State<Segment>,
    label_ink: Color,
    accent: Color,
) {
    let requester = remember(FocusRequester::new).get();
    let focused = requester.is_focused();
    if focused && last.get() != segment {
        last.set(segment);
    }
    let (value, name_key) = match segment {
        Segment::Month => (selection.month.to_string(), "cupertino-month"),
        Segment::Day => (selection.day.to_string(), "cupertino-day"),
        Segment::Year => (selection.year.to_string(), "cupertino-year"),
    };
    let ink = if focused { Color::WHITE } else { label_ink };
    let mut modifier = Modifier::new().padding_symmetric(Dp(3.0), Dp(1.0));
    if focused {
        modifier =
            modifier.background_with_shape(accent, Shape::continuous_rounded_rectangle(Dp(4.0)));
    }
    modifier = modifier.clickable(ClickableArgs {
        on_click: Callback::noop(),
        enabled,
        role: Some(Role::SpinButton),
        label: Some(I18N.text(name_key)),
        focus_requester: Some(requester),
        ..Default::default()
    });
    if enabled {
        modifier = modifier.push_keyboard_input(SegmentKeys {
            segment,
            selection,
            change,
        });
    }
    modifier = modifier.push_semantics(SegmentValue(value.clone()));
    boxed().modifier(modifier).children(move || {
        text(value.clone()).color(ink).single_line(true);
    });
}

#[tessera]
fn date_stepper(
    selection: CalendarDate,
    change: CallbackWith<CalendarDate>,
    enabled: bool,
    last: State<Segment>,
) {
    column().children(move || {
        for (key, by) in [("cupertino-increment", 1), ("cupertino-decrement", -1)] {
            button(if by > 0 { "▲" } else { "▼" })
                .style(ButtonStyle::Borderless)
                .control_size(ControlSize::Mini)
                .enabled(enabled)
                .accessibility_label(I18N.text(key))
                .on_click(move || change.call(last.get().step(selection, by)));
        }
    });
}

#[derive(Clone, PartialEq)]
struct ChevronGlyph {
    color: Color,
    forward: bool,
}

impl DrawModifierNode for ChevronGlyph {
    fn draw(&self, ctx: &mut DrawModifierContext<'_, '_>, content: &mut dyn DrawModifierContent) {
        let points = if self.forward {
            [[0.38, 0.24], [0.64, 0.50], [0.38, 0.76]]
        } else {
            [[0.62, 0.24], [0.36, 0.50], [0.62, 0.76]]
        };
        ctx.render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: Color::TRANSPARENT,
                radii: [Dp::ZERO; 2],
                insets: [Dp(5.0); 4],
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: Some(PerceptualStroke {
                    raster_mask: false,
                    color: self.color,
                    width: Dp(1.8),
                    points,
                }),
                gradient: None,
            });
        content.draw(ctx.render_input);
    }
}

#[tessera]
fn month_chevron_button(
    #[prop(into)] label: String,
    forward: bool,
    color: Color,
    on_click: Callback,
) {
    layout(Stack).modifier(
        Modifier::new()
            .size(Dp(28.0), Dp(28.0))
            .clickable(ClickableArgs {
                on_click,
                role: Some(Role::Button),
                label: Some(label),
                ..Default::default()
            })
            .push_draw(ChevronGlyph { color, forward }),
    );
}

/// A month calendar showing the selection's month, with chevron buttons to change month.
#[tessera]
fn calendar(
    selection: CalendarDate,
    today: CalendarDate,
    change: CallbackWith<CalendarDate>,
    modifier: Option<Modifier>,
) {
    let shown = remember(|| (selection.year, selection.month));
    let (year, month) = shown.get();
    let first = CalendarDate::new(year, month, 1).unwrap_or(selection);
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let accent = match use_context::<AccentColor>() {
        Some(accent) => accent.get().0,
        None => theme.tint_color(),
    };
    let primary_ink = theme.primary_label_color(idiom);
    let muted_ink = theme.tertiary_label_color();

    let prev_month = Callback::new(move || {
        let next = first.adding_months(-1);
        shown.set((next.year, next.month));
    });
    let next_month = Callback::new(move || {
        let next = first.adding_months(1);
        shown.set((next.year, next.month));
    });

    column()
        .modifier(modifier.unwrap_or_default().width(Dp(7.0 * CELL_SIZE.0)))
        .children(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(Modifier::new().fill_max_width().height(Dp(32.0)))
                .children(move || {
                    text(strip_isolates(I18N.format(
                        "cupertino-month-year",
                        [("month", month_name(month).into()), ("year", year.into())],
                    )))
                    .style(TextStyle::subheadline_emphasized())
                    .color(primary_ink);
                    spacer().modifier(Modifier::new().weight(1.0));
                    month_chevron_button(
                        I18N.text("cupertino-previous-month"),
                        false,
                        accent,
                        prev_month,
                    );
                    spacer().modifier(Modifier::new().width(Dp(4.0)));
                    month_chevron_button(
                        I18N.text("cupertino-next-month"),
                        true,
                        accent,
                        next_month,
                    );
                });
            row().children(move || {
                for key in [
                    "cupertino-weekday-sun-narrow",
                    "cupertino-weekday-mon-narrow",
                    "cupertino-weekday-tue-narrow",
                    "cupertino-weekday-wed-narrow",
                    "cupertino-weekday-thu-narrow",
                    "cupertino-weekday-fri-narrow",
                    "cupertino-weekday-sat-narrow",
                ] {
                    let initial = I18N.text(key);
                    boxed()
                        .alignment(Alignment::Center)
                        .modifier(Modifier::new().size(CELL_SIZE, Dp(24.0)))
                        .children(move || {
                            text(initial.clone())
                                .style(TextStyle::caption1().with_weight(600))
                                .color(muted_ink)
                                .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                                    hidden: true,
                                    ..Default::default()
                                }));
                        });
                }
            });
            let lead = i64::from(first.weekday());
            for week in 0..6 {
                row().children(move || {
                    for weekday in 0..7 {
                        let date = first.adding_days(week * 7 + weekday - lead);
                        day_cell(
                            date,
                            date == selection,
                            date == today,
                            date.month == month,
                            accent,
                            primary_ink,
                            muted_ink,
                            change,
                        );
                    }
                });
            }
        });
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn day_cell(
    date: CalendarDate,
    selected: bool,
    is_today: bool,
    in_month: bool,
    accent: Color,
    primary_ink: Color,
    muted_ink: Color,
    change: CallbackWith<CalendarDate>,
) {
    let interaction = remember(InteractionState::new);
    let pressed = interaction.with(InteractionState::is_pressed);
    let press_motion =
        remember(|| Eased::new(if pressed { 1.0 } else { 0.0 }, Duration::from_millis(110)));
    if pressed && press_motion.with(Eased::value) != 1.0 {
        press_motion.with_mut(|motion| motion.snap(1.0));
    }
    launch(pressed, async move {
        if !pressed {
            animate_to(press_motion, 0.0).await;
        }
    });
    let press_t = if pressed {
        1.0
    } else {
        press_motion.with(Eased::value)
    };
    let select_motion = remember(|| Eased::new(if selected { 1.0 } else { 0.0 }, SELECTION));
    launch(
        selected,
        animate_to(select_motion, if selected { 1.0 } else { 0.0 }),
    );
    let select_t = select_motion.with(Eased::value);
    let rest_ink = if is_today {
        accent
    } else if in_month {
        primary_ink
    } else {
        muted_ink
    };
    let ink = if select_t >= 1.0 {
        Color::WHITE
    } else if select_t <= 0.0 {
        rest_ink
    } else {
        mix(rest_ink, Color::WHITE, select_t)
    };
    let weight = if selected || is_today { 700 } else { 400 };
    let on_click = Callback::new(move || change.call(date));
    let mut modifier = Modifier::new()
        .size(CELL_SIZE, CELL_SIZE)
        .clickable(ClickableArgs {
            on_click,
            role: Some(Role::Button),
            label: Some(format_spoken_date(date)),
            interaction_state: Some(interaction),
            ..Default::default()
        });
    if select_t > 0.0 {
        modifier =
            modifier.background_with_shape(accent.with_alpha(accent.a * select_t), Shape::Ellipse);
    } else if press_t > 0.0 {
        modifier =
            modifier.background_with_shape(accent.with_alpha(0.16 * press_t), Shape::Ellipse);
    }
    boxed()
        .alignment(Alignment::Center)
        .modifier(modifier)
        .children(move || {
            text(date.day.to_string())
                .style(TextStyle {
                    font_size: Dp(15.0),
                    line_height: Dp(20.0),
                    font_weight: weight,
                    ..TextStyle::default()
                })
                .color(ink)
                .single_line(true)
                .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }));
        });
}
