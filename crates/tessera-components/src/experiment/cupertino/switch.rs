use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, Callback, CallbackWith, Color,
    CursorEventContent, Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode,
    FocusRequester, GestureState, Modifier, PointerEventPass, PointerId, PointerInput,
    PointerInputModifierNode, PressKeyEventType, SemanticsModifierNode, State,
    accesskit::{Action as AxAction, Role, Toggled},
    launch,
    layout::{Stack, layout},
    modifier::{CursorModifierExt as _, FocusModifierExt as _, ModifierCapabilityExt as _},
    remember, tessera,
    time::Instant,
    use_context,
    winit::window::CursorIcon,
};

use crate::{
    alignment::Alignment,
    animation::{Animatable, FrameDelta, Motion, animate_to},
    boxed::boxed,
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
    choice::ChoiceKeyboard,
    motion::{
        Eased, FOCUS_RING, LensLiftMotion, focus_ring, focus_ring_color_for, mix, ring_shape,
    },
    theme::{AccentColor, Appearance, ControlSize, CupertinoIdiom, CupertinoTheme},
};

#[cfg(test)]
#[path = "switch_tests.rs"]
mod tests;

/// Horizontal movement in density-independent pixels before a press begins scrubbing the thumb.
const SCRUB_SLOP_DP: f32 = 4.0;

#[derive(Clone, Copy, PartialEq)]
struct SwitchMetrics {
    track_w: f32,
    track_h: f32,
    thumb_w: f32,
    thumb_h: f32,
    lift_w: f32,
    lift_h: f32,
}

impl SwitchMetrics {
    fn rest_off(self) -> f32 {
        2.0
    }

    fn rest_on(self) -> f32 {
        self.track_w - 2.0 - self.thumb_w
    }

    fn rest_x(self, on: bool) -> f32 {
        if on { self.rest_on() } else { self.rest_off() }
    }

    fn travel(self) -> f32 {
        (self.rest_on() - self.rest_off()).max(1.0)
    }
}

fn switch_metrics(idiom: CupertinoIdiom, control_size: ControlSize) -> SwitchMetrics {
    match control_size {
        ControlSize::Mini => SwitchMetrics {
            track_w: 38.0,
            track_h: 16.0,
            thumb_w: 22.0,
            thumb_h: 12.0,
            lift_w: 12.0,
            lift_h: 7.0,
        },
        ControlSize::Small => SwitchMetrics {
            track_w: 46.0,
            track_h: 20.0,
            thumb_w: 27.0,
            thumb_h: 16.0,
            lift_w: 15.0,
            lift_h: 9.0,
        },
        ControlSize::Regular if !idiom.is_touch() => SwitchMetrics {
            track_w: 54.0,
            track_h: 24.0,
            thumb_w: 32.0,
            thumb_h: 20.0,
            lift_w: 18.0,
            lift_h: 11.0,
        },
        ControlSize::Regular | ControlSize::Large | ControlSize::ExtraLarge => SwitchMetrics {
            track_w: 63.0,
            track_h: 28.0,
            thumb_w: 37.0,
            thumb_h: 24.0,
            lift_w: 21.0,
            lift_h: 13.0,
        },
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Action {
    value: bool,
    mixed: bool,
    enabled: bool,
    callback: CallbackWith<bool>,
}

#[derive(Clone, Copy, PartialEq)]
struct SwitchDrag {
    pointer: PointerId,
    start_x_dp: f32,
    start_y_dp: f32,
    initial_x_dp: f32,
    scrubbing: bool,
    scrub_x_dp: Option<f32>,
}

struct SwitchPointer {
    action: State<Action>,
    drag: State<Option<SwitchDrag>>,
    motion: State<ThumbMotion>,
    metrics: SwitchMetrics,
    focus: FocusRequester,
    activate: Callback,
}

impl PointerInputModifierNode for SwitchPointer {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        if input.pass != PointerEventPass::Main {
            return;
        }
        let current_action = self.action.get();
        if !current_action.enabled {
            if self.drag.get().is_some() {
                self.drag.set(None);
            }
            return;
        }
        let width_px = input.computed_data.width.to_f32();
        let height_px = input.computed_data.height.to_f32();
        let px_per_dp = Dp(1.0).to_pixels_f32().max(f32::EPSILON);
        for change in input.pointer_changes.iter_mut() {
            let local_px = change
                .position()
                .map(|point| input.local_to_window.inverse_point(point));
            let within_bounds = local_px.is_some_and(|point| {
                point.x >= 0.0 && point.x < width_px && point.y >= 0.0 && point.y < height_px
            });
            let local_dp = local_px.map(|point| (point.x / px_per_dp, point.y / px_per_dp));

            if let CursorEventContent::Pressed(PressKeyEventType::Left) = change.content {
                if self.drag.get().is_none()
                    && !change.is_consumed()
                    && within_bounds
                    && let Some((x_dp, y_dp)) = local_dp
                    && change.claim_tap_press()
                {
                    self.drag.set(Some(SwitchDrag {
                        pointer: change.pointer_id,
                        start_x_dp: x_dp,
                        start_y_dp: y_dp,
                        initial_x_dp: self.metrics.rest_x(current_action.value),
                        scrubbing: false,
                        scrub_x_dp: None,
                    }));
                }
                continue;
            }

            let Some(mut held) = self
                .drag
                .get()
                .filter(|held| held.pointer == change.pointer_id)
            else {
                continue;
            };

            if change.is_consumed() || matches!(change.content, CursorEventContent::Cancelled(_)) {
                self.drag.set(None);
                continue;
            }

            match change.content {
                CursorEventContent::Moved(_) => {
                    if let Some((x_dp, y_dp)) = local_dp {
                        let dx_dp = x_dp - held.start_x_dp;
                        let dy_dp = y_dp - held.start_y_dp;
                        let in_vertical_band = y_dp >= -self.metrics.track_h * 0.5
                            && y_dp <= self.metrics.track_h * 1.5;
                        if !held.scrubbing
                            && in_vertical_band
                            && dx_dp.abs() >= SCRUB_SLOP_DP
                            && dx_dp.abs() > dy_dp.abs()
                        {
                            held.scrubbing = true;
                        }
                        if held.scrubbing {
                            let in_scrub_band = y_dp >= -self.metrics.track_h * 1.5
                                && y_dp <= self.metrics.track_h * 2.5;
                            held.scrub_x_dp = in_scrub_band.then(|| {
                                (held.initial_x_dp + dx_dp)
                                    .clamp(self.metrics.rest_off(), self.metrics.rest_on())
                            });
                            if let Some(scrub_x) = held.scrub_x_dp {
                                self.motion.with_mut(|motion| {
                                    motion.x = travel_spring(scrub_x);
                                    motion.tracked_x.set_target(scrub_x);
                                });
                            }
                            change.consume();
                        }
                        if self.drag.get() != Some(held) {
                            self.drag.set(Some(held));
                        }
                    }
                }
                CursorEventContent::Scroll(ref scroll) => {
                    if held.scrubbing || scroll.delta_x.abs() >= scroll.delta_y.abs() {
                        change.consume();
                    } else {
                        self.drag.set(None);
                    }
                }
                CursorEventContent::Released(PressKeyEventType::Left) => {
                    self.drag.set(None);
                    if let Some(scrub_x) = held.scrub_x_dp {
                        let midpoint = (self.metrics.rest_off() + self.metrics.rest_on()) * 0.5;
                        let next_on = scrub_x >= midpoint;
                        self.focus.request_focus();
                        change.consume();
                        let latest = self.action.get();
                        if latest.enabled && (latest.mixed || next_on != latest.value) {
                            latest.callback.call(next_on);
                        }
                    } else if !held.scrubbing
                        && within_bounds
                        && change.gesture_state == GestureState::TapCandidate
                    {
                        self.focus.request_focus();
                        change.consume();
                        self.activate.call();
                    }
                }
                _ => {}
            }
        }
    }
}

struct SwitchSemantics {
    value: bool,
    mixed: bool,
    enabled: bool,
    label: Option<String>,
    description: Option<String>,
    focus: FocusRequester,
    activate: Callback,
}

impl SemanticsModifierNode for SwitchSemantics {
    fn apply(
        &self,
        node: &mut AccessibilityNode,
        handler: &mut Option<AccessibilityActionHandler>,
    ) {
        node.role = Some(Role::Switch);
        node.label = self.label.clone();
        node.description = self.description.clone();
        node.focusable = self.enabled;
        node.disabled = !self.enabled;
        node.toggled = Some(if self.mixed {
            Toggled::Mixed
        } else if self.value {
            Toggled::True
        } else {
            Toggled::False
        });
        node.actions.clear();
        if self.enabled {
            node.actions.push(AxAction::Click);
            let focus = self.focus;
            let activate = self.activate;
            *handler = Some(Box::new(move |action| {
                if action == AxAction::Click {
                    focus.request_focus();
                    activate.call();
                }
            }));
        } else {
            *handler = None;
        }
    }
}

#[derive(Clone, PartialEq)]
struct Fill {
    color: Color,
    radius: Dp,
}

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
                color: self.color,
                radii: [self.radius; 2],
                insets: [Dp(0.0); 4],
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: None,
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

/// Angular frequency and damping ratio of a pressed switch thumb springing upward.
const SWITCH_LIFT_SPRING: (f32, f32) = (48.0, 0.65);
/// Angular frequency and damping ratio of a lifted switch thumb settling back to rest.
const SWITCH_RELEASE_SPRING: (f32, f32) = (20.0, 0.64);
/// Angular frequency and damping ratio of the thumb traveling between off and on.
const SWITCH_TRAVEL_SPRING: (f32, f32) = (21.0, 0.64);
/// Angular frequency and damping ratio tracking live thumb speed for jelly deformation.
const SWITCH_TRACK_SPRING: (f32, f32) = (42.0, 0.85);
/// Angular frequency and damping ratio of thumb squash-and-stretch deformation.
const SWITCH_STRETCH_SPRING: (f32, f32) = (24.0, 0.50);

fn travel_spring(value: f32) -> Animatable {
    Animatable::spring(value, SWITCH_TRAVEL_SPRING.0, SWITCH_TRAVEL_SPRING.1)
}

fn track_spring(value: f32) -> Animatable {
    Animatable::spring(value, SWITCH_TRACK_SPRING.0, SWITCH_TRACK_SPRING.1)
}

fn stretch_spring(value: f32) -> Animatable {
    Animatable::spring(value, SWITCH_STRETCH_SPRING.0, SWITCH_STRETCH_SPRING.1)
}

#[derive(Clone, Copy, PartialEq)]
struct ThumbTarget {
    lifted: bool,
    x: f32,
}

/// The thumb's lift (0 at rest, 1 as a lens), jelly deformation, and leading edge in points.
#[derive(Clone, Copy, PartialEq)]
struct ThumbMotion {
    lift: LensLiftMotion,
    x: Animatable,
    tracked_x: Animatable,
    stretch: Animatable,
    delta: FrameDelta,
}

impl ThumbMotion {
    fn new(x: f32) -> Self {
        Self {
            lift: LensLiftMotion::with_springs(false, SWITCH_LIFT_SPRING, SWITCH_RELEASE_SPRING),
            x: travel_spring(x),
            tracked_x: track_spring(x),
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

    fn stretch_drive(&self, prev_speed: f32, dt: f32) -> f32 {
        if self.tracked_x.is_idle() {
            return 0.0;
        }
        let speed = self.tracked_x.velocity().abs();
        let speed_term = (speed / 65.0).tanh();
        let speed_rate = if dt > 1.0e-5 {
            (speed - prev_speed) / dt
        } else {
            0.0
        };
        let brake_term = ((-speed_rate).max(0.0) / 850.0).min(0.55);
        (speed_term - brake_term).clamp(-0.45, 1.0)
    }
}

impl Motion for ThumbMotion {
    type Target = ThumbTarget;

    fn is_settled_at(&self, target: &ThumbTarget) -> bool {
        self.lift.is_idle_at(target.lifted)
            && self.x.target() == target.x
            && self.x.is_idle()
            && self.tracked_x.target() == target.x
            && self.tracked_x.is_idle()
            && self.stretch.target() == 0.0
            && self.stretch.is_idle()
    }

    fn retarget(&mut self, target: ThumbTarget, now: Instant) {
        self.advance(now);
        self.lift.set_held(target.lifted, now);
        self.x.set_target(target.x);
        self.tracked_x.set_target(target.x);
    }

    fn advance(&mut self, now: Instant) -> bool {
        let dt = self.delta.step(now);
        let prev_speed = self.tracked_x.velocity().abs();
        self.x.tick(dt);
        self.tracked_x.tick(dt);
        self.stretch.set_target(self.stretch_drive(prev_speed, dt));
        self.stretch.tick(dt);
        let lifting = self.lift.tick(dt, now);
        lifting || !self.x.is_idle() || !self.tracked_x.is_idle() || !self.stretch.is_idle()
    }
}

#[derive(Clone, PartialEq)]
struct ThumbShadow {
    opacity: f32,
    radius: Dp,
}

impl DrawModifierNode for ThumbShadow {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(ShapeCommand::Shadow {
                color: Color::BLACK.with_alpha(0.28 * self.opacity),
                shape: ResolvedShape::Rounded {
                    corner_radii: [self.radius.to_pixels_f32(); 4],
                    corner_g2: [2.0; 4],
                },
                smoothness: Dp(23.25).to_pixels_f32(),
            });
        content.draw(context.render_input);
    }
}

/// Width, height, and top-left corner of the thumb at leading edge `x`, lift `lift`, overshoot
/// scale `lift_scale`, and velocity stretch `stretch`; it grows about its centre from its resting
/// capsule into a dispersive lens.
fn thumb_frame(
    metrics: SwitchMetrics,
    x: f32,
    lift: f32,
    lift_scale: f32,
    stretch: f32,
) -> (Dp, Dp, Dp, Dp) {
    let lift_alpha = lift.clamp(0.0, 1.0);
    let lift_geom = lift_scale.max(0.0);
    let width = (metrics.thumb_w
        + metrics.lift_w * lift_geom
        + metrics.thumb_w * 0.22 * stretch * lift_alpha)
        .max(metrics.thumb_w * 0.85);
    let height = (metrics.thumb_h + metrics.lift_h * lift_geom
        - metrics.thumb_h * 0.14 * stretch * lift_alpha)
        .max(metrics.thumb_h * 0.85);
    (
        Dp(f64::from(width)),
        Dp(f64::from(height)),
        Dp(f64::from(x + metrics.thumb_w * 0.5 - width * 0.5)),
        Dp(f64::from(metrics.track_h * 0.5 - height * 0.5)),
    )
}

#[tessera]
fn switch_shadow(metrics: SwitchMetrics, x: f32, lift: f32, lift_scale: f32, stretch: f32) {
    let (width, height, left, top) = thumb_frame(metrics, x, lift, lift_scale, stretch);
    layout(Stack).modifier(
        Modifier::new()
            .offset(left, Dp(top.0 + 2.0))
            .required_size(width, height)
            .push_draw(ThumbShadow {
                opacity: 1.0 - lift,
                radius: Dp(f64::from(metrics.thumb_h * 0.5)),
            }),
    );
}

#[tessera]
fn switch_thumb(
    metrics: SwitchMetrics,
    x: f32,
    lift: f32,
    lift_scale: f32,
    stretch: f32,
    optics: LiquidLensOptics,
    reduce_transparency: bool,
) {
    let lift = if reduce_transparency { 0.0 } else { lift };
    let lift_scale = if reduce_transparency { 0.0 } else { lift_scale };
    let stretch = if reduce_transparency { 0.0 } else { stretch };
    let (width, height, left, top) = thumb_frame(metrics, x, lift, lift_scale, stretch);
    let modifier = Modifier::new()
        .offset(left, top)
        .required_size(width, height);
    let modifier = if lift > 0.0 {
        modifier.push_draw(ThumbLens {
            width: width.0 as f32,
            height: height.0 as f32,
            opacity: lift,
            optics,
        })
    } else {
        modifier
    };
    layout(Stack).modifier(if lift < 1.0 {
        modifier.push_draw(Fill {
            color: Color::WHITE.with_alpha(1.0 - lift),
            radius: Dp(height.0 * 0.5),
        })
    } else {
        modifier
    });
}

#[derive(Clone, PartialEq)]
struct ThumbLens {
    width: f32,
    height: f32,
    opacity: f32,
    optics: LiquidLensOptics,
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
                optics: self.optics,
            });
        content.draw(context.render_input);
    }
}

/// The mixed-state mark: a horizontal capsule on the leading half of the track.
#[tessera]
fn switch_dash(metrics: SwitchMetrics) {
    let scale = f64::from(metrics.track_h / 24.0);
    let dash_w = 7.0 * scale;
    let dash_h = (2.0 * scale).max(1.5);
    let left = 8.5 * f64::from(metrics.track_w / 54.0);
    let top = (f64::from(metrics.track_h) - dash_h) * 0.5;
    layout(Stack).modifier(
        Modifier::new()
            .offset(Dp(left), Dp(top))
            .size(Dp(dash_w), Dp(dash_h))
            .push_draw(Fill {
                color: Color::WHITE,
                radius: Dp(dash_h * 0.5),
            }),
    );
}

#[tessera]
fn switch_graphic(
    metrics: SwitchMetrics,
    appearance: Appearance,
    is_touch: bool,
    mixed: bool,
    track: Color,
    x: f32,
    lift: f32,
    lift_scale: f32,
    stretch: f32,
    ring: f32,
    reduce_transparency: bool,
) {
    let radius = Dp(f64::from(metrics.track_h * 0.5));
    let mut modifier = Modifier::new()
        .size(
            Dp(f64::from(metrics.track_w)),
            Dp(f64::from(metrics.track_h)),
        )
        .push_draw(Fill {
            color: track,
            radius,
        });
    if ring > 0.0 {
        modifier = modifier.border_with_shape(
            Dp(2.0),
            focus_ring_color_for(appearance, ring),
            ring_shape(radius),
        );
    }
    let optics = if is_touch {
        LiquidLensOptics::control_thumb(appearance == Appearance::Dark, lift)
    } else {
        LiquidLensOptics::default()
    };
    boxed()
        .alignment(Alignment::TopStart)
        .modifier(modifier)
        .children(move || {
            if mixed {
                switch_dash(metrics);
            }
            if reduce_transparency || lift < 1.0 {
                switch_shadow(
                    metrics,
                    x,
                    if reduce_transparency { 0.0 } else { lift },
                    if reduce_transparency { 0.0 } else { lift_scale },
                    if reduce_transparency { 0.0 } else { stretch },
                );
            }
            switch_thumb(
                metrics,
                x,
                lift,
                lift_scale,
                stretch,
                optics,
                reduce_transparency,
            );
        });
}

/// The switch style of [`toggle`](super::toggle::toggle). A mixed switch shows its thumb on
/// the trailing side with a dash on the track; activating it turns it on.
#[tessera]
pub(super) fn switch(
    value: bool,
    mixed: Option<bool>,
    on_value_change: Option<CallbackWith<bool>>,
    control_size: Option<ControlSize>,
    tint: Option<Color>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    focus_requester: Option<FocusRequester>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let enabled = enabled.unwrap_or(true);
    let active = window_active.unwrap_or(true);
    let mixed = mixed.unwrap_or(false);
    let value = value || mixed;
    let theme = match use_context::<CupertinoTheme>() {
        Some(inherited) => inherited.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(inherited) => inherited.get(),
        None => CupertinoIdiom::default(),
    };
    let accent = match tint {
        Some(color) => Some(color),
        None => match use_context::<AccentColor>() {
            Some(inherited) => Some(inherited.get().0),
            None => None,
        },
    };
    let reduce_transparency = super::glass::resolve_glass_treatment(
        use_context::<super::theme::LiquidGlassPreference>().map(|pref| pref.get()),
    )
    .reduce_transparency;
    let metrics = switch_metrics(idiom, control_size.unwrap_or_default());
    let callback = match on_value_change {
        Some(callback) => callback,
        None => CallbackWith::default_value(),
    };
    let next = Action {
        value,
        mixed,
        enabled,
        callback,
    };
    let action = remember(|| next);
    if action.get() != next {
        action.set(next);
    }
    let activate = Callback::new(move || {
        let action = action.get();
        if action.enabled {
            action.callback.call(action.mixed || !action.value);
        }
    });
    let requester = if let Some(requester) = focus_requester {
        requester
    } else {
        remember(FocusRequester::new).get()
    };
    let drag = remember(|| None::<SwitchDrag>);
    let held = remember(|| false);
    if !enabled {
        if drag.get().is_some() {
            drag.set(None);
        }
        if held.get() {
            held.set(false);
        }
    } else if held.get() && !requester.is_focused() {
        held.set(false);
    }
    let current_drag = drag.get();
    let pressed = enabled && active && (held.get() || current_drag.is_some());
    let rest_x = metrics.rest_x(value);
    let target_x = current_drag
        .and_then(|active_drag| active_drag.scrub_x_dp)
        .unwrap_or(rest_x);
    let motion = remember(|| ThumbMotion::new(rest_x));
    launch(
        (pressed, target_x.to_bits()),
        animate_to(
            motion,
            ThumbTarget {
                lifted: pressed,
                x: target_x,
            },
        ),
    );
    let (x, lift, lift_scale, stretch) = motion.with(|motion| {
        (
            motion.x.value(),
            motion.lift(),
            motion.lift_scale(),
            motion.stretch(),
        )
    });
    // The track follows the thumb between its off and on colors, and the lift between the
    // resting and pressed colors.
    let colors = |on: bool| {
        mix(
            track_color(on, false, enabled, active, theme, idiom, accent),
            track_color(on, true, enabled, active, theme, idiom, accent),
            lift,
        )
    };
    let track = mix(
        colors(false),
        colors(true),
        ((x - metrics.rest_off()) / metrics.travel()).clamp(0.0, 1.0),
    );
    let focused = enabled && active && requester.is_focus_visible();
    let ring = remember(|| Eased::new(0.0, FOCUS_RING));
    launch(focused, focus_ring(ring, focused));
    let ring = if focused {
        ring.with(Eased::value)
    } else {
        0.0
    };
    let mut modifier = modifier
        .unwrap_or_default()
        .push_pointer_input(SwitchPointer {
            action,
            drag,
            motion,
            metrics,
            focus: requester,
            activate,
        })
        .push_keyboard_input(ChoiceKeyboard {
            enabled,
            held,
            activate,
        })
        .push_semantics(SwitchSemantics {
            value,
            mixed,
            enabled,
            label: accessibility_label,
            description: accessibility_description,
            focus: requester,
            activate,
        })
        .hover_cursor_icon(CursorIcon::Default);
    if enabled {
        modifier = modifier.focusable().focus_requester(requester);
    }
    boxed().modifier(modifier).children(move || {
        switch_graphic(
            metrics,
            theme.appearance,
            idiom.is_touch(),
            mixed,
            track,
            x,
            lift,
            lift_scale,
            stretch,
            ring,
            reduce_transparency,
        )
    });
}

fn track_color(
    value: bool,
    pressed: bool,
    enabled: bool,
    active: bool,
    theme: CupertinoTheme,
    idiom: CupertinoIdiom,
    accent: Option<Color>,
) -> Color {
    let dark = theme.appearance == Appearance::Dark;
    let pressed = pressed && enabled && active;
    let is_touch = idiom.is_touch();
    if value && active {
        if let Some(custom) = accent {
            let base = if pressed {
                if dark {
                    mix(custom, Color::WHITE, 0.14)
                } else {
                    mix(custom, Color::BLACK, 0.18)
                }
            } else {
                custom
            };
            base.with_alpha(
                base.a
                    * if enabled {
                        1.0
                    } else if is_touch {
                        0.5
                    } else {
                        0.7
                    },
            )
        } else if is_touch {
            let green = theme.system_green();
            let base = if pressed {
                if dark {
                    mix(green, Color::WHITE, 0.12)
                } else {
                    mix(green, Color::BLACK, 0.12)
                }
            } else {
                green
            };
            base.with_alpha(if enabled { 1.0 } else { 0.5 })
        } else if pressed {
            if dark {
                Color::from_rgb(0.012983031, 0.2541521, 1.0)
            } else {
                Color::from_rgb(0.0, 0.14412847, 0.7379104)
            }
        } else {
            Color::from_rgb(0.0, 0.19461783, 1.0).with_alpha(if enabled { 1.0 } else { 0.7 })
        }
    } else if is_touch {
        match (enabled, value) {
            (true, false) => {
                if dark {
                    if pressed {
                        theme.system_fill()
                    } else {
                        theme.secondary_system_fill()
                    }
                } else if pressed {
                    super::theme::srgba(0x3C, 0x3C, 0x43, 0.36)
                } else {
                    theme.tertiary_label_color()
                }
            }
            (true, true) => theme.system_fill(),
            (false, false) => theme.quaternary_system_fill(),
            (false, true) => theme.tertiary_system_fill(),
        }
    } else {
        let tint = if dark { Color::WHITE } else { Color::BLACK };
        tint.with_alpha(match (enabled, value) {
            (true, false) => {
                if pressed {
                    0.20
                } else {
                    0.10
                }
            }
            (true, true) => 0.14,
            (false, false) => 0.05,
            (false, true) => 0.07,
        })
    }
}
