//! Menus of commands presented from a button or secondary click.
//!
//! ## Usage
//!
//! Offer commands, options, and nested actions without taking space in the window.

use std::time::Duration;

use tessera_foundation::modifier::{
    ClickableArgs, InteractionState, ModifierExt as _, SemanticsArgs,
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, Callback, Color, ComputedData,
    Constraint, CursorEventContent, Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode,
    FloatRect, FocusRequester, FocusScopeNode, FocusTraversalPolicy, KeyboardInput,
    KeyboardInputModifierNode, LayoutPolicy, LayoutResult, MeasurementError, Modifier,
    PointerEventPass, PointerInput, PointerInputModifierNode, PressKeyEventType, Px, PxPosition,
    RenderSlot, SemanticsModifierNode, State,
    accesskit::{Action, HasPopup, Role, Toggled},
    focus, launch,
    layout::{MeasureScope, Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    popup::{PopupPositionInput, PopupPositionPolicy, popup},
    provide_context, remember, tessera, use_context, visual_layer,
    winit::{
        event::ElementState,
        keyboard::{Key, NamedKey},
    },
};

use crate::{
    alignment::CrossAxisAlignment,
    animation::{Animatable, SpringMotion, animate_to},
    pipelines::{
        perceptual_fill::{PerceptualFillCommand, PerceptualStroke},
        shape::command::ShapeCommand,
    },
    row::row,
    shape_def::{CONTINUOUS_G2_K_VALUE, ResolvedShape},
    spacer::spacer,
};

use super::{
    button::{ButtonIndicator, ButtonRole, ButtonStyle, push_button},
    motion::{Eased, GLASS_POPUP_OPEN_SPRING},
    presentation::{PopupPlacement, SurfacePositionPolicy},
    text::text,
    theme::{
        AccentColor, Appearance, ContentColor, ControlSize, CupertinoIdiom, CupertinoTheme,
        TextStyle,
    },
};

#[cfg(test)]
#[path = "menu_tests.rs"]
mod tests;

/// Height of one menu item.
pub(super) const ITEM_HEIGHT: f32 = 22.0;
/// Space above the first and below the last item.
pub(super) const PANEL_INSET: f32 = 5.0;
/// Duration of a menu fading in or out.
const POPUP_FADE: Duration = Duration::from_millis(180);

/// The appearance of a [`menu`]'s button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MenuStyle {
    /// The platform default, a bordered pull-down button.
    #[default]
    Automatic,
    /// A push button that opens the menu without a chevron indicator.
    Button,
    /// A bordered button with a pull-down indicator.
    BorderedButton,
    /// A title with a pull-down indicator and minimal bezel.
    BorderlessButton,
}

/// The menu presenting the current items, for dismissal after activation.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct MenuContext {
    pub dismiss: Callback,
    pub steals_focus: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct MenuClosing(bool);

fn clamp_axis(value: f32, start: f32, available: f32, extent: f32) -> f32 {
    let max = (start + available - extent).max(start);
    value.clamp(start, max).round()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum MenuAnchor {
    BelowTrigger(Dp),
    ContextOffset(PxPosition),
    Submenu,
    Legacy(SurfacePositionPolicy),
}

impl PopupPositionPolicy for MenuAnchor {
    fn position(&self, input: &PopupPositionInput) -> PxPosition {
        let bounds = input.bounds;
        let popup_w = input.popup_size.width.to_f32();
        let popup_h = input.popup_size.height.to_f32();
        match *self {
            Self::BelowTrigger(gap_dp) => {
                let anchor = input.anchor.window_bounds();
                let gap = gap_dp.to_pixels_f32();
                let below = anchor.y + anchor.height + gap;
                let above = anchor.y - gap - popup_h;
                let y = if below + popup_h > bounds.y + bounds.height && above >= bounds.y {
                    above
                } else {
                    below
                };
                PxPosition::from_f32_xy(
                    clamp_axis(anchor.x, bounds.x, bounds.width, popup_w),
                    clamp_axis(y, bounds.y, bounds.height, popup_h),
                )
            }
            Self::ContextOffset(offset) => {
                let point = input.anchor.local_to_window.map_point(offset);
                PxPosition::from_f32_xy(
                    clamp_axis(point.x, bounds.x, bounds.width, popup_w),
                    clamp_axis(point.y, bounds.y, bounds.height, popup_h),
                )
            }
            Self::Submenu => {
                let anchor = input.anchor.window_bounds();
                let overlap = Dp(4.0).to_pixels_f32();
                let right = anchor.x + anchor.width - overlap;
                let left = anchor.x - popup_w + overlap;
                let x = if right + popup_w > bounds.x + bounds.width && left >= bounds.x {
                    left
                } else {
                    right
                };
                let y = anchor.y - Dp(f64::from(PANEL_INSET)).to_pixels_f32();
                PxPosition::from_f32_xy(
                    clamp_axis(x, bounds.x, bounds.width, popup_w),
                    clamp_axis(y, bounds.y, bounds.height, popup_h),
                )
            }
            Self::Legacy(policy) => policy.position(input),
        }
    }
}

/// # menu
///
/// Shows a button that pulls down a menu of commands, or a nested submenu row when placed inside
/// another menu.
///
/// ## Usage
///
/// Group related commands, such as sharing or sorting options, behind one button or submenu item.
///
/// ## Parameters
///
/// - `label` — button or submenu title and default accessible name.
/// - `content` — the menu's items, sections, nested submenus, and dividers.
/// - `icon` — optional leading icon slot.
/// - `style` — bordered or borderless pull-down button; defaults to [`MenuStyle::Automatic`].
/// - `control_size` — button size; defaults to regular.
/// - `enabled` — input and focus availability; defaults to true.
/// - `window_active` — whether the containing window is active; defaults to true.
/// - `modifier` — layout and additional semantics.
/// - `accessibility_label`, `accessibility_description` — spoken content overrides.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::menu::{menu, menu_divider, menu_item};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn sort_menu() {
///     menu("Sort").content(|| {
///         menu_item("By Name").checked(true).on_click(|| {});
///         menu_item("By Date").checked(false).on_click(|| {});
///         menu_divider();
///         menu_item("Reverse Order").on_click(|| {});
///     });
/// }
/// ```
#[tessera]
pub fn menu(
    #[prop(into)] label: String,
    content: Option<RenderSlot>,
    icon: Option<RenderSlot>,
    style: Option<MenuStyle>,
    control_size: Option<ControlSize>,
    enabled: Option<bool>,
    window_active: Option<bool>,
    modifier: Option<Modifier>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let enabled = enabled.unwrap_or(true);
    let content = match content {
        Some(slot) => slot,
        None => RenderSlot::new(|| {}),
    };
    if let Some(parent) = use_context::<MenuContext>().map(|ctx| ctx.get()) {
        submenu_item(label, content, parent.dismiss)
            .icon_optional(icon)
            .enabled(enabled)
            .modifier_optional(modifier)
            .accessibility_label_optional(accessibility_label)
            .accessibility_description_optional(accessibility_description);
        return;
    }
    let resolved_style = style.unwrap_or_default();
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let button_style = match resolved_style {
        MenuStyle::BorderlessButton => ButtonStyle::Borderless,
        _ => ButtonStyle::Bordered,
    };
    let indicator = (resolved_style != MenuStyle::Button
        && !(idiom.is_touch() && resolved_style == MenuStyle::Automatic))
        .then_some(ButtonIndicator::PullDown);
    let open = remember(|| false);
    let requester = remember(FocusRequester::new).get();
    let scope = remember(FocusScopeNode::new).get();
    let dismiss = Callback::new(move || {
        if open.get() {
            focus::defer_keyboard_until_layout();
            open.set(false);
        }
    });
    if !enabled && open.get() {
        open.set(false);
    }
    let is_open = open.get() && enabled;
    let is_touch = idiom.is_touch();
    let trigger_gap = Dp(if is_touch { 8.0 } else { 4.0 });
    let min_width = Dp(if is_touch { 250.0 } else { 120.0 });
    layout(Stack)
        .modifier(modifier.unwrap_or_default())
        .child(move || {
            push_button(label.clone())
                .style(button_style)
                .icon_optional(icon)
                .indicator_optional(indicator)
                .expanded(is_open)
                .control_size_optional(control_size)
                .enabled(enabled)
                .window_active_optional(window_active)
                .focus_requester(requester)
                .on_click(move || {
                    if open.get() {
                        open.set(false);
                    } else {
                        requester.request_focus();
                        open.set(true);
                    }
                })
                .accessibility_label_optional(accessibility_label.clone())
                .accessibility_description_optional(accessibility_description.clone());
            present_menu(
                is_open,
                MenuAnchor::BelowTrigger(trigger_gap),
                true,
                content,
                dismiss,
                dismiss,
                scope,
                min_width,
            );
        });
}

/// Shows `content` in a menu panel while `open`, anchored to `anchor` in window coordinates.
#[allow(dead_code)]
#[tessera]
pub(super) fn present(
    open: bool,
    anchor: FloatRect,
    placement: PopupPlacement,
    content: RenderSlot,
    dismiss: Callback,
    scope: FocusScopeNode,
    min_width: f32,
) {
    present_menu(
        open,
        MenuAnchor::Legacy(SurfacePositionPolicy { anchor, placement }),
        true,
        content,
        dismiss,
        dismiss,
        scope,
        Dp::from_pixels_f32(min_width),
    );
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn present_menu(
    open: bool,
    anchor: MenuAnchor,
    modal: bool,
    content: RenderSlot,
    on_dismiss: Callback,
    item_dismiss: Callback,
    arrow_left_dismiss: Option<Callback>,
    scope: FocusScopeNode,
    min_width: Dp,
) {
    let mounted = remember(|| open);
    if open && !mounted.get() {
        mounted.set(true);
    }
    if open || mounted.get() {
        let builder = presented_menu(
            open,
            mounted,
            anchor,
            modal,
            content,
            on_dismiss,
            item_dismiss,
            scope,
            min_width,
        );
        if let Some(cb) = arrow_left_dismiss {
            builder.arrow_left_dismiss_shared(cb);
        }
    }
}

#[allow(clippy::too_many_arguments)]
#[tessera]
fn presented_menu(
    open: bool,
    mounted: State<bool>,
    anchor: MenuAnchor,
    modal: bool,
    content: RenderSlot,
    on_dismiss: Callback,
    item_dismiss: Callback,
    arrow_left_dismiss: Option<Callback>,
    scope: FocusScopeNode,
    min_width: Dp,
) {
    let closing = !open;
    let open_motion = remember(|| {
        SpringMotion::new(Animatable::spring(
            0.0,
            GLASS_POPUP_OPEN_SPRING.0,
            GLASS_POPUP_OPEN_SPRING.1,
        ))
    });
    let close_motion = remember(|| Eased::new(1.0, POPUP_FADE));
    launch(closing, async move {
        if closing {
            let current = open_motion.with(SpringMotion::value).clamp(0.0, 1.0);
            close_motion.set(Eased::new(current, POPUP_FADE));
            animate_to(close_motion, 0.0).await;
            if mounted.is_alive() {
                mounted.set(false);
            }
        } else {
            close_motion.set(Eased::new(1.0, POPUP_FADE));
            animate_to(open_motion, 1.0).await;
        }
    });
    let entered = remember(|| false);
    if !open {
        if entered.get() {
            entered.set(false);
        }
    } else if !entered.get() {
        entered.set(true);
        focus::defer_keyboard_until_layout();
        if !modal {
            scope.request_focus();
        }
    }
    let visibility = if closing {
        close_motion.with(Eased::value).clamp(0.0, 1.0)
    } else {
        open_motion.with(SpringMotion::value)
    };
    let alpha = visibility.clamp(0.0, 1.0);
    let scale = (0.82 + 0.18 * visibility).max(0.5);
    let mut modifier = Modifier::new().alpha(alpha);
    if closing {
        modifier = modifier.clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        });
    }
    popup(anchor)
        .modal(open && modal)
        .interactive(open)
        .dismiss_on_outside_press(open)
        .dismiss_on_escape(open)
        .dismiss_on_back(open)
        .on_dismiss_request(on_dismiss)
        .modifier(modifier)
        .child(move || {
            visual_layer()
                .scale(scale)
                .pivot([0.0, 0.0])
                .child(move || {
                    provide_context(MenuClosing(closing), move || {
                        let builder =
                            menu_panel(content, on_dismiss, item_dismiss, scope, min_width);
                        if let Some(cb) = arrow_left_dismiss {
                            builder.arrow_left_dismiss_shared(cb);
                        }
                    });
                });
        });
}

struct MenuKeys {
    dismiss: Callback,
    arrow_left_dismiss: Option<Callback>,
}

impl KeyboardInputModifierNode for MenuKeys {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        let mut dismiss = None;
        input.keyboard_events.retain(|event| {
            if event.logical_key == Key::Named(NamedKey::Escape) {
                if event.state == ElementState::Pressed {
                    dismiss = Some(self.dismiss);
                }
                return false;
            }
            if event.logical_key == Key::Named(NamedKey::ArrowLeft)
                && let Some(close_sub) = self.arrow_left_dismiss
            {
                if event.state == ElementState::Pressed {
                    dismiss = Some(close_sub);
                }
                return false;
            }
            true
        });
        if let Some(callback) = dismiss {
            callback.call();
        }
    }
}

/// Lays items out in a column as wide as the widest item, and at least `min_width`.
#[derive(Clone, Copy, PartialEq)]
struct MenuColumn {
    min_width: Dp,
    inset: Dp,
}

impl LayoutPolicy for MenuColumn {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let children = scope.children();
        let mut width = Px::from(self.min_width);
        for child in &children {
            width = width.max(child.probe_intrinsic(scope, &Constraint::NONE)?.width);
        }
        let inset = Px::from(self.inset);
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
struct PanelBackground {
    radius: Dp,
    dark: bool,
    treatment: super::glass::GlassTreatment,
}

impl DrawModifierNode for PanelBackground {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        let size = metadata.computed_data();
        let fragment = metadata.fragment_mut();
        fragment.push_draw_command(ShapeCommand::Shadow {
            color: Color::BLACK.with_alpha(0.2),
            shape: ResolvedShape::Rounded {
                corner_radii: [self.radius.to_pixels_f32(); 4],
                corner_g2: [CONTINUOUS_G2_K_VALUE; 4],
            },
            smoothness: Dp(20.0).to_pixels_f32(),
        });
        if let Some(size) = size {
            let scale = Dp(1.0).to_pixels_f32();
            let (width, height) = (size.width.to_f32() / scale, size.height.to_f32() / scale);
            fragment.push_draw_command(super::glass::regular_surface_command(
                width,
                height,
                self.radius.0 as f32,
                scale,
                self.dark,
                self.treatment,
            ));
        }
        content.draw(context.render_input);
    }
}

fn fill(color: Color, radius: Dp, insets: [Dp; 4]) -> PerceptualFillCommand {
    PerceptualFillCommand {
        outline_width: Dp::ZERO,
        snap_to_pixels: false,
        path: None,
        color,
        radii: [radius; 2],
        insets,
        clip_radius: None,
        line: None,
        edge_smoothness: 1.0,
        stroke: None,
        gradient: None,
    }
}

#[tessera]
fn menu_panel(
    content: RenderSlot,
    on_dismiss: Callback,
    item_dismiss: Callback,
    arrow_left_dismiss: Option<Callback>,
    scope: FocusScopeNode,
    min_width: Dp,
) {
    let dark = use_context::<CupertinoTheme>()
        .map(|theme| theme.get().appearance == Appearance::Dark)
        .unwrap_or(false);
    let treatment = super::glass::resolve_glass_treatment(
        use_context::<super::theme::LiquidGlassPreference>().map(|pref| pref.get()),
    );
    let idiom = use_context::<CupertinoIdiom>()
        .map(|idiom| idiom.get())
        .unwrap_or_default();
    let is_touch = idiom.is_touch();
    let radius = Dp(if is_touch { 26.0 } else { 13.0 });
    let inset = Dp(if is_touch {
        11.0
    } else {
        f64::from(PANEL_INSET)
    });
    let modifier = Modifier::new()
        .focus_scope(Some(scope))
        .focus_group(None)
        .focus_traversal_policy(FocusTraversalPolicy::linear().wrap(true))
        .push_keyboard_input(MenuKeys {
            dismiss: on_dismiss,
            arrow_left_dismiss,
        })
        .push_draw(PanelBackground {
            radius,
            dark,
            treatment,
        })
        .semantics(SemanticsArgs {
            role: Some(Role::Menu),
            ..Default::default()
        });
    provide_context(
        MenuContext {
            dismiss: item_dismiss,
            steals_focus: true,
        },
        move || {
            layout(MenuColumn { min_width, inset })
                .modifier(modifier.clone())
                .child(content);
        },
    );
}

/// Presents a non-focus-stealing floating text context menu anchored at
/// `anchor_offset` relative to the enclosing text field.
#[tessera]
pub(super) fn present_text_context_menu(
    open: bool,
    anchor_offset: PxPosition,
    content: RenderSlot,
    on_dismiss: Callback,
    min_width: Dp,
) {
    let mounted = remember(|| open);
    if open && !mounted.get() {
        mounted.set(true);
    }
    if !(open || mounted.get()) {
        return;
    }
    let closing = !open;
    let open_motion = remember(|| {
        SpringMotion::new(Animatable::spring(
            0.0,
            GLASS_POPUP_OPEN_SPRING.0,
            GLASS_POPUP_OPEN_SPRING.1,
        ))
    });
    let close_motion = remember(|| Eased::new(1.0, POPUP_FADE));
    launch(closing, async move {
        if closing {
            let current = open_motion.with(SpringMotion::value).clamp(0.0, 1.0);
            close_motion.set(Eased::new(current, POPUP_FADE));
            animate_to(close_motion, 0.0).await;
            if mounted.is_alive() {
                mounted.set(false);
            }
        } else {
            close_motion.set(Eased::new(1.0, POPUP_FADE));
            animate_to(open_motion, 1.0).await;
        }
    });
    let visibility = if closing {
        close_motion.with(Eased::value).clamp(0.0, 1.0)
    } else {
        open_motion.with(SpringMotion::value)
    };
    let alpha = visibility.clamp(0.0, 1.0);
    let scale = (0.86 + 0.14 * visibility).max(0.5);
    let mut modifier = Modifier::new().alpha(alpha);
    if closing {
        modifier = modifier.clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        });
    }
    let dark = use_context::<CupertinoTheme>()
        .map(|theme| theme.get().appearance == Appearance::Dark)
        .unwrap_or(false);
    let treatment = super::glass::resolve_glass_treatment(
        use_context::<super::theme::LiquidGlassPreference>().map(|pref| pref.get()),
    );
    let is_touch = use_context::<CupertinoIdiom>().is_some_and(|idiom| idiom.get().is_touch());
    let radius = Dp(if is_touch { 20.0 } else { 13.0 });
    let inset = Dp(if is_touch {
        8.0
    } else {
        f64::from(PANEL_INSET)
    });
    popup(MenuAnchor::ContextOffset(anchor_offset))
        .modal(false)
        .interactive(open)
        .dismiss_on_outside_press(open)
        .dismiss_on_escape(open)
        .dismiss_on_back(open)
        .on_dismiss_request(on_dismiss)
        .modifier(modifier)
        .child(move || {
            visual_layer()
                .scale(scale)
                .pivot([0.0, 0.0])
                .child(move || {
                    provide_context(MenuClosing(closing), move || {
                        let panel_modifier = Modifier::new()
                            .push_keyboard_input(MenuKeys {
                                dismiss: on_dismiss,
                                arrow_left_dismiss: None,
                            })
                            .push_draw(PanelBackground {
                                radius,
                                dark,
                                treatment,
                            })
                            .semantics(SemanticsArgs {
                                role: Some(Role::Menu),
                                ..Default::default()
                            });
                        provide_context(
                            MenuContext {
                                dismiss: on_dismiss,
                                steals_focus: false,
                            },
                            move || {
                                layout(MenuColumn { min_width, inset })
                                    .modifier(panel_modifier.clone())
                                    .child(content);
                            },
                        );
                    });
                });
        });
}

#[derive(Clone, PartialEq)]
struct ItemBackground {
    color: Color,
    radius: Dp,
    horizontal_inset: Dp,
}

impl ItemBackground {
    fn desktop(color: Color) -> Self {
        Self {
            color,
            radius: Dp(5.0),
            horizontal_inset: Dp(5.0),
        }
    }
}

impl DrawModifierNode for ItemBackground {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        if self.color.a > 0.0 {
            context
                .render_input
                .metadata_mut()
                .fragment_mut()
                .push_draw_command(fill(
                    self.color,
                    self.radius,
                    [
                        Dp::ZERO,
                        self.horizontal_inset,
                        Dp::ZERO,
                        self.horizontal_inset,
                    ],
                ));
        }
        content.draw(context.render_input);
    }
}

#[derive(Clone, PartialEq)]
struct CheckGlyph {
    color: Color,
    width: Dp,
}

impl DrawModifierNode for CheckGlyph {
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
                stroke: Some(PerceptualStroke {
                    raster_mask: false,
                    color: self.color,
                    width: self.width,
                    points: [[0.15, 0.55], [0.4, 0.8], [0.85, 0.2]],
                }),
                ..fill(Color::TRANSPARENT, Dp::ZERO, [Dp::ZERO; 4])
            });
        content.draw(context.render_input);
    }
}

#[tessera]
fn check_glyph(color: Color, is_touch: bool) {
    let size = Dp(if is_touch { 12.0 } else { 10.0 });
    let width = Dp(if is_touch { 1.8 } else { 1.6 });
    layout(Stack).modifier(
        Modifier::new()
            .size(size, size)
            .push_draw(CheckGlyph { color, width }),
    );
}

#[derive(Clone, PartialEq)]
struct SubmenuChevron(Color);

impl DrawModifierNode for SubmenuChevron {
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
                stroke: Some(PerceptualStroke {
                    raster_mask: true,
                    color: self.0,
                    width: Dp(1.5),
                    points: [[0.25, 0.15], [0.75, 0.5], [0.25, 0.85]],
                }),
                ..fill(Color::TRANSPARENT, Dp::ZERO, [Dp::ZERO; 4])
            });
        content.draw(context.render_input);
    }
}

#[tessera]
fn submenu_chevron(color: Color) {
    layout(Stack).modifier(
        Modifier::new()
            .size(Dp(8.0), Dp(10.0))
            .push_draw(SubmenuChevron(color)),
    );
}

struct SubmenuRowSemantics(bool);

impl SemanticsModifierNode for SubmenuRowSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.has_popup = Some(HasPopup::Menu);
        node.expanded = Some(self.0);
    }
}

struct SubmenuTriggerKeys {
    enabled: bool,
    open: State<bool>,
}

impl KeyboardInputModifierNode for SubmenuTriggerKeys {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        if !self.enabled {
            return;
        }
        input.keyboard_events.retain(|event| {
            if event.logical_key == Key::Named(NamedKey::ArrowRight) {
                if event.state == ElementState::Pressed && !self.open.get() {
                    self.open.set(true);
                }
                return false;
            }
            true
        });
    }
}

#[tessera]
fn submenu_item(
    label: String,
    content: RenderSlot,
    parent_dismiss: Callback,
    icon: Option<RenderSlot>,
    enabled: Option<bool>,
    modifier: Option<Modifier>,
    accessibility_label: Option<String>,
    accessibility_description: Option<String>,
) {
    let closing = use_context::<MenuClosing>().is_some_and(|ctx| ctx.get().0);
    let enabled = enabled.unwrap_or(true) && !closing;
    let theme = use_context::<CupertinoTheme>()
        .map(|theme| theme.get())
        .unwrap_or_default();
    let idiom = use_context::<CupertinoIdiom>()
        .map(|idiom| idiom.get())
        .unwrap_or_default();
    let inherited_accent = use_context::<AccentColor>().map(|accent| accent.get().0);
    let dark = theme.appearance == Appearance::Dark;
    let open = remember(|| false);
    if !enabled && open.get() {
        open.set(false);
    }
    let requester = remember(FocusRequester::new).get();
    let scope = remember(FocusScopeNode::new).get();
    let interaction = remember(InteractionState::new);
    let hovered = interaction.with(InteractionState::is_hovered);
    let pressed = interaction.with(InteractionState::is_pressed);
    let is_touch = idiom.is_touch();
    if !is_touch && enabled && hovered && !requester.is_focused() && !open.get() {
        requester.request_focus();
    }
    let is_open = open.get() && enabled;
    let selected = if is_touch {
        enabled && (pressed || is_open || requester.is_focus_visible())
    } else {
        enabled && (hovered || is_open || requester.is_focus_visible())
    };
    let close_submenu = Callback::new(move || {
        if open.get() {
            open.set(false);
            requester.request_focus();
        }
    });
    let dismiss_all = Callback::new(move || {
        if open.get() {
            open.set(false);
        }
        parent_dismiss.call();
    });
    let base_tint = if dark { Color::WHITE } else { Color::BLACK };
    let ink = if !is_touch && selected {
        Color::WHITE
    } else if enabled {
        theme.primary_label_color(idiom)
    } else {
        base_tint.with_alpha(0.25)
    };
    let chevron_color = if !is_touch && selected {
        Color::WHITE.with_alpha(0.85)
    } else {
        base_tint.with_alpha(if enabled { 0.5 } else { 0.25 })
    };
    let highlight = if selected {
        if is_touch {
            theme.tertiary_system_fill()
        } else {
            inherited_accent.unwrap_or_else(|| theme.tint_color())
        }
    } else {
        Color::TRANSPARENT
    };
    let row_bg = if is_touch {
        ItemBackground {
            color: highlight,
            radius: Dp(10.0),
            horizontal_inset: Dp(8.0),
        }
    } else {
        ItemBackground::desktop(highlight)
    };
    let row_height = Dp(if is_touch {
        42.0
    } else {
        f64::from(ITEM_HEIGHT)
    });
    let row_modifier = Modifier::new()
        .push_keyboard_input(SubmenuTriggerKeys { enabled, open })
        .clickable(ClickableArgs {
            on_click: Callback::new(move || {
                if open.get() {
                    open.set(false);
                } else {
                    requester.request_focus();
                    open.set(true);
                }
            }),
            enabled,
            role: Some(Role::MenuItem),
            label: Some(accessibility_label.unwrap_or_else(|| label.clone())),
            description: accessibility_description,
            interaction_state: Some(interaction),
            focus_requester: Some(requester),
            ..Default::default()
        })
        .push_semantics(SubmenuRowSemantics(is_open))
        .height(row_height)
        .push_draw(row_bg);
    layout(Stack)
        .modifier(modifier.unwrap_or_default())
        .child(move || {
            row()
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .modifier(row_modifier.clone())
                .children(move || {
                    spacer().modifier(Modifier::new().width(Dp(if is_touch {
                        36.0
                    } else {
                        24.0
                    })));
                    if let Some(icon) = icon {
                        provide_context(ContentColor(ink), move || {
                            icon.render();
                        });
                        spacer().modifier(Modifier::new().width(Dp(if is_touch {
                            12.0
                        } else {
                            6.0
                        })));
                    }
                    item_text(
                        label.clone(),
                        ink,
                        if is_touch { 17.0 } else { 13.0 },
                        if is_touch { 22.0 } else { 16.0 },
                    );
                    spacer().modifier(Modifier::new().width(Dp(20.0)));
                    spacer().modifier(Modifier::new().weight(1.0));
                    submenu_chevron(chevron_color);
                    spacer().modifier(Modifier::new().width(Dp(if is_touch {
                        20.0
                    } else {
                        10.0
                    })));
                });
            present_menu(
                is_open,
                MenuAnchor::Submenu,
                false,
                content,
                close_submenu,
                dismiss_all,
                scope,
                Dp(if is_touch { 220.0 } else { 120.0 }),
            )
            .arrow_left_dismiss_shared(close_submenu);
        });
}

#[tessera]
fn item_text(content: String, color: Color, size: f64, line_height: f64) {
    text(content)
        .style(TextStyle {
            font_size: Dp(size),
            line_height: Dp(line_height),
            ..Default::default()
        })
        .color(color)
        .single_line(true)
        .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        }));
}

/// # menu_item
///
/// Runs a command from a menu and closes it.
///
/// ## Usage
///
/// Add commands, with optional icons, checkmarks, destructive styling, and keyboard shortcut
/// hints, to a menu.
///
/// ## Parameters
///
/// - `title` — visible title and default accessible name.
/// - `on_click` — command run when the item is chosen.
/// - `checked` — shows a checkmark when true; makes the item a checkable item.
/// - `shortcut` — keyboard shortcut text shown at the trailing edge, such as "⌘N".
/// - `role` — semantic purpose; [`ButtonRole::Destructive`] renders in system red.
/// - `icon` — optional leading icon slot receiving [`ContentColor`].
/// - `enabled` — whether the item can be chosen; defaults to true.
/// - `accessibility_label`, `accessibility_description` — spoken content overrides.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     button::ButtonRole,
///     menu::{menu, menu_item},
/// };
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn file_menu() {
///     menu("File").content(|| {
///         menu_item("New Window").shortcut("⌘N").on_click(|| {});
///         menu_item("Delete")
///             .role(ButtonRole::Destructive)
///             .on_click(|| {});
///     });
/// }
/// ```
#[tessera]
pub fn menu_item(
    #[prop(into)] title: String,
    on_click: Option<Callback>,
    checked: Option<bool>,
    #[prop(into)] shortcut: Option<String>,
    role: Option<ButtonRole>,
    icon: Option<RenderSlot>,
    enabled: Option<bool>,
    #[prop(into)] accessibility_label: Option<String>,
    #[prop(into)] accessibility_description: Option<String>,
) {
    let closing = use_context::<MenuClosing>().is_some_and(|ctx| ctx.get().0);
    let enabled = enabled.unwrap_or(true) && !closing;
    let context = use_context::<MenuContext>().map(|context| context.get());
    let theme = use_context::<CupertinoTheme>()
        .map(|theme| theme.get())
        .unwrap_or_default();
    let idiom = use_context::<CupertinoIdiom>()
        .map(|idiom| idiom.get())
        .unwrap_or_default();
    let inherited_accent = use_context::<AccentColor>().map(|accent| accent.get().0);
    let dark = theme.appearance == Appearance::Dark;
    let destructive = role == Some(ButtonRole::Destructive);
    let requester = remember(FocusRequester::new).get();
    let interaction = remember(InteractionState::new);
    let hovered = interaction.with(InteractionState::is_hovered);
    let pressed = interaction.with(InteractionState::is_pressed);
    let steals_focus = context.is_none_or(|context| context.steals_focus);
    let is_touch = idiom.is_touch();
    if steals_focus && !is_touch && enabled && hovered && !requester.is_focused() {
        requester.request_focus();
    }
    // Keyboard selection shows once the keyboard is used; the pointer selects by hovering on
    // desktop and by pressing on touch.
    let selected = if is_touch {
        enabled && (pressed || requester.is_focus_visible())
    } else {
        enabled && (hovered || requester.is_focus_visible())
    };
    let action = on_click.unwrap_or_else(Callback::noop);
    let activate = Callback::new(move || {
        if let Some(context) = context {
            context.dismiss.call();
        }
        action.call();
    });
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    let ink = if !is_touch && selected {
        Color::WHITE
    } else if !enabled {
        tint.with_alpha(0.25)
    } else if destructive {
        theme.system_red()
    } else {
        theme.primary_label_color(idiom)
    };
    let secondary = if !is_touch && selected {
        Color::WHITE.with_alpha(0.75)
    } else if enabled && destructive {
        theme.system_red().with_alpha(0.75)
    } else {
        tint.with_alpha(if enabled { 0.5 } else { 0.25 })
    };
    let highlight = if selected {
        if is_touch {
            theme.tertiary_system_fill()
        } else if destructive {
            theme.system_red()
        } else {
            inherited_accent.unwrap_or_else(|| theme.tint_color())
        }
    } else {
        Color::TRANSPARENT
    };
    let row_bg = if is_touch {
        ItemBackground {
            color: highlight,
            radius: Dp(10.0),
            horizontal_inset: Dp(8.0),
        }
    } else {
        ItemBackground::desktop(highlight)
    };
    let row_height = Dp(if is_touch {
        42.0
    } else {
        f64::from(ITEM_HEIGHT)
    });
    let ax_role = if checked.is_some() {
        Role::MenuItemCheckBox
    } else {
        Role::MenuItem
    };
    let modifier = Modifier::new()
        .clickable(ClickableArgs {
            on_click: activate,
            enabled,
            role: Some(ax_role),
            label: Some(accessibility_label.unwrap_or_else(|| title.clone())),
            description: accessibility_description,
            interaction_state: Some(interaction),
            focus_requester: steals_focus.then_some(requester),
            focus_properties: (!steals_focus).then(|| {
                tessera_ui::FocusProperties::new()
                    .can_focus(false)
                    .can_request_focus(false)
            }),
            ..Default::default()
        })
        .push_semantics(ItemSemantics(checked))
        .height(row_height)
        .push_draw(row_bg);
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(modifier)
        .children(move || {
            if is_touch {
                spacer().modifier(Modifier::new().width(Dp(12.0)));
                if checked == Some(true) {
                    check_glyph(ink, true);
                } else {
                    spacer().modifier(Modifier::new().width(Dp(12.0)));
                }
                spacer().modifier(Modifier::new().width(Dp(12.0)));
            } else {
                spacer().modifier(Modifier::new().width(Dp(9.0)));
                if checked == Some(true) {
                    check_glyph(ink, false);
                } else {
                    spacer().modifier(Modifier::new().width(Dp(10.0)));
                }
                spacer().modifier(Modifier::new().width(Dp(5.0)));
            }
            if let Some(icon) = icon {
                provide_context(ContentColor(ink), move || {
                    icon.render();
                });
                spacer().modifier(Modifier::new().width(Dp(if is_touch { 12.0 } else { 6.0 })));
            }
            let (font_size, line_height) = if is_touch { (17.0, 22.0) } else { (13.0, 16.0) };
            item_text(title.clone(), ink, font_size, line_height);
            if let Some(shortcut) = shortcut.clone() {
                spacer().modifier(Modifier::new().width(Dp(24.0)));
                spacer().modifier(Modifier::new().weight(1.0));
                item_text(shortcut, secondary, font_size, line_height);
            }
            spacer().modifier(Modifier::new().width(Dp(if is_touch { 20.0 } else { 14.0 })));
        });
}

struct ItemSemantics(Option<bool>);

impl SemanticsModifierNode for ItemSemantics {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        if let Some(checked) = self.0 {
            node.toggled = Some(if checked {
                Toggled::True
            } else {
                Toggled::False
            });
        }
    }
}

/// # menu_divider
///
/// Separates groups of related items in a menu.
///
/// ## Usage
///
/// Divide a menu's commands into groups, such as editing and sharing commands.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::menu::{menu, menu_divider, menu_item};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn edit_menu() {
///     menu("Edit").content(|| {
///         menu_item("Copy");
///         menu_divider();
///         menu_item("Share");
///     });
/// }
/// ```
#[tessera]
pub fn menu_divider() {
    let theme = use_context::<CupertinoTheme>()
        .map(|theme| theme.get())
        .unwrap_or_default();
    let is_touch = use_context::<CupertinoIdiom>().is_some_and(|idiom| idiom.get().is_touch());
    let dark = theme.appearance == Appearance::Dark;
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    let (height, color, inset_x) = if is_touch {
        (Dp(19.0), theme.separator_color(), Dp(18.0))
    } else {
        (Dp(11.0), tint.with_alpha(0.1), Dp(14.0))
    };
    layout(Stack).modifier(
        Modifier::new()
            .height(height)
            .push_draw(ItemBackground::desktop(Color::TRANSPARENT))
            .push_draw(DividerLine {
                color,
                inset_x,
                hairline: is_touch,
            }),
    );
}

#[derive(Clone, PartialEq)]
struct DividerLine {
    color: Color,
    inset_x: Dp,
    hairline: bool,
}

impl DrawModifierNode for DividerLine {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        let insets = if self.hairline {
            let total_h = metadata
                .computed_data()
                .map_or(19.0, |size| Dp::from_pixels_f32(size.height.to_f32()).0);
            let h = Dp::from_pixels_f32(1.0).0;
            let top = ((total_h - h) * 0.5).max(0.0);
            let bottom = (total_h - top - h).max(0.0);
            [Dp(top), self.inset_x, Dp(bottom), self.inset_x]
        } else {
            [Dp(5.0), self.inset_x, Dp(5.0), self.inset_x]
        };
        metadata
            .fragment_mut()
            .push_draw_command(fill(self.color, Dp::ZERO, insets));
        content.draw(context.render_input);
    }
}

/// # menu_section
///
/// Groups related menu items under an optional header.
///
/// ## Usage
///
/// Label a group of related commands, such as the sort orders in a view menu.
///
/// ## Parameters
///
/// - `header` — optional header text above the items.
/// - `content` — the section's items.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::menu::{menu, menu_item, menu_section};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn view_menu() {
///     menu("View").content(|| {
///         menu_section().header("Sort By").content(|| {
///             menu_item("Name").checked(true);
///             menu_item("Date").checked(false);
///         });
///     });
/// }
/// ```
#[tessera]
pub fn menu_section(#[prop(into)] header: Option<String>, content: Option<RenderSlot>) {
    let dark = use_context::<CupertinoTheme>()
        .map(|theme| theme.get().appearance == Appearance::Dark)
        .unwrap_or(false);
    let tint = if dark { Color::WHITE } else { Color::BLACK };
    if let Some(header) = header {
        section_header(header, tint.with_alpha(0.5));
    }
    if let Some(content) = content {
        content.render();
    }
}

#[tessera]
fn section_header(header: String, color: Color) {
    let is_touch = use_context::<CupertinoIdiom>().is_some_and(|idiom| idiom.get().is_touch());
    row()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .height(Dp(if is_touch {
                    32.0
                } else {
                    f64::from(ITEM_HEIGHT)
                }))
                .semantics(SemanticsArgs {
                    role: Some(Role::Heading),
                    label: Some(header.clone()),
                    ..Default::default()
                }),
        )
        .children(move || {
            spacer().modifier(Modifier::new().width(Dp(if is_touch { 20.0 } else { 14.0 })));
            item_text(
                header.clone(),
                color,
                if is_touch { 13.0 } else { 11.0 },
                16.0,
            );
        });
}

struct ContextPress {
    open: State<bool>,
    offset: State<PxPosition>,
    enabled: bool,
}

impl PointerInputModifierNode for ContextPress {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        if !self.enabled || input.pass != PointerEventPass::Main {
            return;
        }
        let position = input.cursor_position_rel;
        let control = input.key_modifiers.control_key();
        for change in input.pointer_changes.iter_mut() {
            let context_press = matches!(
                change.content,
                CursorEventContent::Pressed(PressKeyEventType::Right)
            ) || (control
                && matches!(
                    change.content,
                    CursorEventContent::Pressed(PressKeyEventType::Left)
                ));
            if change.is_consumed() || !context_press {
                continue;
            }
            change.consume();
            if let Some(position) = position {
                self.offset.set(position);
                self.open.set(true);
            }
        }
    }
}

struct ContextKeys {
    open: State<bool>,
    offset: State<PxPosition>,
    enabled: bool,
}

impl KeyboardInputModifierNode for ContextKeys {
    fn on_keyboard_input(&self, input: KeyboardInput<'_>) {
        if !self.enabled {
            return;
        }
        let shift_only = input.key_modifiers.shift_key()
            && !input.key_modifiers.control_key()
            && !input.key_modifiers.alt_key()
            && !input.key_modifiers.super_key();
        input.keyboard_events.retain(|event| {
            let trigger = event.logical_key == Key::Named(NamedKey::ContextMenu)
                || (shift_only && event.logical_key == Key::Named(NamedKey::F10));
            if !trigger {
                return true;
            }
            if event.state == ElementState::Pressed {
                self.offset.set(PxPosition::ZERO);
                self.open.set(true);
            }
            false
        });
    }
}

struct ContextSemantics {
    open: State<bool>,
    offset: State<PxPosition>,
}

impl SemanticsModifierNode for ContextSemantics {
    fn apply(
        &self,
        node: &mut AccessibilityNode,
        handler: &mut Option<AccessibilityActionHandler>,
    ) {
        node.actions.push(Action::ShowContextMenu);
        let previous = handler.take();
        let (open, offset) = (self.open, self.offset);
        *handler = Some(Box::new(move |action| {
            if action == Action::ShowContextMenu {
                offset.set(PxPosition::ZERO);
                open.set(true);
            } else if let Some(previous) = &previous {
                previous(action);
            }
        }));
    }
}

/// # context_menu
///
/// Shows a menu of commands for its content on secondary click, Control + primary click, or the
/// context-menu keyboard shortcut.
///
/// ## Usage
///
/// Offer commands for a list row, file, or other item without showing buttons for them.
///
/// ## Parameters
///
/// - `child` — the content the menu acts on.
/// - `menu` — the menu's items, sections, nested submenus, and dividers.
/// - `enabled` — whether context-menu triggers open the menu; defaults to true.
/// - `modifier` — layout and additional semantics on the context-menu container.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     menu::{context_menu, menu_item},
///     text::text,
/// };
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn document_row() {
///     context_menu()
///         .child(|| {
///             text("Report.pdf");
///         })
///         .menu(|| {
///             menu_item("Open").on_click(|| {});
///             menu_item("Move to Trash").on_click(|| {});
///         });
/// }
/// ```
#[tessera]
pub fn context_menu(
    child: Option<RenderSlot>,
    menu: Option<RenderSlot>,
    enabled: Option<bool>,
    modifier: Option<Modifier>,
) {
    let enabled = enabled.unwrap_or(true);
    let open = remember(|| false);
    let offset = remember(|| PxPosition::ZERO);
    let scope = remember(FocusScopeNode::new).get();
    let dismiss = Callback::new(move || {
        if open.get() {
            focus::defer_keyboard_until_layout();
            open.set(false);
        }
    });
    if !enabled && open.get() {
        open.set(false);
    }
    let menu_content = match menu {
        Some(slot) => slot,
        None => RenderSlot::new(|| {}),
    };
    let is_open = open.get() && enabled;
    let mut container_modifier = modifier
        .unwrap_or_default()
        .push_pointer_input(ContextPress {
            open,
            offset,
            enabled,
        })
        .push_keyboard_input(ContextKeys {
            open,
            offset,
            enabled,
        });
    if enabled {
        container_modifier = container_modifier.push_semantics(ContextSemantics { open, offset });
    }
    layout(Stack).modifier(container_modifier).child(move || {
        if let Some(child) = child {
            child.render();
        }
        let is_touch = use_context::<CupertinoIdiom>().is_some_and(|idiom| idiom.get().is_touch());
        present_menu(
            is_open,
            MenuAnchor::ContextOffset(offset.get()),
            true,
            menu_content,
            dismiss,
            dismiss,
            scope,
            if is_touch { Dp(220.0) } else { Dp::ZERO },
        );
    });
}
