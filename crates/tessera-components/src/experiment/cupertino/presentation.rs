//! Popup surface presentation and legacy host pass-through for Cupertino overlays.
//!
//! ## Usage
//!
//! Present menus, tooltips, popovers, alerts, and sheets above window content from the control
//! that owns them.

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    Callback, Color, CursorEventContent, Dp, DrawModifierContent, DrawModifierContext,
    DrawModifierNode, FloatRect, FocusScopeNode, Modifier, PointerEventPass, PointerInput,
    PointerInputModifierNode, PxPosition, RenderSlot, State, focus, key, launch,
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    popup::{PopupPositionInput, PopupPositionPolicy, WindowOrigin, popup},
    provide_context, remember, tessera, use_context, visual_layer,
};

use crate::{
    animation::{Animatable, SpringMotion, animate_to},
    column::column,
    modifier::ModifierExt as _,
    pipelines::shape::command::ShapeCommand,
    shape_def::{CONTINUOUS_G2_K_VALUE, ResolvedShape},
    spacer::spacer,
};

use super::{
    motion::Eased,
    theme::{Appearance, CupertinoIdiom, CupertinoTheme, cupertino_theme},
};

/// Duration of a popup fading in or out.
const POPUP_FADE: Duration = Duration::from_millis(180);
/// Distance a desktop top-centred sheet slides while appearing.
const SHEET_SLIDE: f64 = 56.0;
/// Distance a touch bottom-centred sheet slides while appearing.
const TOUCH_SHEET_SLIDE: f64 = 600.0;
/// Critically damped spring calibrated for touch bottom sheets.
const TOUCH_SHEET_SPRING: (f32, f32) = (24.0, 1.0);
/// Critically damped spring calibrated for desktop top sheets.
const TOP_SHEET_SPRING: (f32, f32) = (28.0, 1.0);
/// Critically damped alert spring calibrated from iOS/iPadOS 27 (`m=1, k=522.35, c=45.71`).
const ALERT_SPRING: (f32, f32) = (22.85, 1.0);
/// Initial alert scale factor on presentation calibrated from iOS/iPadOS 27 (`1.20 -> 1.0`).
const ALERT_INITIAL_SCALE: f32 = 1.20;

/// Where a popup appears relative to its anchor rectangle or available bounds.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PopupPlacement {
    /// Below the anchor, aligned to its leading edge.
    Below,
    /// Over the anchor, with the given offset, in physical pixels, from the popup's top to the
    /// row that should cover the anchor's vertical centre.
    Over(f32),
    /// With its top-leading corner at the anchor's origin.
    At,
    /// Centred in the available bounds.
    Center,
    /// Centred horizontally at the top of the available bounds.
    TopCenter,
    /// Centred horizontally at the bottom of the available bounds.
    BottomCenter,
    /// Centred horizontally at the bottom of the available bounds with an outer margin.
    BottomCenterInset(Dp),
}

/// Positions a Cupertino surface or menu popup in window coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SurfacePositionPolicy {
    pub anchor: FloatRect,
    pub placement: PopupPlacement,
}

impl PopupPositionPolicy for SurfacePositionPolicy {
    fn position(&self, input: &PopupPositionInput) -> PxPosition {
        let anchor = if self.anchor != FloatRect::ZERO {
            self.anchor
        } else {
            input.anchor.window_bounds()
        };
        let bounds = input.bounds;
        let popup_w = input.popup_size.width.to_f32();
        let popup_h = input.popup_size.height.to_f32();
        let (x, y) = match self.placement {
            PopupPlacement::Below => (anchor.x, anchor.y + anchor.height + Dp(2.0).to_pixels_f32()),
            PopupPlacement::Over(row) => (anchor.x, anchor.y + anchor.height * 0.5 - row),
            PopupPlacement::At => (anchor.x, anchor.y),
            PopupPlacement::Center => (
                bounds.x + (bounds.width - popup_w) * 0.5,
                bounds.y + (bounds.height - popup_h) * 0.5,
            ),
            PopupPlacement::TopCenter => (bounds.x + (bounds.width - popup_w) * 0.5, bounds.y),
            PopupPlacement::BottomCenter => (
                bounds.x + (bounds.width - popup_w) * 0.5,
                bounds.y + bounds.height - popup_h,
            ),
            PopupPlacement::BottomCenterInset(inset) => (
                bounds.x + (bounds.width - popup_w) * 0.5,
                bounds.y + bounds.height - popup_h - inset.to_pixels_f32(),
            ),
        };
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

/// A surface shown by a legacy host-registered presenting control.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Popup {
    /// Anchor in window coordinates.
    pub anchor: FloatRect,
    pub placement: PopupPlacement,
    pub content: RenderSlot,
    /// Closes the popup after an outside click or Escape.
    pub dismiss: Callback,
    /// Appearance of the presenting control.
    pub theme: CupertinoTheme,
    /// Whether outside clicks leave the popup open.
    pub modal: bool,
}

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq)]
struct Entry {
    key: u64,
    popup: Popup,
    closing: bool,
}

/// Legacy popup registry kept so existing callers of [`presentation_host`] continue to work.
#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Presentations {
    popups: State<Vec<Entry>>,
}

#[allow(dead_code)]
impl Presentations {
    /// Shows or updates the popup registered under `key`.
    pub(super) fn show(self, key: u64, popup: Popup) {
        let next = Entry {
            key,
            popup,
            closing: false,
        };
        let current = self
            .popups
            .with(|popups| popups.iter().find(|entry| entry.key == key).copied());
        if current == Some(next) {
            return;
        }
        self.popups.with_mut(|popups| {
            if let Some(entry) = popups.iter_mut().find(|entry| entry.key == key) {
                *entry = next;
            } else {
                popups.push(next);
            }
        });
    }

    /// Fades out the popup registered under `key`.
    pub(super) fn hide(self, key: u64) {
        if self.popups.is_alive()
            && self.popups.with(|popups| {
                popups
                    .iter()
                    .any(|entry| entry.key == key && !entry.closing)
            })
        {
            self.popups.with_mut(|popups| {
                for entry in popups.iter_mut().filter(|entry| entry.key == key) {
                    entry.closing = true;
                }
            });
        }
    }

    fn remove(self, key: u64) {
        if self.popups.is_alive()
            && self
                .popups
                .with(|popups| popups.iter().any(|entry| entry.key == key && entry.closing))
        {
            self.popups
                .with_mut(|popups| popups.retain(|entry| entry.key != key || !entry.closing));
        }
    }

    fn dismiss_all(self) {
        let dismiss: Vec<Callback> = self.popups.with(|popups| {
            popups
                .iter()
                .filter(|entry| !entry.closing && !entry.popup.modal)
                .map(|entry| entry.popup.dismiss)
                .collect()
        });
        for callback in dismiss.into_iter().rev() {
            callback.call();
        }
    }
}

/// A key identifying one presenting control.
#[allow(dead_code)]
pub(super) fn next_popup_key() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Removes a control's popup when the control leaves the tree.
#[allow(dead_code)]
pub(super) struct PopupLease {
    pub presentations: Presentations,
    pub key: u64,
}

impl Drop for PopupLease {
    fn drop(&mut self) {
        self.presentations.hide(self.key);
    }
}

#[allow(dead_code)]
struct DismissOnPress(Presentations);

impl PointerInputModifierNode for DismissOnPress {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        if input.pass != PointerEventPass::Main {
            return;
        }
        let mut pressed = false;
        for change in input.pointer_changes.iter_mut() {
            if change.is_consumed() {
                continue;
            }
            if matches!(change.content, CursorEventContent::Pressed(_)) {
                pressed = true;
            }
            change.consume();
        }
        if pressed {
            self.0.dismiss_all();
        }
    }
}

/// # presentation_host
///
/// Zero-node compatibility pass-through for Cupertino content.
///
/// ## Usage
///
/// Cupertino overlays render directly from their owning components via `tessera_ui::popup::popup` and
/// no longer require an enclosing `presentation_host`. Existing callers that wrap content in
/// `presentation_host` continue to render `child` directly without adding a wrapper layout node.
///
/// ## Parameters
///
/// - `child` — content rendered directly in place.
///
/// ## Examples
///
/// ```
/// use tessera_components::experiment::cupertino::{
///     menu::{menu, menu_item},
///     presentation::presentation_host,
/// };
/// use tessera_ui::tessera;
///
/// #[tessera]
/// fn file_bar() {
///     presentation_host().child(|| {
///         menu("File").content(|| {
///             menu_item("Open").on_click(|| {});
///         });
///     });
/// }
/// ```
#[tessera]
pub fn presentation_host(child: Option<RenderSlot>) {
    let popups = remember(Vec::<Entry>::new);
    let presentations = Presentations { popups };
    let shown = popups.get();
    let catcher = shown.iter().any(|entry| !entry.closing);
    provide_context(presentations, move || {
        if let Some(child) = child {
            child.render();
        }
        if catcher {
            legacy_dismiss_popup(presentations);
        }
        for entry in shown.iter().copied() {
            key(entry.key, move || {
                legacy_popup_layer(entry.popup, entry.closing, presentations, entry.key);
            });
        }
    });
}

#[allow(dead_code)]
#[tessera]
fn legacy_dismiss_popup(presentations: Presentations) {
    popup(WindowOrigin)
        .dismiss_on_outside_press(false)
        .dismiss_on_escape(false)
        .dismiss_on_back(false)
        .modifier(
            Modifier::new()
                .fill_max_size()
                .push_pointer_input(DismissOnPress(presentations)),
        );
}

#[allow(dead_code)]
#[tessera]
fn legacy_popup_layer(popup_item: Popup, closing: bool, presentations: Presentations, key: u64) {
    let target = if closing { 0.0 } else { 1.0 };
    let shown = remember(|| Eased::new(0.0, POPUP_FADE));
    launch(closing, async move {
        animate_to(shown, target).await;
        if closing {
            presentations.remove(key);
        }
    });
    let visibility = shown.with(Eased::value);
    let slide = match popup_item.placement {
        PopupPlacement::TopCenter => Dp(-SHEET_SLIDE * f64::from(1.0 - visibility)),
        PopupPlacement::BottomCenter => Dp(SHEET_SLIDE * f64::from(1.0 - visibility)),
        _ => Dp::ZERO,
    };
    let mut modifier = Modifier::new().offset(Dp::ZERO, slide).alpha(visibility);
    if closing {
        modifier = modifier.clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        });
    }
    popup(SurfacePositionPolicy {
        anchor: popup_item.anchor,
        placement: popup_item.placement,
    })
    .modal(!closing && popup_item.modal)
    .interactive(!closing)
    .dismiss_on_outside_press(false)
    .dismiss_on_escape(!closing)
    .dismiss_on_back(!closing)
    .on_dismiss_request(popup_item.dismiss)
    .modifier(modifier)
    .child(move || {
        cupertino_theme()
            .theme(popup_item.theme)
            .child_shared(popup_item.content);
    });
}

/// How a presented surface looks and behaves.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct SurfaceStyle {
    pub placement: PopupPlacement,
    pub modal: bool,
    pub radius: Dp,
    pub padding: Dp,
    /// Moves keyboard focus into the surface when it appears.
    pub focus: bool,
}

/// Shows `content` on a rounded surface while `open`, anchored to `anchor` in window
/// coordinates (or the enclosing layout node when `anchor` is [`FloatRect::ZERO`]).
#[tessera]
pub(super) fn present_surface(
    open: bool,
    anchor: FloatRect,
    style: SurfaceStyle,
    content: RenderSlot,
    dismiss: Callback,
) {
    let mounted = remember(|| open);
    let animate_entry = remember(|| !open);
    if open && !mounted.get() {
        mounted.set(true);
    } else if !open && !animate_entry.get() {
        animate_entry.set(true);
    }
    if open || mounted.get() {
        presented_surface(
            open,
            mounted,
            animate_entry.get(),
            anchor,
            style,
            content,
            dismiss,
        );
    }
}

/// Renders a full-window translucent modal scrim without intercepting outside presses.
#[tessera]
pub(super) fn modal_scrim(alpha: f32) {
    popup(WindowOrigin)
        .interactive(false)
        .dismiss_on_outside_press(false)
        .dismiss_on_escape(false)
        .dismiss_on_back(false)
        .modifier(
            Modifier::new()
                .fill_max_size()
                .background(Color::BLACK.with_alpha(alpha))
                .clear_and_set_semantics(SemanticsArgs {
                    hidden: true,
                    ..Default::default()
                }),
        )
        .child(|| {
            spacer().modifier(Modifier::new().fill_max_size());
        });
}

#[tessera]
fn presented_surface(
    open: bool,
    mounted: State<bool>,
    animate_entry: bool,
    anchor: FloatRect,
    style: SurfaceStyle,
    content: RenderSlot,
    dismiss: Callback,
) {
    let closing = !open;
    let target = if closing { 0.0 } else { 1.0 };
    let initial = if !animate_entry && open { 1.0 } else { 0.0 };
    let is_center = style.placement == PopupPlacement::Center;
    let is_bottom_sheet = matches!(
        style.placement,
        PopupPlacement::BottomCenter | PopupPlacement::BottomCenterInset(_)
    );
    let is_top_sheet = style.placement == PopupPlacement::TopCenter;
    let is_touch = use_context::<CupertinoIdiom>().is_some_and(|idiom| idiom.get().is_touch());
    let dark = use_context::<CupertinoTheme>()
        .is_some_and(|theme| theme.get().appearance == Appearance::Dark);
    let shown = remember(|| Eased::new(initial, POPUP_FADE));
    let spring_spec = if is_center {
        ALERT_SPRING
    } else if is_bottom_sheet {
        TOUCH_SHEET_SPRING
    } else {
        TOP_SHEET_SPRING
    };
    let spring_shown =
        remember(|| SpringMotion::new(Animatable::spring(initial, spring_spec.0, spring_spec.1)));
    let uses_spring = is_center || is_bottom_sheet || is_top_sheet;
    launch(closing, async move {
        if uses_spring {
            animate_to(spring_shown, target).await;
        } else {
            animate_to(shown, target).await;
        }
        if closing && mounted.is_alive() {
            mounted.set(false);
        }
    });
    let visibility = if uses_spring {
        spring_shown.with(SpringMotion::value).clamp(0.0, 1.0)
    } else {
        shown.with(Eased::value)
    };
    let slide = match style.placement {
        PopupPlacement::TopCenter => Dp(-SHEET_SLIDE * f64::from(1.0 - visibility)),
        PopupPlacement::BottomCenter | PopupPlacement::BottomCenterInset(_) => {
            Dp(TOUCH_SHEET_SLIDE * f64::from(1.0 - visibility))
        }
        _ => Dp::ZERO,
    };
    let scope = remember(FocusScopeNode::new).get();
    let entered = remember(|| false);
    if !open {
        if entered.get() {
            entered.set(false);
        }
    } else if style.focus && !entered.get() {
        entered.set(true);
        focus::defer_keyboard_until_layout();
        scope.request_focus();
    }
    let alpha = if is_bottom_sheet {
        if closing {
            (visibility / 0.25).clamp(0.0, 1.0)
        } else {
            1.0
        }
    } else {
        visibility
    };
    let mut modifier = Modifier::new().offset(Dp::ZERO, slide).alpha(alpha);
    if closing {
        modifier = modifier.clear_and_set_semantics(SemanticsArgs {
            hidden: true,
            ..Default::default()
        });
    }
    if open && style.modal && is_touch && (is_center || is_bottom_sheet) {
        let scrim_alpha = if dark { 0.40 } else { 0.22 } * visibility;
        modal_scrim(scrim_alpha);
    }
    popup(SurfacePositionPolicy {
        anchor,
        placement: style.placement,
    })
    .modal(open && style.modal)
    .interactive(open)
    .dismiss_on_outside_press(open && (!style.modal || (is_touch && is_bottom_sheet)))
    .dismiss_on_escape(open)
    .dismiss_on_back(open)
    .on_dismiss_request(dismiss)
    .modifier(modifier)
    .child(move || {
        if is_center {
            let scale = if closing {
                1.0
            } else {
                1.0 + (ALERT_INITIAL_SCALE - 1.0) * (1.0 - visibility)
            };
            visual_layer()
                .scale(scale)
                .pivot([0.5, 0.5])
                .child(move || {
                    surface_panel(content, style, scope);
                });
        } else {
            surface_panel(content, style, scope);
        }
    });
}

#[derive(Clone, PartialEq)]
struct SurfaceBackground {
    radius: Dp,
    dark: bool,
    treatment: super::glass::GlassTreatment,
    opaque_sheet: bool,
}

impl DrawModifierNode for SurfaceBackground {
    fn draw(
        &self,
        context: &mut DrawModifierContext<'_, '_>,
        content: &mut dyn DrawModifierContent,
    ) {
        let mut metadata = context.render_input.metadata_mut();
        let size = metadata.computed_data();
        let fragment = metadata.fragment_mut();
        let shape = ResolvedShape::Rounded {
            corner_radii: [self.radius.to_pixels_f32(); 4],
            corner_g2: [CONTINUOUS_G2_K_VALUE; 4],
        };
        if !self.opaque_sheet {
            fragment.push_draw_command(ShapeCommand::Shadow {
                color: Color::BLACK.with_alpha(if self.dark { 0.36 } else { 0.20 }),
                shape,
                smoothness: Dp(30.0).to_pixels_f32(),
            });
        }
        if self.opaque_sheet {
            let fill = if self.dark {
                super::theme::srgb(0x1C, 0x1C, 0x1E)
            } else {
                super::theme::srgb(0xF2, 0xF2, 0xF7)
            };
            let stroke = if self.dark {
                Color::WHITE.with_alpha(0.14)
            } else {
                Color::BLACK.with_alpha(0.06)
            };
            let corner_radii = [self.radius.to_pixels_f32(); 4];
            let corner_g2 = [CONTINUOUS_G2_K_VALUE; 4];
            fragment.push_draw_command(ShapeCommand::Rect {
                color: fill,
                corner_radii,
                corner_g2,
            });
            fragment.push_draw_command(ShapeCommand::OutlinedRect {
                color: stroke,
                corner_radii,
                corner_g2,
                border_width: 1.0,
            });
        } else if let Some(size) = size {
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

#[tessera]
fn surface_panel(content: RenderSlot, style: SurfaceStyle, scope: FocusScopeNode) {
    let dark = use_context::<CupertinoTheme>()
        .map(|theme| theme.get().appearance == Appearance::Dark)
        .unwrap_or(false);
    let is_touch = use_context::<CupertinoIdiom>().is_some_and(|idiom| idiom.get().is_touch());
    let opaque_sheet = is_touch
        && matches!(
            style.placement,
            PopupPlacement::BottomCenter | PopupPlacement::BottomCenterInset(_)
        );
    let treatment = super::glass::resolve_glass_treatment(
        use_context::<super::theme::LiquidGlassPreference>().map(|pref| pref.get()),
    );
    let mut modifier = Modifier::new()
        .focus_scope(Some(scope))
        .push_draw(SurfaceBackground {
            radius: style.radius,
            dark,
            treatment,
            opaque_sheet,
        });
    if opaque_sheet {
        modifier = modifier.clip_shape(crate::shape_def::Shape::continuous_rounded_rectangle(
            style.radius,
        ));
    }
    column()
        .modifier(modifier.padding_all(style.padding))
        .children_shared(content);
}
