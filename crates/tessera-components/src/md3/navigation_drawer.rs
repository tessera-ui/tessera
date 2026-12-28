//! Navigation drawer surfaces and selectable destinations.
//!
//! ## Usage
//!
//! Organize primary destinations and account sections in spacious layouts.

use tessera_foundation::modifier::{InteractionState, ModifierExt as _, Padding, SelectableArgs};
use tessera_ui::{
    AxisConstraint, Callback, Color, ComputedData, Constraint, CursorEventContent, Dp,
    FocusRequester, LayoutResult, MeasurementError, Modifier, PointerEventPass, PointerInputScope,
    PressKeyEventType, Px, PxPosition, RenderSlot, State,
    accesskit::Role,
    launch,
    layout::{MeasureScope, Stack, layout},
    modifier::FocusModifierExt as _,
    provide_context, remember, tessera,
    time::Instant,
    use_context,
};

use crate::{
    alignment::CrossAxisAlignment,
    animation::{
        Motion, SelectionAnimation, animate_to, color_motion::ColorMotion, material_motion::Spec,
    },
    column::column,
    md3::{
        ripple_state::{RippleSpec, RippleState},
        side_sheet::{SideSheetController, SideSheetPosition, modal_side_sheet},
        surface::{SurfaceStyle, surface},
        text::text,
        theme::MaterialTheme,
    },
    row::row,
    shape_def::{RoundedCorner, Shape},
    spacer::spacer,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct InModalDrawerSheet(bool);

#[derive(Clone, Copy, PartialEq)]
struct DrawerColorMotion(ColorMotion);

impl DrawerColorMotion {
    fn new(color: Color) -> Self {
        Self(ColorMotion::new(color))
    }

    fn value(&self) -> Color {
        self.0.value()
    }
}

impl Motion for DrawerColorMotion {
    type Target = Color;

    fn is_settled_at(&self, color: &Color) -> bool {
        !self.0.is_animating() && self.0.value() == *color
    }

    fn retarget(&mut self, color: Color, now: Instant) {
        self.0.advance(now);
        self.0.retarget(color, Spec::FastEffects, now, false);
    }

    fn advance(&mut self, now: Instant) -> bool {
        self.0.advance(now);
        self.0.is_animating()
    }
}

#[derive(Clone, Copy, PartialEq)]
struct DrawerItemLayout {
    pill_fraction: f32,
}

impl tessera_ui::LayoutPolicy for DrawerItemLayout {
    fn measure(&self, input: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let children = input.children();
        let parent = *input.parent_constraint().as_ref();
        let width = parent.width.resolve_max().unwrap_or(Px::ZERO);
        let height = parent.height.clamp(Dp(56.0).to_px());
        let pill_width =
            Px((width.to_f32() * self.pill_fraction.max(0.0)).round() as i32).min(width);
        let pill_size = children[0].measure(
            input,
            &Constraint::new(
                AxisConstraint::exact(pill_width),
                AxisConstraint::exact(height),
            ),
        )?;
        let _ = children[1].measure(
            input,
            &Constraint::new(AxisConstraint::exact(width), AxisConstraint::exact(height)),
        )?;
        let mut result = LayoutResult::new(ComputedData { width, height });
        result.place_child(
            children[0],
            PxPosition::new((width - pill_size.width) / 2, Px::ZERO),
        );
        result.place_child(children[1], PxPosition::ZERO);
        Ok(result)
    }
}

/// Presentation of a navigation drawer surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NavigationDrawerStyle {
    /// A surface displayed alongside page content.
    #[default]
    Standard,
    /// A raised surface intended for a modal overlay.
    Modal,
}

/// # navigation_drawer
///
/// Arrange primary destinations on a 360dp navigation surface.
///
/// ## Usage
///
/// Provide persistent navigation or drawer content inside a modal side sheet.
///
/// ## Parameters
///
/// - `modifier` — drawer placement and optional height constraints.
/// - `style` — standard surface or raised modal surface treatment.
/// - `content` — destinations, headings, and separators in display order.
/// - `accessibility_label` — name announced for this navigation region.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::{navigation_drawer::{navigation_drawer, navigation_drawer_item}, theme::material_theme};
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn navigation() {
///     let selected = remember(|| 0usize);
///     material_theme().child(move || navigation_drawer().content(move || {
///         navigation_drawer_item()
///             .label("Inbox")
///             .selected(selected.get() == 0)
///             .on_click(move || selected.set(0));
///         navigation_drawer_item()
///             .label("Archive")
///             .selected(selected.get() == 1)
///             .on_click(move || selected.set(1));
///     }));
/// }
/// ```
#[tessera]
pub fn navigation_drawer(
    modifier: Option<Modifier>,
    style: Option<NavigationDrawerStyle>,
    content: Option<RenderSlot>,
    #[prop(into)] accessibility_label: Option<String>,
) {
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let in_modal_sheet = use_context::<InModalDrawerSheet>().is_some_and(|flag| flag.get().0);
    let modal = style.unwrap_or_default() == NavigationDrawerStyle::Modal;
    let round = RoundedCorner::manual(Dp(16.0), 2.0);
    let square = RoundedCorner::manual(Dp(0.0), 2.0);
    let container_color = if in_modal_sheet {
        Color::TRANSPARENT
    } else if modal {
        scheme.surface_container_low
    } else {
        scheme.surface
    };
    let shape = if in_modal_sheet {
        Shape::RECTANGLE
    } else {
        Shape::RoundedRectangle {
            top_left: square,
            top_right: round,
            bottom_right: round,
            bottom_left: square,
        }
    };
    surface()
        .modifier(
            modifier
                .unwrap_or_default()
                .width(Dp(360.0))
                .focus_group(None),
        )
        .style(container_color.into())
        .shape(shape)
        .elevation(if modal && !in_modal_sheet {
            Dp(1.0)
        } else {
            Dp(0.0)
        })
        .block_input(false)
        .accessibility_role(Role::Navigation)
        .accessibility_label_optional(accessibility_label)
        .child(move || {
            column()
                .modifier(
                    Modifier::new()
                        .fill_max_width()
                        .padding_symmetric(Dp(12.0), Dp(12.0)),
                )
                .children_shared(content.unwrap_or_else(RenderSlot::empty));
        });
}

/// # navigation_drawer_item
///
/// Show a selectable destination with an optional icon and trailing badge.
///
/// ## Usage
///
/// Switch between primary destinations while announcing the current selection.
///
/// ## Parameters
///
/// - `modifier` — additional layout and semantics.
/// - `label` — destination name.
/// - `selected` — whether this is the current destination.
/// - `enabled` — whether pointer and keyboard activation are available.
/// - `on_click` — destination activation callback.
/// - `icon` — optional 24dp leading icon.
/// - `badge` — optional trailing count or status.
#[tessera]
pub fn navigation_drawer_item(
    modifier: Option<Modifier>,
    #[prop(into)] label: Option<String>,
    selected: Option<bool>,
    enabled: Option<bool>,
    on_click: Option<Callback>,
    icon: Option<RenderSlot>,
    badge: Option<RenderSlot>,
) {
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();
    let scheme = theme.color_scheme;
    let selected = selected.unwrap_or(false);
    let enabled = enabled.unwrap_or(true);
    let label = label.unwrap_or_default();
    let selection_animation = remember(|| SelectionAnimation::new(selected));
    launch(selected, animate_to(selection_animation, selected));
    let pill_fraction = selection_animation.with(SelectionAnimation::progress);
    let pill_alpha = selection_animation.with(SelectionAnimation::effects_progress);

    let target_foreground = if !enabled {
        scheme.on_surface.with_alpha(0.38)
    } else if selected {
        scheme.on_secondary_container
    } else {
        scheme.on_surface_variant
    };
    let color_motion = remember(|| DrawerColorMotion::new(target_foreground));
    if !enabled && color_motion.with(|m| !m.is_settled_at(&target_foreground)) {
        color_motion.set(DrawerColorMotion::new(target_foreground));
    }
    launch(
        target_foreground,
        animate_to(color_motion, target_foreground),
    );
    let foreground = color_motion.with(DrawerColorMotion::value);

    let interaction = remember(InteractionState::new);
    let ripple = remember(RippleState::new);
    let focus = remember(FocusRequester::new).get();
    let modifier = modifier
        .unwrap_or_default()
        .fill_max_width()
        .height(Dp(56.0))
        .selectable(SelectableArgs {
            selected,
            enabled,
            on_click: on_click.unwrap_or_default(),
            role: Some(Role::Tab),
            label: Some(label.clone()),
            interaction_state: Some(interaction),
            focus_requester: Some(focus),
            on_press: Some(
                (move |ctx: tessera_foundation::modifier::PointerEventContext| {
                    ripple.with_mut(|state| {
                        state.start_animation_with_spec(
                            ctx.normalized_pos,
                            ctx.size,
                            RippleSpec {
                                bounded: true,
                                radius: None,
                            },
                            ctx.timestamp,
                        )
                    });
                })
                .into(),
            ),
            on_release: Some(
                (move |_ctx| {
                    ripple.with_mut(|state| state.release());
                })
                .into(),
            ),
            ..Default::default()
        });
    let pill_color = scheme.secondary_container.with_alpha(pill_alpha);
    surface()
        .modifier(modifier)
        .style(Color::TRANSPARENT.into())
        .content_color(foreground)
        .shape(Shape::CAPSULE)
        .enabled(enabled)
        .block_input(false)
        .interaction_state(interaction)
        .focus_requester(focus)
        .show_focus_indicator(true)
        .ripple_state(ripple)
        .ripple_color(foreground)
        .child(move || {
            let label = label.clone();
            layout(DrawerItemLayout { pill_fraction }).child(move || {
                surface()
                    .style(SurfaceStyle::Filled { color: pill_color })
                    .shape(Shape::CAPSULE)
                    .show_state_layer(false)
                    .show_ripple(false)
                    .block_input(false)
                    .child(|| {});
                let label = label.clone();
                row()
                    .modifier(Modifier::new().fill_max_size().padding(Padding::new(
                        Dp(16.0),
                        Dp::ZERO,
                        Dp(24.0),
                        Dp::ZERO,
                    )))
                    .cross_axis_alignment(CrossAxisAlignment::Center)
                    .children(move || {
                        if let Some(icon) = &icon {
                            icon.render();
                            spacer().modifier(Modifier::new().width(Dp(12.0)));
                        }
                        text(label.clone())
                            .style(theme.typography.label_large)
                            .color(foreground);
                        spacer().modifier(Modifier::new().weight(1.0));
                        if let Some(badge) = &badge {
                            spacer().modifier(Modifier::new().width(Dp(12.0)));
                            provide_context(theme.typography.label_large, || {
                                badge.render();
                            });
                        }
                    });
            });
        });
}

async fn drawer_edge_open_detector(
    mut scope: PointerInputScope,
    controller: State<SideSheetController>,
) {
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
        if controller.with(SideSheetController::is_open) {
            continue;
        }
        let Some(start) = down.position else { continue };
        let local_start = down.local_to_window.inverse_point(start);
        if local_start.x > Dp(24.0).to_pixels_f32() {
            continue;
        }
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
                CursorEventContent::Cancelled(_) | CursorEventContent::Released(_) => break,
                CursorEventContent::Moved(point) => {
                    let travel = point - start;
                    if travel.y.abs() > travel.x.abs() && travel.y.abs() >= Dp(8.0).to_pixels_f32()
                    {
                        break;
                    }
                    if travel.x >= Dp(20.0).to_pixels_f32() {
                        let main_event = scope.await_pointer_event(PointerEventPass::Main).await;
                        if main_event.is_cancelled() {
                            return;
                        }
                        if let Some(mut main_change) =
                            main_event.changes.into_iter().find(|change| {
                                change.pointer_id == down.change.pointer_id && !change.is_consumed()
                            })
                        {
                            controller.with_mut(SideSheetController::open);
                            main_change.consume();
                        }
                        break;
                    }
                }
                _ => {}
            }
        }
    }
}

/// # modal_navigation_drawer
///
/// Present a 360dp Material 3 modal navigation drawer over main content with
/// slide motion, scrim dismissal, horizontal drag-to-close, top/bottom-pinned
/// predictive back, and optional start-edge swipe-to-open.
///
/// ## Usage
///
/// Wrap primary screen content on compact or medium viewports so users can open
/// navigation destinations from a menu button or a 24dp start-edge swipe.
///
/// ## Parameters
///
/// - `controller` — shared visibility and motion controller.
/// - `accessibility_label` — accessible name announced for the modal drawer.
/// - `on_close_request` — optional dismissal callback; defaults to closing
///   `controller`.
/// - `gestures_enabled` — whether a 24dp start-edge rightward swipe opens the
///   drawer when closed; `true` by default.
/// - `drawer_content` — destinations, headings, and dividers inside the drawer.
/// - `content` — main screen content rendered behind the modal drawer.
///
/// ## Examples
///
/// ```
/// use tessera_components::md3::{
///     navigation_drawer::{modal_navigation_drawer, navigation_drawer_item},
///     side_sheet::SideSheetController,
///     text::text,
///     theme::material_theme,
/// };
/// use tessera_ui::{remember, tessera};
///
/// #[tessera]
/// fn app_shell() {
///     let drawer = remember(|| SideSheetController::new(false));
///     material_theme().child(move || {
///         modal_navigation_drawer(drawer)
///             .accessibility_label("Navigation")
///             .drawer_content(move || {
///                 navigation_drawer_item()
///                     .label("Inbox")
///                     .selected(true)
///                     .on_click(move || drawer.with_mut(SideSheetController::close));
///             })
///             .content(|| text("Inbox messages"));
///     });
/// }
/// ```
#[tessera]
pub fn modal_navigation_drawer(
    controller: State<SideSheetController>,
    #[prop(into)] accessibility_label: Option<String>,
    on_close_request: Option<Callback>,
    gestures_enabled: Option<bool>,
    drawer_content: Option<RenderSlot>,
    content: Option<RenderSlot>,
) {
    let gestures_enabled = gestures_enabled.unwrap_or(true);
    let content = content.unwrap_or_else(RenderSlot::empty);
    let drawer_content = drawer_content.unwrap_or_else(RenderSlot::empty);
    let host_modifier = if gestures_enabled {
        Modifier::new()
            .fill_max_size()
            .pointer_input(controller, move |scope| {
                drawer_edge_open_detector(scope, controller)
            })
    } else {
        Modifier::new().fill_max_size()
    };
    layout(Stack).modifier(host_modifier).child(move || {
        content.render();
        let label = accessibility_label.clone();
        modal_side_sheet(controller)
            .position(SideSheetPosition::Start)
            .max_width(Dp(360.0))
            .content_padding(Dp::ZERO)
            .accessibility_label_optional(label.clone())
            .on_close_request_optional(on_close_request)
            .side_sheet_content(move || {
                provide_context(InModalDrawerSheet(true), move || {
                    navigation_drawer()
                        .modifier(Modifier::new().fill_max_height())
                        .style(NavigationDrawerStyle::Modal)
                        .content_shared(drawer_content);
                });
            });
    });
}

#[cfg(test)]
mod tests {

    use tessera_foundation::modifier::SemanticsArgs;
    use tessera_ui::{PxPosition, State, testing::UiTest};

    use crate::{md3::theme::material_theme, modifier::ModifierExt as _};

    use super::*;

    #[tessera]
    fn fixture(output: tessera_ui::testing::TestProbe<Option<State<usize>>>) {
        let selected = remember(|| 0usize);
        output.set(Some(selected));
        material_theme().child(move || {
            column().children(move || {
                navigation_drawer()
                    .modifier(Modifier::new().semantics(SemanticsArgs {
                        test_tag: Some("drawer".into()),
                        ..Default::default()
                    }))
                    .content(move || {
                        navigation_drawer_item()
                            .label("Inbox")
                            .selected(selected.get() == 0)
                            .on_click(move || selected.set(0));
                        navigation_drawer_item()
                            .label("Saved")
                            .badge(|| {
                                text("24").modifier(Modifier::new().semantics(SemanticsArgs {
                                    test_tag: Some("saved-badge".into()),
                                    ..Default::default()
                                }));
                            })
                            .selected(selected.get() == 1)
                            .modifier(Modifier::new().semantics(SemanticsArgs {
                                test_tag: Some("saved".into()),
                                ..Default::default()
                            }))
                            .on_click(move || selected.set(1));
                        navigation_drawer_item()
                            .label("Disabled")
                            .enabled(false)
                            .modifier(Modifier::new().semantics(SemanticsArgs {
                                test_tag: Some("disabled".into()),
                                ..Default::default()
                            }))
                            .on_click(move || selected.set(2));
                    });
            });
        });
    }

    #[test]
    fn destinations_keep_token_bounds_select_and_ignore_disabled_input() {
        let output = tessera_ui::testing::TestProbe::default();
        let mut session = UiTest::new()
            .content(|| fixture(output.clone()))
            .viewport(400, 400);
        let snapshot = session.frame();
        snapshot.node("saved").size(336, 56);
        let saved = snapshot.node("saved").bounds();
        let badge = snapshot.node("saved-badge").bounds();
        let drawer = snapshot.node("drawer").bounds();
        assert_eq!(
            (saved.x + saved.width - badge.x - badge.width).to_f32(),
            24.0
        );
        assert_eq!(
            (drawer.x + drawer.width - badge.x - badge.width).to_f32(),
            36.0
        );
        let disabled = snapshot.node("disabled").bounds();
        for bounds in [saved, disabled] {
            session.click_at(PxPosition::from_f32_xy(
                bounds.x.to_f32() + 100.0,
                bounds.y.to_f32() + 28.0,
            ));
            session.frames(1);
            assert_eq!(output.get().unwrap().get(), 1);
        }
    }

    #[tessera]
    fn shape_fixture() {
        material_theme()
            .theme(|| {
                let mut theme = MaterialTheme::default();
                theme.color_scheme.surface = tessera_ui::Color::BLACK;
                theme
            })
            .child(|| {
                column()
                    .modifier(
                        Modifier::new()
                            .fill_max_size()
                            .background(tessera_ui::Color::WHITE),
                    )
                    .children(|| {
                        navigation_drawer().modifier(Modifier::new().height(Dp(100.0)));
                    });
            });
    }

    #[test]
    #[ignore = "Requires a native GPU adapter to verify navigation drawer corner pixels"]
    fn standard_drawer_rounds_only_the_ending_corners() {
        let mut renderer = tessera_ui::testing::UiTest::new()
            .viewport(400, 120)
            .rendered(crate::TesseraComponents)
            .content(shape_fixture);
        renderer.frames(3);
        let pixels = renderer.read_pixels();
        let pixel = |x: usize, y: usize| -> [u8; 4] {
            let offset = (y * 400 + x) * 4;
            pixels[offset..offset + 4].try_into().unwrap()
        };
        for (x, y) in [(0, 0), (0, 99), (343, 0), (343, 99), (359, 16), (359, 83)] {
            assert_eq!(pixel(x, y), [0, 0, 0, 255]);
        }
        for (x, y) in [(359, 0), (359, 99), (356, 2), (356, 97)] {
            assert_eq!(pixel(x, y), [255; 4]);
        }
    }

    #[tessera]
    fn modal_drawer_fixture(
        probe: tessera_ui::testing::TestProbe<Option<State<SideSheetController>>>,
    ) {
        let drawer = remember(|| SideSheetController::new(false));
        probe.set(Some(drawer));
        material_theme().child(move || {
            modal_navigation_drawer(drawer)
                .accessibility_label("App navigation")
                .drawer_content(move || {
                    navigation_drawer_item()
                        .label("Inbox")
                        .selected(true)
                        .on_click(move || drawer.with_mut(SideSheetController::close));
                })
                .content(|| {
                    spacer().modifier(Modifier::new().fill_max_size());
                });
        });
    }

    #[test]
    fn modal_navigation_drawer_opens_via_start_edge_swipe_and_closes_on_predictive_back() {
        let probe = tessera_ui::testing::TestProbe::default();
        let mut session = UiTest::new()
            .viewport(400, 640)
            .content(|| modal_drawer_fixture(probe.clone()));
        session.frame();
        let controller = probe.get().expect("mounted drawer controller");
        assert!(!session.run(|| controller.with(SideSheetController::is_open)));

        session.touch_start(1, PxPosition::from_f32_xy(8.0, 320.0));
        session.frames(1);
        session.touch_move(1, PxPosition::from_f32_xy(44.0, 322.0));
        session.frames(1);
        session.touch_end(1);
        session.frames(24);
        assert!(session.run(|| controller.with(SideSheetController::is_open)));

        session.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Started(
            tessera_ui::system_back::BackSwipeEdge::Left,
        ));
        session.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Progress {
            progress: 1.0,
            edge: tessera_ui::system_back::BackSwipeEdge::Left,
        });
        session.frames(1);
        assert!(session.run(|| controller.with(SideSheetController::is_open)));

        session.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Committed);
        session.frames(1);
        assert!(!session.run(|| controller.with(SideSheetController::is_open)));
    }
}
