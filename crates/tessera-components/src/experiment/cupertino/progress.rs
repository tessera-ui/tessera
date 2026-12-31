//! Progress views for bounded operations and ongoing activity.
//!
//! ## Usage
//!
//! Show the completion of a bounded operation or indicate that work is ongoing.

use tessera_foundation::modifier::ModifierExt as _;
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, Color, ComputedData, Constraint,
    Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode, LayoutPolicy, LayoutResult,
    MeasurementError, Modifier, Px, PxPosition, RenderSlot, SemanticsModifierNode,
    accesskit::Role,
    layout::{MeasureScope, Stack, layout},
    modifier::ModifierCapabilityExt as _,
    provide_context, tessera, use_context,
};

use crate::{
    alignment::CrossAxisAlignment,
    column::column,
    pipelines::{
        perceptual_fill::PerceptualFillCommand,
        progress_arc::command::{ProgressArcCap, ProgressArcCommand},
    },
    spacer::spacer,
};

use super::{
    progress_indeterminate_bar::{IndeterminateBarSize, indeterminate_progress_bar},
    progress_spinner::progress_spinner,
    theme::{
        AccentColor, Appearance, ContentColor, ControlSize, CupertinoIdiom, CupertinoTheme,
        TextStyle, srgb,
    },
};

#[cfg(test)]
use super::progress_spinner::SpinnerSize;

#[cfg(test)]
#[path = "progress_tests.rs"]
mod tests;

#[derive(Clone, PartialEq)]
struct ProgressSemantics {
    range: Option<(f64, f64, f64)>,
    label: Option<String>,
    description: Option<String>,
}

impl SemanticsModifierNode for ProgressSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.role = Some(Role::ProgressIndicator);
        if let Some((value, min, max)) = self.range {
            node.numeric_value = Some(value);
            node.min_numeric_value = Some(min);
            node.max_numeric_value = Some(max);
        }
        if self.label.is_some() {
            node.label = self.label.clone();
        }
        if self.description.is_some() {
            node.description = self.description.clone();
        }
    }
}

#[derive(Clone, PartialEq)]
struct ProgressFill {
    color: Color,
    fraction: Option<f64>,
}

impl DrawModifierNode for ProgressFill {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let width = context
            .render_input
            .metadata_mut()
            .computed_data()
            .unwrap_or(ComputedData::ZERO)
            .width
            .to_f32();
        let single_density = Dp(1.0).to_pixels_f32() == 1.0;
        let mut fill_width = width;
        let mut radii = [Dp(4.0); 2];
        let mut edge_smoothness = 1.0;
        if let Some(fraction) = self.fraction {
            let requested = width * fraction as f32;
            let minimum = Dp(4.0).to_pixels_f32();
            // The minimum cap stays fixed until the nominal fill exceeds the
            // track height. This footprint is calibrated at 1x.
            if single_density && requested <= Dp(8.0).to_pixels_f32() {
                fill_width = minimum.min(width);
                radii = [Dp(3.6), Dp(3.28)];
                edge_smoothness = 1.19;
            } else {
                fill_width = (requested - Dp(0.8).to_pixels_f32())
                    .max(minimum)
                    .min(width);
                radii[0] = Dp((Dp::from(Px(1)).0 * fill_width as f64 * 0.625).min(4.0));
                // At 1x the half-point track inset rounds away; a one-pixel
                // ramp gives the straight top and bottom rows full coverage.
                edge_smoothness = if single_density {
                    // Keep the full vertical radius when the two caps nearly meet.
                    radii[0] = Dp((fill_width as f64 * 0.5).min(4.0));
                    1.0 + 0.25 * (9.5 - fill_width).clamp(0.0, 1.0)
                } else {
                    1.3
                };
            }
        }
        let end_inset = Dp(Dp::from(Px(1)).0 * (width - fill_width) as f64);
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: self.color,
                radii,
                insets: [Dp(0.0), end_inset, Dp(0.0), Dp(0.0)],
                clip_radius: self.fraction.map(|_| Dp(4.0)),
                line: None,
                edge_smoothness,
                stroke: None,
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

#[derive(Clone, PartialEq)]
struct TouchProgressFill {
    color: Color,
    fraction: Option<f64>,
}

impl DrawModifierNode for TouchProgressFill {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let width = context
            .render_input
            .metadata_mut()
            .computed_data()
            .unwrap_or(ComputedData::ZERO)
            .width
            .to_f32();
        let draw_width = match self.fraction {
            None => Some(width),
            Some(fraction) if fraction > 0.0 && width > 0.0 => Some(
                (width * fraction as f32)
                    .max(Dp(4.0).to_pixels_f32().min(width))
                    .min(width),
            ),
            _ => None,
        };
        if let Some(fill_width) = draw_width.filter(|w| *w > 0.0) {
            let end_inset = Dp::from_pixels_f32(width - fill_width);
            context
                .render_input
                .metadata_mut()
                .fragment_mut()
                .push_draw_command(PerceptualFillCommand {
                    outline_width: Dp::ZERO,
                    snap_to_pixels: false,
                    path: None,
                    color: self.color,
                    radii: [Dp(2.0); 2],
                    insets: [Dp::ZERO, end_inset, Dp::ZERO, Dp::ZERO],
                    clip_radius: self.fraction.map(|_| Dp(2.0)),
                    line: None,
                    edge_smoothness: 1.0,
                    stroke: None,
                    gradient: None,
                });
        }
        content.draw(context.render_input);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct ProgressLayout {
    thickness: Dp,
    container_height: Dp,
}

impl LayoutPolicy for ProgressLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let width = parent.width.clamp(Dp(160.0).into());
        let height = parent.height.clamp(self.container_height.into());
        let bar = Px::from(self.thickness).min(height);
        let inset = Px::from(Dp(0.5)).min(Px(bar.0 / 2)).min(Px(width.0 / 2));
        let mut result = LayoutResult::new(ComputedData { width, height });
        for (index, child) in scope.children().iter().enumerate() {
            let (w, h, x, y) = match index {
                1 => (
                    width - inset * 2,
                    bar - inset * 2,
                    inset.to_f32(),
                    inset.to_f32(),
                ),
                _ => (width, bar, 0.0, 0.0),
            };
            child.measure(
                scope,
                &Constraint::new(AxisConstraint::exact(w), AxisConstraint::exact(h)),
            )?;
            result.place_child(
                *child,
                PxPosition::from_f32_xy(x, (height - bar).to_f32() * 0.5 + y),
            );
        }
        Ok(result)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct TouchProgressLayout;

impl LayoutPolicy for TouchProgressLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let width = parent.width.clamp(Dp(160.0).into());
        let height = parent.height.clamp(Dp(4.0).into());
        let bar = Px::from(Dp(4.0)).min(height);
        let y = (height - bar).to_f32() * 0.5;
        let mut result = LayoutResult::new(ComputedData { width, height });
        for child in scope.children() {
            child.measure(
                scope,
                &Constraint::new(AxisConstraint::exact(width), AxisConstraint::exact(bar)),
            )?;
            result.place_child(child, PxPosition::from_f32_xy(0.0, y));
        }
        Ok(result)
    }
}

#[tessera]
fn progress_fill(color: Color) {
    layout(Stack).modifier(Modifier::new().push_draw(ProgressFill {
        color,
        fraction: None,
    }));
}

#[tessera]
fn progress_indicator(fraction: f64, color: Color) {
    layout(Stack).modifier(Modifier::new().push_draw(ProgressFill {
        color,
        fraction: Some(fraction),
    }));
}

#[tessera]
fn touch_progress_fill(color: Color, fraction: Option<f64>) {
    layout(Stack).modifier(Modifier::new().push_draw(TouchProgressFill { color, fraction }));
}

#[tessera]
fn progress_slot(slot: RenderSlot, style: TextStyle, color: Color) {
    provide_context(style, move || {
        provide_context(ContentColor(color), move || {
            slot.render();
        });
    });
}

/// The appearance of a [`progress_view`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProgressViewStyle {
    /// A bar for determinate progress and a spinner for indeterminate progress.
    #[default]
    Automatic,
    /// A horizontal bar.
    Linear,
    /// A ring for determinate progress or a spinner for indeterminate progress.
    Circular,
}

/// # progress_view
///
/// Shows how much of an operation is complete, or that work is ongoing.
///
/// ## Usage
///
/// Report downloads, imports, shader compilation, and other long operations without offering input.
///
/// ## Parameters
///
/// - `value`, `total` — completed amount out of `total` (default 1); without a value the view is
///   indeterminate.
/// - `style` — bar, ring, or spinner; defaults to [`ProgressViewStyle::Automatic`].
/// - `control_size` — size of the bar, ring, or spinner; defaults to regular.
/// - `tint` — color of the completed part or indicator; defaults to the theme accent color.
/// - `window_active` — active accent appearance; defaults to true.
/// - `label` — optional primary caption placed above a linear bar or beside/below a circular
///   indicator.
/// - `current_value_label` — optional supporting status caption below the indicator.
/// - `modifier` — layout and additional semantics.
/// - `accessibility_label`, `accessibility_description` — spoken name and context.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     progress::{ProgressViewStyle, progress_view},
///     text::text,
/// };
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn download_status() {
///     progress_view()
///         .value(0.68)
///         .label(|| {
///             text("Precompiling Pipelines");
///         })
///         .current_value_label(|| {
///             text("28 of 42 pipeline states warm");
///         })
///         .accessibility_label("Pipeline compilation");
///     progress_view()
///         .value(3.0)
///         .total(8.0)
///         .style(ProgressViewStyle::Circular);
///     progress_view().accessibility_label("Indexing Shaders");
/// }
/// ```
#[tessera]
pub fn progress_view(
    value: Option<f64>,
    total: Option<f64>,
    style: Option<ProgressViewStyle>,
    control_size: Option<ControlSize>,
    tint: Option<Color>,
    window_active: Option<bool>,
    label: Option<RenderSlot>,
    current_value_label: Option<RenderSlot>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let style = style.unwrap_or_default();
    let size = control_size.unwrap_or_default();
    let modifier = modifier.unwrap_or_default();
    let theme = use_context::<CupertinoTheme>()
        .map(|theme| theme.get())
        .unwrap_or_default();
    let idiom = use_context::<CupertinoIdiom>()
        .map(|idiom| idiom.get())
        .unwrap_or_default();
    let active = window_active.unwrap_or(true);
    let accent_tint = match tint {
        Some(color) => Some(color),
        None => use_context::<AccentColor>().map(|accent| accent.get().0),
    };
    let fraction = value.map(|raw_value| {
        let total = total.unwrap_or(1.0);
        assert!(
            total.is_finite() && total > 0.0,
            "progress total must be finite and positive"
        );
        assert!(raw_value.is_finite(), "progress value must be finite");
        let clamped = raw_value.clamp(0.0, total);
        (clamped, total, clamped / total)
    });
    let circular = match style {
        ProgressViewStyle::Circular => true,
        ProgressViewStyle::Linear => false,
        ProgressViewStyle::Automatic => fraction.is_none(),
    };

    if label.is_none() && current_value_label.is_none() {
        let Some((clamped, total, ratio)) = fraction else {
            if circular {
                progress_spinner(true)
                    .control_size(size)
                    .tint_optional(tint)
                    .modifier(modifier)
                    .accessibility_label_optional(accessibility_label)
                    .accessibility_description_optional(accessibility_description);
            } else {
                indeterminate_progress_bar(true)
                    .size(IndeterminateBarSize::from(size))
                    .tint_optional(accent_tint)
                    .window_active_optional(window_active)
                    .modifier(modifier)
                    .accessibility_label_optional(accessibility_label)
                    .accessibility_description_optional(accessibility_description);
            }
            return;
        };
        let modifier = modifier.push_semantics(ProgressSemantics {
            range: Some((clamped, 0.0, total)),
            label: accessibility_label,
            description: accessibility_description,
        });
        if circular {
            progress_ring(ratio, size, theme, idiom, active, modifier).tint_optional(accent_tint);
        } else {
            progress_bar(ratio, size, theme, idiom, active, false, modifier)
                .tint_color_optional(accent_tint);
        }
        return;
    }

    let outer_modifier = modifier.push_semantics(ProgressSemantics {
        range: fraction.map(|(clamped, total, _)| (clamped, 0.0, total)),
        label: accessibility_label,
        description: accessibility_description,
    });

    let ratio = fraction.map(|(_, _, ratio)| ratio);
    if circular {
        let caption_style = if idiom.is_touch() {
            TextStyle::footnote()
        } else {
            TextStyle::caption1()
        };
        column()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .modifier(outer_modifier)
            .children(move || {
                if let Some(ratio) = ratio {
                    progress_ring(ratio, size, theme, idiom, active, Modifier::new())
                        .tint_optional(accent_tint);
                } else {
                    progress_spinner(true)
                        .control_size(size)
                        .tint_optional(tint)
                        .include_semantics(false);
                }
                if let Some(current_value_label) = current_value_label {
                    spacer().modifier(Modifier::new().height(Dp(4.0)));
                    progress_slot(
                        current_value_label,
                        TextStyle::caption1(),
                        theme.secondary_label_color(),
                    );
                }
                if let Some(label) = label {
                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                    progress_slot(label, caption_style, theme.secondary_label_color());
                }
            });
    } else {
        let label_style = if idiom.is_touch() {
            TextStyle::subheadline()
        } else {
            TextStyle::default()
        };
        column()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .modifier(outer_modifier)
            .children(move || {
                if let Some(label) = label {
                    progress_slot(label, label_style, theme.primary_label_color(idiom));
                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                }
                if let Some(ratio) = ratio {
                    progress_bar(
                        ratio,
                        size,
                        theme,
                        idiom,
                        active,
                        true,
                        Modifier::new().fill_max_width(),
                    )
                    .tint_color_optional(accent_tint);
                } else {
                    indeterminate_progress_bar(true)
                        .size(IndeterminateBarSize::from(size))
                        .tint_optional(accent_tint)
                        .window_active_optional(window_active)
                        .compact(true)
                        .include_semantics(false)
                        .modifier(Modifier::new().fill_max_width());
                }
                if let Some(current_value_label) = current_value_label {
                    spacer().modifier(Modifier::new().height(Dp(6.0)));
                    progress_slot(
                        current_value_label,
                        TextStyle::caption1(),
                        theme.secondary_label_color(),
                    );
                }
            });
    }
}

#[tessera]
fn progress_bar(
    fraction: f64,
    size: ControlSize,
    theme: CupertinoTheme,
    idiom: CupertinoIdiom,
    active: bool,
    compact: bool,
    tint_color: Option<Color>,
    modifier: Modifier,
) {
    let fill = if active {
        tint_color.unwrap_or_else(|| theme.tint_color())
    } else {
        Color::from_rgb(0.40197778, 0.40197778, 0.40197778)
    };
    if idiom.is_touch() {
        let track = theme.system_fill();
        layout(TouchProgressLayout)
            .modifier(modifier)
            .child(move || {
                touch_progress_fill(track);
                touch_progress_fill(fill).fraction(fraction);
            });
        return;
    }
    let dark = theme.appearance == Appearance::Dark;
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    let track = if dark {
        Color::from_rgb(0.02415763, 0.02415763, 0.02415763)
    } else {
        Color::from_rgb(0.76815116, 0.76815116, 0.76815116)
    };
    let thickness = match size {
        ControlSize::Mini | ControlSize::Small => Dp(6.0),
        _ => Dp(8.0),
    };
    let container_height = if compact { thickness } else { Dp(20.0) };
    layout(ProgressLayout {
        thickness,
        container_height,
    })
    .modifier(modifier)
    .child(move || {
        progress_fill(tint.with_alpha(if dark { 0.11 } else { 0.13 }));
        progress_fill(track);
        progress_indicator(fraction, fill);
    });
}

#[derive(Clone, PartialEq)]
struct RingPaint {
    fraction: f64,
    track: Color,
    fill: Color,
}

impl DrawModifierNode for RingPaint {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let stroke = Dp(5.0).to_pixels_f32();
        let mut metadata = context.render_input.metadata_mut();
        let fragment = metadata.fragment_mut();
        fragment.push_draw_command(ProgressArcCommand {
            color: self.track,
            stroke_width_px: stroke,
            start_angle_degrees: 0.0,
            sweep_angle_degrees: 360.0,
            cap: ProgressArcCap::Butt,
        });
        if self.fraction > 0.0 {
            fragment.push_draw_command(ProgressArcCommand {
                color: self.fill,
                stroke_width_px: stroke,
                start_angle_degrees: 270.0,
                sweep_angle_degrees: (self.fraction * 360.0) as f32,
                cap: ProgressArcCap::Round,
            });
        }
        content.draw(context.render_input);
    }
}

#[tessera]
fn progress_ring(
    fraction: f64,
    size: ControlSize,
    theme: CupertinoTheme,
    idiom: CupertinoIdiom,
    active: bool,
    tint: Option<Color>,
    modifier: Modifier,
) {
    let diameter = match size {
        ControlSize::Mini | ControlSize::Small => Dp(16.0),
        _ => Dp(32.0),
    };
    let track = if idiom.is_touch() {
        theme.system_fill()
    } else if theme.appearance == Appearance::Dark {
        srgb(48, 48, 48)
    } else {
        srgb(229, 229, 229)
    };
    let fill = if active {
        tint.unwrap_or_else(|| theme.tint_color())
    } else {
        Color::from_rgb(0.40197778, 0.40197778, 0.40197778)
    };
    layout(Stack).modifier(modifier.size(diameter, diameter).push_draw(RingPaint {
        fraction,
        track,
        fill,
    }));
}
