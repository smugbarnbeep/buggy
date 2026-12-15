use std::any::Any;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, TryLockError};

use windows::Win32::Graphics::Direct3D12::{D3D12_RESOURCE_DIMENSION_BUFFER, ID3D12Resource};

// Streaming bursts can touch several thousand descriptors in one drain.
// Allocate the padded locks directly on the heap (256 KiB at most).
const STRIPES: usize = 4096;

#[repr(align(64))]
struct Stripe(Mutex<()>);

pub(crate) struct Striped {
    locks: Box<[Stripe]>,
    keys: Box<[AtomicU64]>,
}

/// The record keys of a host heap. All changes to a slot go through its
/// guard, which also protects the D3D12 descriptor and its registry state.
pub(crate) enum Made {
    Single(Mutex<Vec<u64>>),
    Striped(Box<Striped>),
}

pub(crate) enum MadeSlot<'a> {
    Single(MutexGuard<'a, Vec<u64>>, usize),
    Striped {
        _lock: MutexGuard<'a, ()>,
        key: &'a AtomicU64,
    },
}

impl Made {
    pub(crate) fn new(count: usize) -> Self {
        // Zooming rewrites thousands of texture views while the submission
        // thread drains earlier writes. Serialize by slot, so an unrelated
        // view cannot block the whole heap. Keep the old path for A/B tests.
        static STRIPED: OnceLock<bool> = OnceLock::new();
        let striped = *STRIPED.get_or_init(|| {
            !std::env::var("LARP_VIEW_STRIPES").is_ok_and(|v| matches!(v.trim(), "0" | "off" | "false"))
        });
        Self::with_stripes(count, striped)
    }

    fn with_stripes(count: usize, striped: bool) -> Self {
        if striped {
            Self::Striped(Box::new(Striped {
                locks: (0..count.min(STRIPES)).map(|_| Stripe(Mutex::new(()))).collect(),
                keys: (0..count).map(|_| AtomicU64::new(0)).collect(),
            }))
        } else {
            Self::Single(Mutex::new(vec![0; count]))
        }
    }

    pub(crate) fn lock(&self, index: u32) -> MadeSlot<'_> {
        let index = index as usize;
        match self {
            Self::Single(keys) => MadeSlot::Single(lock(keys), index),
            Self::Striped(table) => MadeSlot::Striped {
                _lock: lock(&table.locks[index % STRIPES].0),
                key: &table.keys[index],
            },
        }
    }

    pub(crate) fn try_lock(&self, index: u32) -> Option<MadeSlot<'_>> {
        let index = index as usize;
        match self {
            Self::Single(keys) => Some(MadeSlot::Single(try_lock(keys)?, index)),
            Self::Striped(table) => Some(MadeSlot::Striped {
                _lock: try_lock(&table.locks[index % STRIPES].0)?,
                key: &table.keys[index],
            }),
        }
    }
}

impl MadeSlot<'_> {
    pub(crate) fn get(&self) -> u64 {
        match self {
            Self::Single(keys, index) => keys[*index],
            Self::Striped { key, .. } => key.load(Relaxed),
        }
    }

    pub(crate) fn set(&mut self, value: u64) {
        match self {
            Self::Single(keys, index) => keys[*index] = value,
            Self::Striped { key, .. } => key.store(value, Relaxed),
        }
    }
}

#[cfg(test)]
mod made_tests {
    use super::{Made, STRIPES};

    #[test]
    fn unrelated_slots_can_progress_without_exposing_a_write_in_flight() {
        let made = Made::with_stripes(STRIPES + 1, true);
        let mut first = made.lock(0);
        first.set(0x1234_5678_9abc_def0);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                assert!(made.try_lock(0).is_none());
                assert!(made.try_lock(STRIPES as u32).is_none());
                made.try_lock(1).expect("independent slot").set(123);
            });
        });
        drop(first);
        made.lock(STRIPES as u32).set(456);
        assert_eq!(made.lock(0).get(), 0x1234_5678_9abc_def0);
        assert_eq!(made.lock(1).get(), 123);
        assert_eq!(made.lock(STRIPES as u32).get(), 456);
    }

    #[test]
    fn single_lock_still_serializes_slots_and_preserves_keys() {
        let made = Made::with_stripes(2, false);
        let mut first = made.lock(0);
        first.set(42);
        std::thread::scope(|scope| {
            scope.spawn(|| assert!(made.try_lock(1).is_none()));
        });
        drop(first);
        assert_eq!(made.lock(0).get(), 42);
        assert_eq!(made.lock(1).get(), 0);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// State shared by the slot locks. A buffer word can contain bits from
/// several stripes, so membership changes are atomic.
pub(crate) struct Mirror {
    strides: Box<[AtomicU32]>,
    buffers: Box<[AtomicU64]>,
}

impl Mirror {
    pub(crate) fn new(words: usize, slots: usize) -> Option<Box<Self>> {
        crate::perf_flags::opt_view_mirror().then(|| {
            Box::new(Self {
                strides: (0..words).map(|_| AtomicU32::new(0)).collect(),
                buffers: (0..slots.div_ceil(64)).map(|_| AtomicU64::new(0)).collect(),
            })
        })
    }

    /// Only the slot's holder writes its word, both here and in the WC mapping.
    pub(crate) fn stride_changes(&self, index: u32, value: u32) -> bool {
        let cached = &self.strides[index as usize];
        if cached.load(Relaxed) == value {
            return false;
        }
        cached.store(value, Relaxed);
        true
    }

    pub(crate) fn is_buffer(&self, index: u32) -> bool {
        self.buffers[index as usize / 64].load(Relaxed) & (1 << (index % 64)) != 0
    }

    pub(crate) fn set_buffer(&self, index: u32, on: bool) {
        let word = &self.buffers[index as usize / 64];
        let bit = 1 << (index % 64);
        if on {
            word.fetch_or(bit, Relaxed);
        } else {
            word.fetch_and(!bit, Relaxed);
        }
    }
}

const MOST_OBJECTS: usize = 16_384;
const MOST_BYTES: u64 = 64 << 20;
const SLICE: usize = 256;

// Owned solely for its `Drop` implementation on the reaper thread.
#[allow(dead_code)]
enum ReapItem {
    Resource(ID3D12Resource),
    Release(Box<dyn Any + Send>),
}

struct Reaped {
    item: ReapItem,
    bytes: u64,
}
// SAFETY: D3D12 resources are free-threaded and `Box<dyn Any + Send>` is `Send`.
// The worker drops these references after their GPU submissions have completed.
unsafe impl Send for Reaped {}

struct Backlog {
    pending: VecDeque<Reaped>,
    objects: usize,
    bytes: u64,
}

impl Backlog {
    const fn new() -> Self {
        Self {
            pending: VecDeque::new(),
            objects: 0,
            bytes: 0,
        }
    }

    /// Admits items that fit within `MOST_OBJECTS` and `MOST_BYTES`, returning
    /// any overflow so the caller can drop it outside the backlog lock.
    fn enqueue(&mut self, items: impl IntoIterator<Item = Reaped>) -> Vec<Reaped> {
        let mut overflow = Vec::new();
        for item in items {
            if self.objects == MOST_OBJECTS || item.bytes > MOST_BYTES.saturating_sub(self.bytes) {
                overflow.push(item);
                continue;
            }
            self.objects += 1;
            self.bytes += item.bytes;
            self.pending.push_back(item);
        }
        overflow
    }

    fn take_slice(&mut self, out: &mut Vec<Reaped>) -> usize {
        let count = self.pending.len().min(SLICE);
        out.extend(self.pending.drain(..count));
        count
    }

    fn finish_slice(&mut self, count: usize, bytes: u64) {
        self.objects -= count;
        self.bytes -= bytes;
    }
}

static BACKLOG: Mutex<Backlog> = Mutex::new(Backlog::new());
static WAKE: Condvar = Condvar::new();

fn last_bytes(resource: &ID3D12Resource) -> u64 {
    if crate::host::references(resource) != 1 {
        return 0;
    }
    // SAFETY: a live resource.
    let desc = unsafe { resource.GetDesc() };
    if desc.Dimension == D3D12_RESOURCE_DIMENSION_BUFFER {
        return desc.Width;
    }
    let texels = desc.Width * u64::from(desc.Height) * u64::from(desc.DepthOrArraySize);
    texels * 4 * if desc.MipLevels > 1 { 4 } else { 3 } / 3
}

fn reaper() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    // SAFETY: sets the priority of this worker only.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    let mut slice = Vec::with_capacity(SLICE);
    loop {
        {
            let mut backlog = lock(&BACKLOG);
            while backlog.pending.is_empty() {
                backlog = WAKE.wait(backlog).unwrap_or_else(|e| e.into_inner());
            }
            backlog.take_slice(&mut slice);
        }
        let count = slice.len();
        let bytes: u64 = slice.iter().map(|r: &Reaped| r.bytes).sum();
        for item in slice.drain(..) {
            drop(item.item);
        }
        crate::host::invalidate_target_views();
        {
            let mut backlog = lock(&BACKLOG);
            backlog.finish_slice(count, bytes);
        }
        std::thread::yield_now();
    }
}

fn start_reaper() -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| {
        std::thread::Builder::new()
            .name("larp-reaper".into())
            .spawn(reaper)
            .inspect_err(
                |e| tracing::warn!(error = %e, "could not start the D3D12 resource reaper"),
            )
            .is_ok()
    })
}

fn enqueue_reaped(items: impl IntoIterator<Item = Reaped>) {
    let mut items = items.into_iter().peekable();
    if items.peek().is_none() {
        return;
    }
    if !start_reaper() {
        items.for_each(drop);
        crate::host::invalidate_target_views();
        return;
    }
    // Single releases are frequent. Avoid allocating a temporary Vec while
    // still building resource descriptions outside the backlog lock.
    let first = items.next().unwrap();
    let single = items.peek().is_none();
    let batch = if single { Vec::new() } else { items.collect() };
    let (wake, overflow) = {
        let mut backlog = lock(&BACKLOG);
        let empty = backlog.pending.is_empty();
        let overflow = backlog.enqueue(std::iter::once(first).chain(batch));
        (empty && !backlog.pending.is_empty(), overflow)
    };
    if wake {
        WAKE.notify_one();
    }
    if !overflow.is_empty() {
        drop(overflow);
        crate::host::invalidate_target_views();
    }
}

/// Drop fence-complete D3D12 resources on the bounded `larp-reaper` worker
/// whenever its backlog has room. A full backlog or unavailable worker falls
/// back to dropping inline here.
pub(crate) fn reap(resources: impl IntoIterator<Item = ID3D12Resource>) {
    enqueue_reaped(resources.into_iter().map(|resource| Reaped {
        bytes: last_bytes(&resource),
        item: ReapItem::Resource(resource),
    }));
}

/// Drop fence-complete release-only objects (upload buffers, shadows, staged
/// view resources, heaps) on the bounded `larp-reaper` worker whenever its
/// backlog has room, falling back to dropping inline here.
pub(crate) fn reap_release(items: impl IntoIterator<Item = (usize, Box<dyn Any + Send>)>) {
    enqueue_reaped(items.into_iter().map(|(bytes, object)| Reaped {
        bytes: bytes as u64,
        item: ReapItem::Release(object),
    }));
}

#[cfg(test)]
mod reaper_tests {
    use std::any::Any;
    use std::sync::mpsc;
    use std::thread::ThreadId;
    use std::time::Duration;

    use super::{Backlog, MOST_BYTES, MOST_OBJECTS, Mirror, ReapItem, Reaped, SLICE, reap_release};

    struct DropThread(Option<mpsc::Sender<(ThreadId, Option<String>)>>);

    impl Drop for DropThread {
        fn drop(&mut self) {
            if let Some(tx) = self.0.take() {
                let current = std::thread::current();
                let _ = tx.send((current.id(), current.name().map(str::to_owned)));
            }
        }
    }

    fn release_item(bytes: u64) -> Reaped {
        Reaped {
            item: ReapItem::Release(Box::new(())),
            bytes,
        }
    }

    #[test]
    fn mirror_uses_perf_flags_default_on() {
        assert_eq!(Mirror::new(4, 64).is_some(), crate::perf_flags::opt_view_mirror());
    }

    #[test]
    fn backlog_enforces_byte_and_object_caps_and_returns_overflow() {
        let mut backlog = Backlog::new();
        let half = MOST_BYTES / 2;
        let overflow = backlog.enqueue([
            release_item(half),
            release_item(half + 1),
            release_item(half),
            release_item(1),
        ]);
        assert_eq!(backlog.objects, 2);
        assert_eq!(backlog.bytes, MOST_BYTES);
        assert_eq!(overflow.len(), 2);

        let mut slice = Vec::new();
        let taken = backlog.take_slice(&mut slice);
        assert_eq!(taken, 2);
        let bytes: u64 = slice.iter().map(|r| r.bytes).sum();
        backlog.finish_slice(taken, bytes);
        assert_eq!(backlog.objects, 0);
        assert_eq!(backlog.bytes, 0);

        let overflow = backlog.enqueue((0..=MOST_OBJECTS).map(|_| release_item(0)));
        assert_eq!(backlog.objects, MOST_OBJECTS);
        assert_eq!(overflow.len(), 1);

        slice.clear();
        assert_eq!(backlog.take_slice(&mut slice), SLICE);
        backlog.finish_slice(SLICE, 0);
        assert_eq!(backlog.objects, MOST_OBJECTS - SLICE);
    }

    #[test]
    fn reap_release_drops_on_background_reaper_thread() {
        let caller = std::thread::current().id();
        let (tx, rx) = mpsc::channel();
        reap_release(std::iter::once((
            1024,
            Box::new(DropThread(Some(tx))) as Box<dyn Any + Send>,
        )));
        let (dropped_on, name) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("larp-reaper did not drop enqueued release item");
        assert_ne!(dropped_on, caller, "expected background drop on larp-reaper");
        assert_eq!(name.as_deref(), Some("larp-reaper"));
    }

    #[test]
    fn reap_release_oversized_item_drops_inline_on_caller_thread() {
        let caller = std::thread::current().id();
        let (tx, rx) = mpsc::channel();
        reap_release(std::iter::once((
            (MOST_BYTES as usize).saturating_add(1),
            Box::new(DropThread(Some(tx))) as Box<dyn Any + Send>,
        )));
        let (dropped_on, _) = rx
            .try_recv()
            .expect("oversized item should drop synchronously on caller thread");
        assert_eq!(dropped_on, caller);
    }
}
