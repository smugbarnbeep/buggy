//! The mouse on the title's list menus (pause menu, front end), build 1.0.2.1
//! (RVAs from the preferred base `0x140000000`). On by default with mouse and
//! keyboard; `LARP_MENU_POINTER=0` turns it off.
//!
//! The menus have only focus behaviours, no cursor ones, and the title's
//! cursor manager was removed: this module is it. While a game menu is up
//! (`crate::vehicle::on_game_menu`), not the world map (`crate::mapmouse` has
//! it) nor the F10 menu, `gameinput::mouse` lets the mouse go and feeds
//! [`on_message`]. No input is simulated; everything goes through the
//! title's own functions, in the UI's per-frame update:
//! - hover: a real move onto an item puts the title's focus there
//!   ([`act::focus`]); one focus visual is kept ([`act::one_focus_visual`]);
//! - left click: the item is focused and accepted as the pad's A
//!   ([`act::accept`]). An accept can open or close a screen and free the
//!   widgets the look holds (Settings from the pause menu crashed): after it
//!   the look ends, what it kept is dropped, and the pointer waits 300 ms;
//! - on a slider row a click on an arrow steps the value (the adjustable's
//!   own handler), on the bar sets it there, and holding the button drags it;
//! - wheel: one D-pad step per notch in the focused list (the title's step,
//!   the list scrolls with the focus). Wheel and keys suspend the hover until
//!   the mouse really moves.
//!
//! Where it runs: right after the UI's queue drain in its per-frame update
//! (`0x31f560`, or the UI manager's `0xcab0f0` on the screens where that does
//! not run): the UI's owner thread, its data store locked. The screens on now
//! are the roots of the navigations the title calls (vtable slots of
//! `uiScreenNavigationBehavior` through a noting thunk; slot 0, the
//! destructor, forgets one). Every function used must have build 1.0.2.1's
//! bytes, or nothing is installed; every read of title memory is checked
//! (`crate::memcheck`) and nothing of the title is called on an object
//! before its class is known (`ui`).
//!
//! A slimmed fork of Nicolas Ferreira's menu pointer (larpcity/larp#2371..#2377,
//! #2379), as ported to larp-amd in iceboerg00/larp-amd#980. Hook pattern as
//! `crate::mapmouse` (from Darner, GPL-3.0, TrustNo1); this module is under
//! the same licence.

pub mod act;
pub mod ui;

use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Instant;

use larp_loader::callhook;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_READWRITE, VirtualAlloc, VirtualProtect};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

use act::*;
use ui::*;

/// The navigation's slots 0..2 and the slots taken: destructor, event
/// handler, and three the UI calls on its navigations (13 and 15 are empty).
const NAV_FIRST: [usize; 3] = [0x0232_f510, 0x0232_f590, 0x0232_e340];
const NAV_SLOTS: [(usize, usize); 5] = [(0, 0x0232_f510), (8, 0x0186_01e0), (10, 0x0595_5790), (13, 0x0000_4380), (15, 0x0000_4380)];
/// The hotkeys' slots 0..2 and the slots taken (destructor, event handler).
const HOTKEY_FIRST: [usize; 3] = [0x0232_cec0, 0x022f_9850, 0x0067_f210];
const HOTKEY_SLOTS: [(usize, usize); 2] = [(0, 0x0232_cec0), (8, 0x00f2_c1d0)];
/// The UI's per-frame update and its queue drain call.
const FRAME_UPDATE: usize = 0x0031_f560;
const FRAME_UPDATE_CODE: [u8; 9] = [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x28];
const QUEUE_DRAIN_SITE: usize = 0x0031_f5f2;
const QUEUE_DRAIN: usize = 0x0031_f670;
const QUEUE_DRAIN_CODE: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x50];
/// The UI manager's update: drains the same queue where `0x31f560` does not
/// run (Terms, account selection).
const MANAGER_UPDATE: usize = 0x00ca_b0f0;
const MANAGER_UPDATE_CODE: [u8; 13] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0xc5, 0xf8, 0x29, 0x74, 0x24, 0x20];
const MANAGER_DRAIN_SITE: usize = 0x00ca_b13e;

/// Live navigations and hotkeys (noted by their slots) and when last seen.
const LIVE_MAX: usize = 64;
static LIVE: [AtomicU64; LIVE_MAX] = [const { AtomicU64::new(0) }; LIVE_MAX];
static LIVE_SEEN: [AtomicU64; LIVE_MAX] = [const { AtomicU64::new(0) }; LIVE_MAX];
static HOTKEYS: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];
static HOTKEYS_SEEN: [AtomicU64; 32] = [const { AtomicU64::new(0) }; 32];
/// A slot this long unseen may be reused.
const STALE_US: u64 = 3_000_000;

/// The mouse over the client area (share of it), the click waiting for the
/// next look, wheel notches not yet applied.
static POS: AtomicU64 = AtomicU64::new(pack(0.5, 0.5));
static MOVES: AtomicU64 = AtomicU64::new(0);
static ANCHOR: AtomicU64 = AtomicU64::new(u64::MAX);
static CLICK: AtomicU64 = AtomicU64::new(0);
static CLICK_US: AtomicU64 = AtomicU64::new(0);
static WHEEL_REST: AtomicI32 = AtomicI32::new(0);
static WHEEL_STEPS: AtomicI32 = AtomicI32::new(0);
static LAST_WHEEL_US: AtomicU64 = AtomicU64::new(0);
/// The left button is down (a drag on a bar follows it).
static BUTTON_HELD: AtomicBool = AtomicBool::new(false);
/// The hover waits for a real move (after the wheel or keys moved the focus).
static HOVER_SUSPENDED: AtomicBool = AtomicBool::new(false);
/// A move this far (client pixels, either axis) is real; after the wheel or
/// keys, this far and [`WHEEL_HOLD_US`] after the last notch.
const MOVE_PX: i32 = 3;
const SUSPENDED_MOVE_PX: i32 = 24;
const WHEEL_HOLD_US: u64 = 300_000;
const WHEEL_NOTCH: i32 = 120;
/// A focus change this soon after one of ours is ours, not the keys'.
const OURS_US: u64 = 300_000;
/// After an accept, the pointer keeps its hands off the UI this long.
const QUIET_AFTER_ACCEPT_US: u64 = 300_000;
static QUIET_UNTIL_US: AtomicU64 = AtomicU64::new(0);
/// A game menu was up this recently (switching screens drops it for a few frames).
const MENU_GRACE_US: u64 = 300_000;
static MENU_LAST_US: AtomicU64 = AtomicU64::new(0);
/// The look found a screen to work on this recently.
static SCREEN_SEEN_US: AtomicU64 = AtomicU64::new(0);
const SCREEN_FRESH_US: u64 = 500_000;

static ON: LazyLock<bool> = LazyLock::new(|| !std::env::var_os("LARP_MENU_POINTER").is_some_and(|v| v == "0"));

const fn pack(x: f32, y: f32) -> u64 {
    ((x.to_bits() as u64) << 32) | y.to_bits() as u64
}

fn unpack(v: u64) -> [f32; 2] {
    [f32::from_bits((v >> 32) as u32), f32::from_bits(v as u32)]
}

fn now_us() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_micros() as u64
}

/// A game menu is shown for the pointer: not the world map, not F10.
fn menu_shown() -> bool {
    if BASE.load(Ordering::Relaxed) == 0 || crate::mapmouse::is_map_active() || crate::settings::is_open() {
        return false;
    }
    let now = now_us();
    if crate::vehicle::on_game_menu() {
        MENU_LAST_US.store(now.max(1), Ordering::Relaxed);
        return true;
    }
    let last = MENU_LAST_US.load(Ordering::Relaxed);
    last != 0 && now.saturating_sub(last) < MENU_GRACE_US
}

/// The pointer has a menu screen now: the mouse should be let go for it and
/// its messages handed to [`on_message`].
pub fn menu_up() -> bool {
    // The atomic first: this runs for every raw mouse packet in play.
    now_us().saturating_sub(SCREEN_SEEN_US.load(Ordering::Relaxed)) < SCREEN_FRESH_US && menu_shown()
}

/// The mouse was just let go for a menu: its first position only anchors
/// (the cursor shows up wherever it is; that is not a move onto an item).
pub fn let_go() {
    ANCHOR.store(u64::MAX, Ordering::Relaxed);
}

fn suspend_hover() {
    HOVER_SUSPENDED.store(true, Ordering::Relaxed);
}

/// The window's mouse messages while [`menu_up`] (its thread). Only noted
/// here; the next look acts on them. The title still gets them.
pub fn on_message(hwnd: HWND, message: u32, wparam: usize, lparam: isize) {
    let (x, y) = ((lparam & 0xffff) as i16 as i32, ((lparam >> 16) & 0xffff) as i16 as i32);
    let norm = || {
        let mut rect = RECT::default();
        // SAFETY: a plain query on the live window.
        (unsafe { wm::GetClientRect(hwnd, &mut rect) } != 0).then(|| {
            let (w, h) = ((rect.right - rect.left).max(1) as f32, (rect.bottom - rect.top).max(1) as f32);
            pack((x as f32 / w).clamp(0.0, 1.0), (y as f32 / h).clamp(0.0, 1.0))
        })
    };
    match message {
        wm::WM_MOUSEMOVE => {
            // MK_LBUTTON: a button-up missed does not keep a drag going.
            BUTTON_HELD.store(wparam & 0x1 != 0, Ordering::Relaxed);
            let Some(p) = norm() else { return };
            POS.store(p, Ordering::Relaxed);
            let anchor = ANCHOR.load(Ordering::Relaxed);
            let (ax, ay) = ((anchor >> 32) as i32, anchor as u32 as i32);
            let suspended = HOVER_SUSPENDED.load(Ordering::Relaxed);
            let threshold = if suspended { SUSPENDED_MOVE_PX } else { MOVE_PX };
            let here = ((x as u32 as u64) << 32) | u64::from(y as u32);
            if anchor == u64::MAX {
                ANCHOR.store(here, Ordering::Relaxed);
                return;
            }
            let real = (x - ax).abs() >= threshold || (y - ay).abs() >= threshold;
            if real && now_us().saturating_sub(LAST_WHEEL_US.load(Ordering::Relaxed)) >= WHEEL_HOLD_US {
                ANCHOR.store(here, Ordering::Relaxed);
                HOVER_SUSPENDED.store(false, Ordering::Relaxed);
                MOVES.fetch_add(1, Ordering::Relaxed);
            }
        }
        wm::WM_LBUTTONDOWN => {
            if let Some(p) = norm() {
                POS.store(p, Ordering::Relaxed);
                CLICK.store(p, Ordering::Relaxed);
                CLICK_US.store(now_us().max(1), Ordering::Relaxed);
                HOVER_SUSPENDED.store(false, Ordering::Relaxed);
                BUTTON_HELD.store(true, Ordering::Relaxed);
            }
        }
        wm::WM_LBUTTONUP | wm::WM_KILLFOCUS | wm::WM_CAPTURECHANGED => BUTTON_HELD.store(false, Ordering::Relaxed),
        wm::WM_MOUSEWHEEL => {
            let delta = i32::from(((wparam >> 16) & 0xffff) as u16 as i16);
            let total = WHEEL_REST.fetch_add(delta, Ordering::Relaxed) + delta;
            let notches = total / WHEEL_NOTCH;
            LAST_WHEEL_US.store(now_us(), Ordering::Relaxed);
            // After the wheel the next position is the new anchor (a hand on the mouse jitters).
            ANCHOR.store(((x as u32 as u64) << 32) | u64::from(y as u32), Ordering::Relaxed);
            suspend_hover();
            if notches != 0 {
                WHEEL_REST.fetch_sub(notches * WHEEL_NOTCH, Ordering::Relaxed);
                WHEEL_STEPS.fetch_add(notches.clamp(-8, 8), Ordering::Relaxed);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------
// The look (the UI's per-frame update).
// ---------------------------------------------------------------------------

struct State {
    /// The screen worked on, and when each focused screen was last usable.
    chosen: u64,
    usable_seen: Vec<(u64, u64)>,
    /// The focus the last look left, the mouse moves it looked at, the item
    /// the cursor stands for, when we last moved the focus.
    last_focus: u64,
    moves_seen: u64,
    pointer: u64,
    ours_us: u64,
    drag: Option<Drag>,
}

/// A bar being dragged: its item, ranged behaviour, bar rect, last position set.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    item: u64,
    ranged: u64,
    bar: [f32; 4],
    t: f32,
}

impl Drag {
    /// The position to set for the mouse at `x`, if the drag goes on and it
    /// changed: `None` ends it (button up, the item gone or not the same bar).
    fn next(&mut self, held: bool, same_bar: bool, x: Option<f32>) -> Result<Option<f32>, ()> {
        if !held || !same_bar {
            return Err(());
        }
        let Some(x) = x else { return Ok(None) };
        let t = bar_position(&self.bar, x);
        if (t - self.t).abs() <= 1e-4 {
            return Ok(None);
        }
        self.t = t;
        Ok(Some(t))
    }
}

static STATE: Mutex<State> =
    Mutex::new(State { chosen: 0, usable_seen: Vec::new(), last_focus: 0, moves_seen: 0, pointer: 0, ours_us: 0, drag: None });

impl State {
    fn reset(&mut self) {
        self.chosen = 0;
        self.usable_seen.clear();
        self.last_focus = 0;
        self.pointer = 0;
        self.drag = None;
    }
}

/// The mouse in the UI's coordinates (a share of the root's canvas).
fn ui_point(canvas: &[f32; 4], pos: [f32; 2]) -> Option<[f32; 2]> {
    rect_ok(canvas).then(|| [canvas[0] + pos[0] * canvas[2], canvas[1] + pos[1] * canvas[3]])
}

/// Which focused screen gets the mouse: one that newly became usable (not
/// in the last 0.5 s: a screen opened on top), else the one kept, else the
/// newest. Two screens with the focus at once swapping every frame must not
/// swap the input with them.
fn choose(st: &mut State, usable: &[u64], now: u64) -> Option<u64> {
    let fresh = |seen: &[(u64, u64)], r: u64| seen.iter().any(|&(s, at)| s == r && now.saturating_sub(at) < 500_000);
    let newcomer = usable.iter().copied().find(|&r| !fresh(&st.usable_seen, r));
    for &r in usable {
        match st.usable_seen.iter_mut().find(|(s, _)| *s == r) {
            Some(e) => e.1 = now,
            None => st.usable_seen.push((r, now)),
        }
    }
    st.usable_seen.retain(|&(_, at)| now.saturating_sub(at) < 3_000_000);
    let chosen = newcomer.or_else(|| usable.contains(&st.chosen).then_some(st.chosen)).or_else(|| usable.last().copied())?;
    if chosen != st.chosen {
        st.chosen = chosen;
        st.pointer = 0;
        st.drag = None;
    }
    Some(chosen)
}

/// # Safety
/// From the UI's per-frame update after its queue drain (owner thread, store
/// locked); every function's bytes matched at install.
unsafe fn frame_update(base: usize) {
    // SAFETY: every address is a navigation our thunks noted or read out of one
    // through the checked reads, on the UI's owner thread; the title's
    // functions at `base` matched build 1.0.2.1 at install.
    unsafe {
        let Ok(mut st) = STATE.try_lock() else { return };
        let now = now_us();
        let quiet = now < QUIET_UNTIL_US.load(Ordering::Relaxed);
        if quiet || !menu_shown() {
            st.reset();
            CLICK_US.store(0, Ordering::Relaxed);
            WHEEL_STEPS.store(0, Ordering::Relaxed);
            return;
        }
        // The focused screens on now, with their items.
        let mut roots: Vec<u64> = Vec::new();
        for cell in &LIVE {
            let nav = cell.load(Ordering::Acquire);
            if nav != 0
                && let Some(root) = root_of(base, nav)
                && !roots.contains(&root)
            {
                roots.push(root);
            }
        }
        let screens: Vec<Root> = roots
            .into_iter()
            .filter(|&r| rd::<u8>(r + NAV_HAS_FOCUS) != 0)
            .filter_map(|r| screen(base, r))
            .filter(|s| !s.items.is_empty())
            .collect();
        let usable: Vec<u64> = screens.iter().map(|s| s.nav).collect();
        let Some(chosen) = choose(&mut st, &usable, now) else { return };
        let Some(r) = screens.iter().find(|s| s.nav == chosen) else { return };
        SCREEN_SEEN_US.store(now, Ordering::Relaxed);
        if crate::modules::gameinput::mouse::mouse_captured() {
            st.pointer = 0;
            st.drag = None;
            CLICK_US.store(0, Ordering::Relaxed);
            WHEEL_STEPS.store(0, Ordering::Relaxed);
            return;
        }
        look(base, &mut st, r, now);
    }
}

/// Hover, click and wheel on the chosen screen.
///
/// # Safety
/// As [`frame_update`]; `r` from this look.
unsafe fn look(base: usize, st: &mut State, r: &Root, now: u64) {
    // SAFETY: as `frame_update`.
    unsafe {
        // The keys or the pad moved the focus: the hover waits for a real move.
        let focus = if r.focused != 0 { r.focused } else { st.last_focus };
        if st.last_focus != 0 && focus != st.last_focus && now.saturating_sub(st.ours_us) > OURS_US {
            suspend_hover();
        }
        let pos = unpack(POS.load(Ordering::Relaxed));
        let hit_at = |p: [f32; 2]| ui_point(&r.canvas, p).and_then(|p| r.items.iter().find(|i| contains(&i.rect, p)).copied());
        let hit = hit_at(pos);
        // Only a real move retargets (a list scrolling under a still mouse moves nothing).
        let moves = MOVES.load(Ordering::Relaxed);
        let moved = moves != st.moves_seen;
        st.moves_seen = moves;
        let suspended = HOVER_SUSPENDED.load(Ordering::Relaxed);
        if moved || suspended || !r.items.iter().any(|i| i.widget == st.pointer) {
            st.pointer = if suspended { 0 } else { hit.map_or(0, |i| i.widget) };
        }
        let mut focus = focus;
        if moved
            && !suspended
            && let Some(item) = hit
            && item.widget != focus
            && act::focus(base, r, &item)
        {
            focus = item.widget;
            st.ours_us = now;
        }
        one_focus_visual(base, r, focus);
        st.last_focus = focus;

        // Left click: focus and accept the item under it (a click older than
        // half a second, or on no item, is dropped).
        let click_us = CLICK_US.swap(0, Ordering::Relaxed);
        if click_us != 0
            && now.saturating_sub(click_us) < 500_000
            && let Some(item) = hit_at(unpack(CLICK.load(Ordering::Relaxed)))
        {
            if item.widget != focus {
                act::focus(base, r, &item);
            }
            // A slider: its arrows step it, its bar sets it (and a held button drags).
            let p = ui_point(&r.canvas, unpack(CLICK.load(Ordering::Relaxed)));
            let ranged = ranged_of(item.widget);
            let controls = slider_controls(item.rect, &row_rects(base, &item));
            match p.and_then(|p| slider_hit(&controls, ranged != 0, p)) {
                Some(SliderHit::Arrow(dir)) => {
                    adjust(base, item.widget, dir);
                    st.ours_us = now;
                    return;
                }
                Some(SliderHit::Bar(t)) => {
                    set_ranged(base, ranged, t);
                    st.drag = controls.bar.map(|bar| Drag { item: item.widget, ranged, bar, t });
                    st.ours_us = now;
                    return;
                }
                None => {}
            }
            let hotkeys: Vec<u64> = HOTKEYS
                .iter()
                .zip(&HOTKEYS_SEEN)
                .filter(|(_, seen)| now.saturating_sub(seen.load(Ordering::Relaxed)) <= STALE_US)
                .map(|(h, _)| h.load(Ordering::Acquire))
                .filter(|&h| h != 0)
                .collect();
            accept(base, item.widget, &hotkeys);
            // The screen may be gone now: nothing more, nothing kept.
            QUIET_UNTIL_US.store(now_us() + QUIET_AFTER_ACCEPT_US, Ordering::Relaxed);
            st.reset();
            return;
        }

        // Drag: the button held after a click on a bar sets the value by position.
        if let Some(mut drag) = st.drag {
            let same = r.items.iter().any(|i| i.widget == drag.item) && ranged_of(drag.item) == drag.ranged;
            let x = ui_point(&r.canvas, pos).map(|p| p[0]);
            st.drag = match drag.next(BUTTON_HELD.load(Ordering::Relaxed), same, x) {
                Err(()) => None,
                Ok(t) => {
                    if let Some(t) = t {
                        set_ranged(base, drag.ranged, t);
                    }
                    Some(drag)
                }
            };
        }

        // Wheel: the title's D-pad step per notch in the focused list.
        let wheel = WHEEL_STEPS.swap(0, Ordering::Relaxed);
        if wheel != 0 {
            let leaf = r.items.iter().find(|i| i.widget == focus).map_or(r.nav, |i| i.leaf);
            let (dx, dy) = wheel_direction(rd::<i32>(leaf + NAV_GRID), rd::<i32>(leaf + NAV_GRID + 4), wheel > 0);
            for _ in 0..wheel.unsigned_abs() {
                if nav_step(base, leaf, dx, dy) != 2 {
                    break;
                }
            }
            st.ours_us = now_us();
            let f = focused_widget(base, r.nav);
            if f != 0 {
                st.last_focus = f;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Hooks.
// ---------------------------------------------------------------------------

/// Notes `this` in a table of live objects (a stale entry is reused).
fn remember(table: &[AtomicU64], seen: &[AtomicU64], this: u64, now: u64) {
    let mut free = None;
    for (i, cell) in table.iter().enumerate() {
        let v = cell.load(Ordering::Relaxed);
        if v == this {
            seen[i].store(now, Ordering::Relaxed);
            return;
        }
        if free.is_none() && (v == 0 || now.saturating_sub(seen[i].load(Ordering::Relaxed)) > STALE_US) {
            free = Some(i);
        }
    }
    if let Some(i) = free {
        seen[i].store(now, Ordering::Relaxed);
        table[i].store(this, Ordering::Release);
    }
}

fn forget(table: &[AtomicU64], this: u64) {
    for cell in table {
        let _ = cell.compare_exchange(this, 0, Ordering::AcqRel, Ordering::Relaxed);
    }
}

/// The thread the navigations' event handler (slot 8) ran on last.
static NAV_EVENT_THREAD: AtomicU32 = AtomicU32::new(0);

/// From the navigation thunks: `slot`, `this` = the nav.
unsafe extern "C" fn on_nav(slot: u32, this: u64) {
    match slot {
        0 => forget(&LIVE, this),
        _ => {
            if slot == 8 {
                // SAFETY: a plain thread query.
                NAV_EVENT_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
            }
            remember(&LIVE, &LIVE_SEEN, this, now_us());
        }
    }
}

/// From the hotkey thunks.
unsafe extern "C" fn on_hotkey(slot: u32, this: u64) {
    if slot == 0 {
        forget(&HOTKEYS, this);
    } else {
        remember(&HOTKEYS, &HOTKEYS_SEEN, this, now_us());
    }
}

/// The thunk for one slot: calls `callback(slot: u32, this: u64)` (C ABI),
/// then jumps to `original` with the caller's argument registers, `xmm0..5`
/// and stack. (No CFG in build 1.0.2.1: an indirect call may land on our page.)
fn thunk(slot: u32, callback: usize, original: usize) -> Vec<u8> {
    let mut c = vec![0x51, 0x52, 0x41, 0x50, 0x41, 0x51]; // push rcx; push rdx; push r8; push r9
    c.extend([0x48, 0x81, 0xEC, 0x88, 0, 0, 0]); // sub rsp, 0x88 (16-byte aligned at the call)
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x7F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu [rsp+0x20+16x], xmmX
    }
    c.extend([0x48, 0x89, 0xCA]); // mov rdx, rcx (this)
    c.push(0xB9); // mov ecx, slot
    c.extend(slot.to_le_bytes());
    c.extend([0x48, 0xB8]); // mov rax, callback
    c.extend((callback as u64).to_le_bytes());
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x6F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu xmmX, [rsp+..]
    }
    c.extend([0x48, 0x81, 0xC4, 0x88, 0, 0, 0]); // add rsp, 0x88
    c.extend([0x41, 0x59, 0x41, 0x58, 0x5A, 0x59]); // pop r9; pop r8; pop rdx; pop rcx
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    c.extend((original as u64).to_le_bytes());
    c
}

/// Whether a class's vtable holds build 1.0.2.1's functions in slots 0..2 and `slots`.
///
/// # Safety
/// `base` is the mapped title image.
unsafe fn vtable_matches(base: usize, vtable: usize, first: [usize; 3], slots: &[(usize, usize)]) -> bool {
    // SAFETY: inside the mapped image (its size checked first).
    unsafe {
        let holds = |slot: usize, f: usize| ((base + vtable + slot * 8) as *const usize).read_unaligned() == base + f;
        vtable + 0x100 <= image_size(base) && (0..3).all(|i| holds(i, first[i])) && slots.iter().all(|&(s, f)| holds(s, f))
    }
}

/// Points a class's vtable slots at noting thunks `callback(slot, this)`.
///
/// # Safety
/// `base` is the mapped title image, no title thread runs yet, [`vtable_matches`] said yes.
unsafe fn take_slots(base: usize, vtable: usize, slots: &[(usize, usize)], callback: usize) -> usize {
    // SAFETY: the caller's promise: only the class's `.rdata` slots and our own page are written.
    unsafe {
        let codes: Vec<Vec<u8>> = slots.iter().map(|&(s, f)| thunk(s as u32, callback, base + f)).collect();
        let stride = codes.iter().map(Vec::len).max().unwrap_or(0).next_multiple_of(16);
        let bytes = stride * codes.len();
        let page = VirtualAlloc(std::ptr::null(), bytes, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as usize;
        if page == 0 {
            return 0;
        }
        for (i, code) in codes.iter().enumerate() {
            std::ptr::copy_nonoverlapping(code.as_ptr(), (page + i * stride) as *mut u8, code.len());
        }
        let mut old = 0;
        if VirtualProtect(page as _, bytes, PAGE_EXECUTE_READ, &mut old) == 0
            || FlushInstructionCache(GetCurrentProcess(), page as _, bytes) == 0
        {
            return 0;
        }
        let mut written = 0;
        for (i, &(slot, f)) in slots.iter().enumerate() {
            let at = base + vtable + slot * 8;
            let mut was = 0;
            if VirtualProtect(at as _, 8, PAGE_READWRITE, &mut was) == 0 {
                continue;
            }
            if (at as *const usize).read_unaligned() == base + f {
                (at as *mut usize).write_unaligned(page + i * stride);
                written += 1;
            }
            VirtualProtect(at as _, 8, was, &mut was);
        }
        written
    }
}

thread_local! {
    /// Calls of the queue drain under way on this thread: their real return.
    static DRAIN_CALLS: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}
static FRAME_AFTER: AtomicUsize = AtomicUsize::new(0);
static MANAGER_AFTER: AtomicUsize = AtomicUsize::new(0);
static SETTINGS_REFRESH: OnceLock<fn()> = OnceLock::new();

fn refresh_settings() {
    if let Some(&refresh) = SETTINGS_REFRESH.get() {
        let _ = std::panic::catch_unwind(refresh);
    }
}
/// The skeleton's update ran last: thread, time (0: never), presented frame.
static SKELETON_THREAD: AtomicU32 = AtomicU32::new(0);
static SKELETON_US: AtomicU64 = AtomicU64::new(0);
static SKELETON_FRAME: AtomicU64 = AtomicU64::new(0);

/// Before a hooked `call 0x31f670`: its return goes through `after`'s stub.
///
/// # Safety
/// `regs` is `callhook`'s saved registers and return slot for this call.
unsafe fn divert(regs: *mut callhook::Regs, after: &AtomicUsize) {
    let after = after.load(Ordering::Relaxed);
    if after != 0 {
        // SAFETY: the caller's promise.
        let regs = unsafe { &mut *regs };
        DRAIN_CALLS.with(|c| c.borrow_mut().push(regs.ret));
        regs.ret = after as u64;
    }
}

/// After the drain: the real return put back.
///
/// # Safety
/// `slot` is the stub's return-address slot on this thread's stack.
unsafe fn restore(slot: *mut u64) {
    let Some(ret) = DRAIN_CALLS.with(|c| c.borrow_mut().pop()) else {
        std::process::abort();
    };
    // SAFETY: the caller's promise.
    unsafe { *slot = ret };
}

unsafe extern "C" fn frame_before(regs: *mut callhook::Regs) {
    // SAFETY: `callhook`'s saved registers for this call.
    unsafe { divert(regs, &FRAME_AFTER) }
}

unsafe extern "C" fn frame_after(_rax: u64, slot: *mut u64) {
    // SAFETY: the stub's return slot.
    unsafe { restore(slot) };
    // The Settings tab also runs with mouse navigation disabled. Its pending
    // update must reach the UI owner even in a frame without pointer events.
    refresh_settings();
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return;
    }
    // SAFETY: a plain thread query.
    SKELETON_THREAD.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
    SKELETON_FRAME.store(larp_gpu::frame::current(), Ordering::Relaxed);
    SKELETON_US.store(now_us().max(1), Ordering::Relaxed);
    // SAFETY: the UI's per-frame update, after its queue drain.
    let _ = std::panic::catch_unwind(|| unsafe { frame_update(base) });
}

unsafe extern "C" fn manager_before(regs: *mut callhook::Regs) {
    // SAFETY: `callhook`'s saved registers for this call.
    unsafe { divert(regs, &MANAGER_AFTER) }
}

/// The UI manager's update leaves the look to the skeleton's when that ran
/// on the same thread in this presented frame or the one before, less than
/// 0.5 s ago (the time bound covers a frame counter that stopped).
fn manager_leaves_it(thread: u32, now_us: u64, frame: u64, skeleton: (u32, u64, u64)) -> bool {
    let (skeleton_thread, skeleton_us, skeleton_frame) = skeleton;
    skeleton_us != 0 && skeleton_thread == thread && frame.saturating_sub(skeleton_frame) <= 1 && now_us.saturating_sub(skeleton_us) < 500_000
}

unsafe extern "C" fn manager_after(_rax: u64, slot: *mut u64) {
    // SAFETY: the stub's return slot.
    unsafe { restore(slot) };
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: a plain thread query.
    let thread = unsafe { GetCurrentThreadId() };
    let skeleton = (
        SKELETON_THREAD.load(Ordering::Relaxed),
        SKELETON_US.load(Ordering::Relaxed),
        SKELETON_FRAME.load(Ordering::Relaxed),
    );
    // Only where the skeleton's update does not run, and on the navigations' thread.
    if base == 0
        || manager_leaves_it(thread, now_us(), larp_gpu::frame::current(), skeleton)
        || NAV_EVENT_THREAD.load(Ordering::Relaxed) != thread
    {
        return;
    }
    refresh_settings();
    // SAFETY: the UI manager's update, its lock held, after its queue drain.
    let _ = std::panic::catch_unwind(|| unsafe { frame_update(base) });
}

/// Redirects `call 0x31f670` at `site` through `before`, its return through `after`'s stub.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
unsafe fn hook_drain(base: usize, site: usize, before: callhook::Before, after: callhook::After, cell: &AtomicUsize) -> bool {
    let Ok(stub) = callhook::after_stub(after) else { return false };
    cell.store(stub, Ordering::Relaxed);
    // SAFETY: the caller's promise; `redirect_call` checks the call's target.
    let ok = unsafe { callhook::redirect_call(base + site, base + QUEUE_DRAIN, before) }.is_ok();
    if !ok {
        cell.store(0, Ordering::Relaxed);
    }
    ok
}

/// Settings and menu navigation share this single UI queue callback. Installation
/// is serial, before the first title thread. No pointer state is needed here.
unsafe fn ensure_frame_drain(base: usize) -> bool {
    // SAFETY: the caller supplies the mapped image before the title runs.
    unsafe {
        FRAME_AFTER.load(Ordering::Acquire) != 0
            || (bytes_match(base, FRAME_UPDATE, &FRAME_UPDATE_CODE)
                && bytes_match(base, QUEUE_DRAIN, &QUEUE_DRAIN_CODE)
                && hook_drain(base, QUEUE_DRAIN_SITE, frame_before, frame_after, &FRAME_AFTER))
    }
}

/// Register a Settings refresh on the UI owner thread, independent of hover/click.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install_settings_refresh(base: usize, refresh: fn()) -> bool {
    // SAFETY: the caller's promise, as for the pointer installation.
    (unsafe { ensure_frame_drain(base) }) && SETTINGS_REFRESH.set(refresh).is_ok()
}

/// Installs the pointer when `LARP_MENU_POINTER` is not `0` and every
/// function used has build 1.0.2.1's bytes.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(base: usize) {
    // SAFETY: the caller's promise: the image's headers, code bytes and `.rdata`
    // slots are read; only those slots, two call sites and our own pages are written.
    unsafe {
        if !*ON {
            return;
        }
        let code: [(usize, &[u8]); 35] = [
            (HANDLERS[3], &HANDLER_CODES[3]),
            (ADJ_TYPE_READ, &ADJ_TYPE_READ_CODE),
            (ADJ_MESSAGE_TYPE, &ADJ_MESSAGE_TYPE_CODE),
            (RANGED_TYPE_READ, &RANGED_TYPE_READ_CODE),
            (RANGED_SET, &RANGED_SET_CODE),
            (FOCUS_NEAREST, &FOCUS_NEAREST_CODE),
            (FOCUS_SYNC, &FOCUS_SYNC_CODE),
            (DROP_BRANCH, &DROP_BRANCH_CODE),
            (ITEM_UNFOCUSED, &ITEM_UNFOCUSED_CODE),
            (ITEM_FOCUSED, &ITEM_FOCUSED_CODE),
            (ITEM_KEEPS_FOCUS, &ITEM_KEEPS_FOCUS_CODE),
            (FOCUS_TYPE_READ, &FOCUS_TYPE_READ_CODE),
            (SEL_TYPE_READ, &SEL_TYPE_READ_CODE),
            (TAB_TYPE_READ, &TAB_TYPE_READ_CODE),
            (ACCEPT_TYPE_READ, &ACCEPT_TYPE_READ_CODE),
            (ACTIVATE, &ACTIVATE_CODE),
            (HANDLERS[0], &HANDLER_CODES[0]),
            (HANDLERS[1], &HANDLER_CODES[1]),
            (HANDLERS[2], &HANDLER_CODES[2]),
            (NAV_STEP, &NAV_STEP_CODE),
            (NAV_STEP_BYTES_AT, &NAV_STEP_BYTES_CODE),
            (NAV_STEP_TYPE_CMP, &NAV_STEP_TYPE_CMP_CODE),
            (STEP_MESSAGE_TYPE_ID, &STEP_MESSAGE_TYPE.to_le_bytes()),
            (FOCUSED_WIDGET, &FOCUSED_WIDGET_CODE),
            (WIDGET_RECT, &WIDGET_RECT_CODE),
            (WIDGET_CHILDREN, &WIDGET_CHILDREN_CODE),
            (WIDGET_FOCUSABLE, &WIDGET_FOCUSABLE_CODE),
            (NAV_WIDGET_FOCUSABLE, &NAV_WIDGET_FOCUSABLE_CODE),
            (FUNCTOR_MANAGER, &FUNCTOR_MANAGER_CODE),
            (EMPTY_FUNCTION, &[0xc3]),
            (AS_WIDGET, &AS_WIDGET_CODE),
            (WIDGET_TYPE_READ, &WIDGET_TYPE_READ_CODE),
            (ACCEPT_TYPE_ID, &ACCEPT_TYPE_VALUE.to_le_bytes()),
            (RESET_SINGLE_TYPE_ID, &RESET_SINGLE_TYPE_VALUE.to_le_bytes()),
            (QUEUE_DRAIN, &QUEUE_DRAIN_CODE),
        ];
        let step_class = STEP_MESSAGE_SLOTS
            .iter()
            .enumerate()
            .all(|(i, &f)| bytes_match(base, STEP_MESSAGE_VTABLE + i * 8, &((base + f) as u64).to_le_bytes()));
        let sections = sections_of(base);
        let ok = code.iter().all(|&(rva, bytes)| bytes_match(base, rva, bytes))
            && step_class
            && sections.is_some_and(|s| isa_shaped(&s, (base + WIDGET_ISA) as u64))
            && vtable_matches(base, NAV_VTABLE, NAV_FIRST, &NAV_SLOTS)
            && vtable_matches(base, HOTKEY_VTABLE, HOTKEY_FIRST, &HOTKEY_SLOTS);
        let (Some(sections), true) = (sections, ok) else {
            tracing::warn!("menu pointer: not build 1.0.2.1's code: no mouse on the menus' items");
            return;
        };
        let _ = SECTIONS.set(sections);
        BASE.store(base, Ordering::Release);
        let navs = take_slots(base, NAV_VTABLE, &NAV_SLOTS, on_nav as *const () as usize);
        let hotkeys = take_slots(base, HOTKEY_VTABLE, &HOTKEY_SLOTS, on_hotkey as *const () as usize);
        let frame = ensure_frame_drain(base);
        let manager = bytes_match(base, MANAGER_UPDATE, &MANAGER_UPDATE_CODE)
            && hook_drain(base, MANAGER_DRAIN_SITE, manager_before, manager_after, &MANAGER_AFTER);
        if navs != NAV_SLOTS.len() || !(frame || manager) {
            BASE.store(0, Ordering::Release);
            tracing::warn!(navs, frame, manager, "menu pointer: hooks not all taken: off");
            return;
        }
        tracing::info!(navs, hotkeys, frame, manager, "menu pointer: on (hover focuses, click accepts, wheel steps)");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_thunk_ends_with_a_jump_to_the_original() {
        let code = thunk(7, 0x1122_3344_5566_7788, 0x0102_0304_0506_0708);
        let n = code.len();
        assert_eq!(&code[n - 14..n - 8], &[0xFF, 0x25, 0, 0, 0, 0]);
        assert_eq!(&code[n - 8..], &0x0102_0304_0506_0708u64.to_le_bytes());
        let at = code.windows(5).position(|w| w == [0xB9, 7, 0, 0, 0]).expect("mov ecx, slot");
        assert_eq!(&code[at + 5..at + 7], &[0x48, 0xB8]);
        assert_eq!(&code[at + 7..at + 15], &0x1122_3344_5566_7788u64.to_le_bytes());
    }

    #[test]
    fn the_manager_leaves_the_look_only_to_a_skeleton_update_on_its_thread_this_frame() {
        let (now, frame) = (10_000_000, 600);
        assert!(!manager_leaves_it(7, now, frame, (0, 0, 0)));
        assert!(!manager_leaves_it(7, now, frame, (9, now - 1_000, frame)));
        assert!(manager_leaves_it(7, now, frame, (7, now - 1_000, frame)));
        assert!(manager_leaves_it(7, now, frame, (7, now - 16_000, frame - 1)));
        assert!(!manager_leaves_it(7, now, frame, (7, now - 40_000, frame - 3)));
        assert!(!manager_leaves_it(7, now, frame, (7, now - 600_000, frame)));
    }

    #[test]
    fn a_new_focused_screen_takes_the_mouse_and_a_flickering_one_does_not() {
        let mut st = State { chosen: 0, usable_seen: Vec::new(), last_focus: 0, moves_seen: 0, pointer: 0, ours_us: 0, drag: None };
        assert_eq!(choose(&mut st, &[1], 1_000_000), Some(1));
        // A screen opened on top.
        assert_eq!(choose(&mut st, &[1, 2], 1_016_000), Some(2));
        // Both stay focused: the chosen one keeps it.
        assert_eq!(choose(&mut st, &[1, 2], 1_032_000), Some(2));
        // The old one drops out for a frame and comes back: not a newcomer.
        assert_eq!(choose(&mut st, &[2], 1_048_000), Some(2));
        assert_eq!(choose(&mut st, &[1, 2], 1_064_000), Some(2));
        // The chosen one closes: the other takes it.
        assert_eq!(choose(&mut st, &[1], 1_080_000), Some(1));
        assert_eq!(choose(&mut st, &[], 1_096_000), None);
    }

    #[test]
    fn a_drag_follows_the_mouse_and_ends_on_button_up_or_a_new_bar() {
        let mut d = Drag { item: 1, ranged: 2, bar: [100.0, 0.0, 200.0, 10.0], t: 0.5 };
        assert_eq!(d.next(true, true, Some(150.0)), Ok(Some(0.25)));
        assert_eq!(d.next(true, true, Some(150.0)), Ok(None), "no change, nothing set");
        assert_eq!(d.next(true, true, None), Ok(None), "the mouse off the canvas: kept");
        assert_eq!(d.next(true, true, Some(500.0)), Ok(Some(1.0)), "past the end: clamped");
        assert_eq!(d.next(false, true, Some(120.0)), Err(()), "button up (or MK_LBUTTON gone)");
        assert_eq!(d.next(true, false, Some(120.0)), Err(()), "the item gone or another bar");
    }

    #[test]
    fn positions_pack_both_ways() {
        assert_eq!(unpack(pack(0.25, 0.75)), [0.25, 0.75]);
    }
}

#[cfg(test)]
mod install_on_disk {
    /// The title from disk laid out as mapped and relocated, then `install`:
    /// does build 1.0.2.1's code pass the pointer's checks?
    /// `LARP_TEST_EXE=...game_scarlett_master.exe cargo test -p larp-hle install_on_disk -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn the_pointer_installs_on_the_title_from_disk() {
        let Some(path) = std::env::var_os("LARP_TEST_EXE") else { return };
        let file = std::fs::read(path).unwrap();
        let u32_at = |o: usize| u32::from_le_bytes(file[o..o + 4].try_into().unwrap()) as usize;
        let u16_at = |o: usize| u16::from_le_bytes(file[o..o + 2].try_into().unwrap()) as usize;
        let nt = u32_at(0x3c);
        let (nsec, opt) = (u16_at(nt + 6), u16_at(nt + 20));
        let (image_size, headers) = (u32_at(nt + 0x50), u32_at(nt + 0x54));
        let preferred = u64::from_le_bytes(file[nt + 0x30..nt + 0x38].try_into().unwrap());
        let mut image = vec![0u8; image_size + 0x10000];
        let base = (image.as_mut_ptr() as usize + 0xffff) & !0xffff;
        // SAFETY: inside the vector, aligned up within its spare 64 KiB.
        let img = unsafe { std::slice::from_raw_parts_mut(base as *mut u8, image_size) };
        img[..headers].copy_from_slice(&file[..headers]);
        for i in 0..nsec {
            let s = nt + 24 + opt + i * 40;
            let (va, raw, ptr) = (u32_at(s + 12), u32_at(s + 16), u32_at(s + 20));
            let n = raw.min(file.len() - ptr);
            img[va..va + n].copy_from_slice(&file[ptr..ptr + n]);
        }
        let (rva, size) = (u32_at(nt + 24 + 112 + 5 * 8), u32_at(nt + 24 + 112 + 5 * 8 + 4));
        let delta = (base as u64).wrapping_sub(preferred);
        let mut at = rva;
        while at < rva + size {
            let page = u32::from_le_bytes(img[at..at + 4].try_into().unwrap()) as usize;
            let block = u32::from_le_bytes(img[at + 4..at + 8].try_into().unwrap()) as usize;
            if block == 0 {
                break;
            }
            for e in (at + 8..at + block).step_by(2) {
                let v = u16::from_le_bytes(img[e..e + 2].try_into().unwrap());
                if v >> 12 == 10 {
                    let o = page + (v & 0xfff) as usize;
                    let x = u64::from_le_bytes(img[o..o + 8].try_into().unwrap()).wrapping_add(delta);
                    img[o..o + 8].copy_from_slice(&x.to_le_bytes());
                }
            }
            at += block;
        }
        // Settings alone should get a tick on a stationary menu, without
        // enabling hover or consuming this call site a second time later.
        use std::sync::atomic::{AtomicUsize, Ordering};
        static TICKS: AtomicUsize = AtomicUsize::new(0);
        // SAFETY: a relocated copy of the image; no title thread exists.
        assert!(unsafe { super::install_settings_refresh(base, || {
            TICKS.fetch_add(1, Ordering::Relaxed);
        }) });
        assert_eq!(super::BASE.load(Ordering::Acquire), 0);
        let frame = super::FRAME_AFTER.load(Ordering::Acquire);
        assert_ne!(frame, 0);
        let mut slot = 0u64;
        super::DRAIN_CALLS.with(|stack| stack.borrow_mut().push(1234));
        // SAFETY: a mock return slot and matching saved return, pointer off.
        unsafe { super::frame_after(0, &mut slot) };
        assert_eq!(slot, 1234);
        assert_eq!(TICKS.load(Ordering::Relaxed), 1);
        // SAFETY: the same private image, still single threaded.
        unsafe { super::install(base) };
        assert_eq!(super::FRAME_AFTER.load(Ordering::Acquire), frame);
        let ok = super::BASE.load(std::sync::atomic::Ordering::Relaxed) != 0;
        println!("installed: {ok}");
        std::mem::forget(image);
        assert!(ok);
    }
}
