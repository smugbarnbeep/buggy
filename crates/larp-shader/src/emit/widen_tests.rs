//! The wave-wide retry ([`super::widen`]) of SCC of a mask operation joined with a scalar test
//! behind a per-lane skip (`lower.rs`: "SCC of a mask operation ... joined with a scalar
//! test"), in thread groups of one console wave and of several, with and without a group
//! barrier in the skipped region, the group-barrier guard (`LARP_WIDE_BARRIER_GUARD`,
//! [`super::wide_barrier_guard`]) off and on.

use super::{HostShader, ShaderError};
use crate::native::{ComputeIo, HwStage, NativeProgram, ResourceType, RootParam, RootType, StageIo, UsedResource};
use crate::{io, ir, resource, structure};

const S_ENDPGM: u32 = 0xBF81_0000;
const S_BARRIER: u32 = 0xBF8A_0000;
const VCC_LO: u32 = 106;
const EXEC_LO: u32 = 126;

/// SOP1 `s_mov_b32 sdst, src0`.
const fn s_mov_b32(sdst: u32, src0: u32) -> u32 {
    0xBE80_0000 | sdst << 16 | 0x03 << 8 | src0
}

/// SMEM `s_load_dwordx4 s[dst:dst+3], s[base:base+1], 0`.
const fn s_load_dwordx4(dst: u32, base: u32) -> [u32; 2] {
    [0x3D << 26 | 0x02 << 18 | dst << 6 | (base >> 1), 125 << 25]
}

/// The per-lane skip around a mask operation whose SCC ("some lane is left") is read after the
/// join, as the compiler writes it: `v_cmp_eq_u32 vcc, 0, v0` (lane 0), `s_and_saveexec` into
/// `s[20..]` (its SCC, no lane, is what the skip brings), `s_cbranch_execz` over the region,
/// in the region `s_and` of VCC and EXEC into `s[22..]` (its SCC: some lane), then
/// `s_cselect_b32 s23, 1, 0` after the join, EXEC restored, and `v0 = s23`. `barrier`: an
/// `s_barrier` in the region after the `s_and`.
fn scc_after_skip(wave64: bool, barrier: bool) -> Vec<u32> {
    let (saveexec, and, or) = if wave64 { (0x24, 0x0F, 0x11) } else { (0x3C, 0x0E, 0x10) };
    let mut body = vec![
        // v_cmp_eq_u32 vcc, 0, v0
        0x7C00_0000 | 0xC2 << 17 | 128,
        // s_and_saveexec s20, vcc
        0xBE80_0000 | 20 << 16 | saveexec << 8 | VCC_LO,
        // s_cbranch_execz over the region
        0xBF80_0000 | 8 << 16 | (1 + u32::from(barrier)),
        // s_and s22, vcc, exec
        0x8000_0000 | and << 23 | 22 << 16 | EXEC_LO << 8 | VCC_LO,
    ];
    if barrier {
        body.push(S_BARRIER);
    }
    body.extend([
        // s_cselect_b32 s23, 1, 0
        0x8000_0000 | 0x0A << 23 | 23 << 16 | 128 << 8 | 129,
        // s_or exec, exec, s20
        0x8000_0000 | or << 23 | EXEC_LO << 16 | 20 << 8 | EXEC_LO,
        // v_mov_b32 v0, s23
        0x7E00_0000 | 0x001 << 9 | 23,
    ]);
    body
}

/// A loop that shrinks EXEC on each backedge around [`scc_after_skip`], with a barrier in its
/// header (`barrier_in_header`) or after its exit.
fn scc_in_loop(wave64: bool, barrier_in_header: bool) -> Vec<u32> {
    let mov = if wave64 { 0x04 } else { 0x03 };
    let and = if wave64 { 0x0F } else { 0x0E };
    let inner = scc_after_skip(wave64, false);
    // save the original EXEC in s[24..]
    let mut body = vec![0xBE80_0000 | 24 << 16 | mov << 8 | EXEC_LO];
    let header = body.len();
    if barrier_in_header {
        body.push(S_BARRIER);
    }
    // s_cbranch_execz to the exit, past the inner skip, the EXEC update and the backedge
    body.push(0xBF88_0000 | (inner.len() as u32 + 3));
    body.extend(inner);
    body.extend([
        // v_cmp_eq_u32 vcc, 1, v0; s_and exec, vcc, exec
        0x7C00_0000 | 0xC2 << 17 | 129,
        0x8000_0000 | and << 23 | EXEC_LO << 16 | EXEC_LO << 8 | VCC_LO,
    ]);
    // s_branch back to the header
    let backedge = header as i32 - (body.len() as i32 + 1);
    body.push(0xBF82_0000 | u32::from(backedge as u16));
    // the original EXEC again after the loop
    body.push(0xBE80_0000 | EXEC_LO << 16 | mov << 8 | 24);
    if !barrier_in_header {
        body.push(S_BARRIER);
    }
    body
}

/// A program and its earlier stages ([`fixture`]).
struct Built {
    native: NativeProgram,
    p: ir::Program,
    st: structure::Structured,
    res: resource::Resources,
    io: io::Io,
}

fn container() -> crate::dxbc::Container<'static> {
    crate::dxbc::Container { digest: [0; 16], version: (0, 0), size: 0, parts: Vec::new(), raw: &[] }
}

/// Runs `f` with the host's waves of 32 lanes (`host_wave32`) or of 64, and the group-barrier
/// guard on or off, on this thread.
fn with_host<T>(host_wave32: bool, guard: bool, f: impl FnOnce() -> T) -> T {
    struct Restore(Option<bool>, Option<bool>);
    impl Drop for Restore {
        fn drop(&mut self) {
            super::lower::TEST_HOST_WAVE32.set(self.0);
            super::TEST_WIDE_BARRIER_GUARD.set(self.1);
        }
    }
    let _restore = Restore(
        super::lower::TEST_HOST_WAVE32.replace(Some(host_wave32)),
        super::TEST_WIDE_BARRIER_GUARD.replace(Some(guard)),
    );
    f()
}

/// A console compute program in a group of `threads` (a wave64 one with `wave64`) with a raw
/// buffer view in its table (`s4`, `s0..s3` root constants): `s[8:11]` holds the view, then
/// `body` runs and every lane stores `v0` at byte 0.
fn fixture(body: &[u32], threads: u32, wave64: bool) -> Built {
    let mut words = vec![s_mov_b32(5, 0x80)];
    words.extend_from_slice(&s_load_dwordx4(8, 4));
    words.extend_from_slice(body);
    // buffer_store_dword v0, off, s[8:11], 0
    words.extend([0x38 << 26 | 0x1C << 18, 0x80 << 24 | (8 >> 2) << 16]);
    words.push(S_ENDPGM);
    let native = NativeProgram {
        stage: HwStage::Cs,
        wave64,
        vgprs: 8,
        layout: vec![
            RootParam { root: RootType::Constants, table_offset_dwords: 0, sgprs: 4, base_register: 0, user_data: 0, slot: 0 },
            RootParam { root: RootType::Table, table_offset_dwords: 0, sgprs: 1, base_register: 0, user_data: 4, slot: 1 },
        ],
        used: vec![UsedResource {
            kind: ResourceType::Uav,
            root: RootType::Table,
            table_offset_dwords: 0,
            lower_bound: 0,
            stride: 0,
            dwords: 4,
            user_data: 4,
            slot: 1,
        }],
        io: StageIo::Cs(ComputeIo { rsrc2: 5 << 1, threads: [threads, 1, 1] }),
        code: words.iter().flat_map(|w| w.to_le_bytes()).collect(),
    };
    let p = ir::build(&native.code, native.wave64, native.vgprs).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    let res = resource::track(&p, &native.layout, native.stage, Some(&st)).expect("resource::track");
    let io = io::raise(&p, &native).expect("io::raise");
    Built { native, p, st, res, io }
}

fn validated(shader: HostShader) -> HostShader {
    if let Ok(mut v) = super::validator::Validator::load(super::validator::Validator::default_path().as_deref()) {
        let mut copy = shader.dxil.clone();
        v.validate(&mut copy).expect("DXIL validation failed");
    }
    shader
}

/// [`fixture`] translated as [`super::emit`] does, its retries included.
fn emitted(body: &[u32], threads: u32, wave64: bool) -> Result<HostShader, ShaderError> {
    let b = fixture(body, threads, wave64);
    super::WIDENED.set(0);
    super::emit(&container(), &b.native, &b.p, &b.st, &b.io, &b.res).map(validated)
}

/// [`fixture`] through [`super::widen`] alone (no branch wide at first).
fn widened(body: &[u32], threads: u32, wave64: bool) -> Result<HostShader, ShaderError> {
    let b = fixture(body, threads, wave64);
    super::WIDENED.set(0);
    super::widen(&container(), &b.native, &b.p, false).map(|(shader, _)| validated(shader))
}

/// [`fixture`] through [`super::widen_after`] as the `LANE_MASK` retry of `emit_forms` calls
/// it: with the first lowering's error and the branches around what it needed wide from the
/// first round on.
fn widened_after(body: &[u32], threads: u32, wave64: bool) -> Result<HostShader, ShaderError> {
    let b = fixture(body, threads, wave64);
    let c = container();
    super::lower::take_needs();
    let first = super::emit_program(&c, &b.native, &b.p, &b.st, &b.io, &b.res);
    let error = match first {
        Err(e @ ShaderError::Unsupported { what, .. }) if what == super::lower::LANE_MASK => e,
        other => panic!("expected LANE_MASK from the first lowering, got {:?}", other.map(|_| "translated")),
    };
    super::WIDENED.set(0);
    super::widen_after(&c, &b.native, &b.p, false, Some((&b.st, &b.res, error))).map(|(shader, _)| validated(shader))
}

type Translate = fn(&[u32], u32, bool) -> Result<HostShader, ShaderError>;

/// The ways into the widening the tests take.
const ENTRIES: [(&str, Translate); 3] = [("emit", emitted), ("widen", widened), ("widen_after", widened_after)];

/// The branches [`super::widen_after`] takes wide in its first round when the `LANE_MASK`
/// retry calls it.
fn first_wide(b: &Built) -> std::collections::HashSet<usize> {
    super::lower::take_needs();
    let first = super::emit_program(&container(), &b.native, &b.p, &b.st, &b.io, &b.res);
    assert!(matches!(&first, Err(ShaderError::Unsupported { what, .. }) if *what == super::lower::LANE_MASK));
    let needs = super::lower::take_needs();
    super::lower::branches_around_of(&b.p, &b.st, &b.res, &needs).unwrap_or_default().into_iter().collect()
}

/// The console groups of several waves the tests use: 64 and 128 threads of wave32 programs,
/// 128 of wave64 ones (the second arm of [`super::widen_after`] takes no wave64 program in a
/// group of several waves on a host of 32-lane waves).
fn several_waves(host_wave32: bool) -> impl Iterator<Item = (u32, bool)> {
    [(64, false), (128, false), (128, true)].into_iter().filter(move |&(_, wave64)| !(host_wave32 && wave64))
}

/// The test program is the case the retry is for: SCC of a mask operation
/// ([`structure::Structured::scc_some`]) joined behind the per-lane skip.
#[test]
fn the_test_program_joins_an_scc_of_a_mask_operation() {
    let body = scc_after_skip(false, false);
    let p = {
        let mut words = vec![s_mov_b32(5, 0x80)];
        words.extend_from_slice(&s_load_dwordx4(8, 4));
        words.extend_from_slice(&body);
        words.push(S_ENDPGM);
        words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>()
    };
    let p = ir::build(&p, false, 8).expect("ir::build");
    let st = structure::structure(&p).expect("structure");
    assert!(!st.scc_some.is_empty(), "no SCC of a mask operation in the test program");
}

/// In a group of one console wave the retry takes the skip wave-wide and the program
/// translates, a barrier in the region or not (the whole group is the wave, which enters or
/// does not): the guard on or off.
#[test]
fn an_scc_join_in_a_group_of_one_wave_is_taken_wave_wide() {
    for host_wave32 in [false, true] {
        for guard in [false, true] {
            with_host(host_wave32, guard, || {
                for (threads, wave64) in [(32, false), (64, true)] {
                    for barrier in [false, true] {
                        let body = scc_after_skip(wave64, barrier);
                        for (entry, translate) in ENTRIES {
                            let r = translate(&body, threads, wave64);
                            let at = format!("host_wave32 {host_wave32}, guard {guard}, {entry}, {threads} threads, wave64 {wave64}, barrier {barrier}");
                            assert!(r.is_ok(), "{at}: {:?}", r.err());
                            assert_eq!(super::WIDENED.get(), 1, "{at}");
                        }
                    }
                }
            });
        }
    }
}

/// In a group of several console waves without a barrier in the region each wave takes the
/// skip on its own, as on the console: still taken wave-wide, as before, the guard on or off.
#[test]
fn an_scc_join_in_a_group_of_several_waves_without_a_barrier_is_taken_wave_wide() {
    for host_wave32 in [false, true] {
        for guard in [false, true] {
            with_host(host_wave32, guard, || {
                for (threads, wave64) in several_waves(host_wave32) {
                    for (entry, translate) in ENTRIES {
                        let r = translate(&scc_after_skip(wave64, false), threads, wave64);
                        let at = format!("host_wave32 {host_wave32}, guard {guard}, {entry}, {threads} threads, wave64 {wave64}");
                        assert!(r.is_ok(), "{at}: {:?}", r.err());
                        assert_eq!(super::WIDENED.get(), 1, "{at}");
                    }
                }
            });
        }
    }
}

/// A barrier after the join, outside the region, in a group of several console waves: every
/// wave reaches it whichever way it went, so the skip is still taken wave-wide, the guard on
/// or off.
#[test]
fn an_scc_join_before_a_group_barrier_in_several_waves_is_taken_wave_wide() {
    for host_wave32 in [false, true] {
        for guard in [false, true] {
            with_host(host_wave32, guard, || {
                for (threads, wave64) in several_waves(host_wave32) {
                    let mut body = scc_after_skip(wave64, false);
                    body.push(S_BARRIER);
                    for (entry, translate) in ENTRIES {
                        let r = translate(&body, threads, wave64);
                        let at = format!("host_wave32 {host_wave32}, guard {guard}, {entry}, {threads} threads, wave64 {wave64}");
                        assert!(r.is_ok(), "{at}: {:?}", r.err());
                        assert_eq!(super::WIDENED.get(), 1, "{at}");
                    }
                }
            });
        }
    }
}

/// The guard changes nothing it does not refuse: where it takes a branch wave-wide, the DXIL is
/// the same byte for byte as without it.
#[test]
fn the_guard_leaves_every_translation_it_does_not_refuse_as_it_was() {
    for host_wave32 in [false, true] {
        let mut bodies: Vec<(Vec<u32>, u32, bool)> = Vec::new();
        for (threads, wave64) in [(32, false), (64, true)] {
            for barrier in [false, true] {
                bodies.push((scc_after_skip(wave64, barrier), threads, wave64));
            }
        }
        for (threads, wave64) in several_waves(host_wave32) {
            bodies.push((scc_after_skip(wave64, false), threads, wave64));
            let mut after = scc_after_skip(wave64, false);
            after.push(S_BARRIER);
            bodies.push((after, threads, wave64));
            bodies.push((scc_in_loop(wave64, false), threads, wave64));
        }
        for (body, threads, wave64) in &bodies {
            let off = with_host(host_wave32, false, || emitted(body, *threads, *wave64)).expect("translated without the guard");
            let on = with_host(host_wave32, true, || emitted(body, *threads, *wave64)).expect("translated with the guard");
            assert!(off.dxil == on.dxil, "host_wave32 {host_wave32}, {threads} threads, wave64 {wave64}");
        }
    }
}

/// With an `s_barrier` in the region, in a group of several console waves, and the guard off
/// (the default): taken wave-wide as before the guard, so that no program's translation
/// changes unless it is asked for. A wave with no lane in the region skips the barrier the
/// other waves of its group wait at.
#[test]
fn an_scc_join_around_a_group_barrier_in_several_waves_is_widened_without_the_guard() {
    for host_wave32 in [false, true] {
        with_host(host_wave32, false, || {
            for (threads, wave64) in several_waves(host_wave32) {
                for (entry, translate) in ENTRIES {
                    let r = translate(&scc_after_skip(wave64, true), threads, wave64);
                    let at = format!("host_wave32 {host_wave32}, {entry}, {threads} threads, wave64 {wave64}");
                    assert!(r.is_ok(), "{at}: {:?}", r.err());
                    assert_eq!(super::WIDENED.get(), 1, "{at}");
                }
            }
        });
    }
}

/// With an `s_barrier` in the region, in a group of several console waves, and the guard on:
/// a wave with no lane in the region would not reach the barrier the others wait at. Not taken
/// wave-wide ([`super::widen`] and [`super::widen_after`] stop with
/// [`super::BARRIER_IN_WIDE`]); the per-lane form cannot read the SCC either, so the program is
/// refused, not translated into a group barrier only some waves reach. Through `emit` also a
/// wave64 program on a host of 32-lane waves, as `translate` retries a program a host of
/// 64-lane waves refuses (`lower::with_forced_wave32`).
#[test]
fn an_scc_join_around_a_group_barrier_in_several_waves_is_refused_not_widened() {
    for host_wave32 in [false, true] {
        with_host(host_wave32, true, || {
            for (threads, wave64) in [(64, false), (128, false), (128, true)] {
                let body = scc_after_skip(wave64, true);
                for (entry, translate) in ENTRIES {
                    if entry != "emit" && host_wave32 && wave64 {
                        continue;
                    }
                    let r = translate(&body, threads, wave64);
                    let at = format!("host_wave32 {host_wave32}, {entry}, {threads} threads, wave64 {wave64}");
                    assert_eq!(super::WIDENED.get(), 0, "{at}");
                    match r {
                        Err(ShaderError::Unsupported { offset: 0, what }) if entry != "emit" => {
                            assert_eq!(what, super::BARRIER_IN_WIDE_WHAT, "{at}");
                        }
                        Err(ShaderError::Unsupported { .. }) if entry == "emit" => {}
                        other => panic!("{at}: {:?}", other.map(|_| "translated")),
                    }
                }
            }
        });
    }
}

/// A barrier in the header of a loop whose branch is taken wave-wide, in a group of several
/// console waves: a wave that leaves the loop sooner does not come back to the barrier the
/// others wait at. Refused with the guard; a barrier after the loop, or a group of one wave,
/// is not.
#[test]
fn a_group_barrier_in_a_widened_loop_header_is_refused_in_several_waves() {
    for host_wave32 in [false, true] {
        with_host(host_wave32, true, || {
            for (wave_threads, wave64) in [(32, false), (64, true)] {
                if host_wave32 && wave64 {
                    continue;
                }
                let threads = wave_threads * 2;
                let body = scc_in_loop(wave64, true);
                let b = fixture(&body, threads, wave64);
                let header = b
                    .p
                    .blocks
                    .iter()
                    .position(|blk| blk.insts.iter().any(|i| i.name() == "s_barrier"))
                    .expect("the barrier's block");
                let wide = first_wide(&b);
                assert!(wide.contains(&header), "the loop header is taken wave-wide");
                assert!(super::barrier_in_wide(&b.p, &b.st, &wide), "the backedge brings waves back to the barrier");
                for (entry, translate) in ENTRIES {
                    let r = translate(&body, threads, wave64);
                    let at = format!("host_wave32 {host_wave32}, {entry}, {threads} threads, wave64 {wave64}");
                    assert_eq!(super::WIDENED.get(), 0, "{at}");
                    assert!(
                        matches!(&r, Err(ShaderError::Unsupported { what, .. }) if entry == "emit" || *what == super::BARRIER_IN_WIDE_WHAT),
                        "{at}: {:?}",
                        r.map(|_| "translated"),
                    );
                }
                let after = scc_in_loop(wave64, false);
                for (body, threads) in [(&body, wave_threads), (&after, threads)] {
                    for (entry, translate) in ENTRIES {
                        let r = translate(body, threads, wave64);
                        let at = format!("host_wave32 {host_wave32}, {entry}, {threads} threads, wave64 {wave64}");
                        assert!(r.is_ok(), "{at}: {:?}", r.err());
                        assert!(super::WIDENED.get() >= 1, "{at}");
                    }
                }
            }
        });
    }
}

/// A block number past the program in `wide` is no barrier; a structure with an indirect exit
/// counts as a barrier in every region.
#[test]
fn barrier_in_wide_fails_closed_on_an_indirect_exit_and_passes_over_a_block_it_does_not_have() {
    let mut b = fixture(&scc_in_loop(false, true), 64, false);
    let mut wide = std::collections::HashSet::new();
    wide.insert(b.p.blocks.len() + 99);
    assert!(!super::barrier_in_wide(&b.p, &b.st, &wide));
    if let Some(exit) = b.st.exits.first_mut() {
        *exit = structure::LaneExit::Indirect;
    }
    wide.clear();
    wide.insert(0);
    assert!(super::barrier_in_wide(&b.p, &b.st, &wide));
}

/// A loop whose header `d` (with the barrier) branches to a body or to `q`, the body goes on to
/// `q`, and `q` back to `d` or out: `q` post-dominates `d`, so it is not in `d`'s region, yet it
/// brings waves back to the barrier. Without the backedge `d` runs once in every wave.
#[test]
fn barrier_in_wide_follows_a_backedge_through_a_post_dominator() {
    let base = fixture(&scc_in_loop(false, true), 64, false);
    let barrier = |blk: &ir::Block| blk.insts.iter().any(|i| i.name() == "s_barrier");
    let with = base.p.blocks.iter().find(|blk| barrier(blk)).expect("a block with the barrier").clone();
    let without = base.p.blocks.iter().find(|blk| !barrier(blk)).expect("a block without").clone();
    let mut p = base.p.clone();
    p.blocks = vec![with, without.clone(), without.clone(), without];
    let when = base
        .st
        .exits
        .iter()
        .find_map(|e| match e {
            structure::LaneExit::Branch { when, .. } => Some(*when),
            _ => None,
        })
        .expect("a branch condition");
    let mut st = base.st.clone();
    st.exits = vec![
        structure::LaneExit::Branch { when, taken: 1, not_taken: 2 },
        structure::LaneExit::Jump(2),
        structure::LaneExit::Branch { when, taken: 0, not_taken: 3 },
        structure::LaneExit::End,
    ];
    let regions = super::lower::branch_regions(&st, true).expect("regions");
    let (_, region) = regions.iter().find(|(b, _)| *b == 0).expect("the region of block 0");
    assert!(!region[2], "q post-dominates d: not in its region");
    let wide: std::collections::HashSet<usize> = [0].into_iter().collect();
    assert!(super::barrier_in_wide(&p, &st, &wide), "q branches back to the barrier");
    st.exits[2] = structure::LaneExit::Jump(3);
    assert!(!super::barrier_in_wide(&p, &st, &wide), "without the backedge the barrier runs once");
}
