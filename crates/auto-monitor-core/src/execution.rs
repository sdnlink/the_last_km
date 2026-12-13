//! Direct, blocking process execution without shell interpretation.
//!
//! Execution captures unmodified output bytes and can enforce time limits and stop requests.

use std::ffi::OsString;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

/// Arguments are passed separately. Environment entries override inherited values.
/// Relative program paths follow the platform's native process lookup rules;
/// use an absolute program path when lookup must be unambiguous.
#[derive(Clone)]
pub struct ExecutionRequest {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    pub environment: Vec<(OsString, OsString)>,
}

impl fmt::Debug for ExecutionRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExecutionRequest")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("cwd", &self.cwd)
            .finish_non_exhaustive()
    }
}

/// Private child environment overrides and explicit removals.
#[derive(Default)]
pub struct ScopedEnvironment {
    entries: Vec<(&'static str, Option<String>)>,
    credential: Option<(&'static str, String)>,
}

impl fmt::Debug for ScopedEnvironment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScopedEnvironment").finish_non_exhaustive()
    }
}

impl ScopedEnvironment {
    pub(crate) fn new(
        entries: Vec<(&'static str, Option<String>)>,
        credential: Option<(&'static str, String)>,
    ) -> Self {
        Self {
            entries,
            credential,
        }
    }

    /// Mask the configured credential in literal and JSON-escaped diagnostic text.
    /// The execution result's raw bytes stay intact.
    pub fn redact(&self, text: &str) -> String {
        const MASK: &str = "[REDACTED]";
        let Some((_, value)) = &self.credential else {
            return crate::diagnostic_redaction::redact(text);
        };
        // Find every representation in the original text so a match can cross
        // a JSON token boundary even when that token contains another match.
        let quoted = serde_json::to_string(value).expect("a string is serializable as JSON");
        let escaped = &quoted[1..quoted.len() - 1];
        let mut ranges: Vec<_> = text
            .match_indices(value)
            .chain(text.match_indices(escaped))
            .map(|(start, matched)| (start, start + matched.len()))
            .collect();
        let mut redact_string =
            |start, end, decoded: String| {
                if decoded.contains(value) {
                    let offsets = json_string_offsets(text, start + 1, &decoded);
                    debug_assert_eq!(offsets[decoded.len()], end - 1);
                    ranges.extend(decoded.match_indices(value).map(|(offset, matched)| {
                        (offsets[offset], offsets[offset + matched.len()])
                    }));
                }
            };
        let mut search = 0;
        while let Some(offset) = text[search..].find(['{', '[', '"']) {
            let start = search + offset;
            search = start + 1;
            if text.as_bytes()[start] == b'"' {
                let mut strings =
                    serde_json::Deserializer::from_str(&text[start..]).into_iter::<String>();
                if let Some(Ok(decoded)) = strings.next() {
                    search = start + strings.byte_offset();
                    redact_string(start, search, decoded);
                }
                continue;
            }
            let mut json =
                serde_json::Deserializer::from_str(&text[start..]).into_iter::<serde_json::Value>();
            if !matches!(json.next(), Some(Ok(_))) {
                continue;
            }
            search = start + json.byte_offset();
            visit_json_strings(&text[..search], start, &mut redact_string);
        }
        ranges.sort_unstable();
        let mut ranges = ranges.into_iter().peekable();
        let mut output = String::new();
        let mut copied = 0;
        while let Some((start, mut end)) = ranges.next() {
            while let Some((_, overlapping_end)) =
                ranges.next_if(|(next_start, _)| *next_start < end)
            {
                end = end.max(overlapping_end);
            }
            output.push_str(&text[copied..start]);
            output.push_str(MASK);
            copied = end;
        }
        output.push_str(&text[copied..]);
        crate::diagnostic_redaction::redact(&output)
    }
}

// Map decoded UTF-8 character boundaries to the original, validated JSON
// spelling. A Unicode escape consumes six bytes per UTF-16 code unit.
fn json_string_offsets(text: &str, mut source: usize, decoded: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let mut offsets = vec![0; decoded.len() + 1];
    for (offset, ch) in decoded.char_indices() {
        offsets[offset] = source;
        source += match bytes[source] {
            b'\\' if bytes[source + 1] == b'u' => 6 * ch.len_utf16(),
            b'\\' => 2,
            _ => ch.len_utf8(),
        };
    }
    offsets[decoded.len()] = source;
    offsets
}

// Preserve the original spelling of every token that does not contain the
// credential, including object keys, numeric values and JSON whitespace.
fn visit_json_strings(json: &str, mut offset: usize, visit: &mut impl FnMut(usize, usize, String)) {
    while let Some(relative) = json[offset..].find('"') {
        let start = offset + relative;
        let mut strings = serde_json::Deserializer::from_str(&json[start..]).into_iter::<String>();
        let Some(Ok(decoded)) = strings.next() else {
            unreachable!("validated JSON contains valid string tokens");
        };
        offset = start + strings.byte_offset();
        visit(start, offset, decoded);
    }
}

/// Internal commands keep their redirected streams without opening a console on Windows.
pub(crate) fn background_command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let program = program.as_ref();
    let private = (program == "git").then(private_git).flatten();
    let mut command = Command::new(private.as_deref().map_or(program, std::path::Path::as_os_str));
    if let Some(directory) = private.as_deref().and_then(std::path::Path::parent) {
        command.env("GIT_EXEC_PATH", directory);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    command
}

pub(crate) fn private_git() -> Option<std::path::PathBuf> {
    std::env::var_os("AUTO_MONITOR_PRIVATE_GIT")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute() && path.is_file())
}

fn command(request: &ExecutionRequest, scope: &ScopedEnvironment) -> Command {
    let mut command = background_command(&request.program);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    restore_desktop_environment(&mut command);
    command
        .args(&request.args)
        .current_dir(&request.cwd)
        .envs(request.environment.iter().map(|(key, value)| (key, value)));
    for (key, value) in &scope.entries {
        if let Some(value) = value {
            command.env(key, value);
        } else {
            command.env_remove(key);
        }
    }
    if let Some((key, value)) = &scope.credential {
        command.env(key, value);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn stop_child(
    child: &mut Child,
    guard: &crate::process_resources::ProcessGuard,
) -> io::Result<ExitStatus> {
    guard.terminate(child)?;
    #[cfg(unix)]
    {
        // This group was created by command(), never inherited from the GUI.
        unsafe extern "C" {
            fn kill(pid: i32, signal: i32) -> i32;
        }
        let group = -(child.id() as i32);
        unsafe {
            kill(group, 9);
        }
        child.wait()
    }
    #[cfg(not(unix))]
    {
        child.kill()?;
        child.wait()
    }
}

/// Private GTK/WebKit configuration belongs to the GUI, not target commands.
/// Explicit request and provider overrides are applied after this restoration.
pub(crate) fn restore_desktop_environment(command: &mut Command) {
    if std::env::var_os("AUTO_MONITOR_GUI_RUNTIME").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }
    for name in [
        "GSETTINGS_SCHEMA_DIR",
        "GIO_MODULE_DIR",
        "GTK_IM_MODULE",
        "GTK_IM_MODULE_FILE",
        "GDK_PIXBUF_MODULE_FILE",
        "WEBKIT_DISABLE_DMABUF_RENDERER",
    ] {
        let original = format!("AUTO_MONITOR_ORIGINAL_{name}");
        if let Some(value) = std::env::var_os(&original) {
            command.env(name, value);
        } else {
            command.env_remove(name);
        }
        command.env_remove(original);
    }
    command.env_remove("AUTO_MONITOR_GUI_RUNTIME");
}

/// Nonzero exits are results, not launch errors or business verdicts.
#[derive(Debug)]
pub struct ExecutionResult {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Debug)]
pub enum ExecutionError {
    Spawn(io::Error),
    Wait(io::Error),
}

impl fmt::Display for ExecutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Spawn(error) => write!(f, "failed to start process: {error}"),
            Self::Wait(error) => write!(f, "failed to wait for or collect process output: {error}"),
        }
    }
}

impl std::error::Error for ExecutionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Spawn(error) | Self::Wait(error) => Some(error),
        }
    }
}

/// Execute with closed stdin, capturing both streams concurrently through std.
pub fn run_command(request: &ExecutionRequest) -> Result<ExecutionResult, ExecutionError> {
    run_command_with_environment(request, &ScopedEnvironment::default())
}

/// Execute with a private environment applied over the request's overrides.
pub fn run_command_with_environment(
    request: &ExecutionRequest,
    scope: &ScopedEnvironment,
) -> Result<ExecutionResult, ExecutionError> {
    let child = command(request, scope)
        .spawn()
        .map_err(ExecutionError::Spawn)?;
    collect_output(child)
}

/// Write input bytes while draining both output pipes, then return the captured
/// output and exit status. The input pipe closes after the write, sending EOF.
/// A child that closes stdin early can still return its output and exit status.
pub fn run_with_input(
    request: &ExecutionRequest,
    input: &[u8],
) -> Result<ExecutionResult, ExecutionError> {
    let mut child = command(request, &ScopedEnvironment::default())
        .stdin(Stdio::piped())
        .spawn()
        .map_err(ExecutionError::Spawn)?;
    let mut stdin = child.stdin.take().expect("stdin is piped");
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(input));
        let result = collect_output(child);
        match writer.join().expect("stdin writer panicked") {
            Ok(()) => result,
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => result,
            Err(error) => Err(ExecutionError::Wait(error)),
        }
    })
}

fn collect_output(child: Child) -> Result<ExecutionResult, ExecutionError> {
    let output = child.wait_with_output().map_err(ExecutionError::Wait)?;
    Ok(ExecutionResult {
        status: output.status,
        stdout: output.stdout,
        stderr: output.stderr,
    })
}

/// Origin of a raw output chunk. Ordering is preserved within each stream only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream {
    Stdout,
    Stderr,
}

/// A nonempty chunk; boundaries need not match writes, lines or UTF-8 characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputEvent {
    pub stream: OutputStream,
    pub bytes: Vec<u8>,
}

/// Drain both pipes concurrently, calling `on_output` on the calling thread
/// before waiting for process completion. Callbacks should return promptly.
/// The final result contains exactly the bytes delivered through the callback.
pub fn run_command_streaming(
    request: &ExecutionRequest,
    on_output: impl FnMut(OutputEvent),
) -> Result<ExecutionResult, ExecutionError> {
    run_command_streaming_with_environment(request, &ScopedEnvironment::default(), on_output)
}

/// Stream raw output from a child launched with a private environment.
pub fn run_command_streaming_with_environment(
    request: &ExecutionRequest,
    scope: &ScopedEnvironment,
    mut on_output: impl FnMut(OutputEvent),
) -> Result<ExecutionResult, ExecutionError> {
    let mut child = command(request, scope)
        .spawn()
        .map_err(ExecutionError::Spawn)?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let read_result = std::thread::scope(|scope| {
        let (sender, receiver) = mpsc::sync_channel(16);
        let other = sender.clone();
        scope.spawn(move || read_pipe(stdout, OutputStream::Stdout, sender));
        scope.spawn(move || read_pipe(stderr, OutputStream::Stderr, other));
        let mut failure = None;
        for event in receiver {
            match event {
                Ok(event) => {
                    match event.stream {
                        OutputStream::Stdout => out.extend_from_slice(&event.bytes),
                        OutputStream::Stderr => err.extend_from_slice(&event.bytes),
                    }
                    on_output(event);
                }
                Err(error) => {
                    failure.get_or_insert(error);
                }
            }
        }
        failure.map_or(Ok(()), Err)
    });
    let status = child.wait().map_err(ExecutionError::Wait)?;
    read_result.map_err(ExecutionError::Wait)?;
    Ok(ExecutionResult {
        status,
        stdout: out,
        stderr: err,
    })
}

fn read_pipe(
    mut pipe: impl Read,
    stream: OutputStream,
    sender: SyncSender<io::Result<OutputEvent>>,
) {
    let mut buffer = [0; 8192];
    loop {
        let event = match pipe.read(&mut buffer) {
            Ok(0) => break,
            Ok(size) => Ok(OutputEvent {
                stream,
                bytes: buffer[..size].to_vec(),
            }),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => {
                let _ = sender.send(Err(error));
                break;
            }
        };
        if sender.send(event).is_err() {
            break;
        }
    }
}

/// Limits for a single child. A zero total limit disables the timer.
#[derive(Debug, Default, Clone, Copy)]
pub struct ExecutionLimits {
    pub turn_timeout: Duration,
}

impl ExecutionLimits {
    /// Also stop after this duration without bytes from either output stream.
    /// A zero idle timeout disables the idle timer.
    pub fn with_idle_timeout(self, idle_timeout: Duration) -> ExecutionTimeouts {
        ExecutionTimeouts {
            turn_timeout: self.turn_timeout,
            idle_timeout,
        }
    }
}

/// Independent time limits for a single child. Zero disables the corresponding timer.
#[derive(Debug, Default, Clone, Copy)]
pub struct ExecutionTimeouts {
    pub turn_timeout: Duration,
    pub idle_timeout: Duration,
}

impl From<ExecutionLimits> for ExecutionTimeouts {
    fn from(limits: ExecutionLimits) -> Self {
        limits.with_idle_timeout(Duration::ZERO)
    }
}

/// Time limits and an optional caller-controlled stop check for one child.
pub struct ExecutionOptions<'a> {
    timeouts: ExecutionTimeouts,
    should_stop: Option<&'a dyn Fn() -> bool>,
    capture_output: bool,
    max_output_bytes: usize,
    environment: Option<&'a ScopedEnvironment>,
    input: Option<&'a [u8]>,
    input_stream: Option<mpsc::Receiver<Vec<u8>>>,
    resources: crate::process_resources::ProcessLimits,
}

impl ExecutionTimeouts {
    /// Poll a stop request on the calling thread, including during silent periods.
    /// The check should return promptly. It can be used with both timers disabled.
    pub fn with_stop_request(self, should_stop: &dyn Fn() -> bool) -> ExecutionOptions<'_> {
        ExecutionOptions {
            timeouts: self,
            should_stop: Some(should_stop),
            capture_output: true,
            max_output_bytes: 0,
            environment: None,
            input: None,
            input_stream: None,
            resources: Default::default(),
        }
    }
}

impl<T: Into<ExecutionTimeouts>> From<T> for ExecutionOptions<'_> {
    fn from(timeouts: T) -> Self {
        Self {
            timeouts: timeouts.into(),
            should_stop: None,
            capture_output: true,
            max_output_bytes: 0,
            environment: None,
            input: None,
            input_stream: None,
            resources: Default::default(),
        }
    }
}

impl<'a> ExecutionOptions<'a> {
    pub fn with_process_limits(mut self, limits: crate::process_resources::ProcessLimits) -> Self {
        self.resources = limits;
        self
    }

    pub fn with_input(mut self, input: Option<&'a [u8]>) -> Self {
        self.input = input;
        self
    }
    /// Interactive protocols may enqueue writes without blocking the timer/stop loop.
    pub fn with_input_stream(mut self, input: mpsc::Receiver<Vec<u8>>) -> Self {
        self.input_stream = Some(input);
        self
    }
    pub fn with_environment(mut self, scope: &'a ScopedEnvironment) -> Self {
        self.environment = Some(scope);
        self
    }
    pub fn with_output_limit(mut self, bytes: usize) -> Self {
        self.max_output_bytes = bytes;
        self
    }
    /// Deliver every byte to the callback without also retaining full streams in memory.
    pub fn without_capture(mut self) -> Self {
        self.capture_output = false;
        self
    }
}

#[derive(Debug)]
pub struct LimitedExecutionResult {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub timed_out: bool,
    /// "stop requested" for caller cancellation, or the applicable timeout reason.
    pub interruption: Option<&'static str>,
}

/// Stream output with monotonic timers for total time since launch and idle time
/// since launch or the latest bytes received from either stream.
/// An observed exit takes precedence over a stop request. For a running child,
/// a stop request takes precedence over timeouts in the same poll.
/// Callbacks run on the calling thread and must return promptly.
/// After the direct child exits, an armed run drains for at most 250 ms.
/// Pipe readers still blocked on inherited handles can outlive that drain.
pub fn run_with_limits<'a>(
    request: &ExecutionRequest,
    options: impl Into<ExecutionOptions<'a>>,
    mut on_output: impl FnMut(OutputEvent),
) -> Result<LimitedExecutionResult, ExecutionError> {
    const POLL_INTERVAL: Duration = Duration::from_millis(10);
    const DRAIN_GRACE: Duration = Duration::from_millis(250);

    let ExecutionOptions {
        timeouts,
        should_stop,
        capture_output,
        max_output_bytes,
        environment,
        input,
        input_stream,
        resources,
    } = options.into();
    if capture_output
        && timeouts.turn_timeout.is_zero()
        && timeouts.idle_timeout.is_zero()
        && should_stop.is_none()
        && max_output_bytes == 0
        && environment.is_none()
        && input.is_none()
        && input_stream.is_none()
        && resources.memory_bytes == 0
        && resources.file_bytes == 0
    {
        let result = run_command_streaming(request, on_output)?;
        return Ok(LimitedExecutionResult {
            status: result.status,
            stdout: result.stdout,
            stderr: result.stderr,
            timed_out: false,
            interruption: None,
        });
    }

    let started = Instant::now();
    let default_environment = ScopedEnvironment::default();
    let mut prepared = command(request, environment.unwrap_or(&default_environment));
    crate::process_resources::prepare(&mut prepared, resources).map_err(ExecutionError::Spawn)?;
    let mut child = prepared
        .stdin(if input.is_some() || input_stream.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .spawn()
        .map_err(ExecutionError::Spawn)?;
    let guard = match crate::process_resources::ProcessGuard::attach(&child, resources) {
        Ok(guard) => guard,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(ExecutionError::Spawn(error));
        }
    };
    if input.is_some() || input_stream.is_some() {
        let mut stdin = child.stdin.take().expect("piped input");
        let input = input.map(<[u8]>::to_vec);
        if let Err(error) = std::thread::Builder::new().spawn(move || {
            if let Some(input) = input {
                if stdin.write_all(&input).is_err() {
                    return;
                }
            }
            if let Some(stream) = input_stream {
                for bytes in stream {
                    if stdin.write_all(&bytes).and_then(|_| stdin.flush()).is_err() {
                        break;
                    }
                }
            }
        }) {
            let _ = stop_child(&mut child, &guard);
            return Err(ExecutionError::Wait(error));
        }
    }
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");

    let collected = (|| {
        let (sender, receiver) = mpsc::sync_channel(16);
        let other = sender.clone();
        std::thread::Builder::new()
            .spawn(move || read_pipe(stdout, OutputStream::Stdout, sender))?;
        std::thread::Builder::new()
            .spawn(move || read_pipe(stderr, OutputStream::Stderr, other))?;

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut last_output = started;
        let mut termination = None;
        let mut exited = None;
        let mut pipes_closed = false;
        let mut output_bytes = 0usize;
        loop {
            let remaining = if let Some((status, observed_at)) = exited {
                let remaining = DRAIN_GRACE.saturating_sub(Instant::elapsed(&observed_at));
                if pipes_closed || remaining.is_zero() {
                    return Ok(LimitedExecutionResult {
                        status,
                        stdout,
                        stderr,
                        timed_out: termination.is_some_and(|(_, timed_out)| timed_out),
                        interruption: termination.map(|(reason, _)| reason).or_else(|| {
                            (max_output_bytes > 0 && output_bytes > max_output_bytes)
                                .then_some("output limit")
                        }),
                    });
                }
                remaining
            } else {
                if let Some(status) = child.try_wait()? {
                    exited = Some((status, Instant::now()));
                    continue;
                }

                // Recalculate even when the channel is constantly ready.
                let now = Instant::now();
                let remaining = |limit: Duration, since| {
                    if limit.is_zero() {
                        Duration::MAX
                    } else {
                        limit.saturating_sub(now.duration_since(since))
                    }
                };
                let turn_remaining = remaining(timeouts.turn_timeout, started);
                let idle_remaining = remaining(timeouts.idle_timeout, last_output);
                let pending = if should_stop.is_some_and(|check| check()) {
                    Some(("stop requested", false))
                } else if max_output_bytes > 0 && output_bytes > max_output_bytes {
                    Some(("output limit", false))
                } else if idle_remaining.is_zero() {
                    Some(("no output", true))
                } else if turn_remaining.is_zero() {
                    Some(("turn limit", true))
                } else {
                    None
                };
                if let Some(reason) = pending {
                    let status = match stop_child(&mut child, &guard) {
                        Ok(status) => {
                            termination = Some(reason);
                            status
                        }
                        Err(error) => child.try_wait()?.ok_or(error)?,
                    };
                    exited = Some((status, Instant::now()));
                    continue;
                }
                turn_remaining.min(idle_remaining).min(POLL_INTERVAL)
            };

            if pipes_closed {
                std::thread::sleep(remaining);
                continue;
            }
            match receiver.recv_timeout(remaining) {
                Ok(event) => {
                    let mut event = event?;
                    let previous = output_bytes;
                    output_bytes = output_bytes.saturating_add(event.bytes.len());
                    if max_output_bytes > 0 {
                        event
                            .bytes
                            .truncate(max_output_bytes.saturating_sub(previous));
                    }
                    last_output = Instant::now();
                    if capture_output {
                        match event.stream {
                            OutputStream::Stdout => stdout.extend_from_slice(&event.bytes),
                            OutputStream::Stderr => stderr.extend_from_slice(&event.bytes),
                        }
                    }
                    on_output(event);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => pipes_closed = true,
            }
        }
    })();

    if collected.is_err() {
        let _ = stop_child(&mut child, &guard);
    }
    collected.map_err(ExecutionError::Wait)
}
