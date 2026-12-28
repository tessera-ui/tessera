//! Pickers for choosing one option from a set.
//!
//! ## Usage
//!
//! Choose a mode, sort order, or form value from a short list of mutually exclusive options.

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    AxisConstraint, Callback, CallbackWith, Color, ComputedData, Constraint, Dp,
    DrawModifierContent, DrawModifierContext, DrawModifierNode, FocusRequester, FocusScopeNode,
    FocusTraversalPolicy, LayoutPolicy, LayoutResult, MeasurementError, Modifier, Px, PxPosition,
    accesskit::Role,
    focus,
    layout::{MeasureScope, Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    popup::{PopupPositionInput, PopupPositionPolicy, popup},
    remember, tessera, use_context,
};

use crate::{
    column::column,
    pipelines::{perceptual_fill::PerceptualFillCommand, shape::command::ShapeCommand},
    shape_def::{CONTINUOUS_G2_K_VALUE, ResolvedShape},
    spacer::spacer,
};

use super::{
    button::{ButtonIndicator, push_button},
    menu::menu_item,
    radio_button::{radio_button, radio_group, radio_row_spacing},
    segmented_control::{Segment, segmented_control},
    text::text,
    theme::{Appearance, ControlSize, CupertinoIdiom, CupertinoTheme, TextStyle},
};

#[cfg(test)]
#[path = "picker_tests.rs"]
mod tests;

const POP_UP_PANEL_INSET: f64 = 5.0;
const POP_UP_PANEL_RADIUS: f64 = 10.0;

/// Rounds its child's size up to whole points and centres the child, snapped to device pixels.
#[derive(Clone, Copy, PartialEq)]
struct WholePoints;

impl LayoutPolicy for WholePoints {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let point = Dp(1.0).to_pixels_f32();
        let round_up = |px: Px| Px(((px.to_f32() / point).ceil() * point).round() as i32);
        let children = scope.children();
        let mut size = ComputedData {
            width: Px::ZERO,
            height: Px::ZERO,
        };
        let mut measured = Vec::with_capacity(children.len());
        for child in &children {
            let child_size = child.measure(scope, &parent)?;
            size.width = size.width.max(round_up(child_size.width));
            size.height = size.height.max(round_up(child_size.height));
            measured.push(child_size);
        }
        size.width = parent.width.clamp(size.width);
        size.height = parent.height.clamp(size.height);
        let mut result = LayoutResult::new(size);
        for (child, child_size) in children.into_iter().zip(measured) {
            let offset = |outer: Px, inner: Px| Px(((outer - inner).0.max(0) + 1) / 2);
            result.place_child(
                child,
                PxPosition::new(
                    offset(size.width, child_size.width),
                    offset(size.height, child_size.height),
                ),
            );
        }
        Ok(result)
    }
}

/// Places a picker's leading label at the start edge and its control at the trailing edge when
/// given extra width, keeping natural `label + 8dp + control` width when unconstrained.
#[derive(Clone, Copy, PartialEq)]
struct PickerRowLayout {
    radio: bool,
}

impl LayoutPolicy for PickerRowLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self == other
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let [leading, control] = children.as_slice() else {
            return Ok(LayoutResult::new(ComputedData::min_from_constraint(
                &parent,
            )));
        };
        let gap = Px::from(Dp(8.0));
        let control_size = control
            .measure(
                scope,
                &Constraint::new(parent.width.without_min(), parent.height.without_min()),
            )?
            .size();
        let leading_max = parent
            .width
            .resolve_max()
            .map(|max| (max - control_size.width - gap).max(Px::ZERO));
        let leading_size = leading
            .measure(
                scope,
                &Constraint::new(
                    AxisConstraint::new(Px::ZERO, leading_max),
                    parent.height.without_min(),
                ),
            )?
            .size();
        let natural_width = leading_size.width + gap + control_size.width;
        let natural_height = leading_size.height.max(control_size.height);
        let width = parent.width.clamp(natural_width);
        let height = parent.height.clamp(natural_height);
        let mut result = LayoutResult::new(ComputedData { width, height });
        let leading_y = if self.radio {
            Px::ZERO
        } else {
            Px((height - leading_size.height).0 / 2)
        };
        let control_y = if self.radio {
            Px::ZERO
        } else {
            Px((height - control_size.height).0 / 2)
        };
        result.place_child(*leading, PxPosition::new(Px::ZERO, leading_y));
        result.place_child(
            *control,
            PxPosition::new((width - control_size.width).max(Px::ZERO), control_y),
        );
        Ok(result)
    }
}

/// Centers the selected menu item row vertically over `input.anchor`, clamped to `input.bounds`.
#[derive(Clone, Copy, PartialEq)]
struct PopUpPositionPolicy {
    selection: usize,
    count: usize,
}

impl PopupPositionPolicy for PopUpPositionPolicy {
    fn position(&self, input: &PopupPositionInput) -> PxPosition {
        let anchor = input.anchor.window_bounds();
        let bounds = input.bounds;
        let popup_w = input.popup_size.width.to_f32();
        let popup_h = input.popup_size.height.to_f32();
        let inset = Dp(POP_UP_PANEL_INSET).to_pixels_f32();
        let row_center = if self.count > 0 {
            let inner_h = (popup_h - inset * 2.0).max(0.0);
            let item_h = inner_h / self.count as f32;
            let idx = self.selection.min(self.count - 1) as f32;
            inset + item_h * (idx + 0.5)
        } else {
            popup_h * 0.5
        };
        let x = anchor.x;
        let y = anchor.y + anchor.height * 0.5 - row_center;
        let clamp = |value: f32, start: f32, available: f32, extent: f32| {
            let max = (start + available - extent).max(start);
            value.clamp(start, max).round()
        };
        PxPosition::from_f32_xy(
            clamp(x, bounds.x, bounds.width, popup_w),
            clamp(y, bounds.y, bounds.height, popup_h),
        )
    }
}

/// Lays pop-up menu items out in a column at least as wide as the widest option.
#[derive(Clone, Copy, PartialEq)]
struct PopUpMenuColumn;

impl LayoutPolicy for PopUpMenuColumn {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let children = scope.children();
        let mut width = Px::from(Dp(80.0));
        for child in &children {
            width = width.max(child.probe_intrinsic(scope, &Constraint::NONE)?.width);
        }
        let inset = Px::from(Dp(POP_UP_PANEL_INSET));
        let mut y = inset;
        let mut placed = Vec::with_capacity(children.len());
        for child in &children {
            let size = child
                .measure(
                    scope,
                    &Constraint::new(
                        AxisConstraint::exact(width),
                        AxisConstraint::new(Px::ZERO, None),
                    ),
                )?
                .size();
            placed.push((*child, y));
            y += size.height;
        }
        let mut result = LayoutResult::new(ComputedData {
            width,
            height: y + inset,
        });
        for (child, y) in placed {
            result.place_child(child, PxPosition::new(Px::ZERO, y));
        }
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct PopUpPanelBackground {
    color: Color,
    border: Color,
}

impl DrawModifierNode for PopUpPanelBackground {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        let fragment = metadata.fragment_mut();
        fragment.push_draw_command(ShapeCommand::Shadow {
            color: Color::BLACK.with_alpha(0.2),
            shape: ResolvedShape::Rounded {
                corner_radii: [Dp(POP_UP_PANEL_RADIUS).to_pixels_f32(); 4],
                corner_g2: [CONTINUOUS_G2_K_VALUE; 4],
            },
            smoothness: Dp(20.0).to_pixels_f32(),
        });
        fragment.push_draw_command(PerceptualFillCommand {
            outline_width: Dp::ZERO,
            snap_to_pixels: false,
            path: None,
            color: self.color,
            radii: [Dp(POP_UP_PANEL_RADIUS); 2],
            insets: [Dp::ZERO; 4],
            clip_radius: None,
            line: None,
            edge_smoothness: 1.0,
            stroke: None,
            gradient: None,
        });
        fragment.push_draw_command(PerceptualFillCommand {
            outline_width: Dp(0.5),
            snap_to_pixels: false,
            path: None,
            color: self.border,
            radii: [Dp(POP_UP_PANEL_RADIUS); 2],
            insets: [Dp::ZERO; 4],
            clip_radius: None,
            line: None,
            edge_smoothness: 1.0,
            stroke: None,
            gradient: None,
        });
        content.draw(context.render_input);
    }
}

/// The appearance of a [`picker`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PickerStyle {
    /// The platform default, a pop-up button.
    #[default]
    Automatic,
    /// A button showing the selection that opens a menu of the options.
    Menu,
    /// A pop-up button: the menu opens with the selected option over the button.
    PopUpButton,
    /// A row of joined segments with the selected one highlighted.
    Segmented,
    /// A column of radio buttons.
    RadioGroup,
    /// The options shown in place as a radio group.
    Inline,
    /// A compact row of segments.
    Palette,
    /// A row of tabs with `TabList` and `Tab` selection semantics.
    Tabs,
}

/// Chooses one option from a set as a pop-up button, segmented control, tab bar, or radio group.
///
/// Pop-up button styles render their menu directly via [`popup`] without requiring an enclosing
/// presentation host. When given bounded width wider than its natural width (such as inside a
/// form row or `.fill_max_width()`), a labeled picker aligns its label on the leading edge and its
/// control on the trailing edge.
///
/// # Examples
///
/// ```
/// use tessera_components::experiment::cupertino::picker::{PickerStyle, picker};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn shipping_picker() {
///     let delivery = remember(|| 0);
///     picker(delivery.get(), vec!["Standard".into(), "Express".into()])
///         .label("Delivery")
///         .style(PickerStyle::RadioGroup)
///         .on_select(move |index| delivery.set(index));
/// }
/// ```
#[tessera]
pub fn picker(
    selection: usize,
    options: Vec<String>,
    on_select: Option<CallbackWith<usize>>,
    #[prop(into)] label: Option<String>,
    style: Option<PickerStyle>,
    control_size: Option<ControlSize>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let label = label.filter(|label| !label.is_empty());
    let spoken = match accessibility_label {
        Some(spoken) => Some(spoken),
        None => label.clone(),
    };
    let style = style.unwrap_or_default();
    let radio = matches!(style, PickerStyle::RadioGroup | PickerStyle::Inline);
    let pop_up = matches!(
        style,
        PickerStyle::Automatic | PickerStyle::Menu | PickerStyle::PopUpButton
    );
    let tabs = style == PickerStyle::Tabs;
    layout(WholePoints)
        .modifier(modifier.unwrap_or_default())
        .child(move || {
            if let Some(label) = label.clone() {
                layout(PickerRowLayout { radio }).child(move || {
                    picker_label(label.clone(), enabled.unwrap_or(true))
                        .control_size_optional(control_size);
                    picker_control(selection, options.clone(), radio, pop_up, tabs)
                        .on_select_optional(on_select)
                        .control_size_optional(control_size)
                        .enabled_optional(enabled)
                        .window_active_optional(window_active)
                        .spoken_optional(spoken.clone())
                        .accessibility_description_optional(accessibility_description.clone());
                });
            } else {
                picker_control(selection, options.clone(), radio, pop_up, tabs)
                    .on_select_optional(on_select)
                    .control_size_optional(control_size)
                    .enabled_optional(enabled)
                    .window_active_optional(window_active)
                    .spoken_optional(spoken.clone())
                    .accessibility_description_optional(accessibility_description.clone());
            }
        });
}

#[tessera]
fn picker_control(
    selection: usize,
    options: Vec<String>,
    radio: bool,
    pop_up: bool,
    tabs: bool,
    on_select: Option<CallbackWith<usize>>,
    control_size: Option<ControlSize>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    spoken: Option<String>,
    accessibility_description: Option<String>,
) {
    if pop_up {
        let button = pop_up_button(selection, options)
            .control_size_optional(control_size)
            .enabled_optional(enabled)
            .window_active_optional(window_active)
            .accessibility_label_optional(spoken)
            .accessibility_description_optional(accessibility_description);
        if let Some(on_select) = on_select {
            button.on_select_shared(on_select);
        }
    } else if radio {
        let spacing = radio_row_spacing(control_size.unwrap_or_default());
        radio_group()
            .accessibility_label_optional(spoken)
            .accessibility_description_optional(accessibility_description)
            .child(move |group| {
                let options = options.clone();
                column().children(move || {
                    for (index, option) in options.iter().enumerate() {
                        if index > 0 {
                            spacer().modifier(Modifier::new().height(spacing));
                        }
                        let button = radio_button(selection == index)
                            .group(group)
                            .label(option.clone())
                            .control_size_optional(control_size)
                            .enabled_optional(enabled)
                            .window_active_optional(window_active);
                        if let Some(on_select) = on_select {
                            button.on_select(move || on_select.call(index));
                        }
                    }
                });
            });
    } else {
        let mut segments = Vec::with_capacity(options.len());
        for option in options {
            segments.push(Segment::new(option));
        }
        let control = segmented_control(segments)
            .selected(selection)
            .tab_semantics(tabs)
            .control_size_optional(control_size)
            .enabled_optional(enabled)
            .window_active_optional(window_active)
            .accessibility_label_optional(spoken)
            .accessibility_description_optional(accessibility_description);
        if let Some(on_select) = on_select {
            control.on_select_shared(on_select);
        }
    }
}

#[tessera]
fn picker_label(content: String, control_size: Option<ControlSize>, enabled: bool) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(inherited) => inherited.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(inherited) => inherited.get(),
        None => CupertinoIdiom::default(),
    };
    let style = match control_size.unwrap_or_default() {
        ControlSize::Mini => TextStyle {
            font_size: Dp(10.0),
            line_height: Dp(13.0),
            ..Default::default()
        },
        ControlSize::Small => TextStyle {
            font_size: Dp(11.0),
            line_height: Dp(14.0),
            ..Default::default()
        },
        ControlSize::Regular if idiom.is_touch() => TextStyle::body(),
        ControlSize::Regular => TextStyle {
            line_height: Dp(16.0),
            ..Default::default()
        },
        ControlSize::Large | ControlSize::ExtraLarge => {
            if idiom.is_touch() {
                TextStyle::body()
            } else {
                TextStyle {
                    font_size: Dp(15.0),
                    line_height: Dp(20.0),
                    ..Default::default()
                }
            }
        }
    };
    let color = if enabled {
        theme.primary_label_color(idiom)
    } else {
        theme.tertiary_label_color()
    };
    layout(WholePoints).child(move || {
        text(content.clone())
            .style(style)
            .color(color)
            .single_line(true)
            .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                hidden: true,
                ..Default::default()
            }));
    });
}

#[tessera]
fn pop_up_button(
    selection: usize,
    options: Vec<String>,
    on_select: Option<CallbackWith<usize>>,
    control_size: Option<ControlSize>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    accessibility_label: Option<String>,
    accessibility_description: Option<String>,
) {
    let enabled = enabled.unwrap_or(true);
    let open = remember(|| false);
    let requester = remember(FocusRequester::new).get();
    let scope = remember(FocusScopeNode::new).get();
    let dismiss = Callback::new(move || {
        if open.get() {
            focus::defer_keyboard_until_layout();
            open.set(false);
            requester.request_focus();
        }
    });
    if !enabled && open.get() {
        open.set(false);
    }
    let is_open = open.get() && enabled;
    let current_title = options.get(selection).cloned().unwrap_or_default();
    layout(Stack).child(move || {
        push_button(current_title.clone())
            .indicator(ButtonIndicator::PopUp)
            .expanded(is_open)
            .control_size_optional(control_size)
            .enabled(enabled)
            .window_active_optional(window_active)
            .focus_requester(requester)
            .on_click(move || {
                focus::defer_keyboard_until_layout();
                open.set(!open.get());
            })
            .accessibility_label_optional(accessibility_label.clone())
            .accessibility_description_optional(accessibility_description.clone());
        if is_open {
            pop_up_overlay(selection, options.clone(), is_open, dismiss, scope)
                .on_select_optional(on_select);
        }
    });
}

#[tessera]
fn pop_up_overlay(
    selection: usize,
    options: Vec<String>,
    open: bool,
    dismiss: Callback,
    scope: FocusScopeNode,
    on_select: Option<CallbackWith<usize>>,
) {
    popup(PopUpPositionPolicy {
        selection,
        count: options.len(),
    })
    .modal(open)
    .on_dismiss_request(dismiss)
    .child(move || {
        pop_up_menu_panel(selection, options.clone(), dismiss, scope).on_select_optional(on_select);
    });
}

#[tessera]
fn pop_up_menu_panel(
    selection: usize,
    options: Vec<String>,
    dismiss: Callback,
    scope: FocusScopeNode,
    on_select: Option<CallbackWith<usize>>,
) {
    let dark = match use_context::<CupertinoTheme>() {
        Some(inherited) => inherited.get().appearance == Appearance::Dark,
        None => false,
    };
    let entered = remember(|| false);
    if !entered.get() {
        entered.set(true);
        focus::defer_keyboard_until_layout();
        scope.request_focus();
    }
    let background = if dark {
        Color::from_rgb(0.03, 0.03, 0.03).with_alpha(0.96)
    } else {
        Color::from_rgb(0.92, 0.92, 0.92).with_alpha(0.96)
    };
    let modifier = Modifier::new()
        .focus_scope(Some(scope))
        .focus_group(None)
        .focus_traversal_policy(FocusTraversalPolicy::linear().wrap(true))
        .push_draw(PopUpPanelBackground {
            color: background,
            border: if dark { Color::WHITE } else { Color::BLACK }.with_alpha(0.12),
        })
        .semantics(SemanticsArgs {
            role: Some(Role::Menu),
            ..Default::default()
        });
    layout(PopUpMenuColumn).modifier(modifier).child(move || {
        for (index, option) in options.iter().enumerate() {
            menu_item(option.clone())
                .checked(index == selection)
                .on_click(move || {
                    dismiss.call();
                    if let Some(on_select) = on_select {
                        on_select.call(index);
                    }
                });
        }
    });
}
