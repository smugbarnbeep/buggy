//! Physical-input detection shared by prompt selection and controller feedback.
use super::{KeyState, PadState};
use std::sync::Mutex;

fn axis_activity(before: f32, now: f32, deadzone: f32) -> bool {
    // Letting go of an old stick or trigger after touching the keyboard must
    // not hand control back to the pad on its way towards neutral.
    now.is_finite() && before.is_finite() && now.abs() > deadzone
        && (before.abs() <= deadzone || before.signum() != now.signum() || now.abs() - before.abs() >= 0.04)
}

pub(super) fn pad_activity(before: &PadState, now: &PadState) -> bool {
    now.buttons & !before.buttons != 0
        || axis_activity(before.left_trigger, now.left_trigger, 0.15)
        || axis_activity(before.right_trigger, now.right_trigger, 0.15)
        || stick_activity(before, now)
}

pub(super) fn stick_activity(before: &PadState, now: &PadState) -> bool {
    [
        (before.left_x, now.left_x), (before.left_y, now.left_y),
        (before.right_x, now.right_x), (before.right_y, now.right_y),
    ].into_iter().any(|(before, now)| axis_activity(before, now, 0.25))
}

struct KeyEdges {
    revision: Option<u64>,
    bound: [bool; 256],
    held: [bool; 256],
}

impl KeyEdges {
    const fn new() -> Self {
        Self { revision: None, bound: [false; 256], held: [false; 256] }
    }

    fn pressed(&mut self, keys: &[KeyState], revision: u64, mnk: bool, bindings: impl FnOnce() -> Vec<u8>) -> bool {
        // F10 and Settings can change both menu and gameplay keys at runtime.
        // Keep the edge history across edits so a held key isn't a new press.
        if self.revision != Some(revision) {
            self.bound.fill(false);
            for vk in bindings() {
                self.bound[usize::from(vk)] = true;
            }
            self.revision = Some(revision);
        }
        let mut current = [false; 256];
        let mut pressed = false;
        for key in keys {
            let i = usize::from(key.virtual_key);
            current[i] = true;
            if self.held[i] { continue; }
            let vk = if mnk { key.binding_key() } else { key.virtual_key };
            let generic = match vk { 0xA0 | 0xA1 => 0x10, 0xA2 | 0xA3 => 0x11, 0xA4 | 0xA5 => 0x12, _ => vk };
            pressed |= self.bound[usize::from(vk)] || self.bound[usize::from(generic)];
        }
        self.held = current;
        pressed
    }
}

pub(super) fn keys(keys: &[KeyState]) {
    // Fixed icons only affect display. Keep the physical key history even
    // while no pad owns feedback, so a held key cannot retake it on wake.
    static EDGES: Mutex<KeyEdges> = Mutex::new(KeyEdges::new());
    let mnk = super::mouse::mnk_enabled();
    let revision = super::mouse::bindings_revision();
    let pressed = EDGES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pressed(keys, revision, mnk, || {
        let mut keys = b"WASDIJKLZC".to_vec();
        keys.extend(super::FALLBACK_BUTTONS.iter().map(|(key, _)| *key));
        if mnk {
            for (_, group) in super::mouse::bound_keys().into_iter().chain(super::mouse::menu_bound_keys()) {
                keys.extend(group);
            }
        }
        keys
    });
    if pressed {
        super::release_feedback(None);
        larp_game::prompts::note_input(larp_game::prompts::InputStyle::KeyCaps);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_rebinding_updates_prompt_detection_without_repeating_held_keys() {
        let mut edges = KeyEdges::new();
        let azerty = [KeyState { scan_code: 0x10, virtual_key: b'A', ..Default::default() }];
        assert!(edges.pressed(&azerty, 1, true, || vec![b'Q']));
        assert!(!edges.pressed(&azerty, 2, true, || vec![b'Q', b'M']));
        assert!(!edges.pressed(&[], 2, true, || unreachable!()));
        let new_key = [KeyState { virtual_key: b'M', ..Default::default() }];
        assert!(edges.pressed(&new_key, 2, true, || unreachable!()));
        assert!(!edges.pressed(&[], 3, true, || vec![b'Q']));
        assert!(!edges.pressed(&new_key, 3, true, || unreachable!()));
        assert!(!edges.pressed(&azerty, 4, false, || vec![b'Q']));
    }

    #[test]
    fn drift_release_and_held_controls_do_not_take_prompts_back() {
        let idle = PadState::default();
        let drift = PadState { left_x: 0.2, right_y: -0.2, left_trigger: 0.1, ..idle };
        assert!(!pad_activity(&idle, &drift));
        let held = PadState { buttons: 4, left_x: 0.8, ..idle };
        assert!(pad_activity(&idle, &held));
        assert!(!pad_activity(&held, &held));
        assert!(!pad_activity(&held, &idle));
        assert!(!pad_activity(&held, &PadState { left_x: 0.5, ..idle }));
        assert!(!pad_activity(&PadState { right_trigger: 0.8, ..idle }, &PadState { right_trigger: 0.4, ..idle }));
        assert!(!pad_activity(&held, &PadState { left_x: 0.81, ..held }));
        assert!(pad_activity(&held, &PadState { left_x: -0.8, ..held }));
    }
    #[test]
    fn only_a_deliberate_stick_takes_back_the_map() {
        let idle = PadState::default();
        let press = PadState { buttons: 1, right_trigger: 0.7, left_x: 0.12, ..idle };
        assert!(pad_activity(&idle, &press));
        assert!(!stick_activity(&idle, &press));
        let turn = PadState { right_y: -0.75, ..press };
        assert!(stick_activity(&press, &turn));
        assert!(!stick_activity(&turn, &turn));
        assert!(!stick_activity(&turn, &idle));
    }

    #[test]
    fn triggers_buttons_and_nonfinite_axes() {
        let idle = PadState::default();
        assert!(pad_activity(&idle, &PadState { right_trigger: 0.4, ..idle }));
        assert!(pad_activity(&idle, &PadState { buttons: 1, ..idle }));
        assert!(!pad_activity(&idle, &PadState { right_x: f32::NAN, ..idle }));
    }
}
