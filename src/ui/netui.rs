//! Wi-Fi and Bluetooth pages.
use super::keyboard::{Keyboard, Target};
use super::{Act, App, Bd, Dialog};
use crate::gfx::{alpha, rect, Rect, Surface};
use crate::icons as ic;
use crate::input::Key;
use crate::net::signal_icon;
use crate::text::{self, Face};
use crate::widgets as w;
use crate::{hw, H, W};

const ROW: i32 = 62;
const TOP: i32 = 126;

/// Rows of a radio page: the switch, then the list (networks / devices).
fn list_scroll(app: &mut App, n_rows: usize, sel: usize, extra_top: i32) {
    let view = H - 12 - w::HINT_H - 10;
    let sel_y = TOP + extra_top + sel as i32 * (ROW + 3);
    let mut target = app.nav().scroll.target();
    if (sel_y + ROW) as f32 - target > view as f32 {
        target = (sel_y + ROW - view) as f32;
    }
    if (sel_y as f32 - target) < 56.0 {
        target = if sel == 0 { 0.0 } else { (sel_y - 90) as f32 };
    }
    let total = TOP + extra_top + n_rows as i32 * (ROW + 3) + 20;
    let target = target.clamp(0.0, (total - view).max(0) as f32);
    if (target - app.nav().scroll.target()).abs() > 0.5 {
        app.nav().scroll.to(target);
    }
}

impl App {
    #[allow(clippy::too_many_arguments)]
    fn radio_row(&self, fb: &mut Surface, r: Rect, rad: [f32; 4], sel: bool, glyph: char, label: &str, sub: &str, trailing: Option<char>, toggle: Option<bool>) {
        let th = &self.th;
        let (bg, fg) = if sel { (th.primary_container, th.on_primary_container) } else { (alpha(th.sc_high, 215), th.on_surface) };
        w::panel4(fb, r, rad, bg);
        w::icon_circle(fb, r.x + 33, r.cy(), 38, glyph, if sel { th.primary } else { alpha(th.secondary_container, 200) }, if sel { th.on_primary } else { th.on_secondary_container });
        let lx = r.x + 66;
        if sub.is_empty() {
            let (_, _, _, cap) = text::metrics(Face::Title, 16);
            text::draw_base(fb, Face::Title, 16, lx, r.cy() + cap / 2, label, fg, r.w - 140);
        } else {
            text::draw_base(fb, Face::Title, 16, lx, r.y + 27, label, fg, r.w - 140);
            text::draw_base(fb, Face::Body, 13, lx, r.y + 46, sub, if sel { alpha(fg, 210) } else { th.on_surface_variant }, r.w - 140);
        }
        if let Some(on) = toggle {
            w::switch(fb, r.x + r.w - 16, r.cy(), on, th);
        } else if let Some(g) = trailing {
            text::icon(fb, true, 20, r.x + r.w - 28, r.cy(), g, if sel { fg } else { th.on_surface_variant });
        }
    }

    // ------------------------------------------------------------------ Wi-Fi
    pub(super) fn key_wifi(&mut self, k: Key) {
        let nets = self.net.state().nets.clone();
        let n = 1 + if self.net.wifi_on() { nets.len() } else { 0 };
        let sel = self.nav().sel.min(n - 1);
        match k {
            Key::B => self.pop(),
            Key::Up | Key::Down => {
                let ns = if k == Key::Up { sel.saturating_sub(1) } else { (sel + 1).min(n - 1) };
                if ns != sel {
                    self.nav().sel = ns;
                    self.sel_morph.snap(0.0);
                    self.sel_morph.to(1.0);
                    hw::play("nav");
                }
            }
            Key::Y => {
                self.net.wifi_scan();
                hw::play("select");
            }
            Key::X if sel > 0 => {
                let net = &nets[sel - 1];
                if net.saved {
                    let mut d = Dialog::new(&t!("wifi.forget_title", net.ssid), t!("wifi.forget_body"), vec![(t!("common.cancel").into(), Act::Close), (t!("wifi.forget").into(), Act::WifiForget(net.ssid.clone()))]);
                    d.sel = 0;
                    self.dialog = Some(d);
                    self.open_dialog();
                }
            }
            Key::A if sel == 0 => {
                let on = !self.net.wifi_on();
                self.set_settings(|s| s.wifi = on);
                self.net.wifi_enable(on);
                hw::play("select");
            }
            Key::A => {
                let net = nets[sel - 1].clone();
                if net.connected {
                    let st = self.net.state();
                    let body = t!("wifi.details", st.ip.clone().unwrap_or_else(|| "—".into()), net.signal);
                    self.dialog = Some(Dialog::new(&net.ssid, &body, vec![(t!("wifi.forget").into(), Act::WifiForget(net.ssid.clone())), (t!("common.ok").into(), Act::Close)]));
                    self.open_dialog();
                } else if net.saved || !net.secure {
                    self.net.wifi_connect(&net.ssid, None);
                    hw::play("select");
                } else {
                    self.kb = Some(Keyboard::new(&net.ssid, t!("wifi.password"), Target::WifiPsk(net.ssid.clone()), 8));
                    hw::play("select");
                }
            }
            _ => {}
        }
    }

    pub(super) fn draw_wifi(&mut self, fb: &mut Surface) {
        if let Some(m) = self.net.take_msg() {
            self.toast(m);
        }
        self.page_bg(fb);
        let th = self.th.clone();
        let st = self.net.state().clone();
        let on = st.wifi_on;
        let n = 1 + if on { st.nets.len() } else { 0 };
        let sel = self.nav().sel.min(n - 1);
        list_scroll(self, n, sel, if sel > 0 { 48 } else { 0 });
        let scroll = self.nav().scroll.v as i32;
        let morph = self.sel_morph.v;
        let rad_for = |k: usize, n: usize, s: bool| {
            let mut r = w::group_radii(k, n, 24.0, 6.0);
            if s {
                for c in r.iter_mut() {
                    *c += (w::rad(24.0) - *c) * morph;
                }
            }
            r
        };
        fb.set_clip(rect(0, 44, W, H - 44));
        text::draw_base(fb, Face::Display, 36, 30, 96 - scroll, t!("wifi.title"), th.on_surface, W - 60);
        let r0 = rect(20, TOP - scroll, W - 40, 66);
        let sub = match (&st.ssid, on) {
            (_, false) => t!("wifi.off_hint").to_string(),
            (Some(s), true) => t!("wifi.connected_to", s),
            (None, true) => t!("wifi.not_connected").to_string(),
        };
        self.radio_row(fb, r0, rad_for(0, 1, sel == 0), sel == 0, self.net.wifi_icon(), t!("wifi.use"), &sub, None, Some(on));
        if on {
            let hy = TOP + 66 + 14 - scroll;
            text::draw_base(fb, Face::Label, 14, 40, hy + 20, t!("wifi.available"), th.primary, 0);
            if st.scanning {
                let tt = (crate::util::now_ms() - self.t0) as f32 / 1000.0;
                w::wavy_progress_c(fb, rect(W - 160, hy + 8, 120, 14), 0.35 + 0.3 * (tt * 2.0).sin(), tt * 90.0, 2.0, th.primary, alpha(th.secondary_container, 150));
            }
            let ly = TOP + 66 + 48 - scroll;
            if st.nets.is_empty() {
                let r = rect(20, ly, W - 40, 56);
                w::panel(fb, r, w::rad(22.0), alpha(th.sc_high, 180));
                text::draw_center(fb, Face::Body, 15, r, if st.scanning { t!("wifi.searching") } else { t!("wifi.none") }, th.on_surface_variant);
            }
            for (i, nt) in st.nets.iter().enumerate() {
                let r = rect(20, ly + i as i32 * (ROW + 3), W - 40, ROW);
                if r.y > H || r.y + ROW < 40 {
                    continue;
                }
                let s = sel == i + 1;
                let mut sub = String::new();
                if st.connecting.as_deref() == Some(&nt.ssid) {
                    sub = t!("wifi.connecting").into();
                } else if nt.connected {
                    sub = t!("wifi.connected").into();
                } else if nt.saved {
                    sub = t!("wifi.saved").into();
                } else if !nt.secure {
                    sub = t!("wifi.open").into();
                }
                let trailing = if nt.secure { Some(ic::LOCK) } else { None };
                self.radio_row(fb, r, rad_for(i, st.nets.len(), s), s, signal_icon(nt.signal), &nt.ssid, &sub, trailing, None);
            }
        }
        fb.reset_clip();
        fb.copy_region(&self.page, rect(0, 0, W, 44));
        self.draw_status(fb);
        let mut hints: Vec<(&str, &str)> = vec![("A", t!("common.select")), ("Y", t!("wifi.rescan")), ("B", t!("common.back"))];
        if sel > 0 && st.nets.get(sel - 1).is_some_and(|n| n.saved) {
            hints.insert(1, ("X", t!("wifi.forget")));
        }
        if !on {
            hints.remove(1);
        }
        self.draw_hints(fb, &hints, Bd::Page);
    }

    // ------------------------------------------------------------------ Bluetooth
    pub(super) fn key_bt(&mut self, k: Key) {
        let devs = self.net.state().bt_devs.clone();
        let n = 1 + if self.net.bt_on() { devs.len() } else { 0 };
        let sel = self.nav().sel.min(n - 1);
        match k {
            Key::B => self.pop(),
            Key::Up | Key::Down => {
                let ns = if k == Key::Up { sel.saturating_sub(1) } else { (sel + 1).min(n - 1) };
                if ns != sel {
                    self.nav().sel = ns;
                    self.sel_morph.snap(0.0);
                    self.sel_morph.to(1.0);
                    hw::play("nav");
                }
            }
            Key::Y => {
                self.net.bt_scan();
                hw::play("select");
            }
            Key::X if sel > 0 && devs[sel - 1].paired => {
                let d = &devs[sel - 1];
                let mut dl = Dialog::new(&t!("bt.forget_title", d.name), t!("bt.forget_body"), vec![(t!("common.cancel").into(), Act::Close), (t!("wifi.forget").into(), Act::BtRemove(d.mac.clone()))]);
                dl.sel = 0;
                self.dialog = Some(dl);
                self.open_dialog();
            }
            Key::A if sel == 0 => {
                let on = !self.net.bt_on();
                self.set_settings(|s| s.bt = on);
                self.net.bt_enable(on);
                hw::play("select");
            }
            Key::A => {
                self.net.bt_activate(&devs[sel - 1].mac);
                hw::play("select");
            }
            _ => {}
        }
    }

    pub(super) fn draw_bt(&mut self, fb: &mut Surface) {
        if let Some(m) = self.net.take_msg() {
            self.toast(m);
        }
        self.page_bg(fb);
        let th = self.th.clone();
        let st = self.net.state().clone();
        let on = st.bt_on;
        let n = 1 + if on { st.bt_devs.len() } else { 0 };
        let sel = self.nav().sel.min(n - 1);
        list_scroll(self, n, sel, if sel > 0 { 48 } else { 0 });
        let scroll = self.nav().scroll.v as i32;
        let morph = self.sel_morph.v;
        let rad_for = |k: usize, n: usize, s: bool| {
            let mut r = w::group_radii(k, n, 24.0, 6.0);
            if s {
                for c in r.iter_mut() {
                    *c += (w::rad(24.0) - *c) * morph;
                }
            }
            r
        };
        fb.set_clip(rect(0, 44, W, H - 44));
        let tw = text::draw_base(fb, Face::Display, 36, 30, 96 - scroll, t!("bt.title"), th.on_surface, W - 60);
        w::chip(fb, 30 + tw + 14, 70 - scroll, ic::AUTO_AWESOME, t!("common.experimental"), th.tertiary_container, th.on_tertiary_container);
        let r0 = rect(20, TOP - scroll, W - 40, 66);
        let sub = match (st.bt_devs.iter().find(|d| d.connected), on) {
            (_, false) => t!("bt.off_hint").to_string(),
            (Some(d), true) => t!("bt.connected_to", d.name),
            (None, true) => t!("bt.visible").to_string(),
        };
        self.radio_row(fb, r0, rad_for(0, 1, sel == 0), sel == 0, if on { ic::BLUETOOTH } else { ic::BLUETOOTH_DISABLED }, t!("bt.use"), &sub, None, Some(on));
        if on {
            let hy = TOP + 66 + 14 - scroll;
            text::draw_base(fb, Face::Label, 14, 40, hy + 20, t!("bt.devices"), th.primary, 0);
            if st.bt_scanning {
                let tt = (crate::util::now_ms() - self.t0) as f32 / 1000.0;
                w::wavy_progress_c(fb, rect(W - 160, hy + 8, 120, 14), 0.35 + 0.3 * (tt * 2.0).sin(), tt * 90.0, 2.0, th.primary, alpha(th.secondary_container, 150));
            }
            let ly = TOP + 66 + 48 - scroll;
            if st.bt_devs.is_empty() {
                let r = rect(20, ly, W - 40, 56);
                w::panel(fb, r, w::rad(22.0), alpha(th.sc_high, 180));
                text::draw_center(fb, Face::Body, 15, r, if st.bt_scanning { t!("bt.searching") } else { t!("bt.none") }, th.on_surface_variant);
            }
            for (i, d) in st.bt_devs.iter().enumerate() {
                let r = rect(20, ly + i as i32 * (ROW + 3), W - 40, ROW);
                if r.y > H || r.y + ROW < 40 {
                    continue;
                }
                let s = sel == i + 1;
                let sub = if st.bt_busy.as_deref() == Some(&d.mac) {
                    t!("bt.working")
                } else if d.connected {
                    t!("bt.connected")
                } else if d.paired {
                    t!("bt.paired")
                } else {
                    t!("bt.tap_to_pair")
                };
                self.radio_row(fb, r, rad_for(i, st.bt_devs.len(), s), s, d.glyph(), &d.name, sub, None, None);
            }
        }
        fb.reset_clip();
        fb.copy_region(&self.page, rect(0, 0, W, 44));
        self.draw_status(fb);
        let mut hints: Vec<(&str, &str)> = vec![("A", t!("common.select")), ("Y", t!("bt.search")), ("B", t!("common.back"))];
        if sel > 0 && st.bt_devs.get(sel - 1).is_some_and(|d| d.paired) {
            hints.insert(1, ("X", t!("wifi.forget")));
        }
        if !on {
            hints.remove(1);
        }
        self.draw_hints(fb, &hints, Bd::Page);
    }
}
