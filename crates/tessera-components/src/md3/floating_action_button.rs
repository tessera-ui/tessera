//! Floating action button component.
//!
//! ## Usage
//!
//! Emphasize a primary action with a prominent floating button.
use tessera_foundation::modifier::{InteractionState, ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Callback, Color, Dp, FocusRequester, Modifier, RenderSlot, State, accesskit::Role, launch,
    provide_context, remember, tessera, time::Instant, use_context, visual_layer,
};

use crate::{
    alignment::Alignment,
    animation::{
        Animatable, Motion, SpringMotion, animate_to,
        color_motion::ColorMotion,
        material_motion::{Scalar, Spec},
    },
    md3::{
        surface::{SurfaceStyle, surface},
        theme::{
            ContentColor, MaterialAlpha, MaterialColorScheme, MaterialShapes, MaterialTheme,
            content_color_for,
        },
    },
    shape_def::Shape,
};

/// Sizes supported by [`floating_action_button`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FloatingActionButtonSize {
    /// Small floating action button (40dp).
    Small,
    /// Standard floating action button (56dp).
    #[default]
    Standard,
    /// Medium floating action button (80dp).
    Medium,
    /// Large floating action button (96dp).
    Large,
}

impl FloatingActionButtonSize {
    fn container_size(self) -> Dp {
        match self {
            FloatingActionButtonSize::Small => FloatingActionButtonDefaults::SMALL_SIZE,
            FloatingActionButtonSize::Standard => FloatingActionButtonDefaults::STANDARD_SIZE,
            FloatingActionButtonSize::Medium => FloatingActionButtonDefaults::MEDIUM_SIZE,
            FloatingActionButtonSize::Large => FloatingActionButtonDefaults::LARGE_SIZE,
        }
    }

    fn icon_size(self) -> Dp {
        match self {
            FloatingActionButtonSize::Small => FloatingActionButtonDefaults::SMALL_ICON_SIZE,
            FloatingActionButtonSize::Standard => FloatingActionButtonDefaults::STANDARD_ICON_SIZE,
            FloatingActionButtonSize::Medium => FloatingActionButtonDefaults::MEDIUM_ICON_SIZE,
            FloatingActionButtonSize::Large => FloatingActionButtonDefaults::LARGE_ICON_SIZE,
        }
    }
}

/// Elevation values used by floating action buttons across interaction states.
#[derive(Clone, PartialEq, Copy, Debug)]
pub struct FloatingActionButtonElevation {
    default_elevation: Dp,
    pressed_elevation: Dp,
    hovered_elevation: Dp,
    focused_elevation: Dp,
}

impl FloatingActionButtonElevation {
    /// Creates a custom elevation profile for a floating action button.
    pub const fn new(
        default_elevation: Dp,
        pressed_elevation: Dp,
        hovered_elevation: Dp,
        focused_elevation: Dp,
    ) -> Self {
        Self {
            default_elevation,
            pressed_elevation,
            hovered_elevation,
            focused_elevation,
        }
    }

    fn tonal_elevation(self) -> Dp {
        self.default_elevation
    }

    fn shadow_elevation(
        self,
        enabled: bool,
        interaction_state: Option<State<InteractionState>>,
        focus_visible: bool,
    ) -> Dp {
        if !enabled {
            return self.default_elevation;
        }

        let Some(state) = interaction_state else {
            return self.default_elevation;
        };

        state.with(|state| {
            if state.is_pressed() {
                self.pressed_elevation
            } else if focus_visible {
                self.focused_elevation
            } else if state.is_hovered() {
                self.hovered_elevation
            } else {
                self.default_elevation
            }
        })
    }
}

fn elevation_motion(elevation: Dp) -> SpringMotion {
    SpringMotion::new(Animatable::spring(
        elevation.0 as f32,
        3800.0_f32.sqrt(),
        1.0,
    ))
}

#[derive(Clone, Copy, PartialEq)]
struct FabVisibilityMotion {
    scale: Scalar,
    opacity: Scalar,
    visible: bool,
}

impl FabVisibilityMotion {
    fn new(visible: bool) -> Self {
        let value = f64::from(visible);
        Self {
            scale: Scalar::with_tolerance(value, 0.001),
            opacity: Scalar::with_tolerance(value, 0.001),
            visible,
        }
    }

    fn is_animating(&self) -> bool {
        self.scale.is_animating() || self.opacity.is_animating()
    }

    fn values(&self) -> (f32, f32) {
        (
            (self.scale.value as f32).max(0.01),
            (self.opacity.value as f32).clamp(0.0, 1.0),
        )
    }
}

impl Motion for FabVisibilityMotion {
    type Target = bool;

    fn is_settled_at(&self, visible: &bool) -> bool {
        let target = f64::from(*visible);
        self.visible == *visible
            && !self.is_animating()
            && self.scale.value == target
            && self.opacity.value == target
    }

    fn retarget(&mut self, visible: bool, now: Instant) {
        let target = f64::from(visible);
        self.visible = visible;
        self.scale.retarget(target, Spec::FastSpatial, now);
        self.opacity.retarget(target, Spec::FastEffects, now);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.scale.advance(now);
        self.opacity.advance(now);
        self.is_animating()
    }
}

#[derive(Clone, Copy, PartialEq)]
struct FabColorsTarget {
    colors: [Color; 2],
    enabled: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct FabColorsMotion {
    channels: [ColorMotion; 2],
    target: FabColorsTarget,
}

impl FabColorsMotion {
    fn new(target: FabColorsTarget) -> Self {
        Self {
            channels: target.colors.map(ColorMotion::new),
            target,
        }
    }

    fn snap(&mut self, target: FabColorsTarget) {
        *self = Self::new(target);
    }

    fn is_animating(&self) -> bool {
        self.channels.iter().any(ColorMotion::is_animating)
    }

    fn value(&self) -> [Color; 2] {
        self.channels.map(|motion| motion.value())
    }
}

impl Motion for FabColorsMotion {
    type Target = FabColorsTarget;

    fn is_settled_at(&self, target: &FabColorsTarget) -> bool {
        self.target == *target && !self.is_animating()
    }

    fn retarget(&mut self, target: FabColorsTarget, now: Instant) {
        self.advance(now);
        let snap = !target.enabled || self.target.enabled != target.enabled;
        for (channel, color) in self.channels.iter_mut().zip(target.colors) {
            channel.retarget(color, Spec::FastEffects, now, snap);
        }
        self.target = target;
    }

    fn advance(&mut self, now: Instant) -> bool {
        for channel in &mut self.channels {
            channel.advance(now);
        }
        self.is_animating()
    }
}

/// Material Design defaults for [`floating_action_button`].
pub struct FloatingActionButtonDefaults;

impl FloatingActionButtonDefaults {
    /// Default container size for a standard floating action button.
    pub const STANDARD_SIZE: Dp = Dp(56.0);
    /// Container size for a small floating action button.
    pub const SMALL_SIZE: Dp = Dp(40.0);
    /// Container size for a medium floating action button.
    pub const MEDIUM_SIZE: Dp = Dp(80.0);
    /// Container size for a large floating action button.
    pub const LARGE_SIZE: Dp = Dp(96.0);
    /// Recommended icon size for a standard floating action button.
    pub const STANDARD_ICON_SIZE: Dp = Dp(24.0);
    /// Recommended icon size for a small floating action button.
    pub const SMALL_ICON_SIZE: Dp = Dp(24.0);
    /// Recommended icon size for a medium floating action button.
    pub const MEDIUM_ICON_SIZE: Dp = Dp(28.0);
    /// Recommended icon size for a large floating action button.
    pub const LARGE_ICON_SIZE: Dp = Dp(36.0);
    /// Default resting elevation for floating action buttons.
    pub const DEFAULT_ELEVATION: Dp = Dp(6.0);
    /// Elevation used while the button is pressed.
    pub const PRESSED_ELEVATION: Dp = Dp(6.0);
    /// Elevation used while the button is hovered.
    pub const HOVERED_ELEVATION: Dp = Dp(8.0);
    /// Elevation used while the button is focused.
    pub const FOCUSED_ELEVATION: Dp = Dp(6.0);

    /// Returns the container size for the provided FAB size.
    pub fn container_size(size: FloatingActionButtonSize) -> Dp {
        size.container_size()
    }

    /// Returns the recommended icon size for the provided FAB size.
    pub fn icon_size(size: FloatingActionButtonSize) -> Dp {
        size.icon_size()
    }

    /// Returns the default shape for the provided FAB size.
    pub fn shape(size: FloatingActionButtonSize) -> Shape {
        shape_from_size(size, &MaterialShapes::default())
    }

    /// Default container color for floating action buttons.
    pub fn container_color(scheme: &MaterialColorScheme) -> Color {
        scheme.primary_container
    }

    /// Default content color for floating action buttons.
    pub fn content_color(scheme: &MaterialColorScheme) -> Color {
        scheme.on_primary_container
    }

    /// Default disabled container color for floating action buttons.
    pub fn disabled_container_color(scheme: &MaterialColorScheme) -> Color {
        scheme
            .on_surface
            .with_alpha(MaterialAlpha::DISABLED_CONTAINER)
    }

    /// Default disabled content color for floating action buttons.
    pub fn disabled_content_color(scheme: &MaterialColorScheme) -> Color {
        scheme
            .on_surface
            .with_alpha(MaterialAlpha::DISABLED_CONTENT)
    }

    /// Default elevation profile for floating action buttons.
    pub fn elevation() -> FloatingActionButtonElevation {
        FloatingActionButtonElevation::new(
            Self::DEFAULT_ELEVATION,
            Self::PRESSED_ELEVATION,
            Self::HOVERED_ELEVATION,
            Self::FOCUSED_ELEVATION,
        )
    }
}

/// # floating_action_button
///
/// Render a floating action button for primary actions and quick access tasks.
///
/// ## Usage
///
/// Use for a screen's most important action, typically shown above the main
/// content.
///
/// ## Parameters
///
/// - `size` - optional floating action button size variant.
/// - `modifier` - modifier chain applied to the button.
/// - `enabled` - optional enabled flag.
/// - `container_color` - optional container color override.
/// - `content_color` - optional content color override.
/// - `shape` - optional shape override.
/// - `elevation` - optional elevation profile override.
/// - `on_click` - optional click callback.
/// - `disabled_container_color` - optional disabled container color override.
/// - `disabled_content_color` - optional disabled content color override.
/// - `interaction_state` - optional shared interaction state.
/// - `ripple_color` - optional ripple tint override.
/// - `accessibility_label` - optional accessibility label.
/// - `accessibility_description` - optional accessibility description.
/// - `content` - optional content render slot, typically an icon.
/// - `visible` - optional visibility flag that animates scale and opacity while
///   keeping the button mounted; defaults to `true`.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::{
///     floating_action_button::floating_action_button,
///     text::text,
///     theme::material_theme,
/// };
/// use tessera_ui::{remember, tessera};
/// #[tessera]
/// fn component() {
///     let clicked = remember(|| false);
///     material_theme().child(move || {
///         floating_action_button()
///             .on_click(move || clicked.set(true))
///             .content(|| text("Add"));
///         text(if clicked.get() { "Item added" } else { "" });
///     });
/// }
///
/// ```
#[tessera]
pub fn floating_action_button(
    size: Option<FloatingActionButtonSize>,
    modifier: Option<Modifier>,
    enabled: Option<bool>,
    container_color: Option<Color>,
    content_color: Option<Color>,
    shape: Option<Shape>,
    elevation: Option<FloatingActionButtonElevation>,
    on_click: Option<Callback>,
    disabled_container_color: Option<Color>,
    disabled_content_color: Option<Color>,
    interaction_state: Option<State<InteractionState>>,
    ripple_color: Option<Color>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
    content: Option<RenderSlot>,
    visible: Option<bool>,
) {
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let size = size.unwrap_or_default();
    let modifier = modifier.unwrap_or_default();
    let enabled = enabled.unwrap_or(true);
    let visible = visible.unwrap_or(true);
    let container_color = container_color
        .unwrap_or_else(|| FloatingActionButtonDefaults::container_color(&theme.color_scheme));
    let elevation = elevation.unwrap_or_else(FloatingActionButtonDefaults::elevation);
    let disabled_container_color = disabled_container_color.unwrap_or_else(|| {
        FloatingActionButtonDefaults::disabled_container_color(&theme.color_scheme)
    });
    let disabled_content_color = disabled_content_color.unwrap_or_else(|| {
        FloatingActionButtonDefaults::disabled_content_color(&theme.color_scheme)
    });
    let shape = shape.unwrap_or_else(|| shape_from_size(size, &theme.shapes));
    let typography = theme.typography;
    let scheme = theme.color_scheme;
    let inherited_content_color = use_context::<ContentColor>()
        .map(|c| c.get().current)
        .unwrap_or_else(|| ContentColor::default().current);
    let size = FloatingActionButtonDefaults::container_size(size);

    let target_container_color = if enabled {
        container_color
    } else {
        disabled_container_color
    };

    let target_content_color = if enabled {
        content_color.unwrap_or_else(|| {
            content_color_for(target_container_color, &scheme).unwrap_or(inherited_content_color)
        })
    } else {
        disabled_content_color
    };

    let colors_target = FabColorsTarget {
        colors: [target_container_color, target_content_color],
        enabled,
    };
    let colors_motion = remember(|| FabColorsMotion::new(colors_target));
    let snap_colors = !enabled || colors_motion.with(|motion| motion.target.enabled != enabled);
    if snap_colors {
        if !colors_motion.with(|motion| motion.is_settled_at(&colors_target)) {
            colors_motion.with_mut(|motion| motion.snap(colors_target));
        }
    } else {
        launch(colors_target, animate_to(colors_motion, colors_target));
    }
    let [container_color, content_color] = colors_motion.with(FabColorsMotion::value);

    let ripple_color = ripple_color.unwrap_or(target_content_color);
    let interactive = enabled && visible && on_click.is_some();
    let interaction_state = if interactive {
        Some(match interaction_state {
            Some(value) => value,
            None => remember(InteractionState::new),
        })
    } else {
        interaction_state
    };
    if !visible
        && let Some(state) = interaction_state
        && state.with(|state| *state != InteractionState::new())
    {
        state.set(InteractionState::new());
    }

    let visibility_motion = remember(|| FabVisibilityMotion::new(visible));
    launch(visible, animate_to(visibility_motion, visible));
    let (layer_scale, layer_opacity) = visibility_motion.with(FabVisibilityMotion::values);

    let focus = remember(FocusRequester::new).get();
    let target_elevation = elevation.shadow_elevation(
        enabled && visible,
        interaction_state,
        focus.is_focus_visible(),
    );
    let motion = remember(|| elevation_motion(target_elevation));
    let target = target_elevation.0 as f32;
    launch(target, animate_to(motion, target));
    let shadow_elevation = Dp(motion.with(SpringMotion::value) as f64);
    let tonal_elevation = elevation.tonal_elevation();
    let mut surface_modifier = modifier.default_min_size(size, size);
    if !visible {
        surface_modifier = surface_modifier.semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        });
    }
    let on_click = visible.then_some(on_click).flatten();

    visual_layer()
        .scale(layer_scale)
        .opacity(layer_opacity)
        .child(move || {
            surface()
                .modifier(surface_modifier.clone())
                .style(SurfaceStyle::Filled {
                    color: container_color,
                })
                .shape(shape)
                .content_alignment(Alignment::Center)
                .content_color(content_color)
                .enabled(enabled && visible)
                .ripple_color(ripple_color)
                .elevation(shadow_elevation)
                .tonal_elevation(tonal_elevation)
                .accessibility_role(Role::Button)
                .accessibility_focusable(enabled && visible)
                .interaction_state_optional(interaction_state)
                .focus_requester(focus)
                .on_click_optional(on_click)
                .accessibility_label_optional(accessibility_label.clone())
                .accessibility_description_optional(accessibility_description.clone())
                .child({
                    move || {
                        provide_context(typography.label_large, move || {
                            if let Some(content) = content.as_ref() {
                                content.render();
                            }
                        });
                    }
                });
        });
}

impl FloatingActionButtonBuilder {
    /// Applies the small floating action button preset.
    pub fn small(&self, on_click: impl Fn() + 'static) -> Self {
        self.on_click(on_click)
            .size(FloatingActionButtonSize::Small)
    }

    /// Applies the large floating action button preset.
    pub fn large(&self, on_click: impl Fn() + 'static) -> Self {
        self.on_click(on_click)
            .size(FloatingActionButtonSize::Large)
    }

    /// Applies the medium floating action button preset.
    pub fn medium(&self, on_click: impl Fn() + 'static) -> Self {
        self.on_click(on_click)
            .size(FloatingActionButtonSize::Medium)
    }
}

fn shape_from_size(size: FloatingActionButtonSize, shapes: &MaterialShapes) -> Shape {
    match size {
        FloatingActionButtonSize::Small => shapes.medium,
        FloatingActionButtonSize::Standard => shapes.large,
        FloatingActionButtonSize::Medium => shapes.large_increased,
        FloatingActionButtonSize::Large => shapes.extra_large,
    }
}

#[cfg(test)]
mod tests {
    use tessera_ui::{Px, PxSize};

    use crate::shape_def::ResolvedShape;

    use super::*;

    #[test]
    fn medium_fab_uses_an_80dp_container_28dp_icon_and_20dp_corners() {
        assert_eq!(
            FloatingActionButtonDefaults::container_size(FloatingActionButtonSize::Medium),
            Dp(80.0)
        );
        assert_eq!(
            FloatingActionButtonDefaults::icon_size(FloatingActionButtonSize::Medium),
            Dp(28.0)
        );
        let ResolvedShape::Rounded {
            corner_radii,
            corner_g2,
        } = FloatingActionButtonDefaults::shape(FloatingActionButtonSize::Medium)
            .resolve_for_size(PxSize::new(Px::new(80), Px::new(80)))
        else {
            panic!("expected rounded rectangle");
        };
        assert_eq!(corner_radii, [20.0; 4]);
        assert_eq!(corner_g2, [2.0; 4]);
    }

    #[test]
    fn elevation_effect_retargets_continuously_and_settles_without_overshoot() {
        use crate::animation::{Motion as _, test_instant as at};

        let mut motion = super::elevation_motion(Dp(6.0));
        motion.retarget(8.0, at(0));
        motion.advance(at(16_666_667));
        let initial = motion.value();
        assert!(initial > 6.0 && initial < 8.0);
        motion.retarget(6.0, at(16_666_667));
        assert_eq!(motion.value(), initial);
        for frame in 2..120 {
            motion.advance(at(frame * 16_666_667));
            assert!(motion.value() >= 6.0 && motion.value() <= 8.0);
        }
        assert!(motion.spring().is_idle());
        assert_eq!(motion.value(), 6.0);
    }
}
