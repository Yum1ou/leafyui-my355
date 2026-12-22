//! Dialogs (M3 basic dialog, power menu), toasts, the volume/brightness OSD and
//! the install progress screen.
use super::{App, Overlay};
use crate::gfx::{alpha, radii, rect, Surface};
use crate::icons as ic;
use crate::input::Key;
use crate::library;
use crate::text::{self, Face};
use crate::theme::AnimMode;
use crate::util::now_ms;
use crate::widgets as w;
use crate::{anim, hw, H, W};

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Close,
    Delete(String),
    DeleteWall(String),
    LaunchAnyway(usize),
    PowerOff,
    Reboot,
    Sleep,
    WifiForget(String),
    BtRemove(String),
    GlassReset,
    Import,
    BootLogo(bool),
}

pub struct Dialog {
    pub title: String,
    pub body: String,
    pub buttons: Vec<(String, Act)>,
    pub icons: Vec<char>,
    pub sel: usize,
    /// Power menu style: big tonal tiles in a column instead of text buttons.
    pub tiles: bool,
}

impl Dialog {
    pub fn new(title: &str, body: &str, buttons: Vec<(String, Act)>) -> Dialog {
        let sel = buttons.len().saturating_sub(1);
        Dialog { title: title.into(), body: body.into(), buttons, icons: Vec::new(), sel, tiles: false }
    }
}

impl App {
    pub(super) fn open_dialog(&mut self) {
        self.dialog_anim.snap(0.0);
        self.dialog_anim.to(1.0);
        self.dirty = true;
    }

    /// One power menu (Android-style tiles): sleep, restart, power off.
    pub(super) fn power_dialog(&mut self) {
        self.dialog = Some(Dialog {
            title: t!("power.title").into(),
            body: t!("power.body").into(),
            buttons: vec![(t!("power.sleep").into(), Act::Sleep), (t!("power.restart").into(), Act::Reboot), (t!("power.off").into(), Act::PowerOff)],
            icons: vec![ic::BEDTIME, ic::RESTART_ALT, ic::POWER_SETTINGS_NEW],
            sel: 0,
            tiles: true,
        });
        self.open_dialog();
        hw::play("select");
    }

    pub(super) fn do_act(&mut self, a: Act) {
        self.dialog = None;
        match a {
            Act::Close => {}
            Act::Delete(id) => {
                if let Some(g) = self.games.iter().find(|g| g.id == id) {
                    let title = g.title.clone();
                    self.assets.invalidate_prefix(&g.meta_dir().to_string_lossy());
                    match library::delete(g) {
                        Ok(_) => self.toast(t!("delete.done", title)),
                        Err(e) => self.toast(t!("delete.failed", e)),
                    }
                }
                self.overlay = Overlay::None;
                self.reload_games(None);
                self.sel = self.sel.min(self.games.len().saturating_sub(1));
                self.sel_anim.snap(self.sel as f32);
                self.snap_grid();
                self.update_bg(true);
            }
            Act::DeleteWall(id) => self.delete_wall(&id),
            Act::LaunchAnyway(gi) => self.launch(gi, true),
            Act::PowerOff => self.exit = Some(super::Exit::PowerOff),
            Act::Reboot => self.exit = Some(super::Exit::Reboot),
            Act::Sleep => self.sleep_now(),
            Act::WifiForget(ssid) => {
                self.net.wifi_forget(&ssid);
                self.toast(t!("wifi.forgotten", ssid));
            }
            Act::BtRemove(mac) => self.net.bt_remove(&mac),
            Act::Import => self.start_import(),
            Act::BootLogo(apply) => self.start_bootlogo(apply),
            Act::GlassReset => {
                let d = crate::theme::Settings::default();
                self.set_settings(|s| {
                    s.glass = d.glass;
                    s.g_blur = d.g_blur;
                    s.g_opacity = d.g_opacity;
                    s.g_contrast = d.g_contrast;
                    s.g_saturation = d.g_saturation;
                    s.g_brightness = d.g_brightness;
                    s.g_refraction = d.g_refraction;
                    s.g_aberration = d.g_aberration;
                    s.g_thickness = d.g_thickness;
                    s.g_rim = d.g_rim;
                    s.g_noise = d.g_noise;
                });
            }
        }
        self.dirty = true;
    }

    pub(super) fn key_dialog(&mut self, k: Key) {
        let Some(d) = self.dialog.as_mut() else { return };
        let (prev, next) = if d.tiles { (Key::Up, Key::Down) } else { (Key::Left, Key::Right) };
        match k {
            _ if k == prev || (!d.tiles && k == Key::Up) => {
                if d.sel > 0 {
                    d.sel -= 1;
                    hw::play("nav");
                }
            }
            _ if k == next || (!d.tiles && k == Key::Down) => {
                if d.sel + 1 < d.buttons.len() {
                    d.sel += 1;
                    hw::play("nav");
                }
            }
            Key::A => {
                let a = d.buttons[d.sel].1.clone();
                hw::play("confirm");
                self.do_act(a);
            }
            Key::B | Key::Menu => {
                self.dialog = None;
                hw::play("back");
            }
            _ => {}
        }
    }

    pub(super) fn draw_dialog(&mut self, fb: &mut Surface) {
        let th = self.th.clone();
        let Some(d) = &self.dialog else { return };
        let t = self.dialog_anim.v.clamp(0.0, 1.2);
        w::scrim(fb, (t.min(1.0) * 140.0) as i32);
        let dw = if d.tiles { 380 } else { 540 };
        let body_lines = if d.body.is_empty() { 0 } else { text::wrap(None, Face::Body, 16, 0, 0, dw - 56, 9, 23, &d.body, 0) };
        let content_h = if d.tiles { d.buttons.len() as i32 * 66 + 8 } else { 64 };
        let dh = 76 + body_lines * 23 + content_h + 20;
        let scale = 0.92 + 0.08 * t;
        let rw = (dw as f32 * scale) as i32;
        let rh = (dh as f32 * scale) as i32;
        let r = rect((W - rw) / 2, (H - rh) / 2, rw, rh);
        w::panel(fb, r, w::rad(28.0), th.sc_high);
        if t < 0.98 {
            return; // content appears once the container has grown
        }
        text::draw_base(fb, Face::Headline, 24, r.x + 28, r.y + 50, &d.title, th.on_surface, r.w - 56);
        if body_lines > 0 {
            text::wrap(Some(fb), Face::Body, 16, r.x + 28, r.y + 64, r.w - 56, 9, 23, &d.body, th.on_surface_variant);
        }
        if d.tiles {
            let mut y = r.y + 76 + body_lines * 23 + 8;
            let n = d.buttons.len();
            for (i, (label, _)) in d.buttons.iter().enumerate() {
                let b = rect(r.x + 20, y, r.w - 40, 60);
                let sel = i == d.sel;
                let rad = w::group_radii(i, n, 22.0, 8.0);
                let rad = if sel { radii(w::rad(30.0)) } else { rad };
                let danger = i + 1 == n;
                let (bg, fg) = if sel {
                    if danger { (th.error, th.on_error) } else { (th.primary, th.on_primary) }
                } else {
                    (th.sc_highest, th.on_surface)
                };
                w::panel4(fb, b, rad, bg);
                if let Some(icon) = d.icons.get(i) {
                    w::icon_circle(fb, b.x + 34, b.cy(), 40, *icon, if sel { alpha(fg, 40) } else { th.secondary_container }, if sel { fg } else { th.on_secondary_container });
                }
                let (_, _, _, cap) = text::metrics(Face::Title, 17);
                text::draw_base(fb, Face::Title, 17, b.x + 66, b.cy() + cap / 2, label, fg, 0);
                y += 66;
            }
            return;
        }
        let mut x = r.x + r.w - 24;
        let by = r.y + r.h - 64;
        for (i, (label, _)) in d.buttons.iter().enumerate().rev() {
            let bw = text::measure(Face::Label, 16, label) + 40;
            x -= bw;
            let br = rect(x, by, bw, 44);
            let sel = i == d.sel;
            let last = i + 1 == d.buttons.len();
            let (bg, fg) = if sel { (th.primary, th.on_primary) } else if last { (th.secondary_container, th.on_secondary_container) } else { (0, th.primary) };
            if bg != 0 {
                fb.rrect1(br, w::rad(if sel { 14.0 } else { 22.0 }), bg);
            }
            text::draw_center(fb, Face::Label, 16, br, label, fg);
            x -= 8;
        }
    }

    pub(super) fn draw_osd(&mut self, fb: &mut Surface) {
        let Some((bri, _)) = self.osd else { return };
        let th = self.th.clone();
        let r = rect(W / 2 - 160, 12, 320, 60);
        w::panel(fb, r, w::rad(20.0), alpha(th.sc_high, 240));
        let (frac, icon) = if bri {
            (hw::brightness_level() as f32 / 10.0, ic::LIGHT_MODE)
        } else {
            let v = hw::volume_level();
            (v as f32 / 20.0, if v == 0 { ic::VOLUME_OFF } else { ic::VOLUME_UP })
        };
        w::slider(fb, rect(r.x + 14, r.y + 12, r.w - 28, 36), frac, icon, false, &th);
    }

    pub(super) fn draw_toast(&mut self, fb: &mut Surface) {
        let Some((msg, _)) = &self.toast else { return };
        let th = &self.th;
        let t = self.toast_anim.v;
        let lines = text::wrap(None, Face::Body, 15, 0, 0, 520, 3, 20, msg, 0);
        let h = 26 + lines * 20;
        let y = H - 64 - h + ((1.0 - t) * 30.0) as i32;
        let r = rect(40, y, W - 80, h);
        fb.rrect1(r, w::rad(16.0), th.inverse_surface);
        text::wrap(Some(fb), Face::Body, 15, r.x + 20, r.y + 12, r.w - 40, 3, 20, msg, th.inverse_on_surface);
    }

    pub(super) fn draw_installing(&mut self, fb: &mut Surface) {
        let th = self.th.clone();
        self.page_bg(fb);
        let (stage, name, frac) = self.install.as_ref().map(|j| j.prog.lock().unwrap().clone()).unwrap_or_default();
        let t = (now_ms() - self.install.as_ref().map(|j| j.start).unwrap_or(0)) as f32 / 1000.0;
        let animated = anim::mode() != AnimMode::Off;
        w::loading(fb, W / 2, 170, 104.0, t, animated, &th);
        let boot = self.install.as_ref().is_some_and(|j| j.boot.is_some());
        text::draw_center(fb, Face::Headline, 28, rect(0, 250, W, 40), if boot { t!("bootlogo.title") } else { t!("install.title") }, th.on_surface);
        let line = if name.is_empty() { stage } else { format!("{stage}: {name}") };
        text::draw_center(fb, Face::Body, 15, rect(40, 290, W - 80, 24), &line, th.on_surface_variant);
        w::wavy_progress(fb, rect(110, 338, W - 220, 16), frac, t * 60.0, animated, &th);
        text::draw_center(fb, Face::Label, 14, rect(0, 366, W, 20), &format!("{:.0}%", frac * 100.0), th.on_surface_variant);
        text::draw_center(fb, Face::Body, 13, rect(40, 430, W - 80, 20), if boot { t!("bootlogo.keep_on") } else { t!("install.keep_card") }, if boot { th.error } else { alpha(th.on_surface_variant, 200) });
    }
}
