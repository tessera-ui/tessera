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
    pointer_gestures::{
        DragAxis, DragGestureConfig, ScrollGestureConfig, detect_drag_gestures,
        detect_scroll_gestures,
    },
    scroll_physics::{ExponentialInertia, ScrollVelocity, ScrollVelocityTracker},
};
use tessera_ui::{
    AxisConstraint, CallbackWith, Color, ComputedData, Constraint, Dp, DrawModifierContent,
    DrawModifierContext, DrawModifierNode, KeyboardInput, KeyboardInputModifierNode, LayoutPolicy,
    LayoutResult, MeasurementError, Modifier, Px, PxPosition, RenderSlot, ScrollDeltaUnit, State,
    focus::FocusRevealRequest,
    launch,
    layout::{MeasureScope, PlacementResult, PlacementScope, Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    remember, tessera, use_context,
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
const INERTIA_DECAY: f32 = 3.5;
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
    offset: (f32, f32),
    stretch: (f32, f32),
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
        let x = -(self.offset.0.clamp(0.0, max_x) + rubber_band(self.stretch.0, extents.viewport.0))
            .round() as i32;
        let y = -(self.offset.1.clamp(0.0, max_y) + rubber_band(self.stretch.1, extents.viewport.1))
            .round() as i32;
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
        let x = -(self.offset.0.clamp(0.0, max_x) + rubber_band(self.stretch.0, extents.viewport.0))
            .round() as i32;
        let y = -(self.offset.1.clamp(0.0, max_y) + rubber_band(self.stretch.1, extents.viewport.1))
            .round() as i32;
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
    activity: State<u64>,
    fling: State<(u64, ScrollVelocity)>,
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
            let (id, vel) = self.fling.get();
            if !vel.is_zero() {
                self.fling.set((id + 1, ScrollVelocity::default()));
            }
            self.activity.set(self.activity.get() + 1);
            false
        });
    }
}

#[derive(Clone)]
struct Scrollers {
    axes: ScrollAxes,
    offset: (f32, f32),
    extents: Rc<Cell<Extents>>,
    color: Color,
    separator_color: Color,
    edge: Option<(ScrollEdgeEffectStyle, Color)>,
}

impl PartialEq for Scrollers {
    fn eq(&self, other: &Self) -> bool {
        self.axes == other.axes
            && self.offset == other.offset
            && self.color == other.color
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
        if let Some((style, background)) = self.edge
            && style != ScrollEdgeEffectStyle::None
            && self.offset.1 > 0.0
        {
            let height = f64::from(Dp::from_pixels_f32(extents.viewport.1).0);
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
        if self.color.a <= 0.0 {
            return;
        }
        let (max_x, max_y) = extents.max_offset();
        let to_dp = |px: f32| f64::from(Dp::from_pixels_f32(px).0);
        let (width, height) = (to_dp(extents.viewport.0), to_dp(extents.viewport.1));
        let mut metadata = context.render_input.metadata_mut();
        let fragment = metadata.fragment_mut();
        if self.axes.vertical() && max_y > 0.0 && extents.content.1 > 0.0 {
            let length = (height * f64::from(extents.viewport.1 / extents.content.1)).max(18.0);
            let travel = (height - length - 4.0).max(0.0);
            let top = 2.0 + travel * f64::from(self.offset.1.clamp(0.0, max_y) / max_y);
            fragment.push_draw_command(thumb(
                self.color,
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
            let left = 2.0 + travel * f64::from(self.offset.0.clamp(0.0, max_x) / max_x);
            fragment.push_draw_command(thumb(
                self.color,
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
    let activity = remember(|| 0u64);
    let stretching = remember(|| 0u64);
    let fling = remember(|| (0u64, ScrollVelocity::default()));
    let extents = remember(|| Rc::new(Cell::new(Extents::default()))).get();
    let shown = remember(|| Eased::new(0.0, SCROLLER_FADE));

    let count = activity.get();
    launch(count, async move {
        if count == 0 {
            return;
        }
        shown.set_if_changed(Eased::new(1.0, SCROLLER_FADE));
        wait_delay(SCROLLER_HOLD).await;
        animate_to(shown, 0.0).await;
    });

    let pulls = stretching.get();
    launch(pulls, async move {
        if pulls == 0 {
            return;
        }
        wait_delay(STRETCH_HOLD).await;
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

    let (fling_id, fling_velocity) = fling.get();
    let fling_extents = extents.clone();
    launch(fling_id, async move {
        if fling_id == 0 || fling_velocity.is_zero() {
            return;
        }
        shown.set_if_changed(Eased::new(1.0, SCROLLER_FADE));
        let mut moved = false;
        let mut inertia = ExponentialInertia::new(0.0, 0.0, fling_velocity, INERTIA_DECAY);
        let mut last = None;
        run_frames(offset, |current_offset, now| {
            if dragging.is_alive() && dragging.get() {
                return false;
            }
            let Some(prev) = last.replace(now) else {
                return true;
            };
            let dt = now.saturating_duration_since(prev);
            if dt.is_zero() {
                return true;
            }
            let step = inertia.advance(dt);
            let (max_x, max_y) = fling_extents.get().max_offset();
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
        if moved && activity.is_alive() {
            activity.set(activity.get() + 1);
        }
    });

    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let dark = theme.appearance == Appearance::Dark;
    let alpha = if shows_indicators.unwrap_or(true) {
        shown.with(Eased::value)
    } else {
        0.0
    };
    let color = if dark { Color::WHITE } else { Color::BLACK }.with_alpha(0.5 * alpha);

    let wheel_extents = extents.clone();
    let drag_extents = extents.clone();
    let key_extents = extents.clone();
    let reveal_extents = extents.clone();

    let modifier = modifier
        .unwrap_or_default()
        .clip_to_bounds()
        .push_keyboard_input(ScrollKeyboard {
            axes,
            offset,
            stretch,
            activity,
            fling,
            extents: key_extents,
        })
        .pointer_input(axes, move |mut scope| {
            let wheel_extents = wheel_extents.clone();
            async move {
                detect_scroll_gestures(
                    &mut scope,
                    ScrollGestureConfig { consume: false },
                    |event, _change, scroll| {
                        if !event.is_pointer_inside() {
                            return;
                        }
                        let (id, vel) = fling.get();
                        if !vel.is_zero() {
                            fling.set((id + 1, ScrollVelocity::default()));
                        }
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
                            activity.set(activity.get() + 1);
                        }
                        let next_stretch = (next_stretch_x, next_stretch_y);
                        if next_stretch != (stretch_x, stretch_y) {
                            stretch.set(next_stretch);
                            stretching.set(stretching.get() + 1);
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
            async move {
                let drag_axis = match axes {
                    ScrollAxes::Vertical => Some(DragAxis::Vertical),
                    ScrollAxes::Horizontal => Some(DragAxis::Horizontal),
                    ScrollAxes::Both => None,
                };
                let tracker = RefCell::new(None::<ScrollVelocityTracker>);
                detect_drag_gestures(
                    &mut scope,
                    DragGestureConfig {
                        axis: drag_axis,
                        ..Default::default()
                    },
                    |down| {
                        *tracker.borrow_mut() = Some(ScrollVelocityTracker::new(
                            down.change.timestamp,
                            Duration::from_millis(100),
                            Duration::from_millis(50),
                        ));
                        dragging.set(true);
                        let (id, vel) = fling.get();
                        if !vel.is_zero() {
                            fling.set((id + 1, ScrollVelocity::default()));
                        }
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
                            activity.set(activity.get() + 1);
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
                            stretching.set(stretching.get() + 1);
                        } else if velocity.x.hypot(velocity.y) >= MIN_FLING_SPEED {
                            let (id, _) = fling.get();
                            fling.set((id + 1, velocity));
                        }
                    },
                    || {
                        *tracker.borrow_mut() = None;
                        if dragging.is_alive() && dragging.get() {
                            dragging.set(false);
                        }
                        if stretch.is_alive()
                            && stretch.get() != (0.0, 0.0)
                            && stretching.is_alive()
                        {
                            stretching.set(stretching.get() + 1);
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
            activity.set(activity.get() + 1);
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
        offset: offset.get(),
        extents: extents.clone(),
        color,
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
        offset: offset.get(),
        stretch: stretch.get(),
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
