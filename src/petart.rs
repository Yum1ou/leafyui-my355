//! Leafcia drawn from simple soft shapes (ellipses, leaves, rounded triangles),
//! flat tonal colors from the theme, the way Material illustrations are made:
//! no outlines, no gradients, one highlight in each eye. Everything is a
//! signed distance in "unit" space (the fox fits in -1..1), so any size is
//! sharp and the edges are anti-aliased.
use crate::gfx::{pm, Surface};
use crate::theme::Theme;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Face {
    Open,
    Happy,
    Asleep,
    Sad,
}

#[derive(Clone, Copy, Debug)]
pub struct Pose {
    /// 0 open .. 1 closed
    pub blink: f32,
    /// tail sway (radians)
    pub tail: f32,
    /// ear twitch (radians, the right ear more)
    pub ears: f32,
    /// breathing: 0..1
    pub breath: f32,
    pub face: Face,
    /// head tilt (radians)
    pub tilt: f32,
}

impl Default for Pose {
    fn default() -> Pose {
        Pose { blink: 0.0, tail: 0.0, ears: 0.0, breath: 0.0, face: Face::Open, tilt: 0.0 }
    }
}

type V = (f32, f32);

fn rot(p: V, a: f32) -> V {
    let (s, c) = a.sin_cos();
    (p.0 * c - p.1 * s, p.0 * s + p.1 * c)
}
fn sub(a: V, b: V) -> V {
    (a.0 - b.0, a.1 - b.1)
}
fn len(a: V) -> f32 {
    (a.0 * a.0 + a.1 * a.1).sqrt()
}
fn dot(a: V, b: V) -> f32 {
    a.0 * b.0 + a.1 * b.1
}

#[derive(Clone, Copy)]
enum Sd {
    Ellipse { c: V, r: V, a: f32 },
    /// pointed both ends, along its own x axis
    Leaf { c: V, l: f32, w: f32, a: f32 },
    Capsule { a: V, b: V, r: f32 },
    Tri { p: [V; 3], round: f32 },
}

impl Sd {
    fn dist(&self, p: V) -> f32 {
        match *self {
            Sd::Ellipse { c, r, a } => {
                let q = rot(sub(p, c), -a);
                let k = len((q.0 / r.0, q.1 / r.1));
                (k - 1.0) * r.0.min(r.1)
            }
            Sd::Leaf { c, l, w, a } => {
                // a vesica: two big circles meeting at the tips
                let q = rot(sub(p, c), -a);
                let (x, y) = (q.1.abs(), q.0.abs());
                let r = (l * l + w * w) / (2.0 * w);
                let d = r - w;
                let b = l;
                if (y - b) * d > x * b {
                    len((x, y - b))
                } else {
                    len((x + d, y)) - r
                }
            }
            Sd::Capsule { a, b, r } => {
                let pa = sub(p, a);
                let ba = sub(b, a);
                let h = (dot(pa, ba) / dot(ba, ba)).clamp(0.0, 1.0);
                len(sub(pa, (ba.0 * h, ba.1 * h))) - r
            }
            Sd::Tri { p: t, round } => {
                // exact triangle distance (Inigo Quilez), minus the rounding
                let e = [sub(t[1], t[0]), sub(t[2], t[1]), sub(t[0], t[2])];
                let v = [sub(p, t[0]), sub(p, t[1]), sub(p, t[2])];
                let mut dmin = f32::MAX;
                for i in 0..3 {
                    let h = (dot(v[i], e[i]) / dot(e[i], e[i])).clamp(0.0, 1.0);
                    let q = sub(v[i], (e[i].0 * h, e[i].1 * h));
                    dmin = dmin.min(dot(q, q));
                }
                let s = (e[0].0 * e[2].1 - e[0].1 * e[2].0).signum();
                let mut inside = true;
                for i in 0..3 {
                    let cr = s * (v[i].0 * e[i].1 - v[i].1 * e[i].0);
                    if cr > 0.0 {
                        inside = false;
                    }
                }
                let d = dmin.sqrt();
                (if inside { -d } else { d }) - round
            }
        }
    }

    /// Rough bounds in unit space.
    fn bounds(&self) -> (V, V) {
        match *self {
            Sd::Ellipse { c, r, .. } => {
                let m = r.0.max(r.1);
                ((c.0 - m, c.1 - m), (c.0 + m, c.1 + m))
            }
            Sd::Leaf { c, l, .. } => ((c.0 - l, c.1 - l), (c.0 + l, c.1 + l)),
            Sd::Capsule { a, b, r } => ((a.0.min(b.0) - r, a.1.min(b.1) - r), (a.0.max(b.0) + r, a.1.max(b.1) + r)),
            Sd::Tri { p, round } => {
                let xs = p.iter().map(|q| q.0);
                let ys = p.iter().map(|q| q.1);
                let (x0, x1) = xs.clone().fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
                let (y0, y1) = ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
                ((x0 - round, y0 - round), (x1 + round, y1 + round))
            }
        }
    }
}

struct Canvas<'a> {
    s: &'a mut Surface,
    cx: f32,
    cy: f32,
    k: f32,
}

impl Canvas<'_> {
    fn paint(&mut self, sd: Sd, c: u32) {
        let ((x0, y0), (x1, y1)) = sd.bounds();
        let px0 = ((self.cx + x0 * self.k).floor() as i32 - 1).max(0);
        let py0 = ((self.cy + y0 * self.k).floor() as i32 - 1).max(0);
        let px1 = ((self.cx + x1 * self.k).ceil() as i32 + 1).min(self.s.w - 1);
        let py1 = ((self.cy + y1 * self.k).ceil() as i32 + 1).min(self.s.h - 1);
        let c = pm(c);
        let inv = 1.0 / self.k;
        for py in py0..=py1 {
            let uy = (py as f32 + 0.5 - self.cy) * inv;
            for px in px0..=px1 {
                let ux = (px as f32 + 0.5 - self.cx) * inv;
                let d = sd.dist((ux, uy)) * self.k;
                let a = (0.5 - d).clamp(0.0, 1.0);
                if a > 0.0 {
                    self.s.blend_px(px, py, c, (a * 255.0) as i32);
                }
            }
        }
    }
}

pub struct Colors {
    fur: u32,
    fur_dark: u32,
    cream: u32,
    ear_in: u32,
    leaf: u32,
    vein: u32,
    ink: u32,
    blush: u32,
}

/// Her own tonal colors: hues from the theme (fur from primary, the leaves
/// from tertiary) but always with enough chroma to read as a little fox, and
/// fixed tones, so she looks the same in light and dark mode. A grey theme
/// gets a fox orange and a leaf green.
pub fn colors(th: &Theme) -> Colors {
    use material_colors::color::Rgb;
    use material_colors::hct::Hct;
    use material_colors::palette::TonalPalette;
    thread_local! {
        static CACHE: std::cell::RefCell<Option<(u64, [u32; 8])>> = const { std::cell::RefCell::new(None) };
    }
    let key = (th.primary as u64) << 32 | th.tertiary as u64;
    if let Some(c) = CACHE.with(|c| c.borrow().as_ref().filter(|(k, _)| *k == key).map(|(_, v)| *v)) {
        return Colors { fur: c[0], fur_dark: c[1], cream: c[2], ear_in: c[3], leaf: c[4], vein: c[5], ink: c[6], blush: c[7] };
    }
    let hct = |c: u32| Hct::new(Rgb::new((c >> 16) as u8, (c >> 8) as u8, c as u8));
    let p = hct(th.primary);
    let t = hct(th.tertiary);
    let fur_h = if p.get_chroma() < 10.0 { 55.0 } else { p.get_hue() };
    let leaf_h = if t.get_chroma() < 10.0 { 135.0 } else { t.get_hue() };
    let tone = |h: f64, c: f64, t: i32| -> u32 {
        let r = TonalPalette::from_hue_and_chroma(h, c).tone(t);
        0xFF000000 | (r.red as u32) << 16 | (r.green as u32) << 8 | r.blue as u32
    };
    let v = [
        tone(fur_h, 48.0, 72),
        tone(fur_h, 44.0, 60),
        tone(fur_h, 12.0, 96),
        tone((fur_h + 335.0) % 360.0, 34.0, 84),
        tone(leaf_h, 42.0, 70),
        tone(leaf_h, 36.0, 48),
        tone(fur_h, 14.0, 16),
        (0x78 << 24) | (tone(15.0, 56.0, 70) & 0xFFFFFF),
    ];
    CACHE.with(|c| *c.borrow_mut() = Some((key, v)));
    Colors { fur: v[0], fur_dark: v[1], cream: v[2], ear_in: v[3], leaf: v[4], vein: v[5], ink: v[6], blush: v[7] }
}

/// Draw Leafcia into `fb`, centered at (cx, cy), `size` px tall.
pub fn draw(fb: &mut Surface, cx: f32, cy: f32, size: f32, pose: &Pose, th: &Theme) {
    let col = colors(th);
    let k = size / 2.1;
    let mut cv = Canvas { s: fb, cx, cy, k };
    let br = pose.breath * 0.018;
    // tail: a big leaf behind her, swaying from its base
    let base = (0.28, 0.62);
    let ta = -1.05 + pose.tail;
    let tip_dir = rot((1.0, 0.0), ta);
    let tc = (base.0 + tip_dir.0 * 0.44, base.1 + tip_dir.1 * 0.44);
    cv.paint(Sd::Leaf { c: tc, l: 0.46, w: 0.21, a: ta }, col.leaf);
    let tip = (base.0 + tip_dir.0 * 0.86, base.1 + tip_dir.1 * 0.86);
    cv.paint(Sd::Capsule { a: (base.0 + tip_dir.0 * 0.1, base.1 + tip_dir.1 * 0.1), b: tip, r: 0.014 }, col.vein);
    for f in [0.35f32, 0.55, 0.72] {
        let at = (base.0 + tip_dir.0 * (0.1 + f * 0.7), base.1 + tip_dir.1 * (0.1 + f * 0.7));
        for side in [-1.0f32, 1.0] {
            let d = rot(tip_dir, side * 0.75);
            let l = 0.13 * (1.1 - f);
            cv.paint(Sd::Capsule { a: at, b: (at.0 + d.0 * l, at.1 + d.1 * l), r: 0.01 }, col.vein);
        }
    }
    // body, breathing a little
    cv.paint(Sd::Ellipse { c: (0.0, 0.5 - br), r: (0.4, 0.36 + br), a: 0.0 }, col.fur);
    cv.paint(Sd::Ellipse { c: (0.0, 0.58 - br), r: (0.21, 0.22 + br * 0.5), a: 0.0 }, col.cream);
    for s in [-1.0f32, 1.0] {
        cv.paint(Sd::Ellipse { c: (s * 0.18, 0.84), r: (0.14, 0.075), a: 0.0 }, col.cream);
    }
    // the head turns a little as a whole
    let t = pose.tilt;
    let h = |p: V| -> V {
        let q = rot((p.0, p.1 + 0.18), t);
        (q.0, q.1 - 0.18 - br * 0.6)
    };
    // the sprout on her head (behind it)
    cv.paint(Sd::Capsule { a: h((0.02, -0.55)), b: h((0.07, -0.8)), r: 0.022 }, col.vein);
    cv.paint(Sd::Leaf { c: h((0.17, -0.86)), l: 0.13, w: 0.065, a: -0.45 + t }, col.leaf);
    cv.paint(Sd::Leaf { c: h((-0.03, -0.9)), l: 0.09, w: 0.048, a: -2.2 + t }, col.leaf);
    // ears: soft triangles, the inside in the leaf's pink-green
    let droop = if pose.face == Face::Sad { 0.25 } else { 0.0 };
    for s in [-1.0f32, 1.0] {
        let a = s * (droop + if s > 0.0 { pose.ears } else { pose.ears * 0.4 });
        let pivot = (s * 0.38, -0.5);
        let e = |p: V| -> V {
            let q = rot(sub(p, pivot), a);
            h((q.0 + pivot.0, q.1 + pivot.1))
        };
        cv.paint(Sd::Tri { p: [e((s * 0.16, -0.48)), e((s * 0.6, -0.34)), e((s * 0.49, -0.86))], round: 0.07 }, col.fur);
        cv.paint(Sd::Tri { p: [e((s * 0.32, -0.5)), e((s * 0.5, -0.45)), e((s * 0.46, -0.72))], round: 0.035 }, col.ear_in);
        // the dark ear tip, very fox
        cv.paint(Sd::Tri { p: [e((s * 0.42, -0.74)), e((s * 0.56, -0.7)), e((s * 0.49, -0.86))], round: 0.05 }, col.fur_dark);
    }
    // head and fluffy pointed cheeks
    for s in [-1.0f32, 1.0] {
        cv.paint(Sd::Leaf { c: h((s * 0.46, 0.02)), l: 0.24, w: 0.14, a: s * 0.45 + t }, col.fur);
    }
    cv.paint(Sd::Ellipse { c: h((0.0, -0.18)), r: (0.56, 0.45), a: t }, col.fur);
    // light muzzle
    for s in [-1.0f32, 1.0] {
        cv.paint(Sd::Ellipse { c: h((s * 0.14, 0.04)), r: (0.22, 0.17), a: s * 0.2 + t }, col.cream);
    }
    // cheeks
    for s in [-1.0f32, 1.0] {
        cv.paint(Sd::Ellipse { c: h((s * 0.37, 0.0)), r: (0.075, 0.045), a: t }, col.blush);
    }
    // eyes
    for s in [-1.0f32, 1.0] {
        let e = h((s * 0.21, -0.14));
        match pose.face {
            Face::Happy => {
                // ^ ^
                let a = h((s * 0.21 - 0.075, -0.1));
                let b = h((s * 0.21, -0.18));
                let c = h((s * 0.21 + 0.075, -0.1));
                cv.paint(Sd::Capsule { a, b, r: 0.024 }, col.ink);
                cv.paint(Sd::Capsule { a: b, b: c, r: 0.024 }, col.ink);
            }
            Face::Asleep => {
                let a = h((s * 0.21 - 0.075, -0.13));
                let m = h((s * 0.21, -0.1));
                let c = h((s * 0.21 + 0.075, -0.13));
                cv.paint(Sd::Capsule { a, b: m, r: 0.02 }, col.ink);
                cv.paint(Sd::Capsule { a: m, b: c, r: 0.02 }, col.ink);
            }
            Face::Open | Face::Sad => {
                let ry = 0.105 * (1.0 - pose.blink * 0.88);
                cv.paint(Sd::Ellipse { c: e, r: (0.078, ry), a: t }, col.ink);
                if pose.blink < 0.5 {
                    cv.paint(Sd::Ellipse { c: h((s * 0.21 - 0.026, -0.18)), r: (0.03, 0.03), a: 0.0 }, 0xFFFFFFFF);
                    cv.paint(Sd::Ellipse { c: h((s * 0.21 + 0.03, -0.09)), r: (0.014, 0.014), a: 0.0 }, 0xE0FFFFFF);
                }
                if pose.face == Face::Sad {
                    // worried brows
                    cv.paint(Sd::Capsule { a: h((s * 0.13, -0.3)), b: h((s * 0.27, -0.27)), r: 0.016 }, col.fur_dark);
                }
            }
        }
    }
    // nose and mouth
    cv.paint(Sd::Ellipse { c: h((0.0, -0.015)), r: (0.058, 0.04), a: t }, col.ink);
    match pose.face {
        Face::Sad => {
            cv.paint(Sd::Capsule { a: h((-0.07, 0.1)), b: h((0.0, 0.07)), r: 0.015 }, col.ink);
            cv.paint(Sd::Capsule { a: h((0.0, 0.07)), b: h((0.07, 0.1)), r: 0.015 }, col.ink);
        }
        _ => {
            for s in [-1.0f32, 1.0] {
                cv.paint(Sd::Capsule { a: h((0.0, 0.025)), b: h((s * 0.045, 0.07)), r: 0.015 }, col.ink);
                cv.paint(Sd::Capsule { a: h((s * 0.045, 0.07)), b: h((s * 0.09, 0.05)), r: 0.015 }, col.ink);
            }
        }
    }
}

/// The pose at time `ms` for a mood: blinking, tail and breathing on their own clocks.
pub fn idle_pose(ms: u64, face: Face) -> Pose {
    let t = ms as f32 / 1000.0;
    // a blink every ~3.7 s, 150 ms long
    let cyc = (ms % 3700) as f32;
    let blink = if cyc < 150.0 { (1.0 - (cyc / 75.0 - 1.0).abs()).max(0.0) } else { 0.0 };
    let twitch_c = (ms % 6100) as f32;
    let ears = if twitch_c < 220.0 { (twitch_c / 220.0 * std::f32::consts::PI).sin() * 0.18 } else { 0.0 };
    let slow = if face == Face::Asleep { 0.5 } else { 1.0 };
    Pose {
        blink,
        tail: (t * 1.7 * slow).sin() * 0.13,
        ears: if face == Face::Asleep { 0.0 } else { ears },
        breath: ((t * 2.1 * slow).sin() + 1.0) / 2.0,
        face,
        tilt: if face == Face::Asleep { 0.12 } else { (t * 0.6).sin() * 0.04 },
    }
}
