//! A flexible container component with styling and interaction options.
//!
//! ## Usage
//!
//! Use as a base for buttons, cards, or any styled and interactive region.
use tessera_foundation::modifier::{
    CombinedClickableArgs, InteractionState, InteractionVisualState, ModifierExt as _,
    PointerEventContext,
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, Callback, Color, ComputedData, Constraint, Dp,
    FocusProperties, FocusRequester, LayoutResult, MeasurementError, Modifier, PointerInput,
    PointerInputModifierNode, Px, PxPosition, PxSize, RenderSlot, SemanticsModifierNode, State,
    accesskit::{Role, Toggled},
    launch, launch_once,
    layout::{MeasureScope, Stack, layout},
    modifier::ModifierCapabilityExt as _,
    provide_context, remember, tessera, use_context,
};

use crate::{
    alignment::Alignment,
    animation::{
        material_motion::{Scalar, Spec},
        run_frames,
    },
    md3::{
        modifier::{ModifierExt as _, ShadowArgs},
        ripple_state::{RippleAnimation, RippleSpec, RippleState},
        theme::{
            ContentColor, MaterialAlpha, MaterialColorScheme, MaterialTheme, content_color_for,
        },
    },
    modifier::ModifierExt as _,
    pipelines::{
        shape::command::{RippleProps, ShapeCommand},
        simple_rect::command::SimpleRectCommand,
    },
    pos_misc::is_position_inside_bounds,
    shape_def::{ResolvedShape, RoundedCorner, Shape},
};

#[cfg(all(test, not(target_family = "wasm")))]
mod ripple_tests;

#[derive(Clone, PartialEq, Copy, Debug)]
struct AbsoluteTonalElevation {
    current: Dp,
}

impl Default for AbsoluteTonalElevation {
    fn default() -> Self {
        Self { current: Dp(0.0) }
    }
}

/// Material Design 3 defaults for [`surface`].
pub struct SurfaceDefaults;

impl SurfaceDefaults {
    /// Default pressed ripple alpha used by surfaces.
    pub const RIPPLE_ALPHA: f32 = MaterialAlpha::PRESSED;

    /// Returns the standard ripple color for a surface.
    pub fn ripple_color(scheme: &MaterialColorScheme) -> Color {
        scheme.on_surface
    }

    /// Returns the ambient and directional shadow profiles for an elevation.
    ///
    /// Elevations interpolate between the standard 0–12dp levels. Use the
    /// shadow modifier to draw these profiles with the ambient spread.
    pub fn synthesize_shadow_layers(
        elevation: Dp,
        scheme: &MaterialColorScheme,
    ) -> crate::md3::shadow::ShadowLayers {
        crate::md3::shadow::material_shadow(elevation, scheme).0
    }
}

/// Defines the visual style of the surface (fill, outline, or both).
#[derive(Clone, PartialEq)]
pub enum SurfaceStyle {
    /// A solid color fill.
    Filled {
        /// Fill color used for the surface.
        color: Color,
    },
    /// A solid color outline with a transparent fill.
    Outlined {
        /// Outline color for the surface border.
        color: Color,
        /// Width of the outline stroke.
        width: Dp,
    },
    /// A solid color fill with a solid color outline.
    FilledOutlined {
        /// Fill color used for the surface.
        fill_color: Color,
        /// Outline color used to draw the border.
        border_color: Color,
        /// Width of the outline stroke.
        border_width: Dp,
    },
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        SurfaceStyle::Filled {
            color: Color::new(0.0, 0.0, 0.0, 0.0),
        }
    }
}

impl From<Color> for SurfaceStyle {
    fn from(color: Color) -> Self {
        SurfaceStyle::Filled { color }
    }
}

/// A deterministic circular ripple for a pressed visual presentation.
///
/// This sample affects drawing only. It does not dispatch input, activate the
/// surface, or start a ripple animation.
///
/// ```rust
/// use tessera_components::md3::{button::button, surface::RipplePresentation, theme::material_theme};
/// use tessera_foundation::modifier::{InteractionState, InteractionVisualState};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn sample() {
///     let live = remember(InteractionState::new);
///     material_theme().child(move || {
///         button()
///             .interaction_state(live)
///             .presentation_state(InteractionVisualState::Pressed)
///             .presentation_ripple(RipplePresentation {
///                 origin: [0.75, 1.0],
///                 radius: 0.7,
///                 opacity: 0.1,
///             });
///     });
/// }
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RipplePresentation {
    /// Origin relative to the surface: `[0, 0]` is the top-left corner and
    /// `[1, 1]` is the bottom-right corner. Origins may lie outside the
    /// surface. Non-finite coordinates use the center; coordinates are
    /// bounded to `[-1024, 1024]`.
    pub origin: [f32; 2],
    /// Radius in multiples of the surface's shorter dimension, bounded to
    /// `[0, 1024]`. Non-finite or negative radii produce no ripple.
    pub radius: f32,
    /// Ripple opacity in `[0, 1]`. Non-finite or negative opacity produces no
    /// ripple.
    pub opacity: f32,
}

impl RipplePresentation {
    fn sanitized(self) -> Self {
        let coordinate = |value: f32| {
            if value.is_finite() {
                value.clamp(-1024.0, 1024.0)
            } else {
                0.5
            }
        };
        Self {
            origin: self.origin.map(coordinate),
            radius: if self.radius.is_finite() {
                self.radius.clamp(0.0, 1024.0)
            } else {
                0.0
            },
            opacity: if self.opacity.is_finite() {
                self.opacity.clamp(0.0, 1.0)
            } else {
                0.0
            },
        }
    }

    fn props(self, color: Color, bounded: bool) -> RippleProps {
        let presentation = self.sanitized();
        RippleProps {
            center: [presentation.origin[0] - 0.5, presentation.origin[1] - 0.5],
            bounded,
            radius: presentation.radius,
            alpha: presentation.opacity,
            color: color.with_alpha(1.0),
        }
    }
}

#[derive(Clone, Default, PartialEq)]
struct SurfaceResolvedArgs {
    modifier: Modifier,
    style: SurfaceStyle,
    shape: Shape,
    clip_content: bool,
    elevation: Option<Dp>,
    tonal_elevation: Dp,
    content_color: Option<Color>,
    content_alignment: Alignment,
    propagate_min_constraints: bool,
    enabled: bool,
    on_click: Option<Callback>,
    on_long_click: Option<Callback>,
    ripple_color: Color,
    ripple_bounded: bool,
    ripple_radius: Option<Dp>,
    interaction_state: Option<State<InteractionState>>,
    presentation_state: Option<InteractionVisualState>,
    presentation_ripple: Option<RipplePresentation>,
    show_focus_indicator: bool,
    show_state_layer: bool,
    show_ripple: bool,
    ripple_state: Option<State<RippleState>>,
    block_input: bool,
    accessibility_role: Option<Role>,
    accessibility_toggled: Option<Toggled>,
    accessibility_label: Option<String>,
    accessibility_description: Option<String>,
    focus_requester: Option<FocusRequester>,
    focus_properties: Option<FocusProperties>,
    child: Option<RenderSlot>,
}

#[derive(Clone, Copy, PartialEq)]
struct SurfaceInputOwner {
    interaction: Option<State<InteractionState>>,
    ripple: Option<State<RippleState>>,
}

impl SurfaceInputOwner {
    fn release(self) {
        if let Some(state) = self.interaction
            && state.is_alive()
        {
            state.with_mut(|state| {
                state.release();
                state.set_hovered(false);
                state.set_focused(false);
                state.set_dragged(false);
            });
        }
        if let Some(state) = self.ripple
            && state.is_alive()
        {
            state.with_mut(|state| {
                state.release();
                state.cancel_animation();
            });
        }
    }
}

struct SurfaceInputLease(SurfaceInputOwner);

impl Drop for SurfaceInputLease {
    fn drop(&mut self) {
        self.0.release();
    }
}

fn compute_content_offset(
    alignment: Alignment,
    container_w: Px,
    container_h: Px,
    content_w: Px,
    content_h: Px,
) -> (f32, f32) {
    fn center_axis(container: Px, content: Px) -> f32 {
        ((container.0 - content.0).max(0)) as f32 / 2.0
    }

    match alignment {
        Alignment::TopStart => (0.0, 0.0),
        Alignment::TopCenter => (center_axis(container_w, content_w), 0.0),
        Alignment::TopEnd => ((container_w.0 - content_w.0).max(0) as f32, 0.0),
        Alignment::CenterStart => (0.0, center_axis(container_h, content_h)),
        Alignment::Center => (
            center_axis(container_w, content_w),
            center_axis(container_h, content_h),
        ),
        Alignment::CenterEnd => (
            (container_w.0 - content_w.0).max(0) as f32,
            center_axis(container_h, content_h),
        ),
        Alignment::BottomStart => (0.0, (container_h.0 - content_h.0).max(0) as f32),
        Alignment::BottomCenter => (
            center_axis(container_w, content_w),
            (container_h.0 - content_h.0).max(0) as f32,
        ),
        Alignment::BottomEnd => (
            (container_w.0 - content_w.0).max(0) as f32,
            (container_h.0 - content_h.0).max(0) as f32,
        ),
    }
}

fn apply_tonal_elevation_to_style(
    style: &SurfaceStyle,
    scheme: &MaterialColorScheme,
    absolute_tonal_elevation: Dp,
) -> SurfaceStyle {
    match style {
        SurfaceStyle::Filled { color } => SurfaceStyle::Filled {
            color: scheme.surface_color_at_elevation_for(*color, absolute_tonal_elevation),
        },
        SurfaceStyle::FilledOutlined {
            fill_color,
            border_color,
            border_width,
        } => SurfaceStyle::FilledOutlined {
            fill_color: scheme
                .surface_color_at_elevation_for(*fill_color, absolute_tonal_elevation),
            border_color: *border_color,
            border_width: *border_width,
        },
        SurfaceStyle::Outlined { .. } => style.clone(),
    }
}

fn build_ripple_props(args: &SurfaceResolvedArgs, animation: RippleAnimation) -> RippleProps {
    if args.show_ripple {
        return RippleProps {
            center: [animation.center[0] - 0.5, animation.center[1] - 0.5],
            bounded: args.ripple_bounded,
            radius: animation.radius,
            alpha: animation.alpha,
            color: args.ripple_color.with_alpha(1.0),
        };
    }
    RippleProps::default()
}

fn apply_state_layer_to_style(style: &SurfaceStyle, color: Color, alpha: f32) -> SurfaceStyle {
    if alpha <= 0.0 {
        return style.clone();
    }

    match style {
        SurfaceStyle::Filled { color: fill_color } => SurfaceStyle::Filled {
            color: fill_color.blend_over(color, alpha),
        },
        SurfaceStyle::Outlined {
            color: border_color,
            width,
        } => SurfaceStyle::FilledOutlined {
            fill_color: Color::TRANSPARENT.blend_over(color, alpha),
            border_color: *border_color,
            border_width: *width,
        },
        SurfaceStyle::FilledOutlined {
            fill_color,
            border_color,
            border_width,
        } => SurfaceStyle::FilledOutlined {
            fill_color: fill_color.blend_over(color, alpha),
            border_color: *border_color,
            border_width: *border_width,
        },
    }
}

fn build_rounded_rectangle_command(
    style: &SurfaceStyle,
    ripple_props: RippleProps,
    corner_radii: [f32; 4],
    corner_g2: [f32; 4],
    use_ripple: bool,
) -> ShapeCommand {
    match style {
        SurfaceStyle::Filled { color } => {
            if use_ripple {
                ShapeCommand::RippleRect {
                    color: *color,
                    corner_radii,
                    corner_g2,
                    ripple: ripple_props,
                }
            } else {
                ShapeCommand::Rect {
                    color: *color,
                    corner_radii,
                    corner_g2,
                }
            }
        }
        SurfaceStyle::Outlined { color, width } => {
            if use_ripple {
                ShapeCommand::RippleOutlinedRect {
                    color: *color,
                    corner_radii,
                    corner_g2,
                    border_width: width.to_pixels_f32(),
                    ripple: ripple_props,
                }
            } else {
                ShapeCommand::OutlinedRect {
                    color: *color,
                    corner_radii,
                    corner_g2,
                    border_width: width.to_pixels_f32(),
                }
            }
        }
        SurfaceStyle::FilledOutlined {
            fill_color,
            border_color,
            border_width,
        } => {
            if use_ripple {
                ShapeCommand::RippleFilledOutlinedRect {
                    color: *fill_color,
                    border_color: *border_color,
                    corner_radii,
                    corner_g2,
                    border_width: border_width.to_pixels_f32(),
                    ripple: ripple_props,
                }
            } else {
                ShapeCommand::FilledOutlinedRect {
                    color: *fill_color,
                    border_color: *border_color,
                    corner_radii,
                    corner_g2,
                    border_width: border_width.to_pixels_f32(),
                }
            }
        }
    }
}

fn build_ellipse_command(
    style: &SurfaceStyle,
    ripple_props: RippleProps,
    use_ripple: bool,
) -> ShapeCommand {
    let corner_marker = [-1.0, -1.0, -1.0, -1.0];
    match style {
        SurfaceStyle::Filled { color } => {
            if use_ripple {
                ShapeCommand::RippleRect {
                    color: *color,
                    corner_radii: corner_marker,
                    corner_g2: [0.0; 4],
                    ripple: ripple_props,
                }
            } else {
                ShapeCommand::Ellipse { color: *color }
            }
        }
        SurfaceStyle::Outlined { color, width } => {
            if use_ripple {
                ShapeCommand::RippleOutlinedRect {
                    color: *color,
                    corner_radii: corner_marker,
                    corner_g2: [0.0; 4],
                    border_width: width.to_pixels_f32(),
                    ripple: ripple_props,
                }
            } else {
                ShapeCommand::OutlinedEllipse {
                    color: *color,
                    border_width: width.to_pixels_f32(),
                }
            }
        }
        SurfaceStyle::FilledOutlined {
            fill_color,
            border_color,
            border_width,
        } => {
            // NOTE: No ripple variant for FilledOutlinedEllipse yet.
            ShapeCommand::FilledOutlinedEllipse {
                color: *fill_color,
                border_color: *border_color,
                border_width: border_width.to_pixels_f32(),
            }
        }
    }
}

fn build_shape_command(
    args: &SurfaceResolvedArgs,
    style: &SurfaceStyle,
    ripple_props: RippleProps,
    size: PxSize,
) -> ShapeCommand {
    let use_ripple = args.show_ripple && ripple_props.alpha > 0.0;

    match args.shape.resolve_for_size(size) {
        ResolvedShape::Rounded {
            corner_radii,
            corner_g2,
        } => build_rounded_rectangle_command(
            style,
            ripple_props,
            corner_radii,
            corner_g2,
            use_ripple,
        ),
        ResolvedShape::Ellipse => build_ellipse_command(style, ripple_props, use_ripple),
    }
}

fn try_build_simple_rect_command(
    args: &SurfaceResolvedArgs,
    style: &SurfaceStyle,
    ripple_props: RippleProps,
) -> Option<SimpleRectCommand> {
    if args.show_ripple && ripple_props.alpha > 0.0 {
        return None;
    }

    let color = match style {
        SurfaceStyle::Filled { color } => *color,
        _ => return None,
    };

    match args.shape {
        Shape::RoundedRectangle {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
            ..
        } => {
            let corners = [top_left, top_right, bottom_right, bottom_left];
            if corners
                .iter()
                .any(|corner| matches!(corner, RoundedCorner::Capsule))
            {
                return None;
            }

            let zero_eps = 0.0001;
            if corners.iter().all(|corner| match corner {
                RoundedCorner::Manual { radius, .. } | RoundedCorner::Continuous { radius } => {
                    radius.to_pixels_f32().abs() <= zero_eps
                }
                RoundedCorner::Capsule | RoundedCorner::Relative { .. } => false,
            }) {
                Some(SimpleRectCommand { color })
            } else {
                None
            }
        }
        _ => None,
    }
}

fn compute_surface_size(
    parent_constraint: Constraint,
    child_measurement: ComputedData,
) -> (Px, Px) {
    let width = parent_constraint.width.clamp(child_measurement.width);
    let height = parent_constraint.height.clamp(child_measurement.height);

    (width, height)
}

#[derive(Clone)]
struct SurfaceLayout {
    args: SurfaceResolvedArgs,
    interaction_state: Option<State<InteractionState>>,
    ripple_state: Option<State<RippleState>>,
    state_layer_alpha: Option<State<Scalar>>,
    scheme: MaterialColorScheme,
    absolute_tonal_elevation: Dp,
    ripple: Option<RippleAnimation>,
    focus_visible: Option<bool>,
}

impl SurfaceLayout {
    fn has_foreground(&self) -> bool {
        !matches!(self.args.style, SurfaceStyle::Filled { .. })
            || (self.args.show_state_layer
                && (self.interaction_state.is_some() || self.args.presentation_state.is_some()))
            || (self.args.show_ripple
                && (self.args.on_click.is_some()
                    || self.ripple_state.is_some()
                    || (self.args.presentation_state == Some(InteractionVisualState::Pressed)
                        && self.args.presentation_ripple.is_some())))
    }
}

impl PartialEq for SurfaceLayout {
    fn eq(&self, other: &Self) -> bool {
        self.args == other.args
            && self.interaction_state == other.interaction_state
            && self.ripple_state == other.ripple_state
            && self.state_layer_alpha == other.state_layer_alpha
            && self.ripple == other.ripple
            && self.focus_visible == other.focus_visible
            && self.scheme == other.scheme
            && self.absolute_tonal_elevation == other.absolute_tonal_elevation
    }
}

pub(super) fn resolve_visual_interaction(
    live: InteractionState,
    presentation: Option<InteractionVisualState>,
    enabled: bool,
    focus_visible: Option<bool>,
) -> InteractionState {
    let mut visual = live.with_presentation(presentation, enabled);
    if live.is_focused() && focus_visible == Some(false) {
        visual.set_focused(false);
    }
    visual
}

#[derive(Clone, Copy, PartialEq)]
struct SimpleSurfaceLayout {
    content_alignment: Alignment,
    propagate_min_constraints: bool,
}

impl tessera_ui::LayoutPolicy for SimpleSurfaceLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self.propagate_min_constraints == other.propagate_min_constraints
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn place(
        &self,
        scope: &tessera_ui::layout::PlacementScope<'_>,
        _inner: &tessera_ui::layout::PlacementResult,
    ) -> Option<tessera_ui::layout::PlacementResult> {
        let children = scope.children();
        let size = scope.size();
        let mut child_width = Px::ZERO;
        let mut child_height = Px::ZERO;
        for &child in children.iter() {
            let child_size = child.size();
            child_width = child_width.max(child_size.width);
            child_height = child_height.max(child_size.height);
        }
        let (x, y) = compute_content_offset(
            self.content_alignment,
            size.width,
            size.height,
            child_width,
            child_height,
        );
        let origin = PxPosition::from_f32_xy(x, y);
        let mut result = LayoutResult::new(size);
        for &child in children.iter() {
            result.place_child(child, origin);
        }
        Some(result.into_placement_result())
    }

    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let parent_constraint = *input.parent_constraint().as_ref();
        let child_constraint = if self.propagate_min_constraints {
            parent_constraint
        } else {
            input.parent_constraint().without_min()
        };
        let children = input.children();
        let child_measurement = if !children.is_empty() {
            let mut max_width = Px::ZERO;
            let mut max_height = Px::ZERO;
            for &child in children.iter() {
                let measurement = child.measure(input, &child_constraint)?;
                max_width = max_width.max(measurement.width);
                max_height = max_height.max(measurement.height);
            }
            ComputedData {
                width: max_width,
                height: max_height,
            }
        } else {
            ComputedData {
                width: Px(0),
                height: Px(0),
            }
        };
        let (width, height) = compute_surface_size(parent_constraint, child_measurement);
        if !children.is_empty() {
            let (extra_x, extra_y) = compute_content_offset(
                self.content_alignment,
                width,
                height,
                child_measurement.width,
                child_measurement.height,
            );
            let origin = PxPosition::from_f32_xy(extra_x, extra_y);
            for &child in children.iter() {
                result.place_child(child, origin);
            }
        }
        Ok(result.with_size(ComputedData { width, height }))
    }
}

impl tessera_ui::LayoutPolicy for SurfaceLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self.has_foreground() == other.has_foreground()
            && self.args.propagate_min_constraints == other.args.propagate_min_constraints
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other) && self.args.content_alignment == other.args.content_alignment
    }

    fn place(
        &self,
        scope: &tessera_ui::layout::PlacementScope<'_>,
        _inner: &tessera_ui::layout::PlacementResult,
    ) -> Option<tessera_ui::layout::PlacementResult> {
        let children = scope.children();
        let (foreground, children) = if self.has_foreground() {
            let (foreground, children) = children.split_last()?;
            (Some(*foreground), children)
        } else {
            (None, children.as_slice())
        };
        let size = scope.size();
        let child_width = children
            .iter()
            .map(|child| child.size().width)
            .max()
            .unwrap_or(Px::ZERO);
        let child_height = children
            .iter()
            .map(|child| child.size().height)
            .max()
            .unwrap_or(Px::ZERO);
        let (x, y) = compute_content_offset(
            self.args.content_alignment,
            size.width,
            size.height,
            child_width,
            child_height,
        );
        let mut result = LayoutResult::new(size);
        if let Some(foreground) = foreground {
            result.place_child(foreground, PxPosition::ZERO);
        }
        for &child in children {
            result.place_child(child, PxPosition::from_f32_xy(x, y));
        }
        Some(result.into_placement_result())
    }

    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let parent_constraint = *input.parent_constraint().as_ref();
        let child_constraint = if self.args.propagate_min_constraints {
            parent_constraint
        } else {
            input.parent_constraint().without_min()
        };
        let children = input.children();
        let (foreground, children) = if self.has_foreground() {
            let (foreground, children) = children.split_last().expect("surface foreground");
            (Some(*foreground), children)
        } else {
            (None, children.as_slice())
        };

        let child_measurement = if !children.is_empty() {
            let mut max_width = Px::ZERO;
            let mut max_height = Px::ZERO;
            for &child in children {
                let measurement = child.measure(input, &child_constraint)?;
                max_width = max_width.max(measurement.width);
                max_height = max_height.max(measurement.height);
            }
            ComputedData {
                width: max_width,
                height: max_height,
            }
        } else {
            ComputedData {
                width: Px(0),
                height: Px(0),
            }
        };

        let (width, height) = compute_surface_size(parent_constraint, child_measurement);
        if let Some(foreground) = foreground {
            foreground.measure(
                input,
                &Constraint::new(
                    tessera_ui::AxisConstraint::exact(width),
                    tessera_ui::AxisConstraint::exact(height),
                ),
            )?;
            result.place_child(foreground, PxPosition::ZERO);
        }

        if !children.is_empty() {
            let (extra_x, extra_y) = compute_content_offset(
                self.args.content_alignment,
                width,
                height,
                child_measurement.width,
                child_measurement.height,
            );
            let origin = PxPosition::from_f32_xy(extra_x, extra_y);
            for &child in children {
                result.place_child(child, origin);
            }
        }

        Ok(result.with_size(ComputedData { width, height }))
    }
}

impl tessera_ui::DrawModifierNode for SurfaceLayout {
    fn draw(
        &self,
        ctx: &mut tessera_ui::DrawModifierContext<'_, '_>,
        content: &mut dyn tessera_ui::DrawModifierContent,
    ) {
        let input = &mut *ctx.render_input;
        let effective_style = apply_tonal_elevation_to_style(
            &self.args.style,
            &self.scheme,
            self.absolute_tonal_elevation,
        );
        let background = match effective_style {
            SurfaceStyle::Filled { color } => Some(SurfaceStyle::Filled { color }),
            SurfaceStyle::FilledOutlined { fill_color, .. } => {
                Some(SurfaceStyle::Filled { color: fill_color })
            }
            SurfaceStyle::Outlined { .. } => None,
        };
        if let Some(background) = background {
            record_surface_style(input, &self.args, &background, RippleProps::default());
        }
        content.draw(input);
    }
}

fn record_surface_style(
    input: &mut tessera_ui::layout::RenderInput<'_>,
    args: &SurfaceResolvedArgs,
    style: &SurfaceStyle,
    ripple: RippleProps,
) {
    let mut metadata = input.metadata_mut();
    let size = metadata.computed_data().expect("surface draw bounds");
    if let Some(simple) = try_build_simple_rect_command(args, style, ripple) {
        metadata.fragment_mut().push_draw_command(simple);
    } else {
        let drawable =
            build_shape_command(args, style, ripple, PxSize::new(size.width, size.height));
        metadata.fragment_mut().push_draw_command(drawable);
    }
}

#[derive(Clone, PartialEq)]
struct SurfaceForeground(SurfaceLayout);

impl tessera_ui::DrawModifierNode for SurfaceForeground {
    fn draw(
        &self,
        ctx: &mut tessera_ui::DrawModifierContext<'_, '_>,
        content: &mut dyn tessera_ui::DrawModifierContent,
    ) {
        let policy = &self.0;
        let live = policy
            .interaction_state
            .map(|state| state.get())
            .unwrap_or_default();
        let visual = resolve_visual_interaction(
            live,
            policy.args.presentation_state,
            policy.args.enabled,
            policy.focus_visible,
        );
        let alpha = if policy.args.enabled && policy.args.show_state_layer {
            policy
                .state_layer_alpha
                .map(|state| state.get().value as f32)
                .unwrap_or_else(|| visual.state_layer_alpha())
        } else {
            0.0
        };
        let mut ripple = if policy.args.enabled {
            policy
                .ripple
                .map(|animation| build_ripple_props(&policy.args, animation))
                .unwrap_or_default()
        } else {
            RippleProps::default()
        };
        if policy.args.enabled
            && policy.args.show_ripple
            && live == InteractionState::new()
            && policy.args.presentation_state == Some(InteractionVisualState::Pressed)
            && let Some(presentation) = policy.args.presentation_ripple
        {
            ripple = presentation.props(policy.args.ripple_color, policy.args.ripple_bounded);
        }
        let style = match policy.args.style {
            SurfaceStyle::Filled { .. } => SurfaceStyle::Filled {
                color: Color::TRANSPARENT,
            },
            SurfaceStyle::Outlined { color, width } => SurfaceStyle::FilledOutlined {
                fill_color: Color::TRANSPARENT,
                border_color: color,
                border_width: width,
            },
            SurfaceStyle::FilledOutlined {
                border_color,
                border_width,
                ..
            } => SurfaceStyle::FilledOutlined {
                fill_color: Color::TRANSPARENT,
                border_color,
                border_width,
            },
        };
        if alpha > 0.0 || ripple.alpha > 0.0 || !matches!(style, SurfaceStyle::Filled { .. }) {
            let style =
                apply_state_layer_to_style(&style, policy.args.ripple_color.with_alpha(1.0), alpha);
            record_surface_style(ctx.render_input, &policy.args, &style, ripple);
        }
        content.draw(ctx.render_input);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct SurfaceFocusIndicator(State<SurfaceLayout>);

impl tessera_ui::DrawModifierNode for SurfaceFocusIndicator {
    fn draw(
        &self,
        ctx: &mut tessera_ui::DrawModifierContext<'_, '_>,
        content: &mut dyn tessera_ui::DrawModifierContent,
    ) {
        content.draw(ctx.render_input);
        let policy = self.0.get();
        if !policy.args.show_focus_indicator {
            return;
        }
        let live = policy
            .interaction_state
            .map(|state| state.get())
            .unwrap_or_default();
        let visual = resolve_visual_interaction(
            live,
            policy.args.presentation_state,
            policy.args.enabled,
            policy.focus_visible,
        );
        if visual.is_focused() && (!live.is_focused() || policy.focus_visible == Some(true)) {
            record_focus_indicator(ctx.render_input, policy.args.shape, policy.scheme.secondary);
        }
    }
}

pub(crate) fn record_focus_indicator(
    input: &mut tessera_ui::layout::RenderInput<'_>,
    shape: Shape,
    color: Color,
) {
    let mut metadata = input.metadata_mut();
    let bounds = metadata
        .computed_data()
        .expect("surface focus indicator bounds");
    let (command, size, position) =
        focus_indicator_geometry(shape, PxSize::new(bounds.width, bounds.height), color);
    let fragment = metadata.fragment_mut();
    let index = fragment.push_draw_command(command);
    let op = &mut fragment.ops_mut()[index as usize];
    op.position_override = Some(position);
    op.size_override = Some(size);
}

fn focus_indicator_geometry(
    shape: Shape,
    body_size: PxSize,
    color: Color,
) -> (ShapeCommand, PxSize, PxPosition) {
    let expansion = Dp(10.0).to_px();
    let outset = expansion.to_f32() / 2.0;
    let size = PxSize::new(body_size.width + expansion, body_size.height + expansion);
    let command = match shape.resolve_for_size(body_size) {
        ResolvedShape::Rounded {
            corner_radii,
            corner_g2,
        } => ShapeCommand::OutlinedRect {
            color,
            corner_radii: corner_radii.map(|radius| radius + outset),
            corner_g2,
            border_width: Dp(3.0).to_pixels_f32(),
        },
        ResolvedShape::Ellipse => ShapeCommand::OutlinedEllipse {
            color,
            border_width: Dp(3.0).to_pixels_f32(),
        },
    };
    (command, size, PxPosition::from_f32_xy(-outset, -outset))
}

#[tessera]
fn surface_foreground(paint: Option<State<SurfaceLayout>>) {
    let paint = paint.expect("surface foreground paint").get();
    if paint.has_foreground() {
        layout(Stack).draw(SurfaceForeground(paint));
    }
}

struct SurfaceBlockInputPointerModifierNode;

impl PointerInputModifierNode for SurfaceBlockInputPointerModifierNode {
    fn receives_consumed(&self) -> bool {
        true
    }

    fn on_pointer_input(&self, mut input: PointerInput<'_>) {
        let is_cursor_in_surface = input
            .cursor_position_rel
            .map(|pos| is_position_inside_bounds(input.computed_data, pos))
            .unwrap_or(false);
        if is_cursor_in_surface {
            input.block_cursor();
        }
    }
}

fn apply_surface_block_input_modifier(base: Modifier, block_input: bool) -> Modifier {
    if block_input {
        base.push_pointer_input(SurfaceBlockInputPointerModifierNode)
    } else {
        base
    }
}

#[tessera]
fn surface_content(
    resolved: Option<SurfaceResolvedArgs>,
    interaction_state: Option<State<InteractionState>>,
    ripple_state: Option<State<RippleState>>,
) {
    let surface = resolved.expect("surface_content requires resolved args");
    let focus_visible = surface
        .focus_requester
        .map(|requester| requester.is_focus_visible());
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let parent_absolute_elevation = use_context::<AbsoluteTonalElevation>()
        .map(|e| e.get().current)
        .unwrap_or_else(|| AbsoluteTonalElevation::default().current);
    let absolute_tonal_elevation = Dp(parent_absolute_elevation.0 + surface.tonal_elevation.0);
    let inherited_content_color = use_context::<ContentColor>()
        .map(|c| c.get().current)
        .unwrap_or_else(|| ContentColor::default().current);
    let content_color = surface
        .content_color
        .unwrap_or_else(|| match &surface.style {
            SurfaceStyle::Filled { color } => {
                content_color_for(*color, &scheme).unwrap_or(inherited_content_color)
            }
            SurfaceStyle::FilledOutlined { fill_color, .. } => {
                content_color_for(*fill_color, &scheme).unwrap_or(inherited_content_color)
            }
            SurfaceStyle::Outlined { .. } => inherited_content_color,
        });
    let clickable = surface.on_click.is_some() || surface.on_long_click.is_some();
    let interactive = surface.enabled && clickable;

    let live_interaction = interaction_state
        .map(|state| state.get())
        .unwrap_or_default();
    let mut ripple = None;
    if surface.show_ripple
        && let Some(ripple_state) = ripple_state
    {
        if interaction_state.is_some()
            && !live_interaction.is_pressed()
            && ripple_state.with(RippleState::is_pressed)
        {
            ripple_state.with_mut(RippleState::release);
        }
        ripple = ripple_state.with(RippleState::animation);
        if ripple.is_some() {
            launch_once(run_frames(ripple_state, RippleState::advance));
        }
    }

    let visual = resolve_visual_interaction(
        live_interaction,
        surface.presentation_state,
        surface.enabled,
        focus_visible,
    );
    let target_state_alpha = if surface.enabled && surface.show_state_layer {
        f64::from(visual.state_layer_alpha())
    } else {
        0.0
    };
    let state_layer_alpha = remember(|| Scalar::with_tolerance(target_state_alpha, 0.001));
    let snap_state_layer =
        !surface.enabled || !surface.show_state_layer || surface.presentation_state.is_some();
    if snap_state_layer {
        if state_layer_alpha
            .with(|scalar| scalar.value != target_state_alpha || scalar.is_animating())
        {
            state_layer_alpha.with_mut(|scalar| scalar.snap(target_state_alpha));
        }
    } else {
        launch(target_state_alpha.to_bits(), async move {
            if state_layer_alpha
                .with(|scalar| scalar.value == target_state_alpha && !scalar.is_animating())
            {
                return;
            }
            let mut target = Some(target_state_alpha);
            run_frames(state_layer_alpha, move |scalar, now| {
                if let Some(target) = target.take() {
                    scalar.retarget(target, Spec::FastEffects, now);
                }
                scalar.advance(now);
                scalar.is_animating()
            })
            .await;
        });
    }

    let layout_args = surface.clone();
    let mut modifier =
        apply_surface_block_input_modifier(Modifier::new(), !interactive && surface.block_input);
    if let Some(elevation) = surface.elevation
        && elevation.0 > 0.0
    {
        modifier = modifier.shadow(
            &scheme,
            &ShadowArgs {
                elevation,
                shape: surface.shape,
                clip: false,
                ..Default::default()
            },
        );
    }
    let policy = SurfaceLayout {
        args: layout_args,
        interaction_state,
        ripple_state,
        state_layer_alpha: Some(state_layer_alpha),
        scheme,
        absolute_tonal_elevation,
        ripple,
        focus_visible,
    };
    let current_context = (absolute_tonal_elevation, content_color, policy.args.child);
    let context = remember(|| current_context);
    if context.with(|value| value != &current_context) {
        context.set(current_context);
    }
    let current = policy;
    let live = remember(|| current.clone());
    if live.with(|value| value != &current) {
        live.set(current);
    }
    layout(Stack)
        .modifier(modifier)
        .draw(SurfaceFocusIndicator(live))
        .child(move || {
            let policy = live.get();
            let modifier = if policy.args.clip_content {
                Modifier::new().clip_shape(policy.args.shape)
            } else {
                Modifier::new()
            };
            tessera_ui::layout::layout(policy.clone())
                .modifier(modifier)
                .draw(policy)
                .child(move || {
                    let (absolute_tonal_elevation, content_color, child) = context.get();
                    provide_context(
                        AbsoluteTonalElevation {
                            current: absolute_tonal_elevation,
                        },
                        || {
                            provide_context(
                                ContentColor {
                                    current: content_color,
                                },
                                || {
                                    if let Some(child) = child.as_ref() {
                                        child.render();
                                    }
                                },
                            );
                        },
                    );
                    surface_foreground().paint(live);
                });
        });
}

/// # surface
///
/// Renders a styled container for content with optional interaction.
///
/// ## Usage
///
/// Wrap content to provide a visual background, shape, and optional click
/// handling with a ripple effect.
///
/// ## Parameters
///
/// - `modifier` — optional modifier chain applied to the surface subtree.
/// - `style` — optional visual style of the surface.
/// - `shape` — optional geometric outline of the surface.
/// - `clip_content` — clip the surface and its descendants to the shape while
///   preserving the outer shadow.
/// - `elevation` — optional shadow elevation.
/// - `tonal_elevation` — optional tonal elevation tint for theme surfaces.
/// - `content_color` — optional explicit content color override.
/// - `content_alignment` — optional child alignment within the surface bounds.
/// - `propagate_min_constraints` — pass the surface's minimum size constraints
///   to its content. Off by default.
/// - `enabled` — optional interactive enabled flag.
/// - `on_long_click` — optional stationary long-press action; also available
///   through the context-menu key, Shift+F10, and accessibility context action.
///   A successful long press suppresses the release click.
/// - `on_click` — optional click callback.
/// - `ripple_color` — optional ripple color.
/// - `ripple_bounded` — optional bounded-ripple flag.
/// - `ripple_radius` — optional explicit ripple radius.
/// - `interaction_state` — optional shared interaction state.
/// - `presentation_state` — optional visual interaction; live input and
///   disabled styling take precedence.
/// - `presentation_ripple` — optional static circular ripple for an idle
///   pressed presentation.
/// - `show_focus_indicator` — show a 3dp focus-visible outline with a 2dp gap; defaults
///   to false.
/// - `show_state_layer` — optional state-layer visibility flag.
/// - `show_ripple` — optional ripple visibility flag.
/// - `ripple_state` — optional shared ripple state.
/// - `block_input` — optional input-blocking flag.
/// - `accessibility_toggled` — optional selection state for toggle controls.
/// - `accessibility_role` — optional accessibility role.
/// - `accessibility_label` — optional accessibility label.
/// - `accessibility_description` — optional accessibility description.
/// - `accessibility_focusable` — optional accessibility focusable flag.
/// - `focus_requester` — optional externally managed focus requester.
/// - `focus_properties` — optional focus properties.
/// - `child` — optional child render slot.
///
/// ## Examples
///
/// ```
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
/// use tessera_components::md3::{surface::surface, text::text};
/// use tessera_foundation::modifier::{ModifierExt as _, Padding};
/// use tessera_ui::{Dp, LayoutResult, Modifier};
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
///
/// # material_theme()
/// #     .theme(|| MaterialTheme::default())
/// #     .child(|| {
/// surface()
///     .modifier(Modifier::new().padding(Padding::all(Dp(16.0))))
///     .on_click(|| println!("Surface was clicked!"))
///     .child(|| {
///         text("Click me");
///     });
/// # });
/// # }
/// ```
/// Renders a styled surface container.
#[tessera]
pub fn surface(
    modifier: Option<Modifier>,
    style: Option<SurfaceStyle>,
    shape: Option<Shape>,
    clip_content: Option<bool>,
    elevation: Option<Dp>,
    tonal_elevation: Option<Dp>,
    content_color: Option<Color>,
    content_alignment: Option<Alignment>,
    propagate_min_constraints: Option<bool>,
    enabled: Option<bool>,
    on_click: Option<Callback>,
    on_long_click: Option<Callback>,
    ripple_color: Option<Color>,
    ripple_bounded: Option<bool>,
    ripple_radius: Option<Dp>,
    interaction_state: Option<State<InteractionState>>,
    presentation_state: Option<InteractionVisualState>,
    presentation_ripple: Option<RipplePresentation>,
    show_focus_indicator: Option<bool>,
    show_state_layer: Option<bool>,
    show_ripple: Option<bool>,
    ripple_state: Option<State<RippleState>>,
    block_input: Option<bool>,
    accessibility_role: Option<Role>,
    accessibility_toggled: Option<Toggled>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
    accessibility_focusable: Option<bool>,
    focus_requester: Option<FocusRequester>,
    focus_properties: Option<FocusProperties>,
    child: Option<RenderSlot>,
) {
    let theme = use_context::<MaterialTheme>().expect("MaterialTheme must be provided");
    let is_simple_filled = on_click.is_none()
        && on_long_click.is_none()
        && interaction_state.is_none()
        && ripple_state.is_none()
        && presentation_state.is_none()
        && presentation_ripple.is_none()
        && !show_focus_indicator.unwrap_or(false)
        && elevation.is_none_or(|e| e.0 <= 0.0)
        && matches!(&style, None | Some(SurfaceStyle::Filled { .. }));
    if is_simple_filled {
        let shape = shape.unwrap_or_default();
        let clip_content = clip_content.unwrap_or(false);
        let tonal_elevation = tonal_elevation.unwrap_or(Dp(0.0));
        let content_alignment = content_alignment.unwrap_or_default();
        let propagate_min_constraints = propagate_min_constraints.unwrap_or(false);
        let enabled = enabled.unwrap_or(true);
        let block_input = block_input.unwrap_or(false);
        let parent_absolute_elevation = use_context::<AbsoluteTonalElevation>()
            .map(|e| e.get().current)
            .unwrap_or_else(|| AbsoluteTonalElevation::default().current);
        let absolute_tonal_elevation = Dp(parent_absolute_elevation.0 + tonal_elevation.0);
        let inherited_content_color = use_context::<ContentColor>()
            .map(|c| c.get().current)
            .unwrap_or_else(|| ContentColor::default().current);
        let (effective_color, resolved_content_color) = theme.with(|t| {
            let scheme = &t.color_scheme;
            let base_color = match style {
                Some(SurfaceStyle::Filled { color }) => color,
                _ => scheme.surface,
            };
            let effective_style = apply_tonal_elevation_to_style(
                &SurfaceStyle::Filled { color: base_color },
                scheme,
                absolute_tonal_elevation,
            );
            let effective_color = match effective_style {
                SurfaceStyle::Filled { color } => color,
                _ => base_color,
            };
            let resolved_content_color = content_color.unwrap_or_else(|| {
                content_color_for(base_color, scheme).unwrap_or(inherited_content_color)
            });
            (effective_color, resolved_content_color)
        });
        let mut modifier = modifier.unwrap_or_default();
        if block_input {
            modifier = modifier.block_touch_propagation();
        }
        let has_semantics = accessibility_toggled.is_some()
            || accessibility_role.is_some()
            || accessibility_label.is_some()
            || accessibility_description.is_some()
            || accessibility_focusable.is_some();
        if has_semantics {
            modifier = modifier.push_semantics(SurfaceSemantics {
                role: accessibility_role,
                label: accessibility_label,
                description: accessibility_description,
                focusable: accessibility_focusable,
                disabled: !enabled,
                toggled: accessibility_toggled,
            });
        }
        if clip_content {
            modifier = modifier.clip_shape(shape);
        }
        if effective_color.a > 0.0 {
            modifier = modifier.background_with_shape(effective_color, shape);
        }
        let provide_elevation = tonal_elevation.0 != 0.0;
        let provide_color = resolved_content_color != inherited_content_color;
        let layout_call = tessera_ui::layout::layout(SimpleSurfaceLayout {
            content_alignment,
            propagate_min_constraints,
        })
        .modifier(modifier);
        match (provide_elevation, provide_color) {
            (false, false) => {
                layout_call.child(child.unwrap_or_else(RenderSlot::empty));
            }
            (true, false) => {
                layout_call.child(move || {
                    provide_context(
                        AbsoluteTonalElevation {
                            current: absolute_tonal_elevation,
                        },
                        || {
                            if let Some(child) = child.as_ref() {
                                child.render();
                            }
                        },
                    );
                });
            }
            (false, true) => {
                layout_call.child(move || {
                    provide_context(
                        ContentColor {
                            current: resolved_content_color,
                        },
                        || {
                            if let Some(child) = child.as_ref() {
                                child.render();
                            }
                        },
                    );
                });
            }
            (true, true) => {
                layout_call.child(move || {
                    provide_context(
                        AbsoluteTonalElevation {
                            current: absolute_tonal_elevation,
                        },
                        || {
                            provide_context(
                                ContentColor {
                                    current: resolved_content_color,
                                },
                                || {
                                    if let Some(child) = child.as_ref() {
                                        child.render();
                                    }
                                },
                            );
                        },
                    );
                });
            }
        }
        return;
    }
    let scheme = theme.get().color_scheme;
    let ripple_color = if let Some(color) = ripple_color {
        color
    } else {
        use_context::<ContentColor>()
            .map(|color| color.get().current)
            .unwrap_or(scheme.on_surface)
    };
    let mut resolved = SurfaceResolvedArgs {
        modifier: modifier.unwrap_or_default(),
        style: style.unwrap_or(SurfaceStyle::Filled {
            color: scheme.surface,
        }),
        shape: shape.unwrap_or_default(),
        clip_content: clip_content.unwrap_or(false),
        elevation,
        tonal_elevation: tonal_elevation.unwrap_or(Dp(0.0)),
        content_color,
        content_alignment: content_alignment.unwrap_or_default(),
        propagate_min_constraints: propagate_min_constraints.unwrap_or(false),
        enabled: enabled.unwrap_or(true),
        on_click,
        on_long_click,
        ripple_color,
        ripple_bounded: ripple_bounded.unwrap_or(true),
        ripple_radius,
        interaction_state,
        presentation_state,
        presentation_ripple: presentation_ripple.map(RipplePresentation::sanitized),
        show_focus_indicator: show_focus_indicator.unwrap_or(false),
        show_state_layer: show_state_layer.unwrap_or(true),
        show_ripple: show_ripple.unwrap_or(true),
        ripple_state,
        block_input: block_input.unwrap_or(false),
        accessibility_role,
        accessibility_toggled,
        accessibility_label,
        accessibility_description,
        focus_requester,
        focus_properties,
        child,
    };
    let mut modifier = resolved.modifier.clone();
    let clickable = resolved.on_click.is_some() || resolved.on_long_click.is_some();
    let interactive = resolved.enabled && clickable;
    let internal_focus_requester = remember(FocusRequester::new).get();
    let bound_focus_requester = resolved.focus_requester.unwrap_or(internal_focus_requester);
    if interactive {
        resolved.focus_requester = Some(bound_focus_requester);
    }
    let interaction_state = if let Some(state) = resolved.interaction_state {
        Some(state)
    } else if interactive {
        Some(remember(InteractionState::new))
    } else {
        None
    };
    let ripple_state = if resolved.show_ripple {
        if let Some(state) = resolved.ripple_state {
            Some(state)
        } else if interactive {
            Some(remember(RippleState::new))
        } else {
            None
        }
    } else {
        None
    };
    let _owner = if interactive {
        let input = SurfaceInputOwner {
            interaction: interaction_state,
            ripple: ripple_state,
        };
        let owner = remember(|| SurfaceInputLease(input));
        let previous = owner.with(|lease| lease.0);
        if previous != input {
            previous.release();
            owner.with_mut(|lease| lease.0 = input);
        }
        Some(owner)
    } else {
        None
    };
    let has_semantics = resolved.accessibility_toggled.is_some()
        || resolved.accessibility_role.is_some()
        || resolved.accessibility_label.is_some()
        || resolved.accessibility_description.is_some()
        || accessibility_focusable.is_some();

    if clickable {
        modifier = modifier.minimum_interactive_component_size();
    }

    if interactive {
        let ripple_spec = RippleSpec {
            bounded: resolved.ripple_bounded,
            radius: resolved.ripple_radius,
        };
        let press_handler = ripple_state.map(|state| {
            let spec = ripple_spec;
            move |ctx: PointerEventContext| {
                state.with_mut(|s| {
                    s.start_animation_with_spec(ctx.normalized_pos, ctx.size, spec, ctx.timestamp);
                });
            }
        });
        let release_handler = ripple_state
            .map(|state| move |_ctx: PointerEventContext| state.with_mut(|s| s.release()));
        let clickable_args = CombinedClickableArgs {
            on_click: resolved.on_click,
            on_long_click: resolved.on_long_click,
            enabled: resolved.enabled,
            block_input: resolved.block_input,
            on_press: press_handler.map(Into::into),
            on_release: release_handler.map(Into::into),
            role: resolved.accessibility_role,
            label: resolved.accessibility_label.clone(),
            description: resolved.accessibility_description.clone(),
            interaction_state,
            focus_requester: Some(bound_focus_requester),
            focus_properties: resolved.focus_properties,
        };

        modifier = modifier.combined_clickable(clickable_args);
    } else if resolved.block_input {
        modifier = modifier.block_touch_propagation();
    }

    if !interactive && has_semantics {
        let semantics = SurfaceSemantics {
            role: resolved.accessibility_role,
            label: resolved.accessibility_label.clone(),
            description: resolved.accessibility_description.clone(),
            focusable: accessibility_focusable,
            disabled: !resolved.enabled,
            toggled: resolved.accessibility_toggled,
        };
        modifier = modifier.push_semantics(semantics);
    }

    if interactive && resolved.accessibility_toggled.is_some() {
        modifier = modifier.push_semantics(SurfaceToggleSemantics(resolved.accessibility_toggled));
    }

    layout(Stack).modifier(modifier).child(move || {
        surface_content()
            .resolved(resolved.clone())
            .interaction_state_optional(interaction_state)
            .ripple_state_optional(ripple_state);
    });
}

struct SurfaceToggleSemantics(Option<Toggled>);

struct SurfaceSemantics {
    role: Option<Role>,
    label: Option<String>,
    description: Option<String>,
    focusable: Option<bool>,
    disabled: bool,
    toggled: Option<Toggled>,
}

impl SemanticsModifierNode for SurfaceSemantics {
    fn apply(
        &self,
        node: &mut AccessibilityNode,
        handler: &mut Option<AccessibilityActionHandler>,
    ) {
        if let Some(role) = self.role {
            node.role = Some(role);
        }
        if let Some(label) = &self.label {
            node.label = Some(label.clone());
        }
        if let Some(description) = &self.description {
            node.description = Some(description.clone());
        }
        if let Some(focusable) = self.focusable {
            node.focusable = focusable;
        }
        if let Some(toggled) = self.toggled {
            node.toggled = Some(toggled);
        }
        node.disabled = self.disabled;
        if self.disabled {
            node.actions.clear();
            *handler = None;
        }
    }
}

impl SemanticsModifierNode for SurfaceToggleSemantics {
    fn apply(
        &self,
        accessibility: &mut AccessibilityNode,
        _action_handler: &mut Option<AccessibilityActionHandler>,
    ) {
        accessibility.toggled = self.0;
    }
}

#[cfg(test)]
mod tests {
    use tessera_foundation::modifier::{InteractionState, ModifierExt as _};
    use tessera_ui::{Color, Dp, Modifier, State, remember, tessera, use_context};

    use crate::{
        boxed::boxed,
        column::column,
        md3::{
            button::button,
            theme::{ContentColor, MaterialColorScheme, material_theme},
        },
        modifier::ModifierExt as _,
        row::row,
        spacer::spacer,
    };

    use super::{SurfaceLayout, SurfaceResolvedArgs, SurfaceStyle};

    #[test]
    fn focus_indicator_preserves_measured_stroke_gap_and_corners() {
        crate::test_utils::run_isolated_test(
            "md3::surface::tests::focus_indicator_preserves_measured_stroke_gap_and_corners",
            || {
                use tessera_ui::{Px, PxPosition, PxSize};

                use crate::{pipelines::shape::command::ShapeCommand, shape_def::Shape};

                for (shape, body, expected_size, expected_radii) in [
                    (
                        Shape::CAPSULE,
                        PxSize::new(Px(56), Px(56)),
                        PxSize::new(Px(66), Px(66)),
                        [33.0; 4],
                    ),
                    (
                        Shape::rounded_rectangle(Dp(12.0)),
                        PxSize::new(Px(100), Px(40)),
                        PxSize::new(Px(110), Px(50)),
                        [17.0; 4],
                    ),
                ] {
                    let (command, size, position) =
                        super::focus_indicator_geometry(shape, body, Color::RED);
                    assert_eq!(size, expected_size);
                    assert_eq!(position, PxPosition::from_f32_xy(-5.0, -5.0));
                    let ShapeCommand::OutlinedRect {
                        border_width,
                        corner_radii,
                        ..
                    } = command
                    else {
                        panic!("rounded containers require a rounded focus outline");
                    };
                    assert_eq!(border_width, 3.0);
                    assert_eq!(corner_radii, expected_radii);
                }
            },
        );
    }

    #[derive(Clone, Default)]
    struct ColorFixture {
        enabled: Option<State<bool>>,
        content: Color,
    }

    #[tessera]
    fn content_color_probe(probe: tessera_ui::testing::TestProbe<ColorFixture>) {
        let color = use_context::<ContentColor>().unwrap().get().current;
        probe.with_mut(|observed| observed.content = color);
    }

    #[tessera]
    fn changing_button_fixture(probe: tessera_ui::testing::TestProbe<ColorFixture>) {
        let enabled = remember(|| false);
        probe.with_mut(|observed| observed.enabled = Some(enabled));
        material_theme().child(move || {
            let probe = probe.clone();
            button().text().enabled(enabled.get()).child(move || {
                content_color_probe(probe.clone());
            });
        });
    }

    #[test]
    fn enabling_a_button_updates_inherited_content_color() {
        use tessera_ui::testing::UiTest;

        let probe = tessera_ui::testing::TestProbe::default();
        let mut session = UiTest::new().content(|| changing_button_fixture(probe.clone()));
        session.frame();
        let disabled = probe.get().content;
        probe.get().enabled.unwrap().set(true);
        session.frames(3);
        assert_ne!(probe.get().content, disabled);
        assert_eq!(probe.get().content, MaterialColorScheme::default().primary);
    }

    fn layout_with_style(style: SurfaceStyle) -> SurfaceLayout {
        SurfaceLayout {
            args: SurfaceResolvedArgs {
                style,
                ..SurfaceResolvedArgs::default()
            },
            interaction_state: None,
            ripple_state: None,
            state_layer_alpha: None,
            ripple: None,
            focus_visible: None,
            scheme: MaterialColorScheme::default(),
            absolute_tonal_elevation: Dp(0.0),
        }
    }

    fn outlined_track() -> SurfaceStyle {
        SurfaceStyle::FilledOutlined {
            fill_color: Color::new(0.1, 0.2, 0.3, 1.0),
            border_color: Color::new(0.4, 0.5, 0.6, 1.0),
            border_width: Dp(1.0),
        }
    }

    #[test]
    fn surface_layout_equality_tracks_style_changes() {
        let outlined = layout_with_style(outlined_track());
        let filled = layout_with_style(SurfaceStyle::Filled {
            color: Color::new(0.9, 0.1, 0.1, 1.0),
        });

        assert!(outlined != filled);
        assert!(outlined == layout_with_style(outlined_track()));
    }

    #[tessera]
    fn transparent_state_layer_pair(style: SurfaceStyle, reference: SurfaceStyle) {
        let interaction = remember(|| {
            let mut state = InteractionState::new();
            state.set_hovered(true);
            state
        });
        row().children(move || {
            super::surface()
                .modifier(Modifier::new().required_size(Dp(64.0), Dp(64.0)))
                .style(style.clone())
                .shape(crate::shape_def::Shape::RECTANGLE)
                .ripple_color(Color::BLUE)
                .interaction_state(interaction)
                .show_ripple(false);
            spacer().modifier(Modifier::new().width(Dp(8.0)));
            super::surface()
                .modifier(Modifier::new().required_size(Dp(64.0), Dp(64.0)))
                .style(reference.clone())
                .shape(crate::shape_def::Shape::RECTANGLE)
                .show_state_layer(false)
                .show_ripple(false);
        });
    }

    #[tessera]
    fn transparent_state_layers_fixture() {
        material_theme().child(|| {
            boxed()
                .modifier(Modifier::new().fill_max_size().background(Color::WHITE))
                .children(|| {
                    column().children(|| {
                        for style in 0..3 {
                            let fill = |color| match style {
                                0 => SurfaceStyle::Filled { color },
                                _ => SurfaceStyle::FilledOutlined {
                                    fill_color: color,
                                    border_color: Color::RED,
                                    border_width: Dp(1.0),
                                },
                            };
                            let base = if style == 1 {
                                SurfaceStyle::Outlined {
                                    color: Color::RED,
                                    width: Dp(1.0),
                                }
                            } else {
                                fill(Color::TRANSPARENT)
                            };
                            transparent_state_layer_pair(base, fill(Color::BLUE.with_alpha(0.08)));
                            spacer().modifier(Modifier::new().height(Dp(8.0)));
                        }
                    });
                });
        });
    }

    fn check_transparent_state_layers() {
        let mut renderer = tessera_ui::testing::UiTest::new()
            .viewport(200, 240)
            .rendered(crate::TesseraComponents)
            .content(transparent_state_layers_fixture);
        for frames in [2, 8] {
            renderer.frames(frames);
            let pixels = renderer.read_pixels();
            for y in [32usize, 104, 176] {
                let actual = (y * 200 + 32) * 4;
                let reference = (y * 200 + 104) * 4;
                assert_eq!(
                    &pixels[actual..actual + 4],
                    &pixels[reference..reference + 4],
                    "transparent state layer, y={y}, frames={frames}"
                );
            }
        }
    }

    #[derive(Clone, PartialEq)]
    struct TransparentOutlineSample {
        fill_color: Color,
        ripple_opacity: f32,
    }

    impl tessera_ui::DrawModifierNode for TransparentOutlineSample {
        fn draw(
            &self,
            ctx: &mut tessera_ui::DrawModifierContext<'_, '_>,
            content: &mut dyn tessera_ui::DrawModifierContent,
        ) {
            ctx.render_input
                .metadata_mut()
                .fragment_mut()
                .push_draw_command(
                    crate::pipelines::shape::command::ShapeCommand::RippleFilledOutlinedRect {
                        color: self.fill_color,
                        border_color: Color::new(0.1, 0.4, 0.2, 1.0),
                        corner_radii: [12.0; 4],
                        corner_g2: [2.0; 4],
                        border_width: 3.0,
                        ripple: crate::pipelines::shape::command::RippleProps {
                            center: [0.0, 0.0],
                            radius: 0.6,
                            alpha: self.ripple_opacity,
                            bounded: true,
                            color: Color::BLACK,
                        },
                    },
                );
            content.draw(ctx.render_input);
        }
    }

    #[tessera]
    fn transparent_outline_rgb_sample(fill_color: Color, ripple_opacity: f32) {
        tessera_ui::layout::layout(tessera_ui::layout::Stack)
            .modifier(Modifier::new().required_size(Dp(64.0), Dp(64.0)))
            .draw(TransparentOutlineSample {
                fill_color,
                ripple_opacity,
            });
    }

    #[tessera]
    fn transparent_outline_rgb_fixture() {
        material_theme().child(|| {
            boxed()
                .modifier(
                    Modifier::new()
                        .fill_max_size()
                        .background(Color::WHITE)
                        .padding_all(Dp(8.0)),
                )
                .children(|| {
                    column().children(|| {
                        for opacity in [0.0, 0.25] {
                            row().children(move || {
                                for color in [Color::RED, Color::BLUE] {
                                    transparent_outline_rgb_sample(color.with_alpha(0.0), opacity);
                                    spacer().modifier(Modifier::new().width(Dp(8.0)));
                                }
                            });
                            spacer().modifier(Modifier::new().height(Dp(8.0)));
                        }
                    });
                });
        });
    }

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn transparent_outline_fill_rgb_does_not_affect_border_with_or_without_ripple() {
        crate::test_utils::run_isolated_test(
            "md3::surface::tests::transparent_outline_fill_rgb_does_not_affect_border_with_or_without_ripple",
            || {
                let mut renderer = tessera_ui::testing::UiTest::new()
                    .viewport(160, 160)
                    .rendered(crate::TesseraComponents)
                    .content(transparent_outline_rgb_fixture);
                renderer.frames(4);
                let pixels = renderer.read_pixels();
                let crop = |left: usize, top: usize| {
                    let mut result = Vec::new();
                    for y in top..top + 64 {
                        let offset = (y * 160 + left) * 4;
                        result.extend_from_slice(&pixels[offset..offset + 64 * 4]);
                    }
                    result
                };
                let zero_ripple = crop(8, 8);
                assert!(
                    zero_ripple
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|pixel| pixel[..3] != [255; 3]),
                    "the fixture renders a visible outline"
                );
                for (top, label) in [(8, "zero ripple"), (80, "static ripple")] {
                    let left = crop(8, top);
                    let right = crop(80, top);
                    let difference = left
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(right.as_chunks::<4>().0.iter())
                        .position(|(a, b)| a != b);
                    assert_eq!(
                        difference, None,
                        "transparent hidden RGB must not tint border coverage with {label}"
                    );
                }
                assert_ne!(
                    zero_ripple,
                    crop(8, 80),
                    "the second pair renders a visible native ripple"
                );
            },
        );
    }

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn transparent_state_layers_match_direct_alpha_rendering() {
        check_transparent_state_layers();
    }
}
