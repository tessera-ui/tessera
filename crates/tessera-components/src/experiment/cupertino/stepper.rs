//! Steppers for bounded numeric settings.
//!
//! ## Usage
//!
//! Increase or decrease a quantity by a fixed increment.

use std::{ops::RangeInclusive, time::Duration};

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, CallbackWith, Color,
    ComputedData, Constraint, CursorEventContent, Dp, DrawModifierContent, DrawModifierContext,
    DrawModifierNode, FocusRequester, FocusState, KeyboardInput, KeyboardInputModifierNode,
    LayoutPolicy, LayoutResult, MeasurementError, Modifier, PointerEventPass, PointerId,
    PointerInput, PointerInputModifierNode, PressKeyEventType, Px, PxPosition, RenderSlot,
    SemanticsModifierNode, State,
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
    with_frame_time,
};

use crate::{
    animation::animate_to,
    modifier::ModifierExt as _,
    pipelines::perceptual_fill::{PerceptualFillCommand, PerceptualStroke},
};

use super::{
    motion::{Eased, FOCUS_RING, focus_ring, focus_ring_color_for, mix, ring_shape},
    theme::{Appearance, ContentColor, ControlSize, CupertinoIdiom, CupertinoTheme},
};

#[cfg(test)]
#[path = "stepper_tests.rs"]
mod tests;

#[derive(Clone, Copy, PartialEq)]
struct StepperMetrics {
    horizontal: bool,
    width: f64,
    height: f64,
    radius: f64,
    divider_h: f64,
    glyph_span: f64,
    stroke_w: f64,
}

fn stepper_metrics(idiom: CupertinoIdiom, control_size: ControlSize) -> StepperMetrics {
    if idiom.is_touch() {
        match control_size {
            ControlSize::Mini => StepperMetrics {
                horizontal: true,
                width: 74.0,
                height: 24.0,
                radius: 12.0,
                divider_h: 13.0,
                glyph_span: 10.0,
                stroke_w: 1.5,
            },
            ControlSize::Small => StepperMetrics {
                horizontal: true,
                width: 84.0,
                height: 28.0,
                radius: 14.0,
                divider_h: 15.0,
                glyph_span: 11.0,
                stroke_w: 1.65,
            },
            ControlSize::Regular => StepperMetrics {
                horizontal: true,
                width: 94.0,
                height: 32.0,
                radius: 16.0,
                divider_h: 18.0,
                glyph_span: 12.0,
                stroke_w: 1.75,
            },
            ControlSize::Large | ControlSize::ExtraLarge => StepperMetrics {
                horizontal: true,
                width: 106.0,
                height: 36.0,
                radius: 18.0,
                divider_h: 20.0,
                glyph_span: 13.5,
                stroke_w: 1.9,
            },
        }
    } else {
        match control_size {
            ControlSize::Mini => StepperMetrics {
                horizontal: false,
                width: 15.0,
                height: 18.0,
                radius: 4.5,
                divider_h: 0.0,
                glyph_span: 0.0,
                stroke_w: 1.35,
            },
            ControlSize::Small => StepperMetrics {
                horizontal: false,
                width: 17.0,
                height: 20.0,
                radius: 5.0,
                divider_h: 0.0,
                glyph_span: 0.0,
                stroke_w: 1.5,
            },
            ControlSize::Regular => StepperMetrics {
                horizontal: false,
                width: 20.0,
                height: 24.0,
                radius: 6.0,
                divider_h: 0.0,
                glyph_span: 0.0,
                stroke_w: 1.7,
            },
            ControlSize::Large | ControlSize::ExtraLarge => StepperMetrics {
                horizontal: false,
                width: 23.0,
                height: 28.0,
                radius: 7.0,
                divider_h: 0.0,
                glyph_span: 0.0,
                stroke_w: 1.85,
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Value {
    current: f64,
    min: f64,
    max: f64,
    increment: f64,
    wraps: bool,
    enabled: bool,
    callback: CallbackWith<f64>,
}

impl Value {
    fn next(self, up: bool) -> f64 {
        let next = self.current + if up { self.increment } else { -self.increment };
        if self.wraps && next > self.max {
            self.min
        } else if self.wraps && next < self.min {
            self.max
        } else {
            next.clamp(self.min, self.max)
        }
    }

    fn available(self, up: bool) -> bool {
        self.enabled && self.next(up) != self.current
    }

    fn step(self, up: bool) {
        if self.available(up) {
            self.callback.call(self.next(up));
        }
    }

    fn request_endpoint(self, to_max: bool) {
        let target = if to_max { self.max } else { self.min };
        if self.enabled && target != self.current {
            self.callback.call(target);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Held {
    pointer: PointerId,
    up: bool,
    inside: bool,
    start: Instant,
}

struct StepperPointer {
    value: State<Value>,
    held: State<Option<Held>>,
    horizontal: bool,
    focus: FocusRequester,
}

impl PointerInputModifierNode for StepperPointer {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        if input.pass != PointerEventPass::Main {
            return;
        }
        if !self.value.get().enabled {
            if self.held.get().is_some() {
                self.held.set(None);
            }
            return;
        }
        for change in input.pointer_changes.iter_mut() {
            let point = change
                .position()
                .map(|point| input.local_to_window.inverse_point(point));
            let width = input.computed_data.width.to_f32();
            let height = input.computed_data.height.to_f32();
            let half = point
                .filter(|point| {
                    point.x >= 0.0 && point.x < width && point.y >= 0.0 && point.y < height
                })
                .map(|point| {
                    if self.horizontal {
                        point.x >= width * 0.5
                    } else {
                        point.y < height * 0.5
                    }
                });
            if matches!(
                change.content,
                CursorEventContent::Pressed(PressKeyEventType::Left)
            ) && self.held.get().is_none()
                && !change.is_consumed()
            {
                let Some(up) = half else {
                    continue;
                };
                if !self.value.get().available(up) || !change.claim_tap_press() {
                    continue;
                }
                self.focus.request_focus();
                self.held.set(Some(Held {
                    pointer: change.pointer_id,
                    up,
                    inside: true,
                    start: change.timestamp,
                }));
                self.value.get().step(up);
                change.consume();
                continue;
            }
            let Some(mut held) = self
                .held
                .get()
                .filter(|held| held.pointer == change.pointer_id)
            else {
                continue;
            };
            if change.is_consumed() || matches!(change.content, CursorEventContent::Cancelled(_)) {
                self.held.set(None);
            } else if matches!(
                change.content,
                CursorEventContent::Released(PressKeyEventType::Left)
            ) {
                self.held.set(None);
                change.consume();
            } else if matches!(change.content, CursorEventContent::Moved(_)) {
                let inside = half == Some(held.up);
                if held.inside != inside {
                    held.inside = inside;
                    self.held.set(Some(held));
                }
                change.consume();
            }
        }
    }
}

enum StepperKeyAction {
    Step(bool),
    Endpoint(bool),
}

struct StepperKeyboard(State<Value>);

impl KeyboardInputModifierNode for StepperKeyboard {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        if !self.0.get().enabled
            || input.key_modifiers.control_key()
            || input.key_modifiers.alt_key()
            || input.key_modifiers.super_key()
        {
            return;
        }
        input.keyboard_events.retain(|event| {
            let key_action = match &event.logical_key {
                Key::Named(NamedKey::ArrowUp | NamedKey::ArrowRight) => {
                    StepperKeyAction::Step(true)
                }
                Key::Named(NamedKey::ArrowDown | NamedKey::ArrowLeft) => {
                    StepperKeyAction::Step(false)
                }
                Key::Named(NamedKey::Home) => StepperKeyAction::Endpoint(false),
                Key::Named(NamedKey::End) => StepperKeyAction::Endpoint(true),
                Key::Character(text) if text == "+" => StepperKeyAction::Step(true),
                Key::Character(text) if text == "-" || text == "\u{2212}" => {
                    StepperKeyAction::Step(false)
                }
                _ => return true,
            };
            if event.state == ElementState::Pressed {
                match key_action {
                    StepperKeyAction::Step(up) => self.0.get().step(up),
                    StepperKeyAction::Endpoint(to_max) => self.0.get().request_endpoint(to_max),
                }
            }
            false
        });
    }
}

struct StepperSemantics {
    value: State<Value>,
    label: Option<String>,
    description: Option<String>,
}

impl SemanticsModifierNode for StepperSemantics {
    fn apply(
        &self,
        node: &mut AccessibilityNode,
        handler: &mut Option<AccessibilityActionHandler>,
    ) {
        let value = self.value.get();
        node.role = Some(Role::SpinButton);
        node.label = self.label.clone();
        node.description = self.description.clone();
        node.numeric_value = Some(value.current);
        node.min_numeric_value = Some(value.min);
        node.max_numeric_value = Some(value.max);
        node.numeric_value_step = Some(value.increment);
        node.disabled = !value.enabled;
        node.focusable = value.enabled;
        node.hide_descendants = true;
        node.actions.clear();
        if value.available(true) {
            node.actions.push(Action::Increment);
        }
        if value.available(false) {
            node.actions.push(Action::Decrement);
        }
        let state = self.value;
        *handler = value.enabled.then(|| {
            Box::new(move |action| match action {
                Action::Increment => state.get().step(true),
                Action::Decrement => state.get().step(false),
                _ => {}
            }) as AccessibilityActionHandler
        });
    }
}

#[derive(Clone, PartialEq)]
struct HalfFill {
    fill: Color,
    ink: Color,
    seam: Color,
    stroke_w: Dp,
    up: bool,
}

impl DrawModifierNode for HalfFill {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let points = if self.up {
            [[0.27, 0.7166667], [0.51, 0.3083333], [0.7525, 0.7166667]]
        } else {
            [[0.27, 0.3125], [0.51, 0.725], [0.7525, 0.3125]]
        };
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: self.fill,
                radii: [Dp(0.0); 2],
                insets: [Dp(0.0); 4],
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: Some(PerceptualStroke {
                    raster_mask: false,
                    color: self.ink,
                    width: self.stroke_w,
                    points,
                }),
                gradient: None,
            });
        let y = if self.up { 1.0 } else { 0.0 };
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: Color::TRANSPARENT,
                radii: [Dp(0.0); 2],
                insets: [Dp(0.0); 4],
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: Some(PerceptualStroke {
                    raster_mask: false,
                    color: self.seam,
                    width: Dp(1.0),
                    points: [[0.175, y], [0.5, y], [0.825, y]],
                }),
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

#[derive(Clone, PartialEq)]
struct TouchCapsuleChrome {
    fill: Color,
    divider: Option<Color>,
    divider_h: Dp,
    radius: Dp,
}

impl DrawModifierNode for TouchCapsuleChrome {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        let size = metadata.computed_data();
        metadata
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: self.fill,
                radii: [self.radius; 2],
                insets: [Dp::ZERO; 4],
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: None,
                gradient: None,
            });
        if let (Some(divider_color), Some(size)) = (self.divider, size) {
            let width = Dp::from_pixels_f32(size.width.to_f32()).0;
            let height = Dp::from_pixels_f32(size.height.to_f32()).0;
            if width >= 2.0 && height >= self.divider_h.0 {
                let v_inset = ((height - self.divider_h.0) * 0.5).max(0.0);
                let left = (width * 0.5 - 0.5).max(0.0);
                let right = (width - left - 1.0).max(0.0);
                metadata
                    .fragment_mut()
                    .push_draw_command(PerceptualFillCommand {
                        outline_width: Dp::ZERO,
                        snap_to_pixels: false,
                        path: None,
                        color: divider_color,
                        radii: [Dp(0.5); 2],
                        insets: [Dp(v_inset), Dp(right), Dp(v_inset), Dp(left)],
                        clip_radius: None,
                        line: None,
                        edge_smoothness: 1.0,
                        stroke: None,
                        gradient: None,
                    });
            }
        }
        content.draw(context.render_input);
    }
}

#[derive(Clone, PartialEq)]
struct TouchHalfGlyph {
    fill: Color,
    ink: Color,
    glyph_span: Dp,
    stroke_w: Dp,
    plus: bool,
}

impl DrawModifierNode for TouchHalfGlyph {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        let Some(size) = metadata.computed_data() else {
            content.draw(context.render_input);
            return;
        };
        let half_arm_px = self.glyph_span.to_pixels_f32() * 0.5;
        let dx = (half_arm_px / size.width.to_f32().max(1.0)).min(0.42);
        let dy = (half_arm_px / size.height.to_f32().max(1.0)).min(0.42);
        let fragment = metadata.fragment_mut();
        fragment.push_draw_command(PerceptualFillCommand {
            outline_width: Dp::ZERO,
            snap_to_pixels: false,
            path: None,
            color: self.fill,
            radii: [Dp::ZERO; 2],
            insets: [Dp::ZERO; 4],
            clip_radius: None,
            line: None,
            edge_smoothness: 1.0,
            stroke: Some(PerceptualStroke {
                raster_mask: false,
                color: self.ink,
                width: self.stroke_w,
                points: [[0.5 - dx, 0.5], [0.5, 0.5], [0.5 + dx, 0.5]],
            }),
            gradient: None,
        });
        if self.plus {
            fragment.push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: Color::TRANSPARENT,
                radii: [Dp::ZERO; 2],
                insets: [Dp::ZERO; 4],
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: Some(PerceptualStroke {
                    raster_mask: false,
                    color: self.ink,
                    width: self.stroke_w,
                    points: [[0.5, 0.5 - dy], [0.5, 0.5], [0.5, 0.5 + dy]],
                }),
                gradient: None,
            });
        }
        content.draw(context.render_input);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct StepperLayout {
    horizontal: bool,
    width: Dp,
    height: Dp,
}

impl LayoutPolicy for StepperLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let width = parent.width.clamp(self.width.into());
        let height = parent.height.clamp(self.height.into());
        let mut result = LayoutResult::new(ComputedData { width, height });
        if self.horizontal {
            let half = Px(width.0 / 2);
            for (index, child) in scope.children().iter().enumerate() {
                let w = if index == 0 { half } else { width - half };
                child.measure(
                    scope,
                    &Constraint::new(AxisConstraint::exact(w), AxisConstraint::exact(height)),
                )?;
                result.place_child(
                    *child,
                    PxPosition::new(if index == 0 { Px::ZERO } else { half }, Px::ZERO),
                );
            }
        } else {
            let half = Px(height.0 / 2);
            for (index, child) in scope.children().iter().enumerate() {
                let h = if index == 0 { half } else { height - half };
                child.measure(
                    scope,
                    &Constraint::new(AxisConstraint::exact(width), AxisConstraint::exact(h)),
                )?;
                result.place_child(
                    *child,
                    PxPosition::new(Px::ZERO, if index == 0 { Px::ZERO } else { half }),
                );
            }
        }
        Ok(result)
    }
}

/// Places a stepper's optional leading label on the start edge and the stepper flush on the
/// trailing edge when given extra width.
#[derive(Clone, Copy, PartialEq)]
struct LabeledStepperRowLayout;

impl LayoutPolicy for LabeledStepperRowLayout {
    fn measure_eq(&self, _: &Self) -> bool {
        true
    }

    fn placement_eq(&self, _: &Self) -> bool {
        true
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let [leading, control] = children.as_slice() else {
            return Ok(LayoutResult::new(ComputedData::min_from_constraint(
                &parent,
            )));
        };
        let gap = Px::from(Dp(8.0));
        let control_size = control
            .measure(
                scope,
                &Constraint::new(parent.width.without_min(), parent.height.without_min()),
            )?
            .size();
        let leading_max = parent
            .width
            .resolve_max()
            .map(|max| (max - control_size.width - gap).max(Px::ZERO));
        let leading_size = leading
            .measure(
                scope,
                &Constraint::new(
                    AxisConstraint::new(Px::ZERO, leading_max),
                    parent.height.without_min(),
                ),
            )?
            .size();
        let width = parent
            .width
            .clamp(leading_size.width + gap + control_size.width);
        let height = parent
            .height
            .clamp(leading_size.height.max(control_size.height));
        let mut result = LayoutResult::new(ComputedData { width, height });
        result.place_child(
            *leading,
            PxPosition::new(Px::ZERO, Px((height - leading_size.height).0 / 2)),
        );
        result.place_child(
            *control,
            PxPosition::new(
                (width - control_size.width).max(Px::ZERO),
                Px((height - control_size.height).0 / 2),
            ),
        );
        Ok(result)
    }
}

#[tessera]
fn stepper_half(up: bool, enabled: bool, press_t: f32, stroke_w: Dp, dark: bool) {
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    let rest_alpha = if enabled { 0.075 } else { 0.04 };
    let fill_alpha = rest_alpha + (0.18 - rest_alpha) * press_t;
    layout(Stack).modifier(Modifier::new().push_draw(HalfFill {
        fill: tint.with_alpha(fill_alpha),
        ink: tint.with_alpha(if !enabled {
            0.22
        } else if dark {
            0.55
        } else {
            0.50
        }),
        seam: tint.with_alpha(if dark { 0.55 / 7.0 } else { 0.50 / 7.0 }),
        stroke_w,
        up,
    }));
}

#[tessera]
fn touch_stepper_half(
    plus: bool,
    enabled: bool,
    press_t: f32,
    glyph_span: Dp,
    stroke_w: Dp,
    theme: CupertinoTheme,
    idiom: CupertinoIdiom,
) {
    let dark = theme.appearance == Appearance::Dark;
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    let pressed_fill = tint.with_alpha(if dark { 0.16 } else { 0.10 });
    let fill = mix(Color::TRANSPARENT, pressed_fill, press_t);
    let ink = if enabled {
        theme.primary_label_color(idiom)
    } else {
        tint.with_alpha(0.22)
    };
    layout(Stack).modifier(Modifier::new().push_draw(TouchHalfGlyph {
        fill,
        ink,
        glyph_span,
        stroke_w,
        plus,
    }));
}

#[tessera]
fn stepper_label_slot(label: RenderSlot, color: Color) {
    layout(Stack)
        .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        }))
        .child(move || {
            provide_context(ContentColor(color), move || {
                label.render();
            });
        });
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn stepper_control_core(
    state: State<Value>,
    held: State<Option<Held>>,
    requester: FocusRequester,
    metrics: StepperMetrics,
    theme: CupertinoTheme,
    idiom: CupertinoIdiom,
    enabled: bool,
    active: bool,
    modifier: Modifier,
    accessibility_label: Option<String>,
    accessibility_description: Option<String>,
) {
    let current = state.get();
    let press = held.get();
    let dark = theme.appearance == Appearance::Dark;
    let shape = ring_shape(Dp(metrics.radius));
    let mut control_modifier = modifier
        .push_pointer_input(StepperPointer {
            value: state,
            held,
            horizontal: metrics.horizontal,
            focus: requester,
        })
        .push_keyboard_input(StepperKeyboard(state))
        .push_semantics(StepperSemantics {
            value: state,
            label: accessibility_label,
            description: accessibility_description,
        })
        .hover_cursor_icon(CursorIcon::Default);
    if enabled {
        control_modifier = control_modifier
            .focusable()
            .focus_requester(requester)
            .on_focus_changed(move |focus: FocusState| {
                if !focus.is_focused() && held.get().is_some() {
                    held.set(None);
                }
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
    if ring > 0.0 {
        control_modifier = control_modifier.border_with_shape(
            Dp(2.0),
            focus_ring_color_for(theme.appearance, ring),
            shape,
        );
    }
    let up_pressed = active && press.is_some_and(|press| press.up && press.inside);
    let down_pressed = active && press.is_some_and(|press| !press.up && press.inside);
    let up_fade = remember(|| {
        Eased::new(
            if up_pressed { 1.0 } else { 0.0 },
            Duration::from_millis(110),
        )
    });
    let down_fade = remember(|| {
        Eased::new(
            if down_pressed { 1.0 } else { 0.0 },
            Duration::from_millis(110),
        )
    });
    launch(
        up_pressed,
        animate_to(up_fade, if up_pressed { 1.0 } else { 0.0 }),
    );
    launch(
        down_pressed,
        animate_to(down_fade, if down_pressed { 1.0 } else { 0.0 }),
    );
    let up_t = up_fade.with(Eased::value);
    let down_t = down_fade.with(Eased::value);
    if metrics.horizontal {
        let divider_alpha = 1.0 - up_t.max(down_t);
        let divider = (divider_alpha > 0.0).then(|| {
            let base = theme.separator_color();
            base.with_alpha(base.a * divider_alpha)
        });
        control_modifier = control_modifier.push_draw(TouchCapsuleChrome {
            fill: theme.tertiary_system_fill(),
            divider,
            divider_h: Dp(metrics.divider_h),
            radius: Dp(metrics.radius),
        });
    }
    if up_t > 0.0 || down_t > 0.0 {
        control_modifier = control_modifier.clip_shape(shape);
    }
    layout(StepperLayout {
        horizontal: metrics.horizontal,
        width: Dp(metrics.width),
        height: Dp(metrics.height),
    })
    .modifier(control_modifier)
    .child(move || {
        if metrics.horizontal {
            touch_stepper_half(
                false,
                current.available(false),
                down_t,
                Dp(metrics.glyph_span),
                Dp(metrics.stroke_w),
                theme,
                idiom,
            );
            touch_stepper_half(
                true,
                current.available(true),
                up_t,
                Dp(metrics.glyph_span),
                Dp(metrics.stroke_w),
                theme,
                idiom,
            );
        } else {
            stepper_half(
                true,
                current.available(true),
                up_t,
                Dp(metrics.stroke_w),
                dark,
            );
            stepper_half(
                false,
                current.available(false),
                down_t,
                Dp(metrics.stroke_w),
                dark,
            );
        }
    });
}

/// Requests fixed numeric increments for quantities and bounded settings.
///
/// Desktop steppers render a `20 × 24 dp` vertical `[ ▲ / ▼ ]` button pair; touch steppers render
/// a `94 × 32 dp` horizontal full-capsule `[ − | + ]` pair. Directional keys, `+`, `-`, `Home`,
/// and `End` adjust the value from the keyboard.
///
/// # Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{stepper::stepper, text::text};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn retry_stepper() {
///     let retries = remember(|| 3.0);
///     stepper(retries.get())
///         .range(0.0..=10.0)
///         .wraps(false)
///         .label(move || {
///             text(format!("Retries: {}", retries.get() as i32));
///         })
///         .accessibility_label("Retries")
///         .on_value_change(move |next| retries.set(next));
/// }
/// ```
#[tessera]
pub fn stepper(
    value: f64,
    range: Option<RangeInclusive<f64>>,
    increment: Option<f64>,
    wraps: Option<bool>,
    autorepeat: Option<bool>,
    on_value_change: Option<CallbackWith<f64>>,
    label: Option<RenderSlot>,
    control_size: Option<ControlSize>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    focus_requester: Option<FocusRequester>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let range = range.unwrap_or(0.0..=59.0);
    let (min, max) = (*range.start(), *range.end());
    let increment = increment.unwrap_or(1.0);
    assert!(
        min.is_finite() && max.is_finite() && min < max,
        "stepper range must be finite and increasing"
    );
    assert!(
        increment.is_finite() && increment > 0.0 && value.is_finite(),
        "stepper value must be finite and increment must be positive and finite"
    );
    let enabled = enabled.unwrap_or(true);
    let active = window_active.unwrap_or(true);
    let repeat = autorepeat.unwrap_or(true);
    let callback = match on_value_change {
        Some(callback) => callback,
        None => CallbackWith::default_value(),
    };
    let next = Value {
        current: value.clamp(min, max),
        min,
        max,
        increment,
        wraps: wraps.unwrap_or(true),
        enabled,
        callback,
    };
    let state = remember(|| next);
    if state.get() != next {
        state.set(next);
    }
    let held = remember(|| None::<Held>);
    if !enabled && held.get().is_some() {
        held.set(None);
    }
    let requester = if let Some(requester) = focus_requester {
        requester
    } else {
        remember(FocusRequester::new).get()
    };
    let press = held.get();
    launch((press, repeat), async move {
        let Some(press) = press.filter(|press| press.inside && repeat) else {
            return;
        };
        let mut deadline = press.start + Duration::from_millis(500);
        loop {
            let running = with_frame_time(|now| {
                if held.get() != Some(press) || !state.get().enabled {
                    return false;
                }
                if now >= deadline {
                    state.get().step(press.up);
                    deadline = now + Duration::from_millis(100);
                }
                state.get().available(press.up)
            })
            .await;
            if !running {
                break;
            }
        }
    });
    let theme = match use_context::<CupertinoTheme>() {
        Some(inherited) => inherited.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(inherited) => inherited.get(),
        None => CupertinoIdiom::default(),
    };
    let metrics = stepper_metrics(idiom, control_size.unwrap_or_default());

    if let Some(label_slot) = label {
        let label_color = if enabled {
            theme.primary_label_color(idiom)
        } else {
            theme.tertiary_label_color()
        };
        layout(LabeledStepperRowLayout)
            .modifier(modifier.unwrap_or_default())
            .child(move || {
                stepper_label_slot(label_slot, label_color);
                stepper_control_core(
                    state,
                    held,
                    requester,
                    metrics,
                    theme,
                    idiom,
                    enabled,
                    active,
                    Modifier::new(),
                )
                .accessibility_label_optional(accessibility_label.clone())
                .accessibility_description_optional(accessibility_description.clone());
            });
    } else {
        stepper_control_core(
            state,
            held,
            requester,
            metrics,
            theme,
            idiom,
            enabled,
            active,
            modifier.unwrap_or_default(),
        )
        .accessibility_label_optional(accessibility_label)
        .accessibility_description_optional(accessibility_description);
    }
}
