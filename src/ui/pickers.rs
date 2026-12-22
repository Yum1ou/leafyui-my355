//! Pickers (wallpaper, color style, language, font) and the read-only pages
//! (about, adding games).
use super::{Act, App, Bd, Choice, Dialog};
use crate::folders::{self, Folder};
use crate::gfx::{alpha, radii, rect, Shape, Surface};
use crate::icons as ic;
use crate::input::Key;
use crate::text::{self, Face};
use crate::util::paths;
use crate::widgets as w;
use crate::{hw, H, W};

const COLS: usize = 3;
const TW: i32 = crate::walls::THUMB_W;
const TH: i32 = crate::walls::THUMB_H;
const TGAP: i32 = 16;
const ROW_PITCH: i32 = TH + 42;

pub fn choice_current(app: &App, c: Choice) -> usize {
    match c {
        Choice::Language => crate::i18n::languages().iter().position(|l| l.0 == app.st.lang).unwrap_or(0),
        Choice::Font => crate::fonts::list().iter().position(|f| f.0 == app.st.font).unwrap_or(0),
    }
}

impl App {
    // ------------------------------------------------------------------ wallpapers
    pub(super) fn key_walls(&mut self, k: Key) {
        let ws = crate::walls::list();
        let n = ws.len();
        let old = self.nav().sel;
        let mut sel = old;
        match k {
            Key::Left => sel = sel.saturating_sub(1),
            Key::Right => sel = (sel + 1).min(n.saturating_sub(1)),
            Key::Up => sel = sel.saturating_sub(COLS),
            Key::Down => sel = (sel + COLS).min(n.saturating_sub(1)),
            Key::A => {
                hw::play("confirm");
                let wl = self.st.wallpaper.clone();
                self.preview_orig = None;
                self.set_settings(|s| s.wallpaper = wl);
                self.screens.pop();
                return;
            }
            Key::X if n > 1 => {
                let Some(wl) = ws.get(sel) else { return };
                let mut d = Dialog::new(&t!("walls.delete_title", wl.name), &t!("walls.delete_body", folders::name(Folder::Wallpapers)), vec![(t!("common.cancel").into(), Act::Close), (t!("common.delete").into(), Act::DeleteWall(wl.id.clone()))]);
                d.sel = 0;
                self.dialog = Some(d);
                self.open_dialog();
                return;
            }
            Key::B => {
                self.revert_preview();
                self.pop();
                return;
            }
            _ => {}
        }
        if sel != old {
            self.nav().sel = sel;
            hw::play("nav");
            if let Some(wl) = ws.get(sel) {
                self.st.wallpaper = wl.id.clone();
                self.apply_theme();
            }
        }
    }

    /// Back out of a picker: restore what was saved before it opened.
    fn revert_preview(&mut self) {
        if let Some(orig) = self.preview_orig.take() {
            let cur = self.st.clone();
            self.st = orig;
            self.settings_changed(&cur);
        }
    }

    pub(super) fn delete_wall(&mut self, id: &str) {
        let name = crate::walls::list().into_iter().find(|w| w.id == id).map(|w| w.name).unwrap_or_default();
        self.assets.invalidate_prefix(&crate::walls::cache_dir(id).to_string_lossy());
        match crate::walls::delete(id) {
            Ok(_) => self.toast(t!("walls.deleted", name)),
            Err(e) => self.toast(t!("delete.failed", e)),
        }
        let ws = crate::walls::list();
        let sel = self.nav().sel.min(ws.len().saturating_sub(1));
        self.nav().sel = sel;
        // the deleted one may have been the saved choice or the preview
        let saved_gone = self.preview_orig.as_ref().is_some_and(|o| o.wallpaper == id);
        let next = ws.get(sel).map(|w| w.id.clone()).unwrap_or_default();
        if saved_gone {
            if let Some(o) = self.preview_orig.as_mut() {
                o.wallpaper = next.clone();
            }
            theme_save_wall(&next);
        }
        self.st.wallpaper = next;
        self.apply_theme();
    }

    pub(super) fn draw_walls(&mut self, fb: &mut Surface) {
        let wall = self.wall.clone();
        fb.copy_from(&wall);
        let th = self.th.clone();
        fb.vgradient(rect(0, 0, W, 150), alpha(th.scrim_base(), 190), alpha(th.scrim_base(), 0));
        let ws = crate::walls::list();
        let x0 = (W - (COLS as i32 * TW + (COLS as i32 - 1) * TGAP)) / 2;
        let top = 122;
        let sel = self.nav().sel;
        let rows = ws.len().div_ceil(COLS) as i32;
        let row = (sel / COLS) as i32;
        let max = ((rows - 2) * ROW_PITCH).max(0) as f32;
        let target = ((row - 1).max(0) * ROW_PITCH) as f32;
        let target = target.min(max);
        if (target - self.nav().scroll.target()).abs() > 0.5 {
            self.nav().scroll.to(target);
        }
        let scroll = self.nav().scroll.v as i32;
        let saved = self.preview_orig.as_ref().map(|o| o.wallpaper.clone()).unwrap_or_else(|| self.st.wallpaper.clone());
        fb.set_clip(rect(0, 44, W, H - 44));
        text::draw_base(fb, Face::Display, 36, 30, 96 - scroll, t!("set.wallpaper"), th.on_surface, W - 60);
        if ws.is_empty() {
            let body = t!("walls.empty", folders::name(Folder::Wallpapers));
            let r = rect(30, top, W - 60, 120);
            w::panel(fb, r, w::rad(24.0), alpha(th.sc_high, 225));
            text::wrap(Some(fb), Face::Body, 16, r.x + 20, r.y + 18, r.w - 40, 4, 23, &body, th.on_surface);
        }
        for (i, wl) in ws.iter().enumerate() {
            let r = rect(x0 + (i % COLS) as i32 * (TW + TGAP), top + (i / COLS) as i32 * ROW_PITCH - scroll, TW, TH);
            if r.y > H || r.y + ROW_PITCH < 40 {
                continue;
            }
            let is_sel = i == sel;
            let card = rect(r.x - 5, r.y - 5, r.w + 10, r.h + 38);
            w::panel(fb, card, w::rad(24.0), alpha(if is_sel { th.primary_container } else { th.sc_high }, if is_sel { 240 } else { 200 }));
            match self.assets.get(&crate::walls::thumb_path(&wl.id)) {
                Some(t) => fb.blit_rr(&t, r, 0, 0, radii(w::rad(19.0)), 255),
                None => fb.rrect1(r, w::rad(19.0), th.sc_highest),
            }
            if is_sel {
                fb.ring(card.inset(-3), w::rad(24.0) + 3.0, 3.0, th.on_surface);
            }
            if wl.id == saved {
                let b = rect(r.x + r.w - 32, r.y + 8, 24, 24);
                fb.rrect1(b, 12.0, th.primary);
                text::icon(fb, true, 16, b.cx(), b.cy(), ic::CHECK, th.on_primary);
            }
            let fg = if is_sel { th.on_primary_container } else { th.on_surface };
            let name = text::ellipsize(Face::Label, 14, &wl.name, r.w - 12);
            text::draw_center(fb, Face::Label, 14, rect(r.x, r.y + r.h + 4, r.w, 26), &name, fg);
        }
        fb.reset_clip();
        fb.copy_region(&wall, rect(0, 0, W, 44));
        fb.vgradient(rect(0, 0, W, 44), alpha(th.scrim_base(), 190), alpha(th.scrim_base(), 160));
        self.draw_status(fb);
        let mut hints: Vec<(&str, &str)> = vec![("A", t!("common.apply")), ("B", t!("common.cancel"))];
        if ws.len() > 1 {
            hints.insert(1, ("X", t!("common.delete")));
        }
        self.draw_hints(fb, &hints, Bd::Page);
    }

    // ------------------------------------------------------------------ color styles
    pub(super) fn key_colors(&mut self, k: Key) {
        let items = color_items();
        let old = self.nav().sel;
        let mut sel = old;
        let step = |from: usize, d: i32| -> usize {
            let mut i = from as i32;
            loop {
                i += d;
                if i < 0 || i >= items.len() as i32 {
                    return from;
                }
                if !matches!(items[i as usize], CItem::Head(_)) {
                    return i as usize;
                }
            }
        };
        match k {
            Key::Up => sel = step(sel, -1),
            Key::Down => sel = step(sel, 1),
            Key::L1 => sel = (0..5).fold(sel, |s, _| step(s, -1)),
            Key::R1 => sel = (0..5).fold(sel, |s, _| step(s, 1)),
            Key::A => {
                hw::play("confirm");
                let (v, pl) = (self.st.variant.clone(), self.st.palette.clone());
                self.preview_orig = None;
                self.set_settings(|s| {
                    s.variant = v;
                    s.palette = pl;
                });
                self.screens.pop();
                return;
            }
            Key::B => {
                self.revert_preview();
                self.pop();
                return;
            }
            _ => {}
        }
        if sel != old {
            self.nav().sel = sel;
            hw::play("nav");
            self.sel_morph.snap(0.0);
            self.sel_morph.to(1.0);
            match items[sel] {
                CItem::Var(i) => {
                    self.st.palette.clear();
                    self.st.variant = crate::theme::VARIANTS[i].0.to_string();
                }
                CItem::Pal(i) => self.st.palette = crate::palettes::PALETTES[i].id.to_string(),
                CItem::User(i) => self.st.palette = crate::palettes::user().get(i).map(|p| p.id.to_string()).unwrap_or_default(),
                CItem::Head(_) => {}
            }
            self.apply_theme();
        }
    }

    pub(super) fn draw_colors(&mut self, fb: &mut Surface) {
        self.page_bg(fb);
        let th = self.th.clone();
        // swatches of the wallpaper styles follow the wallpaper's seed
        let seed = crate::walls::seed(&self.st.wallpaper).unwrap_or(crate::theme::DEFAULT_SEED);
        if self.variant_themes.len() != crate::theme::VARIANTS.len() || self.variant_seed != seed {
            self.variant_themes = crate::theme::VARIANTS.iter().map(|v| crate::theme::build(seed, v.0, self.st.mode, self.st.contrast)).collect();
            self.variant_seed = seed;
        }
        let items = color_items();
        let item_h = 58;
        let top = 126;
        let mut ys = Vec::with_capacity(items.len());
        let mut grp = vec![(0usize, 0usize); items.len()];
        let mut y = top;
        let (mut start, mut k) = (0usize, 0usize);
        for (i, it) in items.iter().enumerate() {
            if let CItem::Head(_) = it {
                for g in grp.iter_mut().take(i).skip(start) {
                    g.1 = k;
                }
                if i > 0 {
                    y += 14;
                }
                ys.push(y);
                y += 34;
                start = i + 1;
                k = 0;
            } else {
                ys.push(y);
                grp[i].0 = k;
                k += 1;
                y += item_h + 3;
            }
        }
        for g in grp.iter_mut().skip(start) {
            g.1 = k;
        }
        let total = y;
        let sel = self.nav().sel.min(items.len() - 1);
        let view = H - 12 - w::HINT_H - 10;
        let sel_top = if sel > 0 && matches!(items[sel - 1], CItem::Head(_)) { ys[sel - 1] } else { ys[sel] };
        let mut target = self.nav().scroll.target();
        if (ys[sel] + item_h) as f32 - target > view as f32 {
            target = (ys[sel] + item_h - view) as f32;
        }
        if (sel_top as f32 - target) < 56.0 {
            target = if sel <= 1 { 0.0 } else { (sel_top - 56) as f32 };
        }
        let target = target.clamp(0.0, (total + 16 - view).max(0) as f32);
        if (target - self.nav().scroll.target()).abs() > 0.5 {
            self.nav().scroll.to(target);
        }
        let scroll = self.nav().scroll.v as i32;
        let saved = self.preview_orig.as_ref().map(|o| (o.variant.clone(), o.palette.clone())).unwrap_or_else(|| (self.st.variant.clone(), self.st.palette.clone()));
        fb.set_clip(rect(0, 44, W, H - 44));
        text::draw_base(fb, Face::Display, 36, 30, 96 - scroll, t!("set.colors"), th.on_surface, W - 60);
        for (i, it) in items.iter().enumerate() {
            let y = ys[i] - scroll;
            if y > H || y + item_h < 40 {
                continue;
            }
            let (vt, name, is_saved) = match it {
                CItem::Head(key) => {
                    text::draw_base(fb, Face::Label, 14, 40, y + 24, t!(key), th.primary, 0);
                    continue;
                }
                CItem::Var(v) => (self.variant_themes[*v].clone(), t!(crate::theme::VARIANTS[*v].1).to_string(), saved.1.is_empty() && saved.0 == crate::theme::VARIANTS[*v].0),
                CItem::Pal(p) => {
                    let pal = &crate::palettes::PALETTES[*p];
                    (pal.theme(), pal.name.to_string(), saved.1 == pal.id)
                }
                CItem::User(p) => match crate::palettes::user().get(*p) {
                    Some(pal) => (pal.theme(), pal.name.to_string(), saved.1 == pal.id),
                    None => continue,
                },
            };
            let r = rect(20, y, W - 40, item_h);
            let is_sel = i == sel;
            let mut rad = w::group_radii(grp[i].0, grp[i].1, 24.0, 6.0);
            if is_sel {
                let m = self.sel_morph.v;
                for c in rad.iter_mut() {
                    *c += (w::rad(24.0) - *c) * m;
                }
            }
            let (bg, fg) = if is_sel { (th.primary_container, th.on_primary_container) } else { (alpha(th.sc_high, 215), th.on_surface) };
            w::panel4(fb, r, rad, bg);
            swatch(fb, r.x + 36, r.cy(), &vt);
            let (_, _, _, cap) = text::metrics(Face::Title, 16);
            text::draw_base(fb, Face::Title, 16, r.x + 72, r.cy() + cap / 2, &name, fg, 330);
            if matches!(it, CItem::Pal(_)) {
                let lbl = if vt.dark { t!("mode.dark") } else { t!("mode.light") };
                text::draw_right(fb, Face::Body, 13, r.x + r.w - if is_saved { 50 } else { 18 }, r.cy() + 5, lbl, if is_sel { alpha(fg, 200) } else { th.on_surface_variant });
            }
            if is_saved {
                text::icon(fb, true, 22, r.x + r.w - 28, r.cy(), ic::CHECK_CIRCLE, if is_sel { fg } else { th.primary });
            }
        }
        fb.reset_clip();
        fb.copy_region(&self.page, rect(0, 0, W, 44));
        self.draw_status(fb);
        self.draw_hints(fb, &[("A", t!("common.apply")), ("B", t!("common.cancel"))], Bd::Page);
    }

    /// About page: seven presses on the name, like Android's build number.
    pub(super) fn info_tap(&mut self) {
        let now = crate::util::now_ms();
        let n = if now - self.taps.1 < 2000 { self.taps.0 + 1 } else { 1 };
        self.taps = (n, now);
        hw::play("nav");
        if n >= 3 && n < 7 {
            self.toast(crate::i18n::plural("egg.steps", (7 - n) as i64));
        }
        if n >= 7 {
            self.taps = (0, 0);
            // the first time it's the trans flag; after that a random other one
            let cur = self.st.pride_logo.clone();
            let flag = if !self.st.pride_unlocked {
                "trans".to_string()
            } else {
                let others: Vec<&str> = crate::palettes::FLAGS.iter().map(|f| f.0).filter(|f| *f != cur).collect();
                others[(now as usize / 7) % others.len()].to_string()
            };
            let name = crate::palettes::FLAGS.iter().find(|f| f.0 == flag).map(|f| f.1).unwrap_or("");
            self.set_settings(|s| {
                s.pride_unlocked = true;
                s.pride_logo = flag.clone();
            });
            hw::play("confirm");
            self.toast(t!("egg.on", name));
        }
    }

    // ------------------------------------------------------------------ language / font
    fn choice_items(&self, c: Choice) -> Vec<(String, String)> {
        match c {
            Choice::Language => crate::i18n::languages(),
            Choice::Font => crate::fonts::list(),
        }
    }

    pub(super) fn key_choice(&mut self, c: Choice, k: Key) {
        let items = self.choice_items(c);
        let n = items.len();
        let old = self.nav().sel;
        let mut sel = old;
        match k {
            Key::Up => sel = sel.saturating_sub(1),
            Key::Down => sel = (sel + 1).min(n.saturating_sub(1)),
            Key::B => {
                if c == Choice::Font {
                    self.revert_preview();
                }
                self.pop();
                return;
            }
            Key::A => {
                let Some((id, _)) = items.get(sel).cloned() else { return };
                hw::play("confirm");
                self.preview_orig = None;
                match c {
                    Choice::Language => self.set_settings(|s| s.lang = id),
                    Choice::Font => {
                        let ok = crate::fonts::path(&id).map(|p| text::set_user_font(Some(&p))).unwrap_or(true);
                        if !ok {
                            self.toast(t!("font.failed"));
                            self.apply_font();
                            return;
                        }
                        self.set_settings(|s| s.font = id);
                    }
                }
                self.screens.pop();
                return;
            }
            _ => {}
        }
        if sel != old {
            self.nav().sel = sel;
            hw::play("nav");
            self.sel_morph.snap(0.0);
            self.sel_morph.to(1.0);
            // fonts preview live; B goes back to the saved one
            if c == Choice::Font {
                if self.preview_orig.is_none() {
                    self.preview_orig = Some(self.st.clone());
                }
                let id = items[sel].0.clone();
                self.st.font = id;
                self.apply_font();
            }
        }
    }

    pub(super) fn draw_choice(&mut self, fb: &mut Surface, c: Choice) {
        self.page_bg(fb);
        let th = self.th.clone();
        let items = self.choice_items(c);
        let title = match c {
            Choice::Language => t!("set.language"),
            Choice::Font => t!("set.font"),
        };
        let saved = match c {
            Choice::Language => self.st.lang.clone(),
            Choice::Font => self.preview_orig.as_ref().map(|o| o.font.clone()).unwrap_or_else(|| self.st.font.clone()),
        };
        let item_h = 58;
        let top = 126;
        let sel = self.nav().sel.min(items.len().saturating_sub(1));
        let footer = c == Choice::Font;
        let n = items.len() as i32;
        let list_end = top + n * (item_h + 3);
        let total = if footer { list_end + 110 } else { list_end };
        let view = H - 12 - w::HINT_H - 10;
        let sel_y = top + sel as i32 * (item_h + 3);
        let mut target = self.nav().scroll.target();
        let sel_bot = if footer && sel + 1 == items.len() { total } else { sel_y + item_h };
        if sel_bot as f32 - target > view as f32 {
            target = (sel_bot - view) as f32;
        }
        if (sel_y as f32 - target) < 56.0 {
            target = if sel == 0 { 0.0 } else { (sel_y - 56) as f32 };
        }
        let target = target.clamp(0.0, (total + 16 - view).max(0) as f32);
        if (target - self.nav().scroll.target()).abs() > 0.5 {
            self.nav().scroll.to(target);
        }
        let scroll = self.nav().scroll.v as i32;
        fb.set_clip(rect(0, 44, W, H - 44));
        text::draw_base(fb, Face::Display, 36, 30, 96 - scroll, title, th.on_surface, W - 60);
        for (i, (id, name)) in items.iter().enumerate() {
            let y = top + i as i32 * (item_h + 3) - scroll;
            if y > H || y + item_h < 40 {
                continue;
            }
            let r = rect(20, y, W - 40, item_h);
            let is_sel = i == sel;
            let mut rad = w::group_radii(i, items.len(), 24.0, 6.0);
            if is_sel {
                let m = self.sel_morph.v;
                for k in rad.iter_mut() {
                    *k += (w::rad(24.0) - *k) * m;
                }
            }
            let (bg, fg) = if is_sel { (th.primary_container, th.on_primary_container) } else { (alpha(th.sc_high, 215), th.on_surface) };
            w::panel4(fb, r, rad, bg);
            w::radio(fb, r.x + 30, r.cy(), *id == saved, if is_sel { fg } else { th.primary });
            let (_, _, _, cap) = text::metrics(Face::Title, 17);
            text::draw_base(fb, Face::Title, 17, r.x + 62, r.cy() + cap / 2, name, fg, r.w - 80);
        }
        if footer {
            let r = rect(20, list_end + 10, W - 40, 92);
            w::panel(fb, r, w::rad(24.0), alpha(th.sc, 200));
            text::icon(fb, true, 22, r.x + 28, r.y + 30, ic::INFO, th.primary);
            let body = t!("font.hint", folders::name(Folder::Fonts));
            text::wrap(Some(fb), Face::Body, 14, r.x + 52, r.y + 14, r.w - 70, 4, 19, &body, th.on_surface_variant);
        }
        fb.reset_clip();
        fb.copy_region(&self.page, rect(0, 0, W, 44));
        self.draw_status(fb);
        self.draw_hints(fb, &[("A", t!("common.apply")), ("B", t!("common.cancel"))], Bd::Page);
    }

    // ------------------------------------------------------------------ about
    pub(super) fn draw_info(&mut self, fb: &mut Surface) {
        self.page_bg(fb);
        let th = self.th.clone();
        let (pct, chg) = self.battery;
        let free = hw::sd_free_bytes();
        let total = hw::sd_total_bytes();
        let runtimes = std::fs::read_dir(&paths().pmlibs).map(|r| r.count()).unwrap_or(0);
        let scroll = self.nav().scroll.v as i32;
        // hero: the leaf and the name
        let hero = rect(20, 54 - scroll, W - 40, 132);
        fb.set_clip(rect(0, 44, W, H - 44));
        w::panel(fb, hero, w::rad(32.0), alpha(th.primary_container, 225));
        w::logo(fb, (hero.x + 70) as f32, hero.cy() as f32, 92.0, &th);
        text::draw_base(fb, Face::Display, 38, hero.x + 136, hero.y + 64, "LeafyUI", th.on_primary_container, 0);
        text::draw_base(fb, Face::Body, 15, hero.x + 138, hero.y + 92, &t!("info.version", env!("CARGO_PKG_VERSION")), alpha(th.on_primary_container, 210), 0);
        let rows: Vec<(char, &str, String)> = vec![
            (ic::MEMORY, t!("info.firmware"), hw::firmware_version()),
            (ic::BOLT, t!("info.battery"), if chg { t!("info.battery_charging", pct) } else { format!("{pct}%") }),
            (ic::SD_CARD, t!("info.sd"), t!("info.sd_free", crate::util::fmt_size(free), crate::util::fmt_size(total))),
            (ic::SPORTS_ESPORTS, t!("info.games"), format!("{}", self.games.len())),
            (ic::EXTENSION, t!("info.runtimes"), format!("{runtimes}")),
            (ic::TEXT_FIELDS, t!("info.fonts"), "Google Sans Flex · Material Symbols".into()),
            (ic::VOLUME_UP, t!("info.sounds"), "AOSP".into()),
        ];
        let top = hero.y + hero.h + 14;
        for (i, (icon, label, value)) in rows.iter().enumerate() {
            let r = rect(20, top + i as i32 * 49, W - 40, 46);
            w::panel4(fb, r, w::group_radii(i, rows.len(), 22.0, 6.0), alpha(th.sc_high, 215));
            w::icon_circle(fb, r.x + 28, r.cy(), 32, *icon, alpha(th.secondary_container, 200), th.on_secondary_container);
            let (_, _, _, cap) = text::metrics(Face::Title, 15);
            text::draw_base(fb, Face::Title, 15, r.x + 56, r.cy() + cap / 2, label, th.on_surface, 0);
            text::draw_right(fb, Face::Body, 14, r.x + r.w - 18, r.cy() + cap / 2, value, th.on_surface_variant);
        }
        // credits: "Designed with <3 by Yumiou, coded by Claude", the heart drawn
        let cy = top + rows.len() as i32 * 49 + 26;
        let (_, _, _, cap) = text::metrics(Face::Body, 14);
        let a = "Designed with";
        let b = "by Yumiou, coded by Claude";
        let wa = text::measure(Face::Body, 14, a);
        let wb = text::measure(Face::Body, 14, b);
        let x0 = (W - (wa + 6 + 18 + 6 + wb)) / 2;
        let col = th.on_surface_variant;
        text::draw_base(fb, Face::Body, 14, x0, cy + cap / 2, a, col, 0);
        text::icon(fb, true, 18, x0 + wa + 6 + 9, cy, ic::FAVORITE, th.primary);
        text::draw_base(fb, Face::Body, 14, x0 + wa + 30, cy + cap / 2, b, col, 0);
        let end = cy + 14 + scroll;
        let max = (end + 16 - (H - 12 - w::HINT_H - 10)).max(0) as f32;
        let tgt = self.nav().scroll.target().min(max);
        if tgt != self.nav().scroll.target() {
            self.nav().scroll.to(tgt);
        }
        fb.reset_clip();
        fb.copy_region(&self.page, rect(0, 0, W, 44));
        self.draw_status(fb);
        self.draw_hints(fb, &[("B", t!("common.back"))], Bd::Page);
    }

    // ------------------------------------------------------------------ adding games
    pub(super) fn key_add(&mut self, k: Key) {
        match k {
            Key::B => self.pop(),
            Key::A => {
                if self.pending_n > 0 {
                    self.start_install();
                } else {
                    hw::play("error");
                    self.toast(t!("install.empty_folder", folders::name(Folder::Ports)));
                }
            }
            _ => {}
        }
    }

    pub(super) fn draw_add(&mut self, fb: &mut Surface) {
        self.page_bg(fb);
        let th = self.th.clone();
        self.draw_status(fb);
        fb.shape(84.0, 118.0, 46.0, Shape::Cookie9, 0.0, Shape::Cookie9, 0.3, th.tertiary_container);
        text::icon(fb, true, 40, 84, 118, ic::DOWNLOAD, th.on_tertiary_container);
        text::draw_base(fb, Face::Display, 34, 150, 116, t!("add.title"), th.on_surface, 0);
        text::draw_base(fb, Face::Body, 15, 152, 142, t!("add.sub"), th.on_surface_variant, W - 180);
        let ports = folders::name(Folder::Ports);
        let steps = [
            (ic::DOWNLOAD, t!("add.step1").to_string()),
            (ic::SD_CARD, t!("add.step2", &ports)),
            (ic::FOLDER_OPEN, t!("add.step3", &ports)),
            (ic::RESTART_ALT, t!("add.step4").to_string()),
        ];
        for (i, (icon, s)) in steps.iter().enumerate() {
            let r = rect(20, 180 + i as i32 * 53, W - 40, 50);
            w::panel4(fb, r, w::group_radii(i, steps.len(), 22.0, 6.0), alpha(th.sc_high, 215));
            let b = rect(r.x + 12, r.cy() - 15, 30, 30);
            fb.rrect1(b, 15.0, th.primary_container);
            text::draw_center(fb, Face::Label, 14, b, &(i + 1).to_string(), th.on_primary_container);
            text::icon(fb, true, 20, r.x + 64, r.cy(), *icon, th.primary);
            text::wrap(Some(fb), Face::Body, 14, r.x + 86, r.y + 8, r.w - 98, 2, 18, s, th.on_surface);
        }
        let n = self.pending_n;
        let label = if n > 0 { t!("add.install_now", n) } else { t!("add.folder_empty").to_string() };
        let bw = w::button_width(&label, true).max(200);
        let (bg, fg) = if n > 0 { (th.primary, th.on_primary) } else { (alpha(th.sc_highest, 200), th.on_surface_variant) };
        w::button(fb, rect(W - 20 - bw, 404, bw, 48), &label, Some(if n > 0 { ic::DOWNLOAD } else { ic::FOLDER_OPEN }), bg, fg, 0.0, false, &th);
        let hy = 428;
        w::hint(fb, 28, hy, "B", t!("common.back"), &th);
    }

}

fn theme_save_wall(id: &str) {
    let id = id.to_string();
    crate::theme::update_settings(|s| s.wallpaper = id);
}

#[derive(Clone, Copy)]
pub enum CItem {
    Head(&'static str),
    Var(usize),
    Pal(usize),
    /// from the Themes folder
    User(usize),
}

pub fn color_items() -> Vec<CItem> {
    let mut v = vec![CItem::Head("colors.wallpaper")];
    v.extend((0..crate::theme::VARIANTS.len()).map(CItem::Var));
    let user = crate::palettes::user().len();
    if user > 0 {
        v.push(CItem::Head("colors.mine"));
        v.extend((0..user).map(CItem::User));
    }
    v.push(CItem::Head("colors.themes"));
    v.extend((0..crate::palettes::PALETTES.len()).map(CItem::Pal));
    v
}

pub fn color_current(st: &crate::theme::Settings) -> usize {
    let items = color_items();
    items
        .iter()
        .position(|it| match it {
            CItem::Pal(p) => crate::palettes::PALETTES[*p].id == st.palette,
            CItem::User(p) => crate::palettes::user().get(*p).is_some_and(|x| x.id == st.palette),
            CItem::Var(v) => st.palette.is_empty() && crate::theme::VARIANTS[*v].0 == st.variant,
            _ => false,
        })
        .unwrap_or(1)
}

/// A quartered circle with the theme's main colors, like Android's style picker.
fn swatch(fb: &mut Surface, cx: i32, cy: i32, vt: &crate::theme::Theme) {
    let outer = fb.clip;
    let r = 21;
    let quads = [(cx - r, cy - r, vt.primary), (cx, cy - r, vt.secondary), (cx - r, cy, vt.tertiary), (cx, cy, vt.primary_container)];
    for (x, y, c) in quads {
        fb.set_clip(rect(x, y, r, r));
        let cl = fb.clip;
        fb.clip = rect(cl.x.max(outer.x), cl.y.max(outer.y), 0, 0);
        let x2 = (cl.x + cl.w).min(outer.x + outer.w);
        let y2 = (cl.y + cl.h).min(outer.y + outer.h);
        fb.clip.w = (x2 - fb.clip.x).max(0);
        fb.clip.h = (y2 - fb.clip.y).max(0);
        fb.shape(cx as f32, cy as f32, r as f32, Shape::Circle, 0.0, Shape::Circle, 0.0, c);
    }
    fb.clip = outer;
}
