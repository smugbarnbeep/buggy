//! Ported from Darner (crates/darner-loader/src/callhook.rs, GPL-3.0, TrustNo1,
//! git.gtahub.st/trustno1/Darner, release v2026.12.04.01) for the native mouse camera
//! (`larp_hle::mousehook`). Since then: [`hook_inline`], for a place inside
//! a function.
//!
//! Small hooks in the title's code: a `call rel32` redirected to a thunk
//! (call-site redirect), or a function entry turned into a jump to one
//! (entry hook). Same mechanism as the static TLS redirect (`crate::tls`):
//! generated code on a page within `rel32` reach of the image, the title's
//! bytes rewritten while no title code runs, after checking them.
//!
//! The thunk saves every volatile register, the flags and xmm0-5, calls a
//! routine of ours with a pointer to the saved general registers
//! ([`Regs`]), restores everything, runs the bytes it replaced (an entry
//! hook's prologue; nothing for a call site) and jumps on to the original
//! code: the title sees the same registers, flags and stack as without it.
//! The routine runs on a 16-byte aligned stack with its shadow space. For
//! [`redirect_call`] and [`hook_entry`] that holds because their thunk is
//! entered with rsp 8 mod 16 (as at any function entry: the call has just
//! pushed its return address) and moves rsp by [`BEFORE_THUNK_DEPTH`], 8 mod
//! 16, before its call. Inside a function rsp is usually 0 mod 16 there, so
//! a place inside one takes [`hook_inline`], whose thunk aligns rsp itself.
//!
//! A routine may replace [`Regs::ret`] (the return address of the call
//! being made) with an [`after_stub`]: the function then returns there,
//! the stub calls a second routine with the function's `rax` and a slot to
//! put the real return address in, and returns there with `rax` and xmm0
//! as the function left them.

use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Result, bail};
use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// The general registers as the thunk saved them, lowest address first;
/// `ret` is the return address on the stack (writable: see the module).
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Regs {
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rax: u64,
    pub flags: u64,
    pub ret: u64,
}

/// Called before the hooked code, with the saved registers.
pub type Before = unsafe extern "C" fn(*mut Regs);
/// Called when a function whose return an [`after_stub`] took returns:
/// its `rax`, and the slot to write the real return address into.
pub type After = unsafe extern "C" fn(u64, *mut u64);

/// Whether `code` (5 bytes at address `site`) is `call target`.
pub fn is_call_to(code: &[u8], site: usize, target: usize) -> bool {
    code.len() >= 5
        && code[0] == 0xE8
        && (site as i64 + 5 + i64::from(i32::from_le_bytes([code[1], code[2], code[3], code[4]]))) as usize == target
}

/// `pushfq; push rax, rcx, rdx, r8, r9, r10, r11`: [`Regs`] below the
/// return address, `r11` lowest.
const SAVE: [u8; 12] = [0x9C, 0x50, 0x51, 0x52, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53];
/// `pop r11, r10, r9, r8, rdx, rcx, rax; popfq`.
const RESTORE: [u8; 12] = [0x41, 0x5B, 0x41, 0x5A, 0x41, 0x59, 0x41, 0x58, 0x5A, 0x59, 0x58, 0x9D];

/// What [`before_thunk`] moves rsp by before its call: the eight saves and
/// its frame (shadow space and xmm0-5). 8 mod 16, so the call is aligned
/// only when the thunk is entered with rsp 8 mod 16.
const BEFORE_THUNK_DEPTH: usize = 8 * 8 + 0x88;
const _: () = assert!(BEFORE_THUNK_DEPTH % 16 == 8);

/// The thunk: saves, calls `before`, restores, runs `replaced`, jumps to
/// `resume`. Position independent. Entered with rsp 8 mod 16 (see the
/// module).
fn before_thunk(before: usize, replaced: &[u8], resume: usize) -> Vec<u8> {
    let mut c = SAVE.to_vec();
    c.extend([0x48, 0x81, 0xEC, 0x88, 0, 0, 0]); // sub rsp, 0x88
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x7F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu [rsp+..], xmmN
    }
    c.extend([0x48, 0x8D, 0x8C, 0x24, 0x88, 0, 0, 0]); // lea rcx, [rsp+0x88]: the saved registers
    c.extend([0x48, 0xB8]);
    c.extend((before as u64).to_le_bytes()); // mov rax, before
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x6F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu xmmN, [rsp+..]
    }
    c.extend([0x48, 0x81, 0xC4, 0x88, 0, 0, 0]); // add rsp, 0x88
    c.extend(RESTORE);
    c.extend(replaced);
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    c.extend((resume as u64).to_le_bytes());
    c
}

/// [`before_thunk`] for any rsp: after the saves it aligns rsp down to 16
/// itself, keeps the rsp it had in its frame and takes it back after the
/// call. Frame: shadow space, xmm0-5 at +0x20, that rsp at +0x80.
fn inline_thunk(before: usize, replaced: &[u8], resume: usize) -> Vec<u8> {
    let mut c = SAVE.to_vec();
    c.extend([0x48, 0x89, 0xE0]); // mov rax, rsp: the saved registers
    c.extend([0x48, 0x81, 0xEC, 0x90, 0, 0, 0]); // sub rsp, 0x90
    c.extend([0x48, 0x83, 0xE4, 0xF0]); // and rsp, -16
    c.extend([0x48, 0x89, 0x84, 0x24, 0x80, 0, 0, 0]); // mov [rsp+0x80], rax
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x7F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu [rsp+..], xmmN
    }
    c.extend([0x48, 0x89, 0xC1]); // mov rcx, rax
    c.extend([0x48, 0xB8]);
    c.extend((before as u64).to_le_bytes()); // mov rax, before
    c.extend([0xFF, 0xD0]); // call rax
    for x in 0..6u8 {
        c.extend([0xF3, 0x0F, 0x6F, 0x44 | x << 3, 0x24, 0x20 + 0x10 * x]); // movdqu xmmN, [rsp+..]
    }
    c.extend([0x48, 0x8B, 0xA4, 0x24, 0x80, 0, 0, 0]); // mov rsp, [rsp+0x80]
    c.extend(RESTORE);
    c.extend(replaced);
    c.extend([0xFF, 0x25, 0, 0, 0, 0]); // jmp [rip]
    c.extend((resume as u64).to_le_bytes());
    c
}

/// The stub a function returns to when a [`Before`] routine took its
/// return ([`after_stub`]).
fn after_code(after: usize) -> Vec<u8> {
    let mut c = vec![0x48, 0x83, 0xEC, 0x08, 0x50, 0x48, 0x83, 0xEC, 0x30]; // sub rsp,8; push rax; sub rsp,0x30
    c.extend([0xF3, 0x0F, 0x7F, 0x44, 0x24, 0x20]); // movdqu [rsp+0x20], xmm0
    c.extend([0x48, 0x89, 0xC1, 0x48, 0x8D, 0x54, 0x24, 0x38]); // mov rcx, rax; lea rdx, [rsp+0x38]
    c.extend([0x48, 0xB8]);
    c.extend((after as u64).to_le_bytes());
    c.extend([0xFF, 0xD0]); // call rax
    c.extend([0xF3, 0x0F, 0x6F, 0x44, 0x24, 0x20]); // movdqu xmm0, [rsp+0x20]
    c.extend([0x48, 0x83, 0xC4, 0x30, 0x58, 0xC3]); // add rsp,0x30; pop rax; ret
    c
}

/// Our code on a fresh page near `near_to`, made executable.
fn place(near_to: usize, code: &[u8]) -> Result<usize> {
    if code.len() > 4096 {
        bail!("hook thunk too large");
    }
    let page = crate::tls::near(near_to, 0)?;
    // SAFETY: a fresh writable page of ours, 4096 bytes.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len()) };
    let mut old = 0;
    // SAFETY: our page.
    if unsafe { VirtualProtect(page as _, 4096, PAGE_EXECUTE_READ, &mut old) } == 0 {
        bail!("VirtualProtect(hook thunk) failed: {}", std::io::Error::last_os_error());
    }
    // The page now contains executable code; make the generated thunk visible to the CPU.
    unsafe {
        FlushInstructionCache(GetCurrentProcess(), page as _, code.len());
    }
    Ok(page as usize)
}

/// Writes `bytes` over the code at `at`.
///
/// # Safety
/// `at..at + bytes.len()` is mapped code no thread is running.
unsafe fn write_code(at: usize, bytes: &[u8]) -> Result<()> {
    let mut old = 0;
    // SAFETY: the caller's range.
    if unsafe { VirtualProtect(at as _, bytes.len(), PAGE_EXECUTE_READWRITE, &mut old) } == 0 {
        bail!("VirtualProtect(code) failed: {}", std::io::Error::last_os_error());
    }
    // SAFETY: writable now; see the caller's promise.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        VirtualProtect(at as _, bytes.len(), old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as _, bytes.len());
    }
    Ok(())
}

fn rel32(from_end: usize, to: usize) -> Result<[u8; 4]> {
    let rel = to as i64 - from_end as i64;
    match i32::try_from(rel) {
        Ok(r) => Ok(r.to_le_bytes()),
        Err(_) => bail!("hook thunk out of rel32 reach"),
    }
}

/// Redirects the `call target` at `site` to a thunk that runs `before`,
/// then `target`. Refuses (and changes nothing) unless the 5 bytes there
/// are that call.
///
/// # Safety
/// `site` is mapped title code that no thread runs yet.
pub unsafe fn redirect_call(site: usize, target: usize, before: Before) -> Result<()> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(site as *const u8, 5) };
    if !is_call_to(found, site, target) {
        bail!("bytes at {site:#x} are {found:02x?}, not a call to {target:#x}");
    }
    let thunk = place(site, &before_thunk(before as usize, &[], target))?;
    let mut call = vec![0xE8];
    call.extend(rel32(site + 5, thunk)?);
    // SAFETY: the caller's promise.
    unsafe { write_code(site, &call) }
}

/// Turns the function entry at `entry`, whose first bytes must be
/// `prologue` (whole instructions, position independent, at least 5
/// bytes), into a jump to a thunk that runs `before`, then the prologue,
/// then the function from `entry + prologue.len()`. Refuses (and changes
/// nothing) if the bytes differ.
///
/// # Safety
/// `entry` is mapped title code that no thread runs yet, and no code jumps
/// into the middle of the prologue.
pub unsafe fn hook_entry(entry: usize, prologue: &[u8], before: Before) -> Result<()> {
    // SAFETY: the caller's promise.
    unsafe { jump_to_thunk(entry, prologue, before, before_thunk) }
}

/// As [`hook_entry`], for a place `at` inside a function, whose first bytes
/// must be `bytes` (whole instructions, position independent, at least 5
/// bytes): `before` runs on an aligned stack whatever rsp is there (its
/// thunk aligns it), then `bytes`, then the code from `at + bytes.len()`.
/// There [`Regs::ret`] is the word on top of the title's stack, not a
/// return address: never write it (no [`after_stub`] at such a place).
/// Refuses (and changes nothing) if the bytes differ.
///
/// # Safety
/// `at` is mapped title code that no thread runs yet, and no code jumps
/// into the middle of `bytes`.
pub unsafe fn hook_inline(at: usize, bytes: &[u8], before: Before) -> Result<()> {
    // SAFETY: the caller's promise.
    unsafe { jump_to_thunk(at, bytes, before, inline_thunk) }
}

/// [`hook_entry`] and [`hook_inline`]: checks `bytes` at `at`, places the
/// thunk `make` builds and jumps there.
///
/// # Safety
/// As [`hook_inline`].
unsafe fn jump_to_thunk(
    at: usize,
    bytes: &[u8],
    before: Before,
    make: fn(usize, &[u8], usize) -> Vec<u8>,
) -> Result<()> {
    if bytes.len() < 5 {
        bail!("a prologue of {} bytes has no room for a jump", bytes.len());
    }
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(at as *const u8, bytes.len()) };
    if found != bytes {
        bail!("bytes at {at:#x} are {found:02x?}, expected {bytes:02x?}");
    }
    let thunk = place(at, &make(before as usize, bytes, at + bytes.len()))?;
    let mut jump = vec![0xE9];
    jump.extend(rel32(at + 5, thunk)?);
    jump.resize(bytes.len(), 0x90);
    // SAFETY: the caller's promise.
    unsafe { write_code(at, &jump) }
}

/// Writes `new` over the code at `at` if the bytes there are `expected`
/// (refuses, changing nothing, otherwise; the error names what is there).
///
/// # Safety
/// `at` is mapped title code that no thread runs yet.
pub unsafe fn patch_bytes(at: usize, expected: &[u8], new: &[u8]) -> Result<()> {
    // SAFETY: the caller's mapped code.
    let found = unsafe { std::slice::from_raw_parts(at as *const u8, expected.len()) };
    if found != expected {
        bail!("bytes at {at:#x} are {found:02x?}, expected {expected:02x?}");
    }
    // SAFETY: the caller's promise.
    unsafe { write_code(at, new) }
}

/// The address of a stub that calls `after` (see the module); one per
/// routine, made once.
pub fn after_stub(after: After) -> Result<usize> {
    static MADE: std::sync::Mutex<Vec<(usize, usize)>> = std::sync::Mutex::new(Vec::new());
    static NEAR: AtomicUsize = AtomicUsize::new(0);
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&(_, stub)) = made.iter().find(|m| m.0 == after as usize) {
        return Ok(stub);
    }
    // Anywhere does: the stub is reached by a return, not a rel32.
    let near_to = match NEAR.load(Ordering::Relaxed) {
        0 => after as usize,
        n => n,
    };
    let stub = place(near_to, &after_code(after as usize))?;
    NEAR.store(stub, Ordering::Relaxed);
    made.push((after as usize, stub));
    Ok(stub)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static SEEN: Mutex<Vec<Regs>> = Mutex::new(Vec::new());
    static ENTRY_SEEN: Mutex<Vec<Regs>> = Mutex::new(Vec::new());
    static RETURNED: Mutex<Vec<(u64, u64)>> = Mutex::new(Vec::new());
    static STUB: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn target(a: u64, b: u64, c: u64, d: u64) -> u64 {
        a * 1000 + b * 100 + c * 10 + d
    }

    unsafe extern "C" fn record(regs: *mut Regs) {
        // SAFETY: the thunk's saved registers.
        let r = unsafe { *regs };
        SEEN.lock().unwrap().push(r);
    }

    thread_local! {
        static RETURNS: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    unsafe extern "C" fn take_return(regs: *mut Regs) {
        // SAFETY: the thunk's saved registers.
        let r = unsafe { &mut *regs };
        ENTRY_SEEN.lock().unwrap().push(*r);
        RETURNS.with(|s| s.borrow_mut().push(r.ret));
        r.ret = STUB.load(Ordering::Relaxed) as u64;
    }

    unsafe extern "C" fn returned(rax: u64, slot: *mut u64) {
        let ret = RETURNS.with(|s| s.borrow_mut().pop()).expect("a taken return");
        RETURNED.lock().unwrap().push((rax, ret));
        // SAFETY: the stub's slot.
        unsafe { *slot = ret };
    }

    /// Writable code of ours near `to`: `bytes` at its start.
    fn code_page(to: usize, bytes: &[u8]) -> usize {
        let page = crate::tls::near(to, 0).unwrap();
        // SAFETY: our fresh page.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), page, bytes.len()) };
        let mut old = 0;
        // SAFETY: our page.
        unsafe { VirtualProtect(page as _, 4096, PAGE_EXECUTE_READ, &mut old) };
        page as usize
    }

    #[test]
    fn a_call_is_recognised_by_its_bytes() {
        let site = 0x1_4000_1000usize;
        let target = 0x1_4000_1040usize;
        let mut code = vec![0xE8];
        code.extend(((target - site - 5) as i32).to_le_bytes());
        assert!(is_call_to(&code, site, target));
        assert!(!is_call_to(&code, site, target + 1));
        code[0] = 0xE9;
        assert!(!is_call_to(&code, site, target));
        assert!(!is_call_to(&code[..4], site, target));
    }

    #[test]
    fn a_redirected_call_runs_the_routine_then_the_target_with_the_same_registers() {
        let t = target as *const () as usize;
        // sub rsp,0x28; call target; add rsp,0x28; ret
        let mut code = vec![0x48, 0x83, 0xEC, 0x28, 0xE8, 0, 0, 0, 0, 0x48, 0x83, 0xC4, 0x28, 0xC3];
        let probe = crate::tls::near(t, 0).unwrap() as usize;
        code[5..9].copy_from_slice(&rel32(probe + 9, t).unwrap());
        // SAFETY: our fresh page.
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), probe as *mut u8, code.len()) };
        let mut old = 0;
        // SAFETY: our page.
        unsafe { VirtualProtect(probe as _, 4096, PAGE_EXECUTE_READ, &mut old) };
        let site = probe + 4;
        // SAFETY: our executable page with that four-argument Win64 routine.
        let f: extern "C" fn(u64, u64, u64, u64) -> u64 = unsafe { std::mem::transmute(probe) };
        // Wrong target: refused, nothing changed.
        // SAFETY: our page, not running.
        assert!(unsafe { redirect_call(site, t + 1, record) }.is_err());
        // SAFETY: our page, not running.
        unsafe { redirect_call(site, t, record) }.unwrap();
        SEEN.lock().unwrap().clear();
        assert_eq!(f(1, 2, 3, 4), 1234);
        assert_eq!(f(5, 6, 7, 8), 5678);
        let seen = SEEN.lock().unwrap().clone();
        assert_eq!(seen.len(), 2);
        assert_eq!((seen[0].rcx, seen[0].rdx, seen[0].r8, seen[0].r9), (1, 2, 3, 4));
        assert_eq!(seen[0].ret as usize, site + 5);
        assert_eq!((seen[1].rcx, seen[1].r9), (5, 8));
    }

    #[test]
    fn an_entry_hook_sees_the_arguments_and_the_return() {
        // push rsi; push rdi; push rbx; sub rsp,0x20 | lea rax,[rcx+rdx] |
        // add rsp,0x20; pop rbx; pop rdi; pop rsi; ret
        let prologue = [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20];
        let mut code = prologue.to_vec();
        code.extend([0x48, 0x8D, 0x04, 0x11, 0x48, 0x83, 0xC4, 0x20, 0x5B, 0x5F, 0x5E, 0xC3]);
        let entry = code_page(record as *const () as usize, &code);
        STUB.store(after_stub(returned).unwrap(), Ordering::Relaxed);
        // SAFETY: our page, not running.
        assert!(unsafe { hook_entry(entry, &[0x55, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20], take_return) }.is_err());
        // SAFETY: as above: refused, so the bytes are as they were.
        assert_eq!(unsafe { std::slice::from_raw_parts(entry as *const u8, 7) }, &prologue);
        // SAFETY: our page, not running.
        unsafe { hook_entry(entry, &prologue, take_return) }.unwrap();
        // SAFETY: our executable page with that two-argument Win64 routine.
        let f: extern "C" fn(u64, u64) -> u64 = unsafe { std::mem::transmute(entry) };
        ENTRY_SEEN.lock().unwrap().clear();
        RETURNED.lock().unwrap().clear();
        assert_eq!(f(40, 2), 42);
        assert_eq!(f(7, 8), 15);
        let seen = ENTRY_SEEN.lock().unwrap().clone();
        assert_eq!((seen[0].rcx, seen[0].rdx), (40, 2));
        let back = RETURNED.lock().unwrap().clone();
        assert_eq!(back.iter().map(|b| b.0).collect::<Vec<_>>(), [42, 15]);
        assert_eq!(back[0].1, seen[0].ret);
    }

    #[test]
    fn the_entry_thunk_calls_aligned_only_when_entered_as_a_function_is() {
        assert_eq!(BEFORE_THUNK_DEPTH, 200);
        // rsp mod 16 at the thunk's call, from rsp mod 16 at the hooked place.
        let at_call = |rsp: usize| (rsp + 16 * 16 - BEFORE_THUNK_DEPTH) % 16;
        // A function entry (or a call site, after its call).
        assert_eq!(at_call(8), 0);
        // After `push rsi; sub rsp, 0x20` (8 + 8 + 0x20 from an entry).
        assert_eq!(at_call((8 + 16 * 16 - 8 - 0x20) % 16), 8);
        // The inline thunk aligns whatever it is entered with.
        for rsp in [0usize, 8] {
            let saved = 0x1000_0000 + rsp - 8 * 8;
            let frame = (saved - 0x90) & !15;
            assert_eq!(frame % 16, 0);
            // Its frame (to +0x88) stays below the saved registers.
            assert!(frame + 0x88 <= saved);
        }
    }

    /// A routine that only writes the rsp it was called with to `slot`
    /// (`mov rax, slot; mov [rax], rsp; ret`): no stack use of its own, so
    /// it reads a misaligned stack as safely as an aligned one.
    fn rsp_probe(slot: &'static AtomicUsize) -> Before {
        let mut code = vec![0x48, 0xB8];
        code.extend((slot.as_ptr() as u64).to_le_bytes());
        code.extend([0x48, 0x89, 0x20, 0xC3]);
        let page = code_page(rsp_probe as *const () as usize, &code);
        // SAFETY: our executable page with that routine.
        unsafe { std::mem::transmute::<usize, Before>(page) }
    }

    /// `push rsi; sub rsp,0x20 | mov dword [rcx+0x48],0 | mov rax,rcx;
    /// add rsp,0x20; pop rsi; ret`, as `TaskGraph_WaitAndReset` opens and
    /// its end; the place inside is at +5.
    const INSIDE: [u8; 21] = [
        0x56, 0x48, 0x83, 0xEC, 0x20, 0xC7, 0x41, 0x48, 0x00, 0x00, 0x00, 0x00, 0x48, 0x89, 0xC8, 0x48, 0x83,
        0xC4, 0x20, 0x5E, 0xC3,
    ];
    const INSIDE_AT: usize = 5;
    const INSIDE_BYTES: [u8; 7] = [0xC7, 0x41, 0x48, 0x00, 0x00, 0x00, 0x00];

    /// Calls the function at `entry` (an [`INSIDE`]) and checks what it did.
    fn call_inside(entry: usize) {
        // SAFETY: our executable page with that one-argument Win64 routine.
        let f: extern "C" fn(*mut u32) -> *mut u32 = unsafe { std::mem::transmute(entry) };
        let mut graph = [7u32; 32];
        let p = graph.as_mut_ptr();
        assert_eq!(f(p), p);
        assert_eq!(graph[0x48 / 4], 0);
        assert_eq!(graph[0x48 / 4 + 1], 7);
    }

    #[test]
    fn the_entry_thunk_inside_a_function_calls_on_a_misaligned_stack() {
        // What `hook_entry` did at `TaskGraph_WaitAndReset`'s end: kept as
        // the reason for `hook_inline`.
        static RSP: AtomicUsize = AtomicUsize::new(0);
        let entry = code_page(target as *const () as usize, &INSIDE);
        // SAFETY: our page, not running.
        unsafe { hook_entry(entry + INSIDE_AT, &INSIDE_BYTES, rsp_probe(&RSP)) }.unwrap();
        call_inside(entry);
        // Called with rsp 0 mod 16 (the return address pushed on a stack
        // that was 8 at the call): the routine's frame is off by 8.
        assert_eq!(RSP.load(Ordering::Relaxed) % 16, 0);
    }

    #[test]
    fn the_entry_thunk_at_an_entry_calls_on_an_aligned_stack() {
        static RSP: AtomicUsize = AtomicUsize::new(0);
        let entry = code_page(target as *const () as usize, &INSIDE);
        // SAFETY: our page, not running.
        unsafe { hook_entry(entry, &INSIDE[..INSIDE_AT], rsp_probe(&RSP)) }.unwrap();
        call_inside(entry);
        // Win64: rsp 8 mod 16 at a routine's entry.
        assert_eq!(RSP.load(Ordering::Relaxed) % 16, 8);
    }

    #[test]
    fn the_inline_thunk_calls_on_an_aligned_stack_inside_a_function_and_at_an_entry() {
        static INSIDE_RSP: AtomicUsize = AtomicUsize::new(0);
        static ENTRY_RSP: AtomicUsize = AtomicUsize::new(0);
        let inside = code_page(target as *const () as usize, &INSIDE);
        let at_entry = code_page(target as *const () as usize, &INSIDE);
        // SAFETY: our pages, not running.
        unsafe {
            hook_inline(inside + INSIDE_AT, &INSIDE_BYTES, rsp_probe(&INSIDE_RSP)).unwrap();
            hook_inline(at_entry, &INSIDE[..INSIDE_AT], rsp_probe(&ENTRY_RSP)).unwrap();
        }
        call_inside(inside);
        call_inside(at_entry);
        assert_eq!(INSIDE_RSP.load(Ordering::Relaxed) % 16, 8);
        assert_eq!(ENTRY_RSP.load(Ordering::Relaxed) % 16, 8);
    }

    static INLINE_SEEN: Mutex<Vec<Regs>> = Mutex::new(Vec::new());

    unsafe extern "C" fn record_inline(regs: *mut Regs) {
        // SAFETY: the thunk's saved registers.
        let r = unsafe { *regs };
        INLINE_SEEN.lock().unwrap().push(r);
    }

    #[test]
    fn an_inline_hook_sees_the_registers_and_the_code_runs_on() {
        let entry = code_page(target as *const () as usize, &INSIDE);
        // SAFETY: our page, not running.
        assert!(unsafe { hook_inline(entry + INSIDE_AT, &[0xC7, 0x41, 0x48, 0, 0, 0, 1], record_inline) }.is_err());
        // SAFETY: as above: refused, so the bytes are as they were.
        assert_eq!(unsafe { std::slice::from_raw_parts(entry as *const u8, INSIDE.len()) }, &INSIDE);
        // SAFETY: our page, not running.
        unsafe { hook_inline(entry + INSIDE_AT, &INSIDE_BYTES, record_inline) }.unwrap();
        INLINE_SEEN.lock().unwrap().clear();
        let mut graph = [7u32; 32];
        let p = graph.as_mut_ptr();
        // SAFETY: our executable page with that one-argument Win64 routine.
        let f: extern "C" fn(*mut u32, u64) -> *mut u32 = unsafe { std::mem::transmute(entry) };
        assert_eq!(f(p, 0x55), p);
        assert_eq!(graph[0x48 / 4], 0);
        let seen = INLINE_SEEN.lock().unwrap().clone();
        assert_eq!(seen.len(), 1);
        assert_eq!((seen[0].rcx, seen[0].rdx), (p as u64, 0x55));
    }
}
