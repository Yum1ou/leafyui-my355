//! Home screen: four layouts (row on top, row at the bottom, grid, list),
//! game backgrounds, icon loading/prefetch, the game options sheet.
use std::rc::Rc;

use super::{App, Bd, Dialog, Act, Overlay, Screen};
use crate::anim::{self, Anim};
use crate::gfx::{alpha, radii, rect, Rect, Surface};
use crate::icons as ic;
use crate::input::Key;
use crate::library::{self, ICON_BIG, ICON_SHEET, ICON_SMALL};
use crate::text::{self, Face};
use crate::theme::AnimMode;
use crate::util::{now_epoch, now_ms, paths, write_str};
use crate::widgets as w;
use crate::{hw, H, W};

const ROW_TOP_Y: i32 = 58;
const ROW_BOTTOM_Y: i32 = 284;
const GRID_COLS: usize = 5;
/// bubbles: a page of 3-4-3 round icons, pages scroll up and down
const BUBBLES: usize = 10;
const BUBBLE_SLOTS: [(i32, i32); BUBBLES] = [(180, 118), (320, 118), (460, 118), (110, 226), (250, 226), (390, 226), (530, 226), (180, 334), (320, 334), (460, 334)];
const GRID_ICON: i32 = ICON_SMALL;
const GRID_GAP: i32 = 14;
const GRID_PITCH: i32 = GRID_ICON + 20;
const GRID_TOP: i32 = 60;
const GRID_BOTTOM: i32 = 354;
const LIST_TOP: i32 = 58;
const LIST_PITCH: i32 = 62;
const LIST_BOTTOM: i32 = 424;

pub fn ago(t: i64) -> String {
    if t <= 0 {
        return t!("played.never").to_string();
    }
    let d = (now_epoch() - t).max(0);
    if d < 3600 {
        t!("played.now").to_string()
    } else if d < 86400 {
        crate::i18n::plural("played.hours", d / 3600)
    } else if d < 2 * 86400 {
        t!("played.yesterday").to_string()
    } else {
        crate::i18n::plural("played.days", d / 86400)
    }
}

pub fn playtime(s: i64) -> String {
    if s < 60 {
        t!("time.lt_minute").to_string()
    } else if s < 3600 {
        t!("time.min", s / 60)
    } else {
        t!("time.h_min", s / 3600, (s % 3600) / 60)
    }
}

impl App {
    fn layout(&self) -> &str {
        match self.st.home_layout.as_str() {
            "row_bottom" | "grid" | "list" | "carousel" | "stack" | "orbit" | "coverflow" | "bubbles" => &self.st.home_layout,
            _ => "row",
        }
    }

    /// Icon path for the size it's drawn at (exact prerendered size if possible).
    pub(super) fn icon_for(&self, gi: usize, size: i32) -> Option<std::path::PathBuf> {
        let s = if size >= (ICON_BIG + ICON_SMALL) / 2 { ICON_BIG } else if size > ICON_SHEET + 8 { ICON_SMALL } else { ICON_SHEET };
        self.games.get(gi)?.icon_path(s)
    }

    /// Plain alpha blit at native size; bilinear only mid-animation.
    pub(super) fn draw_icon(&mut self, fb: &mut Surface, gi: usize, r: Rect, dim: i32) {
        let th = self.th.clone();
        if self.st.icon_style == "themed" {
            w::themed_icon(fb, r, &self.games[gi].title, &th);
            return;
        }
        let plain = self.st.icon_style == "art" && self.st.icon_shape == "rounded";
        match self.icon_for(gi, r.w) {
            Some(p) if !plain => match self.assets.get(&p) {
                Some(img) => {
                    let key = format!("{}|{}|{}|{}|{:08x}", p.display(), r.w, self.st.icon_style, self.st.icon_shape, th.primary);
                    if !self.icon_fx.contains_key(&key) {
                        if self.icon_fx.len() > 48 {
                            self.icon_fx.clear();
                        }
                        let s = w::styled_icon(&img, r.w, &self.st.icon_style, &self.st.icon_shape, &th);
                        self.icon_fx.insert(key.clone(), Rc::new(s));
                    }
                    let s = self.icon_fx[&key].clone();
                    fb.blit(&s, r.x, r.y, dim);
                }
                None => fb.rrect1(r, w::icon_radius(r.w), alpha(th.sc_highest, 200)),
            },
            Some(p) => match self.assets.get(&p) {
                Some(img) if img.w == r.w && img.h == r.h => fb.blit(&img, r.x, r.y, dim),
                Some(img) => fb.blit_scaled_rr(&img, r, radii(w::icon_radius(r.w)), dim),
                None => fb.rrect1(r, w::icon_radius(r.w), alpha(th.sc_highest, 200)),
            },
            None => {
                let g = &self.games[gi];
                w::letter_icon(fb, r, &g.title, &g.id, &th);
            }
        }
    }

    /// Load what the first frame shows before showing it (no pop-in).
    pub(super) fn warm_visible(&mut self) {
        let sel = self.sel;
        for i in sel.saturating_sub(5)..(sel + 10).min(self.games.len()) {
            let size = if i == sel { ICON_BIG } else { ICON_SMALL };
            if let Some(p) = self.icon_for(i, size) {
                self.assets.get_sync(&p);
            }
        }
        if let (Some(gi), true) = (self.cur_game(), self.st.home_bg_art) {
            if let (Some(a), Some(b)) = (self.games[gi].bg_path(false), self.games[gi].bg_path(true)) {
                self.assets.get_sync(&a);
                self.assets.get_sync(&b);
            }
        }
        self.bg_key.clear();
        self.update_bg(true);
    }

    /// Queue what the user will probably look at next.
    pub(super) fn prefetch(&mut self) {
        let sel = self.sel;
        let n = self.games.len();
        let mut want = Vec::new();
        let (lo, hi) = match self.layout() {
            "grid" => (sel.saturating_sub(GRID_COLS * 2), (sel + GRID_COLS * 3).min(n)),
            "list" => (sel.saturating_sub(7), (sel + 8).min(n)),
            _ => (sel.saturating_sub(3), (sel + 9).min(n)),
        };
        let list = self.layout() == "list";
        for i in lo..hi {
            if let Some(p) = self.icon_for(i, if list { ICON_SHEET } else { ICON_SMALL }) {
                want.push(p);
            }
            if i + 1 >= sel && i <= sel + 1 {
                if let Some(p) = self.icon_for(i, ICON_BIG) {
                    want.push(p);
                }
            }
            if i == sel {
                if let Some(p) = self.icon_for(i, ICON_SHEET) {
                    want.push(p);
                }
            }
        }
        if self.st.home_bg_art {
            for d in [1i64, -1, 2] {
                let i = sel as i64 + d;
                if i >= 0 && (i as usize) < n {
                    let g = &self.games[i as usize];
                    if let (Some(a), Some(b)) = (g.bg_path(false), g.bg_path(true)) {
                        want.push(a);
                        want.push(b);
                    }
                }
            }
        }
        self.assets.want(&want);
    }

    // ------------------------------------------------------------------ background
    /// Background for the selection: debounced while scrolling, loaded
    /// asynchronously, scrim composed once, crossfaded.
    pub(super) fn update_bg(&mut self, now: bool) {
        let want = match (self.cur_game(), self.st.home_bg_art) {
            (Some(i), true) if self.games[i].has_art => Some(i),
            _ => None,
        };
        let key = want.map(|i| self.games[i].id.clone()).unwrap_or_else(|| "@wall".into());
        if key == self.bg_key {
            self.bg_pending = None;
            return;
        }
        if !now {
            self.bg_due = now_ms() + 120;
            return;
        }
        self.bg_due = 0;
        match want {
            None => {
                let (a, b) = (self.wall_home.clone(), self.wall_blur.clone());
                self.bg_pending = None;
                self.set_bg(key, a, b);
            }
            Some(i) => {
                let g = &self.games[i];
                let (pa, pb) = (g.bg_path(false).unwrap(), g.bg_path(true).unwrap());
                self.bg_pending = Some((key, pa, pb));
                self.poll_bg();
            }
        }
    }

    pub(super) fn poll_bg(&mut self) {
        let Some((key, pa, pb)) = self.bg_pending.clone() else { return };
        if let Some((a, b)) = self.composed.get(&key).cloned() {
            self.bg_pending = None;
            self.set_bg(key, a, b);
            return;
        }
        let a = self.assets.get(&pa);
        let b = self.assets.get(&pb);
        if let (Some(a), Some(b)) = (a, b) {
            self.bg_pending = None;
            // scrim follows theme + layout, so it's composed here, once per image
            let mut c = Surface::new(W, H);
            c.copy_from(&a);
            crate::installer::home_scrim(&mut c, &self.th, &self.st.home_layout, self.st.row_shadow);
            let c = Rc::new(c);
            if self.composed.len() > 6 {
                self.composed.clear();
            }
            self.composed.insert(key.clone(), (c.clone(), b.clone()));
            self.set_bg(key, c, b);
        } else if self.assets.is_cached(&pa) && self.assets.is_cached(&pb) {
            self.bg_pending = None;
            let (a, b) = (self.wall_home.clone(), self.wall_blur.clone());
            self.set_bg("@wall".into(), a, b);
        }
    }

    fn set_bg(&mut self, key: String, bg: Rc<Surface>, blur: Rc<Surface>) {
        if !self.bg_key.is_empty() && anim::mode() != AnimMode::Off {
            self.bg_old = Some(self.bg.clone());
            self.bg_fade.snap(0.0);
            self.bg_fade.to(1.0);
        } else {
            self.bg_old = None;
            self.bg_fade.snap(1.0);
        }
        self.bg = bg;
        self.bg_blur = blur;
        self.bg_key = key;
        self.dirty = true;
    }

    // ------------------------------------------------------------------ actions
    pub(super) fn launch(&mut self, gi: usize, force: bool) {
        let g = &self.games[gi];
        if !force && !g.runtime_ok {
            self.dialog = Some(Dialog::new(
                t!("runtime.missing.title"),
                &t!("runtime.missing.body", g.runtime.join(", "), crate::folders::name(crate::folders::Folder::Ports)),
                vec![(t!("common.cancel").into(), Act::Close), (t!("runtime.launch_anyway").into(), Act::LaunchAnyway(gi))],
            ));
            self.open_dialog();
            hw::play("error");
            return;
        }
        let cpu = if g.cpu.is_empty() { self.st.cpu.clone() } else { g.cpu.clone() };
        let q = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
        let next = format!("ID={}\nSH={}\nCPU={}\nTITLE={}\n", q(&g.id), q(&g.sh_path().to_string_lossy()), q(&cpu), q(&g.title));
        write_str(&paths().tmp.join("next"), &next);
        write_str(&paths().tmp.join("ui_sel"), &g.id);
        hw::play("launch");
        let from = self.sel_icon_rect();
        if anim::mode() == AnimMode::Off {
            self.exit = Some(super::Exit::Launch);
        } else {
            let mut a = Anim::new(0.0, crate::anim::LAUNCH, 0.004);
            a.to(1.0);
            self.launch = Some((a, from, gi));
        }
        self.dirty = true;
    }

    fn toggle_fav(&mut self, gi: usize) {
        let g = &mut self.games[gi];
        g.fav = !g.fav;
        g.save_state();
        let msg = if g.fav { t!("fav.added") } else { t!("fav.removed") };
        hw::play("select");
        self.toast(msg);
    }

    fn move_sel(&mut self, d: i32) {
        let n = self.games.len() as i32;
        if n == 0 {
            return;
        }
        let ns = (self.sel as i32 + d).clamp(0, n - 1) as usize;
        if ns != self.sel {
            self.sel = ns;
            self.sel_anim.to(ns as f32);
            self.scroll_grid();
            self.update_bg(false);
            self.prefetch();
            hw::play("nav");
        }
    }

    /// Grid / list: keep the selection on screen.
    fn grid_target(&self) -> f32 {
        match self.layout() {
            "grid" => {
                let row = (self.sel / GRID_COLS) as i32;
                let rows = self.games.len().div_ceil(GRID_COLS) as i32;
                let max = ((rows - 1) * GRID_PITCH - (GRID_BOTTOM - GRID_TOP - GRID_PITCH)).max(0);
                ((row - 1).max(0) * GRID_PITCH).min(max) as f32
            }
            "bubbles" => ((self.sel / BUBBLES) as i32 * H) as f32,
            "list" => {
                let vis = (LIST_BOTTOM - LIST_TOP) / LIST_PITCH;
                let first = (self.sel as i32 - vis / 2).clamp(0, (self.games.len() as i32 - vis).max(0));
                (first * LIST_PITCH) as f32
            }
            _ => 0.0,
        }
    }
    fn scroll_grid(&mut self) {
        let t = self.grid_target();
        self.grid_scroll.to(t);
    }
    pub(super) fn snap_grid(&mut self) {
        let t = self.grid_target();
        self.grid_scroll.snap(t);
    }

    fn buttons_shown(&self) -> bool {
        self.st.show_buttons && matches!(self.layout(), "row" | "row_bottom" | "carousel" | "stack" | "orbit" | "coverflow") && self.cur_game().is_some()
    }

    pub(super) fn key_home(&mut self, k: Key, fb: &Surface) {
        if self.games.is_empty() {
            match k {
                Key::A => self.push(Screen::AddGames),
                Key::Start => self.open_settings(),
                _ => {}
            }
            return;
        }
        let layout = self.layout().to_string();
        let on_buttons = self.home_focus > 0;
        match k {
            Key::Left if on_buttons => {
                if self.home_focus > 1 {
                    self.home_focus -= 1;
                    hw::play("nav");
                }
            }
            Key::Right if on_buttons => {
                if self.home_focus < 3 {
                    self.home_focus += 1;
                    hw::play("nav");
                }
            }
            Key::Left => self.move_sel(-1),
            Key::Right => self.move_sel(1),
            Key::Up | Key::Down if layout == "grid" => self.move_sel(if k == Key::Up { -(GRID_COLS as i32) } else { GRID_COLS as i32 }),
            Key::Up | Key::Down if layout == "list" => self.move_sel(if k == Key::Up { -1 } else { 1 }),
            Key::Up | Key::Down if layout == "bubbles" => {
                let to = self.bubble_vertical(self.sel, k == Key::Down);
                self.move_sel(to as i32 - self.sel as i32)
            }
            Key::Down | Key::Up => {
                // row layouts: down goes to the buttons (row on top), up for row at the bottom
                let to_buttons = (k == Key::Down) == (layout != "row_bottom");
                if to_buttons && !on_buttons && self.buttons_shown() {
                    self.home_focus = 1;
                    self.focus_anim.to(1.0);
                    hw::play("nav");
                } else if !to_buttons && on_buttons {
                    self.home_focus = 0;
                    self.focus_anim.to(0.0);
                    hw::play("nav");
                }
            }
            Key::L1 => self.move_sel(match layout.as_str() { "grid" => -(GRID_COLS as i32) * 2, "bubbles" => -(BUBBLES as i32), _ => -5 }),
            Key::R1 => self.move_sel(match layout.as_str() { "grid" => GRID_COLS as i32 * 2, "bubbles" => BUBBLES as i32, _ => 5 }),
            Key::A => {
                self.press.to(1.0);
                let gi = self.sel;
                match self.home_focus {
                    2 => self.open_game_menu(fb),
                    3 => self.toggle_fav(gi),
                    _ => self.launch(gi, false),
                }
            }
            Key::X => self.open_game_menu(fb),
            Key::Y => {
                let gi = self.sel;
                self.toggle_fav(gi)
            }
            Key::Start => self.open_settings(),
            Key::B => {
                if on_buttons {
                    self.home_focus = 0;
                    self.focus_anim.to(0.0);
                } else if self.sel != 0 {
                    self.sel = 0;
                    self.sel_anim.to(0.0);
                    self.scroll_grid();
                    self.update_bg(false);
                    self.prefetch();
                    hw::play("back");
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ drawing
    /// Row layouts: selected icon grows and stays on the left (PS5-like).
    fn row_icon_rect(&self, d: f32, top: i32) -> Rect {
        let small = ICON_SMALL as f32;
        let big = ICON_BIG as f32;
        let gap = 18.0;
        let grow = (1.0 - d.abs()).clamp(0.0, 1.0);
        let size = small + (big - small) * grow;
        let x = 28.0 + d * (small + gap) + d.clamp(0.0, 1.0) * (big - small);
        let cy = top as f32 + big / 2.0;
        rect(x.round() as i32, (cy - size / 2.0).round() as i32, size.round() as i32, size.round() as i32)
    }

    fn grid_rect(&self, i: usize) -> Rect {
        let col = (i % GRID_COLS) as i32;
        let row = (i / GRID_COLS) as i32;
        let x0 = (W - (GRID_COLS as i32 * GRID_ICON + (GRID_COLS as i32 - 1) * GRID_GAP)) / 2;
        rect(x0 + col * (GRID_ICON + GRID_GAP), GRID_TOP + row * GRID_PITCH - self.grid_scroll.v as i32, GRID_ICON, GRID_ICON)
    }

    pub(super) fn sel_icon_rect(&self) -> Rect {
        match self.layout() {
            "grid" => self.grid_rect(self.sel),
            "list" => rect(344, 60, ICON_BIG, ICON_BIG),
            "row_bottom" => self.row_icon_rect(0.0, ROW_BOTTOM_Y),
            "carousel" | "stack" | "orbit" | "coverflow" => self.carousel_rect(0.0),
            "bubbles" => self.bubble_rect(self.sel, true),
            _ => self.row_icon_rect(0.0, ROW_TOP_Y),
        }
    }

    /// Carousel: the selected game big in the middle, neighbours smaller on both sides.
    fn carousel_rect(&self, d: f32) -> Rect {
        // the prerendered sizes: no scaling once it stops
        let big = ICON_BIG as f32;
        let small = ICON_SMALL as f32;
        if self.layout() == "orbit" {
            // a ring seen from a little above: the front one big, the far side small and high
            let th = (d * 0.75).clamp(-std::f32::consts::PI, std::f32::consts::PI);
            let z = th.cos();
            let depth = ((z + 1.0) / 2.0).powi(2);
            let size = big * (0.32 + 0.68 * depth);
            let cx = W as f32 / 2.0 + 250.0 * th.sin();
            let cy = 70.0 + big / 2.0 - (1.0 - z) * 30.0;
            return rect((cx - size / 2.0).round() as i32, (cy - size / 2.0).round() as i32, size.round() as i32, size.round() as i32);
        }
        if self.layout() == "coverflow" {
            // the box of a cover: its width shrinks as it turns, see draw_coverflow
            let a = d.abs().min(1.0);
            let off = d.signum() * (a * 150.0 + (d.abs() - 1.0).max(0.0) * 46.0);
            let size = big * (1.0 - 0.12 * a);
            let cx = W as f32 / 2.0 + off;
            let cy = 66.0 + big / 2.0;
            return rect((cx - size / 2.0).round() as i32, (cy - size / 2.0).round() as i32, size.round() as i32, size.round() as i32);
        }
        if self.layout() == "stack" {
            // a fanned deck: each step back is smaller, tucked under the one before
            let a = d.abs().min(4.0);
            let size = big * (1.0 - 0.16 * a);
            let cx = W as f32 / 2.0 + d.signum() * (a * 92.0 - a * a * 6.0);
            let cy = 66.0 + big / 2.0 + a * 6.0;
            return rect((cx - size / 2.0).round() as i32, (cy - size / 2.0).round() as i32, size.round() as i32, size.round() as i32);
        }
        let grow = (1.0 - d.abs()).clamp(0.0, 1.0);
        let size = small + (big - small) * grow;
        // neighbours sit right after the big one, then at a steady pitch
        let pitch = small + 16.0;
        let off = if d.abs() <= 1.0 { d * (big / 2.0 + 16.0 + small / 2.0) } else { d.signum() * (big / 2.0 + 16.0 + small / 2.0) + (d - d.signum()) * pitch };
        let cx = W as f32 / 2.0 + off;
        let cy = 66.0 + big / 2.0;
        rect((cx - size / 2.0).round() as i32, (cy - size / 2.0).round() as i32, size.round() as i32, size.round() as i32)
    }

    /// Cover Flow: covers at the sides turned towards the middle, drawn as
    /// columns of changing height (cheap perspective), with a reflection.
    fn draw_cover(&mut self, fb: &mut Surface, gi: usize, r: Rect, d: f32, dim: i32) {
        let a = d.abs().min(1.0);
        let n = r.w;
        let mut tmp = Surface::new(n, n);
        self.draw_icon(&mut tmp, gi, rect(0, 0, n, n), 255);
        // turned: narrower, the edge towards the middle further away (shorter)
        let w_vis = ((n as f32) * (1.0 - 0.58 * a)).max(2.0) as i32;
        let near = n as f32;
        let far = n as f32 * (1.0 - 0.22 * a);
        let cx = r.x + r.w / 2;
        let x0 = cx - w_vis / 2;
        let cy = r.y + r.h / 2;
        let refl = 38;
        for c in 0..w_vis {
            let t = c as f32 / (w_vis - 1).max(1) as f32;
            // which edge is the near one: left covers face right, so their left edge is near
            let k = if d < 0.0 { t } else if d > 0.0 { 1.0 - t } else { 0.0 };
            let hh = near + (far - near) * k;
            let h = hh as i32;
            let sx = ((t * (n - 1) as f32) as i32).clamp(0, n - 1);
            let top = cy - h / 2;
            let x = x0 + c;
            if x < 0 || x >= fb.w {
                continue;
            }
            for y in 0..h {
                let sy = (y * n / h.max(1)).min(n - 1);
                let p = tmp.px[(sy * n + sx) as usize];
                if p >> 24 == 0 {
                    continue;
                }
                fb.blend_px(x, top + y, p, dim);
            }
            // reflection: the bottom of the cover, mirrored and fading out
            for y in 0..refl.min(h) {
                let sy = (n - 1 - y * n / h.max(1)).max(0);
                let p = tmp.px[(sy * n + sx) as usize];
                if p >> 24 == 0 {
                    continue;
                }
                let fade = (70 - y * 70 / refl) * dim / 255;
                fb.blend_px(x, top + h + 4 + y, p, fade);
            }
        }
        if gi == self.sel && self.home_focus == 0 && a < 0.05 {
            fb.ring(rect(x0, cy - n / 2, w_vis, n).inset(-6), w::icon_radius(n) + 6.0, 3.0, self.th.on_surface);
        }
    }

    fn bubble_rect(&self, i: usize, at_rest: bool) -> Rect {
        let (x, y) = BUBBLE_SLOTS[i % BUBBLES];
        let page = (i / BUBBLES) as i32;
        let scroll = if at_rest { page as f32 * H as f32 } else { self.grid_scroll.v };
        let s = if i == self.sel { 112 } else { ICON_SMALL };
        let cy = y + page * H - scroll as i32;
        rect(x - s / 2, cy - s / 2, s, s)
    }

    /// Up/down between bubble rows: the nearest bubble in the next row (on the next page past the edge).
    fn bubble_vertical(&self, i: usize, down: bool) -> usize {
        let n = self.games.len();
        let slot = i % BUBBLES;
        let page = i / BUBBLES;
        let row = |s: usize| if s < 3 { 0 } else if s < 7 { 1 } else { 2 };
        let r = row(slot);
        let (tp, tr) = match (r, down) {
            (2, true) => (page + 1, 0),
            (0, false) if page > 0 => (page - 1, 2),
            (0, false) => return i,
            (r, true) => (page, r + 1),
            (r, false) => (page, r - 1),
        };
        let x = BUBBLE_SLOTS[slot].0;
        let best = (0..BUBBLES)
            .filter(|&s| row(s) == tr && tp * BUBBLES + s < n)
            .min_by_key(|&s| (BUBBLE_SLOTS[s].0 - x).abs())
            .map(|s| tp * BUBBLES + s);
        best.unwrap_or(if down { n - 1 } else { i })
    }

    /// Bubbles (like a handheld's home of round icons): pages of 3-4-3,
    /// page dots on the right, the selected game's name below.
    fn draw_bubbles(&mut self, fb: &mut Surface) {
        let th = self.th.clone();
        let page = self.sel / BUBBLES;
        let lo = page.saturating_sub(1) * BUBBLES;
        let hi = ((page + 2) * BUBBLES).min(self.games.len());
        let shape = std::mem::replace(&mut self.st.icon_shape, "circle".to_string());
        for i in lo..hi {
            let r = self.bubble_rect(i, false);
            if r.y > H || r.y + r.h < 0 {
                continue;
            }
            if i == self.sel && self.home_focus == 0 {
                fb.ring(r.inset(-6), r.w as f32 / 2.0 + 6.0, 3.0, th.on_surface);
            }
            // every kind of icon (art, letter, themed) cut to a circle
            let mut tmp = Surface::new(r.w, r.h);
            self.draw_icon(&mut tmp, i, rect(0, 0, r.w, r.h), 255);
            fb.blit_scaled_rr(&tmp, r, radii(r.w as f32 / 2.0), 255);
            // a soft rim: a bubble, not a flat disc
            fb.ring(r, r.w as f32 / 2.0, 1.5, alpha(0xFFFFFFFF, 70));
            if self.games[i].fav {
                self.fav_badge(fb, r);
            }
        }
        self.st.icon_shape = shape;
        // page dots
        let pages = self.games.len().div_ceil(BUBBLES);
        if pages > 1 {
            let x = W - 22;
            let y0 = H / 2 - (pages as i32 * 16) / 2;
            for p in 0..pages {
                let on = p == page;
                let s = if on { 10 } else { 6 };
                fb.rrect1(rect(x - s / 2, y0 + p as i32 * 16 + 8 - s / 2, s, s), s as f32 / 2.0, if on { th.primary } else { alpha(th.on_surface, 110) });
            }
        }
        let g = &self.games[self.sel];
        let title = g.title.clone();
        let tw = text::measure(Face::Title, 20, &title).min(W - 80);
        let tr = rect((W - tw) / 2 - 18, 392, tw + 36, 36);
        w::panel(fb, tr, 18.0, alpha(th.sc_high, 220));
        text::draw_base(fb, Face::Title, 20, (W - tw) / 2, 417, &title, th.on_surface, W - 80);
    }

    fn draw_carousel(&mut self, fb: &mut Surface) {
        let th = self.th.clone();
        let sv = self.sel_anim.v;
        let lo = (sv.floor() as i32 - 4).max(0) as usize;
        let hi = ((sv.ceil() as i32 + 5).max(0) as usize).min(self.games.len());
        // far ones first, so the big one is drawn on top
        let mut order: Vec<usize> = (lo..hi).collect();
        order.sort_by(|a, b| (*b as f32 - sv).abs().partial_cmp(&(*a as f32 - sv).abs()).unwrap());
        for i in order {
            let d = i as f32 - sv;
            let r = self.carousel_rect(d);
            if r.x > W || r.x + r.w < 0 {
                continue;
            }
            if i == self.sel && self.home_focus == 0 {
                fb.ring(r.inset(-6), w::icon_radius(r.w) + 6.0, 3.0, th.on_surface);
            }
            let dim = match self.layout() {
                "stack" => 255.0 - d.abs().min(3.0) * 62.0,
                "orbit" => 255.0 - (1.0 - (d * 0.75).clamp(-3.14, 3.14).cos()) * 80.0,
                _ => 255.0 - d.abs().min(3.0) * 40.0,
            } as i32;
            if self.layout() == "coverflow" {
                self.draw_cover(fb, i, r, d, dim);
                continue;
            }
            self.draw_icon(fb, i, r, dim);
            if self.games[i].fav && r.w > 110 {
                self.fav_badge(fb, r);
            }
        }
        if self.st.motion_blur {
            let v = self.sel_anim.velocity().abs() * 130.0;
            let k = self.st.motion_blur_amt.clamp(5, 100) as f32 / 50.0;
            let rad = (v * k / 400.0).min(14.0 * k) as i32;
            if rad >= 2 {
                fb.hblur_region(rect(0, 56, W, ICON_BIG + 12), rad);
            }
        }
        let gi = self.sel;
        let g = self.games[gi].clone();
        let sub = self.sub_line(gi);
        let tw = text::measure(Face::Headline, 30, &g.title).min(W - 64);
        text::draw_base(fb, Face::Headline, 30, (W - tw) / 2, 248, &g.title, th.on_surface, W - 64);
        let mut y = 254;
        if !sub.is_empty() {
            let sw = text::measure(Face::Body, 15, &sub).min(W - 64);
            text::draw_base(fb, Face::Body, 15, (W - sw) / 2, 276, &sub, th.on_surface_variant, W - 64);
            y = 286;
        }
        y += self.chips(fb, (W - 300) / 2, y + 2, gi);
        if self.buttons_shown() {
            let pw = w::button_width(t!("home.play"), true).max(140);
            let total = pw + 14 + 52 + 12 + 52;
            self.draw_buttons(fb, (W - total) / 2, y + 14, gi);
        }
    }

    pub(super) fn draw_home(&mut self, fb: &mut Surface) {
        match &self.bg_old {
            Some(old) if self.bg_fade.active() => {
                let (o, n) = (old.clone(), self.bg.clone());
                fb.mix_from(&o, &n, self.bg_fade.v);
            }
            _ => fb.copy_from(&self.bg),
        }
        if self.bg_key == "@wall" {
            if let Some(l) = self.live.as_mut() {
                l.draw(fb);
            }
        }
        self.draw_status(fb);
        if self.games.is_empty() {
            return self.draw_empty(fb);
        }
        match self.layout() {
            "grid" => self.draw_grid(fb),
            "list" => self.draw_list(fb),
            "row_bottom" => self.draw_row(fb, true),
            "carousel" | "stack" | "orbit" | "coverflow" => self.draw_carousel(fb),
            "bubbles" => self.draw_bubbles(fb),
            _ => self.draw_row(fb, false),
        }
        let mut hints: Vec<(&str, &str)> = vec![("A", t!("home.play")), ("X", t!("home.options")), ("Y", t!("home.favorite"))];
        hints.push(("MENU", t!("home.menu")));
        self.draw_hints(fb, &hints, Bd::Home);
    }

    fn fav_badge(&self, fb: &mut Surface, r: Rect) {
        let th = &self.th;
        let b = rect(r.x + r.w - 30, r.y + 6, 24, 24);
        fb.rrect1(b, 12.0, th.tertiary_container);
        text::icon(fb, true, 15, b.cx(), b.cy(), ic::FAVORITE, th.on_tertiary_container);
    }

    /// Second line under the title: genre · last played (each can be hidden).
    fn sub_line(&self, gi: usize) -> String {
        let g = &self.games[gi];
        let mut parts = Vec::new();
        if self.st.show_genre {
            parts.push(if g.genres.is_empty() { t!("home.port").to_string() } else { g.genres.clone() });
        }
        if self.st.show_last {
            parts.push(ago(g.last));
        }
        parts.join("  ·  ")
    }

    /// Status chips (missing runtime, game files needed). Returns the height used.
    fn chips(&self, fb: &mut Surface, x: i32, y: i32, gi: usize) -> i32 {
        let th = &self.th;
        let g = &self.games[gi];
        let mut cx = x;
        let mut any = false;
        if !g.runtime_ok {
            cx += w::chip(fb, cx, y, ic::EXTENSION, t!("home.no_runtime"), th.error_container, th.on_error_container) + 8;
            any = true;
        }
        if g.needs_files() {
            w::chip(fb, cx, y, ic::FOLDER_OPEN, t!("home.needs_files"), th.secondary_container, th.on_secondary_container);
            any = true;
        }
        if any {
            36
        } else {
            0
        }
    }

    /// Play / ⋯ / ♥ — focused one solid, the others see-through.
    fn draw_buttons(&mut self, fb: &mut Surface, x: i32, by: i32, gi: usize) {
        let th = self.th.clone();
        let focus = self.home_focus;
        let morph = self.press.v;
        let fav = self.games[gi].fav;
        let soft = |c: u32| alpha(c, 70);
        let play = t!("home.play");
        let pw = w::button_width(play, true).max(140);
        let (bg, fg) = if focus == 1 || focus == 0 { (th.primary, th.on_primary) } else { (soft(th.primary), th.on_surface) };
        let (bg, fg) = if focus == 0 { (alpha(th.primary, 215), fg) } else { (bg, fg) };
        w::button(fb, rect(x, by, pw, 52), play, Some(ic::PLAY_ARROW), bg, fg, if focus <= 1 { morph } else { 0.0 }, focus == 1, &th);
        let more = rect(x + pw + 14, by, 52, 52);
        let (bg, fg) = if focus == 2 { (th.secondary_container, th.on_secondary_container) } else { (soft(th.secondary_container), th.on_surface) };
        w::icon_button(fb, more, ic::MORE_HORIZ, true, bg, fg, if focus == 2 { 1.0 } else { 0.0 }, &th);
        let heart = rect(more.x + 64, by, 52, 52);
        let base = if fav { th.tertiary_container } else { th.secondary_container };
        let (bg, fg) = if focus == 3 { (base, if fav { th.on_tertiary_container } else { th.on_secondary_container }) } else { (soft(base), if fav { th.tertiary } else { th.on_surface }) };
        w::icon_button(fb, heart, ic::FAVORITE, fav, bg, fg, if focus == 3 { 1.0 } else { 0.0 }, &th);
    }

    fn draw_row(&mut self, fb: &mut Surface, bottom: bool) {
        let th = self.th.clone();
        let top = if bottom { ROW_BOTTOM_Y } else { ROW_TOP_Y };
        let sv = self.sel_anim.v;
        let first = (sv.floor() as i32 - 1).max(0) as usize;
        for i in first..self.games.len() {
            let d = i as f32 - sv;
            let r = self.row_icon_rect(d, top);
            if r.x > W {
                break;
            }
            if r.x + r.w < -10 {
                continue;
            }
            if i == self.sel && self.home_focus == 0 {
                fb.ring(r.inset(-6), w::icon_radius(r.w) + 6.0, 3.0, th.on_surface);
            }
            let dim = if i == self.sel { 255 } else { 200 };
            self.draw_icon(fb, i, r, dim);
            if self.games[i].fav && r.w > 60 {
                self.fav_badge(fb, r);
            }
        }
        if self.st.motion_blur {
            let v = self.sel_anim.velocity().abs() * (ICON_SMALL + 18) as f32; // px/s
            let k = self.st.motion_blur_amt.clamp(5, 100) as f32 / 50.0; // 50 = as designed
            let rad = (v * k / 400.0).min(14.0 * k) as i32;
            if rad >= 2 {
                fb.hblur_region(rect(0, top - 6, W, ICON_BIG + 12), rad);
            }
        }
        let gi = self.sel;
        let x = 32;
        let g = self.games[gi].clone();
        let sub = self.sub_line(gi);
        let hint_top = if self.st.show_hints { H - 12 - w::HINT_H } else { H - 8 };
        if !bottom {
            text::draw_base(fb, Face::Headline, 34, x, 244, &g.title, th.on_surface, W - 2 * x);
            let mut y = 250;
            if !sub.is_empty() {
                text::draw_base(fb, Face::Body, 15, x, 272, &sub, th.on_surface_variant, W - 2 * x);
                y = 284;
            }
            y += self.chips(fb, x, y + 2, gi);
            if self.buttons_shown() {
                let by = y + 12;
                self.draw_buttons(fb, x, by, gi);
                y = by + 52;
            }
            if self.st.show_desc && !g.desc.is_empty() {
                let dy = y + 16;
                let lines = ((hint_top - 16 - dy) / 21).clamp(0, 4);
                if lines > 0 {
                    text::wrap(Some(fb), Face::Body, 15, x, dy, W - 2 * x, lines, 21, &g.desc, th.on_surface_variant);
                }
            }
        } else {
            text::draw_base(fb, Face::Headline, 34, x, 98, &g.title, th.on_surface, W - 2 * x);
            let mut y = 104;
            if !sub.is_empty() {
                text::draw_base(fb, Face::Body, 15, x, 126, &sub, th.on_surface_variant, W - 2 * x);
                y = 138;
            }
            y += self.chips(fb, x, y + 2, gi);
            let btn_y = top - 18 - 52;
            if self.st.show_desc && !g.desc.is_empty() {
                let limit = if self.buttons_shown() { btn_y - 14 } else { top - 16 };
                let lines = ((limit - y - 8) / 21).clamp(0, 3);
                if lines > 0 {
                    text::wrap(Some(fb), Face::Body, 15, x, y + 8, W - 2 * x, lines, 21, &g.desc, th.on_surface_variant);
                }
            }
            if self.buttons_shown() {
                self.draw_buttons(fb, x, btn_y, gi);
            }
        }
    }

    fn draw_grid(&mut self, fb: &mut Surface) {
        let th = self.th.clone();
        fb.set_clip(rect(0, GRID_TOP - 10, W, GRID_BOTTOM - GRID_TOP + 10));
        for i in 0..self.games.len() {
            let r = self.grid_rect(i);
            if r.y > GRID_BOTTOM || r.y + r.h < GRID_TOP - 10 {
                continue;
            }
            if i == self.sel {
                fb.ring(r.inset(-5), w::icon_radius(r.w) + 5.0, 3.0, th.on_surface);
            }
            self.draw_icon(fb, i, r, if i == self.sel { 255 } else { 215 });
            if self.games[i].fav {
                self.fav_badge(fb, r);
            }
        }
        fb.reset_clip();
        let gi = self.sel;
        let title = self.games[gi].title.clone();
        let sub = self.sub_line(gi);
        let base = if self.st.show_hints { 386 } else { 420 };
        text::draw_base(fb, Face::Headline, 26, 32, base, &title, th.on_surface, W - 64);
        if !sub.is_empty() {
            text::draw_base(fb, Face::Body, 14, 32, base + 22, &sub, th.on_surface_variant, W - 64);
        }
    }

    fn draw_list(&mut self, fb: &mut Surface) {
        let th = self.th.clone();
        let scroll = self.grid_scroll.v as i32;
        let lx = 20;
        let lw = 304;
        fb.set_clip(rect(0, LIST_TOP - 4, W, LIST_BOTTOM - LIST_TOP + 8));
        for i in 0..self.games.len() {
            let y = LIST_TOP + i as i32 * LIST_PITCH - scroll;
            if y > LIST_BOTTOM || y + LIST_PITCH < LIST_TOP {
                continue;
            }
            let r = rect(lx, y, lw, LIST_PITCH - 4);
            let sel = i == self.sel;
            if sel {
                w::panel(fb, r, w::rad(18.0), alpha(th.primary_container, 235));
            }
            let ir = rect(r.x + 3, r.y + 1, ICON_SHEET, ICON_SHEET);
            self.draw_icon(fb, i, ir, 255);
            let fg = if sel { th.on_primary_container } else { th.on_surface };
            let (_, _, _, cap) = text::metrics(Face::Title, 16);
            text::draw_base(fb, Face::Title, 16, r.x + 72, r.cy() + cap / 2, &self.games[i].title, fg, r.w - 84);
        }
        fb.reset_clip();
        // details of the selection
        let gi = self.sel;
        let px = 348;
        let pw = W - px - 24;
        let big = rect(px, 60, ICON_BIG, ICON_BIG);
        self.draw_icon(fb, gi, big, 255);
        let g = self.games[gi].clone();
        let sub = self.sub_line(gi);
        let mut y = 222;
        let lines = text::wrap(Some(fb), Face::Headline, 24, px, y - 20, pw, 2, 28, &g.title, th.on_surface);
        y += (lines - 1) * 28 + 8;
        if !sub.is_empty() {
            let n = text::wrap(Some(fb), Face::Body, 14, px, y, pw, 2, 19, &sub, th.on_surface_variant);
            y += n * 19 + 6;
        }
        if self.st.show_desc && !g.desc.is_empty() {
            let bottom = if self.st.show_hints { H - 12 - w::HINT_H - 14 } else { H - 12 };
            let lines = ((bottom - y) / 20).clamp(0, 6);
            if lines > 0 {
                text::wrap(Some(fb), Face::Body, 14, px, y + 4, pw, lines, 20, &g.desc, th.on_surface_variant);
            }
        }
    }

    fn draw_empty(&mut self, fb: &mut Surface) {
        let th = self.th.clone();
        w::icon_circle(fb, W / 2, 168, 112, ic::SPORTS_ESPORTS, th.primary_container, th.on_primary_container);
        text::draw_center(fb, Face::Headline, 28, rect(0, 240, W, 40), t!("home.empty.title"), th.on_surface);
        let body = t!("home.empty.body", crate::folders::name(crate::folders::Folder::Ports));
        let n = text::wrap(None, Face::Body, 15, 0, 0, 460, 3, 21, &body, 0);
        let mut y = 288;
        for (i, line) in text_lines(&body, 460, n).iter().enumerate() {
            text::draw_center(fb, Face::Body, 15, rect(90, y + i as i32 * 21, 460, 21), line, th.on_surface_variant);
        }
        y += n * 21 + 18;
        let label = t!("home.empty.button");
        let bw = w::button_width(label, true);
        w::button(fb, rect((W - bw) / 2, y, bw, 52), label, Some(ic::DOWNLOAD), th.primary, th.on_primary, self.press.v, false, &th);
        let hints = [("A", t!("common.open")), ("MENU", t!("home.menu")), ("START", t!("settings.title"))];
        self.draw_hints(fb, &hints, Bd::Home);
    }

    // ------------------------------------------------------------------ game options sheet
    pub(super) fn open_game_menu(&mut self, fb: &Surface) {
        if self.cur_game().is_none() {
            return;
        }
        self.open_snapshot(fb);
        self.overlay = Overlay::GameMenu;
        self.gmenu_sel = 0;
        self.sheet.snap(0.0);
        self.sheet.to(1.0);
        hw::play("select");
    }

    pub(super) fn key_gmenu(&mut self, k: Key) {
        let Some(gi) = self.cur_game() else {
            self.overlay = Overlay::None;
            return;
        };
        let opts = ["", "save", "balanced", "perf"];
        match k {
            Key::B | Key::X | Key::Menu => self.close_sheet(),
            Key::Up | Key::Down => {
                let n = if k == Key::Up { self.gmenu_sel.checked_sub(1) } else { (self.gmenu_sel < 4).then_some(self.gmenu_sel + 1) };
                if let Some(n) = n {
                    self.gmenu_sel = n;
                    self.sel_morph.snap(0.0);
                    self.sel_morph.to(1.0);
                    hw::play("nav");
                }
            }
            Key::Left | Key::Right if self.gmenu_sel == 2 => {
                let d: i32 = if k == Key::Right { 1 } else { -1 };
                let g = &mut self.games[gi];
                let i = opts.iter().position(|o| *o == g.cpu).unwrap_or(0) as i32;
                g.cpu = opts[((i + d).rem_euclid(4)) as usize].to_string();
                g.save_state();
                hw::play("nav");
            }
            Key::A => match self.gmenu_sel {
                0 => {
                    self.overlay = Overlay::None;
                    self.launch(gi, false)
                }
                1 => self.toggle_fav(gi),
                2 => {
                    let g = &mut self.games[gi];
                    let i = opts.iter().position(|o| *o == g.cpu).unwrap_or(0);
                    g.cpu = opts[(i + 1) % 4].to_string();
                    g.save_state();
                    hw::play("select");
                }
                3 => {
                    let g = &self.games[gi];
                    let mut body = String::new();
                    if !g.desc.is_empty() {
                        body.push_str(&g.desc);
                        body.push_str("\n\n");
                    }
                    if !g.porter.is_empty() {
                        body.push_str(&t!("info.porter", g.porter));
                        body.push('\n');
                    }
                    body.push_str(&t!("info.stats", playtime(g.playtime), g.plays));
                    body.push('\n');
                    if !g.runtime.is_empty() {
                        body.push_str(&t!("info.runtime", g.runtime.join(", "), if g.runtime_ok { "" } else { t!("info.runtime_missing") }));
                        body.push('\n');
                    }
                    if g.needs_files() {
                        body.push_str(&t!("info.needs_files", crate::folders::name(crate::folders::Folder::Ports), g.dir));
                    }
                    self.dialog = Some(Dialog::new(&g.title, &body, vec![(t!("common.ok").into(), Act::Close)]));
                    self.open_dialog();
                }
                4 => {
                    let g = &self.games[gi];
                    let mut d = Dialog::new(&t!("delete.title", g.title), t!("delete.body"), vec![(t!("common.cancel").into(), Act::Close), (t!("common.delete").into(), Act::Delete(g.id.clone()))]);
                    d.sel = 0;
                    self.dialog = Some(d);
                    self.open_dialog();
                }
                _ => {}
            },
            _ => {}
        }
    }

    pub(super) fn draw_gmenu(&mut self, fb: &mut Surface) {
        let Some(gi) = self.cur_game() else { return };
        let th = self.th.clone();
        let h = 398;
        let y = H - (h as f32 * self.sheet.v) as i32;
        let r = rect(10, y, W - 20, h + 30);
        let rad = w::rads([32.0, 32.0, 0.0, 0.0]);
        let moving = self.sheet.active();
        self.glass_panel(fb, r, rad, th.sc, 200, Bd::Snap, moving);
        fb.rrect1(rect(r.cx() - 18, r.y + 10, 36, 4), 2.0, th.on_surface_variant);
        let ir = rect(r.x + 24, r.y + 28, ICON_SHEET, ICON_SHEET);
        self.draw_icon(fb, gi, ir, 255);
        let g = self.games[gi].clone();
        text::draw_base(fb, Face::Headline, 24, ir.x + 72, ir.y + 26, &g.title, th.on_surface, r.w - 120);
        text::draw_base(fb, Face::Body, 14, ir.x + 72, ir.y + 48, &t!("gmenu.playtime", playtime(g.playtime)), th.on_surface_variant, r.w - 120);
        let cpu_name = match g.cpu.as_str() {
            "save" => t!("cpu.save"),
            "balanced" => t!("cpu.balanced"),
            "perf" => t!("cpu.perf"),
            _ => t!("cpu.default"),
        };
        let rows: [(char, &str, String, Option<bool>); 5] = [
            (ic::PLAY_ARROW, t!("home.play"), String::new(), None),
            (ic::FAVORITE, t!("gmenu.favorite"), String::new(), Some(g.fav)),
            (ic::SPEED, t!("gmenu.cpu"), cpu_name.to_string(), None),
            (ic::INFO, t!("gmenu.info"), String::new(), None),
            (ic::DELETE, t!("gmenu.delete"), String::new(), None),
        ];
        let lx = r.x + 16;
        let lw = r.w - 32;
        for (i, (icon, label, value, sw)) in rows.iter().enumerate() {
            let iy = r.y + 100 + i as i32 * 59;
            let item = rect(lx, iy, lw, 56);
            let selected = i == self.gmenu_sel;
            let mut rad = w::group_radii(i, rows.len(), 22.0, 6.0);
            if selected {
                let m = self.sel_morph.v;
                for k in rad.iter_mut() {
                    *k += (w::rad(22.0) - *k) * m;
                }
            }
            let (bg, fg) = if selected { (th.primary_container, th.on_primary_container) } else { (alpha(th.sc_highest, 200), th.on_surface) };
            w::panel4(fb, item, rad, bg);
            let danger = i == 4;
            text::icon(fb, true, 22, item.x + 30, item.cy(), *icon, if danger && !selected { th.error } else { fg });
            let (_, _, _, cap) = text::metrics(Face::Title, 16);
            text::draw_base(fb, Face::Title, 16, item.x + 56, item.cy() + cap / 2, label, if danger && !selected { th.error } else { fg }, 0);
            if let Some(on) = sw {
                w::switch(fb, item.x + item.w - 16, item.cy(), *on, &th);
            } else if !value.is_empty() {
                w::value(fb, item.x + item.w - 14, item.cy(), value, fg, true);
            }
        }
        let _ = library::ICON_SHEET;
    }
}

/// Lines of a wrapped paragraph (for centered text).
pub fn text_lines(s: &str, w: i32, max: i32) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if text::measure(Face::Body, 15, &cand) <= w || cur.is_empty() {
            cur = cand;
        } else {
            out.push(std::mem::take(&mut cur));
            cur = word.to_string();
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out.truncate(max.max(1) as usize);
    out
}
