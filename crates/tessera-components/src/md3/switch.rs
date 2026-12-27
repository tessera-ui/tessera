//! An interactive toggle switch component.
//!
//! ## Usage
//!
//! Use to control a boolean on/off state.
use tessera_foundation::modifier::{
    InteractionState, InteractionVisualState, ModifierExt as _, PointerEventContext, SemanticsArgs,
    ToggleableArgs,
};
use tessera_ui::{
    AxisConstraint, CallbackWith, Color, ComputedData, Constraint, Dp, FocusRequester,
    LayoutResult, MeasurementError, Modifier, Px, PxPosition, PxSize, RenderSlot, State,
    accesskit::{Role, Toggled},
    launch,
    layout::{MeasureScope, PlacementResult, PlacementScope},
    provide_context, remember, tessera, use_context,
};

use crate::{
    alignment::Alignment,
    animation::{
        Motion, animate_to,
        color_motion::ColorMotion,
        material_motion::{Scalar, Spec},
    },
    boxed::boxed,
    md3::{
        icon::IconSize,
        ripple_state::{RippleSpec, RippleState},
        surface::{SurfaceStyle, resolve_visual_interaction, surface},
        theme::{MaterialAlpha, MaterialColorScheme, MaterialTheme},
    },
    shape_def::Shape,
};

use motion::Geometry;

mod motion;

#[cfg(test)]
const THUMB_TEST_TAG: &str = "__switch_thumb";

/// Material Design 3 defaults for [`switch`].
pub struct SwitchDefaults;

struct SwitchColorInputs {
    track_color: Color,
    track_checked_color: Color,
    track_outline_color: Color,
    thumb_color: Color,
    thumb_checked_color: Color,
    thumb_checked_icon_color: Color,
    thumb_icon_color: Color,
}

struct SwitchStateFlags {
    checked: bool,
    enabled: bool,
}

impl SwitchDefaults {
    /// Default track width.
    pub const WIDTH: Dp = Dp(52.0);
    /// Default track height.
    pub const HEIGHT: Dp = Dp(32.0);
    /// Default state layer size (unbounded ripple/hover target around the
    /// thumb).
    pub const STATE_LAYER_SIZE: Dp = Dp(40.0);
    /// Thumb diameter when checked or when it contains content.
    pub const THUMB_DIAMETER: Dp = Dp(24.0);
    /// Thumb diameter when unchecked and it has no content.
    pub const UNCHECKED_THUMB_DIAMETER: Dp = Dp(16.0);
    /// Thumb diameter when pressed.
    pub const PRESSED_THUMB_DIAMETER: Dp = Dp(28.0);
    /// Default track outline width.
    pub const TRACK_OUTLINE_WIDTH: Dp = Dp(2.0);
    /// Default size of icons rendered inside the thumb.
    pub const ICON_SIZE: Dp = Dp(16.0);

    /// Resolves effective colors for the current state.
    fn resolve_colors(
        inputs: SwitchColorInputs,
        scheme: &MaterialColorScheme,
        flags: SwitchStateFlags,
    ) -> SwitchResolvedColors {
        let mut track_color = if flags.checked {
            inputs.track_checked_color
        } else {
            inputs.track_color
        };
        let mut track_outline_color = if flags.checked {
            Color::TRANSPARENT
        } else {
            inputs.track_outline_color
        };
        let mut thumb_color = if flags.checked {
            inputs.thumb_checked_color
        } else {
            inputs.thumb_color
        };
        let mut icon_color = if flags.checked {
            inputs.thumb_checked_icon_color
        } else {
            inputs.thumb_icon_color
        };

        if !flags.enabled {
            let disabled_container_alpha = MaterialAlpha::DISABLED_CONTAINER;
            let disabled_content_alpha = MaterialAlpha::DISABLED_CONTENT;

            if flags.checked {
                thumb_color = scheme.surface;
                icon_color = scheme
                    .surface
                    .blend_over(scheme.on_surface, disabled_content_alpha);
                track_color = scheme
                    .surface
                    .blend_over(scheme.on_surface, disabled_container_alpha);
                track_outline_color = Color::TRANSPARENT;
            } else {
                thumb_color = scheme
                    .surface
                    .blend_over(scheme.on_surface, disabled_content_alpha);
                icon_color = scheme
                    .surface
                    .blend_over(scheme.surface_container_highest, disabled_content_alpha);
                track_color = scheme
                    .surface
                    .blend_over(scheme.surface_container_highest, disabled_container_alpha);
                track_outline_color = scheme
                    .surface
                    .blend_over(scheme.on_surface, disabled_container_alpha);
            }
        }

        SwitchResolvedColors {
            track_color,
            track_outline_color,
            thumb_color,
            icon_color,
        }
    }
}

struct SwitchResolvedColors {
    track_color: Color,
    track_outline_color: Color,
    thumb_color: Color,
    icon_color: Color,
}

#[derive(Clone, Copy, PartialEq)]
struct SwitchColorsTarget {
    track_color: Color,
    track_outline_color: Color,
    thumb_color: Color,
    icon_color: Color,
    outline_width: f64,
    snap: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct SwitchColorsMotion {
    track_color: ColorMotion,
    track_outline_color: ColorMotion,
    thumb_color: ColorMotion,
    icon_color: ColorMotion,
    outline_width: Scalar,
}

impl SwitchColorsMotion {
    fn new(target: SwitchColorsTarget) -> Self {
        Self {
            track_color: ColorMotion::new(target.track_color),
            track_outline_color: ColorMotion::new(target.track_outline_color),
            thumb_color: ColorMotion::new(target.thumb_color),
            icon_color: ColorMotion::new(target.icon_color),
            outline_width: Scalar::new(target.outline_width),
        }
    }

    fn snap(&mut self, target: SwitchColorsTarget) {
        *self = Self::new(target);
    }

    fn is_animating(&self) -> bool {
        self.track_color.is_animating()
            || self.track_outline_color.is_animating()
            || self.thumb_color.is_animating()
            || self.icon_color.is_animating()
            || self.outline_width.is_animating()
    }
}

impl Motion for SwitchColorsMotion {
    type Target = SwitchColorsTarget;

    fn is_settled_at(&self, target: &SwitchColorsTarget) -> bool {
        !self.is_animating()
            && self.track_color.value() == target.track_color
            && self.track_outline_color.value() == target.track_outline_color
            && self.thumb_color.value() == target.thumb_color
            && self.icon_color.value() == target.icon_color
            && self.outline_width.value == target.outline_width
    }

    fn retarget(&mut self, target: SwitchColorsTarget, now: tessera_ui::time::Instant) {
        self.advance(now);
        self.track_color
            .retarget(target.track_color, Spec::FastEffects, now, target.snap);
        self.track_outline_color.retarget(
            target.track_outline_color,
            Spec::FastEffects,
            now,
            target.snap,
        );
        self.thumb_color
            .retarget(target.thumb_color, Spec::FastEffects, now, target.snap);
        self.icon_color
            .retarget(target.icon_color, Spec::FastEffects, now, target.snap);
        if target.snap {
            self.outline_width.snap(target.outline_width);
        } else {
            self.outline_width
                .retarget(target.outline_width, Spec::FastEffects, now);
        }
    }

    fn advance(&mut self, now: tessera_ui::time::Instant) -> bool {
        self.track_color.advance(now);
        self.track_outline_color.advance(now);
        self.thumb_color.advance(now);
        self.icon_color.advance(now);
        self.outline_width.advance(now);
        self.is_animating()
    }
}

#[derive(Clone, PartialEq)]
struct SwitchLayout {
    track_width: Dp,
    track_height: Dp,
    thumb_diameter: Dp,
    thumb_offset: Dp,
}

impl tessera_ui::LayoutPolicy for SwitchLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        let track = children[0];
        let state_layer = children[1];
        let thumb = children[2];
        let thumb_constraint = Constraint::NONE;
        let track_size = track.measure(input, &thumb_constraint)?;
        let state_layer_size = state_layer.measure(input, &thumb_constraint)?;
        let thumb_size = thumb.measure(input, &thumb_constraint)?;

        let self_width_px = track_size
            .width
            .max(state_layer_size.width)
            .max(thumb_size.width);
        let self_height_px = track_size
            .height
            .max(state_layer_size.height)
            .max(thumb_size.height);
        let track_origin_x = (self_width_px.0 - track_size.width.0) / 2;
        let track_origin_y = (self_height_px.0 - track_size.height.0) / 2;

        let thumb_x = self.thumb_offset.to_px();

        let thumb_center_x = track_origin_x + thumb_x.0 + thumb_size.width.0 / 2;
        let thumb_center_y = track_origin_y + track_size.height.0 / 2;
        let state_layer_x = thumb_center_x - state_layer_size.width.0 / 2;
        let state_layer_y = thumb_center_y - state_layer_size.height.0 / 2;

        result.place_child(
            track,
            PxPosition::new(Px(track_origin_x), Px(track_origin_y)),
        );
        result.place_child(
            thumb,
            PxPosition::new(
                Px(track_origin_x + thumb_x.0),
                Px(track_origin_y + (track_size.height.0 - thumb_size.height.0) / 2),
            ),
        );
        result.place_child(
            state_layer,
            PxPosition::new(Px(state_layer_x), Px(state_layer_y)),
        );

        Ok(result.with_size(ComputedData {
            width: self_width_px,
            height: self_height_px,
        }))
    }

    fn measure_eq(&self, other: &Self) -> bool {
        self.track_width == other.track_width
            && self.track_height == other.track_height
            && self.thumb_diameter == other.thumb_diameter
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other) && self.thumb_offset == other.thumb_offset
    }

    fn place(
        &self,
        input: &PlacementScope<'_>,
        _inner: &PlacementResult,
    ) -> Option<PlacementResult> {
        let mut result = LayoutResult::default();
        let children = input.children();
        if children.len() < 3 {
            return Some(result.into_placement_result());
        }
        let track = children[0];
        let state_layer = children[1];
        let thumb = children[2];
        let track_size = track.size();
        let state_layer_size = state_layer.size();
        let thumb_size = thumb.size();

        let self_width_px = input.size().width;
        let self_height_px = input.size().height;
        let track_origin_x = (self_width_px.0 - track_size.width.0) / 2;
        let track_origin_y = (self_height_px.0 - track_size.height.0) / 2;

        let thumb_x = self.thumb_offset.to_px();

        let thumb_center_x = track_origin_x + thumb_x.0 + thumb_size.width.0 / 2;
        let thumb_center_y = track_origin_y + track_size.height.0 / 2;
        let state_layer_x = thumb_center_x - state_layer_size.width.0 / 2;
        let state_layer_y = thumb_center_y - state_layer_size.height.0 / 2;

        result.place_child(
            track,
            PxPosition::new(Px(track_origin_x), Px(track_origin_y)),
        );
        result.place_child(
            thumb,
            PxPosition::new(
                Px(track_origin_x + thumb_x.0),
                Px(track_origin_y + (track_size.height.0 - thumb_size.height.0) / 2),
            ),
        );
        result.place_child(
            state_layer,
            PxPosition::new(Px(state_layer_x), Px(state_layer_y)),
        );
        Some(result.into_placement_result())
    }
}

#[derive(Clone, PartialEq)]
struct SwitchThumbLayout {
    size: Px,
}

impl tessera_ui::LayoutPolicy for SwitchThumbLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let constraint = Constraint::new(
            AxisConstraint::exact(self.size),
            AxisConstraint::exact(self.size),
        );

        for child in input.children() {
            let _ = child.measure(input, &constraint)?;
            result.place_child(child, PxPosition::ZERO);
        }

        Ok(result.with_size(ComputedData {
            width: self.size,
            height: self.size,
        }))
    }
}

/// # switch
///
/// Render a Material switch for boolean on/off input in settings or forms.
///
/// ## Usage
///
/// Use when you want a standard on/off switch without custom thumb content.
///
/// ## Parameters
///
/// - `modifier` — optional modifier chain applied to the switch subtree.
/// - `focus_requester` — optional handle targeting the switch for focus
///   requests.
/// - `on_toggle` — optional callback invoked when the switch toggles; omit for
///   a noninteractive state display that retains its accessibility value.
/// - `enabled` — optional enabled state; defaults to `true`.
/// - `presentation_state` — optional visual interaction state; live input and
///   disabled state take precedence.
/// - `checked` — whether the switch is on.
/// - `width` — optional track width override.
/// - `height` — optional track height override.
/// - `track_color` — optional track color when unchecked.
/// - `track_checked_color` — optional track color when checked.
/// - `track_outline_color` — optional track outline color when unchecked.
/// - `track_outline_width` — optional outline width.
/// - `thumb_color` — optional thumb color when unchecked.
/// - `thumb_checked_color` — optional thumb color when checked.
/// - `thumb_checked_icon_color` — optional icon color when checked.
/// - `thumb_icon_color` — optional icon color when unchecked.
/// - `accessibility_label` — optional accessibility label.
/// - `accessibility_description` — optional accessibility description.
/// - `child` — optional content rendered at the thumb center; icons default to
///   16dp and inherit the current thumb icon color.
///
/// ## Examples
///
/// ```
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
/// use tessera_components::md3::switch::switch;
/// use tessera_ui::remember;
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// material_theme()
///     .theme(|| MaterialTheme::default())
///     .child(|| {
///         let checked = remember(|| false);
///         switch(checked.get()).on_toggle(move |value| checked.set(value));
///     });
/// # }
/// ```
#[tessera]
pub fn switch(
    checked: bool,
    modifier: Option<Modifier>,
    focus_requester: Option<FocusRequester>,
    on_toggle: Option<CallbackWith<bool, ()>>,
    enabled: Option<bool>,
    presentation_state: Option<InteractionVisualState>,
    width: Option<Dp>,
    height: Option<Dp>,
    track_color: Option<Color>,
    track_checked_color: Option<Color>,
    track_outline_color: Option<Color>,
    track_outline_width: Option<Dp>,
    thumb_color: Option<Color>,
    thumb_checked_color: Option<Color>,
    thumb_checked_icon_color: Option<Color>,
    thumb_icon_color: Option<Color>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
    child: Option<RenderSlot>,
) {
    let focus_requester = if let Some(focus_requester) = focus_requester {
        focus_requester
    } else {
        remember(FocusRequester::new).get()
    };
    let enabled = enabled.unwrap_or(true);
    let interactive = enabled && on_toggle.is_some();
    let interaction_state = if interactive {
        Some(remember(InteractionState::new))
    } else {
        None
    };
    let ripple_state = if interactive {
        Some(remember(RippleState::new))
    } else {
        None
    };

    switch_content(checked)
        .focus_requester(focus_requester)
        .modifier_optional(modifier)
        .on_toggle_optional(on_toggle)
        .enabled(enabled)
        .presentation_state_optional(presentation_state)
        .width_optional(width)
        .height_optional(height)
        .track_color_optional(track_color)
        .track_checked_color_optional(track_checked_color)
        .track_outline_color_optional(track_outline_color)
        .track_outline_width_optional(track_outline_width)
        .thumb_color_optional(thumb_color)
        .thumb_checked_color_optional(thumb_checked_color)
        .thumb_checked_icon_color_optional(thumb_checked_icon_color)
        .thumb_icon_color_optional(thumb_icon_color)
        .accessibility_label_optional(accessibility_label)
        .accessibility_description_optional(accessibility_description)
        .interaction_state_optional(interaction_state)
        .ripple_state_optional(ripple_state)
        .child_optional(child);
}

#[tessera]
#[allow(clippy::too_many_arguments)]
fn switch_content(
    checked: bool,
    modifier: Option<Modifier>,
    focus_requester: Option<FocusRequester>,
    on_toggle: Option<CallbackWith<bool, ()>>,
    enabled: Option<bool>,
    presentation_state: Option<InteractionVisualState>,
    width: Option<Dp>,
    height: Option<Dp>,
    track_color: Option<Color>,
    track_checked_color: Option<Color>,
    track_outline_color: Option<Color>,
    track_outline_width: Option<Dp>,
    thumb_color: Option<Color>,
    thumb_checked_color: Option<Color>,
    thumb_checked_icon_color: Option<Color>,
    thumb_icon_color: Option<Color>,
    accessibility_label: Option<String>,
    accessibility_description: Option<String>,
    interaction_state: Option<State<InteractionState>>,
    ripple_state: Option<State<RippleState>>,
    child: Option<RenderSlot>,
) {
    let enabled = enabled.unwrap_or(true);
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let width = width.unwrap_or(SwitchDefaults::WIDTH);
    let height = height.unwrap_or(SwitchDefaults::HEIGHT);
    let track_color = track_color.unwrap_or(scheme.surface_container_highest);
    let track_checked_color = track_checked_color.unwrap_or(scheme.primary);
    let track_outline_color = track_outline_color.unwrap_or(scheme.outline);
    let track_outline_width = track_outline_width.unwrap_or(SwitchDefaults::TRACK_OUTLINE_WIDTH);
    let visual = resolve_visual_interaction(
        interaction_state
            .map(|state| state.get())
            .unwrap_or_default(),
        presentation_state,
        enabled,
        focus_requester.map(|focus| focus.is_focus_visible()),
    );
    let interacting = visual.is_hovered() || visual.is_focused() || visual.is_pressed();
    let thumb_color = thumb_color.unwrap_or(if interacting {
        scheme.on_surface_variant
    } else {
        scheme.outline
    });
    let thumb_checked_color = thumb_checked_color.unwrap_or(if interacting {
        scheme.primary_container
    } else {
        scheme.on_primary
    });
    let thumb_checked_icon_color = thumb_checked_icon_color.unwrap_or(scheme.on_primary_container);
    let thumb_icon_color = thumb_icon_color.unwrap_or(scheme.surface_container_highest);

    let mut modifier = modifier.unwrap_or_default();

    let interactive = on_toggle.is_some();
    if interactive {
        modifier = modifier.minimum_interactive_component_size();
        let ripple_spec = RippleSpec {
            bounded: false,
            radius: Some(Dp(SwitchDefaults::STATE_LAYER_SIZE.0 / 2.0)),
        };
        let ripple_size = PxSize::new(
            SwitchDefaults::STATE_LAYER_SIZE.to_px(),
            SwitchDefaults::STATE_LAYER_SIZE.to_px(),
        );
        let press_handler = ripple_state.map(|state| {
            let spec = ripple_spec;
            let size = ripple_size;
            move |ctx: PointerEventContext| {
                state.with_mut(|s| {
                    s.start_animation_with_spec(ctx.normalized_pos, size, spec, ctx.timestamp)
                });
            }
        });
        let release_handler = ripple_state
            .map(|state| move |_ctx: PointerEventContext| state.with_mut(|s| s.release()));
        let toggle_args = ToggleableArgs {
            focus_requester,
            value: checked,
            on_value_change: CallbackWith::new(move |checked| {
                if let Some(on_toggle) = on_toggle.as_ref() {
                    on_toggle.call(checked);
                }
            }),
            enabled,
            role: Some(Role::Switch),
            label: accessibility_label.clone(),
            description: accessibility_description.clone(),
            interaction_state,
            on_press: press_handler.map(Into::into),
            on_release: release_handler.map(Into::into),
        };
        modifier = modifier.toggleable(toggle_args);
    } else {
        modifier = modifier.clear_and_set_semantics(SemanticsArgs {
            role: Some(Role::Switch),
            toggled: Some(if checked {
                Toggled::True
            } else {
                Toggled::False
            }),
            label: accessibility_label,
            description: accessibility_description,
            disabled: !enabled,
            ..Default::default()
        });
    }

    let has_thumb_content = child.is_some();
    let is_pressed = visual.is_pressed();
    let colors = SwitchDefaults::resolve_colors(
        SwitchColorInputs {
            track_color,
            track_checked_color,
            track_outline_color,
            thumb_color,
            thumb_checked_color,
            thumb_checked_icon_color,
            thumb_icon_color,
        },
        &scheme,
        SwitchStateFlags { checked, enabled },
    );

    let snap_colors = !enabled || presentation_state.is_some();
    let was_snap_colors = remember(|| snap_colors);
    let target_outline_width = if checked { 0.0 } else { track_outline_width.0 };
    let color_target = SwitchColorsTarget {
        track_color: colors.track_color,
        track_outline_color: colors.track_outline_color,
        thumb_color: colors.thumb_color,
        icon_color: colors.icon_color,
        outline_width: target_outline_width,
        snap: snap_colors,
    };
    let color_motion = remember(|| SwitchColorsMotion::new(color_target));
    if snap_colors || was_snap_colors.get() {
        if !color_motion.with(|motion| motion.is_settled_at(&color_target)) {
            color_motion.with_mut(|motion| motion.snap(color_target));
        }
    } else {
        launch(color_target, animate_to(color_motion, color_target));
    }
    if was_snap_colors.get() != snap_colors {
        was_snap_colors.set(snap_colors);
    }
    let (track_color, track_outline_color, thumb_color, icon_color, outline_width) = color_motion
        .with(|motion| {
            (
                motion.track_color.value(),
                motion.track_outline_color.value(),
                motion.thumb_color.value(),
                motion.icon_color.value(),
                motion.outline_width.value.max(0.0),
            )
        });

    let target_diameter = if is_pressed {
        SwitchDefaults::PRESSED_THUMB_DIAMETER
    } else if has_thumb_content || checked {
        SwitchDefaults::THUMB_DIAMETER
    } else {
        SwitchDefaults::UNCHECKED_THUMB_DIAMETER
    };
    let target_offset = if checked {
        width.0
            - SwitchDefaults::THUMB_DIAMETER.0
            - (height.0 - SwitchDefaults::THUMB_DIAMETER.0) / 2.0
            - if is_pressed {
                track_outline_width.0
            } else {
                0.0
            }
    } else if is_pressed {
        track_outline_width.0
    } else {
        (height.0 - target_diameter.0) / 2.0
    };
    let geometry = remember(|| Geometry::new(target_offset, target_diameter.0));
    if is_pressed
        && !geometry.with(|geometry| geometry.is_settled_at(&(target_offset, target_diameter.0)))
    {
        geometry.set(Geometry::new(target_offset, target_diameter.0));
    }
    launch(
        (target_offset.to_bits(), target_diameter.0.to_bits()),
        animate_to(geometry, (target_offset, target_diameter.0)),
    );
    let thumb_diameter_dp = Dp(geometry.with(|geometry| geometry.diameter.value).max(0.0));
    let thumb_offset = Dp(geometry.with(|geometry| geometry.offset.value));
    let thumb_size_px = thumb_diameter_dp.to_px();
    tessera_ui::layout::layout(SwitchLayout {
        track_width: width,
        track_height: height,
        thumb_diameter: thumb_diameter_dp,
        thumb_offset,
    })
    .modifier(modifier)
    .child(move || {
        let track_style = if outline_width > 0.0 {
            SurfaceStyle::FilledOutlined {
                fill_color: track_color,
                border_color: track_outline_color,
                border_width: Dp(outline_width),
            }
        } else {
            SurfaceStyle::Filled { color: track_color }
        };

        surface()
            .modifier(Modifier::new().size(width, height))
            .style(track_style)
            .shape(Shape::CAPSULE)
            .show_state_layer(false)
            .show_ripple(false)
            .focus_requester_optional(focus_requester)
            .interaction_state_optional(interaction_state)
            .presentation_state_optional(presentation_state)
            .show_focus_indicator(true)
            .enabled(enabled)
            .child(|| {});

        surface()
            .modifier(Modifier::new().size(
                SwitchDefaults::STATE_LAYER_SIZE,
                SwitchDefaults::STATE_LAYER_SIZE,
            ))
            .shape(Shape::Ellipse)
            .style(SurfaceStyle::Filled {
                color: Color::TRANSPARENT,
            })
            .show_state_layer(true)
            .show_ripple(true)
            .ripple_bounded(false)
            .ripple_radius(Dp(SwitchDefaults::STATE_LAYER_SIZE.0 / 2.0))
            .ripple_color(if checked {
                scheme.primary
            } else {
                scheme.on_surface
            })
            .focus_requester_optional(focus_requester)
            .interaction_state_optional(interaction_state)
            .presentation_state_optional(presentation_state)
            .enabled(enabled)
            .ripple_state_optional(ripple_state)
            .child(|| {});
        tessera_ui::layout::layout(SwitchThumbLayout {
            size: thumb_size_px,
        })
        .modifier({
            let modifier = Modifier::new();
            #[cfg(test)]
            let modifier = modifier.semantics(tessera_foundation::modifier::SemanticsArgs {
                test_tag: Some(THUMB_TEST_TAG.to_string()),
                ..Default::default()
            });
            modifier
        })
        .child(move || {
            surface()
                .modifier(Modifier::new().fill_max_size())
                .style(SurfaceStyle::Filled { color: thumb_color })
                .shape(Shape::Ellipse)
                .content_color(icon_color)
                .child(move || {
                    if let Some(child) = child {
                        boxed()
                            .modifier(Modifier::new().fill_max_size())
                            .alignment(Alignment::Center)
                            .children(move || {
                                provide_context(IconSize(SwitchDefaults::ICON_SIZE), move || {
                                    child.render()
                                });
                            });
                    }
                });
        });
    });
}

#[cfg(test)]
mod state_tests;

#[cfg(test)]
mod motion_tests;
