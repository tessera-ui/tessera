//! Gauges that show a value within a range.
//!
//! ## Usage
//!
//! Show storage, battery, or other levels as bars, dials, or rings.

use std::ops::RangeInclusive;

use tessera_foundation::modifier::{ModifierExt as _, Padding, SemanticsArgs};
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
    alignment::{Alignment, CrossAxisAlignment},
    boxed::boxed,
    column::column,
    pipelines::{
        perceptual_fill::{DialShape, PerceptualDialCommand, PerceptualFillCommand},
        progress_arc::command::{ProgressArcCap, ProgressArcCommand},
    },
    row::row,
    spacer::spacer,
};

use super::{
    text::text,
    theme::{AccentColor, Appearance, ContentColor, CupertinoIdiom, CupertinoTheme, TextStyle},
};

#[cfg(test)]
#[path = "gauge_tests.rs"]
mod tests;

#[derive(Clone, PartialEq)]
struct CapacitySemantics {
    value: f64,
    min: f64,
    max: f64,
    enabled: bool,
    label: Option<String>,
    description: Option<String>,
}

impl SemanticsModifierNode for CapacitySemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.role = Some(Role::Meter);
        node.numeric_value = Some(self.value);
        node.min_numeric_value = Some(self.min);
        node.max_numeric_value = Some(self.max);
        node.disabled = !self.enabled;
        if let Some(label) = &self.label {
            node.label = Some(label.clone());
        }
        if let Some(description) = &self.description {
            node.description = Some(description.clone());
        }
    }
}

#[derive(Clone, PartialEq)]
enum FillBrush {
    Solid(Color),
    Gradient(Vec<Color>),
}

impl FillBrush {
    fn from_stops_or_color(gradient: Option<Vec<Color>>, fallback: Color) -> Self {
        match gradient {
            Some(mut stops) if !stops.is_empty() => {
                if stops.len() == 1 {
                    Self::Solid(stops.pop().unwrap_or(fallback))
                } else {
                    Self::Gradient(stops)
                }
            }
            _ => Self::Solid(fallback),
        }
    }

    fn first_color(&self) -> Color {
        match self {
            Self::Solid(color) => *color,
            Self::Gradient(stops) => stops.first().copied().unwrap_or(Color::TRANSPARENT),
        }
    }
}

fn sample_gradient(stops: &[Color], t: f32) -> Color {
    match stops {
        [] => Color::TRANSPARENT,
        [single] => *single,
        _ => {
            let scaled = t.clamp(0.0, 1.0) * (stops.len() - 1) as f32;
            let index = (scaled.floor() as usize).min(stops.len() - 2);
            let frac = scaled - index as f32;
            let a = stops[index];
            let b = stops[index + 1];
            Color::new(
                a.r + (b.r - a.r) * frac,
                a.g + (b.g - a.g) * frac,
                a.b + (b.b - a.b) * frac,
                a.a + (b.a - a.a) * frac,
            )
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct CapacityLayout(Dp);

impl LayoutPolicy for CapacityLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let width = parent
            .width
            .resolve_max()
            .unwrap_or_else(|| parent.width.clamp(Dp(180.0).into()));
        let height = parent.height.clamp(self.0.into());
        let mut result = LayoutResult::new(ComputedData { width, height });
        for child in scope.children() {
            child.measure(
                scope,
                &Constraint::new(AxisConstraint::exact(width), AxisConstraint::exact(height)),
            )?;
            result.place_child(child, PxPosition::ZERO);
        }
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct CapacityFill {
    brush: FillBrush,
    fraction: Option<f64>,
    radius: Dp,
    outline: bool,
    snap_to_pixels: bool,
}

impl DrawModifierNode for CapacityFill {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let size = context
            .render_input
            .metadata_mut()
            .computed_data()
            .unwrap_or(ComputedData::ZERO);
        let width = size.width.to_f32();
        let height = size.height.to_f32();
        let fill_width = if self.snap_to_pixels {
            self.fraction.map_or(width, |fraction| {
                Dp(Dp::from_pixels_f32(width * fraction as f32).0.round())
                    .to_pixels_f32()
                    .min(width)
            })
        } else {
            self.fraction.map_or(width, |fraction| {
                let raw = width * fraction as f32;
                if raw <= 0.0 {
                    0.0
                } else {
                    raw.max(height.min(width)).min(width)
                }
            })
        };
        if fill_width > 0.0 && height > 0.0 {
            let mut metadata = context.render_input.metadata_mut();
            let fragment = metadata.fragment_mut();
            match &self.brush {
                FillBrush::Solid(color) => {
                    fragment.push_draw_command(PerceptualFillCommand {
                        color: *color,
                        radii: [self.radius; 2],
                        insets: [
                            Dp::ZERO,
                            Dp::from_pixels_f32(width - fill_width),
                            Dp::ZERO,
                            Dp::ZERO,
                        ],
                        clip_radius: if self.snap_to_pixels {
                            None
                        } else {
                            Some(self.radius)
                        },
                        edge_smoothness: 1.0,
                        stroke: None,
                        line: None,
                        outline_width: if self.outline { Dp(0.5) } else { Dp::ZERO },
                        snap_to_pixels: self.snap_to_pixels,
                        path: None,
                    });
                }
                FillBrush::Gradient(stops) => {
                    let denom = width.max(1.0);
                    let r_px = self
                        .radius
                        .to_pixels_f32()
                        .min(fill_width * 0.5)
                        .min(height * 0.5);
                    let cap_span = 2.0 * r_px + 2.0;
                    if fill_width <= cap_span + 1.0 {
                        let color = sample_gradient(stops, (fill_width * 0.5) / denom);
                        fragment.push_draw_command(PerceptualFillCommand {
                            color,
                            radii: [self.radius; 2],
                            insets: [
                                Dp::ZERO,
                                Dp::from_pixels_f32(width - fill_width),
                                Dp::ZERO,
                                Dp::ZERO,
                            ],
                            clip_radius: if self.snap_to_pixels {
                                None
                            } else {
                                Some(self.radius)
                            },
                            edge_smoothness: 1.0,
                            stroke: None,
                            line: None,
                            outline_width: Dp::ZERO,
                            snap_to_pixels: self.snap_to_pixels,
                            path: None,
                        });
                    } else {
                        let left_color = sample_gradient(stops, (r_px * 0.5) / denom);
                        fragment.push_draw_command(PerceptualFillCommand {
                            color: left_color,
                            radii: [self.radius; 2],
                            insets: [
                                Dp::ZERO,
                                Dp::from_pixels_f32(width - cap_span),
                                Dp::ZERO,
                                Dp::ZERO,
                            ],
                            clip_radius: None,
                            edge_smoothness: 1.0,
                            stroke: None,
                            line: None,
                            outline_width: Dp::ZERO,
                            snap_to_pixels: self.snap_to_pixels,
                            path: None,
                        });
                        let right_color = sample_gradient(stops, (fill_width - r_px * 0.5) / denom);
                        fragment.push_draw_command(PerceptualFillCommand {
                            color: right_color,
                            radii: [self.radius; 2],
                            insets: [
                                Dp::ZERO,
                                Dp::from_pixels_f32(width - fill_width),
                                Dp::ZERO,
                                Dp::from_pixels_f32(fill_width - cap_span),
                            ],
                            clip_radius: None,
                            edge_smoothness: 1.0,
                            stroke: None,
                            line: None,
                            outline_width: Dp::ZERO,
                            snap_to_pixels: self.snap_to_pixels,
                            path: None,
                        });
                        let mid_start = (r_px + 1.0).floor();
                        let mid_end = (fill_width - r_px - 1.0).ceil();
                        if mid_end > mid_start {
                            let span = mid_end - mid_start;
                            let steps = (span.round() as usize).clamp(1, 32);
                            for idx in 0..steps {
                                let x0 = mid_start + (span * idx as f32 / steps as f32).round();
                                let x1 =
                                    mid_start + (span * (idx + 1) as f32 / steps as f32).round();
                                if x1 <= x0 {
                                    continue;
                                }
                                let center = (x0 + x1) * 0.5;
                                let color = sample_gradient(stops, center / denom);
                                fragment.push_draw_command(PerceptualFillCommand {
                                    color,
                                    radii: [Dp::ZERO; 2],
                                    insets: [
                                        Dp::ZERO,
                                        Dp::from_pixels_f32((width - x1).max(0.0)),
                                        Dp::ZERO,
                                        Dp::from_pixels_f32(x0),
                                    ],
                                    clip_radius: None,
                                    edge_smoothness: 1.0,
                                    stroke: None,
                                    line: None,
                                    outline_width: Dp::ZERO,
                                    snap_to_pixels: self.snap_to_pixels,
                                    path: None,
                                });
                            }
                        }
                    }
                }
            }
        }
        content.draw(context.render_input);
    }
}

#[tessera]
fn capacity_fill(
    brush: FillBrush,
    radius: Dp,
    outline: bool,
    snap_to_pixels: bool,
    fraction: Option<f64>,
) {
    layout(Stack).modifier(Modifier::new().push_draw(CapacityFill {
        brush,
        fraction,
        radius,
        outline,
        snap_to_pixels,
    }));
}

#[tessera]
fn gauge_slot(slot: RenderSlot, style: TextStyle, color: Color) {
    provide_context(style, move || {
        provide_context(ContentColor(color), move || {
            slot.render();
        });
    });
}

/// The appearance of a [`gauge`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GaugeStyle {
    /// The platform default linear capacity bar.
    #[default]
    Automatic,
    /// A full-width capacity bar with leading/trailing header and min/max footer labels.
    LinearCapacity,
    /// A compact capsule bar with an indicator marker at the current value.
    AccessoryLinear,
    /// A compact capsule bar filled up to the current value.
    AccessoryLinearCapacity,
    /// A 58×58 dp open horse-shoe dial with a marker dot and compact bottom label.
    AccessoryCircular,
    /// A 58×58 dp closed ring filled up to the current value around a centered value label.
    AccessoryCircularCapacity,
}

/// # gauge
///
/// Shows a value within a range as a capacity bar, accessory bar, open dial, or closed ring.
///
/// ## Usage
///
/// Display frame budget, storage, memory headroom, or battery levels that the user reads without
/// editing.
///
/// ## Parameters
///
/// - `value`, `range` — finite level and increasing limits; `range` defaults to `0.0..=1.0`.
/// - `title` — optional string label and default accessible name when `label` is not supplied.
/// - `label` — optional primary label slot.
/// - `current_value_label` — optional formatted value slot (trailing on linear gauges, centered
///   inside circular gauges).
/// - `minimum_value_label`, `maximum_value_label` — optional range boundary label slots.
/// - `style` — bar, dial, or ring appearance; defaults to [`GaugeStyle::Automatic`].
/// - `tint` — single fill color override.
/// - `gradient` — multi-stop color gradient across the capacity bar or circular arc.
/// - `modifier` — sizing, placement, and additional semantics.
/// - `accessibility_label`, `accessibility_description` — spoken name and context.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     gauge::{GaugeStyle, gauge},
///     text::text,
///     theme::CupertinoTheme,
/// };
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn telemetry_gauges() {
///     let theme = CupertinoTheme::default();
///     gauge(0.34)
///         .style(GaugeStyle::LinearCapacity)
///         .gradient(vec![
///             theme.system_green(),
///             theme.system_yellow(),
///             theme.system_orange(),
///         ])
///         .label(|| {
///             text("120 Hz Frame Budget");
///         })
///         .current_value_label(|| {
///             text("34%");
///         })
///         .minimum_value_label(|| {
///             text("0 ms");
///         })
///         .maximum_value_label(|| {
///             text("8.3 ms");
///         })
///         .accessibility_label("Frame Budget");
///     gauge(0.62)
///         .style(GaugeStyle::AccessoryCircularCapacity)
///         .tint(theme.system_indigo())
///         .current_value_label(|| {
///             text("62%");
///         })
///         .accessibility_label("VRAM");
/// }
/// ```
#[tessera]
pub fn gauge(
    value: f64,
    range: Option<RangeInclusive<f64>>,
    #[prop(into)] title: Option<String>,
    label: Option<RenderSlot>,
    current_value_label: Option<RenderSlot>,
    minimum_value_label: Option<RenderSlot>,
    maximum_value_label: Option<RenderSlot>,
    style: Option<GaugeStyle>,
    tint: Option<Color>,
    gradient: Option<Vec<Color>>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let range = range.unwrap_or(0.0..=1.0);
    let (min, max) = (*range.start(), *range.end());
    assert!(
        min.is_finite() && max.is_finite() && min < max && (max - min).is_finite(),
        "gauge range must be finite and increasing"
    );
    assert!(value.is_finite(), "gauge value must be finite");
    let value = value.clamp(min, max);
    let fraction = (value - min) / (max - min);
    let theme = use_context::<CupertinoTheme>()
        .map(|theme| theme.get())
        .unwrap_or_default();
    let idiom = use_context::<CupertinoIdiom>()
        .map(|idiom| idiom.get())
        .unwrap_or_default();
    let touch = idiom.is_touch();
    let primary_ink = theme.primary_label_color(idiom);
    let secondary_ink = theme.secondary_label_color();
    let accent = use_context::<AccentColor>()
        .map(|accent| accent.get().0)
        .unwrap_or_else(|| theme.tint_color());
    let title = title.filter(|title| !title.is_empty());
    let semantics = CapacitySemantics {
        value,
        min,
        max,
        enabled: true,
        label: accessibility_label.or_else(|| title.clone()),
        description: accessibility_description,
    };
    let modifier = modifier.unwrap_or_default().push_semantics(semantics);

    match style.unwrap_or_default() {
        GaugeStyle::Automatic | GaugeStyle::LinearCapacity => {
            let default_fill = tint.unwrap_or_else(|| theme.system_green());
            let brush = FillBrush::from_stops_or_color(gradient, default_fill);
            let has_label = label.is_some() || title.is_some();
            let has_bounds = minimum_value_label.is_some() || maximum_value_label.is_some();
            let header_label_style = if touch {
                TextStyle::subheadline_emphasized()
            } else {
                TextStyle::default().with_weight(500)
            };
            let current_value_style = if touch {
                TextStyle::subheadline()
            } else {
                TextStyle::default()
            };
            column()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(modifier)
                .children(move || {
                    if has_label {
                        boxed()
                            .alignment(Alignment::Center)
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                if let Some(label) = label {
                                    gauge_slot(label, header_label_style, primary_ink);
                                } else if let Some(title) = title.clone() {
                                    gauge_label(title, header_label_style, primary_ink);
                                }
                            });
                        spacer().modifier(Modifier::new().height(Dp(6.0)));
                    }
                    if has_bounds {
                        row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                if let Some(min_label) = minimum_value_label {
                                    gauge_slot(min_label, TextStyle::caption1(), secondary_ink);
                                    spacer().modifier(Modifier::new().width(Dp(8.0)));
                                }
                                boxed()
                                    .modifier(Modifier::new().weight(1.0))
                                    .children(move || {
                                        capacity_bar(fraction, brush.clone(), theme, touch);
                                    });
                                if let Some(max_label) = maximum_value_label {
                                    spacer().modifier(Modifier::new().width(Dp(8.0)));
                                    gauge_slot(max_label, TextStyle::caption1(), secondary_ink);
                                }
                            });
                    } else {
                        capacity_bar(fraction, brush.clone(), theme, touch);
                    }
                    if let Some(current_value_label) = current_value_label {
                        spacer().modifier(Modifier::new().height(Dp(4.0)));
                        boxed()
                            .alignment(Alignment::Center)
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                gauge_slot(current_value_label, current_value_style, secondary_ink);
                            });
                    }
                });
        }
        GaugeStyle::AccessoryLinearCapacity => {
            let default_fill = tint.unwrap_or(accent);
            let brush = FillBrush::from_stops_or_color(gradient, default_fill);
            let track = theme.system_fill();
            let has_header = label.is_some() || title.is_some() || current_value_label.is_some();
            let has_footer = minimum_value_label.is_some() || maximum_value_label.is_some();
            let label_style = if touch {
                TextStyle::subheadline()
            } else {
                TextStyle::default()
            };
            column()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .modifier(modifier)
                .children(move || {
                    if has_header {
                        row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                if let Some(label) = label {
                                    gauge_slot(label, label_style, primary_ink);
                                } else if let Some(title) = title.clone() {
                                    gauge_label(title, label_style, primary_ink);
                                }
                                if current_value_label.is_some() {
                                    spacer().modifier(Modifier::new().weight(1.0));
                                }
                                if let Some(current_value_label) = current_value_label {
                                    gauge_slot(
                                        current_value_label,
                                        TextStyle::caption1(),
                                        secondary_ink,
                                    );
                                }
                            });
                        spacer().modifier(Modifier::new().height(Dp(4.0)));
                    }
                    accessory_capacity_bar(fraction, brush.clone(), track, touch);
                    if has_footer {
                        spacer().modifier(Modifier::new().height(Dp(4.0)));
                        row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .modifier(Modifier::new().fill_max_width())
                            .children(move || {
                                if let Some(min_label) = minimum_value_label {
                                    gauge_slot(min_label, TextStyle::caption1(), secondary_ink);
                                }
                                spacer().modifier(Modifier::new().weight(1.0));
                                if let Some(max_label) = maximum_value_label {
                                    gauge_slot(max_label, TextStyle::caption1(), secondary_ink);
                                }
                            });
                    }
                });
        }
        GaugeStyle::AccessoryLinear => {
            let default_fill = tint.unwrap_or(primary_ink);
            let brush = FillBrush::from_stops_or_color(gradient, default_fill);
            let halo = theme.system_background();
            let has_header = label.is_some() || title.is_some() || current_value_label.is_some();
            let has_footer = minimum_value_label.is_some() || maximum_value_label.is_some();
            if !has_header && !has_footer {
                layout(Stack).modifier(modifier.fill_max_width().height(Dp(6.0)).push_draw(
                    LinearDial {
                        fraction,
                        brush,
                        halo,
                    },
                ));
            } else {
                let label_style = if touch {
                    TextStyle::subheadline()
                } else {
                    TextStyle::default()
                };
                column()
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .modifier(modifier)
                    .children(move || {
                        if has_header {
                            row()
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .modifier(Modifier::new().fill_max_width())
                                .children(move || {
                                    if let Some(label) = label {
                                        gauge_slot(label, label_style, primary_ink);
                                    } else if let Some(title) = title.clone() {
                                        gauge_label(title, label_style, primary_ink);
                                    }
                                    if current_value_label.is_some() {
                                        spacer().modifier(Modifier::new().weight(1.0));
                                    }
                                    if let Some(current_value_label) = current_value_label {
                                        gauge_slot(
                                            current_value_label,
                                            TextStyle::caption1(),
                                            secondary_ink,
                                        );
                                    }
                                });
                            spacer().modifier(Modifier::new().height(Dp(4.0)));
                        }
                        accessory_linear_dial_bar(fraction, brush.clone(), halo);
                        if has_footer {
                            spacer().modifier(Modifier::new().height(Dp(4.0)));
                            row()
                                .cross_axis_alignment(CrossAxisAlignment::Center)
                                .modifier(Modifier::new().fill_max_width())
                                .children(move || {
                                    if let Some(min_label) = minimum_value_label {
                                        gauge_slot(min_label, TextStyle::caption1(), secondary_ink);
                                    }
                                    spacer().modifier(Modifier::new().weight(1.0));
                                    if let Some(max_label) = maximum_value_label {
                                        gauge_slot(max_label, TextStyle::caption1(), secondary_ink);
                                    }
                                });
                        }
                    });
            }
        }
        GaugeStyle::AccessoryCircular => {
            let default_fill = tint.unwrap_or(accent);
            let brush = FillBrush::from_stops_or_color(gradient, default_fill);
            let has_bottom = label.is_some()
                || title.is_some()
                || minimum_value_label.is_some()
                || maximum_value_label.is_some();
            boxed()
                .alignment(Alignment::Center)
                .modifier(
                    modifier
                        .size(Dp(58.0), Dp(58.0))
                        .push_draw(CircularDial { fraction, brush }),
                )
                .children(move || {
                    if let Some(current_value_label) = current_value_label {
                        circular_dial_center(current_value_label, has_bottom, primary_ink);
                    }
                    if has_bottom {
                        circular_dial_bottom(primary_ink, secondary_ink)
                            .title_optional(title.clone())
                            .label_optional(label)
                            .minimum_value_label_optional(minimum_value_label)
                            .maximum_value_label_optional(maximum_value_label);
                    }
                });
        }
        GaugeStyle::AccessoryCircularCapacity => {
            let default_fill = tint.unwrap_or(accent);
            let brush = FillBrush::from_stops_or_color(gradient, default_fill);
            let base_tint = tint.unwrap_or_else(|| brush.first_color());
            let track = base_tint.with_alpha(0.20);
            let center_slot = current_value_label.or(label);
            boxed()
                .alignment(Alignment::Center)
                .modifier(modifier.size(Dp(58.0), Dp(58.0)).push_draw(CapacityRing {
                    fraction,
                    brush,
                    track,
                }))
                .children(move || {
                    if center_slot.is_some() || title.is_some() {
                        circular_capacity_center(primary_ink)
                            .slot_optional(center_slot)
                            .title_optional(title.clone());
                    }
                });
        }
    }
}

#[tessera]
fn circular_dial_center(slot: RenderSlot, has_bottom: bool, color: Color) {
    let y_shift = if has_bottom { Dp(-2.0) } else { Dp::ZERO };
    let style = TextStyle {
        font_size: Dp(15.0),
        line_height: Dp(18.0),
        font_weight: 600,
        ..Default::default()
    };
    boxed()
        .alignment(Alignment::Center)
        .modifier(
            Modifier::new()
                .offset(Dp::ZERO, y_shift)
                .size_in(None, Some(Dp(42.0)), None, Some(Dp(24.0)))
                .clip_to_bounds(),
        )
        .children(move || {
            gauge_slot(slot, style, color);
        });
}

#[tessera]
fn circular_dial_bottom(
    primary_ink: Color,
    secondary_ink: Color,
    title: Option<String>,
    label: Option<RenderSlot>,
    minimum_value_label: Option<RenderSlot>,
    maximum_value_label: Option<RenderSlot>,
) {
    let bottom_style = TextStyle {
        font_size: Dp(10.0),
        line_height: Dp(12.0),
        font_weight: 600,
        ..Default::default()
    };
    boxed()
        .alignment(Alignment::BottomCenter)
        .modifier(Modifier::new().fill_max_size().padding(Padding {
            bottom: Dp(2.0),
            ..Default::default()
        }))
        .children(move || {
            circular_dial_bottom_box(bottom_style, primary_ink, secondary_ink)
                .title_optional(title.clone())
                .label_optional(label)
                .minimum_value_label_optional(minimum_value_label)
                .maximum_value_label_optional(maximum_value_label);
        });
}

#[tessera]
fn circular_dial_bottom_box(
    style: TextStyle,
    primary_ink: Color,
    secondary_ink: Color,
    title: Option<String>,
    label: Option<RenderSlot>,
    minimum_value_label: Option<RenderSlot>,
    maximum_value_label: Option<RenderSlot>,
) {
    boxed()
        .alignment(Alignment::Center)
        .modifier(
            Modifier::new()
                .size_in(None, Some(Dp(38.0)), None, Some(Dp(14.0)))
                .clip_to_bounds(),
        )
        .children(move || {
            if minimum_value_label.is_some() || maximum_value_label.is_some() {
                row()
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        if let Some(min_label) = minimum_value_label {
                            gauge_slot(min_label, style, secondary_ink);
                        }
                        if minimum_value_label.is_some() && maximum_value_label.is_some() {
                            spacer().modifier(Modifier::new().width(Dp(3.0)));
                        }
                        if let Some(max_label) = maximum_value_label {
                            gauge_slot(max_label, style, secondary_ink);
                        }
                    });
            } else if let Some(label) = label {
                gauge_slot(label, style, primary_ink);
            } else if let Some(title) = title.clone() {
                gauge_label(title, style, primary_ink);
            }
        });
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CenteredBoxLayout;

impl LayoutPolicy for CenteredBoxLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let child_constraint =
            Constraint::new(parent.width.without_min(), parent.height.without_min());
        let children = scope.children();
        let mut measured = Vec::with_capacity(children.len());
        let mut max_w = Px::ZERO;
        let mut max_h = Px::ZERO;
        for &child in &children {
            let size = child.measure(scope, &child_constraint)?.size();
            max_w = max_w.max(size.width);
            max_h = max_h.max(size.height);
            measured.push((child, size));
        }
        let width = parent.width.clamp(max_w);
        let height = parent.height.clamp(max_h);
        let mut result =
            LayoutResult::with_capacity(ComputedData { width, height }, measured.len());
        for (child, size) in measured {
            result.place_child(
                child,
                PxPosition::new((width - size.width) / 2, (height - size.height) / 2),
            );
        }
        Ok(result)
    }
}

#[tessera]
fn circular_capacity_center(primary_ink: Color, slot: Option<RenderSlot>, title: Option<String>) {
    let style = TextStyle {
        font_size: Dp(16.0),
        line_height: Dp(20.0),
        font_weight: 600,
        ..Default::default()
    };
    layout(CenteredBoxLayout)
        .modifier(
            Modifier::new()
                .size_in(None, Some(Dp(42.0)), None, Some(Dp(42.0)))
                .clip_to_bounds(),
        )
        .child(move || {
            if let Some(slot) = slot {
                gauge_slot(slot, style, primary_ink);
            } else if let Some(title) = title.clone() {
                gauge_label(title, style, primary_ink);
            }
        });
}

#[tessera]
fn gauge_label(content: String, style: TextStyle, color: Color) {
    text(content)
        .style(style)
        .color(color)
        .single_line(true)
        .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        }));
}

#[tessera]
fn capacity_bar(fraction: f64, brush: FillBrush, theme: CupertinoTheme, touch: bool) {
    if touch {
        let track = theme.secondary_system_fill();
        layout(CapacityLayout(Dp(16.0)))
            .modifier(Modifier::new().clip_to_bounds())
            .child(move || {
                capacity_fill(FillBrush::Solid(track), Dp(8.0), false, false);
                capacity_fill(brush.clone(), Dp(8.0), false, false).fraction(fraction);
            });
        return;
    }
    let track = if theme.appearance == Appearance::Dark {
        Color::WHITE.with_alpha(0.1)
    } else {
        Color::BLACK.with_alpha(0.07)
    };
    layout(CapacityLayout(Dp(16.0)))
        .modifier(Modifier::new().clip_to_bounds())
        .child(move || {
            capacity_fill(FillBrush::Solid(track), Dp(2.25), false, true);
            capacity_fill(brush.clone(), Dp(2.25), false, true).fraction(fraction);
            capacity_fill(
                FillBrush::Solid(Color::BLACK.with_alpha(0.13)),
                Dp(2.25),
                true,
                true,
            );
        });
}

#[tessera]
fn accessory_capacity_bar(fraction: f64, brush: FillBrush, track: Color, touch: bool) {
    let (height, radius) = if touch {
        (Dp(4.0), Dp(2.0))
    } else {
        (Dp(6.0), Dp(3.0))
    };
    layout(CapacityLayout(height))
        .modifier(Modifier::new().clip_to_bounds())
        .child(move || {
            capacity_fill(FillBrush::Solid(track), radius, false, false);
            capacity_fill(brush.clone(), radius, false, false).fraction(fraction);
        });
}

#[tessera]
fn accessory_linear_dial_bar(fraction: f64, brush: FillBrush, halo: Color) {
    layout(Stack).modifier(Modifier::new().fill_max_width().height(Dp(6.0)).push_draw(
        LinearDial {
            fraction,
            brush,
            halo,
        },
    ));
}

const DIAL_STROKE: f64 = 5.5;

fn dial(color: Color, shape: DialShape, marker: [Dp; 4]) -> PerceptualDialCommand {
    PerceptualDialCommand {
        color,
        shape,
        stroke: Dp(DIAL_STROKE),
        marker,
    }
}

#[derive(Clone, PartialEq)]
struct LinearDial {
    fraction: f64,
    brush: FillBrush,
    halo: Color,
}

impl DrawModifierNode for LinearDial {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        let size = metadata.computed_data().unwrap_or(ComputedData::ZERO);
        let width_px = size.width.to_f32();
        let height_px = size.height.to_f32();
        if width_px > 0.0 && height_px > 0.0 {
            let width = Dp::from_pixels_f32(width_px).0;
            let height = Dp::from_pixels_f32(height_px).0;
            let radius = height * 0.5;
            let marker = radius + (width - height).max(0.0) * self.fraction - width * 0.5;
            let fragment = metadata.fragment_mut();
            match &self.brush {
                FillBrush::Solid(color) => {
                    fragment.push_draw_command(dial(
                        *color,
                        DialShape::Capsule,
                        [Dp(marker), Dp::ZERO, Dp(radius + 2.0), Dp(radius)],
                    ));
                }
                FillBrush::Gradient(stops) => {
                    let steps = (width_px.round() as usize).clamp(2, 24);
                    for idx in 0..steps {
                        let x0 = (width_px * idx as f32 / steps as f32).round();
                        let x1 = (width_px * (idx + 1) as f32 / steps as f32).round();
                        if x1 <= x0 {
                            continue;
                        }
                        let t = ((x0 + x1) * 0.5 / width_px.max(1.0)).clamp(0.0, 1.0);
                        fragment.push_draw_command(PerceptualFillCommand {
                            color: sample_gradient(stops, t),
                            radii: [Dp::ZERO; 2],
                            insets: [
                                Dp::ZERO,
                                Dp::from_pixels_f32((width_px - x1).max(0.0)),
                                Dp::ZERO,
                                Dp::from_pixels_f32(x0),
                            ],
                            clip_radius: Some(Dp(radius)),
                            edge_smoothness: 1.0,
                            stroke: None,
                            line: None,
                            outline_width: Dp::ZERO,
                            snap_to_pixels: false,
                            path: None,
                        });
                    }
                    let center_x = radius + (width - height).max(0.0) * self.fraction;
                    let halo_r = radius + 1.5;
                    let halo_left = (center_x - halo_r).max(0.0);
                    let halo_right = (width - (center_x + halo_r)).max(0.0);
                    fragment.push_draw_command(PerceptualFillCommand {
                        color: self.halo,
                        radii: [Dp(halo_r); 2],
                        insets: [Dp::ZERO, Dp(halo_right), Dp::ZERO, Dp(halo_left)],
                        clip_radius: None,
                        edge_smoothness: 1.0,
                        stroke: None,
                        line: None,
                        outline_width: Dp::ZERO,
                        snap_to_pixels: false,
                        path: None,
                    });
                    let dot_left = (center_x - radius).max(0.0);
                    let dot_right = (width - (center_x + radius)).max(0.0);
                    fragment.push_draw_command(PerceptualFillCommand {
                        color: sample_gradient(stops, self.fraction as f32),
                        radii: [Dp(radius); 2],
                        insets: [Dp::ZERO, Dp(dot_right), Dp::ZERO, Dp(dot_left)],
                        clip_radius: None,
                        edge_smoothness: 1.0,
                        stroke: None,
                        line: None,
                        outline_width: Dp::ZERO,
                        snap_to_pixels: false,
                        path: None,
                    });
                }
            }
        }
        content.draw(context.render_input);
    }
}

#[derive(Clone, PartialEq)]
struct CircularDial {
    fraction: f64,
    brush: FillBrush,
}

impl DrawModifierNode for CircularDial {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        let size = metadata.computed_data().unwrap_or(ComputedData::ZERO);
        let extent = Dp::from_pixels_f32(size.width.to_f32().min(size.height.to_f32())).0;
        if extent > DIAL_STROKE {
            let radius = extent * 0.5 - DIAL_STROKE * 0.5;
            let angle = (135.0 + 270.0 * self.fraction).to_radians();
            let mx = Dp(radius * angle.cos());
            let my = Dp(radius * angle.sin());
            let cut = Dp(13.45 * 0.5);
            let dot = Dp(DIAL_STROKE * 0.5);
            let fragment = metadata.fragment_mut();
            match &self.brush {
                FillBrush::Solid(color) => {
                    fragment.push_draw_command(dial(
                        *color,
                        DialShape::Arc {
                            start: 135.0,
                            sweep: 270.0,
                        },
                        [mx, my, cut, dot],
                    ));
                }
                FillBrush::Gradient(stops) => {
                    const SEGMENTS: usize = 18;
                    let step = 270.0 / SEGMENTS as f32;
                    for idx in 0..SEGMENTS {
                        let t = (idx as f32 + 0.5) / SEGMENTS as f32;
                        fragment.push_draw_command(dial(
                            sample_gradient(stops, t),
                            DialShape::Arc {
                                start: 135.0 + step * idx as f32,
                                sweep: step,
                            },
                            [mx, my, cut, Dp::ZERO],
                        ));
                    }
                    let marker_deg = 135.0 + (270.0 * self.fraction) as f32;
                    fragment.push_draw_command(dial(
                        sample_gradient(stops, self.fraction as f32),
                        DialShape::Arc {
                            start: marker_deg,
                            sweep: 0.01,
                        },
                        [mx, my, cut, dot],
                    ));
                }
            }
        }
        content.draw(context.render_input);
    }
}

#[derive(Clone, PartialEq)]
struct CapacityRing {
    fraction: f64,
    brush: FillBrush,
    track: Color,
}

impl DrawModifierNode for CapacityRing {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        let fragment = metadata.fragment_mut();
        fragment.push_draw_command(dial(self.track, DialShape::Ring, [Dp::ZERO; 4]));
        if self.fraction > 0.0 {
            let total_sweep = (self.fraction * 360.0) as f32;
            match &self.brush {
                FillBrush::Solid(color) => {
                    fragment.push_draw_command(dial(
                        *color,
                        DialShape::Arc {
                            start: 270.0,
                            sweep: total_sweep,
                        },
                        [Dp::ZERO; 4],
                    ));
                }
                FillBrush::Gradient(stops) => {
                    let stroke_px = Dp(DIAL_STROKE).to_pixels_f32();
                    let segments = ((total_sweep / 12.0).ceil() as usize).clamp(1, 24);
                    let step = total_sweep / segments as f32;
                    for idx in 0..segments {
                        let start = 270.0 + step * idx as f32;
                        let mid_fraction =
                            ((idx as f32 + 0.5) / segments as f32) * (self.fraction as f32);
                        fragment.push_draw_command(ProgressArcCommand {
                            color: sample_gradient(stops, mid_fraction),
                            stroke_width_px: stroke_px,
                            start_angle_degrees: start,
                            sweep_angle_degrees: step,
                            cap: ProgressArcCap::Round,
                        });
                    }
                }
            }
        }
        content.draw(context.render_input);
    }
}
