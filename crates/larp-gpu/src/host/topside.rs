//! `LARP_RT_TOPS_ASYNC=1`: the title's top-level structure builds run on the
//! compute queue, beside the draws that follow them, not on the graphics queue.
//!
//! On an RX 7900 XTX the five top levels of a frame are a chain of small
//! dispatches with a full barrier between each two: 0.21 to 0.23 ms in which
//! the card runs next to nothing. Nothing traces them for milliseconds.
//!
//! **What a build left for the compute queue reads and writes.** The
//! instances as a pass of ours wrote them (on the graphics queue, where the
//! title's call stands, from the title's memory), the bottom levels, a scratch
//! buffer of ours, its result. No memory of the title's that another pass may
//! write: that is why bottom levels stay on the graphics queue (they read
//! vertices the title's skinning writes, in memory it uses again, and with its
//! own compute queues off it puts no fence there).
//!
//! **Order.** The builds are kept with the host list they were called on
//! ([`Tops`]) and placed at its submission ([`super::Host::submit`]):
//! - the list itself traces, builds or copies a structure behind the call:
//!   recorded into it there ([`super::HostList::tops_in_place`]);
//! - a later list of the same submission does, or the submission is waited
//!   for, or runs a list twice: a graphics list of ours right behind the
//!   list, in the same call;
//! - else the compute queue, behind the graphics queue's fence value of the
//!   submission. Every later submission with a list that traces, builds or
//!   copies (`HostList::touches_rt`) goes behind the builds, on
//!   whichever queue ([`super::Host::behind_tops`]).
//!
//! They are no flight ([`super::Late`]): nothing of theirs goes back to title
//! memory, and a flight of the compute queue's would have every send of the
//! layer's to the graphics queue wait for it ([`super::Host::graphics_send`],
//! as what a title's compute list reads is not all known. What these read is).
//! That wait, at the next submission, would leave nothing running beside them.
//! So they keep what they use themselves until their fence is reached.

use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::{Host, HostList, fail};
use crate::queues::{COMPUTE, GRAPHICS};
/// `LARP_RT_TOPS_ASYNC=1`, where the compute queue is one and submissions are
/// sent ahead (the compute queue waits for the graphics queue's fence).
/// the graphics queue's fence, which must be signalled by then).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !std::env::var("LARP_RT_TOPS_ASYNC").is_ok_and(|v| v.trim() == "1") {
            return false;
        }
        let on = super::late() && crate::queues::async_compute();
        tracing::info!(on, "host ray tracing: top-level builds on the compute queue (LARP_RT_TOPS_ASYNC)");
        on
    })
}

/// The top-level builds of one call, and what they use.
pub(crate) struct Tops {
    /// Each with where its compacted size goes (0: not asked for).
    pub(crate) builds: Vec<(D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC, u64)>,
    /// Results, instances, scratch, compacted sizes.
    #[allow(dead_code)] // kept alive only
    pub(crate) buffers: Vec<ID3D12Resource>,
    /// What the results lie in and what they name (`crate::rt`).
    #[allow(dead_code)]
    pub(crate) held: Vec<Box<dyn Any + Send>>,
}

// SAFETY: a top level's inputs are card addresses, no pointers; D3D12 objects
// are free-threaded.
unsafe impl Send for Tops {}
// SAFETY: as above; `held` is only dropped.
unsafe impl Sync for Tops {}

/// An allocator and a list of ours, and whether they are the compute queue's.
struct Pair {
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    compute: bool,
}

/// A recorded, closed list of builds and what it uses.
pub(super) struct Recorded {
    pair: Pair,
    tops: Vec<Arc<Tops>>,
}

/// [`Recorded`] on a queue, until `fence` reaches `value`.
struct Sent {
    fence: ID3D12Fence,
    value: u64,
    recorded: Recorded,
}

struct Side {
    /// Signalled on the compute queue behind each list of builds sent there.
    fence: ID3D12Fence,
    value: u64,
    /// Per host queue, the value it was last told to wait for.
    waited: [u64; 2],
    sent: Vec<Sent>,
    spare: Vec<Pair>,
}

// SAFETY: D3D12 objects are free-threaded; lists are recorded under the
// submission lock only.
unsafe impl Send for Side {}

/// Under the submission lock ([`Host::submit`]).
static SIDE: Mutex<Option<Side>> = Mutex::new(None);

fn side() -> std::sync::MutexGuard<'static, Option<Side>> {
    SIDE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Since the last line: builds on the compute queue, in a graphics list behind
/// theirs, in their own list; waits put on a queue for them, waits not needed
/// (they had run).
static COUNTS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
const ASIDE: usize = 0;
const BEHIND: usize = 1;
const IN_PLACE: usize = 2;
const WAITS: usize = 3;
const DONE: usize = 4;

fn add(what: usize, n: usize) {
    COUNTS[what].fetch_add(n as u64, Relaxed);
}

fn builds(tops: &[Arc<Tops>]) -> usize {
    tops.iter().map(|t| t.builds.len()).sum()
}

fn barrier() -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_UAV, ..Default::default() }
}

/// The builds of `tops` into the open `list`: those of one call overlap (their
/// results and scratch are apart, `crate::rt`), those of two do not. `alone`:
/// nothing else of the queue's is to be ordered against them but by a fence.
fn record(list: &ID3D12GraphicsCommandList, tops: &[Arc<Tops>], alone: bool) -> windows::core::Result<()> {
    let list: ID3D12GraphicsCommandList4 = list.cast()?;
    // SAFETY: an open list; what the builds use lives while the list may run.
    unsafe {
        for (i, call) in tops.iter().enumerate() {
            if i > 0 || !alone {
                list.ResourceBarrier(&[barrier()]);
            }
            for (desc, size) in &call.builds {
                let info = (*size != 0).then_some(D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_DESC {
                    DestBuffer: *size,
                    InfoType: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO_COMPACTED_SIZE,
                });
                list.BuildRaytracingAccelerationStructure(desc, info.as_ref().map(std::slice::from_ref));
            }
        }
        if !alone {
            list.ResourceBarrier(&[barrier()]);
        }
    }
    Ok(())
}

impl HostList {
    /// Keeps `tops` for the list's submission.
    pub(crate) fn leave_tops(&self, tops: Tops) {
        self.tops.lock().unwrap_or_else(|e| e.into_inner()).push(Arc::new(tops));
        self.has_tops.store(true, Relaxed);
    }

    /// Before the open list traces, builds or copies a structure: the builds
    /// left for its submission go here.
    #[inline]
    pub(crate) fn tops_in_place(&self) {
        if !self.has_tops.swap(false, Relaxed) {
            return;
        }
        let tops = std::mem::take(&mut *self.tops.lock().unwrap_or_else(|e| e.into_inner()));
        if let Err(e) = record(&self.list, &tops, false) {
            fail(format_args!("top-level builds could not be recorded ({e})"));
        }
        add(IN_PLACE, builds(&tops));
        self.hold(Box::new(tops));
    }

    /// As the list is reset: nothing is left for a submission.
    pub(super) fn tops_clear(&self) {
        if self.has_tops.swap(false, Relaxed) {
            self.tops.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }

    /// The builds left for the list's submission (kept: the list may be
    /// submitted again before its reset).
    pub(super) fn tops_left(&self) -> Option<Vec<Arc<Tops>>> {
        self.has_tops
            .load(Relaxed)
            .then(|| self.tops.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    /// Whether the list has bound a structure to trace.
    pub(crate) fn traces(&self) -> bool {
        self.rt_read.load(Relaxed)
    }

    /// Whether the list reads or writes structures or copies of positions.
    pub(super) fn touches_rt(&self) -> bool {
        self.rt_read.load(Relaxed) || self.rt_write.load(Relaxed)
    }
}

impl Host {
    /// `tops` in a closed list of ours for the compute queue or the graphics
    /// queue.
    fn record_tops(&self, tops: Vec<Arc<Tops>>, compute: bool) -> windows::core::Result<Recorded> {
        let spare = side().as_mut().and_then(|s| {
            let i = s.spare.iter().position(|p| p.compute == compute)?;
            Some(s.spare.swap_remove(i))
        });
        // SAFETY: plain creations; the pair's last list has run.
        unsafe {
            let pair = match spare {
                Some(pair) => {
                    pair.allocator.Reset()?;
                    pair
                }
                None => {
                    let kind = if compute { D3D12_COMMAND_LIST_TYPE_COMPUTE } else { D3D12_COMMAND_LIST_TYPE_DIRECT };
                    let allocator: ID3D12CommandAllocator = self.device.CreateCommandAllocator(kind)?;
                    let list: ID3D12GraphicsCommandList = self.device.CreateCommandList(0, kind, &allocator, None)?;
                    list.Close()?;
                    Pair { allocator, list, compute }
                }
            };
            pair.list.Reset(&pair.allocator, None)?;
            record(&pair.list, &tops, compute)?;
            pair.list.Close()?;
            Ok(Recorded { pair, tops })
        }
    }

    /// The builds `list`, just put in `lists`, left for its submission: kept in
    /// `recorded` for [`Host::send_tops`], those for the compute queue where
    /// none of `later`, the submission's lists behind it, touches a structure;
    /// else (`None`, or where that list could not be made) behind it in `lists`.
    pub(super) fn place_tops(
        &self,
        list: &HostList,
        later: Option<&[&HostList]>,
        lists: &mut Vec<Option<ID3D12CommandList>>,
        recorded: &mut Vec<Recorded>,
    ) {
        let Some(tops) = list.tops_left() else { return };
        if later.is_some_and(|later| !later.iter().any(|r| r.touches_rt())) {
            match self.record_tops(tops.clone(), true) {
                Ok(made) => return recorded.push(made),
                Err(e) => {
                    static SAID: std::sync::Once = std::sync::Once::new();
                    SAID.call_once(|| {
                        tracing::warn!(error = %e, "host ray tracing: no compute list for top-level builds; on the graphics queue (said once)");
                    });
                }
            }
        }
        let made = self
            .record_tops(tops, false)
            .and_then(|made| Ok((made.pair.list.cast::<ID3D12CommandList>()?, made)));
        match made {
            Ok((native, made)) => {
                lists.push(Some(native));
                recorded.push(made);
            }
            Err(e) => fail(format_args!("top-level builds could not be recorded ({e})")),
        }
    }

    /// Behind a submission's lists, the last of them behind `value` of the
    /// graphics queue's fence: the builds for the compute queue go to it,
    /// behind that value.
    pub(super) fn send_tops(&self, recorded: Vec<Recorded>, value: u64) {
        if recorded.is_empty() {
            return;
        }
        let mut side = side();
        let side = match &mut *side {
            Some(side) => side,
            empty => {
                // SAFETY: a plain creation.
                match unsafe { self.device.CreateFence::<ID3D12Fence>(0, D3D12_FENCE_FLAG_NONE) } {
                    Ok(fence) => empty.insert(Side { fence, value: 0, waited: [0; 2], sent: Vec::new(), spare: Vec::new() }),
                    Err(e) => fail(format_args!("top-level builds have no fence ({e})")),
                }
            }
        };
        for recorded in recorded {
            let n = builds(&recorded.tops);
            if !recorded.pair.compute {
                add(BEHIND, n);
                side.sent.push(Sent { fence: self.fences[GRAPHICS].clone(), value, recorded });
                continue;
            }
            add(ASIDE, n);
            side.value += 1;
            let queue = &self.queues[COMPUTE];
            // SAFETY: our queue, a closed list of its type, fences of ours; the
            // graphics queue's signal of `value` is on it already.
            let sent = unsafe {
                queue
                    .Wait(&self.fences[GRAPHICS], value)
                    .and_then(|()| recorded.pair.list.cast::<ID3D12CommandList>())
                    .and_then(|list| {
                        crate::paging::execute(queue, &[Some(list)]);
                        queue.Signal(&side.fence, side.value)
                    })
            };
            if let Err(e) = sent {
                fail(format_args!("top-level builds could not be sent to the compute queue ({e})"));
            }
            side.sent.push(Sent { fence: side.fence.clone(), value: side.value, recorded });
        }
    }

    /// Before the lists `runs` go to host queue `queue`: behind the builds on
    /// the compute queue, if one of them traces, builds or copies a structure.
    /// What builds that have run used goes.
    pub(super) fn behind_tops(&self, queue: usize, runs: &[&HostList]) {
        if !on() {
            return;
        }
        let mut gone = Vec::new();
        {
            let mut side = side();
            let Some(side) = side.as_mut() else { return };
            let mut i = 0;
            while i < side.sent.len() {
                // SAFETY: a plain query.
                if unsafe { side.sent[i].fence.GetCompletedValue() } < side.sent[i].value {
                    i += 1;
                    continue;
                }
                let Recorded { pair, tops } = side.sent.swap_remove(i).recorded;
                side.spare.push(pair);
                gone.push(tops);
            }
            if side.value > side.waited[queue] && runs.iter().any(|r| r.touches_rt()) {
                side.waited[queue] = side.value;
                // SAFETY: a plain query; our queue, and a value whose signal is
                // on the compute queue.
                if unsafe { side.fence.GetCompletedValue() } >= side.value {
                    add(DONE, 1);
                } else if let Err(e) = unsafe { self.queues[queue].Wait(&side.fence, side.value) } {
                    fail(format_args!("a host queue could not be told to wait for top-level builds ({e})"));
                } else {
                    add(WAITS, 1);
                    crate::cardzones::behind(queue, crate::cardzones::WAIT_OTHER);
                }
            }
        }
        // (not under the submission lock: a structure's memory takes locks of its own)
        if !gone.is_empty() {
            super::retire(gone);
        }
        report();
    }
}

/// The counts, every 10 s.
fn report() {
    static LAST: Mutex<Option<(std::time::Instant, u64)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let (now, frame) = (std::time::Instant::now(), crate::frame::current());
    let (at, from) = *last.get_or_insert((now, frame));
    if now.duration_since(at).as_secs() < 10 {
        return;
    }
    *last = Some((now, frame));
    let per = |what: usize| COUNTS[what].swap(0, Relaxed) as f64 / frame.saturating_sub(from).max(1) as f64;
    tracing::info!(
        "host ray tracing: top-level builds (LARP_RT_TOPS_ASYNC) per frame: {:.2} on the compute queue, {:.2} on the graphics \
         queue behind their list, {:.2} in their list; waits for them put on a queue {:.2}, not needed {:.2}",
        per(ASIDE),
        per(BEHIND),
        per(IN_PLACE),
        per(WAITS),
        per(DONE),
    );
}
