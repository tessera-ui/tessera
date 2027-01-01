//! Tooltips, popovers, alerts, confirmation dialogs, sheets, and inspectors.
//!
//! ## Usage
//!
//! Show help, focused tasks, and important decisions above or beside window content.

use std::{sync::OnceLock, time::Duration};

use tessera_foundation::modifier::{
    ClickableArgs, InteractionState, ModifierExt as _, Padding, SemanticsArgs,
};
use tessera_ui::{
    AccessibilityActionHandler, AccessibilityNode, AxisConstraint, Callback, CallbackWith, Color,
    ComputedData, Constraint, Dp, DrawModifierContent, DrawModifierContext, DrawModifierNode,
    FloatRect, FocusRequester, FocusScopeNode, Insets, LayoutPolicy, LayoutResult,
    MeasurementError, Modifier, PointerEventPass, PointerInput, PointerInputModifierNode, Px,
    PxPosition, RenderSlot, SemanticsModifierNode, State, WindowInsets,
    accesskit::Role,
    focus, launch,
    layout::{MeasureScope, Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    popup::{PopupPositionInput, PopupPositionPolicy, popup},
    remember, tessera, use_context, visual_layer,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment, MainAxisAlignment},
    animation::{Animatable, Delay, SpringMotion, animate_to, run_frames},
    boxed::boxed,
    column::column,
    image_vector::decode_vector,
    modifier::ModifierExt as _,
    pipelines::{
        image_vector::command::{ImageVectorCommand, ImageVectorData, VectorTintMode},
        perceptual_fill::{PerceptualFillCommand, PerceptualLine},
        shape::command::ShapeCommand,
    },
    res::I18N,
    row::row,
    shape_def::{CONTINUOUS_G2_K_VALUE, ResolvedShape, Shape},
    spacer::spacer,
};

use super::{
    button::{ButtonRole, ButtonScope, ButtonStyle, button, button_scope},
    divider::divider,
    motion::{Eased, GLASS_POPUP_OPEN_SPRING},
    presentation::{
        PopupPlacement, SurfacePositionPolicy, SurfaceStyle, modal_scrim, present_surface,
    },
    text::text,
    theme::{Appearance, ControlSize, CupertinoIdiom, CupertinoTheme, TextStyle, srgb, srgba},
    toggle::{ToggleStyle, toggle},
};

#[cfg(test)]
#[path = "presentations_tests.rs"]
mod tests;

const TOOLTIP_DELAY: Duration = Duration::from_millis(1000);
const POPOVER_OPEN_SPRING: (f32, f32) = GLASS_POPUP_OPEN_SPRING;
const POPOVER_CLOSE_FADE: Duration = Duration::from_millis(160);
const TOUCH_ACTION_SHEET_SLIDE: f64 = 320.0;
const TOUCH_ACTION_SHEET_SPRING: (f32, f32) = (24.0, 0.96);
const TOUCH_ACTION_SHEET_CLOSE_FADE: Duration = Duration::from_millis(260);
const ROW_PRESS_FADE: Duration = Duration::from_millis(110);
const INSPECTOR_SPRING: (f32, f32) = (26.0, 1.0);
const INSPECTOR_DEFAULT_WIDTH: f64 = 260.0;
const INSPECTOR_MIN_WIDTH: f64 = 240.0;
const INSPECTOR_MAX_WIDTH: f64 = 320.0;
const POPOVER_GAP: Dp = Dp(2.0);
const POPOVER_RADIUS: Dp = Dp(12.0);
const POPOVER_BEAK_WIDTH: Dp = Dp(12.0);
const POPOVER_BEAK_HEIGHT: Dp = Dp(7.0);
const ALERT_INNER_WIDTH: Dp = Dp(272.0);
const ALERT_PADDING: Dp = Dp(20.0);
const ALERT_RADIUS: Dp = Dp(22.0);
const TOUCH_ALERT_WIDTH: Dp = Dp(320.0);
const TOUCH_ALERT_RADIUS: Dp = Dp(34.0);
const TOUCH_ALERT_BUTTON_HEIGHT: Dp = Dp(48.0);
const TOUCH_SHEET_OUTER_MARGIN: Dp = Dp(8.0);
const TOUCH_SHEET_RADIUS: Dp = Dp(38.0);

fn caution_triangle_vector() -> Option<ImageVectorData> {
    static VECTOR: OnceLock<Option<ImageVectorData>> = OnceLock::new();
    VECTOR
        .get_or_init(|| {
            decode_vector(
                br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 36 32">
                    <path fill="#ffffff" d="M15.4 2.4 C16.6 0.3 19.4 0.3 20.6 2.4 L34.2 26.0 C35.4 28.1 33.9 30.8 31.5 30.8 L4.5 30.8 C2.1 30.8 0.6 28.1 1.8 26.0 Z"/>
                </svg>"##,
            )
            .ok()
        })
        .clone()
}

fn popover_beak_vector() -> Option<ImageVectorData> {
    static VECTOR: OnceLock<Option<ImageVectorData>> = OnceLock::new();
    VECTOR
        .get_or_init(|| {
            decode_vector(
                br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 12 7">
                    <path fill="#ffffff" d="M0.0 7.0 L4.9 1.1 C5.5 0.4 6.5 0.4 7.1 1.1 L12.0 7.0 Z"/>
                </svg>"##,
            )
            .ok()
        })
        .clone()
}

fn surface_colors(dark: bool) -> (Color, Color) {
    let color = if dark {
        srgb(36, 36, 38)
    } else {
        srgba(246, 246, 248, 0.96)
    };
    let border = if dark {
        Color::WHITE.with_alpha(0.14)
    } else {
        Color::BLACK.with_alpha(0.10)
    };
    (color, border)
}

#[derive(Clone, PartialEq)]
struct CardSurfaceDraw {
    radius: Dp,
    dark: bool,
    treatment: super::glass::GlassTreatment,
}

impl DrawModifierNode for CardSurfaceDraw {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        {
            let mut metadata = context.render_input.metadata_mut();
            let size = metadata.computed_data();
            let fragment = metadata.fragment_mut();
            fragment.push_draw_command(ShapeCommand::Shadow {
                color: Color::BLACK.with_alpha(if self.dark { 0.36 } else { 0.20 }),
                shape: ResolvedShape::Rounded {
                    corner_radii: [self.radius.to_pixels_f32(); 4],
                    corner_g2: [CONTINUOUS_G2_K_VALUE; 4],
                },
                smoothness: Dp(30.0).to_pixels_f32(),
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
        }
        content.draw(context.render_input);
    }
}

struct Hover(State<bool>);

impl PointerInputModifierNode for Hover {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        if input.pass != PointerEventPass::Main {
            return;
        }
        let inside = input.cursor_position_rel.is_some_and(|position| {
            position.x >= 0.0
                && position.y >= 0.0
                && position.x < input.computed_data.width.to_f32()
                && position.y < input.computed_data.height.to_f32()
        });
        if self.0.get() != inside {
            self.0.set(inside);
        }
    }
}

struct Tooltip(String);

impl SemanticsModifierNode for Tooltip {
    fn apply(&self, node: &mut AccessibilityNode, _: &mut Option<AccessibilityActionHandler>) {
        node.tooltip = Some(self.0.clone());
    }
}

/// # help
///
/// Shows a tooltip for its content after the pointer rests on it.
///
/// ## Usage
///
/// Explain icon-only buttons and other controls whose purpose is not obvious.
///
/// ## Parameters
///
/// - `text` — the tooltip text, also published as the content's accessibility tooltip.
/// - `child` — the described content.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{button::button, presentations::help};
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn share_action() {
///     help("Share this document").child(|| {
///         button("Share").on_click(|| {});
///     });
/// }
/// ```
#[tessera]
pub fn help(#[prop(into)] text: String, child: Option<RenderSlot>) {
    let hovered = remember(|| false);
    let shown = remember(|| false);
    let anchor = remember(|| FloatRect::ZERO);
    let hovering = hovered.get();
    launch(hovering, async move {
        if !hovering {
            shown.set(false);
            return;
        }
        let mut delay = Delay::new(None, TOOLTIP_DELAY);
        run_frames(shown, move |_, now| !delay.elapsed(now)).await;
        shown.set(true);
    });
    let tip = text.clone();
    present_surface(
        shown.get(),
        anchor.get(),
        SurfaceStyle {
            placement: PopupPlacement::Below,
            modal: false,
            radius: Dp(5.0),
            padding: Dp(4.0),
            focus: false,
        },
        RenderSlot::new(move || {
            super::text::text(tip.clone()).style(TextStyle {
                font_size: Dp(11.0),
                line_height: Dp(14.0),
                ..Default::default()
            });
        }),
        Callback::new(move || shown.set(false)),
    );
    layout(Stack)
        .modifier(
            Modifier::new()
                .push_pointer_input(Hover(hovered))
                .push_semantics(Tooltip(text))
                .on_globally_positioned_precise(move |rect| {
                    if anchor.get() != rect {
                        anchor.set(rect);
                    }
                }),
        )
        .child(move || {
            if let Some(child) = child {
                child.render();
            }
        });
}

fn popover_flips_above(anchor: FloatRect, window_height: f32, total_height: f32) -> bool {
    if anchor == FloatRect::ZERO || window_height <= 0.0 {
        return false;
    }
    let gap = POPOVER_GAP.to_pixels_f32();
    let below_y = anchor.y + anchor.height + gap;
    let fits_below = below_y + total_height <= window_height;
    let space_above = anchor.y;
    let space_below = window_height - (anchor.y + anchor.height);
    !fits_below && space_above > space_below
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PopoverPositionPolicy {
    anchor: FloatRect,
}

impl PopupPositionPolicy for PopoverPositionPolicy {
    fn position(&self, input: &PopupPositionInput) -> PxPosition {
        let anchor = if self.anchor != FloatRect::ZERO {
            self.anchor
        } else {
            input.anchor.window_bounds()
        };
        let bounds = input.bounds;
        let popup_w = input.popup_size.width.to_f32();
        let popup_h = input.popup_size.height.to_f32();
        let gap = POPOVER_GAP.to_pixels_f32();

        let ideal_x = anchor.x + (anchor.width - popup_w) * 0.5;
        let flip_above = popover_flips_above(anchor, bounds.y + bounds.height, popup_h);
        let ideal_y = if flip_above {
            anchor.y - gap - popup_h
        } else {
            anchor.y + anchor.height + gap
        };

        let clamp = |value: f32, start: f32, available: f32, extent: f32| {
            let max = (start + available - extent).max(start);
            value.clamp(start, max).round()
        };
        PxPosition::from_f32_xy(
            clamp(ideal_x, bounds.x, bounds.width, popup_w),
            clamp(ideal_y, bounds.y, bounds.height, popup_h),
        )
    }
}

#[derive(Clone, Copy, PartialEq)]
struct PopoverLayout {
    anchor: FloatRect,
}

impl LayoutPolicy for PopoverLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let children = scope.children();
        let Some(&panel) = children.first() else {
            return Ok(LayoutResult::new(ComputedData::ZERO));
        };
        let beak_w = Px::from(POPOVER_BEAK_WIDTH);
        let beak_h = Px::from(POPOVER_BEAK_HEIGHT);
        let max_panel_h = parent
            .height
            .resolve_max()
            .map(|h| (h - beak_h).max(Px::ZERO));
        let panel_size = panel
            .measure(
                scope,
                &Constraint::new(
                    AxisConstraint::new(Px::ZERO, parent.width.resolve_max()),
                    AxisConstraint::new(Px::ZERO, max_panel_h),
                ),
            )?
            .size();
        let width = panel_size.width.max(beak_w + Px::from(POPOVER_RADIUS) * 2);
        let height = panel_size.height + beak_h;

        let win_w = parent.width.resolve_max().map(Px::to_f32).unwrap_or(0.0);
        let win_h = parent.height.resolve_max().map(Px::to_f32).unwrap_or(0.0);
        let flip_above = popover_flips_above(self.anchor, win_h, height.to_f32());

        let popup_x = if self.anchor != FloatRect::ZERO && win_w > 0.0 {
            let ideal_x = self.anchor.x + (self.anchor.width - width.to_f32()) * 0.5;
            ideal_x
                .clamp(0.0, (win_w - width.to_f32()).max(0.0))
                .round()
        } else {
            0.0
        };
        let min_beak_x = Px::from(POPOVER_RADIUS);
        let max_beak_x = (width - min_beak_x - beak_w).max(min_beak_x);
        let beak_x = if self.anchor != FloatRect::ZERO {
            let anchor_center_x = self.anchor.x + self.anchor.width * 0.5;
            let raw = (anchor_center_x - popup_x - beak_w.to_f32() * 0.5).round() as i32;
            Px(raw).clamp(min_beak_x, max_beak_x)
        } else {
            ((width - beak_w) / 2).clamp(min_beak_x, max_beak_x)
        };

        let mut result = LayoutResult::new(ComputedData { width, height });
        let panel_x = (width - panel_size.width) / 2;
        let panel_y = if flip_above { Px::ZERO } else { beak_h };
        result.place_child(panel, PxPosition::new(panel_x, panel_y));

        let beak_index = if flip_above { 2 } else { 1 };
        if let Some(&beak) = children.get(beak_index) {
            beak.measure(
                scope,
                &Constraint::new(AxisConstraint::exact(beak_w), AxisConstraint::exact(beak_h)),
            )?;
            let beak_y = if flip_above {
                panel_size.height
            } else {
                Px::ZERO
            };
            result.place_child(beak, PxPosition::new(beak_x, beak_y));
        }
        Ok(result)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct PopoverBeakDraw {
    color: Color,
    flipped_above: bool,
}

impl DrawModifierNode for PopoverBeakDraw {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        if let Some(data) = popover_beak_vector() {
            context
                .render_input
                .metadata_mut()
                .fragment_mut()
                .push_draw_command(ImageVectorCommand {
                    data,
                    tint: self.color,
                    tint_mode: VectorTintMode::Solid,
                    rotation: if self.flipped_above { 180.0 } else { 0.0 },
                });
        }
        content.draw(context.render_input);
    }
}

/// # popover
///
/// Shows content in a callout popover centered on its anchor while presented, flipping above the
/// anchor when space below is insufficient.
///
/// ## Usage
///
/// Offer a focused task or inspector details without leaving the current view.
///
/// ## Parameters
///
/// - `is_presented`, `on_dismiss` — whether the popover shows, and the request to close it after
///   an outside click or Escape.
/// - `content` — the popover's content.
/// - `child` — the anchor control the popover points to.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     button::button,
///     presentations::popover,
///     text::text,
/// };
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn info_popover() {
///     let shown = remember(|| false);
///     popover(shown.get())
///         .on_dismiss(move || shown.set(false))
///         .content(|| {
///             text("Document Details");
///         })
///         .child(move || {
///             button("Info").on_click(move || shown.set(true));
///         });
/// }
/// ```
#[tessera]
pub fn popover(
    is_presented: bool,
    on_dismiss: Option<Callback>,
    content: Option<RenderSlot>,
    child: Option<RenderSlot>,
) {
    let anchor = remember(|| FloatRect::ZERO);
    let mounted = remember(|| is_presented);
    let animate_entry = remember(|| !is_presented);
    if is_presented && !mounted.get() {
        mounted.set(true);
    } else if !is_presented && !animate_entry.get() {
        animate_entry.set(true);
    }
    let content_slot = match content {
        Some(slot) => slot,
        None => RenderSlot::empty(),
    };
    let dismiss = on_dismiss.unwrap_or_else(Callback::noop);
    if is_presented || mounted.get() {
        presented_popover(
            is_presented,
            mounted,
            animate_entry.get(),
            anchor.get(),
            content_slot,
            dismiss,
        );
    }
    layout(Stack)
        .modifier(Modifier::new().on_globally_positioned_precise(move |rect| {
            if anchor.get() != rect {
                anchor.set(rect);
            }
        }))
        .child(move || {
            if let Some(child) = child {
                child.render();
            }
        });
}

#[tessera]
fn presented_popover(
    open: bool,
    mounted: State<bool>,
    animate_entry: bool,
    anchor: FloatRect,
    content: RenderSlot,
    dismiss: Callback,
) {
    let closing = !open;
    let initial = if !animate_entry && open { 1.0 } else { 0.0 };
    let open_motion = remember(|| {
        SpringMotion::new(Animatable::spring(
            initial,
            POPOVER_OPEN_SPRING.0,
            POPOVER_OPEN_SPRING.1,
        ))
    });
    let close_motion = remember(|| Eased::new(1.0, POPOVER_CLOSE_FADE));
    launch(closing, async move {
        if closing {
            let current = open_motion.with(SpringMotion::value).clamp(0.0, 1.0);
            close_motion.set(Eased::new(current, POPOVER_CLOSE_FADE));
            animate_to(close_motion, 0.0).await;
            if mounted.is_alive() {
                mounted.set(false);
            }
        } else {
            close_motion.set(Eased::new(1.0, POPOVER_CLOSE_FADE));
            animate_to(open_motion, 1.0).await;
        }
    });
    let visibility = if closing {
        close_motion.with(Eased::value).clamp(0.0, 1.0)
    } else {
        open_motion.with(SpringMotion::value)
    };
    let alpha = visibility.clamp(0.0, 1.0);
    let scale = (0.84 + 0.16 * visibility).max(0.5);
    let scope = remember(FocusScopeNode::new).get();
    let entered = remember(|| false);
    if !open {
        if entered.get() {
            entered.set(false);
        }
    } else if !entered.get() {
        entered.set(true);
        focus::defer_keyboard_until_layout();
        scope.request_focus();
    }

    let dark = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get().appearance == Appearance::Dark,
        None => false,
    };
    let (color, _) = surface_colors(dark);
    let mut modifier = Modifier::new().alpha(alpha);
    if closing {
        modifier = modifier.clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        });
    }
    popup(PopoverPositionPolicy { anchor })
        .modal(false)
        .interactive(open)
        .dismiss_on_outside_press(open)
        .dismiss_on_escape(open)
        .dismiss_on_back(open)
        .on_dismiss_request(dismiss)
        .modifier(modifier)
        .child(move || {
            popover_surface(anchor, content, scope, color, dark, scale);
        });
}

#[tessera]
fn popover_surface(
    anchor: FloatRect,
    content: RenderSlot,
    scope: FocusScopeNode,
    color: Color,
    dark: bool,
    scale: f32,
) {
    layout(PopoverLayout { anchor }).child(move || {
        visual_layer()
            .scale(scale)
            .pivot([0.5, 0.0])
            .child(move || {
                popover_panel(content, scope, dark);
            });
        popover_beak(color, false);
        popover_beak(color, true);
    });
}

#[tessera]
fn popover_panel(content: RenderSlot, scope: FocusScopeNode, dark: bool) {
    let treatment = super::glass::resolve_glass_treatment(
        use_context::<super::theme::LiquidGlassPreference>().map(|pref| pref.get()),
    );
    column()
        .modifier(
            Modifier::new()
                .focus_scope(Some(scope))
                .push_draw(CardSurfaceDraw {
                    radius: POPOVER_RADIUS,
                    dark,
                    treatment,
                })
                .padding_all(Dp(12.0)),
        )
        .children_shared(content);
}

#[tessera]
fn popover_beak(color: Color, flipped_above: bool) {
    layout(Stack).modifier(
        Modifier::new()
            .size(POPOVER_BEAK_WIDTH, POPOVER_BEAK_HEIGHT)
            .push_draw(PopoverBeakDraw {
                color,
                flipped_above,
            }),
    );
}

/// One button of an [`alert`] or [`confirmation_dialog`].
#[derive(Clone, PartialEq)]
pub struct AlertAction {
    /// Button title.
    pub title: String,
    /// Purpose; destructive actions are red and cancel actions respond to Escape.
    pub role: Option<ButtonRole>,
    /// Action run before the alert closes.
    pub action: Callback,
}

impl AlertAction {
    /// Creates an action with a title and a callback handle.
    pub fn new(title: impl Into<String>, action: Callback) -> Self {
        Self {
            title: title.into(),
            role: None,
            action,
        }
    }

    /// Gives the action a role.
    pub fn role(mut self, role: ButtonRole) -> Self {
        self.role = Some(role);
        self
    }
}

/// How serious the decision an [`alert`] asks for is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DialogSeverity {
    /// The platform default, standard severity.
    #[default]
    Automatic,
    /// An ordinary alert.
    Standard,
    /// An alert about data loss or another serious consequence; shows a caution badge.
    Critical,
}

#[derive(Clone, PartialEq)]
struct Suppression {
    title: String,
    suppressed: bool,
    on_change: Option<CallbackWith<bool>>,
}

#[derive(Clone, PartialEq)]
struct AlertExtras {
    icon: Option<RenderSlot>,
    critical: bool,
    suppression: Option<Suppression>,
}

/// # alert
///
/// Shows an important message with action buttons in a centered modal dialog.
///
/// ## Usage
///
/// Report an error or ask people to confirm an action that has consequences.
///
/// ## Parameters
///
/// - `title`, `is_presented` — the alert's title and whether it shows.
/// - `message` — optional explanation below the title.
/// - `actions` — the buttons; defaults to a single OK button. When two actions are provided, they
///   appear side-by-side with equal width (`Cancel` leading). The last non-cancel action is the
///   default action for Return.
/// - `on_dismiss` — called after any action closes the alert, and on Escape.
/// - `icon` — optional symbol above the title.
/// - `severity` — critical alerts show a yellow rounded-triangle caution badge; defaults to
///   [`DialogSeverity::Automatic`].
/// - `suppressed`, `on_suppressed_change` — shows a suppression checkbox and reports changes.
/// - `suppression_title` — checkbox title; defaults to `"Don’t ask again"`.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     button::ButtonRole,
///     presentations::{AlertAction, DialogSeverity, alert},
/// };
/// use tessera_ui::{Callback, remember, tessera};
///
/// #[tessera]
/// fn delete_prompt() {
///     let shown = remember(|| true);
///     alert("Delete “Report.pdf”?", shown.get())
///         .severity(DialogSeverity::Critical)
///         .message("You can’t undo this action.")
///         .actions(vec![
///             AlertAction::new("Cancel", Callback::noop()).role(ButtonRole::Cancel),
///             AlertAction::new("Delete", Callback::new(move || shown.set(false)))
///                 .role(ButtonRole::Destructive),
///         ])
///         .on_dismiss(move || shown.set(false));
/// }
/// ```
#[tessera]
pub fn alert(
    #[prop(into)] title: String,
    is_presented: bool,
    #[prop(into)] message: Option<String>,
    actions: Option<Vec<AlertAction>>,
    on_dismiss: Option<Callback>,
    icon: Option<RenderSlot>,
    severity: Option<DialogSeverity>,
    suppressed: Option<bool>,
    on_suppressed_change: Option<CallbackWith<bool>>,
    #[prop(into)] suppression_title: Option<String>,
) {
    let suppression_label =
        suppression_title.unwrap_or_else(|| I18N.text("cupertino-dont-ask-again"));
    let extras = AlertExtras {
        icon,
        critical: severity == Some(DialogSeverity::Critical),
        suppression: suppressed.map(|is_suppressed| Suppression {
            title: suppression_label,
            suppressed: is_suppressed,
            on_change: on_suppressed_change,
        }),
    };
    let dismiss = on_dismiss.unwrap_or_else(Callback::noop);
    let actions = match actions {
        Some(list) => list,
        None => vec![AlertAction::new(
            I18N.text("cupertino-ok"),
            Callback::noop(),
        )],
    };
    let cancel = actions
        .iter()
        .find(|action| action.role == Some(ButtonRole::Cancel))
        .map(|action| action.action);
    let idiom = use_context::<CupertinoIdiom>()
        .map(|idiom| idiom.get())
        .unwrap_or_default();
    let is_touch = idiom.is_touch();
    let escape = Callback::new(move || {
        if let Some(cancel) = cancel {
            cancel.call();
        }
        dismiss.call();
    });
    present_surface(
        is_presented,
        FloatRect::ZERO,
        SurfaceStyle {
            placement: PopupPlacement::Center,
            modal: true,
            radius: if is_touch {
                TOUCH_ALERT_RADIUS
            } else {
                ALERT_RADIUS
            },
            padding: if is_touch { Dp::ZERO } else { ALERT_PADDING },
            focus: true,
        },
        RenderSlot::new(move || {
            alert_body(title.clone(), actions.clone(), dismiss, extras.clone())
                .message_optional(message.clone());
        }),
        escape,
    );
}

#[tessera]
fn alert_body(
    title: String,
    actions: Vec<AlertAction>,
    dismiss: Callback,
    extras: AlertExtras,
    message: Option<String>,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let is_touch = idiom.is_touch();
    let title_color = theme.primary_label_color(idiom);
    let message_color = theme.secondary_label_color();
    let default = actions
        .iter()
        .rposition(|action| action.role != Some(ButtonRole::Cancel));
    if is_touch {
        column()
            .cross_axis_alignment(CrossAxisAlignment::Start)
            .modifier(
                Modifier::new()
                    .width(TOUCH_ALERT_WIDTH)
                    .semantics(SemanticsArgs {
                        role: Some(Role::AlertDialog),
                        label: Some(title.clone()),
                        description: message.clone(),
                        modal: true,
                        ..Default::default()
                    }),
            )
            .children(move || {
                let title = title.clone();
                let message = message.clone();
                let extras = extras.clone();
                let actions = actions.clone();
                column()
                    .cross_axis_alignment(CrossAxisAlignment::Start)
                    .modifier(Modifier::new().fill_max_width().padding(Padding {
                        left: Dp(30.0),
                        right: Dp(30.0),
                        top: Dp(22.0),
                        bottom: Dp(8.0),
                    }))
                    .children(move || {
                        if extras.icon.is_some() || extras.critical {
                            alert_icon(extras.critical, theme).icon_optional(extras.icon);
                            spacer().modifier(Modifier::new().height(Dp(12.0)));
                        }
                        text(title.clone())
                            .style(TextStyle::headline())
                            .color(title_color);
                        if let Some(message) = message.clone() {
                            spacer().modifier(Modifier::new().height(Dp(8.0)));
                            text(message)
                                .style(TextStyle::subheadline())
                                .color(message_color);
                        }
                        if let Some(suppression) = extras.suppression.clone() {
                            spacer().modifier(Modifier::new().height(Dp(14.0)));
                            let checkbox = toggle(suppression.suppressed)
                                .style(ToggleStyle::Checkbox)
                                .label(suppression.title);
                            if let Some(on_change) = suppression.on_change {
                                checkbox.on_value_change_shared(on_change);
                            }
                        }
                    });
                boxed()
                    .modifier(Modifier::new().fill_max_width().padding_all(Dp(16.0)))
                    .children(move || {
                        touch_alert_buttons(actions.clone(), dismiss, theme, idiom);
                    });
            });
        return;
    }
    column()
        .cross_axis_alignment(CrossAxisAlignment::Center)
        .modifier(
            Modifier::new()
                .width(ALERT_INNER_WIDTH)
                .semantics(SemanticsArgs {
                    role: Some(Role::AlertDialog),
                    label: Some(title.clone()),
                    description: message.clone(),
                    modal: true,
                    ..Default::default()
                }),
        )
        .children(move || {
            if extras.icon.is_some() || extras.critical {
                alert_icon(extras.critical, theme).icon_optional(extras.icon);
                spacer().modifier(Modifier::new().height(Dp(12.0)));
            }
            text(title.clone())
                .style(TextStyle::headline())
                .color(title_color);
            if let Some(message) = message.clone() {
                spacer().modifier(Modifier::new().height(Dp(6.0)));
                text(message)
                    .style(TextStyle::footnote())
                    .color(message_color);
            }
            if let Some(suppression) = extras.suppression.clone() {
                spacer().modifier(Modifier::new().height(Dp(14.0)));
                let checkbox = toggle(suppression.suppressed)
                    .style(ToggleStyle::Checkbox)
                    .label(suppression.title);
                if let Some(on_change) = suppression.on_change {
                    checkbox.on_value_change_shared(on_change);
                }
            }
            spacer().modifier(Modifier::new().height(Dp(18.0)));
            let actions = actions.clone();
            button_scope().child(move |scope| {
                alert_buttons(actions.clone(), dismiss, scope).default_optional(default);
            });
        });
}

#[tessera]
fn alert_icon(critical: bool, theme: CupertinoTheme, icon: Option<RenderSlot>) {
    let has_icon = icon.is_some();
    boxed().alignment(Alignment::BottomEnd).children(move || {
        if let Some(icon) = icon {
            icon.render();
        }
        if critical {
            caution_badge(has_icon, theme.system_yellow());
        }
    });
}

#[derive(Clone, Copy, PartialEq)]
struct CautionTriangleDraw {
    yellow: Color,
    compact: bool,
}

impl DrawModifierNode for CautionTriangleDraw {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        {
            let mut metadata = context.render_input.metadata_mut();
            let fragment = metadata.fragment_mut();
            if let Some(data) = caution_triangle_vector() {
                fragment.push_draw_command(ImageVectorCommand {
                    data,
                    tint: self.yellow,
                    tint_mode: VectorTintMode::Solid,
                    rotation: 0.0,
                });
            }
            let dark_ink = Color::BLACK.with_alpha(0.88);
            let (stem_insets, stem_radius, dot_insets, dot_radius) = if self.compact {
                (
                    [Dp(3.9), Dp(6.8), Dp(5.2), Dp(6.8)],
                    Dp(0.7),
                    [Dp(9.8), Dp(6.7), Dp(2.1), Dp(6.7)],
                    Dp(0.8),
                )
            } else {
                (
                    [Dp(9.5), Dp(17.4), Dp(13.0), Dp(17.4)],
                    Dp(1.6),
                    [Dp(24.0), Dp(17.2), Dp(6.4), Dp(17.2)],
                    Dp(1.8),
                )
            };
            fragment.push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: dark_ink,
                radii: [stem_radius; 2],
                insets: stem_insets,
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: None,
                gradient: None,
            });
            fragment.push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: false,
                path: None,
                color: dark_ink,
                radii: [dot_radius; 2],
                insets: dot_insets,
                clip_radius: None,
                line: None,
                edge_smoothness: 1.0,
                stroke: None,
                gradient: None,
            });
        }
        content.draw(context.render_input);
    }
}

#[tessera]
fn caution_badge(compact: bool, yellow: Color) {
    if compact {
        boxed()
            .alignment(Alignment::Center)
            .modifier(
                Modifier::new()
                    .size(Dp(22.0), Dp(22.0))
                    .background_with_shape(srgb(0x24, 0x24, 0x26), Shape::Ellipse)
                    .clear_and_set_semantics(SemanticsArgs {
                        hidden: true,
                        ..Default::default()
                    }),
            )
            .children(move || {
                layout(Stack).modifier(Modifier::new().size(Dp(15.0), Dp(13.6)).push_draw(
                    CautionTriangleDraw {
                        yellow,
                        compact: true,
                    },
                ));
            });
        return;
    }
    layout(Stack).modifier(
        Modifier::new()
            .size(Dp(38.0), Dp(34.0))
            .push_draw(CautionTriangleDraw {
                yellow,
                compact: false,
            })
            .clear_and_set_semantics(SemanticsArgs {
                hidden: true,
                ..Default::default()
            }),
    );
}

#[tessera]
fn alert_action_button(
    action: AlertAction,
    is_default: bool,
    dismiss: Callback,
    scope: ButtonScope,
) {
    let callback = action.action;
    button(action.title)
        .role_optional(action.role)
        .style(if is_default {
            ButtonStyle::BorderedProminent
        } else {
            ButtonStyle::Bordered
        })
        .control_size(ControlSize::Large)
        .default_action(is_default)
        .scope(scope)
        .modifier(Modifier::new().fill_max_width())
        .on_click(move || {
            callback.call();
            dismiss.call();
        });
}

#[tessera]
fn touch_alert_pill_button(
    action: AlertAction,
    weight: u16,
    dismiss: Callback,
    theme: CupertinoTheme,
    idiom: CupertinoIdiom,
) {
    let focus_requester = remember(FocusRequester::new).get();
    let interaction = remember(InteractionState::new);
    let pressed = interaction.with(InteractionState::is_pressed);
    let press_motion = remember(|| Eased::new(if pressed { 1.0 } else { 0.0 }, ROW_PRESS_FADE));
    launch(
        pressed,
        animate_to(press_motion, if pressed { 1.0 } else { 0.0 }),
    );
    let press_t = press_motion.with(Eased::value);
    let base_fill = theme.secondary_system_fill();
    let fill = if press_t > 0.0 {
        super::motion::mix(base_fill, theme.system_fill(), press_t)
    } else {
        base_fill
    };
    let ink = if action.role == Some(ButtonRole::Destructive) {
        theme.system_red()
    } else {
        theme.primary_label_color(idiom)
    };
    let callback = action.action;
    let label = action.title;
    let click = Callback::new(move || {
        callback.call();
        dismiss.call();
    });
    boxed()
        .alignment(Alignment::Center)
        .modifier(
            Modifier::new()
                .fill_max_width()
                .height(TOUCH_ALERT_BUTTON_HEIGHT)
                .background_with_shape(fill, Shape::CAPSULE)
                .clickable(ClickableArgs {
                    on_click: click,
                    role: Some(Role::Button),
                    label: Some(label.clone()),
                    focus_requester: Some(focus_requester),
                    interaction_state: Some(interaction),
                    ..Default::default()
                }),
        )
        .children(move || {
            text(label.clone())
                .single_line(true)
                .style(TextStyle::body().with_weight(weight))
                .color(ink)
                .modifier(Modifier::new().clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }));
        });
}

#[tessera]
fn touch_alert_buttons(
    actions: Vec<AlertAction>,
    dismiss: Callback,
    theme: CupertinoTheme,
    idiom: CupertinoIdiom,
) {
    if actions.len() == 2 {
        let indices = if actions[1].role == Some(ButtonRole::Cancel)
            && actions[0].role != Some(ButtonRole::Cancel)
        {
            [1usize, 0usize]
        } else {
            [0usize, 1usize]
        };
        let leading_action = actions[indices[0]].clone();
        let trailing_action = actions[indices[1]].clone();
        row()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                let leading_action = leading_action.clone();
                let trailing_action = trailing_action.clone();
                boxed()
                    .modifier(Modifier::new().weight(1.0))
                    .children(move || {
                        touch_alert_pill_button(leading_action.clone(), 600, dismiss, theme, idiom);
                    });
                spacer().modifier(Modifier::new().width(Dp(8.0)));
                boxed()
                    .modifier(Modifier::new().weight(1.0))
                    .children(move || {
                        touch_alert_pill_button(
                            trailing_action.clone(),
                            600,
                            dismiss,
                            theme,
                            idiom,
                        );
                    });
            });
        return;
    }

    column()
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            for (index, action) in actions.iter().cloned().enumerate() {
                if index > 0 {
                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                }
                touch_alert_pill_button(action, 600, dismiss, theme, idiom);
            }
        });
}

#[tessera]
fn alert_buttons(
    actions: Vec<AlertAction>,
    dismiss: Callback,
    scope: ButtonScope,
    default: Option<usize>,
) {
    if actions.len() == 2 {
        let indices = if actions[1].role == Some(ButtonRole::Cancel)
            && actions[0].role != Some(ButtonRole::Cancel)
        {
            [1usize, 0usize]
        } else {
            [0usize, 1usize]
        };
        let leading_index = indices[0];
        let trailing_index = indices[1];
        let leading_action = actions[leading_index].clone();
        let trailing_action = actions[trailing_index].clone();
        row()
            .cross_axis_alignment(CrossAxisAlignment::Center)
            .modifier(Modifier::new().fill_max_width())
            .children(move || {
                let leading_action = leading_action.clone();
                let trailing_action = trailing_action.clone();
                boxed()
                    .modifier(Modifier::new().weight(1.0))
                    .children(move || {
                        alert_action_button(
                            leading_action.clone(),
                            Some(leading_index) == default,
                            dismiss,
                            scope,
                        );
                    });
                spacer().modifier(Modifier::new().width(Dp(8.0)));
                boxed()
                    .modifier(Modifier::new().weight(1.0))
                    .children(move || {
                        alert_action_button(
                            trailing_action.clone(),
                            Some(trailing_index) == default,
                            dismiss,
                            scope,
                        );
                    });
            });
        return;
    }

    column()
        .modifier(Modifier::new().fill_max_width())
        .children(move || {
            for (index, action) in actions.iter().cloned().enumerate() {
                if index > 0 {
                    spacer().modifier(Modifier::new().height(Dp(8.0)));
                }
                alert_action_button(action, Some(index) == default, dismiss, scope);
            }
        });
}

/// # confirmation_dialog
///
/// Asks people to confirm an action, presenting a bottom action sheet with a separate Cancel
/// capsule on touch idioms and a centered confirmation dialog on desktop.
///
/// ## Usage
///
/// Confirm deleting, discarding, or replacing content before it happens.
///
/// ## Parameters
///
/// - `title`, `is_presented` — the dialog's title and whether it shows.
/// - `message` — optional explanation below the title.
/// - `actions` — the confirming buttons; a `Cancel` button is added automatically if omitted.
/// - `on_dismiss` — called after any action closes the dialog, including Cancel and Escape.
/// - `icon`, `severity`, `suppressed`, `on_suppressed_change`, `suppression_title` — as for
///   [`alert`].
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     button::ButtonRole,
///     presentations::{AlertAction, confirmation_dialog},
/// };
/// use tessera_ui::{Callback, remember, tessera};
///
/// #[tessera]
/// fn discard_prompt() {
///     let shown = remember(|| true);
///     confirmation_dialog("Discard changes?", shown.get())
///         .actions(vec![
///             AlertAction::new("Discard", Callback::new(move || shown.set(false)))
///                 .role(ButtonRole::Destructive),
///         ])
///         .on_dismiss(move || shown.set(false));
/// }
/// ```
#[tessera]
pub fn confirmation_dialog(
    #[prop(into)] title: String,
    is_presented: bool,
    #[prop(into)] message: Option<String>,
    actions: Option<Vec<AlertAction>>,
    on_dismiss: Option<Callback>,
    icon: Option<RenderSlot>,
    severity: Option<DialogSeverity>,
    suppressed: Option<bool>,
    on_suppressed_change: Option<CallbackWith<bool>>,
    #[prop(into)] suppression_title: Option<String>,
) {
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let mut actions = actions.unwrap_or_default();
    if !actions
        .iter()
        .any(|action| action.role == Some(ButtonRole::Cancel))
    {
        actions.push(
            AlertAction::new(I18N.text("cupertino-cancel"), Callback::noop())
                .role(ButtonRole::Cancel),
        );
    }

    if !idiom.is_touch() {
        let dialog = alert(title, is_presented)
            .message_optional(message)
            .actions(actions)
            .on_dismiss_optional(on_dismiss)
            .severity_optional(severity)
            .suppressed_optional(suppressed)
            .suppression_title_optional(suppression_title);
        if let Some(icon) = icon {
            dialog.icon_shared(icon);
        }
        if let Some(on_change) = on_suppressed_change {
            dialog.on_suppressed_change_shared(on_change);
        }
        return;
    }

    let suppression_label =
        suppression_title.unwrap_or_else(|| I18N.text("cupertino-dont-ask-again"));
    let extras = AlertExtras {
        icon,
        critical: severity == Some(DialogSeverity::Critical),
        suppression: suppressed.map(|is_suppressed| Suppression {
            title: suppression_label,
            suppressed: is_suppressed,
            on_change: on_suppressed_change,
        }),
    };
    let dismiss = on_dismiss.unwrap_or_else(Callback::noop);
    let mounted = remember(|| is_presented);
    let animate_entry = remember(|| !is_presented);
    if is_presented && !mounted.get() {
        mounted.set(true);
    } else if !is_presented && !animate_entry.get() {
        animate_entry.set(true);
    }
    if is_presented || mounted.get() {
        presented_touch_action_sheet(
            is_presented,
            mounted,
            animate_entry.get(),
            title,
            actions,
            extras,
            dismiss,
        )
        .message_optional(message);
    }
}

#[tessera]
fn presented_touch_action_sheet(
    open: bool,
    mounted: State<bool>,
    animate_entry: bool,
    title: String,
    message: Option<String>,
    actions: Vec<AlertAction>,
    extras: AlertExtras,
    dismiss: Callback,
) {
    let closing = !open;
    let initial = if !animate_entry && open { 1.0 } else { 0.0 };
    let open_motion = remember(|| {
        SpringMotion::new(Animatable::spring(
            initial,
            TOUCH_ACTION_SHEET_SPRING.0,
            TOUCH_ACTION_SHEET_SPRING.1,
        ))
    });
    let close_motion = remember(|| Eased::new(1.0, TOUCH_ACTION_SHEET_CLOSE_FADE));
    launch(closing, async move {
        if closing {
            let current = open_motion.with(SpringMotion::value).clamp(0.0, 1.0);
            close_motion.set(Eased::new(current, TOUCH_ACTION_SHEET_CLOSE_FADE));
            animate_to(close_motion, 0.0).await;
            if mounted.is_alive() {
                mounted.set(false);
            }
        } else {
            close_motion.set(Eased::new(1.0, TOUCH_ACTION_SHEET_CLOSE_FADE));
            animate_to(open_motion, 1.0).await;
        }
    });
    let visibility = if closing {
        close_motion.with(Eased::value).clamp(0.0, 1.0)
    } else {
        open_motion.with(SpringMotion::value).clamp(0.0, 1.0)
    };
    let slide = Dp(TOUCH_ACTION_SHEET_SLIDE * f64::from(1.0 - visibility));
    let alpha = if closing {
        visibility.clamp(0.0, 1.0)
    } else {
        (visibility * 2.5).clamp(0.0, 1.0)
    };
    let scope = remember(FocusScopeNode::new).get();
    let entered = remember(|| false);
    if !open {
        if entered.get() {
            entered.set(false);
        }
    } else if !entered.get() {
        entered.set(true);
        focus::defer_keyboard_until_layout();
        scope.request_focus();
    }

    let cancel_action = actions
        .iter()
        .find(|action| action.role == Some(ButtonRole::Cancel))
        .cloned()
        .unwrap_or_else(|| {
            AlertAction::new(I18N.text("cupertino-cancel"), Callback::noop())
                .role(ButtonRole::Cancel)
        });
    let cancel_callback = cancel_action.action;
    let escape = Callback::new(move || {
        cancel_callback.call();
        dismiss.call();
    });

    let mut primary_actions = Vec::with_capacity(actions.len());
    for action in &actions {
        if action.role != Some(ButtonRole::Cancel) {
            primary_actions.push(action.clone());
        }
    }

    let mut modifier = Modifier::new().offset(Dp::ZERO, slide).alpha(alpha);
    if closing {
        modifier = modifier.clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        });
    }

    let dark = use_context::<CupertinoTheme>()
        .is_some_and(|theme| theme.get().appearance == Appearance::Dark);
    let scrim_alpha = if dark { 0.40 } else { 0.22 } * visibility;
    if open {
        modal_scrim(scrim_alpha);
    }

    popup(SurfacePositionPolicy {
        anchor: FloatRect::ZERO,
        placement: PopupPlacement::Center,
    })
    .modal(false)
    .interactive(open)
    .dismiss_on_outside_press(open)
    .dismiss_on_escape(open)
    .dismiss_on_back(open)
    .on_dismiss_request(escape)
    .modifier(modifier)
    .child(move || {
        touch_action_sheet_body(
            title.clone(),
            primary_actions.clone(),
            cancel_action.clone(),
            extras.clone(),
            dismiss,
            scope,
        )
        .message_optional(message.clone());
    });
}

#[tessera]
fn touch_action_sheet_body(
    title: String,
    message: Option<String>,
    primary_actions: Vec<AlertAction>,
    cancel_action: AlertAction,
    extras: AlertExtras,
    dismiss: Callback,
    scope: FocusScopeNode,
) {
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let idiom = use_context::<CupertinoIdiom>()
        .map(|idiom| idiom.get())
        .unwrap_or_default();
    let dark = theme.appearance == Appearance::Dark;
    let treatment = super::glass::resolve_glass_treatment(
        use_context::<super::theme::LiquidGlassPreference>().map(|pref| pref.get()),
    );
    let title_color = theme.primary_label_color(idiom);
    let secondary_color = theme.secondary_label_color();

    column()
        .cross_axis_alignment(CrossAxisAlignment::Start)
        .modifier(
            Modifier::new()
                .width(TOUCH_ALERT_WIDTH)
                .focus_scope(Some(scope))
                .push_draw(CardSurfaceDraw {
                    radius: TOUCH_ALERT_RADIUS,
                    dark,
                    treatment,
                })
                .semantics(SemanticsArgs {
                    role: Some(Role::AlertDialog),
                    label: Some(title.clone()),
                    description: message.clone(),
                    modal: true,
                    ..Default::default()
                }),
        )
        .children(move || {
            let title = title.clone();
            let message = message.clone();
            let primary_actions = primary_actions.clone();
            let cancel_action = cancel_action.clone();
            let extras = extras.clone();
            column()
                .cross_axis_alignment(CrossAxisAlignment::Start)
                .modifier(Modifier::new().fill_max_width().padding(Padding {
                    left: Dp(30.0),
                    right: Dp(30.0),
                    top: Dp(22.0),
                    bottom: Dp(4.0),
                }))
                .children(move || {
                    if extras.icon.is_some() || extras.critical {
                        alert_icon(extras.critical, theme).icon_optional(extras.icon);
                        spacer().modifier(Modifier::new().height(Dp(8.0)));
                    }
                    text(title.clone())
                        .style(TextStyle::headline())
                        .color(title_color);
                    if let Some(msg) = message.clone() {
                        spacer().modifier(Modifier::new().height(Dp(8.0)));
                        text(msg)
                            .style(TextStyle::subheadline())
                            .color(secondary_color);
                    }
                    if let Some(suppression) = extras.suppression.clone() {
                        spacer().modifier(Modifier::new().height(Dp(10.0)));
                        let checkbox = toggle(suppression.suppressed)
                            .style(ToggleStyle::Checkbox)
                            .label(suppression.title);
                        if let Some(on_change) = suppression.on_change {
                            checkbox.on_value_change_shared(on_change);
                        }
                    }
                });
            column()
                .modifier(Modifier::new().fill_max_width().padding_all(Dp(16.0)))
                .children(move || {
                    for (index, action) in primary_actions.iter().cloned().enumerate() {
                        if index > 0 {
                            spacer().modifier(Modifier::new().height(Dp(8.0)));
                        }
                        touch_alert_pill_button(action, 500, dismiss, theme, idiom);
                    }
                    if !primary_actions.is_empty() {
                        spacer().modifier(Modifier::new().height(Dp(8.0)));
                    }
                    touch_alert_pill_button(cancel_action.clone(), 600, dismiss, theme, idiom);
                });
        });
}

/// Preferred height detent for a presented [`sheet`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SheetDetent {
    /// Sizes the sheet naturally to fit its content.
    #[default]
    Automatic,
    /// Medium half-height presentation detent.
    Medium,
    /// Large tall presentation detent.
    Large,
}

fn sheet_detent_ratio(detent: SheetDetent) -> f32 {
    match detent {
        SheetDetent::Automatic => 0.0,
        SheetDetent::Medium => 0.527,
        SheetDetent::Large => 0.88,
    }
}

#[derive(Clone, Copy, PartialEq)]
struct SheetDetentLayout {
    detent_ratio: f32,
    touch: bool,
    padding: Dp,
    sys_top: Dp,
}

impl LayoutPolicy for SheetDetentLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let pad_px = Px::from(self.padding) * 2;
        let width = if self.touch {
            let outer_margin = Px::from(TOUCH_SHEET_OUTER_MARGIN) * 2;
            parent
                .width
                .resolve_max()
                .map(|max_w| (max_w - outer_margin - pad_px).max(Px::ZERO))
                .unwrap_or(Px::from(Dp(360.0)))
        } else {
            parent
                .width
                .resolve_max()
                .map(|max_w| Px::from(Dp(400.0)).min(max_w))
                .unwrap_or(Px::from(Dp(400.0)))
        };

        let ratio = self.detent_ratio.clamp(0.0, 1.0);
        let max_avail_h = parent.height.resolve_max().map(|avail| {
            if self.touch {
                (avail - Px::from(Dp(self.sys_top.0 + 10.0))).max(Px::ZERO)
            } else {
                avail
            }
        });
        let target_min_h = if ratio <= 0.0 {
            Px::ZERO
        } else {
            match parent.height.resolve_max() {
                Some(avail) => {
                    let full = avail + pad_px;
                    let max_h = max_avail_h.unwrap_or(avail);
                    (Px((full.to_f32() * ratio).round() as i32) - pad_px).clamp(Px::ZERO, max_h)
                }
                None => {
                    let height_dp = if ratio <= 0.527 {
                        220.0 * (f64::from(ratio) / 0.527)
                    } else {
                        220.0 + (420.0 - 220.0) * (f64::from(ratio) - 0.527) / (0.88 - 0.527)
                    };
                    Px::from(Dp(height_dp))
                }
            }
        };

        let height_constraint = if ratio > 0.0 && max_avail_h.is_some() {
            AxisConstraint::exact(target_min_h)
        } else {
            AxisConstraint::new(target_min_h, max_avail_h)
        };
        let child_constraint = Constraint::new(AxisConstraint::exact(width), height_constraint);
        let mut content_h = target_min_h;
        let children = scope.children();
        if let Some(&child) = children.first() {
            content_h = child
                .measure(scope, &child_constraint)?
                .size()
                .height
                .max(target_min_h);
        }
        let mut result = LayoutResult::new(ComputedData {
            width,
            height: content_h,
        });
        if let Some(&child) = children.first() {
            result.place_child(child, PxPosition::ZERO);
        }
        Ok(result)
    }
}

/// # sheet
///
/// Shows a modal task in a top sheet on desktop or a bottom detent sheet with a grabber handle on
/// touch idioms.
///
/// ## Usage
///
/// Collect information for a focused task, such as saving, creating, or exporting, before
/// returning to the underlying view.
///
/// ## Parameters
///
/// - `is_presented`, `on_dismiss` — whether the sheet shows, and the request to close it on
///   Escape; outside clicks leave modal sheets open.
/// - `detent` — preferred sheet height detent; defaults to [`SheetDetent::Automatic`].
/// - `show_grabber` — whether to show the `36 × 5` dp top capsule grabber; defaults to `true` on
///   touch idioms and `false` on desktop.
/// - `title` — optional sheet header title separated from content by a divider.
/// - `header` — optional custom header bar slot rendered above the sheet divider.
/// - `content` — the sheet's main content.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     button::button,
///     presentations::{SheetDetent, sheet},
///     text::text,
/// };
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn export_sheet() {
///     let shown = remember(|| true);
///     sheet(shown.get())
///         .title("Export Profile")
///         .detent(SheetDetent::Medium)
///         .show_grabber(true)
///         .on_dismiss(move || shown.set(false))
///         .content(move || {
///             text("Export as PDF");
///             button("Done").on_click(move || shown.set(false));
///         });
/// }
/// ```
#[tessera]
pub fn sheet(
    is_presented: bool,
    on_dismiss: Option<Callback>,
    detent: Option<SheetDetent>,
    show_grabber: Option<bool>,
    #[prop(into)] title: Option<String>,
    header: Option<RenderSlot>,
    content: Option<RenderSlot>,
) {
    let idiom = match use_context::<CupertinoIdiom>() {
        Some(idiom) => idiom.get(),
        None => CupertinoIdiom::default(),
    };
    let touch = idiom.is_touch();
    let grabber = show_grabber.unwrap_or(touch);
    let resolved_detent = detent.unwrap_or_default();
    let padding = if touch {
        Dp::ZERO
    } else if grabber {
        Dp(16.0)
    } else {
        Dp(20.0)
    };
    let content_slot = match content {
        Some(slot) => slot,
        None => RenderSlot::empty(),
    };
    present_surface(
        is_presented,
        FloatRect::ZERO,
        SurfaceStyle {
            placement: if touch {
                PopupPlacement::BottomCenterInset(TOUCH_SHEET_OUTER_MARGIN)
            } else {
                PopupPlacement::TopCenter
            },
            modal: true,
            radius: if touch { TOUCH_SHEET_RADIUS } else { Dp(16.0) },
            padding,
            focus: true,
        },
        RenderSlot::new(move || {
            let body = sheet_body(content_slot, resolved_detent, touch, padding, grabber)
                .title_optional(title.clone());
            if let Some(header) = header {
                body.header_shared(header);
            }
        }),
        on_dismiss.unwrap_or_else(Callback::noop),
    );
}

#[tessera]
fn sheet_body(
    content: RenderSlot,
    detent: SheetDetent,
    touch: bool,
    padding: Dp,
    grabber: bool,
    title: Option<String>,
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
    let target_ratio = sheet_detent_ratio(detent);
    let ratio_motion = remember(|| SpringMotion::new(Animatable::spring(target_ratio, 22.0, 0.86)));
    launch(
        target_ratio.to_bits(),
        animate_to(ratio_motion, target_ratio),
    );
    let detent_ratio = ratio_motion.with(SpringMotion::value);
    let grabber_color = theme.tertiary_label_color();
    let title_color = theme.primary_label_color(idiom);
    let sys_top = WindowInsets::SystemBars.get().top;
    layout(SheetDetentLayout {
        detent_ratio,
        touch,
        padding,
        sys_top,
    })
    .modifier(
        Modifier::new()
            .consume_window_insets(WindowInsets::Fixed(Insets::top(sys_top)))
            .semantics(SemanticsArgs {
                role: Some(Role::Dialog),
                label: title.clone(),
                modal: true,
                ..Default::default()
            }),
    )
    .child(move || {
        let title = title.clone();
        column()
            .modifier(Modifier::new().fill_max_width().padding(if touch {
                Padding {
                    left: Dp::ZERO,
                    right: Dp::ZERO,
                    top: Dp(6.0),
                    bottom: Dp(16.0),
                }
            } else {
                Padding::default()
            }))
            .children(move || {
                if grabber {
                    sheet_grabber(grabber_color);
                    spacer().modifier(Modifier::new().height(Dp(if touch { 14.0 } else { 10.0 })));
                }
                if let Some(header_slot) = header {
                    if touch {
                        boxed()
                            .modifier(
                                Modifier::new()
                                    .fill_max_width()
                                    .padding_symmetric(Dp(20.0), Dp::ZERO),
                            )
                            .children_shared(header_slot);
                    } else {
                        header_slot.render();
                    }
                    spacer().modifier(Modifier::new().height(Dp(12.0)));
                    if !touch {
                        divider();
                        spacer().modifier(Modifier::new().height(Dp(12.0)));
                    }
                } else if let Some(title_text) = title.clone() {
                    let title_modifier = if touch {
                        Modifier::new()
                            .fill_max_width()
                            .padding_symmetric(Dp(20.0), Dp::ZERO)
                    } else {
                        Modifier::new().fill_max_width()
                    };
                    boxed()
                        .alignment(Alignment::Center)
                        .modifier(title_modifier)
                        .children(move || {
                            text(title_text.clone())
                                .single_line(true)
                                .style(TextStyle::headline())
                                .color(title_color)
                                .modifier(Modifier::new().semantics(SemanticsArgs {
                                    role: Some(Role::Heading),
                                    ..Default::default()
                                }));
                        });
                    spacer().modifier(Modifier::new().height(Dp(12.0)));
                    if !touch {
                        divider();
                        spacer().modifier(Modifier::new().height(Dp(12.0)));
                    }
                }
                content.render();
            });
    });
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SheetGrabberLayout;

impl LayoutPolicy for SheetGrabberLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let pill_w = Px::from(Dp(36.0));
        let pill_h = Px::from(Dp(5.0));
        let width = parent
            .width
            .resolve_max()
            .unwrap_or_else(|| parent.width.clamp(pill_w));
        let height = parent.height.clamp(pill_h);
        let mut result = LayoutResult::new(ComputedData { width, height });
        if let Some(&pill) = scope.children().first() {
            let w = pill_w.min(width);
            let h = pill_h.min(height);
            pill.measure(
                scope,
                &Constraint::new(AxisConstraint::exact(w), AxisConstraint::exact(h)),
            )?;
            result.place_child(pill, PxPosition::new((width - w) / 2, (height - h) / 2));
        }
        Ok(result)
    }
}

#[tessera]
fn sheet_grabber(color: Color) {
    layout(SheetGrabberLayout).child(move || {
        spacer().modifier(Modifier::new().background_with_shape(color, Shape::CAPSULE));
    });
}

#[derive(Clone, Copy, PartialEq)]
struct InspectorLayout {
    fraction: f32,
    width: Dp,
}

impl LayoutPolicy for InspectorLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let parent = *scope.parent_constraint().as_ref();
        let width = parent.width.resolve_max().unwrap_or(Px::from(Dp(600.0)));
        let height = parent.height.resolve_max().unwrap_or(Px::from(Dp(400.0)));
        let full = Px::from(self.width);
        let shown = Px((full.to_f32() * self.fraction).round() as i32).min(width);
        let children = scope.children();
        let mut result = LayoutResult::new(ComputedData { width, height });
        if let Some(content) = children.first() {
            content.measure(
                scope,
                &Constraint::new(
                    AxisConstraint::exact(width - shown),
                    AxisConstraint::exact(height),
                ),
            )?;
            result.place_child(*content, PxPosition::ZERO);
        }
        if let Some(inspector) = children.get(1) {
            inspector.measure(
                scope,
                &Constraint::new(AxisConstraint::exact(full), AxisConstraint::exact(height)),
            )?;
            result.place_child(*inspector, PxPosition::new(width - shown, Px::ZERO));
        }
        Ok(result)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct InspectorLeadingBorder(Color);

impl DrawModifierNode for InspectorLeadingBorder {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        content.draw(context.render_input);
        let mut metadata = context.render_input.metadata_mut();
        let Some(size) = metadata.computed_data() else {
            return;
        };
        let width_dp = Dp::from_pixels_f32(size.width.to_f32()).0;
        if width_dp <= 1.0 {
            return;
        }
        metadata
            .fragment_mut()
            .push_draw_command(PerceptualFillCommand {
                outline_width: Dp::ZERO,
                snap_to_pixels: true,
                path: None,
                color: self.0,
                radii: [Dp::ZERO; 2],
                insets: [Dp::ZERO, Dp(width_dp - 1.0), Dp::ZERO, Dp::ZERO],
                clip_radius: None,
                edge_smoothness: 1.0,
                stroke: None,
                line: Some(PerceptualLine {
                    vertical: true,
                    width: Dp(1.0),
                    offset: Dp::ZERO,
                }),
                gradient: None,
            });
    }
}

/// # inspector
///
/// Shows an inspector column at the trailing edge of its content while presented.
///
/// ## Usage
///
/// Show and edit the properties of the current selection beside the main content.
///
/// ## Parameters
///
/// - `is_presented` — whether the inspector shows; it slides in and out.
/// - `inspector_width` — optional inspector column width, clamped to `240.0..=320.0` dp; defaults
///   to `260.0` dp.
/// - `content` — the inspector's content.
/// - `child` — the main content, which narrows to make room.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{presentations::inspector, text::text};
/// use tessera_ui::{Dp, tessera};
///
/// #[tessera]
/// fn document_inspector() {
///     inspector(true)
///         .inspector_width(Dp(280.0))
///         .content(|| {
///             text("Font: SF Pro");
///         })
///         .child(|| {
///             text("Document");
///         });
/// }
/// ```
#[tessera]
pub fn inspector(
    is_presented: bool,
    inspector_width: Option<Dp>,
    content: Option<RenderSlot>,
    child: Option<RenderSlot>,
) {
    let target = if is_presented { 1.0 } else { 0.0 };
    let shown = remember(|| {
        SpringMotion::new(Animatable::spring(
            target,
            INSPECTOR_SPRING.0,
            INSPECTOR_SPRING.1,
        ))
    });
    launch(is_presented, animate_to(shown, target));
    let fraction = shown.with(SpringMotion::value).clamp(0.0, 1.0);
    let theme = match use_context::<CupertinoTheme>() {
        Some(theme) => theme.get(),
        None => CupertinoTheme::default(),
    };
    let resolved_width = Dp(inspector_width
        .unwrap_or(Dp(INSPECTOR_DEFAULT_WIDTH))
        .0
        .clamp(INSPECTOR_MIN_WIDTH, INSPECTOR_MAX_WIDTH));
    let child_slot = match child {
        Some(slot) => slot,
        None => RenderSlot::empty(),
    };
    let content_slot = match content {
        Some(slot) => slot,
        None => RenderSlot::empty(),
    };
    layout(InspectorLayout {
        fraction,
        width: resolved_width,
    })
    .modifier(Modifier::new().clip_to_bounds())
    .child(move || {
        inspector_pane(child_slot);
        if fraction > 0.0 {
            inspector_panel(content_slot, theme);
        }
    });
}

#[tessera]
fn inspector_pane(content: RenderSlot) {
    layout(Stack).child(content);
}

#[tessera]
fn inspector_panel(content: RenderSlot, theme: CupertinoTheme) {
    let fill = match theme.appearance {
        Appearance::Light => srgb(0xF2, 0xF2, 0xF7),
        Appearance::Dark => srgb(0x14, 0x15, 0x18),
    };
    column()
        .main_axis_alignment(MainAxisAlignment::Start)
        .modifier(
            Modifier::new()
                .fill_max_size()
                .background(fill)
                .push_draw(InspectorLeadingBorder(theme.separator_color()))
                .padding_all(Dp(12.0))
                .semantics(SemanticsArgs {
                    role: Some(Role::Complementary),
                    ..Default::default()
                }),
        )
        .children_shared(content);
}
