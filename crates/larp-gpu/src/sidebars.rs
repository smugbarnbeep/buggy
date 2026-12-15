//! Cutscenes in the shape they were made for, on a wider output (`LARP_CUTSCENE_BARS`).
//!
//! A wide output (3440x1440) shows the title's 16:9 picture with more to the left and right of
//! it: the height and the size of everything are the same. In play that is wanted. A cutscene is
//! framed for 16:9, so while one plays ([`cutscene`], from the title's own script native) what
//! was added at the sides is black, and the picture is the one the title was made with.
//!
//! The bars go into the picture right before the title draws its interface over it
//! ([`before_interface`], the draw `crate::hudless` knows), so subtitles and button prompts are
//! never under them. The list that has them says so at its submission ([`submitted`]), and the
//! present of the texture takes that ([`presented`]): a frame that came without the interface's
//! draw gets its bars there (not with frame generation, which has the picture by then).
//! When a cutscene ends they slide out, as the title's own bars above and below do.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use windows::Win32::Foundation::RECT;
use windows::core::Interface;

use crate::descriptor::RtvRecord;
use crate::host::HostList;
use crate::pipeline::host::HostPipeline;

/// How long the bars stay once the title says no cutscene plays, in milliseconds: one follows
/// another with a few frames between them (seen: 40 ms), in which the bars should not move.
const HOLD_MS: u64 = 150;
/// How long they then take to slide out.
const SLIDE_MS: u64 = 600;
/// How long a cutscene has played before a present without the interface's draw gets bars: the
/// first frames presented were recorded before it began, and have their interface in them.
const SETTLED_MS: u64 = 250;
/// After how long without a word from the title's scripts they count as gone, and the cutscene with
/// them (left for the title's menu or another game): nobody would say that it ended.
const SILENT_MS: u64 = 2000;

/// The output is wider than 16:9 and the bars are wanted ([`wide_output`]).
static WIDE: AtomicBool = AtomicBool::new(false);
/// How much of the bars is in, 0 to 1 (an `f32`'s bits): [`Clock::share`] as of the last game
/// frame or present. What draws ask ([`on`]).
static SHARE: AtomicU32 = AtomicU32::new(0);
static CLOCK: Mutex<Clock> = Mutex::new(Clock { playing: false, since: 0, ended: None, heard: 0 });
/// The presented textures (their addresses) that lists submitted since their last present put
/// bars into.
static SUBMITTED: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Milliseconds since the first call.
fn now() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// What the title said of cutscenes, and when ([`now`]).
struct Clock {
    playing: bool,
    /// When the bars came in.
    since: u64,
    /// When the last cutscene ended, until its bars are out.
    ended: Option<u64>,
    /// When the title's scripts last said anything.
    heard: u64,
}

impl Clock {
    /// The title says at `now` whether a cutscene plays. Whether that is news.
    fn hear(&mut self, playing: bool, now: u64) -> bool {
        self.gone(now);
        self.heard = now;
        if playing == self.playing {
            return false;
        }
        self.playing = playing;
        if playing {
            if self.ended.take().is_none() {
                self.since = now;
            }
        } else {
            self.ended = Some(now);
        }
        true
    }

    /// No cutscene and no bars once the scripts have been silent for [`SILENT_MS`].
    fn gone(&mut self, now: u64) {
        if now.saturating_sub(self.heard) >= SILENT_MS {
            (self.playing, self.ended) = (false, None);
        }
    }

    /// How much of the bars is in at `now`, 0 to 1.
    fn share(&mut self, now: u64) -> f32 {
        self.gone(now);
        if self.playing {
            return 1.0;
        }
        let share = self.ended.map_or(0.0, |at| slid(now.saturating_sub(at)));
        if share <= 0.0 {
            self.ended = None;
        }
        share
    }

    /// Whether a frame presented at `now` without bars of its own is one of a cutscene.
    fn settled(&self, now: u64) -> bool {
        now.saturating_sub(self.since) >= SETTLED_MS
    }
}

/// [`Clock::share`] `ms` after a cutscene's end: slow at both ends of the way.
fn slid(ms: u64) -> f32 {
    let t = (ms.saturating_sub(HOLD_MS) as f32 / SLIDE_MS as f32).min(1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// The title's output is wider than 16:9: bars beside its cutscenes unless
/// `LARP_CUTSCENE_BARS=0`. Called once, before the title runs.
pub fn wide_output() {
    let off = std::env::var("LARP_CUTSCENE_BARS").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false" | "no"));
    WIDE.store(!off, Relaxed);
    tracing::info!(on = !off, "cutscenes: kept at 16:9 on the wide output (LARP_CUTSCENE_BARS)");
}

/// Whether anybody needs to know of cutscenes.
pub fn wanted() -> bool {
    WIDE.load(Relaxed)
}

/// Whether a cutscene plays, as of this game frame.
pub fn cutscene(playing: bool) {
    let news = {
        let (mut clock, now) = (lock(&CLOCK), now());
        let news = clock.hear(playing, now);
        SHARE.store(clock.share(now).to_bits(), Relaxed);
        news
    };
    if news {
        tracing::info!(playing, frame = crate::frame::current(), "cutscenes: the title says whether one plays");
    }
}

/// Whether bars are in the picture now: asked at every draw, one load.
#[inline]
pub(crate) fn on() -> bool {
    SHARE.load(Relaxed) != 0
}

/// The bars in a picture of `size`, `share` of them in, shown in the part `area` (left, top,
/// width, height) of a target of size `target`: from the target's edges to the 16:9 middle.
/// `None` for a picture no wider than 16:9.
fn bars([w, h]: [u32; 2], share: f32, area: [f32; 4], target: [u32; 2]) -> Option<[RECT; 2]> {
    let side = w.saturating_sub((h * 16).div_ceil(9)) / 2;
    if h == 0 || side * 100 < w {
        return None;
    }
    let side = side as f32 * share * area[2] / w as f32;
    let (left, right) = ((area[0] + side).round() as i32, (area[0] + area[2] - side).round() as i32);
    let (w, h) = (target[0] as i32, target[1] as i32);
    (side >= 0.5).then_some([
        RECT { left: 0, top: 0, right: left.clamp(0, w), bottom: h },
        RECT { left: right.clamp(0, w), top: 0, right: w, bottom: h },
    ])
}

/// Before a draw of `pipeline` into the target of `view` alone (no depth), while bars are [`on`]:
/// if it is the title's interface going over the picture it presents, the bars are put there
/// first, once a list. Recorded as a clear of the title's is (`crate::list`): the title's
/// barriers have the target in the layout its draw needs, which is the clear's too. (Not asked
/// of the list, `HostList::layout_now`: that starts from the lists submitted so far, and one
/// recorded before this one and not submitted yet may be what moves the target.)
pub(crate) fn before_interface(list: &HostList, view: &RtvRecord, pipeline: &HostPipeline, triangle: bool) {
    if !crate::hudless::is_interface(pipeline, triangle) {
        return;
    }
    let Some(texture) = crate::resource::host_resource(view.resource) else { return };
    let address = texture.as_raw() as usize;
    if !crate::hudless::is_shown(address) || list.barred() == address {
        return;
    }
    // SAFETY: a live texture.
    let desc = unsafe { texture.GetDesc() };
    let size = [desc.Width as u32, desc.Height];
    let share = f32::from_bits(SHARE.load(Relaxed));
    let Some(bars) = bars(size, share, [0.0, 0.0, size[0] as f32, size[1] as f32], size) else { return };
    crate::list::clear_rectangles(list, view, &[0.0, 0.0, 0.0, 1.0], &bars);
    list.mark_barred(address);
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !ONCE.swap(true, Relaxed) {
        tracing::info!(?size, share, format = desc.Format.0, "cutscenes: bars put beside the picture, under the interface (first time)");
    }
}

/// A list that put bars into the texture at `address` (0: none) is submitted.
pub(crate) fn submitted(address: usize) {
    if address != 0 {
        let mut submitted = lock(&SUBMITTED);
        if submitted.len() >= 8 {
            submitted.remove(0);
        }
        submitted.push(address);
    }
}

/// At the present of the texture at `address`, frame generation or not: how much of the bars it
/// still needs, if it is a cutscene's and has none.
pub(crate) fn presented(address: usize) -> Option<f32> {
    if !wanted() {
        return None;
    }
    let barred = {
        let mut submitted = lock(&SUBMITTED);
        let before = submitted.len();
        submitted.retain(|&a| a != address);
        submitted.len() != before
    };
    let (mut clock, now) = (lock(&CLOCK), now());
    let share = clock.share(now);
    SHARE.store(share.to_bits(), Relaxed);
    (!barred && share > 0.0 && clock.settled(now)).then_some(share)
}

/// The bars [`presented`] asks for (`share`) in the window's picture of size `target`, where the
/// title's, of `size`, is in the part `area` of it.
pub(crate) fn at_present(share: f32, size: [u32; 2], area: [f32; 4], target: [u32; 2]) -> Option<[RECT; 2]> {
    let bars = bars(size, share, area, target)?;
    static ONCE: AtomicBool = AtomicBool::new(false);
    if !ONCE.swap(true, Relaxed) {
        tracing::info!(?size, ?target, share, frame = crate::frame::current(), "cutscenes: a frame without the interface's draw gets its bars at its present (first time)");
    }
    Some(bars)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(size: [u32; 2], share: f32) -> Option<[RECT; 2]> {
        bars(size, share, [0.0, 0.0, size[0] as f32, size[1] as f32], size)
    }

    #[test]
    fn bars_leave_a_16_9_picture_in_the_middle() {
        let [l, r] = whole([3440, 1440], 1.0).unwrap();
        assert_eq!((l.left, l.right, r.left, r.right), (0, 440, 3000, 3440));
        assert_eq!((l.top, l.bottom, r.bottom), (0, 1440, 1440));
        let [l, r] = whole([5120, 1440], 1.0).unwrap();
        assert_eq!(r.left - l.right, 2560);
        let [l, _] = whole([3440, 1440], 0.5).unwrap();
        assert_eq!(l.right, 220);
        assert!(whole([3440, 1440], 0.0).is_none());
        for size in [[3840, 2160], [2560, 1440], [1920, 1200], [1366, 768], [0, 0]] {
            assert!(whole(size, 1.0).is_none(), "{size:?}");
        }
    }

    #[test]
    fn bars_follow_a_picture_drawn_smaller() {
        // Half the size, in a window of its shape.
        let [l, r] = bars([3440, 1440], 1.0, [0.0, 0.0, 1720.0, 720.0], [1720, 720]).unwrap();
        assert_eq!((l.right, r.left, r.right, r.bottom), (220, 1500, 1720, 720));
        // Between bars of the window's own: from its edges.
        let [l, r] = bars([3440, 1440], 1.0, [100.0, 0.0, 1720.0, 720.0], [1920, 720]).unwrap();
        assert_eq!((l.left, l.right, r.left, r.right), (0, 320, 1600, 1920));
    }

    fn clock() -> Clock {
        Clock { playing: false, since: 0, ended: None, heard: 0 }
    }

    #[test]
    fn bars_come_at_once_stay_over_a_gap_and_slide_out_once() {
        let mut c = clock();
        assert!(!c.hear(false, 5000));
        assert_eq!(c.share(5000), 0.0);
        assert!(c.hear(true, 5010));
        assert_eq!(c.share(5010), 1.0);
        // Another follows after 40 ms.
        assert!(c.hear(false, 6000));
        assert_eq!(c.share(6039), 1.0);
        assert!(c.hear(true, 6040));
        assert_eq!((c.share(6040), c.since), (1.0, 5010));
        assert!(c.hear(false, 7000));
        assert_eq!(c.share(7000 + HOLD_MS), 1.0);
        assert!((c.share(7000 + HOLD_MS + SLIDE_MS / 2) - 0.5).abs() < 0.01);
        assert_eq!(c.share(7000 + HOLD_MS + SLIDE_MS), 0.0);
        assert!(c.ended.is_none());
    }

    #[test]
    fn a_present_without_the_interface_gets_bars_only_in_a_cutscene_under_way() {
        let mut c = clock();
        c.hear(true, 5000);
        assert!(!c.settled(5000 + SETTLED_MS - 1));
        assert!(c.settled(5000 + SETTLED_MS));
    }

    #[test]
    fn bars_go_with_the_scripts_that_asked_for_them() {
        let mut c = clock();
        c.hear(true, 5000);
        assert_eq!(c.share(5000 + SILENT_MS - 1), 1.0);
        assert_eq!(c.share(5000 + SILENT_MS), 0.0);
        // The next game has no cutscene: nothing slides.
        c.hear(false, 60_000);
        assert_eq!(c.share(60_000), 0.0);
        // Or the same one goes on: the bars are back at once.
        assert!(c.hear(true, 70_000));
        assert_eq!((c.share(70_000), c.since), (1.0, 70_000));
    }
}
