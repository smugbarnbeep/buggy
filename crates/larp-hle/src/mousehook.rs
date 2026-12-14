//! Direct 1:1 mouse camera (`LARP_MOUSE_CAMERA=direct`, default on when MnK is
//! active), for build 1.0.2.1 (RVAs from the preferred base `0x140000000`). Set
//! `LARP_MOUSE_CAMERA=stick` (or `0`/`off`) to restore emulated right-stick
//! camera control (`gameinput::mouse`).
//!
//! Ported from Darner (`crates/darner-hle/src/mousehook.rs`, GPL-3.0,
//! TrustNo1, git.gtahub.st/trustno1/Darner): the look hook and the radial
//! wheel check.
//!
//! Hooks `look_pull` (`0x140e4e3d0`), the one consumer that fills the
//! `LookInputBlock` `(dHeading, dPitch)` radian deltas for both of the
//! title's look cameras. When it returns, the raw mouse motion since the last
//! call, times the sensitivity and the title's own zoom scale (`[block +
//! 0x30]`, `[block + 0x34]`), is added to the deltas `[block + 0x00]`
//! (heading) and `[block + 0x04]` (pitch): no stick, no dead zone, no
//! smoothing, no acceleration. While the weapon / radio wheel is open, or
//! the title has not asked for the camera lately (menus, the map), the mouse
//! goes to the right stick as before. Nothing is hooked unless the hook's
//! prologue matches that build's bytes.
//!
//! Two switches for the pan's feel (issue 1238, jitter on the character and
//! near objects since the direct camera became the default in 4.7):
//! - `LARP_MOUSE_CAMERA_HOLD_MS` (default 50): after the mouse last turned the
//!   camera, its block keeps saying "looked lately" this long, so a slow pan
//!   whose counts do not reach every call does not flip the title between
//!   "stick held" and "stick let go" from one frame to the next. `0`: as before.
//! - `LARP_MOUSE_CAMERA_SMOOTH_MS` (default 0, off; up to 50): spreads each
//!   call's counts over the next calls by that time constant, as the stick
//!   emulation of 4.6 did (about 20 ms), without losing any motion.

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use larp_loader::callhook::{self, Regs};

use crate::modules::gameinput::mouse;

const PREFERRED: usize = 0x1_4000_0000;
const LOOK_PULL: usize = 0x00e4_e3d0;
const LOOK_PULL_PROLOGUE: [u8; 8] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53];

const ENGINE_TIME_MS: usize = 0x0abb_ef40;
const UI_FRONTEND_ACTIVE: usize = 0x0984_8c01;
const USER_PAUSE: usize = 0x0abb_e2e0;
const MENU_PAUSE: usize = 0x0abb_e2e1;
const SYS_PAUSE: usize = 0x0744_6278;
const LOCAL_PLAYER: usize = 0x0ab5_6e38;
const UI_HUD_MGR: usize = 0x0999_abd8;
const HUD_STD_STATE_VFN: usize = 0x04df_8430;

const HUD_QUICK_SELECT: u32 = 0x2c79_0e9c; // joaat("hud_quick_select"): weapon / equipment / radio wheel
const HUD_PAUSE_MENU: u32 = 0x01c4_6ad2; // joaat("pause_menu")
const HUD_SHOP_MENU: u32 = 0x4ce0_2008; // joaat("shop_menu")

/// Radians per mouse count at `sensitivity = 1.0` (Darner's default).
const DEFAULT_CAMERA_SENS: f32 = 0.0015;
/// The camera counts as live while the title asked for it this recently.
const LIVE_US: u64 = 100_000;
/// A second look camera that asks within this time gets the same motion.
const BLEND_US: u64 = 1_500;
/// Default of `LARP_MOUSE_CAMERA_HOLD_MS`, and its largest value.
const DEFAULT_HOLD_MS: u64 = 50;
const MAX_HOLD_MS: u64 = 500;
/// Largest value of `LARP_MOUSE_CAMERA_SMOOTH_MS` (default 0: off).
const MAX_SMOOTH_MS: u64 = 50;
/// A rest of the smoothing under this many counts is handed out whole.
const SMOOTH_REST: f32 = 0.05;
/// Maximum age of the cached radial-wheel hint before falling back to a live HUD check.
const RADIAL_HINT_MAX_AGE_US: u64 = 50_000;

/// The image, once the look hook is in (0: not hooked).
static BASE: AtomicUsize = AtomicUsize::new(0);
static AFTER: AtomicUsize = AtomicUsize::new(0);
/// Cached radial-wheel flag refreshed on the 8 ms poll so `look_returned` avoids
/// walking the HUD table on the camera thread.
static RADIAL_WHEEL_CACHED: AtomicBool = AtomicBool::new(false);
static RADIAL_WHEEL_CACHED_US: AtomicU64 = AtomicU64::new(0);
/// Mouse counts not yet given to the camera, `dx` in the low and `dy` in the
/// high half of one word, so a hand-out never takes half of a diagonal report
/// (the idea of LarpCity PR 6003, which keeps the stick path's counts so).
static CAM_D: AtomicU64 = AtomicU64::new(0);

fn pack(dx: i32, dy: i32) -> u64 {
    (dx as u32 as u64) | ((dy as u32 as u64) << 32)
}

fn unpack(d: u64) -> (i32, i32) {
    (d as u32 as i32, (d >> 32) as u32 as i32)
}
/// When the title last asked for the camera (µs since [`START`]; 0: never).
static LAST_LOOK_US: AtomicU64 = AtomicU64::new(0);
/// The hand-out state.
struct Motion {
    /// Block, time (µs since [`START`]) and turn (counts) of the last
    /// hand-out, repeated for the second camera.
    block: usize,
    when: u64,
    dx: f32,
    dy: f32,
    /// Counts the smoothing holds back for the next calls.
    held_x: f32,
    held_y: f32,
    /// When the mouse last turned the camera (0: not since it was let go).
    moved_us: u64,
}
static MOTION: Mutex<Motion> =
    Mutex::new(Motion { block: 0, when: 0, dx: 0.0, dy: 0.0, held_x: 0.0, held_y: 0.0, moved_us: 0 });
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn parse_direct_camera(value: Option<&str>) -> bool {
    match value.map(|v| v.trim().to_ascii_lowercase()) {
        None => true,
        Some(v) if v.is_empty() => true,
        Some(v) => !matches!(v.as_str(), "0" | "off" | "false" | "no" | "stick" | "emulated"),
    }
}

/// Direct 1:1 mouse camera is on by default when mouse and keyboard are active,
/// unless opted out via `LARP_MOUSE_CAMERA=stick|0|off|false|emulated`.
static WANTED: LazyLock<bool> = LazyLock::new(|| {
    mouse::mnk_enabled() && parse_direct_camera(std::env::var("LARP_MOUSE_CAMERA").ok().as_deref())
});
/// Radians per count at `sensitivity = 1.0` (`LARP_MOUSE_CAMERA_SENS`).
static CAMERA_SENS: LazyLock<f32> = LazyLock::new(|| {
    std::env::var("LARP_MOUSE_CAMERA_SENS")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| v.is_finite() && (0.00005..=0.05).contains(v))
        .unwrap_or(DEFAULT_CAMERA_SENS)
});

/// Milliseconds from an environment value: a whole number, at most `max`;
/// anything else gives `default`.
fn parse_ms(value: Option<&str>, default: u64, max: u64) -> u64 {
    value.and_then(|v| v.trim().parse::<u64>().ok()).map(|v| v.min(max)).unwrap_or(default)
}
/// `LARP_MOUSE_CAMERA_HOLD_MS`, in µs.
static HOLD_US: LazyLock<u64> = LazyLock::new(|| {
    parse_ms(std::env::var("LARP_MOUSE_CAMERA_HOLD_MS").ok().as_deref(), DEFAULT_HOLD_MS, MAX_HOLD_MS) * 1000
});
/// `LARP_MOUSE_CAMERA_SMOOTH_MS`, in µs.
static SMOOTH_US: LazyLock<u64> = LazyLock::new(|| {
    parse_ms(std::env::var("LARP_MOUSE_CAMERA_SMOOTH_MS").ok().as_deref(), 0, MAX_SMOOTH_MS) * 1000
});

thread_local! {
    /// Calls of `look_pull` under way on this thread: `(real_ret, block)`.
    static LOOK_CALLS: RefCell<Vec<(u64, u64)>> = const { RefCell::new(Vec::new()) };
}

fn now_us() -> u64 {
    START.elapsed().as_micros() as u64 + 1
}

fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// The mapped image's size, from its headers.
fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers: `e_lfanew` at 0x3c, and the
    // 64-bit optional header's `SizeOfImage` at NT headers + 0x50.
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

fn bytes(base: usize, rva: usize, n: usize) -> Vec<u8> {
    if rva.saturating_add(n) > image_size(base) {
        return Vec::new();
    }
    // SAFETY: inside the mapped image, whose headers gave its size.
    unsafe { std::slice::from_raw_parts((base + rva) as *const u8, n) }.to_vec()
}

/// Whether the direct 1:1 mouse camera hook is installed (`LARP_MOUSE_CAMERA=direct`).
pub fn active() -> bool {
    BASE.load(Ordering::Acquire) != 0
}

/// Refreshes the cached radial-wheel state from the 8 ms input poll thread.
pub fn refresh_radial_wheel_cache() -> bool {
    let open = is_radial_wheel_active();
    RADIAL_WHEEL_CACHED.store(open, Ordering::Relaxed);
    RADIAL_WHEEL_CACHED_US.store(now_us(), Ordering::Release);
    open
}

fn cached_radial_wheel_active() -> bool {
    let last = RADIAL_WHEEL_CACHED_US.load(Ordering::Acquire);
    if last != 0 && now_us().saturating_sub(last) <= RADIAL_HINT_MAX_AGE_US {
        RADIAL_WHEEL_CACHED.load(Ordering::Relaxed)
    } else {
        is_radial_wheel_active()
    }
}

/// Raw mouse motion (counts), from `WM_INPUT` while the mouse is captured.
pub fn add_motion(dx: i32, dy: i32) {
    if BASE.load(Ordering::Relaxed) != 0 {
        let _ = CAM_D.fetch_update(Ordering::AcqRel, Ordering::Relaxed, |d| {
            let (x, y) = unpack(d);
            Some(pack(x.saturating_add(dx), y.saturating_add(dy)))
        });
    }
}

/// Drops motion not yet given to the camera (the mouse was let go).
pub fn clear_motion() {
    CAM_D.store(0, Ordering::Relaxed);
    let mut m = MOTION.lock().unwrap_or_else(|e| e.into_inner());
    m.held_x = 0.0;
    m.held_y = 0.0;
    m.moved_us = 0;
}

/// Whether the mouse turns the camera directly now: the hook is in, the
/// title asked for the camera lately, and no weapon / radio wheel is open.
/// Otherwise the mouse goes to the right stick.
pub fn camera_live() -> bool {
    if BASE.load(Ordering::Relaxed) == 0 || mouse::right_stick_mouse_active() {
        return false;
    }
    let last = LAST_LOOK_US.load(Ordering::Relaxed);
    last != 0 && now_us().saturating_sub(last) < LIVE_US && !cached_radial_wheel_active()
}

/// One step of the optional smoothing: of the counts held back plus the new
/// ones, the share `1 - e^(-dt/tau)` is handed out now and the rest held for
/// the next calls, so motion is spread out but never lost. A rest under
/// [`SMOOTH_REST`] counts is handed out whole. `tau_us == 0`: all at once.
fn smooth_step(held: &mut f32, new: f32, dt_us: u64, tau_us: u64) -> f32 {
    let total = *held + new;
    if tau_us == 0 {
        *held = 0.0;
        return total;
    }
    let out = total * (1.0 - (-(dt_us as f32) / tau_us as f32).exp());
    let rest = total - out;
    if rest.abs() < SMOOTH_REST {
        *held = 0.0;
        total
    } else {
        *held = rest;
        out
    }
}

/// What this call of the look function gets: the turn in counts since the
/// last hand-out (smoothed by `LARP_MOUSE_CAMERA_SMOOTH_MS`), repeated for the
/// second camera that asks within [`BLEND_US`], and whether its block is to
/// say "looked lately" (a turn now, or one within `LARP_MOUSE_CAMERA_HOLD_MS`).
/// Motion gathered while the camera was not asked for (menus, the map) is
/// dropped, so the view does not jump afterwards.
fn take_motion(block: usize) -> (f32, f32, bool) {
    let now = now_us();
    let last = LAST_LOOK_US.swap(now, Ordering::Relaxed);
    let mut m = MOTION.lock().unwrap_or_else(|e| e.into_inner());
    let recent = |m: &Motion| m.moved_us != 0 && now.saturating_sub(m.moved_us) < *HOLD_US;
    if block != m.block && m.block != 0 && now.saturating_sub(m.when) < BLEND_US {
        return (m.dx, m.dy, m.dx != 0.0 || m.dy != 0.0 || recent(&m));
    }
    let (dx, dy) = unpack(CAM_D.swap(0, Ordering::AcqRel));
    let (dx, dy) = (dx as f32, dy as f32);
    let (dx, dy) = if last == 0 || now.saturating_sub(last) >= LIVE_US {
        m.held_x = 0.0;
        m.held_y = 0.0;
        m.moved_us = 0;
        (0.0, 0.0)
    } else {
        let dt = now.saturating_sub(if m.when != 0 { m.when } else { last });
        let tau = *SMOOTH_US;
        (smooth_step(&mut m.held_x, dx, dt, tau), smooth_step(&mut m.held_y, dy, dt, tau))
    };
    if dx != 0.0 || dy != 0.0 {
        m.moved_us = now;
    }
    m.block = block;
    m.when = now;
    m.dx = dx;
    m.dy = dy;
    (dx, dy, dx != 0.0 || dy != 0.0 || recent(&m))
}

unsafe extern "C" fn look_entered(regs: *mut Regs) {
    // SAFETY: `callhook`'s saved volatile registers and stack return slot.
    let regs = unsafe { &mut *regs };
    let block = regs.rcx;
    if !ptr_ok(block) {
        return;
    }
    LOOK_CALLS.with(|c| c.borrow_mut().push((regs.ret, block)));
    regs.ret = AFTER.load(Ordering::Relaxed) as u64;
}

unsafe extern "C" fn look_returned(_rax: u64, slot: *mut u64) {
    let Some((ret, block)) = LOOK_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: `after_code`'s return-address slot on the stack.
    unsafe { *slot = ret };

    if !mouse::mouse_captured() {
        clear_motion();
        LAST_LOOK_US.store(now_us(), Ordering::Relaxed);
        return;
    }
    if cached_radial_wheel_active() || mouse::right_stick_mouse_active() {
        clear_motion();
        return;
    }
    let (dx, dy, looked) = take_motion(block as usize);
    if !looked {
        return;
    }
    let _ = std::panic::catch_unwind(|| {
        let base = BASE.load(Ordering::Relaxed);
        let sens = *CAMERA_SENS * mouse::camera_look_sensitivity();
        let invert_y = mouse::look_invert_y();
        // SAFETY: `block` is the live `LookInputBlock` whose callee just
        // filled `+0x00..+0x38`; `base + ENGINE_TIME_MS` lies inside mapped `.data`.
        unsafe {
            let zoom_x = (block as *const u8).add(0x30).cast::<f32>().read_unaligned();
            let zoom_y = (block as *const u8).add(0x34).cast::<f32>().read_unaligned();
            let sx = if zoom_x.is_finite() && (0.02..=2.0).contains(&zoom_x) { zoom_x } else { 1.0 };
            let sy = if zoom_y.is_finite() && (0.02..=2.0).contains(&zoom_y) { zoom_y } else { 1.0 };
            // Z up, right handed: the mouse right (+dx) turns clockwise
            // (-heading), the mouse up (-dy) raises the pitch.
            if dx != 0.0 || dy != 0.0 {
                let dh = -dx * sens * sx;
                let dp = if invert_y { dy } else { -dy } * sens * sy;
                let heading_ptr = (block as *mut u8).cast::<f32>();
                let pitch_ptr = (block as *mut u8).add(0x04).cast::<f32>();
                let cur_h = heading_ptr.read_unaligned();
                let cur_p = pitch_ptr.read_unaligned();
                heading_ptr.write_unaligned(if cur_h.is_finite() { cur_h + dh } else { dh });
                pitch_ptr.write_unaligned(if cur_p.is_finite() { cur_p + dp } else { dp });
            }
            // The block's "looked lately" fields, as a stick that moved; also
            // on calls with no new counts within the hold time after a turn.
            let now_ms = ((base + ENGINE_TIME_MS) as *const u32).read_unaligned();
            (block as *mut u8).add(0x8c).cast::<f32>().write_unaligned(1.0);
            (block as *mut u8).add(0x90).cast::<u32>().write_unaligned(now_ms);
            (block as *mut u8).add(0x94).write(1);
        }
    });
}

/// Whether the HUD component `hash` is shown, from the HUD manager's sorted
/// table (`count` entries at `entries`).
unsafe fn hud_comp_visible(base: usize, entries: u64, count: usize, hash: u32) -> bool {
    let (mut lo, mut hi) = (0usize, count);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        let entry = entries + (mid * 16) as u64;
        // SAFETY: the caller checked `entries` points at a table of `count` entries.
        let entry_hash = unsafe { (entry as *const u32).read_unaligned() };
        match entry_hash.cmp(&hash) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                // SAFETY: each pointer is checked before it is read through.
                unsafe {
                    let comp = ((entry + 8) as *const u64).read_unaligned();
                    if !ptr_ok(comp) {
                        return false;
                    }
                    let vtbl = (comp as *const u64).read_unaligned();
                    if !ptr_ok(vtbl)
                        || ((vtbl + 0x28) as *const u64).read_unaligned()
                            != (base + HUD_STD_STATE_VFN) as u64
                    {
                        return false;
                    }
                    if ((comp + 0x3a) as *const u8).read() != 2
                        || ((comp + 0x38) as *const u16).read_unaligned() != 0
                    {
                        return false;
                    }
                    let vis = ((comp + 0x34) as *const u32).read_unaligned();
                    return (vis & 2) != 0 || (vis & 1) == 0;
                }
            }
        }
    }
    false
}

/// The HUD table, when it is there: `(entries, count)`.
unsafe fn hud_table(base: usize) -> Option<(u64, usize)> {
    // SAFETY: `base + UI_HUD_MGR` lies in the known build's `.data`; the
    // manager is checked before it is read through.
    unsafe {
        let mgr = ((base + UI_HUD_MGR) as *const u64).read_unaligned();
        if !ptr_ok(mgr) {
            return None;
        }
        let entries = ((mgr + 0x20) as *const u64).read_unaligned();
        let count = ((mgr + 0x28) as *const u16).read_unaligned() as usize;
        ((1..=4096).contains(&count) && ptr_ok(entries)).then_some((entries, count))
    }
}

/// Whether the title shows its weapon / equipment / radio wheel
/// (`hud_quick_select`), and no pause or shop menu.
pub fn is_radial_wheel_active() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return false;
    }
    // SAFETY: `BASE` is set only for the known build; the RVAs lie in its `.data`.
    unsafe {
        if *((base + UI_FRONTEND_ACTIVE) as *const u8) != 0
            || *((base + USER_PAUSE) as *const u8) != 0
            || *((base + MENU_PAUSE) as *const u8) != 0
            || *((base + SYS_PAUSE) as *const u8) != 0
            || ((base + LOCAL_PLAYER) as *const u64).read_unaligned() == 0
        {
            return false;
        }
        if let Some((entries, count)) = hud_table(base) {
            if hud_comp_visible(base, entries, count, HUD_PAUSE_MENU)
                || hud_comp_visible(base, entries, count, HUD_SHOP_MENU)
            {
                return false;
            }
            return hud_comp_visible(base, entries, count, HUD_QUICK_SELECT);
        }
    }
    false
}

/// Places the look hook when `LARP_MOUSE_CAMERA=direct` and the image is
/// build 1.0.2.1 (its hook's prologue matches).
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    if !*WANTED {
        return;
    }
    let found = bytes(base, LOOK_PULL, LOOK_PULL_PROLOGUE.len());
    if found != LOOK_PULL_PROLOGUE {
        tracing::warn!(
            ?found,
            "mouse camera: the title's look function differs (another build?): the mouse stays on the right stick"
        );
        return;
    }
    let stub = match callhook::after_stub(look_returned) {
        Ok(stub) => stub,
        Err(e) => {
            tracing::warn!(error = %e, "mouse camera: no direct camera (after_stub failed)");
            return;
        }
    };
    AFTER.store(stub, Ordering::Relaxed);
    BASE.store(base, Ordering::Release);
    // SAFETY: the caller's promise; `hook_entry` checks the 8-byte prologue again.
    match unsafe { callhook::hook_entry(base + LOOK_PULL, &LOOK_PULL_PROLOGUE, look_entered) } {
        Ok(()) => tracing::info!(
            at = format_args!("{:#x}", PREFERRED + LOOK_PULL),
            radians_per_count = *CAMERA_SENS,
            "mouse camera: direct 1:1 camera hook installed (LARP_MOUSE_CAMERA=direct)"
        ),
        Err(e) => {
            BASE.store(0, Ordering::Release);
            tracing::warn!(error = %e, "mouse camera: hook not placed; the mouse stays on the right stick");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{pack, parse_direct_camera, parse_ms, smooth_step, unpack, SMOOTH_REST};

    #[test]
    fn counts_pack_into_one_word() {
        for (x, y) in [(0, 0), (5, -7), (-1, -1), (i32::MAX, i32::MIN), (-300, 42)] {
            assert_eq!(unpack(pack(x, y)), (x, y));
        }
    }

    #[test]
    fn hold_and_smooth_values_parse_and_clamp() {
        assert_eq!(parse_ms(None, 50, 500), 50);
        assert_eq!(parse_ms(Some(""), 50, 500), 50);
        assert_eq!(parse_ms(Some(" 0 "), 50, 500), 0);
        assert_eq!(parse_ms(Some("16"), 0, 50), 16);
        assert_eq!(parse_ms(Some("900"), 0, 50), 50);
        assert_eq!(parse_ms(Some("-3"), 7, 50), 7);
        assert_eq!(parse_ms(Some("off"), 7, 50), 7);
    }

    #[test]
    fn smoothing_off_hands_out_everything() {
        let mut held = 0.0;
        assert_eq!(smooth_step(&mut held, 12.0, 16_000, 0), 12.0);
        assert_eq!(held, 0.0);
    }

    #[test]
    fn smoothing_spreads_but_keeps_every_count() {
        let mut held = 0.0;
        let mut given = 0.0;
        // Uneven input, as when the mouse's reports reach the calls in bursts.
        for new in [30.0, 0.0, 60.0, 0.0, 30.0, 30.0, 0.0, 0.0] {
            let out = smooth_step(&mut held, new, 16_667, 20_000);
            assert!(out.abs() <= new.abs() + 60.0);
            given += out;
        }
        for _ in 0..200 {
            given += smooth_step(&mut held, 0.0, 16_667, 20_000);
        }
        assert_eq!(held, 0.0);
        assert!((given - 150.0).abs() < 1e-3, "{given}");
    }

    #[test]
    fn smoothing_evens_out_bursts() {
        // 0, 2x, 1x per frame turns into steps closer to each other.
        let (mut held, mut out) = (0.0, Vec::new());
        for new in [0.0, 40.0, 20.0, 0.0, 40.0, 20.0, 0.0, 40.0, 20.0] {
            out.push(smooth_step(&mut held, new, 16_667, 20_000));
        }
        let tail = &out[3..];
        let (lo, hi) = tail.iter().fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        assert!(hi - lo < 40.0, "{out:?}");
    }

    #[test]
    fn smoothing_rest_below_threshold_is_flushed() {
        let mut held = 0.0;
        let out = smooth_step(&mut held, SMOOTH_REST / 2.0, 1, 50_000);
        assert_eq!(out, SMOOTH_REST / 2.0);
        assert_eq!(held, 0.0);
    }

    #[test]
    fn direct_camera_defaults_on_with_stick_opt_out() {
        assert!(parse_direct_camera(None));
        assert!(parse_direct_camera(Some("")));
        assert!(parse_direct_camera(Some("direct")));
        assert!(parse_direct_camera(Some("1")));
        assert!(parse_direct_camera(Some("native")));
        assert!(!parse_direct_camera(Some("stick")));
        assert!(!parse_direct_camera(Some("emulated")));
        assert!(!parse_direct_camera(Some("0")));
        assert!(!parse_direct_camera(Some("off")));
        assert!(!parse_direct_camera(Some("false")));
        assert!(!parse_direct_camera(Some(" OFF ")));
    }
}
