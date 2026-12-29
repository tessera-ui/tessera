//! Floating action menus with staggered action expansion.
//!
//! ## Usage
//!
//! Offer related creation actions above a persistent floating action button.

use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    AxisConstraint, Callback, Color, ComputedData, Constraint, Dp, FocusProperties, FocusRequester,
    LayoutResult, MeasurementError, Modifier, Px, PxPosition, State,
    accesskit::{HasPopup, Role},
    focus::defer_keyboard_until_layout,
    launch, launch_once,
    layout::{MeasureScope, Stack, layout},
    modifier::FocusModifierExt as _,
    popup::{PopupPositionInput, PopupPositionPolicy, WindowOrigin, popup},
    provide_context, remember, tessera,
    time::Instant,
    use_context, visual_layer,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    animation::{
        Animatable, FrameDelta, Motion, animate_to, run_frames,
        visibility_motion::{BackPreviewMotion, back_scrim_alpha},
    },
    column::column,
    md3::{
        icon::{IconRotation, icon},
        material_icons::filled,
        modifier::ModifierExt as _,
        scrollable::ScrollableController,
        surface::surface,
        text::text,
        theme::MaterialTheme,
    },
    modifier::ModifierExt as _,
    painter::Painter,
    res::I18N,
    shape_def::{RoundedCorner, Shape},
};

/// Shared visibility state for a floating action menu.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FloatingActionButtonMenuController {
    expanded: bool,
}

impl FloatingActionButtonMenuController {
    /// Creates a closed menu.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns whether the actions are expanded.
    pub fn is_expanded(&self) -> bool {
        self.expanded
    }

    /// Opens the action list.
    pub fn open(&mut self) {
        self.expanded = true;
    }

    /// Closes the action list.
    pub fn close(&mut self) {
        self.expanded = false;
    }

    /// Toggles the action list.
    pub fn toggle(&mut self) {
        self.expanded = !self.expanded;
    }
}

/// An action in a floating action menu.
#[derive(Clone, Default, PartialEq)]
pub struct FloatingActionButtonMenuItem {
    /// Visible label and accessible action name.
    pub label: String,
    /// Optional leading icon, rendered at 24dp.
    pub icon: Option<Painter>,
    /// Action invoked after closing the menu.
    pub on_click: Option<Callback>,
}

impl FloatingActionButtonMenuItem {
    /// Creates an action with a label, optional icon, and callback.
    pub fn new(label: impl Into<String>, icon: Option<Painter>, on_click: Callback) -> Self {
        Self {
            label: label.into(),
            icon,
            on_click: Some(on_click),
        }
    }
}

/// Theme color set used by the action pills and toggle button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FloatingActionButtonMenuColor {
    /// Use primary container actions and a primary close button.
    #[default]
    Primary,
    /// Use secondary container actions and a secondary close button.
    Secondary,
    /// Use tertiary container actions and a tertiary close button.
    Tertiary,
}

/// Horizontal edge where a floating action menu is anchored.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FloatingActionButtonMenuAlignment {
    /// Align the menu to the left edge.
    Start,
    /// Align the menu to the right edge.
    #[default]
    End,
}

struct ItemMotion {
    width: Animatable,
    opacity: Animatable,
}

impl ItemMotion {
    fn new(visible: bool) -> Self {
        let value = f32::from(visible);
        Self {
            width: Animatable::spring(value, 800.0_f32.sqrt(), 0.6),
            opacity: Animatable::spring(value, 3800.0_f32.sqrt(), 1.0),
        }
    }
}

struct MenuMotion {
    count: Animatable,
    toggle: Animatable,
    items: Vec<ItemMotion>,
    delta: FrameDelta,
}

impl MenuMotion {
    fn new(expanded: bool, count: usize) -> Self {
        Self {
            count: Animatable::spring(
                if expanded { count as f32 } else { 0.0 },
                800.0_f32.sqrt(),
                1.0,
            ),
            toggle: Animatable::spring(f32::from(expanded), 3800.0_f32.sqrt(), 1.0),
            items: (0..count).map(|_| ItemMotion::new(expanded)).collect(),
            delta: FrameDelta::default(),
        }
    }

    fn set_target(&mut self, expanded: bool, count: usize) {
        self.items.resize_with(count, || ItemMotion::new(false));
        self.count
            .set_target(if expanded { count as f32 } else { 0.0 });
        self.toggle.set_target(f32::from(expanded));
    }

    fn tick(&mut self, now: Instant) {
        let dt = self.delta.step(now);
        self.count.tick(dt);
        self.toggle.tick(dt);
        let count = self
            .count
            .value()
            .round()
            .clamp(0.0, self.items.len() as f32) as usize;
        let first = self.items.len() - count;
        for (index, item) in self.items.iter_mut().enumerate() {
            let target = f32::from(index >= first);
            item.width.set_target(target);
            item.opacity.set_target(target);
            item.width.tick(dt);
            item.opacity.tick(dt);
        }
    }

    fn is_idle(&self) -> bool {
        self.count.is_idle()
            && self.toggle.is_idle()
            && self
                .items
                .iter()
                .all(|item| item.width.is_idle() && item.opacity.is_idle())
    }

    fn is_visible(&self) -> bool {
        self.items.iter().any(|item| item.opacity.value() > 0.001)
    }
}

impl Motion for MenuMotion {
    type Target = (bool, usize);

    fn is_settled_at(&self, &(expanded, count): &Self::Target) -> bool {
        self.toggle.target() == f32::from(expanded) && self.items.len() == count && self.is_idle()
    }

    fn retarget(&mut self, (expanded, count): Self::Target, now: Instant) {
        self.tick(now);
        self.set_target(expanded, count);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.tick(now);
        !self.is_idle()
    }
}

impl PopupPositionPolicy for FloatingActionButtonMenuAlignment {
    fn position(&self, input: &PopupPositionInput) -> PxPosition {
        let bounds = input.bounds;
        let anchor = input.anchor.window_bounds();
        let width = input.popup_size.width.to_f32();
        let height = input.popup_size.height.to_f32();
        let x = match self {
            Self::Start => anchor.x,
            Self::End => anchor.x + anchor.width - width,
        };
        let y = anchor.y + anchor.height - height;
        PxPosition::from_f32_xy(
            x.clamp(bounds.x, bounds.x + (bounds.width - width).max(0.0)),
            y.clamp(bounds.y, bounds.y + (bounds.height - height).max(0.0)),
        )
    }
}

#[derive(Clone, Copy, PartialEq)]
struct PanelLayout {
    alignment: FloatingActionButtonMenuAlignment,
    max_height: Px,
}

impl tessera_ui::LayoutPolicy for PanelLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let children = input.children();
        let button = children[0].measure(input, &input.parent_constraint().without_min())?;
        let max_height = input
            .parent_constraint()
            .height()
            .resolve_max()
            .unwrap_or(Px::MAX)
            .min(self.max_height);
        let list = children[1].measure(
            input,
            &Constraint::new(
                input.parent_constraint().width().without_min(),
                AxisConstraint::new(
                    Px::ZERO,
                    Some((max_height - button.height - Dp(8.0).to_px()).max(Px::ZERO)),
                ),
            ),
        )?;
        let gap = if list.height > Px::ZERO {
            Dp(8.0).to_px()
        } else {
            Px::ZERO
        };
        let width = button.width.max(list.width);
        let height = list.height + gap + button.height;
        let mut result = LayoutResult::new(ComputedData { width, height });
        let x = |child_width| match self.alignment {
            FloatingActionButtonMenuAlignment::Start => Px::ZERO,
            FloatingActionButtonMenuAlignment::End => width - child_width,
        };
        result.place_child(children[1], PxPosition::new(x(list.width), Px::ZERO));
        result.place_child(
            children[0],
            PxPosition::new(x(button.width), list.height + gap),
        );
        Ok(result)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct RevealLayout {
    progress: f32,
    visible: bool,
    gap: bool,
    alignment: FloatingActionButtonMenuAlignment,
}

#[derive(Clone, Copy, PartialEq)]
struct ActionContentLayout {
    has_icon: bool,
}

impl tessera_ui::LayoutPolicy for ActionContentLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let children = input.children();
        let padding = Dp(24.0).to_px();
        let leading = if self.has_icon {
            Dp(32.0).to_px()
        } else {
            Px::ZERO
        };
        let label = children[usize::from(self.has_icon)];
        let label_size = label.measure(
            input,
            &Constraint::new(
                AxisConstraint::new(
                    Px::ZERO,
                    input
                        .parent_constraint()
                        .width()
                        .resolve_max()
                        .map(|max| (max - padding * 2 - leading).max(Px::ZERO)),
                ),
                AxisConstraint::new(Px::ZERO, Some(Dp(24.0).to_px())),
            ),
        )?;
        let width = input
            .parent_constraint()
            .width()
            .clamp((padding * 2 + leading + label_size.width).max(Dp(56.0).to_px()));
        let height = input.parent_constraint().height().clamp(Dp(56.0).to_px());
        let mut result = LayoutResult::new(ComputedData { width, height });
        if self.has_icon {
            let icon = children[0];
            let side = Dp(24.0).to_px();
            icon.measure(input, &Constraint::exact(side, side))?;
            result.place_child(icon, PxPosition::new(padding, (height - side) / 2));
        }
        result.place_child(
            label,
            PxPosition::new(padding + leading, (height - label_size.height) / 2),
        );
        Ok(result)
    }
}

impl tessera_ui::LayoutPolicy for RevealLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let child = input.children()[0];
        let size = child.measure(input, &input.parent_constraint().without_min())?;
        let width = input.parent_constraint().width().clamp(Px::new(
            (size.width.to_f32() * self.progress.max(0.0)).round() as i32,
        ));
        let vertical = self.progress.clamp(0.0, 1.0);
        let gap = if self.gap {
            Px::new((Dp(4.0).to_pixels_f32() * vertical).round() as i32)
        } else {
            Px::ZERO
        };
        let height = if self.visible {
            Px::new((size.height.to_f32() * vertical).round() as i32) + gap
        } else {
            Px::ZERO
        };
        let mut result = LayoutResult::new(ComputedData { width, height });
        let x = if self.alignment == FloatingActionButtonMenuAlignment::End {
            width - size.width
        } else {
            Px::ZERO
        };
        let y = height - size.height;
        result.place_child(child, PxPosition::new(x, y));
        Ok(result)
    }
}

fn lerp_oklab(from: Color, to: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return from;
    }
    if t >= 1.0 {
        return to;
    }
    let to_oklab = |color: Color| {
        let (r, g, b) = (f64::from(color.r), f64::from(color.g), f64::from(color.b));
        let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
        let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
        let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
        [
            f64::from(color.a),
            0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
            1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
            0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
        ]
    };
    let a = to_oklab(from);
    let b = to_oklab(to);
    let t = f64::from(t);
    let alpha = a[0] + (b[0] - a[0]) * t;
    let lightness = (a[1] + (b[1] - a[1]) * t).clamp(0.0, 1.0);
    let lab_a = (a[2] + (b[2] - a[2]) * t).clamp(-0.5, 0.5);
    let lab_b = (a[3] + (b[3] - a[3]) * t).clamp(-0.5, 0.5);
    let l = (lightness + 0.3963377774 * lab_a + 0.2158037573 * lab_b).powi(3);
    let m = (lightness - 0.1055613458 * lab_a - 0.0638541728 * lab_b).powi(3);
    let s = (lightness - 0.0894841775 * lab_a - 1.2914855480 * lab_b).powi(3);
    Color::new(
        (4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s).clamp(0.0, 1.0) as f32,
        (-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s).clamp(0.0, 1.0) as f32,
        (-0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s).clamp(0.0, 1.0) as f32,
        alpha.clamp(0.0, 1.0) as f32,
    )
}

#[derive(Clone, PartialEq)]
struct MenuData {
    items: Vec<FloatingActionButtonMenuItem>,
    requesters: Vec<FocusRequester>,
    expanded: bool,
    enabled: bool,
    alignment: FloatingActionButtonMenuAlignment,
    colors: [Color; 4],
    open_label: String,
    close_label: String,
    scrim_color: Color,
}

fn dismiss(state: State<FloatingActionButtonMenuController>) {
    state.with_mut(FloatingActionButtonMenuController::close);
    defer_keyboard_until_layout();
}

fn focus_properties(data: &MenuData, index: usize, trigger: FocusRequester) -> FocusProperties {
    let enabled: Vec<_> = data
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.on_click.is_some())
        .map(|(i, _)| i)
        .collect();
    let mut order = enabled;
    order.push(data.items.len());
    let position = order
        .iter()
        .position(|i| *i == index)
        .unwrap_or(order.len() - 1);
    let requester = |i: usize| {
        if i == data.items.len() {
            trigger
        } else {
            data.requesters[i]
        }
    };
    if !data.expanded {
        return FocusProperties::default().can_focus(index == data.items.len() && data.enabled);
    }
    let next = requester(order[(position + 1) % order.len()]);
    let previous = requester(order[(position + order.len() - 1) % order.len()]);
    FocusProperties::default()
        .next(next)
        .down(next)
        .previous(previous)
        .up(previous)
}

/// # floating_action_button_menu
///
/// Overlay related primary actions above a floating action button.
///
/// ## Usage
///
/// Offer two to six related creation actions while retaining the page beneath
/// them.
///
/// ## Parameters
///
/// - `controller` — optional shared visibility state; otherwise stored internally.
/// - `items` — action labels, optional icons, and callbacks; missing callbacks
///   disable actions.
/// - `modifier` — placement of the collapsed button in the enclosing layout.
/// - `alignment` — align the action list to the start or end edge of the button.
/// - `modal` — block interaction outside the expanded menu, enabled by default.
/// - `color` — primary, secondary, or tertiary theme colors.
/// - `scrim_color` — optional overlay color; transparent by default.
/// - `enabled` — whether the toggle and actions accept input.
/// - `open_label`, `close_label` — localized accessible names for the toggle.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::floating_action_button_menu::{
///     FloatingActionButtonMenuController, floating_action_button_menu,
/// };
/// use tessera_ui::{remember, tessera};
///
/// let mut visibility = FloatingActionButtonMenuController::new();
/// assert!(!visibility.is_expanded());
/// visibility.open();
/// assert!(visibility.is_expanded());
/// visibility.close();
/// assert!(!visibility.is_expanded());
///
/// #[tessera]
/// fn creation_actions() {
///     let state = remember(FloatingActionButtonMenuController::new);
///     floating_action_button_menu().controller(state);
/// }
/// ```
#[tessera]
pub fn floating_action_button_menu(
    controller: Option<State<FloatingActionButtonMenuController>>,
    items: Option<Vec<FloatingActionButtonMenuItem>>,
    modifier: Option<Modifier>,
    alignment: Option<FloatingActionButtonMenuAlignment>,
    modal: Option<bool>,
    color: Option<FloatingActionButtonMenuColor>,
    scrim_color: Option<Color>,
    enabled: Option<bool>,
    #[prop(into)] open_label: Option<String>,
    #[prop(into)] close_label: Option<String>,
) {
    let state = if let Some(state) = controller {
        state
    } else {
        remember(FloatingActionButtonMenuController::new)
    };
    let enabled = enabled.unwrap_or(true);
    if !enabled && state.with(FloatingActionButtonMenuController::is_expanded) {
        state.with_mut(FloatingActionButtonMenuController::close);
    }
    let expanded = state.with(FloatingActionButtonMenuController::is_expanded);
    let items = items.unwrap_or_default();
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let scheme = theme.color_scheme;
    let colors = match color.unwrap_or_default() {
        FloatingActionButtonMenuColor::Primary => [
            scheme.primary_container,
            scheme.on_primary_container,
            scheme.primary,
            scheme.on_primary,
        ],
        FloatingActionButtonMenuColor::Secondary => [
            scheme.secondary_container,
            scheme.on_secondary_container,
            scheme.secondary,
            scheme.on_secondary,
        ],
        FloatingActionButtonMenuColor::Tertiary => [
            scheme.tertiary_container,
            scheme.on_tertiary_container,
            scheme.tertiary,
            scheme.on_tertiary,
        ],
    };
    let alignment = alignment.unwrap_or_default();
    let modal = modal.unwrap_or(true);
    let trigger = remember(FocusRequester::new).get();
    let requesters = remember(Vec::<FocusRequester>::new);
    if requesters.with(|v| v.len()) != items.len() {
        requesters.with_mut(|v| v.resize_with(items.len(), FocusRequester::new));
    }
    let current = MenuData {
        items,
        requesters: requesters.get(),
        expanded,
        enabled,
        alignment,
        colors,
        open_label: open_label.unwrap_or_else(|| I18N.text("md3-open-actions")),
        close_label: close_label.unwrap_or_else(|| I18N.text("md3-close-actions")),
        scrim_color: scrim_color.unwrap_or(Color::TRANSPARENT),
    };
    let data = remember(|| current.clone());
    if data.with(|data| data != &current) {
        data.set(current);
    }
    let count = data.with(|data| data.items.len());
    let motion = remember(|| MenuMotion::new(expanded, count));
    launch((expanded, count), animate_to(motion, (expanded, count)));
    layout(Stack)
        .modifier(modifier.unwrap_or_default())
        .child(move || fab_menu_anchor(data, state, motion, trigger, modal));
}

#[tessera]
fn fab_menu_anchor(
    data: State<MenuData>,
    state: State<FloatingActionButtonMenuController>,
    motion: State<MenuMotion>,
    trigger: FocusRequester,
    modal: bool,
) {
    let popup_trigger = remember(FocusRequester::new).get();
    let visible = remember(|| false);
    let max_height = remember(|| Px::MAX);
    let expanded = data.with(|data| data.expanded);
    let was_expanded = remember(|| expanded);
    let back_motion = remember(BackPreviewMotion::new);
    if was_expanded.get() != expanded {
        was_expanded.set(expanded);
        if expanded {
            back_motion.with_mut(BackPreviewMotion::on_open);
        } else {
            back_motion.with_mut(BackPreviewMotion::on_close);
        }
    }
    let back = back_motion.with(BackPreviewMotion::sample);
    if expanded && back.active {
        launch_once(run_frames(back_motion, BackPreviewMotion::advance));
    }
    layout(Stack)
        .modifier(
            Modifier::new()
                .size(Dp(56.0), Dp(56.0))
                .on_globally_positioned_precise(move |bounds: tessera_ui::FloatRect| {
                    max_height
                        .set_if_changed(Px((bounds.y + bounds.height - Dp(16.0).to_pixels_f32())
                            .floor()
                            .max(0.0) as i32));
                })
                .on_visible_window_bounds(move |bounds: Option<tessera_ui::FloatRect>| {
                    visible.set_if_changed(bounds.is_some());
                }),
        )
        .child(move || {
            let popup_visible = visible.get()
                && (data.with(|data| data.expanded)
                    || motion.with(|motion| motion.is_visible() || motion.toggle.value() > 0.001));
            fab_menu_toggle(data, state, trigger, 0.0, false, popup_visible);
            if popup_visible {
                let base_scrim = data.with(|data| data.scrim_color);
                let toggle = motion.with(|motion| motion.toggle.value().clamp(0.0, 1.0));
                let back_progress = back_motion.with(|motion| motion.sample().progress);
                let scrim_alpha = back_scrim_alpha(base_scrim.a * toggle, back_progress);
                if base_scrim.a > 0.0 && scrim_alpha > 0.0 {
                    fab_menu_scrim(base_scrim.with_alpha(scrim_alpha));
                }
                fab_menu_popup(
                    data,
                    state,
                    motion,
                    back_motion,
                    popup_trigger,
                    max_height.get(),
                    modal,
                );
            }
        });
}

#[tessera]
fn fab_menu_scrim(color: Color) {
    popup(WindowOrigin).modifier(Modifier::new().fill_max_size().background(color));
}

#[tessera]
fn fab_menu_popup(
    data: State<MenuData>,
    state: State<FloatingActionButtonMenuController>,
    motion: State<MenuMotion>,
    back_motion: State<BackPreviewMotion>,
    trigger: FocusRequester,
    max_height: Px,
    modal: bool,
) {
    let alignment = data.with(|data| data.alignment);
    let expanded = data.with(|data| data.expanded);
    let back = back_motion.with(BackPreviewMotion::sample);
    let back_scale = (1.0 - 0.10 * back.progress).max(0.01);
    let back_pivot = match alignment {
        FloatingActionButtonMenuAlignment::Start => [0.0, 1.0],
        FloatingActionButtonMenuAlignment::End => [1.0, 1.0],
    };
    popup(alignment)
        .modal(modal)
        .dismiss_on_back(expanded)
        .on_back_preview(move |event| {
            back_motion.with_mut(|motion| motion.preview_back(event));
        })
        .on_dismiss_request(move || dismiss(state))
        .child(move || {
            let panel = tessera_ui::RenderSlot::new(move || {
                fab_menu_panel(data, state, motion, trigger, max_height);
            });
            visual_layer()
                .scale(back_scale)
                .pivot(back_pivot)
                .child_shared(panel);
        });
}

#[tessera]
fn fab_menu_panel(
    data: State<MenuData>,
    state: State<FloatingActionButtonMenuController>,
    motion: State<MenuMotion>,
    trigger: FocusRequester,
    max_height: Px,
) {
    let snapshot = data.get();
    let scroll = remember(ScrollableController::new);
    let modifier = Modifier::new();
    #[cfg(test)]
    let modifier = modifier.semantics(SemanticsArgs {
        test_tag: Some("fab-menu-panel".into()),
        ..Default::default()
    });
    layout(PanelLayout {
        alignment: snapshot.alignment,
        max_height,
    })
    .modifier(modifier)
    .child(move || {
        let progress = motion.with(|motion| motion.toggle.value().clamp(0.0, 1.0));
        fab_menu_toggle(data, state, trigger, progress, true, false);
        column()
            .modifier(
                Modifier::new()
                    .clip_to_bounds()
                    .vertical_scroll(scroll)
                    .semantics(SemanticsArgs {
                        role: Some(Role::Menu),
                        hidden: !data.with(|data| data.expanded),
                        ..Default::default()
                    }),
            )
            .cross_axis_alignment(
                if data.with(|data| data.alignment) == FloatingActionButtonMenuAlignment::End {
                    CrossAxisAlignment::End
                } else {
                    CrossAxisAlignment::Start
                },
            )
            .children(move || {
                let first_visible = motion.with(|motion| {
                    motion
                        .items
                        .iter()
                        .position(|item| item.opacity.value() > 0.001)
                });
                for index in 0..data.with(|data| data.items.len()) {
                    fab_menu_action(
                        index,
                        data,
                        state,
                        motion,
                        trigger,
                        first_visible.is_some_and(|first| index > first),
                    );
                }
            });
    });
}

#[tessera]
fn fab_menu_toggle(
    data: State<MenuData>,
    state: State<FloatingActionButtonMenuController>,
    trigger: FocusRequester,
    progress: f32,
    popup_toggle: bool,
    hidden: bool,
) {
    let snapshot = data.get();
    let corner = RoundedCorner::manual(Dp(16.0 + 12.0 * f64::from(progress)), 3.0 - progress);
    let semantics = SemanticsArgs {
        expanded: Some(popup_toggle && snapshot.expanded),
        has_popup: Some(HasPopup::Menu),
        hidden,
        test_tag: cfg!(test).then(|| {
            if popup_toggle {
                "fab-menu-close"
            } else {
                "fab-menu-open"
            }
            .into()
        }),
        ..Default::default()
    };
    surface()
        .modifier(
            Modifier::new()
                .size(Dp(56.0), Dp(56.0))
                .alpha(if hidden { 0.0 } else { 1.0 })
                .clear_and_set_semantics(semantics),
        )
        .style(lerp_oklab(snapshot.colors[0], snapshot.colors[2], progress).into())
        .content_color(lerp_oklab(snapshot.colors[1], snapshot.colors[3], progress))
        .shape(Shape::RoundedRectangle {
            top_left: corner,
            top_right: corner,
            bottom_right: corner,
            bottom_left: corner,
        })
        .elevation(Dp(6.0))
        .tonal_elevation(Dp(0.0))
        .content_alignment(Alignment::Center)
        .enabled(snapshot.enabled)
        .accessibility_label(if popup_toggle && snapshot.expanded {
            snapshot.close_label.clone()
        } else {
            snapshot.open_label.clone()
        })
        .accessibility_focusable(snapshot.enabled)
        .focus_requester(trigger)
        .focus_properties(if popup_toggle {
            focus_properties(&snapshot, snapshot.items.len(), trigger)
        } else {
            FocusProperties::default()
        })
        .on_click(move || {
            state.with_mut(FloatingActionButtonMenuController::toggle);
            defer_keyboard_until_layout();
        })
        .child(move || {
            provide_context(IconRotation(45.0 * progress), move || {
                icon()
                    .painter(filled::ADD_SVG)
                    .size(Dp(24.0 - f64::from(progress) * 4.0));
            });
        });
}

#[tessera]
fn fab_menu_action(
    index: usize,
    data: State<MenuData>,
    state: State<FloatingActionButtonMenuController>,
    motion: State<MenuMotion>,
    trigger: FocusRequester,
    gap: bool,
) {
    let snapshot = data.get();
    let (progress, opacity) = motion.with(|motion| {
        (
            motion.items[index].width.value(),
            motion.items[index].opacity.value().clamp(0.0, 1.0),
        )
    });
    let visible = opacity > 0.001;
    tessera_ui::layout::layout(RevealLayout {
        progress,
        visible,
        gap,
        alignment: snapshot.alignment,
    })
    .modifier(
        Modifier::new()
            .clip_to_bounds()
            .alpha(opacity)
            .semantics(SemanticsArgs {
                hidden: !visible || !snapshot.expanded,
                test_tag: cfg!(test).then(|| format!("fab-menu-item-{index}")),
                ..Default::default()
            }),
    )
    .child(move || {
        let snapshot = data.get();
        let item = snapshot.items[index].clone();
        let visible = motion.with(|motion| motion.items[index].opacity.value() > 0.001);
        let enabled = snapshot.enabled && snapshot.expanded && visible && item.on_click.is_some();
        surface()
            .modifier(
                Modifier::new()
                    .default_min_size(Dp(56.0), Dp(56.0))
                    .height(Dp(56.0)),
            )
            .style(snapshot.colors[0].into())
            .content_color(snapshot.colors[1])
            .shape(Shape::CAPSULE)
            .content_alignment(Alignment::CenterStart)
            .tonal_elevation(Dp(0.0))
            .enabled(enabled)
            .accessibility_role(Role::MenuItem)
            .accessibility_label(item.label.clone())
            .accessibility_focusable(enabled)
            .focus_requester(snapshot.requesters[index])
            .focus_properties(focus_properties(&snapshot, index, trigger).can_focus(enabled))
            .on_click(move || {
                let snapshot = data.get();
                dismiss(state);
                if let Some(callback) = &snapshot.items[index].on_click {
                    callback.call();
                }
            })
            .child(move || {
                tessera_ui::layout::layout(ActionContentLayout {
                    has_icon: data.with(|data| data.items[index].icon.is_some()),
                })
                .child(move || {
                    let item = data.with(|data| data.items[index].clone());
                    let style = use_context::<MaterialTheme>()
                        .expect("MaterialTheme must be provided")
                        .get()
                        .typography
                        .title_medium;
                    if let Some(painter) = item.icon.clone() {
                        icon().painter(painter).size(Dp(24.0));
                    }
                    text(item.label.clone())
                        .style(style)
                        .modifier(Modifier::new().clip_to_bounds());
                });
            });
    });
}

#[cfg(test)]
mod tests {
    use tessera_ui::testing::UiTest;

    use crate::{animation::test_instant, boxed::boxed, md3::theme::material_theme};

    use super::*;

    #[derive(Clone, Default)]
    struct FixtureHandles {
        state: Option<State<FloatingActionButtonMenuController>>,
        background: Option<State<usize>>,
        action: Option<State<usize>>,
    }

    fn click(session: &mut UiTest, x: f32, y: f32) -> tessera_ui::testing::LayoutSnapshot {
        session.click_at(PxPosition::from_f32_xy(x, y));
        session.frames(1)
    }

    #[tessera]
    fn fixture(
        expanded: bool,
        alignment: FloatingActionButtonMenuAlignment,
        count: usize,
        probe: Option<tessera_ui::testing::TestProbe<FixtureHandles>>,
    ) {
        let state = remember(|| FloatingActionButtonMenuController { expanded });
        let action = remember(|| 0usize);
        if let Some(probe) = &probe {
            probe.with_mut(|handles| handles.state = Some(state));
        }
        if let Some(probe) = &probe {
            probe.with_mut(|handles| handles.action = Some(action));
        }
        material_theme().child(move || {
            let probe = probe.clone();
            let mut items = Vec::with_capacity(count);
            for index in 0..count {
                items.push(FloatingActionButtonMenuItem {
                    label: format!("Action {index}"),
                    icon: Some(filled::EDIT_SVG.into()),
                    on_click: if index == 1 {
                        None
                    } else {
                        Some(Callback::new(move || action.set(index + 1)))
                    },
                });
            }
            boxed()
                .modifier(Modifier::new().fill_max_size().clip_to_bounds())
                .children(move || {
                    let background = remember(|| 7usize);
                    if let Some(probe) = &probe {
                        probe.with_mut(|handles| handles.background = Some(background));
                    }
                    surface()
                        .modifier(
                            Modifier::new()
                                .size(Dp(120.0), Dp(48.0))
                                .align(Alignment::TopStart),
                        )
                        .accessibility_label("Background")
                        .on_click(move || background.with_mut(|value| *value += 1))
                        .child(|| {});
                    floating_action_button_menu()
                        .controller(state)
                        .alignment(alignment)
                        .items(items.clone())
                        .modifier(
                            Modifier::new()
                                .align(match alignment {
                                    FloatingActionButtonMenuAlignment::Start => {
                                        Alignment::BottomStart
                                    }
                                    FloatingActionButtonMenuAlignment::End => Alignment::BottomEnd,
                                })
                                .padding_all(Dp(16.0)),
                        );
                });
        });
    }

    #[test]
    fn action_list_matches_spacing_and_stays_inside_short_viewports() {
        for (width, height) in [(400, 400), (240, 200)] {
            let snapshot = UiTest::new()
                .content(|| fixture(true, FloatingActionButtonMenuAlignment::End, 3))
                .viewport(width, height)
                .frames(3);
            let panel = snapshot.node("fab-menu-panel").bounds();
            assert_eq!(panel.x + panel.width, Px::new(width as i32 - 16));
            assert_eq!(panel.y + panel.height, Px::new(height as i32 - 16));
            assert!(panel.y >= Px::new(16));
            assert!(snapshot.node("fab-menu-item-0").bounds().width <= Px::new(width as i32 - 32));
            snapshot
                .node("fab-menu-item-0")
                .size(snapshot.node("fab-menu-item-0").bounds().width.raw(), 56);
            assert_eq!(
                snapshot.node("fab-menu-item-1").bounds().height,
                Px::new(60)
            );
            if height == 400 {
                assert_eq!(panel.height, Px::new(240));
                assert_eq!(snapshot.node("fab-menu-item-2").bounds().y, Px::new(260));
            } else {
                assert_eq!(panel.height, Px::new(168));
            }
        }
        let snapshot = UiTest::new()
            .content(|| fixture(false, FloatingActionButtonMenuAlignment::Start, 3))
            .viewport(400, 400)
            .frame();
        snapshot.node("fab-menu-open").size(56, 56);
        assert_eq!(snapshot.node("fab-menu-open").bounds().x, Px::new(16));
    }

    #[test]
    fn stagger_reveals_bottom_first_hides_top_first_and_reverses_to_rest() {
        let mut motion = MenuMotion::new(false, 3);
        motion.retarget((true, 3), test_instant(0));
        motion.tick(test_instant(33_333_334));
        assert!(motion.items[2].opacity.value() > 0.0);
        assert_eq!(motion.items[0].opacity.value(), 0.0);
        for frame in 3..120 {
            motion.tick(test_instant(frame * 16_666_667));
        }
        assert!(motion.is_idle());
        motion.set_target(false, 3);
        motion.tick(test_instant(2_033_333_334));
        assert!(motion.items[0].opacity.value() < motion.items[2].opacity.value());
        motion.set_target(true, 3);
        for frame in 123..260 {
            motion.tick(test_instant(frame * 16_666_667));
        }
        assert!(motion.is_idle());
        assert!(motion.items.iter().all(|item| item.opacity.value() == 1.0));
        motion.set_target(false, 3);
        for frame in 260..400 {
            motion.tick(test_instant(frame * 16_666_667));
        }
        assert!(motion.is_idle());
        assert!(!motion.is_visible());
    }

    #[test]
    fn overlay_blocks_background_preserves_state_and_actions_dismiss() {
        let probe = tessera_ui::testing::TestProbe::<FixtureHandles>::default();

        let mut session = UiTest::new()
            .content(|| {
                fixture(false, FloatingActionButtonMenuAlignment::End, 3).probe(probe.clone())
            })
            .viewport(400, 400);
        session.frame();
        click(&mut session, 60.0, 24.0);
        assert_eq!(probe.get().background.unwrap().get(), 8);
        click(&mut session, 356.0, 356.0);
        assert!(
            probe
                .get()
                .state
                .unwrap()
                .with(FloatingActionButtonMenuController::is_expanded)
        );
        session.frames(100);
        assert_eq!(probe.get().background.unwrap().get(), 8);
        let snapshot = click(&mut session, 350.0, 232.0);
        assert!(
            probe
                .get()
                .state
                .unwrap()
                .with(FloatingActionButtonMenuController::is_expanded),
            "disabled action must not dismiss"
        );
        let bounds = snapshot.node("fab-menu-item-2").bounds();
        click(
            &mut session,
            bounds.x.to_f32() + 50.0,
            bounds.y.to_f32() + 28.0,
        );
        assert_eq!(probe.get().action.unwrap().get(), 3);
        assert!(
            !probe
                .get()
                .state
                .unwrap()
                .with(FloatingActionButtonMenuController::is_expanded)
        );
        probe
            .get()
            .state
            .unwrap()
            .with_mut(FloatingActionButtonMenuController::open);
        session.frames(3);
        click(&mut session, 60.0, 24.0);
        assert!(
            !probe
                .get()
                .state
                .unwrap()
                .with(FloatingActionButtonMenuController::is_expanded)
        );
        assert_eq!(
            probe.get().background.unwrap().get(),
            8,
            "dismissal must not click through"
        );
    }

    #[test]
    fn escape_closes_modal_menu_and_restores_focus_to_the_fab() {
        let mut ui = UiTest::new()
            .content(|| fixture(false, FloatingActionButtonMenuAlignment::End, 3))
            .viewport(400, 400);
        ui.frame();
        click(&mut ui, 356.0, 356.0);
        ui.frames(60);
        let tree = ui.accessibility_snapshot().unwrap();
        assert!(
            !tree
                .nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Background"))
        );
        let close = tree
            .nodes
            .iter()
            .find(|(_, node)| node.is_expanded() == Some(true))
            .expect("expanded close button")
            .0;
        assert_eq!(tree.focus, close);
        ui.press_key(tessera_ui::winit::keyboard::NamedKey::Escape);
        ui.frames(60);
        let tree = ui.accessibility_snapshot().unwrap();
        let open = tree
            .nodes
            .iter()
            .find(|(_, node)| node.is_expanded() == Some(false))
            .unwrap()
            .0;
        assert_eq!(tree.focus, open);
        assert!(
            tree.nodes
                .iter()
                .any(|(_, node)| node.label() == Some("Background"))
        );
    }

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn rendered_menu_restores_pixels_and_exposes_disclosure_state() {
        let probe = tessera_ui::testing::TestProbe::<FixtureHandles>::default();

        fn disclosure_states(renderer: &UiTest) -> Vec<bool> {
            let tree = renderer
                .accessibility_snapshot()
                .expect("accessibility tree");
            let mut states = Vec::new();
            for (_, node) in &tree.nodes {
                if let Some(expanded) = node.is_expanded() {
                    assert_eq!(node.has_popup(), Some(HasPopup::Menu));
                    states.push(expanded);
                }
            }
            assert_eq!(
                tree.nodes
                    .iter()
                    .filter(|(_, node)| node.role() == Role::MenuItem)
                    .count(),
                if states[0] { 3 } else { 0 },
                "only the open menu exposes action semantics"
            );
            assert_eq!(
                tree.nodes.iter().any(|(_, node)| node.role() == Role::Menu),
                states[0]
            );
            states
        }

        let mut renderer = UiTest::new()
            .viewport(400, 400)
            .rendered(crate::TesseraComponents)
            .content(|| {
                fixture(true, FloatingActionButtonMenuAlignment::End, 3).probe(probe.clone())
            });
        renderer.frames(3);
        let expanded = renderer.read_pixels();
        let corner = (335 * 400 + 335) * 4;
        let interior = (356 * 400 + 335) * 4;
        let contrast: u32 = (0..3)
            .map(|channel| expanded[corner + channel].abs_diff(expanded[interior + channel]) as u32)
            .sum();
        assert!(
            contrast > 32,
            "the expanded close button must have circular corners instead of a squircle"
        );
        assert_eq!(disclosure_states(&renderer), vec![true]);
        probe
            .get()
            .state
            .unwrap()
            .with_mut(FloatingActionButtonMenuController::close);
        renderer.frames(120);
        assert_ne!(expanded, renderer.read_pixels());
        assert_eq!(disclosure_states(&renderer), vec![false]);
        probe
            .get()
            .state
            .unwrap()
            .with_mut(FloatingActionButtonMenuController::open);
        renderer.frames(120);
        let reopened = renderer.read_pixels();
        crate::test_utils::assert_pixels_near(&expanded, &reopened, 400);
    }
}
