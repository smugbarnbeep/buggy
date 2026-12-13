//! What the pointer does with the title's own functions: put the focus on an
//! item, keep one focus visual, accept an item, step the focused list.

use std::sync::LazyLock;

use super::ui::*;

/// `0x232ed00(nav, &point)`: focus the item nearest the point (recursing into
/// child navs), tell the parents.
pub const FOCUS_NEAREST: usize = 0x0232_ed00;
pub const FOCUS_NEAREST_CODE: [u8; 19] =
    [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xec, 0xe8, 0x00, 0x00, 0x00];
/// `0x57ceda0(nav)`: the nav's focus state from the focused item
/// (`FocusLinearIndex` and its bindings), what the D-pad's step does after a move.
pub const FOCUS_SYNC: usize = 0x057c_eda0;
pub const FOCUS_SYNC_CODE: [u8; 16] = [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x38, 0x66, 0x83, 0x79, 0x68];
/// `0x232e8a0(nav)`: this branch loses the focus (the D-pad's move between panels).
pub const DROP_BRANCH: usize = 0x0232_e8a0;
pub const DROP_BRANCH_CODE: [u8; 13] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xc8, 0x66, 0x83, 0x78, 0x68, 0x00];
/// The item's "lost / got the focus" messages (light or dim it; the nav's index stays).
pub const ITEM_UNFOCUSED: usize = 0x0230_b540;
pub const ITEM_UNFOCUSED_CODE: [u8; 12] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40, 0x48, 0x8d, 0x7c, 0x24, 0x28];
pub const ITEM_FOCUSED: usize = 0x0230_b790;
pub const ITEM_FOCUSED_CODE: [u8; 11] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x38, 0x48, 0x8d, 0x7c, 0x24, 0x28];
/// "The widget keeps the focus byte itself" (`+0x1c1`): the title's own class test.
pub const ITEM_KEEPS_FOCUS: usize = 0x0230_b170;
pub const ITEM_KEEPS_FOCUS_CODE: [u8; 11] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d, 0x7c, 0x24, 0x24];
/// Type ids (`.data`) and their getters: focusable, selectable, tab selectable, Accept.
pub const FOCUS_TYPE_ID: usize = 0x0685_aaa0;
pub const FOCUS_TYPE_READ: usize = 0x00c8_0c20;
pub const FOCUS_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x7a, 0x9e, 0xbd, 0x05, 0x89, 0x01, 0xc3];
pub const SEL_TYPE_ID: usize = 0x0686_8c70;
pub const SEL_TYPE_READ: usize = 0x0232_ccd0;
pub const SEL_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x9a, 0xbf, 0x53, 0x04, 0x89, 0x01, 0xc3];
pub const TAB_TYPE_ID: usize = 0x0686_9000;
pub const TAB_TYPE_READ: usize = 0x0232_a000;
pub const TAB_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0xfa, 0xef, 0x53, 0x04, 0x89, 0x01, 0xc3];
pub const ACCEPT_TYPE_ID: usize = 0x0696_97a0;
pub const ACCEPT_TYPE_VALUE: u32 = 0x4557_a5df;
pub const ACCEPT_TYPE_READ: usize = 0x02a5_06f0;
pub const ACCEPT_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0xaa, 0x90, 0xf1, 0x03, 0x89, 0x01, 0xc3];
pub const RESET_SINGLE_TYPE_ID: usize = 0x0696_9860;
pub const RESET_SINGLE_TYPE_VALUE: u32 = 0x8e7c_f5a6;
/// The selectable's activation `0x232cc00(this, flags)` (8 = the pad's accept).
pub const ACTIVATE: usize = 0x0232_cc00;
pub const ACTIVATE_CODE: [u8; 12] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xcf, 0x48, 0x8b];
/// The message handlers (slot 21) a message is handed to: selectable, hotkey,
/// tab selectable, adjustable. A behaviour whose slot 21 is another function gets nothing.
pub const HANDLERS: [usize; 4] = [0x0232_c680, 0x0233_1730, 0x0232_9b40, 0x0233_2a60];
pub const HANDLER_CODES: [[u8; 8]; 4] = [
    [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53],
    [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57],
    [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57],
    [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x48],
];
/// The adjustable behaviour base (`uiScreenAdjustableBehaviorBase`, 0xa0
/// bytes): its handler (slot 21, `0x2332a60`) takes the left/right message
/// whose type `0x2333060(+0x90, +0x94, &type)` gives, the direction the
/// signed byte at `msg + 8`.
pub const ADJ_TYPE_ID: usize = 0x0686_7ff0;
pub const ADJ_TYPE_READ: usize = 0x0233_30c0;
pub const ADJ_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x2a, 0x4f, 0x53, 0x04, 0x89, 0x01, 0xc3];
pub const ADJ_MESSAGE_TYPE: usize = 0x0233_3060;
pub const ADJ_MESSAGE_TYPE_CODE: [u8; 10] = [0x89, 0xc8, 0x4c, 0x89, 0xc1, 0xf6, 0xc2, 0x01, 0x74, 0x07];
const ADJ_BYTES: u64 = 0xa0;
/// The ranged value behaviour (a bar): `0x2336600(this, t: f32)` sets its
/// normalized position (reads up to `+0xc8`).
pub const RANGED_TYPE_ID: usize = 0x0686_7658;
pub const RANGED_TYPE_READ: usize = 0x0233_67c0;
pub const RANGED_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x92, 0x0e, 0x53, 0x04, 0x89, 0x01, 0xc3];
pub const RANGED_SET: usize = 0x0233_6600;
pub const RANGED_SET_CODE: [u8; 12] = [0x56, 0x48, 0x83, 0xec, 0x20, 0xc5, 0xfb, 0x10, 0x81, 0xc0, 0x00, 0x00];
const RANGED_BYTES: u64 = 0xd0;
/// `uiScreenHotkeyBehavior` (0xa8 bytes): on byte, the message it waits for.
pub const HOTKEY_VTABLE: usize = 0x061b_ea00;
pub const HOTKEY_BYTES: u64 = 0xa8;
const HOTKEY_ON: u64 = 0x3c;
const HOTKEY_WANTS: u64 = 0x98;
/// The nav's step by a direction (`0x232fe90(nav, &message)`, the D-pad's):
/// 2 = moved (the list scrolls with the focus), 0/1 = not.
pub const NAV_STEP: usize = 0x0232_fe90;
pub const NAV_STEP_CODE: [u8; 24] = [
    0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x38, 0x48, 0x8b, 0x02, 0x48, 0x8d, 0x5c, 0x24, 0x34, 0x48, 0x89, 0xcf, 0x48, 0x89,
    0xd6, 0x48,
];
/// `movsx ebx, byte [rsi+0x10]; movsx r8d, byte [rsi+0x11]`: where the step reads dx/dy.
pub const NAV_STEP_BYTES_AT: usize = 0x0232_ff3e;
pub const NAV_STEP_BYTES_CODE: [u8; 9] = [0x0f, 0xbe, 0x5e, 0x10, 0x44, 0x0f, 0xbe, 0x46, 0x11];
/// `cmp eax, 0xc80b7bdc` in the step: the message type it reads as bytes.
pub const NAV_STEP_TYPE_CMP: usize = 0x0232_feef;
pub const NAV_STEP_TYPE_CMP_CODE: [u8; 5] = [0x3d, 0xdc, 0x7b, 0x0b, 0xc8];
pub const STEP_MESSAGE_TYPE_ID: usize = 0x0696_9c18;
pub const STEP_MESSAGE_TYPE: u32 = 0xc80b_7bdc;
/// The step message's class (`.rdata`): slot 0 IsA, slot 1 its type.
pub const STEP_MESSAGE_VTABLE: usize = 0x0631_79f0;
pub const STEP_MESSAGE_SLOTS: [usize; 2] = [0x02a5_43b0, 0x02a5_43f0];

/// Puts the title's focus on `target`: when it is in another nav than the
/// focused item, the branch holding the focus under their common parent
/// loses it first (`0x232e8a0`, as the D-pad between panels), then the
/// target's nav focuses it (`0x232ed00`) and syncs its state (`0x57ceda0`).
/// (`0x232ed00` alone between panels left two or three items lit.)
///
/// # Safety
/// The UI's owner thread; `r`'s objects from this look; bytes matched at install.
pub unsafe fn focus(base: usize, r: &Root, target: &Item) -> bool {
    // SAFETY: the caller's promise; every nav validated before use.
    unsafe {
        if let Some(from) = r.items.iter().find(|i| i.widget == r.focused)
            && from.leaf != target.leaf
        {
            let mut ancestors = Vec::new();
            let mut at = target.leaf;
            while ancestors.len() < 16 && is_nav(base, at) {
                ancestors.push(at);
                at = rd::<u64>(at + NAV_PARENT);
            }
            let mut child = from.leaf;
            for _ in 0..16 {
                let parent = if is_nav(base, child) { rd::<u64>(child + NAV_PARENT) } else { 0 };
                if parent == 0 || ancestors.contains(&parent) {
                    break;
                }
                child = parent;
            }
            if is_nav(base, child) && !ancestors.contains(&child) {
                type DropFn = unsafe extern "C" fn(u64);
                std::mem::transmute::<usize, DropFn>(base + DROP_BRANCH)(child);
            }
        }
        if !is_nav(base, target.leaf) {
            return false;
        }
        let p = Rect16([centre(&target.rect)[0], centre(&target.rect)[1], 0.0, 0.0]);
        type NearestFn = unsafe extern "C" fn(u64, *const [f32; 4]) -> u8;
        if std::mem::transmute::<usize, NearestFn>(base + FOCUS_NEAREST)(target.leaf, &p.0) & 1 == 1 {
            type SyncFn = unsafe extern "C" fn(u64);
            std::mem::transmute::<usize, SyncFn>(base + FOCUS_SYNC)(target.leaf);
        }
        focused_widget(base, r.nav) == target.widget
    }
}

/// The item's focus visual: `Some(lit)`, `None` when it has none we may
/// touch (neither the widget class with the focus byte nor a focus behaviour).
///
/// # Safety
/// The UI's owner thread, a live item, bytes matched at install.
unsafe fn focus_lit(base: usize, item: u64) -> Option<bool> {
    // SAFETY: the caller's promise; the title's class test before `+0x1c1` is read.
    unsafe {
        if !widget_ok(item) {
            return None;
        }
        type KeepsFn = unsafe extern "C" fn(u64) -> u8;
        if std::mem::transmute::<usize, KeepsFn>(base + ITEM_KEEPS_FOCUS)(item) & 1 != 0 {
            return Some(rd::<u8>(item + 0x1c1) == 1);
        }
        let b = behaviour_of(item, FOCUS_TYPE_ID);
        ptr_ok(b).then(|| rd::<u8>(b + 0x40) == 1)
    }
}

/// One focus visual: the focused row lit, every other row of the screen's
/// lists (built ones scrolled out or recycled too) dim. In a scrolled list
/// the title's own moves and `0x232ed00` leave the old row lit.
///
/// # Safety
/// The UI's owner thread; `r`'s objects from this look; bytes matched at install.
pub unsafe fn one_focus_visual(base: usize, r: &Root, focus: u64) {
    // SAFETY: the caller's promise; every row validated in `focus_lit`.
    unsafe {
        let mut rows: Vec<u64> = r.items.iter().map(|i| i.widget).collect();
        let mut leaves: Vec<u64> = r.items.iter().map(|i| i.leaf).collect();
        leaves.sort_unstable();
        leaves.dedup();
        for w in leaves.into_iter().filter_map(|l| nav_widget(l)) {
            for c in widget_children(base, w) {
                if !rows.contains(&c) {
                    rows.push(c);
                }
            }
        }
        type OffFn = unsafe extern "C" fn(u64, u32);
        type OnFn = unsafe extern "C" fn(u64);
        for row in rows {
            match (focus_lit(base, row), row == focus) {
                (Some(false), true) => std::mem::transmute::<usize, OnFn>(base + ITEM_FOCUSED)(row),
                (Some(true), false) => std::mem::transmute::<usize, OffFn>(base + ITEM_UNFOCUSED)(row, 0),
                _ => {}
            }
        }
    }
}

/// The message handed to a behaviour's own handler (slot 21): its
/// `vt[0](msg, &type)` says yes only for `wanted`, as the pad's message would.
#[repr(C)]
struct UiMessage {
    vtable: *const usize,
    direction: i8,
    _pad: [u8; 3],
    wanted: u32,
    _tail: [u8; 0x30],
}

const _: () = assert!(std::mem::offset_of!(UiMessage, direction) == 8);
const _: () = assert!(std::mem::offset_of!(UiMessage, wanted) == 0xc);

unsafe extern "C" fn message_is(this: *const UiMessage, type_id: *const u32) -> u8 {
    // SAFETY: called by the title's handler with our message and a type id.
    unsafe { u8::from(!type_id.is_null() && *type_id == (*this).wanted) }
}

unsafe extern "C" fn message_id(_this: *const UiMessage, out: *mut i32) {
    if !out.is_null() {
        // SAFETY: the handler's out parameter (an int it logs).
        unsafe { *out = 0 };
    }
}

unsafe extern "C" fn message_none() -> u64 {
    0
}

static MESSAGE_VTABLE: LazyLock<[usize; 8]> = LazyLock::new(|| {
    let none = message_none as *const () as usize;
    [message_is as *const () as usize, message_id as *const () as usize, none, none, none, none, none, none]
});

/// Hands a message of type `wanted` to `behaviour`'s handler, if it is one
/// we know. `None`: not handed.
///
/// # Safety
/// The UI's owner thread, a live behaviour, the handlers' bytes matched at install.
unsafe fn hand_message(base: usize, behaviour: u64, wanted: u32, direction: i8) -> Option<u32> {
    // SAFETY: the caller's promise; checked reads; only a handler whose bytes matched is called.
    unsafe {
        let s = SECTIONS.get()?;
        if !heap_object(s, behaviour, BEHAVIOUR_BYTES) {
            return None;
        }
        let vtable = rd::<u64>(behaviour);
        let handler = if ptr_ok(vtable) { rd::<u64>(vtable + 21 * 8) as usize } else { 0 };
        if !HANDLERS.iter().any(|&h| base + h == handler) {
            return None;
        }
        let msg = UiMessage { vtable: MESSAGE_VTABLE.as_ptr(), direction, _pad: [0; 3], wanted, _tail: [0; 0x30] };
        type HandleFn = unsafe extern "C" fn(u64, *const UiMessage) -> u32;
        Some(std::mem::transmute::<usize, HandleFn>(handler)(behaviour, &msg))
    }
}

/// The item's selectable for a click: its tab selectable, else the
/// selectable waiting for Accept, else the first not waiting for "reset this
/// option" (a Settings row can carry `restoreDefaultsSingleHotkey` too).
///
/// # Safety
/// The UI's owner thread; checked reads.
unsafe fn selectable_of(item: u64) -> u64 {
    // SAFETY: the caller's promise.
    unsafe {
        let tab = behaviour_of(item, TAB_TYPE_ID);
        if tab != 0 {
            return tab;
        }
        let all = behaviours_of(item, SEL_TYPE_ID);
        let (accept, reset) = (type_id_at(ACCEPT_TYPE_ID), type_id_at(RESET_SINGLE_TYPE_ID));
        all.iter()
            .find(|&&b| rd::<u32>(b + 0x98) == accept)
            .or_else(|| all.iter().find(|&&b| rd::<u32>(b + 0x98) != reset))
            .copied()
            .unwrap_or(0)
    }
}

/// The live hotkey, on and waiting for Accept, on the nearest ancestor of
/// `item`: where the pad's A goes when the item has no selectable (the
/// Progress grid's categories).
///
/// # Safety
/// The UI's owner thread; checked reads.
unsafe fn screen_accept_hotkey(base: usize, item: u64, hotkeys: &[u64]) -> Option<u64> {
    // SAFETY: the caller's promise; each hotkey validated by its vtable and size.
    unsafe {
        let accept = type_id_at(ACCEPT_TYPE_ID);
        let mut ancestors = Vec::new();
        let mut at = item;
        while ancestors.len() < 48 && is_widget(at) {
            ancestors.push(at);
            at = rd::<u64>(at + WIDGET_PARENT);
        }
        hotkeys
            .iter()
            .copied()
            .filter(|&h| is_object_of(base, h, HOTKEY_VTABLE, HOTKEY_BYTES))
            .filter(|&h| rd::<u8>(h + HOTKEY_ON) == 1 && rd::<u32>(h + HOTKEY_WANTS) == accept)
            .filter_map(|h| nav_widget(h).and_then(|w| ancestors.iter().position(|&a| a == w)).map(|d| (d, h)))
            .min_by_key(|&(d, _)| d)
            .map(|(_, h)| h)
    }
}

/// Accepts `item` as the pad's A would: its selectable's own handler gets the
/// message it waits for; without a selectable, the screen's Accept hotkey;
/// if neither took it, the selectable's activation (flags 8).
///
/// # Safety
/// The UI's owner thread; `item` from this look; bytes matched at install.
pub unsafe fn accept(base: usize, item: u64, hotkeys: &[u64]) {
    // SAFETY: the caller's promise.
    unsafe {
        let sel = selectable_of(item);
        let handled = if sel != 0 {
            hand_message(base, sel, rd::<u32>(sel + 0x98), 0)
        } else {
            screen_accept_hotkey(base, item, hotkeys).and_then(|h| hand_message(base, h, type_id_at(ACCEPT_TYPE_ID), 0))
        };
        if sel != 0 && handled.unwrap_or(0) == 0 {
            type ActivateFn = unsafe extern "C" fn(u64, u32) -> u32;
            std::mem::transmute::<usize, ActivateFn>(base + ACTIVATE)(sel, 8);
        }
    }
}

/// One step left (-1) or right (+1) on an item's value, through its
/// adjustable behaviour's own handler. False: the item has none we can drive.
///
/// # Safety
/// The UI's owner thread, a live item, the calls' bytes matched at install.
pub unsafe fn adjust(base: usize, item: u64, dir: i8) -> bool {
    // SAFETY: the caller's promise; the behaviour by its class and size first.
    unsafe {
        let adj = behaviour_of(item, ADJ_TYPE_ID);
        if adj == 0 || !SECTIONS.get().is_some_and(|s| heap_object(s, adj, ADJ_BYTES)) {
            return false;
        }
        type TypeFn = unsafe extern "C" fn(u32, u8, *mut u32);
        let mut wanted = 0u32;
        std::mem::transmute::<usize, TypeFn>(base + ADJ_MESSAGE_TYPE)(rd::<u32>(adj + 0x90), rd::<u8>(adj + 0x94), &mut wanted);
        wanted != 0 && hand_message(base, adj, wanted, dir).is_some()
    }
}

/// The item's ranged (bar) behaviour, or 0: by its class and size.
///
/// # Safety
/// The UI's owner thread; checked reads.
pub unsafe fn ranged_of(item: u64) -> u64 {
    // SAFETY: the caller's promise.
    unsafe {
        let b = behaviour_of(item, RANGED_TYPE_ID);
        if b != 0 && SECTIONS.get().is_some_and(|s| heap_object(s, b, RANGED_BYTES)) { b } else { 0 }
    }
}

/// Sets a bar to the normalized position `t` (0..1).
///
/// # Safety
/// The UI's owner thread; `ranged` from [`ranged_of`] this look; bytes matched at install.
pub unsafe fn set_ranged(base: usize, ranged: u64, t: f32) {
    type SetFn = unsafe extern "C" fn(u64, f32);
    // SAFETY: the caller's promise.
    unsafe { std::mem::transmute::<usize, SetFn>(base + RANGED_SET)(ranged, t.clamp(0.0, 1.0)) }
}

/// The visible rects inside an item's row (its descendants, 4 levels).
///
/// # Safety
/// The UI's owner thread, a live item, the calls' bytes matched at install.
pub unsafe fn row_rects(base: usize, item: &Item) -> Vec<[f32; 4]> {
    // SAFETY: the caller's promise; every child a widget by the class test.
    unsafe {
        let row = item.rect;
        let mut rects = Vec::new();
        let mut level = vec![item.widget];
        for _ in 0..4 {
            let mut next = Vec::new();
            for &w in &level {
                for c in widget_children(base, w).into_iter().take(64) {
                    if widget_visible(c) {
                        let r = widget_rect(base, c);
                        if rect_ok(&r) && r[0] >= row[0] - 1.0 && r[0] + r[2] <= row[0] + row[2] + 1.0 {
                            rects.push(r);
                        }
                    }
                    next.push(c);
                }
            }
            level = next;
        }
        rects
    }
}

/// A slider row's controls from its rects: the arrows = the two rightmost
/// small ones in the row's right third; the bar = the widest flat one
/// between the middle and the arrows.
pub fn slider_controls(row: [f32; 4], rects: &[[f32; 4]]) -> SliderControls {
    let right_third = row[0] + row[2] * (2.0 / 3.0);
    let mut small: Vec<[f32; 4]> =
        rects.iter().copied().filter(|r| r[0] >= right_third && r[2] <= 0.1 * row[2] && r[3] <= row[3]).collect();
    small.sort_by(|a, b| a[0].total_cmp(&b[0]));
    small.dedup_by(|a, b| (a[0] - b[0]).abs() < 1.0);
    let (left, right) = match small.len() {
        n if n >= 2 => (Some(small[n - 2]), Some(small[n - 1])),
        _ => (None, None),
    };
    let arrows_x = left.map_or(row[0] + row[2], |l| l[0]);
    let bar = rects
        .iter()
        .copied()
        .filter(|r| r[0] >= row[0] + 0.4 * row[2] && r[0] + r[2] <= arrows_x + 1.0 && r[3] < 0.5 * row[3] && r[2] > 0.1 * row[2])
        .max_by(|a, b| a[2].total_cmp(&b[2]));
    SliderControls { left, right, bar }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SliderControls {
    pub left: Option<[f32; 4]>,
    pub right: Option<[f32; 4]>,
    pub bar: Option<[f32; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SliderHit {
    Arrow(i8),
    /// The bar, at this normalized position.
    Bar(f32),
}

/// Where a click at `p` lands on a slider's controls. A control counts by
/// its column (a click a little above or below an arrow or the bar is on it).
pub fn slider_hit(c: &SliderControls, has_bar: bool, p: [f32; 2]) -> Option<SliderHit> {
    let on = |r: Option<[f32; 4]>| r.is_some_and(|r| contains(&r, p) || (rect_ok(&r) && p[0] >= r[0] && p[0] < r[0] + r[2]));
    if on(c.left) {
        Some(SliderHit::Arrow(-1))
    } else if on(c.right) {
        Some(SliderHit::Arrow(1))
    } else if has_bar && on(c.bar) {
        c.bar.map(|b| SliderHit::Bar(bar_position(&b, p[0])))
    } else {
        None
    }
}

/// The bar's normalized position under `x`.
pub fn bar_position(bar: &[f32; 4], x: f32) -> f32 {
    ((x - bar[0]) / bar[2]).clamp(0.0, 1.0)
}

/// The title's step message, laid out as the nav's handler builds it.
#[repr(C, align(16))]
#[allow(dead_code)] // read by the title's code
pub struct StepMessage {
    vtable: u64,
    zero: u32,
    flag: u8,
    pad: [u8; 3],
    dx: i8,
    dy: i8,
    tail: [u8; 0x2e],
}

/// The title's D-pad step in `nav`: 2 when the focus moved.
///
/// # Safety
/// The UI's owner thread, a live nav, the step's bytes and message class matched at install.
pub unsafe fn nav_step(base: usize, nav: u64, dx: i8, dy: i8) -> u32 {
    // SAFETY: the caller's promise; the message lives across the call.
    unsafe {
        if !is_nav(base, nav) {
            return 0;
        }
        let message =
            StepMessage { vtable: (base + STEP_MESSAGE_VTABLE) as u64, zero: 0, flag: 0, pad: [0; 3], dx, dy, tail: [0; 0x2e] };
        type StepFn = unsafe extern "C" fn(u64, *const StepMessage) -> u32;
        std::mem::transmute::<usize, StepFn>(base + NAV_STEP)(nav, &message)
    }
}

/// The step a notch takes in a leaf nav: rows by `dy`; a list with only a
/// column index (`+0x19c` set, `+0x1a0` = -1) is horizontal and steps by `dx`.
pub fn wheel_direction(column: i32, row: i32, notch_up: bool) -> (i8, i8) {
    let step = if notch_up { -1 } else { 1 };
    if row == -1 && column != -1 { (step, 0) } else { (0, step) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Settings slider row: label on the left, bar in the middle, arrows on the right.
    fn slider_row() -> ([f32; 4], Vec<[f32; 4]>) {
        let row = [100.0, 300.0, 1200.0, 60.0];
        let rects = vec![
            [110.0, 310.0, 400.0, 40.0],  // label
            [700.0, 325.0, 400.0, 10.0],  // bar
            [1120.0, 315.0, 30.0, 30.0],  // left arrow
            [1260.0, 315.0, 30.0, 30.0],  // right arrow
            [1150.0, 315.0, 130.0, 30.0], // value text between the arrows (too wide for an arrow)
        ];
        (row, rects)
    }

    #[test]
    fn a_slider_rows_arrows_and_bar_are_found() {
        let (row, rects) = slider_row();
        let c = slider_controls(row, &rects);
        assert_eq!(c.left, Some([1120.0, 315.0, 30.0, 30.0]));
        assert_eq!(c.right, Some([1260.0, 315.0, 30.0, 30.0]));
        assert_eq!(c.bar, Some([700.0, 325.0, 400.0, 10.0]));
        // A row of a list (only a label): nothing.
        assert_eq!(slider_controls(row, &rects[..1]), SliderControls::default());
    }

    #[test]
    fn a_click_hits_an_arrow_the_bar_or_nothing() {
        let (row, rects) = slider_row();
        let c = slider_controls(row, &rects);
        assert_eq!(slider_hit(&c, true, [1130.0, 330.0]), Some(SliderHit::Arrow(-1)));
        assert_eq!(slider_hit(&c, true, [1270.0, 305.0]), Some(SliderHit::Arrow(1)), "above the arrow, same column");
        assert_eq!(slider_hit(&c, true, [800.0, 340.0]), Some(SliderHit::Bar(0.25)), "below the thin bar, same column");
        assert_eq!(slider_hit(&c, false, [800.0, 330.0]), None, "a bar without a ranged behaviour");
        assert_eq!(slider_hit(&c, true, [200.0, 330.0]), None, "the label: an accept");
        assert_eq!(bar_position(&[700.0, 0.0, 400.0, 10.0], 650.0), 0.0);
        assert_eq!(bar_position(&[700.0, 0.0, 400.0, 10.0], 1200.0), 1.0);
    }

    #[test]
    fn wheel_direction_follows_the_lists_axis() {
        assert_eq!(wheel_direction(-1, 2, true), (0, -1));
        assert_eq!(wheel_direction(-1, 2, false), (0, 1));
        assert_eq!(wheel_direction(3, -1, true), (-1, 0));
        assert_eq!(wheel_direction(3, -1, false), (1, 0));
        assert_eq!(wheel_direction(1, 1, false), (0, 1));
        assert_eq!(wheel_direction(-1, -1, true), (0, -1));
    }

    #[test]
    fn step_message_has_the_handlers_layout() {
        assert_eq!(std::mem::offset_of!(StepMessage, zero), 8);
        assert_eq!(std::mem::offset_of!(StepMessage, flag), 0xc);
        assert_eq!(std::mem::offset_of!(StepMessage, dx), 0x10);
        assert_eq!(std::mem::offset_of!(StepMessage, dy), 0x11);
        assert_eq!(std::mem::size_of::<StepMessage>(), 0x40);
    }
}
