//! Software renderer, premultiplied ARGB8888.
//! Rounded corners are superellipse quadrants ("continuous", Apple-like),
//! with independent radii per corner (Google-style grouped list items).
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
pub const fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}
impl Rect {
    pub fn inset(&self, d: i32) -> Rect {
        rect(self.x + d, self.y + d, self.w - 2 * d, self.h - 2 * d)
    }
    pub fn cx(&self) -> i32 {
        self.x + self.w / 2
    }
    pub fn cy(&self) -> i32 {
        self.y + self.h / 2
    }
    pub fn intersect(&self, o: Rect) -> Rect {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        rect(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }
}

pub struct Surface {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    pub clip: Rect,
}

// ------------------------------------------------------------------ pixel math
#[inline(always)]
pub fn scale_px(p: u32, a: u32) -> u32 {
    let mut rb = (p & 0x00FF00FF).wrapping_mul(a).wrapping_add(0x00800080);
    rb = ((rb + ((rb >> 8) & 0x00FF00FF)) >> 8) & 0x00FF00FF;
    let mut ag = ((p >> 8) & 0x00FF00FF).wrapping_mul(a).wrapping_add(0x00800080);
    ag = (ag + ((ag >> 8) & 0x00FF00FF)) & 0xFF00FF00;
    rb | ag
}
/// Constant premultiplied colour over a span: branch-free so it vectorizes (NEON).
#[inline]
pub fn blend_span(row: &mut [u32], c: u32) {
    let a = c >> 24;
    if a == 255 {
        row.fill(c);
    } else if a > 0 {
        let inv = 255 - a;
        for p in row.iter_mut() {
            *p = c.wrapping_add(scale_px(*p, inv));
        }
    }
}

pub fn over(d: u32, s: u32) -> u32 {
    let sa = s >> 24;
    if sa == 255 {
        s
    } else if sa == 0 {
        d
    } else {
        s.wrapping_add(scale_px(d, 255 - sa))
    }
}
/// straight ARGB -> premultiplied. Colors without alpha byte (0xRRGGBB) are opaque.
#[inline]
pub fn pm(c: u32) -> u32 {
    let c = if c >> 24 == 0 { c | 0xFF000000 } else { c };
    let a = c >> 24;
    if a == 255 {
        c
    } else {
        (scale_px(c | 0xFF000000, a) & 0x00FFFFFF) | (a << 24)
    }
}
/// Color with alpha 0..255 applied (input RRGGBB or AARRGGBB, straight).
pub fn alpha(c: u32, a: i32) -> u32 {
    let ca = if c >> 24 == 0 { 255 } else { c >> 24 };
    let a = a.clamp(0, 255) as u32;
    (c & 0xFFFFFF) | (((ca * a) / 255) << 24)
}
/// Gradient endpoint interpolation: alpha byte taken literally (0x00000000 = transparent).
fn grad(a: u32, b: u32, t: f32) -> u32 {
    let mut r = 0u32;
    for sh in [0, 8, 16, 24] {
        let ca = ((a >> sh) & 255) as f32;
        let cb = ((b >> sh) & 255) as f32;
        r |= ((ca + (cb - ca) * t + 0.5).clamp(0.0, 255.0) as u32) << sh;
    }
    let al = r >> 24;
    if al == 0 {
        0
    } else {
        (scale_px(r | 0xFF000000, al) & 0x00FFFFFF) | (al << 24)
    }
}
pub fn mix(a: u32, b: u32, t: f32) -> u32 {
    let a = if a >> 24 == 0 { a | 0xFF000000 } else { a };
    let b = if b >> 24 == 0 { b | 0xFF000000 } else { b };
    let t = t.clamp(0.0, 1.0);
    let mut r = 0u32;
    for sh in [0, 8, 16, 24] {
        let ca = ((a >> sh) & 255) as f32;
        let cb = ((b >> sh) & 255) as f32;
        r |= ((ca + (cb - ca) * t + 0.5) as u32) << sh;
    }
    r
}

// ------------------------------------------------------------------ smooth corners
struct CornerMask {
    n: i32,
    m: Vec<u8>, // [row*n + col], from the outer corner
}

thread_local! {
    static MASKS: RefCell<HashMap<u32, std::rc::Rc<CornerMask>>> = RefCell::new(HashMap::new());
}

/// r = visual radius. The superellipse spreads over s = 1.8 r (exponent 4),
/// degrading toward a circle when the box is too small (pills).
fn corner_mask(r: f32, maxs: i32) -> Option<std::rc::Rc<CornerMask>> {
    if r <= 0.5 {
        return None;
    }
    let mut s = r * 1.8;
    if s > maxs as f32 {
        s = maxs as f32;
    }
    let q = s / r;
    let ex = if q <= 1.0 { 2.0 } else { 2.0 + (q - 1.0) / 0.8 * 2.0 };
    let key = ((s * 8.0) as u32) * 64 + (ex * 10.0) as u32;
    MASKS.with(|m| {
        let mut m = m.borrow_mut();
        if let Some(c) = m.get(&key) {
            return Some(c.clone());
        }
        if m.len() > 160 {
            m.clear();
        }
        let n = s.ceil() as i32;
        let mut v = vec![0u8; (n * n) as usize];
        const SS: i32 = 4;
        for row in 0..n {
            for col in 0..n {
                let mut inside = 0;
                for j in 0..SS {
                    for i in 0..SS {
                        let px = col as f32 + (i as f32 + 0.5) / SS as f32;
                        let py = row as f32 + (j as f32 + 0.5) / SS as f32;
                        let u = (s - px) / s;
                        let w = (s - py) / s;
                        if u <= 0.0 || w <= 0.0 || u.powf(ex) + w.powf(ex) <= 1.0 {
                            inside += 1;
                        }
                    }
                }
                v[(row * n + col) as usize] = (inside * 255 / (SS * SS)) as u8;
            }
        }
        let c = std::rc::Rc::new(CornerMask { n, m: v });
        m.insert(key, c.clone());
        Some(c)
    })
}

struct RR {
    w: i32,
    h: i32,
    c: [Option<std::rc::Rc<CornerMask>>; 4], // tl tr br bl
}
impl RR {
    fn new(w: i32, h: i32, rad: [f32; 4]) -> RR {
        let maxs = (w.min(h) / 2).max(1);
        RR { w, h, c: [corner_mask(rad[0], maxs), corner_mask(rad[1], maxs), corner_mask(rad[2], maxs), corner_mask(rad[3], maxs)] }
    }
    /// Row `yy` is clear of every corner: fully covered.
    fn solid(&self, yy: i32) -> bool {
        self.c.iter().enumerate().all(|(k, c)| match c {
            None => true,
            Some(c) => {
                let row = if k <= 1 { yy } else { self.h - 1 - yy };
                row < 0 || row >= c.n
            }
        })
    }
    /// coverage of local row `yy` for local columns [x0, x0+cov.len())
    fn row(&self, yy: i32, x0: i32, cov: &mut [u8]) {
        cov.fill(255);
        let n = cov.len() as i32;
        for k in 0..4 {
            let Some(c) = &self.c[k] else { continue };
            let top = k == 0 || k == 1;
            let left = k == 0 || k == 3;
            let row = if top { yy } else { self.h - 1 - yy };
            if row < 0 || row >= c.n {
                continue;
            }
            let m = &c.m[(row * c.n) as usize..((row + 1) * c.n) as usize];
            for col in 0..c.n {
                let lx = if left { col } else { self.w - 1 - col };
                let i = lx - x0;
                if i < 0 || i >= n {
                    continue;
                }
                let v = m[col as usize];
                if v < cov[i as usize] {
                    cov[i as usize] = v;
                }
            }
        }
    }
}

pub fn radii(r: f32) -> [f32; 4] {
    [r, r, r, r]
}

// ------------------------------------------------------------------ polar M3 shapes
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    Circle,
    Cookie9,
    Cookie4,
    Sunny,
    Clover4,
    Flower,
    Burst,
    Pentagon,
    Squircle,
}
pub const SHAPE_SEQ: [Shape; 7] =
    [Shape::Cookie9, Shape::Pentagon, Shape::Sunny, Shape::Clover4, Shape::Burst, Shape::Cookie4, Shape::Flower];

/// atan2 to within ~0.0015 rad: plenty for shape edges, several times faster.
#[inline]
fn fast_atan2(y: f32, x: f32) -> f32 {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (ax, ay) = (x.abs(), y.abs());
    let (mn, mx) = if ax < ay { (ax, ay) } else { (ay, ax) };
    if mx == 0.0 {
        return 0.0;
    }
    let a = mn / mx;
    let s = a * a;
    let mut r = ((-0.046_496_5 * s + 0.159_314_2) * s - 0.327_622_8) * s * a + a;
    if ay > ax {
        r = FRAC_PI_2 - r;
    }
    if x < 0.0 {
        r = PI - r;
    }
    if y < 0.0 {
        -r
    } else {
        r
    }
}

fn shape_r(k: Shape, t: f32) -> f32 {
    use std::f32::consts::PI;
    let wave = |n: f32| 0.5 - 0.5 * (n * t).cos();
    match k {
        Shape::Circle => 1.0,
        Shape::Cookie9 => 1.0 - 0.11 * wave(9.0),
        Shape::Cookie4 => 1.0 - 0.16 * wave(4.0),
        Shape::Sunny => 1.0 - 0.15 * wave(8.0).powf(0.8),
        Shape::Clover4 => 1.0 - 0.36 * wave(4.0).powf(2.2),
        Shape::Flower => 1.0 - 0.24 * wave(8.0).powf(1.6),
        Shape::Burst => 1.0 - 0.18 * wave(12.0).powf(0.6),
        Shape::Pentagon => {
            let seg = 2.0 * PI / 5.0;
            let a = (t + 10.0 * PI).rem_euclid(seg) - seg / 2.0;
            let poly = (seg / 2.0).cos() / a.cos();
            0.74 * poly + 0.26 * 0.9
        }
        Shape::Squircle => {
            let (c, s) = (t.cos().abs(), t.sin().abs());
            1.0 / (c.powi(4) + s.powi(4)).powf(0.25) * 0.86
        }
    }
}

// ------------------------------------------------------------------ surface
impl Surface {
    pub fn new(w: i32, h: i32) -> Surface {
        Surface { w, h, px: vec![0; (w * h) as usize], clip: rect(0, 0, w, h) }
    }

    pub fn reset_clip(&mut self) {
        self.clip = rect(0, 0, self.w, self.h);
    }
    pub fn set_clip(&mut self, r: Rect) {
        let x0 = r.x.max(0);
        let y0 = r.y.max(0);
        let x1 = (r.x + r.w).min(self.w);
        let y1 = (r.y + r.h).min(self.h);
        self.clip = rect(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0));
    }

    /// Clip `r` to clip rect; returns clipped rect and offset into original.
    fn clipr(&self, r: Rect) -> Option<(Rect, i32, i32)> {
        let x0 = r.x.max(self.clip.x);
        let y0 = r.y.max(self.clip.y);
        let x1 = (r.x + r.w).min(self.clip.x + self.clip.w);
        let y1 = (r.y + r.h).min(self.clip.y + self.clip.h);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some((rect(x0, y0, x1 - x0, y1 - y0), x0 - r.x, y0 - r.y))
    }

    pub fn clear(&mut self, c: u32) {
        let c = pm(c);
        self.px.fill(c);
    }

    pub fn copy_from(&mut self, s: &Surface) {
        if s.w == self.w && s.h == self.h {
            self.px.copy_from_slice(&s.px);
        } else {
            self.blit(s, 0, 0, 255);
        }
    }

    pub fn fill(&mut self, r: Rect, c: u32) {
        let Some((r, _, _)) = self.clipr(r) else { return };
        let c = pm(c);
        let w = self.w;
        for y in r.y..r.y + r.h {
            blend_span(&mut self.px[(y * w + r.x) as usize..(y * w + r.x + r.w) as usize], c);
        }
    }

    pub fn vgradient(&mut self, r: Rect, top: u32, bottom: u32) {
        let full = r;
        let Some((r, _, _)) = self.clipr(r) else { return };
        let w = self.w;
        for y in r.y..r.y + r.h {
            let t = if full.h > 1 { (y - full.y) as f32 / (full.h - 1) as f32 } else { 0.0 };
            let c = grad(top, bottom, t);
            for p in &mut self.px[(y * w + r.x) as usize..(y * w + r.x + r.w) as usize] {
                *p = over(*p, c);
            }
        }
    }

    pub fn hgradient(&mut self, r: Rect, left: u32, right: u32) {
        let full = r;
        let Some((r, _, _)) = self.clipr(r) else { return };
        let w = self.w;
        let cols: Vec<u32> = (r.x..r.x + r.w)
            .map(|x| grad(left, right, if full.w > 1 { (x - full.x) as f32 / (full.w - 1) as f32 } else { 0.0 }))
            .collect();
        for y in r.y..r.y + r.h {
            for (i, p) in self.px[(y * w + r.x) as usize..(y * w + r.x + r.w) as usize].iter_mut().enumerate() {
                *p = over(*p, cols[i]);
            }
        }
    }

    /// Smooth rounded rect; rad = [tl, tr, br, bl].
    pub fn rrect(&mut self, r: Rect, rad: [f32; 4], c: u32) {
        let full = r;
        let Some((r, ox, oy)) = self.clipr(r) else { return };
        let rr = RR::new(full.w, full.h, rad);
        let c = pm(c);
        let mut cov = vec![0u8; r.w as usize];
        let w = self.w;
        for y in 0..r.h {
            let base = ((r.y + y) * w + r.x) as usize;
            if rr.solid(oy + y) {
                blend_span(&mut self.px[base..base + r.w as usize], c);
                continue;
            }
            rr.row(oy + y, ox, &mut cov);
            let row = &mut self.px[base..base + r.w as usize];
            // a rounded-rect row is: edge (partial) | solid middle | edge (partial)
            let l = cov.iter().position(|&a| a == 255).unwrap_or(cov.len());
            let rgt = cov.iter().rposition(|&a| a == 255).map(|i| i + 1).unwrap_or(l).max(l);
            for i in (0..l).chain(rgt..cov.len()) {
                let a = cov[i];
                if a != 0 {
                    row[i] = over(row[i], if a == 255 { c } else { scale_px(c, a as u32) });
                }
            }
            blend_span(&mut row[l..rgt], c);
        }
    }

    pub fn rrect1(&mut self, r: Rect, rad: f32, c: u32) {
        self.rrect(r, radii(rad), c)
    }

    pub fn ring(&mut self, r: Rect, rad: f32, thick: f32, c: u32) {
        let full = r;
        let Some((r, ox, oy)) = self.clipr(r) else { return };
        let t = thick.round() as i32;
        let ro = RR::new(full.w, full.h, radii(rad));
        let ri = RR::new(full.w - 2 * t, full.h - 2 * t, radii((rad - thick).max(0.0)));
        let c = pm(c);
        let mut co = vec![0u8; r.w as usize];
        let mut ci = vec![0u8; r.w as usize];
        let w = self.w;
        for y in 0..r.h {
            let ly = oy + y;
            let iy0 = ly - t;
            // rows clear of the corners: only the two side bands are drawn
            if ro.solid(ly) && iy0 >= 0 && iy0 < full.h - 2 * t && ri.solid(iy0) {
                let base = ((r.y + y) * w + r.x) as usize;
                for fx in (0..t).chain(full.w - t..full.w) {
                    let i = fx - ox;
                    if i >= 0 && i < r.w {
                        let k = base + i as usize;
                        self.px[k] = over(self.px[k], c);
                    }
                }
                continue;
            }
            ro.row(ly, ox, &mut co);
            ci.fill(0);
            let iy = ly - t;
            if iy >= 0 && iy < full.h - 2 * t {
                let a0 = ox.max(t);
                let a1 = (ox + r.w).min(full.w - t);
                if a1 > a0 {
                    let s = (a0 - ox) as usize;
                    let e = (a1 - ox) as usize;
                    ri.row(iy, a0 - t, &mut ci[s..e]);
                }
            }
            let base = ((r.y + y) * w + r.x) as usize;
            for i in 0..r.w as usize {
                let a = co[i] as i32 - ci[i] as i32;
                if a <= 0 {
                    continue;
                }
                self.px[base + i] = over(self.px[base + i], scale_px(c, a as u32));
            }
        }
    }

    /// Copy pixels from `s` starting at (sx,sy) into `dst`, masked by smooth rrect.
    pub fn blit_rr(&mut self, s: &Surface, dst: Rect, sx: i32, sy: i32, rad: [f32; 4], alpha: i32) {
        let full = dst;
        let Some((d, ox, oy)) = self.clipr(dst) else { return };
        let rr = RR::new(full.w, full.h, rad);
        let mut cov = vec![0u8; d.w as usize];
        let w = self.w;
        let alpha = alpha.clamp(0, 255) as u32;
        for y in 0..d.h {
            let syy = sy + oy + y;
            if syy < 0 || syy >= s.h {
                continue;
            }
            let solid = rr.solid(oy + y);
            if !solid {
                rr.row(oy + y, ox, &mut cov);
            }
            let base = ((d.y + y) * w + d.x) as usize;
            let srow = (syy * s.w) as usize;
            // the fully covered middle of the row, all inside the source: copy
            // whole when it's opaque (the usual case for backdrops), else blend
            let (mut l, mut rgt) = (0usize, 0usize);
            if alpha == 255 {
                if solid {
                    (l, rgt) = (0, cov.len());
                } else {
                    l = cov.iter().position(|&a| a == 255).unwrap_or(cov.len());
                    rgt = cov.iter().rposition(|&a| a == 255).map(|i| i + 1).unwrap_or(l).max(l);
                }
                let s0 = sx + ox + l as i32;
                let s1 = sx + ox + rgt as i32;
                if s0 >= 0 && s1 <= s.w && rgt > l {
                    let src = &s.px[srow + s0 as usize..srow + s1 as usize];
                    let dst = &mut self.px[base + l..base + rgt];
                    if src.iter().all(|&p| p >> 24 == 255) {
                        dst.copy_from_slice(src);
                    } else {
                        for (dp, &sp) in dst.iter_mut().zip(src) {
                            *dp = over(*dp, sp);
                        }
                    }
                } else {
                    rgt = l;
                }
            }
            if l == 0 && rgt == d.w as usize {
                continue;
            }
            for x in 0..d.w {
                if (x as usize) >= l && (x as usize) < rgt {
                    continue;
                }
                let sxx = sx + ox + x;
                if sxx < 0 || sxx >= s.w {
                    continue;
                }
                let a = cov[x as usize] as u32 * alpha / 255;
                if a == 0 {
                    continue;
                }
                let p = s.px[srow + sxx as usize];
                let i = base + x as usize;
                self.px[i] = over(self.px[i], if a == 255 { p } else { scale_px(p, a) });
            }
        }
    }

    /// Scale whole `s` into `dst` (bilinear), masked by smooth rrect.
    pub fn blit_scaled_rr(&mut self, s: &Surface, dst: Rect, rad: [f32; 4], alpha: i32) {
        if dst.w <= 0 || dst.h <= 0 {
            return;
        }
        if dst.w == s.w && dst.h == s.h {
            return self.blit_rr(s, dst, 0, 0, rad, alpha);
        }
        let full = dst;
        let Some((d, ox, oy)) = self.clipr(dst) else { return };
        let rr = RR::new(full.w, full.h, rad);
        let mut cov = vec![0u8; d.w as usize];
        let fx = ((s.w as i64) << 16) / full.w as i64;
        let fy = ((s.h as i64) << 16) / full.h as i64;
        let w = self.w;
        let alpha = alpha.clamp(0, 255) as u32;
        for y in 0..d.h {
            rr.row(oy + y, ox, &mut cov);
            let syf = (((oy + y) as i64 * fy + fy / 2 - 32768).max(0)) as i64;
            let sy0 = ((syf >> 16) as i32).min(s.h - 1);
            let ay = ((syf >> 8) & 255) as u32;
            let sy1 = (sy0 + 1).min(s.h - 1);
            let r0 = (sy0 * s.w) as usize;
            let r1 = (sy1 * s.w) as usize;
            let base = ((d.y + y) * w + d.x) as usize;
            for x in 0..d.w {
                let a = cov[x as usize] as u32 * alpha / 255;
                if a == 0 {
                    continue;
                }
                let sxf = (((ox + x) as i64 * fx + fx / 2 - 32768).max(0)) as i64;
                let sx0 = ((sxf >> 16) as i32).min(s.w - 1) as usize;
                let ax = ((sxf >> 8) & 255) as u32;
                let sx1 = ((sx0 as i32 + 1).min(s.w - 1)) as usize;
                let top = scale_px(s.px[r0 + sx0], 255 - ax).wrapping_add(scale_px(s.px[r0 + sx1], ax));
                let bot = scale_px(s.px[r1 + sx0], 255 - ax).wrapping_add(scale_px(s.px[r1 + sx1], ax));
                let p = scale_px(top, 255 - ay).wrapping_add(scale_px(bot, ay));
                let i = base + x as usize;
                self.px[i] = over(self.px[i], if a == 255 { p } else { scale_px(p, a) });
            }
        }
    }

    /// One premultiplied pixel over (x, y) at `alpha`, inside the clip.
    #[inline]
    pub fn blend_px(&mut self, x: i32, y: i32, p: u32, alpha: i32) {
        let c = self.clip;
        if x < c.x || y < c.y || x >= c.x + c.w || y >= c.y + c.h {
            return;
        }
        let i = (y * self.w + x) as usize;
        let p = if alpha >= 255 { p } else { scale_px(p, alpha.max(0) as u32) };
        self.px[i] = over(self.px[i], p);
    }

    pub fn blit(&mut self, s: &Surface, dx: i32, dy: i32, alpha: i32) {
        let Some((r, ox, oy)) = self.clipr(rect(dx, dy, s.w, s.h)) else { return };
        let w = self.w;
        let alpha = alpha.clamp(0, 255) as u32;
        for y in 0..r.h {
            let base = ((r.y + y) * w + r.x) as usize;
            let sb = ((oy + y) * s.w + ox) as usize;
            let src = &s.px[sb..sb + r.w as usize];
            let dst = &mut self.px[base..base + r.w as usize];
            if alpha == 255 {
                for (d, &p) in dst.iter_mut().zip(src) {
                    *d = over(*d, p);
                }
            } else {
                for (d, &p) in dst.iter_mut().zip(src) {
                    *d = over(*d, scale_px(p, alpha));
                }
            }
        }
    }

    /// Blit part of `s` (`src` in its coordinates) at (dx, dy). With `reveal`
    /// = (edge, feather) only what lies left of `edge` (screen x) shows, with a
    /// soft `feather`-px ramp: the sung part of a lyric line.
    pub fn blit_part(&mut self, s: &Surface, src: Rect, dx: i32, dy: i32, alpha: i32, reveal: Option<(f32, f32)>) {
        let src = {
            let x0 = src.x.max(0);
            let y0 = src.y.max(0);
            let x1 = (src.x + src.w).min(s.w);
            let y1 = (src.y + src.h).min(s.h);
            rect(x0, y0, x1 - x0, y1 - y0)
        };
        if src.w <= 0 || src.h <= 0 || alpha <= 0 {
            return;
        }
        let Some((r, ox, oy)) = self.clipr(rect(dx, dy, src.w, src.h)) else { return };
        let alpha = alpha.clamp(0, 255) as u32;
        let w = self.w;
        // alpha per column, once
        let cols: Vec<u32> = (0..r.w)
            .map(|c| match reveal {
                Some((edge, feather)) => {
                    let x = (r.x + c) as f32 + 0.5;
                    let k = ((edge - x) / feather.max(0.5) + 0.5).clamp(0.0, 1.0);
                    (alpha as f32 * k) as u32
                }
                None => alpha,
            })
            .collect();
        if cols.iter().all(|&a| a == 0) {
            return;
        }
        for y in 0..r.h {
            let base = ((r.y + y) * w + r.x) as usize;
            let sb = ((src.y + oy + y) * s.w + src.x + ox) as usize;
            let srow = &s.px[sb..sb + r.w as usize];
            let drow = &mut self.px[base..base + r.w as usize];
            for ((d, &p), &a) in drow.iter_mut().zip(srow).zip(&cols) {
                if p >> 24 == 0 || a == 0 {
                    continue;
                }
                *d = over(*d, if a == 255 { p } else { scale_px(p, a) });
            }
        }
    }

    /// Fade the top and bottom `px` rows of `r` back into `bg` (same size as
    /// self): text scrolling under a soft edge instead of a hard cut.
    pub fn fade_edges(&mut self, bg: &Surface, r: Rect, px: i32) {
        if bg.w != self.w || bg.h != self.h {
            return;
        }
        for k in 0..px.min(r.h / 2) {
            let a = 255 - (255 * (k + 1) / (px + 1)) as u32;
            for y in [r.y + k, r.y + r.h - 1 - k] {
                if y < 0 || y >= self.h {
                    continue;
                }
                let x0 = r.x.max(0);
                let x1 = (r.x + r.w).min(self.w);
                let row = (y * self.w) as usize;
                for x in x0..x1 {
                    let i = row + x as usize;
                    self.px[i] = scale_px(bg.px[i], a).wrapping_add(scale_px(self.px[i], 255 - a));
                }
            }
        }
    }

    /// Opaque copy of a region (fast path for prerendered backgrounds).
    pub fn copy_region(&mut self, s: &Surface, r: Rect) {
        let Some((r, _, _)) = self.clipr(r) else { return };
        if s.w != self.w || s.h != self.h {
            return;
        }
        let w = self.w as usize;
        for y in r.y..r.y + r.h {
            let b = y as usize * w + r.x as usize;
            self.px[b..b + r.w as usize].copy_from_slice(&s.px[b..b + r.w as usize]);
        }
    }

    /// Colorize an alpha8 mask (glyphs, icons).
    pub fn mask(&mut self, m: &[u8], mw: i32, mh: i32, dx: i32, dy: i32, c: u32) {
        let Some((r, ox, oy)) = self.clipr(rect(dx, dy, mw, mh)) else { return };
        let c = pm(c);
        let w = self.w;
        for y in 0..r.h {
            let base = ((r.y + y) * w + r.x) as usize;
            let mb = ((oy + y) * mw + ox) as usize;
            for x in 0..r.w as usize {
                let a = m[mb + x] as u32;
                if a == 0 {
                    continue;
                }
                let i = base + x;
                self.px[i] = over(self.px[i], if a == 255 { c } else { scale_px(c, a) });
            }
        }
    }

    /// Polar M3 shape, optionally morphing toward `k2` by `t`.
    pub fn shape(&mut self, cx: f32, cy: f32, rr: f32, k1: Shape, t: f32, k2: Shape, rot: f32, c: u32) {
        let b = rect((cx - rr - 2.0) as i32, (cy - rr - 2.0) as i32, (2.0 * rr + 5.0) as i32, (2.0 * rr + 5.0) as i32);
        let Some((r, _, _)) = self.clipr(b) else { return };
        let c = pm(c);
        let w = self.w;
        let circle = k1 == Shape::Circle && (k2 == Shape::Circle || t <= 0.0);
        // the shape lies between two circles: inside the smaller every pixel is
        // covered (one span per row), outside the bigger none; the angle (atan2,
        // the costly part) is only needed in the band between them
        let (lo, hi) = if circle {
            (1.0, 1.0)
        } else {
            let (mut lo, mut hi) = (f32::MAX, 0.0f32);
            for i in 0..96 {
                let th = i as f32 / 96.0 * std::f32::consts::TAU;
                let mut sr = shape_r(k1, th);
                if t > 0.0 {
                    sr += (shape_r(k2, th) - sr) * t;
                }
                lo = lo.min(sr);
                hi = hi.max(sr);
            }
            (lo - 0.02, hi + 0.02)
        };
        let r_in = (lo * rr - 1.0).max(0.0);
        let r_out = hi * rr + 1.5;
        for y in r.y..r.y + r.h {
            let dy = y as f32 + 0.5 - cy;
            if dy.abs() > r_out {
                continue;
            }
            // the solid middle of this row
            let (sx0, sx1) = if dy.abs() < r_in {
                let hw = (r_in * r_in - dy * dy).sqrt();
                (((cx - hw).ceil() as i32).max(r.x), ((cx + hw).floor() as i32).min(r.x + r.w))
            } else {
                (0, 0)
            };
            let ow = (r_out * r_out - dy * dy).max(0.0).sqrt();
            let x0 = ((cx - ow).floor() as i32).max(r.x);
            let x1 = ((cx + ow).ceil() as i32 + 1).min(r.x + r.w);
            let row = (y * w) as usize;
            if sx1 > sx0 {
                blend_span(&mut self.px[row + sx0 as usize..row + sx1 as usize], c);
            }
            for x in x0..x1 {
                if x >= sx0 && x < sx1 {
                    continue;
                }
                let dx = x as f32 + 0.5 - cx;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist > r_out {
                    continue;
                }
                let sr = if circle || dist < r_in {
                    1.0
                } else {
                    let th = fast_atan2(dy, dx) - rot;
                    let mut sr = shape_r(k1, th);
                    if t > 0.0 {
                        sr += (shape_r(k2, th) - sr) * t;
                    }
                    sr
                };
                let cov = sr * rr - dist + 0.5;
                if cov <= 0.0 {
                    continue;
                }
                let a = if cov >= 1.0 { 255 } else { (cov * 255.0) as u32 };
                let i = row + x as usize;
                self.px[i] = over(self.px[i], if a == 255 { c } else { scale_px(c, a) });
            }
        }
    }

    /// A line from (x0,y0) to (x1,y1) with round ends, `r` = half its thickness.
    pub fn capsule(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, r: f32, c: u32) {
        let bx = rect((x0.min(x1) - r - 2.0) as i32, (y0.min(y1) - r - 2.0) as i32, ((x0 - x1).abs() + 2.0 * r + 5.0) as i32, ((y0 - y1).abs() + 2.0 * r + 5.0) as i32);
        let Some((rc, _, _)) = self.clipr(bx) else { return };
        let c = pm(c);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let ll = (dx * dx + dy * dy).max(1e-6);
        let w = self.w;
        for y in rc.y..rc.y + rc.h {
            let py = y as f32 + 0.5 - y0;
            for x in rc.x..rc.x + rc.w {
                let px = x as f32 + 0.5 - x0;
                let t = ((px * dx + py * dy) / ll).clamp(0.0, 1.0);
                let (ex, ey) = (px - dx * t, py - dy * t);
                let cov = r + 0.5 - (ex * ex + ey * ey).sqrt();
                if cov <= 0.0 {
                    continue;
                }
                let a = if cov >= 1.0 { 255 } else { (cov * 255.0) as u32 };
                let i = (y * w + x) as usize;
                self.px[i] = over(self.px[i], if a == 255 { c } else { scale_px(c, a) });
            }
        }
    }

    /// d = a*(1-t) + b*t (full surfaces, same size). Used for background crossfades.
    pub fn mix_from(&mut self, a: &Surface, b: &Surface, t: f32) {
        let t = (t.clamp(0.0, 1.0) * 255.0) as u32;
        if t == 0 {
            self.px.copy_from_slice(&a.px);
        } else if t >= 255 {
            self.px.copy_from_slice(&b.px);
        } else {
            for ((d, &pa), &pb) in self.px.iter_mut().zip(&a.px).zip(&b.px) {
                *d = scale_px(pa, 255 - t).wrapping_add(scale_px(pb, t));
            }
        }
    }

    // -------------------------------------------------------------- images
    pub fn from_rgba(rgba: &[u8], w: i32, h: i32) -> Surface {
        let mut s = Surface::new(w, h);
        for (i, p) in rgba.chunks_exact(4).enumerate() {
            let c = ((p[3] as u32) << 24) | ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32;
            s.px[i] = if p[3] == 0 { 0 } else { pm(c) };
        }
        s
    }

    pub fn load_qoi(p: &Path) -> Option<Surface> {
        let d = std::fs::read(p).ok()?;
        qoi_decode(&d)
    }

    pub fn save_qoi(&self, p: &Path) -> std::io::Result<()> {
        crate::util::write_atomic(p, &qoi_encode(self))
    }

    /// High quality resize: box filter when shrinking, bilinear when growing.
    pub fn scaled(&self, w: i32, h: i32) -> Surface {
        let mut d = Surface::new(w, h);
        let fx = self.w as f32 / w as f32;
        let fy = self.h as f32 / h as f32;
        for y in 0..h {
            for x in 0..w {
                let out;
                if fx > 1.0 || fy > 1.0 {
                    let x0 = (x as f32 * fx) as i32;
                    let x1 = (((x + 1) as f32 * fx) as i32).max(x0 + 1).min(self.w);
                    let y0 = (y as f32 * fy) as i32;
                    let y1 = (((y + 1) as f32 * fy) as i32).max(y0 + 1).min(self.h);
                    let mut acc = [0u32; 4];
                    let mut n = 0u32;
                    for yy in y0..y1 {
                        for xx in x0..x1 {
                            let c = self.px[(yy * self.w + xx) as usize];
                            acc[0] += c >> 24;
                            acc[1] += (c >> 16) & 255;
                            acc[2] += (c >> 8) & 255;
                            acc[3] += c & 255;
                            n += 1;
                        }
                    }
                    let n = n.max(1);
                    out = ((acc[0] / n) << 24) | ((acc[1] / n) << 16) | ((acc[2] / n) << 8) | (acc[3] / n);
                } else {
                    let sx = (x as f32 + 0.5) * fx - 0.5;
                    let sy = (y as f32 + 0.5) * fy - 0.5;
                    let ix = sx.floor() as i32;
                    let iy = sy.floor() as i32;
                    let ax = sx - ix as f32;
                    let ay = sy - iy as f32;
                    let mut res = [0f32; 4];
                    for k in 0..4 {
                        let px = (ix + (k & 1)).clamp(0, self.w - 1);
                        let py = (iy + (k >> 1)).clamp(0, self.h - 1);
                        let wgt = (if k & 1 == 1 { ax } else { 1.0 - ax }) * (if k >> 1 == 1 { ay } else { 1.0 - ay });
                        let c = self.px[(py * self.w + px) as usize];
                        res[0] += (c >> 24) as f32 * wgt;
                        res[1] += ((c >> 16) & 255) as f32 * wgt;
                        res[2] += ((c >> 8) & 255) as f32 * wgt;
                        res[3] += (c & 255) as f32 * wgt;
                    }
                    out = ((res[0] + 0.5) as u32) << 24
                        | ((res[1] + 0.5) as u32) << 16
                        | ((res[2] + 0.5) as u32) << 8
                        | (res[3] + 0.5) as u32;
                }
                d.px[(y * w + x) as usize] = out;
            }
        }
        d
    }

    /// Crop a w:h aspect window from the center ("cover" fit) and scale to w x h.
    pub fn cover(&self, w: i32, h: i32) -> Surface {
        let sa = self.w as f32 / self.h as f32;
        let da = w as f32 / h as f32;
        let (cw, ch) = if sa > da { ((self.h as f32 * da) as i32, self.h) } else { (self.w, (self.w as f32 / da) as i32) };
        let cx = (self.w - cw) / 2;
        let cy = (self.h - ch) / 2;
        let mut c = Surface::new(cw.max(1), ch.max(1));
        for y in 0..c.h {
            let sb = ((cy + y) * self.w + cx) as usize;
            let db = (y * c.w) as usize;
            c.px[db..db + c.w as usize].copy_from_slice(&self.px[sb..sb + c.w as usize]);
        }
        c.scaled(w, h)
    }

    /// One-off blur: downscale x4, 3x box blur, upscale; optional darkening.
    /// Called only when something needs a blurred copy (install time, sheet open).
    pub fn blurred(&self, darken: u32) -> Surface {
        let sw = (self.w / 4).max(1);
        let sh = (self.h / 4).max(1);
        let small = self.scaled(sw, sh);
        let mut a = small.px.clone();
        let mut b = vec![0u32; a.len()];
        let rad: i32 = 3;
        let dn = (2 * rad + 1) as u32;
        for _ in 0..3 {
            for y in 0..sh {
                for x in 0..sw {
                    let mut acc = [0u32; 3];
                    for k in -rad..=rad {
                        let c = a[(y * sw + (x + k).clamp(0, sw - 1)) as usize];
                        acc[0] += (c >> 16) & 255;
                        acc[1] += (c >> 8) & 255;
                        acc[2] += c & 255;
                    }
                    b[(y * sw + x) as usize] = 0xFF000000 | ((acc[0] / dn) << 16) | ((acc[1] / dn) << 8) | (acc[2] / dn);
                }
            }
            for y in 0..sh {
                for x in 0..sw {
                    let mut acc = [0u32; 3];
                    for k in -rad..=rad {
                        let c = b[((y + k).clamp(0, sh - 1) * sw + x) as usize];
                        acc[0] += (c >> 16) & 255;
                        acc[1] += (c >> 8) & 255;
                        acc[2] += c & 255;
                    }
                    a[(y * sw + x) as usize] = 0xFF000000 | ((acc[0] / dn) << 16) | ((acc[1] / dn) << 8) | (acc[2] / dn);
                }
            }
        }
        let tmp = Surface { w: sw, h: sh, px: a, clip: rect(0, 0, sw, sh) };
        let mut up = tmp.scaled(self.w, self.h);
        if darken > 0 {
            for p in up.px.iter_mut() {
                *p = 0xFF000000 | (scale_px(*p, 255 - darken) & 0xFFFFFF);
            }
        }
        up
    }
}

// ------------------------------------------------------------------ QOI
fn qoi_hash(p: [u8; 4]) -> usize {
    (p[0] as usize * 3 + p[1] as usize * 5 + p[2] as usize * 7 + p[3] as usize * 11) % 64
}

pub fn qoi_decode(d: &[u8]) -> Option<Surface> {
    if d.len() < 22 || &d[0..4] != b"qoif" {
        return None;
    }
    let w = u32::from_be_bytes([d[4], d[5], d[6], d[7]]) as i32;
    let h = u32::from_be_bytes([d[8], d[9], d[10], d[11]]) as i32;
    if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
        return None;
    }
    let mut s = Surface::new(w, h);
    let mut idx = [[0u8; 4]; 64];
    let mut px = [0u8, 0, 0, 255];
    let mut p = 14usize;
    let end = d.len().saturating_sub(8);
    let mut run = 0u32;
    let mut opaque = true;
    for i in 0..(w * h) as usize {
        if run > 0 {
            run -= 1;
        } else if p < end {
            let b1 = d[p];
            p += 1;
            if b1 == 0xFE {
                px[0] = d[p];
                px[1] = d[p + 1];
                px[2] = d[p + 2];
                p += 3;
            } else if b1 == 0xFF {
                px.copy_from_slice(&d[p..p + 4]);
                p += 4;
            } else {
                match b1 & 0xC0 {
                    0x00 => px = idx[b1 as usize],
                    0x40 => {
                        px[0] = px[0].wrapping_add(((b1 >> 4) & 3).wrapping_sub(2));
                        px[1] = px[1].wrapping_add(((b1 >> 2) & 3).wrapping_sub(2));
                        px[2] = px[2].wrapping_add((b1 & 3).wrapping_sub(2));
                    }
                    0x80 => {
                        let b2 = d[p];
                        p += 1;
                        let vg = (b1 & 0x3F).wrapping_sub(32);
                        px[0] = px[0].wrapping_add(vg.wrapping_sub(8).wrapping_add((b2 >> 4) & 0x0F));
                        px[1] = px[1].wrapping_add(vg);
                        px[2] = px[2].wrapping_add(vg.wrapping_sub(8).wrapping_add(b2 & 0x0F));
                    }
                    _ => run = (b1 & 0x3F) as u32,
                }
            }
            idx[qoi_hash(px)] = px;
        }
        if px[3] != 255 {
            opaque = false;
        }
        s.px[i] = ((px[3] as u32) << 24) | ((px[0] as u32) << 16) | ((px[1] as u32) << 8) | px[2] as u32;
    }
    if !opaque {
        for c in s.px.iter_mut() {
            *c = if *c >> 24 == 0 { 0 } else { pm(*c) };
        }
    }
    Some(s)
}

pub fn qoi_encode(s: &Surface) -> Vec<u8> {
    let mut o = Vec::with_capacity((s.w * s.h * 3) as usize);
    o.extend_from_slice(b"qoif");
    o.extend_from_slice(&(s.w as u32).to_be_bytes());
    o.extend_from_slice(&(s.h as u32).to_be_bytes());
    o.push(4);
    o.push(0);
    let mut idx = [[0u8; 4]; 64];
    let mut prev = [0u8, 0, 0, 255];
    let mut run = 0u8;
    let n = s.px.len();
    for (i, &c) in s.px.iter().enumerate() {
        let a = c >> 24;
        let px: [u8; 4] = if a == 0 {
            [0, 0, 0, 0]
        } else if a == 255 {
            [(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]
        } else {
            [
                (((c >> 16) & 255) * 255 / a).min(255) as u8,
                (((c >> 8) & 255) * 255 / a).min(255) as u8,
                ((c & 255) * 255 / a).min(255) as u8,
                a as u8,
            ]
        };
        if px == prev {
            run += 1;
            if run == 62 || i == n - 1 {
                o.push(0xC0 | (run - 1));
                run = 0;
            }
            continue;
        }
        if run > 0 {
            o.push(0xC0 | (run - 1));
            run = 0;
        }
        let h = qoi_hash(px);
        if idx[h] == px {
            o.push(h as u8);
        } else {
            idx[h] = px;
            if px[3] == prev[3] {
                let vr = px[0].wrapping_sub(prev[0]) as i8 as i32;
                let vg = px[1].wrapping_sub(prev[1]) as i8 as i32;
                let vb = px[2].wrapping_sub(prev[2]) as i8 as i32;
                let vgr = vr - vg;
                let vgb = vb - vg;
                if (-2..=1).contains(&vr) && (-2..=1).contains(&vg) && (-2..=1).contains(&vb) {
                    o.push(0x40 | (((vr + 2) << 4) | ((vg + 2) << 2) | (vb + 2)) as u8);
                } else if (-8..=7).contains(&vgr) && (-32..=31).contains(&vg) && (-8..=7).contains(&vgb) {
                    o.push(0x80 | (vg + 32) as u8);
                    o.push((((vgr + 8) << 4) | (vgb + 8)) as u8);
                } else {
                    o.extend_from_slice(&[0xFE, px[0], px[1], px[2]]);
                }
            } else {
                o.extend_from_slice(&[0xFF, px[0], px[1], px[2], px[3]]);
            }
        }
        prev = px;
    }
    o.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
    o
}

// ------------------------------------------------------------------ blur / grading
/// Box blur with running sums (O(n) whatever the radius), RGB only, alpha forced opaque.
fn box_pass(src: &[u32], dst: &mut [u32], w: usize, h: usize, r: usize, horizontal: bool) {
    let (len, lines) = if horizontal { (w, h) } else { (h, w) };
    let at = |line: usize, i: usize| if horizontal { line * w + i } else { i * w + line };
    let div = (2 * r + 1) as u32;
    for line in 0..lines {
        let mut acc = [0u32; 3];
        let get = |i: isize| -> u32 { src[at(line, i.clamp(0, len as isize - 1) as usize)] };
        for k in -(r as isize)..=(r as isize) {
            let c = get(k);
            acc[0] += (c >> 16) & 255;
            acc[1] += (c >> 8) & 255;
            acc[2] += c & 255;
        }
        for i in 0..len {
            dst[at(line, i)] = 0xFF000000 | ((acc[0] / div) << 16) | ((acc[1] / div) << 8) | (acc[2] / div);
            let out = get(i as isize - r as isize);
            let inn = get(i as isize + r as isize + 1);
            acc[0] = acc[0] + ((inn >> 16) & 255) - ((out >> 16) & 255);
            acc[1] = acc[1] + ((inn >> 8) & 255) - ((out >> 8) & 255);
            acc[2] = acc[2] + (inn & 255) - (out & 255);
        }
    }
}

/// Box pass over all four channels (premultiplied stays premultiplied).
fn box_pass4(src: &[u32], dst: &mut [u32], w: usize, h: usize, r: usize, horizontal: bool) {
    let (len, lines) = if horizontal { (w, h) } else { (h, w) };
    let at = |line: usize, i: usize| if horizontal { line * w + i } else { i * w + line };
    let div = (2 * r + 1) as u32;
    for line in 0..lines {
        let mut acc = [0u32; 4];
        let get = |i: isize| -> u32 { if i < 0 || i >= len as isize { 0 } else { src[at(line, i as usize)] } };
        for k in -(r as isize)..=(r as isize) {
            let c = get(k);
            for (j, a) in acc.iter_mut().enumerate() {
                *a += (c >> (24 - j * 8)) & 255;
            }
        }
        for i in 0..len {
            dst[at(line, i)] = ((acc[0] / div) << 24) | ((acc[1] / div) << 16) | ((acc[2] / div) << 8) | (acc[3] / div);
            let out = get(i as isize - r as isize);
            let inn = get(i as isize + r as isize + 1);
            for (j, a) in acc.iter_mut().enumerate() {
                let sh = 24 - j * 8;
                *a = *a + ((inn >> sh) & 255) - ((out >> sh) & 255);
            }
        }
    }
}

impl Surface {
    /// Blur that keeps transparency (text on a clear layer: soft lines, glow).
    /// Small surfaces only; `rad` in px.
    pub fn blur_alpha(&self, rad: i32) -> Surface {
        let mut out = Surface::new(self.w, self.h);
        out.px.copy_from_slice(&self.px);
        let r = (rad / 2).max(1) as usize;
        let (w, h) = (self.w as usize, self.h as usize);
        let mut tmp = vec![0u32; w * h];
        for _ in 0..3 {
            box_pass4(&out.px, &mut tmp, w, h, r, true);
            box_pass4(&tmp, &mut out.px, w, h, r, false);
        }
        out
    }

    /// Gaussian-like blur, strength 0..100 (≈ radius 0..50 px). Downscales for
    /// big radii, so it stays well under 100 ms on the console. Not per frame.
    pub fn blur(&self, strength: i32) -> Surface {
        let rad = strength.clamp(0, 100) as f32 * 0.5;
        if rad < 1.0 {
            let mut c = Surface::new(self.w, self.h);
            c.px.copy_from_slice(&self.px);
            return c;
        }
        let f = if rad >= 12.0 { 4 } else if rad >= 6.0 { 2 } else { 1 };
        let mut small = if f > 1 { self.scaled((self.w / f).max(1), (self.h / f).max(1)) } else { let mut c = Surface::new(self.w, self.h); c.px.copy_from_slice(&self.px); c };
        let r = ((rad / f as f32) / 2.0).round().max(1.0) as usize;
        let (w, h) = (small.w as usize, small.h as usize);
        let mut tmp = vec![0u32; w * h];
        for _ in 0..3 {
            box_pass(&small.px, &mut tmp, w, h, r, true);
            box_pass(&tmp, &mut small.px, w, h, r, false);
        }
        if f > 1 {
            small.scaled(self.w, self.h)
        } else {
            small
        }
    }

    /// Color grading in place (glass look): contrast/saturation/brightness, 50 = neutral.
    pub fn grade(&mut self, contrast: i32, saturation: i32, brightness: i32) {
        if contrast == 50 && saturation == 50 && brightness == 50 {
            return;
        }
        let c = 1.0 + (contrast - 50) as f32 / 50.0 * 0.6; // 0.4 .. 1.6
        let s = (saturation as f32 / 50.0).clamp(0.0, 2.0); // 0 .. 2
        let b = (brightness - 50) as f32 / 50.0 * 70.0; // -70 .. +70
        let mut lut = [0u8; 256];
        for (i, v) in lut.iter_mut().enumerate() {
            *v = (((i as f32 - 128.0) * c + 128.0 + b).clamp(0.0, 255.0)) as u8;
        }
        for p in self.px.iter_mut() {
            let (r, g, bl) = (((*p >> 16) & 255) as f32, ((*p >> 8) & 255) as f32, (*p & 255) as f32);
            let l = 0.299 * r + 0.587 * g + 0.114 * bl;
            let f = |x: f32| lut[(l + (x - l) * s).clamp(0.0, 255.0) as usize] as u32;
            *p = (*p & 0xFF000000) | (f(r) << 16) | (f(g) << 8) | f(bl);
        }
    }

    /// Horizontal motion blur of a region (box of `r` px), for fast-moving rows.
    pub fn hblur_region(&mut self, r: Rect, rad: i32) {
        let Some((r, _, _)) = self.clipr(r) else { return };
        if rad < 1 {
            return;
        }
        let w = r.w as usize;
        let mut line = vec![0u32; w];
        let mut out = vec![0u32; w];
        for y in r.y..r.y + r.h {
            let b = (y * self.w + r.x) as usize;
            line.copy_from_slice(&self.px[b..b + w]);
            box_pass(&line, &mut out, w, 1, rad as usize, true);
            self.px[b..b + w].copy_from_slice(&out);
        }
    }

    /// Sample with bilinear filtering (clamped), premultiplied.
    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> u32 {
        let x = x.clamp(0.0, (self.w - 1) as f32);
        let y = y.clamp(0.0, (self.h - 1) as f32);
        let ix = x as i32;
        let iy = y as i32;
        let ax = ((x - ix as f32) * 256.0) as u32;
        let ay = ((y - iy as f32) * 256.0) as u32;
        let x1 = (ix + 1).min(self.w - 1);
        let y1 = (iy + 1).min(self.h - 1);
        let p = |xx: i32, yy: i32| self.px[(yy * self.w + xx) as usize];
        let lerp = |a: u32, b: u32, t: u32| -> u32 {
            let mut o = 0;
            for sh in [0u32, 8, 16, 24] {
                let ca = (a >> sh) & 255;
                let cb = (b >> sh) & 255;
                o |= ((ca * (256 - t) + cb * t) >> 8) << sh;
            }
            o
        };
        lerp(lerp(p(ix, iy), p(x1, iy), ax), lerp(p(ix, y1), p(x1, y1), ax), ay)
    }
}


