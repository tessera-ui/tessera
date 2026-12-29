//! Disclosure groups that show and hide content under a header.
//!
//! ## Usage
//!
//! Hide advanced settings, details, or hierarchical branches until people ask to see them.

use std::time::Duration;

use tessera_foundation::modifier::{
    ClickableArgs, InteractionState, ModifierExt as _, Padding, SemanticsArgs,
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, Callback, CallbackWith, Color,
    ComputedData, Constraint, Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode,
    FocusRequester, KeyboardInput, KeyboardInputModifierNode, LayoutPolicy, LayoutResult,
    MeasurementError, Modifier, Px, PxPosition, RenderSlot, RenderSlotWith, SemanticsModifierNode,
    State,
    accesskit::{Action, Role},
    launch,
    layout::{MeasureScope, Stack, layout},
    modifier::ModifierCapabilityExt as _,
    remember, tessera, use_context,
    winit::{
        event::ElementState,
        keyboard::{Key, NamedKey},
    },
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    animation::animate_to,
    boxed::boxed,
    column::column,
    modifier::ModifierExt as _,
    pipelines::perceptual_fill::{PerceptualFillCommand, PerceptualStroke},
    row::row,
    spacer::spacer,
};

use super::{
    motion::{DISCLOSURE, Eased, FOCUS_RING, focus_ring, focus_ring_color_for, mix, ring_shape},
    text::text,
    theme::{CupertinoIdiom, CupertinoTheme, TextStyle},
};

#[cfg(test)]
#[path = "disclosure_group_tests.rs"]
mod tests;

const HEADER_PRESS_FADE: Duration = Duration::from_millis(110);

const DESKTOP_INDENT: f64 = 19.0;
const TOUCH_INDENT: f64 = 16.0;

const COLLAPSED_CHEVRON: [[f32; 2]; 3] = [
    [5.374 / 13.0, 2.893 / 13.0],
    [8.721 / 13.0, 6.167 / 13.0],
    [5.361 / 13.0, 9.489 / 13.0],
];
const EXPANDED_CHEVRON: [[f32; 2]; 3] = [
    [2.743 / 13.0, 5.152 / 13.0],
    [6.039 / 13.0, 8.552 / 13.0],
    [9.350 / 13.0, 5.173 / 13.0],
];

fn chevron_points(turn: f32) -> [[f32; 2]; 3] {
    let rotate = |[x, y]: [f32; 2], angle: f32| {
        let (sin, cos) = angle.sin_cos();
        let (dx, dy) = (x - 0.5, y - 0.5);
        [0.5 + dx * cos - dy * sin, 0.5 + dx * sin + dy * cos]
    };
    let quarter = std::f32::consts::FRAC_PI_2;
    std::array::from_fn(|index| {
        let turned = rotate(COLLAPSED_CHEVRON[index], quarter * turn);
        let end = rotate(COLLAPSED_CHEVRON[index], quarter);
        [
            turned[0] + (EXPANDED_CHEVRON[index][0] - end[0]) * turn,
            turned[1] + (EXPANDED_CHEVRON[index][1] - end[1]) * turn,
        ]
    })
}

#[derive(Clone, PartialEq)]
struct HeaderChevron {
    turn: f32,
    color: Color,
}

impl DrawModifierNode for HeaderChevron {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let points = chevron_points(self.turn);
        context
            .render_input
            .metadata_mut()
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: Color::TRANSPARENT,
                radii: [Dp::ZERO; 2],
                insets: [Dp::ZERO; 4],
                clip_radius: None,
                edge_smoothness: 1.0,
                line: None,
                stroke: Some(PerceptualStroke {
                    raster_mask: true,
                    color: self.color,
                    width: Dp(1.5),
                    points,
                }),
                gradient: None,
            });
        content.draw(context.render_input);
    }
}

#[derive(Clone, Copy, PartialEq)]
struct HeaderValue {
    expanded: bool,
    request: CallbackWith<bool>,
}

impl HeaderValue {
    fn set_expanded(self, next: bool) {
        if self.expanded != next {
            self.request.call(next);
        }
    }
}

struct DisclosureHeaderSemantics(State<HeaderValue>);

impl SemanticsModifierNode for DisclosureHeaderSemantics {
    fn apply(
        &self,
        node: &mut AccessibilityNode,
        handler: &mut Option<AccessibilityActionHandler>,
    ) {
        let current = self.0.get();
        node.hide_descendants = true;
        node.expanded = Some(current.expanded);
        node.actions.push(if current.expanded {
            Action::Collapse
        } else {
            Action::Expand
        });
        let previous = handler.take();
        let state = self.0;
        *handler = Some(Box::new(move |action| match action {
            Action::Expand => state.get().set_expanded(true),
            Action::Collapse => state.get().set_expanded(false),
            _ => {
                if let Some(previous) = &previous {
                    previous(action);
                }
            }
        }));
    }
}

struct DisclosureHeaderKeyboard(State<HeaderValue>);

impl KeyboardInputModifierNode for DisclosureHeaderKeyboard {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        let modified = input.key_modifiers.control_key()
            || input.key_modifiers.alt_key()
            || input.key_modifiers.super_key();
        if modified {
            return;
        }
        input.keyboard_events.retain(|event| {
            let target = match &event.logical_key {
                Key::Named(NamedKey::ArrowRight) => Some(true),
                Key::Named(NamedKey::ArrowLeft) => Some(false),
                _ => None,
            };
            let Some(next) = target else {
                return true;
            };
            if event.state == ElementState::Pressed {
                self.0.get().set_expanded(next);
            }
            false
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Reveal(f32);

impl LayoutPolicy for Reveal {
    fn measure_eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    fn placement_eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }

    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let constraint = Constraint::new(parent.width, AxisConstraint::new(Px::ZERO, None));
        let mut size = ComputedData::ZERO;
        let children = scope.children();
        for child in &children {
            let child_size = child.measure(scope, &constraint)?.size();
            size.width = size.width.max(child_size.width);
            size.height = size.height.max(child_size.height);
        }
        let height = Px((size.height.to_f32() * self.0).round() as i32);
        let mut result = LayoutResult::new(ComputedData {
            width: size.width,
            height,
        });
        for child in children {
            result.place_child(child, PxPosition::ZERO);
        }
        Ok(result)
    }
}

/// # disclosure_group
///
/// Shows or hides content under a full-width interactive header with an animated chevron.
///
/// ## Usage
///
/// Collapse advanced settings, details, or nested items until people need them. Pressing
/// Right Arrow expands a focused disclosure header, and Left Arrow collapses it.
///
/// ## Parameters
///
/// - `label` — accessible title of the disclosure header, also shown when `header` is omitted.
/// - `header` — optional custom header content placed beside the chevron.
/// - `content` — the content shown while expanded, indented under the header.
/// - `expanded`, `on_expanded_change` — controlled state and requested changes; without
///   `expanded` the group keeps its own state, starting collapsed.
/// - `modifier` — layout and additional semantics.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     disclosure_group::disclosure_group,
///     toggle::toggle,
/// };
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
///
/// disclosure_group("Advanced").content(|| {
///     toggle(false).label("Use hardware acceleration");
/// });
/// # }
/// # tessera_ui::testing::UiTest::new().content(component).frame();
/// ```
#[tessera]
pub fn disclosure_group(
    #[prop(into)] label: String,
    header: Option<RenderSlot>,
    content: Option<RenderSlot>,
    expanded: Option<bool>,
    on_expanded_change: Option<CallbackWith<bool>>,
    modifier: Option<Modifier>,
) {
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let touch = idiom.is_touch();
    let owned = remember(|| false);
    let is_expanded = expanded.unwrap_or_else(|| owned.get());
    let request = CallbackWith::new(move |next: bool| {
        if expanded.is_none() {
            owned.set(next);
        }
        if let Some(callback) = on_expanded_change {
            callback.call(next);
        }
    });
    let target = if is_expanded { 1.0 } else { 0.0 };
    let reveal = remember(|| Eased::with_curve(target, DISCLOSURE, [0.22, 1.0, 0.36, 1.0]));
    launch(is_expanded, animate_to(reveal, target));
    let fraction = reveal.with(Eased::value);
    let content = match content {
        Some(content) => content,
        None => RenderSlot::empty(),
    };
    let indent = Dp(if touch { TOUCH_INDENT } else { DESKTOP_INDENT });

    column()
        .modifier(modifier.unwrap_or_default().fill_max_width())
        .children(move || {
            group_header(label.clone(), is_expanded, request).header_optional(header);
            if fraction > 0.0 {
                group_content(fraction, indent, content);
            }
        });
}

#[tessera]
fn chevron_glyph(turn: f32, color: Color) {
    layout(Stack).modifier(
        Modifier::new()
            .size(Dp(13.0), Dp(13.0))
            .push_draw(HeaderChevron { turn, color }),
    );
}

#[tessera]
fn group_header(
    label: String,
    expanded: bool,
    request: CallbackWith<bool>,
    header: Option<RenderSlot>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let touch = idiom.is_touch();
    let next_value = HeaderValue { expanded, request };
    let value = remember(|| next_value);
    if value.get() != next_value {
        value.set(next_value);
    }
    let activate = Callback::new(move || {
        let current = value.get();
        current.set_expanded(!current.expanded);
    });
    let requester = remember(FocusRequester::new).get();
    let interaction = remember(InteractionState::new);
    let pressed = interaction.with(|state| state.is_pressed() && state.is_hovered());

    let target = if expanded { 1.0 } else { 0.0 };
    let turn_state = remember(|| Eased::with_curve(target, DISCLOSURE, [0.22, 1.0, 0.36, 1.0]));
    launch(expanded, animate_to(turn_state, target));
    let turn = turn_state.with(Eased::value);

    let focused = requester.is_focus_visible();
    let ring_state = remember(|| Eased::new(0.0, FOCUS_RING));
    launch(focused, focus_ring(ring_state, focused));
    let ring = if focused {
        ring_state.with(Eased::value)
    } else {
        0.0
    };
    let press_state = remember(|| Eased::new(if pressed { 1.0 } else { 0.0 }, HEADER_PRESS_FADE));
    launch(
        pressed,
        animate_to(press_state, if pressed { 1.0 } else { 0.0 }),
    );
    let press_t = press_state.with(Eased::value);

    let ink = theme.primary_label_color(idiom);
    let chevron_color = mix(theme.secondary_label_color(), ink, press_t);
    let label_style = if touch {
        TextStyle::body()
    } else {
        TextStyle::default()
    };
    let min_height = if touch { Dp(44.0) } else { Dp(24.0) };

    let mut row_modifier = Modifier::new()
        .fill_max_width()
        .default_min_size(Dp::ZERO, min_height);
    if press_t > 0.0 {
        let base = theme.quaternary_system_fill();
        row_modifier = row_modifier
            .background_with_shape(base.with_alpha(base.a * press_t), ring_shape(Dp(6.0)));
    }
    if ring > 0.0 {
        row_modifier = row_modifier.border_with_shape(
            Dp(2.0),
            focus_ring_color_for(theme.appearance, ring),
            ring_shape(Dp(6.0)),
        );
    }
    row_modifier = row_modifier
        .clickable(ClickableArgs {
            on_click: activate,
            role: Some(Role::Button),
            label: Some(label.clone()),
            focus_requester: Some(requester),
            interaction_state: Some(interaction),
            ..Default::default()
        })
        .push_keyboard_input(DisclosureHeaderKeyboard(value))
        .push_semantics(DisclosureHeaderSemantics(value))
        .padding_symmetric(Dp::ZERO, Dp(if touch { 6.0 } else { 2.0 }));

    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(row_modifier)
        .children(move || {
            if touch {
                header_content(label.clone(), label_style, ink).header_optional(header);
                spacer().modifier(Modifier::new().width(Dp(8.0)));
                chevron_glyph(turn, chevron_color);
            } else {
                chevron_glyph(turn, chevron_color);
                spacer().modifier(Modifier::new().width(Dp(4.0)));
                header_content(label.clone(), label_style, ink).header_optional(header);
            }
        });
}

#[tessera]
fn header_content(label: String, style: TextStyle, color: Color, header: Option<RenderSlot>) {
    boxed()
        .alignment(Alignment::CenterStart)
        .modifier(Modifier::new().weight(1.0))
        .children(move || match header {
            Some(header) => header.render(),
            None => {
                text(label.clone())
                    .style(style)
                    .color(color)
                    .single_line(true);
            }
        });
}

#[tessera]
fn group_content(fraction: f32, indent: Dp, content: RenderSlot) {
    let mut modifier = Modifier::new();
    if fraction < 1.0 {
        modifier = modifier.clip_to_bounds().alpha(fraction.clamp(0.0, 1.0));
    }
    layout(Reveal(fraction))
        .modifier(modifier.semantics(SemanticsArgs {
            role: Some(Role::Group),
            ..Default::default()
        }))
        .child(move || {
            column()
                .modifier(
                    Modifier::new()
                        .padding_symmetric(Dp::ZERO, Dp(2.0))
                        .padding(Padding {
                            left: indent,
                            ..Default::default()
                        }),
                )
                .children_shared(content);
        });
}

/// One node of an [`outline_group`] tree.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineItem {
    /// Title of the node.
    pub title: String,
    /// Child nodes; a node with children is shown as a disclosure group.
    pub children: Vec<OutlineItem>,
}

impl OutlineItem {
    /// Creates a leaf node.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            children: Vec::new(),
        }
    }

    /// Adds child nodes.
    pub fn with_children(mut self, children: Vec<OutlineItem>) -> Self {
        self.children = children;
        self
    }
}

/// # outline_group
///
/// Shows a tree of items as nested disclosure groups.
///
/// ## Usage
///
/// Browse folders, document outlines, and other hierarchies. Both branch nodes and leaf nodes
/// render through `row` when supplied.
///
/// ## Parameters
///
/// - `items` — the top-level nodes.
/// - `row` — optional content for each branch or leaf node; defaults to its title.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::disclosure_group::{OutlineItem, outline_group};
/// # use tessera_ui::tessera;
/// # #[tessera]
/// # fn component() {
///
/// outline_group(vec![
///     OutlineItem::new("Documents").with_children(vec![OutlineItem::new("Report.pdf")]),
///     OutlineItem::new("Downloads"),
/// ]);
/// # }
/// # tessera_ui::testing::UiTest::new().content(component).frame();
/// ```
#[tessera]
pub fn outline_group(items: Vec<OutlineItem>, row: Option<RenderSlotWith<OutlineItem>>) {
    column()
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            for item in items.iter().cloned() {
                let node = outline_node(item);
                if let Some(row) = row {
                    node.row_shared(row);
                }
            }
        });
}

#[tessera]
fn outline_node(item: OutlineItem, row: Option<RenderSlotWith<OutlineItem>>) {
    if item.children.is_empty() {
        let leaf = leaf(item);
        if let Some(row) = row {
            leaf.row_content_shared(row);
        }
    } else {
        let children = item.children.clone();
        let branch = item.clone();
        let group = disclosure_group(item.title.clone()).content(move || {
            let nested = outline_group(children.clone());
            if let Some(row) = row {
                nested.row_shared(row);
            }
        });
        if let Some(row) = row {
            group.header(move || {
                row.render(branch.clone());
            });
        }
    }
}

#[tessera]
fn leaf(item: OutlineItem, row_content: Option<RenderSlotWith<OutlineItem>>) {
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let touch = idiom.is_touch();
    let indent = Dp(if touch { TOUCH_INDENT } else { DESKTOP_INDENT });
    let min_height = if touch { Dp(40.0) } else { Dp(22.0) };
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .fill_max_width()
                .default_min_size(Dp::ZERO, min_height)
                .padding(Padding {
                    left: indent,
                    top: Dp(2.0),
                    bottom: Dp(2.0),
                    ..Default::default()
                }),
        )
        .children(move || match row_content {
            Some(row_content) => row_content.render(item.clone()),
            None => {
                text(item.title.clone()).single_line(true);
            }
        });
}
