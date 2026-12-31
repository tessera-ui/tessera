use tessera_ui::{
    PxPosition, State,
    accesskit::{Action, Role},
    remember, tessera,
    testing::{TestProbe, UiTest},
    winit::keyboard::NamedKey,
};

use crate::column::column;

use super::{super::button::button, CalendarDate, DatePickerStyle, date_picker};

fn date(year: i32, month: u8, day: u8) -> CalendarDate {
    CalendarDate::new(year, month, day).expect("valid date")
}

#[test]
fn calendar_arithmetic_follows_the_gregorian_calendar() {
    assert_eq!(date(2026, 11, 21).weekday(), 6, "a Saturday");
    assert_eq!(date(2000, 1, 1).weekday(), 6, "a Saturday");
    assert_eq!(date(2026, 1, 31).adding_months(1), date(2026, 2, 28));
    assert_eq!(date(2024, 1, 31).adding_months(1), date(2024, 2, 29));
    assert_eq!(date(2000, 3, 1).adding_days(-1), date(2000, 2, 29));
    assert_eq!(date(2026, 12, 31).adding_days(1), date(2027, 1, 1));
    assert_eq!(date(2026, 3, 15).adding_months(-15), date(2024, 12, 15));
    assert!(CalendarDate::new(2026, 2, 29).is_none());
}

#[tessera]
fn fixture(style: DatePickerStyle, probe: TestProbe<Option<State<CalendarDate>>>) {
    let selection = remember(|| date(2026, 11, 21));
    probe.set(Some(selection));
    column().children(move || {
        date_picker(selection.get())
            .style(style)
            .range((date(2026, 1, 1), date(2026, 12, 31)))
            .accessibility_label("Due")
            .on_change(move |next| selection.set(next));
    });
}

#[test]
fn calendar_days_choose_dates_and_the_arrows_change_month() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 400)
        .content(|| fixture(DatePickerStyle::Graphical, probe.clone()));
    ui.frame();
    let selection = probe.get().expect("fixture state");
    let (day, _) = ui.accessibility_node("November 25, 2026");
    assert!(ui.accessibility_action(day, Action::Click));
    ui.frames(2);
    assert_eq!(selection.get(), date(2026, 11, 25));
    let (next, _) = ui.accessibility_node("Next Month");
    assert!(ui.accessibility_action(next, Action::Click));
    ui.frames(2);
    let (day, _) = ui.accessibility_node("December 3, 2026");
    assert!(ui.accessibility_action(day, Action::Click));
    ui.frames(2);
    assert_eq!(selection.get(), date(2026, 12, 3));
}

#[test]
fn field_segments_step_with_the_arrow_keys_within_the_range() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 200)
        .content(|| fixture(DatePickerStyle::Field, probe.clone()));
    ui.frame();
    let selection = probe.get().expect("fixture state");
    let snapshot = ui.inspect_accessibility().expect("published semantics");
    let (month, _) = snapshot
        .find("Month", Role::SpinButton)
        .expect("month segment");
    assert!(ui.accessibility_action(month, Action::Focus));
    ui.frame();
    ui.press_key(NamedKey::ArrowUp);
    ui.frames(2);
    assert_eq!(selection.get(), date(2026, 12, 21));
    ui.press_key(NamedKey::ArrowUp);
    ui.frames(2);
    assert_eq!(
        selection.get(),
        date(2026, 12, 31),
        "a date past the range clamps to its last day"
    );
    let (_, picker) = ui.accessibility_node("Due");
    assert_eq!(picker.value(), Some("December 31, 2026"));
}

#[tessera]
fn labeled_compact_fixture(probe: TestProbe<Option<State<CalendarDate>>>) {
    let selection = remember(|| date(2026, 11, 21));
    probe.set(Some(selection));
    column().children(move || {
        date_picker(selection.get())
            .label("Release Date")
            .style(DatePickerStyle::Compact)
            .today(date(2026, 11, 20))
            .on_change(move |next| selection.set(next));
    });
}

#[test]
fn compact_pill_opens_standalone_calendar_on_pointer_tap_and_closes_on_selection() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 420)
        .content(|| labeled_compact_fixture(probe.clone()));
    ui.frame();
    let selection = probe.get().expect("fixture state");

    let snapshot = ui.inspect_accessibility().expect("published semantics");
    assert!(
        snapshot.find("Month", Role::SpinButton).is_none(),
        "compact style renders an atomic pill without spin segments"
    );
    let (_, pill) = ui.accessibility_node("Release Date");
    assert_eq!(pill.role(), Role::DateInput);
    assert_eq!(pill.value(), Some("November 21, 2026"));
    let bounds = pill.bounds().expect("pill bounds");
    assert!(bounds.y1 - bounds.y0 >= 34.0 && bounds.y1 - bounds.y0 <= 36.0);

    ui.click_at(PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    ));
    ui.frames(3);

    let (day, _) = ui.accessibility_node("November 25, 2026");
    assert!(ui.accessibility_action(day, Action::Click));
    ui.frames(3);
    assert_eq!(selection.get(), date(2026, 11, 25));
    assert_eq!(
        ui.accessibility_node("Release Date").1.value(),
        Some("November 25, 2026")
    );
    assert!(
        ui.inspect_accessibility()
            .expect("published semantics")
            .find("November 25, 2026", Role::Button)
            .is_none(),
        "choosing a day closes the calendar popover"
    );
}

#[tessera]
fn compact_date_time_fixture(probe: TestProbe<Option<State<super::ClockTime>>>) {
    let selection = remember(|| date(2026, 12, 23));
    let time = remember(|| super::ClockTime::new(8, 1).expect("valid time"));
    probe.set(Some(time));
    column().children(move || {
        date_picker(selection.get())
            .label("Quiet Hours Start")
            .style(DatePickerStyle::Compact)
            .time(time.get())
            .on_time_change(move |next| time.set(next));
    });
}

#[test]
fn compact_date_time_pill_renders_companion_time_and_updates_via_popover() {
    assert_eq!(
        super::format_compact_time(super::ClockTime::new(8, 1).expect("time")),
        "8:01 AM"
    );
    assert_eq!(
        super::format_compact_time(super::ClockTime::new(0, 5).expect("time")),
        "12:05 AM"
    );
    assert_eq!(
        super::format_compact_time(super::ClockTime::new(12, 0).expect("time")),
        "12:00 PM"
    );
    assert_eq!(
        super::format_compact_time(super::ClockTime::new(23, 59).expect("time")),
        "11:59 PM"
    );
    assert!(super::ClockTime::new(24, 0).is_none());

    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(420, 420)
        .content(|| compact_date_time_fixture(probe.clone()));
    ui.frame();
    let time = probe.get().expect("time state");
    let (_, time_pill) = ui.accessibility_node("Quiet Hours Start Time");
    assert_eq!(time_pill.value(), Some("8:01 AM"));
    let bounds = time_pill.bounds().expect("time pill bounds");
    ui.click_at(PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    ));
    ui.frames(3);
    let (next_hour, _) = ui.accessibility_node("Next Hour");
    assert!(ui.accessibility_action(next_hour, Action::Click));
    ui.frames(2);
    assert_eq!(time.get(), super::ClockTime::new(9, 1).expect("9:01"));
    assert_eq!(
        ui.accessibility_node("Quiet Hours Start Time").1.value(),
        Some("9:01 AM")
    );
}

#[tessera]
fn default_today_compact_fixture(probe: TestProbe<Option<State<CalendarDate>>>) {
    let selection = remember(|| date(2026, 11, 21));
    probe.set(Some(selection));
    column().children(move || {
        date_picker(selection.get())
            .label("Schedule")
            .style(DatePickerStyle::Compact)
            .on_change(move |next| selection.set(next));
    });
}

#[test]
fn compact_pill_without_explicit_today_opens_calendar_using_current_utc_date() {
    let probe = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 420)
        .content(|| default_today_compact_fixture(probe.clone()));
    ui.frame();
    let selection = probe.get().expect("fixture state");

    let (_, pill) = ui.accessibility_node("Schedule");
    let bounds = pill.bounds().expect("pill bounds");
    ui.click_at(PxPosition::from_f32_xy(
        ((bounds.x0 + bounds.x1) * 0.5) as f32,
        ((bounds.y0 + bounds.y1) * 0.5) as f32,
    ));
    ui.frames(3);

    let (day, _) = ui.accessibility_node("November 25, 2026");
    assert!(ui.accessibility_action(day, Action::Click));
    ui.frames(3);
    assert_eq!(selection.get(), date(2026, 11, 25));
}

#[tessera]
fn closing_date_popover_fixture(clicks: TestProbe<usize>) {
    let selection = remember(|| date(2026, 11, 21));
    column().children(move || {
        date_picker(selection.get())
            .label("Schedule")
            .style(DatePickerStyle::Compact)
            .on_change(move |next| selection.set(next));
        button("Below").on_click(move || clicks.with_mut(|n| *n += 1));
    });
}

#[test]
fn closing_date_picker_popover_does_not_occlude_button_underneath() {
    let clicks = TestProbe::default();
    let mut ui = UiTest::new()
        .viewport(400, 420)
        .content(|| closing_date_popover_fixture(clicks.clone()));
    ui.frame();
    let (pill_id, _) = ui.accessibility_node("Schedule");
    assert!(ui.accessibility_action(pill_id, Action::Click));
    ui.frames(4);
    ui.press_key(NamedKey::Escape);
    ui.frames(1);
    let (_, below) = ui.accessibility_node("Below");
    let b = below.bounds().expect("below bounds");
    ui.click_at(PxPosition::from_f32_xy(
        ((b.x0 + b.x1) * 0.5) as f32,
        ((b.y0 + b.y1) * 0.5) as f32,
    ));
    ui.frames(2);
    assert_eq!(
        clicks.get(),
        1,
        "closing date picker popover must not block button click underneath"
    );
}
