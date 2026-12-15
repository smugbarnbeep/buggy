//! The title's present cadence as frame generation paces to it, with
//! `LARP_FG_STALL_GUARD=1` ([`guard`]): a step of more than 250 ms (a stall,
//! a load) or of nothing starts it again, and a hitch (a step over twice the
//! last and 40 ms more) is not generated to; the frame is presented as it is
//! and the generation starts anew after. The pace is the mean of the last
//! two steps but never longer than the last, and FidelityFX is given the step
//! clamped to 4..250 ms ([`clamp_step`]).
//!
//! Off (the default) the pace is as it always was ([`mean_pace`]): the mean
//! of the pace before and the step clamped to 4..100 ms, so one stall sets
//! the next frame's generated pictures far apart and the frame after a load
//! is generated to across the gap. Under AMD's swap chain
//! (`LARP_FSR_FG_PROXY=1`), which paces FSR's frames itself, the guard does
//! nothing.
//!
//! Ported from VGLALALA/vodka-rdna commit 1007597 by VGLALALA, which took it
//! from larp-nomesh-patch (`crates/larp-gpu/src/fgcadence.rs`, with its tests).

use std::sync::OnceLock;
use std::time::Duration;

/// A longer step is a stall: the cadence starts again.
const MAX_STEP: Duration = Duration::from_millis(250);
const MIN_STEP: Duration = Duration::from_millis(4);
/// The old pace's bound on a step ([`mean_pace`]).
const MEAN_MAX_STEP: Duration = Duration::from_millis(100);

/// `LARP_FG_STALL_GUARD` (a switch, `larp_core::switch::on`): off unless set.
pub(crate) fn guard() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = larp_core::switch::on("LARP_FG_STALL_GUARD");
        if on {
            tracing::info!(
                "frame generation: stall guard on (LARP_FG_STALL_GUARD): a stall over 250 ms learns the cadence \
                 again, and a hitch is presented as it is, without generated frames"
            );
        }
        on
    })
}

/// The cadence the guard learns from the title's presents.
#[derive(Default)]
pub(crate) struct Cadence {
    previous: Option<Duration>,
    interval: Option<Duration>,
}

impl Cadence {
    /// The pace for the frame `step` after the title's last, or none: a
    /// stall or hitch, not generated to.
    pub(crate) fn observe(&mut self, step: Duration) -> Option<Duration> {
        if step.is_zero() || step > MAX_STEP {
            *self = Self::default();
            return None;
        }
        let previous = self.previous.replace(step);
        if previous.is_some_and(|last| step > (last * 2).max(last + Duration::from_millis(40))) {
            self.interval = None;
            return None;
        }
        let step = clamp_step(step);
        let interval = self.interval.map_or(step, |last| ((last + step) / 2).min(step));
        self.interval = Some(interval);
        Some(interval)
    }
}

/// The step as FidelityFX is given it with the guard on.
pub(crate) fn clamp_step(step: Duration) -> Duration {
    step.clamp(MIN_STEP, MAX_STEP)
}

/// The pace without the guard: half the last step and half the pace
/// before, so one long frame does not double the next frame's steps.
pub(crate) fn mean_pace(interval: Duration, step: Duration) -> Duration {
    (interval + step.clamp(MIN_STEP, MEAN_MAX_STEP)) / 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn stable_low_fps_remains_eligible() {
        for n in [67, 83, 100, 125, 167, 200, 250] {
            let mut c = Cadence::default();
            assert_eq!(c.observe(ms(33)), Some(ms(33)));
            if n > 73 {
                assert_eq!(c.observe(ms(n)), None);
            } else {
                assert!(c.observe(ms(n)).is_some());
            }
            for _ in 0..20 {
                assert!(c.observe(ms(n)).is_some());
            }
            let pace = c.observe(ms(n)).unwrap();
            assert!(pace <= ms(n) && pace >= ms(n - 1));
        }
    }

    #[test]
    fn low_fps_jitter_and_pacing() {
        let mut c = Cadence::default();
        for n in [100, 130, 85, 140, 100, 170, 90, 100] {
            let pace = c.observe(ms(n)).unwrap();
            assert!(pace <= ms(n));
            assert!(pace >= ms(85));
        }
    }

    #[test]
    fn stalls_reset_but_recover_on_real_frames() {
        let mut c = Cadence::default();
        assert_eq!(c.observe(ms(33)), Some(ms(33)));
        assert_eq!(c.observe(ms(200)), None);
        assert_eq!(c.observe(ms(33)), Some(ms(33)));
        assert_eq!(c.observe(ms(500)), None);
        assert_eq!(c.observe(ms(100)), Some(ms(100)));
        assert_eq!(c.observe(ms(1000)), None);
        assert_eq!(c.observe(ms(200)), Some(ms(200)));
        assert_eq!(c.observe(ms(251)), None);
        assert_eq!(c.observe(Duration::ZERO), None);
        assert_eq!(c.observe(ms(125)), Some(ms(125)));
    }

    #[test]
    fn timing_bounds_match_low_fps() {
        assert_eq!(clamp_step(ms(1)), ms(4));
        assert_eq!(clamp_step(ms(100)), ms(100));
        assert_eq!(clamp_step(ms(200)), ms(200));
        assert_eq!(clamp_step(ms(500)), ms(250));
    }

    /// 60 fps with a few ms of jitter either way, and 30 fps the same: no
    /// frame is taken for a hitch, and the pace stays within the steps.
    #[test]
    fn normal_jitter_is_paced_not_reset() {
        let us = Duration::from_micros;
        for steps in [
            [16_667, 19_100, 14_200, 17_900, 15_300, 21_000, 13_000, 16_700],
            [33_333, 38_000, 29_000, 41_000, 27_500, 36_000, 31_000, 33_300],
        ] {
            let mut c = Cadence::default();
            for step in steps.map(us) {
                let pace = c.observe(step).expect("jitter taken for a hitch or stall");
                assert!(pace <= step && pace >= us(13_000), "{pace:?} for {step:?}");
            }
        }
    }

    /// A stall over 250 ms (a load) learns the cadence again from the next
    /// frame: the pace after it is that frame's step, not a mean with the
    /// frames before the stall; a hitch at 60 fps is not generated to and
    /// the frame after it is.
    #[test]
    fn a_stall_learns_again_and_a_hitch_is_skipped() {
        let mut c = Cadence::default();
        for _ in 0..10 {
            c.observe(ms(33));
        }
        assert_eq!(c.observe(ms(900)), None);
        assert_eq!(c.observe(ms(16)), Some(ms(16)));
        assert_eq!(c.observe(ms(17)), Some(Duration::from_micros(16_500)));
        // 17 -> 60 ms: over twice the last and 40 ms more.
        assert_eq!(c.observe(ms(60)), None);
        assert_eq!(c.observe(ms(17)), Some(ms(17)));
        // 17 -> 50 ms is under 17 + 40: a slow frame, paced, at no more than its step.
        assert!(c.observe(ms(50)).is_some_and(|pace| pace <= ms(50)));
    }

    /// Without the guard the pace is the old mean: a stall's step is cut to
    /// 100 ms and still pulls the next pace out.
    #[test]
    fn without_the_guard_the_pace_is_the_old_mean() {
        assert_eq!(mean_pace(ms(16), ms(16)), ms(16));
        assert_eq!(mean_pace(ms(16), ms(900)), ms(58));
        assert_eq!(mean_pace(ms(16), Duration::ZERO), ms(10));
        assert_eq!(mean_pace(ms(30), ms(40)), ms(35));
    }
}
