//! The achievement toast: a round badge that pops in at the bottom of the picture and opens into a
//! pill with the news ("Achievement unlocked"), the achievement's name and its description, holds
//! for a few seconds and closes the way it opened. Our own drawing (a star in a ringed badge, the
//! launcher's blue and an amber star), shown one toast at a time from a queue.
//!
//! A thread of its own paints each frame of the animation (about 60 a second while it moves, none
//! while it holds) and hands the picture to the overlay's bottom place ([`super::super::show_toast`]).

use std::collections::VecDeque;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::canvas::{Align, Canvas, Face};

/// How long the toast takes to open, how long it stays open and how long it takes to close.
const OPEN: f32 = 0.65;
const HOLD: f32 = 5.5;
const CLOSE: f32 = 0.45;
/// Of the opening, the part the badge takes to pop in before the pill opens.
const POP: f32 = 0.35;
/// The time between frames while the toast moves.
const FRAME: Duration = Duration::from_millis(16);
/// Between two toasts of the queue.
const BETWEEN: Duration = Duration::from_millis(500);

// Palette (sRGB): the pill, its edge, the badge's ring (the launcher's blue), the star (amber),
// the news line, the name and the description.
const PILL: [u8; 3] = [20, 22, 27];
const EDGE: [u8; 3] = [62, 72, 88];
const RING: [u8; 3] = [54, 163, 224];
const RING_DARK: [u8; 3] = [24, 86, 128];
const INNER: [u8; 3] = [12, 14, 18];
const STAR: [u8; 3] = [246, 190, 72];
const NEWS: [u8; 3] = [120, 196, 240];
const NAME: [u8; 3] = [244, 245, 247];
const DETAIL: [u8; 3] = [168, 174, 184];

/// One toast to show.
#[derive(Clone)]
struct Toast {
    news: String,
    name: String,
    detail: String,
}

/// The toasts waiting, and whether the thread that shows them runs.
static QUEUE: Mutex<(VecDeque<Toast>, bool)> = Mutex::new((VecDeque::new(), false));

/// Queues a toast: `news` on its first line ("Achievement unlocked"), `name` large under it, and
/// `detail` (may be empty) under that.
pub(crate) fn push(news: &str, name: &str, detail: &str) {
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    q.0.push_back(Toast { news: news.to_owned(), name: name.to_owned(), detail: detail.to_owned() });
    if !q.1 {
        q.1 = true;
        let started = std::thread::Builder::new().name("larp-toast".into()).spawn(play_all);
        if started.is_err() {
            q.1 = false;
        }
    }
}

fn play_all() {
    loop {
        let next = {
            let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
            match q.0.pop_front() {
                Some(t) => t,
                None => {
                    q.1 = false;
                    return;
                }
            }
        };
        play(&next);
        std::thread::sleep(BETWEEN);
    }
}

/// Eases `t` (0 to 1) out: fast at first, settling at the end.
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Shows one toast through its opening, its hold and its closing.
fn play(t: &Toast) {
    let start = Instant::now();
    let mut layers: Option<Layers> = None;
    let mut held = false;
    loop {
        let s = start.elapsed().as_secs_f32();
        if s >= OPEN + HOLD + CLOSE {
            break;
        }
        let height = super::output().1;
        if layers.as_ref().is_none_or(|l| l.height != height) {
            layers = Some(Layers::paint(t, height));
            held = false;
        }
        let Some(l) = layers.as_ref() else { break };
        let open = if s < OPEN {
            s / OPEN
        } else if s < OPEN + HOLD {
            1.0
        } else {
            1.0 - (s - OPEN - HOLD) / CLOSE
        };
        if open < 1.0 || !held {
            super::super::show_toast(shows(l.frame(open)));
            held = open >= 1.0;
        }
        if held {
            // Nothing moves until the closing starts (or the output changes size).
            let left = OPEN + HOLD - s;
            std::thread::sleep(Duration::from_secs_f32(left.clamp(0.0, 0.25)));
        } else {
            std::thread::sleep(FRAME);
        }
    }
    super::super::hide_toast();
}

/// A painter for the overlay giving `picture` whatever the output; it notes the output's size,
/// which the next frame is painted for.
fn shows(picture: Arc<(u32, u32, Vec<[u8; 4]>)>) -> super::super::Painter {
    Arc::new(move |w, h| {
        super::OUTPUT.store((u64::from(w) << 32) | u64::from(h), Ordering::Relaxed);
        (picture.0 > 0 && picture.0 <= w && picture.1 <= h).then(|| (picture.0, picture.1, picture.2.clone()))
    })
}

/// A toast painted for one output height: its texts on a layer of their own (premultiplied), and
/// the measures the frames are drawn with.
struct Layers {
    height: u32,
    /// The picture's size: the open pill and the room around it for its shadow.
    w: u32,
    h: u32,
    /// The pill's height, the open pill's width, and the room around it (pixels).
    pill_h: f32,
    pill_w: f32,
    margin: f32,
    /// The texts, drawn from the pill's left edge, `text.w` wide and `h` high.
    text: Canvas,
}

impl Layers {
    fn paint(t: &Toast, height: u32) -> Layers {
        // Units of a 1080-line picture.
        let k = (height as f32 / 1080.0 * 1.15).max(0.5) * super::super::panels::scale();
        let pill_h = (if t.detail.is_empty() { 84.0 } else { 100.0 } * k).round();
        let margin = (16.0 * k).round();
        let text_x = margin + pill_h + 10.0 * k;
        let (news, name, detail) = (15.0 * k, 22.0 * k, 14.0 * k);
        // The lines from the top of the pill: the news, the name, the description.
        let lines = if t.detail.is_empty() {
            [16.0 * k, 38.0 * k, 0.0]
        } else {
            [14.0 * k, 34.0 * k, 66.0 * k]
        };
        // Drawn wide first, then cut to what the longest line took.
        let wide = (1400.0 * k).ceil() as u32;
        let tall = (pill_h + 2.0 * margin).ceil() as u32;
        let mut c = Canvas::new(wide, tall);
        c.k = k;
        c.face = Face::Ui;
        let top = margin;
        let mut longest = c.text(text_x, top + lines[0], news, 400, NEWS, 1.0, Align::Left, &t.news);
        longest = longest.max(c.text(text_x, top + lines[1], name, 600, NAME, 1.0, Align::Left, &t.name));
        if !t.detail.is_empty() {
            longest = longest.max(c.text(text_x, top + lines[2], detail, 400, DETAIL, 1.0, Align::Left, &t.detail));
        }
        let pill_w = (text_x - margin + longest + 30.0 * k).max(pill_h * 3.0).min(wide as f32 - 2.0 * margin).round();
        let w = (pill_w + 2.0 * margin).ceil() as u32;
        let mut text = Canvas::new(w, tall);
        for row in 0..tall {
            let from = (row * wide * 4) as usize;
            let to = (row * w * 4) as usize;
            text.px[to..to + (w * 4) as usize].copy_from_slice(&c.px[from..from + (w * 4) as usize]);
        }
        Layers { height, w, h: tall, pill_h, pill_w, margin, text }
    }

    /// The toast `open` of the way open (0 shut, 1 open), as straight-alpha pixels.
    fn frame(&self, open: f32) -> Arc<(u32, u32, Vec<[u8; 4]>)> {
        let mut c = Canvas::new(self.w, self.h);
        let r = self.pill_h / 2.0;
        // The badge pops in first; then the pill opens from the badge's width to its own, from the
        // middle out, the badge riding its left end and the texts showing as it opens.
        let pop = ease(open / POP);
        let spread = ease((open - POP) / (1.0 - POP));
        let pill_w = self.pill_h + (self.pill_w - self.pill_h) * spread;
        let left = (self.w as f32 - pill_w) / 2.0;
        let cy = self.margin + r;
        let (a, b) = (left + r, left + pill_w - r);
        // The pill's distance from a point: below 0 inside.
        let capsule = |x: f32, y: f32| -> f32 {
            let px = x.clamp(a, b);
            ((x - px).powi(2) + (y - cy).powi(2)).sqrt() - r
        };
        let shown = pop.min(1.0);
        let shadow_drop = self.margin * 0.25;
        for y in 0..self.h {
            for x in 0..self.w {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                if spread <= 0.0 {
                    continue;
                }
                // A soft shadow under the pill, then the pill and a thin edge.
                let ds = capsule(fx, fy - shadow_drop);
                let s = (1.0 - (ds + 2.0) / (self.margin * 0.8)).clamp(0.0, 1.0);
                if s > 0.0 {
                    c.put(x as i32, y as i32, [0, 0, 0], 0.45 * s * s * spread);
                }
                let d = capsule(fx, fy);
                let inside = (0.5 - d).clamp(0.0, 1.0);
                if inside > 0.0 {
                    c.put(x as i32, y as i32, PILL, 0.94 * inside);
                    let edge = (1.0 - (d + 1.0).abs()).clamp(0.0, 1.0);
                    if edge > 0.0 {
                        c.put(x as i32, y as i32, EDGE, 0.8 * edge);
                    }
                }
            }
        }
        // The texts, cut by the pill and fading in as it opens.
        if spread > 0.0 {
            let fade = ((spread - 0.35) / 0.65).clamp(0.0, 1.0);
            let shift = left - self.margin;
            for y in 0..self.h {
                for x in 0..self.w {
                    let sx = x as f32 - shift;
                    if sx < 0.0 || sx >= self.w as f32 {
                        continue;
                    }
                    let i = ((y * self.w + sx as u32) * 4) as usize;
                    let p = &self.text.px[i..i + 4];
                    if p[3] == 0 {
                        continue;
                    }
                    let clip = (0.5 - capsule(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0) * fade;
                    if clip <= 0.0 {
                        continue;
                    }
                    let o = ((y * self.w + x) * 4) as usize;
                    let keep = 1.0 - f32::from(p[3]) / 255.0 * clip;
                    for n in 0..4 {
                        let v = f32::from(p[n]) * clip + f32::from(c.px[o + n]) * keep;
                        c.px[o + n] = v.round().min(255.0) as u8;
                    }
                }
            }
        }
        // The badge: a ring in the launcher's blue, dark inside, an amber star, scaled as it pops.
        if shown > 0.0 {
            let bx = left + r;
            let outer = (r - 6.0 * self.pill_h / 84.0) * shown;
            let ring = outer * 0.16;
            let star_out = (outer - ring) * 0.72;
            let star = star_points(bx, cy, star_out, star_out * 0.42);
            let x0 = (bx - outer - 2.0).floor().max(0.0) as u32;
            let x1 = ((bx + outer + 2.0).ceil() as u32).min(self.w);
            let y0 = (cy - outer - 2.0).floor().max(0.0) as u32;
            let y1 = ((cy + outer + 2.0).ceil() as u32).min(self.h);
            for y in y0..y1 {
                for x in x0..x1 {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let d = ((fx - bx).powi(2) + (fy - cy).powi(2)).sqrt();
                    let disc = (outer + 0.5 - d).clamp(0.0, 1.0);
                    if disc <= 0.0 {
                        continue;
                    }
                    // The ring shades from its blue at the top to a darker one at the bottom.
                    let t = ((fy - (cy - outer)) / (2.0 * outer).max(1.0)).clamp(0.0, 1.0);
                    let mix = |i: usize| (f32::from(RING[i]) + (f32::from(RING_DARK[i]) - f32::from(RING[i])) * t).round() as u8;
                    c.put(x as i32, y as i32, [mix(0), mix(1), mix(2)], disc);
                    let inner = (outer - ring + 0.5 - d).clamp(0.0, 1.0);
                    if inner > 0.0 {
                        c.put(x as i32, y as i32, INNER, inner);
                    }
                    let cover = star_cover(&star, fx, fy);
                    if cover > 0.0 {
                        c.put(x as i32, y as i32, STAR, cover);
                    }
                }
            }
        }
        Arc::new((self.w, self.h, super::straight(&c.px)))
    }
}

/// A five-pointed star's corners around (`cx`, `cy`), its points `outer` from the middle and its
/// inner corners `inner`, the first point up.
fn star_points(cx: f32, cy: f32, outer: f32, inner: f32) -> [(f32, f32); 10] {
    let mut p = [(0.0, 0.0); 10];
    for (i, q) in p.iter_mut().enumerate() {
        let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let rad = if i % 2 == 0 { outer } else { inner };
        *q = (cx + rad * angle.cos(), cy + rad * angle.sin());
    }
    p
}

/// How much of the pixel whose middle is (`x`, `y`) the star covers, from 4 x 4 samples.
fn star_cover(star: &[(f32, f32); 10], x: f32, y: f32) -> f32 {
    let mut hits = 0;
    for sy in 0..4 {
        for sx in 0..4 {
            let px = x - 0.5 + (sx as f32 + 0.5) / 4.0;
            let py = y - 0.5 + (sy as f32 + 0.5) / 4.0;
            if inside(star, px, py) {
                hits += 1;
            }
        }
    }
    hits as f32 / 16.0
}

/// Whether (`x`, `y`) is inside the polygon (even-odd rule).
fn inside(poly: &[(f32, f32)], x: f32, y: f32) -> bool {
    let mut odd = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            odd = !odd;
        }
        j = i;
    }
    odd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_star_covers_its_middle_and_not_its_corners() {
        let star = star_points(50.0, 50.0, 40.0, 16.0);
        assert_eq!(star_cover(&star, 50.0, 50.0), 1.0);
        assert_eq!(star_cover(&star, 5.0, 5.0), 0.0);
        assert_eq!(star_cover(&star, 95.0, 95.0), 0.0);
    }

    /// Frames of the toast over a picture of the game's colours, at 1080 and 2160 lines, written
    /// where `LARP_PANEL_PICTURES` says (nothing is written without it).
    #[test]
    fn pictures() {
        let Some(dir) = std::env::var_os("LARP_PANEL_PICTURES") else {
            return;
        };
        let toasts = [
            Toast { news: "Conquista desbloqueada".into(), name: "Bem-vindo a Leonida".into(), detail: "Termine o prólogo da história.".into() },
            Toast { news: "Achievement unlocked".into(), name: "Achievement 12".into(), detail: String::new() },
        ];
        for (n, t) in toasts.iter().enumerate() {
            for h in [1080u32, 2160] {
                let l = Layers::paint(t, h);
                for open in [0.15f32, 0.5, 1.0] {
                    let f = l.frame(open);
                    let (w, fh) = (f.0, f.1);
                    let mut out = format!("P6 {w} {fh} 255\n").into_bytes();
                    for (i, &[r, g, b, a]) in f.2.iter().enumerate() {
                        let y = i as u32 / w;
                        let ground = [90 + (y * 60 / fh) as u8, 120, 150 - (y * 40 / fh) as u8];
                        let mix = |c: u8, o: u8| ((u32::from(c) * u32::from(a) + u32::from(o) * (255 - u32::from(a))) / 255) as u8;
                        out.extend([mix(r, ground[0]), mix(g, ground[1]), mix(b, ground[2])]);
                    }
                    let name = format!("toast-{n}-{h}-{:03}.ppm", (open * 100.0) as u32);
                    std::fs::write(std::path::Path::new(&dir).join(name), out).expect("written");
                }
            }
        }
    }

    #[test]
    fn easing_starts_at_zero_and_ends_at_one() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert_eq!(ease(2.0), 1.0);
        assert!(ease(0.5) > 0.5);
    }
}
