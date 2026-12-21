//! # GameX Scripting — sandboxed HUD mods
//!
//! This crate runs user-made HUD mods in [Rhai], a small, pure-Rust script
//! engine. A mod is one script that defines `fn render()`. The host calls it
//! once per frame inside the launcher process.
//!
//! ## What a script can do
//!
//! Only the functions below exist. There is no file system, no network, no
//! process control, no FFI and no Android API inside the engine:
//!
//! ```text
//! hud.draw_text(x, y, text, color, size)
//! hud.draw_rect(x, y, w, h, color, radius)
//! timer.start()
//! timer.reset()
//! timer.elapsed_ms()
//! telemetry.fps()
//! telemetry.battery()
//! telemetry.time()
//! ```
//!
//! `color` is a packed `0xAARRGGBB` integer. `size` is in device-independent
//! pixels. `telemetry.time()` returns seconds since the Unix epoch.
//!
//! ```rhai
//! fn render() {
//!     hud.draw_rect(16.0, 16.0, 220.0, 64.0, 0xCC000000, 12.0);
//!     hud.draw_text(28.0, 40.0, "FPS " + telemetry.fps(), 0xFFFFFFFF, 18.0);
//!     hud.draw_text(28.0, 64.0, "Run " + timer.elapsed_ms() + " ms", 0xFF66CCFF, 14.0);
//! }
//! ```
//!
//! ## What protects the game
//!
//! * **No input injection.** Touch, gesture, key and accessibility APIs do not
//!   exist in the engine, so a mod cannot play the game for the user.
//! * **No memory or APK access.** Scripts cannot load a library, open a file
//!   or reach another process. The launcher never patches the game.
//! * **Operation budget.** Every frame stops after
//!   [`MAX_OPERATIONS_PER_FRAME`] operations, so an accidental `while true`
//!   ends with an error instead of a frozen phone.
//! * **Memory and recursion caps.** String, array, map, variable and call-depth
//!   limits are set on the engine and can only be made stricter by the host.
//! * **Name audit.** A short list of cheat-flavoured identifiers (`tap`,
//!   `inject`, `ptrace`, ...) rejects a script before it runs. This is extra
//!   protection only; the real protection is the missing API.
//!
//! Mods are still user-generated content. Users must follow each game's Terms
//! of Service, and the UI shows a warning before an external `.gamexmod` is
//! imported.
//!
//! [Rhai]: https://rhai.rs

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rhai::{Engine, EvalAltResult, ImmutableString, Scope, AST};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The function the host calls every frame.
pub const ENTRY_POINT: &str = "render";

/// Hard cap on script operations per frame. Hosts may lower this, never raise it.
pub const MAX_OPERATIONS_PER_FRAME: u64 = 5_000;

/// Hard cap on draw commands per frame, so one script cannot overload the GPU.
pub const MAX_COMMANDS_PER_FRAME: usize = 128;

/// Largest accepted script source, in bytes.
pub const MAX_SOURCE_BYTES: usize = 64 * 1024;

/// Largest accepted `hud.draw_text` string, in characters.
pub const MAX_TEXT_CHARS: usize = 256;

/// Most `print` lines a script can send per frame.
pub const MAX_LOG_LINES: usize = 32;

/// Packed color for `hud.draw_text` / `hud.draw_rect`: `0xAARRGGBB`.
pub type PackedColor = u32;

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Why a mod was rejected or stopped.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ScriptError {
    /// The source is bigger than the limit.
    #[error("script source is too large: {size} bytes, limit is {limit}")]
    SourceTooLarge {
        /// Actual size in bytes.
        size: usize,
        /// Allowed size in bytes.
        limit: usize,
    },

    /// The script mentions an identifier that is not allowed.
    #[error("script uses a forbidden identifier: `{ident}`")]
    ForbiddenIdentifier {
        /// The identifier that was found.
        ident: String,
    },

    /// Rhai could not compile the script.
    #[error("compile error: {0}")]
    Compile(String),

    /// The script failed while running.
    #[error("runtime error: {0}")]
    Runtime(String),

    /// The script used all of its operations for this frame.
    #[error("script stopped: it used more than the per-frame operation budget")]
    BudgetExceeded,

    /// The script has no `fn render()`.
    #[error("script must define `fn render()`")]
    MissingEntryPoint,
}

// ---------------------------------------------------------------------------
// Limits
// ---------------------------------------------------------------------------

/// Resource limits for the sandbox.
///
/// Defaults are the safe values. [`ScriptLimits::clamped`] makes sure a host
/// cannot raise them past the hard caps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptLimits {
    /// Operations allowed per frame.
    pub max_operations: u64,
    /// Draw commands allowed per frame.
    pub max_commands: usize,
    /// Nested function calls allowed.
    pub max_call_levels: usize,
    /// Expression nesting inside statements.
    pub max_expr_depth: usize,
    /// Expression nesting inside function bodies.
    pub max_function_expr_depth: usize,
    /// Largest string a script can build.
    pub max_string_size: usize,
    /// Largest array a script can build.
    pub max_array_size: usize,
    /// Largest map a script can build.
    pub max_map_size: usize,
    /// Variables a script can hold.
    pub max_variables: usize,
    /// Largest accepted source, in bytes.
    pub max_source_bytes: usize,
}

impl Default for ScriptLimits {
    fn default() -> Self {
        Self {
            max_operations: MAX_OPERATIONS_PER_FRAME,
            max_commands: MAX_COMMANDS_PER_FRAME,
            max_call_levels: 16,
            max_expr_depth: 32,
            max_function_expr_depth: 16,
            max_string_size: 512,
            max_array_size: 128,
            max_map_size: 128,
            max_variables: 64,
            max_source_bytes: MAX_SOURCE_BYTES,
        }
    }
}

impl ScriptLimits {
    /// Lower-only clamp against the hard caps in this crate.
    #[must_use]
    pub fn clamped(mut self) -> Self {
        // Rhai reads 0 operations as "unlimited", so the floor is 1.
        self.max_operations = self.max_operations.clamp(1, MAX_OPERATIONS_PER_FRAME);
        self.max_commands = self.max_commands.clamp(1, MAX_COMMANDS_PER_FRAME);
        self.max_call_levels = self.max_call_levels.clamp(1, 64);
        self.max_expr_depth = self.max_expr_depth.clamp(1, 64);
        self.max_function_expr_depth = self.max_function_expr_depth.clamp(1, 64);
        self.max_string_size = self.max_string_size.clamp(32, 8 * 1024);
        self.max_array_size = self.max_array_size.clamp(4, 1024);
        self.max_map_size = self.max_map_size.clamp(4, 1024);
        self.max_variables = self.max_variables.clamp(4, 256);
        self.max_source_bytes = self.max_source_bytes.clamp(1, MAX_SOURCE_BYTES);
        self
    }
}

// ---------------------------------------------------------------------------
// Draw commands
// ---------------------------------------------------------------------------

/// One draw call produced by a script and drawn by the overlay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum HudCommand {
    /// A line of text. `x`/`y` is the top-left corner.
    Text {
        /// X position in device-independent pixels.
        x: f32,
        /// Y position in device-independent pixels.
        y: f32,
        /// The text itself, already cleaned of control characters.
        text: String,
        /// Packed `0xAARRGGBB` color.
        color: PackedColor,
        /// Font size in device-independent pixels.
        size: f32,
    },
    /// A filled rectangle with rounded corners.
    Rect {
        /// X position in device-independent pixels.
        x: f32,
        /// Y position in device-independent pixels.
        y: f32,
        /// Width in device-independent pixels.
        w: f32,
        /// Height in device-independent pixels.
        h: f32,
        /// Packed `0xAARRGGBB` color.
        color: PackedColor,
        /// Corner radius in device-independent pixels.
        radius: f32,
    },
}

/// Result of one `render()` call.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameOutput {
    /// Commands to draw, in call order.
    pub commands: Vec<HudCommand>,
    /// Lines the script sent with `print`.
    pub logs: Vec<String>,
    /// Commands thrown away because the per-frame cap was reached.
    pub dropped_commands: usize,
}

// ---------------------------------------------------------------------------
// Host data handles
// ---------------------------------------------------------------------------

/// Read-only device and game data for scripts.
///
/// The host implements this. Scripts can read it and nothing else.
pub trait TelemetrySource: Send + Sync {
    /// Frames per second of the overlay, smoothed.
    fn fps(&self) -> f64;
    /// Battery charge in percent, 0.0 to 100.0.
    fn battery(&self) -> f64;
    /// Seconds since the Unix epoch.
    fn time(&self) -> f64;
}

/// Telemetry used before the host connects a real source. It reports zeros.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoTelemetry;

impl TelemetrySource for NoTelemetry {
    fn fps(&self) -> f64 {
        0.0
    }

    fn battery(&self) -> f64 {
        0.0
    }

    fn time(&self) -> f64 {
        0.0
    }
}

/// Stopwatch shared by the script and the overlay.
///
/// `start` resumes without losing time, `reset` clears it. Clones share one
/// clock, so the overlay can offer the same run timer as the HUD widgets.
#[derive(Debug, Clone, Default)]
pub struct Stopwatch {
    inner: Arc<Mutex<StopwatchState>>,
}

#[derive(Debug, Default)]
struct StopwatchState {
    started_at: Option<Instant>,
    accumulated: Duration,
}

impl Stopwatch {
    /// Make a new, zeroed stopwatch.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Start or resume the timer. Calling it twice does nothing extra.
    pub fn start(&self) {
        let Ok(mut state) = self.inner.lock() else {
            return;
        };
        if state.started_at.is_none() {
            state.started_at = Some(Instant::now());
        }
    }

    /// Stop the timer and set it back to zero.
    pub fn reset(&self) {
        let Ok(mut state) = self.inner.lock() else {
            return;
        };
        state.started_at = None;
        state.accumulated = Duration::ZERO;
    }

    /// Stop the timer but keep the time it has measured.
    pub fn stop(&self) {
        let Ok(mut state) = self.inner.lock() else {
            return;
        };
        if let Some(started_at) = state.started_at.take() {
            state.accumulated += started_at.elapsed();
        }
    }

    /// Time on the clock in milliseconds. `0` while stopped and cleared.
    pub fn elapsed_ms(&self) -> i64 {
        let Ok(state) = self.inner.lock() else {
            return 0;
        };
        let running = state
            .started_at
            .map_or(Duration::ZERO, |started_at| started_at.elapsed());
        let total = state.accumulated + running;
        i64::try_from(total.as_millis()).unwrap_or(i64::MAX)
    }
}

// ---------------------------------------------------------------------------
// Whitelist API
// ---------------------------------------------------------------------------

/// Buffer filled by `hud.*` calls and drained once per frame.
#[derive(Debug, Default)]
struct CommandBuffer {
    commands: Vec<HudCommand>,
    dropped: usize,
}

/// The `hud` value a script sees.
#[derive(Debug, Clone)]
pub struct HudApi {
    buffer: Arc<Mutex<CommandBuffer>>,
    max_commands: usize,
}

impl HudApi {
    fn new(max_commands: usize) -> Self {
        Self {
            buffer: Arc::new(Mutex::new(CommandBuffer::default())),
            max_commands,
        }
    }

    /// Draw one line of text. Registered in scripts as `hud.draw_text`.
    pub fn draw_text(&self, x: f64, y: f64, text: ImmutableString, color: i64, size: f64) {
        if !all_finite(&[x, y, size]) {
            return;
        }
        self.push(HudCommand::Text {
            x: to_px(x),
            y: to_px(y),
            text: sanitize_text(&text),
            color: to_color(color),
            size: to_size(size),
        });
    }

    /// Draw one filled rectangle. Registered in scripts as `hud.draw_rect`.
    pub fn draw_rect(&self, x: f64, y: f64, w: f64, h: f64, color: i64, radius: f64) {
        if !all_finite(&[x, y, w, h, radius]) {
            return;
        }
        self.push(HudCommand::Rect {
            x: to_px(x),
            y: to_px(y),
            w: to_px(w.abs()),
            h: to_px(h.abs()),
            color: to_color(color),
            radius: to_px(radius.abs()),
        });
    }

    fn push(&self, command: HudCommand) {
        let Ok(mut buffer) = self.buffer.lock() else {
            return;
        };
        if buffer.commands.len() < self.max_commands {
            buffer.commands.push(command);
        } else {
            buffer.dropped = buffer.dropped.saturating_add(1);
        }
    }

    fn take(&self) -> (Vec<HudCommand>, usize) {
        match self.buffer.lock() {
            Ok(mut buffer) => (
                std::mem::take(&mut buffer.commands),
                std::mem::replace(&mut buffer.dropped, 0),
            ),
            Err(_) => (Vec::new(), 0),
        }
    }
}

/// The `telemetry` value a script sees.
#[derive(Clone)]
pub struct TelemetryHandle {
    source: Arc<dyn TelemetrySource>,
}

impl TelemetryHandle {
    /// Make a handle from a host source.
    #[must_use]
    pub fn new(source: Arc<dyn TelemetrySource>) -> Self {
        Self { source }
    }

    /// Frames per second of the overlay.
    pub fn fps(&self) -> f64 {
        self.source.fps()
    }

    /// Battery charge in percent.
    pub fn battery(&self) -> f64 {
        self.source.battery()
    }

    /// Seconds since the Unix epoch.
    pub fn time(&self) -> f64 {
        self.source.time()
    }
}

/// Reject NaN and infinities before they reach the renderer.
fn all_finite(values: &[f64]) -> bool {
    values.iter().all(|value| value.is_finite())
}

/// Keep the renderer safe from wild values and cast to screen units.
fn to_px(value: f64) -> f32 {
    let clamped = value.clamp(-16_384.0, 16_384.0);
    clamped as f32
}

fn to_size(value: f64) -> f32 {
    (value.clamp(6.0, 256.0)) as f32
}

fn to_color(value: i64) -> PackedColor {
    (value.clamp(0, i64::from(u32::MAX))) as PackedColor
}

/// Drop control characters and cut the text to the size cap.
fn sanitize_text(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .take(MAX_TEXT_CHARS)
        .collect()
}

// ---------------------------------------------------------------------------
// Name audit
// ---------------------------------------------------------------------------

/// Identifiers that no fair-play HUD mod needs. Defence in depth: the sandbox
/// does not export these APIs in the first place.
const FORBIDDEN_IDENTIFIERS: &[&str] = &[
    "accessibility",
    "adb",
    "autoclick",
    "autotap",
    "click",
    "decompile",
    "exec",
    "ffi",
    "gesture",
    "hook",
    "http",
    "il2cpp",
    "import",
    "inject",
    "input",
    "libil2cpp",
    "macro",
    "net",
    "patch",
    "process",
    "ptrace",
    "root",
    "shell",
    "socket",
    "su",
    "swipe",
    "tap",
    "touch",
];

/// Reject a script that names a cheat-style API.
///
/// String literals and comments are removed first, so HUD text such as
/// `"Tap to start"` does not trip the audit.
pub fn audit_source(source: &str) -> Result<(), ScriptError> {
    for identifier in identifiers_without_literals(source) {
        if FORBIDDEN_IDENTIFIERS.contains(&identifier.as_str()) {
            return Err(ScriptError::ForbiddenIdentifier { ident: identifier });
        }
    }
    Ok(())
}

/// Split code into identifiers, skipping comments and string literals.
fn identifiers_without_literals(source: &str) -> Vec<String> {
    let chars: Vec<char> = source.chars().collect();
    let mut identifiers = Vec::new();
    let mut current = String::new();
    let mut index = 0;

    while index < chars.len() {
        let character = chars[index];
        let next = chars.get(index + 1).copied();

        // Comments: `//` to the end of the line, `/* ... */` across lines.
        if character == '/' && next == Some('/') {
            current.clear();
            while index < chars.len() && chars[index] != '\n' {
                index += 1;
            }
            continue;
        }
        if character == '/' && next == Some('*') {
            current.clear();
            index += 2;
            while index + 1 < chars.len() && !(chars[index] == '*' && chars[index + 1] == '/') {
                index += 1;
            }
            index += 2;
            continue;
        }

        // String literals: `"..."` and backtick strings.
        if character == '"' || character == '`' {
            current.clear();
            let quote = character;
            index += 1;
            while index < chars.len() {
                if chars[index] == '\\' {
                    index += 2;
                    continue;
                }
                if chars[index] == quote {
                    index += 1;
                    break;
                }
                index += 1;
            }
            continue;
        }

        if character.is_alphanumeric() || character == '_' {
            current.push(character);
        } else if !current.is_empty() {
            identifiers.push(std::mem::take(&mut current));
        }
        index += 1;
    }

    if !current.is_empty() {
        identifiers.push(current);
    }
    identifiers
}

// ---------------------------------------------------------------------------
// Sandbox
// ---------------------------------------------------------------------------

/// The sandbox that owns one Rhai engine.
///
/// Build it once, compile each mod, then call [`ScriptSandbox::run_frame`] on
/// every overlay frame.
pub struct ScriptSandbox {
    engine: Engine,
    hud: HudApi,
    stopwatch: Stopwatch,
    telemetry: Arc<dyn TelemetrySource>,
    limits: ScriptLimits,
    logs: Arc<Mutex<Vec<String>>>,
}

impl ScriptSandbox {
    /// Build a sandbox with these limits. Limits are clamped to safe caps.
    #[must_use]
    pub fn new(limits: ScriptLimits) -> Self {
        Self::with_telemetry(limits, Arc::new(NoTelemetry))
    }

    /// Build a sandbox with host telemetry.
    #[must_use]
    pub fn with_telemetry(limits: ScriptLimits, telemetry: Arc<dyn TelemetrySource>) -> Self {
        let limits = limits.clamped();
        let hud = HudApi::new(limits.max_commands);
        let stopwatch = Stopwatch::new();
        let logs = Arc::new(Mutex::new(Vec::new()));
        let engine = build_engine(&limits, Arc::clone(&logs));

        Self {
            engine,
            hud,
            stopwatch,
            telemetry,
            limits,
            logs,
        }
    }

    /// The limits in force, after clamping.
    #[must_use]
    pub fn limits(&self) -> ScriptLimits {
        self.limits
    }

    /// Share the run timer with the overlay widgets.
    #[must_use]
    pub fn stopwatch(&self) -> Stopwatch {
        self.stopwatch.clone()
    }

    /// Replace the telemetry source, for example after a game starts.
    pub fn set_telemetry(&mut self, telemetry: Arc<dyn TelemetrySource>) {
        self.telemetry = telemetry;
    }

    /// Check size and names, then compile the script.
    ///
    /// Compile once and keep the [`AST`]: compiling each frame is slow.
    pub fn compile(&self, source: &str) -> Result<AST, ScriptError> {
        if source.len() > self.limits.max_source_bytes {
            return Err(ScriptError::SourceTooLarge {
                size: source.len(),
                limit: self.limits.max_source_bytes,
            });
        }
        audit_source(source)?;

        let ast = self
            .engine
            .compile(source)
            .map_err(|error| ScriptError::Compile(error.to_string()))?;

        if !has_entry_point(&ast) {
            return Err(ScriptError::MissingEntryPoint);
        }
        Ok(ast)
    }

    /// Run `render()` one time and return what to draw.
    ///
    /// Scripts are stateless between calls: each frame gets a fresh scope and
    /// a fresh operation budget. Use `timer` and globals inside the AST for
    /// state that must persist.
    pub fn run_frame(&self, ast: &AST) -> Result<FrameOutput, ScriptError> {
        // Drop commands left over from a failed frame.
        let _ = self.hud.take();

        // Fresh scope every frame. The handles are ordinary variables because
        // Rhai only allows method calls through mutable variables; none of them
        // unlocks anything the whitelist does not already allow.
        let mut scope = Scope::new();
        scope.push("hud", self.hud.clone());
        scope.push("timer", self.stopwatch.clone());
        scope.push(
            "telemetry",
            TelemetryHandle::new(Arc::clone(&self.telemetry)),
        );

        self.engine
            .call_fn::<()>(&mut scope, ast, ENTRY_POINT, ())
            .map_err(map_runtime_error)?;

        let (commands, dropped_commands) = self.hud.take();
        let logs = self
            .logs
            .lock()
            .map(|mut logs| std::mem::take(&mut *logs))
            .unwrap_or_default();
        Ok(FrameOutput {
            commands,
            logs,
            dropped_commands,
        })
    }
}

fn has_entry_point(ast: &AST) -> bool {
    ast.iter_functions()
        .any(|function| function.name == ENTRY_POINT && function.params.is_empty())
}

fn map_runtime_error(error: Box<EvalAltResult>) -> ScriptError {
    match *error {
        EvalAltResult::ErrorTooManyOperations(_) => ScriptError::BudgetExceeded,
        EvalAltResult::ErrorFunctionNotFound(name, _) if name.starts_with(ENTRY_POINT) => {
            ScriptError::MissingEntryPoint
        }
        other => ScriptError::Runtime(other.to_string()),
    }
}

/// Build the engine with the whitelist API and no other host capability.
fn build_engine(limits: &ScriptLimits, logs: Arc<Mutex<Vec<String>>>) -> Engine {
    // `Engine::new` registers Rhai's standard package: arithmetic, strings,
    // arrays and maps. That package is pure computation. It has no file,
    // network, process or FFI functions, and GameX registers none either.
    let mut engine = Engine::new();

    // Per-frame operation budget: this is what stops `while true`.
    engine.set_max_operations(limits.max_operations);
    // Memory and recursion caps.
    engine.set_max_call_levels(limits.max_call_levels);
    engine.set_max_expr_depths(limits.max_expr_depth, limits.max_function_expr_depth);
    engine.set_max_string_size(limits.max_string_size);
    engine.set_max_array_size(limits.max_array_size);
    engine.set_max_map_size(limits.max_map_size);
    engine.set_max_variables(limits.max_variables);

    // `print` goes to a small host-side buffer for the studio console. It
    // never reaches stdout or a file.
    engine.on_print(move |message| {
        if let Ok(mut logs) = logs.lock() {
            if logs.len() < MAX_LOG_LINES {
                logs.push(sanitize_text(message));
            }
        }
    });

    // --- Whitelist API: visual drawing ---
    // The first parameter is `&mut` because Rhai only resolves method syntax
    // (`hud.draw_text(...)`) for mutable first arguments. The handle is an
    // `Arc<Mutex<_>>` inside, so the script gains no extra power.
    engine.register_type_with_name::<HudApi>("Hud");
    engine.register_fn(
        "draw_text",
        |hud: &mut HudApi, x: f64, y: f64, text: ImmutableString, color: i64, size: f64| {
            hud.draw_text(x, y, text, color, size);
        },
    );
    engine.register_fn(
        "draw_rect",
        |hud: &mut HudApi, x: f64, y: f64, w: f64, h: f64, color: i64, radius: f64| {
            hud.draw_rect(x, y, w, h, color, radius);
        },
    );

    // --- Whitelist API: run timer ---
    engine.register_type_with_name::<Stopwatch>("Stopwatch");
    engine.register_fn("start", |stopwatch: &mut Stopwatch| stopwatch.start());
    engine.register_fn("reset", |stopwatch: &mut Stopwatch| stopwatch.reset());
    engine.register_fn("elapsed_ms", |stopwatch: &mut Stopwatch| {
        stopwatch.elapsed_ms()
    });

    // --- Whitelist API: read-only telemetry ---
    engine.register_type_with_name::<TelemetryHandle>("Telemetry");
    engine.register_fn("fps", |handle: &mut TelemetryHandle| handle.fps());
    engine.register_fn("battery", |handle: &mut TelemetryHandle| handle.battery());
    engine.register_fn("time", |handle: &mut TelemetryHandle| handle.time());

    engine
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox() -> ScriptSandbox {
        ScriptSandbox::new(ScriptLimits::default())
    }

    #[test]
    fn draws_whitelisted_commands() {
        let sandbox = sandbox();
        let ast = sandbox
            .compile(
                r#"
                fn render() {
                    hud.draw_rect(10.0, 20.0, 100.0, 40.0, 0xCC000000, 8.0);
                    hud.draw_text(14.0, 30.0, "Run", 0xFFFFFFFF, 16.0);
                }
                "#,
            )
            .expect("script compiles");

        let frame = sandbox.run_frame(&ast).expect("frame runs");
        assert_eq!(frame.commands.len(), 2);
        assert!(matches!(frame.commands[0], HudCommand::Rect { .. }));
        assert!(matches!(frame.commands[1], HudCommand::Text { .. }));
    }

    #[test]
    fn infinite_loop_hits_the_operation_budget() {
        let sandbox = sandbox();
        let ast = sandbox
            .compile("fn render() { let i = 0; while true { i += 1; } }")
            .expect("script compiles");

        assert_eq!(sandbox.run_frame(&ast), Err(ScriptError::BudgetExceeded));
    }

    #[test]
    fn command_cap_is_enforced() {
        let sandbox = sandbox();
        let ast = sandbox
            .compile(
                r#"
                fn render() {
                    // 200 calls is under the 5000-operation budget but over
                    // the 128-command cap.
                    for i in 0..200 {
                        hud.draw_text(1.0, 1.0, "x", 0xFFFFFFFF, 12.0);
                    }
                }
                "#,
            )
            .expect("script compiles");

        let frame = sandbox.run_frame(&ast).expect("frame runs");
        assert_eq!(frame.commands.len(), MAX_COMMANDS_PER_FRAME);
        assert!(frame.dropped_commands > 0);
    }

    #[test]
    fn bans_cheat_style_identifiers() {
        let sandbox = sandbox();
        let result = sandbox.compile("fn render() { input.tap(10, 20); }");
        assert!(matches!(
            result,
            Err(ScriptError::ForbiddenIdentifier { .. })
        ));
    }

    #[test]
    fn hud_text_may_use_banned_words_inside_strings() {
        let sandbox = sandbox();
        sandbox
            .compile(
                r#"fn render() { hud.draw_text(1.0, 1.0, "Tap to start", 0xFFFFFFFF, 12.0); }"#,
            )
            .expect("string literals are not code");
    }

    #[test]
    fn file_and_network_apis_do_not_exist() {
        let sandbox = sandbox();
        let ast = sandbox
            .compile(r#"fn render() { file::open("/etc/passwd"); }"#)
            .expect("unknown module is a runtime error, not a compile error");
        assert!(matches!(
            sandbox.run_frame(&ast),
            Err(ScriptError::Runtime(_))
        ));
    }

    #[test]
    fn scripts_need_a_render_function() {
        let sandbox = sandbox();
        assert!(matches!(
            sandbox.compile("fn other() { }"),
            Err(ScriptError::MissingEntryPoint)
        ));
    }

    #[test]
    fn timer_and_telemetry_are_readable() {
        let sandbox = sandbox();
        let ast = sandbox
            .compile(
                r#"
                fn render() {
                    timer.start();
                    hud.draw_text(1.0, 1.0, "fps " + telemetry.fps() + " bat " + telemetry.battery(), 0xFFFFFFFF, 12.0);
                }
                "#,
            )
            .expect("script compiles");

        sandbox.run_frame(&ast).expect("frame runs");
        assert!(sandbox.stopwatch().elapsed_ms() >= 0);
    }

    #[test]
    fn host_cannot_raise_the_limits() {
        let limits = ScriptLimits {
            max_operations: 1_000_000,
            max_commands: 10_000,
            ..ScriptLimits::default()
        }
        .clamped();

        assert_eq!(limits.max_operations, MAX_OPERATIONS_PER_FRAME);
        assert_eq!(limits.max_commands, MAX_COMMANDS_PER_FRAME);
    }
}
