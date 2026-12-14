//! AMD Radeon Anti-Lag 2 (the F10 menu's option, or `LARP_ANTILAG2=1`; off
//! by default): asks the AMD driver (`amdxc64.dll`,
//! `AmdExtD3DCreateInterface`) to start each frame's game tick as late as
//! the card can take the frame, so what the pad does shows sooner.
//!
//! Ported from `eikkapine/jaxe` snapshot `amd` `09023980`, via RedHex
//! `9ef8e0d3`; the place and the frame generation part as ReVIctory has them
//! (`arthur-beelen/ReVIctoryOptimization` `f6278be`), the calls as AMD's
//! MIT-licensed SDK makes them (`GPUOpen-LibrariesAndSDKs/AntiLag2-SDK`,
//! `ffx_antilag2_dx12.h`).
//!
//! The calls, as the SDK's:
//!
//! - `Initialize`: the interface from the host device, then one `APIData_v1`
//!   with the mode off ([`create`]).
//! - `Update`, once per frame just before the input is read ([`mark`]): an
//!   `APIData_v1` with the mode only when it changes, then
//!   `UpdateAntiLagState(nullptr)`, the frame's mark, in which the driver
//!   delays the thread.
//!
//! Where ([`Site`], `LARP_ANTILAG2_AT`): at the start of the title's in-game
//! tick on its update thread ([`tick_start`], from `apps/larp`
//! `hooks::ingame_ticking`), which reads the pads and then updates the game;
//! the place Reflex sleeps ([`crate::reflex`]). The title's submit thread
//! runs the frame a tick or two later, so the start of its frame (the
//! origin wait, [`frame_begins`]) only holds the input back through the
//! title's own pipeline; it is the place for a build without the tick's
//! hook, or with `LARP_ANTILAG2_AT=frame`. Exactly one of the two makes the
//! frame's mark in a run: two would be two frames to the driver. Outside the
//! game (menus, the loading screen) no tick runs and the driver is not
//! called; the last mode it was given stands.
//!
//! (4.6.1 called at the tick too, but gave the mode at every tick and never
//! the frame's mark: against the SDK, which says not to set the state every
//! frame. Tried so on 2026-12-06 it held ticks 25-50 ms each on an RDNA 4
//! card and halved the frame rate, and 4.7 moved to the origin wait.
//! [`line`] logs the delays every five seconds, to tell.)
//!
//! With frame generation (the SDK's "FSR 3 Frame Generation Support"), the
//! driver has to know which of the pictures presented are generated, and
//! where each of the title's frames ends. It runs with AMD's swap chain only
//! ([`crate::fsrfg::proxy`], the launcher's "AMD swap chain" pacing; its
//! default is larp's, so out of the box it is paused with FSR), as
//! ReVIctory does: before each present the frame's end is marked and the
//! swap chain is handed the [`Context`] as private data, by which it tells
//! the driver itself which pictures it generated ([`before_present`]).
//! `LARP_ANTILAG2_FG=0` pauses it there too.
//!
//! Paused, the driver told off once and on again once that stops, while
//! frames are generated any other way: by the layer's own pacing
//! ([`crate::dlssfg`]), by Intel's swap chain (which has XeLL) or by DLSS
//! (NVIDIA's cards only). The layer's pacing once told the driver each
//! picture's type itself (the SDK's `SetFrameGenFrameType`, 2026-12-14):
//! the driver then paced the pictures too, held each Present up to 100 ms
//! and each tick 140-190 ms against the pacer's own steps, and an RX 9070 XT
//! ran at 5-7 frames a second with the CPU and the card idle.
//!
//! - Off by default: nothing is looked for, loaded or called until the
//!   option is asked for ([`set`], from the settings at start or from the
//!   menu while the title runs). The ask reaches the driver at the next
//!   frame's mark; turning it off gives the driver `MODE_OFF` there, once,
//!   and then nothing more (the interface stays, unused).
//! - A silent no-op, logged once, when the AMD driver extension is
//!   unavailable: a card of another make (`amdxc64.dll` not loaded) or a
//!   driver that does not export `AmdExtD3DCreateInterface`/refuses the
//!   interface. A tick or a frame then costs one atomically-loaded flag.
//!
//! Windows only; on other targets the module is empty (its callers ask for
//! it there only).

#![cfg(windows)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Instant;

use windows::core::{GUID, HRESULT, Interface};

/// `IAmdExtAntiLagApi` (`44085fbe-e839-40c5-bf38-0ebc5ab4d0a6`).
const IID_ANTI_LAG: GUID = GUID::from_u128(0x44085fbe_e839_40c5_bf38_0ebc5ab4d0a6);

/// SDK `APIData_v1`: 32 bytes.
#[repr(C)]
struct ApiDataV1 {
    size: u32,
    version: u32,
    /// [`MODE_ON`] or [`MODE_OFF`].
    mode: u32,
    control: *const u8,
    control_len: u32,
    max_fps: u32,
}
const _: () = assert!(std::mem::size_of::<ApiDataV1>() == 32);

/// The SDK's modes (`ffx_antilag2_dx12.h`: 1 on, 2 off).
const MODE_ON: u32 = 1;
const MODE_OFF: u32 = 2;

impl ApiDataV1 {
    fn mode(mode: u32) -> ApiDataV1 {
        ApiDataV1 { size: 32, version: 1, mode, control: std::ptr::null(), control_len: 0, max_fps: 0 }
    }
}

/// `IUnknown` + `Update`.
#[repr(C)]
struct Vtbl {
    _query: usize,
    _add_ref: usize,
    release: unsafe extern "system" fn(this: *mut c_void) -> u32,
    update: unsafe extern "system" fn(this: *mut c_void, data: *mut c_void) -> HRESULT,
}

/// `APIData_v2`: marks in a frame's course, for frame generation.
#[repr(C)]
struct ApiDataV2 {
    size: u32,
    version: u32,
    /// The header's `Flags` bit field, as MSVC lays it out (from bit 0): two
    /// unused bits, then `signalFgFrameType`, `isInterpolatedFrame` (AMD's
    /// swap chain sends those), `signalGetUserInputIdx`, [`END_OF_FRAME`].
    flags: u32,
    frame: u64,
    reserved: [u64; 19],
}
const _: () = assert!(std::mem::size_of::<ApiDataV2>() == 176);

/// `APIData_v2::Flags::signalEndOfFrameIdx`.
const END_OF_FRAME: u32 = 1 << 5;

impl ApiDataV2 {
    /// As the SDK's `SetFrameGenParamsInternal`: frame index 0.
    fn flags(flags: u32) -> ApiDataV2 {
        ApiDataV2 { size: 176, version: 2, flags, frame: 0, reserved: [0; 19] }
    }
}

/// The SDK's `Context`, at one address for the run: AMD's frame generation
/// reads it through the swap chain's private data.
#[repr(C)]
struct Context {
    api: AtomicPtr<c_void>,
    enabled: AtomicBool,
    max_fps: AtomicU32,
}
static CONTEXT: Context =
    Context { api: AtomicPtr::new(std::ptr::null_mut()), enabled: AtomicBool::new(false), max_fps: AtomicU32::new(0) };

/// The private data FSR 3.1.1 and later read (`IID_IFfxAntiLag2Data`).
const IID_FFX_ANTI_LAG2_DATA: GUID = GUID::from_u128(0x5083ae5b_8070_4fca_8ee5_3582dd367d13);

#[repr(C)]
struct FgData {
    context: *const Context,
    enabled: bool,
}
const _: () = assert!(std::mem::size_of::<FgData>() == 16);

struct Api(*mut c_void);
// SAFETY: a driver COM object. The SDK has it called from the game thread
// (`Update`), the render thread (`MarkEndOfFrameRendering`) and AMD's
// presenting thread (`SetFrameGenFrameType`) at once; the changes of mode
// are made with GIVING held.
unsafe impl Send for Api {}
// SAFETY: as above.
unsafe impl Sync for Api {}

impl Api {
    /// `UpdateAntiLagState(data)`: null is the frame's mark.
    fn call(&self, data: *mut c_void) -> HRESULT {
        // SAFETY: live interface returned by AmdExtD3DCreateInterface; first word is its vtable;
        // `data` is null or lives through the call.
        unsafe {
            let vtbl = *(self.0 as *const *const Vtbl);
            ((*vtbl).update)(self.0, data)
        }
    }

    /// The mode (and no frame cap), given when it changes.
    fn update(&self, mode: u32) -> HRESULT {
        let mut data = ApiDataV1::mode(mode);
        self.call((&raw mut data).cast())
    }

    /// The SDK's `MarkEndOfFrameRendering`: the frame's own work is sent.
    fn end_of_frame(&self) -> HRESULT {
        let mut data = ApiDataV2::flags(END_OF_FRAME);
        self.call((&raw mut data).cast())
    }

    /// The frame's mark, once per frame while the mode is on: no state
    /// given. The driver delays the calling thread here.
    fn delay(&self) -> HRESULT {
        self.call(std::ptr::null_mut())
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        // SAFETY: `Api` owns the one reference AmdExtD3DCreateInterface handed
        // out; releasing it once here frees an interface `create()` refused.
        unsafe {
            let vtbl = *(self.0 as *const *const Vtbl);
            ((*vtbl).release)(self.0);
        }
    }
}

/// What the layer's settings ask for: off until they give a value (the
/// file, `LARP_ANTILAG2`, or the F10 menu, through `larp_hle::settings`).
static WANTED: AtomicBool = AtomicBool::new(false);
/// The mode last given to the driver ([`MODE_ON`] or [`MODE_OFF`]),
/// [`NONE`] before the first frame that gave one.
static GIVEN: AtomicU32 = AtomicU32::new(NONE);
/// The ask the driver was last given [`GIVEN`] for: whether the layer was
/// asked for Anti-Lag 2 at that call, which tells a change of the option
/// from one of frame generation in the log.
static ASKED: AtomicBool = AtomicBool::new(false);
/// Frames the driver paced with Anti-Lag 2 on (frame marks given), for the F9 panel.
static PACED: AtomicU64 = AtomicU64::new(0);
/// Since the last [`line`]: frame marks, the microseconds the driver held
/// them and the longest; ends of frames marked for AMD's swap chain; calls
/// the driver refused.
static DELAYS: AtomicU64 = AtomicU64::new(0);
static DELAYED_US: AtomicU64 = AtomicU64::new(0);
static LONGEST_US: AtomicU64 = AtomicU64::new(0);
static ENDS: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);

/// How Anti-Lag 2 stands while it is asked for, for the F9 panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The driver runs it.
    On,
    /// Off while frames are generated in a way it does not run with (the
    /// layer's own pacing, Intel's swap chain, DLSS, or any with
    /// `LARP_ANTILAG2_FG=0`).
    Paused,
    /// The driver gave no Anti-Lag 2 interface (the log says why).
    Unavailable,
    /// Not running yet, with no frame generation (no frame mark since it
    /// was asked for: at the tick, none outside the game).
    Waiting,
}

/// How Anti-Lag 2 stands, for the F9 panel: `None` while it is not asked for; else its
/// [`State`] and the frames it paced. Paused only when frame generation took it off: a
/// driver without the interface or no mark yet is not frame generation's doing (issue 615).
pub fn status() -> Option<(State, u64)> {
    if !WANTED.load(Relaxed) {
        return None;
    }
    // Frame generation from the first frame on never lets the driver hear MODE_ON: it is
    // paused all the same (seen with XeSS 2x on 8 December), so ask frame generation first.
    let state = match (API.get(), GIVEN.load(Relaxed)) {
        (Some(Err(_)), _) => State::Unavailable,
        (_, MODE_ON) => State::On,
        _ if fg_enabled() => State::Paused,
        _ => State::Waiting,
    };
    Some((state, PACED.load(Relaxed)))
}
const NONE: u32 = u32::MAX;
/// Serializes the changes of mode. Never held through the delay: the
/// presenting thread has to go on while the driver holds a frame back.
static GIVING: Mutex<()> = Mutex::new(());

/// Asks for Anti-Lag 2 (`on`) or for it off, from any thread at any time:
/// the settings do this at start and the menu while the title runs. The
/// driver hears it at the next frame's mark; while off, nothing is loaded.
pub fn set(on: bool) {
    WANTED.store(on, Relaxed);
}

pub(crate) fn should_run(wanted: bool, fg_enabled: bool) -> bool {
    wanted && !fg_enabled
}

fn wanted() -> bool {
    WANTED.load(Relaxed)
}

/// Where the frame's mark is made: one place for the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    /// The start of the title's in-game tick, on its update thread, before
    /// the tick reads the pads.
    Tick,
    /// The start of the title's frame on its submit thread (the origin
    /// wait, [`crate::frame`]).
    Frame,
}

impl Site {
    fn name(self) -> &'static str {
        match self {
            Site::Tick => "at the game tick",
            Site::Frame => "at the frame's start",
        }
    }
}

/// The title's in-game tick is hooked: [`tick_start`] is called from it.
static TICK_HOOKED: AtomicBool = AtomicBool::new(false);

/// The app placed the hook on the title's in-game tick (`apps/larp`
/// `hooks::reflex`), before the title runs: the frame's mark is made there.
pub fn tick_hooked() {
    TICK_HOOKED.store(true, Relaxed);
}

/// The place `LARP_ANTILAG2_AT` (`asked`) and the hooks allow: `frame` the
/// frame's start; else the tick where it is hooked, the frame's start where
/// it is not.
fn choose_site(asked: Option<&str>, hooked: bool) -> Site {
    match asked.map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("frame") => Site::Frame,
        _ if hooked => Site::Tick,
        _ => Site::Frame,
    }
}

/// Where the frame's mark is made in this run; first asked once Anti-Lag 2
/// is, after the hooks were placed.
fn site() -> Site {
    static SITE: OnceLock<Site> = OnceLock::new();
    *SITE.get_or_init(|| {
        let asked = std::env::var("LARP_ANTILAG2_AT").ok();
        let hooked = TICK_HOOKED.load(Relaxed);
        let site = choose_site(asked.as_deref(), hooked);
        if !hooked && asked.as_deref().is_some_and(|v| v.trim().eq_ignore_ascii_case("tick")) {
            tracing::warn!("Anti-Lag 2: LARP_ANTILAG2_AT=tick, but this build's game tick is not hooked; at the frame's start");
        }
        site
    })
}

/// Whether Anti-Lag 2 keeps running while AMD's swap chain generates FSR's
/// frames (the default), or steps aside then (`LARP_ANTILAG2_FG=0`).
fn with_fg() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_ANTILAG2_FG").map_or(true, |v| v.trim() != "0"))
}

/// Whether FSR's frames are generated and shown by AMD's swap chain now.
fn fsr_by_amd() -> bool {
    crate::fsrfg::proxy()
        && crate::dlssfg::generated_each() != 0
        && crate::dlssfg::running() == Some(crate::dlssfg::Generator::Fsr)
}

/// Whether frames are being generated in a way Anti-Lag 2 does not run
/// with: by the layer's own pacing, by Intel's swap chain, by DLSS, or by
/// any with `LARP_ANTILAG2_FG=0`. Not FSR's by AMD's swap chain, which tells
/// the driver which pictures are generated.
fn fg_enabled() -> bool {
    pauses(crate::dlssfg::generated_each() != 0, fsr_by_amd(), crate::xefg::presents(), with_fg())
}

fn pauses(generating: bool, by_amd: bool, intel: bool, with_fg: bool) -> bool {
    intel || (generating && !(with_fg && by_amd))
}

/// The driver's interface, or why there is none; looked for at the first
/// frame that asks for it, and never while the option is off.
static API: OnceLock<Result<Api, String>> = OnceLock::new();

/// The driver's interface: `make` allows the first call to create it.
fn api(make: bool) -> Option<&'static Api> {
    let loaded = if make {
        API.get_or_init(|| {
            let made = crate::host::host()
                .map(|h| h.device.clone())
                .ok_or_else(|| "no host device".to_owned())
                .and_then(|device| create(&device));
            match &made {
                Ok(_) => tracing::info!("Anti-Lag 2 active: the driver's delay {}", site().name()),
                Err(why) => tracing::info!("Anti-Lag 2 requested but unavailable: {why}"),
            }
            made
        })
    } else {
        API.get()?
    };
    loaded.as_ref().ok()
}

/// The SDK's `Initialize`: the interface, then the mode off until the first
/// frame's mark gives it on.
fn create(device: &windows::Win32::Graphics::Direct3D12::ID3D12Device) -> Result<Api, String> {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    use windows::core::s;
    type Create = unsafe extern "system" fn(
        outer: *mut c_void,
        riid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT;
    // SAFETY: queries already-loaded AMD D3D12 user-mode driver DLL.
    let module = unsafe { GetModuleHandleA(s!("amdxc64.dll")) }
        .map_err(|_| "amdxc64.dll not loaded".to_owned())?;
    // SAFETY: resolves documented AMD extension factory export.
    let proc = unsafe { GetProcAddress(module, s!("AmdExtD3DCreateInterface")) }
        .ok_or_else(|| "driver does not export AmdExtD3DCreateInterface".to_owned())?;
    // SAFETY: matches AMD Anti-Lag 2 SDK factory signature.
    let create_fn: Create = unsafe { std::mem::transmute(proc) };
    let mut out = std::ptr::null_mut();
    // SAFETY: host D3D12 device passed as outer IUnknown; out is local stack storage.
    let hr = unsafe { create_fn(device.as_raw(), &IID_ANTI_LAG, &mut out) };
    if hr.is_err() || out.is_null() {
        return Err(format!("driver returned no IAmdExtAntiLagApi ({hr:?})"));
    }
    let api = Api(out);
    let hr = api.update(MODE_OFF);
    if hr.is_err() {
        return Err(format!("driver refused Anti-Lag 2 initialization ({hr:?})"));
    }
    Ok(api)
}

/// The start of a game tick, on the title's update thread, before the tick
/// reads the pads (`apps/larp` `hooks::ingame_ticking`): the frame's mark
/// where the tick is the [`Site`]. Cheap when the option is off.
pub fn tick_start() {
    if !wanted() && GIVEN.load(Relaxed) != MODE_ON {
        return;
    }
    if site() == Site::Tick {
        mark();
    }
}

/// A frame of the title begins (the origin wait, on its submit thread): the
/// frame's mark where the frame's start is the [`Site`] (no tick hook for
/// this build, or `LARP_ANTILAG2_AT=frame`). Cheap when the option is off.
pub(crate) fn frame_begins() {
    if !wanted() && GIVEN.load(Relaxed) != MODE_ON {
        return;
    }
    if site() == Site::Frame {
        mark();
    }
}

/// The SDK's `Update`, at the [`Site`]: the mode when it changes (on while
/// no frames are generated in a way it does not run with, told off once
/// when they are or the option goes off), then the frame's mark, in which
/// the driver may hold the thread back.
fn mark() {
    let wanted = wanted();
    // Off, and the driver is not on (never told, or already told off):
    // nothing to load or take back. This is all a mark costs without the
    // option, before and after it was ever on.
    if !wanted && GIVEN.load(Relaxed) != MODE_ON {
        return;
    }
    let run = should_run(wanted, fg_enabled());
    let one = GIVING.lock().unwrap_or_else(PoisonError::into_inner);
    let given = GIVEN.load(Relaxed);
    if !run && given != MODE_ON {
        return;
    }
    // Only a frame that runs Anti-Lag 2 may create the interface (made with
    // the mode off, given on just below).
    let Some(api) = api(run) else {
        return;
    };
    let mode = if run { MODE_ON } else { MODE_OFF };
    if given != mode {
        let hr = api.update(mode);
        if hr.is_err() {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!(?hr, run, "Anti-Lag 2: the driver refused the mode (said once)"));
            return;
        }
        if given != NONE {
            if wanted != ASKED.load(Relaxed) {
                tracing::info!(on = run, "Anti-Lag 2 {}", if run { "on" } else { "off" });
            } else {
                tracing::info!(on = run, "Anti-Lag 2: frame generation {}", if run { "stopped, on again" } else { "started, off" });
            }
        }
        ASKED.store(wanted, Relaxed);
        GIVEN.store(mode, Relaxed);
    }
    drop(one);
    if run {
        let _zone = larp_tracy::zone!("Anti-Lag 2: the driver's delay");
        let before = Instant::now();
        let hr = api.delay();
        let us = before.elapsed().as_micros() as u64;
        if hr.is_ok() {
            PACED.fetch_add(1, Relaxed);
            DELAYS.fetch_add(1, Relaxed);
            DELAYED_US.fetch_add(us, Relaxed);
            LONGEST_US.fetch_max(us, Relaxed);
            // The driver's low latency sleep: Reflex's slot (never both on one card).
            crate::host::note_hitch_us(crate::host::HITCH_REFLEX, us);
        } else {
            refused(hr, "the frame's mark");
        }
    }
}

/// A call the driver refused: counted, and logged once.
fn refused(hr: HRESULT, what: &str) {
    REFUSED.fetch_add(1, Relaxed);
    static SAID: std::sync::Once = std::sync::Once::new();
    SAID.call_once(|| tracing::warn!(?hr, "Anti-Lag 2: the driver refused {what} (said once; counted)"));
}

/// Before each present of the title's picture on `swap_chain`, once its work
/// is sent: while AMD's swap chain generates and Anti-Lag 2 is on, the swap
/// chain is handed the context, by which it tells the driver which pictures
/// it generated, and the driver hears that the frame's own rendering ends
/// here. Told once when that stops.
pub(crate) fn before_present(swap_chain: &windows::Win32::Graphics::Dxgi::IDXGISwapChain3) {
    /// The swap chain was last told that Anti-Lag 2 is on.
    static TOLD: AtomicBool = AtomicBool::new(false);
    let api = API.get().and_then(|a| a.as_ref().ok());
    let on = api.is_some() && GIVEN.load(Relaxed) == MODE_ON && fsr_by_amd();
    if !on && !TOLD.load(Relaxed) {
        return;
    }
    if let Some(api) = api {
        CONTEXT.api.store(api.0, Relaxed);
        CONTEXT.enabled.store(on, Relaxed);
        if on {
            let hr = api.end_of_frame();
            if hr.is_err() {
                refused(hr, "a frame's end of rendering");
            } else {
                ENDS.fetch_add(1, Relaxed);
            }
        }
    }
    let data = FgData { context: &raw const CONTEXT, enabled: on };
    // SAFETY: the swap chain copies the 16 bytes; the context is static.
    let told = unsafe {
        swap_chain.SetPrivateData(&IID_FFX_ANTI_LAG2_DATA, std::mem::size_of::<FgData>() as u32, (&raw const data).cast())
    };
    if let Err(e) = &told {
        static SAID: std::sync::Once = std::sync::Once::new();
        SAID.call_once(|| tracing::warn!(error = %e, "Anti-Lag 2: AMD's swap chain did not take the context (said once)"));
    } else if TOLD.swap(on, Relaxed) != on {
        tracing::info!(on, "Anti-Lag 2: with FSR frame generation through AMD's swap chain");
    }
}

/// The log's line of what was counted since the last (every five seconds,
/// with the frame-rate line), while the driver has the mode on or had it
/// since the last: the frame marks and how long the driver held them, and,
/// with AMD's swap chain, the frames' ends marked.
pub(crate) fn line() {
    let delays = DELAYS.swap(0, Relaxed);
    let delayed = DELAYED_US.swap(0, Relaxed);
    let longest = LONGEST_US.swap(0, Relaxed);
    let ends = ENDS.swap(0, Relaxed);
    let refused = REFUSED.swap(0, Relaxed);
    if delays == 0 && GIVEN.load(Relaxed) != MODE_ON {
        return;
    }
    let with = if fsr_by_amd() {
        "with FSR frame generation through AMD's swap chain"
    } else if crate::dlssfg::generated_each() != 0 || crate::xefg::presents() {
        "paused while frames are generated"
    } else {
        "without frame generation"
    };
    tracing::info!(
        "Anti-Lag 2 since the last line ({}, {with}): {delays} frame marks, the driver held them {:.2} ms on average, the longest {:.1} ms; frames' ends marked {ends}; calls refused {refused}",
        site().name(),
        delayed as f64 / 1e3 / delays.max(1) as f64,
        longest as f64 / 1e3,
    );
}

/// How Anti-Lag 2 stands, for the F10 menu: empty with nothing to say.
pub fn menu_status() -> String {
    if !wanted() {
        return String::new();
    }
    let next = match site() {
        Site::Tick => "Taken at the next game tick (none run in menus or loading screens).",
        Site::Frame => "Taken at the next frame.",
    };
    match API.get() {
        Some(Err(why)) => format!("Not there: {why}."),
        _ if fg_enabled() => {
            if crate::xefg::presents() {
                "Paused while XeSS frame generation runs (it has Intel's XeLL).".to_owned()
            } else if !with_fg() {
                "Paused while frames are generated (LARP_ANTILAG2_FG=0).".to_owned()
            } else if crate::dlssfg::running() == Some(crate::dlssfg::Generator::Fsr) {
                "Paused while larp paces FSR frame generation: it runs with the AMD swap chain (launcher: Maintenance, Frame generation pacing).".to_owned()
            } else {
                "Paused while DLSS frame generation runs.".to_owned()
            }
        }
        Some(Ok(_)) if GIVEN.load(Relaxed) == MODE_ON => {
            let fg = if fsr_by_amd() { ", with FSR frame generation" } else { "" };
            format!("On {}{fg}: each frame starts as late as the card allows.", site().name())
        }
        _ => next.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{ApiDataV2, Context, END_OF_FRAME, Site, choose_site, pauses, set, should_run, wanted};

    #[test]
    fn antilag2_starts_off_is_asked_and_yields_to_framegen() {
        // Off until the settings ask; asking loads nothing.
        assert!(!wanted());
        set(true);
        assert!(wanted());
        set(false);
        assert!(!wanted());

        assert!(!should_run(false, false));
        assert!(!should_run(false, true));
        assert!(should_run(true, false));
        assert!(!should_run(true, true));
    }

    #[test]
    fn only_amds_swap_chain_generates_beside_it_unless_told_not_to() {
        // (generating, by AMD's swap chain, Intel's swap chain, LARP_ANTILAG2_FG not 0)
        assert!(!pauses(false, false, false, true));
        assert!(!pauses(true, true, false, true), "FSR through AMD's swap chain");
        assert!(pauses(true, false, false, true), "the layer's own pacing, or DLSS");
        assert!(pauses(false, false, true, true), "Intel's swap chain");
        // LARP_ANTILAG2_FG=0: paused while any frames are generated, on without.
        assert!(pauses(true, true, false, false));
        assert!(!pauses(false, false, false, false));
        assert!(pauses(false, false, true, false));
    }

    #[test]
    fn the_tick_where_hooked_unless_the_frame_is_asked_for() {
        assert_eq!(choose_site(None, true), Site::Tick);
        assert_eq!(choose_site(None, false), Site::Frame);
        assert_eq!(choose_site(Some("tick"), true), Site::Tick);
        assert_eq!(choose_site(Some("tick"), false), Site::Frame);
        assert_eq!(choose_site(Some(" Frame "), true), Site::Frame);
        assert_eq!(choose_site(Some("frame"), false), Site::Frame);
        assert_eq!(choose_site(Some(""), true), Site::Tick);
    }

    #[test]
    fn the_context_and_signals_are_the_sdks() {
        assert_eq!(std::mem::offset_of!(Context, enabled), 8);
        assert_eq!(std::mem::offset_of!(Context, max_fps), 12);
        assert_eq!(size_of::<Context>(), 16);
        assert_eq!(std::mem::offset_of!(ApiDataV2, flags), 8);
        assert_eq!(std::mem::offset_of!(ApiDataV2, frame), 16);
        assert_eq!(std::mem::offset_of!(ApiDataV2, reserved), 24);
        // MSVC's bit field from bit 0: unused0, unused1, signalFgFrameType,
        // isInterpolatedFrame, signalGetUserInputIdx, signalEndOfFrameIdx.
        assert_eq!(END_OF_FRAME, 0b10_0000);
        let d = ApiDataV2::flags(END_OF_FRAME);
        assert_eq!((d.size, d.version, d.flags, d.frame), (176, 2, 0b10_0000, 0));
    }
}
