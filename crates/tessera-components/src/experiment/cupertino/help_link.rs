//! Circular buttons for contextual help.
//!
//! ## Usage
//!
//! Open documentation or guidance related to the current task.

use tessera_foundation::{
    modifier::{ClickableArgs, InteractionState, ModifierExt as _},
    pointer_gestures::TapGestureConfig,
};
use tessera_ui::{
    AxisConstraint, Callback, Color, ComputedData, Constraint, Dp, DrawModifierContent,
    DrawModifierContext, DrawModifierNode, FocusRequester, LayoutPolicy, LayoutResult,
    MeasurementError, Modifier, PxPosition,
    accesskit::Role,
    launch,
    layout::{MeasureScope, Stack, layout},
    modifier::{CursorModifierExt as _, ModifierCapabilityExt as _},
    remember, tessera, use_context,
    winit::window::CursorIcon,
};

use crate::{
    modifier::ModifierExt as _,
    pipelines::perceptual_fill::{PerceptualFillCommand, PerceptualPath},
    res::I18N,
    shape_def::Shape,
};

use super::{
    choice::ChoiceKeyboard,
    link::OpenUrlAction,
    motion::{Eased, FOCUS_RING, focus_ring, focus_ring_color_for},
    theme::{Appearance, ControlSize, CupertinoTheme},
};

#[cfg(test)]
#[path = "help_link_tests.rs"]
mod tests;

#[derive(Clone, Copy, PartialEq)]
struct HelpLayout {
    diameter: Dp,
}

impl LayoutPolicy for HelpLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self.diameter == other.diameter
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other)
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = scope.parent_constraint();
        let diameter = self.diameter.into();
        let width = parent.width().clamp(diameter);
        let height = parent.height().clamp(diameter);
        let mut result = LayoutResult::new(ComputedData { width, height });
        for child in scope.children() {
            child.measure(
                scope,
                &Constraint::new(
                    AxisConstraint::exact(diameter),
                    AxisConstraint::exact(diameter),
                ),
            )?;
            result.place_child(
                child,
                PxPosition::from_f32_xy(
                    (width - diameter).to_f32() * 0.5,
                    (height - diameter).to_f32() * 0.5,
                ),
            );
        }
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct HelpBackground {
    background: Color,
    foreground: Color,
    diameter: f64,
}

impl DrawModifierNode for HelpBackground {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let scale = self.diameter / 24.0;
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                color: self.background,
                radii: [Dp(self.diameter * 0.5); 2],
                insets: [Dp::ZERO; 4],
                clip_radius: None,
                edge_smoothness: 1.0,
                stroke: None,
                path: Some(PerceptualPath {
                    color: self.foreground,
                    width: Dp(1.505 * scale),
                    points: [
                        [9.262, 9.088],
                        [9.410, 7.901],
                        [10.982, 6.569],
                        [13.373, 7.360],
                        [14.331, 7.734],
                        [15.318, 9.162],
                        [14.671, 9.531],
                        [15.294, 9.755],
                        [14.316, 10.994],
                        [13.766, 11.428],
                        [11.603, 12.928],
                        [11.783, 13.211],
                        [11.735, 14.193],
                    ]
                    .map(|point| point.map(|coordinate| coordinate / 24.0)),
                    dot: [11.763 / 24.0, 17.473 / 24.0],
                    dot_radius: Dp(1.015 * scale),
                }),
                line: None,
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

fn diameter_for(size: ControlSize) -> f64 {
    match size {
        ControlSize::Mini => 16.0,
        ControlSize::Small => 20.0,
        ControlSize::Regular => 24.0,
        ControlSize::Large => 28.0,
        ControlSize::ExtraLarge => 32.0,
    }
}

#[derive(Clone, PartialEq)]
struct HelpAction {
    enabled: bool,
    on_click: Option<Callback>,
    destination: Option<String>,
    open_url: Option<OpenUrlAction>,
}

#[tessera]
fn help_face(background: Color, foreground: Color, diameter: f64, ring_color: Option<Color>) {
    let mut modifier = Modifier::new().push_draw(HelpBackground {
        background,
        foreground,
        diameter,
    });
    if let Some(ring_color) = ring_color {
        modifier = modifier.border_with_shape(Dp(2.0), ring_color, Shape::Ellipse);
    }
    layout(Stack).modifier(modifier);
}

/// # help_link
///
/// Opens contextual help from a circular question-mark button.
///
/// ## Usage
///
/// Offer documentation or explanations without leaving the current workflow.
///
/// ## Parameters
///
/// - `on_click` — action requested by pointer release, Space release, or accessibility.
/// - `destination` — optional help URL forwarded to [`OpenUrlAction`] in context when `on_click`
///   is omitted.
/// - `control_size` — circular diameter (`16` to `32` dp); defaults to [`ControlSize::Regular`]
///   (`24` dp).
/// - `enabled` — input and focus availability; defaults to true.
/// - `window_active` — active-window feedback; defaults to true.
/// - `modifier`, `focus_requester` — layout, semantics, and optional external focus handle.
/// - `accessibility_label`, `accessibility_description` — spoken name (defaults to "Help") and
///   context.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::help_link::help_link;
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn export_help() {
///     help_link().destination("https://example.com/docs/export");
/// }
/// ```
#[tessera]
pub fn help_link(
    on_click: Option<Callback>,
    #[prop(into)] destination: Option<String>,
    control_size: Option<ControlSize>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    focus_requester: Option<FocusRequester>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let enabled = enabled.unwrap_or(true);
    let active = window_active.unwrap_or(true);
    let open_url = use_context::<OpenUrlAction>().map(|action| action.get());
    let next = HelpAction {
        enabled,
        on_click,
        destination,
        open_url,
    };
    let value = remember(|| next.clone());
    if value.with(|current| current != &next) {
        value.set(next);
    }
    let activate = Callback::new(move || {
        let current = value.with(Clone::clone);
        if !current.enabled {
            return;
        }
        if let Some(callback) = current.on_click {
            callback.call();
        } else if let (Some(url), Some(open_url)) = (current.destination, current.open_url) {
            open_url.open(url);
        }
    });
    let requester = if let Some(requester) = focus_requester {
        requester
    } else {
        remember(FocusRequester::new).get()
    };
    let interaction = remember(InteractionState::new);
    let held = remember(|| false);
    if !enabled {
        if held.get() {
            held.set(false);
        }
    } else if held.get() && !requester.is_focused() {
        held.set(false);
    }
    let pressed = enabled
        && active
        && (held.get() || interaction.with(|state| state.is_pressed() && state.is_hovered()));
    let theme = use_context::<CupertinoTheme>()
        .map(|theme| theme.get())
        .unwrap_or_default();
    let dark = theme.appearance == Appearance::Dark;
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    let background = tint.with_alpha(if !enabled {
        0.04
    } else if pressed {
        0.16
    } else {
        0.075
    });
    let foreground = tint.with_alpha(if enabled { 0.85 } else { 0.26 });
    let focused = enabled && active && requester.is_focus_visible();
    let ring = remember(|| Eased::new(0.0, FOCUS_RING));
    launch(focused, focus_ring(ring, focused));
    let ring_fade = if focused {
        ring.with(Eased::value)
    } else {
        0.0
    };
    let ring_color = (ring_fade > 0.0).then(|| focus_ring_color_for(theme.appearance, ring_fade));
    let diameter = diameter_for(control_size.unwrap_or_default());
    let modifier = modifier
        .unwrap_or_default()
        .clickable(ClickableArgs {
            enabled,
            on_click: activate,
            role: Some(Role::Button),
            label: Some(accessibility_label.unwrap_or_else(|| I18N.text("cupertino-help"))),
            description: accessibility_description,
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
        .push_keyboard_input(ChoiceKeyboard {
            enabled,
            held,
            activate,
        })
        .hover_cursor_icon(CursorIcon::Default);
    layout(HelpLayout {
        diameter: Dp(diameter),
    })
    .modifier(modifier)
    .child(move || {
        help_face(background, foreground, diameter).ring_color_optional(ring_color);
    });
}
