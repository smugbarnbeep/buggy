//! The achievement toast, in one of three styles of our own drawing, each after a platform's way
//! of showing it (the layout, the motion and the colours; none of their marks, pictures or sounds):
//! - `steam` (the default): a small panel that slides up in the bottom right corner;
//! - `playstation`: a rounded dark panel that slides in at the top right;
//! - `xbox`: in the middle of the bottom, a medallion (a star in a ring of light) rises from the
//!   bottom of the picture with a little overshoot and a pulse, a dark glass card unfolds from it to
//!   the right, the three lines slide in one after another ("ACHIEVEMENT UNLOCKED", the name, the
//!   description), a gleam sweeps the card and a thin line of light under the text runs down while it
//!   holds; then it folds back into the medallion and sinks away.
//!
//! The frames are painted on the processor by a thread of their own (60 a second while something
//! moves, 30 while it holds) and handed to a sink: in the game the overlay's bottom place
//! ([`super::super::show_toast`]); for the launcher's "Test the popup" a see-through window at the
//! same place on the desktop ([`preview`]), so that the test is the very drawing the game shows.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::canvas::{Align, Canvas, Face};

/// The timeline, in seconds from the start.
const RISE: (f32, f32) = (0.0, 0.5);
const POP: (f32, f32) = (0.0, 0.55);
const PULSE: (f32, f32) = (0.15, 0.95);
const UNFOLD: (f32, f32) = (0.32, 0.9);
const LINES_AT: f32 = 0.6;
const LINE_STEP: f32 = 0.09;
const LINE_IN: f32 = 0.38;
const GLEAM: (f32, f32) = (1.0, 1.75);
const HOLD_END: f32 = 6.4;
const FOLD: (f32, f32) = (6.45, 6.85);
const SINK: (f32, f32) = (6.75, 7.15);
const END: f32 = 7.2;
/// Between two toasts of the queue.
const BETWEEN: Duration = Duration::from_millis(450);

// Palette (sRGB).
const CARD_TOP: [u8; 3] = [27, 32, 44];
const CARD_BOTTOM: [u8; 3] = [12, 15, 21];
/// The light: a sky blue running into violet.
const LIGHT_A: [u8; 3] = [72, 202, 255];
const LIGHT_B: [u8; 3] = [146, 112, 255];
const DISC_IN: [u8; 3] = [34, 41, 58];
const DISC_OUT: [u8; 3] = [10, 12, 18];
const STAR_TOP: [u8; 3] = [255, 226, 128];
const STAR_BOTTOM: [u8; 3] = [242, 156, 44];
const NAME: [u8; 3] = [246, 247, 250];
const DETAIL: [u8; 3] = [166, 175, 191];

/// A frame: its size and its premultiplied RGBA bytes.
pub(crate) struct Frame {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

/// A toast's style.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Steam,
    PlayStation,
    Xbox,
}

impl Style {
    /// From `achievements.ini`'s `style`; Steam's for anything else.
    pub(crate) fn named(name: &str) -> Style {
        match name.trim().to_ascii_lowercase().as_str() {
            "playstation" | "ps5" | "ps" => Style::PlayStation,
            "xbox" | "console" => Style::Xbox,
            _ => Style::Steam,
        }
    }
}

/// Where a style's picture stands on the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Anchor {
    /// In the middle, its bottom a tenth of the height above the output's.
    Bottom,
    /// Against the bottom right corner (the picture holds its own margins).
    BottomRight,
    /// Against the top right corner.
    TopRight,
}

/// The anchor of the toast showing now (`Anchor as u8`).
static ANCHOR: AtomicU8 = AtomicU8::new(0);

/// One toast to show.
#[derive(Clone)]
struct Toast {
    style: Style,
    /// Whether its chime plays (`chime`).
    sound: bool,
    news: String,
    name: String,
    detail: String,
}

/// The toasts waiting, and whether the thread that shows them runs.
static QUEUE: Mutex<(VecDeque<Toast>, bool)> = Mutex::new((VecDeque::new(), false));

/// Queues a toast for the game's picture: `news` on its first line ("Achievement unlocked"),
/// `name` large under it, and `detail` (may be empty) under that.
pub(crate) fn push(style: Style, sound: bool, news: &str, name: &str, detail: &str) {
    let mut q = QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    q.0.push_back(Toast { style, sound, news: news.to_owned(), name: name.to_owned(), detail: detail.to_owned() });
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
        play(&next, || super::output().1, |frame| match frame {
            Some(f) => super::super::show_toast(shows(f)),
            None => super::super::hide_toast(),
        });
        std::thread::sleep(BETWEEN);
    }
}

/// Plays one toast through to its end: each frame painted for the height `height` gives, handed to
/// `show`; `None` at the end.
fn play(t: &Toast, height: impl Fn() -> u32, mut show: impl FnMut(Option<&Frame>)) {
    if t.sound {
        super::chime::play(t.style);
    }
    let start = Instant::now();
    let mut layers: Option<Painted> = None;
    loop {
        let s = start.elapsed().as_secs_f32();
        let h = height();
        if layers.as_ref().is_none_or(|l| l.height() != h) {
            layers = Some(Painted::paint(t, h));
        }
        let Some(l) = layers.as_ref() else { break };
        if s >= l.end() {
            break;
        }
        ANCHOR.store(l.anchor() as u8, Ordering::Relaxed);
        let frame = l.frame(s);
        show(Some(&frame));
        // 60 frames a second while something moves, 30 while it only holds.
        let moving = l.moving(s);
        let step = if moving { 1.0 / 60.0 } else { 1.0 / 30.0 };
        let next = ((s / step).floor() + 1.0) * step;
        std::thread::sleep(Duration::from_secs_f32((next - start.elapsed().as_secs_f32()).max(0.002)));
    }
    show(None);
}

/// A painter for the overlay giving `frame` whatever the output; it notes the output's size,
/// which the next frame is painted for.
fn shows(frame: &Frame) -> super::super::Painter {
    let picture = Arc::new((frame.w, frame.h, super::straight(&frame.px)));
    Arc::new(move |w, h| {
        super::OUTPUT.store((u64::from(w) << 32) | u64::from(h), Ordering::Relaxed);
        (picture.0 > 0 && picture.0 <= w && picture.1 <= h).then(|| (picture.0, picture.1, picture.2.clone()))
    })
}

/// Where a picture `w` x `h` of the toast showing goes on an output `width` x `height`.
pub(crate) fn place(w: u32, h: u32, width: u32, height: u32) -> (u32, u32) {
    let anchor = match ANCHOR.load(Ordering::Relaxed) {
        1 => Anchor::BottomRight,
        2 => Anchor::TopRight,
        _ => Anchor::Bottom,
    };
    place_at(anchor, w, h, width, height)
}

fn place_at(anchor: Anchor, w: u32, h: u32, width: u32, height: u32) -> (u32, u32) {
    match anchor {
        Anchor::Bottom => (width.saturating_sub(w) / 2, height.saturating_sub(h + height / 10)),
        Anchor::BottomRight => (width.saturating_sub(w), height.saturating_sub(h)),
        Anchor::TopRight => (width.saturating_sub(w), 0),
    }
}

/// A toast painted for one output height, in its style.
enum Painted {
    Medallion(Layers),
    Card(Card),
}

impl Painted {
    fn paint(t: &Toast, height: u32) -> Painted {
        match t.style {
            Style::Xbox => Painted::Medallion(Layers::paint(t, height)),
            style => Painted::Card(Card::paint(t, style, height)),
        }
    }
    fn height(&self) -> u32 {
        match self {
            Painted::Medallion(l) => l.height,
            Painted::Card(c) => c.height,
        }
    }
    fn end(&self) -> f32 {
        match self {
            Painted::Medallion(_) => END,
            Painted::Card(_) => CARD_END,
        }
    }
    fn anchor(&self) -> Anchor {
        match self {
            Painted::Medallion(_) => Anchor::Bottom,
            Painted::Card(c) => c.anchor,
        }
    }
    fn moving(&self, s: f32) -> bool {
        match self {
            Painted::Medallion(_) => s < GLEAM.1 || s > HOLD_END - 0.05,
            Painted::Card(_) => s < CARD_IN || s > CARD_OUT.0 - 0.05,
        }
    }
    fn frame(&self, s: f32) -> Frame {
        match self {
            Painted::Medallion(l) => l.frame(s),
            Painted::Card(c) => c.frame(s),
        }
    }
}

/// The panels' timeline: in, held, out (seconds).
const CARD_IN: f32 = 0.42;
const CARD_OUT: (f32, f32) = (5.9, 6.3);
const CARD_END: f32 = 6.35;

/// The Steam and PlayStation styles: a panel with a picture tile at its left and the lines beside
/// it, sliding in from an edge.
struct Card {
    height: u32,
    anchor: Anchor,
    style: Style,
    w: u32,
    h: u32,
    k: f32,
    /// The panel's place in the picture once in, and its size.
    x: f32,
    y: f32,
    card_w: f32,
    card_h: f32,
    tile: f32,
    lines: Vec<(Canvas, f32)>,
    text_x: f32,
}

/// Draws each line of `specs` (text, size, weight, colour, top) on a layer of its own, `k` the
/// scale; the layers with their tops, and the longest line's width.
fn line_layers(specs: Vec<(&str, f32, i32, [u8; 3], f32)>, k: f32) -> (Vec<(Canvas, f32)>, f32) {
    let mut lines = Vec::new();
    let mut longest: f32 = 0.0;
    for (text, size, weight, colour, top) in specs {
        if text.is_empty() {
            continue;
        }
        let wide = (1300.0 * k).ceil() as u32;
        let tall = (size * 1.9).ceil() as u32;
        let mut c = Canvas::new(wide, tall);
        c.k = k;
        c.face = Face::Ui;
        let width = c.text(2.0 * k, size * 0.2, size, weight, colour, 1.0, Align::Left, text);
        longest = longest.max(width);
        let w = ((width + 6.0 * k).ceil() as u32).clamp(1, wide);
        let mut cut = Canvas::new(w, tall);
        for row in 0..tall {
            let from = (row * wide * 4) as usize;
            let to = (row * w * 4) as usize;
            cut.px[to..to + (w * 4) as usize].copy_from_slice(&c.px[from..from + (w * 4) as usize]);
        }
        lines.push((cut, top - size * 0.2));
    }
    (lines, longest)
}

/// Lays `layer` over `c` at (`ox`, `oy`) at `alpha`, each pixel kept by `keep(x, y)` (0 to 1).
fn lay(c: &mut Canvas, layer: &Canvas, ox: f32, oy: f32, alpha: f32, keep: impl Fn(f32, f32) -> f32) {
    for ly in 0..layer.h {
        let y = (oy + ly as f32).round() as i32;
        if y < 0 || y >= c.h as i32 {
            continue;
        }
        for lx in 0..layer.w {
            let i = ((ly * layer.w + lx) * 4) as usize;
            let p = &layer.px[i..i + 4];
            if p[3] == 0 {
                continue;
            }
            let x = (ox + lx as f32).round() as i32;
            if x < 0 || x >= c.w as i32 {
                continue;
            }
            let a = alpha * keep(x as f32 + 0.5, y as f32 + 0.5);
            if a <= 0.0 {
                continue;
            }
            let o = ((y as u32 * c.w + x as u32) * 4) as usize;
            let rest = 1.0 - f32::from(p[3]) / 255.0 * a;
            for n in 0..4 {
                c.px[o + n] = (f32::from(p[n]) * a + f32::from(c.px[o + n]) * rest).round().min(255.0) as u8;
            }
        }
    }
}

/// A rounded box's distance from (`x`, `y`): its middle (`cx`, `cy`), half its size, its corners'
/// radius; below 0 inside.
fn rounded(x: f32, y: f32, (cx, cy): (f32, f32), (hw, hh): (f32, f32), radius: f32) -> f32 {
    let qx = (x - cx).abs() - (hw - radius);
    let qy = (y - cy).abs() - (hh - radius);
    (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius
}

impl Card {
    fn paint(t: &Toast, style: Style, height: u32) -> Card {
        let k = (height as f32 / 1080.0 * 1.1).max(0.5) * super::super::panels::scale();
        let detail = !t.detail.is_empty();
        let (anchor, specs, card_h, tile, min_w, edge) = match style {
            Style::PlayStation => (
                Anchor::TopRight,
                vec![
                    (t.news.as_str(), 12.0 * k, 400, [196u8, 198, 204], if detail { 14.0 } else { 16.0 } * k),
                    (t.name.as_str(), 16.5 * k, 600, [250, 250, 252], if detail { 32.0 } else { 36.0 } * k),
                    (t.detail.as_str(), 12.5 * k, 400, [150, 152, 160], 56.0 * k),
                ],
                (if detail { 82.0 } else { 70.0 } * k).round(),
                (if detail { 56.0 } else { 48.0 } * k).round(),
                320.0 * k,
                26.0 * k,
            ),
            _ => (
                Anchor::BottomRight,
                vec![
                    (t.news.as_str(), 11.5 * k, 400, [120u8, 186, 232], if detail { 11.0 } else { 14.0 } * k),
                    (t.name.as_str(), 15.5 * k, 600, [236, 241, 246], if detail { 28.0 } else { 32.0 } * k),
                    (t.detail.as_str(), 12.5 * k, 400, [146, 158, 172], 50.0 * k),
                ],
                (if detail { 78.0 } else { 64.0 } * k).round(),
                (if detail { 62.0 } else { 48.0 } * k).round(),
                300.0 * k,
                14.0 * k,
            ),
        };
        let (lines, longest) = line_layers(specs, k);
        let pad = (card_h - tile) / 2.0;
        let text_x = pad + tile + 14.0 * k;
        let card_w = (text_x + longest + 22.0 * k).max(min_w).min(900.0 * k).round();
        // Room for the shadow around the panel, and its margin from the output's edges.
        let room = 14.0 * k;
        let w = (card_w + room + edge).ceil() as u32;
        let h = (card_h + room + edge).ceil() as u32;
        let (x, y) = match anchor {
            Anchor::TopRight => (room, edge),
            _ => (room, room),
        };
        Card { height, anchor, style, w, h, k, x, y, card_w, card_h, tile, lines, text_x }
    }

    fn frame(&self, s: f32) -> Frame {
        let k = self.k;
        let mut c = Canvas::new(self.w, self.h);
        let inn = ease_out(through(s, (0.0, CARD_IN)));
        let out = ease_in(through(s, CARD_OUT));
        let shown = inn * (1.0 - out);
        // Steam's slides up from under the bottom edge; PlayStation's in from the right, fading.
        let (dx, dy, alpha) = match self.style {
            Style::PlayStation => ((1.0 - shown) * (self.card_w + 40.0 * k), 0.0, (shown * 1.4).min(1.0)),
            _ => (0.0, (1.0 - shown) * (self.h as f32 - self.y + 2.0), 1.0),
        };
        if shown <= 0.0 {
            return Frame { w: self.w, h: self.h, px: c.px };
        }
        let (left, top) = (self.x + dx, self.y + dy);
        let middle = (left + self.card_w / 2.0, top + self.card_h / 2.0);
        let half = (self.card_w / 2.0, self.card_h / 2.0);
        let (radius, bg_top, bg_bottom, bg_alpha) = match self.style {
            Style::PlayStation => (12.0 * k, [34u8, 35, 40], [17, 17, 21], 0.92),
            _ => (3.0 * k, [46, 60, 80], [27, 36, 50], 0.98),
        };
        let room = self.x;
        // The tile at the left: Steam's a deep blue square, PlayStation's a gold rounded one.
        let pad = (self.card_h - self.tile) / 2.0;
        let tile_mid = (left + pad + self.tile / 2.0, top + self.card_h / 2.0);
        let tile_half = (self.tile / 2.0, self.tile / 2.0);
        let (tile_r, tile_top, tile_bottom, star_top, star_bottom) = match self.style {
            Style::PlayStation => (10.0 * k, [252u8, 216, 122], [196, 138, 38], [255u8, 255, 255], [244, 236, 220]),
            _ => (2.0 * k, [60, 108, 160], [24, 46, 78], STAR_TOP, STAR_BOTTOM),
        };
        let star_r = self.tile * 0.34;
        let star = star_points(tile_mid.0, tile_mid.1 + star_r * 0.06, star_r, star_r * 0.42, 0.0);
        // A gleam crossing the tile once it is in.
        let gleam = through(s, (CARD_IN, CARD_IN + 0.7));
        for y in 0..self.h {
            for x in 0..self.w {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let d = rounded(fx, fy, middle, half, radius);
                let ds = rounded(fx, fy - 4.0 * k, middle, half, radius);
                let shade = (1.0 - (ds + 1.0) / room.max(1.0)).clamp(0.0, 1.0);
                if shade > 0.0 && d > -1.0 {
                    c.put(x as i32, y as i32, [0, 0, 0], 0.5 * shade * shade * alpha);
                }
                let inside = (0.5 - d).clamp(0.0, 1.0);
                if inside <= 0.0 {
                    continue;
                }
                let a = inside * alpha;
                let down = ((fy - top) / self.card_h).clamp(0.0, 1.0);
                let across = ((fx - left) / self.card_w).clamp(0.0, 1.0);
                let ground = match self.style {
                    Style::PlayStation => mix(bg_top, bg_bottom, down),
                    _ => mix(mix(bg_top, bg_bottom, down), [22, 30, 42], across * 0.6),
                };
                c.put(x as i32, y as i32, ground, bg_alpha * a);
                match self.style {
                    // A thin line of light along the top.
                    Style::Steam | Style::Xbox => {
                        if fy - top < 1.6 * k {
                            c.put(x as i32, y as i32, [102, 176, 230], 0.55 * a * (1.0 - across * 0.7));
                        }
                    }
                    // A faint rim.
                    Style::PlayStation => {
                        let rim = (1.0 - (d + 0.8).abs()).clamp(0.0, 1.0);
                        if rim > 0.0 {
                            c.put(x as i32, y as i32, [255, 255, 255], 0.12 * rim * alpha);
                        }
                    }
                }
                let dt = rounded(fx, fy, tile_mid, tile_half, tile_r);
                let in_tile = (0.5 - dt).clamp(0.0, 1.0);
                if in_tile > 0.0 {
                    let tdown = ((fy - (tile_mid.1 - tile_half.1)) / self.tile).clamp(0.0, 1.0);
                    c.put(x as i32, y as i32, mix(tile_top, tile_bottom, tdown), in_tile * alpha);
                    let cover = star_cover(&star, fx, fy);
                    if cover > 0.0 {
                        c.put(x as i32, y as i32, mix(star_top, star_bottom, tdown), cover * in_tile * alpha);
                    }
                    if gleam > 0.0 && gleam < 1.0 {
                        let gx = tile_mid.0 - self.tile + gleam * 2.0 * self.tile;
                        let band = (fx - gx + (fy - tile_mid.1) * 0.8).abs() / (self.tile * 0.18);
                        if band < 1.0 {
                            c.put(x as i32, y as i32, [255, 255, 255], 0.35 * (1.0 - band * band) * in_tile * alpha);
                        }
                    }
                }
            }
        }
        // The lines, cut by the panel; on PlayStation's they come in a little after it.
        let card = |x: f32, y: f32| (0.5 - rounded(x, y, middle, half, radius) - 4.0 * k).clamp(0.0, 1.0);
        for (i, (layer, at)) in self.lines.iter().enumerate() {
            let a = match self.style {
                Style::PlayStation => ease_out(through(s, (0.18 + 0.06 * i as f32, 0.5 + 0.06 * i as f32))) * alpha * (1.0 - out),
                _ => alpha,
            };
            lay(&mut c, layer, left + self.text_x, top + at, a, card);
        }
        Frame { w: self.w, h: self.h, px: c.px }
    }
}

/// Eases `t` (clamped to 0..1) out: fast, then settling.
fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(4)
}

/// Eases `t` in: slow, then fast.
fn ease_in(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

/// Eases `t` out past 1 and back (a small overshoot).
fn ease_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let c = 1.9;
    1.0 + (c + 1.0) * (t - 1.0).powi(3) + c * (t - 1.0).powi(2)
}

/// How far `s` is through the span `(a, b)`, 0 to 1.
fn through(s: f32, (a, b): (f32, f32)) -> f32 {
    ((s - a) / (b - a)).clamp(0.0, 1.0)
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    [0, 1, 2].map(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8)
}

/// A toast painted for one output height: its lines on layers of their own, and its measures.
struct Layers {
    height: u32,
    /// The picture's size: the open card and the room around it (its shadow, its glow, the rise).
    w: u32,
    h: u32,
    k: f32,
    card_h: f32,
    card_w: f32,
    margin: f32,
    /// Each line: its picture, and where its top stands from the card's top.
    lines: Vec<(Canvas, f32)>,
    /// Where the lines start, from the card's left.
    text_x: f32,
}

impl Layers {
    fn paint(t: &Toast, height: u32) -> Layers {
        // Units of a 1080-line picture.
        let k = (height as f32 / 1080.0 * 1.15).max(0.5) * super::super::panels::scale();
        let detail = !t.detail.is_empty();
        let card_h = (if detail { 94.0 } else { 80.0 } * k).round();
        let margin = (30.0 * k).round();
        let text_x = card_h + 6.0 * k;
        let news = t.news.to_uppercase();
        // (text, size, weight, colour, top from the card's top)
        let mut specs = vec![
            (news.as_str(), 12.5 * k, 600, LIGHT_A, if detail { 13.0 } else { 15.0 } * k),
            (t.name.as_str(), 21.0 * k, 600, NAME, if detail { 32.0 } else { 36.0 } * k),
        ];
        if detail {
            specs.push((t.detail.as_str(), 13.5 * k, 400, DETAIL, 62.0 * k));
        }
        let mut lines = Vec::new();
        let mut longest: f32 = 0.0;
        for (text, size, weight, colour, top) in specs {
            let wide = (1300.0 * k).ceil() as u32;
            let tall = (size * 1.9).ceil() as u32;
            let mut c = Canvas::new(wide, tall);
            c.k = k;
            c.face = Face::Ui;
            let width = c.text(2.0 * k, size * 0.2, size, weight, colour, 1.0, Align::Left, text);
            longest = longest.max(width);
            let w = ((width + 6.0 * k).ceil() as u32).clamp(1, wide);
            let mut cut = Canvas::new(w, tall);
            for row in 0..tall {
                let from = (row * wide * 4) as usize;
                let to = (row * w * 4) as usize;
                cut.px[to..to + (w * 4) as usize].copy_from_slice(&c.px[from..from + (w * 4) as usize]);
            }
            lines.push((cut, top - size * 0.2));
        }
        let card_w = (text_x + longest + 30.0 * k).max(card_h * 3.2).min(1500.0 * k).round();
        let w = (card_w + 2.0 * margin).ceil() as u32;
        let h = (card_h + 2.0 * margin).ceil() as u32;
        Layers { height, w, h, k, card_h, card_w, margin, lines, text_x }
    }

    /// The toast `s` seconds into its timeline.
    fn frame(&self, s: f32) -> Frame {
        let k = self.k;
        let mut c = Canvas::new(self.w, self.h);
        // The whole rises from below as it comes and sinks as it goes, and fades with it.
        let rise = (1.0 - ease_out(through(s, RISE))) * 26.0 * k + ease_in(through(s, SINK)) * 22.0 * k;
        let fade = (through(s, (0.0, 0.22)) * (1.0 - through(s, SINK))).clamp(0.0, 1.0);
        if fade <= 0.0 {
            return Frame { w: self.w, h: self.h, px: c.px };
        }
        // The card unfolds from the medallion's width to its own, and folds back.
        let open = ease_out(through(s, UNFOLD)) * (1.0 - ease_in(through(s, FOLD)));
        let card_w = self.card_h + (self.card_w - self.card_h) * open;
        let left = self.margin + (self.card_w - card_w) / 2.0;
        let top = self.margin + rise;
        let (cx, cy) = (left + card_w / 2.0, top + self.card_h / 2.0);
        let (hw, hh) = (card_w / 2.0, self.card_h / 2.0);
        let radius = 18.0 * k;
        // The card's distance from a point (below 0 inside): a rounded box.
        let card = |x: f32, y: f32| -> f32 {
            let qx = (x - cx).abs() - (hw - radius);
            let qy = (y - cy).abs() - (hh - radius);
            (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius
        };
        // The card shows once it starts to unfold (before, the medallion is alone).
        let card_on = through(s, (UNFOLD.0 - 0.05, UNFOLD.0 + 0.12)) * (1.0 - through(s, (FOLD.1 - 0.1, FOLD.1 + 0.05))) * fade;
        // The medallion: its middle on the card's left, its size as it pops.
        let pop = ease_back(through(s, POP)) * (1.0 - ease_in(through(s, SINK)));
        let (bx, by) = (left + self.card_h / 2.0, cy);
        let outer = (self.card_h / 2.0 - 9.0 * k) * pop;
        // A glow of the light around the card, strongest as it opens.
        let glow = (0.10 + 0.22 * (1.0 - through(s, (UNFOLD.1, 2.4)))) * card_on;
        let gleam_at = through(s, GLEAM);
        let gleam_x = left - 0.3 * card_w + gleam_at * 1.6 * card_w;
        let progress = 1.0 - through(s, (UNFOLD.1, HOLD_END));
        let line_y = top + self.card_h - 5.0 * k;
        let (line_x0, line_x1) = (left + radius, left + radius + (card_w - 2.0 * radius) * progress);
        if card_on > 0.0 {
            for y in 0..self.h {
                for x in 0..self.w {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let d = card(fx, fy);
                    // Shadow below, then the glow around.
                    let ds = card(fx, fy - 7.0 * k);
                    let shade = (1.0 - (ds + 1.0) / (self.margin * 0.75)).clamp(0.0, 1.0);
                    if shade > 0.0 && d > -1.0 {
                        c.put(x as i32, y as i32, [0, 0, 0], 0.55 * shade * shade * card_on);
                    }
                    if d > -1.0 && glow > 0.0 {
                        let g = (1.0 - d / (self.margin * 0.6)).clamp(0.0, 1.0);
                        if g > 0.0 {
                            let along = ((fx - left) / card_w.max(1.0)).clamp(0.0, 1.0);
                            c.put(x as i32, y as i32, mix(LIGHT_A, LIGHT_B, along), glow * g * g * g);
                        }
                    }
                    let inside = (0.5 - d).clamp(0.0, 1.0);
                    if inside <= 0.0 {
                        continue;
                    }
                    let a = card_on * inside;
                    let down = ((fy - top) / self.card_h).clamp(0.0, 1.0);
                    c.put(x as i32, y as i32, mix(CARD_TOP, CARD_BOTTOM, down), 0.94 * a);
                    // The light pooled behind the medallion.
                    let r = ((fx - bx).powi(2) + (fy - by).powi(2)).sqrt() / (self.card_h * 1.1);
                    if r < 1.0 {
                        c.put(x as i32, y as i32, LIGHT_A, 0.16 * (1.0 - r).powi(2) * a);
                    }
                    // The gleam: a slanted band of light passing once.
                    if gleam_at > 0.0 && gleam_at < 1.0 {
                        let band = (fx - gleam_x + (fy - cy) * 0.6).abs() / (26.0 * k);
                        if band < 1.0 {
                            c.put(x as i32, y as i32, [255, 255, 255], 0.10 * (1.0 - band * band) * a);
                        }
                    }
                    // A rim: light at the top edge, faint below.
                    let rim = (1.0 - (d + 0.8).abs()).clamp(0.0, 1.0);
                    if rim > 0.0 {
                        c.put(x as i32, y as i32, [255, 255, 255], (0.28 - 0.2 * down) * rim * card_on);
                    }
                    // The line of light under the text, running down while the toast holds.
                    if progress > 0.0 && fx >= line_x0 && fx <= line_x1 {
                        let dy = (fy - line_y).abs() / (1.3 * k);
                        if dy < 1.0 {
                            let along = (fx - line_x0) / (self.card_w - 2.0 * radius).max(1.0);
                            c.put(x as i32, y as i32, mix(LIGHT_A, LIGHT_B, along), 0.9 * (1.0 - dy) * a * open);
                        }
                    }
                }
            }
        }
        // The lines, one after another, sliding in from the left, cut by the card.
        let lines_out = 1.0 - through(s, (FOLD.0 - 0.15, FOLD.0 + 0.05));
        for (i, (layer, at)) in self.lines.iter().enumerate() {
            let start = LINES_AT + i as f32 * LINE_STEP;
            let t = ease_out(through(s, (start, start + LINE_IN)));
            let alpha = t * lines_out * fade;
            if alpha <= 0.0 {
                continue;
            }
            let ox = left + self.text_x - (1.0 - t) * 14.0 * k;
            let oy = top + at;
            for ly in 0..layer.h {
                let y = (oy + ly as f32).round() as i32;
                if y < 0 || y >= self.h as i32 {
                    continue;
                }
                for lx in 0..layer.w {
                    let i = ((ly * layer.w + lx) * 4) as usize;
                    let p = &layer.px[i..i + 4];
                    if p[3] == 0 {
                        continue;
                    }
                    let x = (ox + lx as f32).round() as i32;
                    if x < 0 || x >= self.w as i32 {
                        continue;
                    }
                    let clip = (0.5 - card(x as f32 + 0.5, y as f32 + 0.5) - 6.0 * k).clamp(0.0, 1.0);
                    let a = alpha * clip;
                    if a <= 0.0 {
                        continue;
                    }
                    let o = ((y as u32 * self.w + x as u32) * 4) as usize;
                    let keep = 1.0 - f32::from(p[3]) / 255.0 * a;
                    for n in 0..4 {
                        c.px[o + n] = (f32::from(p[n]) * a + f32::from(c.px[o + n]) * keep).round().min(255.0) as u8;
                    }
                }
            }
        }
        // The pulse: a ring of light leaving the medallion as it lands.
        let pulse = through(s, PULSE);
        if pulse > 0.0 && pulse < 1.0 && outer > 0.0 {
            let r = outer + ease_out(pulse) * 30.0 * k;
            let a = 0.55 * (1.0 - pulse).powi(2) * fade;
            let thick = 2.2 * k * (1.0 - pulse) + 0.8;
            self.around(&mut c, bx, by, r + thick + 2.0, |fx, fy| {
                let d = (((fx - bx).powi(2) + (fy - by).powi(2)).sqrt() - r).abs();
                let cover = (thick - d).clamp(0.0, 1.0);
                (cover > 0.0).then(|| (mix(LIGHT_A, LIGHT_B, 0.3), a * cover))
            });
        }
        // The medallion: a ring of light turning slowly, a dark disc, a gold star turning in.
        if outer > 0.5 {
            let ring = (outer * 0.15).max(1.5);
            let turn = s * 0.9;
            let spin = (1.0 - ease_back(through(s, (0.08, 0.75)))) * -1.3;
            let star_r = (outer - ring) * 0.74;
            let star = star_points(bx, by, star_r, star_r * 0.42, spin);
            let (star_top, star_h) = (by - star_r, 2.0 * star_r);
            self.around(&mut c, bx, by, outer + 1.0, |fx, fy| {
                let (dx, dy) = (fx - bx, fy - by);
                let d = (dx * dx + dy * dy).sqrt();
                let disc = (outer + 0.5 - d).clamp(0.0, 1.0);
                if disc <= 0.0 {
                    return None;
                }
                let inner = (outer - ring + 0.5 - d).clamp(0.0, 1.0);
                // The ring's light runs round it, blue into violet.
                let angle = dy.atan2(dx) + turn;
                let ring_colour = mix(LIGHT_A, LIGHT_B, 0.5 + 0.5 * angle.sin());
                let disc_colour = mix(DISC_IN, DISC_OUT, d / outer.max(1.0));
                let base = mix(ring_colour, disc_colour, inner);
                let cover = star_cover(&star, fx, fy);
                let colour = if cover > 0.0 {
                    let star_colour = mix(STAR_TOP, STAR_BOTTOM, (fy - star_top) / star_h.max(1.0));
                    mix(base, star_colour, cover)
                } else {
                    base
                };
                Some((colour, disc * fade))
            });
        }
        Frame { w: self.w, h: self.h, px: c.px }
    }

    /// Puts what `paint` gives for each pixel within `reach` of (`x`, `y`): its colour and alpha.
    fn around(&self, c: &mut Canvas, x: f32, y: f32, reach: f32, mut paint: impl FnMut(f32, f32) -> Option<([u8; 3], f32)>) {
        let x0 = (x - reach).floor().max(0.0) as u32;
        let x1 = ((x + reach).ceil().max(0.0) as u32).min(self.w);
        let y0 = (y - reach).floor().max(0.0) as u32;
        let y1 = ((y + reach).ceil().max(0.0) as u32).min(self.h);
        for py in y0..y1 {
            for px in x0..x1 {
                if let Some((colour, a)) = paint(px as f32 + 0.5, py as f32 + 0.5) {
                    c.put(px as i32, py as i32, colour, a);
                }
            }
        }
    }
}

/// A five-pointed star's corners around (`cx`, `cy`), its points `outer` from the middle and its
/// inner corners `inner`, the first point up, turned by `turn` radians.
fn star_points(cx: f32, cy: f32, outer: f32, inner: f32, turn: f32) -> [(f32, f32); 10] {
    let mut p = [(0.0, 0.0); 10];
    for (i, q) in p.iter_mut().enumerate() {
        let angle = -std::f32::consts::FRAC_PI_2 + turn + i as f32 * std::f32::consts::PI / 5.0;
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

/// Plays a toast on the desktop, over whatever is there, at the place and the size the game's
/// picture would show it on the main screen (the launcher's "Test the popup"): the frames the game
/// draws, in a see-through window that takes no clicks. Returns when the toast has gone.
pub(crate) fn preview(style: Style, sound: bool, news: &str, name: &str, detail: &str) {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::*;
    use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    unsafe extern "system" fn procedure(w: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        // SAFETY: the system's own handling.
        unsafe { DefWindowProcW(w, m, wp, lp) }
    }

    let t = Toast { style, sound, news: news.to_owned(), name: name.to_owned(), detail: detail.to_owned() };
    let anchor = Painted::paint(&t, 1080).anchor();
    // SAFETY: plain Win32 calls on this thread's own window; the bitmap is ours and freed below.
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN).max(1) as u32, GetSystemMetrics(SM_CYSCREEN).max(1) as u32);
        let class: Vec<u16> = "LarpAchievementPreview\0".encode_utf16().collect();
        let instance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let window = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            1,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if window.is_null() {
            return;
        }
        ShowWindow(window, SW_SHOWNOACTIVATE);
        let screen = GetDC(std::ptr::null_mut());
        let memory = CreateCompatibleDC(screen);
        play(&t, || sh, |frame| {
            let mut message: MSG = std::mem::zeroed();
            while PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            let Some(f) = frame else { return };
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: f.w as i32,
                    biHeight: -(f.h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..std::mem::zeroed()
                },
                ..std::mem::zeroed()
            };
            let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
            if bitmap.is_null() || bits.is_null() {
                return;
            }
            // RGBA premultiplied to the BGRA the window takes.
            let out = std::slice::from_raw_parts_mut(bits.cast::<u8>(), f.px.len());
            for (o, p) in out.chunks_exact_mut(4).zip(f.px.chunks_exact(4)) {
                o.copy_from_slice(&[p[2], p[1], p[0], p[3]]);
            }
            let old = SelectObject(memory, bitmap);
            let (x, y) = place_at(anchor, f.w, f.h, sw, sh);
            let at = POINT { x: x as i32, y: y as i32 };
            let size = SIZE { cx: f.w as i32, cy: f.h as i32 };
            let from = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
            UpdateLayeredWindow(window, screen, &at, &size, memory, &from, 0, &blend, ULW_ALPHA);
            SelectObject(memory, old);
            DeleteObject(bitmap);
        });
        DeleteDC(memory);
        ReleaseDC(std::ptr::null_mut(), screen);
        DestroyWindow(window);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_star_covers_its_middle_and_not_its_corners() {
        let star = star_points(50.0, 50.0, 40.0, 16.0, 0.0);
        assert_eq!(Style::named("ps5"), Style::PlayStation);
        assert_eq!(Style::named("Xbox"), Style::Xbox);
        assert_eq!(Style::named(""), Style::Steam);
        assert_eq!(star_cover(&star, 50.0, 50.0), 1.0);
        assert_eq!(star_cover(&star, 5.0, 5.0), 0.0);
        assert_eq!(star_cover(&star, 95.0, 95.0), 0.0);
    }

    #[test]
    fn easings_start_at_zero_and_end_at_one() {
        for f in [ease_out, ease_in, ease_back] {
            assert!(f(0.0).abs() < 1e-5);
            assert!((f(1.0) - 1.0).abs() < 1e-5);
        }
        assert!(ease_back(0.7) > 1.0);
    }

    /// The toast's frames, written where `LARP_PANEL_PICTURES` says as numbered pictures at 60 a
    /// second (nothing is written without it), for a film of it.
    #[test]
    fn pictures() {
        let Some(dir) = std::env::var_os("LARP_PANEL_PICTURES") else {
            return;
        };
        for style in [Style::Steam, Style::PlayStation, Style::Xbox] {
            let t = Toast {
                style,
                sound: false,
                news: "Conquista desbloqueada".into(),
                name: "Bem-vindo a Leonida".into(),
                detail: "Termine o prólogo da história.".into(),
            };
            let l = Painted::paint(&t, 1080);
            let mut n = 0;
            let mut s = 0.0;
            while s < l.end() {
                let f = l.frame(s);
                let (x, y) = place_at(l.anchor(), f.w, f.h, 1920, 1080);
                let mut out = format!("P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", f.w, f.h).into_bytes();
                out.extend(super::super::straight(&f.px).iter().flatten());
                let name = format!("{style:?}-{x}-{y}-f{n:04}.pam").to_lowercase();
                std::fs::write(std::path::Path::new(&dir).join(name), out).expect("written");
                n += 1;
                s += 1.0 / 60.0;
            }
        }
    }
}
