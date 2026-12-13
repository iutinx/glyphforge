//! Tracing setup.
//!
//! Logging must never take the process down, so initialisation is idempotent
//! and never panics: if a subscriber is already installed, or a filter string
//! is invalid, this falls back instead of failing.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;

/// Maximum number of log lines retained in [`LogBuffer`].
pub const MAX_LOG_ENTRIES: usize = 2_000;

/// Severity level parsed from a formatted tracing line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    /// Trace-level diagnostic.
    Trace,
    /// Debug-level diagnostic.
    Debug,
    /// Informational message.
    Info,
    /// Recoverable warning.
    Warn,
    /// Error message.
    Error,
}

/// One captured log line in [`LogBuffer`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogEntry {
    /// Monotonic sequence number.
    pub sequence: u64,
    /// Parsed severity level.
    pub level: LogLevel,
    /// Formatted log message line.
    pub message: String,
}

#[derive(Default)]
struct LogBufferInner {
    next_sequence: u64,
    entries: VecDeque<LogEntry>,
}

/// Thread-safe ring buffer capturing formatted `tracing` output for the editor console.
#[derive(Clone, Default)]
pub struct LogBuffer {
    inner: Arc<Mutex<LogBufferInner>>,
}

impl LogBuffer {
    /// Creates an empty log buffer.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a line to the ring buffer, evicting the oldest entry if at capacity.
    pub fn push(&self, level: LogLevel, message: impl Into<String>) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let sequence = inner.next_sequence;
        inner.next_sequence = inner.next_sequence.saturating_add(1);
        if inner.entries.len() >= MAX_LOG_ENTRIES {
            inner.entries.pop_front();
        }
        inner.entries.push_back(LogEntry {
            sequence,
            level,
            message: message.into(),
        });
    }

    /// Returns a snapshot of all currently buffered entries.
    #[must_use]
    pub fn snapshot(&self) -> Vec<LogEntry> {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.entries.iter().cloned().collect()
    }

    /// Clears all buffered entries.
    pub fn clear(&self) {
        let mut inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.entries.clear();
    }

    /// Number of entries currently stored.
    #[must_use]
    pub fn len(&self) -> usize {
        let inner = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        inner.entries.len()
    }

    /// Returns `true` when the buffer has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Clone)]
struct TeeMakeWriter {
    buffer: LogBuffer,
}

struct TeeWriter {
    buffer: LogBuffer,
    pending: Vec<u8>,
}

impl<'a> MakeWriter<'a> for TeeMakeWriter {
    type Writer = TeeWriter;

    fn make_writer(&'a self) -> Self::Writer {
        TeeWriter {
            buffer: self.buffer.clone(),
            pending: Vec::with_capacity(128),
        }
    }
}

impl Write for TeeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        io::stderr().write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stderr().flush()
    }
}

impl Drop for TeeWriter {
    fn drop(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(&self.pending);
        for line in text.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                let level = parse_level(trimmed);
                self.buffer.push(level, trimmed.to_owned());
            }
        }
    }
}

fn parse_level(line: &str) -> LogLevel {
    if line.contains(" ERROR ") || line.starts_with("ERROR ") {
        LogLevel::Error
    } else if line.contains(" WARN ") || line.starts_with("WARN ") {
        LogLevel::Warn
    } else if line.contains(" DEBUG ") || line.starts_with("DEBUG ") {
        LogLevel::Debug
    } else if line.contains(" TRACE ") || line.starts_with("TRACE ") {
        LogLevel::Trace
    } else {
        LogLevel::Info
    }
}

/// Installs the global tracing subscriber.
///
/// The filter is read from `RUST_LOG` when that variable holds a valid
/// filter; otherwise `default_filter` is used (for example `"info"` or
/// `"gf_sim=debug,warn"`). An invalid `default_filter` falls back to `"info"`.
/// Output goes to standard error.
///
/// Returns `true` if this call installed the subscriber and `false` if one
/// was already installed. Never panics.
pub fn init(default_filter: &str) -> bool {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::try_new(default_filter).unwrap_or_else(|_| EnvFilter::new("info"))
    });

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init()
        .is_ok()
}

/// Installs the global tracing subscriber, teeing formatted log lines to both
/// standard error and `buffer` (with ANSI codes disabled so lines are clean in UI).
///
/// Returns `true` if this call installed the subscriber and `false` if one
/// was already installed. Never panics.
#[must_use]
pub fn init_with_buffer(default_filter: &str, buffer: LogBuffer) -> bool {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        EnvFilter::try_new(default_filter).unwrap_or_else(|_| EnvFilter::new("info"))
    });

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(TeeMakeWriter { buffer })
        .try_init()
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_is_idempotent() {
        assert!(init("info"), "the first call should install the subscriber");
        assert!(
            !init("info"),
            "the second call should report an existing subscriber"
        );
    }

    #[test]
    fn log_buffer_evicts_oldest_at_capacity() {
        let buffer = LogBuffer::new();
        for i in 0..(MAX_LOG_ENTRIES + 5) {
            buffer.push(LogLevel::Info, format!("line {i}"));
        }
        assert_eq!(buffer.len(), MAX_LOG_ENTRIES);
        let snap = buffer.snapshot();
        assert_eq!(snap[0].message, "line 5");
        assert_eq!(snap[0].sequence, 5);
        buffer.clear();
        assert!(buffer.is_empty());
    }
}
