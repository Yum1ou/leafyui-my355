//! Glass panels. The background under a panel never moves while the panel is
//! still, so each panel is rendered once (refraction, color fringes, rim light,
//! grain, tint) and cached; a frame only blits it. Moving panels use the cheap
//! path (blurred copy + tint) or a pre-rendered image moved as a whole.
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use crate::gfx::{over, pm, radii, rect, scale_px, Rect, Surface};
use crate::theme::Settings;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Params {
    pub on: bool,
    pub opacity: f32,    // tint strength multiplier (1 = design default)
    pub refraction: f32, // 0..1
    pub aberration: f32, // 0..1
    pub thickness: f32,  // px
    pub rim: f32,        // 0..1
    pub noise: f32,      // 0..1
}

impl Params {
    pub fn from(st: &Settings) -> Params {
        Params {
            on: st.glass,
            opacity: st.g_opacity as f32 / 55.0,
            refraction: st.g_refraction as f32 / 100.0,
            aberration: st.g_aberration as f32 / 100.0,
            thickness: 4.0 + st.g_thickness as f32 / 100.0 * 26.0,
            rim: st.g_rim as f32 / 100.0,
            noise: st.g_noise as f32 / 100.0,
        }
    }
    fn fancy(&self) -> bool {
        self.refraction > 0.001 || self.rim > 0.001 || self.noise > 0.001
    }
    fn key(&self) -> u64 {
        let q = |v: f32| (v * 255.0) as u64 & 0xFF;
        q(self.opacity / 2.0) | q(self.refraction) << 8 | q(self.aberration) << 16 | q(self.thickness / 40.0) << 24 | q(self.rim) << 32 | q(self.noise) << 40
    }
}

/// Tint alpha after the opacity setting.
pub fn tint_alpha(base: i32, p: &Params) -> i32 {
    ((base as f32 * p.opacity).round() as i32).clamp(0, 255)
}

#[derive(Hash, PartialEq, Eq, Clone, Copy)]
struct Key {
    r: (i32, i32, i32, i32),
    rad: [i32; 4],
    bg: u64,
    tint: u32,
    params: u64,
}

#[derive(Default)]
pub struct Cache {
    map: HashMap<Key, Rc<Surface>>,
    order: VecDeque<Key>,
}

impl Cache {
    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }

    /// Draw a glass panel at `r`. `bg` is the blurred backdrop (screen-sized),
    /// `bg_id` changes whenever its pixels do. `cheap` skips the expensive look.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(&mut self, fb: &mut Surface, r: Rect, rad: [f32; 4], bg: &Surface, bg_id: u64, tint: u32, base_alpha: i32, p: &Params, cheap: bool) {
        if !p.on {
            fb.rrect(r, rad, tint | 0xFF000000);
            return;
        }
        let a = tint_alpha(base_alpha, p);
        if cheap || !p.fancy() || r.w <= 2 || r.h <= 2 {
            // backdrop + tint, composed once for this spot and reused
            let key = Key { r: (r.x, r.y, r.w, r.h), rad: rad.map(|v| v as i32), bg: bg_id, tint, params: 0xC4EA_u64 ^ (a as u64) << 56 };
            let img = match self.map.get(&key) {
                Some(s) => s.clone(),
                None => {
                    let mut s = Surface::new(r.w, r.h);
                    s.blit_rr(bg, rect(0, 0, r.w, r.h), r.x, r.y, [0.0; 4], 255);
                    s.fill(rect(0, 0, r.w, r.h), crate::gfx::alpha(tint, a));
                    let s = Rc::new(s);
                    if self.order.len() >= 24 {
                        if let Some(old) = self.order.pop_front() {
                            self.map.remove(&old);
                        }
                    }
                    self.order.push_back(key);
                    self.map.insert(key, s.clone());
                    s
                }
            };
            fb.blit_rr(&img, r, 0, 0, rad, 255);
            return;
        }
        let img = self.get(r, rad, bg, bg_id, tint, a, p);
        fb.blit_rr(&img, r, 0, 0, rad, 255);
    }

    /// The finished panel as an image (for sheets that slide in).
    #[allow(clippy::too_many_arguments)]
    pub fn get(&mut self, r: Rect, rad: [f32; 4], bg: &Surface, bg_id: u64, tint: u32, a: i32, p: &Params) -> Rc<Surface> {
        let key = Key { r: (r.x, r.y, r.w, r.h), rad: rad.map(|v| v as i32), bg: bg_id, tint, params: p.key() ^ (a as u64) << 56 };
        if let Some(s) = self.map.get(&key) {
            return s.clone();
        }
        let s = Rc::new(render(r, rad, bg, tint, a, p));
        if self.order.len() >= 24 {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
        self.order.push_back(key);
        self.map.insert(key, s.clone());
        s
    }
}

fn hash(x: i32, y: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x27d4eb2d) ^ (y as u32).wrapping_mul(0x165667b1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x85ebca6b);
    h ^ (h >> 13)
}

/// Inside distance to the rounded-rect edge and the outward normal.
pub(crate) fn edge(px: f32, py: f32, hw: f32, hh: f32, rc: f32) -> (f32, f32, f32) {
    let (sx, sy) = (px.signum(), py.signum());
    let qx = px.abs() - (hw - rc);
    let qy = py.abs() - (hh - rc);
    if qx > 0.0 && qy > 0.0 {
        let l = (qx * qx + qy * qy).sqrt().max(1e-4);
        (rc - l, qx / l * sx, qy / l * sy)
    } else if qx > qy {
        (rc - qx, sx, 0.0)
    } else {
        (rc - qy, 0.0, sy)
    }
}

fn render(r: Rect, rad: [f32; 4], bg: &Surface, tint: u32, a: i32, p: &Params) -> Surface {
    let mut out = Surface::new(r.w, r.h);
    let hw = r.w as f32 / 2.0;
    let hh = r.h as f32 / 2.0;
    let rc = (rad.iter().sum::<f32>() / 4.0).min(hw.min(hh));
    let th = p.thickness.min(hw.min(hh));
    let bend = p.refraction * th * 0.9;
    let ab = p.aberration * 0.5;
    let tint_pm = pm(crate::gfx::alpha(tint, a));
    let rim_a = p.rim;
    let noise = p.noise * 22.0;
    for y in 0..r.h {
        for x in 0..r.w {
            let lx = x as f32 + 0.5 - hw;
            let ly = y as f32 + 0.5 - hh;
            let (d, nx, ny) = edge(lx, ly, hw, hh, rc);
            let gx = (r.x + x) as f32;
            let gy = (r.y + y) as f32;
            let t = (1.0 - d / th).clamp(0.0, 1.0);
            let mut c = if bend > 0.0 && t > 0.0 {
                let k = t * t * bend;
                if ab > 0.0 {
                    let cr = bg.sample(gx + nx * k * (1.0 + ab), gy + ny * k * (1.0 + ab));
                    let cg = bg.sample(gx + nx * k, gy + ny * k);
                    let cb = bg.sample(gx + nx * k * (1.0 - ab), gy + ny * k * (1.0 - ab));
                    0xFF000000 | (cr & 0xFF0000) | (cg & 0xFF00) | (cb & 0xFF)
                } else {
                    bg.sample(gx + nx * k, gy + ny * k) | 0xFF000000
                }
            } else {
                bg.px[((r.y + y).clamp(0, bg.h - 1) * bg.w + (r.x + x).clamp(0, bg.w - 1)) as usize] | 0xFF000000
            };
            c = over(c, tint_pm);
            if rim_a > 0.0 {
                // light from the top left: bright rim there, faint on the far side
                let light = 0.5 - 0.5 * (nx * 0.6 + ny * 0.8);
                let line = (1.0 - (d - 0.5).abs() / 1.2).clamp(0.0, 1.0);
                let glow = t * t * t * 0.35;
                let s = (rim_a * (line * (0.25 + 0.75 * light) + glow * light) * 255.0).clamp(0.0, 255.0) as u32;
                if s > 0 {
                    c = over(c, scale_px(0xFFFFFFFF, s));
                }
            }
            if noise > 0.0 {
                let n = (hash(r.x + x, r.y + y) & 255) as f32 / 255.0 - 0.5;
                let dv = (n * noise) as i32;
                let ch = |v: u32| ((v as i32 + dv).clamp(0, 255)) as u32;
                c = 0xFF000000 | ch((c >> 16) & 255) << 16 | ch((c >> 8) & 255) << 8 | ch(c & 255);
            }
            out.px[(y * r.w + x) as usize] = c;
        }
    }
    let _ = (radii(0.0), rect(0, 0, 0, 0));
    out
}

/// The glass rim on a flat panel: a thin light line, bright at the top left,
/// faint on the far side. Same light as on rendered glass, so every surface
/// matches when the rim is on. Only the border band is touched.
pub fn rim(fb: &mut Surface, r: Rect, rad: [f32; 4], k: f32) {
    if k <= 0.001 || r.w < 4 || r.h < 4 {
        return;
    }
    let hw = r.w as f32 / 2.0;
    let hh = r.h as f32 / 2.0;
    let rad = rad.map(|v| v.min(hw.min(hh)).max(0.0));
    let band = rad.iter().cloned().fold(0.0f32, f32::max).ceil() as i32 + 3;
    let clip = fb.clip;
    for y in 0..r.h {
        let gy = r.y + y;
        if gy < clip.y || gy >= clip.y + clip.h {
            continue;
        }
        let edge_row = y < band || y >= r.h - band;
        let mut x = 0;
        while x < r.w {
            if !edge_row && x == 3.max(band) && r.w - band > x {
                x = r.w - band; // the inside of a straight stretch has no rim
            }
            let gx = r.x + x;
            if gx >= clip.x && gx < clip.x + clip.w {
                let lx = x as f32 + 0.5 - hw;
                let ly = y as f32 + 0.5 - hh;
                // corners: top left, top right, bottom right, bottom left
                let rc = match (lx < 0.0, ly < 0.0) {
                    (true, true) => rad[0],
                    (false, true) => rad[1],
                    (false, false) => rad[2],
                    (true, false) => rad[3],
                };
                let (d, nx, ny) = edge(lx, ly, hw, hh, rc);
                if (-0.5..2.5).contains(&d) {
                    let light = 0.5 - 0.5 * (nx * 0.6 + ny * 0.8);
                    let line = (1.0 - (d - 0.5).abs() / 1.2).clamp(0.0, 1.0);
                    let s = (k * line * (0.25 + 0.75 * light) * 255.0).clamp(0.0, 255.0) as u32;
                    if s > 0 {
                        let i = (gy * fb.w + gx) as usize;
                        fb.px[i] = over(fb.px[i], scale_px(0xFFFFFFFF, s));
                    }
                }
            }
            x += 1;
        }
    }
}
