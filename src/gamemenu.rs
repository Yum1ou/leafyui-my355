//! In-game menu, drawn by the daemon. A short press of MENU while a game runs:
//! the game's process group is stopped (SIGSTOP), the pad is grabbed so the
//! game doesn't see these presses later, and the menu takes over the screen
//! (a forced fbdev mode set; the game is the DRM master). Resume gives it all
//! back: the old frame (for fbdev games), the pad once every key is up, SIGCONT.
use crate::display::Display;
use crate::gfx::{alpha, rect, Rect, Surface};
use crate::hw;
use crate::icons as ic;
use crate::input::{Ev, Key};
use crate::text::{self, Face};
use crate::theme::{self, Settings, Theme};
use crate::util::{paths, read_string, Kv};
use crate::widgets as w;
use crate::{H, W};

#[derive(Clone, Copy)]
enum Row0 {
    Shot,
    Filter,
}

/// "2026-12-22 07-45-12", local time
fn stamp() -> String {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let t = unsafe { libc::time(std::ptr::null_mut()) };
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!("{:04}-{:02}-{:02} {:02}-{:02}-{:02}", tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min, tm.tm_sec)
}

pub enum Action {
    None,
    Resume,
    Quit,
    Sleep,
}

const CPU: [(&str, &str); 3] = [("save", "cpu.save"), ("balanced", "cpu.balanced"), ("perf", "cpu.perf")];

pub struct GameMenu {
    disp: Display,
    th: Theme,
    bg: Surface,
    fb: Surface,
    saved: Option<Vec<u8>>,
    title: String,
    icon: Option<Surface>,
    game_id: String,
    cpu: String,
    row: usize,
    col: usize,
    /// the game's own picture (for a screenshot), if it draws to fb0
    shot: Option<Surface>,
    /// ROM game on LeafyUI's emulator: the filter button is shown
    is_rom: bool,
    /// row 0: resume, screenshot, filter
    col0: usize,
    /// replaces "paused" for a moment ("screenshot saved", the new filter)
    note: Option<String>,
    pub pid: i32,
}

fn fonts_ready() -> bool {
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OK.get_or_init(|| text::init(&paths().res))
}

impl GameMenu {
    pub fn open(pid: i32, st: &Settings) -> Option<GameMenu> {
        if !fonts_ready() {
            return None;
        }
        if pid > 0 {
            unsafe { libc::kill(-pid, libc::SIGSTOP) };
        }
        let th = theme::current(st);
        w::set_round(st.corners);
        w::set_look(st.corners_btn, st.corners_art, if st.glass { st.g_rim } else { 0 }, st.surf_opacity);
        let disp = Display::open_over_game();
        let saved = disp.save_raw();
        // backdrop: the game's own frame if it draws to fb0, else the wallpaper
        let front = disp.read_front();
        let mut bg = match &front {
            Some(f) => {
                let mut b = f.blur(55);
                b.grade(st.g_contrast, st.g_saturation, st.g_brightness);
                b
            }
            None => {
                let wall = crate::walls::load(&st.wallpaper, &th);
                let mut b = crate::walls::blurred(&st.wallpaper, &wall, st.g_blur);
                b.grade(st.g_contrast, st.g_saturation, st.g_brightness);
                b
            }
        };
        bg.fill(rect(0, 0, W, H), alpha(th.scrim_base(), if th.dark { 120 } else { 150 }));
        let game_id = read_string(&paths().tmp.join("ui_sel")).unwrap_or_default().trim().to_string();
        let meta = paths().meta.join(&game_id);
        let info = Kv::load(&meta.join("info.txt"));
        let state = Kv::load(&meta.join("state.txt"));
        let icon = Surface::load_qoi(&meta.join(format!("icon_{}.qoi", crate::library::ICON_SHEET)));
        let cpu = { let c = state.s("cpu", ""); if c.is_empty() { st.cpu.clone() } else { c } };
        crate::logln!("game menu: open over {pid} ({game_id})");
        let is_rom = info.s("porter", "") == "LeafyUI" && paths().ports.join(info.s("dir", "")).join(".rom").exists();
        let mut m = GameMenu { disp, th, bg, fb: Surface::new(W, H), saved, title: info.s("title", ""), icon, game_id, cpu, row: 0, col: 0, shot: front, is_rom, col0: 0, note: None, pid };
        m.draw();
        Some(m)
    }

    /// Give the screen and the game back.
    pub fn close(mut self) {
        if let Some(s) = self.saved.take() {
            self.disp.restore_raw(&s);
        }
        drop(self.disp);
        if self.pid > 0 {
            unsafe { libc::kill(-self.pid, libc::SIGCONT) };
        }
        crate::logln!("game menu: closed");
    }

    /// Host only: the menu drawn into a PNG, for screenshots.
    pub fn preview(st: &Settings, out: &std::path::Path) {
        if let Some(mut m) = GameMenu::open(0, st) {
            m.shot = Some(m.bg.blur(1));
            m.is_rom = true;
            m.row = 0;
            m.col0 = 1;
            m.note = Some(t!("ingame.shot_saved").to_string());
            m.draw();
            m.disp.screenshot_png(out);
        }
    }

    pub fn redraw(&mut self) {
        self.draw();
    }

    pub fn key(&mut self, ev: &Ev) -> Action {
        if !ev.pressed {
            return Action::None;
        }
        let (r, c) = (self.row, self.col);
        match ev.key {
            Key::B | Key::Menu | Key::Start => return Action::Resume,
            Key::Up if r > 0 => self.row -= 1,
            Key::Down if r < 3 => self.row += 1,
            Key::Left | Key::Right => {
                let d = if ev.key == Key::Right { 1 } else { -1 };
                match r {
                    0 => self.col0 = (self.col0 as i32 + d).clamp(0, self.row0_buttons() as i32) as usize,
                    1 => hw::brightness_set(hw::brightness_level() + d),
                    2 => hw::volume_set(hw::volume_level() + d),
                    3 => self.col = (c as i32 + d).clamp(0, 2) as usize,
                    _ => {}
                }
            }
            Key::A => match (r, c) {
                (0, _) if self.col0 == 0 => return Action::Resume,
                (0, i) => match self.row0_kind(i) {
                    Some(Row0::Shot) => self.screenshot(),
                    Some(Row0::Filter) => self.next_filter(),
                    None => {}
                },
                (3, 0) => self.next_cpu(),
                (3, 1) => return Action::Sleep,
                (3, 2) => return Action::Quit,
                _ => {}
            },
            _ => return Action::None,
        }
        hw::play("nav");
        self.draw();
        Action::None
    }

    /// Volume keys work in the menu too; show the change.
    pub fn levels_changed(&mut self) {
        self.draw();
    }

    fn row0_buttons(&self) -> usize {
        self.shot.is_some() as usize + self.is_rom as usize
    }

    fn row0_kind(&self, i: usize) -> Option<Row0> {
        let mut v = Vec::new();
        if self.shot.is_some() {
            v.push(Row0::Shot);
        }
        if self.is_rom {
            v.push(Row0::Filter);
        }
        v.get(i.wrapping_sub(1)).copied()
    }

    /// The game's picture as it was when the menu opened, into the Screenshots folder.
    fn screenshot(&mut self) {
        let Some(s) = &self.shot else { return };
        let dir = crate::folders::path(crate::folders::Folder::Shots);
        let _ = std::fs::create_dir_all(&dir);
        let name: String = self.title.chars().filter(|c| c.is_alphanumeric() || *c == ' ' || *c == '-').collect();
        let name = if name.trim().is_empty() { "LeafyUI".to_string() } else { name.trim().to_string() };
        let p = dir.join(format!("{name} {}.png", stamp()));
        let mut rgb = Vec::with_capacity(s.px.len() * 3);
        for &px in &s.px {
            rgb.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, px as u8]);
        }
        let ok = image::save_buffer(&p, &rgb, s.w as u32, s.h as u32, image::ColorType::Rgb8).is_ok();
        crate::logln!("game menu: screenshot {} {}", p.display(), if ok { "ok" } else { "failed" });
        self.note = Some(if ok { t!("ingame.shot_saved").to_string() } else { t!("ingame.shot_failed").to_string() });
    }

    fn next_filter(&mut self) {
        const F: [&str; 4] = ["none", "lcd", "crt", "smooth"];
        let mut cur = String::new();
        theme::update_settings(|s| {
            let i = F.iter().position(|f| *f == s.emu_filter).unwrap_or(0);
            s.emu_filter = F[(i + 1) % F.len()].to_string();
            cur = s.emu_filter.clone();
        });
        self.note = Some(format!("{}: {}", t!("set.emu_filter"), t!(&format!("emu.filter.{cur}"))));
    }

    fn next_cpu(&mut self) {
        let i = CPU.iter().position(|c| c.0 == self.cpu).unwrap_or(1);
        self.cpu = CPU[(i + 1) % 3].0.to_string();
        hw::cpu_profile(&self.cpu);
        // remember it for this game
        if !self.game_id.is_empty() {
            let p = paths().meta.join(&self.game_id).join("state.txt");
            let mut st = Kv::load(&p);
            st.set("cpu", &self.cpu);
            let _ = st.save(&p);
            crate::library::invalidate_index();
        }
    }

    /// The same look as the quick settings panel: one sheet, M3 sliders, tiles.
    fn draw(&mut self) {
        let th = self.th.clone();
        let nb = self.row0_buttons() as i32;
        let kinds: Vec<Option<Row0>> = (1..=nb as usize).map(|i| self.row0_kind(i)).collect();
        let fb = &mut self.fb;
        fb.copy_from(&self.bg);
        let st = theme::settings();
        let p = rect(8, 8, W - 16, 372);
        w::panel4(fb, p, w::rads([24.0, 24.0, 32.0, 32.0]), alpha(th.sc, 215));
        let x = p.x + 20;
        let iw = p.w - 40;
        // header: icon, title and "paused"; the clock and the battery on the right
        let mut tx = x;
        if let Some(icon) = &self.icon {
            let s = 56;
            let ir = rect(x, p.y + 20, s, s);
            if icon.w == s && icon.h == s {
                fb.blit(icon, ir.x, ir.y, 255);
            } else {
                let sc = icon.scaled(s, s);
                fb.blit(&sc, ir.x, ir.y, 255);
            }
            tx += s + 14;
        }
        let (pct, chg) = hw::battery();
        let bw = w::battery_width(0, pct, chg);
        w::battery(fb, p.x + p.w - 22 - bw, p.y + 30, pct, chg, 0, st.low_battery, &th);
        let clock = crate::ui::clock_str(&st);
        let cw = text::measure(Face::Title, 16, &clock);
        let (_, _, _, cap) = text::metrics(Face::Title, 16);
        text::draw_base(fb, Face::Title, 16, p.x + p.w - 34 - bw - cw, p.y + 30 + cap / 2, &clock, th.on_surface_variant, 0);
        text::draw_base(fb, Face::Headline, 24, tx, p.y + 44, &self.title, th.on_surface, p.x + p.w - 60 - bw - cw - tx);
        match &self.note {
            Some(n) => w::chip(fb, tx, p.y + 52, ic::CHECK_CIRCLE, n, th.tertiary_container, th.on_tertiary_container),
            None => {
                let cw = w::chip(fb, tx, p.y + 52, ic::PAUSE, t!("ingame.paused"), th.secondary_container, th.on_secondary_container);
                // Leafcia's berries from this game session
                if st.pet {
                    let n = crate::pet::session_berries();
                    w::chip(fb, tx + cw + 6, p.y + 52, ic::PETS, &t!("pet.session", n), th.tertiary_container, th.on_tertiary_container);
                }
                cw
            }
        };
        // resume: the big pill
        // round buttons after it: screenshot, filter (ROM games)
        let r0 = rect(x, p.y + 96, iw - nb * 64, 56);
        for i in 0..nb as usize {
            let br = rect(r0.x + r0.w + 8 + i as i32 * 64, r0.y, 56, 56);
            let icon = match kinds[i] {
                Some(Row0::Shot) => ic::PHOTO_CAMERA,
                _ => ic::GRID_ON,
            };
            let sel = self.row == 0 && self.col0 == i + 1;
            if sel {
                fb.ring(br.inset(-4), 32.0, 3.0, th.on_surface);
            }
            w::panel(fb, br, 28.0, if sel { th.secondary } else { alpha(th.sc_highest, if th.dark { 190 } else { 220 }) });
            text::icon(fb, true, 26, br.cx(), br.cy(), icon, if sel { th.on_secondary } else { th.on_surface });
        }
        let on0 = self.row == 0 && self.col0 == 0;
        let (bg, fg) = if on0 { (th.primary, th.on_primary) } else { (th.primary_container, th.on_primary_container) };
        if on0 {
            fb.ring(r0.inset(-4), w::rad_btn(28.0).min(28.0) + 4.0, 3.0, th.on_surface);
        }
        w::button(fb, r0, t!("ingame.resume"), Some(ic::PLAY_ARROW), bg, fg, 0.0, false, &th);
        // sliders, as in quick settings
        w::tile_slider(fb, rect(x, p.y + 164, iw, 56), hw::brightness_level() as f32 / 10.0, ic::LIGHT_MODE, false, self.row == 1, 0.0, &th);
        let vol = hw::volume_level();
        w::tile_slider(fb, rect(x, p.y + 228, iw, 56), vol as f32 / 20.0, if vol == 0 { ic::VOLUME_OFF } else { ic::VOLUME_UP }, false, self.row == 2, 0.0, &th);
        // tiles: performance, sleep, quit
        let gap = 8;
        let tw = (iw - 2 * gap) / 3;
        let cpu_name = t!(CPU.iter().find(|c| c.0 == self.cpu).map(|c| c.1).unwrap_or("cpu.balanced"));
        let tiles: [(char, &str, &str); 3] = [(ic::SPEED, t!("gmenu.cpu"), cpu_name), (ic::BEDTIME, t!("power.sleep"), ""), (ic::LOGOUT, t!("ingame.quit"), "")];
        for (i, (icon, label, sub)) in tiles.iter().enumerate() {
            let r = rect(x + i as i32 * (tw + gap), p.y + 296, tw, 56);
            let sel = self.row == 3 && self.col == i;
            let (bg, fg) = if i == 2 { (th.error_container, th.on_error_container) } else { (alpha(th.sc_highest, if th.dark { 190 } else { 220 }), th.on_surface) };
            let rad = w::rad(18.0);
            if sel {
                fb.ring(r.inset(-4), rad + 4.0, 3.0, th.on_surface);
            }
            w::panel(fb, r, rad, bg);
            tile(fb, r, *icon, label, sub, fg);
        }
        // hints
        let hints = [("A", t!("common.select")), ("B", t!("ingame.resume")), ("◀▶", t!("common.adjust"))];
        let hw_ = w::hints_bar_width(&hints);
        let hr = rect((W - hw_) / 2, H - 12 - w::HINT_H, hw_, w::HINT_H);
        w::panel(fb, hr, w::rad(w::HINT_RADIUS), alpha(th.sc_high, 230));
        w::hints_content(fb, hr, &hints, &th);
        self.disp.present(&self.fb);
    }
}

fn tile(fb: &mut Surface, r: Rect, icon: char, label: &str, sub: &str, fg: u32) {
    w::icon_circle(fb, r.x + 30, r.cy(), 38, icon, alpha(fg, 36), fg);
    if sub.is_empty() {
        let (_, _, _, cap) = text::metrics(Face::Title, 15);
        text::draw_base(fb, Face::Title, 15, r.x + 58, r.cy() + cap / 2, label, fg, r.w - 64);
    } else {
        text::draw_base(fb, Face::Title, 15, r.x + 58, r.y + 25, label, fg, r.w - 64);
        text::draw_base(fb, Face::Body, 13, r.x + 58, r.y + 43, sub, alpha(fg, 205), r.w - 64);
    }
}
