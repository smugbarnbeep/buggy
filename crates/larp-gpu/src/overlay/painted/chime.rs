//! The achievement popup's sound: one short chime for each style, made here from sine waves (no
//! recording of anyone's), each with a soft low note under it, played through Windows' own sound
//! playing as the popup comes.
//!
//! - Steam's: a soft, quick two-note ping, high and discreet.
//! - PlayStation's: a bell (a tone and its bell-like overtones) answered by a second, a fifth up.
//! - Xbox's: a short bright metallic blip that rises, frequency-modulated.

use std::f32::consts::TAU;
use std::sync::OnceLock;

use super::toast::Style;

const RATE: u32 = 44_100;

/// Plays `style`'s chime without waiting for it.
pub(crate) fn play(style: Style) {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    static WAVES: [OnceLock<Vec<u8>>; 3] = [const { OnceLock::new() }; 3];
    let wave = WAVES[style as usize].get_or_init(|| wav(&samples(style)));
    // SAFETY: the sound is a whole WAV file in memory that lives as long as the program (playing
    // goes on after the call returns).
    unsafe { PlaySoundW(wave.as_ptr().cast(), std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT) };
}

/// A decaying sine: `f` hertz, `level` loud, fading by `decay` a second, from `at` seconds on,
/// with an attack of `attack` seconds.
fn tone(out: &mut [f32], at: f32, f: f32, level: f32, decay: f32, attack: f32) {
    let start = (at * RATE as f32) as usize;
    for (i, s) in out.iter_mut().enumerate().skip(start) {
        let t = (i - start) as f32 / RATE as f32;
        let rise = if attack > 0.0 { (t / attack).min(1.0) } else { 1.0 };
        *s += level * rise * (-decay * t).exp() * (TAU * f * t).sin();
    }
}

/// The low note under each chime: `f` hertz falling a little, soft, short.
fn bass(out: &mut [f32], f: f32, level: f32, decay: f32) {
    let mut phase = 0.0f32;
    for (i, s) in out.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let freq = f * (1.0 - 0.18 * (1.0 - (-8.0 * t).exp()));
        phase += TAU * freq / RATE as f32;
        let rise = (t / 0.006).min(1.0);
        *s += level * rise * (-decay * t).exp() * phase.sin();
    }
}

/// `style`'s chime, as samples from -1 to 1.
fn samples(style: Style) -> Vec<f32> {
    let (seconds, make): (f32, fn(&mut [f32])) = match style {
        Style::Steam => (0.9, |o| {
            tone(o, 0.0, 1318.5, 0.30, 7.0, 0.004);
            tone(o, 0.0, 2637.0, 0.06, 12.0, 0.004);
            tone(o, 0.085, 1975.5, 0.26, 6.0, 0.004);
            tone(o, 0.085, 3951.0, 0.04, 12.0, 0.004);
            bass(o, 98.0, 0.30, 9.0);
        }),
        Style::PlayStation => (1.6, |o| {
            // A bell's partials: the tone, then overtones at 2.76 and 5.4 times it.
            for (at, f, level) in [(0.0, 1046.5, 0.24), (0.11, 1568.0, 0.20)] {
                tone(o, at, f, level, 3.2, 0.002);
                tone(o, at, f * 2.76, level * 0.35, 5.5, 0.002);
                tone(o, at, f * 5.40, level * 0.15, 9.0, 0.002);
            }
            bass(o, 130.8, 0.32, 6.0);
        }),
        Style::Xbox => (0.8, |o| {
            // A rising frequency-modulated blip: bright and metallic, then a short ring.
            let n = o.len();
            let mut phase = 0.0f32;
            for (i, s) in o.iter_mut().enumerate().take(n) {
                let t = i as f32 / RATE as f32;
                let f = 880.0 + 520.0 * (1.0 - (-30.0 * t).exp());
                phase += TAU * f / RATE as f32;
                let index = 2.4 * (-14.0 * t).exp();
                let rise = (t / 0.003).min(1.0);
                *s += 0.30 * rise * (-7.5 * t).exp() * (phase + index * (3.5 * phase).sin()).sin();
            }
            tone(o, 0.06, 2800.0, 0.05, 14.0, 0.002);
            bass(o, 87.3, 0.34, 10.0);
        }),
    };
    let mut out = vec![0.0f32; (seconds * RATE as f32) as usize];
    make(&mut out);
    // A short fade at the end, and kept under full scale.
    let n = out.len();
    let fade = (0.02 * RATE as f32) as usize;
    for i in 0..fade.min(n) {
        out[n - 1 - i] *= i as f32 / fade as f32;
    }
    let peak = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    if peak > 0.85 {
        out.iter_mut().for_each(|v| *v *= 0.85 / peak);
    }
    out
}

/// Samples as a 16-bit mono WAV file.
fn wav(samples: &[f32]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut w = Vec::with_capacity(44 + data as usize);
    w.extend_from_slice(b"RIFF");
    w.extend_from_slice(&(36 + data).to_le_bytes());
    w.extend_from_slice(b"WAVEfmt ");
    w.extend_from_slice(&16u32.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&1u16.to_le_bytes());
    w.extend_from_slice(&RATE.to_le_bytes());
    w.extend_from_slice(&(RATE * 2).to_le_bytes());
    w.extend_from_slice(&2u16.to_le_bytes());
    w.extend_from_slice(&16u16.to_le_bytes());
    w.extend_from_slice(b"data");
    w.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        w.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_chime_is_short_and_under_full_scale() {
        for style in [Style::Steam, Style::PlayStation, Style::Xbox] {
            let s = samples(style);
            assert!(s.len() < 2 * RATE as usize);
            assert!(s.iter().all(|v| v.abs() <= 0.86));
            assert!(s.iter().any(|v| v.abs() > 0.1));
            let w = wav(&s);
            assert_eq!(&w[..4], b"RIFF");
            assert_eq!(w.len(), 44 + s.len() * 2);
        }
    }

    /// The chimes as WAV files where `LARP_PANEL_PICTURES` says (nothing is written without it).
    #[test]
    fn sounds() {
        let Some(dir) = std::env::var_os("LARP_PANEL_PICTURES") else {
            return;
        };
        for style in [Style::Steam, Style::PlayStation, Style::Xbox] {
            let name = format!("chime-{style:?}.wav").to_lowercase();
            std::fs::write(std::path::Path::new(&dir).join(name), wav(&samples(style))).expect("written");
        }
    }
}
