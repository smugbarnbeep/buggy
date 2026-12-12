//! Checked reads of title memory: whether `[at, at + len)` is committed,
//! readable memory now (with a short-lived cache of what `VirtualQuery`
//! said), and a copy that survives a page taken away under it.
//!
//! Why: a hook that follows the title's pointers must not fault on one the
//! title just freed, and a `VirtualQuery` per pointer is slow in the title's
//! big pools (about 2 ms a query). A kept answer costs a lookup.
//!
//! [`read`] / [`read_bytes`] move the bytes with one instruction a vectored
//! handler watches: a page freed, decommitted or reprotected between the
//! check and the copy fails the call (the region is forgotten) instead of
//! crashing. If the handler could not be registered, no copy is tried.
//!
//! Kept: committed, readable regions as `VirtualQuery` answered them, for
//! [`TTL_MS`], at most [`MOST_REGIONS`], shared by every thread. A guard or
//! no-access page is refused; a guard page made after the check is its
//! owner's (the handler takes only access violations on the copy).
//!
//! Slimmed from Nicolas Ferreira's `memcheck` (larpcity/larp#2371..#2377,
//! #2379): reads only, which is all the menu pointer needs.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, OnceLock, RwLock};
use std::time::Instant;

use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD,
    PAGE_NOACCESS, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
};

/// How long a region stays kept, in ms.
pub const TTL_MS: u64 = 200;
/// Regions kept at most.
pub const MOST_REGIONS: usize = 64;

const READ_FLAGS: u32 =
    PAGE_READONLY | PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY;
/// The lowest and past-the-highest user addresses a check accepts.
const LOWEST: usize = 0x1_0000;
const HIGHEST: usize = 0x8000_0000_0000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Region {
    start: usize,
    end: usize,
    at_us: u64,
}

static REGIONS: RwLock<Vec<Region>> = RwLock::new(Vec::new());
static FAULTS: AtomicU64 = AtomicU64::new(0);

fn now_us() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_micros() as u64
}

fn protect_reads(protect: u32) -> bool {
    protect & (PAGE_GUARD | PAGE_NOACCESS) == 0 && protect & READ_FLAGS != 0
}

/// `[at, end)` lies in one committed, readable region (a kept answer, or the
/// kernel's, then kept).
fn check(at: usize, len: usize) -> bool {
    let Some(end) = at.checked_add(len.max(1)) else {
        return false;
    };
    if at < LOWEST || end > HIGHEST {
        return false;
    }
    let now = now_us();
    let ttl = TTL_MS * 1_000;
    {
        let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
        if regions.iter().any(|r| r.start <= at && end <= r.end && now.saturating_sub(r.at_us) < ttl) {
            return true;
        }
    }
    // SAFETY: plain data, filled by the call.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a query of our own process's address space into a value of ours.
    if unsafe { VirtualQuery(at as *const _, &mut info, size_of::<MEMORY_BASIC_INFORMATION>()) } == 0
        || info.State != MEM_COMMIT
        || !protect_reads(info.Protect)
    {
        return false;
    }
    let start = info.BaseAddress as usize;
    let r = Region { start, end: start.saturating_add(info.RegionSize), at_us: now };
    let mut regions = REGIONS.write().unwrap_or_else(|e| e.into_inner());
    regions.retain(|k| now.saturating_sub(k.at_us) < ttl && (k.start, k.end) != (r.start, r.end));
    if regions.len() >= MOST_REGIONS
        && let Some(i) = regions.iter().enumerate().min_by_key(|(_, k)| k.at_us).map(|(i, _)| i)
    {
        regions.swap_remove(i);
    }
    regions.push(r);
    end <= r.end
}

/// Forgets every kept region holding `at` (a copy there failed).
fn forget(at: usize) {
    let mut regions = REGIONS.write().unwrap_or_else(|e| e.into_inner());
    regions.retain(|r| !(r.start <= at && at < r.end));
}

/// Copies `buf.len()` bytes at `at` into `buf` after the check; false if the
/// memory is not readable, overlaps `buf`, the copy faulted (the region is
/// then forgotten; part of `buf` may be written) or the copy is not watched.
///
/// # Safety
///
/// The check and the watched copy stop a fault, not a racy read. The caller
/// guarantees that `[at, at + buf.len())` is memory of the title (its image,
/// heaps or stacks), or else memory no Rust owner or reference writes during
/// the call and whose bytes are initialized.
pub unsafe fn read_bytes(at: usize, buf: &mut [u8]) -> bool {
    read_bytes_if(handler_registered(), at, buf)
}

fn read_bytes_if(watched: bool, at: usize, buf: &mut [u8]) -> bool {
    if buf.is_empty() {
        return true;
    }
    let b = buf.as_ptr() as usize;
    let overlap = at < b.saturating_add(buf.len()) && b < at.saturating_add(buf.len());
    if !watched || overlap || !check(at, buf.len()) {
        return false;
    }
    if watched_copy(buf.as_mut_ptr(), at as *const u8, buf.len()) {
        return true;
    }
    FAULTS.fetch_add(1, Ordering::Relaxed);
    forget(at);
    forget(at + buf.len() - 1);
    false
}

mod sealed {
    pub trait Sealed {}
}

/// Plain data [`read`] may return: every bit pattern of its size is a valid
/// value (integers, floats, and arrays of them). Sealed: a `bool`, `char`,
/// enum or reference read from title memory could be an invalid value.
pub trait Plain: Copy + sealed::Sealed {}

macro_rules! plain {
    ($($t:ty),*) => {
        $(impl sealed::Sealed for $t {} impl Plain for $t {})*
    };
}
plain!(u8, u16, u32, u64, usize, i8, i16, i32, i64, isize, f32, f64);
impl<T: Plain, const N: usize> sealed::Sealed for [T; N] {}
impl<T: Plain, const N: usize> Plain for [T; N] {}

/// A [`Plain`] value at `at`, read after the check through the watched copy.
///
/// # Safety
///
/// As [`read_bytes`], for `[at, at + size_of::<T>())`.
pub unsafe fn read<T: Plain>(at: usize) -> Option<T> {
    let mut value = std::mem::MaybeUninit::<T>::zeroed();
    // SAFETY: the value's own bytes, `size_of::<T>()` of them.
    let bytes = unsafe { std::slice::from_raw_parts_mut(value.as_mut_ptr().cast::<u8>(), size_of::<T>()) };
    // SAFETY: the caller's guarantee, passed on.
    if !unsafe { read_bytes(at, bytes) } {
        return None;
    }
    // SAFETY: every byte written by the copy; `T: Plain` makes any bytes a valid value.
    Some(unsafe { value.assume_init() })
}

// ---------------------------------------------------------------------------
// The watched copy.
// ---------------------------------------------------------------------------

#[cfg(target_arch = "x86_64")]
std::arch::global_asm!(
    ".section .text,\"xr\"",
    ".p2align 4",
    ".globl larp_hle_memcheck_copy",
    ".def larp_hle_memcheck_copy; .scl 2; .type 32; .endef",
    ".seh_proc larp_hle_memcheck_copy",
    "larp_hle_memcheck_copy:",
    "push rdi",
    ".seh_pushreg rdi",
    "push rsi",
    ".seh_pushreg rsi",
    ".seh_endprologue",
    "mov rdi, rcx",
    "mov rsi, rdx",
    "mov rcx, r8",
    ".globl larp_hle_memcheck_copy_at",
    "larp_hle_memcheck_copy_at:",
    "rep movsb",
    "xor eax, eax",
    "pop rsi",
    "pop rdi",
    "ret",
    ".globl larp_hle_memcheck_copy_fault",
    "larp_hle_memcheck_copy_fault:",
    "mov eax, 1",
    "pop rsi",
    "pop rdi",
    "ret",
    ".seh_endproc",
);

#[cfg(target_arch = "x86_64")]
unsafe extern "C" {
    /// Copies `len` bytes from `src` to `dst`; 0 if done, 1 if a page faulted.
    fn larp_hle_memcheck_copy(dst: *mut u8, src: *const u8, len: usize) -> u32;
    static larp_hle_memcheck_copy_at: u8;
    static larp_hle_memcheck_copy_fault: u8;
}

/// The vectored handler that watches the copy is registered (once; the
/// answer kept). Without it a fault in the copy would crash: no copy is tried.
fn handler_registered() -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| {
        let done = register_handler();
        if !done {
            tracing::warn!("memcheck: no watched copy (no fault handler); checked reads are refused");
        }
        done
    })
}

#[cfg(target_arch = "x86_64")]
fn register_handler() -> bool {
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, EXCEPTION_IN_PAGE_ERROR, NTSTATUS};
    use windows_sys::Win32::System::Diagnostics::Debug::{
        AddVectoredExceptionHandler, EXCEPTION_CONTINUE_EXECUTION, EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS,
    };
    unsafe extern "system" fn on_fault(info: *mut EXCEPTION_POINTERS) -> i32 {
        // SAFETY: the system passes the exception being dispatched and the faulting thread's context.
        unsafe {
            let code = (*(*info).ExceptionRecord).ExceptionCode;
            if code != EXCEPTION_ACCESS_VIOLATION as NTSTATUS && code != EXCEPTION_IN_PAGE_ERROR as NTSTATUS {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            let context = &mut *(*info).ContextRecord;
            if context.Rip as usize != std::ptr::addr_of!(larp_hle_memcheck_copy_at) as usize {
                return EXCEPTION_CONTINUE_SEARCH;
            }
            context.Rip = std::ptr::addr_of!(larp_hle_memcheck_copy_fault) as u64;
            EXCEPTION_CONTINUE_EXECUTION
        }
    }
    // SAFETY: the handler moves only a thread that faulted on our copy
    // instruction to that routine's failure return.
    !unsafe { AddVectoredExceptionHandler(1, Some(on_fault)) }.is_null()
}

#[cfg(not(target_arch = "x86_64"))]
fn register_handler() -> bool {
    false
}

fn watched_copy(dst: *mut u8, src: *const u8, len: usize) -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: one side is the caller's own buffer of `len` bytes, the
        // other was checked; a fault goes to the failure return.
        unsafe { larp_hle_memcheck_copy(dst, src, len) == 0 }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let _ = (dst, src, len);
        false
    }
}

#[cfg(all(test, target_arch = "x86_64"))]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_DECOMMIT, MEM_RELEASE, MEM_RESERVE, VirtualAlloc, VirtualFree};

    /// Tests that allocate and free pages run one at a time.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn get<T: Plain>(at: usize) -> Option<T> {
        // SAFETY: the tests read only their own buffers and pages.
        unsafe { read(at) }
    }

    #[test]
    fn own_memory_reads() {
        let data = [0x11u8, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
        let at = data.as_ptr() as usize;
        assert_eq!(get::<u32>(at), Some(0x4433_2211));
        assert_eq!(get::<u32>(at + 4), Some(0x8877_6655), "a kept answer");
        assert_eq!(get::<[u16; 2]>(at), Some([0x2211, 0x4433]));
    }

    #[test]
    fn low_and_wrapping_addresses_refused() {
        assert_eq!(get::<u64>(0x10), None);
        assert_eq!(get::<u64>(usize::MAX - 2), None);
        assert_eq!(get::<u64>(1 << 47), None);
    }

    #[test]
    fn a_page_gone_after_the_check_fails_the_read() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a fresh reservation of ours, kept to the end.
        let base = unsafe { VirtualAlloc(std::ptr::null(), 0x20000, MEM_RESERVE, PAGE_READWRITE) } as usize;
        assert_ne!(base, 0);
        assert_eq!(get::<u32>(base), None, "reserved, not committed");
        // SAFETY: inside our reservation.
        assert_eq!(unsafe { VirtualAlloc(base as *const _, 0x1000, MEM_COMMIT, PAGE_READWRITE) } as usize, base);
        assert_eq!(get::<u32>(base), Some(0), "kept");
        // SAFETY: our own page, no reference into it.
        assert_ne!(unsafe { VirtualFree(base as *mut _, 0x1000, MEM_DECOMMIT) }, 0);
        assert_eq!(get::<u32>(base), None, "the kept answer is stale: the copy faults and fails");
        // SAFETY: our own reservation.
        unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
        forget(base);
    }

    #[test]
    fn guard_and_no_access_refused() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for protect in [PAGE_NOACCESS, PAGE_READWRITE | PAGE_GUARD] {
            // SAFETY: a fresh allocation of ours.
            let base = unsafe { VirtualAlloc(std::ptr::null(), 0x1000, MEM_RESERVE | MEM_COMMIT, protect) } as usize;
            assert_ne!(base, 0);
            assert_eq!(get::<u32>(base), None);
            // SAFETY: our own allocation.
            unsafe { VirtualFree(base as *mut _, 0, MEM_RELEASE) };
            forget(base);
        }
    }

    #[test]
    fn overlapping_source_and_buffer_are_refused() {
        let mut data = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let at = data.as_ptr() as usize;
        assert!(!read_bytes_if(true, at, &mut data[1..]));
        assert!(!read_bytes_if(true, at + 1, &mut data[..7]));
        assert_eq!(data, [1, 2, 3, 4, 5, 6, 7, 8]);
    }

    #[test]
    fn no_handler_no_copy() {
        let data = [1u8, 2, 3, 4];
        let mut buf = [0u8; 4];
        assert!(!read_bytes_if(false, data.as_ptr() as usize, &mut buf));
        assert_eq!(buf, [0; 4]);
        assert!(handler_registered());
    }
}
