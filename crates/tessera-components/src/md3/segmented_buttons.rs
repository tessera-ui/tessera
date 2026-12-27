//! Material Design segmented buttons for compact selections.
//!
//! ## Usage
//!
//! Switch between views or filters with a connected control.

use tessera_foundation::modifier::{InteractionState, ModifierExt as _, Padding};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, Callback, Color, ComputedData,
    Constraint, Dp, FocusDirection, FocusState, FocusTraversalPolicy, LayoutResult,
    MeasurementError, Modifier, Px, PxPosition, RenderSlotWith, SemanticsModifierNode,
    accesskit::{Orientation, Role, Toggled},
    focus, launch,
    layout::{MeasureScope, Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    provide_context, remember, tessera,
    time::Instant,
    use_context, visual_layer,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    animation::{
        Motion, SelectionAnimation, animate_to, color_motion::ColorMotion, material_motion::Spec,
    },
    boxed::boxed,
    layout_flex::cross_axis_child_constraint,
    md3::{
        icon::icon as icon_component,
        material_icons::filled,
        surface::{SurfaceStyle, surface},
        text::text,
        theme::{MaterialAlpha, MaterialColorScheme, MaterialTheme},
    },
    painter::Painter,
    row::row,
    shape_def::{RoundedCorner, Shape},
    spacer::spacer,
};

const SEGMENTED_ICON_SPACING: Dp = Dp(8.0);

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;

/// Selection and keyboard activation behavior for a segmented choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SegmentedButtonSelectionMode {
    /// Moving focus selects one choice in the group.
    Single,
    /// Each choice toggles independently on activation.
    #[default]
    Multiple,
}

struct SegmentedGroupSemantics {
    single_choice: bool,
}

impl SemanticsModifierNode for SegmentedGroupSemantics {
    fn apply(
        &self,
        node: &mut AccessibilityNode,
        _handler: &mut Option<AccessibilityActionHandler>,
    ) {
        node.role = Some(if self.single_choice {
            Role::RadioGroup
        } else {
            Role::Group
        });
        node.orientation = Some(Orientation::Horizontal);
        node.hide_descendants = false;
    }
}

/// Color values for segmented buttons in different states.
#[derive(Clone, PartialEq, Copy, Debug)]
pub struct SegmentedButtonColors {
    /// Container color when enabled and active.
    pub active_container_color: Color,
    /// Content color when enabled and active.
    pub active_content_color: Color,
    /// Border color when enabled and active.
    pub active_border_color: Color,
    /// Container color when enabled and inactive.
    pub inactive_container_color: Color,
    /// Content color when enabled and inactive.
    pub inactive_content_color: Color,
    /// Border color when enabled and inactive.
    pub inactive_border_color: Color,
    /// Container color when disabled and active.
    pub disabled_active_container_color: Color,
    /// Content color when disabled and active.
    pub disabled_active_content_color: Color,
    /// Border color when disabled and active.
    pub disabled_active_border_color: Color,
    /// Container color when disabled and inactive.
    pub disabled_inactive_container_color: Color,
    /// Content color when disabled and inactive.
    pub disabled_inactive_content_color: Color,
    /// Border color when disabled and inactive.
    pub disabled_inactive_border_color: Color,
}

impl SegmentedButtonColors {
    fn container_color(self, enabled: bool, active: bool) -> Color {
        match (enabled, active) {
            (true, true) => self.active_container_color,
            (true, false) => self.inactive_container_color,
            (false, true) => self.disabled_active_container_color,
            (false, false) => self.disabled_inactive_container_color,
        }
    }

    fn content_color(self, enabled: bool, active: bool) -> Color {
        match (enabled, active) {
            (true, true) => self.active_content_color,
            (true, false) => self.inactive_content_color,
            (false, true) => self.disabled_active_content_color,
            (false, false) => self.disabled_inactive_content_color,
        }
    }

    fn border_color(self, enabled: bool, active: bool) -> Color {
        match (enabled, active) {
            (true, true) => self.active_border_color,
            (true, false) => self.inactive_border_color,
            (false, true) => self.disabled_active_border_color,
            (false, false) => self.disabled_inactive_border_color,
        }
    }
}

/// Defaults for segmented buttons.
pub struct SegmentedButtonDefaults;

impl SegmentedButtonDefaults {
    /// Minimum height for segmented buttons.
    pub const HEIGHT: Dp = Dp(40.0);
    /// Default border width.
    pub const BORDER_WIDTH: Dp = Dp(1.0);
    /// Default icon size.
    pub const ICON_SIZE: Dp = Dp(18.0);
    /// Default content padding.
    pub const CONTENT_PADDING: Padding = Padding::symmetric(Dp(12.0), Dp(8.0));

    /// Default shape for segmented buttons.
    pub fn shape() -> Shape {
        Shape::CAPSULE
    }

    /// Build the item shape for the button at `index` with `count` items.
    pub fn item_shape(index: usize, count: usize, base_shape: Shape) -> Shape {
        if count <= 1 {
            return base_shape;
        }

        let Shape::RoundedRectangle {
            top_left,
            top_right,
            bottom_right,
            bottom_left,
        } = base_shape
        else {
            return base_shape;
        };

        let is_first = index == 0;
        let is_last = index + 1 == count;

        Shape::RoundedRectangle {
            top_left: if is_first {
                top_left
            } else {
                RoundedCorner::ZERO
            },
            top_right: if is_last {
                top_right
            } else {
                RoundedCorner::ZERO
            },
            bottom_right: if is_last {
                bottom_right
            } else {
                RoundedCorner::ZERO
            },
            bottom_left: if is_first {
                bottom_left
            } else {
                RoundedCorner::ZERO
            },
        }
    }

    /// Default colors derived from the current theme.
    pub fn colors(scheme: &MaterialColorScheme) -> SegmentedButtonColors {
        let scheme = scheme.clone();
        let disabled_content = scheme
            .on_surface
            .with_alpha(MaterialAlpha::DISABLED_CONTENT);
        let disabled_border = scheme.outline.with_alpha(MaterialAlpha::DISABLED_CONTAINER);

        SegmentedButtonColors {
            active_container_color: scheme.secondary_container,
            active_content_color: scheme.on_secondary_container,
            active_border_color: scheme.outline,
            inactive_container_color: Color::TRANSPARENT,
            inactive_content_color: scheme.on_surface,
            inactive_border_color: scheme.outline,
            disabled_active_container_color: scheme.secondary_container,
            disabled_active_content_color: disabled_content,
            disabled_active_border_color: disabled_border,
            disabled_inactive_container_color: Color::TRANSPARENT,
            disabled_inactive_content_color: disabled_content,
            disabled_inactive_border_color: disabled_border,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct SegmentColorsTarget {
    container: Color,
    content: Color,
    border: Color,
    enabled: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct SegmentColorsMotion {
    container: ColorMotion,
    content: ColorMotion,
    border: ColorMotion,
}

impl SegmentColorsMotion {
    fn new(target: SegmentColorsTarget) -> Self {
        Self {
            container: ColorMotion::new(target.container),
            content: ColorMotion::new(target.content),
            border: ColorMotion::new(target.border),
        }
    }

    fn snap(&mut self, target: SegmentColorsTarget) {
        *self = Self::new(target);
    }

    fn is_animating(&self) -> bool {
        self.container.is_animating() || self.content.is_animating() || self.border.is_animating()
    }
}

impl Motion for SegmentColorsMotion {
    type Target = SegmentColorsTarget;

    fn is_settled_at(&self, target: &SegmentColorsTarget) -> bool {
        !self.is_animating()
            && self.container.value() == target.container
            && self.content.value() == target.content
            && self.border.value() == target.border
    }

    fn retarget(&mut self, target: SegmentColorsTarget, now: Instant) {
        self.advance(now);
        let snap = !target.enabled;
        self.container
            .retarget(target.container, Spec::FastEffects, now, snap);
        self.content
            .retarget(target.content, Spec::FastEffects, now, snap);
        self.border
            .retarget(target.border, Spec::FastEffects, now, snap);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.container.advance(now);
        self.content.advance(now);
        self.border.advance(now);
        self.is_animating()
    }
}

/// # segmented_button
///
/// Render a segmented button item with optional icon and label.
///
/// ## Usage
///
/// Use inside segmented button rows to represent selectable options.
/// Prefer connected [`crate::md3::button_groups::button_groups`] for Expressive
/// interfaces.
///
/// ## Parameters
///
/// - `selected` — whether the segment is selected.
/// - `enabled` — whether the segment is enabled.
/// - `label` — label shown inside the segment.
/// - `icon` — optional icon displayed before the label.
/// - `selected_icon` — optional replacement for the selected checkmark.
/// - `show_selected_icon` — whether selection replaces the leading icon with a
///   checkmark; defaults to true.
/// - `modifier` — layout and behavior modifiers applied to the segment.
/// - `shape` — shape of the segment.
/// - `colors` — optional color overrides for the segment.
/// - `border_width` — border width around the segment.
/// - `min_height` — minimum visual height; defaults to 40dp while retaining the
///   minimum interactive target.
/// - `content_padding` — internal padding for the segment content.
/// - `on_click` — optional click callback.
/// - `accessibility_label` — optional accessibility label.
/// - `accessibility_description` — optional accessibility description.
#[tessera]
pub fn segmented_button(
    selected: bool,
    selection_mode: Option<SegmentedButtonSelectionMode>,
    enabled: Option<bool>,
    #[prop(into)] label: Option<String>,
    #[prop(into)] icon: Option<Painter>,
    #[prop(into)] selected_icon: Option<Painter>,
    show_selected_icon: Option<bool>,
    modifier: Option<Modifier>,
    shape: Option<Shape>,
    colors: Option<SegmentedButtonColors>,
    border_width: Option<Dp>,
    min_height: Option<Dp>,
    content_padding: Option<Padding>,
    on_click: Option<Callback>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let label = label.unwrap_or_default();
    let enabled = enabled.unwrap_or(true);
    let modifier = modifier.unwrap_or_default();
    let shape = shape.unwrap_or_else(SegmentedButtonDefaults::shape);
    let single_choice = selection_mode.unwrap_or_default() == SegmentedButtonSelectionMode::Single;
    let show_selected_icon = show_selected_icon.unwrap_or(true);
    let custom_icon = icon;
    let checkmark_icon =
        show_selected_icon.then(|| selected_icon.unwrap_or_else(|| filled::CHECK_SVG.into()));
    let interaction_state = remember(InteractionState::new);
    if (!enabled || on_click.is_none()) && interaction_state.get() != InteractionState::default() {
        interaction_state.set(InteractionState::default());
    }
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let typography = theme.typography;
    let colors = colors.unwrap_or_else(|| SegmentedButtonDefaults::colors(&theme.color_scheme));
    let color_target = SegmentColorsTarget {
        container: colors.container_color(enabled, selected),
        content: colors.content_color(enabled, selected),
        border: colors.border_color(enabled, selected),
        enabled,
    };
    let color_motion = remember(|| SegmentColorsMotion::new(color_target));
    if !enabled {
        if !color_motion.with(|motion| motion.is_settled_at(&color_target)) {
            color_motion.with_mut(|motion| motion.snap(color_target));
        }
    } else {
        launch(color_target, animate_to(color_motion, color_target));
    }
    let (container_color, content_color, border_color) = color_motion.with(|motion| {
        (
            motion.container.value(),
            motion.content.value(),
            motion.border.value(),
        )
    });
    let selection_motion = remember(|| SelectionAnimation::new(selected));
    if !enabled {
        if !selection_motion.with(|motion| motion.is_settled_at(&selected)) {
            selection_motion.set(SelectionAnimation::new(selected));
        }
    } else {
        launch(selected, animate_to(selection_motion, selected));
    }
    let selection_progress = selection_motion.with(SelectionAnimation::progress);
    let selection_alpha = selection_motion.with(SelectionAnimation::effects_progress);
    let border_width = border_width.unwrap_or(SegmentedButtonDefaults::BORDER_WIDTH);
    let content_padding = content_padding.unwrap_or(SegmentedButtonDefaults::CONTENT_PADDING);

    let surface_style = if border_width.0 > 0.0 {
        SurfaceStyle::FilledOutlined {
            fill_color: container_color,
            border_color,
            border_width,
        }
    } else {
        SurfaceStyle::Filled {
            color: container_color,
        }
    };

    let mut modifier = modifier.size_in(
        Some(Dp(58.0)),
        None,
        Some(min_height.unwrap_or(SegmentedButtonDefaults::HEIGHT)),
        None,
    );
    if enabled
        && single_choice
        && let Some(on_click) = on_click
    {
        let is_selected = selected;
        modifier = modifier
            .focusable()
            .preferred_tab_stop(selected)
            .on_focus_event(move |focus_state: FocusState| {
                let directional = matches!(
                    focus::focus_change_direction(),
                    Some(FocusDirection::Left | FocusDirection::Right)
                );
                if focus_state.is_focused()
                    && directional
                    && !is_selected
                    && !interaction_state.with(|state| state.is_pressed())
                {
                    on_click.call();
                }
            });
    }

    let has_on_click = on_click.is_some();
    let accessibility_label =
        accessibility_label.or_else(|| (!label.is_empty()).then(|| label.clone()));

    surface()
        .modifier(modifier)
        .style(surface_style)
        .shape(shape)
        .content_alignment(Alignment::Center)
        .content_color(content_color)
        .enabled(enabled)
        .show_focus_indicator(true)
        .interaction_state(interaction_state)
        .ripple_color(content_color)
        .on_click_optional(on_click)
        .accessibility_role(if single_choice {
            Role::RadioButton
        } else {
            Role::CheckBox
        })
        .accessibility_toggled(if selected {
            Toggled::True
        } else {
            Toggled::False
        })
        .accessibility_focusable(has_on_click && enabled)
        .accessibility_label_optional(accessibility_label)
        .accessibility_description_optional(accessibility_description)
        .child(move || {
            let custom_icon = custom_icon.clone();
            let checkmark_icon = checkmark_icon.clone();
            let padding = content_padding;
            let label_outer = label.clone();
            provide_context(typography.label_large, move || {
                let custom_icon = custom_icon.clone();
                let checkmark_icon = checkmark_icon.clone();
                let label_outer = label_outer.clone();
                layout(Stack)
                    .modifier(Modifier::new().padding(padding))
                    .child(move || {
                        let custom_icon = custom_icon.clone();
                        let checkmark_icon = checkmark_icon.clone();
                        let label = label_outer.clone();
                        let hidden_offset = Px::ZERO
                            - (Px::from(SegmentedButtonDefaults::ICON_SIZE)
                                + Px::from(SEGMENTED_ICON_SPACING))
                                / 2;
                        let label_offset = if custom_icon.is_some() {
                            Dp(0.0)
                        } else if show_selected_icon {
                            Dp::from_pixels_f32(
                                hidden_offset.to_f32() * (1.0 - selection_progress),
                            )
                        } else {
                            Dp::from(hidden_offset)
                        };
                        row()
                            .cross_axis_alignment(CrossAxisAlignment::Center)
                            .children(move || {
                                if let Some(custom_icon) = custom_icon.clone() {
                                    if let Some(checkmark_icon) = checkmark_icon.clone() {
                                        let custom_alpha = 1.0 - selection_alpha;
                                        let custom_scale =
                                            (1.0 - selection_progress.clamp(0.0, 0.99)).max(0.01);
                                        boxed()
                                            .alignment(Alignment::Center)
                                            .modifier(Modifier::new().size(
                                                SegmentedButtonDefaults::ICON_SIZE,
                                                SegmentedButtonDefaults::ICON_SIZE,
                                            ))
                                            .children(move || {
                                                let custom_icon = custom_icon.clone();
                                                let checkmark_icon = checkmark_icon.clone();
                                                visual_layer()
                                                    .scale(custom_scale)
                                                    .opacity(custom_alpha)
                                                    .child(move || {
                                                        if custom_alpha > 0.0 {
                                                            icon_component()
                                                                .painter(custom_icon.clone())
                                                                .size(SegmentedButtonDefaults::ICON_SIZE);
                                                        }
                                                    });
                                                visual_layer()
                                                    .scale(selection_progress.max(0.01))
                                                    .opacity(selection_alpha)
                                                    .child(move || {
                                                        if selection_alpha > 0.0 {
                                                            icon_component()
                                                                .painter(checkmark_icon.clone())
                                                                .size(SegmentedButtonDefaults::ICON_SIZE);
                                                        }
                                                    });
                                            });
                                    } else {
                                        icon_component()
                                            .painter(custom_icon)
                                            .size(SegmentedButtonDefaults::ICON_SIZE);
                                    }
                                } else if let Some(checkmark_icon) = checkmark_icon.clone() {
                                    boxed()
                                        .alignment(Alignment::Center)
                                        .modifier(Modifier::new().size(
                                            SegmentedButtonDefaults::ICON_SIZE,
                                            SegmentedButtonDefaults::ICON_SIZE,
                                        ))
                                        .children(move || {
                                            visual_layer()
                                                .scale(selection_progress.max(0.01))
                                                .opacity(selection_alpha)
                                                .child(move || {
                                                    if selection_alpha > 0.0 {
                                                        icon_component()
                                                            .painter(checkmark_icon.clone())
                                                            .size(SegmentedButtonDefaults::ICON_SIZE);
                                                    }
                                                });
                                        });
                                } else {
                                    spacer().modifier(
                                        Modifier::new().width(SegmentedButtonDefaults::ICON_SIZE),
                                    );
                                }

                                if !label.is_empty() {
                                    spacer()
                                        .modifier(Modifier::new().width(SEGMENTED_ICON_SPACING));
                                    text(label.clone())
                                        .modifier(Modifier::new().offset(label_offset, Dp(0.0)));
                                }
                            });
                    });
            });
        });
}

/// # single_choice_segmented_button_row
///
/// Lay out segmented buttons for single-selection groups.
///
/// ## Usage
///
/// Use when only one option should be active at a time.
///
/// ## Parameters
///
/// - `modifier` — modifiers applied to the row container.
/// - `overlap` — overlap amount between adjacent segments.
/// - `cross_axis_alignment` — cross-axis alignment for segments.
/// - `equal_width` — whether segments should share equal width.
/// - `content` — row content slot.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::segmented_buttons::{
///     SegmentedButtonDefaults, segmented_button, single_choice_segmented_button_row,
/// };
/// use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn demo() {
///     material_theme()
///         .theme(|| MaterialTheme::default())
///         .child(|| {
///             let selected = remember(|| 0usize);
///             single_choice_segmented_button_row().content(move |mode| {
///                 segmented_button(selected.get() == 0).selection_mode(mode)
///                     .label("Day")
///                     .shape(SegmentedButtonDefaults::item_shape(
///                         0,
///                         2,
///                         SegmentedButtonDefaults::shape(),
///                     ))
///                     .on_click(move || selected.set(0));
///                 segmented_button(selected.get() == 1).selection_mode(mode)
///                     .label("Week")
///                     .shape(SegmentedButtonDefaults::item_shape(
///                         1,
///                         2,
///                         SegmentedButtonDefaults::shape(),
///                     ))
///                     .on_click(move || selected.set(1));
///             });
///         });
/// }
///
/// ```
#[tessera]
pub fn single_choice_segmented_button_row(
    modifier: Option<Modifier>,
    overlap: Option<Dp>,
    cross_axis_alignment: Option<CrossAxisAlignment>,
    equal_width: Option<bool>,
    content: Option<RenderSlotWith<SegmentedButtonSelectionMode>>,
) {
    let (modifier, layout_policy, content) = segmented_button_row_parts(
        modifier,
        overlap,
        cross_axis_alignment,
        equal_width,
        content,
    );
    let modifier = modifier
        .focus_group(None)
        .push_semantics(SegmentedGroupSemantics {
            single_choice: true,
        })
        .focus_traversal_policy(
            FocusTraversalPolicy::horizontal()
                .wrap(true)
                .single_tab_stop(true),
        );
    layout(Stack).modifier(modifier).child(move || {
        let content = content;
        tessera_ui::layout::layout(layout_policy.clone()).child(move || {
            let content = content;
            if let Some(content) = content {
                content.render(SegmentedButtonSelectionMode::Single);
            }
        });
    });
}

/// # multi_choice_segmented_button_row
///
/// Lay out segmented buttons for multi-selection groups.
///
/// ## Usage
///
/// Use when multiple options can be active simultaneously.
///
/// ## Parameters
///
/// - `modifier` — modifiers applied to the row container.
/// - `overlap` — overlap amount between adjacent segments.
/// - `cross_axis_alignment` — cross-axis alignment for segments.
/// - `equal_width` — whether segments should share equal width.
/// - `content` — row content slot.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::segmented_buttons::{
///     SegmentedButtonDefaults, multi_choice_segmented_button_row, segmented_button,
/// };
/// use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn demo() {
///     material_theme()
///         .theme(|| MaterialTheme::default())
///         .child(|| {
///             let selected = remember(|| [true, false]);
///             multi_choice_segmented_button_row().content(move |mode| {
///                 segmented_button(selected.get()[0]).selection_mode(mode)
///                     .label("Email")
///                     .shape(SegmentedButtonDefaults::item_shape(
///                         0,
///                         2,
///                         SegmentedButtonDefaults::shape(),
///                     ))
///                     .on_click(move || selected.with_mut(|values| values[0] = !values[0]));
///                 segmented_button(selected.get()[1]).selection_mode(mode)
///                     .label("Push")
///                     .shape(SegmentedButtonDefaults::item_shape(
///                         1,
///                         2,
///                         SegmentedButtonDefaults::shape(),
///                     ))
///                     .on_click(move || selected.with_mut(|values| values[1] = !values[1]));
///             });
///         });
/// }
///
/// ```
#[tessera]
pub fn multi_choice_segmented_button_row(
    modifier: Option<Modifier>,
    overlap: Option<Dp>,
    cross_axis_alignment: Option<CrossAxisAlignment>,
    equal_width: Option<bool>,
    content: Option<RenderSlotWith<SegmentedButtonSelectionMode>>,
) {
    let (modifier, layout_policy, content) = segmented_button_row_parts(
        modifier,
        overlap,
        cross_axis_alignment,
        equal_width,
        content,
    );
    let modifier = modifier
        .focus_group(None)
        .push_semantics(SegmentedGroupSemantics {
            single_choice: false,
        })
        .focus_traversal_policy(FocusTraversalPolicy::horizontal().wrap(true));
    layout(Stack).modifier(modifier).child(move || {
        let content = content;
        tessera_ui::layout::layout(layout_policy.clone()).child(move || {
            let content = content;
            if let Some(content) = content {
                content.render(SegmentedButtonSelectionMode::Multiple);
            }
        });
    });
}

fn segmented_button_row_parts(
    modifier: Option<Modifier>,
    overlap: Option<Dp>,
    cross_axis_alignment: Option<CrossAxisAlignment>,
    equal_width: Option<bool>,
    content: Option<RenderSlotWith<SegmentedButtonSelectionMode>>,
) -> (
    Modifier,
    SegmentedButtonRowLayout,
    Option<RenderSlotWith<SegmentedButtonSelectionMode>>,
) {
    let modifier = modifier.unwrap_or_default();
    let overlap = Px::from(overlap.unwrap_or(SegmentedButtonDefaults::BORDER_WIDTH)).max(Px::ZERO);
    let cross_axis_alignment = cross_axis_alignment.unwrap_or(CrossAxisAlignment::Center);
    let equal_width = equal_width.unwrap_or(true);
    let modifier = modifier.size_in(None, None, Some(SegmentedButtonDefaults::HEIGHT), None);
    let layout_policy = SegmentedButtonRowLayout {
        overlap,
        cross_axis_alignment,
        equal_width,
    };
    (modifier, layout_policy, content)
}

#[derive(Clone, PartialEq)]
struct SegmentedButtonRowLayout {
    overlap: Px,
    cross_axis_alignment: CrossAxisAlignment,
    equal_width: bool,
}

impl tessera_ui::LayoutPolicy for SegmentedButtonRowLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        if children.is_empty() {
            return Ok(result.with_size(ComputedData::ZERO));
        }

        let row_constraint = *input.parent_constraint().as_ref();
        let child_constraint = Constraint::new(
            AxisConstraint::new(Px::ZERO, row_constraint.width.resolve_max()),
            cross_axis_child_constraint(row_constraint.height, self.cross_axis_alignment),
        );

        let mut children_sizes = vec![None; children.len()];
        let mut total_width = Px::ZERO;
        let mut max_width = Px::ZERO;
        let mut max_height = Px::ZERO;
        for (index, &child) in children.iter().enumerate() {
            let child_result = child.measure(input, &child_constraint)?;
            children_sizes[index] = Some(child_result.size());
            total_width += child_result.width;
            max_width = max_width.max(child_result.width);
            max_height = max_height.max(child_result.height);
        }

        if self.equal_width && max_width > Px::ZERO {
            let count = children.len() as i32;
            let available = row_constraint.width.resolve_max();
            let overlap = self
                .overlap
                .min(max_width)
                .min(available.unwrap_or(max_width));
            let target = row_constraint
                .width
                .clamp(max_width * count - overlap * (count - 1));
            let budget = target + overlap * (count - 1);
            let (width, remainder) = (budget / count, budget.0 % count);
            total_width = Px::ZERO;
            max_height = Px::ZERO;

            for (index, &child) in children.iter().enumerate() {
                let child_width = width + Px(i32::from((index as i32) < remainder));
                let equal_constraint = Constraint::new(
                    child_width,
                    cross_axis_child_constraint(row_constraint.height, self.cross_axis_alignment),
                );
                let child_result = child.measure(input, &equal_constraint)?;
                children_sizes[index] = Some(child_result.size());
                total_width += child_result.width;
                max_height = max_height.max(child_result.height);
            }
        }

        let min_child_width = children_sizes
            .iter()
            .filter_map(|size| size.map(|size| size.width))
            .min()
            .unwrap_or(Px::ZERO);
        let overlap = if children.len() > 1 {
            self.overlap.min(min_child_width)
        } else {
            Px::ZERO
        };
        let total_width_with_overlap = if children.len() > 1 {
            total_width - overlap * (children.len() as i32 - 1)
        } else {
            total_width
        };
        let total_width_with_overlap = total_width_with_overlap.max(Px::ZERO);
        let final_width = row_constraint.width.clamp(total_width_with_overlap);
        let final_height = row_constraint.height.clamp(max_height);

        let mut current_x = Px::ZERO;
        for (index, child_size_opt) in children_sizes.iter().enumerate() {
            if let Some(child_size) = child_size_opt {
                let child = children[index];
                let y_offset = crate::layout_flex::cross_axis_offset(
                    child_size.height,
                    final_height,
                    self.cross_axis_alignment,
                );
                result.place_child(child, PxPosition::from_f32_xy(current_x.0 as f32, y_offset));
                current_x += child_size.width;
                if index < children.len() - 1 {
                    current_x -= overlap;
                }
            }
        }

        Ok(result.with_size(ComputedData {
            width: final_width,
            height: final_height,
        }))
    }
}
