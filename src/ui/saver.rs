//! Screensaver and lock screen.
//!
//! The screensaver comes up when the daemon dims the screen (no key for the
//! dim time): a big clock and the date, and while music plays, the song and a
//! visualizer. Any key brings the launcher back (that key does nothing else).
//!
//! The lock asks for a button combination (4 to 8 presses of the d-pad and the
//! face buttons) after the console wakes up, and at start. Every press shows a
//! random Material shape that fades in, turns and grows instead of a dot.
use super::*;
use crate::gfx::{Shape, SHAPE_SEQ};

const CODE_KEYS: [Key; 8] = [Key::Up, Key::Down, Key::Left, Key::Right, Key::A, Key::B, Key::X, Key::Y];
pub const LOCK_MIN: usize = 4;
pub const LOCK_MAX: usize = 8;

#[derive(Clone, PartialEq)]
pub enum LockMode {
    Unlock,
    /// to turn the lock off: the current combination first
    Disable,
    SetFirst,
    SetConfirm(String),
}

pub struct Lock {
    pub mode: LockMode,
    /// pressed so far: the key, its shape, when (ms) and the angle it settles at
    entered: Vec<(Key, Shape, u64, f32)>,
    shake: Option<u64>,
    msg: Option<&'static str>,
    seed: u32,
    /// what was on screen, blurred (made on the first frame)
    bg: Option<Surface>,
}

fn code_char(k: Key) -> char {
    match k {
        Key::Up => 'U',
        Key::Down => 'D',
        Key::Left => 'L',
        Key::Right => 'R',
        Key::A => 'A',
        Key::B => 'B',
        Key::X => 'X',
        _ => 'Y',
    }
}

/// FNV-1a of the combination: the settings file doesn't show it as text.
pub fn code_hash(code: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in format!("leafyui-lock:{code}").bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

impl Lock {
    pub fn new(mode: LockMode) -> Lock {
        Lock { mode, entered: Vec::new(), shake: None, msg: None, seed: (now_ms() as u32) | 1, bg: None }
    }
    fn code(&self) -> String {
        self.entered.iter().map(|e| code_char(e.0)).collect()
    }
    fn rand(&mut self) -> u32 {
        // xorshift: shapes and angles only need to look random
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.seed = x;
        x
    }
    fn fail(&mut self, msg: &'static str) {
        self.entered.clear();
        self.shake = Some(now_ms());
        self.msg = Some(msg);
        hw::play("error");
    }
}

impl App {
    pub(super) fn saver_due(&self) -> bool {
        self.st.screensaver && self.lock.is_none() && self.overlay == Overlay::None && self.install.is_none() && self.launch.is_none()
    }

    /// ms until the screensaver should start (None: not now).
    pub(super) fn saver_wait(&self) -> Option<i32> {
        if self.saver.is_some() || !self.saver_due() {
            return None;
        }
        let at = self.last_input + self.st.dim_sec.max(10) as u64 * 1000;
        Some(at.saturating_sub(now_ms()) as i32)
    }

    pub(super) fn saver_check(&mut self) {
        if self.saver_wait() == Some(0) {
            self.saver = Some(now_ms());
            self.dirty = true;
        }
    }

    /// The lock comes up (after waking, and at start) when it is on.
    pub(super) fn lock_now(&mut self) {
        if self.st.lock && !self.st.lock_hash.is_empty() && self.lock.is_none() {
            self.lock = Some(Lock::new(LockMode::Unlock));
            self.saver = None;
            self.overlay = Overlay::None;
            self.dirty = true;
        }
    }

    /// Settings > System > Lock: set a combination, or (to turn it off) enter it.
    pub(super) fn lock_setting(&mut self) {
        self.lock = Some(Lock::new(if self.st.lock { LockMode::Disable } else { LockMode::SetFirst }));
        self.dirty = true;
    }

    /// A key while the screensaver or the lock is up. True when it was used here.
    pub(super) fn saver_key(&mut self, ev: &Ev) -> bool {
        if self.saver.is_some() {
            if ev.pressed {
                self.saver = None;
                self.dirty = true;
            }
            return true;
        }
        let Some(l) = self.lock.as_mut() else { return false };
        if !ev.pressed || ev.repeat {
            return true;
        }
        let setting = matches!(l.mode, LockMode::SetFirst | LockMode::SetConfirm(_));
        match ev.key {
            k if CODE_KEYS.contains(&k) => {
                if l.entered.len() < LOCK_MAX {
                    let shape = SHAPE_SEQ[(l.rand() % SHAPE_SEQ.len() as u32) as usize];
                    let rot = (l.rand() % 360) as f32 / 57.3;
                    l.entered.push((k, shape, now_ms(), rot));
                    l.msg = None;
                    hw::play("nav");
                }
                // unlocking checks as soon as the length matches: no confirm key to give the length away
                if !setting && l.entered.len() == self.st.lock_len as usize {
                    if code_hash(&l.code()) == self.st.lock_hash {
                        let off = l.mode == LockMode::Disable;
                        self.lock = None;
                        if off {
                            self.set_settings(|s| {
                                s.lock = false;
                                s.lock_hash.clear();
                                s.lock_len = 0;
                            });
                            self.toast(t!("lock.off"));
                        }
                        hw::play("select");
                    } else {
                        l.fail("lock.wrong");
                    }
                }
            }
            Key::Start | Key::Select if setting => {
                let code = l.code();
                if code.len() < LOCK_MIN {
                    l.fail("lock.too_short");
                } else if let LockMode::SetConfirm(first) = l.mode.clone() {
                    if first == code {
                        self.lock = None;
                        self.set_settings(|s| {
                            s.lock = true;
                            s.lock_hash = code_hash(&code);
                            s.lock_len = code.len() as i32;
                        });
                        self.toast(t!("lock.on"));
                        hw::play("select");
                    } else {
                        l.mode = LockMode::SetFirst;
                        l.fail("lock.mismatch");
                    }
                } else {
                    l.mode = LockMode::SetConfirm(code);
                    l.entered.clear();
                    hw::play("select");
                }
            }
            // backspace while setting; leaving is only possible when not unlocking
            Key::L1 | Key::L2 => {
                l.entered.pop();
            }
            Key::Menu | Key::Start | Key::Select if l.mode != LockMode::Unlock => {
                self.lock = None;
            }
            _ => {}
        }
        self.dirty = true;
        true
    }

    pub(super) fn saver_animating(&self) -> bool {
        let now = now_ms();
        self.saver.is_some_and(|t| now - t < 400) || self.music_playing() && self.saver.is_some()
            || self.lock.as_ref().is_some_and(|l| l.shake.is_some_and(|s| now - s < 500) || l.entered.last().is_some_and(|e| now - e.2 < 450))
    }

    fn big_clock(&self, fb: &mut Surface, cy: i32, dx: i32, a: i32) {
        let th = &self.th;
        let clock = clock_str(&self.st);
        let cw = text::measure(Face::Display, 88, &clock);
        text::draw_base(fb, Face::Display, 88, (W - cw) / 2 + dx, cy, &clock, alpha(th.on_surface, a), 0);
        let date = date_str();
        let dw = text::measure(Face::Title, 20, &date);
        text::draw_base(fb, Face::Title, 20, (W - dw) / 2 + dx, cy + 40, &date, alpha(th.on_surface_variant, a), 0);
    }

    pub(super) fn draw_saver(&mut self, fb: &mut Surface) {
        let Some(t0) = self.saver else { return };
        let th = self.th.clone();
        let a = ((now_ms() - t0) as f32 / 400.0).clamp(0.0, 1.0);
        let a8 = (a * 255.0) as i32;
        fb.fill(rect(0, 0, W, H), alpha(0xFF000000, (a * 235.0) as i32));
        // drifts a little each minute (the picture never sits still for hours)
        let m = (crate::util::now_epoch() / 60) as i32;
        let dx = ((m * 37) % 61) - 30;
        let dy = ((m * 53) % 41) - 20;
        let playing = self.music_playing();
        let cy = if playing { 190 } else { 240 } + dy;
        self.big_clock(fb, cy - if self.st.pet && !playing { 50 } else { 0 }, dx, a8);
        if !playing {
            if self.st.pet {
                // Leafcia asleep under the clock (one still picture: no extra frames)
                let pose = crate::petart::idle_pose(0, crate::petart::Face::Asleep);
                crate::petart::draw(fb, (W / 2 + dx) as f32, (cy + 90) as f32, 130.0, &pose, &th);
                text::draw_base(fb, Face::Title, 18, W / 2 + dx + 52, cy + 30, "z", alpha(th.on_surface_variant, a8), 0);
                text::draw_base(fb, Face::Title, 14, W / 2 + dx + 70, cy + 14, "z", alpha(th.on_surface_variant, a8 * 2 / 3), 0);
            }
            return;
        }
        let Some(m) = self.music.as_mut() else { return };
        let (title, artist) = match (m.now_track(), m.lib.as_ref()) {
            (Some(i), Some(lib)) => lib.tracks.get(i).map(|t| (t.title.clone(), t.artist.clone())).unwrap_or_default(),
            _ => Default::default(),
        };
        let tw = text::measure(Face::Title, 20, &title).min(W - 120);
        text::draw_base(fb, Face::Title, 20, (W - tw) / 2 + dx, cy + 96, &title, alpha(th.on_surface, a8), W - 120);
        let aw = text::measure(Face::Body, 15, &artist).min(W - 120);
        text::draw_base(fb, Face::Body, 15, (W - aw) / 2 + dx, cy + 120, &artist, alpha(th.on_surface_variant, a8), W - 120);
        let nb = 20;
        let spec = super::music::spectrum_bars(m, nb);
        let bw = 6;
        let gap = 8;
        let total = nb as i32 * bw + (nb as i32 - 1) * gap;
        let region = rect((W - total) / 2 + dx, cy + 140, total, 40);
        for (i, v) in spec.iter().enumerate() {
            let h = (bw as f32 + v.min(1.0) * (region.h - bw) as f32) as i32;
            let x = region.x + i as i32 * (bw + gap);
            fb.rrect1(rect(x, region.cy() - h / 2, bw, h), bw as f32 / 2.0, alpha(th.primary, a8));
        }
    }

    pub(super) fn draw_lock(&mut self, fb: &mut Surface) {
        let th = self.th.clone();
        let Some(l) = self.lock.as_mut() else { return };
        if l.bg.is_none() {
            let mut b = fb.blur(48);
            b.fill(rect(0, 0, W, H), alpha(th.scrim_base(), if th.dark { 150 } else { 120 }));
            l.bg = Some(b);
        }
        fb.copy_from(l.bg.as_ref().unwrap());
        let Some(l) = &self.lock else { return };
        let now = now_ms();
        if l.mode == LockMode::Unlock {
            self.big_clock(fb, 150, 0, 255);
        }
        let title = match &l.mode {
            LockMode::Unlock => t!("lock.enter"),
            LockMode::Disable => t!("lock.enter_current"),
            LockMode::SetFirst => t!("lock.set"),
            LockMode::SetConfirm(_) => t!("lock.confirm"),
        };
        let ty = if l.mode == LockMode::Unlock { 250 } else { 150 };
        let tw = text::measure(Face::Headline, 24, title).min(W - 60);
        text::draw_base(fb, Face::Headline, 24, (W - tw) / 2, ty, title, th.on_surface, W - 60);
        // the shapes: each fades in, turns into place and grows (M3 spring-like ease)
        let n = l.entered.len().max(1) as i32;
        let pitch = 52;
        let shake = l.shake.map(|s| (now - s) as f32 / 500.0).filter(|t| *t < 1.0);
        let sx = shake.map(|t| ((t * 38.0).sin() * 16.0 * (1.0 - t)) as i32).unwrap_or(0);
        let x0 = W / 2 - (n - 1) * pitch / 2 + sx;
        let sy = ty + 70;
        if l.entered.is_empty() {
            // where the shapes will go
            fb.rrect1(rect(W / 2 - 30, sy - 2, 60, 4), 2.0, alpha(th.outline_variant, 200));
        }
        for (i, (_, shape, t, rot)) in l.entered.iter().enumerate() {
            let p = ((now - t) as f32 / 420.0).clamp(0.0, 1.0);
            // ease out with a little overshoot
            let e = 1.0 + 2.2 * (p - 1.0).powi(3) + 1.2 * (p - 1.0).powi(2);
            let size = 22.0 * (0.35 + 0.65 * e);
            let r = rot - (1.0 - p) * 1.6;
            let c = alpha(th.primary, (p * 3.0).min(1.0).mul_add(255.0, 0.0) as i32);
            fb.shape((x0 + i as i32 * pitch) as f32, sy as f32, size, *shape, 0.0, *shape, r, c);
        }
        let hint = match (&l.msg, &l.mode) {
            (Some(m), _) => t!(m),
            (None, LockMode::SetFirst | LockMode::SetConfirm(_)) => t!("lock.set_hint"),
            _ => "",
        };
        if !hint.is_empty() {
            let col = if l.msg.is_some() { th.error } else { th.on_surface_variant };
            let hw_ = text::measure(Face::Body, 15, hint).min(W - 60);
            text::draw_base(fb, Face::Body, 15, (W - hw_) / 2, sy + 70, hint, col, W - 60);
        }
    }
}
