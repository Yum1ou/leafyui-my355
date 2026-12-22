//! Text and icons: rustybuzz shaping (kerning/ligatures) + ab_glyph rasterizing,
//! with a glyph cache per (face, size).
use ab_glyph::{point, Font as _, FontRef, GlyphId, VariableFont as _};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::gfx::{Rect, Surface};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Face {
    Display = 0,
    Headline,
    Title,
    Body,
    Label,
    Numeric,
    Icon,
    IconLine,
}
const FILES: [&str; 8] = ["display", "headline", "title", "body", "label", "numeric", "icons", "icons_line"];

struct FaceData {
    ab: FontRef<'static>,
    hb: rustybuzz::Face<'static>,
    upem: f32,
    asc: f32,
    desc: f32,
    cap: f32,
}

struct Glyph {
    w: i32,
    h: i32,
    xoff: i32,
    yoff: i32,
    bmp: Vec<u8>,
}

struct TextSys {
    faces: Vec<Option<FaceData>>, // 8 built-in, then 6 user text faces (if a font was picked)
    user: bool,
    cache: HashMap<(u8, u16, u16), Glyph>,
    // the UI draws the same strings every frame: shaping and line breaking are
    // done once and reused (bounded caches, flushed when full)
    shaped: HashMap<(u8, u16, String), Rc<Shaped>>,
    layout: HashMap<(u8, u16, i32, i32, String), Rc<Vec<String>>>,
}

thread_local! {
    static SYS: RefCell<Option<TextSys>> = const { RefCell::new(None) };
}

pub fn init(res: &std::path::Path) -> bool {
    let mut faces = Vec::new();
    let mut ok = 0;
    for f in FILES {
        let p = res.join("fonts").join(format!("{f}.ttf"));
        let data: Option<&'static [u8]> = std::fs::read(&p).ok().map(|v| &*Box::leak(v.into_boxed_slice()));
        let fd = data.and_then(|d| {
            let ab = FontRef::try_from_slice(d).ok()?;
            let hb = rustybuzz::Face::from_slice(d, 0)?;
            let upem = ab.units_per_em().unwrap_or(1000.0);
            let cap = ab
                .outline(ab.glyph_id('H'))
                .map(|o| o.bounds.max.y.abs().max(o.bounds.min.y.abs()))
                .unwrap_or(upem * 0.7);
            Some(FaceData { asc: ab.ascent_unscaled(), desc: ab.descent_unscaled(), cap, upem, ab, hb })
        });
        if fd.is_some() {
            ok += 1;
        } else {
            crate::logln!("font missing: {}", p.display());
        }
        faces.push(fd);
    }
    for _ in 0..6 {
        faces.push(None);
    }
    SYS.with(|s| *s.borrow_mut() = Some(TextSys { faces, user: false, cache: HashMap::new(), shaped: HashMap::new(), layout: HashMap::new() }));
    ok > 0
}

fn face_data(d: &'static [u8], wght: Option<f32>) -> Option<FaceData> {
    let mut ab = FontRef::try_from_slice(d).ok()?;
    let mut hb = rustybuzz::Face::from_slice(d, 0)?;
    if let Some(w) = wght {
        ab.set_variation(b"wght", w);
        hb.set_variations(&[rustybuzz::Variation { tag: rustybuzz::ttf_parser::Tag::from_bytes(b"wght"), value: w }]);
    }
    let upem = ab.units_per_em().unwrap_or(1000.0);
    let cap = ab
        .outline(ab.glyph_id('H'))
        .map(|o| o.bounds.max.y.abs().max(o.bounds.min.y.abs()))
        .unwrap_or(upem * 0.7);
    Some(FaceData { asc: ab.ascent_unscaled(), desc: ab.descent_unscaled(), cap, upem, ab, hb })
}

/// Use a font from the Fonts folder for all text (icons keep Material Symbols).
/// Variable fonts get a weight per role; strings with glyphs the font lacks
/// fall back to the built-in font. `None` restores the built-in font.
pub fn set_user_font(path: Option<&std::path::Path>) -> bool {
    let data: Option<&'static [u8]> = path.and_then(|p| std::fs::read(p).ok()).map(|v| &*Box::leak(v.into_boxed_slice()));
    with(|ts| {
        for i in 8..14 {
            ts.faces[i] = None;
        }
        ts.user = false;
        if let Some(d) = data {
            let variable = FontRef::try_from_slice(d).map(|f| f.variations().iter().any(|a| &a.tag == b"wght")).unwrap_or(false);
            // display, headline, title, body, label, numeric
            let weights = [720.0, 660.0, 600.0, 420.0, 600.0, 720.0];
            for (k, w) in weights.iter().enumerate() {
                ts.faces[8 + k] = face_data(d, if variable { Some(*w) } else { None });
            }
            ts.user = ts.faces[8].is_some();
        }
        ts.cache.clear();
        ts.shaped.clear();
        ts.layout.clear();
        ts.user
    })
}

fn with<R>(f: impl FnOnce(&mut TextSys) -> R) -> R {
    SYS.with(|s| f(s.borrow_mut().as_mut().expect("text not initialised")))
}

fn face_idx(ts: &TextSys, face: Face) -> usize {
    let i = face as usize;
    if ts.user && i < 6 && ts.faces[8 + i].is_some() {
        return 8 + i;
    }
    if ts.faces[i].is_some() {
        i
    } else {
        Face::Body as usize
    }
}

/// Line metrics in px: (ascent, descent(positive), line height, cap height)
pub fn metrics(face: Face, px: i32) -> (i32, i32, i32, i32) {
    with(|ts| {
        let fd = ts.faces[face_idx(ts, face)].as_ref().unwrap();
        let k = px as f32 / fd.upem;
        let a = (fd.asc * k).ceil() as i32;
        let d = (-fd.desc * k).ceil() as i32;
        (a, d, a + d, (fd.cap * k).round() as i32)
    })
}

struct Shaped {
    fi: usize, // face actually used (a user font may fall back to the built-in one)
    glyphs: Vec<(u16, f32, f32, f32)>, // gid, x, y_off, advance
    width: f32,
}

fn shape(ts: &mut TextSys, fi: usize, px: i32, s: &str) -> Rc<Shaped> {
    let key = (fi as u8, px as u16, s.to_string());
    if let Some(sh) = ts.shaped.get(&key) {
        return sh.clone();
    }
    let mut sh = shape_uncached(ts, fi, px, s);
    if fi >= 8 && sh.glyphs.iter().any(|g| g.0 == 0) && s.chars().any(|c| !c.is_whitespace()) {
        sh = shape_uncached(ts, fi - 8, px, s);
    }
    let sh = Rc::new(sh);
    if ts.shaped.len() > 1500 {
        ts.shaped.clear();
    }
    ts.shaped.insert(key, sh.clone());
    sh
}

fn shape_uncached(ts: &TextSys, fi: usize, px: i32, s: &str) -> Shaped {
    let fd = ts.faces[fi].as_ref().unwrap();
    let k = px as f32 / fd.upem;
    let mut buf = rustybuzz::UnicodeBuffer::new();
    buf.push_str(s);
    let gb = rustybuzz::shape(&fd.hb, &[], buf);
    let mut x = 0.0;
    let mut glyphs = Vec::with_capacity(gb.len());
    for (info, pos) in gb.glyph_infos().iter().zip(gb.glyph_positions()) {
        let adv = pos.x_advance as f32 * k;
        glyphs.push((info.glyph_id as u16, x + pos.x_offset as f32 * k, -pos.y_offset as f32 * k, adv));
        x += adv;
    }
    Shaped { fi, glyphs, width: x }
}

fn raster<'a>(ts: &'a mut TextSys, fi: usize, px: i32, gid: u16) -> &'a Glyph {
    let key = (fi as u8, px as u16, gid);
    if !ts.cache.contains_key(&key) {
        let fd = ts.faces[fi].as_ref().unwrap();
        // PxScale is the ascent-descent height; we want em == px (pt_to_px_scale adds 96/72)
        let scale = ab_glyph::PxScale::from(px as f32 * fd.ab.height_unscaled() / fd.upem);
        let g = GlyphId(gid).with_scale_and_position(scale, point(0.0, 0.0));
        let glyph = match fd.ab.outline_glyph(g) {
            Some(og) => {
                let b = og.px_bounds();
                let w = b.width().ceil() as i32;
                let h = b.height().ceil() as i32;
                let mut bmp = vec![0u8; (w.max(0) * h.max(0)) as usize];
                og.draw(|x, y, c| {
                    let i = (y as i32 * w + x as i32) as usize;
                    if i < bmp.len() {
                        bmp[i] = (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    }
                });
                Glyph { w, h, xoff: b.min.x.floor() as i32, yoff: b.min.y.floor() as i32, bmp }
            }
            None => Glyph { w: 0, h: 0, xoff: 0, yoff: 0, bmp: vec![] },
        };
        if ts.cache.len() > 4000 {
            ts.cache.clear();
        }
        ts.cache.insert(key, glyph);
    }
    &ts.cache[&key]
}

fn draw_shaped(ts: &mut TextSys, d: &mut Surface, _fi: usize, px: i32, x: f32, base: i32, sh: &Shaped, c: u32) {
    let fi = sh.fi;
    for &(gid, gx, gy, _) in &sh.glyphs {
        let g = raster(ts, fi, px, gid);
        if g.w > 0 {
            d.mask(&g.bmp, g.w, g.h, (x + gx).round() as i32 + g.xoff, base + gy.round() as i32 + g.yoff, c);
        }
    }
}

pub fn measure(face: Face, px: i32, s: &str) -> i32 {
    measure_f(face, px, s).ceil() as i32
}

fn measure_f(face: Face, px: i32, s: &str) -> f32 {
    with(|ts| {
        let fi = face_idx(ts, face);
        shape(ts, fi, px, s).width
    })
}

/// Fit text into maxw with an ellipsis (result cached).
pub fn ellipsize(face: Face, px: i32, s: &str, maxw: i32) -> String {
    if maxw <= 0 {
        return s.to_string();
    }
    let key = with(|ts| (face_idx(ts, face) as u8, px as u16, maxw, -1, s.to_string()));
    if let Some(l) = with(|ts| ts.layout.get(&key).cloned()) {
        return l[0].clone();
    }
    let out = if measure(face, px, s) <= maxw {
        s.to_string()
    } else {
        let idx: Vec<usize> = s.char_indices().map(|(i, _)| i).collect();
        let (mut lo, mut hi) = (0usize, idx.len());
        while lo < hi {
            let mid = (lo + hi + 1) / 2;
            let cand = format!("{}…", s[..idx.get(mid).copied().unwrap_or(s.len())].trim_end());
            if measure(face, px, &cand) <= maxw {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        format!("{}…", s[..idx.get(lo).copied().unwrap_or(s.len())].trim_end())
    };
    with(|ts| {
        if ts.layout.len() > 600 {
            ts.layout.clear();
        }
        ts.layout.insert(key, Rc::new(vec![out.clone()]));
    });
    out
}

/// Draw with top of line box at y. Returns drawn width.
pub fn draw(d: &mut Surface, face: Face, px: i32, x: i32, y: i32, s: &str, c: u32, maxw: i32) -> i32 {
    let owned;
    let s = if maxw > 0 {
        owned = ellipsize(face, px, s, maxw);
        owned.as_str()
    } else {
        s
    };
    let (asc, _, _, _) = metrics(face, px);
    with(|ts| {
        let fi = face_idx(ts, face);
        let sh = shape(ts, fi, px, s);
        draw_shaped(ts, d, fi, px, x as f32, y + asc, &sh, c);
        sh.width.ceil() as i32
    })
}

/// Draw with the baseline at `base`.
pub fn draw_base(d: &mut Surface, face: Face, px: i32, x: i32, base: i32, s: &str, c: u32, maxw: i32) -> i32 {
    let (asc, _, _, _) = metrics(face, px);
    draw(d, face, px, x, base - asc, s, c, maxw)
}

/// Center horizontally, and vertically by cap height.
pub fn draw_center(d: &mut Surface, face: Face, px: i32, r: Rect, s: &str, c: u32) {
    let s = ellipsize(face, px, s, r.w);
    let w = measure(face, px, &s);
    let (_, _, _, cap) = metrics(face, px);
    draw_base(d, face, px, r.x + (r.w - w) / 2, r.y + (r.h + cap) / 2, &s, c, 0);
}

/// Right-aligned, baseline.
pub fn draw_right(d: &mut Surface, face: Face, px: i32, right: i32, base: i32, s: &str, c: u32) -> i32 {
    let w = measure(face, px, s);
    draw_base(d, face, px, right - w, base, s, c, 0);
    w
}

pub fn break_lines(face: Face, px: i32, w: i32, maxlines: i32, s: &str) -> Rc<Vec<String>> {
    let key = with(|ts| (face_idx(ts, face) as u8, px as u16, w, maxlines, s.to_string()));
    if let Some(l) = with(|ts| ts.layout.get(&key).cloned()) {
        return l;
    }
    let space = measure_f(face, px, " ");
    let mut lines: Vec<String> = Vec::new();
    'outer: for para in s.split('\n') {
        let mut cur = String::new();
        let mut cw = 0.0f32;
        for word in para.split_whitespace() {
            let ww = measure_f(face, px, word);
            let add = if cur.is_empty() { ww } else { space + ww };
            if cur.is_empty() || cw + add <= w as f32 {
                if !cur.is_empty() {
                    cur.push(' ');
                }
                cur.push_str(word);
                cw += add;
            } else {
                lines.push(std::mem::take(&mut cur));
                if lines.len() > maxlines as usize {
                    break 'outer;
                }
                cur.push_str(word);
                cw = ww;
            }
        }
        lines.push(cur);
    }
    while lines.last().is_some_and(|l| l.is_empty()) && lines.len() > 1 {
        lines.pop();
    }
    let n = lines.len().min(maxlines.max(1) as usize);
    if lines.len() > n {
        lines.truncate(n);
        let last = lines.pop().unwrap_or_default();
        lines.push(ellipsize(face, px, &format!("{last} …"), w));
    }
    let l = Rc::new(lines);
    with(|ts| {
        if ts.layout.len() > 600 {
            ts.layout.clear();
        }
        ts.layout.insert(key, l.clone());
    });
    l
}

/// Word wrap; returns number of lines (d=None to only measure). Layout is cached.
pub fn wrap(d: Option<&mut Surface>, face: Face, px: i32, x: i32, y: i32, w: i32, maxlines: i32, lh: i32, s: &str, c: u32) -> i32 {
    let lines = break_lines(face, px, w, maxlines.max(1), s);
    if let Some(d) = d {
        for (i, l) in lines.iter().enumerate() {
            draw(d, face, px, x, y + i as i32 * lh, l, c, 0);
        }
    }
    lines.len() as i32
}

/// Material Symbol centered at (cx, cy); em box = px.
pub fn icon(d: &mut Surface, filled: bool, px: i32, cx: i32, cy: i32, ch: char, c: u32) {
    let face = if filled { Face::Icon } else { Face::IconLine };
    with(|ts| {
        let fi = face_idx(ts, face);
        let gid = ts.faces[fi].as_ref().unwrap().ab.glyph_id(ch).0;
        let g = raster(ts, fi, px, gid);
        if g.w > 0 {
            d.mask(&g.bmp, g.w, g.h, cx - px / 2 + g.xoff, cy + px / 2 + g.yoff, c);
        }
    })
}
