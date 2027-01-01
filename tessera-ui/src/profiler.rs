//! Streaming frame profiles.
//!
//! ## Usage
//!
//! Read JSONL [`FrameHeader`] and [`FrameEventRecord`] records with [`ComponentRecord`] measurements.
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    fs::{File, OpenOptions, create_dir_all},
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    rc::Rc,
    sync::mpsc,
    thread,
    time::Duration,
};

use indextree::NodeId;
use serde::Serialize;
use serde_json;
use tracing::error;

use crate::{
    component_tree::LayoutFrameDiagnostics,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

/// Profiling phases that can be emitted.
#[derive(Clone, Copy)]
pub enum Phase {
    /// Component build stage.
    Build,
    /// Layout measurement stage.
    Measure,
    /// Layout record stage (generate draw/compute commands).
    Record,
    /// Input handling stage.
    Input,
    /// GPU render stage (frame-level).
    RenderFrame,
}

/// Component tree build strategy used for a frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildMode {
    /// Recompose from the tree root.
    RootRecompose,
    /// Partial dirty-subtree replay succeeded.
    PartialReplay,
    /// Build stage skipped because there were no invalidations.
    SkipNoInvalidation,
}

/// Reason that caused a redraw request.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RedrawReason {
    /// Initial frame request during startup/resume.
    Startup,
    /// Window resize event.
    WindowResized,
    /// Cursor move event.
    CursorMoved,
    /// Cursor leave event.
    CursorLeft,
    /// Mouse button input event.
    MouseInput,
    /// Mouse wheel event.
    MouseWheel,
    /// Touch event.
    TouchInput,
    /// Scale factor change event.
    ScaleFactorChanged,
    /// Keyboard input event.
    KeyboardInput,
    /// Keyboard modifier state change event.
    ModifiersChanged,
    /// IME event.
    ImeEvent,
    /// Focus change event.
    FocusChanged,
    /// System light/dark theme change event.
    ThemeChanged,
    /// Runtime state invalidation requires next frame.
    RuntimeInvalidation,
    /// Frame awaiter callback requires next frame.
    RuntimeFrameAwaiter,
}

/// Source category for redraw wake events.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WakeSource {
    /// Triggered by the renderer lifecycle.
    Lifecycle,
    /// Triggered by a window/input event.
    WindowEvent,
    /// Triggered by runtime pending work.
    Runtime,
}

/// Runtime lifecycle event kind emitted by profiler.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeEventKind {
    /// Renderer resumed and resources were created.
    Resumed,
    /// Renderer suspended and resources were released.
    Suspended,
}

#[derive(Clone)]
struct Sample {
    phase: Phase,
    frame_idx: u64,
    node_id: Option<NodeId>,
    build_call: Option<BuildCall>,
    parent_node_id: Option<NodeId>,
    fn_name: Option<String>,
    abs_pos: Option<(i32, i32)>,
    start: Instant,
    end: Instant,
    computed_size: Option<(i32, i32)>,
}

#[derive(Clone, Copy)]
struct BuildCall {
    instance_key: u64,
    source: &'static str,
    callsite: Option<(&'static str, u32)>,
}

/// Metadata about a component node collected after a frame is computed.
#[derive(Clone)]
pub struct NodeMeta {
    /// Unique node identifier.
    pub node_id: String,
    /// Component invocation that emitted this node.
    pub instance_key: u64,
    /// Parent node identifier if present.
    pub parent: Option<String>,
    /// Human-readable function name.
    pub fn_name: Option<String>,
    /// Fully qualified component name.
    pub source: Option<&'static str>,
    /// File and line where this component was called.
    pub callsite: Option<(&'static str, u32)>,
    /// Absolute position of the node.
    pub abs_pos: Option<(i32, i32)>,
    /// Computed size of the node.
    pub size: Option<(i32, i32)>,
    /// Whether the layout cache was hit for this node in the frame.
    pub layout_cache_hit: Option<bool>,
}

/// Frame-level metadata dispatched after the component tree has been built and
/// measured.
pub struct FrameMeta {
    /// Frame index.
    pub frame_idx: u64,
    /// Component tree build strategy.
    pub build_mode: BuildMode,
    /// Redraw reasons that woke this frame.
    pub redraw_reasons: Vec<RedrawReason>,
    /// Time spent waiting between this and the previous frame.
    pub inter_frame_wait_ns: Option<u128>,
    /// Number of nodes replayed by partial build in this frame.
    pub partial_replay_nodes: Option<u64>,
    /// Total component nodes before the build pass in this frame.
    pub total_nodes_before_build: Option<u64>,
    /// Render duration for the frame.
    pub render_time_ns: Option<u128>,
    /// Time spent expanding composite commands and ordering the render graph.
    pub render_prepare_ns: Option<u128>,
    /// Time spent acquiring the swapchain surface texture.
    pub render_acquire_ns: Option<u128>,
    /// Time spent building render passes for the frame.
    pub render_build_passes_ns: Option<u128>,
    /// Time spent encoding GPU commands for the frame.
    pub render_encode_ns: Option<u128>,
    /// Time spent submitting commands to the GPU queue.
    pub render_submit_ns: Option<u128>,
    /// Time spent presenting the rendered frame.
    pub render_present_ns: Option<u128>,
    /// GPU execution duration measured with timestamp queries, when available.
    pub render_gpu_ns: Option<u128>,
    /// Number of draw render passes executed in the frame.
    pub render_passes: Option<u32>,
    /// Number of `DrawBlendSpace::Srgb` draw passes executed in the frame.
    pub srgb_passes: Option<u32>,
    /// Number of draw passes that read a scene snapshot.
    pub reads_scene_passes: Option<u32>,
    /// Component tree build duration for the frame (wall time).
    pub build_tree_time_ns: Option<u128>,
    /// Draw/compute duration for the frame (wall time).
    pub draw_time_ns: Option<u128>,
    /// Layout record duration for the frame (wall time).
    pub record_time_ns: Option<u128>,
    /// Total duration for the frame.
    pub frame_total_ns: Option<u128>,
    /// Optional layout diagnostics for the frame.
    pub layout_diagnostics: Option<LayoutFrameDiagnostics>,
    /// All nodes observed in the frame.
    pub nodes: Vec<NodeMeta>,
}

/// Redraw wake metadata emitted when the renderer requests a frame.
pub struct WakeMeta {
    /// Frame index associated with the wake request.
    pub frame_idx: u64,
    /// Source category that requested the redraw.
    pub source: WakeSource,
    /// Reasons associated with this wake request.
    pub reasons: Vec<RedrawReason>,
}

/// Runtime lifecycle metadata emitted by the renderer.
pub struct RuntimeMeta {
    /// Runtime event kind.
    pub kind: RuntimeEventKind,
}

#[expect(
    clippy::large_enum_variant,
    reason = "Profiler messages are forwarded to a worker thread, and keeping payloads inline avoids an extra heap allocation per event."
)]
enum Message {
    Sample(Sample),
    FrameMeta(FrameMeta, Vec<RenderBatchRecord>),
    #[cfg(all(feature = "headless", feature = "profiling"))]
    FrameSummary(FrameMeta),
    #[cfg(all(test, feature = "headless", feature = "profiling"))]
    Flush(mpsc::Sender<()>),
    WakeMeta(WakeMeta),
    RuntimeMeta(RuntimeMeta),
}

struct ProfilerRuntime {
    sender: mpsc::Sender<Message>,
    worker: Option<thread::JoinHandle<()>>,
}

/// Destination for profiler records: a file for offline analysis, or a local
/// IPC stream for the live dev view (no intermediate file, no network).
enum OutputSink {
    File(File),
    #[cfg(feature = "profiling")]
    Ipc(interprocess::local_socket::Stream),
}

impl Write for OutputSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            OutputSink::File(file) => file.write(buf),
            #[cfg(feature = "profiling")]
            OutputSink::Ipc(stream) => stream.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            OutputSink::File(file) => file.flush(),
            #[cfg(feature = "profiling")]
            OutputSink::Ipc(stream) => stream.flush(),
        }
    }
}

struct WorkerState {
    frames: HashMap<u64, Vec<Sample>>,
    writer: BufWriter<OutputSink>,
    header_written: bool,
}

#[derive(Default)]
struct ProfilerSettings {
    path: RefCell<Option<PathBuf>>,
    frame: Cell<u64>,
    component_callsite: Cell<Option<&'static std::panic::Location<'static>>>,
    record_render_batches: Cell<bool>,
    render_batches: RefCell<HashMap<(&'static str, RenderBatchKind), RenderBatchRecord>>,
    #[cfg(all(feature = "headless", feature = "profiling"))]
    summary: Cell<bool>,
}

pub(crate) struct ComponentCallsiteGuard {
    settings: Rc<ProfilerSettings>,
    previous: Option<&'static std::panic::Location<'static>>,
}

impl Drop for ComponentCallsiteGuard {
    fn drop(&mut self) {
        self.settings.component_callsite.set(self.previous);
    }
}

pub(crate) fn enter_component_callsite(
    callsite: &'static std::panic::Location<'static>,
) -> ComponentCallsiteGuard {
    let settings = crate::local_runtime_resource::<ProfilerSettings>();
    let previous = settings.component_callsite.replace(Some(callsite));
    ComponentCallsiteGuard { settings, previous }
}

pub(crate) fn take_component_callsite() -> Option<&'static std::panic::Location<'static>> {
    crate::local_runtime_resource::<ProfilerSettings>()
        .component_callsite
        .take()
}

fn output_path() -> PathBuf {
    crate::local_runtime_resource::<ProfilerSettings>()
        .path
        .borrow()
        .clone()
        .unwrap_or_else(|| PathBuf::from("tessera-profiler.jsonl"))
}

/// Sets the output path for the current session before profiling begins.
pub fn set_output_path(path: impl AsRef<Path>) {
    crate::local_runtime_resource::<ProfilerSettings>()
        .path
        .replace(Some(path.as_ref().to_path_buf()));
}

impl Default for ProfilerRuntime {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel::<Message>();
        let path = output_path();
        let worker = thread::Builder::new()
            .name("tessera-profiler".into())
            .spawn(move || worker_loop(receiver, path))
            .expect("failed to spawn profiler worker");
        Self {
            sender,
            worker: Some(worker),
        }
    }
}

impl Drop for ProfilerRuntime {
    fn drop(&mut self) {
        let (replacement, _) = mpsc::channel();
        drop(std::mem::replace(&mut self.sender, replacement));
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn profiler_runtime() -> Rc<ProfilerRuntime> {
    crate::local_runtime_resource::<ProfilerRuntime>()
}

/// Opens the profiler destination. When `TESSERA_PROFILING_IPC` is set to a
/// local socket name/path the records are streamed over IPC (live, no temp
/// file, no network); otherwise they are written to the configured JSONL file.
fn open_output_sink(path: &Path) -> Option<OutputSink> {
    #[cfg(feature = "profiling")]
    if let Ok(raw) = std::env::var("TESSERA_PROFILING_IPC") {
        let raw = raw.trim();
        if !raw.is_empty() {
            if let Some(sink) = connect_ipc_sink(raw) {
                return Some(sink);
            }
            error!(
                "tessera profiler failed to connect to IPC endpoint {raw}; falling back to file output"
            );
        }
    }
    open_file_sink(path)
}

#[cfg(feature = "profiling")]
fn ipc_name(raw: &str) -> Option<interprocess::local_socket::Name<'_>> {
    use interprocess::local_socket::prelude::*;
    #[cfg(windows)]
    {
        raw.to_ns_name::<interprocess::local_socket::GenericNamespaced>()
            .ok()
    }
    #[cfg(unix)]
    {
        raw.to_fs_name::<interprocess::local_socket::GenericFilePath>()
            .ok()
    }
}

#[cfg(feature = "profiling")]
fn connect_ipc_sink(raw: &str) -> Option<OutputSink> {
    use interprocess::local_socket::{prelude::LocalSocketStream, traits::Stream as _};
    // The dev process may start listening slightly after the app launches.
    let mut last_error = None;
    for _ in 0..40 {
        let Some(name) = ipc_name(raw) else {
            return None;
        };
        match LocalSocketStream::connect(name) {
            Ok(stream) => return Some(OutputSink::Ipc(stream)),
            Err(err) => {
                last_error = Some(err);
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
    error!(
        "tessera profiler could not connect to IPC endpoint: {}",
        last_error
            .map(|err| err.to_string())
            .unwrap_or_else(|| "unknown error".to_string())
    );
    None
}

fn open_file_sink(output_path: &Path) -> Option<OutputSink> {
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(err) = create_dir_all(parent)
    {
        error!(
            "tessera profiler failed to create output directory {}: {err}",
            parent.display()
        );
        return None;
    }
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);
    match options.open(&output_path) {
        Ok(file) => Some(OutputSink::File(file)),
        Err(err) => {
            error!(
                "tessera profiler failed to open output file {}: {err}",
                output_path.display()
            );
            None
        }
    }
}

fn worker_loop(receiver: mpsc::Receiver<Message>, path: PathBuf) {
    let Some(sink) = open_output_sink(&path) else {
        return;
    };
    let mut state = WorkerState {
        frames: HashMap::new(),
        writer: BufWriter::new(sink),
        header_written: false,
    };

    for msg in receiver {
        match msg {
            Message::Sample(sample) => {
                state
                    .frames
                    .entry(sample.frame_idx)
                    .or_default()
                    .push(sample);
            }
            Message::FrameMeta(frame_meta, render_batches) => {
                let samples = state
                    .frames
                    .remove(&frame_meta.frame_idx)
                    .unwrap_or_default();
                flush_frame(&mut state, frame_meta, samples, render_batches);
            }
            #[cfg(all(feature = "headless", feature = "profiling"))]
            Message::FrameSummary(frame_meta) => {
                state.frames.remove(&frame_meta.frame_idx);
                flush_frame(&mut state, frame_meta, Vec::new(), Vec::new());
            }
            #[cfg(all(test, feature = "headless", feature = "profiling"))]
            Message::Flush(done) => {
                let _ = state.writer.flush();
                let _ = done.send(());
            }
            Message::WakeMeta(wake_meta) => {
                let event = TraceEvent::Wake(WakeEventRecord {
                    frame: wake_meta.frame_idx,
                    source: wake_meta.source,
                    reasons: wake_meta.reasons,
                });
                write_event(&mut state, &event);
            }
            Message::RuntimeMeta(runtime_meta) => {
                let event = TraceEvent::Runtime(RuntimeEventRecord {
                    kind: runtime_meta.kind,
                });
                write_event(&mut state, &event);
            }
        };
    }
}

fn flush_frame(
    state: &mut WorkerState,
    frame_meta: FrameMeta,
    samples: Vec<Sample>,
    render_batches: Vec<RenderBatchRecord>,
) {
    if let Some(mut record) = build_frame_record(frame_meta, samples) {
        record.render_batches = render_batches;
        let event = TraceEvent::Frame(record);
        write_event(state, &event);
    }
}

fn write_header_if_needed(state: &mut WorkerState) {
    if state.header_written {
        return;
    }

    let header = FrameHeader::new();
    if serde_json::to_writer(&mut state.writer, &header).is_ok() {
        let _ = state.writer.write_all(b"\n");
        state.header_written = true;
    }
}

fn write_event(state: &mut WorkerState, event: &TraceEvent) {
    write_header_if_needed(state);
    if serde_json::to_writer(&mut state.writer, event).is_ok() {
        let _ = state.writer.write_all(b"\n");
    }
    let _ = state.writer.flush();
}

/// Reset the active frame index.
pub fn begin_frame(frame_idx: u64) {
    let settings = crate::local_runtime_resource::<ProfilerSettings>();
    settings.render_batches.borrow_mut().clear();
    settings.record_render_batches.set(true);
    #[cfg(all(feature = "headless", feature = "profiling"))]
    settings.summary.set(false);
    settings.frame.set(frame_idx);
}

#[cfg(all(feature = "headless", feature = "profiling"))]
pub(crate) fn begin_frame_summary(frame_idx: u64) {
    begin_frame(frame_idx);
    let settings = crate::local_runtime_resource::<ProfilerSettings>();
    settings.summary.set(true);
    settings.record_render_batches.set(false);
}

/// Ends detailed frame sampling.
pub fn end_frame() {
    crate::local_runtime_resource::<ProfilerSettings>()
        .record_render_batches
        .set(false);
}

fn current_frame_idx() -> u64 {
    crate::local_runtime_resource::<ProfilerSettings>()
        .frame
        .get()
}

fn push_sample(sample: Sample) {
    #[cfg(all(feature = "headless", feature = "profiling"))]
    if crate::local_runtime_resource::<ProfilerSettings>()
        .summary
        .get()
    {
        return;
    }
    if let Err(err) = profiler_runtime().sender.send(Message::Sample(sample)) {
        error!("tessera profiler sample send failed: {err}");
    }
}

/// Profiler output frame header.
#[derive(Serialize)]
pub struct FrameHeader {
    /// Profiler output format version.
    version: u32,
    /// File format identifier.
    format: &'static str,
    /// Timestamp when the profiler output was generated.
    generated_at: String,
}

impl FrameHeader {
    fn new() -> Self {
        let generated_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| format!("{}", d.as_secs()))
            .unwrap_or_else(|_| String::from("unknown"));
        Self {
            version: 2,
            format: "tessera-profiler",
            generated_at,
        }
    }
}

/// Profiler output event stream record.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[expect(
    clippy::large_enum_variant,
    reason = "Profiler events are serialized immediately, and boxing the frame variant would only add allocation churn in profiling mode."
)]
enum TraceEvent {
    Frame(FrameEventRecord),
    Wake(WakeEventRecord),
    Runtime(RuntimeEventRecord),
}

/// Profiler output frame event record.
#[derive(Serialize)]
pub struct FrameEventRecord {
    /// Frame index.
    frame: u64,
    /// Build strategy used in this frame.
    build_mode: BuildMode,
    /// Redraw reasons that woke this frame.
    redraw_reasons: Vec<RedrawReason>,
    /// Time spent waiting between this and the previous frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    inter_frame_wait_ns: Option<u128>,
    /// Number of nodes replayed by partial build in this frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    partial_replay_nodes: Option<u64>,
    /// Total component nodes before the build pass in this frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    total_nodes_before_build: Option<u64>,
    /// Render duration for the frame.
    render_time_ns: Option<u128>,
    /// Time spent expanding composite commands and ordering the render graph.
    #[serde(skip_serializing_if = "Option::is_none")]
    render_prepare_ns: Option<u128>,
    /// Time spent acquiring the swapchain surface texture.
    #[serde(skip_serializing_if = "Option::is_none")]
    render_acquire_ns: Option<u128>,
    /// Time spent building render passes for the frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    render_build_passes_ns: Option<u128>,
    /// Time spent encoding GPU commands for the frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    render_encode_ns: Option<u128>,
    /// Time spent submitting commands to the GPU queue.
    #[serde(skip_serializing_if = "Option::is_none")]
    render_submit_ns: Option<u128>,
    /// Time spent presenting the rendered frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    render_present_ns: Option<u128>,
    /// GPU execution duration measured with timestamp queries, when available.
    #[serde(skip_serializing_if = "Option::is_none")]
    render_gpu_ns: Option<u128>,
    /// Number of draw render passes executed in the frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    render_passes: Option<u32>,
    /// Number of `DrawBlendSpace::Srgb` draw passes executed in the frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    srgb_passes: Option<u32>,
    /// Number of draw passes that read a scene snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    reads_scene_passes: Option<u32>,
    /// Component tree build duration for the frame (wall time).
    build_tree_time_ns: Option<u128>,
    /// Draw/compute duration for the frame (wall time).
    draw_time_ns: Option<u128>,
    /// Layout record duration for the frame (wall time).
    record_time_ns: Option<u128>,
    /// Total duration for the frame.
    frame_total_ns: Option<u128>,
    /// Optional per-frame layout diagnostics.
    #[serde(skip_serializing_if = "Option::is_none")]
    layout_diagnostics: Option<LayoutDiagnosticsRecord>,
    /// Component tree records.
    components: Vec<ComponentRecord>,
    /// CPU encoding costs grouped by command type and kind.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    render_batches: Vec<RenderBatchRecord>,
}

#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RenderBatchKind {
    Draw,
    Compute,
}

#[derive(Serialize)]
struct RenderBatchRecord {
    command: &'static str,
    kind: RenderBatchKind,
    cpu_ns: u128,
    batches: u64,
    commands: usize,
}

pub(crate) struct RenderBatchTimer {
    settings: Rc<ProfilerSettings>,
    start: Instant,
}

impl RenderBatchTimer {
    pub(crate) fn start() -> Option<Self> {
        let settings = crate::local_runtime_resource::<ProfilerSettings>();
        settings.record_render_batches.get().then(|| Self {
            settings,
            start: Instant::now(),
        })
    }

    pub(crate) fn finish<T>(self, kind: RenderBatchKind, commands: usize) {
        let cpu_ns = self.start.elapsed().as_nanos();
        let command = std::any::type_name::<T>();
        let mut records = self.settings.render_batches.borrow_mut();
        let record = records.entry((command, kind)).or_insert(RenderBatchRecord {
            command,
            kind,
            cpu_ns: 0,
            batches: 0,
            commands: 0,
        });
        record.cpu_ns += cpu_ns;
        record.batches += 1;
        record.commands += commands;
    }
}

#[derive(Serialize)]
struct WakeEventRecord {
    /// Frame index associated with this wake request.
    frame: u64,
    /// Source category that requested the redraw.
    source: WakeSource,
    /// Wake reasons for this request.
    reasons: Vec<RedrawReason>,
}

#[derive(Serialize)]
struct RuntimeEventRecord {
    /// Runtime lifecycle event kind.
    kind: RuntimeEventKind,
}

#[derive(Serialize, Clone, Copy)]
struct LayoutDiagnosticsRecord {
    geometry_nodes_updated: u64,
    geometry_nodes_visited: u64,
    measure_dirty_children_checked: u64,

    pointer_nodes_updated: u64,
    pointer_nodes_dispatched: u64,
    pointer_hit_test_candidates: u64,
    paint_nodes_recorded: u64,
    scene_nodes_updated: u64,
    accessibility_nodes_updated: u64,

    dirty_nodes_param: u64,
    dirty_nodes_structural: u64,
    dirty_nodes_with_ancestors: u64,
    dirty_expand_ns: u64,
    measure_node_calls: u64,
    cache_hits_direct: u64,
    cache_hits_boundary: u64,
    cache_miss_no_entry: u64,
    cache_miss_constraint: u64,
    cache_miss_dirty_self: u64,
    cache_miss_child_size: u64,
    cache_store_count: u64,
    cache_drop_non_cacheable_count: u64,
}

impl From<LayoutFrameDiagnostics> for LayoutDiagnosticsRecord {
    fn from(value: LayoutFrameDiagnostics) -> Self {
        Self {
            geometry_nodes_updated: value.geometry_nodes_updated,
            geometry_nodes_visited: value.geometry_nodes_visited,
            measure_dirty_children_checked: value.measure_dirty_children_checked,

            pointer_nodes_updated: value.pointer_nodes_updated,
            pointer_nodes_dispatched: value.pointer_nodes_dispatched,
            pointer_hit_test_candidates: value.pointer_hit_test_candidates,
            paint_nodes_recorded: value.paint_nodes_recorded,
            scene_nodes_updated: value.scene_nodes_updated,
            accessibility_nodes_updated: value.accessibility_nodes_updated,

            dirty_nodes_param: value.dirty_nodes_param,
            dirty_nodes_structural: value.dirty_nodes_structural,
            dirty_nodes_with_ancestors: value.dirty_nodes_with_ancestors,
            dirty_expand_ns: value.dirty_expand_ns,
            measure_node_calls: value.measure_node_calls,
            cache_hits_direct: value.cache_hits_direct,
            cache_hits_boundary: value.cache_hits_boundary,
            cache_miss_no_entry: value.cache_miss_no_entry,
            cache_miss_constraint: value.cache_miss_constraint,
            cache_miss_dirty_self: value.cache_miss_dirty_self,
            cache_miss_child_size: value.cache_miss_child_size,
            cache_store_count: value.cache_store_count,
            cache_drop_non_cacheable_count: value.cache_drop_non_cacheable_count,
        }
    }
}

/// Component record within a frame.
#[derive(Serialize)]
pub struct ComponentRecord {
    /// Unique(in this frame) node identifier.
    id: String,
    /// The name of the component function.
    fn_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    callsite: Option<(&'static str, u32)>,
    /// Absolute position of the component on window.
    abs_pos: Option<Pos>,
    /// Size of the component.
    size: Option<Size>,
    /// Whether the layout cache was hit for this component.
    #[serde(skip_serializing_if = "Option::is_none")]
    layout_cache_hit: Option<bool>,
    /// How long each phase took.
    phases: PhaseDurations,
    /// How long each phase took, excluding nested component scopes.
    self_phases: PhaseDurations,
    /// Child components' records.
    children: Vec<ComponentRecord>,
}

#[derive(Serialize)]
struct Pos {
    x: i32,
    y: i32,
}

#[derive(Serialize)]
struct Size {
    w: i32,
    h: i32,
}

#[derive(Serialize, Default)]
struct PhaseDurations {
    #[serde(skip_serializing_if = "Option::is_none")]
    build_ns: Option<u128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    measure_ns: Option<u128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    record_ns: Option<u128>,
    #[serde(skip_serializing_if = "Option::is_none")]
    input_ns: Option<u128>,
}

impl PhaseDurations {
    fn add(&mut self, phase: Phase, duration_ns: u128) {
        let field = match phase {
            Phase::Build => &mut self.build_ns,
            Phase::Measure => &mut self.measure_ns,
            Phase::Record => &mut self.record_ns,
            Phase::Input => &mut self.input_ns,
            Phase::RenderFrame => return,
        };
        *field.get_or_insert(0) += duration_ns;
    }
}

fn component_sample_times(samples: &[Sample]) -> Vec<u128> {
    // The execution stack can differ from the retained tree (for example,
    // when measuring a lazy layout builds a child).
    let mut ordered: Vec<_> = (0..samples.len())
        .filter(|&i| {
            samples[i].node_id.is_some() && !matches!(samples[i].phase, Phase::RenderFrame)
        })
        .collect();
    ordered.sort_unstable_by_key(|&i| {
        // In a clock tie, the outer scope is sent last.
        (
            samples[i].start,
            std::cmp::Reverse(samples[i].end),
            std::cmp::Reverse(i),
        )
    });
    let mut stack: Vec<usize> = Vec::new();
    let mut own = vec![0_u128; samples.len()];
    for index in ordered {
        let sample = &samples[index];
        let duration = sample.end.duration_since(sample.start).as_nanos();
        while let Some(&parent) = stack.last() {
            if sample.start < samples[parent].end && sample.end <= samples[parent].end {
                own[parent] = own[parent].saturating_sub(duration);
                break;
            }
            stack.pop();
        }
        own[index] = duration;
        stack.push(index);
    }
    own
}

struct ComponentRecordBuilder {
    id: String,
    parent: Option<String>,
    fn_name: Option<String>,
    source: Option<&'static str>,
    callsite: Option<(&'static str, u32)>,
    abs_pos: Option<Pos>,
    size: Option<Size>,
    layout_cache_hit: Option<bool>,
    phases: PhaseDurations,
    self_phases: PhaseDurations,
    children: Vec<String>,
}

fn mangle_component_fn_name(name: &str) -> String {
    name.strip_prefix("__")
        .and_then(|rest| rest.strip_suffix("_shard_component"))
        .filter(|inner| !inner.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| name.to_owned())
}

fn mangle_component_fn_name_opt(name: Option<&str>) -> Option<String> {
    name.map(mangle_component_fn_name)
}

fn build_frame_record(frame_meta: FrameMeta, samples: Vec<Sample>) -> Option<FrameEventRecord> {
    let mut nodes: HashMap<String, ComponentRecordBuilder> = HashMap::new();
    let mut emitted_nodes = HashMap::new();

    for node in frame_meta.nodes {
        if node.instance_key != 0 {
            emitted_nodes.insert(node.instance_key, node.node_id.clone());
        }
        nodes.insert(
            node.node_id.clone(),
            ComponentRecordBuilder {
                id: node.node_id,
                parent: node.parent,
                fn_name: mangle_component_fn_name_opt(node.fn_name.as_deref()),
                source: node.source,
                callsite: node.callsite,
                abs_pos: node.abs_pos.map(|(x, y)| Pos { x, y }),
                size: node.size.map(|(w, h)| Size { w, h }),
                layout_cache_hit: node.layout_cache_hit,
                phases: PhaseDurations::default(),
                self_phases: PhaseDurations::default(),
                children: Vec::new(),
            },
        );
    }

    let self_times = component_sample_times(&samples);
    for (sample, self_ns) in samples.into_iter().zip(self_times) {
        if matches!(sample.phase, Phase::RenderFrame) {
            continue;
        }
        let duration_ns = sample.end.duration_since(sample.start).as_nanos();
        let Some(node_id) = sample.node_id else {
            continue;
        };
        // The host at scope entry may belong to a different component.
        let (node_key, parent) = if let Some(call) = sample.build_call {
            let id = emitted_nodes
                .get(&call.instance_key)
                .cloned()
                .unwrap_or_else(|| format!("call:{}", call.instance_key));
            (id, Some(node_id.to_string()))
        } else {
            (
                node_id.to_string(),
                sample.parent_node_id.map(|p| p.to_string()),
            )
        };
        let sample_fn_name = mangle_component_fn_name_opt(sample.fn_name.as_deref());

        let entry = nodes
            .entry(node_key.clone())
            .or_insert_with(|| ComponentRecordBuilder {
                id: node_key.clone(),
                parent,
                fn_name: sample_fn_name.clone(),
                source: sample.build_call.map(|call| call.source),
                callsite: sample.build_call.and_then(|call| call.callsite),
                abs_pos: sample.abs_pos.map(|(x, y)| Pos { x, y }),
                size: sample.computed_size.map(|(w, h)| Size { w, h }),
                layout_cache_hit: None,
                phases: PhaseDurations::default(),
                self_phases: PhaseDurations::default(),
                children: Vec::new(),
            });

        if entry.fn_name.is_none() {
            entry.fn_name = sample_fn_name.clone();
        }
        if entry.abs_pos.is_none() {
            entry.abs_pos = sample.abs_pos.map(|(x, y)| Pos { x, y });
        }
        if entry.size.is_none() {
            entry.size = sample.computed_size.map(|(w, h)| Size { w, h });
        }

        entry.phases.add(sample.phase, duration_ns);
        entry.self_phases.add(sample.phase, self_ns);
    }

    if nodes.is_empty() {
        return Some(FrameEventRecord {
            frame: frame_meta.frame_idx,
            build_mode: frame_meta.build_mode,
            redraw_reasons: frame_meta.redraw_reasons,
            inter_frame_wait_ns: frame_meta.inter_frame_wait_ns,
            partial_replay_nodes: frame_meta.partial_replay_nodes,
            total_nodes_before_build: frame_meta.total_nodes_before_build,
            render_time_ns: frame_meta.render_time_ns,
            render_prepare_ns: frame_meta.render_prepare_ns,
            render_acquire_ns: frame_meta.render_acquire_ns,
            render_build_passes_ns: frame_meta.render_build_passes_ns,
            render_encode_ns: frame_meta.render_encode_ns,
            render_submit_ns: frame_meta.render_submit_ns,
            render_present_ns: frame_meta.render_present_ns,
            render_gpu_ns: frame_meta.render_gpu_ns,
            render_passes: frame_meta.render_passes,
            srgb_passes: frame_meta.srgb_passes,
            reads_scene_passes: frame_meta.reads_scene_passes,
            build_tree_time_ns: frame_meta.build_tree_time_ns,
            draw_time_ns: frame_meta.draw_time_ns,
            record_time_ns: frame_meta.record_time_ns,
            frame_total_ns: frame_meta.frame_total_ns,
            layout_diagnostics: frame_meta.layout_diagnostics.map(Into::into),
            components: Vec::new(),
            render_batches: Vec::new(),
        });
    }

    // Link only after collecting metadata and samples, which can arrive in any order.
    let mut roots = Vec::new();
    let links: Vec<_> = nodes
        .iter()
        .map(|(id, node)| (id.clone(), node.parent.clone()))
        .collect();
    for (id, parent) in links {
        if let Some(parent) = parent.and_then(|id| nodes.get_mut(&id)) {
            parent.children.push(id);
        } else {
            roots.push(id);
        }
    }

    fn build_tree(id: &str, map: &mut HashMap<String, ComponentRecordBuilder>) -> ComponentRecord {
        let builder = map.remove(id).unwrap_or_else(|| ComponentRecordBuilder {
            id: id.to_string(),
            parent: None,
            fn_name: None,
            source: None,
            callsite: None,
            abs_pos: None,
            size: None,
            layout_cache_hit: None,
            phases: PhaseDurations::default(),
            self_phases: PhaseDurations::default(),
            children: Vec::new(),
        });
        let children_ids = builder.children.clone();
        let children = children_ids
            .iter()
            .map(|child_id| build_tree(child_id, map))
            .collect();

        ComponentRecord {
            id: builder.id,
            fn_name: builder.fn_name,
            source: builder.source,
            callsite: builder.callsite,
            abs_pos: builder.abs_pos,
            size: builder.size,
            layout_cache_hit: builder.layout_cache_hit,
            phases: builder.phases,
            self_phases: builder.self_phases,
            children,
        }
    }

    let mut map_for_build = nodes;
    let components = roots
        .iter()
        .map(|id| build_tree(id, &mut map_for_build))
        .collect();

    Some(FrameEventRecord {
        frame: frame_meta.frame_idx,
        build_mode: frame_meta.build_mode,
        redraw_reasons: frame_meta.redraw_reasons,
        inter_frame_wait_ns: frame_meta.inter_frame_wait_ns,
        partial_replay_nodes: frame_meta.partial_replay_nodes,
        total_nodes_before_build: frame_meta.total_nodes_before_build,
        render_time_ns: frame_meta.render_time_ns,
        render_prepare_ns: frame_meta.render_prepare_ns,
        render_acquire_ns: frame_meta.render_acquire_ns,
        render_build_passes_ns: frame_meta.render_build_passes_ns,
        render_encode_ns: frame_meta.render_encode_ns,
        render_submit_ns: frame_meta.render_submit_ns,
        render_present_ns: frame_meta.render_present_ns,
        render_gpu_ns: frame_meta.render_gpu_ns,
        render_passes: frame_meta.render_passes,
        srgb_passes: frame_meta.srgb_passes,
        reads_scene_passes: frame_meta.reads_scene_passes,
        build_tree_time_ns: frame_meta.build_tree_time_ns,
        draw_time_ns: frame_meta.draw_time_ns,
        record_time_ns: frame_meta.record_time_ns,
        frame_total_ns: frame_meta.frame_total_ns,
        layout_diagnostics: frame_meta.layout_diagnostics.map(Into::into),
        components,
        render_batches: Vec::new(),
    })
}

/// RAII guard that records a single scoped timing sample.
pub struct ScopeGuard {
    sample: Option<Sample>,
}

/// Submit frame-level metadata after the component tree has finished computing.
pub fn submit_frame_meta(frame_meta: FrameMeta) {
    let settings = crate::local_runtime_resource::<ProfilerSettings>();
    let mut render_batches: Vec<_> = settings
        .render_batches
        .borrow_mut()
        .drain()
        .map(|(_, record)| record)
        .collect();
    render_batches.sort_unstable_by_key(|record| (record.kind, record.command));
    if let Err(err) = profiler_runtime()
        .sender
        .send(Message::FrameMeta(frame_meta, render_batches))
    {
        eprintln!("tessera profiler frame meta send failed: {err}");
    }
}

#[cfg(all(feature = "headless", feature = "profiling"))]
pub(crate) fn submit_frame_summary(mut frame_meta: FrameMeta) {
    frame_meta.nodes.clear();
    if let Err(err) = profiler_runtime()
        .sender
        .send(Message::FrameSummary(frame_meta))
    {
        error!("tessera profiler summary send failed: {err}");
    }
}

#[cfg(all(test, feature = "headless", feature = "profiling"))]
pub(crate) fn flush_for_test() {
    let (sender, receiver) = mpsc::channel();
    profiler_runtime()
        .sender
        .send(Message::Flush(sender))
        .expect("Profiler worker");
    receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("Profiler flush");
}

/// Submit redraw wake metadata.
pub fn submit_wake_meta(wake_meta: WakeMeta) {
    if let Err(err) = profiler_runtime().sender.send(Message::WakeMeta(wake_meta)) {
        eprintln!("tessera profiler wake meta send failed: {err}");
    }
}

/// Submit runtime lifecycle metadata.
pub fn submit_runtime_meta(runtime_meta: RuntimeMeta) {
    if let Err(err) = profiler_runtime()
        .sender
        .send(Message::RuntimeMeta(runtime_meta))
    {
        eprintln!("tessera profiler runtime meta send failed: {err}");
    }
}

/// Construct a build-phase scope guard using the provided function name.
pub fn make_build_scope_guard(
    node_id: NodeId,
    parent_node_id: Option<NodeId>,
    fn_name: &str,
) -> Option<ScopeGuard> {
    Some(ScopeGuard::new(
        Phase::Build,
        Some(node_id),
        parent_node_id,
        Some(fn_name),
    ))
}

impl ScopeGuard {
    /// Create a new profiling scope for the given phase and component metadata.
    pub fn new(
        phase: Phase,
        node_id: Option<NodeId>,
        parent_node_id: Option<NodeId>,
        fn_name: Option<&str>,
    ) -> Self {
        let frame_idx = current_frame_idx();
        let fn_name_owned = fn_name.map(ToOwned::to_owned);
        let sample = Sample {
            phase,
            frame_idx,
            node_id,
            build_call: None,
            parent_node_id,
            fn_name: fn_name_owned,
            abs_pos: None,
            start: Instant::now(),
            end: Instant::now(),
            computed_size: None,
        };
        Self {
            sample: Some(sample),
        }
    }

    pub(crate) fn component_build(
        host: NodeId,
        fn_name: &str,
        instance_key: u64,
        source: &'static str,
        callsite: Option<(&'static str, u32)>,
    ) -> Self {
        let mut guard = Self::new(Phase::Build, Some(host), None, Some(fn_name));
        if let Some(sample) = &mut guard.sample {
            sample.build_call = Some(BuildCall {
                instance_key,
                source,
                callsite,
            });
        }
        guard
    }

    /// Attach the measured size for layout samples.
    pub fn set_computed_size(&mut self, width: i32, height: i32) {
        if let Some(sample) = &mut self.sample {
            sample.computed_size = Some((width, height));
        }
    }

    /// Attach positional info for layout/debug.
    pub fn set_positions(&mut self, abs_pos: Option<(i32, i32)>) {
        if let Some(sample) = &mut self.sample {
            sample.abs_pos = abs_pos;
        }
    }
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        if let Some(mut sample) = self.sample.take() {
            sample.end = Instant::now();
            if matches!(sample.phase, Phase::Build) {
                tracing::trace!(
                    target: "tessera_ui::build_cost",
                    fn_name = sample.fn_name.as_deref(),
                    call_instance = sample.build_call.map(|call| call.instance_key),
                    node_id = ?sample.node_id,
                    parent_node_id = ?sample.parent_node_id,
                    duration_ns = sample.end.duration_since(sample.start).as_nanos(),
                    "component_build_cpu"
                );
            }
            push_sample(sample);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BuildMode, FrameMeta, NodeMeta, build_frame_record, mangle_component_fn_name,
        mangle_component_fn_name_opt,
    };

    #[crate::tessera]
    fn profiled_node() {
        crate::layout::layout(crate::layout::Stack);
    }

    #[crate::tessera]
    fn profiled_wrapper() {
        profiled_node();
    }

    #[test]
    fn instances_from_the_same_definition_keep_distinct_call_sites() {
        let directory = tempfile::tempdir().unwrap();
        let session = crate::RuntimeSession::new();
        let _scope = session.enter();
        let trace = directory.path().join("profile.jsonl");
        super::set_output_path(&trace);
        let expected = std::cell::Cell::new([0, 0, 0]);
        crate::build_tree::build_component_tree(&|| {
            let first = line!() + 1;
            profiled_node();
            let second = line!() + 1;
            profiled_node();
            let wrapper = line!() + 1;
            profiled_wrapper();
            expected.set([first, second, wrapper]);
        });
        let layout_dirty_nodes = crate::runtime::take_layout_dirty_nodes();
        let nodes = crate::runtime::TesseraRuntime::with_mut(|runtime| {
            use crate::component_tree::{ComputeMode, ComputeParams};

            let tree = &mut runtime.component_tree;
            tree.compute(
                ComputeParams {
                    screen_size: crate::PxSize::new(crate::Px::new(100), crate::Px::new(100)),
                    cursor_position: None,
                    pointer_changes: Vec::new(),
                    keyboard_events: Vec::new(),
                    ime_events: Vec::new(),
                    retry_focus_move: None,
                    retry_focus_reveal: false,
                    modifiers: Default::default(),
                    layout_dirty_nodes,
                },
                ComputeMode::LayoutOnly,
            );
            tree.profiler_nodes()
        });
        super::submit_frame_meta(frame_meta(nodes));
        drop(_scope);
        drop(session);

        let trace = std::fs::read_to_string(trace).unwrap();
        let frame: serde_json::Value = serde_json::from_str(trace.lines().nth(1).unwrap()).unwrap();
        let root = &frame["components"][0];
        assert!(root["self_phases"]["build_ns"].is_null());
        let children = root["children"].as_array().unwrap();
        let [first, second, wrapper] = expected.get();
        for line in [first, second, wrapper] {
            let site = serde_json::json!([file!(), line]);
            let record = children
                .iter()
                .find(|record| record["callsite"] == site)
                .unwrap();
            let name = if line == wrapper {
                "profiled_wrapper"
            } else {
                "profiled_node"
            };
            assert_eq!(record["fn_name"], name);
            assert!(record["self_phases"]["build_ns"].is_number());
            assert_eq!(
                record["id"].as_str().unwrap().starts_with("call:"),
                line == wrapper
            );
        }
    }

    #[test]
    fn frame_paths_do_not_depend_on_metadata_order() {
        let node = |id: &str, parent: Option<&str>| NodeMeta {
            node_id: id.to_owned(),
            instance_key: 0,
            parent: parent.map(str::to_owned),
            fn_name: Some("boxed".to_owned()),
            source: None,
            callsite: None,
            abs_pos: None,
            size: None,
            layout_cache_hit: None,
        };
        let frame = build_frame_record(
            frame_meta(vec![
                node("3", Some("2")),
                node("2", Some("1")),
                node("1", None),
            ]),
            Vec::new(),
        )
        .unwrap();
        let [root] = frame.components.as_slice() else {
            panic!("expected one root");
        };
        assert_eq!(root.id, "1");
        let [child] = root.children.as_slice() else {
            panic!("expected one child");
        };
        assert_eq!(child.id, "2");
        assert_eq!(child.children.len(), 1);
        assert_eq!(child.children[0].id, "3");
    }

    fn frame_meta(nodes: Vec<NodeMeta>) -> FrameMeta {
        FrameMeta {
            frame_idx: 0,
            build_mode: BuildMode::PartialReplay,
            redraw_reasons: Vec::new(),
            inter_frame_wait_ns: None,
            partial_replay_nodes: None,
            total_nodes_before_build: None,
            render_time_ns: None,
            render_prepare_ns: None,
            render_acquire_ns: None,
            render_build_passes_ns: None,
            render_encode_ns: None,
            render_submit_ns: None,
            render_present_ns: None,
            render_gpu_ns: None,
            render_passes: None,
            srgb_passes: None,
            reads_scene_passes: None,
            build_tree_time_ns: None,
            draw_time_ns: None,
            record_time_ns: None,
            frame_total_ns: None,
            layout_diagnostics: None,
            nodes,
        }
    }

    #[test]
    fn self_time_follows_nested_scopes_across_phases() {
        use super::{Instant, Phase, Sample, component_sample_times};
        use std::time::Duration;

        let origin = Instant::now();
        let node = indextree::Arena::new().new_node(());
        let sample = |phase, start, end| Sample {
            phase,
            frame_idx: 0,
            node_id: Some(node),
            build_call: None,
            parent_node_id: None,
            fn_name: None,
            abs_pos: None,
            start: origin + Duration::from_nanos(start),
            end: origin + Duration::from_nanos(end),
            computed_size: None,
        };
        let samples = [
            sample(Phase::Build, 25, 35),
            sample(Phase::Build, 60, 80),
            sample(Phase::Measure, 20, 50),
            sample(Phase::Measure, 0, 100),
            sample(Phase::Build, 100, 112),
        ];
        assert_eq!(component_sample_times(&samples), [10, 20, 20, 50, 12]);
    }

    #[test]
    fn mangle_shard_component_name() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        assert_eq!(
            mangle_component_fn_name("__home_shard_component"),
            "home".to_string()
        );
    }

    #[test]
    fn keep_regular_component_name() {
        let _runtime_session = crate::RuntimeSession::new();
        let _runtime_scope = _runtime_session.enter();
        assert_eq!(mangle_component_fn_name("button"), "button".to_string());
        assert_eq!(
            mangle_component_fn_name_opt(Some("__settings_shard_component")),
            Some("settings".to_string())
        );
        assert_eq!(
            mangle_component_fn_name_opt(Some("text_input")),
            Some("text_input".to_string())
        );
    }
}
