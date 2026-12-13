//! The title's UI tree: widgets, navigations, behaviours and rects. Every read
//! of title memory goes through [`rd`] (`crate::memcheck`), and nothing of the
//! title is called on an object before its class is known.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

/// `uiScreenNavigationBehavior`'s vtable (0x1b8 bytes).
pub const NAV_VTABLE: usize = 0x061b_9f10;
/// The focused leaf widget under a nav.
pub const FOCUSED_WIDGET: usize = 0x0232_f110;
pub const FOCUSED_WIDGET_CODE: [u8; 13] = [0x56, 0x48, 0x83, 0xec, 0x20, 0x48, 0x89, 0xc8, 0x66, 0x83, 0x78, 0x68, 0x00];
/// The widget's rect `{x, y, w, h}` with its parents' offsets.
pub const WIDGET_RECT: usize = 0x0108_abf0;
pub const WIDGET_RECT_CODE: [u8; 14] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x40, 0x48, 0x89, 0xcf, 0x48, 0x8b, 0x49, 0x70];
/// Widget `vt+0x330`: walks the children with a functor.
pub const WIDGET_CHILDREN: usize = 0x02a2_95e0;
pub const WIDGET_CHILDREN_CODE: [u8; 13] = [0x48, 0x8b, 0x01, 0x48, 0x8b, 0x80, 0x30, 0x03, 0x00, 0x00, 0x48, 0xff, 0xe0];
/// Focusable tests: a leaf's item, a child nav's widget.
pub const WIDGET_FOCUSABLE: usize = 0x00c8_0b90;
pub const WIDGET_FOCUSABLE_CODE: [u8; 15] = [0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x48, 0x89, 0xce, 0xe8, 0x41, 0x00, 0x00, 0x00];
pub const NAV_WIDGET_FOCUSABLE: usize = 0x0232_f250;
pub const NAV_WIDGET_FOCUSABLE_CODE: [u8; 14] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d, 0x7c, 0x24, 0x24, 0x48, 0x89, 0xce];
/// The functor's copy function and empty function, as `0x232ed00` passes them.
pub const FUNCTOR_MANAGER: usize = 0x022e_66b0;
pub const FUNCTOR_MANAGER_CODE: [u8; 9] = [0x48, 0x85, 0xc9, 0x74, 0x10, 0x48, 0x8b, 0x42, 0x20];
pub const EMPTY_FUNCTION: usize = 0x0000_4380;
/// The title's "as widget" (`vt[3](obj, &widget type)`; the object or 0).
pub const AS_WIDGET: usize = 0x0535_9d40;
pub const AS_WIDGET_CODE: [u8; 25] = [
    0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d, 0x7c, 0x24, 0x24, 0x48, 0x89, 0xce, 0x48, 0x89, 0xf9, 0xe8, 0x7a, 0x06,
    0x31, 0xfb, 0x48, 0x8b, 0x06,
];
pub const WIDGET_TYPE_READ: usize = 0x0066_a3d0;
pub const WIDGET_TYPE_READ_CODE: [u8; 9] = [0x8b, 0x05, 0x12, 0xa7, 0x30, 0x06, 0x89, 0x01, 0xc3];
/// The widget base class's IsA (slot 3 of its vtable).
pub const WIDGET_ISA: usize = 0x02a2_c600;

/// Sizes checked readable before an object is handed to the title.
pub const WIDGET_BYTES: u64 = 0x1c0;
pub const NAV_BYTES: u64 = 0x1b8;
pub const BEHAVIOUR_BYTES: u64 = 0x48;
pub const MAX_BEHAVIOURS: u64 = 64;
/// Nav fields: widget holder (widget = `[holder + 0x10]`), active byte, child
/// navs, parent nav, "items are the widget's children" flag, "has the focus".
pub const NAV_HOLDER: u64 = 0x30;
pub const NAV_ACTIVE: u64 = 0x3c;
pub const NAV_CHILDREN: u64 = 0x60;
pub const NAV_CHILD_COUNT: u64 = 0x68;
pub const NAV_PARENT: u64 = 0x70;
pub const NAV_FLAGS: u64 = 0x159;
pub const NAV_GRID: u64 = 0x19c;
pub const NAV_HAS_FOCUS: u64 = 0x1b1;
pub const WIDGET_PARENT: u64 = 0x70;
const MAX_DEPTH: usize = 8;
const MAX_ITEMS: usize = 256;

pub static BASE: AtomicUsize = AtomicUsize::new(0);

pub fn ptr_ok(at: u64) -> bool {
    at >= 0x1_0000 && (at >> 47) == 0 && (at & 3) == 0
}

/// # Safety
/// `base` is a mapped PE image (its headers are read).
pub unsafe fn image_size(base: usize) -> usize {
    // SAFETY: a mapped image keeps its headers (the caller's promise).
    unsafe {
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        ((nt + 0x50) as *const u32).read_unaligned() as usize
    }
}

/// # Safety
/// `base` is a mapped PE image (its headers and `rva`'s bytes are read).
pub unsafe fn bytes_match(base: usize, rva: usize, expected: &[u8]) -> bool {
    // SAFETY: the image at `base`; the range is checked inside its size first.
    unsafe {
        rva.saturating_add(expected.len()) <= image_size(base)
            && std::slice::from_raw_parts((base + rva) as *const u8, expected.len()) == expected
    }
}

/// A checked read of title memory; an unreadable address reads as zero
/// (callers take 0 as "no").
///
/// # Safety
/// As `crate::memcheck::read`: title memory that no Rust value owns or borrows.
pub unsafe fn rd<T: crate::memcheck::Plain>(at: u64) -> T {
    // SAFETY: the caller's promise, forwarded; plain integer / float types are valid as zero.
    unsafe { crate::memcheck::read::<T>(at as usize).unwrap_or_else(|| std::mem::zeroed()) }
}

/// `[at, at + len)` readable now, by two one-byte checked reads (first and
/// last byte; the region cache makes this cheap). Advisory.
///
/// # Safety
/// `at` is title memory no Rust value owns or borrows.
pub unsafe fn readable(at: u64, len: usize) -> bool {
    let Some(last) = (at as usize).checked_add(len.max(1) - 1) else {
        return false;
    };
    // SAFETY: the caller's promise.
    unsafe { crate::memcheck::read::<u8>(at as usize).is_some() && crate::memcheck::read::<u8>(last).is_some() }
}

/// The title image's ranges (absolute): the whole image, `.text`, `.rdata`.
#[derive(Clone, Copy, Debug)]
pub struct Sections {
    pub image: (u64, u64),
    pub text: (u64, u64),
    pub rdata: (u64, u64),
}

pub static SECTIONS: OnceLock<Sections> = OnceLock::new();

/// # Safety
/// `base` is a mapped PE image (its section table is read).
pub unsafe fn sections_of(base: usize) -> Option<Sections> {
    // SAFETY: the headers and section table of the image, bounds-checked against its size.
    unsafe {
        let size = image_size(base);
        let nt = base + ((base + 0x3c) as *const u32).read_unaligned() as usize;
        let count = ((nt + 6) as *const u16).read_unaligned() as usize;
        let first = nt + 0x18 + ((nt + 0x14) as *const u16).read_unaligned() as usize;
        let (mut text, mut rdata) = (None, None);
        for i in 0..count.min(96) {
            let s = first + i * 40;
            if s + 40 > base + size {
                break;
            }
            let name = std::slice::from_raw_parts(s as *const u8, 8);
            let vsize = ((s + 8) as *const u32).read_unaligned() as u64;
            let va = ((s + 12) as *const u32).read_unaligned() as u64;
            if va + vsize > size as u64 {
                continue;
            }
            let range = (base as u64 + va, base as u64 + va + vsize);
            if name == b".text\0\0\0" && text.is_none() {
                text = Some(range);
            } else if name == b".rdata\0\0" && rdata.is_none() {
                rdata = Some(range);
            }
        }
        Some(Sections { image: (base as u64, (base + size) as u64), text: text?, rdata: rdata? })
    }
}

pub fn inside(range: (u64, u64), at: u64, len: u64) -> bool {
    at >= range.0 && at.checked_add(len).is_some_and(|end| end <= range.1)
}

/// A heap object of the title: 8-aligned, outside the image, readable. (A
/// `.rdata` vtable once taken for a widget crashed the title at
/// `larp-image+0x230a693`.)
///
/// # Safety
/// Advisory; a caller that reads the object goes through [`rd`].
pub unsafe fn heap_object(s: &Sections, p: u64, len: u64) -> bool {
    // SAFETY: the advisory checked probe of `p`.
    ptr_ok(p) && p & 7 == 0 && !inside(s.image, p, 1) && unsafe { readable(p, len as usize) }
}

/// The `IsA(this, &type_id)` shapes of the title (vtable slot 3): read the
/// class's type id with a getter, compare, else ask the parent (tail call).
pub const ISA_SHAPE_A: [u8; 18] = [0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0x48, 0x8d, 0x7c, 0x24, 0x24, 0x48, 0x89, 0xd6, 0x48, 0x89, 0xf9, 0xe8];
pub const ISA_SHAPE_B: [u8; 22] = [
    0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30, 0x48, 0x8d, 0x5c, 0x24, 0x2c, 0x48, 0x89, 0xce, 0x48, 0x89, 0xd7, 0x48, 0x89, 0xd9, 0xe8,
];

/// # Safety
/// `at` is checked to lie in `.text` before it is read.
unsafe fn code_is(s: &Sections, at: u64, expected: &[u8]) -> bool {
    let mut got = vec![0u8; expected.len()];
    // SAFETY: inside `.text` (checked first).
    inside(s.text, at, expected.len() as u64) && unsafe { crate::memcheck::read_bytes(at as usize, &mut got) } && got == expected
}

/// `f` has an IsA shape and its first call is a type-id getter
/// (`mov eax, [rip+x]; mov [rcx], eax; ret` or `mov dword [rcx], imm; ret`).
///
/// # Safety
/// Every address is checked to lie in `.text` before it is read.
pub unsafe fn isa_shaped(s: &Sections, f: u64) -> bool {
    // SAFETY: each address checked against `.text` first.
    unsafe {
        let len = if code_is(s, f, &ISA_SHAPE_A) {
            ISA_SHAPE_A.len()
        } else if code_is(s, f, &ISA_SHAPE_B) {
            ISA_SHAPE_B.len()
        } else {
            return false;
        } as u64;
        let at = f + len;
        let Some(rel) = inside(s.text, at, 4).then(|| crate::memcheck::read::<i32>(at as usize)).flatten() else {
            return false;
        };
        let getter = (at + 4).wrapping_add(rel as i64 as u64);
        let mut g = [0u8; 9];
        inside(s.text, getter, 9)
            && crate::memcheck::read_bytes(getter as usize, &mut g)
            && ((g[0] == 0x8b && g[1] == 0x05 && g[6..9] == [0x89, 0x01, 0xc3]) || (g[0] == 0xc7 && g[1] == 0x01 && g[6] == 0xc3))
    }
}

thread_local! {
    /// Per vtable (static data of the image): slot 3 is an IsA we may call;
    /// whether the class is a widget (`None`: not asked yet).
    static CLASSES: RefCell<HashMap<u64, (bool, Option<bool>)>> = RefCell::new(HashMap::new());
    /// Per (vtable, type id): the IsA answer.
    static IS_A: RefCell<HashMap<(u64, u32), bool>> = RefCell::new(HashMap::new());
}

fn note<K: std::hash::Hash + Eq, V>(map: &mut HashMap<K, V>, k: K, v: V) {
    if map.len() >= 4096 {
        map.clear();
    }
    map.insert(k, v);
}

/// The vtable is in `.rdata` and its slot 3 is an IsA of the title's shape
/// (so calling it only answers a class question).
///
/// # Safety
/// `vtable` may be any address: it is checked against `.rdata` before its slot is read.
pub unsafe fn vtable_isa(s: &Sections, vtable: u64) -> bool {
    if let Some((isa, _)) = CLASSES.with(|c| c.borrow().get(&vtable).copied()) {
        return isa;
    }
    let ok = vtable & 7 == 0
        && inside(s.rdata, vtable, 0x20)
        // SAFETY: slot 3 of a vtable in `.rdata`; the function checked against `.text`.
        && unsafe { crate::memcheck::read::<u64>((vtable + 0x18) as usize).is_some_and(|f| isa_shaped(s, f)) };
    CLASSES.with(|c| note(&mut c.borrow_mut(), vtable, (ok, None)));
    ok
}

/// `obj` is of the class `type_id` (or a subclass), by its own IsA, asked
/// only of a heap object whose vtable passed [`vtable_isa`]; kept.
///
/// # Safety
/// `obj` is title memory no Rust value owns or borrows, alive for the call.
pub unsafe fn class_is(obj: u64, type_id: u32, bytes: u64) -> bool {
    // SAFETY: the caller's promise; checked reads; the IsA called only when it has the title's shape.
    unsafe {
        let Some(s) = SECTIONS.get() else { return false };
        if type_id == 0 || !heap_object(s, obj, bytes) {
            return false;
        }
        let vtable = rd::<u64>(obj);
        if !vtable_isa(s, vtable) {
            return false;
        }
        if let Some(yes) = IS_A.with(|c| c.borrow().get(&(vtable, type_id)).copied()) {
            return yes;
        }
        type IsAFn = unsafe extern "C" fn(u64, *const u32) -> u8;
        let isa = rd::<u64>(vtable + 0x18) as usize;
        let yes = std::mem::transmute::<usize, IsAFn>(isa)(obj, &type_id) & 1 != 0;
        IS_A.with(|c| note(&mut c.borrow_mut(), (vtable, type_id), yes));
        yes
    }
}

/// A type id of the title (an `u32` of the image's `.data`).
///
/// # Safety
/// `rva` is the RVA of a type id of the installed image.
pub unsafe fn type_id_at(rva: usize) -> u32 {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: inside the mapped image (the caller's promise).
    if base == 0 { 0 } else { unsafe { ((base + rva) as *const u32).read_unaligned() } }
}

/// A title widget, by the title's own class test (`0x5359d40`), called only
/// on a heap object whose vtable's slot 3 is an IsA; kept per vtable.
///
/// # Safety
/// `w` is title memory no Rust value owns or borrows, alive for the call.
pub unsafe fn is_widget(w: u64) -> bool {
    // SAFETY: the caller's promise; checked reads; the title's test only after the shape checks.
    unsafe {
        let Some(s) = SECTIONS.get() else { return false };
        if !heap_object(s, w, WIDGET_BYTES) {
            return false;
        }
        let vtable = rd::<u64>(w);
        if !vtable_isa(s, vtable) {
            return false;
        }
        if let Some((_, Some(widget))) = CLASSES.with(|c| c.borrow().get(&vtable).copied()) {
            return widget;
        }
        type AsWidgetFn = unsafe extern "C" fn(u64) -> u64;
        let widget = std::mem::transmute::<usize, AsWidgetFn>(BASE.load(Ordering::Relaxed) + AS_WIDGET)(w) == w;
        CLASSES.with(|c| note(&mut c.borrow_mut(), vtable, (true, Some(widget))));
        widget
    }
}

/// The widget's behaviour list (`[w + 0x78]`, `{data, u16 count}`), read by
/// us: on the heap, at most [`MAX_BEHAVIOURS`] entries, each 0 or a heap
/// object whose vtable's slot 3 is an IsA. `None`: not plausible.
///
/// # Safety
/// `w` is title memory no Rust value owns or borrows, alive for the call.
pub unsafe fn behaviour_list(s: &Sections, w: u64) -> Option<Vec<u64>> {
    // SAFETY: the caller's promise; checked reads.
    unsafe {
        let list = rd::<u64>(w + 0x78);
        if list == 0 {
            return Some(Vec::new());
        }
        if !heap_object(s, list, 0x10) {
            return None;
        }
        let (data, count) = (rd::<u64>(list), u64::from(rd::<u16>(list + 8)));
        if count == 0 {
            return Some(Vec::new());
        }
        if count > MAX_BEHAVIOURS || !heap_object(s, data, count * 8) {
            return None;
        }
        let mut out = Vec::with_capacity(count as usize);
        for i in 0..count {
            let b = rd::<u64>(data + i * 8);
            if b == 0 {
                continue;
            }
            if !heap_object(s, b, BEHAVIOUR_BYTES) || !vtable_isa(s, rd::<u64>(b)) {
                return None;
            }
            out.push(b);
        }
        Some(out)
    }
}

/// A widget the title's functions may be handed: a widget with a plausible
/// behaviour list (the title's own walk of it, `0x0c80c30`, crashed on junk).
///
/// # Safety
/// `w` is title memory no Rust value owns or borrows, alive for the call.
pub unsafe fn widget_ok(w: u64) -> bool {
    // SAFETY: the caller's promise.
    unsafe { SECTIONS.get().is_some_and(|s| is_widget(w) && behaviour_list(s, w).is_some()) }
}

/// The item's behaviours of a type (the type id read from `type_rva`), in
/// the list's order: what `0x0c80c30` does, walked here with checked reads.
///
/// # Safety
/// The UI's owner thread; `widget` title memory alive for the call.
pub unsafe fn behaviours_of(widget: u64, type_rva: usize) -> Vec<u64> {
    // SAFETY: the caller's promise; checked reads.
    unsafe {
        let type_id = type_id_at(type_rva);
        let Some(s) = SECTIONS.get() else { return Vec::new() };
        if type_id == 0 || !is_widget(widget) {
            return Vec::new();
        }
        behaviour_list(s, widget)
            .unwrap_or_default()
            .into_iter()
            .filter(|&b| class_is(b, type_id, BEHAVIOUR_BYTES))
            .collect()
    }
}

/// # Safety
/// As [`behaviours_of`].
pub unsafe fn behaviour_of(widget: u64, type_rva: usize) -> u64 {
    // SAFETY: the caller's promise.
    unsafe { behaviours_of(widget, type_rva).first().copied().unwrap_or(0) }
}

/// A live object whose vtable pointer is `vtable` (a heap object of `bytes`).
///
/// # Safety
/// `b` is title memory no Rust value owns or borrows, alive for the call.
pub unsafe fn is_object_of(base: usize, b: u64, vtable: usize, bytes: u64) -> bool {
    // SAFETY: the caller's promise; checked first.
    unsafe { SECTIONS.get().is_some_and(|s| heap_object(s, b, bytes) && rd::<u64>(b) == (base + vtable) as u64) }
}

/// # Safety
/// `nav` is title memory no Rust value owns or borrows, alive for the call.
pub unsafe fn is_nav(base: usize, nav: u64) -> bool {
    // SAFETY: the caller's promise.
    unsafe { is_object_of(base, nav, NAV_VTABLE, NAV_BYTES) }
}

/// The widget of a nav (or any behaviour: same holder layout).
///
/// # Safety
/// `nav` is title memory no Rust value owns or borrows, alive for the call.
pub unsafe fn nav_widget(nav: u64) -> Option<u64> {
    // SAFETY: the caller's promise; checked reads.
    unsafe {
        let holder = rd::<u64>(nav + NAV_HOLDER);
        let w = if ptr_ok(holder) { rd::<u64>(holder + 0x10) } else { 0 };
        is_widget(w).then_some(w)
    }
}

/// `fwuiWidget` visibility as `crate::mapmouse` reads it.
///
/// # Safety
/// `w` is title memory no Rust value owns or borrows, alive for the call.
pub unsafe fn widget_visible(w: u64) -> bool {
    // SAFETY: the caller's promise; checked reads of a widget.
    unsafe { is_widget(w) && rd::<u32>(w + 0x148) & 0x400 == 0 && rd::<u8>(w + 0x153) == 1 && rd::<u8>(w + 0x155) == 1 }
}

#[repr(C, align(16))]
#[derive(Clone, Copy, Default)]
pub struct Rect16(pub [f32; 4]);

/// The widget's rect `{x, y, w, h}` (NaN when not a widget).
///
/// # Safety
/// The UI's owner thread, a live widget, the call's bytes matched at install.
pub unsafe fn widget_rect(base: usize, w: u64) -> [f32; 4] {
    // SAFETY: the caller's promise; a widget by the class test first.
    unsafe {
        if !is_widget(w) {
            return [f32::NAN; 4];
        }
        let mut r = Rect16::default();
        type RectFn = unsafe extern "C" fn(u64, *mut [f32; 4]);
        std::mem::transmute::<usize, RectFn>(base + WIDGET_RECT)(w, &mut r.0);
        r.0
    }
}

pub fn rect_ok(r: &[f32; 4]) -> bool {
    r.iter().all(|v| v.is_finite()) && r[2] > 0.0 && r[3] > 0.0
}

pub fn contains(r: &[f32; 4], p: [f32; 2]) -> bool {
    rect_ok(r) && p[0] >= r[0] && p[0] < r[0] + r[2] && p[1] >= r[1] && p[1] < r[1] + r[3]
}

pub fn centre(r: &[f32; 4]) -> [f32; 2] {
    [r[0] + 0.5 * r[2], r[1] + 0.5 * r[3]]
}

/// The functor `0x2a295e0` hands each child to (the manager copies 0x28 bytes).
#[repr(C, align(16))]
struct Functor {
    ctx: usize,
    call: usize,
    manager: usize,
    empty: usize,
    rest: [usize; 4],
}

unsafe extern "C" fn collect_child(ctx: *mut Vec<u64>, child: u64) -> u32 {
    // SAFETY: `ctx` is the vector `widget_children` hands the title's walk, alive for the call.
    let list = unsafe { &mut *ctx };
    if ptr_ok(child) && list.len() < MAX_ITEMS {
        list.push(child);
    }
    0
}

/// The widget's children as the title walks them (only widgets kept).
///
/// # Safety
/// The UI's owner thread, a live widget, the calls' bytes matched at install.
pub unsafe fn widget_children(base: usize, w: u64) -> Vec<u64> {
    // SAFETY: the caller's promise; the functor and its context outlive the call.
    unsafe {
        if !is_widget(w) {
            return Vec::new();
        }
        let mut list: Vec<u64> = Vec::with_capacity(MAX_ITEMS);
        let functor = Functor {
            ctx: &mut list as *mut Vec<u64> as usize,
            call: collect_child as *const () as usize,
            manager: base + FUNCTOR_MANAGER,
            empty: base + EMPTY_FUNCTION,
            rest: [0; 4],
        };
        type ChildrenFn = unsafe extern "C" fn(u64, *const Functor);
        std::mem::transmute::<usize, ChildrenFn>(base + WIDGET_CHILDREN)(w, &functor);
        list.into_iter().filter(|&c| is_widget(c)).collect()
    }
}

/// # Safety
/// The UI's owner thread, a live widget, the calls' bytes matched at install.
unsafe fn focusable(base: usize, w: u64, leaf: bool) -> bool {
    // SAFETY: the caller's promise; both tests walk the behaviour list, checked first.
    unsafe {
        if !widget_ok(w) {
            return false;
        }
        type TestFn = unsafe extern "C" fn(u64) -> u8;
        let at = if leaf { WIDGET_FOCUSABLE } else { NAV_WIDGET_FOCUSABLE };
        std::mem::transmute::<usize, TestFn>(base + at)(w) & 1 != 0
    }
}

/// # Safety
/// The UI's owner thread, a live nav, the call's bytes matched at install.
pub unsafe fn focused_widget(base: usize, nav: u64) -> u64 {
    // SAFETY: the caller's promise; a nav by its vtable first.
    unsafe {
        if !is_nav(base, nav) {
            return 0;
        }
        type FocusedFn = unsafe extern "C" fn(u64) -> u64;
        std::mem::transmute::<usize, FocusedFn>(base + FOCUSED_WIDGET)(nav)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Item {
    pub leaf: u64,
    pub widget: u64,
    pub rect: [f32; 4],
}

/// The focusable items under `nav`, as `0x232ed00` would see them.
///
/// # Safety
/// The UI's owner thread, the calls' bytes matched at install.
unsafe fn scan(base: usize, nav: u64, depth: usize, out: &mut Vec<Item>) {
    // SAFETY: the caller's promise; every object validated before use.
    unsafe {
        if depth > MAX_DEPTH || out.len() >= MAX_ITEMS || !is_nav(base, nav) {
            return;
        }
        let Some(widget) = nav_widget(nav) else { return };
        let (count, flags) = (rd::<u16>(nav + NAV_CHILD_COUNT), rd::<u8>(nav + NAV_FLAGS));
        if flags & 4 == 0 && count != 0 {
            let list = rd::<u64>(nav + NAV_CHILDREN);
            if !ptr_ok(list) {
                return;
            }
            for i in 0..u64::from(count.min(64)) {
                let child = rd::<u64>(list + i * 8);
                if is_nav(base, child) && nav_widget(child).is_some_and(|w| focusable(base, w, false)) {
                    scan(base, child, depth + 1, out);
                }
            }
            return;
        }
        for child in widget_children(base, widget) {
            if out.len() >= MAX_ITEMS {
                break;
            }
            if focusable(base, child, count == 0) {
                out.push(Item { leaf: nav, widget: child, rect: widget_rect(base, child) });
            }
        }
    }
}

/// The top widget above `w` (through `+0x70`).
///
/// # Safety
/// `w` is title memory no Rust value owns or borrows, alive for the call.
unsafe fn top_widget(w: u64) -> u64 {
    let mut top = w;
    for _ in 0..64 {
        // SAFETY: the caller's promise; validated before each step.
        let parent = unsafe { rd::<u64>(top + WIDGET_PARENT) };
        // SAFETY: as above.
        if !unsafe { is_widget(parent) } {
            break;
        }
        top = parent;
    }
    top
}

/// The root of the navigation tree `nav` is in.
///
/// # Safety
/// `nav` is title memory no Rust value owns or borrows, alive for the call.
pub unsafe fn root_of(base: usize, nav: u64) -> Option<u64> {
    let mut at = nav;
    for _ in 0..16 {
        // SAFETY: the caller's promise; validated before each read.
        unsafe {
            if !is_nav(base, at) {
                return None;
            }
            match rd::<u64>(at + NAV_PARENT) {
                0 => return Some(at),
                parent => at = parent,
            }
        }
    }
    None
}

/// A screen on now: its root nav, its canvas, its focused item and items.
pub struct Root {
    pub nav: u64,
    pub canvas: [f32; 4],
    pub focused: u64,
    pub items: Vec<Item>,
}

/// `root`'s screen, if it is a root, active and visible.
///
/// # Safety
/// The UI's owner thread, the calls' bytes matched at install.
pub unsafe fn screen(base: usize, root: u64) -> Option<Root> {
    // SAFETY: the caller's promise; every object validated before use.
    unsafe {
        if !is_nav(base, root) || rd::<u8>(root + NAV_ACTIVE) != 1 || rd::<u64>(root + NAV_PARENT) != 0 {
            return None;
        }
        let widget = nav_widget(root).filter(|&w| widget_visible(w))?;
        let mut items = Vec::new();
        scan(base, root, 0, &mut items);
        Some(Root { nav: root, canvas: widget_rect(base, top_widget(widget)), focused: focused_widget(base, root), items })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake image: `.text` (an IsA of shape A and its getter, junk code)
    /// then `.rdata` (a vtable whose slot 3 is the IsA, one whose slot 3 is junk).
    struct Fake {
        _image: Vec<u64>,
        s: Sections,
        isa: u64,
        junk: u64,
        vt_ok: u64,
        vt_junk: u64,
    }

    fn fake() -> Fake {
        let mut image = vec![0u64; 512];
        let start = image.as_mut_ptr() as u64;
        // SAFETY: the vector's own initialized bytes.
        let bytes = unsafe { std::slice::from_raw_parts_mut(start as *mut u8, 512 * 8) };
        bytes[0x10..0x10 + ISA_SHAPE_A.len()].copy_from_slice(&ISA_SHAPE_A);
        let after_call = 0x10 + ISA_SHAPE_A.len() + 4;
        let rel = 0x80i32 - after_call as i32;
        bytes[0x10 + ISA_SHAPE_A.len()..after_call].copy_from_slice(&rel.to_le_bytes());
        bytes[0x80..0x89].copy_from_slice(&[0x8b, 0x05, 1, 2, 3, 4, 0x89, 0x01, 0xc3]);
        bytes[0x100..0x108].copy_from_slice(&[0x56, 0x57, 0x48, 0x83, 0xec, 0x28, 0xc5, 0xf8]);
        let s = Sections { image: (start, start + 512 * 8), text: (start, start + 0x400), rdata: (start + 0x400, start + 512 * 8) };
        image[0x400 / 8 + 3] = start + 0x10;
        image[0x500 / 8 + 3] = start + 0x100;
        Fake { isa: start + 0x10, junk: start + 0x100, vt_ok: start + 0x400, vt_junk: start + 0x500, s, _image: image }
    }

    #[test]
    fn isa_shape_is_recognized_and_code_is_not() {
        let f = fake();
        // SAFETY: the test's own fake image.
        unsafe {
            assert!(isa_shaped(&f.s, f.isa));
            assert!(!isa_shaped(&f.s, f.junk));
            assert!(!isa_shaped(&f.s, f.vt_ok), "outside .text");
            assert!(vtable_isa(&f.s, f.vt_ok));
            assert!(!vtable_isa(&f.s, f.vt_junk));
            assert!(!vtable_isa(&f.s, f.isa & !7), "a vtable in .text (code taken for data)");
        }
    }

    fn widget_with(list: u64) -> Box<[u64; 0x40]> {
        let mut w = Box::new([0u64; 0x40]);
        w[0x78 / 8] = list;
        w
    }

    #[test]
    fn behaviour_lists_are_checked() {
        let f = fake();
        // SAFETY: the test's own fake image and boxes.
        unsafe {
            assert!(behaviour_list(&f.s, widget_with(f.junk).as_ptr() as u64).is_none(), "the crash's shape");
            assert_eq!(behaviour_list(&f.s, widget_with(0).as_ptr() as u64), Some(Vec::new()));
            let mut b1 = Box::new([0u64; 16]);
            let mut b2 = Box::new([0u64; 16]);
            b1[0] = f.vt_ok;
            b2[0] = f.vt_ok;
            let data: Box<[u64; 3]> = Box::new([b1.as_ptr() as u64, 0, b2.as_ptr() as u64]);
            let list: Box<[u64; 2]> = Box::new([data.as_ptr() as u64, 3]);
            let w = widget_with(list.as_ptr() as u64);
            assert_eq!(behaviour_list(&f.s, w.as_ptr() as u64), Some(vec![b1.as_ptr() as u64, b2.as_ptr() as u64]));
            b2[0] = f.vt_junk;
            assert!(behaviour_list(&f.s, w.as_ptr() as u64).is_none(), "an entry without an IsA");
            let list3: Box<[u64; 2]> = Box::new([data.as_ptr() as u64, MAX_BEHAVIOURS + 1]);
            assert!(behaviour_list(&f.s, widget_with(list3.as_ptr() as u64).as_ptr() as u64).is_none());
        }
    }

    #[test]
    fn heap_object_refuses_image_unaligned_and_unmapped() {
        let f = fake();
        let obj = Box::new([0u64; 8]);
        // SAFETY: the test's own box and fake image, or addresses refused before any read.
        unsafe {
            assert!(heap_object(&f.s, obj.as_ptr() as u64, 64));
            assert!(!heap_object(&f.s, f.vt_ok, 8));
            assert!(!heap_object(&f.s, obj.as_ptr() as u64 + 1, 8));
            assert!(!readable(0x10, 8));
            assert!(!readable(1 << 47, 8));
        }
    }
}
