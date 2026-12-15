//! `LARP_PRESENT_TIMES=1` (off by default, a measurement only): how even the
//! title's frames are at three places, every five seconds beside the line of
//! the times between presents.
//!
//! That line ("times between presents") takes its times where the present
//! call returned. The card still has milliseconds of the frame to draw then,
//! and the picture can only appear once it has, so calls that come early and
//! late in turn need not show. Here the same is said of
//! - the title's frame begins (its game clock steps from one to the next),
//! - the present calls, as that line has them,
//! - the card reaching each present (the present's own copy has run),
//!
//! and how long after the title's last submission the call came and how long
//! after the call the card reached it.
//!
//! The card's times are taken by a thread that waits for each present's fence
//! value and does nothing else: no signal, list or wait of any queue is added.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use windows::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};

/// `LARP_PRESENT_TIMES=1`, read once.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var("LARP_PRESENT_TIMES").is_ok_and(|v| v.trim() == "1");
        if on {
            tracing::info!("present times: frame begins, present calls and the card's arrival at each are logged (LARP_PRESENT_TIMES)");
        }
        on
    })
}

/// Moments of one kind: the last, and the times between them since the last
/// line in microseconds, in order.
struct Every {
    last: Option<Instant>,
    between: Vec<u32>,
}

impl Every {
    const fn new() -> Every {
        Every { last: None, between: Vec::new() }
    }

    fn at(&mut self, now: Instant) {
        if let Some(before) = self.last.replace(now) {
            self.between.push(micros(now.saturating_duration_since(before)));
        }
    }
}

struct Times {
    begun: Every,
    called: Every,
    reached: Every,
    /// From the title's last submission returning to the call returning.
    behind_submission: Vec<u32>,
    /// From the call returning to the card reaching the present.
    to_card: Vec<u32>,
}

static TIMES: Mutex<Times> = Mutex::new(Times {
    begun: Every::new(),
    called: Every::new(),
    reached: Every::new(),
    behind_submission: Vec::new(),
    to_card: Vec::new(),
});

/// When the title's last submission returned ([`submitted`]), in
/// microseconds from [`start`]; 0: none yet.
static SUBMITTED: AtomicU64 = AtomicU64::new(0);
/// Presents whose fence value was not found: landed before it was asked for.
static MISSED: AtomicU64 = AtomicU64::new(0);

fn times() -> std::sync::MutexGuard<'static, Times> {
    TIMES.lock().unwrap_or_else(|e| e.into_inner())
}

fn start() -> Instant {
    static START: OnceLock<Instant> = OnceLock::new();
    *START.get_or_init(Instant::now)
}

fn micros(d: Duration) -> u32 {
    d.as_micros().min(u128::from(u32::MAX)) as u32
}

/// The title began a frame (`crate::frame`'s origin event).
pub(crate) fn begun() {
    if on() {
        times().begun.at(Instant::now());
    }
}

/// An `ExecuteCommandLists` of the title's returned.
pub(crate) fn submitted() {
    if on() {
        SUBMITTED.store((start().elapsed().as_micros() as u64).max(1), Relaxed);
    }
}

/// The present sent as flight `flown` was called and has returned.
pub(super) fn called(flown: u64) {
    if !on() {
        return;
    }
    let now = Instant::now();
    {
        let mut t = times();
        t.called.at(now);
        let last = SUBMITTED.load(Relaxed);
        if last != 0 {
            let at = now.saturating_duration_since(start()).as_micros() as u64;
            t.behind_submission.push(at.saturating_sub(last).min(u64::from(u32::MAX)) as u32);
        }
    }
    // The value its queue's fence takes once the flight has run.
    let value = super::line().line.iter().find_map(|l| match l {
        super::Late::Run(flight) if flight.number == flown => Some(flight.fence),
        _ => None,
    });
    let Some(value) = value else {
        MISSED.fetch_add(1, Relaxed);
        return;
    };
    static WATCH: OnceLock<Option<Mutex<mpsc::Sender<(u64, Instant)>>>> = OnceLock::new();
    let watch = WATCH.get_or_init(|| {
        let (send, take) = mpsc::channel();
        match std::thread::Builder::new().name("larp-present-times".into()).spawn(move || watch(&take)) {
            Ok(_) => Some(Mutex::new(send)),
            Err(error) => {
                tracing::warn!(%error, "present times: no thread; the card's side is not measured");
                None
            }
        }
    });
    if let Some(watch) = watch {
        let _ = watch.lock().unwrap_or_else(|e| e.into_inner()).send((value, now));
    }
}

/// Waits for each present's fence value in turn and notes when the card got there.
fn watch(presents: &mpsc::Receiver<(u64, Instant)>) {
    super::frame_thread();
    let Some(host) = super::host() else { return };
    // SAFETY: a plain event of our own.
    let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else { return };
    while let Ok((value, called)) = presents.recv() {
        let fence = &host.fences[crate::queues::GRAPHICS];
        // SAFETY: the graphics queue's fence, which lives as long as the host, and this thread's event.
        unsafe {
            if fence.SetEventOnCompletion(value, event).is_err() {
                continue;
            }
            WaitForSingleObject(event, INFINITE);
        }
        let now = Instant::now();
        let mut t = times();
        t.reached.at(now);
        t.to_card.push(micros(now.saturating_duration_since(called)));
    }
}

/// The value `share` of the way through `sorted`, in milliseconds.
fn at(sorted: &[u32], share: f64) -> f64 {
    f64::from(sorted[((sorted.len() - 1) as f64 * share).round() as usize]) / 1e3
}

/// The times between moments of one kind, and how much they change from one to the next.
fn spread(mut between: Vec<u32>) -> String {
    if between.len() < 2 {
        return "none".to_owned();
    }
    let mut steps: Vec<u32> = between.windows(2).map(|w| w[0].abs_diff(w[1])).collect();
    between.sort_unstable();
    steps.sort_unstable();
    format!(
        "median {:.1} p95 {:.1} p99 {:.1} longest {:.1}, change median {:.1} p95 {:.1}",
        at(&between, 0.5),
        at(&between, 0.95),
        at(&between, 0.99),
        at(&between, 1.0),
        at(&steps, 0.5),
        at(&steps, 0.95)
    )
}

/// Lengths of time: the least, median, 95th percentile and longest.
fn lengths(mut of: Vec<u32>) -> String {
    if of.is_empty() {
        return "none".to_owned();
    }
    of.sort_unstable();
    format!("{:.1} / {:.1} / {:.1} / {:.1}", at(&of, 0.0), at(&of, 0.5), at(&of, 0.95), at(&of, 1.0))
}

/// The line, with the one of the times between presents.
pub(super) fn line() {
    if !on() {
        return;
    }
    let (begun, called, reached, behind, to_card) = {
        let mut t = times();
        (
            std::mem::take(&mut t.begun.between),
            std::mem::take(&mut t.called.between),
            std::mem::take(&mut t.reached.between),
            std::mem::take(&mut t.behind_submission),
            std::mem::take(&mut t.to_card),
        )
    };
    tracing::info!(
        "present times (LARP_PRESENT_TIMES), ms: title's frame begins: {}; present calls: {}; the card reaching each \
         present: {}; from the title's last submission to the call (least / median / p95 / longest): {}; from the call \
         to the card: {}; {} presents landed before they could be watched",
        spread(begun),
        spread(called),
        spread(reached),
        lengths(behind),
        lengths(to_card),
        MISSED.swap(0, Relaxed),
    );
}
