//! Search bar component - capture queries with optional suggestion content.
//!
//! ## Usage
//!
//! Use to collect search queries and show suggestions or results as the user
//! types.
use tessera_foundation::modifier::{ModifierExt as _, SemanticsArgs};
use tessera_ui::{
    CallbackWith, Color, ComputedData, CursorEventContent, Dp, KeyboardInput,
    KeyboardInputModifierNode, LayoutCoordinates, LayoutPolicy, LayoutResult, MeasurementError,
    Modifier, PointerInput, PointerInputModifierNode, PressKeyEventType, Px, PxPosition,
    RenderSlot, State, focus, launch, launch_once,
    layout::{MeasureScope, Stack, layout},
    modifier::{FocusModifierExt as _, ModifierCapabilityExt as _},
    remember,
    system_back::{SystemBackEvent, system_back_handler},
    tessera, use_context, visual_layer, winit,
};

use crate::{
    alignment::{Alignment, CrossAxisAlignment},
    animation::{
        Motion as _, animate_to, run_frames,
        shape_motion::ShapeMotion,
        visibility_motion::{
            BackPreviewMotion, MainContainerBackPose, VisibilityMotion, main_container_back_pose,
        },
    },
    boxed::boxed,
    column::column,
    md3::{
        divider::horizontal_divider,
        surface::surface,
        text_field::{TextFieldDefaults, TextFieldLineLimit, text_field},
        text_input::TextInputController,
        theme::MaterialTheme,
    },
    pos_misc::is_position_inside_bounds,
    row::row,
    shape_def::Shape,
    spacer::spacer,
};

const DEFAULT_RESULTS_PADDING: Dp = Dp(16.0);

/// Color values used by search bars.
#[derive(Clone, PartialEq, Copy, Debug)]
pub struct SearchBarColors {
    /// Container color for the search bar and results surface.
    pub container_color: Color,
    /// Divider color between the input field and results content.
    pub divider_color: Color,
}

impl Default for SearchBarColors {
    fn default() -> Self {
        SearchBarColors {
            container_color: Color::new(0.9, 0.9, 0.9, 1.0),
            divider_color: Color::new(0.5, 0.5, 0.5, 1.0),
        }
    }
}

/// Defaults for search bars.
pub struct SearchBarDefaults;

impl SearchBarDefaults {
    /// Default height for the search input field.
    pub const INPUT_HEIGHT: Dp = Dp(56.0);
    /// Default tonal elevation for search bars.
    pub const TONAL_ELEVATION: Dp = Dp(0.0);
    /// Default shadow elevation for search bars.
    pub const SHADOW_ELEVATION: Dp = Dp(0.0);
    /// Default gap between a docked input field and its results surface.
    pub const DOCKED_DROPDOWN_GAP: Dp = Dp(2.0);
    /// Default rounded corner radius for a docked results surface.
    pub const DOCKED_DROPDOWN_RADIUS: Dp = Dp(12.0);

    /// Default shape for a collapsed search input field.
    pub fn input_shape() -> Shape {
        Shape::CAPSULE
    }

    /// Default shape for a docked search bar container.
    pub fn docked_shape() -> Shape {
        Shape::rounded_rectangle(Dp(28.0))
    }

    /// Default shape for a docked results surface.
    pub fn docked_dropdown_shape() -> Shape {
        Shape::rounded_rectangle(Self::DOCKED_DROPDOWN_RADIUS)
    }

    /// Default colors for search bars.
    pub fn colors() -> SearchBarColors {
        SearchBarColors::default()
    }
}

#[derive(Clone, PartialEq)]
struct SearchBarProps {
    modifier: Modifier,
    enabled: bool,
    read_only: bool,
    placeholder: Option<String>,
    leading_icon: Option<RenderSlot>,
    trailing_icon: Option<RenderSlot>,
    on_query_change: Option<CallbackWith<String, String>>,
    on_search: Option<CallbackWith<String, ()>>,
    on_active_change: Option<CallbackWith<bool, ()>>,
    shape: Shape,
    colors: SearchBarColors,
    results_container_color: Option<Color>,
    tonal_elevation: Dp,
    shadow_elevation: Dp,
    dropdown_shape: Shape,
    dropdown_gap: Dp,
    show_divider: bool,
    content_padding: Dp,
    controller: Option<State<SearchBarController>>,
    content: Option<RenderSlot>,
}

impl Default for SearchBarProps {
    fn default() -> Self {
        Self {
            modifier: Modifier::new(),
            enabled: true,
            read_only: false,
            placeholder: None,
            leading_icon: None,
            trailing_icon: None,
            on_query_change: None,
            on_search: None,
            on_active_change: None,
            shape: SearchBarDefaults::input_shape(),
            colors: SearchBarDefaults::colors(),
            results_container_color: None,
            tonal_elevation: SearchBarDefaults::TONAL_ELEVATION,
            shadow_elevation: SearchBarDefaults::SHADOW_ELEVATION,
            dropdown_shape: SearchBarDefaults::docked_dropdown_shape(),
            dropdown_gap: SearchBarDefaults::DOCKED_DROPDOWN_GAP,
            show_divider: true,
            content_padding: DEFAULT_RESULTS_PADDING,
            controller: None,
            content: None,
        }
    }
}

/// Controller for search bars, managing active state and the current query.
#[derive(Clone, PartialEq)]
pub struct SearchBarController {
    is_active: bool,
    query: String,
}

impl SearchBarController {
    /// Creates a new controller.
    pub fn new(initial_active: bool) -> Self {
        Self {
            is_active: initial_active,
            query: String::new(),
        }
    }

    /// Opens the search bar.
    pub fn open(&mut self) {
        self.is_active = true;
    }

    /// Closes the search bar.
    pub fn close(&mut self) {
        self.is_active = false;
    }

    /// Toggles the active state.
    pub fn toggle(&mut self) {
        self.is_active = !self.is_active;
    }

    /// Returns whether the search bar is active.
    pub fn is_active(&self) -> bool {
        self.is_active
    }

    /// Updates the stored query.
    pub fn set_query(&mut self, query: impl Into<String>) {
        self.query = query.into();
    }

    /// Returns the current query.
    pub fn query(&self) -> &str {
        &self.query
    }
}

impl Default for SearchBarController {
    fn default() -> Self {
        Self::new(false)
    }
}

#[derive(Clone, PartialEq, Copy, Default)]
enum SearchBarLayoutKind {
    #[default]
    FullScreen,
    Docked,
}

/// # search_bar
///
/// Show a full-screen search bar that expands to display results.
///
/// ## Usage
///
/// Use for immersive search flows where results take over the screen.
///
/// ## Parameters
///
/// - `modifier` - modifier chain applied to the search bar container.
/// - `enabled` - whether the input is enabled.
/// - `read_only` - whether the input is read-only.
/// - `placeholder` - input hint and accessible name for the search field.
/// - `leading_icon` - optional leading icon slot.
/// - `trailing_icon` - optional trailing icon slot.
/// - `on_query_change` - optional callback for query changes.
/// - `on_search` - optional callback invoked when the query is submitted.
/// - `on_active_change` - optional callback invoked when active state changes.
/// - `shape` - shape used for the search input.
/// - `colors` - search bar color configuration.
/// - `results_container_color` - results surface color, matching the input by
///   default.
/// - `tonal_elevation` - tonal elevation for the search container.
/// - `shadow_elevation` - shadow elevation for the search container.
/// - `dropdown_shape` - shape used for docked result surfaces.
/// - `dropdown_gap` - gap between a docked field and its results.
/// - `show_divider` - show the results divider; disable for separated contained
///   surfaces.
/// - `content_padding` - padding inside the result surface.
/// - `controller` - optional external controller for active/query state.
/// - `content` - optional results content slot.
///
/// ## Examples
///
/// ```
/// # use tessera_ui::tessera;
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// # #[tessera]
/// # fn component() {
/// use tessera_components::md3::{search::{SearchBarController, search_bar}, text::text};
/// use tessera_ui::remember;
/// material_theme()
///     .theme(|| MaterialTheme::default())
///     .child(|| {
///         search_bar()
///             .controller(remember(|| SearchBarController::new(true)))
///             .content(|| text("Recent searches"));
///     });
/// # }
/// ```
#[tessera]
pub fn search_bar(
    modifier: Option<Modifier>,
    enabled: Option<bool>,
    read_only: Option<bool>,
    #[prop(into)] placeholder: Option<String>,
    leading_icon: Option<RenderSlot>,
    trailing_icon: Option<RenderSlot>,
    on_query_change: Option<CallbackWith<String, String>>,
    on_search: Option<CallbackWith<String, ()>>,
    on_active_change: Option<CallbackWith<bool, ()>>,
    shape: Option<Shape>,
    colors: Option<SearchBarColors>,
    results_container_color: Option<Color>,
    tonal_elevation: Option<Dp>,
    shadow_elevation: Option<Dp>,
    dropdown_shape: Option<Shape>,
    dropdown_gap: Option<Dp>,
    show_divider: Option<bool>,
    content_padding: Option<Dp>,
    controller: Option<State<SearchBarController>>,
    content: Option<RenderSlot>,
) {
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let args = resolve_search_bar(
        modifier,
        enabled,
        read_only,
        placeholder,
        leading_icon,
        trailing_icon,
        on_query_change,
        on_search,
        on_active_change,
        shape,
        colors,
        results_container_color,
        tonal_elevation,
        shadow_elevation,
        dropdown_shape,
        dropdown_gap,
        show_divider,
        content_padding,
        controller,
        content,
        scheme,
    );
    mount_search_bar(args, SearchBarLayoutKind::FullScreen);
}

#[allow(clippy::too_many_arguments)]
fn resolve_search_bar(
    modifier: Option<Modifier>,
    enabled: Option<bool>,
    read_only: Option<bool>,
    placeholder: Option<String>,
    leading_icon: Option<RenderSlot>,
    trailing_icon: Option<RenderSlot>,
    on_query_change: Option<CallbackWith<String, String>>,
    on_search: Option<CallbackWith<String, ()>>,
    on_active_change: Option<CallbackWith<bool, ()>>,
    shape: Option<Shape>,
    colors: Option<SearchBarColors>,
    results_container_color: Option<Color>,
    tonal_elevation: Option<Dp>,
    shadow_elevation: Option<Dp>,
    dropdown_shape: Option<Shape>,
    dropdown_gap: Option<Dp>,
    show_divider: Option<bool>,
    content_padding: Option<Dp>,
    controller: Option<State<SearchBarController>>,
    content: Option<RenderSlot>,
    scheme: crate::md3::theme::MaterialColorScheme,
) -> SearchBarProps {
    let modifier = modifier.unwrap_or_default();
    let enabled = enabled.unwrap_or(true);
    let read_only = read_only.unwrap_or(false);
    let shape = shape.unwrap_or(SearchBarDefaults::docked_shape());
    let colors = colors.unwrap_or(SearchBarColors {
        container_color: scheme.surface_container_high,
        divider_color: scheme.outline,
    });
    let defaults = SearchBarProps::default();
    let tonal_elevation = tonal_elevation.unwrap_or(defaults.tonal_elevation);
    let shadow_elevation = shadow_elevation.unwrap_or(defaults.shadow_elevation);
    let dropdown_shape = dropdown_shape.unwrap_or(defaults.dropdown_shape);
    let dropdown_gap = dropdown_gap.unwrap_or(defaults.dropdown_gap);
    let show_divider = show_divider.unwrap_or(defaults.show_divider);
    let content_padding = content_padding.unwrap_or(defaults.content_padding);
    SearchBarProps {
        modifier,
        enabled,
        read_only,
        placeholder,
        leading_icon,
        trailing_icon,
        on_query_change,
        on_search,
        on_active_change,
        shape,
        colors,
        results_container_color,
        tonal_elevation,
        shadow_elevation,
        dropdown_shape,
        dropdown_gap,
        show_divider,
        content_padding,
        controller,
        content,
    }
}

/// # docked_search_bar
///
/// Show a docked search bar with a results surface below the input.
///
/// ## Usage
///
/// Use for search experiences embedded within existing layouts.
///
/// ## Parameters
///
/// - Parameters are the same as [`search_bar`], but docked results render below
///   the field instead of taking over the screen.
///
/// ## Examples
///
/// ```
/// # use tessera_ui::tessera;
/// # use tessera_components::md3::theme::{MaterialTheme, material_theme};
/// # #[tessera]
/// # fn component() {
/// use tessera_components::md3::{search::{SearchBarController, docked_search_bar}, text::text};
/// use tessera_ui::remember;
/// material_theme()
///     .theme(|| MaterialTheme::default())
///     .child(|| {
///         docked_search_bar()
///             .controller(remember(|| SearchBarController::new(true)))
///             .content(|| text("Search results"));
///     });
/// # }
/// ```
#[tessera]
pub fn docked_search_bar(
    modifier: Option<Modifier>,
    enabled: Option<bool>,
    read_only: Option<bool>,
    #[prop(into)] placeholder: Option<String>,
    leading_icon: Option<RenderSlot>,
    trailing_icon: Option<RenderSlot>,
    on_query_change: Option<CallbackWith<String, String>>,
    on_search: Option<CallbackWith<String, ()>>,
    on_active_change: Option<CallbackWith<bool, ()>>,
    shape: Option<Shape>,
    colors: Option<SearchBarColors>,
    results_container_color: Option<Color>,
    tonal_elevation: Option<Dp>,
    shadow_elevation: Option<Dp>,
    dropdown_shape: Option<Shape>,
    dropdown_gap: Option<Dp>,
    show_divider: Option<bool>,
    content_padding: Option<Dp>,
    controller: Option<State<SearchBarController>>,
    content: Option<RenderSlot>,
) {
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let args = resolve_search_bar(
        modifier,
        enabled,
        read_only,
        placeholder,
        leading_icon,
        trailing_icon,
        on_query_change,
        on_search,
        on_active_change,
        shape,
        colors,
        results_container_color,
        tonal_elevation,
        shadow_elevation,
        dropdown_shape,
        dropdown_gap,
        show_divider,
        content_padding,
        controller,
        content,
        scheme,
    );
    mount_search_bar(args, SearchBarLayoutKind::Docked);
}

#[tessera]
fn mount_search_bar(args: SearchBarProps, kind: SearchBarLayoutKind) {
    let mut args = args;
    let controller = if let Some(controller) = args.controller {
        controller
    } else {
        remember(SearchBarController::default)
    };
    args.controller = Some(controller);
    let render_args = build_search_bar_props(args, kind);
    let modifier = render_args.modifier.clone();
    layout(Stack).modifier(modifier).child(move || {
        search_bar_inner()
            .kind(render_args.kind)
            .enabled(render_args.enabled)
            .read_only(render_args.read_only)
            .shape(render_args.shape)
            .colors(render_args.colors)
            .results_container_color_optional(render_args.results_container_color)
            .tonal_elevation(render_args.tonal_elevation)
            .shadow_elevation(render_args.shadow_elevation)
            .dropdown_shape(render_args.dropdown_shape)
            .dropdown_gap(render_args.dropdown_gap)
            .show_divider(render_args.show_divider)
            .content_padding(render_args.content_padding)
            .controller(render_args.controller)
            .content_shared(render_args.content)
            .on_query_change_shared(render_args.on_query_change)
            .on_search_shared(render_args.on_search)
            .on_active_change_shared(render_args.on_active_change)
            .placeholder_optional(render_args.placeholder.clone())
            .leading_icon_optional(render_args.leading_icon)
            .trailing_icon_optional(render_args.trailing_icon);
    });
}

fn build_search_bar_props(args: SearchBarProps, kind: SearchBarLayoutKind) -> SearchBarRenderArgs {
    let content = args.content.unwrap_or_else(RenderSlot::empty);
    let controller = args
        .controller
        .expect("build_search_bar_props requires controller to be set");

    SearchBarRenderArgs {
        kind,
        modifier: args.modifier,
        enabled: args.enabled,
        read_only: args.read_only,
        placeholder: args.placeholder,
        leading_icon: args.leading_icon,
        trailing_icon: args.trailing_icon,
        on_query_change: args.on_query_change.unwrap_or_else(CallbackWith::identity),
        on_search: args.on_search.unwrap_or_else(CallbackWith::default_value),
        on_active_change: args
            .on_active_change
            .unwrap_or_else(CallbackWith::default_value),
        shape: args.shape,
        colors: args.colors,
        results_container_color: args.results_container_color,
        tonal_elevation: args.tonal_elevation,
        shadow_elevation: args.shadow_elevation,
        dropdown_shape: args.dropdown_shape,
        dropdown_gap: args.dropdown_gap,
        show_divider: args.show_divider,
        content_padding: args.content_padding,
        controller,
        content,
    }
}

#[derive(Clone)]
struct SearchBarRenderArgs {
    kind: SearchBarLayoutKind,
    modifier: Modifier,
    enabled: bool,
    read_only: bool,
    placeholder: Option<String>,
    leading_icon: Option<RenderSlot>,
    trailing_icon: Option<RenderSlot>,
    on_query_change: CallbackWith<String, String>,
    on_search: CallbackWith<String, ()>,
    on_active_change: CallbackWith<bool, ()>,
    shape: Shape,
    colors: SearchBarColors,
    results_container_color: Option<Color>,
    tonal_elevation: Dp,
    shadow_elevation: Dp,
    dropdown_shape: Shape,
    dropdown_gap: Dp,
    show_divider: bool,
    content_padding: Dp,
    controller: State<SearchBarController>,
    content: RenderSlot,
}

#[derive(Clone, PartialEq)]
struct SearchResultsSurfaceArgs {
    kind: SearchBarLayoutKind,
    container_color: Color,
    divider_color: Color,
    show_divider: bool,
    dropdown_shape: Shape,
    tonal_elevation: Dp,
    shadow_elevation: Dp,
    content_padding: Dp,
    content: RenderSlot,
}

#[derive(Clone, Copy)]
struct SearchInteractionModifier {
    enabled: bool,
    controller: State<SearchBarController>,
    input_controller: State<TextInputController>,
    on_active_change: CallbackWith<bool>,
    on_search: CallbackWith<String>,
}

impl PointerInputModifierNode for SearchInteractionModifier {
    fn on_pointer_input(&self, input: PointerInput<'_>) {
        let within_bounds = input
            .cursor_position_rel
            .map(|pos| is_position_inside_bounds(input.computed_data, pos))
            .unwrap_or(false);
        if self.enabled
            && within_bounds
            && input.pointer_changes.iter().any(|change| {
                !change.is_consumed()
                    && matches!(
                        change.content,
                        CursorEventContent::Pressed(PressKeyEventType::Left)
                    )
            })
            && !self.controller.with(SearchBarController::is_active)
        {
            self.controller.with_mut(SearchBarController::open);
            self.on_active_change.call(true);
        }
    }
}

impl KeyboardInputModifierNode for SearchInteractionModifier {
    fn on_keyboard_input(&self, mut input: KeyboardInput<'_>) {
        if !self.enabled || !self.controller.with(SearchBarController::is_active) {
            return;
        }
        let mut handled = false;
        for event in input.keyboard_events.iter() {
            if event.state != winit::event::ElementState::Pressed {
                continue;
            }
            let logical_key = crate::text_edit_core::effective_logical_key(event);
            if matches!(
                event.physical_key,
                winit::keyboard::PhysicalKey::Code(winit::keyboard::KeyCode::Escape)
            ) || logical_key == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Escape)
            {
                self.controller.with_mut(SearchBarController::close);
                self.on_active_change.call(false);
                handled = true;
            } else if (matches!(
                event.physical_key,
                winit::keyboard::PhysicalKey::Code(
                    winit::keyboard::KeyCode::Enter | winit::keyboard::KeyCode::NumpadEnter,
                )
            ) || logical_key
                == winit::keyboard::Key::Named(winit::keyboard::NamedKey::Enter))
                && self.input_controller.with(|input| {
                    input.focus_handler().is_focused() && input.composition().is_none()
                })
            {
                self.on_search
                    .call(self.controller.with(|c| c.query().to_owned()));
                handled = true;
            }
        }
        if handled {
            input.block_keyboard();
        }
    }
}

#[tessera]
fn search_bar_inner(
    kind: Option<SearchBarLayoutKind>,
    enabled: Option<bool>,
    read_only: Option<bool>,
    #[prop(into)] placeholder: Option<String>,
    leading_icon: Option<RenderSlot>,
    trailing_icon: Option<RenderSlot>,
    on_query_change: Option<CallbackWith<String, String>>,
    on_search: Option<CallbackWith<String, ()>>,
    on_active_change: Option<CallbackWith<bool, ()>>,
    shape: Option<Shape>,
    colors: Option<SearchBarColors>,
    results_container_color: Option<Color>,
    tonal_elevation: Option<Dp>,
    shadow_elevation: Option<Dp>,
    dropdown_shape: Option<Shape>,
    dropdown_gap: Option<Dp>,
    show_divider: Option<bool>,
    content_padding: Option<Dp>,
    controller: Option<State<SearchBarController>>,
    content: Option<RenderSlot>,
) {
    let kind = kind.expect("search_bar_inner requires kind");
    let enabled = enabled.expect("search_bar_inner requires enabled");
    let read_only = read_only.expect("search_bar_inner requires read_only");
    let shape = shape.expect("search_bar_inner requires shape");
    let colors = colors.expect("search_bar_inner requires colors");
    let tonal_elevation = tonal_elevation.expect("search_bar_inner requires tonal_elevation");
    let shadow_elevation = shadow_elevation.expect("search_bar_inner requires shadow_elevation");
    let dropdown_shape = dropdown_shape.expect("search_bar_inner requires dropdown_shape");
    let dropdown_gap = dropdown_gap.expect("search_bar_inner requires dropdown_gap");
    let show_divider = show_divider.expect("search_bar_inner requires show_divider");
    let content_padding = content_padding.expect("search_bar_inner requires content_padding");
    let controller = controller.expect("search_bar_inner requires controller");
    let content = content.expect("search_bar_inner requires content");
    let on_query_change = on_query_change.expect("search_bar_inner requires on_query_change");
    let on_search = on_search.expect("search_bar_inner requires on_search");
    let on_active_change = on_active_change.expect("search_bar_inner requires on_active_change");
    let theme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get();

    let font_size = theme.typography.body_large.font_size;
    let line_height = theme.typography.body_large.line_height;
    let input_controller = remember(|| TextInputController::new(font_size, line_height));
    let synced_query = remember(String::new);
    let is_active = controller.with(SearchBarController::is_active);
    let was_active = remember(|| is_active);
    let back_motion = remember(BackPreviewMotion::new);
    let expand_motion = remember(|| VisibilityMotion::new(is_active, true));
    let container_size = remember(|| None::<(f32, f32)>);
    if was_active.get() != is_active {
        was_active.set(is_active);
        expand_motion.with_mut(|motion| motion.request(is_active));
        if is_active {
            back_motion.with_mut(BackPreviewMotion::on_open);
        } else {
            back_motion.with_mut(BackPreviewMotion::on_close);
        }
    }

    system_back_handler(enabled && is_active).on_back(move |event| {
        back_motion.with_mut(|motion| motion.preview_back(event));
        if event == SystemBackEvent::Committed {
            controller.with_mut(SearchBarController::close);
            on_active_change.call(false);
            focus::defer_keyboard_until_layout();
        }
    });

    let expand_sample = expand_motion.with(VisibilityMotion::sample);
    if expand_sample.active {
        launch_once(run_frames(expand_motion, |motion, now| motion.advance(now)));
    }
    let back = back_motion.with(BackPreviewMotion::sample);
    if back.active {
        launch_once(run_frames(back_motion, BackPreviewMotion::advance));
    }
    if !is_active
        && !expand_sample.active
        && (back.progress > 0.0 || back.touch_dy.abs() > 0.5 || back.active)
    {
        back_motion.with_mut(BackPreviewMotion::reset);
    }

    let target_field_shape = if matches!(kind, SearchBarLayoutKind::FullScreen) && is_active {
        Shape::RECTANGLE
    } else {
        shape
    };
    let field_shape_motion = remember(|| ShapeMotion::new(target_field_shape));
    launch(
        target_field_shape,
        animate_to(field_shape_motion, target_field_shape),
    );
    let field_shape = field_shape_motion.with(|motion| motion.shape());

    sync_query(&controller, &input_controller, &synced_query);

    let interaction = SearchInteractionModifier {
        enabled,
        controller,
        input_controller,
        on_active_change,
        on_search,
    };
    let modifier = Modifier::new()
        .on_layout_coordinates(move |coordinates: LayoutCoordinates| {
            container_size.set_if_changed(Some((
                coordinates.local_size.width.to_f32(),
                coordinates.local_size.height.to_f32(),
            )));
        })
        .push_pointer_preview_input(interaction)
        .push_keyboard_preview_input(interaction);

    let results_surface_args = SearchResultsSurfaceArgs {
        kind,
        container_color: results_container_color.unwrap_or(colors.container_color),
        divider_color: colors.divider_color,
        show_divider,
        dropdown_shape,
        tonal_elevation,
        shadow_elevation,
        content_padding,
        content,
    };

    let show_results = is_active || expand_sample.active;
    let previewing_back = show_results && (back.progress > 0.0 || back.touch_dy.abs() > 0.5);
    let back_pose = if previewing_back {
        let measured = container_size.get();
        let window_size = if matches!(kind, SearchBarLayoutKind::FullScreen) {
            measured
        } else {
            None
        };
        main_container_back_pose(back, measured, window_size)
    } else {
        MainContainerBackPose::default()
    };
    let back_corner_radius = if previewing_back && matches!(kind, SearchBarLayoutKind::FullScreen) {
        Dp(28.0 * f64::from(back_pose.corner_radius_progress))
    } else {
        Dp::ZERO
    };

    let body = RenderSlot::new(move || {
        let placeholder = placeholder.clone();
        let results_surface_args = results_surface_args.clone();
        column().children(move || {
            search_field().args(SearchFieldArgs {
                enabled,
                read_only,
                placeholder: placeholder.clone(),
                leading_icon,
                trailing_icon,
                shape: field_shape,
                colors,
                controller,
                input_controller,
                synced_query,
                on_query_change,
            });

            if show_results {
                let reveal_modifier = if is_active {
                    Modifier::new().clip_to_bounds()
                } else {
                    Modifier::new()
                        .clip_to_bounds()
                        .clear_and_set_semantics(SemanticsArgs {
                            hidden: true,
                            ..Default::default()
                        })
                };
                let results_kind = results_surface_args.kind;
                let results_shape = match results_kind {
                    SearchBarLayoutKind::FullScreen => Shape::RECTANGLE,
                    SearchBarLayoutKind::Docked => results_surface_args.dropdown_shape,
                };
                let results_modifier = match results_kind {
                    SearchBarLayoutKind::FullScreen => {
                        Modifier::new().fill_max_width().fill_max_height()
                    }
                    SearchBarLayoutKind::Docked => Modifier::new().fill_max_width(),
                };
                let content = results_surface_args.content;
                let container_color = results_surface_args.container_color;
                let divider_color = results_surface_args.divider_color;
                let show_divider = results_surface_args.show_divider;
                let tonal_elevation = results_surface_args.tonal_elevation;
                let shadow_elevation = results_surface_args.shadow_elevation;
                let content_padding = results_surface_args.content_padding;
                let reveal_fraction = expand_sample.position;
                let reveal_opacity = expand_sample.opacity;

                search_vertical_reveal(
                    reveal_fraction,
                    reveal_modifier,
                    RenderSlot::new(move || {
                        let results_modifier = results_modifier.clone();
                        visual_layer().opacity(reveal_opacity).child(move || {
                            let results_modifier = results_modifier.clone();
                            column().children(move || {
                                if matches!(results_kind, SearchBarLayoutKind::Docked) {
                                    spacer().modifier(Modifier::new().height(dropdown_gap));
                                }
                                surface()
                                    .style(container_color.into())
                                    .shape(results_shape)
                                    .modifier(results_modifier.clone())
                                    .tonal_elevation(tonal_elevation)
                                    .block_input(is_active)
                                    .elevation(shadow_elevation)
                                    .child(move || {
                                        column().children(move || {
                                            if show_divider {
                                                horizontal_divider().color(divider_color);
                                            }
                                            boxed()
                                                .modifier(
                                                    Modifier::new().padding_all(content_padding),
                                                )
                                                .children(move || {
                                                    content.render();
                                                });
                                        });
                                    });
                            });
                        });
                    }),
                );
            }
        });
    });

    layout(Stack).modifier(modifier).child(move || {
        visual_layer()
            .scale(back_pose.scale.max(0.01))
            .pivot([0.5, 0.5])
            .translation(back_pose.translation)
            .corner_radius(back_corner_radius)
            .child_shared(body);
    });
}

#[tessera]
fn search_vertical_reveal(fraction: f32, modifier: Modifier, content: RenderSlot) {
    layout(VerticalRevealLayout { fraction })
        .modifier(modifier)
        .child(content);
}

#[derive(Clone, PartialEq)]
struct VerticalRevealLayout {
    fraction: f32,
}

impl LayoutPolicy for VerticalRevealLayout {
    fn measure(&self, scope: &mut MeasureScope<'_>) -> Result<LayoutResult, MeasurementError> {
        let constraint = *scope.parent_constraint().as_ref();
        let mut result = LayoutResult::new(ComputedData::ZERO);
        let fraction = self.fraction.clamp(0.0, 1.0);
        for child in scope.children() {
            let size = child.measure(scope, &constraint)?.size();
            let height = if fraction >= 1.0 {
                size.height
            } else {
                Px::new((size.height.to_f32() * fraction).round() as i32)
            };
            result.size = ComputedData {
                width: size.width,
                height,
            };
            result.place_child(child, PxPosition::ZERO);
        }
        Ok(result)
    }
}

#[derive(Clone, PartialEq)]
struct SearchFieldArgs {
    enabled: bool,
    read_only: bool,
    placeholder: Option<String>,
    leading_icon: Option<RenderSlot>,
    trailing_icon: Option<RenderSlot>,
    shape: Shape,
    colors: SearchBarColors,
    controller: State<SearchBarController>,
    input_controller: State<TextInputController>,
    synced_query: State<String>,
    on_query_change: CallbackWith<String, String>,
}

#[tessera]
fn search_field(args: Option<SearchFieldArgs>) {
    let args = args.expect("search_field requires args");
    let has_icons = args.leading_icon.is_some() || args.trailing_icon.is_some();
    let scheme = use_context::<MaterialTheme>()
        .expect("MaterialTheme must be provided")
        .get()
        .color_scheme;
    let color = if args.enabled {
        scheme.on_surface_variant
    } else {
        scheme.on_surface.with_alpha(0.38)
    };
    surface()
        .modifier(
            Modifier::new()
                .fill_max_width()
                .height(SearchBarDefaults::INPUT_HEIGHT),
        )
        .style(args.colors.container_color.into())
        .shape(args.shape)
        .content_color(color)
        .block_input(!args.enabled)
        .child(move || {
            let args = args.clone();
            row()
                .modifier(
                    Modifier::new()
                        .fill_max_size()
                        .padding_symmetric(Dp(4.0), Dp::ZERO),
                )
                .cross_axis_alignment(CrossAxisAlignment::Center)
                .children(move || {
                    let trailing_icon = args.trailing_icon;
                    if let Some(leading) = args.leading_icon {
                        boxed()
                            .modifier(
                                Modifier::new()
                                    .default_min_size(Dp(48.0), Dp::ZERO)
                                    .fill_max_height(),
                            )
                            .alignment(Alignment::Center)
                            .children(move || leading.render());
                    } else if has_icons {
                        spacer().modifier(Modifier::new().width(Dp(8.0)));
                    }
                    let args = args.clone();
                    boxed()
                        .modifier(Modifier::new().weight(1.0).fill_max_height())
                        .children(move || {
                            text_field()
                                .filled()
                                .enabled(args.enabled)
                                .read_only(args.read_only)
                                .modifier(
                                    Modifier::new()
                                        .fill_max_width()
                                        .height(SearchBarDefaults::INPUT_HEIGHT),
                                )
                                .min_width(Dp::ZERO)
                                .min_height(SearchBarDefaults::INPUT_HEIGHT)
                                .shape(args.shape)
                                .background_color(Color::TRANSPARENT)
                                .focus_background_color(Color::TRANSPARENT)
                                .border_width(Dp(0.0))
                                .border_color(Color::TRANSPARENT)
                                .focus_border_width(Dp(0.0))
                                .focus_border_color(Color::TRANSPARENT)
                                .show_indicator(false)
                                .padding(TextFieldDefaults::CONTENT_PADDING)
                                .horizontal_padding(if has_icons { Dp(4.0) } else { Dp(12.0) })
                                .line_limit(TextFieldLineLimit::SingleLine)
                                .on_change(move |text| {
                                    let next = args.on_query_change.call(text);
                                    args.controller.with_mut(|c| c.set_query(next.clone()));
                                    args.synced_query.set(next.clone());
                                    next
                                })
                                .controller(args.input_controller)
                                .accessibility_label_optional(args.placeholder.clone())
                                .placeholder_optional(args.placeholder.clone());
                        });

                    if let Some(trailing) = trailing_icon {
                        boxed()
                            .modifier(
                                Modifier::new()
                                    .default_min_size(Dp(48.0), Dp::ZERO)
                                    .fill_max_height(),
                            )
                            .alignment(Alignment::Center)
                            .children(move || trailing.render());
                    } else if has_icons {
                        spacer().modifier(Modifier::new().width(Dp(8.0)));
                    }
                });
        });
}

fn sync_query(
    controller: &State<SearchBarController>,
    input: &State<TextInputController>,
    synced_query: &State<String>,
) {
    let needs_sync =
        controller.with(|c| synced_query.with(|current| current.as_str() != c.query()));
    if needs_sync {
        let query = controller.with(|c| c.query().to_owned());
        input.with_mut(|c| c.set_text(&query));
        synced_query.set(query);
    }
}

#[cfg(test)]
mod tests {
    use tessera_foundation::modifier::ModifierExt as _;
    use tessera_ui::{
        Modifier, Px, PxPosition, State, remember, tessera,
        testing::{TestProbe, UiTest},
    };

    use crate::{md3::theme::material_theme, spacer::spacer};

    use super::{SearchBarController, docked_search_bar, search_bar};

    #[tessera]
    fn full_screen_search_back_fixture(
        probe: TestProbe<(Option<State<SearchBarController>>, Vec<bool>)>,
    ) {
        let controller = remember(|| SearchBarController::new(true));
        probe.with_mut(|state| state.0 = Some(controller));
        material_theme().child(move || {
            let active_probe = probe.clone();
            search_bar()
                .controller(controller)
                .on_active_change(move |active| {
                    active_probe.with_mut(|state| state.1.push(active));
                })
                .content(|| {
                    spacer().modifier(
                        Modifier::new()
                            .fill_max_width()
                            .height(tessera_ui::Dp(80.0))
                            .semantics(tessera_foundation::modifier::SemanticsArgs {
                                test_tag: Some("full-search-results".into()),
                                ..Default::default()
                            }),
                    );
                });
        });
    }

    #[test]
    fn active_search_bar_intercepts_predictive_back_previews_scale_and_closes_on_commit() {
        let probe = TestProbe::default();
        let mut session = UiTest::new()
            .content(|| full_screen_search_back_fixture(probe.clone()))
            .viewport(400, 600);
        session.frame();
        let initial = session
            .inspect_components()
            .tagged("full-search-results")
            .bounds()
            .expect("initial search results bounds");
        let controller = probe.get().0.expect("mounted search controller");

        session.dispatch_system_back_at(
            tessera_ui::system_back::SystemBackEvent::Started(
                tessera_ui::system_back::BackSwipeEdge::Left,
            ),
            PxPosition::from_f32_xy(8.0, 240.0),
        );
        session.dispatch_system_back_at(
            tessera_ui::system_back::SystemBackEvent::Progress {
                progress: 1.0,
                edge: tessera_ui::system_back::BackSwipeEdge::Left,
            },
            PxPosition::from_f32_xy(260.0, 320.0),
        );
        session.frames(1);
        let preview = session
            .inspect_components()
            .tagged("full-search-results")
            .bounds()
            .expect("preview search results bounds");
        assert!(
            preview.width < initial.width - 30.0 && preview.x > initial.x + 24.0,
            "search view must scale down and shift during predictive back: initial={initial:?}, preview={preview:?}"
        );
        assert!(session.run(|| controller.with(SearchBarController::is_active)));

        session.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Cancelled);
        session.frames(24);
        let restored = session
            .inspect_components()
            .tagged("full-search-results")
            .bounds()
            .expect("restored search results bounds");
        assert!((restored.width - initial.width).abs() < 0.5);

        session.dispatch_system_back(tessera_ui::system_back::SystemBackEvent::Committed);
        session.frames(1);
        assert!(!session.run(|| controller.with(SearchBarController::is_active)));
        assert_eq!(probe.get().1, vec![false]);
    }

    #[tessera]
    fn search_fixture(
        active: Option<bool>,
        show_divider: Option<bool>,
        probe: Option<TestProbe<Option<State<SearchBarController>>>>,
    ) {
        let controller = remember(|| SearchBarController::new(active.unwrap_or(false)));
        if let Some(probe) = probe {
            probe.set(Some(controller));
        }
        material_theme().child(move || {
            docked_search_bar()
                .controller(controller)
                .show_divider_optional(show_divider)
                .content(|| {
                    spacer().modifier(
                        Modifier::new()
                            .fill_max_width()
                            .height(tessera_ui::Dp(40.0))
                            .semantics(tessera_foundation::modifier::SemanticsArgs {
                                test_tag: Some("search-results".into()),
                                ..Default::default()
                            }),
                    );
                });
        });
    }

    #[tessera]
    fn multiple_search_actions_fixture() {
        material_theme().child(|| {
            docked_search_bar()
                .placeholder("Search")
                .trailing_icon(|| {
                    crate::row::row().children(|| {
                        for tag in ["first-search-action", "second-search-action"] {
                            spacer().modifier(
                                Modifier::new()
                                    .size(tessera_ui::Dp(48.0), tessera_ui::Dp(48.0))
                                    .semantics(tessera_foundation::modifier::SemanticsArgs {
                                        test_tag: Some(tag.into()),
                                        ..Default::default()
                                    }),
                            );
                        }
                    });
                })
                .content(|| {});
        });
    }

    #[test]
    fn search_measures_multiple_trailing_actions_without_clipping_their_layout() {
        let snapshot = UiTest::new()
            .content(|| multiple_search_actions_fixture())
            .viewport(400, 100)
            .frame();
        snapshot.node("first-search-action").rect(300, 4, 48, 48);
        snapshot.node("second-search-action").rect(348, 4, 48, 48);
    }

    #[test]
    fn contained_search_removes_divider_geometry_while_divided_search_preserves_it() {
        for (show_divider, content_y) in [(None, 75), (Some(true), 75), (Some(false), 74)] {
            let snapshot = UiTest::new()
                .content(|| {
                    search_fixture()
                        .active(true)
                        .show_divider_optional(show_divider)
                })
                .viewport(400, 300)
                .frame();
            assert_eq!(snapshot.node("search-results").bounds().y, Px(content_y));
            snapshot.node("search-results").size(368, 40);
        }
    }

    #[test]
    fn clicking_search_field_opens_results_through_the_controller() {
        for (active, expected) in [(None, true), (Some(false), true), (Some(true), true)] {
            let probe = TestProbe::default();
            let mut session = UiTest::new()
                .content(|| {
                    search_fixture()
                        .active_optional(active)
                        .probe(probe.clone())
                })
                .viewport(400, 300);
            session.frame();
            session.click_at(PxPosition::new(Px(100), Px(28)));
            session.frames(1);
            let controller = probe.get().unwrap();
            assert_eq!(
                controller.with(SearchBarController::is_active),
                expected,
                "active={active:?}"
            );
        }
    }
}
