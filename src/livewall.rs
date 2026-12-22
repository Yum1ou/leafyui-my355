//! Animated wallpaper (experimental). Drawn over the static wallpaper on the
//! home screen only, at 20 fps, and it freezes 30 s after the last input so it
//! costs nothing while the console just sits there.
//!
//! Styles:
//!  * shapes – a few big Material shapes drifting and turning slowly (Pixel-like)
//!  * rain   – thin diagonal streaks
//!  * snow   – soft flakes swaying down
//!  * dots   – a dot matrix with a travelling wave of light (Nothing-like)
//!  * sway   – leaves swaying as they fall (LeafyUI)
//!  * fireflies – warm points wandering and glowing
//!  * bubbles – thin rings rising and wobbling
//!  * stars  – a twinkling sky, now and then a shooting star
//!  * aurora – soft ribbons of light waving across the top
//!  * petals – cherry blossom petals tumbling down
//!  * xmb    – a silky sheet of lines swaying across the middle (console-menu like)
//!  * xmb_classic – the same with a glow band and drifting sparkles
//!  * glass  – big frosted panes floating, their edges catching the light
use crate::gfx::{alpha, rect, Shape, Surface, SHAPE_SEQ};
use crate::theme::Theme;
use crate::util::now_ms;
use crate::{H, W};

const AWAKE_MS: u64 = 30_000;

#[derive(Clone, Copy, PartialEq)]
enum Style {
    Shapes,
    Rain,
    Snow,
    Dots,
    Sway,
    Fireflies,
    Bubbles,
    Stars,
    Aurora,
    Petals,
    Xmb,
    XmbClassic,
    Glass,
}

#[derive(Clone, Copy)]
struct P {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    r: f32,
    rot: f32,
    vr: f32,
    phase: f32,
    kind: usize,
}

pub struct LiveWall {
    style: Style,
    ps: Vec<P>,
    t: f32,
    last_wake: u64,
    cols: [u32; 4],
    fg: u32,
    /// shapes and panes drawn once and moved as pictures, redrawn only when
    /// their turn or morph has visibly changed: (picture, rot, morph)
    sprites: std::cell::RefCell<Vec<Option<(Surface, f32, f32)>>>,
}

struct Rng(u32);
impl Rng {
    fn f(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1u32 << 24) as f32
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.f()
    }
}

impl LiveWall {
    pub fn new(id: &str, th: &Theme) -> Option<LiveWall> {
        let style = match id {
            "shapes" => Style::Shapes,
            "rain" => Style::Rain,
            "snow" => Style::Snow,
            "dots" => Style::Dots,
            "sway" => Style::Sway,
            "fireflies" => Style::Fireflies,
            "bubbles" => Style::Bubbles,
            "stars" => Style::Stars,
            "aurora" => Style::Aurora,
            "petals" => Style::Petals,
            "xmb" => Style::Xmb,
            "xmb_classic" => Style::XmbClassic,
            "glass" => Style::Glass,
            _ => return None,
        };
        let mut rng = Rng(0x9E3779B9);
        let n = match style {
            Style::Shapes => 6,
            Style::Rain => 46,
            Style::Snow => 40,
            Style::Dots => 0,
            Style::Sway => 9,
            Style::Fireflies => 14,
            Style::Bubbles => 16,
            Style::Stars => 60,
            Style::Aurora => 3,
            Style::Petals => 14,
            Style::Xmb => 0,
            Style::XmbClassic => 22,
            Style::Glass => 5,
        };
        let mut ps = Vec::with_capacity(n);
        for i in 0..n {
            let p = match style {
                Style::Shapes => P {
                    x: rng.range(0.0, W as f32),
                    y: rng.range(0.0, H as f32),
                    vx: rng.range(-9.0, 9.0),
                    vy: rng.range(-7.0, 7.0),
                    r: rng.range(34.0, 70.0),
                    rot: rng.range(0.0, 6.28),
                    vr: rng.range(-0.25, 0.25),
                    phase: rng.range(0.0, 6.28),
                    kind: i % SHAPE_SEQ.len(),
                },
                Style::Rain => P { x: rng.range(-100.0, W as f32), y: rng.range(-H as f32, H as f32), vx: 90.0, vy: rng.range(520.0, 760.0), r: rng.range(10.0, 22.0), rot: 0.0, vr: 0.0, phase: 0.0, kind: (rng.f() * 3.0) as usize },
                Style::Snow => P { x: rng.range(0.0, W as f32), y: rng.range(-20.0, H as f32), vx: 0.0, vy: rng.range(18.0, 46.0), r: rng.range(1.2, 3.6), rot: 0.0, vr: 0.0, phase: rng.range(0.0, 6.28), kind: 0 },
                Style::Sway => P { x: rng.range(0.0, W as f32), y: rng.range(-60.0, H as f32), vx: 0.0, vy: rng.range(16.0, 30.0), r: rng.range(16.0, 30.0), rot: 0.0, vr: rng.range(0.6, 1.1), phase: rng.range(0.0, 6.28), kind: i % 4 },
                Style::Fireflies => P { x: rng.range(0.0, W as f32), y: rng.range(60.0, H as f32), vx: rng.range(-12.0, 12.0), vy: rng.range(-10.0, 10.0), r: rng.range(2.6, 4.4), rot: 0.0, vr: rng.range(0.6, 1.4), phase: rng.range(0.0, 6.28), kind: i % 2 },
                Style::Bubbles => P { x: rng.range(0.0, W as f32), y: rng.range(0.0, H as f32 + 80.0), vx: 0.0, vy: rng.range(-34.0, -14.0), r: rng.range(6.0, 22.0), rot: 0.0, vr: rng.range(0.8, 1.6), phase: rng.range(0.0, 6.28), kind: i % 3 },
                Style::Stars => P { x: rng.range(0.0, W as f32), y: rng.range(0.0, H as f32), vx: 0.0, vy: 0.0, r: rng.range(0.6, 1.8), rot: 0.0, vr: rng.range(0.5, 2.2), phase: rng.range(0.0, 6.28), kind: 0 },
                Style::Aurora => P { x: 0.0, y: 70.0 + i as f32 * 46.0, vx: 0.0, vy: 0.0, r: 60.0 - i as f32 * 12.0, rot: 0.0, vr: 0.25 + i as f32 * 0.09, phase: i as f32 * 2.1, kind: i },
                Style::Petals => P { x: rng.range(0.0, W as f32), y: rng.range(-40.0, H as f32), vx: rng.range(10.0, 28.0), vy: rng.range(22.0, 44.0), r: rng.range(15.0, 24.0), rot: rng.range(0.0, 6.28), vr: rng.range(0.9, 2.2), phase: rng.range(0.0, 6.28), kind: i % 3 },
                Style::XmbClassic => P { x: rng.range(0.0, W as f32), y: rng.range(140.0, 360.0), vx: rng.range(6.0, 16.0), vy: 0.0, r: rng.range(0.8, 1.8), rot: 0.0, vr: rng.range(0.6, 1.8), phase: rng.range(0.0, 6.28), kind: 0 },
                Style::Glass => P { x: rng.range(0.0, W as f32), y: rng.range(0.0, H as f32), vx: rng.range(-7.0, 7.0), vy: rng.range(-5.0, 5.0), r: rng.range(60.0, 120.0), rot: 0.0, vr: rng.range(0.1, 0.3), phase: rng.range(0.0, 6.28), kind: i % 3 },
                Style::Dots | Style::Xmb => unreachable!(),
            };
            ps.push(p);
        }
        Some(LiveWall {
            style,
            ps,
            t: 0.0,
            last_wake: now_ms(),
            cols: [th.primary_container, th.tertiary_container, th.secondary_container, th.primary],
            fg: if th.dark { 0xFFFFFFFF } else { th.on_surface },
            sprites: std::cell::RefCell::new((0..n).map(|_| None).collect()),
        })
    }

    pub fn wake(&mut self) {
        self.last_wake = now_ms();
    }

    pub fn awake(&self) -> bool {
        now_ms() - self.last_wake < AWAKE_MS
    }

    pub fn step(&mut self, dt: f32) -> bool {
        let dt = dt.min(0.1);
        self.t += dt;
        let (w, h) = (W as f32, H as f32);
        let t = self.t;
        for p in self.ps.iter_mut() {
            match self.style {
                Style::Shapes => {
                    p.x += p.vx * dt;
                    p.y += p.vy * dt;
                    p.rot += p.vr * dt;
                    if p.x < -p.r || p.x > w + p.r {
                        p.vx = -p.vx;
                    }
                    if p.y < -p.r || p.y > h + p.r {
                        p.vy = -p.vy;
                    }
                }
                Style::Rain => {
                    p.x += p.vx * dt;
                    p.y += p.vy * dt;
                    if p.y > h + 30.0 {
                        p.y -= h + 60.0;
                        p.x = (p.x * 7.13 + 91.0) % (w + 100.0) - 100.0;
                    }
                }
                Style::Snow => {
                    p.y += p.vy * dt;
                    p.x += (t * 0.9 + p.phase).sin() * 14.0 * dt;
                    if p.y > h + 6.0 {
                        p.y = -6.0;
                        p.x = (p.x * 3.7 + 53.0) % w;
                    }
                }
                Style::Sway => {
                    p.y += p.vy * dt;
                    p.rot = (t * p.vr + p.phase).sin() * 0.7;
                    p.x += (t * p.vr + p.phase).cos() * 26.0 * dt;
                    if p.y > h + p.r * 2.0 {
                        p.y = -p.r * 2.0;
                        p.x = (p.x * 5.3 + 77.0) % w;
                    }
                }
                Style::Fireflies => {
                    // wander: the heading turns slowly and differently for each
                    let a = (t * 0.4 * p.vr + p.phase).sin() * 2.4 + p.phase;
                    p.x += a.cos() * 16.0 * dt + p.vx * 0.2 * dt;
                    p.y += a.sin() * 12.0 * dt + p.vy * 0.2 * dt;
                    if p.x < -10.0 { p.x = w + 10.0 }
                    if p.x > w + 10.0 { p.x = -10.0 }
                    if p.y < 40.0 || p.y > h + 10.0 {
                        p.vy = -p.vy;
                        p.y = p.y.clamp(40.0, h + 10.0);
                    }
                }
                Style::Bubbles => {
                    p.y += p.vy * dt;
                    p.x += (t * p.vr + p.phase).sin() * 10.0 * dt;
                    if p.y < -p.r * 2.0 {
                        p.y = h + p.r * 2.0;
                        p.x = (p.x * 4.1 + 61.0) % w;
                    }
                }
                Style::Stars => {}
                Style::Aurora => {}
                Style::Petals => {
                    p.y += p.vy * dt;
                    p.x += (p.vx + (t * 0.8 + p.phase).sin() * 18.0) * dt;
                    p.rot += p.vr * dt;
                    if p.y > h + 20.0 || p.x > w + 20.0 {
                        p.y = -20.0;
                        p.x = (p.x * 3.3 + 41.0) % w - 60.0;
                    }
                }
                Style::XmbClassic => {
                    p.x += p.vx * dt;
                    if p.x > w + 4.0 {
                        p.x = -4.0;
                    }
                }
                Style::Glass => {
                    p.x += p.vx * dt;
                    p.y += p.vy * dt;
                    if p.x < -p.r || p.x > w + p.r {
                        p.vx = -p.vx;
                    }
                    if p.y < -p.r * 0.6 || p.y > h + p.r * 0.6 {
                        p.vy = -p.vy;
                    }
                }
                Style::Dots | Style::Xmb => {}
            }
        }
        true
    }

    pub fn draw(&self, fb: &mut Surface) {
        let t = self.t;
        match self.style {
            Style::Shapes => {
                for (i, p) in self.ps.iter().enumerate() {
                    let k = SHAPE_SEQ[p.kind];
                    // slow morph between neighbouring shapes
                    let k2 = SHAPE_SEQ[(p.kind + 1) % SHAPE_SEQ.len()];
                    let m = 0.5 - 0.5 * (t * 0.15 + p.phase).cos();
                    let mut sp = self.sprites.borrow_mut();
                    let stale = match &sp[i] {
                        Some((_, rot, mm)) => (rot - p.rot).abs() > 0.012 || (mm - m).abs() > 0.015,
                        None => true,
                    };
                    let size = (p.r * 2.0 + 6.0).ceil() as i32;
                    if stale {
                        let mut img = Surface::new(size, size);
                        let c = size as f32 / 2.0;
                        img.shape(c, c, p.r, k, m, k2, p.rot, alpha(self.cols[i % 4], 70));
                        sp[i] = Some((img, p.rot, m));
                    }
                    if let Some((img, _, _)) = &sp[i] {
                        fb.blit(img, (p.x - size as f32 / 2.0).round() as i32, (p.y - size as f32 / 2.0).round() as i32, 255);
                    }
                }
            }
            Style::Rain => {
                for p in &self.ps {
                    let a = [38, 54, 72][p.kind];
                    let len = p.r as i32;
                    // a streak: short run of 2px dots along the fall direction
                    let (dx, dy) = (p.vx / p.vy, 1.0);
                    for s in 0..len / 2 {
                        let f = s as f32 * 2.0;
                        let x = (p.x - dx * f) as i32;
                        let y = (p.y - dy * f) as i32;
                        fb.fill(rect(x, y, 1, 2), alpha(self.fg, a * (len / 2 - s) / (len / 2)));
                    }
                }
            }
            Style::Snow => {
                for p in &self.ps {
                    let a = (60.0 + p.r * 30.0) as i32;
                    let d = (p.r * 2.0) as i32;
                    fb.rrect1(rect(p.x as i32 - d / 2, p.y as i32 - d / 2, d.max(2), d.max(2)), p.r, alpha(self.fg, a.min(170)));
                }
            }
            Style::Dots => {
                let step = 24;
                let cx = W as f32 * (0.5 + 0.35 * (t * 0.13).cos());
                let cy = H as f32 * (0.5 + 0.3 * (t * 0.17).sin());
                let mut y = step / 2;
                while y < H {
                    let mut x = step / 2;
                    while x < W {
                        let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                        let wv = ((d * 0.035 - t * 2.2).sin() * 0.5 + 0.5).powi(3);
                        let a = (10.0 + 90.0 * wv) as i32;
                        let s = if wv > 0.6 { 4 } else { 3 };
                        fb.rrect1(rect(x - s / 2, y - s / 2, s, s), s as f32 / 2.0, alpha(self.fg, a));
                        x += step;
                    }
                    y += step;
                }
            }
            Style::Sway => {
                for p in &self.ps {
                    let c1 = alpha(self.cols[p.kind % 4], 120);
                    let c2 = alpha(self.cols[(p.kind + 1) % 4], 120);
                    crate::widgets::leaf_rot(fb, p.x, p.y, p.r, p.rot, c1, c2);
                }
            }
            Style::Fireflies => {
                for p in &self.ps {
                    let pulse = 0.5 + 0.5 * (t * 1.7 * p.vr + p.phase).sin();
                    let c = if p.kind == 0 { 0xFFFFE08A } else { self.cols[3] };
                    // glow, then the bright core
                    fb.shape(p.x, p.y, p.r * 3.0, Shape::Circle, 0.0, Shape::Circle, 0.0, alpha(c, (46.0 * pulse) as i32));
                    fb.shape(p.x, p.y, p.r, Shape::Circle, 0.0, Shape::Circle, 0.0, alpha(c, (90.0 + 150.0 * pulse) as i32));
                }
            }
            Style::Bubbles => {
                for p in &self.ps {
                    let r = p.r * (1.0 + 0.05 * (t * 3.0 + p.phase).sin());
                    let c = self.cols[p.kind];
                    let d = (r * 2.0) as i32;
                    let b = rect(p.x as i32 - d / 2, p.y as i32 - d / 2, d, d);
                    fb.ring(b, r, 1.6, alpha(self.fg, 70));
                    fb.shape(p.x, p.y, r - 1.0, Shape::Circle, 0.0, Shape::Circle, 0.0, alpha(c, 26));
                    // a little highlight at the top left
                    fb.shape(p.x - r * 0.38, p.y - r * 0.38, (r * 0.18).max(1.2), Shape::Circle, 0.0, Shape::Circle, 0.0, alpha(self.fg, 110));
                }
            }
            Style::Stars => {
                for p in &self.ps {
                    let tw = 0.55 + 0.45 * (t * p.vr + p.phase).sin();
                    let a = (40.0 + 170.0 * tw * (p.r / 1.8)) as i32;
                    let d = (p.r * 2.0).max(1.0) as i32;
                    fb.rrect1(rect(p.x as i32, p.y as i32, d, d), d as f32 / 2.0, alpha(self.fg, a.min(220)));
                }
                // a shooting star every ~9 s, over 0.9 s
                let cyc = t % 9.0;
                if cyc < 0.9 {
                    let k = cyc / 0.9;
                    let n = (t / 9.0) as u32;
                    let sx = 80.0 + ((n * 197) % 400) as f32;
                    let sy = 40.0 + ((n * 71) % 120) as f32;
                    let (hx, hy) = (sx + k * 260.0, sy + k * 110.0);
                    let fade = (1.0 - k) * (k * 6.0).min(1.0);
                    for s in 0..24 {
                        let f = s as f32 * 3.0;
                        let x = hx - f * 0.92;
                        let y = hy - f * 0.39;
                        let a = (fade * 220.0 * (1.0 - s as f32 / 24.0)) as i32;
                        fb.fill(rect(x as i32, y as i32, 2, 2), alpha(self.fg, a));
                    }
                }
            }
            Style::Aurora => {
                for p in &self.ps {
                    let c = crate::gfx::mix(self.cols[(p.kind + 3) % 4] | 0xFF000000, [0xFF7CF5C8, 0xFF8AB4FF, 0xFFE3A8FF][p.kind % 3], 0.7);
                    let mut x = 0;
                    while x < W {
                        let xf = x as f32;
                        let y = p.y + (xf * 0.011 + t * p.vr + p.phase).sin() * 22.0 + (xf * 0.004 - t * 0.17).sin() * 30.0;
                        let hgt = p.r * (0.7 + 0.3 * (xf * 0.02 + t * 0.6 + p.phase).sin());
                        let a = 120.0 + 60.0 * (xf * 0.006 + t * 0.3 + p.phase).sin();
                        // a curtain: faint at the top, brightest low down, a short fall-off below
                        let (y0, y1, y2, y3) = ((y - hgt) as i32, (y - hgt * 0.25) as i32, y as i32, (y + hgt * 0.4) as i32);
                        fb.vgradient(rect(x, y0, 6, y1 - y0), alpha(c, 0), alpha(c, (a * 0.6) as i32));
                        fb.vgradient(rect(x, y1, 6, y2 - y1), alpha(c, (a * 0.6) as i32), alpha(c, a as i32));
                        fb.vgradient(rect(x, y2, 6, y3 - y2), alpha(c, a as i32), alpha(c, 0));
                        x += 6;
                    }
                }
            }
            Style::Petals => {
                for p in &self.ps {
                    let pink = [0xFFFFC1D9, 0xFFFFD7E6, 0xFFF7A8C8][p.kind];
                    // a petal turning in 3D: its width breathes with the spin
                    let wq = (p.rot).cos().abs().max(0.25);
                    let c2 = crate::gfx::mix(pink, 0xFFFFFFFF, 0.35);
                    crate::widgets::leaf_rot(fb, p.x, p.y, p.r * (0.6 + 0.4 * wq), p.rot * 0.6, alpha(pink, 170), alpha(c2, 170));
                }
            }
            Style::Xmb | Style::XmbClassic => {
                let classic = self.style == Style::XmbClassic;
                let cy = H as f32 * 0.52;
                // the sheet's middle line and its spread, both swaying slowly
                let mid = |x: f32| cy + (x * 0.0062 + t * 0.32).sin() * 34.0 + (x * 0.0021 - t * 0.21).sin() * 22.0;
                let spread = |x: f32| 14.0 + 26.0 * (0.5 + 0.5 * (x * 0.0045 + t * 0.27 + 1.3).sin());
                if classic {
                    // a soft glow band behind the lines
                    let mut x = 0;
                    while x < W {
                        let (m, s) = (mid(x as f32), spread(x as f32) * 2.2);
                        fb.vgradient(rect(x, (m - s) as i32, 8, s as i32), alpha(self.fg, 0), alpha(self.fg, 36));
                        fb.vgradient(rect(x, m as i32, 8, s as i32), alpha(self.fg, 36), alpha(self.fg, 0));
                        x += 8;
                    }
                }
                const LINES: i32 = 14;
                for l in 0..LINES {
                    let k = l as f32 / (LINES - 1) as f32 * 2.0 - 1.0;
                    let ph = l as f32 * 0.21;
                    let a = (if classic { 115.0 } else { 100.0 } * (1.0 - k.abs() * 0.65)) as i32;
                    let c = alpha(self.fg, a);
                    let mut x = 0;
                    while x < W {
                        let xf = x as f32;
                        let y = mid(xf) + k * spread(xf) + (xf * 0.011 + t * 0.5 + ph).sin() * 3.0;
                        fb.fill(rect(x, y as i32, 2, 1), c);
                        x += 2;
                    }
                }
                for p in &self.ps {
                    let tw = 0.5 + 0.5 * (t * p.vr * 2.0 + p.phase).sin();
                    let y = p.y + (p.x * 0.01 + t * 0.4 + p.phase).sin() * 8.0;
                    let d = (p.r * 2.0).max(2.0) as i32;
                    fb.rrect1(rect(p.x as i32, y as i32, d, d), d as f32 / 2.0, alpha(self.fg, (60.0 + 170.0 * tw) as i32));
                }
            }
            Style::Glass => {
                let mut sp = self.sprites.borrow_mut();
                for (i, p) in self.ps.iter().enumerate() {
                    if sp[i].is_none() {
                        let mut img = Surface::new((p.r * 2.0) as i32 + 4, (p.r * 2.0 * 0.72) as i32 + 4);
                        pane(&mut img, p, self.cols[p.kind], self.fg);
                        sp[i] = Some((img, 0.0, 0.0));
                    }
                    if let Some((img, _, _)) = &sp[i] {
                        fb.blit(img, p.x as i32 - img.w / 2, p.y as i32 - img.h / 2, 255);
                    }
                }
            }
        }
        let _ = Shape::Circle;
    }
}

/// One frosted pane into its own picture: a light tint, a thin rim, the rim
/// brighter at the top left where the light comes from.
fn pane(img: &mut Surface, p: &P, col: u32, fg: u32) {
    let s = (p.r * 2.0) as i32;
    let r = rect(2, 2, s, (s as f32 * 0.72) as i32);
    let rad = s as f32 * 0.22;
    img.rrect1(r, rad, alpha(crate::gfx::mix(col | 0xFF000000, fg | 0xFF000000, 0.25), 48));
    img.ring(r, rad, 1.2, alpha(fg, 46));
    img.clip = rect(r.x, r.y, r.w / 2, r.h / 2);
    img.ring(r, rad, 1.6, alpha(fg, 90));
    img.reset_clip();
}

#[cfg(test)]
mod tests {
    #[test]
    fn aurora_draws() {
        let th = crate::theme::build(crate::theme::DEFAULT_SEED, "expressive", crate::theme::ThemeMode::Dark, 0);
        let mut l = super::LiveWall::new("aurora", &th).unwrap();
        l.step(0.5);
        let mut fb = crate::gfx::Surface::new(crate::W, crate::H);
        l.draw(&mut fb);
        let n = fb.px.iter().filter(|&&p| p != 0).count();
        println!("aurora nonzero px: {n}, ps={}", l.ps.len());
    }
}

