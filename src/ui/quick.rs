//! Quick settings, Android 16 style: slides down from the top. Clock and date,
//! brightness and volume as tile-sized sliders (wide, half or tall, Settings >
//! Home screen), four tiles and a footer: music, add games, settings, power.
use super::{App, Bd, Overlay, Screen, CPU_OPTS};
use crate::gfx::{alpha, rect, Rect, Surface};
use crate::icons as ic;
use crate::input::Key;
use crate::text::{self, Face};
use crate::widgets as w;
use crate::{hw, W};

const PANEL_X: i32 = 8;
const PANEL_Y: i32 = 8;
const PANEL_W: i32 = W - 16;
const RAD: [f32; 4] = [24.0, 24.0, 32.0, 32.0];
const TOP: i32 = 96; // under the clock
const ROW: i32 = 56;
const GAP: i32 = 8;
const FOOT_GAP: i32 = 16;
const FOOT_H: i32 = 46;
pub const TILES: usize = 4;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    Bright,
    Vol,
    Tile(usize),
    Foot(usize),
}

/// Everything on the panel and where it is (relative to the panel's top left).
fn layout(mode: &str) -> (Vec<(Item, Rect)>, i32) {
    let x = 20;
    let iw = PANEL_W - 40;
    let cw = (iw - 3 * GAP) / 4;
    let cell = |c: i32, r: i32, wc: i32, hr: i32| rect(x + c * (cw + GAP), TOP + r * (ROW + GAP), wc * cw + (wc - 1) * GAP, hr * ROW + (hr - 1) * GAP);
    let mut v = Vec::new();
    let rows = match mode {
        "half" => {
            v.push((Item::Bright, cell(0, 0, 2, 1)));
            v.push((Item::Vol, cell(2, 0, 2, 1)));
            for i in 0..TILES {
                v.push((Item::Tile(i), cell((i as i32 % 2) * 2, 1 + i as i32 / 2, 2, 1)));
            }
            3
        }
        "tall" => {
            v.push((Item::Bright, cell(0, 0, 1, 2)));
            v.push((Item::Vol, cell(1, 0, 1, 2)));
            v.push((Item::Tile(0), cell(2, 0, 2, 1)));
            v.push((Item::Tile(1), cell(2, 1, 2, 1)));
            v.push((Item::Tile(2), cell(0, 2, 2, 1)));
            v.push((Item::Tile(3), cell(2, 2, 2, 1)));
            3
        }
        _ => {
            v.push((Item::Bright, cell(0, 0, 4, 1)));
            v.push((Item::Vol, cell(0, 1, 4, 1)));
            for i in 0..TILES {
                v.push((Item::Tile(i), cell((i as i32 % 2) * 2, 2 + i as i32 / 2, 2, 1)));
            }
            4
        }
    };
    let fy = TOP + rows * ROW + (rows - 1) * GAP + FOOT_GAP;
    let nf = foot_n();
    let fw = (iw - (nf as i32 - 1) * GAP) / nf as i32;
    for c in 0..nf {
        v.push((Item::Foot(c), rect(x + c as i32 * (fw + GAP), fy, fw, FOOT_H)));
    }
    (v, fy + FOOT_H + 14)
}

pub fn active(app: &App, i: usize) -> bool {
    match i {
        0 => app.net.wifi_on(),
        1 => app.net.bt_on(),
        2 => app.st.saver,
        3 => app.st.cpu != "balanced",
        _ => false,
    }
}

fn info(app: &App, i: usize) -> (char, &'static str, String) {
    let st = &app.st;
    let onoff = |b: bool| if b { t!("common.on").to_string() } else { t!("common.off").to_string() };
    match i {
        0 => (
            app.net.wifi_icon(),
            t!("quick.wifi"),
            if !app.net.wifi_on() { onoff(false) } else { app.net.wifi_ssid().unwrap_or_else(|| t!("wifi.not_connected").to_string()) },
        ),
        1 => (
            if app.net.bt_on() { ic::BLUETOOTH } else { ic::BLUETOOTH_DISABLED },
            t!("quick.bluetooth"),
            if !app.net.bt_on() { onoff(false) } else { app.net.bt_connected_name().unwrap_or_else(|| t!("common.on").to_string()) },
        ),
        2 => (ic::ECO, t!("quick.saver"), onoff(st.saver)),
        _ => (
            if st.cpu == "save" { ic::ECO } else { ic::SPEED },
            t!("quick.cpu"),
            t!(CPU_OPTS.iter().find(|c| c.0 == st.cpu).map(|c| c.1).unwrap_or("cpu.balanced")).to_string(),
        ),
    }
}

/// The nearest item in a direction (dx, dy), by centers.
fn neighbor(items: &[(Item, Rect)], from: usize, dx: i32, dy: i32) -> Option<usize> {
    let r = items[from].1;
    let (cx, cy) = (r.cx(), r.cy());
    let mut best: Option<(i64, usize)> = None;
    for (i, (_, o)) in items.iter().enumerate() {
        if i == from {
            continue;
        }
        let (ox, oy) = (o.cx(), o.cy());
        // must lie that way: past our edge in the direction of travel
        let ahead = match (dx, dy) {
            (1, _) => o.x >= r.x + r.w - 2,
            (-1, _) => o.x + o.w <= r.x + 2,
            (_, 1) => o.y >= r.y + r.h - 2,
            _ => o.y + o.h <= r.y + 2,
        };
        if !ahead {
            continue;
        }
        let (along, across) = if dx != 0 { ((ox - cx).abs(), (oy - cy).abs()) } else { ((oy - cy).abs(), (ox - cx).abs()) };
        let score = along as i64 + across as i64 * 3;
        if best.is_none_or(|b| score < b.0) {
            best = Some((score, i));
        }
    }
    best.map(|b| b.1)
}

impl App {
    pub(super) fn open_quick(&mut self, fb: &Surface) {
        self.open_snapshot(fb);
        self.overlay = Overlay::Quick;
        self.quick_sel = (0, 0);
        self.sheet.snap(0.0);
        self.sheet.to(1.0);
        self.sheet_img = None;
        for i in 0..TILES {
            let on = active(self, i);
            self.quick_morph[i].snap(if on { 1.0 } else { 0.0 });
        }
        hw::play("select");
    }

    fn quick_items(&self) -> (Vec<(Item, Rect)>, i32) {
        layout(&self.st.quick_sliders)
    }

    pub(super) fn key_quick(&mut self, k: Key) {
        let (items, _) = self.quick_items();
        let sel = self.quick_sel.0.min(items.len() - 1);
        let item = items[sel].0;
        let vertical = self.st.quick_sliders == "tall";
        let slider_d = match (item, k) {
            (Item::Bright | Item::Vol, Key::Left | Key::Right) if !vertical => Some(if k == Key::Right { 1 } else { -1 }),
            (Item::Bright | Item::Vol, Key::Up | Key::Down) if vertical => Some(if k == Key::Up { 1 } else { -1 }),
            _ => None,
        };
        if let Some(d) = slider_d {
            if item == Item::Bright {
                hw::brightness_set(hw::brightness_level() + d);
            } else {
                hw::volume_set(hw::volume_level() + d);
                hw::play("nav");
            }
            return;
        }
        let dir = match k {
            Key::Up => Some((0, -1)),
            Key::Down => Some((0, 1)),
            Key::Left => Some((-1, 0)),
            Key::Right => Some((1, 0)),
            _ => None,
        };
        if let Some((dx, dy)) = dir {
            if let Some(n) = neighbor(&items, sel, dx, dy) {
                self.quick_sel = (n, 0);
                hw::play("nav");
            }
            return;
        }
        match (k, item) {
            (Key::B | Key::Menu | Key::Select, _) => self.close_sheet(),
            (Key::A, Item::Tile(i)) => self.quick_tile(i),
            (Key::Y, Item::Tile(i)) if i <= 1 => {
                self.overlay = Overlay::None;
                self.snap = None;
                self.screens.truncate(1);
                self.push(if i == 0 { Screen::Wifi } else { Screen::Bluetooth });
            }
            (Key::A, Item::Foot(c)) => {
                self.overlay = Overlay::None;
                self.snap = None;
                match foot_kind(c) {
                    4 => {
                        self.screens.truncate(1);
                        self.open_pet();
                    }
                    0 => {
                        self.screens.truncate(1);
                        self.open_music();
                        if self.music.as_ref().is_some_and(|m| !m.status.queue.is_empty()) {
                            self.push(Screen::Player);
                        }
                    }
                    1 => {
                        self.screens.truncate(1);
                        self.open_store();
                    }
                    2 => self.open_settings(),
                    _ => self.power_dialog(),
                }
            }
            _ => {}
        }
    }

    fn quick_tile(&mut self, i: usize) {
        hw::play("select");
        match i {
            0 => {
                let on = !self.net.wifi_on();
                self.set_settings(|s| s.wifi = on);
                self.net.wifi_enable(on);
            }
            1 => {
                let on = !self.net.bt_on();
                self.set_settings(|s| s.bt = on);
                self.net.bt_enable(on);
            }
            2 => self.set_settings(|s| s.saver = !s.saver),
            _ => self.set_settings(|s| {
                let i = CPU_OPTS.iter().position(|c| c.0 == s.cpu).unwrap_or(1);
                s.cpu = CPU_OPTS[(i + 1) % 3].0.into();
            }),
        }
        let on = active(self, i);
        self.quick_morph[i].to(if on { 1.0 } else { 0.0 });
    }

    pub(super) fn draw_quick(&mut self, fb: &mut Surface) {
        let th = self.th.clone();
        let (items, ph) = self.quick_items();
        let panel = rect(PANEL_X, PANEL_Y, PANEL_W, ph);
        let dy = -((ph + 16) as f32 * (1.0 - self.sheet.v)) as i32;
        let p = rect(panel.x, panel.y + dy, panel.w, panel.h);
        let rad_p = w::rads(RAD);
        // glass rendered once at the final spot, then moved as a picture
        if self.gp.on && self.snap_blur.is_some() {
            let img = match &self.sheet_img {
                Some(i) if i.h == ph => i.clone(),
                _ => {
                    let a = crate::glass::tint_alpha(205, &self.gp);
                    let sb = self.snap_blur.clone().unwrap();
                    let i = self.glass.get(panel, rad_p, &sb, self.snap_id << 32 | 7 | (ph as u64) << 8, th.sc, a, &self.gp);
                    self.sheet_img = Some(i.clone());
                    i
                }
            };
            fb.blit_rr(&img, p, 0, 0, rad_p, 255);
        } else {
            self.glass_panel(fb, p, rad_p, th.sc, 205, Bd::Snap, true);
        }
        let sel = self.quick_sel.0.min(items.len() - 1);
        let x = p.x + 20;
        // header: big clock, date, battery
        let clock = super::clock_str(&self.st);
        text::draw_base(fb, Face::Display, 40, x + 4, p.y + 54, &clock, th.on_surface, 0);
        text::draw_base(fb, Face::Body, 15, x + 6, p.y + 78, &super::date_str(), th.on_surface_variant, 300);
        let (pct, chg) = self.battery;
        let bw = w::battery_width(0, pct, chg);
        w::battery(fb, p.x + p.w - 22 - bw, p.y + 34, pct, chg, 0, self.st.low_battery, &th);
        let vertical = self.st.quick_sliders == "tall";
        let playing = self.music_playing();
        for (k, (item, r0)) in items.iter().enumerate() {
            let r = rect(p.x + r0.x, p.y + r0.y, r0.w, r0.h);
            let focused = k == sel;
            match *item {
                Item::Bright => {
                    w::tile_slider(fb, r, hw::brightness_level() as f32 / 10.0, ic::LIGHT_MODE, vertical, focused, w::rad(18.0), &th);
                }
                Item::Vol => {
                    let vol = hw::volume_level();
                    w::tile_slider(fb, r, vol as f32 / 20.0, if vol == 0 { ic::VOLUME_OFF } else { ic::VOLUME_UP }, vertical, focused, w::rad(18.0), &th);
                }
                Item::Tile(i) => {
                    let on = active(self, i);
                    let m = self.quick_morph[i].v;
                    let rad = w::rad(18.0 + (r.h as f32 / 2.0 - 18.0) * m).min(r.h as f32 / 2.0);
                    let (bg, fg) = if on { (th.primary, th.on_primary) } else { (alpha(th.sc_highest, if th.dark { 190 } else { 220 }), th.on_surface) };
                    if focused {
                        fb.ring(r.inset(-4), rad + 4.0, 3.0, th.on_surface);
                    }
                    w::panel(fb, r, rad, bg);
                    let (icon, label, value) = info(self, i);
                    w::icon_circle(fb, r.x + 30, r.cy(), 38, icon, alpha(fg, 36), fg);
                    text::draw_base(fb, Face::Title, 15, r.x + 58, r.y + 25, label, fg, r.w - 66);
                    text::draw_base(fb, Face::Body, 13, r.x + 58, r.y + 43, &value, alpha(fg, 205), r.w - 66);
                }
                Item::Foot(c) => {
                    let kind = foot_kind(c);
                    let icon = [ic::LIBRARY_MUSIC, ic::STOREFRONT, ic::SETTINGS, ic::POWER_SETTINGS_NEW, ic::PETS][kind];
                    let (bg, fg) = if kind == 0 && playing {
                        (th.tertiary_container, th.on_tertiary_container)
                    } else if kind == 3 {
                        (th.primary_container, th.on_primary_container)
                    } else {
                        (alpha(th.sc_highest, 200), th.on_surface)
                    };
                    let rad = w::rad_btn(r.h as f32 / 2.0).min(r.h as f32 / 2.0);
                    if focused {
                        fb.ring(r.inset(-4), rad + 4.0, 3.0, th.on_surface);
                    }
                    w::panel(fb, r, rad, bg);
                    text::icon(fb, true, 24, r.cx(), r.cy(), icon, fg);
                }
            }
        }
        let item = items[sel].0;
        let mut hints = vec![("A", t!("common.select")), ("B", t!("common.close"))];
        match item {
            Item::Tile(i) if i <= 1 => hints.insert(1, ("Y", t!("quick.details"))),
            Item::Bright | Item::Vol => hints[0] = (if vertical { "▲▼" } else { "◀▶" }, t!("common.adjust")),
            _ => {}
        }
        if self.sheet.v > 0.98 && p.y + p.h < crate::H - w::HINT_H - 12 {
            self.draw_hints(fb, &hints, Bd::Snap);
        }
    }
}

/// Bottom row: music, (Leafcia,) add games, settings, power.
fn foot_n() -> usize {
    if crate::theme::settings().pet {
        5
    } else {
        4
    }
}

/// What the bottom button `c` is: 0 music, 1 add games, 2 settings, 3 power, 4 Leafcia.
fn foot_kind(c: usize) -> usize {
    if foot_n() == 5 {
        [0, 4, 1, 2, 3][c.min(4)]
    } else {
        c.min(3)
    }
}
