//! `leafyui play ROM`: runs a ROM with LeafyUI's own emulator, full screen.
//!
//! The sound card sets the pace: writing a frame's samples blocks until the
//! card has room, so the CPU sleeps between frames instead of spinning. The
//! in-game menu works as for any game (the daemon pauses the process group).
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::audio::{self, Fmt, Pcm};
use crate::display::Display;
use crate::gfx::{mix, rect, Surface};
use crate::input::{Input, Key};
use crate::util::paths;

use super::gb::{btn, ppu, GameBoy};

static QUIT: AtomicBool = AtomicBool::new(false);

extern "C" fn on_term(_: libc::c_int) {
    QUIT.store(true, Ordering::SeqCst);
}

pub fn is_rom(p: &Path) -> bool {
    matches!(p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref(), Some("gb" | "gbc" | "sgb"))
}

pub fn system_name(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("gbc") => "Game Boy Color",
        _ => "Game Boy",
    }
}

fn save_path(rom: &Path) -> PathBuf {
    let stem = rom.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    paths().sys.join("data/saves").join(format!("{stem}.sav"))
}

/// DMG greys taken from the theme's tonal palette (lightest first).
fn theme_shades(th: &crate::theme::Theme) -> [u32; 4] {
    let a = th.primary_fixed;
    let d = th.on_primary_fixed;
    [mix(a, 0xFFFFFFFF, 0.25), mix(a, d, 0.33), mix(a, d, 0.66), d]
}

fn shades(name: &str, th: &crate::theme::Theme) -> [u32; 4] {
    match name {
        "classic" => [0xFF9BBC0F, 0xFF8BAC0F, 0xFF306230, 0xFF0F380F],
        "gray" => [0xFFF4F4F4, 0xFFA8A8A8, 0xFF545454, 0xFF101010],
        _ => theme_shades(th),
    }
}

/// How the picture is drawn: filter, motion blur, DMG colors (from Settings).
pub struct Look {
    filter: u8,
    /// how much of the last picture stays (0..256)
    motion: u32,
    acc: Vec<u32>,
}

impl Look {
    pub fn new(st: &crate::theme::Settings) -> Look {
        let filter = match st.emu_filter.as_str() {
            "lcd" => 1,
            "crt" => 2,
            "smooth" => 3,
            _ => 0,
        };
        let motion = match st.emu_motion.as_str() {
            "light" => 90,
            "medium" => 128,
            "strong" => 168,
            _ => 0,
        };
        Look { filter, motion, acc: Vec::new() }
    }
}

/// 3x into the middle of the screen.
const SCALE: i32 = 3;
fn screen_rect() -> crate::gfx::Rect {
    let (w, h) = (ppu::SW as i32 * SCALE, ppu::SH as i32 * SCALE);
    rect((crate::W - w) / 2, (crate::H - h) / 2, w, h)
}

#[inline(always)]
fn dim(p: u32, m: u32) -> u32 {
    let rb = ((p & 0xFF00FF) * m >> 8) & 0xFF00FF;
    let g = ((p & 0x00FF00) * m >> 8) & 0x00FF00;
    0xFF000000 | rb | g
}

#[inline(always)]
fn avg(a: u32, b: u32) -> u32 {
    (((a & 0xFEFEFE) >> 1) + ((b & 0xFEFEFE) >> 1)) | 0xFF000000
}

/// a to b by t/256, per channel
#[inline(always)]
fn lerp(a: u32, b: u32, t: u32) -> u32 {
    let u = 256 - t;
    let rb = (((a & 0xFF00FF) * u + (b & 0xFF00FF) * t) >> 8) & 0xFF00FF;
    let g = (((a & 0x00FF00) * u + (b & 0x00FF00) * t) >> 8) & 0x00FF00;
    0xFF000000 | rb | g
}

fn blit_frame(fb: &mut Surface, frame: &[u32], look: &mut Look) {
    let r = screen_rect();
    let sw = ppu::SW;
    // motion blur: the screen keeps a bit of the last picture, like the real LCD
    let src: &[u32] = if look.motion > 0 {
        if look.acc.len() != frame.len() {
            look.acc = frame.to_vec();
        }
        for (a, &p) in look.acc.iter_mut().zip(frame) {
            *a = lerp(p, *a, look.motion);
        }
        &look.acc
    } else {
        frame
    };
    let n = sw * SCALE as usize;
    let mut lines = [vec![0u32; n], vec![0u32; n], vec![0u32; n]];
    for y in 0..ppu::SH {
        let row = &src[y * sw..(y + 1) * sw];
        match look.filter {
            // LCD: a fine dark grid between pixels
            1 => {
                for (x, &p) in row.iter().enumerate() {
                    let o = x * 3;
                    let d = dim(p, 200);
                    lines[0][o..o + 2].fill(p);
                    lines[0][o + 2] = d;
                    lines[2][o..o + 3].fill(dim(p, 200));
                    lines[2][o + 2] = dim(p, 160);
                }
                { let (a, b) = lines.split_at_mut(1); b[0].copy_from_slice(&a[0]); }
            }
            // CRT: scanlines, the lit rows a touch soft sideways
            2 => {
                for (x, &p) in row.iter().enumerate() {
                    let o = x * 3;
                    let l = if x > 0 { row[x - 1] } else { p };
                    let rr = if x + 1 < sw { row[x + 1] } else { p };
                    lines[0][o] = avg(p, avg(p, l));
                    lines[0][o + 1] = p;
                    lines[0][o + 2] = avg(p, avg(p, rr));
                    for k in 0..3 {
                        lines[2][o + k] = dim(lines[0][o + k], 110);
                    }
                }
                { let (a, b) = lines.split_at_mut(1); b[0].copy_from_slice(&a[0]); }
            }
            // smooth: edge pixels blended with their neighbours
            3 => {
                let up = if y > 0 { &src[(y - 1) * sw..y * sw] } else { row };
                let dn = if y + 1 < ppu::SH { &src[(y + 1) * sw..(y + 2) * sw] } else { row };
                for (x, &p) in row.iter().enumerate() {
                    let o = x * 3;
                    let l = if x > 0 { row[x - 1] } else { p };
                    let rr = if x + 1 < sw { row[x + 1] } else { p };
                    let mid = [avg(p, avg(p, l)), p, avg(p, avg(p, rr))];
                    for k in 0..3 {
                        lines[1][o + k] = mid[k];
                        lines[0][o + k] = avg(mid[k], avg(mid[k], up[x]));
                        lines[2][o + k] = avg(mid[k], avg(mid[k], dn[x]));
                    }
                }
            }
            _ => {
                for (x, &p) in row.iter().enumerate() {
                    let o = x * 3;
                    lines[0][o..o + 3].fill(p);
                }
                { let (a, b) = lines.split_at_mut(1); b[0].copy_from_slice(&a[0]); }
                { let (a, b) = lines.split_at_mut(2); b[0].copy_from_slice(&a[0]); }
            }
        }
        for k in 0..SCALE as usize {
            let at = (r.y as usize + y * SCALE as usize + k) * fb.w as usize + r.x as usize;
            fb.px[at..at + n].copy_from_slice(&lines[k]);
        }
    }
}

fn backdrop(th: &crate::theme::Theme) -> Surface {
    let mut fb = Surface::new(crate::W, crate::H);
    fb.fill(rect(0, 0, crate::W, crate::H), 0xFF000000 | th.sc_lowest);
    let r = screen_rect();
    fb.rrect1(rect(r.x - 10, r.y - 10, r.w + 20, r.h + 20), 18.0, 0xFF000000 | th.sc_high);
    fb
}

pub fn load(rom: &Path) -> Result<GameBoy, String> {
    let data = std::fs::read(rom).map_err(|e| e.to_string())?;
    let mut gb = GameBoy::new(data)?;
    if let Ok(s) = std::fs::read(save_path(rom)) {
        gb.m.cart.load_save(&s);
    }
    Ok(gb)
}

fn write_save(gb: &mut GameBoy, rom: &Path) {
    if let Some(d) = gb.m.cart.save_data() {
        let p = save_path(rom);
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        if crate::util::write_atomic(&p, &d).is_ok() {
            gb.m.cart.ram_dirty = false;
        }
    }
}

fn buttons(inp: &Input) -> u8 {
    let mut b = 0;
    for (k, v) in [
        (Key::Right, btn::RIGHT),
        (Key::Left, btn::LEFT),
        (Key::Up, btn::UP),
        (Key::Down, btn::DOWN),
        (Key::A, btn::A),
        (Key::B, btn::B),
        (Key::Select, btn::SELECT),
        (Key::Start, btn::START),
    ] {
        if inp.held(k) {
            b |= v;
        }
    }
    b
}

/// Host: `leafyui play ROM --shot OUT.png [FRAMES]` draws one picture and stops.
pub fn cli(args: &[String]) -> i32 {
    let Some(rom) = args.first().map(PathBuf::from) else {
        eprintln!("usage: leafyui play ROM [--shot OUT.png FRAMES]");
        return 2;
    };
    let st = crate::theme::settings();
    let th = crate::theme::current(&st);
    let mut gb = match load(&rom) {
        Ok(g) => g,
        Err(e) => {
            crate::logln!("play {}: {e}", rom.display());
            eprintln!("{e}");
            return 1;
        }
    };
    if !gb.m.cgb {
        gb.m.ppu.shades = shades(&st.emu_palette, &th);
    }
    #[allow(unused_mut)]
    let mut look = Look::new(&st);
    crate::logln!("play {} ({}, {:?})", rom.display(), gb.m.cart.title, gb.m.cart.mbc);
    let mut fb = backdrop(&th);
    if args.get(1).map(|s| s.as_str()) == Some("--shot") {
        let n: usize = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(600);
        if let Some(f) = args.get(4) {
            look.filter = f.parse().unwrap_or(0);
        }
        let t = crate::util::now_ms();
        for _ in 0..n {
            gb.run_frame();
        }
        let ms = (crate::util::now_ms() - t) as f64 / n as f64;
        println!("{n} frames, {ms:.3} ms a frame");
        blit_frame(&mut fb, gb.frame(), &mut look);
        let mut d = Display::open(true);
        d.present(&fb);
        d.screenshot_png(Path::new(args.get(2).map(|s| s.as_str()).unwrap_or("play.png")));
        return 0;
    }
    unsafe {
        libc::signal(libc::SIGTERM, on_term as usize);
        libc::signal(libc::SIGINT, on_term as usize);
        libc::signal(libc::SIGHUP, on_term as usize);
    }
    let mut disp = Display::open(false);
    let mut inp = Input::new(false);
    // ~21 ms of sound in flight: low latency, and the card still wakes us rarely
    let mut pcm = audio::output_card(true).and_then(|c| {
        let rate = match audio::caps(&c) {
            Some((_, lo, hi)) if !(lo..=hi).contains(&48_000) => 44_100,
            _ => 48_000,
        };
        Pcm::open_with(&c, rate, 2, Fmt::S16, 256).map_err(|e| crate::logln!("play: audio {e}")).ok()
    });
    if let Some(p) = &pcm {
        gb.m.apu.rate = p.rate;
    }
    disp.present(&fb);
    let mut bytes: Vec<u8> = Vec::with_capacity(8192);
    let mut last_save = crate::util::now_ms();
    let mut next = std::time::Instant::now();
    let frame_time = std::time::Duration::from_nanos(1_000_000_000 * 70224 / 4_194_304);
    let mut last_frame = crate::util::now_ms();
    while !QUIT.load(Ordering::SeqCst) {
        // back from the in-game menu (the process was stopped): settings may have changed
        let t = crate::util::now_ms();
        if t - last_frame > 300 {
            let st = crate::theme::settings();
            let th = crate::theme::current(&st);
            if !gb.m.cgb {
                gb.m.ppu.shades = shades(&st.emu_palette, &th);
            }
            look = Look::new(&st);
            next = std::time::Instant::now();
        }
        last_frame = t;
        inp.read();
        gb.set_buttons(buttons(&inp));
        // R2 held: fast forward (three frames a picture, no sound)
        let ff = inp.held(Key::R2);
        for _ in 0..if ff { 3 } else { 1 } {
            gb.run_frame();
        }
        blit_frame(&mut fb, gb.frame(), &mut look);
        disp.present(&fb);
        let s = std::mem::take(&mut gb.m.apu.out);
        match pcm.as_mut() {
            Some(p) if !ff => {
                bytes.clear();
                for v in &s {
                    bytes.extend_from_slice(&v.to_le_bytes());
                }
                if p.write(&bytes).is_err() {
                    pcm = None;
                }
            }
            _ => {
                // no sound card (or fast forward): keep time with the clock
                next += if ff { frame_time / 3 } else { frame_time };
                let now = std::time::Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                } else {
                    next = now;
                }
            }
        }
        gb.m.apu.out = s;
        gb.m.apu.out.clear();
        // battery RAM goes to the card a moment after the game stops writing it
        let now = crate::util::now_ms();
        if gb.m.cart.ram_dirty && now - last_save > 3000 {
            write_save(&mut gb, &rom);
            last_save = now;
        }
    }
    write_save(&mut gb, &rom);
    crate::logln!("play: quit, saved");
    0
}

/// A picture of the game for its icon and background: a few seconds in, the
/// frame with the most going on (usually the title screen), 4x, for the
/// installer. None if the ROM can't run.
pub fn thumbnail(rom: &Path, th: &crate::theme::Theme) -> Option<Surface> {
    let data = std::fs::read(rom).ok()?;
    let mut gb = GameBoy::new(data).ok()?;
    if !gb.m.cgb {
        gb.m.ppu.shades = theme_shades(th);
    }
    let mut best: (usize, Vec<u32>) = (0, Vec::new());
    for f in 0..900 {
        gb.run_frame();
        gb.m.apu.out.clear();
        if f >= 120 && f % 30 == 0 {
            let fr = gb.frame();
            // detail: horizontal color changes, plus distinct colors
            let edges = fr.windows(2).filter(|w| w[0] != w[1]).count();
            let mut cols: Vec<u32> = fr.iter().step_by(7).copied().collect();
            cols.sort_unstable();
            cols.dedup();
            let score = edges + cols.len() * 40;
            if score > best.0 {
                best = (score, fr.to_vec());
            }
        }
    }
    if best.1.is_empty() {
        return None;
    }
    let k = 4;
    let mut s = Surface::new(ppu::SW as i32 * k, ppu::SH as i32 * k);
    for y in 0..s.h as usize {
        for x in 0..s.w as usize {
            s.px[y * s.w as usize + x] = best.1[(y / k as usize) * ppu::SW + x / k as usize] | 0xFF000000;
        }
    }
    Some(s)
}
