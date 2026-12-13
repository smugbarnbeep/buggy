//! Per-launch frame generation experiments. Keep the two switches independent.
use std::sync::OnceLock;
use std::time::{Duration, Instant};

fn multiplier(value: &str) -> Option<u32> {
    match value.trim() {
        "2" => Some(2),
        "3" => Some(3),
        "4" => Some(4),
        _ => None,
    }
}

/// Total output multiplier for the current process. The setting is never
/// written to the game's settings file, even if the user saves other changes.
pub fn experimental_mvfg() -> Option<u32> {
    static VALUE: OnceLock<Option<u32>> = OnceLock::new();
    *VALUE.get_or_init(|| std::env::var("LARP_EXP_MVFG").ok().as_deref().and_then(multiplier))
}

pub fn pacing_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("LARP_EXP_FRAME_PACING").is_ok_and(|v| v.trim() == "1"))
}

/// Stock presentation starts immediately. PR #1103 delays an early first
/// picture by at most one step so it doesn't crowd the previous picture.
pub fn first_due(now: Instant, step: Duration, last: Option<Instant>, enabled: bool) -> Instant {
    match last {
        Some(last) if enabled => (last + step * 3 / 4).clamp(now, now + step),
        _ => now,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_explicit_launch_multipliers_select_mvfg() {
        for invalid in ["", "0", "off", "1", "5", "-2", "mvfg", "auto"] {
            assert_eq!(multiplier(invalid), None);
        }
        for n in 2..=4 {
            assert_eq!(multiplier(&n.to_string()), Some(n));
        }
    }

    #[test]
    fn stock_pacing_always_starts_immediately() {
        let now = Instant::now();
        let step = Duration::from_millis(12);
        assert_eq!(first_due(now, step, Some(now + step), false), now);
        assert_eq!(first_due(now, step, None, true), now);
    }

    #[test]
    fn experimental_pacing_spaces_early_pictures_within_one_step() {
        let previous = Instant::now();
        let step = Duration::from_millis(12);
        let now = previous + step;
        assert_eq!(first_due(now, step, Some(previous), true), now);
        assert_eq!(first_due(now, step, Some(now), true), now + Duration::from_millis(9));
        assert_eq!(first_due(now, step, Some(now + step), true), now + step);
    }
}
