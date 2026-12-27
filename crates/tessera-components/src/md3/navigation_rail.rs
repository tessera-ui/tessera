//! Material Design 3 navigation rail with collapsed and expanded layouts.
//!
//! ## Usage
//!
//! Use for primary destinations on wide layouts with a collapsible side rail.
use std::time::Duration;

use tessera_foundation::{
    modifier::{InteractionState, ModifierExt as _, Padding, PointerEventContext, SelectableArgs},
    scroll_physics::ScrollVelocityTracker,
};
use tessera_ui::{
    AxisConstraint, Callback, Color, ComputedData, Constraint, CursorEventContent, Dp,
    FocusRequester, FocusTraversalPolicy, LayoutResult, MeasurementError, Modifier,
    PointerEventPass, PointerInputScope, PressKeyEventType, Px, PxPosition, PxSize, RenderSlot,
    State,
    accesskit::Role,
    launch,
    layout::{MeasureScope, Stack, layout},
    modifier::FocusModifierExt as _,
    popup::{WindowOrigin, popup},
    provide_context, remember,
    system_back::BackSwipeEdge,
    tessera,
    time::Instant,
    use_context, visual_layer,
};

use crate::{
    alignment::{CrossAxisAlignment, MainAxisAlignment},
    animation::{
        Motion, SelectionAnimation, animate_to,
        color_motion::ColorMotion,
        material_motion::{Scalar, Spec},
        run_frames,
        sheet_drag::SheetDrag,
        visibility_motion::{BackPreviewMotion, VisibilityMotion, back_scrim_alpha},
    },
    column::column,
    md3::{
        badge::BadgeDefaults,
        modal_scrim::modal_scrim,
        ripple_state::{RippleSpec, RippleState},
        surface::{SurfaceStyle, surface},
        text::text,
        theme::{ContentColor, MaterialTheme},
    },
    overlay_semantics::dialog_semantics,
    row::row,
    shape_def::{RoundedCorner, Shape},
    spacer::spacer,
};

#[cfg(test)]
#[path = "navigation_destination_tests.rs"]
mod destination_tests;

const COLLAPSED_WIDTH: Dp = Dp(96.0);
const EXPANDED_MIN_WIDTH: Dp = Dp(220.0);
const TOP_PADDING: Dp = Dp(36.0);
const HEADER_BOTTOM_PADDING: Dp = Dp(40.0);
const ITEM_HORIZONTAL_PADDING: Dp = Dp(20.0);
const ITEM_VERTICAL_SPACING_COLLAPSED: Dp = Dp(4.0);
const ITEM_VERTICAL_SPACING_EXPANDED: Dp = Dp(0.0);
const TOP_ICON_ITEM_MIN_HEIGHT: Dp = Dp(56.0);
const START_ICON_ITEM_MIN_HEIGHT: Dp = Dp(56.0);
const INDICATOR_TOP_WIDTH: Dp = Dp(56.0);
const INDICATOR_TOP_HEIGHT: Dp = Dp(32.0);
const INDICATOR_START_HEIGHT: Dp = Dp(56.0);
const INDICATOR_TOP_TO_LABEL_PADDING: Dp = Dp(4.0);
const START_ICON_TO_LABEL_PADDING: Dp = Dp(8.0);
const TOP_ICON_INDICATOR_VERTICAL_PADDING: Dp = Dp(4.0);
const START_ICON_INDICATOR_HORIZONTAL_PADDING: Dp = Dp(16.0);

fn lerp_dp(from: Dp, to: Dp, progress: f32) -> Dp {
    let t = f64::from(progress.clamp(0.0, 1.0));
    Dp(from.0 + (to.0 - from.0) * t)
}

#[derive(Clone, Copy, PartialEq)]
struct RailColorsMotion([ColorMotion; 2]);

impl RailColorsMotion {
    fn new(colors: [Color; 2]) -> Self {
        Self(colors.map(ColorMotion::new))
    }

    fn is_animating(&self) -> bool {
        self.0.iter().any(ColorMotion::is_animating)
    }

    fn value(&self) -> [Color; 2] {
        self.0.map(|motion| motion.value())
    }
}

impl Motion for RailColorsMotion {
    type Target = [Color; 2];

    fn is_settled_at(&self, colors: &[Color; 2]) -> bool {
        !self.is_animating() && self.value() == *colors
    }

    fn retarget(&mut self, colors: [Color; 2], now: Instant) {
        self.advance(now);
        for (motion, color) in self.0.iter_mut().zip(colors) {
            motion.retarget(color, Spec::FastEffects, now, false);
        }
    }

    fn advance(&mut self, now: Instant) -> bool {
        for motion in &mut self.0 {
            motion.advance(now);
        }
        self.is_animating()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum NavigationRailIconPosition {
    #[default]
    Top,
    Start,
}

/// Layout configuration supplied by a navigation rail content slot.
#[derive(Clone, Copy, PartialEq)]
pub struct NavigationRailScope {
    icon_position: NavigationRailIconPosition,
    indicator_start_width: Dp,
    item_min_height: Dp,
    item_spacing: Dp,
    label_alpha: f32,
}

#[tessera]
fn navigation_rail_item_view_content(
    item: Option<NavigationRailItemDefinition>,
    icon_position: Option<NavigationRailIconPosition>,
    selected: Option<bool>,
    selection_fraction: Option<f32>,
    effects_fraction: Option<f32>,
    label_alpha: Option<f32>,
    item_min_height: Option<Dp>,
    interaction_state: Option<State<InteractionState>>,
    ripple_state: Option<State<RippleState>>,
    indicator_geometry: Option<State<RailRippleGeometry>>,
    focus_requester: Option<FocusRequester>,
) {
    let item = item.unwrap_or_default();
    let icon_position = icon_position.unwrap_or_default();
    let selected = selected.unwrap_or(false);
    let selection_fraction = selection_fraction.unwrap_or(0.0);
    let effects_fraction = effects_fraction.unwrap_or(0.0);
    let label_alpha = label_alpha.unwrap_or(1.0);
    let item_min_height = item_min_height.unwrap_or(Dp(0.0));
    let interaction_state = interaction_state.expect("interaction_state must be set");
    let ripple_state = ripple_state.expect("ripple_state must be set");
    let focus_requester = focus_requester.expect("focus_requester must be set");
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let scheme = theme.color_scheme;
    let typography = theme.typography;

    let has_label = !item.label.is_empty();
    let has_icon = item.icon.is_some();
    let has_badge = item.badge.is_some();

    let target_colors = [
        if selected {
            scheme.on_secondary_container
        } else {
            scheme.on_surface_variant
        },
        if selected {
            if icon_position == NavigationRailIconPosition::Start {
                scheme.on_secondary_container
            } else {
                scheme.secondary
            }
        } else {
            scheme.on_surface_variant
        },
    ];
    let color_motion = remember(|| RailColorsMotion::new(target_colors));
    launch(target_colors, animate_to(color_motion, target_colors));
    let [icon_color, label_color] = color_motion.with(RailColorsMotion::value);
    let label_color = label_color.with_alpha(label_color.a * label_alpha);
    let ripple_color = icon_color;
    let indicator_color = scheme.secondary_container.with_alpha(effects_fraction);

    tessera_ui::layout::layout(NavigationRailItemLayout {
        icon_position,
        has_label,
        has_icon,
        has_badge,
        selection_fraction,
        item_min_height,
    })
    .child(move || {
        surface()
            .style(SurfaceStyle::Filled {
                color: indicator_color,
            })
            .shape(Shape::CAPSULE)
            .show_state_layer(false)
            .show_ripple(false)
            .child(|| {});

        surface()
            .style(SurfaceStyle::Filled {
                color: Color::TRANSPARENT,
            })
            .shape(Shape::CAPSULE)
            .modifier(Modifier::new().on_layout_coordinates(
                move |bounds: tessera_ui::LayoutCoordinates| {
                    if let Some(indicator_geometry) = indicator_geometry {
                        if indicator_geometry.with(|geometry| geometry.indicator) != Some(bounds) {
                            indicator_geometry
                                .with_mut(|geometry| geometry.indicator = Some(bounds));
                        }
                    }
                },
            ))
            .enabled(true)
            .interaction_state(interaction_state)
            .focus_requester(focus_requester)
            .show_focus_indicator(true)
            .ripple_color(ripple_color)
            .child(move || {
                surface()
                    .style(SurfaceStyle::Filled {
                        color: Color::TRANSPARENT,
                    })
                    .shape(Shape::CAPSULE)
                    .modifier(Modifier::new().fill_max_size())
                    .enabled(true)
                    .ripple_color(ripple_color)
                    .show_state_layer(false)
                    .interaction_state(interaction_state)
                    .ripple_state(ripple_state)
                    .child(|| {});
            });

        if let Some(draw_icon) = item.icon {
            provide_context(
                ContentColor {
                    current: icon_color,
                },
                || {
                    draw_icon.render();
                },
            );
        }

        if has_label {
            let label = item.label.clone();
            let label_style = match icon_position {
                NavigationRailIconPosition::Top => typography.label_medium,
                NavigationRailIconPosition::Start => typography.label_large,
            };
            provide_context(label_style, move || {
                text(label.clone()).color(label_color).style(label_style);
            });
        }
        if let Some(badge) = item.badge {
            crate::boxed::boxed().children_shared(badge);
        }
    });
}

#[derive(Clone, PartialEq)]
struct NavigationRailItemLayout {
    icon_position: NavigationRailIconPosition,
    has_label: bool,
    has_icon: bool,
    has_badge: bool,
    selection_fraction: f32,
    item_min_height: Dp,
}

impl tessera_ui::LayoutPolicy for NavigationRailItemLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let mut result = LayoutResult::default();
        let children = input.children();
        let parent_width = input
            .parent_constraint()
            .width()
            .resolve_max()
            .unwrap_or(Px::ZERO);
        let min_height = self.item_min_height.to_px();

        let indicator_background = children[0];
        let indicator_ripple = children[1];
        let mut child_index = 2;

        let icon_id = if self.has_icon {
            let id = children[child_index];
            child_index += 1;
            Some(id)
        } else {
            None
        };

        let label_id = if self.has_label {
            let id = children[child_index];
            child_index += 1;
            Some(id)
        } else {
            None
        };

        let child_constraint = Constraint::NONE;
        let icon_size = icon_id
            .map(|id| id.measure(input, &child_constraint))
            .transpose()?
            .map(|size| size.size())
            .unwrap_or(ComputedData::ZERO);
        let badge_id = self.has_badge.then(|| children[child_index]);
        let badge_size = badge_id
            .map(|id| id.measure(input, &child_constraint))
            .transpose()?
            .map(|size| size.size())
            .unwrap_or(ComputedData::ZERO);
        let label_size = label_id
            .map(|id| {
                id.measure(
                    input,
                    &Constraint::new(
                        AxisConstraint::new(
                            Px::ZERO,
                            Some(
                                (parent_width
                                    - if self.icon_position == NavigationRailIconPosition::Start {
                                        ITEM_HORIZONTAL_PADDING.to_px() * 2
                                            + START_ICON_INDICATOR_HORIZONTAL_PADDING.to_px() * 2
                                            + icon_size.width
                                            + if self.has_icon {
                                                START_ICON_TO_LABEL_PADDING.to_px()
                                            } else {
                                                Px::ZERO
                                            }
                                            + badge_size.width
                                            + if self.has_badge {
                                                Dp(8.0).to_px()
                                            } else {
                                                Px::ZERO
                                            }
                                    } else {
                                        Dp(8.0).to_px()
                                    })
                                .max(Px::ZERO),
                            ),
                        ),
                        AxisConstraint::NONE,
                    ),
                )
            })
            .transpose()?
            .map(|size| size.size())
            .unwrap_or(ComputedData::ZERO);

        let expanded = self.icon_position == NavigationRailIconPosition::Start;
        let label_gap = if self.has_icon && self.has_label {
            START_ICON_TO_LABEL_PADDING.to_px()
        } else {
            Px::ZERO
        };
        let badge_gap = if self.has_badge && (self.has_icon || self.has_label) {
            Dp(8.0).to_px()
        } else {
            Px::ZERO
        };
        let content_width =
            icon_size.width + label_gap + label_size.width + badge_gap + badge_size.width;
        let base_width = if expanded {
            (content_width + START_ICON_INDICATOR_HORIZONTAL_PADDING.to_px() * 2)
                .min((parent_width - ITEM_HORIZONTAL_PADDING.to_px() * 2).max(Px::ZERO))
        } else {
            INDICATOR_TOP_WIDTH.to_px()
        };
        let indicator_height = if expanded {
            INDICATOR_START_HEIGHT.to_px().max(
                icon_size
                    .height
                    .max(label_size.height)
                    .max(badge_size.height)
                    + START_ICON_INDICATOR_HORIZONTAL_PADDING.to_px() * 2,
            )
        } else {
            INDICATOR_TOP_HEIGHT.to_px()
        };
        let animated_width =
            Px((base_width.0 as f32 * self.selection_fraction.clamp(0.0, 1.0)).round() as i32);
        let indicator_size = indicator_background
            .measure(
                input,
                &Constraint::new(
                    AxisConstraint::exact(animated_width),
                    AxisConstraint::exact(indicator_height),
                ),
            )?
            .size();
        let indicator_ripple_size = indicator_ripple
            .measure(
                input,
                &Constraint::new(
                    AxisConstraint::exact(base_width),
                    AxisConstraint::exact(indicator_height),
                ),
            )?
            .size();
        let width = parent_width;
        let content_height = if expanded {
            icon_size
                .height
                .max(label_size.height)
                .max(badge_size.height)
                + START_ICON_INDICATOR_HORIZONTAL_PADDING.to_px() * 2
        } else if self.has_label {
            icon_size.height
                + label_size.height
                + TOP_ICON_INDICATOR_VERTICAL_PADDING.to_px() * 3
                + INDICATOR_TOP_TO_LABEL_PADDING.to_px()
        } else {
            icon_size.height.max(INDICATOR_TOP_HEIGHT.to_px())
        };
        let height = input
            .parent_constraint()
            .height()
            .clamp(min_height.max(content_height));

        match self.icon_position {
            NavigationRailIconPosition::Start => {
                let horizontal_padding = ITEM_HORIZONTAL_PADDING.to_px();
                let ripple_x = horizontal_padding;
                let ripple_y = (height - indicator_ripple_size.height) / 2;
                result.place_child(indicator_ripple, PxPosition::new(ripple_x, ripple_y));

                let indicator_x =
                    ripple_x + (indicator_ripple_size.width - indicator_size.width) / 2;
                let indicator_y = (height - indicator_size.height) / 2;
                result.place_child(
                    indicator_background,
                    PxPosition::new(indicator_x, indicator_y),
                );

                let content_x =
                    horizontal_padding + START_ICON_INDICATOR_HORIZONTAL_PADDING.to_px();

                if let Some(icon_id) = icon_id {
                    let icon_y = (height - icon_size.height) / 2;
                    result.place_child(icon_id, PxPosition::new(content_x, icon_y));
                }

                if let Some(label_id) = label_id {
                    let label_y = (height - label_size.height) / 2;
                    let label_x = if self.has_icon {
                        content_x + icon_size.width + START_ICON_TO_LABEL_PADDING.to_px()
                    } else {
                        content_x
                    };
                    result.place_child(label_id, PxPosition::new(label_x, label_y));
                }

                if let Some(badge_id) = badge_id {
                    let badge_x =
                        content_x + icon_size.width + label_gap + label_size.width + badge_gap;
                    result.place_child(
                        badge_id,
                        PxPosition::new(badge_x, (height - badge_size.height) / 2),
                    );
                }

                return Ok(result.with_size(ComputedData { width, height }));
            }
            NavigationRailIconPosition::Top => {}
        }

        if !self.has_label {
            let ripple_x = (width - indicator_ripple_size.width) / 2;
            let ripple_y = (height - indicator_ripple_size.height) / 2;
            let indicator_x = (width - indicator_size.width) / 2;
            let indicator_y = (height - indicator_size.height) / 2;
            result.place_child(
                indicator_background,
                PxPosition::new(indicator_x, indicator_y),
            );
            result.place_child(indicator_ripple, PxPosition::new(ripple_x, ripple_y));

            if let Some(icon_id) = icon_id {
                let icon_x = (width - icon_size.width) / 2;
                let icon_y = (height - icon_size.height) / 2;
                result.place_child(icon_id, PxPosition::new(icon_x, icon_y));
            }

            if let Some(badge_id) = badge_id {
                let large = badge_size.width > BadgeDefaults::SIZE.to_px();
                let dx = if large {
                    BadgeDefaults::WITH_CONTENT_HORIZONTAL_OFFSET
                } else {
                    BadgeDefaults::OFFSET
                }
                .to_px();
                let dy = if large {
                    BadgeDefaults::WITH_CONTENT_VERTICAL_OFFSET
                } else {
                    BadgeDefaults::OFFSET
                }
                .to_px();
                result.place_child(
                    badge_id,
                    PxPosition::new(
                        (width + icon_size.width) / 2 - dx,
                        (height - icon_size.height) / 2 - badge_size.height + dy,
                    ),
                );
            }

            return Ok(result.with_size(ComputedData { width, height }));
        }

        let indicator_vertical_padding_px = TOP_ICON_INDICATOR_VERTICAL_PADDING.to_px();
        let content_height = icon_size.height
            + indicator_vertical_padding_px
            + INDICATOR_TOP_TO_LABEL_PADDING.to_px()
            + label_size.height;
        let content_vertical_padding =
            ((height - content_height) / 2).max(indicator_vertical_padding_px);

        let icon_x = (width - icon_size.width) / 2;
        let label_x = (width - label_size.width) / 2;
        let indicator_x = (width - indicator_size.width) / 2;
        let ripple_x = (width - indicator_ripple_size.width) / 2;

        let indicator_y = content_vertical_padding - indicator_vertical_padding_px;
        let icon_y = content_vertical_padding;
        let ripple_y = indicator_y;
        let label_y = content_vertical_padding
            + icon_size.height
            + indicator_vertical_padding_px
            + INDICATOR_TOP_TO_LABEL_PADDING.to_px();

        result.place_child(
            indicator_background,
            PxPosition::new(indicator_x, indicator_y),
        );
        result.place_child(indicator_ripple, PxPosition::new(ripple_x, ripple_y));

        if let Some(icon_id) = icon_id {
            result.place_child(icon_id, PxPosition::new(icon_x, icon_y));
        }

        if let Some(label_id) = label_id {
            result.place_child(label_id, PxPosition::new(label_x, label_y));
        }

        if let Some(badge_id) = badge_id {
            let large = badge_size.width > BadgeDefaults::SIZE.to_px();
            let dx = if large {
                BadgeDefaults::WITH_CONTENT_HORIZONTAL_OFFSET
            } else {
                BadgeDefaults::OFFSET
            }
            .to_px();
            let dy = if large {
                BadgeDefaults::WITH_CONTENT_VERTICAL_OFFSET
            } else {
                BadgeDefaults::OFFSET
            }
            .to_px();
            result.place_child(
                badge_id,
                PxPosition::new(
                    icon_x + icon_size.width - dx,
                    icon_y - badge_size.height + dy,
                ),
            );
        }

        Ok(result.with_size(ComputedData { width, height }))
    }
}

#[tessera]
fn navigation_rail_item_view(
    item: Option<NavigationRailItemDefinition>,
    selected: Option<bool>,
    selection_fraction: Option<f32>,
    effects_fraction: Option<f32>,
    label_alpha: Option<f32>,
    icon_position: Option<NavigationRailIconPosition>,
    indicator_start_width: Option<Dp>,
    item_min_height: Option<Dp>,
) {
    let item = item.unwrap_or_default();
    let selected = selected.unwrap_or(false);
    let selection_fraction = selection_fraction.unwrap_or(0.0);
    let effects_fraction = effects_fraction.unwrap_or(0.0);
    let label_alpha = label_alpha.unwrap_or(1.0);
    let icon_position = icon_position.unwrap_or_default();
    let indicator_start_width = indicator_start_width.unwrap_or(Dp(0.0));
    let item_min_height = item_min_height.unwrap_or(Dp(0.0));
    let interaction_state = remember(InteractionState::new);
    let ripple_state = remember(RippleState::new);
    let focus = remember(FocusRequester::new).get();

    let label = item.label.clone();
    let description = item.accessibility_description.clone();
    let on_click = item.on_click;
    let ripple_size = match icon_position {
        NavigationRailIconPosition::Top => {
            PxSize::new(INDICATOR_TOP_WIDTH.to_px(), INDICATOR_TOP_HEIGHT.to_px())
        }
        NavigationRailIconPosition::Start => PxSize::new(
            indicator_start_width.to_px(),
            INDICATOR_START_HEIGHT.to_px(),
        ),
    };

    let indicator_geometry = remember(RailRippleGeometry::default);
    let on_press = {
        move |ctx: PointerEventContext| {
            let spec = RippleSpec {
                bounded: true,
                radius: None,
            };
            ripple_state.with_mut(|state| {
                let geometry = indicator_geometry.get();
                let (position, size) = if let (Some(target), Some(indicator)) =
                    (geometry.target, geometry.indicator)
                {
                    let point = target.local_to_window.map_point(PxPosition::from_f32_xy(
                        ctx.normalized_pos[0] * ctx.size.width.to_f32(),
                        ctx.normalized_pos[1] * ctx.size.height.to_f32(),
                    ));
                    let point = indicator.local_to_window.inverse_point(point);
                    (
                        [
                            point.x / indicator.local_size.width.to_f32().max(1.0),
                            point.y / indicator.local_size.height.to_f32().max(1.0),
                        ],
                        indicator.local_size,
                    )
                } else {
                    (ctx.normalized_pos, ripple_size)
                };
                state.start_animation_with_spec(position, size, spec, ctx.timestamp);
            });
        }
    };
    let on_release = {
        move |_ctx: PointerEventContext| {
            ripple_state.with_mut(|state| state.release());
        }
    };

    let selectable_args = SelectableArgs {
        selected,
        on_click,
        enabled: true,
        role: Some(Role::Tab),
        label: Some(label),
        description,
        interaction_state: Some(interaction_state),
        focus_requester: Some(focus),
        on_press: Some(on_press.into()),
        on_release: Some(on_release.into()),
    };

    let modifier = Modifier::new()
        .selectable(selectable_args)
        .on_layout_coordinates(move |bounds: tessera_ui::LayoutCoordinates| {
            if indicator_geometry.with(|geometry| geometry.target) != Some(bounds) {
                indicator_geometry.with_mut(|geometry| geometry.target = Some(bounds));
            }
        });
    layout(Stack).modifier(modifier).child({
        let item = item.clone();
        move || {
            navigation_rail_item_view_content()
                .item(item.clone())
                .icon_position(icon_position)
                .selected(selected)
                .selection_fraction(selection_fraction)
                .effects_fraction(effects_fraction)
                .label_alpha(label_alpha)
                .item_min_height(item_min_height)
                .interaction_state(interaction_state)
                .ripple_state(ripple_state)
                .indicator_geometry(indicator_geometry)
                .focus_requester(focus);
        }
    });
}

#[derive(Clone, Copy, Default, PartialEq)]
struct RailRippleGeometry {
    target: Option<tessera_ui::LayoutCoordinates>,
    indicator: Option<tessera_ui::LayoutCoordinates>,
}

#[derive(Clone, PartialEq, Default)]
struct NavigationRailItemDefinition {
    label: String,
    icon: Option<RenderSlot>,
    badge: Option<RenderSlot>,
    accessibility_description: Option<String>,
    on_click: Callback,
}

/// # navigation_rail_item
///
/// Renders a single destination inside [`navigation_rail`].
///
/// ## Usage
///
/// Declare one primary destination in a navigation rail content slot.
///
/// ## Parameters
///
/// - `rail` — layout configuration supplied by the parent content slot.
/// - `label` — text label shown next to or below the icon.
/// - `icon` — optional icon rendered for the item.
/// - `badge` — optional update marker, overlapping a collapsed icon or
///   following an expanded label.
/// - `accessibility_description` — additional announcement such as a
///   notification count.
/// - `selected` — whether this item is the active destination.
/// - `on_click` — callback invoked after the item becomes selected.
#[tessera]
pub fn navigation_rail_item(
    rail: NavigationRailScope,
    #[prop(into)] label: Option<String>,
    icon: Option<RenderSlot>,
    on_click: Option<Callback>,
    selected: Option<bool>,
    badge: Option<RenderSlot>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let label = label.unwrap_or_default();
    let on_click = on_click.unwrap_or_default();
    let selected = selected.unwrap_or(false);
    let composition = rail;

    // Each item owns its own selection animation, keyed by call position, so
    // there is no shared index registry that could drift across rebuilds.
    let animation = remember(|| SelectionAnimation::new(selected));
    launch(selected, animate_to(animation, selected));
    let selection_fraction = animation.with(SelectionAnimation::progress);
    let effects_fraction = animation.with(SelectionAnimation::effects_progress);

    let item_spacing = composition.item_spacing;
    layout(Stack)
        .modifier(Modifier::new().padding(Padding::new(Dp::ZERO, Dp::ZERO, Dp::ZERO, item_spacing)))
        .child(move || {
            let item = NavigationRailItemDefinition {
                label: label.clone(),
                icon,
                badge,
                accessibility_description: accessibility_description.clone(),
                on_click,
            };
            navigation_rail_item_view()
                .item(item)
                .selected(selected)
                .selection_fraction(selection_fraction)
                .effects_fraction(effects_fraction)
                .label_alpha(composition.label_alpha)
                .icon_position(composition.icon_position)
                .indicator_start_width(composition.indicator_start_width)
                .item_min_height(composition.item_min_height);
        });
}

/// # navigation_rail
///
/// Navigation rail that switches between collapsed and expanded layouts for
/// primary destinations.
///
/// ## Usage
///
/// Use for tablet and desktop layouts with 3-7 primary destinations.
///
/// ## Parameters
///
/// - `expanded` — whether the rail renders in expanded (icon-start) mode.
/// - `content` — item declarations rendered in the rail.
/// - `header` — optional header rendered above items.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::{navigation_rail::{navigation_rail, navigation_rail_item}, theme::material_theme};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn demo() {
///     let selected = remember(|| 0usize);
///     material_theme().child(move || navigation_rail().expanded(true).content(move |rail| {
///         navigation_rail_item(rail)
///             .label("Home")
///             .selected(selected.get() == 0)
///             .on_click(move || selected.set(0));
///         navigation_rail_item(rail)
///             .label("Settings")
///             .selected(selected.get() == 1)
///             .on_click(move || selected.set(1));
///     }));
/// }
/// ```
#[tessera]
pub fn navigation_rail(
    expanded: Option<bool>,
    content: Option<tessera_ui::RenderSlotWith<NavigationRailScope>>,
    header: Option<RenderSlot>,
) {
    let expanded = expanded.unwrap_or(false);
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let controller = remember(|| NavigationRailExpansion::new(expanded));
    launch(expanded, animate_to(controller, expanded));
    let expand_fraction = controller.with(NavigationRailExpansion::expand_fraction);

    let icon_position = if expand_fraction >= 0.5 {
        NavigationRailIconPosition::Start
    } else {
        NavigationRailIconPosition::Top
    };

    let container_width = lerp_dp(COLLAPSED_WIDTH, EXPANDED_MIN_WIDTH, expand_fraction);
    let item_min_height = lerp_dp(
        TOP_ICON_ITEM_MIN_HEIGHT,
        START_ICON_ITEM_MIN_HEIGHT,
        expand_fraction,
    );
    let item_spacing = lerp_dp(
        ITEM_VERTICAL_SPACING_COLLAPSED,
        ITEM_VERTICAL_SPACING_EXPANDED,
        expand_fraction,
    );
    let label_alpha = ((expand_fraction - 0.5).abs() / 0.15).clamp(0.0, 1.0);
    let indicator_start_width =
        Dp((container_width.0 - ITEM_HORIZONTAL_PADDING.0 * 2.0).max(INDICATOR_TOP_WIDTH.0));
    let composition = NavigationRailScope {
        icon_position,
        indicator_start_width,
        item_min_height,
        item_spacing,
        label_alpha,
    };

    let modifier = Modifier::new()
        .focus_group(None)
        .focus_traversal_policy(FocusTraversalPolicy::vertical().wrap(true));
    layout(Stack).modifier(modifier).child(move || {
        surface()
            .modifier(Modifier::new().fill_max_height().width(container_width))
            .style(scheme.surface.into())
            .block_input(true)
            .child(move || {
                navigation_rail_content()
                    .composition(composition)
                    .header_optional(header)
                    .content_optional(content);
            });
    });
}

#[tessera]
fn navigation_rail_content(
    composition: Option<NavigationRailScope>,
    header: Option<RenderSlot>,
    content: Option<tessera_ui::RenderSlotWith<NavigationRailScope>>,
) {
    let content_context = composition.expect("rail content requires item composition");
    column()
        .modifier(Modifier::new().fill_max_size().padding(Padding::new(
            Dp::ZERO,
            TOP_PADDING,
            Dp::ZERO,
            Dp::ZERO,
        )))
        .main_axis_alignment(MainAxisAlignment::Start)
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .children(move || {
            if let Some(header) = header {
                row()
                    .modifier(Modifier::new().padding(Padding::new(
                        ITEM_HORIZONTAL_PADDING,
                        Dp::ZERO,
                        Dp::ZERO,
                        Dp::ZERO,
                    )))
                    .children(move || {
                        header.render();
                    });
                spacer().modifier(Modifier::new().height(HEADER_BOTTOM_PADDING));
            }

            if let Some(content) = content {
                content.render(content_context);
            }
        });
}

async fn modal_rail_drag_detector(
    mut scope: PointerInputScope,
    drag: State<SheetDrag>,
    visibility: State<VisibilityMotion>,
    open: State<bool>,
    requests: State<u64>,
    on_close: Callback,
) {
    struct DragLease {
        drag: State<SheetDrag>,
        claimed: bool,
    }
    impl Drop for DragLease {
        fn drop(&mut self) {
            if self.claimed && self.drag.is_alive() {
                self.drag.with_mut(SheetDrag::settle);
            }
        }
    }
    loop {
        let Some(down) = scope
            .await_first_down(
                PointerEventPass::Initial,
                Some(PressKeyEventType::Left),
                tessera_ui::DownRequirement::Any,
            )
            .await
        else {
            return;
        };
        if !open.get() {
            continue;
        }
        let Some(start) = down.position else { continue };
        let mut previous = start;
        let mut lease = DragLease {
            drag,
            claimed: false,
        };
        let mut velocity = ScrollVelocityTracker::new(
            down.change.timestamp,
            Duration::from_millis(90),
            Duration::from_millis(65),
        );
        loop {
            let event = scope.await_pointer_event(PointerEventPass::Initial).await;
            if event.is_cancelled() {
                return;
            }
            let Some(change) = event
                .changes
                .iter()
                .find(|change| change.pointer_id == down.change.pointer_id)
            else {
                continue;
            };
            match change.content {
                CursorEventContent::Cancelled(_) => break,
                CursorEventContent::Released(_) => {
                    if lease.claimed && !change.is_consumed() {
                        lease.claimed = false;
                        let vx = velocity
                            .resolve(change.timestamp)
                            .map(|v| {
                                event
                                    .local_to_window
                                    .inverse_vector(PxPosition::from_f32_xy(v.x, 0.0))
                                    .x
                            })
                            .unwrap_or(0.0);
                        let open_fraction = visibility.with(VisibilityMotion::position_fraction);
                        let should_close = drag.with_mut(|d| {
                            d.release(
                                -vx,
                                EXPANDED_MIN_WIDTH.0 * 0.5,
                                400.0,
                                open_fraction,
                                EXPANDED_MIN_WIDTH.0,
                                Some(change.timestamp),
                            )
                        });
                        requests.set(requests.get().wrapping_add(1));
                        if should_close {
                            on_close.call();
                        }
                    }
                    break;
                }
                CursorEventContent::Moved(point) => {
                    let travel = point - start;
                    let delta = point - previous;
                    previous = point;
                    if !lease.claimed
                        && (travel.x.abs() < Dp(8.0).to_pixels_f32()
                            || travel.x.abs() <= travel.y.abs()
                            || travel.x > 0.0)
                    {
                        continue;
                    }
                    let event = scope.await_pointer_event(PointerEventPass::Main).await;
                    if event.is_cancelled() {
                        return;
                    }
                    if let Some(mut change) = event.changes.into_iter().find(|change| {
                        change.pointer_id == down.change.pointer_id && !change.is_consumed()
                    }) {
                        let local = event.local_to_window.inverse_vector(delta);
                        drag.with_mut(|d| {
                            if !lease.claimed {
                                d.set_extent(EXPANDED_MIN_WIDTH.0);
                                d.grab();
                            }
                            d.apply_delta(-local.x);
                        });
                        lease.claimed = true;
                        velocity.push_delta(change.timestamp, delta.x, 0.0);
                        change.consume();
                    } else {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
}

/// # modal_navigation_rail
///
/// Show an expanded navigation rail above page content for space-constrained
/// navigation.
///
/// ## Usage
///
/// Open primary and secondary destinations from a menu without moving the page
/// layout.
///
/// ## Parameters
///
/// - `is_open` — whether the modal rail is visible.
/// - `on_close_request` — dismissal callback for the scrim, unhandled Escape,
///   and system back.
/// - `accessibility_label` — accessible name for the modal navigation dialog.
/// - `header` — optional menu or action displayed above destinations.
/// - `content` — expanded destination items; close the rail in their activation
///   callbacks.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::{
///     button::button,
///     navigation_rail::{modal_navigation_rail, navigation_rail_item},
///     text::text,
///     theme::material_theme,
/// };
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn navigation() {
///     let open = remember(|| true);
///     let selected = remember(|| 0usize);
///     material_theme().child(move || {
///         assert!(open.get());
///         modal_navigation_rail(open.get())
///             .accessibility_label("Mail navigation")
///             .on_close_request(move || open.set(false))
///             .content(move |rail| {
///                 navigation_rail_item(rail)
///                     .label("Inbox")
///                     .selected(selected.get() == 0)
///                     .on_click(move || {
///                         selected.set(0);
///                         open.set(false);
///                     });
///             });
///         button().on_click(move || open.set(true)).child(|| {
///             text("Open navigation");
///         });
///     });
/// }
/// ```
#[tessera]
pub fn modal_navigation_rail(
    is_open: bool,
    on_close_request: Option<Callback>,
    #[prop(into)] accessibility_label: Option<String>,
    header: Option<RenderSlot>,
    content: Option<tessera_ui::RenderSlotWith<NavigationRailScope>>,
) {
    let was_open = remember(|| is_open);
    let visibility = remember(|| VisibilityMotion::new(is_open, true));
    let back_motion = remember(BackPreviewMotion::new);
    let drag_motion = remember(SheetDrag::new);
    let requests = remember(|| 0_u64);
    let rail_height_dp = remember(|| 480.0_f64);
    if was_open.get() != is_open {
        was_open.set(is_open);
        requests.set(requests.get().wrapping_add(1));
        if is_open {
            visibility.with_mut(|motion| motion.request(true));
            back_motion.with_mut(BackPreviewMotion::on_open);
            drag_motion.with_mut(SheetDrag::settle);
        } else {
            if let Some((open_fraction, norm_velocity, released_at)) =
                drag_motion.with_mut(SheetDrag::take_dismiss_handoff)
            {
                visibility.with_mut(|motion| {
                    motion.request_close_from_drag(open_fraction, norm_velocity, released_at)
                });
                drag_motion.with_mut(SheetDrag::reset);
            } else {
                visibility.with_mut(|motion| motion.request(false));
                drag_motion.with_mut(SheetDrag::settle);
            }
            back_motion.with_mut(BackPreviewMotion::on_close);
        }
    }
    let sample = visibility.with(VisibilityMotion::sample);
    let back = back_motion.with(BackPreviewMotion::sample);
    let drag_animating = drag_motion.with(SheetDrag::is_animating);
    if (is_open && back.active) || drag_animating || sample.active {
        launch(
            requests.get(),
            run_frames(visibility, move |visibility, now| {
                let vis_active = visibility.advance(now);
                let back_active = back_motion.with_mut(|motion| motion.advance(now));
                let drag_active = drag_motion.with_mut(|motion| motion.advance(now));
                if !is_open && !vis_active {
                    back_motion.with_mut(BackPreviewMotion::reset);
                }
                (is_open && back_active) || drag_active || vis_active
            }),
        );
    }
    if !is_open && !sample.active {
        return;
    }
    let drag_offset = drag_motion.with(SheetDrag::offset);
    let rail_width_px = EXPANDED_MIN_WIDTH.to_pixels_f32().max(1.0);
    let slide_dx = -rail_width_px * (1.0 - sample.position) - drag_offset;
    let drag_dim = (1.0 - drag_offset / rail_width_px).clamp(0.0, 1.0);
    let scrim_alpha = back_scrim_alpha(sample.opacity * drag_dim * 0.32, back.progress);
    let back_scale_x = (1.0 - (24.0 / EXPANDED_MIN_WIDTH.0) as f32 * back.progress).max(0.01);
    let back_scale_y = if back.edge == BackSwipeEdge::Left {
        1.0
    } else {
        let h = rail_height_dp.get().max(48.0);
        (1.0 - ((48.0 / h).min(0.15) as f32) * back.progress).max(0.01)
    };
    let close_cb = on_close_request.unwrap_or_default();
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    popup(WindowOrigin)
        .modal(true)
        .dismiss_on_outside_press(false)
        .dismiss_on_back(is_open)
        .dismiss_on_escape(is_open)
        .on_back_preview(move |event| {
            back_motion.with_mut(|motion| motion.preview_back(event));
            requests.set(requests.get().wrapping_add(1));
        })
        .on_dismiss_request(close_cb)
        .child(move || {
            modal_scrim(scheme.scrim.with_alpha(scrim_alpha))
                .on_dismiss_optional(is_open.then_some(on_close_request).flatten());
            let modifier = dialog_semantics(Modifier::new(), accessibility_label.clone(), true)
                .pointer_input((drag_motion, close_cb), move |scope| {
                    modal_rail_drag_detector(
                        scope,
                        drag_motion,
                        visibility,
                        was_open,
                        requests,
                        close_cb,
                    )
                })
                .on_layout_coordinates(move |coords: tessera_ui::LayoutCoordinates| {
                    if back_motion.with(|m| m.sample().progress > 0.0) {
                        return;
                    }
                    let h = Dp::from_pixels_f64(f64::from(coords.local_size.height.0)).0;
                    if h > 0.0 && (rail_height_dp.get() - h).abs() > 0.5 {
                        rail_height_dp.set(h);
                    }
                });
            let header = header.clone();
            let content = content.clone();
            visual_layer()
                .scale_x(back_scale_x)
                .scale_y(back_scale_y)
                .translation(PxPosition::from_f32_xy(slide_dx, 0.0))
                .pivot([0.0, 0.5])
                .child(move || {
                    let modifier = modifier.clone();
                    let header = header.clone();
                    let content = content.clone();
                    surface()
                        .modifier(modifier.width(EXPANDED_MIN_WIDTH).fill_max_height())
                        .style(scheme.surface_container_low.into())
                        .elevation(Dp(1.0))
                        .shape(Shape::RoundedRectangle {
                            top_left: RoundedCorner::ZERO,
                            top_right: RoundedCorner::manual(Dp(16.0), 2.0),
                            bottom_right: RoundedCorner::manual(Dp(16.0), 2.0),
                            bottom_left: RoundedCorner::ZERO,
                        })
                        .block_input(true)
                        .child(move || {
                            navigation_rail_content()
                                .composition(NavigationRailScope {
                                    icon_position: NavigationRailIconPosition::Start,
                                    indicator_start_width: Dp(
                                        EXPANDED_MIN_WIDTH.0 - ITEM_HORIZONTAL_PADDING.0 * 2.0
                                    ),
                                    item_min_height: START_ICON_ITEM_MIN_HEIGHT,
                                    item_spacing: ITEM_VERTICAL_SPACING_EXPANDED,
                                    label_alpha: 1.0,
                                })
                                .header_optional(header)
                                .content_optional(content);
                        });
                });
        });
}

/// Expansion animation state for the navigation rail container.
#[derive(Clone, Copy, PartialEq)]
struct NavigationRailExpansion {
    expanded: bool,
    scalar: Scalar,
}

impl NavigationRailExpansion {
    fn new(expanded: bool) -> Self {
        Self {
            expanded,
            scalar: Scalar::new(f64::from(expanded)),
        }
    }

    fn expand_fraction(&self) -> f32 {
        self.scalar.value as f32
    }
}

impl Motion for NavigationRailExpansion {
    type Target = bool;

    fn is_settled_at(&self, expanded: &bool) -> bool {
        let target = f64::from(*expanded);
        self.expanded == *expanded && !self.scalar.is_animating() && self.scalar.value == target
    }

    fn retarget(&mut self, expanded: bool, now: Instant) {
        self.expanded = expanded;
        self.scalar
            .retarget(f64::from(expanded), Spec::StandardSpatial, now);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.scalar.advance(now);
        self.scalar.is_animating()
    }
}
#[cfg(test)]
mod tests {
    use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
    use tessera_ui::{Dp, Modifier, Px, PxPosition, remember, tessera};

    use crate::{
        column::column,
        md3::{
            lazy_list::lazy_column,
            theme::{MaterialTheme, material_theme},
        },
        spacer::spacer,
    };

    use super::{navigation_rail, navigation_rail_item};

    #[tessera]
    fn navigation_rail_row() {
        let selected = remember(|| 0usize);
        column().children(move || {
            navigation_rail().content(move |rail| {
                navigation_rail_item(rail)
                    .label("Home")
                    .selected(selected.get() == 0)
                    .on_click(move || selected.set(0));
                navigation_rail_item(rail)
                    .label("Search")
                    .selected(selected.get() == 1)
                    .on_click(move || selected.set(1));
                navigation_rail_item(rail)
                    .label("Settings")
                    .selected(selected.get() == 2)
                    .on_click(move || selected.set(2));
            });
            if selected.get() == 1 {
                spacer().modifier(Modifier::new().width(Dp(10.0)).height(Dp(10.0)).semantics(
                    SemanticsArgs {
                        test_tag: Some("rail-search-active".to_string()),
                        ..Default::default()
                    },
                ));
            }
        });
    }

    #[tessera]
    fn navigation_rail_click_probe() {
        material_theme()
            .theme(MaterialTheme::default)
            .child(move || {
                lazy_column().item(move || {
                    navigation_rail_row();
                });
            });
    }

    #[test]
    fn clicking_middle_item_selects_middle_item() {
        let mut session = tessera_ui::testing::UiTest::new()
            .content(navigation_rail_click_probe)
            .viewport(200, 400);
        session.frame();

        let position = PxPosition::new(Px::new(48), Px::new(144));
        // Move the pointer over the middle item first so it rebuilds in
        // isolation inside `lazy_column`; the per-item selection must still
        // resolve to the middle destination after the click.
        session.pointer_move(tessera_ui::MOUSE_POINTER_ID, position);
        session.frames(1);
        session.click_at(position);
        session.frames(37).node("rail-search-active").exists();
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod modal_tests {

    use tessera_ui::{
        MOUSE_POINTER_ID, PressKeyEventType,
        accesskit::{Action, Node, NodeId},
        testing::UiTest,
    };

    use crate::md3::{button::button, text::text, theme::material_theme};

    use super::*;

    #[tessera]
    fn fixture(output: tessera_ui::testing::TestProbe<Option<(State<bool>, State<usize>)>>) {
        let open = remember(|| false);
        let selected = remember(|| 0usize);
        output.set(Some((open, selected)));
        material_theme().child(move || {
            column()
                .modifier(Modifier::new().size(Dp(600.0), Dp(480.0)))
                .children(move || {
                    button()
                        .accessibility_label("Open rail")
                        .on_click(move || open.set(true))
                        .child(|| {
                            text("Open rail");
                        });
                });
            modal_navigation_rail(open.get())
                .accessibility_label("Mail destinations")
                .on_close_request(move || open.set(false))
                .header(move || {
                    button()
                        .accessibility_label("Close rail")
                        .on_click(move || open.set(false))
                        .child(|| {
                            text("Close rail");
                        });
                })
                .content(move |rail| {
                    for (index, label) in ["Inbox", "Saved"].into_iter().enumerate() {
                        navigation_rail_item(rail)
                            .label(label)
                            .selected(selected.get() == index)
                            .on_click(move || {
                                selected.set(index);
                                open.set(false);
                            });
                    }
                });
        });
    }

    fn node(renderer: &UiTest, role: Role, label: &str) -> (NodeId, Node) {
        renderer
            .accessibility_snapshot()
            .unwrap()
            .nodes
            .into_iter()
            .find(|(_, node)| {
                node.role() == role && node.label() == Some(label) && !node.is_hidden()
            })
            .unwrap_or_else(|| panic!("missing visible {role:?}: {label}"))
    }

    fn action(renderer: &mut UiTest, target: NodeId, action: Action) {
        assert!(renderer.accessibility_action(target, action));
        renderer.frames(4);
    }

    #[test]
    fn modal_scrim_destination_and_escape_restore_origin_without_focus_activation() {
        crate::test_utils::run_isolated_test(
            "md3::navigation_rail::modal_tests::modal_scrim_destination_and_escape_restore_origin_without_focus_activation",
            || {
                let output = tessera_ui::testing::TestProbe::default();
                let mut renderer = UiTest::new()
                    .viewport(600, 480)
                    .content(|| fixture(output.clone()));
                renderer.frames(4);
                for dismiss in 0..3 {
                    let origin = node(&renderer, Role::Button, "Open rail").0;
                    action(&mut renderer, origin, Action::Focus);
                    action(&mut renderer, origin, Action::Click);
                    renderer.settle();
                    assert!(output.get().expect("mounted modal rail").0.get());
                    let snapshot = renderer.accessibility_snapshot().unwrap();
                    assert!(!snapshot.nodes.iter().any(|(id, _)| *id == origin));
                    let dialog = node(&renderer, Role::Dialog, "Mail destinations").1;
                    let bounds = dialog.bounds().unwrap();
                    assert_eq!(
                        (bounds.x0, bounds.y0, bounds.width(), bounds.height()),
                        (0.0, 0.0, 220.0, 480.0)
                    );
                    node(&renderer, Role::Button, "Close rail");
                    node(&renderer, Role::Tab, "Inbox");
                    let saved = node(&renderer, Role::Tab, "Saved").0;
                    let selected = output.get().expect("mounted modal rail").1.get();
                    action(&mut renderer, saved, Action::Focus);
                    assert_eq!(renderer.accessibility_snapshot().unwrap().focus, saved);
                    assert_eq!(output.get().expect("mounted modal rail").1.get(), selected);
                    assert!(output.get().expect("mounted modal rail").0.get());
                    match dismiss {
                        0 => {
                            let point = PxPosition::from_f32_xy(550.0, 240.0);
                            renderer.pointer_move(MOUSE_POINTER_ID, point);
                            renderer.pointer_press(
                                MOUSE_POINTER_ID,
                                point,
                                PressKeyEventType::Left,
                            );
                            renderer.pointer_release(
                                MOUSE_POINTER_ID,
                                point,
                                PressKeyEventType::Left,
                            );
                        }
                        1 => action(&mut renderer, saved, Action::Click),
                        _ => {
                            renderer.press_key(tessera_ui::winit::keyboard::NamedKey::Escape);
                        }
                    }
                    renderer.settle();
                    assert!(!output.get().expect("mounted modal rail").0.get());
                    assert_eq!(renderer.accessibility_snapshot().unwrap().focus, origin);
                    assert_eq!(
                        output.get().expect("mounted modal rail").1.get(),
                        if dismiss == 0 { 0 } else { 1 }
                    );
                }
            },
        );
    }

    #[test]
    fn expansion_mid_flight_reversal_preserves_position_and_velocity() {
        let mut expansion = NavigationRailExpansion::new(false);
        expansion.retarget(true, crate::animation::test_instant(0));
        expansion.advance(crate::animation::test_instant(60_000_000));
        let mid_value = expansion.expand_fraction();
        let mid_velocity = expansion.scalar.velocity;
        assert!(mid_value > 0.1 && mid_value < 0.9);
        assert!(mid_velocity > 0.0);

        expansion.retarget(false, crate::animation::test_instant(60_000_000));
        assert_eq!(expansion.expand_fraction(), mid_value);
        assert_eq!(expansion.scalar.velocity, mid_velocity);

        expansion.advance(crate::animation::test_instant(70_000_000));
        assert!(expansion.expand_fraction() > mid_value);
        expansion.advance(crate::animation::test_instant(600_000_000));
        assert_eq!(expansion.expand_fraction(), 0.0);
        assert!(!expansion.scalar.is_animating());
    }

    #[tessera]
    fn non_dismissible_fixture(open_probe: tessera_ui::testing::TestProbe<Option<State<bool>>>) {
        let open = remember(|| false);
        open_probe.set(Some(open));
        material_theme().child(move || {
            modal_navigation_rail(open.get())
                .accessibility_label("Pinned destinations")
                .content(|rail| {
                    navigation_rail_item(rail).label("Inbox").selected(true);
                });
        });
    }

    #[test]
    fn modal_rail_slides_in_out_and_rebounds_when_back_is_not_dismissible() {
        crate::test_utils::run_isolated_test(
            "md3::navigation_rail::modal_tests::modal_rail_slides_in_out_and_rebounds_when_back_is_not_dismissible",
            || {
                let open_probe = tessera_ui::testing::TestProbe::default();
                let mut renderer = UiTest::new()
                    .viewport(600, 480)
                    .content(|| non_dismissible_fixture(open_probe.clone()));
                renderer.frame();
                let open = open_probe.get().expect("mounted open state");
                open.set(true);
                renderer.frames(4);
                let entering = node(&renderer, Role::Dialog, "Pinned destinations")
                    .1
                    .bounds()
                    .unwrap();
                assert!(
                    entering.x0 < 0.0 && entering.x0 > -220.0,
                    "expected entering slide translation, got {entering:?}"
                );
                renderer.settle();
                let open_bounds = node(&renderer, Role::Dialog, "Pinned destinations")
                    .1
                    .bounds()
                    .unwrap();
                assert_eq!(open_bounds.x0, 0.0);
                assert_eq!(open_bounds.width(), 220.0);

                renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Started(
                    BackSwipeEdge::Left,
                ));
                renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Progress {
                    progress: 0.7,
                    edge: BackSwipeEdge::Left,
                });
                renderer.frames(1);
                let preview_bounds = node(&renderer, Role::Dialog, "Pinned destinations")
                    .1
                    .bounds()
                    .unwrap();
                assert!(
                    preview_bounds.width() < 220.0,
                    "expected predictive-back shrink, got {preview_bounds:?}"
                );

                renderer.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Committed);
                renderer.frames(4);
                let springing_bounds = node(&renderer, Role::Dialog, "Pinned destinations")
                    .1
                    .bounds()
                    .unwrap();
                assert!(
                    springing_bounds.width() > preview_bounds.width()
                        && springing_bounds.width() < 220.0,
                    "expected intermediate rebound width, preview={preview_bounds:?}, springing={springing_bounds:?}"
                );
                renderer.settle();
                let rebound_bounds = node(&renderer, Role::Dialog, "Pinned destinations")
                    .1
                    .bounds()
                    .unwrap();
                assert_eq!(rebound_bounds.x0, 0.0);
                assert_eq!(rebound_bounds.width(), 220.0);

                open.set(false);
                renderer.frames(4);
                let exiting = node(&renderer, Role::Dialog, "Pinned destinations")
                    .1
                    .bounds()
                    .unwrap();
                assert!(
                    exiting.x0 < 0.0 && exiting.x0 > -220.0,
                    "expected exiting slide translation, got {exiting:?}"
                );
                renderer.settle();
                assert!(
                    !renderer
                        .accessibility_snapshot()
                        .unwrap()
                        .nodes
                        .iter()
                        .any(|(_, node)| node.label() == Some("Pinned destinations"))
                );
            },
        );
    }
}
