//! The core rendering system for the Tessera UI framework. This module provides
//! the main [`Renderer`] struct that manages the application lifecycle, event
//! handling, and rendering pipeline for cross-platform UI applications.

pub(crate) mod core;

#[cfg(target_os = "macos")]
mod macos_titlebar;
#[cfg(target_os = "windows")]
mod windows_icon;

use std::{
    cell::Cell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use accesskit::{self, TreeUpdate};
use accesskit_winit::{Adapter as AccessKitAdapter, Event as AccessKitEvent};
use tracing::{debug, error, instrument, warn};
use winit::{
    application::ApplicationHandler,
    error::EventLoopError,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{ResizeDirection, Window, WindowId},
};

use crate::{
    ImeRequest, ImeState, PxPosition, ScrollEventContent,
    build_tree::build_component_tree,
    component_tree::{
        ComputeTimings, LayoutFrameDiagnostics, WindowDragRequest, WindowRequests,
        clear_layout_snapshots,
    },
    context::reset_context_read_dependencies,
    cursor::{
        CursorEventContent, CursorState, GestureState, MOUSE_POINTER_ID, PointerChange,
        PressKeyEventType,
    },
    dp::set_scale_factor,
    focus::{FocusDirection, flush_pending_focus_callbacks},
    keyboard_state::KeyboardState,
    pipeline_context::PipelineContext,
    plugin::{DesktopPlatformContext, DesktopWindowAction, PluginContext},
    px::PxSize,
    render_graph::RenderGraph,
    render_module::RenderModule,
    runtime::{
        TesseraRuntime, begin_frame_build_invalidations, begin_frame_clock,
        clear_persistent_focus_handles, clear_redraw_waker, has_pending_build_invalidations,
        has_pending_frame_waiters, has_pending_layout_invalidations,
        has_pending_persistent_focus_prune, has_ready_build_invalidations, install_redraw_waker,
        prune_persistent_focus_handles, release_retired_replay_snapshots,
        reset_build_invalidations, reset_focus_read_dependencies, reset_frame_clock,
        reset_layout_dirty_tracking, reset_render_slot_read_dependencies,
        reset_state_read_dependencies, take_layout_dirty_nodes, tick_frame_clock_with_cursor,
    },
    thread_utils,
    time::Instant,
};

use self::core::{RenderCore, RenderSurfaceOutcome};

#[cfg(any(
    target_os = "ios",
    target_os = "macos",
    target_os = "windows",
    target_os = "linux"
))]
use std::cell::RefCell;

#[cfg(feature = "debug-dirty-overlay")]
use crate::PxRect;
#[cfg(feature = "debug-dirty-overlay")]
use crate::build_tree::{BuildTreeMode, BuildTreeResult};

#[cfg(feature = "profiling")]
use crate::profiler::{
    FrameMeta, Phase as ProfilerPhase, RedrawReason, RuntimeEventKind, RuntimeMeta,
    ScopeGuard as ProfilerScopeGuard, WakeMeta, WakeSource, begin_frame as profiler_begin_frame,
    end_frame as profiler_end_frame, submit_frame_meta, submit_runtime_meta, submit_wake_meta,
};
#[cfg(feature = "profiling")]
use crate::runtime::frame_delta;
#[cfg(feature = "profiling")]
use std::collections::BTreeSet;
#[cfg(feature = "profiling")]
use std::path::PathBuf;

#[cfg(target_family = "wasm")]
use std::cell::RefCell;
#[cfg(target_family = "wasm")]
use wasm_bindgen_futures::spawn_local;
#[cfg(target_family = "wasm")]
use web_sys::HtmlCanvasElement;
#[cfg(target_family = "wasm")]
use web_sys::wasm_bindgen::JsCast;
#[cfg(target_family = "wasm")]
use winit::platform::web::EventLoopExtWebSys;

#[cfg(target_os = "android")]
use winit::platform::android::{
    ActiveEventLoopExtAndroid, EventLoopBuilderExtAndroid, activity::AndroidApp,
};

#[derive(Debug)]
enum RendererUserEvent {
    AccessKit(AccessKitEvent),
    RuntimeRedrawWake,
    #[cfg(target_os = "ios")]
    DisplayLinkTick,
    #[cfg(target_os = "android")]
    ChoreographerTick,
    #[cfg(target_os = "android")]
    AndroidInsetsChanged,
    #[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
    SystemDisplayPreferencesChanged,
    #[cfg(not(target_family = "wasm"))]
    RetryInitialReveal,
    #[cfg(target_family = "wasm")]
    WebInitReady(u64),
}

impl From<AccessKitEvent> for RendererUserEvent {
    fn from(event: AccessKitEvent) -> Self {
        Self::AccessKit(event)
    }
}

type RenderComputationOutput = (
    RenderGraph,
    WindowRequests,
    Duration,
    LayoutFrameDiagnostics,
    ComputeTimings,
    Option<FocusDirection>,
    bool,
    bool,
);

#[derive(Clone, Copy, Debug, Default)]
struct RuntimePendingWork {
    invalidation_pending: bool,
    layout_pending: bool,
    frame_waiter_pending: bool,
}

pub(crate) const MAX_FRAME_SETTLING_RETRIES: usize = 8;

pub(crate) fn frame_settling_can_progress(pending_keyboard_retry: bool) -> bool {
    pending_keyboard_retry || has_ready_build_invalidations() || has_pending_layout_invalidations()
}

impl RuntimePendingWork {
    fn capture(pending_keyboard_retry: bool) -> Self {
        Self {
            invalidation_pending: has_pending_build_invalidations()
                || crate::dispatcher::has_pending()
                || crate::clipboard::has_pending_requests()
                || pending_keyboard_retry
                || has_pending_persistent_focus_prune()
                || TesseraRuntime::with(|runtime| {
                    runtime.component_tree.has_pending_focus_reveal()
                        || runtime
                            .component_tree
                            .focus_owner()
                            .has_pending_navigation()
                }),
            layout_pending: has_pending_layout_invalidations(),
            frame_waiter_pending: has_pending_frame_waiters(),
        }
    }

    fn requires_redraw(self) -> bool {
        self.invalidation_pending || self.layout_pending || self.frame_waiter_pending
    }

    #[cfg(feature = "profiling")]
    fn redraw_reasons(self) -> Vec<RedrawReason> {
        let mut reasons = Vec::new();
        if self.invalidation_pending || self.layout_pending {
            reasons.push(RedrawReason::RuntimeInvalidation);
        }
        if self.frame_waiter_pending {
            reasons.push(RedrawReason::RuntimeFrameAwaiter);
        }
        reasons
    }
}

#[cfg(feature = "profiling")]
pub(crate) fn resolve_profiler_output_path(config: &TesseraConfig) -> PathBuf {
    if let Ok(path) = std::env::var("TESSERA_PROFILING_OUTPUT")
        && !path.trim().is_empty()
    {
        return PathBuf::from(path);
    }
    if let Some(path) = option_env!("TESSERA_PROFILING_OUTPUT")
        && !path.trim().is_empty()
    {
        return PathBuf::from(path);
    }
    config.profiler_output_path.clone()
}

/// Window creation options for desktop platforms.
#[derive(Debug, Clone)]
pub struct WindowConfig {
    /// Application identifier used to associate desktop windows with their launcher.
    pub application_id: Option<String>,
    /// Icon displayed by desktop window managers.
    pub icon: Option<winit::window::Icon>,
    /// Whether to show the system window decorations (title bar and borders).
    pub decorations: bool,
    /// Integrates the title bar with app content. Keep decorations enabled for
    /// native macOS controls and disable them to draw controls in the app bar on
    /// other desktops. Use [`Self::with_app_titlebar`] to select these settings.
    pub integrated_titlebar: bool,
    /// Whether the window supports transparency.
    pub transparent: bool,
    /// Whether the window is resizable.
    pub resizable: bool,
}

impl Default for WindowConfig {
    fn default() -> Self {
        Self {
            application_id: None,
            icon: None,
            decorations: true,
            integrated_titlebar: false,
            transparent: true,
            resizable: true,
        }
    }
}

impl WindowConfig {
    /// Integrates the app bar with the desktop window. macOS keeps its native
    /// controls. Other desktops can draw window controls in the app bar.
    pub fn with_app_titlebar(mut self) -> Self {
        if desktop_window_controls_available() {
            self.decorations = cfg!(target_os = "macos");
            self.integrated_titlebar = true;
        }
        self
    }

    fn app_titlebar(&self) -> AppTitleBar {
        if !self.integrated_titlebar || !desktop_window_controls_available() {
            AppTitleBar::None
        } else if cfg!(target_os = "macos") && self.decorations {
            AppTitleBar::Native
        } else if !self.decorations {
            AppTitleBar::Custom
        } else {
            AppTitleBar::None
        }
    }
}

/// The title bar integration available to the current app's content.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AppTitleBar {
    /// The app bar has no window controls or drag region.
    #[default]
    None,
    /// The app bar can drag the window while the OS draws the controls.
    Native,
    /// The app bar supplies both the drag region and the controls.
    Custom,
}

impl AppTitleBar {
    /// Reads the current window's title bar integration.
    pub fn current() -> Self {
        crate::local_runtime_resource::<Cell<Self>>().get()
    }
}

const fn desktop_window_controls_available() -> bool {
    !cfg!(any(
        target_family = "wasm",
        target_os = "android",
        target_os = "ios"
    ))
}

/// Web host configuration for browser platforms.
#[derive(Debug, Clone, Default)]
pub struct WebConfig {
    /// An optional canvas element id to mount into before falling back to the
    /// default body append behavior.
    pub canvas_id: Option<String>,
}

impl WebConfig {
    /// Returns a config that looks up the canvas with the provided id.
    pub fn with_canvas_id(mut self, canvas_id: impl Into<String>) -> Self {
        self.canvas_id = Some(canvas_id.into());
        self
    }
}

/// Configuration for the UI runtime, window, and renderer.
#[derive(Debug, Clone)]
pub struct TesseraConfig {
    /// MSAA sample count; defaults to `1` (disabled). The GPU must support the chosen count.
    pub sample_count: u32,
    /// Positive D3D12 non-sampler binding capacity; defaults to 65,536. Larger budgets use more memory.
    pub max_non_sampler_bindings: u32,
    /// The title of the application window.
    /// Defaults to "Tessera" if not specified.
    pub window_title: String,
    /// Window configuration (desktop only).
    pub window: WindowConfig,
    /// Web host configuration for browser platforms.
    pub web: WebConfig,
    /// Path to write profiler output when `profiling` is enabled.
    #[cfg(feature = "profiling")]
    pub profiler_output_path: PathBuf,
}

impl Default for TesseraConfig {
    fn default() -> Self {
        Self {
            sample_count: 1,
            max_non_sampler_bindings: DEFAULT_MAX_NON_SAMPLER_BINDINGS,
            window_title: "Tessera".to_string(),
            window: WindowConfig::default(),
            web: WebConfig::default(),
            #[cfg(feature = "profiling")]
            profiler_output_path: PathBuf::from("tessera-profiler.jsonl"),
        }
    }
}

pub(crate) const DEFAULT_MAX_NON_SAMPLER_BINDINGS: u32 = 64 * 1024;

/// Owns a UI window, rendering resources, and event processing.
///
/// Use [`crate::EntryPoint`] for shared desktop, Android, and web startup.
/// The renderer and its component builds run on the UI thread.
pub struct Renderer<F> {
    session: crate::RuntimeSession,
    app: Option<RenderCore>,
    entry_point: F,
    cursor_state: CursorState,
    keyboard_state: KeyboardState,
    ime_state: ImeState,
    ime_bridge_state: RendererImeBridgeState,
    modules: Vec<Box<dyn RenderModule>>,
    config: TesseraConfig,
    accessibility_adapter: Option<AccessKitAdapter>,
    accessibility_active: bool,
    event_loop_proxy: Option<winit::event_loop::EventLoopProxy<RendererUserEvent>>,
    #[cfg(target_os = "android")]
    android_app: AndroidApp,
    #[cfg(target_os = "android")]
    android_back: Option<crate::android::system_back::BackBridge>,
    #[cfg(target_os = "android")]
    _android_insets: Option<crate::android::insets::InsetsBridge>,
    #[cfg(target_os = "android")]
    _android_touch_history: Option<crate::android::touch_history::TouchHistoryBridge>,
    #[cfg(target_os = "android")]
    android_platform_view_host: Option<crate::android::platform_views::PlatformViewHost>,
    #[cfg(target_os = "android")]
    android_choreographer: Option<crate::android::choreographer::AndroidChoreographer>,
    #[cfg(target_os = "android")]
    android_suspended: bool,
    #[cfg(target_os = "ios")]
    ios_platform_views: Rc<RefCell<crate::ios::platform_views::IosPlatformViews>>,
    #[cfg(target_os = "ios")]
    ios_display_link: Option<crate::ios::display_link::IosDisplayLink>,
    #[cfg(target_os = "ios")]
    ios_suspended: bool,
    #[cfg(target_os = "macos")]
    macos_platform_views: Rc<RefCell<crate::macos_platform_views::MacosPlatformViews>>,
    #[cfg(target_os = "windows")]
    windows_platform_views:
        Option<Rc<RefCell<crate::windows_platform_views::WindowsPlatformViews>>>,
    #[cfg(target_os = "linux")]
    linux_platform_views: Option<Rc<RefCell<crate::linux_platform_views::LinuxPlatformViews>>>,
    pending_desktop_window_action: Rc<Cell<Option<DesktopWindowAction>>>,
    #[cfg(target_os = "macos")]
    macos_titlebar: macos_titlebar::TitleBarInput,
    #[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
    system_theme_observer: Option<crate::window_theme::SystemThemeObserver>,
    frame_index: u64,
    last_cursor_icon: Option<winit::window::CursorIcon>,
    redraw_request_pending: Arc<AtomicBool>,
    pending_close_requested: bool,
    resize_in_progress: bool,
    pending_window_size: Option<winit::dpi::PhysicalSize<u32>>,
    #[cfg(not(target_family = "wasm"))]
    pending_initial_reveal: bool,
    #[cfg(target_family = "wasm")]
    pending_web_inits: Rc<RefCell<Vec<(u64, RenderCore)>>>,
    #[cfg(target_family = "wasm")]
    web_init_epoch: u64,
    #[cfg(target_family = "wasm")]
    web_init_in_progress: bool,
    #[cfg(target_family = "wasm")]
    _web_touch_history: Option<crate::web_touch_history::WebTouchHistoryBridge>,
    #[cfg(feature = "profiling")]
    pending_redraw_reasons: BTreeSet<RedrawReason>,
}

impl<F, Output> Renderer<F>
where
    F: Fn() -> Output,
{
    #[cfg(target_family = "wasm")]
    fn resolve_web_canvas(config: &TesseraConfig) -> Option<HtmlCanvasElement> {
        let canvas_id = config.web.canvas_id.as_deref()?;
        let window = web_sys::window()?;
        let document = window.document()?;
        let element = document.get_element_by_id(canvas_id)?;
        element.dyn_into::<HtmlCanvasElement>().ok()
    }

    /// Runs the desktop application with default configuration.
    ///
    /// Returns an error if the event loop cannot start or fails.
    #[cfg(all(not(target_os = "android"), not(target_family = "wasm")))]
    #[tracing::instrument(level = "info", skip(entry_point, modules))]
    pub fn run(entry_point: F, modules: Vec<Box<dyn RenderModule>>) -> Result<(), EventLoopError> {
        Self::run_with_config(entry_point, modules, Default::default())
    }

    /// Runs the desktop application with the supplied configuration.
    ///
    /// Returns an error if the event loop cannot start or fails.
    #[tracing::instrument(level = "info", skip(entry_point, modules))]
    #[cfg(all(not(target_os = "android"), not(target_family = "wasm")))]
    pub fn run_with_config(
        entry_point: F,
        modules: Vec<Box<dyn RenderModule>>,
        config: TesseraConfig,
    ) -> Result<(), EventLoopError> {
        let session = crate::RuntimeSession::for_root();
        session.activate();
        let event_loop = EventLoop::<RendererUserEvent>::with_user_event().build()?;
        let event_loop_proxy = event_loop.create_proxy();
        let app = None;
        let cursor_state = CursorState::default();
        let keyboard_state = KeyboardState::default();
        let ime_state = ImeState::default();
        let ime_bridge_state = RendererImeBridgeState::default();
        #[cfg(feature = "profiling")]
        crate::profiler::set_output_path(resolve_profiler_output_path(&config));
        let mut renderer = Self {
            session,
            app,
            entry_point,
            cursor_state,
            keyboard_state,
            modules,
            ime_state,
            ime_bridge_state,
            config,
            accessibility_adapter: None,
            accessibility_active: false,
            event_loop_proxy: Some(event_loop_proxy),
            pending_desktop_window_action: Rc::default(),
            #[cfg(target_os = "macos")]
            macos_titlebar: macos_titlebar::TitleBarInput::default(),
            #[cfg(target_os = "ios")]
            ios_platform_views: Rc::default(),
            #[cfg(target_os = "ios")]
            ios_display_link: None,
            #[cfg(target_os = "ios")]
            ios_suspended: false,
            #[cfg(target_os = "macos")]
            macos_platform_views: Rc::default(),
            #[cfg(target_os = "windows")]
            windows_platform_views: None,
            #[cfg(target_os = "linux")]
            linux_platform_views: None,
            #[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
            system_theme_observer: None,
            frame_index: 0,
            last_cursor_icon: None,
            redraw_request_pending: Arc::new(AtomicBool::new(false)),
            pending_close_requested: false,
            resize_in_progress: false,
            pending_window_size: None,
            #[cfg(not(target_family = "wasm"))]
            pending_initial_reveal: false,
            #[cfg(target_family = "wasm")]
            pending_web_inits: Rc::new(RefCell::new(Vec::new())),
            #[cfg(target_family = "wasm")]
            web_init_epoch: 0,
            #[cfg(target_family = "wasm")]
            web_init_in_progress: false,
            #[cfg(target_family = "wasm")]
            _web_touch_history: None,
            #[cfg(feature = "profiling")]
            pending_redraw_reasons: BTreeSet::new(),
        };
        thread_utils::set_thread_name("TesseraMain");
        event_loop.run_app(&mut renderer)
    }

    /// Runs the Tessera application with default configuration on web
    /// platforms.
    #[cfg(target_family = "wasm")]
    #[tracing::instrument(level = "info", skip(entry_point, modules))]
    pub fn run(entry_point: F, modules: Vec<Box<dyn RenderModule>>) -> Result<(), EventLoopError>
    where
        F: 'static,
    {
        Self::run_web_with_config(entry_point, modules, Default::default())
    }

    /// Runs the Tessera application with custom configuration on web
    /// platforms.
    #[cfg(target_family = "wasm")]
    #[tracing::instrument(level = "info", skip(entry_point, modules))]
    pub fn run_web_with_config(
        entry_point: F,
        modules: Vec<Box<dyn RenderModule>>,
        config: TesseraConfig,
    ) -> Result<(), EventLoopError>
    where
        F: 'static,
    {
        let session = crate::RuntimeSession::for_root();
        session.activate();
        let event_loop = EventLoop::<RendererUserEvent>::with_user_event().build()?;
        let event_loop_proxy = event_loop.create_proxy();
        let app = None;
        let cursor_state = CursorState::default();
        let keyboard_state = KeyboardState::default();
        let ime_state = ImeState::default();
        let ime_bridge_state = RendererImeBridgeState::default();
        #[cfg(feature = "profiling")]
        crate::profiler::set_output_path(resolve_profiler_output_path(&config));
        let renderer = Self {
            session,
            app,
            entry_point,
            cursor_state,
            keyboard_state,
            modules,
            ime_state,
            ime_bridge_state,
            config,
            accessibility_adapter: None,
            accessibility_active: false,
            event_loop_proxy: Some(event_loop_proxy),
            pending_desktop_window_action: Rc::default(),
            #[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
            system_theme_observer: None,
            frame_index: 0,
            last_cursor_icon: None,
            redraw_request_pending: Arc::new(AtomicBool::new(false)),
            pending_close_requested: false,
            resize_in_progress: false,
            pending_window_size: None,
            #[cfg(not(target_family = "wasm"))]
            pending_initial_reveal: false,
            pending_web_inits: Rc::new(RefCell::new(Vec::new())),
            web_init_epoch: 0,
            web_init_in_progress: false,
            _web_touch_history: None,
            #[cfg(feature = "profiling")]
            pending_redraw_reasons: BTreeSet::new(),
        };
        thread_utils::set_thread_name("TesseraMain");
        event_loop.spawn_app(renderer);
        Ok(())
    }

    /// Runs the Android application with default configuration and its activity.
    ///
    /// Returns an error if the event loop cannot start or fails.
    #[cfg(target_os = "android")]
    #[tracing::instrument(level = "info", skip(entry_point, modules, android_app))]
    pub fn run(
        entry_point: F,
        modules: Vec<Box<dyn RenderModule>>,
        android_app: AndroidApp,
    ) -> Result<(), EventLoopError> {
        Self::run_with_config(entry_point, modules, android_app, Default::default())
    }

    /// Runs the Android application with its activity and supplied configuration.
    ///
    /// Returns an error if the event loop cannot start or fails.
    #[cfg(target_os = "android")]
    #[tracing::instrument(level = "info", skip(entry_point, modules, android_app))]
    pub fn run_with_config(
        entry_point: F,
        modules: Vec<Box<dyn RenderModule>>,
        android_app: AndroidApp,
        config: TesseraConfig,
    ) -> Result<(), EventLoopError> {
        let session = crate::RuntimeSession::for_root();
        session.activate();
        let event_loop = EventLoop::<RendererUserEvent>::with_user_event()
            .with_android_app(android_app.clone())
            .build()
            .unwrap();
        let event_loop_proxy = event_loop.create_proxy();
        let android_back = crate::android::system_back::BackBridge::new(
            &android_app,
            session.run(crate::dispatcher::register_current),
        );
        let insets_proxy = event_loop_proxy.clone();
        let android_insets = crate::android::insets::InsetsBridge::new(
            &android_app,
            Arc::new(move || {
                let _ = insets_proxy.send_event(RendererUserEvent::AndroidInsetsChanged);
            }),
        );
        let android_touch_history =
            crate::android::touch_history::TouchHistoryBridge::new(&android_app);
        let android_platform_view_host =
            crate::android::platform_views::PlatformViewHost::new(&android_app);
        let app = None;
        let cursor_state = CursorState::default();
        let keyboard_state = KeyboardState::default();
        let ime_state = ImeState::default();
        let ime_bridge_state = RendererImeBridgeState::default();
        #[cfg(feature = "profiling")]
        crate::profiler::set_output_path(resolve_profiler_output_path(&config));
        let mut renderer = Self {
            session,
            app,
            entry_point,
            cursor_state,
            keyboard_state,
            modules,
            ime_state,
            ime_bridge_state,
            config,
            accessibility_adapter: None,
            accessibility_active: false,
            event_loop_proxy: Some(event_loop_proxy),
            android_app,
            android_back,
            _android_insets: android_insets,
            _android_touch_history: android_touch_history,
            android_platform_view_host,
            android_choreographer: None,
            android_suspended: false,
            pending_desktop_window_action: Rc::default(),
            #[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
            system_theme_observer: None,
            frame_index: 0,
            last_cursor_icon: None,
            redraw_request_pending: Arc::new(AtomicBool::new(false)),
            pending_close_requested: false,
            resize_in_progress: false,
            pending_window_size: None,
            #[cfg(not(target_family = "wasm"))]
            pending_initial_reveal: false,
            #[cfg(feature = "profiling")]
            pending_redraw_reasons: BTreeSet::new(),
        };
        thread_utils::set_thread_name("TesseraMain");
        event_loop.run_app(&mut renderer)
    }
}

// Helper struct to group render-frame arguments and reduce parameter count.
// Kept private to this module.
struct RenderFrameArgs<'a> {
    pub cursor_state: &'a mut CursorState,
    pub keyboard_state: &'a mut KeyboardState,
    pub ime_state: &'a mut ImeState,
    pub ime_bridge_state: &'a mut RendererImeBridgeState,
    pub app: &'a mut RenderCore,
}

struct RenderFrameContext<'a, F> {
    entry_point: &'a F,
    args: &'a mut RenderFrameArgs<'a>,
    accessibility_enabled: bool,
    decorations: bool,
    window_label: &'a str,
    frame_idx: u64,
    last_cursor_icon: Option<winit::window::CursorIcon>,
    #[cfg(feature = "profiling")]
    redraw_reasons: Vec<RedrawReason>,
}

struct RenderFrameOutcome {
    accessibility_update: Option<TreeUpdate>,
    request_window_drag: Option<WindowDragRequest>,
    runtime_pending_work: RuntimePendingWork,
    render_outcome: RenderSurfaceOutcome,
    applied_cursor_icon: Option<winit::window::CursorIcon>,
    #[cfg(target_os = "android")]
    restart_ime_input: bool,
    #[cfg(feature = "profiling")]
    frame_meta: FrameMeta,
    #[cfg(feature = "debug-dirty-overlay")]
    overlay_clear_pending: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct RendererImeBridgeState {
    current_request: Option<ImeRequest>,
    wayland_client: Option<u64>,
    received_native_text_state: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct RendererImeBridgeUpdate {
    allowed: Option<bool>,
    cursor_area: Option<(PxPosition, PxSize)>,
    text_state: Option<winit::event::ImeTextState>,
    options: Option<winit::window::ImeOptions>,
    #[cfg(any(target_os = "android", test))]
    android_editor_info: Option<(i32, i32, i32)>,
    #[cfg(any(target_os = "ios", test))]
    ios_traits: Option<crate::component_tree::IosImeTraits>,
    warn_missing_position: bool,
    show_keyboard: bool,
    restart_ime_input: bool,
    change_cause: winit::event::ImeChangeCause,
}

impl RendererImeBridgeState {
    fn sync_app(&mut self, app: &RenderCore, request: Option<ImeRequest>) -> bool {
        #[cfg(target_os = "linux")]
        if let Some(host) = app.linux_platform_views() {
            if TesseraRuntime::with(|runtime| {
                runtime
                    .component_tree
                    .focus_owner()
                    .active_handle_id()
                    .is_some()
            }) {
                host.borrow_mut().blur_wayland();
            } else {
                let native = host.borrow().focused_ime_request();
                if let Some((client, request)) = native {
                    return self.sync_window(app.window(), Some(client), request);
                }
            }
        }
        self.sync_window(app.window(), None, request)
    }

    fn sync_window(
        &mut self,
        window: &Window,
        wayland_client: Option<u64>,
        request: Option<ImeRequest>,
    ) -> bool {
        let ime_was_allowed = self.current_request.is_some();
        let ime_bridge_update = self.update_request(wayland_client, request);
        if ime_was_allowed && ime_bridge_update.allowed == Some(true) {
            window.set_ime_allowed(false);
        }
        #[cfg(target_os = "android")]
        if let Some((input_type, action_id, ime_options)) = ime_bridge_update.android_editor_info {
            crate::android::insets::set_ime_input_options(true, input_type, action_id, ime_options);
        } else if ime_bridge_update.allowed == Some(false) {
            crate::android::insets::set_ime_input_options(false, 0, 0, 0);
        }
        if let Some(options) = ime_bridge_update.options {
            window.set_ime_options(options);
        }
        #[cfg(target_os = "ios")]
        if let Some(traits) = ime_bridge_update.ios_traits {
            crate::ios::ime::sync_ime_traits(window, traits);
        }
        if let Some(state) = ime_bridge_update.text_state {
            let _ = window.set_ime_text_state(state, ime_bridge_update.change_cause);
        }
        if let Some(allowed) = ime_bridge_update.allowed {
            window.set_ime_allowed(allowed);
        }
        if ime_bridge_update.show_keyboard {
            window.set_ime_allowed(true);
        }
        if let Some((position, size)) = ime_bridge_update.cursor_area {
            window.set_ime_cursor_area::<PxPosition, PxSize>(position, size);
            #[cfg(target_os = "android")]
            crate::android::insets::set_ime_cursor_area(position, size);
        } else if ime_bridge_update.warn_missing_position {
            warn!("IME request missing position; skipping IME cursor area update");
        }
        ime_bridge_update.restart_ime_input
    }

    #[cfg(test)]
    fn request(&self) -> Option<&ImeRequest> {
        self.current_request.as_ref()
    }

    fn reset(&mut self) {
        *self = Self::default();
    }

    fn receive_event(&mut self, event: &winit::event::Ime) -> Option<crate::focus::FocusHandleId> {
        if self.wayland_client.is_some() {
            return None;
        }
        let request = self.current_request.as_mut()?;
        let client = request.client_id?;
        if let winit::event::Ime::TextState(state) = event {
            // Echoing native edits can restart the input connection and end composition.
            request.text_state.clone_from(state);
            self.received_native_text_state = true;
        }
        Some(client)
    }

    fn update_request(
        &mut self,
        wayland_client: Option<u64>,
        mut request: Option<ImeRequest>,
    ) -> RendererImeBridgeUpdate {
        let received_native_text_state = std::mem::take(&mut self.received_native_text_state);
        let mut change_cause = request
            .as_mut()
            .map_or(winit::event::ImeChangeCause::Other, |request| {
                std::mem::take(&mut request.change_cause)
            });

        let show_keyboard = request
            .as_mut()
            .is_some_and(|request| std::mem::take(&mut request.show_keyboard));
        let previous = self.current_request.as_ref();
        let context_changed = previous.map(|request| (self.wayland_client, request.context_key()))
            != request
                .as_ref()
                .map(|request| (wayland_client, request.context_key()));
        let allowed = context_changed.then_some(request.is_some());
        let cursor_area = request.as_ref().and_then(|next| {
            let old_area =
                previous.and_then(|old| old.position.map(|position| (position, old.size)));
            let area = next.position.map(|position| (position, next.size));
            (context_changed || old_area != area)
                .then_some(area)
                .flatten()
        });
        if !context_changed
            && received_native_text_state
            && request
                .as_ref()
                .zip(previous)
                .is_some_and(|(next, old)| old.text_state != next.text_state)
        {
            change_cause = winit::event::ImeChangeCause::Other;
        }
        let text_or_composition_changed =
            request.as_ref().zip(previous).is_some_and(|(next, old)| {
                old.text_state.text != next.text_state.text
                    || old.text_state.composition != next.text_state.composition
            });
        let text_state = request
            .as_ref()
            .filter(|next| {
                context_changed || previous.is_none_or(|old| old.text_state != next.text_state)
            })
            .map(|next| next.text_state.clone());
        let restart_ime_input = !context_changed
            && text_or_composition_changed
            && change_cause == winit::event::ImeChangeCause::Other;
        let options = request
            .as_ref()
            .filter(|_| context_changed)
            .map(|next| next.options);
        #[cfg(any(target_os = "android", test))]
        let android_editor_info = request
            .as_ref()
            .filter(|_| context_changed)
            .map(crate::component_tree::encode_android_ime_editor_info);
        #[cfg(any(target_os = "ios", test))]
        let ios_traits = request
            .as_ref()
            .filter(|_| context_changed)
            .map(crate::component_tree::encode_ios_ime_traits);
        let warn_missing_position = self.current_request != request.clone()
            && request
                .as_ref()
                .is_some_and(|request| request.position.is_none());
        self.current_request = request;
        self.wayland_client = wayland_client;
        RendererImeBridgeUpdate {
            change_cause,
            allowed,
            cursor_area,
            text_state,
            options,
            #[cfg(any(target_os = "android", test))]
            android_editor_info,
            #[cfg(any(target_os = "ios", test))]
            ios_traits,
            warn_missing_position,
            show_keyboard: show_keyboard && allowed != Some(true),
            restart_ime_input,
        }
    }
}

impl<F, Output> Renderer<F>
where
    F: Fn() -> Output,
{
    const RESIZE_EDGE_THRESHOLD: f64 = 8.0;

    #[cfg(target_os = "windows")]
    fn update_native_window_shape(&self, window: &Window) {
        let _session = self.session.enter();
        use winit::platform::windows::{CornerPreference, WindowExtWindows};

        if self.config.window.decorations {
            window.set_corner_preference(CornerPreference::Default);
            return;
        }

        let preference = if window.is_maximized() || window.fullscreen().is_some() {
            CornerPreference::DoNotRound
        } else {
            CornerPreference::Round
        };
        window.set_corner_preference(preference);
    }

    #[cfg(target_os = "macos")]
    fn update_native_window_shape(&self, window: &Window) {
        let _session = self.session.enter();
        use objc2::rc::Retained;
        use objc2_app_kit::NSView;
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

        let raw_window_handle = match window.window_handle() {
            Ok(handle) => handle.as_raw(),
            Err(err) => {
                warn!("Failed to fetch native window handle: {}", err);
                return;
            }
        };
        let RawWindowHandle::AppKit(appkit) = raw_window_handle else {
            return;
        };

        // SAFETY: The pointer comes from winit's window handle and is valid for
        // the lifetime of this call on the main thread.
        let create_retained = Retained::<NSView>::retain;
        let Some(ns_view) = (unsafe { create_retained(appkit.ns_view.as_ptr().cast()) }) else {
            warn!("Failed to retain NSView from raw window handle");
            return;
        };

        let radius_px = if self.config.window.decorations
            || window.is_maximized()
            || window.fullscreen().is_some()
        {
            0.0
        } else {
            8.0 * window.scale_factor()
        };

        ns_view.setWantsLayer(true);
        let layer = if let Some(layer) = ns_view.layer() {
            layer
        } else {
            let layer = ns_view.makeBackingLayer();
            ns_view.setLayer(Some(&layer));
            layer
        };
        layer.setCornerRadius(radius_px as _);
        layer.setMasksToBounds(radius_px > 0.0);
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    fn update_native_window_shape(&self, _window: &Window) {
        let _session = self.session.enter();
    }

    fn should_set_cursor_pos(
        cursor_position: Option<crate::PxPosition>,
        window_width: f64,
        window_height: f64,
        edge_threshold: f64,
    ) -> bool {
        if let Some(pos) = cursor_position {
            let x = pos.x as f64;
            let y = pos.y as f64;
            x > edge_threshold
                && x < window_width - edge_threshold
                && y > edge_threshold
                && y < window_height - edge_threshold
        } else {
            false
        }
    }

    fn cursor_resize_direction(
        cursor_position: Option<crate::PxPosition>,
        window_size: winit::dpi::PhysicalSize<u32>,
        edge_threshold: f64,
    ) -> Option<ResizeDirection> {
        let position = cursor_position?;
        let x = position.x as f64;
        let y = position.y as f64;
        let width = window_size.width as f64;
        let height = window_size.height as f64;

        let near_left = x <= edge_threshold;
        let near_right = x >= width - edge_threshold;
        let near_top = y <= edge_threshold;
        let near_bottom = y >= height - edge_threshold;

        match (near_left, near_right, near_top, near_bottom) {
            (true, _, true, _) => Some(ResizeDirection::NorthWest),
            (_, true, true, _) => Some(ResizeDirection::NorthEast),
            (true, _, _, true) => Some(ResizeDirection::SouthWest),
            (_, true, _, true) => Some(ResizeDirection::SouthEast),
            (true, _, _, _) => Some(ResizeDirection::West),
            (_, true, _, _) => Some(ResizeDirection::East),
            (_, _, true, _) => Some(ResizeDirection::North),
            (_, _, _, true) => Some(ResizeDirection::South),
            _ => None,
        }
    }

    fn cursor_icon_for_resize(direction: ResizeDirection) -> winit::window::CursorIcon {
        match direction {
            ResizeDirection::East | ResizeDirection::West => winit::window::CursorIcon::EwResize,
            ResizeDirection::North | ResizeDirection::South => winit::window::CursorIcon::NsResize,
            ResizeDirection::NorthEast | ResizeDirection::SouthWest => {
                winit::window::CursorIcon::NeswResize
            }
            ResizeDirection::NorthWest | ResizeDirection::SouthEast => {
                winit::window::CursorIcon::NwseResize
            }
        }
    }

    fn log_frame_stats(
        build: Duration,
        layout: Duration,
        input: Duration,
        record: Duration,
        draw: Duration,
    ) {
        let total = build + layout + input + record + draw;
        let fps = 1.0 / total.as_secs_f64();
        if fps < 30.0 {
            let ms = |duration: Duration| duration.as_secs_f64() * 1_000.0;
            warn!(
                "Jank detected! Frame statistics:\n\
                 Build: {:.2} ms\n\
                 Layout: {:.2} ms\n\
                 Input: {:.2} ms\n\
                 Record: {:.2} ms\n\
                 Draw: {:.2} ms\n\
                 Fps: {fps:.2}\n\
                 Total: {:.2} ms",
                ms(build),
                ms(layout),
                ms(input),
                ms(record),
                ms(draw),
                ms(total),
            );
        }
    }

    #[instrument(level = "debug", skip(args))]
    fn compute_draw_commands<'a>(
        args: &mut RenderFrameArgs<'a>,
        screen_size: PxSize,
        frame_idx: u64,
        retry_focus_move: Option<FocusDirection>,
        retry_focus_reveal: bool,
        is_retry: bool,
    ) -> RenderComputationOutput {
        let draw_timer = Instant::now();
        debug!("Computing draw commands...");
        let cursor_position = args.cursor_state.position();
        let pointer_changes = if is_retry {
            Vec::new()
        } else {
            args.cursor_state.take_events()
        };
        let keyboard_events = if is_retry {
            Vec::new()
        } else {
            args.keyboard_state.take_events()
        };
        let ime_events = if is_retry {
            Vec::new()
        } else {
            args.ime_state.take_events()
        };

        let layout_dirty_nodes = take_layout_dirty_nodes();

        let (
            graph,
            window_requests,
            layout_diagnostics,
            mut timings,
            pending_focus_move_retry,
            pending_focus_reveal_retry,
            pending_keyboard_retry,
        ) = TesseraRuntime::with_mut(|rt| {
            let component_tree = &mut rt.component_tree;
            component_tree.compute(
                crate::component_tree::ComputeParams {
                    screen_size,
                    cursor_position,
                    pointer_changes,
                    keyboard_events,
                    ime_events,
                    retry_focus_move,
                    retry_focus_reveal,
                    modifiers: args.keyboard_state.modifiers(),
                    layout_dirty_nodes,
                },
                crate::component_tree::ComputeMode::Full,
            )
        });
        let input_timer = Instant::now();
        flush_pending_focus_callbacks();
        timings.input += input_timer.elapsed();
        crate::component_tree::flush_pending_globally_positioned_callbacks();
        let pending_keyboard_retry = pending_keyboard_retry
            || TesseraRuntime::with(|runtime| runtime.component_tree.has_pending_focus_reveal());

        let draw_cost = draw_timer.elapsed();
        debug!("Draw commands computed in {draw_cost:?}");
        (
            graph,
            window_requests,
            draw_cost,
            layout_diagnostics,
            timings,
            pending_focus_move_retry,
            pending_focus_reveal_retry,
            pending_keyboard_retry,
        )
    }

    #[cfg(feature = "debug-dirty-overlay")]
    fn layout_node_overlay_rect(
        metadatas: &crate::component_tree::ComponentNodeMetaDatas,
        node_id: crate::NodeId,
    ) -> Option<PxRect> {
        let metadata = metadatas.get(&node_id)?;
        let abs_position = metadata.abs_position?;
        let computed_data = metadata.computed_data?;
        if computed_data.width.0 <= 0 || computed_data.height.0 <= 0 {
            return None;
        }
        let node_rect = PxRect::from_position_size(
            abs_position,
            PxSize::new(computed_data.width, computed_data.height),
        );
        Some(
            metadata
                .event_clip_rect()
                .and_then(|clip_rect| clip_rect.intersection(&node_rect))
                .unwrap_or(node_rect),
        )
    }

    #[cfg(feature = "debug-dirty-overlay")]
    fn collect_dirty_overlay_rects(
        screen_size: PxSize,
        build_tree_result: &BuildTreeResult,
    ) -> Vec<PxRect> {
        use crate::component_tree::{NodeRole, direct_layout_children};

        if matches!(build_tree_result.mode(), BuildTreeMode::SkipNoInvalidation) {
            return Vec::new();
        }
        if matches!(build_tree_result.mode(), BuildTreeMode::RootRecompose) {
            if build_tree_result.had_invalidations() {
                return vec![PxRect::from_position_size(PxPosition::ZERO, screen_size)];
            }
            return Vec::new();
        }
        TesseraRuntime::with(|rt| {
            let tree = rt.component_tree.tree();
            let metadatas = rt.component_tree.metadatas();
            let mut rects = Vec::new();
            for instance_key in build_tree_result.dirty_replay_roots() {
                let Some(node_id) = rt
                    .component_tree
                    .find_node_id_by_instance_key(*instance_key)
                else {
                    continue;
                };
                let layout_nodes = match tree.get(node_id) {
                    Some(node_ref) if node_ref.get().role == NodeRole::Layout => vec![node_id],
                    Some(_) => direct_layout_children(node_id, tree).to_vec(),
                    None => continue,
                };
                for layout_node_id in layout_nodes {
                    if let Some(rect) = Self::layout_node_overlay_rect(metadatas, layout_node_id) {
                        rects.push(rect);
                    }
                }
            }
            rects
        })
    }

    /// Perform the actual GPU rendering for the provided commands and return
    /// the render duration.
    #[cfg(not(feature = "debug-dirty-overlay"))]
    #[instrument(level = "debug", skip(args, graph))]
    fn perform_render<'a>(
        args: &mut RenderFrameArgs<'a>,
        graph: RenderGraph,
    ) -> (std::time::Duration, RenderSurfaceOutcome) {
        #[cfg(feature = "profiling")]
        let _profiler_guard =
            ProfilerScopeGuard::new(ProfilerPhase::RenderFrame, None, None, Some("render_frame"));
        let render_timer = Instant::now();

        // skip actual rendering if window is minimized
        if TesseraRuntime::with(|rt| rt.window_minimized) {
            return (render_timer.elapsed(), RenderSurfaceOutcome::Dropped);
        }

        debug!("Rendering draw commands...");
        let outcome = args.app.render(graph);
        let render_cost = render_timer.elapsed();
        debug!("Rendered to surface in {render_cost:?}");
        (render_cost, outcome)
    }

    #[cfg(feature = "debug-dirty-overlay")]
    #[instrument(level = "debug", skip(args, graph, dirty_overlay_rects))]
    fn perform_render<'a>(
        args: &mut RenderFrameArgs<'a>,
        graph: RenderGraph,
        dirty_overlay_rects: &[PxRect],
    ) -> (std::time::Duration, RenderSurfaceOutcome) {
        #[cfg(feature = "profiling")]
        let _profiler_guard =
            ProfilerScopeGuard::new(ProfilerPhase::RenderFrame, None, None, Some("render_frame"));
        let render_timer = Instant::now();

        // skip actual rendering if window is minimized
        if TesseraRuntime::with(|rt| rt.window_minimized) {
            return (render_timer.elapsed(), RenderSurfaceOutcome::Dropped);
        }

        debug!("Rendering draw commands...");
        let outcome = args.app.render(graph, dirty_overlay_rects);
        let render_cost = render_timer.elapsed();
        debug!("Rendered to surface in {render_cost:?}");
        (render_cost, outcome)
    }

    #[instrument(level = "debug", skip(context))]
    fn execute_render_frame(context: RenderFrameContext<'_, F>) -> RenderFrameOutcome {
        let RenderFrameContext {
            entry_point,
            args,
            accessibility_enabled,
            decorations,
            window_label,
            frame_idx,
            last_cursor_icon,
            #[cfg(feature = "profiling")]
            redraw_reasons,
        } = context;
        #[cfg(feature = "profiling")]
        profiler_begin_frame(frame_idx);
        begin_frame_clock(Instant::now());
        begin_frame_build_invalidations();
        // Tick frame-nanos receivers before build so their state writes are
        // consumed by the current recomposition pass.
        tick_frame_clock_with_cursor(args.cursor_state);
        // notify the windowing system before rendering
        // this will help winit to properly schedule and make assumptions about
        // its internal state
        args.app.window().pre_present_notify();
        // and tell runtime the new size
        TesseraRuntime::with_mut(|rt| {
            rt.component_tree.begin_frame_diagnostics();
            rt.window_size = args.app.size().into();
        });
        // Build the component tree and measure time
        let mut build_tree_result = build_component_tree(entry_point);
        debug!("Component tree build mode: {:?}", build_tree_result.mode());

        // Compute draw commands
        let screen_size: PxSize = args.app.size().into();
        let (
            mut new_graph,
            mut window_requests,
            mut draw_cost,
            mut layout_diagnostics,
            mut timings,
            mut pending_focus_move_retry,
            mut pending_focus_reveal_retry,
            mut pending_keyboard_retry,
        ) = Self::compute_draw_commands(args, screen_size, frame_idx, None, false, false);
        let mut settling_retries = 0usize;
        while pending_focus_move_retry.is_some()
            || pending_focus_reveal_retry
            || frame_settling_can_progress(pending_keyboard_retry)
        {
            let focus_retry = pending_focus_move_retry.is_some()
                || pending_focus_reveal_retry
                || pending_keyboard_retry;
            if settling_retries >= MAX_FRAME_SETTLING_RETRIES
                || (focus_retry && !frame_settling_can_progress(pending_keyboard_retry))
            {
                break;
            }

            settling_retries += 1;
            if focus_retry || has_ready_build_invalidations() {
                build_tree_result.absorb_retry(build_component_tree(entry_point));
            }

            let (
                retry_graph,
                retry_window_requests,
                retry_draw_cost,
                retry_layout_diagnostics,
                retry_timings,
                next_focus_move_retry,
                next_focus_reveal_retry,
                next_keyboard_retry,
            ) = Self::compute_draw_commands(
                args,
                screen_size,
                frame_idx,
                pending_focus_move_retry,
                pending_focus_reveal_retry,
                true,
            );
            new_graph = retry_graph;
            window_requests.settle(retry_window_requests);
            draw_cost += retry_draw_cost;
            layout_diagnostics.accumulate_pass(retry_layout_diagnostics);
            timings.record += retry_timings.record;
            timings.scene += retry_timings.scene;
            timings.input += retry_timings.input;
            pending_focus_move_retry = next_focus_move_retry;
            pending_focus_reveal_retry = next_focus_reveal_retry;
            pending_keyboard_retry = next_keyboard_retry;
        }
        if pending_focus_reveal_retry
            && (has_pending_build_invalidations() || has_pending_layout_invalidations())
        {
            TesseraRuntime::with_mut(|runtime| {
                runtime
                    .component_tree
                    .focus_owner_mut()
                    .retain_reveal_retry();
            });
        }
        prune_persistent_focus_handles();
        #[cfg(not(feature = "profiling"))]
        let _ = layout_diagnostics;
        #[cfg(feature = "debug-dirty-overlay")]
        let dirty_overlay_rects =
            Self::collect_dirty_overlay_rects(screen_size, &build_tree_result);
        #[cfg(feature = "debug-dirty-overlay")]
        let overlay_clear_pending = !dirty_overlay_rects.is_empty();
        let (render_cost, render_outcome) = Self::perform_render(
            args,
            new_graph,
            #[cfg(feature = "debug-dirty-overlay")]
            &dirty_overlay_rects,
        );
        let record = timings.record + timings.scene;
        // The rest of draw-command preparation is layout and geometry work.
        let layout = draw_cost.saturating_sub(record + timings.input);
        Self::log_frame_stats(
            build_tree_result.duration(),
            layout,
            timings.input,
            record,
            render_cost,
        );

        #[cfg(feature = "profiling")]
        let frame_meta = {
            let render_breakdown = args.app.last_render_breakdown();
            let render_duration_ns = Some(render_cost.as_nanos());
            let render_acquire_ns = render_breakdown.map(|breakdown| breakdown.acquire.as_nanos());
            let render_build_passes_ns =
                render_breakdown.map(|breakdown| breakdown.build_passes.as_nanos());
            let render_encode_ns = render_breakdown.map(|breakdown| breakdown.encode.as_nanos());
            let render_submit_ns = render_breakdown.map(|breakdown| breakdown.submit.as_nanos());
            let render_present_ns = render_breakdown.map(|breakdown| breakdown.present.as_nanos());
            #[cfg(not(target_arch = "wasm32"))]
            let render_gpu_ns = render_breakdown
                .and_then(|_| args.app.read_gpu_time())
                .map(|time| time.as_nanos());
            #[cfg(target_arch = "wasm32")]
            let render_gpu_ns = None;
            let inter_frame_wait_ns = (frame_idx > 0).then(|| frame_delta().as_nanos());
            let nodes = TesseraRuntime::with_mut(|rt| rt.component_tree.profiler_nodes());
            FrameMeta {
                frame_idx,
                build_mode: build_tree_result.profiler_build_mode(),
                redraw_reasons,
                inter_frame_wait_ns,
                partial_replay_nodes: build_tree_result.partial_replay_nodes(),
                total_nodes_before_build: build_tree_result.total_nodes_before_build(),
                render_time_ns: render_duration_ns,
                render_prepare_ns: None,
                render_acquire_ns,
                render_build_passes_ns,
                render_encode_ns,
                render_submit_ns,
                render_present_ns,
                render_gpu_ns,
                render_passes: render_breakdown.map(|breakdown| breakdown.render_passes),
                srgb_passes: render_breakdown.map(|breakdown| breakdown.srgb_passes),
                reads_scene_passes: render_breakdown.map(|breakdown| breakdown.reads_scene_passes),
                build_tree_time_ns: Some(build_tree_result.duration().as_nanos()),
                draw_time_ns: Some(draw_cost.as_nanos()),
                record_time_ns: Some(timings.record.as_nanos()),
                frame_total_ns: None,
                layout_diagnostics: Some(layout_diagnostics),
                nodes,
            }
        };

        // Prepare accessibility tree update before clearing the component tree
        // if needed
        let accessibility_update = if accessibility_enabled {
            Self::build_accessibility_update(window_label, false)
        } else {
            None
        };

        // Handle the window requests (cursor / IME)
        // Only set cursor when not at window edges to let window manager handle
        // resize cursors
        let cursor_position = args.cursor_state.position();
        let window_size = args.app.size();
        let resize_direction = (desktop_window_controls_available() && !decorations).then(|| {
            Self::cursor_resize_direction(cursor_position, window_size, Self::RESIZE_EDGE_THRESHOLD)
        });

        let mut applied_cursor_icon = last_cursor_icon;
        if let Some(direction) = resize_direction.flatten() {
            let icon = Self::cursor_icon_for_resize(direction);
            if applied_cursor_icon != Some(icon) {
                args.app
                    .window()
                    .set_cursor(winit::window::Cursor::Icon(icon));
                applied_cursor_icon = Some(icon);
            }
        } else {
            let should_set_cursor = Self::should_set_cursor_pos(
                cursor_position,
                window_size.width as f64,
                window_size.height as f64,
                Self::RESIZE_EDGE_THRESHOLD,
            );

            if should_set_cursor && applied_cursor_icon != Some(window_requests.cursor_icon) {
                args.app
                    .window()
                    .set_cursor(winit::window::Cursor::Icon(window_requests.cursor_icon));
                applied_cursor_icon = Some(window_requests.cursor_icon);
            }
        }

        let request_window_drag = window_requests
            .request_window_drag
            .filter(|_| desktop_window_controls_available());

        let restart_ime_input = args
            .ime_bridge_state
            .sync_app(args.app, window_requests.ime_request);
        #[cfg(not(target_os = "android"))]
        let _ = restart_ime_input;

        // End of frame cleanup
        args.cursor_state.frame_cleanup();

        let mut runtime_pending_work = RuntimePendingWork::capture(pending_keyboard_retry);
        runtime_pending_work.invalidation_pending |=
            args.app.resources().graphics.take_deferred_upload();

        RenderFrameOutcome {
            accessibility_update,
            request_window_drag,
            runtime_pending_work,
            render_outcome,
            applied_cursor_icon,
            #[cfg(target_os = "android")]
            restart_ime_input,
            #[cfg(feature = "profiling")]
            frame_meta,
            #[cfg(feature = "debug-dirty-overlay")]
            overlay_clear_pending,
        }
    }
}

impl<F, Output> Renderer<F>
where
    F: Fn() -> Output,
{
    fn desktop_platform_context(&self) -> Option<DesktopPlatformContext> {
        let _session = self.session.enter();
        let app = self.app.as_ref()?;
        let redraw_pending = self.redraw_request_pending.clone();
        let window = app.window_arc();
        let wake_handler = Rc::new(move || {
            Self::try_request_redraw(window.as_ref(), redraw_pending.as_ref());
        });
        Some(DesktopPlatformContext::new(
            app.window_arc(),
            self.pending_desktop_window_action.clone(),
            wake_handler,
        ))
    }

    fn take_pending_desktop_window_action(&self) -> Option<DesktopWindowAction> {
        let _session = self.session.enter();
        self.pending_desktop_window_action.take()
    }

    #[cfg(target_os = "android")]
    fn plugin_context(&self, event_loop: &ActiveEventLoop) -> Option<PluginContext> {
        let _session = self.session.enter();
        let desktop = self.desktop_platform_context()?;
        Some(PluginContext::new(
            desktop,
            event_loop.android_app().clone(),
            self.android_platform_view_host.clone(),
        ))
    }

    #[cfg(target_os = "ios")]
    fn plugin_context(&self, _event_loop: &ActiveEventLoop) -> Option<PluginContext> {
        let _session = self.session.enter();
        let desktop = self.desktop_platform_context()?;
        let scale_factor = desktop.window().scale_factor();
        let context = PluginContext::new_ios(desktop, self.ios_platform_views.clone());
        if let (Some(root), Some(main_thread)) = (context.ui_view(), objc2::MainThreadMarker::new())
        {
            self.ios_platform_views
                .borrow_mut()
                .set_root(root, scale_factor, main_thread);
        }
        Some(context)
    }

    #[cfg(target_os = "macos")]
    fn plugin_context(&self, _event_loop: &ActiveEventLoop) -> Option<PluginContext> {
        let _session = self.session.enter();
        let desktop = self.desktop_platform_context()?;
        let scale_factor = desktop.window().scale_factor();
        let context = PluginContext::new_macos(desktop, self.macos_platform_views.clone());
        if let (Some(root), Some(main_thread)) = (context.ns_view(), objc2::MainThreadMarker::new())
        {
            self.macos_platform_views
                .borrow_mut()
                .set_root(root, scale_factor, main_thread);
        }
        Some(context)
    }

    #[cfg(target_os = "windows")]
    fn plugin_context(&self, _event_loop: &ActiveEventLoop) -> Option<PluginContext> {
        let _session = self.session.enter();
        let desktop = self.desktop_platform_context()?;
        Some(PluginContext::new_windows(
            desktop,
            self.windows_platform_views.clone(),
        ))
    }

    #[cfg(target_os = "linux")]
    fn plugin_context(&self, _event_loop: &ActiveEventLoop) -> Option<PluginContext> {
        let _session = self.session.enter();
        let desktop = self.desktop_platform_context()?;
        Some(PluginContext::new_linux(
            desktop,
            self.linux_platform_views.clone(),
        ))
    }

    #[cfg(all(
        not(target_os = "android"),
        not(target_os = "ios"),
        not(target_os = "macos"),
        not(target_os = "windows"),
        not(target_os = "linux"),
        not(target_family = "wasm")
    ))]
    fn plugin_context(&self, _event_loop: &ActiveEventLoop) -> Option<PluginContext> {
        let _session = self.session.enter();
        let desktop = self.desktop_platform_context()?;
        Some(PluginContext::new(desktop))
    }

    #[cfg(target_family = "wasm")]
    fn plugin_context(&self, _event_loop: &ActiveEventLoop) -> Option<PluginContext> {
        let _session = self.session.enter();
        let desktop = self.desktop_platform_context()?;
        let host = self.app.as_ref()?.web_platform_views();
        Some(PluginContext::new_web(desktop, host))
    }

    fn try_request_redraw(window: &Window, redraw_pending: &AtomicBool) {
        if redraw_pending
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            window.request_redraw();
        }
    }

    fn request_redraw_now(&self) {
        #[cfg(target_os = "ios")]
        if self.ios_suspended {
            return;
        }
        #[cfg(target_os = "android")]
        if self.android_suspended {
            return;
        }
        let _session = self.session.enter();
        #[cfg(target_os = "ios")]
        if self.ios_display_link.is_some() {
            self.redraw_request_pending.store(true, Ordering::Release);
            return;
        }
        #[cfg(target_os = "android")]
        if let Some(choreographer) = self.android_choreographer.as_ref() {
            self.redraw_request_pending.store(true, Ordering::Release);
            choreographer.schedule();
            return;
        }
        if let Some(app) = self.app.as_ref() {
            Self::try_request_redraw(app.window(), self.redraw_request_pending.as_ref());
        }
    }

    #[cfg(target_os = "android")]
    fn ensure_android_choreographer(&mut self) {
        if self.android_choreographer.is_none()
            && let Some(proxy) = self.event_loop_proxy.clone()
        {
            self.android_choreographer =
                crate::android::choreographer::AndroidChoreographer::new(move || {
                    let _ = proxy.send_event(RendererUserEvent::ChoreographerTick);
                });
        }
    }

    #[cfg(target_os = "ios")]
    fn ensure_ios_display_link(&mut self) {
        if self.ios_display_link.is_none()
            && let Some(mtm) = objc2::MainThreadMarker::new()
            && let Some(proxy) = self.event_loop_proxy.clone()
        {
            self.ios_display_link = Some(crate::ios::display_link::IosDisplayLink::new(
                mtm,
                self.app.as_ref().map(RenderCore::window),
                move || {
                    let _ = proxy.send_event(RendererUserEvent::DisplayLinkTick);
                },
            ));
        }
    }

    fn install_runtime_redraw_waker(&self) {
        let _session = self.session.enter();
        let Some(proxy) = self.event_loop_proxy.clone() else {
            clear_redraw_waker();
            return;
        };
        install_redraw_waker(Arc::new(move || {
            let _ = proxy.send_event(RendererUserEvent::RuntimeRedrawWake);
        }));
    }

    #[cfg(target_family = "wasm")]
    fn begin_web_initialization(&mut self, window: Arc<Window>) {
        let _session = self.session.enter();
        let Some(proxy) = self.event_loop_proxy.clone() else {
            error!("Missing event loop proxy for web renderer initialization");
            return;
        };

        self.web_init_in_progress = true;
        let epoch = self.web_init_epoch;
        let pending_web_inits = self.pending_web_inits.clone();
        let sample_count = self.config.sample_count;
        let transparent = self.config.window.transparent;
        let max_bindings = self.config.max_non_sampler_bindings;
        spawn_local(async move {
            let render_core =
                RenderCore::new(window, sample_count, transparent, max_bindings).await;
            pending_web_inits.borrow_mut().push((epoch, render_core));
            let _ = proxy.send_event(RendererUserEvent::WebInitReady(epoch));
        });
    }

    #[cfg(target_family = "wasm")]
    fn finish_web_initialization(&mut self, event_loop: &ActiveEventLoop, epoch: u64) -> bool {
        let _session = self.session.enter();
        let pending_render_core = {
            let mut pending_web_inits = self.pending_web_inits.borrow_mut();
            pending_web_inits
                .iter()
                .position(|(ready_epoch, _)| *ready_epoch == epoch)
                .map(|position| pending_web_inits.remove(position).1)
        };
        let Some(mut render_core) = pending_render_core else {
            return false;
        };

        if epoch != self.web_init_epoch {
            return false;
        }

        let mut context = PipelineContext::new(&mut render_core);
        for module in &self.modules {
            module.register_pipelines(&mut context);
        }

        let web_touch_history = {
            use winit::platform::web::WindowExtWebSys;
            render_core
                .window()
                .canvas()
                .and_then(|canvas| crate::web_touch_history::WebTouchHistoryBridge::new(&canvas))
        };
        self._web_touch_history = web_touch_history;
        self.app = Some(render_core);
        self.web_init_in_progress = false;
        self.apply_pending_window_size();
        self.install_runtime_redraw_waker();
        #[cfg(feature = "profiling")]
        self.request_redraw_with_reasons(WakeSource::Lifecycle, vec![RedrawReason::Startup]);
        #[cfg(not(feature = "profiling"))]
        self.request_redraw_now();

        if let Some(context) = self.plugin_context(event_loop) {
            let _session = self.session.enter();
            crate::plugin::plugins_resumed(context);
        }
        true
    }

    #[cfg(feature = "profiling")]
    fn request_redraw_with_reasons(&mut self, source: WakeSource, mut reasons: Vec<RedrawReason>) {
        #[cfg(target_os = "ios")]
        if self.ios_suspended {
            return;
        }
        #[cfg(target_os = "android")]
        if self.android_suspended {
            return;
        }
        let _session = self.session.enter();
        reasons.sort_unstable();
        reasons.dedup();
        if reasons.is_empty() {
            return;
        }

        self.pending_redraw_reasons.extend(reasons.iter().copied());

        submit_wake_meta(WakeMeta {
            frame_idx: self.frame_index,
            source,
            reasons: reasons.clone(),
        });

        self.request_redraw_now();
    }

    #[cfg(feature = "profiling")]
    fn take_pending_redraw_reasons(&mut self) -> Vec<RedrawReason> {
        let _session = self.session.enter();
        std::mem::take(&mut self.pending_redraw_reasons)
            .into_iter()
            .collect()
    }

    // These keep behavior identical but reduce per-function complexity.
    fn handle_close_requested(&mut self, event_loop: &ActiveEventLoop) {
        let _session = self.session.enter();
        if let Some(context) = self.plugin_context(event_loop) {
            crate::plugin::plugins_shutdown(&context);
        }
        if let Some(ref app) = self.app
            && let Err(e) = app.save_pipeline_cache()
        {
            warn!("Failed to save pipeline cache: {}", e);
        }
        event_loop.exit();
    }

    fn apply_window_drag(&mut self, window: &Window, _request: WindowDragRequest) {
        let _session = self.session.enter();
        if !desktop_window_controls_available() {
            return;
        }
        #[cfg(target_os = "macos")]
        if let Some(press) = _request.mouse_press {
            self.macos_titlebar.handle_press(press);
            self.update_native_window_shape(window);
            return;
        }
        if let Err(err) = window.drag_window() {
            warn!("Failed to start window drag: {}", err);
        }
        self.update_native_window_shape(window);
    }

    fn apply_desktop_window_action(&mut self, window: &Window, action: DesktopWindowAction) {
        let _session = self.session.enter();
        match action {
            DesktopWindowAction::Minimize => {
                window.set_minimized(true);
            }
            DesktopWindowAction::Maximize => {
                window.set_maximized(true);
            }
            DesktopWindowAction::ToggleMaximize => {
                window.set_maximized(!window.is_maximized());
            }
            DesktopWindowAction::Close => {
                self.pending_close_requested = true;
            }
        }
        self.update_native_window_shape(window);
    }

    /// Applies the most recent window size observed before the render core was
    /// installed so the surface matches the real canvas size on the first
    /// frame.
    fn apply_pending_window_size(&mut self) {
        let _session = self.session.enter();
        let live_size = self
            .app
            .as_ref()
            .map(|app| window_drawable_size(app.window()));
        let size = resolve_startup_window_size(self.pending_window_size.take(), live_size);
        let Some(size) = size else {
            return;
        };
        self.handle_resized(size);
    }

    #[cfg(not(target_family = "wasm"))]
    fn reveal_window_if_pending(&mut self) {
        if !self.pending_initial_reveal {
            return;
        }
        self.pending_initial_reveal = false;
        if let Some(app) = self.app.as_ref() {
            let window = app.window();
            window.set_visible(true);
            self.update_native_window_shape(window);
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn schedule_initial_reveal_retry(&mut self) {
        if !self.pending_initial_reveal {
            return;
        }
        if let Some(proxy) = self.event_loop_proxy.as_ref()
            && proxy
                .send_event(RendererUserEvent::RetryInitialReveal)
                .is_ok()
        {
            return;
        }
        self.request_redraw_now();
    }

    fn handle_resized(&mut self, size: winit::dpi::PhysicalSize<u32>) {
        let _session = self.session.enter();
        // Obtain the app inside the method to avoid holding a mutable borrow
        // across other borrows of `self`.
        let app = match self.app.as_mut() {
            Some(app) => app,
            None => {
                // The render core may still be initializing (asynchronously on
                // the web). Keep the size so it is applied once the core is
                // installed instead of leaving the surface stale until the next
                // resize.
                self.pending_window_size = Some(size);
                return;
            }
        };
        let window = app.window_arc();
        #[cfg(target_family = "wasm")]
        let size = if size.width > 0 && size.height > 0 {
            web_canvas_physical_size(&window).unwrap_or(size)
        } else {
            size
        };

        if size.width == 0 || size.height == 0 {
            TesseraRuntime::with_mut(|rt| {
                if !rt.window_minimized {
                    rt.window_minimized = true;
                }
            });
        } else {
            TesseraRuntime::with_mut(|rt| {
                if rt.window_minimized {
                    rt.window_minimized = false;
                }
            });
            app.resize(size);
            #[cfg(not(target_family = "wasm"))]
            if self.pending_initial_reveal {
                self.schedule_initial_reveal_retry();
            }
        }
        self.update_native_window_shape(&window);
    }

    fn handle_cursor_moved(&mut self, position: winit::dpi::PhysicalPosition<f64>) {
        let _session = self.session.enter();
        if self.resize_in_progress {
            return;
        }
        let px_position = PxPosition::from_f64_arr2([position.x, position.y]);
        // Update cursor position
        self.cursor_state.update_position(px_position);
        self.cursor_state.push_event(PointerChange::new(
            Instant::now(),
            MOUSE_POINTER_ID,
            CursorEventContent::Moved(px_position),
            GestureState::TapCandidate,
        ));
        debug!("Cursor moved to: {}, {}", position.x, position.y);
    }

    #[cfg(target_os = "linux")]
    fn route_linux_pointer(
        &mut self,
        route: impl FnOnce(&mut crate::linux_platform_views::LinuxPlatformViews) -> (bool, bool),
    ) -> bool {
        let Some(host) = self.linux_platform_views.as_ref() else {
            return false;
        };
        let (consumed, native_press) = route(&mut host.borrow_mut());
        if native_press {
            crate::focus::clear_focus(true);
            self.sync_wayland_ime();
        }
        consumed
    }

    #[cfg(target_os = "linux")]
    fn sync_wayland_ime(&mut self) {
        let Some(app) = self.app.as_ref() else {
            return;
        };
        let native = app
            .linux_platform_views()
            .and_then(|host| host.borrow().focused_ime_request());
        if let Some((client, request)) = native {
            self.ime_bridge_state
                .sync_window(app.window(), Some(client), request);
        } else if self.ime_bridge_state.wayland_client.is_some() {
            self.ime_bridge_state.sync_window(app.window(), None, None);
        }
    }

    #[cfg(target_os = "windows")]
    fn route_windows_pointer(
        &mut self,
        route: impl FnOnce(
            &mut crate::windows_platform_views::WindowsPlatformViews,
        ) -> crate::windows_platform_views::RoutedPointerInput,
    ) -> bool {
        let Some(host) = self.windows_platform_views.as_ref() else {
            return false;
        };
        let event = route(&mut host.borrow_mut());
        let consumed = event.consumed;
        if event.native_press {
            crate::focus::clear_focus(true);
        }
        event.dispatch();
        consumed
    }

    fn handle_cursor_left(&mut self) {
        let _session = self.session.enter();
        // Clear cursor position when it leaves the window
        // This also set the position to None
        self.cursor_state.clear();
        self.last_cursor_icon = None;
        debug!("Cursor left the window");
    }

    fn push_accessibility_update(&mut self, tree_update: TreeUpdate) {
        let _session = self.session.enter();
        if let Some(adapter) = self.accessibility_adapter.as_mut() {
            adapter.update_if_active(|| tree_update);
        }
    }

    fn send_accessibility_update(&mut self) {
        let _session = self.session.enter();
        if let Some(tree_update) = Self::build_accessibility_update(&self.config.window_title, true)
        {
            self.push_accessibility_update(tree_update);
        }
    }

    fn build_accessibility_update(window_label: &str, full: bool) -> Option<TreeUpdate> {
        TesseraRuntime::with_mut(|runtime| {
            runtime
                .component_tree
                .accessibility_update(Some(window_label), full)
        })
    }

    fn handle_mouse_input(
        &mut self,
        state: winit::event::ElementState,
        button: winit::event::MouseButton,
    ) {
        let _session = self.session.enter();
        let Some(event_content) = CursorEventContent::from_press_event(state, button) else {
            return; // Ignore unsupported buttons
        };

        if self.resize_in_progress {
            if matches!(
                event_content,
                CursorEventContent::Released(PressKeyEventType::Left)
            ) {
                self.resize_in_progress = false;
            }
            return;
        }

        if matches!(
            event_content,
            CursorEventContent::Pressed(PressKeyEventType::Left)
        ) && desktop_window_controls_available()
            && !self.config.window.decorations
            && let Some(app) = self.app.as_ref()
        {
            let window_size = app.size();
            let direction = Self::cursor_resize_direction(
                self.cursor_state.position(),
                window_size,
                Self::RESIZE_EDGE_THRESHOLD,
            );
            if let Some(direction) = direction {
                if let Err(err) = app.window().drag_resize_window(direction) {
                    warn!("Failed to start window resize: {}", err);
                } else {
                    self.resize_in_progress = true;
                    self.cursor_state.clear();
                    debug!("Started native border resize; suppressing cursor input");
                }
                return;
            }
        }
        let event = PointerChange::new(
            Instant::now(),
            MOUSE_POINTER_ID,
            event_content,
            GestureState::TapCandidate,
        );
        #[cfg(target_os = "macos")]
        if matches!(
            event.content,
            CursorEventContent::Pressed(PressKeyEventType::Left)
        ) {
            self.macos_titlebar.record_press(event.timestamp);
        }
        if state == winit::event::ElementState::Pressed {
            TesseraRuntime::with_mut(|runtime| {
                runtime
                    .component_tree
                    .focus_owner_mut()
                    .record_pointer_press(event.timestamp);
            });
        }
        self.cursor_state.push_event(event);
        debug!("Mouse input: {state:?} button {button:?}");
    }

    fn handle_mouse_wheel(&mut self, delta: winit::event::MouseScrollDelta) {
        let _session = self.session.enter();
        if self.resize_in_progress {
            return;
        }
        let scroll = ScrollEventContent::from_wheel(delta);
        let discrete = crate::scroll::is_discrete_platform_wheel(&scroll);
        if !scroll.delta_x.is_finite()
            || !scroll.delta_y.is_finite()
            || (scroll.delta_x == 0.0 && scroll.delta_y == 0.0)
        {
            return;
        }
        let mut event = PointerChange::new(
            Instant::now(),
            MOUSE_POINTER_ID,
            CursorEventContent::Scroll(scroll),
            GestureState::Dragged,
        );
        event.scroll_discrete = Some(discrete);
        self.cursor_state.push_event(event);
        debug!("Mouse scroll: {delta:?}");
    }

    fn handle_touch(&mut self, touch_event: winit::event::Touch) {
        let _session = self.session.enter();
        if self.resize_in_progress {
            return;
        }
        let pos = PxPosition::from_f64_arr2([touch_event.location.x, touch_event.location.y]);
        debug!(
            "Touch event: id {}, phase {:?}, position {:?}",
            touch_event.id, touch_event.phase, pos
        );
        #[cfg(target_os = "android")]
        let (historical_samples, event_time) = {
            let (samples, hardware_time) = crate::android::touch_history::take_touch_samples(
                touch_event.id,
                touch_event.phase,
            );
            (samples, hardware_time.unwrap_or_else(Instant::now))
        };
        #[cfg(target_family = "wasm")]
        let event_time =
            crate::web_touch_history::take_touch_timestamp(touch_event.id, touch_event.phase)
                .unwrap_or_else(Instant::now);
        #[cfg(all(not(target_os = "android"), not(target_family = "wasm")))]
        let event_time = Instant::now();

        match touch_event.phase {
            winit::event::TouchPhase::Started => {
                TesseraRuntime::with_mut(|runtime| {
                    runtime
                        .component_tree
                        .focus_owner_mut()
                        .record_pointer_press(event_time);
                });
                self.cursor_state
                    .handle_touch_start_at(touch_event.id, pos, event_time);
            }
            winit::event::TouchPhase::Moved => {
                #[cfg(target_os = "android")]
                for sample in historical_samples {
                    if let Some(scroll_event) = self.cursor_state.handle_touch_move_at(
                        touch_event.id,
                        sample.position,
                        sample.timestamp,
                    ) {
                        self.cursor_state.push_event(scroll_event);
                    }
                }
                if let Some(scroll_event) =
                    self.cursor_state
                        .handle_touch_move_at(touch_event.id, pos, event_time)
                {
                    self.cursor_state.push_event(scroll_event);
                }
            }
            winit::event::TouchPhase::Ended => {
                self.cursor_state
                    .handle_touch_end_at_position(touch_event.id, pos, event_time);
            }
            winit::event::TouchPhase::Cancelled => {
                self.cursor_state
                    .handle_touch_cancel_at(touch_event.id, event_time);
            }
        }
    }

    fn handle_keyboard_input(&mut self, event: winit::event::KeyEvent) {
        let _session = self.session.enter();
        debug!("Keyboard input: {event:?}");
        TesseraRuntime::with_mut(|runtime| {
            runtime
                .component_tree
                .focus_owner_mut()
                .record_keyboard_input(event.state, Instant::now());
        });
        self.keyboard_state.push_event(event.into());
    }

    fn flush_focused_input(&mut self) {
        if self.app.is_none() {
            return;
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.receive_platform_view_focus();
        let modifiers = self.keyboard_state.modifiers();
        let keyboard = self.keyboard_state.take_events();
        let ime = self.ime_state.take_events();
        let requests = TesseraRuntime::with_mut(|runtime| {
            runtime.component_tree.flush_focused_input(
                &mut self.cursor_state,
                modifiers,
                keyboard,
                ime,
            )
        });
        flush_pending_focus_callbacks();
        if let Some(request) = requests.request_window_drag {
            let window = self
                .app
                .as_ref()
                .expect("window requests follow app creation")
                .window_arc();
            self.apply_window_drag(&window, request);
        }
        let request = requests.ime_request.filter(|request| {
            TesseraRuntime::with(|runtime| {
                request.client_id == runtime.component_tree.focus_owner().active_handle_id()
            })
        });
        // The next native event must see edits made by this event, before the next frame.
        let restart_ime_input = self.ime_bridge_state.sync_app(
            self.app.as_ref().expect("IME requests follow app creation"),
            request,
        );
        #[cfg(target_os = "android")]
        if restart_ime_input {
            crate::android::insets::restart_ime_input(&self.android_app);
        }
        #[cfg(not(target_os = "android"))]
        let _ = restart_ime_input;
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.send_platform_view_focus();
    }

    #[cfg(target_os = "android")]
    fn receive_platform_view_focus(&self) {
        if let Some(host) = &self.android_platform_view_host {
            TesseraRuntime::with_mut(|runtime| {
                host.receive_focus(runtime.component_tree.focus_owner_mut());
            });
        }
    }

    #[cfg(target_os = "android")]
    fn send_platform_view_focus(&self) {
        if let Some(host) = &self.android_platform_view_host {
            let target = TesseraRuntime::with(|runtime| {
                runtime.component_tree.focus_owner().native_focus_target()
            });
            host.send_focus(target);
        }
    }

    #[cfg(target_os = "ios")]
    fn receive_platform_view_focus(&self) {
        TesseraRuntime::with_mut(|runtime| {
            self.ios_platform_views
                .borrow_mut()
                .sync_focus(runtime.component_tree.focus_owner_mut());
        });
    }

    #[cfg(target_os = "ios")]
    fn send_platform_view_focus(&self) {
        let target = TesseraRuntime::with(|runtime| {
            runtime.component_tree.focus_owner().native_focus_target()
        });
        if let Some((id, backwards)) = target {
            let mut responders = self.ios_platform_views.borrow().keyboard_responders(id);
            if responders.iter().any(|view| view.isFirstResponder()) {
                return;
            }
            if backwards {
                responders.reverse();
            }
            for view in responders {
                if view.becomeFirstResponder() {
                    return;
                }
            }
        } else if self.ime_bridge_state.current_request.is_none() {
            let root = self.ios_platform_views.borrow().keyboard_root();
            if let Some(root) = root
                && !root.isFirstResponder()
            {
                root.becomeFirstResponder();
            }
        }
    }

    #[cfg(target_os = "ios")]
    fn try_native_tab(&self, event: &winit::event::KeyEvent) -> bool {
        use winit::{
            event::ElementState,
            keyboard::{Key, NamedKey},
        };

        let modifiers = self.keyboard_state.modifiers();
        if event.state != ElementState::Pressed
            || event.logical_key != Key::Named(NamedKey::Tab)
            || modifiers.control_key()
            || modifiers.alt_key()
            || modifiers.super_key()
        {
            return false;
        }
        let Some((id, _)) = TesseraRuntime::with(|runtime| {
            runtime.component_tree.focus_owner().native_focus_target()
        }) else {
            return false;
        };
        let mut responders = self.ios_platform_views.borrow().keyboard_responders(id);
        if modifiers.shift_key() {
            responders.reverse();
        }
        let Some(index) = responders.iter().position(|view| view.isFirstResponder()) else {
            return false;
        };
        responders[index + 1..]
            .iter()
            .any(|view| view.becomeFirstResponder())
    }

    fn handle_redraw_requested(&mut self, event_loop: &ActiveEventLoop) {
        #[cfg(target_os = "ios")]
        if self.ios_suspended {
            return;
        }
        let _session = self.session.enter();
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.receive_platform_view_focus();
        self.redraw_request_pending.store(false, Ordering::Release);
        let mut app = match self.app.take() {
            Some(app) => app,
            None => return,
        };

        #[cfg(feature = "profiling")]
        let frame_timer = Instant::now();
        crate::window_insets::platform::refresh(app.window(), event_loop);
        app.resize_if_needed();
        let accessibility_enabled =
            self.accessibility_adapter.is_some() && self.accessibility_active;
        let frame_idx = self.frame_index;
        #[cfg(feature = "profiling")]
        let redraw_reasons = self.take_pending_redraw_reasons();
        let window_label = &self.config.window_title;
        let RenderFrameOutcome {
            accessibility_update,
            request_window_drag,
            runtime_pending_work,
            render_outcome,
            applied_cursor_icon,
            #[cfg(target_os = "android")]
            restart_ime_input,
            #[cfg(feature = "profiling")]
            mut frame_meta,
            #[cfg(feature = "debug-dirty-overlay")]
            overlay_clear_pending,
        } = {
            let mut args = RenderFrameArgs {
                cursor_state: &mut self.cursor_state,
                keyboard_state: &mut self.keyboard_state,
                ime_state: &mut self.ime_state,
                ime_bridge_state: &mut self.ime_bridge_state,
                app: &mut app,
            };
            Self::execute_render_frame(RenderFrameContext {
                entry_point: &self.entry_point,
                args: &mut args,
                accessibility_enabled,
                decorations: self.config.window.decorations,
                window_label,
                frame_idx,
                last_cursor_icon: self.last_cursor_icon,
                #[cfg(feature = "profiling")]
                redraw_reasons,
            })
        };
        self.last_cursor_icon = applied_cursor_icon;

        if let Some(request) = request_window_drag {
            self.apply_window_drag(app.window(), request);
        }
        #[cfg(target_os = "macos")]
        self.macos_titlebar.clear();
        if let Some(action) = self.take_pending_desktop_window_action() {
            self.apply_desktop_window_action(app.window(), action);
        }

        self.frame_index = self.frame_index.wrapping_add(1);

        if let Some(tree_update) = accessibility_update {
            self.push_accessibility_update(tree_update);
        }

        #[cfg(feature = "profiling")]
        {
            frame_meta.frame_total_ns = Some(frame_timer.elapsed().as_nanos());
            submit_frame_meta(frame_meta);
            profiler_end_frame();
        }

        self.app = Some(app);
        #[cfg(target_os = "linux")]
        if let (Some(app), Some(host)) = (&self.app, &self.linux_platform_views)
            && app.window().has_focus()
            && host.borrow_mut().apply_wayland_focus_request()
        {
            crate::focus::clear_focus(true);
            self.sync_wayland_ime();
            self.request_redraw_now();
        }
        #[cfg(target_os = "android")]
        if restart_ime_input {
            crate::android::insets::restart_ime_input(&self.android_app);
        }
        #[cfg(any(target_os = "android", target_os = "ios"))]
        self.send_platform_view_focus();
        #[cfg(target_os = "android")]
        if let Some(back) = self.android_back.as_mut() {
            back.set_enabled(crate::system_back::enabled());
        }

        #[cfg(not(target_family = "wasm"))]
        if self.pending_initial_reveal {
            match render_outcome {
                RenderSurfaceOutcome::Presented => {
                    self.reveal_window_if_pending();
                }
                RenderSurfaceOutcome::Retry | RenderSurfaceOutcome::Occluded => {
                    self.schedule_initial_reveal_retry();
                }
                RenderSurfaceOutcome::Dropped => {}
            }
        } else if render_outcome == RenderSurfaceOutcome::Retry {
            self.request_redraw_now();
        }
        #[cfg(target_family = "wasm")]
        if render_outcome == RenderSurfaceOutcome::Retry {
            self.request_redraw_now();
        }

        if runtime_pending_work.requires_redraw() {
            #[cfg(feature = "profiling")]
            self.request_redraw_with_reasons(
                WakeSource::Runtime,
                runtime_pending_work.redraw_reasons(),
            );
            #[cfg(not(feature = "profiling"))]
            self.request_redraw_now();
        }
        #[cfg(feature = "debug-dirty-overlay")]
        if overlay_clear_pending {
            self.request_redraw_now();
        }
    }
}

#[cfg(target_family = "wasm")]
fn web_canvas_physical_size(window: &Window) -> Option<winit::dpi::PhysicalSize<u32>> {
    use winit::platform::web::WindowExtWebSys;

    let canvas = window.canvas()?;
    let style = web_sys::window()?.get_computed_style(&canvas).ok()??;
    let pixels = |property: &str| -> Option<f64> {
        style
            .get_property_value(property)
            .ok()?
            .strip_suffix("px")?
            .parse()
            .ok()
    };
    let mut width = pixels("width")?;
    let mut height = pixels("height")?;
    if style.get_property_value("box-sizing").ok()? == "border-box" {
        width -= pixels("padding-left")?
            + pixels("padding-right")?
            + pixels("border-left-width")?
            + pixels("border-right-width")?;
        height -= pixels("padding-top")?
            + pixels("padding-bottom")?
            + pixels("border-top-width")?
            + pixels("border-bottom-width")?;
    }
    // Device-pixel content boxes can disagree with emulated DPI. Use the same
    // density as pointer coordinates so the canvas and input stay aligned.
    canvas_physical_size([width, height], window.scale_factor())
}

#[cfg(any(target_family = "wasm", test))]
fn canvas_physical_size(logical: [f64; 2], density: f64) -> Option<winit::dpi::PhysicalSize<u32>> {
    if !density.is_finite() || density <= 0.0 {
        return None;
    }
    let physical = logical.map(|size| size * density);
    if physical
        .iter()
        .any(|size| !size.is_finite() || *size <= 0.0 || *size > u32::MAX as f64)
    {
        return None;
    }
    Some(winit::dpi::PhysicalSize::new(
        physical[0].round().max(1.0) as u32,
        physical[1].round().max(1.0) as u32,
    ))
}

pub(crate) fn window_drawable_size(window: &Window) -> winit::dpi::PhysicalSize<u32> {
    // UIKit draws across the entire window, while Winit's inner size excludes the safe area.
    #[cfg(target_os = "ios")]
    {
        window.outer_size()
    }
    #[cfg(target_family = "wasm")]
    {
        web_canvas_physical_size(window).unwrap_or_else(|| window.inner_size())
    }
    #[cfg(all(not(target_os = "ios"), not(target_family = "wasm")))]
    {
        window.inner_size()
    }
}

fn sync_system_theme(window: &Window) {
    let controller = crate::SystemThemeController::current();
    controller.set(window.theme().map(crate::SystemTheme::from));
    controller.set_reduce_transparency(crate::window_theme::read_reduce_transparency());
    controller.set_liquid_glass_tint(crate::window_theme::read_liquid_glass_tint());
}

// Resize events may arrive before the asynchronous web render core is ready.
fn resolve_startup_window_size(
    pending: Option<winit::dpi::PhysicalSize<u32>>,
    live: Option<winit::dpi::PhysicalSize<u32>>,
) -> Option<winit::dpi::PhysicalSize<u32>> {
    fn usable(size: &winit::dpi::PhysicalSize<u32>) -> bool {
        size.width > 0 && size.height > 0
    }

    match pending {
        Some(size) if usable(&size) => Some(size),
        _ => live.filter(usable),
    }
}

/// Handle application lifecycle and window events.
impl<F, Output> ApplicationHandler<RendererUserEvent> for Renderer<F>
where
    F: Fn() -> Output,
{
    #[tracing::instrument(level = "debug", skip(self, event_loop))]
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let _session = self.session.enter();
        event_loop.set_control_flow(ControlFlow::Wait);
        let app_titlebar = self.config.window.app_titlebar();
        crate::local_runtime_resource::<Cell<AppTitleBar>>().set(app_titlebar);
        crate::window_insets::platform::mark_dirty();
        #[cfg(feature = "profiling")]
        submit_runtime_meta(RuntimeMeta {
            kind: RuntimeEventKind::Resumed,
        });
        #[cfg(target_family = "wasm")]
        self.finish_web_initialization(event_loop, self.web_init_epoch);
        #[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
        if self.system_theme_observer.is_none()
            && let Some(proxy) = self.event_loop_proxy.clone()
        {
            self.system_theme_observer =
                crate::window_theme::install_system_display_preferences_observer(move || {
                    let _ = proxy.send_event(RendererUserEvent::SystemDisplayPreferencesChanged);
                });
        }
        // Just return if the app is already created
        if self.app.is_some() {
            #[cfg(target_os = "ios")]
            {
                self.ios_suspended = false;
                self.ensure_ios_display_link();
                TesseraRuntime::with_mut(|runtime| {
                    runtime
                        .component_tree
                        .focus_owner_mut()
                        .set_owner_focused(true);
                });
                flush_pending_focus_callbacks();
                if let Some(context) = self.plugin_context(event_loop) {
                    let _session = self.session.enter();
                    crate::plugin::plugins_resumed(context);
                }
                crate::system_bars::reapply_current();
            }
            #[cfg(target_os = "android")]
            {
                self.android_suspended = false;
                self.ensure_android_choreographer();
            }
            if let Some(app) = self.app.as_ref() {
                sync_system_theme(app.window());
            }
            self.install_runtime_redraw_waker();
            #[cfg(feature = "profiling")]
            self.request_redraw_with_reasons(WakeSource::Lifecycle, vec![RedrawReason::Startup]);
            #[cfg(not(feature = "profiling"))]
            self.request_redraw_now();
            return;
        }
        #[cfg(target_family = "wasm")]
        if self.web_init_in_progress {
            return;
        }

        // Create a new window (initially hidden for AccessKit initialization)
        let window_attributes = Window::default_attributes()
            .with_title(&self.config.window_title)
            .with_window_icon(self.config.window.icon.clone())
            .with_decorations(self.config.window.decorations)
            .with_resizable(self.config.window.resizable)
            .with_transparent(self.config.window.transparent)
            .with_visible(false); // Hide initially for AccessKit
        #[cfg(target_os = "windows")]
        let window_attributes = {
            use winit::platform::windows::WindowAttributesExtWindows;
            if let Some(identifier) = &self.config.window.application_id {
                let identifier = windows::core::HSTRING::from(identifier);
                if let Err(error) = unsafe {
                    windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(&identifier)
                } {
                    tracing::warn!(%error, "Failed to set application identity");
                }
            }
            window_attributes
                .with_class_name(windows_icon::WINDOW_CLASS)
                .with_taskbar_icon(self.config.window.icon.clone())
        };
        #[cfg(any(
            target_os = "linux",
            target_os = "freebsd",
            target_os = "dragonfly",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        let window_attributes = if let Some(identifier) = &self.config.window.application_id {
            let attributes = winit::platform::wayland::WindowAttributesExtWayland::with_name(
                window_attributes,
                identifier,
                identifier,
            );
            winit::platform::x11::WindowAttributesExtX11::with_name(
                attributes, identifier, identifier,
            )
        } else {
            window_attributes
        };
        #[cfg(target_os = "macos")]
        let window_attributes = {
            use winit::platform::macos::WindowAttributesExtMacOS;

            if app_titlebar == AppTitleBar::Native {
                window_attributes
                    .with_titlebar_transparent(true)
                    .with_title_hidden(true)
                    .with_fullsize_content_view(true)
            } else {
                window_attributes
            }
        };
        #[cfg(target_family = "wasm")]
        let window_attributes = {
            use winit::platform::web::WindowAttributesExtWebSys;

            if let Some(canvas) = Self::resolve_web_canvas(&self.config) {
                window_attributes
                    .with_canvas(Some(canvas))
                    .with_append(false)
            } else {
                window_attributes.with_append(true)
            }
        };
        let window = match event_loop.create_window(window_attributes) {
            Ok(window) => Arc::new(window),
            Err(err) => {
                error!("Failed to create window: {err}");
                return;
            }
        };

        #[cfg(target_os = "windows")]
        if let Some(icon) = &self.config.window.icon {
            windows_icon::install_class_icon(&window, icon);
        }

        sync_system_theme(&window);

        // Initialize AccessKit adapter BEFORE showing the window
        if let Some(proxy) = self.event_loop_proxy.clone() {
            self.accessibility_active = false;
            self.accessibility_adapter = Some(AccessKitAdapter::with_event_loop_proxy(
                event_loop, &window, proxy,
            ));
        }

        #[cfg(target_family = "wasm")]
        {
            window.set_visible(true);
            self.update_native_window_shape(&window);
            self.begin_web_initialization(window);
            return;
        }

        #[cfg(not(target_family = "wasm"))]
        {
            #[cfg(target_os = "windows")]
            {
                self.windows_platform_views =
                    match crate::windows_platform_views::WindowsPlatformViews::new(&window) {
                        Ok(host) => Some(Rc::new(RefCell::new(host))),
                        Err(error) => {
                            warn!(%error, "Failed to initialize DirectComposition platform views");
                            None
                        }
                    };
            }
            #[cfg(target_os = "linux")]
            {
                self.linux_platform_views =
                    match crate::linux_platform_views::LinuxPlatformViews::new(&window) {
                        Ok(host) => Some(Rc::new(RefCell::new(host))),
                        Err(error) => {
                            warn!(%error, "Failed to initialize X11 platform views");
                            None
                        }
                    };
            }
            let mut render_core = pollster::block_on(RenderCore::new(
                window.clone(),
                self.config.sample_count,
                self.config.window.transparent,
                self.config.max_non_sampler_bindings,
                #[cfg(target_os = "windows")]
                self.windows_platform_views.clone(),
            ));
            #[cfg(target_os = "android")]
            render_core.set_android_platform_view_host(self.android_platform_view_host.clone());
            #[cfg(target_os = "ios")]
            render_core.set_ios_platform_views(self.ios_platform_views.clone());
            #[cfg(target_os = "macos")]
            render_core.set_macos_platform_views(self.macos_platform_views.clone());
            #[cfg(target_os = "windows")]
            render_core.set_windows_platform_views(self.windows_platform_views.clone());
            #[cfg(target_os = "linux")]
            render_core.set_linux_platform_views(self.linux_platform_views.clone());

            // Register pipelines
            let mut context = PipelineContext::new(&mut render_core);
            for module in &self.modules {
                module.register_pipelines(&mut context);
            }

            self.app = Some(render_core);
            #[cfg(target_os = "ios")]
            self.ensure_ios_display_link();
            #[cfg(target_os = "android")]
            {
                self.android_suspended = false;
                self.ensure_android_choreographer();
                TesseraRuntime::with_mut(|runtime| {
                    runtime
                        .component_tree
                        .focus_owner_mut()
                        .set_owner_focused(window.has_focus());
                });
            }
            self.install_runtime_redraw_waker();

            if let Some(context) = self.plugin_context(event_loop) {
                let _session = self.session.enter();
                crate::plugin::plugins_resumed(context);
            }
            crate::system_bars::reapply_current();

            self.apply_pending_window_size();
            self.update_native_window_shape(&window);

            // Defer revealing the window until the first frame is actually
            // presented so platforms like Windows, macOS, and X11 do not flash
            // an unrendered or unresized surface on startup, and keep it hidden
            // while retrying transient surface acquisition failures or waiting
            // for a non-zero initial window size.
            self.pending_initial_reveal = true;
            let initial_size = window_drawable_size(&window);
            if initial_size.width > 0 && initial_size.height > 0 {
                #[cfg(feature = "profiling")]
                {
                    self.pending_redraw_reasons.insert(RedrawReason::Startup);
                    submit_wake_meta(WakeMeta {
                        frame_idx: self.frame_index,
                        source: WakeSource::Lifecycle,
                        reasons: vec![RedrawReason::Startup],
                    });
                }
                self.handle_redraw_requested(event_loop);
            }
        }
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        let _session = self.session.enter();
        debug!("Suspending renderer; tearing down WGPU resources.");
        #[cfg(target_os = "android")]
        {
            self.android_suspended = true;
            self.android_choreographer = None;
            if let Some(back) = self.android_back.as_mut() {
                back.set_enabled(false);
                crate::system_back::dispatch(crate::system_back::SystemBackEvent::Cancelled);
            }
        }
        #[cfg(feature = "profiling")]
        submit_runtime_meta(RuntimeMeta {
            kind: RuntimeEventKind::Suspended,
        });

        if let Some(context) = self.plugin_context(event_loop) {
            crate::plugin::plugins_suspended(&context);
        }

        #[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
        {
            self.system_theme_observer = None;
        }
        #[cfg(target_os = "ios")]
        {
            // iOS maps `applicationWillResignActive:` to `Suspended` without
            // tearing down the UIWindow or CAMetalLayer. Keep composition,
            // navigation, remembered state, and GPU resources alive while
            // pausing redraws until `applicationDidBecomeActive:`.
            self.ios_suspended = true;
            self.ios_display_link = None;
            self.cursor_state = CursorState::default();
            self.keyboard_state = KeyboardState::default();
            self.ime_state = ImeState::default();
            self.ime_bridge_state.reset();
            self.resize_in_progress = false;
            self.redraw_request_pending.store(false, Ordering::Release);
            suspend_ui(true, false);
            #[cfg(feature = "profiling")]
            self.pending_redraw_reasons.clear();
            return;
        }

        #[cfg(not(target_os = "ios"))]
        {
            self.app = None;

            // Clean up AccessKit adapter
            self.accessibility_adapter = None;
            self.accessibility_active = false;

            self.cursor_state = CursorState::default();
            self.keyboard_state = KeyboardState::default();
            self.ime_state = ImeState::default();
            self.ime_bridge_state.reset();
            self.last_cursor_icon = None;
            self.resize_in_progress = false;
            #[cfg(not(target_family = "wasm"))]
            {
                self.pending_initial_reveal = false;
            }
            self.redraw_request_pending.store(false, Ordering::Release);
            #[cfg(target_family = "wasm")]
            {
                self._web_touch_history = None;
                self.web_init_epoch = self.web_init_epoch.wrapping_add(1);
                self.web_init_in_progress = false;
                self.pending_web_inits.borrow_mut().clear();
            }

            // Android can replace its native window surface without ending the UI
            // session. The next RenderCore starts with no previous render graph.
            suspend_ui(cfg!(target_os = "android"), true);
            #[cfg(feature = "profiling")]
            self.pending_redraw_reasons.clear();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let _session = self.session.enter();
        #[cfg(target_os = "ios")]
        if self.ios_suspended {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        #[cfg(target_os = "linux")]
        if self
            .linux_platform_views
            .as_ref()
            .is_some_and(|platform_views| platform_views.borrow_mut().sync_parent_visibility())
        {
            self.request_redraw_now();
        }
        #[cfg(target_os = "ios")]
        {
            let pending = self.redraw_request_pending.load(Ordering::Acquire);
            if let Some(link) = self.ios_display_link.as_mut() {
                link.set_active(pending);
                if !pending && let Some(app) = self.app.as_ref() {
                    crate::window_insets::platform::refresh(app.window(), event_loop);
                }
                event_loop.set_control_flow(ControlFlow::Wait);
            } else {
                if pending {
                    // UIKit can coalesce view redraws while the Metal sublayer presents.
                    self.handle_redraw_requested(event_loop);
                } else if let Some(app) = self.app.as_ref() {
                    crate::window_insets::platform::refresh(app.window(), event_loop);
                }
                let flow = if self.redraw_request_pending.load(Ordering::Acquire) {
                    ControlFlow::Poll
                } else {
                    ControlFlow::Wait
                };
                event_loop.set_control_flow(flow);
            }
        }
        #[cfg(not(target_os = "ios"))]
        {
            #[cfg(target_os = "android")]
            if !self.android_suspended
                && self.redraw_request_pending.load(Ordering::Acquire)
                && let Some(choreographer) = self.android_choreographer.as_ref()
            {
                choreographer.schedule();
            }
            if let Some(app) = self.app.as_ref() {
                crate::window_insets::platform::refresh(app.window(), event_loop);
            }
        }
    }

    #[tracing::instrument(level = "debug", skip(self, event_loop))]
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let _session = self.session.enter();
        if self.pending_close_requested {
            self.pending_close_requested = false;
            self.handle_close_requested(event_loop);
            return;
        }

        // Forward event to AccessKit adapter
        if let (Some(adapter), Some(app)) = (&mut self.accessibility_adapter, &self.app) {
            adapter.process_event(app.window(), &event);
        }

        // Handle window events
        let mut request_redraw = false;
        #[cfg(feature = "profiling")]
        let mut redraw_reasons = Vec::new();
        match event {
            WindowEvent::CloseRequested => {
                self.handle_close_requested(event_loop);
            }
            WindowEvent::Resized(size) => {
                crate::window_insets::platform::mark_dirty();
                self.handle_resized(size);
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::WindowResized);
            }
            WindowEvent::Moved(_) => {
                #[cfg(target_os = "linux")]
                {
                    request_redraw = true;
                }
            }
            WindowEvent::Occluded(occluded) => {
                #[cfg(target_os = "linux")]
                {
                    request_redraw = !occluded;
                }
                #[cfg(not(target_os = "linux"))]
                let _ = occluded;
            }
            WindowEvent::CursorMoved {
                device_id: _,
                position,
            } => {
                #[cfg(target_os = "linux")]
                if self.route_linux_pointer(|host| {
                    (
                        host.route_pointer_move(PxPosition::from_f64_arr2([
                            position.x, position.y,
                        ])),
                        false,
                    )
                }) {
                    self.cursor_state.update_position(None);
                    self.request_redraw_now();
                    return;
                }
                #[cfg(target_os = "windows")]
                if self.route_windows_pointer(|host| {
                    host.route_cursor_moved(PxPosition::from_f64_arr2([position.x, position.y]))
                }) {
                    self.cursor_state.update_position(None);
                    self.request_redraw_now();
                    return;
                }
                self.handle_cursor_moved(position);
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::CursorMoved);
            }
            WindowEvent::CursorLeft { device_id: _ } => {
                #[cfg(target_os = "linux")]
                self.route_linux_pointer(|host| {
                    host.route_pointer_leave();
                    (false, false)
                });
                #[cfg(target_os = "windows")]
                self.route_windows_pointer(|host| host.route_cursor_left());
                self.handle_cursor_left();
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::CursorLeft);
            }
            WindowEvent::MouseInput {
                device_id: _,
                state,
                button,
            } => {
                #[cfg(target_os = "linux")]
                if self.route_linux_pointer(|host| host.route_button(button, state)) {
                    self.request_redraw_now();
                    return;
                }
                #[cfg(target_os = "linux")]
                if state == winit::event::ElementState::Pressed
                    && button == winit::event::MouseButton::Left
                    && self.ime_bridge_state.wayland_client.is_some()
                {
                    self.sync_wayland_ime();
                }
                #[cfg(target_os = "windows")]
                if self.route_windows_pointer(|host| host.route_mouse_button(button, state)) {
                    self.request_redraw_now();
                    return;
                }
                self.handle_mouse_input(state, button);
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::MouseInput);
            }
            WindowEvent::MouseWheel {
                device_id: _,
                delta,
                phase: _,
            } => {
                #[cfg(target_os = "linux")]
                if self.route_linux_pointer(|host| (host.route_wheel(delta), false)) {
                    self.request_redraw_now();
                    return;
                }
                #[cfg(target_os = "windows")]
                if self.route_windows_pointer(|host| host.route_mouse_wheel(delta)) {
                    self.request_redraw_now();
                    return;
                }
                self.handle_mouse_wheel(delta);
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::MouseWheel);
            }
            WindowEvent::Touch(touch_event) => {
                #[cfg(target_os = "linux")]
                if self.route_linux_pointer(|host| host.route_touch(touch_event)) {
                    self.request_redraw_now();
                    return;
                }
                #[cfg(target_os = "linux")]
                if touch_event.phase == winit::event::TouchPhase::Started
                    && self.ime_bridge_state.wayland_client.is_some()
                {
                    self.sync_wayland_ime();
                }
                #[cfg(target_os = "windows")]
                if self.route_windows_pointer(|host| host.route_touch(touch_event)) {
                    self.request_redraw_now();
                    return;
                }
                self.handle_touch(touch_event);
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::TouchInput);
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                crate::window_insets::platform::mark_dirty();
                set_scale_factor(scale_factor);
                #[cfg(target_family = "wasm")]
                if let Some(size) = self
                    .app
                    .as_ref()
                    .map(|app| window_drawable_size(app.window()))
                {
                    self.handle_resized(size);
                }
                if let Some(app) = self.app.as_ref() {
                    self.update_native_window_shape(app.window());
                }
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::ScaleFactorChanged);
            }
            WindowEvent::KeyboardInput { event, .. } => {
                #[cfg(target_os = "linux")]
                if self
                    .linux_platform_views
                    .as_ref()
                    .is_some_and(|host| host.borrow().route_key(event.clone()))
                {
                    self.sync_wayland_ime();
                    self.request_redraw_now();
                    return;
                }
                #[cfg(target_os = "ios")]
                {
                    self.receive_platform_view_focus();
                    if self.try_native_tab(&event) {
                        return;
                    }
                }
                self.handle_keyboard_input(event);
                self.flush_focused_input();
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::KeyboardInput);
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                debug!("Modifiers changed: {modifiers:?}");
                self.keyboard_state.update_modifiers(modifiers.state());
                #[cfg(target_os = "windows")]
                if let Some(host) = &self.windows_platform_views {
                    host.borrow_mut().set_modifiers(modifiers.state());
                }
                #[cfg(target_os = "linux")]
                if let Some(host) = &self.linux_platform_views {
                    host.borrow_mut().set_modifiers(modifiers.state());
                }
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::ModifiersChanged);
            }
            WindowEvent::Ime(ime_event) => {
                debug!("IME event: {ime_event:?}");
                #[cfg(target_os = "linux")]
                if let Some(client) = self.ime_bridge_state.wayland_client {
                    if self.ime_bridge_state.current_request.is_some()
                        && let Some(host) = &self.linux_platform_views
                    {
                        host.borrow().route_ime(client, ime_event);
                    }
                    self.sync_wayland_ime();
                    self.request_redraw_now();
                    return;
                }
                if let Some(client) = self.ime_bridge_state.receive_event(&ime_event) {
                    self.ime_state.push_event_for(Some(client), ime_event);
                    self.flush_focused_input();
                }
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::ImeEvent);
            }
            WindowEvent::Focused(focused) => {
                #[cfg(target_os = "linux")]
                if !focused && let Some(host) = &self.linux_platform_views {
                    host.borrow_mut().clear_input();
                    if self.ime_bridge_state.wayland_client.is_some() {
                        self.sync_wayland_ime();
                    }
                }
                #[cfg(target_os = "windows")]
                if !focused
                    && self
                        .windows_platform_views
                        .as_ref()
                        .is_some_and(|host| !host.borrow().is_foreground())
                {
                    self.route_windows_pointer(|host| host.clear_input());
                }
                // Android reports the Activity window losing focus even when input
                // moves to one of this renderer's own windowless view roots.
                #[cfg(target_os = "android")]
                if !focused
                    && self
                        .android_platform_view_host
                        .as_ref()
                        .is_some_and(|host| host.routes_focus_to_embedded_window())
                {
                    return;
                }
                TesseraRuntime::with_mut(|runtime| {
                    runtime
                        .component_tree
                        .focus_owner_mut()
                        .set_owner_focused(focused);
                });
                if focused {
                    crate::window_insets::platform::mark_dirty();
                    let controller = crate::SystemThemeController::current();
                    controller
                        .set_reduce_transparency(crate::window_theme::read_reduce_transparency());
                    controller.set_liquid_glass_tint(crate::window_theme::read_liquid_glass_tint());
                }
                flush_pending_focus_callbacks();
                if self.resize_in_progress {
                    self.resize_in_progress = false;
                    self.cursor_state.clear();
                }
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::FocusChanged);
            }
            WindowEvent::ThemeChanged(theme) => {
                let controller = crate::SystemThemeController::current();
                controller.set(Some(crate::SystemTheme::from(theme)));
                controller.set_reduce_transparency(crate::window_theme::read_reduce_transparency());
                controller.set_liquid_glass_tint(crate::window_theme::read_liquid_glass_tint());
                request_redraw = true;
                #[cfg(feature = "profiling")]
                redraw_reasons.push(RedrawReason::ThemeChanged);
            }
            WindowEvent::RedrawRequested => {
                #[cfg(target_os = "ios")]
                if self.ios_display_link.is_some() {
                    if !self.ios_suspended {
                        // Pace redraws exclusively through `CADisplayLink` so touch
                        // wakeups do not submit back-to-back frames within one VSync.
                        self.redraw_request_pending.store(true, Ordering::Release);
                    }
                    return;
                }
                #[cfg(target_os = "android")]
                if let Some(choreographer) = self.android_choreographer.as_ref() {
                    if !self.android_suspended {
                        // Pace redraws through `AChoreographer` so touch wakeups align to VSync.
                        self.redraw_request_pending.store(true, Ordering::Release);
                        choreographer.schedule();
                    }
                    return;
                }
                self.handle_redraw_requested(event_loop);
            }
            _ => (),
        }

        if request_redraw {
            #[cfg(feature = "profiling")]
            self.request_redraw_with_reasons(WakeSource::WindowEvent, redraw_reasons);
            #[cfg(not(feature = "profiling"))]
            self.request_redraw_now();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: RendererUserEvent) {
        let _session = self.session.enter();
        use accesskit_winit::WindowEvent as AccessKitWindowEvent;
        match event {
            #[cfg(not(target_family = "wasm"))]
            RendererUserEvent::RetryInitialReveal => {
                if !self.pending_initial_reveal {
                    return;
                }
                let can_render = self.app.as_ref().is_some_and(|app| {
                    let size = window_drawable_size(app.window());
                    size.width > 0 && size.height > 0
                });
                if can_render {
                    self.handle_redraw_requested(event_loop);
                }
            }
            RendererUserEvent::RuntimeRedrawWake => {
                // A frame can consume invalidations before their queued wake arrives.
                let pending = RuntimePendingWork::capture(false);
                if !pending.requires_redraw() {
                    return;
                }
                #[cfg(feature = "profiling")]
                self.request_redraw_with_reasons(WakeSource::Runtime, pending.redraw_reasons());
                #[cfg(not(feature = "profiling"))]
                self.request_redraw_now();
            }
            #[cfg(target_os = "ios")]
            RendererUserEvent::DisplayLinkTick => {
                if let Some(link) = self.ios_display_link.as_ref() {
                    link.acknowledge_tick();
                }
                if self.ios_suspended {
                    return;
                }
                if self.redraw_request_pending.load(Ordering::Acquire) {
                    self.handle_redraw_requested(event_loop);
                }
                let still_pending = self.redraw_request_pending.load(Ordering::Acquire);
                if let Some(link) = self.ios_display_link.as_mut() {
                    link.set_active(still_pending);
                }
            }
            #[cfg(target_os = "android")]
            RendererUserEvent::ChoreographerTick => {
                if self.android_suspended {
                    return;
                }
                if self.redraw_request_pending.load(Ordering::Acquire) {
                    self.handle_redraw_requested(event_loop);
                }
                if self.redraw_request_pending.load(Ordering::Acquire)
                    && let Some(choreographer) = self.android_choreographer.as_ref()
                {
                    choreographer.schedule();
                }
            }
            #[cfg(target_os = "android")]
            RendererUserEvent::AndroidInsetsChanged => {
                crate::window_insets::platform::mark_dirty();
                self.request_redraw_now();
            }
            #[cfg(any(target_os = "macos", target_os = "ios", target_family = "wasm"))]
            RendererUserEvent::SystemDisplayPreferencesChanged => {
                let controller = crate::SystemThemeController::current();
                controller.set_reduce_transparency(crate::window_theme::read_reduce_transparency());
                controller.set_liquid_glass_tint(crate::window_theme::read_liquid_glass_tint());
                self.request_redraw_now();
            }
            #[cfg(target_family = "wasm")]
            RendererUserEvent::WebInitReady(epoch) => {
                self.finish_web_initialization(event_loop, epoch);
            }
            RendererUserEvent::AccessKit(event) => {
                if self.accessibility_adapter.is_none() {
                    return;
                }
                match event.window_event {
                    AccessKitWindowEvent::InitialTreeRequested => {
                        self.accessibility_active = true;
                        self.send_accessibility_update();
                    }
                    AccessKitWindowEvent::ActionRequested(action_request) => {
                        // Dispatch action to the appropriate component handler
                        let handled = TesseraRuntime::with_mut(|runtime| {
                            let (tree, metadatas, focus_owner) =
                                runtime.component_tree.accessibility_dispatch_context();
                            crate::accessibility::dispatch_action(
                                tree,
                                metadatas,
                                focus_owner,
                                action_request,
                                Instant::now(),
                            )
                        });
                        flush_pending_focus_callbacks();

                        if !handled {
                            debug!("Action was not handled by any component");
                        }
                    }
                    AccessKitWindowEvent::AccessibilityDeactivated => {
                        self.accessibility_active = false;
                        TesseraRuntime::with_mut(|runtime| {
                            runtime.component_tree.stop_accessibility_updates();
                        });
                        debug!("AccessKit deactivated");
                    }
                }
            }
        }
    }
}

fn suspend_ui(retain_composition: bool, reset_window_size: bool) {
    TesseraRuntime::with_mut(|runtime| {
        if retain_composition {
            runtime.component_tree.suspend_window_input();
        } else {
            runtime.component_tree.reset();
        }
        runtime.cursor_icon_request = None;
        runtime.window_minimized = false;
        if reset_window_size {
            runtime.window_size = [0, 0];
        }
    });
    clear_redraw_waker();
    if retain_composition {
        flush_pending_focus_callbacks();
        return;
    }
    clear_layout_snapshots();
    reset_layout_dirty_tracking();
    release_retired_replay_snapshots();
    reset_focus_read_dependencies();
    reset_render_slot_read_dependencies();
    reset_state_read_dependencies();
    reset_context_read_dependencies();
    reset_build_invalidations();
    reset_frame_clock();
    clear_persistent_focus_handles();
    crate::runtime::reset_component_slots();
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use winit::dpi::PhysicalSize;

    use crate::{
        FocusRequester, Modifier, PxRect, State,
        build_tree::build_component_tree,
        component_tree::dispatch_pending_focus_reveal_request,
        focus::flush_pending_focus_callbacks,
        layout::{LayoutResult, MeasureScope, Stack, layout},
        modifier::{FocusModifierExt as _, LayoutPolicy},
        remember,
        runtime::{TesseraRuntime, prune_persistent_focus_handles},
        testing::{TestProbe, UiTest},
    };

    use super::{
        RendererImeBridgeState, RendererImeBridgeUpdate, RuntimePendingWork, canvas_physical_size,
        resolve_startup_window_size, suspend_ui,
    };

    #[crate::tessera]
    fn surface_suspend_fixture(probe: TestProbe<Option<(State<i32>, i32)>>) {
        let state = remember(|| 1);
        probe.set(Some((state, state.get())));
        layout(Stack);
    }

    #[test]
    fn surface_suspend_preserves_remembered_state_and_pending_recomposition() {
        let session = crate::RuntimeSession::new();
        let _scope = session.enter();
        let probe = TestProbe::default();
        let entry = || surface_suspend_fixture(probe.clone());

        build_component_tree(&entry);
        let (state, rendered) = probe.get().unwrap();
        assert_eq!(rendered, 1);
        state.set(2);

        suspend_ui(true, true);
        assert!(state.is_alive());
        crate::runtime::begin_frame_build_invalidations();
        build_component_tree(&entry);
        let (resumed_state, rendered) = probe.get().unwrap();
        assert!(resumed_state == state);
        assert_eq!(rendered, 2);
    }

    #[test]
    fn surface_suspend_without_window_reset_preserves_state_and_window_size() {
        let session = crate::RuntimeSession::new();
        let _scope = session.enter();
        let probe = TestProbe::default();
        let entry = || surface_suspend_fixture(probe.clone());

        build_component_tree(&entry);
        let (state, rendered) = probe.get().unwrap();
        assert_eq!(rendered, 1);
        state.set(42);
        TesseraRuntime::with_mut(|runtime| {
            runtime.window_size = [1284, 2778];
        });

        suspend_ui(true, false);
        assert!(state.is_alive());
        assert_eq!(
            TesseraRuntime::with(|runtime| runtime.window_size),
            [1284, 2778]
        );
        crate::runtime::begin_frame_build_invalidations();
        build_component_tree(&entry);
        let (resumed_state, rendered) = probe.get().unwrap();
        assert!(resumed_state == state);
        assert_eq!(rendered, 42);
    }

    #[derive(Clone, Default, PartialEq)]
    struct FrameEndProbe {
        focus: crate::testing::TestProbe<Option<(State<bool>, FocusRequester, FocusRequester)>>,
        events: crate::testing::TestProbe<usize>,
        reveals: crate::testing::TestProbe<Vec<PxRect>>,
    }

    #[derive(Clone, PartialEq)]
    struct FocusLeafLayout;

    impl LayoutPolicy for FocusLeafLayout {
        fn measure(
            &self,
            _scope: &mut MeasureScope<'_>,
        ) -> Result<LayoutResult, crate::MeasurementError> {
            Ok(LayoutResult::new(crate::ComputedData {
                width: crate::Px(64),
                height: crate::Px(24),
            }))
        }
    }

    #[crate::tessera]
    fn frame_end_removable_target(requester: FocusRequester) {
        crate::layout::layout(FocusLeafLayout)
            .modifier(Modifier::new().focusable().focus_requester(requester));
    }

    #[crate::tessera]
    fn frame_end_focus_fixture(probe: FrameEndProbe) {
        let visible = remember(|| true);
        let removed = remember(FocusRequester::new).get();
        let fallback = remember(FocusRequester::new).get();
        probe.focus.set(Some((visible, removed, fallback)));
        let reveals = probe.reveals.clone();
        let events = probe.events.clone();
        layout(Stack)
            .modifier(
                Modifier::new()
                    .focus_restorer(None, Some(fallback))
                    .focus_reveal_handler(move |request: crate::focus::FocusRevealRequest| {
                        reveals.with_mut(|rects| rects.push(request.target_rect));
                        false
                    }),
            )
            .child(move || {
                let events = events.clone();
                if visible.get() {
                    frame_end_removable_target(removed);
                }
                crate::layout::layout(FocusLeafLayout).modifier(
                    Modifier::new()
                        .focusable()
                        .focus_requester(fallback)
                        .on_focus_changed(move |state: crate::focus::FocusState| {
                            if state.is_focused() {
                                events.with_mut(|events| *events += 1);
                            }
                        }),
                );
            });
    }

    #[derive(Clone, Default, PartialEq)]
    struct VisibilityProbe {
        focus: crate::testing::TestProbe<Option<(FocusRequester, FocusRequester)>>,
        reads: crate::testing::TestProbe<Vec<bool>>,
    }

    #[crate::tessera]
    fn focus_visibility_observer(
        requester: FocusRequester,
        reads: crate::testing::TestProbe<Vec<bool>>,
    ) {
        reads.with_mut(|reads| reads.push(requester.is_focus_visible()));
        crate::layout::layout(FocusLeafLayout);
    }

    #[crate::tessera]
    fn focus_visibility_fixture(probe: VisibilityProbe) {
        let first = remember(FocusRequester::new).get();
        let second = remember(FocusRequester::new).get();
        probe.focus.set(Some((first, second)));
        layout(Stack).child(move || {
            frame_end_removable_target(first);
            frame_end_removable_target(second);
            focus_visibility_observer(first, probe.reads.clone());
        });
    }

    #[test]
    fn focus_visibility_replays_subscribers_without_changing_same_target_ownership() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        use std::time::Duration;

        use winit::event::ElementState;

        use crate::{
            CursorEventContent, GestureState, MOUSE_POINTER_ID, PointerChange, PxPosition,
            cursor::PressKeyEventType, time::Instant,
        };

        let probe = VisibilityProbe::default();
        let mut session = UiTest::new().content(|| focus_visibility_fixture(probe.clone()));
        session.frame();
        let (first, second) = probe.focus.get().expect("test fixture entry exists");
        first.request_focus();
        first.capture_focus();
        session.advance(Duration::from_nanos(1));
        assert!(!first.is_focus_visible());
        let origin = Instant::now();
        let keyboard = origin + Duration::from_millis(10);
        let press = origin + Duration::from_millis(20);
        let newer_keyboard = origin + Duration::from_millis(30);
        let key = |timestamp| {
            TesseraRuntime::with_mut(|runtime| {
                runtime
                    .component_tree
                    .focus_owner_mut()
                    .record_keyboard_input(ElementState::Pressed, timestamp);
            });
        };
        key(keyboard);
        session.advance(Duration::from_nanos(1));
        assert!(first.is_captured());
        assert_eq!(probe.reads.with(|reads| reads.last().copied()), Some(true));
        let pointer = |timestamp| PointerChange {
            timestamp,
            pointer_id: MOUSE_POINTER_ID,
            content: CursorEventContent::Pressed(PressKeyEventType::Left),
            gesture_state: GestureState::TapCandidate,
            sampled_position: crate::cursor::PointerPosition::At(PxPosition::ZERO),
            consumed: false,
            tap_claimed: false,
            scroll_discrete: None,
            live_consumption: None,
        };
        session.inject_pointer(pointer(press));
        session.frames(1);
        session.advance(Duration::from_nanos(1));
        assert!(first.is_captured());
        assert_eq!(probe.reads.with(|reads| reads.last().copied()), Some(false));
        key(keyboard);
        first.request_focus();
        session.advance(Duration::from_nanos(1));
        assert!(!first.is_focus_visible());
        key(newer_keyboard);
        session.inject_pointer(pointer(press));
        session.frames(1);
        session.advance(Duration::from_nanos(1));
        assert!(first.is_captured());
        assert_eq!(probe.reads.with(|reads| reads.last().copied()), Some(true));
        let mut hover = pointer(origin + Duration::from_millis(40));
        hover.content = CursorEventContent::Moved(PxPosition::ZERO);
        let mut wheel = pointer(origin + Duration::from_millis(50));
        wheel.content = CursorEventContent::Scroll(crate::cursor::ScrollEventContent {
            delta_x: 0.0,
            delta_y: -24.0,
            unit: crate::cursor::ScrollDeltaUnit::Pixel,
            source: crate::cursor::ScrollEventSource::Wheel,
        });
        session.inject_pointer(hover);
        session.inject_pointer(wheel);
        session.frames(1);
        assert!(first.is_captured());
        assert!(first.is_focus_visible());
        first.free_focus();
        second.request_focus();
        assert!(second.is_focus_visible());
        assert!(!first.is_focus_visible());
        session.inject_pointer(pointer(origin + Duration::from_millis(60)));
        session.frames(1);
        first.request_focus();
        assert!(first.is_focused());
        assert!(!first.is_focus_visible());
    }

    fn dispatch_frame_end_reveal() {
        TesseraRuntime::with_mut(|runtime| {
            let (tree, metadatas, focus_owner) =
                runtime.component_tree.accessibility_dispatch_context();
            dispatch_pending_focus_reveal_request(
                tree,
                metadatas,
                focus_owner,
                false,
                PxSize::ZERO,
            );
        });
    }

    #[test]
    fn pruned_focus_restoration_keeps_a_frame_scheduled_until_its_reveal_is_dispatched() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let probe = FrameEndProbe::default();
        let mut session = UiTest::new().content(|| frame_end_focus_fixture(probe.clone()));
        session.frame();
        let (visible, removed, fallback) = probe.focus.get().expect("test fixture entry exists");
        removed.request_focus();
        assert!(removed.is_focused());
        dispatch_frame_end_reveal();
        session.advance(Duration::from_nanos(1));
        assert!(!RuntimePendingWork::capture(false).requires_redraw());

        visible.set(false);
        session.advance(Duration::from_nanos(1));
        assert!(!fallback.is_focused());
        prune_persistent_focus_handles();
        assert!(!fallback.is_focused());
        assert!(RuntimePendingWork::capture(false).requires_redraw());
        session.advance(Duration::from_nanos(1));
        prune_persistent_focus_handles();
        flush_pending_focus_callbacks();
        assert!(fallback.is_focused());
        assert_eq!(probe.events.get(), 1);

        crate::runtime::reset_build_invalidations();
        assert!(!crate::runtime::has_pending_build_invalidations());
        assert!(!crate::runtime::has_pending_layout_invalidations());
        assert!(!crate::runtime::has_pending_frame_waiters());
        assert!(!crate::runtime::has_pending_persistent_focus_prune());
        assert!(!crate::clipboard::has_pending_requests());
        assert!(!TesseraRuntime::with(|runtime| {
            runtime
                .component_tree
                .focus_owner()
                .has_pending_navigation()
        }));
        assert!(RuntimePendingWork::capture(false).requires_redraw());
        assert_eq!(probe.reveals.with(Vec::len), 1);

        session.advance(Duration::from_nanos(1));
        assert_eq!(
            probe.reveals.with(|rects| rects.clone()),
            vec![
                PxRect::new(crate::Px(0), crate::Px(0), crate::Px(64), crate::Px(24)),
                PxRect::new(crate::Px(0), crate::Px(0), crate::Px(64), crate::Px(24)),
            ]
        );
        assert!(fallback.is_focused());
        assert!(!RuntimePendingWork::capture(false).requires_redraw());
    }

    #[derive(Clone, Default, PartialEq)]
    struct ColdProbe {
        child: crate::testing::TestProbe<Option<PxRect>>,
        writes: crate::testing::TestProbe<usize>,
        wakes: crate::testing::TestProbe<usize>,
        counts: crate::testing::TestProbe<(usize, usize)>,
    }

    #[crate::tessera]
    fn cold_geometry_child(probe: crate::testing::TestProbe<Option<PxRect>>) {
        crate::layout::layout(FocusLeafLayout)
            .modifier(Modifier::new().on_globally_positioned(move |rect| probe.set(Some(rect))));
    }

    #[crate::tessera]
    fn focus_leaf_node() {
        crate::layout::layout(FocusLeafLayout);
    }

    #[crate::tessera]
    fn cold_geometry_fixture(probe: ColdProbe) {
        let observed = remember(|| None::<PxRect>);
        let output = probe.clone();
        layout(Stack)
            .modifier(Modifier::new().on_globally_positioned(move |rect| {
                if observed.get() != Some(rect) {
                    let before = output.wakes.get();
                    observed.set(Some(rect));
                    output.counts.set((before, output.wakes.get()));
                    output.writes.set(output.writes.get() + 1);
                }
            }))
            .child(move || {
                focus_leaf_node();
                if observed.get().is_some() {
                    cold_geometry_child(probe.child.clone());
                }
            });
    }

    #[test]
    fn first_geometry_publication_settles_its_conditional_child_before_the_frame_finishes() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        struct WakerGuard;
        impl Drop for WakerGuard {
            fn drop(&mut self) {
                crate::runtime::clear_redraw_waker();
            }
        }

        let probe = ColdProbe::default();
        let mut session = UiTest::new().content(|| cold_geometry_fixture(probe.clone()));
        let _guard = WakerGuard;
        crate::runtime::install_redraw_waker(std::sync::Arc::new({
            let wakes = probe.wakes.clone();
            move || wakes.with_mut(|wakes| *wakes += 1)
        }));
        session.frame();
        assert_eq!(probe.writes.get(), 1);
        let (before, after) = probe.counts.get();
        assert!(
            after > before,
            "the observer's state write must wake the runtime"
        );
        assert_eq!(
            probe.child.get(),
            Some(PxRect::new(
                crate::Px(0),
                crate::Px(0),
                crate::Px(64),
                crate::Px(24)
            )),
            "the geometry update must place the newly inserted child in the same frame"
        );
        assert_eq!(probe.writes.get(), 1);
        assert!(!RuntimePendingWork::capture(false).requires_redraw());
        let wakes = probe.wakes.get();
        session.frames(1);
        assert_eq!(probe.writes.get(), 1);
        assert_eq!(
            probe.wakes.get(),
            wakes,
            "an unchanged idle layout must not wake again"
        );
        assert!(!RuntimePendingWork::capture(false).requires_redraw());
    }

    #[test]
    fn web_canvas_size_tracks_css_density_and_fractional_dimensions() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        assert_eq!(
            canvas_physical_size([390.0, 780.0], 1.0000000298023224),
            Some(PhysicalSize::new(390, 780))
        );
        assert_eq!(
            canvas_physical_size([877.333374, 871.333374], 1.5),
            Some(PhysicalSize::new(1316, 1307))
        );
        assert_eq!(
            canvas_physical_size([390.0, 780.0], 2.0),
            Some(PhysicalSize::new(780, 1560))
        );
        assert_eq!(canvas_physical_size([0.0, 780.0], 1.0), None);
        assert_eq!(canvas_physical_size([390.0, 780.0], f64::NAN), None);
    }

    #[test]
    fn startup_window_size_prefers_recorded_size_over_live_size() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let recorded = PhysicalSize::new(800, 600);
        let live = PhysicalSize::new(1024, 768);
        assert_eq!(
            resolve_startup_window_size(Some(recorded), Some(live)),
            Some(recorded)
        );
    }

    #[test]
    fn startup_window_size_falls_back_to_live_size_for_empty_recordings() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let live = PhysicalSize::new(1024, 768);
        assert_eq!(
            resolve_startup_window_size(Some(PhysicalSize::new(0, 0)), Some(live)),
            Some(live)
        );
        assert_eq!(
            resolve_startup_window_size(Some(PhysicalSize::new(0, 600)), Some(live)),
            Some(live)
        );
    }

    #[test]
    fn startup_window_size_uses_live_size_without_recorded_events() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let live = PhysicalSize::new(1024, 768);
        assert_eq!(resolve_startup_window_size(None, Some(live)), Some(live));
    }

    #[test]
    fn startup_window_size_is_none_when_every_reading_is_empty() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        assert_eq!(
            resolve_startup_window_size(Some(PhysicalSize::new(0, 0)), None),
            None
        );
        assert_eq!(
            resolve_startup_window_size(None, Some(PhysicalSize::new(0, 0))),
            None
        );
    }

    use crate::{ImeRequest, Px, PxPosition, px::PxSize};

    fn positioned_request(
        position: PxPosition,
        size: PxSize,
        selection: std::ops::Range<usize>,
        composition: Option<std::ops::Range<usize>>,
    ) -> ImeRequest {
        let mut request = ImeRequest::new(size)
            .with_local_position(position)
            .with_text_state(winit::event::ImeTextState {
                text: "0123456789".into(),
                selection,
                composition,
            });
        request.position = Some(position);
        request
    }

    #[test]
    fn ime_bridge_enables_and_updates_cursor_area_for_first_request() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let mut bridge = RendererImeBridgeState::default();
        let request = positioned_request(
            PxPosition::new(Px(12), Px(18)),
            PxSize::new(Px(7), Px(13)),
            2..6,
            Some(3..5),
        );

        let update = bridge.update_request(None, Some(request.clone()));

        assert_eq!(
            update,
            RendererImeBridgeUpdate {
                allowed: Some(true),
                cursor_area: Some((PxPosition::new(Px(12), Px(18)), PxSize::new(Px(7), Px(13)))),
                text_state: Some(request.text_state.clone()),
                options: Some(request.options),
                android_editor_info: Some(crate::component_tree::encode_android_ime_editor_info(
                    &request,
                )),
                ios_traits: Some(crate::component_tree::encode_ios_ime_traits(&request)),
                ..Default::default()
            }
        );
        assert_eq!(bridge.request(), Some(&request));
    }

    #[test]
    fn ime_bridge_reuses_identical_request_without_window_updates() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let request = positioned_request(
            PxPosition::new(Px(12), Px(18)),
            PxSize::new(Px(7), Px(13)),
            2..6,
            Some(3..5),
        );
        let mut bridge = RendererImeBridgeState::default();
        bridge.update_request(None, Some(request.clone()));

        let update = bridge.update_request(None, Some(request.clone()));

        assert_eq!(update, RendererImeBridgeUpdate::default());
        assert_eq!(bridge.request(), Some(&request));
        let mut show = request.clone();
        show.show_keyboard = true;
        show.change_cause = winit::event::ImeChangeCause::InputMethod;
        let mut requests = crate::component_tree::WindowRequests {
            ime_request: Some(show),
            ..Default::default()
        };
        requests.settle(crate::component_tree::WindowRequests {
            ime_request: Some(request.clone()),
            ..Default::default()
        });
        let update = bridge.update_request(None, requests.ime_request);
        assert_eq!(
            update,
            RendererImeBridgeUpdate {
                show_keyboard: true,
                change_cause: winit::event::ImeChangeCause::InputMethod,
                ..Default::default()
            }
        );
        assert_eq!(
            bridge.update_request(None, Some(request)),
            RendererImeBridgeUpdate::default()
        );
    }

    #[test]
    fn ime_bridge_preserves_selection_and_composition_changes_without_cursor_reapply() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let size = PxSize::new(Px(7), Px(13));
        let mut bridge = RendererImeBridgeState::default();
        bridge.update_request(
            None,
            Some(positioned_request(
                PxPosition::new(Px(12), Px(18)),
                size,
                2..6,
                Some(3..5),
            )),
        );
        let next_request =
            positioned_request(PxPosition::new(Px(12), Px(18)), size, 4..8, Some(5..7));

        let update = bridge.update_request(None, Some(next_request.clone()));

        assert_eq!(update.allowed, None);
        assert_eq!(update.cursor_area, None);
        assert_eq!(update.text_state, Some(next_request.text_state.clone()));
        assert_eq!(bridge.request(), Some(&next_request));
        let mut moved = next_request.clone();
        moved.position = Some(PxPosition::new(Px(20), Px(30)));
        let update = bridge.update_request(None, Some(moved));
        assert_eq!(update.allowed, None);
        assert_eq!(update.text_state, None);
        assert_eq!(update.options, None);
        assert_eq!(
            update.cursor_area,
            Some((PxPosition::new(Px(20), Px(30)), size))
        );
        let mut another_client = next_request.clone();
        another_client.client_id = Some(42);
        let update = bridge.update_request(None, Some(another_client.clone()));
        assert_eq!(update.allowed, Some(true));
        assert_eq!(
            update.cursor_area,
            Some((PxPosition::new(Px(12), Px(18)), size))
        );
        another_client.text_state.text = "native edit".into();
        another_client.text_state.selection = 11..11;
        another_client.text_state.composition = Some(7..11);
        assert_eq!(
            bridge.receive_event(&winit::event::Ime::TextState(
                another_client.text_state.clone()
            )),
            Some(42)
        );
        assert_eq!(
            bridge.update_request(None, Some(another_client.clone())),
            RendererImeBridgeUpdate::default()
        );
        another_client.text_state.text = "transformed edit".into();
        let update = bridge.update_request(None, Some(another_client.clone()));
        assert_eq!(update.text_state, Some(another_client.text_state));
        assert_eq!(update.allowed, None);
    }

    #[test]
    fn ime_bridge_disables_and_clears_snapshot_when_request_is_removed() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        let request = positioned_request(
            PxPosition::new(Px(12), Px(18)),
            PxSize::new(Px(7), Px(13)),
            2..6,
            Some(3..5),
        );
        let mut bridge = RendererImeBridgeState::default();
        bridge.update_request(None, Some(request));

        let update = bridge.update_request(None, None);

        assert_eq!(
            update,
            RendererImeBridgeUpdate {
                allowed: Some(false),
                cursor_area: None,
                text_state: None,
                options: None,
                ..Default::default()
            }
        );
        assert_eq!(bridge.request(), None);
    }

    #[test]
    fn ime_bridge_reopens_when_wayland_focus_moves_between_identical_editors() {
        let request = positioned_request([12, 18].into(), PxSize::new(Px(7), Px(13)), 2..6, None);
        let mut bridge = RendererImeBridgeState::default();
        bridge.update_request(Some(1), Some(request.clone()));
        assert_eq!(
            bridge.update_request(Some(1), Some(request.clone())),
            RendererImeBridgeUpdate::default()
        );

        let update = bridge.update_request(Some(2), Some(request.clone()));
        assert_eq!(update.allowed, Some(true));
        assert_eq!(update.cursor_area, Some(([12, 18].into(), request.size)));
        assert_eq!(update.text_state, Some(request.text_state));

        assert_eq!(bridge.update_request(Some(2), None).allowed, Some(false));
        assert_eq!(bridge.update_request(None, None).allowed, None);
    }

    #[test]
    fn ime_bridge_flags_restart_input_on_external_or_transformed_text_change() {
        let mut initial = positioned_request(
            PxPosition::new(Px(10), Px(16)),
            PxSize::new(Px(4), Px(20)),
            0..5,
            Some(0..5),
        );
        initial.text_state.text = "hello".into();
        initial.client_id = Some(7);

        let mut bridge = RendererImeBridgeState::default();
        let first = bridge.update_request(None, Some(initial.clone()));
        assert_eq!(first.allowed, Some(true));
        assert!(!first.restart_ime_input);

        // Selection-only move with unchanged text and no composition change does not restart IME.
        let mut selection_only = initial.clone();
        selection_only.text_state.selection = 2..2;
        let sel_update = bridge.update_request(None, Some(selection_only.clone()));
        assert!(!sel_update.restart_ime_input);

        // Programmatic clear (e.g. controller.set_text("") after chat send) requests restart.
        let mut cleared = selection_only.clone();
        cleared.text_state.text.clear();
        cleared.text_state.selection = 0..0;
        cleared.text_state.composition = None;
        cleared.change_cause = winit::event::ImeChangeCause::Other;
        let clear_update = bridge.update_request(None, Some(cleared.clone()));
        assert_eq!(
            clear_update.change_cause,
            winit::event::ImeChangeCause::Other
        );
        assert!(clear_update.restart_ime_input);

        // Native Ime::TextState overridden by an app input_transform promotes cause to Other and restarts.
        let native_incoming = winit::event::ImeTextState {
            text: "abc".into(),
            selection: 3..3,
            composition: Some(0..3),
        };
        assert_eq!(
            bridge.receive_event(&winit::event::Ime::TextState(native_incoming)),
            Some(7)
        );
        let mut transformed = cleared;
        transformed.text_state.text = "ABC".into();
        transformed.text_state.selection = 3..3;
        transformed.text_state.composition = Some(0..3);
        transformed.change_cause = winit::event::ImeChangeCause::InputMethod;
        let transform_update = bridge.update_request(None, Some(transformed));
        assert_eq!(
            transform_update.change_cause,
            winit::event::ImeChangeCause::Other
        );
        assert!(transform_update.restart_ime_input);
    }

    #[test]
    fn ime_bridge_encodes_mobile_keyboard_options_and_restarts_on_option_changes() {
        use crate::{ImeAction, KeyboardCapitalization, KeyboardType};

        let mut email = positioned_request(
            PxPosition::new(Px(8), Px(12)),
            PxSize::new(Px(2), Px(18)),
            0..0,
            None,
        )
        .with_keyboard_type(KeyboardType::Email)
        .with_ime_action(ImeAction::Search)
        .with_auto_correct(false);
        email.client_id = Some(42);

        let mut bridge = RendererImeBridgeState::default();
        let first = bridge.update_request(None, Some(email.clone()));
        assert_eq!(first.allowed, Some(true));
        // TYPE_CLASS_TEXT (0x1) | TYPE_TEXT_VARIATION_EMAIL_ADDRESS (0x20) | TYPE_TEXT_FLAG_NO_SUGGESTIONS (0x80000)
        assert_eq!(
            first.android_editor_info,
            Some((0x0008_0021, 0x0000_0003, 0x0200_0003))
        );
        let ios = first.ios_traits.expect("ios traits populated");
        assert_eq!(ios.keyboard_type, 7);
        assert_eq!(ios.return_key_type, 6);
        assert_eq!(ios.autocapitalization_type, 0);
        assert_eq!(ios.autocorrection_type, 1);
        assert!(!ios.secure_text_entry);

        // Unchanged options do not re-emit context updates.
        let steady = bridge.update_request(None, Some(email.clone()));
        assert_eq!(steady.allowed, None);
        assert_eq!(steady.android_editor_info, None);
        assert_eq!(steady.ios_traits, None);

        // Changing KeyboardType or Capitalization on the same client triggers context refresh.
        let prose = email
            .with_keyboard_type(KeyboardType::Text)
            .with_ime_action(ImeAction::Send)
            .with_capitalization(KeyboardCapitalization::Sentences)
            .with_auto_correct(true)
            .with_multiline(true);
        let updated = bridge.update_request(None, Some(prose));
        assert_eq!(updated.allowed, Some(true));
        // TYPE_CLASS_TEXT (0x1) | CAP_SENTENCES (0x4000) | AUTO_CORRECT (0x8000) | MULTI_LINE (0x20000)
        assert_eq!(
            updated.android_editor_info,
            Some((0x0002_c001, 0x0000_0004, 0x0200_0004))
        );
        let ios_prose = updated.ios_traits.expect("ios traits refreshed");
        assert_eq!(ios_prose.keyboard_type, 0);
        assert_eq!(ios_prose.return_key_type, 7);
        assert_eq!(ios_prose.autocapitalization_type, 2);
        assert_eq!(ios_prose.autocorrection_type, 0);

        // Numeric and Decimal classes never mix TYPE_TEXT_FLAG_* bits into TYPE_CLASS_NUMBER.
        let decimal = ImeRequest::new(PxSize::new(Px(2), Px(18)))
            .with_keyboard_type(KeyboardType::Decimal)
            .with_capitalization(KeyboardCapitalization::Words)
            .with_auto_correct(true)
            .with_multiline(true);
        let (dec_type, _, _) = crate::component_tree::encode_android_ime_editor_info(&decimal);
        // TYPE_CLASS_NUMBER (0x2) | TYPE_NUMBER_FLAG_SIGNED (0x1000) | TYPE_NUMBER_FLAG_DECIMAL (0x2000)
        assert_eq!(dec_type, 0x0000_3002);
    }
}
