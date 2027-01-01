//! Scroll views with overlay scrollers, touch/pointer drag inertia, and edge effects.
//!
//! ## Usage
//!
//! Show content larger than its container, such as long forms, documents, and lists.

use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

use tessera_foundation::{
    modifier::{ModifierExt as _, Padding},
    pointer_gestures::{DragAxis, ScrollGestureConfig, detect_scroll_gestures},
    scroll_physics::{ExponentialInertia, ScrollVelocity, ScrollVelocityTracker},
};
use tessera_ui::{
    AxisConstraint, CallbackWith, Color, ComputedData, Constraint, CursorEventContent,
    DownRequirement, Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode, KeyboardInput,
    KeyboardInputModifierNode, LayoutPolicy, LayoutResult, MeasurementError, Modifier,
    PointerChange, PointerDown, PointerEvent, PointerEventPass, PointerInputScope,
    PressKeyEventType, Px, PxPosition, RenderSlot, ScrollDeltaUnit, ScrollEventSource, State, Task,
    focus::FocusRevealRequest,
    layout::{MeasureScope, PlacementResult, PlacementScope, Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    remember, spawn_local, tessera, use_context,
    winit::{
        event::ElementState,
        keyboard::{Key, NamedKey},
    },
};

use crate::{
    animation::{Delay, animate_to, run_frames},
    column::column,
    pipelines::perceptual_fill::{
        PerceptualFillCommand, PerceptualGradient, PerceptualGradientAxis,
    },
    row::row,
};

use super::{
    motion::Eased,
    theme::{Appearance, CupertinoIdiom, CupertinoTheme},
};

#[cfg(test)]
#[path = "scroll_view_tests.rs"]
mod tests;

const SCROLLER_HOLD: Duration = Duration::from_secs(1);
const SCROLLER_FADE: Duration = Duration::from_millis(250);
const STRETCH_HOLD: Duration = Duration::from_millis(80);
const STRETCH_DECAY: f32 = 16.0;
const INERTIA_DECAY: f32 = 2.0;
const MAX_FLING_SPEED_DP: f32 = 6000.0;
const FIRST_FLING_FRAME_MAX_DT: Duration = Duration::from_millis(32);
const FLING_FRAME_MAX_DT: Duration = Duration::from_millis(100);
const MIN_FLING_SPEED: f32 = 40.0;
const STOP_FLING_SPEED: f32 = 8.0;
const SOFT_EDGE: f64 = 24.0;

fn rubber_band(excess: f32, extent: f32) -> f32 {
    if extent <= 0.0 {
        return 0.0;
    }
    let pulled = excess.abs();
    excess.signum() * (1.0 - 1.0 / (pulled * 0.55 / extent + 1.0)) * extent
}

fn scroll_axis(offset: f32, stretch: f32, delta: f32, max: f32, precise: bool) -> (f32, f32, f32) {
    let position = offset.clamp(0.0, max) + if precise { stretch } else { 0.0 } - delta;
    let next = position.clamp(0.0, max);
    if precise && max > 0.0 {
        (next, position - next, 0.0)
    } else {
        (next, 0.0, next - position)
    }
}

/// The directions a [`scroll_view`] scrolls in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollAxes {
    /// Up and down.
    #[default]
    Vertical,
    /// Left and right.
    Horizontal,
    /// Both directions.
    Both,
}

impl ScrollAxes {
    fn vertical(self) -> bool {
        self != Self::Horizontal
    }

    fn horizontal(self) -> bool {
        self != Self::Vertical
    }
}

/// How content fades where it scrolls under the top edge of a [`scroll_view`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollEdgeEffectStyle {
    /// The platform default, a soft edge fade.
    #[default]
    Automatic,
    /// Content fades into the background over the top `24.0` dp.
    Soft,
    /// A hairline separates the edge from content scrolled under it.
    Hard,
    /// No top edge fade or hairline separator.
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Extents {
    content: (f32, f32),
    viewport: (f32, f32),
}

impl Extents {
    fn max_offset(self) -> (f32, f32) {
        (
            (self.content.0 - self.viewport.0).max(0.0),
            (self.content.1 - self.viewport.1).max(0.0),
        )
    }
}

#[derive(Clone)]
struct ScrollLayout {
    axes: ScrollAxes,
    offset: State<(f32, f32)>,
    stretch: State<(f32, f32)>,
    extents: Rc<Cell<Extents>>,
}

impl PartialEq for ScrollLayout {
    fn eq(&self, other: &Self) -> bool {
        self.axes == other.axes
            && self.offset == other.offset
            && self.stretch == other.stretch
            && Rc::ptr_eq(&self.extents, &other.extents)
    }
}

impl LayoutPolicy for ScrollLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self.axes == other.axes && Rc::ptr_eq(&self.extents, &other.extents)
    }

    fn place(
        &self,
        scope: &PlacementScope<'_>,
        _inner: &PlacementResult,
    ) -> Option<PlacementResult> {
        let viewport = scope.size();
        let children = scope.children();
        let content = children
            .first()
            .map_or(ComputedData::ZERO, |child| child.size());
        let extents = Extents {
            content: (content.width.to_f32(), content.height.to_f32()),
            viewport: (viewport.width.to_f32(), viewport.height.to_f32()),
        };
        self.extents.set(extents);
        let (max_x, max_y) = extents.max_offset();
        let offset = self.offset.get();
        let stretch = self.stretch.get();
        let x = -(offset.0.clamp(0.0, max_x) + rubber_band(stretch.0, extents.viewport.0)).round()
            as i32;
        let y = -(offset.1.clamp(0.0, max_y) + rubber_band(stretch.1, extents.viewport.1)).round()
            as i32;
        let mut result = LayoutResult::new(viewport);
        if let Some(child) = children.first() {
            result.place_child(*child, PxPosition::new(Px(x), Px(y)));
        }
        if let Some(overlay) = children.get(1) {
            result.place_child(*overlay, PxPosition::ZERO);
        }
        Some(result.into_placement_result())
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let free = |scrolls: bool, axis: AxisConstraint| {
            if scrolls {
                AxisConstraint::new(Px::ZERO, None)
            } else {
                axis
            }
        };
        let child_constraint = Constraint::new(
            free(self.axes.horizontal(), parent.width),
            free(self.axes.vertical(), parent.height),
        );
        let children = scope.children();
        let mut content = ComputedData::ZERO;
        if let Some(child) = children.first() {
            content = child.measure(scope, &child_constraint)?.size();
        }
        let viewport = ComputedData {
            width: parent.width.clamp(content.width),
            height: parent.height.clamp(content.height),
        };
        let extents = Extents {
            content: (content.width.to_f32(), content.height.to_f32()),
            viewport: (viewport.width.to_f32(), viewport.height.to_f32()),
        };
        self.extents.set(extents);
        let (max_x, max_y) = extents.max_offset();
        let (x, y) = scope.placement(|| {
            let offset = self.offset.get();
            let stretch = self.stretch.get();
            (
                -(offset.0.clamp(0.0, max_x) + rubber_band(stretch.0, extents.viewport.0)).round()
                    as i32,
                -(offset.1.clamp(0.0, max_y) + rubber_band(stretch.1, extents.viewport.1)).round()
                    as i32,
            )
        });
        let mut result = LayoutResult::new(viewport);
        if let Some(child) = children.first() {
            result.place_child(*child, PxPosition::new(Px(x), Px(y)));
        }
        if let Some(overlay) = children.get(1) {
            overlay.measure(
                scope,
                &Constraint::new(
                    AxisConstraint::exact(viewport.width),
                    AxisConstraint::exact(viewport.height),
                ),
            )?;
            result.place_child(*overlay, PxPosition::ZERO);
        }
        Ok(result)
    }
}

struct ScrollKeyboard {
    axes: ScrollAxes,
    offset: State<(f32, f32)>,
    stretch: State<(f32, f32)>,
    shown: State<Eased>,
    activity_task: Rc<RefCell<Option<Task>>>,
    fling_task: Rc<RefCell<Option<Task>>>,
    extents: Rc<Cell<Extents>>,
}

impl KeyboardInputModifierNode for ScrollKeyboard {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        if input.key_modifiers.control_key()
            || input.key_modifiers.alt_key()
            || input.key_modifiers.super_key()
        {
            return;
        }
        let extents = self.extents.get();
        let (max_x, max_y) = extents.max_offset();
        input.keyboard_events.retain(|event| {
            let Key::Named(named) = event.logical_key else {
                return true;
            };
            if !matches!(
                named,
                NamedKey::PageUp | NamedKey::PageDown | NamedKey::Home | NamedKey::End
            ) {
                return true;
            }
            if event.state != ElementState::Pressed {
                return true;
            }
            let (x, y) = self.offset.get();
            let next = if self.axes.vertical() && max_y > 0.0 {
                let page_step = (extents.viewport.1 * 0.9).max(1.0);
                let target_y = match named {
                    NamedKey::PageDown => (y + page_step).min(max_y),
                    NamedKey::PageUp => (y - page_step).max(0.0),
                    NamedKey::Home => 0.0,
                    NamedKey::End => max_y,
                    _ => y,
                };
                (x, target_y)
            } else if self.axes.horizontal() && max_x > 0.0 {
                let page_step = (extents.viewport.0 * 0.9).max(1.0);
                let target_x = match named {
                    NamedKey::PageDown => (x + page_step).min(max_x),
                    NamedKey::PageUp => (x - page_step).max(0.0),
                    NamedKey::Home => 0.0,
                    NamedKey::End => max_x,
                    _ => x,
                };
                (target_x, y)
            } else {
                (x, y)
            };
            if (next.0 - x).abs() < f32::EPSILON && (next.1 - y).abs() < f32::EPSILON {
                return true;
            }
            self.offset.set(next);
            self.stretch.set((0.0, 0.0));
            self.fling_task.borrow_mut().take();
            restart_activity(&self.activity_task, self.shown);
            false
        });
    }
}

fn restart_activity(slot: &Rc<RefCell<Option<Task>>>, shown: State<Eased>) {
    let task = spawn_local(async move {
        if !shown.is_alive() {
            return;
        }
        shown.set_if_changed(Eased::new(1.0, SCROLLER_FADE));
        wait_delay(SCROLLER_HOLD).await;
        if shown.is_alive() {
            animate_to(shown, 0.0).await;
        }
    });
    *slot.borrow_mut() = Some(task);
}

fn restart_stretch_decay(
    slot: &Rc<RefCell<Option<Task>>>,
    stretch: State<(f32, f32)>,
    dragging: State<bool>,
) {
    let task = spawn_local(async move {
        wait_delay(STRETCH_HOLD).await;
        if !stretch.is_alive() {
            return;
        }
        let mut last = None;
        run_frames(stretch, move |current_stretch, now| {
            if dragging.is_alive() && dragging.get() {
                return false;
            }
            let elapsed = last
                .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
                .unwrap_or(0.0);
            last = Some(now);
            let decay = (-STRETCH_DECAY * elapsed).exp();
            current_stretch.0 *= decay;
            current_stretch.1 *= decay;
            if current_stretch.0.abs() < 0.5 && current_stretch.1.abs() < 0.5 {
                *current_stretch = (0.0, 0.0);
                return false;
            }
            true
        })
        .await;
    });
    *slot.borrow_mut() = Some(task);
}

#[allow(clippy::too_many_arguments)]
fn restart_fling(
    fling_slot: &Rc<RefCell<Option<Task>>>,
    activity_slot: &Rc<RefCell<Option<Task>>>,
    axes: ScrollAxes,
    offset: State<(f32, f32)>,
    dragging: State<bool>,
    shown: State<Eased>,
    extents: Rc<Cell<Extents>>,
    mut velocity: ScrollVelocity,
    release_time: tessera_ui::time::Instant,
) {
    let speed = velocity.x.hypot(velocity.y);
    let max_speed = MAX_FLING_SPEED_DP * (tessera_ui::dp::scale_factor() as f32).max(1.0);
    if !speed.is_finite() || velocity.is_zero() {
        fling_slot.borrow_mut().take();
        return;
    }
    if speed > max_speed {
        let scale = max_speed / speed;
        velocity.x *= scale;
        velocity.y *= scale;
    }
    let activity_slot = activity_slot.clone();
    let task = spawn_local(async move {
        if !shown.is_alive() || !offset.is_alive() {
            return;
        }
        shown.set_if_changed(Eased::new(1.0, SCROLLER_FADE));
        let mut moved = false;
        let mut inertia = ExponentialInertia::new(0.0, 0.0, velocity, INERTIA_DECAY);
        let mut last = Some(release_time);
        let mut first_step = true;
        run_frames(offset, |current_offset, now| {
            if dragging.is_alive() && dragging.get() {
                return false;
            }
            let Some(prev) = last.replace(now) else {
                return true;
            };
            let max_dt = if first_step {
                FIRST_FLING_FRAME_MAX_DT
            } else {
                FLING_FRAME_MAX_DT
            };
            let dt = now.saturating_duration_since(prev).min(max_dt);
            if dt.is_zero() {
                return true;
            }
            first_step = false;
            let step = inertia.advance(dt);
            let (max_x, max_y) = extents.get().max_offset();
            let (mut next_x, mut next_y) = *current_offset;
            if axes.horizontal() {
                let (nx, _, rem_x) = scroll_axis(next_x, 0.0, step.x, max_x, false);
                next_x = nx;
                if rem_x.abs() > f32::EPSILON {
                    inertia.velocity_x = 0.0;
                }
            } else {
                inertia.velocity_x = 0.0;
            }
            if axes.vertical() {
                let (ny, _, rem_y) = scroll_axis(next_y, 0.0, step.y, max_y, false);
                next_y = ny;
                if rem_y.abs() > f32::EPSILON {
                    inertia.velocity_y = 0.0;
                }
            } else {
                inertia.velocity_y = 0.0;
            }
            if (next_x, next_y) != *current_offset {
                *current_offset = (next_x, next_y);
                moved = true;
            }
            inertia.velocity_x.hypot(inertia.velocity_y) >= STOP_FLING_SPEED
        })
        .await;
        if moved && shown.is_alive() {
            restart_activity(&activity_slot, shown);
        }
    });
    *fling_slot.borrow_mut() = Some(task);
}

#[derive(Clone)]
struct Scrollers {
    axes: ScrollAxes,
    offset: State<(f32, f32)>,
    shown: State<Eased>,
    shows_indicators: bool,
    dark: bool,
    extents: Rc<Cell<Extents>>,
    separator_color: Color,
    edge: Option<(ScrollEdgeEffectStyle, Color)>,
}

impl PartialEq for Scrollers {
    fn eq(&self, other: &Self) -> bool {
        self.axes == other.axes
            && self.offset == other.offset
            && self.shown == other.shown
            && self.shows_indicators == other.shows_indicators
            && self.dark == other.dark
            && self.separator_color == other.separator_color
            && self.edge == other.edge
            && Rc::ptr_eq(&self.extents, &other.extents)
    }
}

fn thumb(color: Color, insets: [Dp; 4]) -> PerceptualFillCommand {
    PerceptualFillCommand {
        outline_width: Dp::ZERO,
        snap_to_pixels: false,
        path: None,
        color,
        radii: [Dp(3.5); 2],
        insets,
        clip_radius: None,
        line: None,
        edge_smoothness: 1.0,
        stroke: None,
        gradient: None,
    }
}

impl DrawModifierNode for Scrollers {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        content.draw(context.render_input);
        let extents = self.extents.get();
        let offset = self.offset.get();
        if let Some((style, background)) = self.edge
            && style != ScrollEdgeEffectStyle::None
            && offset.1 > 0.0
        {
            let height = Dp::from_pixels_f32(extents.viewport.1).0;
            let mut metadata = context.render_input.metadata_mut();
            let fragment = metadata.fragment_mut();
            if style == ScrollEdgeEffectStyle::Hard {
                fragment.push_draw_command(PerceptualFillCommand {
                    radii: [Dp::ZERO; 2],
                    ..thumb(
                        self.separator_color,
                        [Dp::ZERO, Dp::ZERO, Dp((height - 1.0).max(0.0)), Dp::ZERO],
                    )
                });
            } else {
                let mut stops = [Color::TRANSPARENT; 7];
                stops[0] = background.with_alpha(0.85);
                stops[1] = background.with_alpha(0.0);
                fragment.push_draw_command(PerceptualFillCommand {
                    radii: [Dp::ZERO; 2],
                    gradient: Some(PerceptualGradient {
                        axis: PerceptualGradientAxis::VerticalRect,
                        count: 2,
                        stops,
                    }),
                    ..thumb(
                        stops[0],
                        [
                            Dp::ZERO,
                            Dp::ZERO,
                            Dp((height - SOFT_EDGE).max(0.0)),
                            Dp::ZERO,
                        ],
                    )
                });
            }
        }
        let alpha = if self.shows_indicators {
            self.shown.with(Eased::value)
        } else {
            0.0
        };
        let color = if self.dark {
            Color::WHITE
        } else {
            Color::BLACK
        }
        .with_alpha(0.5 * alpha);
        if color.a <= 0.0 {
            return;
        }
        let (max_x, max_y) = extents.max_offset();
        let to_dp = |px: f32| Dp::from_pixels_f32(px).0;
        let (width, height) = (to_dp(extents.viewport.0), to_dp(extents.viewport.1));
        let mut metadata = context.render_input.metadata_mut();
        let fragment = metadata.fragment_mut();
        if self.axes.vertical() && max_y > 0.0 && extents.content.1 > 0.0 {
            let length = (height * f64::from(extents.viewport.1 / extents.content.1)).max(18.0);
            let travel = (height - length - 4.0).max(0.0);
            let top = 2.0 + travel * f64::from(offset.1.clamp(0.0, max_y) / max_y);
            fragment.push_draw_command(thumb(
                color,
                [
                    Dp(top),
                    Dp(2.0),
                    Dp((height - top - length).max(0.0)),
                    Dp((width - 9.0).max(0.0)),
                ],
            ));
        }
        if self.axes.horizontal() && max_x > 0.0 && extents.content.0 > 0.0 {
            let length = (width * f64::from(extents.viewport.0 / extents.content.0)).max(18.0);
            let travel = (width - length - 4.0).max(0.0);
            let left = 2.0 + travel * f64::from(offset.0.clamp(0.0, max_x) / max_x);
            fragment.push_draw_command(thumb(
                color,
                [
                    Dp((height - 9.0).max(0.0)),
                    Dp((width - left - length).max(0.0)),
                    Dp(2.0),
                    Dp(left),
                ],
            ));
        }
    }
}

/// # scroll_view
///
/// Scrolls content that is larger than the view with wheel, touch/pointer drag inertia, keyboard
/// paging, and overlay scrollers.
///
/// ## Usage
///
/// Show long forms, documents, and collections that exceed their container bounds, optionally
/// adding `content_padding` so items rest clear of floating Liquid Glass bars while scrolling
/// underneath them full-bleed.
///
/// ## Parameters
///
/// - `axes` — directions the content scrolls in; defaults to [`ScrollAxes::Vertical`].
/// - `shows_indicators` — whether scrollers appear while scrolling; defaults to `true`.
/// - `edge_effect` — how content fades under the top edge once scrolled; defaults to
///   [`ScrollEdgeEffectStyle::Automatic`].
/// - `content_padding` — inner padding around scrolled content while keeping full-bleed viewport
///   clipping.
/// - `modifier` — size and placement overrides.
/// - `child` — the scrolled content.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{scroll_view::scroll_view, text::text};
/// use tessera_foundation::modifier::Padding;
/// use tessera_ui::{Dp, tessera};
///
/// #[tessera]
/// fn document_scroll() {
///     scroll_view()
///         .content_padding(Padding::symmetric(Dp(16.0), Dp(64.0)))
///         .child(|| {
///             for line in 0..50 {
///                 text(format!("Line {line}"));
///             }
///         });
/// }
/// ```
#[tessera]
pub fn scroll_view(
    axes: Option<ScrollAxes>,
    shows_indicators: Option<bool>,
    edge_effect: Option<ScrollEdgeEffectStyle>,
    content_padding: Option<Padding>,
    modifier: Option<Modifier>,
    child: Option<RenderSlot>,
) {
    let axes = axes.unwrap_or_default();
    let offset = remember(|| (0.0f32, 0.0f32));
    let stretch = remember(|| (0.0f32, 0.0f32));
    let dragging = remember(|| false);
    let activity_task = remember(|| Rc::new(RefCell::new(None::<Task>))).get();
    let stretch_task = remember(|| Rc::new(RefCell::new(None::<Task>))).get();
    let fling_task = remember(|| Rc::new(RefCell::new(None::<Task>))).get();
    let extents = remember(|| Rc::new(Cell::new(Extents::default()))).get();
    let shown = remember(|| Eased::new(0.0, SCROLLER_FADE));

    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let dark = theme.appearance == Appearance::Dark;
    let shows_indicators = shows_indicators.unwrap_or(true);

    let wheel_extents = extents.clone();
    let drag_extents = extents.clone();
    let key_extents = extents.clone();
    let reveal_extents = extents.clone();
    let key_activity = activity_task.clone();
    let key_fling = fling_task.clone();
    let wheel_activity = activity_task.clone();
    let wheel_stretch = stretch_task.clone();
    let wheel_fling = fling_task.clone();
    let drag_activity = activity_task.clone();
    let drag_stretch = stretch_task.clone();
    let drag_fling = fling_task.clone();
    let reveal_activity = activity_task.clone();

    let modifier = modifier
        .unwrap_or_default()
        .clip_to_bounds()
        .push_keyboard_input(ScrollKeyboard {
            axes,
            offset,
            stretch,
            shown,
            activity_task: key_activity,
            fling_task: key_fling,
            extents: key_extents,
        })
        .pointer_input(axes, move |mut scope| {
            let wheel_extents = wheel_extents.clone();
            let wheel_activity = wheel_activity.clone();
            let wheel_stretch = wheel_stretch.clone();
            let wheel_fling = wheel_fling.clone();
            async move {
                detect_scroll_gestures(
                    &mut scope,
                    ScrollGestureConfig { consume: false },
                    |event, _change, scroll| {
                        if !event.is_pointer_inside() || scroll.source == ScrollEventSource::Touch {
                            return;
                        }
                        wheel_fling.borrow_mut().take();
                        let (max_x, max_y) = wheel_extents.get().max_offset();
                        let (dx, dy) = scroll.pixel_delta();
                        let precise = scroll.unit == ScrollDeltaUnit::Pixel;
                        let (x, y) = offset.get();
                        let (stretch_x, stretch_y) = stretch.get();
                        let (next_x, next_stretch_x, remaining_x) = if axes.horizontal() {
                            scroll_axis(x, stretch_x, dx, max_x, precise)
                        } else {
                            (x, stretch_x, dx)
                        };
                        let (next_y, next_stretch_y, remaining_y) = if axes.vertical() {
                            scroll_axis(y, stretch_y, dy, max_y, precise)
                        } else {
                            (y, stretch_y, dy)
                        };
                        let (used_x, used_y) = (dx - remaining_x, dy - remaining_y);
                        if (next_x, next_y) != (x, y) {
                            offset.set((next_x, next_y));
                            restart_activity(&wheel_activity, shown);
                        }
                        let next_stretch = (next_stretch_x, next_stretch_y);
                        if next_stretch != (stretch_x, stretch_y) {
                            stretch.set(next_stretch);
                            restart_stretch_decay(&wheel_stretch, stretch, dragging);
                        }
                        if remaining_x.abs() < f32::EPSILON && remaining_y.abs() < f32::EPSILON {
                            scroll.delta_x = 0.0;
                            scroll.delta_y = 0.0;
                        } else if used_x != 0.0 || used_y != 0.0 {
                            let scale_x = if dx != 0.0 { remaining_x / dx } else { 0.0 };
                            let scale_y = if dy != 0.0 { remaining_y / dy } else { 0.0 };
                            scroll.delta_x *= scale_x;
                            scroll.delta_y *= scale_y;
                        }
                    },
                )
                .await;
            }
        })
        .pointer_input(axes, move |mut scope| {
            let drag_extents = drag_extents.clone();
            let drag_activity = drag_activity.clone();
            let drag_stretch = drag_stretch.clone();
            let drag_fling = drag_fling.clone();
            async move {
                let drag_axis = match axes {
                    ScrollAxes::Vertical => Some(DragAxis::Vertical),
                    ScrollAxes::Horizontal => Some(DragAxis::Horizontal),
                    ScrollAxes::Both => None,
                };
                let tracker = RefCell::new(None::<ScrollVelocityTracker>);
                detect_scrollable_drag(
                    &mut scope,
                    axes,
                    drag_axis,
                    &drag_extents,
                    |down| {
                        *tracker.borrow_mut() = Some(ScrollVelocityTracker::new(
                            down.change.timestamp,
                            Duration::from_millis(100),
                            Duration::from_millis(50),
                        ));
                        dragging.set(true);
                        drag_fling.borrow_mut().take();
                    },
                    |_event, change, delta| {
                        let (max_x, max_y) = drag_extents.get().max_offset();
                        let (x, y) = offset.get();
                        let (sx, sy) = stretch.get();
                        let (nx, nsx, _) = if axes.horizontal() {
                            scroll_axis(x, sx, delta.x, max_x, true)
                        } else {
                            (x, sx, 0.0)
                        };
                        let (ny, nsy, _) = if axes.vertical() {
                            scroll_axis(y, sy, delta.y, max_y, true)
                        } else {
                            (y, sy, 0.0)
                        };
                        if (nx, ny) != (x, y) {
                            offset.set((nx, ny));
                            restart_activity(&drag_activity, shown);
                        }
                        if (nsx, nsy) != (sx, sy) {
                            stretch.set((nsx, nsy));
                        }
                        if let Some(velocity_tracker) = tracker.borrow_mut().as_mut() {
                            velocity_tracker.push_delta(
                                change.timestamp,
                                if axes.horizontal() { delta.x } else { 0.0 },
                                if axes.vertical() { delta.y } else { 0.0 },
                            );
                        }
                    },
                    |_event, change| {
                        dragging.set(false);
                        let velocity = tracker
                            .borrow_mut()
                            .take()
                            .and_then(|mut velocity_tracker| {
                                velocity_tracker.resolve(change.timestamp)
                            })
                            .unwrap_or_default();
                        let (sx, sy) = stretch.get();
                        if sx.abs() > 0.0 || sy.abs() > 0.0 {
                            restart_stretch_decay(&drag_stretch, stretch, dragging);
                        } else if velocity.x.hypot(velocity.y) >= MIN_FLING_SPEED {
                            restart_fling(
                                &drag_fling,
                                &drag_activity,
                                axes,
                                offset,
                                dragging,
                                shown,
                                drag_extents.clone(),
                                velocity,
                                change.timestamp,
                            );
                        }
                    },
                    || {
                        *tracker.borrow_mut() = None;
                        if dragging.is_alive() && dragging.get() {
                            dragging.set(false);
                        }
                        if stretch.is_alive() && stretch.get() != (0.0, 0.0) {
                            restart_stretch_decay(&drag_stretch, stretch, dragging);
                        }
                    },
                )
                .await;
            }
        })
        .focus_reveal_handler(CallbackWith::new(move |request: FocusRevealRequest| {
            let target = request.local_target_bounds();
            let viewport = request.local_viewport_bounds();
            let (max_x, max_y) = reveal_extents.get().max_offset();
            let (x, y) = offset.get();
            let next = (
                if axes.horizontal() {
                    reveal(x, target.x, target.width, viewport.x, viewport.width).clamp(0.0, max_x)
                } else {
                    x
                },
                if axes.vertical() {
                    reveal(y, target.y, target.height, viewport.y, viewport.height)
                        .clamp(0.0, max_y)
                } else {
                    y
                },
            );
            if next == (x, y) {
                return false;
            }
            offset.set(next);
            restart_activity(&reveal_activity, shown);
            true
        }));

    let resolved_edge_style = edge_effect.unwrap_or_default();
    let edge_background = if idiom.is_touch() {
        theme.system_background()
    } else {
        theme.window_background()
    };
    let scrollers = Scrollers {
        axes,
        offset,
        shown,
        shows_indicators,
        dark,
        extents: extents.clone(),
        separator_color: theme.separator_color(),
        edge: (resolved_edge_style != ScrollEdgeEffectStyle::None)
            .then_some((resolved_edge_style, edge_background)),
    };

    let child_slot = match child {
        Some(slot) => slot,
        None => RenderSlot::empty(),
    };
    layout(ScrollLayout {
        axes,
        offset,
        stretch,
        extents,
    })
    .modifier(modifier)
    .child(move || {
        scroll_content(axes, child_slot).content_padding_optional(content_padding);
        scroll_overlay(scrollers.clone());
    });
}

#[tessera]
fn scroll_overlay(scrollers: Scrollers) {
    layout(Stack).modifier(Modifier::new().push_draw(scrollers));
}

#[tessera]
fn scroll_content(axes: ScrollAxes, content_padding: Option<Padding>, child: RenderSlot) {
    let mut modifier = Modifier::new();
    if let Some(padding) = content_padding {
        modifier = modifier.padding(padding);
    }
    if axes == ScrollAxes::Horizontal {
        row().modifier(modifier).children_shared(child);
    } else {
        column().modifier(modifier).children_shared(child);
    }
}

fn can_scroll_for_drag(axes: ScrollAxes, extents: Extents, travel: PxPosition) -> bool {
    let (max_x, max_y) = extents.max_offset();
    match axes {
        ScrollAxes::Vertical => max_y > 0.0,
        ScrollAxes::Horizontal => max_x > 0.0,
        ScrollAxes::Both => {
            (max_x > 0.0 && travel.x.abs() > 0.0) || (max_y > 0.0 && travel.y.abs() > 0.0)
        }
    }
}

struct DragCancellation<'a, F: FnMut()> {
    callback: &'a mut F,
    active: bool,
}

impl<F: FnMut()> Drop for DragCancellation<'_, F> {
    fn drop(&mut self) {
        if self.active {
            (self.callback)();
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn detect_scrollable_drag(
    scope: &mut PointerInputScope,
    axes: ScrollAxes,
    axis: Option<DragAxis>,
    extents: &Rc<Cell<Extents>>,
    mut on_start: impl FnMut(&PointerDown),
    mut on_delta: impl FnMut(&PointerEvent, &PointerChange, PxPosition),
    mut on_stop: impl FnMut(&PointerEvent, &PointerChange),
    mut on_cancel: impl FnMut(),
) {
    let slop_px = Dp(8.0).to_pixels_f32();
    loop {
        let Some(down) = scope
            .await_first_down(
                PointerEventPass::Initial,
                Some(PressKeyEventType::Left),
                DownRequirement::Any,
            )
            .await
        else {
            return;
        };
        let mut start = down.position;
        let mut previous = start;
        let mut cancellation = DragCancellation {
            callback: &mut on_cancel,
            active: false,
        };
        'gesture: loop {
            let event = scope.await_pointer_event(PointerEventPass::Main).await;
            if event.is_cancelled() {
                return;
            }
            for mut change in event.changes.iter().cloned() {
                if change.pointer_id != down.change.pointer_id {
                    continue;
                }
                match change.content {
                    CursorEventContent::Moved(position) => {
                        if change.is_consumed() {
                            break 'gesture;
                        }
                        let travel = position - *start.get_or_insert(position);
                        let mut delta = position - previous.replace(position).unwrap_or(position);
                        if !cancellation.active {
                            let (main_dist, cross_dist) = match axis {
                                Some(DragAxis::Horizontal) => (travel.x.abs(), travel.y.abs()),
                                Some(DragAxis::Vertical) => (travel.y.abs(), travel.x.abs()),
                                None => (travel.x.hypot(travel.y), 0.0),
                            };
                            if axis.is_some() && cross_dist >= slop_px && cross_dist > main_dist {
                                break 'gesture;
                            }
                            if main_dist < slop_px || (axis.is_some() && main_dist < cross_dist) {
                                continue;
                            }
                            if !can_scroll_for_drag(axes, extents.get(), travel) {
                                break 'gesture;
                            }
                            on_start(&down);
                            cancellation.active = true;
                        }
                        match axis {
                            Some(DragAxis::Horizontal) => delta.y = 0.0,
                            Some(DragAxis::Vertical) => delta.x = 0.0,
                            None => {}
                        }
                        on_delta(&event, &change, event.local_to_window.inverse_vector(delta));
                        change.consume();
                    }
                    CursorEventContent::Scroll(ref scroll)
                        if cancellation.active && scroll.source == ScrollEventSource::Touch =>
                    {
                        let mut cleared = scroll.clone();
                        cleared.delta_x = 0.0;
                        cleared.delta_y = 0.0;
                        event.set_scroll_remainder(change.pointer_id, cleared);
                        change.consume();
                    }
                    CursorEventContent::Released(PressKeyEventType::Left) => {
                        if cancellation.active && !change.is_consumed() {
                            cancellation.active = false;
                            on_stop(&event, &change);
                            change.consume();
                        }
                        break 'gesture;
                    }
                    CursorEventContent::Cancelled(PressKeyEventType::Left) => break 'gesture,
                    _ => {}
                }
            }
        }
    }
}

fn reveal(offset: f32, start: f32, length: f32, viewport: f32, extent: f32) -> f32 {
    if start < viewport {
        offset - (viewport - start)
    } else if start + length > viewport + extent {
        offset + (start + length - viewport - extent)
    } else {
        offset
    }
}

async fn wait_delay(duration: Duration) {
    let mut delay = Delay::new(None, duration);
    loop {
        if tessera_ui::with_frame_time(|now| delay.elapsed(now)).await {
            break;
        }
    }
}
