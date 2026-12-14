//! Opt-in look-ahead for a 16 GiB AMD card. Title PSO descriptions are usually
//! ordered in material groups. Use actual past draw keys as anchors. Never
//! treat a prediction as a draw or change any driver, disk or shader identity.
//! This flat scratch array is temporary and uses one byte per cached recipe.
use super::{created::Listed, make};
use std::collections::HashSet;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

pub(super) const BASE: u8 = 1;
pub(super) const QUAD: u8 = 2;
const MESH: u8 = 4;
const SEEN: u8 = 8;
const MASK_SEEN: u8 = 16;
const DEPTH: u8 = 32;
const MAX_EXTRA: usize = 2048;
const MAX_MASKS: usize = 384;
const MAX_ROWS: usize = 250_000;

pub(super) fn enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_X3D_PIPELINES").is_ok_and(|v| v.trim() == "1"))
}

fn sufficient(amd: bool, vram: u64, budget: Option<[u64; 4]>, ram_ok: bool) -> bool {
    amd && vram >= 15 << 30
        && ram_ok
        && budget.is_some_and(|[limit, used, ..]| limit.saturating_sub(used) >= 4 << 30)
}

pub(super) struct Plan(Vec<u8>);

impl Plan {
    pub(super) fn new(count: usize, hold_drawn: bool) -> Self {
        let eligible = enabled()
            && hold_drawn
            && count <= MAX_ROWS
            && crate::host::host().is_some_and(|h| {
                sufficient(
                    h.is_amd(),
                    h.adapter_memory(),
                    h.video_memory(),
                    crate::host::host_ram_ok(),
                )
            });
        if enabled() {
            tracing::info!(eligible, count, "X3D: startup look-ahead");
        }
        Self(if eligible { vec![0; count] } else { Vec::new() })
    }

    pub(super) fn observe(
        &mut self,
        i: usize,
        record: &Listed,
        key: &str,
        history: &HashSet<String>,
    ) {
        let Some(slot) = self.0.get_mut(i) else {
            return;
        };
        if !record.shaders.iter().any(|(s, _)| *s == "mesh") {
            return;
        }
        let mut flags = MESH;
        if !record.shaders.iter().any(|(s, _)| *s == "pixel") {
            flags |= DEPTH;
        }
        if history.contains(key) {
            flags |= SEEN;
        }
        if history.contains(&make::quad_key(key)) {
            flags |= MASK_SEEN;
        }
        *slot = flags;
    }

    pub(super) fn selected(&self, i: usize, bit: u8) -> bool {
        self.0.get(i).is_some_and(|f| f & bit != 0)
    }

    pub(super) fn finish(&mut self) {
        if self.0.is_empty() {
            return;
        }
        let (base, masks) = choose(&mut self.0, MAX_EXTRA, MAX_MASKS);
        tracing::info!(
            base,
            masks,
            planner_bytes = self.0.len(),
            "X3D: additional candidates before the existing target-set filter"
        );
    }
}

// Use four short linear sweeps instead of pointer-heavy secondary hash tables.
// Prefer the counterpart of a seen mask, immediate neighbours and
// masked variants of nearby prior draws. Never use newly selected items as anchors.
fn choose(rows: &mut [u8], limit: usize, mask_limit: usize) -> (usize, usize) {
    let (mut base, mut masks) = (0, 0);
    for f in rows.iter_mut().filter(|f| **f & MESH != 0) {
        if *f & (SEEN | MASK_SEEN) == MASK_SEEN && base < limit {
            *f |= BASE;
            base += 1;
        }
    }
    for radius in 1usize..=3 {
        for i in 0..rows.len() {
            let f = rows[i];
            if f & MESH == 0 {
                continue;
            }
            let window = &rows[i.saturating_sub(radius)..(i + radius + 1).min(rows.len())];
            let anchors = window
                .iter()
                .filter(|e| **e & (SEEN | MASK_SEEN) != 0)
                .count();
            if base < limit && f & (SEEN | BASE) == 0 && anchors != 0 {
                rows[i] |= BASE;
                base += 1;
            }
            // Only request a masked variant which would already have been
            // queued, with an actual base draw and another nearby draw.
            if masks < mask_limit && f & (SEEN | QUAD | DEPTH | MASK_SEEN) == SEEN && anchors > 1 {
                rows[i] |= QUAD;
                masks += 1;
            }
        }
    }
    (base, masks)
}

// Count once per requested pipeline. No per-draw mutation on a warm PSO.
static PINNED: AtomicU64 = AtomicU64::new(0);
static USED: AtomicU64 = AtomicU64::new(0);
static READY: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);

pub(super) fn selected() {
    PINNED.fetch_add(1, Relaxed);
}
pub(super) fn requested(pin: bool, ready: bool) {
    if pin {
        USED.fetch_add(1, Relaxed);
        if ready {
            READY.fetch_add(1, Relaxed);
        }
    }
    if !ready {
        MISSES.fetch_add(1, Relaxed);
    }
}
pub(super) fn line() {
    if enabled() {
        tracing::info!(
            requested = PINNED.load(Relaxed),
            drawn = USED.load(Relaxed),
            ready = READY.load(Relaxed),
            first_misses = MISSES.load(Relaxed),
            "X3D: cumulative extra pipeline use and all first-use misses"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_and_not_recursive() {
        let mut r = [MESH; 40];
        r[8] |= SEEN;
        assert_eq!(choose(&mut r, 100, 100), (6, 0));
        assert_eq!(r[4] & BASE, 0);
        assert_eq!(r[8] & BASE, 0);
        assert_eq!(r[12] & BASE, 0);
        let mut r = [MESH, MESH | SEEN, MESH | SEEN, MESH, MESH];
        assert_eq!(choose(&mut r, 1, 1), (1, 1));
    }
    #[test]
    fn only_mesh_and_never_repeat_history() {
        let mut r = [
            0,
            MESH | MASK_SEEN,
            MESH | SEEN | MASK_SEEN,
            MESH | SEEN | DEPTH,
            0,
        ];
        assert_eq!(choose(&mut r, 10, 10), (1, 0));
        assert_eq!(r[1] & BASE, BASE);
        assert_eq!(r[0] | r[4], 0);
        assert_eq!(choose(&mut [], 1, 1), (0, 0));
        assert_eq!(choose(&mut [MESH; 20], 20, 20), (0, 0));
    }
    #[test]
    fn no_extra_memory_for_low_headroom_or_unavailable_budget() {
        let yes = Some([15 << 30, 2 << 30, 0, 0]);
        assert!(sufficient(true, 16 << 30, yes, true));
        assert!(!sufficient(false, 16 << 30, yes, true));
        assert!(!sufficient(true, 8 << 30, yes, true));
        assert!(!sufficient(true, 16 << 30, None, true));
        assert!(!sufficient(true, 16 << 30, yes, false));
        assert!(!sufficient(true, 16 << 30, Some([4, 8, 0, 0]), true));
    }
}
