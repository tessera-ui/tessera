//! Live per-component profiling by phase.
use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read, Write},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::Duration,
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
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph, Row, Sparkline, Table, TableState, Wrap},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{RenderBatchKind, TraceEvent, parse_json_line};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SortKey {
    Total,
    Build,
    Measure,
    Record,
    Input,
}

impl SortKey {
    const COLUMNS: [Self; 5] = [
        Self::Total,
        Self::Build,
        Self::Measure,
        Self::Record,
        Self::Input,
    ];

    fn next(self) -> Self {
        match self {
            SortKey::Total => SortKey::Build,
            SortKey::Build => SortKey::Measure,
            SortKey::Measure => SortKey::Record,
            SortKey::Record => SortKey::Input,
            SortKey::Input => SortKey::Total,
        }
    }

    fn label(self) -> &'static str {
        match self {
            SortKey::Total => "Total",
            SortKey::Build => "Build",
            SortKey::Measure => "Measure",
            SortKey::Record => "Record",
            SortKey::Input => "Input",
        }
    }

    fn value(self, agg: &Agg) -> u64 {
        match self {
            SortKey::Total => agg.total(),
            SortKey::Build => agg.build,
            SortKey::Measure => agg.measure,
            SortKey::Record => agg.record,
            SortKey::Input => agg.input,
        }
    }
}

#[derive(Default, Clone, Copy)]
struct Agg {
    build: u64,
    measure: u64,
    record: u64,
    input: u64,
}

impl Agg {
    fn total(self) -> u64 {
        self.build + self.measure + self.record + self.input
    }

    fn add(&mut self, other: &Agg) {
        self.build += other.build;
        self.measure += other.measure;
        self.record += other.record;
        self.input += other.input;
    }
}

#[derive(Default)]
struct ComponentTotals {
    own: Agg,
    instances: HashMap<InstanceKey, Agg>,
}

type InstanceKey = (String, Option<(String, u32)>);

#[derive(Default)]
struct BatchTotals {
    cpu_ns: u64,
    batches: u64,
    commands: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DevOutput {
    Line(String),
    // A carriage-return update replaces the transient row; empty clears it.
    Progress(String),
}

struct WatchState {
    events: StreamReader,
    connected: bool,
    buffer: Vec<u8>,
    logs: VecDeque<Line<'static>>,
    progress: Option<Line<'static>>,
    logs_rx: Receiver<DevOutput>,
    stop: Arc<AtomicBool>,
    recording: bool,
    sort: SortKey,
    table: TableState,
    drawing: bool,
    draw_table: TableState,
    clipboard: Option<arboard::Clipboard>,
    clipboard_status: Option<&'static str>,
    totals: HashMap<String, ComponentTotals>,
    detail: Option<String>,
    frames: u64,
    phases: Agg,
    draw_ns: u64,
    draw_frames: u64,
    render_batches: HashMap<(String, RenderBatchKind), BatchTotals>,
    recent_totals: VecDeque<u64>,
    cache_hits: u64,
    cache_misses: u64,
}

impl WatchState {
    fn new(events: StreamReader, logs_rx: Receiver<DevOutput>, stop: Arc<AtomicBool>) -> Self {
        Self {
            events,
            connected: false,
            buffer: Vec::new(),
            logs: VecDeque::new(),
            progress: None,
            logs_rx,
            stop,
            recording: false,
            sort: SortKey::Total,
            table: TableState::default(),
            drawing: false,
            draw_table: TableState::default(),
            clipboard: None,
            clipboard_status: None,
            totals: HashMap::new(),
            detail: None,
            frames: 0,
            phases: Agg::default(),
            draw_ns: 0,
            draw_frames: 0,
            render_batches: HashMap::new(),
            recent_totals: VecDeque::new(),
            cache_hits: 0,
            cache_misses: 0,
        }
    }

    fn drain_logs(&mut self) {
        while let Ok(event) = self.logs_rx.try_recv() {
            match event {
                DevOutput::Line(line) => {
                    self.progress = None;
                    if let Ok(text) = line.into_text() {
                        for line in text.lines {
                            if self.logs.len() >= 200 {
                                self.logs.pop_front();
                            }
                            self.logs.push_back(line);
                        }
                    }
                }
                DevOutput::Progress(line) if line.is_empty() => self.progress = None,
                DevOutput::Progress(line) => {
                    self.progress = line
                        .into_text()
                        .ok()
                        .and_then(|text| text.lines.into_iter().next());
                }
            }
        }
    }

    fn clear_interval(&mut self) {
        self.totals.clear();
        self.detail = None;
        self.frames = 0;
        self.phases = Agg::default();
        self.draw_ns = 0;
        self.draw_frames = 0;
        self.render_batches.clear();
        self.recent_totals.clear();
        self.cache_hits = 0;
        self.cache_misses = 0;
        self.table = TableState::default();
        self.draw_table = TableState::default();
        self.clipboard_status = None;
    }

    fn ingest(&mut self, event: TraceEvent) {
        if self.recording
            && let TraceEvent::Frame(frame) = event
        {
            let mut phases = Agg::default();
            for component in &frame.components {
                accumulate_frame_component(component, &mut self.totals, &mut phases);
            }
            self.phases.add(&phases);
            if let Some(draw) = frame.render_time_ns {
                self.draw_ns += draw;
                self.draw_frames += 1;
            }
            if self.recent_totals.len() == 120 {
                self.recent_totals.pop_front();
            }
            self.recent_totals
                .push_back(phases.total() + frame.render_time_ns.unwrap_or(0));
            for batch in frame.render_batches {
                let stats = self
                    .render_batches
                    .entry((batch.command, batch.kind))
                    .or_default();
                stats.cpu_ns += batch.cpu_ns;
                stats.batches += batch.batches;
                stats.commands += batch.commands;
            }
            if let Some(layout) = &frame.layout_diagnostics {
                self.cache_hits += layout.cache_hits_direct + layout.cache_hits_boundary;
                self.cache_misses += layout.cache_miss_no_entry
                    + layout.cache_miss_constraint
                    + layout.cache_miss_dirty_self
                    + layout.cache_miss_child_size;
            }
            self.frames += 1;
        }
    }

    fn per_frame(&self, ns: u64) -> String {
        format_ms(ns / self.frames.max(1))
    }

    fn active_table(&mut self) -> &mut TableState {
        if self.drawing {
            &mut self.draw_table
        } else {
            &mut self.table
        }
    }

    fn copy_location(&mut self) {
        let location = if self.drawing {
            render_batch_rows(self)
                .get(self.draw_table.selected().unwrap_or(0))
                .map(|((name, _), _)| name.clone())
        } else {
            component_rows(self)
                .get(self.table.selected().unwrap_or(0))
                .and_then(ComponentRow::location)
        };
        if location.is_some() && self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard_status = Some(match location {
            Some(location) => {
                if self
                    .clipboard
                    .as_mut()
                    .is_some_and(|clipboard| clipboard.set_text(location).is_ok())
                {
                    "Copied path"
                } else {
                    "Clipboard unavailable"
                }
            }
            None => "No source path for this row",
        });
    }
}

fn accumulate_frame_component(
    component: &super::ComponentRecord,
    totals: &mut HashMap<String, ComponentTotals>,
    frame: &mut Agg,
) {
    let name = component.fn_name.as_deref().unwrap_or("<unknown>");
    let p = &component.self_phases;
    let sample = Agg {
        build: p.build_ns.unwrap_or(0),
        measure: p.measure_ns.unwrap_or(0),
        record: p.record_ns.unwrap_or(0),
        input: p.input_ns.unwrap_or(0),
    };
    frame.add(&sample);
    let group = totals
        .entry(component.source.as_deref().unwrap_or(name).to_owned())
        .or_default();
    group.own.add(&sample);
    group
        .instances
        .entry((component.id.clone(), component.callsite.clone()))
        .or_default()
        .add(&sample);
    for child in &component.children {
        accumulate_frame_component(child, totals, frame);
    }
}

/// Runs the live view on a local IPC listener, consuming profiler records from
/// the app. Dev-server build/startup logs stream to the console until the app
/// connects, then the interactive view takes over the terminal.
pub fn run_view(
    listener: Listener,
    logs_rx: Receiver<DevOutput>,
    stop: Arc<AtomicBool>,
) -> Result<()> {
    let events = spawn_reader(listener, Arc::clone(&stop))?;
    let mut state = WatchState::new(events, logs_rx, stop);

    if !wait_for_connection(&mut state)? {
        return Ok(());
    }

    let mut terminal = setup_terminal().context("failed to initialize terminal")?;
    // The guard restores the terminal on early return or panic unwinding.
    let _guard = TerminalGuard;
    run_loop(&mut terminal, &mut state)
}

/// Streams dev-server logs to the console until the app connects over IPC.
///
/// Returns `false` when the run was stopped before the app ever connected.
fn wait_for_connection(state: &mut WatchState) -> Result<bool> {
    let mut progress = false;
    let stdout = io::stdout();
    while !state.connected {
        {
            let mut out = stdout.lock();
            while let Ok(event) = state.logs_rx.try_recv() {
                write_startup_output(&mut out, &mut progress, event)?;
            }
        }
        if state.stop.load(Ordering::Relaxed) {
            break;
        }
        poll_stream(state);
        if !state.connected {
            thread::sleep(Duration::from_millis(50));
        }
    }
    if progress {
        write_startup_output(
            &mut stdout.lock(),
            &mut progress,
            DevOutput::Progress(String::new()),
        )?;
    }
    Ok(state.connected)
}

fn write_startup_output(
    out: &mut impl Write,
    progress: &mut bool,
    event: DevOutput,
) -> io::Result<()> {
    if *progress {
        out.write_all(b"\r\x1b[K")?;
    }
    *progress = false;
    match event {
        DevOutput::Line(line) => writeln!(out, "{line}"),
        DevOutput::Progress(line) => {
            *progress = !line.is_empty();
            out.write_all(line.as_bytes())?;
            out.flush()
        }
    }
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
) -> Result<()> {
    loop {
        state.drain_logs();
        if state.stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        terminal.draw(|frame| draw(frame, state))?;

        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    state.clipboard_status = None;
                    match key.code {
                        KeyCode::Tab => state.drawing = !state.drawing,
                        KeyCode::Esc if !state.drawing && state.detail.is_some() => {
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
                        KeyCode::Char('c') => state.copy_location(),
                        KeyCode::Char('s') if !state.drawing => {
                            state.sort = state.sort.next();
                            state.table.select(Some(0));
                        }
                        KeyCode::Enter if !state.drawing && state.detail.is_none() => {
                            let selected = state.table.selected().unwrap_or(0);
                            if let Some(row) = component_rows(state).get(selected) {
                                state.detail = Some(row.name.to_owned());
                                state.table.select(Some(0));
                            }
                        }
                        KeyCode::Char('r') => state.clear_interval(),
                        KeyCode::Char(' ') => {
                            if !state.recording {
                                state.clear_interval();
                            }
                            state.recording = !state.recording;
                        }
                        KeyCode::Down | KeyCode::Char('j') => scroll(state, 1),
                        KeyCode::Up | KeyCode::Char('k') => scroll(state, -1),
                        KeyCode::PageDown => scroll(state, 10),
                        KeyCode::PageUp => scroll(state, -10),
                        KeyCode::Home => state.active_table().select(Some(0)),
                        KeyCode::End => state.active_table().select(Some(usize::MAX)),
                        _ => {}
                    }
                }
                Event::Resize(_, _) => {}
                _ => {}
            }
        }

        poll_stream(state);
    }
}

fn scroll(state: &mut WatchState, delta: i32) {
    let len = match (state.drawing, &state.detail) {
        (true, _) => state.render_batches.len(),
        (false, Some(name)) => state
            .totals
            .get(name)
            .map_or(0, |group| group.instances.len()),
        (false, None) => state.totals.len(),
    };
    if len == 0 {
        return;
    }
    let table = state.active_table();
    let current = table.selected().unwrap_or(0).min(len - 1) as i32;
    let next = (current + delta).clamp(0, len as i32 - 1);
    table.select(Some(next as usize));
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

fn poll_stream(state: &mut WatchState) {
    while let Ok(event) = state.events.events.try_recv() {
        match event {
            StreamEvent::Connected => {
                state.connected = true;
                state.buffer.clear();
            }
            StreamEvent::Bytes(bytes) => {
                state.connected = true;
                state.buffer.extend_from_slice(&bytes);
            }
            StreamEvent::Disconnected => {
                state.connected = false;
                state.buffer.clear();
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
            state.ingest(event);
        }
    }
}

fn setup_terminal() -> Result<Terminal<CrosstermBackend<std::io::Stdout>>> {
    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    Ok(Terminal::new(backend)?)
}

fn draw(frame: &mut Frame, state: &mut WatchState) {
    let log_height = if state.logs.is_empty() && state.progress.is_none() {
        0
    } else {
        6
    };
    let chunks = Layout::vertical([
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
    if state.drawing {
        draw_render_batches(frame, chunks[3], state);
    } else {
        draw_components(frame, chunks[3], state);
    }
    if log_height > 0 {
        draw_logs(frame, chunks[4], state);
    }
    draw_footer(frame, chunks[5], state);
}

fn draw_logs(frame: &mut Frame, area: Rect, state: &WatchState) {
    let lines: Vec<Line> = state
        .logs
        .iter()
        .chain(state.progress.iter())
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
    let (mode, mode_style) = if !state.connected {
        ("waiting", Style::default().fg(Color::Yellow))
    } else if state.recording {
        ("recording", Style::default().fg(Color::Green))
    } else {
        ("stopped", Style::default().fg(Color::Yellow))
    };
    let line = Line::from(vec![
        Span::styled(
            "Tessera profiler ",
            Style::default().add_modifier(Modifier::BOLD),
        ),
        Span::styled(format!("[{mode}]"), mode_style),
        Span::raw(format!("  {} frames", state.frames)),
    ]);
    frame.render_widget(Paragraph::new(line), area);
}

fn draw_frame_summary(frame: &mut Frame, area: Rect, state: &WatchState) {
    if state.frames == 0 {
        let text = if !state.connected {
            "Waiting for the app to connect"
        } else if state.recording {
            "Waiting for the first frame…"
        } else {
            "Press [space] to start recording"
        };
        frame.render_widget(
            Paragraph::new(text).style(Style::default().fg(Color::Yellow)),
            area,
        );
        return;
    }

    let averages = SortKey::COLUMNS.map(|key| {
        format!(
            "{} {}",
            key.label(),
            state.per_frame(key.value(&state.phases))
        )
    });
    let lookups = state.cache_hits + state.cache_misses;
    let hit_rate = if lookups > 0 {
        format!("{:.0}%", 100.0 * state.cache_hits as f64 / lookups as f64)
    } else {
        "—".to_owned()
    };
    let draw = if state.draw_frames > 0 {
        format_ms(state.draw_ns / state.draw_frames)
    } else {
        "—".to_owned()
    };
    let lines = vec![
        Line::from(format!("Draw {draw}/frame  |  Layout cache hit {hit_rate}")),
        Line::from(format!("Component self avg/frame  {}", averages.join("  "))),
    ];
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_sparkline(frame: &mut Frame, area: Rect, state: &WatchState) {
    let start = state
        .recent_totals
        .len()
        .saturating_sub(area.width.saturating_sub(2) as usize);
    let data: Vec<u64> = state.recent_totals.iter().skip(start).copied().collect();
    let sparkline = Sparkline::default()
        .block(
            Block::default()
                .borders(Borders::ALL)
                .title("Component self + Draw by frame"),
        )
        .data(&data)
        .style(Style::default().fg(Color::Cyan));
    frame.render_widget(sparkline, area);
}

struct ComponentRow<'a> {
    name: &'a str,
    instance: Option<&'a InstanceKey>,
    stats: &'a Agg,
}

impl ComponentRow<'_> {
    fn location(&self) -> Option<String> {
        match self.instance {
            Some((_, callsite)) => callsite
                .as_ref()
                .map(|(file, line)| format!("{file}:{line}")),
            None => self.name.contains("::").then(|| self.name.to_owned()),
        }
    }
}

fn component_rows(state: &WatchState) -> Vec<ComponentRow<'_>> {
    let mut rows: Vec<_> = if let Some(name) = &state.detail {
        state
            .totals
            .get(name)
            .into_iter()
            .flat_map(|group| &group.instances)
            .map(|(instance, stats)| ComponentRow {
                name,
                instance: Some(instance),
                stats,
            })
            .collect()
    } else {
        state
            .totals
            .iter()
            .map(|(name, group)| ComponentRow {
                name,
                instance: None,
                stats: &group.own,
            })
            .collect()
    };
    rows.sort_by(|a, b| {
        state
            .sort
            .value(b.stats)
            .cmp(&state.sort.value(a.stats))
            .then_with(|| a.name.cmp(b.name))
            .then_with(|| a.instance.cmp(&b.instance))
    });
    rows
}

fn draw_components(frame: &mut Frame, area: Rect, state: &mut WatchState) {
    let mut table_state = state.table.clone();
    let rows = component_rows(state);
    let selected = state
        .table
        .selected()
        .unwrap_or(0)
        .min(rows.len().saturating_sub(1));
    table_state.select((!rows.is_empty()).then_some(selected));

    let columns = SortKey::COLUMNS.map(|key| {
        let label = key.label();
        if key == state.sort {
            format!("{label} ↓")
        } else {
            label.to_owned()
        }
    });
    let name_heading = if state.detail.is_some() {
        "Call site"
    } else {
        "Component"
    };
    let header = Row::new(std::iter::once(name_heading.to_owned()).chain(columns)).style(
        Style::default()
            .add_modifier(Modifier::BOLD)
            .fg(Color::Gray),
    );

    let name_width = area.width.saturating_sub(2 + 2 + 5 * 11) as usize;
    let table_rows = rows.iter().map(|row| {
        let callsite = row
            .instance
            .is_some()
            .then(|| row.location().unwrap_or_else(|| "—".to_owned()));
        let name = tail_fit(callsite.as_deref().unwrap_or(row.name), name_width);
        let times = SortKey::COLUMNS.map(|key| state.per_frame(key.value(row.stats)));
        Row::new(std::iter::once(name).chain(times))
    });

    let widths = [
        Constraint::Min(16),
        Constraint::Length(10),
        Constraint::Length(10),
        Constraint::Length(10),
        Constraint::Length(10),
        Constraint::Length(10),
    ];
    let title = state.detail.as_ref().map_or_else(
        || "Components · self avg/frame".to_owned(),
        |name| {
            format!(
                "{} instances · self avg/frame",
                name.rsplit("::").next().unwrap_or(name)
            )
        },
    );
    let table = Table::new(table_rows, widths)
        .header(header)
        .block(Block::default().borders(Borders::ALL).title(title))
        .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED))
        .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, area, &mut table_state);
    state.table = table_state;
}

fn draw_footer(frame: &mut Frame, area: Rect, state: &WatchState) {
    if let Some(status) = state.clipboard_status {
        frame.render_widget(Paragraph::new(status), area);
        return;
    }
    let text = format!(
        "[Tab] {}  [c] copy  [↑/↓] scroll  {}[space] {} recording  [r]eset  [q]uit",
        if state.drawing { "components" } else { "draw" },
        if state.drawing {
            ""
        } else if state.detail.is_some() {
            "[s] sort   [Esc] back   "
        } else {
            "[s] sort   [Enter] instances   "
        },
        if state.recording { "stop" } else { "start" },
    );
    frame.render_widget(
        Paragraph::new(text).style(Style::default().fg(Color::DarkGray)),
        area,
    );
}

fn render_batch_rows(state: &WatchState) -> Vec<(&(String, RenderBatchKind), &BatchTotals)> {
    let mut batches: Vec<_> = state.render_batches.iter().collect();
    batches.sort_unstable_by(|(name_a, stats_a), (name_b, stats_b)| {
        stats_b
            .cpu_ns
            .cmp(&stats_a.cpu_ns)
            .then_with(|| name_a.cmp(name_b))
    });
    batches
}

fn draw_render_batches(frame: &mut Frame, area: Rect, state: &mut WatchState) {
    let batches = render_batch_rows(state);
    let selected = state
        .draw_table
        .selected()
        .unwrap_or(0)
        .min(batches.len().saturating_sub(1));
    let mut table_state = state.draw_table.clone();
    table_state.select((!batches.is_empty()).then_some(selected));
    let mut table_area = area;
    if let Some(((command, _), _)) = batches.get(selected).filter(|_| area.height >= 6) {
        let areas = Layout::vertical([Constraint::Min(4), Constraint::Length(2)]).split(area);
        table_area = areas[0];
        frame.render_widget(
            Paragraph::new(command.as_str()).wrap(Wrap { trim: false }),
            areas[1],
        );
    }
    let frames = state.frames.max(1) as f64;
    let name_width = table_area.width.saturating_sub(2 + 2 + 7 + 10 + 9 + 9 + 4) as usize;
    let rows = batches.into_iter().map(|((command, kind), stats)| {
        let kind = match kind {
            RenderBatchKind::Draw => "Draw",
            RenderBatchKind::Compute => "Compute",
        };
        Row::new([
            tail_fit(command, name_width),
            kind.to_owned(),
            state.per_frame(stats.cpu_ns),
            format!("{:.1}", stats.batches as f64 / frames),
            format!("{:.1}", stats.commands as f64 / frames),
        ])
    });
    let title = if state.render_batches.is_empty() && state.frames > 0 {
        "Render commands · no batch samples"
    } else {
        "Render commands · CPU encoding avg/frame"
    };
    let table = Table::new(
        rows,
        [
            Constraint::Min(14),
            Constraint::Length(7),
            Constraint::Length(10),
            Constraint::Length(9),
            Constraint::Length(9),
        ],
    )
    .header(
        Row::new(["Command type", "Kind", "CPU ↓", "Batches", "Commands"]).style(
            Style::default()
                .add_modifier(Modifier::BOLD)
                .fg(Color::Gray),
        ),
    )
    .block(Block::default().borders(Borders::ALL).title(title))
    .row_highlight_style(Style::default().add_modifier(Modifier::REVERSED))
    .highlight_symbol("▶ ");
    frame.render_stateful_widget(table, table_area, &mut table_state);
    state.draw_table = table_state;
}

fn tail_fit(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.to_owned();
    }
    let ellipsis = "...";
    if width <= ellipsis.len() {
        return ellipsis[..width].to_owned();
    }
    let mut remaining = width - ellipsis.len();
    let mut start = text.len();
    for (index, ch) in text.char_indices().rev() {
        let Some(next) = remaining.checked_sub(ch.width().unwrap_or_default()) else {
            break;
        };
        remaining = next;
        start = index;
    }
    format!("{ellipsis}{}", &text[start..])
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
        let mut state = WatchState::new(events, logs_rx, stop);
        state.recording = true;
        (state, client, directory)
    }

    fn pump(state: &mut WatchState, iterations: usize) {
        for _ in 0..iterations {
            poll_stream(state);
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn aggregates_streamed_frames_over_ipc() {
        let (mut state, mut client, _directory) = listening_state();
        client
            .write_all(format!("{}\n", frame_line(1, 1_000_000, 400_000)).as_bytes())
            .unwrap();
        client.flush().unwrap();
        pump(&mut state, 100);

        assert_eq!(state.frames, 1);
        let root = &state.totals.get("root").expect("root stats").own;
        assert_eq!(root.build, 1_000_000);
        assert_eq!(
            state.totals.get("child").expect("child stats").own.build,
            400_000
        );

        client
            .write_all(format!("{}\n", frame_line(2, 2_000_000, 500_000)).as_bytes())
            .unwrap();
        client.flush().unwrap();
        pump(&mut state, 100);

        assert_eq!(state.frames, 2);
        assert_eq!(
            state.totals.get("root").expect("root stats").own.build,
            3_000_000
        );
    }

    #[test]
    fn prefers_scope_self_time_and_keeps_same_named_instances_separate() {
        let mut record: serde_json::Value = serde_json::from_str(&frame_line(1, 100, 70)).unwrap();
        let root = &mut record["components"][0];
        root["fn_name"] = "boxed".into();
        root["source"] = "example::layout::boxed".into();
        root["callsite"] = serde_json::json!(["src/root.rs", 12]);
        root["phases"]["measure_ns"] = 220.into();
        root["self_phases"] = serde_json::json!({"build_ns": 100, "measure_ns": 20});
        root["children"][0]["fn_name"] = "boxed".into();
        root["children"][0]["source"] = "example::layout::boxed".into();
        root["children"][0]["callsite"] = serde_json::json!(["src/panel.rs", 47]);
        root["children"][0]["self_phases"] = serde_json::json!({"build_ns": 70});
        let (mut state, _client, _directory) = listening_state();
        state.ingest(parse_json_line(&record.to_string()).unwrap());

        let rows = component_rows(&state);
        assert_eq!(rows.len(), 1);
        assert_eq!((rows[0].stats.build, rows[0].stats.measure), (170, 20));

        state.detail = Some("example::layout::boxed".to_string());
        let rows = component_rows(&state);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].location().as_deref(), Some("src/root.rs:12"));
        assert_eq!(rows[1].location().as_deref(), Some("src/panel.rs:47"));
        state.table.select(Some(1));
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(100, 22)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let screen = screen_text(&terminal);
        assert!(screen.contains("Call site"));
        assert!(screen.contains("src/root.rs:12"));
        assert!(screen.contains("src/panel.rs:47"));
        assert!(!screen.contains("Path:"));
    }

    #[test]
    fn renders_log_sgr_as_styles_not_escape_text() {
        let (mut state, _client, _directory) = listening_state();
        let (tx, rx) = channel();
        state.logs_rx = rx;
        tx.send(DevOutput::Line(
            "\x1b[0m\x1b[31;1mWARN\x1b[0m plain".to_string(),
        ))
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
    fn progress_replaces_one_transient_row_without_filling_the_log() {
        let (mut state, _stream, _directory) = listening_state();
        let (tx, rx) = channel();
        state.logs_rx = rx;
        tx.send(DevOutput::Line("Compiling app".into())).unwrap();
        tx.send(DevOutput::Progress("Building 1/3".into())).unwrap();
        tx.send(DevOutput::Progress("Building 2/3".into())).unwrap();
        state.drain_logs();
        assert_eq!(state.logs.len(), 1);
        assert_eq!(state.progress.as_ref().unwrap().to_string(), "Building 2/3");

        tx.send(DevOutput::Progress(String::new())).unwrap();
        state.drain_logs();
        assert!(state.progress.is_none());
        assert_eq!(state.logs.len(), 1);
    }

    #[test]
    fn waits_for_complete_lines() {
        let (mut state, mut client, _directory) = listening_state();
        client.write_all(frame_line(1, 100, 50).as_bytes()).unwrap();
        client.flush().unwrap();
        pump(&mut state, 30);
        assert_eq!(state.frames, 0, "a chunk without a newline is incomplete");

        client.write_all(b"\n").unwrap();
        client.flush().unwrap();
        pump(&mut state, 100);
        assert_eq!(state.frames, 1);
    }

    fn screen_text(terminal: &Terminal<ratatui::backend::TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        buffer.content.iter().map(|cell| cell.symbol()).collect()
    }

    #[test]
    fn summary_and_rows_use_interval_self_time_and_weighted_cache_hits() {
        let (mut state, _client, _directory) = listening_state();
        for (index, build, measure, hits, misses) in [
            (1, 2_000_000, 4_000_000, 4, 0),
            (2, 4_000_000, 8_000_000, 0, 1),
        ] {
            let mut frame: serde_json::Value =
                serde_json::from_str(&frame_line(index, build, 0)).unwrap();
            frame["render_time_ns"] = (index * 2_000_000).into();
            frame["render_batches"] = serde_json::json!([{
                "command": "example::a_long_module_path_for_rendering::commands::TextCommand",
                "kind": "draw", "cpu_ns": index * 1_000_000, "batches": 1, "commands": 2,
            }]);
            frame["components"][0]["children"][0]["self_phases"]["measure_ns"] = measure.into();
            frame["layout_diagnostics"] = serde_json::json!({
                "dirty_nodes_param": 0, "dirty_nodes_structural": 0, "dirty_nodes_with_ancestors": 0,
                "dirty_expand_ns": 0, "measure_node_calls": hits + misses,
                "cache_hits_direct": hits, "cache_hits_boundary": 0, "cache_miss_no_entry": misses,
                "cache_miss_constraint": 0, "cache_miss_dirty_self": 0, "cache_miss_child_size": 0,
                "cache_store_count": 0, "cache_drop_non_cacheable_count": 0,
            });
            state.ingest(parse_json_line(&frame.to_string()).unwrap());
        }
        assert_eq!(state.recent_totals, [8_000_000, 16_000_000]);
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(130, 16)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let text = screen_text(&terminal);
        assert!(text.contains("Total 9.00 ms  Build 3.00 ms  Measure 6.00 ms"));
        assert!(text.contains("Layout cache hit 80%"));
        assert!(text.contains("Draw 3.00 ms/frame"));
        assert!(text.contains("Total ↓"));
        assert!(text.find("▶ child").unwrap() < text.find("root").unwrap());

        state.sort = state.sort.next();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let text = screen_text(&terminal);
        assert!(text.contains("Build ↓"));
        assert!(text.find("▶ root").unwrap() < text.find("child").unwrap());

        state.drawing = true;
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 16)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let text = screen_text(&terminal);
        assert!(text.contains("Draw 3.00 ms/frame"));
        assert!(text.contains("Render commands · CPU encoding avg/frame"));
        let selected = text.find("▶ ...").unwrap();
        assert!(text[selected..].contains("TextCommand"));
        assert!(text.contains("1.50 ms"));
    }
}
