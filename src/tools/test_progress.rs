//! What `olang test` shows while it runs.
//!
//! - The block hooks: the interpreter says when a test block starts and
//!   ends (`block_started`, `block_finished`). In a file's own process
//!   they go to a file the parent reads as they come (`events_to_file`);
//!   in a run in one process, to the live line (`events_to_live`).
//!   Nothing listens otherwise.
//! - The live line (`Live`): one line at the foot of the terminal, drawn
//!   again in place about 16 times a second from a thread of its own: a
//!   spinner, a bar, the files done, the counts, the time and what is
//!   left, and a test running now. A failure is printed above it as its
//!   file ends (`Live::above`). Only on a terminal, and never under
//!   `NO_COLOR`, `TERM=dumb` or `CI` (`wanted`).

use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

// ---------------------------------------------------------------------
// The block hooks
// ---------------------------------------------------------------------

static LISTENING: AtomicBool = AtomicBool::new(false);
static SINK: Mutex<Option<Sink>> = Mutex::new(None);

enum Sink {
    /// A file's own process: one line an event, `s`/`p`/`f`, a tab, the
    /// block's name.
    File(std::fs::File),
    /// The run in this process: the live line's state.
    #[cfg(feature = "native")]
    Live(std::sync::Arc<Live>),
}

/// Send block starts and ends to `path`, appended a line at a time.
pub fn events_to_file(path: &Path) {
    if let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        *SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Sink::File(file));
        LISTENING.store(true, Ordering::Relaxed);
    }
}

/// Send block starts and ends to the live line.
#[cfg(feature = "native")]
pub fn events_to_live(live: std::sync::Arc<Live>) {
    *SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some(Sink::Live(live));
    LISTENING.store(true, Ordering::Relaxed);
}

/// Nobody listens any more.
pub fn events_off() {
    LISTENING.store(false, Ordering::Relaxed);
    *SINK.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// A test block starts.
#[inline]
pub fn block_started(name: &str) {
    if LISTENING.load(Ordering::Relaxed) {
        event('s', name);
    }
}

/// A test block ended, failed or not.
#[inline]
pub fn block_finished(name: &str, failed: bool) {
    if LISTENING.load(Ordering::Relaxed) {
        event(if failed { 'f' } else { 'p' }, name);
    }
}

fn event(kind: char, name: &str) {
    let mut sink = SINK.lock().unwrap_or_else(|e| e.into_inner());
    match sink.as_mut() {
        Some(Sink::File(file)) => {
            let name = name.replace(['\n', '\r', '\t'], " ");
            let _ = file.write_all(format!("{}\t{}\n", kind, name).as_bytes());
        }
        #[cfg(feature = "native")]
        Some(Sink::Live(live)) => {
            let live = live.clone();
            drop(sink);
            live.update(|state| {
                if let Some(slot) = state.running.first_mut() {
                    slot.event(kind, name);
                }
            });
        }
        None => {}
    }
}

/// One event a file's process wrote: `(kind, block name)`.
pub fn parse_event(line: &str) -> Option<(char, &str)> {
    let (kind, name) = line.split_once('\t')?;
    let kind = kind.chars().next()?;
    matches!(kind, 's' | 'p' | 'f').then_some((kind, name))
}

// ---------------------------------------------------------------------
// The live line
// ---------------------------------------------------------------------

/// Should this run draw the live line? Only on a terminal, and never
/// where a plain report is asked for or expected.
pub fn wanted() -> bool {
    use std::io::IsTerminal;
    let set = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    std::io::stdout().is_terminal()
        && !set("NO_COLOR")
        && !set("CI")
        && std::env::var("TERM").map_or(true, |t| t != "dumb")
}

/// A test running now, in one of the run's processes.
#[derive(Clone, Debug, Default)]
pub struct Slot {
    /// Which of the run's processes it is.
    pub id: usize,
    /// The file, as the run names it.
    pub file: String,
    /// The block running in it, and since when.
    pub test: Option<(String, crate::clock::Instant)>,
    /// Blocks that ended in this process, passed and failed.
    pub passed: usize,
    pub failed: usize,
    /// When the process started, and what it is expected to take (ms).
    pub started: Option<crate::clock::Instant>,
    pub expected_ms: Option<f64>,
}

impl Slot {
    pub fn new(id: usize, file: String, expected_ms: Option<f64>) -> Slot {
        Slot {
            id,
            file,
            started: Some(crate::clock::Instant::now()),
            expected_ms,
            ..Slot::default()
        }
    }

    pub fn event(&mut self, kind: char, name: &str) {
        match kind {
            's' => self.test = Some((name.to_string(), crate::clock::Instant::now())),
            'p' | 'f' => {
                if kind == 'p' {
                    self.passed += 1;
                } else {
                    self.failed += 1;
                }
                if self.test.as_ref().is_some_and(|(n, _)| n == name) {
                    self.test = None;
                }
            }
            _ => {}
        }
    }
}

/// What the line shows, kept by the run and read by the drawing thread.
#[derive(Debug, Default)]
pub struct State {
    pub files_total: usize,
    pub files_done: usize,
    /// The test blocks the files declare (that `--only` keeps).
    pub blocks_total: usize,
    /// Blocks of files that are done.
    pub passed: usize,
    pub failed: usize,
    pub running: Vec<Slot>,
    /// What the work not started yet is expected to take (ms), and what
    /// the whole run was expected to take; `None` when nothing is known.
    pub pending_ms: Option<f64>,
    pub total_ms: Option<f64>,
    /// What the work that is done took, by its estimates (for the bar).
    pub done_ms: f64,
    pub jobs: usize,
}

impl State {
    /// How far along the run is, 0 to 1: by the expected times when they
    /// are known, else by blocks.
    pub fn fraction(&self) -> f64 {
        if let Some(total) = self.total_ms.filter(|t| *t > 0.0) {
            let running: f64 = self
                .running
                .iter()
                .map(|s| match (s.started, s.expected_ms) {
                    (Some(at), Some(e)) => (at.elapsed().as_secs_f64() * 1000.0).min(e * 0.95),
                    _ => 0.0,
                })
                .sum();
            return ((self.done_ms + running) / total).clamp(0.0, 1.0);
        }
        if self.blocks_total == 0 {
            return 0.0;
        }
        let ended = self.passed_now() + self.failed_now();
        (ended as f64 / self.blocks_total as f64).clamp(0.0, 1.0)
    }

    /// What is left, when the run can tell.
    pub fn left(&self) -> Option<std::time::Duration> {
        let pending = self.pending_ms?;
        let mut longest = 0.0f64;
        let mut running = 0.0f64;
        for s in &self.running {
            let (Some(at), Some(e)) = (s.started, s.expected_ms) else {
                continue;
            };
            let rest = (e - at.elapsed().as_secs_f64() * 1000.0).max(0.0);
            running += rest;
            longest = longest.max(rest);
        }
        let jobs = self.jobs.max(1) as f64;
        let ms = ((pending + running) / jobs).max(longest);
        Some(std::time::Duration::from_millis(ms as u64))
    }

    /// The test to name: the one running longest.
    pub fn longest_running(&self) -> Option<(String, String)> {
        self.running
            .iter()
            .filter_map(|s| s.test.as_ref().map(|(name, at)| (s, name, at)))
            .min_by_key(|(_, _, at)| **at)
            .map(|(s, name, _)| (s.file.clone(), name.clone()))
    }

    pub fn passed_now(&self) -> usize {
        self.passed + self.running.iter().map(|s| s.passed).sum::<usize>()
    }

    pub fn failed_now(&self) -> usize {
        self.failed + self.running.iter().map(|s| s.failed).sum::<usize>()
    }
}

/// One frame of the line, everything it shows.
pub struct Frame<'a> {
    pub tick: u64,
    pub fraction: f64,
    pub files_done: usize,
    pub files_total: usize,
    pub passed: usize,
    pub failed: usize,
    pub elapsed: std::time::Duration,
    pub left: Option<std::time::Duration>,
    pub current: Option<(&'a str, &'a str)>,
    pub color: bool,
}

/// The spinner: three dots chasing round a braille cell's eight, one
/// step every other frame.
const SPINNER: [char; 8] = ['⠋', '⠙', '⠸', '⢰', '⣠', '⣄', '⡆', '⠇'];
/// The bar's last cell, by eighths.
const EIGHTHS: [char; 8] = [' ', '▏', '▎', '▍', '▌', '▋', '▊', '▉'];
const BAR_CELLS: usize = 20;

fn clock(d: std::time::Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// The bar for a fraction, `cells` wide, with eighths at its edge.
pub fn bar(fraction: f64, cells: usize) -> (String, String) {
    let eighths = (fraction.clamp(0.0, 1.0) * (cells * 8) as f64).round() as usize;
    let full = eighths / 8;
    let mut filled: String = "█".repeat(full);
    let mut track_cells = cells - full;
    if full < cells {
        let part = eighths % 8;
        if part > 0 {
            filled.push(EIGHTHS[part]);
            track_cells -= 1;
        }
    }
    (filled, "·".repeat(track_cells))
}

/// How many columns `text` takes in a terminal.
pub fn columns(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

/// `text` cut to `width` columns, an ellipsis marking the cut.
pub fn fit(text: &str, width: usize) -> String {
    if columns(text) <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if used + w > width - 1 {
            break;
        }
        out.push(c);
        used += w;
    }
    out.push('…');
    out
}

/// The line for a frame, at most `width` columns (what does not fit goes:
/// the test's name first, then what is left, then the bar).
pub fn layout(frame: &Frame, width: usize) -> String {
    let paint = |code: &str, text: &str| {
        if frame.color && !text.is_empty() {
            format!("\x1b[{}m{}\x1b[0m", code, text)
        } else {
            text.to_string()
        }
    };
    let spin = SPINNER[(frame.tick / 2) as usize % SPINNER.len()].to_string();
    let (filled, track) = bar(frame.fraction, BAR_CELLS);
    let files = format!("{}/{}", frame.files_done, frame.files_total);
    let passed = format!("{} passed", frame.passed);
    let failed = format!("{} failed", frame.failed);
    let elapsed = clock(frame.elapsed);
    let left = frame.left.map(|d| format!("~{} left", clock(d)));

    // (plain, painted) pieces, joined by two spaces
    let mut pieces: Vec<(String, String)> = Vec::new();
    pieces.push((spin.clone(), paint("36", &spin)));
    let with_bar = width >= 60;
    if with_bar {
        let plain = format!("{}{}", filled, track);
        pieces.push((
            plain,
            format!("{}{}", paint("36", &filled), paint("2", &track)),
        ));
    }
    pieces.push((files.clone(), files));
    pieces.push((passed.clone(), passed));
    let failed_painted = if frame.failed > 0 {
        paint("1;31", &failed)
    } else {
        paint("2", &failed)
    };
    pieces.push((failed, failed_painted));
    pieces.push((elapsed.clone(), paint("2", &elapsed)));
    if let Some(left) = left {
        pieces.push((left.clone(), paint("2", &left)));
    }
    // drop from the end (what is left, the time) until the rest fits; a
    // narrow terminal keeps the spinner and the files, or the spinner
    let used = |pieces: &[(String, String)]| {
        pieces.iter().map(|(p, _)| columns(p)).sum::<usize>() + 2 * pieces.len().saturating_sub(1)
    };
    while pieces.len() > 4 && used(&pieces) > width {
        pieces.pop();
    }
    if used(&pieces) > width {
        pieces.truncate(1);
        let files = format!("{}/{}", frame.files_done, frame.files_total);
        if used(&pieces) + 2 + columns(&files) <= width {
            pieces.push((files.clone(), files));
        }
    }
    let mut line = pieces
        .iter()
        .map(|(_, painted)| painted.as_str())
        .collect::<Vec<_>>()
        .join("  ");
    let mut room = width.saturating_sub(used(&pieces));
    if let Some((file, test)) = frame.current
        && room > 12
    {
        room -= 2;
        let name = Path::new(file)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| file.to_string());
        let what = fit(&format!("{} › {}", name, test), room);
        line.push_str("  ");
        line.push_str(&paint("2", &what));
    }
    line
}

/// The terminal's width in columns (80 when it cannot be told).
pub fn terminal_width() -> usize {
    #[cfg(unix)]
    unsafe {
        let mut size: libc::winsize = std::mem::zeroed();
        if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut size) == 0 && size.ws_col > 0 {
            return size.ws_col as usize;
        }
    }
    #[cfg(windows)]
    if let Ok((w, _)) = crossterm::terminal::size()
        && w > 0
    {
        return w as usize;
    }
    80
}

/// The live line: the run's state, and the thread that draws it.
#[cfg(feature = "native")]
pub struct Live {
    state: Mutex<State>,
    /// Held while anything is written to the terminal: a frame, or text
    /// printed above the line.
    terminal: Mutex<Painter>,
    stop: AtomicBool,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    started: crate::clock::Instant,
}

/// The drawing thread's memory between frames.
#[cfg(feature = "native")]
struct Painter {
    tick: u64,
    /// The bar as shown, easing toward the run's fraction.
    shown: f64,
    /// The test named, and since when it has been named.
    naming: Option<((String, String), crate::clock::Instant)>,
    drawn: bool,
}

#[cfg(feature = "native")]
const FRAME: std::time::Duration = std::time::Duration::from_millis(60);
/// A named test stays named at least this long, so the line does not
/// flicker between tests that start and end quickly.
#[cfg(feature = "native")]
const NAME_HOLD: std::time::Duration = std::time::Duration::from_millis(1200);

#[cfg(feature = "native")]
impl Live {
    /// Start drawing: the cursor is hidden until `finish`.
    pub fn start(state: State) -> std::sync::Arc<Live> {
        let live = std::sync::Arc::new(Live {
            state: Mutex::new(state),
            terminal: Mutex::new(Painter {
                tick: 0,
                shown: 0.0,
                naming: None,
                drawn: false,
            }),
            stop: AtomicBool::new(false),
            thread: Mutex::new(None),
            started: crate::clock::Instant::now(),
        });
        {
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(b"\x1b[?25l");
            let _ = out.flush();
        }
        let drawer = live.clone();
        let handle = std::thread::Builder::new()
            .name("olang-test-line".into())
            .spawn(move || {
                while !drawer.stop.load(Ordering::Relaxed) {
                    drawer.draw();
                    std::thread::sleep(FRAME);
                }
            })
            .ok();
        *live.thread.lock().unwrap_or_else(|e| e.into_inner()) = handle;
        live
    }

    /// Change the state; the next frame shows it.
    pub fn update(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()));
    }

    /// Print above the line: the line is cleared, `print` writes (to
    /// stdout, whole lines), and the line comes back under it.
    pub fn above(&self, print: impl FnOnce()) {
        let mut painter = self.terminal.lock().unwrap_or_else(|e| e.into_inner());
        if painter.drawn {
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(b"\r\x1b[2K");
            let _ = out.flush();
            painter.drawn = false;
        }
        print();
        let _ = std::io::stdout().flush();
        self.draw_locked(&mut painter);
    }

    fn draw(&self) {
        let mut painter = self.terminal.lock().unwrap_or_else(|e| e.into_inner());
        self.draw_locked(&mut painter);
    }

    fn draw_locked(&self, painter: &mut Painter) {
        let line = {
            let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            let target = state.fraction();
            // ease toward where the run is, never back
            let step = (target - painter.shown) * 0.2;
            painter.shown = if (target - painter.shown).abs() < 0.001 || step < 0.0 {
                target.max(painter.shown.min(target))
            } else {
                painter.shown + step.max(0.0005)
            };
            let now = state.longest_running();
            let keep = painter.naming.as_ref().is_some_and(|(named, since)| {
                since.elapsed() < NAME_HOLD
                    && state.running.iter().any(|s| {
                        s.file == named.0 && s.test.as_ref().is_some_and(|t| t.0 == named.1)
                    })
            });
            if !keep {
                painter.naming = now.map(|n| (n, crate::clock::Instant::now()));
            }
            let current = painter
                .naming
                .as_ref()
                .map(|((file, test), _)| (file.as_str(), test.as_str()));
            let frame = Frame {
                tick: painter.tick,
                fraction: painter.shown,
                files_done: state.files_done,
                files_total: state.files_total,
                passed: state.passed_now(),
                failed: state.failed_now(),
                elapsed: self.started.elapsed(),
                left: state.left(),
                current,
                color: true,
            };
            layout(&frame, terminal_width().saturating_sub(1))
        };
        painter.tick += 1;
        let mut text = Vec::with_capacity(line.len() + 8);
        text.extend_from_slice(b"\r");
        text.extend_from_slice(line.as_bytes());
        text.extend_from_slice(b"\x1b[K");
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(&text);
        let _ = out.flush();
        painter.drawn = true;
    }

    /// Stop drawing: the line is cleared and the cursor shown again.
    pub fn finish(&self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.lock().unwrap_or_else(|e| e.into_inner()).take() {
            let _ = handle.join();
        }
        let mut painter = self.terminal.lock().unwrap_or_else(|e| e.into_inner());
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(b"\r\x1b[2K\x1b[?25h");
        let _ = out.flush();
        painter.drawn = false;
    }
}

/// The run's handle on the live line: drawn or not, the run talks to it
/// the same way. Dropped (a return, an error, a panic), the line is
/// cleared and the cursor shown again.
#[derive(Default)]
pub struct LiveLine {
    #[cfg(feature = "native")]
    live: Option<std::sync::Arc<Live>>,
}

impl LiveLine {
    /// No line: everything prints as it is.
    pub fn none() -> LiveLine {
        LiveLine::default()
    }

    /// Start drawing the line (where there is a drawing thread to do it).
    pub fn start(state: State) -> LiveLine {
        #[cfg(feature = "native")]
        {
            LiveLine {
                live: Some(Live::start(state)),
            }
        }
        #[cfg(not(feature = "native"))]
        {
            let _ = state;
            LiveLine::default()
        }
    }

    pub fn active(&self) -> bool {
        #[cfg(feature = "native")]
        {
            self.live.is_some()
        }
        #[cfg(not(feature = "native"))]
        {
            false
        }
    }

    /// The blocks this process runs show on the line as they start and end.
    pub fn hear_blocks(&self) {
        #[cfg(feature = "native")]
        if let Some(live) = &self.live {
            events_to_live(live.clone());
        }
    }

    pub fn update(&self, change: impl FnOnce(&mut State)) {
        #[cfg(feature = "native")]
        if let Some(live) = &self.live {
            live.update(change);
        }
        #[cfg(not(feature = "native"))]
        let _ = change;
    }

    /// Print above the line (or just print, with no line).
    pub fn above(&self, print: impl FnOnce()) {
        #[cfg(feature = "native")]
        if let Some(live) = &self.live {
            live.above(print);
            return;
        }
        print();
    }

    /// Clear the line and show the cursor; nothing more is drawn.
    pub fn end(&mut self) {
        #[cfg(feature = "native")]
        if let Some(live) = self.live.take() {
            events_off();
            live.finish();
        }
    }
}

impl Drop for LiveLine {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn frame(width: usize, current: Option<(&str, &str)>) -> String {
        layout(
            &Frame {
                tick: 0,
                fraction: 0.5,
                files_done: 120,
                files_total: 249,
                passed: 1650,
                failed: 0,
                elapsed: Duration::from_secs(42),
                left: Some(Duration::from_secs(21)),
                current,
                color: false,
            },
            width,
        )
    }

    #[test]
    fn the_line_holds_everything_when_it_fits() {
        let line = frame(120, Some(("tests/git_test.ol", "staging a hunk")));
        assert_eq!(
            line,
            "⠋  ██████████··········  120/249  1650 passed  0 failed  0:42  ~0:21 left  git_test.ol › staging a hunk"
        );
    }

    #[test]
    fn the_line_never_passes_the_width() {
        let long = "a test whose name goes on and on well past any terminal's edge";
        for width in [0, 8, 20, 40, 59, 60, 70, 80, 100, 200] {
            let line = frame(width, Some(("tests/a_very_long_file_name_test.ol", long)));
            assert!(
                columns(&line) <= width.max(columns(&frame(0, None))),
                "{width}: {line}"
            );
        }
        let line = frame(90, Some(("tests/x_test.ol", long)));
        assert_eq!(columns(&line), 90, "{line}");
        assert!(line.ends_with('…'), "{line}");
    }

    #[test]
    fn a_narrow_line_drops_the_name_then_the_times_then_the_bar() {
        assert_eq!(
            frame(80, None),
            "⠋  ██████████··········  120/249  1650 passed  0 failed  0:42  ~0:21 left"
        );
        assert_eq!(
            frame(61, None),
            "⠋  ██████████··········  120/249  1650 passed  0 failed  0:42"
        );
        assert_eq!(frame(50, None), "⠋  120/249  1650 passed  0 failed  0:42");
        assert_eq!(frame(20, None), "⠋  120/249");
    }

    #[test]
    fn the_bar_has_eighths_at_its_edge() {
        assert_eq!(bar(0.0, 4), (String::new(), "····".to_string()));
        assert_eq!(bar(1.0, 4), ("████".to_string(), String::new()));
        assert_eq!(
            bar(0.5 + 3.0 / 32.0, 4),
            ("██▍".to_string(), "·".to_string())
        );
        for i in 0..=320 {
            let (f, t) = bar(i as f64 / 320.0, 10);
            assert_eq!(columns(&f) + columns(&t), 10);
        }
    }

    #[test]
    fn wide_names_are_cut_by_columns() {
        assert_eq!(fit("日本語のテスト", 7), "日本語…");
        assert_eq!(fit("short", 10), "short");
    }

    #[test]
    fn what_is_left_is_the_work_over_the_jobs_or_the_longest_running() {
        let state = State {
            pending_ms: Some(8000.0),
            jobs: 4,
            ..State::default()
        };
        assert_eq!(state.left(), Some(Duration::from_secs(2)));
        assert_eq!(State::default().left(), None);
    }
}
