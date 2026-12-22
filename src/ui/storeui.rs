//! The game store, in LeafyUI's own look: PortMaster's catalog as a list of
//! cards (screenshot, title, genres, ready-to-play or needs-your-files),
//! filters on L1/R1, search on Y, a details page, and Install that runs the
//! download and then the normal installer.
use super::*;
use crate::store::{self, Catalog};
use std::collections::HashSet;
use std::sync::mpsc;
use super::keyboard::{Keyboard, Target};
use crate::folders::{self, Folder};

/// filters: all, ready to play, installed, then genres
const GENRES: [&str; 10] = ["action", "platformer", "arcade", "puzzle", "adventure", "rpg", "strategy", "fps", "racing", "simulation"];
const ROW_H: i32 = 84;
const LIST_Y: i32 = 138;

pub struct StoreUi {
    cat: Option<Arc<Catalog>>,
    loading: Option<std::thread::JoinHandle<Result<Catalog, String>>>,
    err: Option<String>,
    filter: usize,
    pub query: String,
    view: Vec<usize>,
    sel: usize,
    scroll: Anim,
    /// screenshots: ids being fetched / ready on the card
    asked: HashSet<String>,
    ready: Arc<Mutex<HashSet<String>>>,
    tx: mpsc::Sender<store::Item>,
    busy: Arc<Mutex<usize>>,
    /// the details page: index into the catalog and its text scroll
    pub detail: Option<usize>,
    detail_scroll: i32,
}

fn filter_label(i: usize) -> String {
    match i {
        0 => t!("store.all").to_string(),
        1 => t!("store.ready").to_string(),
        2 => t!("store.installed").to_string(),
        g => t!(&format!("store.g.{}", GENRES[g - 3])).to_string(),
    }
}

fn mb(b: u64) -> String {
    if b >= 1 << 30 {
        format!("{:.1} GB", b as f64 / (1u64 << 30) as f64)
    } else {
        let m = b as f64 / 1_048_576.0;
        if m < 1.0 {
            "<1 MB".into()
        } else {
            format!("{m:.0} MB")
        }
    }
}

impl App {
    pub(super) fn open_store(&mut self) {
        let ready = Arc::new(Mutex::new(HashSet::new()));
        let busy = Arc::new(Mutex::new(0usize));
        let (tx, rx) = mpsc::channel::<store::Item>();
        {
            let ready = ready.clone();
            let busy = busy.clone();
            std::thread::spawn(move || {
                while let Ok(it) = rx.recv() {
                    if store::fetch_shot(&it).is_ok() {
                        ready.lock().unwrap().insert(it.id.clone());
                    }
                    *busy.lock().unwrap() -= 1;
                }
            });
        }
        let cached = store::load_cached();
        let loading = store::stale(&cached).then(|| {
            std::thread::spawn(|| {
                let r = store::fetch();
                r
            })
        });
        // screenshots already on the card
        if let Ok(rd) = std::fs::read_dir(store::dir().join("img")) {
            let mut g = ready.lock().unwrap();
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if let Some(id) = n.strip_suffix(".qoi") {
                    g.insert(id.to_string());
                }
            }
        }
        let mut s = StoreUi {
            cat: cached.map(Arc::new),
            loading,
            err: None,
            filter: 0,
            query: String::new(),
            view: vec![],
            sel: 0,
            scroll: Anim::new(0.0, SPATIAL, 0.5),
            asked: HashSet::new(),
            ready,
            tx,
            busy,
            detail: None,
            detail_scroll: 0,
        };
        s.refilter();
        self.store = Some(s);
        self.push(Screen::Store);
    }

    fn store_poll(&mut self) {
        let Some(s) = self.store.as_mut() else { return };
        if s.loading.as_ref().is_some_and(|h| h.is_finished()) {
            match s.loading.take().unwrap().join() {
                Ok(Ok(c)) => {
                    let keep = s.view.get(s.sel).and_then(|&i| s.cat.as_ref().map(|c| c.items[i].id.clone()));
                    s.cat = Some(Arc::new(c));
                    s.err = None;
                    s.refilter();
                    if let Some(id) = keep {
                        if let Some(p) = s.view.iter().position(|&i| s.cat.as_ref().unwrap().items[i].id == id) {
                            s.sel = p;
                        }
                    }
                }
                Ok(Err(e)) => {
                    crate::logln!("store: catalog: {e}");
                    s.err = Some(e);
                }
                Err(_) => s.err = Some("?".into()),
            }
            self.dirty = true;
        }
    }

    pub(super) fn store_animating(&mut self) -> bool {
        self.store_poll();
        self.store.as_ref().is_some_and(|s| s.loading.is_some() || *s.busy.lock().unwrap() > 0)
            && matches!(self.screen(), Screen::Store | Screen::StoreItem)
    }

    pub(super) fn store_step(&mut self, dt: f32) -> bool {
        self.store.as_mut().is_some_and(|s| s.scroll.step(dt))
    }

    pub(super) fn store_search(&mut self, q: String) {
        if let Some(s) = self.store.as_mut() {
            s.query = q;
            s.sel = 0;
            s.refilter();
            s.scroll.snap(0.0);
        }
        self.dirty = true;
    }

    pub(super) fn key_store(&mut self, k: Key) {
        let Some(s) = self.store.as_mut() else { return };
        let n = s.view.len();
        match k {
            Key::B => {
                if !s.query.is_empty() {
                    s.query.clear();
                    s.refilter();
                } else {
                    self.store = None;
                    self.pop();
                    return;
                }
            }
            Key::Up | Key::Down if n > 0 => {
                let d = if k == Key::Up { -1 } else { 1 };
                let ns = (s.sel as i32 + d).clamp(0, n as i32 - 1) as usize;
                if ns != s.sel {
                    s.sel = ns;
                    hw::play("nav");
                }
            }
            Key::Left | Key::Right if n > 0 => {
                // a page at a time
                let d = if k == Key::Left { -3 } else { 3 };
                s.sel = (s.sel as i32 + d).clamp(0, n as i32 - 1) as usize;
                hw::play("nav");
            }
            Key::L1 | Key::R1 => {
                let nf = 3 + GENRES.len();
                s.filter = if k == Key::L1 { (s.filter + nf - 1) % nf } else { (s.filter + 1) % nf };
                s.sel = 0;
                s.scroll.snap(0.0);
                s.refilter();
                hw::play("nav");
            }
            Key::Y => {
                let q = s.query.clone();
                let mut kb = Keyboard::new(t!("store.search"), "", Target::StoreSearch, 0);
                kb.text = q;
                self.kb = Some(kb);
            }
            Key::A if n > 0 => {
                s.detail = Some(s.view[s.sel]);
                s.detail_scroll = 0;
                hw::play("select");
                self.push(Screen::StoreItem);
            }
            Key::Select => {
                // games from the card instead
                self.push(Screen::AddGames);
                return;
            }
            Key::X => {
                // refresh the catalog now
                if s.loading.is_none() {
                    s.loading = Some(std::thread::spawn(|| {
                        let r = store::fetch();
                            r
                    }));
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    pub(super) fn key_store_item(&mut self, k: Key) {
        let Some(s) = self.store.as_mut() else { return };
        match k {
            Key::B => {
                s.detail = None;
                self.pop();
            }
            Key::Up => s.detail_scroll = (s.detail_scroll - 40).max(0),
            Key::Down => s.detail_scroll = (s.detail_scroll + 40).min(600),
            Key::A => {
                let (Some(c), Some(i)) = (s.cat.clone(), s.detail) else { return };
                if self.install.is_some() {
                    return;
                }
                let it = c.items[i].clone();
                let prog: store::Prog = Arc::new(Mutex::new((t!("store.downloading").to_string(), it.title.clone(), 0.0)));
                let p2 = prog.clone();
                let handle = std::thread::spawn(move || store::get(&it, &c.utils, &p2));
                self.install = Some(InstallJob { prog, handle: Some(handle), start: now_ms(), boot: None });
                write_str(&paths().tmp.join("busy"), "install");
                self.overlay = Overlay::Installing;
                hw::cpu_profile("balanced");
                hw::play("select");
            }
            _ => {}
        }
        self.dirty = true;
    }

    /// Ask for the screenshots of the cards around the selection.
    fn store_want(&mut self, idx: &[usize]) {
        let Some(s) = self.store.as_mut() else { return };
        let Some(c) = s.cat.clone() else { return };
        for &i in idx {
            let it = &c.items[i];
            if s.asked.insert(it.id.clone()) && !s.ready.lock().unwrap().contains(&it.id) {
                *s.busy.lock().unwrap() += 1;
                let _ = s.tx.send(it.clone());
            }
        }
    }

    fn store_shot(&mut self, id: &str, it: &store::Item) -> Option<Rc<Surface>> {
        let ok = self.store.as_ref().is_some_and(|s| s.ready.lock().unwrap().contains(id));
        if !ok {
            return None;
        }
        self.assets.get(&store::shot_path(it))
    }

    pub(super) fn draw_store(&mut self, fb: &mut Surface) {
        self.page_bg(fb);
        let th = self.th.clone();
        self.draw_status(fb);
        self.store_poll();
        let Some(s) = self.store.as_mut() else { return };
        let n = s.view.len();
        // scroll so the selection stays in view
        let vis = (H - LIST_Y - 50) / ROW_H;
        let top = (s.sel as i32 - vis / 2).clamp(0, (n as i32 - vis).max(0));
        s.scroll.to((top * ROW_H) as f32);
        let sc = s.scroll.v as i32;
        let first = (sc / ROW_H).max(0) as usize;
        let last = ((sc + H) / ROW_H + 1) as usize;
        let around: Vec<usize> = (first.saturating_sub(2)..(last + 3).min(n)).map(|i| s.view[i]).collect();
        let cat = s.cat.clone();
        let (filter, query, sel, loading, err) = (s.filter, s.query.clone(), s.sel, s.loading.is_some(), s.err.clone());
        self.store_want(&around);

        // header: title, count, and the filter chips
        text::draw_base(fb, Face::Display, 30, 24, 88, t!("store.title"), th.on_surface, 300);
        let mut sub = match &cat {
            Some(_) => t!("store.count", n),
            None if loading => t!("store.loading").to_string(),
            None => t!("store.offline").to_string(),
        };
        if !query.is_empty() {
            sub = format!("“{query}” · {sub}");
        }
        text::draw_base(fb, Face::Body, 13, W - 24 - text::measure(Face::Body, 13, &sub), 86, &sub, th.on_surface_variant, 0);
        // the chips: the selected one and its neighbours
        let nf = 3 + GENRES.len();
        let mut x = 24;
        for k in 0..nf {
            let i = (filter + k) % nf;
            let l = filter_label(i);
            let on = k == 0;
            let (bg, fg) = if on { (th.secondary_container, th.on_secondary_container) } else { (alpha(th.sc_highest, 200), th.on_surface_variant) };
            let icon = match i {
                0 => ic::APPS,
                1 => ic::CHECK_CIRCLE,
                2 => ic::DOWNLOAD_DONE,
                _ => ic::SPORTS_ESPORTS,
            };
            let w = text::measure(Face::Label, 13, &l) + 44;
            if x + w > W - 24 {
                break;
            }
            w::chip(fb, x, 100, icon, &l, bg, fg);
            x += w + 6;
        }
        let Some(cat) = cat else {
            let msg = if loading { t!("store.loading") } else { t!("store.offline_body") };
            text::wrap(Some(fb), Face::Body, 16, 40, 200, W - 80, 4, 22, msg, th.on_surface_variant);
            let mut h = vec![("B", t!("common.back"))];
            if !loading {
                h.insert(0, ("X", t!("store.retry")));
            }
            self.draw_hints(fb, &h, Bd::Page);
            return;
        };
        fb.set_clip(rect(0, LIST_Y - 4, W, H - LIST_Y + 4));
        for (row, &ci) in s_view(&self.store).iter().enumerate().skip(first).take(last - first + 1) {
            let it = &cat.items[ci];
            let r = rect(20, LIST_Y + row as i32 * ROW_H - sc, W - 40, ROW_H - 6);
            if r.y > H || r.y + r.h < LIST_Y - 4 {
                continue;
            }
            let focused = row == sel;
            if focused {
                fb.ring(r.inset(-3), 25.0, 3.0, th.on_surface);
            }
            w::panel(fb, r, 22.0, if focused { alpha(th.sc_highest, 235) } else { alpha(th.sc_high, 215) });
            let img = rect(r.x + 8, r.y + 8, 100, r.h - 16);
            match self.store_shot(&it.id, it) {
                Some(sh) => fb.blit_scaled_rr(&sh, img, [15.0; 4], 255),
                None => {
                    fb.rrect1(img, 15.0, th.primary_container);
                    let l: String = it.title.chars().find(|c| c.is_alphanumeric()).map(|c| c.to_uppercase().collect()).unwrap_or_default();
                    text::draw_center(fb, Face::Display, 30, img, &l, th.on_primary_container);
                }
            }
            let tx = img.x + img.w + 14;
            let tw = r.x + r.w - tx - 14;
            text::draw_base(fb, Face::Title, 17, tx, r.y + 25, &it.title, th.on_surface, tw);
            let genres: Vec<String> = it.genres.iter().take(3).map(|g| {
                if GENRES.contains(&g.as_str()) { t!(&format!("store.g.{g}")).to_string() } else { g.clone() }
            }).collect();
            text::draw_base(fb, Face::Body, 13, tx, r.y + 48, &format!("{} · {}", genres.join(", "), mb(it.size)), th.on_surface_variant, tw);
            let _ = 0;
            // badge: installed / ready / needs files
            let (bi, bl, bb, bf) = if store::installed(it) {
                (ic::DOWNLOAD_DONE, t!("store.installed"), th.primary_container, th.on_primary_container)
            } else if it.rtr {
                (ic::CHECK_CIRCLE, t!("store.ready"), th.tertiary_container, th.on_tertiary_container)
            } else {
                (ic::FOLDER_OPEN, t!("store.needs_files"), alpha(th.sc_highest, 230), th.on_surface_variant)
            };
            w::chip(fb, tx, r.y + 52, bi, bl, bb, bf);
            let _ = focused;
        }
        fb.reset_clip();
        if n == 0 {
            text::draw_center(fb, Face::Body, 16, rect(0, 200, W, 60), t!("store.empty"), th.on_surface_variant);
        }
        let mut h = vec![("A", t!("store.details")), ("Y", t!("store.search")), ("L1", t!("store.filter")), ("SELECT", t!("store.from_card")), ("B", t!("common.back"))];
        if err.is_some() {
            h.insert(0, ("X", t!("store.retry")));
        }
        self.draw_hints(fb, &h, Bd::Page);
    }

    pub(super) fn draw_store_item(&mut self, fb: &mut Surface) {
        self.page_bg(fb);
        let th = self.th.clone();
        self.draw_status(fb);
        let Some(s) = self.store.as_ref() else { return };
        let (Some(cat), Some(i)) = (s.cat.clone(), s.detail) else { return };
        let ds = s.detail_scroll;
        let it = cat.items[i].clone();
        self.store_want(&[i]);
        let img = rect(24, 56, 280, 210);
        match self.store_shot(&it.id, &it) {
            Some(sh) => {
                let (iw, ih) = (sh.w, sh.h);
                let h = (img.w * ih / iw.max(1)).min(img.h);
                fb.blit_scaled_rr(&sh, rect(img.x, img.y, img.w, h), [24.0; 4], 255);
            }
            None => {
                fb.rrect1(img, 24.0, th.primary_container);
                text::icon(fb, true, 48, img.cx(), img.cy(), ic::SPORTS_ESPORTS, th.on_primary_container);
            }
        }
        let x = 324;
        let wdt = W - x - 24;
        let lines = text::wrap(None, Face::Headline, 24, x, 56, wdt, 2, 28, &it.title, th.on_surface);
        text::wrap(Some(fb), Face::Headline, 24, x, 56, wdt, 2, 28, &it.title, th.on_surface);
        let mut y = 56 + lines * 28 + 10;
        text::draw_base(fb, Face::Body, 13, x, y + 4, &t!("store.by", &it.porter), th.on_surface_variant, wdt);
        y += 22;
        let installed = store::installed(&it);
        let (bi, bl, bb, bf) = if installed {
            (ic::DOWNLOAD_DONE, t!("store.installed"), th.primary_container, th.on_primary_container)
        } else if it.rtr {
            (ic::CHECK_CIRCLE, t!("store.ready"), th.tertiary_container, th.on_tertiary_container)
        } else {
            (ic::FOLDER_OPEN, t!("store.needs_files"), alpha(th.sc_highest, 230), th.on_surface_variant)
        };
        w::chip(fb, x, y, bi, bl, bb, bf);
        y += 40;
        let rts = store::missing_runtimes(&it);
        let extra: u64 = rts.iter().filter_map(|r| cat.utils.get(r)).map(|u| u.size).sum();
        let size = if extra > 0 { t!("store.size_rt", mb(it.size), mb(extra)) } else { t!("store.size", mb(it.size)) };
        text::draw_base(fb, Face::Body, 13, x, y, &size, th.on_surface_variant, wdt);
        y += 18;
        if !it.updated.is_empty() {
            text::draw_base(fb, Face::Body, 13, x, y, &t!("store.updated", &it.updated), th.on_surface_variant, wdt);
        }
        // install button
        let label = if installed { t!("store.reinstall") } else { t!("store.install") };
        let bw = w::button_width(label, true).max(200).min(wdt);
        w::button(fb, rect(x, 214, bw, 52), label, Some(ic::DOWNLOAD), th.primary, th.on_primary, 0.0, true, &th);
        // the text below: description, then what to do for games that need files
        let ty = 290;
        fb.set_clip(rect(0, ty - 6, W, H - ty - 30));
        let mut yy = ty - ds;
        let n = text::wrap(Some(fb), Face::Body, 15, 24, yy, W - 48, 40, 21, &it.desc, th.on_surface);
        yy += n * 21 + 12;
        if !it.rtr && !it.inst.is_empty() {
            let p = rect(20, yy, W - 40, 0);
            let lines = text::wrap(None, Face::Body, 14, 64, yy + 12, W - 100, 30, 19, &it.inst, th.on_surface);
            let ph = lines * 19 + 24;
            w::panel(fb, rect(p.x, p.y, p.w, ph), 18.0, alpha(th.sc_high, 220));
            text::icon(fb, true, 22, 42, yy + 22, ic::FOLDER_OPEN, th.primary);
            text::wrap(Some(fb), Face::Body, 14, 64, yy + 12, W - 100, 30, 19, &it.inst, th.on_surface);
            yy += ph + 8;
            text::wrap(Some(fb), Face::Body, 13, 24, yy, W - 48, 3, 18, &t!("store.files_where", folders::name(Folder::Ports)), th.on_surface_variant);
        }
        fb.reset_clip();
        self.draw_hints(fb, &[("A", label), ("▲▼", t!("common.scroll")), ("B", t!("common.back"))], Bd::Page);
    }
}

fn s_view(s: &Option<StoreUi>) -> Vec<usize> {
    s.as_ref().map(|s| s.view.clone()).unwrap_or_default()
}

impl StoreUi {
    fn refilter(&mut self) {
        let Some(c) = self.cat.as_ref() else {
            self.view.clear();
            return;
        };
        let q = self.query.to_lowercase();
        self.view = c
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| match self.filter {
                0 => true,
                1 => it.rtr,
                2 => store::installed(it),
                g => it.genres.iter().any(|x| x == GENRES[g - 3]),
            })
            .filter(|(_, it)| q.is_empty() || it.title.to_lowercase().contains(&q) || it.desc.to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect();
        self.sel = self.sel.min(self.view.len().saturating_sub(1));
    }
}
