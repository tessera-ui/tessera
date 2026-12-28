//! Groups of related controls shown together.
//!
//! ## Usage
//!
//! Show back and forward buttons, or a set of related actions, as one joined control.

use std::{
    any::{Any, TypeId},
    cell::RefCell,
    rc::Rc,
};

use tessera_foundation::modifier::{InteractionState, ModifierExt as _};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, Color, ComputedData, Constraint,
    Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode, LayoutPolicy, LayoutResult,
    MeasurementError, Modifier, ParentDataMap, ParentDataModifierNode, Px, PxPosition, RenderSlot,
    SemanticsModifierNode, State,
    accesskit::Role,
    layout::{MeasureScope, layout},
    modifier::ModifierCapabilityExt as _,
    provide_context, remember, tessera,
    time::Instant,
    use_context,
};

use crate::{
    pipelines::perceptual_fill::PerceptualFillCommand,
    shape_def::{RoundedCorner, Shape},
};

use super::{
    menu::{MenuStyle, menu},
    theme::{Appearance, ControlSize, CupertinoIdiom, CupertinoTheme},
};

#[cfg(test)]
#[path = "control_group_tests.rs"]
mod tests;

/// The appearance of a [`control_group`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlGroupStyle {
    /// The platform default, joined buttons on desktop and touch.
    #[default]
    Automatic,
    /// Joined buttons for navigation, such as back and forward.
    Navigation,
    /// The controls laid out side by side as joined buttons.
    Palette,
    /// A pull-down button that shows the controls as menu items.
    Menu,
    /// A compact pull-down button that shows the controls as menu items.
    CompactMenu,
}

/// Propagates group sizing and availability to buttons drawn inside a [`control_group`].
#[derive(Clone, Copy, PartialEq)]
pub(super) struct ControlGroupContext {
    pub control_size: Option<ControlSize>,
    pub enabled: Option<bool>,
    pub window_active: Option<bool>,
    pub height: f64,
}

/// Reports a child button's press state to its enclosing [`control_group`] so adjacent dividers
/// hide during paint without remeasuring.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct ControlGroupButtonData {
    pub enabled: bool,
    pub active: bool,
    pub interaction: State<InteractionState>,
    pub keyboard_pressed: State<bool>,
    pub pulse: State<Option<Instant>>,
}

impl ControlGroupButtonData {
    fn is_pressed(self) -> bool {
        self.enabled
            && self.active
            && (self.pulse.get().is_some()
                || self.keyboard_pressed.get()
                || self.interaction.with(InteractionState::is_pressed))
    }
}

impl ParentDataModifierNode for ControlGroupButtonData {
    fn apply_parent_data(&self, map: &mut ParentDataMap) {
        map.insert(TypeId::of::<Self>(), Box::new(*self));
    }

    fn equivalent(&self, other: &dyn ParentDataModifierNode) -> bool {
        (other as &dyn Any)
            .downcast_ref::<Self>()
            .is_some_and(|other| self == other)
    }
}

type DividerEntry = (
    f32,
    Option<ControlGroupButtonData>,
    Option<ControlGroupButtonData>,
);

#[derive(Clone, Default)]
struct GroupDividers(Rc<RefCell<Vec<DividerEntry>>>);

impl PartialEq for GroupDividers {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Clone, PartialEq)]
struct ControlGroupLayout {
    min_height: f64,
    dividers: GroupDividers,
}

impl LayoutPolicy for ControlGroupLayout {
    fn measure_eq(&self, other: &Self) -> bool {
        self.min_height == other.min_height
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.measure_eq(other)
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let max_width = parent.width.resolve_max();
        let child_height = AxisConstraint::new(Px::ZERO, parent.height.resolve_max());
        let mut x = Px::ZERO;
        let mut height = Px::from(Dp(self.min_height));
        let mut placed = Vec::with_capacity(children.len());
        let mut button_data = Vec::with_capacity(children.len());
        for child in &children {
            let remaining = max_width.map(|limit| (limit - x).max(Px::ZERO));
            let size = child
                .measure(
                    scope,
                    &Constraint::new(AxisConstraint::new(Px::ZERO, remaining), child_height),
                )?
                .size();
            height = height.max(size.height);
            placed.push((*child, x, size));
            button_data.push(child.parent_data::<ControlGroupButtonData>(scope));
            x += size.width;
        }
        let final_width = parent.width.clamp(x);
        if final_width > x && !children.is_empty() {
            placed.clear();
            button_data.clear();
            x = Px::ZERO;
            height = Px::from(Dp(self.min_height));
            let count = children.len() as i32;
            let base = final_width.0 / count;
            let rem = final_width.0 % count;
            for (index, child) in children.iter().enumerate() {
                let slot_w = Px(base + i32::from((index as i32) < rem));
                let size = child
                    .measure(
                        scope,
                        &Constraint::new(AxisConstraint::exact(slot_w), child_height),
                    )?
                    .size();
                height = height.max(size.height);
                placed.push((*child, x, size));
                button_data.push(child.parent_data::<ControlGroupButtonData>(scope));
                x += slot_w;
            }
        }
        let final_height = parent.height.clamp(height);
        let mut dividers = self.dividers.0.borrow_mut();
        dividers.clear();
        for index in 0..placed.len().saturating_sub(1) {
            let (_, child_x, child_size) = placed[index];
            let boundary = (child_x + child_size.width).to_f32();
            dividers.push((boundary, button_data[index], button_data[index + 1]));
        }
        drop(dividers);
        let mut result = LayoutResult::new(ComputedData {
            width: final_width,
            height: final_height,
        });
        for (child, child_x, size) in placed {
            let y = Px(((final_height - size.height).0 / 2).max(0));
            result.place_child(child, PxPosition::new(child_x, y));
        }
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct GroupBackground {
    fill: Color,
    radius: Dp,
    divider: Option<Color>,
    dividers: GroupDividers,
}

impl DrawModifierNode for GroupBackground {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: self.fill,
                radii: [self.radius; 2],
                insets: [Dp::ZERO; 4],
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: None,
                gradient: None,
            });
        content.draw(context.render_input);
        let Some(divider_color) = self.divider else {
            return;
        };
        let mut metadata = context.render_input.metadata_mut();
        let Some(size) = metadata.computed_data() else {
            return;
        };
        let width_px = size.width.to_f32();
        let height_dp = Dp::from_pixels_f32(size.height.to_f32()).0;
        let divider_height = height_dp.min(14.0);
        let vertical_inset = Dp(((height_dp - divider_height) * 0.5).max(0.0));
        let line_px = Dp(1.0).to_pixels_f32().round().max(1.0);
        let fragment = metadata.fragment_mut();
        for &(boundary_px, left, right) in self.dividers.0.borrow().iter() {
            let left_pressed = left.is_some_and(ControlGroupButtonData::is_pressed);
            let right_pressed = right.is_some_and(ControlGroupButtonData::is_pressed);
            if left_pressed || right_pressed {
                continue;
            }
            let left_px = (boundary_px - line_px * 0.5)
                .round()
                .clamp(0.0, (width_px - line_px).max(0.0));
            let right_px = (width_px - left_px - line_px).max(0.0);
            let left_inset = Dp::from_pixels_f32(left_px);
            let right_inset = Dp::from_pixels_f32(right_px);
            fragment.push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: true,
                path: None,
                color: divider_color,
                radii: [Dp::ZERO; 2],
                insets: [vertical_inset, right_inset, vertical_inset, left_inset],
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: None,
                gradient: None,
            });
        }
    }
}

fn group_metrics(size: ControlSize, touch: bool) -> (f64, f64, bool) {
    if touch {
        let height = match size {
            ControlSize::Mini | ControlSize::Small => 28.0,
            ControlSize::Regular => 32.0,
            ControlSize::Large => 50.0,
            ControlSize::ExtraLarge => 56.0,
        };
        (height, height * 0.5, true)
    } else {
        match size {
            ControlSize::Mini => (16.0, 4.0, false),
            ControlSize::Small => (20.0, 5.0, false),
            ControlSize::Regular => (24.0, 6.0, false),
            ControlSize::Large => (28.0, 14.0, true),
            ControlSize::ExtraLarge => (36.0, 18.0, true),
        }
    }
}

fn group_shape(radius: Dp, capsule: bool) -> Shape {
    let corner = if capsule {
        RoundedCorner::Capsule
    } else {
        RoundedCorner::manual(radius, 2.0)
    };
    Shape::RoundedRectangle {
        top_left: corner,
        top_right: corner,
        bottom_right: corner,
        bottom_left: corner,
    }
}

#[derive(Clone, PartialEq)]
struct ControlGroupSemantics {
    label: Option<String>,
    description: Option<String>,
    disabled: bool,
}

impl SemanticsModifierNode for ControlGroupSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        if node.role.is_none() {
            node.role = Some(Role::Group);
        }
        if let Some(label) = &self.label {
            node.label = Some(label.clone());
        }
        if let Some(description) = &self.description {
            node.description = Some(description.clone());
        }
        if self.disabled {
            node.disabled = true;
        }
    }
}

/// # control_group
///
/// Shows related buttons as one joined control, or as the items of a pull-down menu.
///
/// ## Usage
///
/// Group back and forward navigation, text formatting actions, or other related commands.
///
/// ## Parameters
///
/// - `content` — the group's buttons.
/// - `label` — title of the pull-down button in the menu styles, and the group's default
///   accessible name.
/// - `style` — joined buttons or a pull-down menu; defaults to [`ControlGroupStyle::Automatic`].
/// - `control_size` — height and corner shape propagated to buttons in the group.
/// - `enabled` — disables all buttons in the group when false.
/// - `window_active` — active-window appearance propagated to buttons in the group.
/// - `modifier` — layout and additional semantics.
/// - `accessibility_label`, `accessibility_description` — spoken name and context overrides.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{button::button, control_group::control_group};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn history_controls() {
///     control_group().label("Navigation").content(|| {
///         button("Back").on_click(|| {});
///         button("Forward").on_click(|| {});
///     });
/// }
/// ```
#[tessera]
pub fn control_group(
    content: Option<RenderSlot>,
    #[prop(into)] label: Option<String>,
    style: Option<ControlGroupStyle>,
    control_size: Option<ControlSize>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let content = match content {
        Some(slot) => slot,
        None => RenderSlot::new(|| {}),
    };
    if matches!(
        style.unwrap_or_default(),
        ControlGroupStyle::Menu | ControlGroupStyle::CompactMenu
    ) {
        menu(label.unwrap_or_default())
            .style(if style == Some(ControlGroupStyle::CompactMenu) {
                MenuStyle::BorderlessButton
            } else {
                MenuStyle::Automatic
            })
            .control_size_optional(control_size)
            .enabled_optional(enabled)
            .window_active_optional(window_active)
            .modifier_optional(modifier)
            .accessibility_label_optional(accessibility_label)
            .accessibility_description_optional(accessibility_description)
            .content_shared(content);
        return;
    }
    let theme = use_context::<CupertinoTheme>()
        .map(|theme| theme.get())
        .unwrap_or_default();
    let idiom = use_context::<CupertinoIdiom>()
        .map(|idiom| idiom.get())
        .unwrap_or_default();
    let dark = theme.appearance == Appearance::Dark;
    let touch = idiom.is_touch();
    let group_enabled = enabled.unwrap_or(true);
    let resolved_size = control_size.unwrap_or_default();
    let (height, radius_dp, capsule) = group_metrics(resolved_size, touch);
    let radius = Dp(radius_dp);
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    let fill = tint.with_alpha(match (dark, group_enabled) {
        (false, true) => 0.075,
        (false, false) => 0.04,
        (true, true) => 0.08,
        (true, false) => 0.035,
    });
    let divider = (!touch).then(|| tint.with_alpha(if group_enabled { 0.24 } else { 0.12 }));
    let dividers = remember(GroupDividers::default).with(Clone::clone);
    let shape = group_shape(radius, capsule);
    let spoken = accessibility_label.or(label);
    let modifier = modifier
        .unwrap_or_default()
        .push_draw(GroupBackground {
            fill,
            radius,
            divider,
            dividers: dividers.clone(),
        })
        .clip_shape(shape)
        .push_semantics(ControlGroupSemantics {
            label: spoken,
            description: accessibility_description,
            disabled: !group_enabled,
        });
    let group_context = ControlGroupContext {
        control_size,
        enabled,
        window_active,
        height,
    };
    provide_context(group_context, move || {
        layout(ControlGroupLayout {
            min_height: height,
            dividers,
        })
        .modifier(modifier.clone())
        .child(content);
    });
}
