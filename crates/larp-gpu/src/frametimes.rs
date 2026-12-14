//! Opt-in log of every time between the title's presents, for 1% lows and
//! stutter counts that the frame line's per-second average hides.
//!
//! `RUST_FRAME_TIMES=<path>`: a CSV with one row per presented title frame,
//! `seconds,ms`: seconds since the first present and the time since the
//! present before, in milliseconds. Rows are kept in memory and written once
//! a second at the frame line ([`flush`]), on the presenting thread; a
//! minute of 60 frames a second is about 50 KB.

use std::io::Write;
use std::sync::{Mutex, OnceLock};

// Keep separate windows for dense scenes and for normal play. Never mix
// measurements from two different upscaler sizes.
#[derive(Default)]
struct Window {
    times: Vec<u32>,
    sizes: [u32; 4],
    moved: u64,
    skipped: u64,
    worst: [u64; 6],
}

fn percentiles(samples: &mut [u32]) -> [u32; 3] {
    samples.sort_unstable();
    [50, 95, 99].map(|p| samples[(samples.len() * p).div_ceil(100) - 1])
}

pub(crate) fn measure(us: u32, draws: u64) {
    if crate::pipeline::startup_active() { return; }
    use std::sync::atomic::Ordering::Relaxed;
    thread_local! {
        static WINDOWS: std::cell::RefCell<[Window; 2]> = Default::default();
    }
    let dense = draws >= 4000;
    let sizes = crate::dlss::last_upscale().2;
    let moved = crate::mips::compacted()[1];
    let skipped = crate::mips::RECENT_SKIPS.load(Relaxed);
    thread_local! { static LAST: std::cell::Cell<Option<(u64,u64)>> = const { std::cell::Cell::new(None) }; }
    let (before, previous) = LAST.replace(Some((moved, skipped))).unwrap_or((moved, skipped));
    WINDOWS.with_borrow_mut(|windows| {
        for w in windows.iter_mut() {
            if sizes != w.sizes { *w = Window { sizes, ..Default::default() }; }
        }
        let w = &mut windows[usize::from(dense)];
        let copied = moved.saturating_sub(before);
        w.moved += copied;
        w.skipped += skipped.saturating_sub(previous);
        if u64::from(us) > w.worst[0] {
            let (used, budget) = crate::cardmem::figures().map_or((0,0), |f| (f.used,f.budget));
            let free = crate::sysreport::memory_status().map_or(0, |m| m[1]);
            w.worst = [u64::from(us), draws, copied >> 10, used >> 20, budget >> 20, free >> 20];
        }
        w.times.push(us);
        if w.times.len() == 150 {
            let [p50,p95,p99] = percentiles(&mut w.times);
            let [worst_us, draws, moved_kib, vram_mib, budget_mib, free_ram_mib] = w.worst;
            tracing::info!(?sizes, dense, p50, p95, p99, worst_us, draws, moved_kib,
                vram_mib, budget_mib, free_ram_mib, total_moved_kib = w.moved >> 10,
                skipped_recent = w.skipped, "frame time percentiles in us over 150 frames and worst frame memory");
            w.times.clear();
            w.worst = [0;6];
            w.moved = 0;
            w.skipped = 0;
        }
    });
}

#[derive(Default)]
struct ThreadStats {
    calls: [u64; 3],
    samples: [u64; 3],
    ns: [u64; 3],
    start: u64,
}
thread_local! { static CPU: std::cell::RefCell<ThreadStats> = Default::default(); }

pub(crate) struct Sample(usize, std::time::Instant);

// Descriptor paths run thousands of times a frame. Sample those sparsely,
// submissions every eighth call and real fence waits every time.
#[inline]
pub(crate) fn sample(kind: usize) -> Option<Sample> {
    CPU.with_borrow_mut(|s| {
        s.calls[kind] += 1;
        (s.calls[kind] & [127,7,0][kind] == 0).then(|| Sample(kind, std::time::Instant::now()))
    })
}

impl Drop for Sample {
    fn drop(&mut self) {
        let ns = self.1.elapsed().as_nanos() as u64;
        CPU.with_borrow_mut(|s| {
            s.samples[self.0] += 1;
            s.ns[self.0] += ns;
            let frame = crate::frame::current();
            if frame.saturating_sub(s.start) >= 300 {
                let avg_ns = [0,1,2].map(|i| s.ns[i] / s.samples[i].max(1));
                tracing::info!(frame, worker = ?std::thread::current().id(), calls = ?s.calls,
                    samples = ?s.samples, ?avg_ns, "thread samples: descriptor tables, queue submission, GPU wait");
                *s = ThreadStats { start: frame, ..Default::default() };
            }
        });
    }
}

struct Log {
    out: std::io::BufWriter<std::fs::File>,
    started: Option<std::time::Instant>,
    rows: Vec<(f64, f64)>,
}

fn log() -> Option<&'static Mutex<Log>> {
    static LOG: OnceLock<Option<Mutex<Log>>> = OnceLock::new();
    LOG.get_or_init(|| {
        let path = std::env::var_os("RUST_FRAME_TIMES")?;
        match std::fs::File::create(&path) {
            Ok(file) => {
                let mut out = std::io::BufWriter::new(file);
                let _ = writeln!(out, "seconds,ms");
                tracing::info!(path = %std::path::Path::new(&path).display(), "frame times: one row per presented frame");
                Some(Mutex::new(Log { out, started: None, rows: Vec::with_capacity(256) }))
            }
            Err(error) => {
                tracing::warn!(%error, "frame times: the file could not be made");
                None
            }
        }
    })
    .as_ref()
}

/// A title frame was presented at `now`, `interval` after the one before.
pub(crate) fn note(now: std::time::Instant, interval: std::time::Duration) {
    let Some(log) = log() else { return };
    let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
    let started = *log.started.get_or_insert(now - interval);
    log.rows.push(((now - started).as_secs_f64(), interval.as_secs_f64() * 1e3));
}

/// Writes the rows noted since the last call.
pub(crate) fn flush() {
    let Some(log) = log() else { return };
    let mut log = log.lock().unwrap_or_else(|e| e.into_inner());
    let Log { out, rows, .. } = &mut *log;
    for (seconds, ms) in rows.drain(..) {
        let _ = writeln!(out, "{seconds:.4},{ms:.3}");
    }
    let _ = out.flush();
}
