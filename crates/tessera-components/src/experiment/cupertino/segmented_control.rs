use std::time::Duration;

use tessera_foundation::{
    modifier::{ClickableArgs, InteractionState, ModifierExt as _, SemanticsArgs},
    pointer_gestures::TapGestureConfig,
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, Callback, CallbackWith, Color,
    ComputedData, Constraint, CursorEventContent, Dp, DrawModifierContent, DrawModifierContext,
    DrawModifierNode, FloatRect, FocusRequester, FocusTraversalPolicy, GestureState, LayoutPolicy,
    LayoutResult, MeasurementError, Modifier, PointerEventPass, PointerId, PointerInput,
    PointerInputModifierNode, PressKeyEventType, Px, PxPosition, PxSize, RenderSlot,
    SemanticsModifierNode, State,
    accesskit::{Action as AxAction, Role, Toggled},
    key, launch,
    layout::{MeasureScope, layout},
    modifier::{CursorModifierExt as _, FocusModifierExt as _, ModifierCapabilityExt as _},
    remember, remember_with_key, tessera,
    time::Instant,
    use_context,
    winit::window::CursorIcon,
};

use crate::{
    animation::{Animatable, FrameDelta, Motion, animate_to},
    pipelines::{
        liquid_glass::lens::LiquidLensOptics,
        perceptual_fill::{PerceptualFillCommand, PerceptualStroke},
        shape::command::ShapeCommand,
    },
    shape_def::ResolvedShape,
};

use super::{
    choice::ChoiceKeyboard,
    motion::{Eased, FOCUS_RING, LensLiftMotion, SELECTION, focus_ring, mix},
    tab_view::{FloatingLensOverlayLayout, FloatingLensSpec, floating_lens_overlay},
    text::text,
    theme::{Appearance, ControlSize, CupertinoIdiom, CupertinoTheme, TextStyle, srgb},
};

#[cfg(test)]
#[path = "segmented_control_tests.rs"]
mod tests;

/// One labeled option in a [`segmented_control`].
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) struct Segment {
    /// Visible title and accessible name.
    pub label: String,
    /// Whether the option accepts input and keyboard focus.
    pub enabled: bool,
}

impl Segment {
    /// Creates an enabled option.
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            enabled: true,
        }
    }
}

/// How a segmented control responds to activation.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(super) enum SegmentTracking {
    /// Request one selection among the segments.
    #[default]
    SelectOne,
    /// Toggle independent selections, including an empty selection.
    SelectAny,
    /// Invoke a segment action without keeping a selection.
    Momentary,
}

#[derive(Clone, Copy, PartialEq)]
struct SegmentedMetrics {
    capsule: bool,
    height: f64,
    track_radius: f64,
    accent_radius: f64,
    pill_inset: f64,
    padding_x: f64,
    font_size: f64,
    line_height: f64,
}

fn segmented_metrics(idiom: CupertinoIdiom, control_size: ControlSize) -> SegmentedMetrics {
    let capsule =
        idiom.is_touch() || matches!(control_size, ControlSize::Large | ControlSize::ExtraLarge);
    if capsule {
        match control_size {
            ControlSize::Mini => SegmentedMetrics {
                capsule: true,
                height: 24.0,
                track_radius: 12.0,
                accent_radius: 10.0,
                pill_inset: 2.0,
                padding_x: 10.0,
                font_size: 11.0,
                line_height: 14.0,
            },
            ControlSize::Small => SegmentedMetrics {
                capsule: true,
                height: 28.0,
                track_radius: 14.0,
                accent_radius: 12.0,
                pill_inset: 2.0,
                padding_x: 11.0,
                font_size: 12.0,
                line_height: 16.0,
            },
            ControlSize::Regular | ControlSize::Large => SegmentedMetrics {
                capsule: true,
                height: 32.0,
                track_radius: 16.0,
                accent_radius: 14.0,
                pill_inset: 2.0,
                padding_x: 12.0,
                font_size: 13.0,
                line_height: 18.0,
            },
            ControlSize::ExtraLarge => SegmentedMetrics {
                capsule: true,
                height: 36.0,
                track_radius: 18.0,
                accent_radius: 16.0,
                pill_inset: 2.0,
                padding_x: 14.0,
                font_size: 15.0,
                line_height: 20.0,
            },
        }
    } else {
        match control_size {
            ControlSize::Mini => SegmentedMetrics {
                capsule: false,
                height: 16.0,
                track_radius: 4.0,
                accent_radius: 3.75,
                pill_inset: 0.0,
                padding_x: 8.0,
                font_size: 10.0,
                line_height: 13.0,
            },
            ControlSize::Small => SegmentedMetrics {
                capsule: false,
                height: 20.0,
                track_radius: 5.0,
                accent_radius: 4.7,
                pill_inset: 0.0,
                padding_x: 10.0,
                font_size: 11.0,
                line_height: 14.0,
            },
            ControlSize::Regular | ControlSize::Large | ControlSize::ExtraLarge => {
                SegmentedMetrics {
                    capsule: false,
                    height: 24.0,
                    track_radius: 6.0,
                    accent_radius: 5.65,
                    pill_inset: 0.0,
                    padding_x: 12.0,
                    font_size: 13.0,
                    line_height: 16.0,
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct SegmentsLayout {
    height: Dp,
}

impl LayoutPolicy for SegmentsLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        // Every segment is as wide as the widest one.
        let children = scope.children();
        let mut widest = Px::ZERO;
        for child in &children {
            widest = widest.max(child.probe_intrinsic(scope, &Constraint::NONE)?.width);
        }
        let widths = vec![widest; children.len()];
        let natural = Px(widest.0 * children.len() as i32);
        let parent = *scope.parent_constraint().as_ref();
        let width = parent.width.clamp(natural);
        let height = parent.height.clamp(self.height.into());
        let mut result = LayoutResult::new(ComputedData { width, height });
        let mut prefix = 0.0;
        let mut left = Px::ZERO;
        for (index, child) in children.iter().enumerate() {
            prefix += widths[index].to_f32();
            let right = if index + 1 == children.len() {
                width
            } else if width >= natural {
                Px((prefix
                    + (width - natural).to_f32() * (index + 1) as f32 / children.len() as f32)
                    .round() as i32)
            } else if natural > Px::ZERO {
                Px((prefix * width.to_f32() / natural.to_f32()).round() as i32)
            } else {
                Px::ZERO
            };
            child.measure(
                scope,
                &Constraint::new(
                    AxisConstraint::exact(right - left),
                    AxisConstraint::exact(height),
                ),
            )?;
            result.place_child(*child, PxPosition::new(left, Px::ZERO));
            left = right;
        }
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct SegmentFill {
    color: Color,
    divider: Option<Color>,
    joined: [bool; 2],
    accent: bool,
    trailing_divider: bool,
    radius: Dp,
    accent_radius: Dp,
    pill_inset: Dp,
    shadow_alpha: f32,
}

#[derive(Clone, Copy, PartialEq)]
struct TrackingPress {
    pointer: PointerId,
    target: Option<usize>,
    scrub: Option<f32>,
    start_pos: PxPosition,
    scrubbing: bool,
}

struct SelectionPointer {
    press: State<Option<TrackingPress>>,
    bounds: State<Vec<Option<FloatRect>>>,
    enabled: Vec<bool>,
    choosing: bool,
    activate: CallbackWith<usize>,
}

impl PointerInputModifierNode for SelectionPointer {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        if input.pass != PointerEventPass::Main {
            return;
        }
        let mut press = self.press.get();
        let position = input.cursor_position_abs();
        for change in input.pointer_changes.iter_mut() {
            if press.is_some_and(|press| press.pointer != change.pointer_id) {
                continue;
            }
            if change.is_consumed() {
                press = None;
                continue;
            }
            let sample_pos = change.position().or(position);
            let target = || {
                sample_pos.and_then(|position| {
                    self.bounds.with(|bounds| {
                        bounds
                            .iter()
                            .zip(&self.enabled)
                            .position(|(bounds, enabled)| {
                                *enabled && bounds.is_some_and(|bounds| bounds.contains(position))
                            })
                    })
                })
            };
            let target_by_x = |x: f32| {
                self.bounds.with(|bounds| {
                    let mut min_x = f32::INFINITY;
                    let mut max_x = f32::NEG_INFINITY;
                    for rect in bounds.iter().flatten() {
                        min_x = min_x.min(rect.x);
                        max_x = max_x.max(rect.x + rect.width);
                    }
                    if !min_x.is_finite() || max_x <= min_x {
                        return None;
                    }
                    let clamped_x = x.clamp(min_x, max_x);
                    bounds
                        .iter()
                        .zip(&self.enabled)
                        .enumerate()
                        .filter_map(|(index, (rect, enabled))| {
                            let rect = (*rect)?;
                            if !*enabled {
                                return None;
                            }
                            let dist = if clamped_x < rect.x {
                                rect.x - clamped_x
                            } else if clamped_x > rect.x + rect.width {
                                clamped_x - (rect.x + rect.width)
                            } else {
                                0.0
                            };
                            Some((dist, index))
                        })
                        .min_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
                        .map(|(_, index)| index)
                })
            };
            let scrub = |pos: PxPosition| {
                self.bounds.with(|bounds| {
                    let count = bounds.len();
                    if count == 0 {
                        return None;
                    }
                    let mut min_x = f32::INFINITY;
                    let mut max_x = f32::NEG_INFINITY;
                    for rect in bounds.iter().flatten() {
                        min_x = min_x.min(rect.x);
                        max_x = max_x.max(rect.x + rect.width);
                    }
                    if !min_x.is_finite() || max_x <= min_x {
                        return None;
                    }
                    let ratio = ((pos.x - min_x) / (max_x - min_x)).clamp(0.0, 1.0);
                    Some((ratio * count as f32 - 0.5).clamp(0.0, (count - 1) as f32))
                })
            };
            match change.content {
                CursorEventContent::Pressed(PressKeyEventType::Left) if press.is_none() => {
                    if let Some(target) = target()
                        && let Some(start_pos) = sample_pos
                        && change.claim_tap_press()
                    {
                        press = Some(TrackingPress {
                            pointer: change.pointer_id,
                            target: Some(target),
                            scrub: self
                                .choosing
                                .then(|| scrub(start_pos).unwrap_or(target as f32)),
                            start_pos,
                            scrubbing: false,
                        });
                    }
                }
                CursorEventContent::Moved(_) => {
                    if let Some(active) = press.as_mut() {
                        if self.choosing {
                            if let Some(pos) = sample_pos {
                                let mut yielded = false;
                                if change.gesture_state == GestureState::Dragged
                                    && !active.scrubbing
                                {
                                    let dx = (pos.x - active.start_pos.x).abs();
                                    let dy = (pos.y - active.start_pos.y).abs();
                                    if dy > dx {
                                        press = None;
                                        yielded = true;
                                    } else {
                                        active.scrubbing = true;
                                    }
                                }
                                if !yielded && let Some(active) = press.as_mut() {
                                    if active.scrubbing {
                                        active.target = target_by_x(pos.x);
                                        active.scrub = active.target.and_then(|_| scrub(pos));
                                        change.consume();
                                    } else {
                                        active.target = target();
                                        active.scrub = active.target.and_then(|_| scrub(pos));
                                    }
                                }
                            } else if change.gesture_state == GestureState::Dragged {
                                change.consume();
                            }
                        } else {
                            active.target = if change.gesture_state == GestureState::Dragged {
                                None
                            } else {
                                target()
                            };
                            active.scrub = None;
                        }
                    }
                }
                CursorEventContent::Released(PressKeyEventType::Left) => {
                    if let Some(active) = press.take() {
                        if self.choosing && active.scrubbing {
                            if let Some(target) = sample_pos
                                .and_then(|pos| target_by_x(pos.x))
                                .or(active.target)
                            {
                                change.consume();
                                self.activate.call(target);
                            }
                        } else if (self.choosing
                            || change.gesture_state == GestureState::TapCandidate)
                            && let Some(target) = target()
                        {
                            change.consume();
                            self.activate.call(target);
                        }
                    }
                }
                CursorEventContent::Scroll(ref scroll) if press.is_some() => {
                    let active = press.expect("checked is_some");
                    if self.choosing
                        && (active.scrubbing || scroll.delta_x.abs() >= scroll.delta_y.abs())
                    {
                        change.consume();
                    } else {
                        press = None;
                    }
                }
                CursorEventContent::Cancelled(_) | CursorEventContent::Scroll(_) => {
                    press = None;
                }
                _ => {}
            }
        }
        if self.press.is_alive() && self.press.get() != press {
            self.press.set(press);
        }
    }
}

#[derive(Clone, PartialEq)]
struct SegmentFocusRing {
    appearance: Appearance,
    radius: Dp,
    fade: f32,
}

impl DrawModifierNode for SegmentFocusRing {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        content.draw(context.render_input);
        let mut metadata = context.render_input.metadata_mut();
        let Some(size) = metadata.computed_data() else {
            return;
        };
        if size.width <= Px::ZERO || size.height <= Px::ZERO {
            return;
        }
        let outset = Dp(3.0).to_px();
        let color = match self.appearance {
            Appearance::Light => Color::new(0.0, 0.133, 0.92, 0.5 * self.fade),
            Appearance::Dark => Color::new(0.009, 0.41, 1.0, 0.5 * self.fade),
        };
        let fragment = metadata.fragment_mut();
        let index = fragment.push_draw_command(PerceptualFillCommand {
            color,
            radii: [self.radius; 2],
            insets: [Dp::ZERO; 4],
            clip_radius: None,
            edge_smoothness: 1.0,
            stroke: None,
            path: None,
            line: None,
            outline_width: Dp(4.0),
            snap_to_pixels: false,
            gradient: None,
        });
        // Expand only this paint operation, not the segment's input or layout bounds.
        let op = &mut fragment.ops_mut()[index as usize];
        op.position_override = Some(PxPosition::new(-outset, -outset));
        op.size_override = Some(PxSize::new(
            size.width + outset * 2,
            size.height + outset * 2,
        ));
    }
}

impl DrawModifierNode for SegmentFill {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        let size = metadata.computed_data().expect("measured segment");
        let paint_trailing = self.trailing_divider && self.divider.is_some();
        let width = if paint_trailing {
            Dp(1.0).to_px().max(Px(1))
        } else {
            size.width
        };
        let join_extend = self.radius.0;
        // Extend only the fill math past joined edges; the raster bounds stay local.
        let [left_join, right_join] = self
            .joined
            .map(|joined| if joined { Dp(join_extend) } else { Dp::ZERO });
        let stroke = self.divider.map(|color| {
            let x = Dp(0.5 + left_join.0).to_pixels_f32()
                / (width.to_f32() + Dp(left_join.0 + right_join.0).to_pixels_f32()).max(1.0);
            let y = if self.joined[0] {
                0.0
            } else {
                Dp(5.5).to_pixels_f32() / size.height.to_f32().max(1.0)
            };
            PerceptualStroke {
                raster_mask: false,
                color,
                width: Dp(1.0),
                points: [[x, y], [x, 0.5], [x, 1.0 - y]],
            }
        });
        let fragment = metadata.fragment_mut();
        if self.shadow_alpha > 0.0 && !paint_trailing {
            let inset_px = self.pill_inset.to_px();
            let pill_w = (size.width - inset_px * 2).max(Px::ZERO);
            let pill_h = (size.height - inset_px * 2).max(Px::ZERO);
            if pill_w > Px::ZERO && pill_h > Px::ZERO {
                let shadow_index = fragment.push_draw_command(ShapeCommand::Shadow {
                    color: Color::BLACK.with_alpha(0.12 * self.shadow_alpha),
                    shape: ResolvedShape::Rounded {
                        corner_radii: [self.accent_radius.to_pixels_f32(); 4],
                        corner_g2: [2.0; 4],
                    },
                    smoothness: Dp(6.0).to_pixels_f32(),
                });
                let shadow_op = &mut fragment.ops_mut()[shadow_index as usize];
                shadow_op.position_override =
                    Some(PxPosition::new(inset_px, inset_px + Dp(1.0).to_px()));
                shadow_op.size_override = Some(PxSize::new(pill_w, pill_h));
            }
        }
        let inset = self.pill_inset.0;
        let insets = if paint_trailing {
            [Dp::ZERO; 4]
        } else {
            [
                Dp(inset),
                if self.joined[1] {
                    Dp(-right_join.0)
                } else {
                    Dp(inset)
                },
                Dp(inset),
                if self.joined[0] {
                    Dp(-left_join.0)
                } else {
                    Dp(inset)
                },
            ]
        };
        let index = fragment.push_draw_command(PerceptualFillCommand {
            outline_width: Dp::ZERO,
            snap_to_pixels: false,
            path: None,
            color: self.color,
            radii: [if paint_trailing {
                Dp::ZERO
            } else if self.accent || inset > 0.0 {
                self.accent_radius
            } else {
                self.radius
            }; 2],
            insets,
            clip_radius: None,
            line: None,
            edge_smoothness: if self.accent && inset == 0.0 {
                1.10
            } else {
                1.0
            },
            stroke,
            gradient: None,
        });
        if paint_trailing {
            // Place the divider before either neighbor's focus ring, without
            // changing the bounds of the child that owns it.
            let op = &mut fragment.ops_mut()[index as usize];
            op.position_override = Some(PxPosition::new(size.width, Px::ZERO));
            op.size_override = Some(PxSize::new(width, size.height));
        }
        content.draw(context.render_input);
    }
}

struct SegmentSemantics {
    selected: Option<bool>,
    tab_semantics: bool,
    activate: Option<Callback>,
}

#[derive(Clone, Copy, PartialEq)]
struct SegmentLayout {
    padding_x: Dp,
}

impl LayoutPolicy for SegmentLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let full_padding: Px = self.padding_x.into();
        let min_padding: Px = Dp(self.padding_x.0.min(4.0)).into();
        let child = scope.children()[0];
        let padding = match parent.width.resolve_max() {
            Some(max) => {
                let intrinsic_w = child.probe_intrinsic(scope, &Constraint::NONE)?.width;
                let slack = (max - intrinsic_w) / 2;
                slack.clamp(min_padding, full_padding)
            }
            None => full_padding,
        };
        let size = child.measure(
            scope,
            &Constraint::new(
                AxisConstraint::new(
                    Px::ZERO,
                    parent
                        .width
                        .resolve_max()
                        .map(|max| (max - padding * 2).max(Px::ZERO)),
                ),
                parent.height.without_min(),
            ),
        )?;
        let width = parent.width.clamp(size.width + padding * 2);
        let height = parent.height.clamp(size.height);
        let mut result = LayoutResult::new(ComputedData { width, height });
        // Center labels on physical pixels instead of between raster phases.
        result.place_child(
            child,
            PxPosition::from_f32_xy(
                ((width - size.width).to_f32() * 0.5).round(),
                ((height - size.height).to_f32() * 0.5).round(),
            ),
        );
        Ok(result)
    }
}

impl SemanticsModifierNode for SegmentSemantics {
    fn apply(
        &self,
        node: &mut AccessibilityNode,
        handler: &mut Option<AccessibilityActionHandler>,
    ) {
        node.hide_descendants = true;
        if self.tab_semantics {
            node.selected = self.selected;
            node.toggled = None;
        } else {
            node.selected = None;
            node.toggled = self.selected.map(|selected| {
                if selected {
                    Toggled::True
                } else {
                    Toggled::False
                }
            });
        }
        if let Some(activate) = self.activate {
            node.actions.push(AxAction::Click);
            *handler = Some(Box::new(move |action| {
                if action == AxAction::Click {
                    activate.call();
                }
            }));
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Action {
    index: usize,
    enabled: bool,
    callback: CallbackWith<usize>,
}

#[derive(Clone, Copy, PartialEq)]
struct MomentaryPress {
    pointer: State<InteractionState>,
    keyboard: State<bool>,
}

impl MomentaryPress {
    fn is_visible(self) -> bool {
        self.keyboard.get()
            || self
                .pointer
                .with(|state| state.is_pressed() && state.is_hovered())
    }
}

const CAPSULE_PILL_SPRING: (f32, f32) = (18.5, 0.66);
const CAPSULE_SCRUB_SPRING: (f32, f32) = (28.0, 0.72);
const CAPSULE_FLIGHT_LIFT_SPRING: (f32, f32) = (24.0, 0.62);
const CAPSULE_STRETCH_SPRING: (f32, f32) = (24.0, 0.48);
const CAPSULE_PILL_FADE: Duration = Duration::from_millis(120);
const CAPSULE_LENS_GROW_W: f32 = 24.0;
const CAPSULE_LENS_GROW_H: f32 = 15.0;
const CAPSULE_LENS_STRETCH_W: f32 = 22.0;
const CAPSULE_LENS_STRETCH_H: f32 = -8.0;
const CAPSULE_LENS_EDGE_OVERHANG: f32 = 9.0;

fn capsule_pill_spring(value: f32, scrubbing: bool) -> Animatable {
    let (omega, zeta) = if scrubbing {
        CAPSULE_SCRUB_SPRING
    } else {
        CAPSULE_PILL_SPRING
    };
    Animatable::spring(value, omega, zeta)
}

#[derive(Clone, Copy, PartialEq)]
struct CapsulePillTarget {
    position: Option<f32>,
    scrubbing: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct CapsulePillMotion {
    position: Animatable,
    flight_lift: Animatable,
    stretch: Animatable,
    has_selection: bool,
    scrubbing: bool,
    presence: Eased,
    delta: FrameDelta,
}

impl CapsulePillMotion {
    fn new(initial: Option<f32>) -> Self {
        Self {
            position: capsule_pill_spring(initial.unwrap_or(0.0), false),
            flight_lift: Animatable::spring(
                0.0,
                CAPSULE_FLIGHT_LIFT_SPRING.0,
                CAPSULE_FLIGHT_LIFT_SPRING.1,
            ),
            stretch: Animatable::spring(0.0, CAPSULE_STRETCH_SPRING.0, CAPSULE_STRETCH_SPRING.1),
            has_selection: initial.is_some(),
            scrubbing: false,
            presence: Eased::new(if initial.is_some() { 1.0 } else { 0.0 }, CAPSULE_PILL_FADE),
            delta: FrameDelta::default(),
        }
    }

    fn position(&self) -> f32 {
        self.position.value()
    }

    fn presence(&self) -> f32 {
        self.presence.value()
    }

    fn flight_lift(&self) -> f32 {
        self.flight_lift.value().max(0.0)
    }

    fn stretch(&self) -> f32 {
        self.stretch.value()
    }

    fn flight_drive(&self) -> f32 {
        if !self.has_selection || self.position.is_idle() {
            return 0.0;
        }
        let travel = (self.position.value() - self.position.target()).abs();
        let speed = self.position.velocity().abs();
        (travel.min(1.0) * 1.05 + (speed / 7.0).min(1.0) * 0.55).clamp(0.0, 1.0)
    }

    fn stretch_drive(&self, prev_speed: f32, dt: f32) -> f32 {
        if !self.has_selection || self.position.is_idle() {
            return 0.0;
        }
        let speed = self.position.velocity().abs();
        let speed_term = (speed / 12.0).tanh();
        let speed_rate = if dt > 1.0e-5 {
            (speed - prev_speed) / dt
        } else {
            0.0
        };
        let brake_term = ((-speed_rate).max(0.0) / 90.0).min(0.60);
        (speed_term - brake_term).clamp(-0.55, 1.0)
    }
}

impl Motion for CapsulePillMotion {
    type Target = CapsulePillTarget;

    fn is_settled_at(&self, target: &CapsulePillTarget) -> bool {
        let base_settled = match (self.has_selection, target.position) {
            (true, Some(idx)) => {
                self.position.target() == idx
                    && self.position.is_idle()
                    && self.presence.is_settled_at(&1.0)
            }
            (false, None) => self.position.is_idle() && self.presence.is_settled_at(&0.0),
            _ => false,
        };
        base_settled
            && self.scrubbing == target.scrubbing
            && self.flight_lift.target() == 0.0
            && self.flight_lift.is_idle()
            && self.stretch.target() == 0.0
            && self.stretch.is_idle()
    }

    fn retarget(&mut self, target: CapsulePillTarget, now: Instant) {
        self.advance(now);
        if let Some(idx) = target.position {
            if !self.has_selection {
                self.position = capsule_pill_spring(idx, target.scrubbing);
            } else {
                if self.scrubbing != target.scrubbing {
                    self.position = capsule_pill_spring(self.position.value(), target.scrubbing)
                        .with_velocity(self.position.velocity());
                }
                self.position.set_target(idx);
            }
            self.has_selection = true;
            self.scrubbing = target.scrubbing;
            self.presence.retarget(1.0, now);
        } else {
            self.has_selection = false;
            self.scrubbing = false;
            self.presence.retarget(0.0, now);
        }
    }

    fn advance(&mut self, now: Instant) -> bool {
        let dt = self.delta.step(now);
        let prev_speed = self.position.velocity().abs();
        self.position.tick(dt);
        self.flight_lift.set_target(self.flight_drive());
        self.flight_lift.tick(dt);
        self.stretch.set_target(self.stretch_drive(prev_speed, dt));
        self.stretch.tick(dt);
        let fading = self.presence.advance(now);
        !self.position.is_idle() || !self.flight_lift.is_idle() || !self.stretch.is_idle() || fading
    }
}

#[derive(Clone, PartialEq)]
struct SlidingCapsulePillDraw {
    color: Color,
    radius: Dp,
    pill_inset: Dp,
    spec: FloatingLensSpec,
    presence: f32,
    reduce_transparency: bool,
}

impl DrawModifierNode for SlidingCapsulePillDraw {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let lift = self.spec.lift.clamp(0.0, 1.0);
        let size = context.render_input.metadata_mut().computed_data();
        if self.spec.count > 0
            && self.presence > 0.0
            && let Some(size) = size
        {
            let slot_w = size.width.to_f32() / self.spec.count as f32;
            let clamped = self.spec.position.clamp(0.0, (self.spec.count - 1) as f32);
            let inset_px = self.pill_inset.to_px();
            let left = Px((slot_w * clamped).round() as i32) + inset_px;
            let pill_w = (Px(slot_w.round() as i32) - inset_px * 2).max(Px::ZERO);
            let pill_h = (size.height - inset_px * 2).max(Px::ZERO);
            let pill_opacity = if self.reduce_transparency {
                self.presence
            } else {
                self.presence * (1.0 - lift * 0.88)
            };
            if pill_w > Px::ZERO && pill_h > Px::ZERO && pill_opacity > 0.001 {
                let mut metadata = context.render_input.metadata_mut();
                let fragment = metadata.fragment_mut();
                let shadow_index = fragment.push_draw_command(ShapeCommand::Shadow {
                    color: Color::BLACK.with_alpha(0.12 * pill_opacity),
                    shape: ResolvedShape::Rounded {
                        corner_radii: [self.radius.to_pixels_f32(); 4],
                        corner_g2: [2.0; 4],
                    },
                    smoothness: Dp(6.0).to_pixels_f32(),
                });
                let shadow_op = &mut fragment.ops_mut()[shadow_index as usize];
                shadow_op.position_override =
                    Some(PxPosition::new(left, inset_px + Dp(1.0).to_px()));
                shadow_op.size_override = Some(PxSize::new(pill_w, pill_h));

                let fill_index = fragment.push_draw_command(PerceptualFillCommand {
                    outline_width: Dp::ZERO,
                    snap_to_pixels: false,
                    path: None,
                    color: self.color.with_alpha(self.color.a * pill_opacity),
                    radii: [self.radius; 2],
                    insets: [Dp::ZERO; 4],
                    clip_radius: None,
                    line: None,
                    edge_smoothness: 1.0,
                    stroke: None,
                    gradient: None,
                });
                let fill_op = &mut fragment.ops_mut()[fill_index as usize];
                fill_op.position_override = Some(PxPosition::new(left, inset_px));
                fill_op.size_override = Some(PxSize::new(pill_w, pill_h));
            }
        }
        content.draw(context.render_input);
    }
}

type SegmentSelectionPointer = (State<Option<TrackingPress>>, State<Vec<Option<FloatRect>>>);

#[allow(clippy::too_many_arguments)]
#[tessera]
fn segment_item(
    index: usize,
    item: Segment,
    tracking: SegmentTracking,
    metrics: SegmentedMetrics,
    sliding_pill: bool,
    tab_semantics: bool,
    selected: bool,
    divider: bool,
    joined: [bool; 2],
    active: bool,
    callback: CallbackWith<usize>,
    selection_pointer: Option<SegmentSelectionPointer>,
    momentary_press: Option<(MomentaryPress, Option<MomentaryPress>)>,
) {
    let choosing = tracking == SegmentTracking::SelectOne;
    let multiple = tracking == SegmentTracking::SelectAny;
    let selection = choosing || multiple;
    let next = Action {
        index,
        enabled: item.enabled,
        callback,
    };
    let action = remember(|| next);
    if action.get() != next {
        action.set(next);
    }
    let activate = Callback::new(move || {
        let action = action.get();
        if action.enabled {
            action.callback.call(action.index);
        }
    });
    let requester = remember(FocusRequester::new).get();
    let (interaction, held) = if let Some((current, _)) = momentary_press {
        (current.pointer, current.keyboard)
    } else {
        (remember(InteractionState::new), remember(|| false))
    };
    if !item.enabled {
        if held.get() {
            held.set(false);
        }
    } else if held.get() && !requester.is_focused() {
        held.set(false);
    }
    let theme = match use_context::<CupertinoTheme>() {
        Some(inherited) => inherited.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(inherited) => inherited.get(),
        None => CupertinoIdiom::default(),
    };
    let dark = theme.appearance == Appearance::Dark;
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    let pointed = selection_pointer
        .and_then(|(press, _)| press.with(|press| press.and_then(|press| press.target)));
    let pointer_pressed = if selection {
        pointed == Some(index)
    } else {
        interaction.with(|state| state.is_pressed() && state.is_hovered())
    };
    let pressed = item.enabled && active && (held.get() || pointer_pressed);
    let target = if selection && selected { 1.0 } else { 0.0 };
    let shown = remember(|| Eased::new(target, SELECTION));
    launch(selected, animate_to(shown, target));
    let progress = shown.with(Eased::value);
    let color_for = |selected: bool| {
        if metrics.capsule {
            if selected {
                if sliding_pill {
                    return Color::TRANSPARENT;
                }
                let pill_base = if dark {
                    if pressed {
                        srgb(118, 118, 125)
                    } else {
                        srgb(105, 105, 111)
                    }
                } else if pressed {
                    srgb(0xF2, 0xF2, 0xF7)
                } else {
                    Color::WHITE
                };
                if !item.enabled {
                    pill_base.with_alpha(0.55)
                } else if !active {
                    pill_base.with_alpha(0.75)
                } else {
                    pill_base
                }
            } else if pressed && !sliding_pill {
                tint.with_alpha(if dark { 0.12 } else { 0.08 })
            } else {
                Color::TRANSPARENT
            }
        } else if selected && active {
            match (theme.appearance, item.enabled, pressed) {
                (Appearance::Light, false, _) => Color::from_rgb(0.05448, 0.29614, 0.85499),
                (Appearance::Dark, false, _) => Color::from_rgb(0.006995, 0.13563, 0.52712),
                (Appearance::Light, true, false) => Color::from_rgb(0.0, 0.18448, 0.94731),
                (Appearance::Light, true, true) => Color::from_rgb(0.0, 0.14703, 0.75294),
                (Appearance::Dark, true, false) => Color::from_rgb(0.001821, 0.20508, 1.0),
                (Appearance::Dark, true, true) => Color::from_rgb(0.012983, 0.25415, 1.0),
            }
        } else if selected {
            tint.with_alpha(if !item.enabled {
                0.0625
            } else if pressed {
                0.20
            } else {
                0.125
            })
        } else if pressed {
            tint.with_alpha(if dark { 0.165 } else { 0.16 })
        } else {
            Color::TRANSPARENT
        }
    };
    let ink_for = |selected: bool| {
        if metrics.capsule {
            if !item.enabled {
                theme.tertiary_label_color()
            } else if selected {
                if dark { Color::WHITE } else { Color::BLACK }
            } else {
                theme.primary_label_color(idiom)
            }
        } else if selected && active {
            // Dimming the white ink keeps the same raster mask as the enabled label.
            Color::WHITE.with_alpha(if item.enabled { 1.0 } else { 0.5 })
        } else if item.enabled {
            theme.label_color()
        } else {
            tint.with_alpha(if dark { 0.25 } else { 0.26 })
        }
    };
    let (color, ink) = if selection {
        (
            mix(color_for(false), color_for(true), progress),
            mix(ink_for(false), ink_for(true), progress),
        )
    } else {
        (color_for(false), ink_for(false))
    };
    let item_role = if tab_semantics {
        Role::Tab
    } else if choosing {
        Role::RadioButton
    } else {
        Role::Button
    };
    let mut modifier = if let Some((_, bounds)) = selection_pointer {
        let mut modifier = Modifier::new()
            .on_globally_positioned_precise(move |rect| {
                bounds.with_mut(|bounds| {
                    if bounds.len() <= index {
                        bounds.resize(index + 1, None);
                    }
                    bounds[index] = Some(rect);
                });
            })
            .clear_and_set_semantics(SemanticsArgs {
                role: Some(item_role),
                label: Some(item.label.clone()),
                disabled: !item.enabled,
                focusable: item.enabled,
                ..Default::default()
            });
        if item.enabled {
            modifier = modifier.focusable().focus_requester(requester);
        }
        modifier
    } else {
        Modifier::new().clickable(ClickableArgs {
            enabled: item.enabled,
            on_click: activate,
            role: Some(Role::Button),
            label: Some(item.label.clone()),
            focus_requester: Some(requester),
            interaction_state: Some(interaction),
            keyboard_activation: false,
            tap_config: TapGestureConfig {
                slop_px: f32::INFINITY,
                cancel_on_exit: false,
                ..Default::default()
            },
            ..Default::default()
        })
    };
    if item.enabled && choosing {
        modifier = modifier.preferred_tab_stop(selected);
    }
    let pressing_neighbor = active
        && momentary_press
            .is_some_and(|(_, previous)| previous.is_some_and(MomentaryPress::is_visible));
    let divider_color = if metrics.capsule {
        None
    } else if joined[0] {
        Some(if active {
            match theme.appearance {
                Appearance::Light => Color::from_rgb(0.0, 0.10224, 0.73791),
                Appearance::Dark => Color::from_rgb(0.01444, 0.32314, 1.0),
            }
        } else {
            tint.with_alpha(if item.enabled { 0.42 } else { 0.41 })
        })
    } else if divider
        && !pressing_neighbor
        && !(momentary_press.is_some() && pressed)
        && !(selection
            && (pressed
                || if choosing {
                    pointed == index.checked_add(1)
                } else {
                    pointed
                        .zip(index.checked_sub(1))
                        .is_some_and(|(pointed, previous)| pointed == previous)
                }))
    {
        Some(tint.with_alpha(0.25))
    } else {
        None
    };
    let semantics_activate = if selection && item.enabled {
        if choosing {
            Some(Callback::new(move || {
                requester.request_focus();
                activate.call();
            }))
        } else {
            Some(activate)
        }
    } else {
        None
    };
    modifier = modifier
        .push_keyboard_input(ChoiceKeyboard {
            enabled: item.enabled,
            held,
            activate,
        })
        .push_semantics(SegmentSemantics {
            selected: (tracking != SegmentTracking::Momentary).then_some(selected),
            tab_semantics: tab_semantics && tracking != SegmentTracking::Momentary,
            activate: semantics_activate,
        })
        .hover_cursor_icon(CursorIcon::Default)
        .height(Dp(metrics.height))
        .push_draw(SegmentFill {
            color,
            divider: divider_color,
            joined,
            accent: selection && selected,
            trailing_divider: choosing,
            radius: Dp(metrics.track_radius),
            accent_radius: Dp(metrics.accent_radius),
            pill_inset: Dp(metrics.pill_inset),
            shadow_alpha: if metrics.capsule && selection && !sliding_pill {
                progress
            } else {
                0.0
            },
        });
    let focused = item.enabled && active && requester.is_focus_visible();
    let ring = remember(|| Eased::new(0.0, FOCUS_RING));
    launch(focused, focus_ring(ring, focused));
    let ring = if focused {
        ring.with(Eased::value)
    } else {
        0.0
    };
    if ring > 0.0 {
        let focus_radius = if metrics.capsule {
            Dp(metrics.track_radius + 3.0)
        } else {
            Dp(metrics.track_radius + if selection { 3.75 } else { 3.0 })
        };
        modifier = modifier.push_draw(SegmentFocusRing {
            appearance: theme.appearance,
            radius: focus_radius,
            fade: ring,
        });
    }
    let font_weight = if metrics.capsule && selection && selected {
        600
    } else if metrics.capsule {
        500
    } else {
        400
    };
    layout(SegmentLayout {
        padding_x: Dp(metrics.padding_x),
    })
    .modifier(modifier)
    .child(move || {
        text(item.label.clone())
            .style(TextStyle {
                font_size: Dp(metrics.font_size),
                line_height: Dp(metrics.line_height),
                font_weight,
                ..Default::default()
            })
            .color(ink)
            .single_line(true)
            .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                hidden: true,
                ..Default::default()
            }));
    });
}

#[tessera]
fn segments_container(height: Dp, modifier: Modifier, content: RenderSlot) {
    layout(SegmentsLayout { height })
        .modifier(modifier)
        .child(content);
}

/// The segmented style of [`picker`](super::picker::picker).
#[tessera]
pub(super) fn segmented_control(
    segments: Vec<Segment>,
    tracking: Option<SegmentTracking>,
    selected: Option<usize>,
    selected_indices: Option<Vec<usize>>,
    on_select: Option<CallbackWith<usize>>,
    control_size: Option<ControlSize>,
    tab_semantics: Option<bool>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let tracking = tracking.unwrap_or_default();
    let choosing = tracking == SegmentTracking::SelectOne;
    let multiple = tracking == SegmentTracking::SelectAny;
    let tabs = tab_semantics.unwrap_or(false) && tracking != SegmentTracking::Momentary;
    let selected_indices = selected_indices.unwrap_or_default();
    let enabled = enabled.unwrap_or(true);
    let active = window_active.unwrap_or(true);
    let callback = match on_select {
        Some(callback) => callback,
        None => CallbackWith::default_value(),
    };
    let theme = match use_context::<CupertinoTheme>() {
        Some(inherited) => inherited.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(inherited) => inherited.get(),
        None => CupertinoIdiom::default(),
    };
    let metrics = segmented_metrics(idiom, control_size.unwrap_or_default());
    let dark = theme.appearance == Appearance::Dark;
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    let track_color = if metrics.capsule {
        theme.tertiary_system_fill()
    } else {
        tint.with_alpha(0.075)
    };
    let container_role = if tabs {
        Role::TabList
    } else if choosing {
        Role::RadioGroup
    } else {
        Role::Group
    };
    let mut modifier = modifier
        .unwrap_or_default()
        .height(Dp(metrics.height))
        .focus_group(None)
        .focus_traversal_policy(
            FocusTraversalPolicy::horizontal()
                .single_tab_stop(true)
                .wrap(choosing),
        )
        .semantics(SemanticsArgs {
            role: Some(container_role),
            label: accessibility_label,
            description: accessibility_description,
            disabled: !enabled,
            ..Default::default()
        });
    let track_fill = SegmentFill {
        color: track_color,
        divider: None,
        joined: [false; 2],
        accent: false,
        trailing_divider: false,
        radius: Dp(metrics.track_radius),
        accent_radius: Dp(metrics.accent_radius),
        pill_inset: Dp::ZERO,
        shadow_alpha: 0.0,
    };
    let selection_pointer = if choosing || multiple {
        let press = remember_with_key((segments.clone(), enabled), || None);
        let bounds = remember(Vec::new);
        modifier = modifier.push_pointer_input(SelectionPointer {
            press,
            bounds,
            enabled: segments
                .iter()
                .map(|item| enabled && item.enabled)
                .collect(),
            choosing,
            activate: callback,
        });
        Some((press, bounds))
    } else {
        None
    };
    let segment_count = segments.len();
    let sliding_pill = metrics.capsule && choosing && segment_count > 0;
    let pointed_press = selection_pointer.and_then(|(press, _)| press.get());
    let pointed = pointed_press.and_then(|press| press.target);
    let active_scrub = if sliding_pill && enabled && active {
        pointed_press.and_then(|press| {
            if press.target.is_some() {
                press
                    .scrub
                    .or_else(|| press.target.map(|index| index as f32))
            } else {
                None
            }
        })
    } else {
        None
    };
    let pill_target = active_scrub.or_else(|| {
        selected
            .filter(|&index| index < segment_count)
            .map(|index| index as f32)
    });
    let pill_held = sliding_pill && enabled && active && pointed.is_some();
    let pill_motion = remember(|| CapsulePillMotion::new(pill_target));
    launch(
        (sliding_pill, pill_held, pill_target.map(f32::to_bits)),
        animate_to(
            pill_motion,
            CapsulePillTarget {
                position: pill_target,
                scrubbing: pill_held,
            },
        ),
    );
    let lens_lift = remember(|| LensLiftMotion::new(pill_held));
    launch(pill_held, animate_to(lens_lift, pill_held));
    let mut sliding_overlay = None;
    let mut sliding_pill_draw = None;
    if sliding_pill {
        let (position, presence, flight_lift, stretch) =
            pill_motion.with(|m| (m.position(), m.presence(), m.flight_lift(), m.stretch()));
        let press_lift = lens_lift.with(LensLiftMotion::value);
        let press_lift_scale = lens_lift.with(LensLiftMotion::scale_value);
        let lift = press_lift.max(flight_lift.clamp(0.0, 1.0));
        let lift_scale = press_lift_scale.max(flight_lift);
        let spec = FloatingLensSpec {
            position,
            lift,
            lift_scale,
            stretch,
            count: segment_count,
            grow_w: CAPSULE_LENS_GROW_W,
            grow_h: CAPSULE_LENS_GROW_H,
            stretch_w: CAPSULE_LENS_STRETCH_W,
            stretch_h: CAPSULE_LENS_STRETCH_H,
            edge_overhang: CAPSULE_LENS_EDGE_OVERHANG,
            inset: metrics.pill_inset as f32,
        };
        let reduce_transparency = super::glass::resolve_glass_treatment(
            use_context::<super::theme::LiquidGlassPreference>().map(|pref| pref.get()),
        )
        .reduce_transparency;
        if presence > 0.0 {
            let mut pill_color = if dark {
                srgb(105, 105, 111)
            } else {
                Color::WHITE
            };
            let selected_enabled = selected
                .and_then(|index| segments.get(index))
                .is_some_and(|item| enabled && item.enabled);
            if !selected_enabled {
                pill_color = pill_color.with_alpha(0.55);
            } else if !active {
                pill_color = pill_color.with_alpha(0.75);
            }
            sliding_pill_draw = Some(SlidingCapsulePillDraw {
                color: pill_color,
                radius: Dp(metrics.accent_radius),
                pill_inset: Dp(metrics.pill_inset),
                spec,
                presence,
                reduce_transparency,
            });
        }
        let lens_opacity = if !reduce_transparency && presence > 0.0 && lift > 0.001 {
            Some((lift * presence).clamp(0.0, 1.0))
        } else {
            None
        };
        sliding_overlay = Some((spec, lens_opacity));
    }
    let mut momentary_presses = Vec::new();
    if tracking == SegmentTracking::Momentary {
        for index in 0..segment_count {
            momentary_presses.push(key(index, || MomentaryPress {
                pointer: remember(InteractionState::new),
                keyboard: remember(|| false),
            }));
        }
    }
    let segments_slot = RenderSlot::new(move || {
        let is_selected = |index| match tracking {
            SegmentTracking::SelectOne => selected == Some(index),
            SegmentTracking::SelectAny => selected_indices.contains(&index),
            SegmentTracking::Momentary => false,
        };
        for (index, mut item) in segments.clone().into_iter().enumerate() {
            item.enabled &= enabled;
            let selected = is_selected(index);
            let divider = if metrics.capsule {
                false
            } else if choosing {
                index + 1 < segment_count && !is_selected(index + 1) && !selected
            } else {
                index > 0 && !is_selected(index - 1) && !selected
            };
            let joined = if multiple && selected {
                [
                    index > 0 && is_selected(index - 1),
                    index + 1 < segment_count && is_selected(index + 1),
                ]
            } else {
                [false; 2]
            };
            let momentary_press = momentary_presses.get(index).copied().map(|current| {
                let previous = index
                    .checked_sub(1)
                    .and_then(|previous| momentary_presses.get(previous).copied());
                (current, previous)
            });
            key((index, tracking), move || {
                segment_item(
                    index,
                    item,
                    tracking,
                    metrics,
                    sliding_pill,
                    tabs,
                    selected,
                    divider,
                    joined,
                    active,
                    callback,
                )
                .selection_pointer_optional(selection_pointer)
                .momentary_press_optional(momentary_press);
            });
        }
    });
    if let Some((spec, lens_opacity)) = sliding_overlay {
        let mut inner_modifier = Modifier::new().push_draw(track_fill);
        if let Some(pill_draw) = sliding_pill_draw {
            inner_modifier = inner_modifier.push_draw(pill_draw);
        }
        layout(FloatingLensOverlayLayout { spec })
            .modifier(modifier)
            .child(move || {
                segments_container(Dp(metrics.height), inner_modifier.clone(), segments_slot);
                if let Some(opacity) = lens_opacity {
                    floating_lens_overlay(opacity)
                        .optics(LiquidLensOptics::capsule_control(dark, opacity));
                }
            });
    } else {
        layout(SegmentsLayout {
            height: Dp(metrics.height),
        })
        .modifier(modifier.push_draw(track_fill))
        .child(segments_slot);
    }
}
