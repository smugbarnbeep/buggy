//! Whether the title is on a pause menu, the map or a front-end screen with a
//! player in the world, for `larp_gpu::pager`'s loan past a lowered stream
//! budget (build 1.0.2.1; RVAs from the preferred base `0x140000000`).
//!
//! With the stream budget lowered (`stream_budget`, or on cards under 10 GiB
//! a third of the card), the map and pause menu could stay on a blue screen
//! that never finished loading (larp-amd issue 376): the title stops evicting
//! the world there, and with the pool full the map's resources were refused.
//! While this probe says "paused" the pager lends up to 384 MiB past the
//! lowered budget, never past the title's own (`pager::Locked::refuses`).
//!
//! The probe first came with commit 730235c0, in `mousehook::install`; the
//! 4.7 rewrite of `mousehook.rs` (5414ec2a) dropped it, and nothing has
//! registered it since. It is here on its own so that it does not hang on a
//! mouse hook: it is registered for every player of the known build, pad
//! only too. The checks and their order are 730235c0's (`mousehook`'s
//! `menu_or_paused_cause` before 5414ec2a, ported from Darner); the RVAs are
//! the same as `mousehook`'s, `EXTRA_PAUSE` and `UI_MODAL_MGR` from the
//! `mousehook.rs` before 5414ec2a.

use std::sync::atomic::{AtomicUsize, Ordering};

use crate::mousehook::{hud_comp_visible, hud_table, ptr_ok};

/// The build these RVAs are of.
const BUILD: &str = "b99f876b74d4a77f03af5f878223b27bd647b5c35a79d5decd9f716504239e93";

const UI_FRONTEND_ACTIVE: usize = 0x0984_8c01;
const USER_PAUSE: usize = 0x0abb_e2e0;
const MENU_PAUSE: usize = 0x0abb_e2e1;
const SYS_PAUSE: usize = 0x0744_6278;
const EXTRA_PAUSE: usize = 0x0745_3ed0;
const UI_MODAL_MGR: usize = 0x09e2_4df8;
const LOCAL_PLAYER: usize = 0x0ab5_6e38;

const HUD_QUICK_SELECT: u32 = 0x2c79_0e9c; // joaat("hud_quick_select"): weapon / equipment / radio wheel
const HUD_PAUSE_MENU: u32 = 0x01c4_6ad2; // joaat("pause_menu")
const HUD_SHOP_MENU: u32 = 0x4ce0_2008; // joaat("shop_menu")

/// The image, once it is known to be [`BUILD`] (0: no probe).
static BASE: AtomicUsize = AtomicUsize::new(0);

/// The title's pause flags and whether it has a player, read first.
#[derive(Clone, Copy, Debug, Default)]
struct Flags {
    frontend: bool,
    user_pause: bool,
    menu_pause: bool,
    sys_pause: bool,
    player: bool,
}

/// The HUD's menus and weapon wheel, read only when the flags did not decide.
#[derive(Clone, Copy, Debug, Default)]
struct Hud {
    pause_menu: bool,
    shop_menu: bool,
    quick_select: bool,
}

/// The extra pause and a modal screen, read only when the HUD did not decide.
#[derive(Clone, Copy, Debug, Default)]
struct Rest {
    extra_pause: bool,
    modal: bool,
}

/// The first check that says the title is on a menu or paused, or `None`.
/// 730235c0's order, and as there a later stage is only read when the earlier
/// ones did not decide: the HUD table and the modal manager are not walked on
/// a front-end screen, a pause or a load (while they may be built or torn
/// down). The weapon wheel means in the world, before the extra pause and a
/// modal are looked at.
fn cause(f: Flags, hud: impl FnOnce() -> Hud, rest: impl FnOnce() -> Rest) -> Option<&'static str> {
    if f.frontend {
        return Some("frontend");
    }
    if f.user_pause {
        return Some("user_pause");
    }
    if f.menu_pause {
        return Some("menu_pause");
    }
    if f.sys_pause {
        return Some("sys_pause");
    }
    if !f.player {
        return Some("no_local_player");
    }
    let h = hud();
    if h.pause_menu {
        return Some("hud_pause_menu");
    }
    if h.shop_menu {
        return Some("hud_shop_menu");
    }
    if h.quick_select {
        return None;
    }
    let r = rest();
    if r.extra_pause {
        return Some("extra_pause");
    }
    if r.modal {
        return Some("modal");
    }
    None
}

/// Whether the pager may lend for `cause`: a menu, the map or a front-end
/// screen, not a load before there is a player.
fn lends(cause: Option<&str>) -> bool {
    matches!(cause, Some(c) if c != "no_local_player")
}

/// Whether the image (`blake3_hex`) is the one these RVAs are of.
fn known_build(blake3_hex: &str) -> bool {
    blake3_hex.eq_ignore_ascii_case(BUILD)
}

/// Asks the title's globals ([`cause`]).
///
/// # Safety
/// `base` is the mapped title image of [`BUILD`].
unsafe fn cause_at(base: usize) -> Option<&'static str> {
    // SAFETY: the caller's promise: the RVAs lie in the image's `.data`; the
    // HUD table and the modal manager are checked before they are read through.
    unsafe {
        let byte = |rva: usize| ((base + rva) as *const u8).read_volatile() != 0;
        let flags = Flags {
            frontend: byte(UI_FRONTEND_ACTIVE),
            user_pause: byte(USER_PAUSE),
            menu_pause: byte(MENU_PAUSE),
            sys_pause: byte(SYS_PAUSE),
            player: ((base + LOCAL_PLAYER) as *const u64).read_unaligned() != 0,
        };
        let hud = || match hud_table(base) {
            Some((entries, count)) => Hud {
                pause_menu: hud_comp_visible(base, entries, count, HUD_PAUSE_MENU),
                shop_menu: hud_comp_visible(base, entries, count, HUD_SHOP_MENU),
                quick_select: hud_comp_visible(base, entries, count, HUD_QUICK_SELECT),
            },
            None => Hud::default(),
        };
        let rest = || {
            let modal = ((base + UI_MODAL_MGR) as *const u64).read_unaligned();
            Rest {
                extra_pause: ((base + EXTRA_PAUSE) as *const u32).read_unaligned() != 0,
                modal: ptr_ok(modal) && ((modal + 0x14) as *const u32).read_unaligned() != 0,
            }
        };
        cause(flags, hud, rest)
    }
}

/// The probe the pager asks (at most every 200 ms).
fn paused_for_streaming() -> bool {
    let base = BASE.load(Ordering::Acquire);
    if base == 0 {
        return false;
    }
    // SAFETY: `BASE` is set only for the image of [`BUILD`].
    lends(unsafe { cause_at(base) })
}

/// Registers the probe with the pager if the image (`blake3_hex`) is
/// [`BUILD`]; another build leaves it unset (no lending). One log line
/// either way.
///
/// # Safety
/// `base` is the mapped title image and no title thread runs yet.
pub unsafe fn install(blake3_hex: &str, base: usize) {
    if !known_build(blake3_hex) {
        tracing::info!(
            "streamed memory: no pause probe (the image is not build 1.0.2.1); nothing is lent past a lowered stream budget on the map or a menu"
        );
        return;
    }
    BASE.store(base, Ordering::Release);
    larp_gpu::pager::set_paused_probe(paused_for_streaming);
    tracing::info!(
        "streamed memory: pause probe registered (build 1.0.2.1); on the map, a pause menu or a front-end screen the pager may lend past a lowered stream budget"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    const IN_WORLD: Flags = Flags { frontend: false, user_pause: false, menu_pause: false, sys_pause: false, player: true };

    /// [`cause`] with these stages.
    fn ask(f: Flags, h: Hud, r: Rest) -> Option<&'static str> {
        cause(f, || h, || r)
    }

    #[test]
    fn in_the_world_nothing_is_lent() {
        assert_eq!(ask(IN_WORLD, Hud::default(), Rest::default()), None);
        assert!(!lends(ask(IN_WORLD, Hud::default(), Rest::default())));
    }

    #[test]
    fn the_pause_flags_lend_and_count_before_the_player() {
        let none = Flags::default();
        for (f, why) in [
            (Flags { frontend: true, ..IN_WORLD }, "frontend"),
            (Flags { user_pause: true, ..IN_WORLD }, "user_pause"),
            (Flags { menu_pause: true, ..IN_WORLD }, "menu_pause"),
            (Flags { sys_pause: true, ..IN_WORLD }, "sys_pause"),
            // A flag counts even with no player yet (a load that pauses the title).
            (Flags { sys_pause: true, ..none }, "sys_pause"),
        ] {
            assert_eq!(ask(f, Hud::default(), Rest::default()), Some(why));
            assert!(lends(Some(why)));
        }
        for (h, r, why) in [
            (Hud { pause_menu: true, ..Hud::default() }, Rest::default(), "hud_pause_menu"),
            (Hud { shop_menu: true, ..Hud::default() }, Rest::default(), "hud_shop_menu"),
            (Hud::default(), Rest { extra_pause: true, modal: false }, "extra_pause"),
            (Hud::default(), Rest { extra_pause: false, modal: true }, "modal"),
        ] {
            assert_eq!(ask(IN_WORLD, h, r), Some(why));
            assert!(lends(Some(why)));
        }
    }

    #[test]
    fn no_player_without_a_flag_is_a_load_and_not_lent_to() {
        let menus = Hud { pause_menu: true, ..Hud::default() };
        let c = ask(Flags::default(), menus, Rest { extra_pause: true, modal: true });
        assert_eq!(c, Some("no_local_player"));
        assert!(!lends(c));
    }

    #[test]
    fn the_hud_and_the_modal_are_read_only_when_the_flags_did_not_decide() {
        let hud_read = std::cell::Cell::new(0);
        let rest_read = std::cell::Cell::new(0);
        let hud = || {
            hud_read.set(hud_read.get() + 1);
            Hud::default()
        };
        let rest = || {
            rest_read.set(rest_read.get() + 1);
            Rest::default()
        };
        // A pause flag, or no player yet: neither the HUD table nor the modal manager is touched.
        assert_eq!(cause(Flags { user_pause: true, ..IN_WORLD }, hud, rest), Some("user_pause"));
        assert_eq!(cause(Flags::default(), hud, rest), Some("no_local_player"));
        assert_eq!((hud_read.get(), rest_read.get()), (0, 0));
        // The pause menu on the HUD: the modal is not read.
        let menu = || {
            hud_read.set(hud_read.get() + 1);
            Hud { pause_menu: true, ..Hud::default() }
        };
        assert_eq!(cause(IN_WORLD, menu, rest), Some("hud_pause_menu"));
        assert_eq!((hud_read.get(), rest_read.get()), (1, 0));
        // The weapon wheel: in the world, the modal not read.
        let wheel = || Hud { quick_select: true, ..Hud::default() };
        assert_eq!(cause(IN_WORLD, wheel, || Rest { extra_pause: true, modal: true }), None);
        // In the world with nothing on the HUD: both are read.
        assert_eq!(cause(IN_WORLD, hud, rest), None);
        assert_eq!((hud_read.get(), rest_read.get()), (2, 1));
    }

    #[test]
    fn the_weapon_wheel_is_the_world_before_the_extra_pause_and_a_modal() {
        let wheel = Hud { quick_select: true, ..Hud::default() };
        assert_eq!(ask(IN_WORLD, wheel, Rest { extra_pause: true, modal: true }), None);
        // The pause and shop menus still come first.
        assert_eq!(ask(IN_WORLD, Hud { pause_menu: true, ..wheel }, Rest::default()), Some("hud_pause_menu"));
        assert_eq!(ask(IN_WORLD, Hud { shop_menu: true, ..wheel }, Rest::default()), Some("hud_shop_menu"));
    }

    #[test]
    fn only_the_known_build_gets_the_probe() {
        assert!(known_build(BUILD));
        assert!(known_build(&BUILD.to_ascii_uppercase()));
        assert!(!known_build(""));
        assert!(!known_build("b99f876b74d4a77f"));
        assert!(!known_build(&BUILD.replace("b99f", "b99e")));
    }
}
