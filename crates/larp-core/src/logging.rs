//! One tracing setup for every binary.
//!
//! Filter with `LARP_LOG` (falls back to `RUST_LOG`), e.g.
//! `LARP_LOG=larp_loader=trace,info` or `LARP_LOG=debug`; every build logs
//! down to the level the filter asks for. Without a filter a plain release
//! build logs info and above, and a build with the `diagnostics` feature
//! the layer's own debug lines too. That feature also compiles in reports
//! and counters a plain release build leaves out, so `LARP_LOG=debug`
//! shows fewer lines there.
//!
//! # Levels
//!
//! - `error`: something failed and has consequences the layer cannot
//!   cover (the device is removed, a call with no fallback fails).
//! - `warn`: something went wrong or is not supported and the layer fell
//!   back in a way that may show (a feature refused, a file missing, a view
//!   left null). Once per kind, with a count if it repeats; never for an
//!   expected event.
//! - `info`, what a release build shows by default: what is running
//!   (build, console, title, device, the settings and switches in effect,
//!   the upscaler), milestones (the world is running, the title exited),
//!   and the periodic frame line with the presents' timing. A few dozen
//!   lines at the start, then a few lines each report.
//! - `debug`, what a diagnostics build shows by default: the periodic
//!   reports of counters, once-per-kind notes, the debugging switches'
//!   states, and events that come at most a few hundred times a run.
//! - `trace`: one line per object, call or frame beyond that; shown only
//!   when `LARP_LOG` asks for it.
//!
//! # Form
//!
//! - A message starts with its subject and a colon (`copy queue: ...`,
//!   `pipelines: ...`): the thing it is about, in plain words, not the
//!   module, which the target already names.
//! - Then what happened, in plain words. A report says what it counts and
//!   over what (`per frame`, `since the last line`).
//! - Every number has a label and a unit (`sent 12.3 MB/frame`,
//!   `waited 0.4 ms`); identifiers are fields (`hash=...`).
//! - No history and no commentary: no "as before", run names, or why the
//!   code is as it is. That is for comments.
//! - A count that shows a wrong premise when it is not 0 says `expected 0`.
//! - A long report continues on lines indented two spaces; no line much
//!   past 200 characters.

use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The filter without `LARP_LOG`: info, and in a diagnostics build the
/// debug lines of the layer's own crates (every target starting `larp`).
const DEFAULT: &str = if cfg!(feature = "diagnostics") {
    "info,larp=debug"
} else {
    "info"
};

/// The filter for the value of `LARP_LOG` (or `RUST_LOG`): that value
/// where it is a filter, else [`DEFAULT`]. It alone sets the most verbose
/// level logged, so at the default a `debug!` or `trace!` costs a release
/// build only tracing's check of that level.
fn filter(value: Option<&str>) -> EnvFilter {
    value
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new(DEFAULT))
}

/// The layer's subscriber for that value: the filter, and lines with their
/// target to stderr.
fn subscriber(value: Option<&str>) -> impl tracing::Subscriber + Send + Sync {
    tracing_subscriber::registry().with(filter(value)).with(
        tracing_subscriber::fmt::layer()
            .with_target(true)
            .with_writer(std::io::stderr),
    )
}

pub fn init() {
    let value = std::env::var("LARP_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .ok();
    let _ = subscriber(value.as_deref()).try_init();
}

#[cfg(test)]
mod tests {
    use tracing::Subscriber;
    use tracing::level_filters::LevelFilter;

    use super::subscriber;

    /// The most verbose level the layer's subscriber logs for a value of
    /// `LARP_LOG`: what tracing's macros check first.
    fn most_verbose(value: Option<&str>) -> Option<LevelFilter> {
        subscriber(value).max_level_hint()
    }

    #[test]
    fn larp_log_sets_the_most_verbose_level_in_every_build() {
        let default = if cfg!(feature = "diagnostics") {
            LevelFilter::DEBUG
        } else {
            LevelFilter::INFO
        };
        assert_eq!(most_verbose(None), Some(default));
        assert_eq!(most_verbose(Some("debug")), Some(LevelFilter::DEBUG));
        assert_eq!(most_verbose(Some("trace")), Some(LevelFilter::TRACE));
        assert_eq!(
            most_verbose(Some("larp_loader=trace,info")),
            Some(LevelFilter::TRACE)
        );
        assert_eq!(most_verbose(Some("warn")), Some(LevelFilter::WARN));
        // A value that is no filter leaves the default.
        assert_eq!(most_verbose(Some("larp=loud")), Some(default));
    }
}
