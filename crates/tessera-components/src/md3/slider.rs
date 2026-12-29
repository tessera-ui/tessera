//! An interactive slider component for selecting a value in a range.
//!
//! ## Usage
//!
//! Use to allow users to select a value from a continuous range.
use tessera_foundation::{
    modifier::{InteractionState, InteractionVisualState},
    pointer_gestures::{DragGestureConfig, detect_drag_gestures},
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, CallbackWith, Color,
    ComputedData, Constraint, Dp, FocusProperties, FocusRequester, LayoutResult, MeasurementError,
    Modifier, PointerInput, PointerInputModifierNode, Px, PxPosition, SemanticsModifierNode, State,
    accesskit::{Action, Role},
    launch,
    layout::{MeasureScope, Stack, layout},
    modifier::{CursorModifierExt as _, FocusModifierExt as _, ModifierCapabilityExt as _},
    remember, tessera,
    time::Instant,
    use_context,
};

use crate::{
    animation::{
        Motion, animate_to,
        material_motion::{Scalar, Spec},
    },
    image_vector::TintMode,
    md3::{
        icon::icon,
        theme::{MaterialAlpha, MaterialColorScheme, MaterialTheme},
    },
    painter::Painter,
    res::I18N,
};

use axis::{SliderAxis, SliderMeasureScope};
use indicator::ValueIndicator;
use interaction::{
    RangeSliderHandleWidths, RangeSliderInteraction, SliderKeyboardModel,
    SliderKeyboardModifierNode, apply_range_slider_semantics, apply_slider_semantics,
    handle_range_slider_state, handle_slider_state, snap_fraction,
};
use layout::{
    CenteredSliderLayout, RangeSliderLayout, SliderLayout, fallback_component_width,
    range_slider_layout, resolve_component_width, slider_layout_with_handle_width,
};
use render::{
    active_segment, inactive_segment, slider_handle, slider_tick, split_tracks, stop_indicator,
};

pub use indicator::SliderValueIndicatorVisibility;

mod axis;
mod indicator;
mod interaction;
mod layout;
#[cfg(test)]
mod orientation_tests;
mod render;

const ACCESSIBILITY_STEP: f32 = 0.05;
const MIN_TOUCH_TARGET: Dp = Dp(40.0);
const HANDLE_GAP: Dp = Dp(6.0);
const STOP_INDICATOR_DIAMETER: Dp = Dp(4.0);

#[derive(Clone, Copy, PartialEq)]
struct SliderScalarMotion {
    scalar: Scalar,
    target: f64,
    spec: Spec,
}

impl SliderScalarMotion {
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

    fn value(&self) -> f64 {
        self.scalar.value
    }
}

impl Motion for SliderScalarMotion {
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
struct SliderValueSource {
    direct_drag: State<bool>,
    pending_smooth: State<bool>,
}

/// The physical axis used by a slider.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SliderOrientation {
    /// Values increase from left to right unless the direction is reversed.
    #[default]
    Horizontal,
    /// Values increase from top to bottom unless the direction is reversed.
    Vertical,
}

fn default_value_label(value: f32) -> String {
    format!("{:.0}", (value * 100.0).round())
}

fn tick_fractions(steps: usize) -> Vec<f32> {
    if steps == 0 {
        return Vec::new();
    }
    let denom = steps as f32 + 1.0;
    (0..=steps + 1).map(|i| i as f32 / denom).collect()
}

#[derive(Clone, PartialEq)]
struct RangeThumbAccessibility {
    axis: SliderAxis,
    key: &'static str,
    label: Option<String>,
    description: Option<String>,
    fallback_description: String,
    steps: usize,
    disabled: bool,
    value: f32,
    min: f32,
    max: f32,
    value_label: Option<String>,
    keyboard_model: SliderKeyboardModel,
    space_held: State<bool>,
    on_change: CallbackWith<f32>,
}

#[derive(Clone)]
struct RangeSliderThumbProps {
    thumb_layout: SliderLayout,
    handle_width: Px,
    colors: SliderColors,
    focus: FocusRequester,
    accessibility: RangeThumbAccessibility,
}

fn range_thumb_label(args: &RangeSliderConfig, start: bool) -> String {
    let override_label = if start {
        &args.start_accessibility_label
    } else {
        &args.end_accessibility_label
    };
    if let Some(label) = override_label {
        return label.clone();
    }
    let edge = I18N.text(if start { "md3-start" } else { "md3-end" });
    match &args.accessibility_label {
        Some(label) => I18N.format(
            "md3-range-labeled-thumb",
            [("label", label.as_str().into()), ("edge", edge.into())],
        ),
        None => I18N.format("md3-range-thumb", [("edge", edge.into())]),
    }
}

fn apply_range_thumb_semantics(
    accessibility: &mut AccessibilityNode,
    action_handler: &mut Option<AccessibilityActionHandler>,
    args: &RangeThumbAccessibility,
) {
    accessibility.role = Some(Role::Slider);
    accessibility.orientation = Some(args.axis.accessibility_orientation());
    accessibility.key = Some(args.key.to_string());
    accessibility.label = args.label.clone();
    accessibility.description = Some(
        args.description
            .as_ref()
            .map(|description| format!("{description} ({})", args.fallback_description))
            .unwrap_or_else(|| args.fallback_description.to_string()),
    );
    accessibility.numeric_value = Some(args.value as f64);
    accessibility.value = args.value_label.clone();
    accessibility.min_numeric_value = Some(args.min as f64);
    accessibility.max_numeric_value = Some(args.max as f64);
    accessibility.focusable = !args.disabled;
    accessibility.disabled = args.disabled;
    accessibility.actions.clear();

    if args.disabled {
        *action_handler = None;
        return;
    }

    accessibility.actions.push(Action::Increment);
    accessibility.actions.push(Action::Decrement);

    let delta = if args.steps == 0 {
        ACCESSIBILITY_STEP
    } else {
        1.0 / (args.steps as f32 + 1.0)
    };
    let value = args.value;
    let min = args.min;
    let max = args.max;
    let steps = args.steps;
    let on_change = args.on_change;
    *action_handler = Some(Box::new(move |action| {
        let next = match action {
            Action::Increment => value + delta,
            Action::Decrement => value - delta,
            _ => return,
        };
        let next = snap_fraction(next, steps).clamp(min, max);
        if (next - value).abs() > f32::EPSILON {
            on_change.call(next);
        }
    }));
}

#[tessera]
fn range_slider_thumb(
    thumb_layout: Option<SliderLayout>,
    handle_width: Option<Px>,
    colors: Option<SliderColors>,
    focus: Option<FocusRequester>,
    accessibility: Option<RangeThumbAccessibility>,
    indicator: Option<ValueIndicator>,
) {
    let thumb_layout = thumb_layout.expect("range_slider_thumb requires thumb layout to be set");
    let handle_width = handle_width.unwrap_or(Px::ZERO);
    let colors = colors.expect("range_slider_thumb requires colors to be set");
    let focus = focus.expect("range_slider_thumb requires focus to be set");
    let accessibility = accessibility.expect("range_slider_thumb requires accessibility to be set");
    let modifier = apply_range_thumb_pointer_modifier(
        Modifier::new()
            .focus_requester(focus)
            .focusable()
            .focus_properties(
                FocusProperties::new()
                    .can_focus(!accessibility.disabled)
                    .can_request_focus(!accessibility.disabled),
            ),
        accessibility,
    );

    layout(Stack).modifier(modifier).child(move || {
        slider_handle()
            .layout(thumb_layout)
            .width(handle_width)
            .colors(colors)
            .focused(focus.is_focus_visible())
            .indicator_optional(indicator.clone());
    });
}

#[derive(Clone)]
struct FocusTargetModifier {
    requester: FocusRequester,
    disabled: bool,
}

impl FocusTargetModifier {
    fn build(self) -> Modifier {
        Modifier::new()
            .focus_requester(self.requester)
            .focusable()
            .focus_properties(
                FocusProperties::new()
                    .can_focus(!self.disabled)
                    .can_request_focus(!self.disabled),
            )
    }
}

struct RangeSliderThumbSemanticsModifierNode {
    accessibility: RangeThumbAccessibility,
}

impl SemanticsModifierNode for RangeSliderThumbSemanticsModifierNode {
    fn apply(
        &self,
        accessibility: &mut AccessibilityNode,
        action_handler: &mut Option<AccessibilityActionHandler>,
    ) {
        apply_range_thumb_semantics(accessibility, action_handler, &self.accessibility);
    }
}

fn apply_range_thumb_pointer_modifier(
    base: Modifier,
    accessibility: RangeThumbAccessibility,
) -> Modifier {
    base.push_keyboard_input(SliderKeyboardModifierNode {
        axis: accessibility.axis,
        model: accessibility.keyboard_model,
        steps: accessibility.steps,
        disabled: accessibility.disabled,
        space_held: accessibility.space_held,
        on_change: accessibility.on_change,
    })
    .push_semantics(RangeSliderThumbSemanticsModifierNode { accessibility })
}

#[derive(Clone)]
struct SliderPointerModifierNode {
    controller: State<SliderController>,
    args: State<SliderConfig>,
    value_source: SliderValueSource,
}

impl PointerInputModifierNode for SliderPointerModifierNode {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        self.apply(
            input.cursor_position_rel,
            input.computed_data,
            false,
            false,
            false,
        );
    }
}

impl SliderPointerModifierNode {
    fn apply(
        &self,
        cursor: Option<PxPosition>,
        size: ComputedData,
        pressed: bool,
        dragged: bool,
        released: bool,
    ) {
        let args = self.args.get();
        if pressed || dragged {
            if dragged && args.steps == 0 {
                self.value_source.direct_drag.set(true);
                self.value_source.pending_smooth.set(false);
            } else {
                self.value_source.direct_drag.set(false);
                self.value_source.pending_smooth.set(true);
            }
        }
        let visual = self
            .controller
            .with(|controller| controller.visual_state(&args));
        let base_handle_width = args.thumb_diameter.to_px();
        let pressed_handle_width = Px((base_handle_width.0 / 2).max(1));
        let handle_width = if visual.is_dragged() || visual.is_pressed() || visual.is_focused() {
            pressed_handle_width
        } else {
            base_handle_width
        };
        let resolved_layout =
            slider_layout_with_handle_width(&args, args.axis.main_length(size), handle_width);
        handle_slider_state(
            cursor,
            size,
            self.controller,
            &args,
            &resolved_layout,
            pressed,
            dragged,
            released,
        );
        if released {
            self.value_source.direct_drag.set(false);
        }
    }

    async fn detect(self, mut scope: tessera_ui::PointerInputScope) {
        if self.args.with(|args| args.disabled) {
            return;
        }
        detect_drag_gestures(
            &mut scope,
            DragGestureConfig {
                slop_px: 0.0,
                ..Default::default()
            },
            |down| {
                self.apply(
                    down.local_position,
                    ComputedData {
                        width: down.size.width,
                        height: down.size.height,
                    },
                    true,
                    false,
                    false,
                )
            },
            |event, _, _| {
                self.apply(
                    event.cursor_position,
                    ComputedData {
                        width: event.size.width,
                        height: event.size.height,
                    },
                    false,
                    true,
                    false,
                )
            },
            |event, _| {
                self.apply(
                    event.cursor_position,
                    ComputedData {
                        width: event.size.width,
                        height: event.size.height,
                    },
                    false,
                    false,
                    true,
                )
            },
            || {
                if self.controller.is_alive() {
                    self.controller.with_mut(|state| state.is_dragging = false);
                }
                if self.value_source.direct_drag.is_alive() {
                    self.value_source.direct_drag.set(false);
                }
            },
        )
        .await;
    }
}

struct SliderPointerBuild {
    controller: State<SliderController>,
    args: SliderConfig,
    value_source: SliderValueSource,
}

impl tessera_ui::BuildModifierNode for SliderPointerBuild {
    fn materialize(&self, context: &mut tessera_ui::ModifierBuildContext) -> Option<Modifier> {
        let args = context.state(|| self.args.clone());
        if args.with(|current| current != &self.args) {
            args.set(self.args.clone());
        }
        let node = SliderPointerModifierNode {
            controller: self.controller,
            args,
            value_source: self.value_source,
        };
        Some(
            Modifier::new()
                .push_pointer_input(node.clone())
                .pointer_input(
                    (self.controller, self.args.disabled, self.args.axis),
                    move |scope| node.clone().detect(scope),
                ),
        )
    }
}

struct SliderSemanticsModifierNode {
    args: SliderConfig,
    clamped_value: f32,
}

impl SemanticsModifierNode for SliderSemanticsModifierNode {
    fn apply(
        &self,
        accessibility: &mut AccessibilityNode,
        action_handler: &mut Option<AccessibilityActionHandler>,
    ) {
        apply_slider_semantics(
            accessibility,
            action_handler,
            &self.args,
            self.clamped_value,
            &self.args.on_change,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_slider_pointer_modifier(
    base: Modifier,
    controller: State<SliderController>,
    args: SliderConfig,
    clamped_value: f32,
    keyboard_value: State<f32>,
    space_held: State<bool>,
    value_source: SliderValueSource,
    interactive_on_change: CallbackWith<f32>,
) -> Modifier {
    let modifier = if !args.disabled {
        base.hover_cursor_icon(tessera_ui::winit::window::CursorIcon::Pointer)
    } else {
        base
    };
    let mut semantics_args = args.clone();
    semantics_args.on_change = interactive_on_change;
    modifier
        .push_keyboard_input(SliderKeyboardModifierNode {
            axis: args.axis,
            model: SliderKeyboardModel::Single(keyboard_value),
            steps: args.steps,
            disabled: args.disabled,
            space_held,
            on_change: interactive_on_change,
        })
        .push_semantics(SliderSemanticsModifierNode {
            args: semantics_args,
            clamped_value,
        })
        .push_build(SliderPointerBuild {
            controller,
            args,
            value_source,
        })
}

#[derive(Clone)]
struct RangeSliderPointerModifierNode {
    state: State<RangeSliderInteraction>,
    args: State<RangeSliderConfig>,
    start_source: SliderValueSource,
    end_source: SliderValueSource,
}

impl PointerInputModifierNode for RangeSliderPointerModifierNode {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        self.apply(
            input.cursor_position_rel,
            input.computed_data,
            false,
            false,
            false,
        );
    }
}

impl RangeSliderPointerModifierNode {
    fn apply(
        &self,
        cursor: Option<PxPosition>,
        size: ComputedData,
        pressed: bool,
        dragged: bool,
        released: bool,
    ) {
        let args = self.args.get();
        if pressed || dragged {
            let direct = dragged && args.steps == 0;
            for source in [self.start_source, self.end_source] {
                source.direct_drag.set(direct);
                source.pending_smooth.set(!direct);
            }
        }
        let resolved_layout = range_slider_layout(&args, args.axis.main_length(size));
        let base_handle_width = args.thumb_diameter.to_px();
        let pressed_handle_width = Px((base_handle_width.0 / 2).max(1));
        let (start_interacting, end_interacting) = self.state.with(|state| {
            (
                state.is_dragging_start || state.focus_start.is_focused(),
                state.is_dragging_end || state.focus_end.is_focused(),
            )
        });
        let start_handle_width = if start_interacting {
            pressed_handle_width
        } else {
            base_handle_width
        };
        let end_handle_width = if end_interacting {
            pressed_handle_width
        } else {
            base_handle_width
        };
        handle_range_slider_state(
            cursor,
            size,
            &self.state,
            &args,
            &resolved_layout.base,
            RangeSliderHandleWidths {
                start: start_handle_width,
                end: end_handle_width,
            },
            pressed,
            dragged,
            released,
        );
        if released {
            self.start_source.direct_drag.set(false);
            self.end_source.direct_drag.set(false);
        }
    }

    async fn detect(self, mut scope: tessera_ui::PointerInputScope) {
        if self.args.with(|args| args.disabled) {
            return;
        }
        detect_drag_gestures(
            &mut scope,
            DragGestureConfig {
                slop_px: 0.0,
                ..Default::default()
            },
            |down| {
                self.apply(
                    down.local_position,
                    ComputedData {
                        width: down.size.width,
                        height: down.size.height,
                    },
                    true,
                    false,
                    false,
                )
            },
            |event, _, _| {
                self.apply(
                    event.cursor_position,
                    ComputedData {
                        width: event.size.width,
                        height: event.size.height,
                    },
                    false,
                    true,
                    false,
                )
            },
            |event, _| {
                self.apply(
                    event.cursor_position,
                    ComputedData {
                        width: event.size.width,
                        height: event.size.height,
                    },
                    false,
                    false,
                    true,
                )
            },
            || {
                if self.state.is_alive() {
                    self.state.with_mut(|state| state.cancel_drag());
                }
                if self.start_source.direct_drag.is_alive() {
                    self.start_source.direct_drag.set(false);
                }
                if self.end_source.direct_drag.is_alive() {
                    self.end_source.direct_drag.set(false);
                }
            },
        )
        .await;
    }
}

struct RangeSliderPointerBuild {
    state: State<RangeSliderInteraction>,
    args: RangeSliderConfig,
    start_source: SliderValueSource,
    end_source: SliderValueSource,
}

impl tessera_ui::BuildModifierNode for RangeSliderPointerBuild {
    fn materialize(&self, context: &mut tessera_ui::ModifierBuildContext) -> Option<Modifier> {
        let args = context.state(|| self.args.clone());
        if args.with(|current| current != &self.args) {
            args.set(self.args.clone());
        }
        let node = RangeSliderPointerModifierNode {
            state: self.state,
            args,
            start_source: self.start_source,
            end_source: self.end_source,
        };
        Some(
            Modifier::new()
                .push_pointer_input(node.clone())
                .pointer_input(
                    (self.state, self.args.disabled, self.args.axis),
                    move |scope| node.clone().detect(scope),
                ),
        )
    }
}

struct RangeSliderSemanticsModifierNode {
    args: RangeSliderConfig,
    start_value: f32,
    end_value: f32,
}

impl SemanticsModifierNode for RangeSliderSemanticsModifierNode {
    fn apply(
        &self,
        accessibility: &mut AccessibilityNode,
        action_handler: &mut Option<AccessibilityActionHandler>,
    ) {
        apply_range_slider_semantics(
            accessibility,
            &self.args,
            self.start_value,
            self.end_value,
            &self.args.on_change,
        );
        *action_handler = None;
    }
}

fn apply_range_slider_pointer_modifier(
    base: Modifier,
    state: State<RangeSliderInteraction>,
    args: RangeSliderConfig,
    start_value: f32,
    end_value: f32,
    start_source: SliderValueSource,
    end_source: SliderValueSource,
) -> Modifier {
    let modifier = if !args.disabled {
        base.hover_cursor_icon(tessera_ui::winit::window::CursorIcon::Pointer)
    } else {
        base
    };
    modifier
        .push_semantics(RangeSliderSemanticsModifierNode {
            args: args.clone(),
            start_value,
            end_value,
        })
        .push_build(RangeSliderPointerBuild {
            state,
            args,
            start_source,
            end_source,
        })
}

struct RangeSliderMeasureArgs {
    start: f32,
    end: f32,
    start_handle_width: Px,
    end_handle_width: Px,
    steps: usize,
}

#[derive(Clone)]
struct Slider {
    args: SliderConfig,
    clamped_value: f32,
    handle_width: Px,
    has_inset_icon: bool,
}

impl PartialEq for Slider {
    fn eq(&self, other: &Self) -> bool {
        self.args.size == other.args.size
            && self.args.axis == other.args.axis
            && self.args.show_stop_indicator == other.args.show_stop_indicator
            && self.args.steps == other.args.steps
            && self.clamped_value == other.clamped_value
            && self.handle_width == other.handle_width
            && self.has_inset_icon == other.has_inset_icon
    }
}

impl tessera_ui::LayoutPolicy for Slider {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let component_width = resolve_component_width(&self.args, input.parent_constraint());
        let resolved_layout =
            slider_layout_with_handle_width(&self.args, component_width, self.handle_width);
        let mut scope = SliderMeasureScope::new(input, self.args.axis);
        let result = measure_slider(
            &mut scope,
            resolved_layout,
            self.clamped_value,
            self.has_inset_icon && resolved_layout.icon_size.is_some(),
            self.handle_width,
            self.args.steps,
        )?;
        Ok(scope.finish(result))
    }
}

#[derive(Clone)]
struct CenteredSlider {
    args: SliderConfig,
    clamped_value: f32,
    handle_width: Px,
}

impl PartialEq for CenteredSlider {
    fn eq(&self, other: &Self) -> bool {
        self.args.size == other.args.size
            && self.args.axis == other.args.axis
            && self.args.show_stop_indicator == other.args.show_stop_indicator
            && self.args.steps == other.args.steps
            && self.clamped_value == other.clamped_value
            && self.handle_width == other.handle_width
    }
}

impl tessera_ui::LayoutPolicy for CenteredSlider {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let component_width = resolve_component_width(&self.args, input.parent_constraint());
        let resolved_layout = CenteredSliderLayout {
            base: slider_layout_with_handle_width(&self.args, component_width, self.handle_width),
        };
        let mut scope = SliderMeasureScope::new(input, self.args.axis);
        let result = measure_centered_slider(
            &mut scope,
            resolved_layout,
            self.clamped_value,
            self.handle_width,
            self.args.steps,
        )?;
        Ok(scope.finish(result))
    }
}

#[derive(Clone)]
struct RangeSlider {
    args: RangeSliderConfig,
    slider: SliderConfig,
    start: f32,
    end: f32,
    start_handle_width: Px,
    end_handle_width: Px,
}

impl PartialEq for RangeSlider {
    fn eq(&self, other: &Self) -> bool {
        self.args.size == other.args.size
            && self.args.axis == other.args.axis
            && self.args.show_stop_indicator == other.args.show_stop_indicator
            && self.args.steps == other.args.steps
            && self.start == other.start
            && self.end == other.end
            && self.start_handle_width == other.start_handle_width
            && self.end_handle_width == other.end_handle_width
    }
}

impl tessera_ui::LayoutPolicy for RangeSlider {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let component_width = resolve_component_width(&self.slider, input.parent_constraint());
        let resolved_layout = range_slider_layout(&self.args, component_width);
        let mut scope = SliderMeasureScope::new(input, self.args.axis);
        let result = measure_range_slider(
            &mut scope,
            resolved_layout,
            RangeSliderMeasureArgs {
                start: self.start,
                end: self.end,
                start_handle_width: self.start_handle_width,
                end_handle_width: self.end_handle_width,
                steps: self.args.steps,
            },
        )?;
        Ok(scope.finish(result))
    }
}

/// Controller for the `slider` component.
pub struct SliderController {
    is_dragging: bool,
    focus: FocusRequester,
    is_hovered: bool,
}

impl SliderController {
    fn visual_state(&self, args: &SliderConfig) -> InteractionState {
        let mut live = InteractionState::new();
        live.set_dragged(self.is_dragging());
        live.set_focused(self.is_focused());
        live.set_hovered(self.is_hovered());
        live.with_presentation(args.presentation_state, !args.disabled)
    }

    /// Creates a new slider controller.
    pub fn new() -> Self {
        Self {
            is_dragging: false,
            focus: FocusRequester::new(),
            is_hovered: false,
        }
    }

    /// Returns whether the slider handle is currently being dragged.
    pub fn is_dragging(&self) -> bool {
        self.is_dragging
    }

    /// Manually sets the dragging flag. Useful for custom gesture integrations.
    pub fn set_dragging(&mut self, dragging: bool) {
        self.is_dragging = dragging;
    }

    /// Requests focus for the slider.
    pub fn request_focus(&mut self) {
        self.focus.request_focus();
    }

    /// Clears focus from the slider if it is currently focused.
    pub fn clear_focus(&mut self) {
        self.focus.clear_focus();
    }

    /// Returns `true` if this slider currently holds focus.
    pub fn is_focused(&self) -> bool {
        self.focus.is_focused()
    }

    /// Returns `true` if the cursor is hovering over this slider.
    pub fn is_hovered(&self) -> bool {
        self.is_hovered
    }
}

impl Default for SliderController {
    fn default() -> Self {
        Self::new()
    }
}

/// Size variants for the slider component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SliderSize {
    /// Extra Small (default).
    #[default]
    ExtraSmall,
    /// Small.
    Small,
    /// Medium.
    Medium,
    /// Large.
    Large,
    /// Extra Large.
    ExtraLarge,
}

/// Arguments for the `slider` component.
#[derive(Clone, PartialEq)]
struct SliderConfig {
    pub presentation_state: Option<InteractionVisualState>,
    pub value_indicator: SliderValueIndicatorVisibility,
    pub value_label: Option<String>,
    axis: SliderAxis,
    /// Modifier chain applied to the slider subtree.
    pub modifier: Modifier,
    /// The current value of the slider, ranging from 0.0 to 1.0.
    pub value: f32,
    /// Callback function triggered when the slider's value changes.
    pub on_change: CallbackWith<f32>,
    /// Size variant of the slider.
    pub size: SliderSize,
    /// The color of the active part of the track (progress fill).
    pub active_track_color: Color,
    /// The color of the inactive part of the track (background).
    pub inactive_track_color: Color,
    /// Foreground for tick marks on the active track.
    pub active_tick_color: Color,
    /// Foreground for inactive tick marks and stop indicators.
    pub inactive_tick_color: Color,
    /// The thickness of the handle indicator.
    pub thumb_diameter: Dp,
    /// Color of the handle indicator.
    pub thumb_color: Color,
    /// Disable interaction.
    pub disabled: bool,
    /// Optional accessibility label read by assistive technologies.
    pub accessibility_label: Option<String>,
    /// Optional accessibility description.
    pub accessibility_description: Option<String>,
    /// Whether to show the stop indicators at the ends of the track.
    pub show_stop_indicator: bool,
    /// Number of discrete steps between 0.0 and 1.0.
    ///
    /// When set to a value greater than 0, the slider value snaps to
    /// `steps + 2` evenly spaced tick positions (including both ends).
    pub steps: usize,
    /// Optional icon content to display at the start of the slider (only for
    /// Medium sizes and above).
    pub inset_icon: Option<Painter>,
    /// Optional external controller for drag and focus state.
    ///
    /// When this is `None`, `slider` and `centered_slider` create and own an
    /// internal controller.
    pub controller: Option<State<SliderController>>,
}

impl Default for SliderConfig {
    fn default() -> Self {
        Self {
            presentation_state: None,
            value_indicator: SliderValueIndicatorVisibility::Hidden,
            value_label: None,
            axis: SliderAxis::default(),
            modifier: Modifier::new(),
            value: 0.0,
            on_change: CallbackWith::default_value(),
            size: SliderSize::default(),
            active_track_color: Color::new(0.0, 0.5, 1.0, 1.0),
            inactive_track_color: Color::new(0.85, 0.9, 0.95, 1.0),
            active_tick_color: Color::WHITE,
            inactive_tick_color: Color::BLACK,
            thumb_diameter: Dp(4.0),
            thumb_color: Color::new(0.0, 0.5, 1.0, 1.0),
            disabled: false,
            accessibility_label: None,
            accessibility_description: None,
            show_stop_indicator: true,
            steps: 0,
            inset_icon: None,
            controller: None,
        }
    }
}
/// Arguments for the `range_slider` component.
#[derive(Clone, PartialEq)]
struct RangeSliderConfig {
    pub value_indicator: SliderValueIndicatorVisibility,
    pub start_value_label: Option<String>,
    pub end_value_label: Option<String>,
    axis: SliderAxis,
    /// Modifier chain applied to the range slider subtree.
    pub modifier: Modifier,
    /// The current range values (start, end), each between 0.0 and 1.0.
    pub value: (f32, f32),

    /// Callback function triggered when the range values change.
    pub on_change: CallbackWith<(f32, f32)>,

    /// Size variant of the slider.
    pub size: SliderSize,

    /// The color of the active part of the track (range fill).
    pub active_track_color: Color,

    /// The color of the inactive part of the track (background).
    pub inactive_track_color: Color,
    /// Foreground for tick marks on the active track.
    pub active_tick_color: Color,
    /// Foreground for inactive tick marks and stop indicators.
    pub inactive_tick_color: Color,

    /// The thickness of the handle indicators.
    pub thumb_diameter: Dp,

    /// Color of the handle indicators.
    pub thumb_color: Color,

    /// Disable interaction.
    pub disabled: bool,
    /// Optional accessibility label.
    pub accessibility_label: Option<String>,
    /// Optional accessibility description.
    pub accessibility_description: Option<String>,

    /// Whether to show the stop indicators at the ends of the track.
    pub show_stop_indicator: bool,
    /// Number of discrete steps between 0.0 and 1.0.
    ///
    /// When set to a value greater than 0, the slider values snap to
    /// `steps + 2` evenly spaced tick positions (including both ends).
    pub steps: usize,
    /// Accessible name for the lower handle.
    pub start_accessibility_label: Option<String>,
    /// Accessible name for the upper handle.
    pub end_accessibility_label: Option<String>,
}

impl Default for RangeSliderConfig {
    fn default() -> Self {
        Self {
            value_indicator: SliderValueIndicatorVisibility::Hidden,
            start_value_label: None,
            end_value_label: None,
            axis: SliderAxis::default(),
            modifier: Modifier::new(),
            value: (0.0, 1.0),
            on_change: CallbackWith::default_value(),
            size: SliderSize::default(),
            active_track_color: Color::new(0.0, 0.5, 1.0, 1.0),
            inactive_track_color: Color::new(0.85, 0.9, 0.95, 1.0),
            active_tick_color: Color::WHITE,
            inactive_tick_color: Color::BLACK,
            thumb_diameter: Dp(4.0),
            thumb_color: Color::new(0.0, 0.5, 1.0, 1.0),
            disabled: false,
            accessibility_label: None,
            accessibility_description: None,
            show_stop_indicator: true,
            steps: 0,
            start_accessibility_label: None,
            end_accessibility_label: None,
        }
    }
}

type SliderArgs = SliderConfig;
type RangeSliderArgs = RangeSliderConfig;

struct SliderParams {
    presentation_state: Option<InteractionVisualState>,
    value_indicator: Option<SliderValueIndicatorVisibility>,
    value_label: Option<String>,
    axis: SliderAxis,
    modifier: Option<Modifier>,
    value: f32,
    on_change: Option<CallbackWith<f32>>,
    size: SliderSize,
    active_track_color: Option<Color>,
    inactive_track_color: Option<Color>,
    active_tick_color: Option<Color>,
    inactive_tick_color: Option<Color>,
    thumb_diameter: Option<Dp>,
    thumb_color: Option<Color>,
    disabled: bool,
    accessibility_label: Option<String>,
    accessibility_description: Option<String>,
    show_stop_indicator: Option<bool>,
    steps: usize,
    inset_icon: Option<Painter>,
    controller: Option<State<SliderController>>,
}

/// Slider colors derived from the active Material color scheme.
#[derive(Clone, Copy)]
struct SliderThemeColors {
    active_track: Color,
    inactive_track: Color,
    active_tick: Color,
    inactive_tick: Color,
    thumb: Color,
}

/// Resolves the default slider colors from the active Material theme.
fn slider_theme_colors(scheme: &MaterialColorScheme) -> SliderThemeColors {
    SliderThemeColors {
        active_track: scheme.primary,
        inactive_track: scheme.secondary_container,
        active_tick: scheme.on_primary,
        inactive_tick: scheme.on_secondary_container,
        thumb: scheme.primary,
    }
}

fn slider_config_from_params(params: SliderParams, theme: SliderThemeColors) -> SliderConfig {
    let defaults = SliderConfig::default();
    SliderConfig {
        presentation_state: params.presentation_state,
        value_indicator: params.value_indicator.unwrap_or_default(),
        value_label: params.value_label,
        axis: params.axis,
        modifier: params.modifier.unwrap_or(defaults.modifier),
        value: snap_fraction(params.value, params.steps),
        on_change: params.on_change.unwrap_or_else(CallbackWith::default_value),
        size: params.size,
        active_track_color: params.active_track_color.unwrap_or(theme.active_track),
        inactive_track_color: params.inactive_track_color.unwrap_or(theme.inactive_track),
        active_tick_color: params.active_tick_color.unwrap_or(theme.active_tick),
        inactive_tick_color: params.inactive_tick_color.unwrap_or(theme.inactive_tick),
        thumb_diameter: params.thumb_diameter.unwrap_or(defaults.thumb_diameter),
        thumb_color: params.thumb_color.unwrap_or(theme.thumb),
        disabled: params.disabled,
        accessibility_label: params.accessibility_label,
        accessibility_description: params.accessibility_description,
        show_stop_indicator: params
            .show_stop_indicator
            .unwrap_or(defaults.show_stop_indicator),
        steps: params.steps,
        inset_icon: params.inset_icon,
        controller: params.controller,
    }
}

struct RangeSliderParams {
    value_indicator: Option<SliderValueIndicatorVisibility>,
    start_value_label: Option<String>,
    end_value_label: Option<String>,
    axis: SliderAxis,
    modifier: Option<Modifier>,
    value: (f32, f32),
    on_change: Option<CallbackWith<(f32, f32)>>,
    size: SliderSize,
    active_track_color: Option<Color>,
    inactive_track_color: Option<Color>,
    active_tick_color: Option<Color>,
    inactive_tick_color: Option<Color>,
    thumb_diameter: Option<Dp>,
    thumb_color: Option<Color>,
    disabled: bool,
    accessibility_label: Option<String>,
    accessibility_description: Option<String>,
    show_stop_indicator: Option<bool>,
    steps: usize,
    start_accessibility_label: Option<String>,
    end_accessibility_label: Option<String>,
}

fn range_slider_config_from_params(
    params: RangeSliderParams,
    theme: SliderThemeColors,
) -> RangeSliderConfig {
    let defaults = RangeSliderConfig::default();
    let start = snap_fraction(params.value.0, params.steps);
    let end = snap_fraction(params.value.1, params.steps).max(start);
    RangeSliderConfig {
        value_indicator: params.value_indicator.unwrap_or_default(),
        start_value_label: params.start_value_label,
        end_value_label: params.end_value_label,
        axis: params.axis,
        modifier: params.modifier.unwrap_or(defaults.modifier),
        value: (start, end),
        on_change: params.on_change.unwrap_or_else(CallbackWith::default_value),
        size: params.size,
        active_track_color: params.active_track_color.unwrap_or(theme.active_track),
        inactive_track_color: params.inactive_track_color.unwrap_or(theme.inactive_track),
        active_tick_color: params.active_tick_color.unwrap_or(theme.active_tick),
        inactive_tick_color: params.inactive_tick_color.unwrap_or(theme.inactive_tick),
        thumb_diameter: params.thumb_diameter.unwrap_or(defaults.thumb_diameter),
        thumb_color: params.thumb_color.unwrap_or(theme.thumb),
        disabled: params.disabled,
        accessibility_label: params.accessibility_label,
        accessibility_description: params.accessibility_description,
        show_stop_indicator: params
            .show_stop_indicator
            .unwrap_or(defaults.show_stop_indicator),
        steps: params.steps,
        start_accessibility_label: params.start_accessibility_label,
        end_accessibility_label: params.end_accessibility_label,
    }
}

fn measure_slider(
    input: &mut SliderMeasureScope<'_, '_>,
    layout: SliderLayout,
    clamped_value: f32,
    has_inset_icon: bool,
    handle_width: Px,
    steps: usize,
) -> Result<LayoutResult, MeasurementError> {
    let mut result = LayoutResult::default();
    let children = input.children();
    let self_width = layout.component_width;
    let self_height = layout.component_height;

    let active = children[0];
    let inactive = children[1];

    let mut current_index = 2;

    let icon_id = if has_inset_icon {
        let active = children[current_index];
        let inactive = children[current_index + 1];
        current_index += 2;
        Some((active, inactive))
    } else {
        None
    };

    let tick_count = if steps == 0 { 0 } else { steps + 2 };
    let tick_ids = &children[current_index..current_index + tick_count];
    current_index += tick_count;

    let stop_id = if layout.show_stop_indicator {
        let id = children.get(current_index).copied();
        current_index += 1;
        id
    } else {
        None
    };

    let handle = children[current_index];

    let active_width = layout.active_width(clamped_value);
    let inactive_width = layout.inactive_width(clamped_value);

    let active_constraint = Constraint::new(
        AxisConstraint::exact(active_width),
        AxisConstraint::exact(layout.track_height),
    );
    active.measure(input, &active_constraint)?;
    result.place_child(active, PxPosition::new(Px(0), layout.track_y));

    let inactive_constraint = Constraint::new(
        AxisConstraint::exact(inactive_width),
        AxisConstraint::exact(layout.track_height),
    );
    inactive.measure(input, &inactive_constraint)?;
    result.place_child(
        inactive,
        PxPosition::new(
            Px(active_width.0 + layout.handle_gap.0 * 2 + handle_width.0),
            layout.track_y,
        ),
    );

    let handle_constraint = Constraint::new(
        AxisConstraint::exact(handle_width),
        AxisConstraint::exact(layout.handle_height),
    );
    handle.measure(input, &handle_constraint)?;

    let handle_center = layout.handle_center(clamped_value);
    result.place_child(
        handle,
        PxPosition::from_f32_xy(
            handle_center.x - handle_width.to_f32() / 2.0,
            layout.handle_y.0 as f32,
        ),
    );

    if let Some(stop) = stop_id {
        let stop_size = layout.stop_indicator_diameter;
        let stop_constraint = Constraint::new(
            AxisConstraint::exact(stop_size),
            AxisConstraint::exact(stop_size),
        );
        stop.measure(input, &stop_constraint)?;
        let stop_offset = layout.center_child_offset(layout.stop_indicator_diameter);
        let inactive_start = active_width.0 + layout.handle_gap.0 * 2 + handle_width.0;
        let corner = layout.track_corner_radius.to_px();
        let stop_center_x = Px(inactive_start + inactive_width.0 - corner.0);
        if layout.contains_marker((Px(inactive_start), inactive_width), stop_center_x.to_f32()) {
            result.place_child(
                stop,
                PxPosition::new(Px(stop_center_x.0 - stop_offset.0), layout.stop_indicator_y),
            );
        }
    }

    if let Some((active_icon, inactive_icon)) = icon_id
        && let Some(icon_size) = layout.icon_size
    {
        let icon_constraint = Constraint::new(
            AxisConstraint::at_most(icon_size.into()),
            AxisConstraint::at_most(icon_size.into()),
        );
        let icon_measured = active_icon.measure(input, &icon_constraint)?;
        let icon_padding = layout.icon_padding.to_px();
        let icon_y = layout.track_y + Px((layout.track_height.0 - icon_measured.height.0) / 2);
        let required_width = icon_measured.width + icon_padding * 2;
        if active_width >= required_width {
            result.place_child(active_icon, PxPosition::new(icon_padding, icon_y));
        } else if inactive_width >= required_width {
            inactive_icon.measure(input, &icon_constraint)?;
            result.place_child(
                inactive_icon,
                PxPosition::new(
                    active_width + layout.handle_gap * 2 + handle_width + icon_padding,
                    icon_y,
                ),
            );
        }
    }

    if steps > 0 {
        let tick_size = layout.stop_indicator_diameter;
        let tick_constraint = Constraint::new(
            AxisConstraint::exact(tick_size),
            AxisConstraint::exact(tick_size),
        );
        let tick_offset = layout.center_child_offset(tick_size);
        let start_x = layout.handle_gap.to_f32() + handle_width.to_f32() / 2.0;
        for (i, tick_id) in tick_ids.iter().copied().enumerate() {
            tick_id.measure(input, &tick_constraint)?;
            let fraction = i as f32 / (steps as f32 + 1.0);
            let tick_center_x = start_x + fraction * layout.track_total_width.to_f32();
            let inactive_start = active_width + layout.handle_gap * 2 + handle_width;
            if (layout.show_stop_indicator && i + 1 == tick_count)
                || ![(Px::ZERO, active_width), (inactive_start, inactive_width)]
                    .into_iter()
                    .any(|segment| layout.contains_marker(segment, tick_center_x.round()))
            {
                continue;
            }
            result.place_child(
                tick_id,
                PxPosition::new(
                    Px(tick_center_x.round() as i32 - tick_offset.0),
                    layout.stop_indicator_y,
                ),
            );
        }
    }

    Ok(result.with_size(ComputedData {
        width: self_width,
        height: self_height,
    }))
}

#[derive(Clone, PartialEq, Copy)]
struct SliderColors {
    active_track: Color,
    inactive_track: Color,
    active_tick: Color,
    inactive_tick: Color,
    thumb: Color,
}

fn slider_colors(args: &SliderConfig, scheme: &MaterialColorScheme) -> SliderColors {
    if args.disabled {
        let disabled_thumb = scheme
            .surface
            .blend_over(scheme.on_surface, MaterialAlpha::DISABLED_CONTENT);
        return SliderColors {
            active_track: scheme
                .on_surface
                .with_alpha(MaterialAlpha::DISABLED_CONTENT),
            inactive_track: scheme
                .on_surface
                .with_alpha(MaterialAlpha::DISABLED_CONTAINER),
            active_tick: scheme.inverse_on_surface,
            inactive_tick: scheme
                .on_surface
                .with_alpha(MaterialAlpha::DISABLED_CONTENT),
            thumb: disabled_thumb,
        };
    }

    SliderColors {
        active_track: args.active_track_color,
        inactive_track: args.inactive_track_color,
        active_tick: args.active_tick_color,
        inactive_tick: args.inactive_tick_color,
        thumb: args.thumb_color,
    }
}

fn range_slider_colors(args: &RangeSliderConfig, scheme: &MaterialColorScheme) -> SliderColors {
    if args.disabled {
        let disabled_thumb = scheme
            .surface
            .blend_over(scheme.on_surface, MaterialAlpha::DISABLED_CONTENT);
        return SliderColors {
            active_track: scheme
                .on_surface
                .with_alpha(MaterialAlpha::DISABLED_CONTENT),
            inactive_track: scheme
                .on_surface
                .with_alpha(MaterialAlpha::DISABLED_CONTAINER),
            active_tick: scheme.inverse_on_surface,
            inactive_tick: scheme
                .on_surface
                .with_alpha(MaterialAlpha::DISABLED_CONTENT),
            thumb: disabled_thumb,
        };
    }

    SliderColors {
        active_track: args.active_track_color,
        inactive_track: args.inactive_track_color,
        active_tick: args.active_tick_color,
        inactive_tick: args.inactive_tick_color,
        thumb: args.thumb_color,
    }
}

/// # slider
///
/// Select a fractional value for settings with pointer and keyboard input.
///
/// ## Usage
///
/// Use for settings like volume or brightness, or for any user-adjustable
/// value.
///
/// Arrow keys move one step. Home and End select the allowed bounds, and
/// PageUp and PageDown move up to ten steps. Continuous sliders use 1% keyboard
/// steps.
///
/// Supplied values are clamped to 0–1 and, for discrete sliders, rounded to the
/// nearest tick. Ties round upward and NaN resolves to zero. This normalization
/// does not call `on_change` or modify caller-owned state.
///
/// ## Parameters
///
/// - `modifier` — slider placement and size constraints.
/// - `value`, `on_change` — controlled fraction and change callback.
/// - `orientation`, `reverse_direction` — physical axis and increasing-value
///   direction.
/// - `size`, `thumb_diameter` — track size and handle width.
/// - `active_track_color`, `inactive_track_color`, `thumb_color` — optional
///   colors.
/// - `active_tick_color`, `inactive_tick_color` — optional tick foregrounds;
///   inactive tick color also applies to end stops.
/// - `disabled` — whether pointer, keyboard, and accessibility input are
///   disabled.
/// - `accessibility_label`, `accessibility_description` — accessible control
///   name and details.
/// - `show_stop_indicator`, `steps` — end stops and the number of intermediate
///   steps.
/// - `inset_icon` — optional leading icon for larger size variants.
/// - `controller` — optional shared focus and drag state.
///
/// - `presentation_state` — optional visual interaction without changing focus
///   or gestures.
/// - `value_indicator` — hidden by default; show while focused/dragging or
///   always for enabled handles.
/// - `value_label` — optional formatted value for the floating label and screen
///   reader; defaults to a rounded percentage without a percent sign when
///   labels are enabled.
///
/// ## Examples
///
/// ```
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
/// use tessera_foundation::modifier::ModifierExt as _;
/// use tessera_components::md3::slider::slider;
/// use tessera_ui::{Dp, Modifier, remember};
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
///
/// # material_theme()
/// #     .theme(|| MaterialTheme::default())
/// #     .child(|| {
/// let value = remember(|| 0.5);
/// slider(value.get())
///     .modifier(Modifier::new().width(Dp(200.0)))
///     .on_change(move |new_value| value.set(new_value));
/// # });
/// # }
/// ```
#[tessera]
pub fn slider(
    value: f32,
    presentation_state: Option<InteractionVisualState>,
    modifier: Option<Modifier>,
    on_change: Option<CallbackWith<f32>>,
    size: Option<SliderSize>,
    orientation: Option<SliderOrientation>,
    reverse_direction: Option<bool>,
    active_track_color: Option<Color>,
    inactive_track_color: Option<Color>,
    active_tick_color: Option<Color>,
    inactive_tick_color: Option<Color>,
    thumb_diameter: Option<Dp>,
    thumb_color: Option<Color>,
    disabled: Option<bool>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
    show_stop_indicator: Option<bool>,
    steps: Option<usize>,
    value_indicator: Option<SliderValueIndicatorVisibility>,
    #[prop(into)] value_label: Option<String>,
    #[prop(into)] inset_icon: Option<Painter>,
    controller: Option<State<SliderController>>,
) {
    let scheme = use_context::<MaterialTheme>()
        .map(|theme| theme.get().color_scheme)
        .unwrap_or_else(|| MaterialTheme::default().color_scheme);
    let defaults = SliderConfig::default();
    let size = size.unwrap_or(defaults.size);
    let disabled = disabled.unwrap_or(defaults.disabled);
    let steps = steps.unwrap_or(defaults.steps);
    let args = slider_config_from_params(
        SliderParams {
            presentation_state,
            axis: SliderAxis {
                orientation: orientation.unwrap_or_default(),
                reversed: reverse_direction.unwrap_or(false),
            },
            modifier,
            value,
            on_change,
            size,
            active_track_color,
            inactive_track_color,
            active_tick_color,
            inactive_tick_color,
            thumb_diameter,
            thumb_color,
            disabled,
            accessibility_label,
            accessibility_description,
            show_stop_indicator,
            steps,
            value_indicator,
            value_label,
            inset_icon,
            controller,
        },
        slider_theme_colors(&scheme),
    );
    let controller = if let Some(controller) = args.controller {
        controller
    } else {
        remember(SliderController::new)
    };
    let mut resolved_args = args;
    resolved_args.controller = Some(controller);
    slider_content().args(resolved_args);
}

#[tessera]
fn slider_content(args: Option<SliderConfig>) {
    let args = args.expect("slider_content requires args to be set");
    let controller = args
        .controller
        .expect("slider_content requires controller to be set");
    let initial_width = fallback_component_width(&args);
    let clamped_value = args.value.clamp(0.0, 1.0);
    let keyboard_value = remember(|| clamped_value);
    if keyboard_value.get() != clamped_value {
        keyboard_value.set(clamped_value);
    }
    let space_held = remember(|| false);
    if space_held.get() && !controller.with(|c| c.is_focused()) {
        space_held.set(false);
    }
    let value_source = SliderValueSource {
        direct_drag: remember(|| false),
        pending_smooth: remember(|| false),
    };
    let last_value = remember(|| clamped_value);
    let value_motion =
        remember(|| SliderScalarMotion::new(f64::from(clamped_value), Spec::StandardSpatial));
    let snap_state = args.disabled || args.presentation_state.is_some();
    let was_snap = remember(|| snap_state);
    let visual = controller.with(|c| c.visual_state(&args));
    let base_handle_width = args.thumb_diameter.to_px();
    let pressed_handle_width = Px((base_handle_width.0 / 2).max(1));
    let target_handle_width = if visual.is_dragged() || visual.is_pressed() || visual.is_focused() {
        pressed_handle_width
    } else {
        base_handle_width
    };
    let handle_width_motion =
        remember(|| SliderScalarMotion::new(target_handle_width.0 as f64, Spec::FastSpatial));
    if snap_state || was_snap.get() {
        if !handle_width_motion.with(|m| Motion::is_settled_at(m, &(target_handle_width.0 as f64)))
        {
            handle_width_motion.with_mut(|m| m.snap(target_handle_width.0 as f64));
        }
    } else {
        launch(
            target_handle_width.0,
            animate_to(handle_width_motion, target_handle_width.0 as f64),
        );
    }
    if was_snap.get() != snap_state {
        was_snap.set(snap_state);
    }
    let handle_width = Px(handle_width_motion
        .with(|m| m.value().round() as i32)
        .max(1));
    let direct_snap = snap_state || value_source.direct_drag.get();
    let value_changed = last_value.get().to_bits() != clamped_value.to_bits();
    let pending_smooth = value_source.pending_smooth.get();
    if pending_smooth {
        value_source.pending_smooth.set(false);
    }
    if direct_snap || (value_changed && !pending_smooth) {
        if !value_motion.with(|m| Motion::is_settled_at(m, &f64::from(clamped_value))) {
            value_motion.with_mut(|m| m.snap(f64::from(clamped_value)));
        }
    } else {
        launch(
            clamped_value.to_bits(),
            animate_to(value_motion, f64::from(clamped_value)),
        );
    }
    if value_changed {
        last_value.set(clamped_value);
    }
    let visual_value = (value_motion.with(SliderScalarMotion::value) as f32).clamp(0.0, 1.0);
    let on_change = args.on_change;
    let interactive_on_change = CallbackWith::new(move |next: f32| {
        value_source.direct_drag.set(false);
        value_source.pending_smooth.set(true);
        on_change.call(next);
    });
    let modifier = apply_slider_pointer_modifier(
        args.modifier.clone().then(
            FocusTargetModifier {
                requester: controller.with(|c| c.focus),
                disabled: args.disabled,
            }
            .build(),
        ),
        controller,
        args.clone(),
        clamped_value,
        keyboard_value,
        space_held,
        value_source,
        interactive_on_change,
    );

    let indicator = args.value_indicator.indicator(
        visual.is_dragged() || visual.is_pressed() || visual.is_focused(),
        args.disabled,
        || {
            args.value_label
                .clone()
                .unwrap_or_else(|| default_value_label(clamped_value))
        },
    );
    let next = (
        args.clone(),
        initial_width,
        visual_value,
        handle_width,
        indicator,
        visual.is_focused()
            && controller
                .with(|controller| !controller.is_focused() || controller.focus.is_focus_visible()),
    );
    let render_data = remember(|| next.clone());
    if render_data.with(|current| current != &next) {
        render_data.set(next);
    }
    tessera_ui::layout::layout(Slider {
        args: args.clone(),
        clamped_value: visual_value,
        handle_width,
        has_inset_icon: args.inset_icon.is_some(),
    })
    .modifier(modifier)
    .child(move || {
        let (args, initial_width, visual_value, handle_width, indicator, focused) =
            render_data.get();
        let slider_layout = slider_layout_with_handle_width(&args, initial_width, handle_width);
        let scheme = use_context::<MaterialTheme>()
            .map(|theme| theme.get().color_scheme)
            .unwrap_or_else(|| MaterialTheme::default().color_scheme);
        let colors = slider_colors(&args, &scheme);

        active_segment().layout(slider_layout).colors(colors);
        inactive_segment().layout(slider_layout).colors(colors);

        if let Some(icon_size) = slider_layout.icon_size
            && let Some(inset_icon) = args.inset_icon.as_ref()
        {
            let scheme = use_context::<MaterialTheme>()
                .expect("MaterialTheme must be provided")
                .get()
                .color_scheme;
            let tint = if args.disabled {
                scheme
                    .on_surface
                    .with_alpha(MaterialAlpha::DISABLED_CONTENT)
            } else {
                scheme.on_primary
            };

            icon()
                .painter(inset_icon.clone())
                .tint(tint)
                .tint_mode(TintMode::Solid)
                .size(icon_size);
            icon()
                .painter(inset_icon.clone())
                .tint(if args.disabled {
                    scheme
                        .on_surface
                        .with_alpha(MaterialAlpha::DISABLED_CONTENT)
                } else {
                    scheme.on_secondary_container
                })
                .tint_mode(TintMode::Solid)
                .size(icon_size);
        }

        if args.steps > 0 {
            for fraction in tick_fractions(args.steps) {
                let is_active = fraction <= visual_value;
                let color = if is_active {
                    colors.active_tick
                } else {
                    colors.inactive_tick
                };
                slider_tick()
                    .diameter(slider_layout.stop_indicator_diameter)
                    .color(color);
            }
        }
        if slider_layout.show_stop_indicator {
            stop_indicator().layout(slider_layout).colors(colors);
        }
        slider_handle()
            .layout(slider_layout)
            .width(handle_width)
            .colors(colors)
            .focused(focused)
            .indicator_optional(indicator);
    });
}

fn measure_centered_slider(
    input: &mut SliderMeasureScope<'_, '_>,
    layout: CenteredSliderLayout,
    value: f32,
    handle_width: Px,
    steps: usize,
) -> Result<LayoutResult, MeasurementError> {
    let mut result = LayoutResult::default();
    let children = input.children();
    let self_width = layout.base.component_width;
    let self_height = layout.base.component_height;
    let track_y = layout.base.track_y;

    let left_inactive = children[0];
    let active = children[1];
    let right_inactive = children[2];
    let mut current_index = 3;
    let tick_count = if steps == 0 { 0 } else { steps + 2 };
    let tick_ids = &children[current_index..current_index + tick_count];
    current_index += tick_count;

    let (left_stop_id, right_stop_id) = if layout.base.show_stop_indicator {
        let left = children[current_index];
        let right = children[current_index + 1];
        current_index += 2;
        (Some(left), Some(right))
    } else {
        (None, None)
    };
    let handle = children[current_index];

    let segments = layout.segments(value);

    // 1. Left Inactive
    left_inactive.measure(
        input,
        &Constraint::new(
            AxisConstraint::exact(segments.left_inactive.1),
            AxisConstraint::exact(layout.base.track_height),
        ),
    )?;
    result.place_child(
        left_inactive,
        PxPosition::new(segments.left_inactive.0, track_y),
    );

    // 2. Active
    active.measure(
        input,
        &Constraint::new(
            AxisConstraint::exact(segments.active.1),
            AxisConstraint::exact(layout.base.track_height),
        ),
    )?;
    result.place_child(active, PxPosition::new(segments.active.0, track_y));

    // 3. Right Inactive
    right_inactive.measure(
        input,
        &Constraint::new(
            AxisConstraint::exact(segments.right_inactive.1),
            AxisConstraint::exact(layout.base.track_height),
        ),
    )?;
    result.place_child(
        right_inactive,
        PxPosition::new(segments.right_inactive.0, track_y),
    );

    // 4. Handle
    handle.measure(
        input,
        &Constraint::new(
            AxisConstraint::exact(handle_width),
            AxisConstraint::exact(layout.base.handle_height),
        ),
    )?;
    result.place_child(
        handle,
        PxPosition::from_f32_xy(
            segments.handle_center.x - handle_width.to_f32() / 2.0,
            layout.base.handle_y.0 as f32,
        ),
    );

    if layout.base.show_stop_indicator {
        let (Some(left_stop_id), Some(right_stop_id)) = (left_stop_id, right_stop_id) else {
            return Err(MeasurementError::MeasureFnFailed(
                "Missing stop indicator children".to_string(),
            ));
        };
        // 5. Left Stop
        let stop_size = layout.base.stop_indicator_diameter;
        let stop_constraint = Constraint::new(
            AxisConstraint::exact(stop_size),
            AxisConstraint::exact(stop_size),
        );
        left_stop_id.measure(input, &stop_constraint)?;

        let stop_offset = layout.base.center_child_offset(stop_size);
        let stop_padding = layout.stop_indicator_offset();

        let left_stop_x = Px(stop_padding.0);

        if layout
            .base
            .contains_marker(segments.left_inactive, left_stop_x.to_f32())
        {
            result.place_child(
                left_stop_id,
                PxPosition::new(
                    Px(left_stop_x.0 - stop_offset.0),
                    layout.base.stop_indicator_y,
                ),
            );
        }

        // 6. Right Stop
        right_stop_id.measure(input, &stop_constraint)?;
        let right_stop_x = Px(self_width.0 - stop_padding.0);

        if layout
            .base
            .contains_marker(segments.right_inactive, right_stop_x.to_f32())
        {
            result.place_child(
                right_stop_id,
                PxPosition::new(
                    Px(right_stop_x.0 - stop_offset.0),
                    layout.base.stop_indicator_y,
                ),
            );
        }
    }

    if steps > 0 {
        let tick_size = layout.base.stop_indicator_diameter;
        let tick_constraint = Constraint::new(
            AxisConstraint::exact(tick_size),
            AxisConstraint::exact(tick_size),
        );
        let tick_offset = layout.base.center_child_offset(tick_size);
        let start_x = layout.base.handle_gap.to_f32() + handle_width.to_f32() / 2.0;
        for (i, tick_id) in tick_ids.iter().copied().enumerate() {
            tick_id.measure(input, &tick_constraint)?;
            let fraction = i as f32 / (steps as f32 + 1.0);
            let tick_center_x = start_x + fraction * layout.base.track_total_width.to_f32();
            if (layout.base.show_stop_indicator && (i == 0 || i + 1 == tick_count))
                || ![
                    segments.left_inactive,
                    segments.active,
                    segments.right_inactive,
                ]
                .into_iter()
                .any(|segment| layout.base.contains_marker(segment, tick_center_x.round()))
            {
                continue;
            }
            result.place_child(
                tick_id,
                PxPosition::new(
                    Px(tick_center_x.round() as i32 - tick_offset.0),
                    layout.base.stop_indicator_y,
                ),
            );
        }
    }

    Ok(result.with_size(ComputedData {
        width: self_width,
        height: self_height,
    }))
}

/// # centered_slider
///
/// Adjust a value around a neutral midpoint for balance and deviation settings.
///
/// ## Usage
///
/// Use for adjustments that have a neutral midpoint, such as balance controls
/// or deviation settings.
///
/// Arrow keys move one step. Home and End select the allowed bounds, and
/// PageUp and PageDown move up to ten steps. Continuous sliders use 1% keyboard
/// steps.
///
/// Supplied values are clamped to 0–1 and, for discrete sliders, rounded to the
/// nearest tick. Ties round upward and NaN resolves to zero. This normalization
/// does not call `on_change` or modify caller-owned state.
///
/// ## Parameters
///
/// - `modifier` — slider placement and size constraints.
/// - `value`, `on_change` — controlled fraction and change callback.
/// - `orientation`, `reverse_direction` — physical axis and increasing-value
///   direction.
/// - `size`, `thumb_diameter` — track size and handle width.
/// - `active_track_color`, `inactive_track_color`, `thumb_color` — optional
///   colors.
/// - `active_tick_color`, `inactive_tick_color` — optional tick foregrounds;
///   inactive tick color also applies to end stops.
/// - `disabled` — whether pointer, keyboard, and accessibility input are
///   disabled.
/// - `accessibility_label`, `accessibility_description` — accessible control
///   name and details.
/// - `show_stop_indicator`, `steps` — end stops and the number of intermediate
///   steps.
/// - `inset_icon` — optional leading icon for larger size variants.
/// - `controller` — optional shared focus and drag state.
///
/// - `presentation_state` — optional visual interaction without changing focus
///   or gestures.
/// - `value_indicator` — hidden by default; show while focused/dragging or
///   always for enabled handles.
/// - `value_label` — optional formatted value for the floating label and screen
///   reader; defaults to a rounded percentage without a percent sign when
///   labels are enabled.
///
/// ## Examples
///
/// ```
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
/// use tessera_foundation::modifier::ModifierExt as _;
/// use tessera_components::md3::slider::centered_slider;
/// use tessera_ui::{Dp, Modifier, remember};
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
///
/// let current_value = remember(|| 0.5f32);
///
/// # material_theme()
/// #     .theme(|| MaterialTheme::default())
/// #     .child(move || {
/// centered_slider(current_value.get())
///     .modifier(Modifier::new().width(Dp(200.0)))
///     .on_change(move |new_value| {
///         current_value.set(new_value);
///     });
///
/// # });
/// # }
/// ```
#[tessera]
pub fn centered_slider(
    value: f32,
    presentation_state: Option<InteractionVisualState>,
    modifier: Option<Modifier>,
    on_change: Option<CallbackWith<f32>>,
    size: Option<SliderSize>,
    orientation: Option<SliderOrientation>,
    reverse_direction: Option<bool>,
    active_track_color: Option<Color>,
    inactive_track_color: Option<Color>,
    active_tick_color: Option<Color>,
    inactive_tick_color: Option<Color>,
    thumb_diameter: Option<Dp>,
    thumb_color: Option<Color>,
    disabled: Option<bool>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
    show_stop_indicator: Option<bool>,
    steps: Option<usize>,
    value_indicator: Option<SliderValueIndicatorVisibility>,
    #[prop(into)] value_label: Option<String>,
    #[prop(into)] inset_icon: Option<Painter>,
    controller: Option<State<SliderController>>,
) {
    let scheme = use_context::<MaterialTheme>()
        .map(|theme| theme.get().color_scheme)
        .unwrap_or_else(|| MaterialTheme::default().color_scheme);
    let defaults = SliderConfig::default();
    let size = size.unwrap_or(defaults.size);
    let disabled = disabled.unwrap_or(defaults.disabled);
    let steps = steps.unwrap_or(defaults.steps);
    let args = slider_config_from_params(
        SliderParams {
            presentation_state,
            axis: SliderAxis {
                orientation: orientation.unwrap_or_default(),
                reversed: reverse_direction.unwrap_or(false),
            },
            modifier,
            value,
            on_change,
            size,
            active_track_color,
            inactive_track_color,
            active_tick_color,
            inactive_tick_color,
            thumb_diameter,
            thumb_color,
            disabled,
            accessibility_label,
            accessibility_description,
            show_stop_indicator,
            steps,
            value_indicator,
            value_label,
            inset_icon,
            controller,
        },
        slider_theme_colors(&scheme),
    );
    let controller = if let Some(controller) = args.controller {
        controller
    } else {
        remember(SliderController::new)
    };
    let mut resolved_args = args;
    resolved_args.controller = Some(controller);
    centered_slider_content().args(resolved_args);
}

#[tessera]
fn centered_slider_content(args: Option<SliderConfig>) {
    let args = args.expect("centered_slider_content requires args to be set");
    let controller = args
        .controller
        .expect("centered_slider_content requires controller to be set");
    let initial_width = fallback_component_width(&args);
    let clamped_value = args.value.clamp(0.0, 1.0);
    let keyboard_value = remember(|| clamped_value);
    if keyboard_value.get() != clamped_value {
        keyboard_value.set(clamped_value);
    }
    let space_held = remember(|| false);
    if space_held.get() && !controller.with(|c| c.is_focused()) {
        space_held.set(false);
    }
    let value_source = SliderValueSource {
        direct_drag: remember(|| false),
        pending_smooth: remember(|| false),
    };
    let last_value = remember(|| clamped_value);
    let value_motion =
        remember(|| SliderScalarMotion::new(f64::from(clamped_value), Spec::StandardSpatial));
    let snap_state = args.disabled || args.presentation_state.is_some();
    let was_snap = remember(|| snap_state);
    let visual = controller.with(|c| c.visual_state(&args));
    let base_handle_width = args.thumb_diameter.to_px();
    let pressed_handle_width = Px((base_handle_width.0 / 2).max(1));
    let target_handle_width = if visual.is_dragged() || visual.is_pressed() || visual.is_focused() {
        pressed_handle_width
    } else {
        base_handle_width
    };
    let handle_width_motion =
        remember(|| SliderScalarMotion::new(target_handle_width.0 as f64, Spec::FastSpatial));
    if snap_state || was_snap.get() {
        if !handle_width_motion.with(|m| Motion::is_settled_at(m, &(target_handle_width.0 as f64)))
        {
            handle_width_motion.with_mut(|m| m.snap(target_handle_width.0 as f64));
        }
    } else {
        launch(
            target_handle_width.0,
            animate_to(handle_width_motion, target_handle_width.0 as f64),
        );
    }
    if was_snap.get() != snap_state {
        was_snap.set(snap_state);
    }
    let handle_width = Px(handle_width_motion
        .with(|m| m.value().round() as i32)
        .max(1));
    let direct_snap = snap_state || value_source.direct_drag.get();
    let value_changed = last_value.get().to_bits() != clamped_value.to_bits();
    let pending_smooth = value_source.pending_smooth.get();
    if pending_smooth {
        value_source.pending_smooth.set(false);
    }
    if direct_snap || (value_changed && !pending_smooth) {
        if !value_motion.with(|m| Motion::is_settled_at(m, &f64::from(clamped_value))) {
            value_motion.with_mut(|m| m.snap(f64::from(clamped_value)));
        }
    } else {
        launch(
            clamped_value.to_bits(),
            animate_to(value_motion, f64::from(clamped_value)),
        );
    }
    if value_changed {
        last_value.set(clamped_value);
    }
    let visual_value = (value_motion.with(SliderScalarMotion::value) as f32).clamp(0.0, 1.0);
    let on_change = args.on_change;
    let interactive_on_change = CallbackWith::new(move |next: f32| {
        value_source.direct_drag.set(false);
        value_source.pending_smooth.set(true);
        on_change.call(next);
    });
    let modifier = apply_slider_pointer_modifier(
        args.modifier.clone().then(
            FocusTargetModifier {
                requester: controller.with(|c| c.focus),
                disabled: args.disabled,
            }
            .build(),
        ),
        controller,
        args.clone(),
        clamped_value,
        keyboard_value,
        space_held,
        value_source,
        interactive_on_change,
    );

    let indicator = args.value_indicator.indicator(
        visual.is_dragged() || visual.is_pressed() || visual.is_focused(),
        args.disabled,
        || {
            args.value_label
                .clone()
                .unwrap_or_else(|| default_value_label(clamped_value))
        },
    );
    let next = (
        args.clone(),
        initial_width,
        visual_value,
        handle_width,
        indicator,
        visual.is_focused()
            && controller
                .with(|controller| !controller.is_focused() || controller.focus.is_focus_visible()),
    );
    let render_data = remember(|| next.clone());
    if render_data.with(|current| current != &next) {
        render_data.set(next);
    }
    tessera_ui::layout::layout(CenteredSlider {
        args: args.clone(),
        clamped_value: visual_value,
        handle_width,
    })
    .modifier(modifier)
    .child(move || {
        let (args, initial_width, visual_value, handle_width, indicator, focused) =
            render_data.get();
        let centered_layout = CenteredSliderLayout {
            base: slider_layout_with_handle_width(&args, initial_width, handle_width),
        };
        let scheme = use_context::<MaterialTheme>()
            .map(|theme| theme.get().color_scheme)
            .unwrap_or_else(|| MaterialTheme::default().color_scheme);
        let colors = slider_colors(&args, &scheme);

        split_tracks().layout(centered_layout.base).colors(colors);
        if args.steps > 0 {
            let active_start = visual_value.min(0.5);
            let active_end = visual_value.max(0.5);
            for fraction in tick_fractions(args.steps) {
                let is_active = fraction >= active_start && fraction <= active_end;
                let color = if is_active {
                    colors.active_tick
                } else {
                    colors.inactive_tick
                };
                slider_tick()
                    .diameter(centered_layout.base.stop_indicator_diameter)
                    .color(color);
            }
        }
        if centered_layout.base.show_stop_indicator {
            stop_indicator()
                .layout(centered_layout.base)
                .colors(colors)
                .count(2);
        }
        slider_handle()
            .layout(centered_layout.base)
            .width(handle_width)
            .colors(colors)
            .focused(focused)
            .indicator_optional(indicator);
    });
}

fn measure_range_slider(
    input: &mut SliderMeasureScope<'_, '_>,
    layout: RangeSliderLayout,
    args: RangeSliderMeasureArgs,
) -> Result<LayoutResult, MeasurementError> {
    let mut result = LayoutResult::default();
    let children = input.children();
    let self_width = layout.base.component_width;
    let self_height = layout.base.component_height;
    let track_y = layout.base.track_y;

    let left_inactive = children[0];
    let active = children[1];
    let right_inactive = children[2];
    let mut current_index = 3;
    let tick_count = if args.steps == 0 { 0 } else { args.steps + 2 };
    let tick_ids = &children[current_index..current_index + tick_count];
    current_index += tick_count;

    let (stop_start_id, stop_end_id) = if layout.base.show_stop_indicator {
        let start_id = children.get(current_index).copied();
        let end_id = children.get(current_index + 1).copied();
        current_index += 2;
        (start_id, end_id)
    } else {
        (None, None)
    };

    let handle_start = children[current_index];
    let handle_end = children[current_index + 1];

    let segments = layout.segments(
        args.start,
        args.end,
        args.start_handle_width,
        args.end_handle_width,
    );

    left_inactive.measure(
        input,
        &Constraint::new(
            AxisConstraint::exact(segments.left_inactive.1),
            AxisConstraint::exact(layout.base.track_height),
        ),
    )?;
    result.place_child(
        left_inactive,
        PxPosition::new(segments.left_inactive.0, track_y),
    );

    active.measure(
        input,
        &Constraint::new(
            AxisConstraint::exact(segments.active.1),
            AxisConstraint::exact(layout.base.track_height),
        ),
    )?;
    result.place_child(active, PxPosition::new(segments.active.0, track_y));

    right_inactive.measure(
        input,
        &Constraint::new(
            AxisConstraint::exact(segments.right_inactive.1),
            AxisConstraint::exact(layout.base.track_height),
        ),
    )?;
    result.place_child(
        right_inactive,
        PxPosition::new(segments.right_inactive.0, track_y),
    );

    let start_handle_constraint = Constraint::new(
        AxisConstraint::exact(args.start_handle_width),
        AxisConstraint::exact(layout.base.handle_height),
    );
    let end_handle_constraint = Constraint::new(
        AxisConstraint::exact(args.end_handle_width),
        AxisConstraint::exact(layout.base.handle_height),
    );

    handle_start.measure(input, &start_handle_constraint)?;
    result.place_child(
        handle_start,
        PxPosition::from_f32_xy(
            segments.start_handle_center.x - args.start_handle_width.to_f32() / 2.0,
            layout.base.handle_y.0 as f32,
        ),
    );

    handle_end.measure(input, &end_handle_constraint)?;
    result.place_child(
        handle_end,
        PxPosition::from_f32_xy(
            segments.end_handle_center.x - args.end_handle_width.to_f32() / 2.0,
            layout.base.handle_y.0 as f32,
        ),
    );

    if args.steps > 0 {
        let tick_size = layout.base.stop_indicator_diameter;
        let tick_constraint = Constraint::new(
            AxisConstraint::exact(tick_size),
            AxisConstraint::exact(tick_size),
        );
        let tick_offset = layout.base.center_child_offset(tick_size);

        let component_width = layout.base.component_width.to_f32();
        let gap = layout.base.handle_gap.to_f32();
        let start_half = args.start_handle_width.to_f32() / 2.0;
        let end_half = args.end_handle_width.to_f32() / 2.0;
        let track_total = (component_width - start_half - end_half - gap * 2.0).max(0.0);
        let start_x = gap + start_half;
        for (i, tick_id) in tick_ids.iter().copied().enumerate() {
            tick_id.measure(input, &tick_constraint)?;
            let fraction = i as f32 / (args.steps as f32 + 1.0);
            let tick_center_x = start_x + fraction * track_total;
            if (layout.base.show_stop_indicator && (i == 0 || i + 1 == tick_count))
                || ![
                    segments.left_inactive,
                    segments.active,
                    segments.right_inactive,
                ]
                .into_iter()
                .any(|segment| layout.base.contains_marker(segment, tick_center_x.round()))
            {
                continue;
            }
            result.place_child(
                tick_id,
                PxPosition::new(
                    Px(tick_center_x.round() as i32 - tick_offset.0),
                    layout.base.stop_indicator_y,
                ),
            );
        }
    }

    if layout.base.show_stop_indicator {
        let (Some(stop_start_id), Some(stop_end_id)) = (stop_start_id, stop_end_id) else {
            return Err(MeasurementError::MeasureFnFailed(
                "Missing stop indicator children".to_string(),
            ));
        };

        let stop_size = layout.base.stop_indicator_diameter;
        let stop_constraint = Constraint::new(
            AxisConstraint::exact(stop_size),
            AxisConstraint::exact(stop_size),
        );
        stop_start_id.measure(input, &stop_constraint)?;

        let stop_offset = layout.base.center_child_offset(stop_size);
        let corner = layout.base.track_corner_radius.to_px();
        let start_stop_x = corner;

        if layout
            .base
            .contains_marker(segments.left_inactive, start_stop_x.to_f32())
        {
            result.place_child(
                stop_start_id,
                PxPosition::new(
                    Px(start_stop_x.0 - stop_offset.0),
                    layout.base.stop_indicator_y,
                ),
            );
        }

        stop_end_id.measure(input, &stop_constraint)?;
        let end_stop_x = Px(self_width.0 - corner.0);

        if layout
            .base
            .contains_marker(segments.right_inactive, end_stop_x.to_f32())
        {
            result.place_child(
                stop_end_id,
                PxPosition::new(
                    Px(end_stop_x.0 - stop_offset.0),
                    layout.base.stop_indicator_y,
                ),
            );
        }
    }

    Ok(result.with_size(ComputedData {
        width: self_width,
        height: self_height,
    }))
}

/// # range_slider
///
/// Select interval endpoints using two independently focusable handles.
///
/// ## Usage
///
/// Use for filtering by range, setting minimum and maximum values, or defining
/// an interval.
///
/// Arrow keys move one step. Home and End select the allowed bounds, and
/// PageUp and PageDown move up to ten steps. Continuous sliders use 1% keyboard
/// steps. Tab keeps a fixed start-then-end handle order; handles cannot cross
/// their neighbor.
///
/// Supplied endpoints are clamped to 0–1 and rounded to the nearest discrete
/// ticks. Ties round upward and NaN resolves to zero. An end below the
/// normalized start is raised to the start. This normalization does not call
/// `on_change` or modify caller-owned state.
///
/// ## Parameters
///
/// - `modifier` — slider placement and size constraints.
/// - `value`, `on_change` — controlled interval and change callback.
/// - `orientation`, `reverse_direction` — physical axis and increasing-value
///   direction.
/// - `size`, `thumb_diameter` — track size and handle width.
/// - `active_track_color`, `inactive_track_color`, `thumb_color` — optional
///   colors.
/// - `active_tick_color`, `inactive_tick_color` — optional tick foregrounds;
///   inactive tick color also applies to end stops.
/// - `disabled` — whether pointer, keyboard, and accessibility input are
///   disabled.
/// - `accessibility_label`, `accessibility_description` — accessible control
///   name and details.
/// - `show_stop_indicator`, `steps` — end stops and the number of intermediate
///   steps.
/// - `controller` — optional shared focus and drag state.
/// - `start_accessibility_label`, `end_accessibility_label` — optional names
///   for each handle.
///
/// - `value_indicator` — hidden by default; show focused/dragged handles or all
///   enabled handles.
/// - `start_value_label`, `end_value_label` — optional formatted labels and
///   screen-reader values; defaults are rounded percentages without percent
///   signs.
///
/// ## Examples
///
/// ```
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
/// use tessera_foundation::modifier::ModifierExt as _;
/// use tessera_components::md3::slider::{SliderOrientation, range_slider};
/// use tessera_ui::{Dp, Modifier, remember};
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// let range_value = remember(|| (0.2f32, 0.8f32));
///
/// # material_theme()
/// #     .theme(|| MaterialTheme::default())
/// #     .child(move || {
/// range_slider(range_value.get())
///     .modifier(Modifier::new().height(Dp(200.0)))
///     .orientation(SliderOrientation::Vertical)
///     .reverse_direction(true)
///     .on_change(move |(start, end)| {
///         range_value.set((start, end));
///     });
/// # });
/// # }
/// ```
#[tessera]
pub fn range_slider(
    value: (f32, f32),
    modifier: Option<Modifier>,
    on_change: Option<CallbackWith<(f32, f32)>>,
    size: Option<SliderSize>,
    orientation: Option<SliderOrientation>,
    reverse_direction: Option<bool>,
    active_track_color: Option<Color>,
    inactive_track_color: Option<Color>,
    active_tick_color: Option<Color>,
    inactive_tick_color: Option<Color>,
    thumb_diameter: Option<Dp>,
    thumb_color: Option<Color>,
    disabled: Option<bool>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
    show_stop_indicator: Option<bool>,
    steps: Option<usize>,
    value_indicator: Option<SliderValueIndicatorVisibility>,
    #[prop(into)] start_value_label: Option<String>,
    #[prop(into)] end_value_label: Option<String>,
    #[prop(into)] start_accessibility_label: Option<String>,
    #[prop(into)] end_accessibility_label: Option<String>,
) {
    let scheme = use_context::<MaterialTheme>()
        .map(|theme| theme.get().color_scheme)
        .unwrap_or_else(|| MaterialTheme::default().color_scheme);
    let defaults = RangeSliderConfig::default();
    let size = size.unwrap_or(defaults.size);
    let disabled = disabled.unwrap_or(defaults.disabled);
    let steps = steps.unwrap_or(defaults.steps);
    let args = range_slider_config_from_params(
        RangeSliderParams {
            axis: SliderAxis {
                orientation: orientation.unwrap_or_default(),
                reversed: reverse_direction.unwrap_or(false),
            },
            modifier,
            value,
            on_change,
            size,
            active_track_color,
            inactive_track_color,
            active_tick_color,
            inactive_tick_color,
            thumb_diameter,
            thumb_color,
            disabled,
            accessibility_label,
            accessibility_description,
            show_stop_indicator,
            steps,
            value_indicator,
            start_value_label,
            end_value_label,
            start_accessibility_label,
            end_accessibility_label,
        },
        slider_theme_colors(&scheme),
    );
    let state = remember(RangeSliderInteraction::new);
    range_slider_content(state).args(args);
}

#[tessera]
fn range_slider_content(state: State<RangeSliderInteraction>, args: Option<RangeSliderConfig>) {
    let args = args.expect("range_slider_content requires args to be set");
    let dummy_slider_args = SliderConfig {
        axis: args.axis,
        size: args.size,
        show_stop_indicator: args.show_stop_indicator,
        ..SliderConfig::default()
    };
    let initial_width = fallback_component_width(&dummy_slider_args);
    let slider = dummy_slider_args.clone();
    let range_layout = range_slider_layout(&args, initial_width);

    let start = args.value.0.clamp(0.0, 1.0);
    let end = args.value.1.clamp(start, 1.0);
    let keyboard_values = remember(|| (start, end));
    if keyboard_values.get() != (start, end) {
        keyboard_values.set((start, end));
    }
    let start_space_held = remember(|| false);
    let end_space_held = remember(|| false);
    let (start_focused, end_focused) =
        state.with(|s| (s.focus_start.is_focused(), s.focus_end.is_focused()));
    if start_space_held.get() && !start_focused {
        start_space_held.set(false);
    }
    if end_space_held.get() && !end_focused {
        end_space_held.set(false);
    }

    let start_source = SliderValueSource {
        direct_drag: remember(|| false),
        pending_smooth: remember(|| false),
    };
    let end_source = SliderValueSource {
        direct_drag: remember(|| false),
        pending_smooth: remember(|| false),
    };
    let last_start = remember(|| start);
    let last_end = remember(|| end);
    let start_value_motion =
        remember(|| SliderScalarMotion::new(f64::from(start), Spec::StandardSpatial));
    let end_value_motion =
        remember(|| SliderScalarMotion::new(f64::from(end), Spec::StandardSpatial));
    let snap_state = args.disabled;
    let was_snap = remember(|| snap_state);
    let base_handle_width = args.thumb_diameter.to_px();
    let pressed_handle_width = Px((base_handle_width.0 / 2).max(1));
    let (start_interacting, end_interacting) = state.with(|s| {
        (
            s.is_dragging_start || s.focus_start.is_focused(),
            s.is_dragging_end || s.focus_end.is_focused(),
        )
    });
    let target_start_handle_width = if start_interacting {
        pressed_handle_width
    } else {
        base_handle_width
    };
    let target_end_handle_width = if end_interacting {
        pressed_handle_width
    } else {
        base_handle_width
    };
    let start_handle_width_motion =
        remember(|| SliderScalarMotion::new(target_start_handle_width.0 as f64, Spec::FastSpatial));
    let end_handle_width_motion =
        remember(|| SliderScalarMotion::new(target_end_handle_width.0 as f64, Spec::FastSpatial));
    if snap_state || was_snap.get() {
        if !start_handle_width_motion
            .with(|m| Motion::is_settled_at(m, &(target_start_handle_width.0 as f64)))
        {
            start_handle_width_motion.with_mut(|m| m.snap(target_start_handle_width.0 as f64));
        }
        if !end_handle_width_motion
            .with(|m| Motion::is_settled_at(m, &(target_end_handle_width.0 as f64)))
        {
            end_handle_width_motion.with_mut(|m| m.snap(target_end_handle_width.0 as f64));
        }
    } else {
        launch(
            target_start_handle_width.0,
            animate_to(
                start_handle_width_motion,
                target_start_handle_width.0 as f64,
            ),
        );
        launch(
            target_end_handle_width.0,
            animate_to(end_handle_width_motion, target_end_handle_width.0 as f64),
        );
    }
    if was_snap.get() != snap_state {
        was_snap.set(snap_state);
    }
    let start_handle_width = Px(start_handle_width_motion
        .with(|m| m.value().round() as i32)
        .max(1));
    let end_handle_width = Px(end_handle_width_motion
        .with(|m| m.value().round() as i32)
        .max(1));

    for (value, last_value, value_motion, source) in [
        (start, last_start, start_value_motion, start_source),
        (end, last_end, end_value_motion, end_source),
    ] {
        let direct_snap = snap_state || source.direct_drag.get();
        let value_changed = last_value.get().to_bits() != value.to_bits();
        let pending_smooth = source.pending_smooth.get();
        if pending_smooth {
            source.pending_smooth.set(false);
        }
        if direct_snap || (value_changed && !pending_smooth) {
            if !value_motion.with(|m| Motion::is_settled_at(m, &f64::from(value))) {
                value_motion.with_mut(|m| m.snap(f64::from(value)));
            }
        } else {
            launch(value.to_bits(), animate_to(value_motion, f64::from(value)));
        }
        if value_changed {
            last_value.set(value);
        }
    }
    let visual_start = (start_value_motion.with(SliderScalarMotion::value) as f32).clamp(0.0, 1.0);
    let visual_end =
        (end_value_motion.with(SliderScalarMotion::value) as f32).clamp(visual_start, 1.0);

    let modifier = apply_range_slider_pointer_modifier(
        args.modifier.clone(),
        state,
        args.clone(),
        start,
        end,
        start_source,
        end_source,
    );

    let next = (
        args.clone(),
        range_layout,
        start,
        end,
        visual_start,
        visual_end,
        start_handle_width,
        end_handle_width,
        start_interacting,
        end_interacting,
    );
    let render_data = remember(|| next.clone());
    if render_data.with(|current| current != &next) {
        render_data.set(next);
    }
    tessera_ui::layout::layout(RangeSlider {
        args: args.clone(),
        slider,
        start: visual_start,
        end: visual_end,
        start_handle_width,
        end_handle_width,
    })
    .modifier(modifier)
    .child(move || {
        let (
            args,
            range_layout,
            start,
            end,
            visual_start,
            visual_end,
            start_handle_width,
            end_handle_width,
            start_interacting,
            end_interacting,
        ) = render_data.get();
        let scheme = use_context::<MaterialTheme>()
            .map(|theme| theme.get().color_scheme)
            .unwrap_or_else(|| MaterialTheme::default().color_scheme);
        let colors = range_slider_colors(&args, &scheme);

        split_tracks().layout(range_layout.base).colors(colors);
        if args.steps > 0 {
            for fraction in tick_fractions(args.steps) {
                let is_active = fraction >= visual_start && fraction <= visual_end;
                let color = if is_active {
                    colors.active_tick
                } else {
                    colors.inactive_tick
                };
                slider_tick()
                    .diameter(range_layout.base.stop_indicator_diameter)
                    .color(color);
            }
        }
        if range_layout.base.show_stop_indicator {
            stop_indicator()
                .layout(range_layout.base)
                .colors(colors)
                .count(2);
        }

        let start_thumb_args = RangeSliderThumbProps {
            thumb_layout: range_layout.base,
            handle_width: start_handle_width,
            colors,
            focus: state.with(|s| s.focus_start),
            accessibility: RangeThumbAccessibility {
                key: "range_slider_start_thumb",
                value_label: args.start_value_label.clone().or_else(|| {
                    (args.value_indicator != SliderValueIndicatorVisibility::Hidden)
                        .then(|| format!("{}%", default_value_label(start)))
                }),
                axis: args.axis,
                label: Some(range_thumb_label(&args, true)),
                description: args.accessibility_description.clone(),
                fallback_description: I18N.text("md3-range-start"),
                steps: args.steps,
                disabled: args.disabled,
                value: start,
                min: 0.0,
                max: end,
                keyboard_model: SliderKeyboardModel::Start(keyboard_values),
                space_held: start_space_held,
                on_change: CallbackWith::new(move |new_start: f32| {
                    start_source.direct_drag.set(false);
                    start_source.pending_smooth.set(true);
                    let on_change = render_data.with(|(args, ..)| args.on_change);
                    if keyboard_values.get().0 != new_start {
                        keyboard_values.with_mut(|value| value.0 = new_start.min(value.1));
                    }
                    on_change.call(keyboard_values.get());
                }),
            },
        };
        range_slider_thumb()
            .thumb_layout(start_thumb_args.thumb_layout)
            .handle_width(start_thumb_args.handle_width)
            .colors(start_thumb_args.colors)
            .focus(start_thumb_args.focus)
            .accessibility(start_thumb_args.accessibility)
            .indicator_optional(args.value_indicator.indicator(
                start_interacting,
                args.disabled,
                || {
                    args.start_value_label
                        .clone()
                        .unwrap_or_else(|| default_value_label(start))
                },
            ));

        let end_thumb_args = RangeSliderThumbProps {
            thumb_layout: range_layout.base,
            handle_width: end_handle_width,
            colors,
            focus: state.with(|s| s.focus_end),
            accessibility: RangeThumbAccessibility {
                key: "range_slider_end_thumb",
                value_label: args.end_value_label.clone().or_else(|| {
                    (args.value_indicator != SliderValueIndicatorVisibility::Hidden)
                        .then(|| format!("{}%", default_value_label(end)))
                }),
                axis: args.axis,
                label: Some(range_thumb_label(&args, false)),
                description: args.accessibility_description.clone(),
                fallback_description: I18N.text("md3-range-end"),
                steps: args.steps,
                disabled: args.disabled,
                value: end,
                min: start,
                max: 1.0,
                keyboard_model: SliderKeyboardModel::End(keyboard_values),
                space_held: end_space_held,
                on_change: CallbackWith::new(move |new_end: f32| {
                    end_source.direct_drag.set(false);
                    end_source.pending_smooth.set(true);
                    let on_change = render_data.with(|(args, ..)| args.on_change);
                    if keyboard_values.get().1 != new_end {
                        keyboard_values.with_mut(|value| value.1 = new_end.max(value.0));
                    }
                    on_change.call(keyboard_values.get());
                }),
            },
        };
        range_slider_thumb()
            .thumb_layout(end_thumb_args.thumb_layout)
            .handle_width(end_thumb_args.handle_width)
            .colors(end_thumb_args.colors)
            .focus(end_thumb_args.focus)
            .accessibility(end_thumb_args.accessibility)
            .indicator_optional(args.value_indicator.indicator(
                end_interacting,
                args.disabled,
                || {
                    args.end_value_label
                        .clone()
                        .unwrap_or_else(|| default_value_label(end))
                },
            ));
    });
}

#[cfg(test)]
mod tests {
    use tessera_foundation::modifier::ModifierExt as _;
    use tessera_ui::testing::UiTest;

    use crate::{column::column, md3::theme::material_theme};

    use super::*;

    #[derive(Clone, Default)]
    struct Settings {
        steps: usize,
        disabled: bool,
        width: Option<f64>,
    }

    #[derive(Clone, Copy, Default)]
    struct FixtureHandles {
        range: Option<State<(f32, f32)>>,
        settings: Option<State<Settings>>,
    }

    struct SliderTestTag(&'static str);

    impl SemanticsModifierNode for SliderTestTag {
        fn apply(
            &self,
            accessibility: &mut AccessibilityNode,
            _handler: &mut Option<AccessibilityActionHandler>,
        ) {
            accessibility.key = Some(self.0.to_string());
        }
    }

    #[tessera]
    fn fixture(observed: tessera_ui::testing::TestProbe<FixtureHandles>) {
        let settings = remember(Settings::default);
        let range = remember(|| (0.2_f32, 0.8_f32));
        let single = remember(|| 0.5_f32);
        let centered = remember(|| 0.5_f32);
        observed.with_mut(|handles| handles.settings = Some(settings));
        observed.with_mut(|handles| handles.range = Some(range));
        material_theme().child(move || {
            column().children(move || {
                slider(single.get())
                    .modifier(
                        Modifier::new()
                            .width(Dp(settings.with(|settings| settings.width.unwrap_or(280.0))))
                            .push_semantics(SliderTestTag("slider")),
                    )
                    .on_change(move |value| single.set(value))
                    .steps(settings.with(|settings| settings.steps))
                    .disabled(settings.with(|settings| settings.disabled))
                    .accessibility_label("Volume");
                centered_slider(centered.get())
                    .modifier(
                        Modifier::new()
                            .width(Dp(settings.with(|settings| settings.width.unwrap_or(280.0))))
                            .push_semantics(SliderTestTag("centered_slider")),
                    )
                    .on_change(move |value| centered.set(value))
                    .steps(settings.with(|settings| settings.steps))
                    .disabled(settings.with(|settings| settings.disabled))
                    .accessibility_label("Balance");
                range_slider(range.get())
                    .modifier(
                        Modifier::new()
                            .width(Dp(settings.with(|settings| settings.width.unwrap_or(280.0))))
                            .push_semantics(SliderTestTag("range_slider")),
                    )
                    .on_change(move |value| range.set(value))
                    .steps(settings.with(|settings| settings.steps))
                    .disabled(settings.with(|settings| settings.disabled))
                    .accessibility_label("Price interval")
                    .start_accessibility_label("Minimum price")
                    .end_accessibility_label("Maximum price");
            });
        });
    }

    #[test]
    fn sliders_survive_zero_width_and_restore_their_values_and_bounds() {
        let observed = tessera_ui::testing::TestProbe::default();
        let mut session = UiTest::new().content(|| {
            fixture(observed.clone());
        });
        session.frame();
        for width in [0.0, 1.0, 3.0, 5.0, 280.0] {
            observed
                .get()
                .settings
                .unwrap()
                .with_mut(|settings| settings.width = Some(width));
            let snapshot = session.frames(1);
            for selector in ["slider", "centered_slider", "range_slider"] {
                assert_eq!(snapshot.node(selector).bounds().width, Dp(width).to_px());
            }
            assert_eq!(observed.get().range.unwrap().get(), (0.2, 0.8));
        }
    }

    #[test]
    fn range_thumb_actions_preserve_the_latest_other_endpoint() {
        let observed = tessera_ui::testing::TestProbe::default();
        let mut session = UiTest::new().content(|| fixture(observed.clone()));
        session.frame();
        let range = observed.get().range.expect("range state");
        range.set((0.3, 0.6));
        session.frames(1);
        for (label, expected) in [
            ("Minimum price", (0.35_f32, 0.6_f32)),
            ("Maximum price", (0.35_f32, 0.65_f32)),
        ] {
            let snapshot = session.inspect_accessibility().expect("slider tree");
            let target = snapshot.find(label, Role::Slider).expect("range thumb").0;
            assert!(session.accessibility_action(target, Action::Increment));
            let actual = range.get();
            assert!((actual.0 - expected.0).abs() < 1e-6 && (actual.1 - expected.1).abs() < 1e-6);
            session.frames(1);
        }
        let snapshot = session.inspect_accessibility().expect("slider tree");
        let start = snapshot.find("Minimum price", Role::Slider).unwrap().1;
        let end = snapshot.find("Maximum price", Role::Slider).unwrap().1;
        assert!((start.max_numeric_value().unwrap() - 0.65).abs() < 1e-6);
        assert!((end.min_numeric_value().unwrap() - 0.35).abs() < 1e-6);
    }

    #[test]
    fn changing_steps_updates_actual_actions_and_disabling_removes_them() {
        let observed = tessera_ui::testing::TestProbe::default();
        let mut session = UiTest::new().content(|| fixture(observed.clone()));
        session.frame();
        let settings = observed.get().settings.expect("slider settings");
        settings.with_mut(|settings| settings.steps = 3);
        session.frames(1);
        let snapshot = session.inspect_accessibility().expect("slider tree");
        let target = snapshot.find("Minimum price", Role::Slider).unwrap().0;
        assert!(session.accessibility_action(target, Action::Increment));
        assert_eq!(observed.get().range.unwrap().get(), (0.5, 0.75));
        settings.with_mut(|settings| {
            settings.steps = 0;
            settings.disabled = true;
        });
        session.frames(1);
        let snapshot = session.inspect_accessibility().expect("slider tree");
        for label in ["Minimum price", "Maximum price"] {
            let (target, node) = snapshot.find(label, Role::Slider).expect("disabled thumb");
            assert!(node.is_disabled());
            assert!(!node.supports_action(Action::Focus));
            assert!(!node.supports_action(Action::Increment));
            assert!(!node.supports_action(Action::Decrement));
            assert!(!session.accessibility_action(target, Action::Increment));
        }
        assert_eq!(observed.get().range.unwrap().get(), (0.5, 0.75));
    }

    fn check_centered_slider_gaps() {
        let observed = tessera_ui::testing::TestProbe::default();
        let mut renderer = UiTest::new()
            .viewport(400, 300)
            .rendered(crate::TesseraComponents)
            .content(|| fixture(observed.clone()));
        for frames in [2, 12] {
            renderer.frames(frames);
            let pixels = renderer.read_pixels();
            let pixel = |x: usize, y: usize| &pixels[(y * 400 + x) * 4..(y * 400 + x + 1) * 4];
            let background = pixel(300, 72);
            for y in 65..79 {
                for (left, right) in [(135, 144), (136, 143)] {
                    assert_eq!(pixel(left, y), background, "left gap, {frames} frames");
                    assert_eq!(pixel(right, y), background, "right gap, {frames} frames");
                }
                assert_ne!(pixel(140, y), background, "vertical handle remains visible");
            }
        }
    }

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn centered_slider_gaps_before_and_after_caching() {
        check_centered_slider_gaps();
    }

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn published_slider_semantics_keep_distinct_handles_and_current_limits() {
        fn control<'a>(
            tree: &'a tessera_ui::accesskit::TreeUpdate,
            label: &str,
        ) -> (
            tessera_ui::accesskit::NodeId,
            &'a tessera_ui::accesskit::Node,
        ) {
            let (id, node) = tree
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .expect("named control");
            (*id, node)
        }
        let observed = tessera_ui::testing::TestProbe::default();
        let mut renderer = UiTest::new()
            .viewport(400, 300)
            .rendered(crate::TesseraComponents)
            .content(|| fixture(observed.clone()));
        renderer.frames(2);
        let before = renderer.accessibility_snapshot().unwrap();
        assert_eq!(
            before
                .nodes
                .iter()
                .filter(|(_, node)| node.role() == Role::Slider)
                .count(),
            4
        );
        let (start_id, start) = control(&before, "Minimum price");
        let (end_id, end) = control(&before, "Maximum price");
        assert_eq!(start.max_numeric_value(), Some(0.8_f32 as f64));
        assert_eq!(end.min_numeric_value(), Some(0.2_f32 as f64));
        let (_, group) = control(&before, "Price interval");
        assert_eq!(group.role(), Role::Group);
        assert!(!group.is_hidden());
        assert!(group.children().contains(&start_id) && group.children().contains(&end_id));
        observed.get().range.unwrap().set((0.3, 0.6));
        renderer.frames(2);
        let after = renderer.accessibility_snapshot().unwrap();
        let (id, start) = control(&after, "Minimum price");
        assert_eq!(id, start_id);
        assert_eq!(start.max_numeric_value(), Some(0.6_f32 as f64));
        let (id, end) = control(&after, "Maximum price");
        assert_eq!(id, end_id);
        assert_eq!(end.min_numeric_value(), Some(0.3_f32 as f64));
        observed
            .get()
            .settings
            .unwrap()
            .with_mut(|settings| settings.steps = 3);
        renderer.frames(2);
        let stepped = renderer.accessibility_snapshot().unwrap();
        assert_eq!(control(&stepped, "Minimum price").0, start_id);
        assert_eq!(control(&stepped, "Maximum price").0, end_id);
        assert_eq!(
            control(&stepped, "Price interval").1.children(),
            &[start_id, end_id]
        );
        observed
            .get()
            .settings
            .unwrap()
            .with_mut(|settings| settings.disabled = true);
        renderer.frames(2);
        let disabled = renderer.accessibility_snapshot().unwrap();
        for (_, node) in disabled
            .nodes
            .iter()
            .filter(|(_, node)| node.role() == Role::Slider)
        {
            assert!(node.is_disabled());
            assert!(!node.supports_action(Action::Focus));
            assert!(!node.supports_action(Action::Increment));
        }
    }
}
