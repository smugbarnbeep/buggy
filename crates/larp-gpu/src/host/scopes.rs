//! The ExecuteCommandLists calls inside a submission's existing fence groups.
//!
//! A title barrier with `SyncAfter = NONE` ends its texture's use in the
//! `ExecuteCommandLists` call; one with `SyncBefore = NONE` must be its
//! first (Debug Layer ID 1417, seen at device removals on RX 7900 cards).
//! The submission's lists go to the card in more calls where a later list
//! names such a texture again, without a signal between them
//! ([`crate::barriers::scope_cut`]).

use super::{DIRTY_NAMED, DIRTY_SCOPE_NONE, FastMap, HostList, Named, Reuse};

#[derive(Default)]
pub(super) struct Scopes {
    /// A list of the submission has a title barrier with a NONE side: with
    /// none, no list can end a scope, and the lists' names are not read.
    on: bool,
    /// The host copies named in the current scope, each with whether a
    /// barrier left it with `SyncAfter = NONE`.
    named: FastMap<usize, bool>,
    /// Places in the submission's lists where a new call starts, rising.
    cuts: Vec<usize>,
}

impl Scopes {
    /// For a submission of `runs`, emptied.
    pub(super) fn start(&mut self, runs: &[&HostList]) {
        self.on = runs.iter().any(|list| list.has_dirty(DIRTY_SCOPE_NONE));
        self.named.reuse();
        self.cuts.reuse();
    }

    /// A fence group ends: its own `ExecuteCommandLists` call.
    pub(super) fn end(&mut self) {
        self.named.clear();
    }

    /// What `list` names (with uses alone too), if anything.
    fn named(list: &HostList) -> Option<std::sync::MutexGuard<'_, FastMap<usize, Named>>> {
        list.has_dirty(DIRTY_NAMED)
            .then(|| list.named.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Each host copy named, with whether a title barrier of the list on it
    /// has SyncBefore / SyncAfter NONE.
    fn names(
        named: &FastMap<usize, Named>,
    ) -> impl Iterator<Item = (usize, bool, bool)> + Clone + '_ {
        named.iter().map(|(&key, n)| (key, n.none[0], n.none[1]))
    }

    /// Whether `list` would start a new scope here. Its barriers are then
    /// not folded into the maintenance recorded on an earlier list.
    pub(super) fn would_cut(&self, list: &HostList) -> bool {
        self.on
            && Self::named(list).is_some_and(|named| {
                crate::barriers::scope_would_cut(&self.named, Self::names(&named))
            })
    }

    /// `list`'s barriers run in a list of the current scope (folded into
    /// its maintenance): what it names joins the scope.
    pub(super) fn join(&mut self, list: &HostList) {
        if self.on
            && let Some(named) = Self::named(list)
        {
            self.join_names(Self::names(&named));
        }
    }

    fn join_names(&mut self, names: impl IntoIterator<Item = (usize, bool, bool)>) {
        for (copy, _, after) in names {
            *self.named.entry(copy).or_insert(false) |= after;
        }
    }

    /// Title list `list` goes to the submission's lists at `first`.
    pub(super) fn title(&mut self, first: usize, list: &HostList) {
        if self.on
            && let Some(named) = Self::named(list)
        {
            self.title_names(first, Self::names(&named));
        }
    }

    fn title_names(
        &mut self,
        first: usize,
        names: impl IntoIterator<Item = (usize, bool, bool), IntoIter: Clone>,
    ) {
        if crate::barriers::scope_cut(&mut self.named, names) {
            self.cuts.push(first);
        }
    }

    /// The copies back behind the lists read `sources` (each with the NONE
    /// sides of its bracket): whether they need a list, and a call, of
    /// their own ([`Scopes::cut`]). Without the lists' names, any source
    /// taken out of UNDEFINED is cut off.
    pub(super) fn copyback(&mut self, sources: &[(usize, bool, bool)]) -> bool {
        if !self.on {
            return sources.iter().any(|&(_, before, _)| before);
        }
        crate::barriers::scope_cut(&mut self.named, sources.iter().copied())
    }

    /// A new call starts at `at` (the place of the list after the last).
    pub(super) fn cut(&mut self, at: usize) {
        if self.cuts.last() != Some(&at) {
            self.cuts.push(at);
        }
    }

    /// `n` lists go ahead of the submission's (`PreludeSends`); `cut`: they
    /// take title textures through barriers with a NONE side, so the
    /// submission's lists start a call of their own.
    pub(super) fn prepended(&mut self, n: usize, cut: bool) {
        for at in &mut self.cuts {
            *at += n;
        }
        if cut && n > 0 && self.cuts.first() != Some(&n) {
            self.cuts.insert(0, n);
        }
    }

    /// `lists`, the submission's from `base` on, in one call per scope.
    pub(super) fn execute<T>(&self, lists: &[T], base: usize, mut call: impl FnMut(&[T])) {
        let mut from = 0;
        for &cut in &self.cuts {
            let at = cut.saturating_sub(base).min(lists.len());
            if at > from {
                call(&lists[from..at]);
                from = at;
            }
        }
        if from < lists.len() {
            call(&lists[from..]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{GroupAction, plan_group_actions};
    use super::*;

    #[derive(Debug, PartialEq)]
    enum Event {
        Execute(Vec<&'static str>),
        Signal(u64),
    }

    fn on() -> Scopes {
        Scopes {
            on: true,
            ..Scopes::default()
        }
    }

    /// As `Host::send_groups` sends `lists` with fence groups ending at `ends`.
    fn submit(
        scopes: &Scopes,
        lists: &[&'static str],
        ends: &[usize],
    ) -> (Vec<Event>, Vec<u64>, u64) {
        let mut events = Vec::new();
        let mut fence = 40;
        let mut marks = Vec::new();
        let mut start = 0;
        let mut signal = |events: &mut Vec<Event>| {
            fence += 1;
            events.push(Event::Signal(fence));
            fence
        };
        for action in plan_group_actions(ends) {
            match action {
                GroupAction::ExecuteAndSignal(a, b) => {
                    scopes.execute(&lists[a..b], a, |call| {
                        events.push(Event::Execute(call.to_vec()))
                    });
                    marks.push(signal(&mut events));
                    start = b;
                }
                GroupAction::ReusePreviousMark => marks.push(*marks.last().unwrap()),
                GroupAction::SignalEmpty => marks.push(signal(&mut events)),
            }
        }
        scopes.execute(&lists[start..], start, |call| {
            events.push(Event::Execute(call.to_vec()))
        });
        let last = signal(&mut events);
        (events, marks, last)
    }

    #[test]
    fn barriers_cut_a_shader_read_without_a_barrier_before_sync_none() {
        use Event::*;
        let mut scopes = on();
        // Only the keys from HostList::uses; no title barrier in the first list.
        scopes.title_names(0, [(7, false, false)]);
        scopes.title_names(1, [(7, true, false)]);
        assert_eq!(
            submit(&scopes, &["shader read", "from undefined"], &[]),
            (
                vec![
                    Execute(vec!["shader read"]),
                    Execute(vec!["from undefined"]),
                    Signal(41)
                ],
                vec![],
                41
            )
        );
    }

    #[test]
    fn barriers_do_not_split_work_for_an_access_before_a_group_fence() {
        use Event::*;
        let mut scopes = on();
        scopes.title_names(0, [(7, false, false)]);
        scopes.end();
        scopes.title_names(1, [(8, false, false)]);
        scopes.title_names(2, [(7, true, false)]);
        assert_eq!(
            submit(&scopes, &["read", "unrelated", "from undefined"], &[1]),
            (
                vec![
                    Execute(vec!["read"]),
                    Signal(41),
                    Execute(vec!["unrelated", "from undefined"]),
                    Signal(42)
                ],
                vec![41],
                42,
            )
        );
    }

    #[test]
    fn barriers_cut_generated_copyback_after_discard_without_moving_fence_marks() {
        use Event::*;
        let mut lists = vec!["value write", "prelude", "discard"];
        let mut scopes = on();
        scopes.title_names(1, [(7, false, true)]);
        // The copies back go to a list of their own when they cut.
        assert!(scopes.copyback(&[(7, true, true)]));
        scopes.cut(lists.len());
        lists.push("readback");
        // The late value write is marked immediately. Neither the cut before
        // the copy nor its return to UNDEFINED adds a signal of its own.
        assert_eq!(
            submit(&scopes, &lists, &[1]),
            (
                vec![
                    Execute(vec!["value write"]),
                    Signal(41),
                    Execute(vec!["prelude", "discard"]),
                    Execute(vec!["readback"]),
                    Signal(42)
                ],
                vec![41],
                42,
            )
        );
        // Synchronous, untimed: only the fence at the end of the submission.
        assert_eq!(
            submit(&scopes, &lists, &[]),
            (
                vec![
                    Execute(vec!["value write", "prelude", "discard"]),
                    Execute(vec!["readback"]),
                    Signal(41)
                ],
                vec![],
                41,
            )
        );
    }

    #[test]
    fn folded_barriers_join_the_scope_of_the_list_they_are_recorded_on() {
        use Event::*;
        let mut scopes = on();
        scopes.title_names(0, [(7, false, false)]);
        // A barrier-only list discarding 7, folded onto the first list.
        assert!(!crate::barriers::scope_would_cut(
            &scopes.named,
            [(7, false, true)]
        ));
        scopes.join_names([(7, false, true)]);
        // A barrier-only list taking 7 out of UNDEFINED is not folded: it
        // goes as a list of its own, in a new call.
        assert!(crate::barriers::scope_would_cut(
            &scopes.named,
            [(7, true, false)]
        ));
        scopes.title_names(1, [(7, true, false)]);
        assert_eq!(
            submit(&scopes, &["draw and discard", "from undefined"], &[]),
            (
                vec![
                    Execute(vec!["draw and discard"]),
                    Execute(vec!["from undefined"]),
                    Signal(41)
                ],
                vec![],
                41
            )
        );
    }

    #[test]
    fn prepended_helper_lists_shift_the_cuts() {
        use Event::*;
        let mut scopes = on();
        scopes.title_names(0, [(7, false, true)]);
        scopes.title_names(1, [(7, false, false)]);
        scopes.prepended(2, true);
        assert_eq!(scopes.cuts, [2, 3]);
        assert_eq!(
            submit(&scopes, &["objects", "mips", "discard", "read"], &[]),
            (
                vec![
                    Execute(vec!["objects", "mips"]),
                    Execute(vec!["discard"]),
                    Execute(vec!["read"]),
                    Signal(41)
                ],
                vec![],
                41
            )
        );
        let mut scopes = on();
        scopes.prepended(2, false);
        assert!(scopes.cuts.is_empty());
    }

    #[test]
    fn without_a_none_side_in_the_lists_only_a_copy_back_out_of_undefined_is_cut() {
        // No list of the submission had a NONE side (`on` false): their
        // names were not kept.
        let mut scopes = Scopes::default();
        assert!(!scopes.copyback(&[(7, false, false)]));
        assert!(!scopes.copyback(&[(7, false, true)]));
        assert!(scopes.copyback(&[(7, true, false)]));
        assert!(scopes.named.is_empty());
    }
}
