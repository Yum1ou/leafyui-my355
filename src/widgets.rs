//! Material 3 Expressive building blocks, drawn in software.
use crate::gfx::{alpha, mix, over, pm, radii, rect, scale_px, Rect, Shape, Surface, SHAPE_SEQ};
use crate::icons;
use crate::text::{self, Face};
use crate::theme::Theme;

static ROUND: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(50);

/// The user's "corner rounding" (0 square, 50 as designed, 100 twice as round).
pub fn set_round(v: i32) {
    ROUND.store(v.clamp(0, 100), std::sync::atomic::Ordering::Relaxed);
}

/// A container's corner radius after the user's rounding setting. Circles
/// (switch thumbs, badges, icon circles) don't go through this.
pub fn rad(r: f32) -> f32 {
    r * ROUND.load(std::sync::atomic::Ordering::Relaxed) as f32 / 50.0
}

pub fn rads(r: [f32; 4]) -> [f32; 4] {
    r.map(rad)
}

use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
static ROUND_BTN: AtomicI32 = AtomicI32::new(50);
static ROUND_ART: AtomicI32 = AtomicI32::new(50);
static RIM: AtomicI32 = AtomicI32::new(0);
static SURF: AtomicI32 = AtomicI32::new(100);

/// The other roundings (Settings > Look): buttons and chips, art and covers;
/// the glass rim on every surface (0 = none) and how solid surfaces are.
pub fn set_look(btn: i32, art: i32, rim: i32, surf: i32) {
    ROUND_BTN.store(btn.clamp(0, 100), Relaxed);
    ROUND_ART.store(art.clamp(0, 100), Relaxed);
    RIM.store(rim.clamp(0, 100), Relaxed);
    SURF.store(surf.clamp(0, 100), Relaxed);
}

/// Radius of a button, chip or key after the user's setting (pills stay pills).
pub fn rad_btn(r: f32) -> f32 {
    r * ROUND_BTN.load(Relaxed) as f32 / 50.0
}

/// Radius of game art, album covers and app icons.
pub fn rad_art(r: f32) -> f32 {
    r * ROUND_ART.load(Relaxed) as f32 / 50.0
}

/// A surface (card, row, tile, sheet): its color at the user's opacity, and the
/// glass rim when it is on, so every surface looks alike.
pub fn panel(fb: &mut Surface, r: Rect, rad: f32, c: u32) {
    let k = SURF.load(Relaxed);
    let c = if k >= 100 { c } else { alpha(c, ((c >> 24) as i32 * k / 100).max(8)) };
    fb.rrect1(r, rad, c);
    rim(fb, r, radii(rad));
}

/// `panel` with four corner radii (top left, top right, bottom right, bottom left).
pub fn panel4(fb: &mut Surface, r: Rect, rad: [f32; 4], c: u32) {
    let k = SURF.load(Relaxed);
    let c = if k >= 100 { c } else { alpha(c, ((c >> 24) as i32 * k / 100).max(8)) };
    fb.rrect(r, rad, c);
    rim(fb, r, rad);
}

/// Just the rim, for surfaces drawn another way (rendered glass has its own).
pub fn rim(fb: &mut Surface, r: Rect, rad: [f32; 4]) {
    let k = RIM.load(Relaxed);
    if k > 0 {
        crate::glass::rim(fb, r, rad, k as f32 / 100.0);
    }
}

/// Icon corner radius for a square tile of `size` (iOS-like continuous corner).
pub fn icon_radius(size: i32) -> f32 {
    rad_art(size as f32 * 0.19).min(size as f32 / 2.0)
}

// ------------------------------------------------------------------ battery
pub const BAT_W: i32 = 32;
pub const BAT_H: i32 = 17;

/// Width the battery takes for a style (0 icon + %, 1 icon, 2 % only).
pub fn battery_width(style: i32, pct: i32, charging: bool) -> i32 {
    match style {
        2 => text::measure(Face::Label, 15, &format!("{pct}%")) + if charging { 18 } else { 0 },
        _ => BAT_W + if charging { 7 } else { 5 },
    }
}

/// Android 16 style battery: pill body, level fill, number inside (two-tone),
/// nub or bolt. The body keeps its size whether the number is shown or not.
#[allow(clippy::too_many_arguments)]
pub fn battery(fb: &mut Surface, x: i32, cy: i32, pct: i32, charging: bool, style: i32, low_at: i32, th: &Theme) {
    let on = th.on_surface;
    let low = pct <= low_at && !charging;
    if style == 2 {
        let s = format!("{pct}%");
        let (_, _, _, cap) = text::metrics(Face::Label, 15);
        let c = if low { th.error } else { on };
        let w = text::draw_base(fb, Face::Label, 15, x, cy + cap / 2, &s, c, 0);
        if charging {
            text::icon(fb, true, 15, x + w + 9, cy, icons::BOLT, on);
        }
        return;
    }
    let (bw, bh) = (BAT_W, BAT_H);
    if charging {
        // Android 16: the bolt sits over the right end with a gap cut around it.
        // The battery is drawn on its own layer, the gap erased, then the bolt.
        let pad = 4;
        let mut layer = Surface::new(bw + 2 * pad + 8, bh + 2 * pad);
        battery_body(&mut layer, pad, pad + bh / 2, pct, true, style, low_at, th);
        let (bx, by) = (pad + bw, pad + bh / 2);
        let mut mask = Surface::new(layer.w, layer.h);
        text::icon(&mut mask, true, 17, bx, by, icons::BOLT, 0xFFFFFFFF);
        // grow the bolt by ~1.5 px for the gap
        let (mw, mh) = (mask.w, mask.h);
        for yy in 0..mh {
            for xx in 0..mw {
                let mut m = 0u32;
                for (dx, dy) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1), (2, 0), (-2, 0), (0, 2), (0, -2), (1, 1), (-1, 1), (1, -1), (-1, -1)] {
                    let (sx, sy) = (xx + dx, yy + dy);
                    if sx >= 0 && sy >= 0 && sx < mw && sy < mh {
                        m = m.max(mask.px[(sy * mw + sx) as usize] >> 24);
                    }
                }
                let i = (yy * mw + xx) as usize;
                layer.px[i] = crate::gfx::scale_px(layer.px[i], 255 - m);
            }
        }
        text::icon(&mut layer, true, 15, bx, by, icons::BOLT, th.on_surface);
        fb.blit(&layer, x - pad, cy - bh / 2 - pad, 255);
        return;
    }
    battery_body(fb, x, cy, pct, false, style, low_at, th);
}

#[allow(clippy::too_many_arguments)]
fn battery_body(fb: &mut Surface, x: i32, cy: i32, pct: i32, charging: bool, style: i32, low_at: i32, th: &Theme) {
    let on = th.on_surface;
    let low = pct <= low_at && !charging;
    let (bw, bh) = (BAT_W, BAT_H);
    let body = rect(x, cy - bh / 2, bw, bh);
    let rad = 5.5;
    let fill_col = if charging { 0xFF6DD58C } else if low { th.error } else { on };
    fb.rrect1(body, rad, alpha(on, 90));
    let fw = ((bw as f32) * pct.clamp(0, 100) as f32 / 100.0).round() as i32;
    let old = fb.clip;
    fb.set_clip(rect(body.x, body.y, fw, body.h));
    fb.rrect1(body, rad, fill_col);
    fb.clip = old;
    if !charging {
        fb.rrect(rect(x + bw + 2, cy - 3, 3, 6), [0.0, 1.5, 1.5, 0.0], alpha(on, if pct >= 100 { 255 } else { 90 }));
    }
    if style == 0 {
        let s = pct.to_string();
        let px = if pct >= 100 { 12 } else { 13 };
        let w = text::measure(Face::Numeric, px, &s);
        let (_, _, _, cap) = text::metrics(Face::Numeric, px);
        let tx = body.x + (bw - w) / 2;
        let base = cy + (cap + 1) / 2;
        // dark where the fill is, light where it's empty
        let on_fill = if fill_col == on { th.surface | 0xFF000000 } else { 0xFF101010 };
        fb.set_clip(rect(body.x, body.y, fw, body.h));
        text::draw_base(fb, Face::Numeric, px, tx, base, &s, on_fill, 0);
        fb.clip = old;
        fb.set_clip(rect(body.x + fw, body.y, bw - fw, body.h));
        text::draw_base(fb, Face::Numeric, px, tx, base, &s, on, 0);
        fb.clip = old;
    }
}

// ------------------------------------------------------------------ buttons
/// M3 filled / tonal button with optional leading icon. `morph` 0..1 squares the corners (pressed).
#[allow(clippy::too_many_arguments)]
pub fn button(fb: &mut Surface, r: Rect, label: &str, icon: Option<char>, bg: u32, fg: u32, morph: f32, focused: bool, th: &Theme) {
    let full = r.h as f32 / 2.0;
    let rad = rad_btn(full + (r.h as f32 * 0.28 - full) * morph.clamp(0.0, 1.0)).min(full);
    if focused {
        fb.ring(r.inset(-5), rad + 5.0, 3.0, th.on_surface);
    }
    fb.rrect1(r, rad, bg);
    let tw = if label.is_empty() { 0 } else { text::measure(Face::Label, 17, label) };
    let iw = if icon.is_some() { 24 } else { 0 };
    let gap = if tw > 0 && iw > 0 { 8 } else { 0 };
    let x0 = r.x + (r.w - tw - iw - gap) / 2;
    if let Some(ic) = icon {
        text::icon(fb, true, 24, x0 + 12, r.cy(), ic, fg);
    }
    if tw > 0 {
        let (_, _, _, cap) = text::metrics(Face::Label, 17);
        text::draw_base(fb, Face::Label, 17, x0 + iw + gap, r.cy() + cap / 2, label, fg, 0);
    }
}

/// Width a button needs for its content.
pub fn button_width(label: &str, icon: bool) -> i32 {
    let tw = if label.is_empty() { 0 } else { text::measure(Face::Label, 17, label) };
    tw + if icon { 24 + if tw > 0 { 8 } else { 0 } } else { 0 } + 52
}

/// Square icon button (squircle, morphs to circle when focused).
#[allow(clippy::too_many_arguments)]
pub fn icon_button(fb: &mut Surface, r: Rect, ic: char, filled: bool, bg: u32, fg: u32, focus_t: f32, th: &Theme) {
    let sq = rad_btn(r.w as f32 * 0.3).min(r.w as f32 / 2.0);
    let circ = rad_btn(r.w as f32 / 2.0).min(r.w as f32 / 2.0);
    let rad = sq + (circ - sq) * focus_t;
    if focus_t > 0.01 {
        fb.ring(r.inset(-5), rad + 5.0, 3.0, alpha(th.on_surface, (focus_t * 255.0) as i32));
    }
    fb.rrect1(r, rad, bg);
    text::icon(fb, filled, 26, r.cx(), r.cy(), ic, fg);
}

/// Small assist chip.
pub fn chip(fb: &mut Surface, x: i32, y: i32, ic: char, label: &str, bg: u32, fg: u32) -> i32 {
    let tw = text::measure(Face::Label, 13, label);
    let w = tw + 40;
    let r = rect(x, y, w, 28);
    fb.rrect1(r, rad_btn(9.0), bg);
    text::icon(fb, true, 16, x + 17, y + 14, ic, fg);
    let (_, _, _, cap) = text::metrics(Face::Label, 13);
    text::draw_base(fb, Face::Label, 13, x + 30, y + 14 + cap / 2, label, fg, 0);
    w
}

/// Google-style grouped list background: big outer corners, small inner ones.
pub fn group_radii(index: usize, count: usize, outer: f32, inner: f32) -> [f32; 4] {
    let first = index == 0;
    let last = index + 1 == count;
    let t = if first { outer } else { inner };
    let b = if last { outer } else { inner };
    rads([t, t, b, b])
}

/// M3 Expressive switch.
pub fn switch(fb: &mut Surface, right: i32, cy: i32, on: bool, th: &Theme) {
    let r = rect(right - 52, cy - 16, 52, 32);
    if on {
        fb.rrect1(r, 16.0, th.primary);
        fb.shape((r.x + r.w - 16) as f32, cy as f32, 12.0, Shape::Circle, 0.0, Shape::Circle, 0.0, th.on_primary);
        text::icon(fb, true, 16, r.x + r.w - 16, cy, icons::CHECK, th.primary);
    } else {
        fb.rrect1(r, 16.0, alpha(th.sc_highest, 230));
        fb.ring(r, 16.0, 2.0, th.outline);
        fb.shape((r.x + 16) as f32, cy as f32, 8.0, Shape::Circle, 0.0, Shape::Circle, 0.0, th.outline);
    }
}

/// Radio mark for single-choice lists.
pub fn radio(fb: &mut Surface, cx: i32, cy: i32, on: bool, fg: u32) {
    fb.ring(rect(cx - 11, cy - 11, 22, 22), 11.0, 2.0, if on { fg } else { alpha(fg, 190) });
    if on {
        fb.shape(cx as f32, cy as f32, 5.5, Shape::Circle, 0.0, Shape::Circle, 0.0, fg);
    }
}

/// M3 Expressive slider: thick active track with the icon inside, a thin
/// handle with gaps, and a see-through, less rounded inactive track.
pub fn slider(fb: &mut Surface, r: Rect, frac: f32, ic: char, focused: bool, th: &Theme) {
    let f = frac.clamp(0.0, 1.0);
    let handle_x = r.x + ((r.w - 4) as f32 * f) as i32;
    let rad = r.h as f32 / 2.0;
    let inner = 3.0;
    let outer_inactive = (r.h as f32 * 0.3).min(rad);
    let aw = (handle_x - 6 - r.x).max(0);
    if aw > 0 {
        let ra = rad.min(aw as f32 / 2.0).max(inner);
        fb.rrect(rect(r.x, r.y, aw, r.h), [ra, inner, inner, ra], th.primary);
    }
    let iw = r.x + r.w - (handle_x + 10);
    if iw > 0 {
        fb.rrect(rect(handle_x + 10, r.y, iw, r.h), [inner, outer_inactive, outer_inactive, inner], alpha(th.secondary_container, 140));
        if iw > 20 {
            // stop indicator (M3E)
            fb.shape((r.x + r.w - 10) as f32, r.cy() as f32, 2.5, Shape::Circle, 0.0, Shape::Circle, 0.0, alpha(th.on_secondary_container, 210));
        }
    }
    let hc = if focused { th.on_surface } else { th.primary };
    fb.rrect1(rect(handle_x, r.y - 6, 4, r.h + 12), 2.0, hc);
    let icol = if aw > 40 { th.on_primary } else { th.on_secondary_container };
    text::icon(fb, true, 22, r.x + 24, r.cy(), ic, icol);
}

/// A slider the size of a quick-settings tile (iOS/Android 16 style): the tile
/// fills with the accent up to the value; the icon sits at the start. Vertical
/// ones fill from the bottom.
#[allow(clippy::too_many_arguments)]
pub fn tile_slider(fb: &mut Surface, r: Rect, frac: f32, ic: char, vertical: bool, focused: bool, _rad: f32, th: &Theme) {
    // M3 Expressive slider (Android 16/17 quick settings): a thick active track
    // with its icon, a gap, a tall thin handle, a gap, the inactive track with a
    // stop dot at its end. Vertical ones are a slim pill in the middle of the cell.
    let f = frac.clamp(0.0, 1.0);
    let gap = 6;
    let (hand_w, hand_l) = if focused { (6, 8) } else { (4, 4) };
    let active = th.primary;
    let inactive = alpha(th.secondary_container, if th.dark { 230 } else { 255 });
    let small: f32 = 4.0;
    if vertical {
        let tw = 52.min(r.w);
        let t = rect(r.cx() - tw / 2, r.y + 2, tw, r.h - 4);
        let big = tw as f32 / 2.0;
        if focused {
            fb.ring(t.inset(-6), big + 6.0, 3.0, th.on_surface);
        }
        let span = t.h - hand_w - 2 * gap;
        let hy = t.y + t.h - (span as f32 * f).round() as i32 - gap - hand_w;
        // inactive above, active below; ends keep their full round
        let top = rect(t.x, t.y, t.w, hy - gap - t.y);
        let bot = rect(t.x, hy + hand_w + gap, t.w, t.y + t.h - (hy + hand_w + gap));
        if top.h > 0 {
            fb.rrect(top, [big.min(top.h as f32 / 2.0), big.min(top.h as f32 / 2.0), small.min(top.h as f32 / 2.0), small.min(top.h as f32 / 2.0)], inactive);
            if top.h > 16 && bot.h > 44 {
                fb.rrect1(rect(t.cx() - 3, t.y + 8, 6, 6), 3.0, th.on_secondary_container);
            }
        }
        if bot.h > 0 {
            let rr = big.min(bot.h as f32 / 2.0);
            fb.rrect(bot, [small.min(rr), small.min(rr), rr, rr], active);
        }
        fb.rrect1(rect(t.x - hand_l, hy, t.w + hand_l * 2, hand_w), hand_w as f32 / 2.0, th.primary);
        // the icon sits at the bottom of the active part, or at the top when that's too short
        if bot.h > 44 {
            text::icon(fb, true, 22, t.cx(), t.y + t.h - 24, ic, th.on_primary);
        } else {
            text::icon(fb, true, 22, t.cx(), t.y + 30, ic, th.on_secondary_container);
        }
        return;
    }
    let th_h = (r.h - 8).max(24);
    let t = rect(r.x, r.cy() - th_h / 2, r.w, th_h);
    let big = th_h as f32 / 2.0;
    if focused {
        fb.ring(t.inset(-6), big + 6.0, 3.0, th.on_surface);
    }
    let span = t.w - hand_w - 2 * gap;
    let hx = t.x + gap + (span as f32 * f).round() as i32;
    let left = rect(t.x, t.y, hx - gap - t.x, t.h);
    let right = rect(hx + hand_w + gap, t.y, t.x + t.w - (hx + hand_w + gap), t.h);
    if left.w > 0 {
        let rr = big.min(left.w as f32 / 2.0);
        fb.rrect(left, [rr, small.min(rr), small.min(rr), rr], active);
    }
    if right.w > 0 {
        let rr = big.min(right.w as f32 / 2.0);
        fb.rrect(right, [small.min(rr), rr, rr, small.min(rr)], inactive);
        if right.w > 16 {
            fb.rrect1(rect(t.x + t.w - 15, t.cy() - 3, 6, 6), 3.0, th.on_secondary_container);
        }
    }
    fb.rrect1(rect(hx, t.y - hand_l, hand_w, t.h + hand_l * 2), hand_w as f32 / 2.0, th.primary);
    let on_active = left.w > 50;
    let icx = if on_active { t.x + 24 } else { hx + hand_w + gap + 22 };
    text::icon(fb, true, 22, icx, t.cy(), ic, if on_active { th.on_primary } else { th.on_secondary_container });
}

/// M3 Expressive loading indicator: morphing shapes inside a round container.
pub fn loading(fb: &mut Surface, cx: i32, cy: i32, size: f32, t: f32, animated: bool, th: &Theme) {
    fb.shape(cx as f32, cy as f32, size / 2.0, Shape::Circle, 0.0, Shape::Circle, 0.0, th.primary_container);
    let r = size * 0.32;
    if !animated {
        fb.shape(cx as f32, cy as f32, r, Shape::Cookie9, 0.0, Shape::Cookie9, 0.0, th.on_primary_container);
        return;
    }
    let period = 0.65;
    let idx = (t / period) as usize;
    let p = (t % period) / period;
    let morph = if p < 0.55 { let x = p / 0.55; 1.0 - (1.0 - x).powi(3) } else { 1.0 };
    let k1 = SHAPE_SEQ[idx % SHAPE_SEQ.len()];
    let k2 = SHAPE_SEQ[(idx + 1) % SHAPE_SEQ.len()];
    let rot = t * 2.2 + idx as f32 * 0.9;
    fb.shape(cx as f32, cy as f32, r, k1, morph, k2, rot, th.on_primary_container);
}

/// M3 Expressive wavy ("squiggly") linear progress.
pub fn wavy_progress_c(fb: &mut Surface, r: Rect, frac: f32, phase: f32, amp: f32, col: u32, track: u32) {
    let f = frac.clamp(0.0, 1.0);
    let end = r.x + (r.w as f32 * f) as i32;
    let cy = r.cy() as f32;
    let wl = 28.0;
    let thick = 2.4;
    let col_pm = pm(col);
    let (y_lo, y_hi) = (fb.clip.y, fb.clip.y + fb.clip.h);
    for x in r.x..end.max(r.x) {
        if x < fb.clip.x || x >= fb.clip.x + fb.clip.w {
            continue;
        }
        let yc = cy + amp * ((x as f32 + phase) / wl * std::f32::consts::TAU).sin();
        let y0 = (yc - thick - 1.0) as i32;
        for y in y0..(yc + thick + 2.0) as i32 {
            let d = ((y as f32 + 0.5) - yc).abs();
            let cov = (thick - d + 0.5).clamp(0.0, 1.0);
            if cov <= 0.0 || y < y_lo || y >= y_hi {
                continue;
            }
            let i = (y * fb.w + x) as usize;
            fb.px[i] = over(fb.px[i], scale_px(col_pm, (cov * 255.0) as u32));
        }
    }
    let ts = end + 8;
    if ts < r.x + r.w {
        fb.rrect1(rect(ts, r.cy() - 2, r.x + r.w - ts, 5), 2.5, track);
        fb.rrect1(rect(r.x + r.w - 5, r.cy() - 2, 5, 5), 2.5, col);
    }
}

pub fn wavy_progress(fb: &mut Surface, r: Rect, frac: f32, phase: f32, animated: bool, th: &Theme) {
    wavy_progress_c(fb, r, frac, phase, if animated { 3.0 } else { 0.0 }, th.primary, th.secondary_container);
}

// ------------------------------------------------------------------ hints
pub const HINT_H: i32 = 34;
const BADGE_H: i32 = 22;
const HINT_GAP: i32 = 16;
pub const HINT_RADIUS: f32 = 12.0;

/// What a badge shows: the console prints "M" on the menu button, and the
/// d-pad gets drawn arrows (the UI fonts have no arrow glyphs).
fn badge_label(btn: &str) -> &str {
    match btn {
        "MENU" => "M",
        b => b,
    }
}

fn arrows_of(btn: &str) -> Option<[u8; 2]> {
    match btn {
        "◀▶" => Some([2, 3]),
        "▲▼" => Some([0, 1]),
        _ => None,
    }
}

fn badge_w(btn: &str) -> i32 {
    if arrows_of(btn).is_some() {
        return 36;
    }
    (text::measure(Face::Label, 12, badge_label(btn)) + 12).max(BADGE_H)
}

/// Small solid triangle: 0 up, 1 down, 2 left, 3 right (anti-aliased edges).
pub fn triangle(fb: &mut Surface, cx: f32, cy: f32, s: f32, dir: u8, c: u32) {
    let h = s * 0.5;
    // tip up, corners clockwise in screen space
    let pts = [(0.0f32, -h), (h, h * 0.7), (-h, h * 0.7)];
    let x0 = (cx - h - 2.0).floor() as i32;
    let y0 = (cy - h - 2.0).floor() as i32;
    let n = (s + 4.0).ceil() as i32;
    let ca = (c >> 24) as f32;
    for y in y0..y0 + n {
        for x in x0..x0 + n {
            let (mut u, mut v) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
            match dir {
                1 => v = -v,
                2 => (u, v) = (v, u),
                3 => (u, v) = (v, -u),
                _ => {}
            }
            let mut d = f32::MAX;
            for k in 0..3 {
                let (ax, ay) = pts[k];
                let (bx, by) = pts[(k + 1) % 3];
                let (ex, ey) = (bx - ax, by - ay);
                let l = (ex * ex + ey * ey).sqrt();
                // positive inside (corners go clockwise on screen)
                d = d.min(((u - ax) * ey - (v - ay) * ex) / l * -1.0);
            }
            let a = (d + 0.5).clamp(0.0, 1.0);
            if a > 0.0 {
                fb.fill(rect(x, y, 1, 1), alpha(c, (ca * a) as i32));
            }
        }
    }
}

/// Button badge + label ("Ⓐ Play"). Returns the width used.
static SWAP_AB: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A and B swapped in the launcher: hints name the button that really does it.
pub fn set_swap_ab(on: bool) {
    SWAP_AB.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn button_name(btn: &str) -> &str {
    if !SWAP_AB.load(std::sync::atomic::Ordering::Relaxed) {
        return btn;
    }
    match btn {
        "A" => "B",
        "B" => "A",
        b => b,
    }
}

pub fn hint(fb: &mut Surface, x: i32, cy: i32, btn: &str, label: &str, th: &Theme) -> i32 {
    let btn = button_name(btn);
    let b = rect(x, cy - BADGE_H / 2, badge_w(btn), BADGE_H);
    fb.rrect1(b, rad_btn(8.0), th.on_surface);
    let ink = th.surface | 0xFF000000;
    if let Some([d0, d1]) = arrows_of(btn) {
        let (bx, by) = (b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0);
        triangle(fb, bx - 7.0, by, 9.0, d0, ink);
        triangle(fb, bx + 7.0, by, 9.0, d1, ink);
    } else {
        text::draw_center(fb, Face::Label, 12, b, badge_label(btn), ink);
    }
    let (_, _, _, cap) = text::metrics(Face::Label, 14);
    let w = text::draw_base(fb, Face::Label, 14, b.x + b.w + 7, cy + cap / 2, label, th.on_surface, 0);
    b.w + 7 + w
}

/// Size of a hint bar: the badge sits the same distance from the top, bottom
/// and left edge; the last label gets the same margin on the right.
pub fn hints_bar_width(items: &[(&str, &str)]) -> i32 {
    let pad = (HINT_H - BADGE_H) / 2;
    let content: i32 = items.iter().map(|(b, l)| badge_w(b) + 7 + text::measure(Face::Label, 14, l)).sum::<i32>()
        + (items.len() as i32 - 1).max(0) * HINT_GAP;
    pad + content + pad + 4
}

pub fn hints_content(fb: &mut Surface, r: Rect, items: &[(&str, &str)], th: &Theme) {
    let pad = (HINT_H - BADGE_H) / 2;
    let mut x = r.x + pad;
    for (b, l) in items {
        x += hint(fb, x, r.cy(), b, l, th) + HINT_GAP;
    }
}

// ------------------------------------------------------------------ tiles & icons
/// Placeholder icon for games without artwork: tonal squircle with initial.
pub fn letter_icon(fb: &mut Surface, r: Rect, title: &str, seed: &str, th: &Theme) {
    let h = seed.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    let (bg, fg) = match h % 3 {
        0 => (th.primary_container, th.on_primary_container),
        1 => (th.tertiary_container, th.on_tertiary_container),
        _ => (th.secondary_container, th.on_secondary_container),
    };
    fb.rrect1(r, icon_radius(r.w), bg);
    let px = (r.w as f32 * 0.46) as i32;
    text::draw_center(fb, Face::Display, px, r, &initial(title), fg);
}

pub fn initial(title: &str) -> String {
    title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into())
}

/// Android-style themed icon: the game's initial in theme colors (every icon
/// matches the palette, like themed icons on a Pixel).
/// A game icon in a style (art, tinted: two tones of the theme from its light and
/// dark, mono: greys) cut to a shape (rounded, circle, squircle, cookie, ...).
pub fn styled_icon(img: &Surface, size: i32, style: &str, shape: &str, th: &Theme) -> Surface {
    let mut s = if img.w == size && img.h == size { let mut c = Surface::new(size, size); c.copy_from(img); c } else { img.scaled(size, size) };
    let (dark, light) = (th.primary_container | 0xFF000000, th.on_primary_container | 0xFF000000);
    if style == "tinted" || style == "mono" {
        for p in s.px.iter_mut() {
            let a = *p >> 24;
            if a == 0 {
                continue;
            }
            // un-premultiply for the luma, then the new color premultiplied again
            let f = 255.0 / a as f32;
            let (r, g, b) = (((*p >> 16) & 255) as f32 * f, ((*p >> 8) & 255) as f32 * f, (*p & 255) as f32 * f);
            let l: f32 = ((0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0f32).clamp(0.0, 1.0);
            let c = if style == "tinted" {
                crate::gfx::mix(dark, light, l * l * (3.0 - 2.0 * l))
            } else {
                let v = (l * 255.0) as u32;
                0xFF000000 | v << 16 | v << 8 | v
            };
            *p = crate::gfx::scale_px(c | 0xFF000000, a);
        }
    }
    // the shape as a mask
    let mut m = Surface::new(size, size);
    let (c, rr) = (size as f32 / 2.0, size as f32 / 2.0 - 0.5);
    let k = match shape {
        "circle" => Some(Shape::Circle),
        "squircle" => Some(Shape::Squircle),
        "cookie" => Some(Shape::Cookie9),
        "cookie4" => Some(Shape::Cookie4),
        "clover" => Some(Shape::Clover4),
        "sunny" => Some(Shape::Sunny),
        "flower" => Some(Shape::Flower),
        _ => None,
    };
    match k {
        Some(k) => m.shape(c, c, rr, k, 0.0, k, 0.0, 0xFFFFFFFF),
        None => m.rrect1(rect(0, 0, size, size), icon_radius(size), 0xFFFFFFFF),
    }
    for (p, mk) in s.px.iter_mut().zip(&m.px) {
        *p = crate::gfx::scale_px(*p, mk >> 24);
    }
    s
}

pub fn themed_icon(fb: &mut Surface, r: Rect, title: &str, th: &Theme) {
    fb.rrect1(r, icon_radius(r.w), th.primary_container);
    let px = (r.w as f32 * 0.44) as i32;
    text::draw_center(fb, Face::Display, px, r, &initial(title), th.on_primary_container);
}

/// Tonal squircle with a big Material Symbol (system tiles).
pub fn symbol_tile(fb: &mut Surface, r: Rect, ic: char, bg: u32, fg: u32) {
    fb.rrect1(r, icon_radius(r.w), bg);
    text::icon(fb, true, (r.w as f32 * 0.46) as i32, r.cx(), r.cy(), ic, fg);
}

/// Round icon container (settings rows, quick tiles).
pub fn icon_circle(fb: &mut Surface, cx: i32, cy: i32, d: i32, ic: char, bg: u32, fg: u32) {
    fb.shape(cx as f32, cy as f32, d as f32 / 2.0, Shape::Circle, 0.0, Shape::Circle, 0.0, bg);
    text::icon(fb, true, (d as f32 * 0.55) as i32, cx, cy, ic, fg);
}

/// Right-aligned value; with `arrows` it gets ‹ › chevrons (left/right changes it).
pub fn value(fb: &mut Surface, right: i32, cy: i32, s: &str, fg: u32, arrows: bool) {
    let (_, _, _, cap) = text::metrics(Face::Body, 15);
    if arrows {
        text::icon(fb, true, 20, right - 10, cy, icons::CHEVRON_RIGHT, fg);
        let w = text::draw_right(fb, Face::Body, 15, right - 22, cy + cap / 2, s, fg);
        text::icon(fb, true, 20, right - 22 - w - 12, cy, icons::CHEVRON_LEFT, fg);
    } else {
        text::draw_right(fb, Face::Body, 15, right - 2, cy + cap / 2, s, fg);
    }
}

pub fn scrim(fb: &mut Surface, a: i32) {
    fb.fill(rect(0, 0, fb.w, fb.h), alpha(0xFF000000, a));
}

pub fn lerp_color(a: u32, b: u32, t: f32) -> u32 {
    mix(a, b, t)
}

pub fn r4(r: f32) -> [f32; 4] {
    radii(r)
}

// ------------------------------------------------------------------ logo
/// The LeafyUI leaf: a fat lens with soft round tips, split by a curved midrib
/// into two tones, with a short stem. Drawn from a distance field, so it is
/// crisp at any size. `size` is the height of the whole mark.
pub fn leaf(fb: &mut Surface, cx: f32, cy: f32, size: f32, c_left: u32, c_right: u32) {
    leaf_rot(fb, cx, cy, size, 0.0, c_left, c_right)
}

/// The leaf turned by `rot` radians (the animated wallpaper's falling leaves).
pub fn leaf_rot(fb: &mut Surface, cx: f32, cy: f32, size: f32, rot: f32, c_left: u32, c_right: u32) {
    let (ca, cb) = (pm(c_left), pm(c_right));
    leaf_paint(fb, cx, cy, size, rot, &|left, _| if left { ca } else { cb })
}

/// The leaf in a flag's horizontal stripes (top to bottom of the mark).
pub fn leaf_flag(fb: &mut Surface, cx: f32, cy: f32, size: f32, stripes: &[u32]) {
    let n = stripes.len().max(1) as f32;
    let top = cy - size * 0.5;
    let cols: Vec<u32> = stripes.iter().map(|c| pm(c | 0xFF000000)).collect();
    leaf_paint(fb, cx, cy, size, 0.0, &|_, y| {
        let i = (((y - top) / size) * n).floor().clamp(0.0, n - 1.0) as usize;
        cols[i]
    })
}

/// LeafyUI's mark: theme colors, or the pride flag the user picked.
pub fn logo(fb: &mut Surface, cx: f32, cy: f32, size: f32, th: &Theme) {
    let f = LOGO_FLAG.read().unwrap().clone();
    match crate::palettes::flag(&f) {
        Some(stripes) => leaf_flag(fb, cx, cy, size, stripes),
        None => leaf(fb, cx, cy, size, th.primary, th.tertiary),
    }
}

static LOGO_FLAG: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

pub fn set_logo_flag(id: &str) {
    *LOGO_FLAG.write().unwrap() = id.to_string();
}

/// Paint the leaf's distance field; `color(left_half, pixel_y)` picks the color.
fn leaf_paint(fb: &mut Surface, cx: f32, cy: f32, size: f32, rot: f32, color: &dyn Fn(bool, f32) -> u32) {
    let s = size / 2.7; // leaf units -> px
    let half = (size * 0.6) as i32 + 2;
    let r = rect(cx as i32 - half, cy as i32 - half, half * 2, half * 2);
    let (sin, cos) = (-0.72f32 + rot).sin_cos(); // tip toward the upper right
    // vesica: circles of radius R at (+-d, 0): half height 1, half width ~0.66
    let (rr, d) = (1.152f32, 0.492f32);
    let bb = (rr * rr - d * d).sqrt();
    let round = 0.12;
    let k = 1.0 - round;
    let (x0, y0) = (r.x.max(fb.clip.x), r.y.max(fb.clip.y));
    let (x1, y1) = ((r.x + r.w).min(fb.clip.x + fb.clip.w), (r.y + r.h).min(fb.clip.y + fb.clip.h));
    for y in y0..y1 {
        for x in x0..x1 {
            // to leaf space: axis vertical, tip at +y
            let dx = (x as f32 + 0.5 - cx) / s;
            let dy = -(y as f32 + 0.5 - cy) / s;
            let lx = dx * cos - dy * sin;
            let ly = dx * sin + dy * cos - 0.2;
            let (px, py) = ((lx / k).abs(), (ly / k).abs());
            let vesica = if (py - bb) * d > px * bb { (px * px + (py - bb).powi(2)).sqrt() } else { ((px + d).powi(2) + py * py).sqrt() - rr };
            let body = vesica * k - round;
            // midrib: a gentle curve; a thin gap separates the two halves
            let mid = 0.08 * (1.0 - ly * ly).max(0.0) - 0.02;
            let rib = if ly < 0.78 { (lx - mid).abs() - 0.05 } else { 1.0 };
            let leaf_sd = body.max(-rib);
            // stem from the base, curving slightly
            let sy = ly + 0.92;
            let stem_x = lx + 0.1 * sy * sy;
            let stem_sd = if sy <= 0.05 && sy > -0.5 {
                stem_x.abs() - 0.08
            } else if sy <= -0.5 {
                ((lx + 0.1 * 0.25).powi(2) + (sy + 0.5).powi(2)).sqrt() - 0.08
            } else {
                1.0
            };
            let cov_leaf = (0.5 - leaf_sd * s).clamp(0.0, 1.0);
            let cov_stem = (0.5 - stem_sd * s).clamp(0.0, 1.0) * (1.0 - cov_leaf);
            let i = (y * fb.w + x) as usize;
            if cov_leaf > 0.0 {
                let c = color(lx < mid, y as f32 + 0.5);
                fb.px[i] = over(fb.px[i], scale_px(c, (cov_leaf * 255.0) as u32));
            }
            if cov_stem > 0.0 {
                let c = color(false, y as f32 + 0.5);
                fb.px[i] = over(fb.px[i], scale_px(c, (cov_stem * 255.0) as u32));
            }
        }
    }
}
