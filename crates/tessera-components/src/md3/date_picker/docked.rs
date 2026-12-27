//! Compact calendars for date fields and anchored date selection.

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Callback, CallbackWith, Color, Dp, Modifier, Px, PxPosition, State, accesskit::Role, launch,
    modifier::FocusModifierExt as _, remember, tessera, use_context, visual_layer,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment, MainAxisAlignment},
    animation::{animate_to, material_motion::Spec},
    boxed::boxed,
    column::column,
    md3::{
        button::button,
        divider::horizontal_divider,
        icon::{IconRotation, icon},
        icon_button::icon_button,
        material_icons::filled,
        modifier::ModifierExt as _,
        scrollable::ScrollableController,
        surface::surface,
        text::text,
        theme::{MaterialAlpha, MaterialTheme, TextStyle},
    },
    res::I18N,
    row::row,
    shape_def::{RoundedCorner, Shape},
    spacer::spacer,
};

use super::{
    CalendarDate, CalendarFocus, CalendarKeyboard, CalendarOwner, DATE_CELL_SIZE, DATE_COLUMNS,
    DATE_PICKER_MAX_WIDTH, DateGridLayout, DatePickerController, PickerScalarMotion, Weekday,
    YearMonth, calendar_day, civil_from_days, days_from_civil, days_in_month, format_month_name,
    format_month_short_name, is_date_selectable, weekday_for_date, weekday_narrow_label,
    weekday_sequence,
};

/// The content displayed beneath a docked calendar's navigation header.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DockedDatePickerView {
    /// The weekday headings and date grid.
    #[default]
    Calendar,
    /// The list of months in the displayed year.
    Month,
    /// The list of years allowed by the date-picker state.
    Year,
}

/// # docked_date_picker
///
/// Select a date with separate month and year menus beside a date-entry field.
///
/// ## Parameters
///
/// - `modifier` — placement and optional constraints on the 360dp calendar.
/// - `controller` — selection, displayed month and selectable-date restrictions.
/// - `view` — optional shared calendar/month/year view state; when omitted, the
///   calendar manages its own view.
/// - `first_day_of_week` — first weekday in the calendar, Monday by default.
/// - `today` — date outlined as today; defaults to the system date.
/// - `show_actions` — show Cancel and OK, enabled by default.
/// - `on_date_change` — called after an allowed date is selected.
/// - `on_cancel`, `on_confirm` — dismissal and confirmation actions; the owner
///   controls the popup and any rollback of an unconfirmed selection.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::date_picker::{CalendarDate, DatePickerController};
/// let mut state = DatePickerController::default();
/// let selected = CalendarDate::new(2025, 8, 17).unwrap();
/// state.set_selected_date(selected);
/// ```
#[tessera]
pub fn docked_date_picker(
    modifier: Option<Modifier>,
    controller: Option<State<DatePickerController>>,
    view: Option<State<DockedDatePickerView>>,
    first_day_of_week: Option<Weekday>,
    today: Option<CalendarDate>,
    show_actions: Option<bool>,
    on_date_change: Option<CallbackWith<CalendarDate>>,
    focus_requester: Option<tessera_ui::FocusRequester>,
    on_cancel: Option<Callback>,
    on_confirm: Option<Callback>,
) {
    let state = if let Some(controller) = controller {
        controller
    } else {
        remember(DatePickerController::default)
    };
    let internal_view = remember(DockedDatePickerView::default);
    let menu = view.unwrap_or(internal_view);
    let current_view = menu.get();
    let last_view = remember(|| current_view);
    let view_rev = remember(|| 0u64);
    let view_fade = remember(|| PickerScalarMotion::new(1.0, Spec::FastEffects));
    if last_view.get() != current_view {
        last_view.set(current_view);
        view_rev.set(view_rev.get().wrapping_add(1));
        view_fade.with_mut(|m| m.snap(0.0));
    }
    launch(view_rev.get(), animate_to(view_fade, 1.0));
    let view_opacity = view_fade.with(PickerScalarMotion::value).clamp(0.0, 1.0);
    let first_day = first_day_of_week.unwrap_or_default();
    let today = today.unwrap_or_else(CalendarDate::today);
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let change = on_date_change.unwrap_or_else(CallbackWith::default_value);
    let corner = RoundedCorner::manual(Dp(16.0), 2.0);
    surface()
        .modifier(modifier.unwrap_or_default().width(DATE_PICKER_MAX_WIDTH))
        .shape(Shape::RoundedRectangle {
            top_left: corner,
            top_right: corner,
            bottom_right: corner,
            bottom_left: corner,
        })
        .style(scheme.surface_container_high.into())
        .accessibility_role(Role::Group)
        .accessibility_label(I18N.text("md3-docked-calendar"))
        .block_input(false)
        .child(move || {
            visual_layer().opacity(view_opacity).child(move || {
                if menu.get() != DockedDatePickerView::Calendar {
                    column()
                        .modifier(Modifier::new().fill_max_width())
                        .children(move || {
                            menu_header(state, menu);
                            match menu.get() {
                                DockedDatePickerView::Month => {
                                    month_menu(state, menu);
                                }
                                DockedDatePickerView::Year => {
                                    year_menu(state, menu);
                                }
                                DockedDatePickerView::Calendar => unreachable!(),
                            }
                            spacer().modifier(Modifier::new().height(Dp(28.0)));
                        });
                } else {
                    calendar_content(
                        state,
                        menu,
                        first_day,
                        today,
                        change,
                        show_actions.unwrap_or(true),
                        (
                            on_cancel.unwrap_or_default(),
                            on_confirm.unwrap_or_default(),
                        ),
                    )
                    .focus_requester_optional(focus_requester);
                }
            });
        });
}

#[tessera]
fn calendar_content(
    state: State<DatePickerController>,
    menu: State<DockedDatePickerView>,
    first_day: Weekday,
    today: CalendarDate,
    change: CallbackWith<CalendarDate>,
    show_actions: bool,
    actions: (Callback, Callback),
    focus_requester: Option<tessera_ui::FocusRequester>,
) {
    let (on_cancel, on_confirm) = actions;
    column()
        .modifier(Modifier::new().fill_max_width().padding_all(Dp(12.0)))
        .children(move || {
            boxed()
                .modifier(Modifier::new().fill_max_width().height(Dp(44.0)))
                .children(move || {
                    header(state, menu);
                });
            calendar(state, first_day, today, change).focus_requester_optional(focus_requester);
            if show_actions {
                spacer().modifier(Modifier::new().height(Dp(8.0)));
                row()
                    .modifier(Modifier::new().fill_max_width().height(Dp(48.0)))
                    .main_axis_alignment(MainAxisAlignment::End)
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        button()
                            .text()
                            .accessibility_label(I18N.text("md3-cancel"))
                            .on_click_shared(on_cancel)
                            .child(move || {
                                text(I18N.text("md3-cancel"));
                            });
                        spacer().modifier(Modifier::new().width(Dp(8.0)));
                        button()
                            .text()
                            .accessibility_label(I18N.text("md3-ok"))
                            .on_click_shared(on_confirm)
                            .child(move || {
                                text(I18N.text("md3-ok"));
                            });
                    });
            }
        });
}

#[tessera]
fn menu_header(state: State<DatePickerController>, menu: State<DockedDatePickerView>) {
    let current = state.with(DatePickerController::displayed_month);
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    boxed()
        .modifier(Modifier::new().fill_max_width().height(Dp(64.0)))
        .children(move || {
            row()
                .modifier(Modifier::new().fill_max_size())
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    for (view, label, description) in [
                        (
                            DockedDatePickerView::Month,
                            format_month_short_name(current.month()),
                            I18N.text("md3-choose-month"),
                        ),
                        (
                            DockedDatePickerView::Year,
                            current.year().to_string(),
                            I18N.text("md3-choose-year"),
                        ),
                    ] {
                        boxed()
                            .alignment(Alignment::Center)
                            .modifier(Modifier::new().weight(1.0).fill_max_height())
                            .children(move || {
                                if menu.get() == view {
                                    menu_button(
                                        label.clone(),
                                        description.clone(),
                                        if view == DockedDatePickerView::Month {
                                            Dp(64.0)
                                        } else {
                                            Dp(72.0)
                                        },
                                        true,
                                        Callback::new(move || {
                                            menu.set(DockedDatePickerView::Calendar)
                                        }),
                                    );
                                } else {
                                    text(label.clone())
                                        .style(theme.typography.label_large)
                                        .color(
                                            theme
                                                .color_scheme
                                                .on_surface
                                                .with_alpha(MaterialAlpha::DISABLED_CONTENT),
                                        );
                                }
                            });
                    }
                });
            boxed()
                .modifier(
                    Modifier::new()
                        .align(Alignment::BottomStart)
                        .fill_max_width(),
                )
                .children(|| {
                    horizontal_divider();
                });
        });
}

#[tessera]
fn header(state: State<DatePickerController>, menu: State<DockedDatePickerView>) {
    let month = state.with(DatePickerController::displayed_month);
    let years = state.with(|state| state.year_range().clone());
    row()
        .modifier(Modifier::new().fill_max_width().height(Dp(48.0)))
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .main_axis_alignment(MainAxisAlignment::SpaceBetween)
        .children(move || {
            arrow(
                I18N.text("md3-previous-month"),
                false,
                month.month() > 1 || month.year() > *years.start(),
                Callback::new(move || state.with_mut(DatePickerController::previous_month)),
            );
            menu_button(
                format_month_short_name(month.month()),
                I18N.text("md3-choose-month"),
                Dp(64.0),
                menu.get() == DockedDatePickerView::Month,
                Callback::new(move || {
                    menu.set(if menu.get() == DockedDatePickerView::Month {
                        DockedDatePickerView::Calendar
                    } else {
                        DockedDatePickerView::Month
                    })
                }),
            );
            arrow(
                I18N.text("md3-next-month"),
                true,
                month.month() < 12 || month.year() < *years.end(),
                Callback::new(move || state.with_mut(DatePickerController::next_month)),
            );
            arrow(
                I18N.text("md3-previous-year"),
                false,
                menu.get() != DockedDatePickerView::Month && month.year() > *years.start(),
                Callback::new(move || {
                    state.with_mut(|state| {
                        state.set_displayed_year(state.displayed_month().year().saturating_sub(1));
                    })
                }),
            );
            menu_button(
                month.year().to_string(),
                I18N.text("md3-choose-year"),
                Dp(72.0),
                menu.get() == DockedDatePickerView::Year,
                Callback::new(move || {
                    menu.set(if menu.get() == DockedDatePickerView::Year {
                        DockedDatePickerView::Calendar
                    } else {
                        DockedDatePickerView::Year
                    })
                }),
            );
            arrow(
                I18N.text("md3-next-year"),
                true,
                menu.get() != DockedDatePickerView::Month && month.year() < *years.end(),
                Callback::new(move || {
                    state.with_mut(|state| {
                        state.set_displayed_year(state.displayed_month().year().saturating_add(1));
                    })
                }),
            );
        });
}

#[tessera]
fn arrow(label: String, next: bool, enabled: bool, action: Callback) {
    boxed()
        .alignment(Alignment::Center)
        .modifier(Modifier::new().size(Dp(48.0), Dp(48.0)))
        .children(move || {
            icon_button()
                .standard()
                .icon(if next {
                    filled::CHEVRON_RIGHT_SVG
                } else {
                    filled::CHEVRON_LEFT_SVG
                })
                .enabled(enabled)
                .accessibility_label(label.clone())
                .on_click_shared(action);
        });
}

#[tessera]
fn menu_button(label: String, description: String, width: Dp, expanded: bool, action: Callback) {
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let chevron_target = if expanded { 180.0 } else { 0.0 };
    let chevron_motion = remember(|| PickerScalarMotion::new(chevron_target, Spec::FastSpatial));
    launch(
        chevron_target.to_bits(),
        animate_to(chevron_motion, chevron_target),
    );
    let chevron_deg = chevron_motion.with(PickerScalarMotion::value);
    surface()
        .modifier(
            Modifier::new()
                .width(width)
                .height(Dp(48.0))
                .clear_and_set_semantics(SemanticsArgs {
                    expanded: Some(expanded),
                    ..Default::default()
                }),
        )
        .shape(Shape::rounded_rectangle(Dp(8.0)))
        .style(tessera_ui::Color::TRANSPARENT.into())
        .content_alignment(Alignment::Center)
        .on_click_shared(action)
        .accessibility_label(description)
        .child(move || {
            let label = label.clone();
            row()
                .modifier(Modifier::new().padding_symmetric(Dp(8.0), Dp::ZERO))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    text(label.clone())
                        .style(theme.typography.label_large)
                        .color(theme.color_scheme.on_surface);
                    spacer().modifier(Modifier::new().width(Dp(4.0)));
                    tessera_ui::provide_context(IconRotation(chevron_deg), move || {
                        icon()
                            .painter(filled::ARROW_DROP_DOWN_SVG)
                            .size(Dp(18.0))
                            .tint(theme.color_scheme.on_surface_variant);
                    });
                });
        });
}

fn cells(month: YearMonth, first: Weekday) -> [CalendarDate; 42] {
    let offset = (weekday_for_date(month.first_date()).index_from_monday()
        - first.index_from_monday())
    .rem_euclid(7);
    let origin = days_from_civil(month.year(), month.month(), 1) - i64::from(offset);
    std::array::from_fn(|index| {
        let (year, month, day) = civil_from_days(origin + index as i64);
        CalendarDate::new(year, month, day).expect("civil day conversion must yield a valid date")
    })
}

#[tessera]
fn weekday_header_grid_docked(first: Weekday, text_style: TextStyle, text_color: Color) {
    tessera_ui::layout::layout(DateGridLayout {
        columns: DATE_COLUMNS,
        row_height: DATE_CELL_SIZE,
    })
    .child(move || {
        for weekday in weekday_sequence(first) {
            boxed()
                .alignment(Alignment::Center)
                .modifier(Modifier::new().size(DATE_CELL_SIZE, DATE_CELL_SIZE))
                .children(move || {
                    text(weekday_narrow_label(weekday))
                        .style(text_style)
                        .color(text_color);
                });
        }
    });
}

#[tessera]
fn date_cells_grid_docked(
    state: State<DatePickerController>,
    today: CalendarDate,
    keyboard: CalendarKeyboard,
    change: CallbackWith<CalendarDate>,
    first: Weekday,
) {
    let snapshot = state.with(DatePickerController::snapshot);
    tessera_ui::layout::layout(DateGridLayout {
        columns: DATE_COLUMNS,
        row_height: DATE_CELL_SIZE,
    })
    .modifier(
        Modifier::new()
            .focus_restorer(None, Some(keyboard.focus_requester()))
            .semantics(SemanticsArgs {
                role: Some(Role::Group),
                label: Some(super::format_month_year(snapshot.displayed_month)),
                ..Default::default()
            }),
    )
    .child(move || {
        for date in cells(snapshot.displayed_month, first) {
            day(state, date, today, keyboard, change);
        }
    });
}

#[tessera]
fn calendar(
    state: State<DatePickerController>,
    first: Weekday,
    today: CalendarDate,
    change: CallbackWith<CalendarDate>,
    focus_requester: Option<tessera_ui::FocusRequester>,
) {
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let displayed_month = state.with(DatePickerController::displayed_month);
    let month_index = displayed_month.year() * 12 + i32::from(displayed_month.month());
    let last_month = remember(|| month_index);
    let month_rev = remember(|| 0u64);
    let month_slide = remember(|| PickerScalarMotion::new(0.0, Spec::Spatial));
    let month_fade = remember(|| PickerScalarMotion::new(1.0, Spec::FastEffects));
    if last_month.get() != month_index {
        let dir = if month_index > last_month.get() {
            24.0
        } else {
            -24.0
        };
        last_month.set(month_index);
        month_rev.set(month_rev.get().wrapping_add(1));
        month_slide.with_mut(|m| m.snap(dir));
        month_fade.with_mut(|m| m.snap(0.25));
    }
    launch(month_rev.get(), animate_to(month_slide, 0.0));
    launch(month_rev.get(), animate_to(month_fade, 1.0));
    let month_slide_px = Dp(f64::from(month_slide.with(PickerScalarMotion::value))).to_pixels_f32();
    let month_opacity = month_fade.with(PickerScalarMotion::value).clamp(0.0, 1.0);
    let owner = CalendarOwner::Single(state);
    let initial_date = owner.initial_date(today);
    let focus = remember(move || CalendarFocus::new(initial_date, focus_requester));
    let keyboard = CalendarKeyboard {
        focus,
        owner,
        first_day: first,
    };
    keyboard.sync(today);
    column()
        .modifier(Modifier::new().fill_max_width().height(Dp(336.0)))
        .children(move || {
            weekday_header_grid_docked(
                first,
                theme.typography.body_large,
                theme.color_scheme.on_surface,
            );
            visual_layer()
                .scale(1.0)
                .translation(PxPosition::from_f32_xy(month_slide_px, 0.0))
                .opacity(month_opacity)
                .child(move || {
                    date_cells_grid_docked(state, today, keyboard, change, first);
                });
        });
}

#[tessera]
fn day(
    state: State<DatePickerController>,
    date: CalendarDate,
    today: CalendarDate,
    keyboard: CalendarKeyboard,
    change: CallbackWith<CalendarDate>,
) {
    let snapshot = state.with(DatePickerController::snapshot);
    calendar_day(
        CallbackWith::new(move |date| {
            if state.with_mut(|state| state.set_selected_date(date)) {
                change.call(date);
            }
        }),
        today,
    )
    .cell(date)
    .selected(snapshot.selected_date == Some(date))
    .outside_month(
        date.month() != snapshot.displayed_month.month()
            || date.year() != snapshot.displayed_month.year(),
    )
    .enabled(is_date_selectable(
        date,
        &snapshot.year_range,
        snapshot.is_selectable_date.as_ref(),
        snapshot.is_selectable_year.as_ref(),
    ))
    .keyboard(keyboard);
}

#[tessera]
fn month_menu(state: State<DatePickerController>, menu: State<DockedDatePickerView>) {
    let current = state.with(DatePickerController::displayed_month);
    let scroll = remember(move || {
        let mut scroll = ScrollableController::new();
        let index = i32::from(current.month()).saturating_sub(4).clamp(0, 5);
        scroll.set_scroll_position(PxPosition::new(
            Px::ZERO,
            -Dp(f64::from(index) * 48.0).to_px(),
        ));
        scroll
    });
    column()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .height(Dp(336.0))
                .vertical_scroll(scroll)
                .semantics(SemanticsArgs {
                    role: Some(Role::ListBox),
                    label: Some(I18N.text("md3-choose-month")),
                    ..Default::default()
                }),
        )
        .children(move || {
            for month in 1..=12 {
                month_item(state, menu, month);
            }
        });
}

#[tessera]
fn month_item(state: State<DatePickerController>, menu: State<DockedDatePickerView>, month: u8) {
    let current = state.with(DatePickerController::displayed_month);
    let year = current.year();
    let enabled = (1..=days_in_month(year, month)).any(|day| {
        state.with(|state| {
            is_date_selectable(
                CalendarDate::new_unchecked(year, month, day),
                state.year_range(),
                state.is_selectable_date().as_ref(),
                state.is_selectable_year().as_ref(),
            )
        })
    });
    choice(
        format_month_name(month),
        current.month() == month,
        enabled,
        Callback::new(move || {
            state.with_mut(|state| {
                state.set_displayed_month(YearMonth {
                    month,
                    ..state.displayed_month()
                });
            });
            menu.set(DockedDatePickerView::Calendar);
        }),
    );
}

#[tessera]
fn year_menu(state: State<DatePickerController>, menu: State<DockedDatePickerView>) {
    let current = state.with(DatePickerController::displayed_month);
    let years = state.with(|state| state.year_range().clone());
    let first = i64::from(*years.start());
    let count = (i64::from(*years.end()) - first + 1).max(0) as usize;
    let scroll = remember(move || {
        let mut scroll = ScrollableController::new();
        let index = (i64::from(current.year()) - first - 3).max(0);
        scroll.set_scroll_position(PxPosition::new(Px::ZERO, -Dp(index as f64 * 48.0).to_px()));
        scroll
    });
    let top = scroll.with(|scroll| -scroll.child_position().y);
    let start =
        ((top / Dp(48.0).to_pixels_f32()).floor().max(0.0) as usize).min(count.saturating_sub(1));
    let end = (start + 9).min(count);
    column()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .height(Dp(336.0))
                .vertical_scroll(scroll)
                .semantics(SemanticsArgs {
                    role: Some(Role::ListBox),
                    label: Some(I18N.text("md3-choose-year")),
                    ..Default::default()
                }),
        )
        .children(move || {
            spacer().modifier(Modifier::new().height(Dp(start as f64 * 48.0)));
            for index in start..end {
                year_item(state, menu, (first + index as i64) as i32);
            }
            spacer().modifier(Modifier::new().height(Dp((count - end) as f64 * 48.0)));
        });
}

#[tessera]
fn year_item(state: State<DatePickerController>, menu: State<DockedDatePickerView>, year: i32) {
    let current = state.with(DatePickerController::displayed_month);
    let enabled = state.with(|state| {
        state
            .is_selectable_year()
            .is_none_or(|predicate| predicate.call(year))
    });
    choice(
        year.to_string(),
        current.year() == year,
        enabled,
        Callback::new(move || {
            state.with_mut(|state| state.set_displayed_year(year));
            menu.set(DockedDatePickerView::Calendar);
        }),
    );
}

#[tessera]
fn choice(label: String, selected: bool, enabled: bool, action: Callback) {
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    surface()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .height(Dp(48.0))
                .semantics(SemanticsArgs {
                    selected: Some(selected),
                    ..Default::default()
                }),
        )
        .style(
            if selected {
                theme.color_scheme.surface_container_highest
            } else {
                tessera_ui::Color::TRANSPARENT
            }
            .into(),
        )
        .enabled(enabled)
        .on_click_shared(action)
        .accessibility_role(Role::ListBoxOption)
        .accessibility_label(label.clone())
        .content_alignment(Alignment::CenterStart)
        .child(move || {
            let label = label.clone();
            row()
                .modifier(Modifier::new().padding_symmetric(Dp(16.0), Dp::ZERO))
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    if selected {
                        icon()
                            .painter(filled::CHECK_SVG)
                            .size(Dp(24.0))
                            .tint(theme.color_scheme.on_surface);
                    } else {
                        spacer().modifier(Modifier::new().width(Dp(24.0)));
                    }
                    spacer().modifier(Modifier::new().width(Dp(16.0)));
                    text(label.clone())
                        .style(theme.typography.body_large)
                        .color(theme.color_scheme.on_surface);
                });
        });
}

#[cfg(test)]
#[path = "docked_tests.rs"]
mod tests;
