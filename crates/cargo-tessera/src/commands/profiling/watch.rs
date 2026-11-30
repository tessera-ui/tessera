//! Interactive, top-like profiler view for live Tessera frames.
//!
//! ## Usage
//!
//! Watch per-component build/measure costs while scrolling or interacting with
//! a running app.
use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use ansi_to_tui::IntoText as _;
use anyhow::{Context, Result};
use interprocess::local_socket::{
    Listener, ListenerNonblockingMode, ListenerOptions, Name,
    traits::{Listener as _, Stream as _},
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    crossterm::{
        event::{
            self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind,
            KeyModifiers,
        },
        execute,
        terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
    },
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row, Sparkline, Table, TableState, Wrap},
};

use super::{FrameRecord, TraceEvent, parse_json_line};

/// Options for the profiling trace viewer.
pub struct WatchOptions {
    /// Refresh interval for reading new records and redrawing.
    pub refresh: Duration,
    /// Number of component rows to show.
    pub top: usize,
    /// Number of recent frames kept for the sparkline.
    pub window: usize,
    /// Minimum sample count for a component to be listed.
    pub min_count: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortKey {
    Build,
    Measure,
    Record,
    Input,
    Total,
    Count,
}

impl SortKey {
    fn next(self) -> Self {
        match self {
            SortKey::Build => SortKey::Measure,
            SortKey::Measure => SortKey::Record,
            SortKey::Record => SortKey::Input,
            SortKey::Input => SortKey::Total,
            SortKey::Total => SortKey::Count,
            SortKey::Count => SortKey::Build,
        }
    }

    fn label(self) -> &'static str {
        match self {
            SortKey::Build => "build",
            SortKey::Measure => "measure",
            SortKey::Record => "record",
            SortKey::Input => "input",
            SortKey::Total => "total",
            SortKey::Count => "count",
        }
    }

    fn value(self, agg: &Agg) -> u64 {
        match self {
            SortKey::Build => agg.build,
            SortKey::Measure => agg.measure,
            SortKey::Record => agg.record,
            SortKey::Input => agg.input,
            SortKey::Total => agg.total(),
            SortKey::Count => agg.count,
        }
    }
}

/// Per-component, per-phase time accumulated over the rolling window.
#[derive(Default, Clone, Copy)]
struct Agg {
    count: u64,
    build: u64,
    measure: u64,
    record: u64,
    input: u64,
}

impl Agg {
    fn timed(count: u64, [build, measure, record, input]: [u64; 4]) -> Self {
        Self {
            count,
            build,
            measure,
            record,
            input,
        }
    }

    fn total(&self) -> u64 {
        self.build + self.measure + self.record + self.input
    }

    fn add(&mut self, other: &Agg) {
        self.count += other.count;
        self.build += other.build;
        self.measure += other.measure;
        self.record += other.record;
        self.input += other.input;
    }
}

#[derive(Default)]
struct ComponentTotals {
    own: Agg,
    instances: HashMap<(String, String), Agg>,
}

#[derive(Clone, Copy)]
struct FrameSample {
    index: u64,
    total_ns: u64,
    build_ns: u64,
    draw_ns: u64,
    record_ns: u64,
    measure_calls: u64,
    cache_hits: u64,
    cache_misses: u64,
    dirty_effective: u64,
}

struct WatchState {
    events: StreamReader,
    connected: bool,
    buffer: Vec<u8>,
    logs: VecDeque<Line<'static>>,
    logs_rx: Receiver<String>,
    stop: Arc<AtomicBool>,
    recording: bool,
    record_started: Option<Instant>,
    interval_elapsed: Duration,
    sort: SortKey,
    table: TableState,
    totals: HashMap<String, ComponentTotals>,
    detail: Option<String>,
    frames: u64,
    samples: VecDeque<FrameSample>,
    last: Option<FrameSample>,
    total_frame_ns: u128,
    last_error: Option<String>,
}

impl WatchState {
    fn new(
        events: StreamReader,
        logs_rx: Receiver<String>,
        stop: Arc<AtomicBool>,
        options: &WatchOptions,
    ) -> Self {
        Self {
            events,
            connected: false,
            buffer: Vec::new(),
            logs: VecDeque::new(),
            logs_rx,
            stop,
            recording: false,
            record_started: None,
            interval_elapsed: Duration::ZERO,
            sort: SortKey::Total,
            table: TableState::default(),
            totals: HashMap::new(),
            detail: None,
            frames: 0,
            samples: VecDeque::with_capacity(options.window),
            last: None,
            total_frame_ns: 0,
            last_error: None,
        }
    }

    fn connected(&self) -> bool {
        self.connected
    }

    fn drain_logs(&mut self) {
        while let Ok(line) = self.logs_rx.try_recv() {
            if let Ok(text) = line.into_text() {
                for line in text.lines {
                    if self.logs.len() >= 200 {
                        self.logs.pop_front();
                    }
                    self.logs.push_back(line);
                }
            }
        }
    }

    /// Clears the current recording interval (totals, sparkline and counters).
    fn clear_interval(&mut self) {
        self.totals.clear();
        self.detail = None;
        self.frames = 0;
        self.samples.clear();
        self.last = None;
        self.total_frame_ns = 0;
        self.interval_elapsed = Duration::ZERO;
        self.record_started = None;
        self.table.select(Some(0));
    }

    fn ingest(&mut self, event: TraceEvent, window: usize) {
        match event {
            TraceEvent::Frame(frame) => self.ingest_frame(*frame, window),
            TraceEvent::Wake(_) | TraceEvent::Runtime(_) => {}
        }
    }

    fn ingest_frame(&mut self, frame: FrameRecord, window: usize) {
        // Only recorded frames contribute to the displayed interval.
        if !self.recording {
            return;
        }

        let mut path = String::new();
        for component in &frame.components {
            accumulate_frame_component(component, &mut path, &mut self.totals);
        }

        let diagnostics = frame.layout_diagnostics.as_ref();
        let sample = FrameSample {
            index: frame.frame,
            total_ns: frame.frame_total_ns.unwrap_or(0),
            build_ns: frame.build_tree_time_ns.unwrap_or(0),
            draw_ns: frame.draw_time_ns.unwrap_or(0),
            record_ns: frame.record_time_ns.unwrap_or(0),
            measure_calls: diagnostics.map_or(0, |d| d.measure_node_calls),
            cache_hits: diagnostics.map_or(0, |d| d.cache_hits_direct + d.cache_hits_boundary),
            cache_misses: diagnostics.map_or(0, |d| {
                d.cache_miss_no_entry
                    + d.cache_miss_constraint
                    + d.cache_miss_dirty_self
                    + d.cache_miss_child_size
            }),
            dirty_effective: diagnostics.map_or(0, |d| d.dirty_nodes_with_ancestors),
        };

        self.frames += 1;
        self.total_frame_ns += u128::from(sample.total_ns);

        if window > 0 {
            while self.samples.len() >= window {
                self.samples.pop_front();
            }
            self.samples.push_back(sample);
        }
        self.last = Some(sample);
    }
}

fn accumulate_frame_component(
    component: &super::ComponentRecord,
    path: &mut String,
    totals: &mut HashMap<String, ComponentTotals>,
) {
    let name = component.fn_name.as_deref().unwrap_or("<unknown>");
    let parent_end = path.len();
    if parent_end != 0 {
        path.push_str(" / ");
    }
    path.push_str(name);
    let p = &component.self_phases;
    let own = [p.build_ns, p.measure_ns, p.record_ns, p.input_ns].map(|ns| ns.unwrap_or(0));
    let sample = Agg::timed(1, own);
    let group = totals.entry(name.to_owned()).or_default();
    group.own.add(&sample);
    group
        .instances
        .entry((component.id.clone(), path.clone()))
        .or_default()
        .add(&sample);
    for child in &component.children {
        accumulate_frame_component(child, path, totals);
    }
    path.truncate(parent_end);
}

/// Runs the live view on a local IPC listener, consuming profiler records from
/// the app. Dev-server build/startup logs stream to the console until the app
/// connects, then the interactive view takes over the terminal.
pub fn run_view(
    listener: Listener,
    options: WatchOptions,
    logs_rx: Receiver<String>,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    let events = spawn_reader(listener, Arc::clone(&stop))?;
    let mut state = WatchState::new(events, logs_rx, stop, &options);

    if !wait_for_connection(&mut state, &options)? {
        return Ok(());
    }

    let mut terminal = setup_terminal().context("failed to initialize terminal")?;
    // The guard restores the terminal on early return or panic unwinding.
    let _guard = TerminalGuard;
    run_loop(&mut terminal, &mut state, &options)
}

/// Streams dev-server logs to the console until the app connects over IPC.
///
/// Returns `false` when the run was stopped before the app ever connected.
fn wait_for_connection(state: &mut WatchState, options: &WatchOptions) -> Result<bool> {
    while !state.connected {
        if state.stop.load(Ordering::Relaxed) {
            return Ok(false);
        }
        while let Ok(line) = state.logs_rx.try_recv() {
            println!("{line}");
        }
        poll_stream(state, options.window)?;
        if !state.connected {
            thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(true)
}

/// Builds an IPC listener name appropriate for the current platform.
///
/// Windows uses a namespaced pipe name; other platforms use a socket path.
pub fn ipc_listener_name(raw: &str) -> Result<Name<'_>> {
    use interprocess::local_socket::prelude::*;
    #[cfg(windows)]
    {
        use interprocess::local_socket::GenericNamespaced;
        raw.to_ns_name::<GenericNamespaced>()
            .with_context(|| format!("invalid IPC pipe name `{raw}`"))
    }
    #[cfg(unix)]
    {
        use interprocess::local_socket::GenericFilePath;
        raw.to_fs_name::<GenericFilePath>()
            .with_context(|| format!("invalid IPC socket path `{raw}`"))
    }
}

/// Creates a nonblocking local IPC listener for the live view.
pub fn bind_ipc_listener(raw: &str) -> Result<Listener> {
    let name = ipc_listener_name(raw)?;
    let listener = ListenerOptions::new()
        .name(name)
        .nonblocking(ListenerNonblockingMode::Accept)
        .create_sync()
        .with_context(|| format!("failed to create IPC listener `{raw}`"))?;
    Ok(listener)
}

/// Restores the terminal to a usable state when dropped.
struct TerminalGuard;

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = std::io::stdout();
        let _ = execute!(stdout, LeaveAlternateScreen, DisableMouseCapture);
        // Show the cursor again in case it was hidden.
        let _ = stdout.write_all(b"\x1b[?25h");
        let _ = stdout.flush();
    }
}

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    state: &mut WatchState,
    options: &WatchOptions,
) -> Result<()> {
    loop {
        state.drain_logs();
        if state.stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        terminal.draw(|frame| draw(frame, state, options))?;

        if event::poll(options.refresh)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
                    KeyCode::Esc if state.detail.is_some() => {
                        state.detail = None;
                        state.table.select(Some(0));
                    }
                    KeyCode::Char('q') | KeyCode::Esc => {
                        state.stop.store(true, Ordering::Relaxed);
                        return Ok(());
                    }
                    KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                        state.stop.store(true, Ordering::Relaxed);
                        return Ok(());
                    }
                    KeyCode::Char('s') => {
                        state.sort = state.sort.next();
                        state.table.select(Some(0));
                    }
                    KeyCode::Enter if state.detail.is_none() => {
                        let selected = state.table.selected().unwrap_or(0);
                        if let Some(row) = component_rows(state, options).get(selected) {
                            state.detail = Some(row.name.to_owned());
                            state.table.select(Some(0));
                        }
                    }
                    KeyCode::Char('r') => state.clear_interval(),
                    KeyCode::Char(' ') => {
                        if state.recording {
                            if let Some(started) = state.record_started {
                                state.interval_elapsed = started.elapsed();
                            }
                            state.recording = false;
                        } else {
                            state.clear_interval();
                            state.recording = true;
                            state.record_started = Some(Instant::now());
                        }
                    }
                    KeyCode::Down | KeyCode::Char('j') => scroll(state, options.top, 1),
                    KeyCode::Up | KeyCode::Char('k') => scroll(state, options.top, -1),
                    KeyCode::PageDown => scroll(state, options.top, 10),
                    KeyCode::PageUp => scroll(state, options.top, -10),
                    KeyCode::Home => state.table.select(Some(0)),
                    KeyCode::End => state.table.select(Some(usize::MAX)),
                    _ => {}
                },
                Event::Resize(_, _) => {}
                _ => {}
            }
        }

        poll_stream(state, options.window)?;
    }
}

fn scroll(state: &mut WatchState, top: usize, delta: i32) {
    let len = match &state.detail {
        Some(name) => state
            .totals
            .get(name)
            .map_or(0, |group| group.instances.len()),
        None => state.totals.len(),
    }
    .min(top.max(1));
    if len == 0 {
        return;
    }
    let current = state.table.selected().unwrap_or(0) as i32;
    let next = (current + delta).clamp(0, len as i32 - 1);
    state.table.select(Some(next as usize));
}

/// Accepts a pending app connection and drains any buffered records.
/// Events pushed by the background IPC reader.
enum StreamEvent {
    Connected,
    Bytes(Vec<u8>),
    Disconnected,
}

/// Reads the app's profiler stream on a background thread so the UI never
/// blocks on accept/read, forwarding bytes to the view over a channel.
struct StreamReader {
    events: Receiver<StreamEvent>,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for StreamReader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn spawn_reader(listener: Listener, stop: Arc<AtomicBool>) -> io::Result<StreamReader> {
    let (tx, rx) = channel();
    let worker_stop = Arc::clone(&stop);
    let worker = thread::Builder::new()
        .name("tessera-profiler-ipc".to_string())
        .spawn(move || {
            read_loop(listener, worker_stop, tx);
        })?;
    Ok(StreamReader {
        events: rx,
        stop,
        worker: Some(worker),
    })
}

fn read_loop(listener: Listener, stop: Arc<AtomicBool>, tx: Sender<StreamEvent>) {
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        match listener.accept() {
            Ok(mut stream) => {
                if stream.set_nonblocking(true).is_err() {
                    continue;
                }
                if tx.send(StreamEvent::Connected).is_err() {
                    return;
                }
                let mut chunk = [0u8; 16 * 1024];
                loop {
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    match read_chunk(&mut stream, &mut chunk) {
                        Ok(0) => break,
                        Ok(read) => {
                            if tx.send(StreamEvent::Bytes(chunk[..read].to_vec())).is_err() {
                                return;
                            }
                        }
                        Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                        Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                            thread::sleep(Duration::from_millis(2));
                        }
                        Err(_) => break,
                    }
                }
                let _ = tx.send(StreamEvent::Disconnected);
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn read_chunk(
    stream: &mut interprocess::local_socket::Stream,
    chunk: &mut [u8],
) -> io::Result<usize> {
    #[cfg(windows)]
    {
        use std::os::windows::io::{AsHandle, AsRawHandle};

        use windows_sys::Win32::System::Pipes::PeekNamedPipe;

        let interprocess::local_socket::Stream::NamedPipe(pipe) = &*stream;
        let mut available = 0;
        // An empty nonblocking named-pipe read can appear as EOF. Peek first
        // so an idle connection remains live while cancellation stays bounded.
        let ready = unsafe {
            PeekNamedPipe(
                pipe.as_handle().as_raw_handle(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut available,
                std::ptr::null_mut(),
            )
        };
        if ready == 0 {
            return Err(io::Error::last_os_error());
        }
        if available == 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
    }
    stream.read(chunk)
}

fn poll_stream(state: &mut WatchState, window: usize) -> Result<()> {
    while let Ok(event) = state.events.events.try_recv() {
        match event {
            StreamEvent::Connected => {
                state.connected = true;
                state.buffer.clear();
                state.last_error = None;
            }
            StreamEvent::Bytes(bytes) => {
                state.connected = true;
                state.buffer.extend_from_slice(&bytes);
            }
            StreamEvent::Disconnected => {
                state.connected = false;
                state.buffer.clear();
                state.last_error =
                    Some("app disconnected; waiting for it to reconnect".to_string());
            }
        }
    }

    let mut lines: Vec<String> = Vec::new();
    let mut consumed = 0usize;
    while let Some(relative) = state.buffer[consumed..]
        .iter()
        .position(|&byte| byte == b'\n')
    {
        let end = consumed + relative;
        if let Ok(text) = std::str::from_utf8(&state.buffer[consumed..end]) {
            lines.push(text.to_string());
        }
        consumed = end + 1;
    }
    if consumed > 0 {
        state.buffer.drain(..consumed);
    }
    // Guard against an unbounded partial line from a corrupt sender.
    if state.buffer.len() > (1 << 20) {
        state.buffer.clear();
    }

    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(event) = parse_json_line::<TraceEvent>(trimmed) {
            state.ingest(event, window);
        }
    }
    Ok(())
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<std::io::Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    Ok(Terminal::new(backend)?)
}

fn draw(frame: &mut Frame, state: &mut WatchState, options: &WatchOptions) {
    let log_height = if state.logs.is_empty() { 0 } else { 6 };
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Length(2),
            Constraint::Length(3),
            Constraint::Min(6),
            Constraint::Length(log_height),
            Constraint::Length(1),
        ])
        .split(frame.area());

    draw_title(frame, chunks[0], state);
    draw_frame_summary(frame, chunks[1], state);
    draw_sparkline(frame, chunks[2], state);
    draw_components(frame, chunks[3], state, options);
    if log_height > 0 {
        draw_logs(frame, chunks[4], state);
    }
    draw_footer(frame, chunks[5], state);
}

fn draw_logs(frame: &mut Frame, area: Rect, state: &WatchState) {
    let lines: Vec<Line> = state
        .logs
        .iter()
        .rev()
        .take(area.height.saturating_sub(2) as usize)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .cloned()
        .collect();
    let paragraph = Paragraph::new(lines).block(
        Block::default()
            .borders(Borders::ALL)
            .title("dev log")
            .style(Style::default().fg(Color::DarkGray)),
    );
    frame.render_widget(paragraph, area);
}

fn draw_title(frame: &mut Frame, area: Rect, state: &WatchState) {
    let (mode, mode_style) = if !state.connected() {
        ("waiting", Style::default().fg(Color::Yellow))
    } else if state.recording {
        ("recording", Style::default().fg(Color::Green))
    } else {
        ("stopped", Style::default().fg(Color::Yellow))
    };
    let elapsed = if state.recording {
        state
            .record_started
            .map(|started| started.elapsed())
            .unwrap_or(state.interval_elapsed)
    } else {
        state.interval_elapsed
    };
    let line = Line::from(vec![
        Span::styled(
            "Tessera profiler ",
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::raw("local ipc"),
        Span::raw("  "),
        Span::styled(format!("[{mode}]"), mode_style),
        Span::raw(format!(
            "  interval {} frames   {:.1}s",
            state.frames,
            elapsed.as_secs_f64()
        )),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_frame_summary(frame: &mut Frame, area: Rect, state: &WatchState) {
    let Some(last) = &state.last else {
        let text = if !state.connected() {
            state
                .last_error
                .clone()
                .unwrap_or_else(|| "waiting for the app to connect over local IPC".to_string())
        } else if state.recording {
            "recording - waiting for the first frame…".to_string()
        } else {
            "press [space] to start recording an interval".to_string()
        };
        frame.render_widget(
            Paragraph::new(text).style(Style::default().fg(Color::Yellow)),
            area,
        );
        return;
    };

    let avg_frame = if state.frames > 0 {
        state.total_frame_ns as f64 / state.frames as f64
    } else {
        0.0
    };
    let hit_total = last.cache_hits + last.cache_misses;
    let hit_rate = if hit_total > 0 {
        last.cache_hits as f64 / hit_total as f64
    } else {
        0.0
    };
    let lines = vec![
        Line::from(format!(
            "frame #{}  total {}  build {}  draw {}  record {}  (avg total {})",
            last.index,
            format_ms(last.total_ns),
            format_ms(last.build_ns),
            format_ms(last.draw_ns),
            format_ms(last.record_ns),
            format_ms(avg_frame as u64),
        )),
        Line::from(format!(
            "layout: dirty {}  measure calls {}  cache hit {:.0}%  misses {}",
            last.dirty_effective,
            last.measure_calls,
            hit_rate * 100.0,
            last.cache_misses,
        )),
    ];
    frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
}

fn draw_sparkline(frame: &mut Frame, area: Rect, state: &WatchState) {
    let data: Vec<u64> = state.samples.iter().map(|s| s.build_ns / 1_000).collect();
    let max = data.iter().copied().max().unwrap_or(1).max(1);
    let sparkline = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title(" build time (µs)"),
        )
        .data(&data)
        .max(max)
        .style(Style::default().fg(Color::Cyan));
    frame.render_widget(sparkline, area);
}

struct ComponentRow<'a> {
    name: &'a str,
    id: Option<&'a str>,
    stats: &'a Agg,
}

fn component_rows<'a>(state: &'a WatchState, options: &WatchOptions) -> Vec<ComponentRow<'a>> {
    let mut rows: Vec<_> = if let Some(name) = &state.detail {
        state
            .totals
            .get(name)
            .into_iter()
            .flat_map(|group| &group.instances)
            .map(|((id, path), stats)| ComponentRow {
                name: path,
                id: Some(id),
                stats,
            })
            .collect()
    } else {
        state
            .totals
            .iter()
            .map(|(name, group)| ComponentRow {
                name,
                id: None,
                stats: &group.own,
            })
            .collect()
    };
    rows.retain(|row| row.stats.count >= options.min_count);
    rows.sort_by(|a, b| {
        state
            .sort
            .value(b.stats)
            .cmp(&state.sort.value(a.stats))
            .then_with(|| a.name.cmp(b.name))
            .then_with(|| a.id.cmp(&b.id))
    });
    rows
}

fn draw_components(frame: &mut Frame, area: Rect, state: &mut WatchState, options: &WatchOptions) {
    let frames = state.frames.max(1) as f64;
    let mut table_state = state.table.clone();
    let rows = component_rows(state, options);
    let phase_total: u64 = rows.iter().map(|row| state.sort.value(row.stats)).sum();
    let visible = rows.len().min(options.top.max(1));
    let selected = state
        .table
        .selected()
        .unwrap_or(0)
        .min(visible.saturating_sub(1));
    table_state.select(Some(selected));

    let mut table_area = area;
    if let Some(row) = rows
        .get(selected)
        .filter(|row| row.id.is_some())
        .filter(|_| area.height >= 7)
    {
        let areas = Layout::vertical([Constraint::Min(4), Constraint::Length(3)]).split(area);
        table_area = areas[0];
        frame.render_widget(
            Paragraph::new(row.name).wrap(Wrap { trim: false }),
            areas[1],
        );
    }

    let header = Row::new(vec![
        Cell::from("Component"),
        Cell::from("/frame"),
        Cell::from("Build/f"),
        Cell::from("Measure/f"),
        Cell::from("Record/f"),
        Cell::from("Input/f"),
        Cell::from("%"),
    ])
    .style(
        Style::default()
            .add_modifier(Modifier::BOLD)
            .fg(Color::Gray),
    );

    let per_frame = |value: u64| format_ms((value as f64 / frames) as u64);
    let table_rows = rows.iter().take(options.top.max(1)).map(|row| {
        let agg = row.stats;
        let share = if phase_total > 0 {
            state.sort.value(agg) as f64 / phase_total as f64
        } else {
            0.0
        };
        let name = if let Some(id) = row.id {
            format!(
                "#{id} · {}",
                row.name
                    .rsplit_once(" / ")
                    .map_or(row.name, |(parents, _)| parents
                        .rsplit(" / ")
                        .next()
                        .unwrap_or(parents))
            )
        } else {
            row.name.to_owned()
        };
        Row::new(vec![
            Cell::from(name),
            Cell::from(format!("{:.1}", agg.count as f64 / frames)),
            Cell::from(per_frame(agg.build)),
            Cell::from(per_frame(agg.measure)),
            Cell::from(per_frame(agg.record)),
            Cell::from(per_frame(agg.input)),
            Cell::from(format!("{:.0}%", share * 100.0)),
        ])
    });

    let widths = [
        Constraint::Min(16),
        Constraint::Length(8),
        Constraint::Length(10),
        Constraint::Length(11),
        Constraint::Length(10),
        Constraint::Length(9),
        Constraint::Length(6),
    ];
    let label = state.detail.as_deref().unwrap_or("components");
    let total = if state.sort == SortKey::Count {
        format!("{:.1}/frame", phase_total as f64 / frames)
    } else {
        format!("{}/frame", per_frame(phase_total))
    };
    let title = format!("{label} · self {} ({total})", state.sort.label());
    let table = Table::new(table_rows, widths)
        .header(header)
        .block(Block::default().borders(Borders::ALL).title(title))
        .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED))
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, table_area, &mut table_state);
    state.table = table_state;
}

fn draw_footer(frame: &mut Frame, area: Rect, state: &WatchState) {
    let text = format!(
        "[s]ort: {}   [↑/↓] scroll   {}   [space] {} recording   [r]eset   [q]uit",
        state.sort.label(),
        if state.detail.is_some() {
            "[Esc] back"
        } else {
            "[Enter] instances"
        },
        if state.recording { "stop" } else { "start" },
    );
    frame.render_widget(
        Paragraph::new(text)
            .alignment(Alignment::Left)
            .style(Style::default().fg(Color::DarkGray)),
        area,
    );
}

fn format_ms(ns: u64) -> String {
    let ms = ns as f64 / 1_000_000.0;
    if ms >= 1.0 {
        format!("{ms:.2} ms")
    } else {
        format!("{:.0} µs", ns as f64 / 1_000.0)
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use interprocess::local_socket::prelude::*;

    use super::*;

    fn options() -> WatchOptions {
        WatchOptions {
            refresh: Duration::from_millis(250),
            top: 15,
            window: 120,
            min_count: 1,
        }
    }

    fn frame_line(index: u64, root_build: u64, child_build: u64) -> String {
        serde_json::json!({
            "type": "frame",
            "frame": index,
            "build_mode": "skip_no_invalidation",
            "redraw_reasons": ["runtime_invalidation"],
            "frame_total_ns": 5_000_000u64,
            "build_tree_time_ns": 1_000_000u64,
            "components": [{
                "id": "1",
                "fn_name": "root",
                "self_phases": { "build_ns": root_build },
                "children": [{
                    "id": "2",
                    "fn_name": "child",
                    "self_phases": { "build_ns": child_build },
                    "children": []
                }]
            }]
        })
        .to_string()
    }

    fn endpoint(directory: &tempfile::TempDir) -> String {
        #[cfg(windows)]
        {
            directory
                .path()
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .into()
        }
        #[cfg(unix)]
        {
            directory
                .path()
                .join("profiler.sock")
                .to_str()
                .unwrap()
                .into()
        }
    }

    fn listening_state() -> (WatchState, LocalSocketStream, tempfile::TempDir) {
        let directory = tempfile::tempdir().unwrap();
        let raw = endpoint(&directory);
        let listener = bind_ipc_listener(&raw).unwrap();
        let client = LocalSocketStream::connect(ipc_listener_name(&raw).unwrap()).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let events = spawn_reader(listener, Arc::clone(&stop)).unwrap();
        let (_logs_tx, logs_rx) = std::sync::mpsc::channel();
        let mut state = WatchState::new(events, logs_rx, stop, &options());
        state.recording = true;
        (state, client, directory)
    }

    fn pump(state: &mut WatchState, options: &WatchOptions, iterations: usize) {
        for _ in 0..iterations {
            poll_stream(state, options.window).unwrap();
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn aggregates_streamed_frames_over_ipc() {
        let (mut state, mut client, _directory) = listening_state();
        let options = options();

        client
            .write_all(format!("{}\n", frame_line(1, 1_000_000, 400_000)).as_bytes())
            .unwrap();
        client.flush().unwrap();
        pump(&mut state, &options, 100);

        assert_eq!(state.frames, 1);
        let root = &state.totals.get("root").expect("root stats").own;
        assert_eq!(root.count, 1);
        assert_eq!(root.build, 1_000_000);
        assert_eq!(
            state.totals.get("child").expect("child stats").own.build,
            400_000
        );

        client
            .write_all(format!("{}\n", frame_line(2, 2_000_000, 500_000)).as_bytes())
            .unwrap();
        client.flush().unwrap();
        pump(&mut state, &options, 100);

        assert_eq!(state.frames, 2);
        assert_eq!(
            state.totals.get("root").expect("root stats").own.build,
            3_000_000
        );
        assert_eq!(state.samples.len(), 2);
    }

    #[test]
    fn prefers_scope_self_time_and_keeps_same_named_instances_separate() {
        let mut record: serde_json::Value = serde_json::from_str(&frame_line(1, 100, 70)).unwrap();
        let root = &mut record["components"][0];
        root["fn_name"] = "boxed".into();
        root["phases"]["measure_ns"] = 220.into();
        root["self_phases"] = serde_json::json!({"build_ns": 100, "measure_ns": 20});
        root["children"][0]["fn_name"] = "boxed".into();
        root["children"][0]["self_phases"] = serde_json::json!({"build_ns": 70});
        let (mut state, _client, _directory) = listening_state();
        let options = options();
        state.ingest(
            parse_json_line(&record.to_string()).unwrap(),
            options.window,
        );

        let rows = component_rows(&state, &options);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].stats.build, rows[0].stats.measure), (170, 20));

        state.detail = Some("boxed".to_string());
        let rows = component_rows(&state, &options);
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].id, rows[0].name), (Some("1"), "boxed"));
        assert_eq!((rows[1].id, rows[1].name), (Some("2"), "boxed / boxed"));
    }

    #[test]
    fn renders_log_sgr_as_styles_not_escape_text() {
        let (mut state, _client, _directory) = listening_state();
        let (tx, rx) = channel();
        state.logs_rx = rx;
        tx.send("\x1b[0m\x1b[31;1mWARN\x1b[0m plain".to_string())
            .unwrap();
        state.drain_logs();
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(28, 6)).unwrap();
        terminal
            .draw(|frame| draw_logs(frame, frame.area(), &state))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let text = (1..11).map(|x| buffer[(x, 1)].symbol()).collect::<String>();
        assert_eq!(text, "WARN plain");
        assert_eq!(buffer[(1, 1)].fg, Color::Red);
        assert!(buffer[(1, 1)].modifier.contains(Modifier::BOLD));
        assert_ne!(buffer[(6, 1)].fg, Color::Red);
        assert!(!buffer[(6, 1)].modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn waits_for_complete_lines() {
        let (mut state, mut client, _directory) = listening_state();
        let options = options();

        client.write_all(frame_line(1, 100, 50).as_bytes()).unwrap();
        client.flush().unwrap();
        pump(&mut state, &options, 30);
        assert_eq!(state.frames, 0, "a chunk without a newline is incomplete");

        client.write_all(b"\n").unwrap();
        client.flush().unwrap();
        pump(&mut state, &options, 100);
        assert_eq!(state.frames, 1);
    }

    #[test]
    fn renders_waiting_and_recorded_frame_summaries() {
        let options = options();
        let directory = tempfile::tempdir().unwrap();
        let listener = bind_ipc_listener(&endpoint(&directory)).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let events = spawn_reader(listener, Arc::clone(&stop)).unwrap();
        let (_logs_tx, logs_rx) = std::sync::mpsc::channel();
        let mut state = WatchState::new(events, logs_rx, stop, &options);
        state.recording = true;

        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        // No client connected yet: the view shows the listening hint.
        terminal
            .draw(|frame| draw(frame, &mut state, &options))
            .unwrap();
        assert_eq!(terminal.backend().buffer()[(0, 1)].symbol(), "w");

        let event: TraceEvent = parse_json_line(&frame_line(1, 1_000_000, 400_000)).unwrap();
        state.ingest(event, options.window);
        state.sort = state.sort.next();
        terminal
            .draw(|frame| draw(frame, &mut state, &options))
            .unwrap();
        assert_eq!(terminal.backend().buffer()[(0, 1)].symbol(), "f");
    }
}
