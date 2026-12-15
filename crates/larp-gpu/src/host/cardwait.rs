use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Off,
    Report,
    Watchdog,
}

pub(super) fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(
        || match std::env::var("LARP_CARD_WAIT").as_deref().map(str::trim) {
            Ok("0" | "off") => Mode::Off,
            Ok("report") => Mode::Report,
            _ => Mode::Watchdog,
        },
    )
}

fn bound() -> Option<Duration> {
    static SECONDS: OnceLock<u64> = OnceLock::new();
    let seconds = *SECONDS.get_or_init(|| {
        std::env::var("LARP_CARD_WAIT_BOUND_S")
            .ok()
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(30)
    });
    (seconds != 0).then(|| Duration::from_secs(seconds))
}

/// A wait that ended after this long is said in the log ("card wait
/// ended"), and with [`removed_check`] the device is asked whether it was
/// removed. A GPU timeout is found by Windows after its `TdrDelay` (2 s
/// by default), so a wait that ended because the card was reset has
/// lasted about that long or more; a wait in a working run that long is
/// rare, so the question costs nothing in a frame that was not already
/// held up.
const LATE: Duration = Duration::from_secs(1);

fn late(elapsed: Duration) -> bool {
    elapsed >= LATE
}

/// `LARP_CARD_WAIT_REMOVED=1`: after a wait that ended late ([`LATE`]),
/// ask the device whether it was removed, with a log line before and after
/// the question, and on a removal end the run through `fail` (the removal
/// reason, device-removed data, the flights still in the line, the learned
/// list). Off by default. When a GPU timeout ends a wait, the card's
/// fences are set and the wait ends as if the work were done; what the
/// thread does next is a D3D12 call. On RX 7900 cards (larp-amd issues
/// 1431, 1333, 1176) the relay's next call did not return before the
/// title's watchdog, and nothing named the programs.
fn removed_check() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| larp_core::switch::on("LARP_CARD_WAIT_REMOVED"))
}

/// The question of a wait's slice, `ask`; with [`removed_check`], an answer
/// that took 100 ms or more is said, so that a log shows whether the
/// question itself is what does not return.
fn asked_in_time<T>(what: &str, ask: impl FnOnce() -> T) -> T {
    if !removed_check() {
        return ask();
    }
    let asked = Instant::now();
    let answer = ask();
    let ms = asked.elapsed().as_millis() as u64;
    if ms >= 100 {
        tracing::warn!(
            what,
            ms,
            "card wait: the device's removal question took long (LARP_CARD_WAIT_REMOVED)"
        );
    }
    answer
}

/// [`removed_check`] after a wait for `what` that ended after `elapsed`.
fn ask_removed(what: &str, elapsed: Duration) {
    let Some(host) = super::host() else {
        return;
    };
    tracing::warn!(
        what,
        "card wait ended late: asking the device whether it was removed (LARP_CARD_WAIT_REMOVED)"
    );
    let asked = Instant::now();
    // SAFETY: a plain query on the live device, as in the wait's slices.
    let reason = unsafe { host.device.GetDeviceRemovedReason() };
    let ms = asked.elapsed().as_millis() as u64;
    match reason {
        Ok(()) => tracing::warn!(what, ms, "card wait ended late: the device was not removed"),
        Err(e) => {
            tracing::error!(
                what,
                ms,
                "card wait ended late: the device was removed ({e})"
            );
            super::fail(format_args!(
                "host GPU device removed while waiting for {what} (the wait ended after {} ms)",
                elapsed.as_millis()
            ));
        }
    }
}

/// Waits in one-second slices so removal and a stuck GPU are recognized
/// before the title's own watchdog times out.
pub(super) fn wait(event: HANDLE, what: &str, on_slow: impl FnOnce()) {
    let mode = mode();
    let start = Instant::now();
    let bound = bound();
    let mut on_slow = Some(on_slow);
    loop {
        let slice = if mode == Mode::Watchdog {
            1000
        } else {
            INFINITE
        };
        // SAFETY: the caller owns this event for the duration of the wait.
        let result = unsafe { WaitForSingleObject(event, slice) };
        if result == WAIT_OBJECT_0 {
            let elapsed = start.elapsed();
            if late(elapsed) {
                tracing::warn!(what, ms = elapsed.as_millis() as u64, "card wait ended");
                if removed_check() {
                    ask_removed(what, elapsed);
                }
            }
            return;
        }
        if result != WAIT_TIMEOUT {
            super::fail(format_args!(
                "card wait for {what} failed ({:#x})",
                result.0
            ));
        }
        // SAFETY: a plain query on the live device.
        if let Some(host) = super::host()
            && asked_in_time(what, || unsafe { host.device.GetDeviceRemovedReason() }).is_err()
        {
            super::fail(format_args!(
                "host GPU device removed while waiting for {what}"
            ));
        }
        let elapsed = start.elapsed();
        if bound.is_some_and(|bound| elapsed >= bound) {
            let context = format!(
                "card wait for {what} exceeded LARP_CARD_WAIT_BOUND_S after {} s, submissions started {}, finished {}",
                elapsed.as_secs(),
                super::started(),
                super::finished(),
            );
            crate::stall::say(&context);
            super::fail(format_args!("{context}"));
        }
        if elapsed >= Duration::from_secs(5)
            && let Some(on_slow) = on_slow.take()
        {
            on_slow();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_wait_of_a_second_or_more_is_late() {
        assert!(!late(Duration::ZERO));
        assert!(!late(Duration::from_millis(999)));
        assert!(late(Duration::from_secs(1)));
        // The waits of the reports: the relay's, ended by a GPU timeout.
        assert!(late(Duration::from_millis(6857)));
        assert!(late(Duration::from_millis(12484)));
    }
}
