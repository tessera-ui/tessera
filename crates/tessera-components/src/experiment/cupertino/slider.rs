//! Continuous and stepped horizontal sliders.
//!
//! ## Usage
//!
//! Adjust volume, brightness, or another bounded numeric setting.

use std::ops::RangeInclusive;

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, CallbackWith, Color,
    ComputedData, Constraint, CursorEventContent, Dp, DrawModifierContent, DrawModifierContext,
    DrawModifierNode, FocusRequester, KeyboardInput, KeyboardInputModifierNode, LayoutPolicy,
    LayoutResult, MeasurementError, Modifier, PointerEventPass, PointerId, PointerInput,
    PointerInputModifierNode, PressKeyEventType, Px, PxPosition, RenderSlot, SemanticsModifierNode,
    State,
    accesskit::{Action, Role},
    launch,
    layout::{MeasureScope, Stack, layout},
    modifier::{CursorModifierExt as _, FocusModifierExt as _, ModifierCapabilityExt as _},
    provide_context, remember, tessera,
    time::Instant,
    use_context,
    winit::{
        event::ElementState,
        keyboard::{Key, NamedKey},
        window::CursorIcon,
    },
};

use crate::{
    animation::{Animatable, FrameDelta, Motion, animate_to},
    modifier::ModifierExt as _,
    pipelines::{
        liquid_glass::{
            LiquidGlassElement,
            lens::{LiquidLensCommand, LiquidLensOptics},
        },
        perceptual_fill::PerceptualFillCommand,
        shape::command::ShapeCommand,
    },
    shape_def::ResolvedShape,
};

use super::{
    motion::{Eased, FOCUS_RING, LensLiftMotion, focus_ring, focus_ring_color_for, ring_shape},
    theme::{AccentColor, Appearance, ContentColor, ControlSize, CupertinoIdiom, CupertinoTheme},
};

#[cfg(test)]
#[path = "slider_tests.rs"]
mod tests;

#[derive(Clone, Copy, PartialEq)]
struct SliderMetrics {
    row_height: f64,
    thumb_w: f64,
    thumb_h: f64,
    lift_w: f64,
    lift_h: f64,
    track_h: f64,
    tick_room: f64,
}

fn slider_metrics(idiom: CupertinoIdiom, control_size: ControlSize) -> SliderMetrics {
    if idiom.is_touch() {
        match control_size {
            ControlSize::Mini => SliderMetrics {
                row_height: 20.0,
                thumb_w: 26.0,
                thumb_h: 16.0,
                lift_w: 14.0,
                lift_h: 8.0,
                track_h: 4.0,
                tick_room: 0.0,
            },
            ControlSize::Small => SliderMetrics {
                row_height: 24.0,
                thumb_w: 31.0,
                thumb_h: 20.0,
                lift_w: 17.0,
                lift_h: 10.0,
                track_h: 5.0,
                tick_room: 0.0,
            },
            ControlSize::Regular => SliderMetrics {
                row_height: 34.0,
                thumb_w: 37.0,
                thumb_h: 24.0,
                lift_w: 21.0,
                lift_h: 13.0,
                track_h: 6.0,
                tick_room: 0.0,
            },
            ControlSize::Large | ControlSize::ExtraLarge => SliderMetrics {
                row_height: 36.0,
                thumb_w: 42.0,
                thumb_h: 28.0,
                lift_w: 24.0,
                lift_h: 15.0,
                track_h: 6.0,
                tick_room: 0.0,
            },
        }
    } else {
        match control_size {
            ControlSize::Mini => SliderMetrics {
                row_height: 12.0,
                thumb_w: 14.0,
                thumb_h: 12.0,
                lift_w: 8.0,
                lift_h: 6.0,
                track_h: 4.0,
                tick_room: 5.0,
            },
            ControlSize::Small => SliderMetrics {
                row_height: 14.0,
                thumb_w: 17.0,
                thumb_h: 14.0,
                lift_w: 10.0,
                lift_h: 7.0,
                track_h: 5.0,
                tick_room: 5.0,
            },
            ControlSize::Regular => SliderMetrics {
                row_height: 16.0,
                thumb_w: 20.0,
                thumb_h: 16.0,
                lift_w: 12.0,
                lift_h: 9.0,
                track_h: 6.0,
                tick_room: 6.0,
            },
            ControlSize::Large | ControlSize::ExtraLarge => SliderMetrics {
                row_height: 20.0,
                thumb_w: 24.0,
                thumb_h: 20.0,
                lift_w: 14.0,
                lift_h: 11.0,
                track_h: 6.0,
                tick_room: 6.0,
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Value {
    current: f64,
    min: f64,
    max: f64,
    step: Option<f64>,
    enabled: bool,
    callback: CallbackWith<f64>,
    editing_callback: Option<CallbackWith<bool>>,
}

impl Value {
    fn fraction(self) -> f64 {
        (self.current - self.min) / (self.max - self.min)
    }

    /// Distance moved by one directional key press or accessibility increment.
    fn increment(self) -> f64 {
        self.step.unwrap_or((self.max - self.min) * 0.05)
    }

    /// Distance moved by PageUp or PageDown.
    fn page_increment(self) -> f64 {
        match self.step {
            Some(step) => step * 10.0,
            None => (self.max - self.min) * 0.20,
        }
    }

    fn request(self, value: f64) {
        let value = match self.step {
            Some(step) => self.min + ((value - self.min) / step).round() * step,
            None => value,
        }
        .clamp(self.min, self.max);
        if self.enabled && value != self.current {
            self.callback.call(value);
        }
    }

    fn adjust(self, direction: f64) {
        self.request(self.current + self.increment() * direction);
    }

    fn notify_editing(self, editing: bool) {
        if let Some(callback) = self.editing_callback {
            callback.call(editing);
        }
    }
}

#[derive(Clone, Copy)]
struct Drag {
    pointer: PointerId,
    offset: f32,
}

struct SliderInput {
    value: State<Value>,
    drag: State<Option<Drag>>,
    thumb_width: Dp,
    focus: FocusRequester,
}

impl PointerInputModifierNode for SliderInput {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        if input.pass != PointerEventPass::Main {
            return;
        }
        let value = self.value.get();
        if !value.enabled {
            return;
        }
        let width = input.computed_data.width.to_f32();
        let height = input.computed_data.height.to_f32();
        let thumb = self.thumb_width.to_pixels_f32().min(width);
        let travel = (width - thumb).max(0.0);
        for change in input.pointer_changes.iter_mut() {
            let position = change
                .position()
                .map(|point| input.local_to_window.inverse_point(point));
            let mut drag = self.drag.get();
            if let CursorEventContent::Pressed(PressKeyEventType::Left) = change.content {
                if drag.is_some() || change.is_consumed() {
                    continue;
                }
                let Some(point) = position else {
                    continue;
                };
                if point.x < 0.0 || point.x >= width || point.y < 0.0 || point.y >= height {
                    continue;
                }
                if !change.claim_tap_press() {
                    continue;
                }
                self.focus.request_focus();
                let left = travel * value.fraction() as f32;
                let offset = if point.x >= left && point.x <= left + thumb {
                    point.x - left - thumb * 0.5
                } else {
                    0.0
                };
                drag = Some(Drag {
                    pointer: change.pointer_id,
                    offset,
                });
                self.drag.set(drag);
                value.notify_editing(true);
            }
            let Some(held) = drag.filter(|held| held.pointer == change.pointer_id) else {
                continue;
            };
            if matches!(change.content, CursorEventContent::Cancelled(_)) || change.is_consumed() {
                self.drag.set(None);
                value.notify_editing(false);
                continue;
            }
            if matches!(change.content, CursorEventContent::Scroll(_)) {
                change.consume();
                continue;
            }
            if matches!(
                change.content,
                CursorEventContent::Pressed(PressKeyEventType::Left)
                    | CursorEventContent::Moved(_)
                    | CursorEventContent::Released(PressKeyEventType::Left)
            ) {
                if travel > 0.0
                    && let Some(point) = position
                {
                    let fraction =
                        ((point.x - held.offset - thumb * 0.5) / travel).clamp(0.0, 1.0) as f64;
                    value.request(value.min + fraction * (value.max - value.min));
                }
                change.consume();
            }
            if matches!(
                change.content,
                CursorEventContent::Released(PressKeyEventType::Left)
            ) {
                self.drag.set(None);
                value.notify_editing(false);
            }
        }
    }
}

struct SliderKeyboard(State<Value>);

impl KeyboardInputModifierNode for SliderKeyboard {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        let value = self.0.get();
        if !value.enabled
            || input.key_modifiers.control_key()
            || input.key_modifiers.alt_key()
            || input.key_modifiers.super_key()
        {
            return;
        }
        input.keyboard_events.retain(|event| {
            let value = self.0.get();
            let step = value.increment();
            let page = value.page_increment();
            let requested = match event.logical_key {
                Key::Named(NamedKey::ArrowRight | NamedKey::ArrowUp) => value.current + step,
                Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowDown) => value.current - step,
                Key::Named(NamedKey::PageUp) => value.current + page,
                Key::Named(NamedKey::PageDown) => value.current - page,
                Key::Named(NamedKey::Home) => value.min,
                Key::Named(NamedKey::End) => value.max,
                _ => return true,
            };
            if event.state == ElementState::Pressed {
                value.request(requested);
            }
            false
        });
    }
}

struct SliderSemantics {
    value: State<Value>,
    label: Option<String>,
    description: Option<String>,
}

impl SemanticsModifierNode for SliderSemantics {
    fn apply(
        &self,
        node: &mut AccessibilityNode,
        handler: &mut Option<AccessibilityActionHandler>,
    ) {
        let value = self.value.get();
        node.role = Some(Role::Slider);
        node.label = self.label.clone();
        node.description = self.description.clone();
        node.numeric_value = Some(value.current);
        node.min_numeric_value = Some(value.min);
        node.max_numeric_value = Some(value.max);
        node.numeric_value_step = Some(value.increment());
        node.numeric_value_jump = Some(value.page_increment());
        node.disabled = !value.enabled;
        node.focusable = value.enabled;
        node.hide_descendants = true;
        node.actions.clear();
        if value.enabled {
            node.actions
                .extend([Action::Increment, Action::Decrement, Action::SetValue]);
            let state = self.value;
            *handler = Some(Box::new(move |action| match action {
                Action::Increment => state.get().adjust(1.0),
                Action::Decrement => state.get().adjust(-1.0),
                Action::SetValue => {}
                _ => {}
            }));
        } else {
            *handler = None;
        }
    }
}

#[derive(Clone, PartialEq)]
struct Fill(Color, Dp, f32);

impl DrawModifierNode for Fill {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: self.0,
                radii: [self.1; 2],
                insets: [Dp(0.0); 4],
                clip_radius: None,
                line: None,
                edge_smoothness: self.2,
                stroke: None,
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

/// Angular frequency and damping ratio of non-drag slider value transitions.
const VALUE_SPRING: (f32, f32) = (22.0, 0.72);
/// Angular frequency and damping ratio tracking live thumb speed for jelly deformation.
const TRACK_SPEED_SPRING: (f32, f32) = (42.0, 0.85);
/// Angular frequency and damping ratio of thumb squash-and-stretch deformation.
const STRETCH_SPRING: (f32, f32) = (24.0, 0.50);

fn value_spring(value: f32) -> Animatable {
    Animatable::spring(value, VALUE_SPRING.0, VALUE_SPRING.1)
}

fn track_speed_spring(value: f32) -> Animatable {
    Animatable::spring(value, TRACK_SPEED_SPRING.0, TRACK_SPEED_SPRING.1)
}

fn stretch_spring(value: f32) -> Animatable {
    Animatable::spring(value, STRETCH_SPRING.0, STRETCH_SPRING.1)
}

fn slider_thumb_size_dp(
    metrics: SliderMetrics,
    lift: f32,
    lift_scale: f32,
    stretch: f32,
) -> (f64, f64) {
    let lift_alpha = f64::from(lift.clamp(0.0, 1.0));
    let lift_geom = f64::from(lift_scale.max(0.0));
    let stretch = f64::from(stretch);
    let width = (metrics.thumb_w
        + metrics.lift_w * lift_geom
        + metrics.thumb_w * 0.28 * stretch * lift_alpha)
        .max(metrics.thumb_w * 0.85);
    let height = (metrics.thumb_h + metrics.lift_h * lift_geom
        - metrics.thumb_h * 0.18 * stretch * lift_alpha)
        .max(metrics.thumb_h * 0.85);
    (width, height)
}

#[derive(Clone, Copy, PartialEq)]
struct SliderTarget {
    lifted: bool,
    fraction: f32,
    snap: bool,
}

/// Thumb lift (`0.0` resting capsule, `1.0` refractive lens), velocity-driven jelly deformation,
/// and animated track fraction.
#[derive(Clone, Copy, PartialEq)]
struct SliderMotion {
    lift: LensLiftMotion,
    fraction: Animatable,
    tracked_fraction: Animatable,
    stretch: Animatable,
    delta: FrameDelta,
}

impl SliderMotion {
    fn new(fraction: f32) -> Self {
        Self {
            lift: LensLiftMotion::new(false),
            fraction: value_spring(fraction),
            tracked_fraction: track_speed_spring(fraction),
            stretch: stretch_spring(0.0),
            delta: FrameDelta::default(),
        }
    }

    fn lift(&self) -> f32 {
        self.lift.value()
    }

    fn lift_scale(&self) -> f32 {
        self.lift.scale_value()
    }

    fn stretch(&self) -> f32 {
        self.stretch.value()
    }

    fn fraction(&self) -> f32 {
        self.fraction.value().clamp(0.0, 1.0)
    }

    fn stretch_drive(&self, prev_speed: f32, dt: f32) -> f32 {
        if self.tracked_fraction.is_idle() {
            return 0.0;
        }
        let speed = self.tracked_fraction.velocity().abs();
        let speed_term = (speed / 2.2).tanh();
        let speed_rate = if dt > 1.0e-5 {
            (speed - prev_speed) / dt
        } else {
            0.0
        };
        let brake_term = ((-speed_rate).max(0.0) / 28.0).min(0.55);
        (speed_term - brake_term).clamp(-0.45, 1.0)
    }
}

impl Motion for SliderMotion {
    type Target = SliderTarget;

    fn is_settled_at(&self, target: &SliderTarget) -> bool {
        self.lift.is_idle_at(target.lifted)
            && self.fraction.target() == target.fraction
            && self.fraction.is_idle()
            && self.tracked_fraction.target() == target.fraction
            && self.tracked_fraction.is_idle()
            && self.stretch.target() == 0.0
            && self.stretch.is_idle()
    }

    fn retarget(&mut self, target: SliderTarget, now: Instant) {
        self.advance(now);
        self.lift.set_held(target.lifted, now);
        if target.snap {
            self.fraction = value_spring(target.fraction);
        } else {
            self.fraction.set_target(target.fraction);
        }
        self.tracked_fraction.set_target(target.fraction);
    }

    fn advance(&mut self, now: Instant) -> bool {
        let dt = self.delta.step(now);
        let prev_speed = self.tracked_fraction.velocity().abs();
        self.fraction.tick(dt);
        self.tracked_fraction.tick(dt);
        self.stretch.set_target(self.stretch_drive(prev_speed, dt));
        self.stretch.tick(dt);
        let lifting = self.lift.tick(dt, now);
        lifting
            || !self.fraction.is_idle()
            || !self.tracked_fraction.is_idle()
            || !self.stretch.is_idle()
    }
}

#[derive(Clone, PartialEq)]
struct ThumbLens {
    width: f32,
    height: f32,
    opacity: f32,
    dark: bool,
}

impl DrawModifierNode for ThumbLens {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(LiquidLensCommand {
                element: LiquidGlassElement {
                    x: 0.0,
                    y: 0.0,
                    width: self.width,
                    height: self.height,
                    radius: self.height * 0.5,
                    tint: [0.0; 4],
                },
                pixels_per_point: Dp(1.0).to_pixels_f32(),
                opacity: self.opacity,
                optics: LiquidLensOptics::control_thumb(self.dark, self.opacity),
            });
        content.draw(context.render_input);
    }
}

#[derive(Clone, PartialEq)]
struct Shadow(Dp, f32);

impl DrawModifierNode for Shadow {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        if self.1 > 0.0 {
            context
                .render_input
                .metadata_mut()
                .fragment_mut()
                .push_draw_command(ShapeCommand::Shadow {
                    color: Color::BLACK.with_alpha(0.28 * self.1),
                    shape: ResolvedShape::Rounded {
                        corner_radii: [self.0.to_pixels_f32(); 4],
                        corner_g2: [2.0; 4],
                    },
                    smoothness: Dp(23.25).to_pixels_f32(),
                });
        }
        content.draw(context.render_input);
    }
}

/// Places the track and thumb in the row box, leaving optional room below on desktop for tick dots.
#[derive(Clone, Copy, PartialEq)]
struct SliderLayout {
    fraction: f64,
    lift: f32,
    lift_scale: f32,
    stretch: f32,
    metrics: SliderMetrics,
    has_ticks: bool,
}

impl LayoutPolicy for SliderLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let width = parent.width.clamp(Dp(160.0).into());
        let natural_full_h = self.metrics.row_height
            + if self.has_ticks {
                self.metrics.tick_room
            } else {
                0.0
            };
        let full_height = parent.height.clamp(Dp(natural_full_h).into());
        let row_height = if self.has_ticks {
            full_height.min(Px::from(Dp(self.metrics.row_height)))
        } else {
            full_height
        };
        let thumb = Px::from(Dp(self.metrics.thumb_w)).min(width);
        let (lifted_w_dp, lifted_h_dp) =
            slider_thumb_size_dp(self.metrics, self.lift, self.lift_scale, self.stretch);
        let lifted_w = Px::from(Dp(lifted_w_dp));
        let lifted_h = Px::from(Dp(lifted_h_dp));
        let track = Px::from(Dp(self.metrics.track_h)).min(row_height);
        let x = (width - thumb).to_f32() * self.fraction as f32;
        let center_x = x + thumb.to_f32() * 0.5;
        let mut result = LayoutResult::new(ComputedData {
            width,
            height: full_height,
        });
        for (index, child) in scope.children().iter().enumerate() {
            let (w, h, left, top) = match index {
                0 => (width, track, 0.0, (row_height - track).to_f32() * 0.5),
                1 => (
                    Px(center_x.round() as i32),
                    track,
                    0.0,
                    (row_height - track).to_f32() * 0.5,
                ),
                _ => (
                    lifted_w,
                    lifted_h,
                    center_x - lifted_w.to_f32() * 0.5,
                    (row_height - lifted_h).to_f32() * 0.5
                        + if index == 2 {
                            Dp(2.0).to_pixels_f32()
                        } else {
                            0.0
                        },
                ),
            };
            child.measure(
                scope,
                &Constraint::new(AxisConstraint::exact(w), AxisConstraint::exact(h)),
            )?;
            result.place_child(*child, PxPosition::from_f32_xy(left, top));
        }
        Ok(result)
    }
}

/// Lays out optional minimum/maximum accessory labels on either side of the slider track.
#[derive(Clone, Copy, PartialEq)]
struct LabeledSliderRowLayout {
    gap: Dp,
    has_min: bool,
    has_max: bool,
}

impl LayoutPolicy for LabeledSliderRowLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let gap = Px::from(self.gap);
        let loose = Constraint::new(parent.width.without_min(), parent.height.without_min());
        let mut idx = 0;
        let min_child = if self.has_min {
            let child = children[idx];
            idx += 1;
            Some((child, child.measure(scope, &loose)?.size()))
        } else {
            None
        };
        let track_child = children[idx];
        idx += 1;
        let max_child = if self.has_max {
            let child = children[idx];
            Some((child, child.measure(scope, &loose)?.size()))
        } else {
            None
        };

        let accessories_w = min_child.map_or(Px::ZERO, |(_, s)| s.width + gap)
            + max_child.map_or(Px::ZERO, |(_, s)| s.width + gap);
        let natural_track_w = Px::from(Dp(160.0));
        let total_natural_w = accessories_w + natural_track_w;
        let target_total_w = parent.width.clamp(total_natural_w);
        let track_w_constraint = if parent.width.min > Px::ZERO
            || parent
                .width
                .resolve_max()
                .is_some_and(|max| max < total_natural_w)
        {
            AxisConstraint::exact((target_total_w - accessories_w).max(Px::ZERO))
        } else {
            AxisConstraint::new(
                Px::ZERO,
                parent
                    .width
                    .resolve_max()
                    .map(|max| (max - accessories_w).max(Px::ZERO)),
            )
        };
        let track_size = track_child
            .measure(
                scope,
                &Constraint::new(track_w_constraint, parent.height.without_min()),
            )?
            .size();
        let width = parent.width.clamp(accessories_w + track_size.width);
        let natural_h = track_size
            .height
            .max(min_child.map_or(Px::ZERO, |(_, s)| s.height))
            .max(max_child.map_or(Px::ZERO, |(_, s)| s.height));
        let height = parent.height.clamp(natural_h);
        let mut result = LayoutResult::new(ComputedData { width, height });
        let mut x = Px::ZERO;
        if let Some((child, size)) = min_child {
            result.place_child(child, PxPosition::new(x, Px((height - size.height).0 / 2)));
            x += size.width + gap;
        }
        result.place_child(
            track_child,
            PxPosition::new(x, Px((height - track_size.height).0 / 2)),
        );
        if let Some((child, size)) = max_child {
            result.place_child(
                child,
                PxPosition::new(
                    (width - size.width).max(x + track_size.width),
                    Px((height - size.height).0 / 2),
                ),
            );
        }
        Ok(result)
    }
}

/// Circular tick dots below the track (`2.0 dp` on desktop, `3.0 dp` on touch), aligned with thumb centres.
#[derive(Clone, PartialEq)]
struct Ticks {
    count: usize,
    thumb_w: f64,
    color: Color,
    top_dp: Option<f64>,
    diameter_dp: f64,
}

impl DrawModifierNode for Ticks {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        if let Some(size) = metadata.computed_data()
            && self.count > 1
        {
            let width = Dp::from_pixels_f32(size.width.to_f32()).0;
            let height = Dp::from_pixels_f32(size.height.to_f32()).0;
            let travel = (width - self.thumb_w).max(0.0);
            let d = self.diameter_dp;
            let r = d * 0.5;
            if width >= d && height >= d {
                let top = self
                    .top_dp
                    .unwrap_or(height - d - 1.0)
                    .clamp(0.0, (height - d).max(0.0));
                let bottom = (height - top - d).max(0.0);
                let fragment = metadata.fragment_mut();
                for index in 0..self.count {
                    let x = self.thumb_w * 0.5 + travel * index as f64 / (self.count - 1) as f64;
                    let left = (x - r).max(0.0);
                    let right = (width - left - d).max(0.0);
                    fragment.push_draw_command(PerceptualFillCommand {
                        outline_width: Dp::ZERO,
                        snap_to_pixels: false,
                        path: None,
                        color: self.color,
                        radii: [Dp(r); 2],
                        // Insets are top, right, bottom, left -> d x d dp circular dot.
                        insets: [Dp(top), Dp(right), Dp(bottom), Dp(left)],
                        clip_radius: None,
                        line: None,
                        edge_smoothness: 0.75,
                        stroke: None,
                        gradient: None,
                    });
                }
            }
        }
        content.draw(context.render_input);
    }
}

#[tessera]
fn slider_fill(color: Color, radius: Dp) {
    layout(Stack).modifier(Modifier::new().push_draw(Fill(color, radius, 1.0)));
}

#[tessera]
fn slider_shadow(radius: Dp, lift: f32) {
    // Full soft drop shadow at rest (`lift == 0.0`), fading out as the thumb lifts into the lens.
    let opacity = (1.0 - lift).clamp(0.0, 1.0);
    layout(Stack).modifier(Modifier::new().push_draw(Shadow(radius, opacity)));
}

#[tessera]
fn slider_thumb(
    width: f32,
    height: f32,
    lift: f32,
    appearance: Appearance,
    ring: f32,
    reduce_transparency: bool,
) {
    let lift = if reduce_transparency { 0.0 } else { lift };
    let radius = Dp(f64::from(height * 0.5));
    let mut modifier = Modifier::new();
    if lift > 0.0 {
        modifier = modifier.push_draw(ThumbLens {
            width,
            height,
            opacity: lift,
            dark: appearance == Appearance::Dark,
        });
    }
    if lift < 1.0 {
        modifier = modifier.push_draw(Fill(Color::WHITE.with_alpha(1.0 - lift), radius, 1.3));
    }
    if ring > 0.0 {
        modifier = modifier.border_with_shape(
            Dp(2.0),
            focus_ring_color_for(appearance, ring),
            ring_shape(radius),
        );
    }
    layout(Stack).modifier(modifier);
}

#[tessera]
fn slider_value_accessory(slot: RenderSlot, color: Color) {
    layout(Stack)
        .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        }))
        .child(move || {
            provide_context(ContentColor(color), move || {
                slot.render();
            });
        });
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn slider_track_core(
    state: State<Value>,
    drag: State<Option<Drag>>,
    requester: FocusRequester,
    metrics: SliderMetrics,
    appearance: Appearance,
    enabled: bool,
    active: bool,
    reduce_transparency: bool,
    inactive_track: Color,
    active_track: Color,
    tick_dots: Option<(usize, Color)>,
    modifier: Modifier,
    accessibility_label: Option<String>,
    accessibility_description: Option<String>,
) {
    let current = state.get();
    let mut track_modifier = modifier
        .push_pointer_input(SliderInput {
            value: state,
            drag,
            thumb_width: Dp(metrics.thumb_w),
            focus: requester,
        })
        .push_keyboard_input(SliderKeyboard(state))
        .push_semantics(SliderSemantics {
            value: state,
            label: accessibility_label,
            description: accessibility_description,
        })
        .hover_cursor_icon(CursorIcon::Default);
    if enabled {
        track_modifier = track_modifier.focusable().focus_requester(requester);
    }
    if let Some((count, color)) = tick_dots {
        let (top_dp, diameter_dp) = if metrics.tick_room > 0.0 {
            (None, 2.0)
        } else {
            (
                Some((metrics.row_height + metrics.track_h) * 0.5 + 4.5),
                3.0,
            )
        };
        track_modifier = track_modifier.push_draw(Ticks {
            count,
            thumb_w: metrics.thumb_w,
            color,
            top_dp,
            diameter_dp,
        });
    }
    let focused = enabled && active && requester.is_focus_visible();
    let ring = remember(|| Eased::new(0.0, FOCUS_RING));
    launch(focused, focus_ring(ring, focused));
    let ring = if focused {
        ring.with(Eased::value)
    } else {
        0.0
    };
    let pressed = enabled && active && drag.get().is_some();
    let target_fraction = current.fraction() as f32;
    let motion = remember(|| SliderMotion::new(target_fraction));
    launch(
        (pressed, target_fraction.to_bits()),
        animate_to(
            motion,
            SliderTarget {
                lifted: pressed,
                fraction: target_fraction,
                snap: pressed,
            },
        ),
    );
    let (animated_fraction, lift, lift_scale, stretch) = motion.with(|motion| {
        (
            motion.fraction(),
            motion.lift(),
            motion.lift_scale(),
            motion.stretch(),
        )
    });
    let track_radius = Dp(metrics.track_h * 0.5);
    let thumb_radius = Dp(metrics.thumb_h * 0.5);
    let thumb_lift = if reduce_transparency { 0.0 } else { lift };
    let thumb_lift_scale = if reduce_transparency { 0.0 } else { lift_scale };
    let thumb_stretch = if reduce_transparency { 0.0 } else { stretch };
    let (lifted_w, lifted_h) =
        slider_thumb_size_dp(metrics, thumb_lift, thumb_lift_scale, thumb_stretch);
    layout(SliderLayout {
        fraction: f64::from(animated_fraction),
        lift: thumb_lift,
        lift_scale: thumb_lift_scale,
        stretch: thumb_stretch,
        metrics,
        has_ticks: tick_dots.is_some(),
    })
    .modifier(track_modifier)
    .child(move || {
        slider_fill(inactive_track, track_radius);
        slider_fill(active_track, track_radius);
        slider_shadow(thumb_radius, thumb_lift);
        slider_thumb(
            lifted_w as f32,
            lifted_h as f32,
            lift,
            appearance,
            ring,
            reduce_transparency,
        );
    });
}

/// Requests continuous or stepped numeric changes across a finite range.
///
/// Desktop sliders use a `20 × 16 dp` capsule thumb and show `2 × 2 dp` circular tick dots below
/// stepped tracks; touch sliders use a `37 × 24 dp` stadium thumb inside a `28 dp` row and place
/// `3 × 3 dp` tick dots beneath the track inside the row bounds when `step` or `tick_marks` is
/// set. Optional `minimum_value_label` and `maximum_value_label` slots place leading and trailing
/// indicators beside the track.
///
/// # Parameters
///
/// - `tick_marks` — optional explicit tick dot count (`2..=64`) drawn along the track without
///   forcing stepped snapping; defaults to deriving ticks from `step`.
///
/// # Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{slider::slider, text::text};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn brightness_control() {
///     let brightness = remember(|| 0.5);
///     slider(brightness.get())
///         .minimum_value_label(|| {
///             text("Min");
///         })
///         .maximum_value_label(|| {
///             text("Max");
///         })
///         .accessibility_label("Brightness")
///         .on_value_change(move |next| brightness.set(next));
/// }
/// ```
#[tessera]
pub fn slider(
    value: f64,
    range: Option<RangeInclusive<f64>>,
    step: Option<f64>,
    tick_marks: Option<usize>,
    on_value_change: Option<CallbackWith<f64>>,
    on_editing_changed: Option<CallbackWith<bool>>,
    minimum_value_label: Option<RenderSlot>,
    maximum_value_label: Option<RenderSlot>,
    control_size: Option<ControlSize>,
    tint: Option<Color>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    focus_requester: Option<FocusRequester>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let range = range.unwrap_or(0.0..=1.0);
    let (min, max) = (*range.start(), *range.end());
    assert!(
        min.is_finite() && max.is_finite() && min < max && (max - min).is_finite(),
        "slider range must be finite and increasing"
    );
    assert!(value.is_finite(), "slider value must be finite");
    let enabled = enabled.unwrap_or(true);
    let active = window_active.unwrap_or(true);
    let callback = match on_value_change {
        Some(callback) => callback,
        None => CallbackWith::default_value(),
    };
    let next = Value {
        current: value.clamp(min, max),
        min,
        max,
        step: step.filter(|step| step.is_finite() && *step > 0.0),
        enabled,
        callback,
        editing_callback: on_editing_changed,
    };
    let state = remember(|| next);
    if state.get() != next {
        state.set(next);
    }
    let drag = remember(|| None::<Drag>);
    if !enabled && drag.get().is_some() {
        drag.set(None);
        next.notify_editing(false);
    }
    let requester = if let Some(requester) = focus_requester {
        requester
    } else {
        remember(FocusRequester::new).get()
    };
    let theme = match use_context::<CupertinoTheme>() {
        Some(inherited) => inherited.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(inherited) => inherited.get(),
        None => CupertinoIdiom::default(),
    };
    let accent = match tint {
        Some(color) => color,
        None => match use_context::<AccentColor>() {
            Some(inherited) => inherited.get().0,
            None => theme.tint_color(),
        },
    };
    let reduce_transparency = super::glass::resolve_glass_treatment(
        use_context::<super::theme::LiquidGlassPreference>().map(|pref| pref.get()),
    )
    .reduce_transparency;
    let metrics = slider_metrics(idiom, control_size.unwrap_or_default());
    let dark = theme.appearance == Appearance::Dark;
    let neutral_tint = if dark { Color::WHITE } else { Color::BLACK };
    let inactive_track = neutral_tint.with_alpha(if dark { 0.16 } else { 0.10 });
    let active_track = if active && enabled {
        accent
    } else {
        neutral_tint.with_alpha(if enabled { 0.14 } else { 0.07 })
    };
    let tick_alpha = match (idiom, enabled) {
        (CupertinoIdiom::Touch, true) => 0.36,
        (CupertinoIdiom::Touch, false) => 0.18,
        (_, true) => 0.25,
        (_, false) => 0.12,
    };
    let tick_dots = tick_marks
        .or_else(|| {
            next.step
                .map(|step| ((max - min) / step).round() as usize + 1)
        })
        .filter(|count| (2..=64).contains(count))
        .map(|count| (count, neutral_tint.with_alpha(tick_alpha)));

    if minimum_value_label.is_none() && maximum_value_label.is_none() {
        slider_track_core(
            state,
            drag,
            requester,
            metrics,
            theme.appearance,
            enabled,
            active,
            reduce_transparency,
            inactive_track,
            active_track,
            modifier.unwrap_or_default(),
        )
        .tick_dots_optional(tick_dots)
        .accessibility_label_optional(accessibility_label)
        .accessibility_description_optional(accessibility_description);
    } else {
        let accessory_color = if !enabled {
            theme.tertiary_label_color()
        } else if idiom.is_touch() {
            theme.label_color()
        } else {
            theme.secondary_label_color()
        };
        let gap = if idiom.is_touch() { Dp(12.0) } else { Dp(8.0) };
        layout(LabeledSliderRowLayout {
            gap,
            has_min: minimum_value_label.is_some(),
            has_max: maximum_value_label.is_some(),
        })
        .modifier(modifier.unwrap_or_default())
        .child(move || {
            if let Some(min_slot) = minimum_value_label {
                slider_value_accessory(min_slot, accessory_color);
            }
            slider_track_core(
                state,
                drag,
                requester,
                metrics,
                theme.appearance,
                enabled,
                active,
                reduce_transparency,
                inactive_track,
                active_track,
                Modifier::new(),
            )
            .tick_dots_optional(tick_dots)
            .accessibility_label_optional(accessibility_label.clone())
            .accessibility_description_optional(accessibility_description.clone());
            if let Some(max_slot) = maximum_value_label {
                slider_value_accessory(max_slot, accessory_color);
            }
        });
    }
}
