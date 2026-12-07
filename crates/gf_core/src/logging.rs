//! Tracing setup.
//!
//! Logging must never take the process down, so initialisation is idempotent
//! and never panics: if a subscriber is already installed, or a filter string
//! is invalid, this falls back instead of failing.

use tracing_subscriber::EnvFilter;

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
}
