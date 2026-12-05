//! Shared espeak-ng process resolution and IPA phonemization.
//!
//! espeak-ng may not be on PATH (a fresh winget install only updates PATH for
//! new shells), so resolution order is: `LIVA_ESPEAK_PATH` env → PATH → the
//! default Windows install locations. The resolved path is cached per process.

use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{LazyLock, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

const G2P_CACHE_CAPACITY: usize = 4096;

struct G2pCache {
    entries: HashMap<(String, String), String>,
    eviction_order: VecDeque<(String, String)>,
}

impl G2pCache {
    fn new() -> Self {
        Self {
            entries: HashMap::with_capacity(512),
            eviction_order: VecDeque::with_capacity(512),
        }
    }

    fn get(&self, voice: &str, text: &str) -> Option<String> {
        self.entries
            .get(&(voice.to_string(), text.to_string()))
            .cloned()
    }

    fn insert(&mut self, voice: String, text: String, phonemes: String) {
        let key = (voice, text);
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.entries.entry(key.clone())
        {
            e.insert(phonemes);
            return;
        }
        if self.entries.len() >= G2P_CACHE_CAPACITY {
            let to_evict = G2P_CACHE_CAPACITY / 4;
            for _ in 0..to_evict {
                if let Some(old_key) = self.eviction_order.pop_front() {
                    self.entries.remove(&old_key);
                }
            }
        }
        self.eviction_order.push_back(key.clone());
        self.entries.insert(key, phonemes);
    }
}

static G2P_CACHE: LazyLock<RwLock<G2pCache>> = LazyLock::new(|| RwLock::new(G2pCache::new()));

/// Single-syllable rare ASCII sentinel tokens probed once when spawning
/// `EspeakDaemon`. Any multi-clause / general input is framed as
/// `{text}\n{sentinel}\n` so `phonemize` reads every clause emitted by
/// `espeak-ng` up to the known sentinel IPA line without stripping punctuation
/// or leaving unread clauses in the stdout pipe.
const SENTINEL_PRIMARY: &str = "zox";
const SENTINEL_SECONDARY: &str = "jux";

/// Upper bound (UTF-8 bytes) for inputs eligible for the zero-overhead
/// single-line fast path. Longer strings always use sentinel framing so any
/// internal `espeak-ng` clause wrap is drained completely.
const MAX_FAST_PATH_BYTES: usize = 120;

/// Maximum consecutive ASCII digits allowed on the fast path; longer digit
/// runs expand into long number phrases that may split internally.
const MAX_FAST_PATH_DIGIT_RUN: usize = 4;

/// Returns `true` only when `trimmed` is guaranteed to make `espeak-ng -q --ipa`
/// emit strictly one non-empty IPA line: short Latin/Vietnamese words and spaces
/// with at most one terminal `.` / `!` / `?` at the very end.
///
/// Everything else (commas, semicolons, colons, quotes, parentheses, ellipses,
/// internal periods, symbols, exotic scripts, or long inputs) takes the
/// sentinel-framed path that collects `0..N` clause lines cleanly.
fn is_guaranteed_single_clause(trimmed: &str) -> bool {
    if trimmed.is_empty() || trimmed.len() > MAX_FAST_PATH_BYTES {
        return false;
    }

    let body = match trimmed.chars().last() {
        Some('.' | '!' | '?') => {
            let without_last = &trimmed[..trimmed.len() - 1];
            match without_last.chars().last() {
                Some(prev) if is_fast_path_word_char(prev) => without_last,
                _ => return false,
            }
        }
        _ => trimmed,
    };

    let mut has_letter = false;
    let mut digit_run = 0usize;
    for ch in body.chars() {
        if ch == ' ' {
            digit_run = 0;
        } else if ch.is_alphabetic() && ch <= '\u{1EFF}' {
            has_letter = true;
            digit_run = 0;
        } else if ch.is_ascii_digit() {
            digit_run += 1;
            if digit_run > MAX_FAST_PATH_DIGIT_RUN {
                return false;
            }
        } else {
            return false;
        }
    }

    has_letter
}

fn is_fast_path_word_char(ch: char) -> bool {
    (ch.is_alphabetic() && ch <= '\u{1EFF}') || ch.is_ascii_digit()
}

/// Joins non-empty trimmed IPA lines emitted by `espeak-ng` with a single space,
/// preserving every clause in order.
fn join_ipa_lines(raw: &str) -> String {
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

struct EspeakDaemon {
    voice: String,
    child: Child,
    stdin: ChildStdin,
    rx: std::sync::mpsc::Receiver<Result<String, String>>,
    reader_thread: Option<std::thread::JoinHandle<()>>,
    sentinel_primary_ipa: String,
    sentinel_secondary_ipa: String,
}

impl EspeakDaemon {
    fn probe_sentinel(&mut self, token: &str, timeout: Duration) -> Result<String, String> {
        writeln!(self.stdin, "{}", token)
            .map_err(|e| format!("espeak sentinel write error: {}", e))?;
        self.stdin
            .flush()
            .map_err(|e| format!("espeak sentinel flush error: {}", e))?;
        match self.rx.recv_timeout(timeout) {
            Ok(Ok(line)) => {
                let trimmed = line.trim().to_string();
                if trimmed.is_empty() {
                    return Err(format!("espeak sentinel '{}' returned empty IPA", token));
                }
                Ok(trimmed)
            }
            Ok(Err(err)) => Err(err),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(format!(
                "espeak sentinel '{}' probe timed out after {:?}",
                token, timeout
            )),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err("espeak daemon reader thread disconnected during sentinel probe".to_string())
            }
        }
    }

    fn spawn(voice: &str) -> Result<Self, String> {
        let mut cmd = espeak_command();
        cmd.args(["-q", "--ipa", "-v", voice]);
        cmd.stdin(Stdio::piped());
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("espeak-ng daemon spawn failed: {}", e))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Failed to acquire espeak stdin".to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed to acquire espeak stdout".to_string())?;

        let (tx, rx) = std::sync::mpsc::channel();
        let voice_clone = voice.to_string();
        let reader_thread = std::thread::Builder::new()
            .name(format!("espeak-daemon-{}", voice_clone))
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => {
                            let _ = tx.send(Err(
                                "espeak daemon closed stdout unexpectedly (EOF)".to_string()
                            ));
                            break;
                        }
                        Ok(_) => {
                            if tx.send(Ok(line.clone())).is_err() {
                                break;
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(format!("espeak stdout read error: {}", e)));
                            break;
                        }
                    }
                }
            })
            .map_err(|e| format!("Failed to spawn espeak daemon reader thread: {}", e))?;

        let mut daemon = Self {
            voice: voice.to_string(),
            child,
            stdin,
            rx,
            reader_thread: Some(reader_thread),
            sentinel_primary_ipa: String::new(),
            sentinel_secondary_ipa: String::new(),
        };

        let probe_timeout = Duration::from_millis(2000);
        daemon.sentinel_primary_ipa = daemon.probe_sentinel(SENTINEL_PRIMARY, probe_timeout)?;
        daemon.sentinel_secondary_ipa = daemon.probe_sentinel(SENTINEL_SECONDARY, probe_timeout)?;

        Ok(daemon)
    }

    #[cfg(test)]
    fn phonemize(&mut self, text: &str) -> Result<String, String> {
        self.phonemize_with_timeout(text, daemon_timeout_from_env())
    }

    fn phonemize_with_timeout(&mut self, text: &str, timeout: Duration) -> Result<String, String> {
        let line = text.replace(['\r', '\n'], " ");
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Ok(String::new());
        }

        // Drain any stale messages from prior unexpected outputs
        while self.rx.try_recv().is_ok() {}

        // Fast path: guaranteed single-clause input emits strictly 1 IPA line
        // with zero extra sentinel work.
        if is_guaranteed_single_clause(trimmed) {
            writeln!(self.stdin, "{}", trimmed)
                .map_err(|e| format!("espeak stdin write error: {}", e))?;
            self.stdin
                .flush()
                .map_err(|e| format!("espeak stdin flush error: {}", e))?;

            return match self.rx.recv_timeout(timeout) {
                Ok(Ok(out_line)) => {
                    let trimmed_out = out_line.trim().to_string();
                    if trimmed_out.is_empty() {
                        return Err("espeak daemon returned empty output line".to_string());
                    }
                    Ok(trimmed_out)
                }
                Ok(Err(err)) => Err(err),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(format!(
                    "espeak daemon phonemize timed out after {:?}",
                    timeout
                )),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    Err("espeak daemon reader thread disconnected".to_string())
                }
            };
        }

        // General / multi-clause path: frame with a sentinel line so espeak-ng
        // emits one IPA line per clause (preserving punctuation prosody) and we
        // collect every clause up to the sentinel with zero pipe residue.
        let lower = trimmed.to_ascii_lowercase();
        let (sentinel_token, sentinel_ipa) = if !lower.contains(SENTINEL_PRIMARY) {
            (SENTINEL_PRIMARY, self.sentinel_primary_ipa.as_str())
        } else if !lower.contains(SENTINEL_SECONDARY) {
            (SENTINEL_SECONDARY, self.sentinel_secondary_ipa.as_str())
        } else {
            // Input literally contains both sentinels: run oneshot directly
            // without touching or resetting the healthy daemon pipe.
            return espeak_ipa_oneshot(&self.voice, trimmed);
        };

        write!(self.stdin, "{}\n{}\n", trimmed, sentinel_token)
            .map_err(|e| format!("espeak stdin write error: {}", e))?;
        self.stdin
            .flush()
            .map_err(|e| format!("espeak stdin flush error: {}", e))?;

        let deadline = Instant::now() + timeout;
        let mut clauses = Vec::new();
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!(
                    "espeak daemon phonemize timed out after {:?}",
                    timeout
                ));
            }
            match self.rx.recv_timeout(remaining) {
                Ok(Ok(out_line)) => {
                    let trimmed_out = out_line.trim();
                    if trimmed_out == sentinel_ipa {
                        return Ok(clauses.join(" "));
                    }
                    if !trimmed_out.is_empty() {
                        clauses.push(trimmed_out.to_string());
                    }
                }
                Ok(Err(err)) => return Err(err),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    return Err(format!(
                        "espeak daemon phonemize timed out after {:?}",
                        timeout
                    ));
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("espeak daemon reader thread disconnected".to_string());
                }
            }
        }
    }
}

impl Drop for EspeakDaemon {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        {
            let pid = self.child.id();
            let _ = Command::new("taskkill")
                .args(["/F", "/T", "/PID", &pid.to_string()])
                .output();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(handle) = self.reader_thread.take() {
            let _ = handle.join();
        }
    }
}

const DEFAULT_DAEMON_TIMEOUT_MS: u64 = 1500;

fn daemon_timeout_from(val: Option<&str>) -> Duration {
    val.and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_millis)
        .unwrap_or_else(|| Duration::from_millis(DEFAULT_DAEMON_TIMEOUT_MS))
}

fn daemon_timeout_from_env() -> Duration {
    let raw = std::env::var("LIVA_ESPEAK_DAEMON_TIMEOUT_MS").ok();
    daemon_timeout_from(raw.as_deref())
}

static ESPEAK_DAEMON: LazyLock<Mutex<Option<EspeakDaemon>>> = LazyLock::new(|| Mutex::new(None));

/// Test-only helper: return the OS PID of the currently active shared
/// `ESPEAK_DAEMON` child process (if any).
#[cfg(test)]
pub(crate) fn shared_daemon_pid_for_test() -> Option<u32> {
    let guard = ESPEAK_DAEMON.lock().ok()?;
    guard.as_ref().map(|d| d.child.id())
}

/// Test-only helper: terminate strictly the single child process owned by the
/// shared `ESPEAK_DAEMON` (by OS handle/PID, never by image name) while
/// intentionally keeping `Some(daemon)` in the slot so the next `espeak_ipa`
/// call observes a real broken pipe / EOF and exercises fault recovery.
///
/// Spawns a shared daemon for `voice` first if none is currently alive (e.g. if
/// a sibling test concurrently dropped `ESPEAK_DAEMON`). Never kills sibling
/// `EspeakDaemon` instances or unrelated `espeak-ng` processes.
#[cfg(test)]
pub(crate) fn kill_shared_daemon_child_by_pid_for_test(voice: &str) -> Result<u32, String> {
    let mut guard = ESPEAK_DAEMON
        .lock()
        .map_err(|_| "ESPEAK_DAEMON mutex poisoned".to_string())?;
    if guard.is_none() {
        *guard = Some(EspeakDaemon::spawn(voice)?);
    }
    let daemon = guard
        .as_mut()
        .ok_or_else(|| "shared espeak daemon unavailable".to_string())?;
    let pid = daemon.child.id();
    // Use `Child::kill()` (`TerminateProcess` on Windows / `SIGKILL` on Unix)
    // bound directly to this child's OS handle so no other `espeak-ng` process
    // can ever be terminated, and wait until termination completes so the next
    // call deterministically observes the broken pipe.
    let _ = daemon.child.kill();
    let _ = daemon.child.wait();
    Ok(pid)
}

fn resolve_espeak() -> PathBuf {
    if let Ok(p) = std::env::var("LIVA_ESPEAK_PATH") {
        let p = PathBuf::from(p);
        if p.exists() {
            return p;
        }
    }

    if Command::new("espeak-ng").arg("--version").output().is_ok() {
        return PathBuf::from("espeak-ng");
    }

    #[cfg(windows)]
    for candidate in [
        r"C:\Program Files\eSpeak NG\espeak-ng.exe",
        r"C:\Program Files (x86)\eSpeak NG\espeak-ng.exe",
    ] {
        let p = PathBuf::from(candidate);
        if p.exists() {
            return p;
        }
    }

    // Last resort: bare name — spawn will fail with a clear message.
    PathBuf::from("espeak-ng")
}

pub(crate) fn espeak_command() -> Command {
    static ESPEAK: OnceLock<PathBuf> = OnceLock::new();
    Command::new(ESPEAK.get_or_init(resolve_espeak))
}

/// Phonemize `text` to espeak IPA using the given espeak voice ("vi", "en-us").
///
/// Fast multi-tier resolution:
/// 1. In-memory thread-safe LRU/RwLock cache (`<0.01ms`).
/// 2. Persistent daemon stdin/stdout pipe (`<0.5ms`).
/// 3. One-shot subprocess execution with bounded timeout fallback.
pub(crate) fn espeak_ipa(voice: &str, text: &str) -> Result<String, String> {
    espeak_ipa_with_daemon_timeout(voice, text, daemon_timeout_from_env())
}

fn espeak_ipa_with_daemon_timeout(
    voice: &str,
    text: &str,
    daemon_timeout: Duration,
) -> Result<String, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }

    // 1. Fast path: check in-memory cache
    if let Some(cached) = G2P_CACHE.read().ok().and_then(|c| c.get(voice, trimmed)) {
        return Ok(cached);
    }

    // 2. Medium path: persistent daemon pipe
    let mut daemon_res: Result<String, String> = Err("Daemon uninitialized".to_string());
    if let Ok(mut daemon_opt) = ESPEAK_DAEMON.lock() {
        let needs_spawn = match &*daemon_opt {
            Some(d) => d.voice != voice,
            None => true,
        };

        if needs_spawn {
            *daemon_opt = EspeakDaemon::spawn(voice).ok();
        }

        if let Some(daemon) = daemon_opt.as_mut() {
            match daemon.phonemize_with_timeout(trimmed, daemon_timeout) {
                Ok(res) => {
                    daemon_res = Ok(res);
                }
                Err(err) => {
                    tracing::warn!(
                        "espeak daemon failed: {}; resetting daemon and attempting respawn",
                        err
                    );
                    *daemon_opt = None;

                    // Automatically attempt to respawn daemon
                    if let Ok(mut new_daemon) = EspeakDaemon::spawn(voice) {
                        match new_daemon.phonemize_with_timeout(trimmed, daemon_timeout) {
                            Ok(res) => {
                                daemon_res = Ok(res);
                                *daemon_opt = Some(new_daemon);
                            }
                            Err(e2) => {
                                tracing::warn!(
                                    "respawned espeak daemon also failed: {}; falling back to subprocess",
                                    e2
                                );
                                *daemon_opt = None;
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Fallback path: one-shot subprocess with timeout and taskkill
    let phonemes = match daemon_res {
        Ok(p) => p,
        Err(e) => {
            tracing::info!(
                "Daemon path unavailable ({}); invoking subprocess fallback",
                e
            );
            espeak_ipa_oneshot(voice, trimmed)?
        }
    };

    // Store in cache
    if let Ok(mut cache) = G2P_CACHE.write() {
        cache.insert(voice.to_string(), trimmed.to_string(), phonemes.clone());
    }

    Ok(phonemes)
}

/// One-shot subprocess fallback implementation with timeout and process tree cleanup.
///
/// Feeds UTF-8 text via `stdin` (not CLI argv) so Windows ANSI codepage
/// conversion never corrupts Vietnamese diacritics, and normalizes multi-clause
/// output with [`join_ipa_lines`] to match the daemon contract.
fn espeak_ipa_oneshot(voice: &str, text: &str) -> Result<String, String> {
    let timeout_secs = std::env::var("LIVA_ESPEAK_TIMEOUT_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(10);

    let mut cmd = espeak_command();
    cmd.args(["-q", "--ipa", "-v", voice])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("espeak-ng spawn failed: {}", e))?;

    let stdin_handle = child.stdin.take();
    let mut stdout_handle = child.stdout.take();
    let mut stderr_handle = child.stderr.take();

    let payload = format!("{}\n", text.replace(['\r', '\n'], " ").trim());
    let stdin_thread = std::thread::spawn(move || {
        if let Some(mut input) = stdin_handle {
            let _ = input.write_all(payload.as_bytes());
            let _ = input.flush();
        }
    });
    let stdout_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut out) = stdout_handle.take() {
            let _ = out.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut err) = stderr_handle.take() {
            let _ = err.read_to_end(&mut buf);
        }
        buf
    });

    let timeout = Duration::from_secs(timeout_secs);
    let start = Instant::now();
    let poll_interval = Duration::from_millis(10);

    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let _ = stdin_thread.join();
                let stdout = stdout_thread.join().unwrap_or_default();
                let stderr = stderr_thread.join().unwrap_or_default();

                if !status.success() {
                    return Err(format!(
                        "espeak-ng exited with {}: {}",
                        status,
                        String::from_utf8_lossy(&stderr)
                    ));
                }

                return Ok(join_ipa_lines(&String::from_utf8_lossy(&stdout)));
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    tracing::warn!(
                        "espeak-ng xử lý IPA quá hạn {}s; tiến hành huỷ cây tiến trình",
                        timeout_secs
                    );
                    #[cfg(target_os = "windows")]
                    {
                        let pid = child.id();
                        let _ = Command::new("taskkill")
                            .args(["/F", "/T", "/PID", &pid.to_string()])
                            .output();
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = stdin_thread.join();
                    let _ = stdout_thread.join();
                    let _ = stderr_thread.join();
                    return Err(format!(
                        "espeak-ng phonemization timed out after {}s",
                        timeout_secs
                    ));
                }
                std::thread::sleep(poll_interval);
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdin_thread.join();
                let _ = stdout_thread.join();
                let _ = stderr_thread.join();
                return Err(format!("espeak-ng wait failed: {}", e));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_espeak_empty_input() {
        let res1 = espeak_ipa("vi", "").expect("empty text");
        assert_eq!(res1, "");
        let res2 = espeak_ipa("vi", "   \t\n  ").expect("whitespace text");
        assert_eq!(res2, "");
    }

    #[test]
    fn test_g2p_cache_eviction() {
        let mut cache = G2pCache::new();
        for i in 0..G2P_CACHE_CAPACITY + 10 {
            cache.insert(
                "vi".to_string(),
                format!("word_{}", i),
                format!("ipa_{}", i),
            );
        }
        // Cache should be bounded and not exceed capacity
        assert!(cache.entries.len() <= G2P_CACHE_CAPACITY);
        // Latest entry should be present
        assert_eq!(
            cache.get("vi", &format!("word_{}", G2P_CACHE_CAPACITY + 9)),
            Some(format!("ipa_{}", G2P_CACHE_CAPACITY + 9))
        );
        // Oldest entry (word_0) should have been evicted
        assert_eq!(cache.get("vi", "word_0"), None);
    }

    /// Env var opting into strict wall-clock perf assertions in debug builds
    /// (`LIVA_ENFORCE_PERF_ASSERTS=1`). In release builds (`!cfg!(debug_assertions)`),
    /// wall-clock timing thresholds are always enforced (precedent `d44cfd14`).
    const PERF_ASSERTS_ENV: &str = "LIVA_ENFORCE_PERF_ASSERTS";

    fn should_enforce_perf_asserts_from(debug_assertions: bool, env_val: Option<&str>) -> bool {
        if !debug_assertions {
            return true;
        }
        matches!(
            env_val.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
            Some("1" | "true" | "yes" | "on")
        )
    }

    fn should_enforce_perf_asserts() -> bool {
        let env_val = std::env::var(PERF_ASSERTS_ENV).ok();
        should_enforce_perf_asserts_from(cfg!(debug_assertions), env_val.as_deref())
    }

    #[test]
    fn test_espeak_perf_assert_gate_enforces_in_release_or_env_override() {
        assert!(should_enforce_perf_asserts_from(false, None));
        assert!(should_enforce_perf_asserts_from(false, Some("0")));
        assert!(!should_enforce_perf_asserts_from(true, None));
        assert!(!should_enforce_perf_asserts_from(true, Some("")));
        assert!(!should_enforce_perf_asserts_from(true, Some("0")));
        assert!(!should_enforce_perf_asserts_from(true, Some("false")));
        assert!(should_enforce_perf_asserts_from(true, Some("1")));
        assert!(should_enforce_perf_asserts_from(true, Some("true")));
        assert!(should_enforce_perf_asserts_from(true, Some("YES")));
        assert!(should_enforce_perf_asserts_from(true, Some(" on ")));
    }

    #[test]
    fn test_espeak_ipa_caching_and_sub_millisecond_latency() {
        let phrase = "xin chào việt nam";
        let first_res = match espeak_ipa("vi", phrase) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("skip: espeak-ng not available in test environment: {}", e);
                return;
            }
        };
        assert!(!first_res.is_empty());

        // Structural cache-hit invariant always runs (debug & release): prove the
        // entry was populated in `G2P_CACHE` so the second call hits memory.
        let cached_entry = G2P_CACHE
            .read()
            .expect("G2P_CACHE read lock")
            .get("vi", phrase);
        assert_eq!(
            cached_entry.as_deref(),
            Some(first_res.as_str()),
            "First espeak_ipa call must populate G2P_CACHE"
        );

        // Second call hits the cache; wall-clock `< 200µs` contract is enforced in
        // release builds or when `LIVA_ENFORCE_PERF_ASSERTS=1` (precedent `d44cfd14`).
        let start = Instant::now();
        let cached_res = espeak_ipa("vi", phrase).expect("cached phonemes");
        let elapsed = start.elapsed();

        assert_eq!(first_res, cached_res, "Cached IPA must match first result");
        if should_enforce_perf_asserts() {
            assert!(
                elapsed < Duration::from_micros(200),
                "Cached G2P lookup took {:?}, expected < 0.2ms",
                elapsed
            );
        } else {
            eprintln!(
                "skipping debug wall-clock perf assert (cached G2P took {:?}); run --release or set {}=1 to enforce",
                elapsed, PERF_ASSERTS_ENV
            );
        }
    }

    #[test]
    fn test_espeak_concurrency() {
        let handles: Vec<_> = (0..4)
            .map(|t_id| {
                std::thread::spawn(move || {
                    let phrase = format!("cụm từ kiểm thử {}", t_id);
                    let res = espeak_ipa("vi", &phrase);
                    if let Ok(phonemes) = res {
                        assert!(!phonemes.is_empty());
                        // Subsequent query in same thread
                        let cached = espeak_ipa("vi", &phrase).expect("cached");
                        assert_eq!(phonemes, cached);
                    }
                })
            })
            .collect();

        for h in handles {
            h.join().expect("thread joined successfully");
        }
    }

    #[test]
    fn test_espeak_daemon_respawn_after_crash_or_drop() {
        let phrase = "tự động khởi động lại tiến trình daemon";
        let res1 = match espeak_ipa("vi", phrase) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("skip: espeak-ng not available in test environment: {}", e);
                return;
            }
        };
        assert!(!res1.is_empty());

        // Simulate daemon death by acquiring lock and setting to None
        if let Ok(mut daemon_opt) = ESPEAK_DAEMON.lock() {
            *daemon_opt = None;
        }

        // Fresh phrase not in cache to force daemon execution
        let fresh_phrase = "kiểm tra tiến trình mới được tái sinh";
        let res2 = espeak_ipa("vi", fresh_phrase);
        assert!(
            res2.is_ok(),
            "EspeakDaemon must automatically respawn and succeed"
        );
    }

    #[test]
    fn test_espeak_daemon_timeout_protection_and_fallback() {
        // Pure unit coverage for LIVA_ESPEAK_DAEMON_TIMEOUT_MS parsing without
        // mutating process-global environment variables across parallel tests.
        assert_eq!(daemon_timeout_from(None), Duration::from_millis(1500));
        assert_eq!(daemon_timeout_from(Some("1")), Duration::from_millis(1));
        assert_eq!(
            daemon_timeout_from(Some(" 250 ")),
            Duration::from_millis(250)
        );
        assert_eq!(
            daemon_timeout_from(Some("invalid")),
            Duration::from_millis(1500)
        );

        let phrase = "thử nghiệm cơ chế quá hạn thời gian của daemon";
        // Pass an extremely short timeout (1ms) directly without mutating env
        // vars so sibling tests running in parallel are never poisoned.
        let res = espeak_ipa_with_daemon_timeout("vi", phrase, Duration::from_millis(1));
        if let Ok(p) = res {
            assert!(!p.is_empty());
        }
    }

    #[test]
    fn test_kill_shared_daemon_by_pid_does_not_affect_sibling_daemon() {
        let mut sibling = match EspeakDaemon::spawn("vi") {
            Ok(d) => d,
            Err(e) => {
                eprintln!("skip: espeak-ng not available: {}", e);
                return;
            }
        };
        let sibling_pid = sibling.child.id();
        let baseline = sibling.phonemize("mặt trời").expect("sibling baseline");

        // Ensure the shared daemon is running with its own distinct child PID.
        let _ = espeak_ipa("vi", "c48 khởi động daemon chung").expect("shared warmup");
        let killed_pid =
            kill_shared_daemon_child_by_pid_for_test("vi").expect("kill shared daemon by PID");
        assert_ne!(
            killed_pid, sibling_pid,
            "shared daemon PID must be distinct from sibling daemon PID"
        );

        // Give the OS a moment to deliver any signals/EOF if an image-name kill
        // were mistakenly used, then prove the sibling daemon is completely unharmed.
        std::thread::sleep(Duration::from_millis(30));
        assert!(
            sibling.rx.try_recv().is_err(),
            "sibling daemon pipe must receive zero unexpected EOF/stale lines"
        );
        assert!(
            matches!(sibling.child.try_wait(), Ok(None)),
            "sibling daemon child process must still be alive"
        );
        let after_kill = sibling
            .phonemize("mặt trời")
            .expect("sibling daemon must still work after killing shared daemon");
        assert_eq!(after_kill, baseline);

        // Shared daemon must recover transparently and respawn with a new PID.
        let recovered = espeak_ipa("vi", "c48 phục hồi daemon chung sau khi giết theo pid")
            .expect("shared daemon recovery");
        assert!(!recovered.is_empty());
        assert_ne!(
            shared_daemon_pid_for_test(),
            Some(killed_pid),
            "shared daemon must not keep the terminated PID"
        );
    }

    #[test]
    fn test_espeak_multiline_vietnamese_and_english_clauses() {
        let mut vi_daemon = match EspeakDaemon::spawn("vi") {
            Ok(d) => d,
            Err(e) => {
                eprintln!("skip: espeak-ng not available: {}", e);
                return;
            }
        };
        let vi_c1 = vi_daemon.phonemize("Xin chào").expect("vi clause 1");
        let vi_c3 = vi_daemon
            .phonemize("hôm nay trời rất đẹp")
            .expect("vi clause 3");
        let vi_multi = vi_daemon
            .phonemize("Xin chào, tôi là trợ lý, hôm nay trời rất đẹp.")
            .expect("vi multi-clause");
        assert!(
            vi_multi.contains(vi_c1.trim()) && vi_multi.contains(vi_c3.trim()),
            "Vietnamese multi-clause IPA must include first and last clauses; got={:?}, c1={:?}, c3={:?}",
            vi_multi,
            vi_c1,
            vi_c3
        );

        let mut en_daemon = EspeakDaemon::spawn("en-us").expect("spawn en-us daemon");
        let en_c1 = en_daemon.phonemize("Hello").expect("en clause 1");
        let en_c3 = en_daemon
            .phonemize("your local desktop assistant")
            .expect("en clause 3");
        let en_multi = en_daemon
            .phonemize("Hello, I am LIVA, your local desktop assistant.")
            .expect("en multi-clause");
        assert!(
            en_multi.contains(en_c1.trim()) && en_multi.contains(en_c3.trim()),
            "English multi-clause IPA must include first and last clauses; got={:?}, c1={:?}, c3={:?}",
            en_multi,
            en_c1,
            en_c3
        );
    }

    #[test]
    fn test_espeak_consecutive_calls_leave_zero_stale_lines_in_pipe() {
        let mut daemon = match EspeakDaemon::spawn("vi") {
            Ok(d) => d,
            Err(e) => {
                eprintln!("skip: espeak-ng not available: {}", e);
                return;
            }
        };
        let expected_next = daemon.phonemize("mặt trời").expect("baseline mặt trời");

        // 1. After a multi-clause query returns, wait briefly for espeak-ng to finish flushing
        //    and assert ZERO unread lines leaked into the daemon channel.
        let _ = daemon
            .phonemize("một, hai, ba, bốn, năm.")
            .expect("multi-clause");
        std::thread::sleep(Duration::from_millis(30));
        let leaked_line = daemon.rx.try_recv().ok();
        assert!(
            leaked_line.is_none(),
            "Unread stale line leaked into daemon pipe after multi-clause call: {:?}",
            leaked_line
        );

        // 2. Immediately run 10 back-to-back pairs (long multi-clause -> "mặt trời")
        //    and assert every single follow-up returns exact ground-truth IPA.
        for i in 0..10 {
            let multi = format!(
                "câu số {}, hôm nay trời đẹp, gió nhẹ, nắng vàng, chim hót, nước trong.",
                i
            );
            let _ = daemon.phonemize(&multi).expect("back-to-back multi");
            let next = daemon.phonemize("mặt trời").expect("back-to-back next");
            assert_eq!(
                next, expected_next,
                "Iteration {} leaked stale clause into follow-up call",
                i
            );
        }
    }

    #[test]
    fn test_is_guaranteed_single_clause_and_join_ipa_lines() {
        assert!(is_guaranteed_single_clause("xin chào việt nam"));
        assert!(is_guaranteed_single_clause("Cảm ơn bạn."));
        assert!(is_guaranteed_single_clause("Hello world 2026!"));
        assert!(is_guaranteed_single_clause("Có khỏe không?"));

        // Any clause separator, ellipsis, quotes, parens, long digits, or long text -> sentinel path
        assert!(!is_guaranteed_single_clause(""));
        assert!(!is_guaranteed_single_clause("..."));
        assert!(!is_guaranteed_single_clause("Xin chào, tôi là LIVA."));
        assert!(!is_guaranteed_single_clause("Một; hai: ba!"));
        assert!(!is_guaranteed_single_clause("Dr. Smith went home."));
        assert!(!is_guaranteed_single_clause("123456789"));
        assert!(!is_guaranteed_single_clause("こんにちは世界"));
        assert!(!is_guaranteed_single_clause(&"a ".repeat(80)));

        assert_eq!(
            join_ipa_lines("  sˈi1n tʃˈaː2w \r\n\n t̪ˈo1j lˌaː2  \n"),
            "sˈi1n tʃˈaː2w t̪ˈo1j lˌaː2"
        );
        assert_eq!(join_ipa_lines("  \r\n  "), "");
    }

    #[test]
    fn test_espeak_punctuation_only_and_sentinel_collision_safety() {
        let mut daemon = match EspeakDaemon::spawn("vi") {
            Ok(d) => d,
            Err(e) => {
                eprintln!("skip: espeak-ng not available: {}", e);
                return;
            }
        };
        let expected_next = daemon.phonemize("mặt trời").expect("baseline");

        // Punctuation-only produces empty IPA without desyncing the daemon
        let punct = daemon.phonemize("...").expect("punctuation-only");
        assert_eq!(punct, "");
        assert_eq!(
            daemon.phonemize("mặt trời").expect("after punctuation"),
            expected_next
        );

        // Text literally containing the primary sentinel ("zox") switches to secondary sentinel
        let with_primary = daemon
            .phonemize("zox, xin chào việt nam.")
            .expect("input containing primary sentinel");
        let tail_ipa = daemon.phonemize("xin chào việt nam").expect("tail ipa");
        assert!(
            with_primary.contains(tail_ipa.trim()),
            "Input containing primary sentinel must still return all clauses; got={:?}",
            with_primary
        );
        assert_eq!(
            daemon.phonemize("mặt trời").expect("after sentinel text"),
            expected_next
        );

        // Text containing BOTH sentinels falls back cleanly to oneshot without corrupting daemon
        let with_both = daemon
            .phonemize("zox, jux, xin chào việt nam.")
            .expect("input containing both sentinels");
        assert!(
            with_both.contains(tail_ipa.trim()),
            "Input containing both sentinels must return full IPA via oneshot; got={:?}",
            with_both
        );
        assert_eq!(
            daemon.phonemize("mặt trời").expect("after both sentinels"),
            expected_next
        );
    }
}
