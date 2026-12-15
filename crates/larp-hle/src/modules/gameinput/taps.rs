//! Keep a sampled digital KB/M tap visible to the title. With an 8 ms poll,
//! a short press and release can both precede the next title frame.
//!
//! By default a tap waits for one current-reading request for this pad, for
//! up to 100 ms, one per button. With `LARP_KEEP_TAPS=1` ([`keep_taps`]) every
//! press is kept for the title, however its reads fall: a busy scene stalls
//! the title's reads for hundreds of ms. A press and release between two
//! reads still reaches one read with the button down; two presses reach three
//! reads as down, up, down. A press waits [`KEEP`] for a read.
//!
//! Never replay taps on a later device, after a long stall, or (kept) when
//! another device's hold of the button ends; analog stick motion follows its
//! own rules.
use std::sync::OnceLock;

use super::PadState;

/// How long an unread press waits for the title with `LARP_KEEP_TAPS=1`:
/// longer than the hitches of a busy scene (a frame of 150-800 ms), not a
/// load's.
const KEEP: u64 = 1_000_000;
/// The most unread presses kept per button (a quick wheel spin, mashing).
const MOST: u8 = 8;
/// How long a tap waits for one read by default.
const ONCE: u64 = 100_000;

/// `LARP_KEEP_TAPS` (off by default): keep every KB/M press, also the
/// mouse's between two polls and each wheel notch, for the title through a
/// hitch ([`KEEP`], at most [`MOST`] per button). Read once.
pub(super) fn keep_taps() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let on = super::playstation::env_flag("LARP_KEEP_TAPS");
        if on {
            tracing::info!(
                "input: LARP_KEEP_TAPS on: every keyboard/mouse press waits up to {} ms for the game, at most {MOST} per button; each wheel notch is a press",
                KEEP / 1000
            );
        }
        on
    })
}

#[derive(Default)]
pub(super) struct Taps {
    /// `LARP_KEEP_TAPS`: count every press ([`Taps::poll_kept`]).
    keep: bool,
    /// Held at the last poll.
    previous: u16,
    /// Default: the buttons whose tap waits for a read.
    pending: u16,
    /// Kept: down in the reading the title read last.
    shown: u16,
    /// Kept: lifted at the last poll, for an unread press.
    lifted: u16,
    /// Kept: presses per button the title has not read yet.
    unread: [u8; 16],
    /// When they go stale: [`ONCE`] after the tap, or [`KEEP`] after the
    /// newest kept press.
    expires: [u64; 16],
}

fn bits(p: PadState) -> u16 {
    (p.buttons & 0x3fff) as u16
        | (u16::from(p.left_trigger > 0.5) << 14)
        | (u16::from(p.right_trigger > 0.5) << 15)
}

impl Taps {
    pub(super) fn new(keep: bool) -> Self {
        Taps {
            keep,
            ..Taps::default()
        }
    }

    pub(super) fn poll(&mut self, keys: PadState, active: bool, now: u64) -> PadState {
        if !active {
            *self = Taps::new(self.keep);
            return keys;
        }
        let down = bits(keys);
        let rising = down & !std::mem::replace(&mut self.previous, down);
        if self.keep {
            self.poll_kept(keys, rising, now)
        } else {
            self.poll_once(keys, rising, now)
        }
    }

    /// A tap shows until one read sees it, or for [`ONCE`].
    fn poll_once(&mut self, mut keys: PadState, rising: u16, now: u64) -> PadState {
        self.pending |= rising;
        let mut check = self.pending;
        while check != 0 {
            let i = check.trailing_zeros() as usize;
            let bit = 1u16 << i;
            check &= !bit;
            if rising & bit != 0 {
                self.expires[i] = now.saturating_add(ONCE);
            } else if now >= self.expires[i] {
                self.pending &= !bit;
            }
        }
        keys.buttons |= u32::from(self.pending & 0x3fff);
        if self.pending & (1 << 14) != 0 {
            keys.left_trigger = 1.0;
        }
        if self.pending & (1 << 15) != 0 {
            keys.right_trigger = 1.0;
        }
        keys
    }

    /// Every press shows to a read of its own, with an up between two.
    fn poll_kept(&mut self, mut keys: PadState, rising: u16, now: u64) -> PadState {
        let (mut press, mut lift) = (0u16, 0u16);
        for (i, (unread, expires)) in self.unread.iter_mut().zip(&mut self.expires).enumerate() {
            let bit = 1u16 << i;
            if rising & bit != 0 {
                *unread = (*unread + 1).min(MOST);
                *expires = now.saturating_add(KEEP);
            } else if *unread != 0 && now >= *expires {
                *unread = 0;
            }
            if *unread != 0 {
                // The title last saw it down: the next press needs an up first.
                if self.shown & bit != 0 {
                    lift |= bit;
                } else {
                    press |= bit;
                }
            }
        }
        self.lifted = lift;
        keys.buttons = (keys.buttons | u32::from(press & 0x3fff)) & !u32::from(lift & 0x3fff);
        if press & (1 << 14) != 0 {
            keys.left_trigger = 1.0;
        }
        if press & (1 << 15) != 0 {
            keys.right_trigger = 1.0;
        }
        if lift & (1 << 14) != 0 {
            keys.left_trigger = 0.0;
        }
        if lift & (1 << 15) != 0 {
            keys.right_trigger = 0.0;
        }
        keys
    }

    /// The title read `pad`.
    ///
    /// Kept: a button it now sees down, and did not before, was a press
    /// read. One seen down while the keys lifted it for a press is held by
    /// another device (a physical pad): the press went into that hold, and
    /// kept it would come after the hold ends, as a press of its own.
    pub(super) fn read(&mut self, pad: PadState) {
        let seen = bits(pad);
        if !self.keep {
            self.pending &= !seen;
            return;
        }
        let mut held = seen & self.lifted;
        while held != 0 {
            self.unread[held.trailing_zeros() as usize] = 0;
            held &= held - 1;
        }
        let mut read = seen & !self.shown;
        while read != 0 {
            let i = read.trailing_zeros() as usize;
            read &= read - 1;
            self.unread[i] = self.unread[i].saturating_sub(1);
        }
        self.shown = seen;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::gameinput::{A, B, LEFT};

    fn pad(buttons: u32) -> PadState {
        PadState {
            buttons,
            ..PadState::default()
        }
    }

    /// What the title sees reading `t` after a poll with `keys` at `now` ms.
    fn read(t: &mut Taps, keys: PadState, now: u64) -> PadState {
        let pad = t.poll(keys, true, now * 1000);
        t.read(pad);
        pad
    }

    #[test]
    fn a_16ms_press_reaches_a_30fps_reader_once_on_its_own_device() {
        for keep in [false, true] {
            let neutral = PadState::default();
            let held = PadState {
                buttons: A,
                right_trigger: 1.,
                ..neutral
            };
            let mut slots = [Taps::new(keep), Taps::new(keep)];
            for slot in &mut slots {
                slot.poll(held, true, 8_000);
                assert_eq!(slot.poll(neutral, true, 24_000), held);
            }
            slots[1].read(held);
            assert_eq!(slots[1].poll(neutral, true, 32_000), neutral);
            let read = slots[0].poll(neutral, true, 32_000);
            assert_eq!(read, held);
            slots[0].read(read);
            assert_eq!(slots[0].poll(neutral, true, 40_000), neutral);
        }
    }

    #[test]
    fn unread_edges_expire_independently_and_capture_changes_discard_them() {
        let mut t = Taps::default();
        let rest = PadState::default();
        t.poll(
            PadState {
                left_trigger: 1.,
                right_x: 0.8,
                ..rest
            },
            true,
            5,
        );
        let second = PadState { buttons: A, ..rest };
        t.poll(second, true, 80_005);
        assert_eq!(t.poll(rest, true, 100_005), second);
        assert_eq!(t.poll(rest, false, 105_005), rest);
        assert_eq!(t.poll(rest, true, 115_005), rest);
    }

    /// Without `LARP_KEEP_TAPS` a tap still goes after 100 ms unread.
    #[test]
    fn by_default_a_hitch_over_100ms_still_drops_a_tap() {
        let rest = PadState::default();
        let jump = pad(A);
        let mut t = Taps::default();
        t.poll(jump, true, 8_000);
        for now in (16..800).step_by(8) {
            t.poll(rest, true, now * 1000);
        }
        assert_eq!(read(&mut t, rest, 808), rest);
    }

    // The tests below are ported from LarpCity PR 3364 (Lesloo).
    #[test]
    fn a_tap_waits_out_a_hitch_and_a_long_stall_drops_it() {
        let rest = PadState::default();
        let jump = pad(A);
        let mut t = Taps::new(true);
        t.poll(jump, true, 8_000);
        // Released 8 ms later; the title's next read comes after an 800 ms frame.
        for now in (16..800).step_by(8) {
            t.poll(rest, true, now * 1000);
        }
        assert_eq!(read(&mut t, rest, 808), jump);
        assert_eq!(read(&mut t, rest, 841), rest);
        // One the title does not read for longer than KEEP is gone.
        t.poll(jump, true, 900_000);
        t.poll(rest, true, 960_000);
        assert_eq!(t.poll(rest, true, 1_890_000), jump);
        assert_eq!(read(&mut t, rest, 1_910), rest);
    }

    #[test]
    fn presses_between_two_reads_reach_the_title_one_by_one() {
        let rest = PadState::default();
        let tap = pad(LEFT);
        let mut t = Taps::new(true);
        // Three wheel notches, a press each, before the title reads once.
        for now in [8, 24, 40] {
            t.poll(tap, true, now * 1000);
            t.poll(rest, true, (now + 8) * 1000);
        }
        let seen: Vec<bool> = (0..6)
            .map(|n| read(&mut t, rest, 60 + 33 * n).buttons & LEFT != 0)
            .collect();
        assert_eq!(seen, [true, false, true, false, true, false]);
    }

    #[test]
    fn a_press_after_a_read_hold_shows_a_release_first() {
        let rest = PadState::default();
        let crouch = PadState {
            buttons: B,
            left_trigger: 1.,
            ..rest
        };
        let mut t = Taps::new(true);
        assert_eq!(read(&mut t, crouch, 8), crouch);
        // Let go and pressed again, held, before the next read.
        t.poll(rest, true, 16_000);
        assert_eq!(read(&mut t, crouch, 41), rest);
        assert_eq!(read(&mut t, crouch, 74), crouch);
        assert_eq!(read(&mut t, crouch, 107), crouch);
        assert_eq!(read(&mut t, rest, 140), rest);
    }

    /// A held key (no tap) reads the same with and without `LARP_KEEP_TAPS`.
    #[test]
    fn a_held_key_reads_the_same_kept_or_not() {
        let rest = PadState::default();
        let run = pad(A);
        let mut seen = Vec::new();
        for keep in [false, true] {
            let mut t = Taps::new(keep);
            let mut reads = Vec::new();
            for ms in (8..=400u64).step_by(8) {
                let keys = if (40..300).contains(&ms) { run } else { rest };
                let pad = t.poll(keys, true, ms * 1000);
                if ms % 32 == 0 {
                    t.read(pad);
                    reads.push(pad.buttons & A != 0);
                }
            }
            seen.push(reads);
        }
        assert_eq!(seen[0], seen[1]);
    }

    #[test]
    fn unread_presses_are_capped_and_capture_changes_discard_them() {
        let rest = PadState::default();
        let tap = pad(A);
        let mut t = Taps::new(true);
        for n in 0..10 {
            t.poll(tap, true, (8 + 16 * n) * 1000);
            t.poll(rest, true, (16 + 16 * n) * 1000);
        }
        let presses = (0..30)
            .filter(|n| read(&mut t, rest, 200 + 33 * n).buttons & A != 0)
            .count();
        assert_eq!(presses, usize::from(MOST));
        t.poll(tap, true, 2_000_000);
        assert_eq!(t.poll(rest, false, 2_008_000), rest);
        // A capture change keeps the mode.
        assert!(t.keep);
        assert_eq!(t.poll(rest, true, 2_016_000), rest);
    }

    // From LarpCity PR 3596 (mihalij), as carried by LarpCity PR 3364.
    #[test]
    fn a_physical_pad_does_not_hide_a_queued_keyboard_release() {
        let neutral = PadState::default();
        let held = pad(A);
        let mut taps = Taps::new(true);
        taps.poll(held, true, 8_000);
        let press = taps.poll(held, true, 16_000);
        taps.read(press);

        taps.poll(neutral, true, 24_000);
        let release = taps.poll(neutral, true, 32_000);
        assert_eq!(release.buttons & A, 0);
        taps.read(held); // The physical pad still holds A, so the release was not observed.
        let release = taps.poll(neutral, true, 40_000);
        assert_eq!(release.buttons & A, 0);
        taps.read(release);
    }

    // From byburak3525's review of LarpCity PR 3364: a keyboard tap at 200 ms
    // while a pad holds the same button until `pad_release_ms`, the title
    // reading every 32 ms. No read may go up -> down once the pad let go.
    #[test]
    fn a_keyboard_tap_inside_a_pad_hold_does_not_press_after_it() {
        for pad_release_ms in [400, 700, 1100] {
            let physical = |ms: u64| if ms < pad_release_ms { A } else { 0 };
            let mut taps = Taps::new(true);
            let mut was = false;
            for ms in (8..=pad_release_ms + 400).step_by(8) {
                let key = if (200..216).contains(&ms) { A } else { 0 };
                let keys = taps.poll(pad(key), true, ms * 1000);
                if ms % 32 == 0 {
                    let merged = pad(keys.buttons | physical(ms));
                    taps.read(merged);
                    let down = merged.buttons & A != 0;
                    assert!(
                        !(down && !was && ms >= pad_release_ms),
                        "a late press at {ms} ms (the pad let go at {pad_release_ms} ms)"
                    );
                    was = down;
                }
            }
        }
    }
}
