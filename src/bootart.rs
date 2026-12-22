//! Pictures for the boot partition: the logo U-Boot and the kernel show while
//! the console starts, and the charging screen (battery_0..5, battery_fail) it
//! shows when charging while off. Each is drawn at the size of the console's
//! own picture and written as an 8-bit BMP, the format the console's are in.
use crate::gfx::{rect, Surface};
use crate::icons as ic;
use crate::text::{self, Face};
use crate::theme::Theme;
use crate::widgets as w;

/// The boot logo: the leaf and the name, on black.
pub fn logo(th: &Theme) -> Surface {
    let mut s = Surface::new(300, 230);
    s.clear(0xFF000000);
    w::logo(&mut s, 150.0, 82.0, 120.0, th);
    text::draw_center(&mut s, Face::Display, 40, rect(0, 160, 300, 50), "LeafyUI", 0xFFF2F2F2);
    s
}

/// One charging picture: a battery filled to `level` of 5 with a bolt, or the
/// red "can't charge" one.
pub fn battery(wd: i32, ht: i32, level: Option<i32>, th: &Theme) -> Surface {
    let mut s = Surface::new(wd, ht);
    s.clear(0xFF000000);
    let green = 0xFF6DD58C;
    let red = 0xFFFF6B6B;
    // a pill battery as big as the picture allows, with its nub on the right
    let bw = ((wd as f32 * 0.78) as i32).min((ht as f32 * 1.9) as i32);
    let bh = (bw as f32 / 1.9) as i32;
    let body = rect((wd - bw) / 2 - bw / 30, (ht - bh) / 2, bw, bh);
    let rad = bh as f32 * 0.28;
    let line = (bh as f32 * 0.07).max(2.0);
    let col = if level.is_some() { 0xFFE8E8E8 } else { red };
    s.ring(body, rad, line, col);
    let nub = rect(body.x + body.w + (line * 1.2) as i32, body.y + bh * 3 / 10, (bw / 16).max(3), bh * 4 / 10);
    s.rrect(nub, [0.0, nub.w as f32 * 0.6, nub.w as f32 * 0.6, 0.0], col);
    let inner = body.inset((line * 2.2) as i32);
    match level {
        Some(l) => {
            let l = l.clamp(0, 5);
            let fw = if l == 0 { (inner.w / 14).max(3) } else { inner.w * l / 5 };
            let c = if l == 0 { red } else { green };
            s.rrect1(rect(inner.x, inner.y, fw, inner.h), (rad - line * 2.2).max(2.0), c);
            let px = (bh as f32 * 0.62) as i32;
            text::icon(&mut s, true, px, body.cx(), body.cy(), ic::BOLT, if l >= 3 { 0xFF0B2614 } else { 0xFFFFFFFF });
        }
        None => {
            let px = (bh as f32 * 0.6) as i32;
            text::icon(&mut s, true, px, body.cx(), body.cy(), ic::ERROR, red);
        }
    }
    // the small leaf under it: this is LeafyUI's console
    if ht - (body.y + bh) > 28 {
        w::logo(&mut s, wd as f32 / 2.0, (body.y + bh + (ht - body.y - bh) / 2) as f32, 18.0, th);
    }
    s
}

/// LeafyUI's picture for one file of the boot resources, at that file's size
/// (the logo keeps its own size), as an 8-bit BMP like the console's own.
pub fn picture(name: &str, size: (i32, i32), th: &Theme) -> Option<Vec<u8>> {
    let img = match name {
        "logo.bmp" | "logo_kernel.bmp" => logo(th),
        "battery_fail.bmp" => battery(size.0, size.1, None, th),
        _ => {
            let l = name.strip_prefix("battery_")?.strip_suffix(".bmp")?.parse::<i32>().ok()?;
            battery(size.0, size.1, Some(l), th)
        }
    };
    Some(bmp8(&img))
}

/// 8-bit palette BMP, bottom-up. The palette is the picture's most used colors
/// (5 bits a channel), every pixel mapped to the nearest one.
pub fn bmp8(s: &Surface) -> Vec<u8> {
    use std::collections::HashMap;
    let rgb = |p: u32| [((p >> 16) & 255) as i32, ((p >> 8) & 255) as i32, (p & 255) as i32];
    let key = |c: [i32; 3]| ((c[0] >> 3) << 10 | (c[1] >> 3) << 5 | (c[2] >> 3)) as u16;
    let mut count: HashMap<u16, (u32, [i64; 3])> = HashMap::new();
    for &p in &s.px {
        let c = rgb(p);
        let e = count.entry(key(c)).or_insert((0, [0; 3]));
        e.0 += 1;
        for i in 0..3 {
            e.1[i] += c[i] as i64;
        }
    }
    let mut v: Vec<_> = count.into_iter().collect();
    v.sort_by(|a, b| b.1 .0.cmp(&a.1 .0).then(a.0.cmp(&b.0)));
    v.truncate(256);
    let pal: Vec<[i32; 3]> = v.iter().map(|(_, (n, sum))| [0, 1, 2].map(|i| (sum[i] / *n as i64) as i32)).collect();
    let mut near: HashMap<u16, u8> = HashMap::new();
    let mut idx = |c: [i32; 3]| -> u8 {
        *near.entry(key(c)).or_insert_with(|| {
            let d = |p: &[i32; 3]| (0..3).map(|i| (p[i] - c[i]).pow(2)).sum::<i32>();
            (0..pal.len()).min_by_key(|&i| d(&pal[i])).unwrap_or(0) as u8
        })
    };
    let row = (s.w as usize).div_ceil(4) * 4;
    let data = 54 + 1024;
    let size = data + row * s.h as usize;
    let mut b = Vec::with_capacity(size);
    b.extend_from_slice(b"BM");
    b.extend_from_slice(&(size as u32).to_le_bytes());
    b.extend_from_slice(&[0, 0, 0, 0]);
    b.extend_from_slice(&(data as u32).to_le_bytes());
    b.extend_from_slice(&40u32.to_le_bytes());
    b.extend_from_slice(&s.w.to_le_bytes());
    b.extend_from_slice(&s.h.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&8u16.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    b.extend_from_slice(&((row * s.h as usize) as u32).to_le_bytes());
    b.extend_from_slice(&2835u32.to_le_bytes());
    b.extend_from_slice(&2835u32.to_le_bytes());
    b.extend_from_slice(&256u32.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    for i in 0..256 {
        let c = pal.get(i).copied().unwrap_or([0; 3]);
        b.extend_from_slice(&[c[2] as u8, c[1] as u8, c[0] as u8, 0]);
    }
    for y in (0..s.h).rev() {
        let start = b.len();
        for x in 0..s.w {
            b.push(idx(rgb(s.px[(y * s.w + x) as usize])));
        }
        b.resize(start + row, 0);
    }
    b
}
