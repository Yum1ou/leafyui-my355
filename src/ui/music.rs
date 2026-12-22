//! Music screens: the library (albums, songs, artists), album and artist lists,
//! and Now Playing (colors from the cover, squiggly progress, lyrics with
//! word-by-word animation, visualizers). Nothing here runs unless it is on
//! screen: no frames, no FFT, no lyric layout while hidden or the screen is off.
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use super::{App, Bd, Page, Screen};
use crate::anim::{Anim, Spec};
use crate::audio::DspCfg;
use crate::gfx::{alpha, rect, Rect, Shape, Surface};
use crate::icons as ic;
use crate::input::Key;
use crate::music::{self, Cmd, Library, Lyrics, Player, Scan, Stats, Status};
use crate::text::{self, Face};
use crate::theme::{Settings, Theme};
use crate::util::{now_ms, paths, read_string, write_str};
use crate::widgets as w;
use crate::{hw, H, W};

pub const BANDS: [&str; 5] = ["60 Hz", "230 Hz", "910 Hz", "3.6 kHz", "14 kHz"];

pub fn eq_bands(st: &Settings) -> [f32; 5] {
    if st.m_eq == "custom" {
        let mut b = [0.0f32; 5];
        for (i, v) in st.m_bands.split(',').take(5).enumerate() {
            b[i] = v.trim().parse::<f32>().unwrap_or(0.0) / 10.0;
        }
        b
    } else {
        crate::audio::EQ_PRESETS.iter().find(|p| p.0 == st.m_eq).map(|p| p.1).unwrap_or([0.0; 5])
    }
}

pub fn set_band(st: &mut Settings, i: usize, db: f32) {
    let mut b = eq_bands(st);
    b[i] = (db * 2.0).round() / 2.0;
    st.m_eq = "custom".into();
    st.m_bands = b.iter().map(|v| ((v * 10.0).round() as i32).to_string()).collect::<Vec<_>>().join(",");
}

pub fn dsp_cfg(st: &Settings) -> DspCfg {
    DspCfg { eq: eq_bands(st), width: st.m_width as f32 / 100.0, bitperfect: st.m_bitperfect }
}

fn mmss(s: f64) -> String {
    let s = s.max(0.0) as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

#[derive(Clone, Copy, PartialEq)]
pub enum ListKind {
    Album(usize),
    Artist(usize),
    Liked,
}

const GRID_COLS: usize = 4;
const CELL: i32 = 132;
const CELL_H: i32 = 184;
const ROW_H: i32 = 60;
const TOP: i32 = 150;

impl MusicUi {
    pub fn now_track(&self) -> Option<usize> {
        self.now.track
    }
}

pub struct MusicUi {
    pub player: Player,
    pub lib: Option<Library>,
    scan: Option<Scan>,
    scan_t: u64,
    pub stats: Stats,
    tab: usize,
    tab_sel: [usize; 4],
    pub list: ListKind,
    covers: HashMap<(usize, i32), Option<Rc<Surface>>>,
    covers_t: u64,
    /// play order without shuffle (track ids) and the queue as playing
    base: Vec<usize>,
    order: Vec<usize>,
    pub status: Status,
    pos_at: (f64, u64),
    seen_gen: u64,
    saved_t: u64,
    now: Now,
}

struct Now {
    track: Option<usize>,
    gen: u64,
    art: Option<Rc<Surface>>,
    art_big: Option<Surface>,
    art_ring: Option<Surface>,
    /// the wave visualizer's levels (all, bass, highs), eased between frames
    wave: Vec<f32>,
    bg: Option<Surface>,
    th: Option<Theme>,
    lyrics: Option<Lyrics>,
    lyr: Option<LyricsView>,
    lyrics_view: bool,
    view: Anim,
    phase: f32,
    amp: Anim,
    play_morph: Anim,
    bars: Vec<f32>,
}

const SOFT: Spec = Spec { stiffness: 150.0, damping: 0.82, dur: 0.5 };

impl MusicUi {
    fn new(st: &Settings) -> MusicUi {
        let player = Player::new(dsp_cfg(st), st.m_repeat as u8, st.m_usb);
        MusicUi {
            player,
            lib: None,
            scan: Some(Scan::start()),
            scan_t: now_ms(),
            stats: Stats::load(),
            tab: 0,
            tab_sel: [0; 4],
            list: ListKind::Liked,
            covers: HashMap::new(),
            covers_t: 0,
            base: Vec::new(),
            order: Vec::new(),
            status: Status::default(),
            pos_at: (0.0, 0),
            seen_gen: 0,
            saved_t: 0,
            now: Now {
                track: None,
                gen: 0,
                art: None,
                art_big: None,
                art_ring: None,
                wave: Vec::new(),
                bg: None,
                th: None,
                lyrics: None,
                lyr: None,
                lyrics_view: false,
                view: Anim::new(0.0, crate::anim::SPATIAL, 0.002),
                phase: 0.0,
                amp: Anim::new(0.0, crate::anim::EFFECTS_SLOW, 0.01),
                play_morph: Anim::new(0.0, crate::anim::SPATIAL_FAST, 0.01),
                bars: Vec::new(),
            },
        }
    }

    fn cover(&mut self, album: usize, size: i32) -> Option<Rc<Surface>> {
        let key = self.lib.as_ref()?.albums.get(album)?.key.clone();
        if let Some(c) = self.covers.get(&(album, size)) {
            return c.clone();
        }
        if self.covers.len() > 160 {
            self.covers.clear();
        }
        let s = Surface::load_qoi(&music::cover_path(&key, size)).map(Rc::new);
        // missing ones are retried now and then: the scan makes them in the background
        if s.is_some() || now_ms() - self.covers_t > 1500 {
            self.covers.insert((album, size), s.clone());
        }
        s
    }

    fn current_track(&self) -> Option<usize> {
        let lib = self.lib.as_ref()?;
        let p = self.status.current()?;
        let rel = p.strip_prefix(crate::folders::path(crate::folders::Folder::Music)).ok()?.to_string_lossy().to_string();
        lib.by_rel.get(&rel).copied()
    }

    /// Where the music is now, between status updates from the player.
    fn pos(&self) -> f64 {
        if self.status.playing {
            (self.pos_at.0 + (now_ms().saturating_sub(self.pos_at.1)) as f64 / 1000.0).min(self.status.pos + 0.3)
        } else {
            self.status.pos
        }
    }

    fn play(&mut self, ids: Vec<usize>, start: usize, shuffle: bool) {
        let Some(lib) = self.lib.as_ref() else { return };
        if ids.is_empty() {
            return;
        }
        self.base = ids.clone();
        self.order = if shuffle { music::smart_shuffle(lib, &ids, &self.stats, ids.get(start).copied().filter(|_| start > 0)) } else { ids };
        let index = if shuffle { 0 } else { start };
        let queue = self.order.iter().map(|&i| lib.tracks[i].path()).collect();
        self.player.send(Cmd::Load { queue, index, start: 0.0, play: true });
    }

    fn save_state(&self) {
        let Some(lib) = self.lib.as_ref() else { return };
        if self.order.is_empty() {
            return;
        }
        let mut s = format!("{}\t{:.1}\n", self.status.index, self.status.pos);
        s.push_str(&self.base.iter().map(|&i| lib.tracks[i].rel.clone()).collect::<Vec<_>>().join("\u{1}"));
        s.push('\n');
        s.push_str(&self.order.iter().map(|&i| lib.tracks[i].rel.clone()).collect::<Vec<_>>().join("\u{1}"));
        write_str(&music::data_dir().join("state.txt"), &s);
    }

    fn restore_state(&mut self) {
        let Some(lib) = self.lib.as_ref() else { return };
        if !self.status.queue.is_empty() {
            return;
        }
        let Some(s) = read_string(&music::data_dir().join("state.txt")) else { return };
        let mut lines = s.lines();
        let head = lines.next().unwrap_or("");
        let (idx, pos) = head.split_once('\t').unwrap_or(("0", "0"));
        let ids = |l: Option<&str>| -> Vec<usize> { l.unwrap_or("").split('\u{1}').filter_map(|r| lib.by_rel.get(r).copied()).collect() };
        let base = ids(lines.next());
        let order = ids(lines.next());
        if order.is_empty() {
            return;
        }
        let index = idx.parse::<usize>().unwrap_or(0).min(order.len() - 1);
        let queue = order.iter().map(|&i| lib.tracks[i].path()).collect();
        self.player.send(Cmd::Load { queue, index, start: pos.parse().unwrap_or(0.0), play: false });
        self.base = base;
        self.order = order;
    }

    fn items(&self) -> usize {
        let Some(lib) = self.lib.as_ref() else { return 0 };
        match self.tab {
            0 => lib.albums.len(),
            1 => lib.songs.len(),
            3 => self.liked_ids().len(),
            _ => lib.artists.len(),
        }
    }

    /// Liked songs, in library order (the Favourites tab).
    fn liked_ids(&self) -> Vec<usize> {
        let Some(lib) = self.lib.as_ref() else { return Vec::new() };
        lib.songs.iter().copied().filter(|&i| self.stats.liked.contains(&lib.tracks[i].rel)).collect()
    }

    fn list_ids(&self) -> Vec<usize> {
        let Some(lib) = self.lib.as_ref() else { return Vec::new() };
        match self.list {
            ListKind::Album(a) => lib.albums.get(a).map(|a| a.tracks.clone()).unwrap_or_default(),
            ListKind::Artist(a) => lib.artists.get(a).map(|a| a.1.clone()).unwrap_or_default(),
            ListKind::Liked => lib.songs.iter().copied().filter(|&i| self.stats.liked.contains(&lib.tracks[i].rel)).collect(),
        }
    }
}

// ------------------------------------------------------------------ lyrics view
struct LWord {
    x0: i32,
    x1: i32,
    t: f32,
    end: f32,
}

struct LRow {
    surf: Surface,
    blur: Surface,
    glow: Option<Surface>,
    y: i32,
    x: i32,
    words: Vec<LWord>,
}

struct LLine {
    rows: Vec<LRow>,
    built: bool,
    h: i32,
    t: f32,
    end: f32,
    timed: bool,
    y: Anim,
    focus: Anim,
    target: f32,
    due: u64,
}

struct LyricsView {
    lines: Vec<LLine>,
    plain: bool,
    active: isize,
    /// interlude: dots shown after line `active` (or before the first line)
    gap: Option<(isize, f32, f32)>,
    dots_y: Anim,
    dots_a: Anim,
    scroll: Anim,
    color: u32,
    glow_c: u32,
    /// whole view opacity (cover ↔ lyrics transition)
    fade: f32,
}

const L_FACE: Face = Face::Headline;
const L_PX: i32 = 25;
const L_LH: i32 = 33;
const L_GAP: i32 = 16;
const L_PAD: i32 = 10;
const DOTS_H: i32 = 34;
const LYR: Rect = Rect { x: 40, y: 108, w: 560, h: 262 };

impl LyricsView {
    fn new(l: &Lyrics, th: &Theme) -> LyricsView {
        let mk = |t: f32, end: f32, timed: bool| LLine {
            rows: Vec::new(),
            built: false,
            h: L_LH,
            t,
            end,
            timed,
            y: Anim::new(LYR.y as f32 + 400.0, SOFT, 0.3),
            focus: Anim::new(0.0, crate::anim::EFFECTS_SLOW, 0.004),
            target: 0.0,
            due: 0,
        };
        let (lines, plain) = match l {
            Lyrics::Synced(v) => (v.iter().map(|x| mk(x.t, x.end, !x.words.is_empty())).collect(), false),
            Lyrics::Plain(v) => (v.iter().map(|_| mk(0.0, 0.0, false)).collect(), true),
        };
        LyricsView {
            lines,
            plain,
            active: -1,
            gap: None,
            dots_y: Anim::new(LYR.y as f32, SOFT, 0.3),
            dots_a: Anim::new(0.0, crate::anim::EFFECTS_SLOW, 0.01),
            scroll: Anim::new(0.0, SOFT, 0.3),
            color: th.on_surface,
            fade: 1.0,
            glow_c: crate::widgets::lerp_color(th.primary_fixed, 0xFFFFFFFF, 0.35),
        }
    }

    /// Lay out and pre-render one line (rows, blurred copy, glow) on first use.
    fn build(&mut self, i: usize, l: &Lyrics) {
        if self.lines[i].built {
            return;
        }
        let (face, px, lh) = if self.plain { (Face::Title, 19, 27) } else { (L_FACE, L_PX, L_LH) };
        // units: timed words, or the line's words lighting together
        let units: Vec<(String, f32, f32)> = match l {
            Lyrics::Synced(v) => {
                let x = &v[i];
                if x.words.is_empty() {
                    x.text.split_whitespace().map(|s| (format!("{s} "), x.t, x.t)).collect()
                } else {
                    x.words.iter().map(|w| (w.text.clone(), w.t, w.end)).collect()
                }
            }
            Lyrics::Plain(v) => v[i].split_whitespace().map(|s| (format!("{s} "), 0.0, 0.0)).collect(),
        };
        let mut rows: Vec<(Vec<(String, f32, f32, i32)>, i32)> = vec![(Vec::new(), 0)];
        for (txt, t, e) in units {
            let wd = text::measure(face, px, &txt);
            let wd_trim = text::measure(face, px, txt.trim_end());
            let (cur, x) = rows.last_mut().unwrap();
            let breakable = txt.starts_with(' ') || cur.last().is_some_and(|u| u.0.ends_with(' '));
            if *x + wd_trim > LYR.w && !cur.is_empty() && breakable {
                rows.push((Vec::new(), 0));
            }
            let (cur, x) = rows.last_mut().unwrap();
            let txt = if cur.is_empty() { txt.trim_start().to_string() } else { txt };
            let wd = if cur.is_empty() { text::measure(face, px, &txt) } else { wd };
            cur.push((txt, t, e, *x));
            *x += wd;
        }
        let (asc, _, _, _) = text::metrics(face, px);
        let long_word = |t: f32, e: f32| e - t >= 0.9;
        let mut out = Vec::new();
        for (ri, (units, wsum)) in rows.into_iter().enumerate() {
            let rw = wsum.max(1) + L_PAD * 2;
            let mut s = Surface::new(rw, lh + L_PAD * 2);
            let mut words = Vec::new();
            let mut any_long = false;
            for (txt, t, e, x) in &units {
                text::draw_base(&mut s, face, px, L_PAD + x, L_PAD + asc, txt, self.color, 0);
                let x1 = x + text::measure(face, px, txt.trim_end());
                words.push(LWord { x0: *x, x1, t: *t, end: *e });
                any_long |= !self.plain && long_word(*t, *e);
            }
            let blur = s.blur_alpha(7);
            let glow = any_long.then(|| {
                let mut g = Surface::new(rw, lh + L_PAD * 2);
                for (txt, _, _, x) in &units {
                    text::draw_base(&mut g, face, px, L_PAD + x, L_PAD + asc, txt, self.glow_c, 0);
                }
                g.blur_alpha(10)
            });
            out.push(LRow { surf: s, blur, glow, y: ri as i32 * lh, x: 0, words });
        }
        let line = &mut self.lines[i];
        line.h = out.len() as i32 * lh;
        line.rows = out;
        line.built = true;
    }

    /// Choose the active line and give every line its place; the springs start
    /// one after another, so the text moves like a wave.
    fn update(&mut self, pos: f32, l: &Lyrics) {
        let now = now_ms();
        if self.plain {
            return;
        }
        let lead = pos + 0.06;
        let active = self.lines.iter().rposition(|x| x.t <= lead).map(|i| i as isize).unwrap_or(-1);
        // interlude: a pause of 3.5 s or more between lines, or before the first
        let gap = {
            let (prev_end, next_t) = match active {
                -1 => (0.0, self.lines.first().map(|x| x.t).unwrap_or(0.0)),
                a => (self.lines[a as usize].end, self.lines.get(a as usize + 1).map(|x| x.t).unwrap_or(f32::MAX)),
            };
            (next_t < f32::MAX && next_t - prev_end >= 3.5 && pos > prev_end + 0.25 && pos < next_t - 0.15).then_some((active, prev_end, next_t))
        };
        let changed = active != self.active || gap.map(|g| g.0) != self.gap.map(|g| g.0) || gap.is_some() != self.gap.is_some();
        self.gap = gap;
        self.dots_a.to(if gap.is_some() { 1.0 } else { 0.0 });
        if !changed && self.lines.iter().all(|x| x.due == 0) {
            return;
        }
        if changed {
            self.active = active;
            for (i, x) in self.lines.iter_mut().enumerate() {
                x.focus.to(if i as isize == active && gap.is_none() { 1.0 } else { 0.0 });
            }
        }
        // heights (only lines near the view need real ones)
        let a = active.max(0) as usize;
        let lo = a.saturating_sub(5);
        let hi = (a + 7).min(self.lines.len());
        for i in lo..hi {
            self.build(i, l);
        }
        let anchor = LYR.y as f32 + LYR.h as f32 * 0.30;
        let dots = gap.is_some();
        // the focus element sits at the anchor: the active line, or the dots
        let mut ys = vec![0.0f32; self.lines.len()];
        let focus_line: isize = if dots { active + 1 } else { active.max(0) };
        let mut y = anchor + if dots { DOTS_H as f32 + L_GAP as f32 } else { 0.0 };
        if active < 0 && !dots {
            y = anchor;
        }
        for i in focus_line.max(0) as usize..self.lines.len() {
            ys[i] = y;
            y += (self.lines[i].h + L_GAP) as f32;
        }
        let mut y = anchor;
        for i in (0..focus_line.max(0) as usize).rev() {
            y -= (self.lines[i].h + L_GAP) as f32;
            ys[i] = y;
        }
        if changed {
            self.dots_y.to(anchor);
            let focus = focus_line.max(0) as f32;
            for (i, x) in self.lines.iter_mut().enumerate() {
                x.target = ys[i];
                let d = (i as f32 - focus).abs().min(9.0);
                x.due = now + (d * 34.0) as u64;
                if x.y.v > LYR.y as f32 + 380.0 || x.y.v < LYR.y as f32 - 380.0 {
                    x.y.snap(ys[i] + (i as f32 - focus) * 6.0);
                }
            }
        }
        for x in self.lines.iter_mut() {
            if x.due != 0 && now >= x.due {
                x.due = 0;
                x.y.to(x.target);
            }
        }
    }

    fn step(&mut self, dt: f32) -> bool {
        let mut a = self.dots_y.step(dt) | self.dots_a.step(dt) | self.scroll.step(dt);
        for x in self.lines.iter_mut() {
            a |= x.y.step(dt);
            a |= x.focus.step(dt);
            a |= x.due != 0;
        }
        a
    }

    fn draw(&mut self, fb: &mut Surface, pos: f32, l: &Lyrics, playing: bool, bg: Option<&Surface>) {
        fb.set_clip(LYR);
        let pos_f = pos;
        let g = self.fade.clamp(0.0, 1.0);
        if self.plain {
            // whole text, drifting with the song
            let mut total = 0;
            for i in 0..self.lines.len() {
                self.build(i, l);
                total += self.lines[i].h.max(14) + 6;
            }
            let frac = 0.0f32;
            let _ = frac;
            let mut y = LYR.y - self.scroll.v as i32;
            for x in &self.lines {
                for r in &x.rows {
                    if y + r.y + r.surf.h > LYR.y && y + r.y < LYR.y + LYR.h {
                        fb.blit(&r.surf, LYR.x - L_PAD, y + r.y - L_PAD, (200.0 * g) as i32);
                    }
                }
                y += x.h.max(14) + 6;
            }
            let _ = total;
        } else {
            let focus = if self.gap.is_some() { self.active + 1 } else { self.active.max(0) };
            for i in 0..self.lines.len() {
                let y = self.lines[i].y.v;
                if y > (LYR.y + LYR.h + 40) as f32 || y + (self.lines[i].h as f32) < (LYR.y - 60) as f32 {
                    continue;
                }
                self.build(i, l);
                let x = &self.lines[i];
                let f = x.focus.v.clamp(0.0, 1.0);
                let dist = (i as isize - focus).unsigned_abs() as f32;
                let past = (i as isize) < focus;
                // depth: the farther from the sung line, the softer and dimmer
                let base = (if past { 92.0 } else { 118.0 } - dist * 14.0).max(34.0);
                let soft = ((dist - 0.6) / 2.2).clamp(0.0, 1.0) * (1.0 - f);
                for r in &x.rows {
                    let ry = y as i32 + r.y - L_PAD;
                    let rx = LYR.x + r.x - L_PAD;
                    let src = rect(0, 0, r.surf.w, r.surf.h);
                    if f < 0.02 || !x.timed {
                        let a = (base + (255.0 - base) * f) * g;
                        if soft > 0.02 {
                            fb.blit_part(&r.blur, src, rx, ry, (a * soft) as i32, None);
                        }
                        fb.blit_part(&r.surf, src, rx, ry, (a * (1.0 - soft)) as i32, None);
                        continue;
                    }
                    // the sung line, word by word: dim underneath, a soft-edged
                    // light sweeping over each word, sung words lifted a little
                    for wd in &r.words {
                        let dur = (wd.end - wd.t).max(0.05);
                        // the light runs a hair ahead of the voice, so it never looks late
                        let p = ((pos_f + 0.04 - wd.t) / dur).clamp(0.0, 1.0);
                        // the word rises with a small overshoot and settles (3 px, then 2)
                        let lift_p = ((pos_f - wd.t) / 0.45).clamp(0.0, 1.0);
                        let lift = (2.0 * (1.0 - (1.0 - lift_p).powi(3)) + 1.6 * (std::f32::consts::PI * lift_p).sin() * (1.0 - lift_p * 0.5)) * f;
                        let lift = lift.round();
                        let wsrc = rect(wd.x0 + L_PAD - 2, 0, wd.x1 - wd.x0 + 6, r.surf.h);
                        let dx = rx + wd.x0 + L_PAD - 2;
                        let dy = ry - lift as i32;
                        let dim = (base + (110.0 - base).max(0.0) * f) * g;
                        fb.blit_part(&r.surf, wsrc, dx, dy, dim as i32, None);
                        if p > 0.0 {
                            if let Some(gs) = &r.glow {
                                if dur >= 0.9 && p < 1.0 {
                                    let gl = (std::f32::consts::PI * p).sin() * 0.85 * f;
                                    let gsrc = rect(wd.x0, 0, wd.x1 - wd.x0 + L_PAD * 2, gs.h);
                                    fb.blit_part(gs, gsrc, rx + wd.x0, dy, (gl * 255.0 * g) as i32, None);
                                }
                            }
                            let edge = (LYR.x + r.x + wd.x0) as f32 + (wd.x1 - wd.x0 + 2) as f32 * p;
                            // a wider, softer edge on long words: light, not a wipe
                            let feather = if p >= 1.0 { 1.0 } else { ((wd.x1 - wd.x0) as f32 * 0.35).clamp(12.0, 30.0) };
                            fb.blit_part(&r.surf, wsrc, dx, dy, (255.0 * f * g) as i32, Some((edge + if p >= 1.0 { 20.0 } else { 0.0 }, feather)));
                        }
                    }
                }
            }
            // interlude: three dots breathing, filling as the pause passes
            if self.dots_a.v > 0.01 {
                let (prog, left) = match self.gap {
                    Some((_, a, b)) => (((pos_f - a) / (b - a)).clamp(0.0, 1.0), b - pos_f),
                    None => (1.0, 0.0),
                };
                let t = now_ms() as f32 / 1000.0;
                let breathe = 1.0 + 0.14 * (t * std::f32::consts::TAU / 1.9).sin() * if playing { 1.0 } else { 0.0 };
                let exit = (left / 0.35).clamp(0.0, 1.0);
                let cy = self.dots_y.v + DOTS_H as f32 * 0.5;
                for k in 0..3 {
                    let fill = ((prog * 3.0 - k as f32).clamp(0.0, 1.0) * 0.75 + 0.25) * self.dots_a.v;
                    let r = 6.5 * breathe * exit.max(0.0001) * self.dots_a.v.max(0.3);
                    fb.shape(LYR.x as f32 + 8.0 + k as f32 * 24.0, cy, r, Shape::Circle, 0.0, Shape::Circle, 0.0, alpha(self.color, (fill * 255.0 * g) as i32));
                }
            }
        }
        fb.reset_clip();
        if let Some(bg) = bg {
            fb.fade_edges(bg, LYR, 26);
        }
    }
}

// ------------------------------------------------------------------ app side
impl App {
    fn mu(&mut self) -> &mut MusicUi {
        if self.music.is_none() {
            self.music = Some(Box::new(MusicUi::new(&self.st)));
        }
        self.music.as_mut().unwrap()
    }

    pub(super) fn open_music(&mut self) {
        let m = self.mu();
        // new files show up: a quiet rescan (the index makes it cheap)
        if m.scan.is_none() && now_ms() - m.scan_t > 30_000 {
            m.scan = Some(Scan::start());
            m.scan_t = now_ms();
        }
        hw::play("select");
        self.push(Screen::Music);
    }

    /// Screen off: keep stats and the saved place current, draw nothing.
    pub fn music_idle(&mut self) {
        if self.music.is_some() {
            self.music_step(0.0);
            self.dirty = false;
        }
    }

    /// Leaving the launcher (a game starts, power off): the music ends with it.
    pub fn stop_music(&mut self) {
        if let Some(mut m) = self.music.take() {
            m.save_state();
            m.player.send(Cmd::Stop);
            m.player.join();
        }
        let _ = std::fs::remove_file(crate::util::paths().tmp.join("music"));
    }

    pub(super) fn music_playing(&self) -> bool {
        self.music.as_ref().is_some_and(|m| m.status.playing)
    }

    pub(super) fn music_settings(&mut self, old: &Settings) {
        let st = self.st.clone();
        let Some(m) = self.music.as_mut() else { return };
        if dsp_cfg(&st) != dsp_cfg(old) {
            m.player.send(Cmd::Dsp(dsp_cfg(&st)));
        }
        if st.m_repeat != old.m_repeat {
            m.player.send(Cmd::Repeat(st.m_repeat as u8));
        }
        if st.m_usb != old.m_usb {
            m.player.send(Cmd::Usb(st.m_usb));
        }
    }

    /// Status from the player, plus the Now Playing animations when visible.
    pub(super) fn music_step(&mut self, dt: f32) -> bool {
        let visible_player = self.screen() == Screen::Player && !self.screen_off && self.overlay == super::Overlay::None;
        let on_library = matches!(self.screen(), Screen::Music | Screen::MusicList);
        let vis = self.st.m_vis.clone();
        let Some(m) = self.music.as_mut() else { return false };
        let mut scanning = false;
        if let Some(scan) = &m.scan {
            if let Some(lib) = scan.poll() {
                m.scan = None;
                m.covers.clear();
                match m.lib.take() {
                    // a rescan: the queue and the open list follow the files
                    Some(old) => {
                        let map = |v: &[usize]| v.iter().filter_map(|&i| lib.by_rel.get(&old.tracks[i].rel).copied()).collect::<Vec<_>>();
                        m.base = map(&m.base);
                        m.order = map(&m.order);
                        m.list = match m.list {
                            ListKind::Album(a) => old.albums.get(a).and_then(|x| lib.albums.iter().position(|y| y.key == x.key)).map(ListKind::Album).unwrap_or(ListKind::Liked),
                            ListKind::Artist(a) => old.artists.get(a).and_then(|x| lib.artists.iter().position(|y| y.0 == x.0)).map(ListKind::Artist).unwrap_or(ListKind::Liked),
                            ListKind::Liked => ListKind::Liked,
                        };
                        m.lib = Some(lib);
                    }
                    None => {
                        m.lib = Some(lib);
                        m.restore_state();
                    }
                }
                self.dirty = true;
            } else if on_library && m.lib.is_none() {
                scanning = true; // spinner and progress
                self.dirty = true;
            }
        }
        let st = m.player.status();
        if (st.pos - m.status.pos).abs() > 0.0001 || st.playing != m.status.playing {
            m.pos_at = (st.pos, now_ms());
        }
        let changed_track = st.track_gen != m.seen_gen;
        let changed = changed_track || st.playing != m.status.playing || st.index != m.status.index || st.error != m.status.error || st.out_rate != m.status.out_rate || st.bitperfect != m.status.bitperfect;
        m.status = st;
        if changed_track {
            m.seen_gen = m.status.track_gen;
            if let (Some(t), true) = (m.current_track(), m.status.playing) {
                if let Some(lib) = m.lib.as_ref() {
                    let rel = lib.tracks[t].rel.clone();
                    m.stats.played(&rel);
                    m.stats.save();
                }
            }
        }
        if changed {
            if let Some(e) = m.status.error.clone() {
                self.toast(e);
            }
            self.dirty = true;
            let m = self.music.as_mut().unwrap();
            m.save_state();
            m.saved_t = now_ms();
        }
        let m = self.music.as_mut().unwrap();
        if m.status.playing && now_ms() - m.saved_t > 15_000 {
            m.save_state();
            m.saved_t = now_ms();
        }
        // the visualizer's samples only while someone can see them
        let want = visible_player && m.status.playing && !vis.is_empty() && !m.now.lyrics_view;
        m.player.scope.want.store(want, std::sync::atomic::Ordering::Relaxed);
        if !visible_player {
            return scanning;
        }
        let (pos, dur) = (m.pos() as f32, m.status.dur as f32);
        let n = &mut m.now;
        let mut a = n.view.step(dt) | n.amp.step(dt) | n.play_morph.step(dt);
        n.amp.to(if m.status.playing { 1.0 } else { 0.0 });
        n.play_morph.to(if m.status.playing { 1.0 } else { 0.0 });
        if m.status.playing || n.amp.v > 0.01 {
            n.phase += dt * 36.0;
            a = true;
        }
        if n.lyrics_view || n.view.v > 0.01 {
            if let (Some(lyr), Some(l)) = (n.lyr.as_mut(), n.lyrics.as_ref()) {
                if lyr.active == -2 {
                    // shown again: everything flows in from below
                    lyr.active = -3;
                    for x in lyr.lines.iter_mut() {
                        x.y.snap(LYR.y as f32 + 400.0);
                    }
                }
                lyr.update(pos, l);
                if lyr.plain {
                    let frac = if dur > 0.0 { pos / dur } else { 0.0 };
                    let total: i32 = lyr.lines.iter().map(|x| x.h.max(14) + 6).sum();
                    lyr.scroll.to((frac * (total - LYR.h + 40).max(0) as f32).max(0.0));
                }
                a |= lyr.step(dt);
            }
        }
        a
    }

    /// Frames for Now Playing: 30 fps while music moves, 60 during transitions.
    pub(super) fn music_frame_ms(&self) -> Option<u64> {
        let m = self.music.as_ref()?;
        if self.screen() != Screen::Player || self.screen_off {
            return None;
        }
        let n = &m.now;
        let fast = n.view.active() || n.play_morph.active() || n.lyr.as_ref().is_some_and(|l| l.lines.iter().any(|x| x.y.active() || x.due != 0));
        Some(if fast { 16 } else { 33 })
    }

    // ------------------------------------------------------------------ keys
    pub(super) fn key_music(&mut self, k: Key) {
        let Some(m) = self.music.as_mut() else { return };
        if m.lib.is_none() {
            if k == Key::B {
                self.pop();
            }
            return;
        }
        let n = m.items();
        let sel = self.nav().sel.min(n.saturating_sub(1));
        let m = self.music.as_mut().unwrap();
        let cols = if m.tab == 0 { GRID_COLS } else { 1 };
        let mut ns = sel as i32;
        match k {
            Key::B => return self.pop(),
            Key::L1 | Key::R1 => {
                m.tab_sel[m.tab] = sel;
                const ORDER: [usize; 4] = [0, 1, 3, 2];
                let pos = ORDER.iter().position(|&t| t == m.tab).unwrap_or(0);
                m.tab = ORDER[if k == Key::L1 { (pos + 3) % 4 } else { (pos + 1) % 4 }];
                let s = m.tab_sel[m.tab];
                hw::play("nav");
                let nav = self.nav();
                nav.sel = s;
                nav.scroll.snap(0.0);
                self.sel_morph.snap(0.0);
                self.sel_morph.to(1.0);
                return;
            }
            Key::Left if cols > 1 => ns -= 1,
            Key::Right if cols > 1 => ns += 1,
            Key::Up => ns -= cols as i32,
            Key::Down => ns += cols as i32,
            Key::Start => {
                if !m.status.queue.is_empty() {
                    hw::play("select");
                    self.push(Screen::Player);
                }
                return;
            }
            Key::Y => {
                // smart shuffle of everything
                let ids = m.lib.as_ref().unwrap().songs.clone();
                m.play(ids, 0, true);
                hw::play("select");
                self.push(Screen::Player);
                return;
            }
            Key::A if n > 0 => {
                hw::play("select");
                match m.tab {
                    0 => {
                        m.list = ListKind::Album(sel);
                        self.push(Screen::MusicList);
                    }
                    1 => {
                        let ids = m.lib.as_ref().unwrap().songs.clone();
                        m.play(ids, sel, false);
                        self.push(Screen::Player);
                    }
                    3 => {
                        let ids = m.liked_ids();
                        m.play(ids, sel, false);
                        self.push(Screen::Player);
                    }
                    _ => {
                        m.list = ListKind::Artist(sel);
                        self.push(Screen::MusicList);
                    }
                }
                return;
            }
            Key::X if m.tab == 1 => {
                m.list = ListKind::Liked;
                hw::play("select");
                self.push(Screen::MusicList);
                return;
            }
            _ => return,
        }
        let ns = ns.min(n as i32 - 1).max(0) as usize;
        if ns != sel {
            self.nav().sel = ns;
            hw::play("nav");
            self.sel_morph.snap(0.0);
            self.sel_morph.to(1.0);
        }
    }

    pub(super) fn key_mlist(&mut self, k: Key) {
        let Some(m) = self.music.as_mut() else { return };
        let ids = m.list_ids();
        let n = ids.len();
        let sel = self.nav().sel.min(n.saturating_sub(1));
        let m = self.music.as_mut().unwrap();
        let mut ns = sel as i32;
        match k {
            Key::B => return self.pop(),
            Key::Up => ns -= 1,
            Key::Down => ns += 1,
            Key::L1 => ns -= 6,
            Key::R1 => ns += 6,
            Key::A if n > 0 => {
                m.play(ids, sel, false);
                hw::play("select");
                return self.push(Screen::Player);
            }
            Key::Y if n > 0 => {
                m.play(ids, 0, true);
                hw::play("select");
                return self.push(Screen::Player);
            }
            Key::X if n > 0 => {
                let rel = m.lib.as_ref().unwrap().tracks[ids[sel]].rel.clone();
                let on = !m.stats.liked.remove(&rel);
                if on {
                    m.stats.liked.insert(rel);
                }
                m.stats.save();
                hw::play("select");
                self.toast(if on { t!("music.liked").to_string() } else { t!("music.unliked").to_string() });
                return;
            }
            Key::Start => {
                if !m.status.queue.is_empty() {
                    self.push(Screen::Player);
                }
                return;
            }
            _ => return,
        }
        let ns = ns.min(n as i32 - 1).max(0) as usize;
        if ns != sel {
            self.nav().sel = ns;
            hw::play("nav");
            self.sel_morph.snap(0.0);
            self.sel_morph.to(1.0);
        }
    }

    /// Keys while the screen is off (lid closed, music on): L1/R1 change songs,
    /// L2/R2 pause. Nothing is drawn; the daemon handles volume and power.
    pub(super) fn music_remote(&mut self, k: Key) {
        let Some(m) = self.music.as_mut() else { return };
        match k {
            Key::L1 => m.player.send(Cmd::Prev),
            Key::R1 => m.player.send(Cmd::Next),
            Key::L2 | Key::R2 => m.player.send(Cmd::Toggle),
            _ => {}
        }
    }

    pub(super) fn key_player(&mut self, k: Key) {
        let Some(m) = self.music.as_mut() else { return };
        let pos = m.pos();
        match k {
            Key::B => return self.pop(),
            Key::A => m.player.send(Cmd::Toggle),
            Key::L1 => m.player.send(Cmd::Prev),
            Key::R1 => m.player.send(Cmd::Next),
            Key::Left => m.player.send(Cmd::Seek((pos - 10.0).max(0.0))),
            Key::Right => m.player.send(Cmd::Seek(pos + 10.0)),
            Key::Y | Key::Up | Key::Down => {
                if m.now.lyrics.is_some() {
                    m.now.lyrics_view = !m.now.lyrics_view;
                    m.now.view.to(if m.now.lyrics_view { 1.0 } else { 0.0 });
                    if let Some(l) = m.now.lyr.as_mut() {
                        l.active = -2; // re-place everything when shown again
                    }
                    hw::play("nav");
                } else {
                    self.toast(t!("music.no_lyrics").to_string());
                }
                return;
            }
            Key::X => {
                if let Some(t) = m.current_track() {
                    let rel = m.lib.as_ref().unwrap().tracks[t].rel.clone();
                    let on = !m.stats.liked.remove(&rel);
                    if on {
                        m.stats.liked.insert(rel);
                    }
                    m.stats.save();
                    hw::play("select");
                }
                self.dirty = true;
                return;
            }
            Key::L2 => {
                // shuffle on/off keeps the current song playing
                let on = !self.st.m_shuffle;
                self.set_settings(|s| s.m_shuffle = on);
                let m = self.music.as_mut().unwrap();
                if let (Some(lib), Some(cur)) = (m.lib.as_ref(), m.current_track()) {
                    let order = if on { music::smart_shuffle(lib, &m.base, &m.stats, Some(cur)) } else { m.base.clone() };
                    let index = order.iter().position(|&i| i == cur).unwrap_or(0);
                    let queue = order.iter().map(|&i| lib.tracks[i].path()).collect();
                    m.order = order;
                    let (pos, play) = (m.pos(), m.status.playing);
                    m.player.send(Cmd::Load { queue, index, start: pos, play });
                }
                self.toast(if on { t!("music.shuffle_on").to_string() } else { t!("music.shuffle_off").to_string() });
                return;
            }
            Key::R2 => {
                let r = (self.st.m_repeat + 1) % 3;
                self.set_settings(|s| s.m_repeat = r);
                self.toast(t!(["music.repeat_off", "music.repeat_all", "music.repeat_one"][r as usize]).to_string());
                return;
            }
            Key::Start => {
                hw::play("select");
                return self.push(Screen::Page(Page::Music));
            }
            _ => return,
        }
        hw::play("nav");
    }

    // ------------------------------------------------------------------ drawing: library
    fn cover_or_letter(&mut self, fb: &mut Surface, album: usize, r: Rect, size: i32, rad: f32) {
        let th = self.th.clone();
        let (title, art) = {
            let m = self.music.as_mut().unwrap();
            let title = m.lib.as_ref().and_then(|l| l.albums.get(album)).map(|a| a.title.clone()).unwrap_or_default();
            (title, m.cover(album, size))
        };
        match art {
            Some(a) if a.w == r.w => fb.blit_rr(&a, r, 0, 0, crate::gfx::radii(rad), 255),
            Some(a) => fb.blit_scaled_rr(&a, r, crate::gfx::radii(rad), 255),
            None => {
                fb.rrect1(r, rad, th.secondary_container);
                text::icon(fb, true, (r.w / 2).max(18), r.cx(), r.cy(), ic::ALBUM, alpha(th.on_secondary_container, 200));
                let _ = title;
            }
        }
    }

    pub(super) fn draw_music(&mut self, fb: &mut Surface) {
        self.page_bg(fb);
        let th = self.th.clone();
        let m = self.music.as_mut().unwrap();
        if m.lib.is_none() {
            let (d, t) = m.scan.as_ref().map(|s| (s.done.load(std::sync::atomic::Ordering::Relaxed), s.total.load(std::sync::atomic::Ordering::Relaxed))).unwrap_or((0, 0));
            text::draw_base(fb, Face::Display, 36, 30, 96, t!("music.title"), th.on_surface, W - 60);
            w::loading(fb, W / 2, 240, 56.0, now_ms() as f32 / 1000.0, true, &th);
            let msg = if t > 0 { t!("music.scanning_n", d, t) } else { t!("music.scanning").to_string() };
            text::draw_center(fb, Face::Body, 15, rect(0, 290, W, 24), &msg, th.on_surface_variant);
            self.draw_status(fb);
            self.dirty = true;
            return;
        }
        let n = m.items();
        let tab = m.tab;
        let empty = m.lib.as_ref().unwrap().tracks.is_empty();
        let sel = self.nav().sel.min(n.saturating_sub(1));
        // where the selection is, for scrolling
        let (sel_y, sel_h) = if tab == 0 { (TOP + (sel / GRID_COLS) as i32 * CELL_H, CELL_H) } else { (TOP + sel as i32 * (ROW_H + 4), ROW_H) };
        let has_mini = !self.music.as_ref().unwrap().status.queue.is_empty();
        let bottom = if has_mini { H - 12 - w::HINT_H - 10 - 72 } else { H - 12 - w::HINT_H - 10 };
        let view = bottom - 48;
        let mut target = self.nav().scroll.target();
        if (sel_y + sel_h) as f32 - target > (bottom - 8) as f32 {
            target = (sel_y + sel_h - bottom + 8) as f32;
        }
        if (sel_y as f32 - target) < 120.0 {
            target = (sel_y - 120).max(0) as f32;
        }
        if sel == 0 || (tab == 0 && sel < GRID_COLS) {
            target = 0.0;
        }
        if (target - self.nav().scroll.target()).abs() > 0.5 {
            self.nav().scroll.to(target);
        }
        let _ = view;
        let scroll = self.nav().scroll.v as i32;
        fb.set_clip(rect(0, 44, W, bottom - 44));
        text::draw_base(fb, Face::Display, 36, 30, 96 - scroll, t!("music.title"), th.on_surface, W - 60);
        // tabs
        let mut x = 30;
        // tab numbers stay (0 albums, 1 songs, 2 artists, 3 favourites); shown in this order
        for i in [0usize, 1, 3, 2] {
            let key = ["music.albums", "music.songs", "music.artists", "music.favorites"][i];
            let icn = [ic::ALBUM, ic::MUSIC_NOTE, ic::PERSON, ic::FAVORITE][i];
            let (bg, fg) = if i == tab { (th.secondary_container, th.on_secondary_container) } else { (alpha(th.sc_high, 200), th.on_surface_variant) };
            x += w::chip(fb, x, 112 - scroll, icn, t!(key), bg, fg) + 8;
        }
        if empty {
            text::icon(fb, true, 56, W / 2, 230, ic::LIBRARY_MUSIC, th.primary);
            text::draw_center(fb, Face::Title, 20, rect(0, 270, W, 28), t!("music.empty_title"), th.on_surface);
            let body = t!("music.empty_body", crate::folders::name(crate::folders::Folder::Music));
            let lines = text::wrap(None, Face::Body, 15, 0, 0, 480, 4, 21, &body, 0);
            let mut yy = 306;
            for l in crate::text::break_lines(Face::Body, 15, 480, lines, &body).iter() {
                text::draw_center(fb, Face::Body, 15, rect(0, yy, W, 21), &l, th.on_surface_variant);
                yy += 21;
            }
        }
        let morph = self.sel_morph.v;
        let liked_ids = if tab == 3 { self.music.as_ref().unwrap().liked_ids() } else { Vec::new() };
        if tab == 3 && liked_ids.is_empty() && !empty {
            text::icon(fb, true, 48, W / 2, 230 - scroll, ic::FAVORITE, th.primary);
            text::draw_center(fb, Face::Body, 15, rect(40, 262 - scroll, W - 80, 22), t!("music.no_favorites"), th.on_surface_variant);
        }
        match tab {
            0 => {
                for i in 0..n {
                    let (c, r) = (i % GRID_COLS, i / GRID_COLS);
                    let gap = (W - 48 - GRID_COLS as i32 * CELL) / (GRID_COLS as i32 - 1);
                    let x = 24 + c as i32 * (CELL + gap);
                    let y = TOP + r as i32 * CELL_H - scroll;
                    if y > bottom || y + CELL_H < 44 {
                        continue;
                    }
                    let is_sel = i == sel;
                    let rr = rect(x, y, CELL, CELL);
                    if is_sel {
                        fb.ring(rr.inset(-5), w::rad(22.0) + 5.0, 3.0, th.on_surface);
                    }
                    let rad = if is_sel { w::rad(16.0 + 10.0 * morph) } else { w::rad(16.0) };
                    self.cover_or_letter(fb, i, rr, 132, rad);
                    let m = self.music.as_ref().unwrap();
                    let a = &m.lib.as_ref().unwrap().albums[i];
                    let (title, artist) = (text::ellipsize(Face::Title, 14, &a.title, CELL), text::ellipsize(Face::Body, 12, &a.artist, CELL));
                    text::draw_base(fb, Face::Title, 14, x, y + CELL + 20, &title, th.on_surface, CELL);
                    text::draw_base(fb, Face::Body, 12, x, y + CELL + 38, &artist, th.on_surface_variant, CELL);
                }
            }
            _ => {
                for i in 0..n {
                    let y = TOP + i as i32 * (ROW_H + 4) - scroll;
                    if y > bottom || y + ROW_H < 44 {
                        continue;
                    }
                    let r = rect(20, y, W - 40, ROW_H);
                    let is_sel = i == sel;
                    let mut rad = w::group_radii(i, n, 22.0, 6.0);
                    if is_sel {
                        for c in rad.iter_mut() {
                            *c += (w::rad(22.0) - *c) * morph;
                        }
                    }
                    let (bg, fg) = if is_sel { (th.primary_container, th.on_primary_container) } else { (alpha(th.sc_high, 215), th.on_surface) };
                    w::panel4(fb, r, rad, bg);
                    let m = self.music.as_ref().unwrap();
                    let lib = m.lib.as_ref().unwrap();
                    if tab == 1 || tab == 3 {
                        let t = if tab == 3 { liked_ids[i] } else { lib.songs[i] };
                        let tr = &lib.tracks[t];
                        let (title, sub) = (tr.title.clone(), format!("{} · {}", tr.artist, tr.album));
                        let (dur, liked, album) = (mmss(tr.dur as f64), m.stats.liked.contains(&tr.rel), lib.album_of[t]);
                        self.cover_or_letter(fb, album, rect(r.x + 10, r.y + 8, 44, 44), 56, w::rad(10.0));
                        text::draw_base(fb, Face::Title, 15, r.x + 66, r.y + 26, &title, fg, r.w - 160);
                        text::draw_base(fb, Face::Body, 12, r.x + 66, r.y + 45, &sub, if is_sel { alpha(fg, 200) } else { th.on_surface_variant }, r.w - 160);
                        text::draw_right(fb, Face::Label, 13, r.x + r.w - 16, r.cy() + 5, &dur, if is_sel { fg } else { th.on_surface_variant });
                        if liked {
                            text::icon(fb, true, 18, r.x + r.w - 76, r.cy(), ic::FAVORITE, th.primary);
                        }
                    } else {
                        let (name, count) = (lib.artists[i].0.clone(), lib.artists[i].1.len());
                        let c = rect(r.x + 10, r.y + 8, 44, 44);
                        fb.rrect1(c, 22.0, if is_sel { th.primary } else { th.tertiary_container });
                        text::draw_center(fb, Face::Title, 18, c, &w::initial(&name), if is_sel { th.on_primary } else { th.on_tertiary_container });
                        text::draw_base(fb, Face::Title, 15, r.x + 66, r.y + 26, &name, fg, r.w - 120);
                        text::draw_base(fb, Face::Body, 12, r.x + 66, r.y + 45, &crate::i18n::plural("music.n_songs", count as i64), if is_sel { alpha(fg, 200) } else { th.on_surface_variant }, r.w - 120);
                        text::icon(fb, false, 22, r.x + r.w - 26, r.cy(), ic::CHEVRON_RIGHT, fg);
                    }
                }
            }
        }
        fb.reset_clip();
        fb.copy_region(&self.page, rect(0, 0, W, 44));
        self.draw_status(fb);
        if has_mini {
            self.draw_mini(fb, rect(20, bottom + 4, W - 40, 64));
        }
        let mut hints: Vec<(&str, &str)> = vec![("A", if tab == 1 || tab == 3 { t!("home.play") } else { t!("common.open") }), ("Y", t!("music.shuffle")), ("L1/R1", t!("music.tabs"))];
        if has_mini {
            hints.push(("START", t!("music.now_playing")));
        }
        self.draw_hints(fb, &hints, Bd::Page);
    }

    fn draw_mini(&mut self, fb: &mut Surface, r: Rect) {
        let th = self.th.clone();
        w::panel(fb, r, w::rad(22.0), alpha(th.sc_highest, 235));
        let m = self.music.as_mut().unwrap();
        let cur = m.current_track();
        let (title, artist, album) = match (cur, m.lib.as_ref()) {
            (Some(t), Some(lib)) => (lib.tracks[t].title.clone(), lib.tracks[t].artist.clone(), Some(lib.album_of[t])),
            _ => (m.status.current().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), String::new(), None),
        };
        let playing = m.status.playing;
        let frac = if m.status.dur > 0.0 { (m.pos() / m.status.dur) as f32 } else { 0.0 };
        if let Some(a) = album {
            self.cover_or_letter(fb, a, rect(r.x + 10, r.y + 10, 44, 44), 56, w::rad(12.0));
        }
        text::draw_base(fb, Face::Title, 15, r.x + 66, r.y + 28, &title, th.on_surface, r.w - 130);
        text::draw_base(fb, Face::Body, 12, r.x + 66, r.y + 46, &artist, th.on_surface_variant, r.w - 130);
        let b = rect(r.x + r.w - 54, r.y + 10, 44, 44);
        fb.rrect1(b, w::rad(if playing { 14.0 } else { 22.0 }), th.primary);
        text::icon(fb, true, 24, b.cx(), b.cy(), if playing { ic::PAUSE } else { ic::PLAY_ARROW }, th.on_primary);
        let pw = r.w - 40;
        fb.rrect1(rect(r.x + 20, r.y + r.h - 5, pw, 3), 1.5, alpha(th.on_surface, 40));
        fb.rrect1(rect(r.x + 20, r.y + r.h - 5, (pw as f32 * frac.clamp(0.0, 1.0)) as i32, 3), 1.5, th.primary);
    }

    pub(super) fn draw_mlist(&mut self, fb: &mut Surface) {
        self.page_bg(fb);
        let th = self.th.clone();
        let m = self.music.as_mut().unwrap();
        let ids = m.list_ids();
        let Some(lib) = m.lib.as_ref() else { return };
        let (title, sub, album) = match m.list {
            ListKind::Album(a) => (lib.albums[a].title.clone(), lib.albums[a].artist.clone(), Some(a)),
            ListKind::Artist(a) => (lib.artists[a].0.clone(), String::new(), None),
            ListKind::Liked => (t!("music.liked_songs").to_string(), String::new(), None),
        };
        let total: f32 = ids.iter().map(|&i| lib.tracks[i].dur).sum();
        let meta = format!("{} · {}", crate::i18n::plural("music.n_songs", ids.len() as i64), mmss(total as f64));
        let quality = ids.first().map(|&i| {
            let t = &lib.tracks[i];
            if t.bits > 0 && t.rate > 0 { format!("{} {}/{}", t.codec, t.bits, (t.rate as f32 / 1000.0)) } else { t.codec.clone() }
        });
        let show_album = !matches!(m.list, ListKind::Album(_));
        let rows: Vec<(String, String, String, bool, usize, u32)> = ids
            .iter()
            .map(|&i| {
                let t = &lib.tracks[i];
                (t.title.clone(), if show_album { t.album.clone() } else { t.artist.clone() }, mmss(t.dur as f64), m.stats.liked.contains(&t.rel), lib.album_of[i], t.no)
            })
            .collect();
        let artist_letter = matches!(m.list, ListKind::Artist(_));
        let n = rows.len();
        let sel = self.nav().sel.min(n.saturating_sub(1));
        let top = 212;
        let rh = 52;
        let bottom = H - 12 - w::HINT_H - 10;
        let sel_y = top + sel as i32 * (rh + 3);
        let mut target = self.nav().scroll.target();
        if (sel_y + rh) as f32 - target > bottom as f32 - 8.0 {
            target = (sel_y + rh - bottom + 8) as f32;
        }
        if (sel_y as f32 - target) < 100.0 {
            target = (sel_y - 100).max(0) as f32;
        }
        if (target - self.nav().scroll.target()).abs() > 0.5 {
            self.nav().scroll.to(target);
        }
        let scroll = self.nav().scroll.v as i32;
        fb.set_clip(rect(0, 44, W, bottom - 44));
        // header
        let hr = rect(28, 60 - scroll, 132, 132);
        match album {
            Some(a) => self.cover_or_letter(fb, a, hr, 132, w::rad(24.0)),
            None if artist_letter => {
                fb.rrect1(hr, 66.0, th.tertiary_container);
                text::draw_center(fb, Face::Display, 52, hr, &w::initial(&title), th.on_tertiary_container);
            }
            None => {
                fb.rrect1(hr, w::rad(24.0), th.primary_container);
                text::icon(fb, true, 60, hr.cx(), hr.cy(), ic::FAVORITE, th.on_primary_container);
            }
        }
        let tx = 184;
        let nl = text::wrap(Some(fb), Face::Headline, 26, tx, 66 - scroll, W - tx - 30, 2, 32, &title, th.on_surface);
        let mut yy = 66 - scroll + nl * 32 + 22;
        if !sub.is_empty() {
            text::draw_base(fb, Face::Title, 16, tx, yy, &sub, th.on_surface_variant, W - tx - 30);
            yy += 22;
        }
        text::draw_base(fb, Face::Body, 13, tx, yy, &meta, alpha(th.on_surface_variant, 200), W - tx - 30);
        if let Some(q) = quality {
            w::chip(fb, tx, yy + 10, ic::GRAPHIC_EQ, &q, alpha(th.sc_high, 220), th.on_surface_variant);
        }
        let morph = self.sel_morph.v;
        for (i, (t, s, d, liked, alb, no)) in rows.iter().enumerate() {
            let y = top + i as i32 * (rh + 3) - scroll;
            if y > bottom || y + rh < 44 {
                continue;
            }
            let r = rect(20, y, W - 40, rh);
            let is_sel = i == sel;
            let mut rad = w::group_radii(i, n, 22.0, 6.0);
            if is_sel {
                for c in rad.iter_mut() {
                    *c += (w::rad(22.0) - *c) * morph;
                }
            }
            let (bg, fg) = if is_sel { (th.primary_container, th.on_primary_container) } else { (alpha(th.sc_high, 215), th.on_surface) };
            w::panel4(fb, r, rad, bg);
            if show_album {
                self.cover_or_letter(fb, *alb, rect(r.x + 10, r.y + 8, 36, 36), 56, w::rad(9.0));
            } else {
                let num = if *no > 0 { no.to_string() } else { (i + 1).to_string() };
                text::draw_center(fb, Face::Numeric, 14, rect(r.x + 8, r.y, 40, rh), &num, if is_sel { fg } else { th.on_surface_variant });
            }
            text::draw_base(fb, Face::Title, 15, r.x + 58, r.y + 23, t, fg, r.w - 150);
            text::draw_base(fb, Face::Body, 12, r.x + 58, r.y + 40, s, if is_sel { alpha(fg, 200) } else { th.on_surface_variant }, r.w - 150);
            text::draw_right(fb, Face::Label, 13, r.x + r.w - 16, r.cy() + 5, d, if is_sel { fg } else { th.on_surface_variant });
            if *liked {
                text::icon(fb, true, 18, r.x + r.w - 72, r.cy(), ic::FAVORITE, th.primary);
            }
        }
        fb.reset_clip();
        fb.copy_region(&self.page, rect(0, 0, W, 44));
        self.draw_status(fb);
        self.draw_hints(fb, &[("A", t!("home.play")), ("Y", t!("music.shuffle")), ("X", t!("music.like")), ("B", t!("common.back"))], Bd::Page);
    }

    // ------------------------------------------------------------------ drawing: now playing
    /// Cover, colors and lyrics of a new song: once per song, only when shown.
    fn prepare_now(&mut self) {
        let st = self.st.clone();
        let base_th = self.th.clone();
        let m = self.music.as_mut().unwrap();
        let cur = m.current_track();
        if m.now.gen == m.status.track_gen && m.now.track == cur && (m.now.bg.is_some() || cur.is_none()) {
            return;
        }
        m.now.gen = m.status.track_gen;
        m.now.track = cur;
        let album = cur.and_then(|t| m.lib.as_ref().map(|l| l.album_of[t]));
        let art = album.and_then(|a| m.cover(a, 280));
        // the cover colors the player, light or dark as the rest of the UI
        let th = match &art {
            Some(a) => {
                use crate::theme::ThemeMode;
                let mode = if !base_th.dark { ThemeMode::Light } else if st.mode == ThemeMode::ExtraDark { ThemeMode::ExtraDark } else { ThemeMode::Dark };
                crate::theme::build(crate::walls::seed_of(a), &st.variant, mode, st.contrast)
            }
            None => base_th,
        };
        let mut bg = Surface::new(W, H);
        match &art {
            Some(a) => {
                let mut big = a.cover(W, H).blur(70);
                big.fill(rect(0, 0, W, H), alpha(th.surface, if th.dark { 168 } else { 186 }));
                bg = big;
            }
            None => bg.copy_from(&self.page),
        }
        m.now.art_big = art.as_ref().map(|a| a.scaled(220, 220));
        m.now.art_ring = art.as_ref().map(|a| a.scaled(180, 180));
        m.now.art = art;
        m.now.bg = Some(bg);
        let path = m.status.current().cloned();
        m.now.lyrics = if st.m_lyrics { path.as_ref().and_then(|p| music::lyrics_for(p)) } else { None };
        m.now.lyr = m.now.lyrics.as_ref().map(|l| LyricsView::new(l, &th));
        if m.now.lyrics.is_none() && m.now.lyrics_view {
            m.now.lyrics_view = false;
            m.now.view.snap(0.0);
        }
        m.now.th = Some(th);
    }

    pub(super) fn draw_player(&mut self, fb: &mut Surface) {
        if self.music.is_none() {
            return self.page_bg(fb);
        }
        self.prepare_now();
        let m = self.music.as_mut().unwrap();
        let th = m.now.th.clone().unwrap_or_else(|| self.th.clone());
        // everything (status bar, toasts) in the cover's colors
        let saved_th = std::mem::replace(&mut self.th, th.clone());
        let m = self.music.as_mut().unwrap();
        match &m.now.bg {
            Some(bg) => fb.copy_from(bg),
            None => fb.copy_from(&self.page),
        }
        let pos = m.pos();
        let st = m.status.clone();
        let (title, artist, album_t, liked) = match (m.current_track(), m.lib.as_ref()) {
            (Some(t), Some(lib)) => {
                let tr = &lib.tracks[t];
                (tr.title.clone(), tr.artist.clone(), tr.album.clone(), m.stats.liked.contains(&tr.rel))
            }
            _ => (st.current().and_then(|p| p.file_stem()).map(|s| s.to_string_lossy().to_string()).unwrap_or_default(), String::new(), String::new(), false),
        };
        let lv = m.now.view.v.clamp(0.0, 1.0);
        let vis = self.st.m_vis.clone();
        let ring = vis == "ring";
        // ---- cover view
        if lv < 0.99 {
            let a = ((1.0 - lv) * 255.0) as i32;
            let shift = (lv * -24.0) as i32;
            let cover_r = rect(36, 60 + shift, 220, 220);
            let m = self.music.as_mut().unwrap();
            if ring {
                let c = (cover_r.cx() as f32, cover_r.cy() as f32);
                if let Some(rs) = &m.now.art_ring {
                    fb.blit_rr(rs, rect(cover_r.cx() - 90, cover_r.cy() - 90, 180, 180), 0, 0, [90.0; 4], a);
                } else {
                    fb.shape(c.0, c.1, 90.0, Shape::Circle, 0.0, Shape::Circle, 0.0, alpha(th.secondary_container, a));
                }
                let spec = spectrum_bars(m, 48);
                for (i, v) in spec.iter().enumerate() {
                    let ang = i as f32 / spec.len() as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                    let (s, co) = ang.sin_cos();
                    // rounded rays, one color: M3 shapes, not dots
                    let len = 2.0 + v * 16.0;
                    let (d0, d1) = (99.0, 99.0 + len);
                    fb.capsule(c.0 + co * d0, c.1 + s * d0, c.0 + co * d1, c.1 + s * d1, 2.4, alpha(th.primary, a));
                }
            } else {
                match &m.now.art_big {
                    Some(b) => fb.blit_rr(b, cover_r, 0, 0, crate::gfx::radii(w::rad(28.0)), a),
                    None => {
                        fb.rrect1(cover_r, w::rad(28.0), alpha(th.secondary_container, a));
                        text::icon(fb, true, 96, cover_r.cx(), cover_r.cy(), ic::MUSIC_NOTE, alpha(th.on_secondary_container, a));
                    }
                }
            }
            // text column
            let tx = 284;
            let tw = W - tx - 36;
            let mut tmp = Surface::new(1, 1);
            let _ = &mut tmp;
            let nl = text::wrap(Some(fb), Face::Headline, 26, tx, 72 + shift, tw - 30, 2, 32, &title, alpha(th.on_surface, a));
            let mut y = 72 + shift + nl * 32 + 20;
            text::draw_base(fb, Face::Title, 17, tx, y, &artist, alpha(th.on_surface_variant, a), tw);
            y += 22;
            if !album_t.is_empty() {
                text::draw_base(fb, Face::Body, 14, tx, y, &album_t, alpha(th.on_surface_variant, (a as f32 * 0.75) as i32), tw);
            }
            text::icon(fb, liked, 24, W - 48, 86 + shift, ic::FAVORITE, alpha(if liked { th.primary } else { th.on_surface_variant }, a));
            // quality chips right under the text, wrapping; the visualizer takes what's left
            let khz = |r: u32| if r % 1000 == 0 { format!("{}", r / 1000) } else { format!("{:.1}", r as f32 / 1000.0) };
            let mut chips: Vec<(char, String, u32, u32)> = Vec::new();
            if st.src_rate > 0 {
                let q = if st.lossy || st.src_bits == 0 { format!("{} kHz", khz(st.src_rate)) } else { format!("{}-bit · {} kHz", st.src_bits, khz(st.src_rate)) };
                chips.push((ic::GRAPHIC_EQ, q, alpha(th.sc_high, (a as f32 * 0.9) as i32), alpha(th.on_surface_variant, a)));
            }
            if st.bitperfect {
                chips.push((ic::CHECK_CIRCLE, t!("music.bitperfect").to_string(), alpha(th.tertiary_container, a), alpha(th.on_tertiary_container, a)));
            }
            if st.out_usb {
                chips.push((ic::HEADPHONES, st.out_name.clone(), alpha(th.primary_container, a), alpha(th.on_primary_container, a)));
            }
            let chip_top = (y + 14).max(150 + shift);
            let (mut cx, mut cy) = (tx, chip_top);
            for (icn, label, bg, fg) in &chips {
                let cw = text::measure(Face::Label, 13, label) + 40;
                if cx > tx && cx + cw > tx + tw {
                    cx = tx;
                    cy += 34;
                }
                cx += w::chip(fb, cx, cy, *icn, label, *bg, *fg) + 6;
            }
            let vis_top = if chips.is_empty() { chip_top } else { cy + 28 + 12 };
            // visualizer
            let room = 300 + shift - vis_top;
            if !ring && !vis.is_empty() && room >= 18 {
                let region = rect(tx, vis_top, tw, room.min(44));
                let m = self.music.as_mut().unwrap();
                // never outside its place, whatever the signal does
                let old_clip = fb.clip;
                fb.clip = old_clip.intersect(region.inset(-2));
                if vis == "wave" {
                    // M3-style wave: a calm sine that moves along, its height
                    // following how loud the music is (eased), its two halves
                    // breathing with the bass and the highs
                    let (smp, _) = m.player.scope.window(1024);
                    let amp = m.now.amp.v;
                    if m.now.wave.len() != 3 {
                        m.now.wave = vec![0.0; 3];
                    }
                    let n = smp.len().max(1) as f32;
                    let rms = (smp.iter().map(|v| v * v).sum::<f32>() / n).sqrt();
                    // bass ~ the slow part (averages), highs ~ the sample-to-sample change
                    let low = (smp.chunks(32).map(|c| (c.iter().sum::<f32>() / c.len() as f32).abs()).sum::<f32>() / (n / 32.0).max(1.0)).min(1.0);
                    let high = (smp.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f32>() / n).min(1.0);
                    let targets = [(rms * 3.5).min(1.0) * amp, (low * 5.0).min(1.0) * amp, (high * 6.0).min(1.0) * amp];
                    for (wv, t) in m.now.wave.iter_mut().zip(targets) {
                        *wv += (t - *wv) * if t > *wv { 0.25 } else { 0.08 };
                    }
                    let (lvl, lo, hi) = (m.now.wave[0], m.now.wave[1], m.now.wave[2]);
                    let half = (region.h as f32 / 2.0 - 4.0).max(2.0);
                    let phase = m.now.phase * 0.12;
                    let wl = 34.0;
                    let yat = |x: f32| -> f32 {
                        let u = x / region.w.max(1) as f32;
                        let env = lvl * (0.55 + 0.45 * (lo * (1.0 - u) + hi * u) * 1.6).min(1.0);
                        let edge = ((x / 28.0).min((region.w as f32 - x) / 28.0)).clamp(0.0, 1.0);
                        let a = (2.0 + env * (half - 2.0)) * edge;
                        region.cy() as f32 + a * (x / wl * std::f32::consts::TAU - phase).sin()
                    };
                    let col = alpha(th.primary, a);
                    let step = 3.0;
                    let mut x = 0.0;
                    let mut py = yat(0.0);
                    while x < region.w as f32 - 1.0 {
                        let nx = (x + step).min(region.w as f32 - 1.0);
                        let ny = yat(nx);
                        fb.capsule(region.x as f32 + x, py, region.x as f32 + nx, ny, 2.4, col);
                        x = nx;
                        py = ny;
                    }
                } else {
                    // pill bars in one color, a dot when quiet
                    let nb = 24;
                    let spec = spectrum_bars(m, nb);
                    let bw = 6;
                    let gap = (region.w - nb as i32 * bw) / (nb as i32 - 1);
                    for (i, v) in spec.iter().enumerate() {
                        let h = (bw as f32 + v.min(1.0) * (region.h - bw) as f32) as i32;
                        let x = region.x + i as i32 * (bw + gap);
                        fb.rrect1(rect(x, region.cy() - h / 2, bw, h), bw as f32 / 2.0, alpha(th.primary, a));
                    }
                }
                fb.clip = old_clip;
            }
        }
        // ---- lyrics view
        if lv > 0.01 {
            let a = (lv * 255.0) as i32;
            let m = self.music.as_mut().unwrap();
            if let Some(sm) = &m.now.art {
                let r = rect(36, 56, 48, 48);
                fb.blit_scaled_rr(sm, r, crate::gfx::radii(w::rad(12.0)), a);
            }
            text::draw_base(fb, Face::Title, 16, 96, 74, &title, alpha(th.on_surface, a), W - 140);
            text::draw_base(fb, Face::Body, 13, 96, 94, &artist, alpha(th.on_surface_variant, a), W - 140);
            if let (Some(lyr), Some(l)) = (m.now.lyr.as_mut(), m.now.lyrics.as_ref()) {
                if lyr.active < -1 {
                    lyr.update(pos as f32, l);
                }
                lyr.fade = lv;
                lyr.draw(fb, pos as f32, l, st.playing, m.now.bg.as_ref());
            }
        }
        // ---- progress and controls
        let m = self.music.as_mut().unwrap();
        let frac = if st.dur > 0.0 { (pos / st.dur) as f32 } else { 0.0 };
        let py = if lv > 0.5 { 386 } else { 308 };
        let pr = rect(36, py - 8, W - 72, 16);
        w::wavy_progress_c(fb, pr, frac, m.now.phase, m.now.amp.v * 3.4, th.primary, alpha(th.on_surface, 50));
        text::draw_base(fb, Face::Label, 13, 36, py + 26, &mmss(pos), th.on_surface_variant, 0);
        text::draw_right(fb, Face::Label, 13, W - 36, py + 26, &format!("-{}", mmss((st.dur - pos).max(0.0))), th.on_surface_variant);
        if lv < 0.99 {
            let a = ((1.0 - lv) * 255.0) as i32;
            let cy = 378;
            let morph = m.now.play_morph.v;
            let pw = 92;
            let pb = rect(W / 2 - pw / 2, cy - 30, pw, 60);
            fb.rrect1(pb, w::rad(30.0 - 12.0 * morph).min(30.0), alpha(th.primary, a));
            text::icon(fb, true, 34, pb.cx(), pb.cy(), if st.playing { ic::PAUSE } else { ic::PLAY_ARROW }, alpha(th.on_primary, a));
            let side = |fb: &mut Surface, x: i32, icn: char, on: bool, big: bool| {
                let s = if big { 52 } else { 40 };
                let r = rect(x - s / 2, cy - s / 2, s, s);
                if big || on {
                    fb.rrect1(r, w::rad(s as f32 / 2.0), alpha(if big { th.secondary_container } else { th.tertiary_container }, a));
                }
                text::icon(fb, true, if big { 28 } else { 22 }, x, cy, icn, alpha(if big { th.on_secondary_container } else if on { th.on_tertiary_container } else { th.on_surface_variant }, a));
            };
            side(fb, W / 2 - 98, ic::SKIP_PREVIOUS, false, true);
            side(fb, W / 2 + 98, ic::SKIP_NEXT, false, true);
            side(fb, W / 2 - 176, ic::SHUFFLE, self.st.m_shuffle, false);
            side(fb, W / 2 + 176, if self.st.m_repeat == 2 { ic::REPEAT_ONE } else { ic::REPEAT }, self.st.m_repeat > 0, false);
            // which shoulder button toggles them
            for (x, k) in [(W / 2 - 176, "L2"), (W / 2 + 176, "R2")] {
                text::draw_center(fb, Face::Label, 11, rect(x - 20, cy + 22, 40, 14), k, alpha(th.on_surface_variant, a * 3 / 4));
            }
        }
        self.draw_status(fb);
        let lyr_label = if self.music.as_ref().unwrap().now.lyrics_view { t!("music.cover") } else { t!("music.lyrics") };
        let hints = [("A", if st.playing { t!("music.pause") } else { t!("home.play") }), ("L1/R1", t!("music.track")), ("Y", lyr_label), ("START", t!("music.sound"))];
        let hw_ = w::hints_bar_width(&hints);
        let hr = rect((W - hw_) / 2, H - 12 - w::HINT_H, hw_, w::HINT_H);
        w::panel(fb, hr, w::rad(w::HINT_RADIUS), alpha(th.sc_high, 215));
        w::hints_content(fb, hr, &hints, &th);
        self.th = saved_th;
    }
}

/// Visualizer bars from what is playing now, smoothed (fast up, slow down).
pub(super) fn spectrum_bars(m: &mut MusicUi, n: usize) -> Vec<f32> {
    let (smp, rate) = m.player.scope.window(1024);
    let raw = crate::audio::spectrum(&smp, rate, n);
    if m.now.bars.len() != n {
        m.now.bars = vec![0.0; n];
    }
    let amp = m.now.amp.v;
    for (b, r) in m.now.bars.iter_mut().zip(raw) {
        let r = r * amp;
        *b = if r > *b { *b + (r - *b) * 0.6 } else { *b * 0.86 + r * 0.14 };
    }
    m.now.bars.clone()
}

#[allow(dead_code)]
fn unused(_: PathBuf, _: &str) {
    let _ = paths();
}
