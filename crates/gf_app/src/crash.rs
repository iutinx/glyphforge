//! The crash hook (docs/architecture.md 12.3).
//!
//! A panic in a game writes a crash log next to the other logs — the
//! panic's message, its place in the code, and the tail of the log
//! buffer — and then carries on panicking, so the normal reporting and
//! the exit code are untouched. The hook is a best effort, never a
//! second failure: if the log cannot be written, the panic still runs
//! its course and the reason is on stderr.

use std::panic;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use gf_core::logging::{LogBuffer, LogLevel};

/// How many log lines a crash log keeps.
const LOG_TAIL: usize = 200;

/// Installs the crash hook.
///
/// Call it once, before the app runs. `logs_dir` is where the logs live
/// (the platform's `Logs` directory, via `PlatformFs`); without one the
/// hook is not installed — there is nowhere useful to write. The
/// `log_buffer` is the editor's tee, when there is one; its last lines
/// are what the crash log carries.
pub fn install_crash_hook(log_buffer: Option<LogBuffer>, logs_dir: Option<PathBuf>) {
    let Some(logs_dir) = logs_dir else {
        return;
    };
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        write_crash_log(&logs_dir, log_buffer.as_ref(), info);
        previous(info);
    }));
}

/// Writes one crash log. Best effort: an error is a warning, not a panic.
fn write_crash_log(
    logs_dir: &Path,
    log_buffer: Option<&LogBuffer>,
    info: &panic::PanicHookInfo<'_>,
) {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let path = logs_dir.join(format!("crash-{secs}.log"));
    // The directory may not exist yet — the first crash is often the
    // first thing that ever wants it.
    if let Err(error) = std::fs::create_dir_all(logs_dir) {
        tracing::warn!(%error, dir = %logs_dir.display(), "the logs directory could not be made");
        return;
    }

    let payload = info
        .payload()
        .downcast_ref::<&str>()
        .map(|s| (*s).to_string())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_string());
    let place = info.location().map_or_else(
        || "unknown place".to_string(),
        |l| format!("{}:{}", l.file(), l.line()),
    );
    let thread = std::thread::current()
        .name()
        .unwrap_or("<unnamed>")
        .to_string();

    let mut report = String::new();
    report.push_str("Glyphforge crash log\n");
    report.push_str("====================\n");
    report.push_str("panic: ");
    report.push_str(&payload);
    report.push('\n');
    report.push_str("place: ");
    report.push_str(&place);
    report.push('\n');
    report.push_str("thread: ");
    report.push_str(&thread);
    report.push('\n');

    if let Some(buffer) = log_buffer {
        report.push_str("\n--- last log lines ---\n");
        let snapshot = buffer.snapshot();
        let start = snapshot.len().saturating_sub(LOG_TAIL);
        for entry in &snapshot[start..] {
            let level = match entry.level {
                LogLevel::Error => "ERROR",
                LogLevel::Warn => "WARN",
                LogLevel::Info => "INFO",
                LogLevel::Debug => "DEBUG",
                LogLevel::Trace => "TRACE",
            };
            report.push_str(level);
            report.push(' ');
            report.push_str(&entry.message);
            report.push('\n');
        }
    }

    if let Err(error) = std::fs::write(&path, report) {
        tracing::warn!(%error, path = %path.display(), "the crash log could not be written");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The panic hook is process-global, so the test of it runs alone.
    static CRASH_HOOK_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn a_panic_writes_a_crash_log_with_the_log_tail() {
        let _guard = CRASH_HOOK_LOCK.lock().expect("the hook lock");
        let dir = std::env::temp_dir().join("gf_crash_hook_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("the logs dir");

        let buffer = LogBuffer::new();
        buffer.push(LogLevel::Info, "the line before the crash");

        install_crash_hook(Some(buffer), Some(dir.clone()));

        let result = std::panic::catch_unwind(|| {
            panic!("the test panic of the crash hook");
        });
        assert!(result.is_err(), "the panic still panics");

        let mut logs: Vec<PathBuf> = std::fs::read_dir(&dir)
            .expect("the logs dir is read")
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| {
                path.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("crash-"))
            })
            .collect();
        assert!(!logs.is_empty(), "a crash log was written");
        logs.sort();
        let written =
            std::fs::read_to_string(logs.last().expect("one log")).expect("the log is read");
        assert!(
            written.contains("the test panic of the crash hook"),
            "the panic is in it"
        );
        assert!(
            written.contains("the line before the crash"),
            "the log tail is in it"
        );

        // Leave no hook behind that would write into the temp dir if a
        // later test panics.
        let _ = std::fs::remove_dir_all(&dir);
        panic::set_hook(Box::new(|info| {
            eprintln!("panic: {info}");
        }));
    }
}
